//! Model comparison, identifiability, profile-likelihood CIs, robust Cauchy suppression, unstable-fit masking, and dataset display labels.

use crate::common::{
    cell_num, cfg_rules, dsl_compile, exec_nl, find_param, find_tab, fit_default, fit_with, nl_fast, param_val, rule_const, rule_local_init,
    rule_shared, rule_shared_bounds, rule_shared_init, series_replicates, series_xy, tab_row, unit_cov_1d, unwrap_finite_ci, xy_sheet,
    xy_sheet_replicates, xy_sheet_single,
};
use curvebook_doc::{
    Cell, ChecklistStatus, CiBound, ConfidenceLevel, DataSheet, ErrorCode, FitMethod, ModelComparisonSpec, NonlinearFitSpec, ParameterRule,
    ParameterScope, ResultCell, ResultSheet, ResultStatus, ResultTabKind, SubcolumnMode, TableArchetype, WeightingScheme, XyTable,
};
use curvebook_fit::diagnostics::{compare_models_f_test, compute_profile_likelihood_cis};
use curvebook_fit::error::{FitError, FitIdentifiability, FitStatus, ParameterNote};
use curvebook_fit::solver::{
    InferenceAvailability, ModelComparisonOutcome, ModelComparisonQuestionRequest, SolverConfig, SynchronizedComparisonRequest, compare_models,
    compare_models_checked, compare_models_question, compare_models_synchronized, fit_nonlinear,
};
use curvebook_fit::types::{DatasetSeries, HookContext};
use curvebook_fit::{NonlinearFitResult, compute_deviance_profile_likelihood_cis, compute_rsdr, get_builtin_model};
use curvebook_testkit::metrics::assert_approx_eq;

#[test]
fn fa_sec07_01_unconverged_and_not_assessed_identifiability() {
    let xs = [0.0_f64, 1.0, 2.0, 4.0, 8.0, 12.0];
    let ys: Vec<f64> = xs.iter().map(|&x| 10.0 + 90.0 * (-0.35 * x).exp()).collect();
    let sheet = xy_sheet_single("xy-01", "Decay", "Obs", &xs, &ys);

    let rs_capped = exec_nl(&sheet, NonlinearFitSpec { max_iters: 1, identify_unstable_parameters: true, ..nl_fast("one_phase_decay") });
    assert!(matches!(rs_capped.status, ResultStatus::Failed { code: ErrorCode::SolverFailed, .. }), "got {:?}", rs_capped.status);
    assert!(rs_capped.checklist.iter().any(|c| c.assumption == "Solver convergence" && c.status == ChecklistStatus::Violated));
    assert!(!rs_capped.checklist.iter().any(|c| c.explanation.starts_with("No identifiability problem")));

    let rs_no_id = exec_nl(&sheet, NonlinearFitSpec { identify_unstable_parameters: false, ..nl_fast("one_phase_decay") });
    assert_eq!(rs_no_id.status, ResultStatus::UpToDate);
    assert!(rs_no_id.checklist.iter().any(|c| c.assumption == "Parameter identifiability" && c.status == ChecklistStatus::Info));

    let div_model = dsl_compile("Y = A * X + 0.0 * sqrt(1.0 - A)");
    let div_cfg = SolverConfig {
        identify_unstable_parameters: true,
        compute_profile_ci: false,
        use_simplex_warm_start: false,
        parameter_rules: vec![rule_local_init("A", 0.99)],
        ..SolverConfig::default()
    };
    let div_fit = fit_with(&div_model, &[series_xy(0, "Stalled", &[1.0, 2.0, 3.0, 4.0], &[3.0, 6.0, 9.0, 12.0])], &div_cfg);
    assert_eq!((div_fit.status, div_fit.identifiability), (FitStatus::Diverged, FitIdentifiability::NotAssessed));

    let multi_fit = fit_with(
        &div_model,
        &[
            series_xy(0, "CleanA", &[1.0, 2.0, 3.0, 4.0, 5.0], &[0.5, 1.0, 1.5, 2.0, 2.5]),
            series_xy(1, "WallA", &[1.0, 2.0, 3.0, 4.0, 5.0], &[3.0, 6.0, 9.0, 12.0, 15.0]),
        ],
        &div_cfg,
    );
    assert_eq!((multi_fit.status, multi_fit.identifiability), (FitStatus::Diverged, FitIdentifiability::NotAssessed));
}

#[test]
fn fa_sec07_04_robust_cauchy_suppresses_weighted_ss_row_and_footnote() {
    let sheet = xy_sheet_single("xy-04", "Outlier", "Y", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0], &[3.0, 5.0, 7.0, 40.0, 11.0, 13.0, 15.0]);
    let rs = exec_nl(
        &sheet,
        NonlinearFitSpec { method: FitMethod::RobustCauchy, weighting: WeightingScheme::None, ..NonlinearFitSpec::new("straight_line") },
    );
    assert_eq!(rs.status, ResultStatus::UpToDate);
    assert!(find_tab(&rs, "nonlinear_parameters").footnotes.iter().all(|f| !f.contains("Weighted SS")));
    assert!(!find_tab(&rs, "nonlinear_gof").row_labels.iter().any(|l| l == "Weighted Sum of Squares"));
}

#[test]
fn fa_sec07_06_compare_models_rejects_unconverged_and_objective_reversal() {
    let hooks = HookContext::default();
    let xs = [0.0_f64, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let ys: Vec<f64> = xs.iter().map(|&x| 10.0 + 90.0 * (-0.5 * x).exp()).collect();
    let ds = [series_xy(0, "Decay", &xs, &ys)];

    let (line, poly2) = (get_builtin_model("straight_line").unwrap(), get_builtin_model("polynomial_2").unwrap());
    let (one_phase, two_phase) = (get_builtin_model("one_phase_decay").unwrap(), get_builtin_model("two_phase_decay").unwrap());
    let cfg_cap = SolverConfig { max_iters: 1, use_simplex_warm_start: false, ..SolverConfig::default() };

    let fit_cap = fit_with(one_phase.as_ref(), &ds, &cfg_cap);
    assert_eq!(fit_cap.status, FitStatus::HitMaxIters);
    let comp_f = ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "two_phase_decay".to_owned() };
    assert!(matches!(
        compare_models(&fit_cap, two_phase.as_ref(), &ds, &hooks, &SolverConfig::default(), &comp_f),
        Err(FitError::InvalidParameter { name: "comparison", .. })
    ));
    assert!(matches!(
        compare_models_checked(&fit_cap, two_phase.as_ref(), &ds, &hooks, &SolverConfig::default(), &comp_f),
        Err(FitError::InvalidParameter { name: "comparison", .. })
    ));

    let fit_line = fit_default(line.as_ref(), &ds);
    let mut fit_line_ok = fit_line.clone();
    fit_line_ok.status = FitStatus::Converged;
    let comp_1p = ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "one_phase_decay".to_owned() };
    assert!(matches!(
        compare_models(&fit_line_ok, one_phase.as_ref(), &ds, &hooks, &cfg_cap, &comp_1p),
        Err(FitError::InvalidParameter { name: "comparison", .. })
    ));

    let mut bad_complex = fit_default(poly2.as_ref(), &ds);
    bad_complex.weighted_ss = fit_line.weighted_ss + 50.0;
    let comp_back = ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "straight_line".to_owned() };
    assert!(matches!(
        compare_models(&bad_complex, line.as_ref(), &ds, &hooks, &SolverConfig::default(), &comp_back),
        Err(FitError::InvalidParameter { name: "comparison", .. })
    ));

    assert_eq!(compare_models_f_test(4.0, 8, 5.0, 7, 0.05).unwrap().f_stat, 0.0);

    let sheet = xy_sheet_single("xy-06", "Cmp", "D", &xs, &ys);
    let rs_cmp = exec_nl(
        &sheet,
        NonlinearFitSpec {
            max_iters: 1,
            comparison: Some(ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "two_phase_decay".to_owned() }),
            ..NonlinearFitSpec::new("one_phase_decay")
        },
    );
    assert!(matches!(rs_cmp.status, ResultStatus::Failed { code: ErrorCode::SolverFailed, .. }));
    assert!(rs_cmp.checklist.iter().any(|c| c.assumption == "Model comparison" && c.status == ChecklistStatus::Violated));
}

#[test]
fn non_nested_equation_pairs_withhold_f_test_and_lrt_p_values_while_preserving_aicc() {
    use curvebook_doc::{ModelComparisonMethod, ModelComparisonQuestion, ResultCell};
    use curvebook_fit::diagnostics::compare_models_aicc;

    let hooks = HookContext::default();
    let xs = [0.0_f64, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];
    let ys: Vec<f64> = xs.iter().map(|&x| 12.0 + 88.0 * (-0.35 * x).exp()).collect();
    let ds = [series_xy(0, "Decay", &xs, &ys)];

    let line = get_builtin_model("straight_line").unwrap();
    let decay = get_builtin_model("one_phase_decay").unwrap();
    let cfg = SolverConfig { compute_profile_ci: false, ..SolverConfig::default() };
    let fit_line = fit_with(line.as_ref(), &ds, &cfg);
    let fit_decay = fit_with(decay.as_ref(), &ds, &cfg);
    assert_eq!((fit_line.status, fit_decay.status), (FitStatus::Converged, FitStatus::Converged));

    // Non-nested `straight_line` vs `one_phase_decay` (both directions) must never produce F-test or LRT p-values.
    for (primary_model, primary_fit, alt_model) in [(line.as_ref(), &fit_line, decay.as_ref()), (decay.as_ref(), &fit_decay, line.as_ref())] {
        for (spec, method) in [
            (
                ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: alt_model.id().to_owned() },
                ModelComparisonMethod::ExtraSumOfSquaresF,
            ),
            (
                ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: alt_model.id().to_owned() },
                ModelComparisonMethod::LikelihoodRatioTest,
            ),
        ] {
            let err = compare_models(primary_fit, alt_model, &ds, &hooks, &cfg, &spec).unwrap_err();
            assert!(matches!(&err, FitError::InvalidParameter { name: "comparison", reason } if reason.contains("NotNested")));

            let checked = compare_models_checked(primary_fit, alt_model, &ds, &hooks, &cfg, &spec).unwrap();
            assert!(!checked.is_applicable() && matches!(checked.outcome, ModelComparisonOutcome::NotNested { .. }));

            let (_, sync_res) = compare_models_synchronized(&SynchronizedComparisonRequest {
                primary_model,
                primary_fit,
                alt_model,
                datasets: &ds,
                hooks: &hooks,
                config: &cfg,
                spec: &spec,
            })
            .unwrap();
            assert!(!sync_res.is_applicable() && matches!(sync_res.outcome, ModelComparisonOutcome::NotNested { .. }));

            let q_res = compare_models_question(&ModelComparisonQuestionRequest {
                primary_model,
                primary_fit,
                datasets: &ds,
                hooks: &hooks,
                config: &cfg,
                method,
                question: &ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: alt_model.id().to_owned() },
                prefer_well_defined_fit: false,
                flag_rules: None,
            })
            .unwrap();
            assert!(!q_res.outcome.is_applicable() && matches!(q_res.outcome, ModelComparisonOutcome::NotNested { .. }));
        }
    }

    // End-to-end `execute_analysis` emits no numeric p-value and records a violated nesting checklist item.
    let sheet = xy_sheet_single("xy-non-nested", "NonNested", "Decay", &xs, &ys);
    for comp_spec in [
        ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "one_phase_decay".to_owned() },
        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: "one_phase_decay".to_owned() },
    ] {
        let rs = exec_nl(&sheet, NonlinearFitSpec { comparison: Some(comp_spec), ..NonlinearFitSpec::new("straight_line") });
        assert!(rs.checklist.iter().any(|c| c.assumption == "Model comparison nesting" && c.status == ChecklistStatus::Violated));
        let cmp_tab = rs.tabs.iter().find(|t| t.kind == curvebook_doc::ResultTabKind::ModelComparison).expect("comparison tab");
        let p_idx = cmp_tab.row_labels.iter().position(|l| l == "P value").expect("P value row");
        assert_eq!(cmp_tab.rows[p_idx][0], ResultCell::Text(String::from("Not applicable")));
    }

    // AICc remains available for the exact same non-nested pair and matches `compare_models_aicc` reference values.
    let aicc_spec = ModelComparisonSpec::Aicc { alternative_equation_id: "one_phase_decay".to_owned() };
    let (alt_decay, aicc_out) = compare_models(&fit_line, decay.as_ref(), &ds, &hooks, &cfg, &aicc_spec).unwrap();
    let ModelComparisonOutcome::Aicc(aicc) = aicc_out else { panic!("expected Aicc, got {aicc_out:?}") };
    let expected_aicc = compare_models_aicc(fit_line.weighted_ss, fit_line.k_free, alt_decay.weighted_ss, alt_decay.k_free, fit_line.n_obs).unwrap();
    assert!((aicc.aicc_a - expected_aicc.aicc_a).abs() < 1e-12);
    assert!((aicc.aicc_b - expected_aicc.aicc_b).abs() < 1e-12);
    assert!((aicc.delta_aicc - expected_aicc.delta_aicc).abs() < 1e-12);
    assert_eq!(aicc.preferred_index, 1);
}

