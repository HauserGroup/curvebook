//! Safeguarded 1D root-finding primitives (Brent-Dekker method and bracketed Halley/Newton steps).
//!
//! Reference:
//! - Brent, R. P. (1973). *Algorithms for Minimization without Derivatives* (Ch. 4). Prentice-Hall.

use crate::SafeClamp;
use crate::error::MathError;
use crate::special::work_budget::charge_math_work_step;

/// Hard ceiling on Brent-Dekker root-finding iterations regardless of caller configuration.
pub const MAX_BRENT_ITERS: usize = 4_096;

/// Configuration tolerances and iteration cap for 1D root-finding.
#[derive(Debug, Clone, Copy)]
pub struct RootOptions {
    /// Relative tolerance on bracket width `|b - a|`.
    pub rel_tol: f64,
    /// Absolute tolerance on bracket half-width.
    pub abs_tol: f64,
    /// Hard iteration limit (clamped internally to `1..=4_096`).
    pub max_iters: usize,
}

impl Default for RootOptions {
    fn default() -> Self {
        Self { rel_tol: 4.0 * f64::EPSILON, abs_tol: 1e-15, max_iters: 128 }
    }
}

/// Find a root of continuous scalar function `f` inside `[a, b]` where `f(a)` and `f(b)` have
/// opposite (or zero) signs, using Brent's safeguarded secant / inverse-quadratic / bisection method.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `f(a)` and `f(b)` are non-finite or strictly share the same
/// sign, or [`MathError::NotConverged`] if `options.max_iters` is exhausted.
pub fn brent_root<F>(mut f: F, a: f64, b: f64, options: RootOptions) -> Result<f64, MathError>
where
    F: FnMut(f64) -> f64,
{
    if !a.is_finite() || !b.is_finite() {
        return Err(MathError::DomainError { name: "bracket", value: a + b });
    }
    for (name, tol) in [("abs_tol", options.abs_tol), ("rel_tol", options.rel_tol)] {
        if !(tol.is_finite() && tol >= 0.0) {
            return Err(MathError::DomainError { name, value: tol });
        }
    }
    let mut x_a = a;
    let mut x_b = b;
    let mut f_a = f(x_a);
    let mut f_b = f(x_b);
    if !f_a.is_finite() || !f_b.is_finite() {
        return Err(MathError::DomainError { name: "f(bracket)", value: f_a + f_b });
    }
    if f_a == 0.0 {
        return Ok(x_a);
    }
    if f_b == 0.0 {
        return Ok(x_b);
    }
    if (f_a > 0.0) == (f_b > 0.0) {
        return Err(MathError::DomainError { name: "bracket_sign", value: f_a * f_b });
    }

    let max_iters = options.max_iters.clamp_or_lo(1, MAX_BRENT_ITERS);
    let mut x_c = x_a;
    let mut f_c = f_a;
    let init_span = x_b - x_a;
    let mut step = if init_span.is_finite() { init_span } else { 0.5 * x_b - 0.5 * x_a };
    let mut prev_step = step;

    for _ in 0..max_iters {
        if (f_b > 0.0) == (f_c > 0.0) {
            x_c = x_a;
            f_c = f_a;
            let span = x_b - x_a;
            step = if span.is_finite() { span } else { 0.5 * x_b - 0.5 * x_a };
            prev_step = step;
        }
        if f_c.abs() < f_b.abs() {
            x_a = x_b;
            x_b = x_c;
            x_c = x_a;
            f_a = f_b;
            f_b = f_c;
            f_c = f_a;
        }

        let tol = 2.0 * options.rel_tol * x_b.abs() + 0.5 * options.abs_tol;
        let mid = 0.5 * x_c - 0.5 * x_b;
        if mid.abs() <= tol || f_b == 0.0 {
            return Ok(x_b);
        }

        let can_interp =
            (x_c - x_b).is_finite() && (x_b - x_a).is_finite() && (x_a - x_c).is_finite() && prev_step.abs() >= tol && f_a.abs() > f_b.abs();
        if can_interp {
            let (p, q) = interp_numerator_denominator(x_a, x_b, x_c, f_a, f_b, f_c);
            let two_p = 2.0 * p;
            let three_mq = 3.0 * mid * q;
            let prev_q = prev_step * q;
            let tol_q = tol * q;
            if p.is_finite() && q.is_finite() && two_p.is_finite() && three_mq.is_finite() && prev_q.is_finite() && tol_q.is_finite() {
                let limit = (three_mq - tol_q.abs()).min(prev_q.abs());
                if two_p < limit {
                    prev_step = step;
                    step = p / q;
                } else {
                    step = mid;
                    prev_step = mid;
                }
            } else {
                step = mid;
                prev_step = mid;
            }
        } else {
            step = mid;
            prev_step = mid;
        }

        x_a = x_b;
        f_a = f_b;
        if step.is_finite() && step.abs() > tol {
            x_b += step;
        } else if mid > 0.0 {
            x_b += tol;
        } else {
            x_b -= tol;
        }
        f_b = f(x_b);
        if !f_b.is_finite() {
            return Err(MathError::DomainError { name: "f(x)", value: f_b });
        }
    }

    Err(MathError::NotConverged { algorithm: "brent_root", iterations: max_iters })
}

