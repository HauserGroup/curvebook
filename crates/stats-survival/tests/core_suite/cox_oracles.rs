//! Decision D1 Numerical Verification Oracle Suite covering `R23.5` Cox PH & Kaplan–Meier:
//! - `ModelFormulaSpec` interactions & transforms in Cox PH (Efron & Breslow ties),
//!   Venzon–Moolgavkar Cox profile-likelihood CIs, covariate-profile predicted survival curves
//!   `S(t | x_0)`, nested Cox LRT, Cox VIF & correlation matrix, delta-method `SE(HR)`, AICc by
//!   events, Cox–Snell & covariate residual tabs, ratio of median survival + CI, custom
//!   `event_code`/`censored_code` & `SurvivalOtherValuePolicy` (including Schemper–Smith
//!   reverse-KM median follow-up), and multi-status / multi-group MV KM.
//!
//! D1 Provenance:
//! - `crates/stats/tests/oracles/survival_and_cox.json` & `survival.json`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{
    AnalysisKind, Cell, ChecklistStatus, CiBound, CovariateProfile, CoxTieMethod, DataSheet, FormulaTerm, LevelOrderKind, LevelOrderSpec,
    ModelFormulaSpec, MultipleVariablesTable, MultiplicitySpec, RegressionCiMethod, ResultCell, ResultTabKind, SheetId, SurvivalAnalysisSpec,
    SurvivalObservation, SurvivalOtherValuePolicy, SurvivalStatus, TableArchetype, VariableRole,
};
use curvebook_math::ConfidenceLevel;
use curvebook_stats_survival::StatsError;
use curvebook_stats_survival::cox_ext::{compute_cox_snell_rows, compute_cox_vifs, cox_profile_likelihood_ci, median_survival_ratio_ci};
use curvebook_stats_survival::survival::{CoxSubject, kaplan_meier_curve};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

use crate::common::{
    assert_all_sheet_numbers_finite, assert_diagnostics_only, cell_ci_finite, cell_num, cell_p, cell_text, run_kind, scalar, survival_sheet,
    tab_by_id,
};

fn load_survival_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/stats/tests/oracles/survival_and_cox.json", include_str!("../../../stats/tests/oracles/survival_and_cox.json"))
        .expect("valid survival_and_cox oracle case file")
}

fn load_legacy_survival_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/stats/tests/oracles/survival.json", include_str!("../../../stats/tests/oracles/survival.json"))
        .expect("valid survival_legacy_r452 oracle case file")
}

fn explicit_levels(levels: &[&str]) -> LevelOrderSpec {
    LevelOrderSpec { order: LevelOrderKind::Explicit(levels.iter().map(|s| (*s).to_owned()).collect()), reversed: false }
}

fn assert_case_scalars(res: &curvebook_doc::ResultSheet, oracles: &CaseFile, case_id: &str, pairs: &[(&str, &str)]) {
    for &(sk, ak) in pairs {
        oracles.assert_assertion(case_id, ak, scalar(res, sk));
    }
}

// ============================================================================
// 4. Cox PH Formula, Ties, Profile CI, Nested LRT, Covariate Profiles, Cox-Snell
// ============================================================================

fn make_cox_oracle_sheet(oracles: &CaseFile) -> DataSheet {
    let case = oracles.case("cox_formula_reduced_efron").unwrap();
    let times = case.input_f64_vec(&oracles.file, "time").unwrap();
    let status = case.input_f64_vec(&oracles.file, "status").unwrap();
    let arm = case.input_str_vec(&oracles.file, "arm").unwrap();
    let biomarker = case.input_f64_vec(&oracles.file, "biomarker").unwrap();
    let age = case.input_f64_vec(&oracles.file, "age").unwrap();
    let n = times.len();

    let mut mv = MultipleVariablesTable::new(5, n).unwrap();
    mv.variables[0].title = String::from("time");
    mv.variables[1].title = String::from("status");
    mv.variables[2].title = String::from("arm");
    mv.variables[2].lock_role(VariableRole::Categorical);
    mv.variables[2].level_order = explicit_levels(&["Ctrl", "Drug"]);
    mv.variables[3].title = String::from("biomarker");
    mv.variables[4].title = String::from("age");
    for r in 0..n {
        mv.variables[0].cells[r] = Cell::number(times[r]);
        mv.variables[1].cells[r] = Cell::number(status[r]);
        mv.variables[2].cells[r] = Cell::text(arm[r].as_str());
        mv.variables[3].cells[r] = Cell::number(biomarker[r]);
        mv.variables[4].cells[r] = Cell::number(age[r]);
    }
    DataSheet::new(SheetId::new("cox-r235"), "cox-r235", TableArchetype::MultipleVariables(mv)).unwrap()
}

