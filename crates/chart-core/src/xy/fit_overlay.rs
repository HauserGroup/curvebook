//! Fitted regression curve resampling and confidence/prediction band overlay emission for XY scenes.

use curvebook_doc::{CurveSamplePoint, FittedCurveOverlay, LineConnectionKind, ProjectDocument, RegressionOverlaySpec, ResultStatus, SeriesSpec};
use curvebook_math::AxisScale;
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_text::RichText;

use super::distribution::{DistributionOverlayMeta, render_distribution_overlay, resolve_distribution_overlay_meta};
use super::series::build_connecting_path;
use super::{SegmentedAxis, is_log_like, stroke_with_dash};
use crate::curve_geom::{DEFAULT_CURVE_FIT_TOLERANCE_PT, fit_polyline_to_cubics};
use crate::scales::{ResolvedSegment, scale_inverse, scale_transform};
use crate::scene::{ChartWarning, FillPaint, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, SourceCellId, TextAnchor};

#[derive(Debug, Clone)]
pub(super) struct FittedOverlayData {
    pub(super) spec: RegressionOverlaySpec,
    pub(super) curve: FittedCurveOverlay,
    pub(super) support: Option<curvebook_doc::FittedCurveSupport>,
    pub(super) imported_label: Option<String>,
    pub(super) distribution: Option<DistributionOverlayMeta>,
}

pub(super) fn resolve_fitted_overlay<'a>(
    doc: &'a ProjectDocument,
    all_series: &[SeriesSpec],
    series: &SeriesSpec,
    warnings: &mut Vec<ChartWarning>,
) -> Option<(FittedOverlayData, &'a [SourceCellId])> {
    let spec = series.regression_overlay.as_ref()?;
    let Some(res) = doc.result_sheet(&spec.result_sheet_id) else {
        warnings.push(ChartWarning::new("missing_regression_result", format!("regression result sheet '{}' not found", spec.result_sheet_id)));
        return None;
    };
    if let ResultStatus::Failed { message, .. } = &res.status {
        warnings.push(ChartWarning::new("failed_regression_result", format!("regression result sheet '{}' failed: {message}", spec.result_sheet_id)));
        return None;
    }
    if !res.has_displayable_output() {
        // Cached curve points describe the data before the pending recalculation; drawing them would
        // present an outdated fit as current.
        warnings.push(ChartWarning::new(
            "pending_regression_result",
            format!("regression result sheet '{}' is pending recalculation; fitted curve omitted", spec.result_sheet_id),
        ));
        return None;
    }
    if matches!(res.status, ResultStatus::FrozenStale | ResultStatus::ImportedStale) {
        let msg = format!(
            "fitted curve uses outdated regression result sheet '{}' ({:?}); data may have changed since calculation",
            spec.result_sheet_id, res.status
        );
        if !warnings.iter().any(|w| w.code == "stale_regression_result" && w.message == msg) {
            warnings.push(ChartWarning::new("stale_regression_result", msg));
        }
    }
    if let Some(res_src) = res.analysis.source_sheet_id.as_ref()
        && *res_src != series.source_sheet_id
    {
        warnings.push(ChartWarning::new(
            "mismatched_fitted_curve_source",
            format!(
                "regression result sheet '{}' targets source sheet '{}', not series source '{}'",
                spec.result_sheet_id, res_src, series.source_sheet_id
            ),
        ));
        return None;
    }
    let Some(curve) = res.fitted_curves.iter().find(|fc| fc.data_set_index == series.data_set_index && !fc.equation_id.eq_ignore_ascii_case("ROC"))
    else {
        warnings.push(ChartWarning::new(
            "missing_fitted_curve",
            format!("regression result sheet '{}' has no fitted curve for data set {}", spec.result_sheet_id, series.data_set_index),
        ));
        return None;
    };
    if !curve.converged {
        warnings.push(ChartWarning::new("unconverged_fitted_curve", format!("fitted curve '{}' did not converge", curve.equation_id)));
    } else if curve.ambiguous {
        warnings.push(ChartWarning::new("ambiguous_fitted_curve", format!("fitted curve '{}' has ambiguous parameters", curve.equation_id)));
    }
    let mut effective_spec = spec.clone();
    let mut effective_curve = curve.clone();
    let suppressed_class = if matches!(&res.analysis.kind, curvebook_doc::AnalysisKind::NonlinearRegression(nl) if nl.method == curvebook_doc::FitMethod::RobustCauchy)
    {
        Some(curvebook_doc::FitPrecisionClass::Robust)
    } else {
        res.fit_precision_for_dataset(series.data_set_index).filter(|c| !c.supports_bands())
    };
    if let Some(class) = suppressed_class {
        if effective_spec.show_confidence_band || effective_spec.show_prediction_band {
            let code = class.chart_warning_code().unwrap_or("fit_bands_suppressed");
            let reason = class.band_suppression_reason().unwrap_or("bands are unavailable for this fit");
            warnings.push(ChartWarning::new(
                code,
                format!("confidence and prediction bands suppressed for regression result '{}': {reason}", spec.result_sheet_id),
            ));
        }
        effective_spec.show_confidence_band = false;
        effective_spec.show_prediction_band = false;
        for pt in &mut effective_curve.points {
            pt.ci_lower = None;
            pt.ci_upper = None;
            pt.pred_lower = None;
            pt.pred_upper = None;
        }
    }
    let imported_label = if res.is_imported() {
        Some(if matches!(res.status, ResultStatus::ImportedStale) { String::from("Imported (stale)") } else { String::from("Imported") })
    } else if matches!(res.status, ResultStatus::FrozenStale) {
        Some(String::from("Frozen (stale)"))
    } else {
        None
    };
    let has_sibling_shade = all_series.iter().any(|s| {
        s.source_sheet_id == series.source_sheet_id
            && s.data_set_index >= 1
            && s.regression_overlay.as_ref().is_some_and(|ov| ov.result_sheet_id == spec.result_sheet_id)
    });
    let distribution = resolve_distribution_overlay_meta(res, &effective_curve, has_sibling_shade);
    let support = res.fit_support_for_dataset(series.data_set_index).cloned();
    let outliers = if res.has_displayable_output() { res.eliminated_outliers.as_slice() } else { &[] };
    Some((FittedOverlayData { spec: effective_spec, curve: effective_curve, support, imported_label, distribution }, outliers))
}

