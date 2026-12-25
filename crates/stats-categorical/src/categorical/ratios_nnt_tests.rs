use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::norm_two_sided_isf;

use super::super::contingency::{checked_table_margins, fisher_exact_2x2};
use super::{
    HypergeomMargins, NoncentralHypergeomCtx, StatsError, baptista_pike_or_ci, koopman_chi2_score, koopman_rr_ci, koopman_solve_lower,
    koopman_solve_lower_c_zero, koopman_solve_upper, koopman_solve_upper_a_zero, noncentral_hypergeom_lprime, noncentral_hypergeom_p,
    noncentral_hypergeom_p_and_mean_log_or, noncentral_hypergeom_p_and_mean_windowed, rd_lo_abs,
};

#[test]
fn koopman_extreme_boundary_cases_bracket_and_solve_score_to_zero() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let z2 = norm_two_sided_isf(conf.alpha()).unwrap().powi(2);

    assert!(koopman_rr_ci(0, 10, 0, 10, conf).is_none());
    assert!(koopman_rr_ci(0, 0, 5, 5, conf).is_none());
    assert!(koopman_rr_ci(5, 5, 0, 0, conf).is_none());

    let cases = [
        (14_u64, 6_u64, 5_u64, 15_u64),
        (10, 0, 5, 5),
        (5, 5, 10, 0),
        (10, 0, 10, 0),
        (1, 0, 1, 0),
        (0, 10, 5, 5),
        (0, 10_000_000, 5, 5),
        (0, 10, 10, 0),
        (9, 1, 0, 10),
        (10, 0, 0, 10),
        (1, 999, 0, 10),
        (1, 10_000_000_000, 1, 1),
        (1, 1, 1, 10_000_000_000),
        (1, 10_000_000_000, 1, 10_000_000_000),
    ];

    for (a, b, c, d) in cases {
        let (lo, hi) = koopman_rr_ci(a, b, c, d, conf).unwrap();
        assert!(lo >= 0.0 && lo < hi, "invalid interval ({lo}, {hi}) for ({a},{b},{c},{d})");
        if a == 0 {
            assert_eq!(lo, 0.0);
        } else {
            assert!(lo.is_finite() && lo > 0.0);
            let err_lo = koopman_chi2_score(a, b, c, d, z2, lo).abs();
            assert!(err_lo < 1e-7, "non-zero score at lo={lo}: {err_lo} for ({a},{b},{c},{d})");
        }
        if c == 0 {
            assert!(hi.is_infinite());
        } else {
            assert!(hi.is_finite());
            let err_hi = koopman_chi2_score(a, b, c, d, z2, hi).abs();
            assert!(err_hi < 1e-7, "non-zero score at hi={hi}: {err_hi} for ({a},{b},{c},{d})");
        }
        if a > 0 && c > 0 {
            let n1 = (a + b) as f64;
            let n2 = (c + d) as f64;
            let rr_pt = ((a as f64) / n1) / ((c as f64) / n2);
            assert!(lo < rr_pt && rr_pt < hi, "point estimate {rr_pt} outside ({lo}, {hi})");
        }
    }

    let (lo_all, hi_all) = koopman_rr_ci(10, 0, 10, 0, conf).unwrap();
    assert!((lo_all - 10.0 / (10.0 + z2)).abs() < 1e-9);
    assert!((hi_all - (10.0 + z2) / 10.0).abs() < 1e-9);

    let (lo_sep, hi_sep) = koopman_rr_ci(10, 0, 0, 10, conf).unwrap();
    assert!((lo_sep - (1.0 + 10.0 / z2)).abs() < 1e-9);
    assert!(hi_sep.is_infinite());
}

