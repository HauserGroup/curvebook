#!/usr/bin/env python3
"""Regenerate macOS DMG window and volume assets in packaging/macos/dmg/.

Outputs:
  background.tiff   HiDPI dual-resolution TIFF (660x400 @ 72 dpi + 1320x800 @ 144 dpi, sRGB, Deflate)
  DS_Store          Clean synthetic Finder view metadata for volume "CurveBook"
  VolumeIcon.icns   Multi-resolution macOS DMG volume icon (16-1024 px including Retina)

Requires only Python 3 standard library, ImageMagick 7 (`magick`), and an SVG renderer
(`inkscape`, `resvg`, or `rsvg-convert`). No third-party Python packages are needed, and no
machine-local paths, usernames, volume UUIDs, or live timestamps are embedded in the outputs.

Usage:
  python3 packaging/macos/dmg/generate.py
"""

from __future__ import annotations

import datetime
import os
import plistlib
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))

# Keep in sync with packaging/macos/package.sh (volume name) and README.md (layout).
VOLUME = "CurveBook"
WIDTH, HEIGHT = 660, 400  # Finder window content area in pt (1x background size).
TITLE_BAR = 32
ICON_SIZE = 128
TEXT_SIZE = 13.0
ICONS = {
    "CurveBook.app": (185, 206),
    "Applications": (475, 206),
}
# Fixed deterministic date for the synthetic macOS Alias record (Finder resolves by path/volume name).
FIXED_DATE = datetime.datetime(2026, 11, 28, tzinfo=datetime.timezone.utc)
MAC_EPOCH = datetime.datetime(1904, 1, 1, tzinfo=datetime.timezone.utc)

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


def render_svg_to_png(svg_path: str, width: int, height: int, out_png: str) -> None:
    if shutil.which("inkscape"):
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
    elif shutil.which("resvg"):
        subprocess.run(["resvg", "-w", str(width), "-h", str(height), svg_path, out_png], check=True)
    elif shutil.which("rsvg-convert"):
        subprocess.run(["rsvg-convert", "-w", str(width), "-h", str(height), svg_path, "-o", out_png], check=True)
    else:
        sys.exit("error: need inkscape, resvg, or rsvg-convert to render SVG artwork")


def read_rgb_bytes(png_path: str, width: int, height: int) -> bytes:
    raw = subprocess.check_output(["magick", png_path, "-alpha", "off", "-depth", "8", "RGB:-"])
    expected = width * height * 3
    if len(raw) != expected:
        sys.exit(f"error: expected {expected} RGB bytes from {png_path}, got {len(raw)}")
    return raw


def horizontal_predict_rgb(rgb: bytes, width: int, height: int) -> bytes:
    """Apply TIFF Predictor=2 (horizontal differencing) for 8-bit 3-channel RGB rows."""
    stride = width * 3
    out = bytearray(len(rgb))
    for row in range(height):
        base = row * stride
        out[base : base + 3] = rgb[base : base + 3]
        for i in range(3, stride):
            out[base + i] = (rgb[base + i] - rgb[base + i - 3]) & 0xFF
    return bytes(out)


def load_srgb_icc_profile() -> bytes | None:
    candidates = [
        "/System/Library/ColorSync/Profiles/sRGB Profile.icc",
        "/usr/share/color/icc/colord/sRGB.icc",
    ]
    for path in candidates:
        if os.path.isfile(path):
            with open(path, "rb") as fh:
                return fh.read()
    return None