#[test]
fn nested_equation_pairs_and_same_equation_questions_preserve_f_and_lrt_and_reject_df_reversal() {
    use curvebook_doc::{ModelComparisonMethod, ModelComparisonQuestion, ParameterRule, ParameterScope};

    let hooks = HookContext::default();
    let xs = [0.0_f64, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];
    let ys: Vec<f64> = xs.iter().map(|&x| 12.0 + 88.0 * (-0.35 * x).exp()).collect();
    let ds = [series_xy(0, "Decay", &xs, &ys)];

    let line = get_builtin_model("straight_line").unwrap();
    let decay = get_builtin_model("one_phase_decay").unwrap();
    let poly2 = get_builtin_model("polynomial_2").unwrap();
    let cfg = SolverConfig { compute_profile_ci: false, ..SolverConfig::default() };
    let fit_line = fit_with(line.as_ref(), &ds, &cfg);
    let fit_decay = fit_with(decay.as_ref(), &ds, &cfg);

    let (_, f_nested) = compare_models(
        &fit_line,
        poly2.as_ref(),
        &ds,
        &hooks,
        &cfg,
        &ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "polynomial_2".to_owned() },
    )
    .unwrap();
    assert!(matches!(f_nested, ModelComparisonOutcome::ExtraSumOfSquaresF(f) if f.df_num == 1 && f.p_value.is_finite() && f.p_value < 0.01));

    let (_, lrt_nested) = compare_models(
        &fit_line,
        poly2.as_ref(),
        &ds,
        &hooks,
        &cfg,
        &ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: "polynomial_2".to_owned() },
    )
    .unwrap();
    assert!(
        matches!(lrt_nested, ModelComparisonOutcome::LikelihoodRatioTest(lrt) if lrt.df_diff == 1 && lrt.p_value.is_finite() && lrt.p_value < 0.01)
    );

    let q_theo = compare_models_question(&ModelComparisonQuestionRequest {
        primary_model: decay.as_ref(),
        primary_fit: &fit_decay,
        datasets: &ds,
        hooks: &hooks,
        config: &cfg,
        method: ModelComparisonMethod::ExtraSumOfSquaresF,
        question: &ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("Plateau"), theoretical_value: 0.0 },
        prefer_well_defined_fit: false,
        flag_rules: None,
    })
    .unwrap();
    assert!(
        matches!(q_theo.outcome, ModelComparisonOutcome::ExtraSumOfSquaresF(f) if f.df_num == 1 && f.preferred_complex_model && f.p_value < 1e-4)
    );

    let mut over_constrained = cfg.clone();
    over_constrained.parameter_rules.push(ParameterRule {
        name: String::from("B2"),
        scope: ParameterScope::Constant(1.0),
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    });
    assert!(matches!(
        compare_models(
            &fit_line,
            poly2.as_ref(),
            &ds,
            &hooks,
            &over_constrained,
            &ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "polynomial_2".to_owned() },
        ),
        Err(FitError::InvalidParameter { name: "comparison", .. })
    ));
}

#[test]
fn r1_s03_06_robust_cauchy_suppresses_parametric_inference_and_comparisons() {
    let model = dsl_compile("Y = A*exp(-K*X)");
    let (xs, ys) = ([0.0, 1.0, 2.0, 4.0, 8.0, 12.0], [100.0, 74.1, 54.9, 30.1, 9.1, 2.7]);
    let ds = series_xy(0, "Decay", &xs, &ys);
    let cfg = SolverConfig {
        method: FitMethod::RobustCauchy,
        compute_bands: true,
        compute_prediction_bands: true,
        compute_profile_ci: true,
        compute_hougaard: true,
        curve_overlay_segments: 32,
        ..SolverConfig::default()
    };
    let fit = fit_with(&model, std::slice::from_ref(&ds), &cfg);
    assert!(fit.parameters.iter().all(|p| !p.se.is_finite()
        && p.ci_lower == CiBound::Open
        && p.ci_upper == CiBound::Open
        && !p.symmetric_ci_lower.is_finite()
        && !p.symmetric_ci_upper.is_finite()
        && !p.dependency.is_finite()
        && !p.hougaard_g1.is_finite()
        && !p.notes.contains(&ParameterNote::UnboundedCi)));
    assert!(fit.covariance.covariance_matrix.is_empty() && fit.covariance.correlation_matrix.is_empty());
    assert!(!fit.rsd.is_finite() && fit.aic_c.is_none() && fit.bic.is_none() && !fit.datasets[0].sy_x.is_finite());
    let overlay = fit.datasets[0].curve_overlay.as_ref().expect("curve overlay rendered");
    assert!(
        !overlay.points.is_empty()
            && overlay.points.iter().all(|pt| pt.ci_lower.is_none() && pt.ci_upper.is_none() && pt.pred_lower.is_none() && pt.pred_upper.is_none())
    );

    let alt = dsl_compile("Y = A + K*X");
    for spec in [
        ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "line".to_owned() },
        ModelComparisonSpec::Aicc { alternative_equation_id: "line".to_owned() },
        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: "line".to_owned() },
    ] {
        let err = compare_models(&fit, &alt, std::slice::from_ref(&ds), &HookContext::default(), &cfg, &spec).unwrap_err();
        assert!(err.to_string().contains("NotApplicableInRobustMode"), "unexpected error: {err}");
    }

    let sheet = xy_sheet_single("sheet-robust", "Robust", "A", &xs, &ys);
    let mut nl = NonlinearFitSpec::new("one_phase_decay");
    nl.method = FitMethod::RobustCauchy;
    nl.confidence_bands = true;
    nl.prediction_bands = true;
    nl.emit_covariance_tab = true;
    let result = exec_nl(&sheet, nl);
    let na = ResultCell::Text("Not applicable".to_owned());
    for row in &find_tab(&result, "nonlinear_parameters").rows {
        assert!(row[1..=4].iter().all(|c| *c == na), "expected Not applicable cells, got {row:?}");
    }
    assert!(result.tabs.iter().all(|t| t.id != "nonlinear_covariance"));
}

#[test]
fn audit_87_compare_models_filters_primary_only_parameter_rules_for_alt_model() {
    let (m4, m3) = (get_builtin_model("log_agonist_vs_response_4pl").unwrap(), get_builtin_model("log_agonist_vs_response_3pl").unwrap());
    let xs = [-9.5_f64, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0];
    let mk = |top: f64, ec: f64, sgn: f64| -> Vec<f64> {
        xs.iter().enumerate().map(|(i, &x)| 10.0 + top / (1.0 + 10.0_f64.powf((ec - x) * 1.3)) + if i % 2 == 0 { sgn } else { -sgn }).collect()
    };
    let datasets = [series_xy(0, "WT", &xs, &mk(90.0, -6.5, 0.4)), series_xy(1, "Mutant", &xs, &mk(85.0, -5.8, -0.4))];
    let cfg = cfg_rules(vec![rule_shared_bounds("HillSlope", None, Some(0.1), Some(10.0)), rule_const("Bottom", 10.0)]);

    let primary = fit_with(m4.as_ref(), &datasets, &cfg);
    assert_eq!(primary.k_free, 5);
    let comp_spec = ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "log_agonist_vs_response_3pl".to_owned() };
    let hooks = HookContext::default();

    let (alt, out) = compare_models(&primary, m3.as_ref(), &datasets, &hooks, &cfg, &comp_spec).unwrap();
    assert_eq!((alt.equation_id.as_str(), alt.k_free), ("log_agonist_vs_response_3pl", 4));
    assert!(alt.fixed_constants.iter().any(|(n, v, _)| n == "Bottom" && (*v - 10.0).abs() < 1e-12));
    assert!(matches!(out, ModelComparisonOutcome::ExtraSumOfSquaresF(_)));

    let checked = compare_models_checked(&primary, m3.as_ref(), &datasets, &hooks, &cfg, &comp_spec).unwrap();
    assert_eq!(
        (checked.inference_availability, checked.alternative_fit.equation_id.as_str(), checked.alternative_fit.k_free),
        (InferenceAvailability::Available, "log_agonist_vs_response_3pl", 4)
    );
    assert!(matches!(checked.outcome, ModelComparisonOutcome::ExtraSumOfSquaresF(_)));

    let rob_cfg = SolverConfig { method: FitMethod::RobustCauchy, ..cfg.clone() };
    let primary_rob = fit_with(m4.as_ref(), &datasets, &rob_cfg);
    let checked_rob = compare_models_checked(&primary_rob, m3.as_ref(), &datasets, &hooks, &rob_cfg, &comp_spec).unwrap();
    let a = &checked_rob.alternative_fit;
    assert_eq!(checked_rob.inference_availability, InferenceAvailability::NotApplicableInRobustMode);
    assert_eq!((a.equation_id.as_str(), a.parameters.len(), a.n_obs - a.k_free), ("log_agonist_vs_response_3pl", 4, a.df));

    assert!(matches!(fit_nonlinear(m3.as_ref(), &datasets, &hooks, &cfg), Err(FitError::InvalidParameter { name: "parameter_rules", .. })));
    assert!(matches!(
        fit_nonlinear(m4.as_ref(), &datasets, &hooks, &cfg_rules(vec![rule_const("NotAParam", 1.0)])),
        Err(FitError::InvalidParameter { name: "parameter_rules", .. })
    ));
}

#[test]
fn audit_116_rank_deficient_jacobian_preserves_identifiable_subspace_vif() {
    let model = dsl_compile("Y = A*X + B + C*0\n# Inits: A=1.0, B=0.5, C=1.0");
    let xs: Vec<f64> = (0..12).map(|i| 0.1 + 0.5 * (i as f64)).collect();
    let noise = [0.02, -0.015, 0.01, -0.025, 0.015, -0.01, 0.02, -0.02, 0.005, -0.015, 0.025, -0.01];
    let ys: Vec<f64> = xs.iter().zip(noise).map(|(&x, e)| 1.0 + 2.0 * x + e).collect();
    let ds = [series_xy(0, "DeadC", &xs, &ys)];

    let res = fit_with(&model, &ds, &SolverConfig { identify_unstable_parameters: true, ..SolverConfig::default() });
    let sum_x: f64 = xs.iter().sum();
    let expected_dep = (sum_x * sum_x) / ((xs.len() as f64) * xs.iter().map(|x| x * x).sum::<f64>());

    let (pa, pb, pc) = (find_param(&res, "A"), find_param(&res, "B"), find_param(&res, "C"));
    assert_approx_eq(pa.dependency, expected_dep, 1e-8, 1e-8, "A dep");
    assert_approx_eq(pb.dependency, expected_dep, 1e-8, 1e-8, "B dep");
    assert!(pc.dependency > 0.9999 && pc.notes.contains(&ParameterNote::Unstable));
    assert!(!pa.notes.contains(&ParameterNote::Ambiguous) && !pa.notes.contains(&ParameterNote::Unstable));
    assert!(!pb.notes.contains(&ParameterNote::Ambiguous) && !pb.notes.contains(&ParameterNote::Unstable));
    let FitIdentifiability::Ambiguous { reasons } = &res.identifiability else { panic!("expected Ambiguous") };
    assert!(reasons.iter().any(|r| r.contains('C')) && !reasons.iter().any(|r| r.contains("A ") || r.contains("B ")));

    let res_no_id = fit_with(&model, &ds, &SolverConfig { identify_unstable_parameters: false, ..SolverConfig::default() });
    assert!(!find_param(&res_no_id, "A").notes.contains(&ParameterNote::Ambiguous));
    assert!(!find_param(&res_no_id, "B").notes.contains(&ParameterNote::Ambiguous));
    assert!(find_param(&res_no_id, "C").notes.contains(&ParameterNote::Ambiguous));
}

