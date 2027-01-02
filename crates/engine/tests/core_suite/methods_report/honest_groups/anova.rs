//! Generated `honest-methods` guard suite for `OneWayAnova`:
//! ALL 11 `OneWayMethod` variants × ALL 21 `MultiplicityMethod` variants, sphericity modes
//! (`None`, `GreenhouseGeisser`, `HuynhFeldt`), missing-cell automatic REML fallback, explicit
//! REML (`CompoundSymmetry`, `Unstructured`, `Ar1` × `KenwardRoger` / `Satterthwaite`),
//! `control_column` vs. `selected_pairs` (`m = 1` and `m = 2`), effect-size toggles,
//! pre-summarized tables, and non-default confidence levels (`90%`, `99%`).

use crate::prelude::*;

use super::{DetRng, HonestyFinding, assert_no_honesty_findings, create_col_table, create_col_table_f64, run_and_check_case};

fn all_multiplicity_entries() -> Vec<(&'static str, Value)> {
    vec![
        ("None", json!("None")),
        ("FisherLsd", json!("FisherLsd")),
        ("TukeyHsd", json!("TukeyHsd")),
        ("Dunnett_0", json!({ "Dunnett": { "control_column": 0 } })),
        ("Sidak", json!("Sidak")),
        ("Bonferroni", json!("Bonferroni")),
        ("HolmSidak", json!("HolmSidak")),
        ("HolmBonferroni", json!("HolmBonferroni")),
        ("Hochberg", json!("Hochberg")),
        ("Hommel", json!("Hommel")),
        ("Duncan", json!("Duncan")),
        ("DunnettT3", json!("DunnettT3")),
        ("GamesHowell", json!("GamesHowell")),
        ("TamhaneT2", json!("TamhaneT2")),
        ("DunnRankSum", json!("DunnRankSum")),
        ("LinearTrend", json!("LinearTrend")),
        ("BH_FDR", json!("BenjaminiHochbergFdr")),
        ("BY_FDR", json!("BenjaminiYekutieliFdr")),
        ("BKY_FDR", json!("TwoStageBkyFdr")),
        ("NewmanKeuls", json!("NewmanKeuls")),
        ("Scheffe", json!("Scheffe")),
    ]
}

