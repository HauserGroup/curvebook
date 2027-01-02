//! Unit tests for `two_group` `MultipleVariables` column resolution and analysis dispatch.
//!
//! # References
//!
//! - Student (1908). The probable error of a mean. *Biometrika* 6(1):1–25. doi:10.1093/biomet/6.1.1
//! - Welch, B. L. (1947). The generalization of 'Student's' problem when several different population
//!   variances are involved. *Biometrika* 34(1–2):28–35. doi:10.1093/biomet/34.1-2.28

use super::*;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, DataSheet, MultipleVariablesTable, ResultSheet, SheetId, TableArchetype, TwoGroupMethod, TwoGroupSpec,
    VariableRole,
};
use curvebook_math::ConfidenceLevel;

use crate::error::StatsError;

fn run_mv_tg(mv: MultipleVariablesTable, tg: TwoGroupSpec) -> Result<ResultSheet, StatsError> {
    let sheet = DataSheet::new(SheetId::new("mv-tg"), "MV TwoGroup", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec = AnalysisSpec::new(SheetId::new("res-tg"), sheet.id.clone(), AnalysisKind::TwoGroupComparison(tg.clone())).unwrap();
    run_two_group_analysis(&sheet, &spec, &tg)
}

fn scalar_val(res: &ResultSheet, key: &str) -> f64 {
    res.scalars.iter().find(|s| s.key == key).map(|s| s.value).unwrap()
}

#[test]
fn mv_two_group_excludes_label_columns_and_resolves_single_response() {
    let mut mv = MultipleVariablesTable::new(3, 8).unwrap();
    mv.variables[0].title = String::from("SampleID");
    mv.variables[0].lock_role(VariableRole::Label);
    mv.variables[1].title = String::from("Treatment");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Biomarker");
    mv.variables[2].lock_role(VariableRole::Continuous);

    let g_a = [18.5, 20.2, 21.0, 22.4];
    let g_b = [31.0, 34.5, 42.0, 38.2];
    for (i, &v) in g_a.iter().enumerate() {
        mv.variables[0].cells[i] = Cell::text(format!("V{}", i + 1));
        mv.variables[1].cells[i] = Cell::text("Vehicle");
        mv.variables[2].cells[i] = Cell::number(v);
    }
    for (i, &v) in g_b.iter().enumerate() {
        mv.variables[0].cells[4 + i] = Cell::text(format!("T{}", i + 1));
        mv.variables[1].cells[4 + i] = Cell::text("Treated");
        mv.variables[2].cells[4 + i] = Cell::number(v);
    }
    let expected = welch_t_test(&g_a, &g_b, true, ConfidenceLevel::DEFAULT_95).unwrap();

    for mv_group_column in [None, Some(1)] {
        let res = run_mv_tg(
            mv.clone(),
            TwoGroupSpec { method: TwoGroupMethod::WelchT, mv_group_column, mv_response_column: None, ..TwoGroupSpec::default() },
        )
        .unwrap();
        assert!((scalar_val(&res, "PValue") - expected.p_value).abs() < 1e-12);
        assert!((scalar_val(&res, "t") - expected.t_statistic).abs() < 1e-12);
    }

    // Numeric Label IDs locked to VariableRole::Label must still be excluded.
    let mut mv_num_lbl = mv;
    for i in 0..8 {
        mv_num_lbl.variables[0].cells[i] = Cell::number((101 + i) as f64);
    }
    let res_num_lbl = run_mv_tg(
        mv_num_lbl,
        TwoGroupSpec { method: TwoGroupMethod::WelchT, mv_group_column: None, mv_response_column: None, ..TwoGroupSpec::default() },
    )
    .unwrap();
    assert!((scalar_val(&res_num_lbl, "PValue") - expected.p_value).abs() < 1e-12);
}

#[test]
fn mv_two_group_derived_calculated_response_fallback_picks_last_active_column() {
    let mut mv = MultipleVariablesTable::new(7, 8).unwrap();
    mv.variables[0].title = String::from("SampleID");
    mv.variables[0].lock_role(VariableRole::Label);
    mv.variables[1].title = String::from("Condition");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("TargetCt");
    mv.variables[2].lock_role(VariableRole::Continuous);
    mv.variables[3].title = String::from("RefCt");
    mv.variables[3].lock_role(VariableRole::Continuous);
    mv.variables[4].title = String::from("DeltaCt");
    mv.variables[4].set_calculated_formula("[TargetCt] - [RefCt]");
    mv.variables[5].title = String::from("Log2FC");
    mv.variables[5].set_calculated_formula("-([DeltaCt] - 4.0)");
    mv.variables[6].title = String::from("TrailingEmpty");
    mv.variables[6].lock_role(VariableRole::Continuous);

    let ctrl_log2fc = [0.0, -0.1, 0.0, 0.1];
    let pert_log2fc = [3.0, 3.1, 3.0, 2.9];
    for r in 0..8 {
        let is_ctrl = r < 4;
        let idx = r % 4;
        let l2fc = if is_ctrl { ctrl_log2fc[idx] } else { pert_log2fc[idx] };
        mv.variables[0].cells[r] = Cell::text(format!("S{}", r + 1));
        mv.variables[1].cells[r] = Cell::text(if is_ctrl { "Control" } else { "Perturbed" });
        mv.variables[2].cells[r] = Cell::number(if is_ctrl { 22.0 } else { 19.0 });
        mv.variables[3].cells[r] = Cell::number(18.0);
        mv.variables[4].cells[r] = Cell::number(4.0 - l2fc);
        mv.variables[5].cells[r] = Cell::number(l2fc);
    }
    let expected = welch_t_test(&ctrl_log2fc, &pert_log2fc, true, ConfidenceLevel::DEFAULT_95).unwrap();

    for mv_group_column in [None, Some(1)] {
        let res = run_mv_tg(
            mv.clone(),
            TwoGroupSpec { method: TwoGroupMethod::WelchT, mv_group_column, mv_response_column: None, ..TwoGroupSpec::default() },
        )
        .unwrap();
        assert!((scalar_val(&res, "PValue") - expected.p_value).abs() < 1e-12);
        assert!((scalar_val(&res, "t") - expected.t_statistic).abs() < 1e-12);
    }
}

#[test]
fn mv_two_group_continuous_fallback_picks_last_active_non_empty_column() {
    let mut mv = MultipleVariablesTable::new(5, 6).unwrap();
    mv.variables[0].title = String::from("SampleID");
    mv.variables[0].lock_role(VariableRole::Label);
    mv.variables[1].title = String::from("Arm");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Baseline");
    mv.variables[3].title = String::from("Outcome");
    mv.variables[4].title = String::from("EmptyCol");

    let g_a = [10.0, 11.0, 12.0];
    let g_b = [20.0, 22.0, 24.0];
    for i in 0..3 {
        mv.variables[0].cells[i] = Cell::text(format!("A{i}"));
        mv.variables[1].cells[i] = Cell::text("Placebo");
        mv.variables[2].cells[i] = Cell::number(1.0);
        mv.variables[3].cells[i] = Cell::number(g_a[i]);

        mv.variables[0].cells[3 + i] = Cell::text(format!("B{i}"));
        mv.variables[1].cells[3 + i] = Cell::text("Active");
        mv.variables[2].cells[3 + i] = Cell::number(1.0);
        mv.variables[3].cells[3 + i] = Cell::number(g_b[i]);
    }
    let expected = unpaired_t_test(&g_a, &g_b, true, ConfidenceLevel::DEFAULT_95).unwrap();
    let res = run_mv_tg(mv, TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..TwoGroupSpec::default() }).unwrap();
    assert!((scalar_val(&res, "PValue") - expected.p_value).abs() < 1e-12);
    assert!((scalar_val(&res, "t") - expected.t_statistic).abs() < 1e-12);
}

