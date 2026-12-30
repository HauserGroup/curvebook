//! D1 independent R 4.5.2 oracle tests for R18.1 (§1.4 Nonlinear Solver, Weighting & Method Extensions).
//!
//! Reference R script: `crates/fit/tests/reference/solver_weighting_rout.R` (R 4.5.2); Predicted-Y quasi-score
//! oracles: `crates/fit/tests/reference/predicted_y_quasi_score.py` (`SciPy 1.18.1`, `statsmodels 0.15.0`).
//!
//! References:
//! - Carroll, R. J. & Ruppert, D. (1988). *Transformation and Weighting in Regression*. Chapman & Hall.
//! - Wedderburn, R. W. M. (1974). Quasi-likelihood functions, generalized linear models, and the Gauss–Newton method. *Biometrika* 61(3), 439–447.
//! - McCullagh, P. & Nelder, J. A. (1989). *Generalized Linear Models*, 2nd ed., ch. 9. Chapman & Hall.
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.
//! - Motulsky, H. J. & Brown, R. E. (2006). Detecting outliers when fitting data with nonlinear regression – a new method based on robust nonlinear regression and the false discovery rate. *BMC Bioinformatics* 7, 123. doi:10.1186/1471-2105-7-123
//! - Moré, J. J. (1978). The Levenberg–Marquardt algorithm: implementation and theory. *Lecture Notes in Mathematics* 630, 105–116. doi:10.1007/BFb0067700
//! - Burnham, K. P. & Anderson, D. R. (2002). *Model Selection and Multimodel Inference*, 2nd ed. Springer.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::common;

use curvebook_doc::{
    Cell, CiBound, ConvergenceStrictness, DataSheet, FitMethod, ModelComparisonMethod, ModelComparisonQuestion, ModelComparisonSpec,
    MultipleVariablesTable, OutlierHandling, ReplicateFitMode, ResultStatus, SheetId, TableArchetype, VariableRole, WeightingScheme, WeightingSource,
};
use curvebook_fit::{
    DataPoint, DatasetSeries, FitError, FitStatus, HookContext, InferenceAvailability, LikelihoodCriteriaAvailability, ModelComparisonOutcome,
    ModelComparisonQuestionRequest, SolverConfig, SynchronizedComparisonRequest, UnknownResponse, compare_models, compare_models_checked,
    compare_models_question, compare_models_synchronized, fit_nonlinear, get_builtin_model,
};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::{ActualValue, CaseFile};

use common::{
    assert_converged, cfg_fast, exec_nl, find_param, fit_with, mean_sd_n, nl_fast, param_val, rule_local_init, rule_shared, series_from_pts,
    series_replicates, series_xy, xy_sheet_replicates, xy_sheet_single,
};

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/solver_weighting_rout.json", include_str!("../oracles/solver_weighting_rout.json"))
        .expect("valid solver_weighting_rout.json")
}

#[test]
fn d1_r18_1_predicted_y_irls_matches_r_oracle_and_handles_zero_y_obs() {
    let oracles = load_oracles();
    let base = oracles.case("predicted_y_irls_relative_square").unwrap();
    let model = get_builtin_model("one_phase_decay").unwrap();
    let xs = base.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = base.input_f64_vec(&oracles.file, "y").unwrap();
    let ds = series_xy(0, "DecayZeroObs", &xs, &ys);

    // ObservedY must reject y_obs == 0.0 as ImpossibleWeights.
    let obs_cfg = SolverConfig { weighting: WeightingScheme::RelativeSquare, weighting_source: WeightingSource::ObservedY, ..cfg_fast() };
    let obs_err = fit_nonlinear(model.as_ref(), std::slice::from_ref(&ds), &HookContext::default(), &obs_cfg).unwrap_err();
    assert!(matches!(obs_err, FitError::ImpossibleWeights { .. }), "expected ObservedY ImpossibleWeights, got {obs_err:?}");

    for (case_id, scheme) in [
        ("predicted_y_irls_relative_square", WeightingScheme::RelativeSquare),
        ("predicted_y_irls_relative", WeightingScheme::Relative),
        ("predicted_y_irls_general_power_1_5", WeightingScheme::GeneralPowerY(1.5)),
    ] {
        let cfg = SolverConfig { weighting: scheme, weighting_source: WeightingSource::PredictedY, ..cfg_fast() };
        let fit = fit_with(model.as_ref(), std::slice::from_ref(&ds), &cfg);
        assert_converged(&fit, &format!("scheme={scheme:?}"));
        oracles.assert_case(
            case_id,
            &[
                ("Y0", ActualValue::from(param_val(&fit, "Y0"))),
                ("Plateau", ActualValue::from(param_val(&fit, "Plateau"))),
                ("K", ActualValue::from(param_val(&fit, "K"))),
                ("weighted_ss", ActualValue::from(fit.weighted_ss)),
                ("Y0.se", ActualValue::from(find_param(&fit, "Y0").se)),
                ("Plateau.se", ActualValue::from(find_param(&fit, "Plateau").se)),
                ("K.se", ActualValue::from(find_param(&fit, "K").se)),
            ],
        );
    }
}

/// Apportioned per-dataset RSDR for shared robust fits is a CurveBook convention (each shared parameter
/// counts `1 / m` towards each of its `m` datasets), so no outside implementation exists to compare against.
/// These relation checks pin its defining properties: the effective parameter counts add up to the global
/// count, a single dataset reproduces the unshared fit, and the RSDR is translation-invariant and
/// scale-equivariant in Y (Motulsky & Brown 2006), which also guards the robust loop's stopping rule.
#[test]
fn shared_robust_apportioned_rsdr_relations() {
    let m_lin = get_builtin_model("straight_line").unwrap();
    let xs5 = [1.0, 2.0, 3.0, 4.0, 5.0];
    let make = |shift: f64, scale: f64| -> Vec<DatasetSeries> {
        (0..4)
            .map(|d| {
                let ys: Vec<f64> = xs5
                    .iter()
                    .enumerate()
                    .map(|(i, &x)| scale * (2.0 * x + 5.0 + if i == 2 { 0.5 } else { 0.1 * ((i + d) as f64 - 2.0) }) + shift)
                    .collect();
                series_xy(d, &format!("D{d}"), &xs5, &ys)
            })
            .collect()
    };
    let robust = |rules: Vec<_>| SolverConfig { method: FitMethod::RobustCauchy, parameter_rules: rules, ..cfg_fast() };
    let rsdr = |fit: &curvebook_fit::NonlinearFitResult| -> Vec<f64> { fit.datasets.iter().map(|d| d.rsdr.unwrap()).collect() };
    let k_eff = |fit: &curvebook_fit::NonlinearFitResult| -> Vec<f64> { fit.datasets.iter().map(|d| d.effective_k_free.unwrap()).collect() };

    let base = make(0.0, 1.0);
    let both = fit_with(m_lin.as_ref(), &base, &robust(vec![rule_shared("Slope"), rule_shared("YIntercept")]));
    assert_eq!(k_eff(&both), vec![0.5; 4], "two shared parameters over four datasets");
    let slope_only = fit_with(m_lin.as_ref(), &base, &robust(vec![rule_shared("Slope")]));
    assert_eq!(k_eff(&slope_only), vec![1.25; 4], "one shared and one local parameter over four datasets");
    assert_approx_eq(k_eff(&slope_only).iter().sum::<f64>(), 5.0, 1e-12, 1e-12, "effective counts add up to the global count");

    let single = std::slice::from_ref(&base[0]);
    let shared_single = fit_with(m_lin.as_ref(), single, &robust(vec![rule_shared("Slope"), rule_shared("YIntercept")]));
    let unshared_single = fit_with(m_lin.as_ref(), single, &robust(Vec::new()));
    assert_eq!(k_eff(&shared_single), vec![2.0]);
    assert_approx_eq(rsdr(&shared_single)[0], rsdr(&unshared_single)[0], 1e-12, 1e-12, "one dataset: apportioning changes nothing");

    // The robust reweighting loop stops when a pass moves the fitted values by less than a fixed fraction
    // of the residual scatter, so adding a constant to Y, even one 10^4 times the scatter, must not
    // change where it stops. Each pass's inner fit cannot resolve a change in fitted values much below
    // sqrt(machine epsilon) times the residual norm (the drop in the sum of squares rounds away), so
    // agreement is to about 1e-7 of the pooled scatter: absolute 1e-6 here, where the scatter is about 0.2.
    for (shift, scale) in [(1.0, 1.0), (-7.5, 1.0), (1.0e3, 1.0), (1.0e4, 1.0), (0.0, 4.0), (0.0, 0.01)] {
        let moved = fit_with(m_lin.as_ref(), &make(shift, scale), &robust(vec![rule_shared("Slope"), rule_shared("YIntercept")]));
        for (got, want) in rsdr(&moved).iter().zip(rsdr(&both)) {
            assert_approx_eq(*got, scale * want, scale * 1e-6, 0.0, &format!("RSDR under y -> {scale} y + {shift}"));
        }
    }
}

