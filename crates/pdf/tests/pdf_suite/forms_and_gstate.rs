//! Integration tests for PDF graphics-state preservation across clean path <-> text/raster
//! transitions and PDF Form XObject (`/Subtype /Form`) deduplication for repeated markers.

use curvebook_chart::{
    ChartScene, FillPaint, LineCap, LineJoin, Path2D, PointPt, PositionedText, RasterLayer, RectPt, ScenePrimitive, SceneRasterImage, StrokePaint,
    TextAnchor, build_marker_path,
};
use curvebook_doc::{CropInsetsPt, ImageMimeKind, SharedVec};
use curvebook_palette::{LineDashStyle, MarkerShape, OKABE_ITO_BLUE, OKABE_ITO_ORANGE, OKABE_ITO_VERMILION, Rgba8};
use curvebook_pdf::{PdfExportOptions, PdfVersion, render_pdf, render_pdf_pages, render_pdf_with_typography};
use curvebook_text::{ExportTypography, RichText};

use super::parse_pdf_strict;

fn parse_bbox_from_dict(dict: &str) -> Option<[f64; 4]> {
    let (_, after) = dict.split_once("/BBox [")?;
    let (body, _) = after.split_once(']')?;
    let nums: Vec<f64> = body.split_whitespace().map(|tok| tok.parse::<f64>().ok()).collect::<Option<Vec<_>>>()?;
    if nums.len() != 4 {
        return None;
    }
    Some([nums[0], nums[1], nums[2], nums[3]])
}

fn tiny_raster(x: f64, y: f64) -> SceneRasterImage {
    SceneRasterImage {
        asset_id: String::from("patch"),
        media_type: ImageMimeKind::Png,
        pixel_size: (2, 2),
        rgba: SharedVec::from_vec(vec![20, 40, 60, 255, 80, 100, 120, 255, 140, 160, 180, 255, 200, 220, 240, 255]),
        bounds_pt: RectPt::new(x, y, 8.0, 8.0),
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: None,
        content_hash: Default::default(),
    }
}