#[test]
fn mv_two_group_numeric_levels_match_ordered_levels_for_neg_zero_and_near_integers() {
    // CB-620: `extract_two_group_mv_columns` must match `VariableColumn::ordered_levels()` exactly
    // when numeric grouping codes include `-0.0` or distinct values within `1e-12` of an integer.
    let g_a = [10.0, 11.0, 12.0];
    let g_b = [20.0, 22.0, 24.0];
    let expected = unpaired_t_test(&g_a, &g_b, true, ConfidenceLevel::DEFAULT_95).unwrap();

    for (code_a, code_b) in [(-0.0_f64, 1.0_f64), (0.0_f64, 1e-13_f64), (1.0_f64, 1.0 + 1e-13_f64)] {
        let mut mv = MultipleVariablesTable::new(2, 6).unwrap();
        mv.variables[0].title = String::from("GroupCode");
        mv.variables[0].lock_role(VariableRole::Categorical);
        mv.variables[1].title = String::from("Value");
        mv.variables[1].lock_role(VariableRole::Continuous);
        for i in 0..3 {
            mv.variables[0].cells[i] = Cell::number(code_a);
            mv.variables[1].cells[i] = Cell::number(g_a[i]);
            mv.variables[0].cells[3 + i] = Cell::number(code_b);
            mv.variables[1].cells[3 + i] = Cell::number(g_b[i]);
        }
        let res = run_mv_tg(
            mv,
            TwoGroupSpec { method: TwoGroupMethod::UnpairedT, mv_group_column: Some(0), mv_response_column: Some(1), ..TwoGroupSpec::default() },
        )
        .unwrap();
        assert!((scalar_val(&res, "PValue") - expected.p_value).abs() < 1e-12, "codes=({code_a}, {code_b})");
        assert!((scalar_val(&res, "t").abs() - expected.t_statistic.abs()).abs() < 1e-12, "codes=({code_a}, {code_b})");
    }
}

