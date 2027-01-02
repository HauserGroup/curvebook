use curvebook_doc::{
    Cell, DataSheet, GraphSheet, GraphicalDataObject, GroupedArrangement, PointStyleOverride, ProjectDocument, SheetId, SubcolumnMode,
    TableArchetype, XColumnMode, XyTable,
};
use curvebook_palette::{MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};

use crate::{ScenePrimitive, compile_graph};

#[test]
fn issue_cb927_additional_tick_labels_respect_axis_label_suppression() {
    use crate::scene::AxisLabelSuppression;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
    for r in 0..3 {
        xy.x_cells[r] = vec![Cell::number(r as f64)];
        xy.data_sets[0].cells[r] = vec![Cell::number(r as f64)];
    }
    let ds = DataSheet::new(SheetId::new("d"), "D", TableArchetype::Xy(xy)).expect("sheet");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g"), &ds).expect("graph");
    gs.spec.x_axis.additional_ticks.push(curvebook_doc::AdditionalTick { value: 0.5, label: Some(String::from("XTHRESH")), draw_gridline: false });
    gs.spec.y_axis.additional_ticks.push(curvebook_doc::AdditionalTick { value: 0.5, label: Some(String::from("YTHRESH")), draw_gridline: false });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add");
    doc.add_graph_sheet(gs.clone()).expect("add");
    let texts = |scene: &crate::ChartScene| {
        scene.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None }).collect::<Vec<_>>()
    };
    let shown = texts(&compile_graph(&gs, &doc).expect("compile"));
    assert!(shown.iter().any(|t| t == "XTHRESH") && shown.iter().any(|t| t == "YTHRESH"));
    let sup = AxisLabelSuppression { suppress_x_tick_labels: true, suppress_y_tick_labels: true, ..AxisLabelSuppression::default() };
    let hidden = texts(
        &crate::compile_graph_internal(&gs, &doc, &crate::CompileOptions::default(), curvebook_text::ExportTypography::global_default(), sup, false)
            .expect("compile"),
    );
    assert!(!hidden.iter().any(|t| t == "XTHRESH" || t == "YTHRESH"), "suppressed additional tick labels leaked: {hidden:?}");
}

#[test]
fn issue_cb923_map_clamped_to_nearest_handles_non_finite() {
    let axis =
        super::SegmentedAxis::build_exact(&curvebook_doc::AxisSpec::linear("X"), crate::scales::AxisOrientation::Horizontal, 0.0, 100.0, (0.0, 10.0));
    let (_, lo_pt, lo_clip) = axis.map_clamped_to_nearest(f64::NEG_INFINITY);
    let (_, hi_pt, hi_clip) = axis.map_clamped_to_nearest(f64::INFINITY);
    assert!(lo_clip && hi_clip);
    assert!(lo_pt.abs() < 1e-9 && (hi_pt - 100.0).abs() < 1e-9, "lo {lo_pt} hi {hi_pt}");
    let (_, nan_pt, nan_clip) = axis.map_clamped_to_nearest(f64::NAN);
    assert!(nan_clip && nan_pt.is_finite());
}

#[test]
fn xy_point_overrides_and_superimposed_z_order() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).expect("xy");
    xy.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single };
    xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)], vec![Cell::number(3.0)]].into();
    xy.data_sets[0].title = String::from("SmallMarkers");
    xy.data_sets[0].cells = vec![vec![Cell::number(5.0)], vec![Cell::number(6.0)], vec![Cell::number(7.0)]].into();
    xy.data_sets[1].title = String::from("BigMarkers");
    xy.data_sets[1].cells = vec![vec![Cell::number(5.0)], vec![Cell::number(6.0)], vec![Cell::number(7.0)]].into();

    let ds = DataSheet::new(SheetId::new("xy_1"), "XY", TableArchetype::Xy(xy)).expect("sheet");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_xy"), &ds).expect("graph");
    gs.spec.grouped_arrangement = GroupedArrangement::Superimposed;

    let small_c = Rgba8::rgb(0, 114, 178);
    let big_c = Rgba8::rgb(213, 94, 0);
    gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle {
            shape: MarkerShape::Circle,
            fill_mode: MarkerFillMode::Filled,
            size_pt: 4.0,
            fill_color: small_c,
            stroke_color: small_c,
            stroke_width_pt: 0.5,
        }),
        line: None,
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::default(),
    };
    gs.spec.series[1].gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle {
            shape: MarkerShape::Square,
            fill_mode: MarkerFillMode::Filled,
            size_pt: 9.0,
            fill_color: big_c,
            stroke_color: big_c,
            stroke_width_pt: 0.5,
        }),
        line: None,
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::default(),
    };

    let highlight = Rgba8::rgb(0, 158, 115);
    gs.spec.point_overrides = vec![
        PointStyleOverride { series_index: 0, point_index: 1, color: Some(highlight), ..PointStyleOverride::default() },
        PointStyleOverride { series_index: 0, point_index: 2, hidden: true, ..PointStyleOverride::default() },
    ];

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add data");
    doc.add_graph_sheet(gs.clone()).expect("add graph");
    let scene = compile_graph(&gs, &doc).expect("compile xy");

    // BigMarkers (size 9.0) must precede SmallMarkers (size 4.0) in plotted_points z-order.
    let cols_in_draw_order: Vec<usize> = scene.plotted_points.iter().map(|p| p.source_cell.col).collect();
    assert_eq!(cols_in_draw_order, vec![1, 1, 1, 0, 0]);
    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), .. } if f.color == highlight)));
}

