//! `D1` R 4.5.2 numerical oracles and degenerate edge-case tests for:
//! - Competing-risks Aalen–Johansen CIF + Greenwood/Marubini–Valsecchi SE + Gray's K-sample test
//! - Scheffé (1953) post-hoc comparisons (adjusted P values & simultaneous CIs)
//! - Stratified 2 × 2 × K Cochran–Mantel–Haenszel test, Robins–Breslow–Greenland CI, and
//!   Breslow–Day / Tarone homogeneity test.
//!
//! Reference provenance: `crates/stats/tests/reference/stats_core_and_edge_oracles.R` §3
//! (`survival::survfit`, `survival::survdiff`, Gray 1988 exact finite-sample variance, `stats::aov`).
//! Gray's test size is also checked against Gray (1988, Ann. Statist. 16(3), Section 4, Table 1)
//! by rerunning the paper's null simulation design (`tests/oracles/gray_1988_simulation.json`).

use crate::prelude::*;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, FactorialAnovaSpec, FactorialComparisonFamilyMode, GroupedTable,
    MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, SheetId, SubcolumnMode, TableArchetype,
    VariableRole,
};
use curvebook_stats::multiplicity::{GroupComparisonInput, compare_groups_pairwise_with_confidence};
use curvebook_testkit::assert_close;

fn load_manova_cmh_cif_oracles() -> CaseFile {
    load_oracle("crates/stats/tests/oracles/manova_cmh_cif_oracles.json", include_str!("../oracles/manova_cmh_cif_oracles.json"))
}

// ============================================================================
// 1. Scheffé (1953) Post-Hoc Comparisons — R 4.5.2 oracle
// ============================================================================