fn assert_cox_matches_oracle(res: &curvebook_doc::ResultSheet, oracles: &CaseFile, case_id: &str, check_wald_ci: bool, label: &str) {
    let ph_tab = tab_by_id(res, "cox-ph");
    let bc_tab = tab_by_id(res, "cox-beta-cis");
    let corr_tab = tab_by_id(res, "cox-covariance");
    let n = ph_tab.rows.len();
    let beta: Vec<f64> = (0..n).map(|j| cell_num(&ph_tab.rows[j][0])).collect();
    let se: Vec<f64> = (0..n).map(|j| cell_num(&ph_tab.rows[j][1])).collect();
    let z: Vec<f64> = (0..n).map(|j| cell_num(&ph_tab.rows[j][2])).collect();
    let pv: Vec<f64> = (0..n).map(|j| cell_p(&ph_tab.rows[j][3])).collect();
    let hr: Vec<f64> = (0..n).map(|j| cell_num(&ph_tab.rows[j][4])).collect();
    let se_hr: Vec<f64> = (0..n).map(|j| cell_num(&bc_tab.rows[j][4])).collect();
    let corr: Vec<Vec<f64>> = (0..n).map(|j| (0..n).map(|k| cell_num(&corr_tab.rows[j][k])).collect()).collect();

    oracles.assert_assertion(case_id, "beta", beta);
    oracles.assert_assertion(case_id, "se", se);
    oracles.assert_assertion(case_id, "wald_z", z);
    oracles.assert_assertion(case_id, "p", pv);
    oracles.assert_assertion(case_id, "hr", hr);
    oracles.assert_assertion(case_id, "se_hr_delta", se_hr);
    oracles.assert_assertion(case_id, "param_corr_matrix", corr);
    for (j, row) in bc_tab.rows[..n].iter().enumerate() {
        assert!(cell_num(&row[6]) >= 1.0, "{label} VIF[{j}] >= 1");
    }
    if check_wald_ci {
        let (hr_lo, hr_hi): (Vec<f64>, Vec<f64>) = (0..n).map(|j| cell_ci_finite(&ph_tab.rows[j][5])).unzip();
        oracles.assert_assertion(case_id, "hr_wald_ci95_lo", hr_lo);
        oracles.assert_assertion(case_id, "hr_wald_ci95_hi", hr_hi);
    }
    assert_case_scalars(
        res,
        oracles,
        case_id,
        &[
            ("Log-likelihood (null)", "loglik_null"),
            ("Log-likelihood (model)", "loglik_model"),
            ("Likelihood ratio chi2", "lr_chi2"),
            ("Likelihood ratio P", "lr_p"),
            ("AIC", "aic"),
            ("AICc", "aicc_by_events"),
        ],
    );
}

fn run_cox_oracle(
    sheet: &DataSheet,
    tie_method: CoxTieMethod,
    formula: Option<ModelFormulaSpec>,
    profiles: Vec<CovariateProfile>,
    nested_comparison: Option<ModelFormulaSpec>,
    emit_cox_snell_residuals: bool,
    ci_method: RegressionCiMethod,
) -> Result<curvebook_doc::ResultSheet, StatsError> {
    run_kind(
        sheet,
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2, 3, 4],
            reference_levels: vec![(2, String::from("Ctrl"))],
            tie_method,
            formula,
            covariate_profiles: profiles,
            nested_comparison,
            emit_cox_snell_residuals,
            ci_method,
            event_code: None,
            censored_code: None,
            treat_other_as: SurvivalOtherValuePolicy::Exclude,
            status_codes: None,
        }),
    )
}

#[allow(clippy::too_many_arguments)]
fn run_km_oracle(
    sheet: &DataSheet,
    log_rank_mantel_cox: bool,
    gehan_breslow_wilcoxon: bool,
    trend_test: bool,
    mv_time_column: Option<usize>,
    mv_status_column: Option<usize>,
    mv_group_column: Option<usize>,
    codes: Option<(f64, f64)>,
    treat_other_as: SurvivalOtherValuePolicy,
    ratio_median_ci: bool,
    mv_status_columns: Vec<usize>,
    mv_group_columns: Vec<usize>,
) -> curvebook_doc::ResultSheet {
    run_kind(
        sheet,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox,
            gehan_breslow_wilcoxon,
            trend_test,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column,
            mv_status_column,
            mv_group_column,
            event_code: codes.map(|c| c.0),
            censored_code: codes.map(|c| c.1),
            treat_other_as,
            status_codes: None,
            ratio_median_ci,
            mv_status_columns,
            mv_group_columns,
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    )
    .unwrap()
}

