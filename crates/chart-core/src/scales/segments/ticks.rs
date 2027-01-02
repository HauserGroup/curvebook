use curvebook_doc::AxisSegment;
use curvebook_math::{AxisScale, LogitDomain, SafeClamp};

use super::super::mapping::{scale_inverse, scale_transform};
use super::super::ticks::{clean_zero, nice_linear_step};
use super::super::{LOG_POSITIVE_FLOOR_DEFAULT, MIN_FINITE_AXIS_SPAN};
use super::build::{linear_constant_pad, prob_auto_domain_max, prob_auto_domain_min, sample_default_domain};

/// Target major tick count for a linear axis segment spanning `span_pt` points.
#[must_use]
pub(in crate::scales) fn target_major_ticks_for_span(span_pt: f64) -> usize {
    let span = if span_pt.is_finite() { span_pt.abs().max(1.0) } else { 1.0 };
    ((span / 54.0).round() as usize).clamp_or_lo(3, 9)
}

/// Return the immediately smaller `{1, 2, 5} × 10^k` nice linear step below `step`.
#[must_use]
pub(in crate::scales) fn prev_nice_linear_step(step: f64) -> f64 {
    if !step.is_finite() || step <= 0.0 {
        return step;
    }
    let exp = step.log10().floor();
    let base = 10.0_f64.powf(exp);
    if !base.is_finite() || base <= 0.0 {
        return step;
    }
    let frac = step / base;
    let prev = if frac <= 1.25 {
        0.5 * base
    } else if frac <= 2.5 {
        1.0 * base
    } else if frac <= 6.0 {
        2.0 * base
    } else {
        5.0 * base
    };
    if prev.is_finite() && prev > 0.0 { prev } else { step }
}

pub(super) fn log_auto_domain_min(raw_min: f64, scale: AxisScale) -> f64 {
    let candidate = match scale {
        AxisScale::Log10 => 10.0_f64.powf(raw_min.log10().floor()),
        AxisScale::Log2 => 2.0_f64.powf(raw_min.log2().floor()),
        AxisScale::Ln => (raw_min.ln() - 0.15).exp(),
        _ => raw_min,
    };
    if candidate.is_finite() && candidate > 0.0 && scale_transform(scale, candidate).is_some() { candidate.min(raw_min) } else { raw_min }
}

/// Explicit autoranging headroom policy (`R20.5`).
///
/// Governs automatic upper-bound headroom on segments whose `max` is `None` (`auto_range == true`).
/// Segments with explicit manual bounds (`AxisSegment::min = Some(_)` or `max = Some(_)`) are
/// **never** modified by this policy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoRangeHeadroomPolicy {
    /// Base linear headroom fraction added above `raw_max` before nice-step snapping (`0.08`).
    pub base_linear_headroom_frac: f64,
    /// Default extra top headroom fraction applied to XY Y-axes (`0.05`).
    pub default_xy_top_headroom_frac: f64,
    /// Upper clamp on caller-supplied `top_headroom_frac` to prevent non-finite or extreme blowout (`1.0`).
    pub max_extra_headroom_frac: f64,
    /// When `true`, strictly negative linear data (`raw_max < 0.0`, `raw_min < raw_max`) clamps
    /// its top-headroom padded upper bound at `0.0` instead of overshooting into positive space.
    pub clamp_negative_max_at_zero: bool,
    /// When `true`, non-negative linear data (`raw_min >= 0.0`, `raw_min < raw_max`) with default
    /// `autolimit_margin` (`None`) clamps its lower padded bound at `0.0` instead of overshooting
    /// into negative space.
    pub clamp_positive_min_at_zero: bool,
}

/// Canonical `R20.5` autoranging headroom policy for `curvebook-chart`.
pub const DEFAULT_AUTORANGE_HEADROOM: AutoRangeHeadroomPolicy = AutoRangeHeadroomPolicy {
    base_linear_headroom_frac: 0.08,
    default_xy_top_headroom_frac: 0.05,
    max_extra_headroom_frac: 1.0,
    clamp_negative_max_at_zero: true,
    clamp_positive_min_at_zero: true,
};

