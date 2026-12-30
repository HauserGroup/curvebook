//! Regression tests for verified scientific-chart gap audit findings (`GAP-02-01`..`GAP-02-13` and `GAP-06-03`).
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use curvebook_chart::compile_graph;
use curvebook_chart::scene::{ChartScene, PathCmd, ScenePrimitive};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AxisScale, BlandAltmanSpec, BracketLabelMode, BracketStyle, Cell, ClusterDistance, ClusterLinkage,
    ColorChannelMapping, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, DiagnosticPlotKind, GlmFamily, GlmSpec, GraphKind, GraphSheet,
    GraphSpec, GraphicalDataObject, GroupedArrangement, GroupedTable, HeatmapLabelSpec, MultipleRowTestsSpec, MultipleVariablesTable,
    MultiplicityMethod, MultiplicitySpec, MultivariateGraphEncoding, MultivariatePlotMode, MultivariateSpec, NonlinearFitSpec, OneWayAnovaSpec,
    OneWayMethod, PairwiseBracketSpec, PairwiseComparisonRecord, ParameterRule, ParameterScope, ProjectDocument, ResultCell, ResultSheet,
    ResultStatus, ResultTabKind, RocCiMethod, RocSpec, SheetId, SizeChannelMapping, SubcolumnMode, SurvivalAnalysisSpec, SurvivalTable,
    TableArchetype, VariableRole, WhiskerMethod, XyTable,
};
use curvebook_fit::execute_analysis as execute_fit_analysis;
use curvebook_palette::{MarkerStyle, PaletteId, Rgba8};
use curvebook_stats::multivariate::run_multivariate_analysis;
use curvebook_stats::regression::run_glm_analysis;
use curvebook_stats::roc::run_roc_analysis;
use curvebook_stats::survival::run_survival_analysis;
use curvebook_stats::two_group::{run_bland_altman_analysis, run_multiple_row_t_tests_analysis};
use curvebook_testkit::oracle::CaseFile;

use super::common::{
    TestResult, all_points_finite, assert_warning_codes, col_sheet, doc_with_sheets, graph_for, mv_num_sheet, scene_texts as plain_texts,
    xy_single_sheet,
};

fn forest_meta_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/chart/tests/oracles/forest_meta_oracles.json", include_str!("../oracles/forest_meta_oracles.json"))
        .expect("load forest meta-analysis oracles")
}

fn legacy_chart_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/chart/tests/oracles/chart_diagnostics.json", include_str!("../oracles/chart_diagnostics.json"))
        .expect("load legacy chart oracles")
}

fn censor_tick_x_coords(scene: &ChartScene) -> Vec<f64> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() == 2 => {
                match (path.commands.first(), path.commands.get(1)) {
                    (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) if (a.x - b.x).abs() < 1e-6 && ((b.y - a.y).abs() - 7.0).abs() < 0.5 => {
                        Some(a.x)
                    }
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

fn km_spec_default() -> SurvivalAnalysisSpec {
    SurvivalAnalysisSpec::KaplanMeier {
        asymmetrical_greenwood_ci: false,
        log_rank_mantel_cox: false,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        multiplicity: MultiplicitySpec::default(),
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
    }
}

fn compile_result_km_for_obs(obs: &[(f64, u8)]) -> TestResult<(ChartScene, f64)> {
    let mut surv = SurvivalTable::new(1, obs.len())?;
    surv.cohorts[0].title = String::from("Arm A");
    for (r, &(t, st)) in obs.iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(f64::from(st));
    }
    let ds = DataSheet::new(SheetId::new("surv-ds"), "Survival", TableArchetype::Survival(surv))?;
    let km_spec = km_spec_default();
    let mut an_spec = AnalysisSpec::new(SheetId::new("km-res"), ds.id.clone(), AnalysisKind::Survival(km_spec.clone()))?;
    an_spec.selected_data_sets = vec![0];
    let res = run_survival_analysis(&ds, &an_spec, &km_spec)?;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res.clone())?;

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-km"), &ds)?;
    gs.spec.kind = GraphKind::Survival;
    gs.spec.primary_source_sheet_id = res.id;
    gs.spec.x_axis.segments[0].min = Some(0.0);
    let max_x = 10.0;
    gs.spec.x_axis.segments[0].max = Some(max_x);
    let scene = compile_graph(&gs, &doc)?;
    Ok((scene, max_x))
}

#[test]
fn gap_02_01_result_sourced_km_censor_tick_placement() -> TestResult {
    // 1. Events at t=1, 1, 2 (0 censored) -> must draw 0 censor ticks.
    let (sc_events_only, _) = compile_result_km_for_obs(&[(1.0, 1), (1.0, 1), (2.0, 1)])?;
    assert_eq!(censor_tick_x_coords(&sc_events_only).len(), 0, "zero censored subjects must produce zero censor ticks");

    // 2. Censor at t=1 before 2 events at t=2 -> must draw 1 censor tick at t=1.0 (not t=2.0).
    let (sc_early_censor, max_x) = compile_result_km_for_obs(&[(1.0, 0), (2.0, 1), (2.0, 1)])?;
    let ticks_early = censor_tick_x_coords(&sc_early_censor);
    assert_eq!(ticks_early.len(), 1, "expected 1 censor tick at t=1, got {ticks_early:?}");
    let expected_x_t1 = sc_early_censor.plot_rect_pt.x + (1.0 / max_x) * sc_early_censor.plot_rect_pt.width;
    assert!((ticks_early[0] - expected_x_t1).abs() <= 0.5, "censor tick x={} must match t=1.0 (expected {expected_x_t1})", ticks_early[0]);

    // 3. End-of-study censoring at last row (event at t=1, 2 censors at t=5) -> 1 tick at t=5.0.
    let (sc_eos, max_x_eos) = compile_result_km_for_obs(&[(1.0, 1), (5.0, 0), (5.0, 0)])?;
    let ticks_eos = censor_tick_x_coords(&sc_eos);
    assert_eq!(ticks_eos.len(), 1, "end-of-study censoring at last row must emit a tick: {ticks_eos:?}");
    let expected_x_t5 = sc_eos.plot_rect_pt.x + (5.0 / max_x_eos) * sc_eos.plot_rect_pt.width;
    assert!((ticks_eos[0] - expected_x_t5).abs() <= 0.5, "end-of-study censor tick x={} must match t=5.0 (expected {expected_x_t5})", ticks_eos[0]);

    // 4. Simultaneous event + censor at t=2 before event at t=4 -> 1 tick at t=2.0.
    let (sc_tied, max_x_tied) = compile_result_km_for_obs(&[(2.0, 1), (2.0, 0), (4.0, 1)])?;
    let ticks_tied = censor_tick_x_coords(&sc_tied);
    assert_eq!(ticks_tied.len(), 1, "tied event+censor at t=2 must emit 1 tick: {ticks_tied:?}");
    let expected_x_t2 = sc_tied.plot_rect_pt.x + (2.0 / max_x_tied) * sc_tied.plot_rect_pt.width;
    assert!((ticks_tied[0] - expected_x_t2).abs() <= 0.5);
    Ok(())
}

pub(super) fn build_cox_mv_sheet() -> TestResult<DataSheet> {
    mv_num_sheet(
        "cox-mv",
        "CoxMV",
        &["Time", "Status", "Dose", "Age"],
        &[
            &[2.0, 1.0, 1.0, 62.0],
            &[3.0, 1.0, 1.0, 65.0],
            &[4.0, 1.0, 1.0, 68.0],
            &[5.0, 1.0, 0.0, 58.0],
            &[6.0, 1.0, 1.0, 60.0],
            &[7.0, 0.0, 1.0, 55.0],
            &[8.0, 1.0, 0.0, 54.0],
            &[10.0, 1.0, 0.0, 51.0],
            &[12.0, 0.0, 0.0, 48.0],
            &[14.0, 1.0, 0.0, 49.0],
            &[16.0, 0.0, 0.0, 45.0],
            &[18.0, 0.0, 0.0, 43.0],
        ],
    )
}

pub(super) fn cox_spec_two_predictors() -> SurvivalAnalysisSpec {
    SurvivalAnalysisSpec::CoxProportionalHazards {
        time_column: 0,
        status_column: 1,
        predictor_columns: vec![2, 3],
        reference_levels: Vec::new(),
        tie_method: curvebook_doc::CoxTieMethod::Efron,
        formula: None,
        covariate_profiles: Vec::new(),
        nested_comparison: None,
        emit_cox_snell_residuals: false,
        ci_method: Default::default(),
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
    }
}

#[test]
fn gap_02_02_forest_plot_selects_ratio_columns_ahead_of_beta() -> TestResult {
    // 1. Cox PH (headers: ["beta", "SE", "Wald z", "P value", "Hazard Ratio", "95% CI (HR)", "Schoenfeld P"])
    let ds = build_cox_mv_sheet()?;
    let cox_spec = cox_spec_two_predictors();
    let an = AnalysisSpec::new(SheetId::new("res-cox"), ds.id.clone(), AnalysisKind::Survival(cox_spec.clone()))?;
    let res = run_survival_analysis(&ds, &an, &cox_spec)?;
    let cox_tab = res.tabs.iter().find(|t| t.kind == ResultTabKind::ParametersAndConfidenceIntervals).expect("cox params tab");
    let hr_col = cox_tab.column_headers.iter().position(|h| h == "Hazard Ratio").expect("HR col");
    let expected_hr0 = match cox_tab.rows[0][hr_col] {
        ResultCell::Number { value, .. } => value,
        _ => panic!("expected numeric HR"),
    };
    let doc = doc_with_sheets(vec![ds.clone()], vec![res.clone()])?;

    for src in [res.id.clone(), ds.id.clone()] {
        let mut gs = graph_for("g-cox-forest", &ds, src, GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot))?;
        gs.spec.x_axis.segments[0].scale = AxisScale::Log10;
        let scene = compile_graph(&gs, &doc)?;
        assert!(all_points_finite(&scene));
        assert!(
            !scene.warnings.iter().any(|w| w.code == "invalid_forest_interval"),
            "Cox forest plot must pair Hazard Ratio with HR CI without invalid_forest_interval: {:?}",
            scene.warnings
        );
        let texts = plain_texts(&scene);
        assert!(texts.iter().any(|t| t == "Dose"), "expected covariate row label 'Dose': {texts:?}");
        assert!(texts.iter().any(|t| t == "Age"), "expected covariate row label 'Age': {texts:?}");
        let hr_str = format!("{expected_hr0:.2} [");
        assert!(
            texts.iter().any(|t| t.starts_with(&hr_str)),
            "expected CI label starting with Hazard Ratio '{hr_str}', not log-scale beta; got {texts:?}"
        );
        assert!(!texts.iter().any(|t| t.contains("Study 1")), "must not fall back to raw MV rows: {texts:?}");
    }

    // 2. Logistic GLM (Odds Ratio) and 3. Poisson GLM (Rate Ratio)
    type GlmForestCase<'a> = (&'a str, &'a str, GlmFamily, &'a str, &'a str, &'a str, &'a [&'a [f64]]);
    let glm_cases: [GlmForestCase<'_>; 2] = [
        (
            "log-mv",
            "res-log",
            GlmFamily::Logistic,
            "Outcome",
            "Biomarker",
            "Odds Ratio",
            &[&[0.0, 0.2], &[0.0, 0.5], &[0.0, 0.9], &[0.0, 1.1], &[0.0, 1.4], &[1.0, 1.2], &[1.0, 1.8], &[1.0, 2.3], &[1.0, 2.7], &[1.0, 3.1]],
        ),
        (
            "pois-mv",
            "res-pois",
            GlmFamily::Poisson,
            "Events",
            "Exposure",
            "Rate Ratio",
            &[&[2.0, 0.0], &[3.0, 0.5], &[5.0, 1.0], &[7.0, 1.5], &[11.0, 2.0], &[16.0, 2.5], &[22.0, 3.0], &[30.0, 3.5]],
        ),
    ];
    for (ds_id, res_id, family, y_col, x_col, ratio_header, rows) in glm_cases {
        let ds_glm = mv_num_sheet(ds_id, ds_id, &[y_col, x_col], rows)?;
        let glm_spec = GlmSpec { family, response_column: 0, predictor_columns: vec![1], compute_vif: false, ..Default::default() };
        let an_glm = AnalysisSpec::new(SheetId::new(res_id), ds_glm.id.clone(), AnalysisKind::GeneralizedLinearModel(glm_spec.clone()))?;
        let res_glm = run_glm_analysis(&ds_glm, &an_glm, &glm_spec)?;
        let tab = res_glm.tabs.iter().find(|t| t.kind == ResultTabKind::ParametersAndConfidenceIntervals).expect("glm tab");
        let ratio_col = tab.column_headers.iter().position(|h| h == ratio_header).expect("ratio col");
        let expected_ratio = match tab.rows[1][ratio_col] {
            ResultCell::Number { value, .. } => value,
            _ => panic!("expected numeric {ratio_header}"),
        };
        let doc_glm = doc_with_sheets(vec![ds_glm.clone()], vec![res_glm.clone()])?;
        let gs_glm = graph_for("g-glm-forest", &ds_glm, res_glm.id, GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot))?;
        let sc_glm = compile_graph(&gs_glm, &doc_glm)?;
        assert!(!sc_glm.warnings.iter().any(|w| w.code == "invalid_forest_interval"), "warnings: {:?}", sc_glm.warnings);
        let prefix = format!("{expected_ratio:.2} [");
        assert!(
            plain_texts(&sc_glm).iter().any(|t| t.starts_with(&prefix)),
            "expected {ratio_header} '{prefix}' in {family:?} forest plot: {:?}",
            plain_texts(&sc_glm)
        );
    }
    Ok(())
}

