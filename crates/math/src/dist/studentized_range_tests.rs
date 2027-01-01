use super::{
    gaussian_range_ln_sf, gaussian_range_sf, integrate_over_chi_scale_ln_sf, integrate_over_chi_scale_tail, max_studentized_range_cdf,
    max_studentized_range_isf, max_studentized_range_sf, studentized_range_cdf, studentized_range_isf, studentized_range_ln_sf,
    studentized_range_ppf, studentized_range_sf,
};
use crate::dist::core::student_t_two_sided_p;
use crate::dist::dunnett::dunnett_two_sided_p_loadings;

#[test]
fn quadrature_k2_matches_exact_sqrt2_student_t_to_12_plus_digits() {
    // Test the full 2D quadrature engine directly on k = 2 (bypassing the k == 2 fast-path)
    // against exact sqrt(2) * |t_{df}| across integer, fractional, and deep-tail inputs.
    for &df in &[1.5, 4.0, 12.7, 60.0] {
        for &q in &[1.2, 3.5, 6.0, 12.0] {
            let quad_sf = integrate_over_chi_scale_tail(df, 0.5 * q * q, |u| gaussian_range_sf(q * u, 2)).unwrap();
            let exact_sf = student_t_two_sided_p(q * std::f64::consts::FRAC_1_SQRT_2, df).unwrap();
            assert!((quad_sf - exact_sf).abs() <= 1e-11 * exact_sf, "df={df}, q={q}: quad={quad_sf:.15e} vs exact={exact_sf:.15e}");
        }
    }

    // Verify extreme Gaussian upper tail w = 24.0 on k = 3 (saddle point z_* = -12 < -10):
    // P(Z_{(3)} - Z_{(1)} > w) ~ 3 * erfc(w / 2) = 3 * erfc(12) to > 12 digits!
    let sf_w24 = studentized_range_sf(24.0, 3, f64::INFINITY).unwrap();
    let asymp_w24 = 3.0 * crate::special::erfc(12.0);
    assert!((sf_w24 - asymp_w24).abs() <= 1e-11 * asymp_w24, "w=24: {sf_w24:.15e} vs {asymp_w24:.15e}");
}

fn input_df_or_inf(case: &curvebook_testkit::oracle::Case, file: &str) -> f64 {
    let val = case.input_value(file, "df").unwrap();
    if val.is_null() { f64::INFINITY } else { case.input_f64(file, "df").unwrap() }
}

#[test]
fn hsd_critical_values_match_harter_and_copenhaver_holland_tables() {
    let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
        "crates/math/tests/oracles/published_tables.json",
        include_str!("../../tests/oracles/published_tables.json"),
    )
    .unwrap();

    for case_id in ["harter_1960_k3_df10_alpha05", "harter_1960_k5_df20_alpha05", "harter_1960_k10_dfinf_alpha01"] {
        let case = cf.case(case_id).unwrap();
        let alpha = case.input_f64(&cf.file, "alpha").unwrap();
        let k = usize::try_from(case.input_i64(&cf.file, "k").unwrap()).unwrap();
        let df = input_df_or_inf(case, &cf.file);
        let q = studentized_range_isf(alpha, k, df).unwrap();
        cf.assert_single(case_id, q);
        if case_id == "harter_1960_k10_dfinf_alpha01" {
            let adaptive_cdf = crate::quad::integrate_adaptive(
                |z| 10.0 * crate::dist::core::norm_pdf(z) * super::normal_interval_prob(z, z + q).powi(9),
                -10.0,
                6.0,
                crate::quad::QuadOptions { abs_tol: 1e-14, rel_tol: 1e-13, max_subdivisions: 512 },
            )
            .unwrap();
            assert!(((1.0 - adaptive_cdf) - 0.01).abs() < 1e-11, "adaptive sf = {}", 1.0 - adaptive_cdf);
        }
    }

    // Large group count k = 200 (per statistics-implementation.md §1.1: 2 <= k <= 200):
    let q_200_60 = studentized_range_isf(0.05, 200, 60.0).unwrap();
    let sf_back = studentized_range_sf(q_200_60, 200, 60.0).unwrap();
    assert!((sf_back - 0.05).abs() < 1e-10, "k=200 roundtrip: q={q_200_60}, sf={sf_back}");
    let cdf_back = studentized_range_cdf(q_200_60, 200, 60.0).unwrap();
    assert!(((cdf_back + sf_back) - 1.0).abs() < 1e-10);
}

