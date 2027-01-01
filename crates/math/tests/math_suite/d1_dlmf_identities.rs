//! Cross-function NIST DLMF mathematical-identity and work-budget verification suite covering
//! Ch. 4 (§4.13 Lambert W), Ch. 5 (§5.5, §5.15 gamma/polygamma/Pochhammer), Ch. 6 & §8.19
//! (exponential/sine/cosine integrals ↔ Ch. 13 confluent hypergeometric), Ch. 7 (§7.2, §7.5,
//! §7.19 Faddeeva/Voigt/Dawson/`erfi`/`erf_inv`), Ch. 10 (§10.5, §10.16, §10.28, §10.47 Bessel
//! Wronskians, half-integer closed forms, spherical/integer agreement), Ch. 18 (§18.5, §18.7,
//! §18.9 orthogonal polynomials ↔ Ch. 13/15 hypergeometric), and scoped `with_math_work_budget`
//! metering across every newly added iterative special function.
//!
//! Reference: Olver, F. W. J. et al. (eds.) (2010). *NIST Handbook of Mathematical Functions*
//! (NIST Digital Library of Mathematical Functions, <https://dlmf.nist.gov/>).

use std::f64::consts::{E, FRAC_2_SQRT_PI, FRAC_PI_2, LN_2, PI, SQRT_2};

use curvebook_math::MathError;
use curvebook_math::quad::{QuadOptions, gauss_legendre_64, integrate_adaptive};
use curvebook_math::special::{
    bessel_i, bessel_i_nu, bessel_i_nu_scaled, bessel_i_scaled, bessel_j, bessel_j_nu, bessel_k, bessel_k_nu, bessel_k_nu_scaled, bessel_k_scaled,
    bessel_y, bessel_y_nu, chebyshev_t, confluent_u, cosine_integral, dawson, erf, erf_inv, erfcx, erfi, expint_e1, expint_e1_scaled, expint_ei,
    expint_en, expint_en_scaled, factorial, faddeeva_w, hermite_h, hermite_he, hyp1f1, hyp2f1, laguerre_l, lambert_w0, lambert_w0_branch_offset,
    lambert_wm1, lambert_wm1_branch_offset, legendre_p, ln_gamma, ln_gamma_sign, pochhammer, polygamma, sine_integral, spherical_bessel_i,
    spherical_bessel_j, spherical_bessel_k, spherical_bessel_y, trigamma, voigt_profile, with_math_work_budget,
};

fn assert_close_rel_abs(got: f64, expected: f64, rel_tol: f64, abs_tol: f64, ctx: &str) {
    let diff = (got - expected).abs();
    let tol = abs_tol.max(rel_tol * expected.abs());
    assert!(diff <= tol, "{ctx}: got={got:.17e}, expected={expected:.17e}, diff={diff:.3e} > tol={tol:.3e}");
}

// ============================================================================
// Ch. 4 (§4.13): Lambert W real branches, branch-offset continuity & derivative
// ============================================================================

