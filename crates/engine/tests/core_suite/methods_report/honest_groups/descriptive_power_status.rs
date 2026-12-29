//! Generated `honest-methods` guard suite for `DescriptiveStats` (normal + normality-only +
//! bootstrap + pre-summarized + custom metrics), `OutlierDetection`, `FrequencyDistribution`,
//! `LeveneTest`, `PValueStack`, `PowerAnalysis`, `MonteCarloSimulation`, and Status Variants
//! (`Dirty`, `FrozenStale`, `Failed`, `Imported`, `ImportedStale`).

use crate::prelude::*;

use super::{DetRng, assert_no_honesty_findings, check_existing_result_sheet, create_col_table_f64, create_mv_table, run_and_check_case};

#[test]
fn honest_groups_descriptive_outlier_frequency_levene_pstack_matrix() {
    let mut rng = DetRng::new(0x2026_1229_0040);
    let mut session = Session::new();

    // 1. Rich positive Column table (n = 16 per group, 3 groups).
    let a: Vec<f64> = (0..16).map(|i| 12.0 + (i as f64) * 0.6 + rng.noise(1.2)).collect();
    let b: Vec<f64> = (0..16).map(|i| 18.0 + (i as f64) * 0.9 + rng.noise(2.4)).collect();
    let mut c: Vec<f64> = (0..16).map(|i| 25.0 + (i as f64) * 0.5 + rng.noise(0.9)).collect();
    c[15] = 180.0; // strong outlier for Grubbs & ROUT
    create_col_table_f64(&mut session, "ds-rich", "unpaired", &[("Ctrl", &a), ("Treat", &b), ("Outlier_Arm", &c)]);

    // 2. Zero-IQR dataset (forces FrequencyDistribution FD -> Scott fallback!) and Constant dataset (forces single unit-width bin!).
    create_col_table_f64(&mut session, "ds-zero-iqr", "unpaired", &[("HeavyTies", &[10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 2.0, 25.0])]);
    create_col_table_f64(&mut session, "ds-const", "unpaired", &[("Flat", &[7.5, 7.5, 7.5, 7.5, 7.5, 7.5])]);

    // 3. Pre-summarized MeanSdN and MedianIqr column tables for DescriptiveStats.
    ok_cmd(
        &mut session,
        "sheet.createData",
        json!({ "sheet_id": "ds-sum-msd", "title": "ds-sum-msd", "kind": "column", "cols": 2, "rows": 1, "design_hint": "precomputed", "subcolumn_mode": "MeanSdN" }),
    );
    ok_cmd(
        &mut session,
        "table.setCells",
        json!({
            "sheet_id": "ds-sum-msd",
            "edits": [
                { "row": 0, "col": 0, "subcol": 0, "value": 15.0 },
                { "row": 0, "col": 0, "subcol": 1, "value": 2.1 },
                { "row": 0, "col": 0, "subcol": 2, "value": 10.0 },
                { "row": 0, "col": 1, "subcol": 0, "value": 22.0 },
                { "row": 0, "col": 1, "subcol": 1, "value": 3.0 },
                { "row": 0, "col": 1, "subcol": 2, "value": 10.0 },
            ]
        }),
    );
    ok_cmd(
        &mut session,
        "sheet.createData",
        json!({ "sheet_id": "ds-sum-med", "title": "ds-sum-med", "kind": "column", "cols": 1, "rows": 1, "design_hint": "precomputed", "subcolumn_mode": "MedianIqr" }),
    );
    ok_cmd(
        &mut session,
        "table.setCells",
        json!({
            "sheet_id": "ds-sum-med",
            "edits": [
                { "row": 0, "col": 0, "subcol": 0, "value": 12.0 },
                { "row": 0, "col": 0, "subcol": 1, "value": 9.5 },
                { "row": 0, "col": 0, "subcol": 2, "value": 15.0 },
            ]
        }),
    );

    // 4. P-value stack table (m = 10 raw P values).
    create_col_table_f64(&mut session, "ds-pvals", "unpaired", &[("Raw_P", &[0.0005, 0.004, 0.012, 0.025, 0.041, 0.08, 0.14, 0.31, 0.55, 0.89])]);

    // 5. MV table for LeveneTest (compares selected numeric variable columns).
    create_mv_table(
        &mut session,
        "mv-lev",
        &[
            ("Grp_A", "continuous", &[json!(10.0), json!(10.5), json!(11.0), json!(10.2), json!(10.8)]),
            ("Grp_B", "continuous", &[json!(8.0), json!(15.0), json!(6.0), json!(20.0), json!(12.0)]),
            ("Grp_C", "continuous", &[json!(14.0), json!(14.2), json!(13.9), json!(14.5), json!(14.1)]),
        ],
    );

    let mut findings = Vec::new();
    let mut checked = 0usize;

    // --- DescriptiveStats ---
    let desc_cases: Vec<(&str, &str, Value, f64)> = vec![
        (
            "full_normality_qq_hypo",
            "ds-rich",
            json!({ "run_normality_battery": true, "emit_qq_tabs": true, "hypothetical_value": 15.0, "custom_upper_percentile": 90.0 }),
            95.0,
        ),
        ("normality_only", "ds-rich", json!({ "normality_only": true, "run_normality_battery": true, "emit_qq_tabs": true }), 95.0),
        (
            "harrell_davis_boot_bca_robust_trimmed",
            "ds-rich",
            json!({
                "quantile_estimator": "HarrellDavis",
                "custom_upper_percentile": 95.0,
                "bootstrap_ci": { "method": "Bca", "resamples": 200, "seed": 42 },
                "visible_metrics": { "robust_spread": true, "trimmed_mean": true, "skewness_kurtosis": false, "sum": false },
                "trim_proportion": 0.15,
                "significant_digits": 4
            }),
            99.0,
        ),
        (
            "boot_percentile_no_normality",
            "ds-rich",
            json!({
                "run_normality_battery": false,
                "bootstrap_ci": { "method": "Percentile", "resamples": 200, "seed": 17 }
            }),
            95.0,
        ),
        ("pre_summarized_mean_sd_n_hypo", "ds-sum-msd", json!({ "hypothetical_value": 14.0 }), 95.0),
        ("pre_summarized_median_iqr", "ds-sum-med", json!({}), 95.0),
    ];
    for (idx, (tag, src, body, conf)) in desc_cases.into_iter().enumerate() {
        let params = json!({ "source_sheet_id": src, "confidence_percent": conf, "kind": { "DescriptiveStats": body } });
        if run_and_check_case(&mut session, "res-desc", params, &format!("Descriptive/{tag}"), false, idx == 0, &mut findings) {
            checked += 1;
        }
    }

    // --- OutlierDetection ---
    for (tag, body) in [
        ("grubbs_single_05", json!({ "Grubbs": { "alpha": 0.05, "iterative": false } })),
        ("grubbs_iter_01", json!({ "Grubbs": { "alpha": 0.01, "iterative": true } })),
        ("rout_q1", json!({ "Rout": { "fdr_q_percent": 1.0 } })),
        ("rout_q5", json!({ "Rout": { "fdr_q_percent": 5.0 } })),
    ] {
        let params = json!({ "source_sheet_id": "ds-rich", "kind": { "OutlierDetection": body } });
        if run_and_check_case(&mut session, "res-out", params, &format!("Outlier/{tag}"), false, false, &mut findings) {
            checked += 1;
        }
    }

    // --- FrequencyDistribution ---
    let freq_cases: Vec<(&str, &str, Value)> = vec![
        (
            "fd_counts",
            "ds-rich",
            json!({ "binning_rule": "AutoFreedmanDiaconis", "output_mode": "Counts", "overlay_gaussian": true, "create_histogram_graph": false }),
        ),
        ("sturges_relfreq", "ds-rich", json!({ "binning_rule": "AutoSturges", "output_mode": "RelativeFrequency", "create_histogram_graph": false })),
        (
            "scott_density",
            "ds-rich",
            json!({ "binning_rule": "AutoScott", "output_mode": "Density", "overlay_gaussian": true, "create_histogram_graph": false }),
        ),
        (
            "explicit_cum_pct",
            "ds-rich",
            json!({ "binning_rule": { "ExplicitWidth": { "width": 5.0 } }, "first_bin_center": 10.0, "last_bin_center": 40.0, "output_mode": "CumulativePercentages", "overlay_gaussian": true, "create_histogram_graph": false }),
        ),
        (
            "zero_iqr_fd_fallback_scott",
            "ds-zero-iqr",
            json!({ "binning_rule": "AutoFreedmanDiaconis", "output_mode": "Percentages", "create_histogram_graph": false }),
        ),
        (
            "const_single_bin_fallback",
            "ds-const",
            json!({ "binning_rule": "AutoFreedmanDiaconis", "output_mode": "CumulativeCounts", "create_histogram_graph": false }),
        ),
    ];
    for (tag, src, body) in freq_cases {
        let params = json!({ "source_sheet_id": src, "kind": { "FrequencyDistribution": body } });
        if run_and_check_case(&mut session, "res-freq", params, &format!("Frequency/{tag}"), false, false, &mut findings) {
            checked += 1;
        }
    }

    // --- LeveneTest ---
    for (tag, src, center) in [
        ("col_median_bf", "ds-rich", "Median"),
        ("col_mean_levene", "ds-rich", "Mean"),
        ("mv_median_bf", "mv-lev", "Median"),
        ("mv_mean_levene", "mv-lev", "Mean"),
    ] {
        let params = json!({ "source_sheet_id": src, "kind": { "LeveneTest": { "center": center } } });
        if run_and_check_case(&mut session, "res-lev", params, &format!("Levene/{tag}"), false, false, &mut findings) {
            checked += 1;
        }
    }

    // --- PValueStack (ALL 9 methods) ---
    for (idx, method) in PValueStackMethod::ALL.iter().enumerate() {
        let thresh = match idx % 3 {
            0 => 0.05,
            1 => 0.01,
            _ => 0.10,
        };
        let params = json!({
            "source_sheet_id": "ds-pvals",
            "show_significance_stars": idx % 2 == 0,
            "kind": { "PValueStack": { "method": method, "threshold": thresh, "column": 0 } }
        });
        if run_and_check_case(&mut session, "res-pstack", params, &format!("PValueStack/{method:?}/t={thresh}"), false, idx == 0, &mut findings) {
            checked += 1;
        }
    }

    assert_no_honesty_findings("honest_groups_descriptive_outlier_frequency_levene_pstack_matrix", checked, &findings);
}

