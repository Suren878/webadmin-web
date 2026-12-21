#!/usr/bin/env bash
# The updater (deploy/updater.sh) against real git repositories, with Docker and the admin's
# /healthz played by stand-ins: a check, an update, a folder with changes of its own, a failed
# build, a new version that does not start, a rollback, a job cut short, releases, the repository
# fixed on the server, a release's image from the registry.
#   bash deploy/updater-test.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
t="$(mktemp -d)"
trap 'rm -rf "$t"' EXIT
fails=0
ok() { printf '  ok  %s\n' "$1"; }
bad() {
	printf 'FAIL  %s\n' "$1"
	fails=$((fails + 1))
}
is() { [ "$2" = "$3" ] && ok "$1" || bad "$1: got «$2», want «$3»"; }

# stand-ins for docker, wget (/healthz) and timeout
mkdir -p "$t/bin"
cat >"$t/bin/docker" <<'X'
#!/usr/bin/env bash
echo "WEBADMIN_COMMIT=${WEBADMIN_COMMIT:-} docker $*" >>"$CALLS"
# the registry: an image of IMAGE_COMMIT, or none
case "$1" in
pull) [ -n "${IMAGE_COMMIT:-}" ] || exit 1; exit 0 ;;
image) echo "${IMAGE_COMMIT:-}"; exit 0 ;;
tag) exit 0 ;;
esac
echo "${WEBADMIN_VERSION:-}" >>"$CALLS.version"
[ -z "${BUILD_FAILS:-}" ]
X
cat >"$t/bin/wget" <<'X'
#!/usr/bin/env bash
# UNHEALTHY: no version answers; UNHEALTHY_AT: the one built last answers when it is not this commit
[ -n "${UNHEALTHY:-}" ] && exit 0
[ -n "${UNHEALTHY_AT:-}" ] && tail -n1 "$CALLS" | grep -q "WEBADMIN_COMMIT=$UNHEALTHY_AT " && exit 0
echo ok
X
printf '#!/usr/bin/env bash\nshift\nexec "$@"\n' >"$t/bin/timeout"
chmod +x "$t/bin/"*
export PATH="$t/bin:$PATH" CALLS="$t/calls" UPDATE_DIR="$t/update" WEBADMIN_DIR="$t/admin" UPDATER_WAIT=2
export GIT_AUTHOR_NAME=Test GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=Test GIT_COMMITTER_EMAIL=t@example.com

# the repository, and the admin's folder cloned from it
git init -q -b main "$t/upstream"
commit() { (cd "$t/upstream" && printf '%s\n' "$2" >>"$1" && git add -A && git commit -qm "$3" && git rev-parse HEAD); }
A="$(commit README.md one 'First version')"
git clone -q "$t/upstream" "$t/admin"
B="$(commit README.md two 'Second version')"
C="$(commit docker-compose.yml 'services: {}' 'Third: a new service')"

run() { bash "$here/updater.sh" once; }
st() { jq -r "$1" "$UPDATE_DIR/state.json"; }
ask() { printf '%s' "$1" >"$UPDATE_DIR/request.json"; }
head_() { git -C "$t/admin" rev-parse HEAD; }

echo "a check"
mkdir -p "$UPDATE_DIR"
printf '{"url":"%s","branch":"main"}' "$t/upstream" >"$UPDATE_DIR/config.json"
ask "{\"id\":\"1\",\"action\":\"check\",\"url\":\"$t/upstream\",\"branch\":\"main\"}"
run
is "the folder is two behind" "$(st .behind)" 2
is "the newest commit" "$(st .latest.commit)" "$C"
is "the commits between, newest first" "$(st '[.commits[].subject] | join(" / ")')" "Third: a new service / Second version"
is "a setup file changed" "$(st '.setup | join(",")')" docker-compose.yml
is "the folder's commit and origin" "$(st .head.commit) $(st .origin)" "$A $t/upstream"
is "the request is taken" "$([ -e "$UPDATE_DIR/request.json" ] && echo left || echo taken)" taken
is "alive" "$([ -e "$UPDATE_DIR/alive" ] && echo yes)" yes

echo "an update"
ask "{\"id\":\"2\",\"action\":\"update\",\"commit\":\"$C\",\"url\":\"$t/upstream\",\"branch\":\"main\",\"by\":\"Анна\"}"
run
is "done" "$(st .job.phase) $(st .job.by)" "done Анна"
is "the folder moved" "$(head_)" "$C"
is "rebuilt with its commit" "$(tail -n1 "$CALLS")" "WEBADMIN_COMMIT=$C docker compose up -d --build --no-deps webadmin"
is "nothing behind now" "$(st .behind) $(st .previous)" "0 $A"

