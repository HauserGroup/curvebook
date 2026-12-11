#!/usr/bin/env python3
"""Render server.json for the official MCP Registry from a published SHA256SUMS.txt.

Usage:
  python3 packaging/mcpb/render-server-json.py \
    --version 0.1.0-beta.4 \
    --checksums SHA256SUMS.txt \
    --output server.json
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
TEMPLATE_PATH = HERE / "server.json.in"
HEX64_RE = re.compile(r"^[0-9a-f]{64}$")
SEMVER_RE = re.compile(
    r"^[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$"
)
NAMESPACE_RE = re.compile(r"^[A-Za-z0-9.-]+/[A-Za-z0-9._-]+$")

PLACEHOLDERS = {
    "@SHA256_MACOS_UNIVERSAL@": "curvebook-{version}-macos-universal.mcpb",
    "@SHA256_WINDOWS_X64@": "curvebook-{version}-windows-x64.mcpb",
    "@SHA256_WINDOWS_ARM64@": "curvebook-{version}-windows-arm64.mcpb",
    "@SHA256_LINUX_X86_64@": "curvebook-{version}-linux-x86_64.mcpb",
    "@SHA256_LINUX_AARCH64@": "curvebook-{version}-linux-aarch64.mcpb",
}


def parse_checksums(path: Path) -> dict[str, str]:
    digests: dict[str, str] = {}
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
        line = raw.strip()
        if not line:
            continue
        parts = line.split(None, 1)
        if len(parts) != 2:
            raise SystemExit(f"error: malformed checksum line {lineno} in {path}: {raw!r}")
        digest, name = parts[0].lower(), parts[1].lstrip("*").strip()
        if not HEX64_RE.fullmatch(digest):
            raise SystemExit(f"error: invalid sha256 digest on line {lineno} in {path}: {digest!r}")
        basename = Path(name).name
        if basename in digests:
            raise SystemExit(f"error: duplicate checksum entry for {basename!r} on line {lineno} in {path}")
        digests[basename] = digest
    return digests


def main() -> int:
    parser = argparse.ArgumentParser(description="Render MCP Registry server.json from SHA256SUMS.txt")
    parser.add_argument("--version", required=True, help="Published release version (without leading 'v')")
    parser.add_argument("--checksums", required=True, type=Path, help="Path to published SHA256SUMS.txt")
    parser.add_argument(
        "--namespace",
        default="io.github.HauserGroup/curvebook",
        help="MCP Registry server namespace (default: io.github.HauserGroup/curvebook)",
    )
    parser.add_argument("--output", type=Path, default=Path("server.json"), help="Output path (default: server.json)")
    args = parser.parse_args()

    version = args.version.strip().removeprefix("v")
    if not SEMVER_RE.fullmatch(version):
        raise SystemExit(f"error: --version must be valid SemVer (got {args.version!r})")
    namespace = args.namespace.strip()
    if not NAMESPACE_RE.fullmatch(namespace):
        raise SystemExit(f"error: --namespace must match MCP Registry grammar (got {args.namespace!r})")

    digests = parse_checksums(args.checksums)
    rendered = TEMPLATE_PATH.read_text(encoding="utf-8")
    rendered = rendered.replace("@VERSION@", version).replace("@NAMESPACE@", namespace)

    missing: list[str] = []
    for placeholder, pattern in PLACEHOLDERS.items():
        filename = pattern.format(version=version)
        digest = digests.get(filename)
        if digest is None:
            missing.append(filename)
            continue
        rendered = rendered.replace(placeholder, digest)

    if missing:
        raise SystemExit(f"error: missing .mcpb digest(s) in {args.checksums}: {', '.join(missing)}")

    parsed = json.loads(rendered)
    description = parsed.get("description", "")
    if not isinstance(description, str) or not (1 <= len(description) <= 100):
        raise SystemExit(
            f"error: server.json description length must be 1..=100 chars for MCP Registry (got {len(description) if isinstance(description, str) else type(description).__name__})"
        )
    for pkg in parsed.get("packages", []):
        sha = pkg.get("fileSha256", "")
        if not HEX64_RE.fullmatch(sha):
            raise SystemExit(f"error: invalid fileSha256 for {pkg.get('identifier')}: {sha!r}")

    args.output.parent.mkdir(parents=True, exist_ok=True)
    payload = json.dumps(parsed, indent=2) + "\n"
    tmp_path: Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            mode="w",
            encoding="utf-8",
            dir=args.output.parent,
            prefix=f".{args.output.name}.",
            suffix=".tmp",
            delete=False,
        ) as fh:
            tmp_path = Path(fh.name)
            fh.write(payload)
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp_path, args.output)
        tmp_path = None
    finally:
        if tmp_path is not None:
            tmp_path.unlink(missing_ok=True)
    print(f"wrote {args.output} for {namespace} v{version} ({len(parsed['packages'])} mcpb packages)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
