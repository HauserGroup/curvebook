//! Untouched-dialog invariance guards for Graph configuration modals:
//! - `ChangeGraphType` (all graph kinds/families, visiting every family tab, OK + Apply + Cancel)
//! - `PairwiseComparisons` (brackets + CLD with `offset_pt: None` and `Some`, heterogeneous styles, both locales)
//! - `BubblePlotInspector` (BubbleScatter & CategoricalSummary, continuous/categorical color, variable size, both locales)
//! - `FormatSelectedPoints` (existing `PointStyleOverride`s, OK & Cancel, both locales)
//! - `InsertModelEquation` (existing `ModelEquation` annotations, non-default dataset/mode/bounds/font/border, both locales)
//! - `FormatEmbeddedTable` (Graph & Layout targets, non-default style/bounds, Apply + OK + Cancel, both locales)
//! - `FormatImage` (Graph & Layout targets, non-default bounds/rotation/crop/border, unit switches, Apply + OK + Cancel, both locales)
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::{
    NUMERIC_TEST_LOCALES, assert_zero_failures, check_json_identical, click_modal_action, make_guard_driver, seed_test_image_asset, set_app_locale,
    try_click_modal_widget,
};
use crate::prelude::*;
use curvebook_doc::{
    CldOrdering, ColorScale, CompactLetterDisplaySpec, ConnectingLineStyle, CropInsetsPt, EmbeddedTableStyle, ErrorBarDirection, ErrorBarSpec,
    FrequencyOutputMode, GroupedArrangement, HistogramBinAlignment, HistogramDisplayStyle, ImageBorderSpec, LevelOrderKind, LevelOrderSpec,
    LineConnectionKind, LinearRegressionSpec, MultivariateGraphEncoding, MultivariatePlotMode, PairwiseBracketSpec, PairwiseComparisonRecord,
    PairwiseDisplayMode, PartsOfWholeLayout, PartsOfWholeTable, PointStyleOverride, ReplicateLineMode, ReplicateOverlayStyle, SurvivalDisplayMetric,
    SurvivalTable, WhiskerMethod,
};
use curvebook_palette::{ColorRamp, ColormapId, MarkerFillMode, MarkerShape, MarkerStyle};

