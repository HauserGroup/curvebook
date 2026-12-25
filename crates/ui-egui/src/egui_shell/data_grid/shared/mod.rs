//! Shared geometry, scrolling, render contexts, formatting, and pointer/focus helpers for the
//! unified virtualized data grid across all 8 table archetypes.

mod drag_selection;
mod formatting;
mod geometry;

use curvebook_doc::{DataSheet, SheetCellRange, SheetId};
use curvebook_tools::GridCellCoord;
use egui::Pos2;

use crate::UiApp;

use super::super::{FrameInspectMeta, LayoutMetrics, PendingUiIntents, Tokens};
use super::ColumnGridEguiState;

pub(in crate::egui_shell) use formatting::{
    LinkedRegionIssue, effective_column_display_decimals, format_cell_into_with_decimals, is_linked_region_broken, linked_region_issue,
};
pub(in crate::egui_shell) use geometry::{ScrollCellTarget, scroll_cell_into_view};

pub(super) use drag_selection::{
    GridDragOutcome, is_grid_focus_active, is_multi_click_edit, paint_selection_perimeter_overlay, pending_commit_key,
    prepare_grid_drag_and_autoscroll, pressed_key_event_modifiers, push_select_x_if_needed, set_grid_focus_active,
};
pub(super) use formatting::{
    CellTextStyle, LinkedEdgePaint, ParsedInlineCell, build_data_cell_tooltip, format_calc_cell_auto_into, format_cell_into,
    initial_edit_text_for_cell, multi_text_style, paint_broken_link_glyph, paint_exclusion_corner_marker, paint_linked_perimeter_edges,
    parse_inline_cell_with_exclusion, record_meta_if_enabled, record_meta_with_unclipped_if_enabled, render_ellipsized_text,
    render_ellipsized_text_in_layout, table_display_decimals,
};
pub(super) use geometry::{
    MultiGridGeom, alt_row_fill, any_pointer_click_in, apply_pending_scroll_target, clamp_multi_scroll, compute_multi_geom,
    compute_multi_scrollbar_rects, compute_visible_range, forward_frozen_wheel, link_border_color32, paint_find_highlight,
    paint_scrollbar_corner_cap,
};

pub(super) const ROW_NUM_WIDTH_PT: f32 = 48.0;
pub(super) const ROW_TITLES_EXPANDED_WIDTH_PT: f32 = 112.0;
pub(super) const ROW_TITLES_COLLAPSED_WIDTH_PT: f32 = 34.0;
pub(super) const DEFAULT_DATA_COL_WIDTH_PT: f32 = 96.0;
pub(super) const LINK_STRIP_HEIGHT_PT: f32 = 26.0;
pub(super) const CELL_PAD_X_PT: f32 = 4.0;

pub(super) struct SelectionFastLookup<'a> {
    pub(super) active: Option<GridCellCoord>,
    rect_bounds: Option<(usize, usize, usize, usize)>,
    multi_ranges: Option<&'a [SheetCellRange]>,
    discontig_coords: Option<&'a [GridCellCoord]>,
    discontig_col_subcols: Option<&'a [(usize, usize)]>,
}