#[test]
fn koopman_published_reference_and_zero_cell_values() {
    let oracles = curvebook_testkit::oracle::CaseFile::from_json_str(
        "ratios_nnt_exact.json",
        include_str!("../../../stats/tests/oracles/ratios_nnt_exact.json"),
    )
    .unwrap();
    let conf_95 = ConfidenceLevel::DEFAULT_95;
    let conf_99 = ConfidenceLevel::PERCENT_99;
    let conf_9999 = ConfidenceLevel::from_percent(99.99).unwrap();

    // Koopman (1984), Biometrics 40:513-517, p. 516 example: x1=36/40, x2=16/80 (RR = 4.5).
    let (lo_36_95, hi_36_95) = koopman_rr_ci(36, 4, 16, 64, conf_95).unwrap();
    oracles.assert_case("koopman_1984_p516_95", &[("lo", lo_36_95.into()), ("hi", hi_36_95.into())]);

    let (lo_36_99, hi_36_99) = koopman_rr_ci(36, 4, 16, 64, conf_99).unwrap();
    oracles.assert_case("koopman_1984_p516_99", &[("lo", lo_36_99.into()), ("hi", hi_36_99.into())]);

    let (lo_16, hi_16) = koopman_rr_ci(16, 4, 2, 18, conf_95).unwrap();
    oracles.assert_case("koopman_16_4_2_18_95", &[("lo", lo_16.into()), ("hi", hi_16.into())]);

    // Zero-cell edge cases: a = 0 gives [0, upper], c = 0 gives [lower, +inf), symmetric under group swap.
    let a_zero_cases = [(0_u64, 10_u64, 5_u64, 5_u64, "hi_0_10_5_5"), (0, 15, 4, 11, "hi_0_15_4_11"), (0, 10, 10, 0, "hi_0_10_10_0")];
    for (a, b, c, d, name) in a_zero_cases {
        let (lo, hi) = koopman_rr_ci(a, b, c, d, conf_95).unwrap();
        assert_eq!(lo, 0.0);
        oracles.assert_assertion("koopman_zero_cell_a0_cases_95", name, hi);

        let (swap_lo, swap_hi) = koopman_rr_ci(c, d, a, b, conf_95).unwrap();
        assert!((swap_lo - 1.0 / hi).abs() < 1e-9, "swap_lo={swap_lo} expected={}", 1.0 / hi);
        assert!(swap_hi.is_infinite());
    }

    let (lo_9999, hi_9999) = koopman_rr_ci(0, 10, 10, 0, conf_9999).unwrap();
    assert_eq!(lo_9999, 0.0);
    oracles.assert_single("koopman_0_10_10_0_9999", hi_9999);

    let (lo_c0_a, hi_c0_a) = koopman_rr_ci(5, 5, 0, 10, conf_95).unwrap();
    assert!(hi_c0_a.is_infinite());

    let (lo_c0_b, hi_c0_b) = koopman_rr_ci(9, 1, 0, 10, conf_95).unwrap();
    assert!(hi_c0_b.is_infinite());
    oracles.assert_case("koopman_c0_cases_95", &[("lo_5_5_0_10", lo_c0_a.into()), ("lo_9_1_0_10", lo_c0_b.into())]);
}

#[test]
fn koopman_solvers_return_none_on_non_bracketing_scores() {
    assert!((koopman_solve_lower(&|phi| 0.5 - phi, 1.0).unwrap() - 0.5).abs() < 1e-9);
    assert!((koopman_solve_upper(&|phi| phi - 2.5, 1.0).unwrap() - 2.5).abs() < 1e-9);
    assert!((koopman_solve_lower_c_zero(&|phi| 0.25 - phi).unwrap() - 0.25).abs() < 1e-9);
    assert!((koopman_solve_upper_a_zero(&|phi| phi - 4.0).unwrap() - 4.0).abs() < 1e-9);

    for rr_bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(koopman_solve_lower(&|phi| 0.5 - phi, rr_bad).is_none());
        assert!(koopman_solve_upper(&|phi| phi - 2.5, rr_bad).is_none());
    }

    let always_neg = |_: f64| -1.0;
    let always_pos = |_: f64| 1.0;
    let unreachable_lo = |phi: f64| if phi < 1e-45 { 1.0 } else { -1.0 };
    let unreachable_hi = |phi: f64| if phi > 1e45 { 1.0 } else { -1.0 };

    assert!(koopman_solve_lower(&always_neg, 1.0).is_none());
    assert!(koopman_solve_lower(&always_pos, 1.0).is_none());
    assert!(koopman_solve_lower(&unreachable_lo, 1.0).is_none());

    assert!(koopman_solve_upper(&always_neg, 1.0).is_none());
    assert!(koopman_solve_upper(&always_pos, 1.0).is_none());
    assert!(koopman_solve_upper(&unreachable_hi, 1.0).is_none());

    assert!(koopman_solve_lower_c_zero(&always_neg).is_none());
    assert!(koopman_solve_lower_c_zero(&always_pos).is_none());
    assert!(koopman_solve_lower_c_zero(&unreachable_lo).is_none());

    assert!(koopman_solve_upper_a_zero(&always_neg).is_none());
    assert!(koopman_solve_upper_a_zero(&always_pos).is_none());
    assert!(koopman_solve_upper_a_zero(&unreachable_hi).is_none());
}

