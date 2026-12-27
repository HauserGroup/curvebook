//! PDF text positioning, TrueType font subsetting/embedding, and stream integrity tests.

use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, SceneRasterImage, StrokePaint, TextAnchor};
use curvebook_doc::{CropInsetsPt, ImageMimeKind, MAX_IMAGE_DIM_PX};
use curvebook_palette::Rgba8;
use curvebook_pdf::{MAX_PDF_RAW_STREAM_BYTES, MAX_PDF_TOTAL_PATH_COMMANDS, PdfColorSpace, PdfError, PdfExportOptions, render_pdf, render_pdf_pages};
use curvebook_text::{RichSpan, RichText, SpanSlope, SpanWeight, build_minimal_truetype_font, measure_text_pt};
use flate2::read::ZlibDecoder;
use std::io::Read;

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_i16(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn put_bytes(buf: &mut [u8], off: usize, bytes: &[u8]) {
    if let Some(dst) = buf.get_mut(off..off + bytes.len()) {
        dst.copy_from_slice(bytes);
    }
}

/// Build an uncompressed Regular SFNT TrueType font mapping only ASCII `'A'..='Z'` (`0x0041..=0x005A`).
/// Deliberately omits `'€'` (Win-1252-only) and `'±'` (Win-1252 + Symbol) to verify `/F6` fallback.
fn build_ascii_caps_only_ttf() -> Vec<u8> {
    let num_glyphs: u16 = 27; // 0 = .notdef, 1..=26 = A..Z

    let mut head = vec![0u8; 54];
    put_bytes(&mut head, 0, &0x0001_0000u32.to_be_bytes());
    put_bytes(&mut head, 12, &0x5F0F_3CF5u32.to_be_bytes());
    put_bytes(&mut head, 18, &1000u16.to_be_bytes());
    put_bytes(&mut head, 36, &0i16.to_be_bytes());
    put_bytes(&mut head, 38, &(-200i16).to_be_bytes());
    put_bytes(&mut head, 40, &700i16.to_be_bytes());
    put_bytes(&mut head, 42, &800i16.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    put_bytes(&mut hhea, 0, &0x0001_0000u32.to_be_bytes());
    put_bytes(&mut hhea, 4, &800i16.to_be_bytes());
    put_bytes(&mut hhea, 6, &(-200i16).to_be_bytes());
    put_bytes(&mut hhea, 8, &90i16.to_be_bytes());
    put_bytes(&mut hhea, 34, &num_glyphs.to_be_bytes());

    let mut maxp = vec![0u8; 6];
    put_bytes(&mut maxp, 0, &0x0001_0000u32.to_be_bytes());
    put_bytes(&mut maxp, 4, &num_glyphs.to_be_bytes());

    let mut hmtx = Vec::with_capacity(usize::from(num_glyphs) * 4);
    for _ in 0..num_glyphs {
        push_u16(&mut hmtx, 667);
        push_i16(&mut hmtx, 40);
    }

    // cmap format 4 mapping `65..=90` -> `gid 1..=26` (`delta = -64`).
    let mut cmap = Vec::new();
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 1);
    push_u16(&mut cmap, 3);
    push_u16(&mut cmap, 1);
    push_u32(&mut cmap, 12);
    push_u16(&mut cmap, 4);
    push_u16(&mut cmap, 32);
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 4);
    push_u16(&mut cmap, 4);
    push_u16(&mut cmap, 1);
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 90);
    push_u16(&mut cmap, 0xFFFF);
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 65);
    push_u16(&mut cmap, 0xFFFF);
    push_i16(&mut cmap, -64);
    push_i16(&mut cmap, 1);
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 0);

    let ps = "CapsOnlySubset";
    let mut str_buf = Vec::new();
    for unit in ps.encode_utf16() {
        push_u16(&mut str_buf, unit);
    }
    let mut name = Vec::new();
    push_u16(&mut name, 0);
    push_u16(&mut name, 2);
    push_u16(&mut name, 30);
    for name_id in [1u16, 6u16] {
        push_u16(&mut name, 3);
        push_u16(&mut name, 1);
        push_u16(&mut name, 0x0409);
        push_u16(&mut name, name_id);
        push_u16(&mut name, u16::try_from(str_buf.len()).unwrap());
        push_u16(&mut name, 0);
    }
    name.extend_from_slice(&str_buf);

    let mut post = vec![0u8; 32];
    put_bytes(&mut post, 0, &0x0003_0000u32.to_be_bytes());

    let mut os2 = vec![0u8; 96];
    put_bytes(&mut os2, 0, &4u16.to_be_bytes());
    put_bytes(&mut os2, 4, &400u16.to_be_bytes());
    put_bytes(&mut os2, 62, &0x0040u16.to_be_bytes());
    put_bytes(&mut os2, 68, &800i16.to_be_bytes());
    put_bytes(&mut os2, 70, &(-200i16).to_be_bytes());
    put_bytes(&mut os2, 88, &700i16.to_be_bytes());

    let glyf = vec![0u8; 4];
    let loca = vec![0u8; (usize::from(num_glyphs) + 1) * 2];

    let tables = [
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ];
    let dir_size = 12 + tables.len() * 16;
    let mut font = Vec::new();
    push_u32(&mut font, 0x0001_0000);
    push_u16(&mut font, u16::try_from(tables.len()).unwrap());
    push_u16(&mut font, 128);
    push_u16(&mut font, 3);
    push_u16(&mut font, 32);

    let mut offset = dir_size;
    for (tag, data) in &tables {
        font.extend_from_slice(tag);
        push_u32(&mut font, 0);
        push_u32(&mut font, u32::try_from(offset).unwrap());
        push_u32(&mut font, u32::try_from(data.len()).unwrap());
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        font.extend_from_slice(data);
        while !font.len().is_multiple_of(4) {
            font.push(0);
        }
    }
    font
}

