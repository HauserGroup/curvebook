use curvebook_chart::{ChartScene, Path2D, PathCmd, ScenePrimitive, compile_graph};
use curvebook_doc::{
    Cell, ColorChannelMapping, ColorScale, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, GroupedTable, MultipleVariablesTable,
    MultivariateGraphEncoding, MultivariatePlotMode, ProjectDocument, SheetId, SizeChannelMapping, SubcolumnMode, TableArchetype, VariableRole,
};
use curvebook_palette::{ColorRamp, ColormapId, Rgba8};

use crate::common::TestResult;

fn build_heatmap_doc(vals: &[Option<f64>], color: ColorChannelMapping) -> TestResult<(ProjectDocument, GraphSheet)> {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), vals.len().max(1), 1)?;
    grp.row_titles = vec![String::from("R1")];
    for (c, &v_opt) in vals.iter().enumerate() {
        grp.data_sets[c].title = format!("C{}", c + 1);
        grp.data_sets[c].cells[0][0] = match v_opt {
            Some(v) => Cell::number(v),
            None => Cell::empty(),
        };
    }
    let ds = DataSheet::new(SheetId::new("hm-cb-ds"), "HeatmapDS", TableArchetype::Grouped(grp))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("hm-cb-g"), &ds)?;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 0,
        color,
        size: SizeChannelMapping::Constant { radius_pt: 4.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds)?;
    doc.add_graph_sheet(gs.clone())?;
    Ok((doc, gs))
}

fn build_bubble_doc(points: &[(f64, f64, Option<f64>)], color: ColorChannelMapping) -> TestResult<(ProjectDocument, GraphSheet)> {
    let mut mv = MultipleVariablesTable::new(3, points.len().max(1))?;
    mv.variables[0].title = String::from("X");
    mv.variables[1].title = String::from("Y");
    mv.variables[2].title = String::from("Z");
    mv.variables[2].lock_role(VariableRole::Continuous);
    for (r, &(x, y, z_opt)) in points.iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(x);
        mv.variables[1].cells[r] = Cell::number(y);
        mv.variables[2].cells[r] = match z_opt {
            Some(z) => Cell::number(z),
            None => Cell::empty(),
        };
    }
    let ds = DataSheet::new(SheetId::new("mv-cb-ds"), "MvDS", TableArchetype::MultipleVariables(mv))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("mv-cb-g"), &ds)?;
    gs.spec.kind = GraphKind::MultipleVariables;
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color,
        size: SizeChannelMapping::Constant { radius_pt: 5.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds)?;
    doc.add_graph_sheet(gs.clone())?;
    Ok((doc, gs))
}

fn heatmap_tile_fills(scene: &ChartScene) -> Vec<Rgba8> {
    // Heatmap tiles are stroked rects with solid fills; colorbar gradient bands have stroke: None,
    // and colorbar end-caps are 3-vertex closed triangles (not 4-vertex rects).
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: Some(_), .. } if !is_triangle_path(path) => Some(f.color),
            _ => None,
        })
        .collect()
}

fn is_triangle_path(path: &Path2D) -> bool {
    matches!(path.commands.as_slice(), [PathCmd::MoveTo(_), PathCmd::LineTo(_), PathCmd::LineTo(_), PathCmd::Close])
}

