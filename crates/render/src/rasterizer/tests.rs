use super::mipmap::{MAX_MIP_CACHE_BYTES, MAX_MIP_CACHE_ENTRIES, MipCache, MipKey, halve_premul_pixmap, hash_raster_image, mip_level_for_transform};
use super::vello_backend::{
    advance_dash_state, fill_clipped_polyline_px_into, small_text_snap_delta_px, text_intersects_clip, visible_path_bounds_px,
};
use super::{
    ChartScene, ClipRectPx, MAX_CAPPED_RASTER_DIM_PX, MAX_RASTER_DIM_PX, MAX_RASTER_PIXELS, RenderError, RenderOptions, RenderTargetSpec,
    render_scene, render_scene_with_options, render_viewport_words,
};
use curvebook_chart::{
    FillPaint, FillRule, LineCap, LineJoin, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, SceneRasterImage, StrokePaint,
    TextAnchor,
};
use curvebook_doc::{CropInsetsPt, ImageMimeKind};
use curvebook_palette::{CanvasPreviewFilter, LineDashStyle, Rgba8};
use curvebook_text::RichText;
use vello_cpu::kurbo::Affine;

const CIRCLE_KAPPA: f64 = 0.552_284_749_830_793_6;

fn dashed_scene_for_line(x0: f64, y0: f64, x1: f64, y1: f64, dash: LineDashStyle) -> ChartScene {
    let mut scene = ChartScene::new("dash", "Dash", 200.0, 100.0, Some(Rgba8::WHITE));
    let path = Path2D::line(PointPt::new(x0, y0), PointPt::new(x1, y1));
    scene.primitives.push(ScenePrimitive::Path {
        path,
        fill: None,
        stroke: Some(StrokePaint { color: Rgba8::BLACK, width_pt: 2.0, dash, cap: LineCap::Butt, join: LineJoin::Miter }),
        clip: None,
    });
    scene
}

#[test]
fn off_canvas_dashed_lines_render_fast_and_preserve_phase() {
    let target = RenderTargetSpec { width_px: 200, height_px: 100, dpi: 72 };
    let short_scene = dashed_scene_for_line(-26.0, 50.0, 226.0, 50.0, LineDashStyle::Dashed);
    let img_short = render_scene(&short_scene, target).expect("short render");
    assert!(img_short.rgba.as_chunks::<4>().0.iter().any(|px| px[0] < 128));

    let t0 = std::time::Instant::now();
    let huge_scene = dashed_scene_for_line(-1e16, 50.0, 1e16, 50.0, LineDashStyle::Dashed);
    let img_huge = render_scene(&huge_scene, target).expect("huge horizontal render");
    assert!(t0.elapsed().as_secs_f64() < 0.25);
    assert!(img_huge.rgba.as_chunks::<4>().0.iter().any(|px| px[0] < 128));

    let t1 = std::time::Instant::now();
    let huge_diag = dashed_scene_for_line(-1e6, -1e6 + 50.0, 1e6, 1e6 + 50.0, LineDashStyle::Dashed);
    let img_diag = render_scene(&huge_diag, target).expect("huge diagonal render");
    assert!(t1.elapsed().as_secs_f64() < 0.25);
    assert!(img_diag.rgba.as_chunks::<4>().0.iter().any(|px| px[0] < 128));

    let mut s_1e5 = dashed_scene_for_line(10.0, 10.0, 10.0 + 1e5, 10.0, LineDashStyle::Dotted);
    if let Some(ScenePrimitive::Path { stroke: Some(sp), .. }) = s_1e5.primitives.first_mut() {
        sp.width_pt = 1.25;
        sp.cap = LineCap::Round;
        sp.join = LineJoin::Round;
    }
    let mut s_1e6 = dashed_scene_for_line(10.0, 10.0, 10.0 + 1e6, 10.0, LineDashStyle::Dotted);
    if let Some(ScenePrimitive::Path { stroke: Some(sp), .. }) = s_1e6.primitives.first_mut() {
        sp.width_pt = 1.25;
        sp.cap = LineCap::Round;
        sp.join = LineJoin::Round;
    }
    let t_a = std::time::Instant::now();
    let _ = render_scene(&s_1e5, target).expect("1e5 dotted");
    let dur_a = t_a.elapsed().as_secs_f64();
    let t_b = std::time::Instant::now();
    let _ = render_scene(&s_1e6, target).expect("1e6 dotted");
    let dur_b = t_b.elapsed().as_secs_f64();
    assert!(dur_b < 0.05 + 2.0 * dur_a);

    let mut phase_pattern = vec![8.0, 5.0];
    let period: f64 = phase_pattern.iter().copied().sum();
    let mut idx_a = 0usize;
    let mut rem_a = phase_pattern[0];
    advance_dash_state(&phase_pattern, period, &mut idx_a, &mut rem_a, 10.0 * period + 3.0);
    assert_eq!(idx_a, 0);
    assert!((rem_a - 5.0).abs() < 1e-9);
    phase_pattern.clear();
    advance_dash_state(&phase_pattern, 0.0, &mut idx_a, &mut rem_a, 10.0);
}

#[test]
fn off_canvas_horizontal_dashed_line_matches_exact_phase_modulo() {
    // Horizontal shift by an integer number of dash periods must produce identical visible pixels.
    let target = RenderTargetSpec { width_px: 200, height_px: 100, dpi: 72 };
    // width_pt = 2.0 at 72 dpi (scale 1.0): Dashed multipliers [4.0, 2.5] -> period = (4.0 + 2.5) * 2.0 = 13.0 px.
    let period_px = 13.0;
    let shift_periods = 100_000.0;
    let s1 = dashed_scene_for_line(-130.0, 50.0, 260.0, 50.0, LineDashStyle::Dashed);
    let s2 = dashed_scene_for_line(-130.0 - shift_periods * period_px, 50.0, 260.0 + 13_000.0, 50.0, LineDashStyle::Dashed);
    let r1 = render_scene(&s1, target).expect("r1");
    let r2 = render_scene(&s2, target).expect("r2");
    assert_eq!(r1.rgba, r2.rgba);
}

#[test]
fn dense_in_canvas_dashed_polyline_hits_segment_cap_cleanly() {
    let mut scene = ChartScene::new("dense", "Dense", 200.0, 100.0, Some(Rgba8::WHITE));
    let mut commands = vec![PathCmd::MoveTo(PointPt::new(10.0, 10.0))];
    for i in 1..=200 {
        let x = if i % 2 == 0 { 10.0 } else { 190.0 };
        let y = 10.0 + f64::from(i % 80);
        commands.push(PathCmd::LineTo(PointPt::new(x, y)));
    }
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D { commands },
        fill: None,
        stroke: Some(StrokePaint { color: Rgba8::BLACK, width_pt: 0.1, dash: LineDashStyle::Dotted, cap: LineCap::Butt, join: LineJoin::Miter }),
        clip: None,
    });
    let target = RenderTargetSpec { width_px: 200, height_px: 100, dpi: 72 };
    let t0 = std::time::Instant::now();
    let img = render_scene(&scene, target).expect("dense render");
    assert!(t0.elapsed().as_secs_f64() < 1.0);
    assert!(img.rgba.as_chunks::<4>().0.iter().any(|px| px[0] < 128));
}

#[test]
fn dashed_polyline_with_more_dashes_than_one_batch_is_drawn_to_the_end() {
    // CB-1132: a dotted zigzag with ~76k visible dots must be drawn completely. The hand
    // dasher used to stop silently after 65,536 per-vertex pieces (about row 130 here).
    let mut scene = ChartScene::new("dense-dots", "Dense dots", 400.0, 400.0, Some(Rgba8::WHITE));
    let mut commands = vec![PathCmd::MoveTo(PointPt::new(10.0, 50.0))];
    for row in 0..300u32 {
        let y = 50.0 + f64::from(row);
        let (from, to) = if row % 2 == 0 { (10.0, 390.0) } else { (390.0, 10.0) };
        if row > 0 {
            commands.push(PathCmd::LineTo(PointPt::new(from, y)));
        }
        commands.push(PathCmd::LineTo(PointPt::new(to, y)));
    }
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D { commands },
        fill: None,
        stroke: Some(StrokePaint { color: Rgba8::BLACK, width_pt: 0.5, dash: LineDashStyle::Dotted, cap: LineCap::Butt, join: LineJoin::Miter }),
        clip: None,
    });
    let img = render_scene(&scene, RenderTargetSpec { width_px: 400, height_px: 400, dpi: 72 }).expect("dense dotted render");
    let red_at = |x: u32, y: u32| img.rgba.get(((y * img.width_px + x) * 4) as usize).copied().unwrap_or(255);
    let inked_rows_in = |y0: u32, y1: u32| (y0..y1).filter(|&y| (20..380).any(|x| red_at(x, y) < 200)).count();
    assert!(inked_rows_in(60, 70) >= 8, "early rows must be dotted");
    assert!(inked_rows_in(330, 345) >= 12, "rows after the first 65,536 dots must still be drawn, got {}", inked_rows_in(330, 345));
}

fn cubic_circle_path(cx: f64, cy: f64, r: f64, start_top: bool) -> Path2D {
    let k = CIRCLE_KAPPA * r;
    if start_top {
        Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(cx, cy - r)),
                PathCmd::CubicTo { c1: PointPt::new(cx + k, cy - r), c2: PointPt::new(cx + r, cy - k), to: PointPt::new(cx + r, cy) },
                PathCmd::CubicTo { c1: PointPt::new(cx + r, cy + k), c2: PointPt::new(cx + k, cy + r), to: PointPt::new(cx, cy + r) },
                PathCmd::CubicTo { c1: PointPt::new(cx - k, cy + r), c2: PointPt::new(cx - r, cy + k), to: PointPt::new(cx - r, cy) },
                PathCmd::CubicTo { c1: PointPt::new(cx - r, cy - k), c2: PointPt::new(cx - k, cy - r), to: PointPt::new(cx, cy - r) },
                PathCmd::Close,
            ],
        }
    } else {
        Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(cx + r, cy)),
                PathCmd::CubicTo { c1: PointPt::new(cx + r, cy + k), c2: PointPt::new(cx + k, cy + r), to: PointPt::new(cx, cy + r) },
                PathCmd::CubicTo { c1: PointPt::new(cx - k, cy + r), c2: PointPt::new(cx - r, cy + k), to: PointPt::new(cx - r, cy) },
                PathCmd::CubicTo { c1: PointPt::new(cx - r, cy - k), c2: PointPt::new(cx - k, cy - r), to: PointPt::new(cx, cy - r) },
                PathCmd::CubicTo { c1: PointPt::new(cx + k, cy - r), c2: PointPt::new(cx + r, cy - k), to: PointPt::new(cx + r, cy) },
                PathCmd::Close,
            ],
        }
    }
}

