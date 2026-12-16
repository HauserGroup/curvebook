use curvebook_doc::TickLabelFormat;
use curvebook_math::{AxisScale, SafeClamp};
use curvebook_text::{ExportTypography, LocaleNumberPolicy, RichText, parse_markup};

use super::super::segments::ResolvedSegment;
use super::{
    SegmentTickLabelSpec, clean_tick_residual, clean_zero, compute_segment_tick_values_with_step, format_segment_major_ticks, format_signed_int,
    thin_overlapping_major_ticks,
};
use crate::scene::ChartWarning;

/// Scientific order-of-magnitude multiplier (`× 10ⁿ`) factored out of linear tick labels and
/// anchored once at the axis end.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AxisScientificMultiplier {
    pub exponent: i32,
    pub rich: RichText,
}

/// Format `×10<sup>n</sup>` using `policy.minus_sign` for negative exponents.
#[must_use]
pub(crate) fn format_scientific_multiplier_rich(exponent: i32, policy: &LocaleNumberPolicy) -> RichText {
    let exp_str = format_signed_int(exponent, policy);
    parse_markup(&format!("\u{00D7}10<sup>{exp_str}</sup>"))
}

fn scale_down_pow10(v: f64, exp: i32) -> f64 {
    if !v.is_finite() || v == 0.0 || exp == 0 {
        return clean_zero(v);
    }
    if exp.abs() <= 300 {
        clean_zero(v / 10.0_f64.powi(exp))
    } else {
        let half = exp / 2;
        let rem = exp - half;
        clean_zero((v / 10.0_f64.powi(half)) / 10.0_f64.powi(rem))
    }
}

/// Determine whether `majors` on a linear decimal axis warrant factoring out a shared `10^n`
/// axis-end multiplier, returning `Some(n)` when `n != 0`.
pub(crate) fn detect_linear_scientific_multiplier_exponent(
    majors: &[f64],
    scale: AxisScale,
    tick_format: TickLabelFormat,
) -> Option<i32> {
    if scale != AxisScale::Linear || !matches!(tick_format, TickLabelFormat::Decimal | TickLabelFormat::AbsoluteDecimal) {
        return None;
    }
    let has_out_of_band = majors.iter().any(|&v| v.is_finite() && v != 0.0 && !(1e-4..1e6).contains(&v.abs()));
    if !has_out_of_band {
        return None;
    }
    let max_abs = majors.iter().copied().filter(|v| v.is_finite()).map(f64::abs).fold(0.0_f64, f64::max);
    if !max_abs.is_finite() || max_abs <= 0.0 {
        return None;
    }
    let probed = if max_abs <= f64::MAX / (1.0 + 1e-12) { max_abs * (1.0 + 1e-12) } else { max_abs };
    let exp_f = probed.log10().floor();
    if !exp_f.is_finite() {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    let exp = (exp_f.clamp_or_lo(-308.0, 308.0)) as i32;
    (exp != 0).then_some(exp)
}

pub(crate) type MajorTickEntry = (f64, f64, RichText);
pub(crate) type SegmentTicksWithMultiplier = (Vec<MajorTickEntry>, Vec<f64>, Option<AxisScientificMultiplier>);

/// Compute segment major ticks, minor ticks, and an optional axis-end scientific multiplier (`× 10ⁿ`).
pub(crate) fn compute_segment_major_ticks_with_multiplier(
    seg: &ResolvedSegment,
    spec: &SegmentTickLabelSpec<'_>,
    allow_multiplier: bool,
    warnings: &mut Vec<ChartWarning>,
    typography: &ExportTypography,
) -> SegmentTicksWithMultiplier {
    let SegmentTickLabelSpec { is_horizontal, tick_angle_deg, tick_format, policy, auto_log_minor_ticks } = *spec;
    let (majors, minors, step) = compute_segment_tick_values_with_step(seg, None, auto_log_minor_ticks, warnings);

    let (labels, multiplier) = if allow_multiplier
        && let Some(exp) = detect_linear_scientific_multiplier_exponent(&majors, seg.scale, tick_format)
    {
        let scaled_step = step.map(|s| scale_down_pow10(s, exp).abs()).filter(|s| s.is_finite() && *s > 0.0);
        let scaled_majors: Vec<f64> = majors
            .iter()
            .map(|&v| {
                let sv = scale_down_pow10(v, exp);
                scaled_step.map_or(sv, |st| clean_tick_residual(sv, st))
            })
            .collect();
        let lbls = format_segment_major_ticks(&scaled_majors, AxisScale::Linear, scaled_step, tick_format, policy);
        let mult = AxisScientificMultiplier { exponent: exp, rich: format_scientific_multiplier_rich(exp, policy) };
        (lbls, Some(mult))
    } else {
        (format_segment_major_ticks(&majors, seg.scale, step, tick_format, policy), None)
    };

    let mut mapped: Vec<(f64, f64, RichText)> = majors
        .into_iter()
        .zip(labels)
        .filter_map(|(val, rich)| seg.mapping().map_value(val, seg.span_start_pt, seg.span_end_pt).map(|coord_pt| (val, coord_pt, rich)))
        .collect();
    if matches!(seg.scale, AxisScale::Ln | AxisScale::Reciprocal | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. }) && mapped.len() > 2 {
        mapped = thin_overlapping_major_ticks(mapped, is_horizontal, tick_angle_deg, typography);
    }
    (mapped, minors, multiplier)
}
