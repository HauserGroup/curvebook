//! End-to-end tests for deterministic CPU rasterization, PNG `IHDR`/`pHYs`/`IDAT` encoding,
//! and baseline TIFF 6.0 (`None`, `Deflate`, `Lzw`) export across `72..=1200` DPI.

use std::io::Read;

use crc32fast::Hasher;
use curvebook_chart::{
    ChartScene, FillPaint, LineCap, LineJoin, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor,
    compile_graph, compile_layout,
};
use curvebook_doc::{
    DataSheet, GraphSheet, LayoutItem, LayoutSheet, LayoutSpec, ProjectDocument, RectPt as DocRectPt, SheetId, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_palette::{LineDashStyle, OKABE_ITO_BLUE, OKABE_ITO_VERMILION, Rgba8};
use curvebook_render::{RasterImage, RenderError, RenderTargetSpec, TiffCompression, encode_png, encode_tiff, render_scene};
use curvebook_text::parse_markup;
use flate2::read::ZlibDecoder;

struct DecodedPng {
    width: u32,
    height: u32,
    bit_depth: u8,
    color_type: u8,
    srgb_intent: Option<u8>,
    phys_x_ppm: u32,
    phys_y_ppm: u32,
    phys_unit: u8,
    rgba: Vec<u8>,
}

fn read_u32_be(bytes: &[u8], off: usize) -> u32 {
    let arr: Option<[u8; 4]> = bytes.get(off..off + 4).and_then(|s| s.try_into().ok());
    assert!(arr.is_some(), "u32_be offset {off} out of bounds");
    u32::from_be_bytes(arr.unwrap_or([0; 4]))
}

fn decode_and_verify_png(bytes: &[u8]) -> DecodedPng {
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "missing PNG signature");
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bit_depth = 0u8;
    let mut color_type = 0u8;
    let mut srgb_intent = None;
    let mut phys_x_ppm = 0u32;
    let mut phys_y_ppm = 0u32;
    let mut phys_unit = 0u8;
    let mut saw_ihdr = false;
    let mut saw_phys = false;
    let mut saw_iend = false;
    let mut idat = Vec::new();

    while pos < bytes.len() {
        let len = read_u32_be(bytes, pos) as usize;
        let chunk_type_opt: Option<[u8; 4]> = bytes.get(pos + 4..pos + 8).and_then(|s| s.try_into().ok());
        assert!(chunk_type_opt.is_some(), "PNG chunk type out of bounds");
        let chunk_type = chunk_type_opt.unwrap_or([0; 4]);
        let data_start = pos + 8;
        let data_end = data_start + len;
        let data_opt = bytes.get(data_start..data_end);
        assert!(data_opt.is_some(), "PNG chunk data out of bounds");
        let data = data_opt.unwrap_or(&[]);
        let expected_crc = read_u32_be(bytes, data_end);

        let mut hasher = Hasher::new();
        hasher.update(&chunk_type);
        hasher.update(data);
        assert_eq!(hasher.finalize(), expected_crc, "CRC mismatch on PNG chunk {:?}", std::str::from_utf8(&chunk_type));

        match &chunk_type {
            b"IHDR" => {
                assert_eq!(len, 13);
                width = read_u32_be(data, 0);
                height = read_u32_be(data, 4);
                let ihdr_tail: Option<[u8; 5]> = data.get(8..13).and_then(|s| s.try_into().ok());
                assert!(ihdr_tail.is_some(), "IHDR tail out of bounds");
                let [bd, ct, comp, filt, inter] = ihdr_tail.unwrap_or([0; 5]);
                bit_depth = bd;
                color_type = ct;
                assert_eq!(comp, 0, "compression method must be 0");
                assert_eq!(filt, 0, "filter method must be 0");
                assert_eq!(inter, 0, "interlace method must be 0");
                saw_ihdr = true;
            }
            b"sRGB" => {
                assert_eq!(len, 1, "sRGB chunk must be 1 byte");
                srgb_intent = data.first().copied();
            }
            b"pHYs" => {
                assert_eq!(len, 9);
                phys_x_ppm = read_u32_be(data, 0);
                phys_y_ppm = read_u32_be(data, 4);
                let unit_opt = data.get(8).copied();
                assert!(unit_opt.is_some(), "pHYs unit out of bounds");
                phys_unit = unit_opt.unwrap_or(0);
                saw_phys = true;
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => {
                assert_eq!(len, 0);
                saw_iend = true;
            }
            _ => {}
        }
        pos = data_end + 4;
    }

    assert!(saw_ihdr && saw_phys && saw_iend, "missing required PNG chunks");
    assert_eq!(pos, bytes.len());

    let mut decoder = ZlibDecoder::new(idat.as_slice());
    let mut raw = Vec::new();
    assert!(decoder.read_to_end(&mut raw).is_ok(), "zlib decode IDAT failed");

    let bpp: usize = match color_type {
        0 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        other => panic!("unexpected PNG color type {other}"),
    };
    let pixels = unfilter_png_scanlines(&raw, width, height, bpp);
    let rgba = match color_type {
        0 => expand_gray_to_rgba(&pixels),
        2 => expand_rgb_to_rgba(&pixels),
        4 => expand_gray_alpha_to_rgba(&pixels),
        6 => pixels,
        other => panic!("unexpected PNG color type {other}"),
    };

    DecodedPng { width, height, bit_depth, color_type, srgb_intent, phys_x_ppm, phys_y_ppm, phys_unit, rgba }
}

fn expand_gray_to_rgba(gray: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(gray.len() * 4);
    for &g in gray {
        out.extend_from_slice(&[g, g, g, u8::MAX]);
    }
    out
}

fn expand_gray_alpha_to_rgba(gray_alpha: &[u8]) -> Vec<u8> {
    let (chunks, rem) = gray_alpha.as_chunks::<2>();
    assert!(rem.is_empty(), "GrayscaleAlpha buffer length must be a multiple of 2");
    let mut out = Vec::with_capacity(chunks.len() * 4);
    for &[g, a] in chunks {
        out.extend_from_slice(&[g, g, g, a]);
    }
    out
}

fn expand_rgb_to_rgba(rgb: &[u8]) -> Vec<u8> {
    let (chunks, rem) = rgb.as_chunks::<3>();
    assert!(rem.is_empty(), "RGB buffer length must be a multiple of 3");
    let mut out = Vec::with_capacity(chunks.len() * 4);
    for &[r, g, b] in chunks {
        out.extend_from_slice(&[r, g, b, u8::MAX]);
    }
    out
}

fn unfilter_png_scanlines(raw: &[u8], width: u32, height: u32, bpp: usize) -> Vec<u8> {
    let stride = (width as usize) * bpp;
    assert_eq!(raw.len(), (stride + 1) * (height as usize));
    let mut pixels = vec![0u8; stride * (height as usize)];

    for y in 0..(height as usize) {
        let src_row_opt = raw.get(y * (stride + 1)..(y + 1) * (stride + 1)).and_then(<[u8]>::split_first);
        assert!(src_row_opt.is_some(), "PNG scanline out of bounds");
        let (&filter, filt_bytes) = src_row_opt.unwrap_or((&0, &[]));
        let (prev_rows, curr_rows) = pixels.split_at_mut(y * stride);
        let curr = curr_rows.get_mut(..stride).unwrap_or(&mut []);
        assert_eq!(curr.len(), stride);
        let prev = if y > 0 { prev_rows.get((y - 1) * stride..).unwrap_or(&[]) } else { &[] };

        assert!(filter <= 4, "unexpected PNG filter byte {filter}");
        for x in 0..stride {
            let a = x.checked_sub(bpp).and_then(|idx| curr.get(idx).copied()).unwrap_or(0);
            let b = prev.get(x).copied().unwrap_or(0);
            let c = x.checked_sub(bpp).and_then(|idx| prev.get(idx).copied()).unwrap_or(0);
            let fb = filt_bytes.get(x).copied().unwrap_or(0);
            let recon = match filter {
                0 => fb,
                1 => fb.wrapping_add(a),
                2 => fb.wrapping_add(b),
                3 => fb.wrapping_add(((u16::from(a) + u16::from(b)) / 2) as u8),
                _ => fb.wrapping_add(paeth_predictor(a, b, c)),
            };
            if let Some(slot) = curr.get_mut(x) {
                *slot = recon;
            }
        }
    }
    pixels
}

fn paeth_predictor(a: u8, b: u8, c: u8) -> u8 {
    let ia = i32::from(a);
    let ib = i32::from(b);
    let ic = i32::from(c);
    let p = ia + ib - ic;
    let pa = (p - ia).abs();
    let pb = (p - ib).abs();
    let pc = (p - ic).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

struct DecodedTiff {
    width: u32,
    height: u32,
    compression: u16,
    samples_per_pixel: u16,
    rows_per_strip: u32,
    strip_count: usize,
    x_res_num: u32,
    x_res_den: u32,
    y_res_num: u32,
    y_res_den: u32,
    res_unit: u16,
    extra_samples: Option<u16>,
    rgba: Vec<u8>,
}

fn read_u16_le(bytes: &[u8], off: usize) -> u16 {
    let arr: Option<[u8; 2]> = bytes.get(off..off + 2).and_then(|s| s.try_into().ok());
    assert!(arr.is_some(), "u16_le offset {off} out of bounds");
    u16::from_le_bytes(arr.unwrap_or([0; 2]))
}

fn read_u32_le(bytes: &[u8], off: usize) -> u32 {
    let arr: Option<[u8; 4]> = bytes.get(off..off + 4).and_then(|s| s.try_into().ok());
    assert!(arr.is_some(), "u32_le offset {off} out of bounds");
    u32::from_le_bytes(arr.unwrap_or([0; 4]))
}

fn decode_and_verify_tiff(bytes: &[u8]) -> DecodedTiff {
    assert_eq!(bytes.get(0..2), Some(b"II".as_slice()), "little-endian TIFF header expected");
    assert_eq!(read_u16_le(bytes, 2), 42, "TIFF magic 42 expected");
    let ifd_off = read_u32_le(bytes, 4) as usize;
    let count = read_u16_le(bytes, ifd_off) as usize;
    assert!(count >= 12, "expected baseline IFD tags");

    let mut prev_tag = 0u16;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut compression = 0u16;
    let mut strip_offsets = Vec::new();
    let mut strip_byte_counts = Vec::new();
    let mut rows_per_strip = 0u32;
    let mut x_res = (0u32, 0u32);
    let mut y_res = (0u32, 0u32);
    let mut res_unit = 0u16;
    let mut extra_samples = None;
    let mut samples_per_pixel = 0u16;
    let mut photometric = 0u16;
    let mut bps_off = 0usize;
    let mut bps_cnt = 0u32;

    for i in 0..count {
        let entry = ifd_off + 2 + i * 12;
        let tag = read_u16_le(bytes, entry);
        assert!(tag > prev_tag, "IFD tags must be strictly sorted ascending: {prev_tag} -> {tag}");
        prev_tag = tag;
        let ty = read_u16_le(bytes, entry + 2);
        let cnt = read_u32_le(bytes, entry + 4);
        let val_u32 = read_u32_le(bytes, entry + 8);
        let val_u16 = read_u16_le(bytes, entry + 8);

        match tag {
            256 => width = val_u32,
            257 => height = val_u32,
            258 => {
                assert_eq!(ty, 3);
                bps_cnt = cnt;
                bps_off = val_u32 as usize;
            }
            259 => compression = val_u16,
            262 => photometric = val_u16,
            273 => {
                assert_eq!(ty, 4);
                strip_offsets = read_tiff_long_array(bytes, cnt, val_u32);
            }
            277 => samples_per_pixel = val_u16,
            278 => rows_per_strip = val_u32,
            279 => {
                assert_eq!(ty, 4);
                strip_byte_counts = read_tiff_long_array(bytes, cnt, val_u32);
            }
            282 => {
                assert_eq!(ty, 5);
                let off = val_u32 as usize;
                x_res = (read_u32_le(bytes, off), read_u32_le(bytes, off + 4));
            }
            283 => {
                assert_eq!(ty, 5);
                let off = val_u32 as usize;
                y_res = (read_u32_le(bytes, off), read_u32_le(bytes, off + 4));
            }
            296 => res_unit = val_u16,
            338 => extra_samples = Some(val_u16),
            _ => {}
        }
    }

    assert_eq!(read_u32_le(bytes, ifd_off + 2 + count * 12), 0, "single IFD expected");
    assert_eq!(photometric, 2);
    assert!(matches!(samples_per_pixel, 3 | 4), "unexpected SamplesPerPixel {samples_per_pixel}");
    assert_eq!(bps_cnt, u32::from(samples_per_pixel));
    assert_eq!(res_unit, 2);
    assert!(rows_per_strip >= 1 && rows_per_strip <= height, "invalid RowsPerStrip {rows_per_strip}");
    if samples_per_pixel == 4 {
        assert_eq!(extra_samples, Some(2));
    } else {
        assert_eq!(extra_samples, None, "opaque RGB TIFF must omit ExtraSamples");
    }
    for ch in 0..usize::from(samples_per_pixel) {
        assert_eq!(read_u16_le(bytes, bps_off + ch * 2), 8);
    }

    assert_eq!(strip_offsets.len(), strip_byte_counts.len());
    assert!(!strip_offsets.is_empty());
    let expected_strips = height.div_ceil(rows_per_strip) as usize;
    assert_eq!(strip_offsets.len(), expected_strips);
    assert!(matches!(compression, 1 | 5 | 8), "unexpected TIFF compression code {compression}");

    let raw_pixels = decode_tiff_strips(bytes, &strip_offsets, &strip_byte_counts, compression);
    let rgba = if samples_per_pixel == 3 { expand_rgb_to_rgba(&raw_pixels) } else { raw_pixels };

    DecodedTiff {
        width,
        height,
        compression,
        samples_per_pixel,
        rows_per_strip,
        strip_count: strip_offsets.len(),
        x_res_num: x_res.0,
        x_res_den: x_res.1,
        y_res_num: y_res.0,
        y_res_den: y_res.1,
        res_unit,
        extra_samples,
        rgba,
    }
}

fn read_tiff_long_array(bytes: &[u8], cnt: u32, val_u32: u32) -> Vec<usize> {
    if cnt == 1 {
        return vec![val_u32 as usize];
    }
    let base = val_u32 as usize;
    (0..(cnt as usize)).map(|s| read_u32_le(bytes, base + s * 4) as usize).collect()
}

fn decode_tiff_strips(bytes: &[u8], strip_offsets: &[usize], strip_byte_counts: &[usize], compression: u16) -> Vec<u8> {
    let mut raw_pixels = Vec::new();
    for (&strip_off, &strip_bytes) in strip_offsets.iter().zip(strip_byte_counts) {
        let strip = bytes.get(strip_off..strip_off + strip_bytes).unwrap_or(&[]);
        assert_eq!(strip.len(), strip_bytes, "TIFF strip slice");
        match compression {
            1 => raw_pixels.extend_from_slice(strip),
            8 => {
                let mut dec = ZlibDecoder::new(strip);
                assert!(dec.read_to_end(&mut raw_pixels).is_ok(), "decode TIFF deflate strip failed");
            }
            _ => raw_pixels.extend_from_slice(&decode_tiff_lzw(strip)),
        }
    }
    raw_pixels
}

/// Clean-room TIFF 6.0 MSB-first LZW decoder implementing TIFF early-change code widths (9..=12 bits).
fn decode_tiff_lzw(encoded: &[u8]) -> Vec<u8> {
    struct BitReader<'a> {
        data: &'a [u8],
        byte_pos: usize,
        bit_buf: u32,
        bit_count: u8,
    }
    impl<'a> BitReader<'a> {
        fn next_code(&mut self, bits: u8) -> Option<u16> {
            while self.bit_count < bits {
                let &b = self.data.get(self.byte_pos)?;
                self.byte_pos += 1;
                self.bit_buf = (self.bit_buf << 8) | u32::from(b);
                self.bit_count += 8;
            }
            self.bit_count -= bits;
            let mask = (1u32 << bits) - 1;
            Some(((self.bit_buf >> self.bit_count) & mask) as u16)
        }
    }

    let mut reader = BitReader { data: encoded, byte_pos: 0, bit_buf: 0, bit_count: 0 };
    let mut table: Vec<Vec<u8>> = (0..=255u16).map(|b| vec![b as u8]).collect();
    table.push(Vec::new()); // 256 Clear
    table.push(Vec::new()); // 257 EOI
    let mut bits = 9u8;
    let mut old_code: Option<u16> = None;
    let mut out = Vec::new();

    while let Some(code) = reader.next_code(bits) {
        if code == 257 {
            break;
        }
        if code == 256 {
            table.truncate(258);
            bits = 9;
            old_code = None;
            continue;
        }
        if let Some(prev) = old_code {
            let entry = if let Some(existing) = table.get(usize::from(code)) {
                let s = existing.clone();
                let mut combined = table.get(usize::from(prev)).cloned().unwrap_or_default();
                if let Some(&first_b) = s.first() {
                    combined.push(first_b);
                }
                table.push(combined);
                s
            } else {
                assert_eq!(usize::from(code), table.len(), "corrupt LZW code {code}");
                let mut combined = table.get(usize::from(prev)).cloned().unwrap_or_default();
                if let Some(&first_b) = combined.first() {
                    combined.push(first_b);
                }
                table.push(combined.clone());
                combined
            };
            out.extend_from_slice(&entry);
            match table.len() {
                511 => bits = 10,
                1023 => bits = 11,
                2047 => bits = 12,
                _ => {}
            }
        } else {
            let s = table.get(usize::from(code)).cloned().unwrap_or_default();
            out.extend_from_slice(&s);
        }
        old_code = Some(code);
    }

    out
}

fn pixel_at(img: &RasterImage, x: u32, y: u32) -> Rgba8 {
    let idx = ((y as usize) * (img.width_px as usize) + (x as usize)) * 4;
    let px: Option<[u8; 4]> = img.rgba.get(idx..idx + 4).and_then(|s| s.try_into().ok());
    assert!(px.is_some(), "pixel ({x}, {y}) out of bounds");
    let [r, g, b, a] = px.unwrap_or([0; 4]);
    Rgba8::rgba(r, g, b, a)
}

#[test]
fn validates_bounds_and_prevents_overflow_or_oom() {
    let scene = ChartScene::new("s1", "Bounds", 100.0, 100.0, Some(Rgba8::WHITE));
    for spec in [
        RenderTargetSpec { width_px: 0, height_px: 100, dpi: 72 },
        RenderTargetSpec { width_px: 100, height_px: 0, dpi: 72 },
        RenderTargetSpec { width_px: 100, height_px: 100, dpi: 0 },
        RenderTargetSpec { width_px: 16_385, height_px: 16, dpi: 300 },
        RenderTargetSpec { width_px: 16, height_px: u32::MAX, dpi: 300 },
    ] {
        let err = render_scene(&scene, spec).unwrap_err();
        assert!(matches!(err, RenderError::InvalidTarget { .. }), "expected InvalidTarget, got {err:?}");
    }

    let mut bad_scene = scene.clone();
    bad_scene.width_pt = f64::NAN;
    assert!(matches!(render_scene(&bad_scene, RenderTargetSpec { width_px: 100, height_px: 100, dpi: 72 }), Err(RenderError::InvalidTarget { .. })));

    let mismatch_img = RasterImage { width_px: 4, height_px: 4, dpi: 72, rgba: vec![0; 12] };
    assert!(matches!(encode_png(&mismatch_img), Err(RenderError::BufferSizeMismatch { expected: 64, actual: 12 })));
    assert!(matches!(encode_tiff(&mismatch_img, TiffCompression::Lzw), Err(RenderError::BufferSizeMismatch { expected: 64, actual: 12 })));
}

#[test]
fn png_and_tiff_roundtrip_across_72_to_1200_dpi() {
    let mut scene = ChartScene::new("s-dpi", "DPI Sweep", 72.0, 54.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(8.0, 8.0, 24.0, 18.0)),
        fill: Some(FillPaint::solid(OKABE_ITO_BLUE)),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.5)),
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(10.0, 44.0)),
                PathCmd::CubicTo { c1: PointPt::new(26.0, 12.0), c2: PointPt::new(46.0, 48.0), to: PointPt::new(64.0, 16.0) },
            ],
        },
        fill: None,
        stroke: Some(StrokePaint {
            color: OKABE_ITO_VERMILION,
            width_pt: 2.0,
            dash: LineDashStyle::Dashed,
            cap: LineCap::Round,
            join: LineJoin::Round,
        }),
        clip: None,
    });

    for dpi in [72u16, 150, 300, 600, 1200] {
        // Keep physical size proportional at 0.5x0.375 inch so 1200 DPI renders rapidly in unit tests (600x450 px).
        let scale_in = 0.5;
        let w_px = (f64::from(dpi) * scale_in) as u32;
        let h_px = (f64::from(dpi) * 0.375) as u32;
        let img = render_scene(&scene, RenderTargetSpec { width_px: w_px, height_px: h_px, dpi }).expect("render");

        let png = encode_png(&img).expect("png");
        let decoded_png = decode_and_verify_png(&png);
        assert_eq!(decoded_png.width, w_px);
        assert_eq!(decoded_png.height, h_px);
        assert_eq!(decoded_png.bit_depth, 8);
        assert_eq!(decoded_png.color_type, 2, "opaque white-background scene must encode 3-channel RGB PNG");
        assert_eq!(decoded_png.srgb_intent, Some(0), "PNG must emit sRGB Perceptual chunk");
        assert_eq!(decoded_png.phys_unit, 1);
        let expected_ppm = (f64::from(dpi) / 0.0254).round() as u32;
        assert_eq!(decoded_png.phys_x_ppm, expected_ppm);
        assert_eq!(decoded_png.phys_y_ppm, expected_ppm);
        assert_eq!(decoded_png.rgba, img.rgba, "PNG pixel round-trip mismatch at {dpi} DPI");

        let tiff_none = encode_tiff(&img, TiffCompression::None).expect("tiff none");
        let tiff_deflate = encode_tiff(&img, TiffCompression::Deflate).expect("tiff deflate");
        let tiff_lzw = encode_tiff(&img, TiffCompression::Lzw).expect("tiff lzw");

        assert!(tiff_lzw.len() < tiff_none.len(), "LZW should compress figure payload at {dpi} DPI");
        assert!(tiff_deflate.len() < tiff_none.len(), "Deflate should compress figure payload at {dpi} DPI");

        for (mode, bytes, expected_code) in [("none", &tiff_none, 1u16), ("deflate", &tiff_deflate, 8u16), ("lzw", &tiff_lzw, 5u16)] {
            let dec = decode_and_verify_tiff(bytes);
            assert_eq!(dec.width, w_px);
            assert_eq!(dec.height, h_px);
            assert_eq!(dec.compression, expected_code);
            assert_eq!(dec.x_res_num, u32::from(dpi));
            assert_eq!(dec.x_res_den, 1);
            assert_eq!(dec.y_res_num, u32::from(dpi));
            assert_eq!(dec.y_res_den, 1);
            assert_eq!(dec.res_unit, 2);
            assert_eq!(dec.samples_per_pixel, 3, "opaque TIFF ({mode}) must use 3-channel RGB");
            assert_eq!(dec.extra_samples, None, "opaque TIFF ({mode}) must omit ExtraSamples");
            if dpi >= 300 {
                assert!(dec.strip_count > 1, "large TIFF ({mode}) at {dpi} DPI must use ~8 KiB multi-strip layout");
            }
            assert_eq!(dec.rgba, img.rgba, "TIFF ({mode}) pixel mismatch at {dpi} DPI");
        }
    }
}

