//! Virtualized grid layout geometry, scrolling, scrollbar rects, and visual helpers.

use std::ops::Range;

use curvebook_doc::{DataSheet, LinkBorderColor, TableArchetype};
use curvebook_math::SafeClamp;
use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use crate::UiApp;

use crate::grid_view::data_set_subcolumn_count;

use super::super::super::{LayoutMetrics, Tokens};
use super::super::{ColumnGridEguiState, DataGridScrollTarget};
use super::{
    DEFAULT_DATA_COL_WIDTH_PT, LINK_STRIP_HEIGHT_PT, NESTED_ROW_TITLES_EXPANDED_WIDTH_PT, NESTED_SUMMARY_STRIP_HEIGHT_PT, ROW_NUM_WIDTH_PT,
    ROW_TITLES_COLLAPSED_WIDTH_PT, ROW_TITLES_EXPANDED_WIDTH_PT,
};

#[derive(Debug, Clone)]
pub(in crate::egui_shell::data_grid) struct MultiGridGeom {
    pub(in crate::egui_shell::data_grid) available_rect: Rect,
    pub(in crate::egui_shell::data_grid) grid_outer_rect: Rect,
    pub(in crate::egui_shell::data_grid) link_strip_rect: Option<Rect>,
    pub(in crate::egui_shell::data_grid) nested_summary_rect: Option<Rect>,
    pub(in crate::egui_shell::data_grid) h_tier1: f32,
    pub(in crate::egui_shell::data_grid) h_tier2: f32,
    pub(in crate::egui_shell::data_grid) row_h: f32,
    pub(in crate::egui_shell::data_grid) row_num_w: f32,
    pub(in crate::egui_shell::data_grid) row_title_w: f32,
    pub(in crate::egui_shell::data_grid) subcol_w: f32,
    pub(in crate::egui_shell::data_grid) need_h: bool,
    pub(in crate::egui_shell::data_grid) need_v: bool,
    pub(in crate::egui_shell::data_grid) h_reserve: f32,
    pub(in crate::egui_shell::data_grid) v_reserve: f32,
    pub(in crate::egui_shell::data_grid) row_count: usize,
    pub(in crate::egui_shell::data_grid) col_count: usize,
    pub(in crate::egui_shell::data_grid) x_subcols: usize,
    pub(in crate::egui_shell::data_grid) uniform_data_subcols: Option<usize>,
    pub(in crate::egui_shell::data_grid) col_flat_offsets: Vec<usize>,
    pub(in crate::egui_shell::data_grid) total_data_flat_cols: usize,
    pub(in crate::egui_shell::data_grid) total_flat_cols: usize,
    pub(in crate::egui_shell::data_grid) row_titles_collapsed: bool,
    pub(in crate::egui_shell::data_grid) corner_rect: Rect,
    pub(in crate::egui_shell::data_grid) col_header_rect: Rect,
    pub(in crate::egui_shell::data_grid) row_gutter_rect: Rect,
    pub(in crate::egui_shell::data_grid) body_rect: Rect,
    pub(in crate::egui_shell::data_grid) body_inner_clip: Rect,
    pub(in crate::egui_shell::data_grid) content_w: f32,
    pub(in crate::egui_shell::data_grid) content_h: f32,
    pub(in crate::egui_shell::data_grid) font_num_pt: f32,
    pub(in crate::egui_shell::data_grid) font_small_pt: f32,
}

impl MultiGridGeom {
    pub(in crate::egui_shell::data_grid) fn flat_data_to_coord(&self, flat_data_col: usize) -> Option<(usize, usize)> {
        if flat_data_col >= self.total_data_flat_cols || self.col_count == 0 {
            return None;
        }
        if let Some(subs) = self.uniform_data_subcols {
            let s = subs.max(1);
            return Some((flat_data_col / s, flat_data_col % s));
        }
        let col = match self.col_flat_offsets.binary_search(&flat_data_col) {
            Ok(idx) => idx,
            Err(ins) => ins.saturating_sub(1),
        };
        let start = self.col_flat_offsets.get(col).copied().unwrap_or(0);
        Some((col, flat_data_col.saturating_sub(start)))
    }

