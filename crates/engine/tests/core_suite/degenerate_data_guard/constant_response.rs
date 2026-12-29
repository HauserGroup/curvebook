#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Constant-response, ±1-ULP-constant, constant-difference, constant-but-distinct, and zero-event
//! guards across all analyzable CurveBook analysis, regression, curve-fitting, and transform kinds.
//!
//! Catches `CB-2110`, `CB-2112`, and all zero-variance / rounding-dust siblings across the engine.

use super::{
    AuditOpts, ExpectedFinding, MvCol, Report, ViolationKind, audit_result_sheet, create_column_nums, create_column_sheet, create_contingency_sheet,
    create_grouped_replicates, create_mv_sheet, create_nested_sheet, create_pow_sheet, create_survival_sheet, create_three_way_grouped_session,
    create_xy_single, create_xy_subcols, new_session, run_allow_failed,
};
use crate::prelude::*;

/// Dyadic + non-dyadic constant response levels spanning tiny to huge magnitudes.
const CONSTANT_LEVELS: &[(&str, f64)] =
    &[("zero", 0.0), ("5.0", 5.0), ("0.1", 0.1), ("0.3", 0.3), ("0.7", 0.7), ("7.4", 7.4), ("98.6", 98.6), ("1e-9", 1e-9), ("1e12", 1e12)];

/// Positive non-dyadic subset (safe for lognormal/ratio/Poisson/Lineweaver-Burk).
const POS_CONSTANTS: &[(&str, f64)] = &[("0.1", 0.1), ("0.3", 0.3), ("7.4", 7.4), ("98.6", 98.6), ("1e-9", 1e-9)];

/// 0.1 + 0.2 differs from 0.3 by exactly +1 ULP (`5.55e-17`).
fn ulp_pair(k: usize) -> (Vec<f64>, Vec<f64>) {
    (vec![0.3; k], vec![0.1_f64 + 0.2_f64; k])
}

type RmDataset = (String, Vec<f64>, Vec<f64>, Vec<f64>);

/// Concatenated `[0.3; k] ++ [0.1+0.2; k]` (constant up to 1 ULP).
fn ulp_split_vec(k: usize) -> Vec<f64> {
    let mut v = vec![0.3; k];
    v.extend(std::iter::repeat_n(0.1_f64 + 0.2_f64, k));
    v
}

// ---------------------------------------------------------------------------
// 1. One-Way, Factorial, ANCOVA, and Nested ANOVA (CB-2110 & siblings)
// ---------------------------------------------------------------------------

