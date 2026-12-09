//! Pure-Rust clean-room Bessel and hypergeometric special functions.
//!
//! J/Y: NIST DLMF §10 ascending series in 106-bit compensated double-double arithmetic, Hankel
//! asymptotic expansions, upward Y_n recurrence, and Steed/Lentz CF1 with Wronskian normalisation;
//! I/K: `curvebook_math` full-precision series/quadrature and DLMF §10.40.2 asymptotics with §10.29.1 recurrence; hypergeometric: DLMF §13 and §15.
//!
//! References:
//! - Abramowitz, M. & Stegun, I. A. (eds.) (1964). *Handbook of Mathematical Functions with Formulas, Graphs, and Mathematical Tables*. National Bureau of Standards.
//! - Olver, F. W. J. et al. (eds.) (2010). *NIST Handbook of Mathematical Functions* (NIST Digital Library of Mathematical Functions, <https://dlmf.nist.gov/>). Cambridge University Press.
//! - Thompson, I. J. & Barnett, A. R. (1986). Coulomb and Bessel functions of complex arguments and order. *Journal of Computational Physics* 64(2), 490–509.

use curvebook_math::SafeClamp;
use std::cell::Cell;
use std::sync::OnceLock;

use curvebook_math::quad::{QuadOptions, integrate_adaptive};
use curvebook_math::special::{bessel_k as math_bessel_k, digamma, gamma, ln_beta, ln_factorial, ln_gamma, reg_beta};
use curvebook_math::sum::NeumaierSum;

use crate::dsl::limits::MAX_BESSEL_ORDER;

pub(in crate::dsl) const BESSEL_ASYMP_X: f64 = 20.0;

#[derive(Clone, Copy)]
pub(in crate::dsl) struct Dd {
    pub(in crate::dsl) hi: f64,
    pub(in crate::dsl) lo: f64,
}

impl Dd {
    const ZERO: Self = Self { hi: 0.0, lo: 0.0 };
    const ONE: Self = Self { hi: 1.0, lo: 0.0 };

    #[inline]
    pub(in crate::dsl) const fn from_f64(x: f64) -> Self {
        Self { hi: x, lo: 0.0 }
    }

    #[inline]
    pub(in crate::dsl) fn to_f64(self) -> f64 {
        self.hi + self.lo
    }

    #[inline]
    pub(in crate::dsl) fn two_sum(a: f64, b: f64) -> (f64, f64) {
        let s = a + b;
        let v = s - a;
        let e = (a - (s - v)) + (b - v);
        (s, e)
    }

    #[inline]
    pub(in crate::dsl) fn quick_two_sum(a: f64, b: f64) -> (f64, f64) {
        let s = a + b;
        let e = b - (s - a);
        (s, e)
    }

    #[inline]
    pub(in crate::dsl) fn add(self, rhs: Self) -> Self {
        let (s1, s2) = Self::two_sum(self.hi, rhs.hi);
        let (t1, t2) = Self::two_sum(self.lo, rhs.lo);
        let (v_hi, v_lo) = Self::quick_two_sum(s1, s2 + t1);
        let (hi, lo) = Self::quick_two_sum(v_hi, t2 + v_lo);
        Self { hi, lo }
    }

    #[inline]
    pub(in crate::dsl) fn sub(self, rhs: Self) -> Self {
        self.add(Self { hi: -rhs.hi, lo: -rhs.lo })
    }

    #[inline]
    pub(in crate::dsl) fn mul(self, rhs: Self) -> Self {
        let p1 = self.hi * rhs.hi;
        let p2 = self.hi.mul_add(rhs.hi, -p1);
        let c = p2 + self.hi * rhs.lo + self.lo * rhs.hi;
        let (hi, lo) = Self::quick_two_sum(p1, c);
        Self { hi, lo }
    }

    #[inline]
    pub(in crate::dsl) fn div(self, rhs: Self) -> Self {
        let q1 = self.hi / rhs.hi;
        let r = self.sub(Self::from_f64(q1).mul(rhs));
        let q2 = r.hi / rhs.hi;
        let r2 = r.sub(Self::from_f64(q2).mul(rhs));
        let q3 = r2.hi / rhs.hi;
        let (s1, s2) = Self::quick_two_sum(q1, q2);
        Self { hi: s1, lo: s2 }.add(Self::from_f64(q3))
    }
}

pub(in crate::dsl) struct BesselDdConsts {
    pub(in crate::dsl) pi_2: Dd,
    pub(in crate::dsl) pi_4: Dd,
    pub(in crate::dsl) two_over_pi: Dd,
    pub(in crate::dsl) ln2: Dd,
    pub(in crate::dsl) euler_gamma: Dd,
}

pub(in crate::dsl) static BESSEL_DD_CONSTS: OnceLock<BesselDdConsts> = OnceLock::new();

pub(in crate::dsl) fn atan_recip_dd(inv_x: f64) -> Dd {
    let x = Dd::ONE.div(Dd::from_f64(inv_x));
    let x2 = x.mul(x);
    let mut term = x;
    let mut sum = x;
    for k in 1..40_u32 {
        term = term.mul(x2);
        let delta = term.div(Dd::from_f64(f64::from(2 * k + 1)));
        sum = if k % 2 == 1 { sum.sub(delta) } else { sum.add(delta) };
        if delta.hi.abs() <= 1e-34 {
            break;
        }
    }
    sum
}

pub(in crate::dsl) fn bessel_dd_consts() -> &'static BesselDdConsts {
    BESSEL_DD_CONSTS.get_or_init(|| {
        // Machin's identity: pi / 4 = 4 * atan(1 / 5) - atan(1 / 239).
        let pi_4 = Dd::from_f64(4.0).mul(atan_recip_dd(5.0)).sub(atan_recip_dd(239.0));
        let pi_2 = pi_4.mul(Dd::from_f64(2.0));
        let pi = pi_2.mul(Dd::from_f64(2.0));
        let two_over_pi = Dd::from_f64(2.0).div(pi);

        // ln(2) = 2 * atanh(1 / 3) = 2 * sum_{k>=0} 1 / ((2k + 1) * 3^(2k + 1)).
        let inv9 = Dd::ONE.div(Dd::from_f64(9.0));
        let mut p = Dd::ONE.div(Dd::from_f64(3.0));
        let mut ln2_half = Dd::ZERO;
        for k in 0..40_u32 {
            let delta = p.div(Dd::from_f64(f64::from(2 * k + 1)));
            ln2_half = ln2_half.add(delta);
            if delta.hi.abs() <= 1e-34 {
                break;
            }
            p = p.mul(inv9);
        }
        let ln2 = ln2_half.mul(Dd::from_f64(2.0));

        // Euler-Mascheroni constant via Euler-Maclaurin at N = 1024 = 2^10 (remainder < 1e-32).
        const N: usize = 1024;
        let mut h_n = Dd::ZERO;
        for k in (1..=N).rev() {
            h_n = h_n.add(Dd::ONE.div(Dd::from_f64(k as f64)));
        }
        let n_dd = Dd::from_f64(N as f64);
        let inv_n = Dd::ONE.div(n_dd);
        let inv_n2 = inv_n.mul(inv_n);
        let inv_n4 = inv_n2.mul(inv_n2);
        let inv_n6 = inv_n4.mul(inv_n2);
        let inv_n8 = inv_n4.mul(inv_n4);
        let ln_n = Dd::from_f64(10.0).mul(ln2);
        let em = inv_n
            .mul(Dd::from_f64(-0.5))
            .add(inv_n2.div(Dd::from_f64(12.0)))
            .sub(inv_n4.div(Dd::from_f64(120.0)))
            .add(inv_n6.div(Dd::from_f64(252.0)))
            .sub(inv_n8.div(Dd::from_f64(240.0)));
        let euler_gamma = h_n.sub(ln_n).add(em);

        BesselDdConsts { pi_2, pi_4, two_over_pi, ln2, euler_gamma }
    })
}

/// 106-bit natural logarithm `ln(u)` for positive finite `u` via power-of-2 reduction into
/// `[sqrt(0.5), sqrt(2)]` and `atanh` series. Returns `None` for non-positive or non-finite `u`.
pub(in crate::dsl) fn ln_dd(u: f64, consts: &BesselDdConsts) -> Option<Dd> {
    if !u.is_finite() || u <= 0.0 {
        return None;
    }
    let mut f = u;
    let mut k: i32 = 0;
    while f >= core::f64::consts::SQRT_2 {
        f *= 0.5;
        k += 1;
    }
    while f < core::f64::consts::FRAC_1_SQRT_2 {
        f *= 2.0;
        k -= 1;
    }
    let f_dd = Dd::from_f64(f);
    let t = f_dd.sub(Dd::ONE).div(f_dd.add(Dd::ONE));
    let t2 = t.mul(t);
    let mut pow = t;
    let mut acc = Dd::ZERO;
    for j in 0..24_u32 {
        let term = pow.div(Dd::from_f64(f64::from(2 * j + 1)));
        acc = acc.add(term);
        if term.hi.abs() <= 1e-34 {
            break;
        }
        pow = pow.mul(t2);
    }
    Some(acc.mul(Dd::from_f64(2.0)).add(Dd::from_f64(f64::from(k)).mul(consts.ln2)))
}

pub(in crate::dsl) fn parse_bessel_order(v: f64) -> Option<i32> {
    if !v.is_finite() {
        return None;
    }
    let rounded = v.round();
    if rounded.abs() > f64::from(MAX_BESSEL_ORDER) {
        return None;
    }
    Some(rounded as i32)
}

/// Compute `J0(ax)` and optionally `Y0(ax)` for `0 < ax <= BESSEL_ASYMP_X` from DLMF §10.2.2 &
/// §10.8.1 ascending series in 106-bit `DoubleDouble` precision (reaches full `f64` accuracy even
/// across the sign cancellations around `|x| ~ 20` and near zeros).
pub(in crate::dsl) fn bessel_j0_y0_series(ax: f64, need_y0: bool) -> (f64, Option<f64>) {
    if ax == 0.0 {
        return (1.0, None);
    }
    let z = Dd::from_f64(ax).mul(Dd::from_f64(0.5));
    let neg_z2 = Dd::ZERO.sub(z.mul(z));
    let mut term = Dd::ONE;
    let mut j0_sum = Dd::ONE;
    let mut h_k = Dd::ZERO;
    let mut y0_sum = Dd::ZERO;

    for k in 1..=64_u32 {
        let kf = f64::from(k);
        term = term.mul(neg_z2).div(Dd::from_f64(kf * kf));
        j0_sum = j0_sum.add(term);
        if need_y0 {
            h_k = h_k.add(Dd::ONE.div(Dd::from_f64(kf)));
            y0_sum = y0_sum.sub(term.mul(h_k));
        }
        if term.hi.abs() <= 1e-32 * j0_sum.hi.abs().max(1.0) && (!need_y0 || term.hi.abs() * h_k.hi.abs() <= 1e-32) {
            break;
        }
    }

    let j0_val = j0_sum.to_f64();
    if !need_y0 {
        return (j0_val, None);
    }
    let consts = bessel_dd_consts();
    let Some(ln_ax) = ln_dd(ax, consts) else {
        return (j0_val, None);
    };
    let log_factor = ln_ax.sub(consts.ln2).add(consts.euler_gamma);
    let y0_val = consts.two_over_pi.mul(log_factor.mul(j0_sum).add(y0_sum)).to_f64();
    (j0_val, y0_val.is_finite().then_some(y0_val))
}

/// Compute `J1(ax)` and optionally `Y1(ax)` for `0 < ax <= BESSEL_ASYMP_X` from DLMF §10.2.2 &
/// §10.8.1 ascending series in 106-bit `DoubleDouble` precision.
pub(in crate::dsl) fn bessel_j1_y1_series(ax: f64, need_y1: bool) -> (f64, Option<f64>) {
    if ax == 0.0 {
        return (0.0, None);
    }
    let z = Dd::from_f64(ax).mul(Dd::from_f64(0.5));
    let neg_z2 = Dd::ZERO.sub(z.mul(z));
    let mut term = z;
    let mut j1_sum = z;
    let mut h_kp1 = Dd::ONE;
    let mut y1_sum = z;

    for k in 1..=64_u32 {
        let kf = f64::from(k);
        let kp1 = f64::from(k + 1);
        term = term.mul(neg_z2).div(Dd::from_f64(kf * kp1));
        j1_sum = j1_sum.add(term);
        if need_y1 {
            let h_k = h_kp1;
            h_kp1 = h_kp1.add(Dd::ONE.div(Dd::from_f64(kp1)));
            y1_sum = y1_sum.add(term.mul(h_k.add(h_kp1)));
        }
        if term.hi.abs() <= 1e-32 * j1_sum.hi.abs().max(ax * 0.5) {
            break;
        }
    }

    let j1_val = j1_sum.to_f64();
    if !need_y1 {
        return (j1_val, None);
    }
    let consts = bessel_dd_consts();
    let Some(ln_ax) = ln_dd(ax, consts) else {
        return (j1_val, None);
    };
    let log_factor = ln_ax.sub(consts.ln2).add(consts.euler_gamma);
    let inv_ax = Dd::ONE.div(Dd::from_f64(ax));
    let y1_inner = log_factor.mul(j1_sum).sub(inv_ax).sub(y1_sum.mul(Dd::from_f64(0.5)));
    let y1_val = consts.two_over_pi.mul(y1_inner).to_f64();
    (j1_val, y1_val.is_finite().then_some(y1_val))
}