#[test]
fn tiff_lzw_handles_dictionary_boundaries_and_clear_resets() {
    // Exercise every small byte length across the 9->10 bit transition (`next_code` 510/511/512)
    // plus larger sizes hitting 11->12 bit transitions and Clear resets at 4094.
    let mut lengths: Vec<usize> = (4..=1200).step_by(4).collect();
    lengths.extend([2_048, 4_096, 8_192, 16_384, 32_768]);
    for size in lengths {
        let mut rgba = Vec::with_capacity(size);
        for i in 0..size {
            let v = ((i.wrapping_mul(37)) ^ (i >> 3)) as u8;
            rgba.push(v);
        }
        let w = (size / 4) as u32;
        let img = RasterImage { width_px: w, height_px: 1, dpi: 300, rgba: rgba.clone() };
        let tiff = encode_tiff(&img, TiffCompression::Lzw).expect("lzw encode");
        let dec = decode_and_verify_tiff(&tiff);
        assert_eq!(dec.rgba, rgba, "LZW mismatch for byte length {size}");
    }
}

#[test]
fn rasterizes_caps_joins_quad_curves_aa_and_no_join_double_blend() {
    // Verify LineCap geometry (Butt vs Square vs Round).
    let mut cap_scene = ChartScene::new("caps", "Caps", 80.0, 80.0, None);
    for (y, cap) in [(20.0, LineCap::Butt), (40.0, LineCap::Square), (60.0, LineCap::Round)] {
        cap_scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(20.0, y), PointPt::new(50.0, y)),
            fill: None,
            stroke: Some(StrokePaint { color: Rgba8::BLACK, width_pt: 10.0, dash: LineDashStyle::Solid, cap, join: LineJoin::Miter }),
            clip: None,
        });
    }
    let cap_img = render_scene(&cap_scene, RenderTargetSpec { width_px: 80, height_px: 80, dpi: 72 }).expect("render caps");

    // Butt stops at x=20.
    assert_eq!(pixel_at(&cap_img, 17, 20), Rgba8::TRANSPARENT);
    assert_eq!(pixel_at(&cap_img, 22, 20), Rgba8::BLACK);
    // Square extends to [15..20] across full height [35..45].
    assert_eq!(pixel_at(&cap_img, 17, 40), Rgba8::BLACK);
    assert_eq!(pixel_at(&cap_img, 16, 36), Rgba8::BLACK);
    assert_eq!(pixel_at(&cap_img, 14, 40), Rgba8::TRANSPARENT);
    // Round extends to x=17 at centerline, anti-aliases at (16, 56), and is clear at (15, 55) outside radius 5.
    assert_eq!(pixel_at(&cap_img, 17, 60), Rgba8::BLACK);
    let round_aa = pixel_at(&cap_img, 16, 56).a;
    assert!(round_aa > 0 && round_aa < 255, "expected partial SSAA coverage at round cap corner, got {round_aa}");
    assert_eq!(pixel_at(&cap_img, 15, 55), Rgba8::TRANSPARENT);

    // Verify LineJoin (Miter vs Bevel vs Round) and zero double-blending on semi-transparent join.
    for (join, expect_outer_54_36, expect_mid_53_37) in
        [(LineJoin::Miter, true, true), (LineJoin::Round, false, true), (LineJoin::Bevel, false, false)]
    {
        let mut join_scene = ChartScene::new("join", "Join", 80.0, 80.0, None);
        join_scene.primitives.push(ScenePrimitive::Path {
            path: Path2D {
                commands: vec![
                    PathCmd::MoveTo(PointPt::new(20.0, 40.0)),
                    PathCmd::LineTo(PointPt::new(50.0, 40.0)),
                    PathCmd::LineTo(PointPt::new(50.0, 70.0)),
                ],
            },
            fill: None,
            stroke: Some(StrokePaint { color: Rgba8::rgba(200, 50, 0, 128), width_pt: 10.0, dash: LineDashStyle::Solid, cap: LineCap::Butt, join }),
            clip: None,
        });
        let img = render_scene(&join_scene, RenderTargetSpec { width_px: 80, height_px: 80, dpi: 72 }).expect("render join");
        assert_eq!(pixel_at(&img, 50, 40), Rgba8::rgba(200, 50, 0, 128), "join {join:?} must not double-blend");
        assert_eq!(pixel_at(&img, 54, 36).a > 0, expect_outer_54_36, "outer corner pixel check failed for {join:?}");
        assert_eq!(pixel_at(&img, 53, 37).a > 0, expect_mid_53_37, "mid corner pixel check failed for {join:?}");
    }

    // Verify QuadTo curve + primitive clip + 4x4 SSAA anti-aliasing.
    let mut quad_scene = ChartScene::new("quad", "Quad", 64.0, 64.0, Some(Rgba8::WHITE));
    quad_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(4.0, 56.0)),
                PathCmd::QuadTo { control: PointPt::new(32.0, 4.0), to: PointPt::new(60.0, 56.0) },
            ],
        },
        fill: None,
        stroke: Some(StrokePaint { color: Rgba8::BLACK, width_pt: 2.0, dash: LineDashStyle::DashDot, cap: LineCap::Round, join: LineJoin::Round }),
        clip: Some(RectPt::new(8.0, 8.0, 48.0, 48.0)),
    });
    let quad_img = render_scene(&quad_scene, RenderTargetSpec { width_px: 64, height_px: 64, dpi: 72 }).expect("render quad");
    // Outside primitive clip must stay pure white.
    assert_eq!(pixel_at(&quad_img, 5, 55), Rgba8::WHITE);
    // Curve inside clip must exhibit anti-aliased intermediate gray pixels (0 < r < 255).
    let aa_pixels = quad_img.rgba.as_chunks::<4>().0.iter().filter(|px| px[0] > 0 && px[0] < 255).count();
    assert!(aa_pixels > 10, "expected 4x4 SSAA intermediate edge pixels on QuadTo curve, got {aa_pixels}");
}

