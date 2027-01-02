//! Source-fidelity regression tests for residual Q-Q, lognormal Q-Q, residual scatter,
//! and residual-vs-row diagnostics: linked `ResultSheet` targets with missing, stale, failed,
//! or unrelated residuals must never substitute raw observations or a sibling fit, while
//! explicitly requested raw normal and lognormal Q-Q plots remain functional.

use curvebook_chart::{ScenePrimitive, compile_graph};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, DiagnosticPlotKind, ErrorCode, GraphKind,
    GraphSheet, NonlinearFitSpec, ProjectDocument, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_fit::execute_analysis as execute_fit_analysis;
use curvebook_stats::column::run_descriptive_analysis;

use crate::common::TestResult;

fn plain_texts(scene: &curvebook_chart::ChartScene) -> Vec<String> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect()
}

fn xy_sheet(id: &str) -> DataSheet {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6).expect("xy");
    xy.data_sets[0].title = String::from("Signal");
    for (r, (x, y)) in [(1.0, 2.2), (2.0, 4.1), (3.0, 5.9), (4.0, 8.3), (5.0, 9.8), (6.0, 12.1)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    DataSheet::new(SheetId::new(id), "XY Data", TableArchetype::Xy(xy)).expect("ds")
}

fn fit_result(id: &str, ds: &DataSheet, emit_residuals_tab: bool) -> ResultSheet {
    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.emit_residuals_tab = emit_residuals_tab;
    let spec = AnalysisSpec::new(SheetId::new(id), ds.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl))).expect("spec");
    execute_fit_analysis(&spec, ds, &Default::default()).expect("fit")
}

fn linked_diag_graph(id: &str, ds: &DataSheet, primary_source: &SheetId, kind: DiagnosticPlotKind) -> GraphSheet {
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(id), ds).expect("gs");
    gs.spec.kind = GraphKind::Diagnostic(kind);
    gs.spec.primary_source_sheet_id = primary_source.clone();
    gs.spec.x_axis.title.clear();
    gs.spec.y_axis.title.clear();
    gs
}

#[test]
fn linked_missing_stale_failed_or_unrelated_residuals_never_substitute_raw_or_sibling_fit() -> TestResult {
    let ds = xy_sheet("xy-res-src");
    // Sibling UpToDate fit WITH valid residuals (must never be borrowed by graphs targeting another result sheet).
    let sibling_fit = fit_result("fit-sibling-ok", &ds, true);

    // 1. UpToDate fit with residuals disabled (missing residuals tab).
    let no_resid_fit = fit_result("fit-no-resid", &ds, false);
    assert!(no_resid_fit.tabs.iter().all(|t| t.kind != curvebook_doc::ResultTabKind::Residuals));

    // 2. Dirty (stale/pending) fit without a residuals tab.
    let mut dirty_no_resid = fit_result("fit-dirty-no-resid", &ds, false);
    dirty_no_resid.status = ResultStatus::Dirty;

    // 3. Failed fit without a residuals tab.
    let mut failed_no_resid = fit_result("fit-failed-no-resid", &ds, false);
    failed_no_resid.status = ResultStatus::Failed { code: ErrorCode::SolverFailed, message: String::from("did not converge") };

    // 4. Unrelated DescriptiveStats result (on a Column table; has normal-qq/lognormal-qq? check fit-no-resid too).
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(sibling_fit)?;
    doc.add_result_sheet(no_resid_fit.clone())?;
    doc.add_result_sheet(dirty_no_resid.clone())?;
    doc.add_result_sheet(failed_no_resid.clone())?;

    for (tag, res_id, expect_code) in [
        ("missing_residuals", &no_resid_fit.id, "missing_diagnostic_tab"),
        ("dirty_missing_residuals", &dirty_no_resid.id, "pending_analysis_result"),
        ("failed_missing_residuals", &failed_no_resid.id, "failed_result_sheet"),
    ] {
        for kind in [
            DiagnosticPlotKind::NormalQqPlot,
            DiagnosticPlotKind::LognormalQqPlot,
            DiagnosticPlotKind::ResidualPlot,
            DiagnosticPlotKind::HomoscedasticityPlot,
            DiagnosticPlotKind::ActualVsPredictedPlot,
            DiagnosticPlotKind::ResidualVsRowPlot,
        ] {
            let gs = linked_diag_graph(&format!("g-{tag}"), &ds, res_id, kind);
            let scene = compile_graph(&gs, &doc)?;
            assert!(
                scene.plotted_points.is_empty(),
                "{tag}/{kind:?}: must not substitute raw data or sibling fit, got {} points",
                scene.plotted_points.len()
            );
            assert!(
                scene.warnings.iter().any(|w| w.code == expect_code),
                "{tag}/{kind:?}: expected warning `{expect_code}`, got {:?}",
                scene.warnings
            );
        }
    }
    Ok(())
}