/// Evaluate Hankel's asymptotic polynomials `P(nu, x)` and `Q(nu, x)` (DLMF §10.17.1–§10.17.4)
/// for `ax > BESSEL_ASYMP_X = 20.0`, where optimal truncation error is `< 1e-16`.
pub(in crate::dsl) fn hankel_pq(mu_4nu2: f64, ax: f64) -> (f64, f64) {
    let mut p_acc = NeumaierSum::new();
    let mut q_acc = NeumaierSum::new();
    p_acc.add(1.0);
    let mut term = 1.0_f64;
    let mut prev_abs = f64::INFINITY;

    for k in 1..=64_u32 {
        let kf = f64::from(k);
        let odd = 2.0 * kf - 1.0;
        let factor = (mu_4nu2 - odd * odd) / (8.0 * kf * ax);
        term *= factor;
        let cur_abs = term.abs();
        if cur_abs > prev_abs && k > 4 {
            break;
        }
        prev_abs = cur_abs;
        if k % 2 == 1 {
            let sign = if ((k - 1) / 2) % 2 == 0 { 1.0 } else { -1.0 };
            q_acc.add(sign * term);
        } else {
            let sign = if (k / 2) % 2 == 0 { 1.0 } else { -1.0 };
            p_acc.add(sign * term);
        }
        if cur_abs <= 0.25 * f64::EPSILON {
            break;
        }
    }
    (p_acc.total(), q_acc.total())
}

/// Compute `(cos(ax - pi/4), sin(ax - pi/4))` without losing phase precision at large `ax`.
pub(in crate::dsl) fn hankel_phase_nu0(ax: f64) -> (f64, f64) {
    if ax <= 1e12 {
        let consts = bessel_dd_consts();
        let q_f64 = ((ax - core::f64::consts::FRAC_PI_4) * core::f64::consts::FRAC_2_PI).round();
        let r = Dd::from_f64(ax).sub(consts.pi_4).sub(Dd::from_f64(q_f64).mul(consts.pi_2)).to_f64();
        let (sr, cr) = r.sin_cos();
        let quad = (q_f64 as i64).rem_euclid(4);
        match quad {
            0 => (cr, sr),
            1 => (-sr, cr),
            2 => (-cr, -sr),
            _ => (sr, -cr),
        }
    } else {
        let (s, c) = ax.sin_cos();
        ((c + s) * core::f64::consts::FRAC_1_SQRT_2, (s - c) * core::f64::consts::FRAC_1_SQRT_2)
    }
}

/// Bessel `J0(x)`: 106-bit compensated ascending series (DLMF §10.2.2) for `|x| <= 20` and Hankel
/// asymptotic expansion (DLMF §10.17.3) with `DoubleDouble` phase reduction for `|x| > 20`.
/// Reaches near-`f64` accuracy (`~1e-15` relative error away from zeros, `~1e-16` absolute near zeros).
pub(in crate::dsl) fn bessel_j0(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let ax = x.abs();
    if ax <= BESSEL_ASYMP_X {
        bessel_j0_y0_series(ax, false).0
    } else {
        let (p, q) = hankel_pq(0.0, ax);
        let (cos0, sin0) = hankel_phase_nu0(ax);
        (core::f64::consts::FRAC_2_PI / ax).sqrt() * (cos0 * p - sin0 * q)
    }
}

/// Bessel `J1(x)`: 106-bit compensated ascending series (DLMF §10.2.2) for `|x| <= 20` and Hankel
/// asymptotic expansion (DLMF §10.17.3) for `|x| > 20`. Near-`f64` accuracy.
pub(in crate::dsl) fn bessel_j1(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let ax = x.abs();
    let mag = if ax <= BESSEL_ASYMP_X {
        bessel_j1_y1_series(ax, false).0
    } else {
        let (p, q) = hankel_pq(4.0, ax);
        let (cos0, sin0) = hankel_phase_nu0(ax);
        // chi_1 = chi_0 - pi/2 => cos(chi_1) = sin(chi_0), sin(chi_1) = -cos(chi_0).
        (core::f64::consts::FRAC_2_PI / ax).sqrt() * (sin0 * p + cos0 * q)
    };
    if x < 0.0 { -mag } else { mag }
}

/// Steed / modified Lentz continued fraction `f_n = J'_n(x) / J_n(x)` for `0 < x < n`
/// (DLMF §10.10.1 + §10.6.2): `f_n = n/x - 1 / (2(n+1)/x - 1 / (2(n+2)/x - ...))`.
pub(in crate::dsl) fn bessel_cf1_jprime_over_j_counted(n: i32, ax: f64, max_work: usize) -> (Option<f64>, usize) {
    const TINY: f64 = 1e-300;
    let nf = f64::from(n);
    let mut f = nf / ax;
    let mut c = f;
    let mut d = 0.0_f64;
    let mut work = 0_usize;
    for k in 1..=10_000_usize {
        work += 1;
        if work > max_work {
            return (None, work);
        }
        let b_k = 2.0 * (nf + k as f64) / ax;
        d = b_k - d;
        if d.abs() < TINY {
            d = TINY;
        }
        c = b_k - 1.0 / c;
        if c.abs() < TINY {
            c = TINY;
        }
        d = 1.0 / d;
        let delta = c * d;
        f *= delta;
        if (delta - 1.0).abs() <= 0.5 * f64::EPSILON {
            break;
        }
    }
    (Some(f), work.max(1))
}

/// Integer-order `J_n(x)` from NIST DLMF §10 with internal iteration metering:
/// - Upward recurrence from `J0`, `J1` in the oscillatory regime `|x| >= n` (DLMF §10.6.1);
/// - For `0 < |x| < n`: small-argument series (`|x| < 1e-10`), DLMF §10.14.4 early underflow bound,
///   or Steed/Lentz continued fraction `J'_n / J_n` (DLMF §10.10.1) + power-of-2-scaled upward `Y_k`
///   recurrence + Wronskian normalization `J_n = 2 / (pi * x * (Y'_n - f_n Y_n))` (DLMF §10.5.2).
///
/// Achieves near-`f64` accuracy (`~1e-15`–`1e-12` depending on `n`) without Miller downward loops.
pub(in crate::dsl) fn bessel_jn_counted(n: i32, x: f64, max_work: usize) -> (Option<f64>, usize) {
    if n.unsigned_abs() > MAX_BESSEL_ORDER as u32 || !x.is_finite() {
        return (None, 1);
    }
    if n < 0 {
        let (pos, work) = bessel_jn_counted(-n, x, max_work);
        return (pos.map(|v| if (-n) % 2 == 0 { v } else { -v }), work);
    }
    if n == 0 {
        let v = bessel_j0(x);
        return (v.is_finite().then_some(v), 1);
    }
    if n == 1 {
        let v = bessel_j1(x);
        return (v.is_finite().then_some(v), 1);
    }
    if x == 0.0 {
        return (Some(0.0), 1);
    }
    let ax = x.abs();
    let nf = f64::from(n);
    let (ans, work) = if ax >= nf {
        let iters = (n - 1) as usize;
        if iters > max_work {
            return (None, max_work.saturating_add(1));
        }
        let tox = 2.0 / ax;
        let mut bjm = bessel_j0(ax);
        let mut bj = bessel_j1(ax);
        for j in 1..n {
            let bjp = (f64::from(j) * tox).mul_add(bj, -bjm);
            bjm = bj;
            bj = bjp;
        }
        (bj.is_finite().then_some(bj), iters.max(1))
    } else {
        bessel_jn_evanescent_counted(n, nf, ax, max_work)
    };
    (ans.map(|v| if x < 0.0 && n % 2 != 0 { -v } else { v }), work)
}

#[cfg(test)]
pub(in crate::dsl) fn bessel_jn(n: i32, x: f64) -> f64 {
    bessel_jn_counted(n, x, usize::MAX).0.unwrap_or(f64::NAN)
}

pub(in crate::dsl) fn bessel_jn_evanescent_counted(n: i32, nf: f64, ax: f64, max_work: usize) -> (Option<f64>, usize) {
    // DLMF §10.14.4 upper bound |J_n(x)| <= (x / 2)^n / n!: guarantees exact f64 underflow to 0.
    let Ok(lg_np1) = ln_gamma(nf + 1.0) else {
        return (Some(0.0), 1);
    };
    let ln_lead = nf * (0.5 * ax).ln() - lg_np1;
    if ln_lead < -746.0 {
        return (Some(0.0), 1);
    }
    if ax < 1e-10 {
        let z2 = 0.25 * ax * ax;
        let poly = 1.0 - (z2 / (nf + 1.0)) * (1.0 - z2 / (2.0 * (nf + 2.0)));
        return (Some(ln_lead.exp() * poly), 1);
    }

    let (Some(f_n), mut work) = bessel_cf1_jprime_over_j_counted(n, ax, max_work) else {
        return (None, max_work.saturating_add(1));
    };
    let (Some(mut bym), Some(mut by)) = (bessel_y0(ax), bessel_y1(ax)) else {
        return (Some(0.0), work);
    };
    let mut scale_exp2: i32 = 0;
    const RESCALE_LIMIT: f64 = 1e100;
    // Exact 2^-512 power-of-2 scaling introduces zero mantissa rounding error.
    let scale_down = 2.0_f64.powi(-512);
    for j in 1..n {
        work += 1;
        if work > max_work {
            return (None, work);
        }
        let byp = (f64::from(2 * j) / ax).mul_add(by, -bym);
        bym = by;
        by = byp;
        if by.abs() > RESCALE_LIMIT {
            by *= scale_down;
            bym *= scale_down;
            scale_exp2 = scale_exp2.saturating_add(512);
            if scale_exp2 > 2_000 {
                return (Some(0.0), work);
            }
        }
    }
    let y_prime_scaled = bym - (nf / ax) * by;
    let denom_scaled = y_prime_scaled - f_n * by;
    let mut val = (core::f64::consts::FRAC_2_PI / ax) / denom_scaled;
    let mut rem = scale_exp2;
    while rem > 0 && val != 0.0 {
        let step = rem.min(512);
        val *= 2.0_f64.powi(-step);
        rem -= step;
    }
    (val.is_finite().then_some(val), work)
}

/// Bessel `Y0(x)` for `x > 0`: 106-bit compensated DLMF §10.8.1 series (`x <= 20`) and Hankel
/// asymptotic expansion (`x > 20`, DLMF §10.17.4). Near-`f64` accuracy.
pub(in crate::dsl) fn bessel_y0(x: f64) -> Option<f64> {
    if !x.is_finite() || x <= 0.0 {
        return None;
    }
    if x <= BESSEL_ASYMP_X {
        bessel_j0_y0_series(x, true).1
    } else {
        let (p, q) = hankel_pq(0.0, x);
        let (cos0, sin0) = hankel_phase_nu0(x);
        let ans = (core::f64::consts::FRAC_2_PI / x).sqrt() * (sin0 * p + cos0 * q);
        ans.is_finite().then_some(ans)
    }
}

/// Bessel `Y1(x)` for `x > 0`: 106-bit compensated DLMF §10.8.1 series (`x <= 20`) and Hankel
/// asymptotic expansion (`x > 20`, DLMF §10.17.4). Near-`f64` accuracy.
pub(in crate::dsl) fn bessel_y1(x: f64) -> Option<f64> {
    if !x.is_finite() || x <= 0.0 {
        return None;
    }
    if x <= BESSEL_ASYMP_X {
        bessel_j1_y1_series(x, true).1
    } else {
        let (p, q) = hankel_pq(4.0, x);
        let (cos0, sin0) = hankel_phase_nu0(x);
        // chi_1 = chi_0 - pi/2 => sin(chi_1) = -cos(chi_0), cos(chi_1) = sin(chi_0).
        let ans = (core::f64::consts::FRAC_2_PI / x).sqrt() * (-cos0 * p + sin0 * q);
        ans.is_finite().then_some(ans)
    }
}