#[test]
fn gap_02_03_km_legend_rename_preserves_at_risk_and_censor_ticks() -> TestResult {
    let mut surv = SurvivalTable::new(2, 6)?;
    surv.cohorts[0].title = String::from("Placebo");
    surv.cohorts[1].title = String::from("Drug");
    for (r, (t, s0, s1)) in [(1.0, 1, 0), (2.0, 0, 1), (3.0, 1, 0), (4.0, 0, 1), (5.0, 1, 0), (6.0, 0, 0)].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(f64::from(s0));
        surv.cohorts[1].cells[r][0] = Cell::number(f64::from(s1));
    }
    let ds = DataSheet::new(SheetId::new("surv-ren"), "SurvRename", TableArchetype::Survival(surv))?;
    let km_spec = km_spec_default();
    let mut an = AnalysisSpec::new(SheetId::new("res-km-ren"), ds.id.clone(), AnalysisKind::Survival(km_spec.clone()))?;
    an.selected_data_sets = vec![0, 1];
    let res = run_survival_analysis(&ds, &an, &km_spec)?;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res.clone())?;

    let mut gs_orig = GraphSheet::new_uninitialized_for_data(SheetId::new("g-km-orig"), &ds)?;
    gs_orig.spec.kind = GraphKind::Survival;
    gs_orig.spec.primary_source_sheet_id = res.id.clone();
    gs_orig.spec.survival_number_at_risk = true;
    let sc_orig = compile_graph(&gs_orig, &doc)?;

    let mut gs_ren = gs_orig.clone();
    gs_ren.spec.series[0].legend_label = Some(String::from("Vehicle (Renamed)"));
    gs_ren.spec.series[1].legend_label = Some(String::from("Active Arm (Renamed)"));
    let sc_ren = compile_graph(&gs_ren, &doc)?;

    let orig_ticks = censor_tick_x_coords(&sc_orig);
    let ren_ticks = censor_tick_x_coords(&sc_ren);
    assert!(!orig_ticks.is_empty(), "baseline result-sourced KM must have censor ticks");
    assert_eq!(ren_ticks.len(), orig_ticks.len(), "renaming legend must preserve all censor ticks");

    let ren_texts = plain_texts(&sc_ren);
    assert!(ren_texts.iter().any(|t| t == "Number at risk"), "NAR header must remain visible after renaming");
    assert!(ren_texts.iter().any(|t| t == "Vehicle (Renamed)"));
    assert!(ren_texts.iter().any(|t| t == "Active Arm (Renamed)"));
    let nar_counts_orig: Vec<String> = sc_orig
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t)
                if t.anchor_pt.y > sc_orig.plot_rect_pt.bottom() + 45.0 && t.rich.plain_text().chars().all(|c| c.is_ascii_digit()) =>
            {
                Some(t.rich.plain_text())
            }
            _ => None,
        })
        .collect();
    let nar_counts_ren: Vec<String> = sc_ren
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t)
                if t.anchor_pt.y > sc_ren.plot_rect_pt.bottom() + 45.0 && t.rich.plain_text().chars().all(|c| c.is_ascii_digit()) =>
            {
                Some(t.rich.plain_text())
            }
            _ => None,
        })
        .collect();
    assert!(!nar_counts_orig.is_empty());
    assert_eq!(nar_counts_ren, nar_counts_orig, "NAR counts must stay identical after legend rename");
    Ok(())
}

#[test]
fn gap_02_04_forest_pooled_diamond_off_for_covariate_tables() -> TestResult {
    // 1. General MultipleVariables table defaults forest_show_pooled_diamond = false.
    let mut mv = MultipleVariablesTable::new(3, 8)?;
    mv.variables[0].title = String::from("Response");
    mv.variables[1].title = String::from("Age");
    mv.variables[2].title = String::from("Dose");
    for r in 0..8 {
        let age = 20.0 + (r as f64) * 5.0;
        let dose = ((r % 3) as f64) * 10.0 + 1.0;
        let y = 5.0 + 0.4 * age + 1.8 * dose + if r % 2 == 0 { 0.5 } else { -0.5 };
        mv.variables[0].cells[r] = Cell::number(y);
        mv.variables[1].cells[r] = Cell::number(age);
        mv.variables[2].cells[r] = Cell::number(dose);
    }
    let ds = DataSheet::new(SheetId::new("mlr-mv"), "MLR", TableArchetype::MultipleVariables(mv))?;
    let default_spec = GraphSpec::default_for_data_sheet(&ds);
    assert!(!default_spec.forest_show_pooled_diamond, "non-meta-analysis MultipleVariables table must default forest_show_pooled_diamond = false");

    // 2. Multiple Linear Regression (GlmFamily::Gaussian) forest plot omits Pooled (FE) by default,
    //    and suppresses + warns even if a legacy spec has forest_show_pooled_diamond = true.
    let glm_spec = GlmSpec {
        family: GlmFamily::Linear,
        response_column: 0,
        predictor_columns: vec![1, 2],
        reference_levels: Vec::new(),
        compute_vif: false,
        ..Default::default()
    };
    let an = AnalysisSpec::new(SheetId::new("res-mlr"), ds.id.clone(), AnalysisKind::GeneralizedLinearModel(glm_spec.clone()))?;
    let res = run_glm_analysis(&ds, &an, &glm_spec)?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res.clone())?;

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mlr-for"), &ds)?;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs.spec.primary_source_sheet_id = res.id;
    let sc_default = compile_graph(&gs, &doc)?;
    let default_texts = plain_texts(&sc_default);
    assert!(!default_texts.iter().any(|t| t.contains("Pooled")), "MLR forest plot must not render Pooled (FE) by default");
    // What IS plotted: one row per regression coefficient with its estimate and 95% CI.
    let oracles = legacy_chart_oracles();
    let age_idx = default_texts.iter().position(|t| t == "Age").expect("forest row label Age missing");
    let dose_idx = default_texts.iter().position(|t| t == "Dose").expect("forest row label Dose missing");
    oracles.assert_case(
        "forest_mlr_covariate_ci_labels",
        &[("age_ci_label", default_texts[age_idx + 1].as_str().into()), ("dose_ci_label", default_texts[dose_idx + 1].as_str().into())],
    );

    gs.spec.forest_show_pooled_diamond = true;
    let sc_forced = compile_graph(&gs, &doc)?;
    assert!(
        !plain_texts(&sc_forced).iter().any(|t| t.contains("Pooled")),
        "heterogeneous regression covariates must never be pooled into a FE diamond"
    );
    assert!(
        sc_forced.warnings.iter().any(|w| w.code == "pooled_diamond_suppressed_for_covariates"),
        "expected pooled_diamond_suppressed_for_covariates warning, got {:?}",
        sc_forced.warnings
    );

    // 3. Degenerate zero-width CI on a study-level forest plot warns instead of 1e12 weight explosion.
    let mut grp = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 2)?;
    grp.row_titles = vec![String::from("Study 1"), String::from("ZeroWidth")];
    grp.data_sets[0].cells[0] = vec![Cell::number(1.0), Cell::number(0.5), Cell::number(1.5)];
    grp.data_sets[0].cells[1] = vec![Cell::number(5.0), Cell::number(5.0), Cell::number(5.0)];
    let ds_g = DataSheet::new(SheetId::new("deg-for"), "DegFor", TableArchetype::Grouped(grp))?;
    let mut doc_g = ProjectDocument::default();
    doc_g.add_data_sheet(ds_g.clone())?;
    let mut gs_g = GraphSheet::new_uninitialized_for_data(SheetId::new("g-deg"), &ds_g)?;
    gs_g.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs_g.spec.forest_show_pooled_diamond = true;
    let sc_deg = compile_graph(&gs_g, &doc_g)?;
    assert!(
        sc_deg.warnings.iter().any(|w| w.code == "pooled_diamond_degenerate_ci"),
        "degenerate zero-width CI must warn instead of collapsing pool onto 1e12 weight: {:?}",
        sc_deg.warnings
    );
    assert!(!plain_texts(&sc_deg).iter().any(|t| t.contains("Pooled")));
    Ok(())
}

#[test]
fn gap_02_05_multivariate_unassigned_categorical_color_isolated_from_group_zero() -> TestResult {
    let mut mv = MultipleVariablesTable::new(3, 8)?;
    mv.variables[0].title = String::from("X");
    mv.variables[1].title = String::from("Y");
    mv.variables[2].title = String::from("Group");
    mv.variables[2].lock_role(VariableRole::Categorical);
    // Group 0 ("Alpha") tightly clustered in [1..3, 1..3]
    for (r, (x, y)) in [(1.0, 1.0), (2.0, 2.5), (3.0, 1.5)].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(x);
        mv.variables[1].cells[r] = Cell::number(y);
        mv.variables[2].cells[r] = Cell::text("Alpha");
    }
    // Group 1 ("Beta") in [6..8, 6..8]
    for (i, (x, y)) in [(6.0, 6.0), (7.0, 7.5), (8.0, 6.5)].into_iter().enumerate() {
        let r = 3 + i;
        mv.variables[0].cells[r] = Cell::number(x);
        mv.variables[1].cells[r] = Cell::number(y);
        mv.variables[2].cells[r] = Cell::text("Beta");
    }
    // Row 6: blank categorical color at far corner (80, 80)
    mv.variables[0].cells[6] = Cell::number(80.0);
    mv.variables[1].cells[6] = Cell::number(80.0);
    mv.variables[2].cells[6] = Cell::empty();
    // Row 7: excluded categorical color cell at far corner (90, 90)
    mv.variables[0].cells[7] = Cell::number(90.0);
    mv.variables[1].cells[7] = Cell::number(90.0);
    let mut excl = Cell::text("Beta");
    excl.excluded = true;
    mv.variables[2].cells[7] = excl;

    let ds = DataSheet::new(SheetId::new("mv-unassigned"), "MV", TableArchetype::MultipleVariables(mv))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv-u"), &ds)?;
    gs.spec.kind = GraphKind::MultipleVariables;
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Categorical { column: 2, palette: PaletteId::OkabeIto, level_order_override: None },
        size: SizeChannelMapping::Constant { radius_pt: 4.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: true,
        show_confidence_ellipses: true,
    });

    let scene = compile_graph(&gs, &doc)?;
    assert!(
        scene.warnings.iter().any(|w| w.code == "unassigned_categorical_color"),
        "blank/excluded categorical color cells must emit unassigned_categorical_color warning: {:?}",
        scene.warnings
    );

    // Unassigned rows (6 and 7) must NOT have Alpha's series_label.
    let unassigned_meta: Vec<_> = scene.plotted_points.iter().filter(|p| p.source_cell.row >= 6).collect();
    assert_eq!(unassigned_meta.len(), 2);
    assert!(unassigned_meta.iter().all(|p| p.series_label == "Unassigned"), "got {unassigned_meta:?}");
    assert!(plain_texts(&scene).iter().any(|t| t == "Unassigned"), "Unassigned legend entry expected");

    // Group 0 ("Alpha") hull & ellipse must stay inside Alpha's screen region, far left of (80, 80).
    let alpha_color = PaletteId::OkabeIto.color_at(0);
    let max_alpha_pt_x = scene.plotted_points.iter().filter(|p| p.series_label == "Alpha").map(|p| p.center_pt.x).fold(f64::NEG_INFINITY, f64::max);
    let min_unassigned_x = unassigned_meta.iter().map(|p| p.center_pt.x).fold(f64::INFINITY, f64::min);
    assert!(min_unassigned_x > max_alpha_pt_x + 50.0);

    let alpha_hull_max_x = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: Some(_), clip: Some(_) }
                if f.color.r == alpha_color.r && f.color.g == alpha_color.g && f.color.b == alpha_color.b && f.color.a == 34 =>
            {
                let mut mx = f64::NEG_INFINITY;
                for cmd in &path.commands {
                    if let PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) = *cmd {
                        mx = mx.max(pt.x);
                    }
                }
                Some(mx)
            }
            _ => None,
        })
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        alpha_hull_max_x.is_finite() && alpha_hull_max_x <= max_alpha_pt_x + 1.0,
        "Group 0 convex hull ({alpha_hull_max_x}) must not include unassigned points near {min_unassigned_x}"
    );
    Ok(())
}

#[test]
fn gap_02_06_contingency_manual_y_max_100_or_1_preserves_raw_counts() -> TestResult {
    let mut cont = ContingencyTable::new(2, 2)?;
    cont.row_titles = vec![String::from("Group A"), String::from("Group B")];
    cont.data_sets[0].title = String::from("Pos");
    cont.data_sets[1].title = String::from("Neg");
    cont.data_sets[0].cells[0][0] = Cell::number(15.0);
    cont.data_sets[1].cells[0][0] = Cell::number(25.0); // row sum = 40
    cont.data_sets[0].cells[1][0] = Cell::number(10.0);
    cont.data_sets[1].cells[1][0] = Cell::number(30.0); // row sum = 40
    let ds = DataSheet::new(SheetId::new("cont-100"), "Cont", TableArchetype::Contingency(cont))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cont-count"), &ds)?;
    gs.spec.kind = GraphKind::Contingency;
    gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
    gs.spec.y_axis.title = String::from("Count");
    gs.spec.y_axis.segments[0].min = Some(0.0);
    gs.spec.y_axis.segments[0].max = Some(100.0);
    let scene_count = compile_graph(&gs, &doc)?;

    // Topmost bar edge for raw counts (sum=40 on [0, 100]) must sit at 40% of plot height (NOT 100%).
    let min_bar_y = scene_count
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } => path
                .commands
                .iter()
                .filter_map(|c| match *c {
                    PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.y),
                    _ => None,
                })
                .reduce(f64::min),
            _ => None,
        })
        .reduce(f64::min)
        .expect("stacked bar rects");
    let expected_y_40 = scene_count.plot_rect_pt.bottom() - 0.40 * scene_count.plot_rect_pt.height;
    assert!(
        (min_bar_y - expected_y_40).abs() <= 1.0,
        "Count chart with manual y_max=100 must keep raw count 40 (y={expected_y_40}), not normalize to 100% (got y={min_bar_y})"
    );

    // Also verify manual y_max = 1.0 on a Count chart preserves raw counts (count=1 stays at 1.0, not normalized to 0.5).
    let mut gs_one = gs.clone();
    gs_one.spec.grouped_arrangement = GroupedArrangement::Interleaved;
    gs_one.spec.y_axis.segments[0].max = Some(1.0);
    let mut cont1 = ContingencyTable::new(2, 1)?;
    cont1.data_sets[0].cells[0][0] = Cell::number(1.0);
    cont1.data_sets[1].cells[0][0] = Cell::number(1.0); // row sum = 2 -> proportion would be 0.5
    let ds1 = DataSheet::new(SheetId::new("cont-1"), "Cont1", TableArchetype::Contingency(cont1))?;
    doc.add_data_sheet(ds1.clone())?;
    gs_one.spec.primary_source_sheet_id = ds1.id;
    let scene_one = compile_graph(&gs_one, &doc)?;
    let min_one_y = scene_one
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } => path
                .commands
                .iter()
                .filter_map(|c| match *c {
                    PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.y),
                    _ => None,
                })
                .reduce(f64::min),
            _ => None,
        })
        .reduce(f64::min)
        .expect("interleaved count=1 bars");
    assert!(
        (min_one_y - scene_one.plot_rect_pt.y).abs() <= 1.0,
        "Count chart with manual y_max=1.0 must keep raw count 1.0 at plot top y={}, not normalize to 0.5 (got {min_one_y})",
        scene_one.plot_rect_pt.y
    );

    // Explicit "Percent (%)" title still normalizes stacked rows to 100.
    let mut gs_pct = gs;
    gs_pct.spec.y_axis.title = String::from("Percent (%)");
    let scene_pct = compile_graph(&gs_pct, &doc)?;
    let min_pct_y = scene_pct
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } => path
                .commands
                .iter()
                .filter_map(|c| match *c {
                    PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.y),
                    _ => None,
                })
                .reduce(f64::min),
            _ => None,
        })
        .reduce(f64::min)
        .expect("pct stacked bars");
    assert!(
        (min_pct_y - scene_pct.plot_rect_pt.y).abs() <= 1.0,
        "Percent (%) stacked contingency chart must normalize to 100% (y={}, got {min_pct_y})",
        scene_pct.plot_rect_pt.y
    );
    Ok(())
}