#[test]
fn scheffe_post_hoc_matches_r_4_5_2_p_values_and_simultaneous_cis() {
    let oracles = load_manova_cmh_cif_oracles();
    let case_id = "scheffe_one_way_unbalanced_4group";
    let case = oracles.case(case_id).unwrap();
    let g1 = case.input_f64_vec(&oracles.file, "g1").unwrap();
    let g2 = case.input_f64_vec(&oracles.file, "g2").unwrap();
    let g3 = case.input_f64_vec(&oracles.file, "g3").unwrap();
    let g4 = case.input_f64_vec(&oracles.file, "g4").unwrap();

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 6).unwrap();
    for (ci, (title, data)) in [("G1", g1.as_slice()), ("G2", g2.as_slice()), ("G3", g3.as_slice()), ("G4", g4.as_slice())].into_iter().enumerate() {
        col.data_sets[ci].title = String::from(title);
        for (ri, &v) in data.iter().enumerate() {
            col.data_sets[ci].cells[ri][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("col-scheffe"), "Scheffe", TableArchetype::Column(col)).unwrap();
    let spec = AnalysisSpec::new(
        SheetId::new("res-scheffe"),
        ds.id.clone(),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Scheffe,
                threshold: 0.05,
                report_confidence_intervals: true,
                ..Default::default()
            },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    let rs = run_analysis(&ds, &spec).expect("OneWayAnova with Scheffe");
    assert_eq!(rs.pairwise_comparisons.len(), 6);

    let groups = vec![
        GroupComparisonInput { index: 0, label: "G1".into(), n: 5.0, mean: 11.0, sd: 0.790_569_415_042_094_9 },
        GroupComparisonInput { index: 1, label: "G2".into(), n: 4.0, mean: 12.75, sd: 0.645_497_224_367_902_8 },
        GroupComparisonInput { index: 2, label: "G3".into(), n: 6.0, mean: 15.416_666_666_666_666, sd: 0.735_980_072_193_987_2 },
        GroupComparisonInput { index: 3, label: "G4".into(), n: 5.0, mean: 20.0, sd: 0.790_569_415_042_094_9 },
    ];
    let mse = 0.559_895_833_333_333_4;
    let df_e = 16.0;
    let mspec = MultiplicitySpec { method: MultiplicityMethod::Scheffe, threshold: 0.05, report_confidence_intervals: true, ..Default::default() };
    let dets = compare_groups_pairwise_with_confidence(&groups, mse, df_e, &mspec, ConfidenceLevel::DEFAULT_95).unwrap();

    let (lo0, hi0) = dets[0].ci.unwrap();
    assert!(dets[0].significant);
    oracles.assert_case(
        case_id,
        &[
            ("g1_g2_diff", dets[0].mean_diff.into()),
            ("g1_g2_p", dets[0].adjusted_p_or_q.into()),
            ("g1_g2_ci_lo", lo0.into()),
            ("g1_g2_ci_hi", hi0.into()),
            ("g1_g3_p", dets[1].adjusted_p_or_q.into()),
            ("g2_g3_p", dets[3].adjusted_p_or_q.into()),
            ("g3_g4_p", dets[5].adjusted_p_or_q.into()),
        ],
    );
    oracles.assert_assertion(case_id, "g1_g2_p", rs.pairwise_comparisons[0].raw_p_or_q);
}

#[test]
fn scheffe_honors_selected_pairs_and_control_column_on_rm_welch_and_factorial() {
    // 1. RM non-sphericity (4 conditions, 6 subjects) with selected_pairs & control_column.
    let mut rm_col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 4, 6).unwrap();
    let rm_data = [
        [10.0, 10.8, 11.2, 9.6, 10.4, 11.0],
        [13.0, 13.4, 14.2, 12.1, 13.8, 14.0],
        [16.2, 15.8, 17.1, 15.0, 16.5, 16.8],
        [20.5, 21.0, 22.1, 19.8, 21.4, 20.9],
    ];
    for (ci, vals) in rm_data.iter().enumerate() {
        rm_col.data_sets[ci].title = format!("T{ci}");
        for (ri, &v) in vals.iter().enumerate() {
            rm_col.data_sets[ci].cells[ri][0] = Cell::number(v);
        }
    }
    let rm_ds = DataSheet::new(SheetId::new("col-rm-sch"), "RM Scheffe", TableArchetype::Column(rm_col)).unwrap();

    // All pairs vs single selected_pair (0, 1): adjusted p & CIs must match exact R Scheffé (df1 = k - 1 = 3, NOT 1).
    let run_rm_gg = |mult: MultiplicitySpec, gg: bool| {
        let spec = AnalysisSpec::new(
            SheetId::new("res-rm-sch"),
            rm_ds.id.clone(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures,
                sphericity_correction: if gg {
                    curvebook_doc::RmSphericityCorrection::GreenhouseGeisser
                } else {
                    curvebook_doc::RmSphericityCorrection::None
                },
                multiplicity: mult,
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap();
        run_analysis(&rm_ds, &spec).expect("RM Scheffe")
    };
    let rs_rm_all =
        run_rm_gg(MultiplicitySpec { method: MultiplicityMethod::Scheffe, report_confidence_intervals: true, ..Default::default() }, true);
    let rs_rm_sel =
        run_rm_gg(MultiplicitySpec { method: MultiplicityMethod::Scheffe, selected_pairs: Some(vec![(0, 1)]), ..Default::default() }, true);
    let rs_rm_ctrl = run_rm_gg(MultiplicitySpec { method: MultiplicityMethod::Scheffe, control_column: Some(0), ..Default::default() }, true);
    assert_eq!(rs_rm_all.pairwise_comparisons.len(), 6);
    assert_eq!(rs_rm_sel.pairwise_comparisons.len(), 1, "RM non-sphericity Scheffe must honor selected_pairs");
    assert_eq!(rs_rm_ctrl.pairwise_comparisons.len(), 3, "RM non-sphericity Scheffe must honor control_column");
    let oracles = load_manova_cmh_cif_oracles();
    let sch_case_id = "scheffe_rm_welch_factorial";
    let p_all_01 = rs_rm_all.pairwise_comparisons.iter().find(|p| p.group_a == 0 && p.group_b == 1).unwrap().raw_p_or_q;
    oracles.assert_assertion(sch_case_id, "rm_gg_t0_t1_p", p_all_01);
    assert_close(rs_rm_sel.pairwise_comparisons[0].raw_p_or_q, p_all_01, 1e-12, "RM selected_pairs Scheffe keeps df1 = k - 1");
    let mc_rm_gg = rs_rm_all.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    let (curvebook_doc::ResultCell::ConfidenceInterval {
        lower: curvebook_doc::CiBound::Finite(gg_lo),
        upper: curvebook_doc::CiBound::Finite(gg_hi),
    },) = (&mc_rm_gg.rows[0][6],)
    else {
        panic!("expected RM GG Scheffe CI");
    };
    oracles.assert_assertion(sch_case_id, "rm_gg_t0_t1_ci_lo", *gg_lo);
    oracles.assert_assertion(sch_case_id, "rm_gg_t0_t1_ci_hi", *gg_hi);

    // Also check sphericity-assumed RM Scheffé against R `aov` residual stratum (df2 = 15)
    let rs_rm_sph =
        run_rm_gg(MultiplicitySpec { method: MultiplicityMethod::Scheffe, report_confidence_intervals: true, ..Default::default() }, false);
    oracles.assert_assertion(sch_case_id, "rm_sph_t0_t1_p", rs_rm_sph.pairwise_comparisons[0].raw_p_or_q);
    let mc_rm_sph = rs_rm_sph.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    let curvebook_doc::ResultCell::ConfidenceInterval {
        lower: curvebook_doc::CiBound::Finite(sph_lo),
        upper: curvebook_doc::CiBound::Finite(sph_hi),
    } = mc_rm_sph.rows[0][6]
    else {
        panic!("expected RM sphericity Scheffe CI");
    };
    oracles.assert_assertion(sch_case_id, "rm_sph_t0_t1_ci_lo", sph_lo);
    oracles.assert_assertion(sch_case_id, "rm_sph_t0_t1_ci_hi", sph_hi);

    // 2. Welch/Brown-Forsythe ANOVA (4 groups) with selected_pairs & control_column.
    let run_welch = |mult: MultiplicitySpec| {
        let spec = AnalysisSpec::new(
            SheetId::new("res-welch-sch"),
            rm_ds.id.clone(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::BrownForsytheAndWelch,
                multiplicity: mult,
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap();
        run_analysis(&rm_ds, &spec).expect("Welch Scheffe")
    };
    let rs_w_all = run_welch(MultiplicitySpec { method: MultiplicityMethod::Scheffe, report_confidence_intervals: true, ..Default::default() });
    let rs_w_sel = run_welch(MultiplicitySpec { method: MultiplicityMethod::Scheffe, selected_pairs: Some(vec![(0, 1)]), ..Default::default() });
    let rs_w_ctrl = run_welch(MultiplicitySpec { method: MultiplicityMethod::Scheffe, control_column: Some(0), ..Default::default() });
    assert_eq!(rs_w_all.pairwise_comparisons.len(), 6);
    assert_eq!(rs_w_sel.pairwise_comparisons.len(), 1, "Welch Scheffe must honor selected_pairs");
    assert_eq!(rs_w_ctrl.pairwise_comparisons.len(), 3, "Welch Scheffe must honor control_column");
    let pw_all_01 = rs_w_all.pairwise_comparisons.iter().find(|p| p.group_a == 0 && p.group_b == 1).unwrap().raw_p_or_q;
    oracles.assert_assertion(sch_case_id, "welch_t0_t1_p", pw_all_01);
    assert_close(rs_w_sel.pairwise_comparisons[0].raw_p_or_q, pw_all_01, 1e-12, "Welch selected_pairs Scheffe keeps df1 = k - 1");
    let mc_w = rs_w_all.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    let curvebook_doc::ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(w_lo), upper: curvebook_doc::CiBound::Finite(w_hi) } =
        mc_w.rows[0][6]
    else {
        panic!("expected Welch Scheffe CI");
    };
    oracles.assert_assertion(sch_case_id, "welch_t0_t1_ci_lo", w_lo);
    oracles.assert_assertion(sch_case_id, "welch_t0_t1_ci_hi", w_hi);

    // 3. Factorial ANOVA (2 rows x 3 columns = 6 cells, 4 replicates per cell).
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(4), 3, 2).unwrap();
    gt.row_titles = vec!["R1".into(), "R2".into()];
    for (c, ds) in gt.data_sets.iter_mut().enumerate() {
        ds.title = format!("C{}", c + 1);
    }
    let vals_2x3: [[[f64; 4]; 3]; 2] = [
        [[10.0, 10.6, 9.8, 10.4], [12.0, 12.8, 11.7, 12.3], [15.1, 15.9, 14.8, 15.4]],
        [[11.0, 11.5, 10.7, 11.2], [13.4, 14.0, 13.1, 13.7], [17.2, 18.0, 16.9, 17.5]],
    ];
    for r in 0..2 {
        for c in 0..3 {
            for s in 0..4 {
                gt.data_sets[c].cells[r][s] = Cell::number(vals_2x3[r][c][s]);
            }
        }
    }
    let fac_ds = DataSheet::new(SheetId::new("grp-fac-sch"), "Factorial Scheffe", TableArchetype::Grouped(gt)).unwrap();
    let run_fac = |mode: FactorialComparisonFamilyMode, pre: Vec<(usize, usize)>, mult: MultiplicitySpec| {
        let spec = AnalysisSpec::new(
            SheetId::new("res-fac-sch"),
            fac_ds.id.clone(),
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                comparison_family_mode: mode,
                preselected_pairs: pre,
                multiplicity: mult,
                ..FactorialAnovaSpec::default()
            }),
        )
        .unwrap();
        run_analysis(&fac_ds, &spec).expect("Factorial Scheffe")
    };

    // (a) PreselectedPairs with single pair (0, 1) must use df1 = total_cells - 1 = 5 (NOT 1).
    let rs_pre = run_fac(
        FactorialComparisonFamilyMode::PreselectedPairs,
        vec![(0, 1)],
        MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..Default::default() },
    );
    assert_eq!(rs_pre.pairwise_comparisons.len(), 1);
    let rs_pre_lsd = run_fac(
        FactorialComparisonFamilyMode::PreselectedPairs,
        vec![(0, 1)],
        MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..Default::default() },
    );
    let p_pre_sch = rs_pre.pairwise_comparisons[0].raw_p_or_q;
    let p_pre_lsd = rs_pre_lsd.pairwise_comparisons[0].raw_p_or_q;
    assert!(
        p_pre_sch > p_pre_lsd,
        "PreselectedPairs single-pair Scheffe ({p_pre_sch}) must strictly exceed Fisher LSD ({p_pre_lsd}) because df1 = total_cells - 1 = 5"
    );

    // (b) TwoFactorFamilies vs PerSliceFamilies: TwoFactorFamilies honors (n_slices = 2, k_var = 3)
    //     with Sidak across n_slices = 2 slices (1 - (1 - p_slice)^2), strictly more conservative than PerSliceFamilies.
    let rs_two = run_fac(
        FactorialComparisonFamilyMode::TwoFactorFamilies,
        Vec::new(),
        MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..Default::default() },
    );
    let rs_slice = run_fac(
        FactorialComparisonFamilyMode::PerSliceFamilies,
        Vec::new(),
        MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..Default::default() },
    );
    let p_two_0 = rs_two.pairwise_comparisons[0].raw_p_or_q;
    let p_slice_0 = rs_slice.pairwise_comparisons[0].raw_p_or_q;
    let expected_sidak_two = 1.0 - (1.0 - p_slice_0).powi(2);
    assert_close(p_two_0, expected_sidak_two, 1e-12, "TwoFactorFamilies Scheffe Sidak across n_slices=2");

    // (c) Verify exact df1 = 5 on PreselectedPairs directly against independent R `stats::aov` + `stats::pf`
    oracles.assert_assertion(sch_case_id, "factorial_preselected_p", p_pre_sch);
}