#[test]
fn rasterizes_alpha_ribbons_curves_dashes_winding_holes_and_clips() {
    // Transparent background (`None`) + semi-transparent ribbon + polygon hole + clip stack + dashes.
    let mut scene = ChartScene::new("alpha-clip", "Alpha & Clip", 100.0, 100.0, None);

    // 1. Semi-transparent ribbon over transparent canvas must keep alpha == 128 and pure RGB!
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(10.0, 10.0, 30.0, 30.0)),
        fill: Some(FillPaint::solid(Rgba8::rgba(0, 120, 200, 128))),
        stroke: None,
        clip: None,
    });

    // 2. Concentric outer CCW + inner CW hole: center pixel must remain transparent.
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                // Outer square [50..90, 10..50]
                PathCmd::MoveTo(PointPt::new(50.0, 10.0)),
                PathCmd::LineTo(PointPt::new(50.0, 50.0)),
                PathCmd::LineTo(PointPt::new(90.0, 50.0)),
                PathCmd::LineTo(PointPt::new(90.0, 10.0)),
                PathCmd::Close,
                // Inner hole [60..80, 20..40] opposite winding
                PathCmd::MoveTo(PointPt::new(60.0, 20.0)),
                PathCmd::LineTo(PointPt::new(80.0, 20.0)),
                PathCmd::LineTo(PointPt::new(80.0, 40.0)),
                PathCmd::LineTo(PointPt::new(60.0, 40.0)),
                PathCmd::Close,
            ],
        },
        fill: Some(FillPaint::solid(Rgba8::rgb(200, 40, 40))),
        stroke: None,
        clip: None,
    });

    // 3. Clipped stroke via PushClip/PopClip + primitive clip.
    scene.primitives.push(ScenePrimitive::PushClip { rect: RectPt::new(10.0, 60.0, 30.0, 20.0) });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(0.0, 50.0, 100.0, 50.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(0, 160, 80))),
        stroke: None,
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::PopClip);

    // 4. Dashed polyline below clip.
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(10.0, 90.0), PointPt::new(90.0, 90.0)),
        fill: None,
        stroke: Some(StrokePaint { color: Rgba8::BLACK, width_pt: 2.0, dash: LineDashStyle::Dashed, cap: LineCap::Butt, join: LineJoin::Miter }),
        clip: None,
    });

    let img = render_scene(&scene, RenderTargetSpec { width_px: 100, height_px: 100, dpi: 72 }).expect("render");

    // Outside any primitive: transparent.
    assert_eq!(pixel_at(&img, 2, 2), Rgba8::TRANSPARENT);
    // Inside translucent ribbon over transparent canvas: straight-alpha preserved!
    assert_eq!(pixel_at(&img, 25, 25), Rgba8::rgba(0, 120, 200, 128));
    // Donut ring vs transparent hole center.
    assert_eq!(pixel_at(&img, 55, 30), Rgba8::rgb(200, 40, 40));
    assert_eq!(pixel_at(&img, 70, 30), Rgba8::TRANSPARENT);
    // Clip region inside vs clipped outside.
    assert_eq!(pixel_at(&img, 20, 70), Rgba8::rgb(0, 160, 80));
    assert_eq!(pixel_at(&img, 50, 70), Rgba8::TRANSPARENT);
    assert_eq!(pixel_at(&img, 20, 55), Rgba8::TRANSPARENT);

    // Dashed line at y=90 must have both opaque black pixels (dashes) and transparent gaps.
    let mut black_cols = 0usize;
    let mut gap_cols = 0usize;
    for x in 12..88 {
        let p = pixel_at(&img, x, 90);
        if p == Rgba8::BLACK {
            black_cols += 1;
        } else if p == Rgba8::TRANSPARENT {
            gap_cols += 1;
        }
    }
    assert!(black_cols > 15 && gap_cols > 10, "expected visible dash/gap cadence, got black={black_cols}, gap={gap_cols}");
}

