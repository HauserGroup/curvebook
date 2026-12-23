//! `2 x 2` effect ratios and score/exact confidence intervals: Baptista–Pike conditional odds-ratio
//! CI, Koopman score relative-risk CI, Newcombe risk-difference CI, Altman Number Needed to Treat
//! (`NNTB`/`NNTH`), and Wilson diagnostic sensitivity/specificity/PPV/NPV intervals.
//!
//! References:
//! - Baptista, J., & Pike, M. C. (1977). Algorithm AS 115: Exact two-sided confidence limits for the
//!   odds ratio in a 2 x 2 table. *Journal of the Royal Statistical Society C*, 26(2), 214-220.
//! - Koopman, P. A. R. (1984). Confidence intervals for the ratio of two binomial proportions.
//!   *Biometrics*, 40(2), 513-517.
//! - Newcombe, R. G. (1998). Interval estimation for the difference between independent proportions:
//!   Comparison of eleven methods. *Statistics in Medicine*, 17(8), 873-890.
//! - Altman, D. G. (1998). Confidence intervals for the number needed to treat. *BMJ*, 317(7168),
//!   1309-1312.
//! - Wilson, E. B. (1927). Probable inference, the law of succession, and statistical inference.
//!   *Journal of the American Statistical Association*, 22(158), 209-212.
//! - Clopper, C. J., & Pearson, E. S. (1934). The use of confidence or fiducial limits illustrated
//!   in the case of the binomial. *Biometrika*, 26(4), 404-413.

use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::norm_two_sided_isf;
use curvebook_math::roots::{RootOptions, brent_root};
use curvebook_math::special::{digamma, ln_factorial, ln_gamma};
use curvebook_math::sum::NeumaierSum;

use super::binomial::{clopper_pearson_ci, wilson_score_ci};
use super::types::{NntKind, TwoByTwoRatiosResult};
use curvebook_stats_core::error::StatsError;

const NONCENTRAL_HYPERGEOM_MAX_TOTAL: u64 = 5_000_000;
const NONCENTRAL_HYPERGEOM_MAX_SPAN: u64 = 100_000;
const NONCENTRAL_HYPERGEOM_CUTOFF_LOG: f64 = -65.0;
const NONCENTRAL_HYPERGEOM_EXACT_WINDOW_MAX: u64 = 4_096;
const NONCENTRAL_HYPERGEOM_STIRLING_MIN: f64 = 20.0;
const NONCENTRAL_HYPERGEOM_EM_MIN_CELL: u64 = 100;

const GL8_NODES: [f64; 8] = [
    -0.960_289_856_497_536_3,
    -0.796_666_477_413_626_7,
    -0.525_532_409_916_329,
    -0.183_434_642_495_649_8,
    0.183_434_642_495_649_8,
    0.525_532_409_916_329,
    0.796_666_477_413_626_7,
    0.960_289_856_497_536_3,
];
const GL8_WEIGHTS: [f64; 8] = [
    0.101_228_536_290_376_3,
    0.222_381_034_453_374_5,
    0.313_706_645_877_887_3,
    0.362_683_783_378_362,
    0.362_683_783_378_362,
    0.313_706_645_877_887_3,
    0.222_381_034_453_374_5,
    0.101_228_536_290_376_3,
];

#[derive(Clone, Copy)]
struct HypergeomMargins {
    r1: u64,
    r2: u64,
    c1: u64,
}

#[derive(Clone, Copy)]
struct NoncentralHypergeomCtx {
    a_obs: u64,
    margins: HypergeomMargins,
    lo: u64,
    hi: u64,
    span: u64,
    windowed: bool,
}

/// Noncentral hypergeometric exact two-sided *p*-value as a function of odds ratio `or_val`.
#[cfg(test)]
fn noncentral_hypergeom_p(a_obs: u64, r1: u64, r2: u64, c1: u64, or_val: f64) -> Result<f64, StatsError> {
    let total = r1.checked_add(r2).ok_or(StatsError::InvalidParameter { name: "noncentral_hypergeom_total", value: f64::INFINITY })?;
    if total > NONCENTRAL_HYPERGEOM_MAX_TOTAL {
        return Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_max_total", value: total as f64 });
    }
    if c1 > total {
        return Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_col1", value: c1 as f64 });
    }
    let lo = c1.saturating_sub(r2);
    let hi = r1.min(c1);
    if lo > hi || a_obs < lo || a_obs > hi {
        return Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_cell", value: a_obs as f64 });
    }
    if !or_val.is_finite() || or_val < 0.0 {
        return Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_or", value: or_val });
    }
    let span = hi - lo + 1;
    if span > NONCENTRAL_HYPERGEOM_MAX_SPAN {
        return Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_max_span", value: span as f64 });
    }
    let span_usize = usize::try_from(span).map_err(|_| StatsError::InvalidParameter { name: "noncentral_hypergeom_max_span", value: span as f64 })?;
    if or_val == 0.0 {
        return Ok(if a_obs == lo { 1.0 } else { 0.0 });
    }
    let ctx = NoncentralHypergeomCtx { a_obs, margins: HypergeomMargins { r1, r2, c1 }, lo, hi, span, windowed: false };
    let (p_sum, _) = noncentral_hypergeom_p_and_mean_log_or(ctx, span_usize, or_val.ln())?;
    Ok(p_sum)
}

fn noncentral_hypergeom_p_and_mean_log_or(ctx: NoncentralHypergeomCtx, span_usize: usize, log_or: f64) -> Result<(f64, f64), StatsError> {
    let NoncentralHypergeomCtx { a_obs, margins: HypergeomMargins { r1, r2, c1 }, lo, hi, .. } = ctx;
    if !log_or.is_finite() {
        return Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_or", value: log_or });
    }
    let mut log_weights = Vec::with_capacity(span_usize);
    let mut max_lw = f64::NEG_INFINITY;
    let mut max_abs_lw = 0.0_f64;
    let mut obs_lw = f64::NEG_INFINITY;
    for x in lo..=hi {
        let bx = r1 - x;
        let cx = c1 - x;
        let dx = r2 - cx;
        let lw = (x as f64) * log_or - (ln_factorial(x) + ln_factorial(bx) + ln_factorial(cx) + ln_factorial(dx));
        max_lw = max_lw.max(lw);
        max_abs_lw = max_abs_lw.max(lw.abs());
        if x == a_obs {
            obs_lw = lw;
        }
        log_weights.push((x, lw));
    }
    let log_rel_tol = (1.0e-12_f64).max(16.0 * max_abs_lw * f64::EPSILON);
    let thresh = obs_lw + log_rel_tol;
    let mut norm = NeumaierSum::new();
    let mut mean_num = NeumaierSum::new();
    let mut tail_sum = NeumaierSum::new();
    for (x, lw) in log_weights {
        let w = (lw - max_lw).exp();
        norm.add(w);
        mean_num.add((x as f64) * w);
        if lw <= thresh {
            tail_sum.add(w);
        }
    }
    let norm_total = norm.total();
    if !norm_total.is_finite() || norm_total <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_norm", value: norm_total });
    }
    Ok(((tail_sum.total() / norm_total).clamp_or_lo(0.0, 1.0), mean_num.total() / norm_total))
}