/// Predicted-Y IRLS against an independent route: at convergence the weights `1 / |Y_hat|^k` make the
/// fit solve the quasi-likelihood score equation `sum (y - mu) / |mu|^k * dmu/dbeta = 0` (Wedderburn 1974;
/// McCullagh & Nelder 1989, ch. 9), which `scipy.optimize.root` solves directly without reweighting.
#[test]
fn predicted_y_irls_matches_scipy_quasi_score_root() {
    let oracles =
        CaseFile::from_json_str("crates/fit/tests/oracles/predicted_y_quasi_score.json", include_str!("../oracles/predicted_y_quasi_score.json"))
            .expect("valid predicted_y_quasi_score.json");
    let model = get_builtin_model("one_phase_decay").unwrap();
    for (case_id, scheme) in [
        ("quasi_score_relative_square", WeightingScheme::RelativeSquare),
        ("quasi_score_relative", WeightingScheme::Relative),
        ("quasi_score_general_power_1_5", WeightingScheme::GeneralPowerY(1.5)),
    ] {
        let case = oracles.case(case_id).unwrap();
        assert_eq!(case.setting_str(&oracles.file, "model").unwrap(), "one_phase_decay");
        let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
        let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
        let ds = series_xy(0, "QuasiScore", &xs, &ys);
        let cfg = SolverConfig { weighting: scheme, weighting_source: WeightingSource::PredictedY, ..cfg_fast() };
        let fit = fit_with(model.as_ref(), std::slice::from_ref(&ds), &cfg);
        assert_converged(&fit, &format!("scheme={scheme:?}"));
        oracles.assert_case(
            case_id,
            &[
                ("Y0", ActualValue::from(param_val(&fit, "Y0"))),
                ("Plateau", ActualValue::from(param_val(&fit, "Plateau"))),
                ("K", ActualValue::from(param_val(&fit, "K"))),
                ("weighted_ss", ActualValue::from(fit.weighted_ss)),
                ("Y0.se", ActualValue::from(find_param(&fit, "Y0").se)),
                ("Plateau.se", ActualValue::from(find_param(&fit, "Plateau").se)),
                ("K.se", ActualValue::from(find_param(&fit, "K").se)),
            ],
        );
    }
}

#[test]
fn d1_r18_1_predicted_y_returns_impossible_weights_when_y_hat_is_zero() {
    let model = get_builtin_model("straight_line").unwrap();
    let ds = series_xy(0, "ZeroCrossing", &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0], &[0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
    let cfg = SolverConfig { weighting: WeightingScheme::RelativeSquare, weighting_source: WeightingSource::PredictedY, ..cfg_fast() };
    assert_eq!(fit_with(model.as_ref(), &[ds], &cfg).status, FitStatus::ImpossibleWeights);
}

/// For a straight line, Predicted-Y IRLS solves the score equation of a GLM with identity link and
/// variance `mu^k`, so statsmodels' own GLM fitter (Gamma, Poisson, Tweedie 1.5; `scale="X2"`) is an
/// independent implementation (McCullagh & Nelder 1989, ch. 9).
#[test]
fn predicted_y_irls_straight_line_matches_statsmodels_glm() {
    let oracles =
        CaseFile::from_json_str("crates/fit/tests/oracles/predicted_y_quasi_score.json", include_str!("../oracles/predicted_y_quasi_score.json"))
            .expect("valid predicted_y_quasi_score.json");
    let model = get_builtin_model("straight_line").unwrap();
    for (case_id, scheme) in [
        ("glm_straight_line_relative_square", WeightingScheme::RelativeSquare),
        ("glm_straight_line_relative", WeightingScheme::Relative),
        ("glm_straight_line_general_power_1_5", WeightingScheme::GeneralPowerY(1.5)),
    ] {
        let case = oracles.case(case_id).unwrap();
        assert_eq!(case.setting_str(&oracles.file, "model").unwrap(), "straight_line");
        let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
        let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
        let ds = series_xy(0, "GlmLine", &xs, &ys);
        let cfg = SolverConfig { weighting: scheme, weighting_source: WeightingSource::PredictedY, ..cfg_fast() };
        let fit = fit_with(model.as_ref(), std::slice::from_ref(&ds), &cfg);
        assert_converged(&fit, &format!("scheme={scheme:?}"));
        oracles.assert_case(
            case_id,
            &[
                ("YIntercept", ActualValue::from(param_val(&fit, "YIntercept"))),
                ("Slope", ActualValue::from(param_val(&fit, "Slope"))),
                ("weighted_ss", ActualValue::from(fit.weighted_ss)),
                ("YIntercept.se", ActualValue::from(find_param(&fit, "YIntercept").se)),
                ("Slope.se", ActualValue::from(find_param(&fit, "Slope").se)),
            ],
        );
    }
}

#[test]
fn d1_r18_1_predicted_y_presummarized_sufficient_stats_match_raw_replicates() {
    let model = get_builtin_model("michaelis_menten").unwrap();
    let x_rows = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
    let y_reps = [[19.2, 21.1, 19.7], [32.5, 34.0, 33.4], [51.2, 49.0, 50.1], [66.1, 68.2, 65.8], [79.5, 81.2, 79.9], [88.0, 89.6, 88.8]];
    let ds_raw = series_replicates(0, "Raw", &x_rows, &y_reps);
    let sum_pts = x_rows
        .iter()
        .zip(&y_reps)
        .enumerate()
        .map(|(row, (&x, reps))| {
            let (m, sd, n) = mean_sd_n(reps);
            DataPoint { sd: Some(sd), n: Some(n), row, ..DataPoint::xy(x, m) }
        })
        .collect();
    let mut ds_sum = series_from_pts(0, "MeanSDN", sum_pts);
    ds_sum.is_pre_summarized = true;

    let cfg = SolverConfig { weighting: WeightingScheme::RelativeSquare, weighting_source: WeightingSource::PredictedY, ..cfg_fast() };
    let fit_raw = fit_with(model.as_ref(), &[ds_raw], &cfg);
    let fit_sum = fit_with(model.as_ref(), &[ds_sum], &cfg);
    assert_converged(&fit_raw, "raw");
    assert_converged(&fit_sum, "sum");
    assert_eq!((fit_raw.n_obs, fit_raw.df), (fit_sum.n_obs, fit_sum.df));
    assert!((param_val(&fit_raw, "Vmax") - param_val(&fit_sum, "Vmax")).abs() < 1e-8);
    assert!((param_val(&fit_raw, "Km") - param_val(&fit_sum, "Km")).abs() < 1e-8);
    assert!((fit_raw.weighted_ss - fit_sum.weighted_ss).abs() < 1e-8);
    assert!((find_param(&fit_raw, "Vmax").se - find_param(&fit_sum, "Vmax").se).abs() < 1e-8);
}

#[test]
fn d1_r18_1_predicted_y_robust_and_rout_weight_iteratively() {
    // W4-4: RobustCauchy and ROUT under PredictedY weighting update 1/|Y_hat|^k iteratively
    // rather than optimizing unweighted and applying weights only post-hoc.
    let model = get_builtin_model("straight_line").unwrap();
    let xs: Vec<f64> = (1..=14).map(f64::from).collect();
    // Heteroscedastic errors proportional to Y (small absolute errors at low X, large at high X)
    // plus an extreme outlier at index 13.
    let rel_jitter = [0.02, -0.02, 0.02, -0.02, 0.02, -0.02, 0.02, -0.02, 0.02, -0.02, 0.02, -0.02, 0.02, 0.0];
    let mut ys_clean: Vec<f64> = xs.iter().zip(rel_jitter).map(|(&x, r)| (5.0 + 20.0 * x) * (1.0 + r)).collect();
    // Shift high-X observations upward more strongly to separate weighted vs unweighted robust fits.
    ys_clean[11] += 35.0;
    ys_clean[12] -= 30.0;
    let ds_clean = series_xy(0, "RobustPredYClean", &xs[..13], &ys_clean[..13]);

    let cfg_unw = SolverConfig { method: FitMethod::RobustCauchy, weighting: WeightingScheme::None, ..SolverConfig::default() };
    let cfg_pred = SolverConfig {
        method: FitMethod::RobustCauchy,
        weighting: WeightingScheme::RelativeSquare,
        weighting_source: WeightingSource::PredictedY,
        ..SolverConfig::default()
    };
    let cfg_obs = SolverConfig {
        method: FitMethod::RobustCauchy,
        weighting: WeightingScheme::RelativeSquare,
        weighting_source: WeightingSource::ObservedY,
        ..SolverConfig::default()
    };
    let fit_unw = fit_with(model.as_ref(), std::slice::from_ref(&ds_clean), &cfg_unw);
    let fit_pred = fit_with(model.as_ref(), std::slice::from_ref(&ds_clean), &cfg_pred);
    let fit_obs = fit_with(model.as_ref(), std::slice::from_ref(&ds_clean), &cfg_obs);
    // PredictedY weighted RobustCauchy must actually differ from unweighted RobustCauchy and track ObservedY weighting.
    assert!(
        (param_val(&fit_unw, "YIntercept") - param_val(&fit_pred, "YIntercept")).abs() > 0.25,
        "PredictedY RobustCauchy must weight iteratively, not reuse unweighted estimate: unw={} pred={}",
        param_val(&fit_unw, "YIntercept"),
        param_val(&fit_pred, "YIntercept")
    );
    assert!(
        (param_val(&fit_pred, "YIntercept") - param_val(&fit_obs, "YIntercept")).abs()
            < (param_val(&fit_unw, "YIntercept") - param_val(&fit_obs, "YIntercept")).abs(),
        "PredictedY RobustCauchy should track ObservedY weighting closer than unweighted"
    );
    assert!(fit_pred.rsdr.unwrap() < fit_unw.rsdr.unwrap());

    // ROUT under PredictedY weighting catches outliers cleanly and recovers slope/intercept.
    let jitter = [0.2, -0.15, 0.18, -0.22, 0.16, -0.19, 0.21, -0.17, 0.14, -0.2, 0.19, -0.16, 0.15, 0.0];
    let mut ys: Vec<f64> = xs.iter().zip(jitter).map(|(&x, e)| 5.0 + 2.0 * x + e).collect();
    ys[13] = 95.0;
    let ds = series_xy(0, "RobustPredY", &xs, &ys);
    let cfg_rout = SolverConfig {
        method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
        weighting: WeightingScheme::RelativeSquare,
        weighting_source: WeightingSource::PredictedY,
        ..cfg_fast()
    };
    let fit_rout = fit_with(model.as_ref(), &[ds], &cfg_rout);
    assert_converged(&fit_rout, "rout_pred");
    assert_eq!(fit_rout.n_outliers_excluded, 1);
    assert_eq!(fit_rout.rout.as_ref().unwrap().outlier_indices, vec![13]);
    assert!((param_val(&fit_rout, "Slope") - 2.0).abs() < 0.05);
    assert!((param_val(&fit_rout, "YIntercept") - 5.0).abs() < 0.25);
}

#[test]
fn d1_r18_1_rout_identify_count_only_and_cleaned_data_tab() {
    let oracles = load_oracles();
    let case_id = "rout_identify_count_only_and_cleaned";
    let case = oracles.case(case_id).unwrap();
    let xs: Vec<f64> = (1..=14).map(f64::from).collect();
    let jitter = case.input_f64_vec(&oracles.file, "jitter").unwrap();
    let ys: Vec<f64> = xs.iter().zip(jitter).map(|(&x, e)| 2.0 * x + 5.0 + e).collect();
    let sheet = xy_sheet_single("xy-rout", "ROUT Test", "A", &xs, &ys);

    // 1. IdentifyAndCountOnly: identifies outlier index 13, emits Outliers tab, retains all 14 points in OLS fit.
    let mut nl_count = nl_fast("straight_line");
    nl_count.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 };
    nl_count.outlier_handling = OutlierHandling::IdentifyAndCountOnly;
    let rs_count = exec_nl(&sheet, nl_count);
    assert_eq!(rs_count.status, ResultStatus::UpToDate);
    assert!(rs_count.eliminated_outliers.is_empty(), "IdentifyAndCountOnly must not mark cells eliminated");
    assert!(rs_count.tabs.iter().any(|t| t.id == "nonlinear_outliers" && t.title == "Outliers"));
    oracles.assert_assertion(case_id, "count_intercept", rs_count.lookup_scalar("YIntercept", Some(0)).unwrap());
    oracles.assert_assertion(case_id, "count_slope", rs_count.lookup_scalar("Slope", Some(0)).unwrap());
    oracles.assert_assertion(case_id, "count_rss", rs_count.lookup_scalar("RSS", None).unwrap());
    assert_eq!(rs_count.lookup_scalar("ROUT outliers", None), Some(1.0));

    // 2. Eliminate + emit_cleaned_data_tab: excludes outlier, emits "Cleaned data" tab & analyzable_data.
    let mut nl_elim = nl_fast("straight_line");
    nl_elim.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 };
    nl_elim.outlier_handling = OutlierHandling::Eliminate;
    nl_elim.emit_cleaned_data_tab = true;
    let rs_elim = exec_nl(&sheet, nl_elim);
    assert_eq!(rs_elim.status, ResultStatus::UpToDate);
    assert_eq!(rs_elim.eliminated_outliers.len(), 1);
    assert!(rs_elim.tabs.iter().any(|t| t.id == "cleaned_data" && t.title == "Cleaned Data"));
    let cleaned_ds = rs_elim.analyzable_data.as_ref().expect("analyzable Cleaned data sheet");
    assert!(
        matches!(&cleaned_ds.archetype, TableArchetype::Xy(cleaned_xy) if cleaned_xy.data_sets[0].cells[13][0].excluded && !cleaned_xy.data_sets[0].cells[0][0].excluded),
        "outlier row 13 must be excluded in analyzable_data"
    );

    // Secondary analysis bound directly to cleaned analyzable_data matches R clean OLS oracle.
    let rs_sec = exec_nl(cleaned_ds, nl_fast("straight_line"));
    oracles.assert_assertion(case_id, "clean_intercept", rs_sec.lookup_scalar("YIntercept", Some(0)).unwrap());
    oracles.assert_assertion(case_id, "clean_slope", rs_sec.lookup_scalar("Slope", Some(0)).unwrap());
    oracles.assert_assertion(case_id, "clean_rss", rs_sec.lookup_scalar("RSS", None).unwrap());
}

