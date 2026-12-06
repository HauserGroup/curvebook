#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! End-to-end `Session::execute` smoke pass for `R28.15`:
//! - `TwoGroupSpec::effective_alternative()` resolution (`two_tailed: false, alternative: None` ->
//!   invariant `Greater`), `LognormalWelchT`, `OneSampleRatioT`, and rank-test directional polarity
//!   (`CB-064`, respecting Brunner–Munzel's `p = P(A < B) + 0.5 * P(A = B)` convention).
//! - TOST equivalence boundary check (`CB-010`) through `Session::execute`.
//! - Design-faithful Monte Carlo bootstrap experimental-unit checks (`CB-078`) across paired
//!   Column, unmatched Grouped, row-matched Grouped RM, and Nested tables.

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, Cell, DataSheet, EquivalenceBoundsUnit, EquivalenceSpec, FactorialAnovaSpec, GroupedTable, NestedTable, RepeatedMeasuresDesign,
    ResultStatus, SubcolumnMode, TableArchetype, TwoGroupMethod, TwoGroupSpec,
};
use curvebook_math::ConfidenceLevel;
use curvebook_stats::lognormal::{lognormal_welch_t_test_with_alternative, one_sample_ratio_t_test_with_alternative};
use curvebook_stats::two_group::tost_unpaired_student;
use curvebook_testkit::assert_approx_eq;
use serde_json::json;

use crate::common::{col_sheet, ok_cmd, rs, run_analysis, session_with};

fn conf95() -> ConfidenceLevel {
    ConfidenceLevel::new(95.0).unwrap()
}

fn scalar(session: &curvebook_engine::Session, sheet_id: &str, key: &str) -> f64 {
    rs(session, sheet_id).lookup_scalar(key, None).unwrap_or_else(|| panic!("missing scalar `{key}` on `{sheet_id}`"))
}