#[test]
fn circle_rasterization_preserves_aa_determinism_and_clipping() {
    let p_top = cubic_circle_path(32.3, 32.6, 4.0, true);
    let p_right = cubic_circle_path(32.3, 32.6, 4.0, false);

    let target = RenderTargetSpec { width_px: 120, height_px: 120, dpi: 72 };
    let mut s_top = ChartScene::new("c-top", "Top", 120.0, 120.0, Some(Rgba8::WHITE));
    let mut s_right = ChartScene::new("c-right", "Right", 120.0, 120.0, Some(Rgba8::WHITE));
    let fill = Some(FillPaint::solid(Rgba8::rgba(0, 114, 178, 210)));
    let stroke = Some(StrokePaint::solid(Rgba8::WHITE, 0.8));
    s_top.primitives.push(ScenePrimitive::Path { path: p_top, fill, stroke, clip: None });
    s_right.primitives.push(ScenePrimitive::Path { path: p_right, fill, stroke, clip: None });
    let img_top = render_scene(&s_top, target).expect("top circle");
    let img_right = render_scene(&s_right, target).expect("right circle");
    assert_eq!(img_top.rgba, img_right.rgba);

    // Edge & clip-straddling circles over transparent background (`None`) must respect clips and blend cleanly.
    let mut clip_scene = ChartScene::new("c-clip", "Clip", 80.0, 80.0, None);
    let clip_rect = RectPt::new(10.0, 10.0, 30.0, 30.0);
    clip_scene.primitives.push(ScenePrimitive::Path {
        path: cubic_circle_path(10.0, 25.0, 5.0, false),
        fill: Some(FillPaint::solid(Rgba8::rgba(200, 40, 40, 128))),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: Some(clip_rect),
    });
    clip_scene.primitives.push(ScenePrimitive::Path {
        path: cubic_circle_path(0.5, 0.5, 4.0, true),
        fill: Some(FillPaint::solid(Rgba8::rgb(20, 120, 200))),
        stroke: None,
        clip: None,
    });
    let img_clip_a = render_scene(&clip_scene, RenderTargetSpec { width_px: 80, height_px: 80, dpi: 72 }).expect("clip a");
    let img_clip_b = render_scene(&clip_scene, RenderTargetSpec { width_px: 80, height_px: 80, dpi: 72 }).expect("clip b");
    assert_eq!(img_clip_a.rgba, img_clip_b.rgba);
    for y in 15..=35 {
        for x in 0..=9 {
            let idx = (y * 80 + x) * 4;
            assert_eq!(img_clip_a.rgba.get(idx..idx + 4), Some(&[0, 0, 0, 0][..]), "pixel ({x},{y}) leaked left of clip");
        }
    }

    // Verify crisp AA edges (intermediate blended pixels) and solid center on filled+stroked circle.
    let center_idx = (32 * 120 + 32) * 4;
    let center_px = img_top.rgba.get(center_idx..center_idx + 4);
    assert_ne!(center_px, Some(&[255, 255, 255, 255][..]), "circle center must not stay white");
    let aa_edges = img_top.rgba.as_chunks::<4>().0.iter().filter(|px| px[0] > 0 && px[0] < 255 && px[2] > 0 && px[2] < 255).count();
    assert!(aa_edges >= 8, "expected smooth AA rim on circle, got {aa_edges}");

    // Subpixel clipped translucent rect renders deterministically and respects clip boundary.
    let mut clipped_rect_scene = ChartScene::new("rect-clip", "RectClip", 60.0, 60.0, Some(Rgba8::WHITE));
    clipped_rect_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(10.25, 10.6, 15.5, 12.25)),
        fill: Some(FillPaint::solid(Rgba8::rgba(20, 110, 190, 180))),
        stroke: None,
        clip: Some(RectPt::new(12.1, 11.2, 12.4, 10.5)),
    });
    let r1 = render_scene(&clipped_rect_scene, RenderTargetSpec { width_px: 60, height_px: 60, dpi: 72 }).expect("clipped rect 1");
    let r2 = render_scene(&clipped_rect_scene, RenderTargetSpec { width_px: 60, height_px: 60, dpi: 72 }).expect("clipped rect 2");
    assert_eq!(r1.rgba, r2.rgba);
    let outside_idx = (15 * 60 + 11) * 4;
    assert_eq!(r1.rgba.get(outside_idx..outside_idx + 4), Some(&[255, 255, 255, 255][..]));
    let inside_idx = (15 * 60 + 16) * 4;
    assert_ne!(r1.rgba.get(inside_idx..inside_idx + 4), Some(&[255, 255, 255, 255][..]));
}

#[test]
fn small_poly_markers_render_deterministically() {
    let mut scene = ChartScene::new("poly-markers", "Markers", 400.0, 200.0, Some(Rgba8::WHITE));
    for i in 0..1_200u32 {
        let x = 10.0 + f64::from(i % 75) * 5.0;
        let y = 10.0 + f64::from(i / 75) * 10.0;
        let r = 2.25;
        let diamond = Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(x, y - r)),
                PathCmd::LineTo(PointPt::new(x + r, y)),
                PathCmd::LineTo(PointPt::new(x, y + r)),
                PathCmd::LineTo(PointPt::new(x - r, y)),
                PathCmd::Close,
            ],
        };
        let color = Rgba8::rgb((i % 251) as u8, ((i * 7) % 251) as u8, ((i * 13) % 251) as u8);
        scene.primitives.push(ScenePrimitive::Path {
            path: diamond,
            fill: Some(FillPaint::solid(color)),
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.75)),
            clip: Some(RectPt::new(4.0, 4.0, 392.0, 192.0)),
        });
        let circle = cubic_circle_path(x + 1.5, y + 1.5, 2.0, false);
        scene.primitives.push(ScenePrimitive::Path {
            path: circle,
            fill: Some(FillPaint::solid(color)),
            stroke: Some(StrokePaint::solid(Rgba8::WHITE, 0.5)),
            clip: Some(RectPt::new(4.0, 4.0, 392.0, 192.0)),
        });
    }
    let target = RenderTargetSpec { width_px: 400, height_px: 200, dpi: 72 };
    let img_1 = render_scene(&scene, target).expect("render 1");
    let img_2 = render_scene(&scene, target).expect("render 2");
    assert_eq!(img_1.rgba, img_2.rgba);
    let non_white = img_1.rgba.as_chunks::<4>().0.iter().filter(|px| *px != &[255, 255, 255, 255]).count();
    assert!(non_white > 10_000, "expected rasterized marker ink, got {non_white}");
}

#[test]
fn stroked_near_circle_ellipse_under_non_uniform_scale_renders_deterministically() {
    let mut scene = ChartScene::new("aniso-circle", "AnisoCircle", 100.0, 100.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: cubic_circle_path(50.0, 50.0, 4.0, false),
        fill: Some(FillPaint::solid(Rgba8::rgb(40, 120, 220))),
        stroke: Some(StrokePaint::solid(Rgba8::rgb(10, 10, 10), 1.0)),
        clip: None,
    });
    // Non-uniform target scaling (sx = 1.12, sy = 1.00) produces a near-circle stroked ellipse.
    let target = RenderTargetSpec { width_px: 112, height_px: 100, dpi: 72 };
    let img_a = render_scene(&scene, target).expect("aniso render a");
    let img_b = render_scene(&scene, target).expect("aniso render b");
    assert_eq!(img_a.rgba, img_b.rgba);
    // Center pixel (56, 50) should be the blue fill; rim pixels should have dark stroke ink.
    let center_idx = (50 * 112 + 56) * 4;
    assert_eq!(img_a.rgba.get(center_idx..center_idx + 4), Some(&[40, 120, 220, 255][..]));
    let dark_stroke_pixels = img_a.rgba.as_chunks::<4>().0.iter().filter(|px| px[0] < 120 && px[1] < 120 && px[2] < 120).count();
    assert!(dark_stroke_pixels >= 8, "expected dark stroke rim pixels, got {dark_stroke_pixels}");
}

#[test]
fn from_scene_capped_scales_clamps_falls_back_and_honors_overrides() {
    let normal = ChartScene::new("g1", "Normal", 144.0, 72.0, Some(Rgba8::WHITE));
    assert_eq!(RenderTargetSpec::from_scene_capped(&normal, None, None, 144), RenderTargetSpec { width_px: 288, height_px: 144, dpi: 144 });

    let tiny = ChartScene::new("g2", "Tiny", 1.0, 2.0, Some(Rgba8::WHITE));
    assert_eq!(RenderTargetSpec::from_scene_capped(&tiny, None, None, 72), RenderTargetSpec { width_px: 64, height_px: 128, dpi: 4608 });

    let huge = ChartScene::new("g3", "Huge", 10_000.0, 20_000.0, Some(Rgba8::WHITE));
    assert_eq!(RenderTargetSpec::from_scene_capped(&huge, None, None, 300), RenderTargetSpec { width_px: 4096, height_px: 8192, dpi: 29 });

    let mut invalid = ChartScene::new("g4", "Invalid", 144.0, 72.0, Some(Rgba8::WHITE));
    invalid.width_pt = f64::NAN;
    invalid.height_pt = 0.0;
    assert_eq!(RenderTargetSpec::from_scene_capped(&invalid, None, None, 144), RenderTargetSpec { width_px: 960, height_px: 640, dpi: 144 });

    assert_eq!(RenderTargetSpec::from_scene_capped(&normal, Some(512), None, 144), RenderTargetSpec { width_px: 512, height_px: 256, dpi: 256 });
    assert_eq!(RenderTargetSpec::from_scene_capped(&normal, None, Some(256), 144), RenderTargetSpec { width_px: 512, height_px: 256, dpi: 256 });
    assert_eq!(RenderTargetSpec::from_scene_capped(&invalid, None, Some(300), 144), RenderTargetSpec { width_px: 960, height_px: 300, dpi: 144 });
}

