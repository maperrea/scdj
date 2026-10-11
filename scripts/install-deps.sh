#!/bin/sh
# Installs the system packages needed to build and run ScDJ (CLI and desktop app).
# Arch/CachyOS only for now; on other systems it prints the list and stops.
# Keep in sync with PLAN.md §6.6.
set -eu

packages="
  base-devel rustup nodejs pnpm
  alsa-lib
  webkit2gtk-4.1 gtk3 libsoup3 librsvg openssl
  gst-plugins-good
"
# base-devel rustup nodejs pnpm   build tools (the Rust toolchain comes from rust-toolchain.toml)
# alsa-lib                        audio output (cpal); reaches PipeWire through pipewire-alsa
# webkit2gtk-4.1 … openssl        Tauri (desktop app)
# gst-plugins-good                WebKitGTK needs its autoaudiosink: without it, the login
#                                 window's captcha crashes the page (PLAN.md §11)

if ! command -v pacman >/dev/null; then
  echo "No pacman found. Install the equivalents of these Arch packages:" >&2
  echo $packages >&2
  exit 1
fi

# shellcheck disable=SC2086 # word splitting on purpose
sudo pacman -S --needed $packages