#[test]
fn rasterizes_rich_and_rotated_text_and_compiled_chart_scenes() {
    // Test rotated & centered text outlines (works identically with and without bundled-fonts).
    let mut text_scene = ChartScene::new("text-rot", "Text Rotation", 160.0, 160.0, Some(Rgba8::WHITE));
    text_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("IC<sub>50</sub> = 2.4 ± 0.3 µM"),
        anchor_pt: PointPt::new(80.0, 36.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    text_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("10<sup>-6</sup>"),
        anchor_pt: PointPt::new(28.0, 110.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 12.0,
        rotation_deg: -90.0,
        color: OKABE_ITO_BLUE,
    }));

    let img = render_scene(&text_scene, RenderTargetSpec { width_px: 320, height_px: 320, dpi: 144 }).expect("render text");

    // Measure horizontal vs vertical bounding extents of the two labels.
    let mut horiz_xs = (u32::MAX, 0u32);
    let mut horiz_ys = (u32::MAX, 0u32);
    let mut vert_xs = (u32::MAX, 0u32);
    let mut vert_ys = (u32::MAX, 0u32);

    for y in 0..img.height_px {
        for x in 0..img.width_px {
            let p = pixel_at(&img, x, y);
            if p != Rgba8::WHITE {
                if y < 120 {
                    horiz_xs = (horiz_xs.0.min(x), horiz_xs.1.max(x));
                    horiz_ys = (horiz_ys.0.min(y), horiz_ys.1.max(y));
                } else if x < 100 {
                    vert_xs = (vert_xs.0.min(x), vert_xs.1.max(x));
                    vert_ys = (vert_ys.0.min(y), vert_ys.1.max(y));
                }
            }
        }
    }

    assert!(horiz_xs.1 > horiz_xs.0 && horiz_ys.1 > horiz_ys.0, "horizontal rich label produced no pixels");
    assert!((horiz_xs.1 - horiz_xs.0) > (horiz_ys.1 - horiz_ys.0), "horizontal label should be wider than tall");
    assert!(vert_ys.1 > vert_ys.0 && vert_xs.1 > vert_xs.0, "rotated -90° label produced no pixels");
    assert!((vert_ys.1 - vert_ys.0) > (vert_xs.1 - vert_xs.0), "rotated -90° label should be taller than wide");

    // Compile real ChartScenes via `curvebook_chart` and verify non-blank deterministic exports.
    let mut doc = ProjectDocument::default();
    let archetype = TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 8).expect("xy table"));
    let data = DataSheet::new(SheetId::new("data-1"), "Dose Response", archetype).expect("datasheet");
    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &data).expect("graph");
    graph.spec.title = String::from("<b>Dose</b> Curve");
    let mut layout_spec = LayoutSpec::default();
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-a"),
        graph_sheet_id: SheetId::new("graph-1"),
        bounds_pt: DocRectPt::new(16.0, 16.0, 220.0, 160.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    layout_spec.items.push(LayoutItem::TextCallout {
        id: String::from("caption-1"),
        markdown: String::from("<b>Fig. 1</b> Dose Curve"),
        bounds_pt: DocRectPt::new(250.0, 24.0, 140.0, 60.0),
        font_size_pt: 11.0,
    });
    let layout = LayoutSheet::new(SheetId::new("layout-1"), "Figure 1", layout_spec).expect("layout");
    doc.add_data_sheet(data).expect("add data");
    doc.add_graph_sheet(graph.clone()).expect("add graph");
    doc.add_layout_sheet(layout.clone()).expect("add layout");

    let g_scene = compile_graph(&graph, &doc).expect("compile graph");
    let l_scene = compile_layout(&layout, &doc).expect("compile layout");

    for compiled in [&g_scene, &l_scene] {
        let r1 = render_scene(compiled, RenderTargetSpec { width_px: 360, height_px: 260, dpi: 300 }).expect("render compiled");
        let r2 = render_scene(compiled, RenderTargetSpec { width_px: 360, height_px: 260, dpi: 300 }).expect("render deterministic");
        assert_eq!(r1, r2, "rendering must be byte-deterministic");
        let non_white = r1.rgba.as_chunks::<4>().0.iter().filter(|px| *px != &[255, 255, 255, 255]).count();
        assert!(non_white > 50, "compiled scene '{}' rendered nearly blank ({non_white} pixels)", compiled.title);
    }
}

