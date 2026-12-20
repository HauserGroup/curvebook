#!/usr/bin/env bash
# Bootstrap local CurveBook developer tooling to match hosted CI pins.
#
# Usage:
#   scripts/setup-dev.sh           # install/verify pinned CI tools + configure git hooks
#   scripts/setup-dev.sh --check   # audit installed tools and hooks without modifying anything
set -euo pipefail

MODE="install"
for arg in "$@"; do
  case "$arg" in
    --check)
      MODE="check"
      ;;
    -h|--help)
      sed -n '2,6p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      printf 'Unknown argument: %s\n' "$arg" >&2
      exit 2
      ;;
  esac
done

BIN_DIR="${CARGO_HOME:-$HOME/.cargo}/bin"
OS="$(uname -s)"
ARCH="$(uname -m)"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
CI_SETUP_ACTION="${SCRIPT_DIR}/../.github/actions/ci-setup/action.yml"
if [ ! -f "$CI_SETUP_ACTION" ]; then
  printf 'error: missing CI tool pin source %s\n' "$CI_SETUP_ACTION" >&2
  exit 1
fi

extract_ci_pin() {
  local tool="$1"
  local url sha ver
  url="$(grep -Eo "https://github\.com/[^']*${tool}[^']*\.tar\.gz" "$CI_SETUP_ACTION" | head -n1 || true)"
  if [ -z "$url" ]; then
    printf 'error: could not parse download URL for %s from %s\n' "$tool" "$CI_SETUP_ACTION" >&2
    exit 1
  fi
  sha="$(awk -v u="$url" 'index($0, u) { getline; if (match($0, /[0-9a-f]{64}/)) { print substr($0, RSTART, RLENGTH); exit } }' "$CI_SETUP_ACTION")"
  if [ -z "$sha" ]; then
    printf 'error: could not parse SHA-256 for %s from %s\n' "$tool" "$CI_SETUP_ACTION" >&2
    exit 1
  fi
  ver="$(printf '%s\n' "$url" | sed -E 's#.*/download/(cargo-nextest-|v)?([0-9]+\.[0-9]+\.[0-9]+)/.*#\2#')"
  if ! [[ "$ver" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    printf 'error: could not parse version for %s from URL %s\n' "$tool" "$url" >&2
    exit 1
  fi
  printf '%s\t%s\t%s\n' "$ver" "$url" "$sha"
}

IFS=$'\t' read -r NEXTEST_VER NEXTEST_URL NEXTEST_SHA < <(extract_ci_pin "cargo-nextest")
IFS=$'\t' read -r ACTIONLINT_VER ACTIONLINT_URL ACTIONLINT_SHA < <(extract_ci_pin "actionlint")
IFS=$'\t' read -r DENY_VER DENY_URL DENY_SHA < <(extract_ci_pin "cargo-deny")
IFS=$'\t' read -r ABOUT_VER ABOUT_URL ABOUT_SHA < <(extract_ci_pin "cargo-about")

MISSING=0
TMP_DIR=""
cleanup() {
  if [ -n "$TMP_DIR" ] && [ -d "$TMP_DIR" ]; then
    rm -rf "$TMP_DIR"
  fi
}
trap cleanup EXIT

has_exact_version() {
  local cmd="$1"
  local expected="$2"
  case "$cmd" in
    cargo-nextest)
      command -v cargo-nextest >/dev/null 2>&1 \
        && grep -Eq "^cargo-nextest ${expected//./\\.}( |$)" <<<"$(cargo-nextest --version 2>/dev/null | head -n1)"
      ;;
    actionlint)
      command -v actionlint >/dev/null 2>&1 \
        && actionlint -version 2>/dev/null | head -n1 | grep -Fx "${expected}" >/dev/null
      ;;
    cargo-deny)
      command -v cargo-deny >/dev/null 2>&1 \
        && cargo-deny --version 2>/dev/null | grep -Fx "cargo-deny ${expected}" >/dev/null
      ;;
    cargo-about)
      command -v cargo-about >/dev/null 2>&1 \
        && cargo-about --version 2>/dev/null | grep -Fx "cargo-about ${expected}" >/dev/null
      ;;
    *)
      return 1
      ;;
  esac
}

manual_install_hint() {
  local name="$1"
  local version="$2"
  if [ "$OS" = "Darwin" ]; then
    case "$name" in
      actionlint) printf 'brew install actionlint' ;;
      *) printf 'cargo install --locked %s@%s' "$name" "$version" ;;
    esac
  else
    case "$name" in
      actionlint) printf 'go install github.com/rhysd/actionlint/cmd/actionlint@v%s' "$version" ;;
      *) printf 'cargo install --locked %s@%s' "$name" "$version" ;;
    esac
  fi
}

