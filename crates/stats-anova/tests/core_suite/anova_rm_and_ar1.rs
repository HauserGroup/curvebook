//! One-way, two-way, three-way, factorial, nested, repeated-measures ANOVA,
//! sphericity, effect-size, and boundary regression tests.

use crate::common::{assert_close, build_grouped_grid, cell_num, cell_p, col_sheet, grouped_sheet, grouped_sheet_fill, run_kind, scalar, tab_by_id};
use curvebook_doc::{
    AnalysisKind, Cell, ChecklistStatus, ColumnDesignHint, ColumnTable, DataSheet, FactorialAnovaSpec, GroupedTable, MixedModelDfMethod,
    MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign, ResidualCovariance, ResultCell, ResultTabKind,
    SubcolumnMode, SumOfSquaresType, TableArchetype, ThreeWayColumnGrouping,
};
use curvebook_math::dist::max_studentized_range_sf;
use curvebook_math::linalg::DenseMatrix;
use curvebook_stats_core::StatsError;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;
use std::sync::LazyLock;

static MIXED_REML_AND_ANOVA: LazyLock<CaseFile> = LazyLock::new(|| {
    CaseFile::from_json_str(
        "crates/stats/tests/oracles/mixed_reml_and_anova.json",
        include_str!("../../../stats/tests/oracles/mixed_reml_and_anova.json"),
    )
    .expect("valid mixed_reml_and_anova.json")
});