#[test]
fn audit_121_issue_11_nearly_flat_3pl_open_upper_logec50_and_top() {
    let xs = [-13.0, -12.0, -11.0, -10.0, -9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.0, -5.0];
    let reps_a = [
        [0.158073, 0.142182, 0.125239],
        [0.142630, 0.128691, 0.127492],
        [0.148439, 0.143951, 0.124994],
        [0.153396, 0.130963, 0.131028],
        [0.166767, 0.123700, 0.147693],
        [0.162657, 0.130172, 0.137912],
        [0.159241, 0.140491, 0.132920],
        [0.155937, 0.138415, 0.148216],
        [0.168419, 0.148875, 0.143729],
        [0.154269, 0.149198, 0.138910],
        [0.163195, 0.149607, 0.134643],
        [0.162081, 0.162229, 0.153057],
    ];
    let reps_b = [
        [0.153568, 0.158465, 0.131933],
        [0.130976, 0.132838, 0.137386],
        [0.156624, 0.136648, 0.136798],
        [0.145428, 0.137140, 0.145892],
        [0.152816, 0.132685, 0.132433],
        [0.166189, 0.146827, 0.144328],
        [0.157080, 0.141104, 0.139714],
        [0.153376, 0.149128, 0.141243],
        [0.152285, 0.136487, 0.140378],
        [0.161958, 0.150063, 0.140534],
        [0.167567, 0.142290, 0.146858],
        [0.158073, 0.141105, 0.152835],
    ];

    let (ds_a, ds_b) = (series_replicates(0, "DataSetA", &xs, &reps_a), series_replicates(1, "DataSetB", &xs, &reps_b));
    let model = get_builtin_model("log_agonist_vs_response_3pl").unwrap();
    let cfg = SolverConfig {
        confidence: ConfidenceLevel::DEFAULT_95,
        compute_profile_ci: true,
        identify_unstable_parameters: true,
        ..SolverConfig::default()
    };

    let fit_a = fit_with(model.as_ref(), std::slice::from_ref(&ds_a), &cfg);
    assert_eq!(fit_a.df, 33);
    let cmp_oracles = curvebook_testkit::oracle::CaseFile::from_json_str(
        "crates/fit/tests/oracles/comparison_and_ci.json",
        include_str!("../oracles/comparison_and_ci.json"),
    )
    .expect("valid comparison_and_ci.json");
    cmp_oracles.assert_case("nearly_flat_3pl_dataset_a_rss", &[("rss", curvebook_testkit::oracle::ActualValue::from(fit_a.rss))]);
    assert_eq!((find_param(&fit_a, "LogEC50").ci_upper, find_param(&fit_a, "Top").ci_upper), (CiBound::Open, CiBound::Open));
    assert!(matches!(fit_a.identifiability, FitIdentifiability::Ambiguous { .. }));

    let fit_b = fit_with(model.as_ref(), std::slice::from_ref(&ds_b), &cfg);
    assert_eq!(fit_b.df, 33);
    assert_eq!((find_param(&fit_b, "LogEC50").ci_upper, find_param(&fit_b, "Top").ci_upper), (CiBound::Open, CiBound::Open));

    let fit_joint = fit_with(model.as_ref(), &[ds_a, ds_b], &cfg);
    for p in fit_joint.parameters.iter().filter(|p| p.name == "LogEC50" || p.name == "Top") {
        assert_eq!(p.ci_upper, CiBound::Open, "joint {}", p.name);
    }

    let sheet_11 = xy_sheet_replicates("xy-121", "Issue 11", &xs, &[("DataSetA", &reps_a), ("DataSetB", &reps_b)]);
    let mut nl_11 = NonlinearFitSpec::new("log_agonist_vs_response_3pl");
    nl_11.identifiability_mode = Some(curvebook_doc::IdentifiabilityMode::IdentifyAmbiguousFits);
    let rs_11 = exec_nl(&sheet_11, nl_11);
    let ptab = find_tab(&rs_11, "nonlinear_parameters");
    let ci_col = ptab.column_headers.iter().position(|h| h == "95% Confidence Interval").unwrap();
    for needle in ["LogEC50", "Top"] {
        assert!(
            ptab.row_labels
                .iter()
                .zip(&ptab.rows)
                .any(|(l, r)| l.contains(needle) && matches!(r.get(ci_col), Some(ResultCell::ConfidenceInterval { upper: CiBound::Open, .. }))),
            "missing Open upper CI for {needle}"
        );
    }

    let fake_cov = unit_cov_1d();
    let non_mono = compute_profile_likelihood_cis(&[0.0], 10.0, 20, &fake_cov, &[(None, None)], ConfidenceLevel::DEFAULT_95, |_k, val, _w| {
        let obj = if val.abs() < 1.0 {
            11.0
        } else if val.abs() < 2.5 {
            10.5
        } else {
            15.0
        };
        Some((obj, vec![val]))
    });
    assert_eq!(non_mono, vec![(CiBound::Open, CiBound::Open)]);
    let disc = compute_profile_likelihood_cis(&[0.0], 10.0, 20, &fake_cov, &[(None, None)], ConfidenceLevel::DEFAULT_95, |_k, val, _w| {
        Some((if val.abs() < 1.5 { 11.0 } else { 15.0 }, vec![val]))
    });
    assert_eq!(disc, vec![(CiBound::Open, CiBound::Open)]);
}

