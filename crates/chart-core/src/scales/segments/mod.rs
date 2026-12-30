//! Discontinuous multi-segment axis resolution, auto-range headroom policy, and segment-aware clipping.
//!
//! References:
//! - Liang, Y.-D., & Barsky, B. A. (1984). A new concept and method for line clipping.
//!   *ACM Transactions on Graphics*, 3(1), 1–22. `doi:10.1145/357332.357333`.

mod build;
mod ticks;

pub(crate) use self::build::resolve_exact_domain_with_warnings;
#[cfg(test)]
pub(crate) use self::build::resolve_sample_segment_domain;
#[doc(hidden)]
pub use self::build::sanitize_linear_range;
#[cfg(test)]
pub(super) use self::ticks::nice_linear_bounds;
pub use self::ticks::{AutoRangeHeadroomPolicy, DEFAULT_AUTORANGE_HEADROOM, segment_has_manual_limits, segment_is_auto_range};
pub(super) use self::ticks::{prev_nice_linear_step, target_major_ticks_for_span};

use self::build::{default_domain_for_scale, normalize_length_shares, normalize_segment_slice, resolve_all_segment_domains};

use curvebook_doc::{AxisSpec, BreakOrnament};
use curvebook_math::{AxisScale, SafeClamp};

use super::MIN_FINITE_AXIS_SPAN;
use super::mapping::{AxisMapping, ScaleDiagnostics, scale_transform, transformed_fraction};
use crate::scene::{ChartWarning, Path2D, PathCmd, PointPt, RectPt};

pub(super) const MAX_SEGMENTS_PER_AXIS: usize = 3;

// ============================================================================
// 2. Discontinuous Multi-Segment Axes & Segment-Aware Splitting Helpers
// ============================================================================

/// Orientation of a plotted axis on the 2D canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AxisOrientation {
    Horizontal,
    Vertical,
}

/// Physical break gap between two adjacent segments of a discontinuous axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisBreakGap {
    pub after_segment_index: usize,
    pub gap_start_pt: f64,
    pub gap_end_pt: f64,
    pub ornament: BreakOrnament,
}

/// Resolved segment of a 1–3 segment axis with finite validated bounds and point span.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedSegment {
    pub segment_index: usize,
    pub domain_min: f64,
    pub domain_max: f64,
    pub scale: AxisScale,
    /// Normalized share of usable axis length in `(0.0, 1.0]`.
    pub length_fraction: f64,
    /// Point coordinate corresponding to `domain_min`.
    pub span_start_pt: f64,
    /// Point coordinate corresponding to `domain_max`.
    pub span_end_pt: f64,
    pub major_tick_interval: Option<f64>,
    pub minor_ticks_per_interval: u8,
    /// Whether `Log10` segments with `minor_ticks_per_interval == 0` draw conventional `2..=9 × 10^k` minor ticks.
    pub auto_log_minor_ticks: bool,
    /// When `true`, this segment is a dynamic zero-dose anchor (`[-h, +h]` centered at `0`) emitting
    /// strictly one `"0"` major tick and zero minor ticks (`R33.21`).
    pub zero_dose_anchor: bool,
    /// When `true`, preserve LegacyV1 linear auto-range/tick behavior (no zero-clamp or prev-step alignment).
    #[doc(hidden)]
    pub legacy_v1_axis_mode: bool,
}

impl ResolvedSegment {
    /// Build an [`AxisMapping`] for this segment's domain and scale.
    #[must_use]
    pub const fn mapping(&self) -> AxisMapping {
        AxisMapping { min: self.domain_min, max: self.domain_max, scale: self.scale }
    }

    /// True if `value` lies within `[domain_min, domain_max]` (inclusive with tiny boundary eps).
    #[must_use]
    pub fn contains_value(&self, value: f64) -> bool {
        if !value.is_finite() {
            return false;
        }
        let lo = self.domain_min.min(self.domain_max);
        let hi = self.domain_min.max(self.domain_max);
        let half_span = (0.5 * hi - 0.5 * lo).abs();
        let tol = 2e-12 * half_span.max(lo.abs()).max(hi.abs());
        value >= lo - tol && value <= hi + tol
    }

    /// True if scene coordinate `coord_pt` lies within `[span_start_pt, span_end_pt]`.
    #[must_use]
    pub fn contains_coord(&self, coord_pt: f64) -> bool {
        if !coord_pt.is_finite() {
            return false;
        }
        let lo = self.span_start_pt.min(self.span_end_pt);
        let hi = self.span_start_pt.max(self.span_end_pt);
        coord_pt >= lo - 1e-6 && coord_pt <= hi + 1e-6
    }

    /// Map `value` onto this segment's scene coordinate span if it belongs to this segment.
    #[must_use]
    pub fn map_value(&self, value: f64) -> Option<f64> {
        if !self.contains_value(value) {
            return None;
        }
        self.mapping().map_value(value, self.span_start_pt, self.span_end_pt)
    }

    /// Map `value` onto `[span_start_pt, span_end_pt]` if within `[domain_min, domain_max]` in transformed space.
    #[must_use]
    pub fn map_strict(&self, value: f64) -> Option<f64> {
        let g_min = scale_transform(self.scale, self.domain_min)?;
        let g_max = scale_transform(self.scale, self.domain_max)?;
        let g_u = scale_transform(self.scale, value)?;
        let half_span = (0.5 * g_max - 0.5 * g_min).abs();
        if !half_span.is_finite() || half_span <= 0.5 * MIN_FINITE_AXIS_SPAN {
            return None;
        }
        let tol = 2e-9 * half_span.max(g_min.abs().max(g_max.abs()) * f64::EPSILON);
        let lo = g_min.min(g_max) - tol;
        let hi = g_min.max(g_max) + tol;
        if g_u < lo || g_u > hi {
            return None;
        }
        let s = transformed_fraction(g_u, g_min, g_max)?.clamp_or_lo(0.0, 1.0);
        let pt = self.span_start_pt + s * (self.span_end_pt - self.span_start_pt);
        pt.is_finite().then_some(pt)
    }

