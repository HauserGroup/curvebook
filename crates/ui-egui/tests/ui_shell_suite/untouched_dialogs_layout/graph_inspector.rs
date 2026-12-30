//! Untouched-dialog invariance guards for CurveBook's Format Graph & Format Axes studio surface
//! (the 5-tab Trailing Studio Graph Inspector: `Data`, `Axes`, `Legends`, `Annotations`, `Canvas`).
//!
//! Visits every tab, axis target (`X`, `Y`, `Y2`), broken axis segment, series chip, and collapsible
//! disclosure (`Advanced`, `Figure Style`, `Why default`) across all graph kinds under both
//! `dot_comma` (`en`) and `comma_semicolon` (`de`) locales, verifying zero spec drift and zero
//! spurious undo entries.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::{NUMERIC_TEST_LOCALES, assert_zero_failures, check_json_identical, check_no_intent_error, make_guard_driver, set_app_locale};
use crate::prelude::*;
use curvebook_doc::{
    AdditionalTick, AspectMode, AxisSegment, AxisSpec, AxisThreshold, BreakOrnament, CartesianOrientation, CategoricalTickSource, ColorScale,
    CompactLetterDisplaySpec, ConnectingLineStyle, ErrorBarDirection, ErrorBarSpec, FigureStyleProfile, FramePreset, GraphAxisScale,
    GroupedArrangement, HeatmapColumnLabelAngle, HeatmapColumnLabelMode, HeatmapLabelSpec, HeatmapRowLabelMode, LegendMode, LegendSpec,
    LevelOrderKind, LevelOrderSpec, LineConnectionKind, LogitDomain, MultivariateGraphEncoding, MultivariatePlotMode, PairwiseDisplayMode,
    PartsOfWholeLayout, PartsOfWholeTable, RegressionOverlaySpec, ReplicateLineMode, SurvivalDisplayMetric, SurvivalTable, TickDirection,
    TickLabelFormat, WhiskerMethod,
};
use curvebook_palette::{ColorRamp, ColormapId, MarkerFillMode, MarkerShape, MarkerStyle};

