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
    -h | --help) sed -n '2,6p' "$0"; exit 0 ;;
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

stage_export_fonts() {
  if [[ -n "${CURVEBOOK_FONTS_DIR:-}" ]]; then
    [[ -f "$CURVEBOOK_FONTS_DIR/fonts/manifest.txt" ]] || {
      echo "error: CURVEBOOK_FONTS_DIR ($CURVEBOOK_FONTS_DIR) missing fonts/manifest.txt" >&2
      exit 1
    }
  else
    local stage_dir="$CARGO_TARGET_DIR/export-fonts-stage"
    env \
      -u APPLE_ID -u APPLE_PASSWORD -u APPLE_TEAM_ID \
      -u APPLE_CERTIFICATE -u APPLE_CERTIFICATE_PASSWORD \
      -u KEYCHAIN_PASSWORD -u MACOS_KEYCHAIN -u MACOS_SIGN_IDENTITY \
      "$ROOT/packaging/fonts/stage-export-fonts.sh" --stage-dir "$stage_dir"
    export CURVEBOOK_FONTS_DIR="$stage_dir"
  fi
  export CURVEBOOK_FONTS_REQUIRED=1
}

build_release_binaries() {
  local args=() t
  for t in "${TARGETS[@]}"; do args+=(--target "$t"); done
  stage_export_fonts
  # Scrub signing/notarization credentials before invoking Cargo so dependency build.rs/proc-macros never observe them (GAP-05-02).
  (
    cd "$ROOT" && env \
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
SHORT_VERSION="${SHORT_VERSION%%+*}"
BUILD_SHA="${CURVEBOOK_BUILD_SHA:-unknown}"
if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$ ]]; then
  echo "error: invalid VERSION '$VERSION'" >&2
  exit 2
fi
if [[ ! "$SHORT_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "error: invalid SHORT_VERSION '$SHORT_VERSION'" >&2
  exit 2
fi
if [[ ! "$BUILD_SHA" =~ ^[0-9A-Za-z._-]+$ ]]; then
  echo "error: invalid CURVEBOOK_BUILD_SHA '$BUILD_SHA'" >&2
  exit 2
fi
WORK="$CARGO_TARGET_DIR/macos-package"
APP="$WORK/CurveBook.app"
DMG="$DIST/curvebook-$VERSION-macos-$ARCH.dmg"

MOUNT_POINTS=()
NOTARY_PROFILE=""
cleanup() {
  local mp
  for mp in "${MOUNT_POINTS[@]+"${MOUNT_POINTS[@]}"}"; do
    if [[ -d "$mp" ]]; then
      hdiutil detach "$mp" -quiet 2>/dev/null || hdiutil detach "$mp" -force -quiet 2>/dev/null || true
    fi
  done
  if [[ -n "$NOTARY_PROFILE" ]]; then
    local kc=()
    [[ -n "${MACOS_KEYCHAIN:-}" ]] && kc=("$MACOS_KEYCHAIN")
    security delete-generic-password -l "$NOTARY_PROFILE" ${kc[@]+"${kc[@]}"} >/dev/null 2>&1 || true
  fi
}
trap cleanup EXIT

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
WANT_ARCHS=""
case "$ARCH" in
  universal) WANT_ARCHS="arm64 x86_64" ;;
  aarch64) WANT_ARCHS="arm64" ;;
  x86_64) WANT_ARCHS="x86_64" ;;
esac
for bin in curvebook curvebook-cli; do
  inputs=()
  for t in "${TARGETS[@]}"; do inputs+=("$CARGO_TARGET_DIR/$t/release/$bin"); done
  if [[ "${#inputs[@]}" -eq 1 ]]; then
    cp "${inputs[0]}" "$WORK/bin/$bin"
  else
    lipo -create -output "$WORK/bin/$bin" "${inputs[@]}"
  fi
  lipo -info "$WORK/bin/$bin"
  have_archs="$(lipo -archs "$WORK/bin/$bin" | tr '[:space:]' '\n' | awk 'NF' | sort | paste -sd ' ' -)"
  if [[ "$have_archs" != "$WANT_ARCHS" ]]; then
    echo "error: $bin architectures mismatch (want: $WANT_ARCHS, has: $have_archs)" >&2
    exit 1
  fi
done

sign() {
  local ts=(--timestamp)
  [[ "$IDENTITY" = "-" ]] && ts=(--timestamp=none)
  local kc=()
  [[ -n "${MACOS_KEYCHAIN:-}" ]] && kc=(--keychain "$MACOS_KEYCHAIN")
  codesign --force --sign "$IDENTITY" ${kc[@]+"${kc[@]}"} "${ts[@]}" "$@"
}

ensure_notary_profile() {
  if [[ -n "$NOTARY_PROFILE" ]]; then
    return 0
  fi
  local profile="curvebook-notary-$$"
  local kc=()
  [[ -n "${MACOS_KEYCHAIN:-}" ]] && kc=(--keychain "$MACOS_KEYCHAIN")
  # Store credentials in a temporary keychain profile so long-running notarytool
  # submit/log invocations never expose APPLE_PASSWORD on their command line.
  xcrun notarytool store-credentials "$profile" \
    --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID" \
    ${kc[@]+"${kc[@]}"} >/dev/null
  NOTARY_PROFILE="$profile"
}