#[test]
fn log_tick_generator_handles_invalid_and_extreme_bounds() {
    use crate::scales::{MAX_TICKS_PER_SEGMENT, ResolvedSegment, compute_segment_tick_values, resolve_sample_segment_domain, scale_transform};
    use curvebook_doc::AxisSegment;
    use curvebook_math::AxisScale;

    let mk_seg = |domain_min: f64, domain_max: f64, scale: AxisScale| ResolvedSegment {
        segment_index: 0,
        domain_min,
        domain_max,
        scale,
        length_fraction: 1.0,
        span_start_pt: 0.0,
        span_end_pt: 200.0,
        major_tick_interval: None,
        minor_ticks_per_interval: 0,
        auto_log_minor_ticks: true,
        zero_dose_anchor: false,
    };

    for (min, max) in [(0.0, 100.0), (-5.0, 100.0), (1.0, f64::INFINITY), (f64::NAN, 100.0)] {
        let mut w = Vec::new();
        let (majors, minors) = compute_segment_tick_values(&mk_seg(min, max, AxisScale::Log10), None, true, &mut w);
        assert!(majors.is_empty() && minors.is_empty());
    }

    for (min, max, scale) in [
        (5e-324, f64::MAX, AxisScale::Log10),
        (5e-324, f64::MAX, AxisScale::Log2),
        (5e-324, f64::MAX, AxisScale::Ln),
        (1e307, f64::MAX, AxisScale::Log10),
        (5e-324, 1e-320, AxisScale::Log10),
    ] {
        let mut w = Vec::new();
        let (majors, minors) = compute_segment_tick_values(&mk_seg(min, max, scale), None, true, &mut w);
        assert!(majors.len() <= MAX_TICKS_PER_SEGMENT);
        assert!(minors.len() <= MAX_TICKS_PER_SEGMENT);
        assert!(majors.iter().all(|v| v.is_finite() && *v > 0.0));
        assert!(minors.iter().all(|v| v.is_finite() && *v > 0.0));
    }

    for scale in [AxisScale::Log10, AxisScale::Log2, AxisScale::Ln] {
        let seg_spec = AxisSegment { scale, ..AxisSegment::default() };
        let mut warnings = Vec::new();
        let (dmin, dmax) = resolve_sample_segment_domain(&seg_spec, &[5e-324, f64::MAX], false, 0.05, &mut warnings);
        assert!(dmin.is_finite() && dmax.is_finite() && dmin > 0.0 && dmin < dmax);
        assert!(scale_transform(scale, dmin).is_some() && scale_transform(scale, dmax).is_some());
    }
}

#[test]
fn rv22_monotone_cubic_and_akima_splines_render_smooth_curves_on_reversed_and_unsorted_x() {
    use curvebook_doc::{ConnectingLineStyle, LineConnectionKind};
    use curvebook_palette::LineDashStyle;

    use crate::PathCmd;

    let make_spline_graph = |rows: &[(f64, f64)], kind: LineConnectionKind, reversed_x: bool| -> crate::ChartScene {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, rows.len()).expect("xy");
        for (r, &(x, y)) in rows.iter().enumerate() {
            xy.set_x_cell(r, Cell::number(x)).expect("set x");
            xy.data_sets[0].cells[r][0] = Cell::number(y);
        }
        let ds = DataSheet::new(SheetId::new("xy_rv22"), "Spline", TableArchetype::Xy(xy)).expect("ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_rv22"), &ds).expect("gs");
        gs.initialized = true;
        if reversed_x {
            gs.spec.x_axis.segments[0].min = Some(10.0);
            gs.spec.x_axis.segments[0].max = Some(0.0);
        } else {
            gs.spec.x_axis.segments[0].min = Some(0.0);
            gs.spec.x_axis.segments[0].max = Some(10.0);
        }
        gs.spec.y_axis.segments[0].min = Some(0.0);
        gs.spec.y_axis.segments[0].max = Some(100.0);
        gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
            marker: None,
            line: Some(ConnectingLineStyle { kind, color: Rgba8::BLACK, stroke_width_pt: 1.5, dash_style: LineDashStyle::Solid }),
            area_fill: None,
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add data");
        doc.add_graph_sheet(gs.clone()).expect("add graph");
        compile_graph(&gs, &doc).expect("compile spline graph")
    };

    let sample_pts = [(1.0, 10.0), (3.0, 25.0), (6.0, 75.0), (9.0, 90.0)];
    let unsorted_pts = [(6.0, 75.0), (1.0, 10.0), (9.0, 90.0), (3.0, 25.0)];
    let tied_pts = [(1.0, 10.0), (3.0, 25.0), (3.0, 60.0), (9.0, 90.0)];

    for kind in [LineConnectionKind::MonotonicCubicSpline, LineConnectionKind::AkimaSpline] {
        // Reversed X axis (`[10.0 -> 0.0]`, strictly decreasing scene `x`) must emit 3 `CubicTo` segments (not `LineTo` polyline).
        let rev_scene = make_spline_graph(&sample_pts, kind, true);
        let rev_cubic_paths: Vec<_> = rev_scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, clip: Some(_), stroke: Some(_), fill: None } => Some(path),
                _ => None,
            })
            .collect();
        assert_eq!(rev_cubic_paths.len(), 1, "expected 1 clipped spline path for {kind:?} on reversed X");
        let cubic_count = rev_cubic_paths[0].commands.iter().filter(|c| matches!(c, PathCmd::CubicTo { .. })).count();
        assert_eq!(cubic_count, 3, "{kind:?} on reversed X fell back to straight segments: {:?}", rev_cubic_paths[0].commands);

        // Unsorted distinct-X rows must sort cleanly and match the forward sorted spline path.
        let fwd_scene = make_spline_graph(&sample_pts, kind, false);
        let uns_scene = make_spline_graph(&unsorted_pts, kind, false);
        let fwd_path = fwd_scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Path { path, clip: Some(_), stroke: Some(_), fill: None } => Some(path),
                _ => None,
            })
            .expect("fwd path");
        let uns_path = uns_scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Path { path, clip: Some(_), stroke: Some(_), fill: None } => Some(path),
                _ => None,
            })
            .expect("unsorted path");
        assert_eq!(fwd_path.commands, uns_path.commands, "{kind:?} unsorted X rows must match sorted forward spline");

        // Tied X coordinates fall back deterministically to straight `LineTo` segments without NaN/Inf.
        let tied_scene = make_spline_graph(&tied_pts, kind, false);
        let tied_path = tied_scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Path { path, clip: Some(_), stroke: Some(_), fill: None } => Some(path),
                _ => None,
            })
            .expect("tied path");
        assert!(tied_path.commands.iter().all(|c| matches!(c, PathCmd::MoveTo(_) | PathCmd::LineTo(_))));
    }
}