fn seed_inspector_project() -> ProjectDocument {
    let mut doc = ProjectDocument::new("Untouched Graph Inspector").unwrap();

    // 1. XY with 2 series
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 5).unwrap();
    xy.x_title = String::from("Dose");
    xy.data_sets[0].title = String::from("Ctrl");
    xy.data_sets[1].title = String::from("Drug");
    for r in 0..5 {
        xy.x_cells[r][0] = Cell::number(if r == 0 { 0.0 } else { 10_f64.powi(r as i32 - 1) });
        for sc in 0..2 {
            xy.data_sets[0].cells[r][sc] = Cell::number(10.0 + (r as f64) * 5.0 + (sc as f64));
            xy.data_sets[1].cells[r][sc] = Cell::number(12.0 + (r as f64) * 9.0 + (sc as f64) * 1.5);
        }
    }
    doc.add_data_sheet(DataSheet::new("ds-xy", "XY Dose", TableArchetype::Xy(xy)).unwrap()).unwrap();

    // 2. Column
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    fill_col_values(&mut col.data_sets[0], "A", &[10.0, 11.2, 9.8, 10.6]);
    fill_col_values(&mut col.data_sets[1], "B", &[15.4, 16.8, 14.9, 17.2]);
    fill_col_values(&mut col.data_sets[2], "C", &[21.0, 22.5, 20.4, 23.1]);
    doc.add_data_sheet(DataSheet::new("ds-col", "Column", TableArchetype::Column(col)).unwrap()).unwrap();

    // 3. Grouped
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).unwrap();
    grp.row_titles = vec![String::from("T0"), String::from("T1")];
    grp.data_sets[0].title = String::from("WT");
    grp.data_sets[1].title = String::from("KO");
    for r in 0..2 {
        for (c, ds) in grp.data_sets.iter_mut().enumerate() {
            for (sc, cell) in ds.cells[r].iter_mut().enumerate() {
                *cell = Cell::number(8.0 + (r as f64) * 4.0 + (c as f64) * 6.0 + (sc as f64));
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("ds-grp", "Grouped", TableArchetype::Grouped(grp)).unwrap()).unwrap();

    // 4. Survival
    let mut surv = SurvivalTable::new(2, 4).unwrap();
    surv.cohorts[0].title = String::from("Arm 1");
    surv.cohorts[1].title = String::from("Arm 2");
    for (r, t) in [4.0, 10.0, 18.0, 26.0].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(1.0);
        surv.cohorts[1].cells[r][0] = Cell::number(if r % 2 == 0 { 1.0 } else { 0.0 });
    }
    doc.add_data_sheet(DataSheet::new("ds-surv", "Survival", TableArchetype::Survival(surv)).unwrap()).unwrap();

    // 5. PartsOfWhole
    let mut pow = PartsOfWholeTable::new(1, 3).unwrap();
    pow.slice_labels = vec![String::from("X"), String::from("Y"), String::from("Z")];
    pow.data_sets[0].title = String::from("Share");
    for (r, v) in [30.0, 50.0, 20.0].into_iter().enumerate() {
        pow.data_sets[0].cells[r][0] = Cell::number(v);
    }
    doc.add_data_sheet(DataSheet::new("ds-pow", "Parts", TableArchetype::PartsOfWhole(pow)).unwrap()).unwrap();

    // 6. MultipleVariables
    let mut mv = MultipleVariablesTable::new(4, 6).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].role = VariableRole::Categorical;
    mv.variables[1].title = String::from("Conc");
    mv.variables[1].role = VariableRole::Continuous;
    mv.variables[2].title = String::from("Response");
    mv.variables[2].role = VariableRole::Continuous;
    mv.variables[3].title = String::from("SizeVar");
    mv.variables[3].role = VariableRole::Continuous;
    for r in 0..6 {
        mv.variables[0].cells[r] = Cell::text(if r % 2 == 0 { "Ctrl" } else { "Tx" });
        mv.variables[1].cells[r] = Cell::number(1.0 + (r as f64) * 3.0);
        mv.variables[2].cells[r] = Cell::number(12.0 + (r as f64) * 5.5);
        mv.variables[3].cells[r] = Cell::number(4.0 + (r as f64) * 2.0);
    }
    doc.add_data_sheet(DataSheet::new("ds-mv", "MV", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    // Result sheet for regression overlay & CLD references
    let rs = make_result_sheet(
        "res-fit",
        "ds-xy",
        Some("Fit Result"),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
    )
    .unwrap();
    doc.add_result_sheet(rs).unwrap();
    let rs_pw = make_result_sheet("res-pw", "ds-col", Some("ANOVA"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    doc.add_result_sheet(rs_pw).unwrap();

    doc
}

fn broken_multi_segment_x_axis() -> AxisSpec {
    let mut ax = AxisSpec::linear("Concentration (broken log)");
    let seg0 = AxisSegment {
        min: Some(-0.25),
        max: Some(0.25),
        scale: GraphAxisScale::Linear,
        length_share: 0.22,
        major_tick_interval: Some(0.25),
        minor_ticks_per_interval: 1,
        ..AxisSegment::default()
    };
    let seg1 = AxisSegment {
        min: Some(0.5),
        max: Some(1000.0),
        scale: GraphAxisScale::Log10,
        length_share: 0.78,
        minor_ticks_per_interval: 4,
        auto_log_minor_ticks: false,
        ..AxisSegment::default()
    };
    ax.segments = vec![seg0, seg1];
    ax.gap_width_pt = 11.5;
    ax.break_ornament = BreakOrnament::DoubleSlash;
    ax.tick_direction = TickDirection::Both;
    ax.tick_format = TickLabelFormat::PowerOfTenSuperscript;
    ax.tick_angle_deg = 45.0;
    ax.stroke_width_pt = 1.35;
    ax.additional_ticks.push(AdditionalTick { value: 10.0, label: Some(String::from("EC50")), draw_gridline: true });
    ax.thresholds.push(AxisThreshold {
        value: 10.0,
        shade_to: Some(100.0),
        color: Rgba8::rgb(180, 40, 40),
        dash_style: LineDashStyle::Dashed,
        stroke_width_pt: 1.2,
        label: Some(String::from("EC50 Window")),
    });
    ax
}

fn broken_symlog_asinh_y_axis() -> AxisSpec {
    let mut ax = AxisSpec::linear("Normalized Response");
    let seg0 = AxisSegment {
        min: Some(-15.5),
        max: Some(35.25),
        scale: GraphAxisScale::Symlog10 { linthresh: 0.75 },
        length_share: 0.45,
        major_tick_interval: Some(10.0),
        minor_ticks_per_interval: 2,
        ..AxisSegment::default()
    };
    let seg1 = AxisSegment {
        min: Some(40.0),
        max: Some(250.0),
        scale: GraphAxisScale::Asinh { scale: 2.5 },
        length_share: 0.55,
        minor_ticks_per_interval: 3,
        ..AxisSegment::default()
    };
    ax.segments = vec![seg0, seg1];
    ax.gap_width_pt = 9.0;
    ax.tick_direction = TickDirection::Inside;
    ax.tick_format = TickLabelFormat::ScientificE;
    ax.stroke_width_pt = 1.25;
    ax.additional_ticks.push(AdditionalTick { value: 50.0, label: Some(String::from("Half-Max")), draw_gridline: true });
    ax.thresholds.push(AxisThreshold {
        value: 50.0,
        shade_to: None,
        color: Rgba8::rgb(30, 120, 70),
        dash_style: LineDashStyle::Dotted,
        stroke_width_pt: 1.0,
        label: Some(String::from("Half-Max")),
    });
    ax
}

fn visit_widget_if_present(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str) {
    if driver.frame_meta().find_by_widget_id(wid).is_none() && scroll_inspector_to(driver, wid).is_err() {
        return;
    }
    if let Some(entry) = driver.frame_meta().find_by_widget_id(wid)
        && entry.enabled
    {
        let _ = driver.click_widget_id(wid);
        driver.run_settled();
    }
}

/// Visit every tab (`Data`, `Axes`, `Legends`, `Annotations`, `Canvas`), axis target (`X`, `Y`, `Y2`),
/// series chip, broken-axis segment chip, and collapsible disclosure in the Graph Inspector without editing.
fn visit_all_graph_inspector_surfaces(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, gsid: &SheetId) {
    let (series_count, x_segs, y_segs, y2_segs, has_y2) = {
        let gs = driver.state().app.document().graph_sheet(gsid).unwrap();
        (
            gs.spec.series.len(),
            gs.spec.x_axis.segments.len(),
            gs.spec.y_axis.segments.len(),
            gs.spec.y2_axis.as_ref().map_or(0, |a| a.segments.len()),
            gs.spec.y2_axis.is_some(),
        )
    };

    // 1. Data tab: expand Advanced + Figure Style (and Why default if rendered), step through series chips.
    visit_widget_if_present(driver, "inspector.graph.tab.data");
    visit_widget_if_present(driver, "inspector.graph.data.advanced_toggle");
    visit_widget_if_present(driver, "inspector.graph.figure_style.toggle");
    if has_widget(driver, "inspector.graph.why_default_toggle") {
        visit_widget_if_present(driver, "inspector.graph.why_default_toggle");
    }
    if series_count > 1 {
        for s_idx in 0..series_count.min(3) {
            visit_widget_if_present(driver, &format!("inspector.graph.series.{s_idx}"));
        }
        visit_widget_if_present(driver, "inspector.graph.series.all");
        visit_widget_if_present(driver, "inspector.graph.series.0");
    }

    // 2. Axes tab: expand Advanced, visit X, Y, Y2 (and broken segments when multi-segment).
    visit_widget_if_present(driver, "inspector.graph.tab.axes");
    visit_widget_if_present(driver, "inspector.graph.axes.advanced_toggle");
    let axis_targets: &[(&str, usize)] = if has_y2 {
        &[("inspector.graph.axes.target.X", x_segs), ("inspector.graph.axes.target.Y", y_segs), ("inspector.graph.axes.target.Y2", y2_segs)]
    } else {
        &[("inspector.graph.axes.target.X", x_segs), ("inspector.graph.axes.target.Y", y_segs)]
    };
    for &(ax_wid, seg_count) in axis_targets {
        visit_widget_if_present(driver, ax_wid);
        if seg_count > 1 {
            for seg in 0..seg_count {
                visit_widget_if_present(driver, &format!("inspector.graph.axes.seg.{seg}"));
            }
        }
    }

    // 3. Legends tab
    visit_widget_if_present(driver, "inspector.graph.tab.legends");

    // 4. Annotations tab + Advanced disclosure
    visit_widget_if_present(driver, "inspector.graph.tab.annotations");
    visit_widget_if_present(driver, "inspector.graph.annotations.advanced_toggle");

    // 5. Canvas tab
    visit_widget_if_present(driver, "inspector.graph.tab.canvas");
}

type GraphCaseBuilder = Box<dyn Fn(&mut GraphSheet)>;

fn run_graph_inspector_cases(suite: &str, cases: Vec<(&str, &str, bool, GraphCaseBuilder)>) {
    let base_doc = seed_inspector_project();
    let mut failures = Vec::new();
    for (idx, (case_name, src_id, test_both_locales, mutate)) in cases.iter().enumerate() {
        let locales: &[&str] = if *test_both_locales { &NUMERIC_TEST_LOCALES } else { &["en"] };
        for &locale in locales {
            let mut doc = base_doc.clone();
            let src_sid = SheetId::new(*src_id);
            let gid = format!("g-insp-{suite}-{idx}-{locale}");
            let mut gs = GraphSheet::new_uninitialized_for_data(&gid, doc.data_sheet(&src_sid).unwrap()).unwrap();
            gs.initialized = true;
            mutate(&mut gs);
            let gsid = gs.id.clone();
            doc.add_graph_sheet(gs).unwrap();
            doc.active_sheet_id = Some(gsid.clone());

            let before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
            let mut app = UiApp::from_session(Session::from_document(doc));
            set_app_locale(&mut app, locale);
            let undo_before = app.session().undo_depth();

            let mut driver = make_guard_driver(app);
            driver.run_settled();
            if let Err(e) = open_graph_inspector_driver(&mut driver, &gsid, "data") {
                failures.push(format!("GraphInspector[{case_name}][{locale}] open: {e}"));
                continue;
            }
            driver.run_settled();

            visit_all_graph_inspector_surfaces(&mut driver, &gsid);

            let lbl = format!("GraphInspector [{case_name}][{locale}]");
            if let Err(e) = check_no_intent_error(&driver, &lbl) {
                failures.push(e);
            }
            let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
            if let Err(e) = check_json_identical(&lbl, &before, &after) {
                failures.push(e);
            }
            let undo_after = driver.state().app.session().undo_depth();
            if undo_after != undo_before {
                failures.push(format!("{lbl}: undo_depth grew from {undo_before} to {undo_after} while only browsing tabs"));
            }
        }
    }

    assert_zero_failures(suite, &failures);
}

#[test]
fn graph_inspector_format_graph_and_axes_standard_kinds_preserve_spec() {
    let cases: Vec<(&str, &str, bool, GraphCaseBuilder)> = vec![
        (
            "xy_broken_axes_y2_figure_style_legend",
            "ds-xy",
            true,
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Xy;
                gs.spec.frame_preset = FramePreset::DualYSecondaryRight;
                gs.spec.aspect_mode = AspectMode::Auto;
                gs.spec.x_axis = broken_multi_segment_x_axis();
                gs.spec.y_axis = broken_symlog_asinh_y_axis();
                let mut y2 = AxisSpec::linear("Secondary Y2");
                y2.segments[0].scale = GraphAxisScale::Log2;
                y2.segments[0].min = Some(1.0);
                y2.segments[0].max = Some(64.0);
                gs.spec.y2_axis = Some(y2);
                gs.spec.series[0].legend_label = Some(String::from("Vehicle Control"));
                gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
                    marker: Some(MarkerStyle {
                        shape: MarkerShape::Diamond,
                        size_pt: 7.25,
                        fill_color: Rgba8::rgb(210, 60, 40),
                        stroke_color: Rgba8::BLACK,
                        stroke_width_pt: 1.35,
                        fill_mode: MarkerFillMode::Open,
                    }),
                    line: Some(ConnectingLineStyle {
                        kind: LineConnectionKind::PointToPoint,
                        color: Rgba8::rgb(210, 60, 40),
                        stroke_width_pt: 1.85,
                        dash_style: LineDashStyle::Dashed,
                    }),
                    area_fill: None,
                    replicate_lines: ReplicateLineMode::IndividualReplicateTrajectories,
                };
                gs.spec.series[0].y_error_bars = Some(ErrorBarSpec {
                    metric: ErrorBarMetric::Sem,
                    direction: ErrorBarDirection::Both,
                    stroke_width_pt: Some(1.3),
                    cap_width_pt: Some(4.0),
                    ..ErrorBarSpec::default()
                });
                gs.spec.series[1].bind_to_right_y2 = true;
                gs.spec.series[1].offset.x_data = 0.15;
                gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
                    result_sheet_id: SheetId::new("res-fit"),
                    sample_segments: 512,
                    show_confidence_band: true,
                    show_prediction_band: true,
                    shaded_ribbon: true,
                });
                gs.spec.legend = LegendSpec {
                    visible: true,
                    position_pt: Some((215.5, 34.25)),
                    bordered: true,
                    mode: LegendMode::LegendOnly,
                    reverse_order: true,
                };
                gs.spec.figure_style.profile = FigureStyleProfile::UnifiedV1;
                gs.spec.figure_style.type_roles.tick_pt = Some(9.5);
                gs.spec.figure_style.type_roles.axis_title_pt = Some(11.5);
                gs.spec.paper_fill = Some(Rgba8::rgb(250, 248, 242));
                gs.spec.hide_excluded_points = false;
            }),
        ),
        (
            "column_horizontal_violin_cld_specialized_scales",
            "ds-col",
            true,
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Column;
                gs.spec.orientation = CartesianOrientation::Horizontal;
                gs.spec.x_axis.tick_format = TickLabelFormat::Categorical(CategoricalTickSource::ColumnTitles);
                gs.spec.y_axis.segments[0].scale = GraphAxisScale::Logit(LogitDomain::Percent);
                gs.spec.series[0].gdo = GraphicalDataObject::Violin {
                    fill_color: Rgba8::rgb(90, 150, 210),
                    stroke_color: Rgba8::BLACK,
                    clip_to_observed_range: true,
                    show_median_and_quartiles: true,
                    half_violin_with_points: true,
                };
                gs.spec.series[1].gdo = GraphicalDataObject::BoxAndWhisker {
                    whiskers: WhiskerMethod::Tukey1_5Iqr,
                    fill_color: Rgba8::rgb(220, 140, 70),
                    stroke_color: Rgba8::BLACK,
                    show_outliers: true,
                    show_all_points: true,
                };
                gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
                gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new("res-pw"));
            }),
        ),
        (
            "grouped_separated_and_survival_and_parts",
            "ds-grp",
            false,
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Grouped;
                gs.spec.grouped_arrangement = GroupedArrangement::Separated;
                gs.spec.y_axis.segments[0].scale = GraphAxisScale::Probit;
            }),
        ),
        (
            "survival_custom",
            "ds-surv",
            false,
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Survival;
                for s in &mut gs.spec.series {
                    s.gdo = GraphicalDataObject::KaplanMeierStep {
                        line_color: Rgba8::rgb(50, 110, 170),
                        stroke_width_pt: 2.0,
                        show_censored_ticks: true,
                        show_greenwood_ci: true,
                        ci_dashed: true,
                        display_metric: SurvivalDisplayMetric::FractionSurvival,
                        staircase: false,
                        error_display: Some(ErrorBarMetric::ConfidenceInterval95),
                    };
                }
            }),
        ),
        (
            "parts_donut",
            "ds-pow",
            false,
            Box::new(|gs| {
                gs.spec.kind = GraphKind::PartsOfWhole;
                gs.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true };
            }),
        ),
    ];
    run_graph_inspector_cases("graph_inspector_standard_kinds", cases);
}

