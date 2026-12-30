//! Wave 2 (`L2` Stats) unit, analytical, and oracle reference parity tests for:
//! - Barnard's exact unconditional 2x2 test (`ContingencyMethod::BarnardExact`)
//!
//! Reference provenance (clean-room Decision D1):
//! - Suissa, S., & Shuster, J. J. (1985), *Journal of the Royal Statistical Society: Series A*, 148(4), 317–327
//!   (exact 2x2 unconditional nuisance maximization independently verified in both `R 4.5.2 (2025-10-31)`
//!   `stats::dbinom` + `stats::optimize` via `crates/stats/tests/reference/stats_extended_oracles.R` 2026-11-27
//!   and Python 3.13 stdlib `math` 2026-11-13).
//! - Boschloo (1970); Barnard (1945/1947) CSM convexity-symmetry-maximum ordering.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::common::{contingency_sheet, run_kind, scalar as scalar_by_key, tab_by_kind};
use crate::prelude::*;
use curvebook_doc::{AnalysisKind, ContingencyMethod, ContingencySpec, ResultTabKind};
use curvebook_stats::categorical::{BarnardOrdering, barnard_exact_2x2, barnard_exact_2x2_with_ordering, fisher_exact_2x2};

#[test]
fn barnard_exact_score_matches_exact_combinatorics() {
    let oracles = load_oracle("barnard_pb_mi.json", include_str!("../oracles/barnard_pb_mi.json"));
    let r1 = barnard_exact_2x2(3, 1, 1, 3).unwrap();
    let r2 = barnard_exact_2x2(1, 7, 6, 2).unwrap();
    let r3 = barnard_exact_2x2(14, 6, 5, 15).unwrap();
    for r in [&r1, &r2, &r3] {
        assert!(!r.used_asymptotic_fallback && r.ordering == BarnardOrdering::ScorePooled);
    }
    oracles.assert_assertion("barnard_exact_score_tables", "p_3_1_1_3", r1.p_value);
    oracles.assert_assertion("barnard_exact_score_tables", "pi_3_1_1_3", r1.nuisance_pi);
    oracles.assert_assertion("barnard_exact_score_tables", "p_1_7_6_2", r2.p_value);
    oracles.assert_assertion("barnard_exact_score_tables", "p_14_6_5_15", r3.p_value);
}

#[test]
fn barnard_exact_maximizes_over_skewed_nuisance_parameter_pi() {
    let oracles = load_oracle("barnard_pb_mi.json", include_str!("../oracles/barnard_pb_mi.json"));
    let r1 = barnard_exact_2x2(1, 19, 6, 14).unwrap();
    assert!(!r1.used_asymptotic_fallback);
    oracles.assert_assertion("barnard_exact_score_tables", "p_1_19_6_14", r1.p_value);
    oracles.assert_assertion("barnard_exact_score_tables", "pi_1_19_6_14", r1.nuisance_pi);

    let r2 = barnard_exact_2x2(3, 0, 0, 12).unwrap();
    assert!(!r2.used_asymptotic_fallback && r2.nuisance_pi < 0.35);
    oracles.assert_assertion("barnard_exact_score_tables", "p_3_0_0_12", r2.p_value);
}

#[test]
fn barnard_exact_orderings_symmetry_and_degenerate_tables() {
    let fisher_p = fisher_exact_2x2(1, 7, 6, 2).unwrap();
    let score = barnard_exact_2x2_with_ordering(1, 7, 6, 2, BarnardOrdering::ScorePooled).unwrap();
    let wald = barnard_exact_2x2_with_ordering(1, 7, 6, 2, BarnardOrdering::WaldUnpooled).unwrap();
    let boschloo = barnard_exact_2x2_with_ordering(1, 7, 6, 2, BarnardOrdering::Boschloo).unwrap();
    let csm = barnard_exact_2x2_with_ordering(1, 7, 6, 2, BarnardOrdering::Csm).unwrap();
    for r in [&score, &wald, &csm] {
        assert!(r.p_value > 0.0 && r.p_value < 0.05);
    }
    assert!(boschloo.p_value <= fisher_p + 1e-12);

    for (a, b, c, d, lbl) in [(6, 2, 1, 7, "row-swap invariance"), (7, 1, 2, 6, "column-complement invariance")] {
        assert_approx_eq(barnard_exact_2x2(a, b, c, d).unwrap().p_value, score.p_value, 1e-11, 1e-11, lbl);
    }
    for (a, b, c, d, lbl) in [(5, 0, 5, 0, "identical marginal proportions P = 1"), (0, 0, 5, 5, "empty group margin P = 1")] {
        assert_approx_eq(barnard_exact_2x2(a, b, c, d).unwrap().p_value, 1.0, 1e-12, 1e-12, lbl);
    }
}

#[test]
fn barnard_exact_result_sheet_and_table_caps() {
    let res = run_kind(
        &contingency_sheet("ct-barnard", &[&[14, 6], &[5, 15]]),
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::BarnardExact,
            compute_odds_and_risk_ratios: true,
            compute_sensitivity_specificity: true,
            compute_phi_and_cramers_v: true,
            expected_proportions: None,
            expected_input_mode: None,
            null_proportion: None,
            ..Default::default()
        }),
    )
    .unwrap();
    let oracles = load_oracle("barnard_pb_mi.json", include_str!("../oracles/barnard_pb_mi.json"));
    oracles.assert_assertion("barnard_exact_score_tables", "p_14_6_5_15", scalar_by_key(&res, "Barnard's exact P"));
    assert!((0.0..=1.0).contains(&scalar_by_key(&res, "Barnard nuisance pi")));
    assert!(scalar_by_key(&res, "Barnard Z-pooled").abs() > 2.5);
    assert_eq!(tab_by_kind(&res, ResultTabKind::MainSummary).row_labels[0], "Barnard's exact test");
    assert!(res.checklist.iter().any(|c| c.assumption.contains("Barnard")));

    assert!(matches!(
        run_kind(
            &contingency_sheet("ct-2x3", &[&[5, 6, 7], &[8, 7, 6]]),
            AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::BarnardExact, ..Default::default() })
        ),
        Err(StatsError::InvalidParameter { .. })
    ));
    let huge = barnard_exact_2x2(5_000, 5_000, 4_800, 5_200).unwrap();
    assert!(huge.used_asymptotic_fallback && huge.p_value.is_finite() && huge.p_value > 0.0 && huge.p_value < 0.05);
    assert!(matches!(barnard_exact_2x2(u64::MAX, 1, 1, 1), Err(StatsError::InvalidParameter { .. })));
    assert!(matches!(barnard_exact_2x2_with_ordering(44, 46, 46, 44, BarnardOrdering::Csm), Err(StatsError::InvalidParameter { .. })));
}
