//! Two-group parametric and nonparametric tests (Student/Welch/paired/ratio/one-sample/multiple-row,
//! pre-summarized t-tests, Bland-Altman, Wilcoxon/Pratt, Hodges-Lehmann, paired sign test).

use crate::common::{
    assert_all_sheet_numbers_finite, assert_close, cell_num, cell_p_stars, col_sheet, col_sheet_hint, grouped_sheet, grouped_sheet_fill,
    mv_cells_sheet, mv_num_sheet, presum_col_sheet, row_cell, run_kind, run_kind_sel, scalar, scalar_ds, scalar_opt, tab_by_id, tab_by_kind,
    xy_multi_sheet,
};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BlandAltmanSpec, Cell, ChecklistStatus, CiBound, ColumnDesignHint, ColumnTable, ConfidenceLevel, DataSheet,
    MultipleRowTestsSpec, MultiplicitySpec, ResultCell, ResultTabKind, SequenceProgression, SheetId, SubcolumnMode, TableArchetype, TwoGroupMethod,
    TwoGroupSpec, VariableRole, XColumnMode, XyTable,
};
use curvebook_math::dist::norm_sf;
use curvebook_math::{MathError, SafeClamp};
use curvebook_stats::StatsError;
use curvebook_stats::column::{one_sample_t_test, one_sample_wilcoxon};
use curvebook_stats::multiplicity::MultiplicityProcedure;
use curvebook_stats::run_analysis;
use curvebook_stats::two_group::{
    MannWhitneyPMethod, bland_altman, f_test_variances, mann_whitney_u, mann_whitney_u_with_method, multiple_row_t_tests,
    one_sample_t_test_from_summary, paired_sign_test, paired_t_test, ratio_paired_t_test, unpaired_t_test, unpaired_t_test_from_summary,
    welch_t_test, welch_t_test_from_summary, wilcoxon_matched_pairs,
};
use curvebook_testkit::assert_approx_eq;

