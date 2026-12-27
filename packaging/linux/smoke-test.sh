#!/usr/bin/env bash
# Clean-VM smoke test for a built Linux release tarball: extract, launch the
# desktop executable (--headless-once) and curvebook-cli directly in an isolated
# HOME, verify non-weak GLIBC symbol ceilings when requested, and exercise
# install.sh + installed launch + uninstall.sh.
#
# Usage: packaging/linux/smoke-test.sh [--check-glibc] [--check-help] [--skip-headless] <release-dir|path/to/curvebook-linux.tar.gz>
set -euo pipefail

CHECK_GLIBC=0
CHECK_HELP=0
SKIP_HEADLESS=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    -h | --help)
      sed -n '2,7p' "$0"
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
      echo "usage: $0 [--check-glibc] [--check-help] [--skip-headless] <release-dir|path/to/curvebook-linux.tar.gz>" >&2
      exit 1
      ;;
    *)
      break
      ;;
  esac
done

if [[ $# -ne 1 ]]; then
  echo "usage: $0 [--check-glibc] [--check-help] [--skip-headless] <release-dir|path/to/curvebook-linux.tar.gz>" >&2
  exit 1
fi

TARGET="$1"
ARCH="${CROSS_ARCH:-$(uname -m)}"
case "$ARCH" in
  arm64) ARCH=aarch64 ;;
esac

if [[ -d "$TARGET" ]]; then
  shopt -s nullglob
  matches=("$TARGET"/curvebook-*-linux-"$ARCH".tar.gz)
  shopt -u nullglob
  if [[ ${#matches[@]} -ne 1 ]]; then
    echo "error: expected 1 curvebook-*-linux-$ARCH.tar.gz in $TARGET, found ${#matches[@]}" >&2
    exit 1
  fi
  ARCHIVE="${matches[0]}"
else
  ARCHIVE="$TARGET"
fi

[[ -f "$ARCHIVE" ]] || { echo "error: Linux tarball not found: $ARCHIVE" >&2; exit 1; }

ARCHIVE_ABS="$(cd "$(dirname "$ARCHIVE")" && pwd)/$(basename "$ARCHIVE")"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$WORK/extract" "$WORK/home" "$WORK/config" "$WORK/data"
echo "==> extracting $ARCHIVE"
tar -xzf "$ARCHIVE_ABS" -C "$WORK/extract"

shopt -s nullglob
roots=("$WORK/extract"/curvebook-*-linux-*)
shopt -u nullglob
if [[ ${#roots[@]} -ne 1 || ! -d "${roots[0]}" ]]; then
  echo "error: expected 1 top-level curvebook-*-linux-* directory in $ARCHIVE, found ${#roots[@]}" >&2
  exit 1
fi
ROOT_DIR="${roots[0]}"

GUI_BIN="$ROOT_DIR/bin/curvebook"
CLI_BIN="$ROOT_DIR/bin/curvebook-cli"
INSTALL_SH="$ROOT_DIR/install.sh"
UNINSTALL_SH="$ROOT_DIR/uninstall.sh"
[[ -x "$GUI_BIN" ]] || { echo "error: extracted curvebook missing or not executable: $GUI_BIN" >&2; exit 1; }
[[ -x "$CLI_BIN" ]] || { echo "error: extracted curvebook-cli missing or not executable: $CLI_BIN" >&2; exit 1; }
[[ -x "$INSTALL_SH" ]] || { echo "error: extracted install.sh missing or not executable: $INSTALL_SH" >&2; exit 1; }
[[ -x "$UNINSTALL_SH" ]] || { echo "error: extracted uninstall.sh missing or not executable: $UNINSTALL_SH" >&2; exit 1; }

echo "==> smoke-testing extracted desktop executable (curvebook --version)"
"$GUI_BIN" --version
if [[ "$CHECK_HELP" -eq 1 ]]; then
  "$GUI_BIN" --help >/dev/null
fi
if [[ "$SKIP_HEADLESS" -eq 0 ]]; then
  echo "==> smoke-testing extracted desktop executable (curvebook --headless-once)"
  HOME="$WORK/home" XDG_CONFIG_HOME="$WORK/config" XDG_DATA_HOME="$WORK/data" \
    "$GUI_BIN" --headless-once
fi

echo "==> smoke-testing extracted curvebook-cli"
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
    local dynsyms max_found
    if ! dynsyms="$(objdump -T "$bin")"; then
      echo "error: objdump -T failed on $bin" >&2
      exit 1
    fi
    max_found="$(
      printf '%s\n' "$dynsyms" \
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

  check_max_glibc "$GUI_BIN"
  check_max_glibc "$CLI_BIN"
fi

echo "==> smoke-testing install.sh and uninstall.sh in isolated HOME"
INSTALL_HOME="$WORK/install-home"
INSTALL_CONFIG="$WORK/install-config"
mkdir -p "$INSTALL_HOME" "$INSTALL_CONFIG/curvebook"
printf '{"theme":"light"}\n' >"$INSTALL_CONFIG/curvebook/preferences.json"

HOME="$INSTALL_HOME" XDG_DATA_HOME="$INSTALL_HOME/.local/share" XDG_CONFIG_HOME="$INSTALL_CONFIG" \
  "$INSTALL_SH"

INSTALLED_GUI="$INSTALL_HOME/.local/bin/curvebook"
INSTALLED_CLI="$INSTALL_HOME/.local/bin/curvebook-cli"
INSTALLED_DESKTOP="$INSTALL_HOME/.local/share/applications/org.curvebook.CurveBook.desktop"
INSTALLED_UNINSTALL="$INSTALL_HOME/.local/share/curvebook/uninstall.sh"
[[ -x "$INSTALLED_GUI" ]] || { echo "error: install.sh did not install $INSTALLED_GUI" >&2; exit 1; }
[[ -x "$INSTALLED_CLI" ]] || { echo "error: install.sh did not install $INSTALLED_CLI" >&2; exit 1; }
[[ -f "$INSTALLED_DESKTOP" ]] || { echo "error: install.sh did not install $INSTALLED_DESKTOP" >&2; exit 1; }
[[ -x "$INSTALLED_UNINSTALL" ]] || { echo "error: install.sh did not install $INSTALLED_UNINSTALL" >&2; exit 1; }
if ! grep -Fq "Exec=$INSTALLED_GUI -- %F" "$INSTALLED_DESKTOP" &&
  ! grep -Fq "Exec=\"$INSTALLED_GUI\" -- %F" "$INSTALLED_DESKTOP"; then
  echo "error: installed desktop entry did not rewrite Exec= to $INSTALLED_GUI" >&2
  exit 1
fi
if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$INSTALLED_DESKTOP"
fi

"$INSTALLED_GUI" --version
"$INSTALLED_CLI" --version
if [[ "$SKIP_HEADLESS" -eq 0 ]]; then
  HOME="$INSTALL_HOME" XDG_CONFIG_HOME="$INSTALL_CONFIG" XDG_DATA_HOME="$INSTALL_HOME/.local/share" \
    "$INSTALLED_GUI" --headless-once
fi

HOME="$INSTALL_HOME" XDG_DATA_HOME="$INSTALL_HOME/.local/share" XDG_CONFIG_HOME="$INSTALL_CONFIG" \
  "$INSTALLED_UNINSTALL"
for removed in "$INSTALLED_GUI" "$INSTALLED_CLI" "$INSTALLED_DESKTOP" "$INSTALLED_UNINSTALL" "$INSTALL_HOME/.local/share/doc/curvebook"; do
  if [[ -e "$removed" ]]; then
    echo "error: uninstall.sh left behind $removed" >&2
    exit 1
  fi
done
[[ -f "$INSTALL_CONFIG/curvebook/preferences.json" ]] || {
  echo "error: uninstall.sh removed user config $INSTALL_CONFIG/curvebook/preferences.json" >&2
  exit 1
}

echo "==> Linux tarball smoke test passed"
