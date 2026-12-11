#!/usr/bin/env bash
# The updater (deploy/updater.sh) against real git repositories, with Docker and the admin's
# /healthz played by stand-ins: a check, an update, a folder with changes of its own, a failed
# build, a new version that does not start, a rollback, a job cut short.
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
echo "WEBADMIN_COMMIT=$WEBADMIN_COMMIT docker $*" >>"$CALLS"
[ -z "${BUILD_FAILS:-}" ]
X
cat >"$t/bin/wget" <<'X'
#!/usr/bin/env bash
[ -n "${UNHEALTHY:-}" ] || echo ok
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
UNHEALTHY=1 run
is "failed" "$(st .job.error)" health
is "the folder went back" "$(head_)" "$C"
is "rebuilt the new, then the old" "$(cut -d' ' -f1 "$CALLS" | tr '\n' ' ')" "WEBADMIN_COMMIT=$D WEBADMIN_COMMIT=$C "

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

[ "$fails" = 0 ] && echo "all passed" || {
	echo "$fails failed"
	exit 1
}