fn interp_numerator_denominator(x_a: f64, x_b: f64, x_c: f64, f_a: f64, f_b: f64, f_c: f64) -> (f64, f64) {
    let s = f_b / f_a;
    let half_cb = 0.5 * x_c - 0.5 * x_b;
    let (mut p, mut q) = if (x_a - x_c).abs() <= f64::EPSILON * x_a.abs().max(x_c.abs()) {
        // Linear / secant interpolation.
        (2.0 * half_cb * s, 1.0 - s)
    } else {
        // Inverse quadratic interpolation.
        let q0 = f_a / f_c;
        let r = f_b / f_c;
        (s * (2.0 * half_cb * q0 * (q0 - r) - (x_b - x_a) * (r - 1.0)), (q0 - 1.0) * (r - 1.0) * (s - 1.0))
    };
    if p > 0.0 {
        q = -q;
    } else {
        p = -p;
    }
    (p, q)
}

/// Take a single safeguarded Halley step inside `(lo, hi)` given `f(x)`, `f'(x)`, and `f''(x)/f'(x)`.
/// Falls back cleanly to a bisection step if the Halley proposal leaves `(lo, hi)` or overflows.
#[must_use]
pub fn safeguarded_halley_step(x: f64, fx: f64, dfx: f64, d2_over_d1: f64, lo: f64, hi: f64) -> f64 {
    if dfx.is_finite() && dfx.abs() > f64::MIN_POSITIVE {
        let newton = fx / dfx;
        let denom = (1.0 - 0.5 * newton * d2_over_d1).clamp_or_lo(0.2, 5.0);
        let step = newton / denom;
        let candidate = x - step;
        if step.is_finite() && candidate.is_finite() {
            if step.abs() <= 2.0 * f64::EPSILON * x.abs().max(f64::MIN_POSITIVE) {
                return candidate.clamp_or_lo(lo, hi);
            }
            if candidate > lo && candidate < hi {
                return candidate;
            }
        }
    }
    0.5 * lo + 0.5 * hi
}

/// Configuration for [`solve_monotone_log_space`].
pub(crate) struct LogSpaceSolveConfig {
    /// Lower log-coordinate bound `w_lo` (e.g. `-740.0`).
    pub w_lo: f64,
    /// Upper log-coordinate bound `w_hi` (e.g. `0.0` or `ln(0.5)`).
    pub w_hi: f64,
    /// Exact linear-space value at `w >= w_hi` (avoids `ln(0.5).exp()` rounding error).
    pub t_top: f64,
    /// Initial log-space guess `w_guess`.
    pub w_guess: f64,
    /// Maximum safeguarded Halley/bisection iterations.
    pub max_iters: usize,
    /// Algorithm tag reported in [`MathError::NotConverged`].
    pub algorithm: &'static str,
}

/// Linear-space safeguarded Halley polisher for a root found in log-space (`w = ln(t)`).
pub(crate) fn polish_log_root<E, B>(
    t_init: f64,
    mut t_lo: f64,
    mut t_hi: f64,
    max_iters: usize,
    algorithm: &'static str,
    mut eval: E,
    is_below_root: B,
) -> Result<f64, MathError>
where
    E: FnMut(f64) -> Result<(f64, f64, f64), MathError>,
    B: Fn(f64) -> bool,
{
    if !t_init.is_finite() || t_init <= 0.0 {
        return Err(MathError::NotConverged { algorithm, iterations: max_iters });
    }
    if t_init < f64::MIN_POSITIVE || !t_lo.is_finite() || !t_hi.is_finite() || t_lo >= t_hi {
        return Ok(t_init);
    }
    let mut t = t_init.clamp_or_lo(t_lo, t_hi);
    for _ in 0..4 {
        charge_math_work_step()?;
        let (fx, df_dw, d2_dw) = eval(t)?;
        if fx == 0.0 {
            return Ok(t);
        }
        if is_below_root(fx) {
            t_lo = t_lo.max(t);
        } else {
            t_hi = t_hi.min(t);
        }
        if !df_dw.is_finite() || df_dw.abs() <= f64::MIN_POSITIVE {
            break;
        }
        let rel_newton = fx / df_dw;
        let denom = (1.0 - 0.5 * rel_newton * (d2_dw - 1.0)).clamp_or_lo(0.2, 5.0);
        let step = t * (rel_newton / denom);
        let cand = t - step;
        if !cand.is_finite() || cand <= t_lo || cand >= t_hi {
            break;
        }
        if step.abs() <= 1.5 * f64::EPSILON * cand {
            return Ok(cand);
        }
        t = cand;
    }
    Ok(t)
}