#[test]
fn copenhaver_holland_1988_published_tables_and_sugar_cane_example() {
    let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
        "crates/math/tests/oracles/published_tables.json",
        include_str!("../../tests/oracles/published_tables.json"),
    )
    .unwrap();

    let table_cases = [
        "copenhaver_holland_1988_t1_r2_c3_df5",
        "copenhaver_holland_1988_t1_r2_c3_df10",
        "copenhaver_holland_1988_t1_r2_c3_df20",
        "copenhaver_holland_1988_t1_r2_c3_df60",
        "copenhaver_holland_1988_t1_r2_c3_dfinf",
        "copenhaver_holland_1988_t1_r3_c4_df15",
        "copenhaver_holland_1988_t1_r4_c5_df20",
        "copenhaver_holland_1988_t1_r5_c6_df40",
        "copenhaver_holland_1988_t1_r10_c10_df120",
        "copenhaver_holland_1988_t1_r20_c20_dfinf",
        "copenhaver_holland_1988_t2_r2_c3_df5",
        "copenhaver_holland_1988_t2_r2_c3_df10",
        "copenhaver_holland_1988_t2_r2_c3_df20",
        "copenhaver_holland_1988_t2_r2_c3_dfinf",
        "copenhaver_holland_1988_t2_r3_c3_df15",
        "copenhaver_holland_1988_t2_r4_c4_df20",
        "copenhaver_holland_1988_t2_r6_c5_df60",
        "copenhaver_holland_1988_t2_r10_c8_df120",
        "copenhaver_holland_1988_t2_r20_c20_dfinf",
    ];
    for case_id in table_cases {
        let case = cf.case(case_id).unwrap();
        let alpha = case.input_f64(&cf.file, "alpha").unwrap();
        let r = usize::try_from(case.input_i64(&cf.file, "r").unwrap()).unwrap();
        let c = usize::try_from(case.input_i64(&cf.file, "c").unwrap()).unwrap();
        let df = input_df_or_inf(case, &cf.file);
        let q = max_studentized_range_isf(alpha, r, c, df).unwrap();
        cf.assert_single(case_id, q);
    }

    // Section 3 (p. 11) identity: when c = 2, max_{1..=r} Q_i / sqrt(2) follows the Studentized
    // maximum modulus distribution |T|_{r, df} with zero off-diagonal correlations (Dunnett lambda = 0).
    for &(r, df, q) in &[(4_usize, 18.0_f64, 3.6_f64), (6_usize, f64::INFINITY, 4.1_f64)] {
        let sf_q = max_studentized_range_sf(q, r, 2, df).unwrap();
        let sf_smm = dunnett_two_sided_p_loadings(q * std::f64::consts::FRAC_1_SQRT_2, df, &vec![0.0; r]).unwrap();
        assert!((sf_q - sf_smm).abs() < 1e-11, "SMM identity r={r}, df={df}: {sf_q} vs {sf_smm}");
        let cdf_q = max_studentized_range_cdf(q, r, 2, df).unwrap();
        assert!(((cdf_q + sf_q) - 1.0).abs() < 1e-12);
    }

    // Section 5 (p. 14) Cochran & Cox (1957) 3x3 sugar cane randomized-block example (4 blocks):
    for case_id in ["copenhaver_holland_1988_sugar_cane_alpha05", "copenhaver_holland_1988_sugar_cane_alpha10"] {
        let case = cf.case(case_id).unwrap();
        let alpha = case.input_f64(&cf.file, "alpha").unwrap();
        let r = usize::try_from(case.input_i64(&cf.file, "r").unwrap()).unwrap();
        let c = usize::try_from(case.input_i64(&cf.file, "c").unwrap()).unwrap();
        let df = case.input_f64(&cf.file, "df").unwrap();
        let se = case.input_f64(&cf.file, "se").unwrap();
        let rhs = se * max_studentized_range_isf(alpha, r, c, df).unwrap();
        cf.assert_single(case_id, rhs);
    }
}

