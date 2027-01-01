//! D1 result-sheet oracle checks for Poisson GLM and Cox PH regression.
//!
//! Reference values were generated independently with R 4.6.1 (`stats::glm` and
//! `survival`) via `reference/glm_and_nb_oracles.R` and `reference/survival_and_cox.R`.
//! The Rust tests run offline against the full-precision stored R outputs.
//!
//! Model settings and case-design provenance:
//! - Poisson GLM (design modeled on UCLA OARC Poisson regression walkthrough,
//!   <https://stats.oarc.ucla.edu/r/dae/poisson-regression/>, and R `stats::summary.glm`,
//!   <https://search.r-project.org/R/refmans/stats/help/summary.glm.html>):
//!   `stats::glm(..., family = poisson(link = "log"), control = glm.control(epsilon = 1e-14, maxit = 100))`,
//!   inference via `summary(..., dispersion = 1)` (model-based SEs, Wald z and p), and
//!   95% Wald rate-ratio intervals `exp(confint.default(..., level = 0.95))`.
//! - Cox PH (design modeled on UCLA OARC survival walkthrough,
//!   <https://stats.oarc.ucla.edu/wp-content/uploads/2025/02/survival_r_full.html>, and R `survival`,
//!   <https://cran.r-project.org/web/packages/survival/refman/survival.html>):
//!   `survival::coxph(Surv(time, status) ~ regimen + biomarker, ties = ...)` across `efron`,
//!   `breslow`, and `exact`, 95% Wald HR intervals, likelihood-ratio chi-square, and Efron
//!   baseline `H_0(t)` / `S_0(t)` from `survfit` evaluated at retained design-column means.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, CiBound, CoxTieMethod, DataSheet, MultipleVariablesTable, ResultCell, ResultSheet,
    ResultStatus, ResultTab, ResultTabKind, SheetId, SurvivalAnalysisSpec, TableArchetype, VariableRole,
};
use curvebook_stats_survival::run_survival_and_cif_analysis as run_analysis;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

fn tab_by_id<'a>(sheet: &'a ResultSheet, id: &str) -> Option<&'a ResultTab> {
    sheet.tabs.iter().find(|t| t.id == id)
}

fn scalar_val(sheet: &ResultSheet, key: &str) -> Option<f64> {
    sheet.scalars.iter().find(|s| s.key == key).map(|s| s.value)
}

fn cell_num(cell: &ResultCell, label: &str) -> f64 {
    let Some(value) = cell.as_f64() else {
        assert!(cell.as_f64().is_some(), "{label}: expected Number or Integer cell, got {cell:?}");
        return f64::NAN;
    };
    value
}

fn cell_p_val(cell: &ResultCell, label: &str) -> f64 {
    let ResultCell::PValue { raw, .. } = cell else {
        assert!(matches!(cell, ResultCell::PValue { .. }), "{label}: expected PValue cell, got {cell:?}");
        return f64::NAN;
    };
    *raw
}

fn cell_ci(cell: &ResultCell, label: &str) -> (f64, f64) {
    let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } = cell else {
        assert!(
            matches!(cell, ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) }),
            "{label}: expected finite ConfidenceInterval cell, got {cell:?}"
        );
        return (f64::NAN, f64::NAN);
    };
    (*lo, *hi)
}

