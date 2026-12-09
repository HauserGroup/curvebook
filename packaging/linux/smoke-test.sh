#!/usr/bin/env bash
# Clean-VM smoke test for a built Linux AppImage: extract, launch the desktop
# executable with --headless-once in an isolated HOME, and verify curvebook-cli.
#
# Usage: packaging/linux/smoke-test.sh <release-dir|path/to/CurveBook.AppImage>
set -euo pipefail

case "${1:-}" in
  -h | --help)
    sed -n '2,5p' "$0"
    exit 0
    ;;
esac

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <release-dir|path/to/CurveBook.AppImage>" >&2
  exit 1
fi

TARGET="$1"
ARCH="${CROSS_ARCH:-$(uname -m)}"
case "$ARCH" in
  arm64) ARCH=aarch64 ;;
esac

if [[ -d "$TARGET" ]]; then
  shopt -s nullglob
  matches=("$TARGET"/curvebook-*-linux-"$ARCH".AppImage)
  shopt -u nullglob
  if [[ ${#matches[@]} -ne 1 ]]; then
    echo "error: expected 1 curvebook-*-linux-$ARCH.AppImage in $TARGET, found ${#matches[@]}" >&2
    exit 1
  fi
  APPIMAGE="${matches[0]}"
else
  APPIMAGE="$TARGET"
fi

[[ -f "$APPIMAGE" ]] || { echo "error: AppImage not found: $APPIMAGE" >&2; exit 1; }

APPIMAGE_ABS="$(cd "$(dirname "$APPIMAGE")" && pwd)/$(basename "$APPIMAGE")"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$WORK/home" "$WORK/config" "$WORK/data"
cp "$APPIMAGE_ABS" "$WORK/CurveBook.AppImage"
chmod +x "$WORK/CurveBook.AppImage"

echo "==> extracting $APPIMAGE"
(cd "$WORK" && ./CurveBook.AppImage --appimage-extract >/dev/null)

APPRUN="$WORK/squashfs-root/AppRun"
CLI_BIN="$WORK/squashfs-root/usr/bin/curvebook-cli"
[[ -x "$APPRUN" ]] || { echo "error: extracted AppRun missing or not executable: $APPRUN" >&2; exit 1; }
[[ -x "$CLI_BIN" ]] || { echo "error: bundled curvebook-cli missing or not executable: $CLI_BIN" >&2; exit 1; }

echo "==> smoke-testing desktop executable (AppRun --version and --headless-once)"
"$APPRUN" --version
HOME="$WORK/home" XDG_CONFIG_HOME="$WORK/config" XDG_DATA_HOME="$WORK/data" \
  "$APPRUN" --headless-once

echo "==> smoke-testing bundled curvebook-cli"
"$CLI_BIN" --version
"$CLI_BIN" --help >/dev/null

echo "==> Linux clean-VM smoke test passed"
