//! Raster anti-aliasing, text alignment, and EMF vector path fidelity tests.

use super::emf_and_budget::{parse_and_validate_emf, read_i32_le, read_u32_le};
use curvebook_chart::{ChartScene, FillPaint, FillRule, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor};
use curvebook_palette::Rgba8;
use curvebook_render::{
    MAX_CAPPED_RASTER_DIM_PX, MAX_EMF_PRIMITIVES, MAX_RASTER_PIXELS, RasterImage, RenderError, RenderTargetSpec, encode_emf, encode_raster_emf,
    render_scene,
};
use curvebook_text::{RichSpan, RichText, SpanWeight};

fn ellipse_path(cx: f64, cy: f64, rx: f64, ry: f64) -> Path2D {
    let k = 0.552_284_749_830_793_6;
    Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(cx + rx, cy)),
            PathCmd::CubicTo { c1: PointPt::new(cx + rx, cy + k * ry), c2: PointPt::new(cx + k * rx, cy + ry), to: PointPt::new(cx, cy + ry) },
            PathCmd::CubicTo { c1: PointPt::new(cx - k * rx, cy + ry), c2: PointPt::new(cx - rx, cy + k * ry), to: PointPt::new(cx - rx, cy) },
            PathCmd::CubicTo { c1: PointPt::new(cx - rx, cy - k * ry), c2: PointPt::new(cx - k * rx, cy - ry), to: PointPt::new(cx, cy - ry) },
            PathCmd::CubicTo { c1: PointPt::new(cx + k * rx, cy - ry), c2: PointPt::new(cx + rx, cy - k * ry), to: PointPt::new(cx + rx, cy) },
            PathCmd::Close,
        ],
    }
}