#[test]
fn audit_04_104_bland_altman_xy_modes_replicates_percent_and_scale() {
    let xs = [10.0, 20.0, 30.0, 40.0, 50.0, 60.0];
    let y1 = [11.0, 19.0, 32.0, 39.0, 51.0, 58.0];
    let y2 = [100.0, 200.0, 300.0, 400.0, 500.0, 600.0];
    let one_y = xy_multi_sheet("ba-1y", &xs, &[("Method B", &y1)]);
    let two_y = xy_multi_sheet("ba-2y", &xs, &[("Method B", &y1), ("Method C", &y2)]);
    let exp_xy = bland_altman(&xs, &y1, false, ConfidenceLevel::DEFAULT_95).unwrap();
    let exp_yy = bland_altman(&y1, &y2, false, ConfidenceLevel::DEFAULT_95).unwrap();

    let ba = |a, b, pct, xy_cmp| {
        AnalysisKind::BlandAltman(BlandAltmanSpec { column_a: a, column_b: b, percent_difference: pct, xy_compare_x_vs_y: xy_cmp })
    };

    // Valid XY mode matrix (Some(true) stays X vs Y[0], Some(false) compares Y[a] vs Y[b], None legacy).
    for (label, sheet, kind, exp_bias) in [
        ("locked 1y", &one_y, ba(0, 1, false, Some(true)), exp_xy.bias),
        ("locked 2y", &two_y, ba(0, 1, false, Some(true)), exp_xy.bias),
        ("y-vs-y 2y", &two_y, ba(0, 1, false, Some(false)), exp_yy.bias),
        ("legacy 1y", &one_y, ba(0, 1, false, None), exp_xy.bias),
        ("legacy 2y", &two_y, ba(0, 1, false, None), exp_yy.bias),
    ] {
        let res = run_kind(sheet, kind).unwrap();
        assert_close(scalar_ds(&res, "Bias", None), exp_bias, 1e-12, label);
        if label == "locked 2y" {
            assert_eq!(tab_by_id(&res, "bland-altman-summary").column_headers, vec![String::from("X vs. Method B")]);
        }
    }

    // Invalid / equal XY column index matrix.
    for (sheet, kind, expect_missing) in [
        (&two_y, ba(0, 2, false, Some(true)), true),
        (&one_y, ba(0, 1, false, Some(false)), true),
        (&one_y, ba(99, 98, false, None), true),
        (&one_y, ba(0, 98, false, None), true),
        (&two_y, ba(0, 5, false, None), true),
        (&one_y, ba(0, 0, false, None), false),
        (&two_y, ba(0, 0, false, None), false),
    ] {
        let err = run_kind(sheet, kind).unwrap_err();
        if expect_missing {
            assert!(matches!(err, StatsError::MissingColumn { .. }), "expected MissingColumn, got {err:?}");
        } else {
            assert!(matches!(err, StatsError::InvalidParameter { name: "column_b", .. }), "expected equal column_b err, got {err:?}");
        }
    }

    // XY RawReplicates(2) Y[A] vs Y[B], X vs Y[0] text/missing, and GeneratedSequence X tracking.
    let mut xy_rep = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 4).unwrap();
    for r in 0..4 {
        let base = ((r + 1) * 10) as f64;
        xy_rep.set_x_cell(r, Cell::number((r + 1) as f64)).unwrap();
        xy_rep.data_sets[0].cells[r] = vec![Cell::number(base), if r == 2 { Cell::text("ND") } else { Cell::number(base + 2.0) }];
        xy_rep.data_sets[1].cells[r] = vec![Cell::number(base + 1.0), Cell::number(base + 3.0)];
    }
    let sh_rep = DataSheet::new("xy-ba-rep", "XYRep", TableArchetype::Xy(xy_rep)).unwrap();
    let res_rep = run_kind(&sh_rep, ba(0, 1, false, Some(false))).unwrap();
    assert_close(scalar(&res_rep, "N"), 7.0, 1e-12, "XY replicates paired N");
    assert_close(scalar(&res_rep, "Bias"), -1.0, 1e-12, "XY replicates bias");
    assert!(res_rep.checklist.iter().any(|c| c.assumption == "Numeric input validation" && c.status == ChecklistStatus::Warn));
    assert!(res_rep.checklist.iter().any(|c| c.assumption == "Complete-case row alignment"));

    let mut xy_x = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    for (r, (xc, yc)) in [
        (Cell::number(10.0), Cell::number(10.5)),
        (Cell::text("ND"), Cell::number(20.5)),
        (Cell::number(30.0), Cell::empty()),
        (Cell::number(40.0), Cell::number(41.0)),
        (Cell::number(50.0), Cell::number(50.5)),
    ]
    .into_iter()
    .enumerate()
    {
        xy_x.set_x_cell(r, xc).unwrap();
        xy_x.data_sets[0].cells[r][0] = yc;
    }
    let res_x = run_kind(&DataSheet::new("xy-ba-x", "XYX", TableArchetype::Xy(xy_x)).unwrap(), ba(0, 1, false, Some(true))).unwrap();
    assert_close(scalar(&res_x, "N"), 3.0, 1e-12, "X vs Y[0] N");
    assert!(
        res_x
            .checklist
            .iter()
            .any(|c| c.assumption == "Complete-case row alignment" && c.diagnostic_metric.as_deref() == Some("2 row(s) omitted; 3 retained"))
    );

    let mut xy_gen = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 10.0, step: 10.0, progression: SequenceProgression::Arithmetic },
        SubcolumnMode::Single,
        1,
        4,
    )
    .unwrap();
    xy_gen.data_sets[0].cells = vec![vec![Cell::number(10.5)], vec![Cell::text("BAD")], vec![Cell::number(31.0)], vec![Cell::number(40.5)]];
    let res_gen = run_kind(&DataSheet::new("xy-ba-gen", "XYGen", TableArchetype::Xy(xy_gen)).unwrap(), ba(0, 1, false, Some(true))).unwrap();
    assert_close(scalar(&res_gen, "N"), 3.0, 1e-12, "GeneratedSequence N");
    assert!(res_gen.checklist.iter().any(|c| c.assumption == "Numeric input validation" && c.status == ChecklistStatus::Warn));

    // Percent-mode non-positive / sign-crossing / zero / cancelling / non-finite guards + absolute mode ok.
    let neg_a = [-3.0, -5.0, -2.0, -4.0];
    let neg_b = [-2.0, -4.5, -1.0, -3.6];
    for (a, b, expected_name) in [
        (&neg_a[..], &neg_b[..], Some("average")),
        (&[2.0, 4.0, -3.0, 5.0][..], &[2.0, 4.0, 3.0, 5.0][..], Some("average")),
        (&[f64::MAX, 1.0, 2.0, 3.0][..], &[-f64::MAX, 1.0, 2.0, 3.0][..], Some("average")),
        (&[-1.0, 10.0][..], &[1.5, 11.0][..], Some("percent_difference_measurement")),
        (&[0.0, 10.0][..], &[1.5, 11.0][..], Some("percent_difference_measurement")),
        (&[f64::NAN, 1.0][..], &[1.0, 2.0][..], None),
        (&[f64::INFINITY, 1.0][..], &[1.0, 2.0][..], None),
    ] {
        let err = bland_altman(a, b, true, ConfidenceLevel::DEFAULT_95).unwrap_err();
        if let Some(name) = expected_name {
            assert!(matches!(err, StatsError::InvalidParameter { name: n, .. } if n == name), "expected {name}, got {err:?}");
        } else {
            assert!(matches!(err, StatsError::Math(MathError::DomainError { .. })), "expected DomainError, got {err:?}");
        }
    }
    assert!(bland_altman(&neg_a, &neg_b, false, ConfidenceLevel::DEFAULT_95).is_ok());
    assert!(bland_altman(&[-1.0, 10.0], &[1.5, 11.0], false, ConfidenceLevel::DEFAULT_95).is_ok());
    assert!(matches!(
        run_kind(&col_sheet("ba-neg", &[("A", &neg_a), ("B", &neg_b)]), ba(0, 1, true, None)),
        Err(StatsError::InvalidParameter { name: "average", .. })
    ));

    // Scale resilience at 1e300 + overflow guard at 1e308.
    let big_a = [1.0e300, 1.1e300, 1.2e300];
    let big_b = [-1.0e300, 1.0e300, 1.5e300];
    let ba_big = bland_altman(&big_a, &big_b, false, ConfidenceLevel::DEFAULT_95).unwrap();
    let ba_unit = bland_altman(&[1.0, 1.1, 1.2], &[-1.0, 1.0, 1.5], false, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_close(ba_big.bias / 1.0e300, ba_unit.bias, 1e-12, "BA 1e300 bias");
    assert_close(ba_big.sd_bias / 1.0e300, ba_unit.sd_bias, 1e-12, "BA 1e300 sd");
    assert!(bland_altman(&[1.0e308, 1.0e308], &[-1.0e308, 0.0], false, ConfidenceLevel::DEFAULT_95).is_err());
    let res_big = run_kind(&col_sheet("ba-1e300", &[("A", &big_a), ("B", &big_b)]), AnalysisKind::BlandAltman(BlandAltmanSpec::default())).unwrap();
    assert_all_sheet_numbers_finite(&res_big, "BA 1e300");
}
#[test]
fn audit_07_08_multiple_row_parity_nonparametric_df_and_df1_t_tests() {
    let paired = AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
        paired: true,
        nonparametric: false,
        assume_equal_sd: true,
        multiplicity: MultiplicitySpec::default(),
        ..Default::default()
    });
    let unpaired = AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
        paired: false,
        nonparametric: false,
        assume_equal_sd: true,
        multiplicity: MultiplicitySpec::default(),
        ..Default::default()
    });

    // Odd column selections on Column (5, 7, 5-of-8) and MV (5 numeric, Label+3) reject with paired_selected_columns.
    let col5 = col_sheet("c5", &[("C1", &[1.0, 2.0]), ("C2", &[1.2, 2.1]), ("C3", &[2.0, 3.0]), ("C4", &[2.2, 3.1]), ("C5", &[3.0, 4.0])]);
    for sel in [vec![0], vec![0, 1, 2], vec![0, 1, 2, 3, 4]] {
        let err = run_kind_sel(&col5, paired.clone(), sel.clone()).unwrap_err();
        assert!(matches!(err, StatsError::InvalidParameter { name: "paired_selected_columns", value } if (value - sel.len() as f64).abs() < 1e-9));
    }
    let col7 = col_sheet_hint(
        "c7",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("0", &[0.0, 1.0]), ("1", &[1.0, 2.0]), ("2", &[2.0, 3.0]), ("3", &[3.0, 4.0]), ("4", &[4.0, 5.0]), ("5", &[5.0, 6.0]), ("6", &[6.0, 7.0])],
    );
    assert!(
        matches!(run_kind(&col7, paired.clone()), Err(StatsError::InvalidParameter { name: "paired_selected_columns", value }) if (value - 7.0).abs() < 1e-9)
    );
    let mv5 = mv_num_sheet("mv5", &[("V0", &[1.0, 2.0]), ("V1", &[2.0, 3.0]), ("V2", &[3.0, 4.0]), ("V3", &[4.0, 5.0]), ("V4", &[5.0, 6.0])]);
    assert!(
        matches!(run_kind(&mv5, paired.clone()), Err(StatsError::InvalidParameter { name: "paired_selected_columns", value }) if (value - 5.0).abs() < 1e-9)
    );
    let mv_lbl3 = mv_cells_sheet(
        "mv-l3",
        &[
            ("Row", Some(VariableRole::Label), &[Cell::text("G1"), Cell::text("G2")]),
            ("A1", None, &[Cell::number(1.0), Cell::number(2.0)]),
            ("A2", None, &[Cell::number(1.1), Cell::number(2.1)]),
            ("B1", None, &[Cell::number(2.0), Cell::number(3.0)]),
        ],
    );
    assert!(
        matches!(run_kind(&mv_lbl3, paired.clone()), Err(StatsError::InvalidParameter { name: "paired_selected_columns", value }) if (value - 3.0).abs() < 1e-9)
    );

    // Grouped & XY 3-dataset parity + replicate width mismatch + blank-cell gap alignment.
    let grp3 = grouped_sheet_fill("g3", 3, 2, 3, |c, r, s| Some((c + 1) as f64 + 0.1 * (r as f64) + 0.05 * (s as f64)));
    let mut xy3_tbl = XyTable::new(SubcolumnMode::RawReplicates(3), 3, 2).unwrap();
    for r in 0..2 {
        xy3_tbl.set_x_cell(r, Cell::number((r + 1) as f64)).unwrap();
        for c in 0..3 {
            for s in 0..3 {
                xy3_tbl.data_sets[c].cells[r][s] = Cell::number((c + r + 1) as f64 + 0.01 * (s as f64));
            }
        }
    }
    let xy3 = DataSheet::new("xy3", "XY3", TableArchetype::Xy(xy3_tbl)).unwrap();
    for sh in [&grp3, &xy3] {
        assert!(
            matches!(run_kind(sh, paired.clone()), Err(StatsError::InvalidParameter { name: "paired_selected_columns", value }) if (value - 3.0).abs() < 1e-9)
        );
        for sel in [vec![0], vec![0, 1, 2]] {
            assert!(matches!(
                run_kind_sel(sh, paired.clone(), sel.clone()),
                Err(StatsError::InvalidParameter { name: "paired_selected_columns", .. })
            ));
            assert!(matches!(run_kind_sel(sh, unpaired.clone(), sel), Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })));
        }
    }
    let mut asym = grouped_sheet_fill("asym", 2, 2, 3, |c, _, s| Some((c + 1 + s) as f64));
    if let TableArchetype::Grouped(g) = &mut asym.archetype {
        for r in 0..2 {
            g.data_sets[1].cells[r].pop();
        }
    }
    assert!(matches!(run_kind(&asym, paired.clone()), Err(StatsError::DimensionMismatch { expected: 3, actual: 2 })));

    let grp_gap = grouped_sheet_fill("gap", 2, 1, 3, |c, _, s| match (c, s) {
        (0, 1) => Some(10.0),
        (0, 2) => Some(20.0),
        (1, 0) => Some(999.0),
        (1, 1) => Some(12.0),
        (1, 2) => Some(23.0),
        _ => None,
    });
    let res_gap = run_kind(&grp_gap, paired).unwrap();
    assert_close(cell_num(row_cell(tab_by_id(&res_gap, "multiple-row-comparisons"), "Row 1", 2)), -2.5, 1e-12, "gap alignment");
}
#[test]
fn audit_multiple_row_nonparametric_empty_df_and_underpopulated_skip() {
    let unpaired = AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
        paired: false,
        nonparametric: false,
        assume_equal_sd: true,
        multiplicity: MultiplicitySpec::default(),
        ..Default::default()
    });
    // Nonparametric multiple-row tests emit Empty df; parametric keeps finite df; under-populated row skipped cleanly.
    let grp_np =
        grouped_sheet_fill("grp-np", 2, 2, 6, |c, r, s| Some(if c == 0 { (r * 10 + s + 1) as f64 } else { (r * 10 + s * (r + 1) + 7) as f64 }));
    for is_paired in [false, true] {
        let r =
            run_kind(&grp_np, AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { paired: is_paired, nonparametric: true, ..Default::default() }))
                .unwrap();
        let tab = tab_by_id(&r, "multiple-row-comparisons");
        assert_eq!(tab.column_headers[4], "df");
        assert!(tab.rows.iter().all(|row| row[4] == ResultCell::Empty));
        assert!(tab.footnotes.iter().any(|f| f.contains("df is omitted")));
    }
    let r_param = run_kind(&grp_np, unpaired).unwrap();
    assert_close(cell_num(&tab_by_id(&r_param, "multiple-row-comparisons").rows[0][4]), 10.0, 1e-12, "parametric df");

    let mr_skip = multiple_row_t_tests(
        &["Row1".into(), "Degen".into(), "Row3".into()],
        &[vec![10.0, 10.2, 9.8, 10.1], vec![5.0], vec![10.0, 10.5, 9.5, 10.0]],
        &[vec![14.0, 14.2, 13.9, 14.1], vec![6.0], vec![10.1, 10.4, 9.6, 10.0]],
        false,
        MultiplicityProcedure::HolmSidak,
        0.05,
    )
    .unwrap();
    assert_eq!(mr_skip.len(), 2);
    assert!(mr_skip.iter().all(|r| r.adjusted_p_or_q.is_finite()));
}
#[test]
fn audit_08_df1_paired_ratio_one_sample_and_multiple_row_t_tests() {
    // Audit #08: df = 1 paired, ratio paired, one-sample, summary, sheet, and MultipleRowTTests succeed with Hedges' g None.
    let (a2, b2) = ([10.0, 12.0], [7.0, 11.0]);
    let pt = paired_t_test(&a2, &b2, true, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_approx_eq(pt.df, 1.0, 1e-12, 1e-12, "paired df=1");
    assert_approx_eq(pt.t_statistic, 2.0, 1e-12, 1e-12, "paired t df=1");
    assert_eq!((pt.hedges_gz, pt.hedges_gz_ci), (None, None));
    let rpt = ratio_paired_t_test(&a2, &b2, true, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_approx_eq(rpt.df, 1.0, 1e-12, 1e-12, "ratio df=1");
    assert_eq!((rpt.hedges_gz, rpt.hedges_gz_ci), (None, None));
    let os = one_sample_t_test(&[3.0, 1.0], 0.0, true, ConfidenceLevel::DEFAULT_95).unwrap();
    let os_sum = one_sample_t_test_from_summary(2.0, 2.0_f64.sqrt(), 2.0, 0.0, true, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_approx_eq(os_sum.p_value, os.p_value, 1e-12, 1e-12, "summary df=1");
    assert_eq!((os.hedges_g, os_sum.hedges_g), (None, None));

    let sh2 = col_sheet_hint("c2p", ColumnDesignHint::PairedRepeatedMeasures, &[("Before", &a2), ("After", &b2)]);
    for compute_effect_sizes in [false, true] {
        let res = run_kind(
            &sh2,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, compute_effect_sizes, ..Default::default() }),
        )
        .unwrap();
        assert_approx_eq(scalar(&res, "t"), 2.0, 1e-12, 1e-12, "sheet df=1 t");
        if compute_effect_sizes {
            assert!(scalar_opt(&res, "Hedges g_z", None).is_none());
        }
    }
    let mut row_c = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 4, 1).unwrap();
    row_c.row_titles = vec![String::from("TwoPairRow")];
    for (c, &v) in [a2[0], b2[0], a2[1], b2[1]].iter().enumerate() {
        row_c.data_sets[c].cells[0][0] = Cell::number(v);
    }
    let row_res = run_kind(
        &DataSheet::new("r2p", "R2P", TableArchetype::Column(row_c)).unwrap(),
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { paired: true, ..Default::default() }),
    )
    .unwrap();
    assert_eq!(tab_by_kind(&row_res, ResultTabKind::MultipleComparisons).row_labels, vec![String::from("TwoPairRow")]);
}
#[test]
fn audit_21_wilcoxon_pratt_hl_exact_ties_one_tailed_and_sign_overflow() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Exact small-sample HL CIs (one-sample n=4/5/10, paired n=4 sheet warning, MW 3x3 & 8x8).
    let w4 = one_sample_wilcoxon(&[1.0, 2.0, 4.0, 8.0], 0.0, true, conf).unwrap();
    assert_eq!(w4.pseudomedian_ci, Some((1.0, 8.0)));
    assert_close(w4.ci_actual_confidence_percent.unwrap(), 87.5, 1e-9, "w4 pct");
    let w5 = one_sample_wilcoxon(&[1.0, 2.0, 4.0, 8.0, 16.0], 0.0, true, conf).unwrap();
    assert_close(w5.ci_actual_confidence_percent.unwrap(), 93.75, 1e-9, "w5 pct");
    let w10 = one_sample_wilcoxon(&[1.1, 2.3, 3.7, 5.2, 8.1, 11.4, 15.8, 20.9, 27.3, 35.6], 0.0, true, conf).unwrap();
    assert_close(w10.ci_actual_confidence_percent.unwrap(), 100.0 * (1.0 - 50.0 / 1024.0), 1e-9, "w10 pct");

    let s_w4 = col_sheet("w4", &[("Before", &[10.0, 20.0, 40.0, 80.0]), ("After", &[9.0, 18.0, 36.0, 72.0])]);
    let res_w4 =
        run_kind(&s_w4, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WilcoxonSignedRank, ..Default::default() })).unwrap();
    let tab_w4 = tab_by_id(&res_w4, "wilcoxon-paired");
    assert_close(cell_num(row_cell(tab_w4, "HL CI actual confidence (%)", 0)), 87.5, 1e-9, "sheet w4 pct");
    assert!(tab_w4.row_labels.iter().any(|l| l.contains("87.50% CI") && l.contains("requested 95%")));
    assert!(res_w4.checklist.iter().any(|c| c.assumption == "Hodges-Lehmann CI achieved coverage" && c.status == ChecklistStatus::Warn));

    let mw33 = mann_whitney_u(&[1.0, 2.0, 3.0], &[10.0, 20.0, 30.0], true, conf).unwrap();
    assert_eq!(mw33.hodges_lehmann_ci, Some((-29.0, -7.0)));
    assert_close(mw33.ci_actual_confidence_percent.unwrap(), 90.0, 1e-9, "mw33 pct");
    let (a8, b8) = ([1.1, 2.2, 3.4, 4.7, 6.1, 7.6, 9.2, 11.0], [13.5, 15.8, 18.2, 21.0, 24.3, 27.9, 31.4, 36.2]);
    let mw88 = mann_whitney_u(&a8, &b8, true, conf).unwrap();
    let pct88 = mw88.ci_actual_confidence_percent.unwrap();
    assert!((95.0..=96.0).contains(&pct88));
    let res_mw88 = run_kind(
        &col_sheet("mw88", &[("A", &a8), ("B", &b8)]),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..Default::default() }),
    )
    .unwrap();
    assert_close(cell_num(row_cell(tab_by_id(&res_mw88, "mann-whitney"), "HL CI actual confidence (%)", 0)), pct88, 1e-9, "sheet mw88 pct");
    assert!(!res_mw88.checklist.iter().any(|c| c.assumption == "Hodges-Lehmann CI achieved coverage" && c.status == ChecklistStatus::Warn));

    // 2. Pratt (1959) zero handling: sheet + MultipleRow + exact DP when zero-free + no zero double-counting + all-zero.
    let (ap, bp) = ([1.0, 2.0, 3.0, 4.0, 5.0], [1.0, 1.0, 1.0, 2.0, 3.0]);
    let pratt_d = wilcoxon_matched_pairs(&ap, &bp, true, conf, true).unwrap();
    let classic_d = wilcoxon_matched_pairs(&ap, &bp, true, conf, false).unwrap();
    assert_ne!(pratt_d.n_effective, classic_d.n_effective);
    let res_pr = run_kind(
        &col_sheet("wp", &[("A", &ap), ("B", &bp)]),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WilcoxonSignedRank, ..Default::default() }),
    )
    .unwrap();
    assert_close(scalar_ds(&res_pr, "PValue", None), pratt_d.p_value, 1e-12, "Wilcoxon sheet Pratt P");
    let tab_pr = tab_by_id(&res_pr, "wilcoxon-paired");
    assert_eq!(row_cell(tab_pr, "Exact P used", 0), &ResultCell::Boolean(false));
    assert!(tab_pr.footnotes.iter().any(|f| f.contains("Pratt's (1959)")));

    let grp_pr = grouped_sheet_fill("grp-pr", 2, 1, 5, |c, _, s| Some(if c == 0 { ap[s] } else { bp[s] }));
    let mr_pr =
        run_kind(&grp_pr, AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { paired: true, nonparametric: true, ..Default::default() })).unwrap();
    assert_close(cell_p_stars(&tab_by_id(&mr_pr, "multiple-row-comparisons").rows[0][5]).0, pratt_d.p_value, 1e-12, "MultipleRow Pratt P");
    assert!(tab_by_id(&mr_pr, "multiple-row-comparisons").footnotes.iter().any(|f| f.contains("Pratt (1959)")));

    let (anz, bnz) = ([10.1, 11.3, 12.5, 14.2, 15.8, 17.1, 18.9, 20.6], [9.0, 10.1, 11.1, 12.6, 14.0, 15.1, 16.7, 18.2]);
    let p_nz = wilcoxon_matched_pairs(&anz, &bnz, true, conf, true).unwrap();
    assert!(p_nz.exact_p_used);
    assert_close(p_nz.p_value, 1.0 / 128.0, 1e-15, "zero-free Pratt exact DP");

    // 14 pairs: 8 zeros + 6 nonzeros ([1, 2, 2, 3, -4, 5]) — exact Pratt variance without double-counting zero group.
    let p14 = wilcoxon_matched_pairs(
        &[10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 21.0, 22.0, 22.0, 23.0, 10.0, 25.0],
        &[10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 20.0, 20.0, 20.0, 20.0, 14.0, 20.0],
        true,
        conf,
        true,
    )
    .unwrap();
    let var_w: f64 = (14.0 * 15.0 * 29.0 - 8.0 * 9.0 * 17.0 - 3.0) / 24.0;
    assert_close(p14.w_plus, 56.0, 1e-12, "Pratt 14-pair W+");
    assert_close(p14.p_value, 2.0 * norm_sf(((56.0 - 34.5_f64).abs() - 0.5) / var_w.sqrt()), 1e-12, "Pratt 14-pair P");
    let all_z = wilcoxon_matched_pairs(&[1.0, 2.0, 3.0, 4.0], &[1.0, 2.0, 3.0, 4.0], true, conf, true).unwrap();
    assert_eq!((all_z.p_value, all_z.rank_biserial_r), (1.0, 0.0));

    // 3. Mann-Whitney exact ties permutation DP (brute-force C(10,5)) + all-identical normal approx + large-N HL.
    let (ta, tb) = ([1.0, 2.0, 2.0, 4.0, 6.0], [2.0, 3.0, 5.0, 6.0, 6.0]);
    let mw_t = mann_whitney_u(&ta, &tb, true, conf).unwrap();
    assert!(mw_t.exact_p_used);
    let ranks = [1.0, 3.0, 3.0, 6.0, 9.0, 3.0, 5.0, 7.0, 9.0, 9.0];
    let obs_sum: f64 = ranks[..5].iter().sum();
    let (mut tot, mut le, mut ge) = (0_u64, 0_u64, 0_u64);
    for mask in 0_u32..(1_u32 << 10) {
        if mask.count_ones() == 5 {
            tot += 1;
            let s: f64 = ranks.iter().enumerate().filter(|&(i, _)| (mask & (1 << i)) != 0).map(|(_, &r)| r).sum();
            if s <= obs_sum + 1e-9 {
                le += 1;
            }
            if s + 1e-9 >= obs_sum {
                ge += 1;
            }
        }
    }
    let exp_p = (2.0 * (le.min(ge) as f64) / (tot as f64)).clamp_or_lo(0.0, 1.0);
    assert_close(mw_t.p_value, exp_p, 1e-12, "MW ties DP vs brute");
    assert_close(mann_whitney_u(&tb, &ta, true, conf).unwrap().p_value, mw_t.p_value, 1e-12, "MW ties swap");
    let mw_t_less = curvebook_stats::two_group::mann_whitney_u_with_alternative(
        &ta,
        &tb,
        curvebook_doc::analysis::AlternativeHypothesis::Less,
        conf,
        MannWhitneyPMethod::Auto,
    )
    .unwrap();
    let mw_t_swap_greater = mann_whitney_u(&tb, &ta, false, conf).unwrap();
    assert_close(2.0 * mw_t_less.p_value, mw_t.p_value, 1e-12, "MW ties 1-tail Less");
    assert_close(mw_t_less.p_value, mw_t_swap_greater.p_value, 1e-12, "MW ties swap flips Less <-> Greater");
    assert!(
        mann_whitney_u(&(0..10).map(|i| (i % 4) as f64).collect::<Vec<_>>(), &(0..9).map(|i| ((i % 4) + 1) as f64).collect::<Vec<_>>(), true, conf)
            .unwrap()
            .exact_p_used
    );
    assert!(
        !mann_whitney_u(
            &(0..130).map(|i| (i % 4) as f64).collect::<Vec<_>>(),
            &(0..130).map(|i| ((i % 4) + 1) as f64).collect::<Vec<_>>(),
            true,
            conf
        )
        .unwrap()
        .exact_p_used
    );
    for (na, nb) in [(9, 9), (10, 10), (10, 15), (50, 50)] {
        let one = mann_whitney_u(&vec![5.0; na], &vec![5.0; nb], false, conf).unwrap();
        let two = mann_whitney_u(&vec![5.0; na], &vec![5.0; nb], true, conf).unwrap();
        assert_close(one.p_value, 1.0, 1e-12, "all-identical 1-tail");
        assert_close(two.p_value, 1.0, 1e-12, "all-identical 2-tail");
    }

    // Large-N exact HL above legacy cutoffs (n_a*n_b = 40,200 and one-sample Walsh n = 2,005).
    let la: Vec<f64> = (0..201).map(|i| (i * i) as f64).collect();
    let lb: Vec<f64> = (0..200).map(|j| (3 * j) as f64).collect();
    let mw_l = mann_whitney_u(&la, &lb, true, conf).unwrap();
    let mut diffs: Vec<f64> = la.iter().flat_map(|&va| lb.iter().map(move |&vb| va - vb)).collect();
    diffs.sort_by(f64::total_cmp);
    assert_close(mw_l.hodges_lehmann_diff, 0.5 * (diffs[diffs.len() / 2 - 1] + diffs[diffs.len() / 2]), 1e-12, "2-sample large HL");
    let n_w = 2_005;
    let xw: Vec<f64> = (0..n_w).map(|i| ((i as f64) / ((n_w - 1) as f64)).powi(3) * 100.0).collect();
    let wil_l = wilcoxon_matched_pairs(&xw, &vec![0.0; n_w], true, conf, true).unwrap();
    let mut walsh = Vec::with_capacity(n_w * (n_w + 1) / 2);
    for i in 0..n_w {
        for j in i..n_w {
            walsh.push(0.5 * xw[i] + 0.5 * xw[j]);
        }
    }
    walsh.sort_by(f64::total_cmp);
    assert_close(wil_l.hodges_lehmann_pseudomedian, 0.5 * (walsh[(walsh.len() - 1) / 2] + walsh[walsh.len() / 2]), 1e-12, "1-sample Walsh HL");

    // 4. One-tailed rank directional alternatives (exact, tied, asymptotic) + paired_sign_test overflow.
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_stats::column::one_sample_wilcoxon_with_alternative;
    use curvebook_stats::two_group::wilcoxon_matched_pairs_with_alternative;

    let (p_lo, p_hi) = ([1.0, 2.0, 3.0, 4.0, 5.0, 6.0], [10.0, 12.0, 15.0, 19.0, 24.0, 30.0]);
    let (a25, b25): (Vec<f64>, Vec<f64>) = ((1..=25).map(|i| i as f64).collect(), (101..=125).map(|i| i as f64).collect());
    assert_close(
        wilcoxon_matched_pairs_with_alternative(&p_lo, &p_hi, AlternativeHypothesis::Less, conf, false).unwrap().p_value,
        1.0 / 64.0,
        1e-12,
        "paired 1-tail Less",
    );
    assert_close(wilcoxon_matched_pairs(&p_lo, &p_hi, false, conf, false).unwrap().p_value, 1.0, 1e-12, "paired legacy false (Greater) p_lo < p_hi");
    assert_close(wilcoxon_matched_pairs(&p_hi, &p_lo, false, conf, false).unwrap().p_value, 1.0 / 64.0, 1e-12, "paired 1-tail Greater");
    let (w25_a, w25_b) = (
        wilcoxon_matched_pairs_with_alternative(&a25, &b25, AlternativeHypothesis::Less, conf, false).unwrap(),
        wilcoxon_matched_pairs(&b25, &a25, false, conf, false).unwrap(),
    );
    assert!(w25_a.p_value < 1e-4 && (w25_a.p_value - w25_b.p_value).abs() < 1e-12);
    assert_close(
        one_sample_wilcoxon_with_alternative(&p_lo, 50.0, AlternativeHypothesis::Less, conf).unwrap().p_value,
        1.0 / 64.0,
        1e-12,
        "1s wilc Less",
    );
    assert_close(one_sample_wilcoxon(&p_lo, 50.0, false, conf).unwrap().p_value, 1.0, 1e-12, "1s wilc legacy false (Greater) < 50");
    assert_close(one_sample_wilcoxon(&p_hi, 0.0, false, conf).unwrap().p_value, 1.0 / 64.0, 1e-12, "1s wilc Greater");
    let (o25_a, o25_b) = (
        one_sample_wilcoxon_with_alternative(&a25, 100.0, AlternativeHypothesis::Less, conf).unwrap(),
        one_sample_wilcoxon(&b25, 0.0, false, conf).unwrap(),
    );
    assert!(o25_a.p_value < 1e-4 && (o25_a.p_value - o25_b.p_value).abs() < 1e-12);

    assert!(matches!(paired_sign_test(&[1e308, 1e308], &[-1e308, -1e308], true, conf), Err(StatsError::Math(MathError::DomainError { .. }))));
    assert!(matches!(paired_sign_test(&[1e308, 2.0], &[-1e308, 1.0], true, conf), Err(StatsError::Math(MathError::DomainError { .. }))));
    let ovf_sh = col_sheet_hint("ovf", ColumnDesignHint::PairedRepeatedMeasures, &[("A", &[1e308, 1e308]), ("B", &[-1e308, -1e308])]);
    assert!(
        run_kind(&ovf_sh, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedSignTest, ..Default::default() })).is_err()
    );
}
fn conf(percent: f64) -> ConfidenceLevel {
    ConfidenceLevel::new(percent).unwrap()
}
fn raw_col_sheet(cols: &[(&str, &[f64])]) -> curvebook_doc::DataSheet {
    let max_len = cols.iter().map(|(_, v)| v.len()).max().unwrap_or(0);
    let mut tab = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols.len(), max_len).unwrap();
    for (c, (title, vals)) in cols.iter().enumerate() {
        tab.data_sets[c].title = (*title).to_owned();
        for (r, &v) in vals.iter().enumerate() {
            tab.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    curvebook_doc::DataSheet::new(SheetId::new("r35-raw"), "Raw", TableArchetype::Column(tab)).unwrap()
}
fn summary_mean_sd_n_sheet(cols: &[(&str, (f64, f64, f64))]) -> curvebook_doc::DataSheet {
    let mut tab = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, cols.len(), 1).unwrap();
    for (c, &(title, (mean, sd, n))) in cols.iter().enumerate() {
        tab.data_sets[c].title = title.to_owned();
        tab.data_sets[c].cells[0][0] = Cell::number(mean);
        tab.data_sets[c].cells[0][1] = Cell::number(sd);
        tab.data_sets[c].cells[0][2] = Cell::number(n);
    }
    curvebook_doc::DataSheet::new(SheetId::new("r35-sum"), "Summary", TableArchetype::Column(tab)).unwrap()
}
#[test]
fn r35_tg_welch_noncentral_t_ci_pooled_df_oracle() {
    // D1 Provenance: R 4.5.2 uniroot on stats::pt(..., df = n_a + n_b - 2, ncp = delta), 2026-11-16.
    let a = [10.0, 12.0, 14.0, 16.0, 18.0];
    let b = [25.0, 35.0, 45.0, 55.0, 65.0, 75.0];

    let w_raw = welch_t_test(&a, &b, true, conf(95.0)).unwrap();
    // oracle: R 4.6.1 t.test(a, b, var.equal = FALSE)$parameter, pooled Cohen's d, and exact Gamma Hedges' g
    assert_approx_eq(w_raw.df, 5.340_886_860_124, 1e-9, 1e-9, "Welch df");
    assert_approx_eq(w_raw.effect_sizes.cohens_d, -2.552_685_079_934, 1e-10, 1e-10, "Welch Cohen d");
    assert_approx_eq(w_raw.effect_sizes.hedges_g, -2.332_834_801_205, 1e-10, 1e-10, "Welch Hedges g");
    let d_ci = w_raw.effect_sizes.cohens_d_ci.unwrap();
    let g_ci = w_raw.effect_sizes.hedges_g_ci.unwrap();
    // oracle: R 4.6.1 uniroot on stats::pt(..., df = 9, ncp) for pooled-df noncentral-t Cohen's d and Hedges' g CIs
    assert_approx_eq(d_ci.0, -4.177_853_838_570, 1e-6, 1e-6, "Welch d CI lo (df_pool=9)");
    assert_approx_eq(d_ci.1, -0.857_701_561_587, 1e-6, 1e-6, "Welch d CI hi (df_pool=9)");
    assert_approx_eq(g_ci.0, -3.818_035_724_648, 1e-6, 1e-6, "Welch g CI lo (df_pool=9)");
    // oracle: R 4.6.1 uniroot noncentral-t Hedges' g CI upper and Welch R^2 = t^2 / (t^2 + df)
    assert_approx_eq(g_ci.1, -0.783_831_921_786, 1e-6, 1e-6, "Welch g CI hi (df_pool=9)");
    assert_approx_eq(w_raw.effect_sizes.r_squared, 0.800_873_294_374, 1e-10, 1e-10, "Welch R^2 (t_w^2/(t_w^2+df_w))");

    // Pre-summarized Welch must produce the exact same pooled-df CIs:
    let sdb = (1750.0_f64 / 5.0).sqrt();
    let sda = 10.0_f64.sqrt();
    let w_sum = welch_t_test_from_summary((14.0, sda, 5.0), (50.0, sdb, 6.0), true, conf(95.0)).unwrap();
    let d_ci_sum = w_sum.effect_sizes.cohens_d_ci.unwrap();
    // oracle: R 4.6.1 uniroot on stats::pt(..., df = 9, ncp) for pre-summarized Welch Cohen's d CI
    assert_approx_eq(d_ci_sum.0, -4.177_853_838_570, 1e-6, 1e-6, "Summary Welch d CI lo");
    assert_approx_eq(d_ci_sum.1, -0.857_701_561_587, 1e-6, 1e-6, "Summary Welch d CI hi");
}
#[test]
fn r35_tg_pratt_wilcoxon_oracle_no_zero_double_counting() {
    // D1 Provenance: R 4.5.2 exact Pratt (1959) variance without zero-group tie double-counting.
    // d = [0, 0, 0, 1, 1, 2, 2, 2, -1, 3, 4, 5, 6, 7, 8]
    let a = [10.0, 20.0, 30.0, 11.0, 21.0, 12.0, 22.0, 32.0, 9.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0];
    let b = [10.0, 20.0, 30.0, 10.0, 20.0, 10.0, 20.0, 30.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0];

    let w_two = wilcoxon_matched_pairs(&a, &b, true, conf(95.0), true).unwrap();
    assert_approx_eq(w_two.w_plus, 109.0, 1e-12, 0.0, "Pratt W+");
    assert_approx_eq(w_two.w_minus, 5.0, 1e-12, 0.0, "Pratt W-");
    // oracle: Pratt (1959) continuity-corrected normal two-sided p (E = 57, V = 305.5; verified in R 4.6.1)
    assert_approx_eq(w_two.p_value, 0.003_214_264_298_464_38, 1e-11, 1e-11, "Pratt two-sided p");

    let w_one = wilcoxon_matched_pairs(&a, &b, false, conf(95.0), true).unwrap();
    // oracle: Pratt (1959) continuity-corrected normal one-sided p (E = 57, V = 305.5; verified in R 4.6.1)
    assert_approx_eq(w_one.p_value, 0.001_607_132_149_232_19, 1e-11, 1e-11, "Pratt one-sided p");
}
#[test]
fn r35_tg_hodges_lehmann_large_n_oracle() {
    // D1 Provenance: Exact O(mn) sorted pairwise difference distribution + R 4.5.2 stats::wilcox.test
    // on m = 210, n = 210 (m * n = 44_100 > 40_000 cutoff).
    let la: Vec<f64> = (0..210).map(|i| 10.0 + ((i * 37) % 101) as f64 * 0.13 + (i as f64) * 0.01).collect();
    let lb: Vec<f64> = (0..210).map(|j| 7.0 + ((j * 53) % 97) as f64 * 0.11 + (j as f64) * 0.012).collect();

    let mw = mann_whitney_u(&la, &lb, true, conf(95.0)).unwrap();
    // Exact median of 44_100 pairwise diffs is 4.038 (naive median(la)-median(lb) is 4.042);
    // R wilcox.test(conf.int=TRUE) gives 4.03802026581186, CI = (3.30199503540664, 4.77395041182155).
    // oracle: exact median of 44,100 pairwise diffs and R 4.6.1 stats::wilcox.test(la, lb, conf.int = TRUE)
    assert_approx_eq(mw.hodges_lehmann_diff, 4.038, 1e-11, 0.0, "HL 210x210 exact pairwise median");
    assert_approx_eq(mw.hodges_lehmann_diff, 4.038_020_265_811_86, 1e-4, 0.0, "HL 210x210 vs R wilcox.test");
    let (ci_lo, ci_hi) = mw.hodges_lehmann_ci.expect("large-sample HL CI must be Some");
    // oracle: exact Moses CI order statistics of 44,100 pairwise diffs (verified in R 4.6.1)
    assert_approx_eq(ci_lo, 3.302, 1e-11, 0.0, "HL 210x210 exact Moses CI lo");
    assert_approx_eq(ci_hi, 4.774, 1e-11, 0.0, "HL 210x210 exact Moses CI hi");
}
#[test]
fn r35_tg_pairing_correlation_two_sided_and_boundaries() {
    // D1 Provenance: R 4.5.2 stats::cor.test(x, y, alternative = "two.sided").
    // Negative correlation: r = -0.961937978939, two-sided p = 0.008862912526 (n = 5, df = 3).
    let x = [1.0, 2.0, 4.0, 7.0, 11.0];
    let y = [10.0, 8.0, 5.0, 3.0, 1.0];
    let res_neg = paired_t_test(&x, &y, true, conf(95.0)).unwrap();
    // oracle: R 4.6.1 stats::cor.test(x, y, alternative = "two.sided")
    assert_approx_eq(res_neg.pairing_r.unwrap(), -0.961_937_978_939, 1e-10, 1e-10, "neg pairing r");
    assert_approx_eq(res_neg.pairing_p.unwrap(), 0.008_862_912_526, 1e-10, 1e-10, "neg pairing two-sided p");

    // Positive correlation of identical magnitude yields the identical two-sided p:
    let y_pos = [0.0, 2.0, 5.0, 7.0, 9.0];
    let res_pos = paired_t_test(&x, &y_pos, true, conf(95.0)).unwrap();
    // oracle: R 4.6.1 stats::cor.test(x, y_pos, alternative = "two.sided")
    assert_approx_eq(res_pos.pairing_r.unwrap(), 0.961_937_978_939, 1e-10, 1e-10, "pos pairing r");
    assert_approx_eq(res_pos.pairing_p.unwrap(), 0.008_862_912_526, 1e-10, 1e-10, "pos pairing two-sided p");

    // Degenerate boundaries r = -1.0, r = +1.0, r = 0.0 (with non-zero difference variance, n >= 3):
    let a = [1.0, 2.0, 3.0, 4.0, 5.0];
    let b_neg1 = [10.0, 8.0, 6.0, 4.0, 2.0];
    let res_m1 = paired_t_test(&a, &b_neg1, true, conf(95.0)).unwrap();
    assert_approx_eq(res_m1.pairing_r.unwrap(), -1.0, 1e-12, 0.0, "exact r = -1");
    assert_approx_eq(res_m1.pairing_p.unwrap(), 0.0, 1e-12, 0.0, "r = -1 two-sided p = 0");

    let b_pos1 = [2.0, 4.0, 6.0, 8.0, 10.0];
    let res_p1 = paired_t_test(&a, &b_pos1, true, conf(95.0)).unwrap();
    assert_approx_eq(res_p1.pairing_r.unwrap(), 1.0, 1e-12, 0.0, "exact r = +1");
    assert_approx_eq(res_p1.pairing_p.unwrap(), 0.0, 1e-12, 0.0, "r = +1 two-sided p = 0");

    let a_zero = [-2.0, -1.0, 0.0, 1.0, 2.0];
    let b_zero = [2.0, -1.0, -2.0, -1.0, 2.0];
    let res_zero = paired_t_test(&a_zero, &b_zero, true, conf(95.0)).unwrap();
    assert_approx_eq(res_zero.pairing_r.unwrap(), 0.0, 1e-12, 0.0, "exact r = 0");
    assert_approx_eq(res_zero.pairing_p.unwrap(), 1.0, 1e-12, 0.0, "r = 0 two-sided p = 1");

    // Checklist: negative correlation must warn rather than pass "Pairing effectiveness"
    let sheet_neg = raw_col_sheet(&[("X", &x), ("Y", &y)]);
    let spec = AnalysisSpec::new(
        SheetId::new("r-neg-pair"),
        sheet_neg.id.clone(),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, ..Default::default() }),
    )
    .unwrap();
    let rs = run_analysis(&sheet_neg, &spec).unwrap();
    let pairing_item = rs.checklist.iter().find(|c| c.assumption == "Pairing effectiveness").unwrap();
    assert_eq!(pairing_item.status, ChecklistStatus::Warn);
}
#[test]
fn r35_tg_summary_t_tests_no_placeholder_levene_and_exact_f() {
    let raw_a = [10.0, 12.0, 14.0, 16.0, 18.0];
    let raw_b = [20.0, 24.0, 28.0, 32.0];
    let f_raw = f_test_variances(&raw_a, &raw_b).unwrap();
    let raw_st = unpaired_t_test(&raw_a, &raw_b, true, conf(95.0)).unwrap();
    assert!(raw_st.levene_median.is_some(), "raw Student t must include Brown-Forsythe Levene result");

    let sda = 10.0_f64.sqrt();
    let sdb = (80.0_f64 / 3.0).sqrt();
    let sum_st = unpaired_t_test_from_summary((14.0, sda, 5.0), (26.0, sdb, 4.0), true, conf(95.0)).unwrap();
    let sum_w = welch_t_test_from_summary((14.0, sda, 5.0), (26.0, sdb, 4.0), true, conf(95.0)).unwrap();

    assert_approx_eq(sum_st.f_test.f_statistic, f_raw.f_statistic, 1e-12, 1e-12, "summary F stat");
    assert_approx_eq(sum_st.f_test.p_value, f_raw.p_value, 1e-12, 1e-12, "summary F p");
    assert_approx_eq(sum_w.f_test.f_statistic, f_raw.f_statistic, 1e-12, 1e-12, "summary Welch F stat");
    assert_approx_eq(sum_st.t_statistic, raw_st.t_statistic, 1e-12, 1e-12, "summary Student t");
    assert!(sum_st.levene_median.is_none(), "summary Student t must not fabricate a Levene result");
    assert!(sum_w.levene_median.is_none(), "summary Welch t must not fabricate a Levene result");

    // End-to-end ResultSheet checklist on pre-summarized MeanSdN input must emit exact F-test +
    // "Pre-summarized input mode", never fake "Levene(median) F = 0.000, p = 1.0000":
    let sum_sheet = summary_mean_sd_n_sheet(&[("A", (14.0, sda, 5.0)), ("B", (26.0, 20.0, 4.0))]);
    for method in [TwoGroupMethod::UnpairedT, TwoGroupMethod::WelchT] {
        let spec = AnalysisSpec::new(
            SheetId::new("r-sum"),
            sum_sheet.id.clone(),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() }),
        )
        .unwrap();
        let rs = run_analysis(&sum_sheet, &spec).unwrap();
        assert!(
            !rs.checklist.iter().any(|c| c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("Levene"))),
            "pre-summarized checklist must not report placeholder Levene metric"
        );
        assert!(
            rs.checklist.iter().any(|c| c.assumption == "Pre-summarized input mode" && c.status == ChecklistStatus::Info),
            "pre-summarized checklist must include Pre-summarized input mode Info item"
        );
    }
}
#[test]
fn r35_tg_one_tailed_conventions_consistent() {
    // D1 Provenance: R 4.5.2 stats::binom.test & stats::wilcox.test exact/asymptotic directional tails.
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_stats::two_group::{mann_whitney_u_with_alternative, paired_sign_test_with_alternative, wilcoxon_matched_pairs_with_alternative};

    let ma = [1.0, 2.0, 3.0, 4.0, 5.0];
    let mb = [6.0, 7.0, 8.0, 9.0, 10.5];
    let mw_ab_gr = mann_whitney_u(&ma, &mb, false, conf(95.0)).unwrap();
    let mw_ab_le = mann_whitney_u_with_alternative(&ma, &mb, AlternativeHypothesis::Less, conf(95.0), MannWhitneyPMethod::Auto).unwrap();
    let mw_ba_gr = mann_whitney_u(&mb, &ma, false, conf(95.0)).unwrap();
    assert_approx_eq(mw_ab_gr.p_value, 1.0, 1e-12, 0.0, "MW exact legacy false (Greater) for a < b");
    assert_approx_eq(mw_ab_le.p_value, 1.0 / 252.0, 1e-12, 0.0, "MW exact Less for a < b");
    assert_approx_eq(mw_ba_gr.p_value, 1.0 / 252.0, 1e-12, 0.0, "MW exact Greater for b > a");

    let s_ab_gr = paired_sign_test(&ma, &mb, false, conf(95.0)).unwrap();
    let s_ab_le = paired_sign_test_with_alternative(&ma, &mb, AlternativeHypothesis::Less, conf(95.0)).unwrap();
    let s_ba_gr = paired_sign_test(&mb, &ma, false, conf(95.0)).unwrap();
    assert_approx_eq(s_ab_gr.p_value, 1.0, 1e-12, 0.0, "Sign test exact Greater for a < b");
    assert_approx_eq(s_ab_le.p_value, 1.0 / 32.0, 1e-12, 0.0, "Sign test exact Less for a < b");
    assert_approx_eq(s_ba_gr.p_value, 1.0 / 32.0, 1e-12, 0.0, "Sign test exact Greater for b > a");

    let mb_untied_diff = [6.0, 8.0, 11.0, 15.0, 20.5];
    let w_ab_gr = wilcoxon_matched_pairs(&ma, &mb_untied_diff, false, conf(95.0), false).unwrap();
    let w_ab_le = wilcoxon_matched_pairs_with_alternative(&ma, &mb_untied_diff, AlternativeHypothesis::Less, conf(95.0), false).unwrap();
    let w_ba_gr = wilcoxon_matched_pairs(&mb_untied_diff, &ma, false, conf(95.0), false).unwrap();
    assert!(w_ab_gr.exact_p_used && w_ba_gr.exact_p_used);
    assert_approx_eq(w_ab_gr.p_value, 1.0, 1e-12, 0.0, "Wilcoxon exact Greater for a < b");
    assert_approx_eq(w_ab_le.p_value, 1.0 / 32.0, 1e-12, 0.0, "Wilcoxon exact Less for a < b");
    assert_approx_eq(w_ba_gr.p_value, 1.0 / 32.0, 1e-12, 0.0, "Wilcoxon exact Greater for b > a");

    // Tied paired sample + asymptotic MW: directional Less tail == 0.5 * two_tailed p when a < b.
    let w_tied_1 = wilcoxon_matched_pairs_with_alternative(&ma, &mb, AlternativeHypothesis::Less, conf(95.0), false).unwrap();
    let w_tied_2 = wilcoxon_matched_pairs(&ma, &mb, true, conf(95.0), false).unwrap();
    assert_approx_eq(w_tied_1.p_value, 0.5 * w_tied_2.p_value, 1e-12, 0.0, "Tied Wilcoxon Less = half two-tailed");

    let lg_a: Vec<f64> = (0..30).map(|i| i as f64).collect();
    let lg_b: Vec<f64> = (0..30).map(|i| i as f64 + 10.0).collect();
    let mw_asymp_1_le =
        mann_whitney_u_with_alternative(&lg_a, &lg_b, AlternativeHypothesis::Less, conf(95.0), MannWhitneyPMethod::Asymptotic).unwrap();
    let mw_asymp_1_rev = mann_whitney_u_with_method(&lg_b, &lg_a, false, conf(95.0), MannWhitneyPMethod::Asymptotic).unwrap();
    let mw_asymp_2 = mann_whitney_u_with_method(&lg_a, &lg_b, true, conf(95.0), MannWhitneyPMethod::Asymptotic).unwrap();
    assert!(!mw_asymp_1_le.exact_p_used);
    assert_approx_eq(mw_asymp_1_le.p_value, mw_asymp_1_rev.p_value, 1e-12, 0.0, "Asymp MW swap flips Less <-> Greater");
    assert_approx_eq(mw_asymp_1_le.p_value, 0.5 * mw_asymp_2.p_value, 1e-12, 0.0, "Asymp MW directional = half two-tailed");
    // Exact conditional permutation DP at N = 60 also swaps Greater <-> Less cleanly.
    let mw_exact_1_le = mann_whitney_u_with_alternative(&lg_a, &lg_b, AlternativeHypothesis::Less, conf(95.0), MannWhitneyPMethod::Auto).unwrap();
    let mw_exact_1_rev = mann_whitney_u(&lg_b, &lg_a, false, conf(95.0)).unwrap();
    assert!(mw_exact_1_le.exact_p_used);
    assert_approx_eq(mw_exact_1_le.p_value, mw_exact_1_rev.p_value, 1e-12, 0.0, "Exact MW N=60 swap flips Less <-> Greater");
}
#[test]
fn pillar2_paired_sign_test_and_presummarized_t_tests() {
    let sheet = col_sheet(
        "col-1",
        &[("After", &[12.0, 14.0, 15.0, 13.0, 11.0, 16.0, 18.0, 19.0, 15.0]), ("Before", &[10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 20.0, 15.0])],
    );
    let res =
        run_kind(&sheet, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedSignTest, ..Default::default() })).unwrap();
    for (k, exp) in [("p_value", 9.0 / 128.0), ("n_positive", 7.0), ("n_negative", 1.0), ("n_ties", 1.0), ("median_difference", 3.0)] {
        assert_close(scalar(&res, k), exp, 1e-12, k);
    }
    assert!(res.tabs.iter().any(|t| t.kind == ResultTabKind::MainSummary) && res.tabs.iter().any(|t| t.kind == ResultTabKind::Diagnostics));

    let (sd1, sd2) = (10.0_f64.sqrt(), (20.0_f64 / 3.0).sqrt());
    let raw_sheet = col_sheet("raw", &[("A", &[10.0, 12.0, 14.0, 16.0, 18.0]), ("B", &[20.0, 22.0, 24.0, 26.0])]);
    let sum_sd = presum_col_sheet("sd", SubcolumnMode::MeanSdN, &[("A", &[&[14.0, sd1, 5.0]]), ("B", &[&[23.0, sd2, 4.0]])]);
    let sum_sem =
        presum_col_sheet("sem", SubcolumnMode::MeanSemN, &[("A", &[&[14.0, sd1 / 5.0_f64.sqrt(), 5.0]]), ("B", &[&[23.0, sd2 / 2.0, 4.0]])]);
    let sum_cv =
        presum_col_sheet("cv", SubcolumnMode::MeanCvN, &[("A", &[&[14.0, 100.0 * sd1 / 14.0, 5.0]]), ("B", &[&[23.0, 100.0 * sd2 / 23.0, 4.0]])]);

    for method in [TwoGroupMethod::UnpairedT, TwoGroupMethod::WelchT, TwoGroupMethod::OneSampleT { hypothetical: 10.0 }] {
        let k = AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() });
        let raw_out = run_kind(&raw_sheet, k.clone()).unwrap();
        for s_sheet in [&sum_sd, &sum_sem, &sum_cv] {
            let s_out = run_kind(s_sheet, k.clone()).unwrap();
            assert_close(scalar(&s_out, "t"), scalar(&raw_out, "t"), 1e-10, "pre-summarized t equivalence");
            assert_close(scalar(&s_out, "PValue"), scalar(&raw_out, "PValue"), 1e-10, "pre-summarized P equivalence");
        }
    }
    for bad_method in [
        TwoGroupMethod::PairedT,
        TwoGroupMethod::MannWhitneyU,
        TwoGroupMethod::BrunnerMunzel,
        TwoGroupMethod::WilcoxonSignedRank,
        TwoGroupMethod::PairedSignTest,
    ] {
        assert!(matches!(
            run_kind(&sum_sd, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: bad_method, ..Default::default() })),
            Err(StatsError::RequiresRawReplicates)
        ));
    }
}