#[test]
fn constant_response_anova_factorial_ancova_and_nested() {
    let mut report = Report::default();

    // 1a. OneWayAnova across dyadic/non-dyadic constants, unequal sizes, and 1-ULP jitter.
    let one_way_methods: &[(&str, Value, AuditOpts)] = &[
        (
            "ordinary",
            json!({ "kind": "ordinary_one_way_anova", "multiplicity": "tukey_hsd", "compute_effect_sizes": true }),
            AuditOpts::constant_null(),
        ),
        ("ordinary_dunnett", json!({ "kind": "ordinary_one_way_anova", "multiplicity": "dunnett", "control_column": 0 }), AuditOpts::constant_null()),
        ("ordinary_trend", json!({ "kind": "ordinary_one_way_anova", "multiplicity": "linear_trend" }), AuditOpts::constant_null()),
        ("ordinary_holm", json!({ "kind": "ordinary_one_way_anova", "multiplicity": "holm" }), AuditOpts::constant_null()),
        ("welch", json!({ "kind": "welch_anova", "multiplicity": "games_howell" }), AuditOpts::constant_null()),
        ("brown_forsythe", json!({ "kind": "brown_forsythe", "multiplicity": "games_howell" }), AuditOpts::constant_null()),
        ("kruskal", json!({ "kind": "kruskal_wallis", "multiplicity": "dunn_rank_sum" }), AuditOpts::constant_null()),
        ("trimmed", json!({ "kind": "trimmed_means_anova", "multiplicity": "holm" }), AuditOpts::constant_null()),
    ];

    for &(lbl, c) in CONSTANT_LEVELS {
        // Unequal sizes (n = 3, 6, 7) catch non-dyadic mean/SS rounding dust (CB-2110).
        let g0 = vec![c; 3];
        let g1 = vec![c; 6];
        let g2 = vec![c; 7];
        let mut s = new_session();
        create_column_nums(&mut s, "d", "unpaired", &[&g0, &g1, &g2]);
        for (m_name, base_params, opts) in one_way_methods {
            let mut p = base_params.clone();
            p["source_sheet_id"] = json!("d");
            p["sheet_id"] = json!("r");
            let case = format!("one_way/{m_name}/const_{lbl}_unequal_3_6_7");
            if let Some(sheet) = run_allow_failed(&mut s, "stats.run", p, &case, &mut report) {
                audit_result_sheet(&sheet, &case, *opts, &mut report);
            }
        }
    }

    // Equal-size RM, Friedman, RM-REML (CS/AR1/Unstructured), and Lognormal One-Way on 0.1, 0.7, 98.6, 1-ULP.
    let rm_datasets: Vec<RmDataset> = vec![
        ("const_0.1_n7".to_owned(), vec![0.1; 7], vec![0.1; 7], vec![0.1; 7]),
        ("const_0.7_n11".to_owned(), vec![0.7; 11], vec![0.7; 11], vec![0.7; 11]),
        ("const_98.6_n10".to_owned(), vec![98.6; 10], vec![98.6; 10], vec![98.6; 10]),
        ("ulp_jitter_n6".to_owned(), vec![0.3; 6], vec![0.1_f64 + 0.2_f64; 6], vec![0.3; 6]),
    ];
    for (tag, g0, g1, g2) in &rm_datasets {
        let mut s = new_session();
        create_column_nums(&mut s, "d", "paired", &[g0, g1, g2]);
        let specs: &[(&str, Value, AuditOpts)] = &[
            (
                "rm_classical",
                json!({ "kind": "rm_one_way_anova", "geisser_greenhouse": true, "multiplicity": "tukey_hsd" }),
                AuditOpts::constant_null(),
            ),
            (
                "rm_reml_cs",
                json!({ "kind": "rm_one_way_anova", "mixed_effects_reml": true, "residual_covariance": "compound_symmetry" }),
                AuditOpts::constant_null_continuous_model(),
            ),
            (
                "rm_reml_ar1",
                json!({ "kind": "rm_one_way_anova", "mixed_effects_reml": true, "residual_covariance": "ar1" }),
                AuditOpts::constant_null_continuous_model(),
            ),
            (
                "rm_reml_un",
                json!({ "kind": "rm_one_way_anova", "mixed_effects_reml": true, "residual_covariance": "unstructured" }),
                AuditOpts::constant_null_continuous_model(),
            ),
            ("friedman", json!({ "kind": "friedman", "multiplicity": "dunn_rank_sum" }), AuditOpts::constant_null()),
            ("lognormal_ord", json!({ "kind": "lognormal_one_way_anova", "multiplicity": "tukey_hsd" }), AuditOpts::constant_null()),
        ];
        for (m_name, base_params, opts) in specs {
            let mut p = base_params.clone();
            p["source_sheet_id"] = json!("d");
            p["sheet_id"] = json!("r");
            let case = format!("one_way/{m_name}/{tag}");
            if let Some(sheet) = run_allow_failed(&mut s, "stats.run", p, &case, &mut report) {
                audit_result_sheet(&sheet, &case, *opts, &mut report);
            }
        }
    }

    // Constant-but-distinct groups: must NOT emit F=Inf/P=0 with SE=0 or zero-width CIs.
    {
        let mut s = new_session();
        create_column_nums(&mut s, "d", "unpaired", &[&[5.0, 5.0, 5.0], &[6.0, 6.0, 6.0], &[7.0, 7.0, 7.0]]);
        for (m_name, params) in [
            ("ordinary_tukey", json!({ "kind": "ordinary_one_way_anova", "multiplicity": "tukey_hsd" })),
            ("welch_gh", json!({ "kind": "welch_anova", "multiplicity": "games_howell" })),
            ("ordinary_dunnett", json!({ "kind": "ordinary_one_way_anova", "multiplicity": "dunnett", "control_column": 0 })),
        ] {
            let mut p = params;
            p["source_sheet_id"] = json!("d");
            p["sheet_id"] = json!("r");
            let case = format!("one_way/{m_name}/constant_distinct_5_6_7");
            if let Some(sheet) = run_allow_failed(&mut s, "stats.run", p, &case, &mut report) {
                audit_result_sheet(&sheet, &case, AuditOpts::constant_distinct_groups(), &mut report);
            }
        }
    }

    // 1b. Two-Way & Three-Way Factorial ANOVA (ordinary, RM, REML CS/AR1/Unstructured).
    for &(lbl, c) in &[("0.1", 0.1), ("7.4", 7.4), ("0.0", 0.0)] {
        let mut s = new_session();
        let row = [Some(c), Some(c), Some(c)];
        let col: Vec<&[Option<f64>]> = vec![&row, &row, &row];
        create_grouped_replicates(&mut s, "g2", 3, &[&col, &col]);
        let fac_specs: &[(&str, Value, AuditOpts)] = &[
            ("two_way_ord", json!({ "kind": "two_way_anova", "repeated_measures": "none", "multiplicity": "tukey_hsd" }), AuditOpts::constant_null()),
            (
                "two_way_rm_row",
                json!({ "kind": "two_way_anova", "repeated_measures": "row_factor_matched", "sphericity_correction": "greenhouse_geisser" }),
                AuditOpts::constant_null(),
            ),
            (
                "two_way_rm_both",
                json!({ "kind": "two_way_anova", "repeated_measures": "both_factors_matched", "sphericity_correction": "greenhouse_geisser" }),
                AuditOpts::constant_null(),
            ),
            (
                "two_way_reml_cs",
                json!({ "kind": "two_way_anova", "repeated_measures": "row_factor_matched", "mixed_effects_reml": true, "residual_covariance": "compound_symmetry" }),
                AuditOpts::constant_null_continuous_model(),
            ),
            (
                "two_way_reml_ar1",
                json!({ "kind": "two_way_anova", "repeated_measures": "row_factor_matched", "mixed_effects_reml": true, "residual_covariance": "ar1" }),
                AuditOpts::constant_null_continuous_model(),
            ),
            (
                "two_way_reml_un",
                json!({ "kind": "two_way_anova", "repeated_measures": "row_factor_matched", "mixed_effects_reml": true, "residual_covariance": "unstructured" }),
                AuditOpts::constant_null_continuous_model(),
            ),
        ];
        for (name, base_p, opts) in fac_specs {
            let mut p = base_p.clone();
            p["source_sheet_id"] = json!("g2");
            p["sheet_id"] = json!("r");
            let case = format!("factorial/{name}/const_{lbl}");
            if let Some(sheet) = run_allow_failed(&mut s, "stats.run", p, &case, &mut report) {
                audit_result_sheet(&sheet, &case, *opts, &mut report);
            }
        }
    }

    // Three-way grouped ANOVA on constant 0.1 & 1-ULP jitter.
    for (tag, val_fn) in [
        ("const_0.1", Box::new(|_c: usize, _r: usize, _s: usize| 0.1) as Box<dyn Fn(usize, usize, usize) -> f64>),
        ("ulp_jitter", Box::new(|c: usize, _r: usize, _s: usize| if c.is_multiple_of(2) { 0.3 } else { 0.1 + 0.2 })),
    ] {
        let mut s = create_three_way_grouped_session("g3", val_fn);
        for (name, params, opts) in [
            ("three_way_ord", json!({ "kind": "three_way_anova", "repeated_measures": "none" }), AuditOpts::constant_null()),
            (
                "three_way_rm",
                json!({ "kind": "three_way_anova", "repeated_measures": "row_factor_matched", "sphericity_correction": "greenhouse_geisser" }),
                AuditOpts::constant_null(),
            ),
            (
                "three_way_reml",
                json!({ "kind": "three_way_anova", "repeated_measures": "row_factor_matched", "mixed_effects_reml": true }),
                AuditOpts::constant_null_continuous_model(),
            ),
        ] {
            let mut p = params;
            p["source_sheet_id"] = json!("g3");
            p["sheet_id"] = json!("r");
            let case = format!("factorial/{name}/{tag}");
            if let Some(sheet) = run_allow_failed(&mut s, "stats.run", p, &case, &mut report) {
                audit_result_sheet(&sheet, &case, opts, &mut report);
            }
        }
    }

    // 1c. ANCOVA (constant Y = 0.1, 7.4, 1-ULP, and exact noiseless linear signal).
    let cov_x: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 1.5, 2.5, 3.5, 4.5, 5.5, 1.2, 2.2, 3.2, 4.2, 5.2].into_iter().map(Some).collect();
    let grp: Vec<&str> = ["A", "A", "A", "A", "A", "B", "B", "B", "B", "B", "C", "C", "C", "C", "C"].to_vec();
    for (tag, ys, opts) in [
        ("const_0.1", vec![Some(0.1); 15], AuditOpts::constant_null()),
        ("const_7.4", vec![Some(7.4); 15], AuditOpts::constant_null()),
        ("ulp_jitter", ulp_split_vec(8).into_iter().take(15).map(Some).collect(), AuditOpts::constant_null()),
        ("exact_zero_resid", cov_x.iter().map(|x| x.map(|v| 2.0 * v + 1.0)).collect(), AuditOpts::constant_distinct_groups()),
    ] {
        let mut s = new_session();
        create_mv_sheet(&mut s, "mv-anc", &[MvCol::Num("Y", &ys), MvCol::Cat("Group", &grp), MvCol::Num("Cov", &cov_x)]);
        let p = json!({
            "source_sheet_id": "mv-anc",
            "sheet_id": "r",
            "kind": "ancova",
            "response_column": 0,
            "group_column": 1,
            "covariate_columns": [2],
            "ss_type": "TypeIII",
            "test_homogeneity_of_slopes": true,
            "multiplicity": "holm",
        });
        let case = format!("ancova/{tag}");
        if let Some(sheet) = run_allow_failed(&mut s, "stats.run", p, &case, &mut report) {
            audit_result_sheet(&sheet, &case, opts, &mut report);
        }
    }

    // 1d. Nested t-test & Nested ANOVA on constant 0.1 and 1-ULP jitter.
    for (tag, v0, v1) in [("const_0.1", 0.1, 0.1), ("ulp_jitter", 0.3, 0.1 + 0.2)] {
        let r0 = [Some(v0), Some(v0), Some(v0)];
        let r1 = [Some(v1), Some(v1), Some(v1)];
        let col0: Vec<&[Option<f64>]> = vec![&r0, &r0, &r0, &r0];
        let col1: Vec<&[Option<f64>]> = vec![&r1, &r1, &r1, &r1];
        let mut s = new_session();
        create_nested_sheet(&mut s, "nest2", 3, &[&col0, &col1]);
        let case_t = format!("nested/nested_t/{tag}");
        if let Some(sheet) =
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "nest2", "sheet_id": "rt", "kind": "nested_t" }), &case_t, &mut report)
        {
            audit_result_sheet(&sheet, &case_t, AuditOpts::constant_null(), &mut report);
        }
        create_nested_sheet(&mut s, "nest3", 3, &[&col0, &col1, &col0]);
        let case_a = format!("nested/nested_anova/{tag}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "nest3", "sheet_id": "ra", "kind": "nested_anova", "multiplicity": "tukey_hsd" }),
            &case_a,
            &mut report,
        ) {
            audit_result_sheet(&sheet, &case_a, AuditOpts::constant_null(), &mut report);
        }
    }

    report.finish("constant_response_anova_factorial_ancova_and_nested");
}