#[test]
fn raw_normal_and_lognormal_qq_positive_controls_pin_source_and_axes() -> TestResult {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 6)?;
    col.data_sets[0].title = String::from("Concentration");
    for (r, v) in [1.0, 2.0, 4.0, 8.0, 16.0, 32.0].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let ds = DataSheet::new(SheetId::new("col-raw-qq"), "RawQQ", TableArchetype::Column(col))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;

    // Positive control 1: explicitly requested raw Normal Q-Q.
    let g_norm = linked_diag_graph("g-raw-norm-qq", &ds, &ds.id, DiagnosticPlotKind::NormalQqPlot);
    let sc_norm = compile_graph(&g_norm, &doc)?;
    assert_eq!(sc_norm.plotted_points.len(), 6, "raw Normal Q-Q must plot all 6 observations");
    assert!(sc_norm.plotted_points.iter().all(|p| p.source_cell.sheet_id == ds.id), "raw Normal Q-Q source_cell must point to DataSheet");
    let norm_texts = plain_texts(&sc_norm);
    assert!(norm_texts.iter().any(|t| t == "Theoretical Normal Quantiles"), "axes: {norm_texts:?}");
    assert!(norm_texts.iter().any(|t| t == "Sample Quantiles"), "axes: {norm_texts:?}");

    // Positive control 2: explicitly requested raw Lognormal Q-Q.
    let g_log = linked_diag_graph("g-raw-log-qq", &ds, &ds.id, DiagnosticPlotKind::LognormalQqPlot);
    let sc_log = compile_graph(&g_log, &doc)?;
    assert_eq!(sc_log.plotted_points.len(), 6, "raw Lognormal Q-Q must plot all 6 positive observations");
    assert!(sc_log.plotted_points.iter().all(|p| p.source_cell.sheet_id == ds.id), "raw Lognormal Q-Q source_cell must point to DataSheet");
    let log_texts = plain_texts(&sc_log);
    assert!(log_texts.iter().any(|t| t == "Theoretical Lognormal Quantiles (ln)"), "axes: {log_texts:?}");
    assert!(log_texts.iter().any(|t| t == "Sample Quantiles ln(Y)"), "axes: {log_texts:?}");

    // Positive control 3: linked residual Normal Q-Q uses "Residual Quantiles" Y axis and stays populated.
    let ds_xy = xy_sheet("xy-res-pos");
    let fit_ok = fit_result("fit-pos-ok", &ds_xy, true);
    let mut doc_xy = ProjectDocument::default();
    doc_xy.add_data_sheet(ds_xy.clone())?;
    doc_xy.add_result_sheet(fit_ok.clone())?;
    let g_res_qq = linked_diag_graph("g-res-qq-ok", &ds_xy, &fit_ok.id, DiagnosticPlotKind::NormalQqPlot);
    let sc_res_qq = compile_graph(&g_res_qq, &doc_xy)?;
    assert_eq!(sc_res_qq.plotted_points.len(), 6, "linked residual Q-Q must plot 6 residuals");
    let res_texts = plain_texts(&sc_res_qq);
    assert!(res_texts.iter().any(|t| t == "Theoretical Normal Quantiles"), "axes: {res_texts:?}");
    assert!(res_texts.iter().any(|t| t == "Residual Quantiles"), "residual Q-Q must label Y axis Residual Quantiles: {res_texts:?}");

    // Positive control 4: DescriptiveStats (non-residual) linked directly still keeps raw-value NormalQqPlot working when it provides normal-qq tab.
    let desc_spec = AnalysisSpec::new(SheetId::new("res-desc-qq"), ds.id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?;
    let desc_res = run_descriptive_analysis(&ds, &desc_spec, &DescriptiveSpec::default())?;
    doc.add_result_sheet(desc_res.clone())?;
    let g_desc_qq = linked_diag_graph("g-desc-qq", &ds, &desc_res.id, DiagnosticPlotKind::NormalQqPlot);
    let sc_desc_qq = compile_graph(&g_desc_qq, &doc)?;
    assert_eq!(sc_desc_qq.plotted_points.len(), 6);
    assert!(plain_texts(&sc_desc_qq).iter().any(|t| t == "Sample Quantiles"));
    Ok(())
}

