//! Descriptive statistics, column SD/mean CIs, row descriptive stats, normality (Lilliefors,
//! Dallal-Wilkinson), and outlier detection (ROUT, Grubbs, zero-RSDR guards) tests.

use crate::common::{
    assert_close, assert_close as assert_approx, cell_ci_finite, cell_num, col_sheet, grouped_sheet, mv_cells_sheet, presum_col_sheet, row_cell,
    run_kind, run_kind_sel, scalar_ds, scalar_opt, spec_for, tab_by_id, tab_by_kind, xy_rep_sheet, xy_sheet,
};
use crate::prelude::*;
use curvebook_doc::{
    AnalysisKind, Cell, ChecklistStatus, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, GroupedTable, LeveneCenter, LeveneTestSpec,
    MultipleVariablesTable, OutlierSpec, ResultCell, ResultTabKind, SheetId, SubcolumnAggregation, SubcolumnMode, SummarizedPoint, TableArchetype,
    TableKind, TwoGroupMethod, TwoGroupSpec, VariableColumn, VariableRole, XyTable,
};
use curvebook_math::DeterministicRng;
use curvebook_math::dist::{lilliefors_d_from_sorted, lilliefors_p_value, norm_cdf};
use curvebook_math::sum::SummaryMoments;
use curvebook_stats::column::{
    anderson_darling, lilliefors_ks, normality_battery, one_sample_ks_normal, one_sample_ks_normal_at_alpha, one_sample_wilcoxon, rout_outliers,
    run_descriptive_analysis, run_outlier_analysis, shapiro_wilk, summarize_column, summarize_pre_summarized_points,
};
use curvebook_stats::common::{select_kth_pairwise_sum, select_kth_upper_triangle_half_sum};
use curvebook_stats::multiplicity::MultiplicityProcedure;
use curvebook_stats::two_group::{
    levene_variance_test, mann_whitney_u, multiple_row_t_tests, unpaired_t_test, welch_t_test, welch_t_test_from_summary,
};
use curvebook_stats::variance_homogeneity::levene_test_groups;