fn inflate_first_flate_page_or_raw(pdf: &[u8]) -> String {
    // Check raw content streams (`compress_streams: false`) directly when unambiguous,
    // otherwise decompress non-`/Length1` Flate streams and concatenate.
    let text = String::from_utf8_lossy(pdf);
    if !text.contains(" /Filter /FlateDecode >>\nstream\n") {
        return text.into_owned();
    }
    let mut out = String::new();
    let mut idx = 0usize;
    while let Some(tail) = pdf.get(idx..)
        && let Some(rel) = tail.windows(b"\nstream\n".len()).position(|w| w == b"\nstream\n")
    {
        let header_slice = tail.get(..rel).unwrap_or(&[]);
        let header = String::from_utf8_lossy(header_slice);
        let stream_start = idx + rel + b"\nstream\n".len();
        let after_start = pdf.get(stream_start..).unwrap_or(&[]);
        let end_rel = after_start.windows(b"\nendstream".len()).position(|w| w == b"\nendstream").expect("endstream");
        let payload = after_start.get(..end_rel).unwrap_or(&[]);
        if header.contains("/FlateDecode") && !header.contains("/Length1 ") {
            let mut dec = ZlibDecoder::new(payload);
            let mut s = String::new();
            if dec.read_to_string(&mut s).is_ok() {
                out.push_str(&s);
                out.push('\n');
            }
        }
        idx = stream_start + end_rel;
    }
    out
}