#[test]
fn graph_inspector_format_graph_and_axes_mv_and_diagnostic_kinds_preserve_spec() {
    let cases: Vec<(&str, &str, bool, GraphCaseBuilder)> = vec![
        (
            "mv_continuous_colormap_clamped",
            "ds-mv",
            true,
            Box::new(|gs| {
                gs.spec.kind = GraphKind::MultipleVariables;
                gs.spec.multivariate = Some(MultivariateGraphEncoding {
                    plot_mode: MultivariatePlotMode::BubbleScatter,
                    x_column: 1,
                    y_column: 2,
                    color: ColorChannelMapping::Continuous {
                        column: 3,
                        ramp: ColorRamp::Named { id: ColormapId::Viridis, reversed: true },
                        domain_clamp: Some((2.5, 18.75)),
                        scale: ColorScale::Symlog10 { linthresh: 0.5 },
                        color_bins: Some(5),
                        lowclip: Some(Rgba8::rgb(20, 20, 40)),
                        highclip: Some(Rgba8::rgb(250, 240, 120)),
                        nan_color: None,
                        center: Some(10.25),
                    },
                    size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 3.5, max_radius_pt: 14.5 },
                    label_column: None,
                    x_level_order_override: Some(LevelOrderSpec { order: LevelOrderKind::Alphabetical, reversed: true }),
                    show_convex_hulls: true,
                    show_confidence_ellipses: true,
                });
            }),
        ),
        (
            "diag_heatmap_clamped_angled",
            "ds-mv",
            true,
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
                gs.spec.multivariate = Some(MultivariateGraphEncoding {
                    plot_mode: MultivariatePlotMode::BubbleScatter,
                    x_column: 0,
                    y_column: 1,
                    color: ColorChannelMapping::Continuous {
                        column: 0,
                        ramp: ColorRamp::Named { id: ColormapId::DivergingBlueRed, reversed: true },
                        domain_clamp: Some((-3.25, 12.75)),
                        scale: ColorScale::Symlog10 { linthresh: 0.4 },
                        color_bins: Some(9),
                        lowclip: None,
                        highclip: None,
                        nan_color: None,
                        center: Some(2.5),
                    },
                    size: SizeChannelMapping::Constant { radius_pt: 5.0 },
                    label_column: None,
                    x_level_order_override: None,
                    show_convex_hulls: false,
                    show_confidence_ellipses: false,
                });
                gs.spec.heatmap_labels = HeatmapLabelSpec {
                    row_labels: HeatmapRowLabelMode::RowNumbers,
                    column_labels: HeatmapColumnLabelMode::ColumnLetters,
                    column_angle: HeatmapColumnLabelAngle::Angled45,
                    annotate_cells: true,
                    cell_gap_pt: 2.5,
                };
            }),
        ),
        (
            "diag_volcano_custom_cutoffs",
            "ds-xy",
            true,
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
                gs.spec.volcano.p_threshold = Some(0.015);
                gs.spec.volcano.fc_upper = Some(1.75);
                gs.spec.volcano.fc_lower = Some(-1.25);
                gs.spec.volcano.top_n_labels = 12;
                gs.spec.volcano.ns_alpha = 0.25;
            }),
        ),
        (
            "diag_forest_and_estimation",
            "ds-col",
            false,
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
                gs.spec.forest_ratio_scale = Some(true);
                gs.spec.forest_show_pooled_diamond = false;
                gs.spec.y_axis.segments[0].scale = GraphAxisScale::Reciprocal;
            }),
        ),
    ];
    run_graph_inspector_cases("graph_inspector_mv_and_diagnostic_kinds", cases);
}