#[test]
fn ln_sf_quadrature_matches_linear_sf_and_resolves_deep_underflow_without_bonferroni_bias() {
    let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
        "crates/math/tests/oracles/math_src_oracles.json",
        include_str!("../../tests/oracles/math_src_oracles.json"),
    )
    .unwrap();

    // Direct cross-check on (q = 60, k = 50, df = 5): log-space quadrature agrees with linear sf.ln()
    // and lies ~2.98 log-units (~19.7x) below the loose Bonferroni upper bound.
    let c1 = cf.case("studentized_range_ln_sf_q60_k50_df5").unwrap();
    let lsf_60 = studentized_range_ln_sf(
        c1.input_f64(&cf.file, "q").unwrap(),
        usize::try_from(c1.input_i64(&cf.file, "k").unwrap()).unwrap(),
        input_df_or_inf(c1, &cf.file),
    )
    .unwrap();
    let quad_ln_60 = integrate_over_chi_scale_ln_sf(60.0, 50, 5.0).unwrap();
    cf.assert_single("studentized_range_ln_sf_q60_k50_df5", lsf_60);
    assert!((quad_ln_60 - lsf_60).abs() < 1e-10, "quad_ln_60={quad_ln_60} vs lsf_60={lsf_60}");

    // Deep underflow on finite df = 5 (q = 1e80 -> sf = 0.0 in f64):
    assert_eq!(studentized_range_sf(1e80, 50, 5.0).unwrap(), 0.0);
    let c2 = cf.case("studentized_range_ln_sf_q1e80_k50_df5").unwrap();
    let lsf_1e80 = studentized_range_ln_sf(
        c2.input_f64(&cf.file, "q").unwrap(),
        usize::try_from(c2.input_i64(&cf.file, "k").unwrap()).unwrap(),
        input_df_or_inf(c2, &cf.file),
    )
    .unwrap();
    let bonf_1e80 = (1225.0_f64).ln() + crate::dist::core::student_t_ln_two_sided_p(1e80 * std::f64::consts::FRAC_1_SQRT_2, 5.0).unwrap();
    cf.assert_single("studentized_range_ln_sf_q1e80_k50_df5", lsf_1e80);
    assert!(bonf_1e80 - lsf_1e80 > 2.95 && bonf_1e80 - lsf_1e80 < 3.00, "gap = {}", bonf_1e80 - lsf_1e80);

    // Deep Gaussian range tail (q = 60, k = 50, df = inf, where sf ~ e^{-896.86} underflows f64):
    assert_eq!(studentized_range_sf(60.0, 50, f64::INFINITY).unwrap(), 0.0);
    let c3 = cf.case("studentized_range_ln_sf_q60_k50_dfinf").unwrap();
    let lsf_inf = studentized_range_ln_sf(
        c3.input_f64(&cf.file, "q").unwrap(),
        usize::try_from(c3.input_i64(&cf.file, "k").unwrap()).unwrap(),
        input_df_or_inf(c3, &cf.file),
    )
    .unwrap();
    let g_ln = gaussian_range_ln_sf(60.0, 50);
    assert_eq!(lsf_inf, g_ln);
    cf.assert_single("studentized_range_ln_sf_q60_k50_dfinf", lsf_inf);
}

fn assert_batch_matches_scalar(qs: &[f64], r: usize, c: usize, df: f64) {
    let batched = super::max_studentized_range_sf_batch(qs, r, c, df).unwrap();
    assert_eq!(batched.len(), qs.len());
    if r == 1 {
        assert_eq!(super::studentized_range_sf_batch(qs, c, df).unwrap(), batched);
    }
    for (&q, &p_batch) in qs.iter().zip(batched.iter()) {
        let p_scalar = max_studentized_range_sf(q, r, c, df).unwrap();
        assert!(p_batch.is_finite() && (0.0..=1.0).contains(&p_batch), "r={r} c={c} df={df} q={q}: bad p_batch={p_batch}");
        if q <= 0.0 {
            assert_eq!(p_batch, 1.0, "q <= 0 must be exact 1.0");
        } else if q.is_infinite() {
            assert_eq!(p_batch, 0.0, "q = +inf must be exact 0.0");
        } else if p_scalar == 0.0 {
            assert!(p_batch <= 1e-300, "r={r} c={c} df={df} q={q}: p_scalar=0 vs p_batch={p_batch:e}");
        } else {
            let abs_err = (p_batch - p_scalar).abs();
            let tol = 1e-14_f64.max(1e-11 * p_scalar);
            assert!(
                abs_err <= tol,
                "r={r} c={c} df={df} q={q}: batch={p_batch:.16e} vs scalar={p_scalar:.16e} (abs={abs_err:.3e}, rel={:.3e})",
                abs_err / p_scalar
            );
        }
    }
}