#[test]
fn d1_r18_1_rout_union_of_outliers_model_comparison_matches_r_oracle() {
    let oracles = load_oracles();
    let case_id = "rout_union_of_outliers_comparison";
    let case = oracles.case(case_id).unwrap();
    let m1 = get_builtin_model("straight_line").unwrap();
    let m2 = get_builtin_model("quadratic").unwrap();
    let xs: Vec<f64> = (0..21).map(|i| 0.5 * (i as f64)).collect();
    let noise = case.input_f64_vec(&oracles.file, "noise").unwrap();
    let mut ys: Vec<f64> = xs.iter().zip(noise).map(|(&x, e)| 2.0 + 1.5 * x + 0.18 * x * x + e).collect();
    ys[3] += 25.0;
    ys[18] -= 3.2;
    let ds = series_xy(0, "UnionCmp", &xs, &ys);

    let cfg =
        SolverConfig { method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 }, outlier_handling: OutlierHandling::Eliminate, ..cfg_fast() };
    let fit1 = fit_with(m1.as_ref(), std::slice::from_ref(&ds), &cfg);
    let fit2 = fit_with(m2.as_ref(), std::slice::from_ref(&ds), &cfg);
    let (o1, o2) = (&fit1.rout.as_ref().unwrap().outlier_indices, &fit2.rout.as_ref().unwrap().outlier_indices);
    assert_ne!(o1, o2, "expected distinct ROUT outlier sets O1={o1:?} vs O2={o2:?}");
    assert!(o2.contains(&3) && o2.contains(&18), "expected quadratic to flag both 3 and 18, got {o2:?}");

    let sync_cmp = |spec: &ModelComparisonSpec| {
        compare_models_synchronized(&SynchronizedComparisonRequest {
            primary_model: m1.as_ref(),
            primary_fit: &fit1,
            alt_model: m2.as_ref(),
            datasets: std::slice::from_ref(&ds),
            hooks: &HookContext::default(),
            config: &cfg,
            spec,
        })
        .unwrap()
    };
    let (eff1, comp_f) = sync_cmp(&ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "quadratic".to_owned() });
    assert_eq!((eff1.n_obs, comp_f.alternative_fit.n_obs, eff1.n_outliers_excluded), (19, 19, 2));
    let ModelComparisonOutcome::ExtraSumOfSquaresF(f) = &comp_f.outcome else { panic!("expected F outcome: {:?}", comp_f.outcome) };
    oracles.assert_assertion(case_id, "f_stat", f.f_stat);
    assert!(f.p_value < 1e-20, "expected p_value < 1e-20, got {}", f.p_value);

    let (_, comp_aicc) = sync_cmp(&ModelComparisonSpec::Aicc { alternative_equation_id: "quadratic".to_owned() });
    let ModelComparisonOutcome::Aicc(a) = &comp_aicc.outcome else { panic!("expected AICc outcome: {:?}", comp_aicc.outcome) };
    oracles.assert_assertion(case_id, "delta_aicc", a.delta_aicc);
}

#[test]
fn d1_r18_1_replicate_fit_mode_row_means_only_matches_r_oracle() {
    let oracles = load_oracles();
    let case_id = "replicate_fit_mode_individual_and_row_means";
    let model = get_builtin_model("michaelis_menten").unwrap();
    let ds = series_replicates(
        0,
        "MMReps",
        &[1.0, 2.0, 4.0, 8.0, 16.0, 32.0],
        &[[19.2, 21.1, 19.7], [32.5, 34.0, 33.4], [51.2, 49.0, 50.1], [66.1, 68.2, 65.8], [79.5, 81.2, 79.9], [88.0, 89.6, 88.8]],
    );
    for (mode, prefix, exp_n, exp_df) in [(ReplicateFitMode::IndividualReplicates, "indiv", 18, 16), (ReplicateFitMode::RowMeansOnly, "means", 6, 4)]
    {
        let fit = fit_with(model.as_ref(), std::slice::from_ref(&ds), &SolverConfig { replicate_fit_mode: mode, ..cfg_fast() });
        assert_eq!((fit.n_obs, fit.df), (exp_n, exp_df));
        oracles.assert_assertion(case_id, &format!("{prefix}.Vmax"), param_val(&fit, "Vmax"));
        oracles.assert_assertion(case_id, &format!("{prefix}.Km"), param_val(&fit, "Km"));
        oracles.assert_assertion(case_id, &format!("{prefix}.rss"), fit.rss);
    }
}