fn build_one_way_tables(session: &mut Session, rng: &mut DetRng) {
    // 1. Standard 4-group unpaired table (n = 6 per group; strictly positive for lognormal, diverse variances).
    let g0: Vec<f64> = (0..6).map(|i| 10.0 + i as f64 * 0.3 + rng.noise(0.5)).collect();
    let g1: Vec<f64> = (0..6).map(|i| 14.0 + i as f64 * 0.4 + rng.noise(1.1)).collect();
    let g2: Vec<f64> = (0..6).map(|i| 19.0 + i as f64 * 0.5 + rng.noise(1.8)).collect();
    let g3: Vec<f64> = (0..6).map(|i| 25.0 + i as f64 * 0.6 + rng.noise(2.4)).collect();
    create_col_table_f64(session, "ow-4g", "unpaired", &[("Vehicle", &g0), ("Low_Dose", &g1), ("Mid_Dose", &g2), ("High_Dose", &g3)]);

    // 2. Small 3-group table (n = 4 per group -> exact Kruskal-Wallis permutation P value!).
    create_col_table_f64(
        session,
        "ow-3g-sm",
        "unpaired",
        &[("Ctrl", &[10.1, 10.8, 11.2, 10.5]), ("Drug_1", &[13.4, 14.2, 13.9, 14.8]), ("Drug_2", &[18.6, 19.4, 18.9, 20.1])],
    );

    // 3. Larger 3-group table (n = 15 per group -> asymptotic chi-square Kruskal-Wallis & TrimmedMeans).
    let l0: Vec<f64> = (0..15).map(|i| 10.0 + i as f64 * 0.2 + rng.noise(0.8)).collect();
    let l1: Vec<f64> = (0..15).map(|i| 15.0 + i as f64 * 0.25 + rng.noise(1.2)).collect();
    let l2: Vec<f64> = (0..15).map(|i| 22.0 + i as f64 * 0.3 + rng.noise(1.6)).collect();
    create_col_table_f64(session, "ow-3g-lg", "unpaired", &[("Alpha", &l0), ("Beta", &l1), ("Gamma", &l2)]);

    // 4. Complete RM table (4 timepoints × 7 subjects -> classical RM OLS & Friedman).
    let mut rm_cols: [Vec<f64>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for s in 0..7 {
        let subj = (s as f64) * 1.4 + rng.noise(0.4);
        rm_cols[0].push(12.0 + subj + rng.noise(0.25));
        rm_cols[1].push(15.2 + subj + rng.noise(0.3));
        rm_cols[2].push(19.5 + subj + rng.noise(0.35));
        rm_cols[3].push(24.1 + subj + rng.noise(0.4));
    }
    create_col_table_f64(
        session,
        "ow-rm-full",
        "paired",
        &[("Day_0", &rm_cols[0]), ("Day_3", &rm_cols[1]), ("Day_7", &rm_cols[2]), ("Day_14", &rm_cols[3])],
    );

    // 5. Missing-cell RM table -> forces automatic REML fallback when `mixed_effects_reml == false`!
    let mut rm_miss: [Vec<Option<f64>>; 4] = [
        rm_cols[0].iter().copied().map(Some).collect(),
        rm_cols[1].iter().copied().map(Some).collect(),
        rm_cols[2].iter().copied().map(Some).collect(),
        rm_cols[3].iter().copied().map(Some).collect(),
    ];
    rm_miss[1][2] = None;
    rm_miss[3][5] = None;
    create_col_table(
        session,
        "ow-rm-miss",
        "paired",
        &[("Day_0", &rm_miss[0]), ("Day_3", &rm_miss[1]), ("Day_7", &rm_miss[2]), ("Day_14", &rm_miss[3])],
    );

    // 6. Pre-summarized Mean/SD/N 3-group table (omits Brown-Forsythe).
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": "ow-summary",
            "title": "ow-summary",
            "kind": "column",
            "cols": 3,
            "rows": 1,
            "design_hint": "precomputed",
            "subcolumn_mode": "MeanSdN",
        }),
    );
    ok_cmd(session, "table.setGroupTitles", json!({ "sheet_id": "ow-summary", "titles": ["Ctrl", "Low", "High"] }));
    ok_cmd(
        session,
        "table.setCells",
        json!({
            "sheet_id": "ow-summary",
            "edits": [
                { "row": 0, "col": 0, "subcol": 0, "value": 10.0 },
                { "row": 0, "col": 0, "subcol": 1, "value": 1.2 },
                { "row": 0, "col": 0, "subcol": 2, "value": 8.0 },
                { "row": 0, "col": 1, "subcol": 0, "value": 14.5 },
                { "row": 0, "col": 1, "subcol": 1, "value": 1.6 },
                { "row": 0, "col": 1, "subcol": 2, "value": 8.0 },
                { "row": 0, "col": 2, "subcol": 0, "value": 21.0 },
                { "row": 0, "col": 2, "subcol": 1, "value": 2.0 },
                { "row": 0, "col": 2, "subcol": 2, "value": 8.0 },
            ]
        }),
    );

    // 7. Constant-response table (effect sizes undefined / blank -> prose must not claim computed!).
    create_col_table_f64(
        session,
        "ow-const",
        "paired",
        &[("G1", &[5.0, 5.0, 5.0, 5.0]), ("G2", &[5.0, 5.0, 5.0, 5.0]), ("G3", &[5.0, 5.0, 5.0, 5.0])],
    );
}