#[test]
fn dlmf_ch4_lambert_w_defining_equation_log_identity_offset_and_derivative() {
    // oracle: analytical DLMF §4.13.E1 defining equation W_0(x) * exp(W_0(x)) == x.
    for &x in &[-0.36_f64, -0.25, -0.1, -1e-6, 0.0, 1e-8, 0.5, 2.0, 10.0, 1e4] {
        let w = lambert_w0(x).unwrap();
        assert_close_rel_abs(w * w.exp(), x, 1e-14, 1e-15, &format!("W0({x})*exp(W0({x}))"));
    }

    // oracle: analytical DLMF §4.13.E1 in log-space W_0(x) + ln(W_0(x)) == ln(x) for large x.
    for &x in &[1e6_f64, 1e20, 1e100, 1e300] {
        let w = lambert_w0(x).unwrap();
        assert_close_rel_abs(w + w.ln(), x.ln(), 1e-14, 1e-14, &format!("W0({x:e})+ln(W0)"));
    }

    // oracle: analytical DLMF §4.13.E1 defining equation W_{-1}(x) * exp(W_{-1}(x)) == x on (-1/e, 0).
    for &x in &[-0.36_f64, -0.25, -0.1, -1e-3, -1e-12] {
        let w = lambert_wm1(x).unwrap();
        assert_close_rel_abs(w * w.exp(), x, 1e-13, 1e-15, &format!("Wm1({x})*exp(Wm1({x}))"));
    }

    // oracle: analytical DLMF §4.13.E1 in log-space W_{-1}(x) + ln(-W_{-1}(x)) == ln(-x) for tiny -x.
    for &x in &[-1e-50_f64, -1e-150, -1e-300] {
        let w = lambert_wm1(x).unwrap();
        assert_close_rel_abs(w + (-w).ln(), (-x).ln(), 1e-14, 1e-14, &format!("Wm1({x:e})+ln(-Wm1)"));
    }

    // oracle: analytical DLMF §4.13.E1 composition W_0(x * ln(x)) == ln(x) for x >= 1/e.
    for &x in &[0.4_f64, 0.5, 1.0, 2.5, 10.0, 100.0] {
        let lx = x.ln();
        let w = lambert_w0(x * lx).unwrap();
        assert_close_rel_abs(w, lx, 1e-14, 1e-14, &format!("W0({x}*ln({x})) == ln({x})"));
    }

    // oracle: analytical DLMF §4.13 branch-offset continuity W_k(-1/e + delta) == W_k_branch_offset(delta).
    let inv_e = 1.0 / E;
    for &delta in &[1e-3_f64, 1e-2, 0.05, 0.2, 0.35] {
        let x = -inv_e + delta;
        let w0_off = lambert_w0_branch_offset(delta).unwrap();
        let w0_dir = lambert_w0(x).unwrap();
        assert_close_rel_abs(w0_off, w0_dir, 1e-13, 1e-14, &format!("W0 branch offset delta={delta}"));

        let wm1_off = lambert_wm1_branch_offset(delta).unwrap();
        let wm1_dir = lambert_wm1(x).unwrap();
        assert_close_rel_abs(wm1_off, wm1_dir, 1e-13, 1e-14, &format!("Wm1 branch offset delta={delta}"));
    }

    // oracle: analytical DLMF §4.13.E4 derivative W'(x) == W(x) / (x * (1 + W(x))).
    let h = 1e-6;
    for &x in &[-0.2_f64, 0.25, 1.5, 8.0] {
        let w = lambert_w0(x).unwrap();
        let fd = (lambert_w0(x + h).unwrap() - lambert_w0(x - h).unwrap()) / (2.0 * h);
        let analytic = w / (x * (1.0 + w));
        assert_close_rel_abs(fd, analytic, 1e-8, 1e-10, &format!("W0'({x})"));
    }
    for &x in &[-0.25_f64, -0.1, -0.02] {
        let w = lambert_wm1(x).unwrap();
        let fd = (lambert_wm1(x + h).unwrap() - lambert_wm1(x - h).unwrap()) / (2.0 * h);
        let analytic = w / (x * (1.0 + w));
        assert_close_rel_abs(fd, analytic, 1e-7, 1e-9, &format!("Wm1'({x})"));
    }
}

// ============================================================================
// Ch. 5 (§5.5, §5.15): Trigamma reflection, polygamma duplication, gamma reflection, Pochhammer
// ============================================================================