/// Integer-order `Y_n(x)` by (stable) upward recurrence from `Y0`, `Y1` (DLMF §10.6.1 / A&S 9.1.27),
/// returning `None` if `x <= 0`, the dominant solution overflows `f64`, or work exceeds `max_work`.
pub(in crate::dsl) fn bessel_yn_counted(n: i32, x: f64, max_work: usize) -> (Option<f64>, usize) {
    if n.unsigned_abs() > MAX_BESSEL_ORDER as u32 || !x.is_finite() || x <= 0.0 {
        return (None, 1);
    }
    if n < 0 {
        let (pos, work) = bessel_yn_counted(-n, x, max_work);
        return (pos.map(|v| if (-n) % 2 == 0 { v } else { -v }), work);
    }
    if n == 0 {
        return (bessel_y0(x), 1);
    }
    if n == 1 {
        return (bessel_y1(x), 1);
    }
    let tox = 2.0 / x;
    let (Some(mut bym), Some(mut by)) = (bessel_y0(x), bessel_y1(x)) else {
        return (None, 1);
    };
    let mut work = 0_usize;
    for j in 1..n {
        work += 1;
        if work > max_work {
            return (None, work);
        }
        let byp = (f64::from(j) * tox).mul_add(by, -bym);
        bym = by;
        by = byp;
        if !by.is_finite() {
            return (None, work);
        }
    }
    (Some(by), work.max(1))
}

#[cfg(test)]
pub(in crate::dsl) fn bessel_yn(n: i32, x: f64) -> Option<f64> {
    bessel_yn_counted(n, x, usize::MAX).0
}

/// Natural logarithm of `|Gamma(x)|` over all real `x` except non-positive integers `{0, -1, -2, ...}`.
///
/// Uses `curvebook_math::special::ln_gamma(x)` for `x > 0` and Euler's reflection formula
/// `ln |Gamma(x)| = ln(pi) - ln(|sin(pi * x)|) - ln Gamma(1 - x)` for negative non-integers `x < 0`
/// (Abramowitz & Stegun 1964 §6.1.17; NIST DLMF §5.5.3).
pub(in crate::dsl) fn ln_gamma_abs(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    if x > 0.0 {
        return ln_gamma(x).ok();
    }
    let dist = (x - x.round()).abs();
    if dist == 0.0 {
        return None;
    }
    let sin_pi = (core::f64::consts::PI * dist).sin();
    if !sin_pi.is_finite() || sin_pi <= 0.0 {
        return None;
    }
    let lg_1mx = ln_gamma(1.0 - x).ok()?;
    let val = core::f64::consts::PI.ln() - sin_pi.ln() - lg_1mx;
    val.is_finite().then_some(val)
}

/// Modified Bessel `I0(x)` delegated to [`bessel_in_counted`] so `besseli0` shares the exact
/// domain, overflow threshold, and accuracy of `besseli(0, x)` (DLMF §10.25.2, §10.29.1).
pub(in crate::dsl) fn bessel_i0_counted(x: f64, max_work: usize) -> (Option<f64>, usize) {
    bessel_in_counted(0, x, max_work)
}

/// Modified Bessel `I1(x)` delegated to [`bessel_in_counted`] so `besseli1` shares the exact
/// domain, overflow threshold, and accuracy of `besseli(1, x)` (DLMF §10.25.2, §10.29.1).
pub(in crate::dsl) fn bessel_i1_counted(x: f64, max_work: usize) -> (Option<f64>, usize) {
    bessel_in_counted(1, x, max_work)
}

/// Asymptotic expansion `e^x K_m(x)` for `x >= 40` (`m in {0, 1}`; DLMF §10.40.2).
fn bessel_k_scaled_asymptotic(m: u32, x: f64) -> Option<f64> {
    let mf = f64::from(m);
    let mu = 4.0 * mf * mf;
    let inv_8x = 1.0 / (8.0 * x);
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    let mut prev_abs = f64::INFINITY;
    for k in 1..=36_u32 {
        let odd = f64::from(2 * k - 1);
        let next = term * (mu - odd * odd) * inv_8x / f64::from(k);
        let next_abs = next.abs();
        if !next.is_finite() || (k > 2 && next_abs > prev_abs) {
            break;
        }
        term = next;
        prev_abs = next_abs;
        sum += term;
        if next_abs <= 0.25 * f64::EPSILON * sum.abs() {
            break;
        }
    }
    let val = (core::f64::consts::FRAC_PI_2 / x).sqrt() * sum;
    (val.is_finite() && val > 0.0).then_some(val)
}

/// Exponentially scaled modified Bessel `e^x K_0(x)` for `x > 0` (full-precision
/// `curvebook_math::special::bessel_k` for `x < 40`, DLMF §10.40.2 asymptotic for `x >= 40`).
pub(in crate::dsl) fn bessel_k0_scaled(x: f64) -> Option<f64> {
    if !x.is_finite() || x <= 0.0 {
        return None;
    }
    let ans = if x < 40.0 { x.exp() * math_bessel_k(0, x).ok()? } else { bessel_k_scaled_asymptotic(0, x)? };
    (ans.is_finite() && ans > 0.0).then_some(ans)
}

/// Exponentially scaled modified Bessel `e^x K_1(x)` for `x > 0` (full-precision
/// `curvebook_math::special::bessel_k` for `x < 40`, DLMF §10.40.2 asymptotic for `x >= 40`).
pub(in crate::dsl) fn bessel_k1_scaled(x: f64) -> Option<f64> {
    if !x.is_finite() || x <= 0.0 {
        return None;
    }
    let ans = if x < 40.0 { x.exp() * math_bessel_k(1, x).ok()? } else { bessel_k_scaled_asymptotic(1, x)? };
    (ans.is_finite() && ans > 0.0).then_some(ans)
}

/// Modified Bessel `K0(x)`, `x > 0`: delegated to `curvebook_math::special::bessel_k(0, x)` for
/// full IEEE-754 precision when `x < 700`, with log-scaled DLMF §10.40.2 underflow guard for `x >= 700`.
pub(in crate::dsl) fn bessel_k0(x: f64) -> Option<f64> {
    if !x.is_finite() || x <= 0.0 {
        return None;
    }
    if x < 700.0 {
        return math_bessel_k(0, x).ok().filter(|v| v.is_finite());
    }
    let scaled = bessel_k0_scaled(x)?;
    let ln_val = scaled.ln() - x;
    let val = if ln_val < -745.133_219_101_941_2 { 0.0 } else { ln_val.exp() };
    val.is_finite().then_some(val)
}

/// Modified Bessel `K1(x)`, `x > 0`: delegated to `curvebook_math::special::bessel_k(1, x)` for
/// full IEEE-754 precision when `x < 700`, with log-scaled DLMF §10.40.2 underflow guard for `x >= 700`.
pub(in crate::dsl) fn bessel_k1(x: f64) -> Option<f64> {
    if !x.is_finite() || x <= 0.0 {
        return None;
    }
    if x < 700.0 {
        return math_bessel_k(1, x).ok().filter(|v| v.is_finite());
    }
    let scaled = bessel_k1_scaled(x)?;
    let ln_val = scaled.ln() - x;
    let val = if ln_val < -745.133_219_101_941_2 { 0.0 } else { ln_val.exp() };
    val.is_finite().then_some(val)
}

/// Modified Bessel function of the first kind `I_n(x)` for integer order `n` with internal
/// iteration metering and Debye uniform asymptotic overflow/underflow screening.
///
/// Uses the strictly positive ascending power series (DLMF §10.25.2) for `|x| <= 25`,
/// Olver/Debye asymptotic bounds (DLMF §10.41.3; Olver 1954) to reject guaranteed `f64` overflow
/// or underflow before entering the recurrence, and Miller's downward recurrence
/// `I_{k-1}(x) = I_{k+1}(x) + (2k/x) I_k(x)` normalized by `I_0(x) + 2 sum_{k>=1} I_k(x) = exp(x)`
/// (DLMF §10.29.1, §10.35.1; Press et al. 2007 §6.6) with log-scale rescaling for `|x| > 25`.
/// Symmetry: `I_{-n}(x) = I_n(x)` (DLMF §10.27.1), `I_n(-x) = (-1)^n I_n(x)` (DLMF §10.34.1).
pub(in crate::dsl) fn bessel_in_counted(n: i32, x: f64, max_work: usize) -> (Option<f64>, usize) {
    let m = n.unsigned_abs();
    if m > MAX_BESSEL_ORDER as u32 || !x.is_finite() {
        return (None, 1);
    }
    let ax = x.abs();
    if ax == 0.0 {
        return (Some(if m == 0 { 1.0 } else { 0.0 }), 1);
    }
    let sign = if x < 0.0 && m % 2 == 1 { -1.0 } else { 1.0 };
    if ax <= 25.0 {
        let mf = f64::from(m);
        let ln_lead = mf * (0.5 * ax).ln() - ln_factorial(u64::from(m));
        let q = 0.25 * ax * ax;
        let mut sum = 1.0_f64;
        let mut term = 1.0_f64;
        let mut work = 0_usize;
        for k in 1..=256_u32 {
            work += 1;
            if work > max_work {
                return (None, work);
            }
            let kf = f64::from(k);
            term *= q / (kf * (mf + kf));
            sum += term;
            if term <= sum * 1e-16 {
                break;
            }
        }
        let ln_val = ln_lead + sum.ln();
        if !ln_val.is_finite() || ln_val > 710.0 {
            return (None, work.max(1));
        }
        if ln_val < -745.133_219_101_941_2 {
            return (Some(0.0), work.max(1));
        }
        let val = sign * ln_val.exp();
        return (val.is_finite().then_some(val), work.max(1));
    }
    // Debye / Olver uniform asymptotic bound (DLMF §10.41.3):
    // ln I_m(x) = r - m * asinh(m / x) - 0.5 * ln(2 * pi * r) + O(1 / r), r = hypot(m, x).
    let mf = f64::from(m);
    let r = mf.hypot(ax);
    let ln_debye = if m == 0 {
        ax - 0.5 * (2.0 * core::f64::consts::PI * ax).ln()
    } else {
        r - mf * (mf / ax).asinh() - 0.5 * (2.0 * core::f64::consts::PI * r).ln()
    };
    if !ln_debye.is_finite() || ln_debye > 711.0 {
        return (None, 1);
    }
    if ln_debye < -748.0 {
        return (Some(0.0), 1);
    }

    let m_base = m.max(ax.ceil() as u32);
    let extra = (40.0 * ax.max(mf)).sqrt().ceil() as u32 + 32;
    let m_start = m_base.saturating_add(extra);
    let needed = m_start as usize;
    if needed > max_work {
        return (None, max_work.saturating_add(1));
    }
    let two_over_x = 2.0 / ax;
    const RESCALE: f64 = 1e-100;
    const LN_RESCALE: f64 = -230.258_509_299_404_6; // -100 * ln(10)

    let mut bip = 0.0_f64;
    let mut bi = 1.0_f64;
    let mut sum = 0.0_f64;
    let mut ans = 0.0_f64;
    let mut have_ans = false;
    let mut ans_log_scale = 0.0_f64;

    for k in (1..=m_start).rev() {
        if k == m {
            ans = bi;
            have_ans = true;
        }
        sum += 2.0 * bi;
        let bim = bip + f64::from(k) * two_over_x * bi;
        bip = bi;
        bi = bim;
        if bi > 1e100 {
            bi *= RESCALE;
            bip *= RESCALE;
            sum *= RESCALE;
            if have_ans {
                ans_log_scale += LN_RESCALE;
            }
        }
    }
    if m == 0 {
        ans = bi;
        have_ans = true;
    }
    sum += bi;
    if !have_ans || ans <= 0.0 || sum <= 0.0 || !sum.is_finite() {
        return (None, needed.max(1));
    }
    let ln_val = ans.ln() + ans_log_scale + ax - sum.ln();
    if !ln_val.is_finite() || ln_val > 710.0 {
        return (None, needed.max(1));
    }
    if ln_val < -745.133_219_101_941_2 {
        return (Some(0.0), needed.max(1));
    }
    let val = sign * ln_val.exp();
    (val.is_finite().then_some(val), needed.max(1))
}

