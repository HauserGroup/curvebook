//! Guarded axis-scale transformations, inverse mappings, diagnostics, and error-bar clamping.

use curvebook_math::dist::{norm_cdf, norm_ppf};
use curvebook_math::{AxisScale, LogitDomain};

use super::{LOG_POSITIVE_FLOOR_DEFAULT, MIN_FINITE_AXIS_SPAN};
use crate::scene::ChartWarning;

// ============================================================================
// 1. Guarded Scale Mapping, Inverse Mapping, Diagnostics & Error-Bar Clamping
// ============================================================================

/// Aggregated counts of non-fatal domain anomalies encountered while mapping data onto an axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScaleDiagnostics {
    pub non_positive_log_skipped: usize,
    pub zero_log_skipped: usize,
    pub log_error_bars_clamped: usize,
    pub out_of_domain_logit_skipped: usize,
    pub out_of_domain_probit_skipped: usize,
    pub zero_reciprocal_skipped: usize,
    pub non_finite_skipped: usize,
    pub boundary_clamped: usize,
    pub break_gap_skipped: usize,
    pub out_of_segment_skipped: usize,
}

impl ScaleDiagnostics {
    /// True when zero domain anomalies occurred.
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.non_positive_log_skipped == 0
            && self.zero_log_skipped == 0
            && self.log_error_bars_clamped == 0
            && self.out_of_domain_logit_skipped == 0
            && self.out_of_domain_probit_skipped == 0
            && self.zero_reciprocal_skipped == 0
            && self.non_finite_skipped == 0
            && self.boundary_clamped == 0
            && self.break_gap_skipped == 0
            && self.out_of_segment_skipped == 0
    }

    /// Record a domain rejection matching `scale` when `value` failed forward transformation.
    pub fn record_domain_rejection(&mut self, scale: AxisScale, value: f64) {
        if !value.is_finite() {
            self.non_finite_skipped += 1;
            return;
        }
        match scale {
            AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln => {
                self.non_positive_log_skipped += 1;
                if value == 0.0 {
                    self.zero_log_skipped += 1;
                }
            }
            AxisScale::Logit(_) => self.out_of_domain_logit_skipped += 1,
            AxisScale::Probit => self.out_of_domain_probit_skipped += 1,
            AxisScale::Reciprocal => self.zero_reciprocal_skipped += 1,
            AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => {}
        }
    }

    /// Flush non-zero anomaly counters as structured [`ChartWarning`] entries into `warnings`.
    pub fn emit_warnings(&self, axis_label: &str, warnings: &mut Vec<ChartWarning>) {
        if self.non_positive_log_skipped > 0 {
            let msg = if self.zero_log_skipped > 0 && axis_label.eq_ignore_ascii_case("X") {
                format!(
                    "skipped {} non-positive value(s) on log axis '{axis_label}' ({} exact X = 0 value(s) omitted; enable a broken zero-dose axis to display dose 0)",
                    self.non_positive_log_skipped, self.zero_log_skipped
                )
            } else {
                format!("skipped {} non-positive value(s) on log axis '{axis_label}'", self.non_positive_log_skipped)
            };
            warnings.push(ChartWarning::new("non_positive_on_log_axis", msg));
        }
        if self.log_error_bars_clamped > 0 {
            warnings.push(ChartWarning::new(
                "log_error_bar_clamped",
                format!("clamped {} lower error-bar bound(s) to positive floor on log axis '{axis_label}'", self.log_error_bars_clamped),
            ));
        }
        if self.out_of_domain_logit_skipped > 0 {
            warnings.push(ChartWarning::new(
                "out_of_domain_logit",
                format!("skipped {} out-of-domain value(s) on logit axis '{axis_label}'", self.out_of_domain_logit_skipped),
            ));
        }
        if self.out_of_domain_probit_skipped > 0 {
            warnings.push(ChartWarning::new(
                "out_of_domain_probit",
                format!("skipped {} out-of-domain value(s) on probit axis '{axis_label}'", self.out_of_domain_probit_skipped),
            ));
        }
        if self.zero_reciprocal_skipped > 0 {
            warnings.push(ChartWarning::new(
                "zero_on_reciprocal_axis",
                format!("skipped {} zero value(s) on reciprocal (1/X) axis '{axis_label}'", self.zero_reciprocal_skipped),
            ));
        }
        if self.non_finite_skipped > 0 {
            warnings.push(ChartWarning::new(
                "non_finite_axis_value",
                format!("skipped {} non-finite value(s) on axis '{axis_label}'", self.non_finite_skipped),
            ));
        }
        if self.boundary_clamped > 0 {
            warnings.push(ChartWarning::new(
                "error_bar_domain_clamped",
                format!("clamped {} error-bar bound(s) to valid scale domain on axis '{axis_label}'", self.boundary_clamped),
            ));
        }
        if self.break_gap_skipped > 0 {
            warnings.push(ChartWarning::new(
                "axis_break_gap_skipped",
                format!("skipped {} observation(s) falling inside a broken-axis gap on axis '{axis_label}'", self.break_gap_skipped),
            ));
        }
        if self.out_of_segment_skipped > 0 {
            warnings.push(ChartWarning::new(
                "axis_segment_out_of_range",
                format!("skipped {} observation(s) outside explicit bounds on axis '{axis_label}'", self.out_of_segment_skipped),
            ));
        }
    }
}