echo "the folder has changes of its own"
D="$(commit README.md three 'Fourth version')"
ask "{\"id\":\"3\",\"action\":\"check\",\"url\":\"$t/upstream\",\"branch\":\"main\"}"
run
echo local >>"$t/admin/README.md"
ask "{\"id\":\"4\",\"action\":\"update\",\"commit\":\"$D\",\"url\":\"$t/upstream\",\"branch\":\"main\"}"
run
is "refused" "$(st .job.phase) $(st .job.error)" "failed dirty"
is "the folder stays" "$(head_)" "$C"
git -C "$t/admin" checkout -q -- README.md

echo "a failed build"
: >"$CALLS"
ask "{\"id\":\"5\",\"action\":\"update\",\"commit\":\"$D\",\"url\":\"$t/upstream\",\"branch\":\"main\"}"
BUILD_FAILS=1 run
is "failed" "$(st .job.error)" build
is "the folder went back" "$(head_)" "$C"

echo "the new version does not start"
: >"$CALLS"
ask "{\"id\":\"6\",\"action\":\"update\",\"commit\":\"$D\",\"url\":\"$t/upstream\",\"branch\":\"main\"}"
UNHEALTHY_AT="$D" run
is "failed" "$(st .job.error)" health
is "the folder went back" "$(head_)" "$C"
is "rebuilt the new, then the old" "$(cut -d' ' -f1 "$CALLS" | tr '\n' ' ')" "WEBADMIN_COMMIT=$D WEBADMIN_COMMIT=$C "

echo "neither the new version nor the one before starts"
: >"$CALLS"
ask "{\"id\":\"6b\",\"action\":\"update\",\"commit\":\"$D\",\"url\":\"$t/upstream\",\"branch\":\"main\"}"
UNHEALTHY=1 run
is "failed, and said so" "$(st .job.error)" health-back
is "the folder went back" "$(head_)" "$C"

echo "a commit the check has not seen is fetched"
E="$(commit README.md four 'Fifth version')"
ask "{\"id\":\"7\",\"action\":\"update\",\"commit\":\"$E\",\"url\":\"$t/upstream\",\"branch\":\"main\"}"
run
is "done" "$(st .job.phase) $(head_)" "done $E"

echo "a rollback"
ask "{\"id\":\"8\",\"action\":\"rollback\",\"url\":\"$t/upstream\",\"branch\":\"main\"}"
run
is "back to the version before" "$(st .job.phase) $(head_)" "done $C"

echo "a job cut short"
jq '.job.phase = "running"' "$UPDATE_DIR/state.json" >"$t/s" && mv "$t/s" "$UPDATE_DIR/state.json"
run
is "marked" "$(st .job.phase) $(st .job.error)" "failed interrupted"

echo "a repository that is not there"
ask "{\"id\":\"9\",\"action\":\"check\",\"url\":\"$t/nowhere\",\"branch\":\"main\"}"
run
is "the reason is kept" "$(st '.error | length > 0') $(st .behind)" "true null"

echo "releases"
# v1.10.0 comes after v1.9.0; a pre-release and a tag that is not a version are not offered
git -C "$t/upstream" tag -a v1.9.0 -m "Release 1.9.0" "$D"
git -C "$t/upstream" tag -a v1.10.0 -m "Release 1.10.0: faster reports" "$E"
F="$(commit README.md five 'Sixth version')"
git -C "$t/upstream" tag v2.0.0-rc.1 "$F"
git -C "$t/upstream" tag latest "$F"
ask "{\"id\":\"10\",\"action\":\"check\",\"url\":\"$t/upstream\",\"branch\":\"main\",\"track\":\"releases\"}"
run
is "the newest release" "$(st .release.tag) $(st .latest.commit)" "v1.10.0 $E"
is "newer than the folder" "$(st .release.newer)" true
is "what it brings" "$(st .behind) $(st '[.commits[].subject] | join(" / ")')" "2 Fifth version / Fourth version"
is "its notes" "$(st .release.notes | head -n1)" "Release 1.10.0: faster reports"
is "the way it is followed" "$(st .track) $(st .error)" "releases null"
ask "{\"id\":\"11\",\"action\":\"update\",\"commit\":\"$E\",\"url\":\"$t/upstream\",\"branch\":\"main\",\"track\":\"releases\"}"
run
is "updated to the release" "$(st .job.phase) $(head_)" "done $E"
is "built as that release" "$(tail -n1 "$CALLS.version")" v1.10.0
is "the folder is that release" "$(st .head.version)" v1.10.0
is "nothing newer" "$(st .behind)" 0
is "and the release is not newer than the folder" "$(st .release.newer)" false

echo "releases, checked once a day by itself"
G="$(commit README.md six 'Seventh version')"
git -C "$t/upstream" tag -a v1.11.0 -m "Release 1.11.0" "$G"
printf '{"url":"%s","branch":"main","track":"releases"}' "$t/upstream" >"$UPDATE_DIR/config.json"
jq '.checked = 0' "$UPDATE_DIR/state.json" >"$t/s" && mv "$t/s" "$UPDATE_DIR/state.json"
run
is "the new release is seen" "$(st .release.tag) $(st .behind)" "v1.11.0 2"
run
is "and not checked again the same day" "$(grep -c 'check the releases' "$UPDATE_DIR/log.txt")" 1

