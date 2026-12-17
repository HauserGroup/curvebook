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
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, CiBound, DataSheet, GlmFamily, GlmSpec, MultipleVariablesTable, ResultCell, ResultSheet,
    ResultStatus, ResultTab, ResultTabKind, SheetId, TableArchetype, VariableRole,
};
use curvebook_stats_regression::regression::run_glm_analysis;
use curvebook_stats_regression::run_regression_analysis as run_analysis;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

fn load_poisson_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/stats/tests/oracles/glm_and_nb_oracles.json",
        include_str!("../../../stats/tests/oracles/glm_and_nb_oracles.json"),
    )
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
    let glm_spec = GlmSpec {
        family: GlmFamily::Poisson,
        response_column: 0,
        predictor_columns: vec![1, 2],
        reference_levels: vec![(1, String::from("Focused"))],
        compute_vif: false,
        ..Default::default()
    };
    let spec =
        AnalysisSpec::new(SheetId::new("pois-oracle-res"), SheetId::new("pois-oracle-data"), AnalysisKind::GeneralizedLinearModel(glm_spec.clone()))
            .unwrap();

    let result = run_analysis(&sheet, &spec).unwrap();
    let direct_glm = run_glm_analysis(&sheet, &spec, &glm_spec).unwrap();
    assert_eq!(direct_glm.scalars, result.scalars);
    assert_eq!(result.status, ResultStatus::UpToDate);
    let eq_chk =
        result.checklist.iter().find(|c| c.assumption == "Equidispersion assumption (Poisson)").expect("missing equidispersion checklist item");
    assert_eq!(eq_chk.status, ChecklistStatus::Info);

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