#[test]
fn brunner_munzel_edge_cases_permutation_determinism_and_result_sheet() {
    use curvebook_stats::two_group::{BrunnerMunzelPMethod, brunner_munzel, brunner_munzel_with_method};

    // Insufficient sample size (n < 2 per group) and non-finite inputs.
    assert!(matches!(brunner_munzel(&[1.0], &[2.0, 3.0], true, conf(95.0)), Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })));
    assert!(matches!(brunner_munzel(&[1.0, 2.0], &[3.0], true, conf(95.0)), Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })));
    assert!(brunner_munzel(&[1.0, f64::NAN], &[2.0, 3.0], true, conf(95.0)).is_err());
    assert!(brunner_munzel(&[1.0, 2.0], &[f64::INFINITY, 3.0], true, conf(95.0)).is_err());

    // Permutation count bounds (100..=100_000).
    for bad_count in [0_u32, 99, 100_001] {
        assert!(matches!(
            brunner_munzel_with_method(
                &[1.0, 2.0, 3.0],
                &[2.0, 3.0, 4.0],
                true,
                conf(95.0),
                BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: bad_count, seed: 1 },
            ),
            Err(StatsError::InvalidParameter { name: "permutation_count", .. })
        ));
    }

    // All values tied: W = 0, p = 1, p_hat = 0.5, flagged.
    let tied = brunner_munzel(&[7.0, 7.0, 7.0, 7.0], &[7.0, 7.0, 7.0, 7.0], true, conf(95.0)).unwrap();
    assert!(tied.all_tied);
    assert!(!tied.complete_separation_adjusted);
    assert_close(tied.statistic, 0.0, 1e-15, "all-tied W");
    assert_close(tied.p_value, 1.0, 1e-15, "all-tied p");
    assert_close(tied.relative_effect, 0.5, 1e-15, "all-tied p_hat");

    // Complete separation: Neubert & Brunner (2007) zero-variance adjustment, finite outputs, CI clamped to [0, 1].
    let sep_sheet = col_sheet("bm-sep", &[("Ctrl", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("Drug", &[10.0, 11.0, 12.0, 13.0, 14.0])]);
    let sep_res =
        run_kind(&sep_sheet, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::BrunnerMunzel, ..Default::default() })).unwrap();
    assert_close(scalar(&sep_res, "RelativeEffect"), 1.0, 1e-12, "complete-sep p_hat");
    assert!(scalar(&sep_res, "BrunnerMunzelW").is_finite() && scalar(&sep_res, "BrunnerMunzelW") > 0.0);
    assert!(sep_res.checklist.iter().any(|c| c.assumption.contains("Complete separation")));
    assert!(sep_res.tabs[0].footnotes.iter().any(|f| f.contains("Neubert & Brunner (2007)")));

    // Seeded Monte Carlo permutation (n_a = 12, n_b = 12 -> C(24, 12) = 2,704,156 > 500).
    let mc_a: Vec<f64> = (0..12).map(|i| (i as f64) * 1.1).collect();
    let mc_b: Vec<f64> = (0..12).map(|i| 3.5 + (i as f64) * 2.3).collect();
    let mc1 =
        brunner_munzel_with_method(&mc_a, &mc_b, true, conf(95.0), BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 500, seed: 42 })
            .unwrap();
    let mc2 =
        brunner_munzel_with_method(&mc_a, &mc_b, true, conf(95.0), BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 500, seed: 42 })
            .unwrap();
    assert!(!mc1.exact_permutation_used);
    assert_eq!(mc1.permutations_evaluated, Some(500));
    assert_eq!(mc1.permutation_seed, Some(42));
    assert_eq!(mc1.p_value.to_bits(), mc2.p_value.to_bits(), "same seed must be bit-identical");
    assert!((mc1.p_value - mc1.asymptotic_p_value).abs() < 0.08, "MC permutation p should track asymptotic p");

    // Monotone invariance: applying exp() leaves W, p_hat, df, and p_value unchanged.
    let exp_a: Vec<f64> = mc_a.iter().map(|v| (v * 0.2).exp()).collect();
    let exp_b: Vec<f64> = mc_b.iter().map(|v| (v * 0.2).exp()).collect();
    let r_orig = brunner_munzel(&mc_a, &mc_b, true, conf(95.0)).unwrap();
    let r_exp = brunner_munzel(&exp_a, &exp_b, true, conf(95.0)).unwrap();
    assert_close(r_orig.statistic, r_exp.statistic, 1e-12, "monotone W invariance");
    assert_close(r_orig.relative_effect, r_exp.relative_effect, 1e-12, "monotone p_hat invariance");
    assert_close(r_orig.p_value, r_exp.p_value, 1e-12, "monotone p invariance");

    // ResultSheet integration with permutation_p = true.
    let mc_sheet = col_sheet("bm-mc", &[("A", &mc_a), ("B", &mc_b)]);
    let mc_res = run_kind(
        &mc_sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::BrunnerMunzel,
            permutation_p: true,
            permutation_count: Some(500),
            permutation_seed: Some(42),
            ..Default::default()
        }),
    )
    .unwrap();
    assert_close(scalar(&mc_res, "PValue"), mc1.p_value, 1e-15, "sheet MC permutation PValue");
    assert_close(scalar(&mc_res, "BrunnerMunzelW"), mc1.statistic, 1e-15, "sheet BrunnerMunzelW");
}