mod fit_report_clarity_and_null_diag {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, ChecklistStatus, CiBound, IdentifiabilityMode, NonlinearFitSpec, ResultCell, ResultStatus};
    use curvebook_fit::{
        FitStatus, HookContext, HorizontalLineClassification, compare_nonlinear_analysis_vs_horizontal_line, execute_analysis, get_builtin_model,
    };

    use crate::common::{cell_num, exec_nl, find_tab, rule_shared, tab_row, xy_sheet, xy_sheet_single};

    #[test]
    fn r19_7_independent_vs_shared_gof_columns_and_clean_footnote() {
        let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
        let xs = [-9.0_f64, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0];
        let noise_a = [0.4, -0.3, 0.25, -0.2, 0.35, -0.3, 0.2, -0.25, 0.3, -0.2];
        let noise_b = [-0.3, 0.2, -0.25, 0.3, -0.2, 0.25, -0.3, 0.2, -0.2, 0.3];
        let ys_a: Vec<f64> = xs.iter().zip(noise_a).map(|(&x, e)| model.eval(&[x], &[5.0, 95.0, -6.5, 1.0], 0).unwrap() + e).collect();
        let ys_b: Vec<f64> = xs.iter().zip(noise_b).map(|(&x, e)| model.eval(&[x], &[8.0, 82.0, -5.8, 1.1], 1).unwrap() + e).collect();
        let ys_flat = [10.05, 9.96, 10.02, 9.98, 10.04, 9.95, 10.01, 9.97, 10.03, 9.99];

        let sheet = xy_sheet("xy-gof", "Gof Matrix", &xs, &[("CleanA", &ys_a), ("CleanB", &ys_b), ("FlatVehicle", &ys_flat)]);

        let rs_indep = exec_nl(&sheet, NonlinearFitSpec::new("log_agonist_vs_response_4pl"));
        let gof = find_tab(&rs_indep, "nonlinear_gof");
        assert_eq!(gof.column_headers, vec!["CleanA", "CleanB", "FlatVehicle"]);
        let r2_row = tab_row(&rs_indep, "nonlinear_gof", "R squared");
        assert_eq!(r2_row.len(), 3);
        assert!(cell_num(&r2_row[0]) > 0.99, "CleanA R² must stay high, got {:?}", r2_row[0]);
        assert!(cell_num(&r2_row[1]) > 0.99, "CleanB R² must stay high, got {:?}", r2_row[1]);
        for lbl in ["Degrees of Freedom", "Sum of Squares (RSS)", "Sy.x", "AICc", "BIC", "Number of points analyzed", "Runs test P value"] {
            assert_eq!(tab_row(&rs_indep, "nonlinear_gof", lbl).len(), 3, "expected 3 columns for {lbl}");
        }

        let ptab = find_tab(&rs_indep, "nonlinear_parameters");
        assert!(
            ptab.footnotes.len() == 3
                && ptab.footnotes[1].starts_with("Asymptotic SEs omitted")
                && ptab.footnotes[2].starts_with("Fit precision classification:"),
            "{:?}",
            ptab.footnotes
        );
        let footnote = &ptab.footnotes[0];
        assert!(footnote.contains("R² = "), "footnote must use Unicode R²: {footnote}");
        assert!(!footnote.contains("R2 ="), "footnote must not use ASCII R2: {footnote}");
        assert!(footnote.contains("2 of 3 converged; 1 ambiguous"), "expected convergence summary in footnote: {footnote}");

        let mut nl_shared = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl_shared.parameter_rules = vec![rule_shared("Top"), rule_shared("HillSlope")];
        let rs_shared = exec_nl(&sheet, nl_shared);
        let gof_shared = find_tab(&rs_shared, "nonlinear_gof");
        assert_eq!(gof_shared.column_headers.len(), 1);
    }

    #[test]
    fn r19_7_safe_default_unstable_display_preserves_raw_iterate_without_scalar_leak() {
        let xs = [0.0_f64, 0.5, 1.0, 2.0, 3.0, 5.0, 8.0, 12.0];
        let ys: Vec<f64> = xs.iter().map(|&x| 1.0 + 5.0 * (-0.5 * x).exp()).collect();
        let sheet = xy_sheet_single("xy-col", "Collinear", "Curve", &xs, &ys);

        let dsl = "Y = (A + B) * exp(-K * X) + Base\n# Inits: A=2.0, B=3.0, K=0.5, Base=1.0";
        let mut nl_default = NonlinearFitSpec::new("custom_collinear");
        nl_default.custom_dsl = Some(dsl.to_owned());
        let rs_default = exec_nl(&sheet, nl_default.clone());

        for pname in ["A", "B"] {
            let row = tab_row(&rs_default, "nonlinear_parameters", &format!("{pname} (Unstable)"));
            assert_eq!(row[0], ResultCell::Text("Unstable".to_owned()), "{pname} Best-fit must default to Unstable");
            assert!(rs_default.lookup_scalar(pname, Some(0)).is_none(), "{pname} must never leak into result.scalars (AUD-13-05)");
        }
        let row_k = tab_row(&rs_default, "nonlinear_parameters", "K");
        assert!(matches!(row_k[0], ResultCell::Number { value, prefix: None, .. } if (value - 0.5).abs() < 1e-6));
        assert!((rs_default.lookup_scalar("K", Some(0)).unwrap() - 0.5).abs() < 1e-6);

        let ptab = find_tab(&rs_default, "nonlinear_parameters");
        let a_idx = ptab.row_labels.iter().position(|l| l == "A (Unstable)").unwrap();
        let a_detail = rs_default.cell_detail("nonlinear_parameters", a_idx, 0).expect("raw iterate metadata for unstable A");
        assert!(a_detail.raw_value.is_some_and(f64::is_finite), "raw iterate must be stored on ResultCellDetail: {a_detail:?}");
        assert!(a_detail.detail.contains("raw solver iterate ="), "unexpected detail: {}", a_detail.detail);

        let mut nl_amb = nl_default.clone();
        nl_amb.identifiability_mode = Some(IdentifiabilityMode::IdentifyAmbiguousFits);
        let rs_amb = exec_nl(&sheet, nl_amb);
        let a_amb_row = tab_row(&rs_amb, "nonlinear_parameters", "A");
        assert!(matches!(a_amb_row[0], ResultCell::Number { prefix: Some(ref p), .. } if p == "~"));

        let mut nl_raw = nl_default;
        nl_raw.identifiability_mode = Some(IdentifiabilityMode::ReportAll);
        let rs_raw = exec_nl(&sheet, nl_raw);
        let a_raw_row = tab_row(&rs_raw, "nonlinear_parameters", "A");
        assert!(matches!(a_raw_row[0], ResultCell::Number { prefix: None, .. }));
    }

    #[test]
    fn r19_7_failing_dataset_checklist_and_ext01_preserved() {
        let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
        let xs = [0.0_f64, 3.0, 6.0, 9.0, 12.0, 15.0, 18.0, 21.0];
        let clean_ys: Vec<f64> = xs
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                let e = if i % 2 == 0 { 0.3 } else { -0.3 };
                model.eval(&[x], &[5.0, 95.0, 10.5, 0.5], 0).unwrap() + e
            })
            .collect();
        let flat_a = [10.02, 9.98, 10.04, 9.97, 10.01, 9.99, 10.03, 9.96];
        let flat_b = [20.01, 19.99, 20.03, 19.96, 20.02, 19.98, 20.00, 19.97];

        let sheet = xy_sheet("xy-fail-list", "Panel", &xs, &[("ACTIVE", &clean_ys), ("VEHICLE", &flat_a), ("CLOZAPINE", &flat_b)]);
        let rs = exec_nl(&sheet, NonlinearFitSpec::new("log_agonist_vs_response_4pl"));

        let amb_item = rs
            .checklist
            .iter()
            .find(|c| c.assumption == "Parameter identifiability (Ambiguous)" && c.status == ChecklistStatus::Violated)
            .expect("expected consolidated failing-dataset checklist item");
        assert!(
            amb_item.explanation.contains("Ambiguous / unbounded fits in 2 of 3 datasets (VEHICLE, CLOZAPINE)"),
            "unexpected explanation: {}",
            amb_item.explanation
        );
        assert_eq!(amb_item.diagnostic_metric.as_deref(), Some("2 of 3 datasets (VEHICLE, CLOZAPINE)"));

        assert!(
            rs.checklist.iter().any(|c| c.assumption == "X-axis scale matches log10(X) equation" && c.status == ChecklistStatus::Warn),
            "EXT-01 RawXScaleWarning must remain intact: {:?}",
            rs.checklist
        );
    }

    #[test]
    fn r19_7_horizontal_line_null_model_distinguishes_flat_vs_partial_curve() {
        let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
        let xs = [-9.0_f64, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5];
        let clean_ys: Vec<f64> = xs
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                let noise = if i % 2 == 0 { 0.25 } else { -0.25 };
                model.eval(&[x], &[5.0, 95.0, -7.2, 1.1], 0).unwrap() + noise
            })
            .collect();
        let flat_ys = [10.05, 9.94, 10.08, 9.92, 10.04, 9.95, 10.02, 9.97];
        let partial_ys: Vec<f64> = xs
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                let noise = if i % 2 == 0 { 0.05 } else { -0.05 };
                model.eval(&[x], &[5.0, 200.0, -4.0, 1.0], 2).unwrap() + noise
            })
            .collect();

        let sheet =
            xy_sheet("xy-horiz", "Flat vs Partial", &xs, &[("CleanCurve", &clean_ys), ("FlatVehicle", &flat_ys), ("PartialCurve", &partial_ys)]);
        let spec = AnalysisSpec::new(
            "fit-horiz",
            "xy-horiz",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        )
        .unwrap();
        let report = compare_nonlinear_analysis_vs_horizontal_line(&spec, &sheet, &HookContext::default()).unwrap();

        assert_eq!(report.per_dataset.len(), 3);
        let clean_diag = report.per_dataset.iter().find(|d| d.label == "CleanCurve").unwrap();
        assert_eq!(clean_diag.classification, HorizontalLineClassification::DistinctFromHorizontalLine, "{clean_diag:?}");
        assert!(clean_diag.summary.starts_with("Distinct from horizontal line (P = "), "{}", clean_diag.summary);
        assert!(clean_diag.p_value.is_some_and(|p| p < 0.05));

        let flat_diag = report.per_dataset.iter().find(|d| d.label == "FlatVehicle").unwrap();
        assert_eq!(flat_diag.classification, HorizontalLineClassification::NotDistinguishableFromHorizontalLine, "{flat_diag:?}");
        assert!(flat_diag.summary.starts_with("Not distinguishable from horizontal line (P = "), "{}", flat_diag.summary);
        assert!(flat_diag.p_value.is_some_and(|p| p >= 0.05));

        let partial_diag = report.per_dataset.iter().find(|d| d.label == "PartialCurve").unwrap();
        assert_eq!(partial_diag.classification, HorizontalLineClassification::IncompleteOrUnboundedCurve, "{partial_diag:?}");
        assert!(partial_diag.summary.starts_with("Incomplete / unbounded curve (plateau or EC50 outside tested range"), "{}", partial_diag.summary);
        assert!(partial_diag.p_value.is_some_and(|p| p < 0.05));
    }

    #[test]
    fn r20_10_ci_bound_unavailable_for_df0_and_singular_vs_open_profile() {
        let sheet_df0 = xy_sheet_single("xy-df0-ci", "DF0", "Obs", &[1.0, 2.0], &[3.0, 5.0]);
        let mut nl_df0 = NonlinearFitSpec::new("straight_line");
        nl_df0.profile_likelihood_ci = false;
        let rs_df0 = exec_nl(&sheet_df0, nl_df0);
        let ptab_df0 = find_tab(&rs_df0, "nonlinear_parameters");
        let ci_col = ptab_df0.column_headers.iter().position(|h| h == "95% Confidence Interval").unwrap();
        for row in &ptab_df0.rows {
            assert_eq!(
                row[ci_col],
                ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable },
                "DF=0 fit must emit CiBound::Unavailable: {row:?}"
            );
        }

        let xs_amb: Vec<f64> = (0..8).map(f64::from).collect();
        let ys_amb: Vec<f64> = xs_amb.iter().map(|&x| 1.0 + 2.0 * x).collect();
        let sheet_sing = xy_sheet_single("xy-sing-ci", "Sing", "Obs", &xs_amb, &ys_amb);
        for (profile_ci, mode) in [
            (false, IdentifiabilityMode::IdentifyAmbiguousFits),
            (true, IdentifiabilityMode::IdentifyAmbiguousFits),
            (true, IdentifiabilityMode::ReportAll),
        ] {
            let mut nl_sing = NonlinearFitSpec::new("dead_sing");
            nl_sing.custom_dsl = Some("Y = A*X + B + C*0\n# Inits: A=2.0, B=1.0, C=1.0".to_owned());
            nl_sing.profile_likelihood_ci = profile_ci;
            nl_sing.identifiability_mode = Some(mode);
            let rs_sing = exec_nl(&sheet_sing, nl_sing);
            let ptab_sing = find_tab(&rs_sing, "nonlinear_parameters");
            let ci_col_s = ptab_sing.column_headers.iter().position(|h| h == "95% Confidence Interval").unwrap();
            let c_row = tab_row(&rs_sing, "nonlinear_parameters", "C");
            assert_eq!(
                c_row[ci_col_s],
                ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable },
                "singular dead C with profile_ci={profile_ci}, mode={mode:?} must emit Unavailable CI"
            );
        }

        let sheet_mixed = xy_sheet(
            "xy-mixed-df0",
            "MixedDF0",
            &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
            &[("10", &[3.0, 5.0, f64::NAN, f64::NAN, f64::NAN, f64::NAN, f64::NAN, f64::NAN]), ("20", &[2.1, 4.0, 6.1, 8.0, 9.9, 12.1, 13.9, 16.0])],
        );
        let mut nl_mixed = NonlinearFitSpec::new("straight_line");
        nl_mixed.summary_parameter = Some("Slope".to_owned());
        let rs_mixed = exec_nl(&sheet_mixed, nl_mixed);
        let ptab_mixed = find_tab(&rs_mixed, "nonlinear_parameters");
        let ci_col_m = ptab_mixed.column_headers.iter().position(|h| h == "95% Confidence Interval").unwrap();
        let slope_a = tab_row(&rs_mixed, "nonlinear_parameters", "Slope [10]");
        assert!(matches!(slope_a[0], ResultCell::Number { value, .. } if (value - 2.0).abs() < 1e-6));
        assert_eq!(slope_a[ci_col_m], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
        let slope_b = tab_row(&rs_mixed, "nonlinear_parameters", "Slope [20]");
        assert!(matches!(slope_b[ci_col_m], ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) }));

        let sum_mixed = find_tab(&rs_mixed, "nonlinear_parameter_summary");
        let sum_ci_col = sum_mixed.column_headers.iter().position(|h| h == "95% Confidence Interval").unwrap();
        assert_eq!(sum_mixed.rows[0][sum_ci_col], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
        assert!(matches!(sum_mixed.rows[1][sum_ci_col], ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) }));

        let xs_mm = [1.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 15.0];
        let ys_mm: Vec<f64> = xs_mm.iter().zip([-0.8, 1.2, -1.0, 1.6, -1.2, 1.4, -1.0, 0.6]).map(|(&x, e)| 600.0 * x / (120.0 + x) + e).collect();
        let sheet_mm = xy_sheet_single("xy-mm-open", "MM", "SubSat", &xs_mm, &ys_mm);
        let mut nl_mm = NonlinearFitSpec::new("michaelis_menten");
        nl_mm.profile_likelihood_ci = true;
        nl_mm.identifiability_mode = Some(IdentifiabilityMode::IdentifyAmbiguousFits);
        let rs_mm = exec_nl(&sheet_mm, nl_mm);
        let vmax_row = tab_row(&rs_mm, "nonlinear_parameters", "Vmax");
        let ci_col_mm = find_tab(&rs_mm, "nonlinear_parameters").column_headers.iter().position(|h| h == "95% Confidence Interval").unwrap();
        assert!(
            matches!(vmax_row[ci_col_mm], ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Open }),
            "expected finite lower and Open upper profile CI for Vmax, got {:?}",
            vmax_row[ci_col_mm]
        );
    }

    #[test]
    fn r19_7_summary_param_tab_also_masks_unstable_and_retains_raw_detail() {
        let xs = [0.0_f64, 0.5, 1.0, 2.0, 3.0, 5.0, 8.0, 12.0];
        let ys_a: Vec<f64> = xs.iter().map(|&x| 1.0 + 5.0 * (-0.5 * x).exp()).collect();
        let ys_b: Vec<f64> = xs.iter().map(|&x| 2.0 + 6.0 * (-0.4 * x).exp()).collect();
        let sheet = xy_sheet("xy-sum", "Summary", &xs, &[("Curve1", &ys_a), ("Curve2", &ys_b)]);

        let mut nl = NonlinearFitSpec::new("custom_sum");
        nl.custom_dsl = Some("Y = (A + B) * exp(-K * X) + Base\n# Inits: A=2.0, B=3.0, K=0.5, Base=1.0".to_owned());
        nl.summary_parameter = Some("A".to_owned());
        let spec = AnalysisSpec::new("fit-sum", "xy-sum", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
        let rs = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();

        assert_eq!(rs.status.clone(), ResultStatus::UpToDate);
        let sum_tab = find_tab(&rs, "nonlinear_parameter_summary");
        assert_eq!(sum_tab.rows[0][0], ResultCell::Text("Unstable".to_owned()));
        assert!(rs.cell_detail("nonlinear_parameter_summary", 0, 0).is_some_and(|d| d.raw_value.is_some()));
        assert!(rs.lookup_scalar("A", Some(0)).is_none());
        let _ = FitStatus::Converged;
    }
}