fn triangle_caps(scene: &ChartScene) -> Vec<(Rgba8, [f64; 3])> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: Some(_), .. } => match path.commands.as_slice() {
                [PathCmd::MoveTo(a), PathCmd::LineTo(b), PathCmd::LineTo(c), PathCmd::Close] => Some((f.color, [a.y, b.y, c.y])),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn colorbar_band_fills(scene: &ChartScene) -> Vec<Rgba8> {
    // Colorbar gradient steps/bands are narrow solid-filled rects (width <= 24pt) with stroke: None
    // (excluding the full-canvas paper background rect at prim[0]).
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: None, .. } => match path.commands.as_slice() {
                [PathCmd::MoveTo(a), PathCmd::LineTo(b), ..] if (b.x - a.x).abs() <= 24.0 => Some(f.color),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn scene_texts(scene: &ChartScene) -> Vec<String> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect()
}

fn bubble_marker_fills(scene: &ChartScene) -> Vec<Rgba8> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: Some(_), clip: Some(_) }
                if path.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. })) =>
            {
                Some(f.color)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn heatmap_clip_nan_colors_and_colorbar_triangular_caps() -> TestResult {
    let low = Rgba8::rgb(12, 45, 210);
    let high = Rgba8::rgb(220, 30, 40);
    let nan_c = Rgba8::rgb(132, 138, 146);
    let ramp = ColorRamp::Named { id: ColormapId::Viridis, reversed: false };

    let color = ColorChannelMapping::Continuous {
        column: 0,
        ramp: ramp.clone(),
        domain_clamp: Some((0.0, 10.0)),
        scale: ColorScale::Linear,
        color_bins: None,
        lowclip: Some(low),
        highclip: Some(high),
        nan_color: Some(nan_c),
        center: None,
    };
    // Out-of-range low (-5), in-range (0, 5, 10), out-of-range high (25), and missing/NaN (None, f64::NAN).
    let (doc, gs) = build_heatmap_doc(&[Some(-5.0), Some(0.0), Some(5.0), Some(10.0), Some(25.0), None, Some(f64::NAN)], color)?;
    let scene = compile_graph(&gs, &doc)?;

    let tiles = heatmap_tile_fills(&scene);
    assert_eq!(tiles.len(), 7, "all 7 tiles including NaN/missing must be solid-filled when nan_color is set");
    assert_eq!(tiles[0], low);
    assert_eq!(tiles[1], ramp.sample(0.0));
    assert_eq!(tiles[2], ramp.sample(0.5));
    assert_eq!(tiles[3], ramp.sample(1.0));
    assert_eq!(tiles[4], high);
    assert_eq!(tiles[5], nan_c);
    assert_eq!(tiles[6], nan_c);

    let caps = triangle_caps(&scene);
    assert_eq!(caps.len(), 2, "expected top and bottom triangular end-caps on colorbar: {caps:?}");
    let top_cap = caps.iter().find(|(c, _)| *c == high).ok_or("missing highclip cap")?;
    let bot_cap = caps.iter().find(|(c, _)| *c == low).ok_or("missing lowclip cap")?;
    // Top cap apex (vertex 1) must be strictly above its base (vertex 0 & 2).
    assert!(top_cap.1[1] < top_cap.1[0], "highclip triangle must point upward: {top_cap:?}");
    // Bottom cap apex (vertex 1) must be strictly below its base (vertex 0 & 2).
    assert!(bot_cap.1[1] > bot_cap.1[0], "lowclip triangle must point downward: {bot_cap:?}");

    // Single-cap configurations emit exactly 1 triangular cap.
    let mut color_only_low = ColorChannelMapping::continuous(0, ramp.clone(), Some((0.0, 10.0)));
    if let ColorChannelMapping::Continuous { lowclip, .. } = &mut color_only_low {
        *lowclip = Some(low);
    }
    let (doc_low, gs_low) = build_heatmap_doc(&[Some(-1.0), Some(5.0), Some(15.0)], color_only_low)?;
    let scene_low = compile_graph(&gs_low, &doc_low)?;
    assert_eq!(triangle_caps(&scene_low), vec![(low, triangle_caps(&scene_low)[0].1)]);
    assert_eq!(heatmap_tile_fills(&scene_low), vec![low, ramp.sample(0.5), ramp.sample(1.0)]);

    // Default (no clips, no nan_color) emits 0 triangular caps and clamps out-of-range to ramp endpoints.
    let (doc_def, gs_def) =
        build_heatmap_doc(&[Some(-1.0), Some(5.0), Some(15.0), None], ColorChannelMapping::continuous(0, ramp.clone(), Some((0.0, 10.0))))?;
    let scene_def = compile_graph(&gs_def, &doc_def)?;
    assert!(triangle_caps(&scene_def).is_empty());
    assert_eq!(heatmap_tile_fills(&scene_def), vec![ramp.sample(0.0), ramp.sample(0.5), ramp.sample(1.0)]);
    Ok(())
}

#[test]
fn bubble_scatter_clip_and_nan_colors_render_expected_marks_and_caps() -> TestResult {
    let low = Rgba8::rgb(15, 90, 240);
    let high = Rgba8::rgb(240, 40, 20);
    let nan_c = Rgba8::rgb(160, 150, 140);
    let ramp = ColorRamp::Named { id: ColormapId::Plasma, reversed: false };

    let color = ColorChannelMapping::Continuous {
        column: 2,
        ramp: ramp.clone(),
        domain_clamp: Some((0.0, 10.0)),
        scale: ColorScale::Linear,
        color_bins: None,
        lowclip: Some(low),
        highclip: Some(high),
        nan_color: Some(nan_c),
        center: None,
    };
    let pts = [(1.0, 1.0, Some(-3.0)), (2.0, 2.0, Some(5.0)), (3.0, 3.0, Some(20.0)), (4.0, 4.0, None), (5.0, 5.0, Some(f64::NAN))];
    let (doc, gs) = build_bubble_doc(&pts, color)?;
    let scene = compile_graph(&gs, &doc)?;

    let fills = bubble_marker_fills(&scene);
    assert_eq!(fills.len(), 5);
    let rgb = |c: Rgba8| (c.r, c.g, c.b);
    let mid = ramp.sample(0.5);
    assert_eq!(rgb(fills[0]), rgb(low));
    assert_eq!(rgb(fills[1]), rgb(mid));
    assert_eq!(rgb(fills[2]), rgb(high));
    assert_eq!(rgb(fills[3]), rgb(nan_c));
    assert_eq!(rgb(fills[4]), rgb(nan_c));

    let caps = triangle_caps(&scene);
    assert_eq!(caps.len(), 2);
    assert!(caps.iter().any(|(c, _)| *c == low));
    assert!(caps.iter().any(|(c, _)| *c == high));
    Ok(())
}

#[test]
fn stepped_color_bins_discretize_both_heatmap_scatter_and_colorbar() -> TestResult {
    let ramp = ColorRamp::Named { id: ColormapId::Cividis, reversed: false };
    let low = Rgba8::rgb(0, 0, 128);
    let high = Rgba8::rgb(128, 0, 0);

    // 4 bins over [0, 100]: [0,25)->0.0, [25,50)->1/3, [50,75)->2/3, [75,100]->1.0.
    let hm_color = ColorChannelMapping::Continuous {
        column: 0,
        ramp: ramp.clone(),
        domain_clamp: Some((0.0, 100.0)),
        scale: ColorScale::Linear,
        color_bins: Some(4),
        lowclip: Some(low),
        highclip: Some(high),
        nan_color: None,
        center: None,
    };
    let (doc_hm, gs_hm) =
        build_heatmap_doc(&[Some(-1.0), Some(10.0), Some(24.9), Some(25.0), Some(60.0), Some(80.0), Some(100.0), Some(105.0)], hm_color)?;
    let scene_hm = compile_graph(&gs_hm, &doc_hm)?;

    let expected_bins = [ramp.sample(0.0), ramp.sample(1.0 / 3.0), ramp.sample(2.0 / 3.0), ramp.sample(1.0)];
    let tiles = heatmap_tile_fills(&scene_hm);
    assert_eq!(tiles, vec![low, expected_bins[0], expected_bins[0], expected_bins[1], expected_bins[2], expected_bins[3], expected_bins[3], high]);

    let cb_bands = colorbar_band_fills(&scene_hm);
    assert_eq!(cb_bands.len(), 4, "binned colorbar must emit exactly N=4 crisp bands, got {}", cb_bands.len());
    // Colorbar draws top-to-bottom (highest bin first).
    assert_eq!(cb_bands, vec![expected_bins[3], expected_bins[2], expected_bins[1], expected_bins[0]]);
    assert_eq!(triangle_caps(&scene_hm).len(), 2);

    // Bubble scatter with 5 diverging bins: exact center value maps to ramp.sample(0.5).
    let div_ramp = ColorRamp::Named { id: ColormapId::DivergingBlueRed, reversed: false };
    let mv_color = ColorChannelMapping::Continuous {
        column: 2,
        ramp: div_ramp.clone(),
        domain_clamp: Some((-10.0, 10.0)),
        scale: ColorScale::Linear,
        color_bins: Some(5),
        lowclip: None,
        highclip: None,
        nan_color: None,
        center: Some(0.0),
    };
    let (doc_mv, gs_mv) = build_bubble_doc(&[(1.0, 1.0, Some(-10.0)), (2.0, 2.0, Some(0.0)), (3.0, 3.0, Some(10.0))], mv_color)?;
    let scene_mv = compile_graph(&gs_mv, &doc_mv)?;
    let mv_bands = colorbar_band_fills(&scene_mv);
    assert_eq!(mv_bands.len(), 5);
    assert_eq!(mv_bands[2], div_ramp.sample(0.5));
    let fills = bubble_marker_fills(&scene_mv);
    assert_eq!((fills[1].r, fills[1].g, fills[1].b), (div_ramp.sample(0.5).r, div_ramp.sample(0.5).g, div_ramp.sample(0.5).b));

    // Degenerate color_bins = Some(1) safely produces 1 constant band without divide-by-zero.
    let one_bin = ColorChannelMapping::Continuous {
        column: 0,
        ramp: ramp.clone(),
        domain_clamp: Some((0.0, 10.0)),
        scale: ColorScale::Linear,
        color_bins: Some(1),
        lowclip: None,
        highclip: None,
        nan_color: None,
        center: None,
    };
    let (doc_1, gs_1) = build_heatmap_doc(&[Some(0.0), Some(10.0)], one_bin)?;
    let scene_1 = compile_graph(&gs_1, &doc_1)?;
    assert_eq!(colorbar_band_fills(&scene_1), vec![ramp.sample(0.5)]);
    assert_eq!(heatmap_tile_fills(&scene_1), vec![ramp.sample(0.5), ramp.sample(0.5)]);
    Ok(())
}

#[test]
fn nonlinear_color_scale_log10_and_symlog10_decoupled_from_ramp() -> TestResult {
    let nan_c = Rgba8::rgb(110, 110, 110);
    let low = Rgba8::rgb(0, 80, 200);

    // 1. Log10 across [1, 1000] on Plasma: 10 -> 1/3, 100 -> 2/3, 0.1 -> lowclip, -2 -> nan_color + warning.
    let plasma = ColorRamp::Named { id: ColormapId::Plasma, reversed: false };
    let log_color = ColorChannelMapping::Continuous {
        column: 0,
        ramp: plasma.clone(),
        domain_clamp: Some((1.0, 1000.0)),
        scale: ColorScale::Log10,
        color_bins: None,
        lowclip: Some(low),
        highclip: None,
        nan_color: Some(nan_c),
        center: None,
    };
    let (doc_log, gs_log) = build_heatmap_doc(&[Some(0.1), Some(1.0), Some(10.0), Some(100.0), Some(1000.0), Some(-2.0), Some(0.0)], log_color)?;
    let scene_log = compile_graph(&gs_log, &doc_log)?;

    let tiles_log = heatmap_tile_fills(&scene_log);
    assert_eq!(tiles_log, vec![low, plasma.sample(0.0), plasma.sample(1.0 / 3.0), plasma.sample(2.0 / 3.0), plasma.sample(1.0), nan_c, nan_c]);
    assert!(
        scene_log.warnings.iter().any(|w| w.code == "non_positive_on_log_color_scale"),
        "expected F4.3 warning for <= 0 on Log10 color scale, got {:?}",
        scene_log.warnings
    );
    let texts_log = scene_texts(&scene_log);
    assert!(
        texts_log.iter().any(|t| t == "10") && texts_log.iter().any(|t| t == "100"),
        "expected Log10 decade ticks 10 and 100 on colorbar, got {texts_log:?}"
    );

    // 2. Symlog10 { linthresh: 1.0 } across [-100, 100] on DivergingBlueRed using the unified smooth
    //    `sgn(u) * log10(1 + |u| / linthresh)` transform shared with `AxisScale::Symlog10`.
    let div = ColorRamp::Named { id: ColormapId::DivergingBlueRed, reversed: false };
    let symlog_color = ColorChannelMapping::Continuous {
        column: 2,
        ramp: div.clone(),
        domain_clamp: Some((-100.0, 100.0)),
        scale: ColorScale::Symlog10 { linthresh: 1.0 },
        color_bins: None,
        lowclip: None,
        highclip: None,
        nan_color: None,
        center: Some(0.0),
    };
    let symlog_pts = [
        (1.0, 1.0, Some(-100.0)),
        (2.0, 2.0, Some(-10.0)),
        (3.0, 3.0, Some(-1.0)),
        (4.0, 4.0, Some(0.0)),
        (5.0, 5.0, Some(0.5)),
        (6.0, 6.0, Some(1.0)),
        (7.0, 7.0, Some(10.0)),
        (8.0, 8.0, Some(100.0)),
    ];
    let (doc_sym, gs_sym) = build_bubble_doc(&symlog_pts, symlog_color)?;
    let scene_sym = compile_graph(&gs_sym, &doc_sym)?;
    let fills_sym = bubble_marker_fills(&scene_sym);
    let axis_symlog = curvebook_math::AxisScale::Symlog10 { linthresh: 1.0 };
    for (i, (fill, &(_, _, z))) in fills_sym.iter().zip(symlog_pts.iter()).enumerate() {
        let v = z.expect("finite symlog z");
        let t = axis_symlog.normalize_in_domain(v, -100.0, 100.0).expect("axis symlog normalize");
        let exp = div.sample(t);
        assert_eq!((fill.r, fill.g, fill.b), (exp.r, exp.g, exp.b), "symlog bubble {i} (v={v}) at t={t}");
    }
    let texts_sym = scene_texts(&scene_sym);
    assert!(texts_sym.iter().any(|t| t == "0"), "expected 0 tick on symlog colorbar, got {texts_sym:?}");

    // 3. Auto-scaled Log10 skips non-positive values when determining domain [1, 100] and warns cleanly.
    let auto_log = ColorChannelMapping::Continuous {
        column: 0,
        ramp: plasma.clone(),
        domain_clamp: None,
        scale: ColorScale::Log10,
        color_bins: None,
        lowclip: None,
        highclip: None,
        nan_color: Some(nan_c),
        center: None,
    };
    let (doc_auto, gs_auto) = build_heatmap_doc(&[Some(-5.0), Some(1.0), Some(10.0), Some(100.0)], auto_log)?;
    let scene_auto = compile_graph(&gs_auto, &doc_auto)?;
    assert_eq!(heatmap_tile_fills(&scene_auto), vec![nan_c, plasma.sample(0.0), plasma.sample(0.5), plasma.sample(1.0)]);

    // 4. Degenerate invalid Symlog10 linthresh <= 0 falls back cleanly without NaN or panic.
    let bad_symlog = ColorChannelMapping::Continuous {
        column: 0,
        ramp: plasma,
        domain_clamp: Some((-10.0, 10.0)),
        scale: ColorScale::Symlog10 { linthresh: 0.0 },
        color_bins: None,
        lowclip: None,
        highclip: None,
        nan_color: None,
        center: None,
    };
    let (doc_bad, gs_bad) = build_heatmap_doc(&[Some(-10.0), Some(0.0), Some(10.0)], bad_symlog)?;
    let scene_bad = compile_graph(&gs_bad, &doc_bad)?;
    assert!(scene_bad.warnings.iter().any(|w| w.code == "invalid_symlog_linthresh"));
    assert_eq!(heatmap_tile_fills(&scene_bad).len(), 3);
    Ok(())
}

#[test]
fn symlog10_colorbar_and_axis_place_ticks_at_identical_normalized_positions() -> TestResult {
    let linthresh = 1.0;
    let lo = -100.0;
    let hi = 100.0;

    // 1. Compile a bubble graph with a Symlog10 colorbar over [-100, 100].
    let color = ColorChannelMapping::Continuous {
        column: 2,
        ramp: ColorRamp::Named { id: ColormapId::DivergingBlueRed, reversed: false },
        domain_clamp: Some((lo, hi)),
        scale: ColorScale::Symlog10 { linthresh },
        color_bins: None,
        lowclip: None,
        highclip: None,
        nan_color: None,
        center: Some(0.0),
    };
    let pts = [(1.0, -100.0, Some(-100.0)), (2.0, 0.0, Some(0.0)), (3.0, 100.0, Some(100.0))];
    let (doc, mut gs) = build_bubble_doc(&pts, color)?;
    gs.spec.y_axis.segments[0].scale = curvebook_math::AxisScale::Symlog10 { linthresh };
    gs.spec.y_axis.segments[0].min = Some(lo);
    gs.spec.y_axis.segments[0].max = Some(hi);
    let scene = compile_graph(&gs, &doc)?;

    // Locate the colorbar gradient border rect (right of the plot area, stroked black, no fill).
    let plot_r = scene.plot_rect_pt;
    let grad_rect = scene
        .primitives
        .iter()
        .find_map(|p| {
            if let ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } = p
                && path.commands.len() == 5
                && let (Some(PathCmd::MoveTo(p0)), Some(PathCmd::LineTo(p1)), Some(PathCmd::LineTo(p2))) =
                    (path.commands.first(), path.commands.get(1), path.commands.get(2))
                && p0.x > plot_r.right()
            {
                let w = (p1.x - p0.x).abs();
                let h = (p2.y - p1.y).abs();
                if w >= 6.0 && h >= 20.0 {
                    return Some((p0.x, p0.y, w, h));
                }
            }
            None
        })
        .expect("expected colorbar border rect right of plot area");
    let (bar_x, bar_y, bar_w, bar_h) = grad_rect;
    let bar_bottom = bar_y + bar_h;

    // Collect rendered numeric Y-axis tick labels (left of the plot frame) and compare each
    // matching rendered colorbar tick label's normalized vertical position directly against it
    // (no mirrored layout formula or private offset constants).
    let parse_tick_num = |s: &str| -> Option<f64> {
        let trimmed = s.trim().replace('\u{2212}', "-");
        if let Some(exp) = trimmed.strip_prefix("10") {
            let exp_val: i32 = exp.parse().ok()?;
            return Some(10.0_f64.powi(exp_val));
        }
        if let Some(exp) = trimmed.strip_prefix("-10") {
            let exp_val: i32 = exp.parse().ok()?;
            return Some(-10.0_f64.powi(exp_val));
        }
        trimmed.parse::<f64>().ok()
    };
    let mut y_axis_ticks: Vec<(f64, f64)> = Vec::new();
    let mut colorbar_ticks: Vec<(f64, f64)> = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Text(t) = prim
            && let Some(val) = parse_tick_num(&t.rich.plain_text())
        {
            if t.anchor_pt.x < plot_r.x && t.anchor_pt.y >= plot_r.y - 10.0 && t.anchor_pt.y <= plot_r.bottom() + 10.0 {
                let frac = (plot_r.bottom() - t.anchor_pt.y) / plot_r.height;
                y_axis_ticks.push((val, frac));
            } else if t.anchor_pt.x > bar_x + bar_w {
                let frac = (bar_bottom - t.anchor_pt.y) / bar_h;
                colorbar_ticks.push((val, frac));
            }
        }
    }
    assert!(y_axis_ticks.len() >= 3, "expected at least 3 rendered Y-axis symlog ticks, got {}", y_axis_ticks.len());
    assert!(colorbar_ticks.len() >= 3, "expected at least 3 rendered colorbar symlog ticks, got {}", colorbar_ticks.len());
    let mut matched_ticks = 0usize;
    let baseline_tol = 6.0 / bar_h.min(plot_r.height);
    for &(cb_val, cb_frac) in &colorbar_ticks {
        if let Some(&(_, axis_frac)) = y_axis_ticks.iter().find(|&&(av, _)| (av - cb_val).abs() <= 1e-9 * cb_val.abs().max(1.0)) {
            assert!(
                (cb_frac - axis_frac).abs() <= baseline_tol,
                "colorbar tick {cb_val}: normalized fraction {cb_frac:.4} diverged from rendered Y-axis fraction {axis_frac:.4} (tol {baseline_tol:.4})"
            );
            matched_ticks += 1;
        }
    }
    assert!(matched_ticks >= 3, "expected at least 3 shared ticks between rendered Y-axis and colorbar, got {matched_ticks}");
    Ok(())
}

