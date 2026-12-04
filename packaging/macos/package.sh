#!/usr/bin/env bash
# Build, sign and (optionally) notarize the macOS release artifact:
#
#   $DIST/curvebook-<version>-macos-<arch>.dmg          CurveBook.app (with bundled curvebook-cli) on a drag-to-Applications DMG
#
# Usage: packaging/macos/package.sh [--arch universal|aarch64|x86_64] [--build-only | --skip-build] [--require-signing]
set -euo pipefail
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"
HERE="$ROOT/packaging/macos"

ARCH=universal
BUILD_ONLY=0
SKIP_BUILD=0
REQUIRE_SIGNING=0
case "${CURVEBOOK_REQUIRE_MACOS_SIGNING:-0}" in
  1 | true | TRUE | yes | YES) REQUIRE_SIGNING=1 ;;
esac
if [[ "${GITHUB_ACTIONS:-}" == "true" ]] && [[ "${ALPHA_RELEASE:-}" != "true" ]] && [[ "${GITHUB_EVENT_NAME:-}" != "schedule" ]]; then
  REQUIRE_SIGNING=1
fi
while [[ $# -gt 0 ]]; do
  case "$1" in
    --arch)
      [[ $# -ge 2 ]] || { echo "error: --arch requires a value" >&2; exit 2; }
      ARCH="$2"
      shift 2
      ;;
    --build-only) BUILD_ONLY=1; shift ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    --require-signing) REQUIRE_SIGNING=1; shift ;;
    -h | --help) sed -n '2,8p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
if [[ "$BUILD_ONLY" = 1 && "$SKIP_BUILD" = 1 ]]; then
  echo "error: cannot combine --build-only and --skip-build" >&2
  exit 2
fi
case "$ARCH" in
  universal) TARGETS=(aarch64-apple-darwin x86_64-apple-darwin) ;;
  aarch64) TARGETS=(aarch64-apple-darwin) ;;
  x86_64) TARGETS=(x86_64-apple-darwin) ;;
  *) echo "unknown --arch $ARCH" >&2; exit 2 ;;
esac

export MACOSX_DEPLOYMENT_TARGET=11.0

build_release_binaries() {
  local args=() t
  for t in "${TARGETS[@]}"; do args+=(--target "$t"); done
  # Scrub signing/notarization credentials before invoking Cargo so dependency build.rs/proc-macros never observe them (GAP-05-02).
  (
    cd "$ROOT" && env \
      -u CURVEBOOK_FONTS_DIR -u CURVEBOOK_FONTS_REQUIRED \
      -u APPLE_ID -u APPLE_PASSWORD -u APPLE_TEAM_ID \
      -u APPLE_CERTIFICATE -u APPLE_CERTIFICATE_PASSWORD \
      -u KEYCHAIN_PASSWORD -u MACOS_KEYCHAIN -u MACOS_SIGN_IDENTITY \
      cargo build --release --locked -p curvebook -p curvebook-cli "${args[@]}"
  )
}

if [[ "$BUILD_ONLY" = 1 ]]; then
  echo "==> building CurveBook $VERSION binaries for macOS ($ARCH) without signing credentials"
  build_release_binaries
  exit 0
fi

IDENTITY="${MACOS_SIGN_IDENTITY:--}"
SHORT_VERSION="${VERSION%%-*}"
WORK="$CARGO_TARGET_DIR/macos-package"
APP="$WORK/CurveBook.app"
DMG="$DIST/curvebook-$VERSION-macos-$ARCH.dmg"

NOTARIZE=0
if [[ "$IDENTITY" = "-" ]]; then
  if [[ "$REQUIRE_SIGNING" = 1 ]]; then
    echo "error: MACOS_SIGN_IDENTITY is required when signing is enforced (refusing ad-hoc signing fallback)" >&2
    exit 1
  fi
  warn "macOS: ad-hoc signing (no MACOS_SIGN_IDENTITY); artifacts are not notarized"
elif [[ -n "${APPLE_ID:-}" ]] && [[ -n "${APPLE_PASSWORD:-}" ]] && [[ -n "${APPLE_TEAM_ID:-}" ]]; then
  NOTARIZE=1