#[test]
fn session_execute_effective_alternative_lognormal_welch_and_one_sample_ratio_t() {
    let a_high = [14.0, 16.5, 18.2, 20.1, 22.4, 25.0, 27.3];
    let b_low = [3.2, 4.1, 4.8, 5.5, 6.2, 7.0, 7.9];

    let mu0 = 2.5_f64;
    let ratio_high = [4.0, 4.8, 5.5, 6.2, 7.1, 8.0, 9.2];
    let ratio_reflected: Vec<f64> = ratio_high.iter().map(|&x| (mu0 * mu0) / x).collect();

    let mut session = session_with(
        "R28.15 LognormalWelchT and OneSampleRatioT",
        vec![
            col_sheet("ab", "A > B", &[("A", &a_high), ("B", &b_low)]),
            col_sheet("ba", "B < A", &[("B", &b_low), ("A", &a_high)]),
            col_sheet("r-hi", "Ratio High", &[("X", &ratio_high)]),
            col_sheet("r-lo", "Ratio Reflected", &[("X", &ratio_reflected)]),
        ],
    );

    // 1. Verify TwoGroupSpec::effective_alternative() directly and through Session::execute.
    let legacy_one_sided = TwoGroupSpec { method: TwoGroupMethod::LognormalWelchT, two_tailed: false, alternative: None, ..TwoGroupSpec::default() };
    assert_eq!(legacy_one_sided.effective_alternative(), AlternativeHypothesis::Greater);
    let legacy_two_sided = TwoGroupSpec { method: TwoGroupMethod::LognormalWelchT, two_tailed: true, alternative: None, ..TwoGroupSpec::default() };
    assert_eq!(legacy_two_sided.effective_alternative(), AlternativeHypothesis::TwoSided);
    let explicit_less = TwoGroupSpec {
        method: TwoGroupMethod::LognormalWelchT,
        two_tailed: true,
        alternative: Some(AlternativeHypothesis::Less),
        ..TwoGroupSpec::default()
    };
    assert_eq!(explicit_less.effective_alternative(), AlternativeHypothesis::Less);

    // 2. LognormalWelchT across TwoSided, Greater, Less, and legacy two_tailed: false on both (A,B) and (B,A).
    for (sheet_id, src, two_tailed, alt) in [
        ("lw-ab-two", "ab", true, Some(AlternativeHypothesis::TwoSided)),
        ("lw-ab-gt", "ab", false, Some(AlternativeHypothesis::Greater)),
        ("lw-ab-lt", "ab", false, Some(AlternativeHypothesis::Less)),
        ("lw-ab-leg", "ab", false, None),
        ("lw-ba-two", "ba", true, Some(AlternativeHypothesis::TwoSided)),
        ("lw-ba-gt", "ba", false, Some(AlternativeHypothesis::Greater)),
        ("lw-ba-lt", "ba", false, Some(AlternativeHypothesis::Less)),
        ("lw-ba-leg", "ba", false, None),
    ] {
        let spec = TwoGroupSpec { method: TwoGroupMethod::LognormalWelchT, two_tailed, alternative: alt, ..TwoGroupSpec::default() };
        run_analysis(&mut session, sheet_id, src, AnalysisKind::TwoGroupComparison(spec));
        assert_eq!(rs(&session, sheet_id).status, ResultStatus::UpToDate);
    }

    let p_ab_gt = scalar(&session, "lw-ab-gt", "PValue");
    let p_ab_lt = scalar(&session, "lw-ab-lt", "PValue");
    let p_ab_leg = scalar(&session, "lw-ab-leg", "PValue");
    let p_ba_gt = scalar(&session, "lw-ba-gt", "PValue");
    let p_ba_lt = scalar(&session, "lw-ba-lt", "PValue");
    let p_ba_leg = scalar(&session, "lw-ba-leg", "PValue");

    // Cross-check against direct stats kernel + group-swap symmetry + non-post-hoc legacy behavior.
    let ref_ab_gt = lognormal_welch_t_test_with_alternative(&a_high, &b_low, AlternativeHypothesis::Greater, conf95()).unwrap();
    let ref_ab_lt = lognormal_welch_t_test_with_alternative(&a_high, &b_low, AlternativeHypothesis::Less, conf95()).unwrap();
    assert_approx_eq(p_ab_gt, ref_ab_gt.p_value, 1e-12, 1e-12, "LognormalWelchT Session vs stats Greater");
    assert_approx_eq(p_ab_lt, ref_ab_lt.p_value, 1e-12, 1e-12, "LognormalWelchT Session vs stats Less");
    assert_approx_eq(p_ab_gt, p_ba_lt, 1e-12, 1e-12, "LognormalWelchT Greater(A,B) == Less(B,A)");
    assert_approx_eq(p_ab_lt, p_ba_gt, 1e-12, 1e-12, "LognormalWelchT Less(A,B) == Greater(B,A)");
    assert_approx_eq(p_ab_leg, p_ab_gt, 1e-12, 1e-12, "LognormalWelchT legacy two_tailed=false -> Greater on A>B");
    assert_approx_eq(p_ba_leg, p_ba_gt, 1e-12, 1e-12, "LognormalWelchT legacy two_tailed=false -> Greater on B<A");
    assert!(p_ab_gt < 0.01 && p_ba_leg > 0.99, "LognormalWelchT legacy one-sided must not flip post-hoc");

    // 3. OneSampleRatioT multiplicative reflection symmetry and effective_alternative() via Session::execute.
    for (sheet_id, src, two_tailed, alt) in [
        ("rt-hi-two", "r-hi", true, Some(AlternativeHypothesis::TwoSided)),
        ("rt-hi-gt", "r-hi", false, Some(AlternativeHypothesis::Greater)),
        ("rt-hi-lt", "r-hi", false, Some(AlternativeHypothesis::Less)),
        ("rt-hi-leg", "r-hi", false, None),
        ("rt-lo-two", "r-lo", true, Some(AlternativeHypothesis::TwoSided)),
        ("rt-lo-gt", "r-lo", false, Some(AlternativeHypothesis::Greater)),
        ("rt-lo-lt", "r-lo", false, Some(AlternativeHypothesis::Less)),
        ("rt-lo-leg", "r-lo", false, None),
    ] {
        let spec =
            TwoGroupSpec { method: TwoGroupMethod::OneSampleRatioT { hypothetical: mu0 }, two_tailed, alternative: alt, ..TwoGroupSpec::default() };
        run_analysis(&mut session, sheet_id, src, AnalysisKind::TwoGroupComparison(spec));
        assert_eq!(rs(&session, sheet_id).status, ResultStatus::UpToDate);
    }

    let r_hi_two = scalar(&session, "rt-hi-two", "PValue");
    let r_lo_two = scalar(&session, "rt-lo-two", "PValue");
    let r_hi_gt = scalar(&session, "rt-hi-gt", "PValue");
    let r_hi_lt = scalar(&session, "rt-hi-lt", "PValue");
    let r_lo_gt = scalar(&session, "rt-lo-gt", "PValue");
    let r_lo_lt = scalar(&session, "rt-lo-lt", "PValue");
    let r_lo_leg = scalar(&session, "rt-lo-leg", "PValue");

    let ref_ratio_gt = one_sample_ratio_t_test_with_alternative(&ratio_high, mu0, AlternativeHypothesis::Greater, conf95()).unwrap();
    assert_approx_eq(r_hi_gt, ref_ratio_gt.p_value, 1e-12, 1e-12, "OneSampleRatioT Session vs stats Greater");
    assert_approx_eq(r_hi_two, r_lo_two, 1e-12, 1e-12, "OneSampleRatioT multiplicative reflection TwoSided");
    assert_approx_eq(r_hi_gt, r_lo_lt, 1e-12, 1e-12, "OneSampleRatioT multiplicative reflection Greater <-> Less");
    assert_approx_eq(r_hi_lt, r_lo_gt, 1e-12, 1e-12, "OneSampleRatioT multiplicative reflection Less <-> Greater");
    assert_approx_eq(r_lo_leg, r_lo_gt, 1e-12, 1e-12, "OneSampleRatioT legacy two_tailed=false -> Greater on reflected");
    assert!(r_hi_gt < 0.01 && r_lo_leg > 0.99, "OneSampleRatioT legacy one-sided must not flip post-hoc");
}

