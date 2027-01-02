//! Chart rendering tests for `ColumnTable` pre-summarized asymmetric (`MeanLowHigh`,
//! `UpperLowerLimits`, `MedianIqr`) and symmetric no-`N` (`MeanSd`, `MeanSem`) modes across
//! bar charts (vertical & horizontal), box-and-whisker, floating bars, and aligned dot plots.

use curvebook_chart::{PathCmd, ScenePrimitive, compile_graph};
use curvebook_doc::{
    CartesianOrientation, Cell, ColumnDesignHint, ColumnTable, DataSheet, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec, GraphSheet, GraphSpec,
    GraphicalDataObject, ProjectDocument, SheetId, SubcolumnMode, SummaryMeasure, TableArchetype, WhiskerMethod,
};
use curvebook_palette::Rgba8;

fn make_column_doc(mode: SubcolumnMode, rows: Vec<Vec<Cell>>) -> ProjectDocument {
    let mut doc = ProjectDocument::new("Column Summary Chart").unwrap();
    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, mode, 1, rows.len()).unwrap();
    col.data_sets[0].title = String::from("Group A");
    col.data_sets[0].cells = rows.into();
    doc.add_data_sheet(DataSheet::new("col-1", "Summary Data", TableArchetype::Column(col)).unwrap()).unwrap();
    doc
}

fn vertical_error_bar_stem_endpoints(scene: &curvebook_chart::ChartScene) -> Vec<(f64, f64, f64)> {
    let plot = scene.plot_rect_pt;
    let mut stems = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } = prim
            && path.commands.len() == 2
            && let (PathCmd::MoveTo(p0), PathCmd::LineTo(p1)) = (path.commands[0], path.commands[1])
            && (p0.x - p1.x).abs() < 1e-4
            && (p0.y - p1.y).abs() > 2.0
            && p0.x > plot.x + 1.0
            && p0.x < plot.right() - 1.0
        {
            stems.push((p0.x, p0.y.min(p1.y), p0.y.max(p1.y)));
        }
    }
    stems
}

fn filled_bar_rects(scene: &curvebook_chart::ChartScene) -> Vec<(f64, f64, f64, f64)> {
    let plot = scene.plot_rect_pt;
    let mut rects = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } = prim {
            let mut xs = Vec::new();
            let mut ys = Vec::new();
            for cmd in &path.commands {
                if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) = cmd {
                    xs.push(p.x);
                    ys.push(p.y);
                }
            }
            if xs.len() >= 4 {
                let x0 = xs.iter().copied().fold(f64::INFINITY, f64::min);
                let x1 = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let y0 = ys.iter().copied().fold(f64::INFINITY, f64::min);
                let y1 = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let w = x1 - x0;
                let h = y1 - y0;
                // Exclude small square data markers (<= 6pt x 6pt) when detecting bar rectangles.
                if x0 >= plot.x - 1.0 && x1 <= plot.right() + 1.0 && w > 4.0 && h > 2.0 && (w > 6.5 || h > 6.5) {
                    rects.push((x0, y0, x1, y1));
                }
            }
        }
    }
    rects
}

#[test]
fn column_asymmetric_modes_render_asymmetric_bar_whiskers_vertical_and_horizontal() {
    // Center = 20.0, lower = 16.0 (down 4), upper = 32.0 (up 12) => 3:1 upper-to-lower whisker ratio.
    let cases = [
        (SubcolumnMode::MeanLowHigh, vec![Cell::number(20.0), Cell::number(4.0), Cell::number(12.0)]),
        (SubcolumnMode::UpperLowerLimits, vec![Cell::number(20.0), Cell::number(16.0), Cell::number(32.0)]),
        (SubcolumnMode::MedianIqr, vec![Cell::number(20.0), Cell::number(16.0), Cell::number(32.0)]),
    ];

    for (mode, row) in cases {
        let doc = make_column_doc(mode, vec![row]);
        let mut spec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
        spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: spec.palette.color_at(0).with_alpha(210),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm),
        };
        spec.series[0].y_error_bars =
            Some(ErrorBarSpec { metric: ErrorBarMetric::ExplicitSubcolumns, direction: ErrorBarDirection::Both, ..ErrorBarSpec::default() });

        let gs = GraphSheet {
            id: SheetId::new("g-v"),
            title: format!("Col {mode:?}"),
            initialized: true,
            spec: spec.clone(),
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        let scene = compile_graph(&gs, &doc).unwrap();
        assert!(scene.warnings.is_empty(), "expected zero warnings for {mode:?} bar plot, got {:?}", scene.warnings);

        let bars = filled_bar_rects(&scene);
        assert_eq!(bars.len(), 1, "expected one filled bar for {mode:?}");
        let bar_top_y = bars[0].1;

        let stems = vertical_error_bar_stem_endpoints(&scene);
        assert!(!stems.is_empty(), "expected vertical error bar stem for {mode:?}");
        // In screen coordinates (y increases downward): y_upper < bar_top_y < y_lower.
        let (_, y_top, y_bot) = stems[0];
        let upper_arm_pt = bar_top_y - y_top;
        let lower_arm_pt = y_bot - bar_top_y;
        assert!(upper_arm_pt > 2.0 && lower_arm_pt > 2.0, "{mode:?}: arms ({upper_arm_pt}, {lower_arm_pt})");
        let ratio = upper_arm_pt / lower_arm_pt;
        assert!((ratio - 3.0).abs() < 0.05, "{mode:?}: expected 3:1 asymmetric whisker ratio (up=12 vs down=4), got {ratio:.4}");

        // Horizontal orientation compiles cleanly with zero warnings as well.
        let mut hspec = spec;
        hspec.orientation = CartesianOrientation::Horizontal;
        let hgs = GraphSheet {
            id: SheetId::new("g-h"),
            title: format!("Horiz {mode:?}"),
            initialized: true,
            spec: hspec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        let hscene = compile_graph(&hgs, &doc).unwrap();
        assert!(hscene.warnings.is_empty(), "horizontal {mode:?} warnings: {:?}", hscene.warnings);
        assert!(!filled_bar_rects(&hscene).is_empty());
    }
}

#[test]
fn column_median_iqr_and_limits_render_box_floating_and_dot_plots_honestly() {
    // 1. MedianIqr BoxAndWhisker draws Q1..Q3 box + median rule cleanly with zero warnings.
    let iqr_doc = make_column_doc(SubcolumnMode::MedianIqr, vec![vec![Cell::number(20.0), Cell::number(14.0), Cell::number(30.0)]]);
    let mut box_spec = GraphSpec::default_for_data_sheet(&iqr_doc.data_sheets[0]);
    box_spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        fill_color: Rgba8::rgba(120, 170, 220, 200),
        stroke_color: Rgba8::BLACK,
        show_outliers: false,
        show_all_points: false,
    };
    box_spec.series[0].y_error_bars = None;
    let box_gs = GraphSheet {
        id: SheetId::new("g-iqr-box"),
        title: String::from("IQR Box"),
        initialized: true,
        spec: box_spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let box_scene = compile_graph(&box_gs, &iqr_doc).unwrap();
    assert!(box_scene.warnings.is_empty(), "MedianIqr BoxAndWhisker must emit zero warnings: {:?}", box_scene.warnings);
    assert_eq!(filled_bar_rects(&box_scene).len(), 1, "MedianIqr BoxAndWhisker must render Q1..Q3 box");

    // 2. UpperLowerLimits FloatingBar renders [Lower, Upper] floating span with zero warnings.
    let ul_doc = make_column_doc(SubcolumnMode::UpperLowerLimits, vec![vec![Cell::number(25.0), Cell::number(18.0), Cell::number(35.0)]]);
    let mut fl_spec = GraphSpec::default_for_data_sheet(&ul_doc.data_sheets[0]);
    fl_spec.series[0].gdo = GraphicalDataObject::FloatingBar {
        summary: Some(SummaryMeasure::Mean),
        fill_color: Rgba8::rgba(180, 210, 150, 220),
        border_color: Rgba8::BLACK,
        border_width_pt: 1.0,
    };
    fl_spec.series[0].y_error_bars = None;
    let fl_gs = GraphSheet {
        id: SheetId::new("g-ul-float"),
        title: String::from("UL Floating"),
        initialized: true,
        spec: fl_spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let fl_scene = compile_graph(&fl_gs, &ul_doc).unwrap();
    assert!(fl_scene.warnings.is_empty(), "UpperLowerLimits FloatingBar warnings: {:?}", fl_scene.warnings);
    assert_eq!(filled_bar_rects(&fl_scene).len(), 1);
}

#[test]
fn column_mean_sd_and_sem_render_symmetric_whiskers_and_warn_on_multi_row_unpoolable() {
    for mode in [SubcolumnMode::MeanSd, SubcolumnMode::MeanSem] {
        let doc = make_column_doc(mode, vec![vec![Cell::number(20.0), Cell::number(5.0)]]);
        let mut spec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
        spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: spec.palette.color_at(0).with_alpha(210),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm),
        };
        spec.series[0].y_error_bars = Some(ErrorBarSpec {
            metric: if mode == SubcolumnMode::MeanSd { ErrorBarMetric::Sd } else { ErrorBarMetric::Sem },
            direction: ErrorBarDirection::Both,
            ..ErrorBarSpec::default()
        });
        let gs = GraphSheet {
            id: SheetId::new("g-sym"),
            title: format!("Col {mode:?}"),
            initialized: true,
            spec: spec.clone(),
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        let scene = compile_graph(&gs, &doc).unwrap();
        assert!(scene.warnings.is_empty(), "{mode:?} warnings: {:?}", scene.warnings);
        let bars = filled_bar_rects(&scene);
        let stems = vertical_error_bar_stem_endpoints(&scene);
        assert_eq!(bars.len(), 1);
        assert!(!stems.is_empty());
        let bar_top = bars[0].1;
        let (_, y_top, y_bot) = stems[0];
        let upper_arm = bar_top - y_top;
        let lower_arm = y_bot - bar_top;
        assert!((upper_arm - lower_arm).abs() < 1e-4, "{mode:?} whisker must be symmetric: up={upper_arm}, down={lower_arm}");

        // Multiple unpoolable rows emit explicit `multiple_unpoolable_summary_rows` warning.
        let multi_doc = make_column_doc(mode, vec![vec![Cell::number(20.0), Cell::number(5.0)], vec![Cell::number(25.0), Cell::number(3.0)]]);
        let multi_scene = compile_graph(&gs, &multi_doc).unwrap();
        assert!(
            multi_scene.warnings.iter().any(|w| w.code == "multiple_unpoolable_summary_rows"),
            "{mode:?} multi-row column should warn, got {:?}",
            multi_scene.warnings
        );
    }
}