#[test]
fn from_scene_capped_caps_explicit_and_single_axis_oversized_dimensions() {
    let wide = ChartScene::new("wide", "Wide", 400.0, 100.0, Some(Rgba8::WHITE));
    let tall = ChartScene::new("tall", "Tall", 100.0, 400.0, Some(Rgba8::WHITE));

    // Explicit (Some(w), Some(h)) exceeding MAX_CAPPED_RASTER_DIM_PX / MAX_RASTER_PIXELS is scaled proportionally.
    let sq_over = RenderTargetSpec::from_scene_capped(&wide, Some(10_000), Some(10_000), 300);
    assert_eq!((sq_over.width_px, sq_over.height_px), (MAX_CAPPED_RASTER_DIM_PX, MAX_CAPPED_RASTER_DIM_PX));
    assert!(u64::from(sq_over.width_px) * u64::from(sq_over.height_px) <= MAX_RASTER_PIXELS);

    let rect_over = RenderTargetSpec::from_scene_capped(&wide, Some(20_000), Some(1_000), 300);
    assert_eq!(rect_over.width_px, MAX_CAPPED_RASTER_DIM_PX);
    assert_eq!(rect_over.height_px, 410);

    // Single-axis (Some(w), None) caps the requested axis itself too.
    let w_12k = RenderTargetSpec::from_scene_capped(&wide, Some(12_000), None, 300);
    assert_eq!((w_12k.width_px, w_12k.height_px), (MAX_CAPPED_RASTER_DIM_PX, 2048));
    let w_20k = RenderTargetSpec::from_scene_capped(&wide, Some(20_000), None, 300);
    assert_eq!((w_20k.width_px, w_20k.height_px), (MAX_CAPPED_RASTER_DIM_PX, 2048));

    // Symmetric single-axis (None, Some(h)) caps the requested height axis too.
    let h_12k = RenderTargetSpec::from_scene_capped(&tall, None, Some(12_000), 300);
    assert_eq!((h_12k.width_px, h_12k.height_px), (2048, MAX_CAPPED_RASTER_DIM_PX));
    let h_20k = RenderTargetSpec::from_scene_capped(&tall, None, Some(20_000), 300);
    assert_eq!((h_20k.width_px, h_20k.height_px), (2048, MAX_CAPPED_RASTER_DIM_PX));

    // Invalid scene with oversized explicit dims also caps within bounds.
    let mut invalid = ChartScene::new("bad", "Bad", 0.0, 0.0, Some(Rgba8::WHITE));
    invalid.width_pt = f64::NAN;
    let inv_over = RenderTargetSpec::from_scene_capped(&invalid, Some(20_000), Some(10_000), 144);
    assert_eq!((inv_over.width_px, inv_over.height_px), (MAX_CAPPED_RASTER_DIM_PX, 4096));
}

#[test]
fn fill_rule_even_odd_carves_same_winding_hole_while_non_zero_fills() {
    let mut concentric = Path2D::new();
    for (x0, y0, x1, y1) in [(2.0, 2.0, 22.0, 22.0), (8.0, 8.0, 16.0, 16.0)] {
        concentric.commands.push(PathCmd::MoveTo(PointPt::new(x0, y0)));
        concentric.commands.push(PathCmd::LineTo(PointPt::new(x1, y0)));
        concentric.commands.push(PathCmd::LineTo(PointPt::new(x1, y1)));
        concentric.commands.push(PathCmd::LineTo(PointPt::new(x0, y1)));
        concentric.commands.push(PathCmd::Close);
    }

    let target = RenderTargetSpec { width_px: 24, height_px: 24, dpi: 72 };
    let fg = Rgba8::rgb(10, 80, 180);

    let mut nz_scene = ChartScene::new("nz", "NonZero", 24.0, 24.0, Some(Rgba8::WHITE));
    nz_scene.primitives.push(ScenePrimitive::Path {
        path: concentric.clone(),
        fill: Some(FillPaint::with_rule(fg, FillRule::NonZero)),
        stroke: None,
        clip: None,
    });
    let nz_img = render_scene(&nz_scene, target).expect("render non-zero");

    let mut eo_scene = ChartScene::new("eo", "EvenOdd", 24.0, 24.0, Some(Rgba8::WHITE));
    eo_scene.primitives.push(ScenePrimitive::Path {
        path: concentric,
        fill: Some(FillPaint::with_rule(fg, FillRule::EvenOdd)),
        stroke: None,
        clip: None,
    });
    let eo_img = render_scene(&eo_scene, target).expect("render even-odd");

    let ring_idx = (4 * 24 + 4) * 4;
    let hole_idx = (12 * 24 + 12) * 4;
    assert_eq!(nz_img.rgba.get(ring_idx..ring_idx + 4), Some(&[10, 80, 180, 255][..]));
    assert_eq!(nz_img.rgba.get(hole_idx..hole_idx + 4), Some(&[10, 80, 180, 255][..]));
    assert_eq!(eo_img.rgba.get(ring_idx..ring_idx + 4), Some(&[10, 80, 180, 255][..]));
    assert_eq!(eo_img.rgba.get(hole_idx..hole_idx + 4), Some(&[255, 255, 255, 255][..]));
}

#[test]
fn text_grid_and_large_glyphs_render_deterministically() {
    let mut scene = ChartScene::new("text-grid", "TextGrid", 160.0, 80.0, Some(Rgba8::WHITE));
    for row in 0..4 {
        for col in 0..4 {
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: RichText::plain("0123"),
                anchor_pt: PointPt::new(12.0 + f64::from(col) * 36.0, 18.0 + f64::from(row) * 16.0),
                anchor: TextAnchor::Start,
                font_size_pt: 9.0,
                rotation_deg: 0.0,
                color: Rgba8::BLACK,
            }));
        }
    }
    let target = RenderTargetSpec { width_px: 160, height_px: 80, dpi: 96 };
    let img = render_scene(&scene, target).expect("text grid 1");
    let img2 = render_scene(&scene, target).expect("text grid 2");
    assert!(img.rgba.as_chunks::<4>().0.iter().any(|px| px[0] < 200), "glyphs must draw visible ink");
    assert_eq!(img.rgba, img2.rgba, "glyph rendering must be byte-deterministic");

    let mut giant_scene = ChartScene::new("giant-glyph", "Giant", 160.0, 100.0, Some(Rgba8::WHITE));
    giant_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("A"),
        anchor_pt: PointPt::new(10.0, 88.0),
        anchor: TextAnchor::Start,
        font_size_pt: 80.0,
        rotation_deg: 0.0,
        color: Rgba8::rgb(180, 20, 20),
    }));
    let giant_img = render_scene(&giant_scene, RenderTargetSpec { width_px: 160, height_px: 100, dpi: 96 }).expect("giant glyph");
    assert!(giant_img.rgba.as_chunks::<4>().0.iter().any(|px| px[0] > 150 && px[1] < 100), "large glyph must draw");
}

#[test]
fn extreme_font_size_descender_and_rotated_glyphs_do_not_overflow() {
    // CB-614: huge finite `font_size_pt` (e.g. 1e10) with descenders/rotation must stay safe.
    let mut scene = ChartScene::new("extreme-font", "Extreme", 64.0, 64.0, Some(Rgba8::WHITE));
    for rotation_deg in [0.0, 45.0, 90.0] {
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain("gpy"),
            anchor_pt: PointPt::new(32.0, 32.0),
            anchor: TextAnchor::Start,
            font_size_pt: 1e10,
            rotation_deg,
            color: Rgba8::BLACK,
        }));
    }
    let img = render_scene(&scene, RenderTargetSpec { width_px: 64, height_px: 64, dpi: 96 }).expect("extreme font render");
    assert_eq!(img.rgba.len(), 64 * 64 * 4);
}

#[test]
fn viewport_render_matches_cropped_full_scene_render() {
    let mut scene = ChartScene::new("vp-parity", "ViewportParity", 100.0, 75.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(15.0, 12.0, 60.0, 40.0)),
        fill: Some(FillPaint::solid(Rgba8::rgba(20, 110, 190, 180))),
        stroke: Some(StrokePaint::solid(Rgba8::rgb(10, 20, 30), 1.5)),
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(10.0, 35.0), PointPt::new(90.0, 55.0)),
        fill: None,
        stroke: Some(StrokePaint {
            color: Rgba8::rgb(180, 30, 30),
            width_pt: 2.0,
            dash: LineDashStyle::Dashed,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
        }),
        clip: Some(RectPt::new(20.0, 20.0, 60.0, 40.0)),
    });
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("VP 400%"),
        anchor_pt: PointPt::new(35.0, 38.0),
        anchor: TextAnchor::Start,
        font_size_pt: 8.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    // Full-scene render at 400% (4 px/pt -> 400 x 300 px).
    let full = render_scene(&scene, RenderTargetSpec { width_px: 400, height_px: 300, dpi: 288 }).expect("full render");

    // Viewport render of the [120..280, 80..200] sub-region at identical 4 px/pt scale.
    let (ox, oy, vw, vh) = (120u32, 80u32, 160u32, 120u32);
    let view_affine = [4.0, 0.0, 0.0, 4.0, -f64::from(ox), -f64::from(oy)];
    let vp = render_viewport_words(&scene, vw, vh, view_affine, CanvasPreviewFilter::Normal).expect("viewport render");

    let mut max_channel_diff = 0u8;
    let mut off_by_one_pixels = 0usize;
    let vp_bytes = vp.as_rgba_bytes();
    for y in 0..vh {
        let full_row_start = (((oy + y) as usize) * 400 + (ox as usize)) * 4;
        let vp_row_start = ((y as usize) * (vw as usize)) * 4;
        let row_bytes = (vw as usize) * 4;
        let full_row = full.rgba.get(full_row_start..full_row_start + row_bytes).expect("full row");
        let vp_row = vp_bytes.get(vp_row_start..vp_row_start + row_bytes).expect("vp row");
        for (a, b) in full_row.as_chunks::<4>().0.iter().zip(vp_row.as_chunks::<4>().0.iter()) {
            if a != b {
                off_by_one_pixels += 1;
                for (&ca, &cb) in a.iter().zip(b.iter()) {
                    max_channel_diff = max_channel_diff.max(ca.abs_diff(cb));
                }
            }
        }
    }
    assert!(
        max_channel_diff <= 1 && off_by_one_pixels <= 4,
        "viewport render drifted from cropped full-scene render: max_channel_diff={max_channel_diff}, diff_pixels={off_by_one_pixels}"
    );
}

