#!/usr/bin/env bash
# Simulated mouse and keyboard input on a run's virtual display (xdotool; needs no window manager).
# Usage (ID is the run id start.sh printed):
#   input.sh -r ID click X Y [--button N] [--double]
#   input.sh -r ID move X Y
#   input.sh -r ID key KEYSYM [--count N]   like Tab, Right, space, question; modifiers: ctrl+a, shift+Tab
#                                           (Shift is added by itself for shifted symbols like ?)
#   input.sh -r ID type TEXT                printable ASCII and newlines only
#   input.sh -r ID close-extra-windows      asks every visible window except the one titled "ScDJ" to close
set -euo pipefail

cd "$(dirname "$0")/../.."
root=$PWD
# shellcheck source=lib.sh
. scripts/uicheck/lib.sh

usage() {
  sed -n '3,9s/^# \{0,1\}//p' "$root/scripts/uicheck/input.sh" >&2
  exit 2
}

[ "${1:-}" = -r ] && [ $# -ge 3 ] || usage
load_run "$2" || exit 1
xvfb_ok || { echo "run $id is gone (Xvfb not running; see list.sh)" >&2; exit 1; }
export DISPLAY=":$DISPLAY_NUM" XAUTHORITY="$run/Xauthority"
cmd=$3
shift 3

case "$cmd" in
  click)
    [ $# -ge 2 ] || usage
    x=$1 y=$2 button=1 repeat=1
    shift 2
    while [ $# -gt 0 ]; do
      case "$1" in
        --button) button=${2:?--button needs a number}; shift 2 ;;
        --double) repeat=2; shift ;;
        *) usage ;;
      esac
    done
    xdotool mousemove "$x" "$y" sleep 0.15 click --repeat "$repeat" --delay 60 "$button"
    ;;
  move)
    [ $# -eq 2 ] || usage
    xdotool mousemove "$1" "$2"
    ;;
  key)
    [ $# -eq 1 ] || { [ $# -eq 3 ] && [ "$2" = --count ]; } || usage
    xdotool key --repeat "${3:-1}" --repeat-delay 100 --delay 50 "$1"
    ;;
  type)
    [ $# -eq 1 ] || usage
    # xdotool would remap the keyboard for other characters.
    if [ -n "$(printf %s "$1" | LC_ALL=C tr -d '\n -~')" ]; then
      echo "cannot type that: printable ASCII only" >&2
      exit 1
    fi
    xdotool type --delay 50 -- "$1"
    ;;
  close-extra-windows)
    main= extra=()
    for window in $(xdotool search --maxdepth 1 --onlyvisible --name . || true); do
      if [ "$(xdotool getwindowname "$window")" = ScDJ ]; then main=$window; else extra+=("$window"); fi
    done
    [ -n "$main" ] || { echo 'no window titled "ScDJ"; closing nothing' >&2; exit 1; }
    [ ${#extra[@]} -gt 0 ] || { echo "no extra windows"; exit 0; }
    python3 -I scripts/uicheck/wm_delete.py "${extra[@]}"
    echo "asked ${#extra[@]} window(s) to close"
    ;;
  *) usage ;;
esac