    pub(in crate::egui_shell::data_grid) fn coord_to_flat_all(&self, is_x: bool, col: usize, subcol: usize) -> usize {
        if is_x {
            return subcol.min(self.x_subcols.saturating_sub(1));
        }
        let data_flat = if let Some(subs) = self.uniform_data_subcols {
            let s = subs.max(1);
            col.saturating_mul(s).saturating_add(subcol.min(s - 1))
        } else {
            let start = self.col_flat_offsets.get(col).copied().unwrap_or(0);
            let next = self.col_flat_offsets.get(col + 1).copied().unwrap_or(self.total_data_flat_cols);
            let span = next.saturating_sub(start).max(1);
            start.saturating_add(subcol.min(span - 1))
        };
        self.x_subcols.saturating_add(data_flat)
    }

    pub(in crate::egui_shell::data_grid) fn col_span_flat(&self, col: usize) -> (usize, usize) {
        if let Some(subs) = self.uniform_data_subcols {
            let s = subs.max(1);
            (self.x_subcols + col * s, s)
        } else {
            let start = self.col_flat_offsets.get(col).copied().unwrap_or(0);
            let next = self.col_flat_offsets.get(col + 1).copied().unwrap_or(self.total_data_flat_cols);
            (self.x_subcols + start, next.saturating_sub(start).max(1))
        }
    }
}

pub(in crate::egui_shell::data_grid) fn has_subcolumn_tier2(arch: &TableArchetype) -> bool {
    match arch {
        TableArchetype::Xy(xy) => xy.x_mode.subcolumn_count() > 1 || xy.y_subcolumn_mode.subcolumn_count() > 1,
        TableArchetype::Column(col) => col.subcolumn_mode.subcolumn_count() > 1,
        TableArchetype::Grouped(grp) => grp.subcolumn_mode.subcolumn_count() > 1,
        TableArchetype::Nested(_) | TableArchetype::MultipleVariables(_) => true,
        TableArchetype::Contingency(_) | TableArchetype::Survival(_) | TableArchetype::PartsOfWhole(_) => false,
    }
}

