//! Multi-archetype data grid scrollable body and individual X/data cell rendering & interaction.

use std::fmt::Write as _;
use std::ops::Range;

use curvebook_doc::{Cell, CellCoord, CellValue, DataSheet, LinkedDataRegion, TableArchetype, VariableRole, VariableSource, XColumnMode};
use curvebook_tools::GridCellCoord;
use egui::scroll_area::{DragScroll, ScrollBarVisibility, ScrollSource};
use egui::{Align, Color32, FontId, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2};
use serde_json::json;

use crate::grid_view::linked_region_for_cell_subcol;
use crate::inspect::ZLayer;

use super::super::super::ui_kit::{TooltipSpec, show_tooltip_for_control};
use super::super::super::{FrameInspectEntryInput, Tokens, UiIntent};
use super::super::GridInlineEditTarget;
use super::super::inline_edit::begin_inline_edit;
use super::super::linked_regions::open_link_popover;
use super::super::shared::{
    CellTextStyle, ContextCellTarget, ContextMenuState, GridContextMenuKind, GridDragOutcome, LinkedEdgePaint, MultiGridCtx, MultiGridFrameState,
    MultiGridGeom, SelectionFastLookup, alt_row_fill, compute_visible_range, effective_column_display_decimals, format_calc_cell_auto_into,
    format_cell_into_with_decimals, initial_edit_text_for_cell, is_linked_region_broken, is_multi_click_edit, link_border_color32, multi_text_style,
    paint_exclusion_corner_marker, paint_find_highlight, paint_linked_perimeter_edges, paint_selection_perimeter_overlay, render_ellipsized_text,
    render_ellipsized_text_in_layout, set_grid_focus_active, table_display_decimals,
};

pub(super) struct MultiBodyOut {
    pub(super) inner_rect: Rect,
    pub(super) rendered_cells: usize,
    pub(super) vis_rows: Range<usize>,
    pub(super) vis_all_flat: Range<usize>,
    pub(super) used_scroll_offset: Vec2,
    pub(super) new_scroll_offset: Vec2,
    pub(super) cell_clicked_or_edited: bool,
    pub(super) row_a11y_ids: Vec<(usize, egui::Id)>,
}

pub(super) struct MultiBodyDrawBuffers<'a> {
    text_buf: &'a mut String,
    id_buf: &'a mut String,
    acc_buf: &'a mut String,
    sel: &'a SelectionFastLookup<'a>,
    has_links: bool,
    record_meta: bool,
    table_decimals: Option<u8>,
    base_row_bg: Color32,
    x_seq_readonly: bool,
    is_mv: bool,
    is_cont: bool,
    is_surv: bool,
    blocked: bool,
}

#[derive(Clone, Copy)]
struct MultiXCellDraw {
    row: usize,
    subcol: usize,
    clipped: Rect,
}

#[derive(Clone, Copy)]
struct MultiDataCellDraw {
    coord: GridCellCoord,
    flat_data_col: usize,
    raw_cell_r: Rect,
    clipped: Rect,
}