#[test]
fn pdf_preserves_clean_path_gstate_across_text_and_raster_and_isolates_dirty_states() {
    // 1. Interleaved unclipped opaque solid butt-cap miter-join ticks + text labels + raster image:
    // stroke color (RG) and line width (w) must be emitted ONCE across all ticks.
    let mut clean_scene = ChartScene::new("pdf-gstate-clean", "Clean Interleave", 320.0, 140.0, None);
    let tick_stroke =
        StrokePaint { color: Rgba8::rgb(30, 40, 50), width_pt: 0.75, dash: LineDashStyle::Solid, cap: LineCap::Butt, join: LineJoin::Miter };
    for i in 0..8 {
        let x = 30.0 + f64::from(i) * 32.0;
        clean_scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(x, 90.0), PointPt::new(x, 95.0)),
            fill: None,
            stroke: Some(tick_stroke),
            clip: None,
        });
        clean_scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(format!("{i}")),
            anchor_pt: PointPt::new(x, 110.0),
            anchor: TextAnchor::Middle,
            font_size_pt: 9.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        if i == 3 {
            clean_scene.primitives.push(ScenePrimitive::RasterImage(tiny_raster(x + 4.0, 30.0)));
        }
    }

    let opts = PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() };
    let clean_pdf = render_pdf(&clean_scene, &opts).expect("render clean interleaved pdf");
    let clean_parsed = parse_pdf_strict(&clean_pdf, &[b"%PDF-1.7\n"], true).expect("parse clean pdf");
    let clean_stream = String::from_utf8(clean_parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");

    assert_eq!(clean_stream.matches(" RG ").count(), 1, "clean interleaved ticks must emit RG once:\n{clean_stream}");
    assert_eq!(clean_stream.matches("0.75 w").count(), 1, "clean interleaved ticks must emit stroke width once:\n{clean_stream}");
    assert_eq!(clean_stream.lines().filter(|l| *l == "q").count(), clean_stream.lines().filter(|l| *l == "Q").count(), "q/Q must stay balanced");
    assert!(clean_stream.contains("/Im0 Do"), "nested raster image must still be emitted");
    assert!(!String::from_utf8_lossy(&clean_pdf).contains("/Subtype /Form"), "2-command ticks must stay inline");

    // 2. Dirty path states before Text and RasterImage MUST close with `Q` before the nested item
    // so clip, alpha (/GSa, /GSs), dash, or round cap/join never leak into text or raster images.
    let dirty_cases = [
        ("clipped", None, Some(tick_stroke), Some(RectPt::new(10.0, 10.0, 200.0, 100.0))),
        ("translucent-fill", Some(FillPaint::solid(OKABE_ITO_BLUE.with_alpha(128))), None, None),
        ("translucent-stroke", None, Some(StrokePaint::solid(OKABE_ITO_VERMILION.with_alpha(160), 1.0)), None),
        ("dashed", None, Some(StrokePaint { dash: LineDashStyle::Dashed, ..tick_stroke }), None),
        ("round-cap", None, Some(StrokePaint { cap: LineCap::Round, ..tick_stroke }), None),
        ("round-join", None, Some(StrokePaint { join: LineJoin::Round, ..tick_stroke }), None),
    ];

    for (label, fill, stroke, clip) in dirty_cases {
        let mut s = ChartScene::new("pdf-gstate-dirty", label, 240.0, 120.0, None);
        s.primitives.push(ScenePrimitive::Path { path: Path2D::line(PointPt::new(20.0, 30.0), PointPt::new(120.0, 30.0)), fill, stroke, clip });
        s.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain("Label"),
            anchor_pt: PointPt::new(40.0, 60.0),
            anchor: TextAnchor::Start,
            font_size_pt: 10.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        s.primitives.push(ScenePrimitive::Path { path: Path2D::line(PointPt::new(20.0, 45.0), PointPt::new(120.0, 45.0)), fill, stroke, clip });
        s.primitives.push(ScenePrimitive::RasterImage(tiny_raster(140.0, 40.0)));

        let pdf = render_pdf(&s, &opts).expect("render dirty pdf");
        let parsed = parse_pdf_strict(&pdf, &[b"%PDF-1.7\n"], true).expect("parse dirty pdf");
        let stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 dirty stream");

        // Before `BT` (or before `/Im0 Do`), the dirty path group must have closed (`Q\n`) so
        // graphics-state depth is 0 right before the text/raster's own `q`.
        let (before_text, _) = stream.split_once("BT\n").expect("text block");
        let q_before_text = before_text.lines().filter(|l| *l == "q").count();
        let big_q_before_text = before_text.lines().filter(|l| *l == "Q").count();
        // Inside the text block's own `q` right before `BT`, depth must be exactly 1 (outer dirty group closed).
        assert_eq!(q_before_text.saturating_sub(big_q_before_text), 1, "dirty state `{label}` leaked across Text boundary:\n{stream}");

        let (before_img, _) = stream.split_once("/Im0 Do").expect("image Do");
        let q_before_img = before_img.lines().filter(|l| *l == "q").count();
        let big_q_before_img = before_img.lines().filter(|l| *l == "Q").count();
        // Inside the raster image's own `q` right before `/Im0 Do`, depth must be exactly 1.
        assert_eq!(q_before_img.saturating_sub(big_q_before_img), 1, "dirty state `{label}` leaked across RasterImage boundary:\n{stream}");
    }
}