else
  if [[ "$REQUIRE_SIGNING" = 1 ]]; then
    echo "error: APPLE_ID, APPLE_PASSWORD, and APPLE_TEAM_ID are required for notarization when signing is enforced" >&2
    exit 1
  fi
  warn "macOS: APPLE_ID / APPLE_PASSWORD / APPLE_TEAM_ID incomplete; signed but not notarized"
fi

echo "==> CurveBook $VERSION for macOS ($ARCH), identity: $IDENTITY, notarize: $NOTARIZE"

if [[ "$SKIP_BUILD" = 0 ]]; then
  build_release_binaries
fi

rm -rf "$WORK"
mkdir -p "$WORK/bin"
for bin in curvebook curvebook-cli; do
  inputs=()
  for t in "${TARGETS[@]}"; do inputs+=("$CARGO_TARGET_DIR/$t/release/$bin"); done
  lipo -create -output "$WORK/bin/$bin" "${inputs[@]}"
  lipo -info "$WORK/bin/$bin"
done

sign() {
  local ts=(--timestamp)
  [[ "$IDENTITY" = "-" ]] && ts=(--timestamp=none)
  local kc=()
  [[ -n "${MACOS_KEYCHAIN:-}" ]] && kc=(--keychain "$MACOS_KEYCHAIN")
  codesign --force --sign "$IDENTITY" ${kc[@]+"${kc[@]}"} "${ts[@]}" "$@"
}

notarize() {
  local file="$1" out id status
  echo "==> notarizing $(basename "$file")"
  out="$(xcrun notarytool submit "$file" --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" \
    --team-id "$APPLE_TEAM_ID" --wait --timeout 1h --output-format json)" || true
  echo "$out"
  id="$(printf '%s' "$out" | plutil -extract id raw -o - - 2>/dev/null || true)"
  status="$(printf '%s' "$out" | plutil -extract status raw -o - - 2>/dev/null || true)"
  if [[ "$status" != "Accepted" ]]; then
    if [[ -n "$id" ]]; then
      xcrun notarytool log "$id" --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID" || true
    fi
    echo "error: notarization of $(basename "$file") failed (status: ${status:-unknown})" >&2
    exit 1
  fi
}

stapler_retry() {
  local try op="$1" target="$2"
  for try in 1 2 3 4; do
    xcrun stapler "$op" "$target" && return 0
    [[ "$try" = 4 ]] && break
    sleep $((try * 20))
  done
  echo "error: stapler $op $(basename "$target") failed 4 times" >&2
  exit 1
}

echo "==> assembling $APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$WORK/bin/curvebook" "$APP/Contents/MacOS/curvebook"
cp "$WORK/bin/curvebook-cli" "$APP/Contents/MacOS/curvebook-cli"
cp "$ROOT/assets/app-icon/curvebook.icns" "$APP/Contents/Resources/curvebook.icns"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@SHORT_VERSION@/$SHORT_VERSION/g" \
  -e "s/@BUILD_SHA@/${CURVEBOOK_BUILD_SHA:-unknown}/g" \
  "$HERE/Info.plist.in" >"$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
printf 'APPL????' >"$APP/Contents/PkgInfo"
copy_docs "$APP/Contents/Resources"

sign --options runtime --entitlements "$HERE/entitlements.plist" "$APP/Contents/MacOS/curvebook-cli"
sign --options runtime --entitlements "$HERE/entitlements.plist" "$APP/Contents/MacOS/curvebook"
sign --options runtime --entitlements "$HERE/entitlements.plist" "$APP"
codesign --verify --strict --deep --verbose=2 "$APP"

if [[ "$NOTARIZE" = 1 ]]; then
  ditto -c -k --keepParent "$APP" "$WORK/CurveBook-notarize.zip"
  notarize "$WORK/CurveBook-notarize.zip"
  stapler_retry staple "$APP"
  stapler_retry validate "$APP"
  spctl --assess --type execute -vvv "$APP"
fi

echo "==> building $DMG"
STAGE="$WORK/dmg"
mkdir -p "$STAGE"
ditto "$APP" "$STAGE/CurveBook.app"
ln -s /Applications "$STAGE/Applications"
if [[ -f "$HERE/dmg/background.tiff" ]] && [[ -f "$HERE/dmg/DS_Store" ]]; then
  mkdir -p "$STAGE/.background"
  cp "$HERE/dmg/background.tiff" "$STAGE/.background/background.tiff"
  cp "$HERE/dmg/DS_Store" "$STAGE/.DS_Store"