pub(super) fn render_multi_body(
    ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    drag_outcome: &GridDragOutcome,
    sel: &SelectionFastLookup<'_>,
) -> MultiBodyOut {
    let ds = mctx.ds;
    let geom = mctx.geom;
    let tokens = mctx.tokens;
    let blocked = mctx.blocked;
    let table_decimals = table_display_decimals(ui.ctx());
    let b_rect = geom.body_rect;
    let scroll_offset = fstate.state.scroll_offset_pt;
    if !b_rect.is_positive() {
        return MultiBodyOut {
            inner_rect: geom.body_inner_clip,
            rendered_cells: 0,
            vis_rows: 0..0,
            vis_all_flat: 0..0,
            used_scroll_offset: scroll_offset,
            new_scroll_offset: scroll_offset,
            cell_clicked_or_edited: false,
            row_a11y_ids: Vec::new(),
        };
    }
    let mut out = MultiBodyOut {
        inner_rect: geom.body_inner_clip,
        rendered_cells: 0,
        vis_rows: 0..0,
        vis_all_flat: 0..0,
        used_scroll_offset: scroll_offset,
        new_scroll_offset: scroll_offset,
        cell_clicked_or_edited: drag_outcome.press_selected_data || drag_outcome.press_selected_x,
        row_a11y_ids: Vec::new(),
    };

    let scroll_out =
        ui.scope_builder(UiBuilder::new().id_salt(("r15_4_multi_grid_body", mctx.pane_salt, ds.id.as_str())).max_rect(b_rect), |body_parent| {
            let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(body_parent, tokens);
            if blocked {
                body_parent.disable();
            }
            let sa_out = egui::ScrollArea::new([geom.need_h, geom.need_v])
                .id_salt(("r15_4_multi_grid_scroll", mctx.pane_salt, ds.id.as_str()))
                .scroll_offset(scroll_offset)
                .animated(false)
                .scroll_bar_visibility(if blocked { ScrollBarVisibility::AlwaysHidden } else { ScrollBarVisibility::AlwaysVisible })
                .scroll_source(if blocked {
                    ScrollSource::NONE
                } else {
                    ScrollSource { scroll_bar: true, drag: DragScroll::Never, mouse_wheel: true }
                })
                .auto_shrink([false, false])
                .show_viewport(body_parent, |body_ui, viewport| {
                    saved_scroll.restore(body_ui);
                    let origin = body_ui.min_rect().min;
                    body_ui.allocate_space(vec2(geom.content_w.max(geom.body_inner_clip.width()), geom.content_h.max(geom.body_inner_clip.height())));
                    out.used_scroll_offset = viewport.min.to_vec2();

                    let vis_rows = compute_visible_range(viewport.min.y, geom.body_inner_clip.height(), geom.row_h, geom.row_count);
                    let vis_all_flat = compute_visible_range(viewport.min.x, geom.body_inner_clip.width(), geom.subcol_w, geom.total_flat_cols);
                    out.vis_rows = vis_rows.clone();
                    out.vis_all_flat = vis_all_flat.clone();

                    let has_links = !ds.linked_regions.is_empty();
                    let mut text_buf = String::with_capacity(32);
                    let mut id_buf = String::with_capacity(32);
                    let mut acc_buf = String::with_capacity(48);
                    let record_meta = fstate.state.record_inspect_meta && !body_ui.ctx().will_discard();

                    body_ui.set_clip_rect(geom.body_inner_clip);

                    let x_seq_readonly =
                        matches!(&ds.archetype, TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }));
                    let is_mv = matches!(&ds.archetype, TableArchetype::MultipleVariables(_));
                    let is_cont = matches!(&ds.archetype, TableArchetype::Contingency(_));
                    let is_surv = matches!(&ds.archetype, TableArchetype::Survival(_));
                    let alt_fill = alt_row_fill(tokens.surface_bg, tokens.panel_bg);

                    for row in vis_rows.clone() {
                        #[allow(clippy::cast_precision_loss)]
                        let y0 = origin.y + (row as f32) * geom.row_h;
                        let y1 = y0 + geom.row_h;
                        if y1 <= geom.body_inner_clip.min.y || y0 >= geom.body_inner_clip.max.y {
                            continue;
                        }
                        let mut dbuf = MultiBodyDrawBuffers {
                            text_buf: &mut text_buf,
                            id_buf: &mut id_buf,
                            acc_buf: &mut acc_buf,
                            sel,
                            has_links,
                            record_meta,
                            table_decimals,
                            base_row_bg: if row % 2 == 1 { alt_fill } else { tokens.surface_bg },
                            x_seq_readonly,
                            is_mv,
                            is_cont,
                            is_surv,
                            blocked,
                        };

                        let row_clip = Rect::from_min_max(pos2(geom.body_inner_clip.min.x, y0), pos2(geom.body_inner_clip.max.x, y1))
                            .intersect(geom.body_inner_clip);
                        let row_a11y_idx = mctx.a11y.header_row_count + row;
                        let row_id = body_ui
                            .scope_builder(
                                UiBuilder::new()
                                    .id_salt(("grid_body_row_a11y", mctx.pane_salt, ds.id.as_str(), row))
                                    .max_rect(row_clip)
                                    .accessibility_role(egui::accesskit::Role::Row)
                                    .accessibility_parent(mctx.a11y.grid_id),
                                |row_ui| {
                                    row_ui.set_clip_rect(geom.body_inner_clip);
                                    row_ui.ctx().accesskit_node_builder(row_ui.unique_id(), |node| {
                                        node.set_row_index(row_a11y_idx);
                                    });
                                    for flat in vis_all_flat.clone() {
                                        #[allow(clippy::cast_precision_loss)]
                                        let x0 = origin.x + (flat as f32) * geom.subcol_w;
                                        let raw_cell_r = Rect::from_min_max(pos2(x0, y0), pos2(x0 + geom.subcol_w, y1));
                                        let clipped = raw_cell_r.intersect(geom.body_inner_clip);
                                        if clipped.width() < 1.0 || clipped.height() < 1.0 {
                                            continue;
                                        }
                                        if flat < geom.x_subcols {
                                            if render_single_multi_x_cell(
                                                row_ui,
                                                mctx,
                                                fstate,
                                                MultiXCellDraw { row, subcol: flat, clipped },
                                                &mut dbuf,
                                                drag_outcome,
                                            ) {
                                                out.cell_clicked_or_edited = true;
                                            }
                                            out.rendered_cells += 1;
                                        } else if let Some((col, subcol)) = geom.flat_data_to_coord(flat - geom.x_subcols) {
                                            let coord = GridCellCoord::new(row, col, subcol);
                                            if render_single_multi_data_cell(
                                                row_ui,
                                                mctx,
                                                fstate,
                                                MultiDataCellDraw { coord, flat_data_col: flat - geom.x_subcols, raw_cell_r, clipped },
                                                &mut dbuf,
                                                drag_outcome,
                                            ) {
                                                out.cell_clicked_or_edited = true;
                                            }
                                            out.rendered_cells += 1;
                                        }
                                    }
                                    row_ui.unique_id()
                                },
                            )
                            .inner;
                        out.row_a11y_ids.push((row, row_id));

                        body_ui.painter().line_segment(
                            [pos2(geom.body_inner_clip.min.x, y1), pos2(geom.body_inner_clip.max.x, y1)],
                            Stroke::new(1.0, tokens.divider),
                        );
                    }

                    paint_multi_vertical_hairlines(body_ui, origin.x, geom, &vis_all_flat, tokens);
                    paint_selection_perimeter_overlay(body_ui, mctx, origin, &vis_rows, &vis_all_flat, sel, fstate.aux);
                });
            saved_scroll.restore(body_parent);
            crate::egui_shell::ui_kit::paint_scroll_overflow_cue(
                body_parent,
                tokens,
                sa_out.inner_rect,
                sa_out.content_size,
                sa_out.state.clamped_offset(),
            );
            if !cfg!(target_os = "macos") {
                crate::egui_shell::ui_kit::paint_grid_horizontal_overflow_fade(
                    body_parent,
                    tokens,
                    sa_out.inner_rect,
                    sa_out.content_size,
                    sa_out.state.clamped_offset(),
                );
            }
            sa_out
        });
    out.inner_rect = scroll_out.inner.inner_rect;
    out.new_scroll_offset = scroll_out.inner.state.clamped_offset();
    out
}

