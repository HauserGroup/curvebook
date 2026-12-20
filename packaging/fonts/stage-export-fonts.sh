#!/usr/bin/env bash
# Stage the pinned Liberation Sans 2.1.5 (SIL OFL 1.1) export font faces into
# <stage-dir>/fonts/LiberationSans/ and record them with the `export` role in
# <stage-dir>/fonts/manifest.txt.
#
# Usage:
#   packaging/fonts/stage-export-fonts.sh --stage-dir <dir> [--archive <path>] [--cache-dir <dir>]
#   packaging/fonts/stage-export-fonts.sh <stage-dir> [--archive <path>] [--cache-dir <dir>]
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
# shellcheck source=./export-fonts.env
. "$SCRIPT_DIR/export-fonts.env"

STAGE_DIR=""
ARCHIVE_PATH=""
CACHE_DIR="${CURVEBOOK_FONT_CACHE_DIR:-${CARGO_TARGET_DIR:-$ROOT/target}/export-fonts-cache}"

usage() {
  sed -n '2,8p' "$0"
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --stage-dir)
      [[ $# -ge 2 ]] || { echo "error: --stage-dir requires a value" >&2; exit 2; }
      STAGE_DIR="$2"
      shift 2
      ;;
    --archive)
      [[ $# -ge 2 ]] || { echo "error: --archive requires a value" >&2; exit 2; }
      ARCHIVE_PATH="$2"
      shift 2
      ;;
    --cache-dir)
      [[ $# -ge 2 ]] || { echo "error: --cache-dir requires a value" >&2; exit 2; }
      CACHE_DIR="$2"
      shift 2
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    -*)
      echo "error: unknown argument: $1" >&2
      exit 2
      ;;
    *)
      if [[ -z "$STAGE_DIR" ]]; then
        STAGE_DIR="$1"
        shift
      else
        echo "error: unexpected positional argument: $1" >&2
        exit 2
      fi
      ;;
  esac
done

if [[ -z "$STAGE_DIR" ]]; then
  echo "error: --stage-dir is required" >&2
  usage >&2
  exit 2
fi

sha256_file() {
  local file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print $1}'
  elif command -v sha256 >/dev/null 2>&1; then
    sha256 -q "$file"
  else
    echo "error: no SHA-256 tool found (need sha256sum, shasum, or sha256)" >&2
    return 1
  fi
}

verify_sha256() {
  local file="$1" expected="$2" actual
  actual="$(sha256_file "$file" | tr '[:upper:]' '[:lower:]')"
  if [[ "$actual" != "$expected" ]]; then
    echo "error: SHA-256 mismatch for $file (expected $expected, got $actual)" >&2
    return 1
  fi
}

if [[ -n "$ARCHIVE_PATH" ]]; then
  if [[ ! -f "$ARCHIVE_PATH" ]]; then
    echo "error: archive not found: $ARCHIVE_PATH" >&2
    exit 1
  fi
  verify_sha256 "$ARCHIVE_PATH" "$LIBERATION_SHA256"
else
  mkdir -p "$CACHE_DIR"
  ARCHIVE_PATH="$CACHE_DIR/$LIBERATION_ARCHIVE"
  if [[ -f "$ARCHIVE_PATH" ]]; then
    if ! verify_sha256 "$ARCHIVE_PATH" "$LIBERATION_SHA256" 2>/dev/null; then
      rm -f "$ARCHIVE_PATH"
    fi
  fi
  if [[ ! -f "$ARCHIVE_PATH" ]]; then
    if ! command -v curl >/dev/null 2>&1; then
      echo "error: curl is required to download $LIBERATION_ARCHIVE (or pass --archive <path>)" >&2
      exit 1
    fi
    tmp_dl="$(mktemp "$CACHE_DIR/.${LIBERATION_ARCHIVE}.tmp.XXXXXX")"
    trap 'rm -f "${tmp_dl:-}"' EXIT
    echo "==> downloading $LIBERATION_ARCHIVE (Liberation Sans $LIBERATION_VERSION)"
    curl -fsSL --proto '=https' --proto-redir '=https' --connect-timeout 15 --max-time 120 --retry 5 --retry-delay 2 \
      -o "$tmp_dl" "$LIBERATION_URL"
    verify_sha256 "$tmp_dl" "$LIBERATION_SHA256"
    mv -f "$tmp_dl" "$ARCHIVE_PATH"
    trap - EXIT
  fi
fi

WORK_DIR="$(mktemp -d)"
tmp_manifest=""
cleanup() {
  rm -rf "$WORK_DIR"
  if [[ -n "$tmp_manifest" ]]; then
    rm -f "$tmp_manifest"
  fi
}
trap cleanup EXIT

tar -xzf "$ARCHIVE_PATH" -C "$WORK_DIR"

SRC_DIR="$WORK_DIR/liberation-fonts-ttf-$LIBERATION_VERSION"
if [[ ! -d "$SRC_DIR" ]]; then
  echo "error: expected extracted directory $SRC_DIR not found in $ARCHIVE_PATH" >&2
  exit 1
fi

LICENSE_FILE="$SRC_DIR/LICENSE"
if [[ ! -f "$LICENSE_FILE" ]]; then
  echo "error: missing LICENSE file in $ARCHIVE_PATH" >&2
  exit 1
fi
if grep -qi 'GNU GENERAL PUBLIC LICENSE' "$LICENSE_FILE"; then
  echo "error: rejecting GPL-licensed Liberation archive (Liberation 1.x is forbidden; require SIL OFL 1.1)" >&2
  exit 1
fi
if ! grep -qi 'SIL OPEN FONT LICENSE Version 1\.1' "$LICENSE_FILE"; then
  echo "error: LICENSE in $ARCHIVE_PATH does not declare SIL Open Font License Version 1.1" >&2
  exit 1
fi

FACES=(
  "LiberationSans-Regular.ttf"
  "LiberationSans-Bold.ttf"
  "LiberationSans-Italic.ttf"
  "LiberationSans-BoldItalic.ttf"
)

if ! command -v python3 >/dev/null 2>&1; then
  echo "error: python3 is required to verify SFNT name-table versions in Liberation Sans TTFs" >&2
  exit 1
fi

python3 - "$SRC_DIR" "${FACES[@]}" <<'PY'
import pathlib
import re
import struct
import sys

src_dir = pathlib.Path(sys.argv[1])
faces = sys.argv[2:]
v2_re = re.compile(r"^(?:Version\s+)?2\.")
v1_re = re.compile(r"^(?:Version\s+)?1\.")

def read_name_versions(path: pathlib.Path) -> list[str]:
    data = path.read_bytes()
    if len(data) < 12:
        raise SystemExit(f"error: {path.name} is too small to be a valid SFNT font")
    sfnt_ver, num_tables = struct.unpack_from(">IH", data, 0)
    if sfnt_ver not in (0x00010000, 0x4F54544F):
        raise SystemExit(f"error: {path.name} has unexpected SFNT header 0x{sfnt_ver:08x}")
    name_off = None
    name_len = 0
    for i in range(num_tables):
        rec_off = 12 + i * 16
        if rec_off + 16 > len(data):
            raise SystemExit(f"error: truncated table directory in {path.name}")
        tag, _, off, length = struct.unpack_from(">4sIII", data, rec_off)
        if tag == b"name":
            name_off = off
            name_len = length
            break
    if name_off is None or name_off + 6 > len(data) or name_off + name_len > len(data):
        raise SystemExit(f"error: missing or truncated SFNT name table in {path.name}")
    _, count, str_off = struct.unpack_from(">HHH", data, name_off)
    versions: list[str] = []
    for i in range(count):
        rec_off = name_off + 6 + i * 12
        if rec_off + 12 > name_off + name_len:
            raise SystemExit(f"error: truncated name record in {path.name}")
        pid, _, _, nid, length, offset = struct.unpack_from(">HHHHHH", data, rec_off)
        if nid != 5:
            continue
        start = name_off + str_off + offset
        end = start + length
        if end > name_off + name_len:
            raise SystemExit(f"error: truncated name string in {path.name}")
        raw = data[start:end]
        text = raw.decode("utf-16-be" if pid in (0, 3) else "latin-1", errors="replace").strip()
        versions.append(text)
    return versions

for face in faces:
    ttf = src_dir / face
    if not ttf.is_file():
        raise SystemExit(f"error: missing required export face {face} in {src_dir}")
    versions = read_name_versions(ttf)
    if not versions:
        raise SystemExit(f"error: {face} has no SFNT nameID=5 version string")
    if any(v1_re.match(v) for v in versions):
        raise SystemExit(f"error: rejecting {face} with Liberation 1.x version string: {versions!r}")
    if not any(v2_re.match(v) for v in versions):
        raise SystemExit(f"error: {face} does not report SFNT version 2.x (got {versions!r})")
PY

DEST_FONT_DIR="$STAGE_DIR/fonts/LiberationSans"
mkdir -p "$DEST_FONT_DIR"
for face in "${FACES[@]}"; do
  cp "$SRC_DIR/$face" "$DEST_FONT_DIR/$face"
done
cp "$LICENSE_FILE" "$DEST_FONT_DIR/OFL.txt"

MANIFEST="$STAGE_DIR/fonts/manifest.txt"
tmp_manifest="$(mktemp "$STAGE_DIR/fonts/.manifest.txt.tmp.XXXXXX")"
if [[ -f "$MANIFEST" ]]; then
  grep -v '^export LiberationSans/' "$MANIFEST" >"$tmp_manifest" || true
else
  : >"$tmp_manifest"
fi
for face in "${FACES[@]}"; do
  printf 'export LiberationSans/%s\n' "$face" >>"$tmp_manifest"
done
mv -f "$tmp_manifest" "$MANIFEST"
tmp_manifest=""

echo "==> staged export fonts (Liberation Sans $LIBERATION_VERSION, SIL OFL 1.1) at $STAGE_DIR"