    /// Clamp `value` into `[domain_min, domain_max]` in transformed space and return `(coord_pt, was_clipped)`.
    #[must_use]
    pub fn map_clamped(&self, value: f64) -> (f64, bool) {
        let Some(g_min) = scale_transform(self.scale, self.domain_min) else {
            return (self.span_start_pt, true);
        };
        let Some(g_max) = scale_transform(self.scale, self.domain_max) else {
            return (self.span_end_pt, true);
        };
        let lo = g_min.min(g_max);
        let hi = g_min.max(g_max);
        let num_hi = self.domain_min.max(self.domain_max);
        let (g_num_lo, g_num_hi) = if self.domain_min <= self.domain_max { (g_min, g_max) } else { (g_max, g_min) };
        let effective_val = if self.scale == AxisScale::Reciprocal {
            let anchor = if self.domain_min != 0.0 { self.domain_min } else { self.domain_max };
            if !value.is_finite() || value == 0.0 || (anchor != 0.0 && value.signum() != anchor.signum()) {
                return if value.is_finite() {
                    let safe = self.mapping().reciprocal_zero_clamp_bound(anchor);
                    let g_safe = scale_transform(self.scale, safe).unwrap_or(g_num_lo);
                    let s = transformed_fraction(g_safe.clamp_or_lo(lo, hi), g_min, g_max).unwrap_or(0.0).clamp_or_lo(0.0, 1.0);
                    (self.span_start_pt + s * (self.span_end_pt - self.span_start_pt), true)
                } else {
                    let fallback = if value.is_infinite() && value.is_sign_positive() { g_num_hi } else { g_num_lo };
                    let s = transformed_fraction(fallback, g_min, g_max).unwrap_or(0.0).clamp_or_lo(0.0, 1.0);
                    (self.span_start_pt + s * (self.span_end_pt - self.span_start_pt), true)
                };
            }
            value
        } else {
            value
        };
        let g_val = match scale_transform(self.scale, effective_val) {
            Some(v) if v.is_finite() => v,
            _ => {
                let fallback = if effective_val >= num_hi { g_num_hi } else { g_num_lo };
                let s = transformed_fraction(fallback, g_min, g_max).unwrap_or(0.0).clamp_or_lo(0.0, 1.0);
                return (self.span_start_pt + s * (self.span_end_pt - self.span_start_pt), true);
            }
        };
        let clipped = g_val < lo || g_val > hi;
        let s = transformed_fraction(g_val.clamp_or_lo(lo, hi), g_min, g_max).unwrap_or(0.0).clamp_or_lo(0.0, 1.0);
        (self.span_start_pt + s * (self.span_end_pt - self.span_start_pt), clipped)
    }

    /// Clip a data interval `[v_lo, v_hi]` against this segment and return its mapped point span.
    #[must_use]
    pub fn map_interval(&self, v_lo: f64, v_hi: f64) -> Option<SegmentIntervalPt> {
        if !v_lo.is_finite() || !v_hi.is_finite() {
            return None;
        }
        let seg_lo = self.domain_min.min(self.domain_max);
        let seg_hi = self.domain_min.max(self.domain_max);
        let req_lo = v_lo.min(v_hi);
        let req_hi = v_lo.max(v_hi);
        if req_hi < seg_lo || req_lo > seg_hi {
            return None;
        }
        let clipped_lo = req_lo.max(seg_lo);
        let clipped_hi = req_hi.min(seg_hi);
        let p0 = self.mapping().map_value(clipped_lo, self.span_start_pt, self.span_end_pt)?;
        let p1 = self.mapping().map_value(clipped_hi, self.span_start_pt, self.span_end_pt)?;
        Some(SegmentIntervalPt {
            segment_index: self.segment_index,
            start_pt: p0,
            end_pt: p1,
            clipped_start: req_lo < seg_lo,
            clipped_end: req_hi > seg_hi,
        })
    }
}

/// Result of locating and projecting a data value onto a [`ResolvedAxis`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmentedPointMatch {
    pub segment_index: usize,
    pub coord_pt: f64,
}

/// Mapped sub-interval within a single [`ResolvedSegment`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmentIntervalPt {
    pub segment_index: usize,
    pub start_pt: f64,
    pub end_pt: f64,
    pub clipped_start: bool,
    pub clipped_end: bool,
}

/// Error bar mapped across one or more segments of a [`ResolvedAxis`].
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentedErrorBar {
    pub center: Option<SegmentedPointMatch>,
    pub spans: Vec<SegmentIntervalPt>,
    pub lower_clipped: bool,
    pub upper_clipped: bool,
}

/// Clipped polyline path confined to a single `(x_segment_index, y_segment_index)` plot cell.
#[derive(Debug, Clone, PartialEq)]
pub struct ClippedSegmentPath {
    pub x_segment_index: usize,
    pub y_segment_index: usize,
    pub clip_rect: RectPt,
    pub path: Path2D,
}

/// Complete resolved axis across 1–3 discontinuous segments and their break gaps.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedAxis {
    pub orientation: AxisOrientation,
    pub segments: Vec<ResolvedSegment>,
    pub breaks: Vec<AxisBreakGap>,
    pub axis_start_pt: f64,
    pub axis_end_pt: f64,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum DomainResolveSource<'a> {
    Bounds { data_bounds: Option<(f64, f64)>, autolimit_margin: Option<(f64, f64)> },
    Samples { data_values: &'a [f64], include_zero_if_linear: bool, top_headroom_frac: f64, autolimit_margin: Option<(f64, f64)> },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SampleAxisPolicy {
    pub(crate) include_zero_if_linear: bool,
    pub(crate) top_headroom_frac: f64,
    pub(crate) legacy_v1_axis_mode: bool,
}

impl ResolvedAxis {
    /// Resolve an [`AxisSpec`] over `plot_rect` along `orientation`, clamping invalid domains and
    /// normalizing `length_share` weights into `length_fraction`.
    #[must_use]
    pub fn resolve(
        spec: &AxisSpec,
        orientation: AxisOrientation,
        plot_rect: RectPt,
        data_bounds: Option<(f64, f64)>,
        warnings: &mut Vec<ChartWarning>,
    ) -> Self {
        let (axis_start_pt, axis_end_pt) = match orientation {
            AxisOrientation::Horizontal => (plot_rect.x, plot_rect.right()),
            AxisOrientation::Vertical => (plot_rect.bottom(), plot_rect.y),
        };
        Self::resolve_with_source(
            spec,
            orientation,
            axis_start_pt,
            axis_end_pt,
            DomainResolveSource::Bounds { data_bounds, autolimit_margin: spec.autolimit_margin },
            false,
            warnings,
        )
    }