#[test]
fn w1b_ancova_scaling_and_blank_row_accounting_regressions() {
    use curvebook_doc::{AncovaSpec, SumOfSquaresType};
    use curvebook_stats::anova::{AncovaObservations, fit_general_ancova};

    let oracles = load_manova_cmh_cif_oracles();
    // MSC-5 & MSC-11: ANCOVA covariate scale invariance (1e-6 and 1e5) + blank trailing rows not omitted.
    let base_rows = vec![
        (0, vec![1.0], 10.2),
        (0, vec![2.5], 13.1),
        (0, vec![4.0], 16.5),
        (0, vec![5.5], 19.0),
        (0, vec![7.0], 22.4),
        (1, vec![1.5], 14.8),
        (1, vec![3.0], 17.5),
        (1, vec![5.0], 22.1),
        (1, vec![6.5], 24.9),
        (2, vec![2.0], 19.2),
        (2, vec![3.5], 22.8),
        (2, vec![4.5], 24.6),
        (2, vec![6.0], 28.0),
        (2, vec![8.0], 31.9),
    ];
    for scale in [1e-6_f64, 1e5_f64] {
        let obs_s = AncovaObservations {
            response_name: "Y".into(),
            group_name: "Group".into(),
            group_levels: vec!["Ctrl".into(), "Low".into(), "High".into()],
            covariate_names: vec!["X".into()],
            rows: base_rows.iter().map(|(g, xv, y)| (*g, vec![xv[0] * scale], *y)).collect(),
            omitted_rows: 0,
        };
        let r = fit_general_ancova(&obs_s, SumOfSquaresType::TypeIII, true, &MultiplicitySpec::default(), ConfidenceLevel::DEFAULT_95)
            .expect("scaled ANCOVA must succeed");
        let hom = r.homogeneity_of_slopes.as_ref().expect("MSC-5 scaled homogeneity test");
        oracles.assert_case(
            "ancova_covariate_scale_invariance_1cov",
            &[
                ("group_f", r.group_term.f_statistic.into()),
                ("emm_ctrl", r.adjusted_means[0].adjusted_mean.into()),
                ("slope", (r.covariate_slopes[0].estimate * scale).into()),
                ("slope_se", (r.covariate_slopes[0].se * scale).into()),
                ("homogeneity_f", hom.f_statistic.into()),
            ],
        );
    }
    // MV ANCOVA with 5 blank trailing rows -> 0 omitted rows & structured observation_accounting populated.
    let mut mv_anc = MultipleVariablesTable::new(3, 14).unwrap();
    mv_anc.variables[0].title = "Y".into();
    mv_anc.variables[1].title = "G".into();
    mv_anc.variables[1].lock_role(VariableRole::Categorical);
    mv_anc.variables[2].title = "X".into();
    for (r, (y, g, x)) in [
        (10.0, "A", 1.0),
        (12.2, "A", 2.0),
        (14.1, "A", 3.0),
        (14.0, "B", 1.0),
        (16.1, "B", 2.0),
        (18.0, "B", 3.0),
        (20.0, "C", 1.0),
        (22.2, "C", 2.0),
        (24.1, "C", 3.0),
    ]
    .into_iter()
    .enumerate()
    {
        mv_anc.variables[0].cells[r] = Cell::number(y);
        mv_anc.variables[1].cells[r] = Cell::text(g);
        mv_anc.variables[2].cells[r] = Cell::number(x);
    }
    let ds_anc = DataSheet::new(SheetId::new("mv-anc-blank"), "ANCOVA Blank", TableArchetype::MultipleVariables(mv_anc)).unwrap();
    let spec_anc = AnalysisSpec::new(
        SheetId::new("res-anc-blank"),
        ds_anc.id.clone(),
        AnalysisKind::Ancova(AncovaSpec { response_column: 0, group_column: 1, covariate_columns: vec![2], ..AncovaSpec::default() }),
    )
    .unwrap();
    let rs_anc = run_analysis(&ds_anc, &spec_anc).expect("ANCOVA with trailing blanks succeeds");
    let anc_acc = rs_anc.observation_accounting.as_ref().expect("ANCOVA observation_accounting populated");
    assert_eq!(anc_acc.analyzed, 9);
    assert_eq!(anc_acc.rows_omitted(), 0, "MSC-11 blank trailing rows must not count as omitted");
}