#[test]
fn issue_82_batched_validation_and_cache_extension() {
    use super::{StudentizedRangeCache, max_studentized_range_sf_batch, studentized_range_sf_batch};
    use crate::error::MathError;

    // Parameter validation errors: c = 1, r = 0, invalid df, NaN in qs.
    assert!(matches!(max_studentized_range_sf_batch(&[2.0], 1, 1, 10.0), Err(MathError::InvalidParameter { name: "c", .. })));
    assert!(matches!(max_studentized_range_sf_batch(&[], 1, 1, 10.0), Err(MathError::InvalidParameter { name: "c", .. })));
    assert!(matches!(studentized_range_sf_batch(&[2.0], 1, 10.0), Err(MathError::InvalidParameter { name: "k", .. })));
    assert!(matches!(max_studentized_range_sf_batch(&[2.0], 0, 3, 10.0), Err(MathError::InvalidParameter { name: "r", .. })));
    assert!(matches!(max_studentized_range_sf_batch(&[2.0], 2, 3, 0.0), Err(MathError::InvalidParameter { name: "df", .. })));
    assert!(matches!(max_studentized_range_sf_batch(&[2.0], 2, 3, -5.0), Err(MathError::InvalidParameter { name: "df", .. })));
    assert!(matches!(max_studentized_range_sf_batch(&[2.0], 2, 3, f64::NAN), Err(MathError::InvalidParameter { name: "df", .. })));
    assert!(matches!(max_studentized_range_sf_batch(&[0.0, 3.0, f64::NAN, 5.0], 2, 4, 20.0), Err(MathError::DomainError { name: "q", .. })));
    assert!(max_studentized_range_sf_batch(&[], 2, 4, 20.0).unwrap().is_empty());

    // Small-batch df = +inf direct path (<= 12 points).
    let qs_small_inf = [0.0, 2.5, 5.0, 12.0, f64::INFINITY];
    let batch_small_inf = max_studentized_range_sf_batch(&qs_small_inf, 2, 12, f64::INFINITY).unwrap();
    for (&q, &p_batch) in qs_small_inf.iter().zip(batch_small_inf.iter()) {
        assert_eq!(p_batch.to_bits(), max_studentized_range_sf(q, 2, 12, f64::INFINITY).unwrap().to_bits(), "small df=inf q={q}");
    }

    // Incremental cache extension: query small q first, then larger q later on the same cache.
    let mut cache = StudentizedRangeCache::new();
    let p_lo = cache.max_sf(3.2, 2, 12, 30.0).unwrap();
    let p_hi = cache.max_sf(18.5, 2, 12, 30.0).unwrap();
    let s_lo = max_studentized_range_sf(3.2, 2, 12, 30.0).unwrap();
    let s_hi = max_studentized_range_sf(18.5, 2, 12, 30.0).unwrap();
    assert!((p_lo - s_lo).abs() <= 1e-14_f64.max(1e-11 * s_lo));
    assert!((p_hi - s_hi).abs() <= 1e-14_f64.max(1e-11 * s_hi));
}

#[test]
fn issue_82_batched_matches_scalar_across_edge_cases_and_parameter_regimes() {
    let qs_unsorted: &[f64] = &[
        f64::INFINITY,
        0.0,
        -2.5,
        f64::NEG_INFINITY,
        1e-9,
        0.15,
        1.2,
        2.8,
        4.5,
        4.5, // exact duplicate
        6.5,
        9.0,
        14.0,
        22.0,
        40.0,
        80.0,
        5_000.0,
        1e160,
    ];

    let configs: &[(usize, usize, f64)] = &[
        (1, 2, 1.5),
        (1, 2, 20.0),
        (1, 2, f64::INFINITY),
        (4, 2, 1.5),
        (4, 2, 18.0),
        (48, 2, 192.0),
        (6, 2, f64::INFINITY),
        (1, 3, 0.8),
        (1, 3, 1.99),
        (1, 3, 2.0),
        (1, 3, 2.01),
        (1, 3, 2.99),
        (1, 3, 3.0),
        (1, 3, 3.01),
        (1, 3, 10.0),
        (1, 3, 1e5),
        (1, 3, 1e8),
        (1, 3, f64::INFINITY),
        (2, 5, 12.7),
        (3, 10, 40.0),
        (2, 48, 192.0),
        (2, 48, f64::INFINITY),
        (1, 200, 60.0),
    ];

    for &(r, c, df) in configs {
        assert_batch_matches_scalar(qs_unsorted, r, c, df);
    }

    // Large group count c = 70_000 (verifying rigorous lower-saturation cutoff w_lo(c)).
    assert_batch_matches_scalar(&[0.0, 2.0, 5.0, 8.5, 11.0, 18.0, f64::INFINITY], 1, 70_000, 10.0);
}

fn assert_table_contiguous_and_bounded(table: &super::GaussianRangeTable) {
    assert!(!table.panels.is_empty(), "expected at least one panel");
    assert!(table.panels.len() <= super::CHEB_MAX_PANELS + 8, "unbounded panel growth: {}", table.panels.len());
    assert_eq!(table.panels.first().unwrap().a.to_bits(), table.w_lo.to_bits());
    assert_eq!(table.panels.last().unwrap().b.to_bits(), table.w_covered.to_bits());
    for pair in table.panels.windows(2) {
        assert_eq!(pair[0].b.to_bits(), pair[1].a.to_bits(), "panel gap between {:?} and {:?}", pair[0].b, pair[1].a);
    }
}