#[inline]
fn ln1p_minus_x(r: f64) -> f64 {
    if r.abs() < 1e-2 {
        let mut term = -r * r;
        let mut acc = 0.0_f64;
        for k in 2..=16 {
            acc += term / f64::from(k);
            term *= -r;
            if term.abs() <= 1e-18 * acc.abs() {
                break;
            }
        }
        acc
    } else {
        r.ln_1p() - r
    }
}

#[inline]
fn stirling_rem_diff(z: f64, t: f64) -> f64 {
    let zp = z + t;
    let inv_z = 1.0 / z;
    let inv_zp = 1.0 / zp;
    let d1 = -t / (12.0 * z * zp);
    let d3 = t * (inv_zp * inv_zp + inv_zp * inv_z + inv_z * inv_z) / (360.0 * z * zp);
    let d5 = (inv_zp.powi(5) - inv_z.powi(5)) / 1260.0;
    d1 + d3 + d5
}

/// Cancellation-free `ln Gamma(z + 1 + t) - ln Gamma(z + 1) - t * ln(z + 1)`.
fn ln_factorial_centered_diff(z: f64, t: f64) -> Result<f64, StatsError> {
    let z1 = z + 1.0;
    if z >= NONCENTRAL_HYPERGEOM_STIRLING_MIN && z + t >= NONCENTRAL_HYPERGEOM_STIRLING_MIN {
        return Ok((z1 + t - 0.5) * ln1p_minus_x(t / z1) + t * (t - 0.5) / z1 + stirling_rem_diff(z1, t));
    }
    Ok((ln_gamma(z1 + t)? - ln_gamma(z1)?) - t * z1.ln())
}

#[inline]
fn noncentral_hypergeom_log_step(x: u64, margins: HypergeomMargins, log_or: f64) -> f64 {
    let HypergeomMargins { r1, r2, c1 } = margins;
    let num = ((r1 - x) as f64).ln() + ((c1 - x) as f64).ln();
    let den = ((x + 1) as f64).ln() + ((r2 - (c1 - x) + 1) as f64).ln();
    log_or + num - den
}

fn find_noncentral_hypergeom_mode(margins: HypergeomMargins, lo: u64, hi: u64, log_or: f64) -> u64 {
    if lo >= hi {
        return lo;
    }
    if noncentral_hypergeom_log_step(lo, margins, log_or) <= 0.0 {
        return lo;
    }
    if noncentral_hypergeom_log_step(hi - 1, margins, log_or) >= 0.0 {
        return hi;
    }
    let mut l = lo;
    let mut r = hi - 1;
    while l < r {
        let mid = l + (r - l) / 2;
        if noncentral_hypergeom_log_step(mid, margins, log_or) >= 0.0 {
            l = mid + 1;
        } else {
            r = mid;
        }
    }
    l
}

fn noncentral_hypergeom_lw_diff(xm: u64, delta: f64, margins: HypergeomMargins, log_or: f64) -> Result<f64, StatsError> {
    if delta == 0.0 {
        return Ok(0.0);
    }
    let HypergeomMargins { r1, r2, c1 } = margins;
    let bm = (r1 - xm) as f64;
    let cm = (c1 - xm) as f64;
    let dm = (r2 - (c1 - xm)) as f64;
    let xmf = xm as f64;
    let s0 = log_or + ((bm + 1.0) / (xmf + 1.0)).ln() + ((cm + 1.0) / (dm + 1.0)).ln();
    let c_diff = ln_factorial_centered_diff(xmf, delta)?
        + ln_factorial_centered_diff(bm, -delta)?
        + ln_factorial_centered_diff(cm, -delta)?
        + ln_factorial_centered_diff(dm, delta)?;
    Ok(delta * s0 - c_diff)
}

#[inline]
fn noncentral_hypergeom_delta_u64(x: u64, xm: u64) -> f64 {
    if x >= xm { (x - xm) as f64 } else { -((xm - x) as f64) }
}

#[inline]
fn noncentral_hypergeom_min_cell(x: u64, margins: HypergeomMargins) -> u64 {
    let HypergeomMargins { r1, r2, c1 } = margins;
    x.min(r1 - x).min(c1 - x).min(r2 - (c1 - x))
}

fn noncentral_hypergeom_lprime(x: f64, margins: HypergeomMargins, log_or: f64) -> Result<f64, StatsError> {
    let HypergeomMargins { r1, r2, c1 } = margins;
    Ok(log_or - digamma(x + 1.0)? + digamma((r1 as f64) - x + 1.0)? + digamma((c1 as f64) - x + 1.0)? - digamma((r2 as f64) - (c1 as f64) + x + 1.0)?)
}