#[test]
fn cld_compiled_graph_rasterizes_deterministically_into_rgba_annotation_band() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, CompactLetterDisplaySpec, OneWayAnovaSpec, PairwiseComparisonRecord,
        PairwiseDisplayMode, ResultSheet, ResultStatus,
    };

    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).expect("column table");
    table.data_sets[0].title = String::from("Ctrl");
    table.data_sets[1].title = String::from("Mid");
    table.data_sets[2].title = String::from("High");
    for (c, base) in [(0, 10.0), (1, 14.0), (2, 22.0)] {
        table.data_sets[c].cells =
            vec![vec![Cell::number(base - 1.0)], vec![Cell::number(base)], vec![Cell::number(base + 1.0)], vec![Cell::number(base)]].into();
    }
    let ds = DataSheet::new(SheetId::new("col-cld"), "Treatment", TableArchetype::Column(table)).expect("ds");
    let spec =
        AnalysisSpec::new(SheetId::new("res-cld"), SheetId::new("col-cld"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec");
    let mut res = ResultSheet::new(spec).expect("res");
    res.status = ResultStatus::UpToDate;
    res.pairwise_comparisons = vec![
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: String::from("Ctrl"),
            label_b: String::from("Mid"),
            estimate_diff: Some(-4.0),
            raw_p_or_q: 0.14,
            is_fdr_q: false,
            significant: false,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 2,
            label_a: String::from("Ctrl"),
            label_b: String::from("High"),
            estimate_diff: Some(-12.0),
            raw_p_or_q: 0.001,
            is_fdr_q: false,
            significant: true,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
        PairwiseComparisonRecord {
            group_a: 1,
            group_b: 2,
            label_a: String::from("Mid"),
            label_b: String::from("High"),
            estimate_diff: Some(-8.0),
            raw_p_or_q: 0.12,
            is_fdr_q: false,
            significant: false,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
    ];

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-cld"), &ds).expect("gs");
    gs.spec.title = String::from("CLD RGBA Figure");
    gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res-cld")));
    gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;

    let mut gs_ctl = gs.clone();
    gs_ctl.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsOnly;
    gs_ctl.spec.compact_letter_display = None;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_result_sheet(res).expect("add res");
    doc.add_graph_sheet(gs.clone()).expect("add gs");

    let scene_cld = compile_graph(&gs, &doc).expect("compile cld scene");
    let scene_ctl = compile_graph(&gs_ctl, &doc).expect("compile control scene");

    let target = RenderTargetSpec { width_px: 480, height_px: 340, dpi: 150 };
    let img_1 = render_scene(&scene_cld, target).expect("render cld 1");
    let img_2 = render_scene(&scene_cld, target).expect("render cld 2");
    assert_eq!(img_1, img_2, "CLD RGBA render must be byte-deterministic");
    assert_ne!(img_1, render_scene(&scene_ctl, target).expect("render control"), "CLD render must differ from non-CLD control");

    let png = encode_png(&img_1).expect("encode cld png");
    let decoded = decode_and_verify_png(&png);
    assert_eq!(decoded.width, target.width_px);
    assert_eq!(decoded.height, target.height_px);
    assert_eq!(decoded.rgba, img_1.rgba);

    let sx = f64::from(target.width_px) / scene_cld.width_pt;
    let sy = f64::from(target.height_px) / scene_cld.height_pt;
    for label in ["b", "ab", "a"] {
        let pos = scene_cld
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Text(t) if t.rich.plain_text() == label => Some(t.anchor_pt),
                _ => None,
            })
            .expect("CLD text primitive");
        let x0 = ((pos.x - 10.0) * sx).floor().max(0.0) as u32;
        let x1 = ((pos.x + 10.0) * sx).ceil().min(f64::from(target.width_px - 1)) as u32;
        let y0 = ((pos.y - 12.0) * sy).floor().max(0.0) as u32;
        let y1 = ((pos.y + 3.0) * sy).ceil().min(f64::from(target.height_px - 1)) as u32;
        let mut ink_pixels = 0usize;
        for py in y0..=y1 {
            for px in x0..=x1 {
                if pixel_at(&img_1, px, py) != Rgba8::WHITE {
                    ink_pixels += 1;
                }
            }
        }
        assert!(ink_pixels >= 4, "expected rasterized glyph ink around CLD label `{label}` in [{x0}..={x1}, {y0}..={y1}], got {ink_pixels}");
    }
}

#[test]
fn dpi_sizing_preserves_aspect_ratio_and_rejects_oversized_targets() {
    // Wide banner scene (2000 x 60 pt) at 360 DPI must scale uniformly to 10,000 x 300 px
    // without clamping width independently to 8,192 px, and encode honest 360 DPI metadata.
    let mut wide_scene = ChartScene::new("wide", "Wide Layout", 2000.0, 60.0, Some(Rgba8::WHITE));
    wide_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(100.0, 10.0, 1800.0, 40.0)),
        fill: Some(FillPaint::solid(OKABE_ITO_BLUE)),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });

    let target = RenderTargetSpec::from_scene_dpi(&wide_scene, 360).expect("10000x300 fits MAX_RASTER_DIM_PX and MAX_RASTER_PIXELS");
    assert_eq!(target, RenderTargetSpec { width_px: 10_000, height_px: 300, dpi: 360 });
    let img = render_scene(&wide_scene, target).expect("render wide 360 DPI scene");
    assert_eq!(img.width_px, 10_000);
    assert_eq!(img.height_px, 300);
    assert_eq!(img.dpi, 360);
    // RectPt(100, 10, 1800, 40) + 1 pt centered stroke spans [99.5..1900.5, 9.5..50.5] pt at 5 px/pt => ~9005x205 px.
    assert_rendered_ink_bounds(&img, 9_000..=9_010, 200..=210);

    let png = encode_png(&img).expect("encode wide PNG");
    let decoded_png = decode_and_verify_png(&png);
    assert_eq!(decoded_png.width, 10_000);
    assert_eq!(decoded_png.height, 300);
    let expected_ppm = (360.0_f64 / 0.0254).round() as u32;
    assert_eq!(decoded_png.phys_x_ppm, expected_ppm);
    assert_eq!(decoded_png.phys_y_ppm, expected_ppm);

    let tiff = encode_tiff(&img, TiffCompression::Deflate).expect("encode wide TIFF");
    let decoded_tiff = decode_and_verify_tiff(&tiff);
    assert_eq!(decoded_tiff.width, 10_000);
    assert_eq!(decoded_tiff.height, 300);
    assert_eq!(decoded_tiff.x_res_num, 360);
    assert_eq!(decoded_tiff.x_res_den, 1);
    assert_eq!(decoded_tiff.y_res_num, 360);
    assert_eq!(decoded_tiff.y_res_den, 1);

    // Exceeding MAX_RASTER_DIM_PX (16,384) at 720 DPI must fail cleanly instead of clamping.
    let err_dim = RenderTargetSpec::from_scene_dpi(&wide_scene, 720).expect_err("20000x600 exceeds MAX_RASTER_DIM_PX");
    assert!(matches!(err_dim, RenderError::InvalidTarget { .. }));

    // Exceeding MAX_RASTER_PIXELS (67,108,864) even with each axis <= 16,384 must fail cleanly.
    let square_scene = ChartScene::new("sq", "Large Square", 1000.0, 1000.0, Some(Rgba8::WHITE));
    let err_pixels = RenderTargetSpec::from_scene_dpi(&square_scene, 600).expect_err("8333x8333 exceeds MAX_RASTER_PIXELS");
    assert!(matches!(err_pixels, RenderError::InvalidTarget { .. }));

    // Sub-pixel scaled output (< 1 px) must fail cleanly instead of clamping up to 16 px.
    let thin_scene = ChartScene::new("thin", "Thin", 1.0, 100.0, Some(Rgba8::WHITE));
    let err_subpx = RenderTargetSpec::from_scene_dpi(&thin_scene, 10).expect_err("1x100 pt at 10 DPI rounds width below 1 px");
    assert!(matches!(err_subpx, RenderError::InvalidTarget { .. }));
}

