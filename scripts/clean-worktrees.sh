#!/usr/bin/env bash
# Audit and clean merged `.cb-worktrees/*` checkouts and idle `target/` directories.
#
# Usage:
#   scripts/clean-worktrees.sh                 # dry-run (default): report reclaimable space
#   scripts/clean-worktrees.sh --apply         # remove clean merged/squash-merged worktrees and idle target/ dirs
#   scripts/clean-worktrees.sh --prune-slots   # also remove idle /tmp/cb-slot-* dirs (requires --apply to delete)
set -euo pipefail

APPLY=0
PRUNE_SLOTS=0
for arg in "$@"; do
  case "$arg" in
    --apply)
      APPLY=1
      ;;
    --dry-run)
      APPLY=0
      ;;
    --prune-slots)
      PRUNE_SLOTS=1
      ;;
    -h|--help)
      sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//'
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
BASE_SHA="$(git -C "$REPO_ROOT" rev-parse --verify --quiet "$BASE_REF" 2>/dev/null || true)"

# Minimum age (seconds) before a clean merged worktree can be auto-removed (CB-1951).
MIN_AGE_SECS="${CURVEBOOK_WORKTREE_MIN_AGE_SECS:-3600}"
if [[ ! "$MIN_AGE_SECS" =~ ^[0-9]+$ ]]; then
  printf 'Invalid CURVEBOOK_WORKTREE_MIN_AGE_SECS=%s (expected non-negative integer)\n' "$MIN_AGE_SECS" >&2
  exit 2
fi

file_mtime_epoch() {
  local p="$1"
  if stat -c %Y "$p" >/dev/null 2>&1; then
    stat -c %Y "$p"
  elif stat -f %m "$p" >/dev/null 2>&1; then
    stat -f %m "$p"
  else
    printf '0\n'
  fi
}

WT_ROOT_REAL="$(cd "$WT_ROOT" && pwd -P)"
REGISTERED_WORKTREES=()
while IFS= read -r line; do
  case "$line" in
    "worktree "*)
      wt_path="${line#worktree }"
      if [ -d "$wt_path" ]; then
        wt_real="$(cd "$wt_path" && pwd -P)"
        REGISTERED_WORKTREES+=("$wt_real")
      fi
      ;;
  esac
done < <(git -C "$REPO_ROOT" worktree list --porcelain)

is_registered_worktree() {
  local needle="$1"
  local item
  for item in "${REGISTERED_WORKTREES[@]+"${REGISTERED_WORKTREES[@]}"}"; do
    if [ "$item" = "$needle" ]; then
      return 0
    fi
  done
  return 1
}

