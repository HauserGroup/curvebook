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
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, CiBound, CoxTieMethod, DataSheet, GlmFamily, GlmSpec, MultipleVariablesTable, ResultCell,
    ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SurvivalAnalysisSpec, TableArchetype, VariableRole,
};
use curvebook_stats::run_analysis;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

fn load_poisson_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/stats/tests/oracles/glm_and_nb_oracles.json", include_str!("../oracles/glm_and_nb_oracles.json"))
        .expect("valid R 4.6.1 GLM/NB oracle case file")
}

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
fn poisson_glm_result_sheet_matches_r_with_explicit_reference_and_zeros() {
    let oracles = load_poisson_oracles();
    let case_id = "glm_poisson_result_sheet_explicit_ref_zeros";
    let case = oracles.case(case_id).unwrap();
    let events = case.input_f64_vec(&oracles.file, "events").unwrap();
    let programs = case.input_str_vec(&oracles.file, "programs").unwrap();
    let scores = case.input_f64_vec(&oracles.file, "scores").unwrap();

    let n = events.len();
    let mut mv = MultipleVariablesTable::new(3, n).unwrap();
    mv.variables[0].title = String::from("Events");
    mv.variables[1].title = String::from("Program");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Score");

    for r in 0..n {
        mv.variables[0].cells[r] = Cell::number(events[r]);
        mv.variables[1].cells[r] = Cell::text(&programs[r]);
        mv.variables[2].cells[r] = Cell::number(scores[r]);
    }
    assert_eq!(mv.variables[1].ordered_levels().first().map(|s| s.level.as_str()), Some("Control"), "Focused must be a non-default reference level");

    let sheet = DataSheet::new(SheetId::new("pois-oracle-data"), "Poisson oracle data", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec = AnalysisSpec::new(
        SheetId::new("pois-oracle-res"),
        SheetId::new("pois-oracle-data"),
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Poisson,
            response_column: 0,
            predictor_columns: vec![1, 2],
            reference_levels: vec![(1, String::from("Focused"))],
            compute_vif: false,
            ..Default::default()
        }),
    )
    .unwrap();

    let result = run_analysis(&sheet, &spec).unwrap();
    assert_eq!(result.status, ResultStatus::UpToDate);
    let eq_chk =
        result.checklist.iter().find(|c| c.assumption == "Equidispersion assumption (Poisson)").expect("missing equidispersion checklist item");
    assert_eq!(eq_chk.status, ChecklistStatus::Pass);

    // Parameter estimates, model-based SEs (dispersion = 1), Wald z/p, RRs, and 95% Wald CIs.
    let params_tab = tab_by_id(&result, "glm-poisson-params").unwrap();
    assert_eq!(params_tab.kind, ResultTabKind::ParametersAndConfidenceIntervals);
    assert_eq!(params_tab.column_headers, vec!["beta", "SE", "Wald z", "P value", "Rate Ratio", "95% CI (RR)"]);
    let row_labels = vec![
        String::from("Intercept"),
        String::from("Program[Control vs Focused]"),
        String::from("Program[Intensive vs Focused]"),
        String::from("Score"),
    ];
    assert_eq!(params_tab.row_labels, row_labels);
    assert_eq!(params_tab.rows.len(), row_labels.len());

    let mut beta = Vec::with_capacity(row_labels.len());
    let mut se = Vec::with_capacity(row_labels.len());
    let mut wald_z = Vec::with_capacity(row_labels.len());
    let mut p_value = Vec::with_capacity(row_labels.len());
    let mut rate_ratio = Vec::with_capacity(row_labels.len());
    let mut rr_ci_lo = Vec::with_capacity(row_labels.len());
    let mut rr_ci_hi = Vec::with_capacity(row_labels.len());
    for (row, label) in params_tab.rows.iter().zip(&row_labels) {
        beta.push(cell_num(&row[0], label));
        se.push(cell_num(&row[1], label));
        wald_z.push(cell_num(&row[2], label));
        p_value.push(cell_p_val(&row[3], label));
        rate_ratio.push(cell_num(&row[4], label));
        let (lo, hi) = cell_ci(&row[5], label);
        rr_ci_lo.push(lo);
        rr_ci_hi.push(hi);
    }

    // Fitted counts, Pearson residuals, deviance residuals, and row order preservation.
    let resid_tab = tab_by_id(&result, "glm-poisson-residuals").unwrap();
    assert_eq!(resid_tab.kind, ResultTabKind::Residuals);
    assert_eq!(resid_tab.column_headers, vec!["Observed Y", "Predicted count", "Pearson residual", "Deviance residual"]);
    let expected_row_labels: Vec<String> = (1..=n).map(|r| format!("Row {r}")).collect();
    assert_eq!(resid_tab.row_labels, expected_row_labels);
    assert_eq!(resid_tab.rows.len(), n);

    let mut fitted_counts = Vec::with_capacity(n);
    let mut pearson_residuals = Vec::with_capacity(n);
    let mut deviance_residuals = Vec::with_capacity(n);
    for (i, row) in resid_tab.rows.iter().enumerate() {
        let label = format!("Row {}", i + 1);
        assert_approx_eq(cell_num(&row[0], &label), events[i], 0.0, 0.0, &format!("{label} observed count"));
        fitted_counts.push(cell_num(&row[1], &label));
        pearson_residuals.push(cell_num(&row[2], &label));
        deviance_residuals.push(cell_num(&row[3], &label));
    }

    oracles.assert_case(
        case_id,
        &[
            ("beta", beta.into()),
            ("se", se.into()),
            ("wald_z", wald_z.into()),
            ("p_value", p_value.into()),
            ("rate_ratio", rate_ratio.into()),
            ("rr_ci_lo", rr_ci_lo.into()),
            ("rr_ci_hi", rr_ci_hi.into()),
            ("residual_deviance", scalar_val(&result, "Residual deviance").unwrap().into()),
            ("pearson_dispersion", scalar_val(&result, "Pearson dispersion").unwrap().into()),
            ("aic", scalar_val(&result, "AIC").unwrap().into()),
            ("fitted_counts", fitted_counts.into()),
            ("pearson_residuals", pearson_residuals.into()),
            ("deviance_residuals", deviance_residuals.into()),
        ],
    );
}

#[test]
fn cox_ph_result_sheets_match_r_across_tie_methods_and_efron_baseline() {
    let oracles = CaseFile::from_json_str("crates/stats/tests/oracles/survival_and_cox.json", include_str!("../oracles/survival_and_cox.json"))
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
