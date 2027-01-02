use curvebook_doc::{AxisSegment, AxisSpec};
use curvebook_math::{AxisScale, LogitDomain, SafeClamp};

use super::super::MIN_FINITE_AXIS_SPAN;
use super::super::mapping::{scale_inverse, scale_transform};
use super::super::ticks::{clean_zero, nice_linear_step};
use super::ticks::{
    compute_nice_bounds_for_scale, extend_lower_bound, extend_upper_bound, sample_auto_domain_max, sample_auto_domain_min, sanitize_autolimit_margin,
};
use super::{DomainResolveSource, MAX_SEGMENTS_PER_AXIS};
use crate::scene::ChartWarning;

pub(super) fn resolve_all_segment_domains(
    raw_segments: &[AxisSegment],
    shares: &[f64],
    source: DomainResolveSource<'_>,
    axis_title: &str,
    warnings: &mut Vec<ChartWarning>,
) -> Vec<(f64, f64)> {
    let n = raw_segments.len();
    if n <= 1 {
        let Some(seg) = raw_segments.first() else {
            return Vec::new();
        };
        let domain = match source {
            DomainResolveSource::Bounds { data_bounds, autolimit_margin } => {
                resolve_segment_domain(seg, data_bounds, autolimit_margin, None, axis_title, warnings)
            }
            DomainResolveSource::Samples { data_values, include_zero_if_linear, top_headroom_frac, autolimit_margin, clamp_positive_min_at_zero } => {
                resolve_sample_segment_domain_with_margin(
                    seg,
                    data_values,
                    include_zero_if_linear,
                    top_headroom_frac,
                    autolimit_margin,
                    clamp_positive_min_at_zero,
                    warnings,
                )
            }
        };
        return vec![domain];
    }

    if n >= 2
        && let (Some(seg0), Some(seg1)) = (raw_segments.first(), raw_segments.get(1))
        && seg0.zero_dose_anchor
        && seg0.scale == AxisScale::Linear
        && is_log_like_scale(seg1.scale)
    {
        return resolve_zero_dose_anchor_domains(raw_segments, shares, source, axis_title, warnings);
    }

    let mut exp_mins = Vec::with_capacity(n);
    let mut exp_maxs = Vec::with_capacity(n);
    for seg in raw_segments {
        exp_mins.push(parse_explicit_bound(seg.min, seg.scale, "minimum", warnings));
        exp_maxs.push(parse_explicit_bound(seg.max, seg.scale, "maximum", warnings));
    }

    if exp_mins.iter().zip(&exp_maxs).all(|(lo, hi)| lo.is_some() && hi.is_some()) {
        let mut prev_hi = None;
        let mut out = Vec::with_capacity(n);
        for ((seg, &exp_min), &exp_max) in raw_segments.iter().zip(&exp_mins).zip(&exp_maxs) {
            let domain_spec = SegmentDomainSpec { explicit_min: exp_min, explicit_max: exp_max, axis_title, allow_reversed: false };
            let domain = resolve_segment_domain_with_explicit(seg, &domain_spec, None, prev_hi, warnings);
            prev_hi = Some(domain.1);
            out.push(domain);
        }
        return out;
    }

    let overall = compute_overall_multi_segment_bounds(raw_segments, source, warnings);
    let partitioned = partition_multi_segment_bounds(raw_segments, shares, &exp_mins, &exp_maxs, overall);

    let mut prev_hi = None;
    let mut out = Vec::with_capacity(n);
    for (i, ((seg, &exp_min), &exp_max)) in raw_segments.iter().zip(&exp_mins).zip(&exp_maxs).enumerate() {
        let hint = partitioned.get(i).copied().flatten();
        let domain = resolve_partitioned_segment_domain(seg, exp_min, exp_max, hint, prev_hi, axis_title, warnings);
        prev_hi = Some(domain.1);
        out.push(domain);
    }
    out
}

/// Resolve a broken axis whose `segments[0]` has `zero_dose_anchor == true` and `segments[1]` is
/// log-like (`R33.21`).
///
/// Resolves segments `1..` strictly from positive active values (`v > 0.0`) so `X = 0` never
/// corrupts the logarithmic decade bounds, then sets segment `0` dynamically to `[-h, +h]` with
/// `h = 0.1 * min_pos_x.min(log_lo)` (fallback `0.5` when no positive values exist).
fn resolve_zero_dose_anchor_domains(
    raw_segments: &[AxisSegment],
    shares: &[f64],
    source: DomainResolveSource<'_>,
    axis_title: &str,
    warnings: &mut Vec<ChartWarning>,
) -> Vec<(f64, f64)> {
    let tail_segments = raw_segments.get(1..).unwrap_or(&[]);
    let tail_shares = shares.get(1..).unwrap_or(&[]);
    let (tail_domains, min_pos_x) = match source {
        DomainResolveSource::Samples { data_values, include_zero_if_linear, top_headroom_frac, autolimit_margin, clamp_positive_min_at_zero } => {
            let pos_vals: Vec<f64> = data_values.iter().copied().filter(|&v| v.is_finite() && v > 0.0).collect();
            let min_pos = pos_vals.iter().copied().fold(f64::INFINITY, f64::min);
            let pos_source = DomainResolveSource::Samples {
                data_values: &pos_vals,
                include_zero_if_linear,
                top_headroom_frac,
                autolimit_margin,
                clamp_positive_min_at_zero,
            };
            let resolved_tail = resolve_all_segment_domains(tail_segments, tail_shares, pos_source, axis_title, warnings);
            (resolved_tail, min_pos)
        }
        DomainResolveSource::Bounds { data_bounds, autolimit_margin } => {
            let (pos_bounds, min_pos) = match data_bounds {
                Some((d_lo, d_hi)) if d_lo.is_finite() && d_hi.is_finite() => {
                    let lo = d_lo.min(d_hi);
                    let hi = d_lo.max(d_hi);
                    if lo > 0.0 {
                        (Some((lo, hi)), lo)
                    } else if hi > 0.0 {
                        (Some((hi * 0.01, hi)), f64::INFINITY)
                    } else {
                        (None, f64::INFINITY)
                    }
                }
                _ => (None, f64::INFINITY),
            };
            let pos_source = DomainResolveSource::Bounds { data_bounds: pos_bounds, autolimit_margin };
            let resolved_tail = resolve_all_segment_domains(tail_segments, tail_shares, pos_source, axis_title, warnings);
            (resolved_tail, min_pos)
        }
    };

    let log_lo = tail_domains.first().map_or(f64::INFINITY, |(lo, hi)| lo.min(*hi));
    let h = if min_pos_x.is_finite() && min_pos_x > 0.0 {
        let base = if log_lo.is_finite() && log_lo > 0.0 { min_pos_x.min(log_lo) } else { min_pos_x };
        let scaled = 0.1 * base;
        if scaled.is_finite() && scaled > 0.0 { scaled } else { 0.5 }
    } else if log_lo.is_finite() && log_lo > 0.0 && log_lo <= 0.5 {
        let scaled = 0.1 * log_lo;
        if scaled.is_finite() && scaled > 0.0 { scaled } else { 0.5 }
    } else {
        0.5
    };

    let mut out = Vec::with_capacity(raw_segments.len());
    out.push((-h, h));
    out.extend(tail_domains);
    out
}

