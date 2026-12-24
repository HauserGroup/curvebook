use curvebook_doc::TickLabelFormat;
use curvebook_math::{AxisScale, SafeClamp};
use curvebook_text::number::AxisTickFormat;
use curvebook_text::{ExportTypography, LocaleNumberPolicy, RichText, format_axis_tick_series_with_options, parse_markup};

use super::super::segments::ResolvedSegment;
use super::{
    SI_PREFIXES, SegmentTickLabelSpec, apply_locale_chars, clean_tick_residual, clean_zero, compute_segment_tick_values_with_step,
    format_segment_major_ticks, format_signed_int, thin_overlapping_major_ticks, trim_decimal_str,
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

pub(super) fn scale_down_pow10(v: f64, exp: i32) -> f64 {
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
pub(crate) fn detect_linear_scientific_multiplier_exponent(majors: &[f64], scale: AxisScale, tick_format: TickLabelFormat) -> Option<i32> {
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

/// Compute the active linear scientific multiplier exponent (`×10ⁿ`) for a single segment, if any.
pub(crate) fn active_segment_scientific_multiplier_exp(seg: &ResolvedSegment, tick_format: TickLabelFormat, allow_multiplier: bool) -> Option<i32> {
    if !allow_multiplier {
        return None;
    }
    let mut dummy = Vec::new();
    let (majors, _, _) = compute_segment_tick_values_with_step(seg, None, false, &mut dummy);
    detect_linear_scientific_multiplier_exponent(&majors, seg.scale, tick_format)
}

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

    let (labels, multiplier) = if allow_multiplier && let Some(exp) = detect_linear_scientific_multiplier_exponent(&majors, seg.scale, tick_format) {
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

fn series_labels_have_distinct_collisions(values: &[f64], labels: &[String]) -> bool {
    let max_abs = values.iter().copied().filter(|v| v.is_finite()).map(f64::abs).fold(0.0_f64, f64::max);
    let tol = 1e-12 * max_abs.max(1.0);
    for (i, (&va, la)) in values.iter().zip(labels.iter()).enumerate() {
        if !va.is_finite() {
            continue;
        }
        for (&vb, lb) in values.iter().skip(i + 1).zip(labels.iter().skip(i + 1)) {
            if vb.is_finite() && (va - vb).abs() > tol && la == lb {
                return true;
            }
        }
    }
    false
}

/// Format a tick series with `curvebook-text` starting at `start_sig_digits`, bumping precision
/// until distinct finite ticks produce distinct labels or falling back to plain decimal (`CB-1710`, `CB-1798`, `CB-1802`).
pub(super) fn format_distinct_tick_series(
    values: &[f64],
    scale: AxisScale,
    forced_format: Option<AxisTickFormat>,
    start_sig_digits: usize,
    policy: &LocaleNumberPolicy,
) -> Vec<String> {
    let mut sig = start_sig_digits.clamp_or_lo(1, 10);
    loop {
        let labels = format_axis_tick_series_with_options(values, scale, forced_format, Some(sig), policy);
        if !series_labels_have_distinct_collisions(values, &labels) {
            return labels;
        }
        if sig >= 10 {
            return format_axis_tick_series_with_options(values, AxisScale::Linear, Some(AxisTickFormat::Decimal), None, policy);
        }
        sig += 1;
    }
}

pub(super) fn format_distinct_engineering_si_series(values: &[f64], scale: AxisScale, policy: &LocaleNumberPolicy) -> Vec<String> {
    let mut dp = 3_usize;
    loop {
        let labels: Vec<String> =
            values.iter().map(|&v| if v.is_finite() { format_engineering_si_dp(v, dp, policy) } else { String::from("NaN") }).collect();
        if !series_labels_have_distinct_collisions(values, &labels) {
            return labels;
        }
        if dp >= 9 {
            return format_axis_tick_series_with_options(values, scale, Some(AxisTickFormat::Decimal), None, policy);
        }
        dp += 1;
    }
}

// CB-1802: swap to `curvebook_text::format_engineering_si_with_options` when `fix/wave2-text-export` merges.
#[allow(clippy::cast_possible_truncation)]
pub(super) fn format_engineering_si_dp(value: f64, max_decimals: usize, policy: &LocaleNumberPolicy) -> String {
    if value == 0.0 {
        return String::from("0");
    }
    let abs = value.abs();
    let log3 = (abs.log10() / 3.0).floor();
    let fallback_sci = || {
        format_axis_tick_series_with_options(&[value], AxisScale::Linear, Some(AxisTickFormat::ScientificE), Some(max_decimals + 1), policy)
            .into_iter()
            .next()
            .unwrap_or_else(|| String::from("NaN"))
    };
    if !log3.is_finite() {
        return fallback_sci();
    }
    let mut exp3 = log3 as i32;
    if !(-9..=8).contains(&exp3) {
        return fallback_sci();
    }
    let mut scaled = abs / 10.0_f64.powi(exp3 * 3);
    while scaled >= 1000.0 && exp3 < 9 {
        exp3 += 1;
        scaled = abs / 10.0_f64.powi(exp3 * 3);
    }
    while scaled < 1.0 && exp3 > -9 {
        exp3 -= 1;
        scaled = abs / 10.0_f64.powi(exp3 * 3);
    }
    let mut rounded = format!("{scaled:.max_decimals$}");
    if rounded.split('.').next().and_then(|int_part| int_part.parse::<u64>().ok()).is_some_and(|n| n >= 1000) {
        exp3 += 1;
        scaled = abs / 10.0_f64.powi(exp3 * 3);
        rounded = format!("{scaled:.max_decimals$}");
    }
    if !(-8..=8).contains(&exp3) {
        return fallback_sci();
    }
    let prefix = SI_PREFIXES.get((exp3 + 8) as usize).copied().unwrap_or("");
    let sign = if value.is_sign_negative() { policy.minus_sign.as_str() } else { "" };
    let num_str = apply_locale_chars(&trim_decimal_str(rounded), policy);
    if prefix.is_empty() { format!("{sign}{num_str}") } else { format!("{sign}{num_str} {prefix}") }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use curvebook_doc::{
        AdditionalTick, AxisScale, AxisSegment, AxisSpec, Cell, DataSheet, GraphKind, GraphSheet, ProjectDocument, SheetId, SubcolumnMode,
        TableArchetype, TickLabelFormat, XyTable,
    };
    use curvebook_text::LocaleNumberPolicy;

    use crate::scales::format_tick_series_rich;

    #[test]
    fn cb_1710_and_cb_1798_distinct_tick_labels_and_antilog_four_digit_cap() {
        let policy = LocaleNumberPolicy::publication();
        // CB-1710: narrow power-of-ten range [100_000..=100_040] must produce 5 distinct labels.
        let p10_vals = [100_000.0, 100_010.0, 100_020.0, 100_030.0, 100_040.0];
        let p10_labels: Vec<String> = format_tick_series_rich(&p10_vals, AxisScale::Linear, TickLabelFormat::PowerOfTenSuperscript, &policy)
            .into_iter()
            .map(|r| r.plain_text())
            .collect();
        let p10_unique: HashSet<&str> = p10_labels.iter().map(String::as_str).collect();
        assert_eq!(p10_unique.len(), 5, "power-of-ten labels collided: {p10_labels:?}");

        // CB-1710: narrow SI-prefix range [10_000..=10_002] must produce 5 distinct labels.
        let si_vals = [10_000.0, 10_000.5, 10_001.0, 10_001.5, 10_002.0];
        let si_labels: Vec<String> = format_tick_series_rich(&si_vals, AxisScale::Linear, TickLabelFormat::EngineeringSi, &policy)
            .into_iter()
            .map(|r| r.plain_text())
            .collect();
        let si_unique: HashSet<&str> = si_labels.iter().map(String::as_str).collect();
        assert_eq!(si_unique.len(), 5, "SI-prefix labels collided: {si_labels:?}");

        // CB-1798: Antilog at -6.5 must cap mantissa to 4 significant digits (3.162×10⁻⁷), not 9 digits.
        let al = format_tick_series_rich(&[-7.0, -6.5, -6.0], AxisScale::Linear, TickLabelFormat::Antilog, &policy);
        let mid = al[1].plain_text();
        assert!(mid.contains("3.162") && !mid.contains("3.1622776"), "antilog -6.5 should show 4 sig digits, got {mid:?}");
    }

    #[test]
    fn cb_1714_additional_ticks_divide_by_shared_axis_multiplier() {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy");
        xy.x_cells[0][0] = Cell::number(1.0);
        xy.x_cells[1][0] = Cell::number(2.0);
        xy.data_sets[0].cells[0][0] = Cell::number(0.0);
        xy.data_sets[0].cells[1][0] = Cell::number(5_000_000.0);
        let ds = DataSheet::new(SheetId::new("xy-1714"), "Mult", TableArchetype::Xy(xy)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1714"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Xy;
        gs.spec.y_axis = AxisSpec::linear("Counts");
        gs.spec.y_axis.segments = vec![AxisSegment { min: Some(0.0), max: Some(5_000_000.0), scale: AxisScale::Linear, ..AxisSegment::default() }];
        gs.spec.y_axis.additional_ticks.push(AdditionalTick { value: 2_500_000.0, label: None, draw_gridline: false });
        let sc = crate::compile_graph(&gs, &doc).expect("compile");
        let texts: Vec<String> =
            sc.primitives.iter().filter_map(|p| if let crate::ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None }).collect();
        assert!(texts.iter().any(|t| t == "2.5"), "extra tick 2_500_000 on ×10^6 axis should read \"2.5\": {texts:?}");
        assert!(!texts.iter().any(|t| t.contains("2.5e6")), "extra tick must not ignore axis multiplier: {texts:?}");
    }
}
