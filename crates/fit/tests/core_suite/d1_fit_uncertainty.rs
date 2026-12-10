#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! D1 reference oracles for fitting uncertainty (`R4.1`):
//! 1. Poisson nonlinear regression (`Y = exp(Intercept + Slope * X)`) with zero counts and
//!    Venzon–Moolgavkar (1988) profile-deviance confidence intervals.
//! 2. Globally shared weighted Gaussian regression (`straight_line` with shared `Slope`,
//!    unequal dataset sizes, and `1/|X|` weights) verifying covariance & pointwise CI/PI bands.
//!
//! Reference values: `crates/fit/tests/reference/fit_uncertainty.py` (`mpmath 1.4.1`, 80/120 digits,
//! corroborated with R 4.5.2). References: Bates & Watts (1988); Green (1984); McCullagh & Nelder (1989);
//! Motulsky & Christopoulos (2004); Seber & Wild (1989); Venzon & Moolgavkar (1988).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CiBound, FitMethod, FittedCurveOverlay, NonlinearFitSpec, ResultCell, ResultStatus, WeightingScheme,
};
use curvebook_fit::{CompiledDslModel, DatasetSeries, FitStatus, HookContext, ParameterNote, SolverConfig, execute_analysis, get_builtin_model};
use curvebook_math::ConfidenceLevel;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::{ActualValue, CaseFile};

use crate::common::{
    assert_gof_num, cell_num, find_param_exact_ds, find_tab, fit_with, rule_const, rule_shared, series_xy, tab_row, unwrap_finite_ci,
    xy_sheet_single, xy_sheet_staggered,
};

const GAUSS_EXACT_ABS_TOL: f64 = 1e-12;
const GAUSS_EXACT_REL_TOL: f64 = 1e-12;
const POISSON_DSL: &str = "Y = exp(Intercept + Slope * X)";

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/fit_uncertainty.json", include_str!("../oracles/fit_uncertainty.json"))
        .expect("valid fit_uncertainty.json")
}

fn ci_cell_pair(cell: &ResultCell, label: &str) -> Vec<f64> {
    let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } = *cell else {
        panic!("{label}: expected finite ConfidenceInterval cell, got {cell:?}");
    };
    vec![lo, hi]
}

fn independent_poisson_deviance_at_fixed_slope(xs: &[f64], ys: &[f64], slope: f64) -> f64 {
    let intercept = (ys.iter().sum::<f64>() / xs.iter().map(|&x| (slope * x).exp()).sum::<f64>()).ln();
    xs.iter()
        .zip(ys)
        .map(|(&x, &y)| {
            let mu = (intercept + slope * x).exp();
            if y == 0.0 { 2.0 * mu } else { 2.0 * (y * (y / mu).ln() - (y - mu)) }
        })
        .sum()
}

#[allow(clippy::too_many_arguments)]
fn verify_poisson_profile_level(
    oracles: &CaseFile,
    case_id: &str,
    model: &CompiledDslModel,
    series: &[DatasetSeries],
    xs: &[f64],
    ys: &[f64],
    confidence: ConfidenceLevel,
    chi2_key: &str,
    level_prefix: &str,
    min_deviance: f64,
) {
    let cfg = SolverConfig { method: FitMethod::PoissonDeviance, confidence, compute_profile_ci: true, ..SolverConfig::default() };
    let fit = fit_with(model, series, &cfg);
    assert_eq!(fit.status, FitStatus::Converged);

    for pname in ["Slope", "Intercept"] {
        let p = find_param_exact_ds(&fit, Some(0), pname);
        assert!(!p.notes.contains(&ParameterNote::UnboundedCi) && !p.notes.contains(&ParameterNote::Ambiguous));
        let (lo, hi) = unwrap_finite_ci((p.ci_lower, p.ci_upper), &format!("Poisson {pname} profile CI"));
        oracles.assert_assertion(case_id, &format!("{level_prefix}.{pname}"), vec![lo, hi]);
        for val in [lo, hi] {
            if pname == "Slope" {
                let dev_indep = independent_poisson_deviance_at_fixed_slope(xs, ys, val);
                oracles.assert_assertion(case_id, chi2_key, dev_indep - min_deviance);
            }
            let fixed_cfg = SolverConfig {
                method: FitMethod::PoissonDeviance,
                confidence,
                compute_profile_ci: false,
                parameter_rules: vec![rule_const(pname, val)],
                ..SolverConfig::default()
            };
            let refit = fit_with(model, series, &fixed_cfg);
            oracles.assert_assertion(case_id, chi2_key, refit.weighted_ss - fit.weighted_ss);
        }
    }
}