fn compute_overall_multi_segment_bounds(
    raw_segments: &[AxisSegment],
    source: DomainResolveSource<'_>,
    warnings: &mut Vec<ChartWarning>,
) -> Option<(f64, f64)> {
    let first_seg = raw_segments.first()?;
    let last_seg = raw_segments.last()?;
    let first_scale = first_seg.scale;
    let last_scale = last_seg.scale;
    match source {
        DomainResolveSource::Bounds { data_bounds, .. } => {
            let (d_lo, d_hi) = data_bounds?;
            if !d_lo.is_finite() || !d_hi.is_finite() {
                return None;
            }
            let (lo_raw, hi_raw) = (d_lo.min(d_hi), d_lo.max(d_hi));
            let (ov_lo, lo_pair_hi) = compute_nice_bounds_for_scale(lo_raw, hi_raw, first_scale);
            let (hi_pair_lo, ov_hi) =
                if last_scale == first_scale { (ov_lo, lo_pair_hi) } else { compute_nice_bounds_for_scale(lo_raw, hi_raw, last_scale) };
            if ov_lo.is_finite() && ov_hi.is_finite() && ov_lo < ov_hi {
                Some((ov_lo, ov_hi))
            } else if hi_pair_lo.is_finite() && ov_hi.is_finite() && hi_pair_lo < ov_hi {
                Some((hi_pair_lo, ov_hi))
            } else {
                Some((ov_lo, lo_pair_hi))
            }
        }
        DomainResolveSource::Samples { data_values, include_zero_if_linear, top_headroom_frac, autolimit_margin, clamp_positive_min_at_zero } => {
            let valid_lo_raw: Vec<f64> =
                data_values.iter().copied().filter(|&v| v.is_finite() && scale_transform(first_scale, v).is_some()).collect();
            let valid_lo = if first_scale == AxisScale::Reciprocal {
                filter_reciprocal_segment_values(first_seg, &valid_lo_raw, warnings)
            } else {
                valid_lo_raw
            };
            let valid_hi_raw: Vec<f64> = if last_scale == first_scale && last_scale != AxisScale::Reciprocal {
                valid_lo.clone()
            } else {
                data_values.iter().copied().filter(|&v| v.is_finite() && scale_transform(last_scale, v).is_some()).collect()
            };
            let valid_hi =
                if last_scale == AxisScale::Reciprocal { filter_reciprocal_segment_values(last_seg, &valid_hi_raw, warnings) } else { valid_hi_raw };
            if valid_lo.is_empty() && valid_hi.is_empty() {
                return None;
            }
            let mut ov_lo = if !valid_lo.is_empty() {
                sample_auto_domain_min(&valid_lo, first_scale, include_zero_if_linear, autolimit_margin, clamp_positive_min_at_zero)
            } else {
                sample_auto_domain_min(&valid_hi, last_scale, include_zero_if_linear, autolimit_margin, clamp_positive_min_at_zero)
            };
            let mut ov_hi = if !valid_hi.is_empty() {
                sample_auto_domain_max(&valid_hi, last_scale, top_headroom_frac, autolimit_margin)
            } else {
                sample_auto_domain_max(&valid_lo, first_scale, top_headroom_frac, autolimit_margin)
            };
            if matches!(first_scale, AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. })
                && include_zero_if_linear
                && ov_lo > 0.0
                && ov_lo <= ov_hi
            {
                ov_lo = 0.0;
            }
            if matches!(last_scale, AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. })
                && include_zero_if_linear
                && ov_hi < 0.0
                && ov_lo <= ov_hi
            {
                ov_hi = 0.0;
            }
            if !ov_lo.is_finite() || !ov_hi.is_finite() || ov_lo >= ov_hi || is_degenerate_domain(ov_lo, ov_hi, first_scale) {
                (ov_lo, ov_hi) = expand_degenerate_domain(ov_lo, first_scale);
            }
            Some((ov_lo, ov_hi))
        }
    }
}

fn interpolate_interior_split(left_v: f64, right_v: f64, frac: f64, common_scale: Option<AxisScale>, rem_count: usize, rem_after: usize) -> f64 {
    if let Some(scale) = common_scale
        && scale != AxisScale::Linear
        && let (Some(tl), Some(tr)) = (scale_transform(scale, left_v), scale_transform(scale, right_v))
        && (tr - tl).abs() > MIN_FINITE_AXIS_SPAN
    {
        let t = tl + frac * (tr - tl);
        if let Some(val) = scale_inverse(scale, t)
            && val.is_finite()
            && val > left_v
            && val < right_v
            && !is_degenerate_domain(left_v, val, scale)
            && !is_degenerate_domain(val, right_v, scale)
        {
            return val;
        }
    }
    let span = right_v - left_v;
    let raw = clean_zero(if span.is_finite() { left_v + frac * span } else { left_v * (1.0 - frac) + right_v * frac });
    if matches!(common_scale, Some(AxisScale::Linear)) && span.is_finite() && span > 0.0 {
        let step = nice_linear_step(span / ((rem_count as f64) * 2.5));
        if step.is_finite() && step > 0.0 {
            let snapped = clean_zero((raw / step).round() * step);
            let min_margin = span * 0.03;
            let right_guard = right_v - (rem_after as f64) * min_margin;
            if snapped.is_finite() && snapped > left_v + min_margin && snapped < right_guard {
                return snapped;
            }
        }
    }
    if raw.is_finite()
        && raw > left_v
        && raw < right_v
        && !is_degenerate_domain(left_v, raw, AxisScale::Linear)
        && !is_degenerate_domain(raw, right_v, AxisScale::Linear)
    {
        return raw;
    }
    let safe_frac = (1.0 / ((rem_after + 1) as f64)).clamp_or_lo(0.05, 0.95);
    clean_zero(if span.is_finite() { left_v + safe_frac * span } else { left_v * (1.0 - safe_frac) + right_v * safe_frac })
}

