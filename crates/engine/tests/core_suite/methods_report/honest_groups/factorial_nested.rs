//! Generated `honest-methods` guard suite for `FactorialAnova` (2-way, 3-way, multifactor MV,
//! between-subjects, row/col/both RM, missing-cell REML fallback, custom formulas & overridden
//! interaction orders, all multiplicity methods & family modes), `NestedComparison`, `Ancova`,
//! and `Manova`.

use crate::prelude::*;

use super::{
    DetRng, HonestyFinding, assert_no_honesty_findings, create_grouped_table, create_mv_table, create_nested_table, patched_default_json,
    run_and_check_case,
};

fn build_factorial_tables(session: &mut Session, rng: &mut DetRng) {
    // 1. Balanced 2-way Grouped table (3 rows × 3 columns × 4 replicates).
    let mut cols: Vec<Vec<Vec<Option<f64>>>> = Vec::new();
    for c in 0..3 {
        let mut c_rows = Vec::new();
        for r in 0..3 {
            let mut reps = Vec::new();
            for s in 0..4 {
                let subj = s as f64 * 0.9;
                reps.push(Some(10.0 + (r as f64) * 3.2 + (c as f64) * 4.5 + (r * c) as f64 * 1.1 + subj + rng.noise(0.4)));
            }
            c_rows.push(reps);
        }
        cols.push(c_rows);
    }
    let refs: Vec<Vec<&[Option<f64>]>> = cols.iter().map(|cr| cr.iter().map(Vec::as_slice).collect()).collect();
    create_grouped_table(
        session,
        "fac-2w",
        &["Dose_Low", "Dose_Mid", "Dose_High"],
        &[("Placebo", &refs[0]), ("Drug_A", &refs[1]), ("Drug_B", &refs[2])],
    );

    // 2. Missing-cell 2-way Grouped table -> forces automatic REML on RM designs!
    let mut cols_miss = cols.clone();
    cols_miss[1][1][2] = None;
    cols_miss[2][0][3] = None;
    let refs_miss: Vec<Vec<&[Option<f64>]>> = cols_miss.iter().map(|cr| cr.iter().map(Vec::as_slice).collect()).collect();
    create_grouped_table(
        session,
        "fac-2w-miss",
        &["Dose_Low", "Dose_Mid", "Dose_High"],
        &[("Placebo", &refs_miss[0]), ("Drug_A", &refs_miss[1]), ("Drug_B", &refs_miss[2])],
    );

    // 3. 3-way Grouped table (2×2 column grouping × 3 rows × 3 replicates).
    let mut c3: Vec<Vec<Vec<Option<f64>>>> = Vec::new();
    for c in 0..4 {
        let mut c_rows = Vec::new();
        for r in 0..3 {
            let reps: Vec<Option<f64>> =
                (0..3).map(|s| Some(8.0 + (c / 2) as f64 * 3.0 + (c % 2) as f64 * 2.5 + r as f64 * 2.0 + s as f64 * 0.7 + rng.noise(0.35))).collect();
            c_rows.push(reps);
        }
        c3.push(c_rows);
    }
    let mut tbl3 = GroupedTable::new(SubcolumnMode::RawReplicates(3), 4, 3).unwrap();
    tbl3.row_titles = vec!["Time_0".into(), "Time_1".into(), "Time_2".into()];
    tbl3.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: "Genotype".into(),
        factor_1_levels: ["WT".into(), "KO".into()],
        factor_2_name: "Treatment".into(),
        factor_2_levels: ["Ctrl".into(), "Treated".into()],
    });
    for (c, title) in ["WT_Ctrl", "WT_Treated", "KO_Ctrl", "KO_Treated"].iter().enumerate() {
        tbl3.data_sets[c].title = (*title).to_owned();
        for r in 0..3 {
            for s in 0..3 {
                tbl3.data_sets[c].cells[r][s] = Cell::number(c3[c][r][s].unwrap());
            }
        }
    }
    let mut doc = session.document().clone();
    doc.add_data_sheet(DataSheet::new("fac-3w", "ThreeWay", TableArchetype::Grouped(tbl3)).unwrap()).unwrap();
    *session = Session::from_document(doc);

    // 4. Multifactor MV table (3 categorical factors + continuous outcome).
    let mut f1 = Vec::new();
    let mut f2 = Vec::new();
    let mut f3 = Vec::new();
    let mut y = Vec::new();
    for a in 0..2 {
        for b in 0..3 {
            for c in 0..2 {
                for rep in 0..3 {
                    f1.push(json!(if a == 0 { "Wild" } else { "Mut" }));
                    f2.push(json!(["Low", "Med", "High"][b]));
                    f3.push(json!(if c == 0 { "Male" } else { "Female" }));
                    y.push(json!(15.0 + a as f64 * 4.0 + b as f64 * 2.5 + c as f64 * 1.8 + rep as f64 * 0.2 + rng.noise(0.5)));
                }
            }
        }
    }
    create_mv_table(
        session,
        "fac-mv",
        &[("Genotype", "categorical", &f1), ("Dose", "categorical", &f2), ("Sex", "categorical", &f3), ("Response", "continuous", &y)],
    );
}