notarize() {
  local file="$1" out id status
  local kc=()
  [[ -n "${MACOS_KEYCHAIN:-}" ]] && kc=(--keychain "$MACOS_KEYCHAIN")
  ensure_notary_profile
  echo "==> notarizing $(basename "$file")"
  out="$(xcrun notarytool submit "$file" --keychain-profile "$NOTARY_PROFILE" \
    ${kc[@]+"${kc[@]}"} --wait --timeout 1h --output-format json)" || true
  echo "$out"
  id="$(printf '%s' "$out" | plutil -extract id raw -o - - 2>/dev/null || true)"
  status="$(printf '%s' "$out" | plutil -extract status raw -o - - 2>/dev/null || true)"
  if [[ "$status" != "Accepted" ]]; then
    if [[ -n "$id" ]]; then
      xcrun notarytool log "$id" --keychain-profile "$NOTARY_PROFILE" ${kc[@]+"${kc[@]}"} || true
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
python3 -I - "$HERE/Info.plist.in" "$APP/Contents/Info.plist" "$VERSION" "$SHORT_VERSION" "$BUILD_SHA" <<'PYEOF'
import plistlib
import sys
from pathlib import Path

src, dst, version, short_version, build_sha = sys.argv[1:6]
with Path(src).open("rb") as fh:
    plist = plistlib.load(fh)
plist["CFBundleShortVersionString"] = short_version
plist["CFBundleVersion"] = short_version
plist["CurveBookVersion"] = version
plist["CurveBookBuildSHA"] = build_sha
with Path(dst).open("wb") as fh:
    plistlib.dump(plist, fh, fmt=plistlib.FMT_XML, sort_keys=False)
PYEOF
plutil -lint "$APP/Contents/Info.plist"
printf 'APPL????' >"$APP/Contents/PkgInfo"
copy_docs "$APP/Contents/Resources"
stage_export_fonts
copy_font_licences "$APP/Contents/Resources"

# codesign --strict rejects extended attributes such as com.apple.FinderInfo or resource forks;
# clear detritus before signing and do not write xattrs onto $APP afterwards.
xattr -cr "$APP"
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
  MOUNT_POINTS+=("$VOL_MNT")
  set_custom_icon_flag() {
    if command -v SetFile >/dev/null; then
      SetFile -a C "$1"
    else
      xattr -wx com.apple.FinderInfo 0000000000000000040000000000000000000000000000000000000000000000 "$1"
    fi
  }
  set_custom_icon_flag "$VOL_MNT"
  rm -rf "$VOL_MNT/.fseventsd" "$VOL_MNT/.Trashes" "$VOL_MNT/.Spotlight-V100" 2>/dev/null || true
  hdiutil_retry detach detach "$VOL_MNT" >/dev/null
  hdiutil_retry convert convert "$RW_DMG" -format UDZO -imagekey zlib-level=9 -ov -o "$DMG"
  rm -f "$RW_DMG"
else
  hdiutil_retry create create -srcfolder "$STAGE" -volname "CurveBook" -fs HFS+ -format UDZO -imagekey zlib-level=9 -ov "$DMG"
fi
sign "$DMG"
codesign --verify --strict --verbose=2 "$DMG"
verify_dmg_app() {
  local dmg="$1" mount="$WORK/dmg-check" copy="$WORK/dmg-check-copy" rc=0
  rm -rf "$mount" "$copy"
  mkdir -p "$mount" "$copy"
  hdiutil_retry attach attach -nobrowse -noautoopen -readonly -mountpoint "$mount" "$dmg" >/dev/null
  MOUNT_POINTS+=("$mount")
  echo "==> strict signature check of CurveBook.app inside $(basename "$dmg")"
  codesign --verify --deep --strict --verbose=2 "$mount/CurveBook.app" || rc=1
  if [[ "$rc" = 0 ]]; then
    ditto "$mount/CurveBook.app" "$copy/CurveBook.app" || rc=1
  fi
  if [[ "$rc" = 0 ]]; then
    echo "==> strict signature check of a ditto copy of CurveBook.app"
    codesign --verify --deep --strict --verbose=2 "$copy/CurveBook.app" || rc=1
  fi
  if [[ "$rc" = 0 ]] && [[ "$NOTARIZE" = 1 ]]; then
    spctl --assess --type execute -vvv "$copy/CurveBook.app" || rc=1
  fi
  if [[ "$rc" != 0 ]]; then
    echo "error: CurveBook.app in $(basename "$dmg") fails strict verification; extended attributes:" >&2
    xattr -lr "$mount/CurveBook.app" >&2 || true
  fi
  hdiutil_retry detach detach "$mount" >/dev/null || hdiutil detach "$mount" -force >/dev/null || rc=1
  rmdir "$mount" 2>/dev/null || true
  rm -rf "$copy"
  return "$rc"
}
verify_dmg_app "$DMG"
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
