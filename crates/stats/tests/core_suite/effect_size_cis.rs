//! D1 pinned-R oracles and ResultSheet surfacing tests for inferential effect-size confidence
//! intervals (paired Cohen's d_z, one-way omega^2 and Cohen's f, factorial partial eta^2,
//! Glass's Delta, one-sample Hedges' g, and Mann-Whitney Cliff's delta).

use crate::common::{col_sheet, row_cell, run_kind, tab_by_id};
use crate::prelude::*;
use curvebook_doc::{
    AnalysisKind, Cell, CiBound, DataSheet, FactorialAnovaSpec, GroupedTable, OneWayAnovaSpec, OneWayMethod, ResultCell, SubcolumnMode,
    TableArchetype, TwoGroupMethod, TwoGroupSpec,
};
use curvebook_stats::anova::ordinary_one_way_anova;
use curvebook_stats::two_group::{mann_whitney_u, paired_t_test};

fn ci_cell(lower: f64, upper: f64) -> ResultCell {
    ResultCell::ConfidenceInterval { lower: CiBound::Finite(lower), upper: CiBound::Finite(upper) }
}

fn is_finite_ordered_ci(cell: &ResultCell) -> bool {
    matches!(cell, ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } if lo.is_finite() && hi.is_finite() && lo < hi)
}

#[test]
fn paired_cohens_dz_and_hedges_gz_ci_match_r_oracle_and_surface_on_sheet() {
    let oracles = load_oracle("two_group.json", include_str!("../oracles/two_group.json"));
    let case = oracles.case("paired_cohens_dz_noncentral_t_ci").expect("paired_cohens_dz_noncentral_t_ci case");
    let a = case.input_f64_vec(&oracles.file, "a").expect("a");
    let b = case.input_f64_vec(&oracles.file, "b").expect("b");

    let res = paired_t_test(&a, &b, true, ConfidenceLevel::DEFAULT_95).expect("paired t-test");
    let (dz_lo, dz_hi) = res.cohens_dz_ci.expect("cohens_dz_ci present");
    let gz = res.hedges_gz.expect("hedges_gz present");
    let (gz_lo, gz_hi) = res.hedges_gz_ci.expect("hedges_gz_ci present");
    oracles.assert_case(
        "paired_cohens_dz_noncentral_t_ci",
        &[
            ("cohens_dz", res.cohens_dz.into()),
            ("dz_ci_lo", dz_lo.into()),
            ("dz_ci_hi", dz_hi.into()),
            ("hedges_gz", gz.into()),
            ("gz_ci_lo", gz_lo.into()),
            ("gz_ci_hi", gz_hi.into()),
        ],
    );

    // df = 1 (n_pairs = 2): Hedges' J(1) has a gamma pole so hedges_gz is None,
    // while Cohen's d_z noncentral-t CI remains well-defined.
    let res_n2 = paired_t_test(&[10.0, 14.0], &[8.0, 9.0], true, ConfidenceLevel::DEFAULT_95).expect("n=2 paired t");
    assert!(res_n2.hedges_gz.is_none());
    let (lo2, hi2) = res_n2.cohens_dz_ci.expect("n=2 cohens_dz_ci");
    assert!(lo2 < res_n2.cohens_dz && res_n2.cohens_dz < hi2);

    // ResultSheet surfaces Cohen's d_z CI with explicit standardiser label.
    let sheet = col_sheet("paired", &[("After", &a), ("Before", &b)]);
    let rs = run_kind(
        &sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, compute_effect_sizes: true, ..Default::default() }),
    )
    .expect("paired sheet");
    let tab = tab_by_id(&rs, "paired-t");
    assert_eq!(row_cell(tab, "95% CI of Cohen's d_z (SD of differences)", 0), &ci_cell(dz_lo, dz_hi));
    assert_eq!(row_cell(tab, "95% CI of Hedges' g_z (SD of differences)", 0), &ci_cell(gz_lo, gz_hi));
}