/// Modified Bessel function of the second kind `K_n(x)` for integer order `n` and `x > 0` with
/// exponential scaling, log-scale rescaling, and internal iteration metering.
///
/// Uses symmetry `K_{-n}(x) = K_n(x)` (DLMF §10.27.3), Debye uniform asymptotic screening
/// (DLMF §10.41.4), and the unconditionally stable upward recurrence
/// `(e^x K_{k+1}) = (e^x K_{k-1}) + (2k/x)(e^x K_k)` seeded from [`bessel_k0_scaled`] and
/// [`bessel_k1_scaled`] with periodic log-scale rescaling (DLMF §10.29.1; Press et al. 2007 §6.6).
pub(in crate::dsl) fn bessel_kn_counted(n: i32, x: f64, max_work: usize) -> (Option<f64>, usize) {
    let m = n.unsigned_abs();
    if m > MAX_BESSEL_ORDER as u32 || !x.is_finite() || x <= 0.0 {
        return (None, 1);
    }
    if m == 0 {
        return (bessel_k0(x), 1);
    }
    if m == 1 {
        return (bessel_k1(x), 1);
    }
    if m <= 20 && x < 700.0 {
        let work = (m - 1) as usize;
        if work > max_work {
            return (None, work);
        }
        return (math_bessel_k(n, x).ok().filter(|v| v.is_finite()), work.max(1));
    }
    if m >= 10 {
        let mf = f64::from(m);
        let r = mf.hypot(x);
        let ln_debye = mf * (mf / x).asinh() - r + 0.5 * (core::f64::consts::FRAC_PI_2 / r).ln();
        if !ln_debye.is_finite() || ln_debye > 712.0 {
            return (None, 1);
        }
        if ln_debye < -748.0 {
            return (Some(0.0), 1);
        }
    }
    let (mut k_prev, mut k_curr, x_shift) = if x < 40.0 {
        let (Ok(k0), Ok(k1)) = (math_bessel_k(0, x), math_bessel_k(1, x)) else {
            return (None, 1);
        };
        (k0, k1, 0.0)
    } else {
        let (Some(k0s), Some(k1s)) = (bessel_k_scaled_asymptotic(0, x), bessel_k_scaled_asymptotic(1, x)) else {
            return (None, 1);
        };
        (k0s, k1s, x)
    };
    if !k_prev.is_finite() || !k_curr.is_finite() || k_curr <= 0.0 {
        return (None, 1);
    }
    const RESCALE: f64 = 1e-100;
    const LN_RESCALE_UP: f64 = 230.258_509_299_404_6; // +100 * ln(10)
    let two_over_x = 2.0 / x;
    let mut log_scale = 0.0_f64;
    let mut work = 0_usize;
    for k in 1..m {
        work += 1;
        if work > max_work {
            return (None, work);
        }
        let k_next = k_prev + f64::from(k) * two_over_x * k_curr;
        if !k_next.is_finite() {
            return (None, work);
        }
        k_prev = k_curr;
        k_curr = k_next;
        if k_curr > 1e100 {
            k_curr *= RESCALE;
            k_prev *= RESCALE;
            log_scale += LN_RESCALE_UP;
            // K_k(x) is strictly increasing with k >= 1; once K_k already overflows f64, K_m must too.
            if k_curr.ln() + log_scale - x_shift > 710.0 {
                return (None, work);
            }
        }
    }
    if log_scale == 0.0 && x_shift == 0.0 {
        return (k_curr.is_finite().then_some(k_curr), work.max(1));
    }
    if log_scale == 0.0 && x_shift < 700.0 {
        let val = k_curr * (-x_shift).exp();
        return (val.is_finite().then_some(val), work.max(1));
    }
    let ln_val = k_curr.ln() + log_scale - x_shift;
    if !ln_val.is_finite() || ln_val > 710.0 {
        return (None, work.max(1));
    }
    if ln_val < -745.133_219_101_941_2 {
        return (Some(0.0), work.max(1));
    }
    let val = ln_val.exp();
    (val.is_finite().then_some(val), work.max(1))
}

/// Factorial `n!` for non-negative integers `n` (`0 <= n <= 170`).
///
/// Reference: Abramowitz & Stegun (1964) §6.1.6.
pub(in crate::dsl) fn factorial_f64(x: f64) -> Option<f64> {
    if !x.is_finite() || x < 0.0 {
        return None;
    }
    let r = x.round();
    if (x - r).abs() > 1e-12 || r > 170.0 {
        return None;
    }
    let n = r as u32;
    let mut acc = 1.0_f64;
    for k in 2..=n {
        acc *= f64::from(k);
    }
    acc.is_finite().then_some(acc)
}

/// Binomial upper cumulative tail `P(X >= ceil(k)) = sum_{j = ceil(k)}^{n} C(n, j) p^j (1 - p)^{n - j}`.
///
/// Evaluated via the exact regularized incomplete beta identity `I_p(j0, n - j0 + 1)`
/// (Abramowitz & Stegun 1964 §26.5.24; DLMF §8.17.5).
pub(in crate::dsl) fn binomial_upper_tail(k: f64, n: f64, p: f64) -> Option<f64> {
    if !k.is_finite() || !n.is_finite() || !p.is_finite() {
        return None;
    }
    if !(0.0..=1.0).contains(&p) || n < 0.0 || n > 1e15 {
        return None;
    }
    let n_int = n.round();
    if (n - n_int).abs() > 1e-12 {
        return None;
    }
    let j0 = k.ceil();
    if j0 <= 0.0 {
        return Some(1.0);
    }
    if j0 > n_int {
        return Some(0.0);
    }
    reg_beta(p, j0, n_int - j0 + 1.0).ok()
}

pub(in crate::dsl) fn is_non_positive_integer(v: f64) -> bool {
    v <= 0.0 && (v - v.round()).abs() < 1e-12
}

/// Optimal-truncation asymptotic series `2F0(a, a - b + 1; ; inv_z)` (DLMF §13.7.1–§13.7.3)
/// where `inv_z = -1 / z` (`-1 / z < 0` for `U(a, b, z)` at `z > 0`, and `-1 / z > 0` for
/// `1F1(a; b; z)` at `z < 0`). Returns `(Some(sum), work)` only when optimal truncation reaches
/// `|last_term| <= 1e-13 * |sum|` and alternating cancellation remains `<= 1e10`.
pub(in crate::dsl) fn hyp2f0_asymp_counted(a: f64, b: f64, inv_z: f64, max_work: usize) -> (Option<f64>, usize) {
    const MAX_TERMS: usize = 128;
    let c2 = a - b + 1.0;
    let mut sum = NeumaierSum::new();
    sum.add(1.0);
    let mut term = 1.0_f64;
    let mut prev_abs = 1.0_f64;
    let mut max_abs = 1.0_f64;
    let mut work = 0_usize;

    for k in 0..MAX_TERMS {
        work += 1;
        if work > max_work {
            return (None, work);
        }
        let kf = k as f64;
        let factor = ((a + kf) * (c2 + kf) / (kf + 1.0)) * inv_z;
        let next = term * factor;
        if !next.is_finite() {
            return (None, work);
        }
        if next == 0.0 {
            let total = sum.total();
            let ok = total.is_finite() && max_abs <= 1e10 * total.abs().max(f64::MIN_POSITIVE);
            return (ok.then_some(total), work);
        }
        let next_abs = next.abs();
        let cur_total = sum.total();
        if k >= 2 && next_abs > prev_abs {
            let ok = cur_total.is_finite() && prev_abs <= 1e-13 * cur_total.abs().max(f64::MIN_POSITIVE) && max_abs <= 1e10 * cur_total.abs();
            return (ok.then_some(cur_total), work);
        }
        term = next;
        prev_abs = next_abs;
        max_abs = max_abs.max(next_abs);
        sum.add(term);
        let updated = sum.total();
        if !updated.is_finite() {
            return (None, work);
        }
        max_abs = max_abs.max(updated.abs());
        if k >= 2 && next_abs <= 1e-15 * updated.abs().max(f64::MIN_POSITIVE) {
            let ok = max_abs <= 1e10 * updated.abs().max(f64::MIN_POSITIVE);
            return (ok.then_some(updated), work);
        }
    }
    (None, work.max(1))
}

/// Confluent hypergeometric function `1F1(a; b; z)` (Kummer's `M(a, b, z)`, DLMF §13.2 & §13.7)
/// with internal iteration metering:
///
/// - Rejects non-positive integer poles `b in {0, -1, -2, ...}` (`None`);
/// - Uses exact identities `1F1(0; b; z) = 1`, `1F1(a; b; 0) = 1`, `1F1(b; b; z) = exp(z)`;
/// - Uses Kummer's transformation `1F1(a; b; z) = exp(z) 1F1(b - a; b; -z)` for `z < -1`
///   (DLMF §13.2.39), falling back for large negative `z <= -30` when the transformed series
///   overflows (`z < -709`) or suffers `> 1e4` cancellation to DLMF §13.7.2 asymptotic
///   `(Gamma(b)/Gamma(b-a)) (-z)^(-a) 2F0(a, a-b+1; ; -1/z)` whenever the `exp(z)` branch is
///   `< 1e-16` relative to the algebraic branch and optimal truncation error is `<= 1e-13`;
/// - Uses Neumaier-compensated Kummer power series (up to `4000` terms) elsewhere, verifying
///   that `k` is strictly past the analytical growth peak (`|factor(k+1)| < |factor(k)|` and
///   tail-ratio upper bound `< 0.9`) before terminating, returning `None` if `f64` overflows,
///   cancellation exceeds `1e4`, or iteration work exceeds `max_work`.
pub(in crate::dsl) fn hyp1f1_counted(a: f64, b: f64, z: f64, max_work: usize) -> (Option<f64>, usize) {
    if !a.is_finite() || !b.is_finite() || !z.is_finite() || is_non_positive_integer(b) {
        return (None, 1);
    }
    if z == 0.0 || a == 0.0 {
        return (Some(1.0), 1);
    }
    if (a - b).abs() == 0.0 {
        let v = z.exp();
        return (v.is_finite().then_some(v), 1);
    }
    let mut total_work = 0_usize;
    if z < -1.0 {
        let (t_opt, w1) = hyp1f1_series_counted(b - a, b, -z, max_work);
        total_work = total_work.saturating_add(w1);
        if total_work > max_work {
            return (None, total_work);
        }
        if let Some(transformed) = t_opt {
            let scaled = z.exp() * transformed;
            if scaled.is_finite() {
                return (Some(scaled), total_work.max(1));
            }
        }
        if z <= -30.0 {
            let (a_opt, w2) = hyp1f1_large_neg_z_counted(a, b, z, max_work.saturating_sub(total_work));
            total_work = total_work.saturating_add(w2);
            if total_work > max_work {
                return (None, total_work);
            }
            if let Some(asymp) = a_opt {
                return (Some(asymp), total_work.max(1));
            }
        }
    }
    let (res, w3) = hyp1f1_series_counted(a, b, z, max_work.saturating_sub(total_work));
    total_work = total_work.saturating_add(w3);
    if total_work > max_work { (None, total_work) } else { (res, total_work.max(1)) }
}

pub(in crate::dsl) fn hyp1f1_large_neg_z_counted(a: f64, b: f64, z: f64, max_work: usize) -> (Option<f64>, usize) {
    // At z <= -30, the algebraic term dominates the exp(z) term only when b - a is not a pole
    // (if b - a <= 0 integer, M(b-a, b, -z) is a polynomial) and the log-ratio < -37 (< 1e-16).
    let bma = b - a;
    if is_non_positive_integer(bma) {
        return (None, 1);
    }
    let neg_z = -z;
    if !is_non_positive_integer(a) {
        let (Ok(gbma), Ok(ga)) = (gamma(bma), gamma(a)) else {
            return (None, 1);
        };
        let log_exp_over_alg = (gbma.abs() / ga.abs()).ln() + z + (2.0 * a - b) * neg_z.ln();
        if log_exp_over_alg > -37.0 {
            return (None, 1);
        }
    }
    let (asymp_opt, work) = hyp2f0_asymp_counted(a, b, -1.0 / z, max_work);
    let Some(asymp_series) = asymp_opt else {
        return (None, work);
    };
    let (Ok(gb), Ok(gbma)) = (gamma(b), gamma(bma)) else {
        return (None, work);
    };
    let val = (gb / gbma) * neg_z.powf(-a) * asymp_series;
    (val.is_finite().then_some(val), work)
}

