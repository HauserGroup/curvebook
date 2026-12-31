//! REML mixed-effects, unstructured covariance, compound-symmetry, Satterthwaite & Kenward-Roger,
//! split-plot, nested, and repeated-measures ANOVA D1 oracle tests.

use crate::common::{
    build_3way_opt_grid, cell_num, col_sheet_opts, full_reml_loglik, grouped_from_opt_2x, lcg_next_norm, nested_table, run_kind, scalar,
    sum_contrast_one_way_matrix, tab_by_id,
};
use curvebook_doc::{
    AnalysisKind, Cell, ColumnDesignHint, ColumnTable, DataSheet, FactorialAnovaSpec, MixedModelDfMethod, MultiplicityMethod, MultiplicitySpec,
    NestedAnalysisSpec, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign, ResidualCovariance, ResultCell, TableArchetype,
};
use curvebook_stats_anova::{fit_ar1_rm_reml_with_df_method, fit_unstructured_rm_reml, nested_one_way_anova_with_df_method};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;
use std::sync::LazyLock;

static LEGACY_R452: LazyLock<CaseFile> = LazyLock::new(|| {
    CaseFile::from_json_str("crates/stats/tests/oracles/mixed_reml.json", include_str!("../../../stats/tests/oracles/mixed_reml.json"))
        .expect("valid mixed_reml.json")
});

static MIXED_REML_AND_ANOVA: LazyLock<CaseFile> = LazyLock::new(|| {
    CaseFile::from_json_str(
        "crates/stats/tests/oracles/mixed_reml_and_anova.json",
        include_str!("../../../stats/tests/oracles/mixed_reml_and_anova.json"),
    )
    .expect("valid mixed_reml_and_anova.json")
});

