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

mod fit_precision_and_band_suppression {
    use curvebook_doc::{CiBound, FitMethod, IdentifiabilityMode, ModelComparisonSpec, ParameterRule, ParameterScope};
    use curvebook_fit::{
        FitIdentifiability, FitStatus, HookContext, HorizontalLineModel, ParameterNote, SolverConfig, compare_models, compute_profile_likelihood_cis,
        diagnostics::compute_covariance_diagnostics, get_builtin_model,
    };
    use curvebook_math::ConfidenceLevel;
    use curvebook_testkit::oracle::CaseFile;

    use crate::common::{dsl_compile, fit_with, rule_shared, series_xy};

    fn load_precision_oracles() -> CaseFile {
        CaseFile::from_json_str(
            "crates/fit/tests/oracles/fit_precision_classification.json",
            include_str!("../oracles/fit_precision_classification.json"),
        )
        .expect("valid fit_precision_classification.json")
    }

    fn has_any_ci_band(fit: &curvebook_fit::NonlinearFitResult, ds_idx: usize) -> bool {
        fit.datasets[ds_idx].curve_overlay.as_ref().is_some_and(|ov| ov.points.iter().any(|pt| pt.ci_lower.is_some() || pt.ci_upper.is_some()))
    }

    fn has_any_pi_band(fit: &curvebook_fit::NonlinearFitResult, ds_idx: usize) -> bool {
        fit.datasets[ds_idx].curve_overlay.as_ref().is_some_and(|ov| ov.points.iter().any(|pt| pt.pred_lower.is_some() || pt.pred_upper.is_some()))
    }

    fn assert_exact_fit_uncertainty_suppressed(fit: &curvebook_fit::NonlinearFitResult, tag: &str) {
        assert_eq!(fit.status, FitStatus::Converged, "{tag}: exact fit status");
        assert!(fit.df > 0, "{tag}: exact positive-df fit must have df > 0");
        assert!(fit.aic_c.is_none(), "{tag}: exact fit must omit AICc, got {:?}", fit.aic_c);
        assert!(fit.bic.is_none(), "{tag}: exact fit must omit BIC, got {:?}", fit.bic);
        for p in &fit.parameters {
            assert!(p.se.is_nan(), "{tag}: param {} SE must be NaN on exact fit, got {}", p.name, p.se);
            assert!(
                p.symmetric_ci_lower.is_nan() && p.symmetric_ci_upper.is_nan(),
                "{tag}: param {} symmetric CI must be NaN on exact fit, got ({}, {})",
                p.name,
                p.symmetric_ci_lower,
                p.symmetric_ci_upper
            );
            assert_eq!(
                (p.ci_lower, p.ci_upper),
                (CiBound::Unavailable, CiBound::Unavailable),
                "{tag}: param {} profile CI must be Unavailable (never zero-width Finite)",
                p.name
            );
            assert!(p.hougaard_g1.is_nan(), "{tag}: param {} Hougaard g1 must be NaN on exact fit, got {}", p.name, p.hougaard_g1);
        }
        for d in 0..fit.datasets.len() {
            assert!(!has_any_ci_band(fit, d) && !has_any_pi_band(fit, d), "{tag}: dataset {d} must suppress CI/PI bands on exact fit");
        }
    }

    #[test]
    fn r39_30_constant_response_and_shifted_baseline_preserve_inference_across_units() {
        let oracles = load_precision_oracles();
        let h_model = HorizontalLineModel;
        let cfg = SolverConfig {
            compute_profile_ci: true,
            compute_bands: true,
            compute_prediction_bands: true,
            compute_hougaard: true,
            ..SolverConfig::default()
        };

        let c_case_id = "constant_123_unit_invariant";
        let c_case = oracles.case(c_case_id).unwrap();
        let xs = c_case.input_f64_vec(&oracles.file, "x").unwrap();
        let base_y = c_case.input_f64_vec(&oracles.file, "base_y").unwrap();
        let scales = c_case.input_f64_vec(&oracles.file, "scales").unwrap();
        for s in scales {
            let ys: Vec<f64> = base_y.iter().map(|&y| y * s).collect();
            let fit = fit_with(&h_model, &[series_xy(0, "Const", &xs, &ys)], &cfg);
            assert_eq!(fit.status, FitStatus::Converged);
            assert_eq!(fit.df, 2);
            let p0 = &fit.parameters[0];
            oracles.assert_assertion(c_case_id, "mean_unit", p0.estimate / s);
            oracles.assert_assertion(c_case_id, "se_unit", p0.se / s);
            let (CiBound::Finite(lo), CiBound::Finite(hi)) = (p0.ci_lower, p0.ci_upper) else {
                panic!("scale={s:e}: expected finite profile CI, got ({:?}, {:?})", p0.ci_lower, p0.ci_upper);
            };
            oracles.assert_assertion(c_case_id, "ci_lo_unit", lo / s);
            oracles.assert_assertion(c_case_id, "ci_hi_unit", hi / s);
            assert!(has_any_ci_band(&fit, 0) && has_any_pi_band(&fit, 0), "scale={s:e}: must retain bands");
        }

        for eps_str in ["1e-6", "1e-9", "1e-10"] {
            let case_id = format!("shifted_constant_1000_eps_{eps_str}");
            let case = oracles.case(&case_id).unwrap();
            let baseline = case.input_f64(&oracles.file, "baseline").unwrap();
            let eps = case.input_f64(&oracles.file, "eps").unwrap();
            let scales = case.input_f64_vec(&oracles.file, "scales").unwrap();
            for s in scales {
                let ys = [(baseline - eps) * s, baseline * s, (baseline + eps) * s];
                let fit = fit_with(&h_model, &[series_xy(0, "Shift", &xs, &ys)], &cfg);
                assert_eq!(fit.status, FitStatus::Converged);
                assert_eq!(fit.df, 2);
                let p0 = &fit.parameters[0];
                oracles.assert_assertion(&case_id, "mean_unit", p0.estimate / s);
                oracles.assert_assertion(&case_id, "se_unit", p0.se / s);
                assert!(has_any_ci_band(&fit, 0) && has_any_pi_band(&fit, 0), "{case_id} scale={s:e}: must retain bands");
            }
        }
    }