#[test]
fn two_group_parametric_handles_ulp_constant_subnormal_and_n2_levene() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let a_ulp = vec![0.3; 10];
    let b_ulp = vec![0.1_f64 + 0.2_f64; 10];
    // Within-group 1-ULP mix (raw sample_sd > 0 without rounding guard).
    let a_mix = [0.3, 0.3, 0.1_f64 + 0.2_f64, 0.3, 0.1_f64 + 0.2_f64, 0.3];
    let b_mix = [0.1_f64 + 0.2_f64, 0.3, 0.3, 0.1_f64 + 0.2_f64, 0.3, 0.1_f64 + 0.2_f64];

    // Parametric tests reject 1-ULP constant groups / differences / ratios with ZeroVariance.
    assert!(matches!(unpaired_t_test(&a_ulp, &b_ulp, true, conf), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(welch_t_test(&a_ulp, &b_ulp, true, conf), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(unpaired_t_test(&a_mix, &b_mix, true, conf), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(welch_t_test(&a_mix, &b_mix, true, conf), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(paired_t_test(&a_ulp, &b_ulp, true, conf), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(paired_t_test(&[1.1, 2.1, 3.1, 4.1, 5.1], &[1.0, 2.0, 3.0, 4.0, 5.0], true, conf), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(ratio_paired_t_test(&[0.3, 0.6, 0.9, 1.2, 1.5], &[0.1, 0.2, 0.3, 0.4, 0.5], true, conf), Err(StatsError::ZeroVariance { .. })));

    // Subnormal unpaired_t, welch_t, and paired_t at 5e-324 match unscaled t and P to full precision.
    let base_a = [10.0, 12.0, 11.0, 13.0, 12.0, 11.0];
    let base_b = [13.0, 16.0, 14.0, 17.0, 16.0, 14.0];
    let sub_a: Vec<f64> = base_a.into_iter().map(|v| v * 5e-324).collect();
    let sub_b: Vec<f64> = base_b.into_iter().map(|v| v * 5e-324).collect();
    let p_base = paired_t_test(&base_a, &base_b, true, conf).expect("base paired_t");
    let p_sub = paired_t_test(&sub_a, &sub_b, true, conf).expect("subnormal paired_t");
    assert!(p_sub.t_statistic.is_finite() && (p_sub.t_statistic - p_base.t_statistic).abs() < 1e-12);
    assert!((p_sub.p_value - p_base.p_value).abs() < 1e-12);
    assert!(p_sub.ci.0 < p_sub.ci.1, "subnormal paired_t CI collapsed: {:?}", p_sub.ci);
    assert!(p_sub.hedges_gz_ci.is_some());

    let u_base = unpaired_t_test(&base_a, &base_b, true, conf).expect("base unpaired_t");
    let u_sub = unpaired_t_test(&sub_a, &sub_b, true, conf).expect("subnormal unpaired_t");
    assert!((u_sub.t_statistic - u_base.t_statistic).abs() < 1e-12);
    assert!((u_sub.p_value - u_base.p_value).abs() < 1e-12);
    assert!(u_sub.ci.0 < u_sub.ci.1, "subnormal unpaired_t CI collapsed: {:?}", u_sub.ci);

    let w_base = welch_t_test(&base_a, &base_b, true, conf).expect("base welch_t");
    let w_sub = welch_t_test(&sub_a, &sub_b, true, conf).expect("subnormal welch_t");
    assert!((w_sub.t_statistic - w_base.t_statistic).abs() < 1e-12);
    assert!((w_sub.p_value - w_base.p_value).abs() < 1e-12);
    assert!(w_sub.ci.0 < w_sub.ci.1, "subnormal welch_t CI collapsed: {:?}", w_sub.ci);

    // n = 2 per group leaves Levene undefined (ss_within == 0); unpaired_t omits levene_median instead of F=+Inf, P=0.
    let n2_res = unpaired_t_test(&[0.0, 1.0], &[0.0, 1.0001], true, conf).expect("n=2 unpaired_t");
    assert!(n2_res.levene_median.is_none());
    assert!(n2_res.f_test.p_value > 0.9);
}

#[test]
fn two_group_nonparametric_handles_ulp_constant_and_distant_outlier() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let a_ulp = vec![0.3; 10];
    let b_ulp = vec![0.1_f64 + 0.2_f64; 10];

    // Nonparametric two-group tests return null P = 1 and omit zero-width CIs on 1-ULP identical data.
    let mw = mann_whitney_u(&a_ulp, &b_ulp, true, conf).expect("ulp MW");
    assert_eq!(mw.p_value, 1.0);
    assert_eq!(mw.hodges_lehmann_diff, 0.0);
    assert_eq!(mw.hodges_lehmann_ci, None);
    assert_eq!(mw.cliffs_delta_ci, None);

    // A single 1e17 outlier must NOT snap a genuine O(1) Hodges-Lehmann shift to 0 or drop its CI.
    let mw_out = mann_whitney_u(&[1.0, 2.0, 3.0, 4.0, 1.0e17], &[0.0, 1.0, 2.0, 3.0, 4.0], true, conf).expect("outlier MW");
    assert!((mw_out.hodges_lehmann_diff - 1.0).abs() < 1e-12, "got {}", mw_out.hodges_lehmann_diff);
    let (lo, hi) = mw_out.hodges_lehmann_ci.expect("genuine CI must survive distant 1e17 outlier");
    assert!(lo < hi);

    let bm = brunner_munzel(&a_ulp, &b_ulp, true, conf).expect("ulp BM");
    assert!(bm.all_tied);
    assert_eq!(bm.p_value, 1.0);

    let wx = wilcoxon_matched_pairs(&a_ulp, &b_ulp, true, conf, true).expect("ulp Wilcoxon");
    assert_eq!(wx.p_value, 1.0);
    assert_eq!(wx.hodges_lehmann_ci, None);

    let ps = paired_sign_test(&a_ulp, &b_ulp, true, conf).expect("ulp sign");
    assert_eq!(ps.n_nonzero, 0);
    assert_eq!(ps.p_value, 1.0);
    assert_eq!(ps.ci, None);

    // KS rejects n < 2 per group and returns D = 0, P = 1 on 1-ULP identical groups.
    assert!(matches!(ks_two_sample(&[1.0], &[2.0]), Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })));
    let ks = ks_two_sample(&a_ulp, &b_ulp).expect("ulp KS");
    assert_eq!(ks.d_statistic, 0.0);
    assert_eq!(ks.p_value, 1.0);
}

#[test]
fn shift_function_sheet_omits_excludes_zero_on_zero_se_and_bootstrap_rejects_constant() {
    use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec, ColumnDesignHint, ColumnTable, ResultCell};

    use crate::bootstrap::{bootstrap_one_sample_median, bootstrap_two_group_paired, bootstrap_two_group_unpaired};

    let conf = ConfidenceLevel::DEFAULT_95;

    // F35: shift_function sheet omits CI bounds and Excludes Zero (Simultaneous) when bootstrap_se == 0.
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 2, 4).unwrap();
    col.data_sets[0].title = String::from("A");
    col.data_sets[1].title = String::from("B");
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number(5.0);
        col.data_sets[1].cells[r][0] = Cell::number(2.0);
    }
    let sheet = DataSheet::new(SheetId::new("sf-const"), "SF Const", TableArchetype::Column(col)).unwrap();
    let tg = TwoGroupSpec {
        method: TwoGroupMethod::ShiftFunction,
        bootstrap_ci: Some(BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 42 }),
        ..TwoGroupSpec::default()
    };
    let spec = AnalysisSpec::new(SheetId::new("res-sf"), sheet.id.clone(), AnalysisKind::TwoGroupComparison(tg.clone())).unwrap();
    let res = run_two_group_analysis(&sheet, &spec, &tg).unwrap();
    let tab = res.tabs.iter().find(|t| t.id == "shift-function").expect("shift-function tab");
    for row in &tab.rows {
        assert_eq!(row[5], ResultCell::Empty, "CI lower should be Empty when SE=0");
        assert_eq!(row[6], ResultCell::Empty, "CI upper should be Empty when SE=0");
        assert_eq!(row[7], ResultCell::Empty, "Excludes Zero should be Empty when SE=0");
    }
    let chk = res.checklist.iter().find(|c| c.assumption == "Doksum decile shift function").unwrap();
    assert!(chk.diagnostic_metric.as_deref().is_some_and(|m| m.contains("omitted")), "metric={:?}", chk.diagnostic_metric);

    // F33: both Percentile and BCa reject constant and 1-ULP-constant samples/groups/paired diffs.
    let ulp_col = [0.3, 0.3, 0.3, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64];
    for method in [BootstrapCiMethod::Percentile, BootstrapCiMethod::Bca] {
        let bspec = BootstrapCiSpec { method, resamples: 200, seed: 42 };
        assert!(matches!(bootstrap_one_sample_median(&[5.0; 5], conf, bspec), Err(StatsError::ZeroVariance { .. })));
        assert!(matches!(bootstrap_one_sample_median(&ulp_col, conf, bspec), Err(StatsError::ZeroVariance { .. })));

        let unp = bootstrap_two_group_unpaired(&[5.0; 5], &[6.0; 5], conf, bspec).unwrap();
        assert!(matches!(unp.mean_difference, Err(StatsError::ZeroVariance { .. })));
        assert!(matches!(unp.median_difference, Err(StatsError::ZeroVariance { .. })));

        let paired = bootstrap_two_group_paired(&[1.1, 2.1, 3.1, 4.1, 5.1], &[1.0, 2.0, 3.0, 4.0, 5.0], conf, bspec).unwrap();
        assert!(matches!(paired.mean_difference, Err(StatsError::ZeroVariance { .. })));
        assert!(matches!(paired.median_difference, Err(StatsError::ZeroVariance { .. })));
    }
}

