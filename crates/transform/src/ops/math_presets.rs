//! Analytical preset evaluation and first-order derivatives for mathematical transforms.

use curvebook_doc::{InfoSheet, MathTransformPreset};
use curvebook_math::dist;

use super::{MathTransformOp, RowTransformLoc};
use crate::error::TransformError;
use crate::formula::{Expr, FormulaContext, FormulaValue, ScalarEnv, eval_scalar_expr_with_rng, parse_formula};

pub(super) fn check_finite(v: f64, label: &str) -> Result<(), TransformError> {
    if !v.is_finite() {
        return Err(TransformError::InvalidSpec { message: format!("{label} requires a finite constant, got {v}") });
    }
    Ok(())
}

pub(super) fn validate_preset(preset: MathTransformPreset) -> Result<(), TransformError> {
    match preset {
        MathTransformPreset::LinearScale { slope, intercept } => {
            check_finite(slope, "LinearScale slope")?;
            check_finite(intercept, "LinearScale intercept")?;
        }
        MathTransformPreset::ConcentrationToLogM { molar_unit_factor } | MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            check_finite(molar_unit_factor, "molar_unit_factor")?;
            if molar_unit_factor <= 0.0 {
                return Err(TransformError::InvalidSpec { message: format!("molar_unit_factor must be > 0, got {molar_unit_factor}") });
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn eval_preset(preset: MathTransformPreset, v: f64) -> Option<f64> {
    match preset {
        MathTransformPreset::Ln => (v > 0.0).then(|| v.ln()),
        MathTransformPreset::Log10 => (v > 0.0).then(|| v.log10()),
        MathTransformPreset::Log2 => (v > 0.0).then(|| v.log2()),
        MathTransformPreset::Exp10 => Some(10.0_f64.powf(v)),
        MathTransformPreset::Exp => Some(v.exp()),
        MathTransformPreset::Reciprocal => (v != 0.0).then_some(1.0 / v),
        MathTransformPreset::Sqrt => (v >= 0.0).then(|| v.sqrt()),
        MathTransformPreset::Square => Some(v * v),
        MathTransformPreset::Logit => (v > 0.0 && v < 1.0).then(|| v.ln() - (-v).ln_1p()),
        MathTransformPreset::Probit => {
            if v > 0.0 && v < 1.0 {
                dist::norm_ppf(v).ok().map(|z| 5.0 + z)
            } else {
                None
            }
        }
        MathTransformPreset::ArcsinSqrt => (0.0..=1.0).contains(&v).then(|| v.sqrt().asin()),
        MathTransformPreset::LinearScale { slope, intercept } => Some(slope * v + intercept),
        MathTransformPreset::ConcentrationToLogM { molar_unit_factor } => {
            (v > 0.0 && molar_unit_factor > 0.0).then(|| v.log10() + molar_unit_factor.log10())
        }
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            (v > 0.0 && molar_unit_factor > 0.0).then(|| -(v.log10() + molar_unit_factor.log10()))
        }
    }
}

/// `title` without a trailing molar unit in parentheses: `Dose (uM)` gives `Dose`.
fn without_molar_unit(title: &str) -> &str {
    title
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once('('))
        .filter(|(_, unit)| matches!(unit.trim(), "M" | "mM" | "uM" | "\u{b5}M" | "\u{3bc}M" | "nM" | "pM"))
        .map_or(title, |(name, _)| name.trim_end())
}

/// Axis title naming the quantity that `preset` produces from an axis titled `title`.
pub(super) fn transformed_axis_title(title: &str, preset: MathTransformPreset) -> String {
    let trimmed = title.trim();
    let t = if trimmed.is_empty() { "X" } else { trimmed };
    let molar = || match without_molar_unit(trimmed) {
        "" => String::from("log10[M]"),
        name => format!("log10[{name} (M)]"),
    };
    match preset {
        MathTransformPreset::Ln => format!("ln({t})"),
        MathTransformPreset::Log10 => format!("log10({t})"),
        MathTransformPreset::Log2 => format!("log2({t})"),
        MathTransformPreset::Exp10 => format!("10^({t})"),
        MathTransformPreset::Exp => format!("exp({t})"),
        MathTransformPreset::Reciprocal => format!("1 / {t}"),
        MathTransformPreset::Sqrt => format!("sqrt({t})"),
        MathTransformPreset::Square => format!("({t})^2"),
        MathTransformPreset::Logit => format!("logit({t})"),
        MathTransformPreset::Probit => format!("probit({t})"),
        MathTransformPreset::ArcsinSqrt => format!("arcsin(sqrt({t}))"),
        MathTransformPreset::LinearScale { slope, intercept } => format!("{slope} \u{d7} ({t}) + {intercept}"),
        MathTransformPreset::ConcentrationToLogM { .. } => molar(),
        MathTransformPreset::ConcentrationToNegativeLogM { .. } => format!("-{}", molar()),
    }
}

pub(super) fn eval_preset_derivative(preset: MathTransformPreset, v: f64) -> Option<f64> {
    match preset {
        MathTransformPreset::Ln => (v > 0.0).then_some(1.0 / v),
        MathTransformPreset::Log10 => (v > 0.0).then_some(1.0 / (v * std::f64::consts::LN_10)),
        MathTransformPreset::Log2 => (v > 0.0).then_some(1.0 / (v * std::f64::consts::LN_2)),
        MathTransformPreset::Exp10 => Some(10.0_f64.powf(v) * std::f64::consts::LN_10),
        MathTransformPreset::Exp => Some(v.exp()),
        MathTransformPreset::Reciprocal => (v != 0.0).then_some(-1.0 / (v * v)),
        MathTransformPreset::Sqrt => (v > 0.0).then(|| 0.5 / v.sqrt()),
        MathTransformPreset::Square => Some(2.0 * v),
        MathTransformPreset::Logit => (v > 0.0 && v < 1.0).then_some(1.0 / (v * (1.0 - v))),
        MathTransformPreset::Probit => {
            if v > 0.0 && v < 1.0 {
                let z = dist::norm_ppf(v).ok()?;
                let pdf = dist::norm_pdf(z);
                (pdf > 0.0).then_some(1.0 / pdf)
            } else {
                None
            }
        }
        MathTransformPreset::ArcsinSqrt => (v > 0.0 && v < 1.0).then(|| 0.5 / (v * (1.0 - v)).sqrt()),
        MathTransformPreset::LinearScale { slope, .. } => Some(slope),
        MathTransformPreset::ConcentrationToLogM { molar_unit_factor } => {
            (v > 0.0 && molar_unit_factor > 0.0).then_some(1.0 / (v * std::f64::consts::LN_10))
        }
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            (v > 0.0 && molar_unit_factor > 0.0).then_some(-1.0 / (v * std::f64::consts::LN_10))
        }
    }
}

