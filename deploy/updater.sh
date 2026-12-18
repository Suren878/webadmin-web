#!/usr/bin/env bash
# The updater: updates the admin from a git repository when someone asks for it in the admin's
# settings («Обновления»). It runs in a container of its own (the service `updater` in
# docker-compose.yml) with the admin's folder on this server (WEBADMIN_DIR, mounted at the same
# path), the admin's data volume and the Docker socket. The admin and it talk through files in
# UPDATE_DIR:
#
#   config.json   from the admin: {"url", "branch"}, the repository to update from
#   request.json  from the admin: {"id", "action": check | update | rollback, "commit", "url", "branch"}
#   state.json    from here: the folder's commit, the repository's newest one and what is between,
#                 the last job
#   log.txt       from here: the output of the last job
#   alive         touched here every few seconds: the admin shows whether the updater runs
#
# An update moves the folder to the commit the page showed (the folder must have no changes of
# its own), rebuilds the admin's image and restarts its container. When the build fails, or the
# new admin does not answer /healthz in two minutes, the folder goes back to the commit it had and
# the admin is rebuilt from it. Once a day it checks the repository by itself.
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
# the remote's address stays out of it)
remember_head() {
	put '.head = $h | .origin = $o | .origin_branch = $b' \
		--argjson h "$(commit_json HEAD)" \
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
	local url="$1" branch="$2"
	say "check $url ($branch)"
	put '.url = $u | .branch = $b | .checked = $t | .checking = true' --arg u "$url" --arg b "$branch" --argjson t "$(now)"
	if fetch "$url" "$branch"; then
		compare
		put '.error = null | .checking = false'
		say "the folder is $(jq -r .behind "$state") commit(s) behind"
	else
		put 'del(.latest, .behind, .ahead, .commits, .setup) | .error = $e | .checking = false' --arg e "$why"
		say "check failed: $why"
	fi
}

# rebuild and restart the admin from the folder as it is now
deploy() {
	say "build $(g rev-parse --short HEAD) and restart $SERVICE"
	(cd "$REPO" && WEBADMIN_COMMIT="$(g rev-parse HEAD)" docker compose up -d --build --no-deps "$SERVICE") >>"$LOG" 2>&1
}

healthy() {
	local i
	for i in $(seq 1 $(((${UPDATER_WAIT:-120} + 1) / 2))); do
		[ "$(wget -qO- -T 3 "$HEALTH" 2>/dev/null)" = ok ] && return 0
		sleep 2
	done
	return 1
}

# the job ends: ok, or one of the reasons the page knows (dirty, fetch, missing, checkout, build,
# health, no-previous) with what went wrong
finish() {
	local code="$1" detail="${2:-}"
	# the log first: the page stops asking once the job is over
	[ -z "$code" ] && say "done" || say "failed: $code $detail"
	put '.job.phase = (if $c == "" then "done" else "failed" end) | .job.error = (if $c == "" then null else $c end) | .job.detail = $d | .job.finished = $t' \
		--arg c "$code" --arg d "$detail" --argjson t "$(now)"
}

update() {
	local id="$1" action="$2" target="$3" url="$4" branch="$5" from dirty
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
	# the commit was fetched by the check that showed it; else fetch now
	if ! g cat-file -e "$target^{commit}" 2>/dev/null; then
		fetch "$url" "$branch" || {
			finish fetch "$why"
			return
		}
	fi
	target="$(g rev-parse --verify -q "$target^{commit}")" || {
		finish missing "$3"
		return
	}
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
		deploy
		finish health
		return
	fi
	put '.previous = $f' --arg f "$from"
	finish ""
}

# one look: a request from the admin, or a check of its own once a day
round() {
	touch "$DIR/alive"
	if [ -s "$DIR/request.json" ]; then
		local req id action commit url branch
		req="$(cat "$DIR/request.json")"
		rm -f "$DIR/request.json"
		id="$(jq -r '.id // ""' <<<"$req")"
		action="$(jq -r '.action // ""' <<<"$req")"
		commit="$(jq -r '.commit // ""' <<<"$req")"
		url="$(jq -r '.url // ""' <<<"$req")"
		branch="$(jq -r '.branch // "main"' <<<"$req")"
		by="$(jq -r '.by // ""' <<<"$req")"
		case "$action" in
		check) check "$url" "$branch" ;;
		update | rollback)
			# the log is the job's own
			: >"$LOG"
			update "$id" "$action" "$commit" "$url" "$branch"
			remember_head
			g rev-parse -q --verify refs/webadmin/latest >/dev/null && compare
			# this script may have changed with the folder: the next round runs the new one
			[ "${1:-}" = once ] || exec "$self"
			;;
		*) say "unknown request: $req" ;;
		esac
	elif [ -s "$DIR/config.json" ] && [ $(($(now) - $(jq -r '.checked // 0' "$state"))) -ge "$EVERY" ]; then
		check "$(jq -r .url "$DIR/config.json")" "$(jq -r '.branch // "main"' "$DIR/config.json")"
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
