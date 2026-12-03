//! Independent D1 oracle tests closing coverage gaps in `curvebook-fit`.
//!
//! Provenance:
//! - Black-box reference values were computed in base R 4.5.2 (`nls`, `confint`, `lm`, `pf`,
//!   `pchisq`, `qchisq`, `cor.test(..., method="spearman")`) and exact analytical Swed & Eisenhart
//!   (1943) hypergeometric runs probability (`2 / choose(8, 4) = 1/35`).

use crate::common::{param_val, series_xy};
use curvebook_doc::{CiBound, ParameterRule, ParameterScope};
use curvebook_fit::diagnostics::{
    compare_models_lrt, compute_covariance_diagnostics, compute_deviance_profile_likelihood_cis, compute_profile_likelihood_cis,
    dagostino_pearson_test, homoscedasticity_spearman_test, runs_test,
};
use curvebook_fit::library::get_builtin_model;
use curvebook_fit::solver::{SolverConfig, compare_vs_horizontal_line, fit_nonlinear};
use curvebook_fit::types::HookContext;
use curvebook_math::ConfidenceLevel;
use curvebook_math::linalg::matrix::DenseMatrix;

fn assert_close(label: &str, actual: f64, expected: f64, rel_tol: f64, abs_tol: f64) {
    assert!(actual.is_finite(), "{label}: expected finite {expected:.16e}, got {actual:?}");
    let err = (actual - expected).abs();
    let limit = abs_tol.max(rel_tol * expected.abs());
    assert!(err <= limit, "{label}: actual={actual:.16e}, expected={expected:.16e}, err={err:.3e} > limit={limit:.3e}");
}

#[test]
fn lrt_homoscedasticity_runs_and_dagostino_pearson_match_oracles() {
    // Gaussian LRT: n=20, SS_null=120, df_null=18, SS_alt=45, df_alt=16.
    // oracle: R 4.5.2 g2 = 20 * log(120 / 45); pchisq(g2, df = 2, lower.tail = FALSE)
    let lrt = compare_models_lrt(120.0, 18, 45.0, 16, 20, 0.05).unwrap();
    assert_eq!(lrt.df_diff, 2);
    assert!(lrt.preferred_complex_model);
    assert_close("lrt_g2", lrt.lr_statistic, 19.616_585_060_234_524, 1e-12, 1e-13);
    assert_close("lrt_p", lrt.p_value, 5.499_366_670_846_942e-5, 1e-11, 1e-13);
    assert!(compare_models_lrt(120.0, 16, 45.0, 18, 20, 0.05).is_err());
    assert!(compare_models_lrt(-1.0, 18, 45.0, 16, 20, 0.05).is_err());

    // Homoscedasticity Spearman rank correlation between y_hat and |residual|.
    let yh = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let res_h = [0.1, -0.2, 0.4, -0.5, 0.8, -1.1, 1.5, -2.0];
    let homo = homoscedasticity_spearman_test(&yh, &res_h, 0.05).unwrap();
    // oracle: R 4.5.2 cor.test(yh, abs(res_h), method = "spearman")$estimate == 1.0
    assert_close("spearman_homo_rho", homo.spearman_rho, 1.0, 1e-13, 1e-14);
    assert!(!homo.homoscedastic);
    assert!(homoscedasticity_spearman_test(&[1.0, 2.0], &[0.1, -0.1], 0.05).is_none());

    // Exact Swed & Eisenhart (1943) runs test: 4 negatives followed by 4 positives (zeros ignored).
    // P(R <= 2 | n1=4, n2=4) = 2 / C(8, 4) = 2 / 70 = 1/35.
    let res_runs = [-1.0, -0.5, 0.0, -0.2, -0.1, 0.1, 0.2, 0.5, 1.0];
    let rt = runs_test(&res_runs);
    assert_eq!(rt.n_above, 4);
    assert_eq!(rt.n_below, 4);
    assert_eq!(rt.runs, 2);
    // oracle: Swed & Eisenhart (1943) exact E[R] = 1 + 2*4*4/8 = 5.0, P(R <= 2) = 2 / 70
    assert_close("runs_expected", rt.expected_runs, 5.0, 1e-14, 1e-15);
    assert_close("runs_p_too_few", rt.p_too_few_runs, 2.0 / 70.0, 1e-12, 1e-14);
    assert!(rt.deviates_significantly);
    let rt_same = runs_test(&[1.0, 2.0, 3.0]);
    assert_eq!(rt_same.p_too_few_runs, 1.0);

    // D'Agostino-Pearson residual normality wrapper.
    let near_normal = [-1.4, -0.9, -0.6, -0.3, -0.1, 0.1, 0.3, 0.6, 0.9, 1.4];
    let dp = dagostino_pearson_test(&near_normal).unwrap();
    assert!(dp.statistic >= 0.0 && dp.p_value > 0.5 && dp.passed);
    assert!(dagostino_pearson_test(&[1.0, 2.0, 3.0]).is_none());
}