#[test]
fn percentile_whiskers_match_type6_quartiles_and_bar_width_overrides_honor_superimposed_mv_and_contingency() {
    use curvebook_doc::{
        ContingencyTable, GroupedArrangement, GroupedTable, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode, VariableRole,
    };

    // N8-1: [0, 10, 20], [0, 10, 20, 30], and [0, 10, 20, 30, 40] with Percentile10To90 must
    // never render whiskers inside the Q1..Q3 box.
    for (vals, expect_outer_stems) in [(vec![0.0, 10.0, 20.0], false), (vec![0.0, 10.0, 20.0, 30.0], true), (vec![0.0, 10.0, 20.0, 30.0, 40.0], true)]
    {
        let mut col = ColumnTable::new(ColumnDesignHint::default(), 1, vals.len()).unwrap();
        col.data_sets[0].title = String::from("BoxSeries");
        col.data_sets[0].cells = vals.iter().map(|&v| vec![Cell::number(v)]).collect();
        let mut doc = ProjectDocument::new("Box Whisker Type6").unwrap();
        doc.add_data_sheet(DataSheet::new("col-box", "Box", TableArchetype::Column(col)).unwrap()).unwrap();
        let mut spec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
        spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::Percentile10To90,
            fill_color: Rgba8::rgba(140, 180, 220, 200),
            stroke_color: Rgba8::BLACK,
            show_outliers: true,
            show_all_points: false,
        };
        let gs = GraphSheet {
            id: SheetId::new("g-box"),
            title: String::from("Box"),
            initialized: true,
            spec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        let scene = compile_graph(&gs, &doc).unwrap();
        let boxes = filled_bar_rects(&scene);
        assert_eq!(boxes.len(), 1);
        let (_, box_top_y, _, box_bot_y) = boxes[0];
        let stems = vertical_error_bar_stem_endpoints(&scene);
        if expect_outer_stems {
            assert!(!stems.is_empty(), "expected outer whisker stems for {vals:?}");
            // In screen Y (top smaller, bottom larger), upper whisker goes <= box_top_y and lower goes >= box_bot_y.
            let min_whisker_y = stems.iter().map(|s| s.1).fold(f64::INFINITY, f64::min);
            let max_whisker_y = stems.iter().map(|s| s.2).fold(f64::NEG_INFINITY, f64::max);
            assert!(min_whisker_y < box_top_y - 1.0, "upper whisker ({min_whisker_y}) must extend above box top ({box_top_y}) for {vals:?}");
            assert!(max_whisker_y > box_bot_y + 1.0, "lower whisker ({max_whisker_y}) must extend below box bottom ({box_bot_y}) for {vals:?}");
        } else {
            // For n=3, Type-6 P10 == Q1 == 0 and P90 == Q3 == 20, so no whisker stem lies strictly inside Q1..Q3.
            assert!(
                stems.iter().all(|s| s.1 <= box_top_y + 1e-6 && s.2 >= box_bot_y - 1e-6),
                "no whisker stem may lie inside box ({box_top_y}..{box_bot_y}) for {vals:?}: {stems:?}"
            );
        }
    }

    // DELTA-sci-3: Grouped Superimposed bars narrow rank >= 1 bars even when bar_width_override_pt is set.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 1).unwrap();
    grp.data_sets[0].cells = vec![vec![Cell::number(18.0)]].into();
    grp.data_sets[1].cells = vec![vec![Cell::number(12.0)]].into();
    let mut doc_sup = ProjectDocument::new("Superimposed").unwrap();
    doc_sup.add_data_sheet(DataSheet::new("grp-sup", "Sup", TableArchetype::Grouped(grp)).unwrap()).unwrap();
    let mut spec_sup = GraphSpec::default_for_data_sheet(&doc_sup.data_sheets[0]);
    spec_sup.grouped_arrangement = GroupedArrangement::Superimposed;
    let c_back = Rgba8::rgb(200, 60, 60);
    let c_front = Rgba8::rgb(60, 60, 200);
    for (idx, c) in [(0, c_back), (1, c_front)] {
        spec_sup.series[idx].bar_width_override_pt = Some(25.0);
        spec_sup.series[idx].gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: c,
            border_color: c,
            border_width_pt: 1.0,
            replicate_overlay: None,
        };
    }
    let gs_sup = GraphSheet {
        id: SheetId::new("g-sup"),
        title: String::from("Sup"),
        initialized: true,
        spec: spec_sup,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let sc_sup = compile_graph(&gs_sup, &doc_sup).unwrap();
    let widths_sup: Vec<f64> = filled_bar_rects(&sc_sup).into_iter().map(|(x0, _, x1, _)| x1 - x0).collect();
    assert_eq!(widths_sup.len(), 2);
    assert!((widths_sup[0] - 25.0).abs() < 1e-6, "back superimposed bar should be 25pt: {widths_sup:?}");
    assert!((widths_sup[1] - 22.0).abs() < 1e-6, "front superimposed bar should narrow by 0.88 -> 22pt: {widths_sup:?}");

    // DELTA-sci-4a: Multivariate Categorical BarWithReplicates & FloatingBar honor bar_width_override_pt.
    let mut mv = MultipleVariablesTable::new(2, 4).unwrap();
    mv.variables[0].lock_role(VariableRole::Categorical);
    for (r, (g, y)) in [("A", 10.0), ("A", 14.0), ("B", 20.0), ("B", 26.0)].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(g);
        mv.variables[1].cells[r] = Cell::number(y);
    }
    let mut doc_mv = ProjectDocument::new("MV Width").unwrap();
    doc_mv.add_data_sheet(DataSheet::new("mv-w", "MV", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    for gdo in [
        GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgb(80, 130, 200),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: None,
        },
        GraphicalDataObject::FloatingBar {
            summary: Some(SummaryMeasure::Mean),
            fill_color: Rgba8::rgb(80, 180, 130),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
        },
    ] {
        let mut spec_mv = GraphSpec::default_for_data_sheet(&doc_mv.data_sheets[0]);
        spec_mv.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars: None },
            x_column: 0,
            y_column: 1,
            color: curvebook_doc::ColorChannelMapping::Constant(Rgba8::rgb(0, 114, 178)),
            size: curvebook_doc::SizeChannelMapping::Constant { radius_pt: 4.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        spec_mv.series[1].bar_width_override_pt = Some(19.0);
        let gs_mv = GraphSheet {
            id: SheetId::new("g-mv-w"),
            title: String::from("MV W"),
            initialized: true,
            spec: spec_mv,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        let sc_mv = compile_graph(&gs_mv, &doc_mv).unwrap();
        let mv_widths: Vec<f64> = filled_bar_rects(&sc_mv).into_iter().map(|(x0, _, x1, _)| x1 - x0).collect();
        assert_eq!(mv_widths.len(), 2);
        assert!(mv_widths.iter().all(|&w| (w - 19.0).abs() < 1e-6), "expected 19pt MV bars, got {mv_widths:?}");
    }

    // DELTA-sci-4b: Contingency Grouped bars honor per-series bar_width_override_pt.
    let mut ct = ContingencyTable::new(2, 2).unwrap();
    ct.data_sets[0].cells = vec![vec![Cell::number(12.0)], vec![Cell::number(18.0)]].into();
    ct.data_sets[1].cells = vec![vec![Cell::number(24.0)], vec![Cell::number(15.0)]].into();
    let mut doc_ct = ProjectDocument::new("Contingency Width").unwrap();
    doc_ct.add_data_sheet(DataSheet::new("ct-w", "CT", TableArchetype::Contingency(ct)).unwrap()).unwrap();
    let mut spec_ct = GraphSpec::default_for_data_sheet(&doc_ct.data_sheets[0]);
    spec_ct.grouped_arrangement = GroupedArrangement::Interleaved;
    spec_ct.series[0].bar_width_override_pt = Some(15.0);
    spec_ct.series[1].bar_width_override_pt = Some(9.0);
    let gs_ct = GraphSheet {
        id: SheetId::new("g-ct-w"),
        title: String::from("CT W"),
        initialized: true,
        spec: spec_ct,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let sc_ct = compile_graph(&gs_ct, &doc_ct).unwrap();
    let ct_widths: Vec<f64> = filled_bar_rects(&sc_ct).into_iter().map(|(x0, _, x1, _)| x1 - x0).collect();
    assert_eq!(ct_widths.len(), 4);
    assert!((ct_widths[0] - 15.0).abs() < 1e-6 && (ct_widths[1] - 9.0).abs() < 1e-6, "contingency bars must honor overrides: {ct_widths:?}");
}

#[test]
fn default_group_graph_uses_95ci_and_omits_bar_at_small_n() {
    assert_eq!(ErrorBarSpec::default().metric, ErrorBarMetric::ConfidenceInterval95);

    // Group 0 has n = 5 (draws bar + points + 95% CI), Group 1 has n = 3 (omits bar & error bar, draws points + mean mark).
    let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 2, 5).unwrap();
    tbl.data_sets[0].title = String::from("N5");
    tbl.data_sets[1].title = String::from("N3");
    for (r, v) in [10.0, 11.0, 12.0, 13.0, 14.0].into_iter().enumerate() {
        tbl.data_sets[0].cells[r][0] = Cell::number(v);
    }
    for (r, v) in [20.0, 22.0, 24.0].into_iter().enumerate() {
        tbl.data_sets[1].cells[r][0] = Cell::number(v);
    }
    let mut doc = ProjectDocument::new("Default 95CI Small N").unwrap();
    doc.add_data_sheet(DataSheet::new("col-def", "Groups", TableArchetype::Column(tbl)).unwrap()).unwrap();
    let spec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    assert_eq!(spec.series[0].y_error_bars.as_ref().map(|e| e.metric), Some(ErrorBarMetric::ConfidenceInterval95));
    assert_eq!(spec.series[1].y_error_bars.as_ref().map(|e| e.metric), Some(ErrorBarMetric::ConfidenceInterval95));

    let gs = GraphSheet {
        id: SheetId::new("g-def"),
        title: String::from("Default"),
        initialized: true,
        spec: spec.clone(),
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let sc = compile_graph(&gs, &doc).unwrap();
    // Default new group graph uses AlignedDotPlot (no bars): n=5 draws 95% CI, n=3 omits 95% CI.
    assert!(filled_bar_rects(&sc).is_empty(), "default AlignedDotPlot must not draw filled bars");
    let eb_count = |scene: &curvebook_chart::ChartScene| {
        scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::PushGroup { id } if id == "error-bars")).count()
    };
    assert_eq!(eb_count(&sc), 1, "expected 1 error bar group (n=5 only; n=3 omits default 95% CI)");

    // Explicit BarWithReplicates with default 95% CI preserves both user-chosen bars while omitting the noisy 95% CI error bar at n = 3 (F4.1, SP2.2).
    let mut spec_bar = spec.clone();
    for (idx, s) in spec_bar.series.iter_mut().enumerate() {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: spec_bar.palette.color_at(idx).with_alpha(210),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm),
        };
    }
    let gs_bar = GraphSheet { id: SheetId::new("g-bar"), spec: spec_bar.clone(), ..gs.clone() };
    let sc_bar = compile_graph(&gs_bar, &doc).unwrap();
    assert_eq!(filled_bar_rects(&sc_bar).len(), 2, "explicit BarWithReplicates keeps both bars even at n=3");
    assert_eq!(eb_count(&sc_bar), 1, "explicit BarWithReplicates with default 95% CI omits error bar at n=3");

    // Explicit user-chosen SD error bar at n = 3 is NEVER overridden (both AlignedDotPlot and BarWithReplicates).
    let mut spec_sd_dot = spec;
    for s in &mut spec_sd_dot.series {
        s.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    }
    let gs_sd_dot = GraphSheet { id: SheetId::new("g-sd-dot"), spec: spec_sd_dot, ..gs.clone() };
    let sc_sd_dot = compile_graph(&gs_sd_dot, &doc).unwrap();
    assert_eq!(eb_count(&sc_sd_dot), 2, "explicit SD error bar at n=3 on AlignedDotPlot must never be overridden");

    let mut spec_sd = spec_bar.clone();
    for s in &mut spec_sd.series {
        s.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    }
    let gs_sd = GraphSheet { id: SheetId::new("g-sd"), spec: spec_sd, ..gs.clone() };
    let sc_sd = compile_graph(&gs_sd, &doc).unwrap();
    assert_eq!(filled_bar_rects(&sc_sd).len(), 2, "explicit SD error bar at n=3 must never be overridden");
}