// ---------------------------------------------------------------------------
// 2. Two-Group Comparisons & Multiple Row t-Tests
// ---------------------------------------------------------------------------

#[test]
fn constant_response_two_group_and_multiple_row_tests() {
    let mut report = Report::default();

    let two_group_methods = [
        "unpaired_t",
        "welch_t",
        "paired_t",
        "ratio_paired_t",
        "lognormal_t",
        "lognormal_welch_t",
        "mann_whitney",
        "wilcoxon",
        "paired_sign_test",
        "kolmogorov_smirnov",
        "brunner_munzel",
        "yuen_t",
        "paired_yuen_t",
        "shift_function",
    ];

    // 2a. Identical constant 0.1 & 7.4, plus ±1-ULP identical `[0.3; 10]` vs `[0.1+0.2; 10]`.
    let (u_a, u_b) = ulp_pair(10);
    let datasets: Vec<(&str, Vec<f64>, Vec<f64>, AuditOpts)> = vec![
        ("const_0.1_n7", vec![0.1; 7], vec![0.1; 7], AuditOpts::constant_null()),
        ("const_7.4_n10", vec![7.4; 10], vec![7.4; 10], AuditOpts::constant_null()),
        ("ulp_pair_n10", u_a, u_b, AuditOpts::constant_null()),
        // Constant non-zero paired difference (diff == 0.1 up to float rounding!).
        ("const_paired_diff_0.1", vec![1.1, 2.1, 3.1, 4.1, 5.1], vec![1.0, 2.0, 3.0, 4.0, 5.0], AuditOpts::constant_distinct_groups()),
        // Constant paired ratio (ratio == 3.0 up to float rounding!).
        ("const_paired_ratio_3", vec![0.3, 0.6, 0.9, 1.2, 1.5], vec![0.1, 0.2, 0.3, 0.4, 0.5], AuditOpts::constant_distinct_groups()),
        // Constant-but-distinct groups `[5;5]` vs `[6;5]`.
        ("const_distinct_5_vs_6", vec![5.0; 5], vec![6.0; 5], AuditOpts::constant_distinct_groups()),
    ];

    for (tag, a, b, opts) in &datasets {
        let mut s = new_session();
        create_column_nums(&mut s, "d", "paired", &[a, b]);
        for &m in &two_group_methods {
            let case = format!("two_group/{m}/{tag}");
            if let Some(sheet) =
                run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "d", "sheet_id": "r", "kind": m }), &case, &mut report)
            {
                audit_result_sheet(&sheet, &case, *opts, &mut report);
            }
        }
    }

    // 2b. One-sample tests on constant & 1-ULP-constant columns against matching hypothetical value.
    for (tag, vals, hyp, ratio_hyp) in [("const_0.1", vec![0.1; 7], 0.1, 0.1), ("ulp_jitter", ulp_split_vec(4), 0.3, 0.3)] {
        let mut s = new_session();
        create_column_nums(&mut s, "d1", "unpaired", &[&vals]);
        for (m, h) in [("one_sample_t", hyp), ("one_sample_wilcoxon", hyp), ("one_sample_ratio_t", ratio_hyp)] {
            let case = format!("two_group/{m}/{tag}");
            if let Some(sheet) = run_allow_failed(
                &mut s,
                "stats.run",
                json!({ "source_sheet_id": "d1", "sheet_id": "r", "kind": m, "hypothetical": h }),
                &case,
                &mut report,
            ) {
                audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), &mut report);
            }
        }
    }

    // 2c. MultipleRowTTests on constant & 1-ULP-constant grouped tables (unpaired, paired, nonparametric, lognormal).
    {
        let r_a = [Some(0.3), Some(0.3), Some(0.3), Some(0.3), Some(0.3)];
        let r_b = [Some(0.1_f64 + 0.2_f64), Some(0.1_f64 + 0.2_f64), Some(0.1_f64 + 0.2_f64), Some(0.1_f64 + 0.2_f64), Some(0.1_f64 + 0.2_f64)];
        let c_a: Vec<&[Option<f64>]> = vec![&r_a, &r_a, &r_a];
        let c_b: Vec<&[Option<f64>]> = vec![&r_b, &r_b, &r_b];
        let mut s = new_session();
        create_grouped_replicates(&mut s, "mr", 5, &[&c_a, &c_b]);
        for (tag, extra) in [
            ("unpaired_welch", json!({ "paired": false, "assume_equal_sd": false, "nonparametric": false })),
            ("unpaired_student", json!({ "paired": false, "assume_equal_sd": true, "nonparametric": false })),
            ("paired", json!({ "paired": true, "nonparametric": false })),
            ("nonparametric", json!({ "paired": false, "nonparametric": true })),
            ("lognormal", json!({ "paired": false, "lognormal_mode": "lognormal" })),
        ] {
            let mut p = extra;
            p["source_sheet_id"] = json!("mr");
            p["sheet_id"] = json!("r");
            p["kind"] = json!("multiple_row_t_tests");
            let case = format!("multiple_row_t_tests/{tag}/ulp_jitter");
            if let Some(sheet) = run_allow_failed(&mut s, "stats.run", p, &case, &mut report) {
                audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), &mut report);
            }
        }

        // F5b explicit tracking: paired parametric MultipleRowTTests on 1-ULP-varying zero differences
        // (`[0.3, 2.3, 3.3, 2.3, 3.3]` vs `[0.1+0.2, 2.1+0.2, 3.1+0.2, 2.1+0.2, 3.1+0.2]`, true diff = 0)
        // and constant non-zero differences (`[1.1..5.1]` vs `[1.0..5.0]`, true diff = 0.1 with 1-ULP dust).
        let n_a = [Some(0.3), Some(2.3), Some(3.3), Some(2.3), Some(3.3)];
        let n_b = [Some(0.1_f64 + 0.2_f64), Some(2.1_f64 + 0.2_f64), Some(3.1_f64 + 0.2_f64), Some(2.1_f64 + 0.2_f64), Some(3.1_f64 + 0.2_f64)];
        let cn_a: Vec<&[Option<f64>]> = vec![&n_a, &n_a];
        let cn_b: Vec<&[Option<f64>]> = vec![&n_b, &n_b];
        let mut s_null = new_session();
        create_grouped_replicates(&mut s_null, "mr-ulp-null", 5, &[&cn_a, &cn_b]);
        let case_f5b_null = "multiple_row_t_tests/paired/ulp_zero_paired_diff";
        if let Some(sheet) = run_allow_failed(
            &mut s_null,
            "stats.run",
            json!({ "source_sheet_id": "mr-ulp-null", "sheet_id": "r", "kind": "multiple_row_t_tests", "paired": true, "nonparametric": false }),
            case_f5b_null,
            &mut report,
        ) {
            audit_result_sheet(&sheet, case_f5b_null, AuditOpts::constant_null(), &mut report);
        }

        let d_a = [Some(1.1), Some(2.1), Some(3.1), Some(4.1), Some(5.1)];
        let d_b = [Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0)];
        let cd_a: Vec<&[Option<f64>]> = vec![&d_a, &d_a];
        let cd_b: Vec<&[Option<f64>]> = vec![&d_b, &d_b];
        let mut s_diff = new_session();
        create_grouped_replicates(&mut s_diff, "mr-ulp-diff", 5, &[&cd_a, &cd_b]);
        let case_f5b_diff = "multiple_row_t_tests/paired/const_paired_diff_0.1";
        if let Some(sheet) = run_allow_failed(
            &mut s_diff,
            "stats.run",
            json!({ "source_sheet_id": "mr-ulp-diff", "sheet_id": "r", "kind": "multiple_row_t_tests", "paired": true, "nonparametric": false }),
            case_f5b_diff,
            &mut report,
        ) {
            audit_result_sheet(&sheet, case_f5b_diff, AuditOpts::constant_distinct_groups(), &mut report);
        }
    }

    const EXPECTED: &[ExpectedFinding] = &[ExpectedFinding {
        id: "F5b",
        kind: ViolationKind::FalseSignificance,
        case: "multiple_row_t_tests/paired/ulp_zero_paired_diff",
        expected_count: 10,
        pinned_by: "crates/engine/tests/core_suite/statistical_analyses_and_validation.rs:581-610",
    }];
    report.finish_with_expected("constant_response_two_group_and_multiple_row_tests", EXPECTED);
}