pub(in crate::egui_shell::data_grid) fn compute_multi_geom(
    app: &UiApp,
    ds: &DataSheet,
    state: &ColumnGridEguiState,
    metrics: LayoutMetrics,
    scroll_allocated_w: f32,
    available: Rect,
) -> MultiGridGeom {
    let link_h = if !ds.linked_regions.is_empty() && available.height() > 110.0 { LINK_STRIP_HEIGHT_PT } else { 0.0 };
    let link_strip_rect = (link_h > 0.0).then(|| Rect::from_min_max(available.min, pos2(available.max.x, available.min.y + link_h)));
    let grid_outer_rect = Rect::from_min_max(pos2(available.min.x, available.min.y + link_h), available.max);

    let is_nested = matches!(ds.archetype, TableArchetype::Nested(_));
    let nested_summary_h = if is_nested && grid_outer_rect.height() > 110.0 { NESTED_SUMMARY_STRIP_HEIGHT_PT } else { 0.0 };
    let nested_summary_rect = (nested_summary_h > 0.0)
        .then(|| Rect::from_min_max(grid_outer_rect.min, pos2(grid_outer_rect.max.x, grid_outer_rect.min.y + nested_summary_h)));
    let headers_top = grid_outer_rect.min.y + nested_summary_h;

    let row_titles_collapsed = app.grid.row_titles_collapsed_override.unwrap_or(state.row_titles_collapsed);
    let [h_tier1, full_tier2] = metrics.grid_header_tier_heights;
    let h_tier2 = if has_subcolumn_tier2(&ds.archetype) { full_tier2 } else { 0.0 };
    let header_h = h_tier1 + h_tier2;
    let row_h = metrics.grid_row_h.max(24.0);
    let row_num_w = ROW_NUM_WIDTH_PT.min((grid_outer_rect.width() * 0.25).floor()).max(24.0);
    let desired_rt_w = if row_titles_collapsed {
        ROW_TITLES_COLLAPSED_WIDTH_PT
    } else if is_nested {
        NESTED_ROW_TITLES_EXPANDED_WIDTH_PT
    } else {
        ROW_TITLES_EXPANDED_WIDTH_PT
    };
    let max_rt_w = (grid_outer_rect.width() - row_num_w - 32.0).max(24.0);
    let row_title_w = desired_rt_w.min(max_rt_w);
    let gutter_w = row_num_w + row_title_w;
    let subcol_w = DEFAULT_DATA_COL_WIDTH_PT;

    let row_count = ds.archetype.row_count();
    let col_count = ds.archetype.column_count();
    let x_subcols = archetype_x_subcol_count(&ds.archetype);

    let (uniform_data_subcols, col_flat_offsets, total_data_flat_cols) = match &ds.archetype {
        TableArchetype::Nested(_) => {
            let mut offsets = Vec::with_capacity(col_count + 1);
            let mut acc = 0usize;
            for c in 0..col_count {
                offsets.push(acc);
                acc = acc.saturating_add(data_set_subcolumn_count(&ds.archetype, c).max(1));
            }
            offsets.push(acc);
            (None, offsets, acc)
        }
        _ => {
            let subs = if col_count > 0 { data_set_subcolumn_count(&ds.archetype, 0).max(1) } else { 1 };
            (Some(subs), Vec::new(), col_count.saturating_mul(subs))
        }
    };
    let total_flat_cols = x_subcols.saturating_add(total_data_flat_cols);

    #[allow(clippy::cast_precision_loss)]
    let content_w = (total_flat_cols as f32) * subcol_w;
    #[allow(clippy::cast_precision_loss)]
    let content_h = (row_count as f32) * row_h;

    let avail_cols0 = (grid_outer_rect.width() - gutter_w).max(0.0);
    let avail_body0 = (grid_outer_rect.height() - nested_summary_h - header_h).max(0.0);
    let mut need_v = content_h > avail_body0 + 0.5;
    let mut need_h = content_w > avail_cols0 + 0.5;
    for _ in 0..2 {
        let vr = if need_v { scroll_allocated_w } else { 0.0 };
        let hr = if need_h { scroll_allocated_w } else { 0.0 };
        need_v = content_h > (avail_body0 - hr).max(0.0) + 0.5;
        need_h = content_w > (avail_cols0 - vr).max(0.0) + 0.5;
    }
    let v_reserve = if need_v { scroll_allocated_w } else { 0.0 };
    let h_reserve = if need_h { scroll_allocated_w } else { 0.0 };

    let body_x0 = (grid_outer_rect.min.x + gutter_w).min(grid_outer_rect.max.x);
    let body_y0 = (headers_top + header_h).min(grid_outer_rect.max.y);
    let corner_rect = Rect::from_min_max(pos2(grid_outer_rect.min.x, headers_top), pos2(body_x0, body_y0));
    let col_header_rect = Rect::from_min_max(pos2(body_x0, headers_top), pos2((grid_outer_rect.max.x - v_reserve).max(body_x0), body_y0));
    let row_gutter_rect = Rect::from_min_max(pos2(grid_outer_rect.min.x, body_y0), pos2(body_x0, (grid_outer_rect.max.y - h_reserve).max(body_y0)));
    let body_rect = Rect::from_min_max(pos2(body_x0, body_y0), grid_outer_rect.max);
    let body_inner_clip = Rect::from_min_max(
        body_rect.min,
        pos2((body_rect.max.x - v_reserve).max(body_rect.min.x), (body_rect.max.y - h_reserve).max(body_rect.min.y)),
    );

    MultiGridGeom {
        available_rect: available,
        grid_outer_rect,
        link_strip_rect,
        nested_summary_rect,
        h_tier1,
        h_tier2,
        row_h,
        row_num_w,
        row_title_w,
        subcol_w,
        need_h,
        need_v,
        h_reserve,
        v_reserve,
        row_count,
        col_count,
        x_subcols,
        uniform_data_subcols,
        col_flat_offsets,
        total_data_flat_cols,
        total_flat_cols,
        row_titles_collapsed,
        corner_rect,
        col_header_rect,
        row_gutter_rect,
        body_rect,
        body_inner_clip,
        content_w,
        content_h,
        font_num_pt: metrics.font_grid_numeral_pt,
        font_small_pt: metrics.font_ui_small_pt,
    }
}