def write_hidpi_tiff(pages: list[tuple[int, int, int, bytes]], icc: bytes | None, out_path: str) -> None:
    """Write a deterministic multi-page opaque RGB Deflate HiDPI TIFF (72 dpi + 144 dpi)."""
    # Classic little-endian TIFF header: 'II', 42, offset to first IFD.
    buf = bytearray(b"II\x2a\x00\x00\x00\x00\x00")
    prev_next_ifd_pos = 4

    # Write shared ICC profile once if available.
    icc_offset = 0
    if icc:
        icc_offset = len(buf)
        buf.extend(icc)
        if len(buf) & 1:
            buf.append(0)

    for width, height, dpi, rgb in pages:
        predicted = horizontal_predict_rgb(rgb, width, height)
        compressed = zlib.compress(predicted, level=9)
        data_offset = len(buf)
        buf.extend(compressed)
        if len(buf) & 1:
            buf.append(0)

        bps_offset = len(buf)
        buf.extend(struct.pack("<HHH", 8, 8, 8))
        xres_offset = len(buf)
        buf.extend(struct.pack("<II", dpi, 1))
        yres_offset = len(buf)
        buf.extend(struct.pack("<II", dpi, 1))

        # TIFF tags must be sorted in ascending tag ID order.
        entries: list[tuple[int, int, int, int]] = [
            (256, 4, 1, width),          # ImageWidth (LONG)
            (257, 4, 1, height),         # ImageLength (LONG)
            (258, 3, 3, bps_offset),     # BitsPerSample (3x SHORT)
            (259, 3, 1, 8),              # Compression = 8 (Adobe Deflate)
            (262, 3, 1, 2),              # PhotometricInterpretation = 2 (RGB)
            (273, 4, 1, data_offset),    # StripOffsets
            (274, 3, 1, 1),              # Orientation = 1 (top-left)
            (277, 3, 1, 3),              # SamplesPerPixel = 3
            (278, 4, 1, height),         # RowsPerStrip = full image
            (279, 4, 1, len(compressed)),  # StripByteCounts
            (282, 5, 1, xres_offset),    # XResolution (RATIONAL)
            (283, 5, 1, yres_offset),    # YResolution (RATIONAL)
            (284, 3, 1, 1),              # PlanarConfiguration = 1 (chunky)
            (296, 3, 1, 2),              # ResolutionUnit = 2 (inches)
            (317, 3, 1, 2),              # Predictor = 2 (horizontal differencing)
        ]
        if icc:
            entries.append((34675, 7, len(icc), icc_offset))  # ICCProfile (UNDEFINED)

        ifd_offset = len(buf)
        struct.pack_into("<I", buf, prev_next_ifd_pos, ifd_offset)
        buf.extend(struct.pack("<H", len(entries)))
        for tag, typ, cnt, val in entries:
            buf.extend(struct.pack("<HHII", tag, typ, cnt, val))
        prev_next_ifd_pos = len(buf)
        buf.extend(struct.pack("<I", 0))

    with open(out_path, "wb") as fh:
        fh.write(buf)


def build_background_tiff(svg_path: str, out_tiff: str) -> None:
    target_dir = os.path.join(ROOT, "target")
    os.makedirs(target_dir, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="dmg-bg-", dir=target_dir) as tmp:
        pages: list[tuple[int, int, int, bytes]] = []
        for scale, dpi in ((1, 72), (2, 144)):
            w, h = WIDTH * scale, HEIGHT * scale
            png = os.path.join(tmp, f"bg-{scale}x.png")
            render_svg_to_png(svg_path, w, h, png)
            pages.append((w, h, dpi, read_rgb_bytes(png, w, h)))
    write_hidpi_tiff(pages, load_srgb_icc_profile(), out_tiff)