#[test]
fn cld_and_nested_unit_captions_scale_to_narrow_canvas_and_do_not_overlap() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CompactLetterDisplaySpec, NestedTable, OneWayAnovaSpec, PairwiseComparisonRecord, PairwiseDisplayMode,
        ResultSheet, ResultStatus,
    };

    let mut nested = NestedTable::new(2, 4, 2).unwrap();
    nested.groups[0].title = String::from("Ctrl");
    nested.groups[1].title = String::from("Drug");
    nested.groups[0].subcolumn_titles = (1..=4).map(|i| format!("Mouse {i}")).collect();
    nested.groups[1].subcolumn_titles = (5..=8).map(|i| format!("Mouse {i}")).collect();
    for (g, group) in nested.groups.iter_mut().enumerate() {
        for (r, row) in group.cells.iter_mut().enumerate() {
            for (b, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number((10 + r) as f64 + (g as f64) * 8.0 + (b as f64));
            }
        }
    }
    let ds = DataSheet::new(SheetId::new("ds-cld-nest-cap"), "CLDNest", TableArchetype::Nested(nested)).unwrap();
    let mut doc = ProjectDocument::new("CLDNestCap").unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();

    let mut res =
        ResultSheet::new(AnalysisSpec::new("res-cld-anova", ds.id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap()).unwrap();
    res.status = ResultStatus::UpToDate;
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("Ctrl"),
        label_b: String::from("Drug"),
        estimate_diff: Some(-8.0),
        raw_p_or_q: 0.002,
        is_fdr_q: false,
        significant: true,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    doc.add_result_sheet(res.clone()).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cld-nest"), &ds).unwrap();
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(160.0, 220.0);
    gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
    gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(res.id));

    let sc = compile_graph(&gs, &doc).unwrap();
    let cld_lines: Vec<_> = sc
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t)
                if t.rich.plain_text().contains("sharing")
                    || t.rich.plain_text().contains("letter")
                    || t.rich.plain_text().contains("significantly")
                    || t.rich.plain_text().contains("α =") =>
            {
                Some(t)
            }
            _ => None,
        })
        .collect();
    assert!(!cld_lines.is_empty(), "CLD caption primitive missing");
    let joined_cld = cld_lines.iter().map(|t| t.rich.plain_text()).collect::<Vec<_>>().join(" ");
    assert!(
        joined_cld.contains("sharing a letter") || joined_cld.contains("not significantly different"),
        "unexpected CLD caption lines: {joined_cld:?}"
    );
    let nested_text = sc
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text().contains("mice/group") => Some(t),
            _ => None,
        })
        .expect("nested unit caption primitive missing");

    assert!(
        cld_lines.iter().all(|t| t.font_size_pt >= 5.0 && t.font_size_pt < 6.5),
        "long CLD caption on narrow 160pt canvas must stay in [5.0, 6.5) pt, got {:?}",
        cld_lines.iter().map(|t| t.font_size_pt).collect::<Vec<_>>()
    );
    assert!(
        cld_lines.iter().all(|t| (t.anchor_pt.y - nested_text.anchor_pt.y).abs() >= 8.0),
        "CLD caption y={:?} and nested caption y={} overlap on bottom margin",
        cld_lines.iter().map(|t| t.anchor_pt.y).collect::<Vec<_>>(),
        nested_text.anchor_pt.y
    );
}

