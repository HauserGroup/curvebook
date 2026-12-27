use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, SceneRasterImage, StrokePaint};
use curvebook_doc::{CropInsetsPt, ImageMimeKind};
use curvebook_palette::Rgba8;

use super::{MAX_PDF_OUTPUT_BYTES, PdfError, PdfExportOptions, PdfImageRegistry, render_pdf_page_refs_with_limits};

#[test]
fn aud11_06_raw_stream_budget_rejects_compression_bomb_before_flate() {
    let mut path = Path2D::new();
    path.commands.push(PathCmd::MoveTo(PointPt::new(10.0, 10.0)));
    for _ in 0..500 {
        path.commands.push(PathCmd::LineTo(PointPt::new(20.0, 20.0)));
    }
    let mut scene = ChartScene::new("pdf-bomb", "Bomb", 100.0, 100.0, None);
    scene.primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)), clip: None });
    // Even with Flate compression enabled (where 500 identical lines compress to < 100 bytes),
    // the incremental raw-stream budget (2048 bytes) must reject the scene before finishing.
    let opts = PdfExportOptions { compress_streams: true, ..PdfExportOptions::default() };
    let err = render_pdf_page_refs_with_limits(&[&scene], &opts, 2048, 32 * 1024 * 1024).expect_err("must reject over-raw-budget stream");
    assert!(matches!(err, PdfError::ResourceLimit { .. }));
}

#[test]
fn aud11_15_pdf_image_registry_verifies_byte_equality_on_hash_bucket_collision() {
    let img_a = SceneRasterImage {
        asset_id: String::new(),
        media_type: ImageMimeKind::Png,
        pixel_size: (2, 2),
        rgba: curvebook_doc::SharedVec::from_vec(vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255]),
        bounds_pt: RectPt::new(0.0, 0.0, 20.0, 20.0),
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: None,
        content_hash: Default::default(),
    };
    let img_b = SceneRasterImage {
        rgba: curvebook_doc::SharedVec::from_vec(vec![10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255]),
        ..img_a.clone()
    };
    let opts = PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() };
    let mut reg = PdfImageRegistry::default();
    let mut cum = 0usize;

    let idx_a = reg.register(&img_a, &opts, &mut cum, MAX_PDF_OUTPUT_BYTES).expect("register img_a");
    assert_eq!(idx_a, 0);
    // Inject an adversarial hash-bucket collision: place `idx_a` into `img_b`'s content_hash bucket.
    let colliding_key = (2u32, 2u32, img_b.content_hash());
    reg.buckets.entry(colliding_key).or_default().push(idx_a);

    // Byte-equality verification must reject `idx_a` and register `img_b` as a distinct entry.
    let idx_b = reg.register(&img_b, &opts, &mut cum, MAX_PDF_OUTPUT_BYTES).expect("register colliding img_b");
    assert_eq!(idx_b, 1, "hash-bucket collision with different pixels must not reuse img_a");
    assert_eq!(reg.entries.len(), 2);

    // Re-registering identical `img_b` bytes must deduplicate cleanly to `idx_b`.
    let img_b_dup = img_b.clone();
    let idx_b2 = reg.register(&img_b_dup, &opts, &mut cum, MAX_PDF_OUTPUT_BYTES).expect("register dup img_b");
    assert_eq!(idx_b2, idx_b);
    assert_eq!(reg.entries.len(), 2);
}