struct MultiXCellPaint {
    clipped: Rect,
    x_find_coord: GridCellCoord,
    excluded: bool,
    mixed_type_text: bool,
    is_active: bool,
    is_selected: bool,
}

fn paint_multi_x_cell(
    body_ui: &Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &MultiGridFrameState<'_>,
    p: MultiXCellPaint,
    dbuf: &MultiBodyDrawBuffers<'_>,
) -> bool {
    let tokens = mctx.tokens;
    let geom = mctx.geom;
    let base_fill = if dbuf.x_seq_readonly {
        tokens.sheet_gutter_bg
    } else if p.mixed_type_text {
        tokens.warning_bg
    } else {
        dbuf.base_row_bg
    };
    body_ui.painter().rect_filled(p.clipped, 0.0, base_fill);
    if p.is_active {
        let fill = if mctx.pane_focused { tokens.active_bg } else { tokens.selection_unemphasized_bg };
        body_ui.painter().rect_filled(p.clipped, 0.0, fill);
    } else if p.is_selected {
        let fill = if mctx.pane_focused { tokens.active_bg.linear_multiply(0.72) } else { tokens.selection_unemphasized_bg };
        body_ui.painter().rect_filled(p.clipped, 0.0, fill);
    }
    if p.mixed_type_text {
        paint_mixed_type_cell_indicator(body_ui, p.clipped, p.clipped, tokens);
    }
    let x_find_active = fstate.state.active_find_matches.as_ref().is_some_and(|h| h.active_cell == Some(p.x_find_coord));
    let x_find_match = x_find_active || fstate.state.active_find_matches.as_ref().is_some_and(|h| h.matching_cells.contains(&p.x_find_coord));
    if x_find_match {
        paint_find_highlight(body_ui, p.clipped, tokens, x_find_active);
    }
    if dbuf.text_buf.is_empty() {
        return false;
    }
    let text_col = if p.excluded {
        tokens.excluded_cell_text
    } else if dbuf.x_seq_readonly {
        tokens.text_muted
    } else if p.mixed_type_text && !p.is_active && !p.is_selected {
        tokens.warning
    } else {
        tokens.text_primary
    };
    let (was_elided, _) = render_ellipsized_text(
        body_ui,
        p.clipped.shrink2(vec2(5.0, 1.0)),
        dbuf.text_buf,
        multi_text_style(geom.font_num_pt, true, text_col, Align::RIGHT, p.excluded || dbuf.x_seq_readonly, p.excluded),
    );
    was_elided
}