/// Image of a closed input interval `[a, b]` (`a <= b`) under a scalar transform.
#[derive(Debug, Clone, Copy)]
pub(super) enum IntervalImage {
    /// Continuous bounded image `[lo, hi]` covering the entire closed interval `[a, b]`.
    Bounded { lo: f64, hi: f64, reversed: bool, crossed_turning_point: bool },
    /// Discontinuity, pole, or domain gap inside `[a, b]`.
    Discontinuous,
}

fn bounded_from_endpoints(f_a: Option<f64>, f_b: Option<f64>) -> IntervalImage {
    match (f_a.filter(|v| v.is_finite()), f_b.filter(|v| v.is_finite())) {
        (Some(fa), Some(fb)) => {
            if fa > fb {
                IntervalImage::Bounded { lo: fb, hi: fa, reversed: true, crossed_turning_point: false }
            } else {
                IntervalImage::Bounded { lo: fa, hi: fb, reversed: false, crossed_turning_point: false }
            }
        }
        _ => IntervalImage::Discontinuous,
    }
}

/// Exact analytical interval image for every built-in [`MathTransformPreset`] on `[a, b]` (`a <= b`).
pub(super) fn eval_preset_interval(preset: MathTransformPreset, a: f64, b: f64) -> IntervalImage {
    if !a.is_finite() || !b.is_finite() || a > b {
        return IntervalImage::Discontinuous;
    }
    match preset {
        MathTransformPreset::Reciprocal => {
            if a <= 0.0 && b >= 0.0 {
                IntervalImage::Discontinuous
            } else {
                bounded_from_endpoints(eval_preset(preset, a), eval_preset(preset, b))
            }
        }
        MathTransformPreset::Square => {
            let (Some(fa), Some(fb)) = (eval_preset(preset, a).filter(|v| v.is_finite()), eval_preset(preset, b).filter(|v| v.is_finite())) else {
                return IntervalImage::Discontinuous;
            };
            if a < 0.0 && b > 0.0 {
                IntervalImage::Bounded { lo: 0.0, hi: fa.max(fb), reversed: fa > fb, crossed_turning_point: true }
            } else {
                bounded_from_endpoints(Some(fa), Some(fb))
            }
        }
        MathTransformPreset::Ln
        | MathTransformPreset::Log10
        | MathTransformPreset::Log2
        | MathTransformPreset::ConcentrationToLogM { .. }
        | MathTransformPreset::ConcentrationToNegativeLogM { .. } => {
            if a <= 0.0 {
                IntervalImage::Discontinuous
            } else {
                bounded_from_endpoints(eval_preset(preset, a), eval_preset(preset, b))
            }
        }
        MathTransformPreset::Sqrt => {
            if a < 0.0 {
                IntervalImage::Discontinuous
            } else {
                bounded_from_endpoints(eval_preset(preset, a), eval_preset(preset, b))
            }
        }
        MathTransformPreset::Logit | MathTransformPreset::Probit => {
            if a <= 0.0 || b >= 1.0 {
                IntervalImage::Discontinuous
            } else {
                bounded_from_endpoints(eval_preset(preset, a), eval_preset(preset, b))
            }
        }
        MathTransformPreset::ArcsinSqrt => {
            if a < 0.0 || b > 1.0 {
                IntervalImage::Discontinuous
            } else {
                bounded_from_endpoints(eval_preset(preset, a), eval_preset(preset, b))
            }
        }
        MathTransformPreset::Exp | MathTransformPreset::Exp10 | MathTransformPreset::LinearScale { .. } => {
            bounded_from_endpoints(eval_preset(preset, a), eval_preset(preset, b))
        }
    }
}

