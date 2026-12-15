#!/bin/sh
# Install CurveBook desktop app, curvebook-cli, icons, and file associations
# from an extracted Linux release archive. Defaults to ~/.local (no sudo).
#
# Usage: ./install.sh [--prefix <dir>] [--dry-run] [-h|--help]
set -eu

APP_ID="org.curvebook.CurveBook"
SCRIPT_DIR="$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)"

PREFIX=""
CUSTOM_PREFIX=0
DRY_RUN=0

usage() {
  cat <<'EOF'
Install CurveBook for Linux from an extracted release archive.

Usage:
  ./install.sh [--prefix <dir>] [--dry-run] [-h|--help]

Options:
  --prefix <dir>   Install into <dir>/bin and <dir>/share
                   (default: $HOME/.local, using $XDG_DATA_HOME if set)
  --dry-run        Print planned destinations without modifying files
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
    echo "error: install path must not contain newlines" >&2
    exit 2
    ;;
esac

for req in \
  "$SCRIPT_DIR/bin/curvebook" \
  "$SCRIPT_DIR/bin/curvebook-cli" \
  "$SCRIPT_DIR/share/applications/$APP_ID.desktop" \
  "$SCRIPT_DIR/share/metainfo/$APP_ID.metainfo.xml" \
  "$SCRIPT_DIR/share/mime/packages/$APP_ID.xml" \
  "$SCRIPT_DIR/share/thumbnailers/$APP_ID.thumbnailer" \
  "$SCRIPT_DIR/uninstall.sh"
do
  if [ ! -f "$req" ]; then
    echo "error: expected release file missing: $req" >&2
    exit 1
  fi
done

if [ "$DRY_RUN" -eq 1 ]; then
  printf 'Would install CurveBook:\n'
  printf '  Binaries:   %s/curvebook, %s/curvebook-cli\n' "$BIN_DIR" "$BIN_DIR"
  printf '  Desktop:    %s/applications/%s.desktop\n' "$DATA_DIR" "$APP_ID"
  printf '  MIME/Meta:  %s/mime/packages/%s.xml, %s/metainfo/%s.metainfo.xml\n' "$DATA_DIR" "$APP_ID" "$DATA_DIR" "$APP_ID"
  printf '  Thumbnailer:%s/thumbnailers/%s.thumbnailer\n' "$DATA_DIR" "$APP_ID"
  printf '  Icons:      %s/icons/hicolor/\n' "$DATA_DIR"
  printf '  Docs:       %s/doc/curvebook/\n' "$DATA_DIR"
  printf '  Uninstaller:%s/curvebook/uninstall.sh\n' "$DATA_DIR"
  exit 0
fi

install -d \
  "$BIN_DIR" \
  "$DATA_DIR/applications" \
  "$DATA_DIR/metainfo" \
  "$DATA_DIR/mime/packages" \
  "$DATA_DIR/thumbnailers" \
  "$DATA_DIR/doc/curvebook" \
  "$DATA_DIR/curvebook"

install -m 755 "$SCRIPT_DIR/bin/curvebook" "$BIN_DIR/curvebook"
install -m 755 "$SCRIPT_DIR/bin/curvebook-cli" "$BIN_DIR/curvebook-cli"

DESKTOP_TMP="$DATA_DIR/applications/$APP_ID.desktop.tmp.$$"
trap 'rm -f "$DESKTOP_TMP"' EXIT
EXEC_BIN="$BIN_DIR/curvebook" awk '
  function escape_tryexec(s,    i, c, out) {
    out = ""
    for (i = 1; i <= length(s); i++) {
      c = substr(s, i, 1)
      if (c == "\\") out = out "\\\\"
      else if (c == "\t") out = out "\\t"
      else out = out c
    }
    return out
  }
  function escape_exec(s,    i, c, out) {
    if (s !~ /[ \t"'\''\\><~|&;$*?#()%`]/) {
      return s
    }
    out = ""
    for (i = 1; i <= length(s); i++) {
      c = substr(s, i, 1)
      if (c == "\\") out = out "\\\\\\\\"
      else if (c == "\"") out = out "\\\\\""
      else if (c == "`") out = out "\\\\`"
      else if (c == "$") out = out "\\\\$"
      else if (c == "%") out = out "%%"
      else out = out c
    }
    return "\"" out "\""
  }
  BEGIN {
    exec_bin = ENVIRON["EXEC_BIN"]
    eb = escape_exec(exec_bin)
    tb = escape_tryexec(exec_bin)
  }
  $0 == "Exec=curvebook -- %F" || $0 == "Exec=curvebook %F" { print "Exec=" eb " -- %F"; next }
  $0 == "TryExec=curvebook" { print "TryExec=" tb; next }
  $0 == "Exec=curvebook --new-instance" { print "Exec=" eb " --new-instance"; next }
  { print }
' "$SCRIPT_DIR/share/applications/$APP_ID.desktop" >"$DESKTOP_TMP"
chmod 644 "$DESKTOP_TMP"
mv -f "$DESKTOP_TMP" "$DATA_DIR/applications/$APP_ID.desktop"
trap - EXIT

install -m 644 "$SCRIPT_DIR/share/metainfo/$APP_ID.metainfo.xml" "$DATA_DIR/metainfo/$APP_ID.metainfo.xml"
install -m 644 "$SCRIPT_DIR/share/mime/packages/$APP_ID.xml" "$DATA_DIR/mime/packages/$APP_ID.xml"

THUMB_TMP="$DATA_DIR/thumbnailers/$APP_ID.thumbnailer.tmp.$$"
trap 'rm -f "$THUMB_TMP"' EXIT
EXEC_CLI="$BIN_DIR/curvebook-cli" awk '
  function escape_tryexec(s,    i, c, out) {
    out = ""
    for (i = 1; i <= length(s); i++) {
      c = substr(s, i, 1)
      if (c == "\\") out = out "\\\\"
      else if (c == "\t") out = out "\\t"
      else out = out c
    }
    return out
  }
  function escape_exec(s,    i, c, out) {
    if (s !~ /[ \t"'\''\\><~|&;$*?#()%`]/) {
      return s
    }
    out = ""
    for (i = 1; i <= length(s); i++) {
      c = substr(s, i, 1)
      if (c == "\\") out = out "\\\\\\\\"
      else if (c == "\"") out = out "\\\\\""
      else if (c == "`") out = out "\\\\`"
      else if (c == "$") out = out "\\\\$"
      else if (c == "%") out = out "%%"
      else out = out c
    }
    return "\"" out "\""
  }
  BEGIN {
    exec_cli = ENVIRON["EXEC_CLI"]
    eb = escape_exec(exec_cli)
    tb = escape_tryexec(exec_cli)
  }
  $0 == "Exec=curvebook-cli thumbnail --size %s %i %o" { print "Exec=" eb " thumbnail --size %s %i %o"; next }
  $0 == "TryExec=curvebook-cli" { print "TryExec=" tb; next }
  { print }
' "$SCRIPT_DIR/share/thumbnailers/$APP_ID.thumbnailer" >"$THUMB_TMP"
chmod 644 "$THUMB_TMP"
mv -f "$THUMB_TMP" "$DATA_DIR/thumbnailers/$APP_ID.thumbnailer"
trap - EXIT

if [ -d "$SCRIPT_DIR/share/icons/hicolor" ]; then
  for size_dir in "$SCRIPT_DIR/share/icons/hicolor"/*; do
    [ -d "$size_dir/apps" ] || continue
    size_name="$(basename -- "$size_dir")"
    install -d "$DATA_DIR/icons/hicolor/$size_name/apps"
    for icon in "$size_dir/apps/$APP_ID".png "$size_dir/apps/$APP_ID".svg; do
      [ -f "$icon" ] || continue
      install -m 644 "$icon" "$DATA_DIR/icons/hicolor/$size_name/apps/$(basename -- "$icon")"
    done
  done
fi

if [ -d "$SCRIPT_DIR/share/doc/curvebook" ]; then
  rm -rf "$DATA_DIR/doc/curvebook"
  install -d "$DATA_DIR/doc/curvebook"
  cp -R "$SCRIPT_DIR/share/doc/curvebook/." "$DATA_DIR/doc/curvebook/"
fi

install -m 755 "$SCRIPT_DIR/uninstall.sh" "$DATA_DIR/curvebook/uninstall.sh"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$DATA_DIR/applications" >/dev/null 2>&1 || true
fi
if command -v update-mime-database >/dev/null 2>&1; then
  update-mime-database "$DATA_DIR/mime" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f "$DATA_DIR/icons/hicolor" >/dev/null 2>&1 || true
fi

printf 'Installed CurveBook into %s and %s.\n' "$BIN_DIR" "$DATA_DIR"
if [ "$CUSTOM_PREFIX" -eq 1 ]; then
  printf 'To uninstall later: %s/curvebook/uninstall.sh --prefix "%s"\n' "$DATA_DIR" "$PREFIX"
else
  printf 'To uninstall later: %s/curvebook/uninstall.sh\n' "$DATA_DIR"
fi

case ":${PATH:-}:" in
  *":$BIN_DIR:"*) ;;
  *)
    printf '\nNote: %s is not on your current PATH.\n' "$BIN_DIR"
    printf 'To run curvebook-cli from Terminal, add this line to ~/.profile or ~/.bashrc:\n'
    printf '  export PATH="%s:%s"\n' "$BIN_DIR" "\$PATH"
    ;;
esac