fn dark_pixel_bbox_size(img: &RasterImage) -> (u32, u32) {
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (img.width_px, 0u32, img.height_px, 0u32);
    for y in 0..img.height_px {
        for x in 0..img.width_px {
            let idx = ((y * img.width_px + x) * 4) as usize;
            if img.rgba.get(idx).is_some_and(|&r| r < 200) {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    (max_x.saturating_sub(min_x), max_y.saturating_sub(min_y))
}

#[test]
fn sec10_03_from_scene_capped_preserves_aspect_ratio_and_effective_dpi() {
    // Wide panoramic scene exceeds MAX_CAPPED_RASTER_DIM_PX on width; height and dpi must scale uniformly.
    let wide_scene = ChartScene::new("wide", "Wide", 2000.0, 200.0, None);
    let wide = RenderTargetSpec::from_scene_capped(&wide_scene, None, None, 600);
    assert_eq!(wide.width_px, MAX_CAPPED_RASTER_DIM_PX);
    assert_eq!(wide.height_px, 819);
    let wide_ratio = f64::from(wide.width_px) / f64::from(wide.height_px);
    assert!((wide_ratio - 10.0).abs() < 0.05, "aspect ratio distorted: {wide_ratio}");
    let expected_wide_dpi = ((f64::from(wide.width_px) * 72.0) / 2000.0).round() as u16;
    assert_eq!(wide.dpi, expected_wide_dpi);

    // Tall skinny scene exceeds MAX_CAPPED_RASTER_DIM_PX on height.
    let tall_scene = ChartScene::new("tall", "Tall", 100.0, 3000.0, None);
    let tall = RenderTargetSpec::from_scene_capped(&tall_scene, None, None, 600);
    assert_eq!(tall.height_px, MAX_CAPPED_RASTER_DIM_PX);
    assert_eq!(tall.width_px, 273);
    let expected_tall_dpi = ((f64::from(tall.height_px) * 72.0) / 3000.0).round() as u16;
    assert_eq!(tall.dpi, expected_tall_dpi);

    // Extreme aspect ratio does not panic on clamp bounds and remains proportional.
    let strip_scene = ChartScene::new("strip", "Strip", 2000.0, 10.0, None);
    let strip = RenderTargetSpec::from_scene_capped(&strip_scene, None, None, 600);
    assert_eq!(strip.width_px, MAX_CAPPED_RASTER_DIM_PX);
    assert_eq!(strip.height_px, 41);

    // Square scene obeys pixel area cap while remaining 1:1.
    let sq_scene = ChartScene::new("sq", "Square", 3000.0, 3000.0, None);
    let square = RenderTargetSpec::from_scene_capped(&sq_scene, None, None, 600);
    assert!(u64::from(square.width_px) * u64::from(square.height_px) <= MAX_RASTER_PIXELS);
    assert_eq!(square.width_px, square.height_px);

    // Single-axis overrides maintain uniform scaling and compute effective DPI accurately.
    let rect_scene = ChartScene::new("rect", "Rect", 400.0, 200.0, None);
    let ov_w = RenderTargetSpec::from_scene_capped(&rect_scene, Some(1200), None, 300);
    assert_eq!((ov_w.width_px, ov_w.height_px), (1200, 600));
    assert_eq!(ov_w.dpi, 216);

    let ov_h = RenderTargetSpec::from_scene_capped(&rect_scene, None, Some(500), 300);
    assert_eq!((ov_h.width_px, ov_h.height_px), (1000, 500));
    assert_eq!(ov_h.dpi, 180);
}

#[test]
fn sec10_06_emf_rejects_zero_dpi_enforces_primitive_budget_and_reorders_rtl_spans() {
    // 1. Zero DPI rejected with InvalidTarget.
    let img = RasterImage { width_px: 2, height_px: 2, dpi: 0, rgba: vec![255; 16] };
    assert!(matches!(encode_raster_emf(&img), Err(RenderError::InvalidTarget { .. })));

    // 2. Primitive budget enforced before unbounded allocation/encoding.
    let mut giant = ChartScene::new("emf-budget", "Giant", 100.0, 100.0, None);
    let tiny_line = ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(1.0, 1.0), PointPt::new(2.0, 2.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    };
    giant.primitives = vec![tiny_line; MAX_EMF_PRIMITIVES + 1];
    assert!(matches!(encode_emf(&giant), Err(RenderError::EncodingFailed { .. })));

    // 3. Multi-span BiDi RTL reordering in EMF emits visual LTR order (`2026` before `שלום`).
    let mut rtl_scene = ChartScene::new("emf-rtl", "RTL MultiSpan", 300.0, 120.0, Some(Rgba8::WHITE));
    rtl_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::new(vec![RichSpan { weight: SpanWeight::Bold, ..RichSpan::plain("שלום") }, RichSpan::plain(" 2026")]),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let emf = encode_emf(&rtl_scene).expect("encode rtl emf");
    let texts = parse_and_validate_emf(&emf).decoded_texts;
    let joined = texts.join("|");
    let pos_digits = joined.find("2026").expect("missing digits in EMF output");
    // Reordering reverses Hebrew characters into visual LTR order ("םולש") after "2026 ".
    let pos_hebrew = joined.find("םולש").expect("missing visual Hebrew run in EMF output");
    assert!(pos_digits < pos_hebrew, "expected visual digits before visual Hebrew in EMF, got `{joined}`");
}

#[test]
fn sec10_08_stroked_near_circle_ellipse_preserves_anisotropy() {
    let mut scene = ChartScene::new("ellipse", "Near Circle", 200.0, 200.0, Some(Rgba8::WHITE));
    // 4% eccentricity (previously collapsed into an isotropic circle).
    scene.primitives.push(ScenePrimitive::Path {
        path: ellipse_path(100.0, 100.0, 80.0, 76.8),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 2.0)),
        clip: None,
    });

    // At 288 DPI (4x pt->px), diameter difference is 2 * (80 - 76.8) * 4 = 25.6 px.
    let spec = RenderTargetSpec::from_scene_dpi(&scene, 288).expect("spec");
    let img = render_scene(&scene, spec).expect("render near-circle ellipse");
    let (bbox_w, bbox_h) = dark_pixel_bbox_size(&img);
    assert!(bbox_w > bbox_h + 15, "4%-eccentric stroked ellipse must not flatten into a circle: bbox_w={bbox_w}, bbox_h={bbox_h}");

    // Exact circle (rx == ry) still renders symmetrically.
    let mut circle_scene = ChartScene::new("circle", "Exact Circle", 200.0, 200.0, Some(Rgba8::WHITE));
    circle_scene.primitives.push(ScenePrimitive::Path {
        path: ellipse_path(100.0, 100.0, 80.0, 80.0),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 2.0)),
        clip: Some(RectPt::new(0.0, 0.0, 200.0, 200.0)),
    });
    let circle_img = render_scene(&circle_scene, spec).expect("render circle");
    let (cw, ch) = dark_pixel_bbox_size(&circle_img);
    assert!(cw.abs_diff(ch) <= 2);
}