#[test]
fn r36_1a_one_way_rm_missing_cell_cs_and_un_kr_vs_satterthwaite() {
    // D1 Provenance: R 4.5.2 nlme::lme + nlme::gls + KR97/FC96 exact equations on 8 subjects x 4 conditions
    // with 4 missing cells (28 active observations retained, zero listwise deletion).
    let sheet = col_sheet_opts(
        "col-rm-miss",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[
            ("C1", &[Some(10.2), Some(12.5), Some(9.1), Some(14.8), Some(11.0), None, Some(13.1), Some(10.7)]),
            ("C2", &[Some(13.1), None, Some(12.5), Some(17.6), Some(15.3), Some(16.3), Some(16.5), Some(13.7)]),
            ("C3", &[Some(17.8), Some(20.4), None, Some(22.7), Some(19.3), Some(21.1), Some(19.9), Some(18.6)]),
            ("C4", &[Some(23.3), Some(23.4), Some(21.4), None, Some(23.0), Some(26.8), Some(25.1), Some(22.6)]),
        ],
    );
    let base = OneWayAnovaSpec {
        method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
        mixed_effects_reml: false,
        df_method: MixedModelDfMethod::KenwardRoger,
        residual_covariance: ResidualCovariance::CompoundSymmetry,
        compute_effect_sizes: true,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..OneWayAnovaSpec::default()
    };
    // Compound Symmetry: Kenward-Roger vs Satterthwaite
    let res_cs_kr = run_kind(&sheet, AnalysisKind::OneWayAnova(base.clone())).unwrap();
    let res_cs_sat =
        run_kind(&sheet, AnalysisKind::OneWayAnova(OneWayAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..base.clone() })).unwrap();

    // Check pairwise SE uses Phi_A under KenwardRoger vs Phi under Satterthwaite (C1 vs C2)
    let tab_kr = tab_by_id(&res_cs_kr, "multiple-comparisons");
    let tab_sat = tab_by_id(&res_cs_sat, "multiple-comparisons");
    assert!(cell_num(&tab_kr.rows[0][1]) > cell_num(&tab_sat.rows[0][1]));

    // Unstructured covariance REML: Kenward-Roger vs Satterthwaite
    let un_kr = OneWayAnovaSpec { residual_covariance: ResidualCovariance::Unstructured, mixed_effects_reml: true, ..base };
    let res_un_kr = run_kind(&sheet, AnalysisKind::OneWayAnova(un_kr.clone())).unwrap();
    let res_un_sat = run_kind(&sheet, AnalysisKind::OneWayAnova(OneWayAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..un_kr })).unwrap();

    LEGACY_R452.assert_case(
        "one_way_rm_missing_cell_cs_un_kr_sat",
        &[
            ("cs_full_log_lik", full_reml_loglik(&res_cs_kr, 24).into()),
            ("cs_sigma2_subject", scalar(&res_cs_kr, "REML sigma^2 (subject)").into()),
            ("cs_sigma2_residual", scalar(&res_cs_kr, "REML sigma^2 (residual)").into()),
            ("cs_kr_f", scalar(&res_cs_kr, "F (treatment)").into()),
            ("cs_kr_df2", scalar(&res_cs_kr, "Denominator df").into()),
            ("cs_kr_p", scalar(&res_cs_kr, "P value").into()),
            ("cs_sat_f", scalar(&res_cs_sat, "F (treatment)").into()),
            ("cs_sat_df2", scalar(&res_cs_sat, "Denominator df").into()),
            ("cs_sat_p", scalar(&res_cs_sat, "P value").into()),
            ("c1_c2_diff", cell_num(&tab_kr.rows[0][0]).into()),
            ("c1_c2_se_kr", cell_num(&tab_kr.rows[0][1]).into()),
            ("c1_c2_se_sat", cell_num(&tab_sat.rows[0][1]).into()),
            ("un_full_log_lik", full_reml_loglik(&res_un_kr, 24).into()),
            ("un_kr_f", scalar(&res_un_kr, "F (treatment)").into()),
            ("un_kr_df2", scalar(&res_un_kr, "Denominator df").into()),
            ("un_kr_p", scalar(&res_un_kr, "P value").into()),
            ("un_sat_f", scalar(&res_un_sat, "F (treatment)").into()),
            ("un_sat_df2", scalar(&res_un_sat, "Denominator df").into()),
            ("un_sat_p", scalar(&res_un_sat, "P value").into()),
        ],
    );
    assert_eq!(tab_by_id(&res_un_kr, "unstructured-reml-covariance").rows.len(), 4);
}
#[test]
fn r36_1b_one_way_rm_incomplete_blocks_without_complete_rows_and_dunnett_linear_trend() {
    // Balanced incomplete block design (0 complete rows, yet 3 obs per condition across 4 subjects = 9 obs).
    let mut tab = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 5).unwrap();
    let bibs: [[Option<f64>; 3]; 4] =
        [[Some(10.0), Some(14.0), None], [Some(11.2), None, Some(19.5)], [None, Some(15.1), Some(20.2)], [Some(9.8), Some(13.9), None]];
    for (r, row) in bibs.iter().enumerate() {
        for (c, val) in row.iter().enumerate() {
            if let Some(v) = val {
                tab.data_sets[c].cells[r][0] = Cell::number(*v);
            }
        }
    }
    tab.data_sets[0].cells[4][0] = Cell::text("bad");
    let sheet = DataSheet::new("bib", "Incomplete Block RM", TableArchetype::Column(tab)).unwrap();
    for mult in [MultiplicityMethod::Dunnett { control_column: 0 }, MultiplicityMethod::LinearTrend, MultiplicityMethod::Sidak] {
        let ow = OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            multiplicity: MultiplicitySpec {
                method: mult,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        };
        let res = run_kind(&sheet, AnalysisKind::OneWayAnova(ow)).unwrap();
        assert!(scalar(&res, "F (treatment)") > 50.0);
        assert!(res.checklist.iter().any(|c| c.assumption == "Mixed-effects REML (repeated measures)"));
        assert!(res.checklist.iter().any(|c| c.assumption == "Numeric input validation"));
    }
}
#[test]
fn r36_2a_two_way_rm_missing_cell_kr_vs_satterthwaite_oracle() {
    // D1 Provenance: R 4.5.2 multi-VC REML + KR97/FC96 equations on missing-cell 2x3 BothFactorsMatched.
    let grid: [[[Option<f64>; 3]; 2]; 5] = [
        [[Some(9.9659), Some(14.0083), Some(13.8722)], [Some(10.4537), Some(16.3022), None]],
        [[Some(8.8173), Some(11.3453), Some(13.1113)], [Some(12.6787), Some(17.4580), Some(20.5969)]],
        [[Some(12.3430), None, Some(16.2707)], [Some(15.2863), Some(18.8319), Some(22.0324)]],
        [[Some(11.4375), Some(12.0762), Some(14.6184)], [Some(13.9670), Some(16.1428), Some(19.4481)]],
        [[Some(8.0685), Some(11.0429), Some(12.0059)], [None, Some(15.3861), Some(17.7235)]],
    ];
    let sheet = grouped_from_opt_2x("g2-miss", "R", "C", &["R1", "R2"], &["C1", "C2", "C3"], &grid);
    let kr_spec = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
        df_method: MixedModelDfMethod::KenwardRoger,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..Default::default()
    };
    let res_kr = run_kind(&sheet, AnalysisKind::FactorialAnova(kr_spec.clone())).unwrap();
    let res_sat =
        run_kind(&sheet, AnalysisKind::FactorialAnova(FactorialAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..kr_spec })).unwrap();
    LEGACY_R452.assert_case(
        "two_way_rm_missing_cell_kr_sat",
        &[
            ("full_log_lik", full_reml_loglik(&res_kr, 21).into()),
            ("kr_r_f", scalar(&res_kr, "R: F").into()),
            ("kr_r_df", scalar(&res_kr, "R: Kenward-Roger df").into()),
            ("kr_c_f", scalar(&res_kr, "C: F").into()),
            ("kr_c_df", scalar(&res_kr, "C: Kenward-Roger df").into()),
            ("kr_rc_f", scalar(&res_kr, "R × C: F").into()),
            ("kr_rc_df", scalar(&res_kr, "R × C: Kenward-Roger df").into()),
            ("sat_r_f", scalar(&res_sat, "R: F").into()),
            ("sat_c_f", scalar(&res_sat, "C: F").into()),
            ("sat_rc_f", scalar(&res_sat, "R × C: F").into()),
            ("sat_rc_p", scalar(&res_sat, "R × C: P").into()),
        ],
    );
}
#[test]
fn r36_3a_three_way_rm_balanced_matches_aov_and_missing_cell_reml_oracles() {
    // 1. Balanced 2x2x3 BothFactorsMatched vs R `aov(y ~ A * B * C + Error(Sf / (A * B * C)))`.
    let bm_grid: [[[Option<f64>; 3]; 4]; 5] = [
        [
            [Some(16.9200), Some(18.3602), Some(23.6879)],
            [Some(11.3935), Some(12.9154), Some(14.6740)],
            [Some(21.1499), Some(24.9756), None],
            [Some(18.6939), Some(22.7535), Some(28.1073)],
        ],
        [
            [Some(15.6432), Some(18.4454), Some(25.1337)],
            [Some(10.6218), Some(11.8531), Some(16.8192)],
            [Some(18.9141), Some(25.4360), Some(32.0080)],
            [Some(18.3193), Some(23.0788), Some(28.5433)],
        ],
        [
            [Some(20.5139), Some(21.2541), Some(26.8844)],
            [Some(14.0286), None, Some(18.1492)],
            [Some(23.6995), Some(25.9707), Some(31.1525)],
            [Some(19.3956), Some(20.0019), Some(28.6880)],
        ],
        [
            [Some(12.9297), Some(14.8166), Some(16.6393)],
            [Some(9.8128), Some(11.3597), Some(12.2192)],
            [Some(20.4947), Some(24.8722), Some(28.4321)],
            [Some(16.6024), Some(23.0644), Some(26.9585)],
        ],
        [
            [Some(11.7466), Some(13.9697), Some(16.7769)],
            [Some(11.1308), Some(13.2638), Some(13.9137)],
            [Some(16.1815), Some(22.9875), Some(27.3009)],
            [None, Some(24.3865), Some(27.9729)],
        ],
    ];
    let mut bal_grid = bm_grid;
    (bal_grid[0][2][2], bal_grid[2][1][1], bal_grid[4][3][0]) = (Some(33.3716), Some(11.1727), Some(16.8932));
    let fac_bal = FactorialAnovaSpec {
        three_way: true,
        max_interaction_order: 3,
        repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
        df_method: MixedModelDfMethod::KenwardRoger,
        ..Default::default()
    };
    // Verify mixed-effects REML ran (not OLS!) and matches R aov(y ~ A*B*C + Error(S/(A*B*C))) F-ratios + df2.
    let res_bal = run_kind(&build_3way_opt_grid("g3-bal", &bal_grid), AnalysisKind::FactorialAnova(fac_bal.clone())).unwrap();
    assert!(res_bal.checklist.iter().any(|c| c.assumption == "Three-way repeated-measures mixed-effects REML"));
    LEGACY_R452.assert_case(
        "three_way_rm_balanced_aov_reml",
        &[
            ("a_f", scalar(&res_bal, "A: F").into()),
            ("b_f", scalar(&res_bal, "B: F").into()),
            ("c_f", scalar(&res_bal, "C: F").into()),
            ("ab_f", scalar(&res_bal, "A × B: F").into()),
            ("ac_f", scalar(&res_bal, "A × C: F").into()),
            ("bc_f", scalar(&res_bal, "B × C: F").into()),
            ("abc_f", scalar(&res_bal, "A × B × C: F").into()),
            ("a_kr_df", scalar(&res_bal, "A: Kenward-Roger df").into()),
            ("abc_kr_df", scalar(&res_bal, "A × B × C: Kenward-Roger df").into()),
        ],
    );

    // 2. Missing-cell 3-way BothFactorsMatched (KR vs Satterthwaite)
    let sheet_bm = build_3way_opt_grid("g3-bm", &bm_grid);
    let res_bm_kr = run_kind(&sheet_bm, AnalysisKind::FactorialAnova(fac_bal.clone())).unwrap();
    let res_bm_sat =
        run_kind(&sheet_bm, AnalysisKind::FactorialAnova(FactorialAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..fac_bal })).unwrap();
    LEGACY_R452.assert_case(
        "three_way_rm_bm_missing_kr_sat",
        &[
            ("full_log_lik", full_reml_loglik(&res_bm_kr, 45).into()),
            ("kr_a_f", scalar(&res_bm_kr, "A: F").into()),
            ("kr_abc_f", scalar(&res_bm_kr, "A × B × C: F").into()),
            ("kr_abc_df", scalar(&res_bm_kr, "A × B × C: Kenward-Roger df").into()),
            ("sat_a_f", scalar(&res_bm_sat, "A: F").into()),
            ("sat_abc_f", scalar(&res_bm_sat, "A × B × C: F").into()),
        ],
    );
    assert!(scalar(&res_bm_kr, "A × B × C: F") < scalar(&res_bm_sat, "A × B × C: F"));

    // 3. Missing-cell 3-way RowFactorMatched (nlme::lme 1-RI)
    let row_grid: [[[Option<f64>; 3]; 4]; 4] = [
        [
            [Some(23.0321), Some(26.1816), Some(28.8704)],
            [Some(17.9364), Some(21.5687), Some(22.9444)],
            [Some(29.0022), Some(34.4595), Some(39.6467)],
            [Some(15.8327), Some(21.2345), Some(27.0730)],
        ],
        [
            [Some(17.4298), Some(20.0810), Some(25.2134)],
            [Some(14.9865), Some(18.6131), None],
            [Some(28.3633), Some(31.2354), Some(35.8566)],
            [Some(15.4142), Some(19.9441), Some(26.0109)],
        ],
        [
            [Some(22.4867), Some(23.8358), Some(27.1156)],
            [Some(12.1584), Some(14.6118), Some(16.0175)],
            [Some(24.2345), Some(28.3376), Some(33.6210)],
            [Some(16.7254), Some(23.2862), Some(27.7153)],
        ],
        [
            [Some(23.3082), Some(26.5692), Some(28.8356)],
            [Some(16.1434), Some(17.9904), Some(20.1032)],
            [None, Some(29.6669), Some(33.7543)],
            [Some(12.2167), Some(17.0602), Some(22.7469)],
        ],
    ];
    let sheet_row3 = build_3way_opt_grid("g3-row", &row_grid);
    let fac_row3_kr = FactorialAnovaSpec {
        three_way: true,
        max_interaction_order: 3,
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        df_method: MixedModelDfMethod::KenwardRoger,
        ..Default::default()
    };
    let res_r3_kr = run_kind(&sheet_row3, AnalysisKind::FactorialAnova(fac_row3_kr.clone())).unwrap();
    let res_r3_sat =
        run_kind(&sheet_row3, AnalysisKind::FactorialAnova(FactorialAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..fac_row3_kr }))
            .unwrap();
    LEGACY_R452.assert_case(
        "three_way_rm_row_matched_missing_kr_sat",
        &[
            ("full_log_lik", full_reml_loglik(&res_r3_kr, 34).into()),
            ("sigma2_subject", scalar(&res_r3_kr, "REML sigma^2 (subject)").into()),
            ("sigma2_residual", scalar(&res_r3_kr, "REML sigma^2 (residual)").into()),
            ("kr_c_f", scalar(&res_r3_kr, "C: F").into()),
            ("kr_c_df", scalar(&res_r3_kr, "C: Kenward-Roger df").into()),
            ("kr_abc_f", scalar(&res_r3_kr, "A × B × C: F").into()),
            ("sat_c_f", scalar(&res_r3_sat, "C: F").into()),
            ("sat_abc_f", scalar(&res_r3_sat, "A × B × C: F").into()),
        ],
    );

    // 4. Missing-cell 3-way ColumnFactorMatched (C between, A & B within: 4-stratum REML)
    let col_grid: [[[Option<f64>; 3]; 4]; 4] = [
        [
            [Some(17.0093), Some(20.8985), Some(17.5348)],
            [Some(14.6233), Some(18.3574), Some(14.2037)],
            [Some(20.9341), Some(24.7166), Some(22.1836)],
            [Some(19.1894), None, Some(19.7769)],
        ],
        [
            [Some(21.2883), Some(22.3124), Some(24.3353)],
            [Some(18.9603), Some(19.3157), Some(21.3751)],
            [Some(23.2783), Some(25.8352), Some(30.9468)],
            [Some(20.5139), Some(24.5702), Some(29.2637)],
        ],
        [
            [Some(19.8226), Some(18.8383), Some(17.6145)],
            [Some(19.7749), Some(16.1727), None],
            [Some(24.8286), Some(23.8787), Some(21.2005)],
            [Some(24.4400), Some(20.7195), Some(20.4334)],
        ],
        [
            [Some(17.2483), Some(21.2226), Some(25.8465)],
            [Some(16.3552), Some(18.5399), Some(22.4818)],
            [Some(21.1269), Some(25.4615), Some(30.5300)],
            [Some(19.8088), Some(23.7585), Some(28.9179)],
        ],
    ];
    let sheet_col3 = build_3way_opt_grid("g3-col", &col_grid);
    let fac_col3_kr = FactorialAnovaSpec {
        three_way: true,
        max_interaction_order: 3,
        repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
        df_method: MixedModelDfMethod::KenwardRoger,
        ..Default::default()
    };
    let res_c3_kr = run_kind(&sheet_col3, AnalysisKind::FactorialAnova(fac_col3_kr.clone())).unwrap();
    let res_c3_sat = run_kind(
        &sheet_col3,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..fac_col3_kr.clone() }),
    )
    .unwrap();
    LEGACY_R452.assert_case(
        "three_way_rm_col_matched_missing_kr_sat",
        &[
            ("full_log_lik", full_reml_loglik(&res_c3_kr, 34).into()),
            ("kr_a_f", scalar(&res_c3_kr, "A: F").into()),
            ("kr_ab_df", scalar(&res_c3_kr, "A × B: Kenward-Roger df").into()),
            ("kr_abc_f", scalar(&res_c3_kr, "A × B × C: F").into()),
            ("sat_a_f", scalar(&res_c3_sat, "A: F").into()),
            ("sat_abc_f", scalar(&res_c3_sat, "A × B × C: F").into()),
        ],
    );
    assert!(res_c3_kr.pairwise_comparisons.is_empty());

    let res_c3_post = run_kind(
        &sheet_col3,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Bonferroni,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..fac_col3_kr
        }),
    )
    .unwrap();
    assert!(!res_c3_post.pairwise_comparisons.is_empty());
    assert_eq!(tab_by_id(&res_c3_post, "multiple-comparisons-factor-3").rows.len(), 3);
}
#[test]
fn r36_4a_nested_t_test_and_one_way_kr_vs_satterthwaite_oracles() {
    // 1. Unbalanced 2-group Nested t-test
    let nt2 = nested_table(&[
        ("G1", &[&[10.1, 10.5, 9.8], &[13.2, 13.6, 12.9, 13.4], &[8.6, 8.9], &[15.0, 15.3, 14.8, 15.1, 14.9]]),
        ("G2", &[&[17.2, 17.5, 16.9, 17.4], &[20.1, 20.4], &[16.0, 16.3, 15.8]]),
    ]);
    let kr_2 = nested_one_way_anova_with_df_method(&nt2, true, MixedModelDfMethod::KenwardRoger).unwrap();
    let sat_2 = nested_one_way_anova_with_df_method(&nt2, true, MixedModelDfMethod::Satterthwaite).unwrap();
    LEGACY_R452.assert_case(
        "nested_2group_unbalanced_kr_sat",
        &[
            ("variance_subclusters", kr_2.variance_subclusters.into()),
            ("variance_error", kr_2.variance_error.into()),
            ("f_kr", kr_2.f_among_groups.into()),
            ("f_sat", sat_2.f_among_groups.into()),
            ("p_kr", kr_2.p_among_groups.into()),
            ("p_sat", sat_2.p_among_groups.into()),
            ("nu_kr", kr_2.df2_groups_kenward_roger.into()),
            ("nu_sat", sat_2.df2_groups_satterthwaite.into()),
        ],
    );
    assert!(kr_2.f_among_groups < sat_2.f_among_groups);

    // Verify run_nested_analysis propagates df_method to F, P, Nested t, and Group denominator df
    let s_nt2 = DataSheet::new("nt2", "Nested t", TableArchetype::Nested(nt2)).unwrap();
    let res_n2_sat = run_kind(
        &s_nt2,
        AnalysisKind::NestedComparison(NestedAnalysisSpec {
            two_group_t_test: true,
            df_method: MixedModelDfMethod::Satterthwaite,
            multiplicity: MultiplicitySpec::default(),
            difference_direction: None,
        }),
    )
    .unwrap();
    assert_approx_eq(scalar(&res_n2_sat, "F (among groups)"), sat_2.f_among_groups, 1e-9, 1e-9, "run_nested_analysis Sat F");
    assert_approx_eq(scalar(&res_n2_sat, "Nested t"), sat_2.t_nested.unwrap(), 1e-9, 1e-9, "run_nested_analysis Sat t");

    // 2. Unbalanced 3-group Nested 1-way ANOVA
    let nt3 = nested_table(&[
        ("U1", &[&[10.1, 10.3, 9.8], &[14.2, 14.5, 13.9, 14.1], &[8.4, 8.6], &[19.1, 19.3, 18.8, 19.0, 19.2]]),
        ("U2", &[&[15.2, 15.5, 14.9, 15.1], &[18.1, 18.4, 17.9], &[12.3, 12.6, 12.1]]),
        ("U3", &[&[22.1, 22.4], &[26.2, 26.5, 25.9, 26.1], &[19.5, 19.8, 19.2], &[31.0, 31.3, 30.8], &[24.0, 24.2, 23.9, 24.1]]),
    ]);
    let kr_3 = nested_one_way_anova_with_df_method(&nt3, false, MixedModelDfMethod::KenwardRoger).unwrap();
    let sat_3 = nested_one_way_anova_with_df_method(&nt3, false, MixedModelDfMethod::Satterthwaite).unwrap();
    LEGACY_R452.assert_case(
        "nested_3group_unbalanced_kr_sat",
        &[
            ("variance_subclusters", kr_3.variance_subclusters.into()),
            ("variance_error", kr_3.variance_error.into()),
            ("f_kr", kr_3.f_among_groups.into()),
            ("f_sat", sat_3.f_among_groups.into()),
            ("nu_kr", kr_3.df2_groups_kenward_roger.into()),
            ("nu_sat", sat_3.df2_groups_satterthwaite.into()),
            ("p_kr", kr_3.p_among_groups.into()),
        ],
    );
}

