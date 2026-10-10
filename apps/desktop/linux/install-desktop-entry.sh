#!/bin/sh
# Installs the ScDJ launcher entry and icons for the current user, pointing at
# the release binary in this checkout (build it first with `pnpm build`).
# `--uninstall` removes them again.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
icons="$here/../src-tauri/icons"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
apps="$data/applications"
hicolor="$data/icons/hicolor"
name=scdj-desktop

refresh() {
  command -v update-desktop-database >/dev/null && update-desktop-database -q "$apps" || true
  # Only refresh an existing icon cache; creating one could hide icons other apps add later.
  [ -f "$hicolor/icon-theme.cache" ] && gtk-update-icon-cache -q -t "$hicolor" || true
  command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true
}

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$apps/$name.desktop" "$hicolor/scalable/apps/$name.svg"
  for size in 32 64 128 256 512; do
    rm -f "$hicolor/${size}x$size/apps/$name.png"
  done
  refresh
  echo "Removed the ScDJ launcher entry."
  exit 0
fi

binary="$repo/target/release/$name"
if [ ! -x "$binary" ]; then
  echo "error: $binary not found; run \`pnpm build\` first" >&2
  exit 1
fi

install_icon() { # <file> <size dir>
  mkdir -p "$hicolor/$2/apps"
  cp "$1" "$hicolor/$2/apps/$name.${1##*.}"
}
install_icon "$icons/32x32.png" 32x32
install_icon "$icons/64x64.png" 64x64
install_icon "$icons/128x128.png" 128x128
install_icon "$icons/128x128@2x.png" 256x256
install_icon "$icons/icon.png" 512x512
install_icon "$icons/icon.svg" scalable

mkdir -p "$apps"
sed "s|^Exec=.*|Exec=\"$binary\"|" "$here/$name.desktop" >"$apps/$name.desktop"
refresh
echo "Installed $apps/$name.desktop (runs $binary)."
