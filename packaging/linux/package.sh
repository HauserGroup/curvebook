#!/usr/bin/env bash
# Build and package CurveBook for Linux (<arch> is x86_64 or aarch64):
#
#   $DIST/curvebook-<version>-linux-<arch>.tar.gz
#
# Usage: packaging/linux/package.sh [--skip-build]
set -euo pipefail
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"
HERE="$ROOT/packaging/linux"
APP_ID=org.curvebook.CurveBook

SKIP_BUILD=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    -h | --help) sed -n '2,5p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

ARCH="${CROSS_ARCH:-$(uname -m)}"
case "$ARCH" in
  x86_64) ;;
  aarch64 | arm64) ARCH=aarch64 ;;
  *) echo "unsupported architecture $ARCH (expected x86_64 or aarch64)" >&2; exit 2 ;;
esac
BASENAME="curvebook-$VERSION-linux-$ARCH"

echo "==> CurveBook $VERSION for Linux $ARCH (tar.gz)"

stage_linux_ofl_fonts() {
  local sysroot="${1:-}"
  if [[ -n "${CURVEBOOK_FONTS_DIR:-}" ]]; then
    [[ -f "$CURVEBOOK_FONTS_DIR/fonts/manifest.txt" ]] || {
      echo "error: CURVEBOOK_FONTS_DIR ($CURVEBOOK_FONTS_DIR) missing fonts/manifest.txt" >&2
      exit 1
    }
    export CURVEBOOK_FONTS_DIR
    export CURVEBOOK_FONTS_REQUIRED=1
    return 0
  fi

  local stage_dir="$CARGO_TARGET_DIR/linux-fonts-stage"
  rm -rf "$stage_dir"

  local fam="" copyright="" ttf=""
  local -a faces=()
  if [[ -f "$sysroot/usr/share/doc/fonts-inter-variable/copyright" ]] && grep -qi 'Open Font License' "$sysroot/usr/share/doc/fonts-inter-variable/copyright"; then
    fam="Inter"
    copyright="$sysroot/usr/share/doc/fonts-inter-variable/copyright"
    for ttf in \
      "$sysroot/usr/share/fonts/truetype/inter-vf/InterVariable.ttf" \
      "$sysroot/usr/share/fonts/truetype/inter/InterVariable.ttf"; do
      if [[ -f "$ttf" ]]; then
        faces+=("$ttf")
        break
      fi
    done
  fi
  if [[ ${#faces[@]} -eq 0 ]] && [[ -f "$sysroot/usr/share/doc/fonts-inter/copyright" ]] && grep -qi 'Open Font License' "$sysroot/usr/share/doc/fonts-inter/copyright"; then
    fam="Inter"
    copyright="$sysroot/usr/share/doc/fonts-inter/copyright"
    if [[ -f "$sysroot/usr/share/fonts/truetype/inter/InterVariable.ttf" ]]; then
      faces+=("$sysroot/usr/share/fonts/truetype/inter/InterVariable.ttf")
    else
      for ttf in \
        "$sysroot/usr/share/fonts/truetype/inter/Inter-Regular.ttf" \
        "$sysroot/usr/share/fonts/truetype/inter/Inter-SemiBold.ttf" \
        "$sysroot/usr/share/fonts/truetype/inter/Inter-Bold.ttf"; do
        if [[ -f "$ttf" ]]; then faces+=("$ttf"); fi
      done
    fi
    if [[ ${#faces[@]} -eq 0 ]]; then
      for ttf in \
        "$sysroot/usr/share/fonts/opentype/inter/Inter-Regular.otf" \
        "$sysroot/usr/share/fonts/opentype/inter/Inter-SemiBold.otf" \
        "$sysroot/usr/share/fonts/opentype/inter/Inter-Bold.otf"; do
        if [[ -f "$ttf" ]]; then faces+=("$ttf"); fi
      done
    fi
  fi
  if [[ ${#faces[@]} -eq 0 ]] && [[ -f "$sysroot/usr/share/doc/fonts-noto-core/copyright" ]] && grep -qi 'Open Font License' "$sysroot/usr/share/doc/fonts-noto-core/copyright"; then
    fam="NotoSans"
    copyright="$sysroot/usr/share/doc/fonts-noto-core/copyright"
    for ttf in \
      "$sysroot/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf" \
      "$sysroot/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf"; do
      if [[ -f "$ttf" ]]; then faces+=("$ttf"); fi
    done
  fi
  if [[ ${#faces[@]} -eq 0 ]] && [[ -f "$sysroot/usr/share/doc/fonts-liberation/copyright" ]] && grep -qi 'Open Font License' "$sysroot/usr/share/doc/fonts-liberation/copyright"; then
    fam="LiberationSans"
    copyright="$sysroot/usr/share/doc/fonts-liberation/copyright"
    for ttf in \
      "$sysroot/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf" \
      "$sysroot/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf"; do
      if [[ -f "$ttf" ]]; then faces+=("$ttf"); fi
    done
  fi

  if [[ ${#faces[@]} -gt 0 ]]; then
    mkdir -p "$stage_dir/fonts/$fam"
    : >"$stage_dir/fonts/manifest.txt"
    for ttf in "${faces[@]}"; do
      cp "$ttf" "$stage_dir/fonts/$fam/$(basename "$ttf")"
      printf 'ui %s/%s\n' "$fam" "$(basename "$ttf")" >>"$stage_dir/fonts/manifest.txt"
    done
    cp "$copyright" "$stage_dir/fonts/$fam/OFL.txt"
    export CURVEBOOK_FONTS_DIR="$stage_dir"
    export CURVEBOOK_FONTS_REQUIRED=1
    export CURVEBOOK_UI_FONTS_REQUIRED=1
    echo "==> staged Linux SIL OFL UI face ($fam) at $CURVEBOOK_FONTS_DIR"
  elif [[ -n "${CURVEBOOK_FONTS_REQUIRED:-}" && "${CURVEBOOK_FONTS_REQUIRED}" != "0" ]]; then
    echo "error: CURVEBOOK_FONTS_REQUIRED=${CURVEBOOK_FONTS_REQUIRED} is set, but no installed SIL OFL UI face was found (install fonts-inter-variable, fonts-noto-core, or fonts-liberation, or set CURVEBOOK_FONTS_DIR)" >&2
    exit 1
  else
    warn "Linux: no installed SIL OFL UI face found to stage into CURVEBOOK_FONTS_DIR; falling back to host fontdb sans"
  fi
}

USER_FONTS_DIR="${CURVEBOOK_FONTS_DIR:-}"
stage_linux_ofl_fonts ""
if [[ -z "$USER_FONTS_DIR" ]]; then
  EXPORT_FONTS_STAGE="${CURVEBOOK_FONTS_DIR:-$CARGO_TARGET_DIR/linux-fonts-stage}"
  "$ROOT/packaging/fonts/stage-export-fonts.sh" --stage-dir "$EXPORT_FONTS_STAGE"
  export CURVEBOOK_FONTS_DIR="$EXPORT_FONTS_STAGE"
  export CURVEBOOK_FONTS_REQUIRED=1
fi

if [[ "$SKIP_BUILD" = 0 ]]; then
  if [[ -n "${CROSS_TARGET:-}" ]]; then
    (cd "$ROOT" && cargo build --release --locked -p curvebook -p curvebook-cli --target "$CROSS_TARGET")
  else
    (cd "$ROOT" && cargo build --release --locked -p curvebook -p curvebook-cli)
  fi
fi
BIN="$CARGO_TARGET_DIR/${CROSS_TARGET:+$CROSS_TARGET/}release"
WORK="$CARGO_TARGET_DIR/linux-package"
STAGE="$WORK/$BASENAME"
rm -rf "$WORK"

install -Dm755 "$BIN/curvebook" "$STAGE/bin/curvebook"
install -Dm755 "$BIN/curvebook-cli" "$STAGE/bin/curvebook-cli"
"${CROSS_COMPILE:-}strip" "$STAGE/bin/curvebook" "$STAGE/bin/curvebook-cli" 2>/dev/null || true
install -Dm755 "$HERE/install.sh" "$STAGE/install.sh"
install -Dm755 "$HERE/uninstall.sh" "$STAGE/uninstall.sh"
install -Dm644 "$HERE/$APP_ID.desktop" "$STAGE/share/applications/$APP_ID.desktop"
install -Dm644 "$HERE/$APP_ID.mime.xml" "$STAGE/share/mime/packages/$APP_ID.xml"
install -Dm644 "$HERE/$APP_ID.thumbnailer" "$STAGE/share/thumbnailers/$APP_ID.thumbnailer"
mkdir -p "$STAGE/share/metainfo"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@DATE@/$CURVEBOOK_BUILD_DATE/g" \
  "$HERE/$APP_ID.metainfo.xml.in" >"$STAGE/share/metainfo/$APP_ID.metainfo.xml"
mkdir -p "$STAGE/share/icons"
cp -R "$ROOT/assets/app-icon/hicolor" "$STAGE/share/icons/"
mkdir -p "$STAGE/share/doc/curvebook"
copy_docs "$STAGE/share/doc/curvebook"
copy_font_licences "$STAGE/share/doc/curvebook"

if command -v desktop-file-validate >/dev/null; then
  desktop-file-validate "$STAGE/share/applications/$APP_ID.desktop"
fi
if command -v appstreamcli >/dev/null; then
  appstreamcli validate --no-net --explain "$STAGE/share/metainfo/$APP_ID.metainfo.xml"
fi

OUT="$(cd "$DIST" && pwd)/$BASENAME.tar.gz"
rm -f "$OUT"
tar -C "$WORK" -czf "$OUT" "$BASENAME"
echo "wrote $OUT"

if [[ -z "${CROSS_TARGET:-}" ]]; then
  "$STAGE/bin/curvebook-cli" --version
elif [[ -n "${EMULATOR:-}" ]]; then
  "$EMULATOR" "$STAGE/bin/curvebook-cli" --version
fi
echo "==> done"
ls -lh "$OUT"