/// Sample and refine the image of `[a, b]` under an arbitrary user formula, detecting interior
/// undefined points, poles/vertical asymptotes, and turning points.
pub(super) fn eval_sampled_interval<F>(a: f64, b: f64, center: Option<f64>, mut f: F) -> IntervalImage
where
    F: FnMut(f64) -> Option<f64>,
{
    if !a.is_finite() || !b.is_finite() || a > b {
        return IntervalImage::Discontinuous;
    }
    let (Some(fa), Some(fb)) = (f(a).filter(|v| v.is_finite()), f(b).filter(|v| v.is_finite())) else {
        return IntervalImage::Discontinuous;
    };
    if a == b {
        return IntervalImage::Bounded { lo: fa, hi: fb, reversed: false, crossed_turning_point: false };
    }
    const STEPS: usize = 32;
    let mut xs = Vec::with_capacity(STEPS + 3);
    let span = b - a;
    for i in 0..=STEPS {
        let t = (i as f64) / (STEPS as f64);
        xs.push(if span.is_finite() { a + span * t } else { (1.0 - t) * a + t * b });
    }
    if a < 0.0 && b > 0.0 {
        xs.push(0.0);
    }
    if let Some(c) = center
        && c > a
        && c < b
    {
        xs.push(c);
    }
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|u, v| (*u - *v).abs() <= 16.0 * f64::EPSILON * a.abs().max(b.abs()));

    let mut samples: Vec<(f64, f64)> = Vec::with_capacity(xs.len());
    for x in xs {
        let Some(y) = f(x).filter(|v| v.is_finite()) else {
            return IntervalImage::Discontinuous;
        };
        samples.push((x, y));
    }

    if samples_contain_pole(&samples, &mut f) {
        return IntervalImage::Discontinuous;
    }

    let (end_lo, end_hi) = if fa <= fb { (fa, fb) } else { (fb, fa) };
    let mut min_idx = 0_usize;
    let mut max_idx = 0_usize;
    for (idx, &(_, y)) in samples.iter().enumerate() {
        if y < samples.get(min_idx).map_or(f64::INFINITY, |p| p.1) {
            min_idx = idx;
        }
        if y > samples.get(max_idx).map_or(f64::NEG_INFINITY, |p| p.1) {
            max_idx = idx;
        }
    }
    let mut lo = samples.get(min_idx).map_or(end_lo, |p| p.1);
    let mut hi = samples.get(max_idx).map_or(end_hi, |p| p.1);
    let scale = end_lo.abs().max(end_hi.abs()).max(lo.abs()).max(hi.abs()).max(1.0);
    let tol = 1e-12 * scale;
    let mut crossed_turning_point = false;

    if min_idx > 0 && min_idx + 1 < samples.len() && lo + tol < end_lo {
        crossed_turning_point = true;
        if let (Some(&(lx, _)), Some(&(rx, _))) = (samples.get(min_idx - 1), samples.get(min_idx + 1)) {
            if let Some(refined) = golden_section_extremum(lx, rx, true, &mut f) {
                lo = lo.min(refined);
            } else {
                return IntervalImage::Discontinuous;
            }
        }
    }
    if max_idx > 0 && max_idx + 1 < samples.len() && hi > end_hi + tol {
        crossed_turning_point = true;
        if let (Some(&(lx, _)), Some(&(rx, _))) = (samples.get(max_idx - 1), samples.get(max_idx + 1)) {
            if let Some(refined) = golden_section_extremum(lx, rx, false, &mut f) {
                hi = hi.max(refined);
            } else {
                return IntervalImage::Discontinuous;
            }
        }
    }
    IntervalImage::Bounded { lo, hi, reversed: fa > fb, crossed_turning_point }
}

