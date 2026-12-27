#!/bin/sh
# Uninstall CurveBook files installed by install.sh.
# Leaves user projects, saved settings, and recovery data untouched.
#
# Usage: ./uninstall.sh [--prefix <dir>] [--dry-run] [-h|--help]
set -eu

APP_ID="org.curvebook.CurveBook"

PREFIX=""
CUSTOM_PREFIX=0
DRY_RUN=0

usage() {
  cat <<'EOF'
Uninstall CurveBook files installed by install.sh.

Usage:
  ./uninstall.sh [--prefix <dir>] [--dry-run] [-h|--help]

Options:
  --prefix <dir>   Uninstall from <dir>/bin and <dir>/share
                   (default: $HOME/.local, using $XDG_DATA_HOME if set)
  --dry-run        Print planned removals without modifying files
  -h, --help       Show this help message
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    -h | --help)
      usage
      exit 0
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    --prefix)
      if [ $# -lt 2 ] || [ -z "$2" ]; then
        echo "error: --prefix requires a non-empty directory argument" >&2
        exit 2
      fi
      PREFIX="$2"
      CUSTOM_PREFIX=1
      shift 2
      ;;
    --prefix=*)
      PREFIX="${1#--prefix=}"
      if [ -z "$PREFIX" ]; then
        echo "error: --prefix requires a non-empty directory argument" >&2
        exit 2
      fi
      CUSTOM_PREFIX=1
      shift
      ;;
    *)
      echo "error: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [ "$CUSTOM_PREFIX" -eq 0 ]; then
  if [ -z "${HOME:-}" ]; then
    echo "error: HOME is not set; pass --prefix <dir>" >&2
    exit 2
  fi
  PREFIX="${HOME%/}/.local"
  BIN_DIR="$PREFIX/bin"
  DATA_DIR="${XDG_DATA_HOME:-$PREFIX/share}"
  DATA_DIR="${DATA_DIR%/}"
else
  if [ "$PREFIX" != "/" ]; then
    PREFIX="${PREFIX%/}"
  fi
  BIN_DIR="${PREFIX%/}/bin"
  DATA_DIR="${PREFIX%/}/share"
fi

NL='
'
case "$BIN_DIR$DATA_DIR" in
  *"$NL"*)
    echo "error: uninstall path must not contain newlines" >&2
    exit 2
    ;;
esac

remove_file() {
  if [ -e "$1" ] || [ -L "$1" ]; then
    if [ "$DRY_RUN" -eq 1 ]; then
      printf 'Would remove %s\n' "$1"
    else
      rm -f "$1"
    fi
  fi
}

remove_file "$BIN_DIR/curvebook"
remove_file "$BIN_DIR/curvebook-cli"
remove_file "$DATA_DIR/applications/$APP_ID.desktop"
remove_file "$DATA_DIR/metainfo/$APP_ID.metainfo.xml"
remove_file "$DATA_DIR/mime/packages/$APP_ID.xml"
remove_file "$DATA_DIR/thumbnailers/$APP_ID.thumbnailer"

if [ -d "$DATA_DIR/icons/hicolor" ]; then
  for size_dir in "$DATA_DIR/icons/hicolor"/*; do
    [ -d "$size_dir/apps" ] || continue
    remove_file "$size_dir/apps/$APP_ID.png"
    remove_file "$size_dir/apps/$APP_ID.svg"
  done
fi

if [ -d "$DATA_DIR/doc/curvebook" ]; then
  if [ "$DRY_RUN" -eq 1 ]; then
    printf 'Would remove %s/doc/curvebook/\n' "$DATA_DIR"
  else
    rm -rf "$DATA_DIR/doc/curvebook"
  fi
fi

remove_file "$DATA_DIR/curvebook/uninstall.sh"
if [ "$DRY_RUN" -eq 0 ] && [ -d "$DATA_DIR/curvebook" ]; then
  rmdir "$DATA_DIR/curvebook" 2>/dev/null || true
fi

if [ "$DRY_RUN" -eq 0 ]; then
  if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$DATA_DIR/applications" ]; then
    update-desktop-database "$DATA_DIR/applications" >/dev/null 2>&1 || true
  fi
  if command -v update-mime-database >/dev/null 2>&1 && [ -d "$DATA_DIR/mime" ]; then
    update-mime-database "$DATA_DIR/mime" >/dev/null 2>&1 || true
  fi
  if command -v gtk-update-icon-cache >/dev/null 2>&1 && [ -d "$DATA_DIR/icons/hicolor" ]; then
    gtk-update-icon-cache -q -t -f "$DATA_DIR/icons/hicolor" >/dev/null 2>&1 || true
  fi
  printf 'Uninstalled CurveBook from %s and %s.\n' "$BIN_DIR" "$DATA_DIR"
  printf 'Your saved projects and settings were left untouched.\n'
fi