fn partition_multi_segment_bounds(
    raw_segments: &[AxisSegment],
    shares: &[f64],
    exp_mins: &[Option<f64>],
    exp_maxs: &[Option<f64>],
    overall: Option<(f64, f64)>,
) -> Vec<Option<(f64, f64)>> {
    let n = raw_segments.len();
    let Some((ov_lo, ov_hi)) = overall else {
        return vec![None; n];
    };
    let mut lo_bounds: Vec<Option<f64>> = exp_mins.to_vec();
    let mut hi_bounds: Vec<Option<f64>> = exp_maxs.to_vec();

    if let Some(first_lo) = lo_bounds.first_mut()
        && first_lo.is_none()
    {
        *first_lo = Some(ov_lo);
    }
    if let Some(last_hi) = hi_bounds.last_mut()
        && last_hi.is_none()
    {
        *last_hi = Some(ov_hi);
    }

    for k in 1..n {
        let prev_hi = hi_bounds.get(k - 1).copied().flatten();
        let cur_lo = lo_bounds.get(k).copied().flatten();
        if prev_hi.is_some() && cur_lo.is_none() {
            if let Some(slot) = lo_bounds.get_mut(k) {
                *slot = prev_hi;
            }
        } else if prev_hi.is_none()
            && cur_lo.is_some()
            && let Some(slot) = hi_bounds.get_mut(k - 1)
        {
            *slot = cur_lo;
        }
    }

    let mut start = 0usize;
    while start < n {
        let mut end = start;
        while end + 1 < n && hi_bounds.get(end).copied().flatten().is_none() && lo_bounds.get(end + 1).copied().flatten().is_none() {
            end += 1;
        }
        if start < end
            && let (Some(lv), Some(rv)) = (lo_bounds.get(start).copied().flatten(), hi_bounds.get(end).copied().flatten())
        {
            let run_len = end - start + 1;
            if lv.is_finite() && rv.is_finite() && lv < rv {
                let first_s = raw_segments.get(start).map_or(AxisScale::Linear, |s| s.scale);
                let common_scale = raw_segments.get(start..=end).is_some_and(|sl| sl.iter().all(|s| s.scale == first_s)).then_some(first_s);
                let min_step = 0.05_f64.min(0.45 / (run_len as f64));
                let mut prev_bound = lv;
                for k in start..end {
                    let rem_after = end - k;
                    let rem_share: f64 = shares.get(k..=end).map_or(0.0, |sl| sl.iter().sum::<f64>()).max(1e-12);
                    let hi_frac = (1.0 - (rem_after as f64) * min_step).max(min_step);
                    let local_frac = (shares.get(k).copied().unwrap_or(0.0) / rem_share).clamp_or_lo(min_step, hi_frac);
                    let split = interpolate_interior_split(prev_bound, rv, local_frac, common_scale, rem_after + 1, rem_after);
                    if let Some(slot) = hi_bounds.get_mut(k) {
                        *slot = Some(split);
                    }
                    if let Some(slot) = lo_bounds.get_mut(k + 1) {
                        *slot = Some(split);
                    }
                    prev_bound = split;
                }
            } else {
                let mut cur = lv;
                for k in start..end {
                    let scale = raw_segments.get(k).map_or(AxisScale::Linear, |s| s.scale);
                    let next = extend_upper_bound(cur, scale);
                    if let Some(slot) = hi_bounds.get_mut(k) {
                        *slot = Some(next);
                    }
                    if let Some(slot) = lo_bounds.get_mut(k + 1) {
                        *slot = Some(next);
                    }
                    cur = next;
                }
                if exp_maxs.get(end).copied().flatten().is_none()
                    && let Some(end_seg) = raw_segments.get(end)
                    && let Some(slot) = hi_bounds.get_mut(end)
                {
                    *slot = Some(extend_upper_bound(cur, end_seg.scale));
                }
            }
        }
        start = end + 1;
    }

    let mut out = Vec::with_capacity(n);
    for (i, seg) in raw_segments.iter().enumerate() {
        let mut lo = lo_bounds.get(i).copied().flatten();
        let mut hi = hi_bounds.get(i).copied().flatten();
        let exp_min_i = exp_mins.get(i).copied().flatten();
        let exp_max_i = exp_maxs.get(i).copied().flatten();
        if let (Some(l), Some(h)) = (lo, hi)
            && (l >= h || is_degenerate_domain(l, h, seg.scale))
            && (exp_min_i.is_none() || exp_max_i.is_none())
        {
            if exp_min_i.is_some() || (i.checked_sub(1).and_then(|prev| exp_maxs.get(prev)).copied().flatten().is_some() && exp_max_i.is_none()) {
                hi = Some(extend_upper_bound(l, seg.scale));
            } else if exp_max_i.is_some() || (exp_mins.get(i + 1).copied().flatten().is_some() && exp_min_i.is_none()) {
                lo = Some(extend_lower_bound(h, seg.scale));
            } else {
                lo = None;
                hi = None;
            }
        }
        out.push(lo.zip(hi));
    }
    out
}

fn resolve_partitioned_segment_domain(
    seg: &AxisSegment,
    explicit_min: Option<f64>,
    explicit_max: Option<f64>,
    partition_hint: Option<(f64, f64)>,
    prev_hi: Option<f64>,
    axis_title: &str,
    warnings: &mut Vec<ChartWarning>,
) -> (f64, f64) {
    let (def_lo, def_hi) = default_domain_for_scale(seg.scale, prev_hi);
    let (auto_lo, auto_hi) = match partition_hint {
        Some((p_lo, p_hi)) if p_lo.is_finite() && p_hi.is_finite() && p_lo < p_hi && !is_degenerate_domain(p_lo, p_hi, seg.scale) => (p_lo, p_hi),
        _ => (def_lo, def_hi),
    };
    let domain_spec = SegmentDomainSpec { explicit_min, explicit_max, axis_title, allow_reversed: false };
    finalize_segment_domain(seg, &domain_spec, (auto_lo, auto_hi), (def_lo, def_hi), warnings)
}

pub(super) fn normalize_segment_slice(segments: &[AxisSegment], title: &str, warnings: &mut Vec<ChartWarning>) -> Vec<AxisSegment> {
    if segments.is_empty() {
        warnings.push(ChartWarning::new("empty_axis_segments", format!("axis '{title}' had 0 segments; defaulted to 1 linear segment")));
        return vec![AxisSegment::default()];
    }
    if segments.len() > MAX_SEGMENTS_PER_AXIS {
        warnings.push(ChartWarning::new(
            "too_many_axis_segments",
            format!("axis '{title}' had {} segments; clamped to {MAX_SEGMENTS_PER_AXIS}", segments.len()),
        ));
        return segments.iter().take(MAX_SEGMENTS_PER_AXIS).cloned().collect();
    }
    segments.to_vec()
}

pub(super) fn normalize_length_shares(segments: &[AxisSegment]) -> Vec<f64> {
    let valid_shares: Vec<f64> =
        segments.iter().map(|s| if s.length_share.is_finite() && s.length_share > 0.0 { s.length_share } else { 1.0 }).collect();
    let sum: f64 = valid_shares.iter().sum();
    if sum <= 0.0 || !sum.is_finite() {
        return vec![1.0 / (segments.len().max(1) as f64); segments.len()];
    }
    valid_shares.into_iter().map(|w| w / sum).collect()
}