#[test]
fn dense_xy_line_decimates_to_column_envelope_and_export_skips_hover_meta() {
    use curvebook_doc::{ConnectingLineStyle, LineConnectionKind};
    use curvebook_palette::LineDashStyle;

    let n = 20_000_usize;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, n).expect("xy");
    for r in 0..n {
        xy.set_x_cell(r, Cell::number(r as f64)).expect("set x");
        let v = if r % 2 == 0 { (r as f64 * 0.01).sin() } else { -(r as f64 * 0.01).sin() };
        xy.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let ds = DataSheet::new(SheetId::new("ds-dense"), "Dense", TableArchetype::Xy(xy)).expect("ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-dense"), &ds).expect("gs");
    gs.initialized = true;
    gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: None,
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            color: Rgba8::BLACK,
            stroke_width_pt: 1.0,
            dash_style: LineDashStyle::Solid,
        }),
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::default(),
    };
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add data");
    doc.add_graph_sheet(gs.clone()).expect("add graph");

    let scene = crate::compile_graph(&gs, &doc).expect("compile dense xy");
    let line_cmds = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, clip: Some(_), stroke: Some(_), fill: None } => Some(path.commands.len()),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    assert!(line_cmds > 10 && line_cmds < 4_000, "20k-point line should decimate to O(plot_width) commands, got {line_cmds}");

    let export_scene =
        crate::compile_graph_for_export(&gs, &doc, &crate::CompileOptions::default(), curvebook_text::ExportTypography::bundled_only())
            .expect("compile_graph_for_export");
    assert!(export_scene.plotted_points.is_empty(), "export compile without fit_summary should skip hover metadata");
    assert_eq!(export_scene.primitives, scene.primitives, "export compile must emit identical primitives");
}

fn collect_error_bar_stroke_colors(scene: &crate::ChartScene) -> Vec<Rgba8> {
    let mut in_eb = false;
    let mut colors = Vec::new();
    for prim in &scene.primitives {
        match prim {
            ScenePrimitive::PushGroup { id } if id == "error-bars" => in_eb = true,
            ScenePrimitive::PopGroup if in_eb => in_eb = false,
            ScenePrimitive::Path { stroke: Some(s), .. } if in_eb => colors.push(s.color),
            _ => {}
        }
    }
    colors
}

fn make_xy_replicates_graph(replicates: &[f64]) -> (ProjectDocument, GraphSheet) {
    let n = replicates.len();
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(n), 1, 2).expect("xy");
    for row in 0..2 {
        xy.set_x_cell(row, Cell::number((row + 1) as f64)).expect("set x");
        for (rep, &val) in replicates.iter().enumerate() {
            xy.data_sets[0].cells[row][rep] = Cell::number(val + (row as f64) * 5.0);
        }
    }
    let ds = DataSheet::new(SheetId::new("xy_eb"), "Assay", TableArchetype::Xy(xy)).expect("ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_eb"), &ds).expect("gs");
    gs.initialized = true;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add data");
    doc.add_graph_sheet(gs.clone()).expect("add graph");
    (doc, gs)
}

#[test]
fn xy_error_bars_default_to_series_color_and_honor_override() {
    use curvebook_doc::{ErrorBarMetric, ErrorBarSpec};

    let (doc, mut gs) = make_xy_replicates_graph(&[10.0, 12.0, 14.0, 16.0]);
    let series_color = Rgba8::rgb(0, 114, 178);
    gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle {
            shape: MarkerShape::Circle,
            fill_mode: MarkerFillMode::Filled,
            size_pt: 5.0,
            fill_color: series_color,
            stroke_color: series_color,
            stroke_width_pt: 1.0,
        }),
        line: None,
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::default(),
    };
    gs.spec.series[0].y_error_bars = Some(ErrorBarSpec::default());

    // 1. Default `color: None` uses resolved series colour and draws before markers.
    let unified = compile_graph(&gs, &doc).expect("compile unified");
    let eb_colors = collect_error_bar_stroke_colors(&unified);
    assert!(!eb_colors.is_empty(), "n=4 default 95% CI should emit error bars");
    assert!(eb_colors.iter().all(|&c| c == series_color), "expected series colour {series_color:?}, got {eb_colors:?}");

    let last_eb_pop = unified
        .primitives
        .iter()
        .enumerate()
        .filter_map(|(i, p)| matches!(p, ScenePrimitive::PushGroup { id } if id == "error-bars").then_some(i))
        .max()
        .expect("error-bars group");
    let first_marker_fill = unified
        .primitives
        .iter()
        .enumerate()
        .find_map(|(i, p)| matches!(p, ScenePrimitive::Path { fill: Some(f), .. } if f.color == series_color).then_some(i))
        .expect("marker fill");
    assert!(last_eb_pop < first_marker_fill, "error bars must draw before markers so markers render above stems");

    // 2. Explicit `color: Some(...)` overrides the series colour.
    let custom = Rgba8::rgb(204, 121, 167);
    let mut gs_override = gs;
    gs_override.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, color: Some(custom), ..ErrorBarSpec::default() });
    let sc_override = compile_graph(&gs_override, &doc).expect("compile override");
    let ov_colors = collect_error_bar_stroke_colors(&sc_override);
    assert!(!ov_colors.is_empty());
    assert!(ov_colors.iter().all(|&c| c == custom), "explicit override must win: {ov_colors:?}");
}