    #[test]
    fn r39_30_exact_positive_df_nonlinear_fits_suppress_uncertainty_across_units() {
        let oracles = load_precision_oracles();
        let cfg = SolverConfig {
            compute_profile_ci: true,
            compute_bands: true,
            compute_prediction_bands: true,
            compute_hougaard: true,
            ..SolverConfig::default()
        };

        for (case_id, model_id, p0_key, p1_key) in [
            ("mm_exact_positive_df_unit_invariant", "michaelis_menten", "vmax_unit", "km_unit"),
            ("decay_exact_positive_df_unit_invariant", "one_phase_decay", "y0_unit", "plateau_unit"),
        ] {
            let model = get_builtin_model(model_id).unwrap();
            let case = oracles.case(case_id).unwrap();
            let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
            let y_unit = case.input_f64_vec(&oracles.file, "y_unit").unwrap();
            let scales = case.input_f64_vec(&oracles.file, "scales").unwrap();
            for s in scales {
                let ys: Vec<f64> = y_unit.iter().map(|&y| y * s).collect();
                let fit = fit_with(model.as_ref(), &[series_xy(0, "Exact", &xs, &ys)], &cfg);
                oracles.assert_assertion(case_id, p0_key, fit.parameters[0].estimate / s);
                if model_id == "michaelis_menten" {
                    oracles.assert_assertion(case_id, p1_key, fit.parameters[1].estimate);
                } else {
                    oracles.assert_assertion(case_id, p1_key, fit.parameters[1].estimate / s);
                }
                assert_exact_fit_uncertainty_suppressed(&fit, &format!("{case_id} scale={s:e}"));
            }
        }

        // Exact line fitted with quadratic polynomial (non-constant, positive df = 4).
        let poly2 = get_builtin_model("polynomial_2").unwrap();
        let line = get_builtin_model("straight_line").unwrap();
        let xs = [1.0_f64, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];
        let ys: Vec<f64> = xs.iter().map(|&x| 1.0 + 2.5 * x).collect();
        let ds = [series_xy(0, "ExactLine", &xs, &ys)];
        let fit_poly = fit_with(poly2.as_ref(), &ds, &cfg);
        assert_exact_fit_uncertainty_suppressed(&fit_poly, "poly2_on_exact_line");
        let aicc_err = compare_models(
            &fit_poly,
            line.as_ref(),
            &ds,
            &HookContext::default(),
            &cfg,
            &ModelComparisonSpec::Aicc { alternative_equation_id: "straight_line".to_owned() },
        );
        assert!(aicc_err.is_err(), "AICc comparison on two exact fits must fail cleanly");
    }