#[test]
fn oracle_cox_ph_formula_ties_profile_ci_nested_lrt_profiles_and_cox_snell() {
    let oracles = load_survival_oracles();
    let sheet = make_cox_oracle_sheet(&oracles);

    let red_formula = ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(2), FormulaTerm::Main(3)] };
    let full_formula = ModelFormulaSpec {
        include_intercept: false,
        terms: vec![FormulaTerm::Main(2), FormulaTerm::Main(3), FormulaTerm::Sqrt(4), FormulaTerm::Interaction2(2, 3)],
    };

    // 4A-4B. Reduced Efron, Full Efron (Wald), and Full Breslow (Wald).
    for (tie, form, cid, check_fin) in [
        (CoxTieMethod::Efron, &red_formula, "cox_formula_reduced_efron", true),
        (CoxTieMethod::Efron, &full_formula, "cox_formula_full_efron", false),
        (CoxTieMethod::Breslow, &full_formula, "cox_formula_full_breslow", false),
    ] {
        let res = run_cox_oracle(&sheet, tie, Some(form.clone()), vec![], None, false, RegressionCiMethod::Wald).unwrap();
        if check_fin {
            assert_all_sheet_numbers_finite(&res, cid);
            assert_diagnostics_only(&res, cid);
        }
        assert_cox_matches_oracle(&res, &oracles, cid, true, cid);
    }

    // 4C. Full Efron with ProfileLikelihood CIs, nested LRT, 2 covariate profiles, and Cox-Snell/covariate residuals.
    let profiles = vec![
        CovariateProfile {
            label: String::from("Ctrl low-risk"),
            numeric_values: vec![(3, 1.5), (4, 49.0)],
            categorical_values: vec![(2, String::from("Ctrl"))],
        },
        CovariateProfile {
            label: String::from("Drug high-risk"),
            numeric_values: vec![(3, 3.0), (4, 64.0)],
            categorical_values: vec![(2, String::from("Drug"))],
        },
    ];
    let res_full_all =
        run_cox_oracle(&sheet, CoxTieMethod::Efron, Some(full_formula), profiles, Some(red_formula), true, RegressionCiMethod::ProfileLikelihood)
            .unwrap();
    assert_all_sheet_numbers_finite(&res_full_all, "cox_full_efron_all");
    let cid_full = "cox_formula_full_efron";
    assert_cox_matches_oracle(&res_full_all, &oracles, cid_full, false, "cox_full_efron_prof");

    let ph_tab = tab_by_id(&res_full_all, "cox-ph");
    let bc_tab = tab_by_id(&res_full_all, "cox-beta-cis");
    let (blos, bhis): (Vec<f64>, Vec<f64>) = (0..4).map(|j| cell_ci_finite(&bc_tab.rows[j][2])).unzip();
    let (hlos, hhis): (Vec<f64>, Vec<f64>) = (0..4).map(|j| cell_ci_finite(&ph_tab.rows[j][5])).unzip();
    oracles.assert_assertion(cid_full, "beta_profile_ci95_lo", blos);
    oracles.assert_assertion(cid_full, "beta_profile_ci95_hi", bhis);
    oracles.assert_assertion(cid_full, "hr_profile_ci95_lo", hlos);
    oracles.assert_assertion(cid_full, "hr_profile_ci95_hi", hhis);
    for row in &bc_tab.rows[..4] {
        assert_eq!(cell_text(&row[7]), "Profile likelihood");
    }

    assert_case_scalars(
        &res_full_all,
        &oracles,
        cid_full,
        &[("Cox nested LRT chi2", "nested.chi2"), ("Cox nested LRT df", "nested.df"), ("Cox nested LRT P", "nested.p_value")],
    );
    assert_eq!(tab_by_id(&res_full_all, "cox-nested-comparison").kind, ResultTabKind::ModelComparison);

    // Covariate-profile predicted survival curves S(t | x_0) & H(t | x_0).
    let prof_tab = tab_by_id(&res_full_all, "cox-profile-survival");
    let times: Vec<f64> = prof_tab.rows[1..].iter().map(|r| cell_num(&r[0])).collect();
    let h0: Vec<f64> = prof_tab.rows[1..].iter().map(|r| cell_num(&r[1])).collect();
    let s0: Vec<f64> = prof_tab.rows[1..].iter().map(|r| cell_num(&r[2])).collect();
    let h1: Vec<f64> = prof_tab.rows[1..].iter().map(|r| cell_num(&r[3])).collect();
    let s1: Vec<f64> = prof_tab.rows[1..].iter().map(|r| cell_num(&r[4])).collect();
    oracles.assert_assertion(cid_full, "profile.event_times", times);
    oracles.assert_assertion(cid_full, "profile.cumhaz_profile0", h0);
    oracles.assert_assertion(cid_full, "profile.surv_profile0", s0);
    oracles.assert_assertion(cid_full, "profile.cumhaz_profile1", h1);
    oracles.assert_assertion(cid_full, "profile.surv_profile1", s1);
    assert!(res_full_all.fitted_curves.iter().any(|c| c.equation_id == "cox_profile:0"));
    assert!(res_full_all.fitted_curves.iter().any(|c| c.equation_id == "cox_profile:1"));

    // Cox-Snell & covariate residuals.
    let cs_tab = tab_by_id(&res_full_all, "cox-snell-residuals");
    let cov_r_tab = tab_by_id(&res_full_all, "cox-covariate-residuals");
    let cs_got: Vec<f64> = cs_tab.rows.iter().map(|r| cell_num(&r[3])).collect();
    let mart_got: Vec<f64> = cs_tab.rows.iter().map(|r| cell_num(&r[4])).collect();
    let cov_mart_got: Vec<f64> = cov_r_tab.rows.iter().map(|r| cell_num(&r[2])).collect();
    oracles.assert_assertion(cid_full, "residuals.cox_snell", cs_got);
    oracles.assert_assertion(cid_full, "residuals.martingale", mart_got);
    oracles.assert_assertion(cid_full, "residuals.martingale", cov_mart_got);
}

// ============================================================================
// 5. KM Median Ratio, Reverse-KM Follow-Up, Custom Status Policy & Multi-MV KM
// ============================================================================

