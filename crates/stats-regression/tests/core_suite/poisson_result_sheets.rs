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

#[test]
fn poisson_and_negbin_rare_event_means_below_1e12_are_not_clamped() {
    use curvebook_doc::{GlmFamily, GlmSpec};

    // Rare-event Poisson GLM: steep positive slope drives early fitted means mu < 1e-12 (eta ~ -35).
    // Verify pearson_chi2, dispersion_pearson, and row residuals use exact positive mu rather than
    // clamping mu up to 1e-12.
    let xs_p = [-25.0, -24.0, -23.0, -22.0, -21.0, 0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5];
    let ys_p = [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 12.0, 4.0, 60.0, 40.0, 350.0, 150.0, 900.0];
    let mut mv_p = MultipleVariablesTable::new(2, xs_p.len()).unwrap();
    mv_p.variables[0].title = String::from("Count");
    mv_p.variables[1].title = String::from("X");
    for i in 0..xs_p.len() {
        mv_p.variables[0].cells[i] = Cell::number(ys_p[i]);
        mv_p.variables[1].cells[i] = Cell::number(xs_p[i]);
    }
    let sh_p = DataSheet::new(SheetId::new("pois-rare"), "Rare Poisson", TableArchetype::MultipleVariables(mv_p)).unwrap();
    let res_p = run_analysis(
        &sh_p,
        &AnalysisSpec::new(
            SheetId::new("rare-p"),
            sh_p.id.clone(),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 0,
                predictor_columns: vec![1],
                ..Default::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    let resid_p = tab_by_id(&res_p, "glm-poisson-residuals").expect("poisson residuals tab");
    let mu0 = cell_num(&resid_p.rows[0][1], "mu0");
    assert!(mu0 > 0.0 && mu0 < 1e-12, "Poisson: expected sub-1e-12 fitted mean, got mu0={mu0:e}");
    let pearson0 = cell_num(&resid_p.rows[0][2], "pearson0");
    let dev0 = cell_num(&resid_p.rows[0][3], "dev0");
    // Exact analytical y = 0 Poisson residual: pearson = -sqrt(mu0), deviance = -sqrt(2 * mu0).
    // oracle: exact analytical closed-form residual at y = 0
    assert!((pearson0 + mu0.sqrt()).abs() <= 1e-9 * mu0.sqrt(), "Poisson pearson0={pearson0:e}, expected={:e}", -mu0.sqrt());
    assert!((dev0 + (2.0 * mu0).sqrt()).abs() <= 1e-9 * (2.0 * mu0).sqrt(), "Poisson dev0={dev0:e}");
    let expected_pearson_chi2: f64 = resid_p.rows.iter().map(|r| cell_num(&r[2], "p").powi(2)).sum();
    let got_pearson_chi2 = scalar_val(&res_p, "Pearson chi-square").expect("Pearson chi-square");
    assert_approx_eq(got_pearson_chi2, expected_pearson_chi2, 1e-9, 1e-9, "Poisson pearson_chi2 matches unclamped residuals");

    // Overdispersed NB2 GLM where Poisson init stays inside eta >= -25 while NB2 reweighting drives
    // the rare-event fitted mean mu0 < 1e-12.
    let xs_nb = [-11.0, -10.5, -10.0, 0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0];
    let ys_nb = [0.0, 0.0, 0.0, 1.0, 1.0, 8.0, 2.0, 40.0, 12.0, 150.0, 60.0, 500.0];
    let mut mv_nb = MultipleVariablesTable::new(2, xs_nb.len()).unwrap();
    mv_nb.variables[0].title = String::from("Count");
    mv_nb.variables[1].title = String::from("X");
    for i in 0..xs_nb.len() {
        mv_nb.variables[0].cells[i] = Cell::number(ys_nb[i]);
        mv_nb.variables[1].cells[i] = Cell::number(xs_nb[i]);
    }
    let sh_nb = DataSheet::new(SheetId::new("nb-rare"), "Rare NB2", TableArchetype::MultipleVariables(mv_nb)).unwrap();
    let res_nb = run_analysis(
        &sh_nb,
        &AnalysisSpec::new(
            SheetId::new("rare-nb"),
            sh_nb.id.clone(),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::NegativeBinomial,
                response_column: 0,
                predictor_columns: vec![1],
                ..Default::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    let resid_nb = tab_by_id(&res_nb, "glm-negbin-residuals").expect("negbin residuals tab");
    let expected_nb_chi2: f64 = resid_nb.rows.iter().map(|r| cell_num(&r[2], "p").powi(2)).sum();
    let got_nb_chi2 = scalar_val(&res_nb, "Pearson chi-square").expect("NB2 Pearson chi-square");
    assert_approx_eq(got_nb_chi2, expected_nb_chi2, 1e-9, 1e-9, "NB2 pearson_chi2 matches unclamped residuals");
    let nb_item = res_nb.checklist.iter().find(|c| c.assumption.contains("Overdispersion vs Poisson")).expect("NB2 LRT checklist");
    let nb_metric = nb_item.diagnostic_metric.as_deref().expect("metric");
    assert!(!nb_metric.contains("P = <"), "NB2 checklist must never emit 'P = <': {nb_metric}");
    assert!(!nb_metric.contains("NaN"), "NB2 checklist must never print raw NaN: {nb_metric}");
}

#[test]
fn issue_647_poisson_rare_design_converges_when_mle_exists() {
    use curvebook_doc::ChecklistStatus;
    use curvebook_math::ConfidenceLevel;
    use curvebook_math::linalg::DenseMatrix;
    use curvebook_stats_regression::regression::multiple_poisson_regression;

    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. 1-predictor rare Poisson design: only 1 positive count (rank(X_+) = 1 < 2), strictly inside
    //    the convex hull of the zero counts, with eta(-100) < -25 (Correia, Guimarães & Zylkin 2019).
    //    oracle: exact analytical Poisson score equation X^T(y - mu) = 0 and Fisher info (McCullagh & Nelder 1989).
    let x1 = [-100.0, -10.0, 0.0, 0.05];
    let y1 = [0.0, 0.0, 1.0, 0.0];
    let xm1 = DenseMatrix::from_row_major(4, 2, x1.iter().flat_map(|&v| [1.0, v]).collect()).unwrap();
    let fit1 = multiple_poisson_regression(&xm1, &y1, &["Intercept".into(), "X".into()], false, conf).unwrap();
    assert!(fit1.converged, "1D rare Poisson design with finite MLE must converge");
    assert!(fit1.terms.iter().all(|t| t.beta.is_finite() && t.se.is_finite() && t.se > 0.0));
    let s0: f64 = y1.iter().zip(fit1.predicted_means.iter()).map(|(&yi, &mi)| yi - mi).sum();
    let s1: f64 = x1.iter().zip(y1.iter().zip(fit1.predicted_means.iter())).map(|(&xi, (&yi, &mi))| xi * (yi - mi)).sum();
    assert!(s0.abs() < 1e-7 && s1.abs() < 1e-7, "1D Poisson score must vanish: ({s0:e}, {s1:e})");

    // 2. 2-predictor rare Poisson design with rank(X_+) = 2 < 3 (dim(ker(X_+)) = 1), zeros on both
    //    sides of x2 = 0, and eta(-50) < -25.
    let x2_a = [0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.5];
    let x2_b = [0.0, 0.0, -50.0, -5.0, 0.05, 0.05, -2.0];
    let y2 = [2.0, 5.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let xm2 = DenseMatrix::from_row_major(7, 3, (0..7).flat_map(|i| [1.0, x2_a[i], x2_b[i]]).collect()).unwrap();
    let fit2 = multiple_poisson_regression(&xm2, &y2, &["Intercept".into(), "X1".into(), "X2".into()], false, conf).unwrap();
    assert!(fit2.converged, "2D rare Poisson design (k=1) with finite MLE must converge");
    assert!(fit2.terms.iter().all(|t| t.beta.is_finite() && t.se.is_finite() && t.se > 0.0));
    for col in 0..3 {
        let sc: f64 = (0..7).map(|r| xm2.get(r, col).unwrap() * (y2[r] - fit2.predicted_means[r])).sum();
        assert!(sc.abs() < 1e-7, "2D (k=1) Poisson score col {col} must vanish: {sc:e}");
    }

    // 3. 2-predictor rare Poisson design with only 1 positive count (rank(X_+) = 1 < 3, dim(ker(X_+)) = 2)
    //    strictly inside the 2D convex hull of the zero counts, with eta < -25.
    let x3_a = [0.0, -50.0, -5.0, -5.0, 0.1, 0.1];
    let x3_b = [0.0, 0.0, 1.0, -1.0, 1.0, -1.0];
    let y3 = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let xm3 = DenseMatrix::from_row_major(6, 3, (0..6).flat_map(|i| [1.0, x3_a[i], x3_b[i]]).collect()).unwrap();
    let fit3 = multiple_poisson_regression(&xm3, &y3, &["Intercept".into(), "X1".into(), "X2".into()], false, conf).unwrap();
    assert!(fit3.converged, "2D rare Poisson design (k=2) with finite MLE must converge");
    assert!(fit3.terms.iter().all(|t| t.beta.is_finite() && t.se.is_finite() && t.se > 0.0));
    for col in 0..3 {
        let sc: f64 = (0..6).map(|r| xm3.get(r, col).unwrap() * (y3[r] - fit3.predicted_means[r])).sum();
        assert!(sc.abs() < 1e-7, "2D (k=2) Poisson score col {col} must vanish: {sc:e}");
    }

    // 4. Genuinely quasi-separated 2-predictor Poisson (k = 2, positive count on boundary of zeros)
    //    must STILL report converged == false.
    let xs_a = [0.0, 0.0, 0.0, -1.0, -2.0];
    let xs_b = [0.0, 1.0, -1.0, 0.0, 0.5];
    let ys = [1.0, 0.0, 0.0, 0.0, 0.0];
    let xms = DenseMatrix::from_row_major(5, 3, (0..5).flat_map(|i| [1.0, xs_a[i], xs_b[i]]).collect()).unwrap();
    let fit_sep = multiple_poisson_regression(&xms, &ys, &["Intercept".into(), "X1".into(), "X2".into()], false, conf).unwrap();
    assert!(!fit_sep.converged, "quasi-separated 2D Poisson design must not report converged");

    // 5. End-to-end GLM sheet reports converged == 1 and Info checklist on the rare design.
    let mut mv = MultipleVariablesTable::new(2, x1.len()).unwrap();
    mv.variables[0].title = String::from("Y");
    mv.variables[1].title = String::from("X");
    for i in 0..x1.len() {
        mv.variables[0].cells[i] = Cell::number(y1[i]);
        mv.variables[1].cells[i] = Cell::number(x1[i]);
    }
    let sh = DataSheet::new(SheetId::new("pois-647"), "Rare Poisson 647", TableArchetype::MultipleVariables(mv)).unwrap();
    let rs = run_analysis(
        &sh,
        &AnalysisSpec::new(
            SheetId::new("pois-647-res"),
            sh.id.clone(),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 0,
                predictor_columns: vec![1],
                ..Default::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(scalar_val(&rs, "Converged"), Some(1.0));
    assert!(rs.checklist.iter().any(|c| c.assumption == "Poisson IRLS convergence" && c.status == ChecklistStatus::Info));

    // 6. Degenerate edge cases remain rejected cleanly.
    assert!(multiple_poisson_regression(&xm1, &[0.0, 0.0, 0.0, 0.0], &["I".into(), "X".into()], false, conf).is_err());
    assert!(multiple_poisson_regression(&xm1, &[0.0, f64::NAN, 1.0, 0.0], &["I".into(), "X".into()], false, conf).is_err());
    assert!(multiple_poisson_regression(&xm1, &[0.0, f64::INFINITY, 1.0, 0.0], &["I".into(), "X".into()], false, conf).is_err());
}

#[test]
fn quasipoisson_constant_positive_counts_omits_zero_width_ci_and_fake_p() {
    use curvebook_doc::{GlmDispersionMode, GlmFamily, GlmSpec};

    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let ys = [5.0; 8];
    let mut mv = MultipleVariablesTable::new(2, xs.len()).unwrap();
    mv.variables[0].title = String::from("Y");
    mv.variables[1].title = String::from("X");
    for i in 0..xs.len() {
        mv.variables[0].cells[i] = Cell::number(ys[i]);
        mv.variables[1].cells[i] = Cell::number(xs[i]);
    }
    let sh = DataSheet::new(SheetId::new("qp-const5"), "QP Const 5", TableArchetype::MultipleVariables(mv)).unwrap();
    let rs = run_analysis(
        &sh,
        &AnalysisSpec::new(
            SheetId::new("qp-const5-res"),
            sh.id.clone(),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 0,
                predictor_columns: vec![1],
                dispersion_mode: GlmDispersionMode::QuasiPoisson,
                ..Default::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(scalar_val(&rs, "Pearson dispersion"), Some(0.0));
    assert!(scalar_val(&rs, "QAIC").is_none());
    assert!(scalar_val(&rs, "QAICc").is_none());
    let params = tab_by_id(&rs, "glm-poisson-params").expect("params tab");
    for row in &params.rows {
        assert_eq!(row[1], ResultCell::Empty, "SE must be Empty when phi == 0");
        assert_eq!(row[2], ResultCell::Empty, "t must be Empty when phi == 0");
        assert_eq!(row[3], ResultCell::Empty, "P must be Empty when phi == 0");
        assert_eq!(row[5], ResultCell::Empty, "RR CI must be Empty when phi == 0");
    }
    assert!(params.footnotes.iter().any(|f| f.contains("zero") && f.contains("unavailable")));
}

#[test]
fn glm_rejects_ulp_constant_predictor_with_intercept_across_families() {
    use curvebook_math::{ConfidenceLevel, DenseMatrix, MathError};
    use curvebook_stats_regression::StatsError;
    use curvebook_stats_regression::regression::{multiple_logistic_regression, multiple_negbin_regression, multiple_poisson_regression};

    let conf = ConfidenceLevel::DEFAULT_95;
    let names = [String::from("Intercept"), String::from("X")];
    let y_bin = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let y_cnt = [2.0, 3.0, 1.0, 2.0, 12.0, 14.0, 11.0, 15.0];
    let x_ulp_03 = [0.3, 0.3, 0.3, 0.3, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64];
    let x_ulp_1e8 = [1e8, 1e8, 1e8, 1e8, 1e8 + 1e-8, 1e8 + 1e-8, 1e8 + 1e-8, 1e8 + 1e-8];

    for (label, xs) in [("0.3 vs 0.1+0.2", x_ulp_03), ("1e8 +/- 1e-8", x_ulp_1e8)] {
        let x_mat = DenseMatrix::from_fn(xs.len(), 2, |r, c| if c == 0 { 1.0 } else { xs[r] }).unwrap();
        assert!(
            matches!(multiple_logistic_regression(&x_mat, &y_bin, &names, false, conf), Err(StatsError::Math(MathError::SingularMatrix { .. }))),
            "logistic GLM must reject ULP-constant predictor ({label})"
        );
        assert!(
            matches!(multiple_poisson_regression(&x_mat, &y_cnt, &names, false, conf), Err(StatsError::Math(MathError::SingularMatrix { .. }))),
            "poisson GLM must reject ULP-constant predictor ({label})"
        );
        assert!(
            matches!(multiple_negbin_regression(&x_mat, &y_cnt, &names, false, conf), Err(StatsError::Math(MathError::SingularMatrix { .. }))),
            "negbin GLM must reject ULP-constant predictor ({label})"
        );
    }
}

#[test]
fn linear_glm_hc1_sandwich_and_oos_preserve_scale_equivariance_and_omit_exact_fit_oos_cis() {
    use curvebook_doc::{CiBound, GlmDispersionMode, GlmFamily, GlmSpec};
    use curvebook_math::{ConfidenceLevel, DenseMatrix};
    use curvebook_stats_regression::glm_ext::predict_linear_oos;

    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let ys_unit = [2.1, 3.9, 6.4, 7.7, 10.5, 11.8, 14.3, 15.6];
    let x_oos = 4.5_f64;

    let run_scaled = |scale: f64| {
        let mut mv = MultipleVariablesTable::new(2, xs.len() + 1).unwrap();
        mv.variables[0].title = String::from("Y");
        mv.variables[1].title = String::from("X");
        for i in 0..xs.len() {
            mv.variables[0].cells[i] = Cell::number(ys_unit[i] * scale);
            mv.variables[1].cells[i] = Cell::number(xs[i]);
        }
        mv.variables[0].cells[xs.len()] = Cell::empty();
        mv.variables[1].cells[xs.len()] = Cell::number(x_oos);
        let sh = DataSheet::new(SheetId::new("lin-hc1"), "Lin HC1", TableArchetype::MultipleVariables(mv)).unwrap();
        run_analysis(
            &sh,
            &AnalysisSpec::new(
                SheetId::new("lin-hc1-res"),
                sh.id.clone(),
                AnalysisKind::GeneralizedLinearModel(GlmSpec {
                    family: GlmFamily::Linear,
                    response_column: 0,
                    predictor_columns: vec![1],
                    dispersion_mode: GlmDispersionMode::RobustSandwich,
                    emit_influence_diagnostics: true,
                    ..Default::default()
                }),
            )
            .unwrap(),
        )
        .unwrap()
    };

    let base = run_scaled(1.0);
    let cell_f = |c: &ResultCell| match *c {
        ResultCell::Number { value, .. } => value,
        ref other => panic!("expected Number, got {other:?}"),
    };
    let cell_ci = |c: &ResultCell| match *c {
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => (lo, hi),
        ref other => panic!("expected finite CI, got {other:?}"),
    };
    let base_p = tab_by_id(&base, "glm-linear-params").expect("base params");
    let base_oos = tab_by_id(&base, "glm-oos-predictions").expect("base oos");
    let base_diag = tab_by_id(&base, "glm-linear-diagnostics").expect("base diag");

    for scale in [1.0e-170_f64, 1.0e160_f64] {
        let rs = run_scaled(scale);
        let params = tab_by_id(&rs, "glm-linear-params").expect("params");
        assert!(
            !params.footnotes.iter().any(|f| f.contains("Exact linear fit")),
            "scale={scale:e}: noisy HC1 linear GLM must not emit false exact-fit footnote"
        );
        for r in 0..2 {
            let se = cell_f(&params.rows[r][1]);
            let se_ref = cell_f(&base_p.rows[r][1]) * scale;
            assert!((se - se_ref).abs() <= 1e-10 * se_ref.abs(), "scale={scale:e} row={r} SE mismatch: {se:e} vs {se_ref:e}");
            let t = cell_f(&params.rows[r][2]);
            let t_ref = cell_f(&base_p.rows[r][2]);
            assert!((t - t_ref).abs() <= 1e-10 * t_ref.abs().max(1.0), "scale={scale:e} row={r} t mismatch: {t} vs {t_ref}");
        }
        let oos = tab_by_id(&rs, "glm-oos-predictions").expect("oos");
        let se_fit = cell_f(&oos.rows[0][1]);
        let se_fit_ref = cell_f(&base_oos.rows[0][1]) * scale;
        assert!((se_fit - se_fit_ref).abs() <= 1e-10 * se_fit_ref.abs(), "scale={scale:e} OOS SE mismatch: {se_fit:e} vs {se_fit_ref:e}");
        let (ci_lo, ci_hi) = cell_ci(&oos.rows[0][2]);
        let (b_ci_lo, b_ci_hi) = cell_ci(&base_oos.rows[0][2]);
        assert!((ci_lo - b_ci_lo * scale).abs() <= 1e-10 * (b_ci_lo * scale).abs().max(scale));
        assert!((ci_hi - b_ci_hi * scale).abs() <= 1e-10 * (b_ci_hi * scale).abs().max(scale));
        let (pi_lo, pi_hi) = cell_ci(&oos.rows[0][3]);
        let (b_pi_lo, b_pi_hi) = cell_ci(&base_oos.rows[0][3]);
        assert!((pi_lo - b_pi_lo * scale).abs() <= 1e-10 * (b_pi_lo * scale).abs().max(scale));
        assert!((pi_hi - b_pi_hi * scale).abs() <= 1e-10 * (b_pi_hi * scale).abs().max(scale));

        let diag = tab_by_id(&rs, "glm-linear-diagnostics").expect("diag");
        assert!((cell_f(&diag.rows[0][3]) - cell_f(&base_diag.rows[0][3])).abs() <= 1e-10, "std resid at scale={scale:e}");
        assert!((cell_f(&diag.rows[0][6]) - cell_f(&base_diag.rows[0][6])).abs() <= 1e-10, "Cook's D at scale={scale:e}");
    }

    // Exact zero-residual linear GLM omits zero-width OOS CI and PI.
    let mut mv_ex = MultipleVariablesTable::new(2, xs.len() + 1).unwrap();
    mv_ex.variables[0].title = String::from("Y");
    mv_ex.variables[1].title = String::from("X");
    for i in 0..xs.len() {
        mv_ex.variables[0].cells[i] = Cell::number(2.0 * xs[i]);
        mv_ex.variables[1].cells[i] = Cell::number(xs[i]);
    }
    mv_ex.variables[0].cells[xs.len()] = Cell::empty();
    mv_ex.variables[1].cells[xs.len()] = Cell::number(x_oos);
    let sh_ex = DataSheet::new(SheetId::new("lin-exact-oos"), "Exact OOS", TableArchetype::MultipleVariables(mv_ex)).unwrap();
    let rs_ex = run_analysis(
        &sh_ex,
        &AnalysisSpec::new(
            SheetId::new("lin-exact-oos-res"),
            sh_ex.id.clone(),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![1],
                ..Default::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    let oos_ex = tab_by_id(&rs_ex, "glm-oos-predictions").expect("exact oos tab");
    assert!((cell_f(&oos_ex.rows[0][0]) - 9.0).abs() < 1e-12);
    assert_eq!(oos_ex.rows[0][2], ResultCell::Empty, "exact-fit OOS CI must be Empty");
    assert_eq!(oos_ex.rows[0][3], ResultCell::Empty, "exact-fit OOS PI must be Empty");

    let x_q = DenseMatrix::from_row_major(1, 2, vec![1.0, 4.5]).unwrap();
    let direct_zero = predict_linear_oos(&x_q, &[0.0, 2.0], &[vec![0.0, 0.0], vec![0.0, 0.0]], 0.0, 6.0, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(direct_zero[0].ci.0.is_nan() && direct_zero[0].ci.1.is_nan());
    assert!(direct_zero[0].pi.0.is_nan() && direct_zero[0].pi.1.is_nan());
}

#[test]
fn glm_ratio_cis_omit_collapsed_unity_at_1e17_and_profile_ci_converges_with_distant_x() {
    use curvebook_doc::{GlmFamily, GlmSpec, RegressionCiMethod};
    use curvebook_math::{ConfidenceLevel, DenseMatrix};
    use curvebook_stats_regression::glm_ext::{profile_ci_logistic, profile_ci_negbin, profile_ci_poisson};
    use curvebook_stats_regression::regression::{multiple_logistic_regression, multiple_negbin_regression, multiple_poisson_regression};

    let conf = ConfidenceLevel::DEFAULT_95;
    let names = [String::from("Intercept"), String::from("X")];

    // 1. x ~ 1e17 produces beta ~ 1e-17 where exp(beta_ci) collapses to [1.0, 1.0]: omit collapsed ratio CI.
    let x17 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0].map(|v| v * 1.0e17);
    let y_bin = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0];
    let y_cnt = [2.0, 3.0, 4.0, 5.0, 7.0, 9.0, 12.0, 16.0, 21.0, 28.0];
    let dm17 = DenseMatrix::from_fn(x17.len(), 2, |r, c| if c == 0 { 1.0 } else { x17[r] }).unwrap();

    let log17 = multiple_logistic_regression(&dm17, &y_bin, &names, false, conf).unwrap();
    assert!(log17.terms[1].exp_beta_ci.0.is_nan() && log17.terms[1].exp_beta_ci.1.is_nan(), "logistic OR CI must omit collapsed [1, 1]");
    let pois17 = multiple_poisson_regression(&dm17, &y_cnt, &names, false, conf).unwrap();
    assert!(pois17.terms[1].exp_beta_ci.0.is_nan() && pois17.terms[1].exp_beta_ci.1.is_nan(), "poisson RR CI must omit collapsed [1, 1]");
    let nb17 = multiple_negbin_regression(&dm17, &y_cnt, &names, false, conf).unwrap();
    assert!(nb17.terms[1].exp_beta_ci.0.is_nan() && nb17.terms[1].exp_beta_ci.1.is_nan(), "negbin IRR CI must omit collapsed [1, 1]");

    let mut mv = MultipleVariablesTable::new(2, x17.len()).unwrap();
    mv.variables[0].title = String::from("Y");
    mv.variables[1].title = String::from("X");
    for i in 0..x17.len() {
        mv.variables[0].cells[i] = Cell::number(y_bin[i]);
        mv.variables[1].cells[i] = Cell::number(x17[i]);
    }
    let sh = DataSheet::new(SheetId::new("log-1e17"), "Log 1e17", TableArchetype::MultipleVariables(mv)).unwrap();
    let rs = run_analysis(
        &sh,
        &AnalysisSpec::new(
            SheetId::new("log-1e17-res"),
            sh.id.clone(),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 0,
                predictor_columns: vec![1],
                ci_method: RegressionCiMethod::Wald,
                ..Default::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    let params = tab_by_id(&rs, "glm-logistic-params").expect("logistic params");
    let ratios = tab_by_id(&rs, "glm-logistic-ratios").expect("logistic ratios");
    assert_eq!(params.rows[1][5], ResultCell::Empty, "collapsed OR CI must be Empty on params tab");
    assert_eq!(ratios.rows[1][5], ResultCell::Empty, "collapsed OR CI must be Empty on ratios tab");
    assert!(matches!(ratios.rows[1][2], ResultCell::ConfidenceInterval { .. }), "beta CI on log-odds scale must remain finite");

    // 2. Distant-X (xfar = 1e8) profile-likelihood CIs match bulk-only profile CIs across Logistic, Poisson, and NB2.
    let x_log_bulk = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 4.0, 4.0, 4.0, 8.0, 8.0, 8.0, 16.0, 16.0, 16.0];
    let y_log_bulk = [1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    let d_lb = DenseMatrix::from_fn(x_log_bulk.len(), 2, |r, c| if c == 0 { 1.0 } else { x_log_bulk[r] }).unwrap();
    let fl_b = multiple_logistic_regression(&d_lb, &y_log_bulk, &names, false, conf).unwrap();
    let pl_b = profile_ci_logistic(
        &d_lb,
        &y_log_bulk,
        &[fl_b.terms[0].beta, fl_b.terms[1].beta],
        &[fl_b.terms[0].se, fl_b.terms[1].se],
        fl_b.log_lik_model,
        conf,
    )
    .unwrap();
    let mut xl = x_log_bulk.to_vec();
    xl.push(1.0e8);
    let mut yl = y_log_bulk.to_vec();
    yl.push(0.0);
    let d_lf = DenseMatrix::from_fn(xl.len(), 2, |r, c| if c == 0 { 1.0 } else { xl[r] }).unwrap();
    let fl_f = multiple_logistic_regression(&d_lf, &yl, &names, false, conf).unwrap();
    let pl_f =
        profile_ci_logistic(&d_lf, &yl, &[fl_f.terms[0].beta, fl_f.terms[1].beta], &[fl_f.terms[0].se, fl_f.terms[1].se], fl_f.log_lik_model, conf)
            .unwrap();
    for j in 0..2 {
        assert!(
            (pl_f[j].0 - pl_b[j].0).abs() < 1e-6 && (pl_f[j].1 - pl_b[j].1).abs() < 1e-6,
            "logistic profile CI j={j}: {:?} vs {:?}",
            pl_f[j],
            pl_b[j]
        );
    }

    let x_cb = [0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 4.0, 4.0, 8.0, 8.0, 24.0, 24.0, 48.0, 48.0, 96.0, 96.0, 240.0, 240.0];
    let y_pb = [100.0, 95.0, 62.0, 58.0, 36.0, 40.0, 14.0, 12.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let y_nb = [130.0, 60.0, 90.0, 31.0, 20.0, 55.0, 22.0, 6.0, 0.0, 4.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let d_cb = DenseMatrix::from_fn(x_cb.len(), 2, |r, c| if c == 0 { 1.0 } else { x_cb[r] }).unwrap();
    let mut xc = x_cb.to_vec();
    xc.push(1.0e8);
    let d_cf = DenseMatrix::from_fn(xc.len(), 2, |r, c| if c == 0 { 1.0 } else { xc[r] }).unwrap();

    let fp_b = multiple_poisson_regression(&d_cb, &y_pb, &names, false, conf).unwrap();
    let pp_b = profile_ci_poisson(
        &d_cb,
        &y_pb,
        &[fp_b.terms[0].beta, fp_b.terms[1].beta],
        &[fp_b.terms[0].se, fp_b.terms[1].se],
        fp_b.log_lik_model,
        None,
        conf,
    )
    .unwrap();
    let mut yp = y_pb.to_vec();
    yp.push(0.0);
    let fp_f = multiple_poisson_regression(&d_cf, &yp, &names, false, conf).unwrap();
    let pp_f = profile_ci_poisson(
        &d_cf,
        &yp,
        &[fp_f.terms[0].beta, fp_f.terms[1].beta],
        &[fp_f.terms[0].se, fp_f.terms[1].se],
        fp_f.log_lik_model,
        None,
        conf,
    )
    .unwrap();
    for j in 0..2 {
        assert!(
            (pp_f[j].0 - pp_b[j].0).abs() < 1e-6 && (pp_f[j].1 - pp_b[j].1).abs() < 1e-6,
            "poisson profile CI j={j}: {:?} vs {:?}",
            pp_f[j],
            pp_b[j]
        );
    }

    let fn_b = multiple_negbin_regression(&d_cb, &y_nb, &names, false, conf).unwrap();
    let pn_b = profile_ci_negbin(
        &d_cb,
        &y_nb,
        &[fn_b.terms[0].beta, fn_b.terms[1].beta],
        &[fn_b.terms[0].se, fn_b.terms[1].se],
        fn_b.theta,
        fn_b.log_lik_model,
        conf,
    )
    .unwrap();
    let mut yn = y_nb.to_vec();
    yn.push(0.0);
    let fn_f = multiple_negbin_regression(&d_cf, &yn, &names, false, conf).unwrap();
    let pn_f = profile_ci_negbin(
        &d_cf,
        &yn,
        &[fn_f.terms[0].beta, fn_f.terms[1].beta],
        &[fn_f.terms[0].se, fn_f.terms[1].se],
        fn_f.theta,
        fn_f.log_lik_model,
        conf,
    )
    .unwrap();
    for j in 0..2 {
        assert!(
            (pn_f[j].0 - pn_b[j].0).abs() < 1e-5 && (pn_f[j].1 - pn_b[j].1).abs() < 1e-5,
            "negbin profile CI j={j}: {:?} vs {:?}",
            pn_f[j],
            pn_b[j]
        );
    }
}

#[test]
fn linear_glm_type_iii_mixed_magnitude_groups_do_not_overflow() {
    use curvebook_doc::{GlmFamily, GlmSpec, VariableRole};

    let run_groups = |ys: [f64; 9]| {
        let groups = ["A", "A", "A", "B", "B", "B", "C", "C", "C"];
        let mut mv = MultipleVariablesTable::new(2, 9).unwrap();
        mv.variables[0].title = String::from("Y");
        mv.variables[1].title = String::from("Group");
        mv.variables[1].role = VariableRole::Categorical;
        for i in 0..9 {
            mv.variables[0].cells[i] = Cell::number(ys[i]);
            mv.variables[1].cells[i] = Cell::text(groups[i]);
        }
        let sh = DataSheet::new(SheetId::new("lin-t3-mix"), "Mix T3", TableArchetype::MultipleVariables(mv)).unwrap();
        run_analysis(
            &sh,
            &AnalysisSpec::new(
                SheetId::new("lin-t3-mix-res"),
                sh.id.clone(),
                AnalysisKind::GeneralizedLinearModel(GlmSpec {
                    family: GlmFamily::Linear,
                    response_column: 0,
                    predictor_columns: vec![1],
                    ..Default::default()
                }),
            )
            .unwrap(),
        )
        .unwrap()
    };

    // Mixed 1e-160 / 0.1 / 0.2 and 1e-160 / 1e160 / 2e160 groups must not overflow reduced RSS.
    let rs_small = run_groups([1e-160, 2e-160, 3e-160, 0.1, 0.1, 0.1, 0.2, 0.2, 0.2]);
    let t3_small = tab_by_id(&rs_small, "glm-linear-type-iii").expect("mixed 1e-160/0.1 must emit Type III tab");
    assert_eq!(t3_small.rows.len(), 1);
    assert!(matches!(t3_small.rows[0][0], ResultCell::Number { value, .. } if value.is_finite() && value > 0.05));

    let rs_huge = run_groups([1e-160, 2e-160, 3e-160, 1e160, 1e160, 1e160, 2e160, 2e160, 2e160]);
    let t3_huge = tab_by_id(&rs_huge, "glm-linear-type-iii").expect("mixed 1e-160/1e160 must emit Type III tab");
    assert_eq!(t3_huge.rows.len(), 1);

    // Non-degenerate mixed scale where F is finite (~1e10) must produce exact finite F & P.
    let rs_fin = run_groups([1e-6, 2e-6, 3e-6, 0.1, 0.1, 0.1, 0.2, 0.2, 0.2]);
    let t3_fin = tab_by_id(&rs_fin, "glm-linear-type-iii").expect("mixed 1e-6/0.1 Type III tab");
    assert!(matches!(t3_fin.rows[0][3], ResultCell::Number { value, .. } if value.is_finite() && value > 1e8));
}

#[test]
fn linear_glm_type_iii_and_nested_comparison_guard_ulp_constant_y_and_scale_1e_170_1e160() {
    use curvebook_doc::{FormulaTerm, GlmFamily, GlmSpec, ModelFormulaSpec, VariableRole};

    let cell_num_val = |c: &ResultCell| match *c {
        ResultCell::Number { value, .. } => value,
        ref other => panic!("expected Number, got {other:?}"),
    };
    let cell_p_val = |c: &ResultCell| match *c {
        ResultCell::PValue { raw, .. } => raw,
        ref other => panic!("expected PValue, got {other:?}"),
    };

    // 1. 3-level categorical + 1-ULP-constant Y must emit F = 0, P = 1 on both Type III and Nested F.
    let groups = ["G1", "G1", "G1", "G2", "G2", "G2", "G3", "G3", "G3"];
    let y_ulp = [0.3, 0.3, 0.3, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64, 0.3, 0.3, 0.3];
    let mut mv_ulp = MultipleVariablesTable::new(2, 9).unwrap();
    mv_ulp.variables[0].title = String::from("Y");
    mv_ulp.variables[1].title = String::from("Group");
    mv_ulp.variables[1].role = VariableRole::Categorical;
    for i in 0..9 {
        mv_ulp.variables[0].cells[i] = Cell::number(y_ulp[i]);
        mv_ulp.variables[1].cells[i] = Cell::text(groups[i]);
    }
    let sh_ulp = DataSheet::new(SheetId::new("lin-ulp-cat"), "ULP Cat", TableArchetype::MultipleVariables(mv_ulp)).unwrap();
    let rs_ulp = run_analysis(
        &sh_ulp,
        &AnalysisSpec::new(
            SheetId::new("lin-ulp-cat-res"),
            sh_ulp.id.clone(),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![1],
                nested_comparison: Some(ModelFormulaSpec { include_intercept: true, terms: Vec::new() }),
                ..Default::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    let t3 = tab_by_id(&rs_ulp, "glm-linear-type-iii").expect("Type III tab");
    assert_eq!(cell_num_val(&t3.rows[0][3]), 0.0, "1-ULP constant Y Type III F must be 0");
    assert_eq!(cell_p_val(&t3.rows[0][4]), 1.0, "1-ULP constant Y Type III P must be 1");
    assert_eq!(scalar_val(&rs_ulp, "Nested F"), Some(0.0), "1-ULP constant Y Nested F must be 0");
    assert_eq!(scalar_val(&rs_ulp, "Nested P value"), Some(1.0), "1-ULP constant Y Nested P must be 1");
    assert!(scalar_val(&rs_ulp, "Delta AICc (full - reduced)").is_none(), "constant Y Delta AICc must be omitted");

    // 2. Scale equivariance of nested F, P, and Delta AICc at 1e-170 and 1e160.
    let y_noisy = [2.1, 2.4, 1.9, 5.2, 4.8, 5.5, 8.9, 9.3, 8.7];
    let x_cov = [1.0, 2.0, 3.0, 1.5, 2.5, 3.5, 1.2, 2.2, 3.2];
    let run_nested_scale = |scale: f64| {
        let mut mv = MultipleVariablesTable::new(3, 9).unwrap();
        mv.variables[0].title = String::from("Y");
        mv.variables[1].title = String::from("Group");
        mv.variables[1].role = VariableRole::Categorical;
        mv.variables[2].title = String::from("X");
        for i in 0..9 {
            mv.variables[0].cells[i] = Cell::number(y_noisy[i] * scale);
            mv.variables[1].cells[i] = Cell::text(groups[i]);
            mv.variables[2].cells[i] = Cell::number(x_cov[i]);
        }
        let sh = DataSheet::new(SheetId::new("lin-nest-sc"), "Nest Scale", TableArchetype::MultipleVariables(mv)).unwrap();
        run_analysis(
            &sh,
            &AnalysisSpec::new(
                SheetId::new("lin-nest-sc-res"),
                sh.id.clone(),
                AnalysisKind::GeneralizedLinearModel(GlmSpec {
                    family: GlmFamily::Linear,
                    response_column: 0,
                    predictor_columns: vec![1, 2],
                    nested_comparison: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(2)] }),
                    ..Default::default()
                }),
            )
            .unwrap(),
        )
        .unwrap()
    };
    let base = run_nested_scale(1.0);
    let base_f = scalar_val(&base, "Nested F").expect("base Nested F");
    let base_p = scalar_val(&base, "Nested P value").expect("base Nested P");
    let base_daicc = scalar_val(&base, "Delta AICc (full - reduced)").expect("base Delta AICc");
    for scale in [1.0e-170_f64, 1.0e160_f64] {
        let rs = run_nested_scale(scale);
        let f = scalar_val(&rs, "Nested F").unwrap_or_else(|| panic!("scale={scale:e} missing Nested F"));
        let p = scalar_val(&rs, "Nested P value").unwrap_or_else(|| panic!("scale={scale:e} missing Nested P"));
        let daicc = scalar_val(&rs, "Delta AICc (full - reduced)").unwrap_or_else(|| panic!("scale={scale:e} missing Delta AICc"));
        assert!((f - base_f).abs() <= 1e-10 * base_f.abs(), "scale={scale:e} Nested F {f} vs {base_f}");
        assert!((p - base_p).abs() <= 1e-10 * base_p.abs().max(1e-12), "scale={scale:e} Nested P {p} vs {base_p}");
        assert!((daicc - base_daicc).abs() <= 1e-10 * base_daicc.abs().max(1.0), "scale={scale:e} Delta AICc {daicc} vs {base_daicc}");
    }
}

#[test]
fn glm_oos_predictions_preserve_nan_cov_and_omit_clamped_zero_width_cis() {
    use curvebook_doc::{GlmDispersionMode, GlmFamily, GlmSpec};
    use curvebook_math::{ConfidenceLevel, DenseMatrix};
    use curvebook_stats_regression::glm_ext::{predict_logistic_oos, predict_poisson_oos};

    // 1. Direct predict_{logistic,poisson}_oos must preserve NaN covariance instead of turning NaN into SE = 0.
    let x_q = DenseMatrix::from_row_major(1, 2, vec![1.0, 4.5]).unwrap();
    let nan_cov = DenseMatrix::from_row_major(2, 2, vec![f64::NAN; 4]).unwrap();
    let log_nan = predict_logistic_oos(&x_q, &[0.2, 0.5], &nan_cov, 0.5, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(log_nan[0].se_eta.is_nan(), "NaN cov must give se_eta = NaN, got {}", log_nan[0].se_eta);
    assert!(log_nan[0].prob_ci.0.is_nan() && log_nan[0].prob_ci.1.is_nan(), "NaN cov must omit logistic OOS CI");
    let pois_nan = predict_poisson_oos(&x_q, &[1.6, 0.0], &nan_cov, 1.96).unwrap();
    assert!(pois_nan[0].se_eta.is_nan(), "NaN cov must give se_eta = NaN, got {}", pois_nan[0].se_eta);
    assert!(pois_nan[0].rate_ci.0.is_nan() && pois_nan[0].rate_ci.1.is_nan(), "NaN cov must omit poisson OOS CI");

    // 2. End-to-end QuasiPoisson & RobustSandwich on constant positive counts with OOS row omit SE (eta) and CI.
    for mode in [GlmDispersionMode::QuasiPoisson, GlmDispersionMode::RobustSandwich] {
        let mut mv = MultipleVariablesTable::new(2, 9).unwrap();
        mv.variables[0].title = String::from("Y");
        mv.variables[1].title = String::from("X");
        for i in 0..8 {
            mv.variables[0].cells[i] = Cell::number(5.0);
            mv.variables[1].cells[i] = Cell::number((i + 1) as f64);
        }
        mv.variables[0].cells[8] = Cell::empty();
        mv.variables[1].cells[8] = Cell::number(4.5);
        let sh = DataSheet::new(SheetId::new("qp-oos-nan"), "QP OOS", TableArchetype::MultipleVariables(mv)).unwrap();
        let rs = run_analysis(
            &sh,
            &AnalysisSpec::new(
                SheetId::new("qp-oos-nan-res"),
                sh.id.clone(),
                AnalysisKind::GeneralizedLinearModel(GlmSpec {
                    family: GlmFamily::Poisson,
                    response_column: 0,
                    predictor_columns: vec![1],
                    dispersion_mode: mode,
                    ..Default::default()
                }),
            )
            .unwrap(),
        )
        .unwrap();
        let oos = tab_by_id(&rs, "glm-oos-predictions").expect("OOS tab");
        assert_eq!(oos.rows[0][1], ResultCell::Empty, "{mode:?}: SE (eta) must be Empty on NaN cov");
        assert_eq!(oos.rows[0][3], ResultCell::Empty, "{mode:?}: CI (count) must be Empty on NaN cov");
    }

    // 3. Distant-X OOS queries (x_new = 1e12) clamp both CI endpoints to the same cap -> omit zero-width CI.
    // Use a 20-point dataset where beta_1 > 2.5 * SE(beta_1) so eta +/- z*SE both exceed +50 at x_new = 1e12.
    let x_bin: Vec<f64> = (1..=20).map(f64::from).collect();
    let y_bin = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let mut mv_log = MultipleVariablesTable::new(2, 22).unwrap();
    mv_log.variables[0].title = String::from("Y");
    mv_log.variables[1].title = String::from("X");
    for i in 0..20 {
        mv_log.variables[0].cells[i] = Cell::number(y_bin[i]);
        mv_log.variables[1].cells[i] = Cell::number(x_bin[i]);
    }
    mv_log.variables[0].cells[20] = Cell::empty();
    mv_log.variables[1].cells[20] = Cell::number(10.0);
    mv_log.variables[0].cells[21] = Cell::empty();
    mv_log.variables[1].cells[21] = Cell::number(1.0e12);
    let sh_log = DataSheet::new(SheetId::new("log-oos-far"), "Log OOS Far", TableArchetype::MultipleVariables(mv_log)).unwrap();
    let rs_log = run_analysis(
        &sh_log,
        &AnalysisSpec::new(
            SheetId::new("log-oos-far-res"),
            sh_log.id.clone(),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 0,
                predictor_columns: vec![1],
                ..Default::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    let oos_log = tab_by_id(&rs_log, "glm-oos-predictions").expect("logistic OOS tab");
    assert!(matches!(oos_log.rows[0][3], ResultCell::ConfidenceInterval { .. }), "bulk logistic OOS CI stays finite");
    assert_eq!(oos_log.rows[1][3], ResultCell::Empty, "clamped distant-X logistic OOS CI must be Empty");

    let y_cnt = [2.0, 3.0, 4.0, 5.0, 7.0, 9.0, 12.0, 16.0, 21.0, 28.0];
    let mut mv_pois = MultipleVariablesTable::new(2, 12).unwrap();
    mv_pois.variables[0].title = String::from("Y");
    mv_pois.variables[1].title = String::from("X");
    for i in 0..10 {
        mv_pois.variables[0].cells[i] = Cell::number(y_cnt[i]);
        mv_pois.variables[1].cells[i] = Cell::number(x_bin[i]);
    }
    mv_pois.variables[0].cells[10] = Cell::empty();
    mv_pois.variables[1].cells[10] = Cell::number(5.0);
    mv_pois.variables[0].cells[11] = Cell::empty();
    mv_pois.variables[1].cells[11] = Cell::number(1.0e12);
    let sh_pois = DataSheet::new(SheetId::new("pois-oos-far"), "Pois OOS Far", TableArchetype::MultipleVariables(mv_pois)).unwrap();
    let rs_pois = run_analysis(
        &sh_pois,
        &AnalysisSpec::new(
            SheetId::new("pois-oos-far-res"),
            sh_pois.id.clone(),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 0,
                predictor_columns: vec![1],
                ..Default::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    let oos_pois = tab_by_id(&rs_pois, "glm-oos-predictions").expect("poisson OOS tab");
    assert!(matches!(oos_pois.rows[0][3], ResultCell::ConfidenceInterval { .. }), "bulk poisson OOS CI stays finite");
    assert_eq!(oos_pois.rows[1][3], ResultCell::Empty, "clamped distant-X poisson OOS CI must be Empty");
}