#[test]
fn dlmf_ch5_polygamma_reflection_duplication_ln_gamma_sign_and_pochhammer() {
    // oracle: analytical DLMF §5.15.E6 trigamma reflection psi'(x) + psi'(1 - x) == (pi / sin(pi * x))^2.
    for &x in &[0.125_f64, 0.25, 0.37, 0.5, 0.73, -1.35] {
        let lhs = trigamma(x).unwrap() + trigamma(1.0 - x).unwrap();
        let rhs = (PI / (PI * x).sin()).powi(2);
        assert_close_rel_abs(lhs, rhs, 1e-13, 1e-13, &format!("trigamma reflection x={x}"));
    }

    // oracle: analytical DLMF §5.5.E8 (m = 0: + ln 2) and §5.15.E7 (m >= 1) polygamma duplication.
    for &x in &[0.35_f64, 1.25, 4.7, 12.5] {
        for m in 0..=5_u32 {
            let lhs = polygamma(m, 2.0 * x).unwrap();
            let scale = 2.0_f64.powi(-(i32::try_from(m).unwrap() + 1));
            let base = scale * (polygamma(m, x).unwrap() + polygamma(m, x + 0.5).unwrap());
            let rhs = if m == 0 { base + LN_2 } else { base };
            assert_close_rel_abs(lhs, rhs, 1e-12, 1e-12, &format!("polygamma duplication m={m} x={x}"));
        }
    }

    // oracle: analytical DLMF §5.5.E3 reflection Gamma(x)*Gamma(1 - x) == pi / sin(pi * x) for negative x.
    for &x in &[-0.25_f64, -0.7, -1.3, -2.6, -5.85] {
        let (ln_abs, sign) = ln_gamma_sign(x).unwrap();
        let s = (PI * x).sin();
        let expected_ln_abs = (PI / s.abs()).ln() - ln_gamma(1.0 - x).unwrap();
        let expected_sign: i8 = if s > 0.0 { 1 } else { -1 };
        assert_eq!(sign, expected_sign, "ln_gamma_sign({x}) sign mismatch");
        assert_close_rel_abs(ln_abs, expected_ln_abs, 1e-13, 1e-13, &format!("ln_gamma_sign({x}) reflection"));
    }

    // oracle: analytical DLMF §5.2.E5 Pochhammer (a)_n == Gamma(a + n) / Gamma(a).
    for &a in &[0.3_f64, 1.0, 2.75, 8.5] {
        for n in [0_u32, 1, 3, 7, 12] {
            let got = pochhammer(a, n).unwrap();
            let expected = (ln_gamma(a + f64::from(n)).unwrap() - ln_gamma(a).unwrap()).exp();
            assert_close_rel_abs(got, expected, 1e-12, 1e-13, &format!("pochhammer({a}, {n})"));
        }
    }
}

// ============================================================================
// Ch. 6 & §8.19 ↔ Ch. 13: Exponential, sine, and cosine integrals
// ============================================================================