fn dark_pixel_row_bounds(img: &RasterImage, y_min: u32, y_max: u32) -> Option<(u32, u32)> {
    let mut min_x = u32::MAX;
    let mut max_x = 0u32;
    let mut any = false;
    for y in y_min..y_max.min(img.height_px) {
        for x in 0..img.width_px {
            let idx = ((y * img.width_px + x) * 4) as usize;
            if img.rgba.get(idx).is_some_and(|&r| r < 200) {
                any = true;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
            }
        }
    }
    any.then_some((min_x, max_x))
}

#[test]
fn r1_s09_06_rasterizer_multiline_middle_anchor_centers_each_line_independently() {
    let mut single_line = ChartScene::new("g", "Single", 240.0, 120.0, Some(Rgba8::WHITE));
    single_line.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("MMMM"),
        anchor_pt: PointPt::new(120.0, 40.0),
        font_size_pt: 16.0,
        anchor: TextAnchor::Middle,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let mut multi_line = ChartScene::new("g", "Multi", 240.0, 120.0, Some(Rgba8::WHITE));
    multi_line.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("MMMM\nIIIIII"),
        anchor_pt: PointPt::new(120.0, 40.0),
        font_size_pt: 16.0,
        anchor: TextAnchor::Middle,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let spec = RenderTargetSpec { width_px: 240, height_px: 120, dpi: 72 };
    let img_single = render_scene(&single_line, spec).expect("raster single");
    let img_multi = render_scene(&multi_line, spec).expect("raster multi");

    let line0_single = dark_pixel_row_bounds(&img_single, 20, 45).expect("single ink");
    let line0_multi = dark_pixel_row_bounds(&img_multi, 20, 45).expect("line 0 ink");
    let line1_multi = dark_pixel_row_bounds(&img_multi, 45, 70).expect("line 1 ink");

    // Line 0 of multiline must match single-line centered bounds identically (no summed multi-line advance).
    assert_eq!(line0_multi, line0_single);
    let line1_mid = (line1_multi.0 + line1_multi.1) as f64 * 0.5;
    assert!((line1_mid - 120.0).abs() <= 2.5, "second line must center near x=120, got {line1_mid}");
}

#[test]
fn r1_s09_08_rasterizer_renders_rtl_text_in_visual_bidi_order() {
    let mut logical_scene = ChartScene::new("g", "RasterBiDi", 240.0, 80.0, Some(Rgba8::WHITE));
    logical_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("שלום 2026"),
        anchor_pt: PointPt::new(20.0, 50.0),
        font_size_pt: 16.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let mut digits_scene = ChartScene::new("g", "RasterDigits", 240.0, 80.0, Some(Rgba8::WHITE));
    digits_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("2026"),
        anchor_pt: PointPt::new(20.0, 50.0),
        font_size_pt: 16.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    // Logical "שלום 2026" must place visual "2026" in the leftmost glyph slots starting at x=20,
    // with Hebrew glyphs drawn to the right of "2026".
    let spec = RenderTargetSpec { width_px: 240, height_px: 80, dpi: 72 };
    let img_logical = render_scene(&logical_scene, spec).expect("raster logical");
    let img_digits = render_scene(&digits_scene, spec).expect("raster digits");
    let (_, digits_max_x) = dark_pixel_row_bounds(&img_digits, 20, 70).expect("digits ink");

    for y in 0..80 {
        for x in 0..=digits_max_x {
            let idx = ((y * 240 + x) * 4) as usize;
            assert_eq!(img_logical.rgba[idx], img_digits.rgba[idx], "mismatch at ({x}, {y}) inside visual '2026' prefix");
        }
    }
    let after_digits = dark_pixel_row_bounds(&img_logical, 20, 70).expect("logical ink");
    assert!(after_digits.1 > digits_max_x + 10, "Hebrew glyphs must render to the right of '2026'");
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

const EMR_POLYBEZIER: u32 = 2;
const EMR_POLYBEZIERTO: u32 = 5;
const EMR_SETPOLYFILLMODE: u32 = 19;
const EMR_MOVETOEX: u32 = 27;
const EMR_SAVEDC: u32 = 33;
const EMR_RESTOREDC: u32 = 34;
const EMR_LINETO: u32 = 54;
const EMR_BEGINPATH: u32 = 59;
const EMR_ENDPATH: u32 = 60;
const EMR_CLOSEFIGURE: u32 = 61;
const EMR_FILLPATH: u32 = 62;
const EMR_STROKEANDFILLPATH: u32 = 63;
const EMR_EXTTEXTOUTW: u32 = 84;
const POLYFILL_ALTERNATE: u32 = 1;
const POLYFILL_WINDING: u32 = 2;

fn collect_records(emf: &[u8]) -> Vec<(u32, usize)> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 8 <= emf.len() {
        let i_type = read_u32_le(emf, off);
        let n_size = read_u32_le(emf, off + 4) as usize;
        assert!(n_size >= 8 && off + n_size <= emf.len());
        out.push((i_type, off));
        off += n_size;
    }
    assert_eq!(off, emf.len());
    out
}