/// Returns `true` when `seg` has at least one explicit manual bound (`auto_range == false` on
/// lower, upper, or both ends).
#[must_use]
pub const fn segment_has_manual_limits(seg: &AxisSegment) -> bool {
    seg.min.is_some() || seg.max.is_some()
}

/// Returns `true` when both ends of `seg` are automatic (`min.is_none() && max.is_none()`).
#[must_use]
pub const fn segment_is_auto_range(seg: &AxisSegment) -> bool {
    seg.min.is_none() && seg.max.is_none()
}

fn sanitize_top_headroom_frac(top_headroom_frac: f64) -> f64 {
    if top_headroom_frac.is_finite() { top_headroom_frac.clamp_or_lo(0.0, DEFAULT_AUTORANGE_HEADROOM.max_extra_headroom_frac) } else { 0.0 }
}

pub(super) fn sanitize_autolimit_margin(margin: Option<(f64, f64)>) -> Option<(f64, f64)> {
    let (lo, hi) = margin?;
    if !lo.is_finite() || !hi.is_finite() || lo < 0.0 || hi < 0.0 {
        return None;
    }
    Some((lo.clamp_or_lo(0.0, 2.0), hi.clamp_or_lo(0.0, 2.0)))
}

pub(super) fn log_auto_domain_max(raw_max: f64, scale: AxisScale, top_headroom_frac: f64) -> f64 {
    let headroom = sanitize_top_headroom_frac(top_headroom_frac);
    let padded = raw_max * (1.0 + headroom);
    let candidate = match scale {
        AxisScale::Log10 if padded.is_finite() => 10.0_f64.powf(padded.log10().ceil()),
        AxisScale::Log2 if padded.is_finite() => 2.0_f64.powf(padded.log2().ceil()),
        AxisScale::Ln => (raw_max.ln() + 0.15 + headroom).exp(),
        _ => f64::INFINITY,
    };
    if candidate.is_finite() && candidate > 0.0 && scale_transform(scale, candidate).is_some() {
        candidate.max(raw_max)
    } else if padded.is_finite() && padded > 0.0 && scale_transform(scale, padded).is_some() {
        padded.max(raw_max)
    } else {
        f64::MAX
    }
}

fn symmetric_scale_pad_bound(target: f64, other: f64, scale: AxisScale, frac: f64, is_upper: bool) -> f64 {
    if let (Some(t_target), Some(t_other)) = (scale_transform(scale, target), scale_transform(scale, other)) {
        let t_span = (t_target - t_other).abs().max(0.25);
        let t_padded = if is_upper { t_target + frac * t_span } else { t_target - frac * t_span };
        if let Some(inv) = scale_inverse(scale, t_padded)
            && inv.is_finite()
        {
            return clean_zero(inv);
        }
    }
    clean_zero(target)
}

