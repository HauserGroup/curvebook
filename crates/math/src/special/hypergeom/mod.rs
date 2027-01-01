//! Confluent (`hyp1f1`, `confluent_u`) and Gauss (`hyp2f1`) hypergeometric functions in pure
//! IEEE-754 `f64`.
//!
//! References:
//! - NIST Digital Library of Mathematical Functions (DLMF), Ch. 13 (Confluent Hypergeometric
//!   Functions) and Ch. 15 (Hypergeometric Function), `https://dlmf.nist.gov/13`,
//!   `https://dlmf.nist.gov/15`.
//! - Gil, A., Segura, J., & Temme, N. M. (2007). *Numerical Methods for Special Functions*.
//!   SIAM, §6.6.2 & §6.7.2 (pp. 183–188, Alg. 6.2, eqs. 6.73–6.74).
//! - Pearson, J. W., Olver, S., & Porter, M. A. (2017). Numerical methods for the computation of
//!   the confluent and Gauss hypergeometric functions. *Numerical Algorithms*, 74(3), 821-866.
//!   `doi:10.1007/s11075-016-0173-0`.
//! - Trefethen, L. N., & Weideman, J. A. C. (2014). The exponentially convergent trapezoidal rule.
//!   *SIAM Review*, 56(3), 385-458. `doi:10.1137/130932132`.

mod confluent;
mod gauss;

pub use confluent::{confluent_u, hyp1f1};
pub use gauss::hyp2f1;

use crate::SafeClamp;
use crate::error::MathError;
pub(super) use crate::special::dd::{LN_SCALE, SCALE_DN, SCALE_UP};
use crate::special::work_budget::charge_math_work_step;

pub(super) const MAX_HYPER_ITERS: usize = 16_384;
pub(super) const MAX_POLY_DEG: usize = 10_000;
pub(super) const MAX_CONTIGUOUS_STEPS: usize = 10_000;
pub(super) const MAX_INT_D_DIRECT: i64 = 2_000;

pub(super) const EXP_OVERFLOW_LN: f64 = 709.782_712_893_384;
/// Cancellation threshold in binary64 series before switching to an extended-precision or
/// recurrence/Bessel method (~11+ digits retained below this ratio).
pub(super) const CANC_F64_SWITCH: f64 = 1e5;
/// Hard cancellation ceiling in binary64 when no fallback succeeds (refuse to return garbage).
pub(super) const CANC_F64_REJECT: f64 = 1e7;
/// Hard cancellation ceiling in double-double (~31 decimal digits -> >= 13 digits retained).
pub(super) const CANC_DD_REJECT: f64 = 1e18;

pub(super) fn rescale_triple(a: &mut f64, b: &mut f64, c: &mut f64, ln_scale: &mut f64) {
    let peak = a.abs().max(b.abs());
    if peak > 1e150 {
        *a *= SCALE_DN;
        *b *= SCALE_DN;
        *c *= SCALE_DN;
        *ln_scale += LN_SCALE;
    } else if peak > 0.0 && peak < 1e-150 {
        *a *= SCALE_UP;
        *b *= SCALE_UP;
        *c *= SCALE_UP;
        *ln_scale -= LN_SCALE;
    }
}

pub(super) fn is_nonpos_int(v: f64) -> bool {
    v.is_finite() && v <= 0.0 && v.fract() == 0.0
}

