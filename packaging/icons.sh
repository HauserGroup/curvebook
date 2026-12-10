#!/usr/bin/env bash
# Regenerate rasterized/platform icons in assets/app-icon/ from curvebook.svg, curvebook-small.svg,
# and source/approved-seven-pane.png (for the pure-white Apple squircle macOS app icon).
# Requires: resvg, rsvg-convert, inkscape, or magick; python3; and cargo (for xtask ico).
set -euo pipefail
# shellcheck source=env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

ICON_DIR="$ROOT/assets/app-icon"
SVG="$ICON_DIR/curvebook.svg"
SMALL_SVG="$ICON_DIR/curvebook-small.svg"
APP_ID="org.curvebook.CurveBook"

render_svg() {
  local svg="$1" size="$2" out="$3" density
  mkdir -p "$(dirname "$out")"
  if command -v resvg >/dev/null; then
    resvg -w "$size" -h "$size" "$svg" "$out" </dev/null
  elif command -v rsvg-convert >/dev/null; then
    rsvg-convert -w "$size" -h "$size" "$svg" -o "$out" </dev/null
  elif command -v inkscape >/dev/null; then
    inkscape --export-type=png --export-width="$size" --export-height="$size" --export-filename="$out" "$svg" </dev/null
  elif command -v magick >/dev/null; then
    density="$(awk -v size="$size" 'BEGIN { print size * 96 / 512 }')"
    magick -background none -density "$density" "MSVG:$svg" -resize "${size}x${size}" "PNG32:$out" </dev/null
  else
    echo "error: need resvg, rsvg-convert, inkscape, or magick to render $svg" >&2
    exit 1
  fi
}

render_svg "$SVG" 1024 "$ICON_DIR/curvebook-1024.png"

for sz in 16 22 24 32 48 64 96 128 256 512; do
  render_svg "$SVG" "$sz" "$ICON_DIR/hicolor/${sz}x${sz}/apps/${APP_ID}.png"
done
mkdir -p "$ICON_DIR/hicolor/scalable/apps"
cp "$SMALL_SVG" "$ICON_DIR/hicolor/scalable/apps/${APP_ID}.svg"

(cd "$ROOT" && cargo run --locked -p xtask -- ico "$ICON_DIR/curvebook.ico" \
  "$ICON_DIR/hicolor/16x16/apps/${APP_ID}.png" \
  "$ICON_DIR/hicolor/24x24/apps/${APP_ID}.png" \
  "$ICON_DIR/hicolor/32x32/apps/${APP_ID}.png" \
  "$ICON_DIR/hicolor/48x48/apps/${APP_ID}.png" \
  "$ICON_DIR/hicolor/64x64/apps/${APP_ID}.png" \
  "$ICON_DIR/hicolor/128x128/apps/${APP_ID}.png" \
  "$ICON_DIR/hicolor/256x256/apps/${APP_ID}.png")

# macOS uses a pure-white Apple continuous-curvature squircle (824/1024 grid) with the trimmed
# seven-pane logo filling the tile, rendered into curvebook-macos-512.png and curvebook.icns.
python3 "$ROOT/packaging/macos/render-macos-icon.py"
echo "icons: updated $ICON_DIR"
