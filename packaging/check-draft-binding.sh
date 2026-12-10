#!/usr/bin/env bash
# Shared GitHub Release draft-binding check invoked by .github/workflows/release.yml
# before attesting and before uploading assets.
#
# Required env:
#   GH_TOKEN
#   GITHUB_REPOSITORY
#   RELEASE_TAG
#   EXPECTED_SHA
#
# Outputs "true" or "false" on stdout indicating whether a matching draft release
# already exists, after verifying it via packaging/verify-draft-binding.sh.
set -euo pipefail

tag="${RELEASE_TAG:?RELEASE_TAG must be set}"
: "${EXPECTED_SHA:?EXPECTED_SHA must be set}"
: "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY must be set}"
: "${GH_TOKEN:?GH_TOKEN must be set}"

rc=0
git ls-remote --exit-code --tags origin "refs/tags/${tag}" >/dev/null 2>&1 || rc=$?
if [ "$rc" -eq 0 ]; then
  git fetch --no-tags --force origin "+refs/tags/${tag}:refs/tags/${tag}" >&2
elif [ "$rc" -eq 2 ]; then
  git update-ref -d "refs/tags/${tag}" >/dev/null 2>&1 || true
else
  echo "error: failed to query origin for refs/tags/${tag} (git ls-remote exit $rc)" >&2
  exit 1
fi

matches_json="$(
  gh api --paginate "repos/${GITHUB_REPOSITORY}/releases" \
    | jq -s --arg tag "$tag" 'if length == 0 or any(type != "array") then error("expected JSON array page from GitHub releases API") else [.[][] | select(.tag_name == $tag)] end'
)"
match_count="$(printf '%s\n' "$matches_json" | jq -r 'length')"
draft_exists=false
draft_is_draft=""
draft_target_commitish=""
case "$match_count" in
  0)
    ;;
  1)
    draft_exists=true
    draft_is_draft="$(printf '%s\n' "$matches_json" | jq -r '.[0].draft')"
    draft_target_commitish="$(printf '%s\n' "$matches_json" | jq -r '.[0].target_commitish // ""')"
    if [ "$draft_is_draft" != "true" ]; then
      echo "error: refusing to overwrite already-published release $tag (draft=$draft_is_draft)" >&2
      exit 1
    fi
    ;;
  *)
    echo "error: expected at most 1 GitHub Release for tag $tag, found $match_count" >&2
    exit 1
    ;;
esac

DRAFT_EXISTS="$draft_exists" \
  DRAFT_IS_DRAFT="$draft_is_draft" \
  DRAFT_TARGET_COMMITISH="$draft_target_commitish" \
  ./packaging/verify-draft-binding.sh >&2

printf '%s\n' "$draft_exists"