#[test]
fn dlmf_ch6_and_8_19_expint_confluent_recurrence_zero_and_si_ci_quadrature() {
    // oracle: analytical DLMF §13.6.E6 identity e^x * E_1(x) == U(1, 1, x).
    for &x in &[0.1_f64, 0.5, 1.0, 2.5, 10.0, 40.0] {
        let lhs = expint_e1_scaled(x).unwrap();
        let rhs = confluent_u(1.0, 1.0, x).unwrap();
        assert_close_rel_abs(lhs, rhs, 1e-12, 1e-13, &format!("expint_e1_scaled({x}) == U(1,1,{x})"));
    }

    // oracle: analytical DLMF §8.19.E12 recurrence n * E_{n+1}(x) + x * E_n(x) == exp(-x) (and scaled == 1).
    for n in [1_u32, 2, 4, 9, 15] {
        for &x in &[0.05_f64, 0.5, 1.5, 5.0, 15.0] {
            let en = expint_en(n, x).unwrap();
            let en1 = expint_en(n + 1, x).unwrap();
            assert_close_rel_abs(f64::from(n) * en1 + x * en, (-x).exp(), 1e-13, 1e-15, &format!("E_n recurrence n={n} x={x}"));

            let sn = expint_en_scaled(n, x).unwrap();
            let sn1 = expint_en_scaled(n + 1, x).unwrap();
            assert_close_rel_abs(f64::from(n) * sn1 + x * sn, 1.0, 1e-13, 1e-14, &format!("scaled E_n recurrence n={n} x={x}"));
        }
    }

    // oracle: analytical DLMF §8.19.E4 value at zero E_n(0) == 1 / (n - 1) for n >= 2.
    for n in 2..=20_u32 {
        let got = expint_en(n, 0.0).unwrap();
        let expected = 1.0 / f64::from(n - 1);
        assert_close_rel_abs(got, expected, 1e-15, 1e-15, &format!("expint_en({n}, 0.0)"));
    }

    // oracle: analytical DLMF §6.2.E9 Si(b) - Si(a) == integral_a^b (sin(t) / t) dt via gauss_legendre_64.
    for &(a, b) in &[(0.0_f64, 1.5_f64), (0.0, 4.0), (1.0, 5.0), (2.5, 8.0)] {
        let lhs = sine_integral(b).unwrap() - sine_integral(a).unwrap();
        let rhs = gauss_legendre_64(|t| if t == 0.0 { 1.0 } else { t.sin() / t }, a, b);
        assert_close_rel_abs(lhs, rhs, 1e-13, 1e-13, &format!("Si({b}) - Si({a})"));
    }

    // oracle: analytical DLMF §6.2.E11 Ci(b) - Ci(a) == integral_a^b (cos(t) / t) dt via gauss_legendre_64.
    for &(a, b) in &[(0.25_f64, 1.5_f64), (0.5, 4.0), (1.5, 6.0), (3.0, 9.0)] {
        let lhs = cosine_integral(b).unwrap() - cosine_integral(a).unwrap();
        let rhs = gauss_legendre_64(|t| t.cos() / t, a, b);
        assert_close_rel_abs(lhs, rhs, 1e-13, 1e-13, &format!("Ci({b}) - Ci({a})"));
    }
}

// ============================================================================
// Ch. 7 (§7.2, §7.5, §7.19): Faddeeva, erfcx, Dawson, erfi, erf_inv & Voigt unit integral
// ============================================================================

#[test]
fn dlmf_ch7_faddeeva_dawson_erfi_erf_inv_and_voigt_normalization() {
    // oracle: analytical DLMF §7.2.E3 imaginary-axis identity w(i*y) == erfcx(y) for y >= 0.
    for &y in &[0.0_f64, 0.25, 1.0, 5.0, 20.0, 100.0] {
        let (re, im) = faddeeva_w(0.0, y).unwrap();
        assert_close_rel_abs(re, erfcx(y), 1e-13, 1e-14, &format!("Re w(0, {y}) == erfcx({y})"));
        assert_close_rel_abs(im, 0.0, 0.0, 1e-15, &format!("Im w(0, {y}) == 0"));
    }

    // oracle: analytical DLMF §7.2.E3 & §7.5.E1 real-axis identity w(x) == exp(-x^2) + i*(2/sqrt(pi))*F(x).
    for &x in &[-5.0_f64, -1.5, -0.3, 0.0, 0.3, 1.5, 5.0, 12.0] {
        let (re, im) = faddeeva_w(x, 0.0).unwrap();
        assert_close_rel_abs(re, (-x * x).exp(), 1e-13, 1e-15, &format!("Re w({x}, 0)"));
        assert_close_rel_abs(im, FRAC_2_SQRT_PI * dawson(x), 1e-13, 1e-14, &format!("Im w({x}, 0)"));
    }

    // oracle: analytical DLMF §7.5.E1 identity erfi(x) == (2 / sqrt(pi)) * exp(x^2) * dawson(x).
    for &x in &[-4.0_f64, -1.2, -0.2, 0.0, 0.2, 1.2, 4.0, 10.0] {
        let lhs = erfi(x).unwrap();
        let rhs = FRAC_2_SQRT_PI * (x * x).exp() * dawson(x);
        assert_close_rel_abs(lhs, rhs, 1e-13, 1e-14, &format!("erfi({x})"));
    }

    // oracle: analytical DLMF §7.17 inverse round-trip erf(erf_inv(x)) == x across (-1, 1).
    for &x in &[-0.999_999_f64, -0.9, -0.5, -1e-6, 0.0, 1e-6, 0.5, 0.9, 0.999_999] {
        let roundtrip = erf(erf_inv(x).unwrap());
        assert_close_rel_abs(roundtrip, x, 1e-13, 1e-14, &format!("erf(erf_inv({x}))"));
    }

    // oracle: analytical DLMF §7.19 normalized Voigt probability density integrates to 1 over (-inf, inf).
    let opts = QuadOptions { abs_tol: 1e-11, rel_tol: 1e-10, max_subdivisions: 400 };
    for &(sigma, gamma) in &[(1.0_f64, 0.5_f64), (0.3, 1.2), (2.5, 0.2), (1.0, 0.0), (0.0, 1.5)] {
        let scale = (sigma + gamma).max(0.5);
        // Even density integrated on [0, inf) via x = scale * tan(theta), theta in [0, pi/2).
        let half_integral = integrate_adaptive(
            |theta| {
                let c = theta.cos();
                let x = scale * theta.tan();
                let v = voigt_profile(x, sigma, gamma).unwrap();
                v * scale / (c * c)
            },
            0.0,
            FRAC_PI_2 - 1e-12,
            opts,
        )
        .unwrap();
        assert_close_rel_abs(2.0 * half_integral, 1.0, 1e-9, 1e-9, &format!("Voigt integral sigma={sigma} gamma={gamma}"));
    }
}