// ---------------------------------------------------------------------------
// 3. Linear, Deming, Simple Logistic, Nonlinear, and GLM (CB-2112 & siblings)
// ---------------------------------------------------------------------------

#[test]
fn constant_response_regression_curve_fit_and_glm() {
    let mut report = Report::default();
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];

    // 3a. LinearRegression (single & 2-dataset compare_linear_lines, plus constant X = 0.1, plus origin sanity).
    for &(lbl, c) in POS_CONSTANTS {
        let mut s = new_session();
        let ys = vec![c; xs.len()];
        create_xy_single(&mut s, "xy1", &xs, &[&ys]);
        let case = format!("linear/unconstrained/const_{lbl}");
        if let Some(sheet) =
            run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy1", "sheet_id": "r", "kind": "linear" }), &case, &mut report)
        {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), &mut report);
        }

        // Two-dataset compare_linear_lines (slopes/intercepts ANCOVA): catches compare_linear_lines rounding dust!
        create_xy_single(&mut s, "xy2", &xs, &[&ys, &ys]);
        let case_cmp = format!("linear/compare_lines/const_{lbl}");
        if let Some(sheet) =
            run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy2", "sheet_id": "rc", "kind": "linear" }), &case_cmp, &mut report)
        {
            audit_result_sheet(&sheet, &case_cmp, AuditOpts::constant_null(), &mut report);
        }

        // Deming regression on constant Y.
        let case_dem = format!("deming/const_{lbl}");
        if let Some(sheet) =
            run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy1", "sheet_id": "rd", "kind": "deming" }), &case_dem, &mut report)
        {
            audit_result_sheet(&sheet, &case_dem, AuditOpts::constant_null(), &mut report);
        }
    }

    // Constant non-dyadic X = [0.1; 6] with varying Y must fail cleanly (never bogus huge slope/SE).
    {
        let mut s = new_session();
        create_xy_single(&mut s, "xy-cx", &[0.1; 6], &[&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]]);
        let case = "linear/constant_x_0.1";
        if let Some(sheet) =
            run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy-cx", "sheet_id": "r", "kind": "linear" }), case, &mut report)
        {
            if sheet.is_computed_up_to_date() {
                report.push(ViolationKind::DegenerateSparseOrRankFailure, case, "linear regression succeeded on constant X=0.1 instead of failing");
            }
            audit_result_sheet(&sheet, case, AuditOpts::basic_hygiene(), &mut report);
        }
        // Positive sanity: force_through_origin=true on y=0.1 legitimately has R^2 in (0, 1), NOT 1.0.
        create_xy_single(&mut s, "xy-orig", &xs, &[&[0.1; 6]]);
        let case_orig = "linear/force_through_origin_const_0.1";
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "fit.run",
            json!({ "source_sheet_id": "xy-orig", "sheet_id": "ro", "kind": "linear", "force_through_origin": true }),
            case_orig,
            &mut report,
        ) {
            audit_result_sheet(&sheet, case_orig, AuditOpts::basic_hygiene(), &mut report);
            if let Some(r2) = sheet.lookup_scalar("R2", None)
                && (r2 - 1.0).abs() < 1e-9
            {
                report.push(ViolationKind::FalsePerfectFit, case_orig, format!("origin-constrained R2={r2} falsely equals 1.0"));
            }
        }
    }

    // 3b. SimpleLogisticRegression on all-0 and all-1 outcomes.
    for (tag, y_val) in [("all_zero", 0.0), ("all_one", 1.0)] {
        let mut s = new_session();
        create_xy_single(&mut s, "sl", &xs, &[&vec![y_val; xs.len()]]);
        let case = format!("simple_logistic/{tag}");
        if let Some(sheet) =
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "sl", "sheet_id": "r", "kind": "simple_logistic" }), &case, &mut report)
        {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), &mut report);
        }
    }

    // 3c. NonlinearRegression: straight_line, polynomial_2, 4PL, exponential — unweighted, WLS 1/Y^2 & 1/X^2,
    //     PoissonDeviance, model comparisons (Extra-SS F & AICc), profile CIs, and replicate lack-of-fit.
    for &(lbl, c) in &[("0.1", 0.1), ("7.4", 7.4)] {
        let mut s = new_session();
        create_xy_single(&mut s, "nl", &xs, &[&vec![c; xs.len()]]);
        let nl_cases: &[(&str, Value, AuditOpts)] = &[
            ("straight_line_unw", json!({ "kind": "nonlinear", "equation_id": "straight_line" }), AuditOpts::constant_null()),
            (
                "straight_line_prof_ci",
                json!({ "kind": "nonlinear", "equation_id": "straight_line", "profile_likelihood_ci": true }),
                AuditOpts::constant_null(),
            ),
            (
                "straight_line_wls_y2",
                json!({ "kind": "nonlinear", "equation_id": "straight_line", "weighting": "relative_square" }),
                AuditOpts::constant_null(),
            ),
            (
                "straight_line_wls_x2",
                json!({ "kind": "nonlinear", "equation_id": "straight_line", "weighting": "inverse_x2" }),
                AuditOpts::constant_null(),
            ),
            (
                "straight_line_poisson",
                json!({ "kind": "nonlinear", "equation_id": "straight_line", "method": "PoissonDeviance" }),
                AuditOpts::constant_null(),
            ),
            (
                "poly2_cmp_f",
                json!({ "kind": "nonlinear", "equation_id": "polynomial_2", "comparison": { "ExtraSumOfSquaresF": { "alternative_equation_id": "straight_line" } } }),
                AuditOpts::constant_null(),
            ),
            (
                "poly2_cmp_aicc",
                json!({ "kind": "nonlinear", "equation_id": "polynomial_2", "comparison": { "Aicc": { "alternative_equation_id": "straight_line" } } }),
                AuditOpts::constant_null(),
            ),
            ("exp_decay", json!({ "kind": "nonlinear", "equation_id": "exponential_one_phase_decay" }), AuditOpts::constant_null()),
        ];
        for (name, base_p, opts) in nl_cases {
            let mut p = base_p.clone();
            p["source_sheet_id"] = json!("nl");
            p["sheet_id"] = json!("r");
            let case = format!("nonlinear/{name}/const_{lbl}");
            if let Some(sheet) = run_allow_failed(&mut s, "fit.run", p, &case, &mut report) {
                audit_result_sheet(&sheet, &case, *opts, &mut report);
            }
        }

        // 4PL on log-dose X with constant Y.
        create_xy_single(&mut s, "nl4", &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0], &[&[c; 7]]);
        let case_4pl = format!("nonlinear/4pl/const_{lbl}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "fit.run",
            json!({ "source_sheet_id": "nl4", "sheet_id": "r4", "kind": "nonlinear", "equation_id": "log_agonist_vs_response_4pl" }),
            &case_4pl,
            &mut report,
        ) {
            audit_result_sheet(&sheet, &case_4pl, AuditOpts::constant_null(), &mut report);
        }

        // Replicates table for lack-of-fit, homoscedasticity, and runs-test diagnostics.
        let r_c = [Some(c), Some(c), Some(c)];
        let col_c: Vec<&[Option<f64>]> = vec![&r_c; xs.len()];
        create_xy_subcols(&mut s, "nl-rep", "raw_replicates", Some(3), &xs, &[&col_c]);
        let case_rep = format!("nonlinear/straight_line_replicates_diagnostics/const_{lbl}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "fit.run",
            json!({ "source_sheet_id": "nl-rep", "sheet_id": "rr", "kind": "nonlinear", "equation_id": "straight_line" }),
            &case_rep,
            &mut report,
        ) {
            audit_result_sheet(&sheet, &case_rep, AuditOpts::constant_null(), &mut report);
        }
    }

    // 3d. GeneralizedLinearModel: linear (with & without intercept), logistic, Poisson, QuasiPoisson, NegBin.
    let x_pred: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0].into_iter().map(Some).collect();
    let y_exact_2x: Vec<Option<f64>> = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0].into_iter().map(Some).collect();
    let mut no_int_exact_opts = AuditOpts::constant_distinct_groups();
    no_int_exact_opts.check_no_fake_likelihood = true;
    for (tag, kind, ys, extra, opts) in [
        ("linear_intercept_0.1", "linear_glm", vec![Some(0.1); 8], json!({}), AuditOpts::constant_null_continuous_model()),
        (
            "linear_no_intercept_zero",
            "linear_glm",
            vec![Some(0.0); 8],
            json!({ "formula": { "include_intercept": false, "terms": [{ "Main": 1 }] } }),
            AuditOpts::constant_null_continuous_model(),
        ),
        (
            "linear_no_intercept_exact_zero_resid",
            "linear_glm",
            y_exact_2x,
            json!({ "formula": { "include_intercept": false, "terms": [{ "Main": 1 }] } }),
            no_int_exact_opts,
        ),
        ("linear_ulp", "linear_glm", ulp_split_vec(4).into_iter().map(Some).collect(), json!({}), AuditOpts::constant_null_continuous_model()),
        ("logistic_all_zero", "logistic_glm", vec![Some(0.0); 8], json!({}), AuditOpts::constant_null()),
        ("logistic_all_one", "logistic_glm", vec![Some(1.0); 8], json!({}), AuditOpts::constant_null()),
        ("poisson_const_5", "poisson_glm", vec![Some(5.0); 8], json!({}), AuditOpts::constant_null()),
        ("quasipoisson_const_5", "poisson_glm", vec![Some(5.0); 8], json!({ "dispersion_mode": "quasi_poisson" }), AuditOpts::constant_null()),
        ("negbin_const_5", "negbin_glm", vec![Some(5.0); 8], json!({}), AuditOpts::constant_null()),
    ] {
        let mut s = new_session();
        create_mv_sheet(&mut s, "mv-glm", &[MvCol::Num("Y", &ys), MvCol::Num("X", &x_pred)]);
        let mut p = extra;
        p["source_sheet_id"] = json!("mv-glm");
        p["sheet_id"] = json!("r");
        p["kind"] = json!(kind);
        p["response_column"] = json!(0);
        p["predictor_columns"] = json!([1]);
        let case = format!("glm/{tag}");
        if let Some(sheet) = run_allow_failed(&mut s, "stats.run", p, &case, &mut report) {
            audit_result_sheet(&sheet, &case, opts, &mut report);
        }
    }

    report.finish("constant_response_regression_curve_fit_and_glm");
}