    #[test]
    fn r39_30_near_exact_noisy_nonlinear_preserves_oracle_inference_across_units() {
        let oracles = load_precision_oracles();
        let mm = get_builtin_model("michaelis_menten").unwrap();
        let cfg = SolverConfig {
            compute_profile_ci: true,
            compute_bands: true,
            compute_prediction_bands: true,
            compute_hougaard: true,
            ..SolverConfig::default()
        };

        for rel_str in ["1e-3", "1e-6", "1e-9", "1e-12"] {
            let case_id = format!("mm_near_exact_noisy_rel_{rel_str}");
            let case = oracles.case(&case_id).unwrap();
            let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
            let noise = case.input_f64_vec(&oracles.file, "noise").unwrap();
            let rel = case.input_f64(&oracles.file, "rel").unwrap();
            let scales = case.input_f64_vec(&oracles.file, "scales").unwrap();
            for s in scales {
                let ys: Vec<f64> = xs.iter().zip(&noise).map(|(&x, &e)| s * (50.0 * x / (5.0 + x) + rel * 50.0 * e)).collect();
                let fit = fit_with(mm.as_ref(), &[series_xy(0, "NearExact", &xs, &ys)], &cfg);
                assert_eq!(fit.status, FitStatus::Converged);
                assert_eq!(fit.df, 5);
                let p_vmax = fit.parameters.iter().find(|p| p.name == "Vmax").unwrap();
                let p_km = fit.parameters.iter().find(|p| p.name == "Km").unwrap();
                oracles.assert_assertion(&case_id, "vmax_unit", p_vmax.estimate / s);
                oracles.assert_assertion(&case_id, "km_unit", p_km.estimate);
                oracles.assert_assertion(&case_id, "sse_unit", (fit.weighted_ss / s) / s);
                oracles.assert_assertion(&case_id, "se_vmax_unit", p_vmax.se / s);
                oracles.assert_assertion(&case_id, "se_km_unit", p_km.se);
                assert!(fit.aic_c.is_some_and(f64::is_finite), "{case_id} scale={s:e}: must retain AICc");
                assert!(has_any_ci_band(&fit, 0) && has_any_pi_band(&fit, 0), "{case_id} scale={s:e}: must retain bands");
            }
        }
    }