// ============================================================================
// Ch. 10 (§10.5, §10.16, §10.28, §10.47): Bessel Wronskians, closed forms, spherical & integer
// ============================================================================

#[test]
fn dlmf_ch10_bessel_wronskians_half_integer_spherical_and_integer_agreement() {
    // oracle: analytical DLMF §10.5.E2 Wronskian J_nu(x)*Y_{nu+1}(x) - J_{nu+1}(x)*Y_nu(x) == -2 / (pi * x).
    for &nu in &[-0.4_f64, 0.25, 0.5, 1.3, 3.7, 10.4] {
        for &x in &[0.5_f64, 2.0, 8.5, 25.0] {
            let j0 = bessel_j_nu(nu, x).unwrap();
            let j1 = bessel_j_nu(nu + 1.0, x).unwrap();
            let y0 = bessel_y_nu(nu, x).unwrap();
            let y1 = bessel_y_nu(nu + 1.0, x).unwrap();
            let wronskian = j0 * y1 - j1 * y0;
            assert_close_rel_abs(wronskian, -2.0 / (PI * x), 1e-11, 1e-12, &format!("J/Y Wronskian nu={nu} x={x}"));
        }
    }

    // oracle: analytical DLMF §10.28.E2 modified Wronskian I_nu(x)*K_{nu+1}(x) + I_{nu+1}(x)*K_nu(x) == 1/x.
    for &nu in &[-0.35_f64, 0.25, 0.5, 2.4, 7.8] {
        for &x in &[0.5_f64, 2.5, 12.0] {
            let i0 = bessel_i_nu(nu, x).unwrap();
            let i1 = bessel_i_nu(nu + 1.0, x).unwrap();
            let k0 = bessel_k_nu(nu, x).unwrap();
            let k1 = bessel_k_nu(nu + 1.0, x).unwrap();
            assert_close_rel_abs(i0 * k1 + i1 * k0, 1.0 / x, 1e-11, 1e-12, &format!("I/K Wronskian nu={nu} x={x}"));
        }
        // Scaled Wronskian holds even at large x where unscaled I/K overflow/underflow.
        for &x in &[0.5_f64, 12.0, 100.0, 500.0] {
            let is0 = bessel_i_nu_scaled(nu, x).unwrap();
            let is1 = bessel_i_nu_scaled(nu + 1.0, x).unwrap();
            let ks0 = bessel_k_nu_scaled(nu, x).unwrap();
            let ks1 = bessel_k_nu_scaled(nu + 1.0, x).unwrap();
            assert_close_rel_abs(is0 * ks1 + is1 * ks0, 1.0 / x, 1e-11, 1e-12, &format!("scaled I/K Wronskian nu={nu} x={x}"));
        }
    }

    // oracle: analytical DLMF §10.16.E1 & §10.39.E2 half-integer closed forms J_{1/2}, J_{-1/2}, K_{1/2}.
    for &x in &[0.25_f64, 1.0, 3.7, 15.0] {
        let j_half = bessel_j_nu(0.5, x).unwrap();
        assert_close_rel_abs(j_half, (2.0 / (PI * x)).sqrt() * x.sin(), 1e-13, 1e-14, &format!("J_1/2({x})"));
        let j_neg_half = bessel_j_nu(-0.5, x).unwrap();
        assert_close_rel_abs(j_neg_half, (2.0 / (PI * x)).sqrt() * x.cos(), 1e-13, 1e-14, &format!("J_-1/2({x})"));
        let k_half = bessel_k_nu(0.5, x).unwrap();
        assert_close_rel_abs(k_half, (PI / (2.0 * x)).sqrt() * (-x).exp(), 1e-13, 1e-14, &format!("K_1/2({x})"));
        let ks_half = bessel_k_nu_scaled(0.5, x).unwrap();
        assert_close_rel_abs(ks_half, (PI / (2.0 * x)).sqrt(), 1e-13, 1e-14, &format!("K_1/2_scaled({x})"));
    }

    // oracle: analytical DLMF §10.47.E3/4/7/9 spherical Bessel == sqrt(pi / (2x)) * cylindrical_{n + 1/2}(x).
    for n in [0_u32, 1, 3, 7] {
        let nu = f64::from(n) + 0.5;
        for &x in &[0.4_f64, 2.5, 10.0] {
            let pref = (PI / (2.0 * x)).sqrt();
            assert_close_rel_abs(spherical_bessel_j(n, x).unwrap(), pref * bessel_j_nu(nu, x).unwrap(), 1e-12, 1e-13, &format!("j_{n}({x})"));
            assert_close_rel_abs(spherical_bessel_y(n, x).unwrap(), pref * bessel_y_nu(nu, x).unwrap(), 1e-12, 1e-13, &format!("y_{n}({x})"));
            assert_close_rel_abs(spherical_bessel_i(n, x).unwrap(), pref * bessel_i_nu(nu, x).unwrap(), 1e-12, 1e-13, &format!("i_{n}({x})"));
            assert_close_rel_abs(spherical_bessel_k(n, x).unwrap(), pref * bessel_k_nu(nu, x).unwrap(), 1e-12, 1e-13, &format!("k_{n}({x})"));
        }
    }

    // oracle: analytical DLMF Ch. 10 integer-order routines agree with real-order routines at nu = n.
    for n in [0_i32, 1, 2, 5, -3] {
        let nu = f64::from(n);
        for &x in &[0.7_f64, 4.2, 14.0] {
            assert_close_rel_abs(bessel_j(n, x).unwrap(), bessel_j_nu(nu, x).unwrap(), 1e-12, 1e-13, &format!("J_{n}({x})"));
            assert_close_rel_abs(bessel_y(n, x).unwrap(), bessel_y_nu(nu, x).unwrap(), 1e-12, 1e-13, &format!("Y_{n}({x})"));
            assert_close_rel_abs(bessel_i(n, x).unwrap(), bessel_i_nu(nu, x).unwrap(), 1e-12, 1e-13, &format!("I_{n}({x})"));
            assert_close_rel_abs(bessel_k(n, x).unwrap(), bessel_k_nu(nu, x).unwrap(), 1e-12, 1e-13, &format!("K_{n}({x})"));
            assert_close_rel_abs(bessel_i_scaled(n, x).unwrap(), bessel_i_nu_scaled(nu, x).unwrap(), 1e-12, 1e-13, &format!("I_scaled_{n}({x})"));
            assert_close_rel_abs(bessel_k_scaled(n, x).unwrap(), bessel_k_nu_scaled(nu, x).unwrap(), 1e-12, 1e-13, &format!("K_scaled_{n}({x})"));
        }
    }
}

