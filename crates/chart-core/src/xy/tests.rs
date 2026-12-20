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
fn xy_error_bars_default_to_series_color_honor_override_and_preserve_legacy_black() {
    use curvebook_doc::{ErrorBarMetric, ErrorBarSpec, FigureStyle};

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

    // 1. Unified profile (`!LegacyV1`) with `color: None` uses resolved series colour and draws before markers.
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
    let mut gs_override = gs.clone();
    gs_override.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, color: Some(custom), ..ErrorBarSpec::default() });
    let sc_override = compile_graph(&gs_override, &doc).expect("compile override");
    let ov_colors = collect_error_bar_stroke_colors(&sc_override);
    assert!(!ov_colors.is_empty());
    assert!(ov_colors.iter().all(|&c| c == custom), "explicit override must win: {ov_colors:?}");

    // 3. `LegacyV1` preserves `Rgba8::BLACK` when `color: None`.
    let mut gs_legacy = gs;
    gs_legacy.spec.figure_style = FigureStyle::legacy_v1();
    let sc_legacy = compile_graph(&gs_legacy, &doc).expect("compile legacy");
    let leg_colors = collect_error_bar_stroke_colors(&sc_legacy);
    assert!(!leg_colors.is_empty());
    assert!(leg_colors.iter().all(|&c| c == Rgba8::BLACK), "LegacyV1 must preserve black error bars: {leg_colors:?}");
}

#[test]
fn xy_small_n_default_ci_policy_mirrors_f41_without_overriding_explicit_or_legacy() {
    use curvebook_doc::{ErrorBarMetric, ErrorBarSpec, FigureStyle};

    // n = 3 with default ErrorBarSpec (95% CI) omits error bars on unified profile.
    let (doc_n3, mut gs_n3) = make_xy_replicates_graph(&[10.0, 12.0, 14.0]);
    gs_n3.spec.series[0].y_error_bars = Some(ErrorBarSpec::default());
    let sc_n3_default = compile_graph(&gs_n3, &doc_n3).expect("compile n=3 default");
    assert!(collect_error_bar_stroke_colors(&sc_n3_default).is_empty(), "n <= 3 default 95% CI should be omitted under unified profile (F4.1)");

    // n = 3 with explicit user-chosen SD error bar is NEVER overridden.
    let mut gs_n3_sd = gs_n3.clone();
    gs_n3_sd.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    let sc_n3_sd = compile_graph(&gs_n3_sd, &doc_n3).expect("compile n=3 SD");
    assert!(!collect_error_bar_stroke_colors(&sc_n3_sd).is_empty(), "explicit SD at n=3 must still draw error bars");

    // n = 3 on saved LegacyV1 figure keeps its legacy 95% CI error bars in black (F2.11).
    let mut gs_n3_legacy = gs_n3;
    gs_n3_legacy.spec.figure_style = FigureStyle::legacy_v1();
    let sc_n3_legacy = compile_graph(&gs_n3_legacy, &doc_n3).expect("compile n=3 legacy");
    let leg_colors = collect_error_bar_stroke_colors(&sc_n3_legacy);
    assert!(!leg_colors.is_empty(), "LegacyV1 at n=3 must preserve legacy 95% CI error bars");
    assert!(leg_colors.iter().all(|&c| c == Rgba8::BLACK));

    // n = 4 with default ErrorBarSpec draws 95% CI error bars under unified profile.
    let (doc_n4, mut gs_n4) = make_xy_replicates_graph(&[10.0, 12.0, 14.0, 16.0]);
    gs_n4.spec.series[0].y_error_bars = Some(ErrorBarSpec::default());
    let sc_n4_default = compile_graph(&gs_n4, &doc_n4).expect("compile n=4 default");
    assert!(!collect_error_bar_stroke_colors(&sc_n4_default).is_empty(), "n >= 4 default 95% CI must draw error bars");
}