#[test]
fn pdf_path_group_deduplicates_clip_and_paint_and_resets_dash() {
    use curvebook_chart::FillPaint;
    use curvebook_palette::LineDashStyle;

    let clip = Some(RectPt::new(10.0, 10.0, 180.0, 180.0));
    let fill = Some(FillPaint::solid(Rgba8::rgba(20, 90, 200, 180)));
    let stroke = Some(StrokePaint::solid(Rgba8::rgb(10, 20, 30), 1.0));
    let dashed = Some(StrokePaint { dash: LineDashStyle::Dashed, ..StrokePaint::solid(Rgba8::rgb(10, 20, 30), 1.0) });

    let mut scene = ChartScene::new("pdf-state", "State", 200.0, 200.0, None);
    for i in 0..20 {
        let x = 20.0 + f64::from(i) * 5.0;
        scene.primitives.push(ScenePrimitive::Path { path: Path2D::rect(RectPt::new(x, 40.0, 3.0, 3.0)), fill, stroke, clip });
    }
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(20.0, 60.0), PointPt::new(100.0, 60.0)),
        fill: None,
        stroke: dashed,
        clip,
    });
    scene.primitives.push(ScenePrimitive::Path { path: Path2D::line(PointPt::new(20.0, 80.0), PointPt::new(100.0, 80.0)), fill: None, stroke, clip });

    let opts = PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() };
    let bytes = render_pdf_page_refs_with_limits(&[&scene], &opts, 2 * 1024 * 1024, MAX_PDF_OUTPUT_BYTES).expect("render pdf");
    let text = String::from_utf8_lossy(&bytes);
    assert_eq!(text.matches("re W n").count(), 1, "consecutive same-clip paths must share one clip group");
    assert_eq!(text.matches("/GSa180 gs").count(), 1, "identical alpha must be emitted once for the marker run");
    assert!(text.contains("[] 0 d\n"), "transition from dashed to solid stroke in same group must reset dash");
}

#[test]
fn outlined_pdf17_emits_actual_text_utf16be_and_pdf14_omits_it() {
    use curvebook_chart::{PositionedText, TextAnchor};
    use curvebook_text::RichText;

    use super::{PdfVersion, render_pdf};

    let label = "IC50 = 1.2 \u{03BC}M \u{2212} \u{03B1}";
    let mut scene = ChartScene::new("pdf-actual-text", "ActualText", 200.0, 80.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        anchor_pt: PointPt::new(20.0, 40.0),
        rich: RichText::plain(label),
        font_size_pt: 12.0,
        color: Rgba8::BLACK,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
    }));

    let mut expected_hex = String::from("<FEFF");
    for unit in label.encode_utf16() {
        use std::fmt::Write as _;
        let _ = write!(expected_hex, "{unit:04X}");
    }
    expected_hex.push('>');
    let expected_tag = format!("/Span << /ActualText {expected_hex} >> BDC\n");

    let opts17 = PdfExportOptions { outline_text: true, compress_streams: false, version: PdfVersion::Pdf17, ..PdfExportOptions::default() };
    let pdf17 = render_pdf(&scene, &opts17).expect("render outlined pdf 1.7");
    let text17 = String::from_utf8_lossy(&pdf17);
    assert!(text17.contains(&expected_tag), "PDF 1.7 outlined text must emit /ActualText UTF-16BE tag");
    assert!(text17.contains("EMC\n"), "PDF 1.7 outlined text must close /ActualText span with EMC");

    let opts14 = PdfExportOptions { outline_text: true, compress_streams: false, version: PdfVersion::Pdf14, ..PdfExportOptions::default() };
    let pdf14 = render_pdf(&scene, &opts14).expect("render outlined pdf 1.4");
    let text14 = String::from_utf8_lossy(&pdf14);
    assert!(!text14.contains("/ActualText"), "PDF 1.4 must not emit PDF 1.5+ /ActualText spans");
}