    /// Resolve an [`AxisSpec`] over an explicit point span with explicit LegacyV1 axis policy.
    #[must_use]
    pub(crate) fn resolve_exact_with_legacy_v1_mode(
        spec: &AxisSpec,
        orientation: AxisOrientation,
        span_pt: (f64, f64),
        exact_bounds: (f64, f64),
        legacy_v1_axis_mode: bool,
        warnings: &mut Vec<ChartWarning>,
    ) -> Self {
        if spec.segments.len() <= 1 {
            let (domain_min, domain_max) = resolve_exact_domain_with_warnings(spec, exact_bounds.0, exact_bounds.1, warnings);
            let seg = spec.segments.first();
            Self {
                orientation,
                segments: vec![ResolvedSegment {
                    segment_index: 0,
                    domain_min,
                    domain_max,
                    scale: seg.map_or(AxisScale::Linear, |s| s.scale),
                    length_fraction: 1.0,
                    span_start_pt: span_pt.0,
                    span_end_pt: span_pt.1,
                    major_tick_interval: seg.and_then(|s| s.major_tick_interval),
                    minor_ticks_per_interval: seg.map_or(0, |s| s.minor_ticks_per_interval),
                    auto_log_minor_ticks: seg.is_none_or(|s| s.auto_log_minor_ticks),
                    zero_dose_anchor: seg.is_some_and(|s| s.zero_dose_anchor),
                    legacy_v1_axis_mode,
                }],
                breaks: Vec::new(),
                axis_start_pt: span_pt.0,
                axis_end_pt: span_pt.1,
            }
        } else {
            Self::resolve_with_source(
                spec,
                orientation,
                span_pt.0,
                span_pt.1,
                DomainResolveSource::Bounds { data_bounds: Some(exact_bounds), autolimit_margin: spec.autolimit_margin },
                legacy_v1_axis_mode,
                warnings,
            )
        }
    }

    /// Resolve a segmented axis directly from raw data samples with explicit headroom and zero-inclusion rules.
    #[must_use]
    pub fn resolve_from_samples(
        spec: &AxisSpec,
        orientation: AxisOrientation,
        span_pt: (f64, f64),
        data_values: &[f64],
        include_zero_if_linear: bool,
        top_headroom_frac: f64,
        warnings: &mut Vec<ChartWarning>,
    ) -> Self {
        Self::resolve_from_samples_with_policy(
            spec,
            orientation,
            span_pt,
            data_values,
            SampleAxisPolicy { include_zero_if_linear, top_headroom_frac, legacy_v1_axis_mode: false },
            warnings,
        )
    }

    /// Resolve a segmented axis from raw samples with explicit LegacyV1 axis policy.
    #[must_use]
    pub(crate) fn resolve_from_samples_with_policy(
        spec: &AxisSpec,
        orientation: AxisOrientation,
        span_pt: (f64, f64),
        data_values: &[f64],
        policy: SampleAxisPolicy,
        warnings: &mut Vec<ChartWarning>,
    ) -> Self {
        Self::resolve_with_source(
            spec,
            orientation,
            span_pt.0,
            span_pt.1,
            DomainResolveSource::Samples {
                data_values,
                include_zero_if_linear: policy.include_zero_if_linear,
                top_headroom_frac: policy.top_headroom_frac,
                autolimit_margin: spec.autolimit_margin,
            },
            policy.legacy_v1_axis_mode,
            warnings,
        )
    }

    fn resolve_with_source(
        spec: &AxisSpec,
        orientation: AxisOrientation,
        axis_start_pt: f64,
        axis_end_pt: f64,
        source: DomainResolveSource<'_>,
        legacy_v1_axis_mode: bool,
        warnings: &mut Vec<ChartWarning>,
    ) -> Self {
        let raw_segments = normalize_segment_slice(&spec.segments, &spec.title, warnings);
        let n = raw_segments.len();
        let total_len = (axis_end_pt - axis_start_pt).abs().max(1.0);
        let dir = if axis_end_pt >= axis_start_pt { 1.0 } else { -1.0 };

        let num_gaps = n.saturating_sub(1);
        let raw_gap = if spec.gap_width_pt.is_finite() && spec.gap_width_pt >= 0.0 { spec.gap_width_pt } else { 8.0 };
        let gap_pt = if num_gaps == 0 { 0.0 } else { raw_gap.min((total_len * 0.25) / (num_gaps as f64)) };
        let usable_len = (total_len - gap_pt * (num_gaps as f64)).max(1.0);

        let shares = normalize_length_shares(&raw_segments);
        let domains = resolve_all_segment_domains(&raw_segments, &shares, source, &spec.title, legacy_v1_axis_mode, warnings);
        let mut resolved = Vec::with_capacity(n);
        let mut breaks = Vec::with_capacity(num_gaps);
        let mut cursor = axis_start_pt;

        for (idx, seg) in raw_segments.iter().enumerate() {
            let fraction = shares.get(idx).copied().unwrap_or(1.0 / (n as f64));
            let seg_len = usable_len * fraction;
            let span_start_pt = cursor;
            let span_end_pt = cursor + dir * seg_len;
            let (domain_min, domain_max) = domains.get(idx).copied().unwrap_or_else(|| default_domain_for_scale(seg.scale, None));

            resolved.push(ResolvedSegment {
                segment_index: idx,
                domain_min,
                domain_max,
                scale: seg.scale,
                length_fraction: fraction,
                span_start_pt,
                span_end_pt,
                major_tick_interval: seg.major_tick_interval,
                minor_ticks_per_interval: seg.minor_ticks_per_interval,
                auto_log_minor_ticks: seg.auto_log_minor_ticks,
                zero_dose_anchor: seg.zero_dose_anchor,
                legacy_v1_axis_mode,
            });

            if idx + 1 < n {
                let gap_start_pt = span_end_pt;
                let gap_end_pt = gap_start_pt + dir * gap_pt;
                breaks.push(AxisBreakGap { after_segment_index: idx, gap_start_pt, gap_end_pt, ornament: spec.break_ornament });
                cursor = gap_end_pt;
            }
        }

        Self { orientation, segments: resolved, breaks, axis_start_pt, axis_end_pt }
    }