#[test]
fn cox_ph_result_sheets_match_r_across_tie_methods_and_efron_baseline() {
    let oracles = CaseFile::from_json_str(
        "crates/stats/tests/oracles/survival_and_cox.json",
        include_str!("../../../stats/tests/oracles/survival_and_cox.json"),
    )
    .expect("valid survival_and_cox oracle case file");
    let cid = "cox_result_sheet_ties_and_efron_baseline";
    let case = oracles.case(cid).unwrap();
    let times = case.input_f64_vec(&oracles.file, "time").unwrap();
    let statuses = case.input_f64_vec(&oracles.file, "status").unwrap();
    let regimens = case.input_str_vec(&oracles.file, "regimen").unwrap();
    let biomarkers = case.input_opt_f64_vec(&oracles.file, "biomarker").unwrap();

    let n = times.len();
    let mut mv = MultipleVariablesTable::new(4, n).unwrap();
    mv.variables[0].title = String::from("Time");
    mv.variables[1].title = String::from("Status");
    mv.variables[2].title = String::from("Regimen");
    mv.variables[2].lock_role(VariableRole::Categorical);
    mv.variables[3].title = String::from("Biomarker");

    for r in 0..n {
        mv.variables[0].cells[r] = Cell::number(times[r]);
        mv.variables[1].cells[r] = Cell::number(statuses[r]);
        mv.variables[2].cells[r] = Cell::text(regimens[r].as_str());
        mv.variables[3].cells[r] = biomarkers[r].map_or_else(Cell::empty, Cell::number);
    }
    assert_eq!(mv.variables[2].ordered_levels().first().map(|s| s.level.as_str()), Some("Control"), "ArmA must be a non-default reference level");

    // Retained complete-case design-column means must match R's colMeans(model.matrix(fit_efron)).
    let retained_indices: Vec<usize> = (0..n).filter(|&r| biomarkers[r].is_some()).collect();
    assert_eq!(retained_indices.len(), 18);
    let retained_n = retained_indices.len() as f64;
    let mean_ctrl = retained_indices.iter().filter(|&&r| regimens[r] == "Control").count() as f64 / retained_n;
    let mean_arm_b = retained_indices.iter().filter(|&&r| regimens[r] == "ArmB").count() as f64 / retained_n;
    let mean_bio = retained_indices.iter().filter_map(|&r| biomarkers[r]).sum::<f64>() / retained_n;
    oracles.assert_assertion(cid, "design_means", vec![mean_ctrl, mean_arm_b, mean_bio]);

    let sheet = DataSheet::new(SheetId::new("cox-oracle-data"), "Cox oracle data", TableArchetype::MultipleVariables(mv)).unwrap();

    let mut efron_result = None;
    for (tie_method, prefix) in [(CoxTieMethod::Efron, "efron"), (CoxTieMethod::Breslow, "breslow"), (CoxTieMethod::Exact, "exact")] {
        let spec = AnalysisSpec::new(
            SheetId::new(format!("cox-oracle-{tie_method:?}")),
            SheetId::new("cox-oracle-data"),
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column: 0,
                status_column: 1,
                predictor_columns: vec![2, 3],
                reference_levels: vec![(2, String::from("ArmA"))],
                tie_method,
                formula: None,
                covariate_profiles: Vec::new(),
                nested_comparison: None,
                emit_cox_snell_residuals: false,
                ci_method: Default::default(),
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
                status_codes: None,
            }),
        )
        .unwrap();
        let result = run_analysis(&sheet, &spec).unwrap();
        assert_eq!(result.status, ResultStatus::UpToDate);
        assert_approx_eq(scalar_val(&result, "Converged").unwrap(), 1.0, 0.0, 0.0, &format!("{tie_method:?} converged"));

        // Verify listwise exclusion of Row 8 with missing Biomarker (19 rows -> 18 retained).
        let alignment_chk = result
            .checklist
            .iter()
            .find(|c| c.assumption == "Complete-case row alignment")
            .unwrap_or_else(|| panic!("{tie_method:?}: missing listwise row alignment checklist entry"));
        assert_eq!(alignment_chk.status, ChecklistStatus::Info);
        assert_eq!(alignment_chk.diagnostic_metric.as_deref(), Some("1 row(s) omitted; 18 retained"));
        assert!(alignment_chk.explanation.contains("omitted 1 incomplete or excluded row(s) (18 complete row(s) retained)"));
        assert!(!result.checklist.iter().any(|c| c.assumption == "Numeric input validation"));

        let ph_tab = tab_by_id(&result, "cox-ph").unwrap();
        assert_eq!(ph_tab.kind, ResultTabKind::ParametersAndConfidenceIntervals);
        assert!(
            ph_tab.footnotes.iter().any(|f| f.contains("omitted 1 incomplete or excluded row(s) (18 complete row(s) retained)")),
            "{tie_method:?}: missing listwise footnote in {:?}",
            ph_tab.footnotes
        );
        assert_eq!(ph_tab.column_headers, vec!["beta", "SE", "Wald z", "P value", "Hazard Ratio", "95% CI (HR)", "Schoenfeld P"]);
        assert_eq!(ph_tab.row_labels, vec!["Regimen[Control vs ArmA]", "Regimen[ArmB vs ArmA]", "Biomarker"]);

        oracles.assert_assertion(cid, &format!("{prefix}.lr_chi2"), scalar_val(&result, "Likelihood ratio chi2").unwrap());
        oracles.assert_assertion(cid, &format!("{prefix}.lr_p"), scalar_val(&result, "Likelihood ratio P").unwrap());

        assert_eq!(ph_tab.rows.len(), 3);
        let beta: Vec<f64> = ph_tab.rows.iter().map(|r| cell_num(&r[0], prefix)).collect();
        let se: Vec<f64> = ph_tab.rows.iter().map(|r| cell_num(&r[1], prefix)).collect();
        let wald_z: Vec<f64> = ph_tab.rows.iter().map(|r| cell_num(&r[2], prefix)).collect();
        let p_vals: Vec<f64> = ph_tab.rows.iter().map(|r| cell_p_val(&r[3], prefix)).collect();
        let hr: Vec<f64> = ph_tab.rows.iter().map(|r| cell_num(&r[4], prefix)).collect();
        let (ci_lo, ci_hi): (Vec<f64>, Vec<f64>) = ph_tab.rows.iter().map(|r| cell_ci(&r[5], prefix)).unzip();
        oracles.assert_assertion(cid, &format!("{prefix}.beta"), beta);
        oracles.assert_assertion(cid, &format!("{prefix}.se"), se);
        oracles.assert_assertion(cid, &format!("{prefix}.wald_z"), wald_z);
        oracles.assert_assertion(cid, &format!("{prefix}.p"), p_vals);
        oracles.assert_assertion(cid, &format!("{prefix}.hr"), hr);
        oracles.assert_assertion(cid, &format!("{prefix}.hr_ci_lo"), ci_lo);
        oracles.assert_assertion(cid, &format!("{prefix}.hr_ci_hi"), ci_hi);

        if tie_method == CoxTieMethod::Efron {
            efron_result = Some(result);
        }
    }

    // Efron baseline cumulative hazard H_0(t) and survival S_0(t) at retained design-column means.
    let efron = efron_result.unwrap();
    let base_tab = tab_by_id(&efron, "cox-baseline-survival").unwrap();
    assert_eq!(base_tab.kind, ResultTabKind::BaselineSurvival);
    assert_eq!(base_tab.column_headers, vec!["Time", "Cumulative Hazard H0(t)", "Baseline Survival S0(t)"]);
    assert!(base_tab.footnotes.iter().any(|f| f.contains("sample covariate means")));

    assert_eq!(base_tab.rows.len(), 11);
    assert_approx_eq(cell_num(&base_tab.rows[0][0], "t0"), 0.0, 0.0, 0.0, "baseline t=0");
    assert_approx_eq(cell_num(&base_tab.rows[0][1], "H0(0)"), 0.0, 0.0, 0.0, "baseline H0(0)");
    assert_approx_eq(cell_num(&base_tab.rows[0][2], "S0(0)"), 1.0, 0.0, 0.0, "baseline S0(0)");

    let base_curve =
        efron.fitted_curves.iter().find(|c| c.equation_id == "cox_baseline" && c.data_set_index == 0).expect("missing cox_baseline overlay");
    assert_eq!(base_curve.points.len(), 11);
    assert_approx_eq(base_curve.points[0].x, 0.0, 0.0, 0.0, "baseline curve t=0");
    assert_approx_eq(base_curve.points[0].y, 1.0, 0.0, 0.0, "baseline curve S0(0)");

    let tab_times: Vec<f64> = base_tab.rows[1..].iter().map(|r| cell_num(&r[0], "time")).collect();
    let tab_h0: Vec<f64> = base_tab.rows[1..].iter().map(|r| cell_num(&r[1], "H0")).collect();
    let tab_s0: Vec<f64> = base_tab.rows[1..].iter().map(|r| cell_num(&r[2], "S0")).collect();
    let curve_times: Vec<f64> = base_curve.points[1..].iter().map(|p| p.x).collect();
    let curve_s0: Vec<f64> = base_curve.points[1..].iter().map(|p| p.y).collect();
    oracles.assert_assertion(cid, "efron.baseline_times", tab_times);
    oracles.assert_assertion(cid, "efron.baseline_cumhaz", tab_h0);
    oracles.assert_assertion(cid, "efron.baseline_surv", tab_s0);
    oracles.assert_assertion(cid, "efron.baseline_times", curve_times);
    oracles.assert_assertion(cid, "efron.baseline_surv", curve_s0);
}

