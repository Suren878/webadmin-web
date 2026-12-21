#!/usr/bin/env bash
# The updater: updates the admin from a git repository when someone asks for it in the admin's
# settings («Обновления»). It runs in a container of its own (the service `updater` in
# docker-compose.yml) with the admin's folder on this server (WEBADMIN_DIR, mounted at the same
# path), the admin's data volume and the Docker socket. The admin and it talk through files in
# UPDATE_DIR:
#
#   config.json   from the admin: {"url", "branch", "track"}, the repository to update from and
#                 how: its releases ("releases": the highest tag vMAJOR.MINOR.PATCH) or the
#                 newest commit of the branch ("branch", also when "track" is not there)
#   request.json  from the admin: {"id", "action": check | update | rollback, "commit", "url", "branch", "track"}
#   state.json    from here: the folder's commit, the repository's newest release or commit and
#                 what is between, the last job
#   log.txt       from here: the output of the last job
#   alive         touched here every few seconds: the admin shows whether the updater runs
#
# A release is a tag like v1.2.3 (pre-releases such as v1.3.0-rc.1 are not offered); its message
# is what the page shows as the release's notes.
#
# An update moves the folder to the commit the page showed (the folder must have no changes of
# its own), rebuilds the admin's image and restarts its container. When the build fails, or the
# new admin does not answer /healthz in two minutes, the folder goes back to the commit it had and
# the admin is rebuilt from it. Once a day it checks the repository by itself.
#
# A release (a commit with a tag vX.Y.Z) is not built here when its image is in the registry: the
# image .github/workflows/release.yml made of it (ghcr.io/<owner>/<repository>:vX.Y.Z of the
# repository fixed in UPDATER_REPO, or UPDATER_IMAGE) is taken, when its label says it is of that
# very commit; anything else is built. UPDATER_IMAGE=off always builds.
#
# UPDATER_REPO (in .env; install.sh puts the folder's own origin there) fixes the repository on
# this server: a request for another one is refused, and an update goes only to a commit of that
# repository, fetched from it again. The page cannot point the updater elsewhere, even in the
# hands of someone who got hold of an admin's session. Changing it: .env, then ./install.sh.
#
# `updater.sh once` does one round and exits (for tests).
set -uo pipefail

DIR="${UPDATE_DIR:-/data/update}"
REPO="${WEBADMIN_DIR:-$PWD}"
SERVICE="${UPDATER_SERVICE:-webadmin}"
base="${BASE_PATH:-/webadmin}"
base="/${base#/}"
base="${base%/}"
HEALTH="${UPDATER_HEALTH:-http://$SERVICE:8090$base/healthz}"
# seconds between the checks it makes by itself, and between looks at the request
EVERY="${UPDATER_EVERY:-86400}"
NAP="${UPDATER_NAP:-3}"
# the files a version changes that `./install.sh` puts in place (an update here rebuilds the admin only)
SETUP=(docker-compose.yml install.sh deploy/updater.Dockerfile deploy/behind-site.yml deploy/on-host.yml deploy/Caddyfile)
export GIT_TERMINAL_PROMPT=0 HOME="${HOME:-/tmp}"
# an address compared: no trailing slash or .git, any case
same_repo() { local u="${1%/}"; u="${u%.git}"; printf '%s' "${u%/}" | tr '[:upper:]' '[:lower:]'; }
PINNED="$(same_repo "${UPDATER_REPO:-}")"
# whether updates may come from $1
allowed() { [ -z "$PINNED" ] || [ "$(same_repo "$1")" = "$PINNED" ]; }
# where the releases' images are: UPDATER_IMAGE, or the registry of the repository fixed on GitHub
image_of() {
	case "${UPDATER_IMAGE:-}" in
	off) return ;;
	?*) printf '%s' "$UPDATER_IMAGE" ;;
	*) case "$PINNED" in https://github.com/?*/?*) printf 'ghcr.io/%s' "${PINNED#https://github.com/}" ;; esac ;;
	esac
}
IMAGE="$(image_of)"
# the name Compose gives the admin's image it builds (the project is `webadmin`)
LOCAL_IMAGE="${UPDATER_LOCAL_IMAGE:-webadmin-$SERVICE}"

state="$DIR/state.json"
LOG="$DIR/log.txt"
self="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"

now() { date +%s; }
say() { printf '%s %s\n' "$(date -u +%H:%M:%S)" "$*" >>"$LOG"; }
g() { git -C "$REPO" "$@"; }
# state.json through a jq filter: put FILTER [jq's --arg/--argjson…]
put() {
	local filter="$1"
	shift
	jq "$@" "$filter" "$state" >"$state.tmp" && mv "$state.tmp" "$state"
}
# the release a commit is, or comes after: v1.2.3, v1.2.3-4-gabcdef0, or nothing
version_of() { g describe --tags --match 'v[0-9]*' "$1" 2>/dev/null; }

