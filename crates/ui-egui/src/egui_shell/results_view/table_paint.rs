//! Results table header, section/data row painting, selection overlays, tooltips, and context menu.

use std::sync::Arc;

use curvebook_doc::{ResultCell, ResultSheet, ResultTab, SheetId};
use curvebook_math::SafeClamp;
use egui::{CornerRadius, FontId, Id, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use serde_json::json;

use crate::egui_shell::sheet_find_bar::ResultFindMatchKind;
use crate::egui_shell::ui_kit::{
    ActionMenuEntry, ActionMenuItem, ActionMenuSpec, TooltipSpec, action_menu_popup, paint_dashed_rect_stroke, show_domain_tooltip, show_tooltip,
    show_tooltip_for_control,
};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, Tokens, UiIntent};
use crate::i18n::tr_or_fallback;
use crate::inspect::ZLayer;
use crate::tr;

use super::formatting::{
    FormattedCellDisplay, diagnostic_metric_summary, format_full_precision_scalar, format_result_cell_accessible_label,
    format_result_cell_semantic_with_se, full_precision_detail_for_cell, hougaard_band_note, is_fdr_or_bky_result_cell,
    pvalue_s_value_note_with_decimal,
};
use super::keyboard_nav::{ResultKeyboardNavCtx, handle_result_table_keyboard_nav};
use super::state::{CachedResultVisibleRows, ResultTabTarget, ResultVisibleRows, ResultsViewEguiState, collapsed_sections_fingerprint};
use super::table_layout::{ResultPointerInput, ResultTableLayout, TableLayoutInput, compute_or_reuse_table_layout, is_numeric_or_ci_cell};

