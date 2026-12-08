#!/usr/bin/env bash
# Verify that a draft GitHub Release and any existing git tag for RELEASE_TAG
# are bound to the exact EXPECTED_SHA before attesting or uploading assets.
#
# Inputs (environment variables):
#   RELEASE_TAG            release tag name (e.g. v0.1.0-beta.3)
#   EXPECTED_SHA           40-character lowercase hex commit SHA being published
#   DRAFT_EXISTS           "true" if a GitHub Release already exists for RELEASE_TAG, else "false"
#   DRAFT_IS_DRAFT         "true" or "false" (required when DRAFT_EXISTS=true)
#   DRAFT_TARGET_COMMITISH targetCommitish of the existing release (required when DRAFT_EXISTS=true)
set -euo pipefail

release_tag="${RELEASE_TAG:-}"
expected_sha="${EXPECTED_SHA:-}"
draft_exists="${DRAFT_EXISTS:-}"
draft_is_draft="${DRAFT_IS_DRAFT:-}"
draft_target_commitish="${DRAFT_TARGET_COMMITISH:-}"

if [[ -z "$release_tag" ]]; then
  echo "error: RELEASE_TAG must be non-empty" >&2
  exit 1
fi

if ! git rev-parse --git-dir >/dev/null 2>&1; then
  echo "error: verify-draft-binding.sh must be run inside a git repository" >&2
  exit 1
fi

if ! git check-ref-format "refs/tags/${release_tag}" >/dev/null 2>&1; then
  echo "error: RELEASE_TAG '${release_tag}' is not a valid git tag name" >&2
  exit 1
fi

if [[ ! "$expected_sha" =~ ^[0-9a-f]{40}$ ]]; then
  echo "error: EXPECTED_SHA must be a 40-character lowercase hex commit SHA (got '${expected_sha}')" >&2
  exit 1
fi

case "$draft_exists" in
  true)
    if [[ "$draft_is_draft" != "true" ]]; then
      echo "error: refusing to modify already-published release '${release_tag}' (isDraft='${draft_is_draft}')" >&2
      exit 1
    fi
    if [[ "$draft_target_commitish" != "$expected_sha" ]]; then
      echo "error: draft release '${release_tag}' targetCommitish '${draft_target_commitish}' does not match EXPECTED_SHA '${expected_sha}'; delete the stale draft before rerunning from a different commit" >&2
      exit 1
    fi
    ;;
  false)
    ;;
  *)
    echo "error: DRAFT_EXISTS must be 'true' or 'false' (got '${draft_exists}')" >&2
    exit 1
    ;;
esac

if git show-ref --verify --quiet "refs/tags/${release_tag}"; then
  if ! peeled_sha="$(git rev-parse --verify "refs/tags/${release_tag}^{commit}" 2>/dev/null)"; then
    echo "error: git tag 'refs/tags/${release_tag}' could not be peeled to a commit" >&2
    exit 1
  fi
  if [[ "$peeled_sha" != "$expected_sha" ]]; then
    echo "error: git tag 'refs/tags/${release_tag}' peels to '${peeled_sha}', which does not match EXPECTED_SHA '${expected_sha}'" >&2
    exit 1
  fi
fi