#[test]
fn one_way_omega_squared_and_cohens_f_ci_match_r_oracle_and_surface_on_sheet() {
    let oracles = load_oracle("two_group.json", include_str!("../oracles/two_group.json"));
    let case = oracles.case("one_way_omega_squared_noncentral_f_ci").expect("one_way_omega_squared_noncentral_f_ci case");
    let g1 = case.input_f64_vec(&oracles.file, "g1").expect("g1");
    let g2 = case.input_f64_vec(&oracles.file, "g2").expect("g2");
    let g3 = case.input_f64_vec(&oracles.file, "g3").expect("g3");

    let ow = ordinary_one_way_anova(&[("G1", &g1), ("G2", &g2), ("G3", &g3)], ConfidenceLevel::DEFAULT_95).expect("one-way anova");
    let (om_lo, om_hi) = ow.effect_sizes.omega_squared_ci.expect("omega_squared_ci");
    let (f_lo, f_hi) = ow.effect_sizes.cohens_f_ci.expect("cohens_f_ci");
    oracles.assert_case(
        "one_way_omega_squared_noncentral_f_ci",
        &[
            ("omega_squared", ow.effect_sizes.omega_squared.into()),
            ("omega_sq_ci_lo", om_lo.into()),
            ("omega_sq_ci_hi", om_hi.into()),
            ("cohens_f_ci_lo", f_lo.into()),
            ("cohens_f_ci_hi", f_hi.into()),
        ],
    );

    let sheet = col_sheet("ow", &[("G1", &g1), ("G2", &g2), ("G3", &g3)]);
    let rs = run_kind(
        &sheet,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            compute_effect_sizes: true,
            ..OneWayAnovaSpec::for_method(curvebook_doc::OneWayMethod::OrdinaryAnova)
        }),
    )
    .expect("one-way sheet");
    let tab = tab_by_id(&rs, "anova-table");
    assert_eq!(
        tab.column_headers,
        vec![
            "SS",
            "df",
            "MS",
            "F",
            "P value",
            "Eta squared (eta^2)",
            "95% CI (eta^2)",
            "Omega squared (omega^2)",
            "95% CI (omega^2)",
            "Cohen's f",
            "95% CI (Cohen's f)",
        ]
    );
    assert_eq!(tab.rows[0][8], ci_cell(om_lo, om_hi));
    assert_eq!(tab.rows[0][10], ci_cell(f_lo, f_hi));
}

#[test]
fn factorial_partial_eta_squared_ci_matches_r_oracle_and_surfaces_on_sheet() {
    let oracles = load_oracle("two_group.json", include_str!("../oracles/two_group.json"));
    let case = oracles.case("factorial_partial_eta_squared_noncentral_f_ci").expect("factorial_partial_eta_squared_noncentral_f_ci case");
    let a1_b1 = case.input_f64_vec(&oracles.file, "a1_b1").expect("a1_b1");
    let a1_b2 = case.input_f64_vec(&oracles.file, "a1_b2").expect("a1_b2");
    let a2_b1 = case.input_f64_vec(&oracles.file, "a2_b1").expect("a2_b1");
    let a2_b2 = case.input_f64_vec(&oracles.file, "a2_b2").expect("a2_b2");

    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).expect("2x2x3 grouped table");
    gt.row_titles = vec![String::from("A1"), String::from("A2")];
    gt.data_sets[0].title = String::from("B1");
    gt.data_sets[1].title = String::from("B2");
    for (s, &v) in a1_b1.iter().enumerate() {
        gt.data_sets[0].cells[0][s] = Cell::number(v);
    }
    for (s, &v) in a1_b2.iter().enumerate() {
        gt.data_sets[1].cells[0][s] = Cell::number(v);
    }
    for (s, &v) in a2_b1.iter().enumerate() {
        gt.data_sets[0].cells[1][s] = Cell::number(v);
    }
    for (s, &v) in a2_b2.iter().enumerate() {
        gt.data_sets[1].cells[1][s] = Cell::number(v);
    }
    let sheet = DataSheet::new("fac-ci", "fac-ci", TableArchetype::Grouped(gt)).expect("grouped sheet");
    let rs = run_kind(&sheet, AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).expect("factorial sheet");
    let tab = tab_by_id(&rs, "factorial-anova");

    let peta2_a = match tab.rows[0][5] {
        ResultCell::Number { value, .. } => value,
        ref other => panic!("expected numeric partial eta^2, got {other:?}"),
    };
    let (ci_lo, ci_hi) = match tab.rows[0][6] {
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(lower), upper: CiBound::Finite(upper) } => (lower, upper),
        ref other => panic!("expected finite partial eta^2 CI cell, got {other:?}"),
    };
    oracles.assert_case(
        "factorial_partial_eta_squared_noncentral_f_ci",
        &[("peta2_a", peta2_a.into()), ("peta2_a_ci_lo", ci_lo.into()), ("peta2_a_ci_hi", ci_hi.into())],
    );
}