pub(super) fn default_domain_for_scale(scale: AxisScale, prev_hi: Option<f64>) -> (f64, f64) {
    match scale {
        AxisScale::Linear => {
            let lo = prev_hi.map_or(0.0, |p| p + 10.0);
            (lo, lo + 10.0)
        }
        AxisScale::Symlog10 { linthresh } => {
            let t = if linthresh.is_finite() && linthresh > 0.0 { linthresh } else { 1.0 };
            prev_hi.map_or((-10.0 * t, 10.0 * t), |p| (p + t, p + 10.0 * t))
        }
        AxisScale::Asinh { scale } => {
            let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
            prev_hi.map_or((-10.0 * s, 10.0 * s), |p| (p + s, p + 10.0 * s))
        }
        AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln => {
            let lo = prev_hi.filter(|v| *v > 0.0).map_or(1.0, |p| p * 10.0);
            (lo, lo * 10.0)
        }
        AxisScale::Logit(LogitDomain::Proportion) => (0.05, 0.95),
        AxisScale::Logit(LogitDomain::Percent) => (5.0, 95.0),
        AxisScale::Probit => (1.0, 99.0),
        AxisScale::Reciprocal => {
            let lo = prev_hi.filter(|v| *v > 0.0).map_or(1.0, |p| p * 2.0);
            (lo, lo * 10.0)
        }
    }
}

const PERCENT_TAIL_DISTANCES: &[f64] = &[10.0, 5.0, 1.0, 0.5, 0.1, 0.05, 0.01, 0.005, 0.001, 0.0005, 0.0001, 1e-5, 1e-6, 1e-8, 1e-10, 1e-12];

pub(crate) fn is_log_like_scale(scale: AxisScale) -> bool {
    matches!(scale, AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln)
}

pub(crate) fn prob_auto_domain_min(raw_min: f64, upper: f64, scale: AxisScale) -> f64 {
    let mult = upper / 100.0;
    let target = raw_min * 0.5;
    for &tail_pct in PERCENT_TAIL_DISTANCES {
        let cand = tail_pct * mult;
        if cand <= target && cand <= raw_min && scale_transform(scale, cand).is_some() {
            return cand;
        }
    }
    if target > 0.0 && target < upper && scale_transform(scale, target).is_some() { target } else { raw_min }
}

pub(crate) fn prob_auto_domain_max(raw_max: f64, upper: f64, scale: AxisScale) -> f64 {
    let mult = upper / 100.0;
    let target_tail = (upper - raw_max) * 0.5;
    for &tail_pct in PERCENT_TAIL_DISTANCES {
        let tail = tail_pct * mult;
        let cand = upper - tail;
        if tail <= target_tail && cand >= raw_max && scale_transform(scale, cand).is_some() {
            return cand;
        }
    }
    let padded = upper - target_tail;
    if padded > 0.0 && padded < upper && scale_transform(scale, padded).is_some() { padded.max(raw_max) } else { raw_max }
}

pub(super) fn linear_constant_pad(val: f64) -> f64 {
    if !val.is_finite() || val == 0.0 { 1.0 } else { (val.abs() * 0.1).max(MIN_FINITE_AXIS_SPAN) }
}

fn is_invalid_or_degenerate_domain(dmin: f64, dmax: f64, scale: AxisScale, allow_reversed: bool) -> bool {
    (!allow_reversed && dmin >= dmax) || is_degenerate_domain(dmin, dmax, scale)
}

pub(super) fn is_degenerate_domain(dmin: f64, dmax: f64, scale: AxisScale) -> bool {
    if !dmin.is_finite() || !dmax.is_finite() {
        return true;
    }
    if matches!(scale, AxisScale::Linear) {
        let span = dmax - dmin;
        // Overflow of `dmax - dmin` only happens for huge opposite-sign finite bounds.
        span.is_finite() && span.abs() <= MIN_FINITE_AXIS_SPAN
    } else {
        match (scale_transform(scale, dmin), scale_transform(scale, dmax)) {
            (Some(t_min), Some(t_max)) => {
                let t_span = t_max - t_min;
                if t_span.is_finite() {
                    let thresh =
                        if matches!(scale, AxisScale::Reciprocal) { (1e-12 * t_min.abs().max(t_max.abs())).max(MIN_FINITE_AXIS_SPAN) } else { 1e-12 };
                    t_span.abs() < thresh
                } else {
                    false
                }
            }
            _ => true,
        }
    }
}

pub(super) fn sample_default_domain(scale: AxisScale) -> (f64, f64) {
    match scale {
        AxisScale::Linear => (0.0, 1.0),
        AxisScale::Symlog10 { linthresh } => {
            let t = if linthresh.is_finite() && linthresh > 0.0 { linthresh } else { 1.0 };
            (-10.0 * t, 10.0 * t)
        }
        AxisScale::Asinh { scale: s } => {
            let sc = if s.is_finite() && s > 0.0 { s } else { 1.0 };
            (-10.0 * sc, 10.0 * sc)
        }
        AxisScale::Log10 | AxisScale::Ln | AxisScale::Reciprocal => (1.0, 100.0),
        AxisScale::Log2 => (1.0, 16.0),
        AxisScale::Logit(LogitDomain::Percent) | AxisScale::Probit => (1.0, 99.0),
        AxisScale::Logit(LogitDomain::Proportion) => (0.01, 0.99),
    }
}

fn expand_log_degenerate(center: f64, lo_mult: f64, hi_mult: f64, scale: AxisScale) -> (f64, f64) {
    if !center.is_finite() || center <= 0.0 || scale_transform(scale, center).is_none() {
        return sample_default_domain(scale);
    }
    let raw_lo = center * lo_mult;
    let lo = if raw_lo.is_finite() && raw_lo > 0.0 && scale_transform(scale, raw_lo).is_some() { raw_lo } else { center };
    let raw_hi = center * hi_mult;
    let hi = if raw_hi.is_finite() && scale_transform(scale, raw_hi).is_some() { raw_hi } else { f64::MAX };
    if lo.is_finite() && hi.is_finite() && lo < hi && scale_transform(scale, lo).is_some() && scale_transform(scale, hi).is_some() {
        (lo, hi)
    } else {
        sample_default_domain(scale)
    }
}