fn golden_section_extremum<F>(mut lo: f64, mut hi: f64, find_min: bool, f: &mut F) -> Option<f64>
where
    F: FnMut(f64) -> Option<f64>,
{
    const INV_PHI: f64 = 0.618_033_988_749_894_9;
    let mut c = hi - INV_PHI * (hi - lo);
    let mut d = lo + INV_PHI * (hi - lo);
    let mut fc = f(c).filter(|v| v.is_finite())?;
    let mut fd = f(d).filter(|v| v.is_finite())?;
    for _ in 0..24 {
        let take_left = if find_min { fc < fd } else { fc > fd };
        if take_left {
            hi = d;
            d = c;
            fd = fc;
            c = hi - INV_PHI * (hi - lo);
            fc = f(c).filter(|v| v.is_finite())?;
        } else {
            lo = c;
            c = d;
            fc = fd;
            d = lo + INV_PHI * (hi - lo);
            fd = f(d).filter(|v| v.is_finite())?;
        }
    }
    Some(if find_min { fc.min(fd) } else { fc.max(fd) })
}

/// Shared scale-free detector for odd-order (sign-flip) and even-order (non-sign-flip) interior
/// poles across a contiguous slice of finite `(x, y)` samples.
fn samples_contain_pole<F>(samples: &[(f64, f64)], f: &mut F) -> bool
where
    F: FnMut(f64) -> Option<f64>,
{
    if samples.len() < 2 {
        return false;
    }
    // 1. Odd-order poles: sign flip with diverging magnitude under bisection.
    for pair in samples.windows(2) {
        let [(x0, y0), (x1, y1)] = *pair else { continue };
        if (y0 > 0.0 && y1 < 0.0) || (y0 < 0.0 && y1 > 0.0) {
            let (mut lx, mut hx, mut ly, mut hy) = (x0, x1, y0, y1);
            let base_mag = y0.abs().max(y1.abs()).max(f64::MIN_POSITIVE);
            for _ in 0..10 {
                let mid = 0.5 * lx + 0.5 * hx;
                let Some(my) = f(mid).filter(|v| v.is_finite()) else {
                    return true;
                };
                if my.abs() > 16.0 * base_mag {
                    return true;
                }
                if (ly > 0.0 && my < 0.0) || (ly < 0.0 && my > 0.0) {
                    hx = mid;
                    hy = my;
                } else {
                    lx = mid;
                    ly = my;
                }
                if (hy - ly).abs() > 16.0 * base_mag {
                    return true;
                }
            }
        }
    }

    // 2. Even-order poles: local `|y|` peaks, midpoint exceedances, or sharp secant-slope jumps
    // refined via golden-section maximization of `|f(x)|`.
    let mut slopes: Vec<f64> = Vec::with_capacity(samples.len().saturating_sub(1));
    for pair in samples.windows(2) {
        let [(x0, y0), (x1, y1)] = *pair else { continue };
        let dx = x1 - x0;
        let s = if dx.is_finite() && dx > 0.0 { ((y1 - y0) / dx).abs() } else { 0.0 };
        slopes.push(if s.is_finite() { s } else { f64::MAX });
    }

    for (idx, pair) in samples.windows(2).enumerate() {
        let [(x0, y0), (x1, y1)] = *pair else { continue };
        let mid = 0.5 * x0 + 0.5 * x1;
        let Some(ym) = f(mid).filter(|v| v.is_finite()) else {
            return true;
        };
        let edge_max = y0.abs().max(y1.abs()).max(f64::MIN_POSITIVE);
        let slope_jump = {
            let s_cur = slopes.get(idx).copied().unwrap_or(0.0);
            let prev_jump = idx > 0 && s_cur > 8.0 * slopes.get(idx - 1).copied().unwrap_or(0.0).max(f64::MIN_POSITIVE);
            let next_jump = idx + 1 < slopes.len() && s_cur > 8.0 * slopes.get(idx + 1).copied().unwrap_or(0.0).max(f64::MIN_POSITIVE);
            prev_jump || next_jump
        };
        if (ym.abs() > edge_max || slope_jump) && refine_abs_peak_is_pole(x0, x1, edge_max, f) {
            return true;
        }
    }

    for triple in samples.windows(3) {
        let [(xl, yl), (_, ym), (xr, yr)] = *triple else { continue };
        let edge_max = yl.abs().max(yr.abs()).max(f64::MIN_POSITIVE);
        if ym.abs() >= edge_max && ym.abs() > yl.abs().min(yr.abs()) && refine_abs_peak_is_pole(xl, xr, edge_max.max(ym.abs()), f) {
            return true;
        }
    }
    false
}