#[test]
fn koopman_solvers_return_none_on_non_finite_and_non_convergent_scores() {
    let lower_nan_mid = |phi: f64| {
        if phi < 0.4 {
            1.0
        } else if phi < 0.6 {
            f64::NAN
        } else {
            -1.0
        }
    };
    let upper_neginf_mid = |phi: f64| {
        if phi > 3.0 {
            1.0
        } else if phi > 1.5 {
            f64::NEG_INFINITY
        } else {
            -1.0
        }
    };
    let nan_inside_lo_bracket = |phi: f64| {
        if phi <= 0.5 {
            1.0
        } else if phi >= 1.0 {
            -1.0
        } else {
            f64::NAN
        }
    };
    let nan_inside_hi_bracket = |phi: f64| {
        if phi <= 1.0 {
            -1.0
        } else if phi >= 2.0 {
            1.0
        } else {
            f64::NAN
        }
    };

    assert!(koopman_solve_lower(&|_| f64::NAN, 1.0).is_none());
    assert!(koopman_solve_lower(&|phi| if phi < 0.6 { f64::INFINITY } else { -1.0 }, 1.0).is_none());
    assert!(koopman_solve_lower(&lower_nan_mid, 1.0).is_none());

    assert!(koopman_solve_upper(&|_| f64::NAN, 1.0).is_none());
    assert!(koopman_solve_upper(&|phi| if phi > 1.5 { f64::INFINITY } else { -1.0 }, 1.0).is_none());
    assert!(koopman_solve_upper(&upper_neginf_mid, 1.0).is_none());

    assert!(koopman_solve_lower_c_zero(&|phi| if phi >= 1.0 { f64::NAN } else { -1.0 }).is_none());
    assert!(koopman_solve_lower_c_zero(&|phi| if phi <= 0.6 { f64::INFINITY } else { -1.0 }).is_none());

    assert!(koopman_solve_upper_a_zero(&|phi| if phi <= 1.0 { f64::NAN } else { -1.0 }).is_none());
    assert!(koopman_solve_upper_a_zero(&|phi| if phi >= 1.5 { f64::INFINITY } else { -1.0 }).is_none());

    assert!(koopman_solve_lower(&nan_inside_lo_bracket, 1.0).is_none());
    assert!(koopman_solve_upper(&nan_inside_hi_bracket, 1.0).is_none());
    assert!(koopman_solve_lower_c_zero(&nan_inside_lo_bracket).is_none());
    assert!(koopman_solve_upper_a_zero(&nan_inside_hi_bracket).is_none());
}

