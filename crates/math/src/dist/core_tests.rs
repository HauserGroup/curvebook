use super::{
    beta_small_tail_ln_x, chi2_cdf, chi2_isf, chi2_ln_sf, chi2_ppf, chi2_sf, clopper_pearson_ci, f_cdf, f_isf, f_ppf, f_sf, gamma_lower_tail_ln_x,
    norm_cdf, norm_ln_sf, norm_sf, norm_two_sided_p, student_t_isf, student_t_ln_pdf, student_t_ln_sf, student_t_ln_two_sided_p, student_t_sf,
    student_t_two_sided_isf, student_t_two_sided_p, wilson_score_ci,
};
use crate::special::{ln_beta, ln_gamma};

#[test]
fn student_t_cauchy_df1_and_f_relation_exact() {
    // Cauchy df = 1: p_2(t, 1) = 1 - (2/pi) atan(|t|) = (2/pi) atan(1/|t|).
    for &t in &[0.25, 1.0, 12.706_204_736_432_095, 1e6, 1e20] {
        let p2 = student_t_two_sided_p(t, 1.0).unwrap();
        let exact = (2.0 / std::f64::consts::PI) * (1.0 / t).atan();
        assert!((p2 - exact).abs() <= 2e-15 * exact, "t={t}: {p2} vs {exact}");
    }
    // T^2 ~ F(1, df) for fractional Welch df = 7.35!
    let t = 4.25;
    let df = 7.35;
    let pt = student_t_two_sided_p(t, df).unwrap();
    let pf = f_sf(t * t, 1.0, df).unwrap();
    assert!((pt - pf).abs() <= 2e-15 * pt);
    assert!(student_t_ln_sf(80.0, 5.0).unwrap() < -15.0);
}

#[test]
fn small_upper_tails_never_collapse_to_zero() {
    // Naive `1.0 - cdf(x)` collapses to 0.0 below 1.11e-16; direct `sf` stays accurate to 1e-300!
    let p_norm = norm_sf(10.0);
    assert!((p_norm - 7.619_853_024_160_527e-24).abs() / p_norm < 1e-14);
    assert!((norm_ln_sf(50.0) - (-1250.0 - 0.5 * std::f64::consts::TAU.ln() - 50.0_f64.ln())).abs() < 1e-3);
    assert_eq!(norm_cdf(0.0) + norm_sf(0.0), 1.0);
    assert!((norm_two_sided_p(1.959_963_984_540_054) - 0.05).abs() < 1e-14);

    let p_chi2 = chi2_sf(200.0, 2.0).unwrap(); // df=2: exact exp(-100)!
    let exact_exp = (-100.0_f64).exp();
    assert!((p_chi2 - exact_exp).abs() / exact_exp < 1e-14);
    assert!((chi2_ln_sf(2000.0, 2.0).unwrap() - (-1000.0)).abs() < 1e-12);
    assert!((chi2_cdf(2.0, 2.0).unwrap() - (1.0 - (-1.0_f64).exp())).abs() < 1e-15);

    // Quantile roundtrips at 99.9% CI (alpha = 0.001) and 99.99% CI (alpha = 0.0001):
    let t_crit = student_t_two_sided_isf(1e-4, 14.6).unwrap();
    assert!((student_t_two_sided_p(t_crit, 14.6).unwrap() - 1e-4).abs() < 1e-17);
    assert!((student_t_sf(student_t_isf(1e-20, 8.0).unwrap(), 8.0).unwrap() - 1e-20).abs() < 1e-32);

    let f_crit = f_isf(1e-10, 3.0, 24.0).unwrap();
    assert!((f_sf(f_crit, 3.0, 24.0).unwrap() - 1e-10).abs() < 1e-22);
    assert!(((f_cdf(2.5, 4.0, 15.0).unwrap() + f_sf(2.5, 4.0, 15.0).unwrap()) - 1.0).abs() < 1e-15);

    let c_crit = chi2_isf(1e-15, 5.0).unwrap();
    assert!((chi2_sf(c_crit, 5.0).unwrap() - 1e-15).abs() < 1e-27);
}