def build_volume_icon_icns(svg_path: str, out_icns: str) -> None:
    source_png = os.path.join(ROOT, "assets", "app-icon", "source", "approved-seven-pane.png")
    if not os.path.isfile(source_png):
        sys.exit(f"error: source artwork missing: {source_png}")

    target_dir = os.path.join(ROOT, "target")
    os.makedirs(target_dir, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="dmg-volicon-", dir=target_dir) as tmp:
        chassis = os.path.join(tmp, "chassis-1024.png")
        render_svg_to_png(svg_path, 1024, 1024, chassis)

        # Trim source seven-pane logo to exact visible bounds and composite onto the white top deck (y=100..802, center=451).
        bbox_out = subprocess.check_output(
            ["magick", source_png, "-alpha", "extract", "-threshold", "5%", "-format", "%@", "info:"],
            text=True,
        ).strip()
        wh, x_s, y_s = bbox_out.split("+")
        bw, bh = (int(v) for v in wh.split("x"))
        bx, by = int(x_s), int(y_s)

        art_w = 684
        art_h = round(art_w * (bh / bw))
        art_x = round((1024 - art_w) / 2.0)
        art_y = round(451 - art_h / 2.0)
        art_scaled = os.path.join(tmp, "art-scaled.png")
        subprocess.run(
            [
                "magick",
                source_png,
                "-crop", f"{bw}x{bh}+{bx}+{by}",
                "+repage",
                "-filter", "Lanczos",
                "-resize", f"{art_w}x{art_h}!",
                "-strip",
                f"PNG32:{art_scaled}",
            ],
            check=True,
        )

        clean = os.path.join(tmp, "vol-1024-clean.png")
        subprocess.run(
            [
                "magick",
                "-size", "1024x1024", "xc:none",
                "(", chassis, "-background", "#0f172a", "-shadow", "28x18+0+16", ")",
                "-gravity", "center", "-geometry", "+0+16", "-composite",
                chassis, "-gravity", "northwest", "-geometry", "+0+0", "-composite",
                art_scaled, "-gravity", "northwest", "-geometry", f"+{art_x}+{art_y}", "-composite",
                "-strip",
                f"PNG32:{clean}",
            ],
            check=True,
        )

        png_by_size: dict[int, bytes] = {}
        for sz in sorted({s for _, s in ICNS_SPECS}):
            out_sz = os.path.join(tmp, f"vol-{sz}.png")
            if sz == 1024:
                shutil.copyfile(clean, out_sz)
            else:
                subprocess.run(
                    ["magick", clean, "-filter", "Lanczos", "-resize", f"{sz}x{sz}", "-strip", f"PNG32:{out_sz}"],
                    check=True,
                )
            with open(out_sz, "rb") as fh:
                png_by_size[sz] = fh.read()

        chunks = [tag + struct.pack(">I", 8 + len(png_by_size[sz])) + png_by_size[sz] for tag, sz in ICNS_SPECS]
        body = b"".join(chunks)
        with open(out_icns, "wb") as fh:
            fh.write(b"icns" + struct.pack(">I", 8 + len(body)) + body)


def build_background_alias(volume: str) -> bytes:
    """Build a deterministic macOS Alias v2 record pointing to /.background/background.tiff."""
    mac_secs = int((FIXED_DATE - MAC_EPOCH).total_seconds())
    vol_b = volume.encode("ascii")
    fname = "background.tiff"
    fname_b = fname.encode("ascii")
    folder = ".background"
    folder_b = folder.encode("ascii")

    if len(vol_b) > 27 or len(fname_b) > 63:
        sys.exit("error: volume or background filename exceeds macOS Alias v2 fixed fields")

    def tlv(tag: int, val: bytes) -> bytes:
        pad = b"\x00" if (len(val) & 1) else b""
        return struct.pack(">hH", tag, len(val)) + val + pad

    mac_secs_64 = struct.pack(">Q", mac_secs << 16)
    fname_u16 = struct.pack(">H", len(fname)) + fname.encode("utf-16-be")
    vol_u16 = struct.pack(">H", len(volume)) + volume.encode("utf-16-be")
    carbon_path = f"{volume}:{folder}:\x00{fname}".encode("ascii")
    posix_path = f"/{folder}/{fname}".encode("ascii")
    vol_posix = f"/Volumes/{volume}".encode("ascii")

    extra = b"".join(
        [
            tlv(0, folder_b),
            tlv(16, mac_secs_64),
            tlv(17, mac_secs_64),
            tlv(1, struct.pack(">I", 25)),
            tlv(2, carbon_path),
            tlv(14, fname_u16),
            tlv(15, vol_u16),
            tlv(18, posix_path),
            tlv(19, vol_posix),
            struct.pack(">hH", -1, 0),
        ]
    )

    total_len = 150 + len(extra)
    header = bytearray(150)
    struct.pack_into(">I", header, 0, 0)                  # userType
    struct.pack_into(">H", header, 4, total_len)          # recordSize
    struct.pack_into(">H", header, 6, 2)                  # version = 2
    struct.pack_into(">H", header, 8, 0)                  # kind = file (0)
    header[10] = len(vol_b)
    header[11 : 11 + len(vol_b)] = vol_b
    struct.pack_into(">I", header, 38, mac_secs)          # volume creation date
    header[42:44] = b"H+"                                 # HFS+ signature
    struct.pack_into(">H", header, 44, 5)                 # disk type = ejectable (5)
    struct.pack_into(">I", header, 46, 25)                # parent CNID hint
    header[50] = len(fname_b)
    header[51 : 51 + len(fname_b)] = fname_b
    struct.pack_into(">I", header, 114, 26)               # target CNID hint
    struct.pack_into(">I", header, 118, mac_secs)         # target creation date
    header[122:130] = b"\x00" * 8                         # file type / creator
    struct.pack_into(">h", header, 130, -1)               # nlvlFrom
    struct.pack_into(">h", header, 132, -1)               # nlvlTo
    struct.pack_into(">I", header, 134, 0x00000D02)       # volume attributes
    struct.pack_into(">H", header, 138, 0)                # volume filesystem ID
    return bytes(header) + extra


