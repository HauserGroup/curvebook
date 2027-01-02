//! Default group-graph error-bar presentation helpers (`F4.1`, `SP2.2`).

use curvebook_doc::{ErrorBarSpec, GraphicalDataObject, SmallNErrorBars, SummaryMeasure};
use curvebook_math::SafeClamp;
use curvebook_palette::{FillPattern, MarkerStyle, Rgba8};

use super::items::{emit_clipped_domain_warning, oriented_pt, oriented_span_rect};
use super::{CategorySlotItem, ExtractedKind, RawObs, SlotGeom, raw_values};
use crate::hatching::{HatchMetrics, emit_patterned_path, emit_patterned_rect};
use crate::scene::{ChartScene, ChartWarning, FillPaint, LineCap, Path2D, PointPt, RectPt, ScenePrimitive, StrokePaint};
use crate::xy::{SegmentedAxis, compute_central_tendency, compute_raw_error_bounds, format_point_value, is_log_like};

pub(super) type SummaryEb<'a> = (f64, f64, f64, Vec<RawObs>, Option<&'a ErrorBarSpec>);

/// Omit the app-chosen 95% CI error bar at `n <= 3` in the default group-graph view (`F4.1`, `SP2.2`),
/// without overriding user-chosen error bars.
pub(crate) fn should_omit_default_small_n_error_bar(gdo: &GraphicalDataObject, eb: &ErrorBarSpec, n: usize, has_stack_group: bool) -> bool {
    let is_stacked =
        has_stack_group && (eb.small_n == SmallNErrorBars::BeforeSchema16 || matches!(gdo, GraphicalDataObject::BarWithReplicates { .. }));
    !is_stacked
        && eb.is_omitted_at(n)
        && matches!(gdo, GraphicalDataObject::BarWithReplicates { replicate_overlay: Some(_), .. } | GraphicalDataObject::AlignedDotPlot { .. })
}

/// Bars saved before schema v16 lose their fill together with the omitted interval, so that such a
/// figure keeps the look it was saved with.
pub(super) fn omission_hides_bar(item: &CategorySlotItem, active_eb: Option<&ErrorBarSpec>) -> bool {
    active_eb.is_none() && item.y_error_bars.is_some_and(|eb| eb.small_n == SmallNErrorBars::BeforeSchema16)
}

pub(super) fn effective_raw_error_bars(item: &CategorySlotItem, n: usize) -> Option<&ErrorBarSpec> {
    let eb = item.y_error_bars.as_ref()?;
    (!should_omit_default_small_n_error_bar(&item.gdo, eb, n, item.stack_group.is_some())).then_some(eb)
}

pub(super) fn effective_raw_error_bars_for_graph<'a>(
    item: &'a CategorySlotItem,
    n: usize,
    _graph: &curvebook_doc::GraphSheet,
) -> Option<&'a ErrorBarSpec> {
    effective_raw_error_bars(item, n)
}

pub(super) fn resolve_summary_and_eb<'a>(
    item: &'a CategorySlotItem,
    summary: SummaryMeasure,
    warnings: &mut Vec<ChartWarning>,
) -> Option<SummaryEb<'a>> {
    match &item.payload {
        ExtractedKind::PreSummarized { center, lower, upper, .. } => Some((*center, *lower, *upper, Vec::new(), item.y_error_bars.as_ref())),
        ExtractedKind::Raw(obs) => {
            let vals = raw_values(obs);
            let c = compute_central_tendency(&vals, summary, warnings)?;
            let eb_eff = effective_raw_error_bars(item, vals.len());
            let (lo, hi) = eb_eff.map_or((c, c), |eb| compute_raw_error_bounds(&vals, c, summary, eb.metric, 0.05, warnings));
            Some((c, lo, hi, obs.clone(), eb_eff))
        }
    }
}

