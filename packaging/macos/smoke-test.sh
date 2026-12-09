#!/usr/bin/env bash
# Clean-VM smoke test for a built macOS universal DMG: mount the DMG, copy
# CurveBook.app into a clean directory, optionally check Gatekeeper/notarization,
# launch the desktop executable with --headless-once, and verify curvebook-cli.
#
# Usage: packaging/macos/smoke-test.sh [--require-notarized] <release-dir|path/to/CurveBook.dmg>
set -euo pipefail

REQUIRE_NOTARIZED=0
TARGET=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    -h | --help)
      sed -n '2,6p' "$0"
      exit 0
      ;;
    --require-notarized)
      REQUIRE_NOTARIZED=1
      shift
      ;;
    *)
      if [[ -n "$TARGET" ]]; then
        echo "usage: $0 [--require-notarized] <release-dir|path/to/CurveBook.dmg>" >&2
        exit 1
      fi
      TARGET="$1"
      shift
      ;;
  esac
done

if [[ -z "$TARGET" ]]; then
  echo "usage: $0 [--require-notarized] <release-dir|path/to/CurveBook.dmg>" >&2
  exit 1
fi

if [[ -d "$TARGET" ]]; then
  shopt -s nullglob
  matches=("$TARGET"/curvebook-*-macos-universal.dmg)
  shopt -u nullglob
  if [[ ${#matches[@]} -ne 1 ]]; then
    echo "error: expected 1 curvebook-*-macos-universal.dmg in $TARGET, found ${#matches[@]}" >&2
    exit 1
  fi
  DMG="${matches[0]}"
else
  DMG="$TARGET"
fi

[[ -f "$DMG" ]] || { echo "error: DMG not found: $DMG" >&2; exit 1; }

WORK="$(mktemp -d)"
MOUNT="$WORK/mount"
cleanup() {
  if [[ -d "$MOUNT" ]]; then
    hdiutil detach "$MOUNT" -quiet 2>/dev/null || hdiutil detach "$MOUNT" -force -quiet 2>/dev/null || true
  fi
  rm -rf "$WORK"
}
trap cleanup EXIT

mkdir -p "$MOUNT" "$WORK/Applications" "$WORK/home"

echo "==> mounting $DMG"
hdiutil attach "$DMG" -mountpoint "$MOUNT" -nobrowse -readonly -quiet

SRC_APP="$MOUNT/CurveBook.app"
[[ -d "$SRC_APP" ]] || { echo "error: CurveBook.app missing from DMG: $DMG" >&2; exit 1; }

APP="$WORK/Applications/CurveBook.app"
echo "==> copying CurveBook.app into clean install directory"
ditto "$SRC_APP" "$APP"

if [[ "$REQUIRE_NOTARIZED" -eq 1 ]]; then
  echo "==> checking Gatekeeper assessment on copied app"
  spctl --assess --type execute -vvv "$APP"
fi

GUI_BIN="$APP/Contents/MacOS/curvebook"
CLI_BIN="$APP/Contents/MacOS/curvebook-cli"
[[ -x "$GUI_BIN" ]] || { echo "error: curvebook binary missing or not executable: $GUI_BIN" >&2; exit 1; }
[[ -x "$CLI_BIN" ]] || { echo "error: curvebook-cli binary missing or not executable: $CLI_BIN" >&2; exit 1; }

echo "==> smoke-testing desktop executable (curvebook --version and --headless-once)"
"$GUI_BIN" --version
HOME="$WORK/home" "$GUI_BIN" --headless-once

echo "==> smoke-testing bundled curvebook-cli"
"$CLI_BIN" --version
"$CLI_BIN" --help >/dev/null

echo "==> macOS clean-VM smoke test passed"