#[test]
fn pdf_form_xobject_10k_scatter_deduplicates_deterministically_with_major_size_reduction() {
    let n = 10_000_usize;
    let plot_clip = Some(RectPt::new(40.0, 20.0, 420.0, 280.0));
    let fill = Some(FillPaint::solid(OKABE_ITO_BLUE));
    let stroke = Some(StrokePaint::solid(Rgba8::BLACK, 0.75));

    let mut repeated_scene = ChartScene::new("scatter-10k", "10k Scatter", 500.0, 340.0, Some(Rgba8::WHITE));
    // Baseline scene with slightly distinct radii (count=2 each, below promotion threshold 3)
    // so every circle emits inline for an exact apples-to-apples size comparison.
    let mut inline_baseline = ChartScene::new("scatter-10k-inline", "10k Inline", 500.0, 340.0, Some(Rgba8::WHITE));

    for i in 0..n {
        let x = 45.0 + ((i % 200) as f64) * 2.05 + ((i / 200) as f64) * 0.013;
        let y = 25.0 + ((i / 200) as f64) * 5.3;
        let pt = PointPt::new(x, y);
        repeated_scene.primitives.push(ScenePrimitive::Path { path: build_marker_path(pt, 3.0, MarkerShape::Circle), fill, stroke, clip: plot_clip });
        let unique_r = 2.0 + ((i / 2) as f64) * 0.002;
        inline_baseline.primitives.push(ScenePrimitive::Path {
            path: build_marker_path(pt, unique_r, MarkerShape::Circle),
            fill,
            stroke,
            clip: plot_clip,
        });
    }

    let comp_opts = PdfExportOptions { compress_streams: true, ..PdfExportOptions::default() };
    let raw_opts = PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() };

    let pdf_comp_a = render_pdf(&repeated_scene, &comp_opts).expect("render 10k compressed pdf");
    let pdf_comp_b = render_pdf(&repeated_scene, &comp_opts).expect("repeat 10k compressed pdf");
    assert_eq!(pdf_comp_a, pdf_comp_b, "10k scatter PDF export must be byte-for-byte deterministic");

    let pdf_raw = render_pdf(&repeated_scene, &raw_opts).expect("render 10k uncompressed pdf");
    let baseline_comp = render_pdf(&inline_baseline, &comp_opts).expect("render baseline compressed pdf");
    let baseline_raw = render_pdf(&inline_baseline, &raw_opts).expect("render baseline uncompressed pdf");

    let parsed = parse_pdf_strict(&pdf_comp_a, &[b"%PDF-1.7\n"], true).expect("strict parse 10k PDF");
    let page_stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 page stream");
    assert_eq!(page_stream.matches("/M0 Do Q").count(), n, "expected all {n} markers stamped via /M0 Do");
    assert_eq!(page_stream.matches("re W n").count(), 1, "all clipped markers must share one clip group");

    let form_streams: Vec<&(usize, String, Vec<u8>)> = parsed.streams.iter().filter(|(_, dict, _)| dict.contains("/Subtype /Form")).collect();
    assert_eq!(form_streams.len(), 1, "expected exactly 1 deduplicated Form XObject for 10k identical circles");
    let (form_id, form_dict, form_body) = form_streams[0];
    assert!(form_dict.contains("/Type /XObject /Subtype /Form /FormType 1"), "bad Form XObject dict: {form_dict}");
    assert!(form_dict.contains("/Matrix [1 0 0 1 0 0]"), "missing identity /Matrix: {form_dict}");
    assert!(form_dict.contains("/Resources << >>"), "missing /Resources: {form_dict}");
    let bbox = parse_bbox_from_dict(form_dict).expect("valid /BBox array");
    // Circle of radius 3.0 starting at (cx + r, cy) spans local x in [-6, 0], y in [-3, 3],
    // padded by 2.0 * 0.75 + 0.5 = 2.0 on every side -> [-8, -5, 2, 5].
    assert!(bbox[0] <= -7.9 && bbox[1] <= -4.9 && bbox[2] >= 1.9 && bbox[3] >= 4.9, "Form /BBox too tight for stroke+miter: {bbox:?}");

    let form_stream_str = String::from_utf8(form_body.clone()).expect("UTF-8 form stream");
    assert!(form_stream_str.starts_with("0 0 m\n") && form_stream_str.ends_with("\nB\n"), "unexpected form stream:\n{form_stream_str}");

    let page_dict = parsed
        .objects
        .values()
        .find_map(|b| {
            let s = String::from_utf8_lossy(b);
            (s.contains("/Type /Page ") && !s.contains("/Type /Pages")).then(|| s.into_owned())
        })
        .expect("page dict");
    assert!(page_dict.contains(&format!("/XObject << /M0 {form_id} 0 R >>")), "Page /XObject missing /M0 ref:\n{page_dict}");

    let raw_ratio = (baseline_raw.len() as f64) / (pdf_raw.len() as f64);
    let comp_ratio = (baseline_comp.len() as f64) / (pdf_comp_a.len() as f64);
    assert!(
        raw_ratio >= 4.5,
        "expected >= 4.5x uncompressed size reduction on 10k scatter (baseline={}B, forms={}B, ratio={raw_ratio:.2}x)",
        baseline_raw.len(),
        pdf_raw.len()
    );
    assert!(
        comp_ratio >= 3.0,
        "expected >= 3.0x compressed size reduction on 10k scatter (baseline={}B, forms={}B, ratio={comp_ratio:.2}x)",
        baseline_comp.len(),
        pdf_comp_a.len()
    );
}