#[test]
fn honest_groups_factorial_anova_matrix() {
    let mut rng = DetRng::new(0x2026_1229_0020);
    let mut session = Session::new();
    build_factorial_tables(&mut session, &mut rng);

    let mut findings: Vec<HonestyFinding> = Vec::new();
    let mut checked = 0usize;

    let cases: Vec<(&str, &str, Value, f64)> = vec![
        // Between-subjects 2-way: Type III, Type I, reduced order, custom selective formula (CB-2030/CB-2035).
        (
            "2w_between_type3_tukey",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "multiplicity": { "method": "TukeyHsd", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "2w_between_type1_es_off_lsd",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeI",
                "repeated_measures": "None", "compute_effect_sizes": false,
                "multiplicity": { "method": "FisherLsd", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "2w_main_effects_only_order1",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 1, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "multiplicity": { "method": "HolmBonferroni", "threshold": 0.01, "report_confidence_intervals": false }
            }),
            99.0,
        ),
        (
            "2w_custom_formula_main_only",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "formula": { "include_intercept": true, "terms": [{ "Main": 0 }, { "Main": 1 }] },
                "multiplicity": { "method": "Bonferroni", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        // Repeated-measures 2-way: Row/Col/Both × GG/HF/None + missing-cell REML + Unstructured + AR(1) + Type I on REML.
        (
            "2w_rm_row_gg_holm",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "RowFactorMatched", "sphericity_correction": "GreenhouseGeisser",
                "mixed_effects_reml": false, "compute_effect_sizes": true,
                "multiplicity": { "method": "HolmSidak", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "2w_rm_col_hf_sidak",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "ColumnFactorMatched", "sphericity_correction": "HuynhFeldt",
                "mixed_effects_reml": false, "compute_effect_sizes": true,
                "multiplicity": { "method": "Sidak", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "2w_rm_both_assumed_dunnett",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "BothFactorsMatched", "sphericity_correction": "None",
                "mixed_effects_reml": false, "compute_effect_sizes": true,
                "control_factor": 1,
                "multiplicity": { "method": { "Dunnett": { "control_column": 0 } }, "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "2w_rm_missing_auto_reml_type1_override",
            "fac-2w-miss",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeI",
                "repeated_measures": "RowFactorMatched", "fit_reml_on_missing": true,
                "mixed_effects_reml": false, "df_method": "KenwardRoger", "compute_effect_sizes": true,
                "multiplicity": { "method": "TukeyHsd", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "2w_rm_reml_unstructured_satt",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "RowFactorMatched", "mixed_effects_reml": true,
                "df_method": "Satterthwaite", "residual_covariance": "Unstructured",
                "compute_effect_sizes": true,
                "multiplicity": { "method": "BenjaminiHochbergFdr", "threshold": 0.10, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "2w_rm_reml_ar1_formula_main",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeI",
                "repeated_measures": "RowFactorMatched", "mixed_effects_reml": true,
                "df_method": "KenwardRoger", "residual_covariance": "Ar1",
                "formula": { "include_intercept": true, "terms": [{ "Main": 0 }, { "Main": 1 }] },
                "compute_effect_sizes": true,
                "multiplicity": { "method": "None", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "2w_rm_classical_formula_main_only",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "RowFactorMatched", "mixed_effects_reml": false,
                "formula": { "include_intercept": true, "terms": [{ "Main": 0 }, { "Main": 1 }] },
                "compute_effect_sizes": true,
                "multiplicity": { "method": "None", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "2w_rm_reml_cs_type1_formula_main_only",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeI",
                "repeated_measures": "RowFactorMatched", "mixed_effects_reml": true,
                "df_method": "KenwardRoger", "residual_covariance": "CompoundSymmetry",
                "formula": { "include_intercept": true, "terms": [{ "Main": 0 }, { "Main": 1 }] },
                "compute_effect_sizes": true,
                "multiplicity": { "method": "None", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        // Family partitioning modes + custom selected pairs / preselected pairs / swap_direction / heteroscedasticity.
        (
            "2w_family_per_slice_bonf",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "comparison_family_mode": "PerSliceFamilies",
                "multiplicity": { "method": "Bonferroni", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "2w_family_one_factor_diff_scheffe",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "comparison_family_mode": "CellsDifferingByOneFactor",
                "multiplicity": { "method": "Scheffe", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "2w_family_grand_bh",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "comparison_family_mode": "SingleGrandFamily",
                "swap_direction": true, "heteroscedasticity_test": true,
                "multiplicity": { "method": "BenjaminiHochbergFdr", "threshold": 0.10, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "2w_family_preselected_pairs",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "comparison_family_mode": "PreselectedPairs",
                "preselected_pairs": [[0, 1], [0, 4]],
                "multiplicity": { "method": "Sidak", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "2w_selected_pairs_row_factor",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "control_factor": 0,
                "multiplicity": { "method": "HolmBonferroni", "threshold": 0.05, "report_confidence_intervals": false, "selected_pairs": [[0, 2]] }
            }),
            95.0,
        ),
        // 3-way Grouped: between-subjects + RM with max_interaction_order=2 override + custom formula!
        (
            "3w_between_tukey",
            "fac-3w",
            json!({
                "three_way": true, "max_interaction_order": 3, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "emit_consolidated_data_tab": true,
                "multiplicity": { "method": "TukeyHsd", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "3w_rm_classical_order2_overridden_to_3",
            "fac-3w",
            json!({
                "three_way": true, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "RowFactorMatched", "sphericity_correction": "GreenhouseGeisser",
                "three_way_rm_factors": [false, false, true], "mixed_effects_reml": false,
                "compute_effect_sizes": true,
                "multiplicity": { "method": "HolmBonferroni", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "3w_between_formula_order2",
            "fac-3w",
            json!({
                "three_way": true, "max_interaction_order": 3, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "formula": { "include_intercept": true, "terms": [{ "Main": 0 }, { "Main": 1 }, { "Main": 2 }, { "Interaction2": [0, 1] }] },
                "multiplicity": { "method": "FisherLsd", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        // Multifactor MV ANOVA: 3-way with custom formula + selected pairs + control_column.
        (
            "mv_3w_formula_selective",
            "fac-mv",
            json!({
                "three_way": false, "multifactor_columns": [0, 1, 2], "response_column": 3,
                "max_interaction_order": 2, "ss_type": "TypeIII", "repeated_measures": "None",
                "compute_effect_sizes": true,
                "formula": { "include_intercept": true, "terms": [{ "Main": 0 }, { "Main": 1 }, { "Main": 2 }, { "Interaction2": [0, 1] }] },
                "multiplicity": { "method": "TukeyHsd", "threshold": 0.05, "report_confidence_intervals": true }
            }),
            95.0,
        ),
        (
            "mv_2w_ctrl_dunnett_conf99",
            "fac-mv",
            json!({
                "three_way": false, "multifactor_columns": [0, 1], "response_column": 3,
                "max_interaction_order": 2, "ss_type": "TypeIII", "repeated_measures": "None",
                "compute_effect_sizes": true, "control_factor": 1,
                "multiplicity": { "method": { "Dunnett": { "control_column": 0 } }, "threshold": 0.01, "report_confidence_intervals": true }
            }),
            99.0,
        ),
        // Additional multiplicity procedures on 2-way factorial (GamesHowell, DunnettT3, TamhaneT2, NewmanKeuls, Duncan, BY, BKY, Hochberg, Hommel).
        (
            "2w_mult_newman_keuls",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "multiplicity": { "method": "NewmanKeuls", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "2w_mult_duncan",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "multiplicity": { "method": "Duncan", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "2w_mult_hochberg",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "multiplicity": { "method": "Hochberg", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "2w_mult_hommel",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "multiplicity": { "method": "Hommel", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "2w_mult_by_fdr",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "multiplicity": { "method": "BenjaminiYekutieliFdr", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
        (
            "2w_mult_bky_fdr",
            "fac-2w",
            json!({
                "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
                "repeated_measures": "None", "compute_effect_sizes": true,
                "multiplicity": { "method": "TwoStageBkyFdr", "threshold": 0.05, "report_confidence_intervals": false }
            }),
            95.0,
        ),
    ];

    for (idx, (tag, src, kind_body, conf)) in cases.into_iter().enumerate() {
        let full_body = patched_default_json::<FactorialAnovaSpec>(kind_body);
        let params = json!({
            "source_sheet_id": src,
            "confidence_percent": conf,
            "allow_failed": true,
            "kind": { "FactorialAnova": full_body }
        });
        if run_and_check_case(&mut session, "res-fac", params, &format!("Factorial/{tag}"), true, idx == 0, &mut findings) {
            checked += 1;
        }
    }

    // Zero-subject-variance 2-way RM table exercising REML zero-variance policies.
    create_grouped_table(
        &mut session,
        "fac-2w-zerovar",
        &["Low", "High"],
        &[
            ("Placebo", &[&[Some(10.0), Some(10.2), Some(9.8), Some(10.1)], &[Some(15.0), Some(14.8), Some(15.2), Some(14.9)]]),
            ("Drug", &[&[Some(13.0), Some(12.8), Some(13.2), Some(12.9)], &[Some(20.0), Some(20.2), Some(19.8), Some(20.1)]]),
        ],
    );
    for pol in ["BoundAtZero", "DropZeroRandomTerm", "Unbounded", "LegacyFallback"] {
        let body = patched_default_json::<FactorialAnovaSpec>(json!({
            "three_way": false, "max_interaction_order": 2, "ss_type": "TypeIII",
            "repeated_measures": "RowFactorMatched", "mixed_effects_reml": true,
            "reml_zero_variance_policy": pol, "compute_effect_sizes": true,
            "multiplicity": { "method": "None", "threshold": 0.05, "report_confidence_intervals": false }
        }));
        let params = json!({
            "source_sheet_id": "fac-2w-zerovar",
            "confidence_percent": 95.0,
            "allow_failed": true,
            "kind": { "FactorialAnova": body }
        });
        if run_and_check_case(&mut session, "res-fac-zv", params, &format!("Factorial/reml_zerovar/{pol}"), true, false, &mut findings) {
            checked += 1;
        }
    }

    // Raw spec with confidence_level=99% vs multiplicity.threshold=0.05 on FactorialAnova.
    let raw_fac_spec = AnalysisSpec {
        confidence_level: ConfidenceLevel::from_percent(99.0).unwrap(),
        ..AnalysisSpec::new(
            "res-fac-alpha-sync",
            "fac-2w",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::TukeyHsd,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..FactorialAnovaSpec::default()
            }),
        )
        .unwrap()
    };
    if run_and_check_case(
        &mut session,
        "res-fac-alpha-sync",
        json!({ "spec": raw_fac_spec }),
        "Factorial/raw_spec_conf99_vs_thresh05_tukey",
        true,
        false,
        &mut findings,
    ) {
        checked += 1;
    }

    assert_no_honesty_findings("honest_groups_factorial_anova_matrix", checked, &findings);
}

#[test]
fn honest_groups_nested_ancova_manova_matrix() {
    let mut rng = DetRng::new(0x2026_1229_0025);
    let mut session = Session::new();

    // 1. Nested tables: balanced 3-group, unbalanced/singular random effect 3-group.
    let mut mk_nested = |base_offsets: [f64; 3], cluster_sd: f64, drop_one: bool| -> Vec<Vec<Vec<Option<f64>>>> {
        (0..3)
            .map(|g| {
                (0..3)
                    .map(|u| {
                        let c_eff = (u as f64 - 1.0) * cluster_sd;
                        (0..4)
                            .map(|r| if drop_one && g == 1 && u == 2 && r == 3 { None } else { Some(base_offsets[g] + c_eff + rng.noise(0.5)) })
                            .collect()
                    })
                    .collect()
            })
            .collect()
    };
    let n_bal = mk_nested([10.0, 15.0, 22.0], 1.8, false);
    let nb_refs: Vec<Vec<&[Option<f64>]>> = n_bal.iter().map(|g| g.iter().map(Vec::as_slice).collect()).collect();
    create_nested_table(&mut session, "nest-bal", &[("Vehicle", &nb_refs[0]), ("Low", &nb_refs[1]), ("High", &nb_refs[2])]);

    let n_sing = mk_nested([10.0, 14.0, 20.0], 0.0, true);
    let ns_refs: Vec<Vec<&[Option<f64>]>> = n_sing.iter().map(|g| g.iter().map(Vec::as_slice).collect()).collect();
    create_nested_table(&mut session, "nest-sing", &[("Ctrl", &ns_refs[0]), ("Dose_1", &ns_refs[1]), ("Dose_2", &ns_refs[2])]);

    // 2. ANCOVA + MANOVA MultipleVariables table (3 groups, 2 covariates / 3 numeric responses, 24 subjects).
    let mut grp = Vec::new();
    let mut cov1 = Vec::new();
    let mut cov2 = Vec::new();
    let mut y1 = Vec::new();
    let mut y2 = Vec::new();
    let mut y3 = Vec::new();
    for g in 0..3 {
        let g_name = ["Placebo", "Drug_Low", "Drug_High"][g];
        for i in 0..8 {
            let x1 = 5.0 + i as f64 * 1.1 + rng.noise(0.3);
            let x2 = 20.0 + (i % 4) as f64 * 2.5 + rng.noise(0.5);
            grp.push(json!(g_name));
            cov1.push(json!(x1));
            cov2.push(json!(x2));
            y1.push(json!(10.0 + g as f64 * 4.5 + 1.4 * x1 + 0.3 * x2 + rng.noise(0.8)));
            y2.push(json!(30.0 + g as f64 * 6.0 - 0.8 * x1 + 0.5 * x2 + rng.noise(1.1)));
            y3.push(json!(5.0 + g as f64 * 2.2 + 0.4 * x1 + 0.2 * x2 + rng.noise(0.6)));
        }
    }
    create_mv_table(
        &mut session,
        "mv-anc-man",
        &[
            ("Response_1", "continuous", &y1),
            ("Group", "categorical", &grp),
            ("Covariate_Age", "continuous", &cov1),
            ("Covariate_Weight", "continuous", &cov2),
            ("Response_2", "continuous", &y2),
            ("Response_3", "continuous", &y3),
        ],
    );

    // 3. Low-df ANCOVA table (6 rows across 3 groups -> skips homogeneity-of-slopes interaction test!).
    create_mv_table(
        &mut session,
        "mv-anc-lowdf",
        &[
            ("Y", "continuous", &[json!(10.1), json!(11.5), json!(14.2), json!(15.8), json!(19.1), json!(20.7)]),
            ("Arm", "categorical", &[json!("A"), json!("A"), json!("B"), json!("B"), json!("C"), json!("C")]),
            ("Cov", "continuous", &[json!(1.0), json!(2.0), json!(1.5), json!(2.5), json!(1.2), json!(2.2)]),
        ],
    );

    let mut findings: Vec<HonestyFinding> = Vec::new();
    let mut checked = 0usize;

    // --- NestedComparison ---
    let nested_mults: &[(&str, Value)] = &[
        ("None", json!("None")),
        ("FisherLsd", json!("FisherLsd")),
        ("TukeyHsd", json!("TukeyHsd")),
        ("Dunnett_0", json!({ "Dunnett": { "control_column": 0 } })),
        ("Bonferroni", json!("Bonferroni")),
        ("Sidak", json!("Sidak")),
        ("HolmBonferroni", json!("HolmBonferroni")),
        ("HolmSidak", json!("HolmSidak")),
        ("Hochberg", json!("Hochberg")),
        ("Hommel", json!("Hommel")),
        ("Scheffe", json!("Scheffe")),
        ("NewmanKeuls", json!("NewmanKeuls")),
        ("Duncan", json!("Duncan")),
        ("BH_FDR", json!("BenjaminiHochbergFdr")),
        ("BY_FDR", json!("BenjaminiYekutieliFdr")),
        ("BKY_FDR", json!("TwoStageBkyFdr")),
        ("LinearTrend", json!("LinearTrend")),
    ];
    // Nested t-test (2 groups) × KR & Satterthwaite.
    for (df_m, src) in [("KenwardRoger", "nest-bal"), ("Satterthwaite", "nest-sing")] {
        let params = json!({
            "source_sheet_id": src,
            "selected_data_sets": [0, 1],
            "confidence_percent": 95.0,
            "kind": {
                "NestedComparison": {
                    "two_group_t_test": true,
                    "df_method": df_m,
                    "multiplicity": { "method": "TukeyHsd", "threshold": 0.05, "report_confidence_intervals": true }
                }
            }
        });
        if run_and_check_case(&mut session, "res-nest-t", params, &format!("NestedT/{src}/{df_m}"), false, false, &mut findings) {
            checked += 1;
        }
    }
    // Nested 1-way ANOVA × multiplicity matrix + selected_pairs + 2-group fallback.
    for (idx, (m_lbl, m_json)) in nested_mults.iter().enumerate() {
        let src = if idx % 3 == 0 { "nest-sing" } else { "nest-bal" };
        let df_m = if idx % 2 == 0 { "KenwardRoger" } else { "Satterthwaite" };
        let conf = if idx % 4 == 0 { 99.0 } else { 95.0 };
        let is_fdr = m_lbl.contains("FDR");
        let thresh = if is_fdr { 0.10 } else { 1.0 - conf / 100.0 };
        let params = json!({
            "source_sheet_id": src,
            "confidence_percent": conf,
            "allow_failed": true,
            "kind": {
                "NestedComparison": {
                    "two_group_t_test": false,
                    "df_method": df_m,
                    "multiplicity": { "method": m_json, "threshold": thresh, "report_confidence_intervals": true }
                }
            }
        });
        if run_and_check_case(&mut session, "res-nest-a", params, &format!("NestedAnova/{src}/{df_m}/{m_lbl}"), true, idx == 0, &mut findings) {
            checked += 1;
        }
    }
    // Nested 1-way ANOVA with selected_pairs (m = 1).
    let params_nest_sel = json!({
        "source_sheet_id": "nest-bal",
        "confidence_percent": 95.0,
        "kind": {
            "NestedComparison": {
                "two_group_t_test": false,
                "df_method": "KenwardRoger",
                "multiplicity": { "method": "Bonferroni", "threshold": 0.05, "report_confidence_intervals": true, "selected_pairs": [[0, 2]] }
            }
        }
    });
    if run_and_check_case(&mut session, "res-nest-sel", params_nest_sel, "NestedAnova/selected_pairs_1", false, false, &mut findings) {
        checked += 1;
    }

    // --- ANCOVA ---
    let ancova_mults: &[(&str, Value)] = &[
        ("None", json!("None")),
        ("FisherLsd", json!("FisherLsd")),
        ("TukeyHsd", json!("TukeyHsd")),
        ("Dunnett_0", json!({ "Dunnett": { "control_column": 0 } })),
        ("Bonferroni", json!("Bonferroni")),
        ("Sidak", json!("Sidak")),
        ("HolmBonferroni", json!("HolmBonferroni")),
        ("HolmSidak", json!("HolmSidak")),
        ("Hochberg", json!("Hochberg")),
        ("Hommel", json!("Hommel")),
        ("Scheffe", json!("Scheffe")),
        ("GamesHowell", json!("GamesHowell")),
        ("BH_FDR", json!("BenjaminiHochbergFdr")),
        ("BY_FDR", json!("BenjaminiYekutieliFdr")),
        ("BKY_FDR", json!("TwoStageBkyFdr")),
    ];
    for (idx, (m_lbl, m_json)) in ancova_mults.iter().enumerate() {
        let covs = if idx % 2 == 0 { json!([2]) } else { json!([2, 3]) };
        let ss = if idx % 3 == 0 { "TypeI" } else { "TypeIII" };
        let conf = if idx % 4 == 0 { 99.0 } else { 95.0 };
        let is_fdr = m_lbl.contains("FDR");
        let thresh = if is_fdr { 0.10 } else { 1.0 - conf / 100.0 };
        let params = json!({
            "source_sheet_id": "mv-anc-man",
            "confidence_percent": conf,
            "allow_failed": true,
            "kind": {
                "Ancova": {
                    "response_column": 0,
                    "group_column": 1,
                    "covariate_columns": covs,
                    "ss_type": ss,
                    "test_homogeneity_of_slopes": idx % 2 == 0,
                    "compute_effect_sizes": idx % 5 != 0,
                    "multiplicity": { "method": m_json, "threshold": thresh, "report_confidence_intervals": true }
                }
            }
        });
        if run_and_check_case(&mut session, "res-anc", params, &format!("Ancova/{ss}/{m_lbl}/conf={conf}"), true, idx == 1, &mut findings) {
            checked += 1;
        }
    }
    // ANCOVA with low-df skipped homogeneity-of-slopes + selected_pairs.
    let anc_lowdf = json!({
        "source_sheet_id": "mv-anc-lowdf",
        "confidence_percent": 95.0,
        "kind": {
            "Ancova": {
                "response_column": 0,
                "group_column": 1,
                "covariate_columns": [2],
                "ss_type": "TypeIII",
                "test_homogeneity_of_slopes": true,
                "compute_effect_sizes": true,
                "multiplicity": { "method": "Sidak", "threshold": 0.05, "report_confidence_intervals": true, "selected_pairs": [[0, 2]] }
            }
        }
    });
    if run_and_check_case(&mut session, "res-anc-lowdf", anc_lowdf, "Ancova/lowdf_skipped_slopes_sel1", false, false, &mut findings) {
        checked += 1;
    }

    // --- MANOVA ---
    for (tag, resp_cols, conf) in
        [("2_responses_conf95", json!([0, 4]), 95.0), ("3_responses_conf99", json!([0, 4, 5]), 99.0), ("auto_responses", json!([]), 95.0)]
    {
        let params = json!({
            "source_sheet_id": "mv-anc-man",
            "confidence_percent": conf,
            "kind": {
                "Manova": {
                    "group_column": 1,
                    "response_columns": resp_cols,
                }
            }
        });
        if run_and_check_case(&mut session, "res-manova", params, &format!("Manova/{tag}"), false, tag == "2_responses_conf95", &mut findings) {
            checked += 1;
        }
    }

    assert_no_honesty_findings("honest_groups_nested_ancova_manova_matrix", checked, &findings);
}