#[test]
fn audit_67_68_69_93_100_descriptive_normality_outliers_and_empty_guards() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Lognormal unpaired t log-scale labels (#67).
    let ln_sh = col_sheet("ln", &[("Ctrl", &[2.0, 4.0, 8.0, 16.0]), ("Trt", &[4.0, 8.0, 16.0, 32.0])]);
    let ln_res =
        run_kind(&ln_sh, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::LognormalUnpairedT, ..Default::default() }))
            .unwrap();
    let ln_tab = tab_by_id(&ln_res, "two-group");
    for label in [
        "Mean of ln(Ctrl)",
        "Mean of ln(Trt)",
        "Difference of ln means (ln A - ln B)",
        "SE of ln difference",
        "95% CI of ln difference",
        "F-test to compare ln variances (F)",
        "F-test P value (ln scale)",
        "Geometric mean ratio (A / B)",
        "95% CI of geometric ratio",
        "Cohen's d_s (pooled SD) (ln scale)",
        "95% CI of Cohen's d_s (pooled SD) (ln scale)",
        "Hedges' g_s (pooled SD) (ln scale)",
        "95% CI of Hedges' g_s (pooled SD) (ln scale)",
        "Glass's Delta (group A SD) (ln scale)",
        "95% CI of Glass's Delta (group A SD) (ln scale)",
        "Glass's Delta standardizing group",
        "R squared (descriptive) (ln scale)",
    ] {
        assert!(ln_tab.row_labels.iter().any(|l| l == label), "missing `{label}`");
    }
    assert_close(cell_num(row_cell(ln_tab, "Geometric mean ratio (A / B)", 0)), 0.5, 1e-12, "geo ratio");
    assert_eq!(row_cell(ln_tab, "Glass's Delta standardizing group", 0), &ResultCell::Text(String::from("ln(Ctrl)")));

    // 2. Custom percentiles Type 6 (aligned with quartiles, R 4.5.2 `quantile(..., type = 6)`) & Glass's Delta zero-SD-A no fallback (#69).
    let vals = [2.0, 4.0, 4.0, 8.0, 16.0, 32.0];
    let direct = summarize_column("X", &vals, 0, conf, Some(90.0)).unwrap();
    assert_eq!((direct.custom_lower_percentile, direct.custom_upper_percentile), (Some((10.0, 2.0)), Some((90.0, 32.0))));
    let vals10 = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0];
    let p_sh = col_sheet("pct", &[("X", &vals10)]);
    let r90 = run_kind(
        &p_sh,
        AnalysisKind::DescriptiveStats(DescriptiveSpec { custom_upper_percentile: Some(90.0), run_normality_battery: false, ..Default::default() }),
    )
    .unwrap();
    assert_close(cell_num(row_cell(tab_by_id(&r90, "desc-summary"), "10% Percentile (Type 6)", 0)), 2.2, 1e-12, "p10");
    assert_close(cell_num(row_cell(tab_by_id(&r90, "desc-summary"), "90% Percentile (Type 6)", 0)), 19.8, 1e-12, "p90");
    let r75 = run_kind(
        &p_sh,
        AnalysisKind::DescriptiveStats(DescriptiveSpec { custom_upper_percentile: Some(75.0), run_normality_battery: false, ..Default::default() }),
    )
    .unwrap();
    let t75 = tab_by_id(&r75, "desc-summary");
    for lbl in ["25% Percentile", "75% Percentile", "25% Percentile (Type 6)", "75% Percentile (Type 6)"] {
        assert!(t75.row_labels.iter().any(|l| l == lbl), "missing `{lbl}`");
    }
    assert_close(
        cell_num(row_cell(t75, "25% Percentile", 0)),
        cell_num(row_cell(t75, "25% Percentile (Type 6)", 0)),
        1e-12,
        "custom 25% matches Q1 Type 6",
    );
    assert_close(
        cell_num(row_cell(t75, "75% Percentile", 0)),
        cell_num(row_cell(t75, "75% Percentile (Type 6)", 0)),
        1e-12,
        "custom 75% matches Q3 Type 6",
    );

    let (z_a, v_b) = ([5.0, 5.0, 5.0], [1.0, 2.0, 3.0]);
    assert_eq!(unpaired_t_test(&z_a, &v_b, true, conf).unwrap().effect_sizes.glass_delta, None);
    assert_eq!(welch_t_test(&z_a, &v_b, true, conf).unwrap().effect_sizes.glass_delta, None);
    assert_close(unpaired_t_test(&v_b, &z_a, true, conf).unwrap().effect_sizes.glass_delta.unwrap(), -3.0, 1e-12, "rev Glass");
    let gl_res = run_kind(&col_sheet("gl", &[("Placebo", &z_a), ("Drug", &v_b)]), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    assert_eq!(row_cell(tab_by_id(&gl_res, "two-group"), "Glass's Delta (group A SD)", 0), &ResultCell::Empty);
    assert_eq!(row_cell(tab_by_id(&gl_res, "two-group"), "95% CI of Glass's Delta (group A SD)", 0), &ResultCell::Empty);
    assert_eq!(row_cell(tab_by_id(&gl_res, "two-group"), "Glass's Delta standardizing group", 0), &ResultCell::Text(String::from("Placebo")));

    // 3. MV persisted columns stable under Calculated column (#93) & row-descriptive Label exclusion (R2-S02-07).
    let mut mv = MultipleVariablesTable::new(3, 6).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[1].title = String::from("Baseline");
    mv.variables[2].title = String::from("Followup");
    for r in 0..6 {
        mv.variables[0].cells[r] = Cell::text(if r < 3 { "Ctrl" } else { "Trt" });
        mv.variables[1].cells[r] = Cell::number(if r < 3 { 10.0 + r as f64 } else { 20.0 + (r - 3) as f64 });
        mv.variables[2].cells[r] = Cell::number(100.0 + (r % 3) as f64);
    }
    mv.variables[0].refresh_inferred_role();
    let k_unp = AnalysisKind::TwoGroupComparison(TwoGroupSpec { mv_group_column: Some(0), mv_response_column: Some(1), ..Default::default() });
    let k_one = AnalysisKind::TwoGroupComparison(TwoGroupSpec {
        method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 },
        mv_response_column: Some(1),
        compute_effect_sizes: false,
        ..Default::default()
    });
    let sh_b = DataSheet::new("mv93", "MV93", TableArchetype::MultipleVariables(mv.clone())).unwrap();
    let (u_b, o_b) = (run_kind(&sh_b, k_unp.clone()).unwrap(), run_kind(&sh_b, k_one.clone()).unwrap());
    let mut delta = VariableColumn::new("Delta", 6).unwrap();
    delta.set_calculated_formula("=[Followup]-[Baseline]");
    delta.cells = vec![Cell::number(90.0), Cell::number(90.0), Cell::number(90.0), Cell::number(80.0), Cell::number(80.0), Cell::number(80.0)].into();
    mv.variables.push(delta);
    let sh_a = DataSheet::new("mv93", "MV93", TableArchetype::MultipleVariables(mv)).unwrap();
    let (u_a, o_a) = (run_kind(&sh_a, k_unp).unwrap(), run_kind(&sh_a, k_one).unwrap());
    assert_close(scalar_ds(&u_a, "t", None), scalar_ds(&u_b, "t", None), 1e-12, "persisted MV t");
    assert_close(cell_num(row_cell(tab_by_id(&o_a, "one-sample-t"), "Sample mean", 0)), 16.0, 1e-12, "persisted MV 1s");
    assert_eq!(tab_by_id(&o_a, "one-sample-t").column_headers, tab_by_id(&o_b, "one-sample-t").column_headers);

    let mv_row = mv_cells_sheet(
        "mv-rdesc",
        &[
            ("SubjectID", Some(VariableRole::Label), &[Cell::number(1001.0), Cell::number(1002.0)]),
            ("SysBP", None, &[Cell::number(120.0), Cell::number(130.0)]),
            ("DiaBP", None, &[Cell::number(80.0), Cell::number(90.0)]),
        ],
    );
    let r_rd = run_kind(&mv_row, AnalysisKind::DescriptiveStats(DescriptiveSpec { run_normality_battery: false, ..Default::default() })).unwrap();
    let t_rd = tab_by_id(&r_rd, "row-descriptive-stats");
    assert_close(cell_num(&t_rd.rows[0][0]), 2.0, 1e-12, "row desc N excludes Label");
    assert_close(cell_num(&t_rd.rows[0][1]), 100.0, 1e-12, "row desc mean");
}
#[test]
fn audit_100_normality_and_xy_tied_x_auc() {
    // 4. Normality: Anderson-Darling monotone past 153.5 (#100), KS alpha, Shapiro-Wilk strict >, XY tied-X AUC (R2-S02-06).
    let mut prev_p = 1.0;
    for n in [30_usize, 100, 300, 1000, 3000] {
        let mut skew = vec![0.0; n - 1];
        skew.push(if n == 1000 { 1.0 } else { 10.0 });
        let ad = anderson_darling(&skew, 0.05).unwrap();
        if n == 1000 {
            assert!(ad.statistic > 153.5);
        }
        assert!(ad.p_value <= prev_p + 1e-15 && ad.p_value < 1e-6 && !ad.passed);
        prev_p = ad.p_value;
    }
    let shifted = [0.2, 0.4, 0.6, 0.8, 1.0, 1.2, 1.4, 1.6, 1.8, 2.0];
    let ks_05 = one_sample_ks_normal(&shifted, 0.0, 1.0).unwrap();
    let ks_001 = one_sample_ks_normal_at_alpha(&shifted, 0.0, 1.0, 0.001).unwrap();
    assert_close(ks_05.p_value, ks_001.p_value, 1e-15, "KS p alpha-invariant");
    assert!(ks_001.passed && !one_sample_ks_normal_at_alpha(&shifted, 0.0, 1.0, 0.50).unwrap().passed);
    assert!(matches!(one_sample_ks_normal_at_alpha(&shifted, 0.0, 1.0, 0.0), Err(StatsError::InvalidParameter { name: "alpha", .. })));
    assert!(matches!(one_sample_ks_normal_at_alpha(&shifted, f64::NAN, 1.0, 0.05), Err(StatsError::InvalidParameter { name: "mean", .. })));
    assert!(!shapiro_wilk(&[1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 5.0], 0.99).unwrap().passed);
    assert!(shapiro_wilk(&[1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 5.0], 1e-12).unwrap().passed);

    let xy_tie = xy_sheet("xy-tie", &[0.0, 1.0, 0.0, 1.0], &[0.0, 40.0, 10.0, 20.0]);
    assert_close(
        scalar_ds(&run_kind(&xy_tie, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap(), "Trapezoidal AUC", Some(0)),
        17.5,
        1e-12,
        "tied-X AUC",
    );
    let mut xy_pre = XyTable::new(SubcolumnMode::MeanSdN, 1, 3).unwrap();
    for (r, &(x, m, n)) in [(0.0, 4.0, 1.0), (0.0, 10.0, 2.0), (2.0, 12.0, 1.0)].iter().enumerate() {
        xy_pre.x_cells[r][0] = Cell::number(x);
        xy_pre.data_sets[0].cells[r] = vec![Cell::number(m), Cell::number(1.0), Cell::number(n)];
    }
    let r_xyp =
        run_kind(&DataSheet::new("xy-pt", "XYPT", TableArchetype::Xy(xy_pre)).unwrap(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))
            .unwrap();
    assert_close(scalar_ds(&r_xyp, "Trapezoidal AUC", Some(0)), 20.0, 1e-12, "MeanSdN tied-X AUC");
}
#[test]
fn audit_r1_s02_10_outliers_zero_rsdr_and_empty_input_guards() {
    let conf = ConfidenceLevel::DEFAULT_95;
    // 5. Outliers: 1-based row & dataset scalar indices (R1-S02-10), ROUT zero-RSDR (R1-S02-11), empty guards (RV-03).
    let mut tab = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 8).unwrap();
    tab.data_sets[0].title = String::from("AllEmpty");
    tab.data_sets[1].title = String::from("TreatA");
    tab.data_sets[2].title = String::from("TreatB");
    tab.data_sets[1].cells[1][0] = Cell::excluded_number(10.0);
    for (r, v) in [(2, 10.1), (3, 10.2), (5, 9.9), (6, 500.0), (7, 10.0)] {
        tab.data_sets[1].cells[r][0] = Cell::number(v);
    }
    for (r, v) in [1.0, 1.1, 0.9, 1.05, 0.95].into_iter().enumerate() {
        tab.data_sets[2].cells[r + 2][0] = Cell::number(v);
    }
    let idx_sh = DataSheet::new("col-idx", "Idx", TableArchetype::Column(tab)).unwrap();
    for out_spec in [OutlierSpec::Rout { fdr_q_percent: 1.0 }, OutlierSpec::Grubbs { alpha: 0.05, iterative: true }] {
        let res = run_kind(&idx_sh, AnalysisKind::OutlierDetection(out_spec)).unwrap();
        assert_eq!(
            (scalar_opt(&res, "OutlierCount", Some(0)), scalar_opt(&res, "OutlierCount", Some(1)), scalar_opt(&res, "OutlierCount", Some(2))),
            (None, Some(1.0), Some(0.0))
        );
        assert_eq!(res.tabs[0].rows[0][0], ResultCell::Text(String::from("TreatA")));
        assert_close(cell_num(&res.tabs[0].rows[0][1]), 7.0, 1e-12, "1-based outlier row");
    }
    let desc_idx = run_kind(
        &idx_sh,
        AnalysisKind::DescriptiveStats(DescriptiveSpec {
            aggregation: SubcolumnAggregation::PooledGrandSample,
            run_normality_battery: false,
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(
        (scalar_opt(&desc_idx, "N", Some(0)), scalar_opt(&desc_idx, "N", Some(1)), scalar_opt(&desc_idx, "N", Some(2))),
        (None, Some(5.0), Some(5.0))
    );
    let sum_sh = presum_col_sheet("sum-idx", SubcolumnMode::MeanSdN, &[("E0", &[]), ("E1", &[]), ("Val", &[&[42.0, 2.0, 6.0]])]);
    let sum_r = run_kind(&sum_sh, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    assert_eq!((scalar_opt(&sum_r, "Mean", Some(0)), scalar_opt(&sum_r, "Mean", Some(2))), (None, Some(42.0)));

    let mut ties = vec![5.0; 8];
    ties.push(100.0);
    let rout = rout_outliers(&ties, 1.0).unwrap();
    assert_eq!((rout.rsdr, rout.outliers.len(), rout.outliers[0].index, rout.outliers[0].threshold_or_p), (0.0, 1, 8, 0.0));
    assert!(rout.outliers[0].score.is_infinite());
    assert!(rout_outliers(&[5.0; 10], 1.0).unwrap().outliers.is_empty());
    let rt_r = run_kind(&col_sheet("rt", &[("X", &ties)]), AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: 1.0 })).unwrap();
    assert_eq!(rt_r.tabs[0].rows[0][3], ResultCell::Text(String::from("∞")));

    assert!(matches!(mann_whitney_u(&[], &[1.0, 2.0, 3.0], true, conf), Err(StatsError::EmptyInput)));
    assert!(matches!(mann_whitney_u(&[1.0, 2.0, 3.0], &[], true, conf), Err(StatsError::EmptyInput)));
    assert!(matches!(levene_variance_test(&[&[], &[1.0, 2.0, 3.0]], true), Err(StatsError::EmptyInput)));
    assert!(matches!(rout_outliers(&[], 1.0), Err(StatsError::EmptyInput)));
    assert!(matches!(one_sample_wilcoxon(&[], 0.0, true, conf), Err(StatsError::EmptyInput)));
}
#[test]
fn descriptive_tab_emits_geometric_harmonic_quadratic_mean_cis() {
    let (pos, non_pos, single) = ([10.0, 12.0, 14.0, 16.0, 18.0], [-2.0, 0.0, 3.0, 5.0, 7.0], [42.0]);
    let direct_pos = summarize_column("Pos", &pos, 0, ConfidenceLevel::DEFAULT_95, None).unwrap();
    let direct_np = summarize_column("NonPos", &non_pos, 0, ConfidenceLevel::DEFAULT_95, None).unwrap();
    let sheet = col_sheet("gen-ci", &[("Pos", &pos), ("NonPos", &non_pos), ("Single", &single)]);
    let res = run_kind(&sheet, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let tab = tab_by_id(&res, "desc-summary");

    for (row_lbl, expected) in [
        ("95% CI of Geometric mean", direct_pos.geometric_mean_ci.unwrap()),
        ("95% CI of Harmonic mean", direct_pos.harmonic_mean_ci.unwrap()),
        ("95% CI of Quadratic mean (RMS)", direct_pos.quadratic_mean_ci.unwrap()),
    ] {
        let (lo, hi) = cell_ci_finite(row_cell(tab, row_lbl, 0));
        assert_close(lo, expected.0, 1e-12, row_lbl);
        assert_close(hi, expected.1, 1e-12, row_lbl);
        assert_eq!(row_cell(tab, row_lbl, 2), &ResultCell::Empty);
    }
    assert_eq!(row_cell(tab, "95% CI of Geometric mean", 1), &ResultCell::Empty);
    assert_eq!(row_cell(tab, "95% CI of Harmonic mean", 1), &ResultCell::Empty);
    let (np_lo, np_hi) = cell_ci_finite(row_cell(tab, "95% CI of Quadratic mean (RMS)", 1));
    let exp_np = direct_np.quadratic_mean_ci.unwrap();
    assert_close(np_lo, exp_np.0, 1e-12, "NonPos RMS CI lo");
    assert_close(np_hi, exp_np.1, 1e-12, "NonPos RMS CI hi");
}
#[test]
fn two_group_assumption_checks_report_findings_without_a_gate() {
    // AUD-05-37 (Brown & Forsythe 1974): Lognormal & Levene(median) variance checklist flags.
    let tight: Vec<f64> = [-0.02, -0.01, 0.0, 0.01, 0.02, -0.015, 0.015, 0.005].into_iter().map(f64::exp).collect();
    let wide: Vec<f64> = [-2.5, -1.8, -1.0, -0.3, 0.3, 1.0, 1.8, 2.5].into_iter().map(f64::exp).collect();
    let variance_check = |sh: &DataSheet, method: TwoGroupMethod| {
        run_kind(sh, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() }))
            .unwrap()
            .checklist
            .into_iter()
            .find(|c| c.assumption == "Variance homogeneity check")
            .unwrap()
    };
    assert_eq!(
        variance_check(&col_sheet("ln-het", &[("Tight", &tight), ("Wide", &wide)]), TwoGroupMethod::LognormalUnpairedT).status,
        ChecklistStatus::Warn
    );
    let mut bimodal = vec![-1.0; 10];
    bimodal.extend(std::iter::repeat_n(1.0, 10));
    let mut heavy = vec![0.0; 18];
    heavy.extend([-10.0_f64.sqrt(), 10.0_f64.sqrt()]);
    let lev_sh = col_sheet("lev-f", &[("Bimodal", &bimodal), ("HeavyTail", &heavy)]);
    let student_check = variance_check(&lev_sh, TwoGroupMethod::UnpairedT);
    assert_eq!(student_check.status, ChecklistStatus::Warn);
    assert!(student_check.explanation.contains("rely on equal variances"));
    assert!(student_check.remediation.is_none());
    assert_eq!(variance_check(&lev_sh, TwoGroupMethod::WelchT).status, ChecklistStatus::Info);

    let a = [1.0, 3.0, 4.0, 5.0, 7.0];
    let b = [2.0, 4.0, 5.0, 6.0, 8.0];
    let equal_spread = col_sheet("equal-spread", &[("A", &a), ("B", &b)]);
    let result = run_kind(&equal_spread, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    for assumption in ["Variance homogeneity check", "Normality of group values"] {
        let diagnostic = result.checklist.iter().find(|item| item.assumption == assumption).unwrap();
        assert_eq!(diagnostic.status, ChecklistStatus::Info);
        assert!(diagnostic.explanation.starts_with("No violation detected"));
    }
}

#[test]
fn audit_aud05_descriptive_checklist_kth_selection_welch_scale_and_zero_cis() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // AUD-05-36: Descriptive analysis rejects non-finite hypothetical_value at stats-crate boundary.
    let d_sh = col_sheet("d-mu0", &[("A", &[1.0, 2.0, 3.0, 4.0, 5.0])]);
    let d_sp = spec_for("r-mu0", "d-mu0", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()));
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let bad_desc = DescriptiveSpec { hypothetical_value: Some(bad), ..Default::default() };
        assert!(matches!(run_descriptive_analysis(&d_sh, &d_sp, &bad_desc), Err(StatsError::InvalidParameter { name: "hypothetical_value", .. })));
    }

    // AUD-05-44 (Johnson & Mizoguchi 1978): Monotone kth-selection validates ascending order & matches brute force.
    let asc: Vec<f64> = (1..=25).map(f64::from).collect();
    let desc: Vec<f64> = (1..=25).rev().map(f64::from).collect();
    assert!(matches!(select_kth_pairwise_sum(&desc, &asc, 300), Err(StatsError::InvalidParameter { name: "sorted_xs", .. })));
    assert!(matches!(select_kth_pairwise_sum(&asc, &desc, 300), Err(StatsError::InvalidParameter { name: "sorted_ys", .. })));
    assert!(matches!(select_kth_upper_triangle_half_sum(&desc, 150), Err(StatsError::InvalidParameter { name: "sorted_x", .. })));
    let mut b_sum: Vec<f64> = asc.iter().flat_map(|&x| asc.iter().map(move |&y| x + y)).collect();
    b_sum.sort_by(f64::total_cmp);
    assert_close(select_kth_pairwise_sum(&asc, &asc, 312).unwrap(), b_sum[312], 1e-14, "pairwise kth");
    let asc_s = asc.as_slice();
    let mut b_walsh: Vec<f64> = (0..asc_s.len()).flat_map(|i| (i..asc_s.len()).map(move |j| 0.5 * (asc_s[i] + asc_s[j]))).collect();
    b_walsh.sort_by(f64::total_cmp);
    assert_close(select_kth_upper_triangle_half_sum(&asc, 162).unwrap(), b_walsh[162], 1e-14, "upper-tri kth");

    // AUD-05-46 (Welch 1947; Satterthwaite 1946): Extreme-scale Welch df & multiple_row_t_tests threshold check.
    let base_w = welch_t_test(&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0], true, conf).unwrap();
    for sc in [1e100_f64, 1e-100] {
        let a: Vec<f64> = [1.0, 2.0, 3.0].iter().map(|&v| v * sc).collect();
        let b: Vec<f64> = [4.0, 5.0, 6.0].iter().map(|&v| v * sc).collect();
        let out = welch_t_test(&a, &b, true, conf).unwrap();
        assert_close(out.df, base_w.df, 1e-12, "welch raw df");
        assert_close(out.t_statistic, base_w.t_statistic, 1e-12, "welch raw t");
        assert_close(out.p_value, base_w.p_value, 1e-12, "welch raw p");
    }
    let base_ws = welch_t_test_from_summary((1.0, 1.0, 10.0), (2.0, 2.0, 15.0), true, conf).unwrap();
    for sc in [1e100_f64, 1e-100, 1e200, 1e-200] {
        let out = welch_t_test_from_summary((sc, sc, 10.0), (2.0 * sc, 2.0 * sc, 15.0), true, conf).unwrap();
        assert_close(out.df, base_ws.df, 1e-12, "welch sum df");
        assert_close(out.t_statistic, base_ws.t_statistic, 1e-12, "welch sum t");
        assert_close(out.p_value, base_ws.p_value, 1e-12, "welch sum p");
    }
    for bad_t in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.05, 1.0, 1.5] {
        assert!(matches!(
            multiple_row_t_tests(&["G1".into()], &[vec![1.0, 2.0, 3.0]], &[vec![4.0, 5.0, 6.0]], true, MultiplicityProcedure::TwoStageBkyFdr, bad_t),
            Err(StatsError::InvalidParameter { name: "threshold", .. })
        ));
    }

    // AUD-05-54: Zero-variance sd_ci/quadratic_mean_ci are None; outlier analysis distinguishes populated vs empty MeanSdN.
    let c_sum = summarize_column("C", &[5.0; 4], 0, conf, None).unwrap();
    assert_eq!((c_sum.sd, c_sum.sd_ci), (Some(0.0), None));
    let z_sum = summarize_column("Z", &[0.0; 4], 0, conf, None).unwrap();
    assert_eq!((z_sum.quadratic_mean, z_sum.quadratic_mean_ci, z_sum.sd_ci), (0.0, None, None));
    let p_sum =
        summarize_pre_summarized_points("P", &[SummarizedPoint { mean: 10.0, sd: 0.0, n: 5.0, ss_within: 0.0, df_within: 4.0 }], conf).unwrap();
    assert_eq!((p_sum.sd, p_sum.sd_ci), (Some(0.0), None));
    let outlier = OutlierSpec::Grubbs { alpha: 0.05, iterative: false };
    let out_k = AnalysisKind::OutlierDetection(outlier);
    let pop_pre = presum_col_sheet("po", SubcolumnMode::MeanSdN, &[("G", &[&[10.0, 1.5, 6.0], &[12.0, 2.0, 6.0]])]);
    assert!(matches!(run_kind(&pop_pre, out_k.clone()), Err(StatsError::RequiresRawReplicates)));
    let emp_pre = DataSheet::new(
        "eo",
        "EO",
        TableArchetype::Column(ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 1, 2).unwrap()),
    )
    .unwrap();
    assert!(matches!(run_kind(&emp_pre, out_k.clone()), Err(StatsError::RequiresRawReplicates)));
    assert!(matches!(run_outlier_analysis(&emp_pre, &spec_for("res-eo", emp_pre.id.as_str(), out_k), outlier), Err(StatsError::EmptyInput)));
}
fn lilliefors_d_stat_direct(sample: &mut [f64]) -> Result<f64, curvebook_math::MathError> {
    sample.sort_by(f64::total_cmp);
    let n = sample.len() as f64;
    let m = SummaryMoments::from_slice(sample)?;
    let sd = m.sample_sd()?;
    let mut d_max = 0.0_f64;
    for (i, &x) in sample.iter().enumerate() {
        let fz = norm_cdf((x - m.mean) / sd);
        d_max = d_max.max(((i + 1) as f64) / n - fz).max(fz - (i as f64) / n);
    }
    Ok(d_max)
}
#[test]
fn r017_lilliefors_edge_cases_invariance_and_math_primitive_parity() {
    // Insufficient sample size (< 5) and zero variance / non-finite errors
    assert!(matches!(lilliefors_ks(&[], 0.05), Err(StatsError::EmptyInput)));
    assert!(matches!(lilliefors_ks(&[1.0, 2.0, 3.0, 4.0], 0.05), Err(StatsError::InsufficientSampleSize { required: 5, actual: 4, .. })));
    assert!(matches!(lilliefors_ks(&[7.5; 10], 0.05), Err(StatsError::ZeroVariance { .. })));
    assert!(lilliefors_ks(&[1.0, 2.0, f64::NAN, 4.0, 5.0], 0.05).is_err());
    assert!(lilliefors_ks(&[1.0, 2.0, f64::INFINITY, 4.0, 5.0], 0.05).is_err());

    // Exact agreement with curvebook_math::dist::lilliefors_* + affine invariance
    let mut rng = DeterministicRng::from_seed(0x0170_C0DE_0000_0001);
    for &n in &[5_usize, 12, 50, 150, 500] {
        let raw: Vec<f64> = (0..n).map(|_| rng.standard_normal()).collect();
        let res = lilliefors_ks(&raw, 0.05).unwrap();
        let mut sorted = raw.clone();
        sorted.sort_by(f64::total_cmp);
        let d_math = lilliefors_d_from_sorted(&sorted).unwrap();
        let p_math = lilliefors_p_value(d_math, n).unwrap();
        assert!((res.statistic - d_math).abs() < 1e-15, "n={n}: stat mismatch {} vs {}", res.statistic, d_math);
        assert!((res.p_value - p_math).abs() < 1e-15, "n={n}: p mismatch {} vs {}", res.p_value, p_math);
        assert_eq!(res.passed, res.p_value > 0.05);

        let transformed: Vec<f64> = raw.iter().map(|&x| 100.0 + 3.5 * x).collect();
        let res_aff = lilliefors_ks(&transformed, 0.05).unwrap();
        assert!((res_aff.statistic - res.statistic).abs() < 1e-12, "affine invariance D at n={n}");
        assert!((res_aff.p_value - res.p_value).abs() < 1e-11, "affine invariance p at n={n}");

        let stiff: Vec<f64> = raw.iter().map(|&x| 1.25e5 + 3.5e-3 * x).collect();
        let res_stiff = lilliefors_ks(&stiff, 0.05).unwrap();
        assert!((res_stiff.statistic - res.statistic).abs() < 1e-7, "stiff affine D at n={n}");
        assert!((res_stiff.p_value - res.p_value).abs() < 1e-6, "stiff affine p at n={n}");
    }
}
#[test]
fn r017_lilliefors_dallal_wilkinson_1986_and_lilliefors_1967_table1_oracles() {
    let oracles = load_oracle("descriptive_and_outliers.json", include_str!("../oracles/descriptive_and_outliers.json"));
    let dw_case = oracles.case("lilliefors_dw_1986_table1_alpha05").unwrap();
    let dw_ns = dw_case.input_usize_vec(&oracles.file, "n").unwrap();
    let dw_ds = dw_case.input_f64_vec(&oracles.file, "d_crit").unwrap();
    let dw_ps: Vec<f64> = dw_ns.iter().zip(&dw_ds).map(|(&n, &d_crit)| lilliefors_p_value(d_crit, n).unwrap()).collect();
    oracles.assert_single("lilliefors_dw_1986_table1_alpha05", dw_ps);

    let l67_case = oracles.case("lilliefors_1967_table1").unwrap();
    let l67_ns = l67_case.input_usize_vec(&oracles.file, "n").unwrap();
    let l67_ds = l67_case.input_f64_vec(&oracles.file, "d_crit").unwrap();
    let l67_names = ["n5_a10", "n5_a01", "n10_a10", "n10_a01", "n20_a10", "n20_a01", "n30_a10", "n30_a01"];
    for ((&n, &d_crit), name) in l67_ns.iter().zip(&l67_ds).zip(l67_names) {
        let p = lilliefors_p_value(d_crit, n).unwrap();
        oracles.assert_assertion("lilliefors_1967_table1", name, p);
    }

    // Dallal & Wilkinson (1986) eq. (1) analytic formula check inside its valid region (5 <= n <= 100, p <= 0.10).
    for (&n, &d_crit) in dw_ns.iter().zip(&dw_ds) {
        let nf = n as f64;
        let s = (nf + 2.78019).sqrt();
        let p_dw = (-7.01256 * d_crit * d_crit * (nf + 2.78019) + 2.99587 * d_crit * s - 0.122_119 + 0.974_598 / nf.sqrt() + 1.67997 / nf).exp();
        let p_clean = lilliefors_p_value(d_crit, n).unwrap();
        assert!((p_clean - p_dw).abs() < 0.005, "n={n}: clean={p_clean} vs D&W eq(1)={p_dw}");
    }

    // Stephens (1974) / D'Agostino & Stephens (1986) Table 4.2 asymptotic Case 3 critical points
    // T* = D * (sqrt(n) - 0.01 + 0.85 / sqrt(n)) across large n > 100.
    // Note: Stephens's 1974 table (0.775, 0.819, 0.895, 0.955, 1.035) reflects n~50..100 fits
    // while true n -> inf asymptotic D*sqrt(n) is ~0.008-0.015 higher (e.g. 0.783 vs 0.775 at p=0.15).
    for &n in &[100_usize, 250, 1000, 5000] {
        let nf = n as f64;
        let stephens_scale = nf.sqrt() - 0.01 + 0.85 / nf.sqrt();
        for &(t_star, alpha, tol) in &[(0.775, 0.15, 0.015), (0.819, 0.10, 0.015), (0.895, 0.05, 0.008), (1.035, 0.01, 0.003)] {
            let d = t_star / stephens_scale;
            let p = lilliefors_p_value(d, n).unwrap();
            assert!((p - alpha).abs() <= tol, "Stephens Case 3 n={n} T*={t_star} alpha={alpha}: got p={p}");
        }
    }
}
#[test]
fn r017_lilliefors_independent_seeded_mc_calibration_including_large_n() {
    // Independent validation seed (distinct from table training seed 0x4C49_4C4C_4945_464F).
    // Includes n = 150 and n = 500 to verify absence of the old ad-hoc n > 100 bias.
    let mut rng = DeterministicRng::from_seed(0xA117_0107_CEAD_BEEF);
    let trials = 25_000_usize;

    for &n in &[5_usize, 11, 25, 75, 150, 500] {
        let mut buf = vec![0.0_f64; n];
        let mut rej_20 = 0_usize;
        let mut rej_10 = 0_usize;
        let mut rej_05 = 0_usize;
        let mut rej_01 = 0_usize;
        for _ in 0..trials {
            for slot in &mut buf {
                *slot = rng.standard_normal();
            }
            let d = lilliefors_d_stat_direct(&mut buf).unwrap();
            let p = lilliefors_p_value(d, n).unwrap();
            if p < 0.20 {
                rej_20 += 1;
            }
            if p < 0.10 {
                rej_10 += 1;
            }
            if p < 0.05 {
                rej_05 += 1;
            }
            if p < 0.01 {
                rej_01 += 1;
            }
        }
        let tf = trials as f64;
        for &(count, alpha, tol) in &[(rej_20, 0.20, 0.012), (rej_10, 0.10, 0.009), (rej_05, 0.05, 0.007), (rej_01, 0.01, 0.0035)] {
            let rate = (count as f64) / tf;
            assert!((rate - alpha).abs() <= tol, "MC null calibration failed at n={n}, alpha={alpha}: observed rate={rate:.5}");
        }
    }

    // Power / discrimination check for n > 100 on skewed lognormal & heavy-tailed Laplace vs normal
    let mut norm_x = vec![0.0_f64; 250];
    let mut exp_x = vec![0.0_f64; 250];
    for i in 0..250 {
        norm_x[i] = rng.standard_normal();
        let u = rng.next_open_f64();
        exp_x[i] = -u.ln();
    }
    let ks_norm = lilliefors_ks(&norm_x, 0.05).unwrap();
    let ks_exp = lilliefors_ks(&exp_x, 0.05).unwrap();
    assert!(ks_norm.p_value > 0.05 && ks_norm.passed, "normal n=250 passed: p={}", ks_norm.p_value);
    assert!(ks_exp.p_value < 1e-6 && !ks_exp.passed, "exponential n=250 rejected: p={}", ks_exp.p_value);

    // Full normality_battery keeps lognormal KS passing on exponential-of-normal data
    let lognorm_x: Vec<f64> = norm_x.iter().map(|&z| z.exp()).collect();
    let bat = normality_battery(&lognorm_x, 0.05).unwrap();
    assert!(!bat.kolmogorov_smirnov.as_ref().unwrap().passed);
    assert!(bat.lognormal_kolmogorov_smirnov.as_ref().unwrap().passed);
}
#[test]
fn pillar2_column_sd_confidence_interval() {
    let oracles = load_oracle("descriptive_and_outliers.json", include_str!("../oracles/descriptive_and_outliers.json"));
    let vals = oracles.case("column_sd_ci_qchisq_df4").unwrap().input_f64_vec(&oracles.file, "values").unwrap();
    let s = summarize_column("Sample", &vals, 0, ConfidenceLevel::DEFAULT_95, None).unwrap();
    let (lo, hi) = s.sd_ci.unwrap();
    oracles.assert_case("column_sd_ci_qchisq_df4", &[("sd_ci_lo", lo.into()), ("sd_ci_hi", hi.into())]);
    assert!(summarize_column("One", &[42.0], 0, ConfidenceLevel::DEFAULT_95, None).unwrap().sd_ci.is_none());

    let out = run_kind(&col_sheet("col-1", &[("Sample", &vals)]), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let (l, u) = cell_ci_finite(row_cell(tab_by_kind(&out, ResultTabKind::DescriptiveSummary), "CI of SD", 0));
    assert_close(l, lo, 1e-6, "SD CI cell lo");
    assert_close(u, hi, 1e-6, "SD CI cell hi");
}
#[test]
fn wf29_row_descriptive_stats_across_archetypes() {
    let desc_fast = AnalysisKind::DescriptiveStats(DescriptiveSpec { run_normality_battery: false, ..Default::default() });

    // 1. MultipleVariablesTable: categorical ID column + 3 numeric columns + excluded cell.
    let mut mv = MultipleVariablesTable::new(4, 3).unwrap();
    mv.row_titles = vec!["Subj-A".into(), "Subj-B".into(), "Subj-C".into()];
    for (c, t) in ["SubjectID", "Rep1", "Rep2", "Rep3"].into_iter().enumerate() {
        mv.variables[c].title = t.into();
    }
    mv.variables[0].lock_role(VariableRole::Categorical);
    let rows = [
        [Cell::text("S1"), Cell::number(10.0), Cell::number(12.0), Cell::number(14.0)],
        [Cell::text("S2"), Cell::number(20.0), Cell::number(30.0), Cell::excluded_number(999.0)],
        [Cell::text("S3"), Cell::number(5.0), Cell::empty(), Cell::empty()],
    ];
    for (r, cells) in rows.into_iter().enumerate() {
        for (c, cell) in cells.into_iter().enumerate() {
            mv.variables[c].cells[r] = cell;
        }
    }
    let mv_sheet = DataSheet::new(SheetId::new("mv-row"), "MV Row", TableArchetype::MultipleVariables(mv)).unwrap();
    let mv_res = run_kind(&mv_sheet, desc_fast.clone()).unwrap();
    let mv_tab = tab_by_id(&mv_res, "row-descriptive-stats");
    assert_eq!(mv_tab.kind, ResultTabKind::Diagnostics);
    assert_eq!(mv_tab.column_headers, vec!["N", "Mean", "SD", "Min", "Max"]);
    assert_eq!(mv_tab.row_labels, vec!["Subj-A", "Subj-B", "Subj-C"]);
    for (c, (exp, lbl)) in [(3.0, "N"), (12.0, "Mean"), (2.0, "SD"), (10.0, "Min"), (14.0, "Max")].into_iter().enumerate() {
        assert_approx(cell_num(&mv_tab.rows[0][c]), exp, 1e-12, lbl);
    }
    assert_approx(cell_num(&mv_tab.rows[1][0]), 2.0, 1e-12, "Row 1 N (excluded skipped)");
    assert_approx(cell_num(&mv_tab.rows[1][1]), 25.0, 1e-12, "Row 1 Mean");
    assert_approx(cell_num(&mv_tab.rows[1][2]), 50.0_f64.sqrt(), 1e-12, "Row 1 SD");
    assert_approx(cell_num(&mv_tab.rows[2][0]), 1.0, 1e-12, "Row 2 N=1");
    assert_eq!(mv_tab.rows[2][2], ResultCell::Empty);

    // 2. ColumnTable with 3 numeric columns -> emits row-descriptive-stats.
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 2).unwrap();
    col.row_titles = vec!["Mouse 1".into(), "Mouse 2".into()];
    for (c, vals) in [[2.0, 1.0], [4.0, 3.0], [6.0, 5.0]].into_iter().enumerate() {
        col.data_sets[c].cells[0][0] = Cell::number(vals[0]);
        col.data_sets[c].cells[1][0] = Cell::number(vals[1]);
    }
    let col_res = run_kind(&DataSheet::new(SheetId::new("col-row"), "Col Row", TableArchetype::Column(col)).unwrap(), desc_fast.clone()).unwrap();
    let col_tab = tab_by_id(&col_res, "row-descriptive-stats");
    assert_eq!(col_tab.row_labels, vec!["Mouse 1", "Mouse 2"]);
    assert_approx(cell_num(&col_tab.rows[0][1]), 4.0, 1e-12, "Col Row 0 Mean");
    assert_approx(cell_num(&col_tab.rows[1][1]), 3.0, 1e-12, "Col Row 1 Mean");

    // 3. Single active numeric ColumnTable does NOT emit row-descriptive-stats.
    let single_res = run_kind(&col_sheet("col-1", &[("C", &[1.0, 2.0, 3.0])]), desc_fast).unwrap();
    assert!(!single_res.tabs.iter().any(|t| t.id == "row-descriptive-stats"));

    // 4. GroupedTable with 2 datasets x 2 replicates -> emits row-descriptive-stats.
    let grp_sheet = grouped_sheet(
        "grp-row",
        SubcolumnMode::RawReplicates(2),
        &["Day 1", "Day 2"],
        &[("A", &[&[1.0, 3.0], &[10.0]]), ("B", &[&[5.0, 7.0], &[20.0]])],
    );
    let grp_res = run_kind(
        &grp_sheet,
        AnalysisKind::DescriptiveStats(DescriptiveSpec {
            aggregation: SubcolumnAggregation::RowMeans,
            run_normality_battery: false,
            ..Default::default()
        }),
    )
    .unwrap();
    let grp_tab = tab_by_id(&grp_res, "row-descriptive-stats");
    assert_eq!(grp_tab.row_labels, vec!["Day 1", "Day 2"]);
    assert_approx(cell_num(&grp_tab.rows[0][0]), 2.0, 1e-12, "Grouped Day 1 N");
    assert_approx(cell_num(&grp_tab.rows[0][1]), 4.0, 1e-12, "Grouped Day 1 Mean");
    assert_approx(cell_num(&grp_tab.rows[1][1]), 15.0, 1e-12, "Grouped Day 2 Mean");
}