#[test]
fn unified_raincloud_emits_native_cubic_clouds() {
    let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 2, 16).unwrap();
    tbl.data_sets[0].title = String::from("Ctrl");
    tbl.data_sets[1].title = String::from("Drug");
    for r in 0..16 {
        tbl.data_sets[0].cells[r][0] = Cell::number(10.0 + (r as f64) * 0.75);
        tbl.data_sets[1].cells[r][0] = Cell::number(20.0 + ((r * r) as f64) * 0.08);
    }
    let mut doc = ProjectDocument::new("RaincloudCubic").unwrap();
    let ds = DataSheet::new("col-rc-c", "Rain", TableArchetype::Column(tbl)).unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();

    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    for s in &mut spec.series {
        s.gdo = GraphicalDataObject::Raincloud {
            fill_color: Rgba8::rgba(86, 180, 233, 180),
            stroke_color: Rgba8::BLACK,
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            clip_to_observed_range: true,
            point_style: curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm,
            marker: None,
        };
    }
    let gs = GraphSheet {
        id: SheetId::new("g-rc-c"),
        title: String::from("RC"),
        initialized: true,
        spec: spec.clone(),
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let cloud_fill = Rgba8::rgba(86, 180, 233, 180);
    let sc_unified = compile_graph(&gs, &doc).unwrap();
    let cubic_clouds = sc_unified
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path { path, fill: Some(f), clip: Some(_), .. }
                if f.color == cloud_fill && path.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. }))
            )
        })
        .count();
    assert_eq!(cubic_clouds, 2, "UnifiedV1 raincloud must emit 2 native CubicTo clouds");
}

#[test]
fn broken_axis_bars_violins_before_after_and_picomolar_contingency_parts_of_whole() {
    use curvebook_chart::RectPt;
    use curvebook_doc::{AxisScale, AxisSegment, AxisSpec, ContingencyTable, GraphKind, PartsOfWholeLayout};

    // + + Broken Y axis [0, 15] / [30, 60] — bars, violins, and before/after lines
    // must emit per-segment clipped geometry and never paint straight through the break gap.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 10).unwrap();
    col.data_sets[0].title = String::from("Before");
    col.data_sets[1].title = String::from("After");
    for r in 0..10 {
        col.data_sets[0].cells[r][0] = Cell::number(4.0 + (r as f64) * 1.0);
        col.data_sets[1].cells[r][0] = Cell::number(35.0 + (r as f64) * 2.0);
    }
    let ds = DataSheet::new(SheetId::new("col-brk"), "BrokenCol", TableArchetype::Column(col)).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();

    let mut broken_y = AxisSpec::linear("Y");
    broken_y.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(15.0), scale: AxisScale::Linear, length_share: 0.5, ..AxisSegment::default() },
        AxisSegment { min: Some(30.0), max: Some(60.0), scale: AxisScale::Linear, length_share: 0.5, ..AxisSegment::default() },
    ];
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-brk-bar"), &ds).unwrap();
    gs.spec.y_axis = broken_y.clone();
    for (idx, s) in gs.spec.series.iter_mut().enumerate() {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: gs.spec.palette.color_at(idx).with_alpha(210),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm),
        };
    }
    let sc_bar = compile_graph(&gs, &doc).unwrap();
    let plot_h = sc_bar.plot_rect_pt.height;
    let bar_clips: Vec<RectPt> = sc_bar
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { fill: Some(_), clip: Some(c), .. } if c.height < plot_h - 1.0 => Some(*c),
            _ => None,
        })
        .collect();
    assert!(bar_clips.len() >= 2, "broken-axis bar spanning two segments must split into per-segment clipped rects: {bar_clips:?}");

    // BeforeAfterLines across broken Y axis must not draw a single segment bridging the break gap.
    let mut gs_ba = GraphSheet::new_uninitialized_for_data(SheetId::new("g-brk-ba"), &ds).unwrap();
    gs_ba.spec.y_axis = broken_y;
    for s in &mut gs_ba.spec.series {
        s.gdo = GraphicalDataObject::BeforeAfterLines { line_color: Rgba8::rgb(0, 114, 178), stroke_width_pt: 1.2, marker: None };
    }
    let sc_ba = compile_graph(&gs_ba, &doc).unwrap();
    let bridging = sc_ba.primitives.iter().any(|p| {
        matches!(
            p,
            ScenePrimitive::Path { stroke: Some(st), clip: Some(c), .. }
            if st.color == Rgba8::rgb(0, 114, 178) && (c.height - sc_ba.plot_rect_pt.height).abs() < 0.5
        )
    });
    assert!(!bridging, "BeforeAfterLines must not bridge across a broken Y-axis gap");

    // Parts-of-whole Column fallback must ignore +Inf so fractions stay finite.
    let mut col_inf = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap();
    col_inf.data_sets[0].cells[0][0] = Cell::number(10.0);
    col_inf.data_sets[0].cells[1][0] = Cell::number(f64::INFINITY);
    col_inf.data_sets[0].cells[2][0] = Cell::number(30.0);
    let ds_inf = DataSheet::new(SheetId::new("col-inf"), "ColInf", TableArchetype::Column(col_inf)).unwrap();
    let mut doc_inf = ProjectDocument::default();
    doc_inf.add_data_sheet(ds_inf.clone()).unwrap();
    let mut gs_pow = GraphSheet::new_uninitialized_for_data(SheetId::new("g-pow-inf"), &ds_inf).unwrap();
    gs_pow.spec.kind = GraphKind::PartsOfWhole;
    gs_pow.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true };
    let sc_pow = compile_graph(&gs_pow, &doc_inf).unwrap();
    let pow_texts: Vec<String> = sc_pow
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(
        !pow_texts.iter().any(|t| t.contains("NaN") || t.contains("inf")),
        "parts-of-whole must ignore +Inf without NaN/inf labels: {pow_texts:?}"
    );

    // Unstacked contingency proportion chart with small proportions (<= 0.25) must not clamp Y to [0, 1.1].
    let mut cont = ContingencyTable::new(5, 2).unwrap();
    for (c, ds) in cont.data_sets.iter_mut().enumerate() {
        ds.title = format!("C{c}");
        ds.cells[0][0] = Cell::number(1.0);
        ds.cells[1][0] = Cell::number(1.0);
    }
    let ds_cont = DataSheet::new(SheetId::new("cont-prop"), "Prop", TableArchetype::Contingency(cont)).unwrap();
    let mut doc_cont = ProjectDocument::default();
    doc_cont.add_data_sheet(ds_cont.clone()).unwrap();
    let mut gs_cont = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cont-prop"), &ds_cont).unwrap();
    gs_cont.spec.y_axis.title = String::from("Proportion");
    let sc_cont = compile_graph(&gs_cont, &doc_cont).unwrap();
    let cont_texts: Vec<String> = sc_cont
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(!cont_texts.iter().any(|t| t == "1" || t == "1.0"), "unstacked proportion bars (max=0.2) must not force [0, 1.1] axis: {cont_texts:?}");
}