#[test]
fn profile_likelihood_deviance_profile_and_horizontal_line_comparison_match_r_4_5_2() {
    // 1. Direct oracle for compute_profile_likelihood_cis and compute_deviance_profile_likelihood_cis
    //    on an exact quadratic objective where S(theta) = ss_min + ((theta - theta_hat) / se_raw)^2.
    let theta_hat = [2.5_f64];
    let j = DenseMatrix::from_row_major(1, 1, vec![2.0]).unwrap(); // (J^T J)^-1 = 0.25 => se_raw = 0.5
    let ss_min = 10.0_f64;
    let df = 10_usize; // s^2 = 1.0 => se = 0.5
    let cov = compute_covariance_diagnostics(&j, ss_min, df, &theta_hat, ConfidenceLevel::DEFAULT_95).unwrap();
    let bounds = [(None, None)];

    let gauss_ci = compute_profile_likelihood_cis(&theta_hat, ss_min, df, &cov, &bounds, ConfidenceLevel::DEFAULT_95, |_k, val, _seed| {
        let d = val - theta_hat[0];
        Some((ss_min + 4.0 * d * d, vec![val]))
    });
    // oracle: R 4.5.2 2.5 +/- 0.5 * qt(0.975, 10) = 2.5 +/- 0.5 * 2.2281388519649385
    let half_gauss = 0.5 * 2.228_138_851_964_938_5;
    let (CiBound::Finite(g_lo), CiBound::Finite(g_hi)) = gauss_ci[0] else {
        panic!("expected finite Gaussian profile CI, got {:?}", gauss_ci[0]);
    };
    assert_close("gauss_profile_lo", g_lo, 2.5 - half_gauss, 1e-6, 1e-6);
    assert_close("gauss_profile_hi", g_hi, 2.5 + half_gauss, 1e-6, 1e-6);

    let dev_ci = compute_deviance_profile_likelihood_cis(&theta_hat, ss_min, &cov, &bounds, ConfidenceLevel::DEFAULT_95, |_k, val, _seed| {
        let d = val - theta_hat[0];
        Some((ss_min + 4.0 * d * d, vec![val]))
    });
    // oracle: R 4.5.2 2.5 +/- 0.5 * qnorm(0.975) = 2.5 +/- 0.5 * 1.9599639845400534
    let half_dev = 0.5 * 1.959_963_984_540_053_4;
    let (CiBound::Finite(d_lo), CiBound::Finite(d_hi)) = dev_ci[0] else {
        panic!("expected finite deviance profile CI, got {:?}", dev_ci[0]);
    };
    assert_close("deviance_profile_lo", d_lo, 2.5 - half_dev, 1e-6, 1e-6);
    assert_close("deviance_profile_hi", d_hi, 2.5 + half_dev, 1e-6, 1e-6);

    // 2. End-to-end exponential decay fit + compare_vs_horizontal_line against R 4.5.2 nls + anova(lm(y~1), nls).
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];
    let ys = [10.1, 6.2, 3.8, 2.4, 1.4, 0.9, 0.55, 0.25];
    let ds = vec![series_xy(0, "decay", &xs, &ys)];
    let model = get_builtin_model("one_phase_decay").unwrap();
    // Fix Plateau = 0.0 so model is Y = Y0 * exp(-K * X) matching R nls(y ~ a * exp(-k * x)).
    let mut cfg = SolverConfig::default();
    cfg.parameter_rules.push(ParameterRule {
        name: "Plateau".to_string(),
        scope: ParameterScope::Constant(0.0),
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    });
    let hooks = HookContext::default();
    let fit = fit_nonlinear(model.as_ref(), &ds, &hooks, &cfg).unwrap();

    // oracle: R 4.5.2 nls(y_nl ~ a * exp(-k * x_nl), start = list(a = 10, k = 0.5))
    assert_close("nls_y0", param_val(&fit, "Y0"), 10.093_491_426_467_457, 1e-5, 1e-5);
    assert_close("nls_k", param_val(&fit, "K"), 0.485_801_224_692_438, 1e-5, 1e-5);

    let horiz = compare_vs_horizontal_line(&fit, &ds, &hooks, &cfg).unwrap();
    let entry = &horiz.per_dataset[0];
    // oracle: R 4.5.2 extra-SS F-test vs lm(y_nl ~ 1): ss0=81.865, ss1=0.0070815504, F=69355.929555, p=2.0228066e-13
    assert_close("horiz_f_stat", entry.f_statistic.unwrap(), 69_355.929_555_360_62, 1e-3, 1.0);
    assert_close("horiz_p_val", entry.p_value.unwrap(), 2.022_806_604_047_447_2e-13, 1e-2, 1e-13);
}