#[test]
fn xy_small_n_default_ci_policy_mirrors_f41_without_overriding_explicit() {
    use curvebook_doc::{ErrorBarMetric, ErrorBarSpec};

    // n = 3 with default ErrorBarSpec (95% CI) omits error bars.
    let (doc_n3, mut gs_n3) = make_xy_replicates_graph(&[10.0, 12.0, 14.0]);
    gs_n3.spec.series[0].y_error_bars = Some(ErrorBarSpec::default());
    let sc_n3_default = compile_graph(&gs_n3, &doc_n3).expect("compile n=3 default");
    assert!(collect_error_bar_stroke_colors(&sc_n3_default).is_empty(), "n <= 3 default 95% CI should be omitted (F4.1)");

    // n = 3 with explicit user-chosen SD error bar is NEVER overridden.
    let mut gs_n3_sd = gs_n3;
    gs_n3_sd.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    let sc_n3_sd = compile_graph(&gs_n3_sd, &doc_n3).expect("compile n=3 SD");
    assert!(!collect_error_bar_stroke_colors(&sc_n3_sd).is_empty(), "explicit SD at n=3 must still draw error bars");

    // n = 4 with default ErrorBarSpec draws 95% CI error bars.
    let (doc_n4, mut gs_n4) = make_xy_replicates_graph(&[10.0, 12.0, 14.0, 16.0]);
    gs_n4.spec.series[0].y_error_bars = Some(ErrorBarSpec::default());
    let sc_n4_default = compile_graph(&gs_n4, &doc_n4).expect("compile n=4 default");
    assert!(!collect_error_bar_stroke_colors(&sc_n4_default).is_empty(), "n >= 4 default 95% CI must draw error bars");
}