#[test]
fn categorical_summary_omits_bars_below_axis_min_and_breaks_lines_across_axis_gap() {
    use curvebook_doc::{
        AxisScale, AxisSegment, AxisSpec, ColorChannelMapping, GraphKind, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode,
        SizeChannelMapping, SummaryMeasure, VariableRole,
    };

    // 1. CB-1540: BarWithReplicates with manual Y-axis min above group A's mean must omit the sliver and warn.
    let mut mv = MultipleVariablesTable::new(2, 6).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Value");
    for (r, (grp, val)) in [("Low", 4.0), ("Low", 6.0), ("High", 25.0), ("High", 35.0), ("Mid", 50.0), ("Mid", 50.0)].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(grp);
        mv.variables[1].cells[r] = Cell::number(val);
    }
    let ds = DataSheet::new(SheetId::new("mv-cat-bar"), "CatBar", TableArchetype::MultipleVariables(mv)).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();

    let bar_gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Mean,
        fill_color: Rgba8::rgb(213, 94, 0),
        replicate_overlay: None,
        border_color: Rgba8::BLACK,
        border_width_pt: 0.75,
    };
    let mut gs_bar = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cat-bar"), &ds).unwrap();
    gs_bar.spec.kind = GraphKind::MultipleVariables;
    gs_bar.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary { gdo: bar_gdo, y_error_bars: None },
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Constant(Rgba8::BLACK),
        size: SizeChannelMapping::Constant { radius_pt: 4.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    gs_bar.spec.y_axis = AxisSpec::linear("Value");
    gs_bar.spec.y_axis.segments = vec![AxisSegment { min: Some(10.0), max: Some(60.0), scale: AxisScale::Linear, ..AxisSegment::default() }];
    let sc_bar = compile_graph(&gs_bar, &doc).unwrap();
    assert!(
        sc_bar.warnings.iter().any(|w| w.code == "bar_below_axis_min"),
        "bar below manual Y-axis min must emit bar_below_axis_min warning: {:?}",
        sc_bar.warnings
    );
    let filled_bar_rects = sc_bar
        .primitives
        .iter()
        .filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), stroke: Some(_), clip: Some(_), .. } if f.color.a == 185))
        .count();
    assert_eq!(filled_bar_rects, 2, "only High and Mid bars should be drawn (Low below axis min omitted)");

    // 2. CB-1541: Connecting line must break across a middle group falling inside a broken Y-axis gap.
    let mut mv_gap = MultipleVariablesTable::new(2, 3).unwrap();
    mv_gap.variables[0].title = String::from("Group");
    mv_gap.variables[0].lock_role(VariableRole::Categorical);
    mv_gap.variables[1].title = String::from("Value");
    for (r, (grp, val)) in [("A", 5.0), ("B", 50.0), ("C", 6.0)].into_iter().enumerate() {
        mv_gap.variables[0].cells[r] = Cell::text(grp);
        mv_gap.variables[1].cells[r] = Cell::number(val);
    }
    let ds_gap = DataSheet::new(SheetId::new("mv-cat-gap"), "CatGap", TableArchetype::MultipleVariables(mv_gap)).unwrap();
    let mut doc_gap = ProjectDocument::default();
    doc_gap.add_data_sheet(ds_gap.clone()).unwrap();

    let line_col = Rgba8::rgb(12, 34, 56);
    let line_gdo = GraphicalDataObject::BeforeAfterLines { line_color: line_col, stroke_width_pt: 1.5, marker: None };
    let mut gs_line = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cat-gap"), &ds_gap).unwrap();
    gs_line.spec.kind = GraphKind::MultipleVariables;
    gs_line.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary { gdo: line_gdo, y_error_bars: None },
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Constant(Rgba8::BLACK),
        size: SizeChannelMapping::Constant { radius_pt: 4.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    gs_line.spec.y_axis = AxisSpec::linear("Value");
    gs_line.spec.y_axis.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(10.0), scale: AxisScale::Linear, length_share: 0.45, ..AxisSegment::default() },
        AxisSegment { min: Some(90.0), max: Some(100.0), scale: AxisScale::Linear, length_share: 0.55, ..AxisSegment::default() },
    ];
    let sc_line = compile_graph(&gs_line, &doc_gap).unwrap();
    let has_connecting_line =
        sc_line.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: None, stroke: Some(st), .. } if st.color == line_col));
    assert!(!has_connecting_line, "connecting line must not bridge across unmapped middle group B in broken-axis gap");
}

#[test]
fn aligned_dot_plot_default_covers_column_grouped_nested_small_n_beeswarm_and_saved_bar_compat() {
    use curvebook_doc::{GroupedTable, NestedTable, ReplicateOverlayStyle, SubcolumnMode};

    let count_error_bar_groups = |scene: &curvebook_chart::ChartScene| -> usize {
        scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::PushGroup { id } if id == "error-bars")).count()
    };

    // 1. Saved graph with BarWithReplicates still deserializes and renders bars unchanged (SP4.3).
    let mut col_saved = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).unwrap();
    for (r, (a, b)) in [(10.0, 20.0), (11.0, 21.0), (12.0, 22.0), (13.0, 23.0), (14.0, 24.0)].into_iter().enumerate() {
        col_saved.data_sets[0].cells[r][0] = Cell::number(a);
        col_saved.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ds_saved = DataSheet::new(SheetId::new("col-saved-bar"), "SavedBar", TableArchetype::Column(col_saved)).unwrap();
    let mut doc_saved = ProjectDocument::new("SavedBar").unwrap();
    doc_saved.add_data_sheet(ds_saved.clone()).unwrap();
    let mut saved_spec = GraphSpec::default_for_data_sheet(&ds_saved);
    for (idx, s) in saved_spec.series.iter_mut().enumerate() {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: saved_spec.palette.color_at(idx).with_alpha(210),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        };
    }
    let saved_json = serde_json::to_string(&saved_spec).unwrap();
    let restored_spec: GraphSpec = serde_json::from_str(&saved_json).unwrap();
    assert_eq!(restored_spec, saved_spec);
    let gs_saved = GraphSheet {
        id: SheetId::new("g-saved-bar"),
        title: String::from("Saved"),
        initialized: true,
        spec: restored_spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let sc_saved = compile_graph(&gs_saved, &doc_saved).unwrap();
    assert_eq!(filled_bar_rects(&sc_saved).len(), 2, "saved BarWithReplicates graph must still render 2 bars");

    // 2. New Column graph: n=5 (with 3 identical overlapping replicates) draws dots + crossbar + 95% CI,
    //    n=3 omits 95% CI, and overlapping replicates spread horizontally via deterministic beeswarm.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).unwrap();
    for (r, v) in [13.0, 15.0, 15.0, 15.0, 17.0].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    for (r, v) in [20.0, 22.0, 24.0].into_iter().enumerate() {
        col.data_sets[1].cells[r][0] = Cell::number(v);
    }
    let ds_col = DataSheet::new(SheetId::new("col-new-dot"), "NewCol", TableArchetype::Column(col)).unwrap();
    let mut doc_col = ProjectDocument::new("NewCol").unwrap();
    doc_col.add_data_sheet(ds_col.clone()).unwrap();
    let gs_col = GraphSheet::new_uninitialized_for_data(SheetId::new("g-col-dot"), &ds_col).unwrap();
    let sc_col = compile_graph(&gs_col, &doc_col).unwrap();
    assert!(filled_bar_rects(&sc_col).is_empty(), "new Column default graph must draw dots only (no bars)");
    assert_eq!(count_error_bar_groups(&sc_col), 1, "Column default must emit 95% CI only for n=5 (omit n=3)");
    let tied_xs: Vec<f64> =
        sc_col.plotted_points.iter().filter(|p| p.source_cell.col == 0 && (1..=3).contains(&p.source_cell.row)).map(|p| p.center_pt.x).collect();
    assert_eq!(tied_xs.len(), 3);
    for i in 0..tied_xs.len() {
        for j in (i + 1)..tied_xs.len() {
            assert!(
                (tied_xs[i] - tied_xs[j]).abs() >= 2.0,
                "overlapping replicates in AlignedDotPlot must not pile on top of each other: {tied_xs:?}"
            );
        }
    }

    // 3. New Grouped graph: row 0 has n=4 (draws 95% CI), row 1 has n=3 (omits 95% CI); zero bars.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 2).unwrap();
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        for (s, cell) in ds.cells[0].iter_mut().enumerate() {
            *cell = Cell::number(10.0 + (c as f64) * 5.0 + (s as f64));
        }
        for (s, cell) in ds.cells[1].iter_mut().take(3).enumerate() {
            *cell = Cell::number(20.0 + (c as f64) * 5.0 + (s as f64));
        }
    }
    let ds_grp = DataSheet::new(SheetId::new("grp-new-dot"), "NewGrp", TableArchetype::Grouped(grp)).unwrap();
    let mut doc_grp = ProjectDocument::new("NewGrp").unwrap();
    doc_grp.add_data_sheet(ds_grp.clone()).unwrap();
    let gs_grp = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp-dot"), &ds_grp).unwrap();
    let sc_grp = compile_graph(&gs_grp, &doc_grp).unwrap();
    assert!(filled_bar_rects(&sc_grp).is_empty(), "new Grouped default graph must draw dots only (no bars)");
    assert_eq!(count_error_bar_groups(&sc_grp), 2, "Grouped default must emit 95% CI for the two n=4 cells and omit the two n=3 cells");

    // 4. New Nested graph: group 0 has n=4 units (draws 95% CI), group 1 has n=3 units (omits 95% CI); zero bars.
    let mut nest = NestedTable::new(2, 4, 2).unwrap();
    for b in 0..4 {
        nest.groups[0].cells[0][b] = Cell::number(10.0 + (b as f64));
        nest.groups[0].cells[1][b] = Cell::number(10.5 + (b as f64));
    }
    for b in 0..3 {
        nest.groups[1].cells[0][b] = Cell::number(20.0 + (b as f64));
        nest.groups[1].cells[1][b] = Cell::number(20.5 + (b as f64));
    }
    let ds_nest = DataSheet::new(SheetId::new("nest-new-dot"), "NewNest", TableArchetype::Nested(nest)).unwrap();
    let mut doc_nest = ProjectDocument::new("NewNest").unwrap();
    doc_nest.add_data_sheet(ds_nest.clone()).unwrap();
    let gs_nest = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nest-dot"), &ds_nest).unwrap();
    let sc_nest = compile_graph(&gs_nest, &doc_nest).unwrap();
    assert!(filled_bar_rects(&sc_nest).is_empty(), "new Nested default graph must draw dots only (no bars)");
    assert_eq!(count_error_bar_groups(&sc_nest), 1, "Nested default must emit 95% CI only for n=4 units (omit n=3 units)");
}