fn render_result_table_header(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    target: ResultTabTarget<'_>,
    visible_rows: &ResultVisibleRows,
    ptr: ResultPointerInput,
    layout: ResultTableLayout<'_>,
    state: &mut ResultsViewEguiState,
) {
    let rs_id = &target.rs.id;
    let active_tab_idx = target.tab_idx;
    let tab = target.tab;
    let enabled = target.enabled;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let hdr_rect = ui.allocate_space(vec2(layout.total_w, layout.row_h)).1;
    let hdr_vis = hdr_rect.intersect(layout.visible_clip);
    if hdr_vis.width() < 4.0 || hdr_vis.height() < 4.0 {
        return;
    }
    let hdr_painter = ui.painter().with_clip_rect(hdr_vis);
    hdr_painter.rect_filled(hdr_vis, CornerRadius::ZERO, tokens.header_bg);
    hdr_painter.rect_stroke(hdr_rect, CornerRadius::ZERO, Stroke::new(1.0, tokens.divider), StrokeKind::Inside);

    let resize_half_w = 4.0_f32;
    let corner_rect = Rect::from_min_size(hdr_rect.min, vec2(layout.row_stub_w, layout.row_h));
    let corner_vis = corner_rect.intersect(hdr_vis);
    if corner_vis.width() >= 4.0 && corner_vis.height() >= 4.0 {
        let corner_lbl = tr_or_fallback(tokens.locale, "results.row_metric", "Row / Metric");
        let corner_elided = paint_table_cell_text(
            ui,
            corner_rect,
            corner_lbl,
            tokens.text_strong,
            FontId::proportional(tokens.metrics.font_ui_body_pt),
            egui::Align::LEFT,
            layout.visible_clip,
        );
        let corner_resp = ui.interact(corner_vis, egui::Id::unique(("res_hdr_corner", tab.id.as_str())), Sense::hover());
        let ak_corner = corner_lbl.to_owned();
        corner_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ColumnHeader, enabled, ak_corner.clone()));
        ui.ctx().accesskit_node_builder(corner_resp.id, |node| {
            node.set_row_index(0);
            node.set_column_index(0);
        });
        meta.record(crate::egui_shell::FrameInspectNodeMeta {
            egui_id: corner_resp.id,
            accesskit_id: corner_resp.id.accesskit_id(),
            widget_id: String::from("result.header.corner"),
            role: String::from("columnheader"),
            label: corner_lbl.to_owned(),
            command_id: None,
            value: None,
            enabled,
            disabled_reason: (!enabled).then(|| String::from("modal dialog is active")),
            unclipped_rect: corner_rect,
            clipped_rect: corner_vis,
            z_layer: ZLayer::Workspace,
            ellipsized: corner_elided,
            full_label: corner_elided.then(|| corner_lbl.to_owned()),
            action_rank: None,
        });
        if corner_elided {
            let _ = show_tooltip(&corner_resp, tokens, TooltipSpec::new(corner_lbl));
        }

        // Row-stub right-border resize handle (~8 pt).
        let stub_handle_rect = Rect::from_min_max(
            pos2(corner_rect.right() - resize_half_w, hdr_rect.top()),
            pos2(corner_rect.right() + resize_half_w, hdr_rect.bottom()),
        )
        .intersect(hdr_vis);
        if enabled && stub_handle_rect.width() >= 2.0 && stub_handle_rect.height() >= 4.0 {
            let stub_resize_resp =
                ui.interact(stub_handle_rect, egui::Id::unique(("res_stub_resize", rs_id.as_str(), active_tab_idx)), Sense::click_and_drag());
            stub_resize_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, "Resize Row Stub Column"));
            if stub_resize_resp.hovered() || stub_resize_resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                hdr_painter.line_segment(
                    [pos2(corner_rect.right(), hdr_rect.top() + 2.0), pos2(corner_rect.right(), hdr_rect.bottom() - 2.0)],
                    Stroke::new(2.0, tokens.accent),
                );
            }
            if stub_resize_resp.double_clicked() {
                state.clear_manual_row_stub_width(rs_id, active_tab_idx);
            } else if stub_resize_resp.dragged() {
                let dx = stub_resize_resp.drag_delta().x;
                if dx.abs() > 0.01 {
                    let cur = state.manual_row_stub_widths.get(&(rs_id.clone(), active_tab_idx)).copied().unwrap_or(layout.row_stub_w);
                    state.set_manual_row_stub_width(rs_id, active_tab_idx, cur + dx);
                }
            }
        }
    }

    let first_data = visible_rows.first_data_row().map(|(_, r)| r);
    let last_data = visible_rows.last_data_row().map(|(_, r)| r);

    for c_idx in layout.col_start..layout.col_end {
        let col_x = layout.col_x_offsets[c_idx];
        let col_w = layout.col_widths[c_idx];
        let cell_rect = Rect::from_min_size(pos2(hdr_rect.left() + col_x, hdr_rect.top()), vec2(col_w, layout.row_h));
        let cell_vis = cell_rect.intersect(hdr_vis);
        if cell_vis.width() < 4.0 || cell_vis.height() < 4.0 {
            continue;
        }
        let col_fully_selected = first_data.is_some()
            && visible_rows.rows().iter().filter(|vr| !vr.is_section).all(|vr| state.is_cell_selected(rs_id, active_tab_idx, vr.raw_row, c_idx));
        if col_fully_selected {
            let hdr_sel_fill = if layout.pane_focused { tokens.active_bg } else { tokens.selection_unemphasized_bg };
            hdr_painter.rect_filled(cell_vis, CornerRadius::ZERO, hdr_sel_fill);
        }
        let hdr_active = state.active_find_matches.as_ref().is_some_and(|h| h.tab_idx == active_tab_idx && h.active_header == Some(c_idx));
        let hdr_match =
            hdr_active || state.active_find_matches.as_ref().is_some_and(|h| h.tab_idx == active_tab_idx && h.matching_headers.contains(&c_idx));
        paint_result_find_overlay(ui, tokens, cell_rect, cell_vis, hdr_match, hdr_active);
        hdr_painter.line_segment([cell_rect.left_top(), cell_rect.left_bottom()], Stroke::new(1.0, tokens.divider));
        let h_txt = tab.column_headers.get(c_idx).map_or("", String::as_str);
        let fallback_col = format!("Col {}", c_idx + 1);
        let display_h = if h_txt.is_empty() { fallback_col.as_str() } else { h_txt };

        // ~8 pt drag resize handle on the column header right border (#7).
        let resize_rect =
            Rect::from_min_max(pos2(cell_rect.right() - resize_half_w, hdr_rect.top()), pos2(cell_rect.right() + resize_half_w, hdr_rect.bottom()))
                .intersect(hdr_vis);
        let mut resize_active = false;
        if enabled && resize_rect.width() >= 2.0 && resize_rect.height() >= 4.0 {
            let resize_resp =
                ui.interact(resize_rect, egui::Id::unique(("res_col_resize", rs_id.as_str(), active_tab_idx, c_idx)), Sense::click_and_drag());
            let resize_label = format!("Resize {display_h} Column");
            resize_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Splitter, true, resize_label.clone()));
            if resize_resp.hovered() || resize_resp.dragged() {
                resize_active = true;
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                hdr_painter.line_segment(
                    [pos2(cell_rect.right(), hdr_rect.top() + 2.0), pos2(cell_rect.right(), hdr_rect.bottom() - 2.0)],
                    Stroke::new(2.0, tokens.accent),
                );
            }
            if resize_resp.double_clicked() {
                state.clear_manual_col_width(rs_id, active_tab_idx, c_idx);
            } else if resize_resp.dragged() {
                let dx = resize_resp.drag_delta().x;
                if dx.abs() > 0.01 {
                    let cur = state.manual_col_widths.get(&(rs_id.clone(), active_tab_idx, c_idx)).copied().unwrap_or(col_w);
                    state.set_manual_col_width(rs_id, active_tab_idx, c_idx, cur + dx);
                }
            }
        }

        // Clickable header rect excludes the narrow resize handle strips so drag-resize and click-select never conflict (#28).
        let click_left = if cell_vis.width() > 16.0 { (cell_vis.left() + resize_half_w).min(cell_vis.right() - 4.0) } else { cell_vis.left() };
        let click_right = if cell_vis.width() > 12.0 { (cell_vis.right() - resize_half_w).max(click_left + 4.0) } else { cell_vis.right() };
        let hdr_click_vis = Rect::from_min_max(pos2(click_left, cell_vis.top()), pos2(click_right, cell_vis.bottom()));
        let hdr_resp =
            ui.interact(hdr_click_vis, egui::Id::unique(("res_hdr", tab.id.as_str(), c_idx)), if enabled { Sense::click() } else { Sense::hover() });
        if enabled && hdr_resp.hovered() && !resize_active && !col_fully_selected {
            hdr_painter.rect_filled(cell_vis, CornerRadius::ZERO, tokens.hover_bg);
        }
        let h_elided = paint_table_cell_text(
            ui,
            cell_rect,
            display_h,
            tokens.text_strong,
            FontId::proportional(tokens.metrics.font_ui_body_pt),
            egui::Align::RIGHT,
            layout.visible_clip,
        );
        if enabled
            && hdr_resp.clicked()
            && let (Some(r0), Some(r1)) = (first_data, last_data)
        {
            if ptr.mod_cmd_now {
                state.toggle_discontiguous_column(rs_id, active_tab_idx, c_idx, visible_rows);
            } else if ptr.mod_shift_now {
                state.discontiguous_cells = None;
                let anchor_col =
                    state.selection_anchor.as_ref().filter(|(sid, t, _, _)| sid == rs_id && *t == active_tab_idx).map_or(c_idx, |(_, _, _, c)| *c);
                state.selection_anchor = Some((rs_id.clone(), active_tab_idx, r0, anchor_col));
                state.selected_cell = Some((rs_id.clone(), active_tab_idx, r1, c_idx));
            } else {
                state.discontiguous_cells = None;
                state.selection_anchor = Some((rs_id.clone(), active_tab_idx, r0, c_idx));
                state.selected_cell = Some((rs_id.clone(), active_tab_idx, r1, c_idx));
            }
            state.hovered_row = Some(r0);
            state.selection_sync_needed = true;
        }
        let ak_hdr = display_h.to_owned();
        hdr_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ColumnHeader, enabled, ak_hdr.clone()));
        ui.ctx().accesskit_node_builder(hdr_resp.id, |node| {
            node.set_row_index(0);
            node.set_column_index(c_idx + 1);
            node.set_selected(col_fully_selected);
        });
        meta.record(crate::egui_shell::FrameInspectNodeMeta {
            egui_id: hdr_resp.id,
            accesskit_id: hdr_resp.id.accesskit_id(),
            widget_id: format!("result.header.col.{c_idx}"),
            role: String::from("columnheader"),
            label: display_h.to_owned(),
            command_id: None,
            value: col_fully_selected.then(|| json!({ "selected": true })),
            enabled,
            disabled_reason: (!enabled).then(|| String::from("modal dialog is active")),
            unclipped_rect: cell_rect,
            clipped_rect: cell_vis,
            z_layer: ZLayer::Workspace,
            ellipsized: h_elided,
            full_label: h_elided.then(|| display_h.to_owned()),
            action_rank: None,
        });
        let diag_tip = diagnostic_metric_summary(tokens.locale, display_h);
        if h_elided || diag_tip.is_some() {
            let spec = TooltipSpec { title: display_h, shortcut: None, summary: diag_tip, disabled_reason: None };
            let _ = if diag_tip.is_some() {
                show_domain_tooltip(&hdr_resp, tokens, display_h, h_elided, spec)
            } else {
                show_tooltip_for_control(&hdr_resp, tokens, display_h, h_elided, spec)
            };
        }
    }
}