#[test]
fn oracle_km_median_ratio_reverse_km_custom_codes_and_multi_mv_stratification() {
    let oracles = load_survival_oracles();
    let legacy = load_legacy_survival_oracles();
    let sheet = make_cox_oracle_sheet(&oracles);

    // 5A. Standard two-arm KM + ratio of median survival + CI.
    let res_km = run_km_oracle(&sheet, true, false, false, Some(0), Some(1), Some(2), None, SurvivalOtherValuePolicy::Exclude, true, vec![], vec![]);
    assert_all_sheet_numbers_finite(&res_km, "km_med_ratio");
    let cid_km = "km_median_and_ratio";
    let sum_tab = tab_by_id(&res_km, "km-summary");
    for (r, med_k, ci_k) in [(0, "ctrl_median", "ctrl_ci95"), (1, "drug_median", "drug_ci95")] {
        oracles.assert_assertion(cid_km, med_k, cell_num(&sum_tab.rows[r][4]));
        let (lo, hi) = cell_ci_finite(&sum_tab.rows[r][5]);
        oracles.assert_assertion(cid_km, ci_k, vec![lo, hi]);
    }
    assert_case_scalars(
        &res_km,
        &oracles,
        cid_km,
        &[("Median survival ratio (A/B)", "ratio_ctrl_over_drug"), ("Median survival ratio (B/A)", "ratio_drug_over_ctrl")],
    );
    let mr_tab = tab_by_id(&res_km, "km-median-ratio");
    let (r_lo, r_hi) = cell_ci_finite(&mr_tab.rows[0][1]);
    let (ir_lo, ir_hi) = cell_ci_finite(&mr_tab.rows[1][1]);
    let ratio_ab = oracles.case(cid_km).unwrap().assertion(&oracles.file, "ratio_ctrl_over_drug").unwrap().expected.as_finite_f64().unwrap();
    assert!(r_lo > 0.0 && r_lo < ratio_ab && ratio_ab < r_hi);
    assert_approx_eq(ir_lo, 1.0 / r_hi, 1e-12, 1e-12, "reciprocal ratio CI lo");
    assert_approx_eq(ir_hi, 1.0 / r_lo, 1e-12, 1e-12, "reciprocal ratio CI hi");

    // 5B. Reverse-KM median follow-up (Schemper & Smith 1996): event_code = 0, censored_code = 1.
    let cid_rev = "reverse_km_median_followup";
    let res_rev_all = run_km_oracle(
        &sheet,
        false,
        false,
        false,
        Some(0),
        Some(1),
        None,
        Some((0.0, 1.0)),
        SurvivalOtherValuePolicy::Exclude,
        false,
        vec![],
        vec![],
    );
    let rev_sum = tab_by_id(&res_rev_all, "km-summary");
    oracles.assert_assertion(cid_rev, "overall_median", cell_num(&rev_sum.rows[0][4]));
    let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Open } = rev_sum.rows[0][5] else {
        panic!("expected open upper CI for overall reverse KM");
    };
    oracles.assert_assertion(cid_rev, "overall_ci95_lo", lo);

    let res_rev_arms = run_km_oracle(
        &sheet,
        true,
        false,
        false,
        Some(0),
        Some(1),
        Some(2),
        Some((0.0, 1.0)),
        SurvivalOtherValuePolicy::Exclude,
        false,
        vec![],
        vec![],
    );
    let rev_arm_sum = tab_by_id(&res_rev_arms, "km-summary");
    oracles.assert_assertion(cid_rev, "ctrl_median", cell_num(&rev_arm_sum.rows[0][4]));
    let ResultCell::ConfidenceInterval { lower: CiBound::Finite(clo), upper: CiBound::Open } = rev_arm_sum.rows[0][5] else {
        panic!("rev KM ctrl_ci95 mismatch: {:?}", rev_arm_sum.rows[0][5]);
    };
    oracles.assert_assertion(cid_rev, "ctrl_ci95_lo", clo);
    oracles.assert_assertion(cid_rev, "drug_median", cell_num(&rev_arm_sum.rows[1][4]));
    let ResultCell::ConfidenceInterval { lower: CiBound::Finite(dlo), upper: CiBound::Open } = rev_arm_sum.rows[1][5] else {
        panic!("rev KM drug_ci95 mismatch: {:?}", rev_arm_sum.rows[1][5]);
    };
    oracles.assert_assertion(cid_rev, "drug_ci95_lo", dlo);

    let cox_case = oracles.case("cox_formula_reduced_efron").unwrap();
    let pairs: Vec<(f64, bool)> = cox_case
        .input_f64_vec(&oracles.file, "time")
        .unwrap()
        .into_iter()
        .zip(cox_case.input_f64_vec(&oracles.file, "status").unwrap().into_iter().map(|s| s == 1.0))
        .collect();
    let surv_tab = survival_sheet("rev-surv-tab", &[("All", &pairs)]);
    let res_rev_st =
        run_km_oracle(&surv_tab, false, false, false, None, None, None, Some((0.0, 1.0)), SurvivalOtherValuePolicy::Exclude, false, vec![], vec![]);
    oracles.assert_assertion(cid_rev, "overall_median", cell_num(&tab_by_id(&res_rev_st, "km-summary").rows[0][4]));

    // 5C. SurvivalOtherValuePolicy (Exclude / Censor / Event) + multi-status & multi-group MV KM.
    let cid_multi = "mv_km_multi_status_strata";
    let case_multi = legacy.case(cid_multi).unwrap();
    let mut mv = MultipleVariablesTable::new(5, 8).unwrap();
    for (i, t) in ["Time", "OS", "PFS", "Arm", "Stage"].iter().enumerate() {
        mv.variables[i].title = (*t).to_owned();
    }
    mv.variables[3].lock_role(VariableRole::Categorical);
    mv.variables[4].lock_role(VariableRole::Categorical);
    let t_vals = case_multi.input_f64_vec(&legacy.file, "time").unwrap();
    let os_vals = case_multi.input_f64_vec(&legacy.file, "os").unwrap();
    let pfs_vals = case_multi.input_f64_vec(&legacy.file, "pfs").unwrap();
    let arms = case_multi.input_str_vec(&legacy.file, "arm").unwrap();
    let stages = case_multi.input_str_vec(&legacy.file, "stage").unwrap();
    for r in 0..8 {
        mv.variables[0].cells[r] = Cell::number(t_vals[r]);
        mv.variables[1].cells[r] = Cell::number(os_vals[r]);
        mv.variables[2].cells[r] = Cell::number(pfs_vals[r]);
        mv.variables[3].cells[r] = Cell::text(arms[r].as_str());
        mv.variables[4].cells[r] = Cell::text(stages[r].as_str());
    }
    let sh_multi = DataSheet::new(SheetId::new("mv-km-multi"), "mv-km-multi", TableArchetype::MultipleVariables(mv)).unwrap();

    for (policy, exp_n, exp_ev, exp_cens) in [
        (SurvivalOtherValuePolicy::Exclude, 7.0, 4.0, 3.0),
        (SurvivalOtherValuePolicy::Censor, 8.0, 4.0, 4.0),
        (SurvivalOtherValuePolicy::Event, 8.0, 5.0, 3.0),
    ] {
        let r_pol = run_km_oracle(&sh_multi, false, false, false, Some(0), Some(1), None, Some((1.0, 0.0)), policy, false, vec![], vec![]);
        let st = tab_by_id(&r_pol, "km-summary");
        assert_eq!(st.rows[0][0], ResultCell::Text(format!("{} / {}", exp_ev as usize, exp_n as usize)));
        assert_approx_eq(cell_num(&st.rows[0][1]), exp_n, 1e-12, 1e-12, "policy N");
        assert_approx_eq(cell_num(&st.rows[0][2]), exp_ev, 1e-12, 1e-12, "policy events");
        assert_approx_eq(cell_num(&st.rows[0][3]), exp_cens, 1e-12, 1e-12, "policy censored");
    }

    // Multi-status (OS + PFS) x Multi-group (Arm x Stage) => 8 strata; R 4.5.2 survival::survdiff oracles.
    let res_multi = run_km_oracle(
        &sh_multi,
        true,
        true,
        true,
        Some(0),
        None,
        None,
        Some((1.0, 0.0)),
        SurvivalOtherValuePolicy::Censor,
        true,
        vec![1, 2],
        vec![3, 4],
    );
    assert_all_sheet_numbers_finite(&res_multi, "mv_km_multi");
    let m_sum = tab_by_id(&res_multi, "km-summary");
    assert_eq!(m_sum.rows.len(), 8);
    assert!(m_sum.row_labels.iter().any(|l| l == "OS: A / I") && m_sum.row_labels.iter().any(|l| l == "PFS: B / II"));
    assert!(res_multi.tabs.iter().any(|t| t.id == "curve-comparison") && res_multi.tabs.iter().any(|t| t.id == "survival-pairwise"));
    for (k, ak) in [
        ("OS: Log-rank chi-square", "four_strata.os_logrank_chi2"),
        ("OS: Log-rank P value", "four_strata.os_logrank_p"),
        ("PFS: Log-rank chi-square", "four_strata.pfs_logrank_chi2"),
        ("PFS: Log-rank P value", "four_strata.pfs_logrank_p"),
    ] {
        legacy.assert_assertion(cid_multi, ak, res_multi.lookup_scalar(k, None).unwrap());
    }
    let pw_tab = tab_by_id(&res_multi, "survival-pairwise");
    assert_eq!(pw_tab.rows.len(), 12);
    assert!(pw_tab.row_labels.iter().all(|l| !(l.contains("OS:") && l.contains("PFS:"))));
    assert!(res_multi.checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.assumption.contains("Paired multi-status endpoints")));
    assert!(m_sum.footnotes.iter().any(|f| f.contains("Multiple status columns")));

    let res_multi_2grp = run_km_oracle(
        &sh_multi,
        true,
        false,
        false,
        Some(0),
        None,
        None,
        Some((1.0, 0.0)),
        SurvivalOtherValuePolicy::Censor,
        true,
        vec![1, 2],
        vec![3],
    );
    for (k, ak) in [
        ("OS: Log-rank chi-square", "two_arm.os_logrank_chi2"),
        ("OS: Log-rank P value", "two_arm.os_logrank_p"),
        ("PFS: Log-rank chi-square", "two_arm.pfs_logrank_chi2"),
        ("PFS: Log-rank P value", "two_arm.pfs_logrank_p"),
    ] {
        legacy.assert_assertion(cid_multi, ak, res_multi_2grp.lookup_scalar(k, None).unwrap());
    }
    assert_eq!(tab_by_id(&res_multi_2grp, "hazard-ratio").rows.len(), 6);
    let mr_tab = tab_by_id(&res_multi_2grp, "km-median-ratio");
    assert!(mr_tab.rows.len() >= 2 && mr_tab.row_labels.iter().all(|l| !(l.contains("OS:") && l.contains("PFS:"))));

    let res_multi_ungrouped = run_km_oracle(
        &sh_multi,
        true,
        true,
        false,
        Some(0),
        None,
        None,
        Some((1.0, 0.0)),
        SurvivalOtherValuePolicy::Censor,
        true,
        vec![1, 2],
        vec![],
    );
    for suppressed in ["curve-comparison", "hazard-ratio", "km-median-ratio", "survival-pairwise"] {
        assert!(!res_multi_ungrouped.tabs.iter().any(|t| t.id == suppressed), "must suppress {suppressed}");
    }

    let mut sh_multi_excl = sh_multi.clone();
    if let TableArchetype::MultipleVariables(ref mut mvt) = sh_multi_excl.archetype {
        mvt.variables[0].cells[0] = Cell::number(-99.0);
        mvt.variables[3].cells[0].excluded = true;
    }
    let res_multi_excl = run_km_oracle(
        &sh_multi_excl,
        true,
        false,
        false,
        Some(0),
        None,
        None,
        Some((1.0, 0.0)),
        SurvivalOtherValuePolicy::Censor,
        false,
        vec![1, 2],
        vec![3, 4],
    );
    assert_eq!(res_multi_excl.observation_accounting.expect("accounting").omitted_excluded, 1);
}