#[test]
fn w1b_three_way_rm_posthoc_strata_factorial_multiplicity_remapping_and_duncan_oracles() {
    use curvebook_doc::{FactorialComparisonFamilyMode, ThreeWayColumnGrouping};

    // 1. MSC-4: 3-way classical RM ANOVA post-hocs use exact per-term error strata (MS_{S(B)},
    //    MS_{S×W}, Satterthwaite pooling) rather than global pooled residual.
    //    Cross-validated against `mixed_reml_and_anova.R` §5 (`aov` + `t.test`, rm_flags = [false, true, true]).
    let y_vals: [f64; 60] = [
        30.496355818542,
        31.690929742683,
        31.592737988023,
        25.674445889797,
        26.018172288894,
        26.400383539116,
        41.251550137182,
        42.034225430586,
        44.074319750469,
        40.000007674244,
        41.322723551244,
        41.431783749573,
        51.681223384082,
        54.650630899637,
        56.416773255778,
        55.472058450180,
        56.490484992062,
        58.739870809581,
        61.461654534428,
        64.162612333517,
        68.131154136351,
        67.735043662063,
        70.848935824662,
        72.666296923008,
        65.121511998809,
        69.979366786385,
        74.799894134184,
        76.123439709787,
        78.812445442351,
        82.745597888911,
        39.394162585657,
        40.531223384082,
        40.450630899637,
        35.816773255778,
        36.272058450180,
        36.740484992062,
        50.102246988233,
        50.961654534428,
        53.112612333517,
        50.331154136351,
        51.685043662063,
        51.748935824662,
        56.703539782059,
        59.771511998809,
        61.579366786385,
        61.799894134184,
        62.723439709787,
        64.862445442351,
        64.622896904013,
        67.299854334537,
        71.179848711262,
        71.872288991410,
        74.904246410622,
        76.707722457839,
        69.185459890809,
        73.931909836235,
        78.663352087075,
        81.162030424003,
        83.902082227085,
        87.938186288776,
    ];
    let mut gt3 = GroupedTable::new(SubcolumnMode::RawReplicates(5), 4, 3).unwrap();
    gt3.row_factor_title = "C".into();
    gt3.row_titles = vec!["C1".into(), "C2".into(), "C3".into()];
    gt3.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: "A".into(),
        factor_1_levels: ["A1".into(), "A2".into()],
        factor_2_name: "B".into(),
        factor_2_levels: ["B1".into(), "B2".into()],
    });
    let mut idx = 0;
    for a in 0..2 {
        for s in 0..5 {
            for b in 0..2 {
                for row in &mut gt3.data_sets[a * 2 + b].cells {
                    row[s] = Cell::number(y_vals[idx]);
                    idx += 1;
                }
            }
        }
    }
    let sh3 = DataSheet::new("rm3-msc4", "RM3 MSC4", TableArchetype::Grouped(gt3)).unwrap();
    let r_rm3_std = run_kind(
        &sh3,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            three_way_rm_factors: Some([false, true, true]),
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();
    let ta = tab_by_id(&r_rm3_std, "multiple-comparisons-factor-a");
    let tb = tab_by_id(&r_rm3_std, "multiple-comparisons-factor-b");
    let tc = tab_by_id(&r_rm3_std, "multiple-comparisons-factor-3");

    // Simple cell pairs via PreselectedPairs (0 = A1:B1:C1, 1 = A1:B1:C2, 6 = A2:B1:C1): Satterthwaite pooling
    let r_rm3_cells = run_kind(
        &sh3,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            three_way_rm_factors: Some([false, true, true]),
            comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
            preselected_pairs: vec![(0, 6), (0, 1)],
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();
    let tpre = tab_by_id(&r_rm3_cells, "multiple-comparisons-preselected");

    // Unequal-variance Games-Howell on 3-way RM uses exact Welch / paired subject-score variances!
    let r_rm3_gh = run_kind(
        &sh3,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            three_way_rm_factors: Some([false, true, true]),
            comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
            preselected_pairs: vec![(0, 6), (0, 1)],
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::GamesHowell, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();
    let tgh = tab_by_id(&r_rm3_gh, "multiple-comparisons-preselected");
    MIXED_REML_AND_ANOVA.assert_case(
        "three_way_rm_posthoc_strata_aov_and_ttest",
        &[
            ("marg_a_diff", cell_num(&ta.rows[0][0]).into()),
            ("marg_a_se", cell_num(&ta.rows[0][1]).into()),
            ("marg_a_df", cell_num(&ta.rows[0][3]).into()),
            ("marg_a_p", cell_p(&ta.rows[0][4]).into()),
            ("marg_b_diff", cell_num(&tb.rows[0][0]).into()),
            ("marg_b_se", cell_num(&tb.rows[0][1]).into()),
            ("marg_b_df", cell_num(&tb.rows[0][3]).into()),
            ("marg_b_p", cell_p(&tb.rows[0][4]).into()),
            ("marg_c12_diff", cell_num(&tc.rows[0][0]).into()),
            ("marg_c12_se", cell_num(&tc.rows[0][1]).into()),
            ("marg_c12_df", cell_num(&tc.rows[0][3]).into()),
            ("marg_c12_p", cell_p(&tc.rows[0][4]).into()),
            ("cell_a1b1c1_a2b1c1_diff", cell_num(&tpre.rows[0][0]).into()),
            ("cell_a1b1c1_a2b1c1_se", cell_num(&tpre.rows[0][1]).into()),
            ("cell_a1b1c1_a2b1c1_df", cell_num(&tpre.rows[0][3]).into()),
            ("cell_a1b1c1_a1b1c2_diff", cell_num(&tpre.rows[1][0]).into()),
            ("cell_a1b1c1_a1b1c2_se", cell_num(&tpre.rows[1][1]).into()),
            ("cell_a1b1c1_a1b1c2_df", cell_num(&tpre.rows[1][3]).into()),
            ("gh_welch_cell_a_se", cell_num(&tgh.rows[0][1]).into()),
            ("gh_welch_cell_a_df", cell_num(&tgh.rows[0][3]).into()),
            ("gh_paired_cell_c_se", cell_num(&tgh.rows[1][1]).into()),
            ("gh_paired_cell_c_df", cell_num(&tgh.rows[1][3]).into()),
        ],
    );

    // 2. MSC-6 & N6-2: No silent Sidak fallback for Duncan/NewmanKeuls/Dunnett, exact swap_direction signs,
    //    and 2-level simple-effects Duncan uses span c=2 (NOT span=m_rem).
    //    Use moderate effect sizes with non-trivial noise so adjusted P values lie in (0.005, 0.5) where
    //    Duncan, Newman-Keuls, and Sidak separate sharply.
    let sh33 = grouped_sheet_fill("msc6_3x3", 3, 3, 4, |c, r, s| {
        Some(10.0 + 0.65 * (r as f64) + 0.55 * (c as f64) + 0.25 * ((r * c) as f64) + [-1.1, -0.35, 0.4, 1.05][s])
    });
    for mode in [
        FactorialComparisonFamilyMode::PerSliceFamilies,
        FactorialComparisonFamilyMode::TwoFactorFamilies,
        FactorialComparisonFamilyMode::SingleGrandFamily,
    ] {
        for method in [MultiplicityMethod::Duncan, MultiplicityMethod::NewmanKeuls] {
            let r_d = run_kind(
                &sh33,
                AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                    comparison_family_mode: mode,
                    multiplicity: MultiplicitySpec { method, ..Default::default() },
                    ..Default::default()
                }),
            )
            .unwrap();
            let r_s = run_kind(
                &sh33,
                AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                    comparison_family_mode: mode,
                    multiplicity: MultiplicitySpec { method: MultiplicityMethod::Sidak, ..Default::default() },
                    ..Default::default()
                }),
            )
            .unwrap();
            assert!(!r_d.pairwise_comparisons.is_empty());
            // Verify it actually ran Studentized-range Duncan/SNK (not silently downgraded to Sidak).
            let differs_from_sidak =
                r_d.pairwise_comparisons.iter().zip(r_s.pairwise_comparisons.iter()).any(|(a, b)| (a.raw_p_or_q - b.raw_p_or_q).abs() > 1e-4);
            assert!(differs_from_sidak, "{method:?} on {mode:?} must not silently fall back to Sidak");
            // Swap direction preserves non-negative q statistic while negating mean_diff.
            let r_sw = run_kind(
                &sh33,
                AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                    comparison_family_mode: mode,
                    swap_direction: true,
                    multiplicity: MultiplicitySpec { method, ..Default::default() },
                    ..Default::default()
                }),
            )
            .unwrap();
            for (orig, sw) in r_d.pairwise_comparisons.iter().zip(r_sw.pairwise_comparisons.iter()) {
                assert_close(sw.estimate_diff.unwrap(), -orig.estimate_diff.unwrap(), 1e-12, "swap_direction diff");
            }
            for tab in r_sw.tabs.iter().filter(|t| t.kind == curvebook_doc::ResultTabKind::MultipleComparisons) {
                for row in &tab.rows {
                    assert!(cell_num(&row[2]) >= 0.0, "unsigned Studentized range q must remain >= 0 under swap_direction");
                }
            }
        }
    }
    // Arbitrary subset modes (CellsDifferingByOneFactor, PreselectedPairs) reject Duncan/NewmanKeuls/Dunnett cleanly.
    for bad_m in [MultiplicityMethod::Duncan, MultiplicityMethod::NewmanKeuls, MultiplicityMethod::Dunnett { control_column: 0 }] {
        assert!(matches!(
            run_kind(
                &sh33,
                AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                    comparison_family_mode: FactorialComparisonFamilyMode::CellsDifferingByOneFactor,
                    multiplicity: MultiplicitySpec { method: bad_m, ..Default::default() },
                    ..Default::default()
                })
            ),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
        assert!(matches!(
            run_kind(
                &sh33,
                AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                    comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
                    preselected_pairs: vec![(0, 1)],
                    multiplicity: MultiplicitySpec { method: bad_m, ..Default::default() },
                    ..Default::default()
                })
            ),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
    }

    // N6-2: 2-level simple-effects Duncan across 3 slices (2x3 grid, varying 2-level row factor across 3 col slices)
    let sh_2x3 = grouped_sheet_fill("n62_2x3", 3, 2, 4, |c, r, s| Some(10.0 + (r as f64) * (1.2 + 0.8 * (c as f64)) + [-0.4, -0.1, 0.2, 0.3][s]));
    let r_n62 = run_kind(
        &sh_2x3,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Duncan, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();
    let t_s = tab_by_id(&r_n62, "multiple-comparisons-simple-a-within-b");
    assert_eq!(t_s.rows.len(), 3);
    // For 2-level slices with m_rem remaining slices, step-down uses c=2 (not c=m_rem):
    // largest q uses max_studentized_range_sf(q_max, 3, 2, df=18) directly (span 2 => protection exp=1).
    let (q_max, df_max, p_min_adj) =
        t_s.rows.iter().map(|row| (cell_num(&row[2]), cell_num(&row[3]), cell_p(&row[5]))).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    let want_n62 = max_studentized_range_sf(q_max, 3, 2, df_max).unwrap();
    assert_approx_eq(p_min_adj, want_n62, 1e-12, 1e-10, "N6-2 2-level simple-effects Duncan uses r=3, c=2");

    // 3. MSC-7 & W2-3: Compaction remapping for control_factor=None, selected_pairs, 3-way active_rows, and PreselectedPairs.
    let mut gt_blank = GroupedTable::new(SubcolumnMode::RawReplicates(3), 3, 3).unwrap();
    gt_blank.row_titles = vec!["BlankR0".into(), "R1".into(), "R2".into()];
    for (c, ds) in gt_blank.data_sets.iter_mut().enumerate() {
        ds.title = format!("C{c}");
        for (r, row) in ds.cells.iter_mut().enumerate().skip(1) {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(5.0 + 3.0 * (r as f64) + 2.0 * (c as f64) + (s as f64) * 0.2);
            }
        }
    }
    let sh_blank = DataSheet::new("msc7-blank", "BlankR0", TableArchetype::Grouped(gt_blank)).unwrap();
    // control_factor: None + control_column: 2 targets active row "R2" (original index 2 -> compacted pos 1), NOT column "C2"!
    let r_dun_none = run_kind(
        &sh_blank,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            control_factor: None,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 2 }, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(r_dun_none.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a"));
    assert_eq!(r_dun_none.pairwise_comparisons[0].label_b, "R2");
    // PreselectedPairs (3 = R1:C0, 8 = R2:C2) remaps across dropped BlankR0!
    let r_pre_remap = run_kind(
        &sh_blank,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
            preselected_pairs: vec![(3, 8)],
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();
    let t_pr = tab_by_id(&r_pre_remap, "multiple-comparisons-preselected");
    assert_eq!(t_pr.row_labels, vec!["R1:C0 vs. R2:C2"]);
    // PreselectedPairs referencing dropped BlankR0 (flat 0) names the row without data.
    assert!(matches!(
        run_kind(
            &sh_blank,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
                preselected_pairs: vec![(0, 8)],
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..Default::default() },
                ..Default::default()
            })
        ),
        Err(StatsError::ReferenceLevelWithoutData { level }) if level == "BlankR0"
    ));
}
#[test]
fn pillar2_factorial_anova_multiplicity_wiring() {
    let sheet = grouped_sheet(
        "g-1",
        SubcolumnMode::RawReplicates(3),
        &["Low", "High"],
        &[
            ("Placebo", &[&[10.0, 11.0, 12.0], &[12.0, 13.0, 14.0]]),
            ("DrugA", &[&[20.0, 21.0, 22.0], &[35.0, 36.0, 37.0]]),
            ("DrugB", &[&[30.0, 31.0, 32.0], &[45.0, 46.0, 47.0]]),
        ],
    );
    let res = run_kind(
        &sheet,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::TukeyHsd,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ss_type: SumOfSquaresType::TypeIII,
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(res.pairwise_comparisons.len(), 13);
    for id in [
        "multiple-comparisons-factor-a",
        "multiple-comparisons-factor-b",
        "multiple-comparisons-simple-a-within-b",
        "multiple-comparisons-simple-b-within-a",
    ] {
        assert_eq!(tab_by_id(&res, id).kind, ResultTabKind::MultipleComparisons);
    }

    let res_none = run_kind(&sheet, AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).unwrap();
    assert!(res_none.pairwise_comparisons.is_empty() && !res_none.tabs.iter().any(|t| t.kind == ResultTabKind::MultipleComparisons));
}

fn cb002_gap_grouped_sheet(row_labels: [&str; 4]) -> DataSheet {
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 4).unwrap();
    g.row_factor_title = String::from("Time");
    g.column_factor_title = String::from("Group");
    g.row_titles = row_labels.iter().map(|&s| String::from(s)).collect();
    g.data_sets[0].title = String::from("Ctrl");
    g.data_sets[1].title = String::from("Treat");
    let ctrl_vals = [
        [10.0, 11.2, 9.8, 10.6],
        [11.4, 12.6, 11.0, 12.1],
        [0.0; 4], // row 2 left completely blank
        [14.0, 15.1, 13.7, 14.8],
    ];
    let treat_vals = [
        [10.5, 9.9, 11.1, 10.2],
        [12.8, 12.1, 13.5, 12.6],
        [0.0; 4], // row 2 left completely blank
        [17.2, 16.4, 18.0, 17.0],
    ];
    for r in [0_usize, 1, 3] {
        for s in 0..4 {
            g.data_sets[0].cells[r][s] = Cell::number(ctrl_vals[r][s]);
            g.data_sets[1].cells[r][s] = Cell::number(treat_vals[r][s]);
        }
    }
    DataSheet::new("cb002-grp", "CB-002 Grouped AR1", TableArchetype::Grouped(g)).unwrap()
}

