#!/usr/bin/env bash
# Retry-hardened apt-get installer shared by .github/workflows/flatpak.yml jobs.
set -euo pipefail

if [ "$#" -eq 0 ]; then
  echo "usage: $0 <pkg>..." >&2
  exit 2
fi

apt_opts=(
  -o Acquire::Retries=5
  -o Acquire::http::Timeout=30
  -o Acquire::https::Timeout=30
  -o Dpkg::Use-Pty=0
)

for attempt in 1 2 3 4; do
  if sudo DEBIAN_FRONTEND=noninteractive apt-get update -q "${apt_opts[@]}" \
    && sudo DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends --fix-missing "${apt_opts[@]}" "$@"; then
    exit 0
  fi
  if [ "$attempt" -eq 4 ]; then
    exit 1
  fi
  sleep $((attempt * 5))
done