pub(super) fn sample_auto_domain_min(
    valid: &[f64],
    scale: AxisScale,
    include_zero_if_linear: bool,
    autolimit_margin: Option<(f64, f64)>,
    clamp_positive_min_at_zero: bool,
) -> f64 {
    let raw_min = valid.iter().copied().fold(f64::INFINITY, f64::min);
    let raw_max = valid.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !raw_min.is_finite() {
        return sample_default_domain(scale).0;
    }
    let lo_margin = sanitize_autolimit_margin(autolimit_margin).map(|(l, _)| l);
    match scale {
        AxisScale::Linear => {
            let base = if include_zero_if_linear && raw_min > 0.0 { 0.0 } else { raw_min };
            if base == 0.0 && lo_margin == Some(0.0) {
                return 0.0;
            }
            let raw_span = raw_max - base;
            let eff_margin = lo_margin.unwrap_or(if !include_zero_if_linear || base < 0.0 { 0.06 } else { 0.0 });
            let clamp_pos_to_zero = DEFAULT_AUTORANGE_HEADROOM.clamp_positive_min_at_zero
                && clamp_positive_min_at_zero
                && raw_min >= 0.0
                && raw_min < raw_max
                && lo_margin.is_none();
            let (step, padded_base) = if raw_span.is_finite() {
                let max_mag = raw_max.abs().max(base.abs());
                let span = if raw_span <= 16.0 * f64::EPSILON * max_mag { base.abs() * 0.1 } else { raw_span };
                let safe_span = if span.is_finite() && span > MIN_FINITE_AXIS_SPAN { span } else { 1.0 };
                let adj = if eff_margin > 0.0 {
                    let b = base - eff_margin * safe_span;
                    let clamped = if clamp_pos_to_zero && b < 0.0 { 0.0 } else { b };
                    if clamped.is_finite() { clamped } else { base }
                } else {
                    base
                };
                (nice_linear_step(safe_span / 5.0), adj)
            } else {
                let half_span = (0.5 * raw_max - 0.5 * base).max(MIN_FINITE_AXIS_SPAN);
                let half_step = nice_linear_step(half_span / 5.0);
                let full_step = if (2.0 * half_step).is_finite() { 2.0 * half_step } else { half_span };
                let adj = if eff_margin > 0.0 {
                    let b = base - (2.0 * eff_margin) * half_span;
                    let clamped = if clamp_pos_to_zero && b < 0.0 { 0.0 } else { b };
                    if clamped.is_finite() { clamped } else { base }
                } else {
                    base
                };
                (full_step, adj)
            };
            let snapped = (padded_base / step).floor() * step;
            let out = if snapped.is_finite() { snapped } else { base };
            if (lo_margin == Some(0.0) || clamp_pos_to_zero) && base >= 0.0 && out < 0.0 { 0.0 } else { clean_zero(out) }
        }
        AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => {
            if include_zero_if_linear && raw_min >= 0.0 {
                return 0.0;
            }
            let eff_margin = lo_margin.unwrap_or(if raw_min == 0.0 && raw_max > 0.0 { 0.0 } else { 0.05 });
            if eff_margin == 0.0 {
                return clean_zero(raw_min);
            }
            symmetric_scale_pad_bound(raw_min, raw_max, scale, eff_margin, false)
        }
        AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln => log_auto_domain_min(raw_min, scale),
        AxisScale::Logit(LogitDomain::Percent) | AxisScale::Probit => prob_auto_domain_min(raw_min, 100.0, scale),
        AxisScale::Logit(LogitDomain::Proportion) => prob_auto_domain_min(raw_min, 1.0, scale),
        AxisScale::Reciprocal => {
            if raw_min > 0.0 {
                let padded = raw_min * 0.85;
                if padded > 0.0 { padded } else { raw_min }
            } else {
                let padded = raw_min * 1.15;
                if padded.is_finite() { padded } else { raw_min }
            }
        }
    }
}

pub(super) fn sample_auto_domain_max(valid: &[f64], scale: AxisScale, top_headroom_frac: f64, autolimit_margin: Option<(f64, f64)>) -> f64 {
    let raw_min = valid.iter().copied().fold(f64::INFINITY, f64::min);
    let raw_max = valid.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !raw_max.is_finite() {
        return sample_default_domain(scale).1;
    }
    let hi_margin = sanitize_autolimit_margin(autolimit_margin).map(|(_, h)| h);
    match scale {
        AxisScale::Linear => {
            if raw_max == 0.0 && hi_margin == Some(0.0) {
                return 0.0;
            }
            let raw_span = raw_max - raw_min;
            let headroom =
                hi_margin.unwrap_or_else(|| DEFAULT_AUTORANGE_HEADROOM.base_linear_headroom_frac + sanitize_top_headroom_frac(top_headroom_frac));
            let clamp_neg_to_zero = DEFAULT_AUTORANGE_HEADROOM.clamp_negative_max_at_zero && raw_max < 0.0 && raw_min < raw_max;
            let (step, padded) = if raw_span.is_finite() {
                let max_mag = raw_max.abs().max(raw_min.abs());
                let span = if raw_span <= 16.0 * f64::EPSILON * max_mag { raw_max.abs() * 0.1 } else { raw_span };
                let safe_span = if span.is_finite() && span > MIN_FINITE_AXIS_SPAN { span } else { 1.0 };
                let p = raw_max + safe_span * headroom;
                let clamped = if clamp_neg_to_zero && p > 0.0 { 0.0 } else { p };
                (nice_linear_step(safe_span / 5.0), if clamped.is_finite() { clamped } else { raw_max })
            } else {
                let half_span = (0.5 * raw_max - 0.5 * raw_min).max(MIN_FINITE_AXIS_SPAN);
                let half_step = nice_linear_step(half_span / 5.0);
                let full_step = if (2.0 * half_step).is_finite() { 2.0 * half_step } else { half_span };
                let p = raw_max + 2.0 * half_span * headroom;
                let clamped = if clamp_neg_to_zero && p > 0.0 { 0.0 } else { p };
                (full_step, if clamped.is_finite() { clamped } else { raw_max })
            };
            let snapped = (padded / step).ceil() * step;
            clean_zero(if snapped.is_finite() { snapped } else { raw_max })
        }
        AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => {
            let eff_margin = hi_margin.unwrap_or_else(|| 0.05 + sanitize_top_headroom_frac(top_headroom_frac));
            if eff_margin == 0.0 {
                return clean_zero(raw_max);
            }
            symmetric_scale_pad_bound(raw_max, raw_min, scale, eff_margin, true)
        }
        AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln => log_auto_domain_max(raw_max, scale, hi_margin.unwrap_or(top_headroom_frac)),
        AxisScale::Logit(LogitDomain::Percent) | AxisScale::Probit => prob_auto_domain_max(raw_max, 100.0, scale),
        AxisScale::Logit(LogitDomain::Proportion) => prob_auto_domain_max(raw_max, 1.0, scale),
        AxisScale::Reciprocal => {
            if raw_max > 0.0 {
                let padded = raw_max * 1.15;
                if padded.is_finite() { padded } else { raw_max }
            } else {
                let padded = raw_max * 0.85;
                if padded < 0.0 { padded } else { raw_max }
            }
        }
    }
}