#[derive(Clone, Copy)]
pub(super) struct OverlayDrawTarget<'a> {
    pub(super) x_axis: &'a SegmentedAxis,
    pub(super) y_axis: &'a SegmentedAxis,
    pub(super) color: Rgba8,
    pub(super) clip: RectPt,
    pub(super) dx_data: f64,
    pub(super) dx_pt: f64,
    pub(super) dy_pt: f64,
    pub(super) legacy_v1: bool,
    pub(super) fit_curve_pt: f64,
    pub(super) slot_idx: usize,
    pub(super) series_count: usize,
}

pub(super) fn render_fitted_curve_overlay(
    primitives: &mut Vec<ScenePrimitive>,
    warnings: &mut Vec<ChartWarning>,
    overlay: &FittedOverlayData,
    series_spec: &SeriesSpec,
    palette: curvebook_palette::PaletteId,
    target: OverlayDrawTarget<'_>,
) {
    if !overlay.curve.converged {
        return;
    }
    if let Some(dist_meta) = &overlay.distribution {
        render_distribution_overlay(primitives, warnings, &overlay.curve.points, dist_meta, series_spec, palette, target);
        return;
    }
    let mut src: Vec<CurveSamplePoint> = overlay
        .curve
        .points
        .iter()
        .copied()
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .map(|mut p| {
            p.x += target.dx_data;
            p
        })
        .filter(|p| p.x.is_finite())
        .collect();
    if src.len() < 2 {
        return;
    }
    src.sort_by(|a, b| a.x.total_cmp(&b.x));
    let total_samples = usize::from(overlay.spec.sample_segments.clamp_or_lo(256, 1024));
    let total_x_span: f64 = target.x_axis.segments.iter().map(|s| (s.span_end_pt - s.span_start_pt).abs()).sum::<f64>().max(1.0);

    let base_dash = match &series_spec.gdo {
        curvebook_doc::GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => l.dash_style,
        _ => LineDashStyle::Solid,
    };
    // Saved LegacyV1 graphs keep non-ambiguous fitted curves solid instead of inheriting connecting-line dash (F2.11).
    let interior_dash = if overlay.curve.ambiguous {
        LineDashStyle::Dashed
    } else if target.legacy_v1 {
        LineDashStyle::Solid
    } else {
        base_dash
    };
    let resolved_dash = crate::hatching::resolve_line_dash_style(interior_dash, palette, target.slot_idx, target.series_count, target.legacy_v1);
    let support_bounds = overlay
        .support
        .as_ref()
        .and_then(|s| s.observed_x_range)
        .filter(|(lo, hi)| lo.is_finite() && hi.is_finite() && hi >= lo)
        .map(|(lo, hi)| (lo + target.dx_data, hi + target.dx_data));

    let mut last_curve_pt: Option<PointPt> = None;
    let mut warned_extrap = false;
    let mut marked_lo_boundary = false;
    let mut marked_hi_boundary = false;
    for seg_x in &target.x_axis.segments {
        let seg_weight = ((seg_x.span_end_pt - seg_x.span_start_pt).abs() / total_x_span).clamp_or_lo(0.1, 1.0);
        let seg_samples = ((total_samples as f64) * seg_weight).round().max(16.0) as usize;
        let resampled = resample_curve_for_x_segment(&src, seg_x, seg_samples);
        if resampled.len() < 2 {
            continue;
        }
        if overlay.imported_label.is_some() {
            for sp in resampled.iter().rev() {
                if let (Some(raw_px), Some((_, py))) = (seg_x.map_strict(sp.x), target.y_axis.map_value(sp.y)) {
                    last_curve_pt = Some(PointPt::new(raw_px + target.dx_pt, py + target.dy_pt));
                    break;
                }
            }
        }
        let ctx = OverlayRenderCtx {
            spec: &overlay.spec,
            interior_dash,
            support_bounds,
            color: target.color,
            clip: target.clip,
            dx_pt: target.dx_pt,
            dy_pt: target.dy_pt,
            legacy_v1: target.legacy_v1,
            fit_curve_pt: target.fit_curve_pt,
        };
        let (has_extrap, drew_lo, drew_hi) = emit_overlay_bands_and_curve(primitives, warnings, &resampled, seg_x, target.y_axis, ctx);
        if has_extrap && !warned_extrap {
            warned_extrap = true;
            if let Some((raw_lo, raw_hi)) = overlay.support.as_ref().and_then(|s| s.observed_x_range) {
                warnings
                    .push(ChartWarning::notice("curve_extrapolated", format!("fitted curve extends beyond observed X range [{raw_lo}, {raw_hi}]")));
            }
        }
        marked_lo_boundary |= drew_lo;
        marked_hi_boundary |= drew_hi;
    }
    if resolved_dash != LineDashStyle::Solid
        && let Some((obs_lo, obs_hi)) = support_bounds
    {
        for (draw, bx, align) in [(marked_lo_boundary, obs_lo, TextAnchor::End), (marked_hi_boundary, obs_hi, TextAnchor::Start)] {
            if !draw {
                continue;
            }
            if let Some(sp) = interpolate_curve_sample(&src, bx, false)
                && let (Some((_, px)), Some((_, py))) = (target.x_axis.map_value(bx), target.y_axis.map_value(sp.y))
            {
                let cx = px + target.dx_pt;
                let cy = py + target.dy_pt;
                primitives.push(ScenePrimitive::Path {
                    path: Path2D { commands: vec![PathCmd::MoveTo(PointPt::new(cx, cy - 5.0)), PathCmd::LineTo(PointPt::new(cx, cy + 5.0))] },
                    fill: None,
                    stroke: Some(stroke_with_dash(target.color, target.fit_curve_pt.max(0.8), LineDashStyle::Solid)),
                    clip: Some(target.clip),
                });
                let lx = (cx + if align == TextAnchor::Start { 3.0 } else { -3.0 })
                    .clamp_or_lo(target.clip.x + 2.0, (target.clip.right() - 2.0).max(target.clip.x + 2.0));
                let ly = (cy - 6.0).clamp_or_lo(target.clip.y + 8.0, (target.clip.bottom() - 2.0).max(target.clip.y + 8.0));
                primitives.push(ScenePrimitive::Text(PositionedText {
                    rich: RichText::plain("extrap."),
                    anchor_pt: PointPt::new(lx, ly),
                    anchor: align,
                    font_size_pt: 7.0, // design-token-exempt: micro extrapolation boundary annotation label
                    rotation_deg: 0.0,
                    color: target.color,
                }));
            }
        }
    }
    if let Some(support) = &overlay.support
        && !support.extrapolated_midpoints.is_empty()
    {
        emit_extrapolated_midpoint_markers(primitives, warnings, &support.extrapolated_midpoints, target);
    }
    if let (Some(tag), Some(pt)) = (overlay.imported_label.as_deref(), last_curve_pt) {
        let anchor_x = (pt.x - 4.0).clamp_or_lo(target.clip.x + 4.0, (target.clip.right() - 4.0).max(target.clip.x + 4.0));
        let anchor_y = (pt.y - 4.0).clamp_or_lo(target.clip.y + 10.0, (target.clip.bottom() - 4.0).max(target.clip.y + 10.0));
        primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(format!("[{tag}]")),
            anchor_pt: PointPt::new(anchor_x, anchor_y),
            anchor: TextAnchor::End,
            font_size_pt: 7.5,
            rotation_deg: 0.0,
            color: target.color,
        }));
    }
}