#[test]
fn check_finite_rect_rejects_non_finite_raster_bounds_even_when_fully_cropped() {
    use super::{check_finite_rect, render_pdf};

    check_finite_rect(RectPt::new(1.0, 2.0, 3.0, 4.0), "finite").expect("finite rect must succeed");

    let bad_rects = [
        RectPt { x: f64::NAN, y: 0.0, width: 20.0, height: 20.0 },
        RectPt { x: 0.0, y: f64::INFINITY, width: 20.0, height: 20.0 },
        RectPt { x: 0.0, y: 0.0, width: f64::NAN, height: 20.0 },
        RectPt { x: 0.0, y: 0.0, width: 20.0, height: f64::NEG_INFINITY },
    ];
    let opts = PdfExportOptions::default();

    for rect in bad_rects {
        let direct_err = check_finite_rect(rect, "test").expect_err("check_finite_rect must reject non-finite rect");
        assert!(matches!(direct_err, PdfError::InvalidScene { .. }));

        // Fully cropped raster image (crop.left_pt > width) returns early after check_finite_rect
        // unless check_finite_rect rejects the non-finite bounds first.
        let mut scene = ChartScene::new("pdf-nan-raster", "NaN Raster", 100.0, 100.0, None);
        scene.primitives.push(ScenePrimitive::RasterImage(SceneRasterImage {
            asset_id: String::from("img"),
            media_type: ImageMimeKind::Png,
            pixel_size: (1, 1),
            rgba: curvebook_doc::SharedVec::from_vec(vec![255, 0, 0, 255]),
            bounds_pt: rect,
            crop: CropInsetsPt { left_pt: 100.0, right_pt: 0.0, top_pt: 0.0, bottom_pt: 0.0 },
            rotation_deg: 0.0,
            clip: None,
            content_hash: Default::default(),
        }));
        let err = render_pdf(&scene, &opts).expect_err("fully cropped raster with non-finite bounds must fail");
        assert!(matches!(err, PdfError::InvalidScene { .. }), "expected InvalidScene for {rect:?}, got {err:?}");
    }
}

#[test]
fn raw_stream_budget_aborts_incrementally_before_later_primitives() {
    // First primitive exceeds the 256-byte raw-stream budget; trailing primitive has a NaN
    // coordinate that would return InvalidScene if StreamCtx::check_raw_stream_budget did not
    // abort incrementally after primitive 0.
    let mut big_path = Path2D::new();
    big_path.commands.push(PathCmd::MoveTo(PointPt::new(10.0, 10.0)));
    for i in 0..40u32 {
        big_path.commands.push(PathCmd::LineTo(PointPt::new(20.0 + f64::from(i), 20.0)));
    }
    let mut scene = ChartScene::new("pdf-inc-budget", "Inc Budget", 100.0, 100.0, None);
    scene.primitives.push(ScenePrimitive::Path { path: big_path, fill: None, stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)), clip: None });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(f64::NAN, 0.0), PointPt::new(10.0, 10.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });

    let opts = PdfExportOptions { compress_streams: true, ..PdfExportOptions::default() };
    let err =
        render_pdf_page_refs_with_limits(&[&scene], &opts, 256, MAX_PDF_OUTPUT_BYTES).expect_err("must abort incrementally on raw stream budget");
    assert!(matches!(err, PdfError::ResourceLimit { .. }), "expected ResourceLimit before trailing NaN path, got {err:?}");

    // Exact raw-stream boundary must succeed (projected == raw_stream_limit is allowed).
    let mut small = ChartScene::new("pdf-exact-budget", "Exact Budget", 100.0, 100.0, None);
    small.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(10.0, 10.0), PointPt::new(20.0, 20.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let uncompressed = render_pdf_page_refs_with_limits(
        &[&small],
        &PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() },
        MAX_PDF_OUTPUT_BYTES,
        MAX_PDF_OUTPUT_BYTES,
    )
    .expect("uncompressed render");
    let text = String::from_utf8_lossy(&uncompressed);
    let stream_start = text.find("stream\n").expect("stream start") + "stream\n".len();
    let exact_len = text.get(stream_start..).and_then(|rest| rest.find("\nendstream")).expect("stream end");
    render_pdf_page_refs_with_limits(&[&small], &opts, exact_len, MAX_PDF_OUTPUT_BYTES).expect("exact raw_stream_limit boundary must succeed");
}

