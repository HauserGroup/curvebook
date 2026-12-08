#!/usr/bin/env bash
# Extract a Linux AppImage via --appimage-extract and smoke-run --version and --help.
#
# Usage: packaging/linux/apprun-test.sh [path/to/CurveBook.AppImage]
set -euo pipefail
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"

case "${1:-}" in
  -h | --help)
    sed -n '2,4p' "$0"
    exit 0
    ;;
esac

ARCH="${CROSS_ARCH:-$(uname -m)}"
case "$ARCH" in
  arm64) ARCH=aarch64 ;;
esac

APPIMAGE="${1:-$DIST/curvebook-$VERSION-linux-$ARCH.AppImage}"
[[ -f "$APPIMAGE" ]] || { echo "error: AppImage not found: $APPIMAGE" >&2; exit 1; }

APPIMAGE_ABS="$(cd "$(dirname "$APPIMAGE")" && pwd)/$(basename "$APPIMAGE")"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

cp "$APPIMAGE_ABS" "$WORK/CurveBook.AppImage"
chmod +x "$WORK/CurveBook.AppImage"

echo "==> extracting $APPIMAGE"
(cd "$WORK" && ./CurveBook.AppImage --appimage-extract >/dev/null)

APPRUN="$WORK/squashfs-root/AppRun"
[[ -x "$APPRUN" ]] || { echo "error: extracted AppRun missing or not executable: $APPRUN" >&2; exit 1; }

echo "==> smoke-testing AppRun --version and --help"
"$APPRUN" --version
"$APPRUN" --help >/dev/null

CLI_BIN="$WORK/squashfs-root/usr/bin/curvebook-cli"
if [[ -x "$CLI_BIN" ]]; then
  "$CLI_BIN" --version
  "$CLI_BIN" --help >/dev/null
fi

MAX_GLIBC="${CURVEBOOK_MAX_GLIBC:-2.39}"
check_max_glibc() {
  local bin="$1"
  [[ -x "$bin" ]] || return 0
  if ! command -v objdump >/dev/null 2>&1; then
    if [[ "${CI:-}" == "true" ]]; then
      echo "error: objdump is required in CI to verify GLIBC symbol floor on $bin" >&2
      exit 1
    fi
    return 0
  fi
  local max_found
  max_found="$(
    objdump -T "$bin" \
      | awk '$2 != "w"' \
      | grep -oE 'GLIBC_[0-9]+\.[0-9]+(\.[0-9]+)?' \
      | sed 's/^GLIBC_//' \
      | sort -Vu \
      | tail -n 1 || true
  )"
  if [[ -z "$max_found" ]]; then
    return 0
  fi
  echo "==> $bin max non-weak GLIBC: $max_found (ceiling: $MAX_GLIBC)"
  if [[ "$(printf '%s\n%s\n' "$MAX_GLIBC" "$max_found" | sort -V | tail -n 1)" != "$MAX_GLIBC" ]]; then
    echo "error: $bin requires non-weak GLIBC_$max_found (exceeds allowed ceiling GLIBC_$MAX_GLIBC)" >&2
    exit 1
  fi
}

check_max_glibc "$WORK/squashfs-root/usr/bin/curvebook"
check_max_glibc "$CLI_BIN"

echo "==> AppImage AppRun smoke test passed"