fn render_result_section_row(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    target: ResultTabTarget<'_>,
    row_info: (usize, usize, &str),
    state: &mut ResultsViewEguiState,
    layout: ResultTableLayout<'_>,
) -> String {
    let ResultTabTarget { rs, tab, enabled, .. } = target;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let (vis_row_idx, r_idx, row_lbl) = row_info;
    let sec_key = ResultVisibleRows::section_key(&rs.id, tab, r_idx);
    let is_collapsed = state.collapsed_sections.contains(&sec_key);
    let out_key = sec_key.clone();

    let sec_rect = ui.allocate_space(vec2(layout.total_w, layout.row_h)).1;
    let sec_vis = sec_rect.intersect(layout.visible_clip);
    if sec_vis.width() < 12.0 || sec_vis.height() < 4.0 {
        return out_key;
    }
    let sec_painter = ui.painter().with_clip_rect(sec_vis);
    sec_painter.rect_filled(sec_vis, CornerRadius::ZERO, tokens.panel_bg);
    let stub_hl = state.active_find_matches.as_ref().filter(|h| h.tab_idx == state.active_tab_for_sheet(&rs.id, rs.tabs.len(), 0));
    let sec_active = stub_hl.is_some_and(|h| h.active_row_label == Some(r_idx));
    let sec_match = sec_active || stub_hl.is_some_and(|h| h.matching_row_labels.contains(&r_idx));
    paint_result_find_overlay(ui, tokens, sec_rect, sec_vis, sec_match, sec_active);
    sec_painter.rect_stroke(sec_rect, CornerRadius::ZERO, Stroke::new(1.0, tokens.divider), StrokeKind::Inside);

    let chevron = if is_collapsed { "▸" } else { "▾" };
    let sec_text = format!("{chevron} {row_lbl}");
    let sec_elided = paint_table_cell_text(
        ui,
        sec_rect,
        &sec_text,
        tokens.text_strong,
        FontId::proportional(tokens.metrics.font_ui_body_pt),
        egui::Align::LEFT,
        layout.visible_clip,
    );
    let sec_resp = ui.interact(sec_vis, egui::Id::unique(("res_sec", &sec_key)), if enabled { Sense::click() } else { Sense::hover() });
    let sec_ak = sec_text.clone();
    sec_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, sec_ak.clone()));
    ui.ctx().accesskit_node_builder(sec_resp.id, |node| {
        node.set_expanded(!is_collapsed);
        node.set_row_index(vis_row_idx + 1);
        node.set_column_index(0);
    });
    let sec_wid = format!("result.section.{r_idx}");
    meta.record_response_with_unclipped(
        ui,
        &sec_resp,
        sec_rect,
        FrameInspectEntryInput {
            widget_id: &sec_wid,
            role: "button",
            label: &sec_text,
            command_id: None,
            value: Some(json!({ "collapsed": is_collapsed })),
            enabled,
            disabled_reason: (!enabled).then_some("modal dialog is active"),
            z_layer: ZLayer::Workspace,
            ellipsized: sec_elided,
            full_label: sec_elided.then_some(sec_text.as_str()),
        },
    );
    if sec_resp.clicked() && enabled {
        if is_collapsed {
            state.collapsed_sections.remove(&sec_key);
        } else {
            state.collapsed_sections.insert(sec_key);
        }
        state.collapsed_sections_rev = state.collapsed_sections_rev.wrapping_add(1);
    }
    out_key
}

#[derive(Clone, Copy)]
struct ResultCellAddr<'a> {
    rs_id: &'a SheetId,
    tab_idx: usize,
    r_idx: usize,
    c_idx: usize,
}

fn update_result_cell_selection_from_pointer(
    ui: &egui::Ui,
    cell: ResultCellAddr<'_>,
    visible_rows: &ResultVisibleRows,
    cell_vis: Rect,
    cell_resp: &egui::Response,
    ptr: ResultPointerInput,
    state: &mut ResultsViewEguiState,
) {
    let rs_id = cell.rs_id;
    let active_tab_idx = cell.tab_idx;
    let r_idx = cell.r_idx;
    let c_idx = cell.c_idx;
    if ptr.mod_cmd_now {
        if cell_resp.clicked() {
            state.toggle_discontiguous_cell(rs_id, active_tab_idx, r_idx, c_idx, visible_rows);
            state.hovered_row = Some(r_idx);
            state.dragging_selection = false;
            state.selection_sync_needed = true;
        }
    } else if state.dragging_selection && ptr.ptr_down && ptr.ptr_pos.is_some_and(|p| cell_vis.contains(p)) {
        state.selected_cell = Some((rs_id.clone(), active_tab_idx, r_idx, c_idx));
        state.hovered_row = Some(r_idx);
    } else if (ptr.ptr_pressed && ptr.ptr_pos.is_some_and(|p| cell_vis.contains(p))) || cell_resp.clicked() {
        state.discontiguous_cells = None;
        if !ptr.mod_shift_now {
            state.selection_anchor = Some((rs_id.clone(), active_tab_idx, r_idx, c_idx));
        } else if state.selection_anchor.as_ref().is_none_or(|(sid, t, _, _)| sid != rs_id || *t != active_tab_idx) {
            let same_tab_selected = state.selected_cell.as_ref().filter(|(sid, t, _, _)| sid == rs_id && *t == active_tab_idx).cloned();
            state.selection_anchor = same_tab_selected.or_else(|| Some((rs_id.clone(), active_tab_idx, r_idx, c_idx)));
        }
        state.selected_cell = Some((rs_id.clone(), active_tab_idx, r_idx, c_idx));
        state.hovered_row = Some(r_idx);
        state.dragging_selection = ptr.ptr_pressed;
    }
    if cell_resp.secondary_clicked() {
        let clicked_inside = state.is_cell_selected(rs_id, active_tab_idx, r_idx, c_idx);
        if !clicked_inside {
            state.discontiguous_cells = None;
            state.selection_anchor = Some((rs_id.clone(), active_tab_idx, r_idx, c_idx));
            state.selected_cell = Some((rs_id.clone(), active_tab_idx, r_idx, c_idx));
            state.selection_sync_needed = true;
        }
        let anchor = ui.input(|i| i.pointer.interact_pos()).unwrap_or(cell_vis.center());
        state.context_menu = Some((rs_id.clone(), active_tab_idx, anchor));
    }
}

struct ResultDataRowInput<'a> {
    active_tab_idx: usize,
    vis_row_idx: usize,
    r_idx: usize,
    row_lbl: &'a str,
    row: &'a [ResultCell],
    visible_rows: &'a ResultVisibleRows,
    is_survival_summary: bool,
    ptr: ResultPointerInput,
    layout: ResultTableLayout<'a>,
    se_ctx: &'a curvebook_doc::ResultTabSeContext,
}