#[test]
fn gap_02_07_superimposed_layout_large_slot_count_compiles() -> TestResult {
    // Functional check only; the wall-clock budget lives in `tests/chart_sci_perf.rs`
    // (`gap_02_07_perf_superimposed_layout_compiles_within_budget`, performance stage).
    let nrows = 2_500;
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, nrows)?;
    for r in 0..nrows {
        grp.data_sets[0].cells[r][0] = Cell::number(((r % 50) + 10) as f64);
        grp.data_sets[1].cells[r][0] = Cell::number(((r % 30) + 5) as f64);
    }
    let ds = DataSheet::new(SheetId::new("sup-big"), "SupBig", TableArchetype::Grouped(grp))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;

    for orient in [curvebook_doc::CartesianOrientation::Vertical, curvebook_doc::CartesianOrientation::Horizontal] {
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-sup"), &ds)?;
        gs.spec.kind = GraphKind::Grouped;
        gs.spec.grouped_arrangement = GroupedArrangement::Superimposed;
        gs.spec.orientation = orient;
        for s in &mut gs.spec.series {
            s.y_error_bars = None;
            if let GraphicalDataObject::BarWithReplicates { replicate_overlay, .. } = &mut s.gdo {
                *replicate_overlay = None;
            }
        }
        let scene = compile_graph(&gs, &doc)?;
        assert!(all_points_finite(&scene));
    }
    Ok(())
}

#[test]
fn gap_02_08_before_after_missing_cells_keep_slot_extents_aligned() -> TestResult {
    // 3-column table: Before (col 0), Mid (col 1), After (col 2).
    // Row 0 is missing in Before, peaks at 100.0 in Mid, and is 20.0 in After.
    // A bracket between Mid and After must sit strictly above Mid's 100.0 point (smaller y_pt).
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 2)?;
    col.data_sets[0].title = String::from("Before");
    col.data_sets[1].title = String::from("Mid");
    col.data_sets[2].title = String::from("After");
    col.data_sets[0].cells[0][0] = Cell::empty();
    col.data_sets[1].cells[0][0] = Cell::number(100.0);
    col.data_sets[2].cells[0][0] = Cell::number(20.0);
    col.data_sets[0].cells[1][0] = Cell::number(10.0);
    col.data_sets[1].cells[1][0] = Cell::number(15.0);
    col.data_sets[2].cells[1][0] = Cell::number(25.0);

    let ds = DataSheet::new(SheetId::new("ba-miss"), "BAMiss", TableArchetype::Column(col))?;
    let mut res = ResultSheet::new(AnalysisSpec::new(SheetId::new("res-ba-p"), ds.id.clone(), AnalysisKind::OneWayAnova(Default::default()))?)?;
    res.status = ResultStatus::UpToDate;
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 1,
        group_b: 2,
        label_a: String::from("Mid"),
        label_b: String::from("After"),
        estimate_diff: Some(40.0),
        raw_p_or_q: 0.001,
        is_fdr_q: false,
        significant: true,
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res.clone())?;

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ba-miss"), &ds)?;
    for s in &mut gs.spec.series {
        s.gdo =
            GraphicalDataObject::BeforeAfterLines { marker: Some(MarkerStyle::default()), line_color: Rgba8::rgb(40, 80, 160), stroke_width_pt: 1.2 };
    }
    gs.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: res.id,
        group_a: 1,
        group_b: 2,
        style: BracketStyle::default(),
        label_mode: BracketLabelMode::Custom(String::from("Mid-After-Bracket")),
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: Some(14.0),
        cells: None,
    });

    let scene = compile_graph(&gs, &doc)?;
    let mid_peak_y = scene.plotted_points.iter().find(|p| p.source_cell.col == 1 && p.source_cell.row == 0).expect("Mid row 0 point").center_pt.y;
    let bracket_label_y = scene
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "Mid-After-Bracket" => Some(t.anchor_pt.y),
            _ => None,
        })
        .expect("bracket text");
    assert!(
        bracket_label_y < mid_peak_y,
        "bracket label y={bracket_label_y} must sit strictly above Mid peak y={mid_peak_y} (slot extent must not shift onto Before)"
    );

    // Also verify pre-summarized multi-column Grouped Before/After with missing col 0 keeps col 1 extent aligned.
    let mut grp = GroupedTable::new(SubcolumnMode::MeanSdN, 3, 1)?;
    grp.row_titles = vec![String::from("Week 1")];
    grp.data_sets[0].title = String::from("Ctrl");
    grp.data_sets[1].title = String::from("Low");
    grp.data_sets[2].title = String::from("High");
    // Ctrl missing, Low = 90.0 (peak), High = 20.0
    grp.data_sets[0].cells[0] = vec![Cell::empty(), Cell::empty(), Cell::empty()];
    grp.data_sets[1].cells[0] = vec![Cell::number(90.0), Cell::number(2.0), Cell::number(4.0)];
    grp.data_sets[2].cells[0] = vec![Cell::number(20.0), Cell::number(2.0), Cell::number(4.0)];
    let ds_g = DataSheet::new(SheetId::new("g-ba-pre"), "GBAPre", TableArchetype::Grouped(grp))?;
    let mut res_g = ResultSheet::new(AnalysisSpec::new(SheetId::new("res-gba"), ds_g.id.clone(), AnalysisKind::OneWayAnova(Default::default()))?)?;
    res_g.status = ResultStatus::UpToDate;
    res_g.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 1,
        group_b: 2,
        label_a: String::from("Low:Week 1"),
        label_b: String::from("High:Week 1"),
        estimate_diff: Some(70.0),
        raw_p_or_q: 0.001,
        is_fdr_q: false,
        significant: true,
    });
    let mut doc_g = ProjectDocument::default();
    doc_g.add_data_sheet(ds_g.clone())?;
    doc_g.add_result_sheet(res_g.clone())?;
    let mut gs_g = GraphSheet::new_uninitialized_for_data(SheetId::new("g-gba"), &ds_g)?;
    gs_g.spec.kind = GraphKind::Grouped;
    gs_g.spec.grouped_arrangement = GroupedArrangement::Interleaved;
    for s in &mut gs_g.spec.series {
        s.gdo =
            GraphicalDataObject::BeforeAfterLines { marker: Some(MarkerStyle::default()), line_color: Rgba8::rgb(40, 80, 160), stroke_width_pt: 1.2 };
    }
    gs_g.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: res_g.id,
        group_a: 1,
        group_b: 2,
        style: BracketStyle::default(),
        label_mode: BracketLabelMode::Custom(String::from("Low-High-Bracket")),
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: Some(14.0),
        cells: None,
    });
    let sc_g = compile_graph(&gs_g, &doc_g)?;
    let low_peak_y = sc_g.plotted_points.iter().find(|p| p.source_cell.col == 1).expect("Low point").center_pt.y;
    let grp_bracket_y = sc_g
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "Low-High-Bracket" => Some(t.anchor_pt.y),
            _ => None,
        })
        .expect("grouped bracket text");
    assert!(grp_bracket_y < low_peak_y, "pre-summarized grouped bracket y={grp_bracket_y} must sit strictly above Low peak y={low_peak_y}");
    Ok(())
}

#[test]
fn gap_02_09_presummarized_box_and_violin_avoid_fabricated_kde_and_iqr() -> TestResult {
    // ColumnTable pre-summarized parametric modes (MeanSdN, MeanSemN, MeanCvN)
    // and GroupedTable parametric/limit modes (MeanSdN, MeanSemN, MeanCvN, MeanLowHigh).
    let check_non_iqr_sheet = |label: &str, ds: &DataSheet| -> TestResult {
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone())?;

        // 1. Violin over PreSummarized must warn and emit NO multi-vertex KDE contour.
        let mut gs_v = GraphSheet::new_uninitialized_for_data(SheetId::new("g-v"), ds)?;
        gs_v.spec.series[0].gdo = GraphicalDataObject::Violin {
            fill_color: Rgba8::rgb(100, 150, 200),
            stroke_color: Rgba8::BLACK,
            clip_to_observed_range: false,
            show_median_and_quartiles: true,
            half_violin_with_points: false,
        };
        let sc_v = compile_graph(&gs_v, &doc)?;
        assert!(
            sc_v.warnings.iter().any(|w| w.code == "violin_unsupported_pre_summarized"),
            "{label} Violin must emit violin_unsupported_pre_summarized: {:?}",
            sc_v.warnings
        );
        let has_kde = sc_v.primitives.iter().any(|p| {
            matches!(p, ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } if path.commands.len() > 10 && matches!(path.commands.last(), Some(PathCmd::Close)))
        });
        assert!(!has_kde, "{label} Violin must never fabricate a KDE polygon from 3 summary values");

        // 2. BoxAndWhisker over parametric/limit PreSummarized must warn and emit NO IQR box rect.
        let mut gs_b = GraphSheet::new_uninitialized_for_data(SheetId::new("g-b"), ds)?;
        gs_b.spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            fill_color: Rgba8::rgb(120, 160, 210),
            stroke_color: Rgba8::BLACK,
            show_outliers: true,
            show_all_points: false,
        };
        let sc_b = compile_graph(&gs_b, &doc)?;
        assert!(
            sc_b.warnings.iter().any(|w| w.code == "boxplot_unsupported_pre_summarized"),
            "{label} BoxAndWhisker must emit boxplot_unsupported_pre_summarized: {:?}",
            sc_b.warnings
        );
        let has_box_rect = sc_b.primitives.iter().any(|p| {
            matches!(p, ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } if path.commands.len() == 5 && matches!(path.commands.last(), Some(PathCmd::Close)))
        });
        assert!(!has_box_rect, "{label} BoxAndWhisker must not draw an IQR-looking box rectangle");
        Ok(())
    };

    for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN] {
        let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, mode, 1, 1)?;
        col.data_sets[0].cells[0] = vec![Cell::number(20.0), Cell::number(3.0), Cell::number(5.0)];
        let ds = DataSheet::new(SheetId::new("pre-col"), "Pre", TableArchetype::Column(col))?;
        check_non_iqr_sheet(&format!("Column/{mode:?}"), &ds)?;
    }

    for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN, SubcolumnMode::MeanLowHigh] {
        let mut grp = GroupedTable::new(mode, 1, 1)?;
        grp.data_sets[0].cells[0] = match mode {
            SubcolumnMode::MeanLowHigh => vec![Cell::number(20.0), Cell::number(25.0), Cell::number(15.0)],
            _ => vec![Cell::number(20.0), Cell::number(3.0), Cell::number(5.0)],
        };
        let ds = DataSheet::new(SheetId::new("pre-grp"), "PreGrp", TableArchetype::Grouped(grp))?;
        check_non_iqr_sheet(&format!("Grouped/{mode:?}"), &ds)?;
    }

    // MedianIqr (Grouped): BoxAndWhisker draws exact Q1..Q3 box cleanly; Violin still warns and emits no KDE.
    let mut grp_iqr = GroupedTable::new(SubcolumnMode::MedianIqr, 1, 1)?;
    grp_iqr.data_sets[0].cells[0] = vec![Cell::number(20.0), Cell::number(15.0), Cell::number(26.0)];
    let ds_iqr = DataSheet::new(SheetId::new("iqr-grp"), "IQR", TableArchetype::Grouped(grp_iqr))?;
    let mut doc_iqr = ProjectDocument::default();
    doc_iqr.add_data_sheet(ds_iqr.clone())?;
    let mut gs_iqr_box = GraphSheet::new_uninitialized_for_data(SheetId::new("g-iqr-b"), &ds_iqr)?;
    gs_iqr_box.spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
        whiskers: WhiskerMethod::MinToMax,
        fill_color: Rgba8::rgb(120, 160, 210),
        stroke_color: Rgba8::BLACK,
        show_outliers: false,
        show_all_points: false,
    };
    let sc_iqr_box = compile_graph(&gs_iqr_box, &doc_iqr)?;
    assert!(!sc_iqr_box.warnings.iter().any(|w| w.code == "boxplot_unsupported_pre_summarized"));

    let mut gs_iqr_vio = GraphSheet::new_uninitialized_for_data(SheetId::new("g-iqr-v"), &ds_iqr)?;
    gs_iqr_vio.spec.series[0].gdo = GraphicalDataObject::Violin {
        fill_color: Rgba8::rgb(100, 150, 200),
        stroke_color: Rgba8::BLACK,
        clip_to_observed_range: false,
        show_median_and_quartiles: true,
        half_violin_with_points: false,
    };
    let sc_iqr_vio = compile_graph(&gs_iqr_vio, &doc_iqr)?;
    assert!(sc_iqr_vio.warnings.iter().any(|w| w.code == "violin_unsupported_pre_summarized"));
    let iqr_has_kde = sc_iqr_vio.primitives.iter().any(|p| {
        matches!(p, ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } if path.commands.len() > 10 && matches!(path.commands.last(), Some(PathCmd::Close)))
    });
    assert!(!iqr_has_kde, "MedianIqr Violin must never fabricate a KDE polygon");
    Ok(())
}