// ---------------------------------------------------------------------------
// 4. Multivariate, MANOVA, Survival, Competing Risks, Contingency, ROC,
//    Outliers, Bland-Altman, Passing-Bablok, Descriptive, Levene, Freq,
//    PValueStack, and Transforms
// ---------------------------------------------------------------------------

#[test]
fn constant_response_multivariate_survival_categorical_and_transforms() {
    let mut report = Report::default();
    audit_multivariate_and_manova(&mut report);
    audit_survival_and_competing_risks(&mut report);
    audit_contingency_and_roc(&mut report);
    audit_descriptive_outliers_and_agreement(&mut report);
    audit_constant_transforms(&mut report);
    report.finish("constant_response_multivariate_survival_categorical_and_transforms");
}

fn audit_multivariate_and_manova(report: &mut Report) {
    let ramp: Vec<Option<f64>> = (1..=10).map(|i| Some(i as f64)).collect();
    let const_01: Vec<Option<f64>> = vec![Some(0.1); 10];
    let ulp_10: Vec<Option<f64>> = ulp_split_vec(5).into_iter().map(Some).collect();
    let ulp_miss: Vec<Option<f64>> =
        vec![Some(0.3), Some(0.3), Some(0.1_f64 + 0.2_f64), None, Some(0.3), Some(0.3), Some(0.1_f64 + 0.2_f64), Some(0.3), None, Some(0.3)];

    for (tag, y1, y2) in [("const_0.1_vs_ramp", &ramp, &const_01), ("ulp_vs_ramp", &ramp, &ulp_10), ("ulp_vs_ulp", &ulp_10, &ulp_10)] {
        let mut s = new_session();
        create_mv_sheet(&mut s, "mv-c", &[MvCol::Num("V1", y1), MvCol::Num("V2", y2)]);
        for method in ["pearson", "spearman", "kendall"] {
            let case = format!("correlation/{method}/{tag}");
            if let Some(sheet) = run_allow_failed(
                &mut s,
                "stats.run",
                json!({ "source_sheet_id": "mv-c", "sheet_id": "r", "kind": "correlation", "method": method }),
                &case,
                report,
            ) {
                audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), report);
            }
        }
    }

    let mut s = new_session();
    let x2: Vec<Option<f64>> = [2.0, 1.0, 4.0, 3.0, 6.0, 5.0, 8.0, 7.0, 10.0, 9.0].into_iter().map(Some).collect();
    create_mv_sheet(&mut s, "mv-p", &[MvCol::Num("Y_ulp", &ulp_10), MvCol::Num("X1", &ramp), MvCol::Num("X2", &x2)]);
    for std_flag in [true, false] {
        let case = format!("pca/std_{std_flag}/with_ulp_col");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "mv-p", "sheet_id": "rp", "kind": "pca", "standardize": std_flag, "parallel_analysis_seed": 42 }),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
        }
    }
    let case_pcr = "pcr/const_ulp_outcome";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "mv-p", "sheet_id": "rpcr", "kind": "pcr", "pcr_outcome_column": 0, "selected_data_sets": [1, 2], "parallel_analysis_seed": 42 }),
        case_pcr,
        report,
    ) {
        audit_result_sheet(&sheet, case_pcr, AuditOpts::constant_null(), report);
    }
    let case_km = "kmeans_anova/with_ulp_feature";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "mv-p", "sheet_id": "rkm", "kind": "kmeans", "k_means_k": 2, "emit_anova_tab": true }),
        case_km,
        report,
    ) {
        audit_result_sheet(&sheet, case_km, AuditOpts::basic_hygiene(), report);
    }
    create_mv_sheet(&mut s, "mv-mice", &[MvCol::Num("Y_miss", &ulp_miss), MvCol::Num("X1", &ramp)]);
    let case_mice = "mice/ulp_constant_with_missing";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "mv-mice", "sheet_id": "rm", "kind": "mice", "imputations_m": 5, "max_iters": 5, "seed": 42, "response_column": 0, "predictor_columns": [1] }),
        case_mice,
        report,
    ) {
        audit_result_sheet(&sheet, case_mice, AuditOpts::constant_null(), report);
    }

    let mut sm = new_session();
    let grp = ["A", "A", "A", "A", "A", "B", "B", "B", "B", "B"];
    create_mv_sheet(&mut sm, "mv-man", &[MvCol::Cat("Group", &grp), MvCol::Num("Y1", &const_01), MvCol::Num("Y2", &ulp_10)]);
    let case = "manova/both_const_and_ulp";
    if let Some(sheet) = run_allow_failed(
        &mut sm,
        "stats.run",
        json!({ "source_sheet_id": "mv-man", "sheet_id": "r", "kind": "manova", "group_column": 0, "response_columns": [1, 2] }),
        case,
        report,
    ) {
        audit_result_sheet(&sheet, case, AuditOpts::constant_null(), report);
    }
}

