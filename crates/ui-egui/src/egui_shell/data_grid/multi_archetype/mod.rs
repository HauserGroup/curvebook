//! Unified multi-archetype data grid (`Column`, `XY`, `Grouped`, `Contingency`, `Survival`,
//! `PartsOfWhole`, `MultipleVariables`, `Nested`) body, gutter, cell rendering, and context menu (`R15.2`, `R15.4`).

mod body;
mod context_menus;

use curvebook_doc::SheetId;
use curvebook_tools::GridCellCoord;
use egui::{Align, FontId, Id, Rect, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};

use crate::UiApp;
use crate::inspect::ZLayer;

use super::super::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, UiIntent};
use super::headers::{MultiColHeaderView, is_factor_title_editing, render_multi_column_headers, render_multi_corner, row_title_at};
use super::inline_edit::{begin_inline_edit, render_multi_inline_editors};
use super::linked_regions::{render_link_provenance_strip, render_linked_region_guard_popover};
use super::mv_roles::{active_mv_formula_operands, render_mv_role_menu_popup};
use super::nested_header::{NestedSummaryStripSpec, render_nested_summary_strip};
use super::shared::{
    CellTextStyle, ContextMenuState, GridA11yAnchors, GridContextMenuKind, GridDragOutcome, MultiGridAuxState, MultiGridCtx, MultiGridFrameState,
    SelectionFastLookup, any_pointer_click_in, apply_pending_scroll_target, clamp_multi_scroll, compute_multi_geom, compute_multi_scrollbar_rects,
    compute_visible_range, forward_frozen_wheel, multi_text_style, paint_find_highlight, paint_scrollbar_corner_cap,
    prepare_grid_drag_and_autoscroll, record_meta_if_enabled, record_meta_with_unclipped_if_enabled, render_ellipsized_text, set_grid_focus_active,
};
use super::shortcuts::handle_multi_keyboard_shortcuts;
use super::{DataGridEguiState, DataGridFrameReport, DataGridRenderContext, GridInlineEditTarget, GridProfileTarget};

use body::render_multi_body;
use context_menus::render_row_context_menu_popup;

pub use context_menus::build_duplicate_column_intent_for_col;