#[test]
fn gap_02_10_survival_invalid_cohort_emits_warning() -> TestResult {
    let mut surv = SurvivalTable::new(2, 3)?;
    surv.cohorts[0].title = String::from("ValidArm");
    surv.cohorts[1].title = String::from("BrokenArm");
    for (r, t) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(1.0);
        surv.cohorts[1].cells[r][0] = Cell::number(1.0);
    }
    // Invalid status code `2.0` on BrokenArm triggers cohort_observations Err.
    surv.cohorts[1].cells[1][0] = Cell::number(2.0);

    let ds = DataSheet::new(SheetId::new("surv-bad"), "SurvBad", TableArchetype::Survival(surv))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-surv-bad"), &ds)?;
    let scene = compile_graph(&gs, &doc)?;
    assert!(
        scene.warnings.iter().any(|w| w.code == "invalid_survival_cohort" && w.message.contains("BrokenArm")),
        "invalid survival cohort must emit invalid_survival_cohort warning: {:?}",
        scene.warnings
    );
    // Valid cohort still rendered!
    assert!(plain_texts(&scene).iter().any(|t| t == "ValidArm"));
    Ok(())
}

#[test]
fn gap_02_11_volcano_respects_significant_flag_and_difference_units() -> TestResult {
    // MultipleRowTTests with small significant differences (|diff| = 0.35 < 1.0) and a large
    // non-significant row.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 3)?;
    grp.row_titles = vec![String::from("SmallUp"), String::from("SmallDown"), String::from("NoisyNS")];
    grp.data_sets[0].title = String::from("Treated");
    grp.data_sets[1].title = String::from("Control");
    // Row 0: Treated ~ 10.35, Control ~ 10.00 -> diff = +0.35, tiny SD -> highly significant
    for (s, (a, b)) in [(10.34, 9.99), (10.36, 10.01), (10.35, 10.00), (10.35, 10.00)].into_iter().enumerate() {
        grp.data_sets[0].cells[0][s] = Cell::number(a);
        grp.data_sets[1].cells[0][s] = Cell::number(b);
    }
    // Row 1: Treated ~ 9.70, Control ~ 10.00 -> diff = -0.30, tiny SD -> highly significant
    for (s, (a, b)) in [(9.69, 10.01), (9.71, 9.99), (9.70, 10.00), (9.70, 10.00)].into_iter().enumerate() {
        grp.data_sets[0].cells[1][s] = Cell::number(a);
        grp.data_sets[1].cells[1][s] = Cell::number(b);
    }
    // Row 2: large mean diff ~ +2.0 but huge variance -> NOT significant
    for (s, (a, b)) in [(2.0, 0.0), (22.0, 20.0), (12.0, 10.0), (12.0, 10.0)].into_iter().enumerate() {
        grp.data_sets[0].cells[2][s] = Cell::number(a);
        grp.data_sets[1].cells[2][s] = Cell::number(b);
    }

    let ds = DataSheet::new(SheetId::new("mr-vol"), "MRVol", TableArchetype::Grouped(grp))?;
    let mr_spec = MultipleRowTestsSpec {
        paired: false,
        nonparametric: false,
        assume_equal_sd: false,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::BenjaminiHochbergFdr,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
        ..Default::default()
    };
    let an = AnalysisSpec::new(SheetId::new("res-mr-vol"), ds.id.clone(), AnalysisKind::MultipleRowTTests(mr_spec.clone()))?;
    let res = run_multiple_row_t_tests_analysis(&ds, &an, &mr_spec)?;
    assert!(res.pairwise_comparisons[0].significant, "SmallUp must be significant");
    assert!(res.pairwise_comparisons[1].significant, "SmallDown must be significant");
    assert!(!res.pairwise_comparisons[2].significant, "NoisyNS must not be significant");

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-vol-diff"), &ds)?;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gs.spec.primary_source_sheet_id = res.id;
    let scene = compile_graph(&gs, &doc)?;

    let texts = plain_texts(&scene);
    assert!(texts.contains(&String::from("SmallUp")), "significant |diff|=0.35 discovery label must be shown: {texts:?}");
    assert!(texts.contains(&String::from("SmallDown")), "significant |diff|=0.30 discovery label must be shown: {texts:?}");
    assert!(!texts.contains(&String::from("NoisyNS")), "non-significant row label must stay hidden: {texts:?}");

    // Check value_summary uses "Difference=" rather than hardcoded "log2FC=".
    assert_eq!(scene.plotted_points.len(), 3);
    assert!(
        scene.plotted_points.iter().all(|p| p.value_summary.starts_with("Difference=") && !p.value_summary.contains("log2FC")),
        "MultipleRowTTests volcano value_summary must report Difference=, got {:?}",
        scene.plotted_points.iter().map(|p| &p.value_summary).collect::<Vec<_>>()
    );

    // Verify colored Up (orange) and Down (blue) markers exist for SmallUp / SmallDown.
    let has_up =
        scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), clip: Some(_), .. } if f.color == Rgba8::rgb(213, 94, 0)));
    let has_down =
        scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), clip: Some(_), .. } if f.color == Rgba8::rgb(0, 114, 178)));
    assert!(has_up && has_down, "both Up and Down significant small-difference points must be colored");
    Ok(())
}

#[test]
fn gap_02_12_nonlinear_residuals_dataset_column_and_filtering() -> TestResult {
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 6)?;
    xy.data_sets[0].title = String::from("Drug A");
    xy.data_sets[1].title = String::from("Drug B");
    for r in 0..6 {
        let x = (r + 1) as f64;
        xy.x_cells[r][0] = Cell::number(x);
        if r < 5 {
            xy.data_sets[0].cells[r][0] = Cell::number(2.0 * x + 1.0 + if r % 2 == 0 { 0.1 } else { -0.1 });
        }
        xy.data_sets[1].cells[r][0] = Cell::number(2.0 * x + 5.0 + if r % 2 == 0 { -0.2 } else { 0.2 });
    }
    let ds = DataSheet::new(SheetId::new("nl-multi"), "MultiNL", TableArchetype::Xy(xy))?;
    let mut nl_spec = NonlinearFitSpec::new("straight_line");
    nl_spec.emit_residuals_tab = true;
    nl_spec.parameter_rules.push(ParameterRule {
        name: String::from("Slope"),
        scope: ParameterScope::SharedGlobal,
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    });
    let an = AnalysisSpec::new(SheetId::new("res-nl-multi"), ds.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl_spec)))?;
    let fit_res = execute_fit_analysis(&an, &ds, &Default::default())?;

    let resid_tab = fit_res.tabs.iter().find(|t| t.id == "nonlinear_residuals").expect("nonlinear_residuals tab");
    assert_eq!(resid_tab.column_headers.first().map(String::as_str), Some("Predicted Y"));
    let ds_col = resid_tab.column_headers.iter().position(|h| h == "Data Set").expect("Data Set column");
    assert_eq!(resid_tab.rows.len(), 11);
    assert_eq!(resid_tab.rows.iter().filter(|r| matches!(r.get(ds_col), Some(ResultCell::Text(s)) if s == "Drug A")).count(), 5);
    assert_eq!(resid_tab.rows.iter().filter(|r| matches!(r.get(ds_col), Some(ResultCell::Text(s)) if s == "Drug B")).count(), 6);

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(fit_res.clone())?;

    for (ds_idx, expected_n) in [(0_usize, 5_usize), (1_usize, 6_usize)] {
        for kind in [DiagnosticPlotKind::ResidualPlot, DiagnosticPlotKind::NormalQqPlot] {
            let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-nl-{ds_idx}")), &ds)?;
            gs.spec.kind = GraphKind::Diagnostic(kind);
            gs.spec.primary_source_sheet_id = fit_res.id.clone();
            gs.spec.series.truncate(1);
            gs.spec.series[0].data_set_index = ds_idx;
            let scene = compile_graph(&gs, &doc)?;
            assert_eq!(scene.plotted_points.len(), expected_n, "{kind:?} ds={ds_idx} must filter to {expected_n} points");
            assert!(
                scene.plotted_points.iter().all(|p| p.source_cell.sheet_id == ds.id && p.source_cell.col == ds_idx),
                "drill-back SourceCellId col must match selected data set {ds_idx}: {:?}",
                scene.plotted_points
            );
            let mut rows: Vec<usize> = scene.plotted_points.iter().map(|p| p.source_cell.row).collect();
            rows.sort_unstable();
            assert_eq!(rows, (0..expected_n).collect::<Vec<_>>(), "drill-back rows must match 0..{expected_n}");
        }
    }

    // Legacy fallback: strip the "Data Set" column to simulate a saved pre-fix table.
    let mut legacy_res = fit_res;
    if let Some(tab) = legacy_res.tabs.iter_mut().find(|t| t.id == "nonlinear_residuals") {
        let _ = tab.column_headers.pop();
        for row in &mut tab.rows {
            let _ = row.pop();
        }
    }
    let mut doc_legacy = ProjectDocument::default();
    doc_legacy.add_data_sheet(ds.clone())?;
    doc_legacy.add_result_sheet(legacy_res.clone())?;
    let mut gs_leg = GraphSheet::new_uninitialized_for_data(SheetId::new("g-leg-1"), &ds)?;
    gs_leg.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot);
    gs_leg.spec.primary_source_sheet_id = legacy_res.id;
    gs_leg.spec.series.truncate(1);
    gs_leg.spec.series[0].data_set_index = 1;
    let sc_leg = compile_graph(&gs_leg, &doc_legacy)?;
    assert_eq!(sc_leg.plotted_points.len(), 6, "legacy residual table without Data Set col must still filter by row label prefix");
    assert!(sc_leg.plotted_points.iter().all(|p| p.source_cell.col == 1));
    Ok(())
}

#[test]
fn gap_02_13_heatmap_enforces_rendering_budget_and_warns() -> TestResult {
    // The wall-clock budget lives in `tests/chart_sci_perf.rs` (`gap_02_13_perf_capped_heatmap_compiles_within_budget`).
    let nrows = 4_000;
    let ncols = 10;
    let mut mv = MultipleVariablesTable::new(ncols, nrows)?;
    for (c, var) in mv.variables.iter_mut().enumerate() {
        var.title = format!("V{c}");
        for (r, cell) in var.cells.iter_mut().enumerate() {
            *cell = Cell::number(((r + c) % 100) as f64);
        }
    }
    let ds = DataSheet::new(SheetId::new("hm-huge"), "HugeHM", TableArchetype::MultipleVariables(mv))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hm-huge"), &ds)?;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    gs.spec.heatmap_labels = HeatmapLabelSpec { annotate_cells: true, ..HeatmapLabelSpec::default() };

    let scene = compile_graph(&gs, &doc)?;
    assert!(all_points_finite(&scene));
    assert!(
        scene.warnings.iter().any(|w| w.code == "heatmap_cell_budget_exceeded"),
        "expected heatmap_cell_budget_exceeded warning: {:?}",
        scene.warnings
    );
    assert!(
        scene.warnings.iter().any(|w| w.code == "heatmap_cell_annotations_capped"),
        "expected heatmap_cell_annotations_capped warning: {:?}",
        scene.warnings
    );
    assert!(scene.primitives.len() <= 35_000, "heatmap primitives must stay strictly bounded, got {}", scene.primitives.len());
    Ok(())
}

