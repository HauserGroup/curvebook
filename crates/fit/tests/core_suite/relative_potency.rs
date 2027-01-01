//! Independent D1 oracle, scale-invariance, sign-convention, and degenerate-case tests
//! for relative potency ratios, Fieller (1954) exact ratio CIs, reparameterized
//! profile-likelihood ratio CIs, and joint extra-SS parallelism diagnostics (`R39.35`).
//!
//! Oracle case file:
//! - `crates/fit/tests/oracles/relative_potency.json` (generated via base R 4.6.1
//!   `stats::{nls, confint, vcov, anova, qt, pt}` in `crates/fit/tests/reference/relative_potency_oracles.R`)

use crate::common::{dsl_compile, series_xy};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, CiBound, CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, DataSheet,
    FitMethod, IdentifiabilityMode, NonlinearFitSpec, ParameterRule, ParameterScope, PotencyRatioDirection, ResultTabKind, SubcolumnMode,
    TableArchetype, XyTable,
};
use curvebook_fit::library::get_builtin_model;
use curvebook_fit::result::execute_nonlinear_analysis;
use curvebook_fit::solver::{ContrastCiMethod, PotencyScaleKind, SolverConfig, classify_potency_parameter, compute_curve_parameter_contrasts};
use curvebook_fit::types::HookContext;
use curvebook_testkit::oracle::{ActualValue, CaseFile};
use curvebook_testkit::{assert_approx_eq, scalar, scalar_opt};

fn load_rp_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/relative_potency.json", include_str!("../oracles/relative_potency.json"))
        .expect("valid relative_potency.json")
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

fn make_xy_sheet(id: &str, xs: &[f64], ys_a: &[f64], ys_b: &[f64], label_a: &str, label_b: &str) -> DataSheet {
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, xs.len()).unwrap();
    xy.data_sets[0].title = label_a.to_owned();
    xy.data_sets[1].title = label_b.to_owned();
    for (r, &x) in xs.iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(ys_a[r]);
        xy.data_sets[1].cells[r][0] = Cell::number(ys_b[r]);
    }
    DataSheet::new(id, "Dose-Response", TableArchetype::Xy(xy)).unwrap()
}