fn render_result_data_row(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    target: ResultTabTarget<'_>,
    input: ResultDataRowInput<'_>,
    state: &mut ResultsViewEguiState,
) {
    let ResultTabTarget { rs, tab, enabled, .. } = target;
    let tokens = rcx.tokens;
    let locale_preset = &rcx.app.locale_preset;
    let meta = &mut *rcx.meta;
    let ResultDataRowInput { active_tab_idx, vis_row_idx, r_idx, row_lbl, row, visible_rows, is_survival_summary, ptr, layout, se_ctx } = input;
    let row_rect = ui.allocate_space(vec2(layout.total_w, layout.row_h)).1;
    let row_vis = row_rect.intersect(layout.visible_clip);
    if row_vis.width() < 4.0 || row_vis.height() < 4.0 {
        return;
    }
    let bg = if r_idx % 2 == 1 { tokens.panel_bg } else { tokens.surface_bg };
    let row_painter = ui.painter().with_clip_rect(row_vis);
    row_painter.rect_filled(row_vis, CornerRadius::ZERO, bg);
    row_painter.line_segment([row_rect.left_bottom(), row_rect.right_bottom()], Stroke::new(1.0, tokens.divider));

    let stub_rect = Rect::from_min_size(row_rect.min, vec2(layout.row_stub_w, layout.row_h));
    let stub_vis = stub_rect.intersect(row_vis);
    if stub_vis.width() >= 4.0 {
        let stub_hl = state.active_find_matches.as_ref().filter(|h| h.tab_idx == active_tab_idx);
        let stub_active = stub_hl.is_some_and(|h| h.active_row_label == Some(r_idx));
        let stub_match = stub_active || stub_hl.is_some_and(|h| h.matching_row_labels.contains(&r_idx));
        paint_result_find_overlay(ui, tokens, stub_rect, stub_vis, stub_match, stub_active);
        let stub_elided = paint_table_cell_text(
            ui,
            stub_rect,
            row_lbl,
            tokens.text_primary,
            FontId::proportional(tokens.metrics.font_ui_body_pt),
            egui::Align::LEFT,
            layout.visible_clip,
        );
        let stub_resp = ui.interact(stub_vis, egui::Id::unique(("res_stub", rs.id.as_str(), active_tab_idx, r_idx)), Sense::hover());
        let ak_row_lbl = if row_lbl.trim().is_empty() { format!("Row {}", r_idx + 1) } else { row_lbl.to_owned() };
        let ak_row_meta = ak_row_lbl.clone();
        stub_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::RowHeader, enabled, ak_row_lbl.clone()));
        ui.ctx().accesskit_node_builder(stub_resp.id, |node| {
            node.set_row_index(vis_row_idx + 1);
            node.set_column_index(0);
        });
        meta.record(crate::egui_shell::FrameInspectNodeMeta {
            egui_id: stub_resp.id,
            accesskit_id: stub_resp.id.accesskit_id(),
            widget_id: format!("result.header.row.{r_idx}"),
            role: String::from("rowheader"),
            label: ak_row_meta,
            command_id: None,
            value: None,
            enabled,
            disabled_reason: (!enabled).then(|| String::from("modal dialog is active")),
            unclipped_rect: stub_rect,
            clipped_rect: stub_vis,
            z_layer: ZLayer::Workspace,
            ellipsized: stub_elided,
            full_label: stub_elided.then(|| row_lbl.to_owned()),
            action_rank: None,
        });
        let stub_diag_tip = diagnostic_metric_summary(tokens.locale, row_lbl);
        if (stub_elided || stub_diag_tip.is_some()) && !row_lbl.is_empty() {
            let spec = TooltipSpec { title: row_lbl, shortcut: None, summary: stub_diag_tip, disabled_reason: None };
            let _ = if stub_diag_tip.is_some() {
                show_domain_tooltip(&stub_resp, tokens, row_lbl, stub_elided, spec)
            } else {
                show_tooltip_for_control(&stub_resp, tokens, row_lbl, stub_elided, spec)
            };
        }
    }

    let locale = tokens.locale;
    for c_idx in layout.col_start..layout.col_end {
        let col_x = layout.col_x_offsets[c_idx];
        let col_w = layout.col_widths[c_idx];
        let cell_rect = Rect::from_min_size(pos2(row_rect.left() + col_x, row_rect.top()), vec2(col_w, layout.row_h));
        let cell_vis = cell_rect.intersect(row_vis);
        if cell_vis.width() < 4.0 || cell_vis.height() < 4.0 {
            continue;
        }
        row_painter.line_segment([cell_rect.left_top(), cell_rect.left_bottom()], Stroke::new(1.0, tokens.divider));
        let cell = row.get(c_idx).unwrap_or(&ResultCell::Empty);
        let sig_figs = rs.analysis.kind.output_significant_digits();
        let fmt = format_result_cell_semantic_with_se(
            cell,
            rs.analysis.p_value_format,
            is_survival_summary,
            sig_figs,
            se_ctx.decimals_for_cell(r_idx, c_idx),
            locale,
        );

        let mut cell_resp = ui.interact(
            cell_vis,
            egui::Id::unique(("res_cell", rs.id.as_str(), active_tab_idx, r_idx, c_idx)),
            if enabled { Sense::click() } else { Sense::hover() },
        );

        if enabled && state.context_menu.is_none() {
            update_result_cell_selection_from_pointer(
                ui,
                ResultCellAddr { rs_id: &rs.id, tab_idx: active_tab_idx, r_idx, c_idx },
                visible_rows,
                cell_vis,
                &cell_resp,
                ptr,
                state,
            );
        }

        let selected = state.is_cell_selected(&rs.id, active_tab_idx, r_idx, c_idx);
        let is_focused_cell =
            state.selected_cell.as_ref().is_some_and(|(sid, t, r, c)| sid == &rs.id && *t == active_tab_idx && *r == r_idx && *c == c_idx);
        let find_hl = state.active_find_matches.as_ref().filter(|h| h.tab_idx == active_tab_idx);
        let find_active = find_hl.is_some_and(|h| h.active_match == Some((r_idx, c_idx)));
        let find_match = find_active || find_hl.is_some_and(|h| h.matching_cells.contains(&(r_idx, c_idx)));
        paint_result_cell_selection_and_find(
            ui,
            tokens,
            (cell_rect, cell_vis),
            (layout.pane_focused, layout.high_contrast),
            (selected, is_focused_cell, find_match, find_active),
        );

        let cell_ctx =
            ResultCellPaintCtx { rs, tab, cell, tokens, locale_preset, fmt: &fmt, cell_rect, visible_clip: layout.visible_clip, r_idx, c_idx };
        let (elided, measured_num_w) = paint_result_cell_text_and_tooltip(ui, &cell_ctx, &mut cell_resp);
        if let Some(needed_w) = measured_num_w
            && needed_w > col_w + 0.5
            && !state.manual_col_widths.contains_key(&(rs.id.clone(), active_tab_idx, c_idx))
            && let Some(obs) = state.observed_numeric_widths.as_mut()
            && let Some(slot) = obs.col_floors.get_mut(c_idx)
            && needed_w > *slot + 0.5
        {
            *slot = needed_w;
            ui.ctx().request_repaint();
        }
        let col_hdr = tab.column_headers.get(c_idx).map_or("", String::as_str);
        record_result_cell_meta(
            ui,
            meta,
            &cell_resp,
            ResultCellMetaSpec { cell_rect, cell_vis, col_hdr, row_lbl, text: &fmt.text, enabled, selected, vis_row_idx, r_idx, c_idx, elided },
        );
    }
}

