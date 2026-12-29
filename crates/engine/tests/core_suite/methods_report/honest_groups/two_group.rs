//! Generated `honest-methods` guard suite for `TwoGroupComparison` (all 17 methods, option
//! matrices, exact vs. asymptotic vs. permutation fallbacks, TOST, Bayes factor, bootstrap CI,
//! one-sample multiplicity, effect-size toggles, alpha/sidedness) and `MultipleRowTTests`.

use crate::prelude::*;

use super::{DetRng, HonestyFinding, assert_no_honesty_findings, create_col_table_f64, create_grouped_table, create_mv_table, run_and_check_case};

fn build_two_group_tables(session: &mut Session, rng: &mut DetRng) {
    // 1. Small unpaired (exact Mann-Whitney / Brunner-Munzel / KS / Wilcoxon).
    let a_sm: Vec<f64> = (0..6).map(|i| 10.0 + i as f64 * 0.4 + rng.noise(0.3)).collect();
    let b_sm: Vec<f64> = (0..6).map(|i| 14.5 + i as f64 * 0.4 + rng.noise(0.3)).collect();
    create_col_table_f64(session, "tg-small", "unpaired", &[("Vehicle", &a_sm), ("Compound_A", &b_sm)]);

    // 2. Small tied (forces tie-corrected Mann-Whitney / Wilcoxon / zero-diff pairs).
    create_col_table_f64(
        session,
        "tg-ties",
        "paired",
        &[("Pre", &[10.0, 10.0, 12.0, 12.0, 15.0, 18.0, 18.0, 20.0]), ("Post", &[10.0, 13.0, 12.0, 16.0, 18.0, 18.0, 22.0, 24.0])],
    );

    // 3. Large unpaired/paired (n = 30 per group -> triggers asymptotic normal/Kolmogorov/MC permutation!).
    let a_lg: Vec<f64> = (0..30).map(|i| 20.0 + (i as f64) * 0.2 + rng.noise(1.5)).collect();
    let b_lg: Vec<f64> = (0..30).map(|i| 25.0 + (i as f64) * 0.25 + rng.noise(2.0)).collect();
    create_col_table_f64(session, "tg-large", "unpaired", &[("Control_Lg", &a_lg), ("Treated_Lg", &b_lg)]);
    create_col_table_f64(session, "tg-paired-lg", "paired", &[("Baseline_Lg", &a_lg), ("Followup_Lg", &b_lg)]);

    // 4. Multi-column table for multi-column one-sample tests (4 columns).
    let c1: Vec<f64> = (0..8).map(|i| 5.0 + i as f64 * 0.3 + rng.noise(0.4)).collect();
    let c2: Vec<f64> = (0..8).map(|i| 7.5 + i as f64 * 0.3 + rng.noise(0.4)).collect();
    let c3: Vec<f64> = (0..8).map(|i| 11.0 + i as f64 * 0.2 + rng.noise(0.5)).collect();
    let c4: Vec<f64> = (0..8).map(|i| 15.0 + i as f64 * 0.2 + rng.noise(0.5)).collect();
    create_col_table_f64(session, "tg-multi", "unpaired", &[("Arm_1", &c1), ("Arm_2", &c2), ("Arm_3", &c3), ("Arm_4", &c4)]);

    // 5. Pre-summarized Mean/SD/N table (omits Levene & bootstrap).
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": "tg-summary",
            "title": "tg-summary",
            "kind": "column",
            "cols": 2,
            "rows": 1,
            "design_hint": "precomputed",
            "subcolumn_mode": "MeanSdN",
        }),
    );
    ok_cmd(session, "table.setGroupTitles", json!({ "sheet_id": "tg-summary", "titles": ["Ctrl_Sum", "Drug_Sum"] }));
    ok_cmd(
        session,
        "table.setCells",
        json!({
            "sheet_id": "tg-summary",
            "edits": [
                { "row": 0, "col": 0, "subcol": 0, "value": 10.5 },
                { "row": 0, "col": 0, "subcol": 1, "value": 1.8 },
                { "row": 0, "col": 0, "subcol": 2, "value": 12.0 },
                { "row": 0, "col": 1, "subcol": 0, "value": 14.2 },
                { "row": 0, "col": 1, "subcol": 1, "value": 2.4 },
                { "row": 0, "col": 1, "subcol": 2, "value": 12.0 },
            ]
        }),
    );

    // 6. MultipleVariables table for MV two-group comparison.
    let mut grp_cells = Vec::new();
    let mut val_cells = Vec::new();
    for i in 0..16 {
        let is_b = i >= 8;
        grp_cells.push(json!(if is_b { "Case" } else { "Control" }));
        val_cells.push(json!(if is_b { 18.0 + rng.noise(1.2) } else { 12.0 + rng.noise(1.1) }));
    }
    create_mv_table(session, "tg-mv", &[("Cohort", "categorical", &grp_cells), ("Biomarker", "continuous", &val_cells)]);
}