pub(super) fn seed_all_table_archetypes_doc() -> ProjectDocument {
    let mut doc = ProjectDocument::new("Untouched Graph Modals").unwrap();

    // 1. XY table (2 data sets, 3 replicates)
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 2, 5).unwrap();
    xy.x_title = String::from("Conc (nM)");
    xy.data_sets[0].title = String::from("Vehicle");
    xy.data_sets[1].title = String::from("Inhibitor");
    for r in 0..5 {
        xy.x_cells[r][0] = Cell::number(10_f64.powi(r as i32 - 1));
        for sc in 0..3 {
            xy.data_sets[0].cells[r][sc] = Cell::number(15.0 + (r as f64) * 10.0 + (sc as f64) * 1.2);
            xy.data_sets[1].cells[r][sc] = Cell::number(8.0 + (r as f64) * 16.0 + (sc as f64) * 1.5);
        }
    }
    doc.add_data_sheet(DataSheet::new("ds-xy", "XY Dose", TableArchetype::Xy(xy)).unwrap()).unwrap();

    // 2. Column table (3 groups, 4 rows)
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    fill_col_values(&mut col.data_sets[0], "Control", &[10.1, 10.8, 9.7, 11.2]);
    fill_col_values(&mut col.data_sets[1], "Low", &[14.5, 15.2, 13.9, 16.1]);
    fill_col_values(&mut col.data_sets[2], "High", &[22.0, 23.4, 21.6, 24.1]);
    doc.add_data_sheet(DataSheet::new("ds-col", "Column Assay", TableArchetype::Column(col)).unwrap()).unwrap();

    // 3. Grouped table (2 rows x 2 data sets x 3 replicates)
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    grp.row_titles = vec![String::from("Week 1"), String::from("Week 4")];
    grp.data_sets[0].title = String::from("Placebo");
    grp.data_sets[1].title = String::from("Active");
    for r in 0..2 {
        for (ds_idx, ds) in grp.data_sets.iter_mut().enumerate() {
            for (sc, cell) in ds.cells[r].iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) * 5.0 + (ds_idx as f64) * 7.0 + (sc as f64));
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("ds-grp", "Grouped Assay", TableArchetype::Grouped(grp)).unwrap()).unwrap();

    // 4. Contingency table
    let mut cont = ContingencyTable::new(2, 2).unwrap();
    cont.row_titles = vec![String::from("Responder"), String::from("NonResponder")];
    cont.data_sets[0].title = String::from("Control");
    cont.data_sets[1].title = String::from("Treated");
    cont.data_sets[0].cells[0][0] = Cell::number(12.0);
    cont.data_sets[0].cells[1][0] = Cell::number(28.0);
    cont.data_sets[1].cells[0][0] = Cell::number(27.0);
    cont.data_sets[1].cells[1][0] = Cell::number(13.0);
    doc.add_data_sheet(DataSheet::new("ds-cont", "Contingency", TableArchetype::Contingency(cont)).unwrap()).unwrap();

    // 5. Survival table
    let mut surv = SurvivalTable::new(2, 5).unwrap();
    surv.cohorts[0].title = String::from("Ctrl");
    surv.cohorts[1].title = String::from("Tx");
    for (r, t) in [5.0, 12.0, 18.0, 24.0, 30.0].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(if r % 2 == 0 { 1.0 } else { 0.0 });
        surv.cohorts[1].cells[r][0] = Cell::number(if r == 4 { 1.0 } else { 0.0 });
    }
    doc.add_data_sheet(DataSheet::new("ds-surv", "Survival", TableArchetype::Survival(surv)).unwrap()).unwrap();

    // 6. PartsOfWhole table
    let mut pow = PartsOfWholeTable::new(1, 3).unwrap();
    pow.slice_labels = vec![String::from("Alpha"), String::from("Beta"), String::from("Gamma")];
    pow.data_sets[0].title = String::from("Fraction");
    for (r, v) in [35.0, 45.0, 20.0].into_iter().enumerate() {
        pow.data_sets[0].cells[r][0] = Cell::number(v);
    }
    doc.add_data_sheet(DataSheet::new("ds-pow", "Parts", TableArchetype::PartsOfWhole(pow)).unwrap()).unwrap();

    // 7. MultipleVariables table (5 columns: Cat, Cont, Cont, Cont, Label)
    let mut mv = MultipleVariablesTable::new(5, 6).unwrap();
    mv.variables[0].title = String::from("Genotype");
    mv.variables[0].role = VariableRole::Categorical;
    mv.variables[1].title = String::from("Dose");
    mv.variables[1].role = VariableRole::Continuous;
    mv.variables[2].title = String::from("Signal");
    mv.variables[2].role = VariableRole::Continuous;
    mv.variables[3].title = String::from("Weight");
    mv.variables[3].role = VariableRole::Continuous;
    mv.variables[4].title = String::from("SampleId");
    mv.variables[4].role = VariableRole::Label;
    for r in 0..6 {
        mv.variables[0].cells[r] = Cell::text(if r % 2 == 0 { "WT" } else { "KO" });
        mv.variables[1].cells[r] = Cell::number(1.0 + (r as f64) * 2.5);
        mv.variables[2].cells[r] = Cell::number(10.0 + (r as f64) * 6.2);
        mv.variables[3].cells[r] = Cell::number(20.0 + (r as f64) * 3.1);
        mv.variables[4].cells[r] = Cell::text(format!("S{}", r + 1));
    }
    doc.add_data_sheet(DataSheet::new("ds-mv", "MV Cohort", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    // 8. Nested table
    let mut nested = NestedTable::new(2, 2, 3).unwrap();
    nested.groups[0].title = String::from("Group A");
    nested.groups[1].title = String::from("Group B");
    for (g, group) in nested.groups.iter_mut().enumerate() {
        for r in 0..3 {
            for (sub, cell) in group.cells[r].iter_mut().enumerate() {
                *cell = Cell::number(5.0 + (g as f64) * 8.0 + (sub as f64) * 1.5 + (r as f64));
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("ds-nested", "Nested", TableArchetype::Nested(nested)).unwrap()).unwrap();

    doc
}

fn non_default_error_bar(metric: ErrorBarMetric) -> ErrorBarSpec {
    ErrorBarSpec {
        metric,
        direction: ErrorBarDirection::UpperOnly,
        dash_style: Some(LineDashStyle::Dashed),
        stroke_width_pt: Some(1.4),
        cap_width_pt: Some(4.5),
        color: Some(Rgba8::rgb(40, 60, 120)),
        ..ErrorBarSpec::default()
    }
}

fn non_default_marker(shape: MarkerShape) -> MarkerStyle {
    MarkerStyle {
        shape,
        size_pt: 7.5,
        fill_color: Rgba8::rgb(220, 70, 50),
        stroke_color: Rgba8::rgb(25, 25, 45),
        stroke_width_pt: 1.5,
        fill_mode: MarkerFillMode::SemiFilledTop,
    }
}

fn non_default_line() -> ConnectingLineStyle {
    ConnectingLineStyle {
        kind: LineConnectionKind::MonotonicCubicSpline,
        color: Rgba8::rgb(30, 100, 180),
        stroke_width_pt: 2.25,
        dash_style: LineDashStyle::DashDot,
    }
}

#[test]
fn change_graph_type_untouched_preserves_spec_across_all_kinds() {
    let base_doc = seed_all_table_archetypes_doc();

    // Build diverse non-default graphs spanning every GraphKind, sub-variant, and DiagnosticPlotKind.
    type Mutator = Box<dyn Fn(&mut GraphSheet)>;
    let cases: Vec<(&str, &str, Mutator)> = vec![
        (
            "xy_scatter_no_eb",
            "ds-xy",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Xy;
                gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
                    marker: Some(non_default_marker(MarkerShape::Diamond)),
                    line: None,
                    area_fill: None,
                    replicate_lines: ReplicateLineMode::IndividualReplicateTrajectories,
                };
                for s in &mut gs.spec.series {
                    s.y_error_bars = None;
                }
            }),
        ),
        (
            "xy_scatter_line_sem",
            "ds-xy",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Xy;
                gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
                    marker: Some(non_default_marker(MarkerShape::TriangleUp)),
                    line: Some(non_default_line()),
                    area_fill: None,
                    replicate_lines: ReplicateLineMode::SummaryCenter,
                };
                gs.spec.series[0].y_error_bars = Some(non_default_error_bar(ErrorBarMetric::Sem));
                gs.spec.series[1].y_error_bars = Some(non_default_error_bar(ErrorBarMetric::Range));
            }),
        ),
        (
            "col_bar_median_iqr",
            "ds-col",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Column;
                for s in &mut gs.spec.series {
                    s.gdo = GraphicalDataObject::BarWithReplicates {
                        summary: SummaryMeasure::Median,
                        fill_color: Rgba8::rgb(90, 150, 210),
                        border_color: Rgba8::rgb(20, 40, 80),
                        border_width_pt: 1.5,
                        replicate_overlay: None,
                    };
                    s.y_error_bars = Some(non_default_error_bar(ErrorBarMetric::InterquartileRange));
                }
            }),
        ),
        (
            "col_floating_bar",
            "ds-col",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Column;
                for s in &mut gs.spec.series {
                    s.gdo = GraphicalDataObject::FloatingBar {
                        summary: Some(SummaryMeasure::Median),
                        fill_color: Rgba8::rgb(140, 190, 120),
                        border_color: Rgba8::BLACK,
                        border_width_pt: 1.25,
                    };
                    s.y_error_bars = None;
                }
            }),
        ),
        (
            "col_violin_raincloud_and_box",
            "ds-col",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Column;
                gs.spec.series[0].gdo = GraphicalDataObject::Raincloud {
                    fill_color: Rgba8::rgb(120, 160, 220),
                    stroke_color: Rgba8::BLACK,
                    whiskers: WhiskerMethod::MinToMax,
                    clip_to_observed_range: false,
                    point_style: ReplicateOverlayStyle::default(),
                    marker: None,
                };
                gs.spec.series[1].gdo = GraphicalDataObject::BoxAndWhisker {
                    whiskers: WhiskerMethod::MinToMax,
                    fill_color: Rgba8::rgb(230, 160, 90),
                    stroke_color: Rgba8::BLACK,
                    show_outliers: false,
                    show_all_points: true,
                };
                for s in &mut gs.spec.series {
                    s.y_error_bars = None;
                }
            }),
        ),
        (
            "hist_step_outline_custom",
            "ds-col",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Histogram;
                gs.spec.histogram.display_style = HistogramDisplayStyle::StepOutline;
                gs.spec.histogram.bin_alignment = HistogramBinAlignment::BinEdges;
                gs.spec.histogram.cumulative = false;
                gs.spec.histogram.show_gaussian_overlay = true;
                gs.spec.histogram.bar_alpha = 0.55;
            }),
        ),
        (
            "hist_cumulative_bars",
            "ds-col",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Histogram;
                gs.spec.y_axis.title = String::from("Cumulative (%)");
                gs.spec.histogram.cumulative = true;
                gs.spec.histogram.output_mode = FrequencyOutputMode::CumulativePercentages;
                gs.spec.histogram.display_style = HistogramDisplayStyle::Bars;
            }),
        ),
        (
            "grouped_separated",
            "ds-grp",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Grouped;
                gs.spec.grouped_arrangement = GroupedArrangement::Separated;
                for s in &mut gs.spec.series {
                    s.y_error_bars = Some(non_default_error_bar(ErrorBarMetric::Sd));
                }
            }),
        ),
        (
            "grouped_stacked",
            "ds-grp",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Grouped;
                gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
                for s in &mut gs.spec.series {
                    s.y_error_bars = None;
                }
            }),
        ),
        (
            "contingency_stacked",
            "ds-cont",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Contingency;
                gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
            }),
        ),
        (
            "survival_event_non_staircase_sem",
            "ds-surv",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Survival;
                for s in &mut gs.spec.series {
                    s.gdo = GraphicalDataObject::KaplanMeierStep {
                        line_color: Rgba8::rgb(170, 40, 60),
                        stroke_width_pt: 2.0,
                        show_censored_ticks: true,
                        show_greenwood_ci: false,
                        ci_dashed: true,
                        display_metric: SurvivalDisplayMetric::PercentCumulativeEvent,
                        staircase: false,
                        error_display: Some(ErrorBarMetric::Sem),
                    };
                }
            }),
        ),
        (
            "parts_pie",
            "ds-pow",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::PartsOfWhole;
                gs.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Pie, show_center_total: false };
            }),
        ),
        (
            "parts_stacked_bar",
            "ds-pow",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::PartsOfWhole;
                gs.spec.series[0].gdo =
                    GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::StackedFractionBar, show_center_total: false };
            }),
        ),
        (
            "nested_column",
            "ds-nested",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Column;
                for s in &mut gs.spec.series {
                    s.gdo = GraphicalDataObject::AlignedDotPlot {
                        marker: non_default_marker(MarkerShape::Square),
                        summary: SummaryMeasure::GeometricMean,
                        show_crossbar: true,
                    };
                    s.y_error_bars = Some(non_default_error_bar(ErrorBarMetric::Range));
                }
            }),
        ),
        (
            "mv_bubble",
            "ds-mv",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::MultipleVariables;
                gs.spec.multivariate = Some(MultivariateGraphEncoding {
                    plot_mode: MultivariatePlotMode::BubbleScatter,
                    x_column: 1,
                    y_column: 2,
                    color: ColorChannelMapping::Categorical { column: 0, palette: PaletteId::PaulTolBright, level_order_override: None },
                    size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 3.0, max_radius_pt: 15.0 },
                    label_column: Some(4),
                    x_level_order_override: None,
                    show_convex_hulls: true,
                    show_confidence_ellipses: false,
                });
            }),
        ),
        (
            "diag_heatmap",
            "ds-mv",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
            }),
        ),
        (
            "diag_param_corr_heatmap",
            "ds-mv",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ParameterCorrelationHeatmap);
            }),
        ),
        (
            "diag_homoscedasticity",
            "ds-xy",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::HomoscedasticityPlot);
            }),
        ),
        (
            "diag_actual_vs_predicted",
            "ds-xy",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ActualVsPredictedPlot);
            }),
        ),
        (
            "diag_residual_vs_row",
            "ds-xy",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ResidualVsRowPlot);
            }),
        ),
        (
            "diag_gap_statistic",
            "ds-mv",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::GapStatisticPlot);
            }),
        ),
        (
            "diag_volcano",
            "ds-xy",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
                gs.spec.volcano.p_threshold = Some(0.01);
                gs.spec.volcano.fc_upper = Some(1.5);
            }),
        ),
        (
            "diag_forest",
            "ds-col",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
                gs.spec.forest_ratio_scale = Some(true);
                gs.spec.forest_show_pooled_diamond = false;
            }),
        ),
        (
            "contingency_interleaved",
            "ds-cont",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Contingency;
                gs.spec.grouped_arrangement = GroupedArrangement::Interleaved;
            }),
        ),
        (
            "contingency_separated",
            "ds-cont",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Contingency;
                gs.spec.grouped_arrangement = GroupedArrangement::Separated;
            }),
        ),
        (
            "hist_cumulative_step_custom_y",
            "ds-col",
            Box::new(|gs| {
                gs.spec.kind = GraphKind::Histogram;
                gs.spec.histogram.cumulative = true;
                gs.spec.histogram.display_style = HistogramDisplayStyle::StepOutline;
                gs.spec.y_axis.title = String::new();
            }),
        ),
    ];

    let family_tabs = [
        "graph_type.family.all",
        "graph_type.family.xy",
        "graph_type.family.column_grouped",
        "graph_type.family.survival_parts",
        "graph_type.family.mv_diag",
        "graph_type.family.recommended",
    ];

    let mut failures = Vec::new();
    for (idx, (name, src_id, mutate)) in cases.iter().enumerate() {
        let mut doc = base_doc.clone();
        let src_sid = SheetId::new(*src_id);
        let gid = format!("g-cgt-{idx}");
        let mut gs = GraphSheet::new_uninitialized_for_data(&gid, doc.data_sheet(&src_sid).unwrap()).unwrap();
        gs.initialized = true;
        mutate(&mut gs);
        let gsid = gs.id.clone();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(gsid.clone());

        let before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
        let mut app = UiApp::from_session(Session::from_document(doc));
        app.sync_views();

        // 1. Open ChangeGraphType, visit all family filter tabs (on first 4 cases to keep suite fast),
        // click Apply, then click OK without changing any setting.
        {
            let mut ok_app = app.clone();
            if let Err(e) = ui_cmd(&mut ok_app, "ui.changeGraphType.open", json!({ "sheet_id": gid })) {
                failures.push(format!("ChangeGraphType[{name}] open: {e}"));
                continue;
            }
            ok_app.sync_views();
            let mut driver = make_guard_driver(ok_app);
            driver.run_settled();

            if idx < 4 {
                for tab_wid in family_tabs {
                    let _ = try_click_modal_widget(&mut driver, tab_wid);
                }
            }

            let apply_lbl = format!("ChangeGraphType Apply [{name}]");
            if let Err(e) = click_modal_action(&mut driver, "modal.apply", &apply_lbl) {
                failures.push(e);
            } else {
                let after_apply = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
                if let Err(e) = check_json_identical(&apply_lbl, &before, &after_apply) {
                    failures.push(e);
                }
            }

            let ok_lbl = format!("ChangeGraphType OK [{name}]");
            if let Err(e) = click_modal_action(&mut driver, "modal.ok", &ok_lbl) {
                failures.push(e);
            } else {
                let after_ok = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
                if let Err(e) = check_json_identical(&ok_lbl, &before, &after_ok) {
                    failures.push(e);
                }
            }
        }

        // 2. Verify Cancel leaves saved spec identical (spot-checked on first 3 cases).
        if idx < 3 {
            let mut cancel_app = app.clone();
            let _ = ui_cmd(&mut cancel_app, "ui.changeGraphType.open", json!({ "sheet_id": gid }));
            cancel_app.sync_views();
            let mut driver = make_guard_driver(cancel_app);
            driver.run_settled();
            let cancel_lbl = format!("ChangeGraphType Cancel [{name}]");
            if let Err(e) = click_modal_action(&mut driver, "modal.cancel", &cancel_lbl) {
                failures.push(e);
            } else {
                let after_cancel = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
                if let Err(e) = check_json_identical(&cancel_lbl, &before, &after_cancel) {
                    failures.push(e);
                }
            }
        }
    }

    assert_zero_failures("change_graph_type_untouched", &failures);
}