fn paint_result_find_overlay(ui: &egui::Ui, tokens: &Tokens, cell_rect: Rect, cell_vis: Rect, find_match: bool, find_active: bool) {
    if !find_match {
        return;
    }
    let cell_painter = ui.painter().with_clip_rect(cell_vis);
    let tint = tokens.warning.linear_multiply(if find_active { 0.38 } else { 0.22 });
    cell_painter.rect_filled(cell_vis, CornerRadius::ZERO, tint);
    if find_active {
        cell_painter.rect_stroke(cell_rect, CornerRadius::ZERO, Stroke::new(2.0, tokens.accent), StrokeKind::Inside);
    }
}

fn paint_result_cell_selection_and_find(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    rects: (Rect, Rect),
    pane_flags: (bool, bool),
    cell_flags: (bool, bool, bool, bool),
) {
    let (cell_rect, cell_vis) = rects;
    let (pane_focused, high_contrast) = pane_flags;
    let (selected, is_focused_cell, find_match, find_active) = cell_flags;
    if !selected && !find_match {
        return;
    }
    let cell_painter = ui.painter().with_clip_rect(cell_vis);
    if selected {
        let sel_fill = if pane_focused { tokens.active_bg } else { tokens.selection_unemphasized_bg };
        cell_painter.rect_filled(cell_vis, CornerRadius::ZERO, sel_fill);
    }
    paint_result_find_overlay(ui, tokens, cell_rect, cell_vis, find_match, find_active);
    if !find_active && selected {
        if pane_focused {
            let focus_w = if is_focused_cell { 1.5 } else { 1.0 };
            cell_painter.rect_stroke(cell_rect, CornerRadius::ZERO, Stroke::new(focus_w, tokens.accent), StrokeKind::Inside);
        } else if high_contrast {
            paint_dashed_rect_stroke(&cell_painter, cell_rect, Stroke::new(1.0, tokens.border));
        } else {
            let stroke_col = if is_focused_cell { tokens.border } else { tokens.divider };
            cell_painter.rect_stroke(cell_rect, CornerRadius::ZERO, Stroke::new(1.0, stroke_col), StrokeKind::Inside);
        }
    }
}

struct ResultCellPaintCtx<'a> {
    rs: &'a ResultSheet,
    tab: &'a ResultTab,
    cell: &'a ResultCell,
    tokens: &'a Tokens,
    locale_preset: &'a crate::i18n::LocalePreset,
    fmt: &'a FormattedCellDisplay,
    cell_rect: Rect,
    visible_clip: Rect,
    r_idx: usize,
    c_idx: usize,
}

fn paint_result_cell_text_and_tooltip(ui: &mut egui::Ui, ctx: &ResultCellPaintCtx<'_>, cell_resp: &mut egui::Response) -> (bool, Option<f32>) {
    let ResultCellPaintCtx { rs, tab, cell, tokens, locale_preset, fmt, cell_rect, visible_clip, r_idx, c_idx } = *ctx;
    if fmt.text.is_empty() {
        return (false, None);
    }
    let col = if fmt.is_ambiguous {
        tokens.warning
    } else if fmt.is_muted {
        tokens.text_muted
    } else if fmt.is_significant {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let font = if fmt.is_significant && crate::egui_shell::fonts::has_bold_font(ui.ctx()) {
        FontId::new(tokens.metrics.font_grid_numeral_pt, egui::FontFamily::Name(crate::egui_shell::fonts::BOLD_FONT_FAMILY.into()))
    } else {
        crate::egui_shell::fonts::aligned_numeral_font_id(ui.ctx(), tokens)
    };
    let is_num = is_numeric_or_ci_cell(cell);
    let (elided, measured_num_w) = if is_num {
        let needed_w = paint_table_cell_text_no_elide(ui, cell_rect, &fmt.text, col, font, egui::Align::RIGHT, visible_clip);
        (false, Some(needed_w))
    } else {
        (paint_table_cell_text(ui, cell_rect, &fmt.text, col, font, egui::Align::RIGHT, visible_clip), None)
    };
    let col_hdr = tab.column_headers.get(c_idx).map_or("", String::as_str);
    let row_lbl = tab.row_labels.get(r_idx).map_or("", String::as_str);
    let cell_detail = rs.cell_detail(&tab.id, r_idx, c_idx);
    let full_prec = full_precision_detail_for_cell(cell, &fmt.text, tokens.locale, locale_preset);
    let is_hougaard_col = col_hdr.eq_ignore_ascii_case("Hougaard |g1|") || col_hdr.to_ascii_lowercase().contains("hougaard");
    let g1_band = if is_hougaard_col { hougaard_band_note(cell) } else { None };
    let is_fdr_or_bky_cell = is_fdr_or_bky_result_cell(rs, col_hdr, row_lbl, r_idx);
    let s_value_note =
        if is_fdr_or_bky_cell { None } else { pvalue_s_value_note_with_decimal(cell, col_hdr, row_lbl, locale_preset.decimal_separator) };
    let pane_overflow = is_num
        && (cell_rect.width() > visible_clip.width() + 0.5
            || cell_rect.left() < visible_clip.left() - 0.5
            || cell_rect.right() > visible_clip.right() + 0.5);

    let mut summary_parts = Vec::new();
    if elided || pane_overflow {
        summary_parts.push(fmt.text.clone());
    }
    if let Some(fp) = full_prec
        && !cell_detail.is_some_and(|d| d.detail.contains(&fp))
    {
        summary_parts.push(fp);
    }
    if let Some(detail) = cell_detail {
        if let Some(raw) = detail.raw_value.filter(|v| v.is_finite()) {
            let raw_s = format_full_precision_scalar(raw);
            if !raw_s.is_empty() && !detail.detail.contains(&raw_s) && !summary_parts.iter().any(|s| s.contains(&raw_s)) {
                let lbl = tr_or_fallback(tokens.locale, "results.cell.full_precision", "Full precision");
                summary_parts.push(format!("{lbl}: {raw_s}"));
            }
        }
        if !detail.detail.trim().is_empty() {
            summary_parts.push(detail.detail.clone());
        }
    }
    if let Some(band) = g1_band {
        summary_parts.push(band.to_owned());
    }
    if let Some(s_note) = s_value_note {
        summary_parts.push(s_note);
    }
    if fmt.is_ambiguous && !summary_parts.iter().any(|s| s.to_ascii_lowercase().contains("ambiguous") || s.to_ascii_lowercase().contains("unstable"))
    {
        summary_parts.push(tr_or_fallback(tokens.locale, "results.banner.ambiguous_summary", "Ambiguous / unbounded estimate").to_owned());
    }

    if !summary_parts.is_empty() {
        let context_title = match (col_hdr.trim(), row_lbl.trim()) {
            ("", "") => fmt.text.clone(),
            ("", r) => r.to_owned(),
            (c, "") => c.to_owned(),
            (c, r) => format!("{c} — {r}"),
        };
        let summary_text = summary_parts.join(" • ");
        let use_title = if (elided || pane_overflow) && summary_parts.len() == 1 { fmt.text.as_str() } else { context_title.as_str() };
        let use_summary = if (elided || pane_overflow) && summary_parts.len() == 1 { None } else { Some(summary_text.as_str()) };
        *cell_resp = show_tooltip(cell_resp, tokens, TooltipSpec { title: use_title, shortcut: None, summary: use_summary, disabled_reason: None });
    }
    (elided, measured_num_w)
}

struct ResultCellMetaSpec<'a> {
    cell_rect: Rect,
    cell_vis: Rect,
    col_hdr: &'a str,
    row_lbl: &'a str,
    text: &'a str,
    enabled: bool,
    selected: bool,
    vis_row_idx: usize,
    r_idx: usize,
    c_idx: usize,
    elided: bool,
}