#[test]
fn d1_r18_1_convergence_strictness_presets() {
    let model = get_builtin_model("one_phase_decay").unwrap();
    let ds = series_xy(
        0,
        "ConvPresets",
        &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0],
        &[102.4, 71.8, 52.1, 38.9, 28.2, 23.1, 18.4, 14.2, 11.9, 10.8],
    );
    let rules = vec![rule_local_init("Y0", 150.0), rule_local_init("Plateau", 2.0), rule_local_init("K", 0.1)];
    let run_preset = |strictness| {
        let cfg = SolverConfig { parameter_rules: rules.clone(), convergence_strictness: strictness, use_simplex_warm_start: false, ..cfg_fast() };
        fit_with(model.as_ref(), std::slice::from_ref(&ds), &cfg)
    };
    let (f_quick, f_med, f_strict, f_default) = (
        run_preset(ConvergenceStrictness::Quick),
        run_preset(ConvergenceStrictness::Medium),
        run_preset(ConvergenceStrictness::Strict),
        run_preset(ConvergenceStrictness::Default),
    );
    for f in [&f_quick, &f_med, &f_strict, &f_default] {
        assert_converged(f, "preset");
    }
    assert!(f_quick.iterations <= f_strict.iterations, "Quick ({}) should take <= Strict ({}) iters", f_quick.iterations, f_strict.iterations);
    assert!((param_val(&f_strict, "K") - param_val(&f_default, "K")).abs() < 1e-6);
    assert!((param_val(&f_med, "K") - param_val(&f_default, "K")).abs() < 1e-3);
}

#[test]
fn d1_r18_1_multivar_multi_response_mv_y_columns_matches_r_oracle() {
    let mut mv = MultipleVariablesTable::new(4, 12).unwrap();
    for (c, (title, role)) in [
        ("Group", VariableRole::Categorical),
        ("X", VariableRole::Continuous),
        ("RespA", VariableRole::Continuous),
        ("RespB", VariableRole::Continuous),
    ]
    .into_iter()
    .enumerate()
    {
        mv.variables[c].title = title.to_owned();
        mv.variables[c].lock_role(role);
    }
    let x_mv = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let groups = [
        ("Control", [3.1, 4.9, 7.05, 8.95, 11.08, 12.92], [10.55, 10.95, 11.52, 11.98, 12.54, 12.96]),
        ("Treated", [5.9, 9.6, 12.95, 16.55, 19.92, 23.58], [13.75, 12.65, 11.38, 10.22, 8.96, 7.84]),
    ];
    for (g, (lbl, y1, y2)) in groups.into_iter().enumerate() {
        for i in 0..6 {
            let r = 6 * g + i;
            mv.variables[0].cells[r] = Cell::text(lbl);
            mv.variables[1].cells[r] = Cell::number(x_mv[i]);
            mv.variables[2].cells[r] = Cell::number(y1[i]);
            mv.variables[3].cells[r] = Cell::number(y2[i]);
        }
    }
    let sheet = DataSheet::new(SheetId::new("mv-multi"), "MV MultiY", TableArchetype::MultipleVariables(mv)).unwrap();
    let mut nl = nl_fast("straight_line");
    nl.mv_group_columns = vec![0];
    nl.mv_x_columns = vec![1];
    nl.mv_y_columns = vec![2, 3];
    let rs = exec_nl(&sheet, nl);
    assert_eq!(rs.status, ResultStatus::UpToDate);
    assert_eq!(rs.fitted_curves.len(), 4, "expected M=2 responses x G=2 groups = 4 curves");

    let intercepts: Vec<f64> = (0..4).map(|i| rs.lookup_scalar("YIntercept", Some(i)).unwrap()).collect();
    let slopes: Vec<f64> = (0..4).map(|i| rs.lookup_scalar("Slope", Some(i)).unwrap()).collect();
    load_oracles()
        .assert_case("multivar_multi_response_mv_y_columns", &[("intercepts", ActualValue::from(intercepts)), ("slopes", ActualValue::from(slopes))]);
}

#[test]
fn aud_03_07_09_12_23_predicted_y_jacobian_observed_sd_and_zero_optimum() {
    let m_lin = get_builtin_model("straight_line").unwrap();
    let m_quad = get_builtin_model("quadratic").unwrap();

    // AUD-03-07: independent ROUT PredictedY ImpossibleWeights isolates ZeroHit without fabricating its rout audit, while keeping Pos converged.
    let zero_hit = series_xy(1, "ZeroHit", &[-2.0, -1.0, 0.0, 1.0, 2.0, 3.0], &[-4.0, -2.0, 0.0, 2.0, 4.0, 6.0]);
    let rout_py_cfg = SolverConfig {
        method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
        outlier_handling: OutlierHandling::Eliminate,
        weighting: WeightingScheme::RelativeSquare,
        weighting_source: WeightingSource::PredictedY,
        ..cfg_fast()
    };
    let fit_imp = fit_with(
        m_lin.as_ref(),
        &[series_xy(0, "Pos", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[10.0, 12.0, 14.0, 16.0, 18.0, 20.0]), zero_hit.clone()],
        &rout_py_cfg,
    );
    assert_eq!(
        (fit_imp.status, fit_imp.datasets[0].status, fit_imp.datasets[1].status),
        (FitStatus::ImpossibleWeights, FitStatus::Converged, FitStatus::ImpossibleWeights)
    );
    assert!(
        fit_imp.rout.as_ref().is_none_or(|r| r.audit.iter().all(|a| a.data_set_index == 0)),
        "ZeroHit must not have fabricated ROUT audit entries"
    );
    let single_imp = fit_with(m_lin.as_ref(), std::slice::from_ref(&zero_hit), &rout_py_cfg);
    assert_eq!((single_imp.status, single_imp.rout.is_none(), single_imp.n_outliers_excluded), (FitStatus::ImpossibleWeights, true, 0));

    // AUD-03-09 + R30.11 (CB-284): PredictedY IRLS retains the converged -sum ln w_i = sum 2 ln|y_hat_i|
    // diagnostic while withholding Gaussian AICc, BIC, and F/AICc/LRT model comparisons.
    let oracles = load_oracles();
    let py_case = oracles.case("predicted_y_jacobian_aicc_and_lrt").unwrap();
    let xs = py_case.input_f64_vec(&oracles.file, "x").unwrap();
    let noise = py_case.input_f64_vec(&oracles.file, "noise").unwrap();
    let ys: Vec<f64> = xs.iter().zip(noise).map(|(&x, e)| 5.0 + 2.0 * x + 0.15 * x * x + e * (1.0 + 0.1 * x)).collect();
    let ds = [series_xy(0, "Curve", &xs, &ys)];
    let cfg_py = SolverConfig { weighting: WeightingScheme::RelativeSquare, weighting_source: WeightingSource::PredictedY, ..cfg_fast() };
    let (fit_lin, fit_quad) = (fit_with(m_lin.as_ref(), &ds, &cfg_py), fit_with(m_quad.as_ref(), &ds, &cfg_py));
    oracles.assert_assertion("predicted_y_jacobian_aicc_and_lrt", "neg_log_w_sum", fit_lin.predicted_y_neg_log_weight_sum.unwrap());
    assert_eq!(fit_lin.likelihood_criteria_availability, LikelihoodCriteriaAvailability::WithheldInPredictedYIrls);
    assert_eq!(fit_quad.likelihood_criteria_availability, LikelihoodCriteriaAvailability::WithheldInPredictedYIrls);
    assert_eq!((fit_lin.aic_c, fit_lin.bic, fit_quad.aic_c, fit_quad.bic), (None, None, None, None));
    assert_eq!((fit_lin.datasets[0].aic_c, fit_lin.datasets[0].bic), (None, None));
    assert_eq!(fit_lin.inference_availability, InferenceAvailability::Available);

    for cmp_spec in [
        ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "quadratic".into() },
        ModelComparisonSpec::Aicc { alternative_equation_id: "quadratic".into() },
        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: "quadratic".into() },
    ] {
        let err = compare_models(&fit_lin, m_quad.as_ref(), &ds, &HookContext::default(), &cfg_py, &cmp_spec).unwrap_err();
        assert!(
            matches!(err, FitError::InvalidParameter { name: "comparison", .. }),
            "expected Predicted-Y IRLS rejection for {cmp_spec:?}: {err:?}"
        );
        let checked_out = compare_models_checked(&fit_lin, m_quad.as_ref(), &ds, &HookContext::default(), &cfg_py, &cmp_spec).unwrap().outcome;
        assert!(
            matches!(checked_out, ModelComparisonOutcome::NotApplicableInPredictedYIrls { .. }),
            "expected NotApplicableInPredictedYIrls for {cmp_spec:?}, got {checked_out:?}"
        );
        assert_eq!(checked_out.likelihood_criteria_availability(), LikelihoodCriteriaAvailability::WithheldInPredictedYIrls);
        assert!(!checked_out.is_applicable());
    }

    // AUD-03-12: ObservedSd keeps CI bands while omitting dimensionally invalid prediction bands.
    let pts: Vec<DataPoint> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
        .iter()
        .enumerate()
        .map(|(row, &x)| DataPoint {
            row,
            sd: Some(50.0),
            n: Some(3.0),
            ..DataPoint::xy(x, 1000.0 + 200.0 * x + if row % 2 == 0 { 15.0 } else { -15.0 })
        })
        .collect();
    let mut ds_sd = series_from_pts(0, "ObsSd", pts);
    ds_sd.is_pre_summarized = true;
    ds_sd.unknowns_y.push(UnknownResponse::Single((6, 1700.0)));
    let fit_sd = fit_with(
        m_lin.as_ref(),
        &[ds_sd],
        &SolverConfig {
            weighting: WeightingScheme::ObservedSd,
            compute_bands: true,
            compute_prediction_bands: true,
            interpolate_unknowns: true,
            ..cfg_fast()
        },
    );
    let ov = fit_sd.datasets[0].curve_overlay.as_ref().unwrap();
    assert!(ov.points.iter().any(|p| p.ci_lower.is_some() && p.ci_upper.is_some()));
    assert!(ov.points.iter().all(|p| p.pred_lower.is_none() && p.pred_upper.is_none()));
    assert_eq!((fit_sd.interpolated_x[0].pred_lower, fit_sd.interpolated_x[0].pred_upper), (CiBound::Open, CiBound::Open));

    // AUD-03-23: IRLS converges when optimal YIntercept == 0.0 under PredictedY RelativeSquare & RobustCauchy.
    let xs_z = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let ds_z = [series_xy(0, "ZeroInt", &xs_z, &xs_z.map(|x| 2.0 * x))];
    for (method, weighting, source) in [
        (FitMethod::LeastSquares, WeightingScheme::RelativeSquare, WeightingSource::PredictedY),
        (FitMethod::RobustCauchy, WeightingScheme::None, WeightingSource::ObservedY),
    ] {
        let fit = fit_with(m_lin.as_ref(), &ds_z, &SolverConfig { method, weighting, weighting_source: source, ..cfg_fast() });
        assert_converged(&fit, "zero-optimum IRLS");
        assert_approx_eq(param_val(&fit, "YIntercept"), 0.0, 1e-6, 1e-6, "YIntercept");
        assert_approx_eq(param_val(&fit, "Slope"), 2.0, 1e-6, 1e-6, "Slope");
    }
}