#[test]
fn pdf_content_stream_trims_trailing_zeros_and_normalizes_negative_zero() {
    use curvebook_chart::{ChartScene, Path2D, PointPt, PositionedText, ScenePrimitive, StrokePaint, TextAnchor};
    use curvebook_palette::Rgba8;
    use curvebook_text::RichText;

    use crate::{PdfExportOptions, render_pdf};

    let mut scene = ChartScene::new("pdf-trim", "Compact Numbers", 200.0, 100.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(-0.0001, 25.5), PointPt::new(100.0, 50.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.5)),
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Trim"),
        anchor_pt: PointPt::new(10.0, 20.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let pdf = render_pdf(&scene, &PdfExportOptions { compress_streams: false, outline_text: false, ..PdfExportOptions::default() })
        .expect("render compact pdf");
    let raw = String::from_utf8_lossy(&pdf);
    assert!(raw.contains("0 74.5 m\n"), "expected trimmed coordinates with -0 normalized to 0:\n{raw}");
    assert!(raw.contains("100 50 l\n"), "expected integer coordinates without .000:\n{raw}");
    assert!(raw.contains("1.5 w "), "expected trimmed stroke width 1.5:\n{raw}");
    assert!(raw.contains("12 Tf\n"), "expected trimmed font size 12 Tf:\n{raw}");
    assert!(!raw.contains("-0 "), "must not emit negative zero in PDF stream:\n{raw}");
    assert!(!raw.contains(".000 m"), "must not emit trailing .000 on move coordinates:\n{raw}");
    assert!(!raw.contains("12.00 Tf"), "must not emit trailing .00 on integer font size:\n{raw}");
}

#[test]
fn selectable_pdf_honors_serif_and_mono_font_families_via_outlined_actual_text() {
    use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
    use curvebook_palette::Rgba8;
    use curvebook_text::{RichSpan, RichText};

    use crate::{PdfExportOptions, PdfVersion, render_pdf};

    let mut mono = RichSpan::plain("CODE");
    mono.font_family = Some(String::from("Courier New"));
    let mut serif = RichSpan::plain("SERIF");
    serif.font_family = Some(String::from("Times New Roman"));
    let mut scene = ChartScene::new("pdf-family", "Families", 200.0, 100.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::new(vec![mono, serif]),
        anchor_pt: PointPt::new(10.0, 40.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let pdf = render_pdf(
        &scene,
        &PdfExportOptions { version: PdfVersion::Pdf17, compress_streams: false, outline_text: false, ..PdfExportOptions::default() },
    )
    .expect("render family pdf");
    let raw = String::from_utf8_lossy(&pdf);
    assert!(raw.contains("/ActualText <FEFF0043004F00440045>"), "mono span must preserve ActualText:\n{raw}");
    assert!(raw.contains("/ActualText <FEFF00530045005200490046>"), "serif span must preserve ActualText:\n{raw}");
    assert!(!raw.contains(" Tj\n"), "non-sans family spans must not fall back to primary sans Tj:\n{raw}");
}

#[test]
fn multipage_pdf_downscales_selective_raster_layers_instead_of_erroring() {
    use curvebook_chart::{ChartScene, FillPaint, Path2D, RasterLayer, RectPt, ScenePrimitive};
    use curvebook_palette::Rgba8;

    use crate::{PdfExportOptions, render_pdf_pages};

    let mut small_pages = Vec::new();
    for p in 0..2_usize {
        let mut s = ChartScene::new(format!("sp-{p}"), format!("Small {p}"), 100.0, 100.0, Some(Rgba8::WHITE));
        let start = s.primitives.len();
        s.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(10.0, 10.0, 10.0, 10.0)),
            fill: Some(FillPaint::solid(Rgba8::BLACK)),
            stroke: None,
            clip: None,
        });
        let end = s.primitives.len();
        s.raster_layers.push(RasterLayer::new(format!("sl-{p}"), start, end, RectPt::new(0.0, 0.0, 40.0, 40.0), None, 72));
        small_pages.push(s);
    }
    let pdf = render_pdf_pages(&small_pages, &PdfExportOptions::default()).expect("multipage selective raster pdf");
    assert!(pdf.starts_with(b"%PDF-"));
}