fn record_result_cell_meta(ui: &egui::Ui, meta: &mut FrameInspectMeta, cell_resp: &egui::Response, spec: ResultCellMetaSpec<'_>) {
    let ResultCellMetaSpec { cell_rect, cell_vis, col_hdr, row_lbl, text, enabled, selected, vis_row_idx, r_idx, c_idx, elided } = spec;
    let ak_cell = format_result_cell_accessible_label(col_hdr, row_lbl, text, r_idx, c_idx);
    cell_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Cell, enabled, ak_cell.clone()));
    ui.ctx().accesskit_node_builder(cell_resp.id, |node| {
        node.set_row_index(vis_row_idx + 1);
        node.set_column_index(c_idx + 1);
        node.set_selected(selected);
    });
    let cell_wid = format!("result.cell.{r_idx}.{c_idx}");
    meta.record(crate::egui_shell::FrameInspectNodeMeta {
        egui_id: cell_resp.id,
        accesskit_id: cell_resp.id.accesskit_id(),
        widget_id: cell_wid,
        role: String::from("gridcell"),
        label: if text.is_empty() { String::from("Cell") } else { text.to_owned() },
        command_id: None,
        value: None,
        enabled,
        disabled_reason: (!enabled).then(|| String::from("modal dialog is active")),
        unclipped_rect: cell_rect,
        clipped_rect: cell_vis,
        z_layer: ZLayer::Workspace,
        ellipsized: elided,
        full_label: elided.then(|| text.to_owned()),
        action_rank: None,
    });
}

pub(super) fn render_result_tab_table(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    target: ResultTabTarget<'_>,
    pane_flags: (bool, bool),
    viewport: Rect,
    state: &mut ResultsViewEguiState,
) -> f32 {
    let ResultTabTarget { rs, tab, tab_idx: active_tab_idx, is_survival_summary, .. } = target;
    let (pane_focused, high_contrast) = pane_flags;
    let app = rcx.app;
    let tokens = rcx.tokens;
    let prev_range = state.selected_range(&rs.id, active_tab_idx);
    let ptr_down = ui.input(|i| i.pointer.primary_down());
    let ptr_released = ui.input(|i| i.pointer.primary_released());
    let ptr = ResultPointerInput {
        ptr_down,
        ptr_pressed: ui.input(|i| i.pointer.primary_pressed()),
        ptr_pos: ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos())),
        mod_shift_now: ui.input(|i| {
            i.events
                .iter()
                .rev()
                .find_map(|ev| match ev {
                    egui::Event::PointerButton { modifiers, .. } => Some(modifiers.shift),
                    _ => None,
                })
                .unwrap_or(i.modifiers.shift)
        }),
        mod_cmd_now: ui.input(|i| {
            i.events
                .iter()
                .rev()
                .find_map(|ev| match ev {
                    egui::Event::PointerButton { modifiers, .. } => Some(modifiers.command || modifiers.ctrl),
                    _ => None,
                })
                .unwrap_or(i.modifiers.command || i.modifiers.ctrl)
        }),
    };
    let visible_rows = cached_result_visible_rows(ui.ctx(), ui.scope_id(), &rs.id, active_tab_idx, app.mutation_seq(), tab, state);
    let num_cols = visible_rows.num_cols();
    let row_h = 24.0_f32;
    let spacing_y = ui.spacing().item_spacing.y;
    let row_stride = row_h + spacing_y;
    let body_top_est = (viewport.min.y - row_stride).max(0.0);
    let vis_row_start = ((body_top_est / row_stride).floor().max(0.0) as usize).min(tab.rows.len());
    let avail_w = viewport.width().max(ui.available_width()).max(1.0);
    let table_origin = ui.available_rect_before_wrap().min;

    let manual_row_stub_width = state.manual_row_stub_widths.get(&(rs.id.clone(), active_tab_idx)).copied();
    let (row_stub_w, col_widths, col_x_offsets, total_w, natural_table_width_pt) = compute_or_reuse_table_layout(
        ui,
        &TableLayoutInput {
            app,
            rs,
            active_tab_idx,
            tab,
            is_survival_summary,
            num_cols,
            avail_w,
            vis_row_start,
            tokens,
            manual_col_widths: &state.manual_col_widths,
            manual_row_stub_width,
            manual_col_widths_rev: state.manual_col_widths_rev,
        },
        &mut state.observed_numeric_widths,
    );
    state.last_natural_table_width_pt = natural_table_width_pt;
    state.natural_table_widths.insert((rs.id.clone(), active_tab_idx), natural_table_width_pt);

    if let Some((ref m_sid, m_tab, m_kind, target_col)) = state.pending_scroll_to_match_col
        && m_sid == &rs.id
        && m_tab == active_tab_idx
    {
        state.pending_scroll_to_match_col = None;
        let vis_top_screen_y = table_origin.y + viewport.top();
        if m_kind == ResultFindMatchKind::RowLabel {
            ui.scroll_to_rect(Rect::from_min_size(pos2(table_origin.x, vis_top_screen_y), vec2(row_stub_w, row_h)), None);
        } else if target_col < num_cols {
            let x_left = col_x_offsets[target_col];
            let col_w = col_widths[target_col];
            ui.scroll_to_rect(Rect::from_min_size(pos2(table_origin.x + x_left, vis_top_screen_y), vec2(col_w, row_h)), None);
        }
    }

    let vis_x_min = viewport.min.x.max(0.0);
    let vis_x_max = viewport.max.x.max(0.0);
    let col_start = col_x_offsets[1..=num_cols].partition_point(|&right| right <= vis_x_min);
    let col_end = col_x_offsets[..num_cols].partition_point(|&left| left < vis_x_max).min(num_cols).max(col_start);
    let viewport_screen_rect = Rect::from_min_size(table_origin + viewport.min.to_vec2(), viewport.size());
    let vp_clip = if rcx.meta.viewport_rect.is_positive() { ui.clip_rect().intersect(rcx.meta.viewport_rect) } else { ui.clip_rect() };
    let layout = ResultTableLayout {
        col_start,
        col_end,
        row_stub_w,
        col_widths: &col_widths,
        col_x_offsets: &col_x_offsets,
        row_h,
        total_w,
        visible_clip: vp_clip.intersect(viewport_screen_rect),
        pane_focused,
        high_contrast,
    };

    if target.enabled && pane_focused && state.context_menu.is_none() && !ui.ctx().egui_wants_keyboard_input() {
        let viewport_body_h = (viewport.height() - row_stride).max(row_stride);
        handle_result_table_keyboard_nav(
            ui,
            &ResultKeyboardNavCtx {
                rs_id: &rs.id,
                active_tab_idx,
                visible_rows: &visible_rows,
                num_cols,
                table_origin,
                row_h,
                row_stride,
                viewport_body_h,
                col_x_offsets: &col_x_offsets,
                col_widths: &col_widths,
            },
            state,
        );
    }

    let total_vis = visible_rows.len();
    let grid_label = format!("{} — {}", rs.title(), tab.title);
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt(("results_grid", rs.id.as_str(), active_tab_idx))
            .accessibility_role(egui::accesskit::Role::Grid)
            .accessibility_label(grid_label),
        |grid_ui| {
            let grid_id = grid_ui.unique_id();
            grid_ui.ctx().accesskit_node_builder(grid_id, |node| {
                node.set_row_count(total_vis + 1);
                node.set_column_count(num_cols + 1);
            });
            grid_ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt(("results_row_hdr", active_tab_idx))
                    .accessibility_role(egui::accesskit::Role::Row)
                    .accessibility_parent(grid_id),
                |row_ui| {
                    row_ui.ctx().accesskit_node_builder(row_ui.unique_id(), |node| node.set_row_index(0));
                    render_result_table_header(row_ui, rcx, target, &visible_rows, ptr, layout, state);
                },
            );

            let body_top = (viewport.min.y - row_stride).max(0.0);
            let body_bot = (viewport.max.y - row_stride).max(0.0);
            let start_d = ((body_top / row_stride).floor().max(0.0) as usize).saturating_sub(1).min(total_vis);
            let end_d = (((body_bot / row_stride).ceil().max(0.0) as usize) + 1).min(total_vis).max(start_d);
            if start_d > 0 {
                #[allow(clippy::cast_precision_loss)]
                let spacer_h = ((start_d as f32) * row_stride - spacing_y).max(0.0);
                grid_ui.allocate_space(vec2(layout.total_w, spacer_h));
            }
            let se_ctx = super::table_layout::cached_result_se_context(grid_ui.ctx(), &rs.id, active_tab_idx, app.mutation_seq(), tab);
            for (offset, vr) in visible_rows.rows()[start_d..end_d].iter().enumerate() {
                let vis_row_idx = start_d + offset;
                let r_idx = vr.raw_row;
                let row_lbl = tab.row_labels.get(r_idx).map_or("", String::as_str);
                grid_ui.scope_builder(
                    egui::UiBuilder::new()
                        .id_salt(("results_row", active_tab_idx, vis_row_idx))
                        .accessibility_role(egui::accesskit::Role::Row)
                        .accessibility_parent(grid_id),
                    |row_ui| {
                        row_ui.ctx().accesskit_node_builder(row_ui.unique_id(), |node| node.set_row_index(vis_row_idx + 1));
                        if vr.is_section {
                            let _ = render_result_section_row(row_ui, rcx, target, (vis_row_idx, r_idx, row_lbl), state, layout);
                        } else {
                            let row = &tab.rows[r_idx];
                            render_result_data_row(
                                row_ui,
                                rcx,
                                target,
                                ResultDataRowInput {
                                    active_tab_idx,
                                    vis_row_idx,
                                    r_idx,
                                    row_lbl,
                                    row,
                                    visible_rows: &visible_rows,
                                    is_survival_summary,
                                    ptr,
                                    layout,
                                    se_ctx: &se_ctx,
                                },
                                state,
                            );
                        }
                    },
                );
            }
            let tail = total_vis.saturating_sub(end_d);
            if tail > 0 {
                #[allow(clippy::cast_precision_loss)]
                let spacer_h = ((tail as f32) * row_stride - spacing_y).max(0.0);
                grid_ui.allocate_space(vec2(layout.total_w, spacer_h));
            }
        },
    );

    if ptr_released || !ptr_down {
        state.dragging_selection = false;
    }

    let next_range = state.selected_range(&rs.id, active_tab_idx);
    if (next_range != prev_range || state.selection_sync_needed)
        && let (Some((sid_a, t_a, ra, ca)), Some((sid_f, t_f, rf, cf))) = (&state.selection_anchor, &state.selected_cell)
        && sid_a == &rs.id
        && *t_a == active_tab_idx
        && sid_f == &rs.id
        && *t_f == active_tab_idx
    {
        state.selection_sync_needed = false;
        rcx.intents.push(UiIntent::SyncResultSelection { sheet_id: rs.id.clone(), tab_index: active_tab_idx, anchor: (*ra, *ca), focus: (*rf, *cf) });
    }

    render_result_context_menu(ui, rcx, target, state);
    natural_table_width_pt
}