fn audit_survival_and_competing_risks(report: &mut Report) {
    let mut s = new_session();
    create_survival_sheet(
        &mut s,
        "surv-cen",
        &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
        &[&[Some(0.0), Some(0.0), Some(0.0), None, None, None], &[None, None, None, Some(0.0), Some(0.0), Some(0.0)]],
    );
    let case_cen = "survival/km_rmst/all_censored";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "surv-cen", "sheet_id": "rcen", "kind": "kaplan_meier", "compute_rmst": true, "rmst_horizon": 3.0 }),
        case_cen,
        report,
    ) {
        audit_result_sheet(&sheet, case_cen, AuditOpts::constant_null(), report);
    }

    create_survival_sheet(
        &mut s,
        "surv-tied",
        &[5.0, 5.0, 5.0, 5.0, 10.0, 10.0, 10.0, 10.0],
        &[
            &[Some(1.0), Some(1.0), Some(1.0), Some(1.0), None, None, None, None],
            &[None, None, None, None, Some(1.0), Some(1.0), Some(1.0), Some(1.0)],
        ],
    );
    let case_tied = "survival/km_rmst/all_tied_events_per_group";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "surv-tied", "sheet_id": "rtied", "kind": "kaplan_meier", "compute_rmst": true, "rmst_horizon": 10.0 }),
        case_tied,
        report,
    ) {
        audit_result_sheet(&sheet, case_tied, AuditOpts::constant_distinct_groups(), report);
    }

    let ulp_10: Vec<Option<f64>> = ulp_split_vec(5).into_iter().map(Some).collect();
    let times: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0].into_iter().map(Some).collect();
    let status: Vec<Option<f64>> = [1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0].into_iter().map(Some).collect();
    create_mv_sheet(&mut s, "mv-cox", &[MvCol::Num("Time", &times), MvCol::Num("Status", &status), MvCol::Num("X_ulp", &ulp_10)]);
    let case_cox = "survival/cox_ph/ulp_constant_predictor";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "mv-cox", "sheet_id": "rcox", "kind": "cox_ph", "time_column": 0, "status_column": 1, "predictor_columns": [2] }),
        case_cox,
        report,
    ) {
        audit_result_sheet(&sheet, case_cox, AuditOpts::constant_null(), report);
    }

    let all_cen: Vec<Option<f64>> = vec![Some(0.0); 10];
    let grp_cr = ["A", "A", "A", "A", "A", "B", "B", "B", "B", "B"];
    create_mv_sheet(&mut s, "mv-cr", &[MvCol::Num("Time", &times), MvCol::Num("Status", &all_cen), MvCol::Cat("Arm", &grp_cr)]);
    let case_cr = "competing_risks/all_censored";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "mv-cr", "sheet_id": "rcr", "kind": "competing_risks", "time_column": 0, "status_column": 1, "group_column": 2 }),
        case_cr,
        report,
    ) {
        audit_result_sheet(&sheet, case_cr, AuditOpts::constant_null(), report);
    }
}