#[test]
fn pairwise_comparisons_untouched_preserves_brackets_and_cld() {
    let mut base_doc = seed_all_table_archetypes_doc();

    // Seed an upstream pairwise comparison result sheet for ds-col (3 groups).
    let mut rs =
        make_result_sheet("res-pw", "ds-col", Some("One-Way ANOVA Pairwise"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    rs.pairwise_comparisons = vec![
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: String::from("Control"),
            label_b: String::from("Low"),
            estimate_diff: Some(-4.4),
            raw_p_or_q: 0.004,
            is_fdr_q: false,
            significant: true,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 2,
            label_a: String::from("Control"),
            label_b: String::from("High"),
            estimate_diff: Some(-12.3),
            raw_p_or_q: 0.0002,
            is_fdr_q: false,
            significant: true,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
    ];
    base_doc.add_result_sheet(rs).unwrap();

    // Use JSON deserialization for PairwiseBracketSpec so tests remain portable to commits without `cells`.
    let bracket_a: PairwiseBracketSpec = serde_json::from_value(json!({
        "result_sheet_id": "res-pw",
        "group_a": 0,
        "group_b": 1,
        "style": "CurlyBrace",
        "label_mode": { "Custom": "p = 0.004**" },
        "hide_if_non_significant": true,
        "stroke_width_pt": 1.65,
        "font_size_pt": 10.5,
        "bracket_step_pt": 14.0
    }))
    .unwrap();
    let bracket_b: PairwiseBracketSpec = serde_json::from_value(json!({
        "result_sheet_id": "res-pw",
        "group_a": 0,
        "group_b": 2,
        "style": "HalfTick",
        "label_mode": "SummaryStars",
        "hide_if_non_significant": false,
        "stroke_width_pt": 1.25,
        "font_size_pt": 9.5,
        "bracket_step_pt": null
    }))
    .unwrap();

    let cases: Vec<(&str, PairwiseDisplayMode, Vec<PairwiseBracketSpec>, Option<CompactLetterDisplaySpec>)> = vec![
        (
            "cld_offset_none_non_default_color_alpha",
            PairwiseDisplayMode::CompactLetterDisplayOnly,
            Vec::new(),
            Some(CompactLetterDisplaySpec {
                result_sheet_id: SheetId::new("res-pw"),
                alpha_override: Some(0.01),
                ordering: CldOrdering::AscendingMean,
                uppercase: true,
                font_size_pt: 11.25,
                offset_pt: None,
                color: Rgba8::rgb(175, 30, 50),
            }),
        ),
        (
            "brackets_and_cld_heterogeneous_custom_labels",
            PairwiseDisplayMode::BracketsAndCompactLetterDisplay,
            vec![bracket_a.clone(), bracket_b.clone()],
            Some(CompactLetterDisplaySpec {
                result_sheet_id: SheetId::new("res-pw"),
                alpha_override: Some(0.025),
                ordering: CldOrdering::AscendingMean,
                uppercase: true,
                font_size_pt: 12.5,
                offset_pt: Some(9.5),
                color: Rgba8::rgb(25, 70, 140),
            }),
        ),
        ("brackets_only_heterogeneous_styles", PairwiseDisplayMode::BracketsOnly, vec![bracket_a, bracket_b], None),
    ];

    let mut failures = Vec::new();
    for (idx, (case_name, mode, brackets, cld)) in cases.into_iter().enumerate() {
        for &locale in &NUMERIC_TEST_LOCALES {
            let mut doc = base_doc.clone();
            let gid = format!("g-pw-{idx}-{locale}");
            let mut gs = GraphSheet::new_uninitialized_for_data(&gid, doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
            gs.initialized = true;
            gs.spec.kind = GraphKind::Column;
            gs.spec.pairwise_display_mode = mode;
            gs.spec.comparisons = brackets.clone();
            gs.spec.compact_letter_display = cld.clone();
            let gsid = gs.id.clone();
            doc.add_graph_sheet(gs).unwrap();
            doc.active_sheet_id = Some(gsid.clone());

            let before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
            let mut app = UiApp::from_session(Session::from_document(doc));
            set_app_locale(&mut app, locale);

            // Confirm Apply + OK
            {
                let mut ok_app = app.clone();
                if let Err(e) = ui_cmd(&mut ok_app, "ui.graph.pairwise.open", json!({ "sheet_id": gid })) {
                    failures.push(format!("Pairwise[{case_name}][{locale}] open: {e}"));
                    continue;
                }
                ok_app.sync_views();
                let mut driver = make_guard_driver(ok_app);
                driver.run_settled();

                let apply_lbl = format!("Pairwise Apply [{case_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.apply", &apply_lbl) {
                    failures.push(e);
                } else {
                    let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
                    if let Err(e) = check_json_identical(&apply_lbl, &before, &after) {
                        failures.push(e);
                    }
                }

                let ok_lbl = format!("Pairwise OK [{case_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.ok", &ok_lbl) {
                    failures.push(e);
                } else {
                    let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
                    if let Err(e) = check_json_identical(&ok_lbl, &before, &after) {
                        failures.push(e);
                    }
                }
            }

            // Cancel
            {
                let mut cancel_app = app.clone();
                let _ = ui_cmd(&mut cancel_app, "ui.graph.pairwise.open", json!({ "sheet_id": gid }));
                cancel_app.sync_views();
                let mut driver = make_guard_driver(cancel_app);
                driver.run_settled();
                let cancel_lbl = format!("Pairwise Cancel [{case_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.cancel", &cancel_lbl) {
                    failures.push(e);
                } else {
                    let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
                    if let Err(e) = check_json_identical(&cancel_lbl, &before, &after) {
                        failures.push(e);
                    }
                }
            }
        }
    }

    assert_zero_failures("pairwise_comparisons_untouched", &failures);
}

#[test]
fn bubble_plot_inspector_untouched_preserves_multivariate_encoding() {
    let base_doc = seed_all_table_archetypes_doc();
    let cases = vec![
        (
            "continuous_symlog_binned_variable_size",
            MultivariateGraphEncoding {
                plot_mode: MultivariatePlotMode::BubbleScatter,
                x_column: 1,
                y_column: 2,
                color: ColorChannelMapping::Continuous {
                    column: 3,
                    ramp: ColorRamp::Named { id: ColormapId::Cividis, reversed: true },
                    domain_clamp: Some((-2.5, 45.75)),
                    scale: ColorScale::Symlog10 { linthresh: 0.25 },
                    color_bins: Some(7),
                    lowclip: Some(Rgba8::rgb(12, 34, 56)),
                    highclip: Some(Rgba8::rgb(240, 210, 40)),
                    nan_color: Some(Rgba8::rgb(140, 140, 140)),
                    center: Some(15.5),
                },
                size: SizeChannelMapping::Variable { column: 1, min_radius_pt: 3.25, max_radius_pt: 16.5 },
                label_column: Some(4),
                x_level_order_override: Some(LevelOrderSpec {
                    order: LevelOrderKind::Explicit(vec![String::from("KO"), String::from("WT")]),
                    reversed: true,
                }),
                show_convex_hulls: true,
                show_confidence_ellipses: true,
            },
        ),
        (
            "categorical_summary_custom_gdo_and_level_order",
            MultivariateGraphEncoding {
                plot_mode: MultivariatePlotMode::CategoricalSummary {
                    gdo: GraphicalDataObject::BarWithReplicates {
                        summary: SummaryMeasure::Median,
                        fill_color: Rgba8::rgb(70, 130, 180),
                        border_color: Rgba8::rgb(20, 30, 50),
                        border_width_pt: 1.5,
                        replicate_overlay: None,
                    },
                    y_error_bars: Some(non_default_error_bar(ErrorBarMetric::Sem)),
                },
                x_column: 0,
                y_column: 2,
                color: ColorChannelMapping::Categorical {
                    column: 0,
                    palette: PaletteId::PaulTolMuted,
                    level_order_override: Some(LevelOrderSpec { order: LevelOrderKind::FrequencyDescending, reversed: true }),
                },
                size: SizeChannelMapping::Constant { radius_pt: 7.5 },
                label_column: Some(4),
                x_level_order_override: Some(LevelOrderSpec { order: LevelOrderKind::Alphabetical, reversed: true }),
                show_convex_hulls: false,
                show_confidence_ellipses: true,
            },
        ),
    ];

    let mut failures = Vec::new();
    for (idx, (case_name, encoding)) in cases.into_iter().enumerate() {
        for &locale in &NUMERIC_TEST_LOCALES {
            let mut doc = base_doc.clone();
            let gid = format!("g-mv-{idx}-{locale}");
            let mut gs = GraphSheet::new_uninitialized_for_data(&gid, doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
            gs.initialized = true;
            gs.spec.kind = GraphKind::MultipleVariables;
            gs.spec.multivariate = Some(encoding.clone());
            let gsid = gs.id.clone();
            doc.add_graph_sheet(gs).unwrap();
            doc.active_sheet_id = Some(gsid.clone());

            let before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
            let mut app = UiApp::from_session(Session::from_document(doc));
            set_app_locale(&mut app, locale);

            for action in ["modal.ok", "modal.cancel"] {
                let mut run_app = app.clone();
                if let Err(e) = ui_cmd(&mut run_app, "ui.graph.bubblePlot.open", json!({ "sheet_id": gid })) {
                    failures.push(format!("BubblePlot[{case_name}][{locale}] open: {e}"));
                    continue;
                }
                run_app.sync_views();
                let mut driver = make_guard_driver(run_app);
                driver.run_settled();
                let lbl = format!("BubblePlot {action} [{case_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, action, &lbl) {
                    failures.push(e);
                } else {
                    let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
                    if let Err(e) = check_json_identical(&lbl, &before, &after) {
                        failures.push(e);
                    }
                }
            }
        }
    }

    assert_zero_failures("bubble_plot_inspector_untouched", &failures);
}

#[test]
fn format_selected_points_untouched_preserves_existing_overrides() {
    let mut doc = seed_all_table_archetypes_doc();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-pts", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    gs.initialized = true;
    gs.spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 1,
        subcol: Some(0),
        color: Some(Rgba8::rgb(220, 38, 38)),
        symbol: Some(MarkerShape::Diamond),
        size_pt: Some(9.125),
        border_width_pt: Some(2.125),
        fill_color: Some(Rgba8::rgb(254, 202, 202)),
        fill_mode: Some(MarkerFillMode::SemiFilledTop),
        hidden: true,
    });
    gs.spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 2,
        subcol: Some(0),
        color: Some(Rgba8::rgb(37, 99, 235)),
        symbol: Some(MarkerShape::Square),
        size_pt: Some(6.375),
        border_width_pt: Some(1.375),
        fill_color: Some(Rgba8::rgb(191, 219, 254)),
        fill_mode: Some(MarkerFillMode::Open),
        hidden: false,
    });
    let gsid = gs.id.clone();
    doc.add_graph_sheet(gs).unwrap();
    doc.active_sheet_id = Some(gsid.clone());

    let before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
    let mut failures = Vec::new();

    for (case_name, targets) in
        [("single_styled_point", vec![(0, 1, Some(0))]), ("multi_point_differing_overrides", vec![(0, 1, Some(0)), (0, 2, Some(0))])]
    {
        for &locale in &NUMERIC_TEST_LOCALES {
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            let doc_snap = app.document().clone();
            assert!(app.canvas_dialogs.open_format_selected_points_with_subcols(&doc_snap, &gsid, targets.clone()));
            app.sync_views();

            // Check Cancel always preserves existing point_overrides.
            {
                let mut driver = make_guard_driver(app.clone());
                driver.run_settled();
                let lbl = format!("FormatSelectedPoints Cancel [{case_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.cancel", &lbl) {
                    failures.push(e);
                } else {
                    let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
                    if let Err(e) = check_json_identical(&lbl, &before, &after) {
                        failures.push(e);
                    }
                }
            }

            // Check OK on point(s) that already have saved non-default overrides:
            // per class rule, opening and confirming without edit must succeed and leave settings identical.
            {
                let mut driver = make_guard_driver(app);
                driver.run_settled();
                let lbl = format!("FormatSelectedPoints OK [{case_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.ok", &lbl) {
                    failures.push(e);
                } else {
                    let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
                    if let Err(e) = check_json_identical(&lbl, &before, &after) {
                        failures.push(e);
                    }
                }
            }
        }
    }

    assert_zero_failures("format_selected_points_untouched", &failures);
}

