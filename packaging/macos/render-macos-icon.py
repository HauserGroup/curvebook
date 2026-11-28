#!/usr/bin/env python3
"""Render CurveBook's macOS application icon assets on a pure-white Apple squircle.

Outputs:
  assets/app-icon/curvebook-macos-512.png  512x512 RGBA runtime macOS Dock/window icon
  assets/app-icon/curvebook.icns           Multi-resolution macOS bundle icon (16-1024 px)

Uses only Python 3 standard library plus `inkscape` (or `resvg` / `rsvg-convert`) and
ImageMagick 7 (`magick`). Works cleanly across macOS and Linux with zero pip packages.
"""

from __future__ import annotations

import os
import shutil
import struct
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
ICON_DIR = os.path.join(ROOT, "assets", "app-icon")
SOURCE_PNG = os.path.join(ICON_DIR, "source", "approved-seven-pane.png")

# Official Apple macOS icon grid: 824x824 continuous-curvature squircle centered in 1024x1024.
CANVAS = 1024.0
INSET = 100.0
TILE = CANVAS - 2.0 * INSET  # 824.0
ART_WIDTH_FRAC = 0.90  # Curve fills the pure-white squircle boldly while clearing macOS's glass rim.

# Standard macOS ICNS PNG payload tags (10 sizes: 16..1024 px including Retina).
ICNS_SPECS = [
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


def apple_squircle_svg_path(x: float, y: float, s: float) -> str:
    """Return an SVG path string for Apple's continuous-curvature macOS squircle."""
    r = s * 0.2237
    p = r * 1.52866483
    c1 = r * 1.08849323
    c2 = r * 0.86840689
    c3 = r * 0.63149399
    c4 = r * 0.37282392
    c5 = r * 0.16906013
    c6 = r * 0.07491176
    return (
        f"M {x + p:.3f},{y:.3f} "
        f"L {x + s - p:.3f},{y:.3f} "
        f"C {x + s - c1:.3f},{y:.3f} {x + s - c2:.3f},{y:.3f} {x + s - c3:.3f},{y + c6:.3f} "
        f"C {x + s - c4:.3f},{y + c5:.3f} {x + s - c5:.3f},{y + c4:.3f} {x + s - c6:.3f},{y + c3:.3f} "
        f"C {x + s:.3f},{y + c2:.3f} {x + s:.3f},{y + c1:.3f} {x + s:.3f},{y + p:.3f} "
        f"L {x + s:.3f},{y + s - p:.3f} "
        f"C {x + s:.3f},{y + s - c1:.3f} {x + s:.3f},{y + s - c2:.3f} {x + s - c6:.3f},{y + s - c3:.3f} "
        f"C {x + s - c5:.3f},{y + s - c4:.3f} {x + s - c4:.3f},{y + s - c5:.3f} {x + s - c3:.3f},{y + s - c6:.3f} "
        f"C {x + s - c2:.3f},{y + s:.3f} {x + s - c1:.3f},{y + s:.3f} {x + s - p:.3f},{y + s:.3f} "
        f"L {x + p:.3f},{y + s:.3f} "
        f"C {x + c1:.3f},{y + s:.3f} {x + c2:.3f},{y + s:.3f} {x + c3:.3f},{y + s - c6:.3f} "
        f"C {x + c4:.3f},{y + s - c5:.3f} {x + c5:.3f},{y + s - c4:.3f} {x + c6:.3f},{y + s - c3:.3f} "
        f"C {x:.3f},{y + s - c2:.3f} {x:.3f},{y + s - c1:.3f} {x:.3f},{y + s - p:.3f} "
        f"L {x:.3f},{y + p:.3f} "
        f"C {x:.3f},{y + c1:.3f} {x:.3f},{y + c2:.3f} {x + c6:.3f},{y + c3:.3f} "
        f"C {x + c5:.3f},{y + c4:.3f} {x + c4:.3f},{y + c5:.3f} {x + c3:.3f},{y + c6:.3f} "
        f"C {x + c2:.3f},{y:.3f} {x + c1:.3f},{y:.3f} {x + p:.3f},{y:.3f} Z"
    )


def render_svg_to_png(svg_path: str, width: int, height: int, out_png: str) -> None:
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
        sys.exit("error: need resvg, rsvg-convert, or inkscape to render SVG icons")


def pack_icns(png_by_size: dict[int, bytes], out_path: str) -> None:
    """Pack clean PNG chunks into an Apple ICNS container."""
    chunks: list[bytes] = []
    for tag, sz in ICNS_SPECS:
        payload = png_by_size[sz]
        chunks.append(tag + struct.pack(">I", 8 + len(payload)) + payload)
    body = b"".join(chunks)
    header = b"icns" + struct.pack(">I", 8 + len(body))
    with open(out_path, "wb") as fh:
        fh.write(header + body)


def build_macos_app_icon(out_512: str, out_icns: str) -> None:
    if not shutil.which("magick"):
        sys.exit("error: ImageMagick 7 (magick) is required")
    if not os.path.isfile(SOURCE_PNG):
        sys.exit(f"error: source artwork missing: {SOURCE_PNG}")

    target_dir = os.path.join(ROOT, "target")
    os.makedirs(target_dir, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="macos-icon-", dir=target_dir) as tmp:
        # Compute exact visible bounding box (alpha > 5%) of approved-seven-pane.png.
        bbox_out = subprocess.check_output(
            ["magick", SOURCE_PNG, "-alpha", "extract", "-threshold", "5%", "-format", "%@", "info:"],
            text=True,
        ).strip()
        # Format: WxH+X+Y
        wh, x_s, y_s = bbox_out.split("+")
        bw_s, bh_s = wh.split("x")
        bw, bh, bx, by = int(bw_s), int(bh_s), int(x_s), int(y_s)

        trimmed = os.path.join(tmp, "trimmed.png")
        subprocess.run(
            ["magick", SOURCE_PNG, "-crop", f"{bw}x{bh}+{bx}+{by}", "+repage", "-strip", f"PNG32:{trimmed}"],
            check=True,
        )

        squircle_d = apple_squircle_svg_path(INSET, INSET, TILE)
        svg = f"""<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
  <title>CurveBook macOS Application Icon Tile</title>
  <defs>
    <clipPath id="squircleClip">
      <path d="{squircle_d}"/>
    </clipPath>
  </defs>
  <g clip-path="url(#squircleClip)">
    <rect x="{INSET:.1f}" y="{INSET:.1f}" width="{TILE:.1f}" height="{TILE:.1f}" fill="#ffffff"/>
    <path d="{squircle_d}" fill="none" stroke="#000000" stroke-opacity="0.06" stroke-width="2.5"/>
  </g>
</svg>
"""
        svg_path = os.path.join(tmp, "macos-tile.svg")
        with open(svg_path, "w", encoding="utf-8") as fh:
            fh.write(svg)

        tile_png = os.path.join(tmp, "tile-1024.png")
        render_svg_to_png(svg_path, 1024, 1024, tile_png)

        # Resize trimmed artwork with Lanczos and composite cleanly onto the pure-white Apple squircle,
        # adding Apple's HIG subtle drop shadow strictly inside the 100 px canvas margin.
        art_w = round(TILE * ART_WIDTH_FRAC)
        art_h = round(art_w * (bh / bw))
        art_x = round((CANVAS - art_w) / 2.0)
        art_y = round((CANVAS - art_h) / 2.0)
        art_scaled = os.path.join(tmp, "art-scaled.png")
        subprocess.run(
            ["magick", trimmed, "-filter", "Lanczos", "-resize", f"{art_w}x{art_h}!", "-strip", f"PNG32:{art_scaled}"],
            check=True,
        )
        master_clean = os.path.join(tmp, "master-1024-clean.png")
        subprocess.run(
            [
                "magick",
                "-size", "1024x1024", "xc:none",
                "(", tile_png, "-background", "#0f172a", "-shadow", "24x14+0+12", ")",
                "-gravity", "center", "-geometry", "+0+12", "-composite",
                tile_png, "-gravity", "northwest", "-geometry", "+0+0", "-composite",
                art_scaled, "-gravity", "northwest", "-geometry", f"+{art_x}+{art_y}", "-composite",
                "-strip",
                f"PNG32:{master_clean}",
            ],
            check=True,
        )

        # Generate crisp Lanczos downsamples for every macOS ICNS representation + 512px runtime icon.
        sizes = sorted({sz for _, sz in ICNS_SPECS})
        png_by_size: dict[int, bytes] = {}
        for sz in sizes:
            out_sz = os.path.join(tmp, f"icon-{sz}.png")
            if sz == 1024:
                shutil.copyfile(master_clean, out_sz)
            else:
                subprocess.run(
                    ["magick", master_clean, "-filter", "Lanczos", "-resize", f"{sz}x{sz}", "-strip", f"PNG32:{out_sz}"],
                    check=True,
                )
            with open(out_sz, "rb") as fh:
                png_by_size[sz] = fh.read()

        with open(out_512, "wb") as fh:
            fh.write(png_by_size[512])
        pack_icns(png_by_size, out_icns)


def main() -> None:
    out_512 = os.path.join(ICON_DIR, "curvebook-macos-512.png")
    out_icns = os.path.join(ICON_DIR, "curvebook.icns")
    build_macos_app_icon(out_512, out_icns)
    print(f"macos-icon: wrote {out_512} and {out_icns}")


if __name__ == "__main__":
    main()
