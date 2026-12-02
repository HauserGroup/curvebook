//! Multiplicity adjustment, post-hoc pairwise comparisons, P-value stack oracles,
//! linear-trend tests, and Piepho (2004) compact letter display (CLD) tests.

use crate::common::{assert_close, cell_num, cell_p, col_sheet, group_input, grouped_sheet_fill, run_kind, run_kind_sel, scalar_ds, tab_by_id};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellValue, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, FactorialAnovaSpec, GroupedTable,
    MultipleRowTestsSpec, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, PValueFormat,
    PValueStackMethod, PValueStackSpec, PairwiseComparisonRecord, ResultCell, ResultSheet, ResultTabKind, SheetId, SubcolumnMode, TableArchetype,
    VariableRole, XyTable,
};
use curvebook_math::MathError;
use curvebook_math::dist::{dunnett_two_sided_p, f_sf, max_studentized_range_sf, student_t_two_sided_p, studentized_range_sf};
use curvebook_stats::anova::{run_nested_analysis, run_one_way_anova};
use curvebook_stats::cld::{
    CldGroupInput, CldOptions, CldOrdering, CldPairwiseInput, CldResult, MAX_CLD_COLUMNS, column_letter_token, compute_cld, compute_cld_from_details,
    compute_cld_from_matrix, compute_cld_from_records, compute_cld_from_result_sheet,
};
use curvebook_stats::multiplicity::{
    GroupComparisonInput, MultiplicityProcedure, adjust_benjamini_hochberg, adjust_benjamini_yekutieli, adjust_bonferroni, adjust_holm_bonferroni,
    adjust_holm_sidak, adjust_p_values, adjust_sidak, adjust_two_stage_bky, compare_dunn_ranks, compare_groups_pairwise,
    compare_groups_with_procedure, linear_trend_test, try_adjust_p_values,
};
use curvebook_stats::pvalue_stack::{analyze_pvalue_stack, validate_pvalue_threshold, validate_raw_pvalues};
use curvebook_stats::two_group::multiple_row_t_tests;
use curvebook_stats::{StatsError, run_analysis};
use curvebook_testkit::assert_approx_eq;
use std::collections::BTreeSet;