echo "a release made on another line is not offered to a folder past it"
git -C "$t/admin" reset -q --hard "$G"
git -C "$t/admin" tag v1.12.0 "$G"
git -C "$t/upstream" checkout -q -b old "$E"
H="$(commit README.md hotfix 'A fix for 1.10')"
git -C "$t/upstream" tag -a v1.10.1 -m "Release 1.10.1" "$H"
git -C "$t/upstream" checkout -q main
git -C "$t/upstream" tag -d v1.11.0 >/dev/null
ask "{\"id\":\"13\",\"action\":\"check\",\"url\":\"$t/upstream\",\"branch\":\"main\",\"track\":\"releases\"}"
run
is "seen, not newer" "$(st .release.tag) $(st .behind) $(st .release.newer)" "v1.10.1 1 false"

echo "a repository without releases"
git init -q -b main "$t/bare-history"
(cd "$t/bare-history" && echo x >f && git add f && git commit -qm only)
ask "{\"id\":\"12\",\"action\":\"check\",\"url\":\"$t/bare-history\",\"branch\":\"main\",\"track\":\"releases\"}"
run
is "says so" "$(st .error) $(st .release)" "the repository has no releases yet (tags like v1.2.3) null"

echo "the repository fixed on the server (UPDATER_REPO)"
git -C "$t/admin" reset -q --hard "$E"
git clone -q "$t/upstream" "$t/stranger"
S="$(cd "$t/stranger" && echo evil >>README.md && git commit -qam 'Not ours' && git rev-parse HEAD)"
# the stranger's commit was in the folder's store before the repository was fixed
git -C "$t/admin" fetch -q "$t/stranger" main
export UPDATER_REPO="$t/upstream.git/"
ask "{\"id\":\"p1\",\"action\":\"check\",\"url\":\"$t/stranger\",\"branch\":\"main\"}"
run
is "another repository is not checked" "$(st .error)" "updates here come only from $t/upstream.git/ (UPDATER_REPO on the server)"
is "and the page hears which one is" "$(st .pinned)" "$t/upstream.git/"
ask "{\"id\":\"p2\",\"action\":\"update\",\"commit\":\"$S\",\"url\":\"$t/stranger\",\"branch\":\"main\"}"
run
is "nor updated from" "$(st .job.error) $(head_)" "pinned $E"
ask "{\"id\":\"p3\",\"action\":\"update\",\"commit\":\"$S\",\"url\":\"$t/upstream\",\"branch\":\"main\"}"
run
is "a commit that is not the fixed repository's is refused" "$(st .job.error) $(head_)" "pinned $E"
ask "{\"id\":\"p4\",\"action\":\"update\",\"commit\":\"$(git -C "$t/upstream" rev-parse main)\",\"url\":\"$t/upstream/\",\"branch\":\"main\"}"
run
is "its own commits go in (its address written another way)" "$(st .job.phase) $(head_)" "done $(git -C "$t/upstream" rev-parse main)"
unset UPDATER_REPO

echo "a release's image from the registry"
export UPDATER_IMAGE=ghcr.io/someone/admin
R="$(commit README.md r1 'Release two')"
git -C "$t/upstream" tag -a v2.0.0 -m "Release 2.0.0" "$R"
ask "{\"id\":\"i1\",\"action\":\"update\",\"commit\":\"$R\",\"url\":\"$t/upstream\",\"branch\":\"main\",\"track\":\"releases\"}"
IMAGE_COMMIT="$R" run
is "taken, not built" "$(st .job.phase) $(head_) $(grep -c 'docker pull -q ghcr.io/someone/admin:v2.0.0' "$CALLS") $(tail -n1 "$CALLS" | grep -c -- '--no-build')" "done $R 1 1"
is "named as the admin's own" "$(grep -c "docker tag ghcr.io/someone/admin:v2.0.0 webadmin-webadmin" "$CALLS")" 1
R2="$(commit README.md r2 'Release three')"
git -C "$t/upstream" tag -a v2.0.1 -m "Release 2.0.1" "$R2"
ask "{\"id\":\"i2\",\"action\":\"update\",\"commit\":\"$R2\",\"url\":\"$t/upstream\",\"branch\":\"main\",\"track\":\"releases\"}"
IMAGE_COMMIT="$R" run
is "an image of another commit is not used" "$(st .job.phase) $(head_) $(tail -n1 "$CALLS" | grep -c -- '--build')" "done $R2 1"
is "and the log says why" "$(grep -c "is of $R, not of $R2" "$UPDATE_DIR/log.txt")" 1
ask "{\"id\":\"i3\",\"action\":\"rollback\"}"
run
is "no image: built here" "$(st .job.phase) $(head_) $(tail -n1 "$CALLS" | grep -c -- '--build')" "done $R 1"
unset UPDATER_IMAGE

[ "$fails" = 0 ] && echo "all passed" || {
	echo "$fails failed"
	exit 1
}