fn three_and_five_replicates_doc() -> (ProjectDocument, GraphSpec) {
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).unwrap();
    table.data_sets[0].title = String::from("Five");
    table.data_sets[1].title = String::from("Three");
    for (row, v) in [10.0, 11.0, 12.0, 13.0, 14.0].into_iter().enumerate() {
        table.data_sets[0].cells[row][0] = Cell::number(v);
    }
    for (row, v) in [20.0, 22.0, 24.0].into_iter().enumerate() {
        table.data_sets[1].cells[row][0] = Cell::number(v);
    }
    let mut doc = ProjectDocument::new("Replicates").unwrap();
    doc.add_data_sheet(DataSheet::new("reps", "Replicates", TableArchetype::Column(table)).unwrap()).unwrap();
    let spec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    (doc, spec)
}

fn graph_of(spec: GraphSpec) -> GraphSheet {
    GraphSheet { id: SheetId::new("g"), title: String::from("G"), initialized: true, spec, floating_notes: Vec::new(), color_tag: None, origin: None }
}

fn count_error_bars(scene: &curvebook_chart::ChartScene) -> usize {
    scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::PushGroup { id } if id == "error-bars")).count()
}

fn text_starting_with(scene: &curvebook_chart::ChartScene, start: &str) -> Option<String> {
    scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Text(t) if t.rich.plain_text().starts_with(start) => Some(t.rich.plain_text()),
        _ => None,
    })
}

fn use_bars(spec: &mut GraphSpec) {
    for (idx, s) in spec.series.iter_mut().enumerate() {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: spec.palette.color_at(idx).with_alpha(210),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm),
        };
    }
}

#[test]
fn bars_saved_without_a_small_n_choice_are_drawn_as_points_and_mean_line() {
    let (doc, mut spec) = three_and_five_replicates_doc();
    use_bars(&mut spec);
    // The stored form of the default error bar in files written before schema v16.
    let stored: ErrorBarSpec = serde_json::from_value(serde_json::json!({
        "metric": "ConfidenceInterval95", "direction": "Both", "color": null
    }))
    .unwrap();
    for s in &mut spec.series {
        s.y_error_bars = Some(stored);
    }
    let scene = compile_graph(&graph_of(spec.clone()), &doc).unwrap();
    assert_eq!(filled_bar_rects(&scene).len(), 1, "the bar of the n = 3 group had no fill in saved figures");
    assert_eq!(count_error_bars(&scene), 1);
    assert_eq!(text_starting_with(&scene, "Error bars").as_deref(), Some("Error bars: 95% CI"), "the saved caption stays as it was");

    // The stored form survives another save, and a new graph keeps both fills.
    assert_eq!(serde_json::to_value(stored).unwrap().get("small_n"), None);
    for s in &mut spec.series {
        s.y_error_bars = Some(ErrorBarSpec::default());
    }
    assert_eq!(filled_bar_rects(&compile_graph(&graph_of(spec), &doc).unwrap()).len(), 2);
}

#[test]
fn chosen_interval_is_drawn_at_small_n_and_default_omission_is_stated() {
    let (doc, spec) = three_and_five_replicates_doc();
    let scene = compile_graph(&graph_of(spec.clone()), &doc).unwrap();
    assert_eq!(count_error_bars(&scene), 1);
    assert_eq!(text_starting_with(&scene, "Error bars").as_deref(), Some("Error bars: 95% CI (not drawn for 1 group with n \u{2264} 3)"));
    let notices: Vec<_> = scene.warnings.iter().filter(|w| w.code == "small_n_error_bar_omitted").collect();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].severity, curvebook_chart::ChartWarningSeverity::Notice);
    assert!(notices[0].message.contains("n \u{2264} 3: Three (n = 3)."), "{}", notices[0].message);
    assert!(!notices[0].message.contains("Five"), "{}", notices[0].message);

    // Restyling the default interval does not turn it into a chosen one.
    let mut coloured = spec.clone();
    for s in &mut coloured.series {
        s.y_error_bars = Some(ErrorBarSpec { color: Some(Rgba8::rgb(200, 0, 0)), ..ErrorBarSpec::default() });
    }
    assert_eq!(count_error_bars(&compile_graph(&graph_of(coloured), &doc).unwrap()), 1);

    let mut chosen = spec;
    for s in &mut chosen.series {
        s.y_error_bars = Some(ErrorBarSpec { small_n: curvebook_doc::SmallNErrorBars::Show, ..ErrorBarSpec::default() });
    }
    let scene = compile_graph(&graph_of(chosen), &doc).unwrap();
    assert_eq!(count_error_bars(&scene), 2, "a 95% CI the user asked for is drawn at n = 3");
    assert_eq!(text_starting_with(&scene, "Error bars").as_deref(), Some("Error bars: 95% CI"));
    assert!(scene.warnings.iter().all(|w| w.code != "small_n_error_bar_omitted"), "{:?}", scene.warnings);
}

#[test]
fn caption_names_no_interval_that_every_group_of_a_series_lost() {
    let (doc, mut spec) = three_and_five_replicates_doc();
    spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    let scene = compile_graph(&graph_of(spec), &doc).unwrap();
    assert_eq!(text_starting_with(&scene, "Error bars").as_deref(), Some("Error bars: SD"));
    assert!(scene.warnings.iter().any(|w| w.code == "small_n_error_bar_omitted"));
}

#[test]
fn stacked_arrangement_accumulates_the_value_axis_for_bars_only() {
    use curvebook_doc::{GroupedArrangement, GroupedTable};
    let mut table = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 1).unwrap();
    for ds in &mut table.data_sets {
        for (cell, v) in ds.cells[0].iter_mut().zip([98.0, 99.0, 101.0, 102.0]) {
            *cell = Cell::number(v);
        }
    }
    let mut doc = ProjectDocument::new("Stack").unwrap();
    doc.add_data_sheet(DataSheet::new("grp", "Grp", TableArchetype::Grouped(table)).unwrap()).unwrap();
    let mut spec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    spec.grouped_arrangement = GroupedArrangement::Stacked;
    let dots = compile_graph(&graph_of(spec.clone()), &doc).unwrap();
    let (_, dots_max) = dots.resolved_y_domain.unwrap();
    assert!(dots_max < 125.0, "points near 100 must not be given room for a total of 200, got {dots_max}");
    assert!(dots.warnings.iter().any(|w| w.code == "stacked_requires_bars"), "{:?}", dots.warnings);

    use_bars(&mut spec);
    let bars = compile_graph(&graph_of(spec), &doc).unwrap();
    let (_, bars_max) = bars.resolved_y_domain.unwrap();
    assert!(bars_max >= 200.0, "stacked bars reach 200, got {bars_max}");
    assert!(bars.warnings.iter().all(|w| w.code != "stacked_requires_bars"));
}