fi
HAS_VOL_ICON=0
if [[ -f "$HERE/dmg/VolumeIcon.icns" ]]; then
  cp "$HERE/dmg/VolumeIcon.icns" "$STAGE/.VolumeIcon.icns"
  HAS_VOL_ICON=1
fi
rm -f "$DMG"
hdiutil_retry() {
  local what="$1" attempt
  shift
  for attempt in 1 2 3 4 5; do
    if hdiutil "$@"; then return 0; fi
    [[ "$attempt" = 5 ]] && { echo "hdiutil $what failed 5 times" >&2; return 1; }
    sleep $((attempt * 10))
  done
}
if [[ "$HAS_VOL_ICON" = 1 ]]; then
  RW_DMG="$WORK/curvebook-rw.dmg"
  VOL_MNT="$WORK/dmg-vol"
  rm -rf "$RW_DMG" "$VOL_MNT"
  mkdir -p "$VOL_MNT"
  # Create a read-write HFS+ image so we can enable the HasCustomIcon flag on the volume root only
  # (never touching CurveBook.app), remove macOS attach noise, and convert to compressed UDZO.
  hdiutil_retry create create -srcfolder "$STAGE" -volname "CurveBook" -fs HFS+ -format UDRW -ov "$RW_DMG"
  hdiutil_retry attach attach -nobrowse -noautoopen -readwrite -mountpoint "$VOL_MNT" "$RW_DMG" >/dev/null
  set_custom_icon_flag() {
    if command -v SetFile >/dev/null; then
      SetFile -a C "$1"
    else
      xattr -wx com.apple.FinderInfo 0000000000000000040000000000000000000000000000000000000000000000 "$1"
    fi
  }
  if ! set_custom_icon_flag "$VOL_MNT"; then
    hdiutil detach "$VOL_MNT" -quiet 2>/dev/null || hdiutil detach "$VOL_MNT" -force -quiet 2>/dev/null || true
    exit 1
  fi
  rm -rf "$VOL_MNT/.fseventsd" "$VOL_MNT/.Trashes" "$VOL_MNT/.Spotlight-V100" 2>/dev/null || true
  hdiutil_retry detach detach "$VOL_MNT" >/dev/null
  hdiutil_retry convert convert "$RW_DMG" -format UDZO -imagekey zlib-level=9 -ov -o "$DMG"
  rm -f "$RW_DMG"
else
  hdiutil_retry create create -srcfolder "$STAGE" -volname "CurveBook" -fs HFS+ -format UDZO -imagekey zlib-level=9 -ov "$DMG"
fi
sign "$DMG"
codesign --verify --strict --verbose=2 "$DMG"
DMG_CHECK="$WORK/dmg-check"
rm -rf "$DMG_CHECK"
mkdir -p "$DMG_CHECK"
hdiutil_retry attach attach -nobrowse -noautoopen -readonly -mountpoint "$DMG_CHECK" "$DMG" >/dev/null
if ! codesign --verify --strict --deep --verbose=2 "$DMG_CHECK/CurveBook.app"; then
  hdiutil detach "$DMG_CHECK" -quiet 2>/dev/null || hdiutil detach "$DMG_CHECK" -force -quiet 2>/dev/null || true
  exit 1
fi
hdiutil_retry detach detach "$DMG_CHECK" >/dev/null
if [[ "$NOTARIZE" = 1 ]]; then
  notarize "$DMG"
  stapler_retry staple "$DMG"
  stapler_retry validate "$DMG"
  spctl --assess --type open --context context:primary-signature -vvv "$DMG"
fi

env \
  -u APPLE_ID -u APPLE_PASSWORD -u APPLE_TEAM_ID \
  -u APPLE_CERTIFICATE -u APPLE_CERTIFICATE_PASSWORD \
  -u KEYCHAIN_PASSWORD -u MACOS_KEYCHAIN -u MACOS_SIGN_IDENTITY \
  "$APP/Contents/MacOS/curvebook-cli" --version
echo "==> done"
ls -lh "$DMG"