/// Result of mapping a point and its `[lower, upper]` error-bar bounds onto a single axis span.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ErrorBarMappedPt {
    pub center_pt: f64,
    pub lower_pt: f64,
    pub upper_pt: f64,
    pub lower_clipped: bool,
    pub upper_clipped: bool,
}

/// Guarded forward transform `g(u)` across all [`AxisScale`] variants, explicitly invoking
/// `curvebook_math` inverse normal CDF (`norm_ppf`) for [`AxisScale::Probit`].
#[must_use]
pub fn scale_transform(scale: AxisScale, value: f64) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    match scale {
        AxisScale::Probit => {
            if !(value > 0.0 && value < 100.0) {
                return None;
            }
            norm_ppf(value / 100.0).ok().filter(|t| t.is_finite())
        }
        _ => scale.transform(value),
    }
}

/// Guarded inverse transform `g^{-1}(t)` across all [`AxisScale`] variants, using
/// `curvebook_math::dist::norm_cdf` for [`AxisScale::Probit`].
#[must_use]
pub fn scale_inverse(scale: AxisScale, transformed: f64) -> Option<f64> {
    if !transformed.is_finite() {
        return None;
    }
    match scale {
        AxisScale::Probit => {
            let pct = 100.0 * norm_cdf(transformed);
            pct.is_finite().then_some(pct)
        }
        _ => scale.inverse(transformed),
    }
}

/// Compute `(t_val - t_min) / (t_max - t_min)` without overflowing intermediate differences
/// when endpoints span extreme finite magnitudes (e.g. `[-1e308, 1e308]`).
pub(super) fn transformed_fraction(t_val: f64, t_min: f64, t_max: f64) -> Option<f64> {
    if !t_val.is_finite() || !t_min.is_finite() || !t_max.is_finite() {
        return None;
    }
    let denom = t_max - t_min;
    let num = t_val - t_min;
    if denom.is_finite() && num.is_finite() {
        if denom.abs() <= MIN_FINITE_AXIS_SPAN {
            return None;
        }
        let u = num / denom;
        return u.is_finite().then_some(u);
    }
    let half_denom = 0.5 * t_max - 0.5 * t_min;
    if !half_denom.is_finite() || half_denom.abs() <= MIN_FINITE_AXIS_SPAN {
        return None;
    }
    let half_num = 0.5 * t_val - 0.5 * t_min;
    if !half_num.is_finite() {
        return None;
    }
    let u = half_num / half_denom;
    u.is_finite().then_some(u)
}