#[test]
fn cb016_bca_median_interval_is_translation_invariant_under_large_offset() {
    use curvebook_stats::bootstrap::{bca_jackknife_acceleration, bootstrap_one_sample_median};

    let base = [0.0, 1.0, 2.0, 4.0, 20.0];
    let offset = 1.0e15;
    let shifted: Vec<f64> = base.iter().map(|&v| v + offset).collect();

    let oracles = load_oracle("descriptive_and_outliers.json", include_str!("../oracles/descriptive_and_outliers.json"));
    // Direct jackknife acceleration is invariant under additive offset and zero on constant inputs.
    let jack_base = oracles.case("bca_jackknife_acceleration_efron_1987").unwrap().input_f64_vec(&oracles.file, "jack").unwrap();
    let jack_shifted: Vec<f64> = jack_base.iter().map(|&v| v + offset).collect();
    let a_base = bca_jackknife_acceleration(&jack_base).unwrap();
    let a_shift = bca_jackknife_acceleration(&jack_shifted).unwrap();
    oracles.assert_single("bca_jackknife_acceleration_efron_1987", a_base);
    assert_approx(a_shift, a_base, 1e-12, "CB-016 shifted jackknife acceleration");
    assert_approx(bca_jackknife_acceleration(&[offset; 5]).unwrap(), 0.0, 1e-15, "constant 1e15 jackknife -> a = 0");

    // Direct bootstrap_one_sample_median BCa interval translates cleanly by +1e15.
    let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 2_000, seed: 2026 };
    let ci_base = bootstrap_one_sample_median(&base, ConfidenceLevel::DEFAULT_95, spec).unwrap();
    let ci_shift = bootstrap_one_sample_median(&shifted, ConfidenceLevel::DEFAULT_95, spec).unwrap();
    assert_approx(ci_shift.acceleration_a.unwrap(), ci_base.acceleration_a.unwrap(), 1e-12, "CB-016 median BCa acceleration");
    assert_approx(ci_shift.lower - offset, ci_base.lower, 1e-9, "CB-016 median BCa lower");
    assert_approx(ci_shift.upper - offset, ci_base.upper, 1e-9, "CB-016 median BCa upper");

    // Descriptive statistics sheet median bootstrap CI path also preserves translation invariance.
    let sh_base = col_sheet("cb016-base", &[("X", &base)]);
    let sh_shift = col_sheet("cb016-shift", &[("X", &shifted)]);
    let desc_kind = AnalysisKind::DescriptiveStats(DescriptiveSpec { bootstrap_ci: Some(spec), ..DescriptiveSpec::default() });
    let rs_base = run_kind(&sh_base, desc_kind.clone()).unwrap();
    let rs_shift = run_kind(&sh_shift, desc_kind).unwrap();
    assert_approx(
        scalar_ds(&rs_shift, "BootstrapMedianLower", Some(0)) - offset,
        scalar_ds(&rs_base, "BootstrapMedianLower", Some(0)),
        1e-9,
        "CB-016 descriptive BootstrapMedianLower",
    );
    assert_approx(
        scalar_ds(&rs_shift, "BootstrapMedianUpper", Some(0)) - offset,
        scalar_ds(&rs_base, "BootstrapMedianUpper", Some(0)),
        1e-9,
        "CB-016 descriptive BootstrapMedianUpper",
    );
}