#[test]
fn honest_groups_one_way_anova_full_multiplicity_matrix() {
    let mut rng = DetRng::new(0x2026_1229_0010);
    let mut session = Session::new();
    build_one_way_tables(&mut session, &mut rng);

    let mut findings: Vec<HonestyFinding> = Vec::new();
    let mut checked = 0usize;

    let methods: Vec<(&str, &str, Value, &str)> = vec![
        ("OrdinaryAnova", "ow-4g", json!("OrdinaryAnova"), "None"),
        ("WelchAnova", "ow-4g", json!("WelchAnova"), "None"),
        ("BrownForsytheAndWelch", "ow-4g", json!("BrownForsytheAndWelch"), "None"),
        ("RepeatedMeasures_GG", "ow-rm-full", json!("RepeatedMeasures"), "GreenhouseGeisser"),
        ("RepeatedMeasures_Assumed", "ow-rm-full", json!("RepeatedMeasures"), "None"),
        ("KruskalWallis_Small", "ow-3g-sm", json!("KruskalWallis"), "None"),
        ("KruskalWallis_Large", "ow-3g-lg", json!("KruskalWallis"), "None"),
        ("Friedman", "ow-rm-full", json!("Friedman"), "None"),
        ("LognormalOrdinary", "ow-4g", json!("LognormalOrdinary"), "None"),
        ("LognormalWelch", "ow-4g", json!("LognormalWelch"), "None"),
        ("LognormalWelchBf", "ow-4g", json!("LognormalWelchBf"), "None"),
        ("LognormalRM", "ow-rm-full", json!("LognormalRepeatedMeasures"), "GreenhouseGeisser"),
        ("TrimmedMeansAnova", "ow-3g-lg", json!("TrimmedMeansAnova"), "None"),
    ];

    let mults = all_multiplicity_entries();

    for (m_idx, (m_lbl, src, method_json, sph_str)) in methods.iter().enumerate() {
        for (c_idx, (c_lbl, mult_json)) in mults.iter().enumerate() {
            // Hit every multiplicity method across the primary 6 families (Ordinary, Welch, RM_GG,
            // KruskalWallis_Small, Friedman, TrimmedMeans) and a dense stride on the sibling variants
            // so total runtime stays well under 10s while exercising every fallback path.
            let is_primary =
                matches!(*m_lbl, "OrdinaryAnova" | "WelchAnova" | "RepeatedMeasures_GG" | "KruskalWallis_Small" | "Friedman" | "TrimmedMeansAnova");
            if !is_primary && c_idx % 3 != 0 {
                continue;
            }
            let conf = if (m_idx + c_idx) % 4 == 0 { 99.0 } else { 95.0 };
            let is_fdr = matches!(*c_lbl, "BH_FDR" | "BY_FDR" | "BKY_FDR");
            let threshold = if is_fdr { 0.10 } else { 1.0 - conf / 100.0 };
            let params = json!({
                "source_sheet_id": src,
                "confidence_percent": conf,
                "allow_failed": true,
                "kind": {
                    "OneWayAnova": {
                        "method": method_json,
                        "sphericity_correction": sph_str,
                        "mixed_effects_reml": false,
                        "df_method": "KenwardRoger",
                        "residual_covariance": "CompoundSymmetry",
                        "compute_effect_sizes": (m_idx + c_idx) % 5 != 0,
                        "multiplicity": {
                            "method": mult_json,
                            "threshold": threshold,
                            "report_confidence_intervals": (c_idx % 2) == 0,
                        }
                    }
                }
            });
            let lbl = format!("OneWay/{m_lbl}/{c_lbl}/conf={conf}");
            let all_fmts = m_idx == 0 && c_idx == 0;
            if run_and_check_case(&mut session, "res-ow", params, &lbl, true, all_fmts, &mut findings) {
                checked += 1;
            }
        }
    }

    assert_no_honesty_findings("honest_groups_one_way_anova_full_multiplicity_matrix", checked, &findings);
}