const XS: [f64; 6] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];

const NOISE: [f64; 6] = [0.05, -0.03, 0.02, -0.04, 0.01, -0.02];

fn sheet_with_titles(titles: [&str; 3]) -> DataSheet {
    let ys: [Vec<f64>; 3] =
        std::array::from_fn(|k| XS.iter().enumerate().map(|(r, &x)| 2.0 * x + (k + 1) as f64 + NOISE[(r + k) % NOISE.len()]).collect());
    xy_sheet("r13-9-sheet", "R13.9 labels", &XS, &[(titles[0], &ys[0]), (titles[1], &ys[1]), (titles[2], &ys[2])])
}

fn fit(sheet: &DataSheet, intercept_scope: ParameterScope) -> ResultSheet {
    let mut nl = nl_fast("straight_line");
    nl.method = FitMethod::LeastSquares;
    nl.emit_covariance_tab = true;
    nl.parameter_rules = vec![
        rule_shared("Slope"),
        ParameterRule { name: "YIntercept".to_owned(), scope: intercept_scope, initial_override: None, lower_bound: None, upper_bound: None },
    ];
    let res = exec_nl(sheet, nl);
    assert_eq!(res.status, ResultStatus::UpToDate);
    res
}

fn assert_unique(labels: &[String]) {
    let mut sorted = labels.to_vec();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), labels.len(), "row labels must be unique: {labels:?}");
}

#[test]
fn r13_9_parameter_and_covariance_rows_use_column_titles() {
    let res = fit(&sheet_with_titles(["VEHICLE", "RISPERIDONE", "CLOZAPINE"]), ParameterScope::Local);
    let expected = ["Slope", "YIntercept [VEHICLE]", "YIntercept [RISPERIDONE]", "YIntercept [CLOZAPINE]"];
    assert_eq!(find_tab(&res, "nonlinear_parameters").row_labels, expected);
    let cov = find_tab(&res, "nonlinear_covariance");
    assert_eq!(cov.row_labels, expected);
    assert_eq!(cov.column_headers, expected);

    // Scalar keys stay `name` + `data_set_index`, so hooks and annotations are unaffected.
    let shown = cell_num(&tab_row(&res, "nonlinear_parameters", "YIntercept [RISPERIDONE]")[0]);
    let scalar = res.lookup_scalar("YIntercept", Some(1)).expect("YIntercept scalar for column B");
    assert_eq!(shown.to_bits(), scalar.to_bits(), "row and scalar must report the same estimate");
    assert!(res.scalars.iter().all(|s| !s.key.contains("RISPERIDONE")), "scalar keys must not embed titles: {:?}", res.scalars);
}

#[test]
fn r13_9_blank_and_repeated_titles_stay_unique() {
    let res = fit(&sheet_with_titles(["VEHICLE", " vehicle ", "   "]), ParameterScope::Local);
    let labels = &find_tab(&res, "nonlinear_parameters").row_labels;
    assert_eq!(labels, &["Slope", "YIntercept [VEHICLE (DS1)]", "YIntercept [vehicle (DS2)]", "YIntercept [DS3]"]);
    assert_unique(labels);
}

#[test]
fn r13_9_title_matching_a_fallback_name_stays_unique() {
    // Column A is titled "DS2" and column B is blank, so both would otherwise read "DS2".
    let res = fit(&sheet_with_titles(["DS2", "", "C"]), ParameterScope::Local);
    let labels = &find_tab(&res, "nonlinear_parameters").row_labels;
    assert_eq!(labels, &["Slope", "YIntercept [DS2 (DS1)]", "YIntercept [DS2 (DS2)]", "YIntercept [C]"]);
    assert_unique(labels);
}

#[test]
fn r13_9_per_dataset_constants_show_titles_but_keep_stable_keys() {
    let pairs = vec![(0, 1.0), (1, 2.0), (2, 3.0)];
    let res = fit(&sheet_with_titles(["VEHICLE", "RISPERIDONE", "CLOZAPINE"]), ParameterScope::PerDatasetConstant(pairs));
    assert_eq!(
        find_tab(&res, "nonlinear_parameters").row_labels,
        ["Slope", "YIntercept [VEHICLE] (Constant)", "YIntercept [RISPERIDONE] (Constant)", "YIntercept [CLOZAPINE] (Constant)"]
    );
    // The stored constant keys keep the `[DS n]` form that links and equation annotations resolve.
    for (k, v) in [("YIntercept [DS1]", 1.0), ("YIntercept [DS2]", 2.0), ("YIntercept [DS3]", 3.0)] {
        assert_eq!(res.lookup_scalar(k, None), Some(v));
    }
}

#[test]
fn r13_9_single_dataset_rows_have_no_suffix() {
    let ys: Vec<f64> = XS.iter().enumerate().map(|(r, &x)| 2.0 * x + 1.0 + NOISE[r]).collect();
    let sheet = xy_sheet_single("r13-9-sheet", "R13.9 single", "VEHICLE", &XS, &ys);
    let res = exec_nl(&sheet, nl_fast("straight_line"));
    assert_eq!(find_tab(&res, "nonlinear_parameters").row_labels, ["Slope", "YIntercept"]);
}

fn robust_solver_cfg() -> SolverConfig {
    SolverConfig {
        method: FitMethod::RobustCauchy,
        compute_bands: true,
        compute_prediction_bands: true,
        compute_profile_ci: true,
        compute_hougaard: true,
        compute_lack_of_fit: true,
        compute_runs_test: true,
        compute_normality: true,
        compute_homoscedasticity: true,
        interpolate_unknowns: true,
        curve_overlay_segments: 48,
        ..SolverConfig::default()
    }
}

fn assert_robust_fit_suppressed(fit: &NonlinearFitResult) {
    assert_eq!((fit.fit_method, fit.inference_availability), (FitMethod::RobustCauchy, InferenceAvailability::NotApplicableInRobustMode));
    assert!(fit.is_robust_cauchy());
    assert_eq!(fit.covariance_if_available().unwrap_err(), InferenceAvailability::NotApplicableInRobustMode);
    assert!(fit.covariance.covariance_matrix.is_empty() && fit.covariance.correlation_matrix.is_empty());
    assert_eq!((fit.rsd_option(), fit.aic_c_option(), fit.bic_option()), (None, None, None));
    assert!(fit.lack_of_fit.is_none());

    for p in &fit.parameters {
        assert_eq!(p.inference_availability, InferenceAvailability::NotApplicableInRobustMode);
        assert_eq!(
            (p.se_option(), p.ci_bounds_option(), p.symmetric_ci_option(), p.dependency_option(), p.hougaard_g1_option()),
            (None, None, None, None, None)
        );
        assert!(!p.se.is_finite() && p.ci_lower == CiBound::Open && p.ci_upper == CiBound::Open);
        assert!(!p.symmetric_ci_lower.is_finite() && !p.symmetric_ci_upper.is_finite() && !p.dependency.is_finite() && !p.hougaard_g1.is_finite());
        assert!(!p.notes.contains(&ParameterNote::Ambiguous) && !p.notes.contains(&ParameterNote::UnboundedCi));
    }
    for ds in &fit.datasets {
        assert!(ds.studentized_residuals.is_empty() && !ds.sy_x.is_finite());
        if let Some(ov) = &ds.curve_overlay {
            assert!(!ov.points.is_empty());
            assert!(ov.points.iter().all(|pt| pt.y.is_finite()
                && pt.ci_lower.is_none()
                && pt.ci_upper.is_none()
                && pt.pred_lower.is_none()
                && pt.pred_upper.is_none()));
        }
    }
}

fn assert_rout_fit_full_inference(fit: &NonlinearFitResult, expect_overlay: bool) {
    assert_eq!((fit.inference_availability, fit.rsdr), (InferenceAvailability::Available, None));
    assert!(
        fit.rsd_option().is_some_and(|v| v.is_finite() && v > 0.0)
            && fit.aic_c_option().is_some_and(f64::is_finite)
            && fit.bic_option().is_some_and(f64::is_finite)
    );
    let cov = fit.covariance_if_available().unwrap();
    assert_eq!((cov.covariance_matrix.len(), cov.correlation_matrix.len()), (fit.k_free, fit.k_free));
    for p in &fit.parameters {
        assert_eq!(p.inference_availability, InferenceAvailability::Available);
        assert!(p.se_option().is_some_and(|se| se.is_finite() && se > 0.0));
        let (lo, hi) = p.ci_bounds_option().unwrap();
        assert!(matches!((lo, hi), (CiBound::Finite(a), CiBound::Finite(b)) if a.is_finite() && b.is_finite()));
        assert!(p.dependency_option().is_some_and(f64::is_finite) && p.hougaard_g1_option().is_some_and(f64::is_finite));
    }
    if expect_overlay {
        let ov = fit.datasets[0].curve_overlay.as_ref().unwrap();
        assert!(ov.points.iter().any(|pt| pt.ci_lower.is_some() && pt.ci_upper.is_some()));
        assert!(ov.points.iter().any(|pt| pt.pred_lower.is_some() && pt.pred_upper.is_some()));
    }
}

fn assert_robust_sheet_suppressed(res: &ResultSheet) {
    let na = ResultCell::Text("Not applicable".to_owned());
    assert_eq!(res.status, ResultStatus::UpToDate);
    let ptab = find_tab(res, "nonlinear_parameters");
    for row in &ptab.rows {
        assert!(matches!(row[0], ResultCell::Number { value, .. } if value.is_finite()) && row[1..=4].iter().all(|c| c == &na));
    }
    assert!(ptab.footnotes.iter().any(|f| f.contains("NotApplicableInRobustMode") && f.contains("RSDR =")));
    for lbl in ["Sy.x", "AICc", "BIC"] {
        assert_eq!(tab_row(res, "nonlinear_gof", lbl)[0], na);
    }
    assert!(matches!(tab_row(res, "nonlinear_gof", "RSDR (Robust SD of residuals)")[0], ResultCell::Number { value, .. } if value.is_finite()));
    assert!(
        res.scalars.iter().any(|s| s.key == "RSDR" && s.value.is_finite()) && res.scalars.iter().any(|s| s.key == "LogEC50" && s.value.is_finite())
    );
    assert!(res.tabs.iter().all(|t| t.id != "nonlinear_covariance"));

    let res_tab = find_tab(res, "nonlinear_residuals");
    let stud_col = res_tab.column_headers.iter().position(|h| h == "Studentized Residual").unwrap();
    assert!(res_tab.rows.iter().all(|r| r[stud_col] == na));

    let interp_tab = find_tab(res, "nonlinear_interpolated");
    assert_eq!(interp_tab.rows.len(), 2);
    assert!(interp_tab.rows.iter().all(|r| matches!(r[1], ResultCell::Number { value, .. } if value.is_finite()) && r[2] == na));
    assert!(interp_tab.footnotes.iter().any(|f| f.contains("NotApplicableInRobustMode")));

    let comp_tab = res.tabs.iter().find(|t| t.kind == ResultTabKind::ModelComparison).unwrap();
    let inf_row = comp_tab.row_labels.iter().position(|l| l == "Inference availability").unwrap();
    assert_eq!(comp_tab.rows[inf_row][0], ResultCell::Text("Not applicable in robust mode".to_owned()));
    assert!(comp_tab.rows.iter().flatten().any(|c| c == &na) && comp_tab.footnotes.iter().any(|f| f.contains("NotApplicableInRobustMode")));
    assert!(res.checklist.iter().any(|c| c.status == ChecklistStatus::Info && c.diagnostic_metric.as_deref() == Some("NotApplicableInRobustMode")));
    assert!(!res.checklist.iter().any(|c| c.assumption.contains("Hougaard") || c.assumption.contains("lack of fit")));
    assert!(
        res.fitted_curves[0]
            .points
            .iter()
            .all(|pt| pt.ci_lower.is_none() && pt.ci_upper.is_none() && pt.pred_lower.is_none() && pt.pred_upper.is_none())
    );
}

