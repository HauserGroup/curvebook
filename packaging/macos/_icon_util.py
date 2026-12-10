"""Shared SVG, ICNS, and ImageMagick helpers for macOS icon generators."""

from __future__ import annotations

import os
import shutil
import struct
import subprocess
import sys
import tempfile

# Standard macOS ICNS PNG payload tags (10 sizes: 16..1024 px including Retina).
ICNS_SPECS: list[tuple[bytes, int]] = [
    (b"icp4", 16),
    (b"ic11", 32),
    (b"icp5", 32),
    (b"ic12", 64),
    (b"ic07", 128),
    (b"ic13", 256),
    (b"ic08", 256),
    (b"ic14", 512),
    (b"ic09", 512),
    (b"ic10", 1024),
]


def render_svg_to_png(svg_path: str, width: int, height: int, out_png: str) -> None:
    """Rasterize `svg_path` to `out_png` at `width`x`height` using resvg, rsvg-convert, or inkscape."""
    if shutil.which("resvg"):
        subprocess.run(["resvg", "-w", str(width), "-h", str(height), svg_path, out_png], check=True)
    elif shutil.which("rsvg-convert"):
        subprocess.run(["rsvg-convert", "-w", str(width), "-h", str(height), svg_path, "-o", out_png], check=True)
    elif shutil.which("inkscape"):
        env = os.environ.copy()
        with tempfile.TemporaryDirectory(dir=os.path.dirname(out_png)) as cfg:
            env["HOME"] = cfg
            env["XDG_CONFIG_HOME"] = cfg
            env["XDG_CACHE_HOME"] = cfg
            subprocess.run(
                [
                    "inkscape",
                    svg_path,
                    "--export-type=png",
                    f"--export-width={width}",
                    f"--export-height={height}",
                    f"--export-filename={out_png}",
                ],
                check=True,
                env=env,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
    else:
        sys.exit("error: need resvg, rsvg-convert, or inkscape to render SVG artwork")


def detect_visible_bbox(png_path: str) -> tuple[int, int, int, int]:
    """Return `(width, height, x, y)` of the visible alpha > 5% bounding box of `png_path`."""
    bbox_out = subprocess.check_output(
        ["magick", png_path, "-alpha", "extract", "-threshold", "5%", "-format", "%@", "info:"],
        text=True,
    ).strip()
    wh, x_s, y_s = bbox_out.split("+")
    bw_s, bh_s = wh.split("x")
    return int(bw_s), int(bh_s), int(x_s), int(y_s)


def render_icns_sizes(master_png: str, tmp_dir: str, prefix: str = "icon") -> dict[int, bytes]:
    """Read the 1024px master PNG directly and downsample all smaller ICNS sizes in one `magick` call."""
    sizes = sorted({sz for _, sz in ICNS_SPECS})
    png_by_size: dict[int, bytes] = {}
    downsample_sizes = [sz for sz in sizes if sz != 1024]

    if 1024 in sizes:
        with open(master_png, "rb") as fh:
            png_by_size[1024] = fh.read()

    if downsample_sizes:
        cmd = ["magick", master_png]
        out_paths: dict[int, str] = {}
        for sz in downsample_sizes:
            out_sz = os.path.join(tmp_dir, f"{prefix}-{sz}.png")
            out_paths[sz] = out_sz
            cmd.extend(
                [
                    "(",
                    "+clone",
                    "-filter",
                    "Lanczos",
                    "-resize",
                    f"{sz}x{sz}",
                    "-strip",
                    "-write",
                    f"PNG32:{out_sz}",
                    "+delete",
                    ")",
                ]
            )
        cmd.append("null:")
        subprocess.run(cmd, check=True)
        for sz, out_sz in out_paths.items():
            with open(out_sz, "rb") as fh:
                png_by_size[sz] = fh.read()

    return png_by_size


def pack_icns(png_by_size: dict[int, bytes], out_path: str) -> None:
    """Pack clean PNG chunks into an Apple ICNS container."""
    chunks = [tag + struct.pack(">I", 8 + len(png_by_size[sz])) + png_by_size[sz] for tag, sz in ICNS_SPECS]
    body = b"".join(chunks)
    header = b"icns" + struct.pack(">I", 8 + len(body))
    with open(out_path, "wb") as fh:
        fh.write(header + body)
