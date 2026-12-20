# shellcheck shell=bash
# Shared setup for the packaging scripts. Source it: `. "$(dirname "$0")/../env.sh"`.
#
# Exports:
#   ROOT                    workspace root
#   VERSION                 [workspace.package] version from Cargo.toml (override: CURVEBOOK_VERSION)
#   DIST                    output directory for release artifacts (default: $ROOT/dist/release)
#   CURVEBOOK_BUILD_SHA     git commit baked into the binaries
#   CURVEBOOK_BUILD_DATE    UTC build date, YYYY-MM-DD
#   CARGO_TARGET_DIR        cargo's target dir (default: $ROOT/target)

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export ROOT

workspace_version() {
  awk '
    {
      # Strip # comments outside quotes cleanly
      out = ""
      in_dq = 0
      in_sq = 0
      esc = 0
      for (i = 1; i <= length($0); i++) {
        c = substr($0, i, 1)
        if (in_dq) {
          if (esc) { esc = 0 }
          else if (c == "\\") { esc = 1 }
          else if (c == "\"") { in_dq = 0 }
        } else if (in_sq) {
          if (c == "'"'"'") { in_sq = 0 }
        } else {
          if (c == "\"") { in_dq = 1 }
          else if (c == "'"'"'") { in_sq = 1 }
          else if (c == "#") { break }
        }
        out = out c
      }
      sub(/^[[:space:]]+/, "", out)
      sub(/[[:space:]]+$/, "", out)
      if (out == "") next
      if (substr(out, 1, 1) == "[") {
        in_pkg = (out == "[workspace.package]")
        next
      }
      if (in_pkg && out ~ /^version[[:space:]]*=/) {
        sub(/^version[[:space:]]*=[[:space:]]*/, "", out)
        gsub(/^["'"'"']|["'"'"']$/, "", out)
        print out
        exit
      }
    }
  ' "$ROOT/Cargo.toml"
}

VERSION="${CURVEBOOK_VERSION:-$(workspace_version)}"
if [[ -z "$VERSION" ]]; then
  echo "error: could not read [workspace.package] version from $ROOT/Cargo.toml" >&2
  exit 1
fi
if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$ ]]; then
  echo "error: invalid VERSION '$VERSION' (expected SemVer)" >&2
  exit 1
fi
export VERSION

DIST="${DIST:-$ROOT/dist/release}"
mkdir -p "$DIST"
export DIST

if [[ -z "${CURVEBOOK_BUILD_SHA:-}" ]]; then
  CURVEBOOK_BUILD_SHA="$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || true)"
fi
export CURVEBOOK_BUILD_SHA
CURVEBOOK_BUILD_DATE="${CURVEBOOK_BUILD_DATE:-$(date -u +%Y-%m-%d)}"
if [[ ! "$CURVEBOOK_BUILD_DATE" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]]; then
  echo "error: invalid CURVEBOOK_BUILD_DATE '$CURVEBOOK_BUILD_DATE' (expected YYYY-MM-DD)" >&2
  exit 1
fi
export CURVEBOOK_BUILD_DATE
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

warn() {
  if [[ -n "${GITHUB_ACTIONS:-}" ]]; then echo "::warning::$*"; else echo "warning: $*" >&2; fi
}

copy_docs() {
  local dest="$1" f
  for f in LICENSE-MIT LICENSE-APACHE NOTICE ATTRIBUTION.md ASSETS.md; do
    if [[ ! -f "$ROOT/$f" ]]; then
      echo "error: missing required legal/attribution document: $ROOT/$f" >&2
      exit 1
    fi
    cp "$ROOT/$f" "$dest/"
  done
  for f in README.md LICENSE COPYRIGHT; do
    if [[ -f "$ROOT/$f" ]]; then cp "$ROOT/$f" "$dest/"; fi
  done
  if [[ ! -s "$ROOT/licenses/THIRD-PARTY-LICENSES.html" ]]; then
    echo "error: missing required $ROOT/licenses/THIRD-PARTY-LICENSES.html (run \`cargo xtask licenses --html\` first)" >&2
    exit 1
  fi
  mkdir -p "$dest/licenses"
  cp -R "$ROOT/licenses/." "$dest/licenses/"
}

copy_font_licences() {
  local dest="$1" ofl family
  [[ -n "${CURVEBOOK_FONTS_DIR:-}" ]] || return 0
  for ofl in "$CURVEBOOK_FONTS_DIR"/fonts/*/OFL.txt; do
    [[ -f "$ofl" ]] || continue
    family="$(basename "$(dirname "$ofl")")"
    cp "$ofl" "$dest/OFL-$family.txt"
  done
}