#[test]
fn d1_relative_potency_profile_fieller_and_scale_invariance_match_base_r_oracle() {
    let oracles = load_rp_oracles();
    let case_id = "fourpl_shared_nuisance_potency_ratio_scale_invariant";
    let case = oracles.case(case_id).unwrap();
    let x_conc = case.input_f64_vec(&oracles.file, "x_conc").unwrap();
    let x_log: Vec<f64> = x_conc.iter().map(|x| x.log10()).collect();
    let y_a = case.input_f64_vec(&oracles.file, "y_a").unwrap();
    let y_b = case.input_f64_vec(&oracles.file, "y_b").unwrap();

    let ds_lin = vec![series_xy(0, "Reference A", &x_conc, &y_a), series_xy(1, "Test B", &x_conc, &y_b)];
    let ds_log = vec![series_xy(0, "Reference A", &x_log, &y_a), series_xy(1, "Test B", &x_log, &y_b)];

    let model_lin = get_builtin_model("agonist_vs_response_4pl").unwrap();
    let model_log = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let cfg = SolverConfig { parameter_rules: vec![shared_rule("Bottom"), shared_rule("Top"), shared_rule("HillSlope")], ..SolverConfig::default() };

    // 1. Linear concentration EC50: profile-likelihood ratio CI (default prefer_profile_ci = true)
    let lin_prof = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_lin,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    assert!(lin_prof.slope_shared_by_constraint);
    let c_lin_prof = &lin_prof.contrasts[0];
    assert_eq!(c_lin_prof.potency_scale, Some(PotencyScaleKind::LinearConcentration));
    assert_eq!(c_lin_prof.ratio_ci_method, Some(ContrastCiMethod::ProfileLikelihood));

    // 2. Linear concentration EC50: Fieller (1954) exact ratio CI (prefer_profile_ci = false)
    let lin_fieller_rp = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_lin,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec {
            prefer_profile_ci: false,
            potency_ratio_direction: PotencyRatioDirection::RelativePotencyAOverB,
            ..CurveParameterContrastSpec::default()
        },
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    let c_lin_fieller_rp = &lin_fieller_rp.contrasts[0];
    assert_eq!(c_lin_fieller_rp.ratio_ci_method, Some(ContrastCiMethod::Fieller));

    let lin_fieller_fc = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_lin,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec {
            prefer_profile_ci: false,
            potency_ratio_direction: PotencyRatioDirection::FoldChangeBOverA,
            ..CurveParameterContrastSpec::default()
        },
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    let c_lin_fieller_fc = &lin_fieller_fc.contrasts[0];
    assert_eq!(c_lin_fieller_fc.ratio_ci_method, Some(ContrastCiMethod::Fieller));

    oracles.assert_case(
        case_id,
        &[
            ("ec50_a", ActualValue::from(c_lin_prof.estimate_a)),
            ("ec50_b", ActualValue::from(c_lin_prof.estimate_b)),
            ("rp_est", ActualValue::from(c_lin_prof.relative_potency.unwrap())),
            ("fc_est", ActualValue::from(c_lin_prof.fold_change_ratio.unwrap())),
            ("rp_profile_lo", ActualValue::from(finite_bound(c_lin_prof.relative_potency_ci_lower.unwrap()))),
            ("rp_profile_hi", ActualValue::from(finite_bound(c_lin_prof.relative_potency_ci_upper.unwrap()))),
            ("fc_profile_lo", ActualValue::from(finite_bound(c_lin_prof.fold_change_ci_lower.unwrap()))),
            ("fc_profile_hi", ActualValue::from(finite_bound(c_lin_prof.fold_change_ci_upper.unwrap()))),
            ("rp_fieller_lo", ActualValue::from(finite_bound(c_lin_fieller_rp.relative_potency_ci_lower.unwrap()))),
            ("rp_fieller_hi", ActualValue::from(finite_bound(c_lin_fieller_rp.relative_potency_ci_upper.unwrap()))),
            ("fc_fieller_lo", ActualValue::from(finite_bound(c_lin_fieller_fc.fold_change_ci_lower.unwrap()))),
            ("fc_fieller_hi", ActualValue::from(finite_bound(c_lin_fieller_fc.fold_change_ci_upper.unwrap()))),
            ("fieller_g_rp", ActualValue::from(c_lin_fieller_rp.fieller_g.unwrap())),
            ("fieller_g_fc", ActualValue::from(c_lin_fieller_fc.fieller_g.unwrap())),
            ("joint_df", ActualValue::from(lin_prof.joint_df as i64)),
        ],
    );

    // 3. Scale invariance: LogEC50 on log10(X) vs EC50 on linear X must match to 1e-5 relative
    let log_prof = compute_curve_parameter_contrasts(
        model_log.as_ref(),
        &ds_log,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();
    let c_log_prof = &log_prof.contrasts[0];
    assert_eq!(c_log_prof.potency_scale, Some(PotencyScaleKind::Log10Concentration));
    assert_eq!(c_log_prof.ratio_ci_method, Some(ContrastCiMethod::ProfileLikelihood));

    assert_approx_eq(c_lin_prof.relative_potency.unwrap(), c_log_prof.relative_potency.unwrap(), 0.0, 1e-5, "scale invariance RP");
    assert_approx_eq(c_lin_prof.fold_change_ratio.unwrap(), c_log_prof.fold_change_ratio.unwrap(), 0.0, 1e-5, "scale invariance FC");
    assert_approx_eq(
        finite_bound(c_lin_prof.relative_potency_ci_lower.unwrap()),
        finite_bound(c_log_prof.relative_potency_ci_lower.unwrap()),
        0.0,
        1e-5,
        "scale invariance RP profile CI lower",
    );
    assert_approx_eq(
        finite_bound(c_lin_prof.relative_potency_ci_upper.unwrap()),
        finite_bound(c_log_prof.relative_potency_ci_upper.unwrap()),
        0.0,
        1e-5,
        "scale invariance RP profile CI upper",
    );
    assert_approx_eq(
        finite_bound(c_lin_prof.fold_change_ci_lower.unwrap()),
        finite_bound(c_log_prof.fold_change_ci_lower.unwrap()),
        0.0,
        1e-5,
        "scale invariance FC profile CI lower",
    );
    assert_approx_eq(
        finite_bound(c_lin_prof.fold_change_ci_upper.unwrap()),
        finite_bound(c_log_prof.fold_change_ci_upper.unwrap()),
        0.0,
        1e-5,
        "scale invariance FC profile CI upper",
    );

    // Also verify scale invariance holds at molar/nanomolar concentration scale (1e-9 M, Pitfall #22).
    let x_molar: Vec<f64> = x_conc.iter().map(|&c| c * 1e-9).collect();
    let x_log_molar: Vec<f64> = x_molar.iter().map(|x| x.log10()).collect();
    let ds_lin_nm = vec![series_xy(0, "Ref nM", &x_molar, &y_a), series_xy(1, "Test nM", &x_molar, &y_b)];
    let ds_log_nm = vec![series_xy(0, "Ref nM", &x_log_molar, &y_a), series_xy(1, "Test nM", &x_log_molar, &y_b)];
    let lin_nm = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_lin_nm,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    let log_nm = compute_curve_parameter_contrasts(
        model_log.as_ref(),
        &ds_log_nm,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();
    assert_approx_eq(
        lin_nm.contrasts[0].relative_potency.unwrap(),
        log_nm.contrasts[0].relative_potency.unwrap(),
        0.0,
        1e-5,
        "nanomolar scale invariance RP",
    );
    assert_approx_eq(
        finite_bound(lin_nm.contrasts[0].relative_potency_ci_lower.unwrap()),
        finite_bound(log_nm.contrasts[0].relative_potency_ci_lower.unwrap()),
        0.0,
        1e-5,
        "nanomolar scale invariance RP profile CI lower",
    );
    assert_approx_eq(
        finite_bound(lin_nm.contrasts[0].relative_potency_ci_upper.unwrap()),
        finite_bound(log_nm.contrasts[0].relative_potency_ci_upper.unwrap()),
        0.0,
        1e-5,
        "nanomolar scale invariance RP profile CI upper",
    );
}

#[test]
fn d1_high_uncertainty_linear_4pl_separates_profile_and_fieller_cis_and_is_scale_invariant() {
    let oracles = load_rp_oracles();
    let case_id = "fourpl_linear_high_uncertainty_fieller_asymmetry";
    let case = oracles.case(case_id).unwrap();
    let x_conc = case.input_f64_vec(&oracles.file, "x_conc").unwrap();
    let x_log: Vec<f64> = x_conc.iter().map(|x| x.log10()).collect();
    let y_a = case.input_f64_vec(&oracles.file, "y_a").unwrap();
    let y_b = case.input_f64_vec(&oracles.file, "y_b").unwrap();

    let ds_lin = vec![series_xy(0, "Ref A", &x_conc, &y_a), series_xy(1, "Test B", &x_conc, &y_b)];
    let ds_log = vec![series_xy(0, "Ref A", &x_log, &y_a), series_xy(1, "Test B", &x_log, &y_b)];
    let model_lin = get_builtin_model("agonist_vs_response_4pl").unwrap();
    let model_log = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let cfg = SolverConfig { parameter_rules: vec![shared_rule("Bottom"), shared_rule("Top"), shared_rule("HillSlope")], ..SolverConfig::default() };

    let prof_lin = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_lin,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    let fieller_rp = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_lin,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec {
            prefer_profile_ci: false,
            potency_ratio_direction: PotencyRatioDirection::RelativePotencyAOverB,
            ..CurveParameterContrastSpec::default()
        },
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    let fieller_fc = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_lin,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec {
            prefer_profile_ci: false,
            potency_ratio_direction: PotencyRatioDirection::FoldChangeBOverA,
            ..CurveParameterContrastSpec::default()
        },
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    let prof_log = compute_curve_parameter_contrasts(
        model_log.as_ref(),
        &ds_log,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();

    let cp = &prof_lin.contrasts[0];
    let cf_rp = &fieller_rp.contrasts[0];
    let cf_fc = &fieller_fc.contrasts[0];
    assert_eq!(cp.ratio_ci_method, Some(ContrastCiMethod::ProfileLikelihood));
    assert_eq!(cf_rp.ratio_ci_method, Some(ContrastCiMethod::Fieller));
    assert_eq!(cf_fc.ratio_ci_method, Some(ContrastCiMethod::Fieller));
    assert_eq!(fieller_rp.ratio_ci_method_counts(), (0, 0, 1, 0));

    oracles.assert_case(
        case_id,
        &[
            ("ec50_a", ActualValue::from(cp.estimate_a)),
            ("ec50_b", ActualValue::from(cp.estimate_b)),
            ("rp_est", ActualValue::from(cp.relative_potency.unwrap())),
            ("fc_est", ActualValue::from(cp.fold_change_ratio.unwrap())),
            ("rp_profile_lo", ActualValue::from(finite_bound(cp.relative_potency_ci_lower.unwrap()))),
            ("rp_profile_hi", ActualValue::from(finite_bound(cp.relative_potency_ci_upper.unwrap()))),
            ("fc_profile_lo", ActualValue::from(finite_bound(cp.fold_change_ci_lower.unwrap()))),
            ("fc_profile_hi", ActualValue::from(finite_bound(cp.fold_change_ci_upper.unwrap()))),
            ("rp_fieller_lo", ActualValue::from(finite_bound(cf_rp.relative_potency_ci_lower.unwrap()))),
            ("rp_fieller_hi", ActualValue::from(finite_bound(cf_rp.relative_potency_ci_upper.unwrap()))),
            ("fc_fieller_lo", ActualValue::from(finite_bound(cf_fc.fold_change_ci_lower.unwrap()))),
            ("fc_fieller_hi", ActualValue::from(finite_bound(cf_fc.fold_change_ci_upper.unwrap()))),
            ("fieller_g_rp", ActualValue::from(cf_rp.fieller_g.unwrap())),
            ("fieller_g_fc", ActualValue::from(cf_fc.fieller_g.unwrap())),
            ("joint_df", ActualValue::from(prof_lin.joint_df as i64)),
        ],
    );

    // Even under high curvature (g ~ 0.25), reparameterized profile CI on EC50 matches LogEC50 to 1e-5 relative!
    let cpl = &prof_log.contrasts[0];
    assert_approx_eq(
        finite_bound(cp.relative_potency_ci_lower.unwrap()),
        finite_bound(cpl.relative_potency_ci_lower.unwrap()),
        0.0,
        1e-5,
        "high-uncertainty scale invariance RP profile lower",
    );
    assert_approx_eq(
        finite_bound(cp.relative_potency_ci_upper.unwrap()),
        finite_bound(cpl.relative_potency_ci_upper.unwrap()),
        0.0,
        1e-5,
        "high-uncertainty scale invariance RP profile upper",
    );
}

#[test]
fn d1_unbounded_fieller_g_ge_1_emits_open_bounds_and_explicit_diagnostic() {
    let oracles = load_rp_oracles();
    let case_id = "fourpl_linear_unbounded_fieller_g_ge_1";
    let case = oracles.case(case_id).unwrap();
    let x_conc = case.input_f64_vec(&oracles.file, "x_conc").unwrap();
    let y_a = case.input_f64_vec(&oracles.file, "y_a").unwrap();
    let y_b = case.input_f64_vec(&oracles.file, "y_b").unwrap();

    let ds_lin = vec![series_xy(0, "Noisy A", &x_conc, &y_a), series_xy(1, "Noisy B", &x_conc, &y_b)];
    let model_lin = get_builtin_model("agonist_vs_response_4pl").unwrap();
    let cfg = SolverConfig { parameter_rules: vec![shared_rule("Bottom"), shared_rule("Top"), shared_rule("HillSlope")], ..SolverConfig::default() };

    let rep_rp = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_lin,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec {
            prefer_profile_ci: false,
            potency_ratio_direction: PotencyRatioDirection::RelativePotencyAOverB,
            ..CurveParameterContrastSpec::default()
        },
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    let rep_fc = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_lin,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec {
            prefer_profile_ci: false,
            potency_ratio_direction: PotencyRatioDirection::FoldChangeBOverA,
            ..CurveParameterContrastSpec::default()
        },
        Some(&["EC50".to_owned()]),
    )
    .unwrap();

    let c_rp = &rep_rp.contrasts[0];
    let c_fc = &rep_fc.contrasts[0];
    assert_eq!(c_rp.ratio_ci_method, Some(ContrastCiMethod::Fieller));
    assert_eq!(c_rp.relative_potency_ci_lower, Some(CiBound::Open));
    assert_eq!(c_rp.relative_potency_ci_upper, Some(CiBound::Open));
    assert_eq!(c_fc.fold_change_ci_lower, Some(CiBound::Open));
    assert_eq!(c_fc.fold_change_ci_upper, Some(CiBound::Open));
    assert!(
        c_rp.ratio_ci_note.as_deref().is_some_and(|n| n.contains("unbounded") && n.contains("g >= 1")),
        "expected explicit unbounded Fieller diagnostic, got {:?}",
        c_rp.ratio_ci_note
    );

    let rp_bounded = matches!((c_rp.relative_potency_ci_lower, c_rp.relative_potency_ci_upper), (Some(CiBound::Finite(_)), Some(CiBound::Finite(_))));
    let fc_bounded = matches!((c_fc.fold_change_ci_lower, c_fc.fold_change_ci_upper), (Some(CiBound::Finite(_)), Some(CiBound::Finite(_))));

    oracles.assert_case(
        case_id,
        &[
            ("ec50_a", ActualValue::from(c_rp.estimate_a)),
            ("ec50_b", ActualValue::from(c_rp.estimate_b)),
            ("rp_est", ActualValue::from(c_rp.relative_potency.unwrap())),
            ("fc_est", ActualValue::from(c_rp.fold_change_ratio.unwrap())),
            ("fieller_g_rp", ActualValue::from(c_rp.fieller_g.unwrap())),
            ("fieller_g_fc", ActualValue::from(c_fc.fieller_g.unwrap())),
            ("fieller_rp_bounded", ActualValue::from(rp_bounded)),
            ("fieller_fc_bounded", ActualValue::from(fc_bounded)),
        ],
    );
}

#[test]
fn d1_pec50_and_pic50_sign_convention_reports_higher_p_value_as_more_potent() {
    let oracles = load_rp_oracles();
    let case_id = "fourpl_pec50_sign_and_asymmetric_ci";
    let case = oracles.case(case_id).unwrap();
    let x_log = case.input_f64_vec(&oracles.file, "x_log").unwrap();
    let y_a = case.input_f64_vec(&oracles.file, "y_a").unwrap();
    let y_b = case.input_f64_vec(&oracles.file, "y_b").unwrap();

    let model_pec50 = dsl_compile("Y = Bottom + (Top - Bottom) / (1 + 10^((-pEC50 - X) * HillSlope))");
    let ds = vec![series_xy(0, "Ref pEC50=7", &x_log, &y_a), series_xy(1, "Test pEC50=8", &x_log, &y_b)];
    let cfg = SolverConfig {
        parameter_rules: vec![
            ParameterRule {
                name: "Bottom".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: Some(5.0),
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: "Top".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: Some(100.0),
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: "HillSlope".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: Some(1.0),
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: "pEC50".to_owned(),
                scope: ParameterScope::Local,
                initial_override: Some(7.5),
                lower_bound: None,
                upper_bound: None,
            },
        ],
        ..SolverConfig::default()
    };

    let prof_rep = compute_curve_parameter_contrasts(
        &model_pec50,
        &ds,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["pEC50".to_owned()]),
    )
    .unwrap();
    let wald_rep = compute_curve_parameter_contrasts(
        &model_pec50,
        &ds,
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec { prefer_profile_ci: false, ..CurveParameterContrastSpec::default() },
        Some(&["pEC50".to_owned()]),
    )
    .unwrap();

    let cp = &prof_rep.contrasts[0];
    let cw = &wald_rep.contrasts[0];
    assert_eq!(cp.potency_scale, Some(PotencyScaleKind::NegLog10Concentration));
    assert_eq!(cp.ratio_ci_method, Some(ContrastCiMethod::ProfileLikelihood));
    assert_eq!(cw.ratio_ci_method, Some(ContrastCiMethod::JointCovarianceWald));
    // Curve B (pEC50 ~ 8) is ~10x MORE potent than Curve A (pEC50 ~ 7) => RP ~ 10, FC ~ 0.1
    assert!(cp.relative_potency.unwrap() > 9.0 && cp.relative_potency.unwrap() < 11.0);
    assert!(cp.fold_change_ratio.unwrap() > 0.09 && cp.fold_change_ratio.unwrap() < 0.11);

    oracles.assert_case(
        case_id,
        &[
            ("pec50_a", ActualValue::from(cp.estimate_a)),
            ("pec50_b", ActualValue::from(cp.estimate_b)),
            ("delta_pec50", ActualValue::from(cp.difference)),
            ("rp_est", ActualValue::from(cp.relative_potency.unwrap())),
            ("rp_profile_lo", ActualValue::from(finite_bound(cp.relative_potency_ci_lower.unwrap()))),
            ("rp_profile_hi", ActualValue::from(finite_bound(cp.relative_potency_ci_upper.unwrap()))),
            ("rp_wald_lo", ActualValue::from(finite_bound(cw.relative_potency_ci_lower.unwrap()))),
            ("rp_wald_hi", ActualValue::from(finite_bound(cw.relative_potency_ci_upper.unwrap()))),
            ("fc_est", ActualValue::from(cp.fold_change_ratio.unwrap())),
            ("fc_profile_lo", ActualValue::from(finite_bound(cp.fold_change_ci_lower.unwrap()))),
            ("fc_profile_hi", ActualValue::from(finite_bound(cp.fold_change_ci_upper.unwrap()))),
            ("fc_wald_lo", ActualValue::from(finite_bound(cw.fold_change_ci_lower.unwrap()))),
            ("fc_wald_hi", ActualValue::from(finite_bound(cw.fold_change_ci_upper.unwrap()))),
        ],
    );

    // Also verify pIC50 inhibition curve with exact pIC50_A = 7.0, pIC50_B = 8.0 + tiny deterministic noise
    let model_pic50 = dsl_compile("Y = Bottom + (Top - Bottom) / (1 + 10^((X + pIC50) * HillSlope))");
    let noise = [0.2, -0.15, 0.1, -0.2, 0.15, -0.1, 0.2, -0.15, 0.1, -0.2, 0.15];
    let y_inh_a: Vec<f64> = x_log.iter().zip(noise).map(|(&x, e)| 5.0 + 95.0 / (1.0 + 10.0_f64.powf(x + 7.0)) + e).collect();
    let y_inh_b: Vec<f64> = x_log.iter().zip(noise).map(|(&x, e)| 5.0 + 95.0 / (1.0 + 10.0_f64.powf(x + 8.0)) - e).collect();
    let ds_inh = vec![series_xy(0, "Inh A", &x_log, &y_inh_a), series_xy(1, "Inh B", &x_log, &y_inh_b)];
    let cfg_inh = SolverConfig {
        parameter_rules: vec![
            ParameterRule {
                name: "Bottom".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: Some(5.0),
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: "Top".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: Some(100.0),
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: "HillSlope".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: Some(1.0),
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: "pIC50".to_owned(),
                scope: ParameterScope::Local,
                initial_override: Some(7.5),
                lower_bound: None,
                upper_bound: None,
            },
        ],
        ..SolverConfig::default()
    };
    let rep_inh = compute_curve_parameter_contrasts(
        &model_pic50,
        &ds_inh,
        &HookContext::default(),
        &cfg_inh,
        &CurveParameterContrastSpec::default(),
        Some(&["pIC50".to_owned()]),
    )
    .unwrap();
    let ci = &rep_inh.contrasts[0];
    assert_eq!(ci.potency_scale, Some(PotencyScaleKind::NegLog10Concentration));
    assert_approx_eq(ci.relative_potency.unwrap(), 10.0, 0.2, 0.02, "pIC50 B=8 vs A=7 -> RP ~ 10");
    assert_approx_eq(ci.fold_change_ratio.unwrap(), 0.1, 0.005, 0.02, "pIC50 B=8 vs A=7 -> FC ~ 0.1");
}

#[test]
fn d1_parallelism_f_test_and_partial_agonist_asymptote_diagnostics_match_base_r_oracle() {
    let oracles = load_rp_oracles();
    let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();

    // 1. Non-parallel slopes (Case 5): joint extra-SS F-test rejects parallelism + slope warning emitted
    let c5_id = "fourpl_unshared_parallelism_f_test_non_parallel";
    let c5 = oracles.case(c5_id).unwrap();
    let c5_x = c5.input_f64_vec(&oracles.file, "x_log").unwrap();
    let c5_ya = c5.input_f64_vec(&oracles.file, "y_a").unwrap();
    let c5_yb = c5.input_f64_vec(&oracles.file, "y_b").unwrap();
    let ds5 = vec![series_xy(0, "Shallow", &c5_x, &c5_ya), series_xy(1, "Steep", &c5_x, &c5_yb)];

    let rep5 = compute_curve_parameter_contrasts(
        model.as_ref(),
        &ds5,
        &HookContext::default(),
        &SolverConfig::default(),
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();
    assert!(!rep5.slope_shared_by_constraint);
    let f5 = rep5.parallelism_f_test.as_ref().expect("expected joint parallelism F-test");
    assert!(!f5.parallel_at_alpha);
    assert!(rep5.contrasts[0].non_parallel_warning.is_some());

    // Fetch HillSlope estimates from full contrast to verify match with R
    let rep5_all = compute_curve_parameter_contrasts(
        model.as_ref(),
        &ds5,
        &HookContext::default(),
        &SolverConfig::default(),
        &CurveParameterContrastSpec { include_parallelism_test: false, prefer_profile_ci: false, ..CurveParameterContrastSpec::default() },
        Some(&["HillSlope".to_owned()]),
    )
    .unwrap();
    assert!(rep5_all.parallelism_f_test.is_none(), "include_parallelism_test = false must suppress F-test");

    oracles.assert_case(
        c5_id,
        &[
            ("f_stat", ActualValue::from(f5.f_stat)),
            ("df_num", ActualValue::from(f5.df_num as i64)),
            ("df_den", ActualValue::from(f5.df_den as i64)),
            ("p_parallel", ActualValue::from(f5.p_value)),
            ("hill_a", ActualValue::from(rep5_all.contrasts[0].estimate_a)),
            ("hill_b", ActualValue::from(rep5_all.contrasts[0].estimate_b)),
        ],
    );

    // 2. Parallel slopes + partial-agonist Top asymptote mismatch (Case 6)
    let c6_id = "fourpl_unshared_parallelism_f_test_parallel_and_partial_agonist";
    let c6 = oracles.case(c6_id).unwrap();
    let c6_x = c6.input_f64_vec(&oracles.file, "x_log").unwrap();
    let c6_ya = c6.input_f64_vec(&oracles.file, "y_a").unwrap();
    let c6_yb = c6.input_f64_vec(&oracles.file, "y_b").unwrap();
    let ds6 = vec![series_xy(0, "Full Agonist", &c6_x, &c6_ya), series_xy(1, "Partial Agonist", &c6_x, &c6_yb)];

    let rep6 = compute_curve_parameter_contrasts(
        model.as_ref(),
        &ds6,
        &HookContext::default(),
        &SolverConfig::default(),
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();
    let f6 = rep6.parallelism_f_test.as_ref().expect("expected joint parallelism F-test for parallel curves");
    assert!(f6.parallel_at_alpha, "expected parallel_at_alpha=true for parallel slopes, got p={}", f6.p_value);
    assert!(rep6.contrasts[0].non_parallel_warning.is_none());
    assert!(rep6.contrasts[0].asymptote_mismatch_warning.is_some(), "expected distinct asymptote mismatch warning for partial vs full agonist");

    let rep6_top = compute_curve_parameter_contrasts(
        model.as_ref(),
        &ds6,
        &HookContext::default(),
        &SolverConfig::default(),
        &CurveParameterContrastSpec { include_parallelism_test: false, prefer_profile_ci: false, ..CurveParameterContrastSpec::default() },
        Some(&["Top".to_owned()]),
    )
    .unwrap();

    oracles.assert_case(
        c6_id,
        &[
            ("f_stat", ActualValue::from(f6.f_stat)),
            ("df_num", ActualValue::from(f6.df_num as i64)),
            ("df_den", ActualValue::from(f6.df_den as i64)),
            ("p_parallel", ActualValue::from(f6.p_value)),
            ("top_a", ActualValue::from(rep6_top.contrasts[0].estimate_a)),
            ("top_b", ActualValue::from(rep6_top.contrasts[0].estimate_b)),
            ("p_top_wald", ActualValue::from(rep6_top.contrasts[0].p_value_unadjusted.unwrap())),
        ],
    );

    // 3. Combined non-parallel slopes AND mismatched asymptotes -> BOTH distinct checklist items in ResultSheet
    let y_both_a = &c5_ya; // HillSlope ~ 0.75, Top ~ 100
    let y_both_b: Vec<f64> = c5_yb.iter().map(|&y| 5.0 + 0.5 * (y - 5.0)).collect(); // HillSlope ~ 1.83, Top ~ 52.5
    let sheet_both = make_xy_sheet("ds-both-warn", &c5_x, y_both_a, &y_both_b, "Full Shallow", "Partial Steep");
    let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl.parameter_contrasts = Some(CurveParameterContrastSpec::default());
    let spec = AnalysisSpec::new("res-both-warn", "ds-both-warn", AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
    let res = execute_nonlinear_analysis(&spec, &nl, &sheet_both, &HookContext::default()).unwrap();

    let slope_item = res.checklist.iter().find(|c| c.assumption == "Curve parallelism").expect("distinct Curve parallelism checklist item");
    assert_eq!(slope_item.status, ChecklistStatus::Warn);
    let asymp_item =
        res.checklist.iter().find(|c| c.assumption == "Curve asymptote compatibility").expect("distinct Curve asymptote compatibility item");
    assert_eq!(asymp_item.status, ChecklistStatus::Warn);
    assert!(scalar_opt(&res, "contrast_parallelism_f_p", None).is_some());
    assert!(scalar_opt(&res, "contrast_parallelism_f_stat", None).is_some());
    assert_eq!(scalar_opt(&res, "contrast_non_parallel_count", None), Some(1.0));
    assert_eq!(scalar_opt(&res, "contrast_asymptote_mismatch_count", None), Some(1.0));
}

#[test]
fn degenerate_and_hostile_relative_potency_edge_cases() {
    // 1. Negative or zero linear EC50 -> ratio omitted with clear diagnostic reason, zero NaN/Inf panic
    let model_ec50_custom = dsl_compile("Y = Bottom + (Top - Bottom) * X / (EC50 + X)");
    let xs = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0];
    // Curve A with negative EC50 (-0.5) so Y decreases slightly below Top for X > 0.5; Curve B with EC50 = 10
    let y_neg_a: Vec<f64> = xs.iter().enumerate().map(|(i, &x)| 5.0 + 95.0 * x / (-0.4 + x) + if i % 2 == 0 { 0.3 } else { -0.3 }).collect();
    let y_pos_b: Vec<f64> = xs.iter().enumerate().map(|(i, &x)| 5.0 + 95.0 * x / (10.0 + x) + if i % 2 == 0 { -0.3 } else { 0.3 }).collect();
    let ds_neg = vec![series_xy(0, "NegEC50", &xs, &y_neg_a), series_xy(1, "PosEC50", &xs, &y_pos_b)];
    let cfg_neg = SolverConfig {
        parameter_rules: vec![
            ParameterRule {
                name: "Bottom".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: Some(5.0),
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: "Top".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: Some(100.0),
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: "EC50".to_owned(),
                scope: ParameterScope::Local,
                initial_override: Some(1.0),
                lower_bound: None,
                upper_bound: None,
            },
        ],
        ..SolverConfig::default()
    };
    let rep_neg = compute_curve_parameter_contrasts(
        &model_ec50_custom,
        &ds_neg,
        &HookContext::default(),
        &cfg_neg,
        &CurveParameterContrastSpec::default(),
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    let c_neg = &rep_neg.contrasts[0];
    assert!(c_neg.estimate_a <= 0.0, "expected non-positive EC50_A, got {}", c_neg.estimate_a);
    assert!(c_neg.relative_potency.is_none(), "non-positive linear EC50 must omit relative_potency");
    assert!(c_neg.fold_change_ratio.is_none(), "non-positive linear EC50 must omit fold_change_ratio");
    assert_eq!(c_neg.ratio_ci_method, Some(ContrastCiMethod::Omitted));
    assert!(c_neg.ratio_ci_note.is_some(), "expected diagnostic reason for non-positive linear EC50");

    // 2. Exact / zero-residual noiseless fit (FitPrecisionClass::Exact) -> contrast & ratio CIs omitted
    let model_lin = get_builtin_model("agonist_vs_response_4pl").unwrap();
    let x_exact = [0.01, 0.03, 0.1, 0.3, 1.0, 3.0, 10.0, 30.0, 100.0, 300.0];
    let y_exact_a: Vec<f64> = x_exact.iter().map(|&x| 5.0 + 95.0 * x / (10.0 + x)).collect();
    let y_exact_b: Vec<f64> = x_exact.iter().map(|&x| 5.0 + 95.0 * x / (2.5 + x)).collect();
    let ds_exact = vec![series_xy(0, "ExactA", &x_exact, &y_exact_a), series_xy(1, "ExactB", &x_exact, &y_exact_b)];
    let cfg_shared =
        SolverConfig { parameter_rules: vec![shared_rule("Bottom"), shared_rule("Top"), shared_rule("HillSlope")], ..SolverConfig::default() };
    let rep_exact = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_exact,
        &HookContext::default(),
        &cfg_shared,
        &CurveParameterContrastSpec::default(),
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    let c_exact = &rep_exact.contrasts[0];
    assert_eq!(c_exact.ci_method, ContrastCiMethod::Omitted, "exact-fit contrast CI must be omitted");
    assert_eq!(c_exact.ratio_ci_method, Some(ContrastCiMethod::Omitted), "exact-fit ratio CI must be omitted");
    assert_eq!(c_exact.relative_potency_ci_lower, Some(CiBound::Unavailable));
    assert_eq!(c_exact.relative_potency_ci_upper, Some(CiBound::Unavailable));
    assert_approx_eq(c_exact.relative_potency.unwrap(), 4.0, 1e-6, 1e-6, "exact-fit point estimate still finite");

    // 3. Saturated df = 0 fit (4 points per curve on unshared 4PL => N = 8, K = 8, df = 0) -> CIs omitted
    let x_sat = [-8.0, -7.0, -6.0, -5.0];
    let y_sat_a = [10.0, 48.0, 88.0, 98.0];
    let y_sat_b = [6.0, 22.0, 68.0, 95.0];
    let ds_sat = vec![series_xy(0, "SatA", &x_sat, &y_sat_a), series_xy(1, "SatB", &x_sat, &y_sat_b)];
    let model_log = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let rep_sat = compute_curve_parameter_contrasts(
        model_log.as_ref(),
        &ds_sat,
        &HookContext::default(),
        &SolverConfig::default(),
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .unwrap();
    assert_eq!(rep_sat.joint_df, 0);
    assert_eq!(rep_sat.contrasts[0].ci_method, ContrastCiMethod::Omitted);
    assert_eq!(rep_sat.contrasts[0].ratio_ci_method, Some(ContrastCiMethod::Omitted));
    assert_eq!(rep_sat.contrasts[0].relative_potency_ci_lower, Some(CiBound::Unavailable));

    // 4. Rank-deficient / flat curve -> CIs omitted
    let x_flat = [0.01, 0.1, 1.0, 10.0, 100.0, 1000.0];
    let y_good = [5.2, 11.4, 48.5, 88.2, 97.4, 99.1];
    let y_flat = [12.0, 12.1, 11.9, 12.0, 12.05, 11.95];
    let ds_flat = vec![series_xy(0, "Active", &x_flat, &y_good), series_xy(1, "Flat", &x_flat, &y_flat)];
    let cfg_ident = SolverConfig { identifiability_mode: Some(IdentifiabilityMode::IdentifyUnstableParameters), ..SolverConfig::default() };
    let rep_flat = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_flat,
        &HookContext::default(),
        &cfg_ident,
        &CurveParameterContrastSpec::default(),
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    assert_eq!(rep_flat.contrasts[0].ci_method, ContrastCiMethod::Omitted);
    assert_eq!(rep_flat.contrasts[0].ratio_ci_method, Some(ContrastCiMethod::Omitted));

    // 5. Robust (Cauchy) mode omits contrast and ratio CIs cleanly on linear EC50 too
    let oracles = load_rp_oracles();
    let c1 = oracles.case("fourpl_shared_nuisance_potency_ratio_scale_invariant").unwrap();
    let c1_x = c1.input_f64_vec(&oracles.file, "x_conc").unwrap();
    let c1_ya = c1.input_f64_vec(&oracles.file, "y_a").unwrap();
    let c1_yb = c1.input_f64_vec(&oracles.file, "y_b").unwrap();
    let ds_rob = vec![series_xy(0, "Ref", &c1_x, &c1_ya), series_xy(1, "Test", &c1_x, &c1_yb)];
    let cfg_rob = SolverConfig {
        method: FitMethod::RobustCauchy,
        parameter_rules: vec![shared_rule("Bottom"), shared_rule("Top"), shared_rule("HillSlope")],
        ..SolverConfig::default()
    };
    let rep_rob = compute_curve_parameter_contrasts(
        model_lin.as_ref(),
        &ds_rob,
        &HookContext::default(),
        &cfg_rob,
        &CurveParameterContrastSpec::default(),
        Some(&["EC50".to_owned()]),
    )
    .unwrap();
    assert_eq!(rep_rob.contrasts[0].ci_method, ContrastCiMethod::Omitted);
    assert_eq!(rep_rob.contrasts[0].ratio_ci_method, Some(ContrastCiMethod::Omitted));
    assert_eq!(rep_rob.contrasts[0].relative_potency_ci_lower, Some(CiBound::Unavailable));
    assert_eq!(rep_rob.contrasts[0].relative_potency_ci_upper, Some(CiBound::Unavailable));
}

#[test]
fn direction_toggle_labels_footnotes_and_dual_scalars_work_on_linear_and_log_models() {
    let oracles = load_rp_oracles();
    let c1 = oracles.case("fourpl_shared_nuisance_potency_ratio_scale_invariant").unwrap();
    let x_conc = c1.input_f64_vec(&oracles.file, "x_conc").unwrap();
    let x_log: Vec<f64> = x_conc.iter().map(|x| x.log10()).collect();
    let y_a = c1.input_f64_vec(&oracles.file, "y_a").unwrap();
    let y_b = c1.input_f64_vec(&oracles.file, "y_b").unwrap();

    for (eq_id, xs) in [("agonist_vs_response_4pl", x_conc.as_slice()), ("log_agonist_vs_response_4pl", x_log.as_slice())] {
        let sheet = make_xy_sheet("ds-dir", xs, &y_a, &y_b, "Ref A", "Test B");

        // Default: RelativePotencyAOverB
        let mut nl_rp = NonlinearFitSpec::new(eq_id);
        nl_rp.parameter_rules = vec![shared_rule("Bottom"), shared_rule("Top"), shared_rule("HillSlope")];
        nl_rp.parameter_contrasts = Some(CurveParameterContrastSpec::default());
        let spec_rp = AnalysisSpec::new("res-rp", "ds-dir", AnalysisKind::NonlinearRegression(Box::new(nl_rp.clone()))).unwrap();
        let res_rp = execute_nonlinear_analysis(&spec_rp, &nl_rp, &sheet, &HookContext::default()).unwrap();

        let tab_rp = res_rp.tabs.iter().find(|t| t.id == "curve_parameter_contrasts").expect("contrast tab");
        assert_eq!(tab_rp.kind, ResultTabKind::MultipleComparisons);
        assert!(
            tab_rp.column_headers.iter().any(|h| h == "Relative potency (EC50_A / EC50_B)"),
            "expected Relative potency column header for {eq_id}, got {:?}",
            tab_rp.column_headers
        );
        assert!(
            !tab_rp.column_headers.iter().any(|h| h.starts_with("Fold-change")),
            "table must show a single ratio direction column pair, got {:?}",
            tab_rp.column_headers
        );
        assert!(
            tab_rp.footnotes.iter().any(|f| f.contains("Values > 1 indicate B is more potent than A")),
            "expected direction footnote for {eq_id}, got {:?}",
            tab_rp.footnotes
        );
        let rp_val = scalar(&res_rp, "contrast_leading_relative_potency");
        let fc_val = scalar(&res_rp, "contrast_leading_fold_change");
        assert_approx_eq(rp_val * fc_val, 1.0, 1e-12, 1e-12, "RP * FC == 1");

        // Toggled: FoldChangeBOverA
        let mut nl_fc = nl_rp.clone();
        nl_fc.parameter_contrasts = Some(CurveParameterContrastSpec {
            potency_ratio_direction: PotencyRatioDirection::FoldChangeBOverA,
            ..CurveParameterContrastSpec::default()
        });
        let spec_fc = AnalysisSpec::new("res-fc", "ds-dir", AnalysisKind::NonlinearRegression(Box::new(nl_fc.clone()))).unwrap();
        let res_fc = execute_nonlinear_analysis(&spec_fc, &nl_fc, &sheet, &HookContext::default()).unwrap();

        let tab_fc = res_fc.tabs.iter().find(|t| t.id == "curve_parameter_contrasts").expect("contrast tab");
        assert!(
            tab_fc.column_headers.iter().any(|h| h == "Fold-change (EC50_B / EC50_A)"),
            "expected Fold-change column header for {eq_id}, got {:?}",
            tab_fc.column_headers
        );
        assert!(
            !tab_fc.column_headers.iter().any(|h| h.starts_with("Relative potency")),
            "FoldChangeBOverA table must not show Relative potency column header, got {:?}",
            tab_fc.column_headers
        );
        // BOTH scalars are ALWAYS emitted with identical values regardless of display direction toggle!
        assert_approx_eq(scalar(&res_fc, "contrast_leading_relative_potency"), rp_val, 1e-12, 1e-12, "RP scalar invariant across direction toggle");
        assert_approx_eq(scalar(&res_fc, "contrast_leading_fold_change"), fc_val, 1e-12, 1e-12, "FC scalar invariant across direction toggle");
    }
}

#[test]
fn contrast_spec_backward_compatible_deserialization_and_scale_classification() {
    use serde::Deserialize;
    use serde::de::value::{Error as DeError, MapDeserializer, StrDeserializer};
    use serde::de::{Deserializer, IntoDeserializer, Visitor};

    enum LegacyFieldVal {
        Str(&'static str),
        Bool(bool),
    }

    impl<'de> Deserializer<'de> for LegacyFieldVal {
        type Error = DeError;
        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            match self {
                Self::Str(s) => visitor.visit_str(s),
                Self::Bool(b) => visitor.visit_bool(b),
            }
        }
        fn deserialize_enum<V: Visitor<'de>>(
            self,
            name: &'static str,
            variants: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            match self {
                Self::Str(s) => StrDeserializer::<DeError>::new(s).deserialize_enum(name, variants, visitor),
                Self::Bool(_) => Err(serde::de::Error::custom("expected enum variant string")),
            }
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf option unit
            unit_struct newtype_struct seq tuple tuple_struct map struct identifier ignored_any
        }
    }

    impl<'de> IntoDeserializer<'de, DeError> for LegacyFieldVal {
        type Deserializer = Self;
        fn into_deserializer(self) -> Self::Deserializer {
            self
        }
    }

    // Pre-change serialized map omitting potency_ratio_direction and include_parallelism_test
    let legacy_entries = [
        ("family", LegacyFieldVal::Str("all_pairs")),
        ("adjustment", LegacyFieldVal::Str("holm")),
        ("prefer_profile_ci", LegacyFieldVal::Bool(true)),
    ];
    let parsed = CurveParameterContrastSpec::deserialize(MapDeserializer::new(legacy_entries.into_iter()))
        .expect("pre-change CurveParameterContrastSpec must deserialize with defaults");
    assert_eq!(parsed.family, CurveContrastFamily::AllPairs);
    assert_eq!(parsed.adjustment, CurveContrastAdjustment::Holm);
    assert!(parsed.prefer_profile_ci);
    assert_eq!(parsed.potency_ratio_direction, PotencyRatioDirection::RelativePotencyAOverB);
    assert!(parsed.include_parallelism_test);

    // Empty object also defaults cleanly
    let empty_parsed = CurveParameterContrastSpec::deserialize(MapDeserializer::new(std::iter::empty::<(&str, LegacyFieldVal)>()))
        .expect("empty object must deserialize");
    assert_eq!(empty_parsed.potency_ratio_direction, PotencyRatioDirection::RelativePotencyAOverB);
    assert!(empty_parsed.include_parallelism_test);

    // Serde aliases for PotencyRatioDirection
    for alias in ["relative_potency_a_over_b", "relative_potency", "a_over_b", "rp"] {
        let dir = PotencyRatioDirection::deserialize(StrDeserializer::<DeError>::new(alias)).unwrap_or_else(|e| panic!("alias {alias}: {e}"));
        assert_eq!(dir, PotencyRatioDirection::RelativePotencyAOverB);
    }
    for alias in ["fold_change_b_over_a", "fold_change", "b_over_a", "ec50_ratio"] {
        let dir = PotencyRatioDirection::deserialize(StrDeserializer::<DeError>::new(alias)).unwrap_or_else(|e| panic!("alias {alias}: {e}"));
        assert_eq!(dir, PotencyRatioDirection::FoldChangeBOverA);
    }

    // Potency parameter scale classification
    for name in ["LogEC50", "LogIC50", "LogECF", "LogAbsIC50", "LogKd", "LogKi", "LogKa", "LogTau"] {
        assert_eq!(classify_potency_parameter(name), Some(PotencyScaleKind::Log10Concentration), "name={name}");
    }
    for name in ["pEC50", "pIC50", "pKd", "pKi", "pA2"] {
        assert_eq!(classify_potency_parameter(name), Some(PotencyScaleKind::NegLog10Concentration), "name={name}");
    }
    for name in ["EC50", "IC50", "ECF", "AbsIC50", "Kd", "Ki"] {
        assert_eq!(classify_potency_parameter(name), Some(PotencyScaleKind::LinearConcentration), "name={name}");
    }
    for name in ["Top", "Bottom", "HillSlope", "Vmax", "Km", "Span"] {
        assert_eq!(classify_potency_parameter(name), None, "non-potency name={name}");
    }
}
