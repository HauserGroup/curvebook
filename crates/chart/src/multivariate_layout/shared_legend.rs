//! Page-level shared & merged layout legend placement and rendering (`F2.8`, `F6.4`).

use curvebook_doc::{LayoutSheet, ProjectDocument, SharedLegendPosition};
use curvebook_text::ExportTypography;

use super::layout_sheet::{CompiledGraphEntry, PlacedPanel, check_layout_primitive_budget};
use crate::ResolvedFigureStyle;
use crate::markers::MarkerSizingMode;
use crate::scales::LegendEntry;
use crate::scales::legend_merge::{PreparedSharedLegend, prepare_shared_legend, render_shared_legend_in_rect};
use crate::scene::{ChartError, ChartScene, ChartWarning, RectPt};

/// Collect raw [`LegendEntry`] rows from compiled panels in reading order (`F6.5`).
pub(super) fn collect_panel_legend_entries(
    panels: &[PlacedPanel],
    compiled_graphs: &[CompiledGraphEntry],
    reading_order: &[usize],
) -> Vec<LegendEntry> {
    let mut panel_by_idx: Vec<Option<&PlacedPanel>> = vec![None; panels.len()];
    for p in panels {
        if let Some(slot) = panel_by_idx.get_mut(p.panel_idx) {
            *slot = Some(p);
        }
    }
    let mut raw = Vec::new();
    for &p_idx in reading_order {
        let Some(panel) = panel_by_idx.get(p_idx).copied().flatten() else { continue };
        let Some(sub) = panel.cache_idx.and_then(|idx| compiled_graphs.get(idx)).and_then(|e| e.scene.as_ref()) else {
            continue;
        };
        raw.extend(sub.legend_entries.iter().cloned());
    }
    raw
}

pub(super) fn prepare_layout_shared_legend(
    layout: &LayoutSheet,
    doc: &ProjectDocument,
    panels: &[PlacedPanel],
    compiled_graphs: &[CompiledGraphEntry],
    reading_order: &[usize],
    max_width_hint_pt: Option<f64>,
    typography: &ExportTypography,
) -> Option<(PreparedSharedLegend, ResolvedFigureStyle)> {
    let spec = &layout.spec.shared_legend;
    if !spec.enabled {
        return None;
    }
    let raw = collect_panel_legend_entries(panels, compiled_graphs, reading_order);
    let style = crate::resolve_layout_figure_style(doc);
    let prepared = prepare_shared_legend(spec, &raw, doc, &style, max_width_hint_pt, typography)?;
    Some((prepared, style))
}

/// Compute the placement rectangle for a non-protrusion-grid shared legend on the layout page.
pub(super) fn compute_freeform_shared_legend_rect(
    spec: &curvebook_doc::SharedLegendSpec,
    prepared: &PreparedSharedLegend,
    panels: &[PlacedPanel],
    page_w: f64,
    page_h: f64,
) -> RectPt {
    let w = prepared.box_w_pt.min((page_w - 8.0).max(16.0));
    let h = prepared.box_h_pt.min((page_h - 8.0).max(16.0));
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_r = f64::NEG_INFINITY;
    let mut max_b = f64::NEG_INFINITY;
    for p in panels {
        min_x = min_x.min(p.bounds.x);
        min_y = min_y.min(p.bounds.y);
        max_r = max_r.max(p.bounds.right());
        max_b = max_b.max(p.bounds.bottom());
    }
    if !min_x.is_finite() {
        min_x = 12.0;
        min_y = 12.0;
        max_r = page_w - 12.0;
        max_b = page_h - 12.0;
    }

    let (raw_x, raw_y) = match spec.position {
        SharedLegendPosition::Explicit => spec.explicit_position_pt.unwrap_or((page_w - w - 8.0, min_y)),
        SharedLegendPosition::Right => ((max_r + 8.0).min((page_w - w - 6.0).max(4.0)), min_y),
        SharedLegendPosition::Left => ((min_x - w - 8.0).max(4.0), min_y),
        SharedLegendPosition::Bottom => (0.5 * (page_w - w), (max_b + 8.0).min((page_h - h - 6.0).max(4.0))),
        SharedLegendPosition::Top => (0.5 * (page_w - w), (min_y - h - 8.0).max(4.0)),
    };
    let x = crate::clamp_f64_safe(raw_x, 4.0, (page_w - w - 4.0).max(4.0));
    let y = crate::clamp_f64_safe(raw_y, 4.0, (page_h - h - 4.0).max(4.0));
    RectPt::new(x, y, w, h)
}

/// Warn when a freeform shared legend lands on a panel.
///
/// Freeform layouts keep every item where the user put it, so a legend that cannot fit beside the
/// panels (for example when they fill the page width) is clamped onto them. Report that instead of
/// silently covering data; the protrusion grid reserves the legend's space automatically.
pub(super) fn warn_if_shared_legend_overlaps_panels(scene: &mut ChartScene, rect: RectPt, panels: &[PlacedPanel]) {
    const MIN_OVERLAP_PT: f64 = 0.5;
    let overlapped: Vec<String> = panels
        .iter()
        .filter(|p| {
            let b = p.bounds;
            let ow = rect.right().min(b.right()) - rect.x.max(b.x);
            let oh = rect.bottom().min(b.bottom()) - rect.y.max(b.y);
            ow > MIN_OVERLAP_PT && oh > MIN_OVERLAP_PT
        })
        .map(|p| (p.panel_idx + 1).to_string())
        .collect();
    if overlapped.is_empty() {
        return;
    }
    scene.warnings.push(ChartWarning::new(
        "shared_legend_overlaps_panel",
        format!(
            "shared legend ({:.1},{:.1} {:.1}x{:.1} pt) overlaps panel(s) {}; leave room beside the panels or enable the protrusion grid",
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            overlapped.join(", ")
        ),
    ));
}

pub(super) fn emit_shared_legend_primitives(
    scene: &mut ChartScene,
    layout: &LayoutSheet,
    prepared: &PreparedSharedLegend,
    style: &ResolvedFigureStyle,
    rect: RectPt,
    extra_table_work: usize,
) -> Result<(), ChartError> {
    let needed = prepared.entries.len().saturating_mul(6).saturating_add(4);
    check_layout_primitive_budget(scene.primitives.len().saturating_add(extra_table_work), needed, "layout shared legend")?;
    let marker_sizing = MarkerSizingMode::from_profile(style.profile);
    render_shared_legend_in_rect(scene, prepared, &layout.spec.shared_legend, rect, style, marker_sizing);
    Ok(())
}