#[test]
fn cliffs_delta_ci_matches_r_oracle_and_handles_degenerate_cases() {
    let oracles = load_oracle("two_group.json", include_str!("../oracles/two_group.json"));
    let case = oracles.case("cliffs_delta_asymmetric_ci_with_ties").expect("cliffs_delta_asymmetric_ci_with_ties case");
    let a = case.input_f64_vec(&oracles.file, "a").expect("a");
    let b = case.input_f64_vec(&oracles.file, "b").expect("b");

    let mw = mann_whitney_u(&a, &b, true, ConfidenceLevel::DEFAULT_95).expect("mann-whitney");
    let (ci_lo, ci_hi) = mw.cliffs_delta_ci.expect("cliffs_delta_ci");
    oracles.assert_case(
        "cliffs_delta_asymmetric_ci_with_ties",
        &[("cliffs_delta", mw.cliffs_delta.into()), ("ci_lo", ci_lo.into()), ("ci_hi", ci_hi.into())],
    );
    assert!(ci_lo < mw.cliffs_delta && mw.cliffs_delta < ci_hi);

    // Degenerate cases must return None rather than NaN or degenerate [1, 1] / [0, 0].
    let sep = mann_whitney_u(&[1.0, 2.0, 3.0], &[10.0, 11.0, 12.0], true, ConfidenceLevel::DEFAULT_95).expect("separated");
    assert_eq!(sep.cliffs_delta, -1.0);
    assert!(sep.cliffs_delta_ci.is_none());

    let tied = mann_whitney_u(&[5.0, 5.0, 5.0], &[5.0, 5.0, 5.0], true, ConfidenceLevel::DEFAULT_95).expect("all tied");
    assert_eq!(tied.cliffs_delta, 0.0);
    assert!(tied.cliffs_delta_ci.is_none());

    let tiny = mann_whitney_u(&[2.0], &[1.0, 3.0], true, ConfidenceLevel::DEFAULT_95).expect("n_a = 1");
    assert!(tiny.cliffs_delta_ci.is_none());

    // Sheet surfaces Cliff's delta CI when defined, and explanatory footnote when omitted.
    let sheet_ok = col_sheet("mw-ok", &[("A", &a), ("B", &b)]);
    let rs_ok = run_kind(&sheet_ok, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..Default::default() }))
        .expect("mw ok sheet");
    let tab_ok = tab_by_id(&rs_ok, "mann-whitney");
    assert_eq!(row_cell(tab_ok, "95% CI of Cliff's delta", 0), &ci_cell(ci_lo, ci_hi));
    assert!(tab_ok.row_labels.iter().any(|l| l == "Rank-biserial r (= Cliff's delta)"));

    let sheet_sep = col_sheet("mw-sep", &[("A", &[1.0, 2.0, 3.0]), ("B", &[10.0, 11.0, 12.0])]);
    let rs_sep = run_kind(&sheet_sep, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..Default::default() }))
        .expect("mw sep sheet");
    let tab_sep = tab_by_id(&rs_sep, "mann-whitney");
    assert_eq!(row_cell(tab_sep, "95% CI of Cliff's delta", 0), &ResultCell::Empty);
    assert!(tab_sep.footnotes.iter().any(|f| f.contains("Cliff's delta CI")));
}