#[test]
fn honest_groups_power_and_monte_carlo_matrix() {
    let mut session = Session::new();
    create_col_table_f64(&mut session, "ds-seed", "unpaired", &[("Ctrl", &[10.0, 11.0, 12.0]), ("Drug", &[14.0, 15.0, 16.0])]);

    let mut findings = Vec::new();
    let mut checked = 0usize;

    // --- PowerAnalysis across ALL 9 families × SolveTargets × TailModes × EffectSpecs ---
    let power_cases: Vec<(&str, Value)> = vec![
        (
            "unpaired_t_n_std",
            json!({ "family": "TwoSampleUnpairedT", "solve_target": "SampleSize", "tail_mode": "TwoSided", "alpha": 0.05, "target_power": 0.80, "allocation_ratio": 1.0, "effect": { "Standardized": 0.5 }, "chi_square_df": 1.0, "two_proportions_mode": "PooledNullUnpooledAlt", "continuity_correction": false, "correlation_method": "FisherZ" }),
        ),
        (
            "unpaired_t_power_meandiff_onesided_a01",
            json!({ "family": "TwoSampleUnpairedT", "solve_target": "Power", "tail_mode": { "OneSided": "Greater" }, "alpha": 0.01, "sample_size": 25.0, "allocation_ratio": 1.5, "effect": { "MeanDiffAndSd": { "mean_diff": 3.0, "sd": 4.0, "sd_group2": 5.0 } }, "chi_square_df": 1.0, "two_proportions_mode": "PooledNullUnpooledAlt", "continuity_correction": false, "correlation_method": "FisherZ", "assumed_true_effect": 0.6, "assumed_effect_source": "pilot literature" }),
        ),
        (
            "paired_t_mde",
            json!({ "family": "TwoSamplePairedT", "solve_target": "DetectableEffect", "tail_mode": "TwoSided", "alpha": 0.05, "target_power": 0.85, "sample_size": 20.0, "allocation_ratio": 1.0, "effect": "Unspecified", "chi_square_df": 1.0, "two_proportions_mode": "PooledNullUnpooledAlt", "continuity_correction": false, "correlation_method": "FisherZ" }),
        ),
        (
            "one_sample_t_n",
            json!({ "family": "OneSampleT", "solve_target": "SampleSize", "tail_mode": { "OneSided": "Less" }, "alpha": 0.05, "target_power": 0.90, "allocation_ratio": 1.0, "effect": { "Standardized": -0.6 }, "chi_square_df": 1.0, "two_proportions_mode": "PooledNullUnpooledAlt", "continuity_correction": false, "correlation_method": "FisherZ" }),
        ),
        (
            "one_way_anova_means_n",
            json!({ "family": "OneWayAnova", "solve_target": "SampleSize", "tail_mode": "TwoSided", "alpha": 0.05, "target_power": 0.80, "allocation_ratio": 1.0, "num_groups": 4, "effect": { "GroupMeansAndSd": { "means": [10.0, 12.0, 15.0, 19.0], "within_sd": 5.0 } }, "chi_square_df": 1.0, "two_proportions_mode": "PooledNullUnpooledAlt", "continuity_correction": false, "correlation_method": "FisherZ" }),
        ),
        (
            "two_prop_unpooled_cc",
            json!({ "family": "TwoProportions", "solve_target": "SampleSize", "tail_mode": "TwoSided", "alpha": 0.05, "target_power": 0.80, "allocation_ratio": 1.0, "effect": { "TwoProportions": { "p1": 0.25, "p2": 0.50 } }, "chi_square_df": 1.0, "two_proportions_mode": "Unpooled", "continuity_correction": true, "correlation_method": "FisherZ" }),
        ),
        (
            "two_prop_mde_baseline",
            json!({ "family": "TwoProportions", "solve_target": "DetectableEffect", "tail_mode": "TwoSided", "alpha": 0.05, "target_power": 0.80, "sample_size": 50.0, "allocation_ratio": 1.0, "effect": { "BaselineProportion": { "p1": 0.30 } }, "chi_square_df": 1.0, "two_proportions_mode": "CohensH", "continuity_correction": false, "correlation_method": "FisherZ" }),
        ),
        (
            "correlation_exact_t_power",
            json!({ "family": "Correlation", "solve_target": "Power", "tail_mode": "TwoSided", "alpha": 0.05, "sample_size": 35.0, "allocation_ratio": 1.0, "effect": { "Standardized": 0.45 }, "chi_square_df": 1.0, "two_proportions_mode": "PooledNullUnpooledAlt", "continuity_correction": false, "correlation_method": "ExactTTransform" }),
        ),
        (
            "chi_square_n_df3",
            json!({ "family": "ChiSquare", "solve_target": "SampleSize", "tail_mode": "TwoSided", "alpha": 0.01, "target_power": 0.80, "allocation_ratio": 1.0, "effect": { "Standardized": 0.35 }, "chi_square_df": 3.0, "two_proportions_mode": "PooledNullUnpooledAlt", "continuity_correction": false, "correlation_method": "FisherZ" }),
        ),
        (
            "simple_linreg_r2_n",
            json!({ "family": "SimpleLinearRegression", "solve_target": "SampleSize", "tail_mode": "TwoSided", "alpha": 0.05, "target_power": 0.80, "allocation_ratio": 1.0, "effect": { "RSquared": 0.20 }, "chi_square_df": 1.0, "two_proportions_mode": "PooledNullUnpooledAlt", "continuity_correction": false, "correlation_method": "FisherZ" }),
        ),
        (
            "logrank_schoenfeld_n",
            json!({ "family": "LogRankSurvival", "solve_target": "SampleSize", "tail_mode": "TwoSided", "alpha": 0.05, "target_power": 0.80, "allocation_ratio": 1.0, "survival_method": "Schoenfeld", "effect": { "HazardRatio": { "hazard_ratio": 0.65, "event_prob_group1": 0.70, "event_prob_group2": 0.55 } }, "chi_square_df": 1.0, "two_proportions_mode": "PooledNullUnpooledAlt", "continuity_correction": false, "correlation_method": "FisherZ" }),
        ),
        (
            "logrank_freedman_power",
            json!({ "family": "LogRankSurvival", "solve_target": "Power", "tail_mode": "TwoSided", "alpha": 0.05, "sample_size": 80.0, "allocation_ratio": 1.0, "survival_method": "Freedman", "effect": { "HazardRatio": { "hazard_ratio": 0.60, "event_prob_group1": 0.65, "event_prob_group2": 0.50 } }, "chi_square_df": 1.0, "two_proportions_mode": "PooledNullUnpooledAlt", "continuity_correction": false, "correlation_method": "FisherZ" }),
        ),
    ];

    for (idx, (tag, body)) in power_cases.into_iter().enumerate() {
        let params = json!({ "source_sheet_id": "ds-seed", "kind": { "PowerAnalysis": body } });
        if run_and_check_case(&mut session, "res-pow", params, &format!("Power/{tag}"), false, idx == 0, &mut findings) {
            checked += 1;
        }
    }

    // --- MonteCarloSimulation (chained Simulate column -> Welch t-test -> MC) ---
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "sim-col",
            "source_sheet_id": "ds-seed",
            "kind": {
                "Transform": {
                    "Simulate": {
                        "seed": 123,
                        "row_count": 8,
                        "replicates": 1,
                        "x_min": 0.0,
                        "x_max": 1.0,
                        "equation_id": "linear",
                        "parameters": [],
                        "noise": { "Gaussian": { "sd": 1.0 } },
                        "simulation_mode": {
                            "Column": {
                                "column_means": [10.0, 12.5],
                                "within_sd": 2.0,
                                "outlier_fraction": 0.0,
                                "outlier_shift_sd": 0.0
                            }
                        }
                    }
                }
            }
        }),
    );
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "down-welch",
            "source_sheet_id": "sim-col",
            "kind": { "TwoGroupComparison": { "method": "WelchT", "two_tailed": true, "compute_effect_sizes": true } }
        }),
    );

    let mc_params = json!({
        "source_sheet_id": "sim-col",
        "kind": {
            "MonteCarloSimulation": {
                "seed": 77,
                "iterations": 12,
                "downstream_result_sheet_id": "down-welch",
                "tracked_scalars": [{ "label": "PVal", "parameter_key": "PValue" }],
                "hit_rules": [{ "scalar_index": 0, "op": "LessThan", "threshold": 0.05 }],
                "exclude_flagged_fits": false
            }
        }
    });
    if run_and_check_case(&mut session, "res-mc", mc_params, "MonteCarlo/welch_hit_rule", false, true, &mut findings) {
        checked += 1;
    }

    assert_no_honesty_findings("honest_groups_power_and_monte_carlo_matrix", checked, &findings);
}