fn sum_noncentral_hypergeom_range(
    a_start: u64,
    b_end: u64,
    xm: u64,
    margins: HypergeomMargins,
    log_or: f64,
    need_mean: bool,
) -> Result<(f64, f64), StatsError> {
    if a_start > b_end {
        return Ok((0.0, 0.0));
    }
    if b_end - a_start <= NONCENTRAL_HYPERGEOM_EXACT_WINDOW_MAX {
        let mut s0 = 0.0_f64;
        let mut s1 = 0.0_f64;
        for x in a_start..=b_end {
            let dx = noncentral_hypergeom_delta_u64(x, xm);
            let w = noncentral_hypergeom_lw_diff(xm, dx, margins, log_or)?.exp();
            s0 += w;
            if need_mean {
                s1 += dx * w;
            }
        }
        return Ok((s0, s1));
    }
    if noncentral_hypergeom_min_cell(a_start, margins) < NONCENTRAL_HYPERGEOM_EM_MIN_CELL {
        let split = a_start + NONCENTRAL_HYPERGEOM_EM_MIN_CELL + 28;
        let (s0a, s1a) = sum_noncentral_hypergeom_range(a_start, split, xm, margins, log_or, need_mean)?;
        let (s0b, s1b) = sum_noncentral_hypergeom_range(split + 1, b_end, xm, margins, log_or, need_mean)?;
        return Ok((s0a + s0b, s1a + s1b));
    }
    if noncentral_hypergeom_min_cell(b_end, margins) < NONCENTRAL_HYPERGEOM_EM_MIN_CELL {
        let split = b_end - NONCENTRAL_HYPERGEOM_EM_MIN_CELL - 28;
        let (s0a, s1a) = sum_noncentral_hypergeom_range(a_start, split - 1, xm, margins, log_or, need_mean)?;
        let (s0b, s1b) = sum_noncentral_hypergeom_range(split, b_end, xm, margins, log_or, need_mean)?;
        return Ok((s0a + s0b, s1a + s1b));
    }
    if a_start < xm && xm < b_end {
        let (s0a, s1a) = sum_noncentral_hypergeom_range(a_start, xm, xm, margins, log_or, need_mean)?;
        let (s0b, s1b) = sum_noncentral_hypergeom_range(xm + 1, b_end, xm, margins, log_or, need_mean)?;
        return Ok((s0a + s0b, s1a + s1b));
    }

    // Smooth unimodal window with interior margins >= 100: composite 32-panel 8-point Gauss-Legendre + Euler-Maclaurin.
    let panels = 32_usize;
    let af = a_start as f64;
    let bf = b_end as f64;
    let xmf = xm as f64;
    let step = (bf - af) / (panels as f64);
    let mut t0 = 0.0_f64;
    let mut t1 = 0.0_f64;
    for k in 0..panels {
        let x0 = af + (k as f64) * step;
        let x1 = if k + 1 < panels { af + ((k + 1) as f64) * step } else { bf };
        let mid = 0.5 * (x0 + x1);
        let half = 0.5 * (x1 - x0);
        for (&nd, &wt) in GL8_NODES.iter().zip(GL8_WEIGHTS.iter()) {
            let xv = mid + half * nd;
            let dx = xv - xmf;
            let fv = noncentral_hypergeom_lw_diff(xm, dx, margins, log_or)?.exp();
            t0 += half * wt * fv;
            if need_mean {
                t1 += half * wt * dx * fv;
            }
        }
    }
    let dxa = noncentral_hypergeom_delta_u64(a_start, xm);
    let dxb = noncentral_hypergeom_delta_u64(b_end, xm);
    let fa = noncentral_hypergeom_lw_diff(xm, dxa, margins, log_or)?.exp();
    let fb = noncentral_hypergeom_lw_diff(xm, dxb, margins, log_or)?.exp();
    let lpa = noncentral_hypergeom_lprime(af, margins, log_or)?;
    let lpb = noncentral_hypergeom_lprime(bf, margins, log_or)?;
    let s0 = t0 + 0.5 * (fa + fb) + (fb * lpb - fa * lpa) / 12.0;
    if !need_mean {
        return Ok((s0, 0.0));
    }
    let ga = dxa * fa;
    let gb = dxb * fb;
    let gpa = fa + dxa * fa * lpa;
    let gpb = fb + dxb * fb * lpb;
    let s1 = t1 + 0.5 * (ga + gb) + (gpb - gpa) / 12.0;
    Ok((s0, s1))
}

fn noncentral_hypergeom_p_and_mean_windowed(ctx: NoncentralHypergeomCtx, log_or: f64, need_mean: bool) -> Result<(f64, f64), StatsError> {
    let NoncentralHypergeomCtx { a_obs, margins, lo, hi, .. } = ctx;
    if !log_or.is_finite() {
        return Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_or", value: log_or });
    }
    let xm = find_noncentral_hypergeom_mode(margins, lo, hi, log_or);
    let w_lo = if noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(lo, xm), margins, log_or)? >= NONCENTRAL_HYPERGEOM_CUTOFF_LOG {
        lo
    } else {
        let mut l = lo;
        let mut r = xm;
        while l < r {
            let mid = l + (r - l) / 2;
            if noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(mid, xm), margins, log_or)? >= NONCENTRAL_HYPERGEOM_CUTOFF_LOG {
                r = mid;
            } else {
                l = mid + 1;
            }
        }
        l
    };
    let w_hi = if noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(hi, xm), margins, log_or)? >= NONCENTRAL_HYPERGEOM_CUTOFF_LOG {
        hi
    } else {
        let mut l = xm;
        let mut r = hi;
        while l < r {
            let mid = l + (r - l).div_ceil(2);
            if noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(mid, xm), margins, log_or)? >= NONCENTRAL_HYPERGEOM_CUTOFF_LOG {
                l = mid;
            } else {
                r = mid - 1;
            }
        }
        l
    };

    let (norm, mean_num) = sum_noncentral_hypergeom_range(w_lo, w_hi, xm, margins, log_or, need_mean)?;
    if !norm.is_finite() || norm <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "noncentral_hypergeom_norm", value: norm });
    }
    let mean_val = (xm as f64) + mean_num / norm;
    let la = noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(a_obs, xm), margins, log_or)?;
    if la >= -1e-12 {
        return Ok((1.0, mean_val));
    }
    if la < NONCENTRAL_HYPERGEOM_CUTOFF_LOG {
        return Ok((0.0, mean_val));
    }
    let thresh = la + 1e-12;
    if w_hi - w_lo <= NONCENTRAL_HYPERGEOM_EXACT_WINDOW_MAX {
        let mut tail = 0.0_f64;
        for x in w_lo..=w_hi {
            let lwv = noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(x, xm), margins, log_or)?;
            if lwv <= thresh {
                tail += lwv.exp();
            }
        }
        return Ok(((tail / norm).clamp_or_lo(0.0, 1.0), mean_val));
    }

    let (t_left, t_right) = if a_obs < xm {
        let mut l = a_obs;
        let mut r = xm;
        while l < r {
            let mid = l + (r - l).div_ceil(2);
            if noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(mid, xm), margins, log_or)? <= thresh {
                l = mid;
            } else {
                r = mid - 1;
            }
        }
        let x_left = l;
        let (tl, _) = sum_noncentral_hypergeom_range(w_lo, x_left, xm, margins, log_or, false)?;
        let tr = if noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(w_hi, xm), margins, log_or)? > thresh {
            0.0
        } else {
            let mut rl = xm;
            let mut rr = w_hi;
            while rl < rr {
                let mid = rl + (rr - rl) / 2;
                if noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(mid, xm), margins, log_or)? <= thresh {
                    rr = mid;
                } else {
                    rl = mid + 1;
                }
            }
            sum_noncentral_hypergeom_range(rl, w_hi, xm, margins, log_or, false)?.0
        };
        (tl, tr)
    } else {
        let mut rl = xm;
        let mut rr = a_obs;
        while rl < rr {
            let mid = rl + (rr - rl) / 2;
            if noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(mid, xm), margins, log_or)? <= thresh {
                rr = mid;
            } else {
                rl = mid + 1;
            }
        }
        let x_right = rl;
        let (tr, _) = sum_noncentral_hypergeom_range(x_right, w_hi, xm, margins, log_or, false)?;
        let tl = if noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(w_lo, xm), margins, log_or)? > thresh {
            0.0
        } else {
            let mut ll = w_lo;
            let mut lr = xm;
            while ll < lr {
                let mid = ll + (lr - ll).div_ceil(2);
                if noncentral_hypergeom_lw_diff(xm, noncentral_hypergeom_delta_u64(mid, xm), margins, log_or)? <= thresh {
                    ll = mid;
                } else {
                    lr = mid - 1;
                }
            }
            sum_noncentral_hypergeom_range(w_lo, ll, xm, margins, log_or, false)?.0
        };
        (tl, tr)
    };
    Ok((((t_left + t_right) / norm).clamp_or_lo(0.0, 1.0), mean_val))
}