#[test]
fn cb002_grouped_ar1_preserves_declared_grid_across_blank_timepoints() {
    use curvebook_doc::{MixedModelDfMethod, RepeatedMeasuresDesign, ResidualCovariance};

    let ar1_fac_spec = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        residual_covariance: ResidualCovariance::Ar1,
        fit_reml_on_missing: true,
        mixed_effects_reml: true,
        df_method: MixedModelDfMethod::KenwardRoger,
        ..Default::default()
    });

    // Both numeric labels ["0", "1", "2", "3"] and text labels ["T0", "T1", "T2", "T3"] succeed
    // with blank row 2 and compute identical AR(1) parameters and lags (corr(T1, T3) = rho^2).
    let res_num = run_kind(&cb002_gap_grouped_sheet(["0", "1", "2", "3"]), ar1_fac_spec.clone()).unwrap();
    let res_txt = run_kind(&cb002_gap_grouped_sheet(["T0", "T1", "T2", "T3"]), ar1_fac_spec).unwrap();
    let rho_num = scalar(&res_num, "REML rho (AR1)");
    let rho_txt = scalar(&res_txt, "REML rho (AR1)");
    assert_close(rho_num, rho_txt, 1e-12, "CB-002 numeric vs text AR1 rho");
    assert!(rho_txt.abs() > 0.05 && rho_txt.abs() < 1.0, "expected non-trivial rho, got {rho_txt}");

    let corr_tab = tab_by_id(&res_txt, "ar1-reml-correlation");
    assert_eq!(corr_tab.row_labels, vec!["T0", "T1", "T3"]);
    assert_close(cell_num(&corr_tab.rows[0][1]), rho_txt, 1e-12, "corr(T0, T1) = rho");
    assert_close(cell_num(&corr_tab.rows[1][2]), rho_txt * rho_txt, 1e-12, "corr(T1, T3) = rho^2");
    assert_close(cell_num(&corr_tab.rows[0][2]), rho_txt.powi(3), 1e-12, "corr(T0, T3) = rho^3");
    assert!(corr_tab.footnotes.iter().any(|f| f.contains("Excluded all-missing timepoint(s): T2.")));

    // Also verify ColumnFactorMatched with an all-missing interior column ["0", "1", "2", "3"].
    let mut g_col = GroupedTable::new(SubcolumnMode::RawReplicates(4), 4, 2).unwrap();
    g_col.row_titles = vec![String::from("Ctrl"), String::from("Treat")];
    for (c, lbl) in ["0", "1", "2", "3"].iter().enumerate() {
        g_col.data_sets[c].title = String::from(*lbl);
    }
    for (c, vals) in [(0, [10.0, 11.0, 9.5, 10.5]), (1, [11.5, 12.4, 10.9, 11.9]), (3, [14.2, 15.1, 13.8, 14.9])] {
        for s in 0..4 {
            g_col.data_sets[c].cells[0][s] = Cell::number(vals[s]);
            g_col.data_sets[c].cells[1][s] = Cell::number(vals[s] + 1.5);
        }
    }
    let res_col_gap = run_kind(
        &DataSheet::new("cb002-col", "CB-002 Col AR1", TableArchetype::Grouped(g_col)).unwrap(),
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            residual_covariance: ResidualCovariance::Ar1,
            fit_reml_on_missing: true,
            mixed_effects_reml: true,
            ..Default::default()
        }),
    )
    .unwrap();
    let rho_col = scalar(&res_col_gap, "REML rho (AR1)");
    let corr_col_tab = tab_by_id(&res_col_gap, "ar1-reml-correlation");
    assert_eq!(corr_col_tab.row_labels, vec!["0", "1", "3"]);
    assert_close(cell_num(&corr_col_tab.rows[1][2]), rho_col * rho_col, 1e-12, "ColFactor corr(1, 3) = rho^2");
}

#[test]
fn cb003_ar1_spacing_rejects_unordered_and_duplicate_numeric_labels() {
    use curvebook_doc::{RepeatedMeasuresDesign, ResidualCovariance};

    let one_way_ar1 = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        mixed_effects_reml: true,
        residual_covariance: ResidualCovariance::Ar1,
        ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
    });
    for bad_labels in [&["0", "3", "1", "4"][..], &["0", "1", "1", "4"][..]] {
        let sh = col_sheet(
            "bad-ar1-4",
            &[
                (bad_labels[0], &[1.0, 2.0, 3.0, 4.0]),
                (bad_labels[1], &[2.1, 2.9, 4.1, 4.8]),
                (bad_labels[2], &[3.2, 4.0, 5.1, 5.9]),
                (bad_labels[3], &[4.0, 5.2, 6.0, 7.1]),
            ],
        );
        assert!(
            matches!(run_kind(&sh, one_way_ar1.clone()), Err(StatsError::InvalidParameter { name: "ar1_timepoint_spacing", .. })),
            "expected ar1_timepoint_spacing error for labels {bad_labels:?}"
        );
    }
    for bad_len2 in [&["5", "1"][..], &["1", "1"][..]] {
        let sh2 = col_sheet("bad-ar1-2", &[(bad_len2[0], &[1.0, 2.0, 3.0, 4.0]), (bad_len2[1], &[2.2, 3.1, 4.2, 5.1])]);
        assert!(
            matches!(run_kind(&sh2, one_way_ar1.clone()), Err(StatsError::InvalidParameter { name: "ar1_timepoint_spacing", .. })),
            "expected ar1_timepoint_spacing error for len-2 labels {bad_len2:?}"
        );
    }
    let good_len2 = col_sheet("good-ar1-2", &[("0", &[1.0, 2.0, 3.0, 4.0]), ("2", &[2.2, 3.1, 4.2, 5.1])]);
    assert!(run_kind(&good_len2, one_way_ar1).is_ok());

    let ar1_fac_spec = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        residual_covariance: ResidualCovariance::Ar1,
        fit_reml_on_missing: true,
        mixed_effects_reml: true,
        ..Default::default()
    });
    assert!(matches!(
        run_kind(&cb002_gap_grouped_sheet(["0", "3", "1", "4"]), ar1_fac_spec.clone()),
        Err(StatsError::InvalidParameter { name: "ar1_timepoint_spacing", .. })
    ));
    assert!(matches!(
        run_kind(&cb002_gap_grouped_sheet(["0", "1", "1", "4"]), ar1_fac_spec),
        Err(StatsError::InvalidParameter { name: "ar1_timepoint_spacing", .. })
    ));
}