#[test]
fn honest_groups_status_variants_dirty_frozen_failed_imported() {
    let mut session = Session::new();
    create_col_table_f64(
        &mut session,
        "ds-st",
        "unpaired",
        &[("Ctrl", &[10.0, 11.2, 9.8, 10.6, 11.0]), ("Low", &[14.1, 15.0, 13.8, 14.5, 14.9]), ("High", &[21.0, 22.1, 20.5, 21.8, 22.3])],
    );
    create_col_table_f64(&mut session, "ds-empty", "unpaired", &[("A", &[]), ("B", &[])]);

    // Run baseline analyses.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-aov",
            "source_sheet_id": "ds-st",
            "kind": {
                "OneWayAnova": {
                    "method": "OrdinaryAnova",
                    "compute_effect_sizes": true,
                    "multiplicity": { "method": "TukeyHsd", "threshold": 0.05, "report_confidence_intervals": true }
                }
            }
        }),
    );
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-tt",
            "source_sheet_id": "ds-st",
            "selected_data_sets": [0, 1],
            "kind": { "TwoGroupComparison": { "method": "WelchT", "two_tailed": true, "compute_effect_sizes": true } }
        }),
    );

    let mut findings = Vec::new();
    let mut checked = 0usize;

    // 1. FrozenStale via public commands: `sheet.freeze` -> mutate upstream cell with `table.setCell`!
    ok_cmd(&mut session, "sheet.freeze", json!({ "sheet_id": "res-aov" }));
    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "ds-st", "row": 0, "col": 0, "value": 99.0 }));
    assert_eq!(rs(&session, "res-aov").status, ResultStatus::FrozenStale);
    check_existing_result_sheet(&mut session, "res-aov", "Status/FrozenStale/OneWayAnova", true, &mut findings);
    checked += 1;

    // 2. Failed via public command `analysis.run` with `allow_failed: true` on degenerate empty table!
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-fail-tt",
            "source_sheet_id": "ds-empty",
            "allow_failed": true,
            "kind": { "TwoGroupComparison": { "method": "WelchT", "two_tailed": true, "compute_effect_sizes": true } }
        }),
    );
    assert!(matches!(rs(&session, "res-fail-tt").status, ResultStatus::Failed { .. }));
    check_existing_result_sheet(&mut session, "res-fail-tt", "Status/Failed/TwoGroupEmpty", true, &mut findings);
    checked += 1;

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-fail-aov",
            "source_sheet_id": "ds-empty",
            "allow_failed": true,
            "kind": { "OneWayAnova": { "method": "KruskalWallis", "compute_effect_sizes": true, "multiplicity": { "method": "DunnRankSum", "threshold": 0.05, "report_confidence_intervals": false } } }
        }),
    );
    assert!(matches!(rs(&session, "res-fail-aov").status, ResultStatus::Failed { .. }));
    check_existing_result_sheet(&mut session, "res-fail-aov", "Status/Failed/KruskalEmpty", false, &mut findings);
    checked += 1;

    // 3. Dirty, Imported, and ImportedStale snapshots.
    let mut doc = session.document().clone();
    doc.result_sheet_mut(&SheetId::new("res-tt")).unwrap().status = ResultStatus::Dirty;

    let imp_fresh = ResultSheet::new_imported(
        AnalysisSpec::new_imported_snapshot("res-imp-fresh", Some(SheetId::new("ds-st")), "One-way ANOVA").unwrap(),
        "pzfx",
        "One-way ANOVA",
        "Preserved external snapshot",
    )
    .unwrap();
    doc.add_result_sheet(imp_fresh).unwrap();

    let mut imp_stale = ResultSheet::new_imported(
        AnalysisSpec::new_imported_snapshot("res-imp-stale", Some(SheetId::new("ds-st")), "Survival curve").unwrap(),
        "external",
        "Survival curve",
        "Upstream table edited after import",
    )
    .unwrap();
    imp_stale.status = ResultStatus::ImportedStale;
    doc.add_result_sheet(imp_stale).unwrap();

    let mut st_session = Session::from_document(doc);
    check_existing_result_sheet(&mut st_session, "res-tt", "Status/Dirty/TwoGroupWelch", true, &mut findings);
    checked += 1;
    check_existing_result_sheet(&mut st_session, "res-imp-fresh", "Status/Imported/FreshSnapshot", true, &mut findings);
    checked += 1;
    check_existing_result_sheet(&mut st_session, "res-imp-stale", "Status/ImportedStale/StaleSnapshot", true, &mut findings);
    checked += 1;

    assert_no_honesty_findings("honest_groups_status_variants_dirty_frozen_failed_imported", checked, &findings);
}