    /// Map `value` onto the first matching segment in transformed space, returning `(segment_index, coord_pt)`.
    #[must_use]
    pub fn map_strict_value(&self, value: f64) -> Option<(usize, f64)> {
        for seg in &self.segments {
            if let Some(pt) = seg.map_strict(value) {
                return Some((seg.segment_index, pt));
            }
        }
        None
    }

    /// Map `value` onto the nearest segment (clamping `NaN`, `±Inf`, and out-of-range values).
    #[must_use]
    pub fn map_clamped_to_nearest(&self, value: f64) -> (usize, f64, bool) {
        if let Some((idx, pt)) = self.map_strict_value(value) {
            return (idx, pt, false);
        }
        if value.is_nan() {
            let first = self.segments.first();
            return (first.map_or(0, |s| s.segment_index), first.map_or(0.0, |s| s.span_start_pt), true);
        }
        if value.is_infinite() {
            // ±Inf clamps to the outermost segment end on that side.
            let want_high = value > 0.0;
            let pick = self.segments.iter().max_by(|a, b| {
                let key = |s: &ResolvedSegment| if want_high { s.domain_min.max(s.domain_max) } else { -s.domain_min.min(s.domain_max) };
                key(a).total_cmp(&key(b))
            });
            return match pick {
                Some(seg) => {
                    let bound = if want_high { seg.domain_min.max(seg.domain_max) } else { seg.domain_min.min(seg.domain_max) };
                    let (pt, _) = seg.map_clamped(bound);
                    (seg.segment_index, pt, true)
                }
                None => (0, 0.0, true),
            };
        }
        let mut best_idx = 0;
        let mut best_dist = f64::INFINITY;
        for seg in &self.segments {
            let seg_lo = seg.domain_min.min(seg.domain_max);
            let seg_hi = seg.domain_min.max(seg.domain_max);
            let d = if value < seg_lo {
                (seg_lo - value).abs()
            } else if value > seg_hi {
                (value - seg_hi).abs()
            } else {
                0.0
            };
            if d < best_dist {
                best_dist = d;
                best_idx = seg.segment_index;
            }
        }
        if let Some(seg) = self.segments.get(best_idx) {
            let (pt, clipped) = seg.map_clamped(value);
            (best_idx, pt, clipped)
        } else {
            (0, 0.0, true)
        }
    }

    /// Map `value` onto the first matching segment, returning `None` if it falls in a break gap
    /// or outside every segment.
    #[must_use]
    pub fn map_value(&self, value: f64) -> Option<SegmentedPointMatch> {
        for seg in &self.segments {
            if let Some(coord_pt) = seg.map_value(value) {
                return Some(SegmentedPointMatch { segment_index: seg.segment_index, coord_pt });
            }
        }
        None
    }

    /// Map `value` onto the first matching segment, recording invalid-domain statistics on `diag`.
    #[must_use]
    pub fn map_value_tracked(&self, value: f64, diag: &mut ScaleDiagnostics) -> Option<SegmentedPointMatch> {
        if !value.is_finite() {
            diag.non_finite_skipped += 1;
            return None;
        }
        if let Some(matched) = self.map_value(value) {
            return Some(matched);
        }
        if !self.segments.is_empty() && self.segments.iter().all(|seg| scale_transform(seg.scale, value).is_none()) {
            if let Some(first) = self.segments.first() {
                diag.record_domain_rejection(first.scale, value);
            }
        } else if self
            .segments
            .windows(2)
            .any(|w| matches!(w, [a, b] if value > a.domain_min.max(a.domain_max) && value < b.domain_min.min(b.domain_max)))
        {
            diag.break_gap_skipped += 1;
        } else {
            diag.out_of_segment_skipped += 1;
        }
        None
    }

    /// Invert scene coordinate `coord_pt` back to data space using the segment containing `coord_pt`.
    #[must_use]
    pub fn unmap_coord(&self, coord_pt: f64) -> Option<f64> {
        for seg in &self.segments {
            if seg.contains_coord(coord_pt) {
                return seg.mapping().unmap_coord(coord_pt, seg.span_start_pt, seg.span_end_pt);
            }
        }
        None
    }

    /// Split a data-space interval `[v_start, v_end]` across all overlapping segments.
    #[must_use]
    pub fn map_interval(&self, v_start: f64, v_end: f64) -> Vec<SegmentIntervalPt> {
        let mut out = Vec::new();
        for seg in &self.segments {
            if let Some(interval) = seg.map_interval(v_start, v_end) {
                out.push(interval);
            }
        }
        out
    }

    /// Build the sub-rectangle of `plot_rect` confined to `segment_index` along this axis's
    /// orientation, so broken-axis bars, boxes, whiskers, and violins cannot paint across gaps.
    #[must_use]
    pub fn segment_clip_rect(&self, plot_rect: RectPt, segment_index: usize) -> RectPt {
        let Some(seg) = self.segments.get(segment_index) else {
            return plot_rect;
        };
        let lo = seg.span_start_pt.min(seg.span_end_pt);
        let hi = seg.span_start_pt.max(seg.span_end_pt);
        match self.orientation {
            AxisOrientation::Horizontal => {
                let x0 = lo.max(plot_rect.x);
                let x1 = hi.min(plot_rect.right());
                RectPt::new(x0, plot_rect.y, (x1 - x0).max(0.0), plot_rect.height)
            }
            AxisOrientation::Vertical => {
                let y0 = lo.max(plot_rect.y);
                let y1 = hi.min(plot_rect.bottom());
                RectPt::new(plot_rect.x, y0, plot_rect.width, (y1 - y0).max(0.0))
            }
        }
    }