#[test]
fn issue_82_incremental_extensions_tiny_steps_and_many_ascending_queries() {
    use super::{GAUSSIAN_RANGE_ZERO_W, GaussianRangeTable, PanelKind, RangePanel, StudentizedRangeCache, max_gaussian_range_sf};

    // (a) Tiny incremental extensions (<= 1e-9 steps) must never create uncovered gaps or
    //     drift `w_covered` past the last panel's upper bound.
    for &c in &[3_usize, 48_usize] {
        let mut tbl = GaussianRangeTable::new(c);
        let mut w = tbl.w_lo;
        for step in 1..=20 {
            w += 5e-10;
            tbl.ensure_up_to(w);
            assert_table_contiguous_and_bounded(&tbl);
            let got = tbl.eval_max_sf(w, 2);
            let exact = max_gaussian_range_sf(w, 2, c);
            let tol = 1e-14_f64.max(1e-11 * exact);
            assert!((got - exact).abs() <= tol, "tiny step {step} c={c} w={w}: got={got:.16e} vs exact={exact:.16e}");
        }
        // Also verify tiny steps right past the first canonical breakpoint.
        let boundary = tbl.w_covered;
        for step in 1..=10 {
            let w_probe = boundary + (step as f64) * 4e-10;
            tbl.ensure_up_to(w_probe);
            assert_table_contiguous_and_bounded(&tbl);
            let got = tbl.eval_max_sf(w_probe, 2);
            let exact = max_gaussian_range_sf(w_probe, 2, c);
            let tol = 1e-14_f64.max(1e-11 * exact);
            assert!((got - exact).abs() <= tol, "boundary step {step} c={c} w={w_probe}: got={got:.16e} vs exact={exact:.16e}");
        }
    }

    // (b) > 64 ascending cache.sf / cache.max_sf queries (as in Games-Howell / Dunnett T3 on
    //     ordered group means) crossing w_mid up to GAUSSIAN_RANGE_ZERO_W must neither exhaust
    //     CHEB_MAX_PANELS nor lose accuracy against scalar `max_studentized_range_sf`.
    for &(r, c, base_df) in &[(1_usize, 5_usize, 18.0_f64), (2, 48, 80.0), (10, 2, 15.0)] {
        let mut cache = StudentizedRangeCache::new();
        let n_steps = 96_usize;
        for step in 1..=n_steps {
            let frac = (step as f64) / (n_steps as f64);
            let q = 0.25 + frac * (GAUSSIAN_RANGE_ZERO_W + 4.0);
            // Vary df slightly across queries to exercise per-pair Welch-style calls too.
            let df = base_df + 0.15 * ((step % 11) as f64);
            let got = if r == 1 { cache.sf(q, c, df).unwrap() } else { cache.max_sf(q, r, c, df).unwrap() };
            // Cross-check scalar on a thorough representative stride (plus endpoints).
            if step % 8 == 0 || step == 1 || step == n_steps {
                let scalar = max_studentized_range_sf(q, r, c, df).unwrap();
                if scalar == 0.0 {
                    assert!(got <= 1e-300, "r={r} c={c} df={df} q={q}: got={got:e} vs scalar=0");
                } else {
                    let tol = 1e-14_f64.max(1e-11 * scalar);
                    assert!((got - scalar).abs() <= tol, "r={r} c={c} df={df} q={q}: got={got:.16e} vs scalar={scalar:.16e}");
                }
            }
        }
        let tbl = cache.tables.get(&c).unwrap();
        assert_table_contiguous_and_bounded(tbl);
        assert!(tbl.panels.len() <= super::CHEB_MAX_PANELS, "c={c}: unexpected panel count {}", tbl.panels.len());
    }

    // (c) Verify PanelKind::ExactFallback evaluates identically to `max_gaussian_range_sf`.
    let fb = RangePanel { a: 1.0, b: 10.0, kind: PanelKind::ExactFallback };
    assert_eq!(fb.eval_max_sf(4.25, 3, 8).to_bits(), max_gaussian_range_sf(4.25, 3, 8).to_bits());
}

