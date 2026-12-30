//! Pointer drag selection, edge autoscroll, selection perimeter painting, and grid focus helpers.

use std::ops::Range;

use curvebook_doc::{SheetId, TableArchetype};
use curvebook_math::SafeClamp;
use curvebook_tools::GridCellCoord;
use egui::{CornerRadius, Id, Key, Modifiers, Pos2, Rect, Stroke, StrokeKind, Ui, pos2};

use crate::UiApp;

use super::super::super::{PendingUiIntents, Tokens, UiIntent};
use super::super::ColumnGridEguiState;
use super::formatting::paint_dashed_segment;
use super::geometry::{MultiGridGeom, clamp_multi_scroll};
use super::{MultiGridAuxState, MultiGridCtx, MultiGridFrameState, SelectionFastLookup};

pub(in crate::egui_shell::data_grid) fn pending_commit_key(sheet_id: &SheetId) -> Id {
    Id::unique(("column_grid_pending_commit", sheet_id.as_str()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::egui_shell::data_grid) enum GridDragOrigin {
    DataCells { anchor: GridCellCoord },
    XCells { anchor: (usize, usize) },
    RowHeaders { anchor_row: usize },
    ColHeaders { anchor_col: usize, anchor_sub: usize, anchor_subs: usize, whole_col: bool },
    XHeaders { anchor_sub: usize, whole_x: bool },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct GridDragState {
    origin: GridDragOrigin,
    press_pos: Pos2,
    drag_activated: bool,
    defer_select_until_drag: bool,
    shift_started: bool,
    last_emitted_pair: Option<(GridCellCoord, GridCellCoord)>,
    last_emitted_x: Option<((usize, usize), (usize, usize))>,
    last_commit_time_s: f64,
    last_autoscroll_frame: u64,
}

#[derive(Debug, Clone, Copy, Default)]
pub(in crate::egui_shell::data_grid) struct GridDragOutcome {
    pub(in crate::egui_shell::data_grid) preview_data_range: Option<(GridCellCoord, GridCellCoord)>,
    pub(in crate::egui_shell::data_grid) edge_scrolled: bool,
    pub(in crate::egui_shell::data_grid) suppress_click_this_frame: bool,
    pub(in crate::egui_shell::data_grid) press_selected_data: bool,
    pub(in crate::egui_shell::data_grid) press_selected_x: bool,
    pub(in crate::egui_shell::data_grid) click_already_selected_data: Option<GridCellCoord>,
}

fn grid_drag_state_key(pane_salt: &str, sheet_id: &SheetId) -> Id {
    Id::unique(("grid_drag_state", pane_salt, sheet_id.as_str()))
}

fn clamp_row_at_y(geom: &MultiGridGeom, scroll_y: f32, y: f32) -> usize {
    let min_y = geom.body_inner_clip.min.y;
    let max_y = (geom.body_inner_clip.max.y - 0.5).max(min_y);
    let origin_y = geom.body_inner_clip.min.y - scroll_y;
    let rel_y = (y.clamp_or_lo(min_y, max_y) - origin_y).max(0.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let row = (rel_y / geom.row_h).floor().max(0.0) as usize;
    row.min(geom.row_count.saturating_sub(1))
}

fn clamp_flat_all_at_x(geom: &MultiGridGeom, scroll_x: f32, x: f32) -> usize {
    let min_x = geom.body_inner_clip.min.x;
    let max_x = (geom.body_inner_clip.max.x - 0.5).max(min_x);
    let origin_x = geom.body_inner_clip.min.x - scroll_x;
    let rel_x = (x.clamp_or_lo(min_x, max_x) - origin_x).max(0.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let flat = (rel_x / geom.subcol_w).floor().max(0.0) as usize;
    flat.min(geom.total_flat_cols.saturating_sub(1))
}

fn edge_autoscroll_axis_delta(pos: f32, min_edge: f32, max_edge: f32, band: f32, dt: f32) -> f32 {
    let span = (max_edge - min_edge).max(0.0);
    if span <= 0.0 {
        return 0.0;
    }
    let inside_band = band.min(span * 0.25);
    let min_speed = 96.0_f32;
    let max_speed = 720.0_f32;
    let ramp_span = 64.0_f32;
    if pos < min_edge + inside_band {
        let t = ((min_edge + inside_band - pos) / ramp_span).clamp_or_lo(0.0, 1.0);
        -(min_speed + t * (max_speed - min_speed)) * dt
    } else if pos > max_edge - inside_band {
        let t = ((pos - (max_edge - inside_band)) / ramp_span).clamp_or_lo(0.0, 1.0);
        (min_speed + t * (max_speed - min_speed)) * dt
    } else {
        0.0
    }
}

fn classify_drag_start(
    ui: &Ui,
    mctx: &MultiGridCtx<'_>,
    state: &ColumnGridEguiState,
    aux: &MultiGridAuxState,
    press_pos: Pos2,
    shift: bool,
) -> Option<(GridDragOrigin, bool)> {
    let geom = mctx.geom;
    let ds = mctx.ds;
    if geom.row_count == 0 || geom.total_flat_cols == 0 {
        return None;
    }
    if ui.ctx().layer_id_at(press_pos).is_some_and(|l| l.order > ui.layer_id().order) {
        return None;
    }
    let scroll = state.scroll_offset_pt;
    if geom.body_inner_clip.contains(press_pos) {
        let origin_x = geom.body_inner_clip.min.x - scroll.x;
        let origin_y = geom.body_inner_clip.min.y - scroll.y;
        let rel_x = press_pos.x - origin_x;
        let rel_y = press_pos.y - origin_y;
        if rel_x < 0.0 || rel_x >= geom.content_w || rel_y < 0.0 || rel_y >= geom.content_h {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let row = ((rel_y / geom.row_h).floor() as usize).min(geom.row_count - 1);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let flat_all = ((rel_x / geom.subcol_w).floor() as usize).min(geom.total_flat_cols - 1);
        if flat_all < geom.x_subcols {
            let anchor = if shift { aux.selected_x_anchor.or(aux.selected_x_cell).unwrap_or((row, flat_all)) } else { (row, flat_all) };
            return Some((GridDragOrigin::XCells { anchor }, false));
        }
        if let Some((col, subcol)) = geom.flat_data_to_coord(flat_all - geom.x_subcols) {
            let coord = GridCellCoord::new(row, col, subcol);
            let anchor = if shift {
                mctx.app.grid.anchor_cell_for_sheet(&ds.id).map_or(coord, |a| {
                    let c = a.col.min(geom.col_count.saturating_sub(1));
                    let max_sub = geom.col_span_flat(c).1.saturating_sub(1);
                    GridCellCoord::new(a.row.min(geom.row_count.saturating_sub(1)), c, a.subcol.min(max_sub))
                })
            } else {
                coord
            };
            return Some((GridDragOrigin::DataCells { anchor }, false));
        }
        return None;
    }

    let row_num_rect = Rect::from_min_max(geom.row_gutter_rect.min, pos2(geom.row_gutter_rect.min.x + geom.row_num_w, geom.row_gutter_rect.max.y))
        .intersect(geom.row_gutter_rect);
    if row_num_rect.contains(press_pos) && geom.col_count > 0 {
        let rel_y = press_pos.y - (geom.row_gutter_rect.min.y - scroll.y);
        if rel_y < 0.0 || rel_y >= geom.content_h {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let row = ((rel_y / geom.row_h).floor() as usize).min(geom.row_count - 1);
        let anchor_row = if shift { mctx.app.grid.anchor_cell_for_sheet(&ds.id).map_or(row, |a| a.row).min(geom.row_count - 1) } else { row };
        return Some((GridDragOrigin::RowHeaders { anchor_row }, false));
    }

    if geom.col_header_rect.contains(press_pos) {
        let rel_x = press_pos.x - (geom.col_header_rect.min.x - scroll.x);
        if rel_x < 0.0 || rel_x >= geom.content_w {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let flat_all = ((rel_x / geom.subcol_w).floor() as usize).min(geom.total_flat_cols - 1);
        let y2 = geom.col_header_rect.min.y + geom.h_tier1;
        let is_tier1 = press_pos.y < y2;
        let is_tier2 = geom.h_tier2 > 0.0 && !is_tier1;
        if flat_all < geom.x_subcols {
            let defer = is_tier1 && flat_all == 0 && !ds.frozen;
            return Some((GridDragOrigin::XHeaders { anchor_sub: if is_tier1 { 0 } else { flat_all }, whole_x: is_tier1 }, defer));
        }
        if let Some((col, subcol)) = geom.flat_data_to_coord(flat_all - geom.x_subcols) {
            let is_mv = matches!(ds.archetype, TableArchetype::MultipleVariables(_));
            if is_tier2 && is_mv {
                return None;
            }
            let (_, span_subs) = geom.col_span_flat(col);
            if is_tier1 {
                let anchor_col = if shift { mctx.app.grid.anchor_cell_for_sheet(&ds.id).map_or(col, |a| a.col).min(geom.col_count - 1) } else { col };
                let (_, anchor_subs) = geom.col_span_flat(anchor_col);
                return Some((GridDragOrigin::ColHeaders { anchor_col, anchor_sub: 0, anchor_subs, whole_col: true }, !ds.frozen));
            }
            let is_nested = matches!(ds.archetype, TableArchetype::Nested(_));
            return Some((
                GridDragOrigin::ColHeaders { anchor_col: col, anchor_sub: subcol, anchor_subs: span_subs, whole_col: false },
                is_nested && !ds.frozen,
            ));
        }
    }
    None
}

fn apply_drag_edge_autoscroll(
    ui: &Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    drag: &mut GridDragState,
    pos: Pos2,
    frame_nr: u64,
) -> bool {
    let geom = mctx.geom;
    let prev_scroll = fstate.state.scroll_offset_pt;
    let band_y = 12.0_f32;
    let band_x = 16.0_f32;
    let raw_dt = ui.input(|i| i.stable_dt);
    let dt = if raw_dt > 0.0 { raw_dt.clamp_or_lo(1.0 / 120.0, 0.05) } else { 1.0 / 60.0 };
    let mut dx = 0.0_f32;
    let mut dy = 0.0_f32;
    match drag.origin {
        GridDragOrigin::DataCells { .. } => {
            if geom.need_v {
                dy = edge_autoscroll_axis_delta(pos.y, geom.body_inner_clip.min.y, geom.body_inner_clip.max.y, band_y, dt);
            }
            if geom.need_h {
                dx = edge_autoscroll_axis_delta(pos.x, geom.body_inner_clip.min.x, geom.body_inner_clip.max.x, band_x, dt);
            }
        }
        GridDragOrigin::XCells { .. } => {
            if geom.need_v {
                dy = edge_autoscroll_axis_delta(pos.y, geom.body_inner_clip.min.y, geom.body_inner_clip.max.y, band_y, dt);
            }
            if geom.need_h && pos.x < geom.body_inner_clip.min.x + band_x {
                dx = edge_autoscroll_axis_delta(pos.x, geom.body_inner_clip.min.x, geom.body_inner_clip.max.x, band_x, dt).min(0.0);
            }
        }
        GridDragOrigin::RowHeaders { .. } => {
            if geom.need_v {
                dy = edge_autoscroll_axis_delta(pos.y, geom.row_gutter_rect.min.y, geom.row_gutter_rect.max.y, band_y, dt);
            }
        }
        GridDragOrigin::ColHeaders { .. } => {
            if geom.need_h {
                dx = edge_autoscroll_axis_delta(pos.x, geom.col_header_rect.min.x, geom.col_header_rect.max.x, band_x, dt);
            }
        }
        GridDragOrigin::XHeaders { .. } => {
            if geom.need_h && pos.x < geom.col_header_rect.min.x + band_x {
                dx = edge_autoscroll_axis_delta(pos.x, geom.col_header_rect.min.x, geom.col_header_rect.max.x, band_x, dt).min(0.0);
            }
        }
    }
    if dx == 0.0 && dy == 0.0 {
        return false;
    }
    fstate.state.scroll_offset_pt.x += dx;
    fstate.state.scroll_offset_pt.y += dy;
    clamp_multi_scroll(fstate.state, geom);
    drag.last_autoscroll_frame = frame_nr;
    let scrolled = (fstate.state.scroll_offset_pt - prev_scroll).length_sq() > 0.01;
    if scrolled && !ui.ctx().will_discard() {
        ui.ctx().request_repaint();
    }
    scrolled
}

struct DragDataCommit {
    anchor: GridCellCoord,
    target: GridCellCoord,
    span_cells: usize,
    primary_released: bool,
    time_s: f64,
}

fn commit_data_drag_selection(
    ui: &Ui,
    sheet_id: &SheetId,
    fstate: &mut MultiGridFrameState<'_>,
    outcome: &mut GridDragOutcome,
    drag: &mut GridDragState,
    c: DragDataCommit,
) {
    fstate.aux.clear_x_selection();
    fstate.aux.active_role_menu_col = None;
    fstate.state.context_menu = None;
    set_grid_focus_active(ui, true);
    outcome.preview_data_range = Some((c.anchor, c.target));
    outcome.press_selected_data = true;
    let pair = (c.anchor, c.target);
    if drag.last_emitted_pair == Some(pair) {
        return;
    }
    let anchor_changed = drag.last_emitted_pair.is_none_or(|(prev_a, _)| prev_a != c.anchor);
    let throttled_ok = c.primary_released || c.span_cells <= 1024 || (c.time_s - drag.last_commit_time_s) >= 0.05;
    if anchor_changed {
        if drag.shift_started && matches!(drag.origin, GridDragOrigin::DataCells { .. }) {
            fstate.intents.push(UiIntent::ExtendGridSelection { sheet_id: Some(sheet_id.clone()), coord: c.target });
        } else {
            fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(sheet_id.clone()), coord: c.anchor });
            if c.target != c.anchor || !matches!(drag.origin, GridDragOrigin::DataCells { .. }) {
                fstate.intents.push(UiIntent::ExtendGridSelection { sheet_id: Some(sheet_id.clone()), coord: c.target });
            }
        }
        drag.last_emitted_pair = Some(pair);
        drag.last_commit_time_s = c.time_s;
    } else if throttled_ok {
        fstate.intents.push(UiIntent::ExtendGridSelection { sheet_id: Some(sheet_id.clone()), coord: c.target });
        drag.last_emitted_pair = Some(pair);
        drag.last_commit_time_s = c.time_s;
    }
}

struct DragStepInput<'a> {
    sheet_id: &'a SheetId,
    cur_pos: Pos2,
    primary_pressed: bool,
    primary_released: bool,
    time_s: f64,
}

fn step_active_drag_selection(
    ui: &Ui,
    app: &UiApp,
    geom: &MultiGridGeom,
    fstate: &mut MultiGridFrameState<'_>,
    outcome: &mut GridDragOutcome,
    drag: &mut GridDragState,
    input: DragStepInput<'_>,
) {
    let DragStepInput { sheet_id, cur_pos, primary_pressed, primary_released, time_s } = input;
    let scroll = fstate.state.scroll_offset_pt;
    let last_row = geom.row_count.saturating_sub(1);
    match drag.origin {
        GridDragOrigin::XCells { anchor } => {
            let row = clamp_row_at_y(geom, scroll.y, cur_pos.y);
            let sx = clamp_flat_all_at_x(geom, scroll.x, cur_pos.x).min(geom.x_subcols.saturating_sub(1));
            let pair = (anchor, (row, sx));
            fstate.aux.selected_x_anchor = Some(anchor);
            fstate.aux.selected_x_cell = Some((row, sx));
            fstate.aux.active_role_menu_col = None;
            fstate.state.context_menu = None;
            set_grid_focus_active(ui, true);
            outcome.press_selected_x = true;
            if drag.last_emitted_x != Some(pair) {
                drag.last_emitted_x = Some(pair);
                push_select_x_range_if_needed(app, input.sheet_id, anchor, (row, sx), fstate.intents);
                if !ui.ctx().will_discard() {
                    ui.ctx().request_repaint();
                }
            }
        }
        GridDragOrigin::XHeaders { anchor_sub, whole_x } => {
            let sx = clamp_flat_all_at_x(geom, scroll.x, cur_pos.x).min(geom.x_subcols.saturating_sub(1));
            let pair = if whole_x { ((0, 0), (last_row, geom.x_subcols.saturating_sub(1))) } else { ((0, anchor_sub), (last_row, sx)) };
            fstate.aux.selected_x_anchor = Some(pair.0);
            fstate.aux.selected_x_cell = Some(pair.1);
            fstate.aux.active_role_menu_col = None;
            fstate.state.context_menu = None;
            set_grid_focus_active(ui, true);
            outcome.press_selected_x = true;
            if drag.last_emitted_x != Some(pair) {
                drag.last_emitted_x = Some(pair);
                push_select_x_range_if_needed(app, input.sheet_id, pair.0, pair.1, fstate.intents);
                if !ui.ctx().will_discard() {
                    ui.ctx().request_repaint();
                }
            }
        }
        GridDragOrigin::DataCells { anchor } if geom.total_data_flat_cols > 0 => {
            let row = clamp_row_at_y(geom, scroll.y, cur_pos.y);
            let flat_data = clamp_flat_all_at_x(geom, scroll.x, cur_pos.x).saturating_sub(geom.x_subcols).min(geom.total_data_flat_cols - 1);
            if let Some((col, subcol)) = geom.flat_data_to_coord(flat_data) {
                let target = GridCellCoord::new(row, col, subcol);
                if primary_pressed && !drag.shift_started && target == anchor {
                    outcome.click_already_selected_data = Some(anchor);
                }
                let fa = geom.coord_to_flat_all(false, anchor.col, anchor.subcol).saturating_sub(geom.x_subcols);
                let span_cells = (anchor.row.abs_diff(row) + 1).saturating_mul(fa.abs_diff(flat_data) + 1);
                commit_data_drag_selection(
                    ui,
                    sheet_id,
                    fstate,
                    outcome,
                    drag,
                    DragDataCommit { anchor, target, span_cells, primary_released, time_s },
                );
            }
        }
        GridDragOrigin::RowHeaders { anchor_row } if geom.col_count > 0 => {
            let row = clamp_row_at_y(geom, scroll.y, cur_pos.y);
            let last_col = geom.col_count - 1;
            let last_sub = geom.col_span_flat(last_col).1.saturating_sub(1);
            let anchor = GridCellCoord::new(anchor_row, 0, 0);
            let target = GridCellCoord::new(row, last_col, last_sub);
            let span_cells = (anchor_row.abs_diff(row) + 1).saturating_mul(geom.total_data_flat_cols.max(1));
            commit_data_drag_selection(ui, sheet_id, fstate, outcome, drag, DragDataCommit { anchor, target, span_cells, primary_released, time_s });
        }
        GridDragOrigin::ColHeaders { anchor_col, anchor_sub, anchor_subs, whole_col } if geom.total_data_flat_cols > 0 => {
            let flat_data = clamp_flat_all_at_x(geom, scroll.x, cur_pos.x).saturating_sub(geom.x_subcols).min(geom.total_data_flat_cols - 1);
            if let Some((t_col, t_sub)) = geom.flat_data_to_coord(flat_data) {
                let (anchor, target) = if whole_col {
                    let (_, t_subs) = geom.col_span_flat(t_col);
                    if t_col >= anchor_col {
                        (GridCellCoord::new(0, anchor_col, 0), GridCellCoord::new(last_row, t_col, t_subs.saturating_sub(1)))
                    } else {
                        (GridCellCoord::new(0, anchor_col, anchor_subs.saturating_sub(1)), GridCellCoord::new(last_row, t_col, 0))
                    }
                } else {
                    (GridCellCoord::new(0, anchor_col, anchor_sub), GridCellCoord::new(last_row, t_col, t_sub))
                };
                let fa = geom.coord_to_flat_all(false, anchor.col, anchor.subcol).saturating_sub(geom.x_subcols);
                let fb = geom.coord_to_flat_all(false, target.col, target.subcol).saturating_sub(geom.x_subcols);
                let span_cells = geom.row_count.saturating_mul(fa.abs_diff(fb) + 1);
                commit_data_drag_selection(
                    ui,
                    sheet_id,
                    fstate,
                    outcome,
                    drag,
                    DragDataCommit { anchor, target, span_cells, primary_released, time_s },
                );
            }
        }
        _ => {}
    }
}

pub(in crate::egui_shell::data_grid) fn prepare_grid_drag_and_autoscroll(
    ui: &Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    factor_title_editing: bool,
) -> GridDragOutcome {
    let geom = mctx.geom;
    let ds = mctx.ds;
    let key = grid_drag_state_key(mctx.pane_salt, &ds.id);
    let mut outcome = GridDragOutcome::default();

    let frame_nr = ui.ctx().cumulative_frame_nr();
    let (primary_pressed, primary_down, primary_released, shift, cmd_mod, ptr_pos, press_event_pos, time_s) = ui.input(|i| {
        let ev_press_pos = i.events.iter().find_map(|ev| match ev {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => Some(*pos),
            _ => None,
        });
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.modifiers.shift,
            i.modifiers.command || i.modifiers.mac_cmd || i.modifiers.ctrl,
            i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()),
            ev_press_pos,
            i.time,
        )
    });

    if mctx.blocked || geom.row_count == 0 || geom.total_flat_cols == 0 {
        ui.ctx().data_mut(|d| d.remove_temp::<Option<GridDragState>>(key));
        return outcome;
    }

    let can_start_drag = fstate.state.inline_edit.is_none()
        && !factor_title_editing
        && fstate.state.context_menu.is_none()
        && fstate.aux.active_role_menu_col.is_none()
        && !egui::Popup::is_any_open(ui.ctx());

    let mut drag_opt = ui.ctx().data(|d| d.get_temp::<Option<GridDragState>>(key).flatten());

    if primary_pressed
        && !cmd_mod
        && can_start_drag
        && let Some(start_pos) = press_event_pos.or(ptr_pos)
        && let Some((origin, defer_select_until_drag)) = classify_drag_start(ui, mctx, fstate.state, fstate.aux, start_pos, shift)
    {
        drag_opt = Some(GridDragState {
            origin,
            press_pos: start_pos,
            drag_activated: false,
            defer_select_until_drag,
            shift_started: shift,
            last_emitted_pair: None,
            last_emitted_x: None,
            last_commit_time_s: -1.0,
            last_autoscroll_frame: 0,
        });
    }

    let Some(mut drag) = drag_opt else {
        return outcome;
    };
    if !primary_down && !primary_released {
        ui.ctx().data_mut(|d| d.remove_temp::<Option<GridDragState>>(key));
        return outcome;
    }
    if !drag.drag_activated && ptr_pos.is_some_and(|pos| pos.distance(drag.press_pos) >= 4.0) {
        drag.drag_activated = true;
    }
    if primary_down
        && !primary_released
        && drag.drag_activated
        && drag.last_autoscroll_frame != frame_nr
        && let Some(pos) = ptr_pos
    {
        outcome.edge_scrolled = apply_drag_edge_autoscroll(ui, mctx, fstate, &mut drag, pos, frame_nr);
    }
    if !drag.defer_select_until_drag || drag.drag_activated {
        let cur_pos = ptr_pos.unwrap_or(drag.press_pos);
        step_active_drag_selection(
            ui,
            mctx.app,
            geom,
            fstate,
            &mut outcome,
            &mut drag,
            DragStepInput { sheet_id: &ds.id, cur_pos, primary_pressed, primary_released, time_s },
        );
    }
    if primary_released {
        if drag.drag_activated {
            outcome.suppress_click_this_frame = true;
        }
        ui.ctx().data_mut(|d| d.remove_temp::<Option<GridDragState>>(key));
    } else {
        crate::egui_shell::insert_temp_gc(ui.ctx(), key, Some(drag));
    }
    outcome
}

pub(in crate::egui_shell::data_grid) fn push_select_x_if_needed(
    app: &UiApp,
    sheet_id: &SheetId,
    row: usize,
    subcol: usize,
    intents: &mut PendingUiIntents,
) {
    push_select_x_range_if_needed(app, sheet_id, (row, subcol), (row, subcol), intents);
}

pub(in crate::egui_shell::data_grid) fn push_select_x_range_if_needed(
    app: &UiApp,
    sheet_id: &SheetId,
    anchor: (usize, usize),
    active: (usize, usize),
    intents: &mut PendingUiIntents,
) {
    if app.grid.active_x_range_for_sheet(sheet_id) != Some((anchor, active))
        || app.grid.active_cell_for_sheet(sheet_id).is_some()
        || !app.grid.selected_coords_for_sheet(sheet_id).is_empty()
    {
        if anchor == active {
            intents.push(UiIntent::SelectXCell { sheet_id: sheet_id.clone(), row: active.0, subcol: active.1 });
        } else {
            intents.push(UiIntent::SelectXRange { sheet_id: sheet_id.clone(), anchor, active });
        }
    }
}

struct DiscontigPerimeterStyle {
    origin: Pos2,
    pane_focused: bool,
    high_contrast: bool,
}

fn paint_discontig_selection_perimeter(
    body_ui: &Ui,
    geom: &MultiGridGeom,
    tokens: &Tokens,
    vis_rows: &Range<usize>,
    vis_all_flat: &Range<usize>,
    sel: &SelectionFastLookup<'_>,
    style: DiscontigPerimeterStyle,
) {
    let DiscontigPerimeterStyle { origin, pane_focused, high_contrast } = style;
    let (stroke, dashed) = if pane_focused {
        (Stroke::new(1.5, tokens.accent), false)
    } else if high_contrast {
        (Stroke::new(1.0, tokens.border), true)
    } else {
        (Stroke::new(1.0, tokens.divider), false)
    };
    let draw_edge = |p0: Pos2, p1: Pos2| {
        if dashed {
            paint_dashed_segment(body_ui.painter(), p0, p1, stroke);
        } else {
            body_ui.painter().line_segment([p0, p1], stroke);
        }
    };
    let inset = 0.75_f32;
    for row in vis_rows.clone() {
        #[allow(clippy::cast_precision_loss)]
        let y0 = origin.y + (row as f32) * geom.row_h;
        let y1 = y0 + geom.row_h;
        for flat in vis_all_flat.clone() {
            let Some(flat_data) = flat.checked_sub(geom.x_subcols) else { continue };
            if !sel.contains_flat_cell(geom, row, flat_data) {
                continue;
            }
            #[allow(clippy::cast_precision_loss)]
            let x0 = origin.x + (flat as f32) * geom.subcol_w;
            let x1 = x0 + geom.subcol_w;
            if row == 0 || !sel.contains_flat_cell(geom, row - 1, flat_data) {
                draw_edge(pos2(x0, y0 + inset), pos2(x1, y0 + inset));
            }
            if row + 1 >= geom.row_count || !sel.contains_flat_cell(geom, row + 1, flat_data) {
                draw_edge(pos2(x0, y1 - inset), pos2(x1, y1 - inset));
            }
            if flat_data == 0 || !sel.contains_flat_cell(geom, row, flat_data - 1) {
                draw_edge(pos2(x0 + inset, y0), pos2(x0 + inset, y1));
            }
            if flat_data + 1 >= geom.total_data_flat_cols || !sel.contains_flat_cell(geom, row, flat_data + 1) {
                draw_edge(pos2(x1 - inset, y0), pos2(x1 - inset, y1));
            }
        }
    }
}

pub(in crate::egui_shell::data_grid) fn paint_selection_perimeter_overlay(
    body_ui: &Ui,
    mctx: &MultiGridCtx<'_>,
    origin: Pos2,
    vis_rows: &Range<usize>,
    vis_all_flat: &Range<usize>,
    sel: &SelectionFastLookup<'_>,
    aux: &MultiGridAuxState,
) {
    let geom = mctx.geom;
    let tokens = mctx.tokens;
    let focused = mctx.pane_focused;
    let high_contrast = tokens.mode == crate::theme::UiThemeMode::HighContrast;
    let vis_clamp = geom.body_inner_clip.expand(8.0);
    let safe_clipped_rect = |x0: f32, y0: f32, x1: f32, y1: f32| -> Option<Rect> {
        let r = Rect::from_min_max(pos2(x0.max(vis_clamp.min.x), y0.max(vis_clamp.min.y)), pos2(x1.min(vis_clamp.max.x), y1.min(vis_clamp.max.y)));
        (r.width() > 0.0 && r.height() > 0.0).then_some(r)
    };
    let paint_range_perim = |rect: Rect| {
        if focused {
            body_ui.painter().rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.5, tokens.accent), StrokeKind::Inside);
        } else if high_contrast {
            super::super::super::ui_kit::paint_dashed_rect_stroke(body_ui.painter(), rect, Stroke::new(1.0, tokens.border));
        } else {
            body_ui.painter().rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, tokens.divider), StrokeKind::Inside);
        }
    };
    let paint_active_cell = |rect: Rect| {
        if focused {
            body_ui.painter().rect_stroke(rect, CornerRadius::ZERO, Stroke::new(2.0, tokens.focus_ring), StrokeKind::Inside);
        } else if high_contrast {
            super::super::super::ui_kit::paint_dashed_rect_stroke(body_ui.painter(), rect, Stroke::new(1.0, tokens.border));
        } else {
            body_ui.painter().rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, tokens.border), StrokeKind::Inside);
        }
    };

    if let Some((xr0, xr1, xs0, xs1)) = aux.selected_x_bounds() {
        let is_multi_x = xr1 > xr0 || xs1 > xs0;
        #[allow(clippy::cast_precision_loss)]
        let x0 = origin.x + (xs0 as f32) * geom.subcol_w;
        #[allow(clippy::cast_precision_loss)]
        let x1 = origin.x + ((xs1 + 1) as f32) * geom.subcol_w;
        #[allow(clippy::cast_precision_loss)]
        let y0 = origin.y + (xr0 as f32) * geom.row_h;
        #[allow(clippy::cast_precision_loss)]
        let y1 = origin.y + ((xr1 + 1) as f32) * geom.row_h;
        if is_multi_x && let Some(perim_r) = safe_clipped_rect(x0, y0, x1, y1) {
            paint_range_perim(perim_r);
        }
        if let Some((ax_r, ax_s)) = aux.selected_x_cell
            && vis_rows.contains(&ax_r)
            && vis_all_flat.contains(&ax_s)
        {
            #[allow(clippy::cast_precision_loss)]
            let ax_x0 = origin.x + (ax_s as f32) * geom.subcol_w;
            #[allow(clippy::cast_precision_loss)]
            let ax_y0 = origin.y + (ax_r as f32) * geom.row_h;
            let raw_r = Rect::from_min_max(pos2(ax_x0, ax_y0), pos2(ax_x0 + geom.subcol_w, ax_y0 + geom.row_h));
            let clipped = raw_r.intersect(geom.body_inner_clip);
            if clipped.width() >= 1.0
                && clipped.height() >= 1.0
                && let Some(ax_rect) = safe_clipped_rect(raw_r.min.x, raw_r.min.y, raw_r.max.x, raw_r.max.y)
            {
                paint_active_cell(ax_rect);
            }
        }
        return;
    }

    if let Some((r0, r1, f0, f1)) = sel.contiguous_rect() {
        let all_f0 = geom.x_subcols + f0;
        let all_f1 = geom.x_subcols + f1;
        #[allow(clippy::cast_precision_loss)]
        let x0 = origin.x + (all_f0 as f32) * geom.subcol_w;
        #[allow(clippy::cast_precision_loss)]
        let x1 = origin.x + ((all_f1 + 1) as f32) * geom.subcol_w;
        #[allow(clippy::cast_precision_loss)]
        let y0 = origin.y + (r0 as f32) * geom.row_h;
        #[allow(clippy::cast_precision_loss)]
        let y1 = origin.y + ((r1 + 1) as f32) * geom.row_h;
        if (r1 > r0 || f1 > f0)
            && let Some(perim_r) = safe_clipped_rect(x0, y0, x1, y1)
        {
            paint_range_perim(perim_r);
        }
    } else if sel.has_discontiguous() {
        paint_discontig_selection_perimeter(
            body_ui,
            geom,
            tokens,
            vis_rows,
            vis_all_flat,
            sel,
            DiscontigPerimeterStyle { origin, pane_focused: focused, high_contrast },
        );
    }

    if let Some(active) = sel.active {
        let flat_all = geom.coord_to_flat_all(false, active.col, active.subcol);
        if vis_rows.contains(&active.row) && vis_all_flat.contains(&flat_all) {
            #[allow(clippy::cast_precision_loss)]
            let ax0 = origin.x + (flat_all as f32) * geom.subcol_w;
            #[allow(clippy::cast_precision_loss)]
            let ay0 = origin.y + (active.row as f32) * geom.row_h;
            let raw_r = Rect::from_min_max(pos2(ax0, ay0), pos2(ax0 + geom.subcol_w, ay0 + geom.row_h));
            let clipped = raw_r.intersect(geom.body_inner_clip);
            if clipped.width() >= 1.0
                && clipped.height() >= 1.0
                && let Some(active_r) = safe_clipped_rect(raw_r.min.x, raw_r.min.y, raw_r.max.x, raw_r.max.y)
            {
                paint_active_cell(active_r);
            }
        }
    }
}

