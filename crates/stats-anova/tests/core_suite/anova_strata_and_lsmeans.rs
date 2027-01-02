//! One-way, two-way, three-way, factorial, nested, repeated-measures ANOVA,
//! sphericity, effect-size, and boundary regression tests.

use crate::common::{
    assert_close, build_grouped_grid, cell_ci_finite, cell_num, cell_p, cell_p_stars, cluster_g_matrix, col_sheet, col_sheet_hint, col_sheet_opts,
    group_input, grouped_sheet_fill, mv_cells_sheet, nested_sheet, nested_table, run_kind, run_kind_conf, run_kind_conf_stars, run_kind_sel, scalar,
    sum_contrast_two_way, tab_by_id,
};
use curvebook_doc::{
    AnalysisKind, Cell, ChecklistStatus, ColumnDesignHint, DataSheet, FactorialAnovaSpec, GroupedTable, MixedModelDfMethod, MultipleVariablesTable,
    MultiplicityMethod, MultiplicitySpec, NestedAnalysisSpec, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign, ResidualCovariance, ResultCell,
    SubcolumnMode, SumOfSquaresType, TableArchetype, VariableRole,
};
use curvebook_math::dist::{
    dunnett_two_sided_p_loadings, f_sf, max_studentized_range_isf, max_studentized_range_sf, student_t_two_sided_isf, student_t_two_sided_p,
};
use curvebook_math::{ConfidenceLevel, MathError};
use curvebook_stats_anova::{
    FactorialObservations, RmSphericityCorrection, compute_anova_effect_sizes_for_n, fit_factorial_anova, fit_multi_vc_reml,
    fit_random_intercept_reml, fit_rm_two_way_anova, fit_rm_two_way_anova_with_sphericity, fit_unstructured_rm_reml, nested_one_way_anova,
    nested_one_way_anova_with_df_method, ordinary_one_way_anova, ordinary_one_way_from_summary, rm_one_way_anova,
};
use curvebook_stats_core::StatsError;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;
use std::collections::BTreeMap;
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