#[test]
fn surfaced_dropped_cis_and_descriptive_rank_labels_on_sheets() {
    let a = [10.0, 12.0, 14.0, 16.0, 18.0];
    let b = [14.0, 17.0, 19.0, 21.0, 24.0];
    let sheet = col_sheet("two", &[("Ctrl", &a), ("Drug", &b)]);

    // 1. Unpaired t-test surfaces Glass's Delta CI and explicit standardiser labels.
    let rs_u = run_kind(
        &sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, compute_effect_sizes: true, ..Default::default() }),
    )
    .expect("welch sheet");
    let tab_u = tab_by_id(&rs_u, "two-group");
    assert!(is_finite_ordered_ci(row_cell(tab_u, "95% CI of Glass's Delta (group A SD)", 0)));
    assert!(tab_u.row_labels.iter().any(|l| l == "Cohen's d_s (pooled SD)"));
    assert!(tab_u.row_labels.iter().any(|l| l == "Hedges' g_s (pooled SD)"));

    // 2. One-sample t-test and one-sample ratio t-test surface Hedges' g CI.
    let rs_1s = run_kind(
        &sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 10.0 }, ..Default::default() }),
    )
    .expect("one-sample t sheet");
    let tab_1s = tab_by_id(&rs_1s, "one-sample-t");
    assert!(is_finite_ordered_ci(row_cell(tab_1s, "95% CI of Hedges' g (sample SD)", 0)));

    let rs_1sr = run_kind(
        &sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleRatioT { hypothetical: 10.0 }, ..Default::default() }),
    )
    .expect("one-sample ratio t sheet");
    let tab_1sr = tab_by_id(&rs_1sr, "one-sample-ratio-t");
    assert!(is_finite_ordered_ci(row_cell(tab_1sr, "95% CI of Hedges' g (sample SD, ln scale)", 0)));

    // 3. Wilcoxon paired labels rank-biserial r as descriptive; Kruskal-Wallis labels epsilon^2 as descriptive.
    let rs_w = run_kind(&sheet, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WilcoxonSignedRank, ..Default::default() }))
        .expect("wilcoxon sheet");
    let tab_w = tab_by_id(&rs_w, "wilcoxon-paired");
    assert!(tab_w.row_labels.iter().any(|l| l == "Rank-biserial r (descriptive)"));

    let kw_sheet = col_sheet("kw", &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0]), ("C", &[7.0, 8.0, 9.0])]);
    let rs_kw = run_kind(&kw_sheet, AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::KruskalWallis, ..Default::default() }))
        .expect("kw sheet");
    let tab_kw = tab_by_id(&rs_kw, "kruskal-wallis");
    assert!(tab_kw.column_headers.iter().any(|h| h == "Epsilon squared (descriptive)"));
}