pub(super) fn compute_nice_bounds_for_scale(lo: f64, hi: f64, scale: AxisScale) -> (f64, f64) {
    match scale {
        AxisScale::Linear => nice_linear_bounds(lo, hi),
        AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => {
            if !lo.is_finite() || !hi.is_finite() {
                return sample_default_domain(scale);
            }
            let (a, b) = (lo.min(hi), lo.max(hi));
            if (b - a).abs() <= MIN_FINITE_AXIS_SPAN {
                let pad = linear_constant_pad(a);
                let out_lo = if (a - pad).is_finite() { a - pad } else { -f64::MAX };
                let out_hi = if (b + pad).is_finite() { b + pad } else { f64::MAX };
                return (clean_zero(out_lo), clean_zero(out_hi));
            }
            let out_lo = if a == 0.0 { 0.0 } else { clean_zero(a) };
            let out_hi = if b == 0.0 { 0.0 } else { clean_zero(b) };
            (out_lo, out_hi)
        }
        AxisScale::Log10 => nice_log_bounds(lo, hi, 10.0, scale),
        AxisScale::Log2 => nice_log_bounds(lo, hi, 2.0, scale),
        AxisScale::Ln => nice_log_bounds(lo, hi, std::f64::consts::E, scale),
        AxisScale::Logit(LogitDomain::Proportion) => {
            let auto_lo = if lo > 0.0 && lo < 1.0 { prob_auto_domain_min(lo, 1.0, scale) } else { 0.05 };
            let auto_hi = if hi > 0.0 && hi < 1.0 { prob_auto_domain_max(hi, 1.0, scale) } else { 0.95 };
            if auto_lo < auto_hi && scale_transform(scale, auto_lo).is_some() && scale_transform(scale, auto_hi).is_some() {
                (auto_lo, auto_hi)
            } else {
                (0.05, 0.95)
            }
        }
        AxisScale::Logit(LogitDomain::Percent) | AxisScale::Probit => {
            let auto_lo = if lo > 0.0 && lo < 100.0 { prob_auto_domain_min(lo, 100.0, scale) } else { 1.0 };
            let auto_hi = if hi > 0.0 && hi < 100.0 { prob_auto_domain_max(hi, 100.0, scale) } else { 99.0 };
            if auto_lo < auto_hi && scale_transform(scale, auto_lo).is_some() && scale_transform(scale, auto_hi).is_some() {
                (auto_lo, auto_hi)
            } else {
                (1.0, 99.0)
            }
        }
        AxisScale::Reciprocal => {
            if lo > 0.0 && hi > 0.0 {
                (lo, if hi > lo { hi } else { lo * 10.0 })
            } else if lo < 0.0 && hi < 0.0 {
                (lo, if hi > lo { hi } else { lo * 0.1 })
            } else {
                (1.0, 10.0)
            }
        }
    }
}