/// Golden-section maximization of `|f(x)|` on `(a, b)` detecting diverging interior singularities
/// without false positives on smooth finite peaks or steep monotone functions.
fn refine_abs_peak_is_pole<F>(mut lo: f64, mut hi: f64, edge_max: f64, f: &mut F) -> bool
where
    F: FnMut(f64) -> Option<f64>,
{
    const INV_PHI: f64 = 0.618_033_988_749_894_9;
    let span = hi - lo;
    if !span.is_finite() || span <= 0.0 {
        return false;
    }
    let mut c = hi - INV_PHI * span;
    let mut d = lo + INV_PHI * span;
    let (Some(fc), Some(fd)) = (f(c).filter(|v| v.is_finite()), f(d).filter(|v| v.is_finite())) else {
        return true;
    };
    let mut ac = fc.abs();
    let mut ad = fd.abs();
    let mut best = ac.max(ad);
    let mut peak_mid = best;
    for iter in 0..24 {
        if ac > ad {
            hi = d;
            d = c;
            ad = ac;
            let w = hi - lo;
            c = hi - INV_PHI * w;
            let Some(v) = f(c).filter(|v| v.is_finite()) else {
                return true;
            };
            ac = v.abs();
        } else {
            lo = c;
            c = d;
            ac = ad;
            let w = hi - lo;
            d = lo + INV_PHI * w;
            let Some(v) = f(d).filter(|v| v.is_finite()) else {
                return true;
            };
            ad = v.abs();
        }
        best = best.max(ac).max(ad);
        if iter == 5 {
            peak_mid = best;
        }
    }
    let ref_edge = edge_max.max(f64::MIN_POSITIVE);
    best > 16.0 * ref_edge && (best > 8.0 * peak_mid.max(f64::MIN_POSITIVE) || best > 1e4 * ref_edge)
}

pub(super) enum UserExprDomainProbe {
    Discontinuous,
    DefinedSpan { lo: f64, hi: f64 },
}

pub(super) enum CompiledOp {
    Preset(MathTransformPreset),
    Multiply(f64),
    Divide(f64),
    Add(f64),
    Subtract(f64),
    Antilog(f64),
    UserExpr(Expr),
    HanesWoolfY,
    HillY { y_max: f64 },
    DivideByX,
}

impl CompiledOp {
    pub(super) fn compile(op: &MathTransformOp) -> Result<Self, TransformError> {
        let compiled = match op {
            MathTransformOp::Preset(p) => {
                validate_preset(*p)?;
                Self::Preset(*p)
            }
            MathTransformOp::Log10 => Self::Preset(MathTransformPreset::Log10),
            MathTransformOp::Ln => Self::Preset(MathTransformPreset::Ln),
            MathTransformOp::Log2 => Self::Preset(MathTransformPreset::Log2),
            MathTransformOp::Exp10 => Self::Preset(MathTransformPreset::Exp10),
            MathTransformOp::ExpE => Self::Preset(MathTransformPreset::Exp),
            MathTransformOp::Reciprocal => Self::Preset(MathTransformPreset::Reciprocal),
            MathTransformOp::Square => Self::Preset(MathTransformPreset::Square),
            MathTransformOp::Sqrt => Self::Preset(MathTransformPreset::Sqrt),
            MathTransformOp::Logit => Self::Preset(MathTransformPreset::Logit),
            MathTransformOp::Probit => Self::Preset(MathTransformPreset::Probit),
            MathTransformOp::ArcsinSqrt => Self::Preset(MathTransformPreset::ArcsinSqrt),
            MathTransformOp::MultiplyByConstant(c) => {
                check_finite(*c, "MultiplyByConstant")?;
                Self::Multiply(*c)
            }
            MathTransformOp::DivideByConstant(c) => {
                check_finite(*c, "DivideByConstant")?;
                if *c == 0.0 {
                    return Err(TransformError::InvalidSpec { message: String::from("DivideByConstant divisor cannot be zero") });
                }
                Self::Divide(*c)
            }
            MathTransformOp::AddConstant(c) => {
                check_finite(*c, "AddConstant")?;
                Self::Add(*c)
            }
            MathTransformOp::SubtractConstant(c) => {
                check_finite(*c, "SubtractConstant")?;
                Self::Subtract(*c)
            }
            MathTransformOp::Antilog { base } => {
                check_finite(*base, "Antilog base")?;
                if *base <= 0.0 || *base == 1.0 {
                    return Err(TransformError::InvalidSpec { message: format!("Antilog base must be > 0 and != 1, got {base}") });
                }
                Self::Antilog(*base)
            }
            MathTransformOp::UserExpression(s) => Self::UserExpr(parse_formula(s)?),
        };
        Ok(compiled)
    }