#[test]
fn pdf_form_xobject_reuses_across_colors_stroke_widths_and_pages_and_pads_bbox_for_max_miter() {
    let mut page1 = ChartScene::new("multi-style-p1", "Page 1", 320.0, 220.0, None);
    let styles = [(OKABE_ITO_BLUE, 0.5_f64), (OKABE_ITO_VERMILION, 1.5_f64), (OKABE_ITO_ORANGE, 3.25_f64), (Rgba8::rgb(40, 120, 60), 1.0_f64)];
    for (idx, &(color, sw)) in styles.iter().enumerate() {
        let pt = PointPt::new(40.0 + (idx as f64) * 55.0, 80.0);
        page1.primitives.push(ScenePrimitive::Path {
            path: build_marker_path(pt, 4.0, MarkerShape::TriangleUp),
            fill: Some(FillPaint::solid(color)),
            stroke: Some(StrokePaint { join: LineJoin::Miter, ..StrokePaint::solid(Rgba8::BLACK, sw) }),
            clip: None,
        });
        // Fill-only stars on page 1 to verify fill-only /BBox padding (= 0.5pt).
        page1.primitives.push(ScenePrimitive::Path {
            path: build_marker_path(PointPt::new(40.0 + (idx as f64) * 55.0, 150.0), 4.0, MarkerShape::Star),
            fill: Some(FillPaint::solid(color)),
            stroke: None,
            clip: None,
        });
    }

    // Page 2 reuses the exact same TriangleUp geometry with a wider 4.0pt stroke.
    let mut page2 = ChartScene::new("multi-style-p2", "Page 2", 320.0, 220.0, None);
    page2.primitives.push(ScenePrimitive::Path {
        path: build_marker_path(PointPt::new(100.0, 100.0), 4.0, MarkerShape::TriangleUp),
        fill: Some(FillPaint::solid(OKABE_ITO_BLUE)),
        stroke: Some(StrokePaint { join: LineJoin::Miter, ..StrokePaint::solid(Rgba8::BLACK, 4.0) }),
        clip: None,
    });

    let opts = PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() };
    let pdf = render_pdf_pages(&[page1, page2], &opts).expect("render multipage multi-style pdf");
    let parsed = parse_pdf_strict(&pdf, &[b"%PDF-1.7\n"], true).expect("parse multipage pdf");

    let form_streams: Vec<&(usize, String, Vec<u8>)> = parsed.streams.iter().filter(|(_, dict, _)| dict.contains("/Subtype /Form")).collect();
    assert_eq!(form_streams.len(), 2, "expected exactly 2 Form XObjects (1 TriangleUp B, 1 Star f)");

    // Form 0: stroked TriangleUp — max stroke width across pages is 4.0pt -> pad = 2*4.0 + 0.5 = 8.5pt.
    // Local TriangleUp starts at top vertex (0, 0), so local max_y == 0.0 -> padded ury must be 8.5!
    let tri_bbox = parse_bbox_from_dict(&form_streams[0].1).expect("triangle /BBox");
    assert!((tri_bbox[3] - 8.5).abs() < 0.01, "triangle /BBox top must pad by 2*4.0 + 0.5 = 8.5pt, got {tri_bbox:?}");

    // Form 1: fill-only Star — stroke width is 0 -> pad = 0.5pt; local top vertex is at (0, 0) -> ury = 0.5!
    let star_bbox = parse_bbox_from_dict(&form_streams[1].1).expect("star /BBox");
    assert!((star_bbox[3] - 0.5).abs() < 0.01, "fill-only star /BBox top must pad by 0.5pt, got {star_bbox:?}");

    // Page 2 must reference /M0 (shared with page 1) and NOT /M1 (unused on page 2).
    let page_streams = parsed.page_content_streams();
    let p1_stream = String::from_utf8(page_streams[0].2.clone()).expect("p1");
    let p2_stream = String::from_utf8(page_streams[1].2.clone()).expect("p2");
    assert_eq!(p1_stream.matches("/M0 Do Q").count(), 4);
    assert_eq!(p1_stream.matches("/M1 Do Q").count(), 4);
    assert_eq!(p2_stream.matches("/M0 Do Q").count(), 1);
    assert!(!p2_stream.contains("/M1 Do"));
    assert!(p2_stream.contains("4 w"), "page 2 must emit its own 4pt stroke width before /M0 Do");
}

