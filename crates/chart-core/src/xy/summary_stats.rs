//! Central-tendency summaries, replicate error bounds, and directional error-bar emission.

use curvebook_doc::{ErrorBarDirection, ErrorBarMetric, ErrorBarSpec, SubcolumnMode, SummarizedPoint, SummaryMeasure};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::student_t_two_sided_isf;
use curvebook_math::sum::SummaryMoments;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_stats::column::exact_binomial_median_ci;
use curvebook_stats::common::{quantile_sorted, quartiles_hinge, sorted_finite};

use super::segmented_axis::{SegmentedAxis, is_log_like, stroke_with_dash};
use crate::scene::{ChartScene, ChartWarning, Path2D, PointPt, RectPt, ScenePrimitive};

/// Compute central tendency (`Mean`, `Median`, or `GeometricMean`) over active finite values.
#[doc(hidden)]
pub fn compute_central_tendency(values: &[f64], summary: SummaryMeasure, warnings: &mut Vec<ChartWarning>) -> Option<f64> {
    let finite = sorted_finite(values);
    if finite.is_empty() {
        return None;
    }
    match summary {
        SummaryMeasure::Mean => SummaryMoments::from_slice(&finite).ok().map(|m| m.mean),
        SummaryMeasure::Median => quantile_sorted(&finite, 0.5),
        SummaryMeasure::GeometricMean => {
            if finite.iter().any(|&v| v <= 0.0) {
                warnings.push(ChartWarning::new(
                    "non_positive_geometric_mean",
                    "geometric mean is undefined for zero or negative values; series summary omitted",
                ));
                return None;
            }
            if let Some(&first) = finite.first()
                && finite.iter().all(|&v| v == first)
            {
                return Some(first);
            }
            let sum_ln: f64 = finite.iter().map(|v| v.ln()).sum();
            let gm = (sum_ln / (finite.len() as f64)).exp();
            (gm.is_finite() && gm > 0.0).then_some(gm)
        }
    }
}

/// Omit the app-chosen 95% CI error bar at `n <= 3` on raw-replicate XY rows (`F4.1`, `R24.11`),
/// without overriding explicit user-chosen error bars.
pub(super) fn should_omit_default_xy_small_n_error_bar(eb: &ErrorBarSpec, n: usize) -> bool {
    eb.is_omitted_at(n)
}

/// Summarize either pre-summarized subcolumns or raw replicates into `(center, lower_bound, upper_bound)`.
pub(crate) fn summarize_subcells(
    mode: SubcolumnMode,
    subcells: &[curvebook_doc::Cell],
    summary: SummaryMeasure,
    error_spec: Option<&ErrorBarSpec>,
    warnings: &mut Vec<ChartWarning>,
) -> Option<(f64, f64, f64)> {
    summarize_subcells_inner(mode, subcells, summary, error_spec, false, warnings)
}

/// Summarize XY subcells, applying the `F4.1` small-`n` default 95% CI policy.
pub(super) fn summarize_xy_subcells(
    mode: SubcolumnMode,
    subcells: &[curvebook_doc::Cell],
    summary: SummaryMeasure,
    error_spec: Option<&ErrorBarSpec>,
    warnings: &mut Vec<ChartWarning>,
) -> Option<(f64, f64, f64)> {
    summarize_subcells_inner(mode, subcells, summary, error_spec, true, warnings)
}

fn summarize_subcells_inner(
    mode: SubcolumnMode,
    subcells: &[curvebook_doc::Cell],
    summary: SummaryMeasure,
    error_spec: Option<&ErrorBarSpec>,
    apply_small_n_policy: bool,
    warnings: &mut Vec<ChartWarning>,
) -> Option<(f64, f64, f64)> {
    if mode.is_pre_summarized() {
        return summarize_pre_summarized(mode, subcells, summary, error_spec, warnings);
    }
    let raw: Vec<f64> = subcells.iter().filter_map(curvebook_doc::Cell::active_number).collect();
    let center = compute_central_tendency(&raw, summary, warnings)?;
    let (lo, hi) = match error_spec {
        Some(eb) if !apply_small_n_policy || !should_omit_default_xy_small_n_error_bar(eb, raw.len()) => {
            compute_raw_error_bounds(&raw, center, summary, eb.metric, 0.05, warnings)
        }
        _ => (center, center),
    };
    Some((center, lo, hi))
}