// ============================================================================
// 6. Regression Guards: API Dimensions, High-Phi Quasi-Poisson Profile CI,
//    Strict Cox Profile Validation, Per-Row OOS Filtering, and Footnotes
// ============================================================================

#[test]
fn regression_r23_5_cox_ext_dimension_guards() {
    let ragged_cox = vec![
        CoxSubject { time: 1.0, event: true, x: vec![1.0, 2.0] },
        CoxSubject { time: 2.0, event: true, x: vec![1.5] },
        CoxSubject { time: 3.0, event: false, x: vec![2.0, 3.0] },
        CoxSubject { time: 4.0, event: true, x: vec![2.5, 4.0] },
    ];
    assert_eq!(compute_cox_vifs(&ragged_cox, 2), vec![None, None]);
    assert!(matches!(
        compute_cox_snell_rows(&ragged_cox, &[0.2, 0.3], &[0.0; 4], &[0.0; 4]),
        Err(StatsError::DimensionMismatch { expected: 2, actual: 1 })
    ));
    assert!(matches!(
        cox_profile_likelihood_ci(&ragged_cox, &[0.2, 0.3], &[0.1, 0.1], -5.0, CoxTieMethod::Efron, ConfidenceLevel::DEFAULT_95),
        Err(StatsError::DimensionMismatch { expected: 2, actual: 1 })
    ));
}

