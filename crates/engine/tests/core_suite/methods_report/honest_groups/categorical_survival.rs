//! Generated `honest-methods` guard suite for `Contingency`, `CochranMantelHaenszel`,
//! `Survival` (Kaplan-Meier & Cox PH), `CompetingRisks`, and `RocCurve`.

use crate::prelude::*;

use super::{
    DetRng, assert_no_honesty_findings, create_col_table_f64, create_contingency_table, create_mv_table, create_pow_table, create_survival_table,
    patched_default_json, run_and_check_case,
};

#[test]
fn honest_groups_contingency_and_cmh_matrix() {
    let mut session = Session::new();

    // 1. 2x2 table (standard).
    create_contingency_table(&mut session, "ct-2x2", &["Exposed", "Unexposed"], &["Event", "NoEvent"], &[&[22.0, 8.0], &[9.0, 21.0]]);
    // 2. 2x3 R×C table (triggers Fisher MC permutation + Cochran-Armitage trend).
    create_contingency_table(
        &mut session,
        "ct-2x3",
        &["Responder", "Nonresponder"],
        &["Dose_0", "Dose_1", "Dose_2"],
        &[&[6.0, 12.0, 19.0], &[18.0, 11.0, 5.0]],
    );
    // 3. Large-N 2x3 table (N > 50,000 -> forces Fisher asymptotic chi-square fallback!).
    create_contingency_table(
        &mut session,
        "ct-2x3-huge",
        &["Yes", "No"],
        &["Arm_A", "Arm_B", "Arm_C"],
        &[&[12_000.0, 14_000.0, 16_000.0], &[10_000.0, 9_000.0, 8_000.0]],
    );
    // 4. Square 3x3 table for Cohen's kappa (Unweighted / Linear / Quadratic) and Fleiss' kappa.
    create_contingency_table(
        &mut session,
        "ct-3x3",
        &["Low", "Mid", "High"],
        &["Low", "Mid", "High"],
        &[&[14.0, 3.0, 1.0], &[2.0, 16.0, 2.0], &[0.0, 3.0, 15.0]],
    );
    // 5. Fleiss' kappa table (constant row sums = 5 raters across 6 subjects × 3 categories).
    create_contingency_table(
        &mut session,
        "ct-fleiss",
        &["S1", "S2", "S3", "S4", "S5", "S6"],
        &["CatA", "CatB", "CatC"],
        &[&[5.0, 0.0, 0.0], &[4.0, 1.0, 0.0], &[0.0, 5.0, 0.0], &[0.0, 4.0, 1.0], &[0.0, 0.0, 5.0], &[1.0, 0.0, 4.0]],
    );
    // 6. PartsOfWhole table for Goodness-of-Fit & ExactBinomial.
    create_pow_table(&mut session, "pow-gof", &["Wild", "Het", "Hom"], &[28.0, 54.0, 18.0]);
    create_pow_table(&mut session, "pow-binom", &["Success", "Failure"], &[19.0, 6.0]);

    // 7. Stratified 4-column Contingency table for CMH (3 strata × [a, b, c, d]).
    create_contingency_table(
        &mut session,
        "cmh-ct",
        &["Center_1", "Center_2", "Center_3"],
        &["a", "b", "c", "d"],
        &[&[14.0, 6.0, 7.0, 13.0], &[18.0, 8.0, 9.0, 15.0], &[12.0, 5.0, 6.0, 14.0]],
    );
    // 8. MultipleVariables table for CMH (with frequency count column).
    create_mv_table(
        &mut session,
        "cmh-mv",
        &[
            (
                "Exposure",
                "categorical",
                &[json!("Drug"), json!("Drug"), json!("Ctrl"), json!("Ctrl"), json!("Drug"), json!("Drug"), json!("Ctrl"), json!("Ctrl")],
            ),
            (
                "Outcome",
                "categorical",
                &[json!("Cure"), json!("Fail"), json!("Cure"), json!("Fail"), json!("Cure"), json!("Fail"), json!("Cure"), json!("Fail")],
            ),
            (
                "Stratum",
                "categorical",
                &[
                    json!("Site_A"),
                    json!("Site_A"),
                    json!("Site_A"),
                    json!("Site_A"),
                    json!("Site_B"),
                    json!("Site_B"),
                    json!("Site_B"),
                    json!("Site_B"),
                ],
            ),
            ("Count", "continuous", &[json!(15.0), json!(5.0), json!(8.0), json!(12.0), json!(20.0), json!(6.0), json!(9.0), json!(15.0)]),
        ],
    );

    let mut findings = Vec::new();
    let mut checked = 0usize;

    let cont_cases: Vec<(&str, &str, Value, f64)> = vec![
        (
            "2x2_fisher_wilson_all",
            "ct-2x2",
            json!({
                "method": "FisherExact",
                "compute_odds_and_risk_ratios": true,
                "compute_sensitivity_specificity": true,
                "diagnostic_ci_method": "Wilson",
                "compute_phi_and_cramers_v": true
            }),
            95.0,
        ),
        (
            "2x2_chisq_yates_cp_nnt",
            "ct-2x2",
            json!({
                "method": { "PearsonChiSquare": { "yates_continuity": true } },
                "compute_odds_and_risk_ratios": true,
                "compute_sensitivity_specificity": true,
                "diagnostic_ci_method": "ClopperPearson",
                "compute_phi_and_cramers_v": true,
                "nnt_treatment_row": 0, "nnt_outcome_column": 0, "nnt_outcome_is_adverse": false
            }),
            99.0,
        ),
        (
            "2x2_chisq_no_yates_min",
            "ct-2x2",
            json!({
                "method": { "PearsonChiSquare": { "yates_continuity": false } },
                "compute_odds_and_risk_ratios": false,
                "compute_sensitivity_specificity": false,
                "compute_phi_and_cramers_v": false
            }),
            95.0,
        ),
        (
            "2x2_g2",
            "ct-2x2",
            json!({
                "method": "LikelihoodRatioG2",
                "compute_odds_and_risk_ratios": true,
                "compute_sensitivity_specificity": false,
                "compute_phi_and_cramers_v": true
            }),
            95.0,
        ),
        (
            "2x2_barnard",
            "ct-2x2",
            json!({
                "method": "BarnardExact",
                "compute_odds_and_risk_ratios": true,
                "compute_sensitivity_specificity": false,
                "compute_phi_and_cramers_v": false
            }),
            95.0,
        ),
        (
            "2x2_mcnemar_phi_or_flags",
            "ct-2x2",
            json!({
                "method": "McNemarPaired",
                "compute_odds_and_risk_ratios": true,
                "compute_sensitivity_specificity": false,
                "compute_phi_and_cramers_v": true
            }),
            95.0,
        ),
        (
            "2x3_g2",
            "ct-2x3",
            json!({
                "method": "LikelihoodRatioG2",
                "compute_odds_and_risk_ratios": false,
                "compute_sensitivity_specificity": false,
                "compute_phi_and_cramers_v": true
            }),
            95.0,
        ),
        (
            "2x3_chisq_yates_ignored_on_rxc",
            "ct-2x3",
            json!({
                "method": { "PearsonChiSquare": { "yates_continuity": true } },
                "compute_odds_and_risk_ratios": false,
                "compute_sensitivity_specificity": false,
                "compute_phi_and_cramers_v": true
            }),
            95.0,
        ),
        (
            "2x3_fisher_mc_fallback",
            "ct-2x3",
            json!({
                "method": "FisherExact",
                "compute_odds_and_risk_ratios": false,
                "compute_sensitivity_specificity": false,
                "compute_phi_and_cramers_v": true
            }),
            95.0,
        ),
        (
            "2x3_fisher_large_n_chisq_fallback",
            "ct-2x3-huge",
            json!({
                "method": "FisherExact",
                "compute_odds_and_risk_ratios": false,
                "compute_sensitivity_specificity": false,
                "compute_phi_and_cramers_v": true
            }),
            95.0,
        ),
        (
            "2x3_trend",
            "ct-2x3",
            json!({
                "method": "CochranArmitageTrend",
                "compute_odds_and_risk_ratios": false,
                "compute_sensitivity_specificity": false,
                "compute_phi_and_cramers_v": false
            }),
            95.0,
        ),
        ("3x3_kappa_unweighted", "ct-3x3", json!({ "method": { "CohenKappa": { "weighting": "Unweighted" } } }), 95.0),
        ("3x3_kappa_linear", "ct-3x3", json!({ "method": { "CohenKappa": { "weighting": "Linear" } } }), 95.0),
        ("3x3_kappa_quadratic", "ct-3x3", json!({ "method": { "CohenKappa": { "weighting": "Quadratic" } } }), 99.0),
        ("fleiss_kappa", "ct-fleiss", json!({ "method": "FleissKappa" }), 95.0),
        ("gof_chisq_uniform", "pow-gof", json!({ "method": { "PearsonChiSquare": { "yates_continuity": false } } }), 95.0),
        (
            "gof_chisq_custom_ratios",
            "pow-gof",
            json!({
                "method": { "PearsonChiSquare": { "yates_continuity": false } },
                "expected_proportions": [0.25, 0.50, 0.25]
            }),
            95.0,
        ),
        ("exact_binomial_custom_p0", "pow-binom", json!({ "method": "ExactBinomial", "null_proportion": 0.6 }), 95.0),
    ];

    for (idx, (tag, src, kind_body, conf)) in cont_cases.into_iter().enumerate() {
        let full_body = patched_default_json::<ContingencySpec>(kind_body);
        let params = json!({
            "source_sheet_id": src,
            "confidence_percent": conf,
            "kind": { "Contingency": full_body }
        });
        if run_and_check_case(&mut session, "res-cont", params, &format!("Contingency/{tag}"), false, idx == 0, &mut findings) {
            checked += 1;
        }
    }

    // CMH stratified tests.
    for (tag, src, kind_body, conf) in [
        ("ct_cc_true", "cmh-ct", json!({ "continuity_correction": true }), 95.0),
        ("ct_cc_false_99", "cmh-ct", json!({ "continuity_correction": false }), 99.0),
        (
            "mv_with_counts",
            "cmh-mv",
            json!({
                "continuity_correction": true,
                "exposure_column": 0, "outcome_column": 1, "stratum_column": 2, "count_column": 3
            }),
            95.0,
        ),
    ] {
        let params = json!({
            "source_sheet_id": src,
            "confidence_percent": conf,
            "kind": { "CochranMantelHaenszel": kind_body }
        });
        if run_and_check_case(&mut session, "res-cmh", params, &format!("CMH/{tag}"), false, tag == "ct_cc_true", &mut findings) {
            checked += 1;
        }
    }

    assert_no_honesty_findings("honest_groups_contingency_and_cmh_matrix", checked, &findings);
}