#[test]
fn cox_schoenfeld_checklist_formats_sub_1e4_p_value_without_equals_sign() {
    // Construct strongly time-varying hazard ratios (X = +1 fails early, X = -1 fails late,
    // repeated over 80 subjects) so the global Schoenfeld PH test has P < 1e-4.
    let n = 80_usize;
    let mut mv = MultipleVariablesTable::new(3, n).unwrap();
    mv.variables[0].title = String::from("Time");
    mv.variables[1].title = String::from("Status");
    mv.variables[2].title = String::from("X");
    for i in 0..n {
        let t = (i + 1) as f64;
        let x = if !(20..60).contains(&i) { 1.0 } else { -1.0 };
        mv.variables[0].cells[i] = Cell::number(t);
        mv.variables[1].cells[i] = Cell::number(1.0);
        mv.variables[2].cells[i] = Cell::number(x);
    }
    let sheet = DataSheet::new(SheetId::new("cox-ph-p"), "Cox PH", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec = AnalysisSpec::new(
        SheetId::new("cox-ph-p-res"),
        sheet.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2],
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: curvebook_doc::RegressionCiMethod::Wald,
            event_code: None,
            censored_code: None,
            treat_other_as: curvebook_doc::SurvivalOtherValuePolicy::Exclude,
            status_codes: None,
            reference_levels: Vec::new(),
        }),
    )
    .unwrap();
    let res = run_analysis(&sheet, &spec).unwrap();
    let p_val = res.lookup_scalar("Global Schoenfeld P", None).expect("Global Schoenfeld P");
    assert!(p_val < 1e-4, "expected strongly violated PH test with P < 1e-4, got {p_val}");
    let item = res.checklist.iter().find(|c| c.assumption == "Proportional hazards assumption (Schoenfeld)").expect("Schoenfeld checklist");
    let metric = item.diagnostic_metric.as_deref().expect("metric");
    assert!(metric.contains("P < 0.0001"), "expected 'P < 0.0001' without '=', got: {metric}");
    assert!(!metric.contains("P = <"), "must never emit 'P = <', got: {metric}");
    assert!(!metric.contains("0.0000"), "must never collapse sub-1e-4 P to 0.0000, got: {metric}");
}

#[test]
fn cox_complete_case_omits_excluded_or_missing_predictor_row_before_status_validation() {
    // Row 0 has an invalid survival status code (99) AND an excluded predictor cell;
    // row 1 has an invalid survival status code (99) AND a missing predictor cell.
    // Both rows must be listwise omitted rather than aborting with InvalidParameter("survival_status").
    let mut mv = MultipleVariablesTable::new(3, 10).unwrap();
    mv.variables[0].title = String::from("Time");
    mv.variables[1].title = String::from("Status");
    mv.variables[2].title = String::from("X");

    mv.variables[0].cells[0] = Cell::number(1.0);
    mv.variables[1].cells[0] = Cell::number(99.0);
    let mut excl_cell = Cell::number(5.0);
    excl_cell.excluded = true;
    mv.variables[2].cells[0] = excl_cell;

    mv.variables[0].cells[1] = Cell::number(2.0);
    mv.variables[1].cells[1] = Cell::number(99.0);
    mv.variables[2].cells[1] = Cell::empty();

    let valid_rows =
        [(3.0, 1.0, 0.2), (4.0, 0.0, 0.8), (5.0, 1.0, 1.5), (6.0, 1.0, 0.4), (7.0, 0.0, 2.0), (8.0, 1.0, 1.1), (9.0, 1.0, 2.4), (10.0, 0.0, 0.6)];
    for (idx, &(t, st, x)) in valid_rows.iter().enumerate() {
        mv.variables[0].cells[idx + 2] = Cell::number(t);
        mv.variables[1].cells[idx + 2] = Cell::number(st);
        mv.variables[2].cells[idx + 2] = Cell::number(x);
    }

    let sheet = DataSheet::new(SheetId::new("cox-excl-status"), "Cox PH", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec = AnalysisSpec::new(
        SheetId::new("cox-excl-status-res"),
        sheet.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2],
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: true,
            ci_method: curvebook_doc::RegressionCiMethod::Wald,
            event_code: None,
            censored_code: None,
            treat_other_as: curvebook_doc::SurvivalOtherValuePolicy::Exclude,
            status_codes: None,
            reference_levels: Vec::new(),
        }),
    )
    .unwrap();
    let res = run_analysis(&sheet, &spec).unwrap();
    let acct = res.observation_accounting.as_ref().expect("accounting");
    assert_eq!(acct.analyzed, 8);
    // Cox-Snell tab emitted via partition_point lookup must have 8 rows with finite KM cumulative hazards.
    let cs_tab = res.tabs.iter().find(|t| t.id == "cox-snell-residuals").expect("cox-snell-residuals tab");
    assert_eq!(cs_tab.rows.len(), 8);
}