install_prebuilt_linux() {
  local name="$1"
  local version="$2"
  local url="$3"
  local sha="$4"
  local member="$5"
  local strip="$6"

  if has_exact_version "$name" "$version"; then
    printf '  [ok] %s %s\n' "$name" "$version"
    return 0
  fi

  if [ "$MODE" = "check" ]; then
    printf '  [missing] %s %s\n' "$name" "$version"
    MISSING=$((MISSING + 1))
    return 0
  fi

  if [ "$OS" != "Linux" ] || [ "$ARCH" != "x86_64" ]; then
    printf '  [manual] %s %s (try: %s)\n' "$name" "$version" "$(manual_install_hint "$name" "$version")"
    MISSING=$((MISSING + 1))
    return 0
  fi

  if [ -z "$TMP_DIR" ]; then
    TMP_DIR="$(mktemp -d)"
  fi
  mkdir -p "$BIN_DIR"
  local tarball="${TMP_DIR}/${name}.tar.gz"
  printf '  [install] %s %s -> %s\n' "$name" "$version" "$BIN_DIR"
  curl --proto '=https' --proto-redir '=https' -fsSL --retry 5 --retry-all-errors \
    --connect-timeout 15 --max-time 60 "$url" -o "$tarball"
  printf '%s  %s\n' "$sha" "$tarball" | sha256sum --check >/dev/null
  if [ "$strip" -gt 0 ]; then
    tar -xzf "$tarball" --strip-components="$strip" -C "$BIN_DIR" "$member"
  else
    tar -xzf "$tarball" -C "$BIN_DIR" "$member"
  fi
  rm -f "$tarball"
}

printf 'CurveBook developer tooling (%s)\n' "$MODE"
install_prebuilt_linux "cargo-nextest" "$NEXTEST_VER" "$NEXTEST_URL" "$NEXTEST_SHA" "cargo-nextest" 0
install_prebuilt_linux "actionlint" "$ACTIONLINT_VER" "$ACTIONLINT_URL" "$ACTIONLINT_SHA" "actionlint" 0
install_prebuilt_linux "cargo-deny" "$DENY_VER" "$DENY_URL" "$DENY_SHA" "cargo-deny-${DENY_VER}-x86_64-unknown-linux-musl/cargo-deny" 1
install_prebuilt_linux "cargo-about" "$ABOUT_VER" "$ABOUT_URL" "$ABOUT_SHA" "cargo-about-${ABOUT_VER}-x86_64-unknown-linux-musl/cargo-about" 1

printf '\nGit hooks\n'
if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  current_hooks="$(git config --get core.hooksPath 2>/dev/null || true)"
  if [ "$current_hooks" = ".githooks" ]; then
    printf '  [ok] core.hooksPath = .githooks\n'
  elif [ "$MODE" = "check" ]; then
    printf '  [missing] core.hooksPath is %s (expected .githooks)\n' "${current_hooks:-<unset>}"
    MISSING=$((MISSING + 1))
  else
    git config core.hooksPath .githooks
    printf '  [configured] core.hooksPath = .githooks\n'
  fi
  if [ -f "${SCRIPT_DIR}/../.githooks/pre-push" ]; then
    printf '  [ok] optional pre-push hook enabled\n'
  elif [ -f "${SCRIPT_DIR}/../.githooks/pre-push.sample" ]; then
    printf '  [optional] enable pre-push hook with: cp .githooks/pre-push.sample .githooks/pre-push && chmod +x .githooks/pre-push\n'
  fi
else
  printf '  [skip] not inside a git worktree\n'
fi

printf '\nWorkflow shell linter (used alongside actionlint by `cargo xtask workflows`)\n'
if command -v shellcheck >/dev/null 2>&1; then
  printf '  [ok] shellcheck (%s)\n' "$(command -v shellcheck)"
else
  if [ "$OS" = "Darwin" ]; then
    printf '  [recommended] shellcheck not found on PATH (try: brew install shellcheck)\n'
  else
    printf '  [recommended] shellcheck not found on PATH (install via your distro package manager)\n'
  fi
fi

printf '\nOptional local build accelerators\n'
for tool in clang ld.lld mold sccache; do
  if command -v "$tool" >/dev/null 2>&1; then
    printf '  [ok] %s (%s)\n' "$tool" "$(command -v "$tool")"
  else
    printf '  [optional] %s not found on PATH\n' "$tool"
  fi
done

if [ "$MISSING" -gt 0 ]; then
  if [ "$MODE" = "check" ]; then
    printf '\n%d item(s) missing; run scripts/setup-dev.sh to install.\n' "$MISSING" >&2
  else
    printf '\n%d item(s) require manual installation on %s/%s.\n' "$MISSING" "$OS" "$ARCH" >&2
  fi
  exit 1
fi