pub(super) fn emit_center_crossbar(scene: &mut ChartScene, cx: f64, pv: f64, width_pt: f64, is_horizontal: bool, clip: RectPt) {
    let h = (width_pt * 0.35).max(5.0);
    let p0 = if is_horizontal { PointPt::new(pv, cx - h) } else { PointPt::new(cx - h, pv) };
    let p1 = if is_horizontal { PointPt::new(pv, cx + h) } else { PointPt::new(cx + h, pv) };
    let stroke_w = 1.5;
    if let Some(bg) = scene.background.filter(|c| c.a == 255) {
        let mut knockout = StrokePaint::solid(bg, stroke_w + 1.5);
        knockout.cap = LineCap::Round;
        scene.primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(knockout), clip: Some(clip) });
    }
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(p0, p1),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, stroke_w)),
        clip: Some(clip),
    });
}

/// Floor diameter (pt) for adaptive beeswarm dot downscaling on tight saturated clusters.
const ADAPTIVE_DOT_MIN_SIZE_PT: f64 = 3.0;
/// Floor stroke width (pt) for adaptive beeswarm dot downscaling on stroked markers.
const ADAPTIVE_DOT_MIN_STROKE_PT: f64 = 0.6;

fn scale_marker_for_density(m: MarkerStyle, scale: f64) -> MarkerStyle {
    if scale >= 1.0 - 1e-6 {
        return m;
    }
    let size_pt =
        if m.size_pt.is_finite() && m.size_pt > ADAPTIVE_DOT_MIN_SIZE_PT { (m.size_pt * scale).max(ADAPTIVE_DOT_MIN_SIZE_PT) } else { m.size_pt };
    let stroke_width_pt = if m.stroke_width_pt.is_finite() && m.stroke_width_pt > ADAPTIVE_DOT_MIN_STROKE_PT {
        (m.stroke_width_pt * scale).max(ADAPTIVE_DOT_MIN_STROKE_PT)
    } else {
        m.stroke_width_pt
    };
    MarkerStyle { size_pt, stroke_width_pt, ..m }
}

/// Compute deterministic beeswarm offsets for `mapped`, proportionally scaling down marker sizes
/// (down to `3.0 pt` diameter / `0.6 pt` stroke) when a tight group would otherwise saturate
/// `±max_half_w`, so clusters fit cleanly with minimal or zero overlap (`F4.2`).
pub(super) fn resolve_adaptive_beeswarm_offsets(
    pts_v: &[f64],
    max_half_w: f64,
    max_dot_r: f64,
    mapped: &mut [(f64, &RawObs, MarkerStyle)],
) -> Vec<f64> {
    let (offsets, saturated) = crate::scales::position::deterministic_beeswarm_offsets_with_saturation(pts_v, max_half_w, max_dot_r);
    if !saturated || mapped.len() < 2 || !max_half_w.is_finite() || max_half_w <= 0.0 {
        return offsets;
    }

    let max_size_pt = mapped.iter().map(|(_, _, m)| m.size_pt).filter(|v| v.is_finite()).fold(0.0_f64, f64::max);
    if max_size_pt <= ADAPTIVE_DOT_MIN_SIZE_PT + 1e-6 {
        return offsets;
    }
    let min_scale = (ADAPTIVE_DOT_MIN_SIZE_PT / max_size_pt).clamp_or_lo(0.0, 1.0);
    let max_r_at_scale = |scale: f64| -> f64 {
        mapped.iter().map(|(_, _, m)| crate::markers::marker_outer_radius_pt(&scale_marker_for_density(*m, scale))).fold(1.2_f64, f64::max)
    };

    let (min_offsets, min_saturated) =
        crate::scales::position::deterministic_beeswarm_offsets_with_saturation(pts_v, max_half_w, max_r_at_scale(min_scale));
    let (best_scale, best_offsets) = if min_saturated {
        (min_scale, min_offsets)
    } else {
        let mut lo = min_scale;
        let mut hi = 1.0_f64;
        let mut best_s = min_scale;
        let mut best_off = min_offsets;
        for _ in 0..6 {
            let mid = 0.5 * (lo + hi);
            let (cand_off, cand_sat) =
                crate::scales::position::deterministic_beeswarm_offsets_with_saturation(pts_v, max_half_w, max_r_at_scale(mid));
            if cand_sat {
                hi = mid;
            } else {
                lo = mid;
                best_s = mid;
                best_off = cand_off;
            }
        }
        (best_s, best_off)
    };

    for (_, _, m) in mapped.iter_mut() {
        *m = scale_marker_for_density(*m, best_scale);
    }
    best_offsets
}

