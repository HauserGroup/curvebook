//! D1 oracle and edge-case tests for direct parameter contrasts and pairwise curve comparisons (R26.16).
//!
//! Oracle case file:
//! - `crates/fit/tests/oracles/curve_contrasts.json` (generated via base R 4.6.1 `stats::{nls,confint,vcov,anova,p.adjust}`)

use crate::common::series_xy;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CiBound, CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, DataSheet, FitMethod,
    IdentifiabilityMode, ModelComparisonMethod, ModelComparisonQuestion, NonlinearFitSpec, ParameterRule, ParameterScope, ResultCell, ResultTabKind,
    SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_fit::library::get_builtin_model;
use curvebook_fit::result::execute_nonlinear_analysis;
use curvebook_fit::solver::{ContrastCiMethod, SolverConfig, compute_curve_parameter_contrasts};
use curvebook_fit::types::{DataPoint, DatasetSeries, HookContext};
use curvebook_testkit::oracle::{ActualValue, CaseFile};

fn load_contrast_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/curve_contrasts.json", include_str!("../oracles/curve_contrasts.json"))
        .expect("valid curve_contrasts.json")
}

fn shared_rule(name: &str) -> ParameterRule {
    ParameterRule { name: name.to_owned(), scope: ParameterScope::SharedGlobal, initial_override: None, lower_bound: None, upper_bound: None }
}

fn finite_bound(b: CiBound) -> f64 {
    match b {
        CiBound::Finite(v) => v,
        other => panic!("expected finite CiBound, got {other:?}"),
    }
}

#[test]
fn d1_two_curve_4pl_shared_nuisance_logec50_contrast_matches_base_r_oracle() {
    let oracles = load_contrast_oracles();
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let y_a = [5.2, 6.8, 11.4, 23.1, 46.5, 72.8, 88.2, 95.4, 98.1, 99.3];
    let y_b = [4.9, 5.4, 7.1, 12.6, 26.4, 51.8, 76.9, 90.3, 96.2, 98.7];
    let datasets = vec![series_xy(0, "Control", &xs, &y_a), series_xy(1, "Drug B", &xs, &y_b)];

    let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let cfg = SolverConfig { parameter_rules: vec![shared_rule("Bottom"), shared_rule("Top"), shared_rule("HillSlope")], ..SolverConfig::default() };

    // 1. Profile-likelihood contrast CI (default prefer_profile_ci = true)
    let prof_spec = CurveParameterContrastSpec::default();
    let prof_rep =
        compute_curve_parameter_contrasts(model.as_ref(), &datasets, &HookContext::default(), &cfg, &prof_spec, Some(&["LogEC50".to_owned()]))
            .unwrap();
    assert_eq!(prof_rep.contrasts.len(), 1);
    assert!(prof_rep.has_shared_nuisance_parameters);
    let c_prof = &prof_rep.contrasts[0];
    assert_eq!(c_prof.ci_method, ContrastCiMethod::ProfileLikelihood);
    assert!(c_prof.non_parallel_warning.is_none());

    // 2. Joint-covariance Wald CI (prefer_profile_ci = false)
    let wald_spec = CurveParameterContrastSpec { prefer_profile_ci: false, ..CurveParameterContrastSpec::default() };
    let wald_rep =
        compute_curve_parameter_contrasts(model.as_ref(), &datasets, &HookContext::default(), &cfg, &wald_spec, Some(&["LogEC50".to_owned()]))
            .unwrap();
    let c_wald = &wald_rep.contrasts[0];
    assert_eq!(c_wald.ci_method, ContrastCiMethod::JointCovarianceWald);

    oracles.assert_case(
        "two_curve_4pl_shared_nuisance_logec50_contrast",
        &[
            ("delta_hat", ActualValue::from(c_prof.difference)),
            ("se_joint", ActualValue::from(c_prof.se_joint.unwrap())),
            ("wald_ci_lo", ActualValue::from(finite_bound(c_wald.ci_lower))),
            ("wald_ci_hi", ActualValue::from(finite_bound(c_wald.ci_upper))),
            ("profile_ci_lo", ActualValue::from(finite_bound(c_prof.ci_lower))),
            ("profile_ci_hi", ActualValue::from(finite_bound(c_prof.ci_upper))),
            ("fold_change_ratio", ActualValue::from(c_prof.fold_change_ratio.unwrap())),
            ("fold_change_profile_lo", ActualValue::from(finite_bound(c_prof.fold_change_ci_lower.unwrap()))),
            ("fold_change_profile_hi", ActualValue::from(finite_bound(c_prof.fold_change_ci_upper.unwrap()))),
            ("p_value_profile", ActualValue::from(c_prof.p_value_unadjusted.unwrap())),
            ("p_value_wald", ActualValue::from(c_wald.p_value_unadjusted.unwrap())),
        ],
    );
}