    #[test]
    fn r39_30_saturated_underdetermined_robust_unstable_and_bound_active_suppress_bands() {
        let cfg = SolverConfig {
            compute_profile_ci: true,
            compute_bands: true,
            compute_prediction_bands: true,
            compute_hougaard: true,
            ..SolverConfig::default()
        };
        let line = get_builtin_model("straight_line").unwrap();
        let decay = get_builtin_model("one_phase_decay").unwrap();

        // Saturated (df = 0): identifiable estimates retained, no SE/CI/bands/AICc.
        for s in [1.0_f64, 1e-9] {
            let fit_sat = fit_with(line.as_ref(), &[series_xy(0, "Sat", &[1.0, 2.0], &[3.0 * s, 5.0 * s])], &cfg);
            assert_eq!((fit_sat.status, fit_sat.df), (FitStatus::Converged, 0));
            assert!(fit_sat.aic_c.is_none() && !has_any_ci_band(&fit_sat, 0) && !has_any_pi_band(&fit_sat, 0));
            assert!(fit_sat.parameters.iter().all(|p| p.se.is_nan() && (p.ci_lower, p.ci_upper) == (CiBound::Open, CiBound::Open)));
        }

        // Underdetermined (n < k).
        let err = curvebook_fit::fit_nonlinear(line.as_ref(), &[series_xy(0, "Short", &[1.0], &[2.0])], &HookContext::default(), &cfg);
        assert!(matches!(err, Err(curvebook_fit::FitError::InsufficientData { required: 2, actual: 1 })));

        // Robust Cauchy (noisy and exact): all parametric inference and bands suppressed.
        let rcfg = SolverConfig { method: FitMethod::RobustCauchy, ..cfg.clone() };
        let rfit = fit_with(line.as_ref(), &[series_xy(0, "Rob", &[1.0, 2.0, 3.0, 4.0], &[2.0, 4.1, 5.9, 8.2])], &rcfg);
        assert!(rfit.is_robust_cauchy() && rfit.aic_c.is_none() && !has_any_ci_band(&rfit, 0) && !has_any_pi_band(&rfit, 0));
        assert!(rfit.parameters.iter().all(|p| p.se.is_nan()));

        // SC-A4.4 #2: Unstable parameter under IdentifyUnstableParameters suppresses bands on affected dataset.
        let xs_c: Vec<f64> = (0..12).map(f64::from).collect();
        let nc = [0.02, -0.015, 0.01, -0.025, 0.015, -0.01, 0.02, -0.02, 0.005, -0.015, 0.025, -0.01];
        let ys_c: Vec<f64> = xs_c.iter().zip(nc).map(|(&x, e)| 1.5 + 2.5 * x + e).collect();
        let col = dsl_compile("Y = A*X + B + C*(X + 1 + 0.00001*X*X)\n# Inits: A=2.0, B=1.0, C=0.0");
        let fit_u = fit_with(
            &col,
            &[series_xy(0, "Col", &xs_c, &ys_c)],
            &SolverConfig { identifiability_mode: Some(IdentifiabilityMode::IdentifyUnstableParameters), ..cfg.clone() },
        );
        assert!(matches!(fit_u.identifiability, FitIdentifiability::Ambiguous { .. }));
        assert!(!has_any_ci_band(&fit_u, 0) && !has_any_pi_band(&fit_u, 0), "SC-A4.4 #2: unstable dataset must suppress CI/PI bands");
        assert!(fit_u.datasets[0].curve_overlay.as_ref().is_some_and(|ov| !ov.points.is_empty()), "best-fit curve itself must remain plottable");

        // SC-A4.4 #4: Active box-constraint hit suppresses bands on affected dataset only, preserving unaffected dataset bands in global fit.
        let t_b: Vec<f64> = (0..=8).map(|i| i as f64 * 1.5).collect();
        let y_bound: Vec<f64> =
            t_b.iter().enumerate().map(|(i, &ti)| -12.0 + 112.0 * (-0.2 * ti).exp() + if i % 2 == 0 { 0.5 } else { -0.5 }).collect();
        let y_clean: Vec<f64> =
            t_b.iter().enumerate().map(|(i, &ti)| 25.0 + 75.0 * (-0.2 * ti).exp() + if i % 2 == 0 { 0.5 } else { -0.5 }).collect();
        let global_cfg = SolverConfig {
            parameter_rules: vec![
                rule_shared("K"),
                ParameterRule {
                    name: "Plateau".to_owned(),
                    scope: ParameterScope::Local,
                    initial_override: Some(5.0),
                    lower_bound: Some(0.0),
                    upper_bound: None,
                },
            ],
            ..cfg
        };
        let fit_b = fit_with(decay.as_ref(), &[series_xy(0, "BoundHit", &t_b, &y_bound), series_xy(1, "Clean", &t_b, &y_clean)], &global_cfg);
        let p_plat0 = fit_b.parameters.iter().find(|p| p.name == "Plateau" && p.dataset_index == Some(0)).unwrap();
        let p_plat1 = fit_b.parameters.iter().find(|p| p.name == "Plateau" && p.dataset_index == Some(1)).unwrap();
        assert!(p_plat0.notes.contains(&ParameterNote::HitLowerBound));
        assert!(!p_plat1.notes.contains(&ParameterNote::HitLowerBound));
        assert!(!has_any_ci_band(&fit_b, 0) && !has_any_pi_band(&fit_b, 0), "SC-A4.4 #4: bound-active dataset 0 must suppress CI/PI bands");
        assert!(
            fit_b.datasets[0].curve_overlay.as_ref().is_some_and(|ov| !ov.points.is_empty()),
            "bound-active best-fit curve must remain plottable"
        );
        assert!(has_any_ci_band(&fit_b, 1) && has_any_pi_band(&fit_b, 1), "SC-A4.4: unaffected dataset 1 in global fit must retain CI/PI bands");

        // Public compute_profile_likelihood_cis (ss_scale = None) must never emit zero-width Finite(t) on exact SS == 0.
        let j = curvebook_math::linalg::DenseMatrix::from_row_major(3, 1, vec![1.0, 1.0, 1.0]).unwrap();
        let cov_exact = compute_covariance_diagnostics(&j, 0.0, 2, &[2.0], ConfidenceLevel::DEFAULT_95).unwrap();
        let cis_exact = compute_profile_likelihood_cis(&[2.0], 0.0, 2, &cov_exact, &[(None, None)], ConfidenceLevel::DEFAULT_95, |_, _, _| None);
        assert_eq!(cis_exact, vec![(CiBound::Unavailable, CiBound::Unavailable)]);
    }

    #[test]
    fn r39_30_independent_exact_and_ambiguous_datasets_isolate_ambiguous_note() {
        // Dataset 0 is an exact zero-residual fit; Dataset 1 is noisy with a singular Jacobian (duplicate X = 1.0
        // for a 2-parameter straight line, so residual variance is positive and SE is NaN due to rank deficiency).
        let line = get_builtin_model("straight_line").unwrap();
        let ds_exact = series_xy(0, "Exact", &[0.0, 1.0, 2.0, 3.0, 4.0], &[1.0, 3.0, 5.0, 7.0, 9.0]);
        let ds_ambig = series_xy(1, "Ambiguous", &[1.0, 1.0, 1.0, 1.0, 1.0], &[2.0, 2.3, 1.8, 2.4, 1.9]);
        let cfg = SolverConfig {
            compute_profile_ci: false,
            compute_bands: true,
            identifiability_mode: Some(IdentifiabilityMode::IdentifyAmbiguousFits),
            ..SolverConfig::default()
        };
        let fit = fit_with(line.as_ref(), &[ds_exact, ds_ambig], &cfg);
        assert_eq!(fit.status, FitStatus::Ambiguous);
        assert_eq!(fit.datasets[0].status, FitStatus::Converged);
        assert_eq!(fit.datasets[1].status, FitStatus::Ambiguous);

        for p in fit.parameters.iter().filter(|p| p.dataset_index == Some(0)) {
            assert!(p.se.is_nan(), "exact DS0 {} SE must be NaN", p.name);
            assert_eq!((p.ci_lower, p.ci_upper), (CiBound::Unavailable, CiBound::Unavailable), "exact DS0 {} CI must be Unavailable", p.name);
            assert!(!p.notes.contains(&ParameterNote::Ambiguous), "exact DS0 {} must not inherit Ambiguous from DS1", p.name);
        }
        for p in fit.parameters.iter().filter(|p| p.dataset_index == Some(1)) {
            assert!(p.se.is_nan(), "ambiguous DS1 {} SE must be NaN", p.name);
            assert!(p.notes.contains(&ParameterNote::Ambiguous), "ambiguous DS1 {} must retain ParameterNote::Ambiguous", p.name);
        }
        assert!(!has_any_ci_band(&fit, 0) && !has_any_ci_band(&fit, 1));
    }