#[test]
fn cb026_ar1_flags_sign_and_odd_lag_unidentifiability_on_even_lag_design() {
    use curvebook_doc::{MixedModelDfMethod, ResidualCovariance};
    use curvebook_stats_anova::fit_ar1_rm_reml_with_df_method;

    let mut y_even = Vec::new();
    let mut subj_even = Vec::new();
    let mut tp_even = Vec::new();
    let even_02 = [(10.0, 12.0), (14.0, 16.1), (8.0, 9.9), (18.0, 20.0), (12.0, 14.0)];
    let even_13 = [(11.0, 13.1), (15.0, 17.0), (9.0, 11.1), (17.0, 19.0), (13.0, 15.0)];
    for (i, &(y0, y2)) in even_02.iter().enumerate() {
        y_even.extend_from_slice(&[y0, y2]);
        subj_even.extend_from_slice(&[i, i]);
        tp_even.extend_from_slice(&[0, 2]);
    }
    for (i, &(y1, y3)) in even_13.iter().enumerate() {
        let s = even_02.len() + i;
        y_even.extend_from_slice(&[y1, y3]);
        subj_even.extend_from_slice(&[s, s]);
        tp_even.extend_from_slice(&[1, 3]);
    }
    let labels4 = vec![String::from("T0"), String::from("T1"), String::from("T2"), String::from("T3")];
    let n_even = y_even.len();
    let mut x_even_data = vec![0.0_f64; n_even * 4];
    for (r, &tp) in tp_even.iter().enumerate() {
        x_even_data[r * 4] = 1.0;
        if tp < 3 {
            x_even_data[r * 4 + 1 + tp] = 1.0;
        } else {
            x_even_data[r * 4 + 1] = -1.0;
            x_even_data[r * 4 + 2] = -1.0;
            x_even_data[r * 4 + 3] = -1.0;
        }
    }
    let x_even = DenseMatrix::from_row_major(n_even, 4, x_even_data).unwrap();
    let fit_even =
        fit_ar1_rm_reml_with_df_method(&x_even, &y_even, &subj_even, &tp_even, &labels4, &[("Time", 1, 3)], MixedModelDfMethod::KenwardRoger)
            .unwrap();
    assert!(fit_even.rho_sign_unidentifiable);
    assert!(fit_even.rho >= 0.0, "canonical rho must be non-negative when sign is unidentifiable, got {}", fit_even.rho);
    let rho2 = fit_even.rho * fit_even.rho;
    assert_close(fit_even.correlation_matrix[0][2], rho2, 1e-12, "even-lag corr(0, 2) = rho^2");
    assert_close(fit_even.correlation_matrix[1][3], rho2, 1e-12, "even-lag corr(1, 3) = rho^2");
    assert!(fit_even.correlation_matrix[0][1].is_nan(), "odd-lag corr(0, 1) must be NaN (unidentifiable)");
    assert!(fit_even.correlation_matrix[1][2].is_nan(), "odd-lag corr(1, 2) must be NaN (unidentifiable)");
    assert!(fit_even.covariance_matrix[0][1].is_nan(), "odd-lag cov(0, 1) must be NaN (unidentifiable)");

    let mut c_t0 = vec![f64::NAN; 10];
    let mut c_t1 = vec![f64::NAN; 10];
    let mut c_t2 = vec![f64::NAN; 10];
    let mut c_t3 = vec![f64::NAN; 10];
    for (i, &(y0, y2)) in even_02.iter().enumerate() {
        c_t0[i] = y0;
        c_t2[i] = y2;
    }
    for (i, &(y1, y3)) in even_13.iter().enumerate() {
        c_t1[5 + i] = y1;
        c_t3[5 + i] = y3;
    }
    let mut col_even = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 4, 10).unwrap();
    for (col_idx, (lbl, vals)) in [("T0", c_t0), ("T1", c_t1), ("T2", c_t2), ("T3", c_t3)].into_iter().enumerate() {
        col_even.data_sets[col_idx].title = String::from(lbl);
        for (r, v) in vals.into_iter().enumerate() {
            col_even.data_sets[col_idx].cells[r][0] = if v.is_finite() { Cell::number(v) } else { Cell::empty() };
        }
    }
    let even_sheet = DataSheet::new("cb026-even", "CB-026 Even Lags", TableArchetype::Column(col_even)).unwrap();
    let one_way_ar1 = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        mixed_effects_reml: true,
        residual_covariance: ResidualCovariance::Ar1,
        ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
    });
    let rs_even = run_kind(&even_sheet, one_way_ar1).unwrap();
    let sheet_rho = scalar(&rs_even, "REML rho (AR1)");
    let sheet_rho2 = scalar(&rs_even, "REML rho^2 (AR1 even-lag)");
    assert!(sheet_rho >= 0.0);
    assert_close(sheet_rho2, sheet_rho * sheet_rho, 1e-12, "sheet even-lag rho^2");
    let even_corr_tab = tab_by_id(&rs_even, "ar1-reml-correlation");
    assert_close(cell_num(&even_corr_tab.rows[0][2]), sheet_rho2, 1e-12, "sheet corr(T0, T2) = rho^2");
    assert_eq!(even_corr_tab.rows[0][1], ResultCell::Empty, "odd-lag cell (T0, T1) must be blank");
    assert_eq!(even_corr_tab.rows[1][2], ResultCell::Empty, "odd-lag cell (T1, T2) must be blank");
    assert!(rs_even.checklist.iter().any(|c| {
        c.assumption == "AR(1) covariance REML"
            && c.status == ChecklistStatus::Warn
            && c.explanation.contains("sign")
            && c.explanation.contains("odd-lag")
    }));
}

