# Shared helpers for the uicheck scripts (sourced, not run).
# A run lives in target/uicheck/run-ID/ (ID = its X display number); `state` holds the pids and
# their start times so a script can tell its own processes from a reused pid.

# proc_start PID: process start time (field 22 of /proc/PID/stat; the command name may contain spaces)
proc_start() {
  local s
  s=$(cat "/proc/$1/stat" 2>/dev/null) || return 1
  s=${s##*) }
  # shellcheck disable=SC2086
  set -- $s
  echo "${20}"
}

# proc_pgrp PID: process group id (field 5)
proc_pgrp() {
  local s
  s=$(cat "/proc/$1/stat" 2>/dev/null) || return 1
  s=${s##*) }
  # shellcheck disable=SC2086
  set -- $s
  echo "${3}"
}

# proc_ok PID START CMDLINE_REGEX: alive, same start time, command line matches
proc_ok() {
  [ -n "$1" ] && [ -n "$2" ] && [ "$(proc_start "$1" 2>/dev/null)" = "$2" ] &&
    tr '\0' ' ' < "/proc/$1/cmdline" 2>/dev/null | grep -qE -- "$3"
}

# load_run ID: sets id, run and the state variables (DISPLAY_NUM, XVFB_PID, XVFB_START, APP_PID, APP_START)
load_run() {
  id=${1:-}
  [[ $id =~ ^[0-9]+$ ]] || { echo "bad run id '$id' (see list.sh)" >&2; return 1; }
  run=$root/target/uicheck/run-$id
  [ -f "$run/state" ] || { echo "run $id is gone (no state file; see list.sh)" >&2; return 1; }
  XVFB_PID= XVFB_START= APP_PID= APP_START=
  # shellcheck disable=SC1091
  . "$run/state"
}

xvfb_ok() { proc_ok "$XVFB_PID" "$XVFB_START" "(^|/)Xvfb :$id "; }

app_ok() {
  proc_ok "$APP_PID" "$APP_START" "(^|/)scdj-desktop " &&
    tr '\0' '\n' < "/proc/$APP_PID/environ" 2>/dev/null | grep -qxF "HOME=$run/home"
}