#[test]
fn compute_subset_tag_is_deterministic_six_uppercase_ascii_letters() {
    use super::fonts::compute_subset_tag;

    let tag_a = compute_subset_tag("LiberationSans", &[0, 3, 17, 42]);
    let tag_b = compute_subset_tag("LiberationSans", &[0, 3, 17, 42]);
    let tag_diff_gids = compute_subset_tag("LiberationSans", &[0, 3, 17, 43]);
    let tag_diff_name = compute_subset_tag("LiberationSans-Bold", &[0, 3, 17, 42]);

    assert_eq!(tag_a, tag_b);
    assert_eq!(tag_a.len(), 6);
    assert!(tag_a.bytes().all(|b| b.is_ascii_uppercase()), "expected 6 uppercase ASCII letters, got {tag_a:?}");
    assert_ne!(tag_a, tag_diff_gids);
    assert_ne!(tag_a, tag_diff_name);
}

#[test]
fn subset_embedded_face_enforces_input_byte_and_glyph_budgets() {
    use super::fonts::{EmbeddedFaceUsage, EmbeddedTrueTypeFace, MAX_SUBSET_GLYPHS, MAX_SUBSET_INPUT_BYTES, subset_embedded_face};

    let minimal = curvebook_text::build_minimal_truetype_font();
    let Ok(dummy_info) = curvebook_text::parse_truetype_font_info(&minimal) else {
        return;
    };

    let oversized = vec![0u8; MAX_SUBSET_INPUT_BYTES + 1];
    let oversized_face = EmbeddedTrueTypeFace::stub_for_subset_test(&oversized, dummy_info.clone(), "Oversized-Regular");
    let usage = EmbeddedFaceUsage::default();
    assert!(matches!(subset_embedded_face(&oversized_face, &usage), Err(PdfError::ResourceLimit { .. })));

    let small = [0u8; 64];
    let small_face = EmbeddedTrueTypeFace::stub_for_subset_test(&small, dummy_info, "TooManyGlyphs-Regular");
    let mut big_usage = EmbeddedFaceUsage::default();
    for g in 1..=u16::try_from(MAX_SUBSET_GLYPHS).unwrap_or(u16::MAX) {
        let _ = big_usage.allocate(g, 500.0, "A");
    }
    assert!(matches!(subset_embedded_face(&small_face, &big_usage), Err(PdfError::ResourceLimit { .. })));
}

#[test]
fn exhausted_shaping_budget_falls_back_instead_of_truncating_text() {
    use super::fonts::EmbeddedTrueTypeFace;
    use super::text_shaping::shape_embedded_pdf_run;
    use curvebook_testkit::sfnt::{gsub_expansion_bomb_sfnt, kern_and_tnum_sfnt};

    let info = curvebook_text::parse_truetype_font_info(&curvebook_text::build_minimal_truetype_font()).expect("info");
    let (bomb, healthy) = (gsub_expansion_bomb_sfnt(), kern_and_tnum_sfnt());
    let face = EmbeddedTrueTypeFace::stub_for_subset_test(&healthy, info.clone(), "Healthy");
    assert_eq!(shape_embedded_pdf_run(&face, "AV", 10.0, false).expect("shaped").glyphs.len(), 2);
    // The font expands one letter into 100,000 glyphs, more than the shaper allows.
    let face = EmbeddedTrueTypeFace::stub_for_subset_test(&bomb, info, "Bomb");
    assert!(shape_embedded_pdf_run(&face, "AAA", 10.0, false).is_none());
}