def encode_ds_record(filename: str, code: bytes, dtype: bytes, value: bytes) -> bytes:
    name_u16 = filename.encode("utf-16-be")
    rec = bytearray()
    rec.extend(struct.pack(">I", len(filename)))
    rec.extend(name_u16)
    rec.extend(code)
    rec.extend(dtype)
    if dtype == b"blob":
        rec.extend(struct.pack(">I", len(value)))
        rec.extend(value)
    elif dtype == b"long":
        rec.extend(value)
    else:
        raise ValueError(f"unsupported DS_Store type: {dtype!r}")
    return bytes(rec)


def write_ds_store(out_path: str) -> None:
    """Write a minimal, deterministic Finder .DS_Store Buddy/B-tree file from scratch."""
    bwsp_plist = plistlib.dumps(
        {
            "ContainerShowSidebar": False,
            "ShowSidebar": False,
            "ShowStatusBar": False,
            "ShowTabView": False,
            "ShowToolbar": False,
            "WindowBounds": f"{{{{200, 528}}, {{{WIDTH}, {HEIGHT + TITLE_BAR}}}}}",
        },
        fmt=plistlib.FMT_BINARY,
        sort_keys=True,
    )
    icvp_plist = plistlib.dumps(
        {
            "arrangeBy": "none",
            "backgroundColorBlue": 1.0,
            "backgroundColorGreen": 1.0,
            "backgroundColorRed": 1.0,
            "backgroundImageAlias": build_background_alias(VOLUME),
            "backgroundType": 2,
            "gridOffsetX": 0.0,
            "gridOffsetY": 0.0,
            "gridSpacing": 100.0,
            "iconSize": float(ICON_SIZE),
            "labelOnBottom": True,
            "showIconPreview": True,
            "showItemInfo": False,
            "textSize": float(TEXT_SIZE),
            "viewOptionsVersion": 1,
        },
        fmt=plistlib.FMT_BINARY,
        sort_keys=True,
    )

    records: list[tuple[str, bytes, bytes, bytes]] = [
        (".", b"bwsp", b"blob", bwsp_plist),
        (".", b"icvp", b"blob", icvp_plist),
        (".", b"vSrn", b"long", struct.pack(">I", 1)),
    ]
    for name, (ix, iy) in ICONS.items():
        iloc = struct.pack(">II6sH", ix, iy, b"\xff\xff\xff\xff\xff\xff", 0)
        records.append((name, b"Iloc", b"blob", iloc))
    # B-tree keys are ordered case-insensitively by filename, then by 4-char code.
    records.sort(key=lambda r: (r[0].lower(), r[1]))

    # Leaf B-tree node (4096 bytes = 2^12).
    node = bytearray(4096)
    struct.pack_into(">II", node, 0, 0, len(records))
    pos = 8
    for fname, code, dtype, val in records:
        encoded = encode_ds_record(fname, code, dtype, val)
        if pos + len(encoded) > len(node):
            sys.exit("error: DS_Store records exceed single 4096-byte leaf page")
        node[pos : pos + len(encoded)] = encoded
        pos += len(encoded)

    # DSDB superblock (32 bytes = 2^5): root_node=2, levels=0, records=N, nodes=1, page_size=4096.
    dsdb = bytearray(32)
    struct.pack_into(">IIIII", dsdb, 0, 2, 0, len(records), 1, 4096)

    # Buddy allocator layout inside 16384-byte data area (+ 4-byte leading alignment = 16388 bytes):
    #   Block 0 (root bookkeeping, 2048 B = 2^11) at offset 0x0800 (encoded 0x0800 | 11)
    #   Block 1 (DSDB superblock,  32 B = 2^5)    at offset 0x0020 (encoded 0x0020 | 5)
    #   Block 2 (B-tree root leaf, 4096 B = 2^12) at offset 0x1000 (encoded 0x1000 | 12)
    # Free lists cover the remaining power-of-2 buddy intervals of [0x0000..0x4000):
    #   [0x0000..0x0020) reserved for Buddy header (0x20 bytes)
    #   [0x0020..0x0040) -> Block 1 (32 B)
    #   Free: 0x0040 (2^6), 0x0080 (2^7), 0x0100 (2^8), 0x0200 (2^9), 0x0400 (2^10), 0x2000 (2^13)
    root_block = bytearray(2048)
    struct.pack_into(">II", root_block, 0, 3, 0)  # 3 allocated blocks, unknown=0
    struct.pack_into(">I", root_block, 8, 0x0800 | 11)
    struct.pack_into(">I", root_block, 12, 0x0020 | 5)
    struct.pack_into(">I", root_block, 16, 0x1000 | 12)

    toc_pos = 8 + 256 * 4
    struct.pack_into(">I", root_block, toc_pos, 1)  # 1 TOC entry ("DSDB" -> block 1)
    toc_pos += 4
    root_block[toc_pos] = 4
    root_block[toc_pos + 1 : toc_pos + 5] = b"DSDB"
    struct.pack_into(">I", root_block, toc_pos + 5, 1)
    fl_pos = toc_pos + 9

    free_by_exp = {6: [0x0040], 7: [0x0080], 8: [0x0100], 9: [0x0200], 10: [0x0400], 13: [0x2000]}
    for exp in range(32):
        addrs = free_by_exp.get(exp, [])
        struct.pack_into(">I", root_block, fl_pos, len(addrs))
        fl_pos += 4
        for a in addrs:
            struct.pack_into(">I", root_block, fl_pos, a)
            fl_pos += 4

    # Assemble complete 16388-byte file (4-byte alignment header + 16384-byte Buddy arena).
    arena = bytearray(16384)
    arena[0:4] = b"Bud1"
    struct.pack_into(">III", arena, 4, 0x0800, 2048, 0x0800)
    arena[0x0020 : 0x0020 + len(dsdb)] = dsdb
    arena[0x0800 : 0x0800 + len(root_block)] = root_block
    arena[0x1000 : 0x1000 + len(node)] = node

    with open(out_path, "wb") as fh:
        fh.write(struct.pack(">I", 1))
        fh.write(arena)


def main() -> None:
    if not shutil.which("magick"):
        sys.exit("error: ImageMagick 7 (magick) is required")
    bg_svg = os.path.join(HERE, "background.svg")
    vol_svg = os.path.join(HERE, "volume-icon.svg")
    out_tiff = os.path.join(HERE, "background.tiff")
    out_icns = os.path.join(HERE, "VolumeIcon.icns")
    out_ds = os.path.join(HERE, "DS_Store")

    build_background_tiff(bg_svg, out_tiff)
    build_volume_icon_icns(vol_svg, out_icns)
    write_ds_store(out_ds)
    print(f"dmg: wrote {out_tiff}, {out_icns}, and {out_ds}")


if __name__ == "__main__":
    main()