fn levene_groups<'a>(gs: &'a [&'a [f64]]) -> Vec<(usize, &'a str, &'a [f64])> {
    gs.iter().enumerate().map(|(i, g)| (i, "g", *g)).collect()
}

#[test]
fn levene_slice_api_rejects_degenerate_inputs_with_typed_errors() {
    for center in LeveneCenter::ALL {
        assert!(matches!(
            levene_test_groups(&levene_groups(&[&[1.0, 2.0, 3.0]]), center),
            Err(StatsError::InsufficientSampleSize { context: "Levene test", required: 2, actual: 1 })
        ));
        assert!(matches!(levene_test_groups(&[], center), Err(StatsError::InsufficientSampleSize { actual: 0, .. })));
        assert!(matches!(
            levene_test_groups(&levene_groups(&[&[1.0, 2.0, 3.0], &[4.0]]), center),
            Err(StatsError::InsufficientSampleSize { context: "Levene group", required: 2, actual: 1 })
        ));
        assert!(matches!(levene_test_groups(&levene_groups(&[&[1.0, 2.0, 3.0], &[]]), center), Err(StatsError::EmptyInput)));
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(levene_test_groups(&levene_groups(&[&[1.0, 2.0, 3.0], &[4.0, bad, 6.0]]), center), Err(StatsError::Math(_))));
        }
        for zero_spread in
            [&[&[5.0, 5.0, 5.0][..], &[7.0, 7.0]][..], &[&[1.0, 3.0], &[2.0, 8.0], &[4.0, 4.5]], &[&[0.1, 0.3], &[1e6 + 0.1, 1e6 + 0.3]]]
        {
            assert!(matches!(levene_test_groups(&levene_groups(zero_spread), center), Err(StatsError::ZeroVariance { .. })));
        }
    }
}