fn resample_curve_for_x_segment(src: &[CurveSamplePoint], seg_x: &ResolvedSegment, target_n: usize) -> Vec<CurveSamplePoint> {
    if seg_x.zero_dose_anchor {
        // Render the fitted curve strictly at x = 0.0 as a short horizontal baseline stub
        // across [0.0, domain_max] without extrapolating into negative x < 0 (`R33.21`).
        let Some(p0) = interpolate_curve_sample(src, 0.0, false) else {
            return Vec::new();
        };
        let stub_hi = seg_x.domain_min.max(seg_x.domain_max);
        if !stub_hi.is_finite() || stub_hi <= 0.0 {
            return Vec::new();
        }
        let start = CurveSamplePoint { x: 0.0, ..p0 };
        let end = CurveSamplePoint { x: stub_hi, ..p0 };
        return vec![start, end];
    }
    let Some(first_x) = src.first().map(|p| p.x) else {
        return Vec::new();
    };
    let Some(last_x) = src.last().map(|p| p.x) else {
        return Vec::new();
    };
    let Some(g_seg_min) = scale_transform(seg_x.scale, seg_x.domain_min) else {
        return Vec::new();
    };
    let Some(g_seg_max) = scale_transform(seg_x.scale, seg_x.domain_max) else {
        return Vec::new();
    };

    let seg_lo = g_seg_min.min(g_seg_max);
    let seg_hi = g_seg_min.max(g_seg_max);
    let (lo_t, hi_t) = if matches!(seg_x.scale, AxisScale::Reciprocal) && first_x * last_x <= 0.0 {
        if seg_x.domain_min > 0.0 {
            if last_x <= 0.0 {
                return Vec::new();
            }
            let Some(gx1) = scale_transform(seg_x.scale, last_x) else {
                return Vec::new();
            };
            (gx1.max(seg_lo), seg_hi)
        } else {
            if first_x >= 0.0 {
                return Vec::new();
            }
            let Some(gx0) = scale_transform(seg_x.scale, first_x) else {
                return Vec::new();
            };
            (seg_lo, gx0.min(seg_hi))
        }
    } else if matches!(seg_x.scale, AxisScale::Reciprocal) {
        if first_x * seg_x.domain_min <= 0.0 {
            return Vec::new();
        }
        match (scale_transform(seg_x.scale, first_x), scale_transform(seg_x.scale, last_x)) {
            (Some(gx0), Some(gx1)) => (gx0.min(gx1).max(seg_lo), gx0.max(gx1).min(seg_hi)),
            _ => return Vec::new(),
        }
    } else {
        match (scale_transform(seg_x.scale, first_x), scale_transform(seg_x.scale, last_x)) {
            (Some(gx0), Some(gx1)) => (gx0.min(gx1).max(seg_lo), gx0.max(gx1).min(seg_hi)),
            (None, Some(gx1)) => (seg_lo, gx1.min(seg_hi)),
            (Some(gx0), None) => (gx0.max(seg_lo), seg_hi),
            (None, None) => (seg_lo, seg_hi),
        }
    };
    if hi_t <= lo_t {
        return Vec::new();
    }

    let n = target_n.max(2);
    let use_log_interp = is_log_like(seg_x.scale);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let frac = (i as f64) / ((n - 1) as f64);
        let t = lo_t + frac * (hi_t - lo_t);
        let Some(x) = scale_inverse(seg_x.scale, t) else {
            continue;
        };
        if let Some(pt) = interpolate_curve_sample(src, x, use_log_interp) {
            out.push(pt);
        }
    }
    out
}