#[test]
fn noncentral_hypergeom_and_table_margin_overflow_guards() {
    // Total overflow, total cap, span cap, invalid col sum, out-of-range cell, and bad OR.
    assert!(matches!(noncentral_hypergeom_p(1, u64::MAX, 1, 1, 1.0), Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_total", .. })));
    assert!(matches!(
        noncentral_hypergeom_p(1, 3_000_000, 3_000_000, 2, 1.0),
        Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_max_total", .. })
    ));
    assert!(matches!(
        noncentral_hypergeom_p(50_000, 200_000, 200_000, 200_000, 1.0),
        Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_max_span", .. })
    ));
    assert!(matches!(noncentral_hypergeom_p(1, 5, 5, 11, 1.0), Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_col1", .. })));
    assert!(matches!(noncentral_hypergeom_p(6, 5, 5, 6, 1.0), Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_cell", .. })));
    assert!(matches!(noncentral_hypergeom_p(2, 5, 5, 5, f64::NAN), Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_or", .. })));
    assert!(matches!(noncentral_hypergeom_p(2, 5, 5, 5, -1.0), Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_or", .. })));
    // Valid small case stays close to central hypergeometric p at OR = 1.0.
    let p_unit = noncentral_hypergeom_p(8, 10, 10, 10, 1.0).unwrap();
    let p_fisher = fisher_exact_2x2(8, 2, 2, 8).unwrap();
    assert!((p_unit - p_fisher).abs() < 1e-12);

    // Checked table margins reject row overflow, col overflow, table total overflow, and ragged rows.
    assert!(matches!(
        checked_table_margins(&[vec![u64::MAX, 1], vec![0, 0]]),
        Err(StatsError::InvalidParameter { name: "contingency_row_total", .. })
    ));
    assert!(matches!(
        checked_table_margins(&[vec![1_u64 << 63, 0], vec![1_u64 << 63, 0]]),
        Err(StatsError::InvalidParameter { name: "contingency_table_total", .. })
    ));
    assert!(matches!(
        checked_table_margins(&[vec![1_u64 << 63, 0], vec![0, 1_u64 << 63]]),
        Err(StatsError::InvalidParameter { name: "contingency_table_total", .. })
    ));
    assert!(matches!(checked_table_margins(&[vec![1, 2], vec![3]]), Err(StatsError::DimensionMismatch { expected: 2, actual: 1 })));
}

#[test]
fn baptista_pike_extreme_or_and_zero_cell_root_roundtrip() {
    let alpha = ConfidenceLevel::DEFAULT_95.alpha();
    let assert_inf_sup_bracket = |a: u64, r1: u64, r2: u64, c1: u64, lo: Option<f64>, hi: Option<f64>| {
        if let Some(l) = lo {
            let p_out = noncentral_hypergeom_p(a, r1, r2, c1, l * (1.0 - 1e-6)).unwrap();
            let p_in = noncentral_hypergeom_p(a, r1, r2, c1, l * (1.0 + 1e-6)).unwrap();
            assert!(p_out <= alpha + 1e-9 && p_in + 1e-9 >= alpha, "lower bound {l} not at threshold: p_out={p_out}, p_in={p_in}");
        }
        if let Some(h) = hi {
            let p_in = noncentral_hypergeom_p(a, r1, r2, c1, h * (1.0 - 1e-6)).unwrap();
            let p_out = noncentral_hypergeom_p(a, r1, r2, c1, h * (1.0 + 1e-6)).unwrap();
            assert!(p_in + 1e-9 >= alpha && p_out <= alpha + 1e-9, "upper bound {h} not at threshold: p_in={p_in}, p_out={p_out}");
        }
    };

    // Interior extreme tiny OR (`[[1, 1000], [1000, 1]]`): finite CI on {theta: p(theta) >= alpha}.
    let (lo_tiny, hi_tiny) = baptista_pike_or_ci(1, 1000, 1000, 1, ConfidenceLevel::DEFAULT_95).expect("interior tiny OR CI");
    assert!(lo_tiny > 0.0 && lo_tiny < 1e-6 && hi_tiny > 1e-6 && hi_tiny < 1.0, "got ({lo_tiny}, {hi_tiny})");
    assert_inf_sup_bracket(1, 1001, 1001, 1001, Some(lo_tiny), Some(hi_tiny));

    // Zero-cell upper boundary (`a == hi_x`): finite lower bound, infinite upper bound.
    let (lo_b0, hi_b0) = baptista_pike_or_ci(2, 0, 50, 50, ConfidenceLevel::DEFAULT_95).expect("b=0 CI");
    assert!(lo_b0 > 0.0 && hi_b0.is_infinite(), "got ({lo_b0}, {hi_b0})");
    assert_inf_sup_bracket(2, 2, 100, 52, Some(lo_b0), None);

    // Zero-cell lower boundary (`a == lo_x`): lower bound == 0.0, finite upper bound.
    let (lo_a0, hi_a0) = baptista_pike_or_ci(0, 50, 2, 100, ConfidenceLevel::DEFAULT_95).expect("a=0 CI");
    assert_eq!(lo_a0, 0.0);
    assert!(hi_a0.is_finite() && hi_a0 > 0.0);
    assert_inf_sup_bracket(0, 50, 102, 2, None, Some(hi_a0));

    // Explicit or_val == 0.0 handling in noncentral_hypergeom_p.
    assert_eq!(noncentral_hypergeom_p(0, 5, 5, 4, 0.0).unwrap(), 1.0);
    assert_eq!(noncentral_hypergeom_p(1, 5, 5, 4, 0.0).unwrap(), 0.0);

    // Balanced moderate table roundtrip.
    let (lo_bal, hi_bal) = baptista_pike_or_ci(10, 5, 3, 12, ConfidenceLevel::DEFAULT_95).expect("balanced CI");
    assert_inf_sup_bracket(10, 15, 15, 13, Some(lo_bal), Some(hi_bal));
}

#[test]
fn baptista_pike_windowed_matches_unwindowed_and_handles_large_spans_and_totals() {
    // 1. Direct windowed vs full-span summation parity on exact discrete boundary tables.
    for &(a, b, c, d, log_or) in &[(14_u64, 6_u64, 5_u64, 15_u64, 1.9_f64), (1, 1000, 1000, 1, -13.5), (5_000, 15_000, 10_000, 20_000, -0.45)] {
        let r1 = a + b;
        let r2 = c + d;
        let c1 = a + c;
        let lo = c1.saturating_sub(r2);
        let hi = r1.min(c1);
        let span = hi - lo + 1;
        let span_usize = usize::try_from(span).unwrap();
        let ctx = NoncentralHypergeomCtx { a_obs: a, margins: HypergeomMargins { r1, r2, c1 }, lo, hi, span, windowed: false };
        let (p_full, m_full) = noncentral_hypergeom_p_and_mean_log_or(ctx, span_usize, log_or).unwrap();
        let (p_win, m_win) = noncentral_hypergeom_p_and_mean_windowed(ctx, log_or, true).unwrap();
        assert!((p_full - p_win).abs() < 1e-11, "p mismatch: full={p_full} win={p_win}");
        assert!((m_full - m_win).abs() < 1e-9, "mean mismatch: full={m_full} win={m_win}");
    }

    // 2. Exceeding NONCENTRAL_HYPERGEOM_MAX_SPAN (100_000) with total <= 5_000_000:
    //    (50_000, 150_000, 150_000, 50_000) has span=200_001 and exact reciprocal symmetry.
    let (lo_sym, hi_sym) = baptista_pike_or_ci(50_000, 150_000, 150_000, 50_000, ConfidenceLevel::DEFAULT_95).unwrap();
    let (lo_flip, hi_flip) = baptista_pike_or_ci(150_000, 50_000, 50_000, 150_000, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!((lo_sym * hi_flip - 1.0).abs() < 1e-9 && (hi_sym * lo_flip - 1.0).abs() < 1e-9);
    assert!(lo_sym < 1.0 / 9.0 && 1.0 / 9.0 < hi_sym);

    // Verify exact conditional inf/sup bracket p(theta) crosses alpha at both roots on the span > 100_000 table.
    let alpha = ConfidenceLevel::DEFAULT_95.alpha();
    let sym_ctx = NoncentralHypergeomCtx {
        a_obs: 50_000,
        margins: HypergeomMargins { r1: 200_000, r2: 200_000, c1: 200_000 },
        lo: 0,
        hi: 200_000,
        span: 200_001,
        windowed: true,
    };
    let (p_lo_out, _) = noncentral_hypergeom_p_and_mean_windowed(sym_ctx, (lo_sym * (1.0 - 1e-6)).ln(), false).unwrap();
    let (p_lo_in, _) = noncentral_hypergeom_p_and_mean_windowed(sym_ctx, (lo_sym * (1.0 + 1e-6)).ln(), false).unwrap();
    let (p_hi_in, _) = noncentral_hypergeom_p_and_mean_windowed(sym_ctx, (hi_sym * (1.0 - 1e-6)).ln(), false).unwrap();
    let (p_hi_out, _) = noncentral_hypergeom_p_and_mean_windowed(sym_ctx, (hi_sym * (1.0 + 1e-6)).ln(), false).unwrap();
    assert!(p_lo_out <= alpha + 1e-9 && p_lo_in + 1e-9 >= alpha, "p_lo_out={p_lo_out}, p_lo_in={p_lo_in}");
    assert!(p_hi_in + 1e-9 >= alpha && p_hi_out <= alpha + 1e-9, "p_hi_in={p_hi_in}, p_hi_out={p_hi_out}");

    // 3. Asymmetric large-count table exceeding both MAX_TOTAL and MAX_SPAN (1M/3M/2M/12M, OR=2.0).
    let (lo_asym, hi_asym) = baptista_pike_or_ci(1_000_000, 3_000_000, 2_000_000, 12_000_000, ConfidenceLevel::DEFAULT_95).unwrap();
    let (lo_aflip, hi_aflip) = baptista_pike_or_ci(3_000_000, 1_000_000, 12_000_000, 2_000_000, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(lo_asym < 2.0 && 2.0 < hi_asym);
    assert!((lo_asym * hi_aflip - 1.0).abs() < 1e-8 && (hi_asym * lo_aflip - 1.0).abs() < 1e-8);

    // 4. Sparse / zero-cell large-total tables (> 5_000_000 total).
    let (lo_tiny_lg, hi_tiny_lg) = baptista_pike_or_ci(1, 10_000_000, 10_000_000, 1, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(lo_tiny_lg > 0.0 && lo_tiny_lg < 1e-13 && hi_tiny_lg > 1e-13 && hi_tiny_lg < 1e-4);
    let (lo_z0, hi_z0) = baptista_pike_or_ci(0, 10_000_000, 5, 10_000_000, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(lo_z0, 0.0);
    assert!(hi_z0.is_finite() && hi_z0 > 0.0);
    let (lo_zb, hi_zb) = baptista_pike_or_ci(5, 0, 10_000_000, 10_000_000, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(lo_zb > 0.0 && lo_zb.is_finite() && hi_zb.is_infinite());
}

#[test]
fn noncentral_hypergeom_extreme_tail_uses_relative_log_space_tolerance() {
    let oracles = curvebook_testkit::oracle::CaseFile::from_json_str(
        "ratios_nnt_exact.json",
        include_str!("../../../stats/tests/oracles/ratios_nnt_exact.json"),
    )
    .unwrap();
    let windowed_cases = [
        (40_u64, 40_u64, 40_u64, 40_u64, 1.0_f64, "p_40_or1_pub", "p_40_or1_win"),
        (35, 35, 35, 35, 0.5, "p_35_or05_pub", "p_35_or05_win"),
        (30, 30, 30, 30, 2.0, "p_30_or2_pub", "p_30_or2_win"),
    ];
    for (a, r1, r2, c1, or_val, pub_name, win_name) in windowed_cases {
        let p_pub = noncentral_hypergeom_p(a, r1, r2, c1, or_val).unwrap();
        let lo = c1.saturating_sub(r2);
        let hi = r1.min(c1);
        let span = hi - lo + 1;
        let span_usize = usize::try_from(span).unwrap();
        let ctx = NoncentralHypergeomCtx { a_obs: a, margins: HypergeomMargins { r1, r2, c1 }, lo, hi, span, windowed: false };
        let (p_log, m_log) = noncentral_hypergeom_p_and_mean_log_or(ctx, span_usize, or_val.ln()).unwrap();
        let (p_win, m_win) = noncentral_hypergeom_p_and_mean_windowed(ctx, or_val.ln(), true).unwrap();

        oracles.assert_assertion("noncentral_hypergeom_extreme_tails", pub_name, p_pub);
        oracles.assert_assertion("noncentral_hypergeom_extreme_tails", pub_name, p_log);
        oracles.assert_assertion("noncentral_hypergeom_extreme_tails", win_name, p_win);
        assert!((m_log - m_win).abs() < 1e-11, "mean mismatch: {m_log} vs {m_win}");
    }

    let p_40_half = noncentral_hypergeom_p(40, 40, 40, 40, 0.5).unwrap();
    let ctx_40 = NoncentralHypergeomCtx { a_obs: 40, margins: HypergeomMargins { r1: 40, r2: 40, c1: 40 }, lo: 0, hi: 40, span: 41, windowed: false };
    let (p_40_half_log, _) = noncentral_hypergeom_p_and_mean_log_or(ctx_40, 41, 0.5_f64.ln()).unwrap();
    oracles.assert_assertion("noncentral_hypergeom_extreme_tails", "p_40_or05_unwindowed", p_40_half);
    oracles.assert_assertion("noncentral_hypergeom_extreme_tails", "p_40_or05_unwindowed", p_40_half_log);

    // Exact unit-OR parity against Fisher's exact test even far below 1e-12.
    let p_fisher_40 = fisher_exact_2x2(40, 0, 0, 40).unwrap();
    let p_nchg_40 = noncentral_hypergeom_p(40, 40, 40, 40, 1.0).unwrap();
    assert!((p_nchg_40 - p_fisher_40).abs() <= 1e-11 * p_fisher_40, "nchg={p_nchg_40} fisher={p_fisher_40}");
}

#[test]
fn noncentral_hypergeom_lprime_matches_exact_harmonic_identities_and_monotonicity() {
    let margins = HypergeomMargins { r1: 10, r2: 10, c1: 10 };

    // At symmetric midpoint x = 5, all four digamma arguments equal 6 and cancel identically,
    // leaving l'(5) = log_or exactly.
    for log_or in [-2.25_f64, 0.0, 1.5] {
        let lp = noncentral_hypergeom_lprime(5.0, margins, log_or).unwrap();
        assert!((lp - log_or).abs() < 1e-14, "log_or={log_or}: got {lp}");
    }

    // At x = 3, log_or = 0: l'(3) = 2 * (psi(8) - psi(4)) = 2 * (1/4 + 1/5 + 1/6 + 1/7) = 319/210.
    let expected = 319.0 / 210.0;
    let lp3 = noncentral_hypergeom_lprime(3.0, margins, 0.0).unwrap();
    assert!((lp3 - expected).abs() < 1e-13, "got {lp3}, expected {expected}");

    // Shift linearity in log_or and strict concavity (decreasing in x).
    let lp3_shifted = noncentral_hypergeom_lprime(3.0, margins, 0.75).unwrap();
    assert!((lp3_shifted - (lp3 + 0.75)).abs() < 1e-14);
    let lp2 = noncentral_hypergeom_lprime(2.0, margins, 0.0).unwrap();
    let lp7 = noncentral_hypergeom_lprime(7.0, margins, 0.0).unwrap();
    assert!(lp2 > lp3 && lp3 > 0.0 && lp7 < 0.0);

    // Pole at x = -1 (digamma(0)) must return an error.
    assert!(noncentral_hypergeom_lprime(-1.0, margins, 0.0).is_err());
}

#[test]
fn rd_lo_abs_preserves_magnitude_and_enforces_positive_floor() {
    assert!((rd_lo_abs(0.25) - 0.25).abs() < 1e-15);
    assert!((rd_lo_abs(-0.25) - 0.25).abs() < 1e-15);
    assert!((rd_lo_abs(1.0) - 1.0).abs() < 1e-15);
    assert_eq!(rd_lo_abs(0.0), 1e-300);
    assert_eq!(rd_lo_abs(-1e-320), 1e-300);
    assert!(rd_lo_abs(0.0) > 0.0);
}

#[test]
fn baptista_pike_finds_outermost_accepted_root_across_non_monotone_jumps() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let alpha = conf.alpha();

    // CB-1583: non-monotone probability-ordering p(OR) produces an accepted outer island [6.5506, 6.5685]
    // below an inner crossing at 7.2357 for [[35, 26], [1, 35]].
    let (lo1, hi1) = baptista_pike_or_ci(35, 26, 1, 35, conf).expect("[[35,26],[1,35]] CI");
    assert!(lo1 < 6.56, "expected lower bound near 6.5506 (outermost accepted OR), got {lo1}");
    assert!(noncentral_hypergeom_p(35, 61, 36, 36, 6.56).unwrap() >= alpha);
    assert!(noncentral_hypergeom_p(35, 61, 36, 36, lo1 * (1.0 - 1e-5)).unwrap() < alpha);
    assert!(noncentral_hypergeom_p(35, 61, 36, 36, lo1 * (1.0 + 1e-5)).unwrap() >= alpha);
    assert!(noncentral_hypergeom_p(35, 61, 36, 36, hi1 * (1.0 + 1e-5)).unwrap() < alpha);

    // CB-1583: [[2, 23], [24, 24]] has an outer accepted island [0.43578, 0.43628] above the inner crossing at 0.41206.
    let (lo2, hi2) = baptista_pike_or_ci(2, 23, 24, 24, conf).expect("[[2,23],[24,24]] CI");
    assert!(hi2 > 0.436, "expected upper bound near 0.43628 (outermost accepted OR), got {hi2}");
    assert!(noncentral_hypergeom_p(2, 25, 48, 26, 0.436).unwrap() >= alpha);
    assert!(noncentral_hypergeom_p(2, 25, 48, 26, hi2 * (1.0 - 1e-5)).unwrap() >= alpha);
    assert!(noncentral_hypergeom_p(2, 25, 48, 26, hi2 * (1.0 + 1e-5)).unwrap() < alpha);
    assert!(noncentral_hypergeom_p(2, 25, 48, 26, lo2 * (1.0 - 1e-5)).unwrap() < alpha);
}