#[test]
fn viewport_render_at_1600_percent_zoom_stays_within_memory_budget() {
    // 480x360 pt scene at 1600% zoom would be 7680x5760 = 44M pixels if rendered whole,
    // but viewport rendering allocates only the visible 800x600 buffer (1.92 MB).
    let mut scene = ChartScene::new("vp-1600", "Zoom1600", 480.0, 360.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(100.0, 80.0, 200.0, 150.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(24, 120, 200))),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let view_affine = [16.0, 0.0, 0.0, 16.0, -1_500.0, -1_200.0];
    let img_a = render_viewport_words(&scene, 800, 600, view_affine, CanvasPreviewFilter::Normal).expect("1600% viewport a");
    let img_b = render_viewport_words(&scene, 800, 600, view_affine, CanvasPreviewFilter::Normal).expect("1600% viewport b");
    assert_eq!(img_a.as_rgba_bytes().len(), 800 * 600 * 4);
    assert_eq!(img_a.pixels, img_b.pixels, "1600% viewport render must be deterministic");
    let blue_pixels = img_a.as_rgba_bytes().as_chunks::<4>().0.iter().filter(|px| px[2] > 180 && px[0] < 60).count();
    assert!(blue_pixels > 10_000, "expected zoomed-in rect ink inside 1600% viewport, got {blue_pixels}");

    // Oversized viewport targets must still be rejected cleanly without OOM.
    let err_dim = render_viewport_words(&scene, MAX_RASTER_DIM_PX + 1, 64, view_affine, CanvasPreviewFilter::Normal);
    assert!(matches!(err_dim, Err(RenderError::InvalidTarget { .. })));
    let err_budget = render_viewport_words(&scene, 10_000, 10_000, view_affine, CanvasPreviewFilter::Normal);
    assert!(matches!(err_budget, Err(RenderError::InvalidTarget { .. })));
}

#[test]
fn orthogonal_strokes_snap_to_whole_pixels_and_diagonals_stay_antialiased() {
    // F2.10 / FD10:
    // 1) 1 pt horizontal & vertical axes at 72 dpi (1 px) cover exact whole pixels (zero partial edge pixels).
    // 2) 1 pt horizontal & vertical axes at 300 dpi (nominally 4.167 px -> 4 px) cover exact 4 whole pixels.
    // 3) Adjacent filled+stroked bars sharing a fractional boundary have zero 1 px gap and zero double-width seam.
    // 4) A diagonal line remains anti-aliased (contains partially covered edge pixels).
    use curvebook_chart::{ChartScene, FillPaint, Path2D, PointPt, RectPt, ScenePrimitive, StrokePaint};

    let pixel_r = |img: &crate::RasterImage, x: u32, y: u32| -> u8 {
        let idx = ((y as usize) * (img.width_px as usize) + (x as usize)) * 4;
        img.rgba[idx]
    };

    // 1. 72 dpi: 1 pt = 1 px on fractional center coordinates.
    let mut s72 = ChartScene::new("snap-72", "Snap 72", 60.0, 60.0, Some(Rgba8::WHITE));
    s72.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(10.0, 20.3), PointPt::new(50.0, 20.3)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    s72.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(15.7, 10.0), PointPt::new(15.7, 50.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let img72 = render_scene(&s72, RenderTargetSpec::from_scene_dpi(&s72, 72).expect("72 dpi")).expect("render 72");
    // Column x=30 crosses only the horizontal line at y=20.3 -> snapped to pixel row 20 (width 1 px).
    let mut h_black_72 = 0u32;
    for y in 0..img72.height_px {
        let r = pixel_r(&img72, 30, y);
        assert!(r == 0 || r == 255, "72 dpi horizontal axis must have zero partial pixels, got r={r} at y={y}");
        if r == 0 {
            h_black_72 += 1;
        }
    }
    assert_eq!(h_black_72, 1, "1 pt axis at 72 dpi must be exactly 1 px wide");

    // Row y=35 crosses only the vertical line at x=15.7 -> snapped to pixel col 15 (width 1 px).
    let mut v_black_72 = 0u32;
    for x in 0..img72.width_px {
        let r = pixel_r(&img72, x, 35);
        assert!(r == 0 || r == 255, "72 dpi vertical axis must have zero partial pixels, got r={r} at x={x}");
        if r == 0 {
            v_black_72 += 1;
        }
    }
    assert_eq!(v_black_72, 1, "1 pt vertical axis at 72 dpi must be exactly 1 px wide");

    // 2. 300 dpi: 1 pt = 4.167 px -> snapped to 4 whole pixels.
    let img300 = render_scene(&s72, RenderTargetSpec::from_scene_dpi(&s72, 300).expect("300 dpi")).expect("render 300");
    let mid_x = img300.width_px / 2;
    let mut h_black_300 = 0u32;
    for y in 0..img300.height_px {
        let r = pixel_r(&img300, mid_x, y);
        assert!(r == 0 || r == 255, "300 dpi horizontal axis must have zero partial pixels, got r={r} at y={y}");
        if r == 0 {
            h_black_300 += 1;
        }
    }
    assert_eq!(h_black_300, 4, "1 pt axis at 300 dpi must be exactly 4 px wide");

    // 3. Adjacent filled+stroked bars sharing a fractional boundary x=25.3 have no white gap and a single 1 px seam.
    let mut bars = ChartScene::new("snap-bars", "Snap Bars", 60.0, 60.0, Some(Rgba8::WHITE));
    let bar_fill = FillPaint::solid(Rgba8::rgb(80, 140, 220));
    let bar_stroke = StrokePaint::solid(Rgba8::BLACK, 1.0);
    bars.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(10.3, 15.2, 15.0, 30.0)),
        fill: Some(bar_fill),
        stroke: Some(bar_stroke),
        clip: None,
    });
    bars.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(25.3, 15.2, 15.0, 30.0)),
        fill: Some(bar_fill),
        stroke: Some(bar_stroke),
        clip: None,
    });
    let img_bars = render_scene(&bars, RenderTargetSpec::from_scene_dpi(&bars, 72).expect("bars 72")).expect("render bars");
    let mut seam_black = 0u32;
    let mut interior_white = 0u32;
    for x in 12..39 {
        let idx = ((30usize) * (img_bars.width_px as usize) + (x as usize)) * 4;
        let [r, g, b, _] = [img_bars.rgba[idx], img_bars.rgba[idx + 1], img_bars.rgba[idx + 2], img_bars.rgba[idx + 3]];
        if r == 0 && g == 0 && b == 0 {
            seam_black += 1;
        } else if r == 255 && g == 255 && b == 255 {
            interior_white += 1;
        }
    }
    assert_eq!(interior_white, 0, "adjacent filled+stroked bars must have zero 1 px white gap");
    assert_eq!(seam_black, 1, "adjacent filled+stroked bars must share a single 1 px seam, not a double-width seam");

    // 4. Diagonal line stays anti-aliased.
    let mut diag = ChartScene::new("diag", "Diagonal", 60.0, 60.0, Some(Rgba8::WHITE));
    diag.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(8.0, 8.0), PointPt::new(52.0, 44.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let img_diag = render_scene(&diag, RenderTargetSpec::from_scene_dpi(&diag, 72).expect("diag 72")).expect("render diag");
    let has_partial = img_diag.rgba.as_chunks::<4>().0.iter().any(|px| px[0] > 0 && px[0] < 255);
    assert!(has_partial, "diagonal line must remain anti-aliased with partial edge pixels");
}