pub(super) fn interpolate_curve_sample(src: &[CurveSamplePoint], x: f64, use_log_x: bool) -> Option<CurveSamplePoint> {
    let first = src.first()?;
    let last = src.last()?;
    let domain_tol = (last.x - first.x).abs().max(first.x.abs()).max(last.x.abs()) * 1e-12;
    if !x.is_finite() || x < first.x - domain_tol || x > last.x + domain_tol {
        return None;
    }
    let idx = src.partition_point(|p| p.x <= x);
    if idx == 0 {
        return Some(*first);
    }
    if idx >= src.len() {
        return Some(*last);
    }
    let a = *src.get(idx - 1)?;
    let b = *src.get(idx)?;
    let w = if use_log_x && a.x > 0.0 && b.x > 0.0 && x > 0.0 {
        let span = b.x.ln() - a.x.ln();
        let ratio = (x.ln() - a.x.ln()) / span;
        if span.abs() > 0.0 && ratio.is_finite() { ratio.clamp_or_lo(0.0, 1.0) } else { 0.0 }
    } else {
        let span = b.x - a.x;
        let ratio = (x - a.x) / span;
        if span.abs() > 0.0 && ratio.is_finite() { ratio.clamp_or_lo(0.0, 1.0) } else { 0.0 }
    };
    let lerp = |va: f64, vb: f64| va + w * (vb - va);
    let lerp_opt = |oa: Option<f64>, ob: Option<f64>| match (oa, ob) {
        (Some(va), Some(vb)) => Some(lerp(va, vb)),
        _ => None,
    };
    Some(CurveSamplePoint {
        x,
        y: lerp(a.y, b.y),
        ci_lower: lerp_opt(a.ci_lower, b.ci_lower),
        ci_upper: lerp_opt(a.ci_upper, b.ci_upper),
        pred_lower: lerp_opt(a.pred_lower, b.pred_lower),
        pred_upper: lerp_opt(a.pred_upper, b.pred_upper),
    })
}