    /// Map a data point and error-bar bounds `[lower, upper]` across all matching segments,
    /// clamping non-positive log lower bounds to the positive floor with diagnostics.
    #[must_use]
    pub fn map_error_bar(&self, center: f64, lower: f64, upper: f64, diag: &mut ScaleDiagnostics) -> Option<SegmentedErrorBar> {
        if !center.is_finite() {
            diag.non_finite_skipped += 1;
            return None;
        }
        let center_match = self.map_value_tracked(center, diag);
        let first_seg = self.segments.first()?;
        let lower_mapping = self
            .segments
            .iter()
            .min_by(|a, b| a.domain_min.min(a.domain_max).total_cmp(&b.domain_min.min(b.domain_max)))
            .unwrap_or(first_seg)
            .mapping();
        let upper_mapping = self
            .segments
            .iter()
            .max_by(|a, b| a.domain_min.max(a.domain_max).total_cmp(&b.domain_min.max(b.domain_max)))
            .unwrap_or(first_seg)
            .mapping();
        let (safe_lower, lower_clipped) = lower_mapping.clamp_error_bound(center, lower, true, diag);
        let (safe_upper, upper_clipped) = upper_mapping.clamp_error_bound(center, upper, false, diag);
        let lo = safe_lower.min(safe_upper);
        let hi = safe_lower.max(safe_upper);
        let spans = self.map_interval(lo, hi);
        if center_match.is_none() && spans.is_empty() {
            return None;
        }
        Some(SegmentedErrorBar { center: center_match, spans, lower_clipped, upper_clipped })
    }
}