impl<'a> SelectionFastLookup<'a> {
    pub(super) fn new_with_preview(
        app: &'a UiApp,
        sheet_id: &SheetId,
        geom: &MultiGridGeom,
        preview_range: Option<(GridCellCoord, GridCellCoord)>,
    ) -> Self {
        if let Some((anchor, active)) = preview_range {
            let rect_bounds = if geom.row_count == 0 || geom.total_data_flat_cols == 0 {
                None
            } else {
                let r0 = anchor.row.min(active.row).min(geom.row_count - 1);
                let r1 = anchor.row.max(active.row).min(geom.row_count - 1);
                let (min_c, max_c) = if (anchor.col, anchor.subcol) <= (active.col, active.subcol) { (anchor, active) } else { (active, anchor) };
                let f0 = geom.coord_to_flat_all(false, min_c.col, min_c.subcol).saturating_sub(geom.x_subcols);
                let f1 = geom.coord_to_flat_all(false, max_c.col, max_c.subcol).saturating_sub(geom.x_subcols);
                if r0 <= r1 && f0.min(f1) < geom.total_data_flat_cols {
                    Some((r0, r1, f0.min(f1), f0.max(f1).min(geom.total_data_flat_cols - 1)))
                } else {
                    None
                }
            };
            return Self { active: Some(active), rect_bounds, multi_ranges: None, discontig_coords: None, discontig_col_subcols: None };
        }
        if !app.grid.selection_belongs_to(sheet_id) {
            return Self { active: None, rect_bounds: None, multi_ranges: None, discontig_coords: None, discontig_col_subcols: None };
        }
        let active = app.grid.active_cell_for_sheet(sheet_id);
        let ranges = app.grid.selected_ranges_for_sheet(sheet_id);
        if !ranges.is_empty() {
            return Self { active, rect_bounds: None, multi_ranges: Some(ranges), discontig_coords: None, discontig_col_subcols: None };
        }
        let coords = app.grid.selected_coords_for_sheet(sheet_id);
        if app.grid.has_discontiguous_selection_for_sheet(sheet_id) {
            let col_subcols = app.grid.selected_col_subcols_for_sheet(sheet_id);
            return Self {
                active,
                rect_bounds: None,
                multi_ranges: None,
                discontig_coords: Some(coords),
                discontig_col_subcols: (!col_subcols.is_empty()).then_some(col_subcols),
            };
        }
        let rect_bounds = if geom.row_count == 0 || geom.total_data_flat_cols == 0 {
            None
        } else if let Some((min_c, max_c)) = app.grid.selection_bounds_for_sheet(sheet_id) {
            let r0 = min_c.row;
            let r1 = max_c.row.min(geom.row_count.saturating_sub(1));
            let f0 = geom.coord_to_flat_all(false, min_c.col, min_c.subcol).saturating_sub(geom.x_subcols);
            let f1 = geom.coord_to_flat_all(false, max_c.col, max_c.subcol).saturating_sub(geom.x_subcols);
            if r0 <= r1 && f0 < geom.total_data_flat_cols { Some((r0, r1, f0.min(f1), f0.max(f1).min(geom.total_data_flat_cols - 1))) } else { None }
        } else if coords.len() == 1 {
            let c = coords[0];
            let f = geom.coord_to_flat_all(false, c.col, c.subcol).saturating_sub(geom.x_subcols);
            (c.row < geom.row_count && f < geom.total_data_flat_cols).then_some((c.row, c.row, f, f))
        } else {
            None
        };
        Self { active, rect_bounds, multi_ranges: None, discontig_coords: None, discontig_col_subcols: None }
    }

    pub(super) fn contains(&self, coord: GridCellCoord, flat_data_col: usize) -> bool {
        if let Some(ranges) = self.multi_ranges {
            return ranges.iter().any(|r| {
                coord.row >= r.start.row
                    && coord.row <= r.end.row
                    && coord.col >= r.start.col
                    && coord.col <= r.end.col
                    && coord.subcol >= r.start.subcol
                    && coord.subcol <= r.end.subcol
            });
        }
        if let Some(coords) = self.discontig_coords {
            return coords.binary_search(&coord).is_ok();
        }
        if let Some((r0, r1, f0, f1)) = self.rect_bounds {
            return (r0..=r1).contains(&coord.row) && (f0..=f1).contains(&flat_data_col);
        }
        false
    }

    pub(super) fn contains_flat_cell(&self, geom: &MultiGridGeom, row: usize, flat_data_col: usize) -> bool {
        if let Some((r0, r1, f0, f1)) = self.rect_bounds {
            return (r0..=r1).contains(&row) && (f0..=f1).contains(&flat_data_col);
        }
        geom.flat_data_to_coord(flat_data_col).is_some_and(|(col, subcol)| self.contains(GridCellCoord::new(row, col, subcol), flat_data_col))
    }