#[test]
fn graph_inspector_minor_ticks_focus_blur_preserves_log10_and_large_values() {
    let base_doc = seed_inspector_project();
    let mut failures = Vec::new();

    for (case_name, scale, saved_minor, saved_auto_log, expected_display) in [
        ("log10_auto_zero", GraphAxisScale::Log10, 0_u8, true, "8"),
        ("linear_above_10", GraphAxisScale::Linear, 12_u8, true, "12"),
        ("linear_normal_2", GraphAxisScale::Linear, 2_u8, true, "2"),
    ] {
        let mut doc = base_doc.clone();
        let gid = format!("g-minor-{case_name}");
        let mut gs = GraphSheet::new_uninitialized_for_data(&gid, doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.y_axis.segments[0].scale = scale;
        gs.spec.y_axis.segments[0].minor_ticks_per_interval = saved_minor;
        gs.spec.y_axis.segments[0].auto_log_minor_ticks = saved_auto_log;
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());

        let before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
        let app = UiApp::from_session(Session::from_document(doc));
        let undo_before = app.session().undo_depth();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "axes").unwrap();
        driver.run_settled();
        visit_widget_if_present(&mut driver, "inspector.graph.axes.target.Y");
        visit_widget_if_present(&mut driver, "inspector.graph.axes.advanced_toggle");

        scroll_inspector_to(&mut driver, "inspector.graph.axes.minor_ticks_per_interval").unwrap();
        let shown = driver
            .frame_meta()
            .find_by_widget_id("inspector.graph.axes.minor_ticks_per_interval")
            .and_then(|e| e.value.as_ref())
            .and_then(Value::as_str)
            .map(str::to_owned);
        if shown.as_deref() != Some(expected_display) {
            failures.push(format!("{case_name}: expected minor_ticks display `{expected_display}`, got `{shown:?}`"));
        }

        // Focus without typing, then blur onto Axis Title without typing.
        driver.click_widget_id("inspector.graph.axes.minor_ticks_per_interval").unwrap();
        driver.run_settled();
        scroll_inspector_to(&mut driver, "inspector.graph.axes.title").unwrap();
        driver.click_widget_id("inspector.graph.axes.title").unwrap();
        driver.run_settled();

        let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
        if let Err(e) = check_json_identical(case_name, &before, &after) {
            failures.push(e);
        }
        let undo_after = driver.state().app.session().undo_depth();
        if undo_after != undo_before {
            failures.push(format!("{case_name}: undo_depth grew {undo_before} -> {undo_after} on unedited focus+blur"));
        }
    }

    assert_zero_failures("graph_inspector_minor_ticks_focus_blur", &failures);
}