#[test]
fn r45_robust_cauchy_typed_suppression_r1_s03_06_and_preserved_quantities() {
    let decay = dsl_compile("Y = A*exp(-K*X)");
    let decay_ds = series_xy(0, "Decay", &[0.0, 1.0, 2.0, 4.0, 8.0, 12.0], &[100.0, 74.1, 54.9, 30.1, 9.1, 2.7]);
    let cfg = robust_solver_cfg();

    let decay_fit = fit_with(&decay, &[decay_ds], &cfg);
    assert_robust_fit_suppressed(&decay_fit);
    assert!((param_val(&decay_fit, "A") - 100.0).abs() < 1.0 && (param_val(&decay_fit, "K") - 0.3).abs() < 0.01);
    let abs_res: Vec<f64> = decay_fit.datasets[0].residuals.iter().map(|r| r.abs()).collect();
    let rsdr = decay_fit.rsdr.unwrap();
    assert!(rsdr.is_finite() && rsdr >= 0.0 && (rsdr - compute_rsdr(&abs_res, decay_fit.k_free)).abs() < 1e-12);
    assert_eq!(decay_fit.datasets[0].rsdr, Some(rsdr));

    let hill = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0];
    let exact_ys: Vec<f64> = xs.iter().map(|&x| hill.eval(&[x], &[10.0, 100.0, -6.5, 1.0], 0).unwrap()).collect();
    let mut ys = exact_ys.clone();
    ys[5] += 400.0;

    let mut ds = series_xy(0, "DoseResponse", &xs, &ys);
    ds.unknowns_y.extend([(11, 55.0), (12, 120.0)].into_iter().map(curvebook_fit::UnknownResponse::from));
    ds.unknowns_x.extend([(13, -6.5), (14, -2.0)]);

    let fit = fit_with(hill.as_ref(), &[ds], &cfg);
    assert_robust_fit_suppressed(&fit);
    assert!((param_val(&fit, "LogEC50") - (-6.5)).abs() < 0.05);
    assert!(fit.rsdr.is_some_and(|v| v.is_finite() && (0.0..1e-9).contains(&v)));
    assert!((fit.datasets[0].residuals[5] - 400.0).abs() < 0.05);
    assert_eq!((fit.interpolated_x.len(), fit.interpolated_y.len()), (2, 2));

    let in_x = &fit.interpolated_x[0];
    assert_eq!(
        (in_x.inference_availability, in_x.ci_bounds_option(), in_x.ci_lower, in_x.ci_upper),
        (InferenceAvailability::NotApplicableInRobustMode, None, CiBound::Open, CiBound::Open)
    );
    assert!((in_x.output_estimate - (-6.5)).abs() < 0.05);
    let in_y = &fit.interpolated_y[0];
    assert_eq!((in_y.inference_availability, in_y.ci_bounds_option()), (InferenceAvailability::NotApplicableInRobustMode, None));
    assert!((in_y.output_estimate - 55.0).abs() < 1.0);
    let ex_y = &fit.interpolated_y[1];
    assert_eq!((ex_y.inference_availability, ex_y.ci_bounds_option()), (InferenceAvailability::NotApplicableInRobustMode, None));
    assert!(ex_y.note.as_deref().is_some_and(|n| n.contains("Extrapolated above measured standard X range")));

    let exact_fit = fit_with(hill.as_ref(), &[series_xy(0, "Exact", &xs, &exact_ys)], &cfg);
    assert_robust_fit_suppressed(&exact_fit);
    assert_eq!(exact_fit.rsdr, Some(0.0));

    let mut noisy_ys = exact_ys;
    for (idx, y) in noisy_ys.iter_mut().enumerate() {
        *y += if idx % 2 == 0 { 0.5 } else { -0.5 };
    }
    noisy_ys[5] += 400.0;
    let noisy_fit = fit_with(hill.as_ref(), &[series_xy(0, "NoisyWithOutlier", &xs, &noisy_ys)], &cfg);
    assert_robust_fit_suppressed(&noisy_fit);
    assert!((param_val(&noisy_fit, "LogEC50") - (-6.5)).abs() < 0.1);
    assert!(noisy_fit.rsdr.is_some_and(|v| v.is_finite() && v > 0.2 && v < 2.0));
}

#[test]
fn r45_robust_cauchy_shared_independent_and_plot_function_only_suppress_inference() {
    let model = dsl_compile("Y = A * exp(-K * X)");
    let xs = [0.0_f64, 1.0, 2.0, 3.0, 4.0, 5.0];
    let ds = [
        series_xy(0, "Ctrl", &xs, &xs.iter().map(|&x| 80.0 * (-0.4 * x).exp()).collect::<Vec<_>>()),
        series_xy(1, "Treated", &xs, &xs.iter().map(|&x| 50.0 * (-0.4 * x).exp()).collect::<Vec<_>>()),
    ];
    for (cfg, check_rsdr) in [
        (SolverConfig { parameter_rules: vec![rule_shared_init("K", 0.4)], ..robust_solver_cfg() }, true),
        (robust_solver_cfg(), true),
        (SolverConfig { plot_function_only: true, ..robust_solver_cfg() }, false),
    ] {
        let fit = fit_with(&model, &ds, &cfg);
        assert_robust_fit_suppressed(&fit);
        if check_rsdr {
            assert!(fit.rsdr.is_some() && fit.datasets.iter().all(|d| d.rsdr.is_some()));
        }
    }
}

#[test]
fn r45_compare_models_suppresses_whenever_either_model_uses_robust_cauchy() {
    let (model, alt) = (dsl_compile("Y = A*exp(-K*X)"), dsl_compile("Y = A + K*X"));
    let ds = [series_xy(0, "Decay", &[0.0, 1.0, 2.0, 4.0, 8.0, 12.0], &[100.0, 74.1, 54.9, 30.1, 9.1, 2.7])];
    let robust_cfg = robust_solver_cfg();
    let ls_cfg = SolverConfig { method: FitMethod::LeastSquares, curve_overlay_segments: 16, ..Default::default() };
    let (rob_p, ls_p) = (fit_with(&model, &ds, &robust_cfg), fit_with(&model, &ds, &ls_cfg));

    let specs = [
        ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "line".to_owned() },
        ModelComparisonSpec::Aicc { alternative_equation_id: "line".to_owned() },
        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: "line".to_owned() },
    ];
    for (primary, comp_cfg, tag) in [(&rob_p, &robust_cfg, "both"), (&rob_p, &ls_cfg, "prim_rob"), (&ls_p, &robust_cfg, "alt_rob")] {
        for spec in &specs {
            let err = compare_models(primary, &alt, &ds, &HookContext::default(), comp_cfg, spec).unwrap_err();
            assert!(err.to_string().contains("NotApplicableInRobustMode"), "{tag}: {err}");
            let checked = compare_models_checked(primary, &alt, &ds, &HookContext::default(), comp_cfg, spec).unwrap();
            assert_eq!(
                (checked.inference_availability, checked.is_applicable(), checked.outcome.inference_availability()),
                (InferenceAvailability::NotApplicableInRobustMode, false, InferenceAvailability::NotApplicableInRobustMode)
            );
            assert!(matches!(checked.outcome, ModelComparisonOutcome::NotApplicableInRobustMode { .. }));
        }
    }
}

#[test]
fn r45_rout_stage2_preserves_full_least_squares_inference() {
    let hill = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0];
    let mut ys1: Vec<f64> = xs
        .iter()
        .enumerate()
        .map(|(i, &x)| hill.eval(&[x], &[10.0, 100.0, -6.5, 1.0], 0).unwrap() + 0.05 + if i % 2 == 0 { 0.2 } else { -0.2 })
        .collect();
    ys1[2] += 350.0;
    let mut ds1 = series_xy(0, "Dose1", &xs, &ys1);
    ds1.unknowns_y.push((20, 55.0).into());

    let rout_cfg = SolverConfig {
        method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
        compute_bands: true,
        compute_prediction_bands: true,
        compute_profile_ci: true,
        compute_hougaard: true,
        compute_lack_of_fit: true,
        interpolate_unknowns: true,
        curve_overlay_segments: 32,
        ..SolverConfig::default()
    };
    let fit = fit_with(hill.as_ref(), std::slice::from_ref(&ds1), &rout_cfg);
    assert_eq!(fit.fit_method, FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 });
    assert!(fit.n_outliers_excluded >= 1 && fit.rout.is_some());
    assert_rout_fit_full_inference(&fit, true);

    assert_eq!(fit.interpolated_x.len(), 1);
    assert_eq!(fit.interpolated_x[0].inference_availability, InferenceAvailability::Available);
    assert!(matches!(fit.interpolated_x[0].ci_bounds_option(), Some((CiBound::Finite(a), CiBound::Finite(b))) if a.is_finite() && b.is_finite()));

    let alt = get_builtin_model("log_agonist_vs_response_3pl").unwrap();
    let comp = compare_models_checked(
        &fit,
        alt.as_ref(),
        std::slice::from_ref(&ds1),
        &HookContext::default(),
        &rout_cfg,
        &ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "log_agonist_vs_response_3pl".to_owned() },
    )
    .unwrap();
    assert_eq!((comp.inference_availability, comp.is_applicable()), (InferenceAvailability::Available, true));
    assert!(matches!(comp.outcome, ModelComparisonOutcome::ExtraSumOfSquaresF(_)));

    let ys2: Vec<f64> = xs
        .iter()
        .enumerate()
        .map(|(i, &x)| hill.eval(&[x], &[5.0, 90.0, -6.0, 1.2], 0).unwrap() + 0.05 + if i % 2 == 0 { 0.15 } else { -0.15 })
        .collect();
    assert_rout_fit_full_inference(&fit_with(hill.as_ref(), &[ds1, series_xy(1, "Dose2", &xs, &ys2)], &rout_cfg), false);
}

#[test]
fn r45_result_sheet_rendering_robust_vs_rout_all_tabs() {
    let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0];
    let mut ys: Vec<f64> =
        xs.iter().enumerate().map(|(i, &x)| model.eval(&[x], &[10.0, 100.0, -6.5, 1.0], 0).unwrap() + if i % 2 == 0 { 0.2 } else { -0.2 }).collect();
    ys[2] += 250.0;

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, xs.len() + 2).unwrap();
    for (r, (&x, &y)) in xs.iter().zip(&ys).enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    xy.data_sets[0].cells[xs.len()][0] = Cell::number(55.0);
    xy.set_x_cell(xs.len() + 1, Cell::number(-6.5)).unwrap();
    let sheet = DataSheet::new("sheet-r45", "Assay", TableArchetype::Xy(xy)).unwrap();

    let alt_id = "log_agonist_vs_response_3pl".to_owned();
    for comp in [
        ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: alt_id.clone() },
        ModelComparisonSpec::Aicc { alternative_equation_id: alt_id.clone() },
        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: alt_id.clone() },
    ] {
        let nl = NonlinearFitSpec {
            method: FitMethod::RobustCauchy,
            confidence_bands: true,
            prediction_bands: true,
            emit_covariance_tab: true,
            emit_residuals_tab: true,
            interpolate_unknowns: true,
            replicates_lack_of_fit_test: true,
            weighting: WeightingScheme::None,
            comparison: Some(comp),
            ..NonlinearFitSpec::new("log_agonist_vs_response_4pl")
        };
        assert_robust_sheet_suppressed(&exec_nl(&sheet, nl));
    }

    let rout_res = exec_nl(
        &sheet,
        NonlinearFitSpec {
            method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
            show_standard_errors: Some(true),
            confidence_bands: true,
            prediction_bands: true,
            emit_covariance_tab: true,
            emit_residuals_tab: true,
            interpolate_unknowns: true,
            weighting: WeightingScheme::None,
            comparison: Some(ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: alt_id }),
            ..NonlinearFitSpec::new("log_agonist_vs_response_4pl")
        },
    );
    assert_eq!(rout_res.status, ResultStatus::UpToDate);
    assert!(rout_res.tabs.iter().any(|t| t.id == "nonlinear_covariance"));
    for row in &find_tab(&rout_res, "nonlinear_parameters").rows {
        assert!(matches!(row[1], ResultCell::Number { value, .. } if value.is_finite()));
        assert!(matches!(row[2], ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) }));
    }
    assert!(
        find_tab(&rout_res, "nonlinear_interpolated")
            .rows
            .iter()
            .all(|r| matches!(r[2], ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) }))
    );
    assert!(matches!(&tab_row(&rout_res, "model_comparison_f", "F (DFn, DFd)")[0], ResultCell::Text(s) if !s.contains("Not applicable")));
    assert!(!rout_res.scalars.iter().any(|s| s.key == "RSDR"));
}