fn audit_contingency_and_roc(report: &mut Report) {
    let mut s = new_session();
    create_contingency_sheet(&mut s, "ct-zero", &[&[0.0, 0.0], &[0.0, 0.0]]);
    for kind in ["chi_square", "fisher_exact", "barnard_exact"] {
        let case = format!("contingency/{kind}/all_zero");
        if let Some(sheet) =
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "ct-zero", "sheet_id": "r", "kind": kind }), &case, report)
        {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), report);
        }
    }
    create_contingency_sheet(&mut s, "ct-trend", &[&[10.0, 10.0, 10.0], &[10.0, 10.0, 10.0]]);
    let case_tr = "contingency/cochran_armitage_trend/flat";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "ct-trend", "sheet_id": "rtr", "kind": "chi_square", "method": "cochran_armitage_trend" }),
        case_tr,
        report,
    ) {
        audit_result_sheet(&sheet, case_tr, AuditOpts::constant_null(), report);
    }
    create_contingency_sheet(&mut s, "ct-perf", &[&[10.0, 0.0], &[0.0, 10.0]]);
    let case_kap = "contingency/cohen_kappa/perfect_agreement";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "ct-perf", "sheet_id": "rk", "kind": "cohen_kappa" }), case_kap, report)
    {
        audit_result_sheet(&sheet, case_kap, AuditOpts::agreement_perfect(), report);
    }
    create_contingency_sheet(&mut s, "ct-fl", &[&[5.0, 0.0], &[0.0, 5.0], &[5.0, 0.0], &[0.0, 5.0]]);
    let case_fl = "contingency/fleiss_kappa/perfect_agreement";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "ct-fl", "sheet_id": "rfl", "kind": "fleiss_kappa" }), case_fl, report)
    {
        audit_result_sheet(&sheet, case_fl, AuditOpts::agreement_perfect(), report);
    }
    create_contingency_sheet(&mut s, "ct-cmh", &[&[0.0, 0.0, 0.0, 0.0], &[0.0, 0.0, 0.0, 0.0]]);
    let case_cmh = "cmh/all_zero_strata";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "ct-cmh", "sheet_id": "rcmh", "kind": "cmh" }), case_cmh, report)
    {
        audit_result_sheet(&sheet, case_cmh, AuditOpts::constant_null(), report);
    }
    create_pow_sheet(&mut s, "pow-zero", &[0.0, 0.0]);
    let case_bin = "contingency/exact_binomial/all_zero";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "pow-zero", "sheet_id": "rb", "kind": "exact_binomial" }), case_bin, report)
    {
        audit_result_sheet(&sheet, case_bin, AuditOpts::constant_null(), report);
    }

    let (u_a, u_b) = ulp_pair(10);
    for (tag, a, b) in [("const_0.1", vec![0.1; 10], vec![0.1; 10]), ("ulp_jitter", u_a, u_b)] {
        let mut sr = new_session();
        create_column_nums(&mut sr, "col-roc", "unpaired", &[&a, &b]);
        let case_roc = format!("roc/{tag}");
        if let Some(sheet) =
            run_allow_failed(&mut sr, "stats.run", json!({ "source_sheet_id": "col-roc", "sheet_id": "rroc", "kind": "roc" }), &case_roc, report)
        {
            audit_result_sheet(&sheet, &case_roc, AuditOpts::constant_null(), report);
        }
    }
}