#[test]
fn off_clip_primitives_are_culled_and_long_polylines_clip_before_vello() {
    use vello_cpu::kurbo::{Affine, BezPath};

    let clip = ClipRectPx::from_canvas(100, 80);
    let identity = Affine::IDENTITY;

    // 1. Off-clip path is culled; path touching clip via stroke/miter margin is kept.
    let far_rect = Path2D::rect(RectPt::new(250.0, 250.0, 20.0, 20.0));
    assert!(visible_path_bounds_px(&far_rect, Some(FillPaint::solid(Rgba8::BLACK)), None, identity, 1.0, clip).is_none());

    let near_stroke = Path2D::line(PointPt::new(-3.0, 10.0), PointPt::new(-3.0, 50.0));
    let thick_stroke = Some(StrokePaint::solid(Rgba8::BLACK, 10.0));
    assert!(visible_path_bounds_px(&near_stroke, None, thick_stroke, identity, 1.0, clip).is_some());

    let far_stroke = Path2D::line(PointPt::new(-50.0, 10.0), PointPt::new(-50.0, 50.0));
    assert!(visible_path_bounds_px(&far_stroke, None, thick_stroke, identity, 1.0, clip).is_none());

    // 2. Off-clip text is culled; on-clip and rotated text overlapping clip are kept.
    let far_text = PositionedText {
        rich: RichText::plain("Far label"),
        anchor_pt: PointPt::new(500.0, 500.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    };
    assert!(!text_intersects_clip(&far_text, identity, clip));

    let near_text = PositionedText {
        rich: RichText::plain("Visible"),
        anchor_pt: PointPt::new(20.0, 40.0),
        anchor: TextAnchor::Start,
        font_size_pt: 10.0,
        rotation_deg: -45.0,
        color: Rgba8::BLACK,
    };
    assert!(text_intersects_clip(&near_text, identity, clip));

    // 3. Long polyline clipping drops off-clip segments before building `BezPath`.
    let mut long_cmds = vec![PathCmd::MoveTo(PointPt::new(-5000.0, 40.0))];
    for i in 1..=10_000i32 {
        let x = -5000.0 + f64::from(i);
        let y = 40.0 + 15.0 * (f64::from(i) * 0.05).sin();
        long_cmds.push(PathCmd::LineTo(PointPt::new(x, y)));
    }
    let long_poly = Path2D { commands: long_cmds };
    let mut clipped_bez = BezPath::new();
    fill_clipped_polyline_px_into(&long_poly, identity, clip.expand(6.0), &mut clipped_bez);
    let kept = clipped_bez.elements().len();
    assert!(kept > 50 && kept < 250, "expected only visible polyline segments in BezPath, got {kept} elements");

    // 4. End-to-end viewport render with off-clip paths, circles, and text matches the visible-only scene bit-for-bit.
    let mut visible_only = ChartScene::new("cull-vis", "VisibleOnly", 400.0, 300.0, Some(Rgba8::WHITE));
    visible_only.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(160.0, 110.0, 40.0, 30.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(20, 110, 190))),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.5)),
        clip: None,
    });
    visible_only.primitives.push(ScenePrimitive::Path {
        path: cubic_circle_path(180.0, 125.0, 4.0, false),
        fill: Some(FillPaint::solid(Rgba8::rgb(210, 80, 30))),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    visible_only.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("InView"),
        anchor_pt: PointPt::new(155.0, 105.0),
        anchor: TextAnchor::Start,
        font_size_pt: 8.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let mut with_offclip = visible_only.clone();
    for i in 0..500u32 {
        let x = 10.0 + f64::from(i % 25) * 4.0;
        let y = 10.0 + f64::from(i / 25) * 4.0;
        with_offclip.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(x, y, 3.0, 3.0)),
            fill: Some(FillPaint::solid(Rgba8::rgb(180, 30, 30))),
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.75)),
            clip: None,
        });
        with_offclip.primitives.push(ScenePrimitive::Path {
            path: cubic_circle_path(x + 250.0, y + 180.0, 2.5, false),
            fill: Some(FillPaint::solid(Rgba8::rgb(30, 160, 80))),
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.75)),
            clip: None,
        });
    }
    for i in 0..50u32 {
        with_offclip.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(format!("OffLabel {i}")),
            anchor_pt: PointPt::new(10.0, 20.0 + f64::from(i) * 1.5),
            anchor: TextAnchor::Start,
            font_size_pt: 9.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }

    // Viewport focused on doc [150..220, 95..155] at 400% zoom (4 px/pt -> 280 x 240 px).
    let view_affine = [4.0, 0.0, 0.0, 4.0, -600.0, -380.0];
    let img_vis = render_viewport_words(&visible_only, 280, 240, view_affine, CanvasPreviewFilter::Normal).expect("visible-only render");
    let img_all = render_viewport_words(&with_offclip, 280, 240, view_affine, CanvasPreviewFilter::Normal).expect("with-offclip render");
    assert_eq!(img_vis.pixels, img_all.pixels, "culled off-clip primitives must not alter viewport pixels");

    // 5. Long polyline rendered through zoomed viewport matches the cropped full-scene render.
    let mut poly_scene = ChartScene::new("poly-vp", "PolyVP", 200.0, 100.0, Some(Rgba8::WHITE));
    let mut cmds = vec![PathCmd::MoveTo(PointPt::new(0.0, 50.0))];
    for i in 1..=400u32 {
        let x = f64::from(i) * 0.5;
        let y = 50.0 + 25.0 * (x * 0.12).sin();
        cmds.push(PathCmd::LineTo(PointPt::new(x, y)));
    }
    poly_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D { commands: cmds },
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::rgb(0, 90, 180), 1.5)),
        clip: None,
    });
    let full_poly = render_scene(&poly_scene, RenderTargetSpec { width_px: 400, height_px: 200, dpi: 144 }).expect("full poly");
    // Crop [140..260, 40..160] at 2 px/pt.
    let vp_poly = render_viewport_words(&poly_scene, 120, 120, [2.0, 0.0, 0.0, 2.0, -140.0, -40.0], CanvasPreviewFilter::Normal).expect("vp poly");
    let vp_poly_bytes = vp_poly.as_rgba_bytes();
    let mut max_diff = 0u8;
    for y in 0..120u32 {
        for x in 0..120u32 {
            let fi = (((40 + y) * 400 + (140 + x)) * 4) as usize;
            let vi = ((y * 120 + x) * 4) as usize;
            for c in 0..4 {
                max_diff = max_diff.max(full_poly.rgba[fi + c].abs_diff(vp_poly_bytes[vi + c]));
            }
        }
    }
    assert!(max_diff <= 1, "clipped polyline viewport diverged from full render by {max_diff}");
}

#[test]
fn stamped_circle_batch_culls_far_off_canvas_circles_without_overflow() {
    let mut scene = ChartScene::new("far-circles", "Far Circles", 100.0, 100.0, Some(Rgba8::WHITE));
    let fill = Some(FillPaint::solid(Rgba8::rgb(20, 100, 200)));
    let stroke = Some(StrokePaint::solid(Rgba8::BLACK, 1.0));
    // 8+ small opaque circles trigger OpaqueCircleBatch::try_flush_stamped_pixmap.
    for i in 0..8 {
        let c = 15.0 + f64::from(i) * 10.0;
        scene.primitives.push(ScenePrimitive::Path { path: cubic_circle_path(c, 50.0, 3.0, true), fill, stroke, clip: None });
    }
    for (cx, cy) in [(-1e19, 50.0), (1e19, 50.0), (50.0, -1e19), (50.0, 1e19)] {
        scene.primitives.push(ScenePrimitive::Path { path: cubic_circle_path(cx, cy, 3.0, true), fill, stroke, clip: None });
    }
    let img = render_scene(&scene, RenderTargetSpec { width_px: 100, height_px: 100, dpi: 72 }).expect("render far circles");
    let idx = (50 * 100 + 25) * 4;
    assert_ne!(img.rgba.get(idx..idx + 4), Some(&[255, 255, 255, 255][..]), "in-canvas circle must still render");
}

#[test]
fn out_of_range_curve_endpoints_clamp_without_cutting_chords() {
    let target = RenderTargetSpec { width_px: 100, height_px: 100, dpi: 72 };
    let mut cubic_scene = ChartScene::new("cubic-oob", "Cubic OOB", 100.0, 100.0, Some(Rgba8::WHITE));
    cubic_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(10.0, 10.0)),
                PathCmd::CubicTo { c1: PointPt::new(10.0, 20.0), c2: PointPt::new(10.0, 30.0), to: PointPt::new(10.0, 2.0e6) },
                PathCmd::LineTo(PointPt::new(90.0, 2.0e6)),
                PathCmd::CubicTo { c1: PointPt::new(90.0, 30.0), c2: PointPt::new(90.0, 20.0), to: PointPt::new(90.0, 10.0) },
                PathCmd::Close,
            ],
        },
        fill: Some(FillPaint::solid(Rgba8::rgb(200, 40, 40))),
        stroke: None,
        clip: None,
    });
    let img_c = render_scene(&cubic_scene, target).expect("cubic oob render");
    let mid = (50 * 100 + 50) * 4;
    assert_eq!(img_c.rgba.get(mid..mid + 4), Some(&[200, 40, 40, 255][..]), "cubic OOB shape must fill interior without collapsing");

    let mut quad_scene = ChartScene::new("quad-oob", "Quad OOB", 100.0, 100.0, Some(Rgba8::WHITE));
    quad_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(10.0, 10.0)),
                PathCmd::QuadTo { control: PointPt::new(10.0, 50.0), to: PointPt::new(10.0, 2.0e6) },
                PathCmd::LineTo(PointPt::new(90.0, 2.0e6)),
                PathCmd::QuadTo { control: PointPt::new(90.0, 50.0), to: PointPt::new(90.0, 10.0) },
                PathCmd::Close,
            ],
        },
        fill: Some(FillPaint::solid(Rgba8::rgb(40, 160, 60))),
        stroke: None,
        clip: None,
    });
    let img_q = render_scene(&quad_scene, target).expect("quad oob render");
    assert_eq!(img_q.rgba.get(mid..mid + 4), Some(&[40, 160, 60, 255][..]), "quad OOB shape must fill interior without collapsing");
}

#[test]
fn draw_raster_image_ignores_non_finite_origin_and_respects_fractional_clip() {
    use curvebook_chart::SceneRasterImage;
    use curvebook_doc::{CropInsetsPt, ImageMimeKind};

    let solid_red = curvebook_doc::SharedVec::from_vec([220, 30, 30, 255].repeat(16));
    let mut scene = ChartScene::new("img-nan", "Img NaN", 40.0, 40.0, Some(Rgba8::WHITE));
    for (x, y) in [(f64::NAN, 5.0), (5.0, f64::INFINITY), (f64::NEG_INFINITY, 5.0)] {
        scene.primitives.push(ScenePrimitive::RasterImage(SceneRasterImage {
            asset_id: String::from("a"),
            media_type: ImageMimeKind::Png,
            pixel_size: (4, 4),
            rgba: solid_red.clone(),
            bounds_pt: RectPt { x, y, width: 20.0, height: 20.0 },
            crop: CropInsetsPt::default(),
            rotation_deg: 0.0,
            clip: None,
            content_hash: Default::default(),
        }));
    }
    let img = render_scene(&scene, RenderTargetSpec { width_px: 40, height_px: 40, dpi: 72 }).expect("non-finite image render");
    assert!(img.rgba.as_chunks::<4>().0.iter().all(|px| *px == [255, 255, 255, 255]));

    // Direct test of render_raster_image_with_bounds fractional clip pixel-center filtering.
    let mut dst = super::RasterImage { width_px: 30, height_px: 30, dpi: 72, rgba: vec![255; 30 * 30 * 4] };
    let prim = SceneRasterImage {
        asset_id: String::from("b"),
        media_type: ImageMimeKind::Png,
        pixel_size: (4, 4),
        rgba: solid_red,
        bounds_pt: RectPt::new(0.0, 0.0, 30.0, 30.0),
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: None,
        content_hash: Default::default(),
    };
    let frac_clip = super::ClipRectPx { min_x: 10.8, min_y: 10.8, max_x: 20.2, max_y: 20.2 };
    super::image::render_raster_image_with_bounds(&mut dst, &prim, prim.bounds_pt, 1.0, 1.0, frac_clip);
    let px_at = |x: usize, y: usize| dst.rgba.get((y * 30 + x) * 4..(y * 30 + x) * 4 + 4);
    // Pixel centers at 10.5 (< 10.8) and 20.5 (>= 20.2) must NOT be blended.
    assert_eq!(px_at(10, 15), Some(&[255, 255, 255, 255][..]));
    assert_eq!(px_at(20, 15), Some(&[255, 255, 255, 255][..]));
    assert_eq!(px_at(15, 10), Some(&[255, 255, 255, 255][..]));
    assert_eq!(px_at(15, 20), Some(&[255, 255, 255, 255][..]));
    // Interior pixel (15, 15) at center (15.5, 15.5) must be blended red.
    assert_eq!(px_at(15, 15), Some(&[220, 30, 30, 255][..]));
}

fn make_raster_prim(asset_id: &str, width: u32, height: u32, rgba: Vec<u8>, bounds_pt: RectPt) -> SceneRasterImage {
    SceneRasterImage {
        asset_id: asset_id.to_owned(),
        media_type: ImageMimeKind::Png,
        pixel_size: (width, height),
        rgba: curvebook_doc::SharedVec::from_vec(rgba),
        bounds_pt,
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: None,
        content_hash: Default::default(),
    }
}