/// Interpolate `t_min + u * (t_max - t_min)` without intermediate overflow on extreme spans.
pub(super) fn interpolate_transformed(u: f64, t_min: f64, t_max: f64) -> Option<f64> {
    if !u.is_finite() || !t_min.is_finite() || !t_max.is_finite() {
        return None;
    }
    let denom = t_max - t_min;
    if denom.is_finite() {
        if denom.abs() <= MIN_FINITE_AXIS_SPAN {
            return None;
        }
        let t_val = t_min + u * denom;
        return t_val.is_finite().then_some(t_val);
    }
    let half_denom = 0.5 * t_max - 0.5 * t_min;
    if !half_denom.is_finite() || half_denom.abs() <= MIN_FINITE_AXIS_SPAN {
        return None;
    }
    let half_t = 0.5 * t_min + u * half_denom;
    let t_val = 2.0 * half_t;
    t_val.is_finite().then_some(t_val)
}

/// Continuous mapping of a single axis domain `[min, max]` under [`AxisScale`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisMapping {
    pub min: f64,
    pub max: f64,
    pub scale: AxisScale,
}

impl AxisMapping {
    /// Project `value` onto `[span_start, span_end]` in scene points, returning `None` if invalid.
    #[must_use]
    pub fn map_value(self, value: f64, span_start: f64, span_end: f64) -> Option<f64> {
        if !span_start.is_finite() || !span_end.is_finite() {
            return None;
        }
        let t_min = scale_transform(self.scale, self.min)?;
        let t_max = scale_transform(self.scale, self.max)?;
        let t_val = scale_transform(self.scale, value)?;
        let u = transformed_fraction(t_val, t_min, t_max)?;
        let pt = span_start + u * (span_end - span_start);
        pt.is_finite().then_some(pt)
    }

    /// Invert scene coordinate `coord_pt` along `[span_start, span_end]` back into data space.
    #[must_use]
    pub fn unmap_coord(self, coord_pt: f64, span_start: f64, span_end: f64) -> Option<f64> {
        if !coord_pt.is_finite() || !span_start.is_finite() || !span_end.is_finite() {
            return None;
        }
        let span = span_end - span_start;
        if !span.is_finite() || span.abs() <= MIN_FINITE_AXIS_SPAN {
            return None;
        }
        let t_min = scale_transform(self.scale, self.min)?;
        let t_max = scale_transform(self.scale, self.max)?;
        let u = (coord_pt - span_start) / span;
        let t_val = interpolate_transformed(u, t_min, t_max)?;
        scale_inverse(self.scale, t_val)
    }

    /// Map `value` onto `[span_start, span_end]`, recording domain rejections on `diag`.
    #[must_use]
    pub fn map_value_tracked(self, value: f64, span_start: f64, span_end: f64, diag: &mut ScaleDiagnostics) -> Option<f64> {
        if !value.is_finite() {
            diag.non_finite_skipped += 1;
            return None;
        }
        if scale_transform(self.scale, value).is_none() {
            diag.record_domain_rejection(self.scale, value);
            return None;
        }
        self.map_value(value, span_start, span_end)
    }

    /// Map `value` onto `[span_start, span_end]` and immediately append any warning to `warnings`.
    #[must_use]
    pub fn map_value_checked(self, value: f64, span_start: f64, span_end: f64, axis_label: &str, warnings: &mut Vec<ChartWarning>) -> Option<f64> {
        let mut diag = ScaleDiagnostics::default();
        let out = self.map_value_tracked(value, span_start, span_end, &mut diag);
        diag.emit_warnings(axis_label, warnings);
        out
    }

    /// Strictly positive domain floor used when clamping lower error-bar whiskers on log scales.
    #[must_use]
    pub fn positive_floor(self) -> f64 {
        match (self.min.is_finite() && self.min > 0.0, self.max.is_finite() && self.max > 0.0) {
            (true, true) => self.min.min(self.max),
            (true, false) => self.min,
            (false, true) => self.max,
            (false, false) => LOG_POSITIVE_FLOOR_DEFAULT,
        }
    }

