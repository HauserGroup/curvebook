#!/usr/bin/env bash
# Audit and clean merged `.cb-worktrees/*` checkouts and idle `target/` directories.
#
# Usage:
#   scripts/clean-worktrees.sh             # dry-run (default): report reclaimable space
#   scripts/clean-worktrees.sh --apply     # remove clean merged worktrees and idle target/ dirs
set -euo pipefail

APPLY=0
for arg in "$@"; do
  case "$arg" in
    --apply)
      APPLY=1
      ;;
    --dry-run)
      APPLY=0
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

COMMON_GIT_DIR="$(git rev-parse --git-common-dir)"
REPO_ROOT="$(cd "${COMMON_GIT_DIR}/.." && pwd)"
WT_ROOT="${REPO_ROOT}/.cb-worktrees"

if [ "$APPLY" -eq 1 ]; then
  printf 'CurveBook worktree cleanup (APPLY)\n'
else
  printf 'CurveBook worktree cleanup (DRY-RUN; pass --apply to delete)\n'
fi

if [ ! -d "$WT_ROOT" ]; then
  printf 'No .cb-worktrees directory found at %s\n' "$WT_ROOT"
  exit 0
fi

BASE_REF="origin/main"
if ! git -C "$REPO_ROOT" rev-parse --verify --quiet "$BASE_REF" >/dev/null; then
  BASE_REF="main"
fi

for wt in "$WT_ROOT"/*; do
  [ -d "$wt" ] || continue
  name="$(basename "$wt")"
  branch="$(git -C "$wt" rev-parse --abbrev-ref HEAD 2>/dev/null || printf 'detached')"
  dirty="$(git -C "$wt" status --porcelain 2>/dev/null || true)"
  merged=0
  if [ "$branch" != "detached" ] && git -C "$REPO_ROOT" merge-base --is-ancestor "$branch" "$BASE_REF" 2>/dev/null; then
    merged=1
  fi

  if [ -d "${wt}/target" ]; then
    size="$(du -sh "${wt}/target" 2>/dev/null | cut -f1)"
    if [ "$APPLY" -eq 1 ]; then
      rm -rf "${wt}/target"
      printf '  [cleaned target] %s/target (%s)\n' "$name" "$size"
    else
      printf '  [would clean target] %s/target (%s)\n' "$name" "$size"
    fi
  fi

  if [ "$merged" -eq 1 ] && [ -z "$dirty" ]; then
    if [ "$APPLY" -eq 1 ]; then
      git -C "$REPO_ROOT" worktree remove "$wt"
      git -C "$REPO_ROOT" branch -d "$branch" >/dev/null 2>&1 || true
      printf '  [removed merged worktree] %s (%s)\n' "$name" "$branch"
    else
      printf '  [would remove merged worktree] %s (%s)\n' "$name" "$branch"
    fi
  elif [ -n "$dirty" ]; then
    printf '  [keep dirty] %s (%s)\n' "$name" "$branch"
  else
    printf '  [keep unmerged] %s (%s)\n' "$name" "$branch"
  fi
done

printf '\nCargo slot directories (/tmp/cb-slot-*):\n'
found_slot=0
for slot in /tmp/cb-slot-*; do
  [ -d "$slot" ] || continue
  found_slot=1
  size="$(du -sh "$slot" 2>/dev/null | cut -f1)"
  printf '  [info] %s (%s)\n' "$slot" "$size"
done
if [ "$found_slot" -eq 0 ]; then
  printf '  (none)\n'
fi