#[test]
fn levene_slice_api_matches_legacy_routine_on_regular_data() {
    let a = [23.1, 25.4, 21.8, 24.0, 26.2, 22.7];
    let b = [18.5, 20.1, 17.9, 21.3, 19.2, 18.8, 20.6];
    for (center, use_median) in [(LeveneCenter::Median, true), (LeveneCenter::Mean, false)] {
        let new = levene_test_groups(&levene_groups(&[&a, &b]), center).unwrap();
        let old = levene_variance_test(&[&a, &b], use_median).unwrap();
        assert_eq!((new.test, new.groups.len(), new.groups[1].n), (old, 2, 7));
    }
    let legacy = levene_variance_test(&[&[5.0, 5.0, 5.0], &[7.0, 7.0]], true).unwrap();
    assert_eq!((legacy.f_statistic, legacy.p_value), (0.0, 1.0));
}

#[test]
fn levene_sheet_api_rejects_incompatible_and_invalid_inputs() {
    let kind = AnalysisKind::LeveneTest(LeveneTestSpec::default());
    let het = col_sheet("src", &[("A", &[1.0, 2.0, 4.0]), ("B", &[2.0, 5.0, 9.0, 1.0]), ("C", &[3.0, 3.5, 2.5])]);
    assert!(run_kind_sel(&het, kind.clone(), Vec::new()).is_ok());
    assert!(matches!(run_kind_sel(&het, kind.clone(), vec![1]), Err(StatsError::InsufficientSampleSize { actual: 1, .. })));
    assert!(matches!(run_kind_sel(&het, kind.clone(), vec![0, 7]), Err(StatsError::MissingColumn { index: 7 })));
    assert!(matches!(run_kind_sel(&het, kind.clone(), vec![0, 0]), Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })));

    let grouped = DataSheet::new("src", "src", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap())).unwrap();
    assert!(matches!(run_kind_sel(&grouped, kind.clone(), Vec::new()), Err(StatsError::IncompatibleTable { actual: TableKind::Grouped, .. })));

    let summary_sheet =
        DataSheet::new("src", "src", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::PrecomputedError, 2, 2).unwrap())).unwrap();
    assert!(matches!(run_kind_sel(&summary_sheet, kind, Vec::new()), Err(StatsError::RequiresRawReplicates)));
}

