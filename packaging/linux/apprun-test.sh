#!/usr/bin/env bash
# Extract a Linux AppImage via --appimage-extract, smoke-run --version/--help,
# and verify non-weak GLIBC symbol ceilings (delegates to smoke-test.sh).
#
# Usage: packaging/linux/apprun-test.sh [path/to/CurveBook.AppImage]
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=../env.sh
. "$SCRIPT_DIR/../env.sh"

case "${1:-}" in
  -h | --help)
    sed -n '2,5p' "$0"
    exit 0
    ;;
esac

ARCH="${CROSS_ARCH:-$(uname -m)}"
case "$ARCH" in
  arm64) ARCH=aarch64 ;;
esac

export CURVEBOOK_MAX_GLIBC="${CURVEBOOK_MAX_GLIBC:-2.39}"
APPIMAGE="${1:-$DIST/curvebook-$VERSION-linux-$ARCH.AppImage}"
exec "$SCRIPT_DIR/smoke-test.sh" --skip-headless --check-help --check-glibc "$APPIMAGE"