fn check_mm_profile_scale_invariance(
    xs: &[f64],
    ys_unit: &[f64],
    scale: f64,
    rel_tol: f64,
) -> (curvebook_fit::NonlinearFitResult, curvebook_fit::NonlinearFitResult) {
    let mm = get_builtin_model("michaelis_menten").unwrap();
    let ys_scaled: Vec<f64> = ys_unit.iter().map(|&y| y * scale).collect();
    let cfg = SolverConfig { confidence: ConfidenceLevel::DEFAULT_95, compute_profile_ci: true, ..SolverConfig::default() };
    let fit_u = fit_with(mm.as_ref(), &[series_xy(0, "Unit", xs, ys_unit)], &cfg);
    let fit_s = fit_with(mm.as_ref(), &[series_xy(0, "Scaled", xs, &ys_scaled)], &cfg);
    assert_eq!((fit_u.status, fit_s.status), (FitStatus::Converged, FitStatus::Converged));

    for (name, factor) in [("Vmax", scale), ("Km", 1.0)] {
        let (pu, ps) = (find_param(&fit_u, name), find_param(&fit_s, name));
        let (u_lo, u_hi) = unwrap_finite_ci((pu.ci_lower, pu.ci_upper), name);
        let (s_lo, s_hi) = unwrap_finite_ci((ps.ci_lower, ps.ci_upper), name);
        assert!(s_lo < ps.estimate && ps.estimate < s_hi, "{name} CI collapsed: [{s_lo}, {s_hi}]");
        assert!(((ps.estimate / factor) - pu.estimate).abs() / pu.estimate < rel_tol, "{name} est");
        assert!(((s_lo / factor) - u_lo).abs() / u_lo < rel_tol, "{name} lo");
        assert!(((s_hi / factor) - u_hi).abs() / u_hi < rel_tol, "{name} hi");
    }
    (fit_u, fit_s)
}

#[test]
fn rv39_profile_likelihood_cis_are_scale_invariant_at_1e_minus_6() {
    let xs = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];
    let noise = [0.4, -0.5, 0.7, -0.8, 1.1, -0.9, 0.6, -0.5];
    let ys_unit: Vec<f64> = xs.iter().zip(noise).map(|(&x, e)| 100.0 * x / (6.0 + x) + e).collect();
    let scale = 1e-6_f64;
    let (fit_u, fit_m) = check_mm_profile_scale_invariance(&xs, &ys_unit, scale, 1e-5);
    assert!((fit_m.weighted_ss / (scale * scale * fit_u.weighted_ss) - 1.0).abs() < 1e-8);
}

#[test]
fn rv41_noisy_1e_minus_16_data_gets_proper_profile_cis_and_exact_fit_stays_zero_width() {
    let xs = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];
    let noise = [0.5, -0.6, 0.8, -0.9, 1.0, -0.7, 0.4];
    let ys_unit: Vec<f64> = xs.iter().zip(noise).map(|(&x, e)| 50.0 * x / (5.0 + x) + e).collect();
    let scale = 1e-16_f64;
    let (_, fit_tiny) = check_mm_profile_scale_invariance(&xs, &ys_unit, scale, 1e-4);
    assert!(fit_tiny.weighted_ss > 0.0 && fit_tiny.weighted_ss < 1e-30);

    let mm = get_builtin_model("michaelis_menten").unwrap();
    let ys_exact: Vec<f64> = xs.iter().map(|&x| scale * 50.0 * x / (5.0 + x)).collect();
    let cfg = SolverConfig { confidence: ConfidenceLevel::DEFAULT_95, compute_profile_ci: true, ..SolverConfig::default() };
    let fit_exact = fit_with(mm.as_ref(), &[series_xy(0, "ExactTiny", &xs, &ys_exact)], &cfg);
    let km = find_param(&fit_exact, "Km");
    assert!(km.se.is_nan() && (km.ci_lower, km.ci_upper) == (CiBound::Unavailable, CiBound::Unavailable) && fit_exact.aic_c.is_none());
    assert!(fit_exact.datasets[0].curve_overlay.as_ref().unwrap().points.iter().all(|pt| pt.ci_lower.is_none() && pt.pred_lower.is_none()));
}

#[test]
fn rv93_global_fit_per_dataset_sy_x_uses_effective_dataset_df_not_total_k_free() {
    let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let xs_10: Vec<f64> = (-9..=0).map(|i| -9.0 + (i as f64) * 0.55).collect();
    let ds_10: Vec<DatasetSeries> = [0.2_f64, 1.0, 4.0]
        .into_iter()
        .enumerate()
        .map(|(d, amp)| {
            let ys: Vec<f64> = xs_10
                .iter()
                .enumerate()
                .map(|(r, &x)| {
                    model.eval(&[x], &[10.0 + (d as f64) * 2.0, 100.0, -6.5 + (d as f64) * 0.2, 1.2], d).unwrap()
                        + if r % 2 == 0 { amp } else { -amp }
                })
                .collect();
            series_xy(d, &format!("DS{d}"), &xs_10, &ys)
        })
        .collect();
    let cfg = SolverConfig {
        parameter_rules: vec![rule_shared_bounds("HillSlope", Some(1.2), Some(0.2), Some(5.0))],
        compute_profile_ci: false,
        compute_hougaard: false,
        ..SolverConfig::default()
    };
    let fit = fit_with(model.as_ref(), &ds_10, &cfg);
    assert_eq!(fit.k_free, 10);
    let exp_k_d = 3.0 + 1.0 / 3.0;
    let exp_df_d = 10.0 - exp_k_d;
    let mut sum_eff_k = 0.0;
    let mut sum_eff_df = 0.0;
    for (d, ds_res) in fit.datasets.iter().enumerate() {
        assert!((ds_res.effective_k() - exp_k_d).abs() < 1e-12, "ds[{d}] eff k");
        assert!((ds_res.effective_df_or() - exp_df_d).abs() < 1e-12, "ds[{d}] eff df");
        assert!((ds_res.sy_x - (ds_res.ss_residual / ds_res.effective_df_or()).sqrt()).abs() < 1e-12, "ds[{d}]");
        let exp_adj = 1.0 - (1.0 - ds_res.r_squared) * ((ds_res.n_obs - 1) as f64) / ds_res.effective_df_or();
        assert!((ds_res.adj_r_squared - exp_adj).abs() < 1e-12, "ds[{d}] adj_r2");
        sum_eff_k += ds_res.effective_k();
        sum_eff_df += ds_res.effective_df_or();
    }
    assert!((sum_eff_k - (fit.k_free as f64)).abs() < 1e-12);
    assert!((sum_eff_df - (fit.df as f64)).abs() < 1e-12);
    assert!(fit.datasets[0].sy_x < fit.datasets[1].sy_x && fit.datasets[1].sy_x < fit.datasets[2].sy_x);
    assert!((fit.datasets[0].sy_x - fit.rsd).abs() > 0.1);

    let sheet = DataSheet::new(
        "rv93-cb072",
        "Shared GOF",
        TableArchetype::Xy({
            let mut xy = XyTable::new(SubcolumnMode::Single, 3, xs_10.len()).unwrap();
            for (r, &x) in xs_10.iter().enumerate() {
                xy.set_x_cell(r, Cell::number(x)).unwrap();
                for (d, ds) in ds_10.iter().enumerate() {
                    xy.data_sets[d].cells[r][0] = Cell::number(ds.points[r].y);
                }
            }
            xy
        }),
    )
    .unwrap();
    let nl_res = exec_nl(
        &sheet,
        NonlinearFitSpec {
            parameter_rules: vec![rule_shared_bounds("HillSlope", Some(1.2), Some(0.2), Some(5.0))],
            emit_extra_gof: true,
            ..nl_fast("log_agonist_vs_response_4pl")
        },
    );
    let ds_gof = find_tab(&nl_res, "nonlinear_gof_per_dataset");
    let eff_ks = tab_row(&nl_res, "nonlinear_gof_per_dataset", "Effective parameters (k)");
    let eff_dfs = tab_row(&nl_res, "nonlinear_gof_per_dataset", "Degrees of Freedom");
    let adj_r2s = tab_row(&nl_res, "nonlinear_gof_per_dataset", "Adjusted R squared");
    let syxs = tab_row(&nl_res, "nonlinear_gof_per_dataset", "Sy.x");
    assert_eq!(eff_ks.len(), 3);
    for d in 0..3 {
        assert_approx_eq(cell_num(&eff_ks[d]), exp_k_d, 1e-12, 1e-12, "sheet eff k");
        assert_approx_eq(cell_num(&eff_dfs[d]), exp_df_d, 1e-12, 1e-12, "sheet eff df");
        assert_approx_eq(cell_num(&syxs[d]), fit.datasets[d].sy_x, 1e-9, 1e-9, "sheet sy.x");
        assert_approx_eq(cell_num(&adj_r2s[d]), fit.datasets[d].adj_r_squared, 1e-9, 1e-9, "sheet adj r2");
    }
    assert!(ds_gof.footnotes.iter().any(|f| f.contains("apportioned equally")));
}

#[test]
fn rv96_weighted_and_poisson_result_sheets_label_unweighted_vs_weighted_objective() {
    let xs = [0.5_f64, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];
    let ys: Vec<f64> = xs.iter().enumerate().map(|(i, &x)| 200.0 * x / (5.0 + x) * (1.0 + if i % 2 == 0 { 0.04 } else { -0.04 })).collect();
    let sheet = xy_sheet_single("xy-w", "Weighted Binding", "Y", &xs, &ys);
    let res = exec_nl(&sheet, NonlinearFitSpec { weighting: WeightingScheme::RelativeSquare, ..NonlinearFitSpec::new("one_site_specific_binding") });
    assert_eq!(res.status, ResultStatus::UpToDate);

    let wss_val = cell_num(&tab_row(&res, "nonlinear_gof", "Weighted Sum of Squares")[0]);
    let rss_val = res.lookup_scalar("RSS", None).unwrap();
    let wss_scalar = res.lookup_scalar("Weighted SS", None).unwrap();
    assert!((wss_val - wss_scalar).abs() < 1e-12 && rss_val > wss_val * 100.0);
    assert!(
        find_tab(&res, "nonlinear_gof")
            .footnotes
            .iter()
            .any(|f| f.contains("unweighted residuals in original Y units") && f.contains("weighted / deviance objective"))
    );
}

