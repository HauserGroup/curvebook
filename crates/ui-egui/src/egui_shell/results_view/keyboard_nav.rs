//! Keyboard navigation and focused-cell reveal shortcuts for the results table.

use curvebook_doc::{ResultSheet, SheetId};
use egui::{Key, Modifiers, Pos2, Rect, pos2, vec2};

use super::state::{ResultVisibleRows, ResultsViewEguiState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultNavKey {
    Up,
    Down,
    Left,
    Right,
    RowHome,
    RowEnd,
    TableHome,
    TableEnd,
    PageUp,
    PageDown,
}

fn consume_result_table_nav_key(ui: &egui::Ui) -> Option<(ResultNavKey, bool)> {
    use crate::egui_shell::ui_kit::consume_key_if;
    if consume_key_if(ui, true, Modifiers::COMMAND | Modifiers::SHIFT, Key::Home)
        || consume_key_if(ui, true, Modifiers::CTRL | Modifiers::SHIFT, Key::Home)
    {
        return Some((ResultNavKey::TableHome, true));
    }
    if consume_key_if(ui, true, Modifiers::COMMAND, Key::Home) || consume_key_if(ui, true, Modifiers::CTRL, Key::Home) {
        return Some((ResultNavKey::TableHome, false));
    }
    if consume_key_if(ui, true, Modifiers::COMMAND | Modifiers::SHIFT, Key::End)
        || consume_key_if(ui, true, Modifiers::CTRL | Modifiers::SHIFT, Key::End)
    {
        return Some((ResultNavKey::TableEnd, true));
    }
    if consume_key_if(ui, true, Modifiers::COMMAND, Key::End) || consume_key_if(ui, true, Modifiers::CTRL, Key::End) {
        return Some((ResultNavKey::TableEnd, false));
    }
    if consume_key_if(ui, true, Modifiers::SHIFT, Key::ArrowUp) {
        return Some((ResultNavKey::Up, true));
    }
    if consume_key_if(ui, true, Modifiers::NONE, Key::ArrowUp) {
        return Some((ResultNavKey::Up, false));
    }
    if consume_key_if(ui, true, Modifiers::SHIFT, Key::ArrowDown) {
        return Some((ResultNavKey::Down, true));
    }
    if consume_key_if(ui, true, Modifiers::NONE, Key::ArrowDown) {
        return Some((ResultNavKey::Down, false));
    }
    if consume_key_if(ui, true, Modifiers::SHIFT, Key::ArrowLeft) {
        return Some((ResultNavKey::Left, true));
    }
    if consume_key_if(ui, true, Modifiers::NONE, Key::ArrowLeft) {
        return Some((ResultNavKey::Left, false));
    }
    if consume_key_if(ui, true, Modifiers::SHIFT, Key::ArrowRight) {
        return Some((ResultNavKey::Right, true));
    }
    if consume_key_if(ui, true, Modifiers::NONE, Key::ArrowRight) {
        return Some((ResultNavKey::Right, false));
    }
    if consume_key_if(ui, true, Modifiers::SHIFT, Key::Home) {
        return Some((ResultNavKey::RowHome, true));
    }
    if consume_key_if(ui, true, Modifiers::NONE, Key::Home) {
        return Some((ResultNavKey::RowHome, false));
    }
    if consume_key_if(ui, true, Modifiers::SHIFT, Key::End) {
        return Some((ResultNavKey::RowEnd, true));
    }
    if consume_key_if(ui, true, Modifiers::NONE, Key::End) {
        return Some((ResultNavKey::RowEnd, false));
    }
    if consume_key_if(ui, true, Modifiers::SHIFT, Key::PageUp) {
        return Some((ResultNavKey::PageUp, true));
    }
    if consume_key_if(ui, true, Modifiers::NONE, Key::PageUp) {
        return Some((ResultNavKey::PageUp, false));
    }
    if consume_key_if(ui, true, Modifiers::SHIFT, Key::PageDown) {
        return Some((ResultNavKey::PageDown, true));
    }
    if consume_key_if(ui, true, Modifiers::NONE, Key::PageDown) {
        return Some((ResultNavKey::PageDown, false));
    }
    None
}

pub(super) struct ResultKeyboardNavCtx<'a> {
    pub(super) rs_id: &'a SheetId,
    pub(super) active_tab_idx: usize,
    pub(super) visible_rows: &'a ResultVisibleRows,
    pub(super) num_cols: usize,
    pub(super) table_origin: Pos2,
    pub(super) row_h: f32,
    pub(super) row_stride: f32,
    pub(super) viewport_body_h: f32,
    pub(super) col_x_offsets: &'a [f32],
    pub(super) col_widths: &'a [f32],
}