pub(super) const MAX_REPLICATE_MARKERS: usize = 4_096;

pub(super) fn subsample_sorted_indices(pts_v: &[f64], cap: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..pts_v.len()).collect();
    order.sort_by(|&a, &b| match (pts_v.get(a), pts_v.get(b)) {
        (Some(va), Some(vb)) => va.total_cmp(vb).then_with(|| a.cmp(&b)),
        _ => a.cmp(&b),
    });
    if order.len() <= cap || cap < 2 {
        return order.into_iter().take(cap).collect();
    }
    let last = (order.len() - 1) as u64;
    let denom = (cap - 1) as u64;
    (0..cap).filter_map(|i| order.get(((i as u64 * last) / denom) as usize).copied()).collect()
}

/// Report data points that could not be placed on the value axis.
pub(super) fn warn_hidden_points(warnings: &mut Vec<ChartWarning>, val_axis: &SegmentedAxis, series_label: &str, hidden: &[f64]) {
    let on_log_axis = val_axis.segments.iter().any(|s| is_log_like(s.scale));
    let non_positive = if on_log_axis { hidden.iter().filter(|v| **v <= 0.0).count() } else { 0 };
    let points = |k: usize| if k == 1 { String::from("1 point") } else { format!("{k} points") };
    if non_positive > 0 {
        warnings.push(ChartWarning::new(
            "non_positive_on_log_axis",
            format!(
                "{} in '{series_label}' at zero or below cannot be drawn on the log axis; any summary drawn for the group still includes them",
                points(non_positive)
            ),
        ));
    }
    let off_scale = hidden.len() - non_positive;
    if off_scale > 0 {
        warnings.push(ChartWarning::new("axis_segment_out_of_range", format!("{} in '{series_label}' hidden outside axis range", points(off_scale))));
    }
}

/// Report that the summary value of a group has no place on the value axis. `lost` names what is
/// missing from the figure because of that, with its verb ("its error bar is").
#[doc(hidden)]
pub fn warn_hidden_summary(warnings: &mut Vec<ChartWarning>, val_axis: &SegmentedAxis, series_label: &str, value: f64, lost: &str) {
    if val_axis.map_value(value).is_some() {
        return;
    }
    warnings.push(ChartWarning::new(
        "axis_segment_out_of_range",
        format!("the summary value of '{series_label}' ({}) is outside the axis range, so {lost} not drawn", format_point_value(value)),
    ));
}

/// Report a median or centre whose line is missing because the axis does not show its value.
pub(super) fn warn_hidden_center(warnings: &mut Vec<ChartWarning>, val_axis: &SegmentedAxis, series_label: &str, center: f64) {
    if center > 0.0 || !val_axis.segments.iter().any(|s| is_log_like(s.scale)) {
        warn_hidden_summary(warnings, val_axis, series_label, center, "its line is");
    }
}

/// Orientation-parameterized floating-bar configuration shared across column, grouped, and
/// multivariate categorical summary renderers.
#[doc(hidden)]
pub struct FloatingBarRenderCfg<'a> {
    pub cx: f64,
    pub slot_w_pt: f64,
    pub fill_color: Rgba8,
    pub border_color: Rgba8,
    pub fill_pattern: FillPattern,
    pub border_width_pt: f64,
    pub val_axis: &'a SegmentedAxis,
    pub is_horizontal: bool,
}

pub(super) fn render_floating_bar_item_oriented(
    scene: &mut ChartScene,
    item: &CategorySlotItem,
    slot: SlotGeom,
    val_axis: &SegmentedAxis,
    is_horizontal: bool,
) -> Option<f64> {
    let GraphicalDataObject::FloatingBar { summary, fill_color, border_color, border_width_pt } = item.gdo else {
        return None;
    };
    let (lo, hi, mid) = match &item.payload {
        ExtractedKind::PreSummarized { center, lower, upper, .. } => (lower.min(*upper), lower.max(*upper), summary.map(|_| *center)),
        ExtractedKind::Raw(obs) => {
            let vals = raw_values(obs);
            let sorted = curvebook_math::sorted_finite(&vals);
            let (Some(&min_v), Some(&max_v)) = (sorted.first(), sorted.last()) else {
                return None;
            };
            let mid_v = summary.and_then(|s| compute_central_tendency(&sorted, s, &mut scene.warnings));
            (min_v, max_v, mid_v)
        }
    };
    let bar_w_pt = item.bar_width_override_pt.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(slot.width_pt);
    render_floating_bar_bounds(
        scene,
        lo,
        hi,
        mid,
        &FloatingBarRenderCfg {
            cx: slot.cx,
            slot_w_pt: bar_w_pt,
            fill_color,
            border_color,
            fill_pattern: item.fill_pattern,
            border_width_pt,
            val_axis,
            is_horizontal,
        },
    )
}

