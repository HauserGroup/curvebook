use super::*;
use crate::diagnostics::LackOfFitResult;
use crate::dsl::CompiledDslModel;
use crate::solver::{SolverConfig, fit_nonlinear};
use crate::types::{DataPoint, DatasetSeries, HookContext};

fn sample_linear_fit() -> NonlinearFitResult {
    let model = CompiledDslModel::compile("lin_tab_test", "Y = A * X + B").expect("valid linear model");
    let pts = vec![DataPoint::xy(0.0, 1.0), DataPoint::xy(1.0, 3.1), DataPoint::xy(2.0, 4.9), DataPoint::xy(3.0, 7.1), DataPoint::xy(4.0, 8.9)];
    let series = vec![DatasetSeries {
        data_set_index: 0,
        label: "DS1".to_owned(),
        points: pts,
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    fit_nonlinear(&model, &series, &HookContext::default(), &SolverConfig::default()).expect("linear fit succeeds")
}

#[test]
fn validate_fit_flag_rules_accepts_valid_and_rejects_out_of_range() {
    let valid = FitFlagRules {
        min_r_squared: Some(0.9),
        min_observations: Some(5),
        max_dependency: Some(0.95),
        min_normality_p: Some(0.05),
        min_runs_or_lof_p: Some(0.05),
        max_rout_outliers: Some(1),
        ..Default::default()
    };
    assert!(validate_fit_flag_rules(&FitFlagRules::default()).is_ok());
    assert!(validate_fit_flag_rules(&valid).is_ok());

    for bad in [
        FitFlagRules { min_r_squared: Some(-0.01), ..Default::default() },
        FitFlagRules { min_r_squared: Some(1.01), ..Default::default() },
        FitFlagRules { min_r_squared: Some(f64::NAN), ..Default::default() },
        FitFlagRules { max_dependency: Some(-0.1), ..Default::default() },
        FitFlagRules { max_dependency: Some(1.5), ..Default::default() },
        FitFlagRules { min_normality_p: Some(0.0), ..Default::default() },
        FitFlagRules { min_normality_p: Some(1.0), ..Default::default() },
        FitFlagRules { min_normality_p: Some(f64::NAN), ..Default::default() },
        FitFlagRules { min_runs_or_lof_p: Some(0.0), ..Default::default() },
        FitFlagRules { min_runs_or_lof_p: Some(1.0), ..Default::default() },
        FitFlagRules { min_runs_or_lof_p: Some(f64::INFINITY), ..Default::default() },
    ] {
        let err = validate_fit_flag_rules(&bad).unwrap_err();
        assert!(matches!(err, FitError::InvalidParameter { .. }), "expected InvalidParameter for {bad:?}, got {err:?}");
    }
}

#[test]
fn dataset_ci_unavailable_checks_df_and_convergence_per_dataset_and_globally() {
    let mut fit = sample_linear_fit();
    assert!(!dataset_ci_unavailable(&fit, Some(0)));
    assert!(!dataset_ci_unavailable(&fit, None));

    fit.datasets[0].df = 0;
    assert!(dataset_ci_unavailable(&fit, Some(0)));
    assert!(!dataset_ci_unavailable(&fit, None));

    fit.datasets[0].df = 3;
    fit.datasets[0].status = FitStatus::Diverged;
    assert!(dataset_ci_unavailable(&fit, Some(0)));

    fit.df = 0;
    assert!(dataset_ci_unavailable(&fit, None));

    fit.df = 3;
    fit.status = FitStatus::HitMaxIters;
    assert!(dataset_ci_unavailable(&fit, None));
}

#[test]
fn evaluate_dataset_fit_flags_reports_failures_and_all_threshold_breaches() {
    let mut fit = sample_linear_fit();
    let rules = FitFlagRules {
        min_r_squared: Some(0.99),
        min_observations: Some(10),
        max_dependency: Some(0.5),
        min_normality_p: Some(0.05),
        min_runs_or_lof_p: Some(0.05),
        max_rout_outliers: Some(0),
        ..Default::default()
    };

    // Non-converged dataset is immediately flagged.
    let mut failed_ds = fit.datasets[0].clone();
    failed_ds.status = FitStatus::Diverged;
    failed_ds.failure_reason = Some("step diverged".to_owned());
    let failed_out = evaluate_dataset_fit_flags(&fit, &failed_ds, &rules);
    assert!(failed_out.flagged);
    assert_eq!(failed_out.reasons, vec!["step diverged".to_owned()]);

    // Converged dataset passing lenient rules is not flagged.
    let pass_rules = FitFlagRules { min_r_squared: Some(0.5), min_observations: Some(3), ..Default::default() };
    let pass_out = evaluate_dataset_fit_flags(&fit, &fit.datasets[0], &pass_rules);
    assert!(!pass_out.flagged);
    assert!(pass_out.reasons.is_empty());

    // Trigger all 6 threshold checks on a converged dataset.
    fit.parameters[0].dependency = 0.85;
    let mut ds = fit.datasets[0].clone();
    ds.r_squared = 0.80;
    ds.n_obs = 5;
    ds.n_outliers = 2;
    ds.normality = Some(NormalityTestResult { test_name: "Shapiro-Wilk".to_owned(), statistic: 0.7, p_value: 0.01, passed: false });
    ds.runs_test = Some(RunsTestResult {
        runs: 2,
        n_above: 3,
        n_below: 2,
        expected_runs: 3.4,
        p_too_few_runs: 0.02,
        p_two_sided: 0.04,
        deviates_significantly: true,
    });
    ds.lack_of_fit = Some(LackOfFitResult {
        ss_pure_error: 0.1,
        df_pure_error: 2,
        ss_lack_of_fit: 5.0,
        df_lack_of_fit: 2,
        f_stat: 50.0,
        p_value: 0.01,
        significant_lack_of_fit: true,
    });
    let breached = evaluate_dataset_fit_flags(&fit, &ds, &rules);
    assert!(breached.flagged);
    assert_eq!(breached.reasons.len(), 7, "expected all 7 breach reasons, got {:?}", breached.reasons);
}