pub(super) fn expand_degenerate_domain(center: f64, scale: AxisScale) -> (f64, f64) {
    match scale {
        AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => {
            let safe_center = if center.is_finite() { center } else { 0.0 };
            let pad = linear_constant_pad(safe_center);
            let lo = if (safe_center - pad).is_finite() { safe_center - pad } else { -f64::MAX };
            let hi = if (safe_center + pad).is_finite() { safe_center + pad } else { f64::MAX };
            (lo, hi)
        }
        AxisScale::Log10 => expand_log_degenerate(center, 0.1, 10.0, scale),
        AxisScale::Log2 | AxisScale::Ln => expand_log_degenerate(center, 0.5, 2.0, scale),
        AxisScale::Logit(LogitDomain::Percent) | AxisScale::Probit => {
            if center.is_finite() && center > 0.0 && center < 100.0 {
                let lo = prob_auto_domain_min(center, 100.0, scale);
                let hi = prob_auto_domain_max(center, 100.0, scale);
                if lo < hi && scale_transform(scale, lo).is_some() && scale_transform(scale, hi).is_some() { (lo, hi) } else { (1.0, 99.0) }
            } else {
                (1.0, 99.0)
            }
        }
        AxisScale::Logit(LogitDomain::Proportion) => {
            if center.is_finite() && center > 0.0 && center < 1.0 {
                let lo = prob_auto_domain_min(center, 1.0, scale);
                let hi = prob_auto_domain_max(center, 1.0, scale);
                if lo < hi && scale_transform(scale, lo).is_some() && scale_transform(scale, hi).is_some() { (lo, hi) } else { (0.01, 0.99) }
            } else {
                (0.01, 0.99)
            }
        }
        AxisScale::Reciprocal => {
            if !center.is_finite() || center == 0.0 {
                sample_default_domain(AxisScale::Reciprocal)
            } else if center > 0.0 {
                (center * 0.5, center * 2.0)
            } else {
                (center * 2.0, center * 0.5)
            }
        }
    }
}

fn filter_reciprocal_segment_values(seg: &AxisSegment, valid: &[f64], warnings: &mut Vec<ChartWarning>) -> Vec<f64> {
    if let Some(anchor) = seg.min.filter(|v| v.is_finite() && *v != 0.0).or_else(|| seg.max.filter(|v| v.is_finite() && *v != 0.0)) {
        return valid.iter().copied().filter(|&v| v != 0.0 && v.signum() == anchor.signum()).collect();
    }
    let has_pos = valid.iter().any(|&v| v > 0.0);
    let has_neg = valid.iter().any(|&v| v < 0.0);
    if has_pos && has_neg {
        warnings.push(ChartWarning::new(
            "reciprocal_domain_crosses_zero",
            "reciprocal axis cannot span zero on a single segment; auto-domain restricted to positive values (use a broken axis to show both signs)",
        ));
        return valid.iter().copied().filter(|&v| v > 0.0).collect();
    }
    valid.to_vec()
}

fn parse_explicit_bound(raw: Option<f64>, scale: AxisScale, label: &str, warnings: &mut Vec<ChartWarning>) -> Option<f64> {
    match raw {
        Some(v) if v.is_finite() && scale_transform(scale, v).is_some() => Some(v),
        Some(v) => {
            warnings.push(ChartWarning::new("invalid_axis_domain", format!("ignored invalid {label} {v} for {scale:?} axis")));
            None
        }
        None => None,
    }
}

fn resolve_segment_domain(
    seg: &AxisSegment,
    data_bounds: Option<(f64, f64)>,
    autolimit_margin: Option<(f64, f64)>,
    prev_hi: Option<f64>,
    axis_title: &str,
    warnings: &mut Vec<ChartWarning>,
) -> (f64, f64) {
    let explicit_min = parse_explicit_bound(seg.min, seg.scale, "minimum", warnings);
    let explicit_max = parse_explicit_bound(seg.max, seg.scale, "maximum", warnings);
    let domain_spec = SegmentDomainSpec { explicit_min, explicit_max, axis_title, allow_reversed: true };
    let padded_bounds = apply_autolimit_to_bounds(data_bounds, seg.scale, explicit_min.is_none(), explicit_max.is_none(), autolimit_margin);
    resolve_segment_domain_with_explicit(seg, &domain_spec, padded_bounds, prev_hi, warnings)
}

fn apply_autolimit_to_bounds(
    bounds: Option<(f64, f64)>,
    scale: AxisScale,
    auto_min: bool,
    auto_max: bool,
    autolimit_margin: Option<(f64, f64)>,
) -> Option<(f64, f64)> {
    let (lo_raw, hi_raw) = bounds?;
    let Some((lo_m, hi_m)) = sanitize_autolimit_margin(autolimit_margin) else {
        return Some((lo_raw, hi_raw));
    };
    if !lo_raw.is_finite() || !hi_raw.is_finite() {
        return Some((lo_raw, hi_raw));
    }
    let lo_in = lo_raw.min(hi_raw);
    let hi_in = lo_raw.max(hi_raw);
    let mut lo_out = lo_in;
    let mut hi_out = hi_in;
    match scale {
        AxisScale::Linear => {
            let span = (hi_in - lo_in).abs();
            if auto_min {
                lo_out = if lo_in == 0.0 && lo_m == 0.0 {
                    0.0
                } else if span.is_finite() {
                    let cand = lo_in - lo_m * span;
                    if cand.is_finite() { cand } else { lo_in }
                } else {
                    lo_in
                };
            }
            if auto_max {
                hi_out = if hi_in == 0.0 && hi_m == 0.0 {
                    0.0
                } else if span.is_finite() {
                    let cand = hi_in + hi_m * span;
                    if cand.is_finite() { cand } else { hi_in }
                } else {
                    hi_in
                };
            }
        }
        AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => {
            if let (Some(tl), Some(th)) = (scale_transform(scale, lo_in), scale_transform(scale, hi_in)) {
                let t_span = (th - tl).abs().max(0.25);
                if auto_min
                    && !(lo_in == 0.0 && lo_m == 0.0)
                    && let Some(v) = scale_inverse(scale, tl - lo_m * t_span)
                {
                    lo_out = v;
                }
                if auto_max
                    && !(hi_in == 0.0 && hi_m == 0.0)
                    && let Some(v) = scale_inverse(scale, th + hi_m * t_span)
                {
                    hi_out = v;
                }
            }
        }
        _ => {}
    }
    Some((clean_zero(lo_out), clean_zero(hi_out)))
}

#[derive(Clone, Copy)]
struct SegmentDomainSpec<'a> {
    explicit_min: Option<f64>,
    explicit_max: Option<f64>,
    axis_title: &'a str,
    allow_reversed: bool,
}