#[test]
fn session_execute_rank_directional_polarity_and_tost_smoke() {
    // Overlapping separated groups so Brunner-Munzel asymptotic variance is strictly positive.
    let a_high = [12.0, 14.0, 15.0, 16.0, 18.0, 19.0, 21.0];
    let b_low = [4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 13.0];

    let mut session = session_with(
        "R28.15 Rank Polarity and TOST",
        vec![col_sheet("ab", "A > B", &[("A", &a_high), ("B", &b_low)]), col_sheet("ba", "B < A", &[("B", &b_low), ("A", &a_high)])],
    );

    // 1. Mann-Whitney U (FirstGreater) and Brunner-Munzel (SecondGreater: p = P(A < B) + 0.5*P(A = B)) via Session::execute.
    for (id, src, method, perm_p, alt) in [
        ("mw-ab-gt", "ab", TwoGroupMethod::MannWhitneyU, false, AlternativeHypothesis::Greater),
        ("mw-ab-lt", "ab", TwoGroupMethod::MannWhitneyU, false, AlternativeHypothesis::Less),
        ("mw-ba-lt", "ba", TwoGroupMethod::MannWhitneyU, false, AlternativeHypothesis::Less),
        ("bm-ab-gt", "ab", TwoGroupMethod::BrunnerMunzel, true, AlternativeHypothesis::Greater),
        ("bm-ab-lt", "ab", TwoGroupMethod::BrunnerMunzel, true, AlternativeHypothesis::Less),
        ("bm-ba-gt", "ba", TwoGroupMethod::BrunnerMunzel, true, AlternativeHypothesis::Greater),
        ("bm-ba-lt", "ba", TwoGroupMethod::BrunnerMunzel, true, AlternativeHypothesis::Less),
    ] {
        let spec = TwoGroupSpec {
            method,
            two_tailed: false,
            alternative: Some(alt),
            permutation_p: perm_p,
            permutation_count: if perm_p { Some(5_000) } else { None },
            permutation_seed: if perm_p { Some(2815) } else { None },
            ..TwoGroupSpec::default()
        };
        run_analysis(&mut session, id, src, AnalysisKind::TwoGroupComparison(spec));
        assert_eq!(rs(&session, id).status, ResultStatus::UpToDate);
    }

    assert!(scalar(&session, "mw-ab-gt", "PValue") < 0.01);
    assert!(scalar(&session, "mw-ab-lt", "PValue") > 0.99);
    assert_approx_eq(scalar(&session, "mw-ab-gt", "PValue"), scalar(&session, "mw-ba-lt", "PValue"), 1e-12, 1e-12, "MW swap");

    // Brunner-Munzel polarity: when A > B, p = P(A < B) + 0.5*P(A = B) < 0.5, so Less rejects and Greater is > 0.5.
    let bm_ab_gt = scalar(&session, "bm-ab-gt", "PValue");
    let bm_ab_lt = scalar(&session, "bm-ab-lt", "PValue");
    let bm_ba_gt = scalar(&session, "bm-ba-gt", "PValue");
    let bm_ba_lt = scalar(&session, "bm-ba-lt", "PValue");
    assert!(bm_ab_lt < 0.05 && bm_ab_gt > 0.95, "BM polarity on A > B: lt={bm_ab_lt}, gt={bm_ab_gt}");
    assert_approx_eq(bm_ab_gt, bm_ba_lt, 1e-12, 1e-12, "BM Greater(A,B) == Less(B,A)");
    assert_approx_eq(bm_ab_lt, bm_ba_gt, 1e-12, 1e-12, "BM Less(A,B) == Greater(B,A)");

    // 2. TOST standardized equivalence smoke pass through Session::execute (CB-010).
    let g1 = [10.0, 10.4, 9.8, 10.2, 10.1, 9.9, 10.3, 9.7, 10.0, 10.2];
    let g2 = [10.1, 10.3, 9.9, 10.0, 10.2, 9.8, 10.4, 9.9, 10.1, 10.0];
    let mut tost_session = session_with("R28.15 TOST Smoke", vec![col_sheet("eq", "Equiv", &[("A", &g1), ("B", &g2)])]);
    let eq_spec = EquivalenceSpec { lower: -0.5, upper: 0.5, unit: EquivalenceBoundsUnit::Standardized };
    let tg_tost = TwoGroupSpec { method: TwoGroupMethod::UnpairedT, equivalence: Some(eq_spec), ..TwoGroupSpec::default() };
    run_analysis(&mut tost_session, "res-tost", "eq", AnalysisKind::TwoGroupComparison(tg_tost));
    let expected_tost = tost_unpaired_student(&g1, &g2, eq_spec, conf95()).unwrap();
    assert_approx_eq(scalar(&tost_session, "res-tost", "TostPValue"), expected_tost.p_tost, 1e-12, 1e-12, "TOST Session vs stats");
}