#[derive(Clone, Copy)]
struct OverlayRenderCtx<'a> {
    spec: &'a RegressionOverlaySpec,
    interior_dash: LineDashStyle,
    support_bounds: Option<(f64, f64)>,
    color: Rgba8,
    clip: RectPt,
    dx_pt: f64,
    dy_pt: f64,
    legacy_v1: bool,
    fit_curve_pt: f64,
}

#[derive(Default)]
struct OverlayBandBuffers {
    pred: Vec<(PointPt, PointPt)>,
    ci: Vec<(PointPt, PointPt)>,
    curve: Vec<(f64, PointPt)>,
}

fn emit_overlay_bands_and_curve(
    primitives: &mut Vec<ScenePrimitive>,
    warnings: &mut Vec<ChartWarning>,
    samples: &[CurveSamplePoint],
    seg_x: &ResolvedSegment,
    y_axis: &SegmentedAxis,
    ctx: OverlayRenderCtx<'_>,
) -> (bool, bool, bool) {
    // Split runs cleanly per Y AxisSegment so discontinuous Y segments never join across gaps.
    let mut bufs = OverlayBandBuffers::default();
    let mut active_y_seg: Option<usize> = None;
    let mut warned_clip = false;
    let mut has_extrap = false;
    let mut drew_lo = false;
    let mut drew_hi = false;

    for sp in samples {
        let Some(raw_px) = seg_x.map_strict(sp.x) else {
            continue;
        };
        let px = raw_px + ctx.dx_pt;
        let mapped_y = y_axis.map_value(sp.y);
        if let Some((sy, py)) = mapped_y {
            if active_y_seg.is_some() && active_y_seg != Some(sy) {
                let (e, lo, hi) = flush_overlay_run(primitives, &mut bufs, ctx);
                has_extrap |= e;
                drew_lo |= lo;
                drew_hi |= hi;
            }
            active_y_seg = Some(sy);
            bufs.curve.push((sp.x, PointPt::new(px, py + ctx.dy_pt)));
            if let Some(y_seg) = y_axis.segments.get(sy) {
                if ctx.spec.show_prediction_band
                    && let (Some(lo), Some(hi)) = (sp.pred_lower, sp.pred_upper)
                {
                    let (py_lo, c1) = y_seg.map_clamped(lo);
                    let (py_hi, c2) = y_seg.map_clamped(hi);
                    if (c1 || c2) && !warned_clip && is_log_like(y_seg.scale) && (lo <= 0.0 || hi <= 0.0) {
                        warned_clip = true;
                        warnings.push(ChartWarning::new("log_axis_floor_clip", "prediction band clipped cleanly to log-axis floor"));
                    }
                    bufs.pred.push((PointPt::new(px, py_lo + ctx.dy_pt), PointPt::new(px, py_hi + ctx.dy_pt)));
                }
                if ctx.spec.show_confidence_band
                    && let (Some(lo), Some(hi)) = (sp.ci_lower, sp.ci_upper)
                {
                    let (py_lo, c1) = y_seg.map_clamped(lo);
                    let (py_hi, c2) = y_seg.map_clamped(hi);
                    if (c1 || c2) && !warned_clip && is_log_like(y_seg.scale) && (lo <= 0.0 || hi <= 0.0) {
                        warned_clip = true;
                        warnings.push(ChartWarning::new("log_axis_floor_clip", "confidence band clipped cleanly to log-axis floor"));
                    }
                    bufs.ci.push((PointPt::new(px, py_lo + ctx.dy_pt), PointPt::new(px, py_hi + ctx.dy_pt)));
                }
            }
        } else {
            let (e, lo, hi) = flush_overlay_run(primitives, &mut bufs, ctx);
            has_extrap |= e;
            drew_lo |= lo;
            drew_hi |= hi;
            active_y_seg = None;
        }
    }
    let (e, lo, hi) = flush_overlay_run(primitives, &mut bufs, ctx);
    (has_extrap || e, drew_lo || lo, drew_hi || hi)
}