    #[test]
    fn r39_30_f4_boundary_oracles_ulp_offset_replicated_ss_within_and_nonfinite() {
        let line = get_builtin_model("straight_line").unwrap();
        let cfg = SolverConfig { compute_profile_ci: true, compute_bands: true, ..SolverConfig::default() };

        // 1. Genuine residual well above 64 * eps (1e-12 relative) preserves finite SE & profile CI.
        let ds_resolved = series_xy(0, "Resolved", &[0.0, 1.0, 2.0, 3.0, 4.0], &[1.0, 3.0 + 1e-11, 5.0 - 1e-11, 7.0 + 1e-11, 9.0 - 1e-11]);
        let fit_res = fit_with(line.as_ref(), &[ds_resolved], &cfg);
        assert!(fit_res.parameters.iter().all(|p| p.se.is_finite() && p.se > 0.0), "resolved residual must retain finite SE");
        assert!(
            fit_res.parameters.iter().all(|p| matches!((p.ci_lower, p.ci_upper), (CiBound::Finite(_), CiBound::Finite(_)))),
            "resolved residual must retain finite profile CIs"
        );

        // 2. Large constant offset (1e8 + linear) with genuine scatter keeps finite SE.
        let ds_offset = series_xy(0, "Offset", &[0.0, 1.0, 2.0, 3.0, 4.0], &[1e8 + 1.1, 1e8 + 2.9, 1e8 + 5.2, 1e8 + 6.8, 1e8 + 9.1]);
        let fit_off = fit_with(line.as_ref(), &[ds_offset], &cfg);
        assert!(fit_off.parameters.iter().all(|p| p.se.is_finite() && p.se > 0.0), "1e8 offset noisy fit must retain finite SE");

        // 3. Replicated ss_within > 0 with exact mean curve (mean residuals == 0) preserves finite SE & profile CIs (F2).
        let xs_rep = [0.0, 1.0, 2.0, 3.0, 4.0];
        let mut pts_rep = Vec::new();
        for (row, &x) in xs_rep.iter().enumerate() {
            let y_mean = 1.0 + 2.0 * x;
            pts_rep.push(curvebook_fit::DataPoint { row, n: Some(3.0), sd: Some(1.0), ..curvebook_fit::DataPoint::xy(x, y_mean) });
        }
        let ds_rep = curvebook_fit::DatasetSeries {
            data_set_index: 0,
            label: String::from("RepExactMean"),
            points: pts_rep,
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: true,
            column_title_value: None,
        };
        let fit_rep = fit_with(line.as_ref(), &[ds_rep], &cfg);
        assert!(
            fit_rep.parameters.iter().all(|p| p.se.is_finite() && p.se > 0.0),
            "replicated ss_within > 0 with exact mean fit must retain finite SE: {:?}",
            fit_rep.parameters
        );
        assert!(
            fit_rep.parameters.iter().all(|p| matches!((p.ci_lower, p.ci_upper), (CiBound::Finite(_), CiBound::Finite(_)))),
            "replicated ss_within > 0 must retain finite profile CIs (F2): {:?}",
            fit_rep.parameters
        );
    }

