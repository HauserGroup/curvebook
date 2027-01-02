//! One-way, two-way, three-way, factorial, nested, repeated-measures ANOVA,
//! sphericity, effect-size, and boundary regression tests.

use crate::common::{
    assert_close, build_grouped_grid, cell_ci_finite, cell_num, col_sheet, col_sheet_hint, group_input, group_input_slice, grouped_sheet_fill,
    nested_sheet, nested_table, presum_col_sheet, run_kind, run_kind_conf, run_kind_sel, scalar, spec_for, tab_by_id,
};
use curvebook_doc::{
    AnalysisKind, Cell, CellValue, ChecklistStatus, ColumnDesignHint, DataSheet, FactorialAnovaSpec, GroupedTable, MixedModelDfMethod,
    MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, NestedAnalysisSpec, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign,
    ResidualCovariance, ResultCell, ResultStatus, SubcolumnMode, SumOfSquaresType, TableArchetype, ThreeWayColumnGrouping, VariableRole,
};
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::{ConfidenceLevel, SafeClamp};
use curvebook_stats_anova::{
    FactorialObservations, RmSphericityCorrection, fit_factorial_anova, fit_multi_vc_reml, fit_multi_vc_reml_with_df_method,
    fit_random_intercept_reml, fit_random_intercept_reml_with_df_method, fit_rm_two_way_anova, fit_rm_two_way_anova_with_sphericity,
    fit_unstructured_rm_reml, fit_unstructured_rm_reml_with_df_method, nested_one_way_anova, ordinary_one_way_anova, ordinary_one_way_from_summary,
    rm_one_way_anova, run_factorial_anova, unequal_variance_one_way_anova,
};
use curvebook_stats_core::StatsError;
use curvebook_stats_core::multiplicity::linear_trend_test;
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
fn audit_30_31_unobserved_levels_and_one_way_ci_confidence() {
    // 1. Finding #30: unobserved/excluded levels dropped cleanly in 2-way, RM 2-way, 3-way, and MV factorial.
    let build_2w = |pad: bool| {
        let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(3), if pad { 3 } else { 2 }, if pad { 4 } else { 2 }).unwrap();
        (g.row_factor_title, g.column_factor_title) = ("Dose".into(), "Drug".into());
        (g.data_sets[0].title, g.data_sets[1].title) = ("Vehicle".into(), "Active".into());
        let data = [[[10.0, 11.0, 12.0], [15.0, 16.0, 17.0]], [[20.0, 22.0, 21.0], [31.0, 30.0, 32.0]]];
        for (ri, &r) in (if pad { [0, 2] } else { [0, 1] }).iter().enumerate() {
            g.row_titles[r] = format!("Dose{}", ri + 1);
            for c in 0..2 {
                for (s, &v) in data[ri][c].iter().enumerate() {
                    if !(ri == 1 && c == 0 && s == 2) {
                        g.data_sets[c].cells[r][s] = Cell::number(v);
                    }
                }
            }
        }
        if pad {
            g.data_sets[0].cells[1][0] = Cell::excluded_number(999.0);
            g.data_sets[2].cells[0][0] = Cell::excluded_number(777.0);
        }
        DataSheet::new("g2w", "G2W", TableArchetype::Grouped(g)).unwrap()
    };
    let fac_b = FactorialAnovaSpec {
        ss_type: SumOfSquaresType::TypeIII,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..Default::default()
    };
    let (r_t, r_p) = (
        run_kind(&build_2w(false), AnalysisKind::FactorialAnova(fac_b.clone())).unwrap(),
        run_kind(&build_2w(true), AnalysisKind::FactorialAnova(fac_b)).unwrap(),
    );
    for key in ["Dose: F", "Dose: P", "Drug: F", "Drug: P", "Dose × Drug: F", "MS residual"] {
        assert_close(scalar(&r_p, key), scalar(&r_t, key), 1e-12, key);
    }

    // RM 2-way with trailing blank/excluded row/col/sub stays balanced OLS; 3-way trailing blank row matches trimmed.
    let build_rm = |pad: bool| {
        let mut g =
            GroupedTable::new(SubcolumnMode::RawReplicates(if pad { 4 } else { 3 }), if pad { 4 } else { 3 }, if pad { 3 } else { 2 }).unwrap();
        let vals = [[[5.0, 6.0, 7.0], [8.0, 9.5, 10.5], [12.0, 13.0, 14.5]], [[7.0, 8.2, 9.1], [11.0, 12.0, 13.4], [15.5, 16.5, 17.8]]];
        for r in 0..2 {
            for c in 0..3 {
                for s in 0..3 {
                    g.data_sets[c].cells[r][s] = Cell::number(vals[r][c][s]);
                }
            }
        }
        if pad {
            g.data_sets[3].cells[0][0] = Cell::excluded_number(50.0);
            g.data_sets[0].cells[2][1] = Cell::excluded_number(60.0);
            g.data_sets[1].cells[0][3] = Cell::excluded_number(70.0);
        }
        DataSheet::new("grm", "GRM", TableArchetype::Grouped(g)).unwrap()
    };
    let rm_k = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
        fit_reml_on_missing: false,
        ..Default::default()
    });
    let (rm_t, rm_p) = (run_kind(&build_rm(false), rm_k.clone()).unwrap(), run_kind(&build_rm(true), rm_k).unwrap());
    for sc in &rm_t.scalars {
        assert_close(scalar(&rm_p, &sc.key), sc.value, 1e-12, &sc.key);
    }

    let build_mv = |pad: bool| {
        let base = [
            ("Low", "Ctrl", 10.0),
            ("Low", "Ctrl", 11.0),
            ("Low", "Drug", 15.0),
            ("Low", "Drug", 16.5),
            ("High", "Ctrl", 20.0),
            ("High", "Ctrl", 21.0),
            ("High", "Drug", 28.0),
            ("High", "Drug", 29.5),
            ("Low", "Ctrl", 12.0),
        ];
        let mut mv = MultipleVariablesTable::new(3, base.len() + if pad { 2 } else { 0 }).unwrap();
        (mv.variables[1].role, mv.variables[2].role) = (VariableRole::Categorical, VariableRole::Categorical);
        for (r, &(a, b, y)) in base.iter().enumerate() {
            (mv.variables[0].cells[r], mv.variables[1].cells[r], mv.variables[2].cells[r]) = (Cell::number(y), Cell::text(a), Cell::text(b));
        }
        if pad {
            mv.variables[0].cells[base.len()] = Cell::number(99.0);
            mv.variables[1].cells[base.len()] = Cell { value: CellValue::Text("Ghost".into()), excluded: true };
            mv.variables[2].cells[base.len()] = Cell::text("Ctrl");
            mv.variables[0].cells[base.len() + 1] = Cell::excluded_number(88.0);
            mv.variables[1].cells[base.len() + 1] = Cell::text("High");
            mv.variables[2].cells[base.len() + 1] = Cell::text("Ghost2");
        }
        DataSheet::new("mvf", "MVF", TableArchetype::MultipleVariables(mv)).unwrap()
    };
    let mvk = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        response_column: Some(0),
        multifactor_columns: vec![1, 2],
        ss_type: SumOfSquaresType::TypeIII,
        ..Default::default()
    });
    let (mvt, mvp) = (run_kind(&build_mv(false), mvk.clone()).unwrap(), run_kind(&build_mv(true), mvk).unwrap());
    for sc in &mvt.scalars {
        assert_close(scalar(&mvp, &sc.key), sc.value, 1e-12, &sc.key);
    }

    // 2. Confidence level propagates to raw one-way effect-size CI (#31) matching summary path.
    let (g1, g2, g3) = ([5.1, 5.4, 5.8, 6.0, 5.7], [7.2, 7.6, 7.9, 8.1, 7.5], [9.0, 9.4, 9.8, 10.1, 9.6]);
    let ow_sh = col_sheet("ow31", &[("A", &g1), ("B", &g2), ("C", &g3)]);
    let widths: Vec<f64> = [90.0, 95.0, 99.0]
        .into_iter()
        .map(|pct| {
            let ord = OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, compute_effect_sizes: true, ..Default::default() };
            let r = run_kind_conf(&ow_sh, AnalysisKind::OneWayAnova(ord), pct).unwrap();
            let t = tab_by_id(&r, "anova-table");
            let col = t.column_headers.iter().position(|h| h.contains(&format!("{pct}% CI"))).unwrap();
            let (lo, hi) = cell_ci_finite(&t.rows[0][col]);
            let c = ConfidenceLevel::from_percent(pct).unwrap();
            let raw = ordinary_one_way_anova(&[("A", &g1), ("B", &g2), ("C", &g3)], c).unwrap();
            let sum_in: Vec<_> =
                (0..3).map(|i| group_input(i, &raw.group_labels[i], raw.group_n[i] as f64, raw.group_means[i], raw.group_sds[i])).collect();
            let (slo, shi) = ordinary_one_way_from_summary(&sum_in, c).unwrap().effect_sizes.partial_eta_squared_ci.unwrap();
            assert_close(lo, slo, 1e-12, "CI lo");
            assert_close(hi, shi, 1e-12, "CI hi");
            hi - lo
        })
        .collect();
    assert!(widths[0] < widths[1] && widths[1] < widths[2]);
}
#[test]
fn audit_33_34_35_n1_group_welch_rm_and_friedman_posthoc() {
    // 3. n == 1 group keeps F = 27 and marks variance homogeneity unavailable; all-n1 KW H = 2 (#33).
    let n1_sh = col_sheet("n1", &[("S", &[5.0]), ("G2", &[1.0, 2.0, 3.0]), ("G3", &[7.0, 8.0, 9.0])]);
    let r_n1 = run_kind(&n1_sh, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova))).unwrap();
    assert_close(scalar(&r_n1, "F"), 27.0, 1e-12, "n==1 F");
    assert!(matches!(&tab_by_id(&r_n1, "variance-homogeneity").rows[0][4], ResultCell::Text(s) if s.contains("n < 2")));
    let kw_s = run_kind(
        &col_sheet("kw1", &[("1", &[1.0]), ("2", &[2.0]), ("3", &[3.0])]),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::KruskalWallis, ..Default::default() }),
    )
    .unwrap();
    assert_close(scalar(&kw_s, "Kruskal-Wallis H"), 2.0, 1e-12, "all-n1 KW H");

    // 4. Welch/BF post-tests (#34) & RM/Friedman post-hoc contracts (#35).
    let w_sh = col_sheet(
        "w34",
        &[("Ctrl", &[10.0, 10.2, 10.5, 9.8, 10.1]), ("Med", &[13.0, 14.5, 11.5, 15.0, 12.5]), ("High", &[20.0, 26.0, 14.0, 29.0, 17.0])],
    );
    let run_w = |method| {
        run_kind(
            &w_sh,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::BrownForsytheAndWelch,
                multiplicity: MultiplicitySpec {
                    method,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            }),
        )
    };
    assert!(run_w(MultiplicityMethod::None).unwrap().pairwise_comparisons.is_empty());
    assert_eq!(run_w(MultiplicityMethod::Dunnett { control_column: 0 }).unwrap().pairwise_comparisons.len(), 2);
    assert!(run_w(MultiplicityMethod::BenjaminiHochbergFdr).unwrap().pairwise_comparisons.iter().all(|c| c.is_fdr_q));
    assert!(run_w(MultiplicityMethod::LinearTrend).unwrap().tabs.iter().any(|t| t.id == "linear-trend"));
    assert!(run_w(MultiplicityMethod::TamhaneT2).unwrap().tabs.iter().any(|t| t.title.contains("Tamhane's T2")));
    assert!(
        run_w(MultiplicityMethod::TukeyHsd)
            .unwrap()
            .checklist
            .iter()
            .any(|c| c.assumption == "Post-hoc multiplicity procedure" && c.status == ChecklistStatus::Info)
    );
    assert!(matches!(run_w(MultiplicityMethod::DunnRankSum), Err(StatsError::IncompatibleAnalysisSpec { .. })));

    let rm_sh = col_sheet_hint(
        "rm35",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("T0", &[1.0, 2.0, 4.0, 5.0, 6.0, 7.0]), ("T1", &[3.0, 4.5, 6.0, 7.5, 8.0, 9.0]), ("T2", &[6.0, 7.0, 9.5, 11.0, 12.0, 13.0])],
    );
    for mixed_effects_reml in [false, true] {
        for bad in [MultiplicityMethod::GamesHowell, MultiplicityMethod::TamhaneT2, MultiplicityMethod::DunnettT3, MultiplicityMethod::DunnRankSum] {
            let ow = OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures,
                sphericity_correction: if !mixed_effects_reml {
                    curvebook_doc::RmSphericityCorrection::GreenhouseGeisser
                } else {
                    curvebook_doc::RmSphericityCorrection::None
                },
                mixed_effects_reml,
                multiplicity: MultiplicitySpec {
                    method: bad,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            };
            assert!(matches!(run_kind(&rm_sh, AnalysisKind::OneWayAnova(ow)), Err(StatsError::IncompatibleAnalysisSpec { .. })));
        }
    }
    let gg = run_kind(
        &rm_sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures,
            sphericity_correction: curvebook_doc::RmSphericityCorrection::GreenhouseGeisser,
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
    assert_close(cell_num(&tab_by_id(&gg, "multiple-comparisons").rows[0][3]), 5.0, 1e-12, "GG df=n-1");
    let fr = run_kind(
        &rm_sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::Friedman,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::DunnRankSum,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(fr.pairwise_comparisons.iter().find(|p| p.label_a == "T0" && p.label_b == "T2").unwrap().significant);
    let fr_t = run_kind(
        &rm_sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::Friedman,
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
    assert!(fr_t.pairwise_comparisons.is_empty());

    // 5. Summary ANOVA: fractional/non-finite n (#36), homogeneity not computable (R1-S02-08), RM/Friedman reject pre-summarized (FA-SEC06-01).
}
#[test]
fn audit_36_summary_anova_malformed_factorial_and_three_way_guards() {
    let conf = ConfidenceLevel::DEFAULT_95;
    for bad_n in [4.5, f64::NAN, f64::INFINITY] {
        let g = vec![group_input(0, "A", bad_n, 10.0, 1.5), group_input(1, "B", 5.0, 12.0, 1.5)];
        assert!(matches!(ordinary_one_way_from_summary(&g, conf), Err(StatsError::InvalidParameter { name: "group_n", .. })));
        assert!(matches!(unequal_variance_one_way_anova(&g), Err(StatsError::InvalidParameter { name: "group_n", .. })));
    }
    for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN] {
        let psh = presum_col_sheet("pre", mode, &[("G0", &[&[10.0, 1.5, 5.0]]), ("G1", &[&[13.0, 3.5, 5.0]]), ("G2", &[&[15.0, 2.0, 5.0]])]);
        for (m, sph) in [
            (OneWayMethod::RepeatedMeasures, curvebook_doc::RmSphericityCorrection::None),
            (OneWayMethod::RepeatedMeasures, curvebook_doc::RmSphericityCorrection::GreenhouseGeisser),
            (OneWayMethod::Friedman, curvebook_doc::RmSphericityCorrection::None),
        ] {
            assert!(matches!(
                run_kind(&psh, AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: m, sphericity_correction: sph, ..Default::default() })),
                Err(StatsError::RequiresRawReplicates)
            ));
        }
        if mode == SubcolumnMode::MeanSdN {
            let out = run_kind(&psh, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
            assert!(out.checklist.iter().any(|c| c.assumption.contains("Homogeneity") && c.status == ChecklistStatus::Info));
            assert_eq!(tab_by_id(&out, "variance-homogeneity").rows[0][0], ResultCell::Empty);
        }
    }
}
#[test]
fn audit_fa_sec06_03_malformed_factorial_three_way_and_zero_residual_rm() {
    // 6. Malformed FactorialObservations (FA-SEC06-03), ragged MV (R1-S05-01), three_way column counts (RV-91), linear-trend R^2 (RV-92), zero-residual RM (R1-S02-07), selected_data_sets (R1-X2-05).
    for (obs, is_dim) in [
        (
            FactorialObservations {
                factor_names: vec!["A".into(), "B".into()],
                factor_levels: vec![vec!["A1".into(), "A2".into()]],
                rows: vec![(vec![0, 0], 1.0), (vec![0, 1], 2.0), (vec![1, 0], 3.0)],
            },
            true,
        ),
        (
            FactorialObservations {
                factor_names: vec!["A".into(), "B".into()],
                factor_levels: vec![vec!["A1".into(), "A2".into()], vec!["B1".into(), "B2".into()]],
                rows: vec![(vec![0, 0], 1.0), (vec![0], 2.0), (vec![1, 1], 3.0)],
            },
            true,
        ),
        (
            FactorialObservations {
                factor_names: vec!["A".into(), "B".into()],
                factor_levels: vec![vec!["A1".into(), "A2".into()], vec!["B1".into(), "B2".into()]],
                rows: vec![(vec![0, 0], 1.0), (vec![0, 5], 2.0), (vec![1, 1], 3.0)],
            },
            false,
        ),
    ] {
        let err = fit_factorial_anova(&obs, 2, SumOfSquaresType::TypeIII).unwrap_err();
        assert!(
            if is_dim {
                matches!(err, StatsError::DimensionMismatch { expected: 2, actual: 1 })
            } else {
                matches!(err, StatsError::InvalidParameter { name: "factor_level_index", .. })
            },
            "unexpected error for malformed FactorialObservations: {err:?}"
        );
    }

    let rm_z = rm_one_way_anova(&[vec![1.0, 2.0, 4.0], vec![2.0, 3.0, 5.0], vec![3.0, 4.0, 6.0], vec![4.0, 5.0, 7.0]]).unwrap();
    assert!(rm_z.f_treatment.is_infinite() && rm_z.p_uncorrected == 0.0 && rm_z.p_greenhouse_geisser == 0.0 && rm_z.p_huynh_feldt == 0.0);
    assert_eq!(rm_one_way_anova(&vec![vec![5.0; 3]; 3]).unwrap().p_uncorrected, 1.0);

    for n_cols in [3_usize, 5, 6] {
        let sh = build_grouped_grid("g3w-bad", 2, n_cols, 2);
        for rm in [RepeatedMeasuresDesign::None, RepeatedMeasuresDesign::BothFactorsMatched] {
            let err = run_kind(
                &sh,
                AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                    three_way: true,
                    max_interaction_order: 3,
                    repeated_measures: rm,
                    ..Default::default()
                }),
            )
            .unwrap_err();
            assert!(matches!(err, StatsError::InvalidParameter { name: "three_way_column_count", value } if (value - n_cols as f64).abs() < 1e-12));
        }
    }
    let mut g4 = GroupedTable::new(SubcolumnMode::RawReplicates(4), 4, 2).unwrap();
    g4.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: "Drug".into(),
        factor_1_levels: ["Veh".into(), "Act".into()],
        factor_2_name: "Sex".into(),
        factor_2_levels: ["F".into(), "M".into()],
    });
    for (c, ds) in g4.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                if !(c == 3 && r == 1 && s == 3) {
                    *cell = Cell::number(12.0 + (c as f64) * 2.2 + (r as f64) * 3.1 + (s as f64) * 0.7);
                }
            }
        }
    }
    let r3w = run_kind(
        &DataSheet::new("g4-3w", "3W", TableArchetype::Grouped(g4)).unwrap(),
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            max_interaction_order: 3,
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(tab_by_id(&r3w, "factorial-anova").title, "Three-Way ANOVA");
    assert!(r3w.tabs.iter().any(|t| t.id == "mixed-reml"));

    // Linear trend R^2 in [0, 1] across one-way, RM, and Nested (RV-92).
    let lt_sh = col_sheet("lt", &[("D1", &[10.0, 12.0, 11.0, 13.0]), ("D2", &[25.0, 27.0, 26.0, 28.0]), ("D3", &[42.0, 40.0, 43.0, 41.0])]);
    let r_lt = run_kind(
        &lt_sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::LinearTrend,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let lt_t = tab_by_id(&r_lt, "linear-trend");
    let r2_ow = cell_num(&lt_t.rows[0][lt_t.column_headers.iter().position(|h| h == "R squared").unwrap()]);
    let aov_t = tab_by_id(&r_lt, "anova-table");
    let dt = linear_trend_test(
        &[
            group_input_slice(0, "D1", &[10.0, 12.0, 11.0, 13.0]),
            group_input_slice(1, "D2", &[25.0, 27.0, 26.0, 28.0]),
            group_input_slice(2, "D3", &[42.0, 40.0, 43.0, 41.0]),
        ],
        cell_num(&aov_t.rows[1][2]),
        cell_num(&aov_t.rows[1][1]),
    )
    .unwrap();
    assert!(dt.ss_trend > 100.0 && (0.0..=1.0).contains(&r2_ow));
    assert_approx_eq(r2_ow, dt.ss_trend / cell_num(&aov_t.rows[2][0]), 1e-12, 1e-12, "linear-trend R2");
    let nt_lt = nested_sheet(
        "nt-lt",
        &[
            ("G1", &[&[10.0, 10.4, 9.8], &[10.6, 10.2, 10.5], &[9.9, 10.3, 10.1]]),
            ("G2", &[&[20.0, 20.3, 19.7], &[20.5, 20.1, 20.4], &[19.8, 20.2, 20.0]]),
            ("G3", &[&[30.0, 30.2, 29.9], &[30.6, 30.1, 30.4], &[29.7, 30.3, 30.0]]),
        ],
    );
    let r_nt_lt = run_kind(
        &nt_lt,
        AnalysisKind::NestedComparison(NestedAnalysisSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::LinearTrend,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .unwrap();
    let nt_t = tab_by_id(&r_nt_lt, "linear-trend");
    let r2_nt = cell_num(&nt_t.rows[0][nt_t.column_headers.iter().position(|h| h == "R squared").unwrap()]);
    assert!((0.9..=1.0).contains(&r2_nt));

    // selected_data_sets skips poison middle column in Factorial, Nested, and Contingency (R1-X2-05).
    let g_full = grouped_sheet_fill("gf", 3, 2, 2, |c, r, s| {
        Some(if c == 1 { 1e7 * if r == 0 { 1.0 } else { -1.0 } } else { 10.0 + (c as f64) * 5.0 + (r as f64) * 4.0 + (s as f64) * 2.0 })
    });
    let g_two = grouped_sheet_fill("gt", 2, 2, 2, |c, r, s| Some(10.0 + (if c == 1 { 10.0 } else { 0.0 }) + (r as f64) * 4.0 + (s as f64) * 2.0));
    let r_sel = run_kind_sel(&g_full, AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()), vec![0, 2]).unwrap();
    let r_two = run_kind(&g_two, AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).unwrap();
    assert_eq!(r_sel.scalars, r_two.scalars);
    assert_close(cell_num(&r_sel.tabs[0].rows[1][1]), 1.0, 1e-12, "selected df_col == 1");
    let n_full = nested_sheet(
        "nf",
        &[("G0", &[&[10.0, 11.0], &[12.0, 13.0]]), ("P", &[&[1e6, 1.5e6], &[2e6, 2.5e6]]), ("G2", &[&[20.0, 21.0], &[22.0, 23.0]])],
    );
    let n_two = nested_sheet("nt", &[("G0", &[&[10.0, 11.0], &[12.0, 13.0]]), ("G2", &[&[20.0, 21.0], &[22.0, 23.0]])]);
    let n_k = AnalysisKind::NestedComparison(NestedAnalysisSpec { two_group_t_test: true, ..Default::default() });
    assert_eq!(scalar(&run_kind_sel(&n_full, n_k.clone(), vec![0, 2]).unwrap(), "Nested t"), scalar(&run_kind(&n_two, n_k).unwrap(), "Nested t"));

    // Ragged MV rows return DimensionMismatch (R1-S05-01).
    let mut mv_rag = MultipleVariablesTable::new(3, 4).unwrap();
    (mv_rag.variables[0].role, mv_rag.variables[1].role) = (VariableRole::Categorical, VariableRole::Categorical);
    for r in 0..4 {
        mv_rag.variables[0].cells[r] = Cell::text(if r < 2 { "A" } else { "B" });
        mv_rag.variables[1].cells[r] = Cell::text(if r % 2 == 0 { "X" } else { "Y" });
        mv_rag.variables[2].cells[r] = Cell::number((r + 1) as f64);
    }
    let mut rag_sh = DataSheet::new("rag", "Rag", TableArchetype::MultipleVariables(mv_rag)).unwrap();
    if let TableArchetype::MultipleVariables(t) = &mut rag_sh.archetype {
        t.variables[1].cells.pop();
    }
    assert!(matches!(
        run_kind(
            &rag_sh,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { multifactor_columns: vec![0, 1], response_column: Some(2), ..Default::default() })
        ),
        Err(StatsError::DimensionMismatch { expected: 4, actual: 3 })
    ));
}
#[test]
fn audit_37_109_reml_boundaries_collinearity_sphericity_and_nested() {
    // 1. RI REML large tau (eps=0.01, 0.001) + zero/ceiling boundary flags (#37).
    for eps in [0.01_f64, 0.001] {
        let mut x = Vec::new();
        let mut y = Vec::new();
        let mut cids = Vec::new();
        let means = [[1.0, 2.0, 3.0], [1.5, 2.5, 3.5]];
        let mut nt_data = [[Vec::new(), Vec::new(), Vec::new()], [Vec::new(), Vec::new(), Vec::new()]];
        for g in 0..2 {
            for b in 0..3 {
                for off in [-eps, 0.0, eps] {
                    let v = means[g][b] + off;
                    nt_data[g][b].push(v);
                    x.extend_from_slice(&[1.0, g as f64]);
                    y.push(v);
                    cids.push(g * 3 + b);
                }
            }
        }
        let reml = fit_random_intercept_reml(&DenseMatrix::from_row_major(18, 2, x).unwrap(), &y, &cids, &[("Group", 1, 1)]).unwrap();
        assert!(reml.converged && !reml.at_boundary);
        let ns = nested_sheet(
            "neps",
            &[("G0", &[&nt_data[0][0], &nt_data[0][1], &nt_data[0][2]]), ("G1", &[&nt_data[1][0], &nt_data[1][1], &nt_data[1][2]])],
        );
        let nested_f = scalar(&run_kind(&ns, AnalysisKind::NestedComparison(NestedAnalysisSpec::default())).unwrap(), "F (among groups)");
        MIXED_REML_AND_ANOVA.assert_case(
            "reml_large_tau_nested_f_p",
            &[
                ("f_statistic", reml.fixed_terms[0].f_statistic.unwrap().into()),
                ("p_value", reml.fixed_terms[0].p_value.unwrap().into()),
                ("nested_f", nested_f.into()),
            ],
        );
    }
    let x18 = DenseMatrix::from_row_major(18, 2, (0..18).flat_map(|i| [1.0, (i / 9) as f64]).collect()).unwrap();
    let cid18: Vec<usize> = (0..18).map(|i| i / 3).collect();
    let y_zero: Vec<f64> = (0..18).map(|i| ((i / 9) as f64) * 2.0 + [-1.0, 0.0, 1.0][i % 3]).collect();
    let r_z = fit_random_intercept_reml(&x18, &y_zero, &cid18, &[("G", 1, 1)]).unwrap();
    assert!(r_z.at_boundary && r_z.converged && r_z.sigma2_random.abs() < 1e-12);
    let y_ceil: Vec<f64> = (0..18).map(|i| [1.0, 2.0, 3.0][(i / 3) % 3] + 0.5 * ((i / 9) as f64)).collect();
    let r_c = fit_random_intercept_reml(&x18, &y_ceil, &cid18, &[("G", 1, 1)]).unwrap();
    assert!(r_c.at_boundary && !r_c.converged);

    // 2. Public REML invalid/overflowing term ranges (FA-SEC06-04).
    let x_f = DenseMatrix::from_row_major(6, 3, vec![1.0, 1.0, 1.0, 1.0, 1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0, 1.0, -1.0, -1.0])
        .unwrap();
    let y6 = [10.0, 11.2, 12.1, 13.4, 10.5, 13.0];
    let (c6, t6) = ([0, 0, 1, 1, 2, 2], [0, 1, 0, 1, 0, 1]);
    let g6 = DenseMatrix::from_row_major(6, 6, (0..36).map(|i| if c6[i / 6] == c6[i % 6] { 1.0 } else { 0.0 }).collect()).unwrap();
    let lbls = vec!["T0".into(), "T1".into()];
    for bad_t in [[("T", 4, 1)], [("T", usize::MAX, 1)], [("T", 1, usize::MAX)]] {
        assert!(matches!(fit_random_intercept_reml(&x_f, &y6, &c6, &bad_t), Err(StatsError::InvalidParameter { name: "terms", .. })));
        assert!(matches!(
            fit_random_intercept_reml_with_df_method(&x_f, &y6, &c6, &bad_t, MixedModelDfMethod::Satterthwaite),
            Err(StatsError::InvalidParameter { name: "terms", .. })
        ));
        assert!(matches!(fit_multi_vc_reml(&x_f, &y6, &[("S", g6.clone(), 3)], &bad_t), Err(StatsError::InvalidParameter { name: "terms", .. })));
        assert!(matches!(
            fit_multi_vc_reml_with_df_method(&x_f, &y6, &[("S", g6.clone(), 3)], &bad_t, MixedModelDfMethod::Satterthwaite),
            Err(StatsError::InvalidParameter { name: "terms", .. })
        ));
        assert!(matches!(fit_unstructured_rm_reml(&x_f, &y6, &c6, &t6, &lbls, &bad_t), Err(StatsError::InvalidParameter { name: "terms", .. })));
        assert!(matches!(
            fit_unstructured_rm_reml_with_df_method(&x_f, &y6, &c6, &t6, &lbls, &bad_t, MixedModelDfMethod::Satterthwaite),
            Err(StatsError::InvalidParameter { name: "terms", .. })
        ));
    }

    // 3. All-missing-cell CS RM REML collinearity (FA-SEC06-05), Multi-VC diagnostics (FA-SEC06-06), & #109 fit_reml_on_missing=false.
    let miss_cell = grouped_sheet_fill("mc", 2, 2, 4, |c, r, s| match (c, r) {
        (0, 0) => Some([10.0, 10.4, 9.8, 10.2][s]),
        (0, 1) => Some([14.0, 14.3, 13.7, 14.1][s]),
        (1, 0) => Some([12.5, 12.9, 12.1, 12.7][s]),
        _ => None,
    });
    for design in [RepeatedMeasuresDesign::ColumnFactorMatched, RepeatedMeasuresDesign::RowFactorMatched, RepeatedMeasuresDesign::BothFactorsMatched]
    {
        let f = FactorialAnovaSpec {
            repeated_measures: design,
            residual_covariance: ResidualCovariance::CompoundSymmetry,
            fit_reml_on_missing: true,
            ..Default::default()
        };
        let res = run_factorial_anova(&miss_cell, &spec_for("r", "mc", AnalysisKind::FactorialAnova(f.clone())), &f).unwrap();
        assert_eq!(res.status, ResultStatus::UpToDate);
    }
    let rm_miss = grouped_sheet_fill("rm109", 2, 3, 3, |c, r, s| {
        if r == 1 && c == 1 && s == 2 { None } else { Some(10.0 + (r as f64) * 2.0 + (c as f64) * 5.0 + (s as f64)) }
    });
    let rm_full = grouped_sheet_fill("rm109f", 2, 3, 3, |c, r, s| Some(10.0 + (r as f64) * 2.0 + (c as f64) * 5.0 + (s as f64)));
    let no_reml = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
        fit_reml_on_missing: false,
        mixed_effects_reml: false,
        ..Default::default()
    };
    assert!(matches!(run_kind(&rm_miss, AnalysisKind::FactorialAnova(no_reml.clone())), Err(StatsError::InsufficientSampleSize { .. })));
    for (sh, fac, needle) in [
        (&rm_miss, FactorialAnovaSpec { fit_reml_on_missing: true, ..no_reml.clone() }, "Compound Symmetry"),
        (
            &rm_miss,
            FactorialAnovaSpec { fit_reml_on_missing: true, residual_covariance: ResidualCovariance::Unstructured, ..no_reml.clone() },
            "Unstructured",
        ),
        (&rm_full, no_reml, "Classical balanced"),
    ] {
        let r = run_kind(sh, AnalysisKind::FactorialAnova(fac)).unwrap();
        assert!(
            r.checklist
                .iter()
                .find(|c| c.assumption == "Repeated-measures estimator")
                .unwrap()
                .diagnostic_metric
                .as_deref()
                .unwrap()
                .contains(needle)
        );
    }
}
#[test]
fn audit_rv29_30_sphericity_and_nested_reml_guards() {
    // 4. Lecoutre (1991) split-plot HF (RV-29) & n=2 rank-1 1/(k-1) lower bound (RV-30).
    let base: [[f64; 4]; 4] = [[1.0, 2.0, 3.0, 11.0], [2.0, 3.0, 2.0, 15.0], [0.0, 1.0, 4.0, 8.0], [3.0, 2.0, 3.0, 16.0]];
    let mut sp_data = Vec::new();
    for (s, base_row) in base.iter().enumerate() {
        let g1: Vec<f64> =
            base_row.iter().enumerate().map(|(t, &b)| b + 5.0 + 0.5 * (t as f64) + if s % 2 == 0 { 0.3 } else { -0.3 } * (t as f64)).collect();
        let g2: Vec<f64> =
            base_row.iter().enumerate().map(|(t, &b)| b + 10.0 + (t as f64) + if s < 2 { 0.2 } else { -0.2 } * ((t * t) as f64)).collect();
        sp_data.push(vec![base_row.to_vec(), g1, g2]);
    }
    let sph = fit_rm_two_way_anova(&sp_data, "Group", "Time", RepeatedMeasuresDesign::ColumnFactorMatched).unwrap().1.unwrap();
    let exp_lec = (((10.0 * 3.0 * sph.greenhouse_geisser_eps) - 2.0) / (3.0 * (9.0 - 3.0 * sph.greenhouse_geisser_eps)))
        .clamp_or_lo(sph.greenhouse_geisser_eps, 1.0);
    assert_approx_eq(sph.huynh_feldt_eps, exp_lec, 1e-12, 1e-12, "Lecoutre 1991 HF");

    for subjs in [vec![vec![10.0, 12.0, 15.0, 22.0], vec![11.0, 15.0, 14.0, 30.0]], vec![vec![10.0, 12.0, 15.0, 22.0], vec![20.0, 22.0, 25.0, 32.0]]]
    {
        let rm = rm_one_way_anova(&subjs).unwrap();
        assert_approx_eq(rm.sphericity.greenhouse_geisser_eps, 1.0 / 3.0, 1e-12, 1e-12, "n=2 GG 1/3");
        assert_approx_eq(rm.sphericity.huynh_feldt_eps, 1.0 / 3.0, 1e-12, 1e-12, "n=2 HF 1/3");
        assert!(rm.sphericity.mauchly_p.is_nan());
    }
    let tw2 =
        vec![vec![vec![10.0, 12.0, 16.0, 25.0], vec![14.0, 18.0, 21.0, 33.0]], vec![vec![11.0, 15.0, 15.0, 31.0], vec![16.0, 17.0, 26.0, 40.0]]];
    let f2 =
        fit_rm_two_way_anova_with_sphericity(&tw2, "R", "C", RepeatedMeasuresDesign::BothFactorsMatched, RmSphericityCorrection::GreenhouseGeisser)
            .unwrap();
    assert_approx_eq(f2.sphericities.row.unwrap().greenhouse_geisser_eps, 1.0, 1e-12, 1e-12, "2-lvl sph=1");
    assert_approx_eq(f2.sphericities.column.unwrap().greenhouse_geisser_eps, 1.0 / 3.0, 1e-12, 1e-12, "4-lvl n=2 sph=1/3");

    // 5. Nested error variants & ignored-text disclosure (FA-SEC06-10).
    let nt3 = nested_table(&[("A", &[&[10.0, 10.1], &[11.0, 11.1]]), ("B", &[&[13.0, 13.1], &[14.0, 14.1]]), ("C", &[&[16.0, 16.1], &[17.0, 17.1]])]);
    assert!(matches!(nested_one_way_anova(&nt3, true), Err(StatsError::InvalidParameter { name: "nested_t_test_groups", value }) if value == 3.0));
    let nt1 = nested_table(&[("A", &[&[10.0, 10.1], &[11.0, 11.1]])]);
    assert!(matches!(
        nested_one_way_anova(&nt1, true),
        Err(StatsError::InsufficientSampleSize { context: "nested ANOVA groups", required: 2, actual: 1 })
    ));
    let mut nt2 = nested_table(&[
        ("A", &[&[10.0, 10.2, 10.4, 10.5], &[11.0, 11.2, 11.4, 11.5]]),
        ("B", &[&[14.0, 14.2, 14.4, 14.5], &[15.0, 15.2, 15.4, 15.5]]),
    ]);
    nt2.groups[0].cells[3][1] = Cell::text("ND");
    let r_nt2 = run_kind(
        &DataSheet::new("nt2nd", "NT2", TableArchetype::Nested(nt2)).unwrap(),
        AnalysisKind::NestedComparison(NestedAnalysisSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(r_nt2.tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["nested-anova", "variance-components", "group-descriptives"]);
    assert!(r_nt2.checklist.iter().any(|c| c.assumption == "Numeric input validation" && c.status == ChecklistStatus::Warn));
}

#[test]
fn extreme_scale_invariance_for_anova_bartlett_sphericity_heteroscedasticity_and_rm_dunnett() {
    use curvebook_doc::{FactorialAnovaSpec, GroupedTable, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign, SubcolumnMode};
    use curvebook_stats_anova::{FactorialObservations, fit_factorial_anova, variance_homogeneity_tests};

    // 1. ordinary_one_way_anova + Bartlett homogeneity at 1e-160 and 1e160.
    let g1 = [1.0, 2.0, 3.0, 2.5, 1.5];
    let g2 = [10.0, 14.0, 18.0, 12.0, 16.0];
    let g3 = [30.0, 42.0, 54.0, 36.0, 48.0];
    let conf = ConfidenceLevel::DEFAULT_95;
    let ow_base = ordinary_one_way_anova(&[("G1", &g1), ("G2", &g2), ("G3", &g3)], conf).unwrap();
    let vh_base = variance_homogeneity_tests(&[&g1, &g2, &g3]).unwrap();
    assert!(vh_base.bartlett_chi2 > 5.0 && vh_base.bartlett_p < 0.05);
    for &scale in &[1e-160_f64, 1e160_f64] {
        let s1: Vec<f64> = g1.iter().map(|&x| x * scale).collect();
        let s2: Vec<f64> = g2.iter().map(|&x| x * scale).collect();
        let s3: Vec<f64> = g3.iter().map(|&x| x * scale).collect();
        let ow_s = ordinary_one_way_anova(&[("G1", &s1), ("G2", &s2), ("G3", &s3)], conf).unwrap();
        assert_approx_eq(ow_s.f_statistic, ow_base.f_statistic, 1e-11, 1e-11, "one-way F scale invariance");
        assert_approx_eq(ow_s.p_value, ow_base.p_value, 1e-11, 1e-11, "one-way P scale invariance");
        assert_approx_eq(ow_s.r_squared, ow_base.r_squared, 1e-12, 1e-12, "one-way R2 scale invariance");
        assert_approx_eq(ow_s.effect_sizes.eta_squared, ow_base.effect_sizes.eta_squared, 1e-12, 1e-12, "eta2 scale invariance");
        assert_approx_eq(ow_s.effect_sizes.omega_squared, ow_base.effect_sizes.omega_squared, 1e-12, 1e-12, "omega2 scale invariance");

        let vh_s = variance_homogeneity_tests(&[&s1, &s2, &s3]).unwrap();
        assert_approx_eq(vh_s.bartlett_chi2, vh_base.bartlett_chi2, 1e-10, 1e-10, "Bartlett chi2 scale invariance");
        assert_approx_eq(vh_s.bartlett_p, vh_base.bartlett_p, 1e-10, 1e-10, "Bartlett P scale invariance");
    }

    // 2. + rm_one_way_anova and sphericity at 1e±85 and 1e±160.
    let blocks: Vec<Vec<f64>> = vec![
        vec![10.0, 12.0, 15.0, 22.0],
        vec![11.0, 15.0, 14.0, 30.0],
        vec![13.0, 14.0, 19.0, 25.0],
        vec![9.0, 11.0, 16.0, 28.0],
        vec![12.0, 16.0, 18.0, 34.0],
        vec![14.0, 15.0, 20.0, 29.0],
    ];
    let rm_base = rm_one_way_anova(&blocks).unwrap();
    assert!(rm_base.sphericity.mauchly_w.is_finite() && rm_base.sphericity.mauchly_p.is_finite());
    for &scale in &[1e-85_f64, 1e85_f64, 1e-160_f64, 1e160_f64] {
        let b_s: Vec<Vec<f64>> = blocks.iter().map(|r| r.iter().map(|&v| v * scale).collect()).collect();
        let rm_s = rm_one_way_anova(&b_s).unwrap();
        assert_approx_eq(rm_s.f_treatment, rm_base.f_treatment, 1e-10, 1e-10, "RM F_treatment scale invariance");
        assert_approx_eq(rm_s.p_uncorrected, rm_base.p_uncorrected, 1e-10, 1e-10, "RM P scale invariance");
        assert_approx_eq(rm_s.partial_eta_squared, rm_base.partial_eta_squared, 1e-11, 1e-11, "RM partial eta2 scale invariance");
        assert_approx_eq(rm_s.sphericity.mauchly_w, rm_base.sphericity.mauchly_w, 1e-10, 1e-10, "Mauchly W scale invariance");
        assert_approx_eq(rm_s.sphericity.mauchly_p, rm_base.sphericity.mauchly_p, 1e-10, 1e-10, "Mauchly P scale invariance");
        assert_approx_eq(rm_s.sphericity.greenhouse_geisser_eps, rm_base.sphericity.greenhouse_geisser_eps, 1e-10, 1e-10, "GG eps scale invariance");
        assert_approx_eq(rm_s.sphericity.huynh_feldt_eps, rm_base.sphericity.huynh_feldt_eps, 1e-10, 1e-10, "HF eps scale invariance");
    }

    // 3. nested_one_way_anova at 1e-160 and 1e160.
    let nt_base = nested_table(&[
        ("A", &[&[10.0, 10.4, 10.8], &[11.2, 11.6, 12.0], &[9.6, 10.0, 10.4]]),
        ("B", &[&[15.0, 15.5, 16.0], &[16.5, 17.0, 17.5], &[14.5, 15.0, 15.5]]),
    ]);
    let n_base = nested_one_way_anova(&nt_base, true).unwrap();
    for &scale in &[1e-160_f64, 1e160_f64] {
        let mut nt_s = nt_base.clone();
        for grp in &mut nt_s.groups {
            for row in &mut grp.cells {
                for cell in row {
                    if let Some(v) = cell.active_number() {
                        *cell = Cell::number(v * scale);
                    }
                }
            }
        }
        let n_s = nested_one_way_anova(&nt_s, true).unwrap();
        assert_approx_eq(n_s.f_among_groups, n_base.f_among_groups, 1e-6, 1e-6, "nested F_groups scale invariance");
        assert_approx_eq(n_s.p_among_groups, n_base.p_among_groups, 1e-6, 1e-6, "nested P_groups scale invariance");
        assert_approx_eq(n_s.f_among_subclusters, n_base.f_among_subclusters, 1e-10, 1e-10, "nested F_sub scale invariance");
        assert_approx_eq(n_s.p_among_subclusters, n_base.p_among_subclusters, 1e-10, 1e-10, "nested P_sub scale invariance");
        assert_approx_eq(n_s.icc_subclusters, n_base.icc_subclusters, 1e-6, 1e-6, "nested ICC scale invariance");
    }

    // 4. fit_factorial_anova (Type I & Type III) at 1e-160 and 1e160.
    let fac_rows: Vec<(Vec<usize>, f64)> = vec![
        (vec![0, 0], 10.0),
        (vec![0, 0], 11.2),
        (vec![0, 0], 10.5),
        (vec![0, 1], 14.0),
        (vec![0, 1], 15.5),
        (vec![0, 1], 14.8),
        (vec![1, 0], 18.0),
        (vec![1, 0], 19.3),
        (vec![1, 0], 18.7),
        (vec![1, 1], 27.0),
        (vec![1, 1], 29.0),
        (vec![1, 1], 28.2),
    ];
    for ss_type in [SumOfSquaresType::TypeIII, SumOfSquaresType::TypeI] {
        let make_obs = |scale: f64| FactorialObservations {
            factor_names: vec![String::from("A"), String::from("B")],
            factor_levels: vec![vec![String::from("A1"), String::from("A2")], vec![String::from("B1"), String::from("B2")]],
            rows: fac_rows.iter().map(|(lv, y)| (lv.clone(), y * scale)).collect(),
        };
        let f_base = fit_factorial_anova(&make_obs(1.0), 2, ss_type).unwrap();
        for &scale in &[1e-160_f64, 1e160_f64] {
            let f_s = fit_factorial_anova(&make_obs(scale), 2, ss_type).unwrap();
            for (t_s, t_b) in f_s.terms.iter().zip(f_base.terms.iter()) {
                assert_approx_eq(t_s.f_statistic.unwrap(), t_b.f_statistic.unwrap(), 1e-10, 1e-10, "factorial F scale invariance");
                assert_approx_eq(t_s.p_value.unwrap(), t_b.p_value.unwrap(), 1e-10, 1e-10, "factorial P scale invariance");
                assert_approx_eq(
                    t_s.partial_eta_squared.unwrap(),
                    t_b.partial_eta_squared.unwrap(),
                    1e-11,
                    1e-11,
                    "factorial partial eta2 scale invariance",
                );
            }
        }
    }

    // 5. Spearman heteroscedasticity on small-scale (1e-12) GroupedTable preserves rho & P.
    let make_grouped_fac = |scale: f64| {
        let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 2).unwrap();
        gt.row_titles = vec![String::from("Low"), String::from("High")];
        gt.data_sets[0].title = String::from("A");
        gt.data_sets[1].title = String::from("B");
        let vals: [[[f64; 4]; 2]; 2] = [[[1.0, 1.1, 0.9, 1.05], [5.0, 5.5, 4.5, 5.2]], [[10.0, 11.5, 8.5, 10.8], [20.0, 24.0, 16.0, 22.0]]];
        for r in 0..2 {
            for c in 0..2 {
                for s in 0..4 {
                    gt.data_sets[c].cells[r][s] = Cell::number(vals[r][c][s] * scale);
                }
            }
        }
        DataSheet::new("fac-het", "Fac Het", TableArchetype::Grouped(gt)).unwrap()
    };
    let fac_spec = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::None,
        heteroscedasticity_test: true,
        ..Default::default()
    });
    let het_base = run_kind(&make_grouped_fac(1.0), fac_spec.clone()).unwrap();
    let rho_base = het_base.scalars.iter().find(|s| s.key == "Heteroscedasticity Spearman rho").unwrap().value;
    let p_base = het_base.scalars.iter().find(|s| s.key == "Heteroscedasticity P").unwrap().value;
    for &scale in &[1e-12_f64, 1e-160_f64] {
        let het_s = run_kind(&make_grouped_fac(scale), fac_spec.clone()).unwrap();
        assert!(het_s.tabs.iter().any(|t| t.id == "heteroscedasticity"), "scale={scale:e}: heteroscedasticity tab dropped");
        let rho_s = het_s.scalars.iter().find(|s| s.key == "Heteroscedasticity Spearman rho").unwrap().value;
        let p_s = het_s.scalars.iter().find(|s| s.key == "Heteroscedasticity P").unwrap().value;
        assert_approx_eq(rho_s, rho_base, 1e-12, 1e-12, "Spearman heteroscedasticity rho scale invariance");
        assert_approx_eq(p_s, p_base, 1e-12, 1e-12, "Spearman heteroscedasticity P scale invariance");
    }

    // 6. RM non-sphericity Dunnett vs control at 1e-160 and 1e160 matches unit scale.
    let make_rm_sheet = |scale: f64| {
        let c0: Vec<f64> = blocks.iter().map(|r| r[0] * scale).collect();
        let c1: Vec<f64> = blocks.iter().map(|r| r[1] * scale).collect();
        let c2: Vec<f64> = blocks.iter().map(|r| r[2] * scale).collect();
        let c3: Vec<f64> = blocks.iter().map(|r| r[3] * scale).collect();
        col_sheet("rm-dunnett-scale", &[("Ctrl", &c0), ("T1", &c1), ("T2", &c2), ("T3", &c3)])
    };
    let rm_dun_spec = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        method: OneWayMethod::RepeatedMeasures,
        sphericity_correction: curvebook_doc::RmSphericityCorrection::GreenhouseGeisser,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..Default::default() },
        ..Default::default()
    });
    let dun_base = run_kind(&make_rm_sheet(1.0), rm_dun_spec.clone()).unwrap();
    let mc_base = tab_by_id(&dun_base, "multiple-comparisons");
    assert_eq!(dun_base.pairwise_comparisons.len(), 3);
    for &scale in &[1e-160_f64, 1e160_f64] {
        let dun_s = run_kind(&make_rm_sheet(scale), rm_dun_spec.clone()).unwrap();
        let mc_s = tab_by_id(&dun_s, "multiple-comparisons");
        assert_eq!(dun_s.pairwise_comparisons.len(), 3);
        for (idx, (p_s, p_b)) in dun_s.pairwise_comparisons.iter().zip(dun_base.pairwise_comparisons.iter()).enumerate() {
            assert_approx_eq(p_s.raw_p_or_q, p_b.raw_p_or_q, 1e-8, 1e-8, "RM Dunnett adj_p scale invariance");
            let se_b = mc_base.rows[idx][1].as_f64().unwrap();
            let se_s = mc_s.rows[idx][1].as_f64().unwrap();
            assert!((se_s - se_b * scale).abs() <= 1e-10 * (se_b * scale).abs(), "RM Dunnett SE scale invariance");
            let t_b = mc_base.rows[idx][2].as_f64().unwrap();
            let t_s = mc_s.rows[idx][2].as_f64().unwrap();
            assert_approx_eq(t_s, t_b, 1e-10, 1e-10, "RM Dunnett t scale invariance");
        }
    }
}