#[test]
fn cb135_reml_full_and_constant_omitted_ll_consistent_with_aic() {
    // Unbalanced 1-way RM data (4 subjects x 3 timepoints, with missing cell) across CS, Unstructured, and AR(1).
    let sheet = col_sheet_opts(
        "cb135-1w",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[
            ("T1", &[Some(10.0), Some(11.2), Some(9.5), Some(12.1)]),
            ("T2", &[Some(12.4), None, Some(11.8), Some(14.3)]),
            ("T3", &[Some(15.1), Some(16.0), Some(14.4), Some(17.2)]),
        ],
    );
    let n_minus_p = 11.0_f64 - 3.0_f64;
    let ll_const_shift = 0.5 * n_minus_p * std::f64::consts::TAU.ln();

    for (cov, k_total) in [
        (ResidualCovariance::CompoundSymmetry, 5.0_f64), // p=3 + (sigma_s^2, sigma_e^2)
        (ResidualCovariance::Ar1, 5.0_f64),              // p=3 + (sigma^2, rho)
        (ResidualCovariance::Unstructured, 9.0_f64),     // p=3 + 3*4/2=6
    ] {
        let rs = run_kind(
            &sheet,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                mixed_effects_reml: true,
                residual_covariance: cov,
                ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
            }),
        )
        .unwrap();
        let ll_legacy = scalar(&rs, "REML log-likelihood");
        let ll_const = scalar(&rs, "REML log-likelihood (constant omitted)");
        let ll_full = scalar(&rs, "REML log-likelihood (full)");
        let aic = scalar(&rs, "REML AIC");
        assert_approx_eq(ll_legacy, ll_const, 1e-12, 1e-12, &format!("{cov:?} legacy == const omitted"));
        assert_approx_eq(ll_const - ll_full, ll_const_shift, 1e-10, 1e-10, &format!("{cov:?} constant offset"));
        assert_approx_eq(aic, -2.0 * ll_full + 2.0 * k_total, 1e-10, 1e-10, &format!("{cov:?} AIC uses full logLik"));

        if cov == ResidualCovariance::Ar1 {
            let tab = tab_by_id(&rs, "ar1-reml");
            let row_val = |key: &str| {
                let idx = tab.row_labels.iter().position(|r| r == key).unwrap();
                cell_num(&tab.rows[idx][1])
            };
            assert_approx_eq(row_val("REML log-likelihood (constant omitted)"), ll_const, 1e-12, 1e-12, "AR1 tab const");
            assert_approx_eq(row_val("REML log-likelihood (full)"), ll_full, 1e-12, 1e-12, "AR1 tab full");
            assert_approx_eq(row_val("AIC (REML)"), aic, 1e-12, 1e-12, "AR1 tab AIC");
        }
    }

    // 2-way unbalanced RM REML (missing cells -> multi-VC REML).
    let sheet_2w = grouped_from_opt_2x(
        "cb135-2w",
        "Row",
        "Col",
        &["R0", "R1"],
        &["C0", "C1", "C2"],
        &[
            [[Some(10.0), Some(12.0), Some(14.0)], [Some(13.0), Some(15.0), Some(18.0)]],
            [[Some(11.0), None, Some(15.0)], [Some(14.0), Some(16.0), Some(19.0)]],
            [[Some(9.5), Some(11.5), Some(13.5)], [Some(12.5), Some(14.5), None]],
            [[Some(10.5), Some(12.5), Some(14.5)], [Some(13.5), Some(15.5), Some(18.5)]],
        ],
    );
    let rs_2w = run_kind(
        &sheet_2w,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            mixed_effects_reml: true,
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let ll_2w_const = scalar(&rs_2w, "REML log-likelihood (constant omitted)");
    let ll_2w_full = scalar(&rs_2w, "REML log-likelihood (full)");
    let aic_2w = scalar(&rs_2w, "REML AIC");
    let n_minus_p_2w = 22.0_f64 - 6.0_f64;
    assert_approx_eq(ll_2w_const - ll_2w_full, 0.5 * n_minus_p_2w * std::f64::consts::TAU.ln(), 1e-10, 1e-10, "2W constant offset");
    let implied_2k = aic_2w + 2.0 * ll_2w_full;
    assert!(implied_2k > 0.0 && (implied_2k / 2.0 - (implied_2k / 2.0).round()).abs() < 1e-9, "2W AIC exact full LL identity: {implied_2k}");
}