fn resolve_segment_domain_with_explicit(
    seg: &AxisSegment,
    spec: &SegmentDomainSpec<'_>,
    data_bounds: Option<(f64, f64)>,
    prev_hi: Option<f64>,
    warnings: &mut Vec<ChartWarning>,
) -> (f64, f64) {
    let (def_lo, def_hi) = default_domain_for_scale(seg.scale, prev_hi);
    let (auto_lo, auto_hi) = match data_bounds {
        Some((d_lo, d_hi)) if d_lo.is_finite() && d_hi.is_finite() => compute_nice_bounds_for_scale(d_lo.min(d_hi), d_lo.max(d_hi), seg.scale),
        _ => (def_lo, def_hi),
    };
    let final_spec = SegmentDomainSpec { allow_reversed: spec.allow_reversed && spec.explicit_min.is_some() && spec.explicit_max.is_some(), ..*spec };
    finalize_segment_domain(seg, &final_spec, (auto_lo, auto_hi), (def_lo, def_hi), warnings)
}

fn finalize_segment_domain(
    seg: &AxisSegment,
    spec: &SegmentDomainSpec<'_>,
    (auto_lo, auto_hi): (f64, f64),
    (def_lo, def_hi): (f64, f64),
    warnings: &mut Vec<ChartWarning>,
) -> (f64, f64) {
    let SegmentDomainSpec { explicit_min, explicit_max, axis_title, allow_reversed } = *spec;
    let mut lo = explicit_min.unwrap_or(auto_lo);
    let mut hi = explicit_max.unwrap_or(auto_hi);
    if is_log_like_scale(seg.scale) && (scale_transform(seg.scale, lo).is_none() || scale_transform(seg.scale, hi).is_none()) {
        (lo, hi) = repair_log_exact_domain(lo, hi, auto_lo, auto_hi, explicit_min.is_some() || explicit_max.is_some(), seg.scale, warnings);
    } else if matches!(seg.scale, AxisScale::Reciprocal) && (lo == 0.0 || hi == 0.0 || lo.signum() != hi.signum()) {
        (lo, hi) = repair_reciprocal_exact_domain(lo, hi, auto_lo, auto_hi, explicit_min, explicit_max, warnings);
    } else if matches!(seg.scale, AxisScale::Logit(_) | AxisScale::Probit)
        && (scale_transform(seg.scale, lo).is_none() || scale_transform(seg.scale, hi).is_none())
    {
        let upper = if matches!(seg.scale, AxisScale::Logit(LogitDomain::Proportion)) { 1.0 } else { 100.0 };
        lo = repair_prob_bound(lo, true, explicit_min.is_some(), auto_lo, upper, seg.scale, warnings);
        hi = repair_prob_bound(hi, false, explicit_max.is_some(), auto_hi, upper, seg.scale, warnings);
    }
    if explicit_min.is_some() && explicit_max.is_none() && hi <= lo {
        hi = extend_upper_bound(lo, seg.scale);
    }
    if explicit_max.is_some() && explicit_min.is_none() && lo >= hi {
        lo = extend_lower_bound(hi, seg.scale);
    }
    if is_invalid_or_degenerate_domain(lo, hi, seg.scale, allow_reversed) {
        if explicit_min.is_some() && explicit_max.is_some() {
            warnings.push(ChartWarning::new(
                "invalid_axis_domain",
                format!("expanded degenerate explicit domain [{lo}, {hi}] for {:?} on axis '{axis_title}'", seg.scale),
            ));
        }
        if !allow_reversed && lo >= hi {
            (lo, hi) = (def_lo, def_hi);
        } else {
            (lo, hi) = expand_degenerate_domain(lo, seg.scale);
        }
    }

    let valid_lo = scale_transform(seg.scale, lo).is_some();
    let valid_hi = scale_transform(seg.scale, hi).is_some();
    let valid_span = !is_invalid_or_degenerate_domain(lo, hi, seg.scale, allow_reversed);
    let valid_reciprocal = !matches!(seg.scale, AxisScale::Reciprocal) || (lo != 0.0 && hi != 0.0 && lo.signum() == hi.signum());

    if valid_lo && valid_hi && valid_span && valid_reciprocal {
        (lo, hi)
    } else {
        warnings.push(ChartWarning::new(
            "invalid_axis_domain",
            format!("repaired invalid domain [{lo}, {hi}] for {:?} on axis '{axis_title}'", seg.scale),
        ));
        (def_lo, def_hi)
    }
}

#[cfg(test)]
pub(crate) fn resolve_sample_segment_domain(
    seg: &AxisSegment,
    data_values: &[f64],
    include_zero_if_linear: bool,
    top_headroom_frac: f64,
    warnings: &mut Vec<ChartWarning>,
) -> (f64, f64) {
    resolve_sample_segment_domain_with_margin(seg, data_values, include_zero_if_linear, top_headroom_frac, None, true, warnings)
}

pub(crate) fn resolve_sample_segment_domain_with_margin(
    seg: &AxisSegment,
    data_values: &[f64],
    include_zero_if_linear: bool,
    top_headroom_frac: f64,
    autolimit_margin: Option<(f64, f64)>,
    clamp_positive_min_at_zero: bool,
    warnings: &mut Vec<ChartWarning>,
) -> (f64, f64) {
    let scale = seg.scale;
    let valid: Vec<f64> = data_values.iter().copied().filter(|&v| v.is_finite() && scale_transform(scale, v).is_some()).collect();
    let seg_valid = if scale == AxisScale::Reciprocal { filter_reciprocal_segment_values(seg, &valid, warnings) } else { valid };

    let explicit_min = parse_explicit_bound(seg.min, scale, "minimum", warnings);
    let explicit_max = parse_explicit_bound(seg.max, scale, "maximum", warnings);

    let mut dmin = explicit_min
        .unwrap_or_else(|| sample_auto_domain_min(&seg_valid, scale, include_zero_if_linear, autolimit_margin, clamp_positive_min_at_zero));
    let mut dmax = explicit_max.unwrap_or_else(|| sample_auto_domain_max(&seg_valid, scale, top_headroom_frac, autolimit_margin));

    if explicit_min.is_none()
        && matches!(scale, AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. })
        && include_zero_if_linear
        && dmin > 0.0
        && dmin <= dmax
    {
        dmin = 0.0;
    }
    if explicit_max.is_none()
        && matches!(scale, AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. })
        && include_zero_if_linear
        && dmax < 0.0
        && dmin <= dmax
    {
        dmax = 0.0;
    }
    if explicit_min.is_some() && explicit_max.is_none() && dmax <= dmin {
        dmax = extend_upper_bound(dmin, scale);
    } else if explicit_max.is_some() && explicit_min.is_none() && dmin >= dmax {
        dmin = extend_lower_bound(dmax, scale);
    }
    if is_degenerate_domain(dmin, dmax, scale) {
        if explicit_min.is_some() && explicit_max.is_some() {
            warnings
                .push(ChartWarning::new("invalid_axis_domain", format!("expanded degenerate explicit domain [{dmin}, {dmax}] for {scale:?} axis")));
        }
        (dmin, dmax) = expand_degenerate_domain(dmin, scale);
    }
    if scale == AxisScale::Reciprocal
        && (!dmin.is_finite()
            || !dmax.is_finite()
            || dmin == 0.0
            || dmax == 0.0
            || dmin.signum() != dmax.signum()
            || is_degenerate_domain(dmin, dmax, scale))
    {
        warnings
            .push(ChartWarning::new("invalid_axis_domain", format!("repaired zero-crossing or invalid domain [{dmin}, {dmax}] for Reciprocal axis")));
        let pos: Vec<f64> = seg_valid.iter().copied().filter(|&v| v > 0.0).collect();
        let neg: Vec<f64> = seg_valid.iter().copied().filter(|&v| v < 0.0).collect();
        let chosen = if !pos.is_empty() { &pos } else { &neg };
        if !chosen.is_empty() {
            let mut rmin = sample_auto_domain_min(chosen, AxisScale::Reciprocal, false, None, clamp_positive_min_at_zero);
            let mut rmax = sample_auto_domain_max(chosen, AxisScale::Reciprocal, top_headroom_frac, None);
            if is_degenerate_domain(rmin, rmax, AxisScale::Reciprocal) {
                (rmin, rmax) = expand_degenerate_domain(rmin, AxisScale::Reciprocal);
            }
            if rmin.is_finite() && rmax.is_finite() && rmin != 0.0 && rmax != 0.0 && rmin.signum() == rmax.signum() {
                return (rmin, rmax);
            }
        }
        return sample_default_domain(scale);
    }
    if is_log_like_scale(scale)
        && (!dmin.is_finite()
            || !dmax.is_finite()
            || dmin <= 0.0
            || dmax <= 0.0
            || is_degenerate_domain(dmin, dmax, scale)
            || scale_transform(scale, dmin).is_none()
            || scale_transform(scale, dmax).is_none())
    {
        warnings.push(ChartWarning::new(
            "invalid_axis_domain",
            format!("repaired non-finite or non-positive domain [{dmin}, {dmax}] for {scale:?} axis"),
        ));
        return sample_default_domain(scale);
    }
    (dmin, dmax)
}