// ============================================================================
// Ch. 18 (§18.5, §18.7, §18.9 ↔ Ch. 13/15): Orthogonal polynomials & hypergeometric links
// ============================================================================

#[test]
fn dlmf_ch18_orthogonal_polynomial_orthogonality_and_hypergeometric_identities() {
    // oracle: analytical DLMF §18.3.1 Legendre orthogonality int_{-1}^1 P_m(x) P_n(x) dx == 2/(2n+1) delta_{mn}.
    for m in 0..=8_u32 {
        for n in 0..=8_u32 {
            let integral = gauss_legendre_64(|x| legendre_p(m, x).unwrap() * legendre_p(n, x).unwrap(), -1.0, 1.0);
            let expected = if m == n { 2.0 / f64::from(2 * n + 1) } else { 0.0 };
            assert_close_rel_abs(integral, expected, 1e-13, 1e-13, &format!("Legendre <P_{m}, P_{n}>"));
        }
    }

    // oracle: analytical DLMF §13.6.E19 / §18.5.E12 Laguerre L_n^{(alpha)}(x) == C(n+alpha, n) * 1F1(-n, alpha+1, x).
    for &alpha in &[0.0_f64, 0.5, 2.25] {
        for n in [0_u32, 1, 3, 6] {
            let binom = pochhammer(alpha + 1.0, n).unwrap() / factorial(n).unwrap();
            for &x in &[-1.2_f64, 0.0, 0.75, 3.5] {
                let lhs = laguerre_l(n, alpha, x).unwrap();
                let rhs = binom * hyp1f1(-f64::from(n), alpha + 1.0, x).unwrap();
                assert_close_rel_abs(lhs, rhs, 1e-12, 1e-12, &format!("L_{n}^({alpha})({x}) vs 1F1"));
            }
        }
    }

    // oracle: analytical DLMF §15.4.E3 / §18.5.E7 Chebyshev T_n(x) == 2F1(-n, n, 1/2, (1 - x)/2).
    // Near x = -1 (z = (1 - x)/2 -> 1), the terminating 2F1 alternating sum has condition number
    // O(10^4) at n = 7, so 1e-11 bounds the expected ~4-digit cancellation in 2F1.
    for n in [0_u32, 1, 2, 4, 7] {
        let nf = f64::from(n);
        for &x in &[-0.85_f64, -0.3, 0.0, 0.4, 0.85] {
            let lhs = chebyshev_t(n, x).unwrap();
            let rhs = hyp2f1(-nf, nf, 0.5, 0.5 * (1.0 - x)).unwrap();
            assert_close_rel_abs(lhs, rhs, 1e-11, 1e-11, &format!("T_{n}({x}) vs 2F1"));
        }
    }

    // oracle: analytical DLMF §18.7.E19 Hermite H_n(x) == 2^{n/2} * He_n(sqrt(2) * x).
    for n in 0..=10_u32 {
        let scale = SQRT_2.powi(i32::try_from(n).unwrap());
        for &x in &[-2.5_f64, -0.7, 0.0, 0.8, 3.0] {
            let lhs = hermite_h(n, x).unwrap();
            let rhs = scale * hermite_he(n, SQRT_2 * x).unwrap();
            assert_close_rel_abs(lhs, rhs, 1e-12, 1e-12, &format!("H_{n}({x}) vs He_{n}"));
        }
    }
}