#[test]
fn sec10_01_pdf_ttf_cmap_fallback_bold_italic_and_combining_context() {
    // 1. Subset TTF lacking `€` and `±`: `'A'` uses `/F6`, `€` and `±` outline via typography fallback (not `/F1` or `/F4`).
    let mut subset_scene = ChartScene::new("ttf-cmap", "Cmap Fallback", 320.0, 140.0, Some(Rgba8::WHITE));
    subset_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("A € ±"),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let subset_opts = PdfExportOptions {
        compress_streams: false,
        outline_text: false,
        embedded_truetype_font: Some(build_ascii_caps_only_ttf()),
        ..PdfExportOptions::default()
    };
    let subset_pdf = render_pdf(&subset_scene, &subset_opts).expect("render subset pdf");
    let subset_parsed = super::parse_pdf_strict(&subset_pdf, &[b"%PDF-1.7\n"], true).expect("parse subset pdf");
    let subset_stream = String::from_utf8(subset_parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
    let subset_decoded = subset_parsed.decode_page_text(0);
    assert!(subset_stream.contains("/F6 12 Tf\n<0001> Tj"), "mapped 'A' (GID 1) should use /F6 Type0 hex GID:\n{subset_stream}");
    assert!(subset_decoded.contains("A|"), "ToUnicode must decode GID 1 back to 'A': {subset_decoded}");
    assert!(!subset_stream.contains("/F1 12 Tf"), "unmapped WinAnsi '€' must outline via typography fallback instead of unembedded /F1");
    assert!(!subset_stream.contains("/F4 12 Tf"), "unmapped symbol '±' must outline via typography fallback instead of unembedded /F4");
    assert!(subset_stream.contains(" m\n"), "unmapped '€' and '±' must emit vector outline paths");

    // 2. Bold + Italic + Combining-mark context on embedded Regular TTF.
    let mut styled_scene = ChartScene::new("ttf-styles", "Styles", 360.0, 140.0, Some(Rgba8::WHITE));
    styled_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::new(vec![
            RichSpan { weight: SpanWeight::Bold, ..RichSpan::plain("Bold ") },
            RichSpan { slope: SpanSlope::Italic, ..RichSpan::plain("Ital ") },
            RichSpan::plain("q\u{0301} ok"),
        ]),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let full_opts = PdfExportOptions {
        compress_streams: false,
        outline_text: false,
        embedded_truetype_font: Some(build_minimal_truetype_font()),
        ..PdfExportOptions::default()
    };
    let styled_pdf = render_pdf(&styled_scene, &full_opts).expect("render styled TTF pdf");
    let styled_parsed = super::parse_pdf_strict(&styled_pdf, &[b"%PDF-1.7\n"], true).expect("parse styled TTF pdf");
    let styled_stream = String::from_utf8(styled_parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
    let styled_decoded = styled_parsed.decode_page_text(0);
    assert!(styled_stream.contains("2 Tr\n"), "Bold on Regular TTF must emit fill+stroke text rendering mode 2 Tr");
    assert!(styled_stream.contains("0 Tr\n"), "Must reset 0 Tr after leaving Bold");
    assert!(styled_stream.contains("0.2125"), "Italic on upright TTF must apply oblique shear Tm");
    assert!(!styled_stream.contains("/F2 12 Tf"), "Mapped Bold TTF span must stay in /F6 instead of Core-14 Helvetica-Bold");
    assert!(!styled_stream.contains("/F3 12 Tf"), "Mapped Italic TTF span must stay in /F6 instead of Core-14 Helvetica-Oblique");
    assert!(styled_stream.contains("/F6 12 Tf\n<"), "Bold TTF text should emit under /F6 Type0 hex GID");
    assert!(styled_decoded.contains("Bold |"), "Bold TTF text must decode via ToUnicode: {styled_decoded}");
    assert!(styled_decoded.contains("Ital |"), "Italic TTF text must decode via ToUnicode: {styled_decoded}");
    // Non-composable `'q\u{0301}'` cluster is grouped cleanly into outlined vector fallback alongside selectable ` ok`.
    assert!(styled_decoded.contains(" ok|"), "trailing ASCII remains selectable: {styled_decoded}");
    assert!(
        styled_stream.contains(" m\n") && styled_stream.matches("\nf\nQ\n").count() >= 2,
        "expected both base 'q' and combining acute outlined paths"
    );
}

#[test]
fn sec10_02_pdf_skips_unused_ttf_when_outlined_or_unreferenced() {
    let mut text_scene = ChartScene::new("txt", "Text", 300.0, 120.0, Some(Rgba8::WHITE));
    text_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Dose 2026"),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    // Even when `embedded_truetype_font` is provided, `outline_text: true` must not embed `/FontFile2` or `/F6`.
    let out_opts = PdfExportOptions {
        compress_streams: false,
        outline_text: true,
        embedded_truetype_font: Some(build_minimal_truetype_font()),
        ..PdfExportOptions::default()
    };
    let out_pdf = render_pdf(&text_scene, &out_opts).expect("outlined pdf");
    let out_str = String::from_utf8_lossy(&out_pdf);
    assert!(!out_str.contains("/FontFile2"), "outline_text=true must not embed /FontFile2");
    assert!(!out_str.contains("/FontDescriptor"), "outline_text=true must not embed /FontDescriptor");
    assert!(!out_str.contains("/F6 "), "outline_text=true must not advertise /F6 in page resources");

    // Geometry-only scene with `outline_text: false` also omits unused `/F6` and `/FontFile2`.
    let mut path_scene = ChartScene::new("geom", "Geom", 200.0, 120.0, Some(Rgba8::WHITE));
    path_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(10.0, 10.0), PointPt::new(100.0, 80.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let sel_opts = PdfExportOptions {
        compress_streams: true,
        outline_text: false,
        embedded_truetype_font: Some(build_minimal_truetype_font()),
        ..PdfExportOptions::default()
    };
    let geom_pdf = render_pdf(&path_scene, &sel_opts).expect("geometry pdf");
    let geom_str = String::from_utf8_lossy(&geom_pdf);
    assert!(!geom_str.contains("/FontFile2"), "unused TTF must not bloat geometry-only PDF");
    assert!(!geom_str.contains("/F6 "), "unused /F6 must not appear in page resources");

    // Multi-page: page 0 (geom only) omits `/F6`, page 1 (text) includes `/F6` and embeds `/FontFile2` once.
    let multi = render_pdf_pages(&[path_scene, text_scene], &sel_opts).expect("multi-page pdf");
    let multi_str = String::from_utf8_lossy(&multi);
    assert!(multi_str.contains("/FontFile2"));
    assert_eq!(multi_str.matches("/F6 ").count(), 1, "only page 2 should reference /F6 in Resources: {multi_str}");
    assert!(!inflate_first_flate_page_or_raw(&multi).is_empty());
}

#[test]
fn x1_03_pdf_image_enforces_pixel_bounds_and_pre_alloc_uncompressed_budget() {
    // 1. Oversized single dimension > MAX_IMAGE_DIM_PX is rejected cleanly.
    let mut dim_scene = ChartScene::new("img-dim", "Too Wide", 100.0, 100.0, None);
    let wide_w = MAX_IMAGE_DIM_PX + 1;
    dim_scene.primitives.push(ScenePrimitive::RasterImage(SceneRasterImage {
        asset_id: String::from("too-wide"),
        media_type: ImageMimeKind::Png,
        pixel_size: (wide_w, 1),
        rgba: curvebook_doc::SharedVec::from_vec(vec![255; (wide_w as usize) * 4]),
        bounds_pt: RectPt::new(0.0, 0.0, 50.0, 50.0),
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: None,
        content_hash: Default::default(),
    }));
    assert!(matches!(render_pdf(&dim_scene, &PdfExportOptions::default()), Err(PdfError::ResourceLimit { .. })));

    // 2. Single valid 4096 x 2800 uniform RGBA image:
    //    - sRGB raw bytes = 11_468_800 * 3 = 34_406_400 > MAX_PDF_OUTPUT_BYTES (33_554_432).
    //    - Uncompressed fails pre-allocation check with ResourceLimit.
    //    - Compressed succeeds smoothly with bounded streaming deflate (< 100 KB PDF output).
    let (w, h) = (4096u32, 2800u32);
    let mut big_scene = ChartScene::new("img-budget", "Big Raster", 200.0, 200.0, None);
    big_scene.primitives.push(ScenePrimitive::RasterImage(SceneRasterImage {
        asset_id: String::from("uniform-huge"),
        media_type: ImageMimeKind::Png,
        pixel_size: (w, h),
        rgba: curvebook_doc::SharedVec::from_vec(vec![255u8; (w as usize) * (h as usize) * 4]),
        bounds_pt: RectPt::new(10.0, 10.0, 180.0, 180.0),
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: None,
        content_hash: Default::default(),
    }));

    let raw_opts = PdfExportOptions { color_space: PdfColorSpace::Srgb, compress_streams: false, ..PdfExportOptions::default() };
    assert!(
        matches!(render_pdf(&big_scene, &raw_opts), Err(PdfError::ResourceLimit { .. })),
        "uncompressed > 32 MiB raster must be rejected before allocating raw color buffer"
    );

    let comp_opts = PdfExportOptions { color_space: PdfColorSpace::Srgb, compress_streams: true, ..PdfExportOptions::default() };
    let compressed_pdf = render_pdf(&big_scene, &comp_opts).expect("uniform huge raster should compress cleanly under streaming budget");
    assert!(compressed_pdf.starts_with(b"%PDF-1.7\n"));
    assert!(compressed_pdf.len() < 256 * 1024);
}

#[test]
fn pdf_path_and_ttf_resource_caps_and_raster_xobject_dedup() {
    // 1. Single path exceeding MAX_PDF_TOTAL_PATH_COMMANDS fails fast with ResourceLimit.
    let mut huge_path = Path2D { commands: Vec::with_capacity(MAX_PDF_TOTAL_PATH_COMMANDS + 1) };
    huge_path.commands.push(PathCmd::MoveTo(PointPt::new(0.0, 0.0)));
    huge_path.commands.resize(MAX_PDF_TOTAL_PATH_COMMANDS + 1, PathCmd::LineTo(PointPt::new(1.0, 1.0)));
    let mut cmd_scene = ChartScene::new("pdf-cmds", "Huge Path", 100.0, 100.0, None);
    cmd_scene.primitives.push(ScenePrimitive::Path { path: huge_path, fill: None, stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)), clip: None });
    assert!(matches!(render_pdf(&cmd_scene, &PdfExportOptions::default()), Err(PdfError::ResourceLimit { .. })));

    // 2. Oversized embedded_truetype_font fails fast with ResourceLimit before cloning/compressing.
    let empty_scene = ChartScene::new("pdf-big-ttf", "Big TTF", 100.0, 100.0, Some(Rgba8::WHITE));
    let mut oversized_ttf = vec![0u8; MAX_PDF_RAW_STREAM_BYTES + 1];
    oversized_ttf[0..4].copy_from_slice(&[0x00, 0x01, 0x00, 0x00]);
    let big_opts = PdfExportOptions { embedded_truetype_font: Some(oversized_ttf), ..PdfExportOptions::default() };
    assert!(matches!(render_pdf(&empty_scene, &big_opts), Err(PdfError::ResourceLimit { .. })));

    // 3. Raster XObject dedup reuses /Im0 for identical pixels while preserving distinct /Im1.
    let img_a = vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255];
    let img_b = vec![10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255];
    let mut dedup_scene = ChartScene::new("pdf-dedup", "Dedup", 200.0, 100.0, Some(Rgba8::WHITE));
    for (x, rgba) in [(10.0, img_a.clone()), (80.0, img_b), (140.0, img_a)] {
        dedup_scene.primitives.push(ScenePrimitive::RasterImage(SceneRasterImage {
            asset_id: String::new(),
            media_type: ImageMimeKind::Png,
            pixel_size: (2, 2),
            rgba: curvebook_doc::SharedVec::from_vec(rgba),
            bounds_pt: RectPt::new(x, 10.0, 40.0, 40.0),
            crop: CropInsetsPt::default(),
            rotation_deg: 0.0,
            clip: None,
            content_hash: Default::default(),
        }));
    }
    let pdf = render_pdf(&dedup_scene, &PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() }).expect("render PDF images");
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/Im0 Do").count(), 2, "identical image copies must deduplicate to /Im0");
    assert_eq!(text.matches("/Im1 Do").count(), 1, "distinct image must emit separate /Im1");
    assert!(!text.contains("/Im2 Do"), "no third image XObject expected");
}