/// Build the axis-aligned clip rectangle for a `(x_seg, y_seg)` pair.
#[must_use]
pub fn segment_cell_rect(x_seg: &ResolvedSegment, y_seg: &ResolvedSegment) -> RectPt {
    let x0 = x_seg.span_start_pt.min(x_seg.span_end_pt);
    let x1 = x_seg.span_start_pt.max(x_seg.span_end_pt);
    let y0 = y_seg.span_start_pt.min(y_seg.span_end_pt);
    let y1 = y_seg.span_start_pt.max(y_seg.span_end_pt);
    RectPt::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

/// Split a data-space polyline into clean per-segment [`ClippedSegmentPath`]s without drawing
/// spurious strokes across axis break gaps.
pub fn split_polyline_across_segments(
    points: &[(f64, f64)],
    x_axis: &ResolvedAxis,
    y_axis: &ResolvedAxis,
    diag: &mut ScaleDiagnostics,
) -> Vec<ClippedSegmentPath> {
    if points.len() < 2 {
        return Vec::new();
    }
    let nx = x_axis.segments.len();
    let ny = y_axis.segments.len();
    let mut cell_paths = vec![Path2D::new(); nx * ny];
    let mut last_pts: Vec<Option<PointPt>> = vec![None; nx * ny];

    for pair in points.windows(2) {
        let [(x0, y0), (x1, y1)] = *pair else { continue };
        if !validate_pair_domains(x0, y0, x1, y1, x_axis, y_axis, diag) {
            last_pts.fill(None);
            continue;
        }
        for (xi, x_seg) in x_axis.segments.iter().enumerate() {
            for (yi, y_seg) in y_axis.segments.iter().enumerate() {
                let cell_idx = xi * ny + yi;
                if let Some((p0, p1)) = clip_edge_to_segment_cell((x0, y0), (x1, y1), x_seg, y_seg) {
                    if let (Some(path), Some(last)) = (cell_paths.get_mut(cell_idx), last_pts.get_mut(cell_idx)) {
                        append_clipped_edge(path, last, p0, p1);
                    }
                } else if let Some(last) = last_pts.get_mut(cell_idx) {
                    *last = None;
                }
            }
        }
    }

    collect_non_empty_cell_paths(x_axis, y_axis, cell_paths)
}

fn validate_pair_domains(x0: f64, y0: f64, x1: f64, y1: f64, x_axis: &ResolvedAxis, y_axis: &ResolvedAxis, diag: &mut ScaleDiagnostics) -> bool {
    let mut ok = true;
    for x in [x0, x1] {
        if x_axis.segments.iter().all(|s| scale_transform(s.scale, x).is_none()) {
            let scale = x_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
            diag.record_domain_rejection(scale, x);
            ok = false;
        }
    }
    for y in [y0, y1] {
        if y_axis.segments.iter().all(|s| scale_transform(s.scale, y).is_none()) {
            let scale = y_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
            diag.record_domain_rejection(scale, y);
            ok = false;
        }
    }
    ok
}

pub(crate) fn clip_edge_to_segment_cell(
    p0: (f64, f64),
    p1: (f64, f64),
    x_seg: &ResolvedSegment,
    y_seg: &ResolvedSegment,
) -> Option<(PointPt, PointPt)> {
    if !p0.0.is_finite() || !p0.1.is_finite() || !p1.0.is_finite() || !p1.1.is_finite() {
        return None;
    }
    if x_seg.scale == AxisScale::Reciprocal {
        let anchor = if x_seg.domain_min != 0.0 { x_seg.domain_min } else { x_seg.domain_max };
        if p0.0 == 0.0 || p1.0 == 0.0 || (anchor != 0.0 && (p0.0.signum() != anchor.signum() || p1.0.signum() != anchor.signum())) {
            return None;
        }
    }
    if y_seg.scale == AxisScale::Reciprocal {
        let anchor = if y_seg.domain_min != 0.0 { y_seg.domain_min } else { y_seg.domain_max };
        if p0.1 == 0.0 || p1.1 == 0.0 || (anchor != 0.0 && (p0.1.signum() != anchor.signum() || p1.1.signum() != anchor.signum())) {
            return None;
        }
    }

    let gx0 = scale_transform(x_seg.scale, p0.0)?;
    let gy0 = scale_transform(y_seg.scale, p0.1)?;
    let gx1 = scale_transform(x_seg.scale, p1.0)?;
    let gy1 = scale_transform(y_seg.scale, p1.1)?;

    let gx_min = scale_transform(x_seg.scale, x_seg.domain_min)?;
    let gx_max = scale_transform(x_seg.scale, x_seg.domain_max)?;
    let gy_min = scale_transform(y_seg.scale, y_seg.domain_min)?;
    let gy_max = scale_transform(y_seg.scale, y_seg.domain_max)?;

    let ((tx0, ty0), (tx1, ty1)) =
        clip_segment_to_box((gx0, gy0), (gx1, gy1), (gx_min.min(gx_max), gy_min.min(gy_max)), (gx_min.max(gx_max), gy_min.max(gy_max)))?;

    let cx0 = map_transformed_to_span(tx0, gx_min, gx_max, x_seg.span_start_pt, x_seg.span_end_pt)?;
    let cy0 = map_transformed_to_span(ty0, gy_min, gy_max, y_seg.span_start_pt, y_seg.span_end_pt)?;
    let cx1 = map_transformed_to_span(tx1, gx_min, gx_max, x_seg.span_start_pt, x_seg.span_end_pt)?;
    let cy1 = map_transformed_to_span(ty1, gy_min, gy_max, y_seg.span_start_pt, y_seg.span_end_pt)?;
    Some((PointPt::new(cx0, cy0), PointPt::new(cx1, cy1)))
}

/// Analytically clip a scene-space segment `(p0, p1)` against `rect`.
pub(crate) fn clip_point_segment_to_rect(p0: PointPt, p1: PointPt, rect: RectPt) -> Option<(PointPt, PointPt)> {
    if !p0.x.is_finite() || !p0.y.is_finite() || !p1.x.is_finite() || !p1.y.is_finite() {
        return None;
    }
    let ((x0, y0), (x1, y1)) = clip_segment_to_box((p0.x, p0.y), (p1.x, p1.y), (rect.x, rect.y), (rect.right(), rect.bottom()))?;
    Some((PointPt::new(x0, y0), PointPt::new(x1, y1)))
}

/// Safe interpolation parameter `t in (0, 1)` where a linear ramp from `a` to `b` crosses `bound`.
fn crossing_t_safe(a: f64, b: f64, bound: f64) -> Option<f64> {
    if !((a < bound && b > bound) || (a > bound && b < bound)) {
        return None;
    }
    let diff = b - a;
    let raw = if diff.is_finite() && diff != 0.0 {
        (bound - a) / diff
    } else {
        let half_diff = b * 0.5 - a * 0.5;
        if !half_diff.is_finite() || half_diff == 0.0 {
            return None;
        }
        (bound * 0.5 - a * 0.5) / half_diff
    };
    raw.is_finite().then(|| raw.clamp_or_lo(0.0, 1.0))
}

/// Safe linear interpolation `(1 - t) * a + t * b` for `t in [0, 1]` that avoids overflow when `b - a`
/// would overflow `f64`.
fn lerp_safe(a: f64, b: f64, t: f64) -> f64 {
    (1.0 - t) * a + t * b
}

/// Clip a data-space edge `(p0, p1)` to the X interval of `x_seg` and clamp its Y trajectory to the
/// Y interval of `y_seg`, splitting at any Y boundary crossings so the resulting page-space polyline
/// traces the exact visible upper/lower boundary of an area fill inside `(x_seg, y_seg)`.
pub(crate) fn clip_edge_for_area_top(p0: (f64, f64), p1: (f64, f64), x_seg: &ResolvedSegment, y_seg: &ResolvedSegment) -> Vec<PointPt> {
    if !p0.0.is_finite() || !p0.1.is_finite() || !p1.0.is_finite() || !p1.1.is_finite() {
        return Vec::new();
    }
    if x_seg.scale == AxisScale::Reciprocal {
        let anchor = if x_seg.domain_min != 0.0 { x_seg.domain_min } else { x_seg.domain_max };
        if p0.0 == 0.0 || p1.0 == 0.0 || (anchor != 0.0 && (p0.0.signum() != anchor.signum() || p1.0.signum() != anchor.signum())) {
            return Vec::new();
        }
    }
    if y_seg.scale == AxisScale::Reciprocal {
        let anchor = if y_seg.domain_min != 0.0 { y_seg.domain_min } else { y_seg.domain_max };
        if p0.1 == 0.0 || p1.1 == 0.0 || (anchor != 0.0 && (p0.1.signum() != anchor.signum() || p1.1.signum() != anchor.signum())) {
            return Vec::new();
        }
    }

    let (Some(mut gx0), Some(mut gy0), Some(mut gx1), Some(mut gy1)) = (
        scale_transform(x_seg.scale, p0.0),
        scale_transform(y_seg.scale, p0.1),
        scale_transform(x_seg.scale, p1.0),
        scale_transform(y_seg.scale, p1.1),
    ) else {
        return Vec::new();
    };
    let (Some(gx_min), Some(gx_max), Some(gy_min), Some(gy_max)) = (
        scale_transform(x_seg.scale, x_seg.domain_min),
        scale_transform(x_seg.scale, x_seg.domain_max),
        scale_transform(y_seg.scale, y_seg.domain_min),
        scale_transform(y_seg.scale, y_seg.domain_max),
    ) else {
        return Vec::new();
    };

    let x_lo = gx_min.min(gx_max);
    let x_hi = gx_min.max(gx_max);
    let y_lo = gy_min.min(gy_max);
    let y_hi = gy_min.max(gy_max);

    if (gx0 < x_lo && gx1 < x_lo) || (gx0 > x_hi && gx1 > x_hi) {
        return Vec::new();
    }
    if gx0 < x_lo {
        let Some(t) = crossing_t_safe(gx0, gx1, x_lo) else { return Vec::new() };
        gy0 = lerp_safe(gy0, gy1, t);
        gx0 = x_lo;
    } else if gx0 > x_hi {
        let Some(t) = crossing_t_safe(gx0, gx1, x_hi) else { return Vec::new() };
        gy0 = lerp_safe(gy0, gy1, t);
        gx0 = x_hi;
    }
    if gx1 < x_lo {
        let Some(t) = crossing_t_safe(gx0, gx1, x_lo) else { return Vec::new() };
        gy1 = lerp_safe(gy0, gy1, t);
        gx1 = x_lo;
    } else if gx1 > x_hi {
        let Some(t) = crossing_t_safe(gx0, gx1, x_hi) else { return Vec::new() };
        gy1 = lerp_safe(gy0, gy1, t);
        gx1 = x_hi;
    }

    let mut ts = Vec::with_capacity(4);
    ts.push(0.0_f64);
    if let Some(t) = crossing_t_safe(gy0, gy1, y_lo)
        && t > 1e-12
        && t < 1.0 - 1e-12
    {
        ts.push(t);
    }
    if let Some(t) = crossing_t_safe(gy0, gy1, y_hi)
        && t > 1e-12
        && t < 1.0 - 1e-12
    {
        ts.push(t);
    }
    ts.push(1.0_f64);
    ts.sort_by(f64::total_cmp);

    let mut pts = Vec::with_capacity(ts.len());
    for t in ts {
        let tx = lerp_safe(gx0, gx1, t);
        let ty = lerp_safe(gy0, gy1, t).clamp_or_lo(y_lo, y_hi);
        let (Some(px), Some(py)) = (
            map_transformed_to_span(tx, gx_min, gx_max, x_seg.span_start_pt, x_seg.span_end_pt),
            map_transformed_to_span(ty, gy_min, gy_max, y_seg.span_start_pt, y_seg.span_end_pt),
        ) else {
            return Vec::new();
        };
        if pts.last().is_none_or(|prev: &PointPt| (prev.x - px).abs() > 1e-6 || (prev.y - py).abs() > 1e-6) {
            pts.push(PointPt::new(px, py));
        }
    }
    if pts.len() < 2 { Vec::new() } else { pts }
}

/// Clip a page-space segment `(p0, p1)` to the X interval of `rect` and clamp its Y trajectory to the
/// Y interval of `rect`, splitting at any Y boundary crossings for area-fill polygon construction.
pub(crate) fn clip_point_segment_for_area_top(p0: PointPt, p1: PointPt, rect: RectPt) -> Vec<PointPt> {
    if !p0.x.is_finite() || !p0.y.is_finite() || !p1.x.is_finite() || !p1.y.is_finite() {
        return Vec::new();
    }
    let x_lo = rect.x;
    let x_hi = rect.right();
    let y_lo = rect.y;
    let y_hi = rect.bottom();
    let (mut x0, mut y0) = (p0.x, p0.y);
    let (mut x1, mut y1) = (p1.x, p1.y);

    if (x0 < x_lo && x1 < x_lo) || (x0 > x_hi && x1 > x_hi) {
        return Vec::new();
    }
    if x0 < x_lo {
        let Some(t) = crossing_t_safe(x0, x1, x_lo) else { return Vec::new() };
        y0 = lerp_safe(y0, y1, t);
        x0 = x_lo;
    } else if x0 > x_hi {
        let Some(t) = crossing_t_safe(x0, x1, x_hi) else { return Vec::new() };
        y0 = lerp_safe(y0, y1, t);
        x0 = x_hi;
    }
    if x1 < x_lo {
        let Some(t) = crossing_t_safe(x0, x1, x_lo) else { return Vec::new() };
        y1 = lerp_safe(y0, y1, t);
        x1 = x_lo;
    } else if x1 > x_hi {
        let Some(t) = crossing_t_safe(x0, x1, x_hi) else { return Vec::new() };
        y1 = lerp_safe(y0, y1, t);
        x1 = x_hi;
    }

    let mut ts = Vec::with_capacity(4);
    ts.push(0.0_f64);
    if let Some(t) = crossing_t_safe(y0, y1, y_lo)
        && t > 1e-12
        && t < 1.0 - 1e-12
    {
        ts.push(t);
    }
    if let Some(t) = crossing_t_safe(y0, y1, y_hi)
        && t > 1e-12
        && t < 1.0 - 1e-12
    {
        ts.push(t);
    }
    ts.push(1.0_f64);
    ts.sort_by(f64::total_cmp);

    let mut pts = Vec::with_capacity(ts.len());
    for t in ts {
        let px = lerp_safe(x0, x1, t);
        let py = lerp_safe(y0, y1, t).clamp_or_lo(y_lo, y_hi);
        if pts.last().is_none_or(|prev: &PointPt| (prev.x - px).abs() > 1e-6 || (prev.y - py).abs() > 1e-6) {
            pts.push(PointPt::new(px, py));
        }
    }
    if pts.len() < 2 { Vec::new() } else { pts }
}

/// Overflow-safe, cancellation-free analytic line clipping against `[b_min, b_max]` (Cohen–Sutherland
/// with endpoint-relative interpolation so extreme outliers like `±1e300`/`±1e308` retain exact slopes).
fn clip_segment_to_box(p0: (f64, f64), p1: (f64, f64), b_min: (f64, f64), b_max: (f64, f64)) -> Option<((f64, f64), (f64, f64))> {
    const LEFT: u8 = 1;
    const RIGHT: u8 = 2;
    const BOTTOM: u8 = 4;
    const TOP: u8 = 8;

    let outcode = |x: f64, y: f64| -> u8 {
        let mut c = 0_u8;
        if x < b_min.0 {
            c |= LEFT;
        } else if x > b_max.0 {
            c |= RIGHT;
        }
        if y < b_min.1 {
            c |= BOTTOM;
        } else if y > b_max.1 {
            c |= TOP;
        }
        c
    };

    let (mut x0, mut y0) = p0;
    let (mut x1, mut y1) = p1;
    if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
        return None;
    }
    let mut c0 = outcode(x0, y0);
    let mut c1 = outcode(x1, y1);

    for _ in 0..8 {
        if (c0 | c1) == 0 {
            return Some(((x0, y0), (x1, y1)));
        }
        if (c0 & c1) != 0 {
            return None;
        }
        let out = if c0 != 0 { c0 } else { c1 };
        let (nx, ny) = if (out & TOP) != 0 {
            (interp_coord_safe(y0, y1, b_max.1, x0, x1)?, b_max.1)
        } else if (out & BOTTOM) != 0 {
            (interp_coord_safe(y0, y1, b_min.1, x0, x1)?, b_min.1)
        } else if (out & RIGHT) != 0 {
            (b_max.0, interp_coord_safe(x0, x1, b_max.0, y0, y1)?)
        } else {
            (b_min.0, interp_coord_safe(x0, x1, b_min.0, y0, y1)?)
        };
        if !nx.is_finite() || !ny.is_finite() {
            return None;
        }
        if out == c0 {
            x0 = nx;
            y0 = ny;
            c0 = outcode(x0, y0);
        } else {
            x1 = nx;
            y1 = ny;
            c1 = outcode(x1, y1);
        }
    }

    if (c0 | c1) == 0 { Some(((x0, y0), (x1, y1))) } else { None }
}