/// Checks the `GAP-01-07` log10-axis Kaplan-Meier scene for three events at t = 1, 2, 3.
fn assert_log10_km_three_event_scene(scene: &ChartScene) {
    // Raw cohort events at t = 1, 2, 3 (n = 3, no censoring): S = 2/3, 1/3, 0 at those times
    // (Kaplan & Meier 1958 product limit). On the log10 axis [0.5, 10] the fraction of the plot width
    // for time t is (log10 t - log10 0.5) / (log10 10 - log10 0.5).
    let r = scene.plot_rect_pt;
    let x_at = |t: f64| r.x + (t.log10() - 0.5_f64.log10()) / (10.0_f64.log10() - 0.5_f64.log10()) * r.width;
    let y_at = |s: f64| r.bottom() - s * r.height;
    let step_pts: Vec<(f64, f64)> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() >= 4 => Some(path),
            _ => None,
        })
        .flat_map(|path| {
            path.commands.iter().filter_map(|c| match *c {
                PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some((pt.x, pt.y)),
                _ => None,
            })
        })
        .collect();
    for (t, surv) in [(1.0, 2.0 / 3.0), (2.0, 1.0 / 3.0), (3.0, 0.0)] {
        assert!(
            step_pts.iter().any(|&(x, y)| (x - x_at(t)).abs() <= 0.01 && (y - y_at(surv)).abs() <= 0.01),
            "KM step to S={surv} at t={t} missing on the log axis: {step_pts:?}"
        );
    }
    // Major ticks sit on the two decades (1 and 10); with `minor_ticks_per_interval = 0` a Log10
    // axis keeps the conventional 2..9 x 10^k minor ticks (`R0.36`), which are drawn shorter.
    let x_ticks: Vec<(f64, f64)> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, clip: None, .. } => match (path.commands.first(), path.commands.get(1), path.commands.len()) {
                (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b)), 2)
                    if (a.x - b.x).abs() < 1e-9 && (a.y - r.bottom()).abs() < 1e-9 && b.y > a.y =>
                {
                    Some((a.x, b.y - a.y))
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    let major_len = x_ticks.iter().map(|&(_, len)| len).fold(0.0_f64, f64::max);
    let mut majors: Vec<f64> = x_ticks.iter().filter(|&&(_, len)| (len - major_len).abs() < 1e-9).map(|&(x, _)| x).collect();
    majors.sort_by(f64::total_cmp);
    assert_eq!(majors.len(), 2, "major decade ticks: {x_ticks:?}");
    assert!((majors[0] - x_at(1.0)).abs() <= 0.01 && (majors[1] - x_at(10.0)).abs() <= 0.01, "{majors:?}");
    let minor_slots: Vec<f64> = [0.1, 1.0, 10.0].iter().flat_map(|&d| (2..=9).map(move |m| x_at(f64::from(m) * d))).collect();
    for &(x, len) in x_ticks.iter().filter(|&&(_, len)| (len - major_len).abs() >= 1e-9) {
        assert!(len < major_len, "minor ticks are shorter than majors: {x_ticks:?}");
        assert!(minor_slots.iter().any(|&slot| (slot - x).abs() <= 0.01), "minor tick at x={x} is not on a 2..9 x 10^k position: {x_ticks:?}");
    }
    assert!(x_ticks.len() > majors.len(), "conventional log minor ticks are drawn: {x_ticks:?}");
    // Number at risk: all 3 subjects at t = 1 (risk set before the first event) and none at t = 10.
    let texts_log = text_positions(scene);
    let nar_row_y = texts_log.iter().find(|(t, _, _)| t == "Number at risk").map(|&(_, _, y)| y).expect("number-at-risk header");
    let at_risk = |want: &str, t: f64| texts_log.iter().any(|(s, x, y)| s == want && (x - x_at(t)).abs() <= 0.01 && *y > nar_row_y);
    assert!(at_risk("3", 1.0) && at_risk("0", 10.0), "number at risk must read 3 at t=1 and 0 at t=10: {texts_log:?}");
}

#[test]
fn gap_06_03_dirty_results_omitted_with_pending_warning() -> TestResult {
    let assert_dirty =
        |doc: &ProjectDocument, gid: &str, ds: &DataSheet, src: SheetId, kind: GraphKind, extra_warn: &str| -> TestResult<ChartScene> {
            let gs = graph_for(gid, ds, src, kind)?;
            let sc = compile_graph(&gs, doc)?;
            assert_warning_codes(&sc, &["pending_analysis_result", extra_warn], gid);
            Ok(sc)
        };

    // 1. Dirty KM ResultSheet (direct)
    let mut surv = SurvivalTable::new(1, 3)?;
    surv.cohorts[0].title = String::from("Arm A");
    for (r, t) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(1.0);
    }
    let ds_surv = DataSheet::new(SheetId::new("s-dirty"), "Surv", TableArchetype::Survival(surv))?;
    let km_spec = km_spec_default();
    let mut an_km = AnalysisSpec::new(SheetId::new("res-km-dirty"), ds_surv.id.clone(), AnalysisKind::Survival(km_spec.clone()))?;
    an_km.selected_data_sets = vec![0];
    let mut res_km = run_survival_analysis(&ds_surv, &an_km, &km_spec)?;
    res_km.status = ResultStatus::Dirty;
    let mut doc = doc_with_sheets(vec![ds_surv.clone()], vec![res_km.clone()])?;
    assert_dirty(&doc, "g-km-dirty", &ds_surv, res_km.id, GraphKind::Survival, "empty_survival_data")?;

    // 2. Dirty Cox PH -> ForestPlot must emit pending_analysis_result and NOT fall back to raw MV columns!
    let ds_cox = build_cox_mv_sheet()?;
    let cox_spec = cox_spec_two_predictors();
    let an_cox = AnalysisSpec::new(SheetId::new("res-cox-dirty"), ds_cox.id.clone(), AnalysisKind::Survival(cox_spec.clone()))?;
    let mut res_cox = run_survival_analysis(&ds_cox, &an_cox, &cox_spec)?;
    res_cox.status = ResultStatus::Dirty;
    doc.add_data_sheet(ds_cox.clone())?;
    doc.add_result_sheet(res_cox.clone())?;
    for src in [res_cox.id, ds_cox.id.clone()] {
        assert_dirty(&doc, "g-for-dirty", &ds_cox, src, GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot), "empty_forest")?;
    }

    // 3. Dirty ROC ResultSheet & 4. Dirty Bland-Altman ResultSheet
    let ds_roc = col_sheet("roc-d", "ROC", &[("A", &[1.0, 2.0, 2.5, 3.0]), ("B", &[4.0, 5.0, 6.0, 7.0])])?;
    let roc_spec = RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None };
    let an_roc = AnalysisSpec::new(SheetId::new("res-roc-dirty"), ds_roc.id.clone(), AnalysisKind::RocCurve(roc_spec))?;
    let mut res_roc = run_roc_analysis(&ds_roc, &an_roc, &roc_spec)?;
    res_roc.status = ResultStatus::Dirty;
    let ba_spec = BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: false, ..BlandAltmanSpec::default() };
    let an_ba = AnalysisSpec::new(SheetId::new("res-ba-dirty"), ds_roc.id.clone(), AnalysisKind::BlandAltman(ba_spec))?;
    let mut res_ba = run_bland_altman_analysis(&ds_roc, &an_ba, &ba_spec)?;
    res_ba.status = ResultStatus::Dirty;
    doc.add_data_sheet(ds_roc.clone())?;
    doc.add_result_sheet(res_roc.clone())?;
    doc.add_result_sheet(res_ba.clone())?;
    assert_dirty(&doc, "g-roc-dirty", &ds_roc, res_roc.id, GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve), "empty_roc")?;
    assert_dirty(&doc, "g-ba-dirty", &ds_roc, res_ba.id, GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman), "empty_bland_altman")?;

    // 5. Dirty NonlinearRegression -> ResidualPlot & NormalQqPlot
    let ds_xy = xy_single_sheet("xy-dirty", "XY", &[1.0, 2.0, 3.0, 4.0, 5.0], &[3.0, 5.0, 7.0, 9.0, 11.0])?;
    let mut nl_spec = NonlinearFitSpec::new("straight_line");
    nl_spec.emit_residuals_tab = true;
    let an_nl = AnalysisSpec::new(SheetId::new("res-nl-dirty"), ds_xy.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl_spec)))?;
    let mut res_nl = execute_fit_analysis(&an_nl, &ds_xy, &Default::default())?;
    res_nl.status = ResultStatus::Dirty;
    doc.add_data_sheet(ds_xy.clone())?;
    doc.add_result_sheet(res_nl.clone())?;
    for kind in [DiagnosticPlotKind::ResidualPlot, DiagnosticPlotKind::NormalQqPlot] {
        let g_diag = graph_for("g-nl-dirty", &ds_xy, res_nl.id.clone(), GraphKind::Diagnostic(kind))?;
        let sc_d = compile_graph(&g_diag, &doc)?;
        assert_warning_codes(&sc_d, &["pending_analysis_result"], &format!("dirty {kind:?}"));
        assert!(sc_d.plotted_points.is_empty(), "dirty {kind:?} must omit stale points");
    }

    // 6. Dirty Heatmap CorrelationMatrix & Clustering
    let mut hm_mv = MultipleVariablesTable::new(3, 5)?;
    for (c, var) in hm_mv.variables.iter_mut().enumerate() {
        var.title = format!("M{c}");
        for (r, cell) in var.cells.iter_mut().enumerate() {
            *cell = Cell::number((r + 1) as f64 * (c + 1) as f64 + (r % 2) as f64);
        }
    }
    let ds_hm = DataSheet::new(SheetId::new("hm-dirty"), "HM", TableArchetype::MultipleVariables(hm_mv))?;
    let cl_spec = MultivariateSpec::Clustering {
        distance: ClusterDistance::Manhattan,
        linkage: ClusterLinkage::Complete,
        k_means_k: Some(2),
        k_sweep_max: None,
        consensus_optimal_k: false,
        kmeans_algorithm: Default::default(),
        cluster_direction: Default::default(),
        cut_height: None,
        emit_anova_tab: false,
    };
    let an_cl = AnalysisSpec::new(SheetId::new("res-cl-dirty"), ds_hm.id.clone(), AnalysisKind::Multivariate(cl_spec.clone()))?;
    let mut res_cl = run_multivariate_analysis(&ds_hm, &an_cl, &cl_spec)?;
    res_cl.status = ResultStatus::Dirty;
    let corr_spec = MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None };
    let an_corr = AnalysisSpec::new(SheetId::new("res-corr-dirty"), ds_hm.id.clone(), AnalysisKind::Multivariate(corr_spec.clone()))?;
    let mut res_corr = run_multivariate_analysis(&ds_hm, &an_corr, &corr_spec)?;
    res_corr.status = ResultStatus::Dirty;
    doc.add_data_sheet(ds_hm.clone())?;
    doc.add_result_sheet(res_cl)?;
    doc.add_result_sheet(res_corr.clone())?;

    assert_dirty(&doc, "g-hm-corr", &ds_hm, res_corr.id, GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap), "empty_heatmap")?;
    let g_hm_cl = graph_for("g-hm-cl", &ds_hm, ds_hm.id.clone(), GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap))?;
    let sc_hm_cl = compile_graph(&g_hm_cl, &doc)?;
    assert_warning_codes(&sc_hm_cl, &["pending_analysis_result"], "dirty clustering heatmap");
    assert!(!plain_texts(&sc_hm_cl).iter().any(|t| t.contains("Manhattan")), "dirty clustering cue must not leak into heatmap");
    // ... and the chart must not silently substitute its own Euclidean/Ward clustering either.
    assert_heatmap_rows_unclustered_in_table_order(&sc_hm_cl, 5);

    // 7. Dirty Volcano MultipleRowTTests
    let mut grp_v = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2)?;
    for r in 0..2 {
        for s in 0..3 {
            grp_v.data_sets[0].cells[r][s] = Cell::number(10.0 + (s as f64));
            grp_v.data_sets[1].cells[r][s] = Cell::number(5.0 + (s as f64));
        }
    }
    let ds_v = DataSheet::new(SheetId::new("v-dirty"), "VDirty", TableArchetype::Grouped(grp_v))?;
    let mr_spec = MultipleRowTestsSpec {
        paired: false,
        nonparametric: false,
        assume_equal_sd: false,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::BenjaminiHochbergFdr,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
        ..Default::default()
    };
    let an_v = AnalysisSpec::new(SheetId::new("res-v-dirty"), ds_v.id.clone(), AnalysisKind::MultipleRowTTests(mr_spec.clone()))?;
    let mut res_v = run_multiple_row_t_tests_analysis(&ds_v, &an_v, &mr_spec)?;
    res_v.status = ResultStatus::Dirty;
    doc.add_data_sheet(ds_v.clone())?;
    doc.add_result_sheet(res_v.clone())?;
    assert_dirty(&doc, "g-v-dirty", &ds_v, res_v.id, GraphKind::Diagnostic(DiagnosticPlotKind::Volcano), "empty_volcano")?;

    // 8. Dirty Contingency upstream transformed ResultSheet + Dirty scalar-only extract_sheet_grid
    let mut cont = ContingencyTable::new(2, 2)?;
    for (r, (a, b)) in [(10.0, 20.0), (15.0, 25.0)].into_iter().enumerate() {
        cont.data_sets[0].cells[r][0] = Cell::number(a);
        cont.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ds_cont = DataSheet::new(SheetId::new("cont-src"), "ContSrc", TableArchetype::Contingency(cont.clone()))?;
    let mut res_cont_tx =
        ResultSheet::new(AnalysisSpec::new(SheetId::new("res-cont-dirty"), ds_cont.id.clone(), AnalysisKind::DescriptiveStats(Default::default()))?)?;
    res_cont_tx.status = ResultStatus::Dirty;
    res_cont_tx.analyzable_data = Some(DataSheet::new(SheetId::new("cont-tx-stale"), "Stale", TableArchetype::Contingency(cont))?);
    res_cont_tx.scalars.push(curvebook_doc::ResultScalarEntry { key: String::from("STALE_SCALAR"), data_set_index: None, value: 999.0, units: None });
    doc.add_data_sheet(ds_cont.clone())?;
    doc.add_result_sheet(res_cont_tx.clone())?;
    assert_dirty(&doc, "g-cont-dirty", &ds_cont, res_cont_tx.id.clone(), GraphKind::Contingency, "empty_contingency_data")?;

    // Embedded scalar-only Dirty ResultSheet must not leak via extract_sheet_grid (`GAP-01-03` shared.rs).
    let mut g_embed = graph_for("g-embed-dirty", &ds_xy, ds_xy.id.clone(), GraphKind::Xy)?;
    g_embed.spec.annotations.push(curvebook_doc::GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: res_cont_tx.id,
        tab_id: None,
        bounds_pt: curvebook_doc::RectPt::new(150.0, 20.0, 120.0, 60.0),
        selected_rows: None,
        selected_cols: None,
        style: Default::default(),
    });
    let sc_embed = compile_graph(&g_embed, &doc)?;
    assert!(!plain_texts(&sc_embed).iter().any(|t| t.contains("STALE_SCALAR")), "Dirty scalar grid must not leak via extract_sheet_grid");

    // 9. Survival Log10 X axis with minor_ticks_per_interval = 0 compiles cleanly (GAP-01-07 check).
    let mut g_surv_log = graph_for("g-surv-log", &ds_surv, ds_surv.id.clone(), GraphKind::Survival)?;
    g_surv_log.spec.survival_number_at_risk = true;
    g_surv_log.spec.x_axis.segments[0].scale = AxisScale::Log10;
    g_surv_log.spec.x_axis.segments[0].min = Some(0.5);
    g_surv_log.spec.x_axis.segments[0].max = Some(10.0);
    g_surv_log.spec.x_axis.segments[0].minor_ticks_per_interval = 0;
    let sc_surv_log = compile_graph(&g_surv_log, &doc)?;
    assert!(all_points_finite(&sc_surv_log));
    assert_log10_km_three_event_scene(&sc_surv_log);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Delta audit of 14b823d.. (R0.36): heatmap clustering/symmetry, volcano units, contingency
