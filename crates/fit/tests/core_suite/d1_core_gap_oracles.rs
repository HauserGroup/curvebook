//! Independent D1 oracle tests closing coverage gaps in `curvebook-fit`.
//!
//! Oracle case files:
//! - `crates/fit/tests/oracles/core_gap_oracles.json` (legacy R 4.5.2 + Swed & Eisenhart 1943 exact)
//! - `crates/fit/tests/oracles/residual_normality_shapiro_wilk.json` (R 4.6.1 `stats::shapiro.test`)
//! - `crates/fit/tests/oracles/residual_normality_anderson_darling.json` (`scipy.stats.anderson` + `statsmodels.stats.diagnostic.normal_ad`)

use crate::common::{param_val, series_xy};
use curvebook_doc::{CiBound, ParameterRule, ParameterScope};
use curvebook_fit::diagnostics::{
    anderson_darling_test, compare_models_lrt, compute_covariance_diagnostics, compute_deviance_profile_likelihood_cis,
    compute_profile_likelihood_cis, dagostino_pearson_test, homoscedasticity_spearman_test, runs_test, shapiro_wilk_test,
};
use curvebook_fit::library::get_builtin_model;
use curvebook_fit::solver::{SolverConfig, compare_vs_horizontal_line, fit_nonlinear};
use curvebook_fit::types::HookContext;
use curvebook_math::ConfidenceLevel;
use curvebook_math::linalg::matrix::DenseMatrix;
use curvebook_testkit::oracle::{ActualValue, CaseFile};

fn load_core_gap_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/core_gap_oracles.json", include_str!("../oracles/core_gap_oracles.json"))
        .expect("valid core_gap_oracles.json")
}

fn load_shapiro_wilk_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/fit/tests/oracles/residual_normality_shapiro_wilk.json",
        include_str!("../oracles/residual_normality_shapiro_wilk.json"),
    )
    .expect("valid residual_normality_shapiro_wilk.json")
}

fn load_anderson_darling_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/fit/tests/oracles/residual_normality_anderson_darling.json",
        include_str!("../oracles/residual_normality_anderson_darling.json"),
    )
    .expect("valid residual_normality_anderson_darling.json")
}

#[test]
fn lrt_homoscedasticity_runs_and_dagostino_pearson_match_oracles() {
    let oracles = load_core_gap_oracles();

    let lrt_case = oracles.case("gaussian_lrt_20_obs").unwrap();
    let lrt = compare_models_lrt(
        lrt_case.input_f64(&oracles.file, "ss_null").unwrap(),
        lrt_case.input_i64(&oracles.file, "df_null").unwrap() as usize,
        lrt_case.input_f64(&oracles.file, "ss_alt").unwrap(),
        lrt_case.input_i64(&oracles.file, "df_alt").unwrap() as usize,
        lrt_case.input_i64(&oracles.file, "n_obs").unwrap() as usize,
        lrt_case.input_f64(&oracles.file, "alpha").unwrap(),
    )
    .unwrap();
    oracles.assert_case(
        "gaussian_lrt_20_obs",
        &[
            ("df_diff", ActualValue::from(lrt.df_diff)),
            ("preferred_complex_model", ActualValue::from(lrt.preferred_complex_model)),
            ("lr_statistic", ActualValue::from(lrt.lr_statistic)),
            ("p_value", ActualValue::from(lrt.p_value)),
        ],
    );
    assert!(compare_models_lrt(120.0, 16, 45.0, 18, 20, 0.05).is_err());
    assert!(compare_models_lrt(-1.0, 18, 45.0, 16, 20, 0.05).is_err());

    let homo_case = oracles.case("homoscedasticity_spearman_monotone").unwrap();
    let yh = homo_case.input_f64_vec(&oracles.file, "y_hat").unwrap();
    let res_h = homo_case.input_f64_vec(&oracles.file, "residuals").unwrap();
    let homo = homoscedasticity_spearman_test(&yh, &res_h, homo_case.input_f64(&oracles.file, "alpha").unwrap()).unwrap();
    oracles.assert_case(
        "homoscedasticity_spearman_monotone",
        &[("spearman_rho", ActualValue::from(homo.spearman_rho)), ("homoscedastic", ActualValue::from(homo.homoscedastic))],
    );
    assert!(homoscedasticity_spearman_test(&[1.0, 2.0], &[0.1, -0.1], 0.05).is_none());

    let runs_case = oracles.case("runs_test_swed_eisenhart_4_4").unwrap();
    let res_runs = runs_case.input_f64_vec(&oracles.file, "residuals").unwrap();
    let rt = runs_test(&res_runs);
    oracles.assert_case(
        "runs_test_swed_eisenhart_4_4",
        &[
            ("n_above", ActualValue::from(rt.n_above)),
            ("n_below", ActualValue::from(rt.n_below)),
            ("runs", ActualValue::from(rt.runs)),
            ("expected_runs", ActualValue::from(rt.expected_runs)),
            ("p_too_few_runs", ActualValue::from(rt.p_too_few_runs)),
            ("deviates_significantly", ActualValue::from(rt.deviates_significantly)),
        ],
    );
    let rt_same = runs_test(&[1.0, 2.0, 3.0]);
    assert_eq!(rt_same.p_too_few_runs, 1.0);

    // D'Agostino-Pearson residual normality wrapper.
    let near_normal = [-1.4, -0.9, -0.6, -0.3, -0.1, 0.1, 0.3, 0.6, 0.9, 1.4];
    let dp = dagostino_pearson_test(&near_normal).unwrap();
    assert!(dp.statistic >= 0.0 && dp.p_value > 0.5 && dp.passed);
    assert!(dagostino_pearson_test(&[1.0, 2.0, 3.0]).is_none());
}