#[test]
fn cb144_reml_rm_two_way_table_shows_num_den_df_and_exact_p() {
    let sheet = grouped_from_opt_2x(
        "cb144-2w",
        "Row",
        "Col",
        &["R0", "R1"],
        &["C0", "C1", "C2"],
        &[
            [[Some(10.2), Some(12.1), Some(14.5)], [Some(13.0), Some(15.3), Some(18.2)]],
            [[Some(11.1), None, Some(15.2)], [Some(14.2), Some(16.0), Some(19.1)]],
            [[Some(9.6), Some(11.4), Some(13.8)], [Some(12.4), Some(14.6), None]],
            [[Some(10.7), Some(12.6), Some(14.7)], [Some(13.7), Some(15.6), Some(18.7)]],
        ],
    );
    let rs = run_kind(
        &sheet,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            mixed_effects_reml: true,
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let tab = tab_by_id(&rs, "factorial-anova");
    assert_eq!(tab.column_headers, vec!["Num df", "Den df", "F", "P value"]);
    assert_eq!(tab.rows.len(), 3, "REML table has only fixed-effect Wald rows (no bogus Residual/Total rows)");
    for (idx, row) in tab.rows.iter().enumerate() {
        let label = &tab.row_labels[idx];
        assert!(!matches!(label.as_str(), "Residual" | "Total"), "unexpected classical row {label}");
        let num_df = cell_num(&row[0]);
        let den_df = cell_num(&row[1]);
        let f_stat = cell_num(&row[2]);
        let p_val = match row[3] {
            ResultCell::PValue { raw, .. } => raw,
            _ => panic!("expected PValue cell for {label}"),
        };
        assert!(den_df.is_finite() && den_df > 0.0);
        let expected_p = curvebook_math::dist::f_sf(f_stat, num_df, den_df).unwrap();
        assert_approx_eq(p_val, expected_p, 1e-12, 1e-12, &format!("{label} exact F(num_df, den_df) p"));
    }
    assert!(!rs.checklist.iter().any(|c| c.assumption == "Residual degrees of freedom"), "REML checklist must not report bogus residual DF");
}

#[test]
fn nested_one_way_anova_with_df_method_matches_nlme_lme_oracle() {
    let case = MIXED_REML_AND_ANOVA.case("gap_nested_one_way_anova_with_df_method_lme").unwrap();
    let raw_groups = case.input_value(&MIXED_REML_AND_ANOVA.file, "groups").unwrap().as_array().unwrap();
    let owned: Vec<(String, Vec<Vec<f64>>)> = raw_groups
        .iter()
        .enumerate()
        .map(|(gi, g)| {
            let subs = g
                .as_array()
                .unwrap()
                .iter()
                .map(|sub| sub.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect::<Vec<f64>>())
                .collect::<Vec<Vec<f64>>>();
            (format!("G{}", gi + 1), subs)
        })
        .collect();
    let sub_slices: Vec<(&str, Vec<&[f64]>)> = owned.iter().map(|(lbl, subs)| (lbl.as_str(), subs.iter().map(Vec::as_slice).collect())).collect();
    let table_spec: Vec<(&str, &[&[f64]])> = sub_slices.iter().map(|(lbl, subs)| (*lbl, subs.as_slice())).collect();
    let table = nested_table(&table_spec);

    let sat = nested_one_way_anova_with_df_method(&table, false, MixedModelDfMethod::Satterthwaite).unwrap();
    let kr = nested_one_way_anova_with_df_method(&table, false, MixedModelDfMethod::KenwardRoger).unwrap();

    MIXED_REML_AND_ANOVA.assert_case(
        "gap_nested_one_way_anova_with_df_method_lme",
        &[
            ("variance_subclusters", sat.variance_subclusters.into()),
            ("variance_error", sat.variance_error.into()),
            ("f_among_groups_satterthwaite", sat.f_among_groups.into()),
            ("p_among_groups_lme", sat.p_among_groups.into()),
            ("df2_lme", sat.df2_groups_satterthwaite.into()),
        ],
    );
    assert!(kr.f_among_groups.is_finite() && kr.f_among_groups <= sat.f_among_groups + 1e-9);
    assert!(kr.df2_groups_kenward_roger.is_finite() && kr.df2_groups_kenward_roger > 0.0);
}

#[test]
fn fit_ar1_rm_reml_balanced_and_missing_match_nlme_gls_oracles() {
    // 1. Balanced 10 subjects x 4 equally spaced timepoints
    let c_bal = MIXED_REML_AND_ANOVA.case("gap_fit_ar1_rm_reml_balanced_gls").unwrap();
    let rows = c_bal.input_f64_matrix(&MIXED_REML_AND_ANOVA.file, "rows").unwrap();
    let nt = rows[0].len();
    let mut c_ids = Vec::with_capacity(rows.len() * nt);
    let mut t_ids = Vec::with_capacity(rows.len() * nt);
    let mut y = Vec::with_capacity(rows.len() * nt);
    for (s, row) in rows.iter().enumerate() {
        for (t, &v) in row.iter().enumerate() {
            c_ids.push(s);
            t_ids.push(t);
            y.push(v);
        }
    }
    let labels: Vec<String> = (1..=nt).map(|k| format!("T{k}")).collect();
    let x = sum_contrast_one_way_matrix(&t_ids, nt);
    let fit_bal = fit_ar1_rm_reml_with_df_method(&x, &y, &c_ids, &t_ids, &labels, &[("Time", 1, nt - 1)], MixedModelDfMethod::Satterthwaite).unwrap();
    assert!(fit_bal.converged && !fit_bal.at_boundary);
    let ll_bal_full = fit_bal.reml_log_lik - 0.5 * ((y.len() - nt) as f64) * std::f64::consts::TAU.ln();
    MIXED_REML_AND_ANOVA.assert_case(
        "gap_fit_ar1_rm_reml_balanced_gls",
        &[
            ("rho", fit_bal.rho.into()),
            ("sigma2", fit_bal.sigma2.into()),
            ("reml_log_lik_full", ll_bal_full.into()),
            ("aic", fit_bal.aic.into()),
            ("bic", fit_bal.bic.into()),
            ("f_satterthwaite", fit_bal.fixed_terms[0].f_statistic.unwrap().into()),
            ("covariance_matrix", fit_bal.covariance_matrix.clone().into()),
            ("correlation_matrix", fit_bal.correlation_matrix.clone().into()),
        ],
    );

    // 2. Incomplete 10 subjects x 4 timepoints (5 missing cells)
    let c_mis = MIXED_REML_AND_ANOVA.case("gap_fit_ar1_rm_reml_missing_gls").unwrap();
    let grid = c_mis.input_value(&MIXED_REML_AND_ANOVA.file, "grid").unwrap().as_array().unwrap();
    let mut c_m = Vec::new();
    let mut t_m = Vec::new();
    let mut y_m = Vec::new();
    for (s, row) in grid.iter().enumerate() {
        for (t, cell) in row.as_array().unwrap().iter().enumerate() {
            if let Some(v) = cell.as_f64() {
                c_m.push(s);
                t_m.push(t);
                y_m.push(v);
            }
        }
    }
    let x_m = sum_contrast_one_way_matrix(&t_m, nt);
    let fit_mis = fit_ar1_rm_reml_with_df_method(&x_m, &y_m, &c_m, &t_m, &labels, &[("Time", 1, nt - 1)], MixedModelDfMethod::Satterthwaite).unwrap();
    assert!(fit_mis.converged && !fit_mis.at_boundary);
    let ll_mis_full = fit_mis.reml_log_lik - 0.5 * ((y_m.len() - nt) as f64) * std::f64::consts::TAU.ln();
    MIXED_REML_AND_ANOVA.assert_case(
        "gap_fit_ar1_rm_reml_missing_gls",
        &[
            ("rho", fit_mis.rho.into()),
            ("sigma2", fit_mis.sigma2.into()),
            ("reml_log_lik_full", ll_mis_full.into()),
            ("aic", fit_mis.aic.into()),
            ("bic", fit_mis.bic.into()),
            ("f_satterthwaite", fit_mis.fixed_terms[0].f_statistic.unwrap().into()),
        ],
    );
}

#[test]
fn unstructured_reml_ll_only_backtracking_preserves_scale_and_cluster_permutation_invariance() {
    // 24 subjects across 6 timepoints with anisotropic covariance and 6 distinct missingness patterns
    // exercising cached Cholesky solves in `unstructured_eval_ll_only` during EM + BFGS backtracking.
    let l_true: [[f64; 6]; 6] = [
        [0.6, 0.0, 0.0, 0.0, 0.0, 0.0],
        [0.4, 0.8, 0.0, 0.0, 0.0, 0.0],
        [-0.5, 0.5, 1.0, 0.0, 0.0, 0.0],
        [0.7, -0.4, 0.6, 1.3, 0.0, 0.0],
        [-0.6, 0.7, -0.5, 0.9, 1.5, 0.0],
        [0.5, -0.6, 0.8, -0.7, 1.0, 1.8],
    ];
    let mut st = 0x5EED_CAFE_1234_5678_u64;
    let mut c_ids = Vec::new();
    let mut t_ids = Vec::new();
    let mut y = Vec::new();
    for s in 0..24_usize {
        let z: [f64; 6] = std::array::from_fn(|_| lcg_next_norm(&mut st));
        for (t, l_row) in l_true.iter().enumerate() {
            // Introduce 6 distinct missingness patterns on subjects 1..=6.
            if (1..=6).contains(&s) && t == (s % 6) {
                continue;
            }
            let e_t: f64 = (0..=t).map(|k| l_row[k] * z[k]).sum();
            c_ids.push(s);
            t_ids.push(t);
            y.push(15.0 + 1.2 * (t as f64) + e_t);
        }
    }
    let labels: Vec<String> = (1..=6).map(|k| format!("T{k}")).collect();
    let x = sum_contrast_one_way_matrix(&t_ids, 6);
    let base = fit_unstructured_rm_reml(&x, &y, &c_ids, &t_ids, &labels, &[("Time", 1, 5)]).unwrap();
    assert!(base.converged && base.fallback_reason.is_none());

    // 1. Scale invariance: scaling outcomes by 10x scales Sigma by 100x and preserves F, p, KR df, and Corr.
    let scale = 10.0_f64;
    let y_scaled: Vec<f64> = y.iter().map(|&v| v * scale).collect();
    let scaled = fit_unstructured_rm_reml(&x, &y_scaled, &c_ids, &t_ids, &labels, &[("Time", 1, 5)]).unwrap();
    assert!(scaled.converged && scaled.fallback_reason.is_none());
    let n_minus_p = (y.len() - 6) as f64;
    assert_approx_eq(scaled.reml_log_lik, base.reml_log_lik - n_minus_p * scale.ln(), 1e-7, 1e-7, "scale logLik shift");
    assert_approx_eq(scaled.fixed_terms[0].f_statistic.unwrap(), base.fixed_terms[0].f_statistic.unwrap(), 1e-7, 1e-7, "scale F invariant");
    assert_approx_eq(scaled.kenward_roger_df[0], base.kenward_roger_df[0], 1e-7, 1e-7, "scale KR df invariant");
    for i in 0..6 {
        for j in 0..6 {
            assert_approx_eq(scaled.covariance_matrix[i][j], base.covariance_matrix[i][j] * scale * scale, 1e-6, 1e-6, "scale Sigma");
            assert_approx_eq(scaled.correlation_matrix[i][j], base.correlation_matrix[i][j], 1e-7, 1e-7, "scale Corr");
        }
    }

    // 2. Row/cluster permutation invariance: reversing observation order produces identical REML fit.
    let c_rev: Vec<usize> = c_ids.iter().rev().copied().collect();
    let t_rev: Vec<usize> = t_ids.iter().rev().copied().collect();
    let y_rev: Vec<f64> = y.iter().rev().copied().collect();
    let x_rev = sum_contrast_one_way_matrix(&t_rev, 6);
    let perm = fit_unstructured_rm_reml(&x_rev, &y_rev, &c_rev, &t_rev, &labels, &[("Time", 1, 5)]).unwrap();
    assert!(perm.converged && perm.fallback_reason.is_none());
    assert_approx_eq(perm.reml_log_lik, base.reml_log_lik, 1e-8, 1e-8, "permutation logLik invariant");
    assert_approx_eq(perm.fixed_terms[0].f_statistic.unwrap(), base.fixed_terms[0].f_statistic.unwrap(), 1e-8, 1e-8, "permutation F invariant");
    assert_approx_eq(perm.kenward_roger_df[0], base.kenward_roger_df[0], 1e-8, 1e-8, "permutation KR df invariant");
}

#[test]
fn ar1_equal_spacing_rejects_unequal_submicrosecond_timepoints() {
    use curvebook_stats_anova::{Ar1RemlSpec, fit_ar1_rm_reml_with_options};
    use curvebook_stats_core::error::StatsError;

    let mut c_ids = Vec::new();
    let mut t_ids = Vec::new();
    let mut y = Vec::new();
    for s in 0..8_usize {
        for t in 0..3_usize {
            c_ids.push(s);
            t_ids.push(t);
            y.push(10.0 + 1.5 * (t as f64) + 0.7 * (s as f64) + (((s * 3 + t) % 4) as f64) * 0.2);
        }
    }
    let x = sum_contrast_one_way_matrix(&t_ids, 3);
    let labels = vec![String::from("T0"), String::from("T1"), String::from("T2")];

    // Unequal sub-microsecond spacing [0.0, 1e-7, 5e-7] must be rejected.
    let err = fit_ar1_rm_reml_with_options(&Ar1RemlSpec {
        x: &x,
        y: &y,
        cluster_ids: &c_ids,
        timepoint_ids: &t_ids,
        timepoint_labels: &labels,
        timepoint_positions: Some(&[0.0, 1e-7, 5e-7]),
        terms: &[("Time", 1, 2)],
        df_method: MixedModelDfMethod::KenwardRoger,
        max_iters: 80,
    })
    .expect_err("unequal sub-microsecond spacing must fail");
    assert!(matches!(err, StatsError::InvalidParameter { name: "ar1_timepoint_spacing", .. }));

    // Equal sub-microsecond spacing [0.0, 1e-7, 2e-7] must succeed.
    let ok = fit_ar1_rm_reml_with_options(&Ar1RemlSpec {
        x: &x,
        y: &y,
        cluster_ids: &c_ids,
        timepoint_ids: &t_ids,
        timepoint_labels: &labels,
        timepoint_positions: Some(&[0.0, 1e-7, 2e-7]),
        terms: &[("Time", 1, 2)],
        df_method: MixedModelDfMethod::KenwardRoger,
        max_iters: 80,
    })
    .expect("equal sub-microsecond spacing must succeed");
    assert!(ok.converged);
}

#[test]
fn all_three_reml_solvers_preserve_scale_invariance_at_1e_pm_160() {
    use curvebook_math::linalg::DenseMatrix;
    use curvebook_stats_anova::{fit_multi_vc_reml, fit_random_intercept_reml};

    // 8 clusters x 3 timepoints with one missing observation (unbalanced mixed design).
    let mut c_ids = Vec::new();
    let mut t_ids = Vec::new();
    let mut y_base = Vec::new();
    let noise: [f64; 24] =
        [0.3, -0.4, 0.2, -0.5, 0.4, -0.1, 0.6, -0.3, 0.1, -0.2, 0.5, -0.4, 0.2, -0.6, 0.3, -0.1, 0.4, -0.2, 0.5, -0.3, 0.2, -0.4, 0.1, 0.3];
    for s in 0..8_usize {
        for t in 0..3_usize {
            if s == 7 && t == 2 {
                continue;
            }
            c_ids.push(s);
            t_ids.push(t);
            y_base.push(12.0 + 2.5 * (t as f64) + 1.8 * ((s as f64) - 3.5) + noise[s * 3 + t]);
        }
    }
    let n = y_base.len();
    let x = sum_contrast_one_way_matrix(&t_ids, 3);
    let labels = vec![String::from("T1"), String::from("T2"), String::from("T3")];

    // Build block-diagonal cluster G matrix for fit_multi_vc_reml.
    let mut g_data = vec![0.0_f64; n * n];
    for i in 0..n {
        for j in 0..n {
            if c_ids[i] == c_ids[j] {
                g_data[i * n + j] = 1.0;
            }
        }
    }
    let g_mat = DenseMatrix::from_row_major(n, n, g_data).unwrap();

    let ri_base = fit_random_intercept_reml(&x, &y_base, &c_ids, &[("Time", 1, 2)]).unwrap();
    let mv_base = fit_multi_vc_reml(&x, &y_base, &[("Subject", g_mat.clone(), 8)], &[("Time", 1, 2)]).unwrap();
    let un_base = fit_unstructured_rm_reml(&x, &y_base, &c_ids, &t_ids, &labels, &[("Time", 1, 2)]).unwrap();

    for &scale in &[1e-160_f64, 1e160_f64] {
        let y_s: Vec<f64> = y_base.iter().map(|&v| v * scale).collect();

        let ri_s = fit_random_intercept_reml(&x, &y_s, &c_ids, &[("Time", 1, 2)]).unwrap();
        assert_approx_eq(ri_s.icc, ri_base.icc, 1e-6, 1e-6, "RI ICC scale invariance");
        assert_approx_eq(ri_s.fixed_terms[0].f_statistic.unwrap(), ri_base.fixed_terms[0].f_statistic.unwrap(), 1e-6, 1e-6, "RI F scale invariance");
        assert_approx_eq(ri_s.kenward_roger_df[0], ri_base.kenward_roger_df[0], 1e-6, 1e-6, "RI KR df scale invariance");

        let mv_s = fit_multi_vc_reml(&x, &y_s, &[("Subject", g_mat.clone(), 8)], &[("Time", 1, 2)]).unwrap();
        assert_approx_eq(
            mv_s.fixed_terms[0].f_statistic.unwrap(),
            mv_base.fixed_terms[0].f_statistic.unwrap(),
            1e-6,
            1e-6,
            "Multi-VC F scale invariance",
        );
        assert_approx_eq(mv_s.kenward_roger_df[0], mv_base.kenward_roger_df[0], 1e-6, 1e-6, "Multi-VC KR df scale invariance");

        let un_s = fit_unstructured_rm_reml(&x, &y_s, &c_ids, &t_ids, &labels, &[("Time", 1, 2)]).unwrap();
        assert_approx_eq(
            un_s.fixed_terms[0].f_statistic.unwrap(),
            un_base.fixed_terms[0].f_statistic.unwrap(),
            1e-5,
            1e-5,
            "Unstructured F scale invariance",
        );
        assert_approx_eq(un_s.kenward_roger_df[0], un_base.kenward_roger_df[0], 1e-5, 1e-5, "Unstructured KR df scale invariance");
        for i in 0..3 {
            for j in 0..3 {
                assert_approx_eq(un_s.correlation_matrix[i][j], un_base.correlation_matrix[i][j], 1e-5, 1e-5, "Unstructured Corr scale invariance");
            }
        }
    }
}

#[test]
fn rm_one_way_reml_small_sample_checklist_counts_all_fitted_subjects() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, OneWayAnovaSpec, OneWayMethod, TableArchetype};
    use curvebook_stats_core::assumptions::SMALL_SAMPLE_NOTE_TITLE;

    let build_all_incomplete = |n_subjects: usize| {
        let mut ct = ColumnTable::new(ColumnDesignHint::default(), 3, n_subjects).unwrap();
        for (idx, lbl) in ["T0", "T1", "T2"].iter().enumerate() {
            ct.data_sets[idx].title = (*lbl).to_owned();
        }
        for (c, ds) in ct.data_sets.iter_mut().enumerate() {
            for (s, row) in ds.cells.iter_mut().enumerate() {
                if c != s % 3 {
                    row[0] = Cell::number(10.0 + (s as f64) * 1.1 + (c as f64) * 3.0 + ((s * c) as f64) * 0.2);
                }
            }
        }
        DataSheet::new("rm-reml-incomplete", "RM REML Incomplete", TableArchetype::Column(ct)).unwrap()
    };

    let spec = OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false });

    // 6 subjects, every subject missing 1 timepoint (scan.blocks.len() == 0, n_subjects == 6) -> NO small-sample warning.
    let rs6 = run_kind(&build_all_incomplete(6), AnalysisKind::OneWayAnova(spec.clone())).unwrap();
    assert!(
        rs6.checklist.iter().all(|c| c.assumption != SMALL_SAMPLE_NOTE_TITLE),
        "6 fitted REML subjects must not emit small-sample warning: {:?}",
        rs6.checklist
    );

    // 4 subjects, every subject missing 1 timepoint (scan.blocks.len() == 0, n_subjects == 4) -> warns 4 subjects, NOT 0 / omitted.
    let rs4 = run_kind(&build_all_incomplete(4), AnalysisKind::OneWayAnova(spec)).unwrap();
    let note4 = rs4.checklist.iter().find(|c| c.assumption == SMALL_SAMPLE_NOTE_TITLE).expect("4 subjects should emit small sample note");
    let metric4 = note4.diagnostic_metric.as_deref().unwrap_or("");
    assert_eq!(metric4, "min n = 4 (subjects)", "expected 4 subjects in metric, got {metric4}");
}