fn assert_rendered_ink_bounds(img: &RasterImage, expected_w: std::ops::RangeInclusive<u32>, expected_h: std::ops::RangeInclusive<u32>) {
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (u32::MAX, 0_u32, u32::MAX, 0_u32);
    for y in 0..img.height_px {
        for x in 0..img.width_px {
            let off = ((y * img.width_px + x) * 4) as usize;
            if let Some(&[r, g, b, _]) = img.rgba.get(off..off + 4)
                && (r < 250 || g < 250 || b < 250)
            {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    let ink_w = max_x.saturating_sub(min_x) + 1;
    let ink_h = max_y.saturating_sub(min_y) + 1;
    assert!(expected_w.contains(&ink_w), "unexpected horizontal scale: ink width {ink_w} outside {expected_w:?}");
    assert!(expected_h.contains(&ink_h), "unexpected vertical scale: ink height {ink_h} outside {expected_h:?}");
}

#[test]
fn layout_2000x60_at_360_dpi_and_oversized_direct_rejections() {
    // Compiled LayoutSheet (2000 x 60 pt) at 360 DPI renders 10,000 x 300 PNG/TIFF with 360 DPI metadata.
    let doc = ProjectDocument::new("Wide Layout Project").expect("doc");
    let layout_spec = LayoutSpec {
        unit: curvebook_doc::PhysicalUnit::Points,
        orientation: curvebook_doc::PageOrientation::Landscape,
        width: 2000.0,
        height: 60.0,
        items: vec![LayoutItem::TextCallout {
            id: String::from("banner"),
            markdown: String::from("Wide Assay"),
            bounds_pt: DocRectPt::new(100.0, 15.0, 1800.0, 30.0),
            font_size_pt: 14.0,
        }],
        ..LayoutSpec::default()
    };
    let layout = LayoutSheet::new(SheetId::new("wide-layout"), "Wide 2000x60", layout_spec).expect("layout sheet");
    let layout_scene = compile_layout(&layout, &doc).expect("compile layout");
    let layout_target = RenderTargetSpec::from_scene_dpi(&layout_scene, 360).expect("layout 360 DPI target");
    assert_eq!(layout_target, RenderTargetSpec { width_px: 10_000, height_px: 300, dpi: 360 });
    let layout_img = render_scene(&layout_scene, layout_target).expect("render layout");
    let expected_ppm = (360.0_f64 / 0.0254).round() as u32;
    let layout_png = decode_and_verify_png(&encode_png(&layout_img).expect("encode layout PNG"));
    assert_eq!((layout_png.width, layout_png.height, layout_png.phys_x_ppm, layout_png.phys_y_ppm), (10_000, 300, expected_ppm, expected_ppm));
    let layout_tiff = decode_and_verify_tiff(&encode_tiff(&layout_img, TiffCompression::Deflate).expect("encode layout TIFF"));
    assert_eq!((layout_tiff.width, layout_tiff.height, layout_tiff.x_res_num, layout_tiff.y_res_num), (10_000, 300, 360, 360));

    // Boundary: 589 DPI fits MAX_RASTER_DIM_PX (16,361 px), while 590 DPI (16,389 px) rejects cleanly.
    let boundary_ok = RenderTargetSpec::from_scene_dpi(&layout_scene, 589).expect("589 DPI fits 16384");
    assert_eq!(boundary_ok.width_px, 16_361);
    let err_590 = RenderTargetSpec::from_scene_dpi(&layout_scene, 590).expect_err("590 DPI exceeds MAX_RASTER_DIM_PX");
    assert!(matches!(err_590, RenderError::InvalidTarget { ref message } if message.contains("16384")));

    // Direct render_scene / encode_png / encode_tiff calls also reject oversized targets cleanly.
    let forged_dim = RenderTargetSpec { width_px: 20_000, height_px: 600, dpi: 720 };
    assert!(matches!(render_scene(&layout_scene, forged_dim).unwrap_err(), RenderError::InvalidTarget { ref message } if message.contains("16384")));
    let forged_img = RasterImage { width_px: 20_000, height_px: 600, dpi: 720, rgba: Vec::new() };
    assert!(matches!(encode_png(&forged_img).unwrap_err(), RenderError::InvalidTarget { ref message } if message.contains("16384")));
    assert!(matches!(
        encode_tiff(&forged_img, TiffCompression::Deflate).unwrap_err(),
        RenderError::InvalidTarget { ref message } if message.contains("16384")
    ));
    let forged_px = RenderTargetSpec { width_px: 8_333, height_px: 8_333, dpi: 600 };
    assert!(
        matches!(render_scene(&layout_scene, forged_px).unwrap_err(), RenderError::InvalidTarget { ref message } if message.contains("67108864"))
    );
}

#[test]
fn rasterizer_offscreen_and_extreme_bezier_coords_stay_safe_and_bounded() {
    let small_diamond = |cx: f64, cy: f64, r: f64| Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(cx, cy - r)),
            PathCmd::LineTo(PointPt::new(cx + r, cy)),
            PathCmd::LineTo(PointPt::new(cx, cy + r)),
            PathCmd::LineTo(PointPt::new(cx - r, cy)),
            PathCmd::Close,
        ],
    };

    // 1. i32::MAX and 2^32 + 50 off-screen markers must neither panic nor wrap onto the visible canvas.
    let wrap_x = 4_294_967_296.0_f64 + 50.0;
    let mut offscreen = ChartScene::new("offscreen-poly", "Offscreen Small Poly", 120.0, 120.0, Some(Rgba8::WHITE));
    for (path, color, stroke) in [
        (small_diamond(f64::from(i32::MAX), 50.0, 4.0), Rgba8::rgb(220, 0, 0), Some(StrokePaint::solid(Rgba8::BLACK, 1.0))),
        (small_diamond(wrap_x, 50.0, 4.0), Rgba8::rgb(0, 0, 220), Some(StrokePaint::solid(Rgba8::BLACK, 1.0))),
        (Path2D::rect(RectPt::new(wrap_x, 50.0, 6.0, 6.0)), Rgba8::rgb(0, 200, 0), None),
    ] {
        offscreen.primitives.push(ScenePrimitive::Path { path, fill: Some(FillPaint::solid(color)), stroke, clip: None });
    }
    let img = render_scene(&offscreen, RenderTargetSpec { width_px: 120, height_px: 120, dpi: 72 }).expect("render must not panic");
    assert!(img.rgba.as_chunks::<4>().0.iter().all(|px| *px == [255, 255, 255, 255]), "phantom off-screen marker leaked onto canvas");

    // 2. 5,000 extreme-coordinate (1e160) cubics + straddling quad must stay bounded in < 2.0s.
    let mut bez = ChartScene::new("extreme-bez", "Extreme Beziers", 100.0, 100.0, Some(Rgba8::WHITE));
    let mut path = Path2D::new();
    path.commands.push(PathCmd::MoveTo(PointPt::new(1e160, 1e160)));
    for i in 0..5_000u32 {
        let off = f64::from(i) * 1e155;
        path.commands.push(PathCmd::CubicTo {
            c1: PointPt::new(1e160 + off, 1e160 + 1e158),
            c2: PointPt::new(1e160 + off + 1e158, 1e160),
            to: PointPt::new(1e160 + off + 2e158, 1e160),
        });
    }
    path.commands.push(PathCmd::MoveTo(PointPt::new(-1e160, 50.0)));
    path.commands.push(PathCmd::QuadTo { control: PointPt::new(0.0, 1e160), to: PointPt::new(1e160, 50.0) });
    bez.primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)), clip: None });

    let t0 = std::time::Instant::now();
    let _ = render_scene(&bez, RenderTargetSpec { width_px: 100, height_px: 100, dpi: 72 }).expect("render extreme beziers");
    let elapsed = t0.elapsed();
    assert!(elapsed.as_secs_f64() < 2.0, "extreme-coord bezier flattening must stay bounded, took {elapsed:?}");
}

#[test]
fn selective_raster_layer_renders_transparent_layer_image_and_full_scene_still_renders_vector() {
    use curvebook_chart::RasterLayer;
    use curvebook_render::resolve_selective_raster_layers;
    use curvebook_text::ExportTypography;

    let mut scene = ChartScene::new("sel-layer", "Selective Layer", 120.0, 100.0, Some(Rgba8::WHITE));
    // Axis line outside the raster layer (left of plot box).
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(10.0, 10.0), PointPt::new(10.0, 90.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 2.0)),
        clip: None,
    });
    // Scatter square inside plot box [20..100, 10..90].
    let layer_start = scene.primitives.len();
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(50.0, 40.0, 20.0, 20.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(213, 94, 0))),
        stroke: None,
        clip: None,
    });
    let layer_end = scene.primitives.len();
    scene.raster_layers.push(RasterLayer::new("scatter-0", layer_start, layer_end, RectPt::new(20.0, 10.0, 80.0, 80.0), None, 300));

    // Full-scene render still renders both axis line and scatter marker cleanly.
    let full_img = render_scene(&scene, RenderTargetSpec { width_px: 120, height_px: 100, dpi: 72 }).expect("full scene render");
    assert_eq!(pixel_at(&full_img, 10, 50), Rgba8::BLACK);
    assert_eq!(pixel_at(&full_img, 60, 50), Rgba8::rgb(213, 94, 0));

    // Selective layer render rasterizes ONLY the layer at 144 dpi and 288 dpi with transparent background.
    let resolved_144 = resolve_selective_raster_layers(&scene, Some(144), ExportTypography::global_default()).expect("resolve 144 dpi");
    let resolved_288 = resolve_selective_raster_layers(&scene, Some(288), ExportTypography::global_default()).expect("resolve 288 dpi");
    assert_eq!(resolved_144.len(), 1);
    assert_eq!(resolved_144[0].image.pixel_size, (160, 160));
    assert_eq!(resolved_288[0].image.pixel_size, (320, 320));

    // Corner pixel of layer image is transparent (0 alpha), while marker center is opaque vermilion.
    let rgba = &resolved_144[0].image.rgba;
    assert_eq!(&rgba[0..4], &[0, 0, 0, 0]);
    let center_off = (80 * 160 + 80) * 4;
    assert_eq!(&rgba[center_off..center_off + 4], &[213, 94, 0, 255]);

    // Invalid DPI=0 is rejected cleanly.
    let err = resolve_selective_raster_layers(&scene, Some(0), ExportTypography::global_default()).expect_err("zero DPI must error");
    assert!(matches!(err, curvebook_render::RenderError::InvalidTarget { .. }));
}