#[test]
fn continuous_colorbar_gradient_rects_stay_within_grad_rect_bottom() -> TestResult {
    let ramp = ColorRamp::Named { id: ColormapId::Viridis, reversed: false };
    let color = ColorChannelMapping::Continuous {
        column: 2,
        ramp,
        domain_clamp: Some((0.0, 10.0)),
        scale: ColorScale::Linear,
        color_bins: None,
        lowclip: None,
        highclip: None,
        nan_color: None,
        center: None,
    };
    let pts = [(1.0, 1.0, Some(0.0)), (2.0, 2.0, Some(5.0)), (3.0, 3.0, Some(10.0))];
    let (doc, gs) = build_bubble_doc(&pts, color)?;
    let scene = compile_graph(&gs, &doc)?;

    let plot_r = scene.plot_rect_pt;
    let (bar_x, bar_y, _bar_w, bar_h) = scene
        .primitives
        .iter()
        .find_map(|p| {
            if let ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } = p
                && path.commands.len() == 5
                && let (Some(PathCmd::MoveTo(p0)), Some(PathCmd::LineTo(p1)), Some(PathCmd::LineTo(p2))) =
                    (path.commands.first(), path.commands.get(1), path.commands.get(2))
                && p0.x > plot_r.right()
            {
                let w = (p1.x - p0.x).abs();
                let h = (p2.y - p1.y).abs();
                if w >= 6.0 && h >= 20.0 {
                    return Some((p0.x, p0.y, w, h));
                }
            }
            None
        })
        .ok_or("expected colorbar border rect")?;
    let bar_bottom = bar_y + bar_h;

    let mut slice_bottoms = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill: Some(_), stroke: None, clip: None } = prim
            && path.commands.len() == 5
            && let (Some(PathCmd::MoveTo(p0)), Some(PathCmd::LineTo(p2))) = (path.commands.first(), path.commands.get(2))
            && (p0.x - bar_x).abs() < 1e-6
        {
            slice_bottoms.push(p2.y);
        }
    }
    assert!(slice_bottoms.len() >= 32, "expected continuous colorbar slices, got {}", slice_bottoms.len());
    for (idx, &bottom) in slice_bottoms.iter().enumerate() {
        assert!(bottom <= bar_bottom + 1e-9, "colorbar gradient slice {idx} bottom {bottom} overshoots grad_rect.bottom() {bar_bottom}");
    }
    Ok(())
}