#[test]
fn femtomolar_curve_interpolation_and_broken_axis_distribution_and_histogram_never_bridge_gaps() {
    use curvebook_doc::{AxisSegment, AxisSpec, CurveSamplePoint, HistogramDisplayStyle, HistogramSpec};
    use curvebook_math::AxisScale;

    // femtomolar linear curve interpolates smoothly and rejects out-of-range X.
    let src: Vec<CurveSamplePoint> = (0..=256)
        .map(|i| {
            let x = (i as f64) * (1e-14 / 256.0);
            CurveSamplePoint { x, y: x * 2.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }
        })
        .collect();
    let mid_x = 0.5 * (src[10].x + src[11].x);
    let mid = super::fit_overlay::interpolate_curve_sample(&src, mid_x, false).expect("in-range femtomolar sample");
    assert!((mid.y - mid_x * 2.0).abs() <= 1e-26, "femtomolar interpolation collapsed to staircase: {} vs {}", mid.y, mid_x * 2.0);
    assert!(super::fit_overlay::interpolate_curve_sample(&src, 1e-13, false).is_none(), "out-of-range X must return None");

    // shaded distribution tail on broken Y axis stays strictly within Y segment clips (never crosses gap).
    let plot_r = crate::RectPt::new(40.0, 20.0, 200.0, 200.0);
    let mut x_spec = AxisSpec::linear("X");
    x_spec.segments = vec![AxisSegment { scale: AxisScale::Linear, min: Some(0.0), max: Some(4.0), ..AxisSegment::default() }];
    let mut y_spec = AxisSpec::linear("Density");
    y_spec.segments = vec![
        AxisSegment { scale: AxisScale::Linear, min: Some(0.0), max: Some(0.2), length_share: 0.45, ..AxisSegment::default() },
        AxisSegment { scale: AxisScale::Linear, min: Some(0.5), max: Some(1.0), length_share: 0.45, ..AxisSegment::default() },
    ];
    let x_axis = super::SegmentedAxis::build_exact(&x_spec, crate::scales::AxisOrientation::Horizontal, plot_r.x, plot_r.right(), (0.0, 4.0));
    let y_axis = super::SegmentedAxis::build_exact(&y_spec, crate::scales::AxisOrientation::Vertical, plot_r.bottom(), plot_r.y, (0.0, 1.0));
    let dist_curve: Vec<CurveSamplePoint> = (0..=40)
        .map(|i| {
            let x = (i as f64) * 0.1;
            CurveSamplePoint { x, y: 0.8, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }
        })
        .collect();
    let tail_run: Vec<CurveSamplePoint> = dist_curve.iter().copied().filter(|p| p.x >= 1.0 && p.x <= 3.0).collect();
    let mut prims = Vec::new();
    super::distribution::emit_continuous_tail_polygon(
        &mut prims,
        &[tail_run],
        &[1.0, 3.0],
        &dist_curve,
        Rgba8::rgb(0, 114, 178),
        super::fit_overlay::OverlayDrawTarget {
            x_axis: &x_axis,
            y_axis: &y_axis,
            color: Rgba8::rgb(0, 114, 178),
            clip: plot_r,
            dx_data: 0.0,
            dx_pt: 0.0,
            dy_pt: 0.0,
            fit_curve_pt: 1.5,
            slot_idx: 0,
            series_count: 1,
        },
    );
    let gap_mid_y = plot_r.y + 0.5 * plot_r.height;
    let filled_tail_polys: Vec<_> = prims
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: None, clip: Some(c) } if f.color.r == 0 && f.color.g == 114 => Some((path, *c)),
            _ => None,
        })
        .collect();
    assert!(filled_tail_polys.len() >= 2, "expected separate shaded tail polygons per Y segment, got {}", filled_tail_polys.len());
    for (path, clip) in &filled_tail_polys {
        assert!(clip.bottom() <= gap_mid_y + 1.0 || clip.y >= gap_mid_y - 1.0, "tail clip spanned Y break gap: {clip:?}");
        if let Some(bb) = path.bbox_pt() {
            assert!(bb.bottom() <= gap_mid_y + 1.0 || bb.y >= gap_mid_y - 1.0, "tail polygon spanned Y break gap: {bb:?}");
        }
    }

    // histogram Bars and XyCurve never paint across broken X or Y axis gaps.
    let mut col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 1, 20).expect("col");
    for r in 0..10 {
        col.data_sets[0].cells[r][0] = Cell::number(1.0 + (r as f64) * 0.2);
    }
    for r in 10..20 {
        col.data_sets[0].cells[r][0] = Cell::number(20.0 + ((r - 10) as f64) * 0.2);
    }
    let h_ds = DataSheet::new(SheetId::new("hist-d"), "Hist", TableArchetype::Column(col)).expect("h_ds");
    let mut h_doc = ProjectDocument::default();
    h_doc.add_data_sheet(h_ds.clone()).expect("add");
    for style in [HistogramDisplayStyle::Bars, HistogramDisplayStyle::XyCurve] {
        let mut h_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("hist-g"), &h_ds).expect("h_gs");
        h_gs.spec.kind = curvebook_doc::GraphKind::Histogram;
        h_gs.spec.histogram = HistogramSpec { display_style: style, ..HistogramSpec::default() };
        h_gs.spec.x_axis.segments = vec![
            AxisSegment { scale: AxisScale::Linear, min: Some(0.0), max: Some(5.0), length_share: 0.45, ..AxisSegment::default() },
            AxisSegment { scale: AxisScale::Linear, min: Some(18.0), max: Some(25.0), length_share: 0.45, ..AxisSegment::default() },
        ];
        h_gs.spec.y_axis.segments = vec![
            AxisSegment { scale: AxisScale::Linear, min: Some(0.0), max: Some(2.0), length_share: 0.45, ..AxisSegment::default() },
            AxisSegment { scale: AxisScale::Linear, min: Some(4.0), max: Some(8.0), length_share: 0.45, ..AxisSegment::default() },
        ];
        let h_sc = compile_graph(&h_gs, &h_doc).expect("compile hist");
        let mid_x_pt = h_sc.plot_rect_pt.x + 0.5 * h_sc.plot_rect_pt.width;
        let mid_y_pt = h_sc.plot_rect_pt.y + 0.5 * h_sc.plot_rect_pt.height;
        for prim in &h_sc.primitives {
            if let ScenePrimitive::Path { clip: Some(c), .. } = prim {
                let spans_x_gap = c.x < mid_x_pt - 1.0 && c.right() > mid_x_pt + 1.0;
                let spans_y_gap = c.y < mid_y_pt - 1.0 && c.bottom() > mid_y_pt + 1.0;
                assert!(!spans_x_gap && !spans_y_gap, "histogram ({style:?}) primitive clip bridged break gap: {c:?}");
            }
        }
    }
}