#[doc(hidden)]
pub fn render_floating_bar_bounds(scene: &mut ChartScene, lo: f64, hi: f64, mid: Option<f64>, cfg: &FloatingBarRenderCfg<'_>) -> Option<f64> {
    let clip = scene.plot_rect_pt;
    let (_, _, c_lo) = cfg.val_axis.map_clamped_to_nearest(lo);
    let (_, _, c_hi) = cfg.val_axis.map_clamped_to_nearest(hi);
    if c_lo || c_hi {
        emit_clipped_domain_warning(&mut scene.warnings, cfg.val_axis, &[lo, hi]);
    }
    let border = (cfg.border_width_pt > 0.0).then(|| StrokePaint::solid(cfg.border_color, cfg.border_width_pt));
    let mut extent_pt: Option<f64> = None;
    for span in cfg.val_axis.map_interval(lo, hi) {
        let seg_clip = cfg.val_axis.segment_clip_rect(clip, span.segment_index);
        let rect = oriented_span_rect(cfg.cx, cfg.is_horizontal, 0.5 * cfg.slot_w_pt, span.start_pt, span.end_pt);
        emit_patterned_rect(&mut scene.primitives, rect, cfg.fill_color, cfg.fill_pattern, border, Some(seg_clip), HatchMetrics::PLOT);
        let ext = if cfg.is_horizontal { rect.right() } else { rect.y };
        extent_pt = Some(match extent_pt {
            Some(prev) => {
                if cfg.is_horizontal {
                    prev.max(ext)
                } else {
                    prev.min(ext)
                }
            }
            None => ext,
        });
    }

    if let Some(m) = mid
        && let Some((seg_idx, pv_m)) = cfg.val_axis.map_value(m)
    {
        let seg_clip = cfg.val_axis.segment_clip_rect(clip, seg_idx);
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(
                oriented_pt(cfg.cx, cfg.is_horizontal, -0.5 * cfg.slot_w_pt, pv_m),
                oriented_pt(cfg.cx, cfg.is_horizontal, 0.5 * cfg.slot_w_pt, pv_m),
            ),
            fill: None,
            stroke: Some(StrokePaint::solid(cfg.border_color, cfg.border_width_pt.max(1.2))),
            clip: Some(seg_clip),
        });
    }
    extent_pt
}

/// Emit `violin_tails_clamped` when unclipped KDE tails extend beyond the axis range by a
/// scale-relative tolerance, formatting bounds adaptively for small-scale assays.
pub(super) fn maybe_warn_violin_tails_clamped(
    warnings: &mut Vec<ChartWarning>,
    val_axis: &SegmentedAxis,
    unclipped_bounds: Option<(f64, f64)>,
    kind_label: &str,
) {
    let Some((kde_lo, kde_hi)) = unclipped_bounds else {
        return;
    };
    if val_axis.segments.is_empty() || warnings.iter().any(|w| w.code == "violin_tails_clamped") {
        return;
    }
    let axis_min = val_axis.segments.iter().map(|s| s.domain_min.min(s.domain_max)).fold(f64::INFINITY, f64::min);
    let axis_max = val_axis.segments.iter().map(|s| s.domain_min.max(s.domain_max)).fold(f64::NEG_INFINITY, f64::max);
    let axis_span = (axis_max - axis_min).abs();
    let tol = if axis_span > 0.0 { axis_span * 1e-6 } else { axis_min.abs().max(axis_max.abs()) * 1e-6 };
    if kde_lo < axis_min - tol || kde_hi > axis_max + tol {
        let lo_s = curvebook_math::format::format_adaptive_scalar(kde_lo, 4);
        let hi_s = curvebook_math::format::format_adaptive_scalar(kde_hi, 4);
        let amin_s = curvebook_math::format::format_adaptive_scalar(axis_min, 4);
        let amax_s = curvebook_math::format::format_adaptive_scalar(axis_max, 4);
        warnings.push(ChartWarning::new(
            "violin_tails_clamped",
            format!("{kind_label} KDE tails [{lo_s}, {hi_s}] extend beyond axis range [{amin_s}, {amax_s}] and were clamped"),
        ));
    }
}