#[test]
fn tost_equivalence_decisions_and_sheets() {
    use curvebook_doc::{EquivalenceBoundsUnit, EquivalenceSpec};
    use curvebook_stats::two_group::{TostDecision, tost_one_sample, tost_paired, tost_unpaired_student, tost_welch};

    let a = [10.1, 10.4, 9.9, 10.2, 10.0, 10.3, 9.8, 10.1];
    let b_close = [10.0, 10.3, 10.1, 10.2, 9.9, 10.2, 10.0, 10.1];
    let b_far = [14.1, 14.4, 13.9, 14.2, 14.0, 14.3, 13.8, 14.1];
    let b_wide = [8.5, 11.8, 9.1, 11.4, 9.6, 10.9, 8.9, 11.5];

    // Decision states: Equivalent, Not equivalent, Inconclusive.
    let eq = EquivalenceSpec { lower: -0.5, upper: 0.5, unit: EquivalenceBoundsUnit::Raw };
    assert_eq!(tost_unpaired_student(&a, &b_close, eq, conf(95.0)).unwrap().decision, TostDecision::Equivalent);
    assert_eq!(tost_unpaired_student(&a, &b_far, eq, conf(95.0)).unwrap().decision, TostDecision::NotEquivalent);
    assert_eq!(tost_unpaired_student(&a, &b_wide, eq, conf(95.0)).unwrap().decision, TostDecision::Inconclusive);

    // Standardized SD labels across Welch, Paired, and One-sample.
    let eq_std = EquivalenceSpec { lower: -0.5, upper: 0.5, unit: EquivalenceBoundsUnit::Standardized };
    let tw = tost_welch(&a, &b_close, eq_std, conf(95.0)).unwrap();
    assert_eq!(tw.standardizing_sd_label, Some("Pooled SD"));
    assert!(tw.standardizing_sd.unwrap() > 0.0);

    let tp = tost_paired(&a, &b_close, eq_std, conf(95.0)).unwrap();
    assert_eq!(tp.standardizing_sd_label, Some("SD of paired differences"));
    assert!(tp.standardizing_sd.unwrap() > 0.0);

    let to = tost_one_sample(&a, 10.0, eq_std, conf(95.0)).unwrap();
    assert_eq!(to.standardizing_sd_label, Some("Sample SD"));
    assert!(to.standardizing_sd.unwrap() > 0.0);

    // ResultSheet integration across UnpairedT, WelchT, PairedT, and OneSampleT.
    let sheet = col_sheet("tost-sheet", &[("A", &a), ("B", &b_close)]);
    for method in [TwoGroupMethod::UnpairedT, TwoGroupMethod::WelchT, TwoGroupMethod::PairedT, TwoGroupMethod::OneSampleT { hypothetical: 10.0 }] {
        let res = run_kind(&sheet, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, equivalence: Some(eq), ..Default::default() })).unwrap();
        assert!(res.tabs.iter().any(|t| t.id == "tost-equivalence"), "missing TOST tab for {method:?}");
        assert!(scalar(&res, "TostPValue").is_finite());
        assert!(scalar(&res, "TostTLower").is_finite());
        assert!(scalar(&res, "TostTUpper").is_finite());
        assert!(scalar(&res, "TostCiLower") < scalar(&res, "TostCiUpper"));
    }
}

#[test]
fn tost_equivalence_degenerate_error_cases() {
    use curvebook_doc::{EquivalenceBoundsUnit, EquivalenceSpec};
    use curvebook_stats::two_group::{tost_one_sample, tost_paired, tost_unpaired_student, tost_welch};

    let a = [10.1, 10.4, 9.9, 10.2, 10.0, 10.3, 9.8, 10.1];
    let b_close = [10.0, 10.3, 10.1, 10.2, 9.9, 10.2, 10.0, 10.1];
    let eq = EquivalenceSpec { lower: -0.5, upper: 0.5, unit: EquivalenceBoundsUnit::Raw };

    // Degenerate bounds: lower >= upper, non-finite bounds, invalid alpha.
    for bad_eq in [
        EquivalenceSpec { lower: 0.5, upper: 0.5, unit: EquivalenceBoundsUnit::Raw },
        EquivalenceSpec { lower: 0.8, upper: -0.8, unit: EquivalenceBoundsUnit::Raw },
        EquivalenceSpec { lower: f64::NAN, upper: 0.5, unit: EquivalenceBoundsUnit::Raw },
        EquivalenceSpec { lower: -0.5, upper: f64::INFINITY, unit: EquivalenceBoundsUnit::Raw },
    ] {
        assert!(matches!(tost_unpaired_student(&a, &b_close, bad_eq, conf(95.0)), Err(StatsError::InvalidParameter { .. })));
        assert!(matches!(tost_welch(&a, &b_close, bad_eq, conf(95.0)), Err(StatsError::InvalidParameter { .. })));
        assert!(matches!(tost_paired(&a, &b_close, bad_eq, conf(95.0)), Err(StatsError::InvalidParameter { .. })));
        assert!(matches!(tost_one_sample(&a, 10.0, bad_eq, conf(95.0)), Err(StatsError::InvalidParameter { .. })));
    }
    assert!(matches!(tost_unpaired_student(&a, &b_close, eq, conf(40.0)), Err(StatsError::InvalidParameter { name: "equivalence_alpha", .. })));

    let const_x = [5.0, 5.0, 5.0, 5.0];
    assert!(matches!(tost_unpaired_student(&const_x, &const_x, eq, conf(95.0)), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(tost_welch(&const_x, &const_x, eq, conf(95.0)), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(tost_paired(&const_x, &const_x, eq, conf(95.0)), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(tost_one_sample(&const_x, 5.0, eq, conf(95.0)), Err(StatsError::ZeroVariance { .. })));

    let single = [10.0];
    assert!(matches!(tost_unpaired_student(&single, &b_close, eq, conf(95.0)), Err(StatsError::InsufficientSampleSize { .. })));
    assert!(matches!(tost_welch(&a, &single, eq, conf(95.0)), Err(StatsError::InsufficientSampleSize { .. })));
    assert!(matches!(tost_paired(&single, &single, eq, conf(95.0)), Err(StatsError::InsufficientSampleSize { .. })));
    assert!(matches!(tost_one_sample(&single, 10.0, eq, conf(95.0)), Err(StatsError::InsufficientSampleSize { .. })));

    // Non-parametric methods reject equivalence spec cleanly.
    let sheet = col_sheet("tost-reject", &[("A", &a), ("B", &b_close)]);
    assert!(matches!(
        run_kind(
            &sheet,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, equivalence: Some(eq), ..Default::default() })
        ),
        Err(StatsError::IncompatibleAnalysisSpec { .. })
    ));
}

#[test]
fn two_group_bootstrap_rejected_for_one_sample_and_presummarized() {
    use curvebook_doc::{BootstrapCiSpec, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, SubcolumnMode, TableArchetype};

    let raw = col_sheet("raw-boot", &[("A", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("B", &[2.0, 3.0, 4.0, 5.0, 6.0])]);
    for method in [
        TwoGroupMethod::OneSampleT { hypothetical: 0.0 },
        TwoGroupMethod::OneSampleWilcoxon { hypothetical: 0.0 },
        TwoGroupMethod::OneSampleRatioT { hypothetical: 1.0 },
    ] {
        assert!(matches!(
            run_kind(
                &raw,
                AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, bootstrap_ci: Some(BootstrapCiSpec::default()), ..Default::default() })
            ),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
    }

    let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 2, 1).unwrap();
    tbl.subcolumn_mode = SubcolumnMode::MeanSdN;
    tbl.data_sets[0].cells[0] = vec![curvebook_doc::Cell::number(10.0), curvebook_doc::Cell::number(1.5), curvebook_doc::Cell::number(12.0)];
    tbl.data_sets[1].cells[0] = vec![curvebook_doc::Cell::number(12.0), curvebook_doc::Cell::number(1.4), curvebook_doc::Cell::number(12.0)];
    let summary_sheet = DataSheet::new("sum-boot", "Pre-Summarized", TableArchetype::Column(tbl)).unwrap();

    assert!(matches!(
        run_kind(
            &summary_sheet,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::UnpairedT,
                bootstrap_ci: Some(BootstrapCiSpec::default()),
                ..Default::default()
            })
        ),
        Err(StatsError::RequiresRawReplicates)
    ));
    assert!(matches!(
        run_kind(
            &summary_sheet,
            AnalysisKind::DescriptiveStats(DescriptiveSpec { bootstrap_ci: Some(BootstrapCiSpec::default()), ..Default::default() })
        ),
        Err(StatsError::RequiresRawReplicates)
    ));
}

#[test]
fn tost_runtime_failure_preserves_t_test_and_overwhelming_bf10_displays_text_cell() {
    use curvebook_doc::{
        AnalysisSpec, BayesFactorSpec, ChecklistStatus, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, EquivalenceBoundsUnit,
        EquivalenceSpec, ResultCell, SubcolumnMode, TableArchetype,
    };

    // 1. TOST at 50% confidence (alpha = 0.5) degrades with warning instead of discarding the t-test.
    let sheet = col_sheet("tost-degrade", &[("A", &[10.0, 10.2, 9.8, 10.1, 9.9]), ("B", &[10.1, 10.3, 9.7, 10.0, 10.2])]);
    let mut spec = AnalysisSpec::new(
        "res-tost-50",
        "tost-degrade",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::UnpairedT,
            equivalence: Some(EquivalenceSpec { lower: -0.5, upper: 0.5, unit: EquivalenceBoundsUnit::Raw }),
            ..Default::default()
        }),
    )
    .unwrap();
    spec.set_confidence_percent(50.0).unwrap();
    let res = curvebook_stats::run_analysis(&sheet, &spec).unwrap();
    assert!(res.tabs.iter().any(|t| t.id == "two-group"), "primary t-test tab must be preserved");
    assert!(!res.tabs.iter().any(|t| t.id == "tost-equivalence"), "TOST tab must be omitted on alpha >= 0.5");
    assert!(res.scalars.iter().any(|s| s.key == "PValue"));
    assert!(res.checklist.iter().any(|c| c.assumption == "TOST equivalence test" && c.status == ChecklistStatus::Warn));

    // 2. Overwhelming BF10 (ln BF10 > 709) renders "> 1e308 (...)" text cell instead of blank cell,
    //    and publishes finite Log10BF10 scalar.
    let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 2, 1).unwrap();
    tbl.subcolumn_mode = SubcolumnMode::MeanSdN;
    tbl.data_sets[0].cells[0] = vec![curvebook_doc::Cell::number(0.0), curvebook_doc::Cell::number(1.0), curvebook_doc::Cell::number(1000.0)];
    tbl.data_sets[1].cells[0] = vec![curvebook_doc::Cell::number(5.0), curvebook_doc::Cell::number(1.0), curvebook_doc::Cell::number(1000.0)];
    let huge_t_sheet = DataSheet::new("bf-overflow", "Huge t", TableArchetype::Column(tbl)).unwrap();
    let bf_res = run_kind(
        &huge_t_sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::UnpairedT,
            bayes_factor: Some(BayesFactorSpec::default()),
            ..Default::default()
        }),
    )
    .unwrap();
    let main_tab = bf_res.tabs.first().unwrap();
    let bf10_idx = main_tab.row_labels.iter().position(|l| l == "Bayes factor (BF10)").unwrap();
    assert!(
        matches!(&main_tab.rows[bf10_idx][0], ResultCell::Text(s) if s.starts_with("> 1e308")),
        "expected overflow text cell, got {:?}",
        main_tab.rows[bf10_idx][0]
    );
    let rob_tab = bf_res.tabs.iter().find(|t| t.id == "bayes-factor-robustness").unwrap();
    assert!(rob_tab.rows.iter().all(|row| matches!(&row[1], ResultCell::Text(s) if s.starts_with("> 1e308"))));
    let log10_bf = bf_res.scalars.iter().find(|s| s.key == "Log10BF10").expect("Log10BF10 scalar must be present");
    assert!(log10_bf.value.is_finite() && log10_bf.value > 308.0);

    // 3. Descriptive bootstrap failure shows "N/A (reason)" and per-column footnote instead of blank cell.
    let tie_sheet = col_sheet("desc-boot-na", &[("Tied", &[1.0, 1.0, 1.0, 1.0, 5.0])]);
    let desc_res = run_kind(
        &tie_sheet,
        AnalysisKind::DescriptiveStats(DescriptiveSpec { bootstrap_ci: Some(curvebook_doc::BootstrapCiSpec::default()), ..Default::default() }),
    )
    .unwrap();
    let desc_tab = desc_res.tabs.iter().find(|t| t.id == "desc-summary").unwrap();
    let ci_row_idx = desc_tab.row_labels.iter().position(|l| l.contains("Bootstrap CI of Median")).unwrap();
    assert!(
        matches!(&desc_tab.rows[ci_row_idx][0], ResultCell::Text(s) if s.starts_with("N/A (")),
        "expected N/A explanation cell, got {:?}",
        desc_tab.rows[ci_row_idx][0]
    );
    assert!(desc_tab.footnotes.iter().any(|f| f.contains("Tied: Bootstrap CI of median unavailable")));
}

#[test]
fn tost_decision_requires_ci_strictly_outside_bounds_for_not_equivalent() {
    use curvebook_doc::{ConfidenceLevel, EquivalenceBoundsUnit, EquivalenceSpec};
    use curvebook_stats::two_group::{TostDecision, tost_unpaired_student};

    // 1. Asymmetric bounds [1.0, 3.0] (not containing 0): estimate (mean A - mean B) ~ 2.85 is
    //    inside the bounds, the 90% CI overlaps the upper bound 3.0, and NHST p < 0.05 (diff != 0).
    //    Because the 90% CI overlaps [1.0, 3.0], the decision MUST be Inconclusive, NOT NotEquivalent.
    let base = [0.0, 0.5, -0.5, 0.2, -0.2, 0.8, -0.8, 0.1, -0.1, 0.0];
    let shifted_asym = [2.85, 3.65, 2.05, 3.15, 2.35, 3.75, 1.95, 3.05, 2.45, 2.85];
    let asym = tost_unpaired_student(
        &shifted_asym,
        &base,
        EquivalenceSpec { lower: 1.0, upper: 3.0, unit: EquivalenceBoundsUnit::Raw },
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert!(asym.nhst_p_two_sided < 0.05, "NHST should reject 0 for asymmetric example");
    assert!(asym.ci_tost.0 > 1.0 && asym.ci_tost.0 < 3.0 && asym.ci_tost.1 > 3.0, "expected 90% CI overlapping upper bound: {:?}", asym.ci_tost);
    assert_eq!(asym.decision, TostDecision::Inconclusive, "overlapping 90% CI must be Inconclusive, not NotEquivalent");

    // 2. Symmetric bounds [-1.0, 1.0]: estimate ~ 0.90 with 90% CI overlapping 1.0 and NHST p < 0.05.
    //    Must also be Inconclusive because equivalence values inside [-1.0, 1.0] remain plausible.
    let base2 = [0.0, 0.4, -0.4, 0.2, -0.2, 0.5, -0.5, 0.1, -0.1, 0.0];
    let shifted_sym = [0.9, 1.4, 0.4, 1.1, 0.7, 1.5, 0.3, 1.0, 0.8, 0.9];
    let sym = tost_unpaired_student(
        &shifted_sym,
        &base2,
        EquivalenceSpec { lower: -1.0, upper: 1.0, unit: EquivalenceBoundsUnit::Raw },
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert!(sym.nhst_p_two_sided < 0.05);
    assert!(sym.ci_tost.0 > 0.0 && sym.ci_tost.0 < 1.0 && sym.ci_tost.1 > 1.0, "expected 90% CI overlapping upper bound 1.0: {:?}", sym.ci_tost);
    assert_eq!(sym.decision, TostDecision::Inconclusive);

    // 3. CI strictly above upper bound -> NotEquivalent.
    let shifted_outside = [4.0, 4.2, 3.8, 4.1, 3.9, 4.3, 3.7, 4.0, 4.1, 3.9];
    let outside = tost_unpaired_student(
        &shifted_outside,
        &base2,
        EquivalenceSpec { lower: -1.0, upper: 1.0, unit: EquivalenceBoundsUnit::Raw },
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert!(outside.ci_tost.0 >= 1.0);
    assert_eq!(outside.decision, TostDecision::NotEquivalent);
}

#[test]
fn cb006_brunner_munzel_directional_alternatives_control_fpr_and_swap_symmetry() {
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_stats::two_group::{BrunnerMunzelPMethod, brunner_munzel, brunner_munzel_with_alternative};

    // 1. Reversing group order swaps Greater <-> Less P-values exactly (asymptotic & exact perm).
    let a = [1.0, 2.0, 3.5, 4.0, 5.0, 6.0];
    let b = [4.5, 6.5, 7.0, 8.0, 9.0, 10.0];
    for p_method in [BrunnerMunzelPMethod::AsymptoticT, BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 1_000, seed: 7 }] {
        let g_ab = brunner_munzel_with_alternative(&a, &b, AlternativeHypothesis::Greater, conf(95.0), p_method).unwrap();
        let l_ab = brunner_munzel_with_alternative(&a, &b, AlternativeHypothesis::Less, conf(95.0), p_method).unwrap();
        let g_ba = brunner_munzel_with_alternative(&b, &a, AlternativeHypothesis::Greater, conf(95.0), p_method).unwrap();
        let l_ba = brunner_munzel_with_alternative(&b, &a, AlternativeHypothesis::Less, conf(95.0), p_method).unwrap();

        assert_close(g_ab.p_value, l_ba.p_value, 1e-12, "swap Greater(A,B) == Less(B,A)");
        assert_close(l_ab.p_value, g_ba.p_value, 1e-12, "swap Less(A,B) == Greater(B,A)");
        assert!(g_ab.p_value < 0.05, "B > A so Greater(A,B) should be small: {}", g_ab.p_value);
        assert!(l_ab.p_value > 0.95, "B > A so Less(A,B) should be large: {}", l_ab.p_value);
    }

    // Legacy two_tailed = false maps to invariant Greater (never data-snooped sign(W)).
    let legacy_ba = brunner_munzel(&b, &a, false, conf(95.0)).unwrap();
    let explicit_g_ba =
        brunner_munzel_with_alternative(&b, &a, AlternativeHypothesis::Greater, conf(95.0), BrunnerMunzelPMethod::AsymptoticT).unwrap();
    assert_close(legacy_ba.p_value, explicit_g_ba.p_value, 1e-15, "legacy two_tailed=false maps to fixed Greater");

    // 2. Exhaustive 924-permutation exchangeable-null check (12 distinct values, 6 vs 6 -> C(12,6) = 924).
    let pool: [f64; 12] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0];
    let mut comb = [0_usize, 1, 2, 3, 4, 5];
    let mut total = 0_usize;
    let mut rej_asym_two = 0_usize;
    let mut rej_asym_greater = 0_usize;
    let mut rej_asym_less = 0_usize;
    let mut rej_perm_two = 0_usize;
    let mut rej_perm_greater = 0_usize;
    let mut rej_perm_less = 0_usize;

    let perm_method = BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 1_000, seed: 1 };
    loop {
        let mut ga = Vec::with_capacity(6);
        let mut gb = Vec::with_capacity(6);
        let mut c_idx = 0;
        for (idx, &val) in pool.iter().enumerate() {
            if c_idx < 6 && comb[c_idx] == idx {
                ga.push(val);
                c_idx += 1;
            } else {
                gb.push(val);
            }
        }
        total += 1;

        if brunner_munzel_with_alternative(&ga, &gb, AlternativeHypothesis::TwoSided, conf(95.0), BrunnerMunzelPMethod::AsymptoticT).unwrap().p_value
            <= 0.05
        {
            rej_asym_two += 1;
        }
        if brunner_munzel_with_alternative(&ga, &gb, AlternativeHypothesis::Greater, conf(95.0), BrunnerMunzelPMethod::AsymptoticT).unwrap().p_value
            <= 0.05
        {
            rej_asym_greater += 1;
        }
        if brunner_munzel_with_alternative(&ga, &gb, AlternativeHypothesis::Less, conf(95.0), BrunnerMunzelPMethod::AsymptoticT).unwrap().p_value
            <= 0.05
        {
            rej_asym_less += 1;
        }
        if brunner_munzel_with_alternative(&ga, &gb, AlternativeHypothesis::TwoSided, conf(95.0), perm_method).unwrap().p_value <= 0.05 {
            rej_perm_two += 1;
        }
        if brunner_munzel_with_alternative(&ga, &gb, AlternativeHypothesis::Greater, conf(95.0), perm_method).unwrap().p_value <= 0.05 {
            rej_perm_greater += 1;
        }
        if brunner_munzel_with_alternative(&ga, &gb, AlternativeHypothesis::Less, conf(95.0), perm_method).unwrap().p_value <= 0.05 {
            rej_perm_less += 1;
        }

        // Advance 6-combination of 0..12.
        let mut advanced = false;
        for i in (0..6).rev() {
            if comb[i] < 12 - 6 + i {
                comb[i] += 1;
                for j in (i + 1)..6 {
                    comb[j] = comb[j - 1] + 1;
                }
                advanced = true;
                break;
            }
        }
        if !advanced {
            break;
        }
    }
    assert_eq!(total, 924);
    for (label, count) in [("perm two-sided", rej_perm_two), ("perm greater", rej_perm_greater), ("perm less", rej_perm_less)] {
        let fpr = (count as f64) / (total as f64);
        assert!(fpr <= 0.05 + 1e-12, "{label} FPR {fpr:.4} ({count}/{total}) exceeded 5%");
    }
    // Exact studentized permutation controls FPR <= 5% for two-sided, Greater, and Less.
    for (label, count) in [("perm two-sided", rej_perm_two), ("perm greater", rej_perm_greater), ("perm less", rej_perm_less)] {
        let fpr = (count as f64) / (total as f64);
        assert!(fpr <= 0.05 + 1e-12, "{label} FPR {fpr:.4} ({count}/{total}) exceeded 5%");
    }
    // Pre-specified one-sided asymptotic alternatives reject symmetrically and stay <= 5% (unlike
    // post-hoc tail snooping, which rejected rej_asym_greater + rej_asym_less = 90/924 = 9.74%).
    assert_eq!(rej_asym_greater, rej_asym_less, "exchangeable 6v6 null must give symmetric Greater/Less counts");
    assert!(rej_asym_two < rej_asym_greater + rej_asym_less);
    assert!((rej_asym_greater as f64) / (total as f64) <= 0.05 + 1e-12, "asym one-sided FPR {}/{total} exceeded 5%", rej_asym_greater);

    // 3. ResultSheet integration with explicit alternative on TwoGroupSpec.
    let sheet = col_sheet("bm-alt-sheet", &[("A", &b), ("B", &a)]);
    let res_less = run_kind(
        &sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::BrunnerMunzel,
            two_tailed: false,
            alternative: Some(AlternativeHypothesis::Less),
            ..Default::default()
        }),
    )
    .unwrap();
    let res_greater = run_kind(
        &sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::BrunnerMunzel,
            two_tailed: false,
            alternative: Some(AlternativeHypothesis::Greater),
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(scalar(&res_less, "PValue") < 0.05);
    assert!(scalar(&res_greater, "PValue") > 0.95);
    let tab = res_less.tabs.first().unwrap();
    assert!(tab.row_labels.iter().any(|l| l == "Hypothesis alternative"));
}