#[test]
fn pdf_preserves_legacy_core14_layout_on_non_marker_scenes_and_skips_rasterized_layers() {
    // 1. Legacy Core-14 layout: non-marker scene keeps objects 1..=8 identical (1 Catalog, 2 Pages,
    // 3..=7 Standard-14, 8 Info, 9 Contents, 10 Page).
    let mut non_marker = ChartScene::new("legacy-core14", "Legacy Core14", 240.0, 160.0, None);
    for i in 0..10 {
        let x = 20.0 + f64::from(i) * 18.0;
        non_marker.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(x, 120.0), PointPt::new(x, 126.0)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: None,
        });
    }
    non_marker.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Core-14 Axis"),
        anchor_pt: PointPt::new(120.0, 142.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let core14_typo = ExportTypography::from_export_faces(&[]);
    let opts = PdfExportOptions { version: PdfVersion::Pdf14, compress_streams: false, ..PdfExportOptions::default() };
    let pdf = render_pdf_with_typography(&non_marker, &opts, &core14_typo, None).expect("render core14 non-marker");
    let parsed = parse_pdf_strict(&pdf, &[b"%PDF-1.4\n"], false).expect("parse core14");
    assert!(!String::from_utf8_lossy(&pdf).contains("/Subtype /Form"));
    assert_eq!(parsed.objects.len(), 10, "non-marker Core-14 PDF must have exact 10 objects");
    assert!(parsed.trailer.contains("/Root 1 0 R /Info 8 0 R"));
    assert!(String::from_utf8_lossy(parsed.objects.get(&3).expect("obj 3")).contains("/BaseFont /Helvetica"));
    assert!(String::from_utf8_lossy(parsed.objects.get(&7).expect("obj 7")).contains("/BaseFont /Helvetica-BoldOblique"));

    // 2. Selective raster layer covering repeated markers must NOT promote unused Form XObjects.
    let mut raster_scene = ChartScene::new("raster-markers", "Rasterized Markers", 200.0, 150.0, None);
    let start = raster_scene.primitives.len();
    for i in 0..12 {
        raster_scene.primitives.push(ScenePrimitive::Path {
            path: build_marker_path(PointPt::new(20.0 + f64::from(i) * 12.0, 75.0), 3.0, MarkerShape::Circle),
            fill: Some(FillPaint::solid(OKABE_ITO_BLUE)),
            stroke: None,
            clip: None,
        });
    }
    let end = raster_scene.primitives.len();
    raster_scene.raster_layers.push(RasterLayer::new("pts", start, end, RectPt::new(10.0, 60.0, 180.0, 30.0), None, 72));

    let raster_pdf = render_pdf(&raster_scene, &PdfExportOptions::default()).expect("render selective raster pdf");
    let raster_parsed = parse_pdf_strict(&raster_pdf, &[b"%PDF-1.7\n"], true).expect("parse selective raster pdf");
    assert!(
        !raster_parsed.streams.iter().any(|(_, dict, _)| dict.contains("/Subtype /Form")),
        "markers inside selectively rasterized layer must not emit unused Form XObjects"
    );
    assert!(raster_parsed.streams.iter().any(|(_, dict, _)| dict.contains("/Subtype /Image")), "selective raster layer must emit Image XObject");
}