#[test]
fn ar1_and_random_intercept_reml_preserve_kr_and_satterthwaite_at_extreme_scales() {
    use curvebook_doc::MixedModelDfMethod;
    use curvebook_math::linalg::DenseMatrix;
    use curvebook_stats_anova::{fit_ar1_rm_reml_with_df_method, fit_random_intercept_reml_with_df_method};

    let mut x_data = Vec::new();
    let mut y_base = Vec::new();
    let mut c_ids = Vec::new();
    let mut t_ids = Vec::new();
    for subj in 0..8_usize {
        let re = (subj as f64 - 3.5) * 2.2;
        for tp in 0..3_usize {
            let x1 = if tp == 1 { 1.0 } else { 0.0 };
            let x2 = if tp == 2 { 1.0 } else { 0.0 };
            let eps = (((subj * 11 + tp * 7) % 9) as f64 - 4.0) * 0.25;
            x_data.extend_from_slice(&[1.0, x1, x2]);
            y_base.push(15.0 + re + 1.8 * x1 + 4.1 * x2 + eps);
            c_ids.push(subj);
            t_ids.push(tp);
        }
    }
    let n = y_base.len();
    let x = DenseMatrix::from_row_major(n, 3, x_data).unwrap();
    let labels = vec!["0".to_owned(), "1".to_owned(), "2".to_owned()];

    for df_method in [MixedModelDfMethod::KenwardRoger, MixedModelDfMethod::Satterthwaite] {
        let ar1_base = fit_ar1_rm_reml_with_df_method(&x, &y_base, &c_ids, &t_ids, &labels, &[("Time", 1, 2)], df_method).unwrap();
        let ri_base = fit_random_intercept_reml_with_df_method(&x, &y_base, &c_ids, &[("Time", 1, 2)], df_method).unwrap();

        for &scale in &[1e-16_f64, 1e-100_f64, 1e100_f64] {
            let y_s: Vec<f64> = y_base.iter().map(|&v| v * scale).collect();
            let ar1_s = fit_ar1_rm_reml_with_df_method(&x, &y_s, &c_ids, &t_ids, &labels, &[("Time", 1, 2)], df_method).unwrap();
            assert_approx_eq(ar1_s.rho, ar1_base.rho, 1e-6, 1e-6, "AR1 rho scale invariance");
            assert_approx_eq(
                ar1_s.fixed_terms[0].f_statistic.unwrap(),
                ar1_base.fixed_terms[0].f_statistic.unwrap(),
                1e-6,
                1e-6,
                "AR1 F scale invariance",
            );
            assert_approx_eq(ar1_s.kenward_roger_df[0], ar1_base.kenward_roger_df[0], 1e-6, 1e-6, "AR1 KR df scale invariance");
            assert_approx_eq(ar1_s.satterthwaite_df[0], ar1_base.satterthwaite_df[0], 1e-6, 1e-6, "AR1 Sat df scale invariance");

            let ri_s = fit_random_intercept_reml_with_df_method(&x, &y_s, &c_ids, &[("Time", 1, 2)], df_method).unwrap();
            assert_approx_eq(ri_s.icc, ri_base.icc, 1e-8, 1e-8, "RI ICC scale invariance");
            assert_approx_eq(
                ri_s.fixed_terms[0].f_statistic.unwrap(),
                ri_base.fixed_terms[0].f_statistic.unwrap(),
                1e-8,
                1e-8,
                "RI F scale invariance",
            );
            assert_approx_eq(ri_s.kenward_roger_df[0], ri_base.kenward_roger_df[0], 1e-8, 1e-8, "RI KR df scale invariance");
            assert_approx_eq(ri_s.satterthwaite_df[0], ri_base.satterthwaite_df[0], 1e-8, 1e-8, "RI Sat df scale invariance");
        }
    }
}