#[doc(hidden)]
pub fn sanitize_linear_range(min_v: f64, max_v: f64, fallback: (f64, f64)) -> (f64, f64) {
    if !min_v.is_finite() || !max_v.is_finite() {
        return fallback;
    }
    let (lo, hi) = if min_v <= max_v { (min_v, max_v) } else { (max_v, min_v) };
    let span = hi - lo;
    if span.is_finite() && span.abs() <= MIN_FINITE_AXIS_SPAN {
        let pad = linear_constant_pad(lo);
        let new_lo = if (lo - pad).is_finite() { lo - pad } else { -f64::MAX };
        let new_hi = if (hi + pad).is_finite() { hi + pad } else { f64::MAX };
        if new_lo < new_hi { (new_lo, new_hi) } else { fallback }
    } else {
        (lo, hi)
    }
}

fn repair_prob_bound(
    val: f64,
    is_min: bool,
    is_explicit: bool,
    raw_fallback: f64,
    upper: f64,
    scale: AxisScale,
    warnings: &mut Vec<ChartWarning>,
) -> f64 {
    if val.is_finite() && scale_transform(scale, val).is_some() {
        return val;
    }
    if is_explicit {
        warnings.push(ChartWarning::new("invalid_axis_domain", format!("repaired out-of-domain bound {val} for {scale:?} axis")));
    }
    if !is_explicit && raw_fallback.is_finite() && scale_transform(scale, raw_fallback).is_some() {
        return if is_min { prob_auto_domain_min(raw_fallback, upper, scale) } else { prob_auto_domain_max(raw_fallback, upper, scale) };
    }
    let edge = 0.01 * (upper / 100.0);
    if is_min { edge } else { upper - edge }
}

fn repair_log_lower_from_upper(hi: f64, scale: AxisScale) -> f64 {
    for factor in [0.01, 0.1, 0.5] {
        let cand = hi * factor;
        if cand.is_finite() && cand > 0.0 && cand < hi && scale_transform(scale, cand).is_some() {
            return cand;
        }
    }
    hi
}

fn repair_log_exact_domain(
    mut lo: f64,
    mut hi: f64,
    raw_lo: f64,
    raw_hi: f64,
    has_explicit: bool,
    scale: AxisScale,
    warnings: &mut Vec<ChartWarning>,
) -> (f64, f64) {
    let lo_ok = lo > 0.0 && scale_transform(scale, lo).is_some();
    let hi_ok = hi > 0.0 && scale_transform(scale, hi).is_some();
    if lo_ok && hi_ok {
        return (lo, hi);
    }
    if has_explicit {
        warnings.push(ChartWarning::new("invalid_axis_domain", format!("repaired non-positive domain [{lo}, {hi}] for {scale:?} axis")));
    }
    if !lo_ok {
        if hi_ok {
            lo =
                if raw_lo > 0.0 && raw_lo < hi && scale_transform(scale, raw_lo).is_some() { raw_lo } else { repair_log_lower_from_upper(hi, scale) };
        } else if raw_lo > 0.0 && scale_transform(scale, raw_lo).is_some() {
            lo = raw_lo;
        } else {
            return sample_default_domain(scale);
        }
    }
    if !hi_ok {
        hi = if raw_hi > lo && scale_transform(scale, raw_hi).is_some() { raw_hi } else { extend_upper_bound(lo, scale) };
    }
    if scale_transform(scale, lo).is_some() && scale_transform(scale, hi).is_some() { (lo, hi) } else { sample_default_domain(scale) }
}