fn summarize_pre_summarized(
    mode: SubcolumnMode,
    subcells: &[curvebook_doc::Cell],
    summary: SummaryMeasure,
    error_spec: Option<&ErrorBarSpec>,
    warnings: &mut Vec<ChartWarning>,
) -> Option<(f64, f64, f64)> {
    let center_only = subcells.first().and_then(curvebook_doc::Cell::active_number).filter(|v| v.is_finite());
    if mode.supports_parametric_moments()
        && matches!(summary, SummaryMeasure::Median | SummaryMeasure::GeometricMean)
        && !warnings.iter().any(|w| w.code == "incompatible_presummarized_summary")
    {
        warnings.push(ChartWarning::new(
            "incompatible_presummarized_summary",
            format!("pre-summarized parametric ({mode:?}) table encodes arithmetic Mean; plotting Mean instead of {summary:?}"),
        ));
    }
    let Some(eb) = error_spec else {
        return center_only.map(|c| (c, c, c));
    };
    let explicit = mode.explicit_bounds(subcells);
    if mode.supports_parametric_moments() {
        match SummarizedPoint::reconstruct(mode, subcells) {
            Ok(Some(pt)) => {
                let (lo, hi) = match eb.metric {
                    ErrorBarMetric::Sd => {
                        if pt.n >= 2.0 {
                            (pt.mean - pt.sd, pt.mean + pt.sd)
                        } else {
                            warnings.push(ChartWarning::new(
                                "insufficient_sample_size_for_error_bar",
                                format!("SD error bar requires N >= 2 (got N = {}); error bar omitted", pt.n),
                            ));
                            (pt.mean, pt.mean)
                        }
                    }
                    ErrorBarMetric::Sem => {
                        if pt.n >= 2.0 {
                            let sem = pt.sd / pt.n.sqrt();
                            (pt.mean - sem, pt.mean + sem)
                        } else {
                            warnings.push(ChartWarning::new(
                                "insufficient_sample_size_for_error_bar",
                                format!("SEM error bar requires N >= 2 (got N = {}); error bar omitted", pt.n),
                            ));
                            (pt.mean, pt.mean)
                        }
                    }
                    ErrorBarMetric::ConfidenceInterval95 => {
                        let half = if pt.df_within >= 1.0 && pt.n > 0.0 {
                            let sem = pt.sd / pt.n.sqrt();
                            let t = student_t_two_sided_isf(0.05, pt.df_within).unwrap_or(1.959_963_984_540_054);
                            t * sem
                        } else {
                            warnings.push(ChartWarning::new(
                                "insufficient_sample_size_for_ci",
                                format!("95% CI requires N >= 2 (got N = {}); error bar omitted", pt.n),
                            ));
                            0.0
                        };
                        (pt.mean - half, pt.mean + half)
                    }
                    ErrorBarMetric::InterquartileRange | ErrorBarMetric::Range => {
                        if !warnings.iter().any(|w| w.code == "incompatible_summary_error_bar") {
                            warnings.push(ChartWarning::new(
                                "incompatible_summary_error_bar",
                                format!("{:?} cannot be derived from pre-summarized parametric ({mode:?}) data; error bar omitted", eb.metric),
                            ));
                        }
                        (pt.mean, pt.mean)
                    }
                    ErrorBarMetric::ExplicitSubcolumns => {
                        if pt.n < 2.0 {
                            warnings.push(ChartWarning::new(
                                "insufficient_sample_size_for_error_bar",
                                format!("pre-summarized {mode:?} error bar requires N >= 2 (got N = {}); error bar omitted", pt.n),
                            ));
                            (pt.mean, pt.mean)
                        } else if let Some(b) = explicit {
                            (b.lower, b.upper)
                        } else {
                            (pt.mean - pt.sd, pt.mean + pt.sd)
                        }
                    }
                };
                if !lo.is_finite() || !hi.is_finite() {
                    if !warnings.iter().any(|w| w.code == "error_bar_overflow") {
                        warnings.push(ChartWarning::new(
                            "error_bar_overflow",
                            format!("{:?} error bar around {:.4e} overflowed finite f64 range; error bar omitted", eb.metric, pt.mean),
                        ));
                    }
                    return Some((pt.mean, pt.mean, pt.mean));
                }
                return Some((pt.mean, lo, hi));
            }
            Ok(None) => return None,
            Err(err) => {
                warnings.push(ChartWarning::new("invalid_pre_summarized_point", err.to_string()));
                let center = center_only?;
                if !mode.supports_error_bar_metric(eb.metric) {
                    if !warnings.iter().any(|w| w.code == "incompatible_summary_error_bar") {
                        warnings.push(ChartWarning::new(
                            "incompatible_summary_error_bar",
                            format!("{:?} cannot be derived from pre-summarized parametric ({mode:?}) data; error bar omitted", eb.metric),
                        ));
                    }
                    return Some((center, center, center));
                }
                let can_use_direct_spread = !matches!(
                    err,
                    curvebook_doc::SummaryPointError::NegativeSpread { .. }
                        | curvebook_doc::SummaryPointError::SpreadOverflow { .. }
                        | curvebook_doc::SummaryPointError::SampleSizeBelowOne { .. }
                        | curvebook_doc::SummaryPointError::MissingSpread
                ) && matches!(
                    (mode, eb.metric),
                    (SubcolumnMode::MeanSdN | SubcolumnMode::MeanCvN, ErrorBarMetric::Sd | ErrorBarMetric::ExplicitSubcolumns)
                        | (SubcolumnMode::MeanSemN, ErrorBarMetric::Sem | ErrorBarMetric::ExplicitSubcolumns)
                );
                if can_use_direct_spread && let Some(b) = explicit {
                    return Some((b.center, b.lower, b.upper));
                }
                return Some((center, center, center));
            }
        }
    }
    if matches!(mode, SubcolumnMode::MeanSd | SubcolumnMode::MeanSem) && eb.metric == ErrorBarMetric::ConfidenceInterval95 {
        return center_only.map(|center| {
            warnings.push(ChartWarning::new(
                "missing_sample_size_for_ci",
                format!("95% CI requires sample size N, which is absent in {mode:?} mode; error bar omitted"),
            ));
            (center, center, center)
        });
    }
    if !mode.supports_error_bar_metric(eb.metric) {
        return center_only.map(|center| {
            if !warnings.iter().any(|w| w.code == "incompatible_summary_error_bar") {
                warnings.push(ChartWarning::new(
                    "incompatible_summary_error_bar",
                    format!("{:?} cannot be derived from pre-summarized ({mode:?}) data; error bar omitted", eb.metric),
                ));
            }
            (center, center, center)
        });
    }
    if let Some(b) = explicit {
        return Some((b.center, b.lower, b.upper));
    }
    center_only.map(|center| {
        if matches!(mode, SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr)
            && let (Some(low), Some(high)) =
                (subcells.get(1).and_then(curvebook_doc::Cell::active_number), subcells.get(2).and_then(curvebook_doc::Cell::active_number))
        {
            let (lower, upper) = if low <= high { (low, high) } else { (high, low) };
            let tol = 16.0 * f64::EPSILON * center.abs().max(lower.abs()).max(upper.abs());
            if center + tol < lower || center > upper + tol {
                warnings.push(ChartWarning::new(
                    "inconsistent_explicit_error_bounds",
                    format!("pre-summarized {mode:?} center ({center}) lies outside [{lower}, {upper}]; error bar omitted"),
                ));
                return (center, center, center);
            }
        }
        let spread_overflowed = match mode {
            SubcolumnMode::MeanSd | SubcolumnMode::MeanSem => subcells
                .get(1)
                .and_then(curvebook_doc::Cell::active_number)
                .is_some_and(|d| d >= 0.0 && (!(center - d).is_finite() || !(center + d).is_finite())),
            SubcolumnMode::MeanLowHigh => {
                match (subcells.get(1).and_then(curvebook_doc::Cell::active_number), subcells.get(2).and_then(curvebook_doc::Cell::active_number)) {
                    (Some(down), Some(up)) if down >= 0.0 && up >= 0.0 => !(center - down).is_finite() || !(center + up).is_finite(),
                    _ => false,
                }
            }
            _ => false,
        };
        if spread_overflowed {
            if !warnings.iter().any(|w| w.code == "error_bar_overflow") {
                warnings.push(ChartWarning::new(
                    "error_bar_overflow",
                    format!("pre-summarized {mode:?} error bounds around {center:.4e} overflowed finite f64 range; error bar omitted"),
                ));
            }
        } else {
            warnings.push(ChartWarning::new(
                "incomplete_explicit_error_bounds",
                format!("pre-summarized {mode:?} row is missing lower/upper spread cells; error bar omitted"),
            ));
        }
        (center, center, center)
    })
}