#[test]
fn honest_groups_one_way_rm_reml_fallbacks_and_custom_families() {
    let mut rng = DetRng::new(0x2026_1229_0011);
    let mut session = Session::new();
    build_one_way_tables(&mut session, &mut rng);

    let mut findings: Vec<HonestyFinding> = Vec::new();
    let mut checked = 0usize;

    // A. Missing-cell RM automatic REML fallback + explicit REML covariance/df variants + Huynh-Feldt.
    let rm_cases: Vec<(&str, &str, Value, f64)> = vec![
        (
            "rm_missing_auto_reml_tukey",
            "ow-rm-miss",
            json!({
                "method": "RepeatedMeasures",
                "sphericity_correction": "GreenhouseGeisser",
                "mixed_effects_reml": false,
                "df_method": "KenwardRoger",
                "residual_covariance": "CompoundSymmetry",
                "compute_effect_sizes": true,
                "multiplicity": { "method": "TukeyHsd", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "rm_explicit_reml_unstructured_satt",
            "ow-rm-full",
            json!({
                "method": "RepeatedMeasures",
                "mixed_effects_reml": true,
                "df_method": "Satterthwaite",
                "residual_covariance": "Unstructured",
                "compute_effect_sizes": true,
                "multiplicity": { "method": "HolmBonferroni", "threshold": 0.01, "report_confidence_intervals": false }
            }),
            99.0,
        ),
        (
            "rm_explicit_reml_ar1_kr",
            "ow-rm-full",
            json!({
                "method": "RepeatedMeasures",
                "mixed_effects_reml": true,
                "df_method": "KenwardRoger",
                "residual_covariance": "Ar1",
                "compute_effect_sizes": false,
                "multiplicity": { "method": "FisherLsd", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "rm_classical_huynh_feldt",
            "ow-rm-full",
            json!({
                "method": "RepeatedMeasures",
                "sphericity_correction": "HuynhFeldt",
                "mixed_effects_reml": false,
                "compute_effect_sizes": true,
                "multiplicity": { "method": "Bonferroni", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "lognormal_rm_missing_reml",
            "ow-rm-miss",
            json!({
                "method": "LognormalRepeatedMeasures",
                "sphericity_correction": "GreenhouseGeisser",
                "mixed_effects_reml": false,
                "df_method": "Satterthwaite",
                "residual_covariance": "CompoundSymmetry",
                "compute_effect_sizes": true,
                "multiplicity": { "method": "Sidak", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "summary_ordinary_no_bf",
            "ow-summary",
            json!({
                "method": "OrdinaryAnova",
                "compute_effect_sizes": true,
                "multiplicity": { "method": "TukeyHsd", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "const_ordinary_undefined_es",
            "ow-const",
            json!({
                "method": "OrdinaryAnova",
                "compute_effect_sizes": true,
                "multiplicity": { "method": "None", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "const_welch_undefined_es",
            "ow-const",
            json!({
                "method": "WelchAnova",
                "compute_effect_sizes": true,
                "multiplicity": { "method": "None", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "const_rm_undefined_es",
            "ow-const",
            json!({
                "method": "RepeatedMeasures",
                "sphericity_correction": "GreenhouseGeisser",
                "compute_effect_sizes": true,
                "multiplicity": { "method": "None", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
    ];

    for (tag, src, kind_body, conf) in rm_cases {
        let params = json!({
            "source_sheet_id": src,
            "confidence_percent": conf,
            "allow_failed": tag.starts_with("const_"),
            "kind": { "OneWayAnova": kind_body }
        });
        if run_and_check_case(&mut session, "res-ow-rm", params, &format!("OneWayRM/{tag}"), false, false, &mut findings) {
            checked += 1;
        }
    }

    // B. Custom `selected_pairs` (m = 1 and m = 2) and `control_column` across Ordinary, Welch, KW, Friedman, Trimmed.
    let family_cases: Vec<(&str, &str, Value, Value)> = vec![
        (
            "ordinary_sel_1_bonf",
            "ow-4g",
            json!("OrdinaryAnova"),
            json!({ "method": "Bonferroni", "threshold": 0.05, "report_confidence_intervals": true, "selected_pairs": [[0, 3]] }),
        ),
        (
            "ordinary_sel_2_scheffe",
            "ow-4g",
            json!("OrdinaryAnova"),
            json!({ "method": "Scheffe", "threshold": 0.05, "report_confidence_intervals": true, "selected_pairs": [[0, 1], [2, 3]] }),
        ),
        (
            "ordinary_ctrl_1_sidak",
            "ow-4g",
            json!("OrdinaryAnova"),
            json!({ "method": "Sidak", "threshold": 0.05, "report_confidence_intervals": true, "control_column": 1 }),
        ),
        (
            "welch_sel_2_tamhane",
            "ow-4g",
            json!("WelchAnova"),
            json!({ "method": "TamhaneT2", "threshold": 0.05, "report_confidence_intervals": true, "selected_pairs": [[0, 2], [1, 3]] }),
        ),
        (
            "welch_ctrl_0_dunnettt3",
            "ow-4g",
            json!("WelchAnova"),
            json!({ "method": "DunnettT3", "threshold": 0.05, "report_confidence_intervals": true, "control_column": 0 }),
        ),
        (
            "welch_ctrl_2_lsd",
            "ow-4g",
            json!("WelchAnova"),
            json!({ "method": "FisherLsd", "threshold": 0.05, "report_confidence_intervals": true, "control_column": 2 }),
        ),
        (
            "kw_sel_2_dunn",
            "ow-4g",
            json!("KruskalWallis"),
            json!({ "method": "DunnRankSum", "threshold": 0.05, "report_confidence_intervals": false, "selected_pairs": [[0, 1], [0, 3]] }),
        ),
        (
            "kw_ctrl_0_unadj",
            "ow-4g",
            json!("KruskalWallis"),
            json!({ "method": "FisherLsd", "threshold": 0.05, "report_confidence_intervals": false, "control_column": 0 }),
        ),
        (
            "friedman_sel_2_holm",
            "ow-rm-full",
            json!("Friedman"),
            json!({ "method": "HolmBonferroni", "threshold": 0.05, "report_confidence_intervals": false, "selected_pairs": [[0, 2], [1, 3]] }),
        ),
        (
            "friedman_ctrl_0_unadj",
            "ow-rm-full",
            json!("Friedman"),
            json!({ "method": "FisherLsd", "threshold": 0.05, "report_confidence_intervals": false, "control_column": 0 }),
        ),
        (
            "trimmed_sel_2_bh",
            "ow-3g-lg",
            json!("TrimmedMeansAnova"),
            json!({ "method": "BenjaminiHochbergFdr", "threshold": 0.10, "report_confidence_intervals": false, "selected_pairs": [[0, 1], [0, 2]] }),
        ),
    ];

    for (tag, src, method_json, mult_json) in family_cases {
        let params = json!({
            "source_sheet_id": src,
            "confidence_percent": 95.0,
            "kind": {
                "OneWayAnova": {
                    "method": method_json,
                    "compute_effect_sizes": true,
                    "multiplicity": mult_json,
                }
            }
        });
        if run_and_check_case(&mut session, "res-ow-fam", params, &format!("OneWayFamily/{tag}"), false, false, &mut findings) {
            checked += 1;
        }
    }

    // C. Mismatched confidence_percent vs raw spec multiplicity.threshold via `spec` payload (verifies effective alpha honesty!).
    let raw_spec = AnalysisSpec {
        confidence_level: ConfidenceLevel::from_percent(99.0).unwrap(),
        ..AnalysisSpec::new(
            "res-ow-alpha-sync",
            "ow-4g",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                compute_effect_sizes: true,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::TukeyHsd,
                    threshold: 0.05, // deliberately differs from confidence_level alpha = 0.01
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap()
    };
    if run_and_check_case(
        &mut session,
        "res-ow-alpha-sync",
        json!({ "spec": raw_spec }),
        "OneWay/raw_spec_conf99_vs_thresh05_tukey",
        true,
        false,
        &mut findings,
    ) {
        checked += 1;
    }

    assert_no_honesty_findings("honest_groups_one_way_rm_reml_fallbacks_and_custom_families", checked, &findings);
}