pub(in crate::egui_shell::data_grid) fn clamp_multi_scroll(state: &mut ColumnGridEguiState, geom: &MultiGridGeom) {
    let max_x = (geom.content_w - geom.body_inner_clip.width()).max(0.0);
    let max_y = (geom.content_h - geom.body_inner_clip.height()).max(0.0);
    state.scroll_offset_pt.x = if state.scroll_offset_pt.x.is_finite() { state.scroll_offset_pt.x.clamp_or_lo(0.0, max_x) } else { 0.0 };
    state.scroll_offset_pt.y = if state.scroll_offset_pt.y.is_finite() { state.scroll_offset_pt.y.clamp_or_lo(0.0, max_y) } else { 0.0 };
}

#[derive(Debug, Clone, Copy)]
pub(in crate::egui_shell) struct ScrollCellTarget {
    pub is_x: bool,
    pub row: usize,
    pub col: usize,
    pub subcol: usize,
}

pub(in crate::egui_shell) fn scroll_cell_into_view(
    app: &UiApp,
    ds: &DataSheet,
    state: &mut ColumnGridEguiState,
    metrics: LayoutMetrics,
    viewport_size_pt: (f32, f32),
    target: ScrollCellTarget,
) -> bool {
    let ScrollCellTarget { is_x, row, col, subcol } = target;
    let (viewport_w_pt, viewport_h_pt) = viewport_size_pt;
    if row >= ds.archetype.row_count() {
        return false;
    }
    if is_x {
        if subcol >= archetype_x_subcol_count(&ds.archetype) {
            return false;
        }
    } else if col >= ds.archetype.column_count() || subcol >= data_set_subcolumn_count(&ds.archetype, col) {
        return false;
    }
    let est_w = (viewport_w_pt - 500.0).max(240.0);
    let est_h = (viewport_h_pt - 140.0).max(200.0);
    let avail = if state.last_available_rect.is_positive() { state.last_available_rect } else { Rect::from_min_size(Pos2::ZERO, vec2(est_w, est_h)) };
    let geom = compute_multi_geom(app, ds, state, metrics, metrics.scrollbar_gutter_pt(), avail);
    let flat_all = geom.coord_to_flat_all(is_x, col, subcol);
    #[allow(clippy::cast_precision_loss)]
    let target_x = (flat_all as f32) * geom.subcol_w - geom.body_inner_clip.width() * 0.4;
    #[allow(clippy::cast_precision_loss)]
    let target_y = (row as f32) * geom.row_h - geom.body_inner_clip.height() * 0.4;
    state.scroll_offset_pt.x = target_x.max(0.0);
    state.scroll_offset_pt.y = target_y.max(0.0);
    clamp_multi_scroll(state, &geom);
    true
}