#[test]
fn gap_03_02_extreme_lower_tail_quantile_asymptotic_fallbacks() {
    // Exact analytical small-x power tail for chi2(1): P(chi2 <= x) = erf(sqrt(x/2)) ~ sqrt(2 x / pi),
    // so x ~ (pi / 2) * p^2. At p = 1e-200, true quantile is ~1.57e-400 -> exact f64 0.0.
    assert_eq!(chi2_ppf(1e-200, 1.0).unwrap(), 0.0);
    // At p = 1e-161, true quantile is (pi / 2) * 1e-322 ≈ 1.5708e-322 (subnormal f64), whereas
    // x = chi2 / 2 ≈ 7.85e-323 < exp(-740) ≈ 4.21e-322 triggers the asymptotic fallback cleanly.
    let sub = chi2_ppf(1e-161, 1.0).unwrap();
    let expected_sub = (std::f64::consts::FRAC_PI_2.ln() + 2.0 * (1e-161_f64).ln()).exp();
    assert!(sub > 0.0 && (sub - expected_sub).abs() <= 2.0 * f64::from_bits(1) + 1e-12 * expected_sub, "sub={sub:.3e} vs {expected_sub:.3e}");

    // Tiny-df underflowing lower tails in chi2_ppf, chi2_isf, f_ppf, f_isf, and student_t_two_sided_isf:
    assert_eq!(chi2_ppf(0.1, 0.002).unwrap(), 0.0);
    assert_eq!(chi2_isf(0.6, 0.002).unwrap(), 0.0);
    assert_eq!(f_ppf(1e-200, 1.0, f64::INFINITY).unwrap(), 0.0);
    assert_eq!(f_isf(1e-200, f64::INFINITY, 1.0).unwrap(), f64::INFINITY);
    assert_eq!(f_ppf(0.1, 0.002, 10.0).unwrap(), 0.0);
    assert_eq!(f_isf(0.9, 0.002, 10.0).unwrap(), 0.0);
    assert_eq!(f_ppf(0.9, 10.0, 0.002).unwrap(), f64::INFINITY);
    assert_eq!(student_t_two_sided_isf(0.1, 0.002).unwrap(), f64::INFINITY);
}

#[test]
fn gamma_and_beta_tail_asymptotic_helpers_match_dlmf_identities() {
    // NIST DLMF §8.7.1: P(a, x) ~ x^a / Gamma(a + 1) => ln_x = (ln_p + ln_gamma(a + 1)) / a.
    // Non-finite or non-negative ln_p returns Ok(None).
    assert_eq!(gamma_lower_tail_ln_x(0.5, 0.0).unwrap(), None);
    assert_eq!(gamma_lower_tail_ln_x(0.5, 1.0).unwrap(), None);
    assert_eq!(gamma_lower_tail_ln_x(0.5, f64::NAN).unwrap(), None);
    assert_eq!(gamma_lower_tail_ln_x(0.5, f64::NEG_INFINITY).unwrap(), None);
    // Above the -700 cutoff returns Ok(None).
    assert_eq!(gamma_lower_tail_ln_x(2.0, -100.0).unwrap(), None);
    // Below -700 returns exact (ln_p + ln_gamma(a + 1)) / a.
    let a = 2.5_f64;
    let ln_p = -2000.0_f64;
    let expected_g = (ln_p + ln_gamma(a + 1.0).unwrap()) / a;
    assert!(expected_g <= -700.0);
    let got_g = gamma_lower_tail_ln_x(a, ln_p).unwrap().unwrap();
    assert!((got_g - expected_g).abs() <= 1e-12 * expected_g.abs(), "got={got_g} expected={expected_g}");

    // Beta small-x asymptotic: I_x(a, b) ~ x^a / (a B(a, b)) => ln_x = (ln_p + ln(a) + ln_beta(a, b)) / a.
    // Non-finite or non-negative ln_p returns Ok(None).
    assert_eq!(beta_small_tail_ln_x(0.5, 2.0, 0.0).unwrap(), None);
    assert_eq!(beta_small_tail_ln_x(0.5, 2.0, 1.0).unwrap(), None);
    assert_eq!(beta_small_tail_ln_x(0.5, 2.0, f64::NAN).unwrap(), None);
    assert_eq!(beta_small_tail_ln_x(0.5, 2.0, f64::NEG_INFINITY).unwrap(), None);
    // Above -700 cutoff returns Ok(None).
    assert_eq!(beta_small_tail_ln_x(2.0, 3.0, -100.0).unwrap(), None);
    // Valid deep tail: ln_x <= -700 and ln(b) + ln_x < -40.
    let (ba, bb, b_ln_p) = (1.5_f64, 4.0_f64, -1200.0_f64);
    let expected_b = (b_ln_p + ba.ln() + ln_beta(ba, bb).unwrap()) / ba;
    assert!(expected_b <= -700.0 && bb.ln() + expected_b < -40.0);
    let got_b = beta_small_tail_ln_x(ba, bb, b_ln_p).unwrap().unwrap();
    assert!((got_b - expected_b).abs() <= 1e-12 * expected_b.abs(), "got={got_b} expected={expected_b}");
    // Fails the b.ln() + ln_x < -40.0 guard when b is huge so b * x is not negligible:
    // choose ln_x ~= -710 and b = exp(680) => b.ln() + ln_x = -30 >= -40 -> must return Ok(None).
    let huge_b = 680.0_f64.exp();
    let ln_p_guard = -710.0 * 1.0 - 1.0_f64.ln() - ln_beta(1.0, huge_b).unwrap();
    assert_eq!(beta_small_tail_ln_x(1.0, huge_b, ln_p_guard).unwrap(), None);
}