fn inflate_stream(pdf: &[u8]) -> String {
    let text = String::from_utf8_lossy(pdf);
    let mut all = String::new();
    let mut rest = text.as_ref();
    while let Some((before, after)) = rest.split_once("stream\n") {
        let Some((body, tail)) = after.split_once("\nendstream") else {
            break;
        };
        let header = before.rsplit_once(" obj\n").map_or(before, |(_, h)| h);
        let is_non_page_stream = header.contains("/Length1 ") || header.contains("/Subtype /Image") || body.contains("begincmap");
        if !is_non_page_stream {
            all.push_str(body);
            all.push('\n');
        }
        rest = tail;
    }
    all
}

fn extract_first_tm_xy(stream: &str) -> Option<(f64, f64)> {
    for line in stream.lines() {
        let trimmed = line.trim();
        if let Some(body) = trimmed.strip_suffix(" Tm") {
            let parts: Vec<&str> = body.split_whitespace().collect();
            if let [_, _, _, _, xs, ys] = parts.as_slice()
                && let (Ok(x), Ok(y)) = (xs.parse::<f64>(), ys.parse::<f64>())
            {
                return Some((x, y));
            }
        }
    }
    None
}

fn extract_all_tms(stream: &str) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for line in stream.lines() {
        let trimmed = line.trim();
        if let Some(body) = trimmed.strip_suffix(" Tm") {
            let parts: Vec<&str> = body.split_whitespace().collect();
            if let [_, _, _, _, xs, ys] = parts.as_slice()
                && let (Ok(x), Ok(y)) = (xs.parse::<f64>(), ys.parse::<f64>())
            {
                out.push((x, y));
            }
        }
    }
    out
}

fn pdf_opts(outline_text: bool) -> PdfExportOptions {
    PdfExportOptions { compress_streams: false, outline_text, ..PdfExportOptions::default() }
}