#[test]
fn selective_raster_layer_area_clamp_never_rounds_above_max_raster_pixels() {
    use curvebook_chart::RasterLayer;
    use curvebook_render::{MAX_RASTER_PIXELS, resolve_selective_raster_layers};
    use curvebook_text::ExportTypography;

    // 2000 x 3000 pt at 600 DPI would round upward to 6689 x 10033 = 67,110,737 > MAX_RASTER_PIXELS.
    let mut scene = ChartScene::new("cb1261", "AreaClamp", 2000.0, 3000.0, Some(Rgba8::WHITE));
    let start = scene.primitives.len();
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(10.0, 10.0, 20.0, 20.0)),
        fill: Some(FillPaint::solid(Rgba8::BLACK)),
        stroke: None,
        clip: None,
    });
    let end = scene.primitives.len();
    scene.raster_layers.push(RasterLayer::new("big-layer", start, end, RectPt::new(0.0, 0.0, 2000.0, 3000.0), None, 600));

    let resolved = resolve_selective_raster_layers(&scene, None, ExportTypography::global_default())
        .expect("area-clamped selective raster layer must not fail InvalidTarget");
    assert_eq!(resolved.len(), 1);
    let (w, h) = resolved[0].image.pixel_size;
    assert!(u64::from(w) * u64::from(h) <= MAX_RASTER_PIXELS, "clamped pixels {w}x{h} must stay <= {MAX_RASTER_PIXELS}");
}

#[test]
fn selective_raster_layers_enforce_layer_count_and_cumulative_pixel_budgets() {
    use curvebook_chart::RasterLayer;
    use curvebook_render::{MAX_SELECTIVE_RASTER_LAYERS, MAX_SELECTIVE_RASTER_TOTAL_PIXELS, resolve_selective_raster_layers};
    use curvebook_text::ExportTypography;

    // 2 huge non-overlapping layers each within MAX_RASTER_PIXELS (e.g. 8000x8000 = 64M px each -> 128M total).
    // CB-1339: exceeding cumulative pixel budget must downscale every layer's DPI to stay within budget
    // rather than failing valid dense exports with a hard error.
    let mut scene = ChartScene::new("cb1339", "LayerBudget", 1000.0, 1000.0, Some(Rgba8::WHITE));
    for i in 0..2_usize {
        let start = scene.primitives.len();
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(10.0, 10.0, 10.0, 10.0)),
            fill: Some(FillPaint::solid(Rgba8::BLACK)),
            stroke: None,
            clip: None,
        });
        let end = scene.primitives.len();
        scene.raster_layers.push(RasterLayer::new(format!("l-{i}"), start, end, RectPt::new(0.0, 0.0, 960.0, 960.0), None, 600));
    }
    let resolved = resolve_selective_raster_layers(&scene, None, ExportTypography::global_default())
        .expect("cumulative pixel overflow must downscale gracefully");
    assert_eq!(resolved.len(), 2);
    let total_px: u64 = resolved.iter().map(|l| u64::from(l.image.pixel_size.0) * u64::from(l.image.pixel_size.1)).sum();
    assert!(
        total_px <= MAX_SELECTIVE_RASTER_TOTAL_PIXELS,
        "downscaled cumulative pixels {total_px} must stay <= {MAX_SELECTIVE_RASTER_TOTAL_PIXELS}"
    );
    assert!(resolved[0].image.pixel_size.0 < 8000, "each layer must be downscaled below its unscaled 8000px width");

    // Layer-count cap remains a hard error.
    let mut too_many = ChartScene::new("cb1339-cap", "LayerCountCap", 200.0, 200.0, Some(Rgba8::WHITE));
    for i in 0..=MAX_SELECTIVE_RASTER_LAYERS {
        let start = too_many.primitives.len();
        too_many.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(1.0, 1.0, 2.0, 2.0)),
            fill: Some(FillPaint::solid(Rgba8::BLACK)),
            stroke: None,
            clip: None,
        });
        let end = too_many.primitives.len();
        too_many.raster_layers.push(RasterLayer::new(format!("cap-{i}"), start, end, RectPt::new(0.0, 0.0, 20.0, 20.0), None, 72));
    }
    let cap_res = resolve_selective_raster_layers(&too_many, None, ExportTypography::global_default());
    assert!(
        matches!(cap_res, Err(curvebook_render::RenderError::InvalidTarget { .. })),
        "exceeding MAX_SELECTIVE_RASTER_LAYERS must still return InvalidTarget"
    );
}

#[test]
fn png_and_tiff_switch_rgb_vs_rgba_emit_srgb_chunk_and_multistrip_roundtrip() {
    // 1. Opaque 128x128 image (raw RGB = 49,152 bytes > 8 KiB => multiple strips).
    let mut opaque_rgba = Vec::with_capacity(128 * 128 * 4);
    for y in 0..128u32 {
        for x in 0..128u32 {
            opaque_rgba.extend_from_slice(&[(x * 2) as u8, (y * 2) as u8, ((x ^ y) * 2) as u8, 255]);
        }
    }
    let opaque_img = RasterImage { width_px: 128, height_px: 128, dpi: 300, rgba: opaque_rgba.clone() };

    let png_opaque = encode_png(&opaque_img).expect("opaque png");
    let dec_png_opaque = decode_and_verify_png(&png_opaque);
    assert_eq!(dec_png_opaque.color_type, 2, "all-opaque PNG must drop alpha to RGB");
    assert_eq!(dec_png_opaque.srgb_intent, Some(0), "PNG must carry sRGB Perceptual chunk");
    assert_eq!(dec_png_opaque.rgba, opaque_rgba);

    for comp in [TiffCompression::None, TiffCompression::Deflate, TiffCompression::Lzw] {
        let tiff_bytes = encode_tiff(&opaque_img, comp).expect("opaque tiff");
        let dec = decode_and_verify_tiff(&tiff_bytes);
        assert_eq!(dec.samples_per_pixel, 3);
        assert_eq!(dec.extra_samples, None);
        assert!(dec.strip_count >= 6, "128x128 RGB should split into >= 6 ~8 KiB strips, got {}", dec.strip_count);
        assert!(dec.rows_per_strip <= 22, "rows_per_strip should target ~8 KiB, got {}", dec.rows_per_strip);
        assert_eq!(dec.rgba, opaque_rgba);
    }

    // 2. Transparent-pixel variant keeps 4-channel RGBA in both PNG and TIFF (with ExtraSamples=2).
    let mut trans_rgba = opaque_rgba;
    trans_rgba[3] = 128;
    let trans_img = RasterImage { width_px: 128, height_px: 128, dpi: 300, rgba: trans_rgba.clone() };

    let png_trans = encode_png(&trans_img).expect("transparent png");
    let dec_png_trans = decode_and_verify_png(&png_trans);
    assert_eq!(dec_png_trans.color_type, 6, "transparent PNG must preserve 4-channel RGBA");
    assert_eq!(dec_png_trans.srgb_intent, Some(0), "transparent PNG must carry sRGB Perceptual chunk");
    assert_eq!(dec_png_trans.rgba, trans_rgba);

    let tiff_opaque_raw = encode_tiff(&opaque_img, TiffCompression::None).expect("opaque raw tiff");
    let tiff_trans_raw = encode_tiff(&trans_img, TiffCompression::None).expect("trans raw tiff");
    assert!(tiff_opaque_raw.len() < tiff_trans_raw.len(), "opaque RGB TIFF must be smaller than RGBA TIFF");

    for comp in [TiffCompression::None, TiffCompression::Deflate, TiffCompression::Lzw] {
        let tiff_bytes = encode_tiff(&trans_img, comp).expect("transparent tiff");
        let dec = decode_and_verify_tiff(&tiff_bytes);
        assert_eq!(dec.samples_per_pixel, 4);
        assert_eq!(dec.extra_samples, Some(2));
        assert!(dec.strip_count >= 8, "128x128 RGBA should split into >= 8 ~8 KiB strips, got {}", dec.strip_count);
        assert_eq!(dec.rgba, trans_rgba);
    }
}

