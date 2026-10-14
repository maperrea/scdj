#!/usr/bin/env bash
# Starts the desktop app on a private Xvfb display for UI checks (PLAN.md §6.6).
# Usage: scripts/uicheck/start.sh [--library PATH] [--size WxH]
# Prints "run ID: display :ID, ..."; ID (the display number) goes to -r of the other scripts.
# Several runs can exist at once. Each has target/uicheck/run-ID/ with the state file, logs
# (xvfb.log, app.log), opened.log and a scratch HOME.
# Isolated: env -i with an allow-list, scratch HOME/XDG dirs, no D-Bus (no keychain), audio to
# ALSA's null device, X auth cookie, xdg-open stubs that only log to opened.log.
# Test-only: SCDJ_UICHECK_APP overrides the app binary.
set -euo pipefail

cd "$(dirname "$0")/../.."
root=$PWD
# shellcheck source=lib.sh
. scripts/uicheck/lib.sh

library=target/import-test.db
size=1400x900
while [ $# -gt 0 ]; do
  case "$1" in
    --library) library=${2:?--library needs a path}; shift 2 ;;
    --size) size=${2:?--size needs WxH}; shift 2 ;;
    *) echo "usage: $0 [--library PATH] [--size WxH]" >&2; exit 2 ;;
  esac
done

# Never the real library: not by path, hard link, symlink, or anything inside its data folder.
library=${library/#\~/$HOME}
real_files=()
[ -n "${XDG_DATA_HOME:-}" ] && real_files+=("$XDG_DATA_HOME/scdj/library.db")
real_files+=("$HOME/.local/share/scdj/library.db")
pw_home=$(getent passwd "$(id -u)" | cut -d: -f6 || true)
[ -n "$pw_home" ] && real_files+=("$pw_home/.local/share/scdj/library.db")
lib_real=$(realpath -m -- "$library")
for c in "${real_files[@]}"; do
  dir=$(realpath -m -- "$(dirname "$c")")
  if [ "$library" -ef "$c" ] || [ "$lib_real" = "$dir" ] || [[ $lib_real == "$dir"/* ]]; then
    echo "refusing to use the real library ($c)" >&2
    exit 1
  fi
done

if [ ! -f "$library" ]; then
  echo "library not found: $library" >&2
  echo "create it with: scripts/uicheck/import.sh" >&2
  exit 1
fi
library=$lib_real

app=$(realpath -m -- "${SCDJ_UICHECK_APP:-target/release/scdj-desktop}")
if [ ! -x "$app" ]; then
  echo "$app is missing: build it with 'pnpm build'" >&2
  exit 1
fi
for tool in Xvfb xauth mcookie flock; do
  command -v "$tool" >/dev/null || { echo "$tool is missing: run scripts/install-deps.sh" >&2; exit 1; }
done

mkdir -p target/uicheck
exec 9> target/uicheck/.lock
flock 9   # held while starting; the children get fd 9 closed (9>&-)

n=90
while [ -e "/tmp/.X11-unix/X$n" ] || [ -e "/tmp/.X$n-lock" ]; do n=$((n + 1)); done
id=$n
run=$root/target/uicheck/run-$id
rm -rf "${run:?}"   # leftover of a dead run with this id
mkdir -p "$run/bin" "$run/home/config" "$run/home/data" "$run/home/cache" "$run/home/state" "$run/home/runtime"
chmod 700 "$run/home/runtime"
echo 'pcm.!default { type null }' > "$run/alsa-null.conf"
for stub in xdg-open gio kde-open; do   # what tauri-plugin-opener (the `open` crate) tries on Linux
  printf '#!/bin/sh\necho "$(basename "$0") $*" >> "%s/opened.log"\nexit 0\n' "$run" > "$run/bin/$stub"
  chmod +x "$run/bin/$stub"
done
: > "$run/opened.log"

xvfb_pid= app_pid=
ok=0
cleanup() {
  if [ "$ok" != 1 ]; then
    [ -n "$app_pid" ] && kill -TERM -- "-$app_pid" 2>/dev/null || true
    [ -n "$xvfb_pid" ] && kill -TERM "$xvfb_pid" 2>/dev/null || true
    rm -f "$run/state"
  fi
}
trap cleanup EXIT
trap 'exit 1' INT TERM

: > "$run/Xauthority"
xauth -q -f "$run/Xauthority" add ":$id" . "$(mcookie)"
setsid Xvfb ":$id" -screen 0 "${size}x24" -nolisten tcp -auth "$run/Xauthority" \
  > "$run/xvfb.log" 2>&1 9>&- &
xvfb_pid=$!
sleep 0.1
printf 'DISPLAY_NUM=%s\nXVFB_PID=%s\nXVFB_START=%s\n' "$id" "$xvfb_pid" "$(proc_start "$xvfb_pid" || true)" > "$run/state"

ready=0
for _ in $(seq 100); do
  kill -0 "$xvfb_pid" 2>/dev/null || break
  if command -v xdpyinfo >/dev/null; then
    XAUTHORITY="$run/Xauthority" DISPLAY=":$id" xdpyinfo >/dev/null 2>&1 && { ready=1; break; }
  else
    [ -S "/tmp/.X11-unix/X$id" ] && { ready=1; break; }
  fi
  sleep 0.1
done
if [ "$ready" != 1 ]; then
  echo "Xvfb did not become ready on :$id, see $run/xvfb.log" >&2
  tail -n 20 "$run/xvfb.log" >&2 || true
  exit 1
fi

envargs=(
  PATH="$run/bin:$PATH"
  DISPLAY=":$id" XAUTHORITY="$run/Xauthority" GDK_BACKEND=x11 NO_AT_BRIDGE=1
  HOME="$run/home" XDG_CONFIG_HOME="$run/home/config" XDG_DATA_HOME="$run/home/data"
  XDG_CACHE_HOME="$run/home/cache" XDG_STATE_HOME="$run/home/state"
  XDG_RUNTIME_DIR="$run/home/runtime" DBUS_SESSION_BUS_ADDRESS=disabled:
  ALSA_CONFIG_PATH="$run/alsa-null.conf" SCDJ_LIBRARY="$library"
)
[ -n "${LANG:-}" ] && envargs+=("LANG=$LANG")
[ -n "${RUST_LOG:-}" ] && envargs+=("RUST_LOG=$RUST_LOG")
while IFS='=' read -r k v; do
  case "$k" in LC_*) envargs+=("$k=$v") ;; esac
done < <(env)

env -i "${envargs[@]}" setsid "$app" > "$run/app.log" 2>&1 9>&- &
app_pid=$!
printf 'APP_PID=%s\nAPP_START=%s\n' "$app_pid" "$(proc_start "$app_pid" || true)" >> "$run/state"

sleep 2
if ! kill -0 "$app_pid" 2>/dev/null; then
  echo "the app died right after starting; app.log:" >&2
  tail -n 20 "$run/app.log" >&2 || true
  exit 1
fi

ok=1
echo "run $id: display :$id, app pid $app_pid, log $run/app.log (use -r $id; stop with scripts/uicheck/stop.sh -r $id)"