fn emit_curve_stroke_run(primitives: &mut Vec<ScenePrimitive>, pts: &[PointPt], dash: LineDashStyle, ctx: OverlayRenderCtx<'_>) {
    if pts.len() < 2 {
        return;
    }
    let fitted = if !ctx.legacy_v1 && pts.len() >= 4 {
        let p = fit_polyline_to_cubics(pts, DEFAULT_CURVE_FIT_TOLERANCE_PT);
        (!p.is_empty()).then_some(p)
    } else {
        build_connecting_path(pts, LineConnectionKind::PointToPoint)
    };
    if let Some(path) = fitted {
        primitives.push(ScenePrimitive::Path {
            path,
            fill: None,
            stroke: Some(stroke_with_dash(ctx.color, ctx.fit_curve_pt, dash)),
            clip: Some(ctx.clip),
        });
    }
}

fn flush_overlay_run(primitives: &mut Vec<ScenePrimitive>, bufs: &mut OverlayBandBuffers, ctx: OverlayRenderCtx<'_>) -> (bool, bool, bool) {
    emit_band_geometry(primitives, &bufs.pred, ctx.spec.shaded_ribbon, ctx.color.with_alpha(38), LineDashStyle::Dotted, ctx.clip);
    emit_band_geometry(primitives, &bufs.ci, ctx.spec.shaded_ribbon, ctx.color.with_alpha(68), LineDashStyle::Dashed, ctx.clip);
    let mut has_extrap = false;
    let mut drew_lo = false;
    let mut drew_hi = false;
    if bufs.curve.len() >= 2 {
        let extrap_dash = if ctx.interior_dash == LineDashStyle::Solid { LineDashStyle::Dashed } else { ctx.interior_dash };
        match ctx.support_bounds {
            Some((obs_lo, obs_hi)) => {
                let tol = (obs_hi - obs_lo).abs().max(obs_lo.abs()).max(obs_hi.abs()) * 1e-9;
                let mut left_extrap = Vec::new();
                let mut interior = Vec::new();
                let mut right_extrap = Vec::new();
                let mut prev: Option<(f64, PointPt)> = None;
                let lerp_pt = |a: (f64, PointPt), b: (f64, PointPt), bx: f64| -> PointPt {
                    let span = b.0 - a.0;
                    let t = if span.abs() > 0.0 { ((bx - a.0) / span).clamp_or_lo(0.0, 1.0) } else { 0.0 };
                    PointPt::new(a.1.x + t * (b.1.x - a.1.x), a.1.y + t * (b.1.y - a.1.y))
                };
                for &(x, pt) in &bufs.curve {
                    if let Some(p) = prev {
                        if p.0 < obs_lo - tol && x >= obs_lo - tol {
                            let bp = lerp_pt(p, (x, pt), obs_lo);
                            left_extrap.push(bp);
                            interior.push(bp);
                            drew_lo = true;
                        }
                        if p.0 <= obs_hi + tol && x > obs_hi + tol {
                            let bp = lerp_pt(p, (x, pt), obs_hi);
                            interior.push(bp);
                            right_extrap.push(bp);
                            drew_hi = true;
                        }
                    }
                    if x < obs_lo - tol {
                        left_extrap.push(pt);
                        has_extrap = true;
                    } else if x > obs_hi + tol {
                        right_extrap.push(pt);
                        has_extrap = true;
                    } else {
                        interior.push(pt);
                    }
                    prev = Some((x, pt));
                }
                emit_curve_stroke_run(primitives, &left_extrap, extrap_dash, ctx);
                emit_curve_stroke_run(primitives, &interior, ctx.interior_dash, ctx);
                emit_curve_stroke_run(primitives, &right_extrap, extrap_dash, ctx);
                drew_lo &= left_extrap.len() >= 2 && interior.len() >= 2;
                drew_hi &= right_extrap.len() >= 2 && interior.len() >= 2;
            }
            None => {
                let pts: Vec<PointPt> = bufs.curve.iter().map(|(_, pt)| *pt).collect();
                emit_curve_stroke_run(primitives, &pts, ctx.interior_dash, ctx);
            }
        }
    }
    bufs.pred.clear();
    bufs.ci.clear();
    bufs.curve.clear();
    (has_extrap, drew_lo, drew_hi)
}