fn render_result_context_menu(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    target: ResultTabTarget<'_>,
    state: &mut ResultsViewEguiState,
) {
    let ResultTabTarget { rs, tab_idx: active_tab_idx, enabled, .. } = target;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    if !enabled {
        state.context_menu = None;
        return;
    }
    let Some((ref menu_sheet, menu_tab, anchor)) = state.context_menu.clone() else {
        return;
    };
    if menu_sheet != &rs.id || menu_tab != active_tab_idx {
        state.context_menu = None;
        return;
    }
    let copy_sel_lbl = tr(tokens.locale, "r13.result.copy_selection");
    let copy_all_lbl = tr(tokens.locale, "r13.result.copy_table");
    let entries = [
        ActionMenuEntry::Item(ActionMenuItem::menu_item("result.ctx.copy_selection", copy_sel_lbl)),
        ActionMenuEntry::Item(ActionMenuItem::menu_item("result.ctx.copy_table", copy_all_lbl).command_id(Some("results.copy_table"))),
    ];
    let out = action_menu_popup(
        ui.ctx(),
        tokens,
        Some(meta),
        ActionMenuSpec::context(Id::unique(("result_ctx_menu", rs.id.as_str())), "popup.result.ctx", "Result Actions", anchor),
        &entries,
    );
    match out.clicked_entry {
        Some(0) => {
            intents.push(UiIntent::CopyResultTable { sheet_id: rs.id.clone(), force_full: false });
            state.context_menu = None;
        }
        Some(1) => {
            intents.push(UiIntent::CopyResultTable { sheet_id: rs.id.clone(), force_full: true });
            state.context_menu = None;
        }
        _ if out.dismissed => {
            state.context_menu = None;
        }
        _ => {}
    }
}