fn audit_descriptive_outliers_and_agreement(report: &mut Report) {
    let mut s = new_session();
    let mut one_ulp_out = vec![0.3; 5];
    one_ulp_out.push(0.1_f64 + 0.2_f64);
    create_column_nums(&mut s, "col-out", "unpaired", &[&one_ulp_out]);
    for (name, params) in
        [("grubbs", json!({ "kind": "grubbs", "alpha": 0.05, "iterative": true })), ("rout", json!({ "kind": "rout", "fdr_q_percent": 1.0 }))]
    {
        let mut p = params;
        p["source_sheet_id"] = json!("col-out");
        p["sheet_id"] = json!("r");
        let case = format!("outliers/{name}/1_ulp_jitter");
        if let Some(sheet) = run_allow_failed(&mut s, "stats.run", p, &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), report);
        }
    }

    create_column_nums(&mut s, "col-ba", "paired", &[&[11.0, 12.0, 13.0, 14.0, 15.0], &[10.0, 11.0, 12.0, 13.0, 14.0]]);
    let case_ba = "bland_altman/constant_diff";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "col-ba", "sheet_id": "rba", "kind": "bland_altman" }), case_ba, report)
    {
        audit_result_sheet(&sheet, case_ba, AuditOpts::descriptive_or_agreement(), report);
    }

    create_xy_single(&mut s, "xy-pb", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0], &[&[0.1; 8]]);
    let case_pb = "passing_bablok/constant_y_0.1";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "xy-pb", "sheet_id": "rpb", "kind": "passing_bablok" }), case_pb, report)
    {
        audit_result_sheet(&sheet, case_pb, AuditOpts::constant_null(), report);
    }

    create_column_nums(&mut s, "col-desc", "unpaired", &[&[0.1; 7]]);
    let case_desc = "descriptive_stats/const_0.1";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "col-desc", "sheet_id": "rdesc", "kind": "descriptive_stats" }),
        case_desc,
        report,
    ) {
        audit_result_sheet(&sheet, case_desc, AuditOpts::descriptive_or_agreement(), report);
    }

    let (u_a, u_b) = ulp_pair(7);
    create_column_nums(&mut s, "col-lev", "unpaired", &[&u_a, &u_b, &[0.3; 7]]);
    for kind in ["levene_mean", "levene_median"] {
        let case = format!("levene/{kind}/ulp_jitter");
        if let Some(sheet) =
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "col-lev", "sheet_id": "rlev", "kind": kind }), &case, report)
        {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), report);
        }
    }

    let case_fd = "frequency_distribution/const_0.1";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "col-desc", "sheet_id": "rfd", "kind": "frequency_distribution" }),
        case_fd,
        report,
    ) {
        audit_result_sheet(&sheet, case_fd, AuditOpts::basic_hygiene(), report);
    }

    create_column_nums(&mut s, "col-pvs", "unpaired", &[&[1.0, 1.0, 1.0, 1.0, 1.0]]);
    let case_pvs = "pvalue_stack/all_ones";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "col-pvs", "sheet_id": "rpvs", "kind": "pvalue_stack", "method": "holm" }),
        case_pvs,
        report,
    ) {
        audit_result_sheet(&sheet, case_pvs, AuditOpts::constant_null(), report);
    }
}

fn audit_constant_transforms(report: &mut Report) {
    let mut s = new_session();
    create_xy_single(&mut s, "xy-lb", &[1.0, 2.0, 4.0, 8.0], &[&[0.1; 4]]);
    let case_lb = "transform/lineweaver_burk/const_0.1";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "transform.run",
        json!({ "source_sheet_id": "xy-lb", "sheet_id": "rlb", "kind": "math", "pharmacology_preset": "lineweaver_burk" }),
        case_lb,
        report,
    ) {
        audit_result_sheet(&sheet, case_lb, AuditOpts::constant_null(), report);
    }

    let case_norm = "transform/normalize/const_0.1";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "transform.run",
        json!({ "source_sheet_id": "xy-lb", "sheet_id": "rnorm", "kind": "normalize", "zero_anchor": "column_min", "hundred_anchor": "column_max" }),
        case_norm,
        report,
    ) {
        audit_result_sheet(&sheet, case_norm, AuditOpts::basic_hygiene(), report);
    }

    let r5 = [Some(5.0), Some(5.0), Some(5.0)];
    let col5: Vec<&[Option<f64>]> = vec![&r5, &r5, &r5];
    create_xy_subcols(&mut s, "xy-rs", "raw_replicates", Some(3), &[1.0, 2.0, 3.0], &[&col5]);
    for summary in ["mean_sd", "mean_ci"] {
        let case_rs = format!("transform/row_statistics/{summary}/const_5.0");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "transform.run",
            json!({ "source_sheet_id": "xy-rs", "sheet_id": "rrs", "kind": "row_statistics", "summary": summary }),
            &case_rs,
            report,
        ) {
            audit_result_sheet(&sheet, &case_rs, AuditOpts::basic_hygiene(), report);
        }
    }

    let xs_auc = [0.0, 1.0, 2.0, 3.0, 4.0];
    let ys_auc = [0.3, 0.1_f64 + 0.2_f64, 0.3, 0.1_f64 + 0.2_f64, 0.3];
    create_xy_single(&mut s, "xy-auc", &xs_auc, &[&ys_auc]);
    let case_auc = "transform/auc/1_ulp_dust_above_baseline";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "transform.run",
        json!({ "source_sheet_id": "xy-auc", "sheet_id": "rauc", "kind": "auc", "baseline": 0.3 }),
        case_auc,
        report,
    ) {
        let mut opts = AuditOpts::basic_hygiene();
        opts.is_curve_auc = true;
        audit_result_sheet(&sheet, case_auc, opts, report);
        if let Some(n_peaks) = sheet.lookup_scalar("Peak count", None).or_else(|| sheet.lookup_scalar("Number of peaks", None))
            && n_peaks > 0.0
        {
            report.push(
                ViolationKind::FalseSignificance,
                case_auc,
                format!("AUC fabricated {n_peaks} phantom peak(s) from 1-ULP rounding dust above baseline"),
            );
        }
    }

    create_column_sheet(&mut s, "col-fot", "unpaired", &[&[Some(0.0), Some(0.0), Some(0.0)]]);
    let case_fot = "transform/fraction_of_total/all_zero";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "transform.run",
        json!({ "source_sheet_id": "col-fot", "sheet_id": "rfot", "kind": "fraction_of_total" }),
        case_fot,
        report,
    ) {
        audit_result_sheet(&sheet, case_fot, AuditOpts::basic_hygiene(), report);
    }
}