#[test]
fn rv99_compare_models_guards_mismatched_rout_subsets_and_surfaces_null_alt_roles() {
    let (m4, m3) = (get_builtin_model("log_agonist_vs_response_4pl").unwrap(), get_builtin_model("log_agonist_vs_response_3pl").unwrap());
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0];
    let mut ys: Vec<f64> = xs.iter().map(|&x| 10.0 + 90.0 / (1.0 + 10.0_f64.powf((-6.5 - x) * 2.5))).collect();
    ys[3] += 45.0;
    let ds = [series_xy(0, "SteepRout", &xs, &ys)];
    let rout_cfg = SolverConfig {
        method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
        compute_profile_ci: false,
        compute_hougaard: false,
        ..SolverConfig::default()
    };
    let (fit_4, fit_3) = (fit_with(m4.as_ref(), &ds, &rout_cfg), fit_with(m3.as_ref(), &ds, &rout_cfg));

    let mismatched =
        if fit_4.n_obs != fit_3.n_obs || fit_4.rout.as_ref().map(|r| &r.outlier_indices) != fit_3.rout.as_ref().map(|r| &r.outlier_indices) {
            fit_4.clone()
        } else {
            let mut t = fit_4.clone();
            t.n_obs = fit_3.n_obs.saturating_sub(1);
            t.n_outliers_excluded = fit_3.n_outliers_excluded + 1;
            t
        };
    let alt_id = "log_agonist_vs_response_3pl".to_owned();
    for spec in [
        ModelComparisonSpec::Aicc { alternative_equation_id: alt_id.clone() },
        ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: alt_id.clone() },
        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: alt_id.clone() },
    ] {
        assert!(matches!(
            compare_models(&mismatched, m3.as_ref(), &ds, &HookContext::default(), &rout_cfg, &spec),
            Err(FitError::InvalidParameter { name: "comparison", .. })
        ));
    }
    if let Some(ref r3) = fit_3.rout {
        let mut diff_idx = fit_3.clone();
        if let Some(ref mut r_mod) = diff_idx.rout {
            r_mod.outlier_indices = if r3.outlier_indices == vec![3] { vec![4] } else { vec![3] };
        }
        assert!(matches!(
            compare_models(
                &diff_idx,
                m3.as_ref(),
                &ds,
                &HookContext::default(),
                &rout_cfg,
                &ModelComparisonSpec::Aicc { alternative_equation_id: alt_id.clone() }
            ),
            Err(FitError::InvalidParameter { name: "comparison", .. })
        ));
    }

    let ys_clean: Vec<f64> =
        xs.iter().enumerate().map(|(i, &x)| 10.0 + 90.0 / (1.0 + 10.0_f64.powf((-6.5 - x) * 2.5)) + if i % 2 == 0 { 0.2 } else { -0.2 }).collect();
    let sheet = xy_sheet_single("xy-cmp", "4PL vs 3PL", "Y", &xs, &ys_clean);
    let res = exec_nl(
        &sheet,
        NonlinearFitSpec {
            comparison: Some(ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: alt_id }),
            ..NonlinearFitSpec::new("log_agonist_vs_response_4pl")
        },
    );
    assert_eq!(tab_row(&res, "model_comparison_f", "Null hypothesis model")[0], ResultCell::Text(m3.name().to_owned()));
    assert_eq!(tab_row(&res, "model_comparison_f", "Alternative model")[0], ResultCell::Text(m4.name().to_owned()));
    assert!(find_tab(&res, "model_comparison_f").footnotes.iter().any(|f| f.contains("fewer residual degrees of freedom")));
}

fn poisson_decay_data() -> Vec<DatasetSeries> {
    let xs: Vec<f64> = (0..10).map(f64::from).collect();
    let jitter = [7.0, -9.0, 4.0, 11.0, -6.0, 3.0, -5.0, 2.0, -1.0, 1.0];
    let ys: Vec<f64> = xs.iter().zip(jitter).map(|(&x, j)| (200.0 * (-0.3 * x).exp() + j).round()).collect();
    vec![series_xy(0, "DS0", &xs, &ys)]
}

fn profile_wald_ratios(method: FitMethod) -> Vec<(f64, f64, String, bool)> {
    let fit = fit_with(&dsl_compile("Y = A*exp(-K*X)"), &poisson_decay_data(), &SolverConfig { method, ..SolverConfig::default() });
    fit.parameters
        .iter()
        .map(|p| {
            let sym_half = 0.5 * (p.symmetric_ci_upper - p.symmetric_ci_lower);
            let (lo, hi) = match (p.ci_lower, p.ci_upper) {
                (CiBound::Finite(a), CiBound::Finite(b)) => (a, b),
                _ => (f64::NAN, f64::NAN),
            };
            ((p.estimate - lo) / sym_half, (hi - p.estimate) / sym_half, format!("{:?}", p.notes), lo.is_finite())
        })
        .collect()
}

#[test]
fn r1_s03_01_poisson_profile_ci_matches_wald_scale() {
    for method in [FitMethod::LeastSquares, FitMethod::PoissonDeviance] {
        for (lo, hi, _, _) in profile_wald_ratios(method) {
            assert!((0.8..1.25).contains(&lo) && (0.8..1.25).contains(&hi), "{method:?} ratios {lo:.4} {hi:.4}");
        }
    }
}

#[test]
fn r1_s03_01_poisson_zero_deviance_profile_ci_is_nonzero() {
    let xs: Vec<f64> = (0..8).map(f64::from).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| 200.0 * (-0.3 * x).exp()).collect();
    let fit = fit_with(
        &dsl_compile("Y = A*exp(-K*X)"),
        &[series_xy(0, "DS0", &xs, &ys)],
        &SolverConfig { method: FitMethod::PoissonDeviance, ..SolverConfig::default() },
    );
    assert!(fit.weighted_ss < 1e-12);
    for p in &fit.parameters {
        let (lo, hi) = unwrap_finite_ci((p.ci_lower, p.ci_upper), &p.name);
        assert!(lo < p.estimate && p.estimate < hi);
        let sym_half = 0.5 * (p.symmetric_ci_upper - p.symmetric_ci_lower);
        let (r_lo, r_hi) = ((p.estimate - lo) / sym_half, (hi - p.estimate) / sym_half);
        assert!((0.8..1.25).contains(&r_lo) && (0.8..1.25).contains(&r_hi), "{r_lo:.4} {r_hi:.4}");
    }
}

#[test]
fn r1_s03_02_brent_failure_returns_open_not_midpoint() {
    for (lo, hi, notes, finite) in profile_wald_ratios(FitMethod::PoissonDeviance) {
        let exact_mid = (lo - 0.5).abs() < 1e-6 && (hi - 0.5).abs() < 1e-6;
        assert!(!(exact_mid && finite && (notes == "[]" || notes.is_empty())), "midpoint bound with notes {notes}");
    }
    let bounds = compute_deviance_profile_likelihood_cis(&[0.0], 1.0, &unit_cov_1d(), &[(None, None)], ConfidenceLevel::DEFAULT_95, |_k, val, _s| {
        let dist = val.abs();
        ((dist - 1.959_963_984_540_054).abs() > 0.5).then(|| (1.0 + dist * dist, vec![val]))
    });
    assert_eq!(bounds, vec![(CiBound::Open, CiBound::Open)]);
}

#[test]
fn cb_358_359_poisson_profile_relational_parity_bounds_and_gof_tab_layout() {
    use crate::common::rule_local_bounds;

    // 1. CB-358: Non-relational vs non-binding relational Poisson profile-likelihood CIs agree identically
    //    through the unified `ProfileTarget` + `poisson_deviance_step_halving` path.
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];
    let counts = [96.0, 71.0, 56.0, 42.0, 35.0, 28.0, 25.0, 20.0, 17.0];
    let ds = [series_xy(0, "Counts", &xs, &counts)];

    let model_plain = dsl_compile("Y = A * exp(-K * X) + B");
    let model_rel = dsl_compile("[Equation]\nY = A * exp(-K * X) + B\n[Constraints]\nA > B");
    let cfg = SolverConfig {
        method: FitMethod::PoissonDeviance,
        compute_profile_ci: true,
        compute_hougaard: false,
        compute_bands: false,
        parameter_rules: vec![
            rule_local_bounds("A", Some(70.0), Some(1.0), Some(500.0)),
            rule_local_bounds("K", Some(0.3), Some(1e-3), Some(5.0)),
            rule_local_bounds("B", Some(12.0), Some(1.0), Some(200.0)),
        ],
        ..SolverConfig::default()
    };

    let fit_plain = fit_with(&model_plain, &ds, &cfg);
    let fit_rel = fit_with(&model_rel, &ds, &cfg);
    assert_eq!((fit_plain.status, fit_rel.status), (FitStatus::Converged, FitStatus::Converged));
    assert_approx_eq(fit_rel.weighted_ss, fit_plain.weighted_ss, 1e-8, 1e-8, "Poisson deviance parity");

    for pname in ["A", "K", "B"] {
        let p0 = fit_plain.parameters.iter().find(|p| p.name == pname).unwrap();
        let p1 = fit_rel.parameters.iter().find(|p| p.name == pname).unwrap();
        assert_approx_eq(p1.estimate, p0.estimate, 1e-6, 1e-6, &format!("Poisson estimate {pname}"));
        let (lo0, hi0) = unwrap_finite_ci((p0.ci_lower, p0.ci_upper), pname);
        let (lo1, hi1) = unwrap_finite_ci((p1.ci_lower, p1.ci_upper), pname);
        assert!(lo0 < p0.estimate && p0.estimate < hi0, "{pname} plain CI must bracket estimate");
        assert_approx_eq(lo1, lo0, 1e-3, 1e-4, &format!("Poisson profile CI lower {pname}"));
        assert_approx_eq(hi1, hi0, 1e-3, 1e-4, &format!("Poisson profile CI upper {pname}"));
    }

    // 2. Non-relational active box bound + binding relational constraint both produce bounded profile CIs.
    let cfg_tight_b = SolverConfig {
        parameter_rules: vec![
            rule_local_bounds("A", Some(70.0), Some(1.0), Some(500.0)),
            rule_local_bounds("K", Some(0.3), Some(1e-3), Some(5.0)),
            rule_local_bounds("B", Some(16.0), Some(14.0), Some(200.0)),
        ],
        ..cfg.clone()
    };
    let fit_tight = fit_with(&model_plain, &ds, &cfg_tight_b);
    assert_eq!(fit_tight.status, FitStatus::Converged);
    let pb = fit_tight.parameters.iter().find(|p| p.name == "B").unwrap();
    assert!(pb.estimate >= 14.0 - 1e-9);
    if let CiBound::Finite(lo) = pb.ci_lower {
        assert!(lo >= 14.0 - 1e-9, "non-relational Poisson profile CI lower must respect box bound: {lo}");
    }

    let close_counts = [46.0, 37.0, 32.0, 28.0, 25.0, 23.0, 22.0, 21.0, 20.0];
    let fit_close_rel = fit_with(&model_rel, &[series_xy(0, "CloseCounts", &xs, &close_counts)], &cfg);
    assert_eq!(fit_close_rel.status, FitStatus::Converged);
    assert!(param_val(&fit_close_rel, "A") >= param_val(&fit_close_rel, "B") - 1e-9);

    // 3. CB-359: Independent multi-dataset GOF never emits `nonlinear_gof_per_dataset`, while
    //    shared-parameter global fits continue emitting both `nonlinear_gof` and `nonlinear_gof_per_dataset`.
    let sheet_two =
        xy_sheet("cb359-two", "TwoLines", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("A", &[3.0, 5.0, 7.0, 9.0, 11.0]), ("B", &[6.0, 8.0, 10.0, 12.0, 14.0])]);
    let res_indep = exec_nl(&sheet_two, nl_fast("straight_line"));
    assert!(res_indep.tabs.iter().any(|t| t.id == "nonlinear_gof"));
    assert!(res_indep.tabs.iter().all(|t| t.id != "nonlinear_gof_per_dataset"));

    let mut nl_shared = nl_fast("straight_line");
    nl_shared.parameter_rules.push(rule_shared("Slope"));
    let res_shared = exec_nl(&sheet_two, nl_shared);
    assert!(res_shared.tabs.iter().any(|t| t.id == "nonlinear_gof"));
    assert!(res_shared.tabs.iter().any(|t| t.id == "nonlinear_gof_per_dataset"));
}
