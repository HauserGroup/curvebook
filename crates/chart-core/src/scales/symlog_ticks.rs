use curvebook_math::{AxisScale, SafeClamp};

use super::super::MAX_TICKS_PER_SEGMENT;
use super::super::segments::ResolvedSegment;
use super::{clean_zero, compute_linear_minors, compute_safe_linear_ticks, warn_interval_ignored};
use crate::scene::ChartWarning;

fn value_within_symlog_bounds(v: f64, lo: f64, hi: f64) -> bool {
    if !v.is_finite() {
        return false;
    }
    let lo_tol = 1e-12 * lo.abs();
    let hi_tol = 1e-12 * hi.abs();
    v >= lo - lo_tol && v <= hi + hi_tol
}

fn symlog_spans_zero(lo: f64, hi: f64, thresh: f64) -> bool {
    let zero_tol = 1e-12 * thresh.min(lo.abs().max(hi.abs()).max(1e-300));
    lo <= zero_tol && hi >= -zero_tol
}

pub(super) fn symlog_or_asinh_major_minor(
    seg: &ResolvedSegment,
    thresh: f64,
    target_major: usize,
    auto_log_minor_ticks: bool,
    warnings: &mut Vec<ChartWarning>,
) -> (Vec<f64>, Vec<f64>, Option<f64>) {
    if !seg.domain_min.is_finite() || !seg.domain_max.is_finite() || !thresh.is_finite() || thresh <= 0.0 {
        return (Vec::new(), Vec::new(), None);
    }
    let lo = seg.domain_min.min(seg.domain_max);
    let hi = seg.domain_min.max(seg.domain_max);
    if lo >= hi {
        return (vec![clean_zero(lo)], Vec::new(), None);
    }

    let span = hi - lo;
    let in_small_core = lo >= -2.0 * thresh && hi <= 2.0 * thresh && span.is_finite();

    if let Some(req) = seg.major_tick_interval.filter(|s| s.is_finite() && *s > 0.0) {
        if in_small_core {
            let (majors, step, _) = compute_safe_linear_ticks(lo, hi, Some(req), target_major, false, warnings);
            let minors = compute_linear_minors(lo, hi, &majors, step, seg.minor_ticks_per_interval);
            return (majors, minors, Some(step));
        }
        let exp_majors = explicit_symlog_decade_ticks(lo, hi, thresh, req);
        if exp_majors.len() >= 2 {
            let allow_auto_minors = auto_log_minor_ticks && seg.auto_log_minor_ticks;
            let decade_count = symlog_exponent_bounds(lo, hi, thresh).map_or(i32::MAX, |(k_base, k_neg_max, k_pos_max, eps)| {
                let base_decade = 10.0_f64.powi(k_base);
                let eff_pos = if hi >= base_decade - eps { k_pos_max } else { k_base - 1 };
                let eff_neg = if lo <= -base_decade + eps { k_neg_max } else { k_base - 1 };
                let pos = if eff_pos >= k_base { eff_pos - k_base + 1 } else { 0 };
                let neg = if eff_neg >= k_base { eff_neg - k_base + 1 } else { 0 };
                pos + neg
            });
            let minors = if matches!(seg.scale, AxisScale::Symlog10 { .. })
                && (req - 1.0).abs() <= 1e-9
                && (allow_auto_minors || seg.minor_ticks_per_interval > 0)
                && decade_count <= 12
            {
                compute_symlog_decade_minors(lo, hi, thresh, &exp_majors)
            } else {
                Vec::new()
            };
            return (exp_majors, minors, None);
        }
        warn_interval_ignored(warnings, req, seg.scale);
    }

    if in_small_core {
        let (majors, step, _) = compute_safe_linear_ticks(lo, hi, None, target_major, seg.legacy_v1_axis_mode, warnings);
        let minors = compute_linear_minors(lo, hi, &majors, step, seg.minor_ticks_per_interval);
        return (majors, minors, Some(step));
    }

    let Some((k_base, k_neg_max, k_pos_max, eps)) = symlog_exponent_bounds(lo, hi, thresh) else {
        return (Vec::new(), Vec::new(), None);
    };
    let base_decade = 10.0_f64.powi(k_base);
    let spans_zero = symlog_spans_zero(lo, hi, thresh);
    let k_pos_max = if hi >= base_decade - eps { k_pos_max } else { k_base - 1 };
    let k_neg_max = if lo <= -base_decade + eps { k_neg_max } else { k_base - 1 };

    let pos_count = if k_pos_max >= k_base { k_pos_max - k_base + 1 } else { 0 };
    let neg_count = if k_neg_max >= k_base { k_neg_max - k_base + 1 } else { 0 };
    let total_decades = pos_count + neg_count + i32::from(spans_zero);

    let max_desired = (target_major.max(9).clamp_or_lo(9, MAX_TICKS_PER_SEGMENT.saturating_sub(2))) as i32;
    let stride = if total_decades > max_desired { ((f64::from(total_decades) / f64::from(max_desired)).ceil() as i32).max(1) } else { 1 };

    let span = SymlogSpan { lo, hi, k_base, k_neg_max, k_pos_max, spans_zero };
    let mut majors = collect_symlog_decades(span, stride);

    if majors.len() < 3 {
        let extra = collect_symlog_subdecade_ticks(span);
        for v in extra {
            if majors.len() >= MAX_TICKS_PER_SEGMENT {
                break;
            }
            if !majors.iter().any(|&m| (m - v).abs() <= eps.max(m.abs() * 1e-9)) {
                majors.push(clean_zero(v));
            }
        }
        majors.sort_by(f64::total_cmp);
    }

    if majors.len() < 2 {
        let (lin_maj, lin_step, _) = compute_safe_linear_ticks(lo, hi, None, 4, seg.legacy_v1_axis_mode, warnings);
        if lin_maj.len() >= 2 {
            return (lin_maj, Vec::new(), Some(lin_step));
        }
    }

    let allow_auto_minors = auto_log_minor_ticks && seg.auto_log_minor_ticks;
    let emit_minors = matches!(seg.scale, AxisScale::Symlog10 { .. })
        && stride == 1
        && (allow_auto_minors || seg.minor_ticks_per_interval > 0)
        && (pos_count + neg_count) <= 12;
    let minors = if emit_minors { compute_symlog_decade_minors(lo, hi, thresh, &majors) } else { Vec::new() };
    (majors, minors, None)
}