#[test]
fn studentized_range_ppf_preserves_lower_tail_precision_and_matches_cdf() {
    for &(k, df) in &[(2_usize, 10.0_f64), (2, f64::INFINITY), (4, 10.0), (5, f64::INFINITY)] {
        for &p in &[1e-17_f64, 1e-12, 1e-6, 0.25, 0.5, 0.95] {
            let q = studentized_range_ppf(p, k, df).unwrap();
            assert!(q.is_finite() && q > 0.0, "k={k} df={df} p={p:e}: got q={q:e}");
            let cdf_back = studentized_range_cdf(q, k, df).unwrap();
            let rel_err = (cdf_back - p).abs() / p;
            assert!(rel_err < 1e-9, "k={k} df={df} p={p:e}: q={q:e}, cdf={cdf_back:e}, rel_err={rel_err:e}");
        }
    }
    assert_eq!(studentized_range_ppf(0.0, 4, 10.0).unwrap(), 0.0);
    assert_eq!(studentized_range_ppf(1.0, 4, 10.0).unwrap(), f64::INFINITY);
}

#[test]
fn extreme_tail_max_studentized_range_isf_and_large_r_cdf() {
    // Extreme small-df / tiny-alpha must either converge cleanly or return Ok(+Inf), never
    // DomainError("bracket", +Inf) or NotConverged.
    for &(alpha, r, c, df) in &[(1e-200_f64, 1_usize, 4_usize, 0.5_f64), (1e-100, 10, 5, 0.2), (1e-150, 2, 3, 0.5)] {
        let q = max_studentized_range_isf(alpha, r, c, df).unwrap();
        assert!(q > 0.0 && !q.is_nan(), "alpha={alpha:e} r={r} c={c} df={df}: q={q}");
    }

    // Large r > i32::MAX must not truncate to i32::MAX (on 64-bit platforms).
    if usize::BITS >= 64 {
        let r_big = (i32::MAX as usize) + 100_000_000;
        let p_i32_max = max_studentized_range_cdf(12.0, i32::MAX as usize, 3, f64::INFINITY).unwrap();
        let p_big = max_studentized_range_cdf(12.0, r_big, 3, f64::INFINITY).unwrap();
        assert!(p_big <= p_i32_max);
        // Pick q where H_3(q) is just below 1 so r > i32::MAX strictly separates from i32::MAX.
        let p_i32_sep = max_studentized_range_cdf(9.0, i32::MAX as usize, 3, f64::INFINITY).unwrap();
        let p_big_sep = max_studentized_range_cdf(9.0, r_big, 3, f64::INFINITY).unwrap();
        assert!(p_big_sep < p_i32_sep, "p_big_sep={p_big_sep:e} should be < p_i32_sep={p_i32_sep:e}");
    }
}

// Error-free double-double arithmetic (Knuth TwoSum + FMA TwoProd) for an independent ~31-digit
// direct `sum_{k=0}^N c_k T_k(x)` reference oracle in `eval_chebyshev_clenshaw` tests.
#[derive(Clone, Copy)]
struct Dd(f64, f64);

fn dd_two_sum(a: f64, b: f64) -> Dd {
    let s = a + b;
    let bb = s - a;
    let e = (a - (s - bb)) + (b - bb);
    Dd(s, e)
}

fn dd_quick_two_sum(a: f64, b: f64) -> Dd {
    let s = a + b;
    let e = b - (s - a);
    Dd(s, e)
}

fn dd_add(a: Dd, b: Dd) -> Dd {
    let s = dd_two_sum(a.0, b.0);
    let t = dd_two_sum(a.1, b.1);
    let c = dd_quick_two_sum(s.0, s.1 + t.0);
    dd_quick_two_sum(c.0, c.1 + t.1)
}

fn dd_sub(a: Dd, b: Dd) -> Dd {
    dd_add(a, Dd(-b.0, -b.1))
}

fn dd_mul(a: Dd, b: Dd) -> Dd {
    let p = a.0 * b.0;
    let e = a.0.mul_add(b.0, -p);
    let c = a.0.mul_add(b.1, a.1 * b.0);
    dd_quick_two_sum(p, e + c)
}

fn direct_chebyshev_sum_dd(x: f64, coeffs: &[f64; super::CHEB_POINTS]) -> f64 {
    let [c0, rest @ ..] = coeffs;
    let mut sum = Dd(*c0, 0.0);
    let x_dd = Dd(x, 0.0);
    let two_x = Dd(2.0 * x, 0.0);
    let mut t_prev2 = Dd(1.0, 0.0);
    let mut t_prev1 = x_dd;
    for (idx, &ck) in rest.iter().enumerate() {
        let tk = if idx == 0 {
            t_prev1
        } else {
            let next = dd_sub(dd_mul(two_x, t_prev1), t_prev2);
            t_prev2 = t_prev1;
            t_prev1 = next;
            next
        };
        sum = dd_add(sum, dd_mul(Dd(ck, 0.0), tk));
    }
    sum.0 + sum.1
}