fn render_single_multi_x_cell(
    body_ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    cell: MultiXCellDraw,
    dbuf: &mut MultiBodyDrawBuffers<'_>,
    drag_outcome: &GridDragOutcome,
) -> bool {
    let app = mctx.app;
    let ds = mctx.ds;
    let tokens = mctx.tokens;
    let MultiXCellDraw { row, subcol, clipped } = cell;
    let editing_this = fstate.state.inline_edit.as_ref().is_some_and(|e| e.target == GridInlineEditTarget::XCell { row, subcol });
    if editing_this {
        return true;
    }
    let cell_opt = crate::grid_view::effective_x_or_time_cell(&ds.archetype, row, subcol);
    let eff_decimals = effective_column_display_decimals(ds, true, 0, dbuf.table_decimals);
    dbuf.text_buf.clear();
    if let Some(c) = cell_opt.as_deref() {
        format_cell_into_with_decimals(c, &app.locale_preset, eff_decimals, dbuf.text_buf);
    }
    let excluded = cell_opt.as_deref().is_some_and(|c| c.excluded);
    let mixed_type_text =
        !excluded && !dbuf.x_seq_readonly && cell_opt.as_deref().is_some_and(|c| matches!(&c.value, CellValue::Text(s) if !s.trim().is_empty()));
    let editable = !dbuf.blocked && !ds.frozen && !dbuf.x_seq_readonly;
    let is_active = fstate.aux.selected_x_cell == Some((row, subcol));
    let is_selected = is_active || fstate.aux.x_contains(row, subcol);
    let x_find_coord = GridCellCoord::new(row, crate::egui_shell::sheet_find_bar::X_OR_TIME_COL_SENTINEL, subcol);
    let x_elided =
        paint_multi_x_cell(body_ui, mctx, fstate, MultiXCellPaint { clipped, x_find_coord, excluded, mixed_type_text, is_active, is_selected }, dbuf);

    dbuf.id_buf.clear();
    let _ = write!(dbuf.id_buf, "grid.xcell.{row}.{subcol}");
    let resp =
        body_ui.interact(clipped, body_ui.make_persistent_id(&*dbuf.id_buf), if dbuf.blocked { Sense::hover() } else { Sense::click_and_drag() });
    dbuf.acc_buf.clear();
    if dbuf.text_buf.is_empty() {
        let _ = write!(dbuf.acc_buf, "R{}X{}", row + 1, subcol + 1);
    } else {
        let _ = write!(dbuf.acc_buf, "R{}X{} {}", row + 1, subcol + 1, dbuf.text_buf);
    }
    let acc_owned = dbuf.acc_buf.clone();
    resp.widget_info(move || WidgetInfo::labeled(egui::Role::Cell, editable, acc_owned.clone()));
    body_ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_row_index(mctx.a11y.header_row_count + row);
        node.set_column_index(mctx.a11y.data_col_offset + subcol);
    });

    if dbuf.record_meta {
        fstate.meta.record_response(
            body_ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: dbuf.id_buf,
                role: "gridcell",
                label: dbuf.acc_buf,
                command_id: Some("table.setXCells"),
                value: Some(json!({
                    "row": row,
                    "subcol": subcol,
                    "text": dbuf.text_buf.clone(),
                    "excluded": excluded,
                    "selected": is_selected,
                })),
                enabled: editable,
                disabled_reason: if dbuf.blocked {
                    Some("modal dialog is active")
                } else if dbuf.x_seq_readonly {
                    Some("X column is a generated sequence (read-only)")
                } else if ds.frozen {
                    Some("sheet is frozen")
                } else {
                    None
                },
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }

    if !dbuf.blocked && resp.hovered() && (excluded || x_elided) {
        let elided_text = (x_elided && !dbuf.text_buf.is_empty()).then_some(dbuf.text_buf.as_str());
        if let Some(tip) = super::super::shared::build_data_cell_tooltip(ds, x_find_coord, excluded, false, elided_text, mctx.locale) {
            let mut spec = TooltipSpec::new(&tip.title);
            if let Some(body) = tip.summary.as_deref() {
                spec = spec.with_summary(body);
            }
            let _ = show_tooltip_for_control(&resp, tokens, dbuf.text_buf, x_elided, spec);
        }
    }

    let mut interacted = false;
    if !dbuf.blocked && !drag_outcome.suppress_click_this_frame && resp.clicked() {
        interacted = true;
        if !drag_outcome.press_selected_x {
            let shift_held = body_ui.input(|i| i.modifiers.shift);
            if shift_held {
                fstate.aux.extend_x_selection((row, subcol));
            } else {
                fstate.aux.set_single_x((row, subcol));
            }
        }
        let anchor = fstate.aux.selected_x_anchor.unwrap_or((row, subcol));
        let active = fstate.aux.selected_x_cell.unwrap_or((row, subcol));
        super::super::shared::push_select_x_range_if_needed(app, &ds.id, anchor, active, fstate.intents);
        fstate.aux.active_role_menu_col = None;
        fstate.state.context_menu = None;
        set_grid_focus_active(body_ui, true);
        body_ui.ctx().request_repaint();
        if is_multi_click_edit(&resp) && editable {
            begin_inline_edit(
                body_ui,
                mctx,
                fstate,
                GridInlineEditTarget::XCell { row, subcol },
                initial_edit_text_for_cell(cell_opt.as_deref(), &app.locale_preset),
            );
        }
    }
    if !dbuf.blocked
        && resp.secondary_clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        interacted = true;
        if !fstate.aux.x_contains(row, subcol) {
            fstate.aux.set_single_x((row, subcol));
            super::super::shared::push_select_x_if_needed(app, &ds.id, row, subcol, fstate.intents);
        } else {
            let active = fstate.aux.selected_x_cell.unwrap_or((row, subcol));
            let anchor = fstate.aux.selected_x_anchor.unwrap_or(active);
            super::super::shared::push_select_x_range_if_needed(app, &ds.id, anchor, active, fstate.intents);
        }
        body_ui.ctx().request_repaint();
        fstate.state.context_menu = Some(ContextMenuState {
            pos,
            kind: GridContextMenuKind::RowCell { row, cell: Some(ContextCellTarget { is_x: true, row, col: 0, subcol }) },
        });
    }
    interacted
}