#[test]
fn cb_1734_cb_1743_cb_1746_cb_1747_baseline_broken_error_bars_shaded_ranges_and_excluded_autorange() {
    use curvebook_doc::{
        AxisSegment, AxisSpec, AxisThreshold, Cell, DataSheet, ErrorBarMetric, ErrorBarSpec, GraphKind, GraphSheet, ProjectDocument, SheetId,
        SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_math::AxisScale;
    use curvebook_palette::Rgba8;

    use crate::scales::AxisOrientation;
    use crate::scene::{ChartScene, PathCmd, RectPt, ScenePrimitive};
    use crate::xy::{AxisErrorTarget, SegmentedAxis, emit_directional_error_bar, resolve_bar_baseline};

    // 1. CB-1734: Bar baseline uses 0.0 when any segment contains 0, else endpoint nearest 0.
    let mut broken_y = AxisSpec::linear("Y");
    broken_y.segments = vec![
        AxisSegment { scale: AxisScale::Linear, min: Some(-100.0), max: Some(-50.0), length_share: 0.45, ..AxisSegment::default() },
        AxisSegment { scale: AxisScale::Linear, min: Some(-10.0), max: Some(100.0), length_share: 0.55, ..AxisSegment::default() },
    ];
    let ax_broken = SegmentedAxis::build_exact(&broken_y, AxisOrientation::Vertical, 200.0, 20.0, (-100.0, 100.0));
    assert_eq!(resolve_bar_baseline(&ax_broken), 0.0);

    let mut neg_y = AxisSpec::linear("Y");
    neg_y.segments = vec![AxisSegment { scale: AxisScale::Linear, min: Some(-100.0), max: Some(-50.0), ..AxisSegment::default() }];
    let ax_neg = SegmentedAxis::build_exact(&neg_y, AxisOrientation::Vertical, 200.0, 20.0, (-100.0, -50.0));
    assert_eq!(resolve_bar_baseline(&ax_neg), -50.0);

    // 2. CB-1743: Error bar from mean=8 to hi=55 continues into upper segment [50, 100] with cap.
    let mut err_y = AxisSpec::linear("Y");
    err_y.segments = vec![
        AxisSegment { scale: AxisScale::Linear, min: Some(0.0), max: Some(10.0), length_share: 0.45, ..AxisSegment::default() },
        AxisSegment { scale: AxisScale::Linear, min: Some(50.0), max: Some(100.0), length_share: 0.55, ..AxisSegment::default() },
    ];
    let ax_err = SegmentedAxis::build_exact(&err_y, AxisOrientation::Vertical, 200.0, 20.0, (0.0, 100.0));
    let mut sc_err = ChartScene::new("e", "E", 300.0, 240.0, None);
    let clip = RectPt::new(40.0, 20.0, 220.0, 180.0);
    let eb_spec = ErrorBarSpec { metric: ErrorBarMetric::Sd, color: Some(Rgba8::rgb(200, 0, 0)), ..ErrorBarSpec::default() };
    emit_directional_error_bar(
        &mut sc_err,
        100.0,
        8.0,
        6.0,
        55.0,
        AxisErrorTarget { axis: &ax_err, is_vertical: true, spec: &eb_spec, default_color: Rgba8::BLACK, clip, style: &crate::UNIFIED_V1_STYLE },
    );
    let (_, hi_pt) = ax_err.map_value(55.0).expect("55 maps in upper segment");
    let has_upper_cap = sc_err.primitives.iter().any(|p| match p {
        ScenePrimitive::Path { path, stroke: Some(st), .. } if st.color == Rgba8::rgb(200, 0, 0) => match path.commands.as_slice() {
            [PathCmd::MoveTo(a), PathCmd::LineTo(b)] => (a.y - hi_pt).abs() < 0.5 && (b.y - hi_pt).abs() < 0.5 && (b.x - a.x).abs() > 1.0,
            _ => false,
        },
        _ => false,
    });
    assert!(has_upper_cap, "CB-1743: error bar upper cap must render in upper broken-axis segment at y={hi_pt}");

    // 3. CB-1746 + CB-1747: Shaded range [0, 50] on Y=[10, 60] still renders, and excluded point at X=100 expands auto X range.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
    xy.x_cells[0][0] = Cell::number(1.0);
    xy.data_sets[0].cells[0][0] = Cell::number(20.0);
    xy.x_cells[1][0] = Cell::number(2.0);
    xy.data_sets[0].cells[1][0] = Cell::number(30.0);
    xy.x_cells[2][0] = Cell::number(100.0);
    xy.data_sets[0].cells[2][0] = Cell { value: curvebook_doc::CellValue::Number(40.0), excluded: true };
    let ds = DataSheet::new(SheetId::new("d-ex"), "Ex", TableArchetype::Xy(xy)).expect("ds");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ex"), &ds).expect("gs");
    gs.spec.kind = GraphKind::Xy;
    gs.spec.y_axis.segments[0].min = Some(10.0);
    gs.spec.y_axis.segments[0].max = Some(60.0);
    let shade_color = Rgba8::rgb(40, 120, 220);
    gs.spec.y_axis.thresholds.push(AxisThreshold {
        value: 0.0,
        shade_to: Some(50.0),
        color: shade_color,
        stroke_width_pt: 1.0,
        dash_style: curvebook_palette::LineDashStyle::Solid,
        label: None,
    });
    let sc = crate::compile_graph(&gs, &doc).expect("compile");
    let (_, x_hi) = sc.resolved_x_domain.expect("x domain");
    assert!(x_hi >= 100.0, "CB-1747: shown excluded point at X=100 must be included in auto X range (got x_hi={x_hi})");
    let has_shade = sc.primitives.iter().any(|p| {
        matches!(
            p,
            ScenePrimitive::Path { fill: Some(f), stroke: None, .. }
                if f.color.r == shade_color.r && f.color.g == shade_color.g && f.color.b == shade_color.b
        )
    });
    assert!(has_shade, "CB-1746: shaded range [0, 50] must still render visible portion [10, 50] when start=0 is off-axis");
}

#[test]
fn degenerate_error_bars_warn_and_omit_impossible_or_overflowing_whiskers() {
    use curvebook_doc::{ErrorBarMetric, ErrorBarSpec, SummaryMeasure};

    // 1. Pre-summarized MeanSdN / MeanSemN / MeanCvN with N = 1 must omit SD / SEM / ExplicitSubcolumns with warning.
    for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN] {
        let cells = [Cell::number(10.0), Cell::number(2.0), Cell::number(1.0)];
        for metric in [ErrorBarMetric::Sd, ErrorBarMetric::Sem, ErrorBarMetric::ExplicitSubcolumns] {
            let eb = ErrorBarSpec { metric, ..ErrorBarSpec::default() };
            let mut warnings = Vec::new();
            let (c, lo, hi) = super::summary_stats::summarize_subcells(mode, &cells, SummaryMeasure::Mean, Some(&eb), &mut warnings)
                .expect("point center must remain plotted");
            assert_eq!((c, lo, hi), (10.0, 10.0, 10.0), "{mode:?}/{metric:?}");
            assert!(warnings.iter().any(|w| w.code == "insufficient_sample_size_for_error_bar"), "{mode:?}/{metric:?}: {warnings:?}");
        }
    }

    // 2. UpperLowerLimits / MedianIqr with center outside [lower, upper] must omit whisker and emit warning.
    for (mode, cells) in [
        (SubcolumnMode::UpperLowerLimits, [Cell::number(5.0), Cell::number(8.0), Cell::number(12.0)]),
        (SubcolumnMode::UpperLowerLimits, [Cell::number(15.0), Cell::number(8.0), Cell::number(12.0)]),
        (SubcolumnMode::MedianIqr, [Cell::number(2.0), Cell::number(4.0), Cell::number(9.0)]),
    ] {
        let eb = ErrorBarSpec { metric: ErrorBarMetric::ExplicitSubcolumns, ..ErrorBarSpec::default() };
        let mut warnings = Vec::new();
        let (c, lo, hi) = super::summary_stats::summarize_subcells(mode, &cells, SummaryMeasure::Mean, Some(&eb), &mut warnings)
            .expect("point center must remain plotted");
        assert_eq!((lo, hi), (c, c), "{mode:?}");
        assert!(warnings.iter().any(|w| w.code == "inconsistent_explicit_error_bounds"), "{mode:?}: {warnings:?}");
    }

    // 3. Raw Mean SD overflow and GeometricMean SD overflow/underflow must warn and keep finite center.
    let eb_sd = ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() };
    for (summary, raw, expected_code) in [
        (SummaryMeasure::Mean, [0.0, 1.5e308, 1.5e308], "error_bar_overflow"),
        (SummaryMeasure::GeometricMean, [1e100, 1e300, 1e300], "error_bar_overflow"),
        (SummaryMeasure::GeometricMean, [1e-300, 1e-300, 1e100], "error_bar_underflow"),
    ] {
        let cells: Vec<Cell> = raw.into_iter().map(Cell::number).collect();
        let mut warnings = Vec::new();
        let (c, lo, hi) = super::summary_stats::summarize_subcells(SubcolumnMode::RawReplicates(3), &cells, summary, Some(&eb_sd), &mut warnings)
            .expect("center remains finite");
        assert!(c.is_finite() && lo == c && hi == c, "{summary:?}: ({c}, {lo}, {hi})");
        assert!(warnings.iter().any(|w| w.code == expected_code), "{summary:?}: {warnings:?}");
    }
}

