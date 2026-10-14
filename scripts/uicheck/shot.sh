#!/usr/bin/env bash
# Screenshot of a run's virtual display to target/screens/NAME.png (optionally cropped); prints the path.
# Usage: scripts/uicheck/shot.sh -r ID NAME [WxH+X+Y]
set -euo pipefail

cd "$(dirname "$0")/../.."
root=$PWD
# shellcheck source=lib.sh
. scripts/uicheck/lib.sh

[ "${1:-}" = -r ] && [ -n "${2:-}" ] && [ -n "${3:-}" ] || { echo "usage: $0 -r ID NAME [WxH+X+Y]" >&2; exit 2; }
name=$3
crop=${4:-}
case "$name" in
  */* | .*) echo "bad NAME '$name': no '/', no leading '.'" >&2; exit 2 ;;
esac
load_run "$2" || exit 1
xvfb_ok || { echo "run $id is gone (Xvfb not running; see list.sh)" >&2; exit 1; }

mkdir -p target/screens
out=$PWD/target/screens/$name.png
XAUTHORITY="$run/Xauthority" import -window root -display ":$DISPLAY_NUM" "$out"
if [ -n "$crop" ]; then
  magick "$out" -crop "$crop" +repage "$out"
fi
echo "$out"