pub(super) fn try_nonpos_int_deg(v: f64, algorithm: &'static str) -> Result<Option<usize>, MathError> {
    if !v.is_finite() || v > 0.0 || v.fract() != 0.0 {
        return Ok(None);
    }
    let mag = -v;
    if mag > MAX_POLY_DEG as f64 {
        return Err(MathError::NotConverged { algorithm, iterations: MAX_POLY_DEG });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(Some(mag as usize))
}

/// Compute `(ln |Gamma(x)|, sign(Gamma(x)))` for any finite `x` that is not a non-positive integer,
/// delegating to [`crate::special::gamma::ln_gamma_sign`] and mapping domain rejections to
/// [`MathError::InvalidParameter`] for hypergeometric parameter reporting (DLMF §5.5.3).
pub(super) fn ln_gamma_sign(x: f64) -> Result<(f64, f64), MathError> {
    crate::special::gamma::ln_gamma_sign(x).map(|(lg, sign)| (lg, f64::from(sign))).map_err(|_| MathError::InvalidParameter { name: "x", value: x })
}

pub(super) fn signed_exp(ln_abs: f64, sign: f64) -> f64 {
    if sign == 0.0 || ln_abs == f64::NEG_INFINITY {
        return 0.0;
    }
    if ln_abs > EXP_OVERFLOW_LN {
        return f64::INFINITY.copysign(sign);
    }
    sign * ln_abs.exp()
}

pub(super) fn rescale_pair(a: &mut f64, b: &mut f64, ln_scale: &mut f64) {
    let peak = a.abs().max(b.abs());
    if peak > 1e150 {
        *a *= SCALE_DN;
        *b *= SCALE_DN;
        *ln_scale += LN_SCALE;
    } else if peak > 0.0 && peak < 1e-150 {
        *a *= SCALE_UP;
        *b *= SCALE_UP;
        *ln_scale -= LN_SCALE;
    }
}

pub(super) struct LogTrapConfig {
    pub(super) s_lo_start: f64,
    pub(super) s_hi_start: f64,
    pub(super) left_scan_step: f64,
    pub(super) right_scan_step: f64,
    pub(super) peak_est: f64,
    pub(super) h0: f64,
    pub(super) algorithm: &'static str,
}

/// Adaptive bracket-scan + log-sum-exp trapezoidal rule on a smooth log-integrand `phi(s)`,
/// reusing even nodes on each grid doubling (Trefethen & Weideman 2014).
pub(super) fn integrate_log_sum_exp_trap<F>(cfg: LogTrapConfig, mut phi: F) -> Result<f64, MathError>
where
    F: FnMut(f64) -> f64,
{
    let mut peak_est = cfg.peak_est;
    let mut s_lo = cfg.s_lo_start;
    while s_lo > -700.0 {
        charge_math_work_step()?;
        let v = phi(s_lo);
        if v > peak_est {
            peak_est = v;
        }
        if !v.is_finite() || v < peak_est - 50.0 {
            break;
        }
        s_lo -= cfg.left_scan_step;
    }

    let mut s_hi = cfg.s_hi_start;
    while s_hi < 700.0 {
        charge_math_work_step()?;
        let v = phi(s_hi);
        if v > peak_est {
            peak_est = v;
        }
        if !v.is_finite() || v < peak_est - 50.0 {
            break;
        }
        s_hi += cfg.right_scan_step;
    }

    let span = s_hi - s_lo;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut n_steps = ((span / cfg.h0).ceil() as usize).clamp_or_lo(32, 4_096);

    let mut max_p = f64::NEG_INFINITY;
    let mut total = 0.0_f64;
    let accum_log_point = |p: f64, max_p: &mut f64, total: &mut f64| {
        if !p.is_finite() {
            return;
        }
        if p > *max_p {
            if max_p.is_finite() {
                *total *= (*max_p - p).exp();
            }
            *max_p = p;
            *total += 1.0;
        } else if p - *max_p > -45.0 {
            *total += (p - *max_p).exp();
        }
    };

    let mut step = span / (n_steps as f64);
    for k in 0..=n_steps {
        charge_math_work_step()?;
        accum_log_point(phi(s_lo + (k as f64) * step), &mut max_p, &mut total);
    }
    let mut prev_ln = if max_p.is_finite() && total > 0.0 { max_p + (step * total).ln() } else { f64::NEG_INFINITY };

    let mut last_diff = f64::INFINITY;
    for _ in 0..7 {
        n_steps *= 2;
        step = span / (n_steps as f64);
        for k in (1..n_steps).step_by(2) {
            charge_math_work_step()?;
            accum_log_point(phi(s_lo + (k as f64) * step), &mut max_p, &mut total);
        }
        let curr_ln = if max_p.is_finite() && total > 0.0 { max_p + (step * total).ln() } else { f64::NEG_INFINITY };
        last_diff = if curr_ln.is_finite() && prev_ln.is_finite() { (curr_ln - prev_ln).abs() } else { f64::INFINITY };
        if last_diff <= 1e-13 {
            return Ok(curr_ln);
        }
        prev_ln = curr_ln;
    }
    if !prev_ln.is_finite() || !last_diff.is_finite() || last_diff > 1e-8 {
        return Err(MathError::NotConverged { algorithm: cfg.algorithm, iterations: n_steps });
    }
    Ok(prev_ln)
}

#[cfg(test)]
mod tests {
    use super::{LN_SCALE, confluent_u, hyp1f1, hyp2f1, rescale_pair};

    #[test]
    fn hyp1f1_matches_exact_analytical_identities() {
        // M(a, a, x) = exp(x)
        for &x in &[-5.0_f64, -0.5, 0.0, 1.5, 4.0] {
            assert!((hyp1f1(2.5, 2.5, x).unwrap() - x.exp()).abs() <= 1e-13 * x.exp());
        }
        // M(1, 2, x) = (exp(x) - 1) / x
        for &x in &[-4.0_f64, -0.25, 0.5, 3.0] {
            let expected = x.exp_m1() / x;
            assert!((hyp1f1(1.0, 2.0, x).unwrap() - expected).abs() <= 1e-13 * expected.abs());
        }
        // Laguerre polynomial L_2^{(0)}(x) = M(-2, 1, x) = 1 - 2x + x^2 / 2
        assert!((hyp1f1(-2.0, 1.0, 3.0).unwrap() - (1.0 - 6.0 + 4.5)).abs() < 1e-14);
        // Regression: x > 0, a < 0, b > 0 must NOT apply Kummer's transform (avoids catastrophic cancellation).
        // Cross-check M(-0.5, 1.5, x) via DLMF §13.2.34 Wronskian with U(a, b, x):
        //   M(a, b, x) * U(a + 1, b + 1, x) + (1 / b) * M(a + 1, b + 1, x) * U(a, b, x)
        //     = Gamma(b) / Gamma(a + 1) * x^{-b} * exp(x)
        // Plus exact contiguous check: M(-0.5, 1.5, x) = 0.5 * (exp(x) + (1 - 2x) * M(0.5, 1.5, x)) ->
        // verified directly against exact Wronskian (free of subtraction cancellation!).
        for &x in &[5.0_f64, 20.0, 30.0, 40.0] {
            let m_val = hyp1f1(-0.5, 1.5, x).unwrap();
            assert!(m_val < 0.0, "M(-0.5, 1.5, {x}) must be negative, got {m_val}");
            let m_next = hyp1f1(0.5, 2.5, x).unwrap();
            let u_val = confluent_u(-0.5, 1.5, x).unwrap();
            let u_next = confluent_u(0.5, 2.5, x).unwrap();
            let lhs = m_val * u_next + (1.0 / 1.5) * m_next * u_val;
            let rhs = 0.5 * x.powf(-1.5) * x.exp();
            assert!((lhs - rhs).abs() <= 1e-12 * rhs.abs(), "Wronskian mismatch at x={x}: lhs={lhs} vs rhs={rhs}");
        }
        let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
            "crates/math/tests/oracles/math_src_mpmath.json",
            include_str!("../../../tests/oracles/math_src_mpmath.json"),
        )
        .unwrap();
        for case_id in ["hyp1f1_neg0_5_1_5_x20", "hyp1f1_neg0_5_1_5_x30", "hyp1f1_neg0_5_1_5_x40"] {
            let case = cf.case(case_id).unwrap();
            let a = case.input_f64(&cf.file, "a").unwrap();
            let b = case.input_f64(&cf.file, "b").unwrap();
            let x = case.input_f64(&cf.file, "x").unwrap();
            cf.assert_single(case_id, hyp1f1(a, b, x).unwrap());
        }
        // Negative x with b < a (Kummer avoids alternating cancellation):
        // M(5, 1.5, -20) = exp(-20) * M(-3.5, 1.5, 20)
        let m_neg = hyp1f1(5.0, 1.5, -20.0).unwrap();
        let m_kummer = (-20.0_f64).exp() * hyp1f1(-3.5, 1.5, 20.0).unwrap();
        assert!((m_neg - m_kummer).abs() <= 1e-13 * m_kummer.abs());
        assert!(hyp1f1(1.0, 0.0, 1.0).is_err());
        assert!(hyp1f1(1.0, -2.0, 1.0).is_err());
    }

    #[test]
    fn confluent_u_matches_exact_identities_including_integer_b() {
        // U(a, a + 1, x) = x^{-a} (DLMF §13.6.4), including small positive a (regression for left-tail truncation)
        for &(a, x) in
            &[(1e-6_f64, 2.0_f64), (1e-4, 2.0), (0.01, 2.0), (0.05, 2.0), (0.5, 2.0), (1.5, 0.5), (2.0, 3.0), (3.0, 10.0), (-0.99, 2.0), (-1.5, 2.5)]
        {
            let expected = x.powf(-a);
            let actual = confluent_u(a, a + 1.0, x).unwrap();
            assert!((actual - expected).abs() <= 1e-12 * expected.abs(), "a={a}, x={x}: {actual} vs {expected}");
        }
        // Small a with non-trivial b != a + 1: verify DLMF §13.3.7 recurrence U(a - 1, b, x) = (x + 2a - b) U(a, b, x) - a(1 + a - b) U(a + 1, b, x)
        // via Kummer's U(a, b, x) = x^{1 - b} U(a - b + 1, 2 - b, x) (DLMF §13.2.40):
        for &(a, b, x) in &[(0.01_f64, 0.5_f64, 2.0_f64), (0.05, 3.0, 1.5), (0.01, -2.5, 2.0)] {
            let lhs = confluent_u(a, b, x).unwrap();
            let rhs = x.powf(1.0 - b) * confluent_u(a - b + 1.0, 2.0 - b, x).unwrap();
            assert!((lhs - rhs).abs() <= 1e-11 * lhs.abs(), "Kummer U reflection a={a}, b={b}, x={x}: {lhs} vs {rhs}");
        }
        // U(1, 1, x) = e^x * E_1(x); at x = 1, e * E_1(1) = 0.5963473623231941 (DLMF §6.2 / §13.6.6)
        let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
            "crates/math/tests/oracles/published_tables.json",
            include_str!("../../../tests/oracles/published_tables.json"),
        )
        .unwrap();
        let case = cf.case("confluent_u_1_1_1").unwrap();
        let a = case.input_f64(&cf.file, "a").unwrap();
        let b = case.input_f64(&cf.file, "b").unwrap();
        let x = case.input_f64(&cf.file, "x").unwrap();
        cf.assert_single("confluent_u_1_1_1", confluent_u(a, b, x).unwrap());
        // Polynomial U(-2, 1, x) = 2 - 4x + x^2 = 2! L_2(x)
        assert!((confluent_u(-2.0, 1.0, 3.0).unwrap() - (2.0 - 12.0 + 9.0)).abs() < 1e-14);
        // x == 0 with b < 1 and a - b + 1 non-positive integer -> 0
        assert_eq!(confluent_u(-1.5, 0.5, 0.0).unwrap(), 0.0);
        assert!(confluent_u(0.5, 1.0, 0.0).is_err());
        assert!(confluent_u(0.5, 1.0, -1.0).is_err());
    }

    #[test]
    fn hyp2f1_matches_exact_identities_across_full_real_domain() {
        // 2F1(1, 1; 2; x) = -ln(1 - x) / x (integer c - a - b = 0!)
        for &x in &[-5.0_f64, -1.5, -0.75, -0.25, 0.25, 0.75, 0.95] {
            let expected = -((-x).ln_1p()) / x;
            let actual = hyp2f1(1.0, 1.0, 2.0, x).unwrap();
            assert!((actual - expected).abs() <= 1e-12 * expected.abs(), "x={x}: {actual} vs {expected}");
        }
        // 2F1(0.5, 1; 1.5; -x^2) = atan(x) / x
        for &u in &[0.3_f64, 0.8, 1.5, 3.0] {
            let expected = u.atan() / u;
            let actual = hyp2f1(0.5, 1.0, 1.5, -(u * u)).unwrap();
            assert!((actual - expected).abs() <= 1e-12 * expected.abs(), "u={u}: {actual} vs {expected}");
        }
        // Regression: c - a or c - b being a non-positive integer (0, -1, -2, ...) across x == 1, 0.5 < x < 1, and x < -1.
        assert!((hyp2f1(2.0, 0.5, 2.0, 0.75).unwrap() - 2.0).abs() < 1e-14);
        assert!((hyp2f1(0.5, 2.0, 2.0, 0.75).unwrap() - 2.0).abs() < 1e-14);
        assert!((hyp2f1(2.0, 1.5, 2.0, -2.0).unwrap() - 3.0_f64.powf(-1.5)).abs() < 1e-14);
        assert!((hyp2f1(1.5, 2.0, 2.0, -2.0).unwrap() - 3.0_f64.powf(-1.5)).abs() < 1e-14);
        assert_eq!(hyp2f1(1.5, -0.5, 1.5, 1.0).unwrap(), 0.0);
        assert_eq!(hyp2f1(-0.5, 1.5, 1.5, 1.0).unwrap(), 0.0);
        // Non-zero negative integer c - a = -1: 2F1(3, b; 2; x) = (1 - x)^{-b - 1} * (1 + (b/2 - 1) * x)
        for &(b, x) in &[(0.5_f64, 0.75_f64), (1.5, -2.0), (1.0, 0.75), (2.5, 0.8)] {
            let expected = (1.0 - x).powf(-b - 1.0) * (1.0 + (0.5 * b - 1.0) * x);
            let actual_ab = hyp2f1(3.0, b, 2.0, x).unwrap();
            let actual_ba = hyp2f1(b, 3.0, 2.0, x).unwrap();
            assert!((actual_ab - expected).abs() <= 1e-12 * expected.abs(), "2F1(3,{b};2;{x}): {actual_ab} vs {expected}");
            assert!((actual_ba - expected).abs() <= 1e-12 * expected.abs(), "2F1({b},3;2;{x}): {actual_ba} vs {expected}");
        }
        assert_eq!(hyp2f1(3.0, -1.5, 2.0, 1.0).unwrap(), 0.0);
        // Gauss summation at x = 1: 2F1(0.5, 0.5; 2.0; 1) = Gamma(2) * Gamma(1) / Gamma(1.5)^2 = 4 / pi
        assert!((hyp2f1(0.5, 0.5, 2.0, 1.0).unwrap() - 4.0 / std::f64::consts::PI).abs() < 1e-13);
        // Polynomial at x = 5: 2F1(-2, 3; 1; 5) = 1 - 6*5 + 6*25 = 121
        assert!((hyp2f1(-2.0, 3.0, 1.0, 5.0).unwrap() - 121.0).abs() < 1e-12);
        assert!(hyp2f1(1.0, 1.0, 2.0, 1.0).is_err());
        assert!(hyp2f1(0.5, 0.5, 2.0, 1.5).is_err());
        assert!(hyp2f1(1.0, 1.0, 0.0, 0.2).is_err());
    }

    #[test]
    fn hyp1f1_and_hyp2f1_guard_subnormal_underflow_and_exact_polynomial_cancellation() {
        // oracle: analytical (DLMF §13.2.2, §15.2.1, §15.4.6)
        // Subnormal term underflow before the growth peak must return Err rather than silently 1.0.
        assert!(
            matches!(hyp1f1(1e-321, 1000.0, 3000.0), Err(crate::error::MathError::NotConverged { .. })),
            "hyp1f1(1e-321, 1000, 3000) must reject premature subnormal underflow"
        );
        // Factored ratios avoid premature intermediate `a * b` underflow on `2F1(1e-170, 1e-170; 1e-300; 0.5)`
        // (exact value `1 + 1e-40 * ln(2)`), while genuine pre-peak term underflow still returns `Err`.
        assert_eq!(hyp2f1(1e-170, 1e-170, 1e-300, 0.5).unwrap(), 1.0);
        assert!(
            matches!(hyp2f1(1e-323, 1e-3, -10.5, 0.5), Err(crate::error::MathError::NotConverged { algorithm: "hyp2f1_series_underflow", .. })),
            "hyp2f1(1e-323, 1e-3, -10.5, 0.5) must reject premature subnormal underflow"
        );
        // Subnormal underflow strictly past growth peak (future_bound < 0.9 / 1.0) legitimately converges to 1.0.
        assert_eq!(hyp1f1(1e-322, 10.0, 1.0).unwrap(), 1.0);
        assert_eq!(hyp2f1(1e-322, 1.0, 10.0, 0.5).unwrap(), 1.0);

        // Exact terminating polynomial zeros must return 0.0 rather than failing cancellation checks.
        assert_eq!(hyp1f1(-1.0, 2.0, 2.0).unwrap(), 0.0);
        assert_eq!(hyp2f1(-1.0, 2.0, 1.0, 0.5).unwrap(), 0.0);

        // Exact binomial reduction 2F1(-20, 1; 1; 0.99) = (1 - 0.99)^20 (DLMF §15.4.6).
        let expected_binom = (1.0 - 0.99_f64).powi(20);
        let got_binom = hyp2f1(-20.0, 1.0, 1.0, 0.99).unwrap();
        assert!((got_binom - expected_binom).abs() <= 1e-13 * expected_binom, "hyp2f1(-20, 1, 1, 0.99): got {got_binom:e} vs {expected_binom:e}");

        // Near-root Laguerre polynomial M(-2, 1, x) = 1 - 2x + x^2/2 evaluated at IEEE-754 x = 2 - sqrt(2).
        // Exact rational value at x_f64 = 0.5857864376269049 is 1.3671617315323846e-16.
        let x_root = 2.0 - 2.0_f64.sqrt();
        let expected_lag = 1.367_161_731_532_384_6e-16;
        let got_lag = hyp1f1(-2.0, 1.0, x_root).unwrap();
        assert!((got_lag - expected_lag).abs() <= 1e-13 * expected_lag, "hyp1f1(-2, 1, 2-sqrt(2)): got {got_lag:e} vs {expected_lag:e}");
    }

    #[test]
    fn rescale_pair_preserves_log_value_across_overflow_and_underflow() {
        let (orig_a, orig_b) = (4.0e200_f64, -1.5e199_f64);
        let (mut a, mut b, mut ln_scale) = (orig_a, orig_b, 0.0_f64);
        rescale_pair(&mut a, &mut b, &mut ln_scale);
        assert!((ln_scale - LN_SCALE).abs() < 1e-14);
        assert!(a.abs() < 1e150 && a.abs() > 1.0);
        assert!((a.ln() + ln_scale - orig_a.ln()).abs() < 1e-13);
        assert!(((-b).ln() + ln_scale - (-orig_b).ln()).abs() < 1e-13);

        let (small_a, small_b) = (2.5e-200_f64, 7.5e-202_f64);
        let (mut a, mut b, mut ln_scale) = (small_a, small_b, 0.0_f64);
        rescale_pair(&mut a, &mut b, &mut ln_scale);
        assert!((ln_scale + LN_SCALE).abs() < 1e-14);
        assert!(a.abs() > 1e-150 && a.abs() < 1.0);
        assert!((a.ln() + ln_scale - small_a.ln()).abs() < 1e-13);
        assert!((b.ln() + ln_scale - small_b.ln()).abs() < 1e-13);
    }

    #[test]
    fn hyp2f1_rejects_unconverged_extreme_parameter_integrals() {
        // oracle: analytical (DLMF §15.12; Gil, Segura & Temme 2007, §6.7.2, eqs. 6.73-6.74)
        // Large-parameter limit: 2F1(1, b; k*b; x) -> 1 / (1 - x / k) as b -> inf (DLMF §15.12).
        // Moderate and extreme a = 1 parameters converge accurately via Gauss's continued fraction.
        let ok_val = hyp2f1(1.0, 1e8, 2e8, 0.9).unwrap();
        let limit_2 = 1.0 / (1.0 - 0.9 / 2.0);
        assert!((ok_val - limit_2).abs() <= 1e-7 * limit_2, "hyp2f1(1, 1e8, 2e8, 0.9)={ok_val}, limit={limit_2}");

        for &(b, c, k) in &[(1e12_f64, 2e12_f64, 2.0_f64), (1e13_f64, 3e13_f64, 3.0_f64)] {
            let limit = 1.0 / (1.0 - 0.9 / k);
            let got = hyp2f1(1.0, b, c, 0.9).unwrap();
            assert!((got - limit).abs() <= 1e-12 * limit, "hyp2f1(1, {b:e}, {c:e}, 0.9)={got:.16}, limit={limit:.16}");
            // Symmetric argument order must match identically.
            assert_eq!(hyp2f1(b, 1.0, c, 0.9).unwrap(), got);
        }

        // Non-`a = 1` extreme parameters where the fixed-depth Euler trapezoidal rule does not
        // settle must still return NotConverged rather than silently returning an inaccurate estimate.
        for &(b, c) in &[(1e12_f64, 2e12_f64), (1e13_f64, 3e13_f64)] {
            let res = hyp2f1(1.5, b, c, 0.9);
            assert!(
                matches!(res, Err(crate::error::MathError::NotConverged { .. })),
                "expected NotConverged for hyp2f1(1.5, {b:e}, {c:e}, 0.9), got {res:?}"
            );
        }
    }

    #[test]
    fn hyp2f1_a1_gauss_cf_handles_extreme_negative_and_super_c_parameters() {
        // oracle: analytical (DLMF §15.4.1, §15.4.5, §15.12; Gil, Segura & Temme 2007, §6.7.2)
        // Closed-form identities across full real domain including near-1 and large negative x.
        for &x in &[-50.0_f64, -5.0, -0.75, 0.5, 0.9, 0.99] {
            let expected = -((-x).ln_1p()) / x;
            let got = hyp2f1(1.0, 1.0, 2.0, x).unwrap();
            assert!((got - expected).abs() <= 1e-12 * expected.abs(), "2F1(1,1;2;{x}): got={got:.16} vs {expected:.16}");
        }
        for &u in &[0.25_f64, 1.0, 3.0, 10.0] {
            let expected = u.atan() / u;
            let got = hyp2f1(1.0, 0.5, 1.5, -(u * u)).unwrap();
            assert!((got - expected).abs() <= 1e-12 * expected.abs(), "2F1(1,0.5;1.5;-u^2) at u={u}: got={got:.16} vs {expected:.16}");
        }

        // Large b, c ~ 1e12..1e200 across positive b < c, b > c (with b*x < c), negative b,
        // non-integer c - 1 - b, and negative x (via Pfaff transform into hyp2f1_near_one_scaled).
        for &(b, c, x) in &[
            (1e12_f64, 2e12_f64, 0.9_f64),
            (1e12, 2e12 + 0.5, 0.9),
            (1e200, 2e200, 0.9),
            (1e200, 3e200, 0.95),
            (1.05e12, 1e12, 0.9),
            (-1e12 - 0.5, 2e12, 0.9),
            (-2e12 - 0.5, 1e12, 0.9),
            (1e12, 2e12, -5.0),
        ] {
            let limit = 1.0 / (1.0 - (b / c) * x);
            let got = hyp2f1(1.0, b, c, x).unwrap();
            let tol = if b.abs().max(c) >= 1e150 { 1e-13 } else { 1e-10 };
            assert!((got - limit).abs() <= tol * limit.abs(), "hyp2f1(1, {b:e}, {c:e}, {x}): got={got:.16} vs {limit:.16}");
        }

        // Moderate b > c (both exact rational b = c + 1 and non-integer b > c with b*x >= c) must
        // stay accurate without Gauss CF false convergence.
        let got_super_int = hyp2f1(1.0, 11.0, 10.0, 0.9).unwrap();
        let exp_super_int = (1.0 - 0.9 * (9.0 / 10.0)) / (0.1_f64 * 0.1_f64);
        assert!((got_super_int - exp_super_int).abs() <= 1e-12 * exp_super_int);
        // 2F1(1, 3.5; 2; 0.9) via exact DLMF §15.8.4 closed form:
        // = Gamma(2)Gamma(-2.5)/(Gamma(1)Gamma(-1.5)) * 2F1(1,3.5;3.5;0.1) + Gamma(2)Gamma(2.5)/(Gamma(1)Gamma(3.5)) * 0.1^{-2.5} * 2F1(1,-1.5;-1.5;0.1)
        // = (-1 / 2.5) * (1 - 0.1)^{-1} + (1 / 2.5) * 0.1^{-2.5} * 0.9^{-1}
        let exp_super_nonint = (-0.4 + 0.4 * 0.1_f64.powf(-2.5)) / 0.9;
        let got_super_nonint = hyp2f1(1.0, 3.5, 2.0, 0.9).unwrap();
        assert!(
            (got_super_nonint - exp_super_nonint).abs() <= 1e-12 * exp_super_nonint,
            "hyp2f1(1, 3.5, 2, 0.9): got={got_super_nonint:.16} vs {exp_super_nonint:.16}"
        );

        // Negative b with moderate c: 2F1(1, -2.5; 1.5; 0.9) via exact DLMF §15.8.4 closed form:
        // c - a - b = 3 is integer; cross-check against Euler integral identity 2F1(1, -2.5; 1.5; x)
        // = 0.5 * int_0^1 (1 - t)^{-0.5} (1 - x t)^{2.5} dt, or exact DLMF §15.8.10 / recurrence:
        // Check contiguous identity (DLMF §15.5.11): (c - b) F(1, b - 1; c; x) + (2b - c + (1 - b) x) F(1, b; c; x) - b (1 - x) F(1, b + 1; c; x) = 0.
        let b_neg = -2.5_f64;
        let c_neg = 1.5_f64;
        let x_neg = 0.9_f64;
        let f_m = hyp2f1(1.0, b_neg - 1.0, c_neg, x_neg).unwrap();
        let f_0 = hyp2f1(1.0, b_neg, c_neg, x_neg).unwrap();
        let f_p = hyp2f1(1.0, b_neg + 1.0, c_neg, x_neg).unwrap();
        let residual = (c_neg - b_neg) * f_m + (2.0 * b_neg - c_neg + (1.0 - b_neg) * x_neg) * f_0 - b_neg * (1.0 - x_neg) * f_p;
        assert!(residual.abs() <= 1e-12, "contiguous identity residual={residual:e}");

        // Work-budget enforcement through public hyp2f1 hitting Gauss CF fast path.
        let (res, used, exceeded) = crate::special::work_budget::with_math_work_budget(1, || hyp2f1(1.0, 1e12, 2e12, 0.9));
        assert!(exceeded && used >= 1, "tight work budget must abort hyp2f1 Gauss CF");
        assert!(matches!(
            res,
            Err(crate::error::MathError::NotConverged { algorithm, .. }) if algorithm == crate::special::work_budget::WORK_BUDGET_ALGORITHM
        ));
    }

    #[test]
    fn hyp2f1_a1_gauss_cf_matches_mpmath_oracle() {
        let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
            "crates/math/tests/oracles/special_asymptotics.json",
            include_str!("../../../tests/oracles/special_asymptotics.json"),
        )
        .unwrap();
        let mut checked = 0_usize;
        for case in cf.cases.iter().filter(|c| c.id.starts_with("hyp2f1_cf_")) {
            let a = case.input_f64(&cf.file, "a").unwrap();
            let b = case.input_f64(&cf.file, "b").unwrap();
            let c = case.input_f64(&cf.file, "c").unwrap();
            let x = case.input_f64(&cf.file, "x").unwrap();
            let val_ab = hyp2f1(a, b, c, x).unwrap();
            let val_ba = hyp2f1(b, a, c, x).unwrap();
            cf.assert_single(&case.id, val_ab);
            cf.assert_single(&case.id, val_ba);
            assert_eq!(val_ab, val_ba, "{}: hyp2f1(a, b; c; x) must match hyp2f1(b, a; c; x)", case.id);
            checked += 1;
        }
        assert!(checked >= 6, "expected at least 6 hyp2f1_cf_* cases in special_asymptotics.json, checked {checked}");
    }

    #[test]
    fn ln_gamma_sign_and_hypergeom_preserve_precision_for_tiny_negative_arguments() {
        // oracle: analytical DLMF §5.5.3 (Gamma(x) ~ 1/x as x -> 0-) and DLMF §15.2.3
        // (lim_{c -> 0} c * 2F1(a, b; c; z) = a * b * z * 2F1(a + 1, b + 1; 2; z)).
        for &eps in &[1e-10_f64, 1e-15, 1e-20, 1e-100, f64::from_bits(1)] {
            let (lg, sg) = super::ln_gamma_sign(-eps).unwrap();
            assert_eq!(sg, -1.0, "sign(-{eps:e}) must be -1");
            let expected_lg = -eps.ln() + std::f64::consts::EULER_GAMMA * eps;
            assert!(lg.is_finite() && (lg - expected_lg).abs() <= 1e-13 * expected_lg.abs().max(1.0), "eps={eps:e}: lg={lg} vs {expected_lg}");
        }

        // Negative arguments near -1 preserve sign (+1 for (-2, -1), -1 for (-1, 0)) and accuracy.
        let d = 2.0_f64.powi(-40);
        let (lg_m1p, sg_m1p) = super::ln_gamma_sign(-1.0 + d).unwrap();
        let (lg_m1m, sg_m1m) = super::ln_gamma_sign(-1.0 - d).unwrap();
        assert_eq!(sg_m1p, -1.0);
        assert_eq!(sg_m1m, 1.0);
        assert!((lg_m1p - (-d.ln())).abs() < 1e-10);
        assert!((lg_m1m - (-d.ln())).abs() < 1e-10);

        // End-to-end hyp2f1 with c in (-2^-53, 0): DLMF §15.2.3 exact pole-residue identity.
        let c = -1e-20_f64;
        let got = hyp2f1(0.25, 0.5, c, 0.75).unwrap();
        let expected = (0.25 * 0.5 * 0.75 / c) * hyp2f1(1.25, 1.5, 2.0, 0.75).unwrap();
        assert!(got.is_finite() && (got - expected).abs() <= 1e-12 * expected.abs(), "hyp2f1(0.25, 0.5, -1e-20, 0.75): got={got:e} vs {expected:e}");

        // End-to-end hyp2f1 with a = -1e-10 and confluent_u with b = 1 + 1e-20 (hits 1 - b = -1e-20).
        let got_a = hyp2f1(-1e-10, 0.25, 0.5, 0.75).unwrap();
        // Direct power series for tiny |a| = 1e-10 converges rapidly at z = 0.75 with zero cancellation.
        let mut term = 1.0_f64;
        let mut series = 1.0_f64;
        for k in 0..200_u32 {
            let kf = f64::from(k);
            term *= (-1e-10 + kf) * (0.25 + kf) / ((0.5 + kf) * (kf + 1.0)) * 0.75;
            series += term;
        }
        assert!(got_a.is_finite() && (got_a - series).abs() <= 1e-13, "hyp2f1(-1e-10, 0.25, 0.5, 0.75): got={got_a:.16} vs {series:.16}");

        let u_near_1 = confluent_u(0.5, 1.0 + 1e-20, 1.0).unwrap();
        let u_at_1 = confluent_u(0.5, 1.0, 1.0).unwrap();
        assert!(u_near_1.is_finite() && (u_near_1 - u_at_1).abs() <= 1e-12 * u_at_1.abs(), "u_near_1={u_near_1} vs u_at_1={u_at_1}");
    }

    #[test]
    fn hypergeom_factored_series_avoids_large_parameter_product_overflow() {
        // oracle: analytical DLMF §13.2.2 / §15.2.1 asymptotic limits:
        // lim_{b -> inf} 1F1(r * b; b; x) = exp(r * x) and
        // lim_{c -> inf} 2F1(p * c, q * c; c; u / c) = exp(p * q * u).
        let got_1f1 = hyp1f1(1.1e308, 1.0e308, 0.5).unwrap();
        let exp_1f1 = 0.55_f64.exp();
        assert!(
            got_1f1.is_finite() && (got_1f1 - exp_1f1).abs() <= 1e-12 * exp_1f1,
            "hyp1f1(1.1e308, 1.0e308, 0.5): got={got_1f1:.15} vs exp(0.55)={exp_1f1:.15}"
        );

        let got_2f1 = hyp2f1(1e200, 1.5e200, 2e200, 1e-200).unwrap();
        let exp_2f1 = 0.75_f64.exp();
        assert!(
            got_2f1.is_finite() && (got_2f1 - exp_2f1).abs() <= 1e-12 * exp_2f1,
            "hyp2f1(1e200, 1.5e200, 2e200, 1e-200): got={got_2f1:.15} vs exp(0.75)={exp_2f1:.15}"
        );

        // Terminating polynomials with huge denominator parameter b / c ~ 1e308 must not overflow (b + k) * (k + 1).
        let poly_1f1 = hyp1f1(-2.0, 1e308, 0.5e308).unwrap();
        // 1F1(-2; b; x) = 1 - 2 (x/b) + (x/b)^2 * b / (b + 1) -> (1 - 0.5)^2 = 0.25.
        assert!((poly_1f1 - 0.25).abs() < 1e-12, "poly_1f1={poly_1f1}");

        let poly_2f1 = hyp2f1(-2.0, 0.75e308, 1.5e308, 0.5).unwrap();
        // 2F1(-2, b; c; x) = 1 - 2 (b/c) x + (b/c) * ((b+1)/(c+1)) x^2 -> 1 - 0.5 + 0.0625 = 0.5625.
        assert!((poly_2f1 - 0.5625).abs() < 1e-12, "poly_2f1={poly_2f1}");
    }
}