#[test]
fn wf43_xy_trapezoidal_auc_raw_and_presummarized() {
    let desc = AnalysisKind::DescriptiveStats(DescriptiveSpec::default());
    // 1. Unsorted XY table with 2 datasets: ds0 has 2 replicates, ds1 has 1 excluded cell.
    let mut sheet = xy_rep_sheet(
        "xy-auc",
        SubcolumnMode::RawReplicates(2),
        &[2.0, 0.0, 6.0, 4.0],
        &[("DS0", &[&[3.0, 5.0], &[-1.0, 1.0], &[-2.0, 2.0], &[2.0, 6.0]]), ("DS1", &[&[4.0], &[2.0], &[8.0], &[999.0]])],
    );
    if let TableArchetype::Xy(xy) = &mut sheet.archetype {
        xy.data_sets[1].cells[3][0].excluded = true;
    }
    let res = run_kind(&sheet, desc.clone()).unwrap();
    assert_approx(scalar_ds(&res, "Trapezoidal AUC", Some(0)), 16.0, 1e-12, "XY AUC ds0 replicate mean");
    assert_approx(scalar_ds(&res, "Trapezoidal AUC", Some(1)), 30.0, 1e-12, "XY AUC ds1 skipping excluded");

    // 2. Pre-summarized MeanSdN XY table also emits Trapezoidal AUC.
    let pre_sheet =
        xy_rep_sheet("xy-pre", SubcolumnMode::MeanSdN, &[0.0, 2.0, 5.0], &[("Y", &[&[1.0, 0.5, 4.0], &[3.0, 0.5, 4.0], &[9.0, 0.5, 4.0]])]);
    let pre_res = run_kind(&pre_sheet, desc.clone()).unwrap();
    assert_approx(scalar_ds(&pre_res, "Trapezoidal AUC", Some(0)), 22.0, 1e-12, "Pre-summarized XY AUC");

    // 3. Fewer than 2 XY points does NOT emit Trapezoidal AUC.
    let mut xy_one = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    xy_one.x_cells[0][0] = Cell::number(1.0);
    xy_one.data_sets[0].cells[0][0] = Cell::number(5.0);
    let one_sheet = DataSheet::new(SheetId::new("xy-1"), "XY 1pt", TableArchetype::Xy(xy_one)).unwrap();
    assert!(!run_kind(&one_sheet, desc).unwrap().scalars.iter().any(|s| s.key == "Trapezoidal AUC"));
}