/// Parameters for segment-aware KDE violin/raincloud contour emission.
pub(super) struct SegmentedViolinContourCfg<'a> {
    pub profile: &'a [(f64, f64)],
    pub base_coord_pt: f64,
    pub left_scale: f64,
    pub right_scale: f64,
    pub val_axis: &'a SegmentedAxis,
    pub is_horizontal: bool,
    pub clip: RectPt,
}

/// Partition a KDE profile by `val_axis` segment index and emit one closed contour per segment
/// clipped to that segment's plot sub-rect, returning the updated peak extent along the value axis.
pub(super) fn emit_segmented_violin_contours<F>(scene: &mut ChartScene, cfg: &SegmentedViolinContourCfg<'_>, mut emit_path: F) -> Option<f64>
where
    F: FnMut(&mut ChartScene, Path2D, RectPt),
{
    let mut current_seg: Option<usize> = None;
    let mut right_pts: Vec<PointPt> = Vec::with_capacity(cfg.profile.len());
    let mut left_pts: Vec<PointPt> = Vec::with_capacity(cfg.profile.len());
    let mut extent_pt: Option<f64> = None;

    let flush = |scene: &mut ChartScene, seg_idx: usize, right_pts: &mut Vec<PointPt>, left_pts: &mut Vec<PointPt>, emit_path: &mut F| {
        if right_pts.len() >= 2 {
            let path = crate::curve_geom::build_fitted_violin_path(right_pts, left_pts, crate::curve_geom::DEFAULT_CURVE_FIT_TOLERANCE_PT);
            let seg_clip = cfg.val_axis.segment_clip_rect(cfg.clip, seg_idx);
            emit_path(scene, path, seg_clip);
        }
        right_pts.clear();
        left_pts.clear();
    };

    for &(yv, norm_d) in cfg.profile {
        match cfg.val_axis.map_value(yv) {
            Some((seg_idx, pv)) => {
                if let Some(prev) = current_seg
                    && prev != seg_idx
                {
                    flush(scene, prev, &mut right_pts, &mut left_pts, &mut emit_path);
                }
                current_seg = Some(seg_idx);
                right_pts.push(oriented_pt(cfg.base_coord_pt, cfg.is_horizontal, norm_d * cfg.right_scale, pv));
                left_pts.push(oriented_pt(cfg.base_coord_pt, cfg.is_horizontal, norm_d * cfg.left_scale, pv));
                extent_pt = Some(match extent_pt {
                    Some(prev) => {
                        if cfg.is_horizontal {
                            prev.max(pv)
                        } else {
                            prev.min(pv)
                        }
                    }
                    None => pv,
                });
            }
            None => {
                if let Some(prev) = current_seg.take() {
                    flush(scene, prev, &mut right_pts, &mut left_pts, &mut emit_path);
                }
            }
        }
    }
    if let Some(prev) = current_seg.take() {
        flush(scene, prev, &mut right_pts, &mut left_pts, &mut emit_path);
    }
    extent_pt
}

/// Parameters for segment-aware box-and-whisker emission shared by boxplots and rainclouds.
pub(super) struct SegmentedBoxWhiskerCfg<'a> {
    pub cx: f64,
    pub box_w: f64,
    pub cap_half: f64,
    pub val_axis: &'a SegmentedAxis,
    pub is_horizontal: bool,
    pub fill_color: Rgba8,
    pub fill_pattern: FillPattern,
    pub whisker_stroke: StrokePaint,
    pub box_stroke: StrokePaint,
    pub median_stroke: StrokePaint,
}