#[test]
fn unpaired_welch_and_bootstrap_hedges_g_are_scale_invariant_at_extreme_scales() {
    use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec};
    use curvebook_stats::bootstrap::{bootstrap_two_group_paired, bootstrap_two_group_unpaired, two_group_hedges_g_stat};
    use curvebook_stats::two_group::{unpaired_t_test, welch_t_test};

    // oracle: exact scale invariance of dimensionless t, p, Cohen's d, Hedges' g, and BCa bootstrap CIs under x -> k * x
    let a_base = [10.0, 12.0, 11.5, 13.0, 10.5, 12.5];
    let b_base = [8.0, 9.5, 8.5, 10.0, 9.0, 7.5];
    let u_base = unpaired_t_test(&a_base, &b_base, true, ConfidenceLevel::DEFAULT_95).expect("base unpaired");
    let w_base = welch_t_test(&a_base, &b_base, true, ConfidenceLevel::DEFAULT_95).expect("base welch");
    let g_base = two_group_hedges_g_stat(&a_base, &b_base).expect("base hedges g");
    let bca_spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 200, seed: 42 };
    let bca_u_base = bootstrap_two_group_unpaired(&a_base, &b_base, ConfidenceLevel::DEFAULT_95, bca_spec)
        .expect("base BCa unpaired")
        .hedges_g
        .expect("base BCa g");
    let bca_p_base =
        bootstrap_two_group_paired(&a_base, &b_base, ConfidenceLevel::DEFAULT_95, bca_spec).expect("base BCa paired").hedges_g.expect("base BCa gz");

    for scale in [1e-160_f64, 1e160_f64] {
        let a: Vec<f64> = a_base.iter().map(|&x| x * scale).collect();
        let b: Vec<f64> = b_base.iter().map(|&x| x * scale).collect();

        // unpaired and Welch t-tests preserve t, p, Cohen's d, Hedges' g at 1e±160.
        let u = unpaired_t_test(&a, &b, true, ConfidenceLevel::DEFAULT_95).expect("scaled unpaired");
        assert!((u.t_statistic - u_base.t_statistic).abs() <= 1e-11 * u_base.t_statistic.abs().max(1.0));
        assert!((u.p_value - u_base.p_value).abs() <= 1e-11);
        assert!((u.effect_sizes.cohens_d - u_base.effect_sizes.cohens_d).abs() <= 1e-11);
        assert!((u.effect_sizes.hedges_g - u_base.effect_sizes.hedges_g).abs() <= 1e-11);

        let w = welch_t_test(&a, &b, true, ConfidenceLevel::DEFAULT_95).expect("scaled welch");
        assert!((w.t_statistic - w_base.t_statistic).abs() <= 1e-11 * w_base.t_statistic.abs().max(1.0));
        assert!((w.effect_sizes.cohens_d - w_base.effect_sizes.cohens_d).abs() <= 1e-11);
        assert!((w.effect_sizes.hedges_g - w_base.effect_sizes.hedges_g).abs() <= 1e-11);
        assert!(w.effect_sizes.hedges_g_ci.is_some());

        // two_group_hedges_g_stat and BCa Hedges' g / g_z accelerators stay scale-invariant at 1e±160.
        let g = two_group_hedges_g_stat(&a, &b).expect("scaled hedges g");
        assert!((g - g_base).abs() <= 1e-11 * g_base.abs().max(1.0));

        let bca_u =
            bootstrap_two_group_unpaired(&a, &b, ConfidenceLevel::DEFAULT_95, bca_spec).expect("scaled BCa unpaired").hedges_g.expect("scaled BCa g");
        assert!((bca_u.lower - bca_u_base.lower).abs() <= 1e-10 * bca_u_base.lower.abs().max(1.0));
        assert!((bca_u.upper - bca_u_base.upper).abs() <= 1e-10 * bca_u_base.upper.abs().max(1.0));

        let bca_p =
            bootstrap_two_group_paired(&a, &b, ConfidenceLevel::DEFAULT_95, bca_spec).expect("scaled BCa paired").hedges_g.expect("scaled BCa gz");
        assert!((bca_p.lower - bca_p_base.lower).abs() <= 1e-10 * bca_p_base.lower.abs().max(1.0));
        assert!((bca_p.upper - bca_p_base.upper).abs() <= 1e-10 * bca_p_base.upper.abs().max(1.0));
    }
}