# a commit as {commit, subject, date}, or null
commit_json() {
	local out
	out="$(g log -1 --format='%H%x1f%s%x1f%ct' "$1" -- 2>/dev/null)"
	[ -n "$out" ] || {
		echo null
		return
	}
	jq -R 'split("\u001f") | {commit: .[0], subject: .[1], date: (.[2] | tonumber)}' <<<"$out"
}

# the files of the admin's folder keep the owner of the folder (git runs here as root)
own() {
	[ "$(id -u)" = 0 ] || return 0
	local who
	who="$(stat -c %u:%g "$REPO" 2>/dev/null)" || return 0
	[ "$who" = 0:0 ] || chown -R "$who" "$REPO"
}

# what the folder has now, and where it came from (a suggestion for the page; a login or token in
# the remote's address stays out of it); the repository fixed here, if it is
remember_head() {
	put '.head = ($h | if . then . + {version: (if $v == "" then null else $v end)} else . end) | .origin = $o | .origin_branch = $b | .pinned = (if $p == "" then null else $p end)' \
		--argjson h "$(commit_json HEAD)" --arg v "$(version_of HEAD)" --arg p "${UPDATER_REPO:-}" \
		--arg o "$(g remote get-url origin 2>/dev/null | sed -E 's#^([A-Za-z][A-Za-z0-9+.-]*://)[^/@]*@#\1#')" \
		--arg b "$(g symbolic-ref --short -q HEAD)"
}

# the repository's branch into refs/webadmin/latest; on failure the reason is in $why
fetch() {
	why=""
	local out
	if ! out="$(timeout 180 git -C "$REPO" fetch --no-tags --quiet -- "$1" "+refs/heads/$2:refs/webadmin/latest" 2>&1)"; then
		why="${out:-git fetch failed}"
		return 1
	fi
}

# the repository's newest release: its tag in $tag and in the folder's tags, its commit in
# refs/webadmin/latest; on failure the reason is in $why
fetch_release() {
	why="" tag=""
	local out
	case "$1" in -*)
		why="not a repository address: $1"
		return 1
		;;
	esac
	if ! out="$(timeout 60 git -C "$REPO" ls-remote --tags --refs "$1" 2>&1)"; then
		why="${out:-git ls-remote failed}"
		return 1
	fi
	# vMAJOR.MINOR.PATCH only, the highest by its numbers (v1.10.0 after v1.9.0)
	tag="$(printf '%s\n' "$out" | sed -n 's#^[0-9a-f]*[[:space:]]*refs/tags/v\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)$#\1#p' |
		sort -t. -k1,1n -k2,2n -k3,3n | tail -n1)"
	if [ -z "$tag" ]; then
		why="the repository has no releases yet (tags like v1.2.3)"
		return 1
	fi
	tag="v$tag"
	if ! out="$(timeout 180 git -C "$REPO" fetch --no-tags --quiet -- "$1" "+refs/tags/$tag:refs/tags/$tag" 2>&1)"; then
		why="${out:-git fetch failed}"
		return 1
	fi
	g update-ref refs/webadmin/latest "$(g rev-parse "refs/tags/$tag^{commit}")"
}

# whether release $1 (1.2.3) comes after the release the folder is, or after (a folder on a
# commit past a newer release is not offered an older one made on another line)
after_ours() {
	local ours
	ours="$(g describe --tags --abbrev=0 --match 'v[0-9]*.[0-9]*.[0-9]*' --exclude '*-*' HEAD 2>/dev/null)" || return 0
	ours="${ours#v}"
	[ "$ours" != "$1" ] && [ "$(printf '%s\n%s\n' "$ours" "$1" | sort -t. -k1,1n -k2,2n -k3,3n | tail -n1)" = "$1" ]
}