#[test]
fn tidy_mv_paired_by_subject_id_order_invariant_omissions_duplicates_and_legacy_positional() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DifferenceDirection, MultipleVariablesTable, VariableColumn, VariableRole};

    fn make_mv_sheet(rows: &[(&str, &str, Option<f64>, bool)]) -> DataSheet {
        let mut subj = VariableColumn::new("Subject", rows.len()).unwrap();
        subj.role = VariableRole::Label;
        let mut grp = VariableColumn::new("Group", rows.len()).unwrap();
        grp.role = VariableRole::Categorical;
        let mut resp = VariableColumn::new("Response", rows.len()).unwrap();
        resp.role = VariableRole::Continuous;
        for (i, &(s, g, y, excl)) in rows.iter().enumerate() {
            subj.cells[i] = if s.is_empty() { Cell::empty() } else { Cell::text(s) };
            grp.cells[i] = if g.is_empty() { Cell::empty() } else { Cell::text(g) };
            resp.cells[i] = match (y, excl) {
                (Some(v), true) => Cell::excluded_number(v),
                (Some(v), false) => Cell::number(v),
                (None, true) => {
                    let mut c = Cell::empty();
                    c.excluded = true;
                    c
                }
                (None, false) => Cell::empty(),
            };
        }
        let mv = MultipleVariablesTable { variables: vec![subj, grp, resp], row_titles: Vec::new(), row_titles_expanded: false };
        DataSheet::new(SheetId::new("mv-paired"), "MV Paired", TableArchetype::MultipleVariables(mv)).unwrap()
    }

    let ordered_rows = [
        (" S1 ", "Pre", Some(10.0), false),
        ("S1", "Post", Some(14.0), false),
        ("S2", "Pre", Some(20.0), false),
        ("S2", "Post", Some(26.0), false),
        ("S3", "Pre", Some(30.0), false),
        ("S3", "Post", Some(33.0), false),
        ("S4", "Pre", Some(40.0), false),
        ("S4", "Post", Some(49.0), false),
        // Incomplete: only Pre
        ("S5", "Pre", Some(99.0), false),
        // Incomplete: Post excluded
        ("S6", "Pre", Some(50.0), false),
        ("S6", "Post", Some(99.0), true),
        // Missing Subject ID
        ("", "Pre", Some(12.0), false),
    ];
    let shuffled_rows = [
        ordered_rows[9],
        ordered_rows[5],
        ordered_rows[11],
        ordered_rows[1],
        ordered_rows[7],
        ordered_rows[8],
        ordered_rows[0],
        ordered_rows[10],
        ordered_rows[4],
        ordered_rows[3],
        ordered_rows[6],
        ordered_rows[2],
    ];

    let s_ord = make_mv_sheet(&ordered_rows);
    let s_shuf = make_mv_sheet(&shuffled_rows);

    for method in [TwoGroupMethod::PairedT, TwoGroupMethod::RatioPairedT, TwoGroupMethod::WilcoxonSignedRank] {
        let tg = TwoGroupSpec { method, mv_group_column: Some(1), mv_response_column: Some(2), subject_variable: Some(0), ..TwoGroupSpec::default() };
        let spec = AnalysisSpec::new(SheetId::new("res-mv-p"), s_ord.id.clone(), AnalysisKind::TwoGroupComparison(tg.clone())).unwrap();
        let res_ord = run_two_group_analysis(&s_ord, &spec, &tg).unwrap();
        let res_shuf = run_two_group_analysis(&s_shuf, &spec, &tg).unwrap();
        assert_eq!(res_ord.scalars, res_shuf.scalars, "results for {method:?} must be invariant to row order");
        assert_eq!(res_ord.lookup_scalar("PairsAnalyzed", None), Some(4.0));
        let chk = res_ord.checklist.iter().find(|c| c.assumption.contains("subject pairing")).expect("pairing checklist item");
        assert!(chk.explanation.contains("4 paired subjects analysed"), "got {}", chk.explanation);
        assert!(chk.explanation.contains("2 incomplete subjects excluded from pairing"), "got {}", chk.explanation);
        assert!(chk.explanation.contains("1 rows omitted with blank/missing subject ID"), "got {}", chk.explanation);
    }

    // `CB-2140`: an excluded row without a subject ID is one omitted row, not two.
    let mut anonymous = ordered_rows.to_vec();
    anonymous.push(("", "Pre", Some(1.0), true));
    let tg = TwoGroupSpec {
        method: TwoGroupMethod::PairedT,
        mv_group_column: Some(1),
        mv_response_column: Some(2),
        subject_variable: Some(0),
        ..TwoGroupSpec::default()
    };
    let omitted = |rows: &[_]| {
        let sheet = make_mv_sheet(rows);
        let spec = AnalysisSpec::new(SheetId::new("r-anon"), sheet.id.clone(), AnalysisKind::TwoGroupComparison(tg.clone())).unwrap();
        run_two_group_analysis(&sheet, &spec, &tg).unwrap().paired_observation_accounting().unwrap().rows_omitted()
    };
    assert_eq!(omitted(&anonymous), omitted(&ordered_rows) + 1);

    // Reversing direction flips the paired mean difference sign cleanly.
    let tg_fwd = TwoGroupSpec {
        method: TwoGroupMethod::PairedT,
        mv_group_column: Some(1),
        mv_response_column: Some(2),
        subject_variable: Some(0),
        difference_direction: Some(DifferenceDirection::FirstMinusSecond),
        ..TwoGroupSpec::default()
    };
    let tg_rev = TwoGroupSpec { difference_direction: Some(DifferenceDirection::SecondMinusFirst), ..tg_fwd.clone() };
    let sp_fwd = AnalysisSpec::new(SheetId::new("rf"), s_ord.id.clone(), AnalysisKind::TwoGroupComparison(tg_fwd.clone())).unwrap();
    let sp_rev = AnalysisSpec::new(SheetId::new("rr"), s_ord.id.clone(), AnalysisKind::TwoGroupComparison(tg_rev.clone())).unwrap();
    let rf = run_two_group_analysis(&s_ord, &sp_fwd, &tg_fwd).unwrap();
    let rr = run_two_group_analysis(&s_ord, &sp_rev, &tg_rev).unwrap();
    let t_f = rf.lookup_scalar("t", None).expect("t fwd");
    let t_r = rr.lookup_scalar("t", None).expect("t rev");
    assert!((t_f + t_r).abs() < 1e-12, "direction reversal must negate paired t: {t_f} vs {t_r}");

    // Duplicate active (Subject ID, Group) entries fail with typed DuplicateSubjectGroupEntry.
    let mut dup_rows = ordered_rows.to_vec();
    dup_rows.push(("S2", "Pre", Some(21.0), false));
    let s_dup = make_mv_sheet(&dup_rows);
    let err = run_two_group_analysis(&s_dup, &sp_fwd, &tg_fwd).expect_err("duplicate subject+group must fail");
    assert!(
        matches!(err.to_string().as_str(), m if m.contains("duplicate subject-group entries") && m.contains("S2") && m.contains("Pre")),
        "unexpected duplicate error: {err}"
    );

    // Legacy wide positional pairing (subject_variable: None) remains unchanged.
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 2, 4).unwrap();
    col.data_sets[0].title = String::from("Pre");
    col.data_sets[1].title = String::from("Post");
    for (r, (a, b)) in [(10.0, 14.0), (20.0, 26.0), (30.0, 33.0), (40.0, 49.0)].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(a);
        col.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let wide = DataSheet::new(SheetId::new("wide-p"), "Wide Paired", TableArchetype::Column(col)).unwrap();
    let tg_wide = TwoGroupSpec { method: TwoGroupMethod::PairedT, ..TwoGroupSpec::default() };
    let sp_wide = AnalysisSpec::new(SheetId::new("rw"), wide.id.clone(), AnalysisKind::TwoGroupComparison(tg_wide.clone())).unwrap();
    let rw = run_two_group_analysis(&wide, &sp_wide, &tg_wide).unwrap();
    assert!((rw.lookup_scalar("t", None).unwrap() - t_f).abs() < 1e-12);

    // Paired MV test without a subject column returns plain-language remediation (no raw key).
    let tg_no_subj =
        TwoGroupSpec { method: TwoGroupMethod::PairedT, mv_group_column: Some(1), mv_response_column: Some(2), ..TwoGroupSpec::default() };
    let sp_no_subj = AnalysisSpec::new(SheetId::new("r-nosubj"), s_ord.id.clone(), AnalysisKind::TwoGroupComparison(tg_no_subj.clone())).unwrap();
    let msg = run_two_group_analysis(&s_ord, &sp_no_subj, &tg_no_subj).expect_err("missing subject column must fail").to_string();
    assert!(msg.contains("subject or block ID column"), "expected plain remediation, got: {msg}");
    assert!(!msg.contains("paired_method_on_mv_categorical_grouping"), "must not leak raw key: {msg}");
}