#[test]
fn insert_model_equation_untouched_preserves_existing_annotations() {
    let mut doc = seed_all_table_archetypes_doc();
    for (rid, title) in [("res-lin-1", "Linear Fit 1"), ("res-lin-2", "Linear Fit 2")] {
        let rs = make_result_sheet(rid, "ds-xy", Some(title), AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
        doc.add_result_sheet(rs).unwrap();
    }
    let mut gs = GraphSheet::new_uninitialized_for_data("g-eq", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    gs.initialized = true;
    gs.spec.annotations = vec![
        GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("res-lin-2"),
            data_set_index: 1,
            mode: EquationDisplayMode::Symbolic,
            bounds_pt: RectPt::new(42.5, 55.25, 240.0, 50.0),
            font_size_pt: 13.5,
            bordered: true,
        },
        GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("res-lin-1"),
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(18.0, 120.0, 215.0, 40.0),
            font_size_pt: 9.25,
            bordered: false,
        },
    ];
    let gsid = gs.id.clone();
    doc.add_graph_sheet(gs).unwrap();
    doc.active_sheet_id = Some(gsid.clone());

    let before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
    let mut failures = Vec::new();

    for &locale in &NUMERIC_TEST_LOCALES {
        for action in ["modal.ok", "modal.cancel"] {
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            if let Err(e) = ui_cmd(&mut app, "ui.graph.insertModelEquation", json!({ "sheet_id": "g-eq" })) {
                failures.push(format!("InsertModelEquation[{locale}] open: {e}"));
                continue;
            }
            app.sync_views();
            let mut driver = make_guard_driver(app);
            driver.run_settled();
            let lbl = format!("InsertModelEquation {action} [{locale}]");
            if let Err(e) = click_modal_action(&mut driver, action, &lbl) {
                failures.push(e);
            } else {
                let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap();
                if let Err(e) = check_json_identical(&lbl, &before, &after) {
                    failures.push(e);
                }
            }
        }
    }

    assert_zero_failures("insert_model_equation_untouched", &failures);
}