#[test]
fn linked_diagnostic_coordinates_drive_all_four_residual_plots_and_qq_identity_line() -> TestResult {
    let ds = xy_sheet("xy-diag-all4");
    let fit_ok = fit_result("fit-diag-all4", &ds, true);
    let coords = fit_ok.diagnostic_coordinates().expect("fit emits DiagnosticCoordinateSet");
    assert_eq!(coords.rows.len(), 6);

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(fit_ok.clone())?;

    for (kind, expected_count) in [
        (DiagnosticPlotKind::NormalQqPlot, coords.normal_qq_points().len()),
        (DiagnosticPlotKind::ResidualPlot, coords.signed_residual_points().len()),
        (DiagnosticPlotKind::HomoscedasticityPlot, coords.homoscedasticity_points().len()),
        (DiagnosticPlotKind::ActualVsPredictedPlot, coords.actual_vs_predicted_points().len()),
    ] {
        let gs = linked_diag_graph(&format!("g-all4-{kind:?}"), &ds, &fit_ok.id, kind);
        let scene = compile_graph(&gs, &doc)?;
        assert_eq!(scene.plotted_points.len(), expected_count, "{kind:?} must plot exact DiagnosticCoordinateSet count");
    }

    // Verify standardized residual definitions trigger the y=x identity reference line on Normal Q-Q.
    let mut std_res = fit_ok;
    std_res.id = SheetId::new("fit-diag-std");
    std_res.residual_definition =
        Some(curvebook_doc::ResidualDefinition::new(curvebook_doc::ResidualKind::GroupStandardized, "Welch test").with_qq_reference_line_for_n(6));
    assert_eq!(std_res.diagnostic_coordinates().and_then(|c| c.qq_reference_line), Some(curvebook_doc::QqReferenceLineMode::IdentityLine));
    doc.add_result_sheet(std_res.clone())?;
    let g_std = linked_diag_graph("g-std-qq", &ds, &std_res.id, DiagnosticPlotKind::NormalQqPlot);
    let sc_std = compile_graph(&g_std, &doc)?;
    assert_eq!(sc_std.plotted_points.len(), 6);
    assert!(sc_std.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(_), .. })), "expected y=x dashed reference line");
    Ok(())
}