#[test]
fn honest_groups_survival_competing_risks_and_roc_matrix() {
    let mut rng = DetRng::new(0x2026_1229_0030);
    let mut session = Session::new();

    // 1. Survival tables: 1-cohort, 2-cohort, 3-cohort.
    create_survival_table(
        &mut session,
        "surv-1",
        &["Cohort_A"],
        &[(3.0, &[Some(1.0)]), (6.0, &[Some(0.0)]), (9.0, &[Some(1.0)]), (12.0, &[Some(1.0)]), (16.0, &[Some(0.0)])],
    );
    create_survival_table(
        &mut session,
        "surv-2",
        &["Placebo", "Active"],
        &[
            (3.0, &[Some(1.0), None]),
            (5.0, &[Some(1.0), None]),
            (8.0, &[Some(0.0), None]),
            (10.0, &[Some(1.0), None]),
            (13.0, &[Some(1.0), None]),
            (6.0, &[None, Some(1.0)]),
            (11.0, &[None, Some(0.0)]),
            (15.0, &[None, Some(1.0)]),
            (20.0, &[None, Some(0.0)]),
            (25.0, &[None, Some(1.0)]),
        ],
    );
    create_survival_table(
        &mut session,
        "surv-3",
        &["Vehicle", "Low_Dose", "High_Dose"],
        &[
            (2.0, &[Some(1.0), None, None]),
            (4.0, &[Some(1.0), None, None]),
            (7.0, &[Some(1.0), None, None]),
            (10.0, &[Some(0.0), None, None]),
            (5.0, &[None, Some(1.0), None]),
            (9.0, &[None, Some(1.0), None]),
            (14.0, &[None, Some(0.0), None]),
            (18.0, &[None, Some(1.0), None]),
            (8.0, &[None, None, Some(0.0)]),
            (15.0, &[None, None, Some(1.0)]),
            (22.0, &[None, None, Some(0.0)]),
            (28.0, &[None, None, Some(1.0)]),
        ],
    );

    // 2. MV table for Cox PH & Competing Risks (24 rows with ties).
    let mut times = Vec::new();
    let mut status_bin = Vec::new();
    let mut status_cr = Vec::new();
    let mut x1 = Vec::new();
    let mut x2 = Vec::new();
    let mut arm = Vec::new();
    for i in 0..24 {
        let g = i % 3;
        let t = 2.0 + ((i / 2) as f64) * 2.5 + g as f64 * 1.5; // intentional ties across i pairs
        let st_b = if i % 4 == 0 { 0.0 } else { 1.0 };
        let st_c = match i % 5 {
            0 => 0.0,
            1 | 2 => 1.0,
            _ => 2.0,
        };
        times.push(json!(t));
        status_bin.push(json!(st_b));
        status_cr.push(json!(st_c));
        x1.push(json!(1.0 + (i as f64) * 0.4 + rng.noise(0.2)));
        x2.push(json!(10.0 + ((i * 3) % 7) as f64 + rng.noise(0.3)));
        arm.push(json!(["Ctrl", "Mid", "High"][g]));
    }
    create_mv_table(
        &mut session,
        "mv-surv",
        &[
            ("Time", "continuous", &times),
            ("Event", "continuous", &status_bin),
            ("CrStatus", "continuous", &status_cr),
            ("Age", "continuous", &x1),
            ("Score", "continuous", &x2),
            ("Arm", "categorical", &arm),
        ],
    );

    // 3. ROC tables: normal overlapping, single-obs fallback, small complete separation, large complete separation.
    let ctrl_norm: Vec<f64> = (0..18).map(|i| 10.0 + i as f64 * 0.5 + rng.noise(1.0)).collect();
    let case_norm: Vec<f64> = (0..18).map(|i| 15.0 + i as f64 * 0.5 + rng.noise(1.0)).collect();
    create_col_table_f64(&mut session, "roc-norm", "unpaired", &[("Healthy", &ctrl_norm), ("Disease", &case_norm)]);
    create_col_table_f64(&mut session, "roc-n1", "unpaired", &[("Healthy", &[1.0]), ("Disease", &[2.0, 3.0, 4.0, 5.0])]);
    create_col_table_f64(
        &mut session,
        "roc-sep-sm",
        "unpaired",
        &[("Healthy", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("Disease", &[20.0, 21.0, 22.0, 23.0, 24.0])],
    );
    let sep_lg_a: Vec<f64> = (1..=125).map(f64::from).collect();
    let sep_lg_b: Vec<f64> = (501..=625).map(f64::from).collect();
    create_col_table_f64(&mut session, "roc-sep-lg", "unpaired", &[("Healthy_Lg", &sep_lg_a), ("Disease_Lg", &sep_lg_b)]);

    let mut findings = Vec::new();
    let mut checked = 0usize;

    // --- Survival: Kaplan-Meier ---
    let km_cases: Vec<(&str, &str, Value, f64)> = vec![
        (
            "km_1cohort",
            "surv-1",
            json!({
                "log_rank_mantel_cox": true, "gehan_breslow_wilcoxon": false, "trend_test": false,
                "asymmetrical_greenwood_ci": true,
                "multiplicity": { "method": "None", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "km_2cohort_gbw_linear_rmst_median_ratio",
            "surv-2",
            json!({
                "log_rank_mantel_cox": true, "gehan_breslow_wilcoxon": true, "trend_test": false,
                "asymmetrical_greenwood_ci": false, "ratio_median_ci": true, "compute_rmst": true, "rmst_horizon": 12.0,
                "multiplicity": { "method": "TukeyHsd", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "km_2cohort_trend_requested",
            "surv-2",
            json!({
                "log_rank_mantel_cox": true, "gehan_breslow_wilcoxon": false, "trend_test": true,
                "asymmetrical_greenwood_ci": true,
                "multiplicity": { "method": "None", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "km_3cohort_trend_ratio_median_bonf",
            "surv-3",
            json!({
                "log_rank_mantel_cox": true, "gehan_breslow_wilcoxon": true, "trend_test": true,
                "asymmetrical_greenwood_ci": true, "ratio_median_ci": true, "compute_rmst": true, "rmst_horizon": 8.0,
                "multiplicity": { "method": "Bonferroni", "threshold": 0.01, "report_confidence_intervals": false }
            }),
            99.0,
        ),
        (
            "km_3cohort_holm_bonf",
            "surv-3",
            json!({
                "log_rank_mantel_cox": true, "gehan_breslow_wilcoxon": false, "trend_test": false,
                "asymmetrical_greenwood_ci": true,
                "multiplicity": { "method": "HolmBonferroni", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "km_3cohort_bh_fdr",
            "surv-3",
            json!({
                "log_rank_mantel_cox": true, "gehan_breslow_wilcoxon": false, "trend_test": false,
                "asymmetrical_greenwood_ci": true,
                "multiplicity": { "method": "BenjaminiHochbergFdr", "threshold": 0.10, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "km_3cohort_fisher_lsd",
            "surv-3",
            json!({
                "log_rank_mantel_cox": true, "gehan_breslow_wilcoxon": false, "trend_test": false,
                "asymmetrical_greenwood_ci": true,
                "multiplicity": { "method": "FisherLsd", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "km_3cohort_tamhane_fallback_sidak",
            "surv-3",
            json!({
                "log_rank_mantel_cox": true, "gehan_breslow_wilcoxon": false, "trend_test": false,
                "asymmetrical_greenwood_ci": true,
                "multiplicity": { "method": "TamhaneT2", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "km_3cohort_tukey_fallback_bonf",
            "surv-3",
            json!({
                "log_rank_mantel_cox": true, "gehan_breslow_wilcoxon": false, "trend_test": false,
                "asymmetrical_greenwood_ci": true,
                "multiplicity": { "method": "TukeyHsd", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "km_3cohort_selected_pairs_1",
            "surv-3",
            json!({
                "log_rank_mantel_cox": true, "gehan_breslow_wilcoxon": false, "trend_test": false,
                "asymmetrical_greenwood_ci": true,
                "multiplicity": { "method": "Sidak", "threshold": 0.05, "report_confidence_intervals": false, "selected_pairs": [[0, 2]] }
            }),
            95.0,
        ),
        (
            "km_mv_3cohort_ctrl_0",
            "mv-surv",
            json!({
                "log_rank_mantel_cox": true, "gehan_breslow_wilcoxon": false, "trend_test": false,
                "asymmetrical_greenwood_ci": true,
                "mv_time_column": 0, "mv_status_column": 1, "mv_group_column": 5,
                "multiplicity": { "method": "HolmSidak", "threshold": 0.05, "report_confidence_intervals": false, "control_column": 0 }
            }),
            95.0,
        ),
    ];

    for (idx, (tag, src, km_body, conf)) in km_cases.into_iter().enumerate() {
        let params = json!({
            "source_sheet_id": src,
            "confidence_percent": conf,
            "kind": { "Survival": { "KaplanMeier": km_body } }
        });
        if run_and_check_case(&mut session, "res-km", params, &format!("KM/{tag}"), false, idx == 1, &mut findings) {
            checked += 1;
        }
    }

    // --- Survival: Cox Proportional Hazards ---
    let cox_cases: Vec<(&str, Value, f64)> = vec![
        (
            "cox_efron_wald",
            json!({
                "time_column": 0, "status_column": 1, "predictor_columns": [3, 4],
                "reference_levels": [], "tie_method": "Efron", "ci_method": "Wald",
                "emit_cox_snell_residuals": true
            }),
            95.0,
        ),
        (
            "cox_breslow_profile",
            json!({
                "time_column": 0, "status_column": 1, "predictor_columns": [3, 4],
                "reference_levels": [], "tie_method": "Breslow", "ci_method": "ProfileLikelihood",
                "covariate_profiles": [{ "label": "LowRisk", "numeric_values": [[3, 2.0], [4, 11.0]] }]
            }),
            99.0,
        ),
        (
            "cox_exact_nested_formula",
            json!({
                "time_column": 0, "status_column": 1, "predictor_columns": [3, 4],
                "reference_levels": [], "tie_method": "Exact", "ci_method": "Wald",
                "formula": { "include_intercept": false, "terms": [{ "Main": 3 }, { "Main": 4 }, { "Interaction2": [3, 4] }] },
                "nested_comparison": { "include_intercept": false, "terms": [{ "Main": 3 }] }
            }),
            95.0,
        ),
    ];

    for (tag, cox_body, conf) in cox_cases {
        let params = json!({
            "source_sheet_id": "mv-surv",
            "confidence_percent": conf,
            "kind": { "Survival": { "CoxProportionalHazards": cox_body } }
        });
        if run_and_check_case(&mut session, "res-cox", params, &format!("CoxPH/{tag}"), false, false, &mut findings) {
            checked += 1;
        }
    }

    // Quasi-separated Cox data to exercise ProfileLikelihood -> Wald fallback.
    create_mv_table(
        &mut session,
        "mv-cox-sep",
        &[
            ("Time", "continuous", &[json!(1.0), json!(2.0), json!(3.0), json!(4.0), json!(5.0), json!(6.0), json!(7.0), json!(8.0)]),
            ("Event", "continuous", &[json!(1.0), json!(1.0), json!(1.0), json!(1.0), json!(0.0), json!(0.0), json!(0.0), json!(0.0)]),
            ("SepPred", "continuous", &[json!(1.0), json!(1.0), json!(1.0), json!(1.0), json!(0.0), json!(0.0), json!(0.0), json!(0.0)]),
        ],
    );
    let cox_sep_params = json!({
        "source_sheet_id": "mv-cox-sep",
        "confidence_percent": 95.0,
        "allow_failed": true,
        "kind": {
            "Survival": {
                "CoxProportionalHazards": {
                    "time_column": 0, "status_column": 1, "predictor_columns": [2],
                    "reference_levels": [], "tie_method": "Efron", "ci_method": "ProfileLikelihood"
                }
            }
        }
    });
    if run_and_check_case(&mut session, "res-cox-sep", cox_sep_params, "CoxPH/quasi_sep_profile_fallback", true, false, &mut findings) {
        checked += 1;
    }

    // --- CompetingRisks ---
    let cr_cases: Vec<(&str, Value, f64)> = vec![
        (
            "cr_3arm_rho0_loglog",
            json!({ "time_column": 0, "status_column": 2, "group_column": 5, "censored_code": 0.0, "primary_event_code": 1.0, "competing_event_code": 2.0, "gray_rho": 0.0, "log_log_ci": true }),
            95.0,
        ),
        (
            "cr_3arm_rho1_linear",
            json!({ "time_column": 0, "status_column": 2, "group_column": 5, "censored_code": 0.0, "primary_event_code": 1.0, "gray_rho": 1.0, "log_log_ci": false }),
            99.0,
        ),
        (
            "cr_single_cohort_no_gray",
            json!({ "time_column": 0, "status_column": 2, "group_column": null, "censored_code": 0.0, "primary_event_code": 1.0, "gray_rho": 0.0, "log_log_ci": true }),
            95.0,
        ),
    ];
    for (tag, cr_body, conf) in cr_cases {
        let params = json!({
            "source_sheet_id": "mv-surv",
            "confidence_percent": conf,
            "kind": { "CompetingRisks": cr_body }
        });
        if run_and_check_case(&mut session, "res-cr", params, &format!("CompetingRisks/{tag}"), false, false, &mut findings) {
            checked += 1;
        }
    }

    // --- ROC Curve ---
    let roc_cases: Vec<(&str, &str, Value, f64)> = vec![
        ("delong_normal", "roc-norm", json!({ "ci_method": "DeLong" }), 95.0),
        ("hanley_mcneil_normal", "roc-norm", json!({ "ci_method": "HanleyMcNeil", "prespecified_cutpoint": 14.5 }), 99.0),
        ("newcombe_normal", "roc-norm", json!({ "ci_method": "Newcombe" }), 95.0),
        ("hanley_n1_wilson_fallback", "roc-n1", json!({ "ci_method": "HanleyMcNeil" }), 95.0),
        ("delong_sep_sm_wilson_exact", "roc-sep-sm", json!({ "ci_method": "DeLong" }), 95.0),
        ("delong_sep_lg_wilson_asymp", "roc-sep-lg", json!({ "ci_method": "DeLong" }), 95.0),
        ("newcombe_sep_sm", "roc-sep-sm", json!({ "ci_method": "Newcombe" }), 95.0),
    ];
    for (tag, src, roc_body, conf) in roc_cases {
        let params = json!({
            "source_sheet_id": src,
            "confidence_percent": conf,
            "kind": { "RocCurve": roc_body }
        });
        if run_and_check_case(&mut session, "res-roc", params, &format!("ROC/{tag}"), false, tag == "delong_normal", &mut findings) {
            checked += 1;
        }
    }

    assert_no_honesty_findings("honest_groups_survival_competing_risks_and_roc_matrix", checked, &findings);
}

#[test]
fn categorical_hypotheses_engine_validation_and_counts_report() {
    let mut session = Session::new();
    create_pow_table(&mut session, "pow-h", &["A", "B", "C"], &[30.0, 50.0, 20.0]);
    create_pow_table(&mut session, "pow-b", &["Yes", "No"], &[7.0, 3.0]);

    session
        .execute(
            "analysis.run",
            json!({ "sheet_id": "g-pct", "source_sheet_id": "pow-h", "kind": "contingency", "method": "pearson", "expected_input_mode": "proportions", "expected_proportions": [25.0, 50.0, 25.0] }),
        )
        .unwrap();
    session
        .execute(
            "analysis.run",
            json!({ "sheet_id": "g-cnt", "source_sheet_id": "pow-h", "kind": "contingency", "method": "pearson", "expected_input_mode": "counts", "expected_proportions": [25.0, 50.0, 25.0] }),
        )
        .unwrap();
    let chi_p = session.document().result_sheet(&SheetId::new("g-pct")).unwrap().lookup_scalar("Goodness-of-fit chi-square", None).unwrap();
    let chi_c = session.document().result_sheet(&SheetId::new("g-cnt")).unwrap().lookup_scalar("Goodness-of-fit chi-square", None).unwrap();
    assert!((chi_p - chi_c).abs() < 1e-12);
    let md_cnt = generate_methods_report(session.document(), &SheetId::new("g-cnt"), ReportFormat::Markdown).unwrap();
    assert!(md_cnt.contains("Expected counts were specified directly (25, 50, 25; sum = 100)"), "got: {md_cnt}");

    session
        .execute("analysis.run", json!({ "sheet_id": "b-h", "source_sheet_id": "pow-b", "kind": "exact_binomial", "null_proportion": 0.25 }))
        .unwrap();
    let md_bin = generate_methods_report(session.document(), &SheetId::new("b-h"), ReportFormat::Markdown).unwrap();
    assert!(md_bin.contains("null proportion p0 = 0.25 (H0: p = 0.25)"), "got: {md_bin}");

    for bad in [
        json!({ "sheet_id": "bad1", "source_sheet_id": "pow-h", "kind": "contingency", "method": "pearson", "expected_input_mode": "equal", "expected_proportions": [1.0, 1.0, 1.0] }),
        json!({ "sheet_id": "bad2", "source_sheet_id": "pow-h", "kind": "contingency", "method": "pearson", "expected_input_mode": "counts" }),
        json!({ "sheet_id": "bad3", "source_sheet_id": "pow-h", "kind": "contingency", "method": "pearson", "expected_input_mode": "proportions", "expected_proportions": [1.0, 0.0, 1.0] }),
        json!({ "sheet_id": "bad4", "source_sheet_id": "pow-b", "kind": "exact_binomial", "null_proportion": 0.0 }),
        json!({ "sheet_id": "bad5", "source_sheet_id": "pow-b", "kind": "exact_binomial", "null_proportion": 1.0 }),
    ] {
        assert!(session.execute("analysis.run", bad.clone()).is_err(), "expected error for {bad}");
    }
}