    pub(super) fn contiguous_rect(&self) -> Option<(usize, usize, usize, usize)> {
        self.rect_bounds
    }

    pub(super) fn has_discontiguous(&self) -> bool {
        self.discontig_coords.is_some() || self.multi_ranges.is_some()
    }

    pub(super) fn contains_row(&self, row: usize) -> bool {
        if let Some(ranges) = self.multi_ranges {
            return ranges.iter().any(|r| row >= r.start.row && row <= r.end.row);
        }
        if let Some((r0, r1, _, _)) = self.rect_bounds {
            return (r0..=r1).contains(&row);
        }
        if let Some(coords) = self.discontig_coords {
            return coords.binary_search_by_key(&row, |c| c.row).is_ok();
        }
        false
    }

    pub(super) fn contains_full_flat_col(&self, geom: &MultiGridGeom, flat_data_col: usize) -> bool {
        self.rect_bounds
            .is_some_and(|(r0, r1, f0, f1)| geom.row_count > 0 && r0 == 0 && r1 + 1 >= geom.row_count && (f0..=f1).contains(&flat_data_col))
    }

    pub(super) fn contains_flat_col(&self, geom: &MultiGridGeom, flat_data_col: usize) -> bool {
        if let Some(ranges) = self.multi_ranges {
            return geom.flat_data_to_coord(flat_data_col).is_some_and(|(col, subcol)| {
                ranges.iter().any(|r| col >= r.start.col && col <= r.end.col && subcol >= r.start.subcol && subcol <= r.end.subcol)
            });
        }
        if let Some((_, _, f0, f1)) = self.rect_bounds {
            return (f0..=f1).contains(&flat_data_col);
        }
        geom.flat_data_to_coord(flat_data_col).is_some_and(|(col, subcol)| {
            if let Some(col_subcols) = self.discontig_col_subcols {
                col_subcols.binary_search(&(col, subcol)).is_ok()
            } else {
                self.discontig_coords.is_some_and(|s| s.iter().any(|c| c.col == col && c.subcol == subcol))
            }
        })
    }