# after a check or an update: whether the release found comes after the folder's
mark_newer() {
	local t
	t="$(jq -r '.release.tag // empty' "$state")"
	[ -n "$t" ] || return 0
	put '.release.newer = $w' --argjson w "$(after_ours "${t#v}" && echo true || echo false)"
}

# the folder against refs/webadmin/latest: how far behind (and ahead), the commits between, and
# the setup files they change
compare() {
	local commits setup
	commits="$(g log -50 --format='%H%x1f%s%x1f%an%x1f%ct' HEAD..refs/webadmin/latest | jq -R 'split("\u001f") | {commit: .[0], subject: .[1], author: .[2], date: (.[3] | tonumber)}' | jq -s .)"
	setup="$(g diff --name-only HEAD refs/webadmin/latest -- "${SETUP[@]}" | jq -R . | jq -s .)"
	put '.latest = $l | .behind = $be | .ahead = $a | .commits = $c | .setup = $s' \
		--argjson l "$(commit_json refs/webadmin/latest)" \
		--argjson be "$(g rev-list --count HEAD..refs/webadmin/latest)" \
		--argjson a "$(g rev-list --count refs/webadmin/latest..HEAD)" \
		--argjson c "$commits" --argjson s "$setup"
}

check() {
	local url="$1" branch="$2" track="$3"
	put '.url = $u | .branch = $b | .track = $k | .checked = $t | .checking = true' \
		--arg u "$url" --arg b "$branch" --arg k "$track" --argjson t "$(now)"
	if ! allowed "$url"; then
		why="updates here come only from $UPDATER_REPO (UPDATER_REPO on the server)"
	elif [ "$track" = releases ]; then
		say "check the releases of $url"
		if fetch_release "$url"; then
			compare
			put '.release = {tag: $g, notes: $n} | .error = null | .checking = false' \
				--arg g "$tag" --arg n "$(g for-each-ref --format='%(contents)' "refs/tags/$tag" | head -c 4000)"
			mark_newer
			say "the newest release is $tag; the folder is $(jq -r .behind "$state") commit(s) behind"
			return
		fi
	else
		say "check $url ($branch)"
		if fetch "$url" "$branch"; then
			compare
			put 'del(.release) | .error = null | .checking = false'
			say "the folder is $(jq -r .behind "$state") commit(s) behind"
			return
		fi
	fi
	put 'del(.latest, .behind, .ahead, .commits, .setup, .release) | .error = $e | .checking = false' --arg e "$why"
	say "check failed: $why"
}

# the image $1 from the registry, when it is of commit $2 (its label says), as the admin's own
pulled() {
	local rev
	if ! timeout 900 docker pull -q "$1" >>"$LOG" 2>&1; then
		say "no image $1 to take: building here"
		return 1
	fi
	rev="$(docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$1" 2>/dev/null)"
	if [ "$rev" != "$2" ]; then
		say "the image $1 is of ${rev:-an unknown commit}, not of $2: building here"
		return 1
	fi
	docker tag "$1" "$LOCAL_IMAGE" >>"$LOG" 2>&1
}

# restart the admin from the folder as it is now: a release from its image, the rest built here
deploy() {
	local commit version tag
	commit="$(g rev-parse HEAD)"
	version="$(version_of HEAD)"
	tag="$(g describe --tags --exact-match --match 'v[0-9]*.[0-9]*.[0-9]*' --exclude '*-*' HEAD 2>/dev/null)"
	if [ -n "$IMAGE" ] && [ -n "$tag" ] && pulled "$IMAGE:$tag" "$commit"; then
		say "start $(g rev-parse --short HEAD) from the release's image $IMAGE:$tag"
		(cd "$REPO" && WEBADMIN_COMMIT="$commit" WEBADMIN_VERSION="$version" docker compose up -d --no-build --no-deps "$SERVICE") >>"$LOG" 2>&1
		return
	fi
	say "build $(g rev-parse --short HEAD) and restart $SERVICE"
	(cd "$REPO" && WEBADMIN_COMMIT="$commit" WEBADMIN_VERSION="$version" docker compose up -d --build --no-deps "$SERVICE") >>"$LOG" 2>&1
}

healthy() {
	local i
	for i in $(seq 1 $(((${UPDATER_WAIT:-120} + 1) / 2))); do
		[ "$(wget -qO- -T 3 "$HEALTH" 2>/dev/null)" = ok ] && return 0
		sleep 2
	done
	return 1
}

# the job ends: ok, or one of the reasons the page knows (pinned, dirty, fetch, missing, checkout,
# build, health, health-back, no-previous) with what went wrong
finish() {
	local code="$1" detail="${2:-}"
	# the log first: the page stops asking once the job is over
	[ -z "$code" ] && say "done" || say "failed: $code $detail"
	put '.job.phase = (if $c == "" then "done" else "failed" end) | .job.error = (if $c == "" then null else $c end) | .job.detail = $d | .job.finished = $t' \
		--arg c "$code" --arg d "$detail" --argjson t "$(now)"
}