#[test]
fn cb019_brunner_munzel_permutation_work_budget_and_cooperative_cancellation() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use curvebook_doc::AnalysisSpec;
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_stats::two_group::{BRUNNER_MUNZEL_MAX_PERMUTATION_WORK, BrunnerMunzelPMethod, brunner_munzel_with_options};
    use curvebook_stats::{CancellableStatsError, run_analysis_cancellable};

    // 1. Combined work budget rejection (n_total * n_permutations > BRUNNER_MUNZEL_MAX_PERMUTATION_WORK).
    let big_a: Vec<f64> = (0..600).map(|i| i as f64).collect();
    let big_b: Vec<f64> = (0..600).map(|i| (i as f64) + 0.5).collect();
    let planned_work = 1_200_u64 * 100_000_u64;
    assert!(planned_work > BRUNNER_MUNZEL_MAX_PERMUTATION_WORK);
    let budget_err = brunner_munzel_with_options(
        &big_a,
        &big_b,
        AlternativeHypothesis::TwoSided,
        conf(95.0),
        BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 100_000, seed: 42 },
        None,
    )
    .unwrap_err();
    assert!(
        matches!(budget_err, CancellableStatsError::Stats(StatsError::InvalidParameter { name: "permutation_work_budget", .. })),
        "expected permutation_work_budget error, got {budget_err:?}"
    );

    // 2. Immediate deterministic cooperative cancellation via pre-set flag (direct & dispatch).
    let small_a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let small_b = [2.5, 3.5, 4.5, 5.5, 6.5, 7.5];
    let pre_cancelled = AtomicBool::new(true);
    let err_exact = brunner_munzel_with_options(
        &small_a,
        &small_b,
        AlternativeHypothesis::TwoSided,
        conf(95.0),
        BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 1_000, seed: 1 },
        Some(&pre_cancelled),
    )
    .unwrap_err();
    assert_eq!(err_exact, CancellableStatsError::Cancelled);

    let mc_a: Vec<f64> = (0..12).map(|i| i as f64).collect();
    let mc_b: Vec<f64> = (0..12).map(|i| (i as f64) + 0.3).collect();
    let err_mc = brunner_munzel_with_options(
        &mc_a,
        &mc_b,
        AlternativeHypothesis::TwoSided,
        conf(95.0),
        BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 1_000, seed: 1 },
        Some(&pre_cancelled),
    )
    .unwrap_err();
    assert_eq!(err_mc, CancellableStatsError::Cancelled);

    let sheet = col_sheet("bm-cancel", &[("A", &mc_a), ("B", &mc_b)]);
    let spec = AnalysisSpec::new(
        "res-bm-cancel",
        "bm-cancel",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::BrunnerMunzel,
            permutation_p: true,
            permutation_count: Some(1_000),
            permutation_seed: Some(7),
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(run_analysis_cancellable(&sheet, &spec, Some(&pre_cancelled)).unwrap_err(), CancellableStatsError::Cancelled);

    // 3. Mid-loop cooperative cancellation stops a long Monte Carlo permutation run cleanly.
    let mid_a: Vec<f64> = (0..200).map(|i| i as f64).collect();
    let mid_b: Vec<f64> = (0..200).map(|i| (i as f64) + 0.5).collect();
    let mid_flag = AtomicBool::new(false);
    let mid_outcome = std::thread::scope(|s| {
        let handle = s.spawn(|| {
            brunner_munzel_with_options(
                &mid_a,
                &mid_b,
                AlternativeHypothesis::TwoSided,
                conf(95.0),
                BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 100_000, seed: 11 },
                Some(&mid_flag),
            )
        });
        std::thread::sleep(std::time::Duration::from_millis(5));
        mid_flag.store(true, Ordering::Relaxed);
        handle.join().unwrap()
    });
    assert_eq!(mid_outcome.unwrap_err(), CancellableStatsError::Cancelled);
}

#[test]
fn cb010_standardized_tost_uses_noncentral_t_and_controls_boundary_type1_error() {
    use curvebook_doc::{EquivalenceBoundsUnit, EquivalenceSpec};
    use curvebook_math::dist::nct_cdf;
    use curvebook_math::rng::DeterministicRng;
    use curvebook_stats::two_group::{
        TostDecision, one_sample_t_test_from_summary, tost_from_one_sample_result, tost_one_sample, tost_paired, tost_unpaired_student, tost_welch,
    };

    // 1. Audit probe: n = 50, SD = 1, mean = 5.3 / sqrt(50), null = 0, bounds = [-1, 1] standardized.
    //    Exact noncentral-t p_upper = pt(5.3, 49, ncp = sqrt(50)) = 0.056668... (> 0.05 -> NOT Equivalent).
    let n = 50.0_f64;
    let mean = 5.3 / n.sqrt();
    let one_res = one_sample_t_test_from_summary(mean, 1.0, n, 0.0, true, conf(95.0)).unwrap();
    let eq_std = EquivalenceSpec { lower: -1.0, upper: 1.0, unit: EquivalenceBoundsUnit::Standardized };
    let tost = tost_from_one_sample_result(&one_res, eq_std, conf(95.0)).unwrap();
    let expected_p_upper = nct_cdf(5.3, 49.0, n.sqrt()).unwrap();
    // oracle: R stats::pt(5.3, df = 49, ncp = sqrt(50)) = 0.0566678319658756
    assert_close(expected_p_upper, 0.056_667_831_965_875_6, 1e-11, "nct oracle at audit probe");
    assert_close(tost.p_upper, expected_p_upper, 1e-12, "standardized TOST p_upper");
    assert_close(tost.p_tost, expected_p_upper, 1e-12, "standardized TOST p_tost");
    assert!(tost.p_tost > 0.05, "audit probe must NOT reject non-equivalence: {}", tost.p_tost);
    assert_ne!(tost.decision, TostDecision::Equivalent);
    assert_eq!(tost.decision, TostDecision::Inconclusive);

    // 2. Verify exact noncentral-t values for d1_oracle_tost_equivalence_r_4_5_2 standardized case
    //    and dual CI consistency across OneSample, Paired, Pooled Student, and Welch TOST.
    let a = [10.1, 10.4, 9.9, 10.2, 10.0, 10.3, 9.8, 10.1];
    let b = [9.2, 11.1, 10.4, 9.5, 10.8, 10.0, 11.4, 9.6, 10.2, 10.7];
    let eq_05 = EquivalenceSpec { lower: -0.5, upper: 0.5, unit: EquivalenceBoundsUnit::Standardized };
    for res in [
        tost_one_sample(&a, 10.0, eq_05, conf(95.0)).unwrap(),
        tost_paired(&a, &[10.3, 10.2, 10.1, 10.0, 10.2, 10.1, 9.9, 10.3], eq_05, conf(95.0)).unwrap(),
        tost_unpaired_student(&a, &b, eq_05, conf(95.0)).unwrap(),
        tost_welch(&a, &b, eq_05, conf(95.0)).unwrap(),
    ] {
        let equiv_by_p = res.p_tost < res.alpha;
        let equiv_by_ci = res.ci_tost.0 > res.raw_bounds.0 && res.ci_tost.1 < res.raw_bounds.1;
        assert_eq!(equiv_by_p, equiv_by_ci, "CI and p_tost must agree for {}", res.method_label);
    }

    // 3. Monte Carlo Type I error check at boundary d = 1.0 (bounds [-1.0, 1.0], alpha = 0.05):
    //    Under central-t, n=50 had ~6.75% FPR; noncentral-t controls FPR near 5%.
    let mut rng = DeterministicRng::from_seed(0x544F_5354_5F44_3100);
    let mut next_normal = || -> f64 {
        let u1 = rng.next_f64().max(1e-15_f64);
        let u2 = rng.next_f64();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    };
    let n_sim = 2_000_usize;
    let mut rej_one = 0_usize;
    let mut rej_paired = 0_usize;
    let mut rej_student = 0_usize;
    let mut rej_welch = 0_usize;
    for _ in 0..n_sim {
        let x_one: Vec<f64> = (0..50).map(|_| 1.0 + next_normal()).collect();
        if tost_one_sample(&x_one, 0.0, eq_std, conf(95.0)).unwrap().decision == TostDecision::Equivalent {
            rej_one += 1;
        }
        let x_p1: Vec<f64> = (0..30).map(|_| 1.0 + next_normal()).collect();
        let x_p2 = vec![0.0_f64; 30];
        if tost_paired(&x_p1, &x_p2, eq_std, conf(95.0)).unwrap().decision == TostDecision::Equivalent {
            rej_paired += 1;
        }
        let x_s1: Vec<f64> = (0..20).map(|_| 1.0 + next_normal()).collect();
        let x_s2: Vec<f64> = (0..30).map(|_| next_normal()).collect();
        if tost_unpaired_student(&x_s1, &x_s2, eq_std, conf(95.0)).unwrap().decision == TostDecision::Equivalent {
            rej_student += 1;
        }
        // Heteroscedastic Welch boundary: sd_a = 1.0, sd_b = 3.0 -> pooled pop sd = sqrt((19*1 + 29*9)/48)
        let sp_pop = ((19.0 * 1.0 + 29.0 * 9.0) / 48.0_f64).sqrt();
        let x_w1: Vec<f64> = (0..20).map(|_| sp_pop + next_normal()).collect();
        let x_w2: Vec<f64> = (0..30).map(|_| 3.0 * next_normal()).collect();
        if tost_welch(&x_w1, &x_w2, eq_std, conf(95.0)).unwrap().decision == TostDecision::Equivalent {
            rej_welch += 1;
        }
    }
    for (name, rej) in [("one-sample", rej_one), ("paired", rej_paired), ("student", rej_student), ("welch", rej_welch)] {
        let fpr = (rej as f64) / (n_sim as f64);
        assert!(fpr <= 0.06, "{name} standardized TOST boundary FPR {fpr:.4} ({rej}/{n_sim}) too high");
    }
}

#[test]
fn cb017_ratio_and_lognormal_bootstrap_resample_on_primary_log_scale() {
    use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec};
    use curvebook_stats::two_group::ratio_paired_t_test;

    // 1. Audit dataset for RatioPairedT: A = [2, 3, 4, 100, 2], B = [1, 1, 2, 200, 1].
    //    Primary Hedges' gz on ln(A / B) is +0.576291..., whereas untransformed diffs give -0.330438.
    let a = [2.0, 3.0, 4.0, 100.0, 2.0];
    let b = [1.0, 1.0, 2.0, 200.0, 1.0];
    let boot = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 42 };

    let primary = ratio_paired_t_test(&a, &b, true, conf(95.0)).unwrap();
    let expected_gz = primary.hedges_gz.unwrap();
    assert!(expected_gz > 0.57 && expected_gz < 0.58, "unexpected primary gz: {expected_gz}");

    let sheet = col_sheet("cb017-ratio", &[("A", &a), ("B", &b)]);
    let res = run_kind(
        &sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::RatioPairedT, bootstrap_ci: Some(boot), ..Default::default() }),
    )
    .unwrap();

    let boot_tab = res.tabs.iter().find(|t| t.id == "bootstrap-ci").expect("bootstrap-ci tab");
    let gz_idx = boot_tab.row_labels.iter().position(|l| l == "Hedges' gz (ln scale)").expect("Hedges' gz (ln scale) row");
    let boot_gz = match boot_tab.rows[gz_idx][0] {
        curvebook_doc::ResultCell::Number { value: v, .. } => v,
        ref other => panic!("expected numeric Hedges' gz cell, got {other:?}"),
    };
    assert_close(boot_gz, expected_gz, 1e-12, "bootstrap Hedges' gz matches primary ratio paired t-test");

    let gmr_idx = boot_tab.row_labels.iter().position(|l| l == "Geometric mean of ratios (A / B)").expect("Geometric mean of ratios row");
    let boot_gmr = match boot_tab.rows[gmr_idx][0] {
        curvebook_doc::ResultCell::Number { value: v, .. } => v,
        ref other => panic!("expected numeric GMR cell, got {other:?}"),
    };
    assert_close(boot_gmr, primary.geometric_mean_ratio.unwrap(), 1e-12, "bootstrap GMR matches primary GMR");
    assert_close(scalar(&res, "BootstrapGeometricMeanRatioLower"), scalar(&res, "BootstrapMeanDiffLower").exp(), 1e-12, "GMR lower == exp(ln lower)");
    assert_close(scalar(&res, "BootstrapGeometricMeanRatioUpper"), scalar(&res, "BootstrapMeanDiffUpper").exp(), 1e-12, "GMR upper == exp(ln upper)");

    // 2. Unpaired lognormal variants also resample on ln scale and match primary Hedges' g (ln scale).
    let ua = [2.0, 4.0, 8.0, 16.0, 32.0];
    let ub = [1.0, 2.0, 4.0, 8.0, 100.0];
    let usheet = col_sheet("cb017-lognormal", &[("A", &ua), ("B", &ub)]);
    for method in [TwoGroupMethod::LognormalUnpairedT, TwoGroupMethod::LognormalWelchT] {
        let ures =
            run_kind(&usheet, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, bootstrap_ci: Some(boot), ..Default::default() })).unwrap();
        let u_boot_tab = ures.tabs.iter().find(|t| t.id == "bootstrap-ci").unwrap();
        let g_idx = u_boot_tab.row_labels.iter().position(|l| l == "Hedges' g (ln scale)").unwrap();
        let boot_g = match u_boot_tab.rows[g_idx][0] {
            curvebook_doc::ResultCell::Number { value: v, .. } => v,
            ref other => panic!("expected numeric Hedges' g cell, got {other:?}"),
        };
        assert_close(boot_g, scalar(&ures, "HedgesG"), 1e-12, "unpaired lognormal bootstrap Hedges' g matches primary");
        assert!(u_boot_tab.row_labels.iter().any(|l| l == "Geometric mean ratio (A / B)"));
    }
}

#[test]
fn cb021_jzs_bayes_factor_extreme_wide_prior_monotone_and_matches_limit() {
    use curvebook_stats::two_group::jzs_t_bayes_factor;

    // t = 0, N = 20, df = 19, r = 1e308 vs 1.7e308:
    // Analytical large-r limit at t = 0: BF10 ~ sqrt(2 / (pi * N)) / r.
    let r1 = 1e308_f64;
    let r2 = 1.7e308_f64;
    let bf1 = jzs_t_bayes_factor(0.0, 20.0, 19.0, r1).unwrap();
    let bf2 = jzs_t_bayes_factor(0.0, 20.0, 19.0, r2).unwrap();

    assert!(bf1.log_bf10.is_finite());
    assert!(bf2.log_bf10.is_finite());
    assert!(bf2.log_bf10 < bf1.log_bf10, "widening prior from {r1:e} to {r2:e} must strictly decrease ln(BF10)");
    assert!(bf2.bf10 < bf1.bf10, "widening prior from {r1:e} to {r2:e} must strictly decrease BF10");

    let limit1 = 0.5 * (2.0 / (std::f64::consts::PI * 20.0)).ln() - r1.ln();
    let limit2 = 0.5 * (2.0 / (std::f64::consts::PI * 20.0)).ln() - r2.ln();
    assert_close(bf1.log_bf10, limit1, 1e-10, "ln(BF10) at r=1e308 matches analytical large-scale limit");
    assert_close(bf2.log_bf10, limit2, 1e-10, "ln(BF10) at r=1.7e308 matches analytical large-scale limit");
}

#[test]
fn cb025_jzs_sensitivity_grid_failure_preserves_selected_prior_result() {
    use curvebook_doc::{BayesFactorSpec, ChecklistStatus, ResultCell};
    use curvebook_stats::two_group::jzs_t_bayes_factor;

    // Audit dataset: [1 - 1e-8, 1 + 1e-8] vs hypothetical = 0 with r = 1e8 (t = 1e8, N = 2, df = 1).
    let vals = [1.0 - 1e-8, 1.0 + 1e-8];
    let direct = jzs_t_bayes_factor(1e8, 2.0, 1.0, 1e8).unwrap();
    assert!(direct.bf10 > 3.0e7 && direct.bf10 < 4.0e7, "unexpected direct BF10: {}", direct.bf10);

    let sheet = col_sheet("cb025-jzs", &[("X", &vals)]);
    let res = run_kind(
        &sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 },
            bayes_factor: Some(BayesFactorSpec { prior_scale_r: 1e8 }),
            ..Default::default()
        }),
    )
    .unwrap();

    // Selected-prior result MUST be published on main tab and scalars even when sensitivity points fail.
    let sheet_bf10 = scalar(&res, "BF10");
    assert!((sheet_bf10 - direct.bf10).abs() <= 1e-7 * direct.bf10, "selected-prior BF10 mismatch: sheet={sheet_bf10} vs direct={}", direct.bf10);
    assert_close(scalar(&res, "BayesFactorPriorScaleR"), 1e8, 1e-12, "selected prior scale preserved");
    let main_tab = res.tabs.first().unwrap();
    assert!(main_tab.row_labels.iter().any(|l| l == "Bayes factor (BF10)"));

    let rob_tab = res.tabs.iter().find(|t| t.id == "bayes-factor-robustness").expect("robustness tab present");
    let has_selected_row = rob_tab.rows.iter().any(|row| {
        matches!(row[0], ResultCell::Number { value: r, .. } if (r - 1e8).abs() <= 1.0)
            && matches!(row[1], ResultCell::Number { value: v, .. } if v > 3.0e7)
    });
    assert!(has_selected_row, "robustness tab must include the successful r=1e8 point");

    let unavailable_rows = rob_tab.rows.iter().filter(|row| matches!(&row[1], ResultCell::Text(s) if s == "Unavailable")).count();
    assert!(unavailable_rows > 0, "expected failing extreme sensitivity grid point(s) to be marked Unavailable");
    assert!(
        res.checklist.iter().any(|c| c.assumption == "JZS Bayes factor sensitivity grid" && c.status == ChecklistStatus::Warn),
        "expected checklist warning naming failed sensitivity points"
    );
}