/// Paint a numeric or confidence-interval cell without elision (`R27.5`), anchoring layout to the
/// full unclipped `rect` so horizontal scrolling pans smoothly across cells wider than the pane.
///
/// Returns the required column width (`text_w + 16.0`) in logical points.
fn paint_table_cell_text_no_elide(
    ui: &egui::Ui,
    rect: Rect,
    text: &str,
    color: egui::Color32,
    font_id: FontId,
    align: egui::Align,
    visible_clip: Rect,
) -> f32 {
    let pad_x = 6.0;
    if text.is_empty() {
        return 0.0;
    }
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font_id, color));
    let size = galley.size();
    let needed_w = size.x + 16.0;
    let clipped = ui.clip_rect().intersect(visible_clip).intersect(rect);
    if clipped.width() <= 0.5 || clipped.height() <= 4.0 {
        return needed_w;
    }
    let min_x = rect.left() + pad_x;
    let max_x = (rect.right() - pad_x - size.x).max(min_x);
    let x = match align {
        egui::Align::RIGHT => max_x,
        egui::Align::Center => (rect.center().x - size.x * 0.5).clamp_or_lo(min_x, max_x),
        egui::Align::LEFT => min_x,
    };
    let y = rect.center().y - size.y * 0.5;
    ui.painter().with_clip_rect(clipped).galley(pos2(x, y), galley, color);
    needed_w
}

/// Render a wrapped, non-clipping full-value readout bar for the focused cell (`R27.5`).
///
/// Allows reading a long confidence interval or numeric value completely even inside the
/// smallest supported horizontal-split Results pane (`~106 pt`) without resizing the pane.
pub(super) fn render_focused_cell_full_value_readout(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    target: ResultTabTarget<'_>,
    state: &ResultsViewEguiState,
) {
    let ResultTabTarget { rs, tab, tab_idx: active_tab_idx, is_survival_summary, enabled } = target;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let Some((_, _, r_idx, c_idx)) = state.selected_cell.as_ref().filter(|(sid, t, _, _)| sid == &rs.id && *t == active_tab_idx) else {
        return;
    };
    let Some(cell) = tab.rows.get(*r_idx).and_then(|row| row.get(*c_idx)) else {
        return;
    };
    let sig_figs = rs.analysis.kind.output_significant_digits();
    let se_ctx = super::table_layout::cached_result_se_context(ui.ctx(), &rs.id, active_tab_idx, rcx.app.mutation_seq(), tab);
    let fmt = format_result_cell_semantic_with_se(
        cell,
        rs.analysis.p_value_format,
        is_survival_summary,
        sig_figs,
        se_ctx.decimals_for_cell(*r_idx, *c_idx),
        tokens.locale,
    );
    if fmt.text.is_empty() {
        return;
    }
    let col_hdr = tab.column_headers.get(*c_idx).map_or("", String::as_str).trim();
    let row_lbl = tab.row_labels.get(*r_idx).map_or("", String::as_str).trim();
    let header_line = match (col_hdr, row_lbl) {
        ("", "") => String::new(),
        ("", r) => r.to_owned(),
        (c, "") => c.to_owned(),
        (c, r) => format!("{c} — {r}"),
    };
    let avail_w = (ui.available_width() - 12.0).max(40.0);
    let resp = egui::Frame::NONE
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(1.0, tokens.divider))
        .corner_radius(CornerRadius::same(tokens.metrics.radius_sm))
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_max_width(avail_w);
            if !header_line.is_empty() {
                let mut hdr_job = egui::text::LayoutJob::single_section(
                    header_line.clone(),
                    egui::TextFormat::simple(FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted),
                );
                hdr_job.wrap = egui::text::TextWrapping { max_width: avail_w, break_anywhere: true, ..Default::default() };
                ui.label(hdr_job);
            }
            let num_font = crate::egui_shell::fonts::aligned_numeral_font_id(ui.ctx(), tokens);
            let mut val_job = egui::text::LayoutJob::single_section(fmt.text.clone(), egui::TextFormat::simple(num_font, tokens.text_strong));
            val_job.wrap = egui::text::TextWrapping { max_width: avail_w, break_anywhere: true, ..Default::default() };
            ui.add(egui::Label::new(val_job).selectable(true));
        })
        .response;
    let ak_label = fmt.text.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Status, enabled, ak_label.clone()));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: "results.cell.full_value_readout",
            role: "status",
            label: &fmt.text,
            command_id: None,
            value: Some(serde_json::json!(fmt.text)),
            enabled,
            disabled_reason: (!enabled).then_some("modal dialog is active"),
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
    ui.add_space(4.0);
}

fn paint_table_cell_text(
    ui: &egui::Ui,
    rect: Rect,
    text: &str,
    color: egui::Color32,
    font_id: FontId,
    align: egui::Align,
    visible_clip: Rect,
) -> bool {
    let pad_x = 6.0;
    let clipped = ui.clip_rect().intersect(visible_clip).intersect(rect);
    if text.is_empty() || clipped.width() <= pad_x * 2.0 + 4.0 || clipped.height() <= 4.0 {
        return false;
    }
    let h_clipped = clipped.left() > rect.left() + 0.5 || clipped.right() < rect.right() - 0.5;
    let max_w = (clipped.width() - pad_x * 2.0).max(1.0);
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), egui::text::TextFormat { font_id, color, ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: max_w, max_rows: 1, break_anywhere: h_clipped, overflow_character: Some('…') };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let elided = galley.elided;
    let size = galley.size();
    if size.x > clipped.width() - pad_x && !elided {
        return false;
    }
    let min_x = clipped.left() + pad_x;
    let max_x = (clipped.right() - pad_x - size.x).max(min_x);
    let x = match align {
        egui::Align::RIGHT => max_x,
        egui::Align::Center => (clipped.center().x - size.x * 0.5).clamp_or_lo(min_x, max_x),
        egui::Align::LEFT => min_x,
    };
    let y = rect.center().y - size.y * 0.5;
    ui.painter().with_clip_rect(clipped).galley(pos2(x, y), galley, color);
    elided
}

pub(super) fn cached_result_visible_rows(
    ctx: &egui::Context,
    scope_id: Id,
    sheet_id: &SheetId,
    tab_idx: usize,
    mutation_seq: u64,
    tab: &ResultTab,
    state: &ResultsViewEguiState,
) -> Arc<ResultVisibleRows> {
    let cache_id = scope_id.with(("cb_results_visible_rows", sheet_id.as_str(), tab_idx));
    crate::egui_shell::keep_alive_temp::<Arc<CachedResultVisibleRows>>(ctx, cache_id);
    let collapsed_hash = collapsed_sections_fingerprint(&state.collapsed_sections);
    if let Some(entry) = ctx.data(|d| d.get_temp::<Arc<CachedResultVisibleRows>>(cache_id))
        && entry.matches(sheet_id, tab_idx, mutation_seq, tab, state, collapsed_hash)
    {
        return Arc::clone(&entry.visible_rows);
    }
    let visible_rows = Arc::new(ResultVisibleRows::build(sheet_id, tab, &state.collapsed_sections));
    let entry = Arc::new(CachedResultVisibleRows {
        sheet_id: sheet_id.clone(),
        tab_idx,
        mutation_seq,
        tab_id: tab.id.clone(),
        row_count: tab.rows.len(),
        collapsed_sections_rev: state.collapsed_sections_rev,
        collapsed_count: state.collapsed_sections.len(),
        collapsed_hash,
        visible_rows: Arc::clone(&visible_rows),
    });
    crate::egui_shell::insert_temp_gc(ctx, cache_id, entry);
    visible_rows
}
