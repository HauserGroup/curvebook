//! Default group-graph error-bar presentation helpers (`F4.1`, `SP2.2`).

use curvebook_doc::{ErrorBarSpec, GraphicalDataObject, SummaryMeasure};
use curvebook_palette::Rgba8;

use super::{CategorySlotItem, ExtractedKind, RawObs, raw_values};
use crate::scene::{ChartScene, ChartWarning, Path2D, PointPt, RectPt, ScenePrimitive, StrokePaint};
use crate::xy::{compute_central_tendency, compute_raw_error_bounds};

pub(super) type SummaryEb<'a> = (f64, f64, f64, Vec<RawObs>, Option<&'a ErrorBarSpec>);

/// Omit the default 95% CI error bar at `n <= 3` in the default group-graph view (`F4.1`, `SP2.2`),
/// without overriding user-chosen error bars or saved `LegacyV1` figures.
pub(super) fn effective_raw_error_bars(item: &CategorySlotItem, n: usize, legacy_v1: bool) -> Option<&ErrorBarSpec> {
    let eb = item.y_error_bars.as_ref()?;
    let omit = !legacy_v1
        && n <= 3
        && item.stack_group.is_none()
        && *eb == ErrorBarSpec::default()
        && matches!(item.gdo, GraphicalDataObject::BarWithReplicates { replicate_overlay: Some(_), .. } | GraphicalDataObject::AlignedDotPlot { .. });
    (!omit).then_some(eb)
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