#[test]
fn grouped_three_way_blank_fifth_column_message_and_explicit_selection() {
    let mut g4 = GroupedTable::new(SubcolumnMode::RawReplicates(3), 4, 2).unwrap();
    let mut g5 = GroupedTable::new(SubcolumnMode::RawReplicates(3), 5, 2).unwrap();
    g5.data_sets[4].title = String::from("BlankExtra");
    for c in 0..4 {
        for r in 0..2 {
            for s in 0..3 {
                let v = 10.0 + (c as f64) * 3.5 + (r as f64) * 4.0 + (s as f64) * 0.6;
                g4.data_sets[c].cells[r][s] = Cell::number(v);
                g5.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    let sh4 = DataSheet::new("g4-base", "G4", TableArchetype::Grouped(g4)).unwrap();
    let sh5 = DataSheet::new("g5-extra", "G5", TableArchetype::Grouped(g5)).unwrap();
    let kind = AnalysisKind::FactorialAnova(FactorialAnovaSpec { three_way: true, max_interaction_order: 3, ..Default::default() });

    // Without selecting 4 columns, a 5-column Grouped table (even with a blank 5th column) fails with a clear message.
    let err = run_kind(&sh5, kind.clone()).unwrap_err();
    assert!(matches!(err, StatsError::InvalidParameter { name: "three_way_column_count", value } if (value - 5.0).abs() < 1e-12));
    let msg = err.to_string();
    assert!(msg.contains("exactly 4 columns"), "expected 4-column requirement in message: {msg}");
    assert!(msg.contains("2×2"), "expected 2×2 between-column factors mention in message: {msg}");
    assert!(msg.contains("got 5"), "expected actual column count 5 in message: {msg}");
    assert!(msg.contains("select 4 columns"), "expected explicit-selection remediation in message: {msg}");

    // Explicitly selecting the 4 populated columns succeeds and matches the 4-column Grouped table identically.
    let base = run_kind(&sh4, kind.clone()).unwrap();
    let sel = run_kind_sel(&sh5, kind, vec![0, 1, 2, 3]).unwrap();
    assert_eq!(tab_by_id(&sel, "factorial-anova").rows, tab_by_id(&base, "factorial-anova").rows);
}