    /// Map `(center, lower, upper)` onto `[span_start, span_end]`, clamping non-positive lower
    /// bounds on log axes to the positive axis floor and guarding logit/probit/reciprocal limits.
    #[must_use]
    pub fn map_error_bar(
        self,
        center: f64,
        lower: f64,
        upper: f64,
        span_start: f64,
        span_end: f64,
        diag: &mut ScaleDiagnostics,
    ) -> Option<ErrorBarMappedPt> {
        let center_pt = self.map_value_tracked(center, span_start, span_end, diag)?;
        let (safe_lower, lower_clipped) = self.clamp_error_bound(center, lower, true, diag);
        let (safe_upper, upper_clipped) = self.clamp_error_bound(center, upper, false, diag);
        let lower_pt = self.map_value(safe_lower, span_start, span_end).unwrap_or(center_pt);
        let upper_pt = self.map_value(safe_upper, span_start, span_end).unwrap_or(center_pt);
        Some(ErrorBarMappedPt { center_pt, lower_pt, upper_pt, lower_clipped, upper_clipped })
    }

    /// Map `(center, lower, upper)` onto `[span.0, span.1]` and flush any clamping warnings.
    #[must_use]
    pub fn map_error_bar_checked(
        self,
        center: f64,
        lower: f64,
        upper: f64,
        span: (f64, f64),
        axis_label: &str,
        warnings: &mut Vec<ChartWarning>,
    ) -> Option<ErrorBarMappedPt> {
        let mut diag = ScaleDiagnostics::default();
        let out = self.map_error_bar(center, lower, upper, span.0, span.1, &mut diag);
        diag.emit_warnings(axis_label, warnings);
        out
    }

    /// Closest-to-zero bound within `[self.min, self.max]` sharing `center`'s sign on reciprocal axes.
    pub(crate) fn reciprocal_zero_clamp_bound(self, center: f64) -> f64 {
        let same_sign = |v: f64| v.is_finite() && ((center > 0.0 && v > 0.0) || (center < 0.0 && v < 0.0));
        let bound = match (same_sign(self.min), same_sign(self.max)) {
            (true, true) => {
                if center > 0.0 {
                    self.min.min(self.max)
                } else {
                    self.min.max(self.max)
                }
            }
            (true, false) => self.min,
            (false, true) => self.max,
            (false, false) => center,
        };
        if center > 0.0 {
            bound.min(center)
        } else if center < 0.0 {
            bound.max(center)
        } else {
            bound
        }
    }

    pub(super) fn clamp_error_bound(self, center: f64, bound: f64, is_lower: bool, diag: &mut ScaleDiagnostics) -> (f64, bool) {
        if !bound.is_finite() {
            diag.non_finite_skipped += 1;
            return (center, true);
        }
        match self.scale {
            AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln => {
                if bound <= 0.0 {
                    let floor = self.positive_floor();
                    if is_lower {
                        diag.log_error_bars_clamped += 1;
                        let safe = if center.is_finite() && center > 0.0 { floor.min(center) } else { floor };
                        return (safe, true);
                    }
                    diag.non_positive_log_skipped += 1;
                    let safe = if center.is_finite() && center > 0.0 { center } else { floor };
                    return (safe, true);
                }
                (bound, false)
            }
            AxisScale::Logit(LogitDomain::Proportion) => clamp_open_interval(center, bound, (self.min, self.max), (0.0, 1.0), 1e-6, diag),
            AxisScale::Logit(LogitDomain::Percent) | AxisScale::Probit => {
                clamp_open_interval(center, bound, (self.min, self.max), (0.0, 100.0), 1e-4, diag)
            }
            AxisScale::Reciprocal => {
                if bound == 0.0 || (bound.signum() != center.signum() && center != 0.0) {
                    diag.boundary_clamped += 1;
                    return (self.reciprocal_zero_clamp_bound(center), true);
                }
                (bound, false)
            }
            AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => (bound, false),
        }
    }
}