pub(in crate::egui_shell::data_grid) fn apply_pending_scroll_target(state: &mut ColumnGridEguiState, geom: &MultiGridGeom) {
    let Some(target) = state.pending_scroll_target.take() else {
        return;
    };
    let vis_w = geom.body_inner_clip.width().max(geom.subcol_w);
    let vis_h = geom.body_inner_clip.height().max(geom.row_h);
    match target {
        DataGridScrollTarget::Cell(coord) => {
            if coord.col == crate::egui_shell::sheet_find_bar::X_OR_TIME_COL_SENTINEL {
                state.scroll_offset_pt.x = 0.0;
            } else {
                let flat = geom.coord_to_flat_all(false, coord.col, coord.subcol);
                #[allow(clippy::cast_precision_loss)]
                let x0 = (flat as f32) * geom.subcol_w;
                let x1 = x0 + geom.subcol_w;
                if x0 < state.scroll_offset_pt.x || x1 > state.scroll_offset_pt.x + vis_w {
                    state.scroll_offset_pt.x = (x0 - vis_w * 0.35).max(0.0);
                }
            }
            #[allow(clippy::cast_precision_loss)]
            let y0 = (coord.row as f32) * geom.row_h;
            let y1 = y0 + geom.row_h;
            if y0 < state.scroll_offset_pt.y || y1 > state.scroll_offset_pt.y + vis_h {
                state.scroll_offset_pt.y = (y0 - vis_h * 0.35).max(0.0);
            }
        }
        DataGridScrollTarget::ColumnTitle { col } => {
            if col == crate::egui_shell::sheet_find_bar::X_OR_TIME_COL_SENTINEL {
                state.scroll_offset_pt.x = 0.0;
            } else {
                let (flat_start, _) = geom.col_span_flat(col);
                #[allow(clippy::cast_precision_loss)]
                let x0 = (flat_start as f32) * geom.subcol_w;
                let x1 = x0 + geom.subcol_w;
                if x0 < state.scroll_offset_pt.x || x1 > state.scroll_offset_pt.x + vis_w {
                    state.scroll_offset_pt.x = (x0 - vis_w * 0.35).max(0.0);
                }
            }
        }
        DataGridScrollTarget::RowTitle { row } => {
            #[allow(clippy::cast_precision_loss)]
            let y0 = (row as f32) * geom.row_h;
            let y1 = y0 + geom.row_h;
            if y0 < state.scroll_offset_pt.y || y1 > state.scroll_offset_pt.y + vis_h {
                state.scroll_offset_pt.y = (y0 - vis_h * 0.35).max(0.0);
            }
        }
    }
}

pub(in crate::egui_shell::data_grid) fn paint_find_highlight(ui: &Ui, rect: Rect, tokens: &Tokens, is_active: bool) {
    let tint = tokens.warning.linear_multiply(if is_active { 0.38 } else { 0.22 });
    ui.painter().rect_filled(rect, CornerRadius::ZERO, tint);
    if is_active {
        ui.painter().rect_stroke(rect, CornerRadius::ZERO, Stroke::new(2.0, tokens.accent), StrokeKind::Inside);
    }
}

pub(in crate::egui_shell::data_grid) fn forward_frozen_wheel(ui: &mut Ui, geom: &MultiGridGeom, state: &mut ColumnGridEguiState) {
    let Some(pointer) = ui.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.latest_pos())) else {
        return;
    };
    // I4.8 / ID13: never intercept wheel scroll when a FloatingNote overlay or popover sits above the grid.
    if ui.ctx().layer_id_at(pointer).is_some_and(|top| top != ui.layer_id()) {
        return;
    }
    let delta = ui.input(|i| i.smooth_scroll_delta);
    if delta == Vec2::ZERO {
        return;
    }
    let mut consumed = false;
    if geom.row_gutter_rect.contains(pointer) && geom.need_v && delta.y.abs() > 0.0 {
        state.scroll_offset_pt.y -= delta.y;
        consumed = true;
    } else if geom.col_header_rect.contains(pointer) && geom.need_h && delta.x.abs() > 0.0 {
        state.scroll_offset_pt.x -= delta.x;
        consumed = true;
    }
    if consumed {
        clamp_multi_scroll(state, geom);
        ui.input_mut(|i| {
            i.smooth_scroll_delta = Vec2::ZERO;
        });
    }
}

