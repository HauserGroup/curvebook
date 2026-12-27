#!/usr/bin/env python3
"""Build a deterministic per-platform CurveBook MCP Bundle (.mcpb) archive.

Reuses an already-built (and signed/notarized on macOS/Windows) curvebook-cli
binary, renders packaging/mcpb/manifest.json.in, bundles the attributed app
icon and licence notices, and writes:

  <output-dir>/curvebook-<version>-<platform>-<arch>.mcpb
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import stat
import sys
import tempfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
ICON_PATH = ROOT / "assets/app-icon/hicolor/512x512/apps/org.curvebook.CurveBook.png"
TEMPLATE_PATH = HERE / "manifest.json.in"
ZIP_EPOCH = (2026, 1, 1, 0, 0, 0)
SEMVER_RE = re.compile(
    r"^[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$"
)

PLATFORM_SPEC = {
    "macos": ("darwin", "curvebook-cli", {"universal"}),
    "windows": ("win32", "curvebook-cli.exe", {"x64", "arm64"}),
    "linux": ("linux", "curvebook-cli", {"x86_64", "aarch64"}),
}

REQUIRED_DOC_FILES = (
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "NOTICE",
    "ATTRIBUTION.md",
    "ASSETS.md",
)

OPTIONAL_DOC_FILES = (
    "README.md",
    "LICENSE",
    "COPYRIGHT",
)


def workspace_version() -> str:
    cargo_toml = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    version = cargo_toml["workspace"]["package"]["version"]
    if not isinstance(version, str) or not version.strip():
        raise SystemExit("error: could not read [workspace.package].version from Cargo.toml")
    return version.strip()


def render_manifest(version: str, manifest_platform: str, bin_name: str) -> bytes:
    raw = TEMPLATE_PATH.read_text(encoding="utf-8")
    rendered = (
        raw.replace("@VERSION@", version)
        .replace("@PLATFORM@", manifest_platform)
        .replace("@BIN_NAME@", bin_name)
    )
    parsed = json.loads(rendered)
    if parsed.get("version") != version:
        raise SystemExit("error: rendered manifest.json version mismatch")
    if parsed.get("server", {}).get("type") != "binary":
        raise SystemExit("error: manifest.json server.type must be 'binary'")
    if parsed.get("server", {}).get("entry_point") != f"server/{bin_name}":
        raise SystemExit("error: manifest.json entry_point mismatch")
    return (json.dumps(parsed, indent=2) + "\n").encode("utf-8")


def write_zip_bytes(zf: zipfile.ZipFile, arcname: str, data: bytes, executable: bool = False) -> None:
    info = zipfile.ZipInfo(filename=arcname, date_time=ZIP_EPOCH)
    info.compress_type = zipfile.ZIP_DEFLATED
    info.create_system = 3  # Unix, so POSIX mode bits are preserved on extraction
    mode = 0o100755 if executable else 0o100644
    info.external_attr = mode << 16
    zf.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)


def main() -> int:
    parser = argparse.ArgumentParser(description="Build a CurveBook .mcpb bundle")
    parser.add_argument("--platform", required=True, choices=sorted(PLATFORM_SPEC))
    parser.add_argument("--arch", required=True, help="Target architecture (universal, x64, arm64, x86_64, aarch64)")
    parser.add_argument("--binary", required=True, type=Path, help="Path to curvebook-cli binary")
    parser.add_argument("--version", default="", help="Override workspace version")
    parser.add_argument("--output-dir", type=Path, default=ROOT / "dist/release", help="Output directory")
    parser.add_argument(
        "--font-licenses-dir",
        type=Path,
        default=None,
        help="Optional directory containing OFL-*.txt font licence notices to include under docs/",
    )
    parser.add_argument(
        "--licenses-html",
        type=Path,
        default=None,
        help="Path to THIRD-PARTY-LICENSES.html (default: <repo>/licenses/THIRD-PARTY-LICENSES.html)",
    )
    args = parser.parse_args()

    manifest_platform, bin_name, valid_arches = PLATFORM_SPEC[args.platform]
    if args.arch not in valid_arches:
        raise SystemExit(
            f"error: unsupported arch '{args.arch}' for platform '{args.platform}' "
            f"(expected one of: {', '.join(sorted(valid_arches))})"
        )

    binary_path: Path = args.binary.resolve()
    if not binary_path.is_file():
        raise SystemExit(f"error: binary not found: {binary_path}")
    if not ICON_PATH.is_file():
        raise SystemExit(f"error: attributed icon not found: {ICON_PATH}")

    version = (args.version or os.environ.get("CURVEBOOK_VERSION", "")).strip() or workspace_version()
    if not SEMVER_RE.fullmatch(version):
        raise SystemExit(f"error: version must be valid SemVer (got {version!r})")
    manifest_bytes = render_manifest(version, manifest_platform, bin_name)

    args.output_dir.mkdir(parents=True, exist_ok=True)
    out_path = args.output_dir / f"curvebook-{version}-{args.platform}-{args.arch}.mcpb"

    entries: list[tuple[str, bytes, bool]] = [
        ("manifest.json", manifest_bytes, False),
        ("icon.png", ICON_PATH.read_bytes(), False),
        (f"server/{bin_name}", binary_path.read_bytes(), True),
    ]

    for doc_name in REQUIRED_DOC_FILES:
        doc_path = ROOT / doc_name
        if not doc_path.is_file():
            raise SystemExit(f"error: missing required legal/attribution document: {doc_path}")
        entries.append((f"docs/{doc_name}", doc_path.read_bytes(), False))

    for doc_name in OPTIONAL_DOC_FILES:
        doc_path = ROOT / doc_name
        if doc_path.is_file():
            entries.append((f"docs/{doc_name}", doc_path.read_bytes(), False))

    licenses_html = (
        args.licenses_html.resolve()
        if args.licenses_html is not None
        else ROOT / "licenses/THIRD-PARTY-LICENSES.html"
    )
    if not licenses_html.is_file() or licenses_html.stat().st_size == 0:
        raise SystemExit(
            f"error: missing required THIRD-PARTY-LICENSES.html at {licenses_html} "
            "(run `cargo xtask licenses --html` first)"
        )
    entries.append(("docs/licenses/THIRD-PARTY-LICENSES.html", licenses_html.read_bytes(), False))

    if args.font_licenses_dir is not None:
        font_lic_dir = args.font_licenses_dir.resolve()
        if not font_lic_dir.is_dir():
            raise SystemExit(f"error: font licences directory not found: {font_lic_dir}")
        ofl_files = sorted(p for p in font_lic_dir.glob("OFL-*.txt") if p.is_file())
        if not ofl_files:
            raise SystemExit(f"error: no OFL-*.txt font licence files found in {font_lic_dir}")
        for ofl_path in ofl_files:
            entries.append((f"docs/{ofl_path.name}", ofl_path.read_bytes(), False))

    entries.sort(key=lambda item: item[0])

    tmp_path: Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            dir=args.output_dir,
            prefix=f".{out_path.name}.",
            suffix=".tmp",
            delete=False,
        ) as fh:
            tmp_path = Path(fh.name)
        with zipfile.ZipFile(tmp_path, mode="w") as zf:
            for arcname, data, executable in entries:
                write_zip_bytes(zf, arcname, data, executable=executable)

        # Sanity-check the archive we just wrote
        with zipfile.ZipFile(tmp_path, mode="r") as zf:
            bad = zf.testzip()
            if bad is not None:
                raise SystemExit(f"error: corrupt zip entry in {tmp_path}: {bad}")
            bin_info = zf.getinfo(f"server/{bin_name}")
            unix_mode = stat.S_IMODE(bin_info.external_attr >> 16)
            if unix_mode & 0o111 == 0:
                raise SystemExit(f"error: {bin_info.filename} lacks executable mode bits ({oct(unix_mode)})")

        os.replace(tmp_path, out_path)
        tmp_path = None
    finally:
        if tmp_path is not None:
            tmp_path.unlink(missing_ok=True)

    with out_path.open("rb") as fh:
        digest = hashlib.file_digest(fh, "sha256").hexdigest()
    size_mib = out_path.stat().st_size / (1024 * 1024)
    print(f"wrote {out_path} ({size_mib:.2f} MiB, sha256={digest})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