fn interp_coord_safe(a0: f64, a1: f64, a_edge: f64, b0: f64, b1: f64) -> Option<f64> {
    let da = a1 - a0;
    let db = b1 - b0;
    if da.is_finite() && db.is_finite() {
        if da.abs() <= 1e-300 {
            return None;
        }
        let d0 = (a_edge - a0).abs();
        let d1 = (a1 - a_edge).abs();
        let res = if d0 <= d1 {
            let t = (a_edge - a0) / da;
            b0 + t * db
        } else {
            let s = (a1 - a_edge) / da;
            b1 - s * db
        };
        return res.is_finite().then_some(res);
    }
    let half_da = 0.5 * a1 - 0.5 * a0;
    if !half_da.is_finite() || half_da.abs() <= 1e-300 {
        return None;
    }
    let d0 = (0.5 * a_edge - 0.5 * a0).abs();
    let d1 = (0.5 * a1 - 0.5 * a_edge).abs();
    let half_db = 0.5 * b1 - 0.5 * b0;
    let res = if d0 <= d1 {
        let t = (0.5 * a_edge - 0.5 * a0) / half_da;
        if db.is_finite() { b0 + t * db } else { 2.0 * (0.5 * b0 + t * half_db) }
    } else {
        let s = (0.5 * a1 - 0.5 * a_edge) / half_da;
        if db.is_finite() { b1 - s * db } else { 2.0 * (0.5 * b1 - s * half_db) }
    };
    res.is_finite().then_some(res)
}

