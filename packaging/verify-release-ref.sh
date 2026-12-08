#!/usr/bin/env bash
# Authorize whether a Release workflow run may enter credentialed signing or write-authority publishing.
#
# Inputs (environment variables):
#   GITHUB_EVENT_NAME     schedule | push | workflow_dispatch
#   GITHUB_REF            full ref (e.g. refs/tags/v0.1.0-beta.1 or refs/heads/main)
#   GITHUB_REF_TYPE       tag | branch
#   GITHUB_REF_NAME       short ref name (e.g. v0.1.0-beta.1 or main)
#   GITHUB_SHA            40-character hex commit SHA being built
#   ALPHA_RELEASE         "true" for Alpha prerelease dispatch; anything else is non-alpha
#   RELEASE_PROTECTED_REF protected branch ref to check reachability against
#                         (default: refs/remotes/origin/main)
#
# Outputs (stdout, suitable for appending to $GITHUB_OUTPUT):
#   allow_signing=true|false
#   allow_publish=true|false
#   approved_sha=<40-char sha or empty>
set -euo pipefail

event_name="${GITHUB_EVENT_NAME:-}"
ref="${GITHUB_REF:-}"
ref_type="${GITHUB_REF_TYPE:-}"
ref_name="${GITHUB_REF_NAME:-}"
sha="${GITHUB_SHA:-}"
alpha="${ALPHA_RELEASE:-}"
protected_ref="${RELEASE_PROTECTED_REF:-refs/remotes/origin/main}"

if [[ ! "$sha" =~ ^[0-9a-fA-F]{40}$ ]]; then
  echo "error: GITHUB_SHA must be a 40-character hex commit SHA (got '${sha}')" >&2
  exit 1
fi
sha_lc="$(printf '%s' "$sha" | tr '[:upper:]' '[:lower:]')"

if ! protected_commit="$(git rev-parse --verify "${protected_ref}^{commit}" 2>/dev/null)"; then
  echo "error: protected release ref '${protected_ref}' could not be resolved" >&2
  exit 1
fi
protected_commit="$(printf '%s' "$protected_commit" | tr '[:upper:]' '[:lower:]')"

case "$event_name" in
  schedule)
    printf 'allow_signing=false\nallow_publish=false\napproved_sha=\n'
    ;;
  push)
    if [[ "$ref_type" != "tag" ]] || [[ "$ref_name" != v* ]] || [[ "$ref" != "refs/tags/${ref_name}" ]]; then
      echo "error: push release trigger must be a v* tag (got type='${ref_type}', ref='${ref}', name='${ref_name}')" >&2
      exit 1
    fi
    if ! peeled="$(git rev-parse --verify "refs/tags/${ref_name}^{commit}" 2>/dev/null)"; then
      echo "error: release tag 'refs/tags/${ref_name}' could not be resolved to a commit" >&2
      exit 1
    fi
    peeled="$(printf '%s' "$peeled" | tr '[:upper:]' '[:lower:]')"
    if [[ "$peeled" != "$sha_lc" ]]; then
      echo "error: release tag 'refs/tags/${ref_name}' peels to ${peeled}, which disagrees with GITHUB_SHA ${sha_lc}" >&2
      exit 1
    fi
    if ! git merge-base --is-ancestor "$peeled" "$protected_commit"; then
      echo "error: release tag 'refs/tags/${ref_name}' (${peeled}) is not reachable from protected ref '${protected_ref}' (${protected_commit})" >&2
      exit 1
    fi
    printf 'allow_signing=true\nallow_publish=true\napproved_sha=%s\n' "$peeled"
    ;;
  workflow_dispatch)
    if [[ "$ref" == "refs/heads/main" ]] && [[ "$ref_type" == "branch" ]] && [[ "$ref_name" == "main" ]]; then
      if ! git merge-base --is-ancestor "$sha_lc" "$protected_commit"; then
        echo "error: workflow_dispatch commit ${sha_lc} on main is not reachable from protected ref '${protected_ref}' (${protected_commit})" >&2
        exit 1
      fi
      if [[ "$alpha" == "true" ]]; then
        printf 'allow_signing=false\nallow_publish=true\napproved_sha=%s\n' "$sha_lc"
      else
        printf 'allow_signing=true\nallow_publish=true\napproved_sha=%s\n' "$sha_lc"
      fi
    else
      if [[ "$alpha" != "true" ]]; then
        echo "error: non-alpha workflow_dispatch is only permitted from refs/heads/main (got '${ref:-<empty>}')" >&2
        exit 1
      fi
      # Arbitrary-branch manual Alpha runs remain completely credential-free and never publish.
      printf 'allow_signing=false\nallow_publish=false\napproved_sha=\n'
    fi
    ;;
  *)
    echo "error: unsupported release workflow trigger '${event_name}'" >&2
    exit 1
    ;;
esac