pub(in crate::dsl) fn hyp1f1_series_counted(a: f64, b: f64, z: f64, max_work: usize) -> (Option<f64>, usize) {
    const MAX_ITERS: usize = 4_000;
    let mut term = 1.0_f64;
    let mut sum = NeumaierSum::new();
    sum.add(1.0);
    let mut max_abs = 1.0_f64;
    let mut prev_small = false;
    let az = z.abs();
    let mut work = 0_usize;
    for k in 0..MAX_ITERS {
        work += 1;
        if work > max_work {
            return (None, work);
        }
        let kf = k as f64;
        let denom = b + kf;
        if denom == 0.0 {
            return (None, work);
        }
        let factor = ((a + kf) / denom) * (z / (kf + 1.0));
        // For b + k > 0, every subsequent |factor(j)| (j >= k) is uniformly bounded above by:
        // |z| * min(max(|a+k|/(b+k), 1)/(k+1), max(|a+k|/(k+1), 1)/(b+k)) (DLMF §13.2.2).
        let future_bound = if denom > 0.0 {
            let a_abs = (a + kf).abs();
            let bound1 = (a_abs / denom).max(1.0) * (az / (kf + 1.0));
            let bound2 = (a_abs / (kf + 1.0)).max(1.0) * (az / denom);
            bound1.min(bound2)
        } else {
            f64::INFINITY
        };
        term *= factor;
        if !term.is_finite() {
            return (None, work);
        }
        if term == 0.0 {
            let exact_zero = (a + kf) == 0.0;
            if !exact_zero && !(denom > 0.0 && future_bound < 0.9) {
                return (None, work);
            }
            let total = sum.total();
            let ok = if total == 0.0 { max_abs <= 1e4 } else { max_abs <= 1e4 * total.abs().max(f64::MIN_POSITIVE) };
            return (ok.then_some(total), work);
        }
        max_abs = max_abs.max(term.abs());
        sum.add(term);
        let total = sum.total();
        if !total.is_finite() {
            return (None, work);
        }
        max_abs = max_abs.max(total.abs());
        let is_small = term.abs() <= 1e-14 * total.abs().max(f64::MIN_POSITIVE);
        // When future_bound < 0.9, the infinite remainder sum_{j>k} |T_j| is rigorously bounded by
        // |T_k| * future_bound / (1 - future_bound), preventing premature termination before any
        // growth peak while still converging when |factor(k)| approaches future_bound from below.
        let past_growth =
            denom > 0.0 && future_bound < 0.9 && term.abs() * future_bound <= 1e-14 * (1.0 - future_bound) * total.abs().max(f64::MIN_POSITIVE);
        if k >= 1 && is_small && prev_small && past_growth {
            let res = if max_abs > 1e4 * total.abs().max(f64::MIN_POSITIVE) { None } else { Some(total) };
            return (res, work);
        }
        prev_small = is_small;
    }
    (None, work.max(1))
}

fn ln_gamma_sign(x: f64) -> Option<(f64, f64)> {
    if !x.is_finite() || is_non_positive_integer(x) {
        return None;
    }
    if x > 0.0 {
        let lg = ln_gamma(x).ok()?;
        return lg.is_finite().then_some((lg, 1.0));
    }
    let lg_refl = ln_gamma(1.0 - x).ok()?;
    let n_floor = x.floor();
    let frac = x - n_floor;
    let sin_abs = (core::f64::consts::PI * frac.min(1.0 - frac)).sin().abs();
    if sin_abs <= 0.0 || !sin_abs.is_finite() {
        return None;
    }
    let lg = core::f64::consts::PI.ln() - sin_abs.ln() - lg_refl;
    let sign = if n_floor.rem_euclid(2.0) == 0.0 { 1.0 } else { -1.0 };
    lg.is_finite().then_some((lg, sign))
}

fn signed_exp_checked(ln_val: f64, sign: f64) -> Option<f64> {
    if !ln_val.is_finite() || ln_val > 709.782_712_893_384 {
        return None;
    }
    if ln_val < -745.133_219_101_941_2 {
        return Some(0.0);
    }
    let v = sign * ln_val.exp();
    v.is_finite().then_some(v)
}

fn scale_series_ln_pre(series_val: f64, ln_pre: f64, sg_pre: f64) -> Option<f64> {
    if series_val == 0.0 {
        return Some(0.0);
    }
    signed_exp_checked(ln_pre + series_val.abs().ln(), sg_pre * series_val.signum())
}

fn hyp2f1_inv_z_counted(a: f64, b: f64, c: f64, z: f64, max_work: usize) -> (Option<f64>, usize) {
    let bma = b - a;
    if ((bma - bma.round()).abs() <= 1e-4) || is_non_positive_integer(a) || is_non_positive_integer(b) {
        return (None, 1);
    }
    let inv_z = 1.0 / z;
    let ln_neg_z = (-z).ln();
    let (Some((lg_c, sg_c)), Some((lg_a, sg_a)), Some((lg_b, sg_b))) = (ln_gamma_sign(c), ln_gamma_sign(a), ln_gamma_sign(b)) else {
        return (None, 1);
    };

    let mut total_work = 0_usize;
    let term1 = if is_non_positive_integer(c - a) {
        0.0
    } else {
        let (Some((lg_bma, sg_bma)), Some((lg_ca, sg_ca))) = (ln_gamma_sign(bma), ln_gamma_sign(c - a)) else {
            return (None, total_work.max(1));
        };
        let (s1_opt, w1) = hyp2f1_series_counted(a, a - c + 1.0, a - b + 1.0, inv_z, max_work);
        total_work = total_work.saturating_add(w1);
        if total_work > max_work {
            return (None, total_work);
        }
        let Some(s1) = s1_opt else {
            return (None, total_work.max(1));
        };
        let ln_pref1 = lg_c + lg_bma - lg_b - lg_ca - a * ln_neg_z;
        let Some(v1) = scale_series_ln_pre(s1, ln_pref1, sg_c * sg_bma * sg_b * sg_ca) else {
            return (None, total_work.max(1));
        };
        v1
    };

    let term2 = if is_non_positive_integer(c - b) {
        0.0
    } else {
        let (Some((lg_amb, sg_amb)), Some((lg_cb, sg_cb))) = (ln_gamma_sign(a - b), ln_gamma_sign(c - b)) else {
            return (None, total_work.max(1));
        };
        let (s2_opt, w2) = hyp2f1_series_counted(b, b - c + 1.0, b - a + 1.0, inv_z, max_work.saturating_sub(total_work));
        total_work = total_work.saturating_add(w2);
        if total_work > max_work {
            return (None, total_work);
        }
        let Some(s2) = s2_opt else {
            return (None, total_work.max(1));
        };
        let ln_pref2 = lg_c + lg_amb - lg_a - lg_cb - b * ln_neg_z;
        let Some(v2) = scale_series_ln_pre(s2, ln_pref2, sg_c * sg_amb * sg_a * sg_cb) else {
            return (None, total_work.max(1));
        };
        v2
    };

    let ans = term1 + term2;
    let ok = ans.is_finite() && (term1.abs() + term2.abs()) <= 1e4 * ans.abs().max(f64::MIN_POSITIVE);
    (ok.then_some(ans), total_work.max(1))
}

#[derive(Clone, Copy)]
struct NearOneDomain {
    x: f64,
    one_minus_x: f64,
    ln_pre: f64,
}

impl NearOneDomain {
    #[inline]
    fn shifted_ln_pre(self, delta_ln_pre: f64) -> Self {
        Self { ln_pre: self.ln_pre + delta_ln_pre, ..self }
    }
}

fn hyp2f1_near_one_int_d_counted(a: f64, b: f64, c: f64, dom: NearOneDomain, m: i64, max_work: usize) -> (Option<f64>, usize) {
    let w = dom.one_minus_x;
    if m < 0 {
        let (a2, b2) = (c - a, c - b);
        let dom2 = dom.shifted_ln_pre((m as f64) * w.ln());
        if (is_non_positive_integer(a2) && -a2 <= 4096.0) || (is_non_positive_integer(b2) && -b2 <= 4096.0) {
            let (s_opt, work) = hyp2f1_series_counted(a2, b2, c, dom.x, max_work);
            return (s_opt.and_then(|s| scale_series_ln_pre(s, dom2.ln_pre, 1.0)), work);
        }
        return hyp2f1_near_one_int_d_counted(a2, b2, c, dom2, -m, max_work);
    }

    #[allow(clippy::cast_sign_loss)]
    let mu = m as usize;
    let mf = m as f64;
    let (Some((lg_c, sg_c)), Ok(lg_m_plus_1)) = (ln_gamma_sign(c), ln_gamma(mf + 1.0)) else {
        return (None, 1);
    };
    let ln_w = w.ln();
    let mut total_work = 1_usize;

    let part1 = if mu > 0 && !is_non_positive_integer(a + mf) && !is_non_positive_integer(b + mf) {
        let (Some((lg_am, sg_am)), Some((lg_bm, sg_bm)), Ok(lg_m)) = (ln_gamma_sign(a + mf), ln_gamma_sign(b + mf), ln_gamma(mf)) else {
            return (None, total_work);
        };
        let ln_p1 = dom.ln_pre + lg_c + lg_m - lg_am - lg_bm;
        let sg_p1 = sg_c * sg_am * sg_bm;
        let mut t = 1.0_f64;
        let mut s = NeumaierSum::new();
        s.add(1.0);
        let mut max_p1_abs = 1.0_f64;
        let mut ln_sc = 0.0_f64;
        for k in 1..mu {
            total_work += 1;
            if total_work > max_work {
                return (None, total_work);
            }
            let kf = k as f64;
            t *= -((a + kf - 1.0) * (b + kf - 1.0) * w) / (kf * (mf - kf));
            if !t.is_finite() {
                return (None, total_work);
            }
            if t == 0.0 {
                break;
            }
            max_p1_abs = max_p1_abs.max(t.abs());
            s.add(t);
            let sv = s.total();
            max_p1_abs = max_p1_abs.max(sv.abs());
            if t.abs().max(sv.abs()) > 1e100 {
                t *= 1e-100;
                s = NeumaierSum::new();
                s.add(sv * 1e-100);
                max_p1_abs *= 1e-100;
                ln_sc += 230.258_509_299_404_6;
            }
        }
        let s_tot = s.total();
        if s_tot == 0.0 {
            if max_p1_abs > 1e4 {
                return (None, total_work);
            }
            0.0
        } else if max_p1_abs > 1e4 * s_tot.abs().max(f64::MIN_POSITIVE) {
            return (None, total_work);
        } else {
            let Some(v) = signed_exp_checked(ln_p1 + ln_sc + s_tot.abs().ln(), sg_p1 * s_tot.signum()) else {
                return (None, total_work);
            };
            v
        }
    } else {
        0.0
    };

    let part2 = if !is_non_positive_integer(a) && !is_non_positive_integer(b) {
        let (Some((lg_a, sg_a)), Some((lg_b, sg_b)), Ok(d1), Ok(dmp1), Ok(dam), Ok(dbm)) =
            (ln_gamma_sign(a), ln_gamma_sign(b), digamma(1.0), digamma(mf + 1.0), digamma(a + mf), digamma(b + mf))
        else {
            return (None, total_work);
        };
        let ln_p2 = dom.ln_pre + lg_c - lg_a - lg_b - lg_m_plus_1 + mf * ln_w;
        let sg_m = if (mu & 1) == 0 { 1.0 } else { -1.0 };
        let sg_p2 = sg_c * sg_a * sg_b * sg_m;

        let mut h = d1 + dmp1 - dam - dbm - ln_w;
        let mut coeff = 1.0_f64;
        let mut s = NeumaierSum::new();
        s.add(h);
        let mut max_p2_abs = h.abs();
        let mut ln_sc = 0.0_f64;
        let min_j = (-(a + mf)).max(-(b + mf)).max(0.0);
        let mut converged = false;
        for j in 1..10_000_usize {
            total_work += 1;
            if total_work > max_work {
                return (None, total_work);
            }
            let jf = j as f64;
            let amj = a + mf + jf - 1.0;
            let bmj = b + mf + jf - 1.0;
            coeff *= (amj * bmj * w) / (jf * (mf + jf));
            h += 1.0 / jf + 1.0 / (mf + jf) - 1.0 / amj - 1.0 / bmj;
            let term = coeff * h;
            if !term.is_finite() {
                return (None, total_work);
            }
            max_p2_abs = max_p2_abs.max(term.abs());
            s.add(term);
            let sv = s.total();
            max_p2_abs = max_p2_abs.max(sv.abs());
            if jf > min_j && term.abs() <= 0.25 * f64::EPSILON * sv.abs().max(f64::MIN_POSITIVE) {
                converged = true;
                break;
            }
            if coeff.abs().max(sv.abs()) > 1e100 {
                coeff *= 1e-100;
                s = NeumaierSum::new();
                s.add(sv * 1e-100);
                max_p2_abs *= 1e-100;
                ln_sc += 230.258_509_299_404_6;
            }
        }
        if !converged {
            return (None, total_work);
        }
        let s_tot = s.total();
        if s_tot == 0.0 {
            if max_p2_abs > 1e4 {
                return (None, total_work);
            }
            0.0
        } else if max_p2_abs > 1e4 * s_tot.abs().max(f64::MIN_POSITIVE) {
            return (None, total_work);
        } else {
            let Some(v) = signed_exp_checked(ln_p2 + ln_sc + s_tot.abs().ln(), sg_p2 * s_tot.signum()) else {
                return (None, total_work);
            };
            v
        }
    } else {
        0.0
    };

    let ans = part1 + part2;
    let ok = ans.is_finite() && (part1.abs() + part2.abs()) <= 1e4 * ans.abs().max(f64::MIN_POSITIVE);
    (ok.then_some(ans), total_work.max(1))
}