#[test]
fn r1_s09_05_end_and_middle_anchor_offsets_match_text_crate_widths() {
    for label in ["Vehicle + inhibitor", "Lipid (mg/dl) @ 4 °C"] {
        let mut scene = ChartScene::new("g", "Width", 400.0, 200.0, Some(Rgba8::WHITE));
        let rich = RichText::plain(label);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: rich.clone(),
            anchor_pt: PointPt::new(300.0, 100.0),
            font_size_pt: 10.0,
            anchor: TextAnchor::End,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        let pdf = render_pdf(&scene, &pdf_opts(false)).expect("render pdf");
        let stream = inflate_stream(&pdf);
        let (tm_x, _) = extract_first_tm_xy(&stream).expect("Tm missing");
        let unkerned_w: f64 =
            label.chars().map(|ch| curvebook_text::metrics::char_advance_pt(ch, 10.0, SpanWeight::Regular, curvebook_text::SpanSlope::Upright)).sum();
        let kerned_w = measure_text_pt(&rich, 10.0).width_pt;
        // Embedded TrueType faces emit `harfrust` `TJ` kerning matching `measure_text_pt`;
        // Core-14 single-byte fallback emits unkerned `Tj`.
        let expected_w = if curvebook_text::ExportTypography::global_default().has_primary_face() { kerned_w } else { unkerned_w };
        let expected = 300.0 - expected_w;
        assert!((tm_x - expected).abs() < 0.02, "label={label:?}: pdf tm_x={tm_x:.3} expected={expected:.3}");
        assert!(kerned_w <= unkerned_w + 0.02, "kerned width ({kerned_w:.3}) must not exceed unkerned sum ({unkerned_w:.3})");
    }

    // Bold ASCII widths must also match authoritative Core-14 bold metrics.
    let mut bold_scene = ChartScene::new("g", "BoldWidth", 400.0, 200.0, Some(Rgba8::WHITE));
    let bold_rich = RichText::new(vec![RichSpan { weight: SpanWeight::Bold, ..RichSpan::plain("Mean +/- SD @ 2026") }]);
    bold_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: bold_rich.clone(),
        anchor_pt: PointPt::new(200.0, 100.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Middle,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let bold_pdf = render_pdf(&bold_scene, &pdf_opts(false)).expect("render bold pdf");
    let bold_stream = inflate_stream(&bold_pdf);
    let (bold_tm_x, _) = extract_first_tm_xy(&bold_stream).expect("bold Tm");
    let expected_mid = 200.0 - 0.5 * measure_text_pt(&bold_rich, 12.0).width_pt;
    assert!((bold_tm_x - expected_mid).abs() < 0.02, "bold tm_x={bold_tm_x:.3} expected={expected_mid:.3}");
}

#[test]
fn r1_s09_06_pdf_multiline_text_splits_into_lines_in_selectable_and_outlined_modes() {
    let mut scene = ChartScene::new("g", "Multiline", 400.0, 240.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Line one\nLine two"),
        anchor_pt: PointPt::new(200.0, 100.0),
        font_size_pt: 10.0,
        anchor: TextAnchor::End,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let selectable = render_pdf(&scene, &pdf_opts(false)).expect("selectable multiline pdf");
    let sel_parsed = super::parse_pdf_strict(&selectable, &[b"%PDF-1.7\n"], true).expect("parse selectable multiline pdf");
    let stream = String::from_utf8(sel_parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
    let decoded = sel_parsed.decode_page_text(0);
    assert!(!decoded.contains("Line one Line two"), "newlines must not collapse to spaces: {decoded}");
    assert!(decoded.contains("Line one|") && decoded.contains("Line two|"), "decoded multiline text: {decoded}");

    let tms = extract_all_tms(&stream);
    assert_eq!(tms.len(), 2);
    // Page height is 240: line 0 at y_pdf = 240 - 100 = 140, line 1 at y_pdf = 240 - (100 + 12) = 128.
    assert!((tms[0].1 - 140.0).abs() < 0.01);
    assert!((tms[1].1 - 128.0).abs() < 0.01);

    let expected_x0 = 200.0 - measure_text_pt(&RichText::plain("Line one"), 10.0).width_pt;
    let expected_x1 = 200.0 - measure_text_pt(&RichText::plain("Line two"), 10.0).width_pt;
    assert!((tms[0].0 - expected_x0).abs() < 0.02);
    assert!((tms[1].0 - expected_x1).abs() < 0.02);

    // Outlined mode produces non-empty distinct paths across two vertical rows.
    let outlined = render_pdf(&scene, &pdf_opts(true)).expect("outlined multiline pdf");
    let out_stream = inflate_stream(&outlined);
    assert!(out_stream.contains("f\nQ\n") || out_stream.contains("S\nQ\n"), "outlined glyph paths missing: {out_stream}");
    let move_ys: Vec<f64> =
        out_stream.lines().filter_map(|line| line.strip_suffix(" m")).filter_map(|xy| xy.split_whitespace().nth(1)?.parse::<f64>().ok()).collect();
    assert!(move_ys.iter().any(|&y| y > 139.0), "expected line 0 glyph y >= 139: {move_ys:?}");
    assert!(move_ys.iter().any(|&y| y < 137.0), "expected line 1 glyph y < 137: {move_ys:?}");
}

#[test]
fn r1_s09_08_pdf_outlined_and_selectable_bidi_avoid_double_reversal() {
    let mut scene = ChartScene::new("g", "BiDi", 400.0, 200.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("שלום 2026"),
        anchor_pt: PointPt::new(100.0, 100.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let mut digits_only = ChartScene::new("g", "Digits", 400.0, 200.0, Some(Rgba8::WHITE));
    digits_only.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("2026"),
        anchor_pt: PointPt::new(100.0, 100.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let out_bidi = inflate_stream(&render_pdf(&scene, &pdf_opts(true)).expect("bidi outlined"));
    let out_digits = inflate_stream(&render_pdf(&digits_only, &pdf_opts(true)).expect("digits outlined"));
    let (bidi_glyphs, digits_core) = (super::strip_actual_text_lines(&out_bidi), super::strip_actual_text_lines(&out_digits));
    assert!(!digits_core.is_empty());
    assert!(
        bidi_glyphs.starts_with(&digits_core),
        "outlined PDF must render '2026' first visually without double reversal:\nbidi:\n{bidi_glyphs}\ndigits:\n{digits_core}"
    );

    let sel_pdf = render_pdf(&scene, &pdf_opts(false)).expect("bidi selectable");
    let sel_parsed = super::parse_pdf_strict(&sel_pdf, &[b"%PDF-1.7\n"], true).expect("parse bidi selectable");
    let sel_bidi = String::from_utf8(sel_parsed.page_content_streams()[0].2.clone()).expect("UTF-8 bidi stream");
    let sel_decoded = sel_parsed.decode_page_text(0);
    assert!(sel_decoded.starts_with("2026|"), "selectable BiDi must emit '2026' first visually without double reversal: {sel_decoded}");
    if !sel_decoded.contains("םולש") {
        let (_, after_bt) = sel_bidi.split_once("BT\n").unwrap_or_else(|| panic!("BT block missing before digits: {sel_bidi}"));
        let (before_et, after_et) = after_bt.split_once("ET\n").unwrap_or_else(|| panic!("ET missing: {sel_bidi}"));
        assert!(!before_et.contains(" m\n"), "Hebrew outlines must not precede '2026': {sel_bidi}");
        assert!(after_et.contains(" m\n"), "Hebrew outlines must follow '2026 ': {sel_bidi}");
    }
}

#[test]
fn pdf17_selectable_outlined_fallback_preserves_logical_rtl_actual_text_and_ligatures() {
    // 1. RTL Hebrew text without embedded Hebrew font falls back to outlined glyphs in selectable mode;
    // /ActualText must be in logical order ("שלום"), NOT reversed visual order ("םולש").
    let mut rtl_scene = ChartScene::new("cb1313-rtl", "RTL ActualText", 200.0, 80.0, Some(Rgba8::WHITE));
    rtl_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("שלום"),
        anchor_pt: PointPt::new(20.0, 40.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let sel_opts = PdfExportOptions {
        outline_text: false,
        compress_streams: false,
        version: curvebook_pdf::PdfVersion::Pdf17,
        embedded_truetype_font: Some(curvebook_text::build_minimal_truetype_font()),
        ..PdfExportOptions::default()
    };
    let rtl_pdf = render_pdf(&rtl_scene, &sel_opts).expect("selectable RTL PDF");
    let rtl_stream = String::from_utf8_lossy(&rtl_pdf);
    let mut expected_logical_hex = String::from("<FEFF");
    for unit in "שלום".encode_utf16() {
        use std::fmt::Write as _;
        let _ = write!(expected_logical_hex, "{unit:04X}");
    }
    expected_logical_hex.push('>');
    assert!(
        rtl_stream.contains(&format!("/Span << /ActualText {expected_logical_hex} >> BDC")),
        "selectable outlined RTL run must emit logical /ActualText {expected_logical_hex}, got:\n{rtl_stream}"
    );
}

#[test]
fn selectable_pdf_draws_underline_for_underlined_annotation_and_keeps_text_selectable() {
    let mut plain_scene = ChartScene::new("g-plain", "Plain", 300.0, 200.0, None);
    plain_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: curvebook_text::parse_markup("Dose response"),
        anchor_pt: PointPt::new(40.0, 80.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let mut underlined_scene = ChartScene::new("g-underline", "Underlined", 300.0, 200.0, None);
    underlined_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: curvebook_text::parse_markup("<u>Dose response</u>"),
        anchor_pt: PointPt::new(40.0, 80.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    // Default selectable-text options (compressed streams) must produce distinct PDFs.
    let default_opts = PdfExportOptions::default();
    let plain_default = render_pdf(&plain_scene, &default_opts).expect("render plain default pdf");
    let underlined_default = render_pdf(&underlined_scene, &default_opts).expect("render underlined default pdf");
    assert_ne!(plain_default, underlined_default, "plain and underlined selectable PDFs must differ under default options");

    // Uncompressed selectable-text stream inspection.
    let opts = pdf_opts(false);
    let plain_pdf = render_pdf(&plain_scene, &opts).expect("render plain selectable pdf");
    let underlined_pdf = render_pdf(&underlined_scene, &opts).expect("render underlined selectable pdf");
    assert_ne!(plain_pdf, underlined_pdf, "plain and underlined selectable PDFs must differ");

    let plain_parsed = super::parse_pdf_strict(&plain_pdf, &[b"%PDF-1.7\n"], true).expect("parse plain selectable pdf");
    let underlined_parsed = super::parse_pdf_strict(&underlined_pdf, &[b"%PDF-1.7\n"], true).expect("parse underlined selectable pdf");
    let plain_stream = String::from_utf8(plain_parsed.page_content_streams()[0].2.clone()).expect("UTF-8 plain stream");
    let underlined_stream = String::from_utf8(underlined_parsed.page_content_streams()[0].2.clone()).expect("UTF-8 underlined stream");
    assert!(plain_parsed.decode_page_text(0).contains("Dose response|"), "plain text must remain selectable");
    assert!(underlined_parsed.decode_page_text(0).contains("Dose response|"), "underlined text must remain selectable");
    assert!(!plain_stream.contains(" m\n"), "plain text must not emit underline path: {plain_stream}");

    let (before_et, after_et) = underlined_stream.split_once("ET\nQ\n").unwrap_or_else(|| panic!("missing BT..ET block: {underlined_stream}"));
    assert!(!before_et.contains(" m\n"), "underline path must not be emitted inside BT..ET: {before_et}");
    assert!(
        after_et.contains(" m\n") && after_et.contains("h\nf\nQ\n"),
        "underlined selectable PDF must emit filled underline quad after ET: {after_et}"
    );

    // Baseline in PDF Y-up coordinates is 200 - 80 = 120 pt; underline sits just below (120 - 1.44 = 118.56 pt).
    let move_y: f64 =
        after_et.lines().find_map(|line| line.strip_suffix(" m")?.split_whitespace().nth(1)?.parse::<f64>().ok()).expect("underline moveto y");
    assert!((move_y - (200.0 - 80.0 - 12.0 * 0.12)).abs() < 0.05, "unexpected underline y={move_y} in:\n{after_et}");

    // Rotated underlined text also preserves selectable text and emits an angled underline.
    let mut rotated_scene = ChartScene::new("g-rot-ul", "Rotated", 300.0, 200.0, None);
    rotated_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: curvebook_text::parse_markup("<u>Tilted</u>"),
        anchor_pt: PointPt::new(100.0, 100.0),
        font_size_pt: 10.0,
        anchor: TextAnchor::Start,
        rotation_deg: -30.0,
        color: Rgba8::BLACK,
    }));
    let rot_pdf = render_pdf(&rotated_scene, &opts).expect("render rotated underlined pdf");
    let rot_parsed = super::parse_pdf_strict(&rot_pdf, &[b"%PDF-1.7\n"], true).expect("parse rotated underlined pdf");
    let rot_stream = String::from_utf8(rot_parsed.page_content_streams()[0].2.clone()).expect("UTF-8 rot stream");
    assert!(rot_parsed.decode_page_text(0).contains("Tilted|"), "rotated underlined text must remain selectable");
    let (_, rot_after_et) = rot_stream.split_once("ET\nQ\n").unwrap_or_else(|| panic!("missing rotated ET: {rot_stream}"));
    assert!(rot_after_et.contains("h\nf\nQ\n"), "rotated underlined text must emit underline quad: {rot_after_et}");
}

fn patch_sfnt_os2_fs_type(sfnt: &mut [u8], fs_type: u16) {
    let num_tables = u16::from_be_bytes([sfnt[4], sfnt[5]]) as usize;
    for i in 0..num_tables {
        let rec = 12 + i * 16;
        if &sfnt[rec..rec + 4] == b"OS/2" {
            let offset = u32::from_be_bytes([sfnt[rec + 8], sfnt[rec + 9], sfnt[rec + 10], sfnt[rec + 11]]) as usize;
            let bytes = fs_type.to_be_bytes();
            sfnt[offset + 8] = bytes[0];
            sfnt[offset + 9] = bytes[1];
            return;
        }
    }
    panic!("OS/2 table not found in minimal TrueType fixture");
}

#[test]
fn pdf_title_metadata_strips_markup_and_control_chars() {
    let scene = ChartScene::new("g-title", "IC<sub>50</sub>\u{0007}\u{0001} (nM)", 240.0, 120.0, Some(Rgba8::WHITE));
    let pdf = render_pdf(&scene, &pdf_opts(false)).expect("render pdf");
    let raw = String::from_utf8_lossy(&pdf);
    assert!(raw.contains("/Title (IC50 \\(nM\\))"), "PDF Info /Title must strip markup and controls: {raw}");
    assert!(!raw.contains("<sub>"));
    assert!(!raw.contains('\u{0007}'));
    assert!(!raw.contains('\u{0001}'));
}

#[test]
fn pdf_strips_soft_hyphen_and_invisible_chars_from_text_layer() {
    // Soft hyphen alone keeps the word intact in a single Tj operator with no WinAnsi 0xAD (\255).
    let mut scene_shy = ChartScene::new("g-shy", "SoftHyphen", 240.0, 120.0, None);
    scene_shy.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Fluor\u{00AD}escence"),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let shy_pdf = render_pdf(&scene_shy, &pdf_opts(false)).expect("render soft-hyphen pdf");
    let shy_parsed = super::parse_pdf_strict(&shy_pdf, &[b"%PDF-1.7\n"], true).expect("parse soft-hyphen pdf");
    let shy_decoded = shy_parsed.decode_page_text(0);
    assert_eq!(shy_decoded, "Fluorescence|", "soft hyphen must be stripped: {shy_decoded}");
    assert!(!shy_decoded.contains('\u{00AD}'), "soft hyphen must not appear in decoded text: {shy_decoded}");

    // Mixed invisible/format/control chars (soft hyphen, ZWJ, LRM, BOM, BEL) all strip cleanly.
    let mut scene = ChartScene::new("g-inv", "Invisible", 240.0, 120.0, None);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Fluor\u{00AD}\u{200D}\u{200E}\u{FEFF}\u{0007}escence"),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let inv_pdf = render_pdf(&scene, &pdf_opts(false)).expect("render pdf");
    let inv_parsed = super::parse_pdf_strict(&inv_pdf, &[b"%PDF-1.7\n"], true).expect("parse invisible pdf");
    let extracted = inv_parsed.decode_page_text(0);
    assert_eq!(extracted, "Fluorescence|", "invisible chars must strip so extracted PDF text equals Fluorescence: {extracted}");
}

#[test]
fn pdf_normalizes_decomposed_accents_to_nfc_in_searchable_text_layer() {
    let mut scene = ChartScene::new("g-nfc", "Decomposed", 240.0, 120.0, None);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("comb: e\u{0301}te\u{0301} n\u{0303}"),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let nfc_pdf = render_pdf(&scene, &pdf_opts(false)).expect("render pdf");
    let nfc_parsed = super::parse_pdf_strict(&nfc_pdf, &[b"%PDF-1.7\n"], true).expect("parse nfc pdf");
    let decoded = nfc_parsed.decode_page_text(0);
    // WinAnsi (Core-14) or UTF-16BE ToUnicode (Type0): NFC-normalized `comb: été ñ`.
    assert_eq!(decoded, "comb: \u{00E9}t\u{00E9} \u{00F1}|", "decomposed accents must NFC-normalize in searchable text layer: {decoded}");
}

#[test]
fn pdf_enforces_truetype_os2_fs_type_embedding_licence() {
    let mut scene = ChartScene::new("g-lic", "Licence", 240.0, 120.0, None);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Sample"),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    // fsType = 0x0002 (Restricted License embedding): must be refused.
    let mut restricted_ttf = curvebook_text::build_minimal_truetype_font();
    patch_sfnt_os2_fs_type(&mut restricted_ttf, 0x0002);
    let restricted_info = curvebook_text::parse_truetype_font_info(&restricted_ttf).expect("inspect restricted ttf");
    assert_eq!(restricted_info.fs_type, 0x0002);
    assert!(!restricted_info.allows_document_embedding());
    let mut opts = pdf_opts(false);
    opts.embedded_truetype_font = Some(restricted_ttf);
    let err = render_pdf(&scene, &opts).expect_err("restricted fsType=0x0002 font must be refused");
    assert!(err.to_string().contains("0x0002"), "error should cite fsType: {err}");

    // fsType = 0x0004 (Preview & Print) and 0x0008 (Editable): must be permitted.
    for permitted in [0x0004_u16, 0x0008_u16] {
        let mut ok_ttf = curvebook_text::build_minimal_truetype_font();
        patch_sfnt_os2_fs_type(&mut ok_ttf, permitted);
        let ok_info = curvebook_text::parse_truetype_font_info(&ok_ttf).expect("inspect permitted ttf");
        assert!(ok_info.allows_document_embedding());
        let mut ok_opts = pdf_opts(false);
        ok_opts.embedded_truetype_font = Some(ok_ttf);
        let pdf = render_pdf(&scene, &ok_opts).expect("preview/print or editable font must embed");
        assert!(pdf.starts_with(b"%PDF-"));
    }
}

#[test]
fn pdf_single_pass_selectable_text_preserves_fallback_advances_anchors_and_invisible_spans() {
    use curvebook_text::RichSpan;

    // Mixed selectable line: WinAnsi + combining cluster (`x\u{0304}`, outlined fallback) + invisible
    // midline span (`a == 0`, containing both WinAnsi and non-WinAnsi `中`) + underlined trailing WinAnsi.
    let build_scene = |anchor: TextAnchor| {
        let mut s = ChartScene::new("g-sel-prep", "Prepared Selectable", 360.0, 180.0, None);
        let rich = RichText::new(vec![
            RichSpan::plain("A x\u{0304} "),
            RichSpan { color: Some(Rgba8::rgba(0, 0, 0, 0)), ..RichSpan::plain("hide中") },
            RichSpan { underline: true, ..RichSpan::plain("end") },
        ]);
        s.primitives.push(ScenePrimitive::Text(PositionedText {
            rich,
            anchor_pt: PointPt::new(180.0, 90.0),
            font_size_pt: 12.0,
            anchor,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        s
    };

    let mut opts = pdf_opts(false);
    opts.embedded_truetype_font = Some(curvebook_text::build_minimal_truetype_font());

    let pdf_start_a = render_pdf(&build_scene(TextAnchor::Start), &opts).expect("render start a");
    let pdf_start_b = render_pdf(&build_scene(TextAnchor::Start), &opts).expect("render start b");
    assert_eq!(pdf_start_a, pdf_start_b, "single-pass selectable PDF must be byte-deterministic");
    let pdf_mid = render_pdf(&build_scene(TextAnchor::Middle), &opts).expect("render middle");
    let pdf_end = render_pdf(&build_scene(TextAnchor::End), &opts).expect("render end");

    let first_tm_x = |pdf: &[u8]| -> f64 {
        inflate_stream(pdf).lines().find_map(|line| line.strip_suffix(" Tm")?.split_whitespace().nth(4)?.parse::<f64>().ok()).expect("first Tm x")
    };
    let x_start = first_tm_x(&pdf_start_a);
    let x_mid = first_tm_x(&pdf_mid);
    let x_end = first_tm_x(&pdf_end);
    assert!((x_start - 180.0).abs() < 1e-2, "Start anchor tx={x_start}");
    assert!(x_end < x_mid && x_mid < x_start, "expected End < Middle < Start: {x_end}, {x_mid}, {x_start}");
    assert!(((x_start - x_mid) - (x_mid - x_end)).abs() < 0.02, "Middle anchor must bisect Start..End: {x_start}, {x_mid}, {x_end}");

    let parsed_start = super::parse_pdf_strict(&pdf_start_a, &[b"%PDF-1.7\n"], true).expect("parse start pdf");
    let stream = String::from_utf8(parsed_start.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
    let decoded = parsed_start.decode_page_text(0);
    assert!(decoded.contains("A |"), "leading segment must remain selectable via Type0/ToUnicode:\n{decoded}");
    assert!(decoded.contains("end|"), "trailing segment must remain selectable via Type0/ToUnicode:\n{decoded}");
    assert!(!decoded.contains("hide"), "zero-alpha invisible span must not emit visible text:\n{decoded}");
    assert!(stream.contains(" m\n"), "combining cluster and underline must emit vector paths:\n{stream}");

    // The trailing `(end) Tj` Tm x must sit strictly to the right of `x_start` after both `x\u{0304}` and invisible `hide中`.
    let tm_xs: Vec<f64> = stream.lines().filter_map(|line| line.strip_suffix(" Tm")?.split_whitespace().nth(4)?.parse::<f64>().ok()).collect();
    assert!(tm_xs.len() >= 3, "expected separate Tm blocks before/after outlined & invisible segments: {tm_xs:?}");
    assert!(tm_xs.last().copied().unwrap_or(0.0) > x_start + 35.0, "cursor must advance past outlined + invisible spans: {tm_xs:?}");
}