    pub(super) fn eval(
        &self,
        v: f64,
        x_ctx: Option<f64>,
        is_x_axis: bool,
        row_idx: usize,
        info: Option<&InfoSheet>,
        rng_counter: &mut u64,
    ) -> Option<f64> {
        if !v.is_finite() {
            return None;
        }
        let out = match self {
            Self::Preset(p) => eval_preset(*p, v)?,
            Self::Multiply(c) => v * c,
            Self::Divide(c) => v / c,
            Self::Add(c) => v + c,
            Self::Subtract(c) => v - c,
            Self::Antilog(base) => base.powf(v),
            Self::UserExpr(expr) => eval_user_expr(expr, v, x_ctx, is_x_axis, row_idx, info, rng_counter)?,
            Self::HanesWoolfY => {
                let x = x_ctx?;
                (x.is_finite() && v != 0.0).then_some(x / v)?
            }
            Self::HillY { y_max } => {
                let denom = y_max - v;
                (v > 0.0 && denom > 0.0).then(|| (v / denom).log10())?
            }
            Self::DivideByX => {
                let x = x_ctx?;
                (x.is_finite() && x != 0.0).then_some(v / x)?
            }
        };
        out.is_finite().then_some(out)
    }

    pub(super) fn derivative(
        &self,
        v: f64,
        x_ctx: Option<f64>,
        is_x_axis: bool,
        row_idx: usize,
        info: Option<&InfoSheet>,
        rng_counter: &mut u64,
    ) -> Option<f64> {
        if !v.is_finite() {
            return None;
        }
        let d = match self {
            Self::Preset(p) => eval_preset_derivative(*p, v)?,
            Self::Multiply(c) => *c,
            Self::Divide(c) => 1.0 / *c,
            Self::Add(_) | Self::Subtract(_) => 1.0,
            Self::Antilog(base) => base.powf(v) * base.ln(),
            Self::HanesWoolfY => {
                let x = x_ctx?;
                (x.is_finite() && v != 0.0).then_some(-x / (v * v))?
            }
            Self::HillY { y_max } => {
                let denom = y_max - v;
                (v > 0.0 && denom > 0.0).then(|| y_max / (v * denom * std::f64::consts::LN_10))?
            }
            Self::DivideByX => {
                let x = x_ctx?;
                (x.is_finite() && x != 0.0).then_some(1.0 / x)?
            }
            Self::UserExpr(expr) => {
                let h = if v != 0.0 { 1e-6 * v.abs() } else { 1e-6 };
                if h == 0.0 || !h.is_finite() {
                    return None;
                }
                let mut c_hi = *rng_counter;
                let mut c_lo = *rng_counter;
                let f_hi = eval_user_expr(expr, v + h, x_ctx, is_x_axis, row_idx, info, &mut c_hi);
                let f_lo = eval_user_expr(expr, v - h, x_ctx, is_x_axis, row_idx, info, &mut c_lo);
                match (f_hi, f_lo) {
                    (Some(hi), Some(lo)) => (hi - lo) / (2.0 * h),
                    (Some(hi), None) => {
                        let mut c_mid = *rng_counter;
                        let f_mid = eval_user_expr(expr, v, x_ctx, is_x_axis, row_idx, info, &mut c_mid)?;
                        (hi - f_mid) / h
                    }
                    (None, Some(lo)) => {
                        let mut c_mid = *rng_counter;
                        let f_mid = eval_user_expr(expr, v, x_ctx, is_x_axis, row_idx, info, &mut c_mid)?;
                        (f_mid - lo) / h
                    }
                    (None, None) => return None,
                }
            }
        };
        d.is_finite().then_some(d)
    }