fn standard_clenshaw_naive(x: f64, coeffs: &[f64; super::CHEB_POINTS]) -> f64 {
    let [c0, rest @ ..] = coeffs;
    let two_x = 2.0 * x;
    let mut b1 = 0.0_f64;
    let mut b2 = 0.0_f64;
    for &ck in rest.iter().rev() {
        let b0 = two_x * b1 - b2 + ck;
        b2 = b1;
        b1 = b0;
    }
    x * b1 - b2 + *c0
}

#[test]
fn modified_clenshaw_matches_direct_chebyshev_across_branches_seams_and_sign_patterns() {
    use super::{CHEB_POINTS, GaussianRangeTable, PanelKind, eval_chebyshev_clenshaw};

    let xs: &[f64] = &[-1.0, -1.0 + 1e-13, -0.75, -0.5 - 1e-15, -0.5, -0.5 + 1e-15, 0.0, 0.5 - 1e-15, 0.5, 0.5 + 1e-15, 0.75, 1.0 - 1e-13, 1.0];

    // (1) Every single Chebyshev basis polynomial T_m(x), m = 0..=16, verifies every slot and sign.
    for m in 0..CHEB_POINTS {
        let mut basis = [0.0_f64; CHEB_POINTS];
        if let Some(slot) = basis.get_mut(m) {
            *slot = 1.0;
        }
        for &x in xs {
            let got = eval_chebyshev_clenshaw(x, &basis);
            let exact = direct_chebyshev_sum_dd(x, &basis);
            let tol = 32.0 * f64::EPSILON;
            assert!((got - exact).abs() <= tol, "basis T_{m}({x}): got={got:.17e} vs exact={exact:.17e}");
            if x == 1.0 {
                assert_eq!(got, 1.0, "T_{m}(+1) must be exact 1.0");
            } else if x == -1.0 {
                let expected = if m % 2 == 0 { 1.0 } else { -1.0 };
                assert_eq!(got, expected, "T_{m}(-1) must be exact {expected}");
            }
        }
    }

    // (2) Positive (constant-sign), alternating, and mixed-sign Chebyshev series, plus a real
    //     panel from GaussianRangeTable.
    let mut positive_decay = [0.0_f64; CHEB_POINTS];
    let mut positive_const = [1.0_f64; CHEB_POINTS];
    let mut alternating_decay = [0.0_f64; CHEB_POINTS];
    let mut alternating_const = [0.0_f64; CHEB_POINTS];
    let mut mixed_sign = [0.0_f64; CHEB_POINTS];
    for k in 0..CHEB_POINTS {
        let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
        let kf = k as f64;
        if let Some(slot) = positive_decay.get_mut(k) {
            *slot = 1.0 / (1.0 + kf);
        }
        if let Some(slot) = positive_const.get_mut(k) {
            *slot = 1.0;
        }
        if let Some(slot) = alternating_decay.get_mut(k) {
            *slot = sign / (1.0 + kf);
        }
        if let Some(slot) = alternating_const.get_mut(k) {
            *slot = sign;
        }
        if let Some(slot) = mixed_sign.get_mut(k) {
            *slot = (1.3 * kf + 0.2).cos() / (1.0 + 0.25 * kf * kf);
        }
    }

    let mut tbl = GaussianRangeTable::new(10);
    tbl.ensure_up_to(12.0);
    let real_panel_coeffs = tbl
        .panels
        .iter()
        .find_map(|p| match p.kind {
            PanelKind::Chebyshev { coeffs, .. } => Some(coeffs),
            PanelKind::ExactFallback => None,
        })
        .expect("expected at least one Chebyshev panel for c=10");

    let series_suite: &[(&str, [f64; CHEB_POINTS])] = &[
        ("positive_decay", positive_decay),
        ("positive_const", positive_const),
        ("alternating_decay", alternating_decay),
        ("alternating_const", alternating_const),
        ("mixed_sign", mixed_sign),
        ("gaussian_range_c10_panel", real_panel_coeffs),
    ];

    for (name, coeffs) in series_suite {
        let l1_norm: f64 = coeffs.iter().map(|c| c.abs()).sum();
        for &x in xs {
            let got = eval_chebyshev_clenshaw(x, coeffs);
            let exact = direct_chebyshev_sum_dd(x, coeffs);
            let tol = 32.0 * f64::EPSILON * l1_norm.max(1.0);
            assert!(
                (got - exact).abs() <= tol,
                "series={name} x={x}: got={got:.17e} vs exact={exact:.17e} (err={:.3e}, tol={tol:.3e})",
                (got - exact).abs()
            );
        }

        // Exact branch seam continuity across x = -0.5 and x = +0.5.
        for &seam in &[-0.5_f64, 0.5_f64] {
            let left = eval_chebyshev_clenshaw(seam - 1e-15, coeffs);
            let mid = eval_chebyshev_clenshaw(seam, coeffs);
            let right = eval_chebyshev_clenshaw(seam + 1e-15, coeffs);
            // Derivative bound |S'_N(x)| <= sum k^2 |c_k| <= N^2 * L1.
            let max_step = 1e-12 * l1_norm.max(1.0);
            assert!((left - mid).abs() <= max_step, "series={name} seam={seam}: left={left:.17e} mid={mid:.17e}");
            assert!((right - mid).abs() <= max_step, "series={name} seam={seam}: right={right:.17e} mid={mid:.17e}");
        }
    }

    // (3) Worst-case endpoint rounding suppression (Gil, Segura & Temme 2007, §3.7.1; Oliver 1977):
    //     alternating series near x = +1 and constant-sign series near x = -1 where standard
    //     Clenshaw amplifies roundoff by O(N^2) while Reinsch stays near O(1) machine epsilons.
    let mut alt_stress = [0.0_f64; CHEB_POINTS];
    let mut pos_stress = [0.0_f64; CHEB_POINTS];
    for k in 0..CHEB_POINTS {
        let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
        let val = 1.0 + 1e-7 * (k as f64);
        if let Some(slot) = alt_stress.get_mut(k) {
            *slot = sign * val;
        }
        if let Some(slot) = pos_stress.get_mut(k) {
            *slot = val;
        }
    }
    let x_near_pos1 = 1.0 - 1e-13;
    let exact_pos1 = direct_chebyshev_sum_dd(x_near_pos1, &alt_stress);
    let mod_err_pos1 = (eval_chebyshev_clenshaw(x_near_pos1, &alt_stress) - exact_pos1).abs();
    let std_err_pos1 = (standard_clenshaw_naive(x_near_pos1, &alt_stress) - exact_pos1).abs();
    assert!(
        mod_err_pos1 <= 8.0 * f64::EPSILON * exact_pos1.abs().max(1.0) && mod_err_pos1 <= std_err_pos1 + 4.0 * f64::EPSILON,
        "near +1 alternating stress: modified err={mod_err_pos1:.3e} vs standard err={std_err_pos1:.3e}"
    );

    let x_near_neg1 = -1.0 + 1e-13;
    let exact_neg1 = direct_chebyshev_sum_dd(x_near_neg1, &pos_stress);
    let mod_err_neg1 = (eval_chebyshev_clenshaw(x_near_neg1, &pos_stress) - exact_neg1).abs();
    let std_err_neg1 = (standard_clenshaw_naive(x_near_neg1, &pos_stress) - exact_neg1).abs();
    assert!(
        mod_err_neg1 <= 8.0 * f64::EPSILON * exact_neg1.abs().max(1.0) && mod_err_neg1 <= std_err_neg1 + 4.0 * f64::EPSILON,
        "near -1 constant-sign stress: modified err={mod_err_neg1:.3e} vs standard err={std_err_neg1:.3e}"
    );

    // (4) Degenerate edge cases (docs/pitfalls.md #19, #22): zero coeffs, subnormal x, -0.0, NaN.
    let zeros = [0.0_f64; CHEB_POINTS];
    for &x in &[-1.0, -0.5, -0.0, 0.0, 5e-324, 0.5, 1.0] {
        assert_eq!(eval_chebyshev_clenshaw(x, &zeros), 0.0);
    }
    assert!(eval_chebyshev_clenshaw(f64::NAN, &mixed_sign).is_nan());
    let mut nan_coeffs = mixed_sign;
    if let Some(slot) = nan_coeffs.get_mut(3) {
        *slot = f64::NAN;
    }
    for &x in &[-1.0, -0.75, 0.0, 0.75, 1.0] {
        assert!(eval_chebyshev_clenshaw(x, &nan_coeffs).is_nan(), "NaN coefficient must propagate at x={x}");
    }
    let sub_got = eval_chebyshev_clenshaw(5e-324, &mixed_sign);
    let sub_exact = direct_chebyshev_sum_dd(5e-324, &mixed_sign);
    assert!((sub_got - sub_exact).abs() <= 16.0 * f64::EPSILON);
}