#[test]
fn format_embedded_table_untouched_preserves_graph_and_layout_targets() {
    let mut doc = seed_all_table_archetypes_doc();
    let rs = make_result_sheet("res-tbl", "ds-col", Some("Summary Stats"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    doc.add_result_sheet(rs).unwrap();

    // Non-preset style including >2 decimal font_size_pt and custom colors/widths.
    let style = EmbeddedTableStyle {
        show_column_titles: false,
        show_row_titles: false,
        transpose: true,
        font_size_pt: 8.333,
        bold_headers: false,
        outer_border_width_pt: 1.25,
        gridline_width_pt: 0.35,
        fill_color: Some(Rgba8::rgb(245, 240, 232)),
        border_color: Rgba8::rgb(35, 55, 95),
    };
    let bounds = RectPt::new(41.25, 33.75, 195.5, 88.25);

    let mut gs = GraphSheet::new_uninitialized_for_data("g-etbl", doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
    gs.initialized = true;
    gs.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("res-tbl"),
        tab_id: None,
        bounds_pt: bounds,
        selected_rows: Some(vec![0, 2]),
        selected_cols: Some(vec![1]),
        style,
    });
    let gsid = gs.id.clone();
    doc.add_graph_sheet(gs).unwrap();

    let mut lspec = LayoutSpec::default();
    lspec.items.push(LayoutItem::LiveTable {
        id: String::from("ltbl-1"),
        source_sheet_id: SheetId::new("res-tbl"),
        tab_id: None,
        bounds_pt: bounds,
        selected_rows: Some(vec![0, 1]),
        selected_cols: Some(vec![0]),
        style,
    });
    let lsheet = LayoutSheet::new("l-etbl", "Layout Table", lspec).unwrap();
    let lsid = lsheet.id.clone();
    doc.add_layout_sheet(lsheet).unwrap();

    let graph_before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
    let layout_before = serde_json::to_value(&doc.layout_sheet(&lsid).unwrap().spec).unwrap();
    let mut failures = Vec::new();

    for (target_name, sid, is_layout) in [("graph", gsid.clone(), false), ("layout", lsid.clone(), true)] {
        let before = if is_layout { &layout_before } else { &graph_before };
        for &locale in &NUMERIC_TEST_LOCALES {
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            let _ = select_sheet_app_synced(&mut app, sid.as_str());
            let doc_snap = app.document().clone();
            assert!(app.canvas_dialogs.open_format_embedded_table(&doc_snap, &sid, 0));
            app.sync_views();

            // Apply + OK
            {
                let mut driver = make_guard_driver(app.clone());
                driver.run_settled();
                let apply_lbl = format!("FormatEmbeddedTable Apply [{target_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.apply", &apply_lbl) {
                    failures.push(e);
                } else {
                    let after = if is_layout {
                        serde_json::to_value(&driver.state().app.document().layout_sheet(&lsid).unwrap().spec).unwrap()
                    } else {
                        serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap()
                    };
                    if let Err(e) = check_json_identical(&apply_lbl, before, &after) {
                        failures.push(e);
                    }
                }
                let ok_lbl = format!("FormatEmbeddedTable OK [{target_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.ok", &ok_lbl) {
                    failures.push(e);
                } else {
                    let after = if is_layout {
                        serde_json::to_value(&driver.state().app.document().layout_sheet(&lsid).unwrap().spec).unwrap()
                    } else {
                        serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap()
                    };
                    if let Err(e) = check_json_identical(&ok_lbl, before, &after) {
                        failures.push(e);
                    }
                }
            }

            // Cancel
            {
                let mut driver = make_guard_driver(app);
                driver.run_settled();
                let cancel_lbl = format!("FormatEmbeddedTable Cancel [{target_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.cancel", &cancel_lbl) {
                    failures.push(e);
                } else {
                    let after = if is_layout {
                        serde_json::to_value(&driver.state().app.document().layout_sheet(&lsid).unwrap().spec).unwrap()
                    } else {
                        serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap()
                    };
                    if let Err(e) = check_json_identical(&cancel_lbl, before, &after) {
                        failures.push(e);
                    }
                }
            }
        }
    }

    assert_zero_failures("format_embedded_table_untouched", &failures);
}

#[test]
fn format_image_untouched_preserves_graph_and_layout_targets_including_unit_switches() {
    let mut doc = seed_all_table_archetypes_doc();
    let asset_id = seed_test_image_asset(&mut doc);

    let bounds = RectPt::new(-12.375, 24.625, 137.125, 91.875);
    let crop = CropInsetsPt { left_pt: 3.125, right_pt: 4.375, top_pt: 2.625, bottom_pt: 5.125 };
    let border = Some(ImageBorderSpec { width_pt: 1.75, color: Rgba8::rgba(12, 34, 56, 200), dash: LineDashStyle::DashDot });

    let mut gs = GraphSheet::new_uninitialized_for_data("g-img", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    gs.initialized = true;
    gs.spec.annotations.push(GraphAnnotation::EmbeddedImage {
        asset_id: asset_id.clone(),
        bounds_pt: bounds,
        rotation_deg: 17.35,
        lock_aspect_ratio: false,
        crop,
        border,
    });
    let gsid = gs.id.clone();
    doc.add_graph_sheet(gs).unwrap();

    let mut lspec = LayoutSpec::default();
    lspec.items.push(LayoutItem::EmbeddedImage {
        id: String::from("limg-1"),
        asset_id,
        bounds_pt: RectPt::new(18.5, 27.25, 118.0, 88.5),
        rotation_deg: -22.5,
        lock_aspect_ratio: true,
        crop,
        border: None,
        badge_override: Some(String::from("B")),
    });
    let lsheet = LayoutSheet::new("l-img", "Layout Image", lspec).unwrap();
    let lsid = lsheet.id.clone();
    doc.add_layout_sheet(lsheet).unwrap();

    let graph_before = serde_json::to_value(&doc.graph_sheet(&gsid).unwrap().spec).unwrap();
    let layout_before = serde_json::to_value(&doc.layout_sheet(&lsid).unwrap().spec).unwrap();
    let mut failures = Vec::new();

    for (target_name, sid, is_layout) in [("graph_bordered", gsid.clone(), false), ("layout_unbordered", lsid.clone(), true)] {
        let before = if is_layout { &layout_before } else { &graph_before };
        for &locale in &NUMERIC_TEST_LOCALES {
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            let _ = select_sheet_app_synced(&mut app, sid.as_str());
            let doc_snap = app.document().clone();
            assert!(app.canvas_dialogs.open_format_image(&doc_snap, &sid, 0));
            app.sync_views();

            // 1. Switch display units (pt -> mm -> cm -> in -> pt) and focus/blur width without editing, then Apply + OK.
            {
                let mut driver = make_guard_driver(app.clone());
                driver.run_settled();
                for unit_wid in ["format_image.unit.mm", "format_image.unit.cm", "format_image.unit.in", "format_image.unit.pt"] {
                    assert!(
                        try_click_modal_widget(&mut driver, unit_wid).expect("click format_image unit"),
                        "expected clickable unit widget `{unit_wid}`"
                    );
                }
                // Clicking into width_pt without typing (e.g. tabbing across fields) then clicking Apply/OK must not round saved width/height.
                assert!(
                    try_click_modal_widget(&mut driver, "format_image.width_pt").expect("focus width_pt"),
                    "expected clickable `format_image.width_pt`"
                );
                let apply_lbl = format!("FormatImage Apply [{target_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.apply", &apply_lbl) {
                    failures.push(e);
                } else {
                    let after = if is_layout {
                        serde_json::to_value(&driver.state().app.document().layout_sheet(&lsid).unwrap().spec).unwrap()
                    } else {
                        serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap()
                    };
                    if let Err(e) = check_json_identical(&apply_lbl, before, &after) {
                        failures.push(e);
                    }
                }
                let ok_lbl = format!("FormatImage OK [{target_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.ok", &ok_lbl) {
                    failures.push(e);
                } else {
                    let after = if is_layout {
                        serde_json::to_value(&driver.state().app.document().layout_sheet(&lsid).unwrap().spec).unwrap()
                    } else {
                        serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap()
                    };
                    if let Err(e) = check_json_identical(&ok_lbl, before, &after) {
                        failures.push(e);
                    }
                }
            }

            // 2. Cancel
            {
                let mut driver = make_guard_driver(app);
                driver.run_settled();
                let cancel_lbl = format!("FormatImage Cancel [{target_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.cancel", &cancel_lbl) {
                    failures.push(e);
                } else {
                    let after = if is_layout {
                        serde_json::to_value(&driver.state().app.document().layout_sheet(&lsid).unwrap().spec).unwrap()
                    } else {
                        serde_json::to_value(&driver.state().app.document().graph_sheet(&gsid).unwrap().spec).unwrap()
                    };
                    if let Err(e) = check_json_identical(&cancel_lbl, before, &after) {
                        failures.push(e);
                    }
                }
            }
        }
    }

    assert_zero_failures("format_image_untouched", &failures);
}

fn seed_step6_graph_modals_doc() -> ProjectDocument {
    let mut doc = seed_all_table_archetypes_doc();
    let rs_ok = make_result_sheet("res-anova-ok", "ds-col", Some("ANOVA OK"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    let rs_fail = make_result_sheet("res-anova-fail", "ds-col", Some("ANOVA Fail"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    doc.add_result_sheet(rs_ok).unwrap();
    doc.add_result_sheet(rs_fail).unwrap();
    let mut seeded = Session::from_document(doc);
    let _ = seeded.execute("project.recalculate", json!({})).expect("recalculate");
    let mut doc = seeded.document().clone();
    if let Some(rs) = doc.result_sheet_mut(&SheetId::new("res-anova-fail")) {
        rs.status = curvebook_doc::ResultStatus::Failed { code: curvebook_doc::ErrorCode::BadInput, message: String::from("Simulated failure") };
    }

    // Item 3: Diagnostic subkind -> parent card switching
    for (id, kind) in [
        ("g-diag-homo", GraphKind::Diagnostic(DiagnosticPlotKind::HomoscedasticityPlot)),
        ("g-diag-pcorr", GraphKind::Diagnostic(DiagnosticPlotKind::ParameterCorrelationHeatmap)),
        ("g-diag-gap", GraphKind::Diagnostic(DiagnosticPlotKind::GapStatisticPlot)),
    ] {
        let mut g = GraphSheet::new_uninitialized_for_data(id, doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
        g.initialized = true;
        g.spec.kind = kind;
        doc.add_graph_sheet(g).unwrap();
    }

    // Item 4: FormatSelectedPoints with 0.0 border_width_pt & non-default overrides
    let mut g_pts = GraphSheet::new_uninitialized_for_data("g-pts-s6", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    g_pts.initialized = true;
    g_pts.spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 0,
        subcol: None,
        color: Some(Rgba8::rgb(220, 38, 38)),
        symbol: Some(MarkerShape::Diamond),
        size_pt: Some(8.5),
        border_width_pt: Some(0.0),
        fill_color: Some(Rgba8::rgb(254, 202, 202)),
        fill_mode: Some(MarkerFillMode::SemiFilledTop),
        hidden: false,
    });
    doc.add_graph_sheet(g_pts).unwrap();

    // Item 7: PairwiseComparisons with failed CLD source, mixed brackets, and >UI-range CLD font/offset
    let mut g_pw = GraphSheet::new_uninitialized_for_data("g-pw-s6", doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
    g_pw.initialized = true;
    g_pw.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsAndCompactLetterDisplay;
    g_pw.spec.compact_letter_display = Some(CompactLetterDisplaySpec {
        result_sheet_id: SheetId::new("res-anova-fail"),
        alpha_override: Some(0.01),
        ordering: CldOrdering::AscendingMean,
        uppercase: true,
        font_size_pt: 36.0,
        offset_pt: Some(80.0),
        color: Rgba8::rgb(20, 40, 80),
    });
    g_pw.spec.comparisons = vec![
        PairwiseBracketSpec {
            result_sheet_id: SheetId::new("res-anova-ok"),
            group_a: 0,
            group_b: 1,
            style: curvebook_doc::BracketStyle::Square,
            label_mode: curvebook_doc::BracketLabelMode::Custom(String::from("p < 0.001")),
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 9.0,
            bracket_step_pt: None,
            cells: None,
        },
        PairwiseBracketSpec {
            result_sheet_id: SheetId::new("res-anova-ok"),
            group_a: 1,
            group_b: 2,
            style: curvebook_doc::BracketStyle::CurlyBrace,
            label_mode: curvebook_doc::BracketLabelMode::SummaryStars,
            hide_if_non_significant: false,
            stroke_width_pt: 1.25,
            font_size_pt: 10.0,
            bracket_step_pt: Some(14.0),
            cells: None,
        },
    ];
    doc.add_graph_sheet(g_pw).unwrap();

    // Item 8: BubblePlotInspector (`multivariate: None` + rich `Some(...)` for toggle-back)
    let mut g_mv_none = GraphSheet::new_uninitialized_for_data("g-mv-none", doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
    g_mv_none.initialized = true;
    g_mv_none.spec.kind = GraphKind::MultipleVariables;
    g_mv_none.spec.multivariate = None;
    doc.add_graph_sheet(g_mv_none).unwrap();

    let mut g_mv_rich = GraphSheet::new_uninitialized_for_data("g-mv-rich", doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
    g_mv_rich.initialized = true;
    g_mv_rich.spec.kind = GraphKind::MultipleVariables;
    g_mv_rich.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary {
            gdo: GraphicalDataObject::Violin {
                fill_color: Rgba8::rgba(120, 80, 200, 160),
                stroke_color: Rgba8::rgb(40, 20, 90),
                show_median_and_quartiles: true,
                clip_to_observed_range: true,
                half_violin_with_points: false,
            },
            y_error_bars: Some(ErrorBarSpec { metric: ErrorBarMetric::Sem, ..ErrorBarSpec::default() }),
        },
        x_column: 0,
        y_column: 2,
        color: ColorChannelMapping::continuous(3, ColorRamp::Named { id: ColormapId::Plasma, reversed: true }, Some((1.5, 9.5))),
        size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 2.25, max_radius_pt: 15.75 },
        label_column: Some(4),
        x_level_order_override: None,
        show_convex_hulls: true,
        show_confidence_ellipses: false,
    });
    doc.add_graph_sheet(g_mv_rich).unwrap();
    doc
}

/// Step 6 items 3, 4, 7, 8: diagnostic card switching, FormatSelectedPoints brushed fallback +
/// field clearing + 0pt border, PairwiseComparisons unavailable CLD + mixed brackets + out-of-range
/// CLD sizing, and BubblePlotInspector untouched `multivariate: None` + mode toggle-back retention.
#[test]
fn step6_graph_modals_diagnostic_points_pairwise_and_bubble_guards() {
    let doc = seed_step6_graph_modals_doc();
    let mut failures = Vec::new();
    let app = UiApp::from_session(Session::from_document(doc.clone()));
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    // Item 3: Click parent diagnostic card from diagnostic subkinds (#33 #4).
    for (sid, card, expected_kind) in [
        ("g-diag-homo", "graph_type.card.diag.residual", GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot)),
        ("g-diag-pcorr", "graph_type.card.diag.heatmap", GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap)),
        ("g-diag-gap", "graph_type.card.diag.dendrogram", GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram)),
    ] {
        ui_cmd(&mut driver.state_mut().app, "ui.changeGraphType.open", json!({ "sheet_id": sid })).unwrap();
        driver.run_settled();
        assert!(try_click_modal_widget(&mut driver, "graph_type.show_all").unwrap(), "show_all missing");
        assert!(try_click_modal_widget(&mut driver, card).unwrap(), "missing card `{card}`");
        click_modal_action(&mut driver, "modal.ok", &format!("S6 Diag switch {sid}")).unwrap();
        let got = driver.state().app.document().graph_sheet(&SheetId::new(sid)).unwrap().spec.kind;
        if got != expected_kind {
            failures.push(format!("S6 Diag switch {sid} -> {card}: got {got:?}, expected {expected_kind:?}"));
        }
    }

    // Item 4: Brushed fallback seeding + 0.0 border display + clearing a seeded field (#33 #5).
    {
        let sid = SheetId::new("g-pts-s6");
        let before = serde_json::to_value(&driver.state().app.document().graph_sheet(&sid).unwrap().spec).unwrap();
        driver.state_mut().app.brush_from_grid_cell(&SheetId::new("ds-xy"), curvebook_tools::GridCellCoord::new(0, 0, 0));
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_selected_points_with_subcols(&snap, &sid, Vec::new()));
        driver.run_settled();
        let shown_bw = driver.frame_meta().find_by_widget_id("fmt_pts.border").and_then(|e| e.value.as_ref()).and_then(|v| v["value"].as_f64());
        if shown_bw.is_none_or(|v| v.abs() > 1e-6) {
            failures.push(format!("S6 FormatPoints clamped 0.0 border_width_pt display: got {shown_bw:?}"));
        }
        if let Err(e) = click_modal_action(&mut driver, "modal.ok", "S6 FormatPoints brushed fallback untouched OK") {
            failures.push(e);
        } else {
            let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&sid).unwrap().spec).unwrap();
            if let Err(e) = check_json_identical("S6 FormatPoints brushed fallback", &before, &after) {
                failures.push(e);
            }
        }
        // Verify clearing a single seeded field emits Value::Null and clears it on commit.
        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_selected_points_with_subcols(&snap2, &sid, vec![(0, 0, None)]));
        driver.state_mut().app.canvas_dialogs.format_points.color = None;
        let clear_intent = driver.state().app.canvas_dialogs.format_points.build_commit_intent();
        if clear_intent.as_ref().and_then(|i| i.params.get("color")) != Some(&Value::Null) {
            failures.push(format!("S6 FormatPoints clearing seeded color did not emit null patch: {clear_intent:?}"));
        } else if let Some(intent) = clear_intent {
            driver.state_mut().app.execute_command(&intent.command_id, intent.params).unwrap();
            let ov = &driver.state().app.document().graph_sheet(&sid).unwrap().spec.point_overrides[0];
            if ov.color.is_some() || ov.symbol != Some(MarkerShape::Diamond) {
                failures.push(format!("S6 FormatPoints null patch failed to clear only color: {ov:?}"));
            }
        }
        driver.state_mut().app.canvas_dialogs.close_dialog();
        driver.run_settled();
    }

    // Item 7: PairwiseComparisons unavailable CLD result + out-of-range CLD font/offset + mixed brackets (#32 #2).
    {
        let sid = SheetId::new("g-pw-s6");
        let before = serde_json::to_value(&driver.state().app.document().graph_sheet(&sid).unwrap().spec).unwrap();
        let undo_before = driver.state().app.session().undo_depth();
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&snap, &sid));
        driver.run_settled();
        let shown_f =
            driver.frame_meta().find_by_widget_id("pairwise.cld_font_size").and_then(|e| e.value.as_ref()).and_then(|v| v["value"].as_f64());
        let shown_o = driver.frame_meta().find_by_widget_id("pairwise.cld_offset").and_then(|e| e.value.as_ref()).and_then(|v| v["value"].as_f64());
        if shown_f.is_none_or(|v| (v - 36.0).abs() > 1e-6) || shown_o.is_none_or(|v| (v - 80.0).abs() > 1e-6) {
            failures.push(format!("S6 Pairwise clamped out-of-range CLD font/offset: font={shown_f:?}, offset={shown_o:?}"));
        }
        click_modal_action(&mut driver, "modal.ok", "S6 Pairwise unavailable CLD untouched OK").unwrap();
        let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&sid).unwrap().spec).unwrap();
        if let Err(e) = check_json_identical("S6 Pairwise unavailable CLD", &before, &after) {
            failures.push(e);
        }
        if driver.state().app.session().undo_depth() != undo_before {
            failures.push(String::from("S6 Pairwise untouched OK pushed unexpected undo entry"));
        }

        // Now toggle ONLY hide_non_significant -> heterogeneous styles & Custom label MUST survive!
        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&snap2, &sid));
        driver.run_settled();
        assert!(try_click_modal_widget(&mut driver, "pairwise.hide_non_significant").unwrap());
        click_modal_action(&mut driver, "modal.ok", "S6 Pairwise hide_ns OK").unwrap();
        let cmp = &driver.state().app.document().graph_sheet(&sid).unwrap().spec.comparisons;
        if cmp[0].style != curvebook_doc::BracketStyle::Square
            || cmp[0].label_mode != curvebook_doc::BracketLabelMode::Custom(String::from("p < 0.001"))
            || !cmp[0].hide_if_non_significant
            || cmp[1].style != curvebook_doc::BracketStyle::CurlyBrace
            || cmp[1].label_mode != curvebook_doc::BracketLabelMode::SummaryStars
            || !cmp[1].hide_if_non_significant
        {
            failures.push(format!("S6 Pairwise toggling hide_ns clobbered heterogeneous brackets: {cmp:?}"));
        }

        // Also test CLD pointing to failed result when ZERO compatible results exist (`available_result_ids.is_empty()`).
        let mut no_compat_doc = doc.clone();
        no_compat_doc.result_sheets.retain(|r| r.id == SheetId::new("res-anova-fail"));
        let mut nc_driver = make_guard_driver(UiApp::from_session(Session::from_document(no_compat_doc)));
        let snap_nc = nc_driver.state().app.document().clone();
        assert!(nc_driver.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&snap_nc, &sid));
        nc_driver.run_settled();
        if let Err(e) = click_modal_action(&mut nc_driver, "modal.ok", "S6 Pairwise empty-available CLD OK") {
            failures.push(e);
        }
    }

    // Item 8: BubblePlotInspector untouched `multivariate: None` + mode toggle-back retention + 0 undo (#32 #3).
    {
        let sid_none = SheetId::new("g-mv-none");
        let undo_before = driver.state().app.session().undo_depth();
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_bubble_plot(&snap, &sid_none));
        driver.run_settled();
        click_modal_action(&mut driver, "modal.ok", "S6 BubblePlot None untouched OK").unwrap();
        if driver.state().app.document().graph_sheet(&sid_none).unwrap().spec.multivariate.is_some() {
            failures.push(String::from("S6 BubblePlot untouched OK materialized multivariate: Some(...) over None"));
        }
        if driver.state().app.session().undo_depth() != undo_before {
            failures.push(String::from("S6 BubblePlot None untouched OK pushed undo entry"));
        }

        let sid_rich = SheetId::new("g-mv-rich");
        let before_rich = serde_json::to_value(&driver.state().app.document().graph_sheet(&sid_rich).unwrap().spec).unwrap();
        let undo_rich = driver.state().app.session().undo_depth();
        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_bubble_plot(&snap2, &sid_rich));
        driver.run_settled();
        for wid in [
            "bubble.plot_mode.categorical_summary",
            "bubble.plot_mode.bubble_scatter",
            "bubble.plot_mode.categorical_summary",
            "bubble.color_mode.continuous",
            "bubble.color_mode.uniform",
            "bubble.color_mode.continuous",
            "bubble.size_variable",
            "bubble.size_variable",
        ] {
            assert!(try_click_modal_widget(&mut driver, wid).unwrap(), "missing bubble widget `{wid}`");
        }
        click_modal_action(&mut driver, "modal.ok", "S6 BubblePlot toggle-back OK").unwrap();
        let after_rich = serde_json::to_value(&driver.state().app.document().graph_sheet(&sid_rich).unwrap().spec).unwrap();
        if let Err(e) = check_json_identical("S6 BubblePlot toggle-back", &before_rich, &after_rich) {
            failures.push(e);
        }
        if driver.state().app.session().undo_depth() != undo_rich {
            failures.push(String::from("S6 BubblePlot toggle-back unchanged OK pushed undo entry"));
        }
    }

    assert_zero_failures("step6_graph_modals_diagnostic_points_pairwise_and_bubble_guards", &failures);
}