// keyword matching, duplicate KM cohort titles, and the raw-table pooled forest diamond.
// ---------------------------------------------------------------------------------------------

/// `(text, anchor x, anchor y)` for every text primitive, in emission order.
fn text_positions(scene: &ChartScene) -> Vec<(String, f64, f64)> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some((t.rich.plain_text(), t.anchor_pt.x, t.anchor_pt.y)),
            _ => None,
        })
        .collect()
}

/// `(row number, y)` of the default `R<n>` heatmap row labels, in emission order.
fn heatmap_row_label_ys(scene: &ChartScene) -> Vec<(usize, f64)> {
    text_positions(scene).into_iter().filter_map(|(t, _, y)| t.strip_prefix('R').and_then(|n| n.parse::<usize>().ok()).map(|n| (n, y))).collect()
}

/// Dendrogram strokes use the dedicated dark-grey `rgb(65, 70, 80)` linkage colour.
fn has_dendrogram(scene: &ChartScene) -> bool {
    scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: None, stroke: Some(s), .. } if s.color == Rgba8::rgb(65, 70, 80)))
}

/// No dendrogram, and row labels `R1..R{n}` drawn top to bottom in table order.
fn assert_heatmap_rows_unclustered_in_table_order(scene: &ChartScene, n: usize) {
    assert!(!has_dendrogram(scene), "heatmap must not be silently (re-)clustered");
    let rows = heatmap_row_label_ys(scene);
    assert_eq!(rows.iter().map(|&(r, _)| r).collect::<Vec<_>>(), (1..=n).collect::<Vec<_>>(), "table order R1..R{n}");
    assert!(rows.windows(2).all(|w| w[0].1 < w[1].1), "rows must stay in table order top to bottom");
}

/// Deterministic, non-constant pseudo-random `MultipleVariables` matrix `V0..V{ncols-1}` x `nrows`.
fn pseudo_random_mv_sheet(id: &str, nrows: usize, ncols: usize) -> TestResult<DataSheet> {
    let mut mv = MultipleVariablesTable::new(ncols, nrows)?;
    for (c, var) in mv.variables.iter_mut().enumerate() {
        var.title = format!("V{c}");
        for (r, cell) in var.cells.iter_mut().enumerate() {
            *cell = Cell::number(((r * 7_919 + c * 104_729 + r * c * 31) % 1_009) as f64 / 10.0);
        }
    }
    Ok(DataSheet::new(SheetId::new(id), id, TableArchetype::MultipleVariables(mv))?)
}

fn manhattan_complete_clustering(ds: &DataSheet, res_id: &str) -> TestResult<ResultSheet> {
    let cl_spec = MultivariateSpec::Clustering {
        distance: ClusterDistance::Manhattan,
        linkage: ClusterLinkage::Complete,
        k_means_k: Some(2),
        k_sweep_max: None,
        consensus_optimal_k: false,
        kmeans_algorithm: Default::default(),
        cluster_direction: Default::default(),
        cut_height: None,
        emit_anova_tab: false,
    };
    let an = AnalysisSpec::new(SheetId::new(res_id), ds.id.clone(), AnalysisKind::Multivariate(cl_spec.clone()))?;
    Ok(run_multivariate_analysis(ds, &an, &cl_spec)?)
}

fn heatmap_graph_for(ds: &DataSheet, id: &str) -> TestResult<GraphSheet> {
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(id), ds)?;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    gs.spec.primary_source_sheet_id = ds.id.clone();
    Ok(gs)
}

#[test]
fn delta_heatmap_truncation_never_silently_reclusters_user_clustering() -> TestResult {
    // 1. Column-only truncation (100 x 300 -> 100 x 250): rows are intact, so the user's own
    //    Manhattan/Complete dendrogram (computed on all 300 variables) still maps one-to-one onto the
    //    drawn rows and is shown with a cue that says so. To prove the stored merges are used (and not a
    //    chart-side Euclidean/Ward re-clustering), the stored tree is replaced by a valid chain whose
    //    depth-first leaf order is the exact reverse of table order:
    //      step 0 joins leaves 99 and 98, step s >= 1 joins node s-1 with leaf 98-s,
    //    so the left-first traversal visits leaves 99, 98, ..., 0.
    let n = 100;
    let ds_cols = pseudo_random_mv_sheet("hm-wide", n, 300)?;
    let mut res_wide = manhattan_complete_clustering(&ds_cols, "res-cl-wide")?;
    let dendro = res_wide.tabs.iter_mut().find(|t| t.id == "hierarchical-dendrogram").expect("dendrogram tab");
    let num = |value: f64| ResultCell::Number { value, prefix: None, units: None };
    dendro.rows = (0..n - 1)
        .map(|s| {
            let (left, right) = if s == 0 { (-(n as f64), -((n - 1) as f64)) } else { ((s - 1) as f64, -((n - 1 - s) as f64)) };
            vec![num(left), num(right), num((s + 1) as f64), num((s + 2) as f64)]
        })
        .collect();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds_cols.clone())?;
    doc.add_result_sheet(res_wide)?;
    let sc_wide = compile_graph(&heatmap_graph_for(&ds_cols, "g-hm-wide")?, &doc)?;
    assert!(sc_wide.warnings.iter().any(|w| w.code == "heatmap_cell_budget_exceeded"), "{:?}", sc_wide.warnings);
    assert!(
        plain_texts(&sc_wide).iter().any(|t| t == "Clustered: Manhattan / Complete (on all 300 variables; first 250 shown)"),
        "column-truncated heatmap must keep the user's clustering cue: {:?}",
        plain_texts(&sc_wide).iter().filter(|t| t.starts_with("Clustered")).collect::<Vec<_>>()
    );
    assert!(has_dendrogram(&sc_wide), "user dendrogram must be drawn");
    let rows_wide = heatmap_row_label_ys(&sc_wide);
    assert_eq!(rows_wide.len(), n);
    let mut by_row: Vec<(usize, f64)> = rows_wide.clone();
    by_row.sort_by_key(|&(r, _)| r);
    assert!(
        by_row.windows(2).all(|w| w[0].1 > w[1].1),
        "rows must follow the stored dendrogram (reverse table order), not a chart-side re-clustering: {:?}",
        &rows_wide[..5]
    );

    // 2. Row truncation (130 x 200 = 26_000 cells -> 125 x 200): the user's dendrogram no longer maps
    //    onto the drawn rows, so it is not shown, nothing is auto-clustered, and a warning says why.
    let ds_rows = pseudo_random_mv_sheet("hm-tall", 130, 200)?;
    let res_tall = manhattan_complete_clustering(&ds_rows, "res-cl-tall")?;
    let mut doc_tall = ProjectDocument::default();
    doc_tall.add_data_sheet(ds_rows.clone())?;
    doc_tall.add_result_sheet(res_tall)?;
    let sc_tall = compile_graph(&heatmap_graph_for(&ds_rows, "g-hm-tall")?, &doc_tall)?;
    assert!(sc_tall.warnings.iter().any(|w| w.code == "heatmap_clustering_not_shown_truncated"), "{:?}", sc_tall.warnings);
    assert!(!plain_texts(&sc_tall).iter().any(|t| t.starts_with("Clustered")), "no clustering cue for an unclustered display");
    assert_heatmap_rows_unclustered_in_table_order(&sc_tall, 125);

    // 3. The same truncated matrix without any clustering result is not auto-clustered either.
    let mut doc_raw = ProjectDocument::default();
    doc_raw.add_data_sheet(ds_rows.clone())?;
    let sc_raw = compile_graph(&heatmap_graph_for(&ds_rows, "g-hm-raw")?, &doc_raw)?;
    assert!(!has_dendrogram(&sc_raw), "a partial matrix must not get a chart-side default dendrogram");
    Ok(())
}

#[test]
fn delta_correlation_heatmap_keeps_symmetric_axes_and_square_cap() -> TestResult {
    // Pearson correlation of four variables; Ward clustering of the matrix rows would reorder them
    // (R 4.5.2: hclust(dist(cor(m)), "ward.D2")$order = 2 4 1 3), scrambling the diagonal.
    let cols: [[f64; 6]; 4] =
        [[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], [6.0, 5.0, 4.0, 3.0, 2.0, 1.0], [1.0, 2.0, 3.0, 4.0, 5.0, 7.0], [2.0, 1.0, 4.0, 3.0, 6.0, 5.0]];
    let mut mv = MultipleVariablesTable::new(4, 6)?;
    for (c, vals) in cols.iter().enumerate() {
        mv.variables[c].title = format!("V{c}");
        for (r, &v) in vals.iter().enumerate() {
            mv.variables[c].cells[r] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("corr-4"), "Corr4", TableArchetype::MultipleVariables(mv))?;
    let corr_spec = MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None };
    let an = AnalysisSpec::new(SheetId::new("res-corr-4"), ds.id.clone(), AnalysisKind::Multivariate(corr_spec.clone()))?;
    let res = run_multivariate_analysis(&ds, &an, &corr_spec)?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res.clone())?;
    let mut gs = heatmap_graph_for(&ds, "g-corr-4")?;
    gs.spec.primary_source_sheet_id = res.id;
    gs.spec.heatmap_labels = HeatmapLabelSpec { annotate_cells: true, ..HeatmapLabelSpec::default() };
    let scene = compile_graph(&gs, &doc)?;
    assert!(!has_dendrogram(&scene), "a correlation matrix keeps the variable order (no default clustering)");

    // Each drawn row emits its four cell annotations followed by its row label; column labels follow.
    let texts = plain_texts(&scene);
    let var_idx: Vec<usize> = texts.iter().enumerate().filter(|(_, t)| ["V0", "V1", "V2", "V3"].contains(&t.as_str())).map(|(i, _)| i).collect();
    assert_eq!(var_idx.len(), 8, "four row labels + four column labels: {texts:?}");
    let row_labels: Vec<&str> = var_idx[..4].iter().map(|&i| texts[i].as_str()).collect();
    let col_labels: Vec<&str> = var_idx[4..].iter().map(|&i| texts[i].as_str()).collect();
    assert_eq!(row_labels, ["V0", "V1", "V2", "V3"]);
    assert_eq!(col_labels, ["V0", "V1", "V2", "V3"]);
    let oracles = legacy_chart_oracles();
    for (k, &label_at) in var_idx[..4].iter().enumerate() {
        let cells: Vec<String> = texts[label_at - 4..label_at].to_vec();
        oracles.assert_assertion("correlation_heatmap_4x4_annotations", &format!("row_{k}"), cells);
    }

    // A 300-variable correlation matrix is capped to its leading 158 x 158 principal submatrix
    // (floor(sqrt(25_000)) = 158), not to a 300 x 83 row-major slab.
    let n_vars = 300;
    let mut big = MultipleVariablesTable::new(n_vars, 5)?;
    for (c, var) in big.variables.iter_mut().enumerate() {
        var.title = format!("W{c}");
        for (r, cell) in var.cells.iter_mut().enumerate() {
            *cell = Cell::number(((r * (c + 3)) % 11) as f64 + (r as f64) * 0.5);
        }
    }
    let ds_big = DataSheet::new(SheetId::new("corr-300"), "Corr300", TableArchetype::MultipleVariables(big))?;
    let an_big = AnalysisSpec::new(SheetId::new("res-corr-300"), ds_big.id.clone(), AnalysisKind::Multivariate(corr_spec.clone()))?;
    let res_big = run_multivariate_analysis(&ds_big, &an_big, &corr_spec)?;
    let mut doc_big = ProjectDocument::default();
    doc_big.add_data_sheet(ds_big.clone())?;
    doc_big.add_result_sheet(res_big.clone())?;
    let mut gs_big = heatmap_graph_for(&ds_big, "g-corr-300")?;
    gs_big.spec.primary_source_sheet_id = res_big.id;
    let sc_big = compile_graph(&gs_big, &doc_big)?;
    let cap_warning = sc_big.warnings.iter().find(|w| w.code == "heatmap_cell_budget_exceeded").expect("cap warning");
    assert!(cap_warning.message.contains("158x158"), "{}", cap_warning.message);
    let tiles = sc_big
        .primitives
        .iter()
        .filter(|p| {
            matches!(p, ScenePrimitive::Path { stroke: Some(s), clip: None, .. }
                if s.color == Rgba8::rgba(255, 255, 255, 160) || s.color == Rgba8::rgba(170, 176, 186, 180))
        })
        .count();
    assert_eq!(tiles, 158 * 158, "square cap draws exactly 158 x 158 tiles");
    let big_texts = plain_texts(&sc_big);
    assert_eq!(big_texts.iter().filter(|t| *t == "W157").count(), 2, "W157 labels both axes");
    assert!(!big_texts.iter().any(|t| t == "W158"), "variables past the square cap must not appear on either axis");
    Ok(())
}

