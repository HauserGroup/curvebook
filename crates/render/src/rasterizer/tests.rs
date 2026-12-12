use super::*;
use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, ScenePrimitive, StrokePaint};
use curvebook_chart::{LineCap, LineJoin, PositionedText};
use curvebook_palette::{LineDashStyle, Rgba8};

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
fn circle_stamp_cache_preserves_aa_determinism_clipping_and_non_ellipse_rejection() {
    // Both start-top (xy) and start-right (survival_cat) circles must be detected and render identically.
    let p_top = cubic_circle_path(32.3, 32.6, 4.0, true);
    let p_right = cubic_circle_path(32.3, 32.6, 4.0, false);
    assert!(try_extract_axis_aligned_ellipse(&p_top, 1.5, 1.5).is_some());
    assert!(try_extract_axis_aligned_ellipse(&p_right, 1.5, 1.5).is_some());

    // A 4-cubic non-ellipse squircle whose endpoints sit on axes must NOT trigger the ellipse fast-path.
    let squircle = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(20.0, 10.0)),
            PathCmd::CubicTo { c1: PointPt::new(29.0, 10.0), c2: PointPt::new(30.0, 11.0), to: PointPt::new(30.0, 20.0) },
            PathCmd::CubicTo { c1: PointPt::new(30.0, 29.0), c2: PointPt::new(29.0, 30.0), to: PointPt::new(20.0, 30.0) },
            PathCmd::CubicTo { c1: PointPt::new(11.0, 30.0), c2: PointPt::new(10.0, 29.0), to: PointPt::new(10.0, 20.0) },
            PathCmd::CubicTo { c1: PointPt::new(10.0, 11.0), c2: PointPt::new(11.0, 10.0), to: PointPt::new(20.0, 10.0) },
            PathCmd::Close,
        ],
    };
    assert!(try_extract_axis_aligned_ellipse(&squircle, 1.0, 1.0).is_none());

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
            assert_eq!(&img_clip_a.rgba[idx..idx + 4], &[0, 0, 0, 0], "pixel ({x},{y}) leaked left of clip");
        }
    }

    // Verify crisp AA edges (intermediate blended pixels) and solid center on filled+stroked circle.
    let center_idx = (32 * 120 + 32) * 4;
    let center_px = &img_top.rgba[center_idx..center_idx + 4];
    assert_ne!(center_px, &[255, 255, 255, 255], "circle center must not stay white");
    let aa_edges = img_top.rgba.as_chunks::<4>().0.iter().filter(|px| px[0] > 0 && px[0] < 255 && px[2] > 0 && px[2] < 255).count();
    assert!(aa_edges >= 8, "expected smooth AA rim on stamped circle, got {aa_edges}");

    // Subpixel axis-aligned rect fast path must match general scanline polygon coverage exactly.
    let mut fast_rect_scene = ChartScene::new("rect-fast", "RectFast", 60.0, 60.0, Some(Rgba8::WHITE));
    fast_rect_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(10.25, 10.6, 15.5, 12.25)),
        fill: Some(FillPaint::solid(Rgba8::rgba(20, 110, 190, 180))),
        stroke: None,
        clip: Some(RectPt::new(12.1, 11.2, 12.4, 10.5)),
    });
    let img_rect_fast = render_scene(&fast_rect_scene, RenderTargetSpec { width_px: 60, height_px: 60, dpi: 72 }).expect("fast rect");
    let mut ref_img = RasterImage::new(60, 60, 72, Rgba8::WHITE).expect("ref img");
    let mut ref_scratch = RasterScratch::new(true);
    flatten_path_into(&Path2D::rect(RectPt::new(10.25, 10.6, 15.5, 12.25)), 1.0, 1.0, None, &mut ref_scratch.subpaths, &mut ref_scratch.vec_pool);
    fill_subpaths_target(
        ScanTarget::Image { img: &mut ref_img, color: Rgba8::rgba(20, 110, 190, 180) },
        &ref_scratch.subpaths,
        FillRule::NonZero,
        ClipRectPx::from_rect_pt(RectPt::new(12.1, 11.2, 12.4, 10.5), 1.0, 1.0).expect("clip"),
        &mut ref_scratch.scan,
    );
    assert_eq!(img_rect_fast.rgba, ref_img.rgba, "fast rect path must match scanline fill bit-for-bit");
}