fn hyp2f1_euler_integral_counted(a: f64, b: f64, c: f64, dom: NearOneDomain, max_work: usize) -> (Option<f64>, usize) {
    let cb = c - b;
    let Ok(lb) = ln_beta(b, cb) else {
        return (None, 1);
    };
    let ln_b_inv = -lb;
    let ln_pi_half = (0.5 * core::f64::consts::PI).ln();
    let phi = |s: f64| -> f64 {
        let abss = s.abs();
        if abss > 700.0 {
            return f64::NEG_INFINITY;
        }
        let ln_pi_ch = if abss > 35.0 { ln_pi_half + abss } else { (core::f64::consts::PI * s.cosh()).ln() };
        let arg = core::f64::consts::PI * s.sinh();
        let (ln_t, ln_omt, one_m_xt) = if arg >= 37.0 {
            let omt = if arg > 745.0 { 0.0 } else { (-arg).exp() };
            (0.0, -arg, dom.one_minus_x + dom.x * omt)
        } else if arg <= -37.0 {
            let t_val = if arg < -745.0 { 0.0 } else { arg.exp() };
            (arg, 0.0, 1.0 - dom.x * t_val)
        } else if arg >= 0.0 {
            let e = (-arg).exp();
            let omt = e / (1.0 + e);
            let l1p = e.ln_1p();
            (-l1p, -arg - l1p, dom.one_minus_x + dom.x * omt)
        } else {
            let e = arg.exp();
            let t_val = e / (1.0 + e);
            let l1p = e.ln_1p();
            (arg - l1p, -l1p, 1.0 - dom.x * t_val)
        };
        if one_m_xt <= 0.0 || !one_m_xt.is_finite() {
            return f64::NEG_INFINITY;
        }
        dom.ln_pre + ln_b_inv + ln_pi_ch + b * ln_t + cb * ln_omt - a * one_m_xt.ln()
    };

    let mut total_work = 0_usize;
    let mut n_steps = 32_usize;
    let eval_trap = |n: usize, work: &mut usize| -> Option<f64> {
        let half_s = 6.0_f64;
        let step = (2.0 * half_s) / (n as f64);
        let mut max_p = f64::NEG_INFINITY;
        let mut total = 0.0_f64;
        for i in 0..=n {
            *work += 1;
            if *work > max_work {
                return None;
            }
            let s = -half_s + (i as f64) * step;
            let p = phi(s);
            if !p.is_finite() {
                continue;
            }
            let w_ln = if i == 0 || i == n { p - 2.0_f64.ln() } else { p };
            if max_p == f64::NEG_INFINITY {
                max_p = w_ln;
                total = 1.0;
            } else if w_ln > max_p {
                total = total * (max_p - w_ln).exp() + 1.0;
                max_p = w_ln;
            } else if w_ln - max_p > -45.0 {
                total += (w_ln - max_p).exp();
            }
        }
        if !max_p.is_finite() || total <= 0.0 { Some(f64::NEG_INFINITY) } else { Some(max_p + (step * total).ln()) }
    };

    let Some(mut prev_ln) = eval_trap(n_steps, &mut total_work) else {
        return (None, total_work);
    };
    for _ in 0..5 {
        n_steps *= 2;
        let Some(curr_ln) = eval_trap(n_steps, &mut total_work) else {
            return (None, total_work);
        };
        if curr_ln.is_finite() && prev_ln.is_finite() && (curr_ln - prev_ln).abs() <= 1e-12 {
            return (signed_exp_checked(curr_ln, 1.0), total_work.max(1));
        }
        prev_ln = curr_ln;
    }
    (signed_exp_checked(prev_ln, 1.0), total_work.max(1))
}

fn hyp2f1_near_one_euler_or_shift_counted(a: f64, b: f64, c: f64, dom: NearOneDomain, depth: usize, max_work: usize) -> (Option<f64>, usize) {
    // Require min(beta, gamma - beta) >= 0.25 so the fixed s in [-6, 6] tanh-sinh window
    // (|arg| = pi * sinh(6) ~= 633.7) captures tail mass to better than exp(-158) < 1e-68;
    // smaller positive parameters route through the exact Gauss contiguous +1 shift recurrence.
    const MIN_EULER_PARAM: f64 = 0.25;
    if b >= MIN_EULER_PARAM && c - b >= MIN_EULER_PARAM {
        return hyp2f1_euler_integral_counted(a, b, c, dom, max_work);
    }
    if a >= MIN_EULER_PARAM && c - a >= MIN_EULER_PARAM {
        return hyp2f1_euler_integral_counted(b, a, c, dom, max_work);
    }
    let d = c - a - b;
    let (a2, b2) = (c - a, c - b);
    let dom2 = dom.shifted_ln_pre(d * dom.one_minus_x.ln());
    if b2 >= MIN_EULER_PARAM && c - b2 >= MIN_EULER_PARAM {
        return hyp2f1_euler_integral_counted(a2, b2, c, dom2, max_work);
    }
    if a2 >= MIN_EULER_PARAM && c - a2 >= MIN_EULER_PARAM {
        return hyp2f1_euler_integral_counted(b2, a2, c, dom2, max_work);
    }
    if depth >= 8 || max_work < 4 {
        return (None, 1);
    }
    let mut total_work = 1_usize;
    if c <= 0.0 || (b >= MIN_EULER_PARAM && c - b < MIN_EULER_PARAM) || (a >= MIN_EULER_PARAM && c - a < MIN_EULER_PARAM) {
        let (t1_opt, w1) = hyp2f1_near_one_euler_or_shift_counted(a, b, c + 1.0, dom, depth + 1, max_work);
        total_work = total_work.saturating_add(w1);
        let Some(t1) = t1_opt else {
            return (None, total_work);
        };
        let (t2_opt, w2) = hyp2f1_near_one_euler_or_shift_counted(a + 1.0, b + 1.0, c + 2.0, dom, depth + 1, max_work.saturating_sub(total_work));
        total_work = total_work.saturating_add(w2);
        let Some(t2) = t2_opt else {
            return (None, total_work);
        };
        let s2 = (a * b / (c * (c + 1.0))) * dom.x * t2;
        let ans = t1 + s2;
        let ok = ans.is_finite() && (t1.abs() + s2.abs()) <= 1e4 * ans.abs().max(f64::MIN_POSITIVE);
        return (ok.then_some(ans), total_work);
    }
    let (t1_opt, w1) = hyp2f1_near_one_euler_or_shift_counted(a, b + 1.0, c, dom, depth + 1, max_work);
    total_work = total_work.saturating_add(w1);
    let Some(t1) = t1_opt else {
        return (None, total_work);
    };
    let (t2_opt, w2) = hyp2f1_near_one_euler_or_shift_counted(a, b + 1.0, c + 1.0, dom, depth + 1, max_work.saturating_sub(total_work));
    total_work = total_work.saturating_add(w2);
    let Some(t2) = t2_opt else {
        return (None, total_work);
    };
    let s1 = dom.one_minus_x * t1;
    let s2 = ((c - a) / c) * dom.x * t2;
    let ans = s1 + s2;
    let ok = ans.is_finite() && (s1.abs() + s2.abs()) <= 1e4 * ans.abs().max(f64::MIN_POSITIVE);
    (ok.then_some(ans), total_work)
}

fn hyp2f1_near_one_counted(a: f64, b: f64, c: f64, dom: NearOneDomain, max_work: usize) -> (Option<f64>, usize) {
    if !dom.one_minus_x.is_finite() || dom.one_minus_x <= 0.0 {
        return (None, 1);
    }
    if (is_non_positive_integer(a) && -a <= 4096.0) || (is_non_positive_integer(b) && -b <= 4096.0) {
        let (s_opt, work) = hyp2f1_series_counted(a, b, c, dom.x, max_work);
        return (s_opt.and_then(|s| scale_series_ln_pre(s, dom.ln_pre, 1.0)), work);
    }
    if a == c {
        return (signed_exp_checked(dom.ln_pre - b * dom.one_minus_x.ln(), 1.0), 1);
    }
    if b == c {
        return (signed_exp_checked(dom.ln_pre - a * dom.one_minus_x.ln(), 1.0), 1);
    }

    let d = c - a - b;
    let m_round = d.round();
    let dist_to_int = (d - m_round).abs();

    if dist_to_int > 1e-4 {
        let Some((lg_c, sg_c)) = ln_gamma_sign(c) else {
            return (None, 1);
        };
        let mut total_work = 1_usize;
        let term1 = if is_non_positive_integer(c - a) || is_non_positive_integer(c - b) {
            0.0
        } else {
            let (Some((lg_d, sg_d)), Some((lg_ca, sg_ca)), Some((lg_cb, sg_cb))) = (ln_gamma_sign(d), ln_gamma_sign(c - a), ln_gamma_sign(c - b))
            else {
                return (None, total_work);
            };
            let (s1_opt, w1) = hyp2f1_series_counted(a, b, 1.0 - d, dom.one_minus_x, max_work);
            total_work = total_work.saturating_add(w1);
            if total_work > max_work {
                return (None, total_work);
            }
            let Some(s1) = s1_opt else {
                return (None, total_work);
            };
            let ln_pref1 = dom.ln_pre + lg_c + lg_d - lg_ca - lg_cb;
            let Some(v1) = scale_series_ln_pre(s1, ln_pref1, sg_c * sg_d * sg_ca * sg_cb) else {
                return (None, total_work);
            };
            v1
        };

        let term2 = if is_non_positive_integer(a) || is_non_positive_integer(b) {
            0.0
        } else {
            let (Some((lg_md, sg_md)), Some((lg_a, sg_a)), Some((lg_b, sg_b))) = (ln_gamma_sign(-d), ln_gamma_sign(a), ln_gamma_sign(b)) else {
                return (None, total_work);
            };
            let (s2_opt, w2) = hyp2f1_series_counted(c - a, c - b, 1.0 + d, dom.one_minus_x, max_work.saturating_sub(total_work));
            total_work = total_work.saturating_add(w2);
            if total_work > max_work {
                return (None, total_work);
            }
            let Some(s2) = s2_opt else {
                return (None, total_work);
            };
            let ln_pref2 = dom.ln_pre + d * dom.one_minus_x.ln() + lg_c + lg_md - lg_a - lg_b;
            let Some(v2) = scale_series_ln_pre(s2, ln_pref2, sg_c * sg_md * sg_a * sg_b) else {
                return (None, total_work);
            };
            v2
        };

        let ans = term1 + term2;
        let ok = ans.is_finite() && (term1.abs() + term2.abs()) <= 1e4 * ans.abs().max(f64::MIN_POSITIVE);
        return (ok.then_some(ans), total_work.max(1));
    }

    if dist_to_int <= 1e-12 && m_round.abs() <= 2000.0 {
        #[allow(clippy::cast_possible_truncation)]
        let m = m_round as i64;
        return hyp2f1_near_one_int_d_counted(a, b, c, dom, m, max_work);
    }

    hyp2f1_near_one_euler_or_shift_counted(a, b, c, dom, 0, max_work)
}