#[test]
fn delta_volcano_non_mr_pairwise_estimates_use_difference_units() -> TestResult {
    // One-way ANOVA with Dunnett vs control: pairwise `estimate_diff` values are mean differences
    // (+0.5 and -0.4), never log2 fold changes, so the volcano must not apply +/-1 log2FC cuts.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    let groups = [("Control", [10.0, 10.1, 9.9, 10.0]), ("Up", [10.5, 10.6, 10.4, 10.5]), ("Down", [9.6, 9.7, 9.5, 9.6])];
    for (c, (title, vals)) in groups.iter().enumerate() {
        col.data_sets[c].title = String::from(*title);
        for (r, &v) in vals.iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("anova-vol"), "AnovaVol", TableArchetype::Column(col))?;
    let an = AnalysisSpec::new(
        SheetId::new("res-anova-vol"),
        ds.id.clone(),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None,
            },
            ..OneWayAnovaSpec::default()
        }),
    )?;
    let res = curvebook_stats::run_analysis(&ds, &an)?;
    let diffs: Vec<f64> = res.pairwise_comparisons.iter().filter_map(|p| p.estimate_diff).collect();
    assert_eq!(diffs.len(), 2);
    assert!(diffs.iter().all(|d| d.abs() < 1.0) && res.pairwise_comparisons.iter().all(|p| p.significant), "{:?}", res.pairwise_comparisons);
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-anova-vol"), &ds)?;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gs.spec.primary_source_sheet_id = res.id;
    let scene = compile_graph(&gs, &doc)?;

    let texts = plain_texts(&scene);
    assert!(texts.iter().any(|t| t == "Difference (A - B)"), "x axis must be titled as a difference: {texts:?}");
    assert!(!texts.iter().any(|t| t.contains("log2")), "no log2FC wording for mean differences: {texts:?}");
    assert_eq!(scene.plotted_points.len(), 2);
    assert!(scene.plotted_points.iter().all(|p| p.value_summary.starts_with("Difference=")), "{:?}", scene.plotted_points);
    // Significant |diff| < 1 points are coloured up/down instead of greyed out by a +/-1 log2FC cut.
    let has_up =
        scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), clip: Some(_), .. } if f.color == Rgba8::rgb(213, 94, 0)));
    let has_down =
        scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), clip: Some(_), .. } if f.color == Rgba8::rgb(0, 114, 178)));
    assert!(has_up && has_down, "significant mean differences must be coloured as up and down");
    Ok(())
}

fn min_filled_clipped_y(scene: &ChartScene) -> f64 {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } => path
                .commands
                .iter()
                .filter_map(|c| match *c {
                    PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.y),
                    _ => None,
                })
                .reduce(f64::min),
            _ => None,
        })
        .reduce(f64::min)
        .expect("filled bars")
}

#[test]
fn delta_contingency_percent_title_containing_count_substring_still_normalizes() -> TestResult {
    let mut cont = ContingencyTable::new(2, 2)?;
    cont.data_sets[0].cells[0][0] = Cell::number(15.0);
    cont.data_sets[1].cells[0][0] = Cell::number(25.0); // row sum 40
    cont.data_sets[0].cells[1][0] = Cell::number(10.0);
    cont.data_sets[1].cells[1][0] = Cell::number(30.0); // row sum 40
    let ds = DataSheet::new(SheetId::new("cont-enc"), "Encounters", TableArchetype::Contingency(cont))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cont-enc"), &ds)?;
    gs.spec.kind = GraphKind::Contingency;
    gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
    gs.spec.y_axis.segments[0].min = Some(0.0);
    gs.spec.y_axis.segments[0].max = Some(100.0);

    // "encounters" contains "count" but is not the word "count": rows normalize to 100% (plot top).
    gs.spec.y_axis.title = String::from("Percent of encounters (%)");
    let sc_pct = compile_graph(&gs, &doc)?;
    assert!(
        (min_filled_clipped_y(&sc_pct) - sc_pct.plot_rect_pt.y).abs() <= 1.0,
        "percent title must stack rows to 100% at the plot top y={}",
        sc_pct.plot_rect_pt.y
    );
    // The word "Count" keeps raw counts: stacked total 40 on [0, 100] sits at 40% of the plot height.
    gs.spec.y_axis.title = String::from("Count");
    let sc_count = compile_graph(&gs, &doc)?;
    let expected_y_40 = sc_count.plot_rect_pt.bottom() - 0.40 * sc_count.plot_rect_pt.height;
    assert!((min_filled_clipped_y(&sc_count) - expected_y_40).abs() <= 1.0, "Count title must keep raw counts");
    Ok(())
}

#[test]
fn delta_km_duplicate_cohort_titles_keep_separate_censor_schedules() -> TestResult {
    // Two cohorts that share the title "Control". Cohort 1: events at t=1, 2 and one subject censored
    // at t=6 (schedule rows (1, n=3, d=1), (2, 2, 1), (6, 1, 0): c = n - d - n_next = 1 at t=6).
    // Cohort 2: six events at t=1, 2, 3, 4, 5, 7 (no censoring). Exactly one censor tick, at t=6.
    let cohort1 = [(1.0, 1.0), (2.0, 1.0), (6.0, 0.0)];
    let cohort2 = [(1.0, 1.0), (2.0, 1.0), (3.0, 1.0), (4.0, 1.0), (5.0, 1.0), (7.0, 1.0)];
    let mut surv = SurvivalTable::new(2, cohort1.len() + cohort2.len())?;
    surv.cohorts[0].title = String::from("Control");
    surv.cohorts[1].title = String::from("Control");
    for (r, &(t, st)) in cohort1.iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(st);
    }
    for (k, &(t, st)) in cohort2.iter().enumerate() {
        let r = cohort1.len() + k;
        surv.times[r] = Cell::number(t);
        surv.cohorts[1].cells[r][0] = Cell::number(st);
    }
    let ds = DataSheet::new(SheetId::new("surv-dup"), "SurvDup", TableArchetype::Survival(surv))?;
    let km_spec = km_spec_default();
    let mut an = AnalysisSpec::new(SheetId::new("km-dup"), ds.id.clone(), AnalysisKind::Survival(km_spec.clone()))?;
    an.selected_data_sets = vec![0, 1];
    let res = run_survival_analysis(&ds, &an, &km_spec)?;
    assert_eq!(res.fitted_curves.len(), 2);
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-km-dup"), &ds)?;
    gs.spec.kind = GraphKind::Survival;
    gs.spec.primary_source_sheet_id = res.id;
    gs.spec.x_axis.segments[0].min = Some(0.0);
    gs.spec.x_axis.segments[0].max = Some(10.0);
    let scene = compile_graph(&gs, &doc)?;
    let ticks = censor_tick_x_coords(&scene);
    assert_eq!(ticks.len(), 1, "one censored subject -> one tick, got {ticks:?}");
    let expected_x_t6 = scene.plot_rect_pt.x + 0.6 * scene.plot_rect_pt.width;
    assert!((ticks[0] - expected_x_t6).abs() <= 0.5, "censor tick x={} must sit at t=6 (expected {expected_x_t6})", ticks[0]);
    Ok(())
}

#[test]
fn delta_forest_raw_table_pooled_diamond_states_assumed_95_ci() -> TestResult {
    let oracles = forest_meta_oracles();
    let case = oracles.case("forest_raw_table_pooled_ci_label")?;
    let z = case.input_f64(&oracles.file, "z_95")?;
    let est = case.input_f64_vec(&oracles.file, "estimates")?;
    let se = case.input_f64_vec(&oracles.file, "se")?;
    let mut grp = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 2)?;
    grp.row_titles = vec![String::from("Study 1"), String::from("Study 2")];
    grp.data_sets[0].cells[0] = vec![Cell::number(est[0]), Cell::number(est[0] - se[0] * z), Cell::number(est[0] + se[0] * z)];
    grp.data_sets[0].cells[1] = vec![Cell::number(est[1]), Cell::number(est[1] - se[1] * z), Cell::number(est[1] + se[1] * z)];
    let ds = DataSheet::new(SheetId::new("fe-raw"), "FeRaw", TableArchetype::Grouped(grp))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-fe-raw"), &ds)?;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs.spec.forest_show_pooled_diamond = true;
    let scene = compile_graph(&gs, &doc)?;
    let texts = plain_texts(&scene);
    let pooled_idx = texts
        .iter()
        .position(|t| t == "Pooled (FE, 95% CIs assumed)")
        .expect("raw tables carry no CI level, so the pooled row must state the 95% assumption");
    oracles.assert_single("forest_raw_table_pooled_ci_label", texts[pooled_idx + 1].as_str());
    assert!(scene.warnings.is_empty(), "an ordinary raw-table forest plot compiles without warnings: {:?}", scene.warnings);
    Ok(())
}

#[test]
fn heatmap_tiles_match_colorbar_across_small_and_wide_numeric_domains() -> TestResult {
    let compile_three_cell_heatmap = |vals: [f64; 3], cmap: curvebook_palette::ColormapId| -> Result<Vec<Rgba8>, Box<dyn std::error::Error>> {
        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 3, 1)?;
        grp.row_titles = vec![String::from("R1")];
        for (c, &v) in vals.iter().enumerate() {
            grp.data_sets[c].title = format!("C{}", c + 1);
            grp.data_sets[c].cells[0][0] = Cell::number(v);
        }
        let ds = DataSheet::new(SheetId::new("hm-scale"), "HmScale", TableArchetype::Grouped(grp))?;
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hm-scale"), &ds)?;
        gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
        gs.spec.multivariate = Some(curvebook_doc::MultivariateGraphEncoding {
            plot_mode: curvebook_doc::MultivariatePlotMode::BubbleScatter,
            x_column: 0,
            y_column: 0,
            color: curvebook_doc::ColorChannelMapping::continuous(0, curvebook_palette::ColorRamp::Named { id: cmap, reversed: false }, None),
            size: curvebook_doc::SizeChannelMapping::Constant { radius_pt: 4.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds)?;
        doc.add_graph_sheet(gs.clone())?;
        let scene = compile_graph(&gs, &doc)?;
        // Heatmap tiles are stroked rects with solid fills (colorbar steps have stroke: None).
        let tile_colors: Vec<Rgba8> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { fill: Some(f), stroke: Some(_), .. } => Some(f.color),
                _ => None,
            })
            .collect();
        Ok(tile_colors)
    };

    let base_viridis = compile_three_cell_heatmap([1.0, 2.0, 3.0], curvebook_palette::ColormapId::Viridis)?;
    let tiny_viridis = compile_three_cell_heatmap([1e-14, 2e-14, 3e-14], curvebook_palette::ColormapId::Viridis)?;
    assert_eq!(base_viridis.len(), 3);
    assert_eq!(tiny_viridis, base_viridis, "rescaling by 1e-14 must preserve exact heatmap tile colors");

    let wide_div = compile_three_cell_heatmap([-1e308, 0.0, 1e308], curvebook_palette::ColormapId::DivergingBlueRed)?;
    let ramp = curvebook_palette::ColorRamp::Named { id: curvebook_palette::ColormapId::DivergingBlueRed, reversed: false };
    assert_eq!(
        wide_div,
        vec![ramp.sample(0.0), ramp.sample(0.5), ramp.sample(1.0)],
        "wide finite domain [-1e308, 1e308] must map to [0.0, 0.5, 1.0]"
    );
    Ok(())
}

#[test]
fn bubble_size_scale_all_five_f5_1_cases_and_size_guide() -> TestResult {
    use curvebook_chart::scales::{BubbleMarkKind, BubbleSizeScale, NO_SIZE_STROKE_COLOR, ZERO_DOT_RADIUS_PT};
    use curvebook_doc::{ColorChannelMapping, FigureStyleProfile, MultivariateGraphEncoding, MultivariatePlotMode, SizeChannelMapping};

    // 1. Unit-level mapping invariants across all 5 F5.1 cases.
    let scale = BubbleSizeScale::from_values([Some(100.0), Some(25.0), Some(-25.0), Some(0.0), Some(0.1), None], 3.0, 12.0);
    assert_eq!(scale.map(Some(100.0)), BubbleMarkKind::Positive { radius_pt: 12.0, clamped_to_min: false });
    assert_eq!(scale.map(Some(25.0)), BubbleMarkKind::Positive { radius_pt: 6.0, clamped_to_min: false });
    assert_eq!(scale.map(Some(-25.0)), BubbleMarkKind::Negative { radius_pt: 6.0, clamped_to_min: false });
    assert_eq!(scale.map(Some(0.0)), BubbleMarkKind::Zero { radius_pt: ZERO_DOT_RADIUS_PT });
    assert_eq!(scale.map(Some(0.1)), BubbleMarkKind::Positive { radius_pt: 3.0, clamped_to_min: true });
    assert!(matches!(scale.map(None), BubbleMarkKind::Missing { .. }));
    assert!(scale.has_positive && scale.has_negative && scale.has_zero && scale.has_clamped_small);
    assert_eq!(scale.missing_count, 1);
    assert!((scale.min_threshold_value() - 6.25).abs() < 1e-9);

    // 2. Compiled scene with positive, negative, zero, tiny clamped, missing, and excluded size values.
    let mut mv = MultipleVariablesTable::new(3, 6)?;
    mv.variables[0].title = String::from("X");
    mv.variables[1].title = String::from("Y");
    mv.variables[2].title = String::from("Effect");
    let rows = [
        (1.0, 1.0, Cell::number(100.0)),
        (2.0, 2.0, Cell::number(-25.0)),
        (3.0, 3.0, Cell::number(0.0)),
        (4.0, 4.0, Cell::number(0.1)),
        (5.0, 5.0, Cell::empty()),
        (6.0, 6.0, Cell::excluded_number(50.0)),
    ];
    for (r, (x, y, s)) in rows.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(x);
        mv.variables[1].cells[r] = Cell::number(y);
        mv.variables[2].cells[r] = s;
    }
    let ds = DataSheet::new(SheetId::new("mv-bub-f51"), "BubF51", TableArchetype::MultipleVariables(mv))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-bub-f51"), &ds)?;
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Constant(Rgba8::rgb(0, 114, 178)),
        size: SizeChannelMapping::Variable { column: 2, min_radius_pt: 3.0, max_radius_pt: 12.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let scene = compile_graph(&gs, &doc)?;
    assert!(all_points_finite(&scene));

    // Missing + excluded = 2 missing size values -> ChartWarning with count 2.
    assert!(
        scene.warnings.iter().any(|w| w.code == "missing_bubble_size" && w.message.contains("2 observation(s)")),
        "expected missing_bubble_size warning with count 2: {:?}",
        scene.warnings
    );

    // Bubble size guide emits title, signed + / - entries, threshold "≤ ...", "0", and "No size".
    let texts = plain_texts(&scene);
    assert!(texts.iter().any(|t| t == "Effect"), "size guide must show column title: {texts:?}");
    assert!(texts.iter().any(|t| t.starts_with('+')), "signed guide must show + entry: {texts:?}");
    assert!(texts.iter().any(|t| t.starts_with('\u{2212}')), "signed guide must show − entry: {texts:?}");
    assert!(texts.iter().any(|t| t.contains('\u{2264}')), "clamped guide must state ≤ threshold: {texts:?}");
    assert!(texts.iter().any(|t| t == "0"), "guide must show 0 entry: {texts:?}");
    assert!(texts.iter().any(|t| t == "No size"), "guide must show No size entry: {texts:?}");

    // Negative bubble rendered as open marker (fill: None, stroked with series color) inside plot_rect.
    let open_neg_bubbles = scene
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path { fill: None, stroke: Some(s), clip: Some(c), .. }
                    if s.color == Rgba8::rgba(0, 114, 178, 235) && *c == scene.plot_rect_pt
            )
        })
        .count();
    assert_eq!(open_neg_bubbles, 1, "negative bubble must render as open stroked marker");

    // Two missing/excluded size points rendered as no-size cross markers (NO_SIZE_STROKE_COLOR).
    let no_size_marks = scene
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path { fill: None, stroke: Some(s), clip: Some(c), .. }
                    if s.color == NO_SIZE_STROKE_COLOR && *c == scene.plot_rect_pt
            )
        })
        .count();
    assert_eq!(no_size_marks, 2, "missing and excluded size points must draw distinct no-size markers");

    // 3. All-zero dataset draws zero dots (never midpoint bubbles).
    let mut mv_zero = MultipleVariablesTable::new(3, 3)?;
    for r in 0..3 {
        mv_zero.variables[0].cells[r] = Cell::number((r + 1) as f64);
        mv_zero.variables[1].cells[r] = Cell::number((r + 2) as f64);
        mv_zero.variables[2].cells[r] = Cell::number(0.0);
    }
    let ds_zero = DataSheet::new(SheetId::new("mv-bub-zero"), "BubZero", TableArchetype::MultipleVariables(mv_zero))?;
    let mut doc_zero = ProjectDocument::default();
    doc_zero.add_data_sheet(ds_zero.clone())?;
    let mut gs_zero = gs.clone();
    gs_zero.spec.primary_source_sheet_id = ds_zero.id;
    let scene_zero = compile_graph(&gs_zero, &doc_zero)?;
    assert_eq!(scene_zero.plotted_points.len(), 3);
    assert!(
        scene_zero.plotted_points.iter().all(|p| (p.radius_pt - 3.0).abs() < 1e-6),
        "all-zero bubbles must use zero dot (clamped meta hit radius 3.0, never midpoint 7.5): {:?}",
        scene_zero.plotted_points
    );

    // 4. LegacyV1 preserves legacy sizing (no missing_bubble_size warning, no size guide).
    let mut gs_legacy = gs.clone();
    gs_legacy.spec.figure_style.profile = FigureStyleProfile::LegacyV1;
    let scene_legacy = compile_graph(&gs_legacy, &doc)?;
    assert!(!scene_legacy.warnings.iter().any(|w| w.code == "missing_bubble_size"));
    assert!(!plain_texts(&scene_legacy).iter().any(|t| t == "No size"));
    Ok(())
}