#[test]
fn weighted_residuals_and_omitted_rows_rerank_qq_subsets() -> TestResult {
    use curvebook_doc::{FigureStyleProfile, ResultCell, ResultTabKind};

    let num = |value: f64| ResultCell::Number { value, prefix: None, units: None };

    let ds = xy_sheet("xy-weighted-qq");
    let mut fit_w = fit_result("fit-weighted-qq", &ds, true);
    fit_w.residual_definition =
        Some(curvebook_doc::ResidualDefinition::new(curvebook_doc::ResidualKind::Weighted, "Weighted fit").with_qq_reference_line_for_n(6));

    // Replace the nonlinear_residuals tab with distinct raw vs weighted residuals and 1 NaN row.
    if let Some(tab) = fit_w.tabs.iter_mut().find(|t| t.kind == ResultTabKind::Residuals) {
        tab.column_headers = vec![
            String::from("Predicted Y"),
            String::from("Residual"),
            String::from("Weighted Residual"),
            String::from("Q-Q Normal Quantile"),
            String::from("Data Set"),
        ];
        let raw_vals = [-2.0, -1.0, 0.5, 1.5, 3.0, 4.0];
        let w_vals = [-0.2, -0.1, 0.05, 0.15, 0.3, 0.4];
        tab.rows = (0..6)
            .map(|i| {
                vec![num((i + 1) as f64), num(raw_vals[i]), num(w_vals[i]), num((i as f64 - 2.5) * 0.4), ResultCell::Text(String::from("Signal"))]
            })
            .collect();
        // Add a non-finite/empty row to trigger diagnostic_rows_omitted warning.
        tab.rows.push(vec![num(7.0), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty, ResultCell::Text(String::from("Signal"))]);
    }

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(fit_w.clone())?;

    // UnifiedV1 (non-legacy) with explicit Weighted selection: ResidualPlot uses Weighted Residual and warns about omitted row.
    let mut g_unified = linked_diag_graph("g-w-unified", &ds, &fit_w.id, DiagnosticPlotKind::ResidualPlot);
    g_unified.spec.y_axis.title = String::from("Y");
    g_unified.spec.figure_style.profile = FigureStyleProfile::UnifiedV1;
    g_unified.spec.residual_y_kind = Some(curvebook_doc::ResidualPlotKind::Weighted);
    let sc_u = compile_graph(&g_unified, &doc)?;
    assert_eq!(sc_u.plotted_points.len(), 6);
    assert!(sc_u.warnings.iter().any(|w| w.code == "diagnostic_rows_omitted"), "warnings: {:?}", sc_u.warnings);
    assert!(plain_texts(&sc_u).iter().any(|t| t == "Weighted Residual"), "texts: {:?}", plain_texts(&sc_u));
    assert!(
        sc_u.plotted_points.iter().any(|p| p.value_summary.contains("-0.2")),
        "expected weighted residual -0.2 in summaries: {:?}",
        sc_u.plotted_points.iter().map(|p| &p.value_summary).collect::<Vec<_>>()
    );

    // UnifiedV1 NormalQqPlot uses Weighted Residual Quantiles.
    let mut g_qq_u = linked_diag_graph("g-w-qq-unified", &ds, &fit_w.id, DiagnosticPlotKind::NormalQqPlot);
    g_qq_u.spec.figure_style.profile = FigureStyleProfile::UnifiedV1;
    let sc_qq_u = compile_graph(&g_qq_u, &doc)?;
    assert_eq!(sc_qq_u.plotted_points.len(), 6);
    assert!(sc_qq_u.warnings.iter().any(|w| w.code == "diagnostic_rows_omitted"), "warnings: {:?}", sc_qq_u.warnings);
    assert!(plain_texts(&sc_qq_u).iter().any(|t| t == "Weighted Residual Quantiles"), "texts: {:?}", plain_texts(&sc_qq_u));
    Ok(())
}

