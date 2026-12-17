#!/bin/bash
# Called by cron on the operator host. All model runs are serialized and suggestion-only.
set -euo pipefail
umask 077
cd "$(dirname "$0")"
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
    for config in "$configs"/*.json; do
      python3 -B checkpoints.py "$config" "${EDITORIAL_CONTAINER:?missing operator container}"
    done
    ;;
  *) exit 2 ;;
esac