#[test]
fn cox_non_nested_omits_lrt_single_event_schoenfeld_is_nan_and_km_hr_names_groups() {
    use curvebook_doc::{FormulaTerm, ModelFormulaSpec};
    // 1. CB-1624: Cox non-nested comparison (full = X1 + X2, reduced = X3) must omit LRT and emit footnote.
    let mut mv = MultipleVariablesTable::new(5, 10).unwrap();
    for (i, t) in ["Time", "Status", "X1", "X2", "X3"].into_iter().enumerate() {
        mv.variables[i].title = String::from(t);
    }
    let rows = [
        (1.0, 1.0, 0.1, 1.0, 2.0),
        (2.0, 1.0, 0.5, 0.2, 1.1),
        (3.0, 0.0, 0.9, 1.5, 0.3),
        (4.0, 1.0, 1.2, 0.8, 2.5),
        (5.0, 1.0, 1.8, 2.1, 0.7),
        (6.0, 0.0, 2.0, 0.4, 1.9),
        (7.0, 1.0, 2.4, 1.7, 0.2),
        (8.0, 1.0, 2.9, 0.6, 2.8),
        (9.0, 0.0, 3.1, 2.3, 1.4),
        (10.0, 1.0, 3.6, 1.2, 0.9),
    ];
    for (r, &(t, st, x1, x2, x3)) in rows.iter().enumerate() {
        for (c, v) in [t, st, x1, x2, x3].into_iter().enumerate() {
            mv.variables[c].cells[r] = Cell::number(v);
        }
    }
    let sheet = DataSheet::new(SheetId::new("cox-non-nested"), "Cox non-nested", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec = AnalysisSpec::new(
        SheetId::new("cox-non-nested-res"),
        sheet.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2, 3, 4],
            tie_method: CoxTieMethod::Efron,
            formula: Some(ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(2), FormulaTerm::Main(3)] }),
            covariate_profiles: Vec::new(),
            nested_comparison: Some(ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(4)] }),
            emit_cox_snell_residuals: false,
            ci_method: curvebook_doc::RegressionCiMethod::Wald,
            event_code: None,
            censored_code: None,
            treat_other_as: curvebook_doc::SurvivalOtherValuePolicy::Exclude,
            status_codes: None,
            reference_levels: Vec::new(),
        }),
    )
    .unwrap();
    let res = run_analysis(&sheet, &spec).unwrap();
    let cmp_tab = tab_by_id(&res, "cox-nested-comparison").expect("cox-nested-comparison tab");
    assert!(cmp_tab.footnotes.iter().any(|f| f.contains("not nested")), "expected non-nested footnote, got {:?}", cmp_tab.footnotes);
    assert!(scalar_val(&res, "cox_nested_lrt_p").is_none(), "non-nested Cox LRT P must not be emitted");

    // 2. CB-1627: Single distinct event time (all events at t=5) makes Schoenfeld variance singular -> NaN (not 0 / P=1).
    let mut mv_s = MultipleVariablesTable::new(3, 6).unwrap();
    for (i, t) in ["Time", "Status", "X"].into_iter().enumerate() {
        mv_s.variables[i].title = String::from(t);
    }
    let s_rows = [(5.0, 1.0, 0.2), (5.0, 1.0, 1.1), (6.0, 0.0, 0.5), (7.0, 0.0, 1.8), (8.0, 0.0, 2.3), (9.0, 0.0, 0.9)];
    for (r, &(t, st, x)) in s_rows.iter().enumerate() {
        for (c, v) in [t, st, x].into_iter().enumerate() {
            mv_s.variables[c].cells[r] = Cell::number(v);
        }
    }
    let s_sheet = DataSheet::new(SheetId::new("cox-sing-schoenfeld"), "Cox single t", TableArchetype::MultipleVariables(mv_s)).unwrap();
    let s_spec = AnalysisSpec::new(
        SheetId::new("cox-sing-schoenfeld-res"),
        s_sheet.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2],
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: curvebook_doc::RegressionCiMethod::Wald,
            event_code: None,
            censored_code: None,
            treat_other_as: curvebook_doc::SurvivalOtherValuePolicy::Exclude,
            status_codes: None,
            reference_levels: Vec::new(),
        }),
    )
    .unwrap();
    let s_res = run_analysis(&s_sheet, &s_spec).unwrap();
    assert!(scalar_val(&s_res, "Global Schoenfeld P").is_none(), "singular Schoenfeld global P must be omitted");
    let ph_tab = tab_by_id(&s_res, "cox-ph").expect("cox-ph tab");
    for row in &ph_tab.rows {
        assert!(matches!(row.last(), Some(ResultCell::Empty)), "singular Schoenfeld P cell must be empty: {row:?}");
    }

    // 3. CB-1629: KM hazard-ratio tab footnote explicitly identifies Group A and Group B direction.
    let km_sheet = crate::common::survival_sheet(
        "km-hr-dir",
        &[
            ("Drug", &[(2.0, true), (5.0, true), (8.0, false), (10.0, true), (12.0, false), (15.0, false)]),
            ("Placebo", &[(1.0, true), (3.0, true), (4.0, true), (6.0, true), (7.0, false), (9.0, true)]),
        ],
    );
    let km_spec = AnalysisSpec::new(
        SheetId::new("km-hr-dir-res"),
        km_sheet.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: curvebook_doc::MultiplicitySpec::default(),
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            status_codes: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            reference_group: None,
            compute_rmst: false,
            rmst_horizon: None,
            display_metric: None,
        }),
    )
    .unwrap();
    let km_res = run_analysis(&km_sheet, &km_spec).unwrap();
    let hr_tab = tab_by_id(&km_res, "hazard-ratio").expect("hazard-ratio tab");
    assert!(
        hr_tab.footnotes.iter().any(|f| f.contains("Group A = \"Drug\"") && f.contains("Group B = \"Placebo\"")),
        "expected Group A/B direction footnote, got {:?}",
        hr_tab.footnotes
    );
}

#[test]
fn issue_647_cox_nested_model_check_resists_1e9_offsets() {
    use curvebook_doc::{FormulaTerm, ModelFormulaSpec};

    // Cox PH partial likelihood absorbs constant covariate shifts into h0(t); a non-nested ~1e9-offset
    // covariate must NOT be treated as nested, while a truly nested ~1e9-offset covariate must match unshifted LRT.
    let n = 10_usize;
    let times = [2.0, 4.0, 5.0, 7.0, 8.0, 10.0, 12.0, 15.0, 18.0, 20.0];
    let events = [1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
    let x1_raw = [4.0, 1.0, 7.0, 2.0, 9.0, 3.0, 6.0, 8.0, 5.0, 10.0];
    let x2_raw = [5.0, 10.0, 2.0, 8.0, 1.0, 9.0, 3.0, 6.0, 7.0, 4.0];
    let x3_raw = [2.0, 1.0, 4.0, 3.0, 6.0, 5.0, 8.0, 7.0, 10.0, 9.0];

    let build_sheet = |offset: f64| {
        let mut mv = MultipleVariablesTable::new(5, n).unwrap();
        for (i, t) in ["Time", "Status", "X1", "X2", "X3"].into_iter().enumerate() {
            mv.variables[i].title = String::from(t);
        }
        for r in 0..n {
            mv.variables[0].cells[r] = Cell::number(times[r]);
            mv.variables[1].cells[r] = Cell::number(events[r]);
            mv.variables[2].cells[r] = Cell::number(offset + x1_raw[r]);
            mv.variables[3].cells[r] = Cell::number(offset + x2_raw[r]);
            mv.variables[4].cells[r] = Cell::number(x3_raw[r]);
        }
        DataSheet::new(SheetId::new("cox-647-1e9"), "Cox 1e9", TableArchetype::MultipleVariables(mv)).unwrap()
    };

    let cox_spec = |sheet_id: &SheetId, nested_col: usize| {
        AnalysisSpec::new(
            SheetId::new("cox-647-res"),
            sheet_id.clone(),
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column: 0,
                status_column: 1,
                predictor_columns: vec![2, 3, 4],
                tie_method: CoxTieMethod::Efron,
                formula: Some(ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(2), FormulaTerm::Main(4)] }),
                covariate_profiles: Vec::new(),
                nested_comparison: Some(ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(nested_col)] }),
                emit_cox_snell_residuals: false,
                ci_method: curvebook_doc::RegressionCiMethod::Wald,
                event_code: None,
                censored_code: None,
                treat_other_as: curvebook_doc::SurvivalOtherValuePolicy::Exclude,
                status_codes: None,
                reference_levels: Vec::new(),
            }),
        )
        .unwrap()
    };

    let sh_1e9 = build_sheet(1.0e9);
    let rs_nn = run_analysis(&sh_1e9, &cox_spec(&sh_1e9.id, 3)).unwrap();
    let cmp_nn = tab_by_id(&rs_nn, "cox-nested-comparison").expect("cox-nested-comparison tab");
    assert!(cmp_nn.footnotes.iter().any(|f| f.contains("not nested")), "1e9-offset non-nested Cox must report not nested: {:?}", cmp_nn.footnotes);
    assert!(scalar_val(&rs_nn, "Cox nested LRT P").is_none(), "1e9-offset non-nested Cox LRT P must be omitted");

    let sh_0 = build_sheet(0.0);
    let rs_nested_0 = run_analysis(&sh_0, &cox_spec(&sh_0.id, 2)).unwrap();
    let rs_nested_1e9 = run_analysis(&sh_1e9, &cox_spec(&sh_1e9.id, 2)).unwrap();
    let p_0 = scalar_val(&rs_nested_0, "Cox nested LRT P").expect("unshifted nested Cox LRT P");
    let p_1e9 = scalar_val(&rs_nested_1e9, "Cox nested LRT P").expect("1e9 nested Cox LRT P");
    // oracle: exact Cox partial-likelihood translation invariance under constant covariate offset (Cox 1972).
    assert!((p_1e9 - p_0).abs() < 1e-6, "nested Cox LRT P must be shift-invariant: unshifted={p_0}, 1e9={p_1e9}");
}