#[test]
fn graph_inspector_out_of_range_symlog_asinh_and_mv_radii_preserve_display_and_spec() {
    let base_doc = seed_inspector_project();
    let mut failures = Vec::new();

    // 1. Axis Symlog10 (1e-5 < 0.001) and Asinh (1e-5 < 0.001)
    for (case_name, scale, wid, expected) in [
        ("symlog_1e_5", GraphAxisScale::Symlog10 { linthresh: 1e-5 }, "inspector.graph.scale.symlog_linthresh", 1e-5_f64),
        ("asinh_1e_5", GraphAxisScale::Asinh { scale: 1e-5 }, "inspector.graph.scale.asinh_scale", 1e-5_f64),
    ] {
        let mut doc = base_doc.clone();
        let gid = format!("g-scale-{case_name}");
        let mut gs = GraphSheet::new_uninitialized_for_data(&gid, doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.y_axis.segments[0].scale = scale;
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());

        let before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
        let app = UiApp::from_session(Session::from_document(doc));
        let undo_before = app.session().undo_depth();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "axes").unwrap();
        driver.run_settled();
        visit_widget_if_present(&mut driver, "inspector.graph.axes.target.Y");
        visit_widget_if_present(&mut driver, "inspector.graph.axes.advanced_toggle");

        scroll_inspector_to(&mut driver, wid).unwrap();
        let shown = driver.frame_meta().find_by_widget_id(wid).and_then(|e| e.value.as_ref()).and_then(|v| v.get("value")).and_then(Value::as_f64);
        if shown.is_none_or(|v| (v - expected).abs() > 1e-12) {
            failures.push(format!("{case_name}: `{wid}` displayed `{shown:?}`, expected `{expected}`"));
        }
        // Focus & blur without typing
        driver.click_widget_id(wid).unwrap();
        driver.run_settled();
        scroll_inspector_to(&mut driver, "inspector.graph.axes.title").unwrap();
        driver.click_widget_id("inspector.graph.axes.title").unwrap();
        driver.run_settled();

        let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
        if let Err(e) = check_json_identical(case_name, &before, &after) {
            failures.push(e);
        }
        if driver.state().app.session().undo_depth() != undo_before {
            failures.push(format!("{case_name}: undo_depth grew on unedited focus+blur"));
        }
    }

    // 2. MV Bubble radii (< 1.0 pt and > 36.0 pt)
    {
        let mut doc = base_doc;
        let mut gs = GraphSheet::new_uninitialized_for_data("g-mv-rad", doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::MultipleVariables;
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 1,
            y_column: 2,
            color: ColorChannelMapping::Constant(Rgba8::rgb(40, 90, 160)),
            size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 0.5, max_radius_pt: 48.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());

        let before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
        let app = UiApp::from_session(Session::from_document(doc));
        let undo_before = app.session().undo_depth();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "data").unwrap();
        driver.run_settled();
        visit_widget_if_present(&mut driver, "inspector.graph.data.advanced_toggle");

        for (wid, expected) in [("inspector.graph.mv.min_radius", 0.5_f64), ("inspector.graph.mv.max_radius", 48.0_f64)] {
            scroll_inspector_to(&mut driver, wid).unwrap();
            let shown =
                driver.frame_meta().find_by_widget_id(wid).and_then(|e| e.value.as_ref()).and_then(|v| v.get("value")).and_then(Value::as_f64);
            if shown.is_none_or(|v| (v - expected).abs() > 1e-6) {
                failures.push(format!("mv_radii: `{wid}` displayed `{shown:?}`, expected `{expected}`"));
            }
            driver.click_widget_id(wid).unwrap();
            driver.run_settled();
            scroll_inspector_to(&mut driver, "inspector.graph.tab.data").unwrap();
            driver.click_widget_id("inspector.graph.tab.data").unwrap();
            driver.run_settled();
        }

        let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
        if let Err(e) = check_json_identical("mv_radii", &before, &after) {
            failures.push(e);
        }
        if driver.state().app.session().undo_depth() != undo_before {
            failures.push(String::from("mv_radii: undo_depth grew on unedited focus+blur"));
        }
    }

    assert_zero_failures("graph_inspector_out_of_range_display", &failures);
}

#[test]
fn graph_inspector_toggle_away_and_back_retains_saved_parameters() {
    let base_doc = seed_inspector_project();
    let mut failures = Vec::new();

    // 1. Axis Symlog10 & Asinh toggle away -> back retains parameter
    for (case_name, initial_scale, opt_wid) in [
        ("axis_symlog", GraphAxisScale::Symlog10 { linthresh: 0.25 }, "inspector.graph.scale.Symlog10"),
        ("axis_asinh", GraphAxisScale::Asinh { scale: 2.5 }, "inspector.graph.scale.Asinh"),
    ] {
        let mut doc = base_doc.clone();
        let gid = format!("g-tog-{case_name}");
        let mut gs = GraphSheet::new_uninitialized_for_data(&gid, doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.y_axis.segments[0].scale = initial_scale;
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());

        let app = UiApp::from_session(Session::from_document(doc));
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "axes").unwrap();
        driver.run_settled();
        visit_widget_if_present(&mut driver, "inspector.graph.axes.target.Y");
        visit_widget_if_present(&mut driver, "inspector.graph.axes.advanced_toggle");

        scroll_inspector_to(&mut driver, "inspector.graph.scale.Linear").unwrap();
        driver.click_widget_id("inspector.graph.scale.Linear").unwrap();
        driver.run_settled();
        scroll_inspector_to(&mut driver, "inspector.graph.axes.specialized_scale").unwrap();
        driver.click_widget_id("inspector.graph.axes.specialized_scale").unwrap();
        driver.run_settled();
        driver.click_widget_id(opt_wid).unwrap();
        driver.run_settled();

        let after_scale = driver.state().app.document().graph_sheet(&gsid).unwrap().spec.y_axis.segments[0].scale;
        if after_scale != initial_scale {
            failures.push(format!("{case_name}: expected `{initial_scale:?}` after toggle-back, got `{after_scale:?}`"));
        }
    }

    // 2. Heatmap continuous colormap: Symlog10 linthresh, clip_caps, nan_color, diverging center
    {
        let mut doc = base_doc.clone();
        let mut gs = GraphSheet::new_uninitialized_for_data("g-hm-tog", doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
        let custom_low = Rgba8::rgb(12, 34, 56);
        let custom_high = Rgba8::rgb(210, 45, 30);
        let custom_nan = Rgba8::rgb(123, 124, 125);
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 0,
            y_column: 1,
            color: ColorChannelMapping::Continuous {
                column: 0,
                ramp: ColorRamp::Named { id: ColormapId::DivergingBlueRed, reversed: false },
                domain_clamp: None,
                scale: ColorScale::Symlog10 { linthresh: 0.4 },
                color_bins: None,
                lowclip: Some(custom_low),
                highclip: Some(custom_high),
                nan_color: Some(custom_nan),
                center: Some(2.5),
            },
            size: SizeChannelMapping::Constant { radius_pt: 5.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());

        let app = UiApp::from_session(Session::from_document(doc));
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "data").unwrap();
        driver.run_settled();
        visit_widget_if_present(&mut driver, "inspector.graph.data.advanced_toggle");

        // Toggle ColorScale Symlog10 -> Linear -> Symlog10
        scroll_inspector_to(&mut driver, "inspector.graph.colormap.scale.linear").unwrap();
        driver.click_widget_id("inspector.graph.colormap.scale.linear").unwrap();
        driver.run_settled();
        scroll_inspector_to(&mut driver, "inspector.graph.colormap.scale.symlog10").unwrap();
        driver.click_widget_id("inspector.graph.colormap.scale.symlog10").unwrap();
        driver.run_settled();

        // Toggle clip_caps off -> on
        for _ in 0..2 {
            scroll_inspector_to(&mut driver, "inspector.graph.colormap.clip_caps").unwrap();
            driver.click_widget_id("inspector.graph.colormap.clip_caps").unwrap();
            driver.run_settled();
        }
        // Toggle nan_color off -> on
        for _ in 0..2 {
            scroll_inspector_to(&mut driver, "inspector.graph.colormap.nan_color").unwrap();
            driver.click_widget_id("inspector.graph.colormap.nan_color").unwrap();
            driver.run_settled();
        }
        // Toggle diverging center off -> on
        for _ in 0..2 {
            scroll_inspector_to(&mut driver, "inspector.graph.colormap.center_enabled").unwrap();
            driver.click_widget_id("inspector.graph.colormap.center_enabled").unwrap();
            driver.run_settled();
        }

        let after_color = driver.state().app.document().graph_sheet(&gsid).unwrap().spec.multivariate.as_ref().unwrap().color.clone();
        if let ColorChannelMapping::Continuous { scale, lowclip, highclip, nan_color, center, .. } = after_color {
            if scale != (ColorScale::Symlog10 { linthresh: 0.4 }) {
                failures.push(format!("colormap scale: expected Symlog10(0.4), got {scale:?}"));
            }
            if (lowclip, highclip) != (Some(custom_low), Some(custom_high)) {
                failures.push(format!("colormap clips: expected ({custom_low:?}, {custom_high:?}), got ({lowclip:?}, {highclip:?})"));
            }
            if nan_color != Some(custom_nan) {
                failures.push(format!("colormap nan_color: expected {custom_nan:?}, got {nan_color:?}"));
            }
            if center != Some(2.5) {
                failures.push(format!("colormap center: expected Some(2.5), got {center:?}"));
            }
        } else {
            failures.push(format!("colormap: unexpected color mapping {after_color:?}"));
        }
    }

    // 3. Volcano fc_none toggle on -> off retains custom fc_lower / fc_upper
    {
        let mut doc = base_doc;
        let mut gs = GraphSheet::new_uninitialized_for_data("g-volc-tog", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
        gs.spec.volcano.fc_lower = Some(-1.25);
        gs.spec.volcano.fc_upper = Some(1.75);
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());

        let app = UiApp::from_session(Session::from_document(doc));
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "data").unwrap();
        driver.run_settled();

        for _ in 0..2 {
            scroll_inspector_to(&mut driver, "inspector.graph.volcano_fc_none").unwrap();
            driver.click_widget_id("inspector.graph.volcano_fc_none").unwrap();
            driver.run_settled();
        }
        let v = &driver.state().app.document().graph_sheet(&gsid).unwrap().spec.volcano;
        if (v.fc_lower, v.fc_upper) != (Some(-1.25), Some(1.75)) {
            failures.push(format!("volcano fc_none toggle-back: expected (-1.25, 1.75), got ({:?}, {:?})", v.fc_lower, v.fc_upper));
        }
    }

    assert_zero_failures("graph_inspector_toggle_away_and_back", &failures);
}