fn eval_noncentral_hypergeom(ctx: NoncentralHypergeomCtx, log_or: f64, need_mean: bool) -> Result<(f64, f64), StatsError> {
    if ctx.windowed {
        noncentral_hypergeom_p_and_mean_windowed(ctx, log_or, need_mean)
    } else {
        let span_usize =
            usize::try_from(ctx.span).map_err(|_| StatsError::InvalidParameter { name: "noncentral_hypergeom_max_span", value: ctx.span as f64 })?;
        noncentral_hypergeom_p_and_mean_log_or(ctx, span_usize, log_or)
    }
}

fn baptista_pike_anchor_log_or(ctx: NoncentralHypergeomCtx, alpha: f64, or_pt: f64) -> Option<f64> {
    if or_pt.is_finite() && or_pt > 0.0 {
        let u_try = or_pt.ln();
        if let Ok((p, _)) = eval_noncentral_hypergeom(ctx, u_try, false)
            && p >= alpha
        {
            return Some(u_try);
        }
    }
    // Locate the conditional MLE log-OR where E[X | e^u] == a_obs; by discrete log-concavity,
    // an integer mean equals the mode so p(u_mle) == 1.0 >= alpha.
    let target = ctx.a_obs as f64;
    let mut u_lo = -40.0_f64;
    let mut u_hi = 40.0_f64;
    while u_lo > -640.0 {
        let (_, m) = eval_noncentral_hypergeom(ctx, u_lo, true).ok()?;
        if m <= target {
            break;
        }
        u_lo *= 2.0;
    }
    while u_hi < 640.0 {
        let (_, m) = eval_noncentral_hypergeom(ctx, u_hi, true).ok()?;
        if m >= target {
            break;
        }
        u_hi *= 2.0;
    }
    let mut best_u = 0.5 * (u_lo + u_hi);
    for _ in 0..64 {
        let mid = 0.5 * (u_lo + u_hi);
        best_u = mid;
        let (p, m) = eval_noncentral_hypergeom(ctx, mid, true).ok()?;
        if (m - target).abs() <= 1e-12 && p >= alpha {
            return Some(mid);
        }
        if m < target {
            u_lo = mid;
        } else {
            u_hi = mid;
        }
    }
    let (p_best, _) = eval_noncentral_hypergeom(ctx, best_u, false).ok()?;
    (p_best >= alpha).then_some(best_u)
}

fn noncentral_hypergeom_jump_u(ctx: NoncentralHypergeomCtx, x: u64) -> Option<f64> {
    if x == ctx.a_obs {
        return None;
    }
    let delta = noncentral_hypergeom_delta_u64(x, ctx.a_obs);
    let lw_diff = noncentral_hypergeom_lw_diff(ctx.a_obs, delta, ctx.margins, 0.0).ok()?;
    let denom = (x as f64) - (ctx.a_obs as f64);
    let u = -lw_diff / denom;
    u.is_finite().then_some(u)
}

/// Binary-search the first `x in [lo, hi)` where `noncentral_hypergeom_jump_u(ctx, x)` fails `pred`.
fn baptista_pike_jump_partition(ctx: NoncentralHypergeomCtx, lo: u64, hi: u64, pred: impl Fn(f64) -> bool) -> u64 {
    let mut l = lo;
    let mut r = hi;
    while l < r {
        let mid = l + (r - l) / 2;
        if noncentral_hypergeom_jump_u(ctx, mid).is_some_and(&pred) {
            l = mid + 1;
        } else {
            r = mid;
        }
    }
    l
}

/// Count how many opposite-tail outcomes can still be included in the two-sided Fisher-exact sum
/// at any `u'` at or beyond `u` (`u' <= u` on the lower branch, `u' >= u` on the upper branch).
fn baptista_pike_opposite_tail_count(ctx: NoncentralHypergeomCtx, u: f64, lower_branch: bool) -> u64 {
    if lower_branch {
        if ctx.a_obs <= ctx.lo {
            return 0;
        }
        baptista_pike_jump_partition(ctx, ctx.lo, ctx.a_obs, |uj| uj <= u).saturating_sub(ctx.lo)
    } else {
        if ctx.a_obs >= ctx.hi {
            return 0;
        }
        let split = baptista_pike_jump_partition(ctx, ctx.a_obs + 1, ctx.hi + 1, |uj| uj < u);
        (ctx.hi + 1).saturating_sub(split)
    }
}

/// Refine a continuous root of `p(u) - alpha = 0` inside a jump-free bracket `(u_lo, u_hi)`.
fn baptista_pike_brent_refine(ctx: NoncentralHypergeomCtx, alpha: f64, sigma_u: f64, u_lo: f64, u_hi: f64) -> Option<f64> {
    let abs_tol = (1e-11 * sigma_u.min(1.0)).max(1e-15);
    brent_root(
        |u| match eval_noncentral_hypergeom(ctx, u, false) {
            Ok((p, _)) => p - alpha,
            Err(_) => f64::NAN,
        },
        u_lo,
        u_hi,
        RootOptions { rel_tol: 1e-10, abs_tol, max_iters: 100 },
    )
    .ok()
}

fn baptista_pike_find_outer_barrier(ctx: NoncentralHypergeomCtx, alpha: f64, u_center: f64, sigma_u: f64, lower_branch: bool) -> Option<f64> {
    let mut step = (4.0 * sigma_u).clamp_or_lo(1e-7, 1.0);
    let mut u_prev = u_center;
    for _ in 0..48 {
        let u_out = if lower_branch { (u_center - step).max(-700.0) } else { (u_center + step).min(700.0) };
        if u_out == u_prev {
            break;
        }
        let (p_out, mean_out) = eval_noncentral_hypergeom(ctx, u_out, true).ok()?;
        let on_outer_side = if lower_branch { mean_out < ctx.a_obs as f64 } else { mean_out > ctx.a_obs as f64 };
        let opp_cnt = baptista_pike_opposite_tail_count(ctx, u_out, lower_branch);
        if on_outer_side && p_out < alpha && ((opp_cnt as f64) + 1.0) * p_out < alpha {
            return Some(u_out);
        }
        u_prev = u_out;
        if u_out.abs() >= 700.0 {
            return (p_out < alpha).then_some(u_out);
        }
        step *= 2.0;
    }
    None
}