#[test]
fn survival_adapters_omit_and_account_for_negative_and_blank_times_while_direct_routines_reject() {
    use curvebook_doc::{SurvivalObservation, SurvivalStatus, SurvivalTable};
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats_core::error::StatsError;
    use curvebook_stats_survival::survival::{CoxSubject, cox_ph_regression, kaplan_meier_curve};

    let km_surv_spec = |sid: &SheetId| {
        AnalysisSpec::new(
            SheetId::new(format!("r-{}", sid.as_str())),
            sid.clone(),
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: false,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: curvebook_doc::MultiplicitySpec::default(),
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
                status_codes: None,
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: None,
                display_metric: None,
            }),
        )
        .unwrap()
    };

    // 1. SurvivalTable KM adapter: negative time + blank time + valid t = 0.0 / -0.0 + normal rows.
    let mut t = SurvivalTable::new(1, 7).unwrap();
    t.cohorts[0].title = String::from("Arm");
    let st_rows: &[(Option<f64>, Option<f64>)] = &[
        (Some(-3.0), Some(1.0)), // invalid negative time -> omitted_invalid
        (None, Some(1.0)),       // blank time -> omitted_missing
        (Some(0.0), Some(0.0)),  // valid baseline t = 0 (censored)
        (Some(-0.0), Some(1.0)), // valid baseline t = -0.0 -> normalized to 0.0 (event)
        (Some(2.0), Some(1.0)),
        (Some(5.0), Some(0.0)),
        (None, None), // fully blank spacer row
    ];
    for (r, &(tm, st)) in st_rows.iter().enumerate() {
        t.times[r] = tm.map_or_else(Cell::empty, Cell::number);
        t.cohorts[0].cells[r][0] = st.map_or_else(Cell::empty, Cell::number);
    }
    let st_sheet = DataSheet::new(SheetId::new("surv-neg-blank"), "Surv neg", TableArchetype::Survival(t)).unwrap();
    let st_rs = run_analysis(&st_sheet, &km_surv_spec(&st_sheet.id)).expect("SurvivalTable KM must omit negative/blank rows and analyze valid rows");
    let st_acc = st_rs.observation_accounting.as_ref().expect("observation_accounting");
    assert_eq!(st_acc.analyzed, 4);
    assert_eq!(st_acc.events, Some(2));
    assert_eq!(st_acc.censored, Some(2));
    assert_eq!(st_acc.omitted_invalid, 1);
    assert_eq!(st_acc.omitted_missing, 1);
    assert!(
        st_rs.checklist.iter().any(|c| c.assumption == "Invalid negative survival times" && c.status == ChecklistStatus::Warn),
        "must warn on omitted negative survival times: {:?}",
        st_rs.checklist
    );
    assert!(
        st_rs.checklist.iter().any(|c| c.assumption == "Baseline time t = 0 observed" && c.status == ChecklistStatus::Info),
        "must note valid baseline event at t = 0: {:?}",
        st_rs.checklist
    );

    // 2. SurvivalTable KM with ONLY negative-time rows -> typed InsufficientSampleSize.
    let mut t_none = SurvivalTable::new(1, 2).unwrap();
    t_none.times[0] = Cell::number(-1.0);
    t_none.cohorts[0].cells[0][0] = Cell::number(1.0);
    t_none.times[1] = Cell::number(-4.0);
    t_none.cohorts[0].cells[1][0] = Cell::number(0.0);
    let t_none_sheet = DataSheet::new(SheetId::new("surv-all-neg"), "All neg", TableArchetype::Survival(t_none)).unwrap();
    assert!(matches!(run_analysis(&t_none_sheet, &km_surv_spec(&t_none_sheet.id)), Err(StatsError::InsufficientSampleSize { actual: 0, .. })));

    // 3. MultipleVariables KM & Cox PH adapters: negative time + blank row + valid t = 0.0 + normal rows.
    let mut mv = MultipleVariablesTable::new(4, 10).unwrap();
    for (i, title) in ["Time", "Status", "Group", "X"].iter().enumerate() {
        mv.variables[i].title = (*title).to_owned();
    }
    mv.variables[2].role = curvebook_doc::VariableRole::Categorical;
    let mv_rows = [
        (Some(-2.5), Some(1.0), "A", Some(0.5)), // negative time -> omitted_invalid
        (None, Some(1.0), "A", Some(1.0)),       // blank time -> omitted_missing
        (Some(0.0), Some(1.0), "A", Some(0.2)),  // valid t = 0 event
        (Some(-0.0), Some(0.0), "A", Some(0.8)), // valid t = -0.0 -> 0.0 censor
        (Some(2.0), Some(1.0), "A", Some(1.2)),
        (Some(4.0), Some(0.0), "A", Some(0.4)),
        (Some(3.0), Some(1.0), "B", Some(1.5)),
        (Some(6.0), Some(1.0), "B", Some(2.0)),
        (Some(8.0), Some(0.0), "B", Some(0.7)),
        (None, None, "", None), // blank spacer row
    ];
    for (r, &(tm, st, g, x)) in mv_rows.iter().enumerate() {
        mv.variables[0].cells[r] = tm.map_or_else(Cell::empty, Cell::number);
        mv.variables[1].cells[r] = st.map_or_else(Cell::empty, Cell::number);
        mv.variables[2].cells[r] = if g.is_empty() { Cell::empty() } else { Cell::text(g) };
        mv.variables[3].cells[r] = x.map_or_else(Cell::empty, Cell::number);
    }
    let mv_sheet = DataSheet::new(SheetId::new("mv-neg-blank"), "MV neg", TableArchetype::MultipleVariables(mv)).unwrap();
    let mv_km_spec = AnalysisSpec::new(
        SheetId::new("mv-km-res"),
        mv_sheet.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: curvebook_doc::MultiplicitySpec::default(),
            mv_time_column: Some(0),
            mv_status_column: Some(1),
            mv_group_column: Some(2),
            event_code: None,
            censored_code: None,
            status_codes: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            reference_group: None,
            compute_rmst: false,
            rmst_horizon: None,
            display_metric: None,
        }),
    )
    .unwrap();
    let mv_km_rs = run_analysis(&mv_sheet, &mv_km_spec).expect("MV KM must omit negative/blank rows");
    let mv_km_acc = mv_km_rs.observation_accounting.as_ref().expect("mv km accounting");
    assert_eq!(mv_km_acc.analyzed, 7);
    assert_eq!(mv_km_acc.omitted_invalid, 1);
    assert_eq!(mv_km_acc.omitted_missing, 1);
    assert!(mv_km_rs.checklist.iter().any(|c| c.assumption == "Invalid negative survival times" && c.status == ChecklistStatus::Warn));

    let cox_spec = AnalysisSpec::new(
        SheetId::new("mv-cox-res"),
        mv_sheet.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![3],
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: curvebook_doc::RegressionCiMethod::Wald,
            event_code: None,
            censored_code: None,
            status_codes: None,
            treat_other_as: Default::default(),
            reference_levels: Vec::new(),
        }),
    )
    .unwrap();
    let cox_rs = run_analysis(&mv_sheet, &cox_spec).expect("MV Cox PH must omit negative/blank rows");
    let cox_acc = cox_rs.observation_accounting.as_ref().expect("cox accounting");
    assert_eq!(cox_acc.analyzed, 7);
    assert_eq!(cox_acc.omitted_invalid, 1);
    assert_eq!(cox_acc.omitted_missing, 1);
    assert!(cox_rs.checklist.iter().any(|c| c.assumption == "Invalid negative survival times" && c.status == ChecklistStatus::Warn));

    // 4. Direct numerical routines MUST keep strict validation against negative / non-finite times.
    for bad_t in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let obs = [
            SurvivalObservation { row: 0, time: bad_t, status: SurvivalStatus::Event },
            SurvivalObservation { row: 1, time: 2.0, status: SurvivalStatus::Event },
        ];
        assert!(matches!(
            kaplan_meier_curve("Direct", &obs, true, ConfidenceLevel::DEFAULT_95),
            Err(StatsError::InvalidParameter { name: "survival_time", .. })
        ));
        let subs = [
            CoxSubject { time: bad_t, event: true, x: vec![1.0] },
            CoxSubject { time: 2.0, event: true, x: vec![2.0] },
            CoxSubject { time: 4.0, event: false, x: vec![3.0] },
        ];
        assert!(matches!(
            cox_ph_regression(&subs, &[String::from("X")], CoxTieMethod::Efron, ConfidenceLevel::DEFAULT_95),
            Err(StatsError::InvalidParameter { name: "cox_subject", .. })
        ));
    }
}