#[test]
fn ar1_covariance_rejects_multiple_within_subject_factors() {
    use curvebook_doc::{FactorialAnovaSpec, GroupedTable, RepeatedMeasuresDesign, ResidualCovariance, SubcolumnMode, ThreeWayColumnGrouping};
    use curvebook_stats_core::error::StatsError;

    let mut g2 = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 3).unwrap();
    for (c, ds) in g2.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) + (c as f64) * 2.0 + (s as f64) * 0.5);
            }
        }
    }
    let sh2 = DataSheet::new("ar1-2w-both", "AR1 2-way Both", TableArchetype::Grouped(g2)).unwrap();
    let err2 = run_kind(
        &sh2,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            residual_covariance: ResidualCovariance::Ar1,
            ..FactorialAnovaSpec::default()
        }),
    )
    .expect_err("AR(1) must reject BothFactorsMatched 2-way RM");
    assert!(matches!(err2, StatsError::IncompatibleAnalysisSpec { .. }), "got {err2:?}");

    let mut g3 = GroupedTable::new(SubcolumnMode::RawReplicates(4), 4, 3).unwrap();
    g3.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: String::from("Drug"),
        factor_1_levels: [String::from("A"), String::from("B")],
        factor_2_name: String::from("Dose"),
        factor_2_levels: [String::from("Low"), String::from("High")],
    });
    for (c, ds) in g3.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) + (c as f64) + (s as f64) * 0.5);
            }
        }
    }
    let sh3 = DataSheet::new("ar1-3w-two", "AR1 3-way Two RM", TableArchetype::Grouped(g3)).unwrap();
    let err3 = run_kind(
        &sh3,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            three_way_rm_factors: Some([false, true, true]),
            residual_covariance: ResidualCovariance::Ar1,
            ..FactorialAnovaSpec::default()
        }),
    )
    .expect_err("AR(1) must reject 3-way RM with >1 within-subject factor");
    assert!(matches!(err3, StatsError::IncompatibleAnalysisSpec { .. }), "got {err3:?}");
}