fn baptista_pike_tighten_jump_window(
    ctx: NoncentralHypergeomCtx,
    alpha: f64,
    u_far: f64,
    x_lo: u64,
    x_hi: u64,
    lower_branch: bool,
) -> Option<(u64, u64, f64)> {
    let mut barrier_u = u_far;
    let (mut bl, mut br) = (x_lo, x_hi);
    while bl < br {
        let mid = bl + (br - bl) / 2;
        let Some(uj) = noncentral_hypergeom_jump_u(ctx, mid) else {
            break;
        };
        let (p_m, mean_m) = eval_noncentral_hypergeom(ctx, uj, true).ok()?;
        let rejected_beyond = if lower_branch {
            let opp = mid.saturating_sub(ctx.lo) + 1;
            mean_m < ctx.a_obs as f64 && ((opp as f64) + 1.0) * p_m < alpha
        } else {
            let opp = ctx.hi.saturating_sub(mid) + 1;
            mean_m > ctx.a_obs as f64 && ((opp as f64) + 1.0) * p_m < alpha
        };
        if rejected_beyond {
            barrier_u = uj;
            if lower_branch {
                bl = mid + 1;
            } else {
                br = mid;
            }
        } else if lower_branch {
            br = mid;
        } else {
            bl = mid + 1;
        }
    }
    if lower_branch { Some((bl, x_hi, barrier_u)) } else { Some((x_lo, br, barrier_u)) }
}

fn baptista_pike_scan_jump_segments(
    ctx: NoncentralHypergeomCtx,
    alpha: f64,
    sigma_u: f64,
    u_bounds: (f64, f64),
    x_bounds: (u64, u64),
    lower_branch: bool,
) -> Option<f64> {
    let (u_center, barrier_u) = u_bounds;
    let (x_lo, x_hi) = x_bounds;
    let n_jumps = x_hi.saturating_sub(x_lo);
    let mut seg_outer = barrier_u;
    for step_idx in 0..=n_jumps {
        let seg_inner = if step_idx < n_jumps {
            let x_cur = if lower_branch { x_lo + step_idx } else { x_hi - 1 - step_idx };
            noncentral_hypergeom_jump_u(ctx, x_cur)?
        } else {
            u_center
        };
        let (seg_left, seg_right) = if lower_branch { (seg_outer, seg_inner) } else { (seg_inner, seg_outer) };
        let gap = seg_right - seg_left;
        if gap > 0.0 {
            let eps_l = (1e-9 * (1.0 + seg_left.abs())).min(0.25 * gap);
            let eps_r = (1e-9 * (1.0 + seg_right.abs())).min(0.25 * gap);
            let u_l = if (!lower_branch && step_idx == n_jumps) || (lower_branch && step_idx == 0) { seg_left } else { seg_left + eps_l };
            let u_r = if (lower_branch && step_idx == n_jumps) || (!lower_branch && step_idx == 0) { seg_right } else { seg_right - eps_r };
            let (u_near_outer, u_near_inner) = if lower_branch { (u_l, u_r) } else { (u_r, u_l) };
            if step_idx > 0 {
                let (p_outer, _) = eval_noncentral_hypergeom(ctx, u_near_outer, false).ok()?;
                if p_outer >= alpha {
                    return Some(seg_outer);
                }
            }
            let (p_inner, _) = eval_noncentral_hypergeom(ctx, u_near_inner, false).ok()?;
            if p_inner >= alpha {
                return baptista_pike_brent_refine(ctx, alpha, sigma_u, u_l, u_r);
            }
        }
        seg_outer = seg_inner;
    }
    None
}

/// Solve the outermost accepted log-OR on one branch (`lower_branch` => `inf { u <= u_center : p(u) >= alpha }`,
/// `!lower_branch` => `sup { u >= u_center : p(u) >= alpha }`) for the Baptista–Pike (1977) exact
/// conditional odds-ratio confidence interval.
///
/// Because Fisher's two-sided probability-ordering *P* value `p(u)` is piecewise smooth with
/// discontinuities only at `u_jump(x) = -(lw(x) - lw(a_obs)) / (x - a_obs)` and has no interior
/// local maxima between consecutive jump points (by log-concavity of `P(k < X < a_obs | u)`),
/// scanning jump intervals from the guaranteed outer rejection barrier inward finds the exact
/// outermost accepted root or jump discontinuity without stopping at an inner root.
fn baptista_pike_solve_side(ctx: NoncentralHypergeomCtx, alpha: f64, u_center: f64, lower_branch: bool) -> Option<f64> {
    let a_obs = ctx.a_obs;
    let b_obs = ctx.margins.r1 - a_obs;
    let c_obs = ctx.margins.c1 - a_obs;
    let d_obs = ctx.margins.r2 - c_obs;
    let sigma_u = (1.0 / (a_obs.max(1) as f64) + 1.0 / (b_obs.max(1) as f64) + 1.0 / (c_obs.max(1) as f64) + 1.0 / (d_obs.max(1) as f64)).sqrt();
    let u_far = baptista_pike_find_outer_barrier(ctx, alpha, u_center, sigma_u, lower_branch)?;

    const MAX_EXACT_JUMP_SCAN: u64 = 4_096;
    let (mut x_lo, mut x_hi) = if lower_branch {
        (
            baptista_pike_jump_partition(ctx, ctx.lo, ctx.a_obs, |uj| uj <= u_far),
            baptista_pike_jump_partition(ctx, ctx.lo, ctx.a_obs, |uj| uj < u_center),
        )
    } else {
        (
            baptista_pike_jump_partition(ctx, ctx.a_obs + 1, ctx.hi + 1, |uj| uj <= u_center),
            baptista_pike_jump_partition(ctx, ctx.a_obs + 1, ctx.hi + 1, |uj| uj < u_far),
        )
    };
    let mut barrier_u = u_far;
    if x_hi.saturating_sub(x_lo) > MAX_EXACT_JUMP_SCAN {
        (x_lo, x_hi, barrier_u) = baptista_pike_tighten_jump_window(ctx, alpha, u_far, x_lo, x_hi, lower_branch)?;
    }

    let u_root = if x_hi.saturating_sub(x_lo) > MAX_EXACT_JUMP_SCAN {
        let (u_l, u_r) = if lower_branch { (barrier_u, u_center) } else { (u_center, barrier_u) };
        baptista_pike_brent_refine(ctx, alpha, sigma_u, u_l, u_r)?
    } else {
        baptista_pike_scan_jump_segments(ctx, alpha, sigma_u, (u_center, barrier_u), (x_lo, x_hi), lower_branch)?
    };

    let val = u_root.exp();
    (val.is_finite() && val >= 0.0).then_some(val)
}