#[test]
fn survival_strict_default_status_rejects_unknown_and_reports_per_group_negative_times() {
    // 1. Default status policy on SurvivalTable must reject unknown numeric status codes (P1-07).
    let mut bad_st = curvebook_doc::SurvivalTable::new(2, 3).unwrap();
    bad_st.cohorts[0].title = String::from("Ctrl");
    bad_st.cohorts[1].title = String::from("Drug");
    for (r, &(t, c0, c1)) in [(1.0, 1.0, 0.0), (2.0, 2.0, 1.0), (3.0, 0.0, 0.0)].iter().enumerate() {
        bad_st.times[r] = Cell::number(t);
        bad_st.cohorts[0].cells[r][0] = Cell::number(c0);
        bad_st.cohorts[1].cells[r][0] = Cell::number(c1);
    }
    let bad_sheet = DataSheet::new(SheetId::new("surv-bad-status"), "Bad status", TableArchetype::Survival(bad_st)).unwrap();
    let km_spec = AnalysisSpec::new(
        SheetId::new("km-bad-status"),
        bad_sheet.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: curvebook_doc::MultiplicitySpec::default(),
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            status_codes: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            reference_group: None,
            compute_rmst: false,
            rmst_horizon: None,
            display_metric: None,
        }),
    )
    .unwrap();
    assert!(
        matches!(run_analysis(&bad_sheet, &km_spec), Err(curvebook_stats_core::error::StatsError::InvalidParameter { name: "survival_status", value }) if (value - 2.0).abs() < 1e-12),
        "default policy must reject unknown status code 2.0"
    );

    // 2. Per-group negative-time omission count and explicit invalid-input rule (SP5/SP5.2, P1-24).
    let mut neg_st = curvebook_doc::SurvivalTable::new(2, 5).unwrap();
    neg_st.cohorts[0].title = String::from("Ctrl");
    neg_st.cohorts[1].title = String::from("Drug");
    let rows: [(f64, Option<f64>, Option<f64>); 5] = [
        (-2.0, Some(1.0), Some(1.0)),
        (-1.0, Some(0.0), None),
        (1.0, Some(1.0), Some(1.0)),
        (2.0, Some(0.0), Some(1.0)),
        (3.0, Some(1.0), Some(0.0)),
    ];
    for (r, &(t, c0, c1)) in rows.iter().enumerate() {
        neg_st.times[r] = Cell::number(t);
        neg_st.cohorts[0].cells[r][0] = c0.map_or_else(Cell::empty, Cell::number);
        neg_st.cohorts[1].cells[r][0] = c1.map_or_else(Cell::empty, Cell::number);
    }
    let neg_sheet = DataSheet::new(SheetId::new("surv-per-group"), "Per group", TableArchetype::Survival(neg_st)).unwrap();
    let neg_spec = AnalysisSpec::new(SheetId::new("km-per-group"), neg_sheet.id.clone(), km_spec.kind.clone()).unwrap();
    let neg_rs = run_analysis(&neg_sheet, &neg_spec).expect("KM per-group neg time");
    let chk = neg_rs.checklist.iter().find(|c| c.assumption == "Invalid negative survival times").expect("neg-time checklist item");
    assert!(chk.explanation.contains("impossible values are invalid input"), "expected explicit rule: {}", chk.explanation);
    assert!(chk.explanation.contains("Ctrl: 2, Drug: 1"), "expected per-group omitted counts: {}", chk.explanation);
}