#[test]
fn mip_cache_uses_precomputed_content_hash_without_rehashing_rgba_on_hits() {
    use curvebook_chart::RasterContentHash;

    let mut cache = MipCache::new();
    // Pre-populate content_hash with a distinct value; if MipCache::resolve ever re-scanned
    // `rgba` instead of reading the cached `u64`, `cache.contains_key` under `seeded_hash`
    // would miss.
    let seeded_hash = 0xDEAD_BEEF_CAFE_BABEu64;
    let prim = SceneRasterImage {
        content_hash: RasterContentHash::with_value(seeded_hash),
        ..make_raster_prim("cached-mip", 4, 4, vec![42u8; 4 * 4 * 4], RectPt::new(0.0, 0.0, 4.0, 4.0))
    };
    let mip1 = cache.resolve(&prim, 1).expect("resolve mip 1");
    assert_eq!((mip1.width(), mip1.height()), (2, 2));
    assert!(
        cache.contains_key(&MipKey { asset_hash: seeded_hash, width: 4, height: 4, level: 1 }),
        "MipCache must key by SceneRasterImage::content_hash() without re-hashing RGBA"
    );

    // Also verify lazy initialization populates `content_hash` on first resolve and hits in O(1).
    let lazy_prim = make_raster_prim("lazy-mip", 4, 4, vec![99u8; 4 * 4 * 4], RectPt::new(0.0, 0.0, 4.0, 4.0));
    assert_eq!(lazy_prim.content_hash.get(), None);
    let _ = cache.resolve(&lazy_prim, 1).expect("first resolve");
    let computed = lazy_prim.content_hash.get().expect("first resolve populates content_hash");
    assert_eq!(computed, hash_raster_image(&lazy_prim));
    assert!(cache.contains_key(&MipKey { asset_hash: computed, width: 4, height: 4, level: 1 }));
}

#[test]
fn mipmap_checkerboard_downscales_to_uniform_mid_gray() {
    // 64x64 1x1 black/white checkerboard downscaled 8x to 8x8.
    let (w, h) = (64u32, 64u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = if (x + y) % 2 == 0 { 0u8 } else { 255u8 };
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    assert_eq!(mip_level_for_transform(Affine::scale(0.125), w, h), 3);
    assert_eq!(mip_level_for_transform(Affine::scale(0.5), w, h), 1);
    assert_eq!(mip_level_for_transform(Affine::scale(0.51), w, h), 0);
    assert_eq!(mip_level_for_transform(Affine::scale(f64::NAN), w, h), 0);
    assert_eq!(mip_level_for_transform(Affine::scale(0.0), w, h), 0);
    assert_eq!(mip_level_for_transform(Affine::scale(0.125), 1, 64), 0);
    assert_eq!(mip_level_for_transform(Affine::scale(1e-6), 8192, 8192), 12);

    let mut scene = ChartScene::new("mip-checker", "Checker", 8.0, 8.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::RasterImage(make_raster_prim("checker-64", w, h, rgba, RectPt::new(0.0, 0.0, 8.0, 8.0))));

    let target = RenderTargetSpec { width_px: 8, height_px: 8, dpi: 72 };
    let img = render_scene_with_options(&scene, target, RenderOptions { image_mips: true, ..RenderOptions::default() }).expect("mip render");
    for &[r, g, b, a] in img.rgba.as_chunks::<4>().0 {
        assert_eq!(a, 255);
        assert!(r.abs_diff(128) <= 2 && g.abs_diff(128) <= 2 && b.abs_diff(128) <= 2, "expected uniform mid-gray (~128), got ({r}, {g}, {b}, {a})");
    }
}

#[test]
fn mipmap_odd_dimensions_and_transparency_halving_are_halo_free() {
    // Odd 3x5 opaque red image halves to 2x3 -> 1x2 -> 1x1 cleanly.
    let mut cache = MipCache::new();
    let mut rgba_3x5 = Vec::with_capacity(3 * 5 * 4);
    for _ in 0..(3 * 5) {
        rgba_3x5.extend_from_slice(&[200, 40, 20, 255]);
    }
    let prim_3x5 = make_raster_prim("odd-3x5", 3, 5, rgba_3x5, RectPt::new(0.0, 0.0, 3.0, 5.0));
    let mip1 = cache.resolve(&prim_3x5, 1).expect("3x5 level 1");
    assert_eq!((mip1.width(), mip1.height()), (2, 3));
    let mip2 = cache.resolve(&prim_3x5, 2).expect("3x5 level 2");
    assert_eq!((mip2.width(), mip2.height()), (1, 2));
    let mip3 = cache.resolve(&prim_3x5, 3).expect("3x5 level 3");
    assert_eq!((mip3.width(), mip3.height()), (1, 1));
    assert_eq!(mip3.data().first().map(|p| (p.r, p.g, p.b, p.a)), Some((200, 40, 20, 255)));

    // 1x1 image stays 1x1 on halve_premul_pixmap without panicking.
    let prim_1x1 = make_raster_prim("one-1x1", 1, 1, vec![10, 20, 30, 255], RectPt::new(0.0, 0.0, 1.0, 1.0));
    let mip0_1x1 = cache.resolve(&prim_1x1, 0).expect("1x1 level 0");
    let halved_1x1 = halve_premul_pixmap(&mip0_1x1).expect("1x1 halve");
    assert_eq!((halved_1x1.width(), halved_1x1.height()), (1, 1));
    assert_eq!(halved_1x1.data().first().map(|p| (p.r, p.g, p.b, p.a)), Some((10, 20, 30, 255)));

    // 2x2: left column opaque pure red (255, 0, 0, 255), right column transparent white (255, 255, 255, 0).
    // Premultiplying at level 0 zeroes transparent white RGB, so halving produces (128, 0, 0, 128) —
    // pure red at 50% alpha with zero white/green/blue halo!
    let rgba_halo = vec![
        255, 0, 0, 255, 255, 255, 255, 0, // row 0
        255, 0, 0, 255, 255, 255, 255, 0, // row 1
    ];
    let prim_halo = make_raster_prim("halo-2x2", 2, 2, rgba_halo, RectPt::new(0.0, 0.0, 2.0, 2.0));
    let mip_halo = cache.resolve(&prim_halo, 1).expect("halo level 1");
    assert_eq!((mip_halo.width(), mip_halo.height()), (1, 1));
    let px = mip_halo.data().first().copied().expect("single pixel");
    assert_eq!(px.g, 0, "transparent white must not bleed green halo");
    assert_eq!(px.b, 0, "transparent white must not bleed blue halo");
    assert_eq!(px.r, px.a, "unpremultiplied red must remain 100% pure red");
    assert_eq!(px.a, 128);
}

#[test]
fn mip_cache_lru_eviction_and_hit_miss_pixel_identity() {
    let mut cache = MipCache::new();
    let rgba_a = [12u8, 34, 56, 255].repeat(16);
    let prim_a = make_raster_prim("a", 4, 4, rgba_a, RectPt::new(0.0, 0.0, 4.0, 4.0));

    // Miss then hit produce identical pixels.
    let miss_pix = cache.resolve(&prim_a, 1).expect("miss resolve");
    let hit_pix = cache.resolve(&prim_a, 1).expect("hit resolve");
    assert_eq!(miss_pix.data(), hit_pix.data());

    let key_a0 = MipKey { asset_hash: hash_raster_image(&prim_a), width: 4, height: 4, level: 0 };
    assert!(cache.contains_key(&key_a0));

    // Insert more than MAX_MIP_CACHE_ENTRIES distinct 2x2 images to trigger LRU eviction.
    for i in 0..(MAX_MIP_CACHE_ENTRIES + 16) {
        let b = (i & 0xFF) as u8;
        let prim =
            make_raster_prim(&format!("tiny-{i}"), 2, 2, [b, b.wrapping_add(1), b.wrapping_add(2), 255].repeat(4), RectPt::new(0.0, 0.0, 2.0, 2.0));
        let _ = cache.resolve(&prim, 0).expect("tiny resolve");
    }
    assert!(cache.entry_count() <= MAX_MIP_CACHE_ENTRIES);
    assert!(cache.total_bytes() <= MAX_MIP_CACHE_BYTES);
    assert!(!cache.contains_key(&key_a0), "oldest LRU entry should have been evicted");

    // Re-resolving evicted image after miss produces identical pixels to the original.
    let re_miss = cache.resolve(&prim_a, 1).expect("re-resolve after eviction");
    assert_eq!(miss_pix.data(), re_miss.data());
}

#[test]
fn small_text_snapping_aligns_subpixel_y_preserves_pan_and_skips_rotated_or_large() {
    // Unit checks on small_text_snap_delta_px.
    let id = Affine::IDENTITY;
    assert_eq!(small_text_snap_delta_px(10.3, 20.2, 8.0, 45.0, id), (0.0, 0.0), "rotated text must not snap");
    assert_eq!(small_text_snap_delta_px(10.3, 20.2, 36.0, 0.0, id), (0.0, 0.0), "large 36pt text must not snap");
    assert_eq!(small_text_snap_delta_px(10.3, 20.2, 8.0, 0.0, Affine::new([1.0, 0.1, 0.0, 1.0, 0.0, 0.0])), (0.0, 0.0), "sheared view must not snap");
    assert_eq!(small_text_snap_delta_px(f64::NAN, 20.2, 8.0, 0.0, id), (0.0, 0.0), "non-finite coord must not snap");

    // 8 pt horizontal label at y = 20.0 vs y = 20.2 produces identical pixels with snap_small_text: true.
    let make_label_scene = |x_pt: f64, y_pt: f64| -> ChartScene {
        let mut scene = ChartScene::new("snap-text", "SnapText", 120.0, 40.0, Some(Rgba8::WHITE));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain("Dose 10 uM"),
            anchor_pt: PointPt::new(x_pt, y_pt),
            anchor: TextAnchor::Start,
            font_size_pt: 8.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        scene
    };
    let target = RenderTargetSpec { width_px: 120, height_px: 40, dpi: 72 };
    let snap_opts = RenderOptions { snap_small_text: true, ..RenderOptions::default() };

    let img_y0 = render_scene_with_options(&make_label_scene(10.0, 20.0), target, snap_opts).expect("snap y=20.0");
    let img_y2 = render_scene_with_options(&make_label_scene(10.0, 20.2), target, snap_opts).expect("snap y=20.2");
    assert_eq!(img_y0.rgba, img_y2.rgba, "8pt label at y=20.0 and y=20.2 must rasterize identically with snap_small_text");
    assert!(img_y0.rgba.as_chunks::<4>().0.iter().any(|px| px[0] < 128), "label must actually draw ink");

    // Whole-pixel pan invariance: viewport tx=0.0 vs tx=17.0 shifts pixels by exactly 17 px.
    let pan_scene = make_label_scene(10.3, 20.2);
    let vp_0 = render_viewport_words(&pan_scene, 140, 40, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], CanvasPreviewFilter::Normal).expect("vp tx=0");
    let vp_17 = render_viewport_words(&pan_scene, 140, 40, [1.0, 0.0, 0.0, 1.0, 17.0, 0.0], CanvasPreviewFilter::Normal).expect("vp tx=17");
    for y in 0..40usize {
        for x in 0..(140 - 17) {
            let idx0 = (y * 140 + x) * 4;
            let idx17 = (y * 140 + (x + 17)) * 4;
            assert_eq!(
                vp_0.as_rgba_bytes().get(idx0..idx0 + 4),
                vp_17.as_rgba_bytes().get(idx17..idx17 + 4),
                "whole-pixel pan mismatch at ({x}, {y})"
            );
        }
    }
}