struct MultiCellFlags<'a> {
    cell_opt: Option<&'a Cell>,
    excluded: bool,
    mixed_type_text: bool,
    elided: bool,
    mv_is_cat_or_lbl: bool,
    mv_is_calc: bool,
    linked: Option<&'a LinkedDataRegion>,
    editable: bool,
    is_active: bool,
    is_selected: bool,
    contingency_invalid: bool,
    find_match: bool,
    find_active: bool,
}

fn paint_mixed_type_cell_indicator(ui: &Ui, cell_rect: Rect, clipped: Rect, tokens: &Tokens) {
    if clipped.width() < 8.0 || clipped.height() < 6.0 {
        return;
    }
    let bar = Rect::from_min_max(
        pos2(cell_rect.left(), cell_rect.top() + 1.0),
        pos2(cell_rect.left() + 2.5, (cell_rect.bottom() - 1.0).max(cell_rect.top() + 2.0)),
    );
    ui.painter().with_clip_rect(clipped).rect_filled(bar, 0.0, tokens.warning);
}

fn render_single_multi_data_cell(
    body_ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    cell: MultiDataCellDraw,
    dbuf: &mut MultiBodyDrawBuffers<'_>,
    drag_outcome: &GridDragOutcome,
) -> bool {
    let app = mctx.app;
    let ds = mctx.ds;
    let coord = cell.coord;
    let editing_this = fstate.state.inline_edit.as_ref().is_some_and(|e| e.target == GridInlineEditTarget::Cell(coord));
    if editing_this {
        return true;
    }
    let cell_opt = ds.archetype.data_cell(CellCoord::from(coord));
    let mv_var =
        if dbuf.is_mv { if let TableArchetype::MultipleVariables(mv) = &ds.archetype { mv.variables.get(coord.col) } else { None } } else { None };
    let mv_is_calc = mv_var.is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. }));
    let eff_decimals = effective_column_display_decimals(ds, false, coord.col, dbuf.table_decimals);
    dbuf.text_buf.clear();
    if let Some(c) = cell_opt {
        if mv_is_calc && eff_decimals.is_none() {
            format_calc_cell_auto_into(c, &app.locale_preset, dbuf.text_buf);
        } else {
            format_cell_into_with_decimals(c, &app.locale_preset, eff_decimals, dbuf.text_buf);
        }
    }
    let mv_is_cat_or_lbl = mv_var.is_some_and(|v| matches!(v.role, VariableRole::Categorical | VariableRole::Label));
    let linked = if dbuf.has_links { linked_region_for_cell_subcol(ds, coord.row, coord.col, coord.subcol) } else { None };
    let is_active = fstate.aux.selected_x_cell.is_none() && dbuf.sel.active == Some(coord);
    let is_selected = is_active || (fstate.aux.selected_x_cell.is_none() && dbuf.sel.contains(coord, cell.flat_data_col));
    let find_active = fstate.state.active_find_matches.as_ref().is_some_and(|h| h.active_cell == Some(coord));
    let find_match = find_active || fstate.state.active_find_matches.as_ref().is_some_and(|h| h.matching_cells.contains(&coord));
    let excluded = cell_opt.is_some_and(|c| c.excluded);
    let mixed_type_text = !mv_is_cat_or_lbl && !excluded && cell_opt.is_some_and(|c| matches!(&c.value, CellValue::Text(s) if !s.trim().is_empty()));
    let mut flags = MultiCellFlags {
        cell_opt,
        excluded,
        mixed_type_text,
        elided: false,
        mv_is_cat_or_lbl,
        mv_is_calc,
        linked,
        editable: !dbuf.blocked && !ds.frozen && !mv_is_calc,
        is_active,
        is_selected,
        contingency_invalid: dbuf.is_cont && is_invalid_contingency_cell(cell_opt),
        find_match,
        find_active,
    };

    flags.elided = paint_single_multi_data_cell(body_ui, mctx, cell, dbuf, &flags);

    dbuf.id_buf.clear();
    let _ = write!(dbuf.id_buf, "grid.cell.{}.{}.{}", coord.row, coord.col, coord.subcol);
    let resp = body_ui.interact(
        cell.clipped,
        body_ui.make_persistent_id(&*dbuf.id_buf),
        if dbuf.blocked { Sense::hover() } else { Sense::click_and_drag() },
    );
    dbuf.acc_buf.clear();
    if dbuf.text_buf.is_empty() {
        let _ = write!(dbuf.acc_buf, "R{}C{}", coord.row + 1, coord.col + 1);
    } else {
        let _ = write!(dbuf.acc_buf, "R{}C{} {}", coord.row + 1, coord.col + 1, dbuf.text_buf);
    }
    let acc_owned = if flags.elided && !dbuf.text_buf.is_empty() { dbuf.text_buf.clone() } else { dbuf.acc_buf.clone() };
    let acc_enabled = flags.editable || flags.mv_is_calc;
    resp.widget_info(move || WidgetInfo::labeled(egui::Role::Cell, acc_enabled, acc_owned.clone()));
    body_ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_row_index(mctx.a11y.header_row_count + coord.row);
        node.set_column_index(mctx.a11y.data_col_offset + mctx.geom.x_subcols + cell.flat_data_col);
    });

    handle_multi_data_cell_interactions(body_ui, mctx, fstate, MultiCellHit { coord, resp: &resp }, dbuf, &flags, drag_outcome)
}