/// Baptista–Pike (1977) exact conditional odds-ratio confidence interval for `2 x 2` table `[[a, b], [c, d]]`.
///
/// Uses full log-space summation for `total <= 5_000_000` and `span <= 100_000`, and automatically
/// switches to mode-windowed log-space summation (with cancellation-free Stirling differences and
/// composite Gauss–Legendre / Euler–Maclaurin summation on wide smooth windows) for larger tables.
pub fn baptista_pike_or_ci(a: u64, b: u64, c: u64, d: u64, confidence: ConfidenceLevel) -> Option<(f64, f64)> {
    let r1 = a.checked_add(b)?;
    let r2 = c.checked_add(d)?;
    let c1 = a.checked_add(c)?;
    let total = r1.checked_add(r2)?;
    let lo_x = c1.saturating_sub(r2);
    let hi_x = r1.min(c1);
    let span = hi_x.checked_sub(lo_x).and_then(|v| v.checked_add(1))?;
    if r1 == 0 || r2 == 0 || lo_x >= hi_x {
        return None;
    }
    let windowed = total > NONCENTRAL_HYPERGEOM_MAX_TOTAL || span > NONCENTRAL_HYPERGEOM_MAX_SPAN;
    let alpha = confidence.alpha();
    // Point OR estimate with Haldane correction only as an initial hint for locating an interior point.
    let or_pt = if b == 0 || c == 0 {
        ((a as f64 + 0.5) * (d as f64 + 0.5)) / ((b as f64 + 0.5) * (c as f64 + 0.5))
    } else if a == 0 || d == 0 {
        0.5 / (((b as f64) * (c as f64)).max(1.0))
    } else {
        ((a as f64) * (d as f64)) / ((b as f64) * (c as f64))
    };

    let ctx = NoncentralHypergeomCtx { a_obs: a, margins: HypergeomMargins { r1, r2, c1 }, lo: lo_x, hi: hi_x, span, windowed };
    let u_center = baptista_pike_anchor_log_or(ctx, alpha, or_pt)?;
    let lo_bound = if a <= lo_x { 0.0 } else { baptista_pike_solve_side(ctx, alpha, u_center, true)? };
    let hi_bound = if a >= hi_x { f64::INFINITY } else { baptista_pike_solve_side(ctx, alpha, u_center, false)? };
    if lo_bound > hi_bound {
        return None;
    }

    Some((lo_bound, hi_bound))
}

/// Koopman (1984) asymptotic score confidence interval for relative risk `RR = (a/n1) / (c/n2)`.
pub fn koopman_rr_ci(a: u64, b: u64, c: u64, d: u64, confidence: ConfidenceLevel) -> Option<(f64, f64)> {
    let n1 = (u128::from(a) + u128::from(b)) as f64;
    let n2 = (u128::from(c) + u128::from(d)) as f64;
    if n1 <= 0.0 || n2 <= 0.0 || (a == 0 && c == 0) {
        return None;
    }
    let z2 = norm_two_sided_isf(confidence.alpha()).ok()?.powi(2);
    let score = |phi: f64| koopman_chi2_score(a, b, c, d, z2, phi);

    let rr_pt = if c == 0 { f64::INFINITY } else { ((a as f64) / n1) / ((c as f64) / n2) };

    let lo = if a == 0 {
        0.0
    } else if c == 0 {
        koopman_solve_lower_c_zero(&score)?
    } else {
        koopman_solve_lower(&score, rr_pt)?
    };

    let hi = if c == 0 {
        f64::INFINITY
    } else if a == 0 {
        koopman_solve_upper_a_zero(&score)?
    } else {
        koopman_solve_upper(&score, rr_pt)?
    };

    Some((lo, hi))
}

fn koopman_chi2_score(a: u64, b: u64, c: u64, d: u64, z2: f64, phi: f64) -> f64 {
    if !phi.is_finite() || phi <= 0.0 {
        return f64::INFINITY;
    }
    let x1 = a as f64;
    let x2 = c as f64;
    let n1 = (u128::from(a) + u128::from(b)) as f64;
    let n2 = (u128::from(c) + u128::from(d)) as f64;
    let aq = n1 + n2;
    let abs_b = phi * (n1 + x2) + (x1 + n2); // = -b_q > 0
    let cq = phi * (x1 + x2);
    let disc = if abs_b > 1e150 {
        let r1 = (4.0 * aq) / abs_b;
        let r2 = cq / abs_b;
        abs_b * (1.0 - r1 * r2).max(0.0).sqrt()
    } else {
        (abs_b * abs_b - 4.0 * aq * cq).max(0.0).sqrt()
    };
    // Quadratic solves for constrained MLE p1_tilde (= phi * p2_tilde); Citardauq's formula avoids cancellation.
    let denom = abs_b + disc;
    let p1_raw = (2.0 * cq) / denom;
    let p2_raw = (2.0 * (x1 + x2)) / denom;

    koopman_cell_term(a, b, n1, x1, p1_raw) + koopman_cell_term(c, d, n2, x2, p2_raw) - z2
}

fn koopman_cell_term(events: u64, non_events: u64, n: f64, x: f64, p_raw: f64) -> f64 {
    if events == 0 {
        n * p_raw / (1.0 - p_raw).max(1e-14)
    } else if non_events == 0 {
        n * (1.0 - p_raw).max(0.0) / p_raw.max(1e-100)
    } else {
        let p = p_raw.clamp_or_lo(1e-100, 1.0 - 1e-15);
        (x - n * p).powi(2) / (n * p * (1.0 - p))
    }
}

const KOOPMAN_BRACKET_STEPS: usize = 120;
const KOOPMAN_ROOT_OPTIONS: RootOptions = RootOptions { rel_tol: 1e-10, abs_tol: 1e-30, max_iters: 128 };

fn koopman_find_negative_score_point<F: Fn(f64) -> f64>(score: &F, scale: f64) -> Option<(f64, f64)> {
    let mut pt = 1.0_f64;
    for _ in 0..KOOPMAN_BRACKET_STEPS {
        if !pt.is_finite() || pt <= 0.0 {
            return None;
        }
        let val = score(pt);
        if !val.is_finite() {
            return None;
        }
        if val <= 0.0 {
            return Some((pt, val));
        }
        pt *= scale;
    }
    None
}

fn koopman_bracket_and_solve<F: Fn(f64) -> f64>(score: &F, neg_start: f64, s_neg_start: f64, scale: f64, lower_branch: bool) -> Option<f64> {
    if !neg_start.is_finite() || neg_start <= 0.0 || !s_neg_start.is_finite() || s_neg_start > 0.0 {
        return None;
    }
    if s_neg_start == 0.0 {
        return Some(neg_start);
    }
    let mut neg_pt = neg_start;
    let mut pos_pt = neg_start * scale;
    let mut bracketed = false;
    for _ in 0..KOOPMAN_BRACKET_STEPS {
        if !pos_pt.is_finite() || pos_pt <= 0.0 {
            return None;
        }
        let s_pos = score(pos_pt);
        if !s_pos.is_finite() {
            return None;
        }
        if s_pos >= 0.0 {
            bracketed = true;
            break;
        }
        neg_pt = pos_pt;
        pos_pt *= scale;
    }
    if !bracketed {
        return None;
    }
    let (lo, hi) = if lower_branch { (pos_pt, neg_pt) } else { (neg_pt, pos_pt) };
    brent_root(score, lo, hi, KOOPMAN_ROOT_OPTIONS).ok()
}

