//! Default group-graph error-bar presentation helpers (`F4.1`, `SP2.2`).

use curvebook_doc::{ErrorBarSpec, GraphicalDataObject, SummaryMeasure};
use curvebook_palette::{FillPattern, Rgba8};

use super::items::{emit_clipped_domain_warning, oriented_pt, oriented_span_rect};
use super::{CategorySlotItem, ExtractedKind, RawObs, SlotGeom, raw_values};
use crate::hatching::{HatchMetrics, emit_patterned_rect};
use crate::scene::{ChartScene, ChartWarning, Path2D, PointPt, RectPt, ScenePrimitive, StrokePaint};
use crate::xy::{SegmentedAxis, compute_central_tendency, compute_raw_error_bounds};

pub(super) type SummaryEb<'a> = (f64, f64, f64, Vec<RawObs>, Option<&'a ErrorBarSpec>);

/// Omit the default 95% CI error bar at `n <= 3` in the default group-graph view (`F4.1`, `SP2.2`),
/// without overriding user-chosen error bars or saved `LegacyV1` figures.
pub(super) fn should_omit_default_small_n_error_bar(
    gdo: &GraphicalDataObject,
    eb: &ErrorBarSpec,
    n: usize,
    has_stack_group: bool,
    legacy_v1: bool,
) -> bool {
    !legacy_v1
        && n <= 3
        && !has_stack_group
        && *eb == ErrorBarSpec::default()
        && matches!(gdo, GraphicalDataObject::BarWithReplicates { replicate_overlay: Some(_), .. } | GraphicalDataObject::AlignedDotPlot { .. })
}

pub(super) fn effective_raw_error_bars(item: &CategorySlotItem, n: usize, legacy_v1: bool) -> Option<&ErrorBarSpec> {
    let eb = item.y_error_bars.as_ref()?;
    (!should_omit_default_small_n_error_bar(&item.gdo, eb, n, item.stack_group.is_some(), legacy_v1)).then_some(eb)
}

pub(super) fn effective_raw_error_bars_for_graph<'a>(
    item: &'a CategorySlotItem,
    n: usize,
    graph: &curvebook_doc::GraphSheet,
) -> Option<&'a ErrorBarSpec> {
    effective_raw_error_bars(item, n, matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1))
}

pub(super) fn resolve_summary_and_eb<'a>(
    item: &'a CategorySlotItem,
    summary: SummaryMeasure,
    legacy_v1: bool,
    warnings: &mut Vec<ChartWarning>,
) -> Option<SummaryEb<'a>> {
    match &item.payload {
        ExtractedKind::PreSummarized { center, lower, upper, .. } => Some((*center, *lower, *upper, Vec::new(), item.y_error_bars.as_ref())),
        ExtractedKind::Raw(obs) => {
            let vals = raw_values(obs);
            let c = compute_central_tendency(&vals, summary, warnings)?;
            let eb_eff = effective_raw_error_bars(item, vals.len(), legacy_v1);
            let (lo, hi) = eb_eff.map_or((c, c), |eb| compute_raw_error_bounds(&vals, c, summary, eb.metric, 0.05, warnings));
            Some((c, lo, hi, obs.clone(), eb_eff))
        }
    }
}

pub(super) fn emit_center_crossbar(scene: &mut ChartScene, cx: f64, pv: f64, width_pt: f64, is_horizontal: bool, clip: RectPt) {
    let h = (width_pt * 0.35).max(5.0);
    let p0 = if is_horizontal { PointPt::new(pv, cx - h) } else { PointPt::new(cx - h, pv) };
    let p1 = if is_horizontal { PointPt::new(pv, cx + h) } else { PointPt::new(cx + h, pv) };
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(p0, p1),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.5)),
        clip: Some(clip),
    });
}

/// Orientation-parameterized floating-bar configuration shared across column, grouped, and
/// multivariate categorical summary renderers.
pub(crate) struct FloatingBarRenderCfg<'a> {
    pub(crate) cx: f64,
    pub(crate) slot_w_pt: f64,
    pub(crate) fill_color: Rgba8,
    pub(crate) border_color: Rgba8,
    pub(crate) fill_pattern: FillPattern,
    pub(crate) border_width_pt: f64,
    pub(crate) val_axis: &'a SegmentedAxis,
    pub(crate) is_horizontal: bool,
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

pub(crate) fn render_floating_bar_bounds(scene: &mut ChartScene, lo: f64, hi: f64, mid: Option<f64>, cfg: &FloatingBarRenderCfg<'_>) -> Option<f64> {
    let clip = scene.plot_rect_pt;
    let (_, py_lo, c_lo) = cfg.val_axis.map_clamped_to_nearest(lo);
    let (_, py_hi, c_hi) = cfg.val_axis.map_clamped_to_nearest(hi);
    if c_lo || c_hi {
        emit_clipped_domain_warning(&mut scene.warnings, cfg.val_axis, &[lo, hi]);
    }
    let rect = oriented_span_rect(cfg.cx, cfg.is_horizontal, 0.5 * cfg.slot_w_pt, py_lo, py_hi);
    let border = (cfg.border_width_pt > 0.0).then(|| StrokePaint::solid(cfg.border_color, cfg.border_width_pt));
    emit_patterned_rect(&mut scene.primitives, rect, cfg.fill_color, cfg.fill_pattern, border, Some(clip), HatchMetrics::PLOT);

    if let Some(m) = mid
        && let Some((_, pv_m)) = cfg.val_axis.map_value(m)
    {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(
                oriented_pt(cfg.cx, cfg.is_horizontal, -0.5 * cfg.slot_w_pt, pv_m),
                oriented_pt(cfg.cx, cfg.is_horizontal, 0.5 * cfg.slot_w_pt, pv_m),
            ),
            fill: None,
            stroke: Some(StrokePaint::solid(cfg.border_color, cfg.border_width_pt.max(1.2))),
            clip: Some(clip),
        });
    }
    Some(if cfg.is_horizontal { rect.right() } else { rect.y })
}