fn assert_unbalanced_ls_means_and_split_plot() {
    // 1. Unbalanced 2x2 Type III LS-means & Games-Howell R oracle (R2-S02-01).
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(9), 2, 2).unwrap();
    (gt.row_factor_title, gt.column_factor_title) = ("Factor A".into(), "Factor B".into());
    for (s, &v) in [8.0, 9.0, 10.0, 11.0, 12.0, 9.0, 10.0, 11.0, 10.0].iter().enumerate() {
        gt.data_sets[0].cells[0][s] = Cell::number(v);
    }
    gt.data_sets[1].cells[0][0] = Cell::number(30.0);
    gt.data_sets[0].cells[1][0] = Cell::number(10.0);
    for (s, &v) in [28.0, 29.0, 30.0, 31.0, 32.0, 29.0, 30.0, 31.0, 30.0].iter().enumerate() {
        gt.data_sets[1].cells[1][s] = Cell::number(v);
    }
    let sh_u = DataSheet::new("g-u", "U", TableArchetype::Grouped(gt)).unwrap();
    let rt = run_kind(
        &sh_u,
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
    let ta = tab_by_id(&rt, "multiple-comparisons-factor-a");
    MIXED_REML_AND_ANOVA.assert_case(
        "unbalanced_2x2_type3_ls_means",
        &[
            ("diff", cell_num(&ta.rows[0][0]).into()),
            ("se", cell_num(&ta.rows[0][1]).into()),
            ("df", cell_num(&ta.rows[0][3]).into()),
            ("significant", rt.pairwise_comparisons[0].significant.into()),
        ],
    );
    let rgh = run_kind(
        &sh_u,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::GamesHowell,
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
    // R2-3 / Satterthwaite (1946): singleton cells expand into independent cell-variance weights (df = 16.0 == df_resid).
    LEGACY_R452.assert_case(
        "unbalanced_2x2_games_howell_welch_df_singleton",
        &[("gh_welch_df", cell_num(&tab_by_id(&rgh, "multiple-comparisons-factor-a").rows[0][3]).into())],
    );

    // 2. Split-plot R aov + REML KR simple-effects oracles & non-colliding IDs (R2-S02-01).
    let subj_u = [-12.0, -5.0, 1.0, 6.0, 10.0, -9.0, -3.0, 0.0, 4.0, 8.0];
    let sh_sp = grouped_sheet_fill("sp", 4, 2, 5, |b, a, s| {
        Some(10.0 + (a as f64) * 4.0 + (b as f64) * 1.5 + subj_u[a * 5 + s] + 0.3 * ((((a + 1) * (b + 1) + (s + 1)) % 3) as f64 - 1.0))
    });
    let res_sp = run_kind(
        &sh_sp,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Bonferroni,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let sp_a = tab_by_id(&res_sp, "multiple-comparisons-factor-a");
    let sp_sa = tab_by_id(&res_sp, "multiple-comparisons-simple-a-within-b");
    assert_eq!(sp_sa.rows.len(), 4);
    MIXED_REML_AND_ANOVA.assert_case(
        "split_plot_2x4_aov_marginal_and_simple",
        &[
            ("marg_a_diff", cell_num(&sp_a.rows[0][0]).into()),
            ("marg_a_se", cell_num(&sp_a.rows[0][1]).into()),
            ("marg_a_t", cell_num(&sp_a.rows[0][2]).into()),
            ("marg_a_df", cell_num(&sp_a.rows[0][3]).into()),
            ("marg_a_p", cell_p(&sp_a.rows[0][4]).into()),
            ("simple_a_b1_diff", cell_num(&sp_sa.rows[0][0]).into()),
            ("simple_a_b1_se", cell_num(&sp_sa.rows[0][1]).into()),
            ("simple_a_b1_df", cell_num(&sp_sa.rows[0][3]).into()),
        ],
    );
    assert_close(cell_p(&sp_sa.rows[0][5]), (4.0 * cell_p(&sp_sa.rows[0][4])).min(1.0), 1e-12, "SP A|B m=4");
    let mut ids = BTreeMap::new();
    for rec in &res_sp.pairwise_comparisons {
        for (id, lbl) in [(rec.group_a, &rec.label_a), (rec.group_b, &rec.label_b)] {
            if let Some(prev) = ids.insert(id, lbl.clone()) {
                assert_eq!(&prev, lbl);
            }
        }
    }
}

fn assert_reml_kr_simple_effects() {
    let reml_pts: [(usize, usize, usize, f64); 22] = [
        (0, 0, 0, 1.32742922414),
        (1, 0, 0, 7.72378701262),
        (2, 0, 0, 14.870449977),
        (3, 0, 0, 17.0846100697),
        (0, 0, 1, 9.15514528219),
        (1, 0, 1, 16.0580779843),
        (2, 0, 1, 17.5530994472),
        (3, 0, 1, 18.4819265185),
        (0, 1, 0, 3.17577657773),
        (2, 1, 0, 16.4688981569),
        (3, 1, 0, 19.4317765925),
        (0, 1, 1, 16.4809257407),
        (1, 1, 1, 21.1328192591),
        (2, 1, 1, 23.3329906383),
        (3, 1, 1, 29.1442957642),
        (0, 2, 0, 6.59742057388),
        (1, 2, 0, 9.64005941204),
        (2, 2, 0, 17.8416270819),
        (3, 2, 0, 20.4326503107),
        (0, 2, 1, 22.7186115528),
        (1, 2, 1, 28.7384301024),
        (2, 2, 1, 30.768794662),
    ];
    let mut g_reml = GroupedTable::new(SubcolumnMode::RawReplicates(4), 3, 2).unwrap();
    for (s, c, r, y) in reml_pts {
        g_reml.data_sets[c].cells[r][s] = Cell::number(y);
    }
    let res_reml = run_kind(
        &DataSheet::new("rml", "RML", TableArchetype::Grouped(g_reml)).unwrap(),
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            fit_reml_on_missing: true,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::TukeyHsd,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let r_a = tab_by_id(&res_reml, "multiple-comparisons-factor-a");
    let r_ab = tab_by_id(&res_reml, "multiple-comparisons-simple-a-within-b");
    MIXED_REML_AND_ANOVA.assert_case(
        "split_plot_reml_kr_marginal_and_simple",
        &[
            ("marg_a_diff", cell_num(&r_a.rows[0][0]).into()),
            ("marg_a_se", cell_num(&r_a.rows[0][1]).into()),
            ("marg_a_df", cell_num(&r_a.rows[0][3]).into()),
            ("simple_a_t3_diff", cell_num(&r_ab.rows[2][0]).into()),
            ("simple_a_t3_se", cell_num(&r_ab.rows[2][1]).into()),
            ("simple_a_t3_df", cell_num(&r_ab.rows[2][3]).into()),
        ],
    );
}

fn assert_cb084_one_way_fwer_unified_alpha() -> DataSheet {
    let sh65 = col_sheet(
        "rv65",
        &[("Ctrl", &[10.0, 10.4, 9.6, 10.2, 9.8]), ("D1", &[10.8, 11.2, 10.4, 11.0, 10.6]), ("D2", &[14.0, 14.4, 13.6, 14.2, 13.8])],
    );
    for (ow_m, mult_m) in [
        (OneWayMethod::OrdinaryAnova, MultiplicityMethod::TukeyHsd),
        (OneWayMethod::OrdinaryAnova, MultiplicityMethod::Bonferroni),
        (OneWayMethod::OrdinaryAnova, MultiplicityMethod::Dunnett { control_column: 0 }),
        (OneWayMethod::BrownForsytheAndWelch, MultiplicityMethod::GamesHowell),
        (OneWayMethod::BrownForsytheAndWelch, MultiplicityMethod::DunnettT3),
    ] {
        let mk = |thr| {
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: ow_m,
                compute_effect_sizes: true,
                multiplicity: MultiplicitySpec {
                    method: mult_m,
                    threshold: thr,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            })
        };
        let (r95a, r95b, r99) = (
            run_kind_conf(&sh65, mk(0.05), 95.0).unwrap(),
            run_kind_conf(&sh65, mk(0.001), 95.0).unwrap(),
            run_kind_conf(&sh65, mk(0.05), 99.0).unwrap(),
        );
        let get_ci = |r: &curvebook_doc::ResultSheet| {
            let t = tab_by_id(r, "multiple-comparisons");
            let c = t.column_headers.iter().position(|h| h.contains("CI")).unwrap();
            cell_ci_finite(&t.rows[0][c])
        };
        let (c1, c2, c99) = (get_ci(&r95a), get_ci(&r95b), get_ci(&r99));
        assert_approx_eq(c1.0, c2.0, 1e-13, 1e-13, "FWER CI tracks confidence level");
        assert!((c99.1 - c99.0) > (c1.1 - c1.0) + 1e-4);
        assert_eq!(r95a.pairwise_comparisons[0].significant, r95b.pairwise_comparisons[0].significant);

        // At 90% confidence with show_significance_stars enabled, every row's Raw P stars, Adjusted P stars, Significant flag, and CI-excludes-zero agree.
        let r90 = run_kind_conf_stars(&sh65, mk(0.05), 90.0).unwrap();
        let tab90 = tab_by_id(&r90, "multiple-comparisons");
        let ci_col = tab90.column_headers.iter().position(|h| h.contains("CI")).unwrap();
        for (row_idx, row) in tab90.rows.iter().enumerate() {
            let (lo, hi) = cell_ci_finite(&row[ci_col]);
            let ci_excludes_zero = lo > 0.0 || hi < 0.0;
            let ResultCell::Boolean(sig_flag) = row[7] else { panic!("missing Significant bool") };
            let adj_sig = cell_p_stars(&row[5]).1 != "ns";
            let raw_sig = cell_p_stars(&row[4]).1 != "ns";
            assert_eq!(sig_flag, ci_excludes_zero, "{ow_m:?}/{mult_m:?} row {row_idx} flag vs 90% CI");
            assert_eq!(adj_sig, sig_flag, "{ow_m:?}/{mult_m:?} row {row_idx} adj stars vs flag");
            if !sig_flag {
                assert!(!raw_sig || cell_p(&row[4]) <= 0.10, "raw stars use unified alpha=0.10");
            }
        }
    }
    sh65
}

#[test]
fn audit_ls_means_simple_effects_ci_confidence_and_dunnett_covariance() {
    assert_unbalanced_ls_means_and_split_plot();
    assert_reml_kr_simple_effects();
    // 3. CB-084 unified alpha contract: FWER / None post-hoc ties stars, Significant, and CIs to
    //    confidence.alpha() across 90%/95%/99% while FDR Q (threshold) remains decoupled.
    let sh65 = assert_cb084_one_way_fwer_unified_alpha();

    // CB-084 Example 1: One-way ANOVA at 90% confidence, no adjustment -> A vs B (P = 0.0539) has * stars,
    // Significant = true, and 90% CI excluding zero.
    let cb084_ex1 = col_sheet(
        "cb084-ex1",
        &[
            ("A", &[8.0, 10.0, 12.5, 9.0, 11.0]),
            ("B", &[13.0, 9.5, 16.0, 12.0, 15.5, 11.0, 14.0, 13.0]),
            ("C", &[9.0, 8.5, 10.0, 8.0]),
            ("D", &[14.0, 19.0, 10.0, 15.0, 9.5, 16.5]),
        ],
    );
    let mult_none = MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() };
    let ord_none = OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, multiplicity: mult_none, ..Default::default() };
    let r_ex1 = run_kind_conf_stars(&cb084_ex1, AnalysisKind::OneWayAnova(ord_none), 90.0).unwrap();
    let t_ex1 = tab_by_id(&r_ex1, "multiple-comparisons");
    assert_eq!(t_ex1.row_labels[0], "A vs. B");
    assert_eq!(cell_p_stars(&t_ex1.rows[0][4]).1, "*");
    assert_eq!(cell_p_stars(&t_ex1.rows[0][5]).1, "*");
    assert_eq!(t_ex1.rows[0][7], ResultCell::Boolean(true));
    let (ex1_lo, ex1_hi) = cell_ci_finite(&t_ex1.rows[0][6]);
    assert!(ex1_hi < 0.0 && ex1_lo < ex1_hi);

    // FDR threshold Q stays independent of confidence level.
    let fdr_q01 = run_kind_conf_stars(
        &sh65,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, threshold: 0.001, ..MultiplicitySpec::default() },
            ..Default::default()
        }),
        90.0,
    )
    .unwrap();
    let t_fdr = tab_by_id(&fdr_q01, "multiple-comparisons");
    assert_eq!(t_fdr.rows[0][7], ResultCell::Boolean(false));
    assert_eq!(cell_p_stars(&t_fdr.rows[0][4]).1, "ns");
    assert_eq!(cell_p_stars(&t_fdr.rows[0][5]).1, "ns");

    // 4. Factorial Dunnett asymmetric levels (RV-66), simple-effects m=9 & 4x2 SNK step-down (RV-71), REML Dunnett & SMM fallback (RV-72).
    let dun2 = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::Dunnett { control_column: 2 },
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..Default::default()
    });
    let r32 = run_kind(&build_grouped_grid("g32", 3, 2, 3), dun2.clone()).unwrap();
    assert!(r32.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a") && !r32.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-b"));
    let r23 = run_kind(&build_grouped_grid("g23", 2, 3, 3), dun2.clone()).unwrap();
    assert!(!r23.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a") && r23.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-b"));
    let r33 = run_kind(&build_grouped_grid("g33", 3, 3, 3), dun2).unwrap();
    assert!(r33.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a") && !r33.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-b"));
    assert!(matches!(
        run_kind(
            &build_grouped_grid("g32e", 3, 2, 3),
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 5 },
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            })
        ),
        Err(StatsError::InvalidParameter { name: "control_column", .. })
    ));

    let sh33 = build_grouped_grid("se33", 3, 3, 4);
    let r_b = run_kind(
        &sh33,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Bonferroni,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let tb = tab_by_id(&r_b, "multiple-comparisons-simple-a-within-b");
    assert_eq!(tb.rows.len(), 9);
    assert!(tb.footnotes.iter().any(|f| f.contains("9 simple-effect")));
    assert_approx_eq(cell_p(&tb.rows[0][5]), (9.0 * cell_p(&tb.rows[0][4])).min(1.0), 1e-12, 1e-10, "3x3 Bonf m=9");
    let r_tuk = run_kind(
        &sh33,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::TukeyHsd,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let tt = tab_by_id(&r_tuk, "multiple-comparisons-simple-a-within-b");
    assert_approx_eq(
        cell_p(&tt.rows[0][5]),
        max_studentized_range_sf(cell_num(&tt.rows[0][2]), 3, 3, cell_num(&tt.rows[0][3])).unwrap(),
        1e-12,
        1e-10,
        "3x3 Tukey m=3,k=3",
    );

    let diffs = [4.0, 2.2, 1.1, 0.25];
    let sh42 = grouped_sheet_fill("g42", 2, 4, 4, |c, r, s| Some(10.0 + if c == 1 { diffs[r] } else { 0.0 } + [-0.6, -0.2, 0.2, 0.6][s]));
    let r_snk = run_kind(
        &sh42,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::NewmanKeuls,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let r_t42 = run_kind(
        &sh42,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::TukeyHsd,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let (tsnk, tt42) = (tab_by_id(&r_snk, "multiple-comparisons-simple-b-within-a"), tab_by_id(&r_t42, "multiple-comparisons-simple-b-within-a"));
    assert_approx_eq(cell_p(&tsnk.rows[0][5]), cell_p(&tt42.rows[0][5]), 1e-12, 1e-10, "SNK rank0");
    assert!(cell_p(&tsnk.rows[3][5]) < cell_p(&tt42.rows[3][5]) - 0.05);

    // RV-72: missing-cell REML Dunnett exact covariance & non-factorizable SMM fallback.
    let mut g_d = GroupedTable::new(SubcolumnMode::RawReplicates(8), 2, 3).unwrap();
    for (s, &(y0, y1)) in
        [(10.0, 12.0), (10.5, 12.8), (9.6, 11.4), (10.2, 12.1), (9.9, 11.9), (10.3, 12.3), (9.7, 11.6), (10.1, 12.0)].iter().enumerate()
    {
        (g_d.data_sets[0].cells[0][s], g_d.data_sets[1].cells[0][s]) = (Cell::number(y0), Cell::number(y1));
    }
    for (s, &(y0, y1)) in [(11.3, 13.4), (10.7, 12.7)].iter().enumerate() {
        (g_d.data_sets[0].cells[1][s], g_d.data_sets[1].cells[1][s]) = (Cell::number(y0), Cell::number(y1));
    }
    for (s, &y0) in [11.2, 10.6].iter().enumerate() {
        g_d.data_sets[0].cells[2][s] = Cell::number(y0);
    }
    let rd = run_kind(
        &DataSheet::new("gd", "GD", TableArchetype::Grouped(g_d)).unwrap(),
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            residual_covariance: ResidualCovariance::Unstructured,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let td = tab_by_id(&rd, "multiple-comparisons-factor-a");
    let naive_p = dunnett_two_sided_p_loadings(
        cell_num(&td.rows[0][2]).abs(),
        cell_num(&td.rows[0][3]).min(cell_num(&td.rows[1][3])),
        &[std::f64::consts::FRAC_1_SQRT_2; 2],
    )
    .unwrap();
    assert!((cell_p(&td.rows[0][5]) - naive_p).abs() > 1e-4);

    let g_nf = grouped_sheet_fill("gnf", 2, 4, 3, |c, r, s| {
        let j = (s as f64 - 1.0) * 0.4;
        match (r, c) {
            (0, 0) => Some(10.0 + j),
            (0, 1) => Some(11.0 + j),
            (1, 0) => Some(14.0 + j),
            (2, 1) => Some(15.5 + j),
            (3, 0) => Some(13.0 + j),
            (3, 1) => Some(14.0 + j),
            _ => None,
        }
    });
    let rnf = run_kind(
        &g_nf,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            ss_type: SumOfSquaresType::TypeIII,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let tnf = tab_by_id(&rnf, "multiple-comparisons-factor-a");
    assert!(tnf.footnotes.iter().any(|n| n.contains("Studentized Maximum Modulus")));
    let (t_nf, df_nf, se_nf) = (cell_num(&tnf.rows[0][2]), cell_num(&tnf.rows[0][3]), cell_num(&tnf.rows[0][1]));
    let (ci_lo, ci_hi) = cell_ci_finite(&tnf.rows[0][6]);
    assert_approx_eq(cell_p(&tnf.rows[0][4]), student_t_two_sided_p(t_nf, df_nf).unwrap(), 1e-12, 1e-10, "SMM raw p");
    assert_approx_eq(
        cell_p(&tnf.rows[0][5]),
        max_studentized_range_sf(std::f64::consts::SQRT_2 * t_nf.abs(), 3, 2, df_nf).unwrap(),
        1e-12,
        1e-10,
        "SMM adj p",
    );
    let smm_c = max_studentized_range_isf(0.05, 3, 2, df_nf).unwrap() * std::f64::consts::FRAC_1_SQRT_2;
    assert!(smm_c > student_t_two_sided_isf(0.05, df_nf).unwrap());
    assert_approx_eq(0.5 * (ci_hi - ci_lo), smm_c * se_nf, 1e-12, 1e-10, "SMM CI half-width");
}
#[test]
fn anova_aud05_capacity_dense_allocation_and_mv_factorial_guards() {
    // AUD-05-13: Factorial interaction expansion & REML design column caps.
    for (id, n_fac, n_rows, n_lvls, order) in [("mv25", 25_usize, 30_usize, 2_usize, 25_usize), ("mv200", 200, 20, 10, 2)] {
        let mut mv = MultipleVariablesTable::new(n_fac + 1, n_rows).unwrap();
        mv.variables[0].lock_role(VariableRole::Continuous);
        mv.variables[0].cells = (0..n_rows).map(|r| Cell::number(1.0 + (r as f64) * 0.5)).collect();
        for (f, var) in mv.variables.iter_mut().enumerate().skip(1) {
            var.lock_role(VariableRole::Categorical);
            var.cells = (0..n_rows).map(|r| Cell::text(format!("L{}", if n_lvls == 2 { (r >> (f % 4)) & 1 } else { (r + f) % n_lvls }))).collect();
        }
        let sh = DataSheet::new(id, id, TableArchetype::MultipleVariables(mv)).unwrap();
        let spec = FactorialAnovaSpec {
            response_column: Some(0),
            multifactor_columns: (1..=n_fac).collect(),
            max_interaction_order: order,
            ..Default::default()
        };
        assert!(matches!(
            run_kind(&sh, AnalysisKind::FactorialAnova(spec)),
            Err(StatsError::InvalidParameter { name: "factorial_terms" | "factorial_design_columns", .. })
        ));
    }
    let obs25 = FactorialObservations {
        factor_names: (0..25).map(|i| format!("F{i}")).collect(),
        factor_levels: vec![vec!["A".into(), "B".into()]; 25],
        rows: (0..30).map(|r| ((0..25).map(|f| (r + f) % 2).collect(), r as f64)).collect(),
    };
    assert!(matches!(
        fit_factorial_anova(&obs25, 25, SumOfSquaresType::TypeIII),
        Err(StatsError::InvalidParameter { name: "factorial_terms" | "factorial_design_columns", .. })
    ));
    let reml_both = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
        mixed_effects_reml: true,
        ..Default::default()
    });
    assert!(matches!(
        run_kind(&grouped_sheet_fill("g-big", 60, 100, 1, |c, r, _| Some((r + c) as f64)), reml_both.clone()),
        Err(StatsError::InvalidParameter { name: "factorial_design_columns", .. })
    ));

    // AUD-05-15: Checked dense matrix allocations across RM two-way sphericity, multi-VC REML, and nested ANOVA.
    let rm_big: Vec<Vec<Vec<f64>>> = (0..2).map(|s| (0..101).map(|r| (0..100).map(|c| (r + c + s) as f64).collect()).collect()).collect();
    assert!(matches!(
        fit_rm_two_way_anova(&rm_big, "A", "B", RepeatedMeasuresDesign::BothFactorsMatched),
        Err(StatsError::Math(MathError::InvalidParameter { name: "matrix_elements", .. }))
    ));
    assert!(matches!(
        run_kind(&grouped_sheet_fill("g-mvc", 3, 500, 7, |c, r, s| Some((r + c + s) as f64)), reml_both),
        Err(StatsError::Math(MathError::InvalidParameter { name: "matrix_elements", .. }))
    ));
    let mut n_big = curvebook_doc::NestedTable::new(1_000, 2, 51).unwrap();
    for (g, grp) in n_big.groups.iter_mut().enumerate() {
        for (r, row) in grp.cells.iter_mut().enumerate() {
            (row[0], row[1]) = (Cell::number((g + r) as f64), Cell::number((g + r + 1) as f64));
        }
    }
    assert!(matches!(nested_one_way_anova(&n_big, false), Err(StatsError::Math(MathError::InvalidParameter { name: "matrix_elements", .. }))));

    // AUD-05-43: MV factorial rejects RM/REML/Unstructured and duplicate/overlapping factor columns.
    let mv_sh = mv_cells_sheet(
        "mv-fac",
        &[
            ("Y", Some(VariableRole::Continuous), &[10.1, 10.5, 14.2, 14.8, 12.0, 12.6, 19.1, 19.7].map(Cell::number)),
            ("A", Some(VariableRole::Categorical), &["A0", "A0", "A0", "A0", "A1", "A1", "A1", "A1"].map(Cell::text)),
            ("B", Some(VariableRole::Categorical), &["B0", "B0", "B1", "B1", "B0", "B0", "B1", "B1"].map(Cell::text)),
        ],
    );
    let base = FactorialAnovaSpec { response_column: Some(0), multifactor_columns: vec![1, 2], ..Default::default() };
    for bad in [
        FactorialAnovaSpec { repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched, ..base.clone() },
        FactorialAnovaSpec { mixed_effects_reml: true, ..base.clone() },
        FactorialAnovaSpec { residual_covariance: ResidualCovariance::Unstructured, ..base.clone() },
    ] {
        assert!(matches!(run_kind(&mv_sh, AnalysisKind::FactorialAnova(bad)), Err(StatsError::IncompatibleAnalysisSpec { .. })));
    }
    for cols in [vec![1, 1], vec![0, 1]] {
        assert!(matches!(
            run_kind(&mv_sh, AnalysisKind::FactorialAnova(FactorialAnovaSpec { multifactor_columns: cols, ..base.clone() })),
            Err(StatsError::InvalidParameter { name: "multifactor_columns", .. })
        ));
    }
    assert!(scalar(&run_kind(&mv_sh, AnalysisKind::FactorialAnova(base)).unwrap(), "A: F") > 0.0);
}
#[test]
fn anova_aud05_reml_empty_cells_stationarity_and_picomolar_scale() {
    // AUD-05-17 (Searle 1987): 3x3 pure-interaction empty cell (2,2) Type III df & relabeling invariance across all 3 REML solvers.
    let means33: [[Option<f64>; 3]; 3] = [[Some(10.0), Some(-10.0), Some(0.0)], [Some(-10.0), Some(10.0), Some(0.0)], [Some(0.0), Some(0.0), None]];
    let build33 = |perm: [usize; 3]| {
        let (mut a, mut b, mut y, mut s, mut rows) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (ao, row) in means33.iter().enumerate() {
            for (bi, &mu) in row.iter().enumerate() {
                if let Some(m) = mu {
                    for (si, &e) in [-0.012, -0.004, 0.001, 0.006, 0.009].iter().enumerate() {
                        let v = m + e + 0.002 * (si as f64 - 2.0);
                        a.push(perm[ao]);
                        b.push(bi);
                        y.push(v);
                        s.push(ao * 5 + si);
                        rows.push((vec![perm[ao], bi], v));
                    }
                }
            }
        }
        (a, b, y, s, rows)
    };
    let ((a0, b0, y0, s0, obs0), (a1, b1, y1, s1, _)) = (build33([0, 1, 2]), build33([2, 1, 0]));
    let ols = fit_factorial_anova(
        &FactorialObservations {
            factor_names: vec!["A".into(), "B".into()],
            factor_levels: vec![vec!["A0".into(), "A1".into(), "A2".into()], vec!["B0".into(), "B1".into(), "B2".into()]],
            rows: obs0,
        },
        2,
        SumOfSquaresType::TypeIII,
    )
    .unwrap();
    let ols_a = ols.terms.iter().find(|t| t.name == "A").unwrap();
    assert!(ols_a.df == 1.0 && ols_a.f_statistic.unwrap() < 1.0);

    let (x0, x1) = (sum_contrast_two_way(&a0, &b0, 3, 3), sum_contrast_two_way(&a1, &b1, 3, 3));
    let terms: &[(&str, usize, usize)] = &[("A", 1, 2), ("B", 3, 2), ("A × B", 5, 4)];
    let chk33 = |t0: &[curvebook_stats_anova::FactorialAnovaTerm], t1: &[curvebook_stats_anova::FactorialAnovaTerm], tol: f64, chk_b_p: bool| {
        assert_close(t0[0].df, 1.0, 1e-12, "df_A");
        assert_close(t0[2].df, 3.0, 1e-12, "df_AB");
        assert!(t0[0].f_statistic.unwrap() < 1.0);
        assert_approx_eq(t0[0].f_statistic.unwrap(), t1[0].f_statistic.unwrap(), tol, tol, "relabel F_A");
        if chk_b_p {
            assert_close(t0[1].df, 1.0, 1e-12, "df_B");
            assert_approx_eq(t0[0].p_value.unwrap(), t1[0].p_value.unwrap(), tol, tol, "relabel P_A");
        }
    };
    let (ri0, ri1) = (fit_random_intercept_reml(&x0, &y0, &s0, terms).unwrap(), fit_random_intercept_reml(&x1, &y1, &s1, terms).unwrap());
    chk33(&ri0.fixed_terms, &ri1.fixed_terms, 1e-6, true);
    let ((gs0, cs0), (gs1, cs1)) = (cluster_g_matrix(&s0), cluster_g_matrix(&s1));
    let (mvc0, mvc1) = (
        fit_multi_vc_reml(&x0, &y0, &[("Subject", gs0, cs0)], terms).unwrap(),
        fit_multi_vc_reml(&x1, &y1, &[("Subject", gs1, cs1)], terms).unwrap(),
    );
    chk33(&mvc0.fixed_terms, &mvc1.fixed_terms, 1e-5, false);
    let tp3 = ["B0".into(), "B1".into(), "B2".into()];
    let (un0, un1) =
        (fit_unstructured_rm_reml(&x0, &y0, &s0, &b0, &tp3, terms).unwrap(), fit_unstructured_rm_reml(&x1, &y1, &s1, &b1, &tp3, terms).unwrap());
    chk33(&un0.fixed_terms, &un1.fixed_terms, 1e-4, false);

    // 2x2 empty cell (1,1): all 3 terms retained (df=0, F/P None) across all 3 solvers + finite sheet scalars.
    let (mut a22, mut b22, mut y22, mut s22) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (a, b, mu) in [(0, 0, 10.0), (0, 1, 20.0), (1, 0, 15.0)] {
        for s in 0..4 {
            a22.push(a);
            b22.push(b);
            y22.push(mu + 0.3 * s as f64);
            s22.push(a * 4 + s);
        }
    }
    let (x22, t22) = (sum_contrast_two_way(&a22, &b22, 2, 2), &[("A", 1, 1), ("B", 2, 1), ("A × B", 3, 1)][..]);
    let ri22 = fit_random_intercept_reml(&x22, &y22, &s22, t22).unwrap();
    assert_eq!((ri22.fixed_terms.len(), ri22.satterthwaite_df.len()), (3, 3));
    assert!(ri22.fixed_terms.iter().all(|t| t.df == 0.0 && t.f_statistic.is_none() && t.p_value.is_none()));
    assert!(ri22.kenward_roger_df.iter().all(|v| v.is_nan()));
    let (gs22, cs22) = cluster_g_matrix(&s22);
    let mvc22 = fit_multi_vc_reml(&x22, &y22, &[("Subject", gs22, cs22)], t22).unwrap();
    let un22 = fit_unstructured_rm_reml(&x22, &y22, &s22, &b22, &["B0".into(), "B1".into()], t22).unwrap();
    assert!(
        mvc22.fixed_terms.len() == 3
            && un22.fixed_terms.len() == 3
            && mvc22.fixed_terms[2].f_statistic.is_none()
            && un22.fixed_terms[2].f_statistic.is_none()
    );
    let sh22 = grouped_sheet_fill("g22", 2, 2, 4, |c, r, s| match (r, c) {
        (0, 0) => Some(10.0 + 0.3 * s as f64),
        (0, 1) => Some(20.0 + 0.3 * s as f64),
        (1, 0) => Some(15.0 + 0.3 * s as f64),
        _ => None,
    });
    let res22 = run_kind(
        &sh22,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            fit_reml_on_missing: true,
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(res22.scalars.iter().all(|s| s.value.is_finite()));

    // AUD-05-41 (Gilmour, Thompson & Cullis 1995): AI+EM stationarity guard & 1e-4 scale invariance on ill-conditioned multi-VC design.
    let subj_eff = [-120.0, -85.0, -40.0, -10.0, 15.0, 45.0, 80.0, 115.0];
    let (mut ai, mut bi, mut cs, mut csa, mut csb, mut yi) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (s, &se) in subj_eff.iter().enumerate() {
        for a in 0..2_usize {
            for b in 0..3_usize {
                if (s == 1 && a == 1 && b == 2) || (s == 6 && a == 0 && b == 1) {
                    continue;
                }
                let sa = if a == 0 { -0.02 } else { 0.02 } * (s as f64 - 3.5);
                let sb = (b as f64 - 1.0) * ((s % 4) as f64 - 1.5) * 2.5;
                ai.push(a);
                bi.push(b);
                cs.push(s);
                csa.push(s * 2 + a);
                csb.push(s * 3 + b);
                yi.push(50.0 + se + 4.0 * a as f64 + 3.0 * b as f64 + sa + sb + (((s * 11 + a * 5 + b * 3 + s * a * b) % 7) as f64 - 3.0) * 0.4);
            }
        }
    }
    let (xm, m_terms) = (sum_contrast_two_way(&ai, &bi, 2, 3), &[("A", 1, 1), ("B", 2, 2), ("A × B", 4, 2)][..]);
    let ((g_s, n_s), (g_sa, n_sa), (g_sb, n_sb)) = (cluster_g_matrix(&cs), cluster_g_matrix(&csa), cluster_g_matrix(&csb));
    let fit_ill = fit_multi_vc_reml(
        &xm,
        &yi,
        &[("Subject", g_s.clone(), n_s), ("Subject × A", g_sa.clone(), n_sa), ("Subject × B", g_sb.clone(), n_sb)],
        m_terms,
    )
    .unwrap();
    assert!(fit_ill.converged && fit_ill.reml_log_lik.is_finite() && fit_ill.sigma2_error > 0.0 && fit_ill.variance_components[0].1 > 1000.0);
    let yi_sc: Vec<f64> = yi.iter().map(|&v| v * 1e-4).collect();
    let fit_sc = fit_multi_vc_reml(&xm, &yi_sc, &[("Subject", g_s, n_s), ("Subject × A", g_sa, n_sa), ("Subject × B", g_sb, n_sb)], m_terms).unwrap();
    assert!(fit_sc.converged);
    for (t0, t1) in fit_ill.fixed_terms.iter().zip(&fit_sc.fixed_terms) {
        assert_approx_eq(t0.f_statistic.unwrap(), t1.f_statistic.unwrap(), 1e-4, 1e-4, "Multi-VC scale F");
    }

    // AUD-05-24: Picomolar (1e-11) scale invariance for multi-VC REML & nested ICC / % variance.
    let (sc, se6) = (1e-11_f64, [-3.0, -1.8, -0.6, 0.7, 1.9, 2.8]);
    let mk_rm = |k: f64| {
        grouped_sheet_fill("rm-p", 2, 2, 6, |c, r, s| {
            Some((10.0 + se6[s] + 1.5 * r as f64 + 2.0 * c as f64 + 0.15 * (((s + r + c) % 3) as f64 - 1.0)) * k)
        })
    };
    let rm_k = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
        mixed_effects_reml: true,
        ..Default::default()
    });
    let (rm_u, rm_p) = (run_kind(&mk_rm(1.0), rm_k.clone()).unwrap(), run_kind(&mk_rm(sc), rm_k).unwrap());
    assert!(scalar(&rm_u, "REML ICC") > 0.5);
    assert_approx_eq(scalar(&rm_p, "REML ICC"), scalar(&rm_u, "REML ICC"), 1e-5, 1e-5, "picomolar multi-VC ICC");
    let vc_tab = tab_by_id(&rm_p, "mixed-reml");
    let pct_c = vc_tab.column_headers.iter().position(|h| h == "% of total").unwrap();
    assert_approx_eq(vc_tab.rows.iter().map(|r| cell_num(&r[pct_c])).sum(), 100.0, 1e-4, 1e-4, "picomolar multi-VC %");

    let n_base = [[[10.0, 10.2, 9.8], [13.0, 13.1, 12.9], [16.0, 16.2, 15.8]], [[20.0, 20.1, 19.9], [23.0, 23.2, 22.8], [26.0, 26.1, 25.9]]];
    let mk_n = |k: f64| {
        let s: [[[f64; 3]; 3]; 2] = n_base.map(|g| g.map(|b| b.map(|v| v * k)));
        nested_sheet("np", &[("C", &[&s[0][0], &s[0][1], &s[0][2]]), ("D", &[&s[1][0], &s[1][1], &s[1][2]])])
    };
    let n_k = AnalysisKind::NestedComparison(NestedAnalysisSpec::default());
    let (n_u, n_p) = (run_kind(&mk_n(1.0), n_k.clone()).unwrap(), run_kind(&mk_n(sc), n_k).unwrap());
    assert_approx_eq(scalar(&n_p, "ICC (subcluster)"), scalar(&n_u, "ICC (subcluster)"), 1e-5, 1e-5, "picomolar nested ICC");
    assert_approx_eq(tab_by_id(&n_p, "variance-components").rows.iter().map(|r| cell_num(&r[2])).sum(), 100.0, 1e-4, 1e-4, "picomolar nested %");
}
#[test]
fn anova_aud05_nested_gls_posthoc_t_summary_and_lazy_p() {
    // AUD-05-19 & AUD-05-20: Simpson-reversal unbalanced nested table uses REML GLS (not raw pooled means).
    let u0a = &[99.6, 100.4, 99.8, 100.2, 100.1, 99.9, 100.3, 99.7, 100.0, 100.0][..];
    let u = [&[9.8, 10.2][..], &[69.8, 70.2], &[69.9, 70.1], &[89.7, 90.3], &[89.9, 90.1]];
    let g2: &[(&str, &[&[f64]])] = &[("G0", &[u0a, u[0]]), ("G1", &[u[1], u[2]])];
    let r2 = nested_one_way_anova(&nested_table(g2), true).unwrap();
    let t2 = r2.t_nested.unwrap();
    assert!(t2 < 0.0);
    assert_approx_eq(t2 * t2, r2.f_among_groups, 1e-9, 1e-9, "t_nested^2 == F");
    let n_sp = |two_g, method| {
        AnalysisKind::NestedComparison(NestedAnalysisSpec {
            two_group_t_test: two_g,
            multiplicity: MultiplicitySpec { method, threshold: 0.05, report_confidence_intervals: true, control_column: None, selected_pairs: None },
            ..Default::default()
        })
    };
    let out2 = run_kind(&nested_sheet("ns2", g2), n_sp(true, MultiplicityMethod::None)).unwrap();
    let (md, se) = (scalar(&out2, "Mean difference"), scalar(&out2, "SE of difference"));
    assert!(md < -14.0 && md > -16.0);
    assert_approx_eq(scalar(&out2, "Nested t"), md / se, 1e-8, 1e-8, "Nested t == md/se");

    let sh3 = nested_sheet("ns3", &[("G0", &[u0a, u[0]]), ("G1", &[u[1], u[2]]), ("G2", &[u[3], u[4]])]);
    let g01 = cell_num(&tab_by_id(&run_kind(&sh3, n_sp(false, MultiplicityMethod::TukeyHsd)).unwrap(), "multiple-comparisons").rows[0][0]);
    assert!(g01 < -14.0 && g01 > -16.0);
    for bad in [MultiplicityMethod::GamesHowell, MultiplicityMethod::TamhaneT2, MultiplicityMethod::DunnettT3, MultiplicityMethod::DunnRankSum] {
        assert!(matches!(run_kind(&sh3, n_sp(false, bad)), Err(StatsError::IncompatibleAnalysisSpec { .. })));
    }

    // AUD-05-20: sigma_u^2 == 0 exact REML df=3.0 (not Welch 2.0), m_g=1 inherits REML df > 3.5, Nakagawa-Schielzeth (2013) R^2.
    let out_zu = run_kind(
        &nested_sheet(
            "nzu",
            &[
                ("Low", &[&[10.0, 12.0, 8.0, 11.0, 9.0], &[9.5, 11.5, 8.5, 10.5, 10.0]]),
                ("Mid", &[&[15.0, 17.0, 13.0, 16.0, 14.0], &[14.5, 16.5, 13.5, 15.5, 15.0]]),
                ("High", &[&[20.0, 22.0, 18.0, 21.0, 19.0], &[19.5, 21.5, 18.5, 20.5, 20.0]]),
            ],
        ),
        n_sp(false, MultiplicityMethod::TukeyHsd),
    )
    .unwrap();
    assert_close(scalar(&out_zu, "Subcluster variance"), 0.0, 1e-10, "sigma_u^2 == 0");
    let zu_df = scalar(&out_zu, "Group denominator df");
    assert_close(zu_df, 3.0, 1e-6, "REML df = c - g = 3");
    for row in &tab_by_id(&out_zu, "multiple-comparisons").rows {
        assert_close(cell_num(&row[3]), zu_df, 1e-6, "pair uses exact REML df");
    }
    let out_m1 = run_kind(
        &nested_sheet(
            "nm1",
            &[
                ("Single", &[&[10.0, 11.0, 9.0, 10.5, 9.5]]),
                ("M1", &[&[15.0, 16.0, 14.0, 15.5, 14.5], &[15.2, 16.2, 14.2, 15.7, 14.7], &[14.8, 15.8, 13.8, 15.3, 14.3]]),
                ("M2", &[&[20.0, 21.0, 19.0, 20.5, 19.5], &[20.2, 21.2, 19.2, 20.7, 19.7], &[19.8, 20.8, 18.8, 20.3, 19.3]]),
            ],
        ),
        n_sp(false, MultiplicityMethod::TukeyHsd),
    )
    .unwrap();
    assert!(cell_num(&tab_by_id(&out_m1, "multiple-comparisons").rows[0][3]) > 3.5);

    let out_tr = run_kind(
        &nested_sheet(
            "ntr",
            &[
                ("D1", &[&[10.0, 10.4, 9.6], &[14.0, 14.3, 13.7], &[12.0, 12.2, 11.8]]),
                ("D2", &[&[15.0, 15.4, 14.6], &[19.0, 19.3, 18.7], &[17.0, 17.2, 16.8]]),
                ("D3", &[&[20.0, 20.4, 19.6], &[24.0, 24.3, 23.7], &[22.0, 22.2, 21.8]]),
            ],
        ),
        n_sp(false, MultiplicityMethod::LinearTrend),
    )
    .unwrap();
    let tr_tab = tab_by_id(&out_tr, "linear-trend");
    let r2_c = tr_tab.column_headers.iter().position(|h| h == "R squared").unwrap();
    let exp_r2 = (50.0 / 3.0) / ((50.0 / 3.0) + scalar(&out_tr, "Subcluster variance") + scalar(&out_tr, "Residual variance"));
    assert_approx_eq(cell_num(&tr_tab.rows[0][r2_c]), exp_r2, 1e-4, 1e-4, "Nakagawa-Schielzeth marginal R^2");

    // AUD-05-57 (part 4): Nested two_group_t_test emits 90% CI scalars & nested-t-summary tab; AUD-05-59 (part 1): exact f_sf.
    let out_nt = run_kind_conf(
        &nested_sheet(
            "ntci",
            &[
                ("Control", &[&[10.0, 10.4, 9.6], &[11.2, 11.5, 10.9], &[10.5, 10.8, 10.2]]),
                ("Treated", &[&[15.0, 15.3, 14.7], &[16.1, 16.4, 15.8], &[15.6, 15.9, 15.3]]),
            ],
        ),
        n_sp(true, MultiplicityMethod::None),
        90.0,
    )
    .unwrap();
    let (d, s, df, lo, hi) = (
        scalar(&out_nt, "Mean difference"),
        scalar(&out_nt, "SE of difference"),
        scalar(&out_nt, "Group denominator df"),
        scalar(&out_nt, "90% CI lower"),
        scalar(&out_nt, "90% CI upper"),
    );
    let tc = student_t_two_sided_isf(0.10, df).unwrap();
    assert_approx_eq(scalar(&out_nt, "Nested t"), d / s, 1e-9, 1e-9, "nested-t t");
    assert_approx_eq(lo, d - tc * s, 1e-9, 1e-9, "nested-t 90% lo");
    assert_approx_eq(hi, d + tc * s, 1e-9, 1e-9, "nested-t 90% hi");
    let st = tab_by_id(&out_nt, "nested-t-summary");
    assert_eq!(st.row_labels, vec!["Control - Treated"]);
    let (tlo, thi) = cell_ci_finite(&st.rows[0][5]);
    assert_approx_eq(tlo, lo, 1e-12, 1e-12, "tab CI lo");
    assert_approx_eq(thi, hi, 1e-12, 1e-12, "tab CI hi");

    let tab3 = nested_table(&[
        ("A", &[&[10.0, 10.5, 9.5], &[12.0, 12.2, 11.8]]),
        ("B", &[&[15.0, 15.4, 14.6], &[17.5, 17.8, 17.2]]),
        ("C", &[&[21.0, 21.3, 20.7], &[23.0, 23.1, 22.9]]),
    ]);
    for df_m in [MixedModelDfMethod::KenwardRoger, MixedModelDfMethod::Satterthwaite] {
        let r = nested_one_way_anova_with_df_method(&tab3, false, df_m).unwrap();
        let adf2 = if df_m == MixedModelDfMethod::KenwardRoger { r.df2_groups_kenward_roger } else { r.df2_groups_satterthwaite };
        assert_approx_eq(r.p_among_groups, f_sf(r.f_among_groups, r.df1_groups, adf2).unwrap(), 1e-10, 1e-10, "nested f_sf");
    }
}
fn run_ow_rm(sh: &DataSheet, gg: bool, mult: MultiplicityMethod, cov: ResidualCovariance) -> curvebook_doc::ResultSheet {
    run_kind(
        sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures,
            sphericity_correction: if gg {
                curvebook_doc::RmSphericityCorrection::GreenhouseGeisser
            } else {
                curvebook_doc::RmSphericityCorrection::None
            },
            residual_covariance: cov,
            multiplicity: MultiplicitySpec {
                method: mult,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap()
}
#[test]
fn anova_aud05_rm_posthoc_and_effect_sizes() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // AUD-05-18 & AUD-05-55 (Steiger 2004): Zero within-error CIs are None; multi-way zero-other-SS keeps eta^2 CI None.
    let z_ow = ordinary_one_way_anova(&[("A", &[10.0; 3]), ("B", &[20.0; 3])], conf).unwrap();
    assert!(z_ow.f_statistic.is_infinite() && z_ow.f_statistic.is_sign_positive() && z_ow.p_value == 0.0);
    assert!(
        z_ow.effect_sizes.eta_squared == 1.0
            && z_ow.effect_sizes.partial_eta_squared == 1.0
            && z_ow.effect_sizes.cohens_f.is_infinite()
            && z_ow.effect_sizes.cohens_f.is_sign_positive()
    );
    assert_eq!((z_ow.effect_sizes.eta_squared_ci, z_ow.effect_sizes.partial_eta_squared_ci, z_ow.effect_sizes.cohens_f_ci), (None, None, None));
    let z_dir = compute_anova_effect_sizes_for_n(150.0, 0.0, 150.0, 1.0, 4.0, 6, conf);
    assert_eq!((z_dir.eta_squared_ci, z_dir.partial_eta_squared_ci, z_dir.cohens_f_ci), (None, None, None));
    let mw_es = compute_anova_effect_sizes_for_n(40.0, 100.0, 140.0, 1.0, 36.0, 40, conf);
    assert!(mw_es.eta_squared_ci.is_none() && mw_es.partial_eta_squared_ci.is_some() && mw_es.cohens_f_ci.is_some());
    let ow_es = compute_anova_effect_sizes_for_n(40.0, 100.0, 140.0, 1.0, 36.0, 38, conf);
    assert!(ow_es.eta_squared_ci.is_some() && ow_es.eta_squared_ci == ow_es.partial_eta_squared_ci);

    // AUD-05-21: Factorial rejects LinearTrend & DunnRankSum (3x3 simple-effects Bonferroni m=9 & footnote verified above).
    let g33 = build_grouped_grid("f21", 3, 3, 3);
    for rm in [RepeatedMeasuresDesign::None, RepeatedMeasuresDesign::ColumnFactorMatched] {
        for bad in [MultiplicityMethod::LinearTrend, MultiplicityMethod::DunnRankSum] {
            let sp = FactorialAnovaSpec {
                repeated_measures: rm,
                mixed_effects_reml: rm != RepeatedMeasuresDesign::None,
                multiplicity: MultiplicitySpec {
                    method: bad,
                    threshold: 0.05,
                    report_confidence_intervals: false,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            };
            assert!(matches!(run_kind(&g33, AnalysisKind::FactorialAnova(sp)), Err(StatsError::IncompatibleAnalysisSpec { .. })));
        }
    }

    // AUD-05-22 (Maxwell & Delaney 2004): RM one-way GG=true subject-level contrasts for Tukey/Dunnett/NK/LinearTrend.
    let c1 = [10.0, 12.0, 11.0, 13.0, 9.5, 14.0, 10.5, 12.5, 11.5, 13.5];
    let d12 = [0.50, 0.54, 0.48, 0.56, 0.52, 0.51, 0.55, 0.49, 0.53, 0.55];
    let d13 = [-18.0, 15.0, -14.0, 20.0, -16.0, 17.0, -15.0, 19.0, -17.0, 14.0];
    let (c2, c3): (Vec<f64>, Vec<f64>) = (c1.iter().zip(&d12).map(|(a, d)| a + d).collect(), c1.iter().zip(&d13).map(|(a, d)| a + d).collect());
    let sh_gg = col_sheet_hint("rm-gg", ColumnDesignHint::PairedRepeatedMeasures, &[("C1", &c1), ("C2", &c2), ("C3", &c3)]);
    let m12 = d12.iter().sum::<f64>() / 10.0;
    let exp_se12 = (d12.iter().map(|&d| (d - m12).powi(2)).sum::<f64>() / 90.0).sqrt();
    for m in [MultiplicityMethod::TukeyHsd, MultiplicityMethod::Dunnett { control_column: 0 }, MultiplicityMethod::NewmanKeuls] {
        let r = run_ow_rm(&sh_gg, true, m, ResidualCovariance::CompoundSymmetry);
        let mc = tab_by_id(&r, "multiple-comparisons");
        assert_approx_eq(cell_num(&mc.rows[0][1]), exp_se12, 1e-12, 1e-12, "RM GG subject SE");
        assert!(cell_num(&mc.rows[0][3]) == 9.0 && cell_p(&mc.rows[0][4]) < 1e-6);
    }
    let r_lt = run_ow_rm(&sh_gg, true, MultiplicityMethod::LinearTrend, ResidualCovariance::CompoundSymmetry);
    let ml = d13.iter().sum::<f64>() / 10.0;
    let exp_f_lt = (ml / (d13.iter().map(|&v| (v - ml).powi(2)).sum::<f64>() / 90.0).sqrt()).powi(2);
    assert_approx_eq(scalar(&r_lt, "Linear trend F"), exp_f_lt, 1e-10, 1e-10, "RM GG LT F");
    assert_approx_eq(scalar(&r_lt, "Linear trend P"), f_sf(exp_f_lt, 1.0, 9.0).unwrap(), 1e-10, 1e-10, "RM GG LT P");
    assert_close(cell_num(&tab_by_id(&r_lt, "linear-trend").rows[0][2]), 9.0, 1e-12, "RM GG LT DFd");
    let r_sph = run_ow_rm(&sh_gg, false, MultiplicityMethod::TukeyHsd, ResidualCovariance::CompoundSymmetry);
    let mc_sph = tab_by_id(&r_sph, "multiple-comparisons");
    assert!(cell_num(&mc_sph.rows[0][3]) == 18.0 && cell_num(&mc_sph.rows[0][1]) > 2.0);

    // AUD-05-23: Newman-Keuls preserves level mean ordering when a level has an empty cell (A2, B2).
    let nk_sh =
        grouped_sheet_fill("nk-e", 3, 3, 3, |c, r, s| if r == 2 && c == 2 { None } else { Some(100.0 + 5.0 * r as f64 + [-6.0, 0.0, 6.0][s]) });
    let r_nk = run_kind(
        &nk_sh,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::NewmanKeuls,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let ta = tab_by_id(&r_nk, "multiple-comparisons-factor-a");
    let adj_nk = ta.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("adj")).unwrap();
    let (i01, i02) = (
        ta.row_labels.iter().position(|l| l.contains("Row 1") && l.contains("Row 2")).unwrap(),
        ta.row_labels.iter().position(|l| l.contains("Row 1") && l.contains("Row 3")).unwrap(),
    );
    let exp_02 = max_studentized_range_sf(cell_num(&ta.rows[i02][2]), 1, 3, cell_num(&ta.rows[i02][3])).unwrap();
    let raw_01 = max_studentized_range_sf(cell_num(&ta.rows[i01][2]), 1, 2, cell_num(&ta.rows[i01][3])).unwrap();
    let wrong_01 = max_studentized_range_sf(cell_num(&ta.rows[i01][2]), 1, 3, cell_num(&ta.rows[i01][3])).unwrap();
    let p_01 = cell_p(&ta.rows[i01][adj_nk]);
    assert_approx_eq(cell_p(&ta.rows[i02][adj_nk]), exp_02, 1e-10, 1e-10, "NK A0-A2 span 3");
    assert_approx_eq(p_01, raw_01.max(exp_02), 1e-10, 1e-10, "NK A0-A1 span 2");
    assert!((p_01 - wrong_01).abs() > 1e-4);
}
#[test]
fn anova_aud05_rm_sphericity_missing_and_summary_guards() {
    let conf = ConfidenceLevel::DEFAULT_95;
    // AUD-05-42: Missing-cell RM one-way GG=true + CompoundSymmetry emits diagnostics-only Warn & footnote.
    let rm_miss = col_sheet_opts(
        "rm-gg-m",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[
            ("T1", &[Some(10.0), Some(12.0), Some(11.0), Some(13.0), Some(9.5), Some(14.0)]),
            ("T2", &[Some(11.0), None, Some(12.2), Some(14.1), Some(10.4), Some(15.2)]),
            ("T3", &[Some(18.0), Some(15.0), Some(20.0), Some(17.0), Some(22.0), Some(16.0)]),
        ],
    );
    let r_cs = run_ow_rm(&rm_miss, true, MultiplicityMethod::None, ResidualCovariance::CompoundSymmetry);
    assert!(r_cs.scalars.iter().any(|s| s.key == "REML sigma^2 (subject)"));
    let w_cl =
        r_cs.checklist.iter().find(|c| c.status == ChecklistStatus::Warn && c.assumption == "Geisser-Greenhouse sphericity adjustment").unwrap();
    assert!(w_cl.remediation.is_none());
    assert!(tab_by_id(&r_cs, "rm-one-way-anova").footnotes.iter().any(|f| f.contains("Geisser-Greenhouse") && f.contains("CompoundSymmetry")));
    for (gg, cov) in [(false, ResidualCovariance::CompoundSymmetry), (true, ResidualCovariance::Unstructured)] {
        assert!(
            !run_ow_rm(&rm_miss, gg, MultiplicityMethod::None, cov)
                .checklist
                .iter()
                .any(|c| c.assumption == "Geisser-Greenhouse sphericity adjustment")
        );
    }

    // AUD-05-56: Zero-SE incomplete RM linear trend diverges; summary ANOVA overflow/cap guards.
    let rm_nl = col_sheet_opts(
        "rm-nl",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[
            ("C1", &[Some(10.0), Some(12.0), Some(14.0), Some(16.0), Some(18.0)]),
            ("C2", &[Some(15.0), None, Some(19.0), Some(21.0), Some(23.0)]),
            ("C3", &[Some(20.0), Some(22.0), Some(24.0), Some(26.0), Some(28.0)]),
        ],
    );
    let r_nl = run_ow_rm(&rm_nl, false, MultiplicityMethod::LinearTrend, ResidualCovariance::CompoundSymmetry);
    assert!((scalar(&r_nl, "Linear trend F") > 1e8 || scalar(&r_nl, "Linear trend F").is_infinite()) && scalar(&r_nl, "Linear trend P") < 1e-10);
    assert!(matches!(
        ordinary_one_way_from_summary(&[group_input(0, "A", 1e200, 1e200, 0.0), group_input(1, "B", 1e200, -1e200, 0.0)], conf),
        Err(StatsError::InvalidParameter { name: "group_n", .. })
    ));
    for ovf in [
        [group_input(0, "A", 10.0, 1e308, 0.0), group_input(1, "B", 10.0, -1e308, 0.0)],
        [group_input(0, "A", 10.0, 1.0, 1e200), group_input(1, "B", 10.0, 2.0, 1e200)],
    ] {
        assert!(matches!(ordinary_one_way_from_summary(&ovf, conf), Err(StatsError::Math(MathError::DomainError { .. }))));
    }

    // AUD-05-57 (parts 1-3): 2-level RM sphericity NaN/df=0 suppression & Bartlett zero-variance contract.
    let rm1 = rm_one_way_anova(&[vec![10.0, 12.5], vec![11.2, 13.4], vec![9.8, 12.1], vec![10.5, 13.0]]).unwrap();
    assert!(rm1.sphericity.mauchly_p.is_nan() && rm1.sphericity.mauchly_df == 0.0 && rm1.sphericity.greenhouse_geisser_eps == 1.0);
    let rm2_d = vec![
        vec![vec![10.0, 14.0], vec![12.0, 18.0]],
        vec![vec![11.0, 15.2], vec![13.5, 19.1]],
        vec![vec![12.0, 16.1], vec![14.2, 20.4]],
        vec![vec![13.0, 17.5], vec![15.0, 21.2]],
    ];
    let rm2 =
        fit_rm_two_way_anova_with_sphericity(&rm2_d, "A", "B", RepeatedMeasuresDesign::BothFactorsMatched, RmSphericityCorrection::None).unwrap();
    for s in [&rm2.sphericities.row, &rm2.sphericities.column, &rm2.sphericities.interaction] {
        let s = s.as_ref().unwrap();
        assert!(s.mauchly_p.is_nan() && s.mauchly_df == 0.0 && s.greenhouse_geisser_eps == 1.0);
    }
    let rm_both =
        AnalysisKind::FactorialAnova(FactorialAnovaSpec { repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched, ..Default::default() });
    assert!(
        !run_kind(&grouped_sheet_fill("rm22", 2, 2, 4, |c, r, s| Some(rm2_d[s][r][c])), rm_both.clone())
            .unwrap()
            .tabs
            .iter()
            .any(|t| t.id == "rm-sphericity")
    );
    let mut sh23 = grouped_sheet_fill("rm23", 3, 2, 4, |c, r, s| {
        Some(10.0 + 2.0 * r as f64 + 3.0 * c as f64 + 0.5 * s as f64 + ((r + c * 2 + s) % 3) as f64 * 0.2)
    });
    if let TableArchetype::Grouped(g) = &mut sh23.archetype {
        (g.row_factor_title, g.column_factor_title) = ("Row2".into(), "Col3".into());
    }
    let out23 = run_kind(&sh23, rm_both).unwrap();
    let sph23 = tab_by_id(&out23, "rm-sphericity");
    assert!(!sph23.row_labels.iter().any(|l| l == "Row2") && sph23.row_labels.iter().any(|l| l == "Col3"));

    let b1 = ordinary_one_way_anova(&[("A", &[5.0; 3]), ("B", &[5.0, 6.0, 7.0])], conf).unwrap();
    assert!(
        b1.variance_tests.bartlett_chi2.is_infinite() && b1.variance_tests.bartlett_chi2.is_sign_positive() && b1.variance_tests.bartlett_p == 0.0
    );
    let b2 = ordinary_one_way_anova(&[("A", &[5.0; 3]), ("B", &[8.0; 3])], conf).unwrap();
    assert_eq!((b2.variance_tests.bartlett_chi2, b2.variance_tests.bartlett_p), (0.0, 1.0));
}
#[test]
fn one_way_all_data_skips_empty_data_sets_but_explicit_empty_selection_fails() {
    let blank: [Option<f64>; 5] = [None; 5];
    let ctrl = [Some(10.0), Some(10.4), Some(9.7), Some(10.1), Some(9.9)];
    let mid = [Some(12.0), Some(13.1), Some(11.6), Some(12.7), Some(12.2)];
    let high = [Some(15.2), Some(14.1), Some(16.0), Some(15.5), Some(14.8)];
    let sheet =
        col_sheet_opts("blank", ColumnDesignHint::default(), &[("Blank", &blank), ("Ctrl", &ctrl), ("Mid", &mid), ("High", &high), ("Tail", &blank)]);

    // Blank leading and trailing data sets are ignored when every data set is analysed: the result
    // equals an explicit selection of the non-empty ones, and the Dunnett control keeps its
    // sheet index (1) although a blank data set precedes it.
    for method in [OneWayMethod::OrdinaryAnova, OneWayMethod::KruskalWallis] {
        for mult in [MultiplicityMethod::TukeyHsd, MultiplicityMethod::Dunnett { control_column: 1 }, MultiplicityMethod::DunnRankSum] {
            if matches!(
                (method, mult),
                (OneWayMethod::OrdinaryAnova, MultiplicityMethod::DunnRankSum) | (OneWayMethod::KruskalWallis, MultiplicityMethod::TukeyHsd)
            ) {
                continue;
            }
            let kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method,
                multiplicity: MultiplicitySpec {
                    method: mult,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            });
            let all = run_kind(&sheet, kind.clone()).unwrap_or_else(|e| panic!("{method:?}/{mult:?} all data: {e}"));
            let sel = run_kind_sel(&sheet, kind.clone(), vec![1, 2, 3]).unwrap();
            assert_eq!(all.scalars, sel.scalars, "{method:?}/{mult:?} scalars");
            assert_eq!(all.pairwise_comparisons, sel.pairwise_comparisons, "{method:?}/{mult:?} pairwise");
            if matches!(mult, MultiplicityMethod::Dunnett { .. }) {
                assert!(all.pairwise_comparisons.iter().all(|p| p.label_a == "Ctrl" || p.label_b == "Ctrl"), "{method:?} Dunnett control");
            }
            // Asking for an empty data set explicitly is still an error.
            assert!(run_kind_sel(&sheet, kind, vec![0, 1, 2]).is_err(), "{method:?}/{mult:?} explicit empty selection");
        }
    }
}