fn paint_single_multi_data_cell(
    body_ui: &Ui,
    mctx: &MultiGridCtx<'_>,
    cell: MultiDataCellDraw,
    dbuf: &MultiBodyDrawBuffers<'_>,
    flags: &MultiCellFlags<'_>,
) -> bool {
    let ds = mctx.ds;
    let geom = mctx.geom;
    let tokens = mctx.tokens;
    let MultiDataCellDraw { coord, raw_cell_r, clipped, .. } = cell;
    let base_fill = if flags.mv_is_calc {
        tokens.role_fx.linear_multiply(0.06)
    } else if flags.contingency_invalid {
        tokens.link_red.linear_multiply(0.12)
    } else if flags.mixed_type_text {
        tokens.warning_bg
    } else {
        dbuf.base_row_bg
    };
    body_ui.painter().rect_filled(clipped, 0.0, base_fill);
    if flags.is_active {
        let fill = if mctx.pane_focused { tokens.active_bg } else { tokens.selection_unemphasized_bg };
        body_ui.painter().rect_filled(clipped, 0.0, fill);
    } else if flags.is_selected {
        let fill = if mctx.pane_focused { tokens.active_bg.linear_multiply(0.72) } else { tokens.selection_unemphasized_bg };
        body_ui.painter().rect_filled(clipped, 0.0, fill);
    }
    if flags.mixed_type_text && !flags.contingency_invalid {
        paint_mixed_type_cell_indicator(body_ui, raw_cell_r, clipped, tokens);
    }
    if flags.find_match {
        paint_find_highlight(body_ui, clipped, tokens, flags.find_active);
    }
    if let Some(reg) = flags.linked {
        let (_, span_subs) = geom.col_span_flat(coord.col);
        let broken = is_linked_region_broken(mctx.app.document(), reg);
        let lc = if broken { tokens.link_red } else { link_border_color32(reg.spec.source.border_color(), tokens) };
        body_ui.painter().rect_filled(clipped, 0.0, lc.gamma_multiply(0.08));
        paint_linked_perimeter_edges(body_ui, raw_cell_r, clipped, &LinkedEdgePaint { reg, coord, subs_per_col: span_subs, color: lc, broken });
    }
    if flags.excluded {
        paint_exclusion_corner_marker(body_ui, raw_cell_r, clipped, ds, coord, tokens);
    }

    let mut elided = false;
    if !dbuf.text_buf.is_empty() {
        let is_numeric = matches!(flags.cell_opt.map(|c| &c.value), Some(CellValue::Number(_))) && !flags.mv_is_cat_or_lbl;
        let align = if is_numeric { Align::RIGHT } else { Align::LEFT };
        let text_col = if flags.excluded {
            tokens.excluded_cell_text
        } else if flags.contingency_invalid {
            tokens.link_red
        } else if flags.mv_is_calc {
            tokens.role_fx
        } else if flags.mixed_type_text && !flags.is_active && !flags.is_selected {
            tokens.warning
        } else if dbuf.is_surv && cell_is_survival_event(ds, flags.cell_opt) {
            tokens.text_strong
        } else {
            tokens.text_primary
        };
        let (was_elided, _) = render_ellipsized_text_in_layout(
            body_ui,
            raw_cell_r.shrink2(vec2(5.0, 1.0)),
            clipped.shrink2(vec2(5.0, 1.0)),
            dbuf.text_buf,
            multi_text_style(
                if is_numeric { geom.font_num_pt } else { geom.font_small_pt },
                is_numeric,
                text_col,
                align,
                flags.excluded || flags.mv_is_calc,
                flags.excluded,
            ),
        );
        elided = was_elided;
    } else if flags.excluded {
        let _ = render_ellipsized_text(
            body_ui,
            clipped,
            "×",
            CellTextStyle {
                font_id: FontId::proportional(geom.font_small_pt),
                color: tokens.excluded_cell_text,
                align: Align::Center,
                italic: true,
                strike: false,
            },
        );
    }
    elided
}

