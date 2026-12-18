#!/bin/bash
# Called by cron on the operator host. All model runs are serialized and suggestion-only.
set -euo pipefail
umask 077
cd "$(dirname "$0")"
# older versions read some dates and run some steps differently, without an error
python3 -c 'import sys; sys.exit(sys.version_info < (3, 11))' || { echo "schedule.sh: Python 3.11 or newer is needed" >&2; exit 1; }
: "${EDITORIAL_ROOT:=/var/lib/webadmin-editorial}"
exec 9>"$EDITORIAL_ROOT/cron.lock"
configs="$EDITORIAL_ROOT/configs"
case "$1" in
  tick)
    # A slow writer can span several ticks. The next one picks up waiting slots.
    flock -n 9 || exit 0
    export TZ=Europe/Berlin
    exec python3 -B dispatcher.py "$EDITORIAL_ROOT"
    ;;
  snapshot)
    flock 9
    failure=0
    for config in "$configs"/*.json; do
      python3 -B planner.py "$config" || failure=1
    done
    exit "$failure"
    ;;
  checkpoints)
    flock 9
    # one project's failure must not keep the next ones from their checks
    failure=0
    for config in "$configs"/*.json; do
      python3 -B checkpoints.py "$config" "${EDITORIAL_CONTAINER:?missing operator container}" || failure=1
    done
    exit "$failure"
    ;;
  *) exit 2 ;;
esac