#[test]
fn audit_40_81_multiplicity_bky_anova_rejection_domains_and_nan_guards() {
    // 1. BKY (2006) Def. 6 10 discoveries = 0.021 (#40).
    let raw_bky = [0.001, 0.002, 0.003, 0.004, 0.005, 0.006, 0.007, 0.008, 0.009, 0.2];
    let bky = adjust_two_stage_bky(&raw_bky, 0.05);
    assert_eq!(bky.iter().filter(|&&q| q <= 0.05).count(), 10);
    assert_close(bky[9], 0.021, 1e-12, "BKY Def.6");
    assert_eq!(try_adjust_p_values(&raw_bky, MultiplicityProcedure::TwoStageBkyFdr, 0.05).unwrap(), (bky, true));
    let ps = analyze_pvalue_stack(&raw_bky, PValueStackMethod::TwoStageBky, 0.05).unwrap();
    assert_eq!(ps.discovery_count, 10);
    assert_close(ps.rows[9].adjusted_p_or_q, 0.021, 1e-12, "pvalue_stack BKY");

    // 2. ANOVA-only procedure rejection in try_adjust_p_values & MultipleRowTTests (#81), legacy adjust_p_values fallback, Dunn FWER (R1-S02-04).
    let raw3 = [0.01, 0.02, 0.04];
    let anova_procs = [
        MultiplicityProcedure::TukeyKramer,
        MultiplicityProcedure::NewmanKeuls,
        MultiplicityProcedure::Dunnett { control_column: 0 },
        MultiplicityProcedure::DunnettT3,
        MultiplicityProcedure::GamesHowell,
        MultiplicityProcedure::DunnRankSum,
        MultiplicityProcedure::LinearTrend,
        MultiplicityProcedure::TamhaneT2,
    ];
    let (ra, rb) = (vec![vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]], vec![vec![2.0, 3.0, 4.0], vec![8.0, 9.0, 10.0]]);
    for proc in anova_procs {
        assert!(matches!(try_adjust_p_values(&raw3, proc, 0.05), Err(StatsError::IncompatibleAnalysisSpec { .. })));
        assert!(matches!(
            multiple_row_t_tests(&["R1".into(), "R2".into()], &ra, &rb, false, proc, 0.05),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
    }
    let mr_sh = grouped_sheet_fill("mr81", 2, 2, 3, |c, r, s| Some((c * 5 + r * 2) as f64 + 0.1 * (s as f64)));
    for bad_m in [
        MultiplicityMethod::TukeyHsd,
        MultiplicityMethod::NewmanKeuls,
        MultiplicityMethod::Dunnett { control_column: 0 },
        MultiplicityMethod::DunnettT3,
        MultiplicityMethod::GamesHowell,
        MultiplicityMethod::DunnRankSum,
        MultiplicityMethod::LinearTrend,
        MultiplicityMethod::TamhaneT2,
    ] {
        assert!(matches!(
            run_kind(
                &mr_sh,
                AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                    multiplicity: MultiplicitySpec {
                        method: bad_m,
                        threshold: 0.05,
                        report_confidence_intervals: true,
                        control_column: None,
                        selected_pairs: None
                    },
                    ..Default::default()
                })
            ),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
    }
    for ok_m in [
        MultiplicityMethod::None,
        MultiplicityMethod::FisherLsd,
        MultiplicityMethod::Bonferroni,
        MultiplicityMethod::Sidak,
        MultiplicityMethod::HolmSidak,
        MultiplicityMethod::BenjaminiHochbergFdr,
        MultiplicityMethod::BenjaminiYekutieliFdr,
        MultiplicityMethod::TwoStageBkyFdr,
    ] {
        assert!(
            run_kind(
                &mr_sh,
                AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                    multiplicity: MultiplicitySpec {
                        method: ok_m,
                        threshold: 0.05,
                        report_confidence_intervals: true,
                        control_column: None,
                        selected_pairs: None
                    },
                    ..Default::default()
                })
            )
            .is_ok()
        );
    }
    assert_close(adjust_p_values(&raw3, MultiplicityProcedure::TukeyKramer, 0.05).0[0], 0.03, 1e-12, "adjust_p_values Tukey->Bonf");
    assert_close(adjust_p_values(&raw3, MultiplicityProcedure::TamhaneT2, 0.05).0[0], 1.0 - 0.99_f64.powi(3), 1e-12, "adjust_p_values T2->Sidak");

    let d_lbl = [(0, "G1".into()), (1, "G2".into()), (2, "G3".into())];
    let d_tuk = compare_dunn_ranks(
        &d_lbl,
        &[5, 5, 5],
        &[3.0, 8.0, 13.0],
        15,
        0.0,
        &MultiplicitySpec {
            method: MultiplicityMethod::TukeyHsd,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
    )
    .unwrap();
    assert!(d_tuk.iter().any(|d| d.raw_p < 0.99 && d.adjusted_p_or_q > d.raw_p));
    let d_dun = compare_dunn_ranks(
        &d_lbl,
        &[5, 5, 5],
        &[3.0, 8.0, 13.0],
        15,
        0.0,
        &MultiplicitySpec {
            method: MultiplicityMethod::Dunnett { control_column: 0 },
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
    )
    .unwrap();
    assert_eq!(d_dun.len(), 2);
    assert!(matches!(
        compare_dunn_ranks(
            &d_lbl,
            &[5, 5, 5],
            &[3.0, 8.0, 13.0],
            15,
            0.0,
            &MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 3 },
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None
            }
        ),
        Err(StatsError::InvalidParameter { .. })
    ));

    // Selected datasets excluding Dunnett control_column returns InvalidParameter (S3 #1).
    let d_sh = col_sheet("d-ctrl", &[("0", &[1.0, 2.0, 3.0, 4.0]), ("1", &[5.0, 6.0, 7.0, 8.0]), ("2", &[9.0, 10.0, 11.0, 12.0])]);
    assert!(matches!(
        run_kind_sel(
            &d_sh,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 2 },
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            }),
            vec![0, 1]
        ),
        Err(StatsError::InvalidParameter { name: "control_column", .. })
    ));

    // 3. Domain validation (FA-SEC05-10) & zero-variance post-hoc infinity (R1-S02-07).
}
#[test]
fn audit_fa_sec05_10_multiplicity_domain_validation_and_zero_variance() {
    let vg = vec![group_input(0, "A", 5.0, 10.0, 1.5), group_input(1, "B", 5.0, 12.0, 1.5), group_input(2, "C", 5.0, 15.0, 1.5)];
    for bad_mse in [-1.0, f64::NAN, f64::INFINITY] {
        for proc in [
            MultiplicityProcedure::Bonferroni,
            MultiplicityProcedure::TukeyKramer,
            MultiplicityProcedure::NewmanKeuls,
            MultiplicityProcedure::Dunnett { control_column: 0 },
        ] {
            assert!(matches!(
                compare_groups_with_procedure(&vg, bad_mse, 12.0, proc, 0.05, true),
                Err(StatsError::InvalidParameter { name: "mse", .. })
            ));
        }
    }
    for bad_df in [0.0, -2.0, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            compare_groups_with_procedure(&vg, 0.0, bad_df, MultiplicityProcedure::TukeyKramer, 0.05, true),
            Err(StatsError::InvalidParameter { name: "df_error", .. })
        ));
    }
    for wp in [MultiplicityProcedure::GamesHowell, MultiplicityProcedure::TamhaneT2, MultiplicityProcedure::DunnettT3] {
        assert!(compare_groups_with_procedure(&vg, 0.0, 0.0, wp, 0.05, true).is_ok());
    }
    for (bad_g, field) in [
        (vec![group_input(0, "A", 0.0, 10.0, 1.5), vg[1].clone()], "group_n"),
        (vec![group_input(0, "A", 5.0, f64::NAN, 1.5), vg[1].clone()], "group_mean"),
        (vec![group_input(0, "A", 5.0, 10.0, -1.0), vg[1].clone()], "group_sd"),
        (vec![group_input(0, "A", 5.0, 10.0, f64::NAN), vg[1].clone()], "group_sd"),
    ] {
        assert!(
            matches!(compare_groups_with_procedure(&bad_g, 2.0, 8.0, MultiplicityProcedure::Bonferroni, 0.05, true), Err(StatsError::InvalidParameter { name, .. }) if name == field)
        );
    }
    assert!(matches!(
        compare_groups_with_procedure(&vg, 1.0, 12.0, MultiplicityProcedure::DunnRankSum, 0.05, true),
        Err(StatsError::InvalidParameter { .. })
    ));
    assert!(matches!(
        compare_dunn_ranks(&[(0, "A".into()), (1, "B".into())], &[0, 5], &[3.0, 8.0], 5, 0.0, &MultiplicitySpec::default()),
        Err(StatsError::InvalidParameter { name: "group_n", .. })
    ));
    assert!(matches!(
        linear_trend_test(&[group_input(0, "A", 5.0, f64::NAN, 1.5), vg[1].clone()], 2.0, 8.0),
        Err(StatsError::InvalidParameter { name: "group_mean", .. })
    ));
}
#[test]
fn audit_r1_s02_07_zero_variance_posthoc_and_bky_edge() {
    let zg = vec![group_input(0, "G0", 4.0, 10.0, 0.0), group_input(1, "G1", 4.0, 12.0, 0.0), group_input(2, "G2", 4.0, 12.0, 0.0)];
    for proc in [
        MultiplicityProcedure::None,
        MultiplicityProcedure::TukeyKramer,
        MultiplicityProcedure::Sidak,
        MultiplicityProcedure::Bonferroni,
        MultiplicityProcedure::HolmSidak,
        MultiplicityProcedure::HolmBonferroni,
        MultiplicityProcedure::Dunnett { control_column: 0 },
        MultiplicityProcedure::DunnettT3,
        MultiplicityProcedure::GamesHowell,
        MultiplicityProcedure::TamhaneT2,
        MultiplicityProcedure::FisherLsd,
        MultiplicityProcedure::NewmanKeuls,
        MultiplicityProcedure::BenjaminiHochbergFdr,
        MultiplicityProcedure::BenjaminiYekutieliFdr,
        MultiplicityProcedure::TwoStageBkyFdr,
    ] {
        for r in compare_groups_with_procedure(&zg, 0.0, 9.0, proc, 0.05, true).unwrap() {
            if r.mean_diff.abs() > 0.0 {
                assert!(r.statistic.is_infinite() && r.raw_p == 0.0 && r.adjusted_p_or_q == 0.0 && r.significant);
            } else {
                assert_eq!((r.statistic, r.raw_p, r.significant), (0.0, 1.0, false));
                if matches!(proc, MultiplicityProcedure::TwoStageBkyFdr) {
                    assert_close(r.adjusted_p_or_q, 0.35, 1e-12, "BKY zero-var equal");
                }
            }
        }
    }

    // 4. NaN / Inf preservation & family exclusion (RV-02).
    let mixed = [0.01, f64::NAN, 0.04, f64::INFINITY, f64::NEG_INFINITY];
    let fin = [0.01, 0.04];
    for (got, want) in [
        (adjust_bonferroni(&mixed), adjust_bonferroni(&fin)),
        (adjust_sidak(&mixed), adjust_sidak(&fin)),
        (adjust_holm_bonferroni(&mixed), adjust_holm_bonferroni(&fin)),
        (adjust_holm_sidak(&mixed), adjust_holm_sidak(&fin)),
        (adjust_benjamini_hochberg(&mixed), adjust_benjamini_hochberg(&fin)),
        (adjust_benjamini_yekutieli(&mixed), adjust_benjamini_yekutieli(&fin)),
        (adjust_two_stage_bky(&mixed, 0.05), adjust_two_stage_bky(&fin, 0.05)),
    ] {
        assert_approx_eq(got[0], want[0], 1e-15, 1e-12, "RV-02[0]");
        assert_approx_eq(got[2], want[1], 1e-15, 1e-12, "RV-02[2]");
        assert!(got[1].is_nan() && got[3].is_nan() && got[4].is_nan());
    }
    assert!(adjust_p_values(&[f64::NAN, f64::NAN], MultiplicityProcedure::HolmSidak, 0.05).0.iter().all(|v| v.is_nan()));
    assert!(
        scalar_ds(
            &run_kind(
                &col_sheet(
                    "kw-t",
                    &[("G1", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("G2", &[6.0, 7.0, 8.0, 9.0, 10.0]), ("G3", &[20.0, 21.0, 22.0, 23.0, 24.0])]
                ),
                AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                    method: OneWayMethod::KruskalWallis,
                    multiplicity: MultiplicitySpec {
                        method: MultiplicityMethod::TukeyHsd,
                        threshold: 0.05,
                        report_confidence_intervals: false,
                        control_column: None,
                        selected_pairs: None
                    },
                    ..Default::default()
                })
            )
            .unwrap(),
            "Kruskal-Wallis H",
            None
        )
        .is_finite()
    );
    let _ = (run_one_way_anova, run_nested_analysis);
}
#[test]
fn multiplicity_aud05_08_09_bky_sub_1e6_and_welch_posthoc_scaling() {
    // AUD-05-08 (Benjamini, Krieger & Yekutieli 2006 Def. 6): sub-1e-6 fdr_q oracle & invalid q -> NaN.
    let (q, mut raw_p, mut strong) = (1e-7_f64, vec![9.5e-8; 9], vec![1e-9; 5]);
    raw_p.push(0.5);
    strong.extend([0.5; 5]);
    let exp_first = (10.0 * 9.5e-8 / 9.0) * (1.0 + q);
    for &v in &adjust_two_stage_bky(&raw_p, q)[..9] {
        assert_close(v, exp_first, 1e-18, "BKY q=1e-7");
        assert!(v > q);
    }
    assert_eq!(analyze_pvalue_stack(&raw_p, PValueStackMethod::TwoStageBky, q).unwrap().discovery_count, 0);
    for &v in &adjust_two_stage_bky(&strong, q)[..5] {
        assert_close(v, 1e-9 * (1.0 + q), 1e-20, "BKY strong q=1e-7");
        assert!(v <= q);
    }
    for bad_q in [0.0, -0.05, 1.0, 1.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let out = adjust_two_stage_bky(&raw_p, bad_q);
        assert!(out.len() == raw_p.len() && out.iter().all(|v| v.is_nan()));
    }

    // AUD-05-09 (Games & Howell 1976; Welch 1947): unequal-variance post-hoc n>=2 guard & scaled Welch df.
    let n1 = [group_input(0, "G1", 1.0, 10.0, 0.0), group_input(1, "G2", 1.0, 11.0, 0.0), group_input(2, "G3", 5.0, 12.0, 1.0)];
    let huge = [group_input(0, "A", 20.0, 0.0, 1e100), group_input(1, "B", 20.0, 1e100, 1e100)];
    let tiny = [group_input(0, "A", 20.0, 0.0, 1e-100), group_input(1, "B", 20.0, 1e-100, 1e-102)];
    let (exp_se, exp_df) = (1e100 * (2.0_f64 / 20.0).sqrt(), (1.0 + 1e-4_f64).powi(2) / (1.0 / 19.0 + 1e-8_f64 / 19.0));
    for proc in [MultiplicityProcedure::GamesHowell, MultiplicityProcedure::TamhaneT2, MultiplicityProcedure::DunnettT3] {
        assert!(matches!(
            compare_groups_with_procedure(&n1, 1.0, 4.0, proc, 0.05, true),
            Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
        ));
        let rh = compare_groups_with_procedure(&huge, 0.0, 1.0, proc, 0.05, true).unwrap();
        assert!(rh[0].df == 38.0 && (rh[0].se_diff - exp_se).abs() / exp_se < 1e-12);
        assert_close(compare_groups_with_procedure(&tiny, 0.0, 1.0, proc, 0.05, true).unwrap()[0].df, exp_df, 1e-10, "tiny Welch df");
    }
    assert!(matches!(
        compare_groups_with_procedure(
            &[group_input(0, "A", 1.5, 1.0, 0.5), group_input(1, "B", 5.0, 2.0, 0.5)],
            1.0,
            4.0,
            MultiplicityProcedure::GamesHowell,
            0.05,
            false
        ),
        Err(StatsError::InsufficientSampleSize { required: 2, .. })
    ));
}
#[test]
fn issue_82_posttest_families_match_scalar_studentized_range_sf() {
    // Verify batched post-test family evaluation across one-way (Tukey, Games-Howell, Dunnett T3)
    // and two-way (Standard marginal + simple effects, TwoFactorFamilies, PerSliceFamilies) agrees
    // with scalar `max_studentized_range_sf` / `studentized_range_sf` within tight D1 tolerances.
    let g = vec![
        group_input(0, "G1", 10.0, 1.1, 6.0),
        group_input(1, "G2", 11.4, 1.8, 7.0),
        group_input(2, "G3", 13.9, 0.9, 5.0),
        group_input(3, "G4", 18.2, 2.3, 8.0),
        group_input(4, "G5", 22.5, 1.4, 6.0),
    ];
    let df_pool = 27.0;
    let mse = 2.4;

    let tukey = compare_groups_with_procedure(&g, mse, df_pool, MultiplicityProcedure::TukeyKramer, 0.05, true).unwrap();
    assert_eq!(tukey.len(), 10);
    for row in &tukey {
        let scalar_p = curvebook_math::dist::studentized_range_sf(row.statistic, g.len(), row.df).unwrap();
        assert_approx_eq(row.adjusted_p_or_q, scalar_p, 1e-14, 1e-11, "one-way Tukey vs scalar");
    }

    let gh = compare_groups_with_procedure(&g, 0.0, 1.0, MultiplicityProcedure::GamesHowell, 0.05, true).unwrap();
    for row in &gh {
        let scalar_p = curvebook_math::dist::studentized_range_sf(row.statistic, g.len(), row.df).unwrap();
        assert_approx_eq(row.adjusted_p_or_q, scalar_p, 1e-14, 1e-11, "Games-Howell vs scalar");
    }

    let dt3 = compare_groups_with_procedure(&g, 0.0, 1.0, MultiplicityProcedure::DunnettT3, 0.05, true).unwrap();
    let m = g.len() * (g.len() - 1) / 2;
    for row in &dt3 {
        let scalar_p = max_studentized_range_sf(std::f64::consts::SQRT_2 * row.statistic.abs(), m, 2, row.df).unwrap();
        assert_approx_eq(row.adjusted_p_or_q, scalar_p, 1e-14, 1e-11, "Dunnett T3 vs scalar");
    }

    let sh_6x2 = grouped_sheet_fill("g62_i82", 2, 6, 3, |c, r, s| Some(10.0 + 1.1 * (r as f64) + 2.4 * (c as f64) + [-0.5, 0.1, 0.4][s]));
    let res_std = run_kind(
        &sh_6x2,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::TukeyHsd,
                threshold: 0.05,
                report_confidence_intervals: true,
                ..MultiplicitySpec::default()
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let tab_simple = tab_by_id(&res_std, "multiple-comparisons-simple-a-within-b");
    assert_eq!(tab_simple.rows.len(), 30);
    for row in &tab_simple.rows {
        let q = cell_num(&row[2]);
        let df = cell_num(&row[3]);
        let p = cell_p(&row[5]);
        let scalar_p = max_studentized_range_sf(q, 2, 6, df).unwrap();
        assert_approx_eq(p, scalar_p, 1e-14, 1e-11, "two-way simple A within B vs scalar");
    }
    let tab_marg = tab_by_id(&res_std, "multiple-comparisons-factor-a");
    assert_eq!(tab_marg.rows.len(), 15);
    for row in &tab_marg.rows {
        let q = cell_num(&row[2]);
        let df = cell_num(&row[3]);
        let p = cell_p(&row[5]);
        let scalar_p = max_studentized_range_sf(q, 1, 6, df).unwrap();
        assert_approx_eq(p, scalar_p, 1e-14, 1e-11, "two-way marginal A vs scalar");
    }
}
const PVAL_STACK_TOL: f64 = 1e-12;
fn assert_pval_close(actual: f64, expected: f64, label: &str) {
    curvebook_testkit::assert_close(actual, expected, PVAL_STACK_TOL, label);
}
fn col_sheet_with_values(cells: Vec<Cell>) -> DataSheet {
    let n_rows = cells.len().max(1);
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, n_rows).expect("column table");
    table.data_sets[0].title = String::from("Raw P");
    for (r, cell) in cells.into_iter().enumerate() {
        table.row_titles[r] = format!("Gene {}", r + 1);
        table.data_sets[0].cells[r][0] = cell;
    }
    DataSheet::new("ds-pvals", "P-Value Stack", TableArchetype::Column(table)).expect("data sheet")
}
/// Independent textbook reference implementations (no calls into `curvebook_stats::multiplicity`)
/// derived directly from the 7 primary papers for differential oracle checking.
mod independent_oracle {
    use curvebook_math::SafeClamp;

    pub fn bonferroni(raw: &[f64]) -> Vec<f64> {
        let m = raw.len() as f64;
        raw.iter().map(|&p| (p * m).min(1.0)).collect()
    }

    pub fn sidak(raw: &[f64]) -> Vec<f64> {
        let m = raw.len() as f64;
        raw.iter().map(|&p| (1.0 - (1.0 - p).powf(m)).clamp_or_lo(0.0, 1.0)).collect()
    }

    pub fn holm(raw: &[f64]) -> Vec<f64> {
        let m = raw.len();
        let mut idx: Vec<usize> = (0..m).collect();
        idx.sort_by(|&a, &b| raw[a].total_cmp(&raw[b]));
        let mut out = vec![1.0; m];
        let mut run_max = 0.0_f64;
        for (pos, &orig) in idx.iter().enumerate() {
            let mult = (m - pos) as f64;
            run_max = run_max.max((raw[orig] * mult).min(1.0));
            out[orig] = run_max;
        }
        out
    }

    pub fn holm_sidak(raw: &[f64]) -> Vec<f64> {
        let m = raw.len();
        let mut idx: Vec<usize> = (0..m).collect();
        idx.sort_by(|&a, &b| raw[a].total_cmp(&raw[b]));
        let mut out = vec![1.0; m];
        let mut run_max = 0.0_f64;
        for (pos, &orig) in idx.iter().enumerate() {
            let mult = (m - pos) as f64;
            let cand = (1.0 - (1.0 - raw[orig]).powf(mult)).clamp_or_lo(0.0, 1.0);
            run_max = run_max.max(cand);
            out[orig] = run_max;
        }
        out
    }