fn next_comb(comb: &mut [usize], n: usize) -> bool {
    let k = comb.len();
    for i in (0..k).rev() {
        if comb[i] < n - k + i {
            comb[i] += 1;
            for j in (i + 1)..k {
                comb[j] = comb[j - 1] + 1;
            }
            return true;
        }
    }
    false
}

#[test]
fn brunner_munzel_exact_permutation_null_fpr_bounded_by_alpha() {
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_stats::two_group::{BrunnerMunzelPMethod, brunner_munzel_with_alternative};

    // Under exchangeability (H0: F_A = F_B), conditional on the pooled multiset of size N = n_a + n_b,
    // all C(N, n_a) group assignments are equally likely. Exact studentized permutation enumeration
    // must keep the exact Type I error rate P(p <= alpha) <= alpha for TwoSided, Greater, and Less.
    let scenarios: &[(&str, &[f64], usize)] = &[
        ("balanced_4_4_untied", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0], 4),
        ("unbalanced_3_4_untied", &[1.0, 2.5, 4.0, 5.5, 7.0, 9.0, 12.0], 3),
        ("balanced_4_4_tied", &[1.0, 1.0, 2.0, 3.0, 3.0, 3.0, 4.0, 5.0], 4),
    ];
    let alphas = [0.01_f64, 0.05, 0.10];
    let alternatives = [AlternativeHypothesis::TwoSided, AlternativeHypothesis::Greater, AlternativeHypothesis::Less];
    let p_method = BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 1_000, seed: 42 };

    for &(label, pooled, na) in scenarios {
        let n = pooled.len();
        for &alt in &alternatives {
            let mut comb: Vec<usize> = (0..na).collect();
            let mut p_values = Vec::new();
            loop {
                let mut a = Vec::with_capacity(na);
                let mut b = Vec::with_capacity(n - na);
                let mut pos = 0;
                for (idx, &val) in pooled.iter().enumerate() {
                    if pos < na && comb[pos] == idx {
                        a.push(val);
                        pos += 1;
                    } else {
                        b.push(val);
                    }
                }
                let res = brunner_munzel_with_alternative(&a, &b, alt, conf(95.0), p_method).unwrap();
                assert!(res.exact_permutation_used, "{label} {alt:?}: expected exact enumeration");
                assert!((0.0..=1.0).contains(&res.p_value), "{label} {alt:?}: p out of [0,1]: {}", res.p_value);
                p_values.push(res.p_value);
                if !next_comb(&mut comb, n) {
                    break;
                }
            }
            let total = p_values.len() as f64;
            for &alpha in &alphas {
                let rejections = p_values.iter().filter(|&&p| p <= alpha + 1e-12).count() as f64;
                let exact_fpr = rejections / total;
                assert!(
                    exact_fpr <= alpha + 1e-12,
                    "{label} {alt:?} alpha={alpha}: exact null FPR {exact_fpr:.6} exceeded alpha ({rejections}/{total})"
                );
            }
        }
    }
}

#[test]
fn standardized_tost_exact_null_boundary_fpr_bounded_by_alpha() {
    use curvebook_doc::{EquivalenceBoundsUnit, EquivalenceSpec};
    use curvebook_math::dist::nct_cdf;
    use curvebook_math::roots::{RootOptions, brent_root};
    use curvebook_stats::two_group::{
        PairedTResult, TostDecision, one_sample_t_test_from_summary, tost_from_one_sample_result, tost_from_paired_result, tost_from_unpaired_result,
        unpaired_t_test_from_summary,
    };

    // Under the normal model, the standardized TOST pivot T = estimate / se follows the exact
    // noncentral-t distribution t(df, ncp = delta * ncp_scale). At the null equivalence boundaries
    // delta = delta_L and delta = delta_U, the exact Type I error rate is
    //   P_{delta}(t_crit_L < T < t_crit_U) = F_{t(df, delta * ncp_scale)}(t_crit_U) - F_{t(df, delta * ncp_scale)}(t_crit_L)
    // whenever t_crit_L < t_crit_U (and 0 otherwise). Verify this stays <= alpha exactly (no Monte Carlo).
    let check_boundary_fpr = |label: &str,
                              df: f64,
                              ncp_scale: f64,
                              eq: EquivalenceSpec,
                              alpha: f64,
                              expect_nonempty: bool,
                              eval: &dyn Fn(f64) -> curvebook_stats::two_group::TostResult| {
        let opts = RootOptions::default();
        let lo_bound = (eq.lower * ncp_scale).min(eq.upper * ncp_scale) - 40.0;
        let hi_bound = (eq.lower * ncp_scale).max(eq.upper * ncp_scale) + 40.0;
        let t_crit_l = brent_root(|t| eval(t).p_lower - alpha, lo_bound, hi_bound, opts).unwrap();
        let t_crit_u = brent_root(|t| eval(t).p_upper - alpha, lo_bound, hi_bound, opts).unwrap();

        let (fpr_at_lower, fpr_at_upper) = if t_crit_l < t_crit_u {
            // Confirm the actual TOST decision boundary matches (t_crit_l, t_crit_u).
            let eps = 1e-4_f64.min(0.25 * (t_crit_u - t_crit_l));
            assert_eq!(eval(t_crit_l + eps).decision, TostDecision::Equivalent, "{label}: inside lower edge must declare Equivalent");
            assert_ne!(eval(t_crit_l - eps).decision, TostDecision::Equivalent, "{label}: outside lower edge must not declare Equivalent");
            assert_eq!(eval(t_crit_u - eps).decision, TostDecision::Equivalent, "{label}: inside upper edge must declare Equivalent");
            assert_ne!(eval(t_crit_u + eps).decision, TostDecision::Equivalent, "{label}: outside upper edge must not declare Equivalent");

            let ncp_l = eq.lower * ncp_scale;
            let ncp_u = eq.upper * ncp_scale;
            let fpr_l = nct_cdf(t_crit_u, df, ncp_l).unwrap() - nct_cdf(t_crit_l, df, ncp_l).unwrap();
            let fpr_u = nct_cdf(t_crit_u, df, ncp_u).unwrap() - nct_cdf(t_crit_l, df, ncp_u).unwrap();
            (fpr_l, fpr_u)
        } else {
            // Empty rejection region: verify midpoint is not Equivalent.
            let mid = 0.5 * (t_crit_l + t_crit_u);
            assert_ne!(eval(mid).decision, TostDecision::Equivalent, "{label}: empty rejection region must not declare Equivalent");
            (0.0, 0.0)
        };

        assert!(fpr_at_lower >= 0.0 && fpr_at_lower <= alpha + 1e-12, "{label}: exact FPR at delta_L = {fpr_at_lower} > alpha={alpha}");
        assert!(fpr_at_upper >= 0.0 && fpr_at_upper <= alpha + 1e-12, "{label}: exact FPR at delta_U = {fpr_at_upper} > alpha={alpha}");
        if expect_nonempty {
            assert!(fpr_at_lower > 0.0 && fpr_at_lower < alpha, "{label}: expected 0 < FPR(delta_L) < alpha, got {fpr_at_lower}");
            assert!(fpr_at_upper > 0.0 && fpr_at_upper < alpha, "{label}: expected 0 < FPR(delta_U) < alpha, got {fpr_at_upper}");
        }
    };

    let configs: &[(&str, f64, f64, f64)] = &[
        ("sym_0.5_a0.05", -0.5, 0.5, 95.0),
        ("asym_a0.05", -0.4, 0.6, 95.0),
        ("sym_0.5_a0.01", -0.5, 0.5, 99.0),
        ("sym_0.5_a0.10", -0.5, 0.5, 90.0),
    ];

    for &(tag, lo, hi, conf_pct) in configs {
        let c = conf(conf_pct);
        let alpha = c.alpha();
        let eq = EquivalenceSpec { lower: lo, upper: hi, unit: EquivalenceBoundsUnit::Standardized };

        // 1. Unpaired Student TOST (large n_a=60, n_b=65 -> non-empty rejection region even at alpha=0.01;
        //    small n_a=n_b=5 -> empty rejection region -> exact FPR == 0 <= alpha).
        for (na, nb, expect_nonempty) in [(60_usize, 65_usize, true), (5_usize, 5_usize, false)] {
            let df = (na + nb - 2) as f64;
            let ncp_scale = ((na * nb) as f64 / (na + nb) as f64).sqrt();
            let se = 1.0 / ncp_scale;
            check_boundary_fpr(&format!("student_{na}_{nb}_{tag}"), df, ncp_scale, eq, alpha, expect_nonempty, &|t| {
                let summary = unpaired_t_test_from_summary((t * se, 1.0, na as f64), (0.0, 1.0, nb as f64), true, c).unwrap();
                tost_from_unpaired_result(&summary, false, eq, c).unwrap()
            });
        }

        // 2. Paired TOST (n = 40 -> non-empty rejection region across all tested alphas).
        {
            let n = 40_usize;
            let df = (n - 1) as f64;
            let ncp_scale = (n as f64).sqrt();
            let se = 1.0 / ncp_scale;
            check_boundary_fpr(&format!("paired_{n}_{tag}"), df, ncp_scale, eq, alpha, true, &|t| {
                let dummy = PairedTResult {
                    method_label: "Paired t test",
                    n_pairs: n,
                    mean_of_differences: t * se,
                    sd_of_differences: 1.0,
                    sem_of_differences: se,
                    ci: (0.0, 0.0),
                    t_statistic: t,
                    df,
                    p_value: 0.5,
                    two_tailed: true,
                    alternative: curvebook_doc::analysis::AlternativeHypothesis::TwoSided,
                    pairing_r: None,
                    pairing_p: None,
                    cohens_dz: t * se,
                    hedges_gz: None,
                    hedges_gz_ci: None,
                    geometric_mean_ratio: None,
                    geometric_mean_ratio_ci: None,
                };
                tost_from_paired_result(&dummy, eq, c).unwrap()
            });
        }

        // 3. One-sample TOST (n = 40 -> non-empty rejection region across all tested alphas).
        {
            let n = 40_usize;
            let df = (n - 1) as f64;
            let ncp_scale = (n as f64).sqrt();
            let se = 1.0 / ncp_scale;
            check_boundary_fpr(&format!("one_sample_{n}_{tag}"), df, ncp_scale, eq, alpha, true, &|t| {
                let summary = one_sample_t_test_from_summary(t * se, 1.0, n as f64, 0.0, true, c).unwrap();
                tost_from_one_sample_result(&summary, eq, c).unwrap()
            });
        }
    }
}

#[test]
fn parametric_t_and_tost_ci_pvalue_inversion_duality() {
    use curvebook_doc::{EquivalenceBoundsUnit, EquivalenceSpec};
    use curvebook_stats::column::one_sample_t_test;
    use curvebook_stats::two_group::{
        TostDecision, paired_t_test, tost_one_sample, tost_paired, tost_unpaired_student, tost_welch, unpaired_t_test, welch_t_test,
    };

    let conf_levels = [conf(90.0), conf(95.0), conf(99.0)];

    // Helper: assert exact two-sided p < alpha <=> 0 outside (ci.0, ci.1) away from exact floating boundary.
    let assert_t_duality = |label: &str, p: f64, ci: (f64, f64), alpha: f64| {
        assert!((p - alpha).abs() > 1e-10, "{label}: test case sits on exact boundary p={p} == alpha={alpha}");
        let excludes_zero = ci.0 > 0.0 || ci.1 < 0.0;
        let rejects = p < alpha;
        assert_eq!(rejects, excludes_zero, "{label}: p={p:.12} vs alpha={alpha} disagreed with CI {ci:?}");
    };

    // 1. Unpaired Student t and Welch t across shifts spanning non-significant and significant regimes (both signs).
    let base_a = [10.0, 11.2, 9.8, 10.5, 11.0, 9.5, 10.3, 10.7];
    let base_b = [10.0, 12.1, 8.4, 10.2, 11.8, 8.9, 10.6, 9.4, 11.3, 9.1];
    for &shift in &[-2.5, -0.9, -0.2, 0.2, 0.9, 2.5] {
        let shifted_a: Vec<f64> = base_a.iter().map(|&x| x + shift).collect();
        for &c in &conf_levels {
            let alpha = c.alpha();
            let st = unpaired_t_test(&shifted_a, &base_b, true, c).unwrap();
            assert_t_duality(&format!("student shift={shift} conf={}", c.percent()), st.p_value, st.ci, alpha);

            let wt = welch_t_test(&shifted_a, &base_b, true, c).unwrap();
            assert_t_duality(&format!("welch shift={shift} conf={}", c.percent()), wt.p_value, wt.ci, alpha);
        }
    }

    // 2. Paired t and one-sample t across shifts spanning non-significant and significant regimes.
    let paired_base = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let paired_noise = [0.4, -0.6, 0.2, -0.3, 0.5, -0.4, 0.1, -0.5];
    for &shift in &[-1.2, -0.35, -0.05, 0.05, 0.35, 1.2] {
        let b: Vec<f64> = paired_base.iter().zip(paired_noise.iter()).map(|(&x, &e)| x + shift + e).collect();
        let diffs: Vec<f64> = paired_base.iter().zip(b.iter()).map(|(&x, &y)| x - y).collect();
        for &c in &conf_levels {
            let alpha = c.alpha();
            let pt = paired_t_test(&paired_base, &b, true, c).unwrap();
            assert_t_duality(&format!("paired shift={shift} conf={}", c.percent()), pt.p_value, pt.ci, alpha);

            let os = one_sample_t_test(&diffs, 0.0, true, c).unwrap();
            assert_t_duality(&format!("one_sample shift={shift} conf={}", c.percent()), os.p_value, os.ci, alpha);
        }
    }

    // 3. TOST with its (1 - 2*alpha) interval: p_tost < alpha <=> ci_tost strictly inside raw_bounds.
    //    Holds for both Raw and Standardized bounds across Student, Welch, Paired, and One-sample TOST.
    let assert_tost_duality = |label: &str, res: &curvebook_stats::two_group::TostResult| {
        assert!((res.p_tost - res.alpha).abs() > 1e-10, "{label}: sits on exact boundary p_tost={} == alpha={}", res.p_tost, res.alpha);
        let ci_inside = res.ci_tost.0 > res.raw_bounds.0 && res.ci_tost.1 < res.raw_bounds.1;
        let equivalent = res.p_tost < res.alpha;
        assert_eq!(equivalent, res.decision == TostDecision::Equivalent, "{label}: decision disagrees with p_tost < alpha");
        assert_eq!(
            equivalent, ci_inside,
            "{label}: p_tost={:.12} vs alpha={} disagreed with (1-2a) CI {:?} inside bounds {:?}",
            res.p_tost, res.alpha, res.ci_tost, res.raw_bounds
        );
    };

    for &unit in &[EquivalenceBoundsUnit::Raw, EquivalenceBoundsUnit::Standardized] {
        let eq = EquivalenceSpec { lower: -1.5, upper: 1.5, unit };
        for &shift in &[-1.8, -0.7, 0.0, 0.7, 1.8] {
            let shifted_a: Vec<f64> = base_a.iter().map(|&x| x + shift).collect();
            let paired_b: Vec<f64> = paired_base.iter().zip(paired_noise.iter()).map(|(&x, &e)| x + shift + e).collect();
            let diffs: Vec<f64> = paired_base.iter().zip(paired_b.iter()).map(|(&x, &y)| x - y).collect();
            for &c in &conf_levels {
                assert_tost_duality(
                    &format!("tost_student {unit:?} shift={shift} conf={}", c.percent()),
                    &tost_unpaired_student(&shifted_a, &base_b, eq, c).unwrap(),
                );
                assert_tost_duality(
                    &format!("tost_welch {unit:?} shift={shift} conf={}", c.percent()),
                    &tost_welch(&shifted_a, &base_b, eq, c).unwrap(),
                );
                assert_tost_duality(
                    &format!("tost_paired {unit:?} shift={shift} conf={}", c.percent()),
                    &tost_paired(&paired_base, &paired_b, eq, c).unwrap(),
                );
                assert_tost_duality(
                    &format!("tost_one_sample {unit:?} shift={shift} conf={}", c.percent()),
                    &tost_one_sample(&diffs, 0.0, eq, c).unwrap(),
                );
            }
        }
    }
}