#[test]
fn xy_display_accounting_records_visible_unit_for_replicates_with_and_without_error_bars() {
    use crate::scene::DisplayLayerKind;
    use curvebook_doc::ErrorBarSpec;

    let (doc, mut gs) = make_xy_replicates_graph(&[10.0, 12.0, 14.0, 16.0]);

    // With error bars: 2 summarized means drawn (one per X row).
    gs.spec.series[0].y_error_bars = Some(ErrorBarSpec::default());
    let scene_means = compile_graph(&gs, &doc).expect("compile with error bars");
    let acct_means = scene_means
        .display_accounting
        .iter()
        .find(|e| e.series_index == 0 && e.layer == DisplayLayerKind::ActivePoints)
        .expect("active accounting with error bars");
    assert_eq!(acct_means.visible_unit, "means");
    assert_eq!(acct_means.visible_summary(), "2 means");
    assert_eq!(acct_means.visible_count, 2);

    // Without error bars: 8 raw replicate observations drawn (2 rows × 4 replicates).
    gs.spec.series[0].y_error_bars = None;
    let scene_obs = compile_graph(&gs, &doc).expect("compile without error bars");
    let acct_obs = scene_obs
        .display_accounting
        .iter()
        .find(|e| e.series_index == 0 && e.layer == DisplayLayerKind::ActivePoints)
        .expect("active accounting without error bars");
    assert_eq!(acct_obs.visible_unit, "observations");
    assert_eq!(acct_obs.visible_summary(), "8 observations");
}