fn clamp_open_interval(
    center: f64,
    bound: f64,
    (dom_min, dom_max): (f64, f64),
    (lo_open, hi_open): (f64, f64),
    eps: f64,
    diag: &mut ScaleDiagnostics,
) -> (f64, bool) {
    let floor = if dom_min.is_finite() && dom_min > lo_open && dom_min < hi_open { dom_min } else { lo_open + eps };
    let ceil = if dom_max.is_finite() && dom_max > lo_open && dom_max < hi_open { dom_max } else { hi_open - eps };
    let center_in_open = center.is_finite() && center > lo_open && center < hi_open;
    if bound <= lo_open {
        diag.boundary_clamped += 1;
        let lo_clamp = floor.min(ceil);
        (if center_in_open { lo_clamp.min(center) } else { lo_clamp }, true)
    } else if bound >= hi_open {
        diag.boundary_clamped += 1;
        let hi_clamp = floor.max(ceil);
        (if center_in_open { hi_clamp.max(center) } else { hi_clamp }, true)
    } else {
        (bound, false)
    }
}

#[cfg(test)]
mod error_bar_clamp_tests {
    use super::{AxisMapping, ScaleDiagnostics};
    use curvebook_math::{AxisScale, LogitDomain};

    #[test]
    fn off_scale_error_bar_clamping_never_inverts_bounds() {
        // Log axes: off-scale low point (0 < center < min, lower <= 0) must not clamp lower above center.
        for scale in [AxisScale::Log10, AxisScale::Log2, AxisScale::Ln] {
            let m = AxisMapping { scale, min: 10.0, max: 1000.0 };
            let mut diag = ScaleDiagnostics::default();
            let mapped = m.map_error_bar(2.0, -1.0, 5.0, 0.0, 100.0, &mut diag).expect("positive center maps");
            assert!(mapped.lower_clipped && !mapped.upper_clipped, "{scale:?}");
            assert!(mapped.lower_pt <= mapped.center_pt + 1e-12, "{scale:?}: lower_pt={} > center_pt={}", mapped.lower_pt, mapped.center_pt);
            assert!(mapped.upper_pt >= mapped.center_pt - 1e-12, "{scale:?}: upper_pt={} < center_pt={}", mapped.upper_pt, mapped.center_pt);

            // Non-positive upper bound on off-scale positive center must clamp to center (never upward to floor).
            let mut d_up = ScaleDiagnostics::default();
            let up_bad = m.map_error_bar(5.0, 2.0, -1.0, 0.0, 100.0, &mut d_up).expect("positive center maps");
            assert!(up_bad.upper_clipped && (up_bad.upper_pt - up_bad.center_pt).abs() <= 1e-12, "{scale:?}: {up_bad:?}");
        }

        // Logit/Probit: off-scale low and off-scale high points never invert safe bounds past center.
        for (scale, min, max, lo_c, hi_c, hi_out) in [
            (AxisScale::Logit(LogitDomain::Proportion), 0.2, 0.8, 0.1, 0.9, 1.0),
            (AxisScale::Logit(LogitDomain::Percent), 20.0, 80.0, 10.0, 90.0, 100.0),
            (AxisScale::Probit, 20.0, 80.0, 10.0, 90.0, 100.0),
        ] {
            let m = AxisMapping { scale, min, max };
            let mut d_lo = ScaleDiagnostics::default();
            let low_pt = m.map_error_bar(lo_c, 0.0, min, 0.0, 100.0, &mut d_lo).expect("lo center maps");
            assert!(low_pt.lower_clipped && low_pt.lower_pt <= low_pt.center_pt + 1e-12, "{scale:?}: {low_pt:?}");
            let mut d_hi = ScaleDiagnostics::default();
            let high_pt = m.map_error_bar(hi_c, max, hi_out, 0.0, 100.0, &mut d_hi).expect("hi center maps");
            assert!(high_pt.upper_clipped && high_pt.upper_pt >= high_pt.center_pt - 1e-12, "{scale:?}: {high_pt:?}");
        }

        // Reciprocal: off-scale positive center (0 < center < min) with lower <= 0 clamps at <= center.
        let rec = AxisMapping { scale: AxisScale::Reciprocal, min: 1.0, max: 10.0 };
        assert!(rec.reciprocal_zero_clamp_bound(0.5) <= 0.5);
        assert!(rec.reciprocal_zero_clamp_bound(2.0) <= 2.0);
    }
}