    pub fn bh_scaled(raw: &[f64], factor: f64) -> Vec<f64> {
        let m = raw.len();
        let mut idx: Vec<usize> = (0..m).collect();
        idx.sort_by(|&a, &b| raw[a].total_cmp(&raw[b]));
        let mut out = vec![1.0; m];
        let mut run_min = 1.0_f64;
        for (pos, &orig) in idx.iter().enumerate().rev() {
            let rank = (pos + 1) as f64;
            let cand = ((raw[orig] * (m as f64) * factor) / rank).min(1.0);
            run_min = run_min.min(cand);
            out[orig] = run_min.clamp_or_lo(0.0, 1.0);
        }
        out
    }

    pub fn benjamini_hochberg(raw: &[f64]) -> Vec<f64> {
        bh_scaled(raw, 1.0)
    }

    pub fn benjamini_yekutieli(raw: &[f64]) -> Vec<f64> {
        let hm: f64 = (1..=raw.len()).map(|i| 1.0 / (i as f64)).sum();
        bh_scaled(raw, hm)
    }
}
#[test]
fn hand_calculated_oracle_unsorted_with_ties_all_seven_methods() {
    // Unsorted vector with exact ties at 0.04: sorted values = [0.002, 0.015, 0.04, 0.04, 0.80].
    let raw = [0.04, 0.002, 0.04, 0.80, 0.015];
    let threshold = 0.05;

    // 1. Bonferroni
    let bonf = analyze_pvalue_stack(&raw, PValueStackMethod::Bonferroni, threshold).unwrap();
    let exp_bonf = [0.20, 0.01, 0.20, 1.0, 0.075];
    for (r, &e) in bonf.rows.iter().zip(&exp_bonf) {
        assert_pval_close(r.adjusted_p_or_q, e, "bonferroni");
    }
    assert_eq!(bonf.discovery_count, 1);
    assert_eq!(bonf.rows.iter().map(|r| r.discovery).collect::<Vec<_>>(), vec![false, true, false, false, false]);

    // 2. Holm (1979)
    let holm = analyze_pvalue_stack(&raw, PValueStackMethod::HolmBonferroni, threshold).unwrap();
    let exp_holm = [0.12, 0.01, 0.12, 0.80, 0.06];
    for (r, &e) in holm.rows.iter().zip(&exp_holm) {
        assert_pval_close(r.adjusted_p_or_q, e, "holm");
    }
    assert_eq!(holm.discovery_count, 1);

    // 3. Sidak (1967)
    let sidak = analyze_pvalue_stack(&raw, PValueStackMethod::Sidak, threshold).unwrap();
    let exp_sidak = [1.0 - 0.96_f64.powi(5), 1.0 - 0.998_f64.powi(5), 1.0 - 0.96_f64.powi(5), 1.0 - 0.20_f64.powi(5), 1.0 - 0.985_f64.powi(5)];
    for (r, &e) in sidak.rows.iter().zip(&exp_sidak) {
        assert_pval_close(r.adjusted_p_or_q, e, "sidak");
    }
    assert_eq!(sidak.discovery_count, 1);

    // 4. Holm-Sidak (1967 / 1979 / 1987)
    let hs = analyze_pvalue_stack(&raw, PValueStackMethod::HolmSidak, threshold).unwrap();
    let hs_04 = 1.0 - 0.96_f64.powi(3);
    let exp_hs = [hs_04, 1.0 - 0.998_f64.powi(5), hs_04, 0.80, 1.0 - 0.985_f64.powi(4)];
    for (r, &e) in hs.rows.iter().zip(&exp_hs) {
        assert_pval_close(r.adjusted_p_or_q, e, "holm_sidak");
    }
    assert_eq!(hs.discovery_count, 1);

    // 5. Benjamini-Hochberg (1995)
    let bh = analyze_pvalue_stack(&raw, PValueStackMethod::BenjaminiHochberg, threshold).unwrap();
    let exp_bh = [0.05, 0.01, 0.05, 0.80, 0.0375];
    for (r, &e) in bh.rows.iter().zip(&exp_bh) {
        assert_pval_close(r.adjusted_p_or_q, e, "bh");
    }
    assert_eq!(bh.discovery_count, 4);
    assert_eq!(bh.rows.iter().map(|r| r.discovery).collect::<Vec<_>>(), vec![true, true, true, false, true]);

    // 6. Benjamini-Yekutieli (2001): H_5 = 137/60
    let by = analyze_pvalue_stack(&raw, PValueStackMethod::BenjaminiYekutieli, threshold).unwrap();
    let h5 = 137.0_f64 / 60.0_f64;
    let exp_by = [5.0 * h5 * 0.04 / 4.0, 5.0 * h5 * 0.002, 5.0 * h5 * 0.04 / 4.0, 1.0, 5.0 * h5 * 0.015 / 2.0];
    for (r, &e) in by.rows.iter().zip(&exp_by) {
        assert_pval_close(r.adjusted_p_or_q, e, "by");
    }
    assert_eq!(by.discovery_count, 1);

    // 7. Benjamini-Krieger-Yekutieli two-stage adaptive (2006)
    // Stage 1 at q' = 0.05 / 1.05 = 0.047619...: BH q at rank 2 is 0.0375 <= q',
    // rank 4 is 0.05 > q', so r1 = 2, m0_hat = 3, scale = (1 + 0.05) * (3 / 5) = 0.63.
    let bky = analyze_pvalue_stack(&raw, PValueStackMethod::TwoStageBky, threshold).unwrap();
    let scale = (1.0 + threshold) * (3.0 / 5.0);
    // Notice rank 4 (p=0.04) = 0.0315 < 0.04 and rank 3 (p=0.04) = 0.042 clamped by running_min to 0.0315.
    let exp_bky = [5.0 * scale * 0.04 / 4.0, 5.0 * scale * 0.002, 5.0 * scale * 0.04 / 4.0, 5.0 * scale * 0.80 / 5.0, 5.0 * scale * 0.015 / 2.0];
    for (r, &e) in bky.rows.iter().zip(&exp_bky) {
        assert_pval_close(r.adjusted_p_or_q, e, "bky");
    }
    assert_eq!(bky.discovery_count, 4);

    // Verify input-row order and competition rank mapping on ties.
    for res in [&bonf, &holm, &sidak, &hs, &bh, &by, &bky] {
        assert_eq!(res.rows.iter().map(|r| r.input_index).collect::<Vec<_>>(), vec![0, 1, 2, 3, 4]);
        assert_eq!(res.rows.iter().map(|r| r.table_row_index).collect::<Vec<_>>(), vec![0, 1, 2, 3, 4]);
        assert_eq!(res.rows.iter().map(|r| r.rank).collect::<Vec<_>>(), vec![3, 1, 3, 5, 2]);
        assert_eq!(res.rows.iter().map(|r| r.sorted_order).collect::<Vec<_>>(), vec![3, 1, 4, 5, 2]);
        // Tied rows 0 and 2 (both p = 0.04) must receive identical adjusted P/q and discovery flag.
        assert_pval_close(res.rows[0].adjusted_p_or_q, res.rows[2].adjusted_p_or_q, "tie adjusted equality");
        assert_eq!(res.rows[0].discovery, res.rows[2].discovery);
    }
}
#[test]
fn neuhaus_1992_from_bh_1995_differential_oracle_matrix() {
    // Benjamini & Hochberg (1995), JRSS-B 57(1) p. 296 (Neuhaus et al., 1992, m = 15),
    // placed in deterministic scrambled input order to assert order invariance.
    let sorted = [0.0001, 0.0004, 0.0019, 0.0095, 0.0201, 0.0278, 0.0298, 0.0344, 0.0459, 0.3240, 0.4262, 0.5719, 0.6528, 0.7590, 1.0000];
    let perm = [7, 0, 12, 3, 14, 5, 1, 9, 4, 11, 2, 13, 6, 8, 10];
    let raw: Vec<f64> = perm.iter().map(|&i| sorted[i]).collect();

    let checks: [(PValueStackMethod, Vec<f64>, usize); 6] = [
        (PValueStackMethod::Bonferroni, independent_oracle::bonferroni(&raw), 3),
        (PValueStackMethod::HolmBonferroni, independent_oracle::holm(&raw), 3),
        (PValueStackMethod::Sidak, independent_oracle::sidak(&raw), 3),
        (PValueStackMethod::HolmSidak, independent_oracle::holm_sidak(&raw), 3),
        (PValueStackMethod::BenjaminiHochberg, independent_oracle::benjamini_hochberg(&raw), 4),
        (PValueStackMethod::BenjaminiYekutieli, independent_oracle::benjamini_yekutieli(&raw), 3),
    ];

    for (method, expected_vec, expected_disc) in checks {
        let res = analyze_pvalue_stack(&raw, method, 0.05).unwrap();
        assert_eq!(res.discovery_count, expected_disc, "method {:?}", method);
        for (idx, (row, &exp)) in res.rows.iter().zip(&expected_vec).enumerate() {
            assert_pval_close(row.adjusted_p_or_q, exp, &format!("{method:?} row {idx}"));
            assert_pval_close(row.raw_p, raw[idx], &format!("{method:?} raw {idx}"));
        }
    }

    // BKY (2006) at q = 0.05: stage-1 finds 4 rejections (0.035625 <= 0.05/1.05 = 0.047619),
    // giving m0_hat = 11, stage-2 factor (11 * 1.05 / 15) = 0.77, rejecting up to rank 8
    // (0.0344 * 15 * 0.77 / 8 = 0.049665 <= 0.05), yielding 8 discoveries!
    let bky = analyze_pvalue_stack(&raw, PValueStackMethod::TwoStageBky, 0.05).unwrap();
    assert_eq!(bky.discovery_count, 8);
    let expected_bky = independent_oracle::bh_scaled(&raw, (11.0 * 1.05) / 15.0);
    for (idx, (row, &exp)) in bky.rows.iter().zip(&expected_bky).enumerate() {
        assert_pval_close(row.adjusted_p_or_q, exp, &format!("BKY row {idx}"));
    }
}
#[test]
fn bky_stage1_zero_and_all_rejected_boundary_cases() {
    // Stage 1 finds r1 = 0 rejections (all adjusted BH values > q / (1 + q)):
    // BKY (2006) stops after stage 1 and rejects 0 hypotheses.
    let all_large = [0.20, 0.50, 0.90];
    let bky_none = analyze_pvalue_stack(&all_large, PValueStackMethod::TwoStageBky, 0.05).unwrap();
    assert_eq!(bky_none.discovery_count, 0);

    // Stage 1 rejects ALL m hypotheses (r1 = m => m0_hat = 0):
    // BKY (2006) rejects all m hypotheses with discovery = true.
    let all_tiny = [0.0001, 0.0002, 0.0003];
    let bky_all = analyze_pvalue_stack(&all_tiny, PValueStackMethod::TwoStageBky, 0.05).unwrap();
    assert_eq!(bky_all.discovery_count, 3);
    assert!(bky_all.rows.iter().all(|r| r.discovery && r.adjusted_p_or_q <= 0.05));
}
#[test]
fn boundary_zero_and_one_inputs_across_all_methods() {
    let raw = [0.0, 1.0, 0.0, 1.0];
    for method in PValueStackMethod::ALL {
        let res = analyze_pvalue_stack(&raw, method, 0.05).unwrap();
        assert_eq!(res.count, 4);
        assert_pval_close(res.rows[0].raw_p, 0.0, &format!("{method:?} raw 0"));
        assert_pval_close(res.rows[1].raw_p, 1.0, &format!("{method:?} raw 1"));
        assert_pval_close(res.rows[0].adjusted_p_or_q, 0.0, &format!("{method:?} adj 0"));
        assert_pval_close(res.rows[2].adjusted_p_or_q, 0.0, &format!("{method:?} adj 0 tie"));
        let expected_adj1 = if method == PValueStackMethod::TwoStageBky { 0.525 } else { 1.0 };
        assert_pval_close(res.rows[1].adjusted_p_or_q, expected_adj1, &format!("{method:?} adj 1"));
        assert_pval_close(res.rows[3].adjusted_p_or_q, expected_adj1, &format!("{method:?} adj 1 tie"));
        assert_eq!(res.rows.iter().map(|r| r.discovery).collect::<Vec<_>>(), vec![true, false, true, false]);
    }

    // Singleton stack at exact boundary values
    for method in PValueStackMethod::ALL {
        let zero = analyze_pvalue_stack(&[0.0], method, 0.05).unwrap();
        assert_pval_close(zero.rows[0].adjusted_p_or_q, 0.0, "singleton 0");
        assert!(zero.rows[0].discovery);

        let one = analyze_pvalue_stack(&[1.0], method, 0.05).unwrap();
        assert_pval_close(one.rows[0].adjusted_p_or_q, 1.0, "singleton 1");
        assert!(!one.rows[0].discovery);
    }
}
#[test]
fn domain_errors_and_invalid_thresholds_never_coerce() {
    // Pure slice domain errors
    assert!(matches!(validate_raw_pvalues(&[]), Err(StatsError::EmptyInput)));
    for bad_p in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1e-12, -0.5, 1.000_000_1, 42.0] {
        let err = analyze_pvalue_stack(&[0.02, bad_p, 0.5], PValueStackMethod::BenjaminiHochberg, 0.05).unwrap_err();
        assert!(
            matches!(err, StatsError::Math(MathError::DomainError { name: "p_value", .. })),
            "expected DomainError for bad_p = {bad_p:?}, got {err:?}"
        );
    }

    for bad_thresh in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.05, 1.0, 1.5] {
        let err = validate_pvalue_threshold(bad_thresh).unwrap_err();
        assert!(
            matches!(err, StatsError::InvalidParameter { name: "threshold", .. }),
            "expected InvalidParameter for threshold = {bad_thresh:?}, got {err:?}"
        );
        assert!(analyze_pvalue_stack(&[0.01], PValueStackMethod::Bonferroni, bad_thresh).is_err());
    }

    // DataSheet domain errors (direct non-finite Number cell, Text("NaN"), < 0, > 1)
    let bad_cells = [
        Cell { value: CellValue::Number(f64::NAN), excluded: false },
        Cell { value: CellValue::Number(f64::INFINITY), excluded: false },
        Cell { value: CellValue::Number(f64::NEG_INFINITY), excluded: false },
        Cell::number(-0.001),
        Cell::number(1.05),
        Cell::text("NaN"),
        Cell::text("-Infinity"),
    ];
    for bad_cell in bad_cells {
        let sheet = col_sheet_with_values(vec![Cell::number(0.01), bad_cell, Cell::number(0.20)]);
        let spec = AnalysisSpec::new("res-err", sheet.id.clone(), AnalysisKind::PValueStack(PValueStackSpec::default())).unwrap();
        let err = run_analysis(&sheet, &spec).unwrap_err();
        assert!(
            matches!(err, StatsError::Math(MathError::DomainError { name: "p_value", .. })),
            "expected DomainError on DataSheet cell, got {err:?}"
        );
    }
}
#[test]
fn empty_and_all_excluded_columns_and_row_alignment_in_datasheet() {
    // 1. Completely empty ColumnTable -> EmptyInput
    let empty_col =
        DataSheet::new("ds-empty", "Empty", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5).unwrap())).unwrap();
    let spec_empty = AnalysisSpec::new("res-empty", "ds-empty", AnalysisKind::PValueStack(PValueStackSpec::default())).unwrap();
    assert!(matches!(run_analysis(&empty_col, &spec_empty), Err(StatsError::EmptyInput)));

    // 2. All-excluded column -> EmptyInput
    let excl_sheet = col_sheet_with_values(vec![Cell::excluded_number(0.01), Cell::excluded_number(0.04)]);
    let spec_excl = AnalysisSpec::new("res-excl", excl_sheet.id.clone(), AnalysisKind::PValueStack(PValueStackSpec::default())).unwrap();
    assert!(matches!(run_analysis(&excl_sheet, &spec_excl), Err(StatsError::EmptyInput)));

    // 3. Multi-row column with gap/excluded rows preserves exact 1-based table row indices & input order
    let gap_sheet = col_sheet_with_values(vec![
        Cell::number(0.04),          // row 1
        Cell::empty(),               // row 2 skipped
        Cell::excluded_number(99.0), // row 3 excluded (even out-of-range when excluded is skipped!)
        Cell::number(0.002),         // row 4
        Cell::number(0.04),          // row 5 (tie with row 1)
    ]);
    let spec = AnalysisSpec::new(
        "res-gap",
        gap_sheet.id.clone(),
        AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::BenjaminiHochberg, threshold: 0.05, column: None }),
    )
    .unwrap();
    let res = run_analysis(&gap_sheet, &spec).unwrap();
    assert_eq!(res.tabs.len(), 2);
    assert_eq!(res.tabs[0].kind, ResultTabKind::MainSummary);
    assert_eq!(res.tabs[1].kind, ResultTabKind::MultipleComparisons);
    // Input row order preserved: rows 1, 4, 5
    assert_eq!(res.tabs[1].row_labels, vec!["Gene 1", "Gene 4", "Gene 5"]);
    assert_eq!(
        res.tabs[1]
            .rows
            .iter()
            .map(|r| match r[1] {
                ResultCell::Integer(v) => v as usize,
                _ => 0,
            })
            .collect::<Vec<_>>(),
        vec![1, 4, 5]
    );
    // Ranks: row 1 (0.04) -> 2, row 4 (0.002) -> 1, row 5 (0.04) -> 2
    assert_eq!(
        res.tabs[1]
            .rows
            .iter()
            .map(|r| match r[2] {
                ResultCell::Integer(v) => v as usize,
                _ => 0,
            })
            .collect::<Vec<_>>(),
        vec![2, 1, 2]
    );
    // Row 1 and row 5 tied at 0.04 -> m=3, q = 3*0.04/3 = 0.04 <= 0.05 -> all 3 discoveries
    assert_eq!(
        res.tabs[1]
            .rows
            .iter()
            .map(|r| match r[5] {
                ResultCell::Boolean(b) => b,
                _ => false,
            })
            .collect::<Vec<_>>(),
        vec![true, true, true]
    );
}
#[test]
fn multi_column_selection_missing_column_and_incompatible_tables() {
    // 2-column ColumnTable: Col 0 and Col 1 adjusted independently as separate stacks
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    table.data_sets[0].title = String::from("Screen A");
    table.data_sets[1].title = String::from("Screen B");
    for (r, &p) in [0.001, 0.20, 0.50].iter().enumerate() {
        table.data_sets[0].cells[r][0] = Cell::number(p);
    }
    for (r, &p) in [0.01, 0.02, 0.90].iter().enumerate() {
        table.data_sets[1].cells[r][0] = Cell::number(p);
    }
    let sheet = DataSheet::new("ds-2col", "Dual Screen", TableArchetype::Column(table)).unwrap();

    // Both columns analyzed when selected_data_sets empty & column = None
    let spec_both = AnalysisSpec::new(
        "res-2col",
        "ds-2col",
        AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::Bonferroni, threshold: 0.05, column: None }),
    )
    .unwrap();
    let res_both = run_analysis(&sheet, &spec_both).unwrap();
    assert_eq!(res_both.tabs[0].column_headers, vec!["Screen A", "Screen B"]);
    assert_eq!(res_both.tabs[1].rows.len(), 6);

    // Selecting only Column 1 via PValueStackSpec.column
    let spec_col1 = AnalysisSpec::new(
        "res-col1",
        "ds-2col",
        AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::BenjaminiHochberg, threshold: 0.05, column: Some(1) }),
    )
    .unwrap();
    let res_col1 = run_analysis(&sheet, &spec_col1).unwrap();
    assert_eq!(res_col1.tabs[0].column_headers, vec!["Screen B"]);
    assert_eq!(res_col1.tabs[1].rows.len(), 3);

    // Out-of-bounds column override -> MissingColumn
    let spec_missing = AnalysisSpec::new(
        "res-miss",
        "ds-2col",
        AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::Bonferroni, threshold: 0.05, column: Some(5) }),
    )
    .unwrap();
    assert!(matches!(run_analysis(&sheet, &spec_missing), Err(StatsError::MissingColumn { index: 5 })));

    // MultipleVariablesTable (with Categorical label col 0 + numeric P col 1) + Xy + Grouped compatibility
    let mut mv = MultipleVariablesTable::new(2, 3).unwrap();
    mv.variables[0].title = String::from("Target");
    mv.variables[0].role = VariableRole::Label;
    mv.variables[0].cells = vec![Cell::text("G1"), Cell::text("G2"), Cell::text("G3")];
    mv.variables[1].title = String::from("P_raw");
    mv.variables[1].role = VariableRole::Continuous;
    mv.variables[1].cells = vec![Cell::number(0.005), Cell::number(0.03), Cell::number(0.4)];
    let mv_sheet = DataSheet::new("ds-mv", "MV Pvals", TableArchetype::MultipleVariables(mv)).unwrap();
    let mut mv_spec = AnalysisSpec::new("res-mv", "ds-mv", AnalysisKind::PValueStack(PValueStackSpec::default())).unwrap();
    mv_spec.p_value_format = PValueFormat::FourDecimal;
    let res_mv = run_analysis(&mv_sheet, &mv_spec).unwrap();
    assert_eq!(res_mv.tabs[0].column_headers, vec!["P_raw"]);
    assert_eq!(res_mv.tabs[1].rows.len(), 3);

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    xy.data_sets[0].cells[0][0] = Cell::number(0.01);
    xy.data_sets[0].cells[1][0] = Cell::number(0.5);
    let xy_sheet = DataSheet::new("ds-xy", "XY Pvals", TableArchetype::Xy(xy)).unwrap();
    let xy_spec = AnalysisSpec::new("res-xy", "ds-xy", AnalysisKind::PValueStack(PValueStackSpec::default())).unwrap();
    assert!(run_analysis(&xy_sheet, &xy_spec).is_ok());

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 1, 2).unwrap();
    grp.data_sets[0].cells[0][0] = Cell::number(0.01);
    grp.data_sets[0].cells[1][0] = Cell::number(0.5);
    let grp_sheet = DataSheet::new("ds-grp", "Grp Pvals", TableArchetype::Grouped(grp)).unwrap();
    let grp_spec = AnalysisSpec::new("res-grp", "ds-grp", AnalysisKind::PValueStack(PValueStackSpec::default())).unwrap();
    assert!(run_analysis(&grp_sheet, &grp_spec).is_ok());

    // Pre-summarized ColumnTable -> RequiresRawReplicates
    let pre = ColumnTable::new(ColumnDesignHint::PrecomputedError, 1, 2).unwrap();
    let pre_sheet = DataSheet::new("ds-pre", "Pre", TableArchetype::Column(pre)).unwrap();
    let pre_spec = AnalysisSpec::new("res-pre", "ds-pre", AnalysisKind::PValueStack(PValueStackSpec::default())).unwrap();
    assert!(matches!(run_analysis(&pre_sheet, &pre_spec), Err(StatsError::RequiresRawReplicates)));

    // Incompatible ContingencyTable -> IncompatibleTable
    let cont = curvebook_doc::ContingencyTable::new(2, 2).unwrap();
    let cont_sheet = DataSheet::new("ds-cont", "Cont", TableArchetype::Contingency(cont)).unwrap();
    let cont_spec = AnalysisSpec::new("res-cont", "ds-cont", AnalysisKind::PValueStack(PValueStackSpec::default())).unwrap();
    assert!(matches!(run_analysis(&cont_sheet, &cont_spec), Err(StatsError::IncompatibleTable { .. })));
}
pub(crate) fn assert_cld_invariants(res: &CldResult, groups: &[CldGroupInput], is_sig: impl Fn(usize, usize) -> bool, ordering: CldOrdering) {
    assert_eq!(res.sorted_assignments.len(), groups.len(), "group assignment count mismatch");
    assert_eq!(res.columns.len(), res.letter_count);

    // 1. Monotonic sorting check
    for win in res.sorted_assignments.windows(2) {
        let a = &win[0];
        let b = &win[1];
        match ordering {
            CldOrdering::DescendingMean => assert!(a.mean >= b.mean, "descending order violated: {} < {}", a.mean, b.mean),
            CldOrdering::AscendingMean => assert!(a.mean <= b.mean, "ascending order violated: {} > {}", a.mean, b.mean),
        }
    }

    // 2. Every group receives >= 1 valid letter and rank matches matrix rows.
    let mut seen = BTreeSet::new();
    for (rank, a) in res.sorted_assignments.iter().enumerate() {
        assert!(seen.insert(a.group_index), "duplicate group index {}", a.group_index);
        assert_eq!(a.rank, rank);
        assert!(!a.letters.is_empty(), "group {} received empty letters", a.group_index);
        assert!(!a.letter_columns.is_empty(), "group {} received empty column indices", a.group_index);
        for &col_idx in &a.letter_columns {
            assert!(col_idx < res.letter_count);
            assert!(res.columns[col_idx][rank], "matrix/column mismatch at col={col_idx} rank={rank}");
        }
    }

    // 3. Exact graph isomorphism: i, j share a letter <=> !sig(i, j).
    for i in 0..groups.len() {
        for j in (i + 1)..groups.len() {
            let ga = groups[i].index;
            let gb = groups[j].index;
            let expected_share = !is_sig(ga, gb);
            assert_eq!(
                res.share_any_letter(ga, gb),
                Some(expected_share),
                "equivalence mismatch for pair ({ga}, {gb}): letters=({:?}, {:?}), sig={}",
                res.letters_for_group(ga),
                res.letters_for_group(gb),
                !expected_share
            );
        }
    }

    // 4. Sweeping irredundancy: dropping ANY single column must break either non-emptiness or pair coverage.
    if !groups.is_empty() {
        for drop_col in 0..res.letter_count {
            let mut missing_group = false;
            for r in 0..groups.len() {
                if !(0..res.letter_count).any(|c| c != drop_col && res.columns[c][r]) {
                    missing_group = true;
                    break;
                }
            }
            let mut uncovered_pair = false;
            for r1 in 0..groups.len() {
                for r2 in (r1 + 1)..groups.len() {
                    let ga = res.sorted_assignments[r1].group_index;
                    let gb = res.sorted_assignments[r2].group_index;
                    if !is_sig(ga, gb) && !(0..res.letter_count).any(|c| c != drop_col && res.columns[c][r1] && res.columns[c][r2]) {
                        uncovered_pair = true;
                        break;
                    }
                }
            }
            assert!(missing_group || uncovered_pair, "redundant column {drop_col} survived sweeping! columns={:?}", res.columns);
        }
    }
}
fn make_col_sheet(id: &str, groups: &[(&str, &[f64])]) -> DataSheet {
    let max_rows = groups.iter().map(|(_, vals)| vals.len()).max().unwrap_or(1);
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, groups.len(), max_rows).expect("col table");
    for (c, (name, vals)) in groups.iter().enumerate() {
        col.data_sets[c].title = (*name).to_owned();
        col.data_sets[c].cells = (0..max_rows).map(|r| vec![vals.get(r).map_or_else(Cell::empty, |&v| Cell::number(v))]).collect();
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Column(col)).expect("data sheet")
}
#[test]
fn piepho_2004_standard_overlapping_monotonic_groups() {
    // 5 means ranked descending: G0=50, G1=45, G2=40, G3=33, G4=20.
    // Non-significant subsets: {0,1}, {1,2,3}, {3,4} -> classic monotonic letters: a, ab, b, bc, c.
    let groups = vec![
        CldGroupInput { index: 0, label: "T1".into(), mean: 50.0 },
        CldGroupInput { index: 1, label: "T2".into(), mean: 45.0 },
        CldGroupInput { index: 2, label: "T3".into(), mean: 40.0 },
        CldGroupInput { index: 3, label: "T4".into(), mean: 33.0 },
        CldGroupInput { index: 4, label: "T5".into(), mean: 20.0 },
    ];
    let ns_pairs = [(0, 1), (1, 2), (1, 3), (2, 3), (3, 4)];
    let mut sig = vec![vec![false; 5]; 5];
    for i in 0..5 {
        for j in (i + 1)..5 {
            let is_ns = ns_pairs.contains(&(i, j));
            sig[i][j] = !is_ns;
            sig[j][i] = !is_ns;
        }
    }

    let res = compute_cld_from_matrix(&groups, &sig, CldOptions::default()).expect("piepho monotonic");
    assert_cld_invariants(&res, &groups, |a, b| sig[a][b], CldOrdering::DescendingMean);

    let letters: Vec<&str> = res.sorted_assignments.iter().map(|a| a.letters.as_str()).collect();
    assert_eq!(letters, vec!["a", "ab", "b", "bc", "c"]);
}
#[test]
fn piepho_2004_non_monotonic_unbalanced_ties_oracle() {
    // Motivating unbalanced / non-monotonic example (Piepho 2004, Section 1-2):
    // Treatment T1 (high precision) > T2 (high precision) > T3 (low precision, small n).
    // Even though T1 > T2 > T3, |T1 - T2| is significant while T1 vs T3 and T2 vs T3 are NOT significant.
    // Naive interval/underline algorithms fail; Piepho insert-and-absorb produces T1=a, T2=b, T3=ab.
    let groups = vec![
        CldGroupInput { index: 2, label: "T3_uncertain".into(), mean: 10.0 },
        CldGroupInput { index: 0, label: "T1_high".into(), mean: 25.0 },
        CldGroupInput { index: 1, label: "T2_mid".into(), mean: 18.0 },
    ];
    // Matrix indexed in `groups` slice order: 0->T3, 1->T1, 2->T2. Only pair (T1, T2) is significant.
    let mut sig = vec![vec![false; 3]; 3];
    sig[1][2] = true;
    sig[2][1] = true;

    let res = compute_cld_from_matrix(&groups, &sig, CldOptions::default()).expect("non-monotonic 3-group");
    assert_cld_invariants(&res, &groups, |a, b| (a == 0 && b == 1) || (a == 1 && b == 0), CldOrdering::DescendingMean);

    assert_eq!(res.letters_for_group(0), Some("a")); // T1 (mean 25)
    assert_eq!(res.letters_for_group(1), Some("b")); // T2 (mean 18)
    assert_eq!(res.letters_for_group(2), Some("ab")); // T3 (mean 10) bridges T1 and T2
}
#[test]
fn piepho_2004_four_group_non_monotonic_diamond_oracle() {
    // Piepho (2004) 4-group non-transitive / non-monotonic graph:
    // Ordered means: T1=40, T2=30, T3=20, T4=10.
    // Non-significant edges form 4-cycle: (0,1), (0,2), (1,3), (2,3); while (0,3) and (1,2) ARE significant!
    // Maximal cliques: {0,1}, {0,2}, {1,3}, {2,3} -> T1=ab, T2=ac, T3=bd, T4=cd.
    let groups: Vec<CldGroupInput> = (0..4).map(|i| CldGroupInput { index: i, label: format!("G{i}"), mean: (40 - 10 * i) as f64 }).collect();
    let ns_edges = [(0, 1), (0, 2), (1, 3), (2, 3)];
    let mut sig = vec![vec![false; 4]; 4];
    for i in 0..4 {
        for j in (i + 1)..4 {
            let is_sig = !ns_edges.contains(&(i, j));
            sig[i][j] = is_sig;
            sig[j][i] = is_sig;
        }
    }

    let res = compute_cld_from_matrix(&groups, &sig, CldOptions::default()).expect("4-cycle");
    assert_cld_invariants(&res, &groups, |a, b| sig[a][b], CldOrdering::DescendingMean);
    let letters: Vec<&str> = res.sorted_assignments.iter().map(|a| a.letters.as_str()).collect();
    assert_eq!(letters, vec!["ab", "ac", "bd", "cd"]);
}
#[test]
fn piepho_2004_sweeping_eliminates_redundant_maximal_clique() {
    // Classic Piepho (2004) Section 3 sweeping case (6 treatments):
    // Non-significant maximal cliques produced by insert-and-absorb are:
    //   C0 = {0, 1, 2}, C1 = {1, 2, 3}, C2 = {1, 3, 5}, C3 = {2, 3, 4}
    // Note NONE of the 4 cliques is a subset of another single clique, so absorption keeps all 4!
    // However, every pair in {1, 2, 3} is covered elsewhere: (1,2) in C0, (1,3) in C2, (2,3) in C3.
    // Sweeping removes {1, 2, 3}, compressing 4 letters down to minimal 3 letters (`a`, `b`, `c`)!
    let groups: Vec<CldGroupInput> = (0..6).map(|i| CldGroupInput { index: i, label: format!("T{}", i + 1), mean: (100 - 10 * i) as f64 }).collect();
    let ns_pairs = [(0, 1), (0, 2), (1, 2), (2, 3), (2, 4), (3, 4), (1, 3), (1, 5), (3, 5)];
    let mut sig = vec![vec![false; 6]; 6];
    for i in 0..6 {
        for j in (i + 1)..6 {
            let is_sig = !ns_pairs.contains(&(i, j));
            sig[i][j] = is_sig;
            sig[j][i] = is_sig;
        }
    }

    let res = compute_cld_from_matrix(&groups, &sig, CldOptions::default()).expect("piepho sweeping");
    assert_cld_invariants(&res, &groups, |a, b| sig[a][b], CldOrdering::DescendingMean);
    assert_eq!(res.letter_count, 3, "sweeping must drop redundant clique {{1,2,3}} down to 3 letters");

    let letters: Vec<&str> = res.sorted_assignments.iter().map(|a| a.letters.as_str()).collect();
    // {0,1,2} -> a, {1,3,5} -> b, {2,3,4} -> c
    assert_eq!(letters, vec!["a", "ab", "ac", "bc", "c", "b"]);
}
#[test]
fn piepho_2004_unequal_sample_sizes_multi_gap_oracle() {
    // 6 treatments with an extreme-variance group in the middle (`T3` overlaps all neighbors except `T6`)
    // producing non-contiguous overlap structure: {0,1,2}, {1,2,3}, {2,4}, {4,5}.
    let groups: Vec<CldGroupInput> = (0..6).map(|i| CldGroupInput { index: i, label: format!("Trt{i}"), mean: (60 - 8 * i) as f64 }).collect();
    let ns_pairs = [(0, 1), (0, 2), (1, 2), (1, 3), (2, 3), (2, 4), (4, 5)];
    let mut sig = vec![vec![false; 6]; 6];
    for i in 0..6 {
        for j in (i + 1)..6 {
            let is_sig = !ns_pairs.contains(&(i, j));
            sig[i][j] = is_sig;
            sig[j][i] = is_sig;
        }
    }

    let res = compute_cld_from_matrix(&groups, &sig, CldOptions::default()).expect("multi-gap");
    assert_cld_invariants(&res, &groups, |a, b| sig[a][b], CldOrdering::DescendingMean);
    // Cliques: {0,1,2}->a, {1,2,3}->b, {2,4}->c, {4,5}->d
    assert_eq!(res.letter_count, 4);
    let letters: Vec<&str> = res.sorted_assignments.iter().map(|a| a.letters.as_str()).collect();
    assert_eq!(letters, vec!["a", "ab", "abc", "b", "cd", "d"]);
}
#[test]
fn piepho_2004_twenty_variety_structural_benchmark_56_maximal_assignments() {
    // Structural invariant benchmark matching the published Piepho (2004, JCGS 13(2):456-466) /
    // Ennis, Fayle & Ennis (2012, ACM JEA Table 7) 20-variety wheat CLD profile:
    //   - 20 varieties ordered by descending mean (`190` unordered pairs)
    //   - 172 non-significant pairs, 18 significant pairs
    //   - 4 irredundant maximal cliques (`a`, `b`, `c`, `d`) totaling exactly 56 maximal letter assignments
    //   - Genuinely non-monotonic overlaps (varieties `V4` and `V14` bridge across otherwise separated groups)
    //
    // Provenance note: this is a clean-room structural invariant benchmark certified by independent
    // Bron-Kerbosch clique enumeration in R 4.5.2 (`crates/stats/tests/reference/stats_extended_oracles.R` §22,
    // not a verbatim transcription of the paywalled Piepho 2004 Table 4 pairwise matrix).
    let groups: Vec<CldGroupInput> =
        (0..20).map(|i| CldGroupInput { index: i, label: format!("V{}", i + 1), mean: 6.50 - 0.12 * (i as f64) }).collect();
    let sig_pairs: &[(usize, usize)] = &[
        (0, 10),
        (0, 11),
        (0, 12),
        (0, 14),
        (0, 15),
        (0, 16),
        (0, 17),
        (0, 18),
        (0, 19),
        (1, 15),
        (1, 16),
        (1, 17),
        (1, 18),
        (1, 19),
        (2, 19),
        (4, 19),
        (5, 19),
        (6, 19),
    ];
    assert_eq!(sig_pairs.len(), 18, "benchmark must have exactly 18 significant pairs out of 190");

    let mut sig = vec![vec![false; 20]; 20];
    for &(a, b) in sig_pairs {
        sig[a][b] = true;
        sig[b][a] = true;
    }

    let res = compute_cld_from_matrix(&groups, &sig, CldOptions::default()).expect("20-variety Piepho CLD");
    assert_cld_invariants(&res, &groups, |a, b| sig[a][b], CldOrdering::DescendingMean);

    assert_eq!(res.letter_count, 4, "must produce exactly 4 irredundant letters (a, b, c, d)");
    let total_assignments: usize = res.sorted_assignments.iter().map(|a| a.letter_columns.len()).sum();
    assert_eq!(total_assignments, 56, "maximal Piepho CLD must produce exactly 56 letter assignments");

    let expected_letters =
        ["a", "ab", "abc", "abcd", "abc", "abc", "abc", "abcd", "abcd", "abcd", "bcd", "bcd", "bcd", "abcd", "bcd", "cd", "cd", "cd", "cd", "d"];
    let actual_letters: Vec<&str> = res.sorted_assignments.iter().map(|a| a.letters.as_str()).collect();
    assert_eq!(actual_letters, expected_letters);
    // Non-monotonic bridging checks: V4 (idx 3) shares 'd' with V20 (idx 19), and V14 (idx 13) shares 'a' with V1 (idx 0).
    assert_eq!(res.share_any_letter(3, 19), Some(true));
    assert_eq!(res.share_any_letter(4, 19), Some(false));
    assert_eq!(res.share_any_letter(0, 13), Some(true));
    assert_eq!(res.share_any_letter(0, 12), Some(false));
}
#[test]
fn edge_cases_empty_single_all_equal_all_different_and_over_26_letters() {
    // 1. Empty input
    let empty = compute_cld(&[], &[], CldOptions::default()).expect("empty allowed");
    assert_eq!(empty.letter_count, 0);
    assert!(empty.sorted_assignments.is_empty());

    // 2. Single group (lowercase and uppercase)
    let single = vec![CldGroupInput { index: 0, label: "Only".into(), mean: 42.0 }];
    let s_lo = compute_cld(&single, &[], CldOptions::default()).expect("single lower");
    assert_cld_invariants(&s_lo, &single, |_, _| false, CldOrdering::DescendingMean);
    assert_eq!(s_lo.letters_for_group(0), Some("a"));

    let s_hi =
        compute_cld(&single, &[], CldOptions { ordering: CldOrdering::DescendingMean, uppercase: true, alpha_override: None }).expect("single upper");
    assert_eq!(s_hi.letters_for_group(0), Some("A"));

    // 3. All equal (5 groups, 0 significant diffs)
    let g5: Vec<CldGroupInput> = (0..5).map(|i| CldGroupInput { index: i, label: format!("G{i}"), mean: 10.0 }).collect();
    let eq_sig = vec![vec![false; 5]; 5];
    let all_eq = compute_cld_from_matrix(&g5, &eq_sig, CldOptions::default()).expect("all equal");
    assert_cld_invariants(&all_eq, &g5, |_, _| false, CldOrdering::DescendingMean);
    assert_eq!(all_eq.letter_count, 1);
    assert!(all_eq.sorted_assignments.iter().all(|a| a.letters == "a"));

    // 4. All different + >26 groups (`30` groups: a..=z, aa, ab, ac, ad)
    assert_eq!(column_letter_token(0, false), "a");
    assert_eq!(column_letter_token(25, false), "z");
    assert_eq!(column_letter_token(26, false), "aa");
    assert_eq!(column_letter_token(27, false), "ab");
    assert_eq!(column_letter_token(51, false), "az");
    assert_eq!(column_letter_token(52, false), "ba");
    assert_eq!(column_letter_token(26, true), "AA");

    let g30: Vec<CldGroupInput> = (0..30).map(|i| CldGroupInput { index: i, label: format!("G{i}"), mean: (100 - i) as f64 }).collect();
    let mut diff_sig = vec![vec![true; 30]; 30];
    for (i, row) in diff_sig.iter_mut().enumerate() {
        row[i] = false;
    }
    let all_diff = compute_cld_from_matrix(&g30, &diff_sig, CldOptions::default()).expect("all different 30");
    assert_cld_invariants(&all_diff, &g30, |a, b| a != b, CldOrdering::DescendingMean);
    assert_eq!(all_diff.letter_count, 30);
    assert_eq!(all_diff.sorted_assignments[0].letters, "a");
    assert_eq!(all_diff.sorted_assignments[25].letters, "z");
    assert_eq!(all_diff.sorted_assignments[26].letters, "aa");
    assert_eq!(all_diff.sorted_assignments[27].letters, "ab");
    assert_eq!(all_diff.sorted_assignments[29].letters, "ad");

    // 5. Ascending mean ordering flips letters cleanly
    let asc = compute_cld_from_matrix(&g30, &diff_sig, CldOptions { ordering: CldOrdering::AscendingMean, uppercase: false, alpha_override: None })
        .expect("ascending 30");
    assert_cld_invariants(&asc, &g30, |a, b| a != b, CldOrdering::AscendingMean);
    assert_eq!(asc.letters_for_group(29), Some("a")); // smallest mean (100 - 29 = 71) gets "a"
    assert_eq!(asc.letters_for_group(0), Some("ad")); // largest mean (100) gets "ad"
}
#[test]
fn consumes_all_pairwise_multiplicity_procedures_and_alpha_override() {
    // 4 groups designed so G0=G1 < G2 < G3 with clear separation on ends and borderline middle.
    let g_inputs = vec![
        GroupComparisonInput { index: 0, label: "Ctrl".into(), n: 6.0, mean: 10.0, sd: 1.5 },
        GroupComparisonInput { index: 1, label: "Low".into(), n: 6.0, mean: 11.2, sd: 1.5 },
        GroupComparisonInput { index: 2, label: "Mid".into(), n: 6.0, mean: 14.5, sd: 1.5 },
        GroupComparisonInput { index: 3, label: "High".into(), n: 6.0, mean: 20.0, sd: 1.5 },
    ];
    let ms_within = 2.25; // sd^2 = 1.5^2
    let df_within = 20.0;

    let methods = [
        MultiplicityMethod::TukeyHsd,
        MultiplicityMethod::GamesHowell,
        MultiplicityMethod::Sidak,
        MultiplicityMethod::Bonferroni,
        MultiplicityMethod::HolmSidak,
        MultiplicityMethod::NewmanKeuls,
        MultiplicityMethod::TamhaneT2,
        MultiplicityMethod::DunnettT3,
        MultiplicityMethod::FisherLsd,
        MultiplicityMethod::BenjaminiHochbergFdr,
    ];

    for method in methods {
        let mspec = MultiplicitySpec { method, threshold: 0.05, report_confidence_intervals: false, control_column: None, selected_pairs: None };
        let details = compare_groups_pairwise(&g_inputs, ms_within, df_within, &mspec).expect("pairwise");
        let cld = compute_cld_from_details(&g_inputs, &details, CldOptions::default()).expect("cld from details");
        let cld_groups: Vec<CldGroupInput> =
            g_inputs.iter().map(|g| CldGroupInput { index: g.index, label: g.label.clone(), mean: g.mean }).collect();
        assert_cld_invariants(
            &cld,
            &cld_groups,
            |ga, gb| details.iter().find(|d| (d.group_a == ga && d.group_b == gb) || (d.group_a == gb && d.group_b == ga)).unwrap().significant,
            CldOrdering::DescendingMean,
        );
        // Ctrl and Low are never significantly different here; Ctrl vs High is always significant.
        assert_eq!(cld.share_any_letter(0, 1), Some(true), "method {method:?} should share letter for Ctrl vs Low");
        assert_eq!(cld.share_any_letter(0, 3), Some(false), "method {method:?} should separate Ctrl vs High");
    }

    // Alpha override tightening (Tukey alpha=0.05 -> 0.0001 merges more groups into fewer distinct letters)
    let tukey = MultiplicitySpec {
        method: MultiplicityMethod::TukeyHsd,
        threshold: 0.05,
        report_confidence_intervals: false,
        control_column: None,
        selected_pairs: None,
    };
    let tukey_details = compare_groups_pairwise(&g_inputs, ms_within, df_within, &tukey).unwrap();
    let cld_05 = compute_cld_from_details(&g_inputs, &tukey_details, CldOptions::default()).unwrap();
    let cld_strict = compute_cld_from_details(
        &g_inputs,
        &tukey_details,
        CldOptions { ordering: CldOrdering::DescendingMean, uppercase: false, alpha_override: Some(1e-6) },
    )
    .unwrap();
    assert!(cld_strict.letter_count <= cld_05.letter_count);
}
#[test]
fn consumes_anova_and_kruskal_wallis_dunn_result_sheets_and_rejects_dunnett() {
    let sheet = make_col_sheet(
        "d_anova",
        &[
            ("Vehicle", &[10.0, 11.0, 9.5, 10.5, 10.2]),
            ("Dose1", &[11.1, 10.8, 12.0, 11.4, 10.9]),
            ("Dose2", &[22.0, 24.0, 23.5, 21.5, 23.0]),
            ("Dose3", &[35.0, 36.5, 34.0, 35.8, 36.2]),
        ],
    );

    // 1. One-Way ANOVA + Tukey -> compute_cld_from_result_sheet WITHOUT mean overrides (reconstructs from estimate_diff!)
    let anova_tukey = OneWayAnovaSpec {
        method: OneWayMethod::OrdinaryAnova,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::TukeyHsd,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
        compute_effect_sizes: false,
        ..OneWayAnovaSpec::default()
    };
    let spec_tukey = AnalysisSpec::new("r_tukey", "d_anova", AnalysisKind::OneWayAnova(anova_tukey.clone())).unwrap();
    let rs_tukey = run_one_way_anova(&sheet, &spec_tukey, &anova_tukey).unwrap();
    let cld_tukey = compute_cld_from_result_sheet(&rs_tukey, None, CldOptions::default()).unwrap();
    assert_eq!(cld_tukey.letters_for_label("Dose3"), Some("a"));
    assert_eq!(cld_tukey.letters_for_label("Dose2"), Some("b"));
    assert_eq!(cld_tukey.letters_for_label("Dose1"), Some("c"));
    assert_eq!(cld_tukey.letters_for_label("Vehicle"), Some("c"));

    // 2. Kruskal-Wallis + Dunn -> compute_cld_from_result_sheet
    let anova_kw = OneWayAnovaSpec {
        method: OneWayMethod::KruskalWallis,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::DunnRankSum,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
        compute_effect_sizes: false,
        ..OneWayAnovaSpec::default()
    };
    let spec_kw = AnalysisSpec::new("r_kw", "d_anova", AnalysisKind::OneWayAnova(anova_kw.clone())).unwrap();
    let rs_kw = run_one_way_anova(&sheet, &spec_kw, &anova_kw).unwrap();
    let cld_kw = compute_cld_from_result_sheet(&rs_kw, None, CldOptions::default()).unwrap();
    assert_eq!(cld_kw.sorted_assignments.len(), 4);
    assert_eq!(cld_kw.sorted_assignments[0].label, "Dose3"); // highest mean rank gets 'a'
    assert_eq!(cld_kw.share_any_letter(0, 3), Some(false)); // Vehicle vs Dose3 distinct

    // 3. Control-only Dunnett has only k-1 pairs -> cleanly rejected as incomplete matrix
    let anova_dunnett = OneWayAnovaSpec {
        method: OneWayMethod::OrdinaryAnova,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::Dunnett { control_column: 0 },
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
        compute_effect_sizes: false,
        ..OneWayAnovaSpec::default()
    };
    let spec_dunnett = AnalysisSpec::new("r_dun", "d_anova", AnalysisKind::OneWayAnova(anova_dunnett.clone())).unwrap();
    let rs_dun = run_one_way_anova(&sheet, &spec_dunnett, &anova_dunnett).unwrap();
    let err = compute_cld_from_result_sheet(&rs_dun, None, CldOptions::default()).unwrap_err();
    assert!(matches!(err, StatsError::IncompatibleAnalysisSpec { .. }), "expected IncompatibleAnalysisSpec for Dunnett, got {err:?}");
}
#[test]
fn deterministic_fuzz_symmetric_matrices_satisfy_equivalence_and_irredundancy() {
    // Deterministic LCG across 120 random 6x6 and 7x7 non-transitive significance graphs.
    let mut seed: u64 = 0x5EED_C1D0_2004_u64;
    let mut next_u64 = || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        seed
    };

    for trial in 0..120_usize {
        let n = if trial % 2 == 0 { 6 } else { 7 };
        let groups: Vec<CldGroupInput> = (0..n).map(|i| CldGroupInput { index: i, label: format!("G{i}"), mean: ((n - i) * 10) as f64 }).collect();
        let mut sig = vec![vec![false; n]; n];
        for i in 0..n {
            for j in (i + 1)..n {
                let s = ((next_u64() >> 32) % 3) != 0;
                sig[i][j] = s;
                sig[j][i] = s;
            }
        }
        let res = compute_cld_from_matrix(&groups, &sig, CldOptions::default()).expect("random symmetric matrix");
        assert_cld_invariants(&res, &groups, |a, b| sig[a][b], CldOrdering::DescendingMean);
    }
}
#[test]
fn rejects_non_finite_duplicate_and_inconsistent_inputs_cleanly() {
    let bad_mean = vec![CldGroupInput { index: 0, label: "A".into(), mean: f64::NAN }];
    assert!(matches!(compute_cld(&bad_mean, &[], CldOptions::default()), Err(StatsError::InvalidParameter { name: "mean", .. })));

    let dup_idx = vec![CldGroupInput { index: 0, label: "A".into(), mean: 1.0 }, CldGroupInput { index: 0, label: "B".into(), mean: 2.0 }];
    assert!(matches!(compute_cld(&dup_idx, &[], CldOptions::default()), Err(StatsError::InvalidParameter { name: "group_index", .. })));

    let ok_groups = vec![CldGroupInput { index: 0, label: "A".into(), mean: 10.0 }, CldGroupInput { index: 1, label: "B".into(), mean: 20.0 }];
    let bad_alpha = CldOptions { ordering: CldOrdering::DescendingMean, uppercase: false, alpha_override: Some(1.0) };
    assert!(matches!(
        compute_cld(&ok_groups, &[CldPairwiseInput { group_a: 0, group_b: 1, p_value: Some(0.01), significant: true }], bad_alpha),
        Err(StatsError::InvalidParameter { name: "alpha_override", .. })
    ));

    let bad_p = vec![CldPairwiseInput { group_a: 0, group_b: 1, p_value: Some(f64::NAN), significant: false }];
    assert!(matches!(compute_cld(&ok_groups, &bad_p, CldOptions::default()), Err(StatsError::InvalidParameter { name: "p_value", .. })));

    let conflicting_recs = vec![
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: "Ctrl".into(),
            label_b: "Trt".into(),
            estimate_diff: Some(-5.0),
            raw_p_or_q: 0.01,
            is_fdr_q: false,
            significant: true,
        },
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: "FactorB_Ctrl".into(),
            label_b: "FactorB_Trt".into(),
            estimate_diff: Some(-1.0),
            raw_p_or_q: 0.50,
            is_fdr_q: false,
            significant: false,
        },
    ];
    assert!(matches!(compute_cld_from_records(&conflicting_recs, None, CldOptions::default()), Err(StatsError::IncompatibleAnalysisSpec { .. })));
}
#[test]
fn piepho_aud05_30_complexity_cap_blocks_exponential_matching_graph() {
    let n = 40;
    let groups: Vec<CldGroupInput> = (0..n).map(|i| CldGroupInput { index: i, label: format!("G{i}"), mean: (n - i) as f64 }).collect();
    let mut sig = vec![vec![false; n]; n];
    for p in 0..(n / 2) {
        (sig[2 * p][2 * p + 1], sig[2 * p + 1][2 * p]) = (true, true);
    }
    assert!(matches!(
        compute_cld_from_matrix(&groups, &sig, CldOptions::default()),
        Err(StatsError::InvalidParameter { name: "cld_complexity_limit", value }) if value > MAX_CLD_COLUMNS as f64
    ));
    let src = make_col_sheet("cld-cap", &[("A", &[1.0, 2.0])]);
    let mut rs = ResultSheet::new(AnalysisSpec::new("res-cld", src.id, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    for i in 0..n {
        for j in (i + 1)..n {
            rs.pairwise_comparisons.push(PairwiseComparisonRecord {
                group_a: i,
                group_b: j,
                label_a: format!("G{i}"),
                label_b: format!("G{j}"),
                estimate_diff: Some((j as f64) - (i as f64)),
                raw_p_or_q: if sig[i][j] { 0.001 } else { 0.5 },
                is_fdr_q: false,
                significant: sig[i][j],
            });
        }
    }
    assert!(matches!(
        compute_cld_from_result_sheet(&rs, None, CldOptions::default()),
        Err(StatsError::InvalidParameter { name: "cld_complexity_limit", .. })
    ));
    let mut all_diff = vec![vec![true; n]; n];
    for (i, row) in all_diff.iter_mut().enumerate() {
        row[i] = false;
    }
    assert_eq!(compute_cld_from_matrix(&groups, &all_diff, CldOptions::default()).unwrap().letter_count, n);
}
fn welch_se_and_df(a: &GroupComparisonInput, b: &GroupComparisonInput) -> (f64, f64) {
    let va = (a.sd * a.sd) / a.n;
    let vb = (b.sd * b.sd) / b.n;
    let v = va + vb;
    let se = v.sqrt();
    let denom = (va * va) / (a.n - 1.0) + (vb * vb) / (b.n - 1.0);
    (se, (v * v) / denom)
}
#[test]
fn multiplicity_raw_p_is_genuine_unadjusted_pairwise_p_for_tukey_dunnett_games_howell_and_t3() {
    // 1. Pooled-variance comparisons: Tukey-Kramer (Tukey 1949; Kramer 1956) and Dunnett (1955).
    let pooled_groups = vec![
        GroupComparisonInput { index: 0, label: String::from("Ctrl"), n: 5.0, mean: 10.0, sd: 2.0 },
        GroupComparisonInput { index: 1, label: String::from("Low"), n: 5.0, mean: 13.0, sd: 2.0 },
        GroupComparisonInput { index: 2, label: String::from("High"), n: 5.0, mean: 18.0, sd: 2.0 },
    ];
    let mse = 4.0;
    let df_error = 12.0;

    let tukey = compare_groups_with_procedure(&pooled_groups, mse, df_error, MultiplicityProcedure::TukeyKramer, 0.05, true).unwrap();
    assert_eq!(tukey.len(), 3);
    for row in &tukey {
        let se_diff = (mse * (1.0 / 5.0 + 1.0 / 5.0)).sqrt();
        let expected_raw_p = student_t_two_sided_p(row.mean_diff / se_diff, df_error).unwrap();
        let expected_adj_p = studentized_range_sf(row.mean_diff.abs() / (se_diff * std::f64::consts::FRAC_1_SQRT_2), 3, df_error).unwrap();
        assert_approx_eq(row.raw_p, expected_raw_p, 1e-12, 1e-12, "Tukey raw_p = unadjusted Student t");
        assert_approx_eq(row.adjusted_p_or_q, expected_adj_p, 1e-10, 1e-10, "Tukey adjusted_p");
        assert!(row.raw_p < row.adjusted_p_or_q, "Tukey raw_p ({}) must be < adjusted ({})", row.raw_p, row.adjusted_p_or_q);
    }

    let dunnett =
        compare_groups_with_procedure(&pooled_groups, mse, df_error, MultiplicityProcedure::Dunnett { control_column: 0 }, 0.05, true).unwrap();
    assert_eq!(dunnett.len(), 2);
    let treat_ns = [5.0, 5.0];
    for row in &dunnett {
        let se_diff = (mse * (1.0 / 5.0 + 1.0 / 5.0)).sqrt();
        let t_val = row.mean_diff / se_diff;
        let expected_raw_p = student_t_two_sided_p(t_val, df_error).unwrap();
        let expected_adj_p = dunnett_two_sided_p(t_val.abs(), df_error, 5.0, &treat_ns).unwrap();
        assert_approx_eq(row.raw_p, expected_raw_p, 1e-12, 1e-12, "Dunnett raw_p = unadjusted Student t");
        assert_approx_eq(row.adjusted_p_or_q, expected_adj_p, 1e-10, 1e-10, "Dunnett adjusted_p");
        assert!(row.raw_p < row.adjusted_p_or_q, "Dunnett raw_p ({}) must be < adjusted ({})", row.raw_p, row.adjusted_p_or_q);
    }

    // 2. Unequal-variance comparisons: Games-Howell (1976) and Dunnett T3 (1980).
    let welch_groups = vec![
        GroupComparisonInput { index: 0, label: String::from("A"), n: 6.0, mean: 10.0, sd: 1.2 },
        GroupComparisonInput { index: 1, label: String::from("B"), n: 8.0, mean: 13.5, sd: 3.0 },
        GroupComparisonInput { index: 2, label: String::from("C"), n: 5.0, mean: 16.0, sd: 1.8 },
    ];
    let gh = compare_groups_with_procedure(&welch_groups, 0.0, 0.0, MultiplicityProcedure::GamesHowell, 0.05, true).unwrap();
    let t3 = compare_groups_with_procedure(&welch_groups, 0.0, 0.0, MultiplicityProcedure::DunnettT3, 0.05, true).unwrap();
    let pair_defs = [(0usize, 1usize), (0, 2), (1, 2)];
    for (idx, &(i, j)) in pair_defs.iter().enumerate() {
        let (se, df_w) = welch_se_and_df(&welch_groups[i], &welch_groups[j]);
        let diff = welch_groups[i].mean - welch_groups[j].mean;
        let expected_raw_p = student_t_two_sided_p(diff / se, df_w).unwrap();
        let expected_gh_adj = studentized_range_sf(diff.abs() / (se * std::f64::consts::FRAC_1_SQRT_2), 3, df_w).unwrap();

        assert_approx_eq(gh[idx].raw_p, expected_raw_p, 1e-12, 1e-12, "Games-Howell raw_p = unadjusted Welch t");
        assert_approx_eq(gh[idx].adjusted_p_or_q, expected_gh_adj, 1e-10, 1e-10, "Games-Howell adjusted_p");
        assert!(gh[idx].raw_p < gh[idx].adjusted_p_or_q);

        assert_approx_eq(t3[idx].raw_p, expected_raw_p, 1e-12, 1e-12, "Dunnett T3 raw_p = unadjusted Welch t");
        assert!(t3[idx].raw_p < t3[idx].adjusted_p_or_q);
    }

    // 3. Zero-variance preservation (matches audit_r1_s4a_stats semantics).
    let zero_var = vec![
        GroupComparisonInput { index: 0, label: String::from("Z1"), n: 4.0, mean: 5.0, sd: 0.0 },
        GroupComparisonInput { index: 1, label: String::from("Z2"), n: 4.0, mean: 5.0, sd: 0.0 },
        GroupComparisonInput { index: 2, label: String::from("Z3"), n: 4.0, mean: 8.0, sd: 0.0 },
    ];
    for proc in [
        MultiplicityProcedure::TukeyKramer,
        MultiplicityProcedure::Dunnett { control_column: 0 },
        MultiplicityProcedure::GamesHowell,
        MultiplicityProcedure::DunnettT3,
    ] {
        let rows = compare_groups_with_procedure(&zero_var, 0.0, 9.0, proc, 0.05, true).unwrap();
        for row in rows {
            if row.mean_diff.abs() > 0.0 {
                assert_eq!(row.raw_p, 0.0);
                assert_eq!(row.adjusted_p_or_q, 0.0);
                assert!(row.statistic.is_infinite());
            } else {
                assert_eq!(row.raw_p, 1.0);
                assert_eq!(row.adjusted_p_or_q, 1.0);
            }
        }
    }
}
#[test]
fn linear_trend_test_zero_mse_and_published_maxwell_delaney_oracle() {
    // 1. Maxwell & Delaney (2004, Ch. 6) polynomial linear contrast oracle:
    //    n = [5, 5, 5], means = [10, 16, 22], MSE = 4, df_error = 12.
    //    c = [-1, 0, 1], L = 12, sum(c_i^2 / n_i) = 0.4 => SS_trend = 360, F = 90, slope = 6.
    let groups = vec![
        GroupComparisonInput { index: 0, label: String::from("Dose0"), n: 5.0, mean: 10.0, sd: 2.0 },
        GroupComparisonInput { index: 1, label: String::from("Dose1"), n: 5.0, mean: 16.0, sd: 2.0 },
        GroupComparisonInput { index: 2, label: String::from("Dose2"), n: 5.0, mean: 22.0, sd: 2.0 },
    ];
    let tr = linear_trend_test(&groups, 4.0, 12.0).unwrap();
    assert_approx_eq(tr.ss_trend, 360.0, 1e-12, 1e-12, "Linear trend SS");
    assert_approx_eq(tr.f_statistic, 90.0, 1e-12, 1e-12, "Linear trend F");
    assert_approx_eq(tr.slope_estimate, 6.0, 1e-12, 1e-12, "Linear trend slope");
    assert_approx_eq(tr.p_value, f_sf(90.0, 1.0, 12.0).unwrap(), 1e-12, 1e-12, "Linear trend p");

    // 2. Nonzero trend with MSE == 0 => F = +inf, p = 0.0 (not F = 0, p = 1).
    let zero_mse_groups = vec![
        GroupComparisonInput { index: 0, label: String::from("D0"), n: 4.0, mean: 10.0, sd: 0.0 },
        GroupComparisonInput { index: 1, label: String::from("D1"), n: 4.0, mean: 15.0, sd: 0.0 },
        GroupComparisonInput { index: 2, label: String::from("D2"), n: 4.0, mean: 20.0, sd: 0.0 },
    ];
    let tr_inf = linear_trend_test(&zero_mse_groups, 0.0, 9.0).unwrap();
    assert!(tr_inf.ss_trend > 0.0);
    assert!(tr_inf.f_statistic.is_infinite() && tr_inf.f_statistic.is_sign_positive(), "expected +inf, got {}", tr_inf.f_statistic);
    assert_eq!(tr_inf.p_value, 0.0, "expected p = 0.0 when trend != 0 and MSE == 0");
    assert_approx_eq(tr_inf.slope_estimate, 5.0, 1e-12, 1e-12, "Zero-MSE trend slope");

    // 3. Zero linear trend with MSE == 0 => indeterminate 0/0 -> F = 0.0, p = 1.0.
    let flat_zero_mse = vec![
        GroupComparisonInput { index: 0, label: String::from("D0"), n: 4.0, mean: 10.0, sd: 0.0 },
        GroupComparisonInput { index: 1, label: String::from("D1"), n: 4.0, mean: 25.0, sd: 0.0 },
        GroupComparisonInput { index: 2, label: String::from("D2"), n: 4.0, mean: 10.0, sd: 0.0 },
    ];
    let tr_zero = linear_trend_test(&flat_zero_mse, 0.0, 9.0).unwrap();
    assert_eq!(tr_zero.ss_trend, 0.0);
    assert_eq!(tr_zero.f_statistic, 0.0);
    assert_eq!(tr_zero.p_value, 1.0);
    assert_eq!(tr_zero.slope_estimate, 0.0);
}
#[test]
fn dunn_rank_sum_and_linear_trend_never_emit_silent_unadjusted_output() {
    let groups = vec![
        GroupComparisonInput { index: 0, label: String::from("G1"), n: 5.0, mean: 10.0, sd: 1.5 },
        GroupComparisonInput { index: 1, label: String::from("G2"), n: 5.0, mean: 13.0, sd: 1.5 },
        GroupComparisonInput { index: 2, label: String::from("G3"), n: 5.0, mean: 17.0, sd: 1.5 },
    ];

    // LinearTrend preserves distinct MultiplicityProcedure variant instead of aliasing unadjusted None.
    assert_eq!(MultiplicityProcedure::from(MultiplicityMethod::LinearTrend), MultiplicityProcedure::LinearTrend);
    assert_eq!(MultiplicityProcedure::from(MultiplicityMethod::DunnRankSum), MultiplicityProcedure::DunnRankSum);

    // Parametric pairwise comparison paths reject both DunnRankSum and LinearTrend with Typed Errors.
    for method in [MultiplicityMethod::DunnRankSum, MultiplicityMethod::LinearTrend] {
        let spec = MultiplicitySpec { method, threshold: 0.05, report_confidence_intervals: true, control_column: None, selected_pairs: None };
        assert!(
            matches!(compare_groups_pairwise(&groups, 2.25, 12.0, &spec), Err(StatsError::InvalidParameter { .. })),
            "expected InvalidParameter for {method:?} on parametric pairwise path"
        );
    }

    // adjust_p_values applies Bonferroni FWER adjustment rather than raw pass-through.
    let raw = [0.01, 0.04, 0.20];
    for proc in [MultiplicityProcedure::DunnRankSum, MultiplicityProcedure::LinearTrend] {
        let (adj, is_fdr) = adjust_p_values(&raw, proc, 0.05);
        assert!(!is_fdr);
        assert_approx_eq(adj[0], 0.03, 1e-12, 1e-12, "Bonferroni adj[0]");
        assert_approx_eq(adj[1], 0.12, 1e-12, 1e-12, "Bonferroni adj[1]");
        assert_approx_eq(adj[2], 0.60, 1e-12, 1e-12, "Bonferroni adj[2]");
    }

    // Dunn rank-sum post-hoc with LinearTrend also applies Bonferroni rather than None.
    let dunn_lt = compare_dunn_ranks(
        &[(0, String::from("G1")), (1, String::from("G2")), (2, String::from("G3"))],
        &[5, 5, 5],
        &[3.0, 8.0, 13.0],
        15,
        0.0,
        &MultiplicitySpec {
            method: MultiplicityMethod::LinearTrend,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
    )
    .unwrap();
    for row in &dunn_lt {
        assert_approx_eq(row.adjusted_p_or_q, (row.raw_p * 3.0).min(1.0), 1e-12, 1e-12, "Dunn LinearTrend falls back to Bonferroni, not None");
    }
}
#[test]
fn dunnett_and_dunn_control_column_lookup_errors_on_missing_and_respects_sparse_indices() {
    let sparse_groups = vec![
        GroupComparisonInput { index: 1, label: String::from("Ctrl"), n: 5.0, mean: 10.0, sd: 1.5 },
        GroupComparisonInput { index: 3, label: String::from("Low"), n: 5.0, mean: 13.0, sd: 1.5 },
        GroupComparisonInput { index: 5, label: String::from("High"), n: 5.0, mean: 17.0, sd: 1.5 },
    ];
    assert!(matches!(
        compare_groups_with_procedure(&sparse_groups, 2.25, 12.0, MultiplicityProcedure::Dunnett { control_column: 0 }, 0.05, true),
        Err(StatsError::InvalidParameter { name: "control_column", .. })
    ));
    let ok_dunnett =
        compare_groups_with_procedure(&sparse_groups, 2.25, 12.0, MultiplicityProcedure::Dunnett { control_column: 3 }, 0.05, true).unwrap();
    assert_eq!(ok_dunnett.len(), 2);
    assert!(ok_dunnett.iter().all(|r| r.group_b == 3));

    let sparse_labels = [(1, String::from("Ctrl")), (3, String::from("Low")), (5, String::from("High"))];
    assert!(matches!(
        compare_dunn_ranks(
            &sparse_labels,
            &[5, 5, 5],
            &[3.0, 8.0, 13.0],
            15,
            0.0,
            &MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None
            },
        ),
        Err(StatsError::InvalidParameter { name: "control_column", .. })
    ));
    let ok_dunn = compare_dunn_ranks(
        &sparse_labels,
        &[5, 5, 5],
        &[3.0, 8.0, 13.0],
        15,
        0.0,
        &MultiplicitySpec {
            method: MultiplicityMethod::Dunnett { control_column: 3 },
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
    )
    .unwrap();
    assert_eq!(ok_dunn.len(), 2);
    assert!(ok_dunn.iter().all(|r| r.group_b == 3));
}
#[test]
fn multiplicity_unbalanced_dunnett_raw_p_and_multiple_row_bonferroni_adjustment() {
    // Unbalanced Dunnett (1955) with non-zero control_column: verify raw_p matches unadjusted Student t
    // on pooled MSE while adjusted_p_or_q matches exact multivariate-t Dunnett (unequal group sizes).
    let groups = vec![
        GroupComparisonInput { index: 0, label: String::from("T1"), n: 6.0, mean: 14.0, sd: 2.0 },
        GroupComparisonInput { index: 1, label: String::from("T2"), n: 5.0, mean: 16.5, sd: 2.0 },
        GroupComparisonInput { index: 2, label: String::from("Ctrl"), n: 8.0, mean: 11.0, sd: 2.0 },
        GroupComparisonInput { index: 3, label: String::from("T3"), n: 4.0, mean: 13.2, sd: 2.0 },
    ];
    let mse = 4.0;
    let df_error = 19.0;
    let rows = compare_groups_with_procedure(&groups, mse, df_error, MultiplicityProcedure::Dunnett { control_column: 2 }, 0.05, true).unwrap();
    assert_eq!(rows.len(), 3);
    let treat_ns = [6.0, 5.0, 4.0];
    for (row, &tn) in rows.iter().zip(treat_ns.iter()) {
        let se_diff = (mse * (1.0 / tn + 1.0 / 8.0)).sqrt();
        let t_val = row.mean_diff / se_diff;
        let expected_raw_p = student_t_two_sided_p(t_val, df_error).unwrap();
        let expected_adj_p = dunnett_two_sided_p(t_val.abs(), df_error, 8.0, &treat_ns).unwrap();
        assert_approx_eq(row.raw_p, expected_raw_p, 1e-12, 1e-12, "Unbalanced Dunnett raw_p");
        assert_approx_eq(row.adjusted_p_or_q, expected_adj_p, 1e-10, 1e-10, "Unbalanced Dunnett adj_p");
        assert!(row.raw_p < row.adjusted_p_or_q);
    }

    // Multiple row t-tests reject ANOVA-only procedures cleanly (#81) while applying Bonferroni directly.
    let row_labels = vec![String::from("R1"), String::from("R2"), String::from("R3")];
    let ga = vec![vec![10.0, 11.0, 12.0, 13.0], vec![10.0, 10.5, 11.0, 11.5], vec![1.0, 2.0, 3.0, 4.0]];
    let gb = vec![vec![14.0, 15.0, 16.0, 17.0], vec![10.1, 10.6, 11.1, 11.6], vec![2.0, 3.0, 4.0, 5.0]];
    for proc in [MultiplicityProcedure::LinearTrend, MultiplicityProcedure::DunnRankSum] {
        let err = multiple_row_t_tests(&row_labels, &ga, &gb, false, proc, 0.05).unwrap_err();
        assert!(matches!(err, StatsError::IncompatibleAnalysisSpec { .. }), "expected IncompatibleAnalysisSpec for {proc:?}, got {err:?}");
    }
    let mr_bonf = multiple_row_t_tests(&row_labels, &ga, &gb, false, MultiplicityProcedure::Bonferroni, 0.05).unwrap();
    assert_eq!(mr_bonf.len(), 3);
    for r in mr_bonf {
        assert_approx_eq(r.adjusted_p_or_q, (r.raw_p * 3.0).min(1.0), 1e-12, 1e-12, "Multiple row t-test Bonferroni");
    }
}