struct MultiCellHit<'a> {
    coord: GridCellCoord,
    resp: &'a Response,
}

fn handle_multi_data_cell_interactions(
    body_ui: &Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    hit: MultiCellHit<'_>,
    dbuf: &MultiBodyDrawBuffers<'_>,
    flags: &MultiCellFlags<'_>,
    drag_outcome: &GridDragOutcome,
) -> bool {
    let MultiCellHit { coord, resp } = hit;
    let app = mctx.app;
    let ds = mctx.ds;
    if !dbuf.blocked && resp.hovered() {
        let elided_text = (flags.elided && !dbuf.text_buf.is_empty()).then_some(dbuf.text_buf.as_str());
        if let Some(tip) =
            super::super::shared::build_data_cell_tooltip(ds, coord, flags.excluded, flags.contingency_invalid, elided_text, mctx.locale)
        {
            let mut spec = TooltipSpec::new(&tip.title);
            if let Some(body) = tip.summary.as_deref() {
                spec = spec.with_summary(body);
            }
            let _ = show_tooltip_for_control(resp, mctx.tokens, dbuf.text_buf, flags.elided, spec);
        }
    }

    if dbuf.record_meta {
        let inspect_text = if flags.excluded && !dbuf.text_buf.is_empty() { format!("{}*", dbuf.text_buf) } else { dbuf.text_buf.clone() };
        let source_well = ds.plate_well_origin(CellCoord::from(coord));
        let mut cell_val = json!({
            "row": coord.row,
            "col": coord.col,
            "subcol": coord.subcol,
            "text": inspect_text,
            "excluded": flags.excluded,
            "selected": flags.is_selected,
        });
        if let (Some(well), Some(obj)) = (source_well, cell_val.as_object_mut()) {
            obj.insert(String::from("source_well"), json!(well));
        }
        if flags.mixed_type_text
            && let Some(obj) = cell_val.as_object_mut()
        {
            obj.insert(String::from("mixed_type"), json!(true));
        }
        fstate.meta.record_response(
            body_ui,
            resp,
            FrameInspectEntryInput {
                widget_id: dbuf.id_buf,
                role: "gridcell",
                label: dbuf.acc_buf,
                command_id: Some("table.setCell"),
                value: Some(cell_val),
                enabled: flags.editable,
                disabled_reason: if dbuf.blocked {
                    Some("modal dialog is active")
                } else if flags.mv_is_calc {
                    Some("Calculated variable cells are formula-derived (read-only).")
                } else if ds.frozen {
                    Some("sheet is frozen")
                } else {
                    None
                },
                z_layer: ZLayer::Workspace,
                ellipsized: flags.elided,
                full_label: flags.elided.then_some(dbuf.text_buf.as_str()),
            },
        );
    }

    let mut interacted = false;
    if !dbuf.blocked && !drag_outcome.suppress_click_this_frame && resp.clicked() {
        interacted = true;
        if fstate.aux.selected_x_cell.is_some() {
            fstate.aux.clear_x_selection();
            body_ui.ctx().request_repaint();
        }
        fstate.aux.active_role_menu_col = None;
        fstate.state.context_menu = None;
        set_grid_focus_active(body_ui, true);
        let (shift_held, cmd_held) = body_ui.input(|i| (i.modifiers.shift, i.modifiers.command || i.modifiers.mac_cmd || i.modifiers.ctrl));
        if shift_held {
            fstate.intents.push(UiIntent::ExtendGridSelection { sheet_id: Some(ds.id.clone()), coord });
        } else if cmd_held {
            fstate.intents.push(UiIntent::ToggleGridCell { sheet_id: Some(ds.id.clone()), coord });
        } else if drag_outcome.click_already_selected_data != Some(coord)
            && !(app.grid.active_cell_for_sheet(&ds.id) == Some(coord)
                && app.grid.anchor_cell_for_sheet(&ds.id) == Some(coord)
                && app.grid.selected_coords_for_sheet(&ds.id).len() <= 1
                && app.grid.active_x_cell_for_sheet(&ds.id).is_none())
        {
            fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord });
        }
        if is_multi_click_edit(resp) {
            if flags.mv_is_calc {
                fstate.intents.push_ui("ui.table.openFormulaBar", json!({ "sheet_id": ds.id.as_str(), "col": coord.col }));
            } else if let Some(reg) = flags.linked {
                open_link_popover(fstate.state, reg, mctx.locale);
                body_ui.ctx().request_repaint();
            } else if !ds.frozen {
                begin_inline_edit(
                    body_ui,
                    mctx,
                    fstate,
                    GridInlineEditTarget::Cell(coord),
                    initial_edit_text_for_cell(flags.cell_opt, &app.locale_preset),
                );
            }
        }
    }
    if !dbuf.blocked
        && resp.secondary_clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        interacted = true;
        fstate.aux.clear_x_selection();
        let already_selected = app.grid.selection_belongs_to(&ds.id) && flags.is_selected;
        if !already_selected {
            fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord });
        }
        fstate.state.context_menu = Some(ContextMenuState {
            pos,
            kind: GridContextMenuKind::RowCell {
                row: coord.row,
                cell: Some(ContextCellTarget { is_x: false, row: coord.row, col: coord.col, subcol: coord.subcol }),
            },
        });
    }
    interacted
}