#[test]
fn aud_03_21_24_35_rout_row_means_union_and_shared_robust_rsdr() {
    let (m_lin, m_quad) = (get_builtin_model("straight_line").unwrap(), get_builtin_model("quadratic").unwrap());

    // AUD-03-21: ROUT RowMeansOnly rejects pre-summarized and eliminates/excludes all 3 replicate subcols on outlier row.
    let mut pre = series_xy(0, "Pre", &[1.0, 2.0, 3.0, 4.0, 5.0], &[2.0, 4.0, 6.0, 8.0, 10.0]);
    pre.is_pre_summarized = true;
    assert!(matches!(
        fit_nonlinear(
            m_lin.as_ref(),
            &[pre],
            &HookContext::default(),
            &SolverConfig {
                method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
                outlier_handling: OutlierHandling::Eliminate,
                replicate_fit_mode: ReplicateFitMode::RowMeansOnly,
                ..cfg_fast()
            },
        ),
        Err(FitError::RequiresRawReplicates { .. })
    ));
    let xs8 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let reps: [[f64; 3]; 8] = std::array::from_fn(|r| {
        let base = if r == 4 { 500.0 } else { 2.0 * xs8[r] + 1.0 };
        [base - 0.05, base, base + 0.05]
    });
    let mut nl_r = nl_fast("straight_line");
    nl_r.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 };
    nl_r.outlier_handling = OutlierHandling::Eliminate;
    nl_r.replicate_fit_mode = ReplicateFitMode::RowMeansOnly;
    nl_r.emit_cleaned_data_tab = true;
    let res_r = exec_nl(&xy_sheet_replicates("xy-rep-rout", "RepRout", &xs8, &[("Rep", &reps)]), nl_r);
    assert_eq!(res_r.status, ResultStatus::UpToDate);
    assert_eq!(res_r.eliminated_outliers.iter().filter(|c| c.row == 4 && c.col == 0).map(|c| c.subcol).collect::<Vec<_>>(), vec![0, 1, 2]);
    let Some(DataSheet { archetype: TableArchetype::Xy(clean_xy), .. }) = &res_r.analyzable_data else { panic!("expected cleaned XY") };
    assert!((0..3).all(|s| clean_xy.data_sets[0].cells[4][s].excluded));

    // AUD-03-24: IdentifyAndCountOnly permits compare_models; Eliminate via compare_models_question synchronizes O_1 U O_2.
    let xs11 = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let mut ys11: Vec<f64> = xs11.iter().map(|&x| 1.0 + 0.5 * x + 0.4 * x * x).collect();
    ys11[5] += 80.0;
    let ds11 = [series_xy(0, "Q", &xs11, &ys11)];
    let cfg_id = SolverConfig {
        method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
        outlier_handling: OutlierHandling::IdentifyAndCountOnly,
        ..cfg_fast()
    };
    let primary_id = fit_with(m_lin.as_ref(), &ds11, &cfg_id);
    assert_eq!(primary_id.n_outliers_excluded, 0);
    let (_, out_id) = compare_models(
        &primary_id,
        m_quad.as_ref(),
        &ds11,
        &HookContext::default(),
        &cfg_id,
        &ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "quadratic".into() },
    )
    .unwrap();
    assert!(matches!(out_id, ModelComparisonOutcome::ExtraSumOfSquaresF(_)));
    let cfg_el =
        SolverConfig { method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 }, outlier_handling: OutlierHandling::Eliminate, ..cfg_fast() };
    let primary_el = fit_with(m_lin.as_ref(), &ds11, &cfg_el);
    let q_res = compare_models_question(&ModelComparisonQuestionRequest {
        primary_model: m_lin.as_ref(),
        primary_fit: &primary_el,
        datasets: &ds11,
        hooks: &HookContext::default(),
        config: &cfg_el,
        method: ModelComparisonMethod::ExtraSumOfSquaresF,
        question: &ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: "quadratic".into() },
        prefer_well_defined_fit: false,
        flag_rules: None,
    })
    .unwrap();
    assert_eq!((q_res.model_a_fit.n_obs, q_res.model_a_fit.n_outliers_excluded), (q_res.model_b_fit.n_obs, q_res.model_b_fit.n_outliers_excluded));

    // AUD-03-35: shared global RobustCauchy apportions k_eff_d in ds_rsdr and retains Cauchy weight under PredictedY.
    let xs5 = [1.0, 2.0, 3.0, 4.0, 5.0];
    let ds4: Vec<DatasetSeries> = (0..4)
        .map(|d| {
            series_xy(
                d,
                &format!("D{d}"),
                &xs5,
                &xs5.iter().enumerate().map(|(i, &x)| 2.0 * x + 5.0 + if i == 2 { 0.5 } else { 0.1 * ((i + d) as f64 - 2.0) }).collect::<Vec<_>>(),
            )
        })
        .collect();
    let fit_sh = fit_with(
        m_lin.as_ref(),
        &ds4,
        &SolverConfig { method: FitMethod::RobustCauchy, parameter_rules: vec![rule_shared("Slope"), rule_shared("YIntercept")], ..cfg_fast() },
    );
    let got_ds_rsdr: Vec<f64> = fit_sh.datasets.iter().map(|d| d.rsdr.unwrap()).collect();
    load_oracles().assert_assertion("shared_robust_apportioned_ds_rsdr", "ds_rsdr", ActualValue::from(got_ds_rsdr));
    let mut ys_out = [3.0, 5.0, 7.0, 9.0, 11.0, 13.0, 15.0, 17.0];
    ys_out[7] = 200.0;
    let fit_py = fit_with(
        m_lin.as_ref(),
        &[series_xy(0, "Out", &xs8, &ys_out)],
        &SolverConfig {
            method: FitMethod::RobustCauchy,
            weighting: WeightingScheme::Relative,
            weighting_source: WeightingSource::PredictedY,
            ..cfg_fast()
        },
    );
    let base_w = fit_py.datasets[0].residuals[7].abs() / fit_py.datasets[0].y_hat[7].abs().sqrt();
    assert!(fit_py.datasets[0].weighted_residuals[7].abs() < base_w * 0.5, "Cauchy weight must downweight outlier");
}