pub(in crate::scales) fn nice_linear_bounds(lo: f64, hi: f64) -> (f64, f64) {
    let span = hi - lo;
    if span.is_finite() {
        if span.abs() <= MIN_FINITE_AXIS_SPAN {
            let pad = linear_constant_pad(lo);
            let new_lo = if (lo - pad).is_finite() { lo - pad } else { -f64::MAX };
            let new_hi = if (hi + pad).is_finite() { hi + pad } else { f64::MAX };
            return (new_lo, new_hi);
        }
        let step = nice_linear_step(span / 5.0);
        let nice_lo = if lo >= 0.0 && lo <= step { 0.0 } else { (lo / step).floor() * step };
        let nice_hi = (hi / step).ceil() * step;
        let out_hi = if nice_hi.is_finite() { nice_hi } else { hi };
        let out_lo = if nice_lo.is_finite() { nice_lo } else { lo };
        (clean_zero(out_lo), clean_zero(out_hi))
    } else {
        let half_span = 0.5 * hi - 0.5 * lo;
        let half_step = nice_linear_step(half_span / 5.0);
        let step = if (2.0 * half_step).is_finite() { 2.0 * half_step } else { half_span };
        let nice_lo = (lo / step).floor() * step;
        let nice_hi = (hi / step).ceil() * step;
        let out_lo = if nice_lo.is_finite() { nice_lo } else { lo };
        let out_hi = if nice_hi.is_finite() { nice_hi } else { hi };
        (clean_zero(out_lo), clean_zero(out_hi))
    }
}

fn nice_log_bounds(lo: f64, hi: f64, base: f64, scale: AxisScale) -> (f64, f64) {
    let safe_lo = if lo > 0.0 && lo.is_finite() && scale_transform(scale, lo).is_some() {
        lo
    } else if hi > 0.0 && hi.is_finite() && scale_transform(scale, hi * 0.01).is_some() {
        hi * 0.01
    } else {
        1.0
    };
    let safe_hi = if hi > safe_lo && hi.is_finite() && scale_transform(scale, hi).is_some() { hi } else { safe_lo * base };
    let out_lo = log_auto_domain_min(safe_lo, scale);
    let out_hi = log_auto_domain_max(safe_hi, scale, 0.0);
    if out_lo.is_finite() && out_hi.is_finite() && out_lo < out_hi { (out_lo, out_hi) } else { (safe_lo, safe_hi.max(safe_lo * base)) }
}

pub(super) fn extend_upper_bound(lo: f64, scale: AxisScale) -> f64 {
    match scale {
        AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln => {
            if lo > 0.0 && lo.is_finite() {
                let mult = if matches!(scale, AxisScale::Log10) { 10.0 } else { 2.0 };
                let scaled = lo * mult;
                if scaled.is_finite() && scaled > lo {
                    return scaled;
                }
                let fallback = lo * 2.0;
                if fallback.is_finite() && fallback > lo { fallback } else { f64::MAX }
            } else {
                LOG_POSITIVE_FLOOR_DEFAULT * 10.0
            }
        }
        AxisScale::Logit(LogitDomain::Proportion) => prob_auto_domain_max(lo, 1.0, scale),
        AxisScale::Logit(LogitDomain::Percent) | AxisScale::Probit => prob_auto_domain_max(lo, 100.0, scale),
        AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => {
            let cand = lo + linear_constant_pad(lo);
            if cand.is_finite() { cand } else { f64::MAX }
        }
        AxisScale::Reciprocal => {
            if lo < 0.0 {
                lo * 0.5
            } else {
                let cand = lo + lo.abs().max(1.0);
                if cand.is_finite() { cand } else { f64::MAX }
            }
        }
    }
}