#[test]
fn descriptive_moments_finite_guards_grubbs_stringent_alpha_and_levene_checklist_format() {
    use curvebook_stats::column::grubbs_outliers;

    // cv_percent / skewness / excess_kurtosis must never emit Some(+Inf) or Some(NaN) on finite inputs.
    let tiny_mean = [1.0, -1.0, 1e-308, -1e-308, 1e-307];
    let desc_tiny = summarize_column("TinyMean", &tiny_mean, 0, ConfidenceLevel::DEFAULT_95, None).expect("finite summary");
    if let Some(cv) = desc_tiny.cv_percent {
        assert!(cv.is_finite(), "cv_percent must be finite, got {cv}");
    }
    let extreme_cv = [1e307, -1e307 + 1e-300, 1e-308, 0.0];
    let desc_ext = summarize_column("ExtremeCv", &extreme_cv, 0, ConfidenceLevel::DEFAULT_95, None).expect("finite summary");
    assert!(desc_ext.cv_percent.is_none_or(f64::is_finite));
    assert!(desc_ext.skewness.is_none_or(f64::is_finite));
    assert!(desc_ext.excess_kurtosis.is_none_or(f64::is_finite));

    // Grubbs outlier test with n = 3 and stringent alpha <= 1e-155 stays finite and succeeds.
    let g_res = grubbs_outliers(&[0.0, 0.0, 1e6], 1e-160, false).expect("grubbs stringent alpha");
    assert_eq!(g_res.n, 3);

    // Levene and descriptive normality checklists never collapse tiny P-values to 0.0000.
    let lev_sh = col_sheet(
        "lev-tiny-p",
        &[
            ("A", &[1.0, 1.001, 0.999, 1.002, 0.998, 1.001, 0.999, 1.0, 1.001, 0.999]),
            ("B", &[0.0, 100.0, -100.0, 200.0, -200.0, 300.0, -300.0, 400.0, -400.0, 500.0]),
        ],
    );
    let lev_res = run_kind(&lev_sh, AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Mean })).expect("levene sheet");
    let lev_chk = lev_res.checklist.iter().find(|c| c.assumption == "Homogeneity of variances").expect("levene checklist");
    let lev_metric = lev_chk.diagnostic_metric.as_deref().expect("levene metric");
    assert!(!lev_metric.contains("0.0000"), "Levene checklist must not collapse small P to 0.0000: {lev_metric}");
    assert!(lev_metric.contains("< 0.0001"), "Levene checklist should show < 0.0001: {lev_metric}");

    let non_norm_sh = col_sheet("non-norm", &[("Skew", &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 100.0, 10_000.0])]);
    let desc_res =
        run_kind(&non_norm_sh, AnalysisKind::DescriptiveStats(DescriptiveSpec { run_normality_battery: true, ..DescriptiveSpec::default() }))
            .expect("desc sheet");
    let norm_chk = desc_res.checklist.iter().find(|c| c.assumption.starts_with("Normality")).expect("normality checklist");
    let norm_metric = norm_chk.diagnostic_metric.as_deref().expect("normality metric");
    assert!(!norm_metric.contains("0.0000"), "Normality checklist must not collapse small p to 0.0000: {norm_metric}");
    assert!(norm_metric.contains("< 0.0001"), "Normality checklist should show < 0.0001: {norm_metric}");
}