#[derive(Clone, Copy)]
struct SymlogSpan {
    lo: f64,
    hi: f64,
    k_base: i32,
    k_neg_max: i32,
    k_pos_max: i32,
    spans_zero: bool,
}

fn collect_symlog_decades(span: SymlogSpan, stride: i32) -> Vec<f64> {
    let SymlogSpan { lo, hi, k_base, k_neg_max, k_pos_max, spans_zero } = span;
    let mut majors = Vec::new();
    if k_neg_max >= k_base {
        let mut ks = Vec::new();
        let mut k = k_base;
        while k <= k_neg_max && ks.len() < MAX_TICKS_PER_SEGMENT {
            ks.push(k);
            let Some(next_k) = k.checked_add(stride) else { break };
            k = next_k;
        }
        for k_val in ks.into_iter().rev() {
            let v = -10.0_f64.powi(k_val);
            if value_within_symlog_bounds(v, lo, hi) {
                majors.push(v);
            }
        }
    }
    if spans_zero && majors.len() < MAX_TICKS_PER_SEGMENT {
        majors.push(0.0);
    }
    if k_pos_max >= k_base {
        let mut k = k_base;
        while k <= k_pos_max && majors.len() < MAX_TICKS_PER_SEGMENT {
            let v = 10.0_f64.powi(k);
            if value_within_symlog_bounds(v, lo, hi) {
                majors.push(v);
            }
            let Some(next_k) = k.checked_add(stride) else { break };
            k = next_k;
        }
    }
    majors
}

fn collect_symlog_subdecade_ticks(span: SymlogSpan) -> Vec<f64> {
    let SymlogSpan { lo, hi, k_base, k_neg_max, k_pos_max, spans_zero } = span;
    let mut out = Vec::new();
    if spans_zero {
        out.push(0.0);
    }
    let k_lo = k_base.saturating_sub(1).max(-300);
    for k in k_lo..=k_neg_max.max(k_base) {
        let base = 10.0_f64.powi(k);
        if !base.is_finite() {
            continue;
        }
        for mult in [5.0, 2.0, 1.0] {
            let v = -(mult * base);
            if value_within_symlog_bounds(v, lo, hi) {
                out.push(v);
            }
        }
    }
    for k in k_lo..=k_pos_max.max(k_base) {
        let base = 10.0_f64.powi(k);
        if !base.is_finite() {
            continue;
        }
        for mult in [1.0, 2.0, 5.0] {
            let v = mult * base;
            if value_within_symlog_bounds(v, lo, hi) {
                out.push(v);
            }
        }
    }
    out
}