/// Tail-safe monotone root-finder parameterized in `w = ln(t) <= w_hi` with exact IEEE-754
/// subnormal bit-bisection fallback and linear-space Halley polishing.
pub(crate) fn solve_monotone_log_space<E, B>(cfg: LogSpaceSolveConfig, mut eval: E, is_below_root: B) -> Result<f64, MathError>
where
    E: FnMut(f64) -> Result<(f64, f64, f64), MathError>,
    B: Fn(f64) -> bool,
{
    let mut w_lo = cfg.w_lo;
    let mut w_hi = cfg.w_hi;
    let t_min = w_lo.exp();
    let (f_lo, _, _) = eval(t_min)?;
    if f_lo == 0.0 {
        return Ok(t_min);
    }
    if !is_below_root(f_lo) {
        // Root lies strictly below `t_min = exp(w_lo)`: check the smallest positive subnormal
        // `f64::from_bits(1)` (~4.94e-324). If even that is past the root, `t` underflows to 0.0;
        // otherwise bisect the exact subnormal IEEE-754 bit range.
        let t_sub = f64::from_bits(1);
        let (f_sub, _, _) = eval(t_sub)?;
        if f_sub == 0.0 {
            return Ok(t_sub);
        }
        if !is_below_root(f_sub) {
            return Ok(0.0);
        }
        let mut lo_bits = 1_u64;
        let mut hi_bits = t_min.to_bits();
        while hi_bits.saturating_sub(lo_bits) > 1 {
            charge_math_work_step()?;
            let mid_bits = lo_bits + (hi_bits - lo_bits) / 2;
            let t_mid = f64::from_bits(mid_bits);
            let (f_mid, _, _) = eval(t_mid)?;
            if f_mid == 0.0 {
                return Ok(t_mid);
            }
            if is_below_root(f_mid) {
                lo_bits = mid_bits;
            } else {
                hi_bits = mid_bits;
            }
        }
        let t_lo_s = f64::from_bits(lo_bits);
        let t_hi_s = f64::from_bits(hi_bits);
        let (fl, _, _) = eval(t_lo_s)?;
        let (fh, _, _) = eval(t_hi_s)?;
        return Ok(if fl.abs() <= fh.abs() { t_lo_s } else { t_hi_s });
    }

    let mut w = if cfg.w_guess.is_finite() && cfg.w_guess > w_lo && cfg.w_guess < w_hi { cfg.w_guess } else { 0.5 * (w_lo + w_hi) };
    let t_of_w = |w_val: f64| if w_val >= cfg.w_hi { cfg.t_top } else { w_val.exp() };

    for _ in 0..cfg.max_iters {
        charge_math_work_step()?;
        let t = t_of_w(w);
        if !t.is_finite() || t <= 0.0 {
            return Err(MathError::NotConverged { algorithm: cfg.algorithm, iterations: cfg.max_iters });
        }
        let (fx, df_dw, d2_dw) = eval(t)?;
        if fx == 0.0 {
            return Ok(t);
        }
        if is_below_root(fx) {
            w_lo = w_lo.max(w);
        } else {
            w_hi = w_hi.min(w);
        }
        if (w_hi - w_lo) <= 2.0 * f64::EPSILON * w.abs().max(1.0) {
            let w_mid = 0.5 * (w_lo + w_hi);
            return polish_log_root(t_of_w(w_mid), t_of_w(w_lo), t_of_w(w_hi), cfg.max_iters, cfg.algorithm, eval, is_below_root);
        }
        let mut next_w = safeguarded_halley_step(w, fx, df_dw, d2_dw, w_lo, w_hi);
        let used_halley = next_w > w_lo && next_w < w_hi;
        if !used_halley {
            next_w = 0.5 * (w_lo + w_hi);
            if next_w <= w_lo || next_w >= w_hi {
                return polish_log_root(t_of_w(next_w), t_of_w(w_lo), t_of_w(w_hi), cfg.max_iters, cfg.algorithm, eval, is_below_root);
            }
        } else if (next_w - w).abs() <= 1.5 * f64::EPSILON * next_w.abs().max(1.0) {
            return polish_log_root(t_of_w(next_w), t_of_w(w_lo), t_of_w(w_hi), cfg.max_iters, cfg.algorithm, eval, is_below_root);
        }
        w = next_w;
    }

    Err(MathError::NotConverged { algorithm: cfg.algorithm, iterations: cfg.max_iters })
}