#[test]
fn rm_reml_unequal_group_sizes_reports_unbalanced_checklist() {
    use curvebook_doc::{FactorialAnovaSpec, GroupedTable, RepeatedMeasuresDesign, ResidualCovariance, SubcolumnMode};

    // Group A has 3 complete subjects, Group B has 5 complete subjects (unequal group sizes, no within-subject missingness).
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(5), 2, 3).unwrap();
    g.data_sets[0].title = String::from("GroupA");
    g.data_sets[1].title = String::from("GroupB");
    for (r, row) in g.data_sets[0].cells.iter_mut().enumerate() {
        for (s, cell) in row.iter_mut().enumerate().take(3) {
            *cell = Cell::number(10.0 + (r as f64) * 1.5 + (s as f64) * 0.6);
        }
    }
    for (r, row) in g.data_sets[1].cells.iter_mut().enumerate() {
        for (s, cell) in row.iter_mut().enumerate() {
            *cell = Cell::number(14.0 + (r as f64) * 1.8 + (s as f64) * 0.5);
        }
    }
    let sh = DataSheet::new("rm-unbal-grp", "RM Unbalanced Groups", TableArchetype::Grouped(g)).unwrap();
    let rs = run_kind(
        &sh,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            residual_covariance: ResidualCovariance::CompoundSymmetry,
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let cl = rs.checklist.iter().find(|c| c.assumption == "Cell balance & sums of squares").expect("Cell balance checklist item");
    assert!(
        !cl.explanation.contains("Balanced cell sizes"),
        "unequal group sizes (3 vs 5 subjects) must not be labeled balanced: {}",
        cl.explanation
    );
}