pub(in crate::egui_shell::data_grid) fn set_grid_focus_active(ui: &Ui, focused: bool) {
    ui.data_mut(|d| d.insert_temp(Id::unique("column_grid_any_focused"), focused));
}

pub(in crate::egui_shell::data_grid) fn is_grid_focus_active(ui: &Ui, app: &UiApp, _sheet_id: &SheetId) -> bool {
    let mem_focus = ui.data(|d| d.get_temp::<bool>(Id::unique("column_grid_any_focused")).unwrap_or(false));
    mem_focus || app.focus_widget_id.as_deref().is_some_and(|id| id.starts_with("grid."))
}

pub(in crate::egui_shell::data_grid) fn is_multi_click_edit(resp: &egui::Response) -> bool {
    // Include spillover triple-clicks when a user double-clicks another cell < 0.3s after an unrelated click.
    resp.double_clicked() || resp.triple_clicked()
}

pub(in crate::egui_shell::data_grid) fn pressed_key_event_modifiers(ui: &Ui, target: Key) -> Option<Modifiers> {
    ui.input(|i| {
        i.events
            .iter()
            .rev()
            .find_map(|ev| match ev {
                egui::Event::Key { key, pressed: true, modifiers, .. } if *key == target => Some(*modifiers),
                _ => None,
            })
            .or_else(|| i.key_pressed(target).then_some(i.modifiers))
    })
}