#[test]
fn xy_descriptive_stats_include_x_column_toggle_and_non_xy_invariance() {
    use curvebook_doc::{SequenceProgression, SubcolumnMode, XColumnMode, XyTable};

    // 1. Standard XY table: include_x_column defaults to false (Y-only), true prepends X with exact stats.
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 5).unwrap();
    xy.x_title = String::from("Dose");
    xy.data_sets[0].title = String::from("RespA");
    xy.data_sets[1].title = String::from("RespB");
    let xs = [1.0, 2.0, 3.0, 4.0, 10.0];
    let ya = [10.0, 20.0, 30.0, 40.0, 50.0];
    let yb = [5.0, 6.0, 7.0, 8.0, 9.0];
    for r in 0..5 {
        xy.x_cells[r][0] = Cell::number(xs[r]);
        xy.data_sets[0].cells[r][0] = Cell::number(ya[r]);
        xy.data_sets[1].cells[r][0] = Cell::number(yb[r]);
    }
    xy.x_cells[4][0].excluded = true; // Exclude X=10.0 so active X = [1, 2, 3, 4], mean = 2.5, excluded = 1.
    let ds = DataSheet::new("xy-desc-x", "XY Desc", TableArchetype::Xy(xy)).unwrap();

    let rs_default = run_kind(&ds, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let tab_def = tab_by_id(&rs_default, "desc-summary");
    assert_eq!(tab_def.column_headers, vec!["RespA", "RespB"]);
    assert_eq!(rs_default.observation_accounting.as_ref().unwrap().excluded_cells, 0);

    let rs_with_x = run_kind(&ds, AnalysisKind::DescriptiveStats(DescriptiveSpec { include_x_column: true, ..DescriptiveSpec::default() })).unwrap();
    let tab_x = tab_by_id(&rs_with_x, "desc-summary");
    assert_eq!(tab_x.column_headers, vec!["Dose", "RespA", "RespB"]);
    // oracle: exact analytical mean([1,2,3,4]) = 2.5, mean([10,20,30,40,50]) = 30.0
    let x_mean_sc = rs_with_x.scalars.iter().find(|s| s.key == "Mean" && s.data_set_index.is_none()).expect("X Mean scalar");
    let y0_mean_sc = rs_with_x.scalars.iter().find(|s| s.key == "Mean" && s.data_set_index == Some(0)).expect("Y0 Mean scalar");
    assert!((x_mean_sc.value - 2.5).abs() < 1e-12);
    assert!((y0_mean_sc.value - 30.0).abs() < 1e-12);
    assert_eq!(rs_with_x.observation_accounting.as_ref().unwrap().excluded_cells, 1);

    // 2. XY table with GeneratedSequence X includes generated sequence values when include_x_column is true.
    let mut xy_seq = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 0.0, step: 2.0, progression: SequenceProgression::Arithmetic },
        SubcolumnMode::Single,
        1,
        4,
    )
    .unwrap();
    xy_seq.x_title = String::from("Time");
    for (r, y) in [1.0, 3.0, 5.0, 7.0].into_iter().enumerate() {
        xy_seq.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds_seq = DataSheet::new("xy-seq", "XY Seq", TableArchetype::Xy(xy_seq)).unwrap();
    let rs_seq = run_kind(&ds_seq, AnalysisKind::DescriptiveStats(DescriptiveSpec { include_x_column: true, ..DescriptiveSpec::default() })).unwrap();
    let tab_seq = tab_by_id(&rs_seq, "desc-summary");
    assert_eq!(tab_seq.column_headers, vec!["Time", "A"]);
    // oracle: exact analytical mean([0, 2, 4, 6]) = 3.0
    let seq_x_mean = rs_seq.scalars.iter().find(|s| s.key == "Mean" && s.data_set_index.is_none()).unwrap().value;
    assert!((seq_x_mean - 3.0).abs() < 1e-12);

    // 3. Non-XY table (ColumnTable): include_x_column: true is a no-op identical to false.
    let col_sh = col_sheet("col-desc-x", &[("Ctrl", &[2.0, 4.0, 6.0, 8.0]), ("Trt", &[3.0, 5.0, 7.0, 9.0])]);
    let rs_col_f = run_kind(&col_sh, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let rs_col_t =
        run_kind(&col_sh, AnalysisKind::DescriptiveStats(DescriptiveSpec { include_x_column: true, ..DescriptiveSpec::default() })).unwrap();
    assert_eq!(tab_by_id(&rs_col_f, "desc-summary").column_headers, tab_by_id(&rs_col_t, "desc-summary").column_headers);
    assert_eq!(rs_col_f.scalars, rs_col_t.scalars);
}

#[test]
fn descriptive_default_omits_normality_while_standalone_normality_leads_with_qq_shapiro_and_small_n_note() {
    use curvebook_doc::ChecklistStatus;

    let sh_large = col_sheet(
        "col-norm-large",
        &[("Ctrl", &[1.2, 1.8, 2.5, 3.9, 6.2, 10.5, 18.0, 31.0, 40.0]), ("Drug", &[2.1, 3.0, 4.4, 6.8, 10.2, 16.5, 25.0, 42.0, 55.0])],
    );

    // 1. Default DescriptiveStats does not run the normality battery or emit Q-Q tabs.
    let desc_res = run_kind(&sh_large, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    assert!(desc_res.tabs.iter().any(|t| t.id == "desc-summary"));
    assert!(desc_res.tabs.iter().all(|t| t.id != "normality" && t.id != "normal-qq" && t.id != "lognormal-qq"));
    assert!(desc_res.scalars.iter().all(|s| s.key != "ShapiroWilkW" && s.key != "DAgostinoPearsonK2"));

    // 2. Standalone stats.normality leads cleanly with Normal Q-Q tab + Shapiro-Wilk as primary rows.
    let norm_spec = DescriptiveSpec { run_normality_battery: true, normality_only: true, emit_qq_tabs: true, ..DescriptiveSpec::default() };
    let norm_large = run_kind(&sh_large, AnalysisKind::DescriptiveStats(norm_spec.clone())).unwrap();
    assert_eq!(norm_large.tabs[0].id, "normal-qq", "standalone normality must lead with Q-Q output");
    assert_eq!(norm_large.tabs[1].id, "normality", "normality tests tab must follow Q-Q output");
    let norm_tab = &norm_large.tabs[1];
    assert_eq!(norm_tab.row_labels[0], "Shapiro-Wilk W", "Shapiro-Wilk W must be the headline primary test");
    assert_eq!(norm_tab.row_labels[1], "Shapiro-Wilk P");
    for secondary in ["Anderson-Darling A2*", "D'Agostino-Pearson K2", "Kolmogorov-Smirnov D"] {
        assert!(norm_tab.row_labels.iter().any(|l| l == secondary), "secondary test `{secondary}` must remain accessible");
    }
    assert!(
        norm_large.checklist.iter().all(|c| c.assumption != "Normality test power (n < 8)"),
        "n >= 8 groups must not trigger the n < 8 low-power note"
    );

    // 3. Groups with n < 8 (including n = 5 and n = 2) run without blocking and emit SP7.3 Info low-power note.
    let sh_small = col_sheet(
        "col-norm-small",
        &[("Tiny2", &[2.0, 4.0]), ("Small5", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("Ok9", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0])],
    );
    let norm_small = run_kind(&sh_small, AnalysisKind::DescriptiveStats(norm_spec)).unwrap();
    assert_eq!(norm_small.tabs[0].id, "normal-qq");
    let small_chk = norm_small.checklist.iter().find(|c| c.assumption == "Normality test power (n < 8)").expect("SP7.3 n < 8 checklist item");
    assert_eq!(small_chk.status, ChecklistStatus::Info, "low-power note must be non-blocking Info");
    assert!(small_chk.explanation.contains("Tiny2 (n = 2)") && small_chk.explanation.contains("Small5 (n = 5)"));
    assert!(small_chk.explanation.contains("does not confirm normality"));
    let small_tab = tab_by_id(&norm_small, "normality");
    assert!(small_tab.footnotes.iter().any(|f| f.contains("Low-power note (n < 8")));
    // Unavailable normality cells on small n render explicit em-dash text rather than Empty
    // (preventing all-Empty rows from being rendered as collapsible section headers).
    assert_eq!(row_cell(small_tab, "Anderson-Darling A2*", 0), &ResultCell::Text(String::from("\u{2014}")));
    assert_eq!(row_cell(small_tab, "D'Agostino-Pearson K2", 1), &ResultCell::Text(String::from("\u{2014}")));
}

#[test]
fn undefined_geometric_and_harmonic_means_explain_reasons_without_substitution() {
    // D1 oracle: Kirkwood (1979), Lam et al. (1985), Bullen (2003).
    let pos = [1.0, 2.0, 4.0, 8.0];
    let with_zero = [0.0, 2.0, 4.0, 8.0];
    let with_neg = [-1.0, 2.0, 4.0, 8.0];
    let neg_zero = [-0.0, 2.0, 4.0, 8.0];
    let single = [5.0];
    let sheet = col_sheet("undef-means", &[("Pos", &pos), ("Zero", &with_zero), ("Neg", &with_neg), ("NegZero", &neg_zero), ("Single", &single)]);
    let res = run_kind(&sheet, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let tab = tab_by_id(&res, "desc-summary");

    // Positive column: exact geometric mean = (1*2*4*8)^(1/4) = 64^(1/4) = 2*sqrt(2)
    // and harmonic mean = 4 / (1 + 1/2 + 1/4 + 1/8) = 32 / 15.
    match row_cell(tab, "Geometric mean", 0) {
        ResultCell::Number { value, .. } => assert_close(*value, 64.0_f64.powf(0.25), 1e-12, "Pos geometric mean"),
        other => panic!("expected numeric geometric mean for Pos, got {other:?}"),
    }
    match row_cell(tab, "Harmonic mean", 0) {
        ResultCell::Number { value, .. } => assert_close(*value, 32.0 / 15.0, 1e-12, "Pos harmonic mean"),
        other => panic!("expected numeric harmonic mean for Pos, got {other:?}"),
    }
    // Single positive observation: means defined (= 5.0), geometric SD factor reports n < 2.
    match row_cell(tab, "Geometric mean", 4) {
        ResultCell::Number { value, .. } => assert_close(*value, 5.0, 1e-12, "Single geometric mean"),
        other => panic!("expected numeric geometric mean for Single, got {other:?}"),
    }
    assert_eq!(row_cell(tab, "Geometric SD factor", 4), &ResultCell::Text(String::from("Undefined: n < 2")));

    // Zero, negative, and -0.0 columns: explicit text reasons, never substituted arithmetic mean.
    for col in [1, 2, 3] {
        assert_eq!(row_cell(tab, "Geometric mean", col), &ResultCell::Text(String::from("Undefined: column contains zero or negative values")));
        assert_eq!(row_cell(tab, "Geometric SD factor", col), &ResultCell::Text(String::from("Undefined: column contains zero or negative values")));
        assert_eq!(row_cell(tab, "Harmonic mean", col), &ResultCell::Text(String::from("Undefined: column contains zero or non-positive values")));
    }

    assert!(tab.footnotes.iter().any(|f| f.contains("Geometric mean") && f.contains("arithmetic mean is not substituted")));
    assert!(tab.footnotes.iter().any(|f| f.contains("Harmonic mean") && f.contains("arithmetic mean is not substituted")));
    let chk = res.checklist.iter().find(|c| c.assumption == "Undefined geometric/harmonic mean").expect("undefined means checklist item");
    assert_eq!(chk.status, ChecklistStatus::Info);
    assert!(chk.explanation.contains("Zero") && chk.explanation.contains("Neg") && chk.explanation.contains("NegZero"));
    assert!(chk.explanation.contains("arithmetic mean is not substituted"));
}

#[test]
fn descriptive_xy_trapezoidal_auc_discloses_tied_x_rows() {
    // Unsorted duplicate X rows at X = 1.0 (Y = 2.0 and Y = 6.0 -> mean Y = 4.0).
    // Integral over (0,0)-(1,4)-(2,2) = 0.5*1*(0+4) + 0.5*1*(4+2) = 2 + 3 = 5.0 (Yeh & Kwan 1978).
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4).unwrap();
    xy.data_sets[0].title = String::from("TiedCurve");
    for (r, (x, y)) in [(2.0, 2.0), (1.0, 2.0), (0.0, 0.0), (1.0, 6.0)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let sheet = DataSheet::new("xy-tied-auc", "XY Tied AUC", TableArchetype::Xy(xy)).unwrap();
    let res = run_kind(&sheet, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    assert_close(scalar_opt(&res, "Trapezoidal AUC", Some(0)).unwrap(), 5.0, 1e-12, "tied X trapezoidal AUC");
    assert_close(scalar_opt(&res, "RepeatedXValuesAveraged", Some(0)).unwrap(), 1.0, 1e-12, "duplicate X row count");
    let tab = tab_by_id(&res, "desc-summary");
    assert!(tab.footnotes.iter().any(|f| f.contains("Repeated/tied X values averaged") && f.contains("Yeh & Kwan 1978")));
    let chk = res.checklist.iter().find(|c| c.assumption == "Repeated/tied X values averaged (AUC)").expect("tied X checklist item");
    assert_eq!(chk.status, ChecklistStatus::Info);
    assert!(chk.explanation.contains("TiedCurve"));
}