#[test]
fn graph_inspector_round2_mv_radius_oor_bar_overlay_and_gating() {
    let base_doc = seed_inspector_project();
    let mut failures = Vec::new();

    // 1. MV constant_radius preserves out-of-range (< 1.0 and > 24.0 pt) on display & focus+blur
    for (case_name, radius_pt) in [("const_r_small", 0.5_f64), ("const_r_large", 32.0_f64)] {
        let mut doc = base_doc.clone();
        let mut gs = GraphSheet::new_uninitialized_for_data(format!("g-{case_name}"), doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::MultipleVariables;
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 1,
            y_column: 2,
            color: ColorChannelMapping::Constant(Rgba8::rgb(40, 90, 160)),
            size: SizeChannelMapping::Constant { radius_pt },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());

        let before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
        let app = UiApp::from_session(Session::from_document(doc));
        let undo_before = app.session().undo_depth();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "data").unwrap();
        driver.run_settled();
        visit_widget_if_present(&mut driver, "inspector.graph.data.advanced_toggle");

        let wid = "inspector.graph.mv.constant_radius";
        scroll_inspector_to(&mut driver, wid).unwrap();
        let shown = driver.frame_meta().find_by_widget_id(wid).and_then(|e| e.value.as_ref()).and_then(|v| v.get("value")).and_then(Value::as_f64);
        if shown.is_none_or(|v| (v - radius_pt).abs() > 1e-6) {
            failures.push(format!("{case_name}: `{wid}` displayed `{shown:?}`, expected `{radius_pt}`"));
        }
        driver.click_widget_id(wid).unwrap();
        driver.run_settled();
        scroll_inspector_to(&mut driver, "inspector.graph.tab.data").unwrap();
        driver.click_widget_id("inspector.graph.tab.data").unwrap();
        driver.run_settled();

        let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
        if let Err(e) = check_json_identical(case_name, &before, &after) {
            failures.push(e);
        }
        if driver.state().app.session().undo_depth() != undo_before {
            failures.push(format!("{case_name}: undo_depth grew on unedited focus+blur"));
        }
    }

    // 2. MV oor_omit -> oor_clamp restores earlier domain_clamp bounds
    {
        let mut doc = base_doc.clone();
        let mut gs = GraphSheet::new_uninitialized_for_data("g-mv-oor", doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::MultipleVariables;
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 1,
            y_column: 2,
            color: ColorChannelMapping::continuous(3, ColorRamp::default(), Some((2.5, 18.75))),
            size: SizeChannelMapping::Constant { radius_pt: 5.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());

        let app = UiApp::from_session(Session::from_document(doc));
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "data").unwrap();
        driver.run_settled();
        visit_widget_if_present(&mut driver, "inspector.graph.data.advanced_toggle");

        scroll_inspector_to(&mut driver, "inspector.graph.mv.oor_omit").unwrap();
        driver.click_widget_id("inspector.graph.mv.oor_omit").unwrap();
        driver.run_settled();
        scroll_inspector_to(&mut driver, "inspector.graph.mv.oor_clamp").unwrap();
        driver.click_widget_id("inspector.graph.mv.oor_clamp").unwrap();
        driver.run_settled();

        let color = &driver.state().app.document().graph_sheet(&gsid).unwrap().spec.multivariate.as_ref().unwrap().color;
        if !matches!(color, ColorChannelMapping::Continuous { domain_clamp: Some((lo, hi)), .. } if (*lo - 2.5).abs() < 1e-6 && (*hi - 18.75).abs() < 1e-6)
        {
            failures.push(format!("MV oor_omit -> oor_clamp lost domain_clamp (2.5, 18.75), got {color:?}"));
        }
    }

    // 3. bar_width_auto toggle ON -> OFF restores saved custom bar width
    {
        let mut doc = base_doc.clone();
        let mut gs = GraphSheet::new_uninitialized_for_data("g-bar-w", doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::Column;
        gs.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
            summary: curvebook_doc::SummaryMeasure::Mean,
            fill_color: Rgba8::rgb(80, 120, 180),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: None,
        };
        gs.spec.series[0].bar_width_override_pt = Some(14.0);
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());

        let app = UiApp::from_session(Session::from_document(doc));
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "data").unwrap();
        driver.run_settled();

        for _ in 0..2 {
            scroll_inspector_to(&mut driver, "inspector.graph.bar_width_auto").unwrap();
            driver.click_widget_id("inspector.graph.bar_width_auto").unwrap();
            driver.run_settled();
        }
        let after_w = driver.state().app.document().graph_sheet(&gsid).unwrap().spec.series[0].bar_width_override_pt;
        if after_w != Some(14.0) {
            failures.push(format!("bar_width_auto toggle-back lost 14.0 pt, got {after_w:?}"));
        }
    }

    // 4. hide_fitted_curve toggle OFF -> ON restores exact RegressionOverlaySpec (result_sheet_id + bands + ribbon)
    {
        let mut doc = base_doc.clone();
        if let Some(rs) = doc.result_sheets.iter_mut().find(|r| r.id == SheetId::new("res-fit")) {
            rs.status = curvebook_doc::ResultStatus::Dirty;
        }
        let mut rs2 = make_result_sheet(
            "res-fit-2",
            "ds-xy",
            Some("Fit Result 2"),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        )
        .unwrap();
        rs2.status = curvebook_doc::ResultStatus::Dirty;
        doc.add_result_sheet(rs2).unwrap();
        let mut gs = GraphSheet::new_uninitialized_for_data("g-fit-ov", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::Xy;
        let saved_ov = RegressionOverlaySpec {
            result_sheet_id: SheetId::new("res-fit"),
            sample_segments: 256,
            show_confidence_band: true,
            show_prediction_band: true,
            shaded_ribbon: true,
        };
        gs.spec.series[0].regression_overlay = Some(saved_ov.clone());
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());

        let app = UiApp::from_session(Session::from_document(doc));
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "data").unwrap();
        driver.run_settled();

        for _ in 0..2 {
            scroll_inspector_to(&mut driver, "inspector.graph.hide_fitted_curve").unwrap();
            driver.click_widget_id("inspector.graph.hide_fitted_curve").unwrap();
            driver.run_settled();
        }
        let after_ov = driver.state().app.document().graph_sheet(&gsid).unwrap().spec.series[0].regression_overlay.as_ref();
        if after_ov
            .is_none_or(|o| o.result_sheet_id != saved_ov.result_sheet_id || !o.show_confidence_band || !o.show_prediction_band || !o.shaded_ribbon)
        {
            failures.push(format!("hide_fitted_curve toggle-back lost overlay flags: got {after_ov:?}"));
        }
    }

    // 5. #51 #8 gating: PartsOfWhole Axes tab, Box/Violin Error Bars, MV CategoricalSummary hulls/ellipses
    {
        // 5a. PartsOfWhole Axes tab must not render enabled Cartesian axis controls
        let mut doc = base_doc.clone();
        let mut gs = GraphSheet::new_uninitialized_for_data("g-pow-ax", doc.data_sheet(&SheetId::new("ds-pow")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::PartsOfWhole;
        gs.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true };
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());
        let app = UiApp::from_session(Session::from_document(doc));
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "axes").unwrap();
        driver.run_settled();
        if driver.frame_meta().find_by_widget_id("inspector.graph.scale.Linear").is_some_and(|e| e.enabled) {
            failures.push(String::from("PartsOfWhole Axes tab must not render enabled Cartesian scale controls"));
        }

        // 5b. Violin series must disable Error Bars with reason
        let mut doc = base_doc.clone();
        let mut gs = GraphSheet::new_uninitialized_for_data("g-vio-eb", doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::Column;
        for s in &mut gs.spec.series {
            s.gdo = GraphicalDataObject::Violin {
                fill_color: Rgba8::rgb(90, 150, 210),
                stroke_color: Rgba8::BLACK,
                clip_to_observed_range: true,
                show_median_and_quartiles: true,
                half_violin_with_points: false,
            };
        }
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());
        let app = UiApp::from_session(Session::from_document(doc));
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "data").unwrap();
        driver.run_settled();
        if scroll_inspector_to(&mut driver, "inspector.graph.eb_metric").is_ok() {
            let eb = driver.frame_meta().find_by_widget_id("inspector.graph.eb_metric").cloned();
            if eb.as_ref().is_some_and(|e| e.enabled || e.disabled_reason.as_deref().is_none_or(str::is_empty)) {
                failures.push(format!("Violin Error Bars must be disabled with reason (or hidden), got {eb:?}"));
            }
        }

        // 5c. MV CategoricalSummary must disable convex hulls & confidence ellipses with reason
        let mut doc = base_doc;
        let mut gs = GraphSheet::new_uninitialized_for_data("g-mv-cat", doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::MultipleVariables;
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::CategoricalSummary {
                gdo: GraphicalDataObject::BoxAndWhisker {
                    whiskers: WhiskerMethod::Tukey1_5Iqr,
                    fill_color: Rgba8::rgb(80, 120, 180),
                    stroke_color: Rgba8::BLACK,
                    show_outliers: true,
                    show_all_points: false,
                },
                y_error_bars: None,
            },
            x_column: 0,
            y_column: 2,
            color: ColorChannelMapping::Constant(Rgba8::rgb(80, 120, 180)),
            size: SizeChannelMapping::Constant { radius_pt: 5.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());
        let app = UiApp::from_session(Session::from_document(doc));
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "data").unwrap();
        driver.run_settled();
        visit_widget_if_present(&mut driver, "inspector.graph.data.advanced_toggle");
        for wid in ["inspector.graph.mv.confidence_ellipses", "inspector.graph.mv.convex_hulls"] {
            scroll_inspector_to(&mut driver, wid).unwrap();
            let entry = driver.frame_meta().find_by_widget_id(wid).cloned();
            if entry.as_ref().is_none_or(|e| e.enabled || e.disabled_reason.as_deref().is_none_or(str::is_empty)) {
                failures.push(format!("MV CategoricalSummary `{wid}` must be disabled with reason, got {entry:?}"));
            }
        }
    }

    assert_zero_failures("graph_inspector_round2", &failures);
}