#[test]
fn independent_multi_dataset_branch_indices_predicted_y_comparison_and_gof_parity() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, NonlinearFitSpec, ResultCell};
    use curvebook_fit::{HorizontalLineClassification, compare_nonlinear_analysis_vs_horizontal_line};

    // FT-1: Independent multi-dataset fit of `operational_model_agonist` preserves ordinal dataset
    // index so dataset 1 fits the partial-agonist Black-Leff branch (LogKA/LogTau) instead of
    // dataset 0's Hill branch, and never overwrites dataset 0's covariance matrix slot [0][0].
    let op_model = get_builtin_model("operational_model_agonist").unwrap();
    let xs_op = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0];
    let ys_full: Vec<f64> = xs_op
        .iter()
        .enumerate()
        .map(|(i, &x)| op_model.eval(&[x], &[0.0, 100.0, -7.0, -6.0, 0.5, 1.0], 0).unwrap() + if i % 2 == 0 { 0.05 } else { -0.05 })
        .collect();
    let ys_part: Vec<f64> = xs_op
        .iter()
        .enumerate()
        .map(|(i, &x)| op_model.eval(&[x], &[0.0, 100.0, -7.0, -6.0, 0.3, 1.0], 1).unwrap() + if i % 2 == 0 { 0.05 } else { -0.05 })
        .collect();
    let op_cfg = SolverConfig {
        parameter_rules: vec![common::rule_const("Basal", 0.0), common::rule_const("EffectMax", 100.0), common::rule_const("n", 1.0)],
        ..cfg_fast()
    };
    let op_fit = fit_with(op_model.as_ref(), &[series_xy(0, "Full", &xs_op, &ys_full), series_xy(1, "Partial", &xs_op, &ys_part)], &op_cfg);
    assert_converged(&op_fit, "operational independent");
    let p_logec50 = op_fit.parameters.iter().find(|p| p.name == "LogEC50" && p.dataset_index == Some(0)).expect("DS0 LogEC50");
    let p_logka = op_fit.parameters.iter().find(|p| p.name == "LogKA" && p.dataset_index == Some(1)).expect("DS1 LogKA");
    let p_logtau = op_fit.parameters.iter().find(|p| p.name == "LogTau" && p.dataset_index == Some(1)).expect("DS1 LogTau");
    assert!((p_logec50.estimate - (-7.0)).abs() < 1e-3, "DS0 LogEC50 = {}", p_logec50.estimate);
    assert!((p_logka.estimate - (-6.0)).abs() < 1e-2, "DS1 LogKA = {}", p_logka.estimate);
    assert!((p_logtau.estimate - 0.3).abs() < 1e-2, "DS1 LogTau = {}", p_logtau.estimate);
    let cov00 = op_fit.covariance.covariance_matrix[0][0];
    assert_approx_eq(cov00, p_logec50.se * p_logec50.se, 1e-10, 1e-6, "DS0 cov[0][0] not overwritten");

    // FT-4 + R30.11 (CB-284): Fixed-weight PredictedY IRLS withholds ExtraSumOfSquaresF, AICc,
    // LikelihoodRatioTest, and horizontal-line likelihood comparisons with typed diagnostics.
    let m_lin = get_builtin_model("straight_line").unwrap();
    let m_quad = get_builtin_model("quadratic").unwrap();
    let xs_py = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let ys_py = [0.01, 0.01, 0.01, 10.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0];
    let ds_py = [series_xy(0, "Het", &xs_py, &ys_py)];
    let cfg_py = SolverConfig { weighting: WeightingScheme::RelativeSquare, weighting_source: WeightingSource::PredictedY, ..cfg_fast() };
    let fit_py = fit_with(m_lin.as_ref(), &ds_py, &cfg_py);
    for (spec_cmp, method_cmp) in [
        (ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "quadratic".into() }, ModelComparisonMethod::ExtraSumOfSquaresF),
        (ModelComparisonSpec::Aicc { alternative_equation_id: "quadratic".into() }, ModelComparisonMethod::Aicc),
        (ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: "quadratic".into() }, ModelComparisonMethod::LikelihoodRatioTest),
    ] {
        let err = compare_models(&fit_py, m_quad.as_ref(), &ds_py, &HookContext::default(), &cfg_py, &spec_cmp).unwrap_err();
        assert!(matches!(err, FitError::InvalidParameter { .. }), "expected PredictedY IRLS rejection for {spec_cmp:?}, got {err:?}");
        let out = compare_models_question(&ModelComparisonQuestionRequest {
            primary_model: m_lin.as_ref(),
            primary_fit: &fit_py,
            datasets: &ds_py,
            hooks: &HookContext::default(),
            config: &cfg_py,
            method: method_cmp,
            question: &ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: "quadratic".into() },
            prefer_well_defined_fit: false,
            flag_rules: None,
        })
        .unwrap()
        .outcome;
        assert!(
            matches!(out, ModelComparisonOutcome::NotApplicableInPredictedYIrls { .. }),
            "expected NotApplicableInPredictedYIrls for {method_cmp:?}, got {out:?}"
        );
    }

    let sheet_py = xy_sheet_single("xy-py-horiz", "PredY Horiz", "Het", &xs_py, &ys_py);
    let mut nl_py = nl_fast("straight_line");
    nl_py.weighting = WeightingScheme::RelativeSquare;
    nl_py.weighting_source = WeightingSource::PredictedY;
    let spec_py = AnalysisSpec::new("fit-py-horiz", "xy-py-horiz", AnalysisKind::NonlinearRegression(Box::new(nl_py))).unwrap();
    let report_py = compare_nonlinear_analysis_vs_horizontal_line(&spec_py, &sheet_py, &HookContext::default()).unwrap();
    let d_py = &report_py.per_dataset[0];
    assert_eq!(d_py.classification, HorizontalLineClassification::NotApplicableInPredictedYIrls, "{d_py:?}");
    assert!(d_py.p_value.is_none() && d_py.delta_aicc.is_none(), "PredictedY horizontal-line criteria must be withheld: {d_py:?}");
    assert!(d_py.summary.contains("Predicted-Y IRLS") && report_py.overall_summary.contains("Predicted-Y IRLS"), "{report_py:?}");

    // FT-12 & FT-20: Independent multi-dataset GOF emits extra weighted/adjusted/RMSE and Poisson GOF rows,
    // and single/shared Poisson fits populate `ds.poisson_ll`.
    let xs_cnt = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
    let ys_c1 = [10.0, 14.0, 20.0, 28.0, 39.0, 54.0];
    let ys_c2 = [8.0, 11.0, 15.0, 21.0, 30.0, 41.0];
    let sheet_pois = common::xy_sheet("xy-pois-indep", "Poisson Indep", &xs_cnt, &[("A", &ys_c1), ("B", &ys_c2)]);
    let mut nl_pois = NonlinearFitSpec::new("exponential_growth");
    nl_pois.method = FitMethod::PoissonDeviance;
    nl_pois.emit_extra_gof = true;
    nl_pois.profile_likelihood_ci = false;
    let rs_pois = exec_nl(&sheet_pois, nl_pois);
    assert_eq!(rs_pois.status, ResultStatus::UpToDate);
    let oracles = load_oracles();
    let gof_case_id = "poisson_and_weighted_extra_gof";
    let gof_pois = common::find_tab(&rs_pois, "nonlinear_gof");
    for label in [
        "Adjusted R squared",
        "RMSE",
        "Poisson NLL",
        "Poisson Null Deviance",
        "Poisson Deviance Pseudo-R squared",
        "Poisson Pearson Chi-square",
        "Poisson Dispersion (phi)",
    ] {
        let row = common::tab_row(&rs_pois, "nonlinear_gof", label);
        let ResultCell::Number { value: v0, .. } = row[0] else { panic!("missing {label} DS0: {row:?}") };
        let ResultCell::Number { value: v1, .. } = row[1] else { panic!("missing {label} DS1: {row:?}") };
        oracles.assert_assertion(gof_case_id, &format!("pois.{label}"), vec![v0, v1]);
    }
    assert!(gof_pois.row_labels.iter().any(|r| r == "Poisson NLL"));

    // Weighted independent multi-dataset extra GOF rows (`emit_extra_gof = true`) vs R `stats::nls(..., weights = 1/y^2)`.
    let mut nl_w = NonlinearFitSpec::new("exponential_growth");
    nl_w.weighting = WeightingScheme::RelativeSquare;
    nl_w.emit_extra_gof = true;
    nl_w.profile_likelihood_ci = false;
    let rs_w = exec_nl(&sheet_pois, nl_w);
    for label in ["Weighted R squared", "Weighted Adjusted R squared", "Weighted RMSE", "Weighted Sy.x"] {
        let row = common::tab_row(&rs_w, "nonlinear_gof", label);
        let ResultCell::Number { value: v0, .. } = row[0] else { panic!("missing {label} DS0: {row:?}") };
        let ResultCell::Number { value: v1, .. } = row[1] else { panic!("missing {label} DS1: {row:?}") };
        oracles.assert_assertion(gof_case_id, &format!("wls.{label}"), vec![v0, v1]);
    }

    // FT-20: Single-dataset Poisson fit populates `datasets[0].poisson_ll` and `datasets[0].poisson_gof`.
    let m_eg = get_builtin_model("exponential_growth").unwrap();
    let pois_single =
        fit_with(m_eg.as_ref(), &[series_xy(0, "Counts", &xs_cnt, &ys_c1)], &SolverConfig { method: FitMethod::PoissonDeviance, ..cfg_fast() });
    assert!(pois_single.datasets[0].poisson_ll.is_some_and(f64::is_finite), "FT-20: single-dataset poisson_ll must be populated");
    assert!(pois_single.datasets[0].poisson_gof.is_some(), "FT-12: single-dataset poisson_gof must be populated");
}