#[test]
fn shapiro_wilk_and_anderson_darling_match_tool_oracles() {
    let sw_oracles = load_shapiro_wilk_oracles();
    for case in &sw_oracles.cases {
        let values = case.input_f64_vec(&sw_oracles.file, "values").unwrap();
        let res = shapiro_wilk_test(&values).expect("shapiro_wilk_test result");
        assert_eq!(res.test_name, "Shapiro-Wilk");
        sw_oracles.assert_case(
            &case.id,
            &[
                ("statistic", ActualValue::from(res.statistic)),
                ("p_value", ActualValue::from(res.p_value)),
                ("passed", ActualValue::from(res.passed)),
            ],
        );
    }
    assert!(shapiro_wilk_test(&[1.0, 2.0]).is_none());
    assert!(shapiro_wilk_test(&[1.0, 1.0, 1.0, 1.0]).is_none());

    let ad_oracles = load_anderson_darling_oracles();
    for case in &ad_oracles.cases {
        let values = case.input_f64_vec(&ad_oracles.file, "values").unwrap();
        let res = anderson_darling_test(&values).expect("anderson_darling_test result");
        assert_eq!(res.test_name, "Anderson-Darling A2*");
        ad_oracles.assert_case(
            &case.id,
            &[
                ("statistic", ActualValue::from(res.statistic)),
                ("p_value", ActualValue::from(res.p_value)),
                ("passed", ActualValue::from(res.passed)),
            ],
        );
    }
    assert!(anderson_darling_test(&[1.0, 2.0, 3.0]).is_none());
    assert!(anderson_darling_test(&[2.0; 10]).is_none());
}

#[test]
fn profile_likelihood_deviance_profile_and_horizontal_line_comparison_match_r_4_5_2() {
    let oracles = load_core_gap_oracles();

    // 1. Direct oracle for compute_profile_likelihood_cis and compute_deviance_profile_likelihood_cis
    //    on an exact quadratic objective where S(theta) = ss_min + ((theta - theta_hat) / se_raw)^2.
    let prof_case = oracles.case("quadratic_profile_likelihood_cis").unwrap();
    let theta_hat = prof_case.input_f64_vec(&oracles.file, "theta_hat").unwrap();
    let j = DenseMatrix::from_row_major(1, 1, vec![2.0]).unwrap(); // (J^T J)^-1 = 0.25 => se_raw = 0.5
    let ss_min = prof_case.input_f64(&oracles.file, "ss_min").unwrap();
    let df = prof_case.input_i64(&oracles.file, "df").unwrap() as usize; // s^2 = 1.0 => se = 0.5
    let cov = compute_covariance_diagnostics(&j, ss_min, df, &theta_hat, ConfidenceLevel::DEFAULT_95).unwrap();
    let bounds = [(None, None)];

    let gauss_ci = compute_profile_likelihood_cis(&theta_hat, ss_min, df, &cov, &bounds, ConfidenceLevel::DEFAULT_95, |_k, val, _seed| {
        let d = val - theta_hat[0];
        Some((ss_min + 4.0 * d * d, vec![val]))
    });
    let (CiBound::Finite(g_lo), CiBound::Finite(g_hi)) = gauss_ci[0] else {
        panic!("expected finite Gaussian profile CI, got {:?}", gauss_ci[0]);
    };

    let dev_ci = compute_deviance_profile_likelihood_cis(&theta_hat, ss_min, &cov, &bounds, ConfidenceLevel::DEFAULT_95, |_k, val, _seed| {
        let d = val - theta_hat[0];
        Some((ss_min + 4.0 * d * d, vec![val]))
    });
    let (CiBound::Finite(d_lo), CiBound::Finite(d_hi)) = dev_ci[0] else {
        panic!("expected finite deviance profile CI, got {:?}", dev_ci[0]);
    };
    oracles.assert_case(
        "quadratic_profile_likelihood_cis",
        &[
            ("gauss_profile_lo", ActualValue::from(g_lo)),
            ("gauss_profile_hi", ActualValue::from(g_hi)),
            ("deviance_profile_lo", ActualValue::from(d_lo)),
            ("deviance_profile_hi", ActualValue::from(d_hi)),
        ],
    );

    // 2. End-to-end exponential decay fit + compare_vs_horizontal_line against R 4.5.2 nls + anova(lm(y~1), nls).
    let decay_case = oracles.case("one_phase_decay_nls_and_horizontal_line").unwrap();
    let xs = decay_case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = decay_case.input_f64_vec(&oracles.file, "y").unwrap();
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
    let horiz = compare_vs_horizontal_line(&fit, &ds, &hooks, &cfg).unwrap();
    let entry = &horiz.per_dataset[0];

    oracles.assert_case(
        "one_phase_decay_nls_and_horizontal_line",
        &[
            ("nls_y0", ActualValue::from(param_val(&fit, "Y0"))),
            ("nls_k", ActualValue::from(param_val(&fit, "K"))),
            ("horiz_f_stat", ActualValue::from(entry.f_statistic.unwrap())),
            ("horiz_p_val", ActualValue::from(entry.p_value.unwrap())),
        ],
    );
}