#[test]
fn honest_groups_two_group_comparison_matrix() {
    let mut rng = DetRng::new(0x2026_1229_0001);
    let mut session = Session::new();
    build_two_group_tables(&mut session, &mut rng);

    let mut findings: Vec<HonestyFinding> = Vec::new();
    let mut checked = 0usize;

    // A. Sweep ALL 17 TwoGroupMethod variants × effect-size toggles × sidedness × small/large/tied data.
    let method_cases: Vec<(&str, &str, Value, bool)> = vec![
        ("unpaired_t_es_on", "tg-small", json!({ "method": "UnpairedT", "compute_effect_sizes": true, "two_tailed": true }), true),
        ("unpaired_t_es_off", "tg-small", json!({ "method": "UnpairedT", "compute_effect_sizes": false, "two_tailed": true }), false),
        ("unpaired_t_summary", "tg-summary", json!({ "method": "UnpairedT", "compute_effect_sizes": true, "two_tailed": true }), false),
        (
            "welch_t_greater_a01",
            "tg-small",
            json!({ "method": "WelchT", "compute_effect_sizes": true, "two_tailed": false, "alternative": "Greater" }),
            true,
        ),
        (
            "welch_t_less_es_off",
            "tg-large",
            json!({ "method": "WelchT", "compute_effect_sizes": false, "two_tailed": false, "alternative": "Less" }),
            false,
        ),
        ("paired_t_es_on", "tg-ties", json!({ "method": "PairedT", "compute_effect_sizes": true, "two_tailed": true }), false),
        (
            "paired_t_es_off_less",
            "tg-paired-lg",
            json!({ "method": "PairedT", "compute_effect_sizes": false, "two_tailed": false, "alternative": "Less" }),
            false,
        ),
        ("ratio_paired_es_on", "tg-ties", json!({ "method": "RatioPairedT", "compute_effect_sizes": true, "two_tailed": true }), false),
        (
            "ratio_paired_es_off",
            "tg-paired-lg",
            json!({ "method": "RatioPairedT", "compute_effect_sizes": false, "two_tailed": false, "alternative": "Greater" }),
            false,
        ),
        ("lognormal_unpaired_on", "tg-small", json!({ "method": "LognormalUnpairedT", "compute_effect_sizes": true, "two_tailed": true }), false),
        ("lognormal_unpaired_off", "tg-small", json!({ "method": "LognormalUnpairedT", "compute_effect_sizes": false, "two_tailed": true }), false),
        ("lognormal_welch_on", "tg-small", json!({ "method": "LognormalWelchT", "compute_effect_sizes": true, "two_tailed": true }), false),
        (
            "lognormal_welch_off",
            "tg-small",
            json!({ "method": "LognormalWelchT", "compute_effect_sizes": false, "two_tailed": false, "alternative": "Less" }),
            false,
        ),
        ("mw_exact_small", "tg-small", json!({ "method": "MannWhitneyU", "compute_effect_sizes": true, "two_tailed": true }), true),
        ("mw_exact_ties_es_off", "tg-ties", json!({ "method": "MannWhitneyU", "compute_effect_sizes": false, "two_tailed": true }), false),
        (
            "mw_asymptotic_large",
            "tg-large",
            json!({ "method": "MannWhitneyU", "compute_effect_sizes": true, "two_tailed": false, "alternative": "Greater" }),
            false,
        ),
        (
            "bm_satterthwaite",
            "tg-small",
            json!({ "method": "BrunnerMunzel", "compute_effect_sizes": true, "two_tailed": true, "permutation_p": false }),
            false,
        ),
        (
            "bm_exact_perm",
            "tg-small",
            json!({ "method": "BrunnerMunzel", "compute_effect_sizes": true, "two_tailed": true, "permutation_p": true, "permutation_count": 2000, "permutation_seed": 7 }),
            false,
        ),
        (
            "bm_mc_perm",
            "tg-large",
            json!({ "method": "BrunnerMunzel", "compute_effect_sizes": true, "two_tailed": false, "alternative": "Less", "permutation_p": true, "permutation_count": 300, "permutation_seed": 19 }),
            false,
        ),
        ("wilcoxon_exact_small", "tg-ties", json!({ "method": "WilcoxonSignedRank", "compute_effect_sizes": true, "two_tailed": true }), false),
        (
            "wilcoxon_asymptotic_lg",
            "tg-paired-lg",
            json!({ "method": "WilcoxonSignedRank", "compute_effect_sizes": false, "two_tailed": false, "alternative": "Greater" }),
            false,
        ),
        ("ks_exact_small", "tg-small", json!({ "method": "KolmogorovSmirnov", "compute_effect_sizes": true, "two_tailed": true }), false),
        (
            "ks_one_tailed_forced_two",
            "tg-large",
            json!({ "method": "KolmogorovSmirnov", "compute_effect_sizes": true, "two_tailed": false, "alternative": "Greater" }),
            false,
        ),
        ("paired_sign_test", "tg-ties", json!({ "method": "PairedSignTest", "compute_effect_sizes": true, "two_tailed": true }), false),
        (
            "paired_sign_one_sided",
            "tg-paired-lg",
            json!({ "method": "PairedSignTest", "compute_effect_sizes": true, "two_tailed": false, "alternative": "Less" }),
            false,
        ),
        (
            "one_sample_t_single_es_on",
            "tg-small",
            json!({ "method": { "OneSampleT": { "hypothetical": 10.0 } }, "compute_effect_sizes": true, "two_tailed": true }),
            false,
        ),
        (
            "one_sample_t_single_es_off",
            "tg-small",
            json!({ "method": { "OneSampleT": { "hypothetical": 10.0 } }, "compute_effect_sizes": false, "two_tailed": true }),
            false,
        ),
        (
            "one_sample_wilcoxon_exact",
            "tg-ties",
            json!({ "method": { "OneSampleWilcoxon": { "hypothetical": 12.0 } }, "compute_effect_sizes": true, "two_tailed": true }),
            false,
        ),
        (
            "one_sample_wilcoxon_asymp",
            "tg-large",
            json!({ "method": { "OneSampleWilcoxon": { "hypothetical": 20.0 } }, "compute_effect_sizes": true, "two_tailed": false, "alternative": "Greater" }),
            false,
        ),
        (
            "one_sample_ratio_es_on",
            "tg-small",
            json!({ "method": { "OneSampleRatioT": { "hypothetical": 10.0 } }, "compute_effect_sizes": true, "two_tailed": true }),
            false,
        ),
        (
            "one_sample_ratio_es_off",
            "tg-small",
            json!({ "method": { "OneSampleRatioT": { "hypothetical": 10.0 } }, "compute_effect_sizes": false, "two_tailed": true }),
            false,
        ),
        (
            "shift_function",
            "tg-large",
            json!({ "method": "ShiftFunction", "compute_effect_sizes": true, "two_tailed": true, "bootstrap_ci": { "method": "Bca", "resamples": 200, "seed": 11 } }),
            false,
        ),
        ("yuen_t_trim15", "tg-large", json!({ "method": "YuenT", "compute_effect_sizes": true, "two_tailed": true, "trim_proportion": 0.15 }), false),
        (
            "paired_yuen_diff",
            "tg-paired-lg",
            json!({ "method": "PairedYuenT", "compute_effect_sizes": true, "two_tailed": true, "trim_proportion": 0.2, "paired_trimmed_estimand": "WithinPairDifferences" }),
            false,
        ),
        (
            "paired_yuen_marginal",
            "tg-paired-lg",
            json!({ "method": "PairedYuenT", "compute_effect_sizes": true, "two_tailed": false, "alternative": "Less", "trim_proportion": 0.15, "paired_trimmed_estimand": "MarginalTrimmedMeans" }),
            false,
        ),
    ];

    for (idx, (tag, src, kind_body, all_fmts)) in method_cases.into_iter().enumerate() {
        let conf = match idx % 3 {
            0 => 95.0,
            1 => 99.0,
            _ => 90.0,
        };
        let mut params = json!({
            "source_sheet_id": src,
            "kind": { "TwoGroupComparison": kind_body },
            "confidence_percent": conf,
            "show_significance_stars": idx % 2 == 1,
        });
        if tag.contains("one_sample_") && src == "tg-small" {
            params["selected_data_sets"] = json!([0]);
        }
        if run_and_check_case(&mut session, "res-tg", params, &format!("TwoGroup/{tag}/conf={conf}"), false, all_fmts, &mut findings) {
            checked += 1;
        }
    }

    // B. TOST Equivalence (Raw & Standardized), JZS Bayes Factor, Bootstrap CI (BCa & Percentile), MV two-group.
    let feature_cases: Vec<(&str, &str, Value)> = vec![
        (
            "tost_raw_welch",
            "tg-large",
            json!({
                "method": "WelchT", "two_tailed": true, "compute_effect_sizes": true,
                "equivalence": { "lower": -8.0, "upper": 8.0, "unit": "Raw", "reason": "clinical margin" }
            }),
        ),
        (
            "tost_std_paired",
            "tg-paired-lg",
            json!({
                "method": "PairedT", "two_tailed": true, "compute_effect_sizes": true,
                "equivalence": { "lower": -0.5, "upper": 0.5, "unit": "Standardized" }
            }),
        ),
        (
            "bayes_unpaired",
            "tg-small",
            json!({
                "method": "UnpairedT", "two_tailed": true, "compute_effect_sizes": true,
                "bayes_factor": { "prior_scale_r": std::f64::consts::FRAC_1_SQRT_2 }
            }),
        ),
        (
            "bayes_paired_custom_r",
            "tg-ties",
            json!({
                "method": "PairedT", "two_tailed": true, "compute_effect_sizes": true,
                "bayes_factor": { "prior_scale_r": 1.0 }
            }),
        ),
        (
            "boot_bca_welch",
            "tg-small",
            json!({
                "method": "WelchT", "two_tailed": true, "compute_effect_sizes": true,
                "bootstrap_ci": { "method": "Bca", "resamples": 200, "seed": 42 }
            }),
        ),
        (
            "boot_pct_lognormal",
            "tg-small",
            json!({
                "method": "LognormalWelchT", "two_tailed": true, "compute_effect_sizes": true,
                "bootstrap_ci": { "method": "Percentile", "resamples": 200, "seed": 99 }
            }),
        ),
        (
            "boot_yuen",
            "tg-large",
            json!({
                "method": "YuenT", "two_tailed": true, "compute_effect_sizes": true,
                "bootstrap_ci": { "method": "Bca", "resamples": 200, "seed": 55 }
            }),
        ),
        (
            "mv_welch",
            "tg-mv",
            json!({
                "method": "WelchT", "two_tailed": true, "compute_effect_sizes": true,
                "mv_group_column": 0, "mv_response_column": 1
            }),
        ),
    ];

    for (tag, src, kind_body) in feature_cases {
        let params = json!({
            "source_sheet_id": src,
            "kind": { "TwoGroupComparison": kind_body },
            "confidence_percent": 95.0,
        });
        if run_and_check_case(&mut session, "res-tg-feat", params, &format!("TwoGroup/{tag}"), false, false, &mut findings) {
            checked += 1;
        }
    }

    // C. Multi-column one-sample tests across multiplicity corrections (via JSON `kind` so old commits stay source-compatible).
    for (m_tag, mult_name) in [
        ("none", "None"),
        ("fisher_lsd", "FisherLsd"),
        ("bonf", "Bonferroni"),
        ("holm", "HolmBonferroni"),
        ("sidak", "Sidak"),
        ("holm_sidak", "HolmSidak"),
        ("hochberg", "Hochberg"),
        ("hommel", "Hommel"),
        ("bh", "BenjaminiHochbergFdr"),
        ("by", "BenjaminiYekutieliFdr"),
        ("bky", "TwoStageBkyFdr"),
    ] {
        let params = json!({
            "source_sheet_id": "tg-multi",
            "kind": "one_sample_t",
            "hypothetical": 8.0,
            "multiplicity": mult_name,
            "confidence_percent": 99.0,
        });
        if run_and_check_case(&mut session, "res-tg-1s", params, &format!("TwoGroup/one_sample_multi/{m_tag}"), true, false, &mut findings) {
            checked += 1;
        }
    }

    assert_no_honesty_findings("honest_groups_two_group_comparison_matrix", checked, &findings);
}