#[test]
fn log_axis_reports_points_at_or_below_zero() {
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    table.data_sets[0].title = String::from("Below");
    table.data_sets[1].title = String::from("Mixed");
    for (row, (a, b)) in [(-1.0, 0.0), (-2.0, 2.0), (-3.0, 3.0), (-4.0, 4.0)].into_iter().enumerate() {
        table.data_sets[0].cells[row][0] = Cell::number(a);
        table.data_sets[1].cells[row][0] = Cell::number(b);
    }
    let mut doc = ProjectDocument::new("Log").unwrap();
    doc.add_data_sheet(DataSheet::new("log", "Log", TableArchetype::Column(table)).unwrap()).unwrap();
    let mut spec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    for seg in &mut spec.y_axis.segments {
        seg.scale = curvebook_math::AxisScale::Log10;
    }
    let scene = compile_graph(&graph_of(spec), &doc).unwrap();
    assert_eq!(scene.plotted_points.len(), 3);
    let messages: Vec<&str> = scene.warnings.iter().filter(|w| w.code == "non_positive_on_log_axis").map(|w| w.message.as_str()).collect();
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages[0].starts_with("4 points in 'Below'"), "{messages:?}");
    assert!(messages[1].starts_with("1 point in 'Mixed'"), "{messages:?}");
}

#[test]
fn boxplot_tukey_and_percentile_whiskers_match_r_oracle() {
    use curvebook_testkit::oracle::{ActualValue, CaseFile};

    let oracles = CaseFile::from_json_str(
        "crates/chart/tests/oracles/chart_distribution_and_volcano_oracles.json",
        include_str!("../oracles/chart_distribution_and_volcano_oracles.json"),
    )
    .expect("load chart distribution oracles");
    let case_id = "boxplot_tukey_and_percentile_whiskers_r";
    let box_x = oracles.case(case_id).expect("boxplot case").input_f64_vec(&oracles.file, "box_x").expect("box_x");

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, box_x.len()).unwrap();
    col.data_sets[0].title = String::from("Sample");
    col.data_sets[0].cells = box_x.iter().map(|&v| vec![Cell::number(v)]).collect();
    let mut doc = ProjectDocument::new("BoxOracle").unwrap();
    doc.add_data_sheet(DataSheet::new("col-box-r", "BoxR", TableArchetype::Column(col)).unwrap()).unwrap();

    let extract_box = |whiskers: WhiskerMethod| -> ([f64; 5], Vec<f64>) {
        let mut spec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
        spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
            whiskers,
            fill_color: Rgba8::rgba(120, 170, 220, 200),
            stroke_color: Rgba8::BLACK,
            show_outliers: true,
            show_all_points: false,
        };
        spec.series[0].y_error_bars = None;
        let scene = compile_graph(&graph_of(spec), &doc).expect("compile boxplot");
        let (y_min, y_max) = scene.resolved_y_domain.expect("resolved y domain");
        let plot = scene.plot_rect_pt;
        let py_to_val = |py: f64| y_min + ((plot.bottom() - py) / plot.height) * (y_max - y_min);

        let boxes = filled_bar_rects(&scene);
        assert_eq!(boxes.len(), 1, "expected 1 IQR box for {whiskers:?}");
        let (_, box_top_y, _, box_bot_y) = boxes[0];
        let q3 = py_to_val(box_top_y);
        let q1 = py_to_val(box_bot_y);

        let median_y = scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) }
                    if (st.width_pt - 1.75).abs() < 1e-6 && path.commands.len() == 2 =>
                {
                    if let (PathCmd::MoveTo(p0), PathCmd::LineTo(p1)) = (path.commands[0], path.commands[1])
                        && (p0.y - p1.y).abs() < 1e-6
                    {
                        Some(p0.y)
                    } else {
                        None
                    }
                }
                _ => None,
            })
            .expect("median rule");
        let median = py_to_val(median_y);

        let stems = vertical_error_bar_stem_endpoints(&scene);
        assert_eq!(stems.len(), 2, "expected lower and upper whisker stems for {whiskers:?}");
        let min_y = stems.iter().map(|s| s.1).fold(f64::INFINITY, f64::min);
        let max_y = stems.iter().map(|s| s.2).fold(f64::NEG_INFINITY, f64::max);
        let w_hi = py_to_val(min_y);
        let w_lo = py_to_val(max_y);

        let mut outliers: Vec<f64> = scene.plotted_points.iter().map(|pt| py_to_val(pt.center_pt.y)).collect();
        outliers.sort_by(f64::total_cmp);
        ([w_lo, q1, median, q3, w_hi], outliers)
    };

    let (tukey_stats, tukey_outliers) = extract_box(WhiskerMethod::Tukey1_5Iqr);
    let (s10, _) = extract_box(WhiskerMethod::Percentile10To90);
    let (s05, _) = extract_box(WhiskerMethod::Percentile5To95);
    let (s025, _) = extract_box(WhiskerMethod::Percentile2_5To97_5);
    let (s01, _) = extract_box(WhiskerMethod::Percentile1To99);

    oracles.assert_case(
        case_id,
        &[
            ("tukey_stats", ActualValue::from(tukey_stats.as_slice())),
            ("tukey_outliers", ActualValue::from(tukey_outliers)),
            ("p10_90", ActualValue::from(vec![s10[0], s10[4]])),
            ("p05_95", ActualValue::from(vec![s05[0], s05[4]])),
            ("p025_975", ActualValue::from(vec![s025[0], s025[4]])),
            ("p01_99", ActualValue::from(vec![s01[0], s01[4]])),
        ],
    );
}