pub(super) fn extend_lower_bound(hi: f64, scale: AxisScale) -> f64 {
    match scale {
        AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln => {
            if hi > 0.0 && hi.is_finite() {
                let factor = if matches!(scale, AxisScale::Log10) { 0.1 } else { 0.5 };
                for mult in [factor, 0.5] {
                    let cand = hi * mult;
                    if cand > 0.0 && cand < hi && scale_transform(scale, cand).is_some() {
                        return cand;
                    }
                }
                hi
            } else {
                LOG_POSITIVE_FLOOR_DEFAULT
            }
        }
        AxisScale::Logit(LogitDomain::Proportion) => prob_auto_domain_min(hi, 1.0, scale),
        AxisScale::Logit(LogitDomain::Percent) | AxisScale::Probit => prob_auto_domain_min(hi, 100.0, scale),
        AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => {
            let cand = hi - linear_constant_pad(hi);
            if cand.is_finite() { cand } else { -f64::MAX }
        }
        AxisScale::Reciprocal => {
            if hi < 0.0 {
                let cand = hi * 2.0;
                if cand.is_finite() { cand } else { -f64::MAX }
            } else {
                let cand = hi * 0.5;
                if cand > 0.0 && cand < hi && scale_transform(scale, cand).is_some() { cand } else { hi }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{AxisSegment, AxisSpec};
    use curvebook_math::AxisScale;
    use proptest::prelude::*;

    use super::{nice_log_bounds, prev_nice_linear_step, sample_auto_domain_min, segment_has_manual_limits};
    use crate::scales::segments::{AxisOrientation, ResolvedAxis};
    use crate::scales::ticks::compute_segment_tick_values_with_step;

    #[test]
    fn segment_has_manual_limits_reflects_min_or_max_presence() {
        let mut seg = AxisSegment { min: None, max: None, ..AxisSegment::default() };
        assert!(!segment_has_manual_limits(&seg));

        seg.min = Some(1.0);
        assert!(segment_has_manual_limits(&seg));

        seg.min = None;
        seg.max = Some(10.0);
        assert!(segment_has_manual_limits(&seg));

        seg.min = Some(1.0);
        assert!(segment_has_manual_limits(&seg));
    }

    #[test]
    fn nice_log_bounds_snaps_positive_and_repairs_nonpositive_inputs() {
        let (lo, hi) = nice_log_bounds(3.0, 70.0, 10.0, AxisScale::Log10);
        assert!((lo - 1.0).abs() < 1e-12 && (hi - 100.0).abs() < 1e-12, "got ({lo}, {hi})");

        let (lo2, hi2) = nice_log_bounds(1.5, 6.0, 2.0, AxisScale::Log2);
        assert!(lo2 > 0.0 && lo2 <= 1.5 && hi2 >= 6.0 && lo2 < hi2, "got ({lo2}, {hi2})");

        let (lo_rep, hi_rep) = nice_log_bounds(-5.0, 50.0, 10.0, AxisScale::Log10);
        assert!(lo_rep > 0.0 && hi_rep >= 50.0 && lo_rep < hi_rep, "got ({lo_rep}, {hi_rep})");

        let (lo_fb, hi_fb) = nice_log_bounds(-5.0, -1.0, 10.0, AxisScale::Log10);
        assert!((lo_fb - 1.0).abs() < 1e-12 && (hi_fb - 10.0).abs() < 1e-12, "got ({lo_fb}, {hi_fb})");
    }

    #[test]
    fn positive_dose_response_y_domain_clamps_to_zero_with_aligned_major_ticks() {
        let spec = AxisSpec::linear("Normalized Signal (%)");
        for span_pt in [180.0_f64, 224.0, 304.0] {
            let mut w = Vec::new();
            let resolved = ResolvedAxis::resolve_from_samples(&spec, AxisOrientation::Vertical, (span_pt, 0.0), &[2.68, 101.42], false, 0.05, &mut w);
            let seg = &resolved.segments[0];
            assert_eq!(seg.domain_min, 0.0, "span_pt={span_pt}: non-negative data must not push min below 0");
            assert_eq!(seg.domain_max, 120.0, "span_pt={span_pt}: expected upper bound 120.0");
            let (majors, _, step) = compute_segment_tick_values_with_step(seg, None, false, &mut w);
            assert_eq!(step, Some(20.0), "span_pt={span_pt}: expected major step 20.0, got {step:?}");
            assert_eq!(majors, vec![0.0, 20.0, 40.0, 60.0, 80.0, 100.0, 120.0], "span_pt={span_pt}");
        }
        assert_eq!(prev_nice_linear_step(50.0), 20.0);
        assert_eq!(prev_nice_linear_step(20.0), 10.0);
        assert_eq!(prev_nice_linear_step(10.0), 5.0);
    }

    #[test]
    fn offset_linear_data_does_not_inflate_span_by_ten_percent_of_offset() {
        // F49: 1e12 + {0, 1, 2} has genuine span 2.0 and must not be inflated to ~1e11.
        let vals = [1e12, 1e12 + 1.0, 1e12 + 2.0];
        let dmin = sample_auto_domain_min(&vals, AxisScale::Linear, false, None, true);
        let dmax = super::sample_auto_domain_max(&vals, AxisScale::Linear, 0.0, None);
        assert!(dmin <= 1e12 && dmax >= 1e12 + 2.0, "got [{dmin}, {dmax}]");
        assert!(dmax - dmin <= 10.0, "offset span over-inflated: [{dmin}, {dmax}] (span={})", dmax - dmin);

        // Truly constant and 1-ULP-constant data still expand to a non-degenerate span.
        let cmin = sample_auto_domain_min(&[0.3, 0.1 + 0.2], AxisScale::Linear, false, None, true);
        let cmax = super::sample_auto_domain_max(&[0.3, 0.1 + 0.2], AxisScale::Linear, 0.0, None);
        assert!(cmax > cmin && cmin < 0.3 && cmax > 0.3, "constant expansion failed: [{cmin}, {cmax}]");
    }

    proptest! {
        #[test]
        fn prop_nonnegative_linear_data_never_autoranges_negative(
            lo in 0.0_f64..1e6,
            delta in 1e-4_f64..1e6,
        ) {
            let hi = lo + delta;
            let dmin = sample_auto_domain_min(&[lo, hi], AxisScale::Linear, false, None, true);
            prop_assert!(dmin.is_finite() && dmin >= 0.0 && dmin <= lo, "lo={lo}, hi={hi}, dmin={dmin}");
        }

        #[test]
        fn prop_linear_autorange_ticks_avoid_unaligned_double_overhangs(
            lo in -1e4_f64..1e4,
            delta in 1e-2_f64..1e4,
            span_pt in 120.0_f64..600.0,
        ) {
            let hi = lo + delta;
            let spec = AxisSpec::linear("Y");
            let mut w = Vec::new();
            let resolved = ResolvedAxis::resolve_from_samples(
                &spec,
                AxisOrientation::Vertical,
                (span_pt, 0.0),
                &[lo, hi],
                false,
                0.05,
                &mut w,
            );
            let seg = &resolved.segments[0];
            let (majors, _, step_opt) = compute_segment_tick_values_with_step(seg, None, false, &mut w);
            let step = step_opt.expect("linear step");
            prop_assert!(majors.len() >= 2, "lo={lo}, hi={hi}, span_pt={span_pt}, majors={majors:?}");
            let first = *majors.first().expect("first tick");
            let last = *majors.last().expect("last tick");
            let lo_gap = (first - seg.domain_min).max(0.0);
            let hi_gap = (seg.domain_max - last).max(0.0);
            // Neither end may overhang by a full step, and if prev_step fits <= 9 aligned ticks it must have been chosen.
            prop_assert!(lo_gap < step * (1.0 + 1e-6), "lo overhang {lo_gap} >= step {step}");
            prop_assert!(hi_gap < step * (1.0 + 1e-6), "hi overhang {hi_gap} >= step {step}");
            if lo_gap > 1e-6 * step || hi_gap > 1e-6 * step {
                let prev = prev_nice_linear_step(step);
                let prev_lo_ok = ((seg.domain_min / prev) - (seg.domain_min / prev).round()).abs() <= 1e-6;
                let prev_hi_ok = ((seg.domain_max / prev) - (seg.domain_max / prev).round()).abs() <= 1e-6;
                let prev_count = ((seg.domain_max - seg.domain_min) / prev).round() + 1.0;
                prop_assert!(
                    !(prev_lo_ok && prev_hi_ok && prev_count <= 9.0),
                    "unaligned overhang on [{}, {}] with step={step} when prev={prev} aligns with {prev_count} ticks",
                    seg.domain_min,
                    seg.domain_max,
                );
            }
        }
    }
}