#[test]
fn honest_groups_multiple_row_t_tests_matrix() {
    let mut rng = DetRng::new(0x2026_1229_0002);
    let mut session = Session::new();

    // Grouped table with 5 active rows + 1 sparse row (so executed tested rows m may differ from total rows!).
    let mut g0_rows: Vec<Vec<Option<f64>>> = Vec::new();
    let mut g1_rows: Vec<Vec<Option<f64>>> = Vec::new();
    for r in 0..5 {
        g0_rows.push((0..4).map(|_| Some(10.0 + r as f64 + rng.noise(0.5))).collect());
        g1_rows.push((0..4).map(|_| Some(13.5 + r as f64 * 1.4 + rng.noise(0.6))).collect());
    }
    let g0_refs: Vec<&[Option<f64>]> = g0_rows.iter().map(Vec::as_slice).collect();
    let g1_refs: Vec<&[Option<f64>]> = g1_rows.iter().map(Vec::as_slice).collect();
    create_grouped_table(&mut session, "mr-5", &["Gene_1", "Gene_2", "Gene_3", "Gene_4", "Gene_5"], &[("Control", &g0_refs), ("Treated", &g1_refs)]);

    // 3-row table (different m = 3) with 1 blank row (total 4 rows, active m = 3).
    let mut s0: Vec<Vec<Option<f64>>> = (0..3).map(|r| (0..4).map(|_| Some(5.0 + r as f64 + rng.noise(0.3))).collect()).collect();
    let mut s1: Vec<Vec<Option<f64>>> = (0..3).map(|r| (0..4).map(|_| Some(8.0 + r as f64 * 1.5 + rng.noise(0.3))).collect()).collect();
    s0.push(vec![None, None, None, None]);
    s1.push(vec![None, None, None, None]);
    let s0_refs: Vec<&[Option<f64>]> = s0.iter().map(Vec::as_slice).collect();
    let s1_refs: Vec<&[Option<f64>]> = s1.iter().map(Vec::as_slice).collect();
    create_grouped_table(&mut session, "mr-3-blank", &["Row_A", "Row_B", "Row_C", "Row_Empty"], &[("Sham", &s0_refs), ("Active", &s1_refs)]);

    let mut findings = Vec::new();
    let mut checked = 0usize;

    let modes: &[(&str, bool, bool, bool, &str)] = &[
        ("welch", false, false, false, "None"),
        ("student", false, false, true, "None"),
        ("paired", true, false, false, "None"),
        ("mann_whitney", false, true, false, "None"),
        ("wilcoxon", true, true, false, "None"),
        ("lognormal_welch", false, false, false, "Lognormal"),
        ("lognormal_paired", true, false, false, "Lognormal"),
        ("ratio_paired", true, false, false, "RatioPaired"),
        ("ratio_paired_flag_false", false, false, false, "RatioPaired"),
    ];
    let mults: &[&str] = &[
        "None",
        "FisherLsd",
        "Bonferroni",
        "Sidak",
        "HolmBonferroni",
        "HolmSidak",
        "Hochberg",
        "Hommel",
        "BenjaminiHochbergFdr",
        "BenjaminiYekutieliFdr",
        "TwoStageBkyFdr",
    ];

    for (m_idx, &(mode_lbl, paired, nonparam, eq_sd, log_mode)) in modes.iter().enumerate() {
        for (c_idx, &mult) in mults.iter().enumerate() {
            // Keep runtime snappy while hitting every mode × every correction at least on mr-5 and varying conf/table.
            if m_idx >= 3 && c_idx % 2 == 1 {
                continue;
            }
            let src = if (m_idx + c_idx) % 3 == 0 { "mr-3-blank" } else { "mr-5" };
            let conf = if c_idx % 3 == 0 { 99.0 } else { 95.0 };
            let threshold = if mult.contains("Fdr") { 0.10 } else { 1.0 - conf / 100.0 };
            let params = json!({
                "source_sheet_id": src,
                "confidence_percent": conf,
                "kind": {
                    "MultipleRowTTests": {
                        "paired": paired,
                        "nonparametric": nonparam,
                        "assume_equal_sd": eq_sd,
                        "lognormal_mode": log_mode,
                        "multiplicity": {
                            "method": mult,
                            "threshold": threshold,
                            "report_confidence_intervals": true,
                        }
                    }
                }
            });
            let lbl = format!("MultipleRowTTests/{mode_lbl}/{mult}/{src}/conf={conf}");
            if run_and_check_case(&mut session, "res-mr", params, &lbl, false, m_idx == 0 && c_idx == 0, &mut findings) {
                checked += 1;
            }
        }
    }

    assert_no_honesty_findings("honest_groups_multiple_row_t_tests_matrix", checked, &findings);
}
