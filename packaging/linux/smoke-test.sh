#!/usr/bin/env bash
# Clean-VM smoke test for a built Linux AppImage: extract, launch the desktop
# executable with --headless-once in an isolated HOME, verify curvebook-cli,
# and optionally check AppRun --help and non-weak GLIBC symbol ceilings.
#
# Usage: packaging/linux/smoke-test.sh [--check-glibc] [--check-help] [--skip-headless] <release-dir|path/to/CurveBook.AppImage>
set -euo pipefail

CHECK_GLIBC=0
CHECK_HELP=0
SKIP_HEADLESS=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    -h | --help)
      sed -n '2,6p' "$0"
      exit 0
      ;;
    --check-glibc)
      CHECK_GLIBC=1
      shift
      ;;
    --check-help)
      CHECK_HELP=1
      shift
      ;;
    --skip-headless)
      SKIP_HEADLESS=1
      shift
      ;;
    --)
      shift
      break
      ;;
    -*)
      echo "error: unknown option: $1" >&2
      echo "usage: $0 [--check-glibc] [--check-help] [--skip-headless] <release-dir|path/to/CurveBook.AppImage>" >&2
      exit 1
      ;;
    *)
      break
      ;;
  esac
done

if [[ $# -ne 1 ]]; then
  echo "usage: $0 [--check-glibc] [--check-help] [--skip-headless] <release-dir|path/to/CurveBook.AppImage>" >&2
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

echo "==> smoke-testing desktop executable (AppRun --version)"
"$APPRUN" --version
if [[ "$CHECK_HELP" -eq 1 ]]; then
  "$APPRUN" --help >/dev/null
fi
if [[ "$SKIP_HEADLESS" -eq 0 ]]; then
  echo "==> smoke-testing desktop executable (AppRun --headless-once)"
  HOME="$WORK/home" XDG_CONFIG_HOME="$WORK/config" XDG_DATA_HOME="$WORK/data" \
    "$APPRUN" --headless-once
fi

echo "==> smoke-testing bundled curvebook-cli"
"$CLI_BIN" --version
"$CLI_BIN" --help >/dev/null

if [[ "$CHECK_GLIBC" -eq 1 ]]; then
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
fi

echo "==> Linux AppImage smoke test passed"