#[test]
fn precise_f32_pipeline_preserves_full_opacity_over_opaque_background() {
    use super::{RenderOptions, render_scene_with_options};

    let mut scene = ChartScene::new("precise-alpha", "PreciseAlpha", 64.0, 64.0, Some(Rgba8::WHITE));
    // Translucent diagonal polygon over an opaque white canvas: every anti-aliased edge pixel
    // must composite to exact alpha == 255 under `precise: true` (`f32_pipeline`).
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::polygon(&[PointPt::new(8.3, 10.7), PointPt::new(55.4, 18.2), PointPt::new(47.9, 54.6), PointPt::new(12.1, 46.3)]),
        fill: Some(FillPaint::solid(Rgba8::rgba(25, 110, 210, 128))),
        stroke: None,
        clip: None,
    });
    let target = RenderTargetSpec { width_px: 64, height_px: 64, dpi: 72 };
    let img = render_scene_with_options(&scene, target, RenderOptions { precise: true, ..RenderOptions::default() }).expect("precise render");
    for (idx, px) in img.rgba.as_chunks::<4>().0.iter().enumerate() {
        assert_eq!(px[3], 255, "pixel {idx} lost opacity under f32_pipeline: {px:?}");
    }
}

#[test]
fn supersample_eliminates_adjacent_shape_seam() {
    use super::{RenderOptions, render_scene_with_options};

    // Two adjacent opaque blue rectangles sharing a fractional edge at x = 20.3 over bright red.
    // Under 2x hard-edged supersampling, the shared boundary must not bleed red background pixels.
    let mut scene = ChartScene::new("ss-seam", "SupersampleSeam", 40.0, 20.0, Some(Rgba8::rgb(255, 0, 0)));
    let blue = Some(FillPaint::solid(Rgba8::rgb(0, 0, 255)));
    scene.primitives.push(ScenePrimitive::Path { path: Path2D::rect(RectPt::new(0.0, 0.0, 20.3, 20.0)), fill: blue, stroke: None, clip: None });
    scene.primitives.push(ScenePrimitive::Path { path: Path2D::rect(RectPt::new(20.3, 0.0, 19.7, 20.0)), fill: blue, stroke: None, clip: None });

    let target = RenderTargetSpec { width_px: 40, height_px: 20, dpi: 72 };
    let ss = render_scene_with_options(&scene, target, RenderOptions { precise: true, supersample: true, ..RenderOptions::default() })
        .expect("supersampled render");
    for y in 2..18u32 {
        let idx = ((y * 40 + 20) * 4) as usize;
        let px = &ss.rgba[idx..idx + 4];
        assert_eq!(px, &[0, 0, 255, 255], "row {y} bled red background across shared seam: {px:?}");
    }
}

/// Darkness summed over one pixel column (`horizontal = false`) or row, as whole-pixel ink per line.
fn supersampled_ink_profile(width_pt: f64, at_pt: f64, dpi: u16, horizontal: bool) -> Vec<f64> {
    let mut scene = ChartScene::new("ss-line", "SupersampleLine", 40.0, 40.0, Some(Rgba8::WHITE));
    let (a, b) =
        if horizontal { (PointPt::new(0.0, at_pt), PointPt::new(40.0, at_pt)) } else { (PointPt::new(at_pt, 0.0), PointPt::new(at_pt, 40.0)) };
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(a, b),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, width_pt)),
        clip: None,
    });
    let px = 40 * u32::from(dpi) / 72;
    let target = RenderTargetSpec { width_px: px, height_px: px, dpi };
    let img = render_scene_with_options(&scene, target, RenderOptions { precise: true, supersample: true, ..RenderOptions::default() })
        .expect("supersampled line");
    let mid = px / 2;
    (0..px)
        .map(|i| {
            let (x, y) = if horizontal { (mid, i) } else { (i, mid) };
            1.0 - f64::from(img.rgba[((y * px + x) * 4) as usize]) / 255.0
        })
        .collect()
}

#[test]
fn supersampled_straight_lines_cover_whole_output_pixels() {
    // CB-2024: snapping to the doubled grid left axis lines half covering two output pixels.
    for horizontal in [false, true] {
        for at_pt in [10.0, 10.25, 10.5, 10.75, 20.1] {
            for (width_pt, dpi, expected_px) in [(1.0, 72, 1.0), (0.75, 144, 2.0), (1.0, 216, 3.0)] {
                let ink = supersampled_ink_profile(width_pt, at_pt, dpi, horizontal);
                assert!(ink.iter().all(|&v| v < 0.01 || v > 0.99), "blurred {width_pt} pt line at {at_pt} pt, {dpi} dpi: {ink:?}");
                assert!((ink.iter().sum::<f64>() - expected_px).abs() < 0.05, "line width at {at_pt} pt, {dpi} dpi: {ink:?}");
            }
        }
    }
}

#[test]
fn supersampled_thin_diagonal_lines_never_break_up() {
    // CB-2026: the hard coverage threshold erased samples of strokes thinner than one sample.
    let mut scene = ChartScene::new("ss-hair", "Hairline", 60.0, 60.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(0.0, 5.3), PointPt::new(60.0, 48.9)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.2)),
        clip: None,
    });
    let target = RenderTargetSpec { width_px: 60, height_px: 60, dpi: 72 };
    let img = render_scene_with_options(&scene, target, RenderOptions { precise: true, supersample: true, ..RenderOptions::default() })
        .expect("hairline render");
    for x in 1..59usize {
        let ink: f64 = (0..60usize).map(|y| 1.0 - f64::from(img.rgba[(y * 60 + x) * 4]) / 255.0).sum();
        assert!((0.15..0.6).contains(&ink), "hairline column {x} has uneven ink {ink}");
    }
}

#[test]
fn small_text_snaps_by_whole_pixels_across_zero() {
    // CB-2025: `round()` sends 0.5 up but -0.5 down, so panning across zero moved text by two pixels.
    let snapped_x = |tx: f64| tx + small_text_snap_delta_px(tx, 20.0, 8.0, 0.0, Affine::IDENTITY).0;
    let snapped_y = |ty: f64| ty + small_text_snap_delta_px(10.0, ty, 8.0, 0.0, Affine::IDENTITY).1;
    for start in [-3.5, -3.25, -2.75] {
        for step in 0..6 {
            let at = start + f64::from(step);
            assert_eq!(snapped_x(at + 1.0) - snapped_x(at), 1.0, "x pan step from {at}");
            assert_eq!(snapped_y(at + 1.0) - snapped_y(at), 1.0, "y pan step from {at}");
        }
    }
}

#[test]
fn scene_renderer_reuses_buffers_and_matches_stateless_and_multithreaded() {
    use curvebook_text::ExportTypography;

    use super::{RenderOptions, SceneRenderer};

    let mut scene = ChartScene::new("reuse", "Reuse", 120.0, 80.0, Some(Rgba8::WHITE));
    for i in 0..40u32 {
        let x = 6.0 + f64::from(i) * 2.6;
        let y = 10.0 + ((f64::from(i) * 0.35).sin() * 25.0 + 30.0);
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(x, y, 5.5, 5.5)),
            fill: Some(FillPaint::solid(Rgba8::rgba(20, 90, 200, 180))),
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.75)),
            clip: None,
        });
    }

    let mut st = SceneRenderer::new();
    let mut mt = SceneRenderer::with_threads(4);
    let t1 = RenderTargetSpec { width_px: 120, height_px: 80, dpi: 72 };
    let t2 = RenderTargetSpec { width_px: 240, height_px: 160, dpi: 144 };
    let opts = RenderOptions::default();

    let ref1 = render_scene(&scene, t1).expect("ref1");
    let st1 = st.render_scene(&scene, t1, opts, ExportTypography::global_default(), None).expect("st1");
    let mt1 = mt.render_scene(&scene, t1, opts, ExportTypography::global_default(), None).expect("mt1");
    assert_eq!(st1.rgba, ref1.rgba, "single-threaded SceneRenderer must match stateless render");
    assert_eq!(mt1.rgba, ref1.rgba, "multi-threaded SceneRenderer must be pixel-identical to single-threaded");

    // Resize reuse check.
    let ref2 = render_scene(&scene, t2).expect("ref2");
    let st2 = st.render_scene(&scene, t2, opts, ExportTypography::global_default(), None).expect("st2");
    let mt2 = mt.render_scene(&scene, t2, opts, ExportTypography::global_default(), None).expect("mt2");
    assert_eq!(st2.rgba, ref2.rgba, "resized SceneRenderer must match stateless render");
    assert_eq!(mt2.rgba, ref2.rgba, "resized multi-threaded SceneRenderer must match stateless render");

    // Viewport reuse check.
    let vp_ref = render_viewport_words(&scene, 100, 70, [2.0, 0.0, 0.0, 2.0, -20.0, -10.0], CanvasPreviewFilter::Normal).expect("vp_ref");
    let vp_st = st.render_viewport_words(&scene, 100, 70, [2.0, 0.0, 0.0, 2.0, -20.0, -10.0], CanvasPreviewFilter::Normal).expect("vp_st");
    assert_eq!(vp_st.pixels, vp_ref.pixels);
}

#[test]
fn recommended_render_threads_caps_and_avoids_single_core_spin() {
    use super::recommended_render_threads;

    assert_eq!(recommended_render_threads(0), 0);
    assert_eq!(recommended_render_threads(1), 0);
    assert_eq!(recommended_render_threads(2), 1);
    assert_eq!(recommended_render_threads(4), 3);
    assert_eq!(recommended_render_threads(9), 8);
    assert_eq!(recommended_render_threads(24), 8);
}