#[test]
fn cb047_two_timepoint_ar1_only_claims_cs_equivalence_for_non_negative_rho() {
    use curvebook_stats_anova::{fit_ar1_rm_reml_with_df_method, fit_random_intercept_reml_with_df_method};

    // Positive correlation: AR(1) rho >= 0 matches bounded-at-zero random-intercept CS REML.
    let pos_pairs = [(10.1, 12.2), (8.3, 10.5), (12.0, 14.1), (9.4, 11.7), (11.2, 13.1), (7.9, 10.2)];
    let mut col_pos = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, pos_pairs.len()).unwrap();
    col_pos.data_sets[0].title = String::from("T0");
    col_pos.data_sets[1].title = String::from("T1");
    let mut y_pos = Vec::with_capacity(pos_pairs.len() * 2);
    let mut subj = Vec::with_capacity(pos_pairs.len() * 2);
    let mut tp = Vec::with_capacity(pos_pairs.len() * 2);
    for (s, &(y0, y1)) in pos_pairs.iter().enumerate() {
        col_pos.data_sets[0].cells[s][0] = Cell::number(y0);
        col_pos.data_sets[1].cells[s][0] = Cell::number(y1);
        y_pos.extend_from_slice(&[y0, y1]);
        subj.extend_from_slice(&[s, s]);
        tp.extend_from_slice(&[0, 1]);
    }
    let x_2tp =
        DenseMatrix::from_row_major(pos_pairs.len() * 2, 2, tp.iter().flat_map(|&t| [1.0, if t == 0 { 1.0 } else { -1.0 }]).collect()).unwrap();
    let labels = vec![String::from("T0"), String::from("T1")];
    let terms = [("Time", 1, 1)];

    // oracle: Wolfinger (1993) / Pinheiro & Bates (2000) 2-timepoint AR(1) vs non-negative CS identity when rho >= 0.
    let cs_pos = fit_random_intercept_reml_with_df_method(&x_2tp, &y_pos, &subj, &terms, MixedModelDfMethod::KenwardRoger).unwrap();
    let ar1_pos = fit_ar1_rm_reml_with_df_method(&x_2tp, &y_pos, &subj, &tp, &labels, &terms, MixedModelDfMethod::KenwardRoger).unwrap();
    assert!(ar1_pos.rho >= 0.0);
    assert!(ar1_pos.two_timepoint_cs_equivalent);
    assert_close(ar1_pos.reml_log_lik, cs_pos.reml_log_lik, 1e-5, "pos 2-tp AR1 logLik == CS logLik");

    let pos_sheet = DataSheet::new("cb047-pos", "CB-047 Pos", TableArchetype::Column(col_pos)).unwrap();
    let ar1_spec = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        mixed_effects_reml: true,
        residual_covariance: ResidualCovariance::Ar1,
        ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
    });
    let rs_pos = run_kind(&pos_sheet, ar1_spec.clone()).unwrap();
    let pos_tab = tab_by_id(&rs_pos, "ar1-reml");
    assert!(pos_tab.footnotes.iter().any(|f| f.contains("mathematically equivalent to Compound Symmetry")));
    assert!(
        rs_pos
            .checklist
            .iter()
            .any(|c| { c.assumption == "AR(1) covariance REML" && c.explanation.contains("mathematically equivalent to Compound Symmetry") })
    );

    // Negative correlation: AR(1) rho < 0 has strictly higher log-likelihood than bounded-at-zero CS REML.
    let neg_pairs = [(15.0, 5.2), (5.0, 15.1), (13.0, 7.1), (7.0, 13.2), (11.0, 9.1), (9.0, 11.2)];
    let mut col_neg = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, neg_pairs.len()).unwrap();
    col_neg.data_sets[0].title = String::from("T0");
    col_neg.data_sets[1].title = String::from("T1");
    let mut y_neg = Vec::with_capacity(neg_pairs.len() * 2);
    for (s, &(y0, y1)) in neg_pairs.iter().enumerate() {
        col_neg.data_sets[0].cells[s][0] = Cell::number(y0);
        col_neg.data_sets[1].cells[s][0] = Cell::number(y1);
        y_neg.extend_from_slice(&[y0, y1]);
    }

    // oracle: Verbeke & Molenberghs (2000) §5.6 random-intercept CS requires sigma^2_subj >= 0 whereas AR(1) admits rho < 0.
    let cs_neg = fit_random_intercept_reml_with_df_method(&x_2tp, &y_neg, &subj, &terms, MixedModelDfMethod::KenwardRoger).unwrap();
    let ar1_neg = fit_ar1_rm_reml_with_df_method(&x_2tp, &y_neg, &subj, &tp, &labels, &terms, MixedModelDfMethod::KenwardRoger).unwrap();
    assert!(ar1_neg.rho < 0.0, "expected negative autocorrelation, got {}", ar1_neg.rho);
    assert!(!ar1_neg.two_timepoint_cs_equivalent, "must not claim CS equivalence when rho < 0");
    assert_eq!(cs_neg.sigma2_random, 0.0, "random-intercept CS clamps negative subject variance at 0");
    assert!(
        ar1_neg.reml_log_lik > cs_neg.reml_log_lik + 0.5,
        "negative-rho AR(1) logLik ({}) must exceed clamped CS logLik ({})",
        ar1_neg.reml_log_lik,
        cs_neg.reml_log_lik
    );

    let neg_sheet = DataSheet::new("cb047-neg", "CB-047 Neg", TableArchetype::Column(col_neg)).unwrap();
    let rs_neg = run_kind(&neg_sheet, ar1_spec).unwrap();
    let neg_tab = tab_by_id(&rs_neg, "ar1-reml");
    assert!(
        !neg_tab.footnotes.iter().any(|f| f.contains("mathematically equivalent")),
        "negative-rho AR(1) must not claim equivalence to CS: {:?}",
        neg_tab.footnotes
    );
    assert!(
        neg_tab.footnotes.iter().any(|f| f.contains("subject variance >= 0")),
        "expected qualification explaining subject variance >= 0 constraint: {:?}",
        neg_tab.footnotes
    );
    assert!(rs_neg.checklist.iter().any(|c| {
        c.assumption == "AR(1) covariance REML"
            && !c.explanation.contains("mathematically equivalent")
            && c.explanation.contains("subject variance >= 0")
    }));
}