#[test]
fn d1_two_curve_mm_unshared_nuisance_km_contrast_matches_base_r_oracle() {
    let oracles = load_contrast_oracles();
    let xs = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];
    let y_a = [18.2, 31.5, 49.0, 65.4, 79.1, 87.6, 93.2, 96.0];
    let y_b = [11.1, 20.4, 34.8, 52.1, 69.5, 81.8, 89.4, 94.1];
    let datasets = vec![series_xy(0, "WT", &xs, &y_a), series_xy(1, "Mutant", &xs, &y_b)];

    let model = get_builtin_model("michaelis_menten").unwrap();
    // No shared parameters -> tests joint pooled residual variance (df = 16 - 4 = 12)
    let cfg = SolverConfig::default();

    let prof_rep = compute_curve_parameter_contrasts(
        model.as_ref(),
        &datasets,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["Km".to_owned()]),
    )
    .unwrap();
    assert!(!prof_rep.has_shared_nuisance_parameters);
    assert_eq!(prof_rep.joint_df, 12);
    let c_prof = &prof_rep.contrasts[0];
    assert_eq!(c_prof.ci_method, ContrastCiMethod::ProfileLikelihood);
    assert!(c_prof.fold_change_ratio.is_none());

    let wald_rep = compute_curve_parameter_contrasts(
        model.as_ref(),
        &datasets,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec { prefer_profile_ci: false, ..CurveParameterContrastSpec::default() },
        Some(&["Km".to_owned()]),
    )
    .unwrap();
    let c_wald = &wald_rep.contrasts[0];

    oracles.assert_case(
        "two_curve_mm_unshared_nuisance_km_contrast",
        &[
            ("delta_km", ActualValue::from(c_prof.difference)),
            ("se_joint_km", ActualValue::from(c_prof.se_joint.unwrap())),
            ("wald_ci_lo", ActualValue::from(finite_bound(c_wald.ci_lower))),
            ("wald_ci_hi", ActualValue::from(finite_bound(c_wald.ci_upper))),
            ("profile_ci_lo", ActualValue::from(finite_bound(c_prof.ci_lower))),
            ("profile_ci_hi", ActualValue::from(finite_bound(c_prof.ci_upper))),
            ("p_value_profile", ActualValue::from(c_prof.p_value_unadjusted.unwrap())),
        ],
    );
}