// ============================================================================
// Unified work-budget sweep across all new R43.1–R43.6 iterative routines
// ============================================================================

fn assert_work_budget_f64(name: &str, f: impl Fn() -> Result<f64, MathError>) {
    // oracle: analytical unmetered vs sufficiently-metered evaluation must be bit-identical,
    // and tight work budget must abort with MathError::NotConverged and exceeded == true.
    let reference = f().unwrap_or_else(|e| panic!("{name}: unmetered call failed: {e:?}"));

    let (ok_res, used_ok, exceeded_ok) = with_math_work_budget(50_000, &f);
    let ok_val = ok_res.unwrap_or_else(|e| panic!("{name}: sufficient budget failed: {e:?}"));
    assert!(!exceeded_ok, "{name}: sufficient budget unexpectedly exceeded (used={used_ok})");
    assert_eq!(ok_val.to_bits(), reference.to_bits(), "{name}: metered value differs from unmetered reference");

    let (tight_res, _used_tight, exceeded_tight) = with_math_work_budget(0, &f);
    assert!(exceeded_tight, "{name}: zero work budget did not flag exceeded");
    assert!(
        matches!(tight_res, Err(MathError::NotConverged { .. })),
        "{name}: zero work budget expected Err(MathError::NotConverged), got {tight_res:?}"
    );
}