#[test]
fn cb086_rm_two_way_emits_all_error_strata_and_sums_to_total() {
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(4), 3, 2).unwrap();
    g.row_factor_title = String::from("Row");
    g.column_factor_title = String::from("Column");
    for c in 0..3 {
        g.data_sets[c].title = format!("B{c}");
        for r in 0..2 {
            for s in 0..4 {
                // Non-additive replicate perturbation ensures strictly positive variance across all RM strata.
                let noise = [0.15, -0.42, 0.63, -0.28, 0.51, -0.19, 0.08, -0.55][(r * 5 + c * 3 + s * 7) % 8];
                g.data_sets[c].cells[r][s] =
                    Cell::number(10.0 + 3.0 * (r as f64) + 2.0 * (c as f64) + 0.5 * (s as f64) + 0.3 * ((r * c) as f64) + noise);
            }
        }
    }
    for (r, title) in g.row_titles.iter_mut().enumerate() {
        *title = format!("A{r}");
    }
    let sheet = DataSheet::new("cb086-rm2", "CB-086 RM2", TableArchetype::Grouped(g)).unwrap();
    for (design, max_interaction_order, expected_strata) in [
        (
            RepeatedMeasuresDesign::BothFactorsMatched,
            2,
            vec!["Subjects", "Row × Subjects", "Column × Subjects", "Residual (Row × Column × Subjects)"],
        ),
        (
            RepeatedMeasuresDesign::BothFactorsMatched,
            1,
            vec!["Subjects", "Row × Subjects", "Column × Subjects", "Residual (Row × Column × Subjects)"],
        ),
        (RepeatedMeasuresDesign::ColumnFactorMatched, 2, vec!["Subjects (Row)", "Residual (Column × Subjects)"]),
        (RepeatedMeasuresDesign::ColumnFactorMatched, 1, vec!["Subjects (Row)", "Residual (Column × Subjects)"]),
        (RepeatedMeasuresDesign::RowFactorMatched, 2, vec!["Subjects (Column)", "Residual (Row × Subjects)"]),
        (RepeatedMeasuresDesign::None, 2, vec!["Residual"]),
    ] {
        let include_interaction = max_interaction_order >= 2;
        let rs = run_kind(
            &sheet,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { repeated_measures: design, max_interaction_order, ..FactorialAnovaSpec::default() }),
        )
        .unwrap();
        let tab = tab_by_id(&rs, "factorial-anova");
        assert_eq!(
            tab.column_headers,
            vec!["SS", "df", "MS", "F", "P value", "Partial eta squared", "95% CI (partial eta^2)", "Eta squared (total SS, descriptive)"],
            "{design:?} headers"
        );
        let keys: Vec<&str> = tab.row_labels.iter().map(String::as_str).collect();
        let n_terms = if include_interaction { 3 } else { 2 };
        let stratum_keys = &keys[n_terms..keys.len() - 1];
        assert_eq!(stratum_keys, expected_strata.as_slice(), "{design:?} inter={include_interaction} strata keys");
        assert_eq!(keys.last().copied(), Some("Total"));
        let total_row = tab.rows.last().unwrap();
        let (ss_total, df_total) = (cell_num(&total_row[0]), cell_num(&total_row[1]));
        let ss_sum: f64 = tab.rows[..tab.rows.len() - 1].iter().map(|r| cell_num(&r[0])).sum();
        let df_sum: f64 = tab.rows[..tab.rows.len() - 1].iter().map(|r| cell_num(&r[1])).sum();
        assert_approx_eq(ss_sum, ss_total, 1e-10, 1e-10, &format!("{design:?} SS sum == Total"));
        assert_approx_eq(df_sum, df_total, 1e-10, 1e-10, &format!("{design:?} df sum == Total"));
        // Verify each factor's F equals MS_factor / MS_designated_stratum.
        let ms_of = |row_idx: usize| cell_num(&tab.rows[row_idx][2]);
        let f_of = |row_idx: usize| cell_num(&tab.rows[row_idx][3]);
        match design {
            RepeatedMeasuresDesign::BothFactorsMatched => {
                assert_approx_eq(f_of(0), ms_of(0) / ms_of(n_terms + 1), 1e-10, 1e-10, "Both F_row");
                assert_approx_eq(f_of(1), ms_of(1) / ms_of(n_terms + 2), 1e-10, 1e-10, "Both F_col");
                if include_interaction {
                    assert_approx_eq(f_of(2), ms_of(2) / ms_of(n_terms + 3), 1e-10, 1e-10, "Both F_int");
                }
            }
            RepeatedMeasuresDesign::ColumnFactorMatched => {
                assert_approx_eq(f_of(0), ms_of(0) / ms_of(n_terms), 1e-10, 1e-10, "ColMatched F_row");
                assert_approx_eq(f_of(1), ms_of(1) / ms_of(n_terms + 1), 1e-10, 1e-10, "ColMatched F_col");
                if include_interaction {
                    assert_approx_eq(f_of(2), ms_of(2) / ms_of(n_terms + 1), 1e-10, 1e-10, "ColMatched F_int");
                }
            }
            RepeatedMeasuresDesign::RowFactorMatched => {
                assert_approx_eq(f_of(0), ms_of(0) / ms_of(n_terms + 1), 1e-10, 1e-10, "RowMatched F_row");
                assert_approx_eq(f_of(1), ms_of(1) / ms_of(n_terms), 1e-10, 1e-10, "RowMatched F_col");
                if include_interaction {
                    assert_approx_eq(f_of(2), ms_of(2) / ms_of(n_terms + 1), 1e-10, 1e-10, "RowMatched F_int");
                }
            }
            RepeatedMeasuresDesign::None => {
                for t in 0..n_terms {
                    assert_approx_eq(f_of(t), ms_of(t) / ms_of(n_terms), 1e-10, 1e-10, "Ord F");
                }
            }
        }
    }
}

#[test]
fn cb114_rm_factorial_accounting_counts_matched_blocks() {
    use curvebook_doc::ObservationAccountingKind;

    // 3 row levels x 2 col levels x 3 replicates => 18 cell measurements.
    // Under ColumnFactorMatched (each row x subject is an independent matched block): 3 * 3 = 9 subject blocks.
    // Under BothFactorsMatched: 3 subject blocks.
    let sheet_2w = build_grouped_grid("cb114-2w", 3, 2, 3);
    let rs_col = run_kind(
        &sheet_2w,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let acc_col = rs_col.observation_accounting().unwrap();
    assert_eq!(acc_col.kind, ObservationAccountingKind::ListwiseAnova);
    assert_eq!(acc_col.analyzed, 9, "3 row groups x 3 subjects = 9 matched blocks");
    assert_eq!(acc_col.omitted_missing, 0);

    let rs_both = run_kind(
        &sheet_2w,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let acc_both = rs_both.observation_accounting().unwrap();
    assert_eq!(acc_both.kind, ObservationAccountingKind::ListwiseAnova);
    assert_eq!(acc_both.analyzed, 3, "BothFactorsMatched has 3 matched subjects");
    assert_eq!(acc_both.omitted_missing, 0);

    // Three-way RM ANOVA: 2 x 2 columns (4 column levels) x 2 rows x 3 subjects = 24 measurements, 3 subject blocks.
    let mut g3 = GroupedTable::new(SubcolumnMode::RawReplicates(3), 4, 2).unwrap();
    g3.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: "Drug".into(),
        factor_1_levels: ["Veh".into(), "Act".into()],
        factor_2_name: "Time".into(),
        factor_2_levels: ["T1".into(), "T2".into()],
    });
    for (c, ds) in g3.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(5.0 + (c as f64) * 1.3 + (r as f64) * 2.1 + (s as f64) * 0.6);
            }
        }
    }
    let sheet_3w = DataSheet::new("cb114-3w", "CB-114 3W", TableArchetype::Grouped(g3)).unwrap();
    let rs_3w = run_kind(
        &sheet_3w,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let acc_3w = rs_3w.observation_accounting().unwrap();
    assert_eq!(acc_3w.kind, ObservationAccountingKind::ListwiseAnova);
    assert_eq!(acc_3w.analyzed, 3, "3-way BothFactorsMatched counts 3 subject blocks, not 24 cells");
    assert_eq!(acc_3w.omitted_missing, 0);
}