    #[test]
    fn persisted_fit_precision_classes_distinguish_exact_saturated_underdetermined_near_exact_and_bound() {
        use crate::common::{exec_nl, nl_fast, rule_local_bounds, xy_sheet_single};
        use curvebook_doc::{Cell, DataSheet, FitMethod, FitPrecisionClass, LinearRegressionSpec, SubcolumnMode, TableArchetype, XyTable};
        use curvebook_fit::execute_analysis;

        // 1. Exact positive-df nonlinear fit -> ExactZeroResidual, bands suppressed.
        let mut nl_exact = nl_fast("straight_line");
        nl_exact.confidence_bands = true;
        nl_exact.prediction_bands = true;
        let sh_exact = xy_sheet_single("nl-exact", "Exact", "Y", &[0.0, 1.0, 2.0, 3.0], &[1.0, 3.0, 5.0, 7.0]);
        let res_exact = exec_nl(&sh_exact, nl_exact.clone());
        assert_eq!(res_exact.fit_precision_for_dataset(0), Some(FitPrecisionClass::ExactZeroResidual));
        assert!(res_exact.checklist.iter().any(|c| c.assumption == "Fit precision and uncertainty eligibility"));
        assert!(
            res_exact.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap().footnotes.iter().any(|f| f.contains("exact zero-residual fit"))
        );

        // 2. Saturated (df = 0) nonlinear fit -> SaturatedZeroDf (never ExactZeroResidual).
        let sh_sat = xy_sheet_single("nl-sat", "Sat", "Y", &[0.0, 1.0], &[1.0, 3.0]);
        let res_sat = exec_nl(&sh_sat, nl_exact.clone());
        assert_eq!(res_sat.fit_precision_for_dataset(0), Some(FitPrecisionClass::SaturatedZeroDf));
        assert!(!res_sat.fit_precision_for_dataset(0).unwrap().is_exact_positive_df());

        // 3. Near-exact noisy fit -> NearExactNoisy (retains supported SE/CIs/bands!).
        let sh_near = xy_sheet_single("nl-near", "Near", "Y", &[0.0, 1.0, 2.0, 3.0, 4.0], &[1.0, 3.0 + 1e-6, 5.0 - 1e-6, 7.0 + 1e-6, 9.0]);
        let res_near = exec_nl(&sh_near, nl_exact.clone());
        assert_eq!(res_near.fit_precision_for_dataset(0), Some(FitPrecisionClass::NearExactNoisy));
        assert!(res_near.fit_precision_for_dataset(0).unwrap().supports_bands());

        // 4. Independent exact DS0 + ambiguous DS1 (single unique X = 1.0 with 4 replicates) -> distinct per-dataset classes!
        let mut xy_pair = XyTable::new(SubcolumnMode::RawReplicates(4), 2, 4).unwrap();
        xy_pair.data_sets[0].title = String::from("Exact");
        xy_pair.data_sets[1].title = String::from("Ambiguous");
        for (r, (x, y)) in [(0.0, 1.0), (1.0, 3.0), (2.0, 5.0), (3.0, 7.0)].into_iter().enumerate() {
            xy_pair.set_x_cell(r, Cell::number(x)).unwrap();
            xy_pair.data_sets[0].cells[r][0] = Cell::number(y);
        }
        for (s, y) in [2.0, 2.3, 1.8, 2.4].into_iter().enumerate() {
            xy_pair.data_sets[1].cells[1][s] = Cell::number(y);
        }
        let sh_pair = DataSheet::new("nl-pair", "Pair", TableArchetype::Xy(xy_pair)).unwrap();
        let mut nl_ind = nl_fast("straight_line");
        nl_ind.identifiability_mode = Some(IdentifiabilityMode::IdentifyAmbiguousFits);
        let res_pair = exec_nl(&sh_pair, nl_ind);
        assert_eq!(res_pair.fit_precision_for_dataset(0), Some(FitPrecisionClass::ExactZeroResidual));
        assert_eq!(res_pair.fit_precision_for_dataset(1), Some(FitPrecisionClass::Ambiguous));

        // 5. Robust Cauchy -> Robust.
        let mut nl_rob = nl_fast("straight_line");
        nl_rob.method = FitMethod::RobustCauchy;
        let res_rob = exec_nl(&sh_exact, nl_rob);
        assert_eq!(res_rob.fit_precision_for_dataset(0), Some(FitPrecisionClass::Robust));

        // 6. Bound-active -> BoundActive.
        let mut nl_bnd = nl_fast("straight_line");
        nl_bnd.parameter_rules = vec![rule_local_bounds("Slope", Some(5.0), Some(5.0), None)];
        let sh_noisy = xy_sheet_single("nl-bnd", "Bnd", "Y", &[0.0, 1.0, 2.0, 3.0], &[1.0, 3.2, 4.9, 7.1]);
        let res_bnd = exec_nl(&sh_noisy, nl_bnd);
        assert_eq!(res_bnd.fit_precision_for_dataset(0), Some(FitPrecisionClass::BoundActive));

        // 7. Ordinary linear exact vs saturated.
        let lin = LinearRegressionSpec { confidence_bands: true, prediction_bands: true, ..LinearRegressionSpec::default() };
        let an_lin_exact =
            curvebook_doc::AnalysisSpec::new("lin-ex", sh_exact.id.clone(), curvebook_doc::AnalysisKind::LinearRegression(lin)).unwrap();
        let res_lin_exact = execute_analysis(&an_lin_exact, &sh_exact, &HookContext::default()).unwrap();
        assert_eq!(res_lin_exact.fit_precision_for_dataset(0), Some(FitPrecisionClass::ExactZeroResidual));
        assert!(res_lin_exact.fitted_curves[0].points.iter().all(|p| p.ci_lower.is_none() && p.pred_lower.is_none()));
        assert!(
            res_lin_exact.checklist.iter().any(|c| c.assumption == "Fit precision and uncertainty eligibility"),
            "linear exact fit must emit Info checklist item matching nonlinear"
        );

        // Non-dyadic exact decimal linear fit across scales (1e-9, 1.0, 1e9) must classify as ExactZeroResidual
        // (not NearExactNoisy) and suppress rounding-dust SE, CIs, bands, and F/P.
        for scale in [1e-9_f64, 1.0, 1e9] {
            let xs: Vec<f64> = [0.1, 0.2, 0.3, 0.4].into_iter().map(|v| v * scale).collect();
            let ys: Vec<f64> = [1.2, 1.4, 1.6, 1.8].into_iter().map(|v| v * scale).collect();
            let sh_dec = xy_sheet_single("lin-dec", "Dec", "Y", &xs, &ys);
            let an_dec = curvebook_doc::AnalysisSpec::new("an-dec", sh_dec.id.clone(), curvebook_doc::AnalysisKind::LinearRegression(lin)).unwrap();
            let res_dec = execute_analysis(&an_dec, &sh_dec, &HookContext::default()).unwrap();
            assert_eq!(
                res_dec.fit_precision_for_dataset(0),
                Some(FitPrecisionClass::ExactZeroResidual),
                "non-dyadic exact decimal line at scale {scale:e} must be ExactZeroResidual"
            );
            assert!(res_dec.fitted_curves[0].points.iter().all(|p| p.ci_lower.is_none() && p.pred_lower.is_none()));
            let summary = res_dec.tabs.iter().find(|t| t.id == "linear_summary").unwrap();
            for row_name in ["SE of Slope", "SE of Intercept", "F", "P value"] {
                let r_idx = summary.row_labels.iter().position(|l| l == row_name).unwrap();
                assert_eq!(
                    summary.rows[r_idx][0],
                    curvebook_doc::ResultCell::Empty,
                    "{row_name} must be unavailable on exact decimal line at scale {scale:e}"
                );
            }
        }

        let an_lin_sat = curvebook_doc::AnalysisSpec::new("lin-sat", sh_sat.id.clone(), curvebook_doc::AnalysisKind::LinearRegression(lin)).unwrap();
        assert!(
            matches!(
                execute_analysis(&an_lin_sat, &sh_sat, &HookContext::default()),
                Err(curvebook_fit::FitError::InsufficientData { required: 3, actual: 2 })
            ),
            "ordinary linear regression must refuse df = 0 (n = 2) with InsufficientData rather than fabricating a perfect fit"
        );

        // 8. F5: Additive secondary facets (e.g., ExactZeroResidual + BoundActive co-occur).
        let mut nl_ex_bnd = nl_fast("straight_line");
        nl_ex_bnd.parameter_rules = vec![rule_local_bounds("Slope", Some(2.0), Some(2.0), None)];
        let res_ex_bnd = exec_nl(&sh_exact, nl_ex_bnd);
        let entry_eb = res_ex_bnd.fit_precision_entry(0).expect("precision entry for exact+bound");
        assert!(entry_eb.has_class(FitPrecisionClass::ExactZeroResidual), "expected ExactZeroResidual, got {entry_eb:?}");
        assert!(entry_eb.has_class(FitPrecisionClass::BoundActive), "expected BoundActive secondary facet, got {entry_eb:?}");

        // 9. F6: Scale-invariant NearExactNoisy on large/small Y scales (non-constant tiny noise).
        let xs_tiny: Vec<f64> = [0.0, 1.0, 2.0, 3.0, 4.0].to_vec();
        let ys_tiny: Vec<f64> = [1e-9, 3e-9 + 1e-13, 5e-9 - 1e-13, 7e-9 + 1e-13, 9e-9].to_vec();
        let sh_tiny = xy_sheet_single("nl-tiny-near", "TinyNear", "Y", &xs_tiny, &ys_tiny);
        let res_tiny = exec_nl(&sh_tiny, nl_exact.clone());
        assert_eq!(res_tiny.fit_precision_for_dataset(0), Some(FitPrecisionClass::NearExactNoisy));

        // 10. F7 & F8: Shared global fit with 1 exact + 1 noisy dataset keeps pooled variance positive,
        // preserves bands, and uses global fit.df (not rounded fractional per-dataset effective_df).
        let mut xy_shared = XyTable::new(SubcolumnMode::Single, 2, 5).unwrap();
        xy_shared.data_sets[0].title = String::from("ExactDS");
        xy_shared.data_sets[1].title = String::from("NoisyDS");
        for (r, (x, y0, y1)) in [(0.0, 1.0, 2.0), (1.0, 3.0, 4.2), (2.0, 5.0, 5.8), (3.0, 7.0, 8.1), (4.0, 9.0, 9.9)].into_iter().enumerate() {
            xy_shared.set_x_cell(r, Cell::number(x)).unwrap();
            xy_shared.data_sets[0].cells[r][0] = Cell::number(y0);
            xy_shared.data_sets[1].cells[r][0] = Cell::number(y1);
        }
        let sh_shared = DataSheet::new("nl-shared-mix", "SharedMix", TableArchetype::Xy(xy_shared)).unwrap();
        let mut nl_shared = nl_fast("straight_line");
        nl_shared.confidence_bands = true;
        nl_shared.parameter_rules = vec![crate::common::rule_shared("Slope")];
        let res_shared = exec_nl(&sh_shared, nl_shared.clone());
        assert_eq!(res_shared.fit_precision_for_dataset(0), Some(FitPrecisionClass::PositiveDf));
        assert_eq!(res_shared.fit_precision_for_dataset(1), Some(FitPrecisionClass::PositiveDf));
        assert!(res_shared.fitted_curves[0].points.iter().any(|p| p.ci_lower.is_some()));

        // Shared fit where all datasets are exact -> both classified ExactZeroResidual, bands suppressed.
        let mut xy_sh_ex = XyTable::new(SubcolumnMode::Single, 2, 4).unwrap();
        xy_sh_ex.data_sets[0].title = String::from("ExA");
        xy_sh_ex.data_sets[1].title = String::from("ExB");
        for (r, x) in [0.0, 1.0, 2.0, 3.0].into_iter().enumerate() {
            xy_sh_ex.set_x_cell(r, Cell::number(x)).unwrap();
            xy_sh_ex.data_sets[0].cells[r][0] = Cell::number(1.0 + 2.0 * x);
            xy_sh_ex.data_sets[1].cells[r][0] = Cell::number(5.0 + 2.0 * x);
        }
        let sh_sh_ex = DataSheet::new("nl-shared-ex", "SharedEx", TableArchetype::Xy(xy_sh_ex)).unwrap();
        let res_sh_ex = exec_nl(&sh_sh_ex, nl_shared);
        assert_eq!(res_sh_ex.fit_precision_for_dataset(0), Some(FitPrecisionClass::ExactZeroResidual));
        assert_eq!(res_sh_ex.fit_precision_for_dataset(1), Some(FitPrecisionClass::ExactZeroResidual));
        assert!(res_sh_ex.fitted_curves[0].points.iter().all(|p| p.ci_lower.is_none()));

        // 11. F9 & I6.8: Exact/unresolved finite linear interpolations report Unavailable (never Open/zero-width),
        // and FitPrecisionClass::Robust uses plain prose without internal enum names.
        let exact_ols = curvebook_fit::linear::simple_linear_regression(
            &[
                curvebook_fit::DataPoint::xy(1.0, 3.0),
                curvebook_fit::DataPoint::xy(2.0, 5.0),
                curvebook_fit::DataPoint::xy(3.0, 7.0),
                curvebook_fit::DataPoint::xy(4.0, 9.0),
            ],
            &curvebook_fit::linear::SimpleLinearOptions { unknown_y_values: vec![6.0], unknown_x_values: vec![2.5], ..Default::default() },
        )
        .unwrap();
        for it in exact_ols.interpolated_x_from_y.iter().chain(&exact_ols.interpolated_y_from_x) {
            assert_eq!((it.ci_lower, it.ci_upper, it.pred_lower, it.pred_upper), (CiBound::Unavailable, CiBound::Unavailable, None, None));
        }
        let flat_ols = curvebook_fit::linear::simple_linear_regression(
            &[
                curvebook_fit::DataPoint::xy(1.0, 5.0),
                curvebook_fit::DataPoint::xy(2.0, 5.0),
                curvebook_fit::DataPoint::xy(3.0, 5.0),
                curvebook_fit::DataPoint::xy(4.0, 5.0),
            ],
            &curvebook_fit::linear::SimpleLinearOptions { unknown_y_values: vec![5.0], ..Default::default() },
        )
        .unwrap();
        let flat_it = &flat_ols.interpolated_x_from_y[0];
        assert_eq!(
            (flat_it.ci_lower, flat_it.ci_upper, flat_it.pred_lower, flat_it.pred_upper),
            (CiBound::Unavailable, CiBound::Unavailable, None, None)
        );
        assert!(
            !FitPrecisionClass::Robust.band_suppression_reason().unwrap_or_default().contains("NotApplicableInRobustMode"),
            "I6.8: Robust band suppression reason must use plain language"
        );
    }
}
