#!/bin/sh
# Builds the release binaries: the `scdj` CLI and the desktop app (with its bundled UI).
# Usage: scripts/build.sh [cli|desktop|all]   (default: all)
# System packages first: scripts/install-deps.sh
set -eu

cd "$(dirname "$0")/.."

what="${1:-all}"
case "$what" in
  cli | desktop | all) ;;
  *)
    echo "Usage: $0 [cli|desktop|all]" >&2
    exit 2
    ;;
esac

need() {
  if ! command -v "$1" >/dev/null; then
    echo "$1 not found; run scripts/install-deps.sh first." >&2
    exit 1
  fi
}

if [ "$what" != desktop ]; then
  need cargo
  echo "==> CLI (cargo build --release)"
  cargo build --release
fi

if [ "$what" != cli ]; then
  need cargo
  need pnpm
  echo "==> Frontend dependencies (pnpm install)"
  pnpm install --frozen-lockfile
  # Never plain `cargo build -p scdj-desktop --release`: that binary has no bundled UI.
  echo "==> Desktop app (pnpm build)"
  pnpm build
fi

echo
echo "Built:"
[ "$what" != desktop ] && echo "  CLI:         $PWD/target/release/scdj"
[ "$what" != cli ] && echo "  Desktop app: $PWD/target/release/scdj-desktop"
[ "$what" != cli ] && echo "  (pnpm install-desktop adds a launcher entry and icon)"
exit 0