#[test]
fn excluded_points_render_as_open_grey_marks_across_families_f4_3() -> TestResult {
    use curvebook_chart::EXCLUDED_POINT_STROKE_COLOR;
    use curvebook_doc::FigureStyleProfile;

    let count_excluded_marks = |scene: &ChartScene| -> usize {
        scene
            .primitives
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    ScenePrimitive::Path { fill: None, stroke: Some(s), clip: Some(c), .. }
                        if s.color == EXCLUDED_POINT_STROKE_COLOR && *c == scene.plot_rect_pt
                )
            })
            .count()
    };

    // 1. Column table: excluded value stays out of summary bar/dots and draws as open grey mark.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 4)?;
    col.data_sets[0].title = String::from("GroupA");
    col.data_sets[0].cells[0][0] = Cell::number(10.0);
    col.data_sets[0].cells[1][0] = Cell::number(12.0);
    col.data_sets[0].cells[2][0] = Cell::number(14.0);
    col.data_sets[0].cells[3][0] = Cell::excluded_number(11.0);
    let ds_col = DataSheet::new(SheetId::new("col-f43"), "ColF43", TableArchetype::Column(col))?;
    let mut doc_col = ProjectDocument::default();
    doc_col.add_data_sheet(ds_col.clone())?;
    let gs_col = GraphSheet::new_uninitialized_for_data(SheetId::new("g-col-f43"), &ds_col)?;
    let sc_col = compile_graph(&gs_col, &doc_col)?;
    assert_eq!(count_excluded_marks(&sc_col), 1, "Column UnifiedV1 must draw 1 open grey excluded mark");

    let mut gs_col_hide = gs_col.clone();
    gs_col_hide.spec.hide_excluded_points = true;
    assert_eq!(count_excluded_marks(&compile_graph(&gs_col_hide, &doc_col)?), 0, "hide_excluded_points suppresses mark");

    let mut gs_col_leg = gs_col;
    gs_col_leg.spec.figure_style.profile = FigureStyleProfile::LegacyV1;
    assert_eq!(count_excluded_marks(&compile_graph(&gs_col_leg, &doc_col)?), 0, "LegacyV1 omits excluded mark (F2.11)");

    // 2. Grouped table: excluded replicate draws as open grey mark.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 1, 1)?;
    grp.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(14.0), Cell::excluded_number(12.0)];
    let ds_grp = DataSheet::new(SheetId::new("grp-f43"), "GrpF43", TableArchetype::Grouped(grp))?;
    let mut doc_grp = ProjectDocument::default();
    doc_grp.add_data_sheet(ds_grp.clone())?;
    let gs_grp = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp-f43"), &ds_grp)?;
    assert_eq!(count_excluded_marks(&compile_graph(&gs_grp, &doc_grp)?), 1, "Grouped UnifiedV1 must draw 1 open grey excluded mark");

    // 3. Survival table: excluded time observation draws as open grey mark without entering KM curve.
    let mut surv = SurvivalTable::new(1, 4)?;
    surv.cohorts[0].title = String::from("Arm1");
    surv.times[0] = Cell::number(2.0);
    surv.times[1] = Cell::number(5.0);
    surv.times[2] = Cell::excluded_number(3.0);
    surv.times[3] = Cell::number(8.0);
    for r in 0..4 {
        surv.cohorts[0].cells[r][0] = Cell::number(1.0);
    }
    let ds_surv = DataSheet::new(SheetId::new("surv-f43"), "SurvF43", TableArchetype::Survival(surv))?;
    let mut doc_surv = ProjectDocument::default();
    doc_surv.add_data_sheet(ds_surv.clone())?;
    let gs_surv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-surv-f43"), &ds_surv)?;
    let sc_surv = compile_graph(&gs_surv, &doc_surv)?;
    assert_eq!(count_excluded_marks(&sc_surv), 1, "Survival UnifiedV1 must draw 1 open grey excluded mark");

    // 4. Histogram: excluded value stays out of bins and draws as open grey mark on baseline.
    let mut gs_hist = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hist-f43"), &ds_col)?;
    gs_hist.spec.kind = GraphKind::Histogram;
    let sc_hist = compile_graph(&gs_hist, &doc_col)?;
    assert_eq!(count_excluded_marks(&sc_hist), 1, "Histogram UnifiedV1 must draw 1 open grey excluded mark");
    Ok(())
}

#[test]
fn cb_740_km_ci_band_clamps_under_zoomed_y_and_extends_to_trailing_censor() -> TestResult {
    let mut doc = ProjectDocument::new("CB-740")?;
    let mut surv = SurvivalTable::new(1, 5)?;
    // Events at t=1,2,3 (CI dips below 0.5) plus a trailing censor at t=10.
    let rows = [(1.0, 1.0), (2.0, 1.0), (3.0, 1.0), (5.0, 0.0), (10.0, 0.0)];
    for (r, &(t, st)) in rows.iter().enumerate() {
        if let Some(tc) = surv.times.get_mut(r) {
            *tc = Cell::number(t);
        }
        if let Some(sc) = surv.cohorts.first_mut().and_then(|c| c.cells.get_mut(r)).and_then(|row| row.first_mut()) {
            *sc = Cell::number(st);
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("surv-740"), "Surv", TableArchetype::Survival(surv))?)?;
    let ds_ref = doc.data_sheet(&SheetId::new("surv-740")).ok_or("missing surv-740")?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-740"), ds_ref)?;
    if let Some(seg) = gs.spec.y_axis.segments.first_mut() {
        seg.min = Some(50.0);
        seg.max = Some(100.0);
    }
    if let Some(s) = gs.spec.series.first_mut()
        && let GraphicalDataObject::KaplanMeierStep { ref mut show_greenwood_ci, ref mut ci_dashed, .. } = s.gdo
    {
        *show_greenwood_ci = true;
        *ci_dashed = false;
    }
    let sc = compile_graph(&gs, &doc)?;
    let r = sc.plot_rect_pt;
    // Find the filled semi-transparent CI ribbon polygon and verify it extends to t=10 (near r.right()).
    let ci_max_x = sc
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: None, .. } if f.color.a > 0 && f.color.a < 255 => path
                .commands
                .iter()
                .filter_map(|c| match *c {
                    curvebook_chart::PathCmd::MoveTo(pt) | curvebook_chart::PathCmd::LineTo(pt) => Some(pt.x),
                    _ => None,
                })
                .reduce(f64::max),
            _ => None,
        })
        .reduce(f64::max);
    let max_x = ci_max_x.ok_or("expected KM CI ribbon polygon under zoomed Y=[0.5, 1.0]")?;
    assert!(max_x >= r.x + 0.85 * r.width, "KM CI ribbon must extend to trailing censor at t=10 (max_x={max_x}, plot_right={})", r.right());
    Ok(())
}

#[test]
fn cb_742_mv_categorical_log_y_ignores_non_positive_values_for_auto_range() -> TestResult {
    let mut doc = ProjectDocument::new("CB-742")?;
    let mut mv = MultipleVariablesTable::new(2, 5)?;
    if let Some(c0) = mv.variables.get_mut(0) {
        c0.title = String::from("Group");
        c0.role = VariableRole::Categorical;
    }
    if let Some(c1) = mv.variables.get_mut(1) {
        c1.title = String::from("Conc");
        c1.role = VariableRole::Continuous;
    }
    for (r, &v) in [0.001, 0.1, 10.0, 1000.0, -5.0].iter().enumerate() {
        if let Some(c) = mv.variables.get_mut(0).and_then(|col| col.cells.get_mut(r)) {
            *c = Cell::text("A");
        }
        if let Some(c) = mv.variables.get_mut(1).and_then(|col| col.cells.get_mut(r)) {
            *c = Cell::number(v);
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("mv-742"), "MV", TableArchetype::MultipleVariables(mv))?)?;
    let ds_ref = doc.data_sheet(&SheetId::new("mv-742")).ok_or("missing mv-742")?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-742"), ds_ref)?;
    gs.spec.kind = GraphKind::MultipleVariables;
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary {
            gdo: GraphicalDataObject::AlignedDotPlot {
                marker: MarkerStyle::default(),
                summary: curvebook_doc::SummaryMeasure::Median,
                show_crossbar: true,
            },
            y_error_bars: None,
        },
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Constant(Rgba8::rgb(0, 114, 178)),
        size: SizeChannelMapping::Constant { radius_pt: 3.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    if let Some(seg) = gs.spec.y_axis.segments.first_mut() {
        seg.scale = AxisScale::Log10;
    }
    let sc = compile_graph(&gs, &doc)?;
    // All 4 positive observations (0.001, 0.1, 10, 1000) must be plotted; -5.0 must not poison Y range to [10, 10000].
    assert_eq!(sc.plotted_points.len(), 4, "all 4 positive observations must remain visible on log-Y");
    Ok(())
}

#[test]
fn cb_745_bubble_scatter_missing_continuous_color_renders_as_unassigned() -> TestResult {
    let mut doc = ProjectDocument::new("CB-745")?;
    let mut mv = MultipleVariablesTable::new(3, 3)?;
    for (idx, name) in ["X", "Y", "Color"].iter().enumerate() {
        if let Some(col) = mv.variables.get_mut(idx) {
            col.title = String::from(*name);
            col.role = VariableRole::Continuous;
        }
    }
    let rows = [(1.0, 2.0, Cell::number(10.0)), (2.0, 4.0, Cell::empty()), (3.0, 6.0, Cell::number(20.0))];
    for (r, (x, y, c)) in rows.into_iter().enumerate() {
        if let Some(cell) = mv.variables.get_mut(0).and_then(|col| col.cells.get_mut(r)) {
            *cell = Cell::number(x);
        }
        if let Some(cell) = mv.variables.get_mut(1).and_then(|col| col.cells.get_mut(r)) {
            *cell = Cell::number(y);
        }
        if let Some(cell) = mv.variables.get_mut(2).and_then(|col| col.cells.get_mut(r)) {
            *cell = c;
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("mv-745"), "MV", TableArchetype::MultipleVariables(mv))?)?;
    let ds_ref = doc.data_sheet(&SheetId::new("mv-745")).ok_or("missing mv-745")?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-745"), ds_ref)?;
    gs.spec.kind = GraphKind::MultipleVariables;
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::continuous(
            2,
            curvebook_palette::ColorRamp::Named { id: curvebook_palette::ColormapId::Viridis, reversed: false },
            None,
        ),
        size: SizeChannelMapping::Constant { radius_pt: 4.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let sc = compile_graph(&gs, &doc)?;
    let row1 = sc.plotted_points.iter().find(|p| p.source_cell.row == 1).ok_or("missing row 1 plotted point")?;
    assert!(row1.series_label.contains("Unassigned"), "blank continuous color value must render as Unassigned, got {:?}", row1.series_label);
    Ok(())
}
