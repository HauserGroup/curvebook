#!/usr/bin/env python3
"""Generate Flatpak offline Cargo sources (`cargo-sources.json`) from Cargo.lock.

Uses only the Python 3.11+ standard library (`tomllib`, `json`, `argparse`, `pathlib`)
so contributors and CI can generate deterministic Flathub vendoring manifests offline
with zero pip dependencies.

Usage:
  python3 packaging/linux/flatpak/generate-cargo-sources.py
  python3 packaging/linux/flatpak/generate-cargo-sources.py --check
  python3 packaging/linux/flatpak/generate-cargo-sources.py -o /path/to/cargo-sources.json
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import tomllib
from pathlib import Path

_SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
_CRATE_NAME_RE = re.compile(r"^[A-Za-z0-9_-]+$")
_CRATE_VERSION_RE = re.compile(r"^[0-9A-Za-z.+-]+$")

CRATES_IO_SOURCE = "registry+https://github.com/rust-lang/crates.io-index"
CRATES_IO_DOWNLOAD = "https://static.crates.io/crates/{name}/{name}-{version}.crate"
VENDOR_DIR = "cargo/vendor"
CARGO_CONFIG = """\
[source.vendored-sources]
directory = "cargo/vendor"

[source.crates-io]
replace-with = "vendored-sources"
"""


def build_cargo_sources(lock_path: Path) -> list[dict[str, object]]:
    with lock_path.open("rb") as fh:
        lock = tomllib.load(fh)

    packages = lock.get("package", [])
    if not isinstance(packages, list):
        raise ValueError(f"{lock_path}: expected [[package]] array")

    external: list[tuple[str, str, str]] = []
    seen: dict[tuple[str, str], str] = {}
    for pkg in packages:
        source = pkg.get("source")
        if source is None:
            # Workspace member crate (local path).
            continue
        name = pkg.get("name")
        version = pkg.get("version")
        if not isinstance(name, str) or not isinstance(version, str):
            raise ValueError(f"{lock_path}: package missing string name/version: {pkg!r}")
        if not _CRATE_NAME_RE.match(name):
            raise ValueError(f"{lock_path}: invalid crate name: {name!r}")
        if not _CRATE_VERSION_RE.match(version) or ".." in version:
            raise ValueError(f"{lock_path}: invalid crate version for {name}: {version!r}")
        if source != CRATES_IO_SOURCE:
            raise ValueError(
                f"{lock_path}: unsupported non-crates.io source for {name} {version}: {source!r}"
            )
        checksum = pkg.get("checksum")
        if not isinstance(checksum, str) or not _SHA256_RE.match(checksum):
            raise ValueError(
                f"{lock_path}: missing or invalid SHA-256 checksum for {name} {version}"
            )
        key = (name, version)
        if key in seen:
            if seen[key] != checksum:
                raise ValueError(
                    f"{lock_path}: conflicting SHA-256 checksums for {name} {version}: "
                    f"{seen[key]} vs {checksum}"
                )
            continue
        seen[key] = checksum
        external.append((name, version, checksum))

    external.sort()

    entries: list[dict[str, object]] = []
    for name, version, checksum in external:
        dest = f"{VENDOR_DIR}/{name}-{version}"
        entries.append(
            {
                "type": "archive",
                "archive-type": "tar-gzip",
                "url": CRATES_IO_DOWNLOAD.format(name=name, version=version),
                "sha256": checksum,
                "dest": dest,
            }
        )
        entries.append(
            {
                "type": "inline",
                "contents": json.dumps({"package": checksum, "files": {}}, separators=(",", ":")),
                "dest": dest,
                "dest-filename": ".cargo-checksum.json",
            }
        )

    entries.append(
        {
            "type": "inline",
            "contents": CARGO_CONFIG,
            "dest": "cargo",
            "dest-filename": "config.toml",
        }
    )
    return entries


def main() -> int:
    here = Path(__file__).resolve().parent
    root = here.parents[2]

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--lockfile",
        type=Path,
        default=root / "Cargo.lock",
        help="Path to Cargo.lock (default: workspace Cargo.lock)",
    )
    parser.add_argument(
        "-o",
        "--output",
        type=Path,
        default=here / "cargo-sources.json",
        help="Output JSON path (default: packaging/linux/flatpak/cargo-sources.json)",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Validate Cargo.lock and verify generation without writing a file",
    )
    args = parser.parse_args()

    try:
        entries = build_cargo_sources(args.lockfile)
    except (OSError, ValueError, tomllib.TOMLDecodeError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    rendered = json.dumps(entries, indent=2) + "\n"
    crate_count = (len(entries) - 1) // 2
    if args.check:
        print(f"cargo-sources check ok ({crate_count} crates.io packages)")
        return 0

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(rendered, encoding="utf-8")
    print(f"wrote {args.output} ({crate_count} crates.io packages)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