#[test]
fn t1b2_predicted_y_extra_ss_f_omits_comparison_with_diagnostic() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, ChecklistStatus, ModelComparisonMethod, ResultCell, ResultTabKind};

    let xs_py = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let ys_py = [0.01, 0.01, 0.01, 10.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0];
    let sheet_py = xy_sheet_single("xy-py-cmp", "PredY Comparison", "Het", &xs_py, &ys_py);

    // R30.11 (CB-284 Option B): Under fixed-weight PredictedY IRLS, Extra-SS F (implicit or explicit),
    // AICc, and LikelihoodRatioTest must NOT fail `execute_analysis`. Instead, preserve the primary fit,
    // withhold AICc/BIC in `nonlinear_gof`, emit a `"Not applicable"` `ModelComparison` tab with zero
    // numeric test/p-value cells, and record both Goodness-of-Fit and Model-comparison checklist diagnostics.
    for (comp_method_opt, expected_tab_id) in [
        (None, "model_comparison_f"),
        (Some(ModelComparisonMethod::ExtraSumOfSquaresF), "model_comparison_f"),
        (Some(ModelComparisonMethod::Aicc), "model_comparison_aicc"),
        (Some(ModelComparisonMethod::LikelihoodRatioTest), "model_comparison_lrt"),
    ] {
        let mut nl_py_cmp = nl_fast("straight_line");
        nl_py_cmp.weighting = WeightingScheme::RelativeSquare;
        nl_py_cmp.weighting_source = WeightingSource::PredictedY;
        nl_py_cmp.comparison_method = comp_method_opt;
        nl_py_cmp.comparison_question =
            Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("Slope"), theoretical_value: 0.0 });
        let spec_py_cmp = AnalysisSpec::new("fit-py-cmp", "xy-py-cmp", AnalysisKind::NonlinearRegression(Box::new(nl_py_cmp))).unwrap();
        let rs_py_cmp = curvebook_fit::execute_analysis(&spec_py_cmp, &sheet_py, &HookContext::default())
            .expect("R30.11: withheld comparison under PredictedY IRLS must not fail the whole fit");
        assert_eq!(rs_py_cmp.status, ResultStatus::UpToDate);
        assert!(!rs_py_cmp.fitted_curves.is_empty(), "primary fitted curve must still be emitted");
        assert!(rs_py_cmp.tabs.iter().any(|t| t.id == "nonlinear_parameters"), "primary parameters tab must still be emitted");

        let gof = common::find_tab(&rs_py_cmp, "nonlinear_gof");
        for label in ["AICc", "BIC"] {
            let row = common::tab_row(&rs_py_cmp, "nonlinear_gof", label);
            assert!(
                matches!(&row[0], ResultCell::Text(s) if s.contains("Withheld (Predicted-Y IRLS)")),
                "expected withheld {label} cell under Predicted-Y IRLS, got {row:?}"
            );
        }
        assert!(
            gof.footnotes.iter().any(|f| f.contains("Predicted-Y IRLS") && f.contains("withheld")),
            "expected truthful Predicted-Y IRLS footnote on nonlinear_gof: {:?}",
            gof.footnotes
        );

        let cmp_tab = rs_py_cmp
            .tabs
            .iter()
            .find(|t| t.id == expected_tab_id && t.kind == ResultTabKind::ModelComparison)
            .expect("expected Not-applicable ModelComparison tab");
        assert!(
            cmp_tab.rows.iter().flatten().all(|c| !matches!(c, ResultCell::Number { .. } | ResultCell::PValue { .. })),
            "withheld ModelComparison tab must not contain numeric test statistics or p-values: {:?}",
            cmp_tab.rows
        );
        assert!(
            cmp_tab.rows.iter().flatten().any(|c| matches!(c, ResultCell::Text(s) if s.contains("WithheldInPredictedYIrls"))),
            "expected typed WithheldInPredictedYIrls availability cell: {:?}",
            cmp_tab.rows
        );

        let gof_item = rs_py_cmp
            .checklist
            .iter()
            .find(|c| c.assumption.starts_with("Goodness of Fit"))
            .expect("expected Goodness of Fit Predicted-Y IRLS checklist diagnostic");
        assert_eq!(gof_item.status, ChecklistStatus::Info);
        assert_eq!(gof_item.diagnostic_metric.as_deref(), Some("WithheldInPredictedYIrls"));

        let cmp_item = rs_py_cmp.checklist.iter().find(|c| c.assumption == "Model comparison").expect("expected Model comparison diagnostic");
        assert_eq!(cmp_item.status, ChecklistStatus::Violated);
        assert_eq!(cmp_item.diagnostic_metric.as_deref(), Some("NotApplicableInPredictedYIrls"));
        assert!(cmp_item.explanation.contains("Predicted-Y IRLS"), "unexpected checklist explanation: {}", cmp_item.explanation);
    }

    // Switching to ObservedY weighting restores numeric AICc, BIC, and LRT comparison output.
    let mut nl_obs_lrt = nl_fast("straight_line");
    nl_obs_lrt.weighting = WeightingScheme::RelativeSquare;
    nl_obs_lrt.weighting_source = WeightingSource::ObservedY;
    nl_obs_lrt.comparison_method = Some(ModelComparisonMethod::LikelihoodRatioTest);
    nl_obs_lrt.comparison_question =
        Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("Slope"), theoretical_value: 0.0 });
    let spec_obs_lrt = AnalysisSpec::new("fit-obs-lrt", "xy-py-cmp", AnalysisKind::NonlinearRegression(Box::new(nl_obs_lrt))).unwrap();
    let rs_obs_lrt = curvebook_fit::execute_analysis(&spec_obs_lrt, &sheet_py, &HookContext::default()).expect("LRT under ObservedY");
    assert!(matches!(common::tab_row(&rs_obs_lrt, "nonlinear_gof", "AICc")[0], ResultCell::Number { value, .. } if value.is_finite()));
    let obs_cmp_tab = common::find_tab(&rs_obs_lrt, "model_comparison_lrt");
    assert!(obs_cmp_tab.rows.iter().flatten().any(|c| matches!(c, ResultCell::PValue { .. })));
}

fn straight_line_predicted_y_q_mle(xs: &[f64], ys: &[f64], a: f64, b: f64) -> f64 {
    let n = xs.len() as f64;
    let mut ssw = 0.0;
    let mut neg_log_w = 0.0;
    for (&x, &y) in xs.iter().zip(ys) {
        let yh = a + b * x;
        if !yh.is_finite() || yh <= 0.0 {
            return f64::INFINITY;
        }
        let r = (y - yh) / yh;
        ssw += r * r;
        neg_log_w += 2.0 * yh.ln();
    }
    n * (ssw / n).ln() + neg_log_w
}

fn minimize_straight_line_predicted_y_q_mle(xs: &[f64], ys: &[f64], init_a: f64, init_b: f64) -> (f64, f64, f64) {
    let n = xs.len() as f64;
    let grad = |p0: f64, p1: f64| -> [f64; 2] {
        let ssw: f64 = xs
            .iter()
            .zip(ys)
            .map(|(&x, &y)| {
                let yh = p0 + p1 * x;
                let r = (y - yh) / yh;
                r * r
            })
            .sum();
        let (mut g0, mut g1) = (0.0, 0.0);
        for (&x, &y) in xs.iter().zip(ys) {
            let yh = p0 + p1 * x;
            let dq_dyh = (n / ssw) * (-2.0 * y * (y - yh) / (yh * yh * yh)) + 2.0 / yh;
            g0 += dq_dyh;
            g1 += dq_dyh * x;
        }
        [g0, g1]
    };
    let mut mle_a = init_a;
    let mut mle_b = init_b;
    let h = 1e-6;
    for _ in 0..200 {
        let g = grad(mle_a, mle_b);
        if g[0].abs().max(g[1].abs()) < 1e-12 {
            break;
        }
        let (gp0, gm0) = (grad(mle_a + h, mle_b), grad(mle_a - h, mle_b));
        let (gp1, gm1) = (grad(mle_a, mle_b + h), grad(mle_a, mle_b - h));
        let h00 = (gp0[0] - gm0[0]) / (2.0 * h);
        let h01 = 0.5 * ((gp0[1] - gm0[1]) + (gp1[0] - gm1[0])) / (2.0 * h);
        let h11 = (gp1[1] - gm1[1]) / (2.0 * h);
        let det = h00 * h11 - h01 * h01;
        let da = -(h11 * g[0] - h01 * g[1]) / det;
        let db = -(-h01 * g[0] + h00 * g[1]) / det;
        let q0 = straight_line_predicted_y_q_mle(xs, ys, mle_a, mle_b);
        let mut alpha = 1.0;
        while alpha > 1e-10 && straight_line_predicted_y_q_mle(xs, ys, mle_a + alpha * da, mle_b + alpha * db) > q0 {
            alpha *= 0.5;
        }
        mle_a += alpha * da;
        mle_b += alpha * db;
    }
    (mle_a, mle_b, straight_line_predicted_y_q_mle(xs, ys, mle_a, mle_b))
}