#[test]
fn boxplot_violin_and_raincloud_kde_profile_matches_r_density() {
    use curvebook_testkit::oracle::{ActualValue, CaseFile};

    let oracles = CaseFile::from_json_str(
        "crates/chart/tests/oracles/chart_distribution_and_volcano_oracles.json",
        include_str!("../oracles/chart_distribution_and_volcano_oracles.json"),
    )
    .expect("load chart distribution oracles");
    let case_id = "violin_and_raincloud_kde_profile_r_density";
    let case = oracles.case(case_id).expect("kde case");
    let kde_x = case.input_f64_vec(&oracles.file, "kde_x").expect("kde_x");
    let probe_indices: Vec<usize> = case
        .setting_value(&oracles.file, "probe_indices_0based")
        .expect("probe_indices_0based")
        .as_array()
        .expect("array")
        .iter()
        .map(|v| v.as_u64().expect("u64") as usize)
        .collect();

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, kde_x.len()).unwrap();
    col.data_sets[0].title = String::from("Bimodal");
    col.data_sets[0].cells = kde_x.iter().map(|&v| vec![Cell::number(v)]).collect();
    let mut doc = ProjectDocument::new("KdeOracle").unwrap();
    doc.add_data_sheet(DataSheet::new("col-kde-r", "KdeR", TableArchetype::Column(col)).unwrap()).unwrap();

    let cloud_fill = Rgba8::rgba(86, 180, 233, 180);
    let gdos = [
        (
            "violin",
            GraphicalDataObject::Violin {
                fill_color: cloud_fill,
                stroke_color: Rgba8::BLACK,
                clip_to_observed_range: true,
                show_median_and_quartiles: false,
                half_violin_with_points: false,
            },
        ),
        (
            "raincloud",
            GraphicalDataObject::Raincloud {
                fill_color: cloud_fill,
                stroke_color: Rgba8::BLACK,
                whiskers: WhiskerMethod::Tukey1_5Iqr,
                clip_to_observed_range: true,
                point_style: curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm,
                marker: None,
            },
        ),
    ];

    let mut sorted_kde = kde_x.clone();
    sorted_kde.sort_by(f64::total_cmp);
    let exact_kde = curvebook_stats::bootstrap::gaussian_kde_profile_sorted(&sorted_kde, 65, true, None).expect("KDE profile").points;
    let exact_max_d = exact_kde.iter().map(|&(_, d)| d).fold(0.0_f64, f64::max);
    assert!(exact_max_d > 0.0, "degenerate KDE density");
    let exact_probe_y: Vec<f64> = probe_indices.iter().map(|&idx| exact_kde[idx].0).collect();
    let exact_probe_norm: Vec<f64> = probe_indices.iter().map(|&idx| exact_kde[idx].1 / exact_max_d).collect();
    oracles
        .assert_case(case_id, &[("probe_y", ActualValue::from(exact_probe_y)), ("probe_norm_density", ActualValue::from(exact_probe_norm.clone()))]);

    let lo_x = sorted_kde[0];
    let hi_x = sorted_kde[sorted_kde.len() - 1];

    for (label, gdo) in gdos {
        // UnifiedV1 emits native CubicTo Bezier density contour; sample the flattened contour
        // across the 65-point KDE grid to verify rendered geometry tracks the KDE profile.
        let mut spec_uni = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
        spec_uni.series[0].gdo = gdo;
        spec_uni.series[0].y_error_bars = None;
        let sc_uni = compile_graph(&graph_of(spec_uni), &doc).expect("compile unified KDE");
        let (y_min, y_max) = sc_uni.resolved_y_domain.expect("y domain");
        let plot = sc_uni.plot_rect_pt;
        let val_to_py = |v: f64| plot.bottom() - ((v - y_min) / (y_max - y_min)) * plot.height;

        let path = sc_uni
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Path { path, fill: Some(f), clip: Some(_), .. }
                    if f.color == cloud_fill && path.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. })) =>
                {
                    Some(path)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{label}: expected UnifiedV1 CubicTo KDE contour"));

        let mut segs: Vec<(curvebook_chart::PointPt, curvebook_chart::PointPt)> = Vec::new();
        let mut start = curvebook_chart::PointPt::new(0.0, 0.0);
        let mut cur = start;
        for cmd in &path.commands {
            match *cmd {
                PathCmd::MoveTo(pt) => {
                    start = pt;
                    cur = pt;
                }
                PathCmd::LineTo(pt) => {
                    segs.push((cur, pt));
                    cur = pt;
                }
                PathCmd::QuadTo { control, to } => {
                    let mut prev = cur;
                    for s in 1..=32 {
                        let t = (s as f64) / 32.0;
                        let u = 1.0 - t;
                        let pt = curvebook_chart::PointPt::new(
                            u * u * cur.x + 2.0 * u * t * control.x + t * t * to.x,
                            u * u * cur.y + 2.0 * u * t * control.y + t * t * to.y,
                        );
                        segs.push((prev, pt));
                        prev = pt;
                    }
                    cur = to;
                }
                PathCmd::CubicTo { c1, c2, to } => {
                    let mut prev = cur;
                    for s in 1..=32 {
                        let t = (s as f64) / 32.0;
                        let u = 1.0 - t;
                        let pt = curvebook_chart::PointPt::new(
                            u * u * u * cur.x + 3.0 * u * u * t * c1.x + 3.0 * u * t * t * c2.x + t * t * t * to.x,
                            u * u * u * cur.y + 3.0 * u * u * t * c1.y + 3.0 * u * t * t * c2.y + t * t * t * to.y,
                        );
                        segs.push((prev, pt));
                        prev = pt;
                    }
                    cur = to;
                }
                PathCmd::Close => {
                    segs.push((cur, start));
                    cur = start;
                }
            }
        }

        let mut widths = Vec::with_capacity(65);
        for i in 0..65 {
            let y_val = lo_x + (hi_x - lo_x) * (i as f64) / 64.0;
            let py = val_to_py(y_val);
            let mut x_min = f64::INFINITY;
            let mut x_max = f64::NEG_INFINITY;
            for &(p0, p1) in &segs {
                let lo_y = p0.y.min(p1.y);
                let hi_y = p0.y.max(p1.y);
                if py >= lo_y - 1e-6 && py <= hi_y + 1e-6 {
                    if (p1.y - p0.y).abs() < 1e-12 {
                        x_min = x_min.min(p0.x.min(p1.x));
                        x_max = x_max.max(p0.x.max(p1.x));
                    } else {
                        let t = curvebook_math::SafeClamp::clamp_or_lo((py - p0.y) / (p1.y - p0.y), 0.0, 1.0);
                        let x = p0.x + t * (p1.x - p0.x);
                        x_min = x_min.min(x);
                        x_max = x_max.max(x);
                    }
                }
            }
            assert!(x_min.is_finite() && x_max.is_finite(), "{label}: scanline missed contour at index {i}");
            widths.push((x_max - x_min).abs());
        }
        let max_w = widths.iter().copied().fold(0.0_f64, f64::max);
        assert!(max_w > 1.0, "{label}: degenerate KDE width {max_w}");
        for (&idx, &expected_norm) in probe_indices.iter().zip(&exact_probe_norm) {
            let rendered_norm = widths[idx] / max_w;
            assert!(
                (rendered_norm - expected_norm).abs() < 0.01,
                "{label}: rendered CubicTo normalized width at idx {idx} ({rendered_norm:.5}) diverged from KDE ({expected_norm:.5})"
            );
        }
    }
}

#[test]
fn boxplot_tukey_1_5_iqr_fence_rule_on_type6_quartiles_exact() {
    // n = 5 sample [10, 20, 30, 40, 100]: Type-6 quartiles give Q1 = 15, median = 30, Q3 = 70
    // (whereas Tukey hinges give Q1 = 20, Q3 = 40 -> upper fence 70, flagging 100 as an outlier).
    // With Type-6 quartiles: IQR = 55, fences = [-67.5, 152.5], so 100 is inside the upper whisker (0 outliers).
    // Next, [0, 10, 20, 30, 40, 50, 200] (n = 7): Type-6 Q1 = 10, median = 30, Q3 = 50, IQR = 40,
    // upper fence = 50 + 60 = 110 -> upper whisker = 50 and 200 is an outlier!
    let check_case = |vals: &[f64], exp_q1: f64, exp_med: f64, exp_q3: f64, exp_wlo: f64, exp_whi: f64, exp_outs: &[f64]| {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, vals.len()).unwrap();
        col.data_sets[0].cells = vals.iter().map(|&v| vec![Cell::number(v)]).collect();
        let mut doc = ProjectDocument::new("BoxFenceExact").unwrap();
        doc.add_data_sheet(DataSheet::new("col-fence", "Fence", TableArchetype::Column(col)).unwrap()).unwrap();
        let mut spec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
        spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            fill_color: Rgba8::rgba(120, 170, 220, 200),
            stroke_color: Rgba8::BLACK,
            show_outliers: true,
            show_all_points: false,
        };
        spec.series[0].y_error_bars = None;
        let scene = compile_graph(&graph_of(spec), &doc).expect("compile fence box");
        let (y_min, y_max) = scene.resolved_y_domain.expect("y domain");
        let plot = scene.plot_rect_pt;
        let py_to_val = |py: f64| y_min + ((plot.bottom() - py) / plot.height) * (y_max - y_min);

        let (_, box_top_y, _, box_bot_y) = filled_bar_rects(&scene)[0];
        assert!((py_to_val(box_bot_y) - exp_q1).abs() < 1e-9, "Q1 mismatch");
        assert!((py_to_val(box_top_y) - exp_q3).abs() < 1e-9, "Q3 mismatch");
        let med_y = scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) }
                    if (st.width_pt - 1.75).abs() < 1e-6 && path.commands.len() == 2 =>
                {
                    if let (PathCmd::MoveTo(p0), PathCmd::LineTo(p1)) = (path.commands[0], path.commands[1])
                        && (p0.y - p1.y).abs() < 1e-6
                    {
                        Some(p0.y)
                    } else {
                        None
                    }
                }
                _ => None,
            })
            .expect("median line");
        assert!((py_to_val(med_y) - exp_med).abs() < 1e-9, "median mismatch");

        let stems = vertical_error_bar_stem_endpoints(&scene);
        let got_whi = stems.iter().map(|s| py_to_val(s.1)).fold(exp_q3, f64::max);
        let got_wlo = stems.iter().map(|s| py_to_val(s.2)).fold(exp_q1, f64::min);
        assert!((got_wlo - exp_wlo).abs() < 1e-9, "w_lo={got_wlo} != {exp_wlo}");
        assert!((got_whi - exp_whi).abs() < 1e-9, "w_hi={got_whi} != {exp_whi}");

        let mut outs: Vec<f64> = scene.plotted_points.iter().map(|pt| py_to_val(pt.center_pt.y)).collect();
        outs.sort_by(f64::total_cmp);
        assert_eq!(outs.len(), exp_outs.len(), "outlier count mismatch: {outs:?} vs {exp_outs:?}");
        for (a, b) in outs.iter().zip(exp_outs) {
            assert!((a - b).abs() < 1e-9, "outlier {a} != {b}");
        }
    };

    check_case(&[10.0, 20.0, 30.0, 40.0, 100.0], 15.0, 30.0, 70.0, 10.0, 100.0, &[]);
    check_case(&[0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 200.0], 10.0, 30.0, 50.0, 0.0, 50.0, &[200.0]);
}