#[cfg(test)]
mod tests {
    use super::{RootOptions, brent_root};
    use crate::error::MathError;

    #[test]
    fn brent_rejects_invalid_tolerances() {
        for bad in [f64::NAN, f64::INFINITY, -1e-9] {
            let abs = RootOptions { abs_tol: bad, ..RootOptions::default() };
            assert!(matches!(brent_root(|x| x - 1.0, 0.0, 2.0, abs), Err(MathError::DomainError { name: "abs_tol", .. })));
            let rel = RootOptions { rel_tol: bad, ..RootOptions::default() };
            assert!(matches!(brent_root(|x| x - 1.0, 0.0, 2.0, rel), Err(MathError::DomainError { name: "rel_tol", .. })));
        }
    }

    #[test]
    fn brent_solves_sqrt2_and_transcendental_equation() {
        let root = brent_root(|x| x * x - 2.0, 0.0, 2.0, RootOptions::default()).unwrap();
        assert!((root - std::f64::consts::SQRT_2).abs() < 1e-15);

        let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
            "crates/math/tests/oracles/math_src_mpmath.json",
            include_str!("../tests/oracles/math_src_mpmath.json"),
        )
        .unwrap();
        let case = cf.case("dottie_number").unwrap();
        let a = case.input_f64(&cf.file, "a").unwrap();
        let b = case.input_f64(&cf.file, "b").unwrap();
        let cos_fixed = brent_root(|x| x.cos() - x, a, b, RootOptions::default()).unwrap();
        cf.assert_single("dottie_number", cos_fixed);

        // Zero and huge max_iters are clamped into 1..=MAX_BRENT_ITERS cleanly.
        let err = brent_root(|x| x * x - 2.0, 0.0, 2.0, RootOptions { rel_tol: 0.0, abs_tol: 0.0, max_iters: 0 }).unwrap_err();
        assert!(matches!(err, crate::error::MathError::NotConverged { iterations: 1, .. }));
        let err_cap = brent_root(|x| if x < 1.0 { -1.0 } else { 1.0 }, 0.0, 2.0, RootOptions { rel_tol: 0.0, abs_tol: 0.0, max_iters: usize::MAX })
            .unwrap_err();
        assert!(matches!(err_cap, crate::error::MathError::NotConverged { iterations: super::MAX_BRENT_ITERS, .. }));
    }

    #[test]
    fn brent_iqi_stays_active_for_sub_epsilon_roots() {
        // oracle: analytical root x* = 1e-20 of f(x) = x^3 - (1e-20)^3.
        // Without `.max(1.0)` in `interp_numerator_denominator`, Brent uses inverse quadratic
        // interpolation for |x| << 1e-16 and converges to rel_tol = 1e-14 in far fewer iterations
        // than pure bisection (which would require ~47 evaluations).
        let target = 1e-20_f64;
        let t3 = target * target * target;
        let mut evals = 0_usize;
        let root = brent_root(
            |x| {
                evals += 1;
                x * x * x - t3
            },
            0.5e-20,
            2.0e-20,
            RootOptions { rel_tol: 1e-14, abs_tol: 0.0, max_iters: 64 },
        )
        .unwrap();
        assert!((root - target).abs() <= 1e-13 * target, "root={root:e} vs target={target:e}");
        assert!(evals <= 15, "expected superlinear IQI convergence on sub-epsilon root, got {evals} evals");

        // Direct check that IQI differs from linear secant at 1e-20 when x_a != x_c.
        let (x_a, x_b, x_c) = (0.5e-20, 1.1e-20, 2.0e-20);
        let f = |x: f64| x * x * x - t3;
        let (p_iqi, q_iqi) = super::interp_numerator_denominator(x_a, x_b, x_c, f(x_a), f(x_b), f(x_c));
        let (p_sec, q_sec) = super::interp_numerator_denominator(x_c, x_b, x_c, f(x_c), f(x_b), f(x_c));
        assert!((p_iqi / q_iqi - p_sec / q_sec).abs() > 1e-22, "IQI step collapsed to secant at 1e-20");
    }
}