#[test]
fn three_way_rm_anova_populates_error_strata_and_stratum_partial_eta_cis() {
    use curvebook_doc::{
        Cell, CiBound, DataSheet, FactorialAnovaSpec, GroupedTable, ResultCell, SubcolumnMode, TableArchetype, ThreeWayColumnGrouping,
    };
    use curvebook_stats_anova::{RmSphericityCorrection, fit_rm_three_way_anova};

    // 4 subjects x 2 Drug x 2 Dose x 2 Time = 32 observations with strong effects so partial eta^2 is large.
    let s_count = 4_usize;
    let mut subject_data = vec![vec![vec![vec![0.0_f64; 2]; 2]; 2]; s_count];
    for (s, subj) in subject_data.iter_mut().enumerate() {
        for (a, plane) in subj.iter_mut().enumerate() {
            for (b, row) in plane.iter_mut().enumerate() {
                for (c, val) in row.iter_mut().enumerate() {
                    let subj_eff = (s as f64 - 1.5) * 2.5;
                    let noise = (((s * 7 + a * 5 + b * 3 + c * 11) % 7) as f64 - 3.0) * 0.15;
                    *val = 10.0 + subj_eff + 4.0 * (a as f64) + 3.0 * (b as f64) + 5.0 * (c as f64) + 1.5 * ((a * c) as f64) + noise;
                }
            }
        }
    }

    // 1. Mixed 3-way RM ([false, true, true]): 4 error strata; SS and df partition total exactly.
    let mixed = fit_rm_three_way_anova(&subject_data, ["Drug", "Dose", "Time"], [false, true, true], RmSphericityCorrection::None).unwrap();
    assert_eq!(mixed.anova.error_strata.len(), 4, "expected 4 error strata for 2 within-subject factors");
    let ss_terms: f64 = mixed.anova.terms.iter().map(|t| t.ss).sum();
    let ss_err: f64 = mixed.anova.error_strata.iter().map(|s| s.ss).sum();
    assert!((ss_terms + ss_err - mixed.anova.ss_total).abs() <= 1e-10 * mixed.anova.ss_total);
    let df_terms: f64 = mixed.anova.terms.iter().map(|t| t.df).sum();
    let df_err: f64 = mixed.anova.error_strata.iter().map(|s| s.df).sum();
    assert!((df_terms + df_err - mixed.anova.df_total).abs() < 1e-12);

    // 2. All-within 3-way RM ([true, true, true]): 8 error strata; SS and df partition total exactly.
    let all_rm = fit_rm_three_way_anova(&subject_data, ["Drug", "Dose", "Time"], [true, true, true], RmSphericityCorrection::None).unwrap();
    assert_eq!(all_rm.anova.error_strata.len(), 8, "expected 8 error strata for 3 within-subject factors");
    let ss_terms_all: f64 = all_rm.anova.terms.iter().map(|t| t.ss).sum();
    let ss_err_all: f64 = all_rm.anova.error_strata.iter().map(|s| s.ss).sum();
    assert!((ss_terms_all + ss_err_all - all_rm.anova.ss_total).abs() <= 1e-10 * all_rm.anova.ss_total);

    // 3. No within-subject factors ([false, false, false]): leaves error_strata empty (fixed-effects denominator).
    let no_rm = fit_rm_three_way_anova(&subject_data, ["Drug", "Dose", "Time"], [false, false, false], RmSphericityCorrection::None).unwrap();
    assert!(no_rm.anova.error_strata.is_empty());

    // 4. End-to-end sheet builder: factorial-anova tab lists all 4 error strata and every partial_eta_squared_ci brackets the estimate.
    let mut g3 = GroupedTable::new(SubcolumnMode::RawReplicates(s_count), 4, 2).unwrap();
    g3.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: "Drug".into(),
        factor_1_levels: ["Veh".into(), "Act".into()],
        factor_2_name: "Dose".into(),
        factor_2_levels: ["Lo".into(), "Hi".into()],
    });
    g3.row_factor_title = "Time".into();
    for a in 0..2 {
        for b in 0..2 {
            let col = a * 2 + b;
            for (c, row) in g3.data_sets[col].cells.iter_mut().enumerate() {
                for (cell, subj) in row.iter_mut().zip(&subject_data) {
                    *cell = Cell::number(subj[a][b][c]);
                }
            }
        }
    }
    let sheet = DataSheet::new("rm3-strata", "RM3 Strata", TableArchetype::Grouped(g3)).unwrap();
    let rs = run_kind(
        &sheet,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            three_way_rm_factors: Some([false, true, true]),
            compute_effect_sizes: true,
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let tab = tab_by_id(&rs, "factorial-anova");
    // 7 terms + 4 error strata + 1 Total = 12 rows.
    assert_eq!(tab.rows.len(), 12, "row_labels={:?}", tab.row_labels);
    assert!(tab.row_labels.iter().any(|l| l == "Subjects (Drug)"), "labels={:?}", tab.row_labels);
    assert!(tab.row_labels.iter().any(|l| l == "Dose × Subjects"), "labels={:?}", tab.row_labels);
    assert!(tab.row_labels.iter().any(|l| l == "Time × Subjects"), "labels={:?}", tab.row_labels);
    assert!(tab.row_labels.iter().any(|l| l == "Residual (Dose × Time × Subjects)"), "labels={:?}", tab.row_labels);
    for (idx, row) in tab.rows.iter().take(7).enumerate() {
        let pe = row[5].as_f64().expect("partial eta^2");
        if let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lower), upper: CiBound::Finite(upper) } = row[6] {
            assert!(
                lower <= pe + 1e-12 && pe <= upper + 1e-12,
                "term {} partial_eta2={pe} outside CI [{lower}, {upper}] (compressed by fixed_total_n)",
                tab.row_labels[idx]
            );
        }
    }
}

/// Compare the first design cell with every other one and check that the analysis compares the
/// cells the dialog names.
fn assert_cells_are_numbered_like_the_analysis(sheet: &DataSheet, spec: &FactorialAnovaSpec, expected_cells: usize) {
    use curvebook_doc::FactorialComparisonFamilyMode;

    let cells = curvebook_stats_anova::factorial_design_cells(&sheet.archetype, &[], spec, &[], 256);
    assert_eq!(cells.len(), expected_cells, "{}", sheet.id);
    let first = &cells[0];
    for other in &cells[1..] {
        let res = run_kind(
            sheet,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
                preselected_pairs: vec![(first.index, other.index)],
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..Default::default() },
                ..spec.clone()
            }),
        )
        .unwrap();
        let tab = tab_by_id(&res, "multiple-comparisons-preselected");
        assert_eq!(tab.row_labels, vec![format!("{} vs. {}", first.levels.join(":"), other.levels.join(":"))]);
    }
}

#[test]
fn factorial_design_cells_name_the_cells_the_analysis_compares() {
    use curvebook_doc::VariableRole;
    use curvebook_testkit::stats_fixtures::mv_cells_sheet;

    assert_cells_are_numbered_like_the_analysis(&build_grouped_grid("two-way", 3, 4, 3), &FactorialAnovaSpec::default(), 12);

    // An empty first row leaves gaps in the numbering.
    let mut gap = build_grouped_grid("two-way-gap", 3, 3, 3);
    if let TableArchetype::Grouped(g) = &mut gap.archetype {
        for col in &mut g.data_sets {
            col.cells[0].fill(Cell::empty());
        }
    }
    assert_cells_are_numbered_like_the_analysis(&gap, &FactorialAnovaSpec::default(), 6);

    let mut three = build_grouped_grid("three-way", 3, 4, 3);
    if let TableArchetype::Grouped(g) = &mut three.archetype {
        g.three_way_grouping = Some(ThreeWayColumnGrouping {
            factor_1_name: "Sex".into(),
            factor_1_levels: ["F".into(), "M".into()],
            factor_2_name: "Diet".into(),
            factor_2_levels: ["Low".into(), "High".into()],
        });
    }
    assert_cells_are_numbered_like_the_analysis(&three, &FactorialAnovaSpec { three_way: true, ..Default::default() }, 12);

    let mv = mv_cells_sheet(
        "multiple-variables",
        &[
            ("Y", Some(VariableRole::Continuous), &[10.1, 10.5, 14.2, 14.8, 12.0, 12.6, 19.1, 19.7].map(Cell::number)),
            ("A", Some(VariableRole::Categorical), &["A0", "A0", "A0", "A0", "A1", "A1", "A1", "A1"].map(Cell::text)),
            ("B", Some(VariableRole::Categorical), &["B1", "B1", "B0", "B0", "B1", "B1", "B0", "B0"].map(Cell::text)),
        ],
    );
    let spec = FactorialAnovaSpec { response_column: Some(0), multifactor_columns: vec![1, 2], ..Default::default() };
    assert_cells_are_numbered_like_the_analysis(&mv, &spec, 4);
}