#[test]
fn mv_paired_excluded_subject_id_not_double_counted_as_missing_id() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, DataSheet, MultipleVariablesTable, SheetId, TableArchetype, VariableRole};

    let build_sheet = |s3_post_subj: Cell, s3_post_resp: Cell| -> DataSheet {
        let mut mv = MultipleVariablesTable::new(3, 6).unwrap();
        mv.variables[0].title = String::from("Subject");
        mv.variables[0].lock_role(VariableRole::Label);
        mv.variables[1].title = String::from("Group");
        mv.variables[1].lock_role(VariableRole::Categorical);
        mv.variables[2].title = String::from("Response");
        mv.variables[2].lock_role(VariableRole::Continuous);
        let rows = [
            (Cell::text("S1"), Cell::text("Pre"), Cell::number(10.0)),
            (Cell::text("S1"), Cell::text("Post"), Cell::number(14.0)),
            (Cell::text("S2"), Cell::text("Pre"), Cell::number(20.0)),
            (Cell::text("S2"), Cell::text("Post"), Cell::number(25.0)),
            (Cell::text("S3"), Cell::text("Pre"), Cell::number(30.0)),
            (s3_post_subj, Cell::text("Post"), s3_post_resp),
        ];
        for (r, (sc, gc, rc)) in rows.into_iter().enumerate() {
            mv.variables[0].cells[r] = sc;
            mv.variables[1].cells[r] = gc;
            mv.variables[2].cells[r] = rc;
        }
        DataSheet::new(SheetId::new("mv-f3"), "MV F3", TableArchetype::MultipleVariables(mv)).unwrap()
    };

    let tg = TwoGroupSpec { method: TwoGroupMethod::PairedT, subject_variable: Some(0), ..TwoGroupSpec::default() };
    let spec = AnalysisSpec::new(SheetId::new("res-f3"), SheetId::new("mv-f3"), AnalysisKind::TwoGroupComparison(tg.clone())).unwrap();

    // Case 1: Excluded subject ID on S3 Post -> 1 excluded row + 1 orphaned partner = 2 omitted rows,
    // and never reported as blank/missing subject ID.
    let mut excluded_s3 = Cell::text("S3");
    excluded_s3.excluded = true;
    let ds_excl = build_sheet(excluded_s3, Cell::number(35.0));
    let res_excl = run_two_group_analysis(&ds_excl, &spec, &tg).unwrap();
    let paired_acc = res_excl.paired_observation_accounting().expect("paired accounting");
    assert_eq!(paired_acc.pairs_analyzed, 2);
    assert_eq!(paired_acc.omitted_excluded, 1);
    assert_eq!(paired_acc.omitted_non_numeric, 0);
    assert_eq!(paired_acc.omitted_missing_partner, 1);
    assert_eq!(paired_acc.rows_omitted(), 2);
    let obs_acc = res_excl.observation_accounting().expect("observation accounting");
    assert_eq!(obs_acc.excluded_cells, 1);
    assert_eq!(obs_acc.omitted_excluded, 1);
    assert_eq!(obs_acc.omitted_missing, 1);
    assert_eq!(obs_acc.rows_omitted(), 2);
    let footnotes = res_excl.tabs.first().map(|t| t.footnotes.join(" ")).unwrap_or_default();
    assert!(!footnotes.contains("blank/missing subject ID"), "excluded ID must not be called blank/missing: {footnotes}");
    let pairing_check = res_excl.checklist.iter().find(|c| c.assumption.contains("subject pairing")).expect("pairing checklist");
    assert_eq!(pairing_check.diagnostic_metric.as_deref(), Some("pairs = 2, incomplete = 1, missing_id = 0"));

    // Case 2: Genuinely blank subject ID on S3 Post -> 0 excluded + 2 missing-partner (1 blank ID + 1 orphan).
    let ds_blank = build_sheet(Cell::empty(), Cell::number(35.0));
    let res_blank = run_two_group_analysis(&ds_blank, &spec, &tg).unwrap();
    let paired_blank = res_blank.paired_observation_accounting().expect("paired accounting");
    assert_eq!(paired_blank.pairs_analyzed, 2);
    assert_eq!(paired_blank.omitted_excluded, 0);
    assert_eq!(paired_blank.omitted_missing_partner, 2);
    assert_eq!(paired_blank.rows_omitted(), 2);
    let footnotes_blank = res_blank.tabs.first().map(|t| t.footnotes.join(" ")).unwrap_or_default();
    assert!(footnotes_blank.contains("1 rows omitted with blank/missing subject ID"), "{footnotes_blank}");

    // Case 3: Blank subject ID combined with excluded response on the same row -> counted once as excluded.
    let ds_both = build_sheet(Cell::empty(), Cell::excluded_number(35.0));
    let res_both = run_two_group_analysis(&ds_both, &spec, &tg).unwrap();
    let paired_both = res_both.paired_observation_accounting().expect("paired accounting");
    assert_eq!(paired_both.pairs_analyzed, 2);
    assert_eq!(paired_both.omitted_excluded, 1);
    assert_eq!(paired_both.omitted_missing_partner, 1);
    assert_eq!(paired_both.rows_omitted(), 2);
}