#[test]
fn graph_inspector_round3_mv_radius_commit_range_and_cross_project_reset() {
    let base_doc = seed_inspector_project();
    let mut failures = Vec::new();

    // 1. MV constant_radius: step-and-revert (36.0 -> down -> up -> 36.0, 0 undo), 36.0 -> 35.5, and 0.5 -> 0.6
    {
        let make_mv_const_driver = |radius_pt: f64| {
            let mut doc = base_doc.clone();
            let mut gs = GraphSheet::new_uninitialized_for_data("g-mv-r3", doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
            gs.initialized = true;
            gs.spec.kind = GraphKind::MultipleVariables;
            gs.spec.multivariate = Some(MultivariateGraphEncoding {
                plot_mode: MultivariatePlotMode::BubbleScatter,
                x_column: 1,
                y_column: 2,
                color: ColorChannelMapping::Constant(Rgba8::rgb(40, 90, 160)),
                size: SizeChannelMapping::Constant { radius_pt },
                label_column: None,
                x_level_order_override: None,
                show_convex_hulls: false,
                show_confidence_ellipses: false,
            });
            let gsid = gs.id.clone();
            doc.add_graph_sheet(gs).unwrap();
            doc.active_sheet_id = Some(gsid.clone());
            let app = UiApp::from_session(Session::from_document(doc));
            let mut driver = make_guard_driver(app);
            driver.run_settled();
            open_graph_inspector_driver(&mut driver, &gsid, "data").unwrap();
            driver.run_settled();
            visit_widget_if_present(&mut driver, "inspector.graph.data.advanced_toggle");
            (driver, gsid)
        };

        // 1a. 36.0 -> ArrowDown -> ArrowUp (back to 36.0) + blur must stay 36.0 with 0 undo
        let (mut driver, gsid) = make_mv_const_driver(36.0);
        let undo_0 = driver.state().app.session().undo_depth();
        scroll_inspector_to(&mut driver, "inspector.graph.mv.constant_radius").unwrap();
        driver.click_widget_id("inspector.graph.mv.constant_radius").unwrap();
        driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
        driver.press_egui_key(egui::Key::ArrowDown, egui::Modifiers::NONE);
        driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
        driver.advance_time(0.6);
        scroll_inspector_to(&mut driver, "inspector.graph.tab.data").unwrap();
        driver.click_widget_id("inspector.graph.tab.data").unwrap();
        driver.run_settled();
        let after_size = driver.state().app.document().graph_sheet(&gsid).unwrap().spec.multivariate.as_ref().unwrap().size;
        let undo_1 = driver.state().app.session().undo_depth();
        if !matches!(after_size, SizeChannelMapping::Constant { radius_pt } if (radius_pt - 36.0).abs() < 1e-6) || undo_1 != undo_0 {
            failures.push(format!("mv.constant_radius 36.0 down+up revert: size={after_size:?}, undo {undo_0}->{undo_1}"));
        }

        // 1b. 36.0 -> type "35.5" + Enter must commit 35.5 (not clamp to 24.0)
        let (mut driver, gsid) = make_mv_const_driver(36.0);
        scroll_inspector_to(&mut driver, "inspector.graph.mv.constant_radius").unwrap();
        driver.click_widget_id("inspector.graph.mv.constant_radius").unwrap();
        driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
        driver.type_text("35.5").unwrap();
        driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
        driver.run_settled();
        let after_35_5 = driver.state().app.document().graph_sheet(&gsid).unwrap().spec.multivariate.as_ref().unwrap().size;
        if !matches!(after_35_5, SizeChannelMapping::Constant { radius_pt } if (radius_pt - 35.5).abs() < 1e-6) {
            failures.push(format!("mv.constant_radius 36.0 -> 35.5 clamped: got {after_35_5:?}"));
        }

        // 1c. 0.5 -> type "0.6" + Enter must commit 0.6 (not clamp to 1.0)
        let (mut driver, gsid) = make_mv_const_driver(0.5);
        scroll_inspector_to(&mut driver, "inspector.graph.mv.constant_radius").unwrap();
        driver.click_widget_id("inspector.graph.mv.constant_radius").unwrap();
        driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
        driver.type_text("0.6").unwrap();
        driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
        driver.run_settled();
        let after_0_6 = driver.state().app.document().graph_sheet(&gsid).unwrap().spec.multivariate.as_ref().unwrap().size;
        if !matches!(after_0_6, SizeChannelMapping::Constant { radius_pt } if (radius_pt - 0.6).abs() < 1e-6) {
            failures.push(format!("mv.constant_radius 0.5 -> 0.6 clamped: got {after_0_6:?}"));
        }

        // 1d. MV min_radius 0.5 -> type "0.6" + Enter must commit 0.6 (not clamp to 1.0)
        let mut doc = base_doc.clone();
        let mut gs = GraphSheet::new_uninitialized_for_data("g-mv-min-r3", doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::MultipleVariables;
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 1,
            y_column: 2,
            color: ColorChannelMapping::Constant(Rgba8::rgb(40, 90, 160)),
            size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 0.5, max_radius_pt: 48.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());
        let app = UiApp::from_session(Session::from_document(doc));
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        open_graph_inspector_driver(&mut driver, &gsid, "data").unwrap();
        driver.run_settled();
        visit_widget_if_present(&mut driver, "inspector.graph.data.advanced_toggle");
        scroll_inspector_to(&mut driver, "inspector.graph.mv.min_radius").unwrap();
        driver.click_widget_id("inspector.graph.mv.min_radius").unwrap();
        driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
        driver.type_text("0.6").unwrap();
        driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
        driver.run_settled();
        let after_min = driver.state().app.document().graph_sheet(&gsid).unwrap().spec.multivariate.as_ref().unwrap().size;
        if !matches!(after_min, SizeChannelMapping::Variable { min_radius_pt, .. } if (min_radius_pt - 0.6).abs() < 1e-6) {
            failures.push(format!("mv.min_radius 0.5 -> 0.6 clamped: got {after_min:?}"));
        }
    }

    // 2. Cross-project reset: project.new and project.instantiateTemplate must clear saved_* maps
    {
        let mut tpl_app = UiApp::from_session(Session::from_document(base_doc.clone()));
        let tpl_out = tpl_app.execute_command("project.saveTemplate", json!({})).unwrap();
        let tpl_b64 = tpl_out.payload["bytes_base64"].as_str().unwrap().to_owned();

        for cmd_kind in ["project.new", "project.instantiateTemplate"] {
            let mut app = UiApp::from_session(Session::from_document(base_doc.clone()));
            let gi = &mut app.egui_views.trailing_studio.graph_inspector;
            gi.saved_bar_width_pt.insert((SheetId::new("g-1"), 0), 14.0);
            gi.saved_mv_domain_clamp.insert(SheetId::new("g-1"), (2.5, 18.75));
            gi.saved_regression_overlay.insert(
                (SheetId::new("g-1"), 0),
                RegressionOverlaySpec {
                    result_sheet_id: SheetId::new("res-fit"),
                    sample_segments: 256,
                    show_confidence_band: true,
                    show_prediction_band: false,
                    shaded_ribbon: true,
                },
            );
            gi.saved_volcano_fc_cutoffs.insert(SheetId::new("g-1"), (-1.5, 1.5));

            if cmd_kind == "project.new" {
                app.execute_command("project.new", json!({ "title": "Project B" })).unwrap();
            } else {
                app.execute_command("project.instantiateTemplate", json!({ "bytes_base64": tpl_b64, "title": "Template B" })).unwrap();
            }

            let gi_after = &app.egui_views.trailing_studio.graph_inspector;
            if !gi_after.saved_bar_width_pt.is_empty()
                || !gi_after.saved_mv_domain_clamp.is_empty()
                || !gi_after.saved_regression_overlay.is_empty()
                || !gi_after.saved_volcano_fc_cutoffs.is_empty()
            {
                failures.push(format!(
                    "{cmd_kind} leaked GraphInspectorEguiState::saved_* maps (bar={}, clamp={}, overlay={}, volcano={})",
                    gi_after.saved_bar_width_pt.len(),
                    gi_after.saved_mv_domain_clamp.len(),
                    gi_after.saved_regression_overlay.len(),
                    gi_after.saved_volcano_fc_cutoffs.len()
                ));
            }
        }
    }

    assert_zero_failures("graph_inspector_round3", &failures);
}
