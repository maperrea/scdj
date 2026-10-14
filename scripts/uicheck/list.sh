#!/usr/bin/env bash
# Lists the runs under target/uicheck/: id, pids, age; dead ones are marked (stop.sh -r ID cleans up).
# Usage: scripts/uicheck/list.sh
set -euo pipefail

cd "$(dirname "$0")/../.."
root=$PWD
# shellcheck source=lib.sh
. scripts/uicheck/lib.sh

found=0
for d in target/uicheck/run-*/; do
  [ -f "$d/state" ] || continue
  found=1
  load_run "$(basename "$d" | sed 's/^run-//')" || continue
  if xvfb_ok; then
    age=$(ps -o etime= -p "$XVFB_PID" | tr -d ' ')
    app=dead; app_ok && app=$APP_PID
    echo "run $id: live, Xvfb pid $XVFB_PID, app pid $app, age $age"
  else
    echo "run $id: dead (stop.sh -r $id cleans up)"
  fi
done
[ "$found" = 1 ] || echo "no runs"
