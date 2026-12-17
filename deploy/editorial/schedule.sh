#!/bin/bash
# Called by cron on the operator host. All model runs are serialized and suggestion-only.
set -euo pipefail
umask 077
cd "$(dirname "$0")"
: "${EDITORIAL_ROOT:=/var/lib/webadmin-editorial}"
exec 9>"$EDITORIAL_ROOT/cron.lock"
flock -w 120 9
configs="$EDITORIAL_ROOT/configs"
case "$1" in
  snapshot)
    failure=0
    for config in "$configs"/*.json; do
      python3 -B planner.py "$config" || failure=1
    done
    exit "$failure"
    ;;
  checkpoints)
    for config in "$configs"/*.json; do
      python3 -B checkpoints.py "$config" "${EDITORIAL_CONTAINER:?missing operator container}"
    done
    ;;
  index|editor|research|keyword|competitor|architect|overlap|strategist|writer)
    python3 -B planner.py "$configs/${2:?site}.json" --role "$1"
    ;;
  *) exit 2 ;;
esac