fn koopman_solve_lower<F: Fn(f64) -> f64>(score: &F, rr_pt: f64) -> Option<f64> {
    if !rr_pt.is_finite() || rr_pt <= 0.0 {
        return None;
    }
    let s_neg = score(rr_pt);
    koopman_bracket_and_solve(score, rr_pt, s_neg, 0.5, true)
}

fn koopman_solve_upper<F: Fn(f64) -> f64>(score: &F, rr_pt: f64) -> Option<f64> {
    if !rr_pt.is_finite() || rr_pt <= 0.0 {
        return None;
    }
    let s_neg = score(rr_pt);
    koopman_bracket_and_solve(score, rr_pt, s_neg, 2.0, false)
}

fn koopman_solve_lower_c_zero<F: Fn(f64) -> f64>(score: &F) -> Option<f64> {
    let (neg_pt, s_neg) = koopman_find_negative_score_point(score, 2.0)?;
    koopman_bracket_and_solve(score, neg_pt, s_neg, 0.5, true)
}

fn koopman_solve_upper_a_zero<F: Fn(f64) -> f64>(score: &F) -> Option<f64> {
    let (neg_pt, s_neg) = koopman_find_negative_score_point(score, 0.5)?;
    koopman_bracket_and_solve(score, neg_pt, s_neg, 2.0, false)
}

/// Compute Altman (1998) `NNTB` / `NNTH` point summary, CI label, and finite CI bounds (when CI
/// excludes zero) from risk difference `rd` and its CI `(rd_low, rd_high)`.
#[must_use]
pub fn altman_nnt_from_rd(rd: f64, rd_low: f64, rd_high: f64) -> (NntKind, Option<f64>, String, String, Option<(f64, f64)>) {
    const EPS: f64 = 1e-15;
    let (kind, value, point_label) = if rd > EPS {
        let v = 1.0 / rd;
        (NntKind::Benefit, Some(v), format!("NNTB {v:.2}"))
    } else if rd < -EPS {
        let v = 1.0 / rd.abs();
        (NntKind::Harm, Some(v), format!("NNTH {v:.2}"))
    } else {
        (NntKind::Infinite, None, String::from("∞"))
    };

    let (ci_label, ci_bounds) = if rd_low > EPS {
        let lo = 1.0 / rd_high;
        let hi = 1.0 / rd_low;
        (format!("NNTB {lo:.2} to {hi:.2}"), Some((lo, hi)))
    } else if rd_high < -EPS {
        let lo = 1.0 / rd_lo_abs(rd_low);
        let hi = 1.0 / rd_lo_abs(rd_high);
        (format!("NNTH {lo:.2} to {hi:.2}"), Some((lo, hi)))
    } else {
        let harm_str = if rd_low < -EPS { format!("{:.2}", 1.0 / rd_low.abs()) } else { String::from("∞") };
        let benefit_str = if rd_high > EPS { format!("{:.2}", 1.0 / rd_high) } else { String::from("∞") };
        (format!("NNTH {harm_str} to ∞ to NNTB {benefit_str}"), None)
    };

    (kind, value, point_label, ci_label, ci_bounds)
}

/// Compute Altman (1998) `NNTB` / `NNTH` or neutral `1 / |RD|` summary from risk difference `rd`,
/// Newcombe CI `(rd_low, rd_high)`, and optional user-supplied `2 x 2` orientation.
///
/// When `(treatment_row, outcome_column, outcome_is_adverse)` is supplied, computes the oriented
/// absolute risk reduction (`ARR`) so lowering an adverse outcome or raising a favorable outcome in
/// the treatment row yields `NNTB`. Otherwise reports neutral `1 / |RD|` and identifies which row
/// has the higher focal-column event rate without guessing benefit vs. harm (`CB-073`).
#[must_use]
pub fn format_2x2_nnt_with_orientation(
    rd: f64,
    rd_low: f64,
    rd_high: f64,
    orientation: (Option<usize>, Option<usize>, Option<bool>),
    labels: (&str, &str, &str),
) -> (Option<f64>, String, String, Option<(f64, f64)>, String) {
    let (treatment_row, outcome_column, outcome_is_adverse) = orientation;
    let (row0_label, row1_label, col0_label) = labels;
    const EPS: f64 = 1e-15;
    if treatment_row.is_some() || outcome_column.is_some() || outcome_is_adverse.is_some() {
        let t_row = treatment_row.unwrap_or(0);
        let o_col = outcome_column.unwrap_or(0);
        let adverse = outcome_is_adverse.unwrap_or(true);
        let sign = (if o_col == 0 { 1.0 } else { -1.0 }) * (if t_row == 0 { 1.0 } else { -1.0 }) * (if adverse { -1.0 } else { 1.0 });
        let arr = sign * rd;
        let (arr_lo, arr_hi) = if sign > 0.0 { (rd_low, rd_high) } else { (-rd_high, -rd_low) };
        let (_, val, pt_lbl, ci_lbl, ci_bounds) = altman_nnt_from_rd(arr, arr_lo, arr_hi);
        let trt_name = if t_row == 0 { row0_label } else { row1_label };
        let ctrl_name = if t_row == 0 { row1_label } else { row0_label };
        let basis = if adverse {
            format!("Treatment = {trt_name} vs. {ctrl_name}; focal adverse outcome = column {} (NNTB = reduced event risk).", o_col + 1)
        } else {
            format!("Treatment = {trt_name} vs. {ctrl_name}; focal favorable outcome = column {} (NNTB = increased rate).", o_col + 1)
        };
        return (val, pt_lbl, ci_lbl, ci_bounds, basis);
    }

    let val = (rd.abs() > EPS).then(|| 1.0 / rd.abs());
    let point_label = if rd > EPS {
        format!("1/|RD| = {:.2} (higher {col0_label} rate in {row0_label})", 1.0 / rd)
    } else if rd < -EPS {
        format!("1/|RD| = {:.2} (higher {col0_label} rate in {row1_label})", 1.0 / rd.abs())
    } else {
        String::from("∞ (equal risk)")
    };

    let (ci_label, ci_bounds) = if rd_low > EPS {
        let lo = 1.0 / rd_high;
        let hi = 1.0 / rd_low;
        (format!("1/|RD| {lo:.2} to {hi:.2} (higher {col0_label} in {row0_label})"), Some((lo, hi)))
    } else if rd_high < -EPS {
        let lo = 1.0 / rd_lo_abs(rd_low);
        let hi = 1.0 / rd_lo_abs(rd_high);
        (format!("1/|RD| {lo:.2} to {hi:.2} (higher {col0_label} in {row1_label})"), Some((lo, hi)))
    } else {
        let r1_hi = if rd_low < -EPS { format!("{:.2}", 1.0 / rd_low.abs()) } else { String::from("∞") };
        let r0_hi = if rd_high > EPS { format!("{:.2}", 1.0 / rd_high) } else { String::from("∞") };
        (format!("{row1_label} higher {r1_hi} to ∞ to {row0_label} higher {r0_hi}"), None)
    };
    let basis = String::from(
        "Neutral 1/|RD| reported because treatment row and adverse/favorable outcome were not specified (specify nnt_treatment_row, nnt_outcome_column, and nnt_outcome_is_adverse for NNTB/NNTH).",
    );
    (val, point_label, ci_label, ci_bounds, basis)
}