#[test]
fn r26_7_r26_11_kde_oracle_bootstrap_distributions_and_multiple_row_log2fc() {
    use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec, EstimationEffectSize, LognormalRowTestMode};
    use curvebook_math::sum::SummaryMoments;
    use curvebook_stats::bootstrap::{
        BootstrapDensityCurve, bootstrap_two_group_effect_distribution, bootstrap_two_group_paired, bootstrap_two_group_unpaired,
        gaussian_kde_profile_sorted,
    };
    use curvebook_stats::common::quartiles_hinge;

    // 1. Gaussian KDE direct Silverman (1986) oracle & numerical stability.
    let mut raw = [1.0e12 + 1.0, 1.0e12 + 2.5, 1.0e12 + 3.0, 1.0e12 + 4.5, 1.0e12 + 7.0];
    raw.sort_by(f64::total_cmp);
    let curve: BootstrapDensityCurve = gaussian_kde_profile_sorted(&raw, 17, false, None).expect("KDE curve");
    assert_eq!(curve.points.len(), 17);
    let peak_d = curve.points.iter().map(|&(_, d)| d).fold(0.0_f64, f64::max);
    assert_close(peak_d, 1.0, 1e-12, "KDE peak normalized to 1");
    for w in curve.points.windows(2) {
        assert!(w[1].0 > w[0].0, "support must be strictly increasing");
    }
    // Verify interior grid point density matches direct Silverman rule-of-thumb kernel formula.
    let centered: Vec<f64> = raw.iter().map(|&v| v - raw[0]).collect();
    let sd = SummaryMoments::from_slice(&centered).unwrap().sample_sd().unwrap();
    let (q1, _, q3) = quartiles_hinge(&raw).unwrap();
    let spread = sd.min((q3 - q1) / 1.34);
    let h = 0.9 * spread * (raw.len() as f64).powf(-0.2);
    assert_close(curve.bandwidth, h, 1e-12, "KDE bandwidth h");
    let eval_at = |x: f64| -> f64 {
        raw.iter()
            .map(|&obs| {
                let z = (x - obs) / h;
                (-0.5 * z * z).exp()
            })
            .sum::<f64>()
    };
    let max_raw = curve.points.iter().map(|&(x, _)| eval_at(x)).fold(0.0_f64, f64::max);
    for &(x, d) in &curve.points {
        assert_close(d, eval_at(x) / max_raw, 1e-12, "Silverman KDE oracle parity");
    }

    // Large-N fast-path (n = 6,000 > 5,000) matches direct kernel evaluation closely.
    let large: Vec<f64> = (0..6_000).map(|i| (i as f64) * 0.01).collect();
    let fast_curve = gaussian_kde_profile_sorted(&large, 32, false, None).expect("large KDE");
    let sd_l = SummaryMoments::from_slice(&large).unwrap().sample_sd().unwrap();
    let (q1_l, _, q3_l) = quartiles_hinge(&large).unwrap();
    let h_l = 0.9 * sd_l.min((q3_l - q1_l) / 1.34) * (large.len() as f64).powf(-0.2);
    let direct_l = |x: f64| -> f64 { large.iter().map(|&v| (-0.5 * ((x - v) / h_l).powi(2)).exp()).sum::<f64>() };
    let max_l = fast_curve.points.iter().map(|&(x, _)| direct_l(x)).fold(0.0_f64, f64::max);
    assert_close(fast_curve.points[16].1, direct_l(fast_curve.points[16].0) / max_l, 5e-4, "512-bin KDE fast path");

    // Degenerate KDE cases.
    assert!(gaussian_kde_profile_sorted(&[1.0], 16, false, None).is_none());
    assert!(gaussian_kde_profile_sorted(&[2.0, 2.0, 2.0], 16, false, None).is_none());
    assert!(gaussian_kde_profile_sorted(&[1.0, 2.0, f64::NAN], 16, false, None).is_none());
    assert!(gaussian_kde_profile_sorted(&[1.0, 2.0, 3.0], 16, false, Some((5.0, 4.0))).is_none());

    // 2. bootstrap_two_group_effect_distribution parity with R26.5 BCa kernels + ResultSheet reuse.
    let a = [10.0, 11.4, 14.4, 10.7, 13.6, 12.6, 11.2, 10.9];
    let b = [12.2, 15.0, 15.8, 14.5, 16.1, 13.8, 14.9, 15.7];
    let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 2_000, seed: 42 };
    let unpaired_sum = bootstrap_two_group_unpaired(&a, &b, conf(95.0), spec).unwrap();
    for (effect, expected_ci) in [
        (EstimationEffectSize::MeanDifference, unpaired_sum.mean_difference.as_ref().unwrap()),
        (EstimationEffectSize::MedianDifference, unpaired_sum.median_difference.as_ref().unwrap()),
        (EstimationEffectSize::HedgesG, unpaired_sum.hedges_g.as_ref().unwrap()),
        (EstimationEffectSize::CliffsDelta, unpaired_sum.cliffs_delta.as_ref().unwrap().as_ref().unwrap()),
    ] {
        let dist = bootstrap_two_group_effect_distribution(&a, &b, false, effect, conf(95.0), spec).unwrap();
        assert_close(dist.ci.estimate, expected_ci.estimate, 1e-12, "unpaired est parity");
        assert_close(dist.ci.lower, expected_ci.lower, 1e-12, "unpaired lo parity");
        assert_close(dist.ci.upper, expected_ci.upper, 1e-12, "unpaired hi parity");
        assert_eq!(dist.density.as_ref().unwrap().points.len(), 64);
    }
    let paired_sum = bootstrap_two_group_paired(&a, &b, conf(95.0), spec).unwrap();
    let paired_ci = paired_sum.mean_difference.as_ref().unwrap();
    let paired_dist = bootstrap_two_group_effect_distribution(&a, &b, true, EstimationEffectSize::MeanDifference, conf(95.0), spec).unwrap();
    assert_close(paired_dist.ci.lower, paired_ci.lower, 1e-12, "paired lo parity");
    assert_close(paired_dist.ci.upper, paired_ci.upper, 1e-12, "paired hi parity");

    let tg_sheet = col_sheet("bs-res", &[("Control", &a), ("Treated", &b)]);
    let tg_res = run_kind(&tg_sheet, AnalysisKind::TwoGroupComparison(TwoGroupSpec { bootstrap_ci: Some(spec), ..TwoGroupSpec::default() })).unwrap();
    assert_eq!(tg_res.bootstrap_distributions.len(), 4, "TwoGroup unpaired result caches 4 bootstrap curves");

    // 3. MultipleRowTTests lognormal / ratio-paired log2 Fold Change column (index 5).
    let ctrl_gene0 = [4.0, 4.0, 4.0];
    let trt_gene0 = [16.0, 16.0, 16.0]; // ratio = 4.0 -> log2FC = -2.0 (ln(4) - ln(16) = -ln(4) -> log2(4/16) = -2)
    let ctrl_gene1 = [8.0, 8.0, 8.0];
    let trt_gene1 = [2.0, 2.0, 2.0]; // ratio = 4.0 -> log2FC = +2.0
    let mut mr_grp = curvebook_doc::GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    mr_grp.data_sets[0].title = String::from("Ctrl");
    mr_grp.data_sets[1].title = String::from("Treated");
    mr_grp.row_titles = vec![String::from("Down4x"), String::from("Up4x")];
    for rep in 0..3 {
        mr_grp.data_sets[0].cells[0][rep] = Cell::number(ctrl_gene0[rep] + ((rep as f64) - 1.0) * 0.05);
        mr_grp.data_sets[1].cells[0][rep] = Cell::number(trt_gene0[rep] + ((rep as f64) - 1.0) * 0.05);
        mr_grp.data_sets[0].cells[1][rep] = Cell::number(ctrl_gene1[rep] + ((rep as f64) - 1.0) * 0.05);
        mr_grp.data_sets[1].cells[1][rep] = Cell::number(trt_gene1[rep] + ((rep as f64) - 1.0) * 0.05);
    }
    let mr_sheet = DataSheet::new(SheetId::new("mr-lognorm"), "Gene Screen", TableArchetype::Grouped(mr_grp)).unwrap();
    for mode in [LognormalRowTestMode::Lognormal, LognormalRowTestMode::RatioPaired] {
        let mr_res =
            run_kind(&mr_sheet, AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { lognormal_mode: mode, ..MultipleRowTestsSpec::default() }))
                .unwrap();
        let tab = tab_by_id(&mr_res, "multiple-row-comparisons");
        assert_eq!(tab.column_headers.get(5).map(String::as_str), Some("log2 Fold Change"));
        let log2_r0 = cell_num(&tab.rows[0][5]);
        let log2_r1 = cell_num(&tab.rows[1][5]);
        assert_close(log2_r0, -2.0, 0.02, "row 0 log2FC (~ -2)");
        assert_close(log2_r1, 2.0, 0.02, "row 1 log2FC (~ +2)");
        assert_close(mr_res.pairwise_comparisons[0].estimate_diff.unwrap(), log2_r0, 1e-12, "pairwise estimate_diff == log2FC");
    }
}

#[test]
fn cb051_two_group_descriptor_exposes_alternative_key_and_effective_helper() {
    use curvebook_doc::analysis::{AlternativeHypothesis, AnalysisKindId};

    let desc = AnalysisKindId::TwoGroupComparison.descriptor();
    assert!(desc.canonical_param_keys.contains(&"alternative"), "TwoGroupComparison must accept 'alternative' parameter key");

    let legacy_one = TwoGroupSpec { two_tailed: false, alternative: None, ..Default::default() };
    assert_eq!(legacy_one.effective_alternative(), AlternativeHypothesis::Greater);
    assert_eq!(legacy_one.effective_brunner_munzel_alternative(), AlternativeHypothesis::Greater);

    let legacy_two = TwoGroupSpec { two_tailed: true, alternative: None, ..Default::default() };
    assert_eq!(legacy_two.effective_alternative(), AlternativeHypothesis::TwoSided);

    let explicit_less = TwoGroupSpec { two_tailed: true, alternative: Some(AlternativeHypothesis::Less), ..Default::default() };
    assert_eq!(explicit_less.effective_alternative(), AlternativeHypothesis::Less);
    assert_eq!(explicit_less.effective_brunner_munzel_alternative(), AlternativeHypothesis::Less);

    let explicit_two = TwoGroupSpec { two_tailed: false, alternative: Some(AlternativeHypothesis::TwoSided), ..Default::default() };
    assert_eq!(explicit_two.effective_alternative(), AlternativeHypothesis::TwoSided);
}

#[test]
fn cb057_parametric_t_tests_directional_alternatives_prevent_tail_snooping() {
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_stats::column::one_sample_t_test_with_alternative;
    use curvebook_stats::two_group::{
        lognormal_unpaired_t_test_with_alternative, one_sample_t_test_from_summary_with_alternative, paired_t_test_with_alternative,
        ratio_paired_t_test_with_alternative, unpaired_t_test_from_summary_with_alternative, unpaired_t_test_with_alternative,
        welch_t_test_from_summary_with_alternative, welch_t_test_with_alternative,
    };

    // 1. One-sample t-test (raw & summary): x < 0 vs sign-reversed -x > 0.
    let x_neg = [-4.2, -3.5, -2.8, -3.9, -3.1, -4.0];
    let x_pos: Vec<f64> = x_neg.iter().map(|v| -v).collect();
    let c95 = conf(95.0);

    let o1_two = one_sample_t_test_with_alternative(&x_neg, 0.0, AlternativeHypothesis::TwoSided, c95).unwrap();
    let o1_gr = one_sample_t_test_with_alternative(&x_neg, 0.0, AlternativeHypothesis::Greater, c95).unwrap();
    let o1_le = one_sample_t_test_with_alternative(&x_neg, 0.0, AlternativeHypothesis::Less, c95).unwrap();
    let o1_leg = one_sample_t_test(&x_neg, 0.0, false, c95).unwrap();
    let o1_flip_gr = one_sample_t_test_with_alternative(&x_pos, 0.0, AlternativeHypothesis::Greater, c95).unwrap();
    let o1_flip_le = one_sample_t_test_with_alternative(&x_pos, 0.0, AlternativeHypothesis::Less, c95).unwrap();

    assert!(o1_neg_check(&o1_gr, &o1_le, &o1_two, &o1_leg));
    assert_close(o1_gr.p_value, o1_flip_le.p_value, 1e-13, "1-sample sign flip swaps Greater <-> Less");
    assert_close(o1_le.p_value, o1_flip_gr.p_value, 1e-13, "1-sample sign flip swaps Less <-> Greater");

    fn o1_neg_check(
        gr: &curvebook_stats::column::OneSampleTResult,
        le: &curvebook_stats::column::OneSampleTResult,
        two: &curvebook_stats::column::OneSampleTResult,
        legacy: &curvebook_stats::column::OneSampleTResult,
    ) -> bool {
        gr.t_statistic < 0.0
            && le.p_value < 0.05
            && gr.p_value > 0.95
            && (gr.p_value + le.p_value - 1.0).abs() < 1e-13
            && (two.p_value - 2.0 * le.p_value).abs() < 1e-13
            && (legacy.p_value - gr.p_value).abs() < 1e-15
            && legacy.alternative == AlternativeHypothesis::Greater
    }

    let s1_two = one_sample_t_test_from_summary_with_alternative(-3.5, 0.5, 6.0, 0.0, AlternativeHypothesis::TwoSided, c95).unwrap();
    let s1_gr = one_sample_t_test_from_summary_with_alternative(-3.5, 0.5, 6.0, 0.0, AlternativeHypothesis::Greater, c95).unwrap();
    let s1_le = one_sample_t_test_from_summary_with_alternative(-3.5, 0.5, 6.0, 0.0, AlternativeHypothesis::Less, c95).unwrap();
    let s1_leg = one_sample_t_test_from_summary(-3.5, 0.5, 6.0, 0.0, false, c95).unwrap();
    assert!(o1_neg_check(&s1_gr, &s1_le, &s1_two, &s1_leg));

    // 2. Two-group parametric direct APIs: a < b (t < 0), plus swapped (b, a).
    let a = [1.0, 1.4, 1.8, 2.2, 2.6, 3.0];
    let b = [4.0, 4.5, 5.0, 5.5, 6.2, 7.1];

    let u_two = unpaired_t_test_with_alternative(&a, &b, AlternativeHypothesis::TwoSided, c95).unwrap();
    let u_gr = unpaired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95).unwrap();
    let u_le = unpaired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Less, c95).unwrap();
    let u_leg = unpaired_t_test(&a, &b, false, c95).unwrap();
    let u_swap_gr = unpaired_t_test_with_alternative(&b, &a, AlternativeHypothesis::Greater, c95).unwrap();
    assert!(u_gr.t_statistic < 0.0 && u_le.p_value < 0.05 && u_gr.p_value > 0.95);
    assert_close(u_gr.p_value + u_le.p_value, 1.0, 1e-13, "unpaired p_greater + p_less == 1");
    assert_close(u_two.p_value, 2.0 * u_le.p_value, 1e-13, "unpaired two-sided = 2 * min tail");
    assert_close(u_leg.p_value, u_gr.p_value, 1e-15, "unpaired legacy false -> Greater");
    assert_close(u_le.p_value, u_swap_gr.p_value, 1e-13, "unpaired swap flips Less <-> Greater");

    let w_gr = welch_t_test_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95).unwrap();
    let w_le = welch_t_test_with_alternative(&a, &b, AlternativeHypothesis::Less, c95).unwrap();
    let w_leg = welch_t_test(&a, &b, false, c95).unwrap();
    let w_swap_gr = welch_t_test_with_alternative(&b, &a, AlternativeHypothesis::Greater, c95).unwrap();
    assert!(w_gr.t_statistic < 0.0 && w_le.p_value < 0.05 && w_gr.p_value > 0.95);
    assert_close(w_gr.p_value + w_le.p_value, 1.0, 1e-13, "Welch p_greater + p_less == 1");
    assert_close(w_leg.p_value, w_gr.p_value, 1e-15, "Welch legacy false -> Greater");
    assert_close(w_le.p_value, w_swap_gr.p_value, 1e-13, "Welch swap flips Less <-> Greater");

    let su_gr = unpaired_t_test_from_summary_with_alternative((2.0, 0.7, 6.0), (5.3, 1.1, 6.0), AlternativeHypothesis::Greater, c95).unwrap();
    let su_le = unpaired_t_test_from_summary_with_alternative((2.0, 0.7, 6.0), (5.3, 1.1, 6.0), AlternativeHypothesis::Less, c95).unwrap();
    assert_close(su_gr.p_value + su_le.p_value, 1.0, 1e-13, "summary unpaired p_greater + p_less == 1");
    assert!(su_le.p_value < 0.05 && su_gr.p_value > 0.95);

    let sw_gr = welch_t_test_from_summary_with_alternative((2.0, 0.7, 6.0), (5.3, 1.1, 6.0), AlternativeHypothesis::Greater, c95).unwrap();
    let sw_le = welch_t_test_from_summary_with_alternative((2.0, 0.7, 6.0), (5.3, 1.1, 6.0), AlternativeHypothesis::Less, c95).unwrap();
    assert_close(sw_gr.p_value + sw_le.p_value, 1.0, 1e-13, "summary Welch p_greater + p_less == 1");
    assert!(sw_le.p_value < 0.05 && sw_gr.p_value > 0.95);

    let lu_gr = lognormal_unpaired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95).unwrap();
    let lu_le = lognormal_unpaired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Less, c95).unwrap();
    let lu_swap_gr = lognormal_unpaired_t_test_with_alternative(&b, &a, AlternativeHypothesis::Greater, c95).unwrap();
    assert!(lu_gr.t_statistic < 0.0 && lu_le.p_value < 0.05 && lu_gr.p_value > 0.95);
    assert_close(lu_gr.p_value + lu_le.p_value, 1.0, 1e-13, "lognormal unpaired p_greater + p_less == 1");
    assert_close(lu_le.p_value, lu_swap_gr.p_value, 1e-13, "lognormal unpaired swap flips Less <-> Greater");

    let p_gr = paired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95).unwrap();
    let p_le = paired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Less, c95).unwrap();
    let p_leg = paired_t_test(&a, &b, false, c95).unwrap();
    let p_swap_gr = paired_t_test_with_alternative(&b, &a, AlternativeHypothesis::Greater, c95).unwrap();
    assert!(p_gr.t_statistic < 0.0 && p_le.p_value < 0.05 && p_gr.p_value > 0.95);
    assert_close(p_gr.p_value + p_le.p_value, 1.0, 1e-13, "paired p_greater + p_less == 1");
    assert_close(p_leg.p_value, p_gr.p_value, 1e-15, "paired legacy false -> Greater");
    assert_close(p_le.p_value, p_swap_gr.p_value, 1e-13, "paired swap flips Less <-> Greater");

    let rp_gr = ratio_paired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95).unwrap();
    let rp_le = ratio_paired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Less, c95).unwrap();
    let rp_swap_gr = ratio_paired_t_test_with_alternative(&b, &a, AlternativeHypothesis::Greater, c95).unwrap();
    assert!(rp_gr.t_statistic < 0.0 && rp_le.p_value < 0.05 && rp_gr.p_value > 0.95);
    assert_close(rp_gr.p_value + rp_le.p_value, 1.0, 1e-13, "ratio paired p_greater + p_less == 1");
    assert_close(rp_le.p_value, rp_swap_gr.p_value, 1e-13, "ratio paired swap flips Less <-> Greater");

    // 3. ResultSheet dispatch across every parametric one-sample and two-group method:
    //    must expose directional Hypothesis alternative row & footnote and satisfy p_gr + p_le == 1.
    let sheet_1s = col_sheet("cb057-1s", &[("Y", &[1.0, 1.2, 1.5, 1.1, 1.3, 1.4])]);
    for (method, tab_id) in [
        (TwoGroupMethod::OneSampleT { hypothetical: 5.0 }, "one-sample-t"),
        (TwoGroupMethod::OneSampleRatioT { hypothetical: 5.0 }, "one-sample-ratio-t"),
    ] {
        let r_gr = run_kind(
            &sheet_1s,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Greater),
                ..Default::default()
            }),
        )
        .unwrap();
        let r_le = run_kind(
            &sheet_1s,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Less),
                ..Default::default()
            }),
        )
        .unwrap();
        let p_gr = scalar(&r_gr, "PValue");
        let p_le = scalar(&r_le, "PValue");
        assert!(p_le < 0.05 && p_gr > 0.95, "{tab_id}: expected opposite tails gr={p_gr} le={p_le}");
        assert_close(p_gr + p_le, 1.0, 1e-12, &format!("{tab_id} p_gr + p_le == 1"));
        let tab_le = tab_by_id(&r_le, tab_id);
        assert!(matches!(row_cell(tab_le, "Hypothesis alternative", 0), ResultCell::Text(s) if s.contains("Less")));
        assert!(tab_le.footnotes.iter().any(|f| f.contains("pre-specified directional alternative")));
    }

    let sheet_2g = col_sheet("cb057-2g", &[("A", &a), ("B", &b)]);
    for (method, tab_id) in [
        (TwoGroupMethod::UnpairedT, "two-group"),
        (TwoGroupMethod::WelchT, "two-group"),
        (TwoGroupMethod::LognormalUnpairedT, "two-group"),
        (TwoGroupMethod::LognormalWelchT, "two-group"),
        (TwoGroupMethod::PairedT, "paired-t"),
        (TwoGroupMethod::RatioPairedT, "paired-t"),
    ] {
        let r_gr = run_kind(
            &sheet_2g,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Greater),
                ..Default::default()
            }),
        )
        .unwrap();
        let r_le = run_kind(
            &sheet_2g,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Less),
                ..Default::default()
            }),
        )
        .unwrap();
        let p_gr = scalar(&r_gr, "PValue");
        let p_le = scalar(&r_le, "PValue");
        assert!(p_le < 0.05 && p_gr > 0.95, "{method:?}: expected opposite tails gr={p_gr} le={p_le}");
        assert_close(p_gr + p_le, 1.0, 1e-12, &format!("{method:?} p_gr + p_le == 1"));
        let tab_gr = tab_by_id(&r_gr, tab_id);
        assert!(matches!(row_cell(tab_gr, "Hypothesis alternative", 0), ResultCell::Text(s) if s.contains("Greater")));
        assert!(tab_gr.footnotes.iter().any(|f| f.contains("pre-specified directional alternative")));
    }
}