#[test]
fn paired_t_scalars_tost_adaptive_formatting_and_dispatcher_delegation() {
    use std::sync::atomic::AtomicBool;

    use curvebook_doc::{
        AnalysisSpec, ContingencySpec, ContingencyTable, CorrelationMethod, EquivalenceBoundsUnit, EquivalenceSpec, MultiplicitySpec,
        MultivariateSpec, PassingBablokSpec, PowerAnalysisSpec, SheetId, SurvivalAnalysisSpec,
    };
    use curvebook_stats::{CancellableStatsError, run_analysis_cancellable};

    use crate::common::{survival_sheet, xy_sheet};

    // paired t and ratio paired t push CohensDz, HedgesGz, and GeometricMeanRatio scalars.
    let sheet = col_sheet("paired-sc", &[("A", &[10.0, 12.0, 14.0, 16.0, 18.0]), ("B", &[8.0, 9.0, 11.0, 12.0, 13.0])]);
    let rs_p = run_kind(&sheet, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, ..Default::default() }))
        .expect("paired t sheet");
    assert!(rs_p.scalars.iter().any(|s| s.key == "CohensDz" && s.value.is_finite()));
    assert!(rs_p.scalars.iter().any(|s| s.key == "HedgesGz" && s.value.is_finite()));
    assert!(!rs_p.scalars.iter().any(|s| s.key == "GeometricMeanRatio"));

    let rs_rp = run_kind(&sheet, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::RatioPairedT, ..Default::default() }))
        .expect("ratio paired t sheet");
    assert!(rs_rp.scalars.iter().any(|s| s.key == "CohensDz" && s.value.is_finite()));
    assert!(rs_rp.scalars.iter().any(|s| s.key == "HedgesGz" && s.value.is_finite()));
    assert!(rs_rp.scalars.iter().any(|s| s.key == "GeometricMeanRatio" && s.value > 1.0));

    // TOST small-scale bounds and tiny p_TOST never collapse to 0.0000 / 0.000000.
    let small_tost_sheet =
        col_sheet("tost-small", &[("A", &[1.0e-7, 1.01e-7, 0.99e-7, 1.005e-7, 0.995e-7]), ("B", &[1.0e-7, 1.008e-7, 0.992e-7, 1.003e-7, 0.997e-7])]);
    let rs_tost = run_kind(
        &small_tost_sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::UnpairedT,
            equivalence: Some(EquivalenceSpec { lower: -5e-7, upper: 5e-7, unit: EquivalenceBoundsUnit::Raw, reason: None }),
            ..Default::default()
        }),
    )
    .expect("small-scale TOST");
    let tost_chk = rs_tost.checklist.iter().find(|c| c.assumption == "TOST equivalence conclusion").expect("TOST checklist");
    let tost_metric = tost_chk.diagnostic_metric.as_deref().expect("TOST metric");
    assert!(!tost_metric.contains("0.0000"), "TOST metric must not collapse small p to 0.0000: {tost_metric}");
    assert!(!tost_chk.explanation.contains("0.0000"), "TOST explanation must not collapse small bounds to 0.0000: {}", tost_chk.explanation);

    // CB-1342: curvebook_stats::run_analysis_cancellable delegates categorical & power families and honors cancellation.
    let mut ct = ContingencyTable::new(2, 2).expect("2x2");
    ct.data_sets[0].cells[0][0] = Cell::number(12.0);
    ct.data_sets[1].cells[0][0] = Cell::number(5.0);
    ct.data_sets[0].cells[1][0] = Cell::number(4.0);
    ct.data_sets[1].cells[1][0] = Cell::number(14.0);
    let cont_sheet = DataSheet::new(SheetId::new("c22"), "2x2", TableArchetype::Contingency(ct)).expect("sheet");
    let cont_spec = AnalysisSpec::new("a1", cont_sheet.id.clone(), AnalysisKind::Contingency(ContingencySpec::default())).expect("spec");
    let cancel = AtomicBool::new(true);
    assert!(matches!(run_analysis_cancellable(&cont_sheet, &cont_spec, Some(&cancel)), Err(CancellableStatsError::Cancelled)));
    assert!(run_analysis_cancellable(&cont_sheet, &cont_spec, None).is_ok());

    let pwr_spec = AnalysisSpec::new(
        "a2",
        sheet.id.clone(),
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
            effect: curvebook_doc::PowerEffectSpec::Standardized(0.5),
            target_power: Some(0.80),
            ..Default::default()
        }),
    )
    .expect("spec");
    assert!(matches!(run_analysis_cancellable(&sheet, &pwr_spec, Some(&cancel)), Err(CancellableStatsError::Cancelled)));
    assert!(run_analysis_cancellable(&sheet, &pwr_spec, None).is_ok());

    // CB-1342: remaining 3 delegated families (regression, multivariate, survival) honor cancellation and match crate dispatchers.
    let xy_reg = xy_sheet("reg-xy", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[2.1, 3.9, 6.2, 7.8, 10.1, 12.0]);
    let pb_spec = AnalysisSpec::new("a-pb", xy_reg.id.clone(), AnalysisKind::PassingBablok(PassingBablokSpec::default())).expect("pb spec");
    assert!(matches!(run_analysis_cancellable(&xy_reg, &pb_spec, Some(&cancel)), Err(CancellableStatsError::Cancelled)));
    assert!(run_analysis_cancellable(&xy_reg, &pb_spec, None).is_ok());

    let mv_corr = col_sheet("mv-corr", &[("X", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("Y", &[2.0, 4.1, 5.9, 8.2, 9.8])]);
    let mv_spec = AnalysisSpec::new(
        "a-mv",
        mv_corr.id.clone(),
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: Some(CorrelationMethod::Pearson) }),
    )
    .expect("mv spec");
    assert!(matches!(run_analysis_cancellable(&mv_corr, &mv_spec, Some(&cancel)), Err(CancellableStatsError::Cancelled)));
    assert!(run_analysis_cancellable(&mv_corr, &mv_spec, None).is_ok());

    let surv_sheet = survival_sheet("surv-1", &[("C0", &[(1.0, true), (2.0, false), (3.0, true), (4.0, true)])]);
    let surv_spec = AnalysisSpec::new(
        "a-surv",
        surv_sheet.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    )
    .expect("surv spec");
    assert!(matches!(run_analysis_cancellable(&surv_sheet, &surv_spec, Some(&cancel)), Err(CancellableStatsError::Cancelled)));
    assert!(run_analysis_cancellable(&surv_sheet, &surv_spec, None).is_ok());
}