#[test]
fn diverging_color_map_centring_fd19_symmetric_colorbar_zero_width_advisory_and_legacy() -> TestResult {
    use curvebook_chart::ChartWarningSeverity;
    use curvebook_chart::advisory::ADVISORY_ONE_SIDED_DIVERGING;
    use curvebook_doc::FigureStyleProfile;

    let div = ColorRamp::Named { id: ColormapId::DivergingBlueRed, reversed: false };

    // 1. [-2, 10] with center = 0 maps 0 -> 0.5 over symmetric [-10, 10] and labels -10, 0, 10.
    let color_sym = ColorChannelMapping::Continuous {
        column: 0,
        ramp: div.clone(),
        domain_clamp: None,
        scale: ColorScale::Linear,
        color_bins: None,
        lowclip: None,
        highclip: None,
        nan_color: None,
        center: Some(0.0),
    };
    let (doc_hm, gs_hm) = build_heatmap_doc(&[Some(-2.0), Some(0.0), Some(10.0)], color_sym.clone())?;
    let sc_hm = compile_graph(&gs_hm, &doc_hm)?;
    let tiles_hm = heatmap_tile_fills(&sc_hm);
    assert_eq!(tiles_hm.len(), 3);
    assert_eq!(tiles_hm[0], div.sample(0.4), "-2 on [-10, 10] must sample t=0.4");
    assert_eq!(tiles_hm[1], div.sample(0.5), "0 on [-10, 10] must sample neutral t=0.5");
    assert_eq!(tiles_hm[2], div.sample(1.0), "10 on [-10, 10] must sample t=1.0");
    let texts_hm = scene_texts(&sc_hm);
    let has_neg_ten = texts_hm.iter().any(|t| t == "-10" || t == "\u{2212}10");
    assert!(has_neg_ten && texts_hm.iter().any(|t| t == "0") && texts_hm.iter().any(|t| t == "10"), "expected -10, 0, 10 ticks: {texts_hm:?}");
    assert!(!sc_hm.warnings.iter().any(|w| w.code == ADVISORY_ONE_SIDED_DIVERGING), "two-sided [-2, 10] around 0 must not warn");

    // 2. Non-zero center: [2, 10] with center = 4 -> symmetric [-2, 10], maps 4 -> 0.5, no one-sided advisory.
    let color_c4 = ColorChannelMapping::Continuous {
        column: 2,
        ramp: div.clone(),
        domain_clamp: None,
        scale: ColorScale::Linear,
        color_bins: None,
        lowclip: None,
        highclip: None,
        nan_color: None,
        center: Some(4.0),
    };
    let (doc_b, gs_b) = build_bubble_doc(&[(1.0, 1.0, Some(2.0)), (2.0, 2.0, Some(4.0)), (3.0, 3.0, Some(10.0))], color_c4)?;
    let sc_b = compile_graph(&gs_b, &doc_b)?;
    let fills_b = bubble_marker_fills(&sc_b);
    let rgb = |c: Rgba8| (c.r, c.g, c.b);
    assert_eq!(rgb(fills_b[1]), rgb(div.sample(0.5)), "center 4.0 must map to neutral 0.5");
    assert_eq!(rgb(fills_b[2]), rgb(div.sample(1.0)));
    let texts_b = scene_texts(&sc_b);
    assert!(texts_b.iter().any(|t| t == "4") && texts_b.iter().any(|t| t == "10"), "expected center 4 and max 10: {texts_b:?}");
    assert!(!sc_b.warnings.iter().any(|w| w.code == ADVISORY_ONE_SIDED_DIVERGING));

    // 3. One-sided data touching center: [0, 10] with center = 0 raises advisory; [5, 10] with center = 5 raises advisory.
    let (doc_os0, gs_os0) = build_heatmap_doc(&[Some(0.0), Some(5.0), Some(10.0)], color_sym)?;
    let sc_os0 = compile_graph(&gs_os0, &doc_os0)?;
    assert!(sc_os0.warnings.iter().any(|w| w.code == ADVISORY_ONE_SIDED_DIVERGING && w.severity == ChartWarningSeverity::Advisory));

    let color_c5 = ColorChannelMapping::Continuous {
        column: 0,
        ramp: div.clone(),
        domain_clamp: None,
        scale: ColorScale::Linear,
        color_bins: None,
        lowclip: None,
        highclip: None,
        nan_color: None,
        center: Some(5.0),
    };
    let (doc_os5, gs_os5) = build_heatmap_doc(&[Some(5.0), Some(8.0), Some(10.0)], color_c5.clone())?;
    let sc_os5 = compile_graph(&gs_os5, &doc_os5)?;
    assert!(sc_os5.warnings.iter().any(|w| w.code == ADVISORY_ONE_SIDED_DIVERGING));

    // 4. Zero half-width: all values == center (5.0) maps to 0.5 over fallback [4, 6] without NaN.
    let (doc_z, gs_z) = build_heatmap_doc(&[Some(5.0), Some(5.0)], color_c5)?;
    let sc_z = compile_graph(&gs_z, &doc_z)?;
    let tiles_z = heatmap_tile_fills(&sc_z);
    assert_eq!(tiles_z, vec![div.sample(0.5), div.sample(0.5)]);
    let texts_z = scene_texts(&sc_z);
    assert!(
        texts_z.iter().any(|t| t == "4") && texts_z.iter().any(|t| t == "5") && texts_z.iter().any(|t| t == "6"),
        "expected 4, 5, 6 fallback ticks: {texts_z:?}"
    );

    // 5. Legacy F2.11: center = None preserves [min, max] mapping ([-2, 10] maps +4 -> 0.5).
    let color_legacy = ColorChannelMapping::Continuous {
        column: 0,
        ramp: div.clone(),
        domain_clamp: None,
        scale: ColorScale::Linear,
        color_bins: None,
        lowclip: None,
        highclip: None,
        nan_color: None,
        center: None,
    };
    let (doc_leg, mut gs_leg) = build_heatmap_doc(&[Some(-2.0), Some(4.0), Some(10.0)], color_legacy)?;
    gs_leg.spec.figure_style.profile = FigureStyleProfile::LegacyV1;
    let sc_leg = compile_graph(&gs_leg, &doc_leg)?;
    let tiles_leg = heatmap_tile_fills(&sc_leg);
    assert_eq!(tiles_leg, vec![div.sample(0.0), div.sample(0.5), div.sample(1.0)]);
    Ok(())
}