#[test]
fn vello_point_finite_and_curve_bound_guards() {
    use super::vello_backend::{MAX_CURVE_COORD_PX, PointPx, point_within_curve_bound};
    use vello_cpu::kurbo::Point;

    assert!(PointPx::new(0.0, -42.5).is_finite());
    assert!(!PointPx::new(f64::NAN, 1.0).is_finite());
    assert!(!PointPx::new(1.0, f64::INFINITY).is_finite());
    assert!(!PointPx::new(f64::NEG_INFINITY, 0.0).is_finite());

    assert!(point_within_curve_bound(Point::new(0.0, 0.0)));
    assert!(point_within_curve_bound(Point::new(MAX_CURVE_COORD_PX, -MAX_CURVE_COORD_PX)));
    assert!(!point_within_curve_bound(Point::new(MAX_CURVE_COORD_PX + 1.0, 0.0)));
    assert!(!point_within_curve_bound(Point::new(0.0, -(MAX_CURVE_COORD_PX + 1.0))));
    assert!(!point_within_curve_bound(Point::new(f64::NAN, 0.0)));
}

#[test]
fn thin_sigmoidal_cubic_stroke_has_zero_column_dropouts() {
    let mut scene = ChartScene::new("thin-sigmoid", "Thin Sigmoid", 200.0, 100.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(10.0, 85.0)),
                PathCmd::CubicTo { c1: PointPt::new(85.0, 85.0), c2: PointPt::new(115.0, 15.0), to: PointPt::new(190.0, 15.0) },
            ],
        },
        fill: None,
        stroke: Some(StrokePaint { color: Rgba8::BLACK, width_pt: 0.5, dash: LineDashStyle::Solid, cap: LineCap::Round, join: LineJoin::Round }),
        clip: None,
    });
    let target = RenderTargetSpec { width_px: 200, height_px: 100, dpi: 72 };
    let img = render_scene(&scene, target).expect("thin sigmoid render");

    let mut missing_cols = Vec::new();
    for x in 12..188u32 {
        let has_ink = (0..100u32).any(|y| {
            let idx = ((y * img.width_px + x) * 4) as usize;
            img.rgba.get(idx).copied().unwrap_or(255) < 255
        });
        if !has_ink {
            missing_cols.push(x);
        }
    }
    assert!(missing_cols.is_empty(), "0.5 px curved sigmoidal stroke had dropout gaps at x-columns: {missing_cols:?}");
}

#[test]
fn render_raster_image_with_bounds_rejects_extreme_and_subnormal_bounds_without_painting() {
    use curvebook_chart::SceneRasterImage;
    use curvebook_doc::{CropInsetsPt, ImageMimeKind};

    let solid_red = [220u8, 20, 20, 255].repeat(4);
    let clip = super::ClipRectPx { min_x: 0.0, min_y: 0.0, max_x: 20.0, max_y: 20.0 };
    let bad_bounds = [
        RectPt { x: 1e308, y: 1e308, width: 1e308, height: 1e308 },
        RectPt { x: 5.0, y: 5.0, width: 1e-320, height: 10.0 },
        RectPt { x: 5.0, y: 5.0, width: 10.0, height: 1e-320 },
        RectPt { x: f64::NAN, y: 0.0, width: 10.0, height: 10.0 },
    ];
    for bounds in bad_bounds {
        let mut dst = super::RasterImage { width_px: 20, height_px: 20, dpi: 72, rgba: vec![255; 20 * 20 * 4] };
        let prim = SceneRasterImage {
            asset_id: String::from("bad-bounds"),
            media_type: ImageMimeKind::Png,
            pixel_size: (2, 2),
            rgba: solid_red.clone().into(),
            bounds_pt: bounds,
            crop: CropInsetsPt::default(),
            rotation_deg: 15.0,
            clip: None,
            content_hash: Default::default(),
        };
        super::image::render_raster_image_with_bounds(&mut dst, &prim, bounds, 1.0, 1.0, clip);
        assert!(dst.rgba.as_chunks::<4>().0.iter().all(|px| *px == [255, 255, 255, 255]), "degenerate bounds {bounds:?} must not paint pixels");
    }
}

#[test]
fn opaque_circle_batch_preserves_z_order_borders_and_larger_colocated_circles() {
    let fill = Some(FillPaint::solid(Rgba8::rgb(220, 30, 30)));
    let stroke = Some(StrokePaint::solid(Rgba8::BLACK, 2.0));

    // 1. Overlapping circles (r = 12 px > stamped limit): circle 2's black border inside
    //    circle 1's red interior must remain visible rather than erased by a 2-pass union.
    let mut overlap = ChartScene::new("overlap-circles", "Overlap Circles", 80.0, 60.0, Some(Rgba8::WHITE));
    overlap.primitives.push(ScenePrimitive::Path { path: cubic_circle_path(30.0, 30.0, 12.0, true), fill, stroke, clip: None });
    overlap.primitives.push(ScenePrimitive::Path { path: cubic_circle_path(40.0, 30.0, 12.0, true), fill, stroke, clip: None });
    let img = render_scene(&overlap, RenderTargetSpec { width_px: 80, height_px: 60, dpi: 72 }).expect("overlap render");
    // Pixel (28, 30) is on circle 2's left stroke (distance 12 from x=40) inside circle 1's interior (distance 2 from x=30).
    let border_idx = (30 * 80 + 28) * 4;
    let border_px = &img.rgba[border_idx..border_idx + 4];
    assert!(
        border_px[0] < 80 && border_px[1] < 80 && border_px[2] < 80,
        "overlapping second circle's black border must not be erased by first circle's fill; got {border_px:?}"
    );

    // 2. Co-located small (r = 2 px) then larger (r = 4.5 px) circles at the same center:
    //    quantized dedup must include radius/width so the larger circle is not dropped.
    let mut coloc = ChartScene::new("coloc-circles", "Colocated Circles", 40.0, 40.0, Some(Rgba8::WHITE));
    coloc.primitives.push(ScenePrimitive::Path { path: cubic_circle_path(20.0, 20.0, 2.0, true), fill, stroke, clip: None });
    coloc.primitives.push(ScenePrimitive::Path { path: cubic_circle_path(20.0, 20.0, 4.5, true), fill, stroke, clip: None });
    let coloc_img = render_scene(&coloc, RenderTargetSpec { width_px: 40, height_px: 40, dpi: 72 }).expect("coloc render");
    // Pixel (24, 20) is at distance 4 from center: outside r=2+1=3, inside r=4.5+1=5.5.
    let ring_idx = (20 * 40 + 24) * 4;
    let ring_px = &coloc_img.rgba[ring_idx..ring_idx + 4];
    assert_ne!(ring_px, &[255, 255, 255, 255], "larger co-located circle must not be dropped by dedup");
}

#[test]
fn render_viewport_words_and_scene_words_match_raster_image_pixels() {
    let mut scene = ChartScene::new("words-parity", "WordsParity", 120.0, 90.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(15.0, 12.0, 70.0, 50.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(35, 115, 200))),
        stroke: Some(StrokePaint::solid(Rgba8::rgb(200, 40, 60), 2.0)),
        clip: None,
    });
    let target = RenderTargetSpec { width_px: 120, height_px: 90, dpi: 96 };
    let full_img = render_scene(&scene, target).expect("scene image");
    let full_words = super::render_scene_words(&scene, target, CanvasPreviewFilter::Normal).expect("scene words");
    assert_eq!(full_words.as_rgba_bytes(), full_img.rgba.as_slice(), "render_scene_words must match render_scene");
    let affine = [f64::from(target.width_px) / scene.width_pt, 0.0, 0.0, f64::from(target.height_px) / scene.height_pt, 0.0, 0.0];
    for filter in [CanvasPreviewFilter::Normal, CanvasPreviewFilter::GrayscalePrint, CanvasPreviewFilter::Deuteranopia] {
        let mut expected = full_img.clone();
        if filter != CanvasPreviewFilter::Normal {
            super::apply_canvas_preview_filter(&mut expected, filter);
        }
        let vp_words = render_viewport_words(&scene, target.width_px, target.height_px, affine, filter).expect("viewport words");
        assert_eq!(vp_words.width_px, expected.width_px);
        assert_eq!(vp_words.height_px, expected.height_px);
        assert_eq!(vp_words.as_rgba_bytes(), expected.rgba.as_slice(), "filter {filter:?} viewport words must match filtered RasterImage");
    }
}

#[test]
fn default_export_render_uses_mipmaps_and_from_scene_strict_computes_effective_dpi() {
    // CB-1784: Default render_scene (export path) must enable mipmaps so a 64x64 checkerboard
    // shrunk to 8x8 averages smoothly to mid-gray instead of aliasing to pure black or white.
    assert!(RenderOptions::default().image_mips);
    let (w, h) = (64u32, 64u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = if (x + y) % 2 == 0 { 0u8 } else { 255u8 };
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let mut scene = ChartScene::new("export-mip", "ExportMip", 8.0, 8.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::RasterImage(make_raster_prim("checker", w, h, rgba, RectPt::new(0.0, 0.0, 8.0, 8.0))));
    let img = render_scene(&scene, RenderTargetSpec { width_px: 8, height_px: 8, dpi: 72 }).expect("default export render");
    for &[r, g, b, a] in img.rgba.as_chunks::<4>().0 {
        assert_eq!(a, 255);
        assert!(r.abs_diff(128) <= 2 && g.abs_diff(128) <= 2 && b.abs_diff(128) <= 2, "expected smooth mip gray (~128), got ({r},{g},{b},{a})");
    }

    // CB-1788 / CB-1779: 3.5-inch (252 pt) figure exported with width_px=2400 and dpi=None
    // must report effective physical DPI = round(2400 / 3.5) = 686 (not 300).
    let fig = ChartScene::new("fig-dpi", "FigDpi", 252.0, 180.0, None);
    let spec = RenderTargetSpec::from_scene_strict(&fig, Some(2400), None, None, 300).expect("strict target");
    assert_eq!(spec.width_px, 2400);
    assert_eq!(spec.dpi, 686);
    let explicit = RenderTargetSpec::from_scene_strict(&fig, Some(2400), None, Some(300), 300).expect("explicit dpi");
    assert_eq!(explicit.dpi, 300);
}