#[test]
fn regression_r23_5_cox_profiles_per_row_oos_filtering_and_poisson_footnote() {
    // 6C. Strict Cox covariate profile validation: reject unknown, excluded, local-overlap, and wrong-role indices.
    let surv_oracles = load_survival_oracles();
    let cox_sheet = make_cox_oracle_sheet(&surv_oracles);
    let run_cox_with_profile = |formula: Option<ModelFormulaSpec>, prof: CovariateProfile| {
        run_kind(
            &cox_sheet,
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column: 0,
                status_column: 1,
                predictor_columns: vec![2, 3, 4],
                reference_levels: vec![(2, String::from("Ctrl"))],
                tie_method: CoxTieMethod::Efron,
                formula,
                covariate_profiles: vec![prof],
                nested_comparison: None,
                emit_cox_snell_residuals: false,
                ci_method: RegressionCiMethod::Wald,
                event_code: None,
                censored_code: None,
                treat_other_as: SurvivalOtherValuePolicy::Exclude,
                status_codes: None,
            }),
        )
    };
    // Out-of-range column index.
    assert!(matches!(
        run_cox_with_profile(None, CovariateProfile { label: String::from("bad-col"), numeric_values: vec![(99, 1.0)], categorical_values: vec![] }),
        Err(StatsError::InvalidParameter { name: "covariate_profile_column", .. })
    ));
    // Local-index overlap attempt (0, 1 are time/status; 2 is categorical arm).
    assert!(
        run_cox_with_profile(
            None,
            CovariateProfile { label: String::from("local-overlap"), numeric_values: vec![(0, 1.5), (1, 2.5), (2, 3.5)], categorical_values: vec![] }
        )
        .is_err()
    );
    // Numeric entry targeting categorical column 2.
    assert!(matches!(
        run_cox_with_profile(
            None,
            CovariateProfile { label: String::from("wrong-role-num"), numeric_values: vec![(2, 1.0)], categorical_values: vec![] }
        ),
        Err(StatsError::IncompatibleAnalysisSpec { .. })
    ));
    // Categorical entry targeting continuous column 3.
    assert!(matches!(
        run_cox_with_profile(
            None,
            CovariateProfile { label: String::from("wrong-role-cat"), numeric_values: vec![], categorical_values: vec![(3, String::from("Ctrl"))] }
        ),
        Err(StatsError::IncompatibleAnalysisSpec { .. })
    ));
    // Column 4 in predictor_columns but excluded by selective formula.
    let sel_formula = ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(2), FormulaTerm::Main(3)] };
    assert!(matches!(
        run_cox_with_profile(
            Some(sel_formula),
            CovariateProfile { label: String::from("excluded-col"), numeric_values: vec![(4, 55.0)], categorical_values: vec![] }
        ),
        Err(StatsError::InvalidParameter { name: "covariate_profile_column", .. })
    ));
}