#[test]
fn small_poly_marker_stamps_and_cache_overflow_fallback_remain_deterministic() {
    // Test repeated diamond/triangle/cross markers plus > MAX_CACHED_BAKED_STAMPS unique colors.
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
fn stroked_near_circle_ellipse_under_non_uniform_scale_uses_stamp_cache_deterministically() {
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
    // Center pixel (56, 50) should be the blue fill; rim pixel (60, 50) should have dark stroke ink.
    let center_idx = (50 * 112 + 56) * 4;
    assert_eq!(&img_a.rgba[center_idx..center_idx + 4], &[40, 120, 220, 255]);
    let dark_stroke_pixels = img_a.rgba.as_chunks::<4>().0.iter().filter(|px| px[0] < 35 && px[1] < 35 && px[2] < 35).count();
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
    // Two concentric clockwise squares (<= 24 cmds so it also tests bypassing the small-poly NonZero stamp cache).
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
fn glyph_stamp_cache_reuses_masks_deterministically_and_respects_clip_and_size_guard() {
    use curvebook_chart::TextAnchor;
    use curvebook_text::RichText;

    let mut img = RasterImage::new(160, 80, 96, Rgba8::WHITE).expect("canvas");
    let clip = ClipRectPx::from_canvas(160, 80);
    let mut scratch = RasterScratch::new(true);

    // Render 16 identical labels at integer-pixel x/y offsets so subpixel phases collide and hit cache.
    for row in 0..4 {
        for col in 0..4 {
            let text = PositionedText {
                rich: RichText::plain("0123"),
                anchor_pt: PointPt::new(12.0 + f64::from(col) * 36.0, 18.0 + f64::from(row) * 16.0),
                anchor: TextAnchor::Start,
                font_size_pt: 9.0,
                rotation_deg: 0.0,
                color: Rgba8::BLACK,
            };
            render_text(&mut img, &text, (1.0, 1.0), clip, curvebook_text::ExportTypography::global_default(), None, &mut scratch);
        }
    }
    let cached_after_grid = scratch.stamps.glyph_masks.len();
    assert!(cached_after_grid > 0 && cached_after_grid <= 4, "expected <= 4 cached glyph masks for '0123', got {cached_after_grid}");
    assert!(img.rgba.as_chunks::<4>().0.iter().any(|px| px[0] < 200), "stamped glyphs must draw visible ink");

    // Determinism check: a fresh render of the same scene produces byte-identical RGBA output.
    let mut img2 = RasterImage::new(160, 80, 96, Rgba8::WHITE).expect("canvas2");
    let mut scratch2 = RasterScratch::new(true);
    for row in 0..4 {
        for col in 0..4 {
            let text = PositionedText {
                rich: RichText::plain("0123"),
                anchor_pt: PointPt::new(12.0 + f64::from(col) * 36.0, 18.0 + f64::from(row) * 16.0),
                anchor: TextAnchor::Start,
                font_size_pt: 9.0,
                rotation_deg: 0.0,
                color: Rgba8::BLACK,
            };
            render_text(&mut img2, &text, (1.0, 1.0), clip, curvebook_text::ExportTypography::global_default(), None, &mut scratch2);
        }
    }
    assert_eq!(img.rgba, img2.rgba, "glyph stamp cache must be byte-deterministic");

    // Oversized glyph (> 2 * MAX_STAMP_RADIUS_PX) falls back to direct rasterization without entering cache.
    let mut giant_img = RasterImage::new(160, 100, 96, Rgba8::WHITE).expect("giant canvas");
    let giant_clip = ClipRectPx::from_canvas(160, 100);
    let giant = PositionedText {
        rich: RichText::plain("A"),
        anchor_pt: PointPt::new(10.0, 88.0),
        anchor: TextAnchor::Start,
        font_size_pt: 80.0,
        rotation_deg: 0.0,
        color: Rgba8::rgb(180, 20, 20),
    };
    render_text(&mut giant_img, &giant, (1.0, 1.0), giant_clip, curvebook_text::ExportTypography::global_default(), None, &mut scratch);
    assert_eq!(scratch.stamps.glyph_masks.len(), cached_after_grid, "oversized glyph must bypass stamp cache");
    assert!(giant_img.rgba.as_chunks::<4>().0.iter().any(|px| px[0] > 150 && px[1] < 100), "oversized fallback glyph must still draw");
}

#[test]
fn extreme_font_size_descender_and_rotated_glyphs_do_not_overflow_stamp_bounds() {
    // CB-614: huge finite `font_size_pt` (e.g. 1e10) with descenders/rotation must not overflow `i32`
    // subtraction in `try_rasterize_glyph_stamped`.
    use curvebook_chart::{PointPt, PositionedText, TextAnchor};
    use curvebook_text::RichText;

    let mut img = RasterImage::new(64, 64, 96, Rgba8::WHITE).expect("canvas");
    let clip = ClipRectPx::from_canvas(64, 64);
    let mut scratch = RasterScratch::new(true);
    for rotation_deg in [0.0, 45.0, 90.0] {
        let text = PositionedText {
            rich: RichText::plain("gpy"),
            anchor_pt: PointPt::new(32.0, 32.0),
            anchor: TextAnchor::Start,
            font_size_pt: 1e10,
            rotation_deg,
            color: Rgba8::BLACK,
        };
        render_text(&mut img, &text, (1.0, 1.0), clip, curvebook_text::ExportTypography::global_default(), None, &mut scratch);
    }
    assert_eq!(scratch.stamps.glyph_masks.len(), 0, "extreme-size glyphs must never enter stamp cache");
}

#[test]
fn orthogonal_strokes_snap_to_whole_pixels_and_diagonals_stay_antialiased() {
    // F2.10 / FD10:
    // 1) 1 pt horizontal & vertical axes at 72 dpi (1 px) cover exact whole pixels (zero partial edge pixels).
    // 2) 1 pt horizontal & vertical axes at 300 dpi (nominally 4.167 px -> 4 px) cover exact 4 whole pixels.
    // 3) Adjacent filled+stroked bars sharing a fractional boundary have zero 1 px gap and zero double-width seam.
    // 4) A diagonal line remains anti-aliased (contains partially covered edge pixels).
    use curvebook_chart::{ChartScene, FillPaint, Path2D, PointPt, RectPt, ScenePrimitive, StrokePaint};

    let pixel_r = |img: &RasterImage, x: u32, y: u32| -> u8 {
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