#[test]
fn session_execute_bootstrap_experimental_units_cb078() {
    // 1. Paired Column table: large between-subject baseline spread with tiny constant +2.0 shift.
    let a_pair = [100.0, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0];
    let b_pair = [102.1, 202.0, 301.9, 402.1, 502.0, 601.9, 702.0, 802.1];

    // 2. Unmatched Grouped 2-way table (3 row levels x 2 column groups x 4 replicates).
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 3).unwrap();
    grp.row_titles = vec![String::from("Low"), String::from("Mid"), String::from("High")];
    for (g_idx, title) in ["Ctrl", "Drug"].iter().enumerate() {
        grp.data_sets[g_idx].title = (*title).to_owned();
        for (r_idx, base) in [10.0, 50.0, 90.0].iter().enumerate() {
            for (rep, jitter) in [-0.2, 0.0, 0.1, 0.3].iter().enumerate() {
                grp.data_sets[g_idx].cells[r_idx][rep] = Cell::number(base + (g_idx as f64) * 2.0 + jitter);
            }
        }
    }

    // 3. Row-factor-matched Grouped RM table (2 groups x 4 subjects x 3 repeated timepoints).
    let mut grp_rm = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 3).unwrap();
    grp_rm.row_titles = vec![String::from("T0"), String::from("T1"), String::from("T2")];
    for g_idx in 0..2 {
        grp_rm.data_sets[g_idx].title = format!("Arm{g_idx}");
        for subj in 0..4 {
            let subj_base = 50.0 * ((subj + 1) as f64);
            for (r_idx, delta) in [0.0, 5.0, 10.0].iter().enumerate() {
                grp_rm.data_sets[g_idx].cells[r_idx][subj] = Cell::number(subj_base + delta + (g_idx as f64) * 3.0);
            }
        }
    }

    // 4. Nested table: 2 groups x 4 biological units x 3 technical replicates.
    // Technical replicates within each unit are nearly identical while biological units vary widely.
    let mut nt = NestedTable::new(2, 4, 3).unwrap();
    nt.groups[0].title = String::from("Control");
    nt.groups[1].title = String::from("Treated");
    let unit_means = [[10.0, 20.0, 30.0, 40.0], [12.0, 22.0, 32.0, 42.0]];
    for (g_idx, grp_col) in nt.groups.iter_mut().enumerate() {
        for r in 0..3 {
            for u in 0..4 {
                grp_col.cells[r][u] = Cell::number(unit_means[g_idx][u] + (r as f64) * 0.05);
            }
        }
    }

    let mut session = session_with(
        "R28.15 CB-078 Bootstrap Units",
        vec![
            col_sheet("pair", "Paired", &[("A", &a_pair), ("B", &b_pair)]),
            DataSheet::new("grp-2w", "Grouped 2W", TableArchetype::Grouped(grp)).unwrap(),
            DataSheet::new("grp-rm", "Grouped RM", TableArchetype::Grouped(grp_rm)).unwrap(),
            DataSheet::new("nest", "Nested", TableArchetype::Nested(nt)).unwrap(),
        ],
    );

    // Paired Column bootstrap preserves subject pairing.
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "res-pair", "source_sheet_id": "pair", "kind": "paired_t" }));
    ok_cmd(
        &mut session,
        "stats.run",
        json!({
            "sheet_id": "mc-pair",
            "source_sheet_id": "pair",
            "kind": "monte_carlo",
            "downstream_result_sheet_id": "res-pair",
            "iterations": 50,
            "seed": 2815,
            "tracked_scalars": [{ "label": "t_stat", "result_sheet_id": "res-pair", "parameter_key": "t" }],
            "hit_rules": [{ "scalar_index": 0, "op": "LessThan", "threshold": -10.0 }]
        }),
    );
    let mc_pair = rs(&session, "mc-pair");
    assert_eq!(mc_pair.status, ResultStatus::UpToDate);
    assert_eq!(scalar(&session, "mc-pair", "HitRate"), 1.0, "paired bootstrap must preserve within-subject pairing");
    assert!(
        mc_pair.checklist.iter().any(|c| c.assumption == "Bootstrap resampling unit"
            && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("Paired subject rows")))
    );

    // Unmatched Grouped two-way ANOVA resamples within-cell replicates, preserving all row factor levels.
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "res-2w", "source_sheet_id": "grp-2w", "kind": "two_way_anova" }));
    ok_cmd(
        &mut session,
        "stats.run",
        json!({
            "sheet_id": "mc-2w",
            "source_sheet_id": "grp-2w",
            "kind": "monte_carlo",
            "downstream_result_sheet_id": "res-2w",
            "iterations": 50,
            "seed": 2816,
            "tracked_scalars": [{ "label": "RowF", "result_sheet_id": "res-2w", "parameter_key": "Row Factor: F" }],
            "hit_rules": [{ "scalar_index": 0, "op": "GreaterThan", "threshold": 500.0 }]
        }),
    );
    assert_eq!(rs(&session, "mc-2w").status, ResultStatus::UpToDate);
    assert_eq!(scalar(&session, "mc-2w", "HitRate"), 1.0, "within-cell bootstrap must preserve all row factor levels");

    // Row-factor-matched Grouped RM ANOVA resamples whole subject subcolumns.
    run_analysis(
        &mut session,
        "res-rm",
        "grp-rm",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            ..FactorialAnovaSpec::default()
        }),
    );
    ok_cmd(
        &mut session,
        "stats.run",
        json!({
            "sheet_id": "mc-rm",
            "source_sheet_id": "grp-rm",
            "kind": "monte_carlo",
            "downstream_result_sheet_id": "res-rm",
            "iterations": 25,
            "seed": 2817
        }),
    );
    let mc_rm = rs(&session, "mc-rm");
    assert_eq!(mc_rm.status, ResultStatus::UpToDate);
    assert!(
        mc_rm.checklist.iter().any(
            |c| c.assumption == "Bootstrap resampling unit" && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("Row-matched subjects"))
        )
    );

    // Nested table resamples biological units then replicates (two-stage bootstrap).
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "res-nest", "source_sheet_id": "nest", "kind": "nested_t" }));
    ok_cmd(
        &mut session,
        "stats.run",
        json!({
            "sheet_id": "mc-nest",
            "source_sheet_id": "nest",
            "kind": "monte_carlo",
            "downstream_result_sheet_id": "res-nest",
            "iterations": 30,
            "seed": 2818
        }),
    );
    let mc_nest = rs(&session, "mc-nest");
    assert_eq!(mc_nest.status, ResultStatus::UpToDate);
    assert!(
        mc_nest.checklist.iter().any(|c| c.assumption == "Bootstrap resampling unit"
            && c.diagnostic_metric.as_deref().is_some_and(|m| m.to_ascii_lowercase().contains("nested")))
    );
}