#[test]
fn poisson_log_linear_profile_deviance_intervals_match_independent_oracle() {
    let oracles = load_oracles();
    let case_id = "poisson_log_linear_profile_ci";
    let case = oracles.case(case_id).unwrap();
    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
    assert_eq!(ys.iter().filter(|&&y| y == 0.0).count(), 2);

    let model = CompiledDslModel::compile("poisson_log_linear", POISSON_DSL).unwrap();
    let series = [series_xy(0, "Counts", &xs, &ys)];
    let cfg95 =
        SolverConfig { method: FitMethod::PoissonDeviance, confidence: ConfidenceLevel::DEFAULT_95, compute_profile_ci: true, ..Default::default() };
    let fit = fit_with(&model, &series, &cfg95);
    assert_eq!((fit.status, fit.n_obs, fit.k_free, fit.df), (FitStatus::Converged, 10, 2, 8));

    let (p_int, p_slp) = (find_param_exact_ds(&fit, Some(0), "Intercept"), find_param_exact_ds(&fit, Some(0), "Slope"));
    assert!(fit.datasets[0].y_hat.iter().all(|&g| g > 0.0));
    oracles.assert_assertion(case_id, "param.Intercept.est", p_int.estimate);
    oracles.assert_assertion(case_id, "param.Slope.est", p_slp.estimate);
    oracles.assert_assertion(case_id, "param.Intercept.se", p_int.se);
    oracles.assert_assertion(case_id, "param.Slope.se", p_slp.se);
    oracles.assert_assertion(case_id, "mu_hat", ActualValue::from(fit.datasets[0].y_hat.clone()));
    oracles.assert_assertion(case_id, "deviance", fit.weighted_ss);
    oracles.assert_assertion(case_id, "rss", fit.rss);
    oracles.assert_assertion(case_id, "aicc", fit.aic_c.unwrap());
    oracles.assert_assertion(case_id, "bic", fit.bic.unwrap());
    oracles.assert_assertion(case_id, "cov", ActualValue::from(fit.covariance.covariance_matrix.clone()));

    let min_dev = case.assertion(&oracles.file, "deviance").unwrap().expected.as_finite_f64().unwrap();
    verify_poisson_profile_level(&oracles, case_id, &model, &series, &xs, &ys, ConfidenceLevel::DEFAULT_95, "chi2_1_95", "ci95", min_dev);
    verify_poisson_profile_level(&oracles, case_id, &model, &series, &xs, &ys, ConfidenceLevel::PERCENT_99, "chi2_1_99", "ci99", min_dev);

    let sheet = xy_sheet_single("pois-sheet", "Poisson Counts", "Counts", &xs, &ys);
    let nl = NonlinearFitSpec {
        custom_dsl: Some(POISSON_DSL.to_owned()),
        method: FitMethod::PoissonDeviance,
        profile_likelihood_ci: true,
        show_standard_errors: Some(true),
        emit_covariance_tab: true,
        emit_residuals_tab: true,
        ..NonlinearFitSpec::new("poisson_log_linear")
    };
    let mut spec = AnalysisSpec::new("pois-fit", "pois-sheet", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    spec.confidence_level = ConfidenceLevel::DEFAULT_95;
    let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
    assert_eq!(res.status, ResultStatus::UpToDate);

    for name in ["Intercept", "Slope"] {
        let row = tab_row(&res, "nonlinear_parameters", name);
        oracles.assert_assertion(case_id, &format!("param.{name}.est"), cell_num(&row[0]));
        oracles.assert_assertion(case_id, &format!("param.{name}.se"), cell_num(&row[1]));
        oracles.assert_assertion(case_id, &format!("ci95.{name}"), ci_cell_pair(&row[2], &format!("{name} CI")));
    }
    assert_gof_num(&res, "Degrees of Freedom", 8.0, 0.0, 0.0);
    oracles.assert_assertion(case_id, "deviance", cell_num(&tab_row(&res, "nonlinear_gof", "Poisson Deviance")[0]));
    oracles.assert_assertion(case_id, "rss", cell_num(&tab_row(&res, "nonlinear_gof", "Sum of Squares (RSS)")[0]));
    oracles.assert_assertion(case_id, "aicc", cell_num(&tab_row(&res, "nonlinear_gof", "AICc")[0]));
    oracles.assert_assertion(case_id, "bic", cell_num(&tab_row(&res, "nonlinear_gof", "BIC")[0]));
    oracles.assert_assertion(case_id, "deviance", res.lookup_scalar("Weighted SS", None).unwrap());

    let cov_tab = find_tab(&res, "nonlinear_covariance");
    assert_eq!(cov_tab.row_labels, vec!["Intercept", "Slope"]);
    let rs_cov: Vec<Vec<f64>> = cov_tab.rows.iter().map(|row| row.iter().map(cell_num).collect()).collect();
    oracles.assert_assertion(case_id, "cov", ActualValue::from(rs_cov));
    let rs_mu: Vec<f64> = find_tab(&res, "nonlinear_residuals").rows.iter().map(|row| cell_num(&row[0])).collect();
    oracles.assert_assertion(case_id, "mu_hat", ActualValue::from(rs_mu));
}

fn check_overlay_bands(overlay: &FittedCurveOverlay, oracles: &CaseFile, case_id: &str, prefix: &str, indices: &[usize]) {
    assert_eq!(overlay.points.len(), 256);
    assert!(overlay.converged && !overlay.ambiguous);
    let mut xs = Vec::with_capacity(indices.len());
    let mut ys = Vec::with_capacity(indices.len());
    let mut ci_lo = Vec::with_capacity(indices.len());
    let mut ci_hi = Vec::with_capacity(indices.len());
    let mut pi_lo = Vec::with_capacity(indices.len());
    let mut pi_hi = Vec::with_capacity(indices.len());
    for &idx in indices {
        let pt = overlay.points[idx];
        let (cl, ch, pl, ph) = (pt.ci_lower.unwrap(), pt.ci_upper.unwrap(), pt.pred_lower.unwrap(), pt.pred_upper.unwrap());
        assert!(pl < cl && cl < pt.y && pt.y < ch && ch < ph);
        xs.push(pt.x);
        ys.push(pt.y);
        ci_lo.push(cl);
        ci_hi.push(ch);
        pi_lo.push(pl);
        pi_hi.push(ph);
    }
    oracles.assert_assertion(case_id, &format!("{prefix}_band_x"), ActualValue::from(xs));
    oracles.assert_assertion(case_id, &format!("{prefix}_band_y"), ActualValue::from(ys));
    oracles.assert_assertion(case_id, &format!("{prefix}_band_ci_lo"), ActualValue::from(ci_lo));
    oracles.assert_assertion(case_id, &format!("{prefix}_band_ci_hi"), ActualValue::from(ci_hi));
    oracles.assert_assertion(case_id, &format!("{prefix}_band_pi_lo"), ActualValue::from(pi_lo));
    oracles.assert_assertion(case_id, &format!("{prefix}_band_pi_hi"), ActualValue::from(pi_hi));
}

fn verify_band_variance_identity(cov: &[Vec<f64>], sigma2: f64, t_crit: f64, ds_idx: usize, overlay: &FittedCurveOverlay, indices: &[usize]) {
    for &idx in indices {
        let pt = overlay.points[idx];
        let g = if ds_idx == 0 { [pt.x, 1.0, 0.0] } else { [pt.x, 0.0, 1.0] };
        let mut mean_var = 0.0;
        for a in 0..3 {
            for b in 0..3 {
                mean_var += g[a] * cov[a][b] * g[b];
            }
        }
        let ci_half = t_crit * mean_var.sqrt();
        let pi_half = t_crit * (sigma2 * pt.x.abs() + mean_var).sqrt();
        assert_approx_eq(pt.y - pt.ci_lower.unwrap(), ci_half, GAUSS_EXACT_ABS_TOL, GAUSS_EXACT_REL_TOL, "CI lo half");
        assert_approx_eq(pt.ci_upper.unwrap() - pt.y, ci_half, GAUSS_EXACT_ABS_TOL, GAUSS_EXACT_REL_TOL, "CI hi half");
        assert_approx_eq(pt.y - pt.pred_lower.unwrap(), pi_half, GAUSS_EXACT_ABS_TOL, GAUSS_EXACT_REL_TOL, "PI lo half");
        assert_approx_eq(pt.pred_upper.unwrap() - pt.y, pi_half, GAUSS_EXACT_ABS_TOL, GAUSS_EXACT_REL_TOL, "PI hi half");
    }
}

#[test]
fn shared_weighted_gaussian_covariance_and_pointwise_bands_match_independent_oracle() {
    let oracles = load_oracles();
    let case_id = "shared_weighted_gaussian_bands";
    let case = oracles.case(case_id).unwrap();
    let xs_a = case.input_f64_vec(&oracles.file, "x_a").unwrap();
    let ys_a = case.input_f64_vec(&oracles.file, "y_a").unwrap();
    let xs_b = case.input_f64_vec(&oracles.file, "x_b").unwrap();
    let ys_b = case.input_f64_vec(&oracles.file, "y_b").unwrap();
    let overlay_indices = case.input_usize_vec(&oracles.file, "overlay_indices").unwrap();

    let model = get_builtin_model("straight_line").unwrap();
    let (ds0, ds1) = (series_xy(0, "Series A", &xs_a, &ys_a), series_xy(1, "Series B", &xs_b, &ys_b));
    let shared_rule = rule_shared("Slope");
    let cfg = SolverConfig {
        method: FitMethod::LeastSquares,
        weighting: WeightingScheme::InverseX,
        parameter_rules: vec![shared_rule.clone()],
        confidence: ConfidenceLevel::DEFAULT_95,
        compute_profile_ci: false,
        compute_bands: true,
        compute_prediction_bands: true,
        curve_overlay_segments: 256,
        ..SolverConfig::default()
    };

    let fit = fit_with(model.as_ref(), &[ds0.clone(), ds1.clone()], &cfg);
    assert_eq!((fit.status, fit.n_obs, fit.k_free), (FitStatus::Converged, 14, 3));
    oracles.assert_assertion(case_id, "df", fit.df);
    assert_eq!((fit.datasets[0].y_hat.len(), fit.datasets[1].y_hat.len()), (8, 6));
    assert!(fit.datasets.iter().all(|ds| ds.residuals.iter().all(|&r| r.abs() > 1e-2)) && fit.weighted_ss > 0.0 && fit.rss > 0.0);
    oracles.assert_assertion(case_id, "weighted_ss", fit.weighted_ss);
    oracles.assert_assertion(case_id, "rss", fit.rss);

    let (p_slope, p_a, p_b) = (
        find_param_exact_ds(&fit, None, "Slope"),
        find_param_exact_ds(&fit, Some(0), "YIntercept"),
        find_param_exact_ds(&fit, Some(1), "YIntercept"),
    );
    assert!(
        p_slope.notes.contains(&ParameterNote::SharedGlobal)
            && !p_a.notes.contains(&ParameterNote::SharedGlobal)
            && !p_b.notes.contains(&ParameterNote::SharedGlobal)
    );
    let params = [p_slope, p_a, p_b];
    oracles.assert_assertion(case_id, "theta_hat", params.iter().map(|p| p.estimate).collect::<Vec<_>>());
    oracles.assert_assertion(case_id, "se", params.iter().map(|p| p.se).collect::<Vec<_>>());
    oracles.assert_assertion(case_id, "ci_lo", params.iter().map(|p| p.symmetric_ci_lower).collect::<Vec<_>>());
    oracles.assert_assertion(case_id, "ci_hi", params.iter().map(|p| p.symmetric_ci_upper).collect::<Vec<_>>());
    oracles.assert_assertion(case_id, "theta_hat", vec![fit.datasets[0].params[0], fit.datasets[0].params[1], fit.datasets[1].params[1]]);
    assert_approx_eq(fit.datasets[1].params[0], fit.datasets[0].params[0], GAUSS_EXACT_ABS_TOL, GAUSS_EXACT_REL_TOL, "DS1 Slope == DS0 Slope");
    oracles.assert_assertion(case_id, "y_hat_ds0", ActualValue::from(fit.datasets[0].y_hat.clone()));
    oracles.assert_assertion(case_id, "y_hat_ds1", ActualValue::from(fit.datasets[1].y_hat.clone()));

    let fit_prof = fit_with(model.as_ref(), &[ds0, ds1], &SolverConfig { compute_profile_ci: true, ..cfg });
    let (prof_lo, prof_hi): (Vec<f64>, Vec<f64>) = fit_prof.parameters.iter().map(|p| unwrap_finite_ci((p.ci_lower, p.ci_upper), &p.name)).unzip();
    oracles.assert_assertion(case_id, "profile_ci_lo", ActualValue::from(prof_lo));
    oracles.assert_assertion(case_id, "profile_ci_hi", ActualValue::from(prof_hi));

    assert_eq!((fit.covariance.numerical_rank, fit.covariance.ambiguous), (3, false));
    oracles.assert_assertion(case_id, "cov", ActualValue::from(fit.covariance.covariance_matrix.clone()));
    let (ov0, ov1) = (fit.datasets[0].curve_overlay.as_ref().unwrap(), fit.datasets[1].curve_overlay.as_ref().unwrap());
    check_overlay_bands(ov0, &oracles, case_id, "ds0", &overlay_indices);
    check_overlay_bands(ov1, &oracles, case_id, "ds1", &overlay_indices);
    let sigma2 = case.assertion(&oracles.file, "sigma2").unwrap().expected.as_finite_f64().unwrap();
    let t_crit = case.assertion(&oracles.file, "t_crit_95").unwrap().expected.as_finite_f64().unwrap();
    verify_band_variance_identity(&fit.covariance.covariance_matrix, sigma2, t_crit, 0, ov0, &overlay_indices);
    verify_band_variance_identity(&fit.covariance.covariance_matrix, sigma2, t_crit, 1, ov1, &overlay_indices);

    let sheet = xy_sheet_staggered("shared-wls-sheet", "Shared WLS", &[("Series A", &xs_a, &ys_a), ("Series B", &xs_b, &ys_b)]);
    let nl = NonlinearFitSpec {
        method: FitMethod::LeastSquares,
        weighting: WeightingScheme::InverseX,
        parameter_rules: vec![shared_rule],
        profile_likelihood_ci: false,
        confidence_bands: true,
        prediction_bands: true,
        emit_covariance_tab: true,
        emit_residuals_tab: true,
        ..NonlinearFitSpec::new("straight_line")
    };
    let mut spec = AnalysisSpec::new("shared-wls-fit", "shared-wls-sheet", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    spec.confidence_level = ConfidenceLevel::DEFAULT_95;
    let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
    assert_eq!(res.status, ResultStatus::UpToDate);
    assert_eq!(res.fitted_curves.len(), 2);

    let (mut rs_est, mut rs_se, mut rs_lo, mut rs_hi) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for label in ["Slope", "YIntercept [Series A]", "YIntercept [Series B]"] {
        let row = tab_row(&res, "nonlinear_parameters", label);
        rs_est.push(cell_num(&row[0]));
        rs_se.push(cell_num(&row[1]));
        let ci = ci_cell_pair(&row[2], &format!("RS {label} CI"));
        rs_lo.push(ci[0]);
        rs_hi.push(ci[1]);
    }
    oracles.assert_assertion(case_id, "theta_hat", ActualValue::from(rs_est));
    oracles.assert_assertion(case_id, "se", ActualValue::from(rs_se));
    oracles.assert_assertion(case_id, "ci_lo", ActualValue::from(rs_lo));
    oracles.assert_assertion(case_id, "ci_hi", ActualValue::from(rs_hi));
    assert_gof_num(&res, "Degrees of Freedom", 11.0, 0.0, 0.0);
    oracles.assert_assertion(case_id, "weighted_ss", cell_num(&tab_row(&res, "nonlinear_gof", "Weighted Sum of Squares")[0]));
    oracles.assert_assertion(case_id, "rss", cell_num(&tab_row(&res, "nonlinear_gof", "Sum of Squares (RSS)")[0]));
    oracles.assert_assertion(case_id, "weighted_ss", res.lookup_scalar("Weighted SS", None).unwrap());

    let cov_tab = find_tab(&res, "nonlinear_covariance");
    assert_eq!(cov_tab.row_labels, vec!["Slope", "YIntercept [Series A]", "YIntercept [Series B]"]);
    let rs_cov: Vec<Vec<f64>> = cov_tab.rows.iter().map(|row| row.iter().map(cell_num).collect()).collect();
    oracles.assert_assertion(case_id, "cov", ActualValue::from(rs_cov));
    let res_tab = find_tab(&res, "nonlinear_residuals");
    assert_eq!(res_tab.rows.len(), xs_a.len() + xs_b.len());
    let rs_ds0: Vec<f64> = res_tab.rows[..xs_a.len()].iter().map(|r| cell_num(&r[0])).collect();
    let rs_ds1: Vec<f64> = res_tab.rows[xs_a.len()..].iter().map(|r| cell_num(&r[0])).collect();
    oracles.assert_assertion(case_id, "y_hat_ds0", ActualValue::from(rs_ds0));
    oracles.assert_assertion(case_id, "y_hat_ds1", ActualValue::from(rs_ds1));
    check_overlay_bands(&res.fitted_curves[0], &oracles, case_id, "ds0", &overlay_indices);
    check_overlay_bands(&res.fitted_curves[1], &oracles, case_id, "ds1", &overlay_indices);
    verify_band_variance_identity(&fit.covariance.covariance_matrix, sigma2, t_crit, 0, &res.fitted_curves[0], &overlay_indices);
    verify_band_variance_identity(&fit.covariance.covariance_matrix, sigma2, t_crit, 1, &res.fitted_curves[1], &overlay_indices);
}

mod hougaard_skewness_uncertainty {
    use curvebook_doc::{ChecklistStatus, FitMethod, IdentifiabilityMode, NonlinearFitSpec, ResultCell, ResultStatus};
    use curvebook_fit::diagnostics::compute_hougaard_skewness;
    use curvebook_fit::{
        DataPoint, EquationCategory, FitStatus, HookContext, ParameterNote, ParametricModel, SolverConfig, fit_nonlinear, get_builtin_model,
    };
    use curvebook_math::linalg::DenseMatrix;
    use curvebook_testkit::assert_approx_eq;

    use crate::common::{
        cell_num, cfg_fast, dsl_compile, exec_nl, find_param, find_tab, fit_with, nl_fast, rule_local_bounds, rule_shared, series_xy, tab_row,
        xy_sheet, xy_sheet_single,
    };

    fn hougaard_col_index(tab: &curvebook_doc::ResultTab) -> usize {
        tab.column_headers.iter().position(|h| h == "Hougaard |g1|").expect("nonlinear_parameters tab must contain `Hougaard |g1|` header")
    }

    struct PerturbFailModel {
        params: [String; 1],
    }

    impl PerturbFailModel {
        fn new() -> Self {
            Self { params: ["A".to_owned()] }
        }
    }

    impl ParametricModel for PerturbFailModel {
        fn id(&self) -> &str {
            "perturb_fail_test"
        }

        fn name(&self) -> &str {
            "Perturb Fail Test"
        }

        fn category(&self) -> EquationCategory {
            EquationCategory::UserDefined
        }

        fn param_names(&self) -> &[String] {
            &self.params
        }

        fn eval(&self, x: &[f64], params: &[f64], _data_set_index: usize) -> Option<f64> {
            let a = params[0];
            if (a - 2.0).abs() >= 1e-4 {
                return None;
            }
            Some(a * a * x[0])
        }

        fn grad(&self, x: &[f64], params: &[f64], _data_set_index: usize, out: &mut [f64]) -> bool {
            out[0] = 2.0 * params[0] * x[0];
            true
        }

        fn initial_guess(&self, _points: &[DataPoint]) -> Vec<f64> {
            vec![2.0]
        }
    }

    #[test]
    fn r19_6_compute_hougaard_skewness_returns_nan_on_uncomputed_and_exact_signed_g1() {
        // Analytical oracle for f(x; theta) = theta^2 * x with unit weights:
        //   f' = 2*theta*x, f'' = 2*x, J^T J = 4*theta^2*S2, L = 1/(4*theta^2*S2),
        //   W_000 = 4*theta*S2  =>  g1 = -sigma * L^{3/2} * (3 * W_000) = -1.5 * sigma * sgn(theta) / (theta^2 * sqrt(S2)).
        let xs = [1.0_f64, 2.0, 3.0];
        let s2: f64 = xs.iter().map(|x| x * x).sum();
        let sqrt_w = [1.0_f64; 3];

        for (theta_val, sigma, expected_sign) in [(1.0_f64, 4.0_f64, -1.0_f64), (-1.0_f64, 4.0_f64, 1.0_f64)] {
            let j_mat = DenseMatrix::from_row_major(3, 1, xs.iter().map(|&x| 2.0 * theta_val * x).collect()).unwrap();
            let cov_u = DenseMatrix::from_row_major(1, 1, vec![1.0 / (4.0 * theta_val * theta_val * s2)]).unwrap();
            let g1 =
                compute_hougaard_skewness(&[theta_val], &sqrt_w, &j_mat, &cov_u, sigma, |th| Some(xs.iter().map(|&x| th[0] * th[0] * x).collect()));
            let expected = -1.5 * sigma * theta_val.signum() / (theta_val * theta_val * s2.sqrt());
            assert_eq!(g1.len(), 1);
            assert!(g1[0] * expected_sign > 0.0, "expected sign {expected_sign}, got {}", g1[0]);
            assert_approx_eq(g1[0], expected, 1e-8, 1e-8, "closed-form signed Hougaard g1");
        }

        let j_ok = DenseMatrix::from_row_major(3, 1, vec![2.0, 4.0, 6.0]).unwrap();
        let cov_ok = DenseMatrix::from_row_major(1, 1, vec![1.0 / (4.0 * s2)]).unwrap();
        let eval_ok = |th: &[f64]| Some(xs.iter().map(|&x| th[0] * th[0] * x).collect());

        for bad_sigma in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1.0] {
            let out = compute_hougaard_skewness(&[1.0], &sqrt_w, &j_ok, &cov_ok, bad_sigma, eval_ok);
            assert_eq!(out.len(), 1);
            assert!(out[0].is_nan(), "bad sigma {bad_sigma} must yield NaN, got {}", out[0]);
        }

        let fail_init = compute_hougaard_skewness(&[1.0], &sqrt_w, &j_ok, &cov_ok, 1.0, |_| None);
        assert!(fail_init[0].is_nan(), "initial eval failure must yield NaN, got {}", fail_init[0]);

        let fail_perturb = compute_hougaard_skewness(&[1.0], &sqrt_w, &j_ok, &cov_ok, 1.0, |th| {
            if (th[0] - 1.0).abs() < 1e-12 { Some(xs.iter().map(|&x| th[0] * th[0] * x).collect()) } else { None }
        });
        assert!(fail_perturb[0].is_nan(), "perturbation eval failure must yield NaN, got {}", fail_perturb[0]);

        let non_finite_eval = compute_hougaard_skewness(&[1.0], &sqrt_w, &j_ok, &cov_ok, 1.0, |_| Some(vec![1.0, f64::NAN, 3.0]));
        assert!(non_finite_eval[0].is_nan(), "non-finite model eval must yield NaN, got {}", non_finite_eval[0]);

        let j_two = DenseMatrix::from_row_major(3, 2, vec![2.0, 1.0, 4.0, 1.0, 6.0, 1.0]).unwrap();
        for bad_diag in [0.0, -0.5, f64::NAN] {
            let cov_mixed = DenseMatrix::from_row_major(2, 2, vec![0.25, 0.0, 0.0, bad_diag]).unwrap();
            let out = compute_hougaard_skewness(&[1.0, 2.0], &sqrt_w, &j_two, &cov_mixed, 1.0, |th| {
                Some(xs.iter().map(|&x| th[0] * th[0] * x + th[1]).collect())
            });
            assert_eq!(out.len(), 2);
            assert!(out[0].is_finite(), "valid slot 0 should remain finite for bad slot-1 diag {bad_diag}, got {}", out[0]);
            assert!(out[1].is_nan(), "non-positive/NaN covariance diagonal {bad_diag} must yield NaN, got {}", out[1]);
        }
    }

    fn assert_all_hougaard_nan(fit: &curvebook_fit::NonlinearFitResult, ctx: &str) {
        assert!(!fit.parameters.is_empty(), "{ctx}: expected at least one free parameter");
        for p in &fit.parameters {
            assert!(p.hougaard_g1.is_nan(), "{ctx}: expected NaN hougaard_g1 for {}, got {}", p.name, p.hougaard_g1);
            assert!(p.hougaard_g1_option().is_none(), "{ctx}: expected None hougaard_g1_option for {}", p.name);
        }
    }

    fn assert_all_hougaard_empty(res: &curvebook_doc::ResultSheet, ctx: &str) {
        let ptab = find_tab(res, "nonlinear_parameters");
        assert!(!ptab.rows.is_empty(), "{ctx}: expected parameter rows");
        let hc = hougaard_col_index(ptab);
        for (lbl, row) in ptab.row_labels.iter().zip(&ptab.rows) {
            assert_eq!(row[hc], ResultCell::Empty, "{ctx}: row `{lbl}` must emit Empty Hougaard cell, got {:?}", row[hc]);
        }
    }

    #[test]
    fn r19_6_disabled_plot_only_df_zero_and_ambiguous_emit_nan_and_empty_never_zero() {
        let line = get_builtin_model("straight_line").unwrap();

        let ds_line = series_xy(0, "Line", &[0.0, 1.0, 2.0, 3.0, 4.0], &[1.1, 2.9, 5.2, 6.8, 9.1]);
        let fit_disabled = fit_with(line.as_ref(), std::slice::from_ref(&ds_line), &cfg_fast());
        assert_eq!(fit_disabled.status, FitStatus::Converged);
        assert_all_hougaard_nan(&fit_disabled, "compute_hougaard=false");

        let fit_plot_only = fit_with(
            line.as_ref(),
            std::slice::from_ref(&ds_line),
            &SolverConfig { plot_function_only: true, compute_hougaard: true, ..SolverConfig::default() },
        );
        assert_all_hougaard_nan(&fit_plot_only, "plot_function_only");
        let sheet_line = xy_sheet_single("xy-plot-only", "Plot Only", "A", &[0.0, 1.0, 2.0, 3.0, 4.0], &[1.1, 2.9, 5.2, 6.8, 9.1]);
        let mut nl_plot_only = nl_fast("straight_line");
        nl_plot_only.plot_function_only = true;
        assert_all_hougaard_empty(&exec_nl(&sheet_line, nl_plot_only), "plot_function_only");

        let ds_df0 = series_xy(0, "TwoPts", &[0.0, 1.0], &[1.0, 3.0]);
        let fit_df0 = fit_with(
            line.as_ref(),
            std::slice::from_ref(&ds_df0),
            &SolverConfig { compute_hougaard: true, compute_profile_ci: false, ..SolverConfig::default() },
        );
        assert_eq!(fit_df0.df, 0);
        assert_all_hougaard_nan(&fit_df0, "df == 0");
        let sheet_df0 = xy_sheet_single("xy-df0", "DF Zero", "A", &[0.0, 1.0], &[1.0, 3.0]);
        assert_all_hougaard_empty(&exec_nl(&sheet_df0, nl_fast("straight_line")), "df == 0");

        let xs_amb: Vec<f64> = (0..12).map(f64::from).collect();
        let noise = [0.02, -0.015, 0.01, -0.025, 0.015, -0.01, 0.02, -0.02, 0.005, -0.015, 0.025, -0.01];
        let ys_amb: Vec<f64> = xs_amb.iter().zip(noise).map(|(&x, e)| 1.5 + 2.5 * x + e).collect();
        let ds_amb = series_xy(0, "Amb", &xs_amb, &ys_amb);
        let dead_dsl = "Y = A*X + B + C*0\n# Inits: A=2.0, B=1.0, C=1.0";
        let dead_model = dsl_compile(dead_dsl);
        let fit_amb = fit_with(
            &dead_model,
            std::slice::from_ref(&ds_amb),
            &SolverConfig {
                compute_hougaard: true,
                compute_profile_ci: false,
                identifiability_mode: Some(IdentifiabilityMode::IdentifyAmbiguousFits),
                ..SolverConfig::default()
            },
        );
        assert!(fit_amb.covariance.ambiguous, "dead-parameter fit must be ambiguous");
        assert_all_hougaard_nan(&fit_amb, "cov.ambiguous");
        let sheet_amb = xy_sheet_single("xy-amb", "Ambiguous", "A", &xs_amb, &ys_amb);
        for (mode, profile_ci) in [
            (Some(IdentifiabilityMode::IdentifyAmbiguousFits), false),
            (Some(IdentifiabilityMode::IdentifyUnstableParameters), false),
            (Some(IdentifiabilityMode::IdentifyUnstableParameters), true),
        ] {
            let mut nl_amb = NonlinearFitSpec::new("dead_param");
            nl_amb.custom_dsl = Some(dead_dsl.to_owned());
            nl_amb.identifiability_mode = mode;
            nl_amb.profile_likelihood_ci = profile_ci;
            assert_all_hougaard_empty(&exec_nl(&sheet_amb, nl_amb), &format!("ambiguous ({mode:?}, profile={profile_ci})"));
        }
    }

    #[test]
    fn r19_6_global_k_gt_10_and_eval_failure_emit_nan_and_empty_never_zero() {
        let line = get_builtin_model("straight_line").unwrap();

        let xs_g = [0.0_f64, 1.0, 2.0, 3.0];
        let n_ds = 10_usize;
        let mut series_g = Vec::with_capacity(n_ds);
        let mut col_names = Vec::with_capacity(n_ds);
        let mut col_ys = Vec::with_capacity(n_ds);
        for d in 0..n_ds {
            let intercept = 1.0 + (d as f64) * 2.0;
            let ys: Vec<f64> =
                xs_g.iter().enumerate().map(|(i, &x)| intercept + 3.0 * x + if (i + d).is_multiple_of(2) { 0.15 } else { -0.15 }).collect();
            let name = format!("DS{}", d + 1);
            series_g.push(series_xy(d, &name, &xs_g, &ys));
            col_names.push(name);
            col_ys.push(ys);
        }
        let fit_global_11 = fit_with(
            line.as_ref(),
            &series_g,
            &SolverConfig {
                parameter_rules: vec![rule_shared("Slope")],
                compute_hougaard: true,
                compute_profile_ci: false,
                compute_bands: false,
                ..SolverConfig::default()
            },
        );
        assert_eq!(fit_global_11.status, FitStatus::Converged);
        assert_eq!(fit_global_11.k_free, 11);
        assert!(fit_global_11.df > 0 && !fit_global_11.covariance.ambiguous);
        assert_all_hougaard_nan(&fit_global_11, "k_free > 10 global fit");

        let cols_ref: Vec<(&str, &[f64])> = col_names.iter().zip(&col_ys).map(|(n, y)| (n.as_str(), y.as_slice())).collect();
        let sheet_g11 = xy_sheet("xy-g11", "Global 11 Params", &xs_g, &cols_ref);
        let mut nl_g11 = nl_fast("straight_line");
        nl_g11.parameter_rules = vec![rule_shared("Slope")];
        let res_g11 = exec_nl(&sheet_g11, nl_g11);
        assert_eq!(find_tab(&res_g11, "nonlinear_parameters").rows.len(), 11);
        assert_all_hougaard_empty(&res_g11, "k_free > 10 global fit");

        let ds_pf = series_xy(0, "PF", &[1.0, 2.0, 3.0, 4.0], &[5.0, 7.0, 11.0, 17.0]);
        let pf_model = PerturbFailModel::new();
        let fit_pf = fit_nonlinear(
            &pf_model,
            &[ds_pf],
            &HookContext::default(),
            &SolverConfig {
                compute_hougaard: true,
                compute_profile_ci: false,
                compute_bands: false,
                use_simplex_warm_start: false,
                ..SolverConfig::default()
            },
        )
        .unwrap();
        assert_eq!(fit_pf.status, FitStatus::Converged);
        assert!(fit_pf.df > 0 && !fit_pf.covariance.ambiguous);
        assert_all_hougaard_nan(&fit_pf, "perturbation eval failure");
    }

    #[test]
    fn r19_6_negative_signed_g1_preserved_in_summary_and_rendered_as_abs_in_table_and_checklist() {
        let xs = [1.0_f64, 2.0, 3.0, 4.0];
        let errs = [4.0_f64, -5.0, -2.0, 3.0];
        let ys: Vec<f64> = xs.iter().zip(errs).map(|(&x, e)| x + e).collect();
        let dsl_pos = "Y = Theta * Theta * X\n# Inits: Theta=1.0";
        let model_pos = dsl_compile(dsl_pos);

        let ds = series_xy(0, "QuadParam", &xs, &ys);
        let fit = fit_with(
            &model_pos,
            std::slice::from_ref(&ds),
            &SolverConfig {
                method: FitMethod::LeastSquares,
                compute_hougaard: true,
                compute_profile_ci: false,
                compute_bands: false,
                ..SolverConfig::default()
            },
        );
        assert_eq!(fit.status, FitStatus::Converged);
        assert_eq!(fit.df, 3);
        let p_theta = find_param(&fit, "Theta");
        let expected_g1 = -1.5 * (18.0_f64 / 30.0).sqrt();
        assert!(p_theta.estimate > 0.0, "expected positive Theta optimum, got {}", p_theta.estimate);
        assert!(p_theta.hougaard_g1.is_finite() && p_theta.hougaard_g1 < -1.0, "expected signed g1 < -1.0, got {}", p_theta.hougaard_g1);
        assert_approx_eq(p_theta.hougaard_g1, expected_g1, 1e-6, 1e-6, "signed g1 on FittedParameterSummary");
        assert_eq!(p_theta.hougaard_g1_option(), Some(p_theta.hougaard_g1));

        let sheet = xy_sheet_single("xy-neg-g1", "Negative g1", "QuadParam", &xs, &ys);
        for (profile_ci, expected_cols) in [(false, 5_usize), (true, 4_usize)] {
            let mut nl = NonlinearFitSpec::new("quad_param_neg_g1");
            nl.custom_dsl = Some(dsl_pos.to_owned());
            nl.profile_likelihood_ci = profile_ci;
            let res = exec_nl(&sheet, nl);
            assert_eq!(res.status, ResultStatus::UpToDate);
            let ptab = find_tab(&res, "nonlinear_parameters");
            assert_eq!(ptab.column_headers.len(), expected_cols);
            let hc = hougaard_col_index(ptab);
            let row = tab_row(&res, "nonlinear_parameters", "Theta");
            let cell_val = cell_num(&row[hc]);
            assert!(cell_val > 1.0, "table cell under `Hougaard |g1|` must be positive |g1|, got {cell_val}");
            assert_approx_eq(cell_val, p_theta.hougaard_g1.abs(), 1e-6, 1e-6, "table cell matches |g1|");

            let chk = res
                .checklist
                .iter()
                .find(|c| c.assumption == "Hougaard's skewness (nonlinearity)")
                .expect("expected Hougaard checklist warning when |g1| > 1");
            assert_eq!(chk.status, ChecklistStatus::Warn);
            assert_eq!(chk.diagnostic_metric.as_deref(), Some(format!("max |g1| = {:.3}", p_theta.hougaard_g1.abs()).as_str()));
        }

        let neg_rule = rule_local_bounds("Theta", Some(-1.0), None, Some(-0.1));
        let fit_pos_g1 = fit_with(
            &model_pos,
            std::slice::from_ref(&ds),
            &SolverConfig {
                parameter_rules: vec![neg_rule.clone()],
                compute_hougaard: true,
                compute_profile_ci: false,
                compute_bands: false,
                ..SolverConfig::default()
            },
        );
        let p_neg = find_param(&fit_pos_g1, "Theta");
        assert!(p_neg.estimate < 0.0 && p_neg.hougaard_g1 > 1.0, "expected positive g1 > 1, got {}", p_neg.hougaard_g1);
        assert_approx_eq(p_neg.hougaard_g1, -expected_g1, 1e-6, 1e-6, "positive signed g1");
        let mut nl_pos_g1 = nl_fast("quad_param_pos_g1");
        nl_pos_g1.custom_dsl = Some(dsl_pos.to_owned());
        nl_pos_g1.parameter_rules = vec![neg_rule];
        let res_pos_g1 = exec_nl(&sheet, nl_pos_g1);
        let ptab_pos = find_tab(&res_pos_g1, "nonlinear_parameters");
        let cell_pos = cell_num(&tab_row(&res_pos_g1, "nonlinear_parameters", "Theta")[hougaard_col_index(ptab_pos)]);
        assert_approx_eq(cell_pos, p_neg.hougaard_g1.abs(), 1e-6, 1e-6, "positive g1 table cell matches |g1|");

        let xs_u: Vec<f64> = (0..12).map(f64::from).collect();
        let noise_u = [0.02, -0.015, 0.01, -0.025, 0.015, -0.01, 0.02, -0.02, 0.005, -0.015, 0.025, -0.01];
        let ys_u: Vec<f64> = xs_u.iter().zip(noise_u).map(|(&x, e)| 1.5 + 2.5 * x + e).collect();
        let dsl_u = "Y = A*X + B + C*(X + 1 + 0.00001*X*X)\n# Inits: A=2.0, B=1.0, C=0.0";
        let fit_u = fit_with(
            &dsl_compile(dsl_u),
            &[series_xy(0, "Col", &xs_u, &ys_u)],
            &SolverConfig {
                identifiability_mode: Some(IdentifiabilityMode::IdentifyUnstableParameters),
                compute_hougaard: true,
                compute_profile_ci: false,
                ..SolverConfig::default()
            },
        );
        let p_c = find_param(&fit_u, "C");
        assert!(p_c.notes.contains(&ParameterNote::Unstable));
        assert!(p_c.hougaard_g1.is_nan());
        assert!(p_c.hougaard_g1_option().is_none());
    }
}