fn emit_extrapolated_midpoint_markers(
    primitives: &mut Vec<ScenePrimitive>,
    warnings: &mut Vec<ChartWarning>,
    midpoints: &[curvebook_doc::ExtrapolatedMidpoint],
    target: OverlayDrawTarget<'_>,
) {
    let marker = curvebook_palette::MarkerStyle {
        shape: curvebook_palette::MarkerShape::Diamond,
        fill_mode: curvebook_palette::MarkerFillMode::Open,
        size_pt: 6.0,
        fill_color: Rgba8::TRANSPARENT,
        stroke_color: target.color,
        stroke_width_pt: target.fit_curve_pt.max(1.0),
    };
    for mp in midpoints {
        if !mp.x.is_finite() {
            continue;
        }
        let mx = mp.x + target.dx_data;
        let (_, raw_px, x_clipped) = target.x_axis.map_clamped_to_nearest(mx);
        let px = (raw_px + target.dx_pt).clamp_or_lo(target.clip.x + 5.0, (target.clip.right() - 5.0).max(target.clip.x + 5.0));
        let (py, y_missing) = match mp.y.filter(|v| v.is_finite()) {
            Some(yv) => {
                let (_, raw_py, _) = target.y_axis.map_clamped_to_nearest(yv);
                ((raw_py + target.dy_pt).clamp_or_lo(target.clip.y + 8.0, (target.clip.bottom() - 8.0).max(target.clip.y + 8.0)), false)
            }
            None => (
                (target.clip.y + 0.5 * target.clip.height).clamp_or_lo(target.clip.y + 8.0, (target.clip.bottom() - 8.0).max(target.clip.y + 8.0)),
                true,
            ),
        };
        let arrow = if x_clipped || y_missing {
            if mx < target.x_axis.segments.first().map_or(mx, |s| s.domain_min.min(s.domain_max)) { "<- " } else { " ->" }
        } else {
            ""
        };
        if !y_missing {
            crate::markers::emit_marker(primitives, PointPt::new(px, py), &marker, Some(target.clip));
        }
        let anchor = if px > target.clip.x + target.clip.width * 0.65 { TextAnchor::End } else { TextAnchor::Start };
        let lx = px + if anchor == TextAnchor::Start { 5.0 } else { -5.0 };
        let label = if y_missing { format!("{} = {}{} (extrap.)", mp.name, mp.x, arrow) } else { format!("{}{} (extrap.)", mp.name, arrow) };
        primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(label),
            anchor_pt: PointPt::new(lx.clamp_or_lo(target.clip.x + 2.0, (target.clip.right() - 2.0).max(target.clip.x + 2.0)), py - 4.0),
            anchor,
            font_size_pt: 7.0, // design-token-exempt: micro extrapolated midpoint callout label
            rotation_deg: 0.0,
            color: target.color,
        }));
        warnings.push(ChartWarning::notice("extrapolated_midpoint", format!("{} = {} lies outside observed predictor range", mp.name, mp.x)));
    }
}