#[test]
fn regression_w1c_cox_profile_ci_shift_and_median_ratio() {
    let surv_oracles = load_survival_oracles();
    let ccase = surv_oracles.case("cox_formula_reduced_efron").unwrap();
    let ctimes = ccase.input_f64_vec(&surv_oracles.file, "time").unwrap();
    let cstat = ccase.input_f64_vec(&surv_oracles.file, "status").unwrap();
    let cbio = ccase.input_f64_vec(&surv_oracles.file, "biomarker").unwrap();
    let cage = ccase.input_f64_vec(&surv_oracles.file, "age").unwrap();
    let subs_base: Vec<CoxSubject> =
        (0..ctimes.len()).map(|i| CoxSubject { time: ctimes[i], event: cstat[i] == 1.0, x: vec![cbio[i], cage[i]] }).collect();
    let subs_shift: Vec<CoxSubject> =
        (0..ctimes.len()).map(|i| CoxSubject { time: ctimes[i], event: cstat[i] == 1.0, x: vec![cbio[i] + 1e9, cage[i]] }).collect();
    let fit_c_base = curvebook_stats_survival::survival::cox_ph_regression(
        &subs_base,
        &["bio".into(), "age".into()],
        CoxTieMethod::Efron,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    let fit_c_shift = curvebook_stats_survival::survival::cox_ph_regression(
        &subs_shift,
        &["bio".into(), "age".into()],
        CoxTieMethod::Efron,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    let prof_c_base = cox_profile_likelihood_ci(
        &subs_base,
        &fit_c_base.covariates.iter().map(|t| t.beta).collect::<Vec<_>>(),
        &fit_c_base.covariates.iter().map(|t| t.se).collect::<Vec<_>>(),
        fit_c_base.log_lik_model,
        CoxTieMethod::Efron,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    let prof_c_shift = cox_profile_likelihood_ci(
        &subs_shift,
        &fit_c_shift.covariates.iter().map(|t| t.beta).collect::<Vec<_>>(),
        &fit_c_shift.covariates.iter().map(|t| t.se).collect::<Vec<_>>(),
        fit_c_shift.log_lik_model,
        CoxTieMethod::Efron,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert_approx_eq(prof_c_shift[0].0, prof_c_base[0].0, 1e-6, 1e-6, "SM-3 Cox shifted profile CI lo");
    assert_approx_eq(prof_c_shift[0].1, prof_c_base[0].1, 1e-6, 1e-6, "SM-3 Cox shifted profile CI hi");

    // 3. SM-10: median_survival_ratio_ci honors requested confidence level (no z cancellation),
    //    supports tied-median single arm, and compute_cox_snell_rows rejects NaN martingale residuals.
    let mk_obs = |(row, (time, ev)): (usize, (f64, bool))| SurvivalObservation {
        row,
        time,
        status: if ev { SurvivalStatus::Event } else { SurvivalStatus::Censored },
    };
    let obs_a: Vec<SurvivalObservation> = (1..=16).map(|k| (k as f64 * 2.0, k <= 14)).enumerate().map(mk_obs).collect();
    let obs_b: Vec<SurvivalObservation> = (1..=16).map(|k| (k as f64 * 5.0, k <= 14)).enumerate().map(mk_obs).collect();
    let km_a = kaplan_meier_curve("A", &obs_a, true, ConfidenceLevel::DEFAULT_95).unwrap();
    let km_b = kaplan_meier_curve("B", &obs_b, true, ConfidenceLevel::DEFAULT_95).unwrap();
    let mr90 = median_survival_ratio_ci(&km_a, &km_b, ConfidenceLevel::from_percent(90.0).unwrap()).unwrap();
    let mr95 = median_survival_ratio_ci(&km_a, &km_b, ConfidenceLevel::DEFAULT_95).unwrap();
    let mr99 = median_survival_ratio_ci(&km_a, &km_b, ConfidenceLevel::PERCENT_99).unwrap();
    let w90 = mr90.ci_a_over_b.unwrap().1 - mr90.ci_a_over_b.unwrap().0;
    let w95 = mr95.ci_a_over_b.unwrap().1 - mr95.ci_a_over_b.unwrap().0;
    let w99 = mr99.ci_a_over_b.unwrap().1 - mr99.ci_a_over_b.unwrap().0;
    assert!(w90 < w95 && w95 < w99, "SM-10 median ratio CI width must grow with confidence: 90%={w90}, 95%={w95}, 99%={w99}");

    // Tied-median arm A (zero width on arm A CI: median_ci == (Some(5.0), Some(5.0))) + positive width on arm B must yield finite CI.
    let mut obs_tied_raw = vec![(1.0, true); 2];
    obs_tied_raw.extend(std::iter::repeat_n((5.0, true), 20));
    obs_tied_raw.extend([(10.0, true), (10.0, true)]);
    let obs_tied: Vec<SurvivalObservation> = obs_tied_raw.into_iter().enumerate().map(mk_obs).collect();
    let km_tied = kaplan_meier_curve("Tied", &obs_tied, true, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(km_tied.median_ci, (Some(5.0), Some(5.0)), "SM-10 fixture must produce a zero-width tied median CI on arm A");
    let mr_tied = median_survival_ratio_ci(&km_tied, &km_b, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(mr_tied.ci_a_over_b.is_some(), "SM-10 tied-median arm A must still yield finite ratio CI when arm B has positive SE");

    assert!(matches!(
        compute_cox_snell_rows(&subs_base[..4], &[0.1, 0.2], &[0.0, f64::NAN, 0.0, 0.0], &[0.0; 4]),
        Err(StatsError::InvalidParameter { name: "martingale_residual", .. })
    ));
}

#[test]
fn cox_ulp_constant_predictor_and_extreme_covariate_scale_hr_ci_guards() {
    use curvebook_stats_survival::survival::cox_ph_regression;

    // 1. 1-ULP rounding jitter predictor must be treated as constant (non-converged, NaN SE/P/HR CI).
    let times = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let events = [true, true, false, true, true, false, true, true];
    let ulp_x = [0.3_f64, 0.3, 0.3, 0.3, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64];
    let ulp_subs: Vec<CoxSubject> =
        times.iter().zip(&events).zip(&ulp_x).map(|((&t, &e), &x)| CoxSubject { time: t, event: e, x: vec![x] }).collect();
    let ulp_fit = cox_ph_regression(&ulp_subs, &[String::from("UlpX")], CoxTieMethod::Efron, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(!ulp_fit.converged, "1-ULP constant Cox predictor must not converge");
    assert!(ulp_fit.covariates[0].se.is_nan() && ulp_fit.covariates[0].p_value.is_nan());

    // 2. Non-separated predictor at 1e200 and 1e-200 preserves Wald z/P while suppressing degenerate [1, 1] or Inf HR/HR CI.
    let base_x = [2.0, 0.5, 1.8, 0.2, 1.1, 2.5, 0.9, 1.4];
    let mk_subs = |scale: f64| -> Vec<CoxSubject> {
        times.iter().zip(&events).zip(&base_x).map(|((&t, &e), &x)| CoxSubject { time: t, event: e, x: vec![x * scale] }).collect()
    };
    let base = cox_ph_regression(&mk_subs(1.0), &[String::from("X")], CoxTieMethod::Efron, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(base.converged);

    let hi = cox_ph_regression(&mk_subs(1e200), &[String::from("X")], CoxTieMethod::Efron, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(hi.converged);
    assert_approx_eq(hi.covariates[0].z_statistic, base.covariates[0].z_statistic, 1e-10, 1e-10, "1e200 Cox Wald z");
    assert_approx_eq(hi.covariates[0].p_value, base.covariates[0].p_value, 1e-10, 1e-10, "1e200 Cox Wald P");
    assert!(hi.covariates[0].hr_ci.0.is_nan() && hi.covariates[0].hr_ci.1.is_nan(), "1e200 HR CI must not collapse to [1, 1]");

    let lo = cox_ph_regression(&mk_subs(1e-200), &[String::from("X")], CoxTieMethod::Efron, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(lo.converged);
    assert_approx_eq(lo.covariates[0].z_statistic, base.covariates[0].z_statistic, 1e-10, 1e-10, "1e-200 Cox Wald z");
    assert!(lo.covariates[0].hazard_ratio.is_nan(), "1e-200 overflowed HR must be NaN, not Inf");
    assert!(lo.covariates[0].hr_ci.0.is_nan() && lo.covariates[0].hr_ci.1.is_nan(), "1e-200 overflowed HR CI must be NaN");

    // 3. Genuine narrow HR CI at x ~ 1e13 is preserved (not wiped by an over-broad 1e-12 floor).
    let mid_hi = cox_ph_regression(&mk_subs(1e13), &[String::from("X")], CoxTieMethod::Efron, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(mid_hi.converged);
    assert!(
        mid_hi.covariates[0].hr_ci.0.is_finite()
            && mid_hi.covariates[0].hr_ci.1.is_finite()
            && mid_hi.covariates[0].hr_ci.1 > mid_hi.covariates[0].hr_ci.0,
        "1e13 Cox HR CI must remain preserved with hi > lo, got {:?}",
        mid_hi.covariates[0].hr_ci
    );

    // 4. F45 & F42: Identical uncensored event times (and 1-ULP tied event times) yield trivial L=1 -> converged = false under Breslow, Efron, and Exact.
    let all_tied_exact: Vec<CoxSubject> = base_x.iter().map(|&x| CoxSubject { time: 5.0, event: true, x: vec![x] }).collect();
    let all_tied_ulp: Vec<CoxSubject> =
        base_x.iter().enumerate().map(|(i, &x)| CoxSubject { time: if i < 4 { 0.3 } else { 0.1_f64 + 0.2_f64 }, event: true, x: vec![x] }).collect();
    for (tag, subs) in [("exact_tie", &all_tied_exact), ("ulp_tie", &all_tied_ulp)] {
        for tie in [CoxTieMethod::Breslow, CoxTieMethod::Efron, CoxTieMethod::Exact] {
            let fit = cox_ph_regression(subs, &[String::from("X")], tie, ConfidenceLevel::DEFAULT_95).unwrap();
            assert!(!fit.converged, "{tag}/{tie:?} trivial all-tied Cox fit must not converge");
            assert!(fit.covariates[0].se.is_nan(), "{tag}/{tie:?} SE must be NaN");
            assert!(fit.covariates[0].hr_ci.0.is_nan() && fit.covariates[0].hr_ci.1.is_nan(), "{tag}/{tie:?} HR CI must be NaN");
        }
    }

    // 5. ProfileLikelihood overwrite on Cox ResultSheet guards collapsed [1.0, 1.0] HR CI at x ~ 1e17.
    use curvebook_doc::{AnalysisSpec, CiBound, RegressionCiMethod, ResultCell, SurvivalOtherValuePolicy};
    let mut mv = MultipleVariablesTable::new(3, 8).unwrap();
    mv.variables[0].title = String::from("T");
    mv.variables[1].title = String::from("S");
    mv.variables[2].title = String::from("X");
    for i in 0..8 {
        mv.variables[0].cells[i] = Cell::number(times[i]);
        mv.variables[1].cells[i] = Cell::number(if events[i] { 1.0 } else { 0.0 });
        mv.variables[2].cells[i] = Cell::number(base_x[i] * 1e17);
    }
    let ds = DataSheet::new(SheetId::new("cox-prof-1e17"), "Cox Prof 1e17", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec = AnalysisSpec::new(
        SheetId::new("res-cox-prof-1e17"),
        ds.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2],
            reference_levels: Vec::new(),
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: RegressionCiMethod::ProfileLikelihood,
            event_code: None,
            censored_code: None,
            treat_other_as: SurvivalOtherValuePolicy::default(),
            status_codes: None,
        }),
    )
    .unwrap();
    let rs = curvebook_stats_survival::run_survival_and_cif_analysis(&ds, &spec).unwrap();
    let tab = rs.tabs.iter().find(|t| t.id == "cox-ph").expect("cox-ph");
    assert_eq!(tab.rows[0][5], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
}