fn map_transformed_to_span(t_val: f64, t_min: f64, t_max: f64, span_start: f64, span_end: f64) -> Option<f64> {
    let u = transformed_fraction(t_val, t_min, t_max)?.clamp_or_lo(0.0, 1.0);
    let out = span_start + u * (span_end - span_start);
    out.is_finite().then_some(out)
}

fn append_clipped_edge(path: &mut Path2D, last_pt: &mut Option<PointPt>, p0: PointPt, p1: PointPt) {
    let same_start = last_pt.is_some_and(|prev| (prev.x - p0.x).abs() <= 1e-4 && (prev.y - p0.y).abs() <= 1e-4);
    if !same_start {
        path.commands.push(PathCmd::MoveTo(p0));
    }
    path.commands.push(PathCmd::LineTo(p1));
    *last_pt = Some(p1);
}

fn collect_non_empty_cell_paths(x_axis: &ResolvedAxis, y_axis: &ResolvedAxis, cell_paths: Vec<Path2D>) -> Vec<ClippedSegmentPath> {
    let ny = y_axis.segments.len();
    let mut out = Vec::new();
    for (xi, x_seg) in x_axis.segments.iter().enumerate() {
        for (yi, y_seg) in y_axis.segments.iter().enumerate() {
            if let Some(path) = cell_paths.get(xi * ny + yi)
                && !path.is_empty()
            {
                out.push(ClippedSegmentPath {
                    x_segment_index: xi,
                    y_segment_index: yi,
                    clip_rect: segment_cell_rect(x_seg, y_seg),
                    path: path.clone(),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use curvebook_math::AxisScale;

    use super::{AxisOrientation, ResolvedAxis, ResolvedSegment, ScaleDiagnostics, crossing_t_safe, validate_pair_domains};

    fn single_seg_axis(orientation: AxisOrientation, scale: AxisScale, domain_min: f64, domain_max: f64) -> ResolvedAxis {
        ResolvedAxis {
            orientation,
            segments: vec![ResolvedSegment {
                segment_index: 0,
                domain_min,
                domain_max,
                scale,
                length_fraction: 1.0,
                span_start_pt: 0.0,
                span_end_pt: 100.0,
                major_tick_interval: None,
                minor_ticks_per_interval: 0,
                auto_log_minor_ticks: false,
                zero_dose_anchor: false,
                legacy_v1_axis_mode: false,
            }],
            breaks: Vec::new(),
            axis_start_pt: 0.0,
            axis_end_pt: 100.0,
        }
    }

    #[test]
    fn validate_pair_domains_rejects_out_of_domain_endpoints_and_records_diagnostics() {
        let x_log = single_seg_axis(AxisOrientation::Horizontal, AxisScale::Log10, 1.0, 100.0);
        let y_log = single_seg_axis(AxisOrientation::Vertical, AxisScale::Log10, 1.0, 100.0);

        let mut diag_ok = ScaleDiagnostics::default();
        assert!(validate_pair_domains(2.0, 5.0, 20.0, 50.0, &x_log, &y_log, &mut diag_ok));
        let mut w_ok = Vec::new();
        diag_ok.emit_warnings("XY", &mut w_ok);
        assert!(w_ok.is_empty());

        let mut diag_bad_x = ScaleDiagnostics::default();
        assert!(!validate_pair_domains(-1.0, 5.0, 20.0, 50.0, &x_log, &y_log, &mut diag_bad_x));
        let mut w_bad_x = Vec::new();
        diag_bad_x.emit_warnings("X", &mut w_bad_x);
        assert!(!w_bad_x.is_empty());

        let mut diag_bad_y = ScaleDiagnostics::default();
        assert!(!validate_pair_domains(2.0, 5.0, 20.0, 0.0, &x_log, &y_log, &mut diag_bad_y));
        let mut w_bad_y = Vec::new();
        diag_bad_y.emit_warnings("Y", &mut w_bad_y);
        assert!(!w_bad_y.is_empty());
    }

    #[test]
    fn crossing_t_safe_computes_exact_fraction_and_handles_large_spans() {
        assert_eq!(crossing_t_safe(1.0, 5.0, 0.0), None);
        assert_eq!(crossing_t_safe(1.0, 5.0, 1.0), None);

        let t = crossing_t_safe(0.0, 10.0, 2.5).expect("crossing in (0, 1)");
        assert!((t - 0.25).abs() < 1e-12, "expected 0.25, got {t}");

        let t_rev = crossing_t_safe(10.0, 0.0, 2.5).expect("reverse crossing");
        assert!((t_rev - 0.75).abs() < 1e-12, "expected 0.75, got {t_rev}");

        let t_huge = crossing_t_safe(-1.0e308, 1.0e308, 0.0).expect("overflow-safe crossing");
        assert!((t_huge - 0.5).abs() < 1e-12, "expected 0.5, got {t_huge}");
    }
}