#[test]
fn cb064_rank_tests_explicit_alternative_and_exhaustive_null_rates() {
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_stats::column::one_sample_wilcoxon_with_alternative;
    use curvebook_stats::two_group::{mann_whitney_u_with_alternative, paired_sign_test_with_alternative, wilcoxon_matched_pairs_with_alternative};

    let c95 = conf(95.0);

    // 1. Exhaustive 6/6 splits of 12 distinct values (924 combinations): null rejection rate at
    //    alpha = 0.05 must be <= 0.05 for both Greater and Less (specifically 38/924 ~= 4.11%,
    //    or exact 38? Actually 19/924 = 2.06% for one-sided? Wait: for 6/6, P <= 0.05 means
    //    each tail has <= 46/924 = 4.98%!).
    let vals: Vec<f64> = (1..=12).map(|x| x as f64).collect();
    let mut rej_gr = 0_usize;
    let mut rej_le = 0_usize;
    let mut total_splits = 0_usize;
    let mut comb = [0_usize, 1, 2, 3, 4, 5];
    loop {
        total_splits += 1;
        let mut a = Vec::with_capacity(6);
        let mut b = Vec::with_capacity(6);
        for (i, &v) in vals.iter().enumerate() {
            if comb.contains(&i) {
                a.push(v);
            } else {
                b.push(v);
            }
        }
        let p_gr = mann_whitney_u_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95, MannWhitneyPMethod::Auto).unwrap().p_value;
        let p_le = mann_whitney_u_with_alternative(&a, &b, AlternativeHypothesis::Less, c95, MannWhitneyPMethod::Auto).unwrap().p_value;
        if p_gr <= 0.05 {
            rej_gr += 1;
        }
        if p_le <= 0.05 {
            rej_le += 1;
        }
        // Swapping (b, a) must exchange Greater <-> Less exactly.
        let p_swap_le = mann_whitney_u_with_alternative(&b, &a, AlternativeHypothesis::Less, c95, MannWhitneyPMethod::Auto).unwrap().p_value;
        assert_close(p_gr, p_swap_le, 1e-13, "MW swap flips Greater <-> Less");

        let mut bumped = false;
        for i in (0..6).rev() {
            if comb[i] < 12 - 6 + i {
                comb[i] += 1;
                for j in (i + 1)..6 {
                    comb[j] = comb[j - 1] + 1;
                }
                bumped = true;
                break;
            }
        }
        if !bumped {
            break;
        }
    }
    assert_eq!(total_splits, 924);
    assert_eq!(rej_gr, 43, "6/6 one-sided Greater null rejections at alpha=0.05 (43/924 = 4.65%)");
    assert_eq!(rej_le, 43, "6/6 one-sided Less null rejections at alpha=0.05 (43/924 = 4.65%)");

    // 2. Exhaustive 1,024 sign assignments of ranks 1..=10 for one-sample Wilcoxon:
    //    both Greater and Less must reject <= 5% (specifically 43/1024 = 4.20%).
    let mut w_rej_gr = 0_usize;
    let mut w_rej_le = 0_usize;
    for mask in 0..1024_usize {
        let sample: Vec<f64> = (0..10)
            .map(|i| {
                let mag = (i + 1) as f64;
                if (mask >> i) & 1 == 1 { mag } else { -mag }
            })
            .collect();
        let r_gr = one_sample_wilcoxon_with_alternative(&sample, 0.0, AlternativeHypothesis::Greater, c95).unwrap();
        let r_le = one_sample_wilcoxon_with_alternative(&sample, 0.0, AlternativeHypothesis::Less, c95).unwrap();
        if r_gr.p_value <= 0.05 {
            w_rej_gr += 1;
        }
        if r_le.p_value <= 0.05 {
            w_rej_le += 1;
        }
    }
    assert!(w_rej_gr <= 51 && w_rej_gr == w_rej_le, "1-sample Wilcoxon null rejections: gr={w_rej_gr}, le={w_rej_le}");

    // 3. Swapping groups / flipping signs exchanges Greater and Less across exact, asymptotic,
    //    tied, paired Wilcoxon (classic & Pratt), and paired sign test.
    let ga = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let gb = [7.0, 8.0, 9.0, 10.0, 11.0, 12.0];
    let mw_gr = mann_whitney_u_with_alternative(&ga, &gb, AlternativeHypothesis::Greater, c95, MannWhitneyPMethod::Auto).unwrap();
    let mw_le = mann_whitney_u_with_alternative(&ga, &gb, AlternativeHypothesis::Less, c95, MannWhitneyPMethod::Auto).unwrap();
    let mw_swap_gr = mann_whitney_u_with_alternative(&gb, &ga, AlternativeHypothesis::Greater, c95, MannWhitneyPMethod::Auto).unwrap();
    assert!(mw_le.p_value < 0.005 && mw_gr.p_value > 0.99);
    assert_close(mw_le.p_value, mw_swap_gr.p_value, 1e-13, "MW exact swap");

    let mw_asym_gr = mann_whitney_u_with_alternative(&ga, &gb, AlternativeHypothesis::Greater, c95, MannWhitneyPMethod::Asymptotic).unwrap();
    let mw_asym_le = mann_whitney_u_with_alternative(&ga, &gb, AlternativeHypothesis::Less, c95, MannWhitneyPMethod::Asymptotic).unwrap();
    let mw_asym_swap = mann_whitney_u_with_alternative(&gb, &ga, AlternativeHypothesis::Greater, c95, MannWhitneyPMethod::Asymptotic).unwrap();
    assert!(mw_asym_le.p_value < 0.005 && mw_asym_gr.p_value > 0.99);
    assert_close(mw_asym_le.p_value, mw_asym_swap.p_value, 1e-13, "MW asymptotic swap");

    // Tied asymmetric groups (na != nb) to test exact_two_group_rank_sum_p direction when na > nb.
    let ta_big = [1.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let tb_small = [8.0, 9.0, 10.0];
    let mw_t_le = mann_whitney_u_with_alternative(&ta_big, &tb_small, AlternativeHypothesis::Less, c95, MannWhitneyPMethod::Auto).unwrap();
    let mw_t_gr = mann_whitney_u_with_alternative(&ta_big, &tb_small, AlternativeHypothesis::Greater, c95, MannWhitneyPMethod::Auto).unwrap();
    let mw_t_swap = mann_whitney_u_with_alternative(&tb_small, &ta_big, AlternativeHypothesis::Greater, c95, MannWhitneyPMethod::Auto).unwrap();
    assert!(mw_t_le.p_value < 0.02 && mw_t_gr.p_value > 0.98);
    assert_close(mw_t_le.p_value, mw_t_swap.p_value, 1e-13, "MW tied na > nb swap");

    // Paired Wilcoxon (exact untied + Pratt with ties/zeros).
    let pa = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let pb = [3.0, 5.0, 7.0, 9.0, 11.0, 13.0, 15.0, 17.0];
    let wp_gr = wilcoxon_matched_pairs_with_alternative(&pa, &pb, AlternativeHypothesis::Greater, c95, false).unwrap();
    let wp_le = wilcoxon_matched_pairs_with_alternative(&pa, &pb, AlternativeHypothesis::Less, c95, false).unwrap();
    let wp_swap = wilcoxon_matched_pairs_with_alternative(&pb, &pa, AlternativeHypothesis::Greater, c95, false).unwrap();
    assert!(wp_le.p_value < 0.01 && wp_gr.p_value > 0.99);
    assert_close(wp_le.p_value, wp_swap.p_value, 1e-13, "Wilcoxon exact swap");

    let pa_z = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let pb_z = [1.0, 5.0, 6.0, 4.0, 9.0, 10.0, 11.0, 13.0];
    let wpr_gr = wilcoxon_matched_pairs_with_alternative(&pa_z, &pb_z, AlternativeHypothesis::Greater, c95, true).unwrap();
    let wpr_le = wilcoxon_matched_pairs_with_alternative(&pa_z, &pb_z, AlternativeHypothesis::Less, c95, true).unwrap();
    let wpr_swap = wilcoxon_matched_pairs_with_alternative(&pb_z, &pa_z, AlternativeHypothesis::Greater, c95, true).unwrap();
    assert!(wpr_le.p_value < 0.03 && wpr_gr.p_value > 0.97);
    assert_close(wpr_le.p_value, wpr_swap.p_value, 1e-13, "Wilcoxon Pratt swap");

    // Paired sign test.
    let ps_gr = paired_sign_test_with_alternative(&pa, &pb, AlternativeHypothesis::Greater, c95).unwrap();
    let ps_le = paired_sign_test_with_alternative(&pa, &pb, AlternativeHypothesis::Less, c95).unwrap();
    let ps_swap = paired_sign_test_with_alternative(&pb, &pa, AlternativeHypothesis::Greater, c95).unwrap();
    assert!(ps_le.p_value < 0.01 && ps_gr.p_value > 0.99);
    assert_close(ps_le.p_value, ps_swap.p_value, 1e-13, "Sign test swap");

    // ResultSheet dispatch for all 4 rank methods.
    let sheet_1s = col_sheet("cb064-1s", &[("Y", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0])]);
    let r1_gr = run_kind(
        &sheet_1s,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::OneSampleWilcoxon { hypothetical: 10.0 },
            two_tailed: false,
            alternative: Some(AlternativeHypothesis::Greater),
            ..Default::default()
        }),
    )
    .unwrap();
    let r1_le = run_kind(
        &sheet_1s,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::OneSampleWilcoxon { hypothetical: 10.0 },
            two_tailed: false,
            alternative: Some(AlternativeHypothesis::Less),
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(scalar(&r1_le, "PValue") < 0.01 && scalar(&r1_gr, "PValue") > 0.99);
    assert!(matches!(row_cell(tab_by_id(&r1_le, "one-sample-w"), "Hypothesis alternative", 0), ResultCell::Text(s) if s.contains("Less")));

    let pa_disjoint = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let pb_disjoint = [10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0];
    let sheet_2g = col_sheet("cb064-2g", &[("A", &pa_disjoint), ("B", &pb_disjoint)]);
    for (method, tab_id, p_key) in [
        (TwoGroupMethod::MannWhitneyU, "mann-whitney", "PValue"),
        (TwoGroupMethod::WilcoxonSignedRank, "wilcoxon-paired", "PValue"),
        (TwoGroupMethod::PairedSignTest, "paired-sign-test", "p_value"),
    ] {
        let r_gr = run_kind(
            &sheet_2g,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Greater),
                ..Default::default()
            }),
        )
        .unwrap();
        let r_le = run_kind(
            &sheet_2g,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Less),
                ..Default::default()
            }),
        )
        .unwrap();
        assert!(scalar(&r_le, p_key) < 0.01 && scalar(&r_gr, p_key) > 0.99, "{method:?} sheet tails");
        assert!(matches!(row_cell(tab_by_id(&r_le, tab_id), "Hypothesis alternative", 0), ResultCell::Text(s) if s.contains("Less")));
    }
}

#[test]
fn cb147_multiple_row_tests_rejects_nonparametric_with_lognormal_mode() {
    use curvebook_doc::{LognormalRowTestMode, MultipleRowTestsSpec};

    let grp = grouped_sheet_fill("cb147-grp", 2, 2, 3, |c, r, s| Some(10.0 + (c as f64) * 5.0 + (r as f64) + (s as f64)));
    for mode in [LognormalRowTestMode::Lognormal, LognormalRowTestMode::RatioPaired] {
        let conflicting = MultipleRowTestsSpec { nonparametric: true, lognormal_mode: mode, ..Default::default() };
        assert!(
            AnalysisSpec::new("cb147-bad", grp.id.clone(), AnalysisKind::MultipleRowTTests(conflicting.clone())).is_err(),
            "AnalysisSpec must reject nonparametric + {mode:?}"
        );
        let mut bypassed =
            AnalysisSpec::new("cb147-bypass", grp.id.clone(), AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())).unwrap();
        bypassed.kind = AnalysisKind::MultipleRowTTests(conflicting);
        assert!(matches!(curvebook_stats::run_analysis(&grp, &bypassed), Err(StatsError::IncompatibleAnalysisSpec { .. })));
    }
}

#[test]
fn cb066_one_sided_t_intervals_match_directional_p_values_across_paths() {
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_stats::column::one_sample_t_test_with_alternative;
    use curvebook_stats::two_group::{
        lognormal_unpaired_t_test_with_alternative, lognormal_welch_t_test_with_alternative, one_sample_ratio_t_test_with_alternative,
        one_sample_t_test_from_summary_with_alternative, paired_t_test_with_alternative, ratio_paired_t_test_with_alternative,
        unpaired_t_test_from_summary_with_alternative, unpaired_t_test_with_alternative, welch_t_test_from_summary_with_alternative,
        welch_t_test_with_alternative,
    };

    let c95 = conf(95.0);
    // Exact CB-066 fixture: A vs B has two-sided P ~ 0.0651, Greater one-sided P = 0.03256 < 0.05.
    let a = [5.15, 6.05, 5.55, 6.45, 5.85, 6.25];
    let b = [5.0, 5.4, 5.2, 5.9, 5.3, 5.6];

    let u_gr = unpaired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95).unwrap();
    assert!(u_gr.p_value < 0.05, "expected P < 0.05, got {}", u_gr.p_value);
    assert!(u_gr.ci.0 > 0.0 && u_gr.ci.1.is_infinite() && u_gr.ci.1.is_sign_positive(), "Greater CI must exclude 0: {:?}", u_gr.ci);

    let u_le = unpaired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Less, c95).unwrap();
    assert!(u_le.p_value > 0.05);
    assert!(u_le.ci.0.is_infinite() && u_le.ci.0.is_sign_negative() && u_le.ci.1 > 0.0, "Less CI must include 0 when P >= alpha: {:?}", u_le.ci);

    // Negative effect: swap (b, a) under Less must reject and exclude 0 from upper bound.
    let u_swap_le = unpaired_t_test_with_alternative(&b, &a, AlternativeHypothesis::Less, c95).unwrap();
    assert!(u_swap_le.p_value < 0.05);
    assert!(u_swap_le.ci.0.is_infinite() && u_swap_le.ci.0.is_sign_negative() && u_swap_le.ci.1 < 0.0);
    assert_close(u_swap_le.ci.1, -u_gr.ci.0, 1e-12, "symmetry of one-sided bounds");

    // Verify CI-excludes-null <=> P < alpha across Welch, Paired, RatioPaired, Lognormal, OneSample, and Summaries.
    let w_gr = welch_t_test_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95).unwrap();
    assert_eq!(w_gr.ci.0 > 0.0, w_gr.p_value < 0.05);
    assert!(w_gr.ci.1.is_infinite());

    let p_gr = paired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95).unwrap();
    assert_eq!(p_gr.ci.0 > 0.0, p_gr.p_value < 0.05);
    assert!(p_gr.ci.1.is_infinite());

    let rp_gr = ratio_paired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95).unwrap();
    assert_eq!(rp_gr.ci.0 > 0.0, rp_gr.p_value < 0.05);
    assert_eq!(rp_gr.geometric_mean_ratio_ci.unwrap().0 > 1.0, rp_gr.p_value < 0.05);
    assert!(rp_gr.geometric_mean_ratio_ci.unwrap().1.is_infinite());

    let rp_le = ratio_paired_t_test_with_alternative(&b, &a, AlternativeHypothesis::Less, c95).unwrap();
    let rp_le_ratio_ci = rp_le.geometric_mean_ratio_ci.unwrap();
    assert_close(rp_le_ratio_ci.0, 0.0, 1e-15, "Less lower ratio bound is 0");
    assert_eq!(rp_le_ratio_ci.1 < 1.0, rp_le.p_value < 0.05);

    let lu_gr = lognormal_unpaired_t_test_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95).unwrap();
    assert_eq!(lu_gr.geometric_mean_ratio_ci.unwrap().0 > 1.0, lu_gr.p_value < 0.05);
    let lw_gr = lognormal_welch_t_test_with_alternative(&a, &b, AlternativeHypothesis::Greater, c95).unwrap();
    assert_eq!(lw_gr.geometric_mean_ratio_ci.unwrap().0 > 1.0, lw_gr.p_value < 0.05);

    let os_gr = one_sample_t_test_with_alternative(&a, 5.4, AlternativeHypothesis::Greater, c95).unwrap();
    assert_eq!(os_gr.ci.0 > 0.0, os_gr.p_value < 0.05);
    let osr_gr = one_sample_ratio_t_test_with_alternative(&a, 5.4, AlternativeHypothesis::Greater, c95).unwrap();
    assert_eq!(osr_gr.ratio_ci.0 > 1.0, osr_gr.p_value < 0.05);

    let su_gr = unpaired_t_test_from_summary_with_alternative(
        (5.883_333_333_333_334, 0.457_893_728_573_2, 6.0),
        (5.4, 0.316_227_766_016_838, 6.0),
        AlternativeHypothesis::Greater,
        c95,
    )
    .unwrap();
    assert_eq!(su_gr.ci.0 > 0.0, su_gr.p_value < 0.05);
    let sw_gr = welch_t_test_from_summary_with_alternative(
        (5.883_333_333_333_334, 0.457_893_728_573_2, 6.0),
        (5.4, 0.316_227_766_016_838, 6.0),
        AlternativeHypothesis::Greater,
        c95,
    )
    .unwrap();
    assert_eq!(sw_gr.ci.0 > 0.0, sw_gr.p_value < 0.05);
    let so_gr =
        one_sample_t_test_from_summary_with_alternative(5.883_333_333_333_334, 0.457_893_728_573_2, 6.0, 5.4, AlternativeHypothesis::Greater, c95)
            .unwrap();
    assert_eq!(so_gr.ci.0 > 0.0, so_gr.p_value < 0.05);

    // ResultSheet labels & CiBound::Open verification.
    let sheet = col_sheet("cb066-sheet", &[("A", &a), ("B", &b)]);
    let res = run_kind(
        &sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::UnpairedT,
            two_tailed: false,
            alternative: Some(AlternativeHypothesis::Greater),
            ..Default::default()
        }),
    )
    .unwrap();
    let tab = tab_by_id(&res, "two-group");
    assert!(
        matches!(
            row_cell(tab, "One-sided 95% CI of difference", 0),
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Open } if *lo > 0.0
        ),
        "sheet must display one-sided 95% CI with finite lower > 0 and Open upper"
    );
    assert!(tab.footnotes.iter().any(|f| f.contains("excludes 0 iff P < alpha")));
}

#[test]
fn cb151_ratio_paired_t_preserves_precision_on_extreme_scale_near_one_ratios() {
    use curvebook_stats::two_group::ratio_paired_t_test;

    let base = 2.0_f64.powi(900);
    let eps = [1e-12, 2e-12, 3e-12, 4e-12, 5e-12, 6e-12];
    let a: Vec<f64> = eps.iter().map(|&e| base * (1.0 + e)).collect();
    let b = vec![base; eps.len()];

    let res = ratio_paired_t_test(&a, &b, true, conf(95.0)).unwrap();
    // Exact log-ratio of the represented f64 inputs (not contaminated by rounding `(1 + eps)` in `a`):
    let expected_logs: Vec<f64> = a.iter().zip(b.iter()).map(|(&ai, &bi)| ((ai - bi) / bi).ln_1p()).collect();
    let expected_mean = expected_logs.iter().sum::<f64>() / (expected_logs.len() as f64);
    let naive_mean: f64 = a.iter().zip(b.iter()).map(|(&ai, &bi)| ai.ln() - bi.ln()).sum::<f64>() / (a.len() as f64);
    let rel_err = ((res.mean_of_differences - expected_mean) / expected_mean).abs();
    let naive_rel_err = ((naive_mean - expected_mean) / expected_mean).abs();
    assert!(rel_err < 1e-15, "2^900*(1+eps) log ratio precision collapsed: rel_err={rel_err}, got={}, want={expected_mean}", res.mean_of_differences);
    assert!(naive_rel_err > 1e-3, "expected naive ln(a)-ln(b) to lose >0.1% precision at 2^900, got {naive_rel_err}");
    assert!(res.t_statistic.is_finite() && res.t_statistic > 1.0);

    // Extreme dynamic-range fallback where a / b overflows must also stay finite.
    let extreme_a = [1e250 * 1.1, 1e250 * 1.3, 1e250 * 1.2, 1e250 * 1.4];
    let extreme_b = [1e-250, 1e-250, 1e-250, 1e-250];
    let ext = ratio_paired_t_test(&extreme_a, &extreme_b, true, conf(95.0)).unwrap();
    assert!(ext.mean_of_differences.is_finite() && ext.t_statistic.is_finite() && ext.p_value.is_finite());
}

#[test]
fn cb148_multiple_row_t_tests_distinguishes_skip_reasons_and_warns() {
    use curvebook_doc::{LognormalRowTestMode, MultiplicityMethod};

    let grp = grouped_sheet(
        "cb148-grp",
        SubcolumnMode::RawReplicates(3),
        &["ValidRow", "ZeroRow", "NonposRow", "ShortRow"],
        &[
            ("Ctrl", &[&[10.0, 12.0, 14.0], &[5.0, 5.0, 5.0], &[0.0, 5.0, 6.0], &[3.0]]),
            ("Drug", &[&[20.0, 24.0, 28.0], &[5.0, 5.0, 5.0], &[4.0, 6.0, 8.0], &[8.0, 9.0, 10.0]]),
        ],
    );

    let res = run_kind(
        &grp,
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            assume_equal_sd: true,
            lognormal_mode: LognormalRowTestMode::Lognormal,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, threshold: 0.05, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();

    let sum = tab_by_id(&res, "multiple-row-summary");
    assert!(matches!(row_cell(sum, "Rows tested", 0), ResultCell::Integer(1)));
    assert!(matches!(row_cell(sum, "Rows skipped (nonpositive lognormal value)", 0), ResultCell::Integer(1)));
    assert!(matches!(row_cell(sum, "Rows skipped (zero variance)", 0), ResultCell::Integer(1)));
    assert!(matches!(row_cell(sum, "Rows skipped (insufficient observations)", 0), ResultCell::Integer(1)));
    let excluded_txt = match row_cell(sum, "Excluded rows", 0) {
        ResultCell::Text(s) => s.as_str(),
        other => panic!("expected Text cell for Excluded rows, got {other:?}"),
    };
    assert!(excluded_txt.contains("NonposRow") && excluded_txt.contains("ZeroRow") && excluded_txt.contains("ShortRow"), "got {excluded_txt}");
    let hyp = res.checklist.iter().find(|c| c.assumption == "Multiple row hypothesis testing").expect("checklist item");
    assert_eq!(hyp.status, ChecklistStatus::Warn);
}