#[test]
fn gap_03_03_student_t_huge_df_normal_shortcut_bounds() {
    // Verify documented Abramowitz & Stegun §26.7.5 error bounds across the df = 1e12 seam.
    let df_below = 9.99e11_f64;
    let df_at = 1e12_f64;
    for &t in &[0.0_f64, 0.5, 1.0, 1.96, 3.0, 5.0, 10.0] {
        let p2_below = student_t_two_sided_p(t, df_below).unwrap();
        let p2_at = student_t_two_sided_p(t, df_at).unwrap();
        assert!((p2_below - p2_at).abs() <= 3.2e-13, "t={t}: p2 diff={:.3e}", (p2_below - p2_at).abs());

        let sf_below = student_t_sf(t, df_below).unwrap();
        let sf_at = student_t_sf(t, df_at).unwrap();
        assert!((sf_below - sf_at).abs() <= 1.6e-13, "t={t}: sf diff={:.3e}", (sf_below - sf_at).abs());

        let lnp_below = student_t_ln_pdf(t, df_below).unwrap();
        let lnp_at = student_t_ln_pdf(t, df_at).unwrap();
        assert!((lnp_below - lnp_at).abs() <= 2.6e-9, "t={t}: ln_pdf diff={:.3e}", (lnp_below - lnp_at).abs());

        if t > 0.0 {
            let ln2_below = student_t_ln_two_sided_p(t, df_below).unwrap();
            let ln2_at = student_t_ln_two_sided_p(t, df_at).unwrap();
            assert!((ln2_below - ln2_at).abs() <= 2.6e-9, "t={t}: ln_p2 diff={:.3e}", (ln2_below - ln2_at).abs());
        }
    }
    for &alpha in &[0.05_f64, 1e-6, 1e-12] {
        let q_below = student_t_two_sided_isf(alpha, df_below).unwrap();
        let q_at = student_t_two_sided_isf(alpha, df_at).unwrap();
        let rel = (q_below - q_at).abs() / q_at;
        assert!(rel <= 1.5e-11, "alpha={alpha}: rel={rel:.3e}");
    }
}

#[test]
fn binomial_ci_boundaries_symmetry_and_small_alpha_precision() {
    // Exact boundary pinning for k = 0 and k = n.
    let (cp_lo0, cp_hi0) = clopper_pearson_ci(0.0, 10.0, 0.05).unwrap();
    assert_eq!(cp_lo0, 0.0);
    // Exact upper bound at k=0: 1 - (alpha/2)^(1/n).
    let exact_hi0 = 1.0 - (0.025_f64).powf(0.1);
    assert!((cp_hi0 - exact_hi0).abs() <= 1e-13);

    let (cp_lon, cp_hin) = clopper_pearson_ci(10.0, 10.0, 0.05).unwrap();
    assert_eq!(cp_hin, 1.0);
    assert!((cp_lon - (1.0 - exact_hi0)).abs() <= 1e-13);

    let (w_lo0, w_hi0) = wilson_score_ci(0.0, 10.0, 0.05).unwrap();
    assert_eq!(w_lo0, 0.0);
    assert!(w_hi0 > 0.0 && w_hi0 < 0.5);
    let (w_lon, w_hin) = wilson_score_ci(10.0, 10.0, 0.05).unwrap();
    assert_eq!(w_hin, 1.0);
    assert!((w_lon - (1.0 - w_hi0)).abs() <= 1e-14);

    // Very small alpha: Clopper-Pearson upper bound must stay strictly < 1 and symmetric.
    let (cp_s_lo, cp_s_hi) = clopper_pearson_ci(5.0, 10.0, 1e-12).unwrap();
    assert!(cp_s_lo > 0.0 && cp_s_hi < 1.0);
    assert!(((cp_s_lo + cp_s_hi) - 1.0).abs() <= 1e-13);

    // Invalid inputs rejected.
    assert!(clopper_pearson_ci(0.0, 0.0, 0.05).is_err());
    assert!(clopper_pearson_ci(11.0, 10.0, 0.05).is_err());
    assert!(clopper_pearson_ci(1.5, 10.0, 0.05).is_err());
    assert!(clopper_pearson_ci(5.0, 10.0, 0.0).is_err());
    assert!(clopper_pearson_ci(5.0, 10.0, 1.0).is_err());
    assert!(wilson_score_ci(f64::NAN, 10.0, 0.05).is_err());
    assert!(wilson_score_ci(5.0, f64::INFINITY, 0.05).is_err());
}

#[test]
fn student_t_ln_pdf_avoids_ratio_overflow_for_large_t_and_tiny_df() {
    // oracle: analytical log-density ln f(t; df) = -0.5*(df+1)*ln(1 + t^2/df) - 0.5*ln(df) - ln B(df/2, 1/2).
    // When |t| / sqrt(df) > f64::MAX (e.g. t = 1e200, df = 1e-220), 1 + t^2/df = (t^2/df)*(1 + O(1e-620)).
    let t = 1e200_f64;
    let df = 1e-220_f64;
    assert!((t.abs() / df.sqrt()).is_infinite());
    let got = super::student_t_ln_pdf(t, df).unwrap();
    let expected = -0.5 * (df + 1.0) * (2.0 * t.ln() - df.ln()) - 0.5 * df.ln() - crate::special::ln_beta(0.5 * df, 0.5).unwrap();
    assert!(got.is_finite(), "student_t_ln_pdf must stay finite, got {got}");
    assert!((got - expected).abs() <= 1e-12 * expected.abs(), "got={got} vs expected={expected}");
}