    /// Probe a user expression across `[lo, hi]` for interior undefined gaps, sign-flip or
    /// even-order interior poles, and endpoint vertical asymptotes without rejecting one-sided
    /// bounded domain edges (such as `if(y >= 0, 2 * y, nan)` at `mean = 0`). Returns the
    /// contiguous defined sub-interval `[first_def_x, last_def_x]` when continuous.
    pub(super) fn probe_user_expr_domain(
        &self,
        (lo, mean, hi): (f64, f64, f64),
        loc: RowTransformLoc<'_>,
        info: Option<&InfoSheet>,
        rng_counter: &mut u64,
    ) -> UserExprDomainProbe {
        let Self::UserExpr(expr) = self else {
            return UserExprDomainProbe::DefinedSpan { lo, hi };
        };
        if !lo.is_finite() || !hi.is_finite() || hi <= lo {
            return UserExprDomainProbe::DefinedSpan { lo, hi };
        }
        let mut c_copy = *rng_counter;
        let mut eval_at = |x: f64| eval_user_expr(expr, x, loc.x_val, loc.is_x_axis, loc.row_idx, info, &mut c_copy);
        const STEPS: usize = 32;
        let mut xs = Vec::with_capacity(STEPS + 3);
        let span = hi - lo;
        for i in 0..=STEPS {
            let t = (i as f64) / (STEPS as f64);
            xs.push(if span.is_finite() { lo + span * t } else { (1.0 - t) * lo + t * hi });
        }
        if lo < 0.0 && hi > 0.0 {
            xs.push(0.0);
        }
        if mean > lo && mean < hi {
            xs.push(mean);
        }
        xs.sort_by(f64::total_cmp);
        xs.dedup_by(|u, v| (*u - *v).abs() <= 16.0 * f64::EPSILON * lo.abs().max(hi.abs()));

        let samples: Vec<(f64, Option<f64>)> = xs.into_iter().map(|x| (x, eval_at(x))).collect();
        let first_def = samples.iter().position(|(_, y)| y.is_some());
        let last_def = samples.iter().rposition(|(_, y)| y.is_some());
        let (Some(first_idx), Some(last_idx)) = (first_def, last_def) else {
            return UserExprDomainProbe::Discontinuous;
        };
        // Any undefined point strictly between two defined samples indicates an interior pole/gap.
        if samples.get(first_idx..=last_idx).is_some_and(|sl| sl.iter().any(|(_, y)| y.is_none())) {
            return UserExprDomainProbe::Discontinuous;
        }
        // Check endpoint vertical asymptote when an interval edge is undefined and values blow up approaching it.
        let mut has_edge_asymptote = |undef_x: f64, def_x: f64, def_y: f64| -> bool {
            let gap = def_x - undef_x;
            if !gap.is_finite() || gap == 0.0 {
                return false;
            }
            let x_a = undef_x + 1e-3 * gap;
            let x_b = undef_x + 1e-9 * gap;
            if let (Some(ya), Some(yb)) = (eval_at(x_a), eval_at(x_b)) {
                let ya_m = ya.abs().max(f64::MIN_POSITIVE);
                if yb.abs() > 10.0 * ya_m && yb.abs() > 10.0 * def_y.abs().max(f64::MIN_POSITIVE) {
                    return true;
                }
            }
            // Bisect toward an interior domain boundary between `undef_x` and `def_x`.
            let (mut u, mut d) = (undef_x, def_x);
            let mut early_mag = def_y.abs();
            let mut mid_mag = def_y.abs();
            let mut last_mag = def_y.abs();
            let mut hits = 0_usize;
            for _ in 0..24 {
                let mid = 0.5 * u + 0.5 * d;
                if let Some(ym) = eval_at(mid) {
                    d = mid;
                    last_mag = ym.abs();
                    hits += 1;
                    if hits == 2 {
                        early_mag = early_mag.max(last_mag);
                    }
                    if hits == 6 {
                        mid_mag = mid_mag.max(last_mag);
                    }
                } else {
                    u = mid;
                }
            }
            hits >= 6 && last_mag > 10.0 * early_mag.max(f64::MIN_POSITIVE) && last_mag > 4.0 * mid_mag.max(f64::MIN_POSITIVE)
        };
        if first_idx > 0
            && let (Some(&(ux, _)), Some(&(dx, Some(dy)))) = (samples.get(first_idx - 1), samples.get(first_idx))
            && has_edge_asymptote(ux, dx, dy)
        {
            return UserExprDomainProbe::Discontinuous;
        }
        if last_idx + 1 < samples.len()
            && let (Some(&(dx, Some(dy))), Some(&(ux, _))) = (samples.get(last_idx), samples.get(last_idx + 1))
            && has_edge_asymptote(ux, dx, dy)
        {
            return UserExprDomainProbe::Discontinuous;
        }

        let defined: Vec<(f64, f64)> = samples.get(first_idx..=last_idx).unwrap_or(&[]).iter().filter_map(|&(x, y)| y.map(|v| (x, v))).collect();
        if samples_contain_pole(&defined, &mut eval_at) {
            return UserExprDomainProbe::Discontinuous;
        }
        let def_lo = defined.first().map_or(lo, |p| p.0);
        let def_hi = defined.last().map_or(hi, |p| p.0);
        UserExprDomainProbe::DefinedSpan { lo: def_lo, hi: def_hi }
    }

