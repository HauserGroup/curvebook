//! Reading order, grid position, and printed badge of every panel on a layout page.

use curvebook_doc::{FigureStyleProfile, LayoutItem, LayoutSheet};

use super::layout_vocab::{LiveGraphMeta, compute_column_bands, compute_reading_order_and_rows};
use super::protrusions::{ResolvedGridAssignments, resolve_grid_assignments};
use crate::scene::RectPt;

/// Automatic panel-letter order and grid position of every live graph panel, in stored panel order.
pub(super) struct PanelOrder {
    pub reading_order: Vec<usize>,
    pub reading_rank_of: Vec<usize>,
    pub row_indices: Vec<usize>,
    pub col_indices: Vec<usize>,
    pub grid: Option<ResolvedGridAssignments>,
}

pub(super) fn collect_live_graph_metas(layout: &LayoutSheet) -> Vec<LiveGraphMeta<'_>> {
    layout
        .spec
        .items
        .iter()
        .enumerate()
        .filter_map(|(item_index, item)| match item {
            LayoutItem::LiveGraph { id, graph_sheet_id, bounds_pt, .. } => {
                Some(LiveGraphMeta { item_index, item_id: id.as_str(), graph_sheet_id, bounds: RectPt::from(*bounds_pt) })
            }
            _ => None,
        })
        .collect()
}

fn ranks_of(reading_order: &[usize]) -> Vec<usize> {
    let mut ranks = vec![0usize; reading_order.len()];
    for (rank, &stored_idx) in reading_order.iter().enumerate() {
        if let Some(slot) = ranks.get_mut(stored_idx) {
            *slot = rank;
        }
    }
    ranks
}

/// Resolve reading order from where panels are drawn: solved grid cells under an enabled protrusion
/// grid (`CB-2020`), otherwise the stored bounds (`F6.5`).
pub(super) fn resolve_panel_order(layout: &LayoutSheet, metas: &[LiveGraphMeta<'_>]) -> PanelOrder {
    let is_legacy = matches!(layout.spec.style_profile, FigureStyleProfile::LegacyV1);
    let bounds: Vec<RectPt> = metas.iter().map(|m| m.bounds).collect();
    let (mut reading_order, row_indices) = compute_reading_order_and_rows(&bounds, is_legacy);
    let col_indices = compute_column_bands(&bounds);
    let mut reading_rank_of = ranks_of(&reading_order);
    let grid = (!is_legacy && layout.spec.protrusion_grid.enabled && layout.spec.protrusion_grid.validate().is_ok())
        .then(|| resolve_grid_assignments(layout, metas, &row_indices, &col_indices, &reading_rank_of));
    if let Some(grid) = &grid {
        reading_order.sort_by_key(|&idx| (grid.panel_rows.get(idx).copied(), grid.panel_cols.get(idx).copied(), idx));
        reading_rank_of = ranks_of(&reading_order);
    }
    PanelOrder { reading_order, reading_rank_of, row_indices, col_indices, grid }
}

/// Panel badge printed on the compiled page for each entry of `layout.spec.items`, honouring manual
/// overrides; `None` for items without one (tables, callouts, and disabled badge styles).
///
/// Interfaces that name panels must use this rather than recomputing an order (`CB-2010`).
#[must_use]
pub fn layout_panel_badges(layout: &LayoutSheet) -> Vec<Option<String>> {
    let ranks = resolve_panel_order(layout, &collect_live_graph_metas(layout)).reading_rank_of;
    let mut panel_counter = 0usize;
    layout
        .spec
        .items
        .iter()
        .map(|item| match item {
            LayoutItem::LiveGraph { badge_override, .. } => {
                let rank = ranks.get(panel_counter).copied().unwrap_or(panel_counter);
                panel_counter += 1;
                badge_override.clone().or_else(|| layout.spec.panel_badges.badge_for(rank))
            }
            LayoutItem::EmbeddedImage { badge_override, .. } => badge_override.clone(),
            LayoutItem::LiveTable { .. } | LayoutItem::TextCallout { .. } => None,
        })
        .collect()
}