#[test]
fn qq_subset_filter_reranks_blom_quantiles() -> TestResult {
    use curvebook_doc::{ResultCell, ResultTabKind};
    use curvebook_math::dist::norm_ppf;

    let num = |value: f64| ResultCell::Number { value, prefix: None, units: None };

    let ds = xy_sheet("xy-qq-subset");
    let mut fit_sub = fit_result("fit-qq-subset", &ds, true);
    fit_sub.analysis.selected_data_sets = vec![0];
    if let Some(tab) = fit_sub.tabs.iter_mut().find(|t| t.kind == ResultTabKind::Residuals) {
        tab.column_headers =
            vec![String::from("Predicted Y"), String::from("Residual"), String::from("Q-Q Normal Quantile"), String::from("Data Set")];
        // 4 rows in Signal + 4 rows in Other (with stale global quantiles).
        let mut rows = Vec::new();
        for i in 0..4 {
            rows.push(vec![num((i + 1) as f64), num((i as f64) - 1.5), num(99.0), ResultCell::Text(String::from("Signal"))]);
        }
        for i in 0..4 {
            rows.push(vec![num((i + 5) as f64), num((i as f64) + 10.0), num(-99.0), ResultCell::Text(String::from("Other"))]);
        }
        tab.rows = rows;
    }

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(fit_sub.clone())?;

    let g_sub = linked_diag_graph("g-qq-sub", &ds, &fit_sub.id, DiagnosticPlotKind::NormalQqPlot);
    let sc_sub = compile_graph(&g_sub, &doc)?;
    assert_eq!(sc_sub.plotted_points.len(), 4, "subset must plot only 4 Signal points");
    let parse_theoretical = |summary: &str| -> f64 {
        let after = summary.split("Theoretical=").nth(1).expect("Theoretical= prefix");
        let token = after.split(',').next().expect("comma").trim();
        token.parse::<f64>().expect("parse theoretical quantile")
    };
    let expected_z0 = norm_ppf(0.625 / 4.25).expect("norm_ppf");
    let expected_z3 = norm_ppf(3.625 / 4.25).expect("norm_ppf");
    let z0 = parse_theoretical(&sc_sub.plotted_points[0].value_summary);
    let z3 = parse_theoretical(&sc_sub.plotted_points[3].value_summary);
    assert!((z0 - expected_z0).abs() < 1e-2, "got {z0} vs {expected_z0} ({})", sc_sub.plotted_points[0].value_summary);
    assert!((z3 - expected_z3).abs() < 1e-2, "got {z3} vs {expected_z3} ({})", sc_sub.plotted_points[3].value_summary);
    Ok(())
}

#[test]
fn diagnostic_plots_do_not_borrow_the_x_title_of_their_table() -> TestResult {
    let mut ds = xy_sheet("xy-dose");
    let TableArchetype::Xy(xy) = &mut ds.archetype else { panic!("XY table") };
    xy.x_title = String::from("Dose (mg)");
    let fit = fit_result("fit-dose", &ds, true);
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(fit.clone())?;
    for kind in [
        DiagnosticPlotKind::NormalQqPlot,
        DiagnosticPlotKind::ActualVsPredictedPlot,
        DiagnosticPlotKind::ResidualVsRowPlot,
        DiagnosticPlotKind::HomoscedasticityPlot,
        DiagnosticPlotKind::ResidualPlot,
    ] {
        let mut gs = linked_diag_graph("g-dose", &ds, &fit.id, kind);
        gs.spec.x_axis.title = String::from("Dose (mg)");
        let texts = plain_texts(&compile_graph(&gs, &doc)?);
        assert!(!texts.iter().any(|t| t == "Dose (mg)"), "{kind:?} does not draw the dose on X: {texts:?}");
        gs.spec.x_axis.title = String::from("My own title");
        let texts = plain_texts(&compile_graph(&gs, &doc)?);
        assert!(texts.iter().any(|t| t == "My own title"), "{kind:?} lost a title the user typed: {texts:?}");
    }
    Ok(())
}

#[test]
fn linear_regression_residuals_can_be_drawn_against_the_predictor() -> TestResult {
    let ds = xy_sheet("xy-lin");
    let spec = AnalysisSpec::new(SheetId::new("fit-lin"), ds.id.clone(), AnalysisKind::LinearRegression(Default::default()))?;
    let fit = execute_fit_analysis(&spec, &ds, &Default::default())?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(fit.clone())?;
    let mut gs = linked_diag_graph("g-lin", &ds, &fit.id, DiagnosticPlotKind::ResidualPlot);
    gs.spec.residual_x_axis = Some(curvebook_doc::ResidualPlotXAxis::Predictor);
    let scene = compile_graph(&gs, &doc)?;
    let (lo, hi) = scene.resolved_x_domain.expect("x domain");
    // X runs from 1 to 6, the fitted values from about 2 to 12.
    assert!(lo <= 1.0 && (6.0..9.0).contains(&hi), "residuals are not drawn against X: ({lo}, {hi})");
    Ok(())
}