fn paint_multi_vertical_hairlines(body_ui: &Ui, origin_x: f32, geom: &MultiGridGeom, vis_all_flat: &Range<usize>, tokens: &Tokens) {
    for flat in vis_all_flat.clone() {
        #[allow(clippy::cast_precision_loss)]
        let x1 = origin_x + ((flat + 1) as f32) * geom.subcol_w;
        if x1 <= geom.body_inner_clip.min.x || x1 >= geom.body_inner_clip.max.x {
            continue;
        }
        let is_group_boundary = if flat + 1 == geom.x_subcols {
            true
        } else if flat >= geom.x_subcols {
            geom.flat_data_to_coord(flat + 1 - geom.x_subcols).is_none_or(|(_, s)| s == 0)
        } else {
            false
        };
        let w = if is_group_boundary { 1.25 } else { 0.75 };
        body_ui.painter().line_segment([pos2(x1, geom.body_inner_clip.min.y), pos2(x1, geom.body_inner_clip.max.y)], Stroke::new(w, tokens.divider));
    }
}

fn is_invalid_contingency_cell(cell: Option<&Cell>) -> bool {
    let Some(c) = cell else { return false };
    match c.value {
        CellValue::Number(v) => !v.is_finite() || v < 0.0 || (v - v.round()).abs() > 1e-6,
        CellValue::Text(ref s) => !s.trim().is_empty(),
        CellValue::Empty => false,
    }
}

fn cell_is_survival_event(ds: &DataSheet, cell: Option<&Cell>) -> bool {
    let TableArchetype::Survival(s) = &ds.archetype else { return false };
    matches!(cell.map(|c| &c.value), Some(CellValue::Number(v)) if (*v - s.event_code as f64).abs() < 1e-6)
}