#[test]
fn factorial_family_mode_support_matches_what_the_analysis_accepts() {
    use curvebook_doc::FactorialComparisonFamilyMode as Mode;
    use curvebook_stats_anova::factorial_family_mode_is_supported;

    let sheet = build_grouped_grid("family-modes", 3, 3, 4);
    let plain = |method| MultiplicitySpec { method, ..Default::default() };
    let specs = [
        plain(MultiplicityMethod::None),
        plain(MultiplicityMethod::TukeyHsd),
        plain(MultiplicityMethod::Dunnett { control_column: 0 }),
        plain(MultiplicityMethod::Sidak),
        plain(MultiplicityMethod::Bonferroni),
        plain(MultiplicityMethod::HolmSidak),
        plain(MultiplicityMethod::Duncan),
        plain(MultiplicityMethod::NewmanKeuls),
        plain(MultiplicityMethod::GamesHowell),
        plain(MultiplicityMethod::FisherLsd),
        MultiplicitySpec { control_column: Some(1), ..plain(MultiplicityMethod::Bonferroni) },
        MultiplicitySpec { selected_pairs: Some(vec![(0, 1)]), ..plain(MultiplicityMethod::Bonferroni) },
    ];
    for mode in [
        Mode::Standard,
        Mode::CellsDifferingByOneFactor,
        Mode::PerSliceFamilies,
        Mode::TwoFactorFamilies,
        Mode::SingleGrandFamily,
        Mode::PreselectedPairs,
    ] {
        for multiplicity in &specs {
            let res = run_kind(
                &sheet,
                AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                    comparison_family_mode: mode,
                    preselected_pairs: vec![(0, 1), (0, 4)],
                    multiplicity: multiplicity.clone(),
                    ..Default::default()
                }),
            );
            let supported = factorial_family_mode_is_supported(mode, multiplicity);
            match res {
                Ok(_) => assert!(supported, "{mode:?} with {multiplicity:?} runs but is reported as unsupported"),
                Err(StatsError::IncompatibleAnalysisSpec { .. }) => {
                    assert!(!supported, "{mode:?} with {multiplicity:?} is refused but reported as supported");
                }
                Err(other) => panic!("{mode:?} with {multiplicity:?}: {other}"),
            }
        }
    }
}

#[test]
fn rm_one_way_huynh_feldt_primary_correction_matches_r_4_6_1_oracle_and_edge_cases() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, RmSphericityCorrection};
    use curvebook_stats_anova::rm_one_way_anova;
    use curvebook_testkit::oracle::{ActualValue, CaseFile};

    let oracles = CaseFile::from_json_str(
        "crates/stats/tests/oracles/diagnostic_and_rm_hf.json",
        include_str!("../../../stats/tests/oracles/diagnostic_and_rm_hf.json"),
    )
    .expect("valid diagnostic_and_rm_hf.json");

    for case_id in ["rm_one_way_hf_4cond", "rm_one_way_hf_3cond_high_eps", "rm_one_way_hf_2cond_k2"] {
        let case = oracles.case(case_id).unwrap();
        let blocks: Vec<Vec<f64>> = case
            .inputs
            .get("blocks")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect())
            .collect();
        let rm = rm_one_way_anova(&blocks).unwrap();
        let mut actuals = vec![
            ("f_treatment", ActualValue::from(rm.f_treatment)),
            ("p_uncorrected", ActualValue::from(rm.p_uncorrected)),
            ("eps_gg", ActualValue::from(rm.sphericity.greenhouse_geisser_eps)),
            ("eps_hf", ActualValue::from(rm.sphericity.huynh_feldt_eps)),
            ("p_greenhouse_geisser", ActualValue::from(rm.p_greenhouse_geisser)),
            ("p_huynh_feldt", ActualValue::from(rm.p_huynh_feldt)),
            ("mauchly_w", ActualValue::from(rm.sphericity.mauchly_w)),
        ];
        if blocks[0].len() > 2 {
            actuals.push(("mauchly_p", ActualValue::from(rm.sphericity.mauchly_p)));
        } else {
            assert!(rm.sphericity.mauchly_p.is_nan(), "k = 2 Mauchly p must be NaN");
            assert_eq!(rm.sphericity.greenhouse_geisser_eps, 1.0);
            assert_eq!(rm.sphericity.huynh_feldt_eps, 1.0);
        }
        oracles.assert_case(case_id, &actuals);

        // End-to-end OneWayMethod::RepeatedMeasures with HuynhFeldt primary correction.
        let n_rows = blocks.len();
        let k_cols = blocks[0].len();
        let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, k_cols, n_rows).unwrap();
        for r in 0..n_rows {
            for c in 0..k_cols {
                col.data_sets[c].cells[r][0] = Cell::number(blocks[r][c]);
            }
        }
        let sheet = DataSheet::new("rm-hf", "RM HF", TableArchetype::Column(col)).unwrap();
        let rs_hf = run_kind(
            &sheet,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
                sphericity_correction: Some(RmSphericityCorrection::HuynhFeldt),
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap();
        let p_scalar = rs_hf.scalars.iter().find(|s| s.key == "P value").expect("P value scalar").value;
        assert!((p_scalar - rm.p_huynh_feldt).abs() < 1e-14, "p_scalar={p_scalar} vs rm.p_huynh_feldt={}", rm.p_huynh_feldt);
        let tab = tab_by_id(&rs_hf, "rm-one-way-anova");
        assert!(tab.footnotes.iter().any(|f| f.contains("Huynh-Feldt")), "footnotes={:?}", tab.footnotes);
        assert!(rs_hf.checklist.iter().any(|c| c.explanation.contains("Huynh-Feldt")), "checklist={:?}", rs_hf.checklist);

        // Legacy geisser_greenhouse fallback preserved when sphericity_correction is None.
        let rs_gg = run_kind(
            &sheet,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
                sphericity_correction: None,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap();
        let p_gg_scalar = rs_gg.scalars.iter().find(|s| s.key == "P value").unwrap().value;
        assert!(
            (p_gg_scalar - rm.p_greenhouse_geisser).abs() < 1e-14,
            "p_gg_scalar={p_gg_scalar} vs rm.p_greenhouse_geisser={}",
            rm.p_greenhouse_geisser
        );
    }

    // Degenerate epsilon bounds: n = 2 subjects with k = 3 conditions (df_e = 1 -> eps_hf == eps_gg in [1/2, 1]).
    let rm_n2 = rm_one_way_anova(&[vec![1.0, 2.0, 5.0], vec![2.0, 3.0, 9.0]]).unwrap();
    assert!((rm_n2.sphericity.huynh_feldt_eps - rm_n2.sphericity.greenhouse_geisser_eps).abs() < 1e-12);
    assert!(rm_n2.sphericity.huynh_feldt_eps >= 0.5 && rm_n2.sphericity.huynh_feldt_eps <= 1.0);

    // Zero contrast covariance (constant within-subject differences): epsilon clamped to conservative lower bound 1/(k-1).
    let rm_const = rm_one_way_anova(&[vec![1.0, 2.0, 3.0], vec![11.0, 12.0, 13.0], vec![21.0, 22.0, 23.0]]).unwrap();
    assert!((rm_const.sphericity.greenhouse_geisser_eps - 0.5).abs() < 1e-12);
    assert!((rm_const.sphericity.huynh_feldt_eps - 0.5).abs() < 1e-12);

    // REML CompoundSymmetry warning honestly names Huynh-Feldt when HuynhFeldt was requested.
    let mut col_reml = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4).unwrap();
    for (r, vals) in [[10.0, 12.0, 15.0], [11.0, 14.0, 18.0], [9.0, 13.0, 17.0], [12.0, 15.0, 20.0]].into_iter().enumerate() {
        for (c, v) in vals.into_iter().enumerate() {
            col_reml.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let sheet_reml = DataSheet::new("rm-hf-reml", "RM HF REML", TableArchetype::Column(col_reml)).unwrap();
    let rs_reml = run_kind(
        &sheet_reml,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            sphericity_correction: Some(RmSphericityCorrection::HuynhFeldt),
            mixed_effects_reml: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    assert!(rs_reml.checklist.iter().any(|c| c.assumption.contains("Huynh-Feldt") && c.explanation.contains("Huynh-Feldt")));
}