#[test]
fn r2_s09_01_emf_path_uses_polybezier_to_and_skips_move_only_paths() -> TestResult {
    // Move-only paths (`MoveTo` alone or `MoveTo` + `Close`) must emit zero `EMR_BEGINPATH`/`EMR_MOVETOEX`.
    let mut move_only_scene = ChartScene::new("emf-move", "Move Only", 200.0, 150.0, None);
    let mut p_move = Path2D::new();
    p_move.commands.push(PathCmd::MoveTo(PointPt::new(20.0, 20.0)));
    move_only_scene.primitives.push(ScenePrimitive::Path {
        path: p_move,
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let mut p_close = Path2D::new();
    p_close.commands.push(PathCmd::MoveTo(PointPt::new(40.0, 40.0)));
    p_close.commands.push(PathCmd::Close);
    move_only_scene.primitives.push(ScenePrimitive::Path {
        path: p_close,
        fill: Some(FillPaint::solid(Rgba8::BLACK)),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let move_emf = encode_emf(&move_only_scene)?;
    let move_recs = collect_records(&move_emf);
    assert!(!move_recs.iter().any(|&(t, _)| t == EMR_BEGINPATH), "move-only path must not emit EMR_BEGINPATH");
    assert!(!move_recs.iter().any(|&(t, _)| t == EMR_MOVETOEX), "move-only path must not emit EMR_MOVETOEX");
    assert!(!move_recs.iter().any(|&(t, _)| t == EMR_ENDPATH), "move-only path must not emit EMR_ENDPATH");

    // Drawable Bezier + Line path must use `EMR_POLYBEZIERTO` (5) with multiples of 3 points
    // and never `EMR_POLYBEZIER` (2) inside BeginPath..EndPath, nor inject redundant `EMR_MOVETOEX` before LineTo.
    let mut curve_scene = ChartScene::new("emf-curve", "Curve Path", 240.0, 180.0, None);
    let mut curve = Path2D::new();
    curve.commands.push(PathCmd::MoveTo(PointPt::new(30.0, 120.0)));
    curve.commands.push(PathCmd::CubicTo { c1: PointPt::new(60.0, 60.0), c2: PointPt::new(110.0, 40.0), to: PointPt::new(150.0, 80.0) });
    curve.commands.push(PathCmd::LineTo(PointPt::new(180.0, 130.0)));
    curve.commands.push(PathCmd::QuadTo { control: PointPt::new(100.0, 150.0), to: PointPt::new(30.0, 140.0) });
    curve.commands.push(PathCmd::Close);
    curve_scene.primitives.push(ScenePrimitive::Path {
        path: curve,
        fill: Some(FillPaint::solid(Rgba8::rgb(80, 140, 200))),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let curve_emf = encode_emf(&curve_scene)?;
    let curve_recs = collect_records(&curve_emf);

    let begin_idx = curve_recs.iter().position(|&(t, _)| t == EMR_BEGINPATH).ok_or("missing EMR_BEGINPATH")?;
    let end_idx = curve_recs.iter().position(|&(t, _)| t == EMR_ENDPATH).ok_or("missing EMR_ENDPATH")?;
    let path_seq: Vec<u32> = curve_recs[begin_idx..=end_idx].iter().map(|&(t, _)| t).collect();
    assert_eq!(
        path_seq,
        vec![EMR_BEGINPATH, EMR_MOVETOEX, EMR_POLYBEZIERTO, EMR_LINETO, EMR_POLYBEZIERTO, EMR_CLOSEFIGURE, EMR_ENDPATH],
        "unexpected GDI path sequence: {path_seq:?}"
    );
    assert!(!path_seq.contains(&EMR_POLYBEZIER), "EMR_POLYBEZIER (2) must not appear inside path");
    for &(t, off) in &curve_recs[begin_idx..=end_idx] {
        if t == EMR_POLYBEZIERTO {
            let cptl = read_u32_le(&curve_emf, off + 24);
            assert!(cptl >= 3 && cptl.is_multiple_of(3), "invalid EMR_POLYBEZIERTO count {cptl}");
        }
    }
    Ok(())
}

#[test]
fn r2_s09_02_emf_rotated_text_bounds_and_multiline_newlines() -> TestResult {
    let mut scene = ChartScene::new("emf-text", "Rotated and Multiline", 320.0, 240.0, None);
    // Vertical Y-axis title (-90 deg) near x = 28 pt, middle anchored at y = 120 pt, 12 pt font.
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Vertical Title"),
        anchor_pt: PointPt::new(28.0, 120.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 12.0,
        rotation_deg: -90.0,
        color: Rgba8::BLACK,
    }));
    // Multi-line label with `\n` must split across two EMR_EXTTEXTOUTW records cleanly.
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Line Alpha\nLine Beta"),
        anchor_pt: PointPt::new(160.0, 100.0),
        anchor: TextAnchor::Start,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let emf = encode_emf(&scene)?;
    let recs = collect_records(&emf);

    let mut text_recs: Vec<(String, [i32; 4], i32, i32)> = Vec::new();
    for &(t, off) in &recs {
        if t == EMR_EXTTEXTOUTW {
            let n_size = read_u32_le(&emf, off + 4) as usize;
            let rec = &emf[off..off + n_size];
            let bounds = [read_i32_le(rec, 8), read_i32_le(rec, 12), read_i32_le(rec, 16), read_i32_le(rec, 20)];
            let ref_x = read_i32_le(rec, 36);
            let ref_y = read_i32_le(rec, 40);
            let n_chars = read_u32_le(rec, 44) as usize;
            let off_str = read_u32_le(rec, 48) as usize;
            let units: Vec<u16> = rec[off_str..off_str + n_chars * 2].as_chunks::<2>().0.iter().map(|&p| u16::from_le_bytes(p)).collect();
            let text = String::from_utf16(&units)?;
            text_recs.push((text, bounds, ref_x, ref_y));
        }
    }

    assert_eq!(text_recs.len(), 3, "expected 1 rotated + 2 split multi-line records: {text_recs:?}");
    let (rot_text, rot_bounds, _, _) = &text_recs[0];
    assert_eq!(rot_text, "Vertical Title");
    let width_dev = rot_bounds[2] - rot_bounds[0];
    let height_dev = rot_bounds[3] - rot_bounds[1];
    assert!(width_dev >= 15, "rotated text bounds must span font height horizontally, got bounds={rot_bounds:?}");
    assert!(height_dev >= 40, "rotated text bounds must span text advance vertically, got bounds={rot_bounds:?}");

    assert_eq!(text_recs[1].0, "Line Alpha");
    assert_eq!(text_recs[2].0, "Line Beta");
    for (txt, _, _, _) in &text_recs {
        assert!(!txt.contains('\n') && !txt.contains('\r'), "EMR_EXTTEXTOUTW must never emit raw newline in `{txt:?}`");
    }
    assert!(text_recs[2].3 > text_recs[1].3, "second line baseline Y ({}) must advance below first ({})", text_recs[2].3, text_recs[1].3);
    Ok(())
}

#[test]
fn emf_toggles_polyfill_mode_lazily_for_even_odd_and_respects_savedc_clips() -> TestResult {
    let mut hole_path = Path2D::new();
    for (x0, y0, x1, y1) in [(10.0, 10.0, 90.0, 90.0), (30.0, 30.0, 70.0, 70.0)] {
        hole_path.commands.push(PathCmd::MoveTo(PointPt::new(x0, y0)));
        hole_path.commands.push(PathCmd::LineTo(PointPt::new(x1, y0)));
        hole_path.commands.push(PathCmd::LineTo(PointPt::new(x1, y1)));
        hole_path.commands.push(PathCmd::LineTo(PointPt::new(x0, y1)));
        hole_path.commands.push(PathCmd::Close);
    }

    let ink = Rgba8::rgb(24, 92, 168);

    // 1. Sanity-check rasterizer parity on the same compound-hole path: EvenOdd leaves center unpainted, NonZero fills it.
    let spec = RenderTargetSpec { width_px: 100, height_px: 100, dpi: 72 };
    let mut raster_eo = ChartScene::new("r-eo", "EO", 100.0, 100.0, Some(Rgba8::WHITE));
    raster_eo.primitives.push(ScenePrimitive::Path {
        path: hole_path.clone(),
        fill: Some(FillPaint::with_rule(ink, FillRule::EvenOdd)),
        stroke: None,
        clip: None,
    });
    let mut raster_nz = ChartScene::new("r-nz", "NZ", 100.0, 100.0, Some(Rgba8::WHITE));
    raster_nz.primitives.push(ScenePrimitive::Path {
        path: hole_path.clone(),
        fill: Some(FillPaint::with_rule(ink, FillRule::NonZero)),
        stroke: None,
        clip: None,
    });
    let img_eo = render_scene(&raster_eo, spec)?;
    let img_nz = render_scene(&raster_nz, spec)?;
    let center_idx = ((50 * 100 + 50) * 4) as usize;
    assert_eq!(&img_eo.rgba[center_idx..center_idx + 4], &[255, 255, 255, 255], "EvenOdd must punch out same-winding hole");
    assert_eq!(&img_nz.rgba[center_idx..center_idx + 4], &[ink.r, ink.g, ink.b, 255], "NonZero must fill same-winding interior");

    // 2. NonZero-only EMF emits zero extra EMR_SETPOLYFILLMODE records (only setup POLYFILL_WINDING) and matches FillPaint::solid byte-for-byte.
    let mut nz_solid_scene = ChartScene::new("emf-nz", "NZ", 100.0, 100.0, None);
    nz_solid_scene.primitives.push(ScenePrimitive::Path { path: hole_path.clone(), fill: Some(FillPaint::solid(ink)), stroke: None, clip: None });
    let mut nz_explicit_scene = ChartScene::new("emf-nz", "NZ", 100.0, 100.0, None);
    nz_explicit_scene.primitives.push(ScenePrimitive::Path {
        path: hole_path.clone(),
        fill: Some(FillPaint::with_rule(ink, FillRule::NonZero)),
        stroke: None,
        clip: None,
    });
    let nz_solid_emf = encode_emf(&nz_solid_scene)?;
    let nz_explicit_emf = encode_emf(&nz_explicit_scene)?;
    assert_eq!(nz_solid_emf, nz_explicit_emf, "NonZero EMF must be byte-identical to FillPaint::solid");
    let _ = parse_and_validate_emf(&nz_solid_emf);
    let nz_modes: Vec<u32> = collect_records(&nz_solid_emf)
        .into_iter()
        .filter(|&(t, _)| t == EMR_SETPOLYFILLMODE)
        .map(|(_, off)| read_u32_le(&nz_solid_emf, off + 8))
        .collect();
    assert_eq!(nz_modes, vec![POLYFILL_WINDING], "NonZero-only scene must emit only the initial setup EMR_SETPOLYFILLMODE");

    // 3. Mixed EvenOdd / NonZero / clipped EvenOdd scene toggles lazily and re-emits after EMR_RESTOREDC restores WINDING.
    let mut mixed = ChartScene::new("emf-mixed", "Mixed", 100.0, 100.0, None);
    let eo_fill = Some(FillPaint::with_rule(ink, FillRule::EvenOdd));
    let nz_fill = Some(FillPaint::with_rule(ink, FillRule::NonZero));
    let stroke = Some(StrokePaint::solid(Rgba8::BLACK, 1.0));
    mixed.primitives.push(ScenePrimitive::Path { path: hole_path.clone(), fill: eo_fill, stroke: None, clip: None });
    mixed.primitives.push(ScenePrimitive::Path { path: hole_path.clone(), fill: eo_fill, stroke, clip: None });
    mixed.primitives.push(ScenePrimitive::Path { path: hole_path.clone(), fill: nz_fill, stroke: None, clip: None });
    mixed.primitives.push(ScenePrimitive::PushClip { rect: RectPt::new(5.0, 5.0, 90.0, 90.0) });
    mixed.primitives.push(ScenePrimitive::Path { path: hole_path.clone(), fill: eo_fill, stroke: None, clip: None });
    mixed.primitives.push(ScenePrimitive::PopClip);
    mixed.primitives.push(ScenePrimitive::Path { path: hole_path, fill: eo_fill, stroke: None, clip: None });

    let mixed_emf = encode_emf(&mixed)?;
    let _ = parse_and_validate_emf(&mixed_emf);

    // Simulate GDI DC PolyFillMode stack across EMR_SETPOLYFILLMODE / EMR_SAVEDC / EMR_RESTOREDC.
    let mut mode_emissions = Vec::new();
    let mut painted_modes = Vec::new();
    let mut dc_mode = 0u32;
    let mut dc_stack = Vec::new();
    for (t, off) in collect_records(&mixed_emf) {
        match t {
            EMR_SETPOLYFILLMODE => {
                dc_mode = read_u32_le(&mixed_emf, off + 8);
                mode_emissions.push(dc_mode);
            }
            EMR_SAVEDC => dc_stack.push(dc_mode),
            EMR_RESTOREDC => dc_mode = dc_stack.pop().unwrap_or(0),
            EMR_FILLPATH | EMR_STROKEANDFILLPATH => painted_modes.push((t, dc_mode)),
            _ => {}
        }
    }
    assert_eq!(
        mode_emissions,
        vec![POLYFILL_WINDING, POLYFILL_ALTERNATE, POLYFILL_WINDING, POLYFILL_ALTERNATE, POLYFILL_ALTERNATE],
        "expected lazy EMR_SETPOLYFILLMODE transitions (setup, EO1, NZ, clipped EO, post-PopClip EO)"
    );
    assert_eq!(
        painted_modes,
        vec![
            (EMR_FILLPATH, POLYFILL_ALTERNATE),
            (EMR_STROKEANDFILLPATH, POLYFILL_ALTERNATE),
            (EMR_FILLPATH, POLYFILL_WINDING),
            (EMR_FILLPATH, POLYFILL_ALTERNATE),
            (EMR_FILLPATH, POLYFILL_ALTERNATE),
        ],
        "every filled EMF path must paint under its exact GDI PolyFillMode"
    );
    Ok(())
}

#[test]
fn raster_and_emf_with_typography_apply_custom_metrics_and_record_fallbacks() -> TestResult {
    use curvebook_render::{RenderOptions, encode_emf_with_typography, render_scene_with_options_and_typography};
    use curvebook_text::{ExportFallbackEvent, ExportTypography, FontFallbackSource, build_minimal_truetype_font};

    let ttf_bytes = build_minimal_truetype_font();
    let typo = ExportTypography::with_custom_ttf(&ttf_bytes)?.without_fallbacks();

    let mut scene = ChartScene::new("render-typo", "Typography", 200.0, 80.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("AB中"),
        anchor_pt: PointPt::new(20.0, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    // 1. Rasterizer accepts &ExportTypography, draws ink, and records fallback for uncovered '中'.
    let mut raster_fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let img = render_scene_with_options_and_typography(
        &scene,
        RenderTargetSpec { width_px: 200, height_px: 80, dpi: 72 },
        RenderOptions::default(),
        &typo,
        Some(&mut raster_fallbacks),
    )?;
    let dark_pixels = img.rgba.as_chunks::<4>().0.iter().filter(|px| px[0] < 200).count();
    assert!(dark_pixels > 10, "expected rasterized text ink, got {dark_pixels} dark pixels");
    assert!(
        raster_fallbacks.iter().any(|ev| ev.source == FontFallbackSource::CleanroomStrokeOutline && ev.sample_chars.contains(&'中')),
        "expected CleanroomStrokeOutline fallback for '中' in rasterizer, got: {raster_fallbacks:?}"
    );
    assert!(
        !raster_fallbacks.iter().any(|ev| ev.sample_chars.contains(&'A') || ev.sample_chars.contains(&'B')),
        "covered Latin chars must not record fallbacks: {raster_fallbacks:?}"
    );

    // 2. EMF writer accepts &ExportTypography, produces valid EMF, and records fallback cleanly.
    let mut emf_fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let emf = encode_emf_with_typography(&scene, &typo, Some(&mut emf_fallbacks))?;
    let _ = parse_and_validate_emf(&emf);
    assert!(
        emf_fallbacks.iter().any(|ev| ev.source == FontFallbackSource::CleanroomStrokeOutline && ev.sample_chars.contains(&'中')),
        "expected CleanroomStrokeOutline fallback for '中' in EMF, got: {emf_fallbacks:?}"
    );

    // 3. Empty typography also records MissingExportFont in both raster and EMF.
    let empty_typo = ExportTypography::from_export_faces(&[]).without_fallbacks();
    let mut empty_raster_fb = Vec::new();
    let _ = render_scene_with_options_and_typography(
        &scene,
        RenderTargetSpec { width_px: 200, height_px: 80, dpi: 72 },
        RenderOptions::default(),
        &empty_typo,
        Some(&mut empty_raster_fb),
    )?;
    assert!(
        empty_raster_fb.iter().any(|ev| ev.source == FontFallbackSource::MissingExportFont),
        "expected MissingExportFont in rasterizer with empty typography: {empty_raster_fb:?}"
    );
    Ok(())
}

#[test]
fn issue_cb956_emf_non_finite_local_clip_draws_nothing() -> TestResult {
    use curvebook_chart::SceneRasterImage;
    use curvebook_doc::{CropInsetsPt, ImageMimeKind};

    const EMR_STROKEPATH: u32 = 64;
    const EMR_STRETCHDIBITS: u32 = 81;
    const EMR_ALPHABLEND: u32 = 114;
    let drawing = |t: u32| matches!(t, EMR_FILLPATH | EMR_STROKEANDFILLPATH | EMR_STROKEPATH | EMR_STRETCHDIBITS | EMR_ALPHABLEND);
    let build = |clip: Option<RectPt>| {
        let mut scene = ChartScene::new("emf-nan-clip", "NaN clip", 100.0, 100.0, None);
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(10.0, 10.0, 50.0, 50.0)),
            fill: Some(FillPaint::solid(Rgba8::rgb(200, 0, 0))),
            stroke: None,
            clip,
        });
        scene.primitives.push(ScenePrimitive::RasterImage(SceneRasterImage {
            asset_id: String::from("img"),
            media_type: ImageMimeKind::Png,
            pixel_size: (2, 2),
            rgba: curvebook_doc::SharedVec::from_vec(vec![255; 16]),
            bounds_pt: RectPt::new(20.0, 20.0, 40.0, 40.0),
            crop: CropInsetsPt::default(),
            rotation_deg: 0.0,
            clip,
            content_hash: Default::default(),
        }));
        scene
    };
    let count = |scene: &ChartScene| -> Result<usize, Box<dyn std::error::Error>> {
        let emf = encode_emf(scene)?;
        Ok(collect_records(&emf).iter().filter(|&&(t, _)| drawing(t)).count())
    };
    assert!(count(&build(None))? >= 2, "unclipped control scene must draw both primitives");
    assert_eq!(count(&build(Some(RectPt { x: f64::NAN, y: 0.0, width: 10.0, height: 10.0 })))?, 0, "non-finite local clip must draw nothing");
    assert_eq!(count(&build(Some(RectPt { x: 0.0, y: 0.0, width: f64::INFINITY, height: 10.0 })))?, 0);
    Ok(())
}

#[test]
fn issue_cb957_rasterizer_caps_primitive_count_and_clip_depth() {
    use curvebook_render::{MAX_RASTER_CLIP_DEPTH, MAX_RASTER_PRIMITIVES};
    let target = RenderTargetSpec { width_px: 16, height_px: 16, dpi: 72 };

    let mut many = ChartScene::new("many", "Many", 16.0, 16.0, None);
    many.primitives.extend(std::iter::repeat_n(ScenePrimitive::PopClip, MAX_RASTER_PRIMITIVES + 1));
    assert!(matches!(render_scene(&many, target), Err(RenderError::InvalidTarget { .. })));

    let mut deep = ChartScene::new("deep", "Deep", 16.0, 16.0, None);
    deep.primitives.extend(std::iter::repeat_n(ScenePrimitive::PushClip { rect: RectPt::new(0.0, 0.0, 16.0, 16.0) }, MAX_RASTER_CLIP_DEPTH + 8));
    assert!(matches!(render_scene(&deep, target), Err(RenderError::InvalidTarget { .. })));

    let mut ok = ChartScene::new("ok", "Ok", 16.0, 16.0, None);
    ok.primitives.extend(std::iter::repeat_n(ScenePrimitive::PushClip { rect: RectPt::new(0.0, 0.0, 16.0, 16.0) }, 8));
    assert!(render_scene(&ok, target).is_ok());
}