/// Compute `(lower_endpoint, upper_endpoint)` around `center` from raw replicate values,
/// respecting the plotted `summary` measure (log-scale geometric intervals for `GeometricMean`,
/// exact order-statistic CI or quartiles/range for `Median`).
#[doc(hidden)]
pub fn compute_raw_error_bounds(
    values: &[f64],
    center: f64,
    summary: SummaryMeasure,
    metric: ErrorBarMetric,
    alpha: f64,
    warnings: &mut Vec<ChartWarning>,
) -> (f64, f64) {
    let sorted = sorted_finite(values);
    if sorted.is_empty() {
        return (center, center);
    }
    match (summary, metric) {
        (_, ErrorBarMetric::InterquartileRange) => {
            if let Some((q1, _, q3)) = quartiles_hinge(&sorted) {
                (q1.min(center), q3.max(center))
            } else {
                (center, center)
            }
        }
        (_, ErrorBarMetric::Range) => {
            let lo = sorted.first().copied().unwrap_or(center);
            let hi = sorted.last().copied().unwrap_or(center);
            (lo.min(center), hi.max(center))
        }
        (_, ErrorBarMetric::ExplicitSubcolumns) => (center, center),
        (SummaryMeasure::Mean, ErrorBarMetric::Sd | ErrorBarMetric::Sem | ErrorBarMetric::ConfidenceInterval95) => {
            let n = sorted.len();
            if n < 2 {
                return (center, center);
            }
            let half = match metric {
                ErrorBarMetric::Sd => SummaryMoments::from_slice(&sorted).ok().and_then(|m| m.sample_sd().ok()).unwrap_or(f64::INFINITY),
                ErrorBarMetric::Sem => SummaryMoments::from_slice(&sorted).ok().and_then(|m| m.sem().ok()).unwrap_or(f64::INFINITY),
                ErrorBarMetric::ConfidenceInterval95 => {
                    let sem = SummaryMoments::from_slice(&sorted).ok().and_then(|m| m.sem().ok()).unwrap_or(f64::INFINITY);
                    let t_crit = student_t_two_sided_isf(alpha, (n - 1) as f64).unwrap_or(1.959_963_984_540_054);
                    t_crit * sem
                }
                _ => 0.0,
            };
            let lo = center - half;
            let hi = center + half;
            if !half.is_finite() || !lo.is_finite() || !hi.is_finite() {
                if !warnings.iter().any(|w| w.code == "error_bar_overflow") {
                    warnings.push(ChartWarning::new(
                        "error_bar_overflow",
                        format!("{metric:?} error bar around {center:.4e} overflowed finite f64 range; error bar omitted"),
                    ));
                }
                (center, center)
            } else {
                (lo, hi)
            }
        }
        (SummaryMeasure::GeometricMean, ErrorBarMetric::Sd | ErrorBarMetric::Sem | ErrorBarMetric::ConfidenceInterval95) => {
            if sorted.len() < 2 || sorted.iter().any(|&v| v <= 0.0) || !center.is_finite() || center <= 0.0 {
                return (center, center);
            }
            let ln_vals: Vec<f64> = sorted.iter().map(|v| v.ln()).collect();
            let Ok(mom) = SummaryMoments::from_slice(&ln_vals) else {
                return (center, center);
            };
            let mu = mom.mean;
            let half_ln = match metric {
                ErrorBarMetric::Sd => mom.sample_sd().unwrap_or(0.0),
                ErrorBarMetric::Sem => mom.sem().unwrap_or(0.0),
                ErrorBarMetric::ConfidenceInterval95 => {
                    let n = ln_vals.len();
                    let sem = mom.sem().unwrap_or(0.0);
                    let t_crit = student_t_two_sided_isf(alpha, (n - 1) as f64).unwrap_or(1.959_963_984_540_054);
                    t_crit * sem
                }
                _ => 0.0,
            };
            let lo = (mu - half_ln).exp();
            let hi = (mu + half_ln).exp();
            if !lo.is_finite() || !hi.is_finite() {
                if !warnings.iter().any(|w| w.code == "error_bar_overflow") {
                    warnings.push(ChartWarning::new(
                        "error_bar_overflow",
                        format!("geometric {metric:?} error bar around {center:.4e} overflowed finite f64 range; error bar omitted"),
                    ));
                }
                (center, center)
            } else if half_ln > 0.0 && lo <= 0.0 {
                if !warnings.iter().any(|w| w.code == "error_bar_underflow") {
                    warnings.push(ChartWarning::new(
                        "error_bar_underflow",
                        format!("geometric {metric:?} lower error bound around {center:.4e} underflowed positive f64 range; error bar omitted"),
                    ));
                }
                (center, center)
            } else {
                (lo.min(center), hi.max(center))
            }
        }
        (SummaryMeasure::Median, ErrorBarMetric::ConfidenceInterval95) => {
            let conf = ConfidenceLevel::new(100.0 * (1.0 - alpha)).unwrap_or(ConfidenceLevel::DEFAULT_95);
            match exact_binomial_median_ci(&sorted, conf) {
                Ok(mci) => (mci.lower.min(center), mci.upper.max(center)),
                Err(_) => {
                    if !warnings.iter().any(|w| w.code == "insufficient_sample_size_for_ci") {
                        warnings.push(ChartWarning::new(
                            "insufficient_sample_size_for_ci",
                            format!("median 95% CI requires N >= 3 (got N = {}); error bar omitted", sorted.len()),
                        ));
                    }
                    (center, center)
                }
            }
        }
        (SummaryMeasure::Median, ErrorBarMetric::Sd | ErrorBarMetric::Sem) => {
            if !warnings.iter().any(|w| w.code == "incompatible_summary_error_bar") {
                warnings.push(ChartWarning::new(
                    "incompatible_summary_error_bar",
                    format!("{metric:?} error bars are undefined for a median summary; use IQR, range, or 95% CI (error bar omitted)"),
                ));
            }
            (center, center)
        }
    }
}