#[test]
fn survival_typed_status_codes_reconcile_inputs_and_reject_collisions() {
    use curvebook_doc::{MultiplicitySpec, SurvivalOtherValuePolicy, SurvivalStatusCode, SurvivalStatusCodes, SurvivalTable};
    use curvebook_stats_core::error::StatsError;

    // 1. KM on SurvivalTable with text codes ("dead"/"alive") + blank, excluded, unknown, and negative time.
    let mut st = SurvivalTable::new(1, 10).unwrap();
    st.cohorts[0].title = String::from("ArmA");
    let st_rows: [(Option<f64>, Option<&str>, bool); 10] = [
        (Some(1.0), Some("dead"), false),
        (Some(2.0), Some("Alive"), false),
        (Some(3.0), Some("dead"), false),
        (Some(4.0), Some("alive"), false),
        (Some(5.0), Some("dead"), false),
        (Some(6.0), Some("alive"), false),
        (Some(-3.0), Some("dead"), false), // negative time -> omitted_invalid
        (Some(7.0), Some("lost"), false),  // unknown code -> omitted_invalid + unknown_status_rows
        (Some(8.0), None, false),          // blank status -> omitted_missing
        (Some(9.0), Some("dead"), true),   // excluded -> omitted_excluded
    ];
    for (r, (t, s, excl)) in st_rows.into_iter().enumerate() {
        st.times[r] = t.map_or_else(Cell::empty, Cell::number);
        st.cohorts[0].cells[r][0] = match (s, excl) {
            (Some(lbl), true) => Cell { value: curvebook_doc::CellValue::Text(lbl.to_owned()), excluded: true },
            (Some(lbl), false) => Cell::text(lbl),
            (None, _) => Cell::empty(),
        };
    }
    let st_sheet = DataSheet::new(SheetId::new("surv-typed-st"), "SurvTyped", TableArchetype::Survival(st)).unwrap();
    let km_typed_spec = |sid: &SheetId,
                         ev: Option<SurvivalStatusCode>,
                         cen: Option<SurvivalStatusCode>,
                         legacy_ev: Option<f64>,
                         legacy_cen: Option<f64>,
                         policy: SurvivalOtherValuePolicy,
                         mv_cols: Option<(usize, usize, Option<usize>)>| {
        AnalysisSpec::new(
            SheetId::new("res-km-typed"),
            sid.clone(),
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: false,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: MultiplicitySpec::default(),
                mv_time_column: mv_cols.map(|(t, _, _)| t),
                mv_status_column: mv_cols.map(|(_, s, _)| s),
                mv_group_column: mv_cols.and_then(|(_, _, g)| g),
                event_code: legacy_ev,
                censored_code: legacy_cen,
                treat_other_as: policy,
                status_codes: (ev.is_some() || cen.is_some()).then_some(SurvivalStatusCodes { event: ev, censored: cen }),
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: None,
                display_metric: None,
            }),
        )
        .unwrap()
    };

    let km_st_rs = run_analysis(
        &st_sheet,
        &km_typed_spec(
            &st_sheet.id,
            Some(SurvivalStatusCode::Text(String::from("dead"))),
            Some(SurvivalStatusCode::Text(String::from("alive"))),
            None,
            None,
            SurvivalOtherValuePolicy::Exclude,
            None,
        ),
    )
    .expect("SurvivalTable text status codes must succeed");
    let st_acc = km_st_rs.observation_accounting.as_ref().expect("KM accounting");
    assert_eq!(st_acc.analyzed, 6);
    assert_eq!(st_acc.events, Some(3));
    assert_eq!(st_acc.censored, Some(3));
    assert_eq!(st_acc.omitted_invalid, 2, "1 negative time + 1 unknown status");
    assert_eq!(st_acc.omitted_excluded, 1);
    assert_eq!(st_acc.omitted_missing, 1);
    assert_eq!(st_acc.analyzed + st_acc.rows_omitted(), 10);
    assert!(km_st_rs.checklist.iter().any(|c| c.assumption == "Unknown survival status codes" && c.status == ChecklistStatus::Warn));
    assert!(km_st_rs.checklist.iter().any(|c| c.assumption == "Invalid negative survival times" && c.status == ChecklistStatus::Warn));
    assert!(km_st_rs.checklist.iter().any(|c| c.assumption == "Survival input accounting"));

    // 2. MV KM & Cox PH with text codes + numeric equivalence + accounting reconciliation.
    let mut mv = MultipleVariablesTable::new(3, 12).unwrap();
    mv.variables[0].title = String::from("Time");
    mv.variables[1].title = String::from("Status");
    mv.variables[1].role = VariableRole::Categorical;
    mv.variables[2].title = String::from("Dose");
    let mut mv_num = MultipleVariablesTable::new(3, 8).unwrap();
    mv_num.variables[0].title = String::from("Time");
    mv_num.variables[1].title = String::from("Status");
    mv_num.variables[2].title = String::from("Dose");

    let valid_rows: [(f64, &str, f64, f64); 8] = [
        (2.0, "dead", 2.0, 0.0),
        (3.0, "Dead", 2.0, 1.0),
        (4.0, "alive", 1.0, 0.0),
        (5.0, "dead", 2.0, 2.0),
        (6.0, "alive", 1.0, 1.0),
        (7.0, "dead", 2.0, 3.0),
        (8.0, "Alive", 1.0, 2.0),
        (10.0, "alive", 1.0, 3.0),
    ];
    for (r, (t, s_txt, s_num, x)) in valid_rows.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(t);
        mv.variables[1].cells[r] = Cell::text(s_txt);
        mv.variables[2].cells[r] = Cell::number(x);
        mv_num.variables[0].cells[r] = Cell::number(t);
        mv_num.variables[1].cells[r] = Cell::number(s_num);
        mv_num.variables[2].cells[r] = Cell::number(x);
    }
    // Row 8: negative time
    mv.variables[0].cells[8] = Cell::number(-2.0);
    mv.variables[1].cells[8] = Cell::text("dead");
    mv.variables[2].cells[8] = Cell::number(1.0);
    // Row 9: unknown status token
    mv.variables[0].cells[9] = Cell::number(4.5);
    mv.variables[1].cells[9] = Cell::text("withdrawn");
    mv.variables[2].cells[9] = Cell::number(2.0);
    // Row 10: blank status
    mv.variables[0].cells[10] = Cell::number(5.5);
    mv.variables[1].cells[10] = Cell::empty();
    mv.variables[2].cells[10] = Cell::number(1.5);
    // Row 11: excluded status
    mv.variables[0].cells[11] = Cell::number(6.5);
    mv.variables[1].cells[11] = Cell { value: curvebook_doc::CellValue::Text(String::from("dead")), excluded: true };
    mv.variables[2].cells[11] = Cell::number(2.5);

    let mv_sheet = DataSheet::new(SheetId::new("mv-typed-surv"), "MvTyped", TableArchetype::MultipleVariables(mv)).unwrap();
    let mv_num_sheet = DataSheet::new(SheetId::new("mv-num-surv"), "MvNum", TableArchetype::MultipleVariables(mv_num)).unwrap();

    // MV KM unknown code policy: Exclude vs Censor vs Event.
    let mv_km_ex = run_analysis(
        &mv_sheet,
        &km_typed_spec(
            &mv_sheet.id,
            Some(SurvivalStatusCode::Text(String::from("dead"))),
            Some(SurvivalStatusCode::Text(String::from("alive"))),
            None,
            None,
            SurvivalOtherValuePolicy::Exclude,
            Some((0, 1, None)),
        ),
    )
    .expect("MV KM text exclude");
    let km_acc = mv_km_ex.observation_accounting.as_ref().expect("MV KM accounting");
    assert_eq!(km_acc.analyzed, 8);
    assert_eq!(km_acc.events, Some(4));
    assert_eq!(km_acc.censored, Some(4));
    assert_eq!(km_acc.omitted_invalid, 2);
    assert_eq!(km_acc.omitted_excluded, 1);
    assert_eq!(km_acc.omitted_missing, 1);
    assert_eq!(km_acc.analyzed + km_acc.rows_omitted(), 12);
    assert_eq!(km_acc.ignored_non_numeric_cells, 0, "valid text status codes must not be counted as non-numeric");

    let mv_km_cens = run_analysis(
        &mv_sheet,
        &km_typed_spec(
            &mv_sheet.id,
            Some(SurvivalStatusCode::Text(String::from("dead"))),
            Some(SurvivalStatusCode::Text(String::from("alive"))),
            None,
            None,
            SurvivalOtherValuePolicy::Censor,
            Some((0, 1, None)),
        ),
    )
    .expect("MV KM text censor");
    assert_eq!(mv_km_cens.observation_accounting.as_ref().unwrap().censored, Some(5));

    let mv_km_ev = run_analysis(
        &mv_sheet,
        &km_typed_spec(
            &mv_sheet.id,
            Some(SurvivalStatusCode::Text(String::from("dead"))),
            Some(SurvivalStatusCode::Text(String::from("alive"))),
            None,
            None,
            SurvivalOtherValuePolicy::Event,
            Some((0, 1, None)),
        ),
    )
    .expect("MV KM text event");
    assert_eq!(mv_km_ev.observation_accounting.as_ref().unwrap().events, Some(5));

    let cox_typed_spec =
        |sid: &SheetId, ev: Option<SurvivalStatusCode>, cen: Option<SurvivalStatusCode>, legacy_ev: Option<f64>, legacy_cen: Option<f64>| {
            AnalysisSpec::new(
                SheetId::new("res-cox-typed"),
                sid.clone(),
                AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                    time_column: 0,
                    status_column: 1,
                    predictor_columns: vec![2],
                    reference_levels: Vec::new(),
                    tie_method: CoxTieMethod::Efron,
                    formula: None,
                    covariate_profiles: Vec::new(),
                    nested_comparison: None,
                    emit_cox_snell_residuals: false,
                    ci_method: curvebook_doc::RegressionCiMethod::Wald,
                    event_code: legacy_ev,
                    censored_code: legacy_cen,
                    treat_other_as: SurvivalOtherValuePolicy::Exclude,
                    status_codes: (ev.is_some() || cen.is_some()).then_some(SurvivalStatusCodes { event: ev, censored: cen }),
                }),
            )
            .unwrap()
        };

    let cox_txt = run_analysis(
        &mv_sheet,
        &cox_typed_spec(
            &mv_sheet.id,
            Some(SurvivalStatusCode::Text(String::from("dead"))),
            Some(SurvivalStatusCode::Text(String::from("alive"))),
            None,
            None,
        ),
    )
    .expect("Cox PH text status codes");
    let cox_num =
        run_analysis(&mv_num_sheet, &cox_typed_spec(&mv_num_sheet.id, None, None, Some(2.0), Some(1.0))).expect("Cox PH custom numeric codes");
    let c_acc = cox_txt.observation_accounting.as_ref().expect("Cox accounting");
    assert_eq!(c_acc.analyzed, 8);
    assert_eq!(c_acc.events, Some(4));
    assert_eq!(c_acc.censored, Some(4));
    assert_eq!(c_acc.omitted_invalid, 2);
    assert_eq!(c_acc.omitted_excluded, 1);
    assert_eq!(c_acc.omitted_missing, 1);
    assert_eq!(c_acc.analyzed + c_acc.rows_omitted(), 12);
    assert_eq!(c_acc.ignored_non_numeric_cells, 0);
    assert!(cox_txt.checklist.iter().any(|c| c.assumption == "Unknown survival status codes" && c.status == ChecklistStatus::Warn));
    assert!(cox_txt.checklist.iter().any(|c| c.assumption == "Invalid negative survival times" && c.status == ChecklistStatus::Warn));
    let ll_txt = scalar_val(&cox_txt, "Log-likelihood (model)").expect("cox txt log-lik");
    let ll_num = scalar_val(&cox_num, "Log-likelihood (model)").expect("cox num log-lik");
    assert!((ll_txt - ll_num).abs() < 1e-12, "text and numeric codings must yield identical Cox fits: {ll_txt} vs {ll_num}");

    // 3. Collision rejection across numeric, case-insensitive text, and cross-type pairs in both KM and Cox PH.
    type CollisionCase = (Option<SurvivalStatusCode>, Option<SurvivalStatusCode>, Option<f64>, Option<f64>);
    let collisions: [CollisionCase; 3] = [
        (None, None, Some(1.0), Some(1.0)),
        (Some(SurvivalStatusCode::Text(String::from("Event"))), Some(SurvivalStatusCode::Text(String::from("event"))), None, None),
        (Some(SurvivalStatusCode::Number(1.0)), Some(SurvivalStatusCode::Text(String::from("1"))), None, None),
    ];
    for (ev, cen, leg_ev, leg_cen) in collisions {
        assert!(matches!(
            run_analysis(
                &mv_sheet,
                &km_typed_spec(&mv_sheet.id, ev.clone(), cen.clone(), leg_ev, leg_cen, SurvivalOtherValuePolicy::Exclude, Some((0, 1, None)))
            ),
            Err(StatsError::InvalidParameter { name: "survival_status_codes", .. })
        ));
        assert!(matches!(
            run_analysis(&mv_sheet, &cox_typed_spec(&mv_sheet.id, ev, cen, leg_ev, leg_cen)),
            Err(StatsError::InvalidParameter { name: "survival_status_codes", .. })
        ));
    }

    // 4. Legacy strict mode: omitted codes still reject numeric code 2.0 on MV sheet.
    assert!(matches!(
        run_analysis(&mv_num_sheet, &cox_typed_spec(&mv_num_sheet.id, None, None, None, None)),
        Err(StatsError::InvalidParameter { name: "survival_status", .. })
    ));
}