#[test]
fn unpaired_effect_size_r_squared_handles_extreme_t_stat_and_geom_ratio_bootstrap_uses_jacobian_and_ratio_se() {
    use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec};
    use curvebook_stats::two_group::welch_t_test;

    // |t_stat| > 1e154 overflows t_stat^2 -> r_squared must equal 1.0 (not NaN).
    let extreme_a = [1.0e160, 1.0e160 + 1.0, 1.0e160 - 1.0, 1.0e160 + 0.5];
    let extreme_b = [0.0, 1.0, -1.0, 0.5];
    let res_t = welch_t_test(&extreme_a, &extreme_b, true, ConfidenceLevel::DEFAULT_95).expect("extreme welch t");
    assert!(res_t.t_statistic.abs() > 1.0e154);
    assert_eq!(res_t.effect_sizes.r_squared, 1.0);

    // geom_ratio bootstrap distribution applies change-of-variables Jacobian 1/y and ratio-scale SE.
    let log_sheet = col_sheet("log-boot", &[("Treated", &[40.0, 52.0, 61.0, 48.0, 75.0, 88.0]), ("Control", &[5.0, 6.2, 4.8, 7.1, 5.5, 6.8])]);
    let log_res = run_kind(
        &log_sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::LognormalUnpairedT,
            bootstrap_ci: Some(BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 400, seed: 19 }),
            ..Default::default()
        }),
    )
    .expect("lognormal bootstrap");
    log_res.validate().expect("lognormal bootstrap ResultSheet must validate cleanly");
    let mean_dist = log_res.bootstrap_distributions.iter().find(|d| d.metric == "mean_diff").expect("mean_diff dist");
    let ratio_dist = log_res.bootstrap_distributions.iter().find(|d| d.metric == "geom_ratio").expect("geom_ratio dist");
    let expected_ratio_se = ratio_dist.estimate * mean_dist.bootstrap_se;
    assert!(
        (ratio_dist.bootstrap_se - expected_ratio_se).abs() <= 1e-12 * expected_ratio_se,
        "geom_ratio SE must be ratio-scale delta-method SE {}, got {} (log SE was {})",
        expected_ratio_se,
        ratio_dist.bootstrap_se,
        mean_dist.bootstrap_se
    );
    let peak = ratio_dist.density_points.iter().map(|&(_, d)| d).fold(0.0_f64, f64::max);
    assert!((peak - 1.0).abs() < 1e-12, "renormalized Jacobian peak must be 1.0, got {peak}");
    // Verify Jacobian ratio d_y / (d_x / y) is constant across all positive-density points.
    let mut ratios = Vec::new();
    for (&(x, dx), &(y, dy)) in mean_dist.density_points.iter().zip(ratio_dist.density_points.iter()) {
        assert!((y - x.exp()).abs() <= 1e-11 * y);
        if dx > 1e-4 {
            ratios.push(dy / (dx / y));
        }
    }
    assert!(ratios.len() >= 5);
    let ref_c = ratios[0];
    for c in &ratios {
        assert!((*c - ref_c).abs() <= 1e-10 * ref_c, "Jacobian proportionality violated: {c} vs {ref_c}");
    }
}