#[test]
fn legend_reverse_order_reverses_rendered_entries_and_y_positions() -> TestResult {
    use curvebook_chart::scales::{LegendEntry, render_legend};
    use curvebook_doc::{LegendSpec, ProjectDocument};

    let doc = ProjectDocument::default();
    let entries = vec![
        LegendEntry::box_swatch(String::from("Alpha"), Rgba8::rgb(200, 30, 30), None),
        LegendEntry::box_swatch(String::from("Beta"), Rgba8::rgb(30, 140, 60), None),
        LegendEntry::box_swatch(String::from("Gamma"), Rgba8::rgb(30, 80, 200), None),
    ];

    let mut normal = curvebook_chart::ChartScene::new("g-norm", "Norm", 320.0, 200.0, Some(Rgba8::WHITE));
    render_legend(
        &LegendSpec { visible: true, position_pt: Some((20.0, 20.0)), bordered: false, reverse_order: false, ..LegendSpec::default() },
        &entries,
        &doc,
        None,
        &mut normal,
    );
    let norm_labels: Vec<String> = normal.legend_entries.iter().map(|e| e.label.clone()).collect();
    assert_eq!(norm_labels, vec!["Alpha", "Beta", "Gamma"]);

    let mut reversed = curvebook_chart::ChartScene::new("g-rev", "Rev", 320.0, 200.0, Some(Rgba8::WHITE));
    render_legend(
        &LegendSpec { visible: true, position_pt: Some((20.0, 20.0)), bordered: false, reverse_order: true, ..LegendSpec::default() },
        &entries,
        &doc,
        None,
        &mut reversed,
    );
    let rev_labels: Vec<String> = reversed.legend_entries.iter().map(|e| e.label.clone()).collect();
    assert_eq!(rev_labels, vec!["Gamma", "Beta", "Alpha"]);

    let mut rev_text_y: Vec<(String, f64)> = reversed
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some((t.rich.plain_text(), t.anchor_pt.y)),
            _ => None,
        })
        .collect();
    rev_text_y.sort_by(|a, b| a.1.total_cmp(&b.1));
    let top_to_bottom: Vec<String> = rev_text_y.into_iter().map(|(s, _)| s).collect();
    assert_eq!(top_to_bottom, vec!["Gamma", "Beta", "Alpha"]);
    Ok(())
}