    pub(super) fn transform_interval(
        &self,
        a: f64,
        b: f64,
        center: Option<f64>,
        loc: RowTransformLoc<'_>,
        info: Option<&InfoSheet>,
        rng_counter: &mut u64,
    ) -> IntervalImage {
        let (lo_in, hi_in) = if a <= b { (a, b) } else { (b, a) };
        match self {
            Self::Preset(p) => eval_preset_interval(*p, lo_in, hi_in),
            Self::HanesWoolfY => {
                if lo_in <= 0.0 && hi_in >= 0.0 {
                    IntervalImage::Discontinuous
                } else {
                    self.eval_monotone_endpoints(lo_in, hi_in, loc, info, rng_counter)
                }
            }
            Self::HillY { y_max } => {
                if lo_in <= 0.0 || hi_in >= *y_max {
                    IntervalImage::Discontinuous
                } else {
                    self.eval_monotone_endpoints(lo_in, hi_in, loc, info, rng_counter)
                }
            }
            Self::UserExpr(expr) => {
                let mut c_copy = *rng_counter;
                eval_sampled_interval(lo_in, hi_in, center, |v| eval_user_expr(expr, v, loc.x_val, loc.is_x_axis, loc.row_idx, info, &mut c_copy))
            }
            _ => self.eval_monotone_endpoints(lo_in, hi_in, loc, info, rng_counter),
        }
    }

    fn eval_monotone_endpoints(&self, a: f64, b: f64, loc: RowTransformLoc<'_>, info: Option<&InfoSheet>, rng_counter: &mut u64) -> IntervalImage {
        let fa = self.eval(a, loc.x_val, loc.is_x_axis, loc.row_idx, info, rng_counter);
        let fb = self.eval(b, loc.x_val, loc.is_x_axis, loc.row_idx, info, rng_counter);
        match (fa, fb) {
            (Some(va), Some(vb)) if va > vb => IntervalImage::Bounded { lo: vb, hi: va, reversed: true, crossed_turning_point: false },
            (Some(va), Some(vb)) => IntervalImage::Bounded { lo: va, hi: vb, reversed: false, crossed_turning_point: false },
            _ => IntervalImage::Discontinuous,
        }
    }
}

pub(super) fn eval_user_expr(
    expr: &Expr,
    v: f64,
    x_ctx: Option<f64>,
    is_x_axis: bool,
    row_idx: usize,
    info: Option<&InfoSheet>,
    rng_counter: &mut u64,
) -> Option<f64> {
    let mut bindings = Vec::with_capacity(6);
    if is_x_axis {
        bindings.push(("x", v));
        bindings.push(("val", v));
        bindings.push(("v", v));
    } else {
        bindings.push(("y", v));
        bindings.push(("val", v));
        bindings.push(("v", v));
        if let Some(xv) = x_ctx {
            bindings.push(("x", xv));
        }
    }
    #[allow(clippy::cast_precision_loss)]
    {
        bindings.push(("$row", row_idx.saturating_add(1) as f64));
        bindings.push(("$index", row_idx as f64));
    }
    let env = ScalarEnv::new(bindings, info);
    eval_scalar_expr_with_rng(expr, &env, rng_counter).ok()?.as_finite_f64()
}

pub(super) struct MathColumnEnv<'a> {
    pub(super) vals: &'a [Option<f64>],
    pub(super) x_vals: Option<&'a [Option<f64>]>,
    pub(super) is_x_axis: bool,
    pub(super) info: Option<&'a InfoSheet>,
}

impl FormulaContext for MathColumnEnv<'_> {
    fn row_count(&self) -> usize {
        self.vals.len()
    }

    fn resolve_column_index(&self, name: &str) -> Option<usize> {
        let needle = name.trim();
        if self.is_x_axis {
            (needle.eq_ignore_ascii_case("x") || needle.eq_ignore_ascii_case("val") || needle.eq_ignore_ascii_case("v")).then_some(0)
        } else if needle.eq_ignore_ascii_case("y") || needle.eq_ignore_ascii_case("val") || needle.eq_ignore_ascii_case("v") {
            Some(0)
        } else if needle.eq_ignore_ascii_case("x") && self.x_vals.is_some() {
            Some(1)
        } else {
            None
        }
    }

    fn column_count(&self) -> usize {
        if !self.is_x_axis && self.x_vals.is_some() { 2 } else { 1 }
    }

    fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
        match col_idx {
            0 => Some(self.vals.iter().map(|v| v.map_or(FormulaValue::Missing, FormulaValue::from_f64)).collect()),
            1 if !self.is_x_axis => self.x_vals.map(|xs| xs.iter().map(|v| v.map_or(FormulaValue::Missing, FormulaValue::from_f64)).collect()),
            _ => None,
        }
    }

    fn resolve_x_column(&self) -> Option<Vec<FormulaValue>> {
        if self.is_x_axis { self.column_values(0) } else { self.column_values(1) }
    }

    fn resolve_info_constant(&self, name: &str) -> Option<FormulaValue> {
        ScalarEnv::new(Vec::new(), self.info).resolve_info_constant(name)
    }
}