pub(super) fn render_multi_archetype_grid(
    ui: &mut Ui,
    app: &UiApp,
    target: GridProfileTarget<'_>,
    state: &mut DataGridEguiState,
    render_ctx: DataGridRenderContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> DataGridFrameReport {
    let GridProfileTarget { sheet_id: target_sheet_id, profile_cache: external_profiles } = target;
    let available = ui.available_rect_before_wrap();
    state.ellipsized_headers = 0;

    let Some(ds) = target_sheet_id.and_then(|id| app.document().data_sheet(id)) else {
        state.last_visible_rows = 0..0;
        state.last_visible_subcols = 0..0;
        return DataGridFrameReport {
            grid_rect_pt: available,
            rendered_modal_guard_open: state.active_link_popover.is_some(),
            ..DataGridFrameReport::default()
        };
    };

    super::super::ui_kit::apply_platform_scroll_style(ui, render_ctx.tokens);
    if let Some(collapsed_override) = app.grid.row_titles_collapsed_override {
        state.row_titles_collapsed = collapsed_override;
    }
    if !available.is_positive() {
        return DataGridFrameReport { grid_rect_pt: available, ..DataGridFrameReport::default() };
    }

    let last_sheet_key = Id::unique(("r15_4_multi_grid_last_sheet", render_ctx.pane_salt));
    let prev_sheet = ui.ctx().data_mut(|d| {
        let prev = d.get_temp::<SheetId>(last_sheet_key);
        d.insert_temp(last_sheet_key, ds.id.clone());
        prev
    });
    let aux_id = Id::unique(("r15_4_multi_grid_aux", render_ctx.pane_salt, ds.id.as_str()));
    let mut aux: MultiGridAuxState = ui.ctx().data_mut(|d| d.get_temp::<MultiGridAuxState>(aux_id).unwrap_or_default());
    if aux.sheet_id.as_ref() != Some(&ds.id) || aux.reset_epoch != state.aux_reset_epoch {
        aux = MultiGridAuxState { sheet_id: Some(ds.id.clone()), reset_epoch: state.aux_reset_epoch, ..MultiGridAuxState::default() };
    }
    state.sync_edit_to_shown_table(app, Some(&ds.id), intents);
    if prev_sheet.as_ref().is_some_and(|prev| prev != &ds.id) {
        state.active_link_popover = None;
        state.context_menu = None;
    }
    let sheet_just_entered = prev_sheet.as_ref() != Some(&ds.id);
    if sheet_just_entered
        && !render_ctx.modal_blocked
        && render_ctx.pane_focused
        && app.focus_widget_id.as_deref().is_some_and(|w| w.starts_with("grid."))
        && (app.grid.active_x_cell_for_sheet(&ds.id).is_some() || app.grid.active_cell_for_sheet(&ds.id).is_some())
    {
        set_grid_focus_active(ui, true);
        if !super::super::ui_kit::is_text_edit_focused(ui.ctx()) {
            ui.ctx().memory_mut(|m| {
                if let Some(fid) = m.focused() {
                    m.surrender_focus(fid);
                }
            });
        }
    }
    let cur_app_y_sel = app.grid.selection_belongs_to(&ds.id).then_some((
        app.grid.active_cell_for_sheet(&ds.id),
        app.grid.anchor_cell_for_sheet(&ds.id),
        app.grid.selected_coords_for_sheet(&ds.id).len(),
    ));
    let app_x_range = app.grid.active_x_range_for_sheet(&ds.id);
    if app_x_range != aux.last_app_x_range {
        if let Some((anchor, cell)) = app_x_range {
            if anchor != cell {
                aux.selected_x_anchor = Some(anchor);
                aux.selected_x_cell = Some(cell);
            } else if aux.selected_x_cell != Some(cell) {
                aux.set_single_x(cell);
            }
        } else {
            aux.clear_x_selection();
        }
        aux.last_app_x_range = app_x_range;
    }
    if cur_app_y_sel != aux.last_app_y_selection {
        aux.last_app_y_selection = cur_app_y_sel;
        if app.grid.active_cell_for_sheet(&ds.id).is_some() && app_x_range.is_none() {
            aux.clear_x_selection();
        }
    }

    let tokens = render_ctx.tokens;
    let card_avail = if available.width() > 200.0 && available.height() > 120.0 { available.shrink(tokens.metrics.space_xs) } else { available };
    let scroll_allocated_w = ui.spacing().scroll.allocated_width();
    let geom = compute_multi_geom(app, ds, state, render_ctx.metrics, scroll_allocated_w, card_avail);
    if geom.body_inner_clip.width() < 16.0 || geom.body_inner_clip.height() < 16.0 {
        state.last_visible_rows = 0..0;
        state.last_visible_subcols = 0..0;
        return DataGridFrameReport {
            grid_rect_pt: available,
            rendered_modal_guard_open: state.active_link_popover.is_some(),
            ..DataGridFrameReport::default()
        };
    }
    apply_pending_scroll_target(state, &geom);
    clamp_multi_scroll(state, &geom);

    let blocked = render_ctx.modal_blocked || state.active_link_popover.is_some();
    let outside_click_blocked = render_ctx.modal_blocked && any_pointer_click_in(ui, available);

    let painter = ui.painter();
    super::super::ui_kit::paint_card_surface(
        painter,
        geom.grid_outer_rect,
        egui::CornerRadius::same(tokens.metrics.radius_lg),
        tokens,
        tokens.elevation_card,
    );

    if let Some(strip_rect) = geom.nested_summary_rect
        && let Some(counts) = state.nested_counts_cache.counts_for_sheet(ds, app.mutation_seq())
    {
        render_nested_summary_strip(
            ui,
            NestedSummaryStripSpec { ds, strip_rect, tokens, locale: tokens.locale, counts, record_meta: state.record_inspect_meta },
            meta,
        );
    }

    let grid_a11y_rect = Rect::from_min_max(pos2(geom.grid_outer_rect.min.x, geom.corner_rect.min.y), geom.grid_outer_rect.max);
    let header_row_count = if geom.h_tier2 > 0.0 { 2 } else { 1 };
    let data_col_offset = 1 + usize::from(geom.row_title_w > 0.0);
    let total_a11y_rows = header_row_count + geom.row_count;
    let total_a11y_cols = data_col_offset + geom.total_flat_cols;
    let factor_title_editing = is_factor_title_editing(state, &ds.id);
    let (body_out, link_outside_click) = ui
        .scope_builder(
            UiBuilder::new()
                .id_salt(("data_grid_a11y", render_ctx.pane_salt, ds.id.as_str()))
                .max_rect(grid_a11y_rect)
                .accessibility_role(egui::accesskit::Role::Grid)
                .accessibility_label(&ds.title),
            |grid_ui| {
                let grid_id = grid_ui.unique_id();
                grid_ui.ctx().accesskit_node_builder(grid_id, |node| {
                    node.set_row_count(total_a11y_rows);
                    node.set_column_count(total_a11y_cols);
                });
                let hdr_tier1_rect =
                    Rect::from_min_max(geom.corner_rect.min, pos2(geom.col_header_rect.max.x, geom.corner_rect.min.y + geom.h_tier1));
                let header_row0_id = grid_ui
                    .scope_builder(
                        UiBuilder::new()
                            .id_salt(("data_grid_a11y_hdr0", render_ctx.pane_salt, ds.id.as_str()))
                            .max_rect(hdr_tier1_rect)
                            .accessibility_role(egui::accesskit::Role::Row)
                            .accessibility_parent(grid_id),
                        |row_ui| {
                            row_ui.ctx().accesskit_node_builder(row_ui.unique_id(), |node| node.set_row_index(0));
                            row_ui.unique_id()
                        },
                    )
                    .inner;
                let header_row1_id = (geom.h_tier2 > 0.0).then(|| {
                    let hdr_tier2_rect =
                        Rect::from_min_max(pos2(geom.corner_rect.min.x, geom.corner_rect.min.y + geom.h_tier1), geom.col_header_rect.max);
                    grid_ui
                        .scope_builder(
                            UiBuilder::new()
                                .id_salt(("data_grid_a11y_hdr1", render_ctx.pane_salt, ds.id.as_str()))
                                .max_rect(hdr_tier2_rect)
                                .accessibility_role(egui::accesskit::Role::Row)
                                .accessibility_parent(grid_id),
                            |row_ui| {
                                row_ui.ctx().accesskit_node_builder(row_ui.unique_id(), |node| node.set_row_index(1));
                                row_ui.unique_id()
                            },
                        )
                        .inner
                });
                let mctx = MultiGridCtx {
                    app,
                    ds,
                    geom: &geom,
                    tokens,
                    metrics: render_ctx.metrics,
                    blocked,
                    modal_blocked: render_ctx.modal_blocked,
                    pane_focused: render_ctx.pane_focused,
                    pane_salt: render_ctx.pane_salt,
                    locale: tokens.locale,
                    a11y: GridA11yAnchors { grid_id, header_row0_id, header_row1_id, header_row_count, data_col_offset },
                };
                let mut fstate = MultiGridFrameState { state, aux: &mut aux, meta, intents };
                if let Some(strip_rect) = geom.link_strip_rect {
                    render_link_provenance_strip(grid_ui, &mctx, &mut fstate, strip_rect);
                }
                if !blocked {
                    forward_frozen_wheel(grid_ui, &geom, fstate.state);
                    clamp_multi_scroll(fstate.state, &geom);
                }
                let drag_outcome = prepare_grid_drag_and_autoscroll(grid_ui, &mctx, &mut fstate, factor_title_editing);
                let prev_scroll = fstate.state.scroll_offset_pt;
                fstate.state.last_available_rect = geom.available_rect;
                let frame_sel = SelectionFastLookup::new_with_preview(app, &ds.id, &geom, drag_outcome.preview_data_range);
                let body_out = render_multi_body(grid_ui, &mctx, &mut fstate, &drag_outcome, &frame_sel);
                render_multi_corner(grid_ui, &mctx, &mut fstate);
                let active_mv_operands = active_mv_formula_operands(app, ds);
                let vis_flat = if body_out.vis_all_flat.is_empty() {
                    super::shared::compute_visible_range(
                        body_out.used_scroll_offset.x,
                        geom.col_header_rect.width(),
                        geom.subcol_w,
                        geom.total_flat_cols,
                    )
                } else {
                    body_out.vis_all_flat.clone()
                };
                let vis_x_count = if geom.x_subcols > 0 && vis_flat.start < geom.x_subcols { geom.x_subcols } else { 0 };
                let vis_data_start = vis_flat.start.saturating_sub(geom.x_subcols);
                let vis_data_end = vis_flat.end.saturating_sub(geom.x_subcols);
                let vis_cols = if vis_data_start < vis_data_end && geom.col_count > 0 {
                    let first_col = geom.flat_data_to_coord(vis_data_start).map_or(0, |(c, _)| c);
                    let last_col = geom.flat_data_to_coord(vis_data_end.saturating_sub(1)).map_or(geom.col_count - 1, |(c, _)| c);
                    first_col..last_col.min(geom.col_count.saturating_sub(1)).saturating_add(1)
                } else {
                    0..0
                };
                let sheet_profiles = match external_profiles {
                    Some(cache) => cache.ensure_visible_columns(ds, app.mutation_seq(), vis_x_count, vis_cols),
                    None => fstate.state.fallback_column_profiles.ensure_visible_columns(ds, app.mutation_seq(), vis_x_count, vis_cols),
                };
                render_multi_column_headers(
                    grid_ui,
                    &mctx,
                    &mut fstate,
                    &MultiColHeaderView {
                        scroll_x: body_out.used_scroll_offset.x,
                        vis_flat_hint: &body_out.vis_all_flat,
                        active_mv_operands: &active_mv_operands,
                        sel: &frame_sel,
                        drag_outcome: &drag_outcome,
                        profiles: &sheet_profiles,
                    },
                );
                render_multi_gutter_body(grid_ui, &mctx, &mut fstate, &body_out, &frame_sel, &drag_outcome);
                paint_scrollbar_corner_cap(grid_ui, &geom, tokens);

                let inline_handled = render_multi_inline_editors(grid_ui, &mctx, &mut fstate, body_out.used_scroll_offset);
                render_mv_role_menu_popup(grid_ui, &mctx, &mut fstate);
                render_row_context_menu_popup(grid_ui, &mctx, &mut fstate);
                if !blocked && !inline_handled && !body_out.cell_clicked_or_edited {
                    handle_multi_keyboard_shortcuts(grid_ui, &mctx, &mut fstate);
                }

                if !blocked {
                    fstate.state.scroll_offset_pt = body_out.new_scroll_offset;
                    clamp_multi_scroll(fstate.state, &geom);
                }
                let scrolled_this_frame = (fstate.state.scroll_offset_pt - prev_scroll).length_sq() > 0.01;
                if scrolled_this_frame {
                    if fstate.intents.is_empty() && !grid_ui.ctx().will_discard() {
                        grid_ui.ctx().request_discard("data grid scroll offset updated");
                    } else {
                        grid_ui.ctx().request_repaint();
                    }
                }
                let link_outside_click = render_linked_region_guard_popover(grid_ui, &mctx, &mut fstate);
                (body_out, link_outside_click)
            },
        )
        .inner;

    let (v_sb, h_sb) = compute_multi_scrollbar_rects(ui, &geom, body_out.inner_rect);
    state.last_visible_rows = body_out.vis_rows.clone();
    state.last_visible_subcols = body_out.vis_all_flat.clone();
    crate::egui_shell::insert_temp_gc(ui.ctx(), aux_id, aux);

    DataGridFrameReport {
        grid_rect_pt: available,
        rendered_cells: body_out.rendered_cells,
        visible_rows: body_out.vis_rows,
        visible_subcols: body_out.vis_all_flat,
        vertical_scrollbar_rect_pt: v_sb,
        horizontal_scrollbar_rect_pt: h_sb,
        rendered_modal_guard_open: state.active_link_popover.is_some(),
        outside_click_blocked: outside_click_blocked || link_outside_click,
    }
}

fn render_multi_gutter_body(
    ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    body_out: &body::MultiBodyOut,
    sel: &SelectionFastLookup<'_>,
    drag_outcome: &GridDragOutcome,
) {
    let scroll_y = body_out.used_scroll_offset.y;
    let vis_rows_hint = &body_out.vis_rows;
    let row_a11y_ids = &body_out.row_a11y_ids;
    let app = mctx.app;
    let ds = mctx.ds;
    let geom = mctx.geom;
    let tokens = mctx.tokens;
    let blocked = mctx.blocked;
    let g_rect = geom.row_gutter_rect;
    if !g_rect.is_positive() {
        return;
    }
    let vis_rows =
        if vis_rows_hint.is_empty() { compute_visible_range(scroll_y, g_rect.height(), geom.row_h, geom.row_count) } else { vis_rows_hint.clone() };
    let x0 = g_rect.min.x;
    let x_mid = x0 + geom.row_num_w;
    let x1 = g_rect.max.x;
    let last_col = geom.col_count.saturating_sub(1);
    let last_sub = geom.col_span_flat(last_col).1.saturating_sub(1);

    ui.scope_builder(UiBuilder::new().max_rect(g_rect), |gui| {
        gui.set_clip_rect(g_rect);
        gui.painter().rect_filled(g_rect, 0.0, tokens.sheet_gutter_bg);
        for row in vis_rows {
            #[allow(clippy::cast_precision_loss)]
            let y0 = g_rect.min.y + (row as f32) * geom.row_h - scroll_y;
            let y1 = y0 + geom.row_h;
            let row_selected = fstate.aux.selected_x_bounds().map_or_else(|| sel.contains_row(row), |(xr0, xr1, _, _)| (xr0..=xr1).contains(&row));
            let row_parent_id = row_a11y_ids.iter().find_map(|&(r, id)| (r == row).then_some(id)).unwrap_or(mctx.a11y.grid_id);
            let a11y_row_idx = mctx.a11y.header_row_count + row;
            let row_g_rect = Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)).intersect(g_rect);
            gui.scope_builder(UiBuilder::new().id_salt(("grid_gutter_row", row)).max_rect(row_g_rect).accessibility_parent(row_parent_id), |gui| {
                gui.set_clip_rect(g_rect);
                let num_r = Rect::from_min_max(pos2(x0, y0), pos2(x_mid, y1)).intersect(g_rect);
                if num_r.height() > 1.0 {
                    if row_selected {
                        let row_fill = if mctx.pane_focused { tokens.active_bg } else { tokens.header_bg };
                        gui.painter().rect_filled(num_r, 0.0, row_fill);
                    }
                    let wid = format!("grid.row_num.{row}");
                    let resp = gui.interact(num_r, gui.make_persistent_id(&wid), if blocked { Sense::hover() } else { Sense::click_and_drag() });
                    let row_str = format!("{}", row + 1);
                    let row_text_col = if row_selected && mctx.pane_focused { tokens.text_strong } else { tokens.text_muted };
                    render_ellipsized_text(
                        gui,
                        num_r.shrink2(vec2(4.0, 0.0)),
                        &row_str,
                        multi_text_style(tokens.metrics.font_ui_small_pt, true, row_text_col, Align::RIGHT, false, false),
                    );
                    let acc_rn = format!("Row {}", row + 1);
                    resp.widget_info(move || WidgetInfo::labeled(egui::Role::RowHeader, !blocked, acc_rn.clone()));
                    gui.ctx().accesskit_node_builder(resp.id, |node| {
                        node.set_row_index(a11y_row_idx);
                        node.set_column_index(0);
                    });
                    record_meta_if_enabled(
                        gui,
                        fstate.meta,
                        fstate.state.record_inspect_meta,
                        &resp,
                        FrameInspectEntryInput {
                            widget_id: &wid,
                            role: "rowheader",
                            label: &row_str,
                            command_id: None,
                            value: None,
                            enabled: !blocked,
                            disabled_reason: blocked.then_some("modal dialog is active"),
                            z_layer: ZLayer::Workspace,
                            ellipsized: false,
                            full_label: None,
                        },
                    );
                    if !drag_outcome.suppress_click_this_frame
                        && !drag_outcome.press_selected_data
                        && resp.clicked()
                        && !blocked
                        && geom.col_count > 0
                    {
                        fstate.aux.clear_x_selection();
                        let shift_held = gui.input(|i| i.modifiers.shift);
                        if shift_held {
                            let anchor_row = app.grid.anchor_cell_for_sheet(&ds.id).map_or(row, |a| a.row).min(geom.row_count.saturating_sub(1));
                            fstate
                                .intents
                                .push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord: GridCellCoord::new(anchor_row, 0, 0) });
                            fstate.intents.push(UiIntent::ExtendGridSelection {
                                sheet_id: Some(ds.id.clone()),
                                coord: GridCellCoord::new(row, last_col, last_sub),
                            });
                        } else {
                            fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord: GridCellCoord::new(row, 0, 0) });
                            fstate.intents.push(UiIntent::ExtendGridSelection {
                                sheet_id: Some(ds.id.clone()),
                                coord: GridCellCoord::new(row, last_col, last_sub),
                            });
                        }
                        set_grid_focus_active(gui, true);
                        gui.ctx().request_repaint();
                    }
                    if resp.secondary_clicked()
                        && !blocked
                        && let Some(pos) = resp.interact_pointer_pos()
                    {
                        select_row_for_gutter_context_menu(gui, mctx, fstate, row, sel);
                        fstate.state.context_menu = Some(ContextMenuState { pos, kind: GridContextMenuKind::RowCell { row, cell: None } });
                    }
                }

                let rt_raw = Rect::from_min_max(pos2(x_mid, y0), pos2(x1, y1));
                let rt_r = rt_raw.intersect(g_rect);
                if rt_r.height() > 1.0 {
                    let row_title = row_title_at(&ds.archetype, row);
                    let rt_find_active = fstate.state.active_find_matches.as_ref().is_some_and(|h| h.active_row_title == Some(row));
                    let rt_find_match =
                        rt_find_active || fstate.state.active_find_matches.as_ref().is_some_and(|h| h.matching_row_titles.contains(&row));
                    if rt_find_match {
                        paint_find_highlight(gui, rt_r, tokens, rt_find_active);
                    }
                    if geom.row_titles_collapsed {
                        let wid = format!("grid.row_title_collapsed.{row}");
                        let resp = gui.interact(rt_r, gui.make_persistent_id(&wid), Sense::hover());
                        let abbr: String = row_title.chars().take(2).collect();
                        render_ellipsized_text(
                            gui,
                            rt_r.shrink2(vec2(3.0, 0.0)),
                            &abbr,
                            CellTextStyle::plain(FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted, Align::Center),
                        );
                        let acc_c = format!("Row {} Title {}", row + 1, row_title);
                        resp.widget_info(move || WidgetInfo::labeled(egui::Role::Label, true, acc_c.clone()));
                        gui.ctx().accesskit_node_builder(resp.id, |node| {
                            node.set_row_index(a11y_row_idx);
                            node.set_column_index(1);
                        });
                        record_meta_if_enabled(
                            gui,
                            fstate.meta,
                            fstate.state.record_inspect_meta,
                            &resp,
                            FrameInspectEntryInput {
                                widget_id: &wid,
                                role: "label",
                                label: &abbr,
                                command_id: None,
                                value: Some(serde_json::Value::String(row_title)),
                                enabled: true,
                                disabled_reason: None,
                                z_layer: ZLayer::Workspace,
                                ellipsized: false,
                                full_label: None,
                            },
                        );
                    } else {
                        let wid = format!("grid.row_title.{row}");
                        let editing_this = fstate.state.inline_edit.as_ref().is_some_and(|e| e.target == GridInlineEditTarget::RowTitle { row });
                        if !editing_this {
                            let rt_editable = !blocked && !ds.frozen;
                            let resp = gui.interact(rt_r, gui.make_persistent_id(&wid), if rt_editable { Sense::click() } else { Sense::hover() });
                            if resp.hovered() && rt_editable {
                                gui.painter().rect_filled(rt_r, 0.0, tokens.hover_bg);
                            }
                            let (rt_elided, _) = render_ellipsized_text(
                                gui,
                                rt_r.shrink2(vec2(5.0, 0.0)),
                                &row_title,
                                CellTextStyle::plain(FontId::proportional(tokens.metrics.font_ui_body_pt), tokens.text_primary, Align::LEFT),
                            );
                            if rt_elided && resp.hovered() {
                                let _ =
                                    crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(&row_title));
                            }
                            let acc_rt = if row_title.is_empty() { format!("Row {} Title", row + 1) } else { row_title.clone() };
                            resp.widget_info(move || WidgetInfo::labeled(egui::Role::Button, rt_editable, acc_rt.clone()));
                            gui.ctx().accesskit_node_builder(resp.id, |node| {
                                node.set_row_index(a11y_row_idx);
                                node.set_column_index(1);
                            });
                            record_meta_with_unclipped_if_enabled(
                                gui,
                                fstate.meta,
                                fstate.state.record_inspect_meta,
                                &resp,
                                rt_raw,
                                FrameInspectEntryInput {
                                    widget_id: &wid,
                                    role: "button",
                                    label: &row_title,
                                    command_id: Some("table.setRowTitles"),
                                    value: Some(serde_json::Value::String(row_title.clone())),
                                    enabled: rt_editable,
                                    disabled_reason: if blocked {
                                        Some("modal dialog is active")
                                    } else if ds.frozen {
                                        Some("Data sheet is frozen (read-only).")
                                    } else {
                                        None
                                    },
                                    z_layer: ZLayer::Workspace,
                                    ellipsized: rt_elided,
                                    full_label: rt_elided.then_some(row_title.as_str()),
                                },
                            );
                            if resp.clicked() && rt_editable {
                                begin_inline_edit(gui, mctx, fstate, GridInlineEditTarget::RowTitle { row }, row_title);
                            } else if resp.secondary_clicked()
                                && !blocked
                                && let Some(pos) = resp.interact_pointer_pos()
                            {
                                select_row_for_gutter_context_menu(gui, mctx, fstate, row, sel);
                                fstate.state.context_menu = Some(ContextMenuState { pos, kind: GridContextMenuKind::RowCell { row, cell: None } });
                            }
                        }
                    }
                }
                gui.painter().line_segment([pos2(x0, y1), pos2(x1, y1)], Stroke::new(1.0, tokens.divider));
            });
        }
        gui.painter().line_segment([pos2(x_mid, g_rect.min.y), pos2(x_mid, g_rect.max.y)], Stroke::new(1.0, tokens.divider));
        gui.painter().line_segment([pos2(x1, g_rect.min.y), pos2(x1, g_rect.max.y)], Stroke::new(1.5, tokens.border));
    });
}

fn select_row_for_gutter_context_menu(
    gui: &Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    row: usize,
    sel: &SelectionFastLookup<'_>,
) {
    let row_already_selected = sel.contains_row(row) || fstate.aux.selected_x_bounds().is_some_and(|(xr0, xr1, _, _)| (xr0..=xr1).contains(&row));
    if !row_already_selected && mctx.geom.col_count > 0 {
        let last_col = mctx.geom.col_count.saturating_sub(1);
        let last_sub = mctx.geom.col_span_flat(last_col).1.saturating_sub(1);
        fstate.aux.clear_x_selection();
        fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(mctx.ds.id.clone()), coord: GridCellCoord::new(row, 0, 0) });
        fstate.intents.push(UiIntent::ExtendGridSelection { sheet_id: Some(mctx.ds.id.clone()), coord: GridCellCoord::new(row, last_col, last_sub) });
        set_grid_focus_active(gui, true);
        gui.ctx().request_repaint();
    }
}
