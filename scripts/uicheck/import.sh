#!/usr/bin/env bash
# Creates/updates the scratch library target/import-test.db from the public test profile, isolated
# (env -i, scratch HOME/XDG, no D-Bus: no keychain, no token). Extra args go to `scdj import` (e.g. --quick).
# Usage: scripts/uicheck/import.sh [ARGS...]
set -euo pipefail

cd "$(dirname "$0")/../.."
h=$PWD/target/uicheck/import-home
mkdir -p "$h/config" "$h/data" "$h/cache" "$h/state"
env -i PATH="$PATH" HOME="$h" XDG_CONFIG_HOME="$h/config" XDG_DATA_HOME="$h/data" \
  XDG_CACHE_HOME="$h/cache" XDG_STATE_HOME="$h/state" DBUS_SESSION_BUS_ADDRESS=disabled: \
  SCDJ_LIBRARY=target/import-test.db target/release/scdj import suske-313207356 "$@"