#[test]
fn d1_three_curve_4pl_pairwise_multiplicity_matches_base_r_oracle() {
    let oracles = load_contrast_oracles();
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let y_a = [5.2, 6.8, 11.4, 23.1, 46.5, 72.8, 88.2, 95.4, 98.1, 99.3];
    let y_b = [4.9, 5.4, 7.1, 12.6, 26.4, 51.8, 76.9, 90.3, 96.2, 98.7];
    let y_c = [5.1, 6.2, 9.5, 19.2, 41.0, 68.1, 85.4, 93.8, 97.6, 99.1];
    let datasets = vec![series_xy(0, "Control", &xs, &y_a), series_xy(1, "Drug B", &xs, &y_b), series_xy(2, "Drug C", &xs, &y_c)];

    let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let cfg = SolverConfig { parameter_rules: vec![shared_rule("Bottom"), shared_rule("Top"), shared_rule("HillSlope")], ..SolverConfig::default() };

    // Use joint-covariance Wald p-values here to match the Wald t p-values in R's oracle case 3.
    let all_holm = compute_curve_parameter_contrasts(
        model.as_ref(),
        &datasets,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec { family: CurveContrastFamily::AllPairs, adjustment: CurveContrastAdjustment::Holm, prefer_profile_ci: false },
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();
    assert_eq!(all_holm.family_size_per_parameter, 3);
    assert_eq!(all_holm.contrasts.len(), 3);

    let all_bh = compute_curve_parameter_contrasts(
        model.as_ref(),
        &datasets,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec {
            family: CurveContrastFamily::AllPairs,
            adjustment: CurveContrastAdjustment::BenjaminiHochbergFdr,
            prefer_profile_ci: false,
        },
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();

    let ctrl_holm = compute_curve_parameter_contrasts(
        model.as_ref(),
        &datasets,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec {
            family: CurveContrastFamily::VsControl { control_dataset_index: 0 },
            adjustment: CurveContrastAdjustment::Holm,
            prefer_profile_ci: false,
        },
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();
    assert_eq!(ctrl_holm.family_size_per_parameter, 2);
    assert_eq!(ctrl_holm.contrasts.len(), 2);

    oracles.assert_case(
        "three_curve_4pl_pairwise_multiplicity",
        &[
            ("d_ba", ActualValue::from(all_holm.contrasts[0].difference)),
            ("d_ca", ActualValue::from(all_holm.contrasts[1].difference)),
            ("d_cb", ActualValue::from(all_holm.contrasts[2].difference)),
            ("se_ba", ActualValue::from(all_holm.contrasts[0].se_joint.unwrap())),
            ("se_ca", ActualValue::from(all_holm.contrasts[1].se_joint.unwrap())),
            ("se_cb", ActualValue::from(all_holm.contrasts[2].se_joint.unwrap())),
            ("p_holm_ba", ActualValue::from(all_holm.contrasts[0].p_value_adjusted.unwrap())),
            ("p_holm_ca", ActualValue::from(all_holm.contrasts[1].p_value_adjusted.unwrap())),
            ("p_holm_cb", ActualValue::from(all_holm.contrasts[2].p_value_adjusted.unwrap())),
            ("p_bh_ba", ActualValue::from(all_bh.contrasts[0].p_value_adjusted.unwrap())),
            ("p_bh_ca", ActualValue::from(all_bh.contrasts[1].p_value_adjusted.unwrap())),
            ("p_bh_cb", ActualValue::from(all_bh.contrasts[2].p_value_adjusted.unwrap())),
            ("p_holm_ctrl_ba", ActualValue::from(ctrl_holm.contrasts[0].p_value_adjusted.unwrap())),
            ("p_holm_ctrl_ca", ActualValue::from(ctrl_holm.contrasts[1].p_value_adjusted.unwrap())),
        ],
    );
}

#[test]
fn d1_edge_cases_ambiguous_non_parallel_robust_and_non_finite() {
    let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();

    // 1. Ambiguous / flat second curve -> invalid contrast CI must be omitted (SP6.3)
    let xs = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0];
    let y_good = [5.0, 11.0, 48.0, 88.0, 97.5, 99.2];
    let y_flat = [10.0, 10.1, 9.9, 10.0, 10.1, 9.95];
    let ds_ambig = vec![series_xy(0, "Active", &xs, &y_good), series_xy(1, "Inactive", &xs, &y_flat)];
    let cfg_ambig = SolverConfig { identifiability_mode: Some(IdentifiabilityMode::IdentifyUnstableParameters), ..SolverConfig::default() };
    let rep_ambig = compute_curve_parameter_contrasts(
        model.as_ref(),
        &ds_ambig,
        &HookContext::default(),
        &cfg_ambig,
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();
    assert_eq!(rep_ambig.contrasts.len(), 1);
    assert_eq!(rep_ambig.contrasts[0].ci_method, ContrastCiMethod::Omitted);
    assert!(rep_ambig.contrasts[0].p_value_unadjusted.is_none());

    // 2. Non-parallel curves (HillSlope = 0.6 vs 2.4) -> explicit non-parallelism warning (SP6.2)
    let xs_np = [-9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let y_shallow: Vec<f64> = xs_np.iter().map(|&x| 5.0 + 95.0 / (1.0 + 10.0_f64.powf((-7.0 - x) * 0.6))).collect();
    let y_steep: Vec<f64> = xs_np.iter().map(|&x| 5.0 + 95.0 / (1.0 + 10.0_f64.powf((-6.5 - x) * 2.4))).collect();
    let ds_np = vec![series_xy(0, "Shallow", &xs_np, &y_shallow), series_xy(1, "Steep", &xs_np, &y_steep)];
    let rep_np = compute_curve_parameter_contrasts(
        model.as_ref(),
        &ds_np,
        &HookContext::default(),
        &SolverConfig::default(),
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();
    assert!(rep_np.contrasts[0].non_parallel_warning.is_some());
    assert!(rep_np.warnings.iter().any(|w| w.contains("Non-parallel")));

    // 3. Robust (Cauchy) regression omits contrast CIs cleanly
    let cfg_robust = SolverConfig { method: FitMethod::RobustCauchy, ..SolverConfig::default() };
    let rep_robust = compute_curve_parameter_contrasts(
        model.as_ref(),
        &ds_np,
        &HookContext::default(),
        &cfg_robust,
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();
    assert_eq!(rep_robust.contrasts[0].ci_method, ContrastCiMethod::Omitted);

    // 4. NaN / Inf inputs return typed error cleanly without panicking
    let bad_ds = vec![
        DatasetSeries {
            data_set_index: 0,
            label: "Bad".to_owned(),
            points: vec![DataPoint::xy(f64::NAN, 1.0), DataPoint::xy(f64::INFINITY, 2.0)],
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
        series_xy(1, "Good", &xs, &y_good),
    ];
    let bad_res = compute_curve_parameter_contrasts(
        model.as_ref(),
        &bad_ds,
        &HookContext::default(),
        &SolverConfig::default(),
        &CurveParameterContrastSpec::default(),
        None,
    );
    assert!(bad_res.is_err());
}

#[test]
fn result_sheet_leads_curve_comparison_with_parameter_difference_and_ci() {
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let y_a = [5.2, 6.8, 11.4, 23.1, 46.5, 72.8, 88.2, 95.4, 98.1, 99.3];
    let y_b = [4.9, 5.4, 7.1, 12.6, 26.4, 51.8, 76.9, 90.3, 96.2, 98.7];

    let mut xy = XyTable::new(SubcolumnMode::Single, 2, xs.len()).unwrap();
    xy.data_sets[0].title = "Control".to_owned();
    xy.data_sets[1].title = "Drug B".to_owned();
    for (r, &x) in xs.iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y_a[r]);
        xy.data_sets[1].cells[r][0] = Cell::number(y_b[r]);
    }
    let sheet = DataSheet::new("ds-1", "Dose-Response", TableArchetype::Xy(xy)).unwrap();

    let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl.parameter_rules = vec![shared_rule("Bottom"), shared_rule("Top"), shared_rule("HillSlope")];
    nl.comparison_question = Some(ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params: vec!["LogEC50".to_owned()] });
    nl.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
    nl.parameter_contrasts = Some(CurveParameterContrastSpec::default());

    let spec = AnalysisSpec::new("res-1", "ds-1", AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
    let res = execute_nonlinear_analysis(&spec, &nl, &sheet, &HookContext::default()).unwrap();

    // 1. Dedicated Parameter Contrasts tab exists with MultipleComparisons kind
    let contrast_tab = res.tabs.iter().find(|t| t.id == "curve_parameter_contrasts").expect("curve_parameter_contrasts tab");
    assert_eq!(contrast_tab.kind, ResultTabKind::MultipleComparisons);
    assert!(contrast_tab.column_headers.iter().any(|h| h.contains("Fold-change ratio")));

    // 2. model_comparison_f LEADS with Estimated LogEC50 difference and CI before Null hypothesis / F / P
    let cmp_tab = res.tabs.iter().find(|t| t.id == "model_comparison_f").expect("model_comparison_f tab");
    assert!(
        cmp_tab.row_labels[0].starts_with("Estimated LogEC50 difference"),
        "expected model_comparison_f to lead with parameter difference, got {:?}",
        cmp_tab.row_labels
    );
    assert!(cmp_tab.row_labels[1].contains("CI (Profile likelihood (joint))"));
    assert!(matches!(cmp_tab.rows[1][0], ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) }));
    assert!(cmp_tab.row_labels.iter().any(|l| l.starts_with("Fold-change ratio")));
}

#[test]
fn curve_contrasts_cancellation_and_all_pairs_cap() {
    use std::sync::atomic::AtomicBool;
    use curvebook_fit::{DataPoint, DatasetSeries, SolverConfig, compute_curve_parameter_contrasts_cancellable, get_builtin_model};

    let model = get_builtin_model("exponential_growth").expect("exponential_growth");
    let ds = |idx: usize, scale: f64| DatasetSeries {
        data_set_index: idx,
        label: format!("DS{idx}"),
        column_title_value: None,
        points: (0..6).map(|i| DataPoint::xy(i as f64, scale * (0.2 * i as f64).exp())).collect(),
        unknowns_x: Vec::new(),
        unknowns_y: Vec::new(),
        is_pre_summarized: false,
    };
    let datasets = vec![ds(0, 1.0), ds(1, 2.0)];
    let cancel = AtomicBool::new(true);
    let err = compute_curve_parameter_contrasts_cancellable(
        model.as_ref(),
        &datasets,
        &HookContext::default(),
        &SolverConfig::default(),
        &CurveParameterContrastSpec::default(),
        None,
        Some(&cancel),
    )
    .expect_err("cancelled contrast must abort");
    assert!(matches!(err, curvebook_fit::FitError::Cancelled));

    // CB-787: AllPairs cap rejects huge dataset counts cleanly without OOM.
    let many_datasets: Vec<DatasetSeries> = (0..70).map(|i| ds(i, 1.0 + 0.01 * i as f64)).collect();
    let cap_err = compute_curve_parameter_contrasts_cancellable(
        model.as_ref(),
        &many_datasets,
        &HookContext::default(),
        &SolverConfig::default(),
        &CurveParameterContrastSpec::default(),
        None,
        None,
    )
    .expect_err("70 datasets AllPairs (2415 pairs) must be capped");
    assert!(matches!(cap_err, curvebook_fit::FitError::InvalidParameter { name: "parameter_contrasts", .. }));
}

#[test]
fn poisson_multi_dataset_pre_summarized_suppresses_ll_and_gof() {
    use curvebook_doc::FitMethod;
    use curvebook_fit::{DataPoint, DatasetSeries, SolverConfig, fit_nonlinear, get_builtin_model};

    // CB-709 & CB-711: pre-summarized multi-dataset Poisson fit suppresses poisson_ll/poisson_gof
    // and computes finite Hougaard skewness scaled by rep_n.
    let model = get_builtin_model("exponential_growth").expect("exponential_growth");
    let make_ds = |idx: usize, y0: f64| DatasetSeries {
        data_set_index: idx,
        label: format!("PreSum{idx}"),
        column_title_value: None,
        points: (0..6)
            .map(|i| {
                let x = i as f64;
                let y = y0 * (0.25 * x).exp();
                let mut pt = DataPoint::xy(x, y);
                pt.sd = Some(0.5);
                pt.n = Some(5.0);
                pt
            })
            .collect(),
        unknowns_x: Vec::new(),
        unknowns_y: Vec::new(),
        is_pre_summarized: true,
    };
    let datasets = vec![make_ds(0, 10.0), make_ds(1, 20.0)];
    let cfg = SolverConfig { method: FitMethod::PoissonDeviance, compute_hougaard: true, ..SolverConfig::default() };
    let res = fit_nonlinear(model.as_ref(), &datasets, &HookContext::default(), &cfg).expect("poisson fit");
    assert!(res.poisson_gof.is_none(), "overall poisson_gof must be None for pre-summarized datasets");
    for d in &res.datasets {
        assert!(d.poisson_ll.is_none(), "per-dataset poisson_ll must be None for pre-summarized dataset");
        assert!(d.poisson_gof.is_none(), "per-dataset poisson_gof must be None for pre-summarized dataset");
    }
}