/// Emit whisker stems, whisker caps, IQR box, and median rule split cleanly per axis segment.
pub(super) fn emit_segmented_box_and_whiskers(
    scene: &mut ChartScene,
    w_lo: f64,
    q1: f64,
    median: f64,
    q3: f64,
    w_hi: f64,
    cfg: &SegmentedBoxWhiskerCfg<'_>,
) -> f64 {
    let clip = scene.plot_rect_pt;
    let cx = cfg.cx;
    let is_horizontal = cfg.is_horizontal;
    let mut extent_pt = if is_horizontal { clip.x } else { clip.bottom() };
    let mut track = |v: f64| {
        extent_pt = if is_horizontal { extent_pt.max(v) } else { extent_pt.min(v) };
    };

    // Lower & upper whisker stems clipped per segment.
    for (lo_d, hi_d) in [(w_lo, q1), (q3, w_hi)] {
        for span in cfg.val_axis.map_interval(lo_d, hi_d) {
            let seg_clip = cfg.val_axis.segment_clip_rect(clip, span.segment_index);
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(oriented_pt(cx, is_horizontal, 0.0, span.start_pt), oriented_pt(cx, is_horizontal, 0.0, span.end_pt)),
                fill: None,
                stroke: Some(cfg.whisker_stroke),
                clip: Some(seg_clip),
            });
            track(span.start_pt);
            track(span.end_pt);
        }
    }
    // Whisker caps only where the whisker endpoint maps inside an axis segment.
    for end_val in [w_lo, w_hi] {
        if let Some((seg_idx, pv)) = cfg.val_axis.map_value(end_val) {
            let seg_clip = cfg.val_axis.segment_clip_rect(clip, seg_idx);
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(oriented_pt(cx, is_horizontal, -cfg.cap_half, pv), oriented_pt(cx, is_horizontal, cfg.cap_half, pv)),
                fill: None,
                stroke: Some(cfg.whisker_stroke),
                clip: Some(seg_clip),
            });
            track(pv);
        }
    }
    // IQR box split per segment.
    for span in cfg.val_axis.map_interval(q1, q3) {
        let seg_clip = cfg.val_axis.segment_clip_rect(clip, span.segment_index);
        let box_rect = oriented_span_rect(cx, is_horizontal, 0.5 * cfg.box_w, span.start_pt, span.end_pt);
        emit_patterned_rect(
            &mut scene.primitives,
            box_rect,
            cfg.fill_color,
            cfg.fill_pattern,
            Some(cfg.box_stroke),
            Some(seg_clip),
            HatchMetrics::PLOT,
        );
        track(if is_horizontal { box_rect.right() } else { box_rect.y });
    }
    // Median rule on its owning segment.
    if let Some((seg_idx, pv_med)) = cfg.val_axis.map_value(median) {
        let seg_clip = cfg.val_axis.segment_clip_rect(clip, seg_idx);
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(oriented_pt(cx, is_horizontal, -0.5 * cfg.box_w, pv_med), oriented_pt(cx, is_horizontal, 0.5 * cfg.box_w, pv_med)),
            fill: None,
            stroke: Some(cfg.median_stroke),
            clip: Some(seg_clip),
        });
        track(pv_med);
    }
    extent_pt
}

/// Emit a solid-filled patterned violin path (helper keeping `items.rs` and `raincloud.rs` concise).
pub(super) fn emit_patterned_violin_contour(
    scene: &mut ChartScene,
    path: Path2D,
    fill_color: Rgba8,
    fill_pattern: FillPattern,
    stroke_color: Rgba8,
    seg_clip: RectPt,
) {
    emit_patterned_path(
        &mut scene.primitives,
        path,
        fill_color,
        fill_pattern,
        Some(StrokePaint::solid(stroke_color, 1.0)),
        Some(seg_clip),
        HatchMetrics::PLOT,
    );
}

/// Emit a solid-filled half-violin polygon clipped to a segment sub-rect.
pub(super) fn emit_solid_violin_contour(scene: &mut ChartScene, path: Path2D, fill: FillPaint, stroke: Option<StrokePaint>, seg_clip: RectPt) {
    scene.primitives.push(ScenePrimitive::Path { path, fill: Some(fill), stroke, clip: Some(seg_clip) });
}