pub(in crate::egui_shell::data_grid) fn compute_multi_scrollbar_rects(
    ui: &Ui,
    geom: &MultiGridGeom,
    inner_rect: Rect,
) -> (Option<Rect>, Option<Rect>) {
    let scroll = ui.spacing().scroll;
    let bar_w = scroll.bar_width;
    let inner_m = scroll.bar_inner_margin;
    let v_rect = geom.need_v.then(|| {
        Rect::from_min_max(
            pos2(inner_rect.right() + inner_m, inner_rect.top()),
            pos2((inner_rect.right() + inner_m + bar_w).min(geom.grid_outer_rect.right()), inner_rect.bottom()),
        )
    });
    let h_rect = geom.need_h.then(|| {
        Rect::from_min_max(
            pos2(inner_rect.left(), inner_rect.bottom() + inner_m),
            pos2(inner_rect.right(), (inner_rect.bottom() + inner_m + bar_w).min(geom.grid_outer_rect.bottom())),
        )
    });
    (v_rect.filter(Rect::is_positive), h_rect.filter(Rect::is_positive))
}

pub(in crate::egui_shell::data_grid) fn paint_scrollbar_corner_cap(ui: &Ui, geom: &MultiGridGeom, tokens: &Tokens) {
    if geom.need_v && geom.need_h {
        let cap = Rect::from_min_max(
            pos2(geom.grid_outer_rect.right() - geom.v_reserve, geom.grid_outer_rect.bottom() - geom.h_reserve),
            geom.grid_outer_rect.max,
        );
        if cap.is_positive() {
            ui.painter().rect_filled(cap, CornerRadius::ZERO, tokens.header_bg);
            ui.painter().rect_stroke(cap, CornerRadius::ZERO, Stroke::new(1.0, tokens.divider), StrokeKind::Inside);
        }
    }
}

pub(in crate::egui_shell::data_grid) fn archetype_x_subcol_count(arch: &TableArchetype) -> usize {
    match arch {
        TableArchetype::Xy(xy) => xy.x_mode.subcolumn_count().max(1),
        TableArchetype::Survival(_) => 1,
        _ => 0,
    }
}

pub(in crate::egui_shell::data_grid) fn any_pointer_click_in(ui: &Ui, rect: Rect) -> bool {
    let layer = ui.layer_id();
    let released_positions: Vec<Pos2> = ui.input(|i| {
        i.events
            .iter()
            .filter_map(|ev| match ev {
                egui::Event::PointerButton { pos, pressed: false, .. } if rect.contains(*pos) => Some(*pos),
                _ => None,
            })
            .collect()
    });
    released_positions.into_iter().any(|pos| ui.ctx().layer_id_at(pos).is_none_or(|top| top == layer))
}

pub(in crate::egui_shell::data_grid) fn alt_row_fill(surface: Color32, panel: Color32) -> Color32 {
    let mixed = curvebook_palette::lerp_oklab(super::super::super::color32_to_rgba8(surface), super::super::super::color32_to_rgba8(panel), 0.25);
    super::super::super::rgba8_to_color32(mixed)
}

pub(in crate::egui_shell::data_grid) const fn link_border_color32(color: Option<LinkBorderColor>, tokens: &Tokens) -> Color32 {
    match color {
        Some(LinkBorderColor::Blue) | None => tokens.link_blue,
        Some(LinkBorderColor::Green) => tokens.link_green,
        Some(LinkBorderColor::Red) => tokens.link_red,
        Some(LinkBorderColor::Charcoal) => tokens.text_muted,
    }
}

pub(in crate::egui_shell::data_grid) fn compute_visible_range(start_px: f32, extent_px: f32, unit_px: f32, total: usize) -> Range<usize> {
    if total == 0 || unit_px <= 0.0 || extent_px <= 0.0 {
        return 0..0;
    }
    let s = start_px.max(0.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let start = ((s / unit_px).floor() as usize).min(total);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let end = (((s + extent_px) / unit_px).ceil() as usize + 1).min(total);
    start..end.max(start)
}