#[test]
fn xy_replicate_spread_beeswarm_jitter_and_aligned_keep_y_and_lines_exact() {
    use curvebook_doc::{ConnectingLineStyle, LineConnectionKind, ReplicateOverlayStyle};
    use curvebook_palette::LineDashStyle;

    // 3 discrete doses with 3 tightly clustered replicates on flat asymptotes.
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 3).expect("xy");
    let rows = [(1.0, [2.0, 2.0, 2.0]), (2.0, [50.0, 50.2, 49.8]), (3.0, [98.0, 98.0, 98.0])];
    for (r, (x, ys)) in rows.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(*x)).expect("set x");
        for (sc, &y) in ys.iter().enumerate() {
            xy.data_sets[0].cells[r][sc] = Cell::number(y);
        }
    }
    let ds = DataSheet::new(SheetId::new("xy_spread"), "DoseResp", TableArchetype::Xy(xy)).expect("ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_spread"), &ds).expect("gs");
    gs.initialized = true;
    gs.spec.series[0].y_error_bars = None;
    let line_color = Rgba8::rgb(0, 114, 178);
    gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle {
            shape: MarkerShape::Circle,
            fill_mode: MarkerFillMode::Filled,
            size_pt: 5.0,
            fill_color: line_color,
            stroke_color: line_color,
            stroke_width_pt: 0.75,
        }),
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.5,
            color: line_color,
        }),
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::SummaryCenter,
    };
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add data");
    doc.add_graph_sheet(gs.clone()).expect("add graph");

    // 1. Default is AlignedColumn, keeping all replicates at exact X.
    assert_eq!(gs.spec.series[0].replicate_spread, ReplicateOverlayStyle::AlignedColumn);
    let sc_aligned = compile_graph(&gs, &doc).expect("compile aligned");
    assert_eq!(sc_aligned.plotted_points.len(), 9);
    let exact_xs: Vec<f64> = (0..3)
        .map(|row| {
            let row_pts: Vec<_> = sc_aligned.plotted_points.iter().filter(|p| p.source_cell.row == row).collect();
            assert_eq!(row_pts.len(), 3);
            let x0 = row_pts[0].center_pt.x;
            assert!(row_pts.iter().all(|p| (p.center_pt.x - x0).abs() < 1e-9), "aligned replicates must share exact X");
            x0
        })
        .collect();

    // 2. Opt-in DeterministicBeeswarm spreads overlapping replicates symmetrically, keeps Y exact,
    //    keeps connecting line unshifted, and keeps adjacent doses separated.
    let mut gs_bee = gs.clone();
    gs_bee.spec.series[0].replicate_spread = ReplicateOverlayStyle::DeterministicBeeswarm;
    let sc_bee_a = compile_graph(&gs_bee, &doc).expect("compile beeswarm a");
    let sc_bee_b = compile_graph(&gs_bee, &doc).expect("compile beeswarm b");
    assert_eq!(sc_bee_a.plotted_points.len(), 9);
    // Determinism (F4.2): identical plotted_points across runs.
    for (pa, pb) in sc_bee_a.plotted_points.iter().zip(sc_bee_b.plotted_points.iter()) {
        assert_eq!(pa.center_pt, pb.center_pt, "beeswarm layout must be 100% deterministic");
    }
    // Exact Y preservation against AlignedColumn.
    for (p_bee, p_aln) in sc_bee_a.plotted_points.iter().zip(sc_aligned.plotted_points.iter()) {
        assert_eq!(p_bee.source_cell, p_aln.source_cell);
        assert!((p_bee.center_pt.y - p_aln.center_pt.y).abs() < 1e-9, "Y coordinate must never be distorted");
    }
    // Non-overlapping within each dose and strictly separated from adjacent doses.
    let min_step = (exact_xs[1] - exact_xs[0]).abs().min((exact_xs[2] - exact_xs[1]).abs());
    for (row, &exact_x) in exact_xs.iter().enumerate().take(3) {
        let mut xs: Vec<f64> = sc_bee_a.plotted_points.iter().filter(|p| p.source_cell.row == row).map(|p| p.center_pt.x).collect();
        xs.sort_by(f64::total_cmp);
        assert!((xs[1] - xs[0]) > 2.0 && (xs[2] - xs[1]) > 2.0, "row {row} replicates must separate cleanly: {xs:?}");
        for &x in &xs {
            assert!((x - exact_x).abs() <= 0.30 * min_step + 1e-6, "row {row} spread bled toward neighbor: x={x}, exact={exact_x}");
        }
    }
    // Connecting line path must remain identical (anchored at exact X).
    let line_cmds = |sc: &crate::ChartScene| -> Vec<crate::PathCmd> {
        sc.primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(s), clip: Some(_) } if s.color == line_color && path.commands.len() == 3 => {
                    Some(path.commands.clone())
                }
                _ => None,
            })
            .expect("connecting line path")
    };
    assert_eq!(line_cmds(&sc_bee_a), line_cmds(&sc_aligned), "connecting line must stay anchored at exact X");

    // 3. DeterministicJitter spreads deterministically within bounds while keeping Y exact.
    let mut gs_jit = gs.clone();
    gs_jit.spec.series[0].replicate_spread = ReplicateOverlayStyle::DeterministicJitter;
    let sc_jit_a = compile_graph(&gs_jit, &doc).expect("compile jitter a");
    let sc_jit_b = compile_graph(&gs_jit, &doc).expect("compile jitter b");
    for (pa, pb) in sc_jit_a.plotted_points.iter().zip(sc_jit_b.plotted_points.iter()) {
        assert_eq!(pa.center_pt, pb.center_pt, "jitter layout must be deterministic");
    }
    for (p_jit, p_aln) in sc_jit_a.plotted_points.iter().zip(sc_aligned.plotted_points.iter()) {
        assert!((p_jit.center_pt.y - p_aln.center_pt.y).abs() < 1e-9, "jitter must keep Y exact");
        let row = p_jit.source_cell.row;
        assert!((p_jit.center_pt.x - exact_xs[row]).abs() <= 0.30 * min_step + 1e-6);
    }
    let row0_jit_xs: Vec<f64> = sc_jit_a.plotted_points.iter().filter(|p| p.source_cell.row == 0).map(|p| p.center_pt.x).collect();
    assert!(row0_jit_xs.iter().any(|&x| (x - exact_xs[0]).abs() > 0.5), "jitter should spread coincident replicates: {row0_jit_xs:?}");
}

#[test]
fn xy_small_n_omitted_ci_spreads_replicates_while_keeping_mean_bar_centered() {
    use curvebook_doc::{ErrorBarSpec, ReplicateOverlayStyle};

    // n = 3/dose with identical flat-asymptote replicates triggers small-n CI omission.
    let (doc, mut gs) = make_xy_replicates_graph(&[10.0, 10.0, 10.0]);
    gs.spec.series[0].y_error_bars = Some(ErrorBarSpec::default());

    assert_eq!(gs.spec.series[0].replicate_spread, ReplicateOverlayStyle::AlignedColumn);
    let sc_aln = compile_graph(&gs, &doc).expect("compile small-n aligned");
    let mut gs_bee = gs.clone();
    gs_bee.spec.series[0].replicate_spread = ReplicateOverlayStyle::DeterministicBeeswarm;
    let sc_bee = compile_graph(&gs_bee, &doc).expect("compile small-n beeswarm");

    assert_eq!(sc_bee.plotted_points.len(), 6);
    for row in 0..2 {
        let mut bee_xs: Vec<f64> = sc_bee.plotted_points.iter().filter(|p| p.source_cell.row == row).map(|p| p.center_pt.x).collect();
        let aln_xs: Vec<f64> = sc_aln.plotted_points.iter().filter(|p| p.source_cell.row == row).map(|p| p.center_pt.x).collect();
        bee_xs.sort_by(f64::total_cmp);
        assert!((bee_xs[1] - bee_xs[0]) > 1.5 && (bee_xs[2] - bee_xs[1]) > 1.5, "small-n row {row} replicates must spread: {bee_xs:?}");
        assert!(aln_xs.windows(2).all(|w| (w[0] - w[1]).abs() < 1e-9), "aligned small-n replicates must stay stacked: {aln_xs:?}");
    }
}
