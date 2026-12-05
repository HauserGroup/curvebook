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

# Exact versions & SHA-256 digests mirrored from .github/actions/ci-setup/action.yml
NEXTEST_VER="0.9.152"
NEXTEST_URL="https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-${NEXTEST_VER}/cargo-nextest-${NEXTEST_VER}-x86_64-unknown-linux-gnu.tar.gz"
NEXTEST_SHA="d039b43c3e0958441b6ad0a39c8884d018b3d2e8fb9928f209074b1100b5e17a"

ACTIONLINT_VER="1.7.12"
ACTIONLINT_URL="https://github.com/rhysd/actionlint/releases/download/v${ACTIONLINT_VER}/actionlint_${ACTIONLINT_VER}_linux_amd64.tar.gz"
ACTIONLINT_SHA="8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8"

DENY_VER="0.20.2"
DENY_URL="https://github.com/EmbarkStudios/cargo-deny/releases/download/${DENY_VER}/cargo-deny-${DENY_VER}-x86_64-unknown-linux-musl.tar.gz"
DENY_SHA="9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f"

ABOUT_VER="0.9.3"
ABOUT_URL="https://github.com/EmbarkStudios/cargo-about/releases/download/${ABOUT_VER}/cargo-about-${ABOUT_VER}-x86_64-unknown-linux-musl.tar.gz"
ABOUT_SHA="3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4"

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
        && cargo-nextest --version 2>/dev/null | head -n1 | grep -Fq "cargo-nextest ${expected}"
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
    printf '  [manual] %s %s (prebuilt script targets Linux x86_64; install via cargo/package manager)\n' "$name" "$version"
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
else
  printf '  [skip] not inside a git worktree\n'
fi

printf '\nOptional local build accelerators & linters\n'
for tool in shellcheck clang ld.lld mold sccache; do
  if command -v "$tool" >/dev/null 2>&1; then
    printf '  [ok] %s (%s)\n' "$tool" "$(command -v "$tool")"
  else
    printf '  [optional] %s not found on PATH\n' "$tool"
  fi
done

if [ "$MODE" = "check" ] && [ "$MISSING" -gt 0 ]; then
  printf '\n%d item(s) missing; run scripts/setup-dev.sh to install.\n' "$MISSING" >&2
  exit 1
fi