fn emit_band_geometry(
    primitives: &mut Vec<ScenePrimitive>,
    pairs: &[(PointPt, PointPt)],
    shaded: bool,
    fill_color: Rgba8,
    dash: LineDashStyle,
    clip: RectPt,
) {
    if pairs.len() < 2 {
        return;
    }
    if shaded {
        let [first, rest @ ..] = pairs else { return };
        let mut cmds = Vec::with_capacity(pairs.len() * 2 + 1);
        cmds.push(PathCmd::MoveTo(first.1));
        for &(_, upper) in rest {
            cmds.push(PathCmd::LineTo(upper));
        }
        for &(lower, _) in pairs.iter().rev() {
            cmds.push(PathCmd::LineTo(lower));
        }
        cmds.push(PathCmd::Close);
        primitives.push(ScenePrimitive::Path {
            path: Path2D { commands: cmds },
            fill: Some(FillPaint::solid(fill_color)),
            stroke: None,
            clip: Some(clip),
        });
    } else {
        let stroke = Some(stroke_with_dash(fill_color.with_alpha(180), 0.9, dash));
        let lo_pts: Vec<PointPt> = pairs.iter().map(|p| p.0).collect();
        let hi_pts: Vec<PointPt> = pairs.iter().map(|p| p.1).collect();
        for pts in [lo_pts, hi_pts] {
            if let Some(path) = build_connecting_path(&pts, LineConnectionKind::PointToPoint) {
                primitives.push(ScenePrimitive::Path { path, fill: None, stroke, clip: Some(clip) });
            }
        }
    }
}