/// Gauss hypergeometric function `2F1(a, b; c; z)` for `z < 1` via `1/z` transformation
/// (`z <= -2`, DLMF §15.8.2), Pfaff continuation (`z < -0.5`, DLMF §15.8.1), `1 - z` connections
/// (`w > 0.5`, DLMF §15.8.4 / §15.8.10 / Euler integral), and Gauss series (`|z| <= 0.5`, DLMF
/// §15.2.1), with cumulative iteration metering and `1e4` cancellation guards across all branches.
pub(in crate::dsl) fn hyp2f1_counted(a: f64, b: f64, c: f64, z: f64, max_work: usize) -> (Option<f64>, usize) {
    if !a.is_finite() || !b.is_finite() || !c.is_finite() || !z.is_finite() || z >= 1.0 || is_non_positive_integer(c) {
        return (None, 1);
    }
    if z == 0.0 || a == 0.0 || b == 0.0 {
        return (Some(1.0), 1);
    }
    // Evaluate low-degree terminating polynomials on [-0.5, 1) directly so ill-conditioned
    // alternating cancellations (such as `2F1(-20, 1, 1, 0.99)`) are caught honestly.
    if z >= -0.5 && ((is_non_positive_integer(a) && -a <= 4096.0) || (is_non_positive_integer(b) && -b <= 4096.0)) {
        return hyp2f1_series_counted(a, b, c, z, max_work);
    }
    let mut total_work = 0_usize;
    if z <= -2.0 {
        let (inv_opt, w_inv) = hyp2f1_inv_z_counted(a, b, c, z, max_work);
        total_work = total_work.saturating_add(w_inv);
        if total_work > max_work {
            return (None, total_work);
        }
        if let Some(val) = inv_opt {
            return (Some(val), total_work.max(1));
        }
    }
    if z < -0.5 {
        let w = z / (z - 1.0);
        if w.is_finite() && w < 1.0 {
            let one_minus_w = if -z > 1e16 { -1.0 / z } else { 1.0 / (1.0 - z) };
            let ln1mz = (-z).ln_1p();
            let rem1 = max_work.saturating_sub(total_work);
            let (v1_opt, w1) = if w > 0.5 {
                hyp2f1_near_one_counted(a, c - b, c, NearOneDomain { x: w, one_minus_x: one_minus_w, ln_pre: -a * ln1mz }, rem1)
            } else {
                let (s1, ws) = hyp2f1_series_counted(a, c - b, c, w, rem1);
                (s1.and_then(|sv| scale_series_ln_pre(sv, -a * ln1mz, 1.0)), ws)
            };
            total_work = total_work.saturating_add(w1);
            if total_work > max_work {
                return (None, total_work);
            }
            if let Some(res) = v1_opt {
                return (Some(res), total_work.max(1));
            }
            let rem2 = max_work.saturating_sub(total_work);
            let (v2_opt, w2) = if w > 0.5 {
                hyp2f1_near_one_counted(c - a, b, c, NearOneDomain { x: w, one_minus_x: one_minus_w, ln_pre: -b * ln1mz }, rem2)
            } else {
                let (s2, ws) = hyp2f1_series_counted(c - a, b, c, w, rem2);
                (s2.and_then(|sv| scale_series_ln_pre(sv, -b * ln1mz, 1.0)), ws)
            };
            total_work = total_work.saturating_add(w2);
            if total_work > max_work {
                return (None, total_work);
            }
            if let Some(res) = v2_opt {
                return (Some(res), total_work.max(1));
            }
        }
        if z <= -1.0 {
            return (None, total_work.max(1));
        }
    }
    if z > 0.5 {
        if a > 0.0 && b > 0.0 && c > 0.0 && z <= 0.85 {
            let (pos_opt, wp) = hyp2f1_series_counted(a, b, c, z, max_work.saturating_sub(total_work));
            total_work = total_work.saturating_add(wp);
            if total_work > max_work {
                return (None, total_work);
            }
            if let Some(val) = pos_opt {
                return (Some(val), total_work.max(1));
            }
        }
        let (res, wn) =
            hyp2f1_near_one_counted(a, b, c, NearOneDomain { x: z, one_minus_x: 1.0 - z, ln_pre: 0.0 }, max_work.saturating_sub(total_work));
        total_work = total_work.saturating_add(wn);
        return if total_work > max_work { (None, total_work) } else { (res, total_work.max(1)) };
    }
    let (res, w3) = hyp2f1_series_counted(a, b, c, z, max_work.saturating_sub(total_work));
    total_work = total_work.saturating_add(w3);
    if total_work > max_work { (None, total_work) } else { (res, total_work.max(1)) }
}

pub(in crate::dsl) fn hyp2f1_series_counted(a: f64, b: f64, c: f64, z: f64, max_work: usize) -> (Option<f64>, usize) {
    const MAX_ITERS: usize = 50_000;
    let mut term = 1.0_f64;
    let mut sum = NeumaierSum::new();
    sum.add(1.0);
    let mut max_abs = 1.0_f64;
    let mut prev_small = false;
    let az = z.abs();
    let mut work = 0_usize;
    for k in 0..MAX_ITERS {
        work += 1;
        if work > max_work {
            return (None, work);
        }
        let kf = k as f64;
        let denom = c + kf;
        if denom == 0.0 {
            return (None, work);
        }
        let factor = ((a + kf) * (b + kf) / denom) * (z / (kf + 1.0));
        // For c + k > 0, every subsequent |factor(j)| (j >= k) is uniformly bounded by:
        // |z| * min(max(|a+k|/(c+k), 1)*max(|b+k|/(k+1), 1), max(|b+k|/(c+k), 1)*max(|a+k|/(k+1), 1)).
        let future_bound = if denom > 0.0 {
            let a_abs = (a + kf).abs();
            let b_abs = (b + kf).abs();
            let kp1 = kf + 1.0;
            let bound1 = (a_abs / denom).max(1.0) * (b_abs / kp1).max(1.0) * az;
            let bound2 = (b_abs / denom).max(1.0) * (a_abs / kp1).max(1.0) * az;
            bound1.min(bound2)
        } else {
            f64::INFINITY
        };
        term *= factor;
        if !term.is_finite() {
            return (None, work);
        }
        if term == 0.0 {
            let exact_zero = (a + kf) == 0.0 || (b + kf) == 0.0;
            if !exact_zero && !(denom > 0.0 && future_bound < 1.0) {
                return (None, work);
            }
            let total = sum.total();
            let ok = if total == 0.0 { max_abs <= 1e4 } else { max_abs <= 1e4 * total.abs().max(f64::MIN_POSITIVE) };
            return (ok.then_some(total), work);
        }
        max_abs = max_abs.max(term.abs());
        sum.add(term);
        let total = sum.total();
        if !total.is_finite() {
            return (None, work);
        }
        max_abs = max_abs.max(total.abs());
        let is_small = term.abs() <= 1e-14 * total.abs().max(f64::MIN_POSITIVE);
        // When future_bound < 1, the infinite remainder sum_{j>k} |T_j| is rigorously bounded by
        // |T_k| * future_bound / (1 - future_bound), preventing premature termination before any
        // growth peak while allowing convergence even when |factor(k)| approaches |z| from below.
        let past_growth =
            denom > 0.0 && future_bound < 1.0 && term.abs() * future_bound <= 1e-14 * (1.0 - future_bound) * total.abs().max(f64::MIN_POSITIVE);
        if k >= 1 && is_small && prev_small && past_growth {
            let res = if max_abs > 1e4 * total.abs().max(f64::MIN_POSITIVE) { None } else { Some(total) };
            return (res, work);
        }
        prev_small = is_small;
    }
    (None, work.max(1))
}

/// Exact terminating polynomial `U(-m, b, z)` for integer `m >= 0` (DLMF §13.3.7 recurrence).
pub(in crate::dsl) fn confluent_u_neg_int_a_counted(m: usize, b: f64, z: f64, max_work: usize) -> (Option<f64>, usize) {
    if m == 0 {
        return (Some(1.0), 1);
    }
    if m > max_work {
        return (None, max_work.saturating_add(1));
    }
    let mut u_prev = 1.0_f64;
    let mut u_cur = z - b;
    for k in 1..m {
        let kf = k as f64;
        let u_next = (z - b - 2.0 * kf) * u_cur - kf * (b + kf - 1.0) * u_prev;
        if !u_next.is_finite() {
            return (None, k);
        }
        u_prev = u_cur;
        u_cur = u_next;
    }
    (u_cur.is_finite().then_some(u_cur), m)
}

/// Exact integer-`b` logarithmic/digamma series (DLMF §13.2.9 / A&S 13.1.6) for `b = n + 1 >= 1`
/// and moderate `z in (0, 4]`, replacing the unverified `b + 1e-7` perturbation.
pub(in crate::dsl) fn confluent_u_integer_b_series_counted(a: f64, n: usize, z: f64, max_work: usize) -> (Option<f64>, usize) {
    let nf = n as f64;
    if a <= 0.0 && a.fract() == 0.0 {
        return (None, 1);
    }
    let (Ok(ga), Ok(g_an), Ok(psi_a0)) = (gamma(a), gamma(a - nf), digamma(a)) else {
        return (None, 1);
    };
    let mut psi_a = psi_a0;
    let mut psi_1 = -core::f64::consts::EULER_GAMMA;
    let mut psi_np1 = -core::f64::consts::EULER_GAMMA;
    for j in 1..=n {
        psi_np1 += 1.0 / (j as f64);
    }

    let mut fact_n = 1.0_f64;
    for j in 2..=n {
        fact_n *= j as f64;
    }

    // Infinite series: sum_{k>=0} ((a)_k / ((n+1)_k k!)) * (psi(a+k) - psi(1+k) - psi(1+n+k)) z^k
    let ln_z = z.ln();
    let ln_z_abs = ln_z.abs();
    let mut poch_term = 1.0_f64;
    let mut m_sum = NeumaierSum::new();
    let mut psi_sum = NeumaierSum::new();
    m_sum.add(1.0);
    let psi_0 = psi_a - psi_1 - psi_np1;
    psi_sum.add(psi_0);
    let mut max_log_term_abs = psi_0.abs().max(ln_z_abs).max((psi_0 + ln_z).abs());
    let mut work = n.max(1);
    if work > max_work {
        return (None, work);
    }

    let mut converged = false;
    for k in 0..512_usize {
        work += 1;
        if work > max_work {
            return (None, work);
        }
        let kf = k as f64;
        poch_term *= ((a + kf) / (nf + 1.0 + kf)) * (z / (kf + 1.0));
        if !poch_term.is_finite() {
            return (None, work);
        }
        psi_a += 1.0 / (a + kf);
        psi_1 += 1.0 / (kf + 1.0);
        psi_np1 += 1.0 / (nf + 1.0 + kf);
        let d_psi = psi_a - psi_1 - psi_np1;
        let psi_term = poch_term * d_psi;
        if !psi_term.is_finite() {
            return (None, work);
        }
        let ln_z_term = poch_term * ln_z;
        max_log_term_abs = max_log_term_abs.max(psi_term.abs()).max(ln_z_term.abs()).max((psi_term + ln_z_term).abs());
        m_sum.add(poch_term);
        psi_sum.add(psi_term);
        if k >= 1
            && poch_term.abs() <= 1e-15 * m_sum.total().abs().max(f64::MIN_POSITIVE)
            && psi_term.abs() <= 1e-15 * psi_sum.total().abs().max(f64::MIN_POSITIVE)
        {
            converged = true;
            break;
        }
    }
    if !converged {
        return (None, work);
    }

    let sign = if n.is_multiple_of(2) { -1.0 } else { 1.0 };
    let m_tot = m_sum.total();
    let p_tot = psi_sum.total();
    let log_scale_pre = 1.0 / (fact_n * g_an).abs();
    let log_part = (sign / (fact_n * g_an)) * (m_tot * ln_z + p_tot);
    let log_peak = log_scale_pre * max_log_term_abs.max((m_tot * ln_z).abs()).max(p_tot.abs());

    let (finite_part, finite_peak) = if n == 0 {
        (0.0, 0.0)
    } else {
        let fact_nm1 = fact_n / nf;
        let mut f_term = 1.0_f64;
        let mut f_sum = NeumaierSum::new();
        f_sum.add(1.0);
        let mut max_f_abs = 1.0_f64;
        for k in 0..(n - 1) {
            let kf = k as f64;
            f_term *= ((a - nf + kf) / (1.0 - nf + kf)) * (z / (kf + 1.0));
            max_f_abs = max_f_abs.max(f_term.abs());
            f_sum.add(f_term);
        }
        let f_pre = (fact_nm1 / ga) * z.powi(-(n as i32));
        let f_tot = f_sum.total();
        (f_pre * f_tot, f_pre.abs() * max_f_abs.max(f_tot.abs()))
    };

    let ans = log_part + finite_part;
    if !ans.is_finite() || !finite_part.is_finite() || (log_peak + finite_peak) > 1e4 * ans.abs().max(f64::MIN_POSITIVE) {
        return (None, work);
    }
    (Some(ans), work)
}