#[inline]
fn rd_lo_abs(v: f64) -> f64 {
    v.abs().max(1e-300)
}

/// Compute complete `2 x 2` risk/odds ratios (`[[a, b], [c, d]]`), Baptista-Pike OR CI, Koopman
/// RR CI, Newcombe risk-difference CI, NNT, and Wilson CIs for sensitivity/specificity/PPV/NPV.
///
/// Undefined `0 / 0` quantities (including zero-margin odds ratio, zero-risk relative risk, and
/// zero-column sensitivity or specificity with its Wilson interval) are returned as `None`.
pub fn analyze_2x2_ratios(a: u64, b: u64, c: u64, d: u64, confidence: ConfidenceLevel) -> Result<TwoByTwoRatiosResult, StatsError> {
    let r1 = a.checked_add(b).ok_or(StatsError::InvalidParameter { name: "contingency_row_sum", value: f64::INFINITY })?;
    let r2 = c.checked_add(d).ok_or(StatsError::InvalidParameter { name: "contingency_row_sum", value: f64::INFINITY })?;
    let c1 = a.checked_add(c).ok_or(StatsError::InvalidParameter { name: "contingency_col_sum", value: f64::INFINITY })?;
    let c2 = b.checked_add(d).ok_or(StatsError::InvalidParameter { name: "contingency_col_sum", value: f64::INFINITY })?;
    let _total = r1.checked_add(r2).ok_or(StatsError::InvalidParameter { name: "contingency_total", value: f64::INFINITY })?;
    if r1 == 0 || r2 == 0 {
        return Err(StatsError::EmptyInput);
    }
    let p1 = (a as f64) / (r1 as f64);
    let p2 = (c as f64) / (r2 as f64);

    let or_val = if b > 0 && c > 0 {
        Some(((a as f64) * (d as f64)) / ((b as f64) * (c as f64)))
    } else if a > 0 && d > 0 {
        Some(f64::INFINITY)
    } else {
        None
    };
    let reciprocal_or_val = if a > 0 && d > 0 {
        Some(((b as f64) * (c as f64)) / ((a as f64) * (d as f64)))
    } else if b > 0 && c > 0 {
        Some(f64::INFINITY)
    } else {
        None
    };
    let or_ci = baptista_pike_or_ci(a, b, c, d, confidence);
    let reciprocal_or_ci = or_ci.and_then(|(lo, hi)| {
        if lo.is_nan() || hi.is_nan() || lo < 0.0 || hi < 0.0 || lo > hi {
            return None;
        }
        let rec_lo = if hi.is_infinite() {
            0.0
        } else if hi == 0.0 {
            f64::INFINITY
        } else {
            1.0 / hi
        };
        let rec_hi = if lo.is_infinite() {
            0.0
        } else if lo == 0.0 {
            f64::INFINITY
        } else {
            1.0 / lo
        };
        if rec_lo.is_nan() || rec_hi.is_nan() { None } else { Some((rec_lo, rec_hi)) }
    });
    let rr_val = if c > 0 {
        Some(p1 / p2)
    } else if a > 0 {
        Some(f64::INFINITY)
    } else {
        None
    };
    let rd = p1 - p2;
    let nnt = if rd.abs() > 1e-15 { Some(1.0 / rd) } else { None };

    let (l1, u1) = wilson_score_ci(a, r1, confidence);
    let (l2, u2) = wilson_score_ci(c, r2, confidence);
    let rd_lo = (rd - (p1 - l1).hypot(u2 - p2)).clamp_or_lo(-1.0, 1.0);
    let rd_hi = (rd + (u1 - p1).hypot(p2 - l2)).clamp_or_lo(-1.0, 1.0);
    let (nnt_kind, nnt_value, nnt_point_label, nnt_ci_label, nnt_ci_bounds) = altman_nnt_from_rd(rd, rd_lo, rd_hi);

    // Standard diagnostic 2x2 orientation: Rows = Test +/-, Cols = Disease +/- (TP=a, FP=b, FN=c, TN=d).
    let (sens, sens_ci, sens_cp_ci) = if c1 > 0 {
        (Some((a as f64) / (c1 as f64)), Some(wilson_score_ci(a, c1, confidence)), Some(clopper_pearson_ci(a, c1, confidence)?))
    } else {
        (None, None, None)
    };
    let (spec, spec_ci, spec_cp_ci) = if c2 > 0 {
        (Some((d as f64) / (c2 as f64)), Some(wilson_score_ci(d, c2, confidence)), Some(clopper_pearson_ci(d, c2, confidence)?))
    } else {
        (None, None, None)
    };
    let ppv = p1;
    let npv = (d as f64) / (r2 as f64);
    let ppv_cp_ci = clopper_pearson_ci(a, r1, confidence)?;
    let npv_cp_ci = clopper_pearson_ci(d, r2, confidence)?;

    Ok(TwoByTwoRatiosResult {
        odds_ratio: or_val,
        or_baptista_pike_ci: or_ci,
        reciprocal_odds_ratio: reciprocal_or_val,
        reciprocal_or_ci,
        relative_risk: rr_val,
        rr_koopman_ci: koopman_rr_ci(a, b, c, d, confidence),
        risk_difference: rd,
        rd_newcombe_ci: Some((rd_lo, rd_hi)),
        nnt,
        nnt_kind,
        nnt_value,
        nnt_point_label,
        nnt_ci_label,
        nnt_ci_bounds,
        sensitivity: sens,
        sensitivity_wilson_ci: sens_ci,
        sensitivity_clopper_pearson_ci: sens_cp_ci,
        specificity: spec,
        specificity_wilson_ci: spec_ci,
        specificity_clopper_pearson_ci: spec_cp_ci,
        ppv,
        ppv_wilson_ci: wilson_score_ci(a, r1, confidence),
        ppv_clopper_pearson_ci: ppv_cp_ci,
        npv,
        npv_wilson_ci: wilson_score_ci(d, r2, confidence),
        npv_clopper_pearson_ci: npv_cp_ci,
    })
}

#[cfg(test)]
#[path = "ratios_nnt_tests.rs"]
mod tests;