pub(super) fn handle_result_table_keyboard_nav(ui: &mut egui::Ui, nav: &ResultKeyboardNavCtx<'_>, state: &mut ResultsViewEguiState) {
    let ResultKeyboardNavCtx {
        rs_id,
        active_tab_idx,
        visible_rows,
        num_cols,
        table_origin,
        row_h,
        row_stride,
        viewport_body_h,
        col_x_offsets,
        col_widths,
    } = *nav;
    if num_cols == 0 || visible_rows.is_empty() {
        return;
    }
    let Some((nav_key, extend)) = consume_result_table_nav_key(ui) else {
        return;
    };
    let Some((first_vis, first_raw)) = visible_rows.first_data_row() else {
        return;
    };
    let Some((last_vis, last_raw)) = visible_rows.last_data_row() else {
        return;
    };
    let max_col = num_cols - 1;

    let current = state.selected_cell.as_ref().filter(|(sid, t, _, _)| sid == rs_id && *t == active_tab_idx).map(|(_, _, r, c)| (*r, *c));
    let (new_vis, new_raw, new_col) = if let Some((cur_raw, cur_col_raw)) = current {
        let cur_col = cur_col_raw.min(max_col);
        let (cur_vis, cur_valid_raw) = visible_rows
            .visible_index_of_raw(cur_raw)
            .and_then(|v| visible_rows.get(v).filter(|vr| !vr.is_section).map(|vr| (v, vr.raw_row)))
            .or_else(|| visible_rows.nearest_data_row_for_raw(cur_raw))
            .unwrap_or((first_vis, first_raw));
        let page_step = ((viewport_body_h / row_stride).floor() as usize).max(1);
        match nav_key {
            ResultNavKey::Up => {
                let (v, r) = visible_rows.prev_data_row(cur_vis).unwrap_or((cur_vis, cur_valid_raw));
                (v, r, cur_col)
            }
            ResultNavKey::Down => {
                let (v, r) = visible_rows.next_data_row(cur_vis).unwrap_or((cur_vis, cur_valid_raw));
                (v, r, cur_col)
            }
            ResultNavKey::Left => (cur_vis, cur_valid_raw, cur_col.saturating_sub(1)),
            ResultNavKey::Right => (cur_vis, cur_valid_raw, (cur_col + 1).min(max_col)),
            ResultNavKey::RowHome => (cur_vis, cur_valid_raw, 0),
            ResultNavKey::RowEnd => (cur_vis, cur_valid_raw, max_col),
            ResultNavKey::TableHome => (first_vis, first_raw, 0),
            ResultNavKey::TableEnd => (last_vis, last_raw, max_col),
            ResultNavKey::PageUp => {
                let target_vis = cur_vis.saturating_sub(page_step);
                let (v, r) = visible_rows.nearest_data_row_from_vis(target_vis, false).unwrap_or((first_vis, first_raw));
                (v, r, cur_col)
            }
            ResultNavKey::PageDown => {
                let target_vis = cur_vis.saturating_add(page_step).min(visible_rows.len().saturating_sub(1));
                let (v, r) = visible_rows.nearest_data_row_from_vis(target_vis, true).unwrap_or((last_vis, last_raw));
                (v, r, cur_col)
            }
        }
    } else {
        match nav_key {
            ResultNavKey::RowEnd | ResultNavKey::TableEnd => (last_vis, last_raw, max_col),
            _ => (first_vis, first_raw, 0),
        }
    };

    state.discontiguous_cells = None;
    if extend {
        if state.selection_anchor.as_ref().is_none_or(|(sid, t, _, _)| sid != rs_id || *t != active_tab_idx) {
            let fallback_anchor = current.map_or((new_raw, new_col), |(r, c)| (r, c.min(max_col)));
            state.selection_anchor = Some((rs_id.clone(), active_tab_idx, fallback_anchor.0, fallback_anchor.1));
        }
    } else {
        state.selection_anchor = Some((rs_id.clone(), active_tab_idx, new_raw, new_col));
    }
    state.selected_cell = Some((rs_id.clone(), active_tab_idx, new_raw, new_col));
    state.hovered_row = Some(new_raw);
    state.selection_sync_needed = true;

    if let (Some(&col_x), Some(&col_w)) = (col_x_offsets.get(new_col), col_widths.get(new_col)) {
        #[allow(clippy::cast_precision_loss)]
        let cell_y = table_origin.y + row_stride + (new_vis as f32) * row_stride;
        let target_rect = Rect::from_min_size(pos2(table_origin.x + col_x, cell_y), vec2(col_w, row_h));
        ui.scroll_to_rect(target_rect, None);
    }
    ui.ctx().request_repaint();
}

/// Toggle or dismiss the keyboard-accessible full-value readout bar for the focused cell (`R27.5`).
pub(super) fn handle_focused_cell_reveal_keys(
    ui: &egui::Ui,
    rs: &ResultSheet,
    active_tab_idx: usize,
    enabled: bool,
    pane_focused: bool,
    state: &mut ResultsViewEguiState,
) {
    if !enabled || !pane_focused || ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    let has_selected = state.selected_cell.as_ref().is_some_and(|(sid, t, _, _)| sid == &rs.id && *t == active_tab_idx);
    if !has_selected {
        state.full_value_reveal_open = false;
        return;
    }
    use crate::egui_shell::ui_kit::consume_key_if;
    let toggled = consume_key_if(ui, enabled, Modifiers::NONE, Key::F2)
        || consume_key_if(ui, enabled, Modifiers::NONE, Key::Space)
        || consume_key_if(ui, enabled, Modifiers::NONE, Key::Enter);
    if toggled {
        state.full_value_reveal_open = !state.full_value_reveal_open;
    } else if consume_key_if(ui, enabled && state.full_value_reveal_open, Modifiers::NONE, Key::Escape) {
        state.full_value_reveal_open = false;
    }
}