#[test]
fn d1_r30_11_predicted_y_irls_strict_mle_gap_and_consistent_withholding() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, ResultCell};
    use curvebook_fit::{HorizontalLineClassification, compare_nonlinear_analysis_vs_horizontal_line};

    // 1. Independent D1 oracle: synthetic heteroscedastic straight line under 1/Y_hat^2 weighting.
    //    Prove both:
    //    (a) CurveBook fixed-weight IRLS reproduces the Carroll & Ruppert (1988) GLS fixed point
    //        and asymptotic GLS SEs from R 4.6.1, and
    //    (b) Direct minimization of the exact heteroscedastic Gaussian objective Q_MLE(a, b) =
    //        n * ln(SS_w / n) + 2 * sum ln|y_hat_i| achieves strictly Q_MLE(theta_MLE) < Q_MLE(theta_IRLS)
    //        matching R 4.6.1 `stats::optim(BFGS)` / `stats::nlminb`.
    let oracles = load_oracles();
    let case_id = "predicted_y_straight_line_mle_vs_irls";
    let case = oracles.case(case_id).unwrap();
    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
    let n = xs.len() as f64;

    let m_lin = get_builtin_model("straight_line").unwrap();
    let ds_sl = [series_xy(0, "HetLine", &xs, &ys)];
    let ols_fit = fit_with(m_lin.as_ref(), &ds_sl, &cfg_fast());
    let (mle_a, mle_b, q_at_mle) =
        minimize_straight_line_predicted_y_q_mle(&xs, &ys, param_val(&ols_fit, "YIntercept"), param_val(&ols_fit, "Slope"));

    let cfg_py = SolverConfig { weighting: WeightingScheme::RelativeSquare, weighting_source: WeightingSource::PredictedY, ..cfg_fast() };
    let fit_irls = fit_with(m_lin.as_ref(), &ds_sl, &cfg_py);
    assert_converged(&fit_irls, "straight-line Predicted-Y IRLS");

    let p_int = find_param(&fit_irls, "YIntercept");
    let p_slp = find_param(&fit_irls, "Slope");
    let neg_log_w_irls = fit_irls.predicted_y_neg_log_weight_sum.expect("IRLS diagnostic neg_log_w_sum");
    let q_at_irls = n * (fit_irls.weighted_ss / n).ln() + neg_log_w_irls;
    let q_gap = q_at_irls - q_at_mle;

    oracles.assert_case(
        case_id,
        &[
            ("mle_intercept", ActualValue::from(mle_a)),
            ("mle_slope", ActualValue::from(mle_b)),
            ("q_mle_at_mle", ActualValue::from(q_at_mle)),
            ("irls_intercept", ActualValue::from(p_int.estimate)),
            ("irls_slope", ActualValue::from(p_slp.estimate)),
            ("irls_weighted_ss", ActualValue::from(fit_irls.weighted_ss)),
            ("irls_neg_log_w_sum", ActualValue::from(neg_log_w_irls)),
            ("q_mle_at_irls", ActualValue::from(q_at_irls)),
            ("q_gap", ActualValue::from(q_gap)),
            ("irls_intercept_se", ActualValue::from(p_int.se)),
            ("irls_slope_se", ActualValue::from(p_slp.se)),
        ],
    );

    // Strict likelihood gap proves fixed-weight IRLS does not minimize Q_MLE:
    assert!(q_at_mle < q_at_irls && q_gap > 0.05, "expected strict Q_MLE(MLE) < Q_MLE(IRLS), got {q_at_mle} vs {q_at_irls}");
    assert!((p_int.estimate - mle_a).abs() > 0.1 && (p_slp.estimate - mle_b).abs() > 0.04, "IRLS and MLE parameters must differ strictly");

    // GLS point estimates & SEs/CIs remain available while Gaussian AICc/BIC are withheld:
    assert_eq!(fit_irls.inference_availability, InferenceAvailability::Available);
    assert!(p_int.se.is_finite() && p_int.se > 0.0 && p_slp.se.is_finite() && p_slp.se > 0.0);
    assert_eq!(fit_irls.likelihood_criteria_availability, LikelihoodCriteriaAvailability::WithheldInPredictedYIrls);
    assert_eq!(fit_irls.datasets[0].likelihood_criteria_availability, LikelihoodCriteriaAvailability::WithheldInPredictedYIrls);
    assert_eq!((fit_irls.aic_c, fit_irls.bic, fit_irls.datasets[0].aic_c, fit_irls.datasets[0].bic), (None, None, None, None));

    // 2. Consistent withholding across schemes (1/Y^2, 1/|Y|, 1/|Y|^1.5), ROUT + PredictedY,
    //    independent multi-dataset, and shared-parameter global fits.
    let ys_b: Vec<f64> = ys.iter().map(|&v| v * 1.15 + 0.4).collect();
    let ds_two = [series_xy(0, "A", &xs, &ys), series_xy(1, "B", &xs, &ys_b)];
    for scheme in [WeightingScheme::RelativeSquare, WeightingScheme::Relative, WeightingScheme::GeneralPowerY(1.5)] {
        let cfg_indep = SolverConfig { weighting: scheme, weighting_source: WeightingSource::PredictedY, ..cfg_fast() };
        let f_indep = fit_with(m_lin.as_ref(), &ds_two, &cfg_indep);
        assert_converged(&f_indep, &format!("indep {scheme:?}"));
        assert_eq!(f_indep.likelihood_criteria_availability, LikelihoodCriteriaAvailability::WithheldInPredictedYIrls);
        assert_eq!((f_indep.aic_c, f_indep.bic), (None, None));
        assert!(f_indep.datasets.iter().all(|d| d.aic_c.is_none()
            && d.bic.is_none()
            && d.likelihood_criteria_availability == LikelihoodCriteriaAvailability::WithheldInPredictedYIrls));

        let cfg_shared = SolverConfig { parameter_rules: vec![rule_shared("Slope")], ..cfg_indep };
        let f_shared = fit_with(m_lin.as_ref(), &ds_two, &cfg_shared);
        assert_converged(&f_shared, &format!("shared {scheme:?}"));
        assert_eq!(f_shared.likelihood_criteria_availability, LikelihoodCriteriaAvailability::WithheldInPredictedYIrls);
        assert_eq!((f_shared.aic_c, f_shared.bic), (None, None));
    }

    let cfg_rout_py = SolverConfig {
        method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
        outlier_handling: OutlierHandling::Eliminate,
        weighting: WeightingScheme::RelativeSquare,
        weighting_source: WeightingSource::PredictedY,
        ..cfg_fast()
    };
    let f_rout_py = fit_with(m_lin.as_ref(), &ds_sl, &cfg_rout_py);
    assert_converged(&f_rout_py, "ROUT + PredictedY");
    assert_eq!(f_rout_py.likelihood_criteria_availability, LikelihoodCriteriaAvailability::WithheldInPredictedYIrls);
    assert_eq!((f_rout_py.aic_c, f_rout_py.bic), (None, None));

    // Independent multi-dataset result sheet renders "Withheld (Predicted-Y IRLS)" for every dataset column.
    let sheet_two = common::xy_sheet("xy-two-py", "Two PredY", &xs, &[("A", &ys), ("B", &ys_b)]);
    let mut nl_two = nl_fast("straight_line");
    nl_two.weighting = WeightingScheme::RelativeSquare;
    nl_two.weighting_source = WeightingSource::PredictedY;
    let rs_two = exec_nl(&sheet_two, nl_two);
    for label in ["AICc", "BIC"] {
        let row = common::tab_row(&rs_two, "nonlinear_gof", label);
        assert_eq!(row.len(), 2);
        assert!(row.iter().all(|c| matches!(c, ResultCell::Text(s) if s.contains("Withheld (Predicted-Y IRLS)"))));
    }

    // 3. Controls: RobustCauchy retains NotApplicableInRobustMode priority; ObservedY and PoissonDeviance
    //    retain LikelihoodCriteriaAvailability::Available and numeric AICc/BIC/comparisons.
    let cfg_rob_py = SolverConfig {
        method: FitMethod::RobustCauchy,
        weighting: WeightingScheme::RelativeSquare,
        weighting_source: WeightingSource::PredictedY,
        ..cfg_fast()
    };
    let f_rob_py = fit_with(m_lin.as_ref(), &ds_sl, &cfg_rob_py);
    assert_eq!(f_rob_py.likelihood_criteria_availability, LikelihoodCriteriaAvailability::NotApplicableInRobustMode);
    let m_quad = get_builtin_model("quadratic").unwrap();
    let rob_out = compare_models_checked(
        &f_rob_py,
        m_quad.as_ref(),
        &ds_sl,
        &HookContext::default(),
        &cfg_rob_py,
        &ModelComparisonSpec::Aicc { alternative_equation_id: "quadratic".into() },
    )
    .unwrap()
    .outcome;
    assert!(matches!(rob_out, ModelComparisonOutcome::NotApplicableInRobustMode { .. }));

    let cfg_obs = SolverConfig { weighting: WeightingScheme::RelativeSquare, weighting_source: WeightingSource::ObservedY, ..cfg_fast() };
    let f_obs = fit_with(m_lin.as_ref(), &ds_sl, &cfg_obs);
    assert_eq!(f_obs.likelihood_criteria_availability, LikelihoodCriteriaAvailability::Available);
    assert!(f_obs.aic_c.is_some_and(f64::is_finite) && f_obs.bic.is_some_and(f64::is_finite));

    let sheet_sl = xy_sheet_single("xy-sl-obs", "ObsY", "HetLine", &xs, &ys);
    let mut nl_obs = nl_fast("straight_line");
    nl_obs.weighting = WeightingScheme::RelativeSquare;
    nl_obs.weighting_source = WeightingSource::ObservedY;
    let spec_obs = AnalysisSpec::new("fit-sl-obs", "xy-sl-obs", AnalysisKind::NonlinearRegression(Box::new(nl_obs))).unwrap();
    let horiz_obs = compare_nonlinear_analysis_vs_horizontal_line(&spec_obs, &sheet_sl, &HookContext::default()).unwrap();
    assert_ne!(horiz_obs.per_dataset[0].classification, HorizontalLineClassification::NotApplicableInPredictedYIrls);
    assert!(horiz_obs.per_dataset[0].p_value.is_some() && horiz_obs.per_dataset[0].delta_aicc.is_some());

    let m_eg = get_builtin_model("exponential_growth").unwrap();
    let ds_cnt = [series_xy(0, "Counts", &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0], &[10.0, 14.0, 20.0, 28.0, 39.0, 54.0])];
    let f_pois = fit_with(
        m_eg.as_ref(),
        &ds_cnt,
        &SolverConfig {
            method: FitMethod::PoissonDeviance,
            weighting: WeightingScheme::None,
            weighting_source: WeightingSource::PredictedY,
            ..cfg_fast()
        },
    );
    assert_eq!(f_pois.likelihood_criteria_availability, LikelihoodCriteriaAvailability::Available);
    assert!(f_pois.aic_c.is_some_and(f64::is_finite) && f_pois.bic.is_some_and(f64::is_finite));
}