    pub(super) fn contains_col(&self, geom: &MultiGridGeom, col: usize) -> bool {
        if let Some(ranges) = self.multi_ranges {
            return ranges.iter().any(|r| col >= r.start.col && col <= r.end.col);
        }
        let (start_all, span_subs) = geom.col_span_flat(col);
        let col_f0 = start_all.saturating_sub(geom.x_subcols);
        let col_f1 = col_f0 + span_subs.saturating_sub(1);
        if let Some((_, _, f0, f1)) = self.rect_bounds {
            return f0 <= col_f1 && col_f0 <= f1;
        }
        if let Some(col_subcols) = self.discontig_col_subcols {
            return col_subcols.binary_search_by_key(&col, |&(c, _)| c).is_ok();
        }
        if let Some(coords) = self.discontig_coords {
            return coords.iter().any(|c| c.col == col);
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AuxInlineTarget {
    XCell { row: usize, subcol: usize },
    XTitle { subcol: usize },
    SubcolumnTitle { col: usize, subcol: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::egui_shell) struct ContextCellTarget {
    pub(super) is_x: bool,
    pub(super) row: usize,
    pub(super) col: usize,
    pub(super) subcol: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::egui_shell) enum ColHeaderSortTarget {
    X { subcol: Option<usize> },
    RowTitle,
    Column { col: usize, subcol: Option<usize> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::egui_shell) enum GridContextMenuKind {
    RowCell { row: usize, cell: Option<ContextCellTarget> },
    ColumnHeader { target: ColHeaderSortTarget, header_label: String },
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::egui_shell) struct ContextMenuState {
    pub(super) pos: Pos2,
    pub(super) kind: GridContextMenuKind,
}

pub(super) fn open_col_header_context_menu(fstate: &mut MultiGridFrameState<'_>, pos: Pos2, target: ColHeaderSortTarget, header_label: String) {
    fstate.aux.active_role_menu_col = None;
    fstate.state.context_menu = Some(ContextMenuState { pos, kind: GridContextMenuKind::ColumnHeader { target, header_label } });
}

#[derive(Debug, Clone, Default)]
pub(super) struct MultiGridAuxState {
    pub(super) sheet_id: Option<SheetId>,
    pub(super) reset_epoch: u64,
    pub(super) aux_edit: Option<(AuxInlineTarget, String, bool)>,
    pub(super) selected_x_cell: Option<(usize, usize)>,
    pub(super) selected_x_anchor: Option<(usize, usize)>,
    pub(super) last_app_x_cell: Option<(usize, usize)>,
    pub(super) last_app_y_selection: Option<(Option<GridCellCoord>, Option<GridCellCoord>, usize)>,
    pub(super) active_role_menu_col: Option<usize>,
    pub(super) suppress_loss_commit_once: bool,
}

impl MultiGridAuxState {
    pub(super) fn set_single_x(&mut self, cell: (usize, usize)) {
        self.selected_x_cell = Some(cell);
        self.selected_x_anchor = Some(cell);
    }

    pub(super) fn extend_x_selection(&mut self, cell: (usize, usize)) {
        if self.selected_x_anchor.is_none() {
            self.selected_x_anchor = self.selected_x_cell.or(Some(cell));
        }
        self.selected_x_cell = Some(cell);
    }

    pub(super) fn clear_x_selection(&mut self) {
        self.selected_x_cell = None;
        self.selected_x_anchor = None;
    }

    pub(super) fn selected_x_bounds(&self) -> Option<(usize, usize, usize, usize)> {
        let cur = self.selected_x_cell?;
        let anchor = self.selected_x_anchor.unwrap_or(cur);
        Some((anchor.0.min(cur.0), anchor.0.max(cur.0), anchor.1.min(cur.1), anchor.1.max(cur.1)))
    }

    pub(super) fn x_contains(&self, row: usize, subcol: usize) -> bool {
        self.selected_x_bounds().is_some_and(|(r0, r1, s0, s1)| (r0..=r1).contains(&row) && (s0..=s1).contains(&subcol))
    }

    pub(super) fn x_contains_subcol(&self, subcol: usize) -> bool {
        self.selected_x_bounds().is_some_and(|(_, _, s0, s1)| (s0..=s1).contains(&subcol))
    }

    pub(super) fn x_full_subcol_selected(&self, geom: &MultiGridGeom, subcol: usize) -> bool {
        geom.row_count > 0
            && self.selected_x_bounds().is_some_and(|(r0, r1, s0, s1)| r0 == 0 && r1 + 1 >= geom.row_count && (s0..=s1).contains(&subcol))
    }
}

/// AccessKit container IDs and coordinate offsets for the active data grid (`I9.5`).
#[derive(Debug, Clone, Copy)]
pub(super) struct GridA11yAnchors {
    pub(super) grid_id: egui::Id,
    pub(super) header_row0_id: egui::Id,
    pub(super) header_row1_id: Option<egui::Id>,
    pub(super) header_row_count: usize,
    pub(super) data_col_offset: usize,
}

/// Immutable per-frame context shared across unified grid helpers (`R15-GUI-08`).
pub(super) struct MultiGridCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) ds: &'a DataSheet,
    pub(super) geom: &'a MultiGridGeom,
    pub(super) tokens: &'a Tokens,
    pub(super) metrics: LayoutMetrics,
    pub(super) blocked: bool,
    pub(super) modal_blocked: bool,
    pub(super) pane_focused: bool,
    pub(super) pane_salt: &'static str,
    pub(super) locale: &'a str,
    pub(super) a11y: GridA11yAnchors,
}

/// Mutable per-frame state & output handles threaded through unified grid helpers (`R15-GUI-08`).
pub(super) struct MultiGridFrameState<'a> {
    pub(super) state: &'a mut ColumnGridEguiState,
    pub(super) aux: &'a mut MultiGridAuxState,
    pub(super) meta: &'a mut FrameInspectMeta,
    pub(super) intents: &'a mut PendingUiIntents,
}