update() {
	local id="$1" action="$2" target="$3" url="$4" branch="$5" track="$6" from dirty
	from="$(g rev-parse HEAD)"
	put '.job = {id: $i, action: $a, phase: "running", started: $t, from: $f, to: $to, by: $by}' \
		--arg i "$id" --arg a "$action" --argjson t "$(now)" --arg f "$from" --arg to "$target" --arg by "$by"
	if [ "$action" = rollback ]; then
		target="$(jq -r '.previous // empty' "$state")"
		[ -n "$target" ] || {
			finish no-previous
			return
		}
		put '.job.to = $to' --arg to "$target"
	fi
	say "$action: $(g rev-parse --short "$from") → ${target:0:12}"
	if ! allowed "$url"; then
		finish pinned "$url"
		return
	fi
	# the commit was fetched by the check that showed it; else fetch now. With the repository fixed
	# here, always: what is in the folder's store may have come from elsewhere before
	if [ -n "$PINNED" ] && [ "$action" = update ] || ! g cat-file -e "$target^{commit}" 2>/dev/null; then
		if [ "$track" = releases ]; then fetch_release "$url"; else fetch "$url" "$branch"; fi || {
			finish fetch "$why"
			return
		}
	fi
	target="$(g rev-parse --verify -q "$target^{commit}")" || {
		finish missing "$3"
		return
	}
	if [ -n "$PINNED" ] && [ "$action" = update ] && ! g merge-base --is-ancestor "$target" refs/webadmin/latest; then
		finish pinned "${3:0:12} is not a commit of $UPDATER_REPO"
		return
	fi
	dirty="$(g status --porcelain --untracked-files=no)"
	if [ -n "$dirty" ]; then
		finish dirty "$dirty"
		return
	fi
	if ! g reset -q --hard "$target" >>"$LOG" 2>&1; then
		finish checkout
		return
	fi
	own
	if ! deploy; then
		g reset -q --hard "$from"
		own
		finish build
		return
	fi
	if ! healthy; then
		say "the new admin does not answer $HEALTH: back to $(g rev-parse --short "$from")"
		g reset -q --hard "$from"
		own
		# the version before must be up again: else the page (if it opens) and the log say the
		# admin may be down
		if deploy && healthy; then
			finish health
		else
			say "the version before does not answer $HEALTH either"
			finish health-back "the version before did not start again either"
		fi
		return
	fi
	put '.previous = $f' --arg f "$from"
	finish ""
}

# one look: a request from the admin, or a check of its own once a day
round() {
	touch "$DIR/alive"
	if [ -s "$DIR/request.json" ]; then
		local req id action commit url branch track
		req="$(cat "$DIR/request.json")"
		rm -f "$DIR/request.json"
		id="$(jq -r '.id // ""' <<<"$req")"
		action="$(jq -r '.action // ""' <<<"$req")"
		commit="$(jq -r '.commit // ""' <<<"$req")"
		url="$(jq -r '.url // ""' <<<"$req")"
		branch="$(jq -r '.branch // "main"' <<<"$req")"
		track="$(jq -r '.track // "branch"' <<<"$req")"
		by="$(jq -r '.by // ""' <<<"$req")"
		case "$action" in
		check) check "$url" "$branch" "$track" ;;
		update | rollback)
			# the log is the job's own
			: >"$LOG"
			update "$id" "$action" "$commit" "$url" "$branch" "$track"
			remember_head
			g rev-parse -q --verify refs/webadmin/latest >/dev/null && compare && mark_newer
			# this script may have changed with the folder: the next round runs the new one
			[ "${1:-}" = once ] || exec "$self"
			;;
		*) say "unknown request: $req" ;;
		esac
	elif [ -s "$DIR/config.json" ] && [ $(($(now) - $(jq -r '.checked // 0' "$state"))) -ge "$EVERY" ]; then
		check "$(jq -r .url "$DIR/config.json")" "$(jq -r '.branch // "main"' "$DIR/config.json")" "$(jq -r '.track // "branch"' "$DIR/config.json")"
	fi
}

mkdir -p "$DIR"
# the admin (another user) leaves its requests here too: the folder is the owner's of the data
[ "$(id -u)" = 0 ] && chown "$(stat -c %u:%g "$(dirname "$DIR")" 2>/dev/null || echo 0:0)" "$DIR"
[ -s "$state" ] && jq -e . "$state" >/dev/null 2>&1 || echo '{}' >"$state"
touch "$LOG"
by=""
# a job cut short (the container stopped in the middle) is not running any more
if [ "$(jq -r '.job.phase // ""' "$state")" = running ]; then
	put '.job.phase = "failed" | .job.error = "interrupted"'
fi
remember_head
if [ "${1:-}" = once ]; then
	round once
	exit 0
fi
while :; do
	round
	sleep "$NAP"
done