/// Strictly positive Laplace integral (DLMF §13.4.4) for `a > 0, z > 0, b in R`:
/// `U(a, b, z) = (z^-a / Gamma(a)) * int_0^inf exp(-u) u^(a-1) (1 + u/z)^(b-a-1) du`,
/// evaluated in log-variable `s = ln(u)` centered on the exact log-integrand peak `u^*` using
/// adaptive 15-point Gauss–Kronrod quadrature (`error <= ~1e-12` relative, zero integer-`b` pole),
/// with geometric left-tail expansion and analytic `[0, delta]` tail when clamped to `s_delta`.
pub(in crate::dsl) fn confluent_u_laplace_pos_a_counted(a: f64, b: f64, z: f64, max_work: usize) -> (Option<f64>, usize) {
    if a <= 0.0 || z <= 0.0 {
        return (None, 1);
    }
    if max_work < 30 {
        return (None, max_work.saturating_add(1));
    }
    let Ok(lg_a) = ln_gamma(a) else {
        return (None, 1);
    };
    let p = b - a - 1.0;
    let c = b - 1.0 - z;
    let disc = c * c + 4.0 * a * z;
    let u_star = if c >= 0.0 { 0.5 * (c + disc.sqrt()) } else { (2.0 * a * z) / (-c + disc.sqrt()) };
    if !u_star.is_finite() || u_star <= 0.0 {
        return (None, 1);
    }
    let s_star = u_star.ln();
    let ln_z = z.ln();
    let log_integrand = |s: f64| -> f64 {
        if s > 709.0 {
            return f64::NEG_INFINITY;
        }
        let u = s.exp();
        let log_1p_u_over_z = if s - ln_z > 40.0 { s - ln_z } else { (u / z).ln_1p() };
        -u + a * s + p * log_1p_u_over_z
    };
    let g_max = log_integrand(s_star);
    if !g_max.is_finite() {
        return (None, 1);
    }

    let delta = (1e-15 * z.min(1.0) / p.abs().max(1.0)).max(1e-300);
    let s_delta = delta.ln();
    let mut slo = s_star - (42.0 / a.min(100.0)).max(1.0);
    let mut prev_slo = s_star;
    let mut expanded_below = false;
    if slo > s_delta {
        let mut step = (2.0 / a.min(10.0)).max(0.5);
        for _ in 0..64 {
            if slo <= s_delta {
                slo = s_delta;
                break;
            }
            if log_integrand(slo) - g_max < -42.0 {
                expanded_below = true;
                break;
            }
            prev_slo = slo;
            slo -= step;
            step *= 2.0;
        }
        if expanded_below && prev_slo - slo > 4.0 {
            let mut hi = prev_slo;
            let mut lo = slo;
            for _ in 0..6 {
                let mid = 0.5 * (lo + hi);
                if log_integrand(mid) - g_max < -42.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            slo = lo;
        }
    }
    let (s_min, small_tail) = if slo <= s_delta {
        // Integrate [0, delta] analytically as delta^a / a since exp(-u)(1+u/z)^p = 1 + O(1e-15).
        let log_small = a * s_delta - a.ln() - g_max;
        let tail = if log_small < -745.0 { 0.0 } else { log_small.exp() };
        (s_delta, tail)
    } else {
        (slo, 0.0)
    };

    let s_max = find_laplace_right_cutoff(&log_integrand, s_star, g_max);

    let max_subdivisions = (max_work / 30).clamp_or_lo(1, 256);
    let evals = Cell::new(0_usize);
    let opts = QuadOptions { abs_tol: 1e-14, rel_tol: 1e-12, max_subdivisions };
    let Ok(integral) = integrate_adaptive(
        |s| {
            evals.set(evals.get().saturating_add(1));
            let d = log_integrand(s) - g_max;
            if d < -745.0 { 0.0 } else { d.exp() }
        },
        s_min,
        s_max,
        opts,
    ) else {
        return (None, evals.get().max(1));
    };
    let work = evals.get().max(1);
    if work > max_work {
        return (None, work);
    }
    let total_scaled = integral + small_tail;
    if !total_scaled.is_finite() || total_scaled <= 0.0 {
        return (None, work);
    }
    let ln_u = -a * ln_z - lg_a + g_max + total_scaled.ln();
    let val = if ln_u < -745.133_219_101_941_2 { 0.0 } else { ln_u.exp() };
    (val.is_finite().then_some(val), work)
}

fn find_laplace_right_cutoff<F: Fn(f64) -> f64>(log_integrand: &F, s_star: f64, g_max: f64) -> f64 {
    let mut s_max = (s_star + 1.0).min(709.0);
    let mut prev_s_max = s_star;
    let mut expanded_above = false;
    let mut step_hi = 1.0_f64;
    for _ in 0..64 {
        if log_integrand(s_max) - g_max < -42.0 {
            expanded_above = true;
            break;
        }
        if s_max >= 709.0 {
            break;
        }
        prev_s_max = s_max;
        s_max = (s_max + step_hi).min(709.0);
        step_hi *= 2.0;
    }
    if expanded_above && s_max - prev_s_max > 4.0 {
        let mut lo = prev_s_max;
        let mut hi = s_max;
        for _ in 0..8 {
            let mid = 0.5 * (lo + hi);
            if log_integrand(mid) - g_max < -42.0 {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        s_max = hi;
    }
    s_max
}

/// Evaluate `U(a, b, z)` for `z > 0` via Laplace quadrature (`a > 0`) or stable downward
/// `a`-recurrence (DLMF §13.3.7) from `a + m > 0` when `a < 0`.
pub(in crate::dsl) fn confluent_u_via_laplace_counted(a: f64, b: f64, z: f64, max_work: usize) -> (Option<f64>, usize) {
    if a > 0.0 {
        return confluent_u_laplace_pos_a_counted(a, b, z, max_work);
    }
    let shift = (1.0 - a).ceil();
    if !shift.is_finite() || shift > 200.0 {
        return (None, 1);
    }
    let m = shift as usize;
    let a_hi = a + (m as f64);
    let (u_hi_opt, w1) = confluent_u_laplace_pos_a_counted(a_hi + 1.0, b, z, max_work);
    let mut total_work = w1;
    let Some(mut u_hi) = u_hi_opt else {
        return (None, total_work);
    };
    if total_work > max_work {
        return (None, total_work);
    }
    let (u_cur_opt, w2) = confluent_u_laplace_pos_a_counted(a_hi, b, z, max_work.saturating_sub(total_work));
    total_work = total_work.saturating_add(w2);
    let Some(mut u_cur) = u_cur_opt else {
        return (None, total_work);
    };
    if total_work.saturating_add(m) > max_work {
        return (None, max_work.saturating_add(1));
    }
    for k in (1..=m).rev() {
        total_work += 1;
        let ak = a + (k as f64);
        let u_lo = (z + 2.0 * ak - b) * u_cur - ak * (ak - b + 1.0) * u_hi;
        if !u_lo.is_finite() {
            return (None, total_work);
        }
        u_hi = u_cur;
        u_cur = u_lo;
    }
    (Some(u_cur), total_work)
}

/// Tricomi confluent hypergeometric `U(a, b, z)` for `z > 0` (DLMF §13.2, §13.4, §13.7) with
/// internal iteration and quadrature work metering:
///
/// - Exact terminating polynomials for non-positive integer `a` or non-negative integer `b - a - 1`
///   (including `U(a, a + 1, z) = z^(-a)`, exact for all real `a` and `z > 0`);
/// - DLMF §13.7.3 asymptotic expansion `z^(-a) 2F0(a, a - b + 1; ; -1/z)` for `z >= 25` when optimal
///   truncation achieves `<= 1e-13` relative remainder (avoids `exp(+z)` cancellation in `1F1` difference);
/// - Exact DLMF §13.2.9 (A&S 13.1.6) logarithmic/digamma series at integer `b` for small `z <= 4`
///   (with DLMF §13.2.40 reflection `U(a, 1 - m, z) = z^m U(a + m, 1 + m, z)` for `b <= 0`);
/// - DLMF §13.2.42 (A&S 13.1.3) `1F1` connection formula for non-integer `b` (`dist(b, Z) >= 0.05`,
///   `z <= 4`, cancellation `<= 1e8`);
/// - Strictly positive Laplace integral (DLMF §13.4.4) + adaptive Gauss–Kronrod quadrature (plus
///   stable downward `a`-recurrence DLMF §13.3.7 when `a < 0`) for near-integer `b` and moderate `z`.
///
/// Achieves `<= ~1e-12` relative accuracy across all covered `(a, b, z > 0)` domains.
pub(in crate::dsl) fn confluent_u_counted(a: f64, b_in: f64, z: f64, max_work: usize) -> (Option<f64>, usize) {
    if !a.is_finite() || !b_in.is_finite() || !z.is_finite() || z <= 0.0 {
        return (None, 1);
    }
    if a == 0.0 {
        return (Some(1.0), 1);
    }
    if a < 0.0 && a.fract() == 0.0 && a >= -200.0 {
        return confluent_u_neg_int_a_counted((-a) as usize, b_in, z, max_work);
    }
    let k_poly = b_in - a - 1.0;
    if k_poly >= 0.0 && k_poly.fract() == 0.0 && k_poly <= 200.0 {
        let (poly_opt, work) = confluent_u_neg_int_a_counted(k_poly as usize, 2.0 - b_in, z, max_work);
        let val = poly_opt.and_then(|poly| {
            let v = z.powf(1.0 - b_in) * poly;
            v.is_finite().then_some(v)
        });
        return (val, work);
    }

    let mut total_work = 0_usize;
    if z >= 25.0 {
        let (a_opt, w) = hyp2f0_asymp_counted(a, b_in, -1.0 / z, max_work);
        total_work = total_work.saturating_add(w);
        if total_work > max_work {
            return (None, total_work);
        }
        if let Some(asymp) = a_opt {
            let val = z.powf(-a) * asymp;
            if val.is_finite() {
                return (Some(val), total_work.max(1));
            }
        }
    }

    if z <= 4.0 {
        if b_in.fract() == 0.0 && b_in.abs() <= 100.0 && a.abs() <= 50.0 {
            if b_in <= 0.0 {
                let m = (1.0 - b_in) as usize;
                let (u_opt, w) = confluent_u_integer_b_series_counted(a + m as f64, m, z, max_work.saturating_sub(total_work));
                total_work = total_work.saturating_add(w);
                if total_work > max_work {
                    return (None, total_work);
                }
                if let Some(u_pos) = u_opt {
                    let val = z.powi(m as i32) * u_pos;
                    if val.is_finite() {
                        return (Some(val), total_work.max(1));
                    }
                }
            } else {
                let n = (b_in - 1.0) as usize;
                let (u_opt, w) = confluent_u_integer_b_series_counted(a, n, z, max_work.saturating_sub(total_work));
                total_work = total_work.saturating_add(w);
                if total_work > max_work {
                    return (None, total_work);
                }
                if let Some(val) = u_opt {
                    return (Some(val), total_work.max(1));
                }
            }
        } else if (b_in - b_in.round()).abs() >= 0.05 {
            let (m1_opt, w1) = hyp1f1_counted(a, b_in, z, max_work.saturating_sub(total_work));
            total_work = total_work.saturating_add(w1);
            if total_work > max_work {
                return (None, total_work);
            }
            let (m2_opt, w2) = hyp1f1_counted(1.0 + a - b_in, 2.0 - b_in, z, max_work.saturating_sub(total_work));
            total_work = total_work.saturating_add(w2);
            if total_work > max_work {
                return (None, total_work);
            }
            let pi = core::f64::consts::PI;
            if let (Some(m1), Some(m2), Ok(g1), Ok(g2), Ok(g3), Ok(g4)) =
                (m1_opt, m2_opt, gamma(1.0 + a - b_in), gamma(b_in), gamma(a), gamma(2.0 - b_in))
            {
                let p1 = m1 / (g1 * g2);
                let p2 = z.powf(1.0 - b_in) * m2 / (g3 * g4);
                let diff = p1 - p2;
                let res = (pi / (pi * b_in).sin()) * diff;
                if res.is_finite() && (p1.abs() + p2.abs()) <= 1e8 * diff.abs().max(1e-300) {
                    return (Some(res), total_work.max(1));
                }
            }
        }
    }

    let (res, w_lap) = confluent_u_via_laplace_counted(a, b_in, z, max_work.saturating_sub(total_work));
    total_work = total_work.saturating_add(w_lap);
    if total_work > max_work { (None, total_work) } else { (res, total_work.max(1)) }
}
