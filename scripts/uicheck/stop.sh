#!/usr/bin/env bash
# Stops the app (its whole process group) and the Xvfb of one run, after checking that the pids are
# still the ones start.sh started (never by name). Removes the run's state, Xauthority and scratch
# HOME; the logs (app.log, xvfb.log, opened.log) stay in target/uicheck/run-ID/.
# Usage: scripts/uicheck/stop.sh -r ID
set -euo pipefail

cd "$(dirname "$0")/../.."
root=$PWD
# shellcheck source=lib.sh
. scripts/uicheck/lib.sh

[ "${1:-}" = -r ] && [ -n "${2:-}" ] && [ $# -eq 2 ] || { echo "usage: $0 -r ID" >&2; exit 2; }
load_run "$2" || exit 0   # a run that is already gone is not an error for stop

# term_wait TARGET PID: TERM TARGET (a pid, or -PGID), wait up to 5 s for PID to exit, then KILL
term_wait() {
  kill -TERM -- "$1" 2>/dev/null || true
  for _ in $(seq 50); do
    kill -0 "$2" 2>/dev/null || return 0
    sleep 0.1
  done
  kill -KILL -- "$1" 2>/dev/null || true
  echo "pid $2: killed"
}

if app_ok && [ "$(proc_pgrp "$APP_PID")" = "$APP_PID" ]; then
  term_wait "-$APP_PID" "$APP_PID"
  echo "app: stopped (pid $APP_PID)"
else
  echo "app: already gone"
fi
if xvfb_ok; then
  term_wait "$XVFB_PID" "$XVFB_PID"
  echo "Xvfb: stopped (pid $XVFB_PID)"
else
  echo "Xvfb: already gone"
fi
rm -rf "${run:?}/state" "${run:?}/Xauthority" "${run:?}/home"