fn repair_reciprocal_exact_domain(
    mut lo: f64,
    mut hi: f64,
    raw_lo: f64,
    raw_hi: f64,
    explicit_min: Option<f64>,
    explicit_max: Option<f64>,
    warnings: &mut Vec<ChartWarning>,
) -> (f64, f64) {
    let valid_explicit_min = explicit_min.is_some_and(|v| v.is_finite() && v != 0.0);
    let valid_explicit_max = explicit_max.is_some_and(|v| v.is_finite() && v != 0.0);
    if valid_explicit_min && !valid_explicit_max && (hi == 0.0 || !hi.is_finite() || hi.signum() != lo.signum()) {
        hi = extend_upper_bound(lo, AxisScale::Reciprocal);
    } else if valid_explicit_max && !valid_explicit_min && (lo == 0.0 || !lo.is_finite() || lo.signum() != hi.signum()) {
        lo = extend_lower_bound(hi, AxisScale::Reciprocal);
    }
    if lo.is_finite() && hi.is_finite() && lo != 0.0 && hi != 0.0 && lo.signum() == hi.signum() {
        return (lo, hi);
    }
    if explicit_min.is_some() || explicit_max.is_some() || (lo < 0.0 && hi > 0.0) || (lo > 0.0 && hi < 0.0) {
        warnings.push(ChartWarning::new("invalid_axis_domain", format!("repaired zero-crossing or invalid domain [{lo}, {hi}] for Reciprocal axis")));
    }
    if hi > 0.0 && lo <= 0.0 {
        lo = if raw_lo > 0.0 && raw_lo < hi {
            raw_lo
        } else if hi * 0.01 > 0.0 {
            hi * 0.01
        } else {
            hi * 0.5
        };
    } else if lo > 0.0 && hi <= 0.0 {
        hi = if raw_hi > 0.0 && raw_hi < lo {
            raw_hi
        } else if lo * 0.01 > 0.0 {
            lo * 0.01
        } else {
            lo * 0.5
        };
    } else if lo < 0.0 && hi >= 0.0 {
        hi = if raw_hi < 0.0 && raw_hi > lo {
            raw_hi
        } else if lo * 0.01 < 0.0 {
            lo * 0.01
        } else {
            lo * 0.5
        };
    } else if hi < 0.0 && lo >= 0.0 {
        lo = if raw_lo < 0.0 && raw_lo > hi {
            raw_lo
        } else if hi * 0.01 < 0.0 {
            hi * 0.01
        } else {
            hi * 0.5
        };
    } else {
        return sample_default_domain(AxisScale::Reciprocal);
    }
    if lo.is_finite() && hi.is_finite() && lo != 0.0 && hi != 0.0 && lo.signum() == hi.signum() {
        (lo, hi)
    } else {
        sample_default_domain(AxisScale::Reciprocal)
    }
}

/// Resolve a single-segment axis domain using pre-padded `(data_min, data_max)` while honoring
/// explicit (including reversed) bounds and guarding log/logit/probit/reciprocal limits.
pub(crate) fn resolve_exact_domain_with_warnings(axis: &AxisSpec, data_min: f64, data_max: f64, warnings: &mut Vec<ChartWarning>) -> (f64, f64) {
    let segs = normalize_segment_slice(&axis.segments, &axis.title, warnings);
    let seg = segs.first();
    let scale = seg.map_or(AxisScale::Linear, |s| s.scale);
    let (raw_lo_in, raw_hi_in) = sanitize_linear_range(data_min, data_max, (0.0, 1.0));

    let explicit_min = match seg.and_then(|s| s.min) {
        Some(v) if v.is_finite() => Some(v),
        Some(v) => {
            warnings.push(ChartWarning::new("invalid_axis_domain", format!("ignored non-finite minimum {v} for {scale:?} axis")));
            None
        }
        None => None,
    };
    let explicit_max = match seg.and_then(|s| s.max) {
        Some(v) if v.is_finite() => Some(v),
        Some(v) => {
            warnings.push(ChartWarning::new("invalid_axis_domain", format!("ignored non-finite maximum {v} for {scale:?} axis")));
            None
        }
        None => None,
    };

    let (raw_lo, raw_hi) =
        apply_autolimit_to_bounds(Some((raw_lo_in, raw_hi_in)), scale, explicit_min.is_none(), explicit_max.is_none(), axis.autolimit_margin)
            .unwrap_or((raw_lo_in, raw_hi_in));

    let mut lo = explicit_min.unwrap_or(raw_lo);
    let mut hi = explicit_max.unwrap_or(raw_hi);

    match scale {
        AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln => {
            (lo, hi) = repair_log_exact_domain(lo, hi, raw_lo, raw_hi, explicit_min.is_some() || explicit_max.is_some(), scale, warnings);
        }
        AxisScale::Logit(domain) => {
            let upper = match domain {
                LogitDomain::Percent => 100.0,
                LogitDomain::Proportion => 1.0,
            };
            lo = repair_prob_bound(lo, true, explicit_min.is_some(), raw_lo, upper, scale, warnings);
            hi = repair_prob_bound(hi, false, explicit_max.is_some(), raw_hi, upper, scale, warnings);
        }
        AxisScale::Probit => {
            lo = repair_prob_bound(lo, true, explicit_min.is_some(), raw_lo, 100.0, scale, warnings);
            hi = repair_prob_bound(hi, false, explicit_max.is_some(), raw_hi, 100.0, scale, warnings);
        }
        AxisScale::Reciprocal => {
            (lo, hi) = repair_reciprocal_exact_domain(lo, hi, raw_lo, raw_hi, explicit_min, explicit_max, warnings);
        }
        AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => {}
    }

    let valid_explicit_min = explicit_min.is_some_and(|v| scale_transform(scale, v).is_some());
    let valid_explicit_max = explicit_max.is_some_and(|v| scale_transform(scale, v).is_some());
    if valid_explicit_min && !valid_explicit_max && hi <= lo {
        hi = extend_upper_bound(lo, scale);
    } else if valid_explicit_max && !valid_explicit_min && lo >= hi {
        lo = extend_lower_bound(hi, scale);
    }

    if is_degenerate_domain(lo, hi, scale) {
        if explicit_min.is_some() && explicit_max.is_some() {
            warnings.push(ChartWarning::new("invalid_axis_domain", format!("expanded degenerate explicit domain [{lo}, {hi}] for {scale:?} axis")));
        }
        (lo, hi) = expand_degenerate_domain(lo, scale);
        if is_degenerate_domain(lo, hi, scale) {
            return sample_default_domain(scale);
        }
    }
    (lo, hi)
}

#[cfg(test)]
mod tests {
    use curvebook_math::{AxisScale, LogitDomain};

    use super::repair_prob_bound;

    #[test]
    fn repair_prob_bound_preserves_valid_and_repairs_out_of_domain_bounds() {
        let mut warnings = Vec::new();
        let kept = repair_prob_bound(50.0, true, true, 10.0, 100.0, AxisScale::Probit, &mut warnings);
        assert!((kept - 50.0).abs() < 1e-12);
        assert!(warnings.is_empty());

        let repaired_min = repair_prob_bound(0.0, true, true, 10.0, 100.0, AxisScale::Probit, &mut warnings);
        assert!((repaired_min - 0.01).abs() < 1e-12);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, "invalid_axis_domain");

        let repaired_max = repair_prob_bound(100.0, false, true, 90.0, 100.0, AxisScale::Probit, &mut warnings);
        assert!((repaired_max - 99.99).abs() < 1e-12);
        assert_eq!(warnings.len(), 2);

        let prop_max = repair_prob_bound(f64::NAN, false, false, f64::NAN, 1.0, AxisScale::Logit(LogitDomain::Proportion), &mut warnings);
        assert!((prop_max - 0.9999).abs() < 1e-12);
        assert_eq!(warnings.len(), 2, "non-explicit repair should not emit a warning");

        let fallback = repair_prob_bound(0.0, true, false, 20.0, 100.0, AxisScale::Probit, &mut warnings);
        assert!(fallback > 0.0 && fallback < 20.0, "expected auto-domain min below fallback 20.0, got {fallback}");
    }
}