fn symlog_exponent_bounds(lo: f64, hi: f64, thresh: f64) -> Option<(i32, i32, i32, f64)> {
    let k_base_f = thresh.log10().ceil();
    if !k_base_f.is_finite() {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    let k_base = k_base_f.clamp_or_lo(-300.0, 300.0) as i32;
    let eps = 1e-9 * lo.abs().max(hi.abs()).max(thresh);
    #[allow(clippy::cast_possible_truncation)]
    let k_pos_max = if hi > 0.0 { (hi.log10() + 1e-9).floor().clamp_or_lo(-300.0, 308.0) as i32 } else { k_base - 1 };
    #[allow(clippy::cast_possible_truncation)]
    let k_neg_max = if lo < 0.0 { (lo.abs().log10() + 1e-9).floor().clamp_or_lo(-300.0, 308.0) as i32 } else { k_base - 1 };
    Some((k_base, k_neg_max, k_pos_max, eps))
}

fn explicit_symlog_decade_ticks(lo: f64, hi: f64, thresh: f64, exp_step: f64) -> Vec<f64> {
    if !exp_step.is_finite() || exp_step < 0.5 || exp_step > 300.0 {
        return Vec::new();
    }
    #[allow(clippy::cast_possible_truncation)]
    let stride = (exp_step.round() as i32).max(1);
    let Some((k_base, k_neg_max, k_pos_max, _eps)) = symlog_exponent_bounds(lo, hi, thresh) else {
        return Vec::new();
    };
    let spans_zero = symlog_spans_zero(lo, hi, thresh);
    collect_symlog_decades(SymlogSpan { lo, hi, k_base, k_neg_max, k_pos_max, spans_zero }, stride)
}

fn compute_symlog_decade_minors(lo: f64, hi: f64, thresh: f64, majors: &[f64]) -> Vec<f64> {
    let mut minors = Vec::new();
    let Some((k_base, k_neg_max, k_pos_max, _eps)) = symlog_exponent_bounds(lo, hi, thresh) else {
        return minors;
    };

    let mut dec = k_neg_max;
    while dec >= k_base && minors.len() < MAX_TICKS_PER_SEGMENT {
        let base = 10.0_f64.powi(dec);
        if base.is_finite() && base > 0.0 {
            for mult in (2_u8..=9).rev() {
                if minors.len() >= MAX_TICKS_PER_SEGMENT {
                    break;
                }
                let v = -f64::from(mult) * base;
                if value_within_symlog_bounds(v, lo, hi) && !majors.iter().any(|&m| (m - v).abs() <= m.abs() * 1e-9) {
                    minors.push(v);
                }
            }
        }
        let Some(prev) = dec.checked_sub(1) else { break };
        dec = prev;
    }

    let mut dec_p = k_base;
    while dec_p <= k_pos_max && minors.len() < MAX_TICKS_PER_SEGMENT {
        let base = 10.0_f64.powi(dec_p);
        if base.is_finite() && base > 0.0 {
            for mult in 2_u8..=9 {
                if minors.len() >= MAX_TICKS_PER_SEGMENT {
                    break;
                }
                let v = f64::from(mult) * base;
                if value_within_symlog_bounds(v, lo, hi) && !majors.iter().any(|&m| (m - v).abs() <= m.abs() * 1e-9) {
                    minors.push(v);
                }
            }
        }
        let Some(next) = dec_p.checked_add(1) else { break };
        dec_p = next;
    }
    minors
}

#[cfg(test)]
mod tests {
    use curvebook_math::AxisScale;

    use crate::scales::{ResolvedSegment, compute_segment_tick_values};

    #[test]
    fn cb_1715_symlog_never_emits_zero_or_ticks_outside_domain_limits() {
        let seg = ResolvedSegment {
            segment_index: 0,
            scale: AxisScale::Symlog10 { linthresh: 1e-4 },
            domain_min: 2e-4,
            domain_max: 1e6,
            length_fraction: 1.0,
            span_start_pt: 200.0,
            span_end_pt: 20.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            auto_log_minor_ticks: true,
            zero_dose_anchor: false,
            legacy_v1_axis_mode: false,
        };
        let mut warnings = Vec::new();
        let (majors, minors) = compute_segment_tick_values(&seg, None, true, &mut warnings);
        assert!(!majors.is_empty());
        for &t in majors.iter().chain(minors.iter()) {
            assert!((2e-4 - 1e-15..=1e6 + 1e-6).contains(&t), "symlog tick {t:e} lies outside [2e-4, 1e6]");
            assert_ne!(t, 0.0, "symlog tick must not include 0 when domain starts at 2e-4");
        }
    }

    #[test]
    fn legacy_symlog_axes_keep_coarse_linear_fallback_ticks() {
        // CB-1416: linear fallbacks refined the step even for `LegacyV1` axes.
        let ticks = |scale, lo: f64, hi: f64, legacy| {
            let seg = ResolvedSegment {
                segment_index: 0,
                scale,
                domain_min: lo,
                domain_max: hi,
                length_fraction: 1.0,
                span_start_pt: 200.0,
                span_end_pt: 20.0,
                major_tick_interval: None,
                minor_ticks_per_interval: 0,
                auto_log_minor_ticks: true,
                zero_dose_anchor: false,
                legacy_v1_axis_mode: legacy,
            };
            compute_segment_tick_values(&seg, None, true, &mut Vec::new()).0
        };
        let linear = |lo, hi, legacy| ticks(AxisScale::Linear, lo, hi, legacy);
        let symlog = |lo, hi, legacy| ticks(AxisScale::Symlog10 { linthresh: 100.0 }, lo, hi, legacy);
        let mut saw_difference = false;
        for (lo, hi) in [(0.0, 15.0), (-15.0, 15.0), (0.0, 30.0), (0.0, 50.0), (-5.0, 25.0), (0.0, 70.0)] {
            assert_eq!(symlog(lo, hi, true), linear(lo, hi, true), "legacy [{lo}, {hi}]");
            assert_eq!(symlog(lo, hi, false), linear(lo, hi, false), "unified [{lo}, {hi}]");
            saw_difference |= symlog(lo, hi, true) != symlog(lo, hi, false);
        }
        assert!(saw_difference, "expected a domain where legacy and unified ticks differ");
    }
}