#[test]
fn dlmf_all_new_iterative_routines_honor_math_work_budget() {
    assert_work_budget_f64("trigamma", || trigamma(0.35));
    assert_work_budget_f64("polygamma", || polygamma(3, 0.75));
    assert_work_budget_f64("pochhammer", || pochhammer(1.5, 25));
    assert_work_budget_f64("lambert_w0", || lambert_w0(2.5));
    assert_work_budget_f64("lambert_wm1", || lambert_wm1(-0.15));
    assert_work_budget_f64("expint_e1", || expint_e1(1.25));
    assert_work_budget_f64("expint_ei", || expint_ei(2.5));
    assert_work_budget_f64("expint_en", || expint_en(5, 1.5));
    assert_work_budget_f64("sine_integral", || sine_integral(3.5));
    assert_work_budget_f64("cosine_integral", || cosine_integral(3.5));
    assert_work_budget_f64("bessel_j_nu", || bessel_j_nu(2.3, 4.5));
    assert_work_budget_f64("bessel_k_nu_scaled", || bessel_k_nu_scaled(2.3, 4.5));
    assert_work_budget_f64("spherical_bessel_j", || spherical_bessel_j(8, 3.5));
    assert_work_budget_f64("legendre_p", || legendre_p(12, 0.45));
    assert_work_budget_f64("laguerre_l", || laguerre_l(10, 1.5, 2.5));
    assert_work_budget_f64("hermite_h", || hermite_h(10, 1.25));

    // oracle: analytical faddeeva_w returns (re, im), verified bit-identical and aborting under tight budget.
    let ref_w = faddeeva_w(1.2, 0.4).unwrap();
    let (ok_w, _, exc_ok) = with_math_work_budget(50_000, || faddeeva_w(1.2, 0.4));
    let (ok_re, ok_im) = ok_w.unwrap();
    assert!(!exc_ok, "faddeeva_w: sufficient budget exceeded");
    assert_eq!(ok_re.to_bits(), ref_w.0.to_bits(), "faddeeva_w re bit mismatch");
    assert_eq!(ok_im.to_bits(), ref_w.1.to_bits(), "faddeeva_w im bit mismatch");
    let (tight_w, _, exc_tight) = with_math_work_budget(0, || faddeeva_w(1.2, 0.4));
    assert!(exc_tight, "faddeeva_w: zero budget did not flag exceeded");
    assert!(matches!(tight_w, Err(MathError::NotConverged { .. })), "faddeeva_w: expected NotConverged, got {tight_w:?}");
}