#[test]
fn png_auto_selects_all_four_color_types_with_bit_exact_roundtrip_and_size_savings() {
    let w = 128u32;
    let h = 128u32;
    let dpi = 300u16;
    let expected_ppm = (f64::from(dpi) / 0.0254).round() as u32;

    // 1. Opaque monochrome with non-trivial grayscale detail (pseudo-random luminance pattern) -> Grayscale (0).
    let mut gray_rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = ((x.wrapping_mul(37) ^ y.wrapping_mul(73)).wrapping_add(x ^ y)) as u8;
            gray_rgba.extend_from_slice(&[v, v, v, u8::MAX]);
        }
    }
    let gray_img = RasterImage { width_px: w, height_px: h, dpi, rgba: gray_rgba.clone() };
    let png_gray = encode_png(&gray_img).expect("grayscale png");
    let dec_gray = decode_and_verify_png(&png_gray);
    assert_eq!(dec_gray.bit_depth, 8);
    assert_eq!(dec_gray.color_type, 0, "opaque monochrome image must encode as Grayscale (0)");
    assert_eq!(dec_gray.srgb_intent, Some(0), "Grayscale PNG must emit sRGB Perceptual chunk");
    assert_eq!((dec_gray.phys_x_ppm, dec_gray.phys_y_ppm, dec_gray.phys_unit), (expected_ppm, expected_ppm, 1));
    assert_eq!(dec_gray.rgba, gray_rgba, "Grayscale PNG pixel round-trip mismatch");

    // 2. Translucent monochrome (only final pixel translucent to verify full scan) -> GrayscaleAlpha (4).
    let mut ga_rgba = gray_rgba.clone();
    if let Some(last_a) = ga_rgba.last_mut() {
        *last_a = 128;
    }
    let ga_img = RasterImage { width_px: w, height_px: h, dpi, rgba: ga_rgba.clone() };
    let png_ga = encode_png(&ga_img).expect("grayscale-alpha png");
    let dec_ga = decode_and_verify_png(&png_ga);
    assert_eq!(dec_ga.bit_depth, 8);
    assert_eq!(dec_ga.color_type, 4, "translucent monochrome image must encode as GrayscaleAlpha (4)");
    assert_eq!(dec_ga.srgb_intent, Some(0), "GrayscaleAlpha PNG must emit sRGB Perceptual chunk");
    assert_eq!((dec_ga.phys_x_ppm, dec_ga.phys_y_ppm, dec_ga.phys_unit), (expected_ppm, expected_ppm, 1));
    assert_eq!(dec_ga.rgba, ga_rgba, "GrayscaleAlpha PNG pixel round-trip mismatch");

    // 3. Opaque colored (both `r != g` and `g != b` cases) -> Rgb (2).
    let last_px = gray_rgba.len() - 4;
    let mut rgb_rg_rgba = gray_rgba.clone();
    rgb_rg_rgba[last_px] = rgb_rg_rgba[last_px].wrapping_add(1);
    let png_rgb_rg = encode_png(&RasterImage { width_px: w, height_px: h, dpi, rgba: rgb_rg_rgba.clone() }).expect("rgb r!=g png");
    let dec_rgb_rg = decode_and_verify_png(&png_rgb_rg);
    assert_eq!(dec_rgb_rg.color_type, 2, "opaque image with r != g must encode as Rgb (2)");
    assert_eq!(dec_rgb_rg.srgb_intent, Some(0));
    assert_eq!((dec_rgb_rg.phys_x_ppm, dec_rgb_rg.phys_y_ppm, dec_rgb_rg.phys_unit), (expected_ppm, expected_ppm, 1));
    assert_eq!(dec_rgb_rg.rgba, rgb_rg_rgba);

    let mut rgb_gb_rgba = gray_rgba.clone();
    rgb_gb_rgba[last_px + 2] = rgb_gb_rgba[last_px + 2].wrapping_add(1);
    let png_rgb_gb = encode_png(&RasterImage { width_px: w, height_px: h, dpi, rgba: rgb_gb_rgba.clone() }).expect("rgb g!=b png");
    let dec_rgb_gb = decode_and_verify_png(&png_rgb_gb);
    assert_eq!(dec_rgb_gb.color_type, 2, "opaque image with g != b must encode as Rgb (2)");
    assert_eq!(dec_rgb_gb.rgba, rgb_gb_rgba);

    // 4. Translucent colored (color and alpha on separate pixels to test independent flag tracking) -> Rgba (6).
    let mut rgba_both = gray_rgba;
    rgba_both[0] = rgba_both[0].wrapping_add(1);
    if let Some(last_a) = rgba_both.last_mut() {
        *last_a = 128;
    }
    let png_rgba = encode_png(&RasterImage { width_px: w, height_px: h, dpi, rgba: rgba_both.clone() }).expect("rgba png");
    let dec_rgba = decode_and_verify_png(&png_rgba);
    assert_eq!(dec_rgba.color_type, 6, "translucent colored image must encode as Rgba (6)");
    assert_eq!(dec_rgba.srgb_intent, Some(0));
    assert_eq!((dec_rgba.phys_x_ppm, dec_rgba.phys_y_ppm, dec_rgba.phys_unit), (expected_ppm, expected_ppm, 1));
    assert_eq!(dec_rgba.rgba, rgba_both);

    // Monochrome 1-Bpp Grayscale and 2-Bpp GrayscaleAlpha must be strictly smaller than 3-Bpp Rgb and 4-Bpp Rgba.
    assert!(
        png_gray.len() < png_rgb_rg.len(),
        "Grayscale PNG ({} B) should be smaller than 3-channel RGB PNG ({} B)",
        png_gray.len(),
        png_rgb_rg.len()
    );
    assert!(
        png_ga.len() < png_rgba.len(),
        "GrayscaleAlpha PNG ({} B) should be smaller than 4-channel RGBA PNG ({} B)",
        png_ga.len(),
        png_rgba.len()
    );
}

#[test]
fn png_monochrome_rendered_scene_uses_grayscale_and_grayscale_alpha_with_size_reduction() {
    let build_scene = |bg: Option<Rgba8>, accent: Rgba8| {
        let mut scene = ChartScene::new("mono-fig", "Monochrome Figure", 180.0, 140.0, bg);
        for i in 0..8u32 {
            let x = 16.0 + f64::from(i) * 20.0;
            let shade = (i * 28) as u8;
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::rect(RectPt::new(x, 24.0 + f64::from(i) * 4.0, 14.0, 90.0 - f64::from(i) * 4.0)),
                fill: Some(FillPaint::solid(Rgba8::rgba(shade, shade, shade, 200))),
                stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
                clip: None,
            });
        }
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D {
                commands: vec![
                    PathCmd::MoveTo(PointPt::new(16.0, 110.0)),
                    PathCmd::CubicTo { c1: PointPt::new(60.0, 20.0), c2: PointPt::new(120.0, 120.0), to: PointPt::new(166.0, 30.0) },
                ],
            },
            fill: None,
            stroke: Some(StrokePaint { color: accent, width_pt: 2.0, dash: LineDashStyle::Solid, cap: LineCap::Round, join: LineJoin::Round }),
            clip: None,
        });
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup("IC<sub>50</sub> = 1.2 µM"),
            anchor_pt: PointPt::new(90.0, 16.0),
            anchor: TextAnchor::Middle,
            font_size_pt: 11.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        scene
    };

    let target = RenderTargetSpec { width_px: 360, height_px: 280, dpi: 144 };
    let expected_ppm = (144.0_f64 / 0.0254).round() as u32;

    // Opaque monochrome scene -> Grayscale (0), smaller than the equivalent colored RGB (2) scene.
    let mono_opaque_img = render_scene(&build_scene(Some(Rgba8::WHITE), Rgba8::rgb(48, 48, 48)), target).expect("render mono opaque");
    let mono_opaque_png = encode_png(&mono_opaque_img).expect("encode mono opaque png");
    let dec_mono_opaque = decode_and_verify_png(&mono_opaque_png);
    assert_eq!(dec_mono_opaque.color_type, 0, "opaque monochrome scene must encode as Grayscale (0)");
    assert_eq!(dec_mono_opaque.srgb_intent, Some(0));
    assert_eq!((dec_mono_opaque.phys_x_ppm, dec_mono_opaque.phys_y_ppm, dec_mono_opaque.phys_unit), (expected_ppm, expected_ppm, 1));
    assert_eq!(dec_mono_opaque.rgba, mono_opaque_img.rgba);

    let color_opaque_img = render_scene(&build_scene(Some(Rgba8::WHITE), OKABE_ITO_BLUE), target).expect("render color opaque");
    let color_opaque_png = encode_png(&color_opaque_img).expect("encode color opaque png");
    let dec_color_opaque = decode_and_verify_png(&color_opaque_png);
    assert_eq!(dec_color_opaque.color_type, 2, "opaque colored scene must encode as Rgb (2)");
    assert!(
        mono_opaque_png.len() < color_opaque_png.len(),
        "monochrome Grayscale figure ({} B) should be smaller than RGB figure ({} B)",
        mono_opaque_png.len(),
        color_opaque_png.len()
    );

    // Transparent monochrome scene -> GrayscaleAlpha (4), smaller than the equivalent colored RGBA (6) scene.
    let mono_trans_img = render_scene(&build_scene(None, Rgba8::rgb(48, 48, 48)), target).expect("render mono transparent");
    let mono_trans_png = encode_png(&mono_trans_img).expect("encode mono transparent png");
    let dec_mono_trans = decode_and_verify_png(&mono_trans_png);
    assert_eq!(dec_mono_trans.color_type, 4, "transparent monochrome scene must encode as GrayscaleAlpha (4)");
    assert_eq!(dec_mono_trans.srgb_intent, Some(0));
    assert_eq!((dec_mono_trans.phys_x_ppm, dec_mono_trans.phys_y_ppm, dec_mono_trans.phys_unit), (expected_ppm, expected_ppm, 1));
    assert_eq!(dec_mono_trans.rgba, mono_trans_img.rgba);

    let color_trans_img = render_scene(&build_scene(None, OKABE_ITO_BLUE), target).expect("render color transparent");
    let color_trans_png = encode_png(&color_trans_img).expect("encode color transparent png");
    let dec_color_trans = decode_and_verify_png(&color_trans_png);
    assert_eq!(dec_color_trans.color_type, 6, "transparent colored scene must encode as Rgba (6)");
    assert!(
        mono_trans_png.len() < color_trans_png.len(),
        "monochrome GrayscaleAlpha figure ({} B) should be smaller than RGBA figure ({} B)",
        mono_trans_png.len(),
        color_trans_png.len()
    );
}