# Returns 0 only when positive evidence shows no process holds a Cargo lock or
# open handle inside the target directory. Returns 1 when active/in-use, and 2
# when idle state cannot be established (in which case the target is retained).
check_target_idle() {
  local target_dir="$1"
  local lock_file
  for lock_file in "$target_dir/.cargo-lock" "$target_dir"/*/.cargo-lock; do
    [ -e "$lock_file" ] || continue
    # Without `flock` (macOS), the `lsof` open-handle check below still sees a held Cargo lock.
    command -v flock >/dev/null 2>&1 || break
    if ! flock -n "$lock_file" true 2>/dev/null; then
      return 1
    fi
  done

  if ! command -v lsof >/dev/null 2>&1; then
    return 2
  fi

  local lsof_out=""
  local lsof_rc=0
  lsof_out="$(lsof -w +D "$target_dir" 2>/dev/null)" || lsof_rc=$?
  if [ "$lsof_rc" -eq 0 ] || [ -n "$lsof_out" ]; then
    return 1
  fi
  if [ "$lsof_rc" -eq 1 ]; then
    return 0
  fi
  return 2
}

for wt in "$WT_ROOT_REAL"/*; do
  [ -d "$wt" ] || continue
  name="$(basename "$wt")"
  wt_real="$(cd "$wt" && pwd -P)"
  if ! is_registered_worktree "$wt_real"; then
    printf '  [skip non-worktree] %s\n' "$name"
    continue
  fi

  branch="$(git -C "$wt_real" symbolic-ref --short -q HEAD 2>/dev/null || printf 'detached')"
  status_rc=0
  dirty="$(git -C "$wt_real" status --porcelain 2>/dev/null)" || status_rc=$?
  merged=0
  unstarted=0
  merge_kind="merged"
  if [ "$branch" != "detached" ]; then
    if git -C "$REPO_ROOT" merge-base --is-ancestor "$branch" "$BASE_REF" 2>/dev/null; then
      branch_sha="$(git -C "$REPO_ROOT" rev-parse --verify --quiet "$branch" 2>/dev/null || true)"
      # A freshly created worktree branch with zero commits of its own is an ancestor of BASE_REF
      # (either having only a single `branch: Created from ...` reflog entry, or pointing at
      # BASE_SHA when reflog history is unavailable). Never auto-remove unstarted branches (CB-1951).
      reflog_entries="$(git -C "$REPO_ROOT" log -g --format='%gs' -n 2 "$branch" 2>/dev/null || true)"
      if [ -n "$reflog_entries" ]; then
        if [[ "$reflog_entries" != *$'\n'* ]]; then
          case "$reflog_entries" in
            "branch: Created from "*) unstarted=1 ;;
          esac
        fi
      elif [ -n "$BASE_SHA" ] && [ "$branch_sha" = "$BASE_SHA" ]; then
        unstarted=1
      fi
      if [ "$unstarted" -eq 0 ]; then
        merged=1
      fi
    else
      # Detect squash-merged branches: synthesize a single commit at merge-base with the
      # branch's tree and check whether `git cherry` finds an equivalent patch on BASE_REF.
      merge_base="$(git -C "$REPO_ROOT" merge-base "$BASE_REF" "$branch" 2>/dev/null || true)"
      branch_tree="$(git -C "$REPO_ROOT" rev-parse "${branch}^{tree}" 2>/dev/null || true)"
      if [ -n "$merge_base" ] && [ -n "$branch_tree" ]; then
        dangling="$(git -C "$REPO_ROOT" commit-tree "$branch_tree" -p "$merge_base" -m "_" 2>/dev/null || true)"
        if [ -n "$dangling" ] && [[ "$(git -C "$REPO_ROOT" cherry "$BASE_REF" "$dangling" 2>/dev/null || true)" == -* ]]; then
          merged=1
          merge_kind="squash-merged"
        fi
      fi
    fi
  fi

  recent=0
  if [ "$MIN_AGE_SECS" -gt 0 ]; then
    now_epoch="$(date +%s 2>/dev/null || printf '%(%s)T' -1)"
    wt_stamp_path="${wt_real}/.git"
    [ -e "$wt_stamp_path" ] || wt_stamp_path="$wt_real"
    wt_mtime="$(file_mtime_epoch "$wt_stamp_path")"
    if [ -n "$wt_mtime" ] && [ "$wt_mtime" -gt 0 ] && [ $((now_epoch - wt_mtime)) -lt "$MIN_AGE_SECS" ]; then
      recent=1
    fi
  fi

  eligible=0
  if [ "$status_rc" -eq 0 ] && [ "$merged" -eq 1 ] && [ "$recent" -eq 0 ] && [ -z "$dirty" ]; then
    eligible=1
  fi

  target_retained=0
  if [ -d "${wt_real}/target" ]; then
    size="$(du -sh "${wt_real}/target" 2>/dev/null | cut -f1 || true)"
    size="${size:-?}"
    if [ "$eligible" -eq 0 ]; then
      printf '  [keep target] %s/target (%s)\n' "$name" "$size"
    else
      idle_rc=0
      check_target_idle "${wt_real}/target" || idle_rc=$?
      if [ "$idle_rc" -eq 0 ]; then
        if [ "$APPLY" -eq 1 ]; then
          rm -rf "${wt_real}/target"
          printf '  [cleaned target] %s/target (%s)\n' "$name" "$size"
        else
          printf '  [would clean target] %s/target (%s)\n' "$name" "$size"
        fi
      elif [ "$idle_rc" -eq 1 ]; then
        target_retained=1
        printf '  [keep busy target] %s/target (%s)\n' "$name" "$size"
      else
        target_retained=1
        printf '  [keep target (idle state unverified)] %s/target (%s)\n' "$name" "$size"
      fi
    fi
  fi

  if [ "$eligible" -eq 1 ] && [ "$target_retained" -eq 0 ]; then
    if [ "$APPLY" -eq 1 ]; then
      git -C "$REPO_ROOT" worktree remove "$wt_real"
      if [ "$merge_kind" = "squash-merged" ]; then
        git -C "$REPO_ROOT" branch -D "$branch" >/dev/null 2>&1 || true
      else
        git -C "$REPO_ROOT" branch -d "$branch" >/dev/null 2>&1 || true
      fi
      printf '  [removed %s worktree] %s (%s)\n' "$merge_kind" "$name" "$branch"
    else
      printf '  [would remove %s worktree] %s (%s)\n' "$merge_kind" "$name" "$branch"
    fi
  elif [ "$eligible" -eq 1 ]; then
    printf '  [keep worktree (target not verified idle)] %s (%s)\n' "$name" "$branch"
  elif [ "$status_rc" -ne 0 ]; then
    printf '  [keep status-unverified] %s (%s)\n' "$name" "$branch"
  elif [ -n "$dirty" ]; then
    printf '  [keep dirty] %s (%s)\n' "$name" "$branch"
  elif [ "$unstarted" -eq 1 ]; then
    printf '  [keep fresh (no commits)] %s (%s)\n' "$name" "$branch"
  elif [ "$merged" -eq 1 ] && [ "$recent" -eq 1 ]; then
    printf '  [keep recent (<%ss)] %s (%s)\n' "$MIN_AGE_SECS" "$name" "$branch"
  else
    printf '  [keep unmerged] %s (%s)\n' "$name" "$branch"
  fi
done

uid="${UID:-}"
if [ -z "$uid" ] && command -v id >/dev/null 2>&1; then
  uid="$(id -u)"
fi
slot_roots=()
if [ -n "${XDG_CACHE_HOME:-}" ]; then
  slot_roots+=("${XDG_CACHE_HOME}/curvebook-slots")
fi
if [ -n "$uid" ]; then
  slot_roots+=("/tmp/cb-slots-${uid}")
fi
slot_roots+=("/tmp")

printf '\nCargo slot directories:\n'
found_slot=0
for slot_root in "${slot_roots[@]}"; do
  [ -d "$slot_root" ] || continue
  for slot in "$slot_root"/cb-slot-*; do
    [ -d "$slot" ] || continue
    found_slot=1
    size="$(du -sh "$slot" 2>/dev/null | cut -f1 || true)"
    size="${size:-?}"
    if [ "$PRUNE_SLOTS" -eq 0 ]; then
      printf '  [info] %s (%s)\n' "$slot" "$size"
      continue
    fi
    lock_file="${slot}.lock"
    if command -v flock >/dev/null 2>&1; then
      (
        exec 9>"$lock_file"
        if ! flock -n 9; then
          printf '  [keep busy slot (locked)] %s (%s)\n' "$slot" "$size"
          exit 0
        fi
        idle_rc=0
        check_target_idle "$slot" || idle_rc=$?
        if [ "$idle_rc" -eq 0 ]; then
          if [ "$APPLY" -eq 1 ]; then
            rm -rf "$slot"
            printf '  [pruned slot] %s (%s)\n' "$slot" "$size"
          else
            printf '  [would prune slot] %s (%s)\n' "$slot" "$size"
          fi
        elif [ "$idle_rc" -eq 1 ]; then
          printf '  [keep busy slot] %s (%s)\n' "$slot" "$size"
        else
          printf '  [keep slot (idle state unverified)] %s (%s)\n' "$slot" "$size"
        fi
      )
    else
      idle_rc=0
      check_target_idle "$slot" || idle_rc=$?
      if [ "$idle_rc" -eq 0 ]; then
        if [ "$APPLY" -eq 1 ]; then
          rm -rf "$slot"
          printf '  [pruned slot] %s (%s)\n' "$slot" "$size"
        else
          printf '  [would prune slot] %s (%s)\n' "$slot" "$size"
        fi
      elif [ "$idle_rc" -eq 1 ]; then
        printf '  [keep busy slot] %s (%s)\n' "$slot" "$size"
      else
        printf '  [keep slot (idle state unverified)] %s (%s)\n' "$slot" "$size"
      fi
    fi
  done
done
if [ "$found_slot" -eq 0 ]; then
  printf '  (none)\n'
fi