/// Axis binding & styling context for directional error-bar rendering.
#[doc(hidden)]
pub struct AxisErrorTarget<'a> {
    pub axis: &'a SegmentedAxis,
    pub is_vertical: bool,
    pub spec: &'a ErrorBarSpec,
    pub default_color: Rgba8,
    pub clip: RectPt,
    pub style: &'a crate::ResolvedFigureStyle,
}

/// Say once per figure that an error bar reaches past the axis.
#[doc(hidden)]
pub fn warn_cut_error_bar(warnings: &mut Vec<ChartWarning>) {
    if !warnings.iter().any(|w| w.code == "error_bar_cut") {
        warnings.push(ChartWarning::new(
            "error_bar_cut",
            "at least one error bar ends outside the axis range or in an axis break; the part beyond the axis is not shown",
        ));
    }
}

/// Directional vertical or horizontal error-bar rendering with clean log-axis floor clipping
/// and continuation across discontinuous broken-axis segments.
#[doc(hidden)]
pub fn emit_directional_error_bar(scene: &mut ChartScene, fixed_pt: f64, center_data: f64, lo_data: f64, hi_data: f64, target: AxisErrorTarget<'_>) {
    let primitives = &mut scene.primitives;
    let warnings = &mut scene.warnings;
    let axis = target.axis;
    let is_vertical = target.is_vertical;
    let spec = target.spec;
    let default_color = target.default_color;
    let clip = target.clip;
    // A centre that a log axis cannot show has no error bar. One that is only off the axis does.
    let log_like = axis.segments.iter().any(|s| is_log_like(s.scale));
    if !center_data.is_finite() || (log_like && center_data <= 0.0) {
        return;
    }
    let color = spec.color.unwrap_or(default_color);
    let stroke_w = target.style.resolve_error_bar_stroke_pt(spec.stroke_width_pt);
    let cap_w = target.style.resolve_error_cap_width_pt(spec.cap_width_pt);
    let dash = target.style.resolve_error_bar_dash(spec.dash_style);
    let stroke = stroke_with_dash(color, stroke_w, dash);
    let half_cap = 0.5 * cap_w.max(0.0);

    let lo_non_finite = !matches!(spec.direction, ErrorBarDirection::UpperOnly) && !lo_data.is_finite();
    let hi_non_finite = !matches!(spec.direction, ErrorBarDirection::LowerOnly) && !hi_data.is_finite();
    if (lo_non_finite || hi_non_finite) && !warnings.iter().any(|w| w.code == "error_bar_overflow") {
        warnings.push(ChartWarning::new(
            "error_bar_overflow",
            format!("error bar around {center_data:.4e} had non-finite endpoint; overflowing whisker omitted"),
        ));
    }

    let draw_lo = !matches!(spec.direction, ErrorBarDirection::UpperOnly) && lo_data.is_finite() && lo_data < center_data;
    let draw_hi = !matches!(spec.direction, ErrorBarDirection::LowerOnly) && hi_data.is_finite() && hi_data > center_data;
    if !draw_lo && !draw_hi {
        return;
    }

    if draw_lo
        && lo_data <= 0.0
        && let Some(log_seg) = axis.segments.iter().find(|s| is_log_like(s.scale))
    {
        warnings.push(ChartWarning::new(
            "log_axis_floor_clip",
            format!("lower error-bar endpoint ({lo_data:.4e}) is non-positive on {:?} axis; clipped cleanly to segment floor", log_seg.scale),
        ));
    }

    // An end at or below zero on a log axis has its own message above.
    let hidden_end = |v: f64| axis.map_value(v).is_none() && !(v <= 0.0 && axis.segments.iter().any(|s| is_log_like(s.scale)));
    if (draw_lo && hidden_end(lo_data)) || (draw_hi && hidden_end(hi_data)) {
        warn_cut_error_bar(warnings);
    }

    let eff_lo = if draw_lo { lo_data } else { center_data };
    let eff_hi = if draw_hi { hi_data } else { center_data };
    let make_pt = |fixed: f64, along: f64| if is_vertical { PointPt::new(fixed, along) } else { PointPt::new(along, fixed) };

    let mut drew_any = false;
    for span in axis.map_interval(eff_lo, eff_hi) {
        if (span.end_pt - span.start_pt).abs() < 0.05 {
            continue;
        }
        let seg_clip = axis.segment_clip_rect(clip, span.segment_index);
        primitives.push(ScenePrimitive::Path {
            path: Path2D::line(make_pt(fixed_pt, span.start_pt), make_pt(fixed_pt, span.end_pt)),
            fill: None,
            stroke: Some(stroke),
            clip: Some(seg_clip),
        });
        drew_any = true;
    }
    if !drew_any {
        return;
    }

    if half_cap > 0.0 {
        let cap_stroke = stroke_with_dash(color, stroke_w, LineDashStyle::Solid);
        if draw_lo && let Some((seg_idx, lp)) = axis.map_value(lo_data) {
            let seg_clip = axis.segment_clip_rect(clip, seg_idx);
            let p0 = if is_vertical { PointPt::new(fixed_pt - half_cap, lp) } else { PointPt::new(lp, fixed_pt - half_cap) };
            let p1 = if is_vertical { PointPt::new(fixed_pt + half_cap, lp) } else { PointPt::new(lp, fixed_pt + half_cap) };
            primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(cap_stroke), clip: Some(seg_clip) });
        }
        if draw_hi && let Some((seg_idx, hp)) = axis.map_value(hi_data) {
            let seg_clip = axis.segment_clip_rect(clip, seg_idx);
            let p0 = if is_vertical { PointPt::new(fixed_pt - half_cap, hp) } else { PointPt::new(hp, fixed_pt - half_cap) };
            let p1 = if is_vertical { PointPt::new(fixed_pt + half_cap, hp) } else { PointPt::new(hp, fixed_pt + half_cap) };
            primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(cap_stroke), clip: Some(seg_clip) });
        }
    }
}
