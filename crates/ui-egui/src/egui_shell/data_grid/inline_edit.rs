//! Unified buffered single-commit inline text editors and commit intent dispatch for all 8 data
//! grid archetypes.

use curvebook_doc::DataSheet;
use curvebook_tools::GridCellCoord;
use egui::{CornerRadius, FontFamily, FontId, Id, Key, Modifiers, Rect, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::inspect::ZLayer;

use super::super::{FrameInspectEntryInput, PendingUiIntents, UiIntent};
use super::shared::{
    AuxInlineTarget, MultiGridAuxState, MultiGridCtx, MultiGridFrameState, MultiGridGeom, ParsedInlineCell, initial_edit_text_for_cell,
    parse_inline_cell_with_exclusion, pending_commit_key, pressed_key_event_modifiers, push_select_x_if_needed, record_meta_if_enabled,
};
use super::shortcuts::{extract_multiline_or_tab_x_input, push_x_cell_text_paste_intents, step_cell_horiz};
use super::{DataGridScrollTarget, GridInlineEditBuffer, GridInlineEditTarget};

/// Commit any currently open standard or auxiliary inline edit on `fstate` before replacing it
/// so a scrolled-away or interrupted edit never silently drops its draft (`CB-1825`).
pub(super) fn flush_open_inline_edits(mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>) {
    if let Some(prev) = fstate.state.inline_edit.take() {
        commit_and_remember_draft(mctx, fstate, &prev);
    }
    if let Some((prev_target, prev_draft, _)) = fstate.aux.aux_edit.take() {
        commit_aux_inline_edit(mctx.app, mctx.ds, fstate.aux, &prev_target, prev_draft, fstate.intents);
    }
}

/// Emit the commit for `edit` and keep its draft, so a host that refuses the commit can reopen the
/// editor with exactly what the user typed.
fn commit_and_remember_draft(mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>, edit: &GridInlineEditBuffer) {
    commit_standard_inline_edit(mctx.app, mctx.ds, edit.target, edit.draft.clone(), fstate.intents);
    fstate.state.last_committed_edit = Some(edit.clone());
}

/// Scroll position that shows the edited cell or title, or `None` when no scrolling can show it.
fn scroll_target_for_standard(geom: &MultiGridGeom, target: &GridInlineEditTarget) -> Option<DataGridScrollTarget> {
    match *target {
        GridInlineEditTarget::Cell(c) => (c.row < geom.row_count && c.col < geom.col_count).then_some(DataGridScrollTarget::Cell(c)),
        GridInlineEditTarget::ColumnTitle { col } => (col < geom.col_count).then_some(DataGridScrollTarget::ColumnTitle { col }),
        GridInlineEditTarget::RowTitle { row } => (row < geom.row_count && geom.row_title_w > 0.0).then_some(DataGridScrollTarget::RowTitle { row }),
    }
}

/// Auxiliary-editor counterpart of [`scroll_target_for_standard`].
fn scroll_target_for_aux(geom: &MultiGridGeom, scroll_offset: Vec2, target: &AuxInlineTarget) -> Option<DataGridScrollTarget> {
    const X_COL: usize = crate::egui_shell::sheet_find_bar::X_OR_TIME_COL_SENTINEL;
    match *target {
        AuxInlineTarget::XCell { row, subcol } => {
            (row < geom.row_count && subcol < geom.x_subcols).then_some(DataGridScrollTarget::Cell(GridCellCoord::new(row, X_COL, subcol)))
        }
        AuxInlineTarget::XTitle { subcol } => (subcol < geom.x_subcols).then_some(DataGridScrollTarget::ColumnTitle { col: X_COL }),
        AuxInlineTarget::SubcolumnTitle { col, subcol } => {
            // Name the first fully visible row so that only the horizontal position changes.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let top_row = (scroll_offset.y / geom.row_h).ceil().max(0.0) as usize;
            (col < geom.col_count && geom.h_tier2 > 0.0).then_some(DataGridScrollTarget::Cell(GridCellCoord::new(top_row, col, subcol)))
        }
    }
}

pub(super) fn begin_inline_edit(
    ui: &Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    target: GridInlineEditTarget,
    initial: String,
) {
    flush_open_inline_edits(mctx, fstate);
    fstate.state.last_committed_edit = None;
    if !rect_for_standard_target(mctx.geom, fstate.state.scroll_offset_pt, &target).is_some_and(|r| r.is_positive())
        && let Some(scroll_to) = scroll_target_for_standard(mctx.geom, &target)
    {
        fstate.state.scroll_to_target(scroll_to);
    }
    fstate.state.inline_edit = Some(GridInlineEditBuffer { target, draft: initial, focused_once: false });
    ui.ctx().request_repaint();
}

pub(super) fn begin_aux_inline_edit(
    ui: &Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    target: AuxInlineTarget,
    initial: String,
) {
    flush_open_inline_edits(mctx, fstate);
    let scroll_offset = fstate.state.scroll_offset_pt;
    if !rect_for_aux_target(mctx.geom, scroll_offset, &target).is_some_and(|r| r.is_positive())
        && let Some(scroll_to) = scroll_target_for_aux(mctx.geom, scroll_offset, &target)
    {
        fstate.state.scroll_to_target(scroll_to);
    }
    fstate.aux.aux_edit = Some((target, initial, true));
    ui.ctx().request_repaint();
}

/// Extract any open standard or auxiliary (`XCell`/`XTitle`/`SubcolumnTitle`) data-grid inline
/// edit into pending intents and close the editor cleanly (`CB-1831`).
pub fn take_active_grid_inline_edit_intents(app: &mut UiApp, ctx: Option<&egui::Context>) -> PendingUiIntents {
    let mut intents = PendingUiIntents::new();
    if app.inline_editor.active {
        let mut editor = std::mem::take(&mut app.inline_editor);
        let commit_intent = editor.take_commit_intent(app);
        app.inline_editor = editor;
        app.grid.tool.editing_buffer = None;
        if let Some(intent) = commit_intent {
            intents.push_engine(intent.command_id, intent.params);
        }
    }
    let Some(ds) = app.document().active_sheet_id.as_ref().and_then(|id| app.document().data_sheet(id)).cloned() else {
        app.egui_views.column_grid.inline_edit = None;
        return intents;
    };
    if let Some(edit) = app.egui_views.column_grid.inline_edit.take() {
        commit_standard_inline_edit(app, &ds, edit.target, edit.draft, &mut intents);
        if let Some(egui_ctx) = ctx {
            egui_ctx.data_mut(|d| d.remove::<bool>(pending_commit_key(&ds.id)));
        }
    }
    if let Some(egui_ctx) = ctx {
        for pane_salt in ["primary", "secondary"] {
            let aux_id = Id::unique(("r15_4_multi_grid_aux", pane_salt, ds.id.as_str()));
            let aux_opt = egui_ctx.data(|d| d.get_temp::<MultiGridAuxState>(aux_id));
            if let Some(mut aux) = aux_opt
                && let Some((target, draft, _)) = aux.aux_edit.take()
            {
                commit_aux_inline_edit(app, &ds, &mut aux, &target, draft, &mut intents);
                egui_ctx.data_mut(|d| {
                    d.remove::<bool>(pending_aux_commit_key(&ds.id));
                    d.insert_temp(aux_id, aux);
                });
            }
        }
    }
    intents
}

fn pending_aux_commit_key(sheet_id: &curvebook_doc::SheetId) -> Id {
    Id::unique(("r15_aux_inline_pending_commit", sheet_id.as_str()))
}

fn put_styled_inline_text_edit(
    ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    rect: Rect,
    te_id: Id,
    draft: &mut String,
    is_numeric_cell: bool,
) -> egui::Response {
    ui.painter().rect_filled(rect, CornerRadius::ZERO, mctx.tokens.input_bg);
    ui.painter().rect_stroke(rect, CornerRadius::ZERO, Stroke::new(2.0, mctx.tokens.focus_ring), StrokeKind::Inside);
    let inner = rect.shrink2(vec2(2.0, 1.0));
    let font_style = if is_numeric_cell {
        super::super::fonts::aligned_numeral_font_id(ui.ctx(), mctx.tokens)
    } else {
        FontId::new(mctx.metrics.font_ui_body_pt, FontFamily::Proportional)
    };
    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
        ui.set_clip_rect(inner);
        ui.add_sized(
            inner.size(),
            super::super::ui_kit::singleline_text_edit(draft)
                .id(te_id)
                .font(font_style)
                .frame(egui::Frame::NONE)
                .clip_text(true)
                .lock_focus(true)
                .desired_width(inner.width()),
        )
    })
    .inner
}

pub(super) fn render_multi_inline_editors(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>, scroll_offset: Vec2) -> bool {
    if mctx.blocked {
        return false;
    }
    if fstate.state.inline_edit.is_some() {
        return render_standard_inline_editor(ui, mctx, fstate, scroll_offset);
    }
    if fstate.aux.aux_edit.is_some() {
        return render_aux_inline_editor(ui, mctx, fstate, scroll_offset);
    }
    false
}

struct InlineEditShellSpec<'a> {
    rect: Rect,
    widget_id: &'a str,
    te_id: Id,
    pending_key: Id,
    is_cell: bool,
    first_frame: bool,
    suppress_loss_commit: bool,
}

enum InlineEditOutcome {
    Cancel,
    Commit { enter: Option<Modifiers>, tab: Option<Modifiers>, retry_discard: bool },
    KeepOpen,
}

fn run_inline_editor_shell(
    ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    spec: InlineEditShellSpec<'_>,
    draft: &mut String,
) -> InlineEditOutcome {
    if !spec.first_frame && pressed_key_event_modifiers(ui, Key::Escape).is_some() {
        let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::Escape);
        ui.data_mut(|d| d.remove::<bool>(spec.pending_key));
        ui.memory_mut(|m| m.surrender_focus(spec.te_id));
        ui.ctx().request_repaint();
        return InlineEditOutcome::Cancel;
    }
    let enter = if spec.first_frame { None } else { pressed_key_event_modifiers(ui, Key::Enter) };
    let tab = if spec.first_frame { None } else { pressed_key_event_modifiers(ui, Key::Tab) };
    if tab.is_some() {
        // Consume Tab/Shift+Tab before `TextEdit` (with `lock_focus(true)`) so it never inserts `\t`.
        let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::Tab);
        let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::SHIFT, Key::Tab);
    }
    let resp = put_styled_inline_text_edit(ui, mctx, spec.rect, spec.te_id, draft, spec.is_cell);
    if spec.first_frame {
        resp.request_focus();
        ui.ctx().request_repaint();
    }
    if !ui.ctx().will_discard() {
        record_meta_if_enabled(
            ui,
            fstate.meta,
            fstate.state.record_inspect_meta,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: "textbox",
                label: draft,
                command_id: None,
                value: Some(serde_json::Value::String(draft.clone())),
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
    let lost = resp.lost_focus() && !spec.first_frame && !spec.suppress_loss_commit;
    let discard_retry = ui.data(|d| d.get_temp::<bool>(spec.pending_key).unwrap_or(false));
    if discard_retry || enter.is_some() || tab.is_some() || lost {
        if enter.is_some() {
            let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::Enter);
            let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::SHIFT, Key::Enter);
        } else if tab.is_some() {
            let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::Tab);
            let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::SHIFT, Key::Tab);
        }
        let retry_discard = ui.ctx().will_discard();
        if retry_discard {
            crate::egui_shell::insert_temp_gc(ui.ctx(), spec.pending_key, true);
        } else {
            ui.data_mut(|d| d.remove::<bool>(spec.pending_key));
            ui.memory_mut(|m| m.surrender_focus(spec.te_id));
            ui.ctx().request_repaint();
        }
        return InlineEditOutcome::Commit { enter, tab, retry_discard };
    }
    InlineEditOutcome::KeepOpen
}

fn render_standard_inline_editor(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>, scroll_offset: Vec2) -> bool {
    let Some(mut edit) = fstate.state.inline_edit.take() else { return false };
    let rect_opt = rect_for_standard_target(mctx.geom, scroll_offset, &edit.target);
    let Some(rect) = rect_opt.filter(|r| r.is_positive()) else {
        if ui.ctx().will_discard() {
            fstate.state.inline_edit = Some(edit);
        } else if !edit.focused_once
            && let Some(scroll_to) = scroll_target_for_standard(mctx.geom, &edit.target)
        {
            // The user has not seen this editor yet: bring it into view instead of committing the
            // first keystroke on its own.
            fstate.state.scroll_to_target(scroll_to);
            fstate.state.inline_edit = Some(edit);
            ui.ctx().request_repaint();
        } else {
            // Commit and close when the edited cell scrolls out of view so it neither blocks grid
            // shortcuts nor loses its draft when another cell is edited (`CB-1825`).
            let wid = match &edit.target {
                GridInlineEditTarget::Cell(c) => format!("grid.cell.{}.{}.{}", c.row, c.col, c.subcol),
                GridInlineEditTarget::ColumnTitle { col } => format!("grid.col_title.{col}"),
                GridInlineEditTarget::RowTitle { row } => format!("grid.row_title.{row}"),
            };
            let te_id = ui.make_persistent_id(("multi_std_inline", mctx.ds.id.as_str(), &wid));
            commit_and_remember_draft(mctx, fstate, &edit);
            ui.data_mut(|d| d.remove::<bool>(pending_commit_key(&mctx.ds.id)));
            ui.memory_mut(|m| m.surrender_focus(te_id));
            ui.ctx().request_repaint();
        }
        return false;
    };
    let wid = match &edit.target {
        GridInlineEditTarget::Cell(c) => format!("grid.cell.{}.{}.{}", c.row, c.col, c.subcol),
        GridInlineEditTarget::ColumnTitle { col } => format!("grid.col_title.{col}"),
        GridInlineEditTarget::RowTitle { row } => format!("grid.row_title.{row}"),
    };
    let first_frame = !edit.focused_once;
    edit.focused_once = true;
    let spec = InlineEditShellSpec {
        rect,
        widget_id: &wid,
        te_id: ui.make_persistent_id(("multi_std_inline", mctx.ds.id.as_str(), &wid)),
        pending_key: pending_commit_key(&mctx.ds.id),
        is_cell: matches!(edit.target, GridInlineEditTarget::Cell(_)),
        first_frame,
        suppress_loss_commit: false,
    };
    match run_inline_editor_shell(ui, mctx, fstate, spec, &mut edit.draft) {
        InlineEditOutcome::Cancel => true,
        InlineEditOutcome::Commit { enter, tab, retry_discard } => {
            commit_and_remember_draft(mctx, fstate, &edit);
            if let GridInlineEditTarget::Cell(coord) = edit.target {
                if let Some(mods) = enter
                    && mctx.geom.row_count > 0
                {
                    let next_row = if mods.shift { coord.row.saturating_sub(1) } else { (coord.row + 1).min(mctx.geom.row_count - 1) };
                    fstate.intents.push(UiIntent::SelectGridCell {
                        sheet_id: Some(mctx.ds.id.clone()),
                        coord: GridCellCoord::new(next_row, coord.col, coord.subcol),
                    });
                } else if let Some(mods) = tab {
                    let (is_x, nc_opt, nx_opt) = step_cell_horiz(mctx.geom, Some(coord), None, mods.shift);
                    if is_x {
                        if let Some((xr, xs)) = nx_opt {
                            fstate.aux.set_single_x((xr, xs));
                            push_select_x_if_needed(mctx.app, &mctx.ds.id, xr, xs, fstate.intents);
                        }
                    } else if let Some(nc) = nc_opt {
                        fstate.aux.clear_x_selection();
                        fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(mctx.ds.id.clone()), coord: nc });
                    }
                }
            }
            if retry_discard {
                fstate.state.inline_edit = Some(edit);
            }
            enter.is_some() || tab.is_some()
        }
        InlineEditOutcome::KeepOpen => {
            fstate.state.inline_edit = Some(edit);
            false
        }
    }
}

fn render_aux_inline_editor(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>, scroll_offset: Vec2) -> bool {
    let Some((target, mut draft, just_focused)) = fstate.aux.aux_edit.take() else { return false };
    let rect_opt = rect_for_aux_target(mctx.geom, scroll_offset, &target);
    let Some(rect) = rect_opt.filter(|r| r.is_positive()) else {
        if ui.ctx().will_discard() {
            fstate.aux.aux_edit = Some((target, draft, just_focused));
        } else if just_focused && let Some(scroll_to) = scroll_target_for_aux(mctx.geom, scroll_offset, &target) {
            fstate.state.scroll_to_target(scroll_to);
            fstate.aux.aux_edit = Some((target, draft, just_focused));
            ui.ctx().request_repaint();
        } else {
            let wid = match &target {
                AuxInlineTarget::XCell { row, subcol } => format!("grid.xcell.{row}.{subcol}"),
                AuxInlineTarget::XTitle { subcol } => format!("grid.x_title.{subcol}"),
                AuxInlineTarget::SubcolumnTitle { col, subcol } => format!("grid.subcol_title.{col}.{subcol}"),
            };
            let te_id = ui.make_persistent_id(("multi_aux_inline", mctx.ds.id.as_str(), &wid));
            commit_aux_inline_edit(mctx.app, mctx.ds, fstate.aux, &target, draft, fstate.intents);
            ui.data_mut(|d| d.remove::<bool>(pending_aux_commit_key(&mctx.ds.id)));
            ui.memory_mut(|m| m.surrender_focus(te_id));
            ui.ctx().request_repaint();
        }
        return false;
    };
    let wid = match &target {
        AuxInlineTarget::XCell { row, subcol } => format!("grid.xcell.{row}.{subcol}"),
        AuxInlineTarget::XTitle { subcol } => format!("grid.x_title.{subcol}"),
        AuxInlineTarget::SubcolumnTitle { col, subcol } => format!("grid.subcol_title.{col}.{subcol}"),
    };
    let te_id = ui.make_persistent_id(("multi_aux_inline", mctx.ds.id.as_str(), &wid));
    let pending_key = pending_aux_commit_key(&mctx.ds.id);
    if matches!(target, AuxInlineTarget::XCell { .. })
        && (!just_focused || ui.memory(|m| m.has_focus(te_id)))
        && let Some(multi_text) = extract_multiline_or_tab_x_input(ui, mctx.app)
    {
        commit_aux_inline_edit(mctx.app, mctx.ds, fstate.aux, &target, multi_text, fstate.intents);
        ui.data_mut(|d| d.remove::<bool>(pending_key));
        return true;
    }
    let suppress_loss_commit = if just_focused {
        fstate.aux.suppress_loss_commit_once = true;
        true
    } else {
        std::mem::take(&mut fstate.aux.suppress_loss_commit_once)
    };
    let spec = InlineEditShellSpec {
        rect,
        widget_id: &wid,
        te_id,
        pending_key,
        is_cell: matches!(target, AuxInlineTarget::XCell { .. }),
        first_frame: just_focused,
        suppress_loss_commit,
    };
    match run_inline_editor_shell(ui, mctx, fstate, spec, &mut draft) {
        InlineEditOutcome::Cancel => true,
        InlineEditOutcome::Commit { enter, tab, retry_discard } => {
            commit_aux_inline_edit(mctx.app, mctx.ds, fstate.aux, &target, draft.clone(), fstate.intents);
            if let AuxInlineTarget::XCell { row, subcol } = target {
                if let Some(mods) = enter
                    && mctx.geom.row_count > 0
                {
                    let next_row = if mods.shift { row.saturating_sub(1) } else { (row + 1).min(mctx.geom.row_count - 1) };
                    fstate.aux.set_single_x((next_row, subcol));
                    push_select_x_if_needed(mctx.app, &mctx.ds.id, next_row, subcol, fstate.intents);
                } else if let Some(mods) = tab {
                    let (is_x, nc_opt, nx_opt) = step_cell_horiz(mctx.geom, None, Some((row, subcol)), mods.shift);
                    if is_x {
                        if let Some((xr, xs)) = nx_opt {
                            fstate.aux.set_single_x((xr, xs));
                            push_select_x_if_needed(mctx.app, &mctx.ds.id, xr, xs, fstate.intents);
                        }
                    } else if let Some(nc) = nc_opt {
                        fstate.aux.clear_x_selection();
                        fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(mctx.ds.id.clone()), coord: nc });
                    }
                } else if fstate.aux.selected_x_cell == Some((row, subcol)) {
                    push_select_x_if_needed(mctx.app, &mctx.ds.id, row, subcol, fstate.intents);
                }
            }
            if retry_discard {
                fstate.aux.aux_edit = Some((target, draft, false));
            }
            enter.is_some() || tab.is_some()
        }
        InlineEditOutcome::KeepOpen => {
            fstate.aux.aux_edit = Some((target, draft, false));
            false
        }
    }
}

fn rect_for_standard_target(geom: &MultiGridGeom, scroll_offset: Vec2, target: &GridInlineEditTarget) -> Option<Rect> {
    match *target {
        GridInlineEditTarget::Cell(coord) => {
            let flat = geom.coord_to_flat_all(false, coord.col, coord.subcol);
            #[allow(clippy::cast_precision_loss)]
            let x0 = geom.body_rect.min.x + (flat as f32) * geom.subcol_w - scroll_offset.x;
            #[allow(clippy::cast_precision_loss)]
            let y0 = geom.body_rect.min.y + (coord.row as f32) * geom.row_h - scroll_offset.y;
            Some(Rect::from_min_size(pos2(x0, y0), vec2(geom.subcol_w, geom.row_h)).intersect(geom.body_inner_clip))
        }
        GridInlineEditTarget::ColumnTitle { col } => {
            let (flat, span) = geom.col_span_flat(col);
            #[allow(clippy::cast_precision_loss)]
            let x0 = geom.col_header_rect.min.x + (flat as f32) * geom.subcol_w - scroll_offset.x;
            #[allow(clippy::cast_precision_loss)]
            let w = (span as f32) * geom.subcol_w;
            let y0 = geom.col_header_rect.min.y;
            Some(Rect::from_min_size(pos2(x0, y0), vec2(w, geom.h_tier1)).intersect(geom.col_header_rect))
        }
        GridInlineEditTarget::RowTitle { row } => {
            #[allow(clippy::cast_precision_loss)]
            let y0 = geom.row_gutter_rect.min.y + (row as f32) * geom.row_h - scroll_offset.y;
            let x0 = geom.row_gutter_rect.min.x + geom.row_num_w;
            Some(Rect::from_min_size(pos2(x0, y0), vec2(geom.row_title_w, geom.row_h)).intersect(geom.row_gutter_rect))
        }
    }
}

fn rect_for_aux_target(geom: &MultiGridGeom, scroll_offset: Vec2, target: &AuxInlineTarget) -> Option<Rect> {
    match *target {
        AuxInlineTarget::XCell { row, subcol } => {
            #[allow(clippy::cast_precision_loss)]
            let x0 = geom.body_rect.min.x + (subcol as f32) * geom.subcol_w - scroll_offset.x;
            #[allow(clippy::cast_precision_loss)]
            let y0 = geom.body_rect.min.y + (row as f32) * geom.row_h - scroll_offset.y;
            Some(Rect::from_min_size(pos2(x0, y0), vec2(geom.subcol_w, geom.row_h)).intersect(geom.body_inner_clip))
        }
        AuxInlineTarget::XTitle { subcol } => {
            #[allow(clippy::cast_precision_loss)]
            let x0 = geom.col_header_rect.min.x + (subcol as f32) * geom.subcol_w - scroll_offset.x;
            let y0 = geom.col_header_rect.min.y;
            Some(Rect::from_min_size(pos2(x0, y0), vec2(geom.subcol_w, geom.h_tier1)).intersect(geom.col_header_rect))
        }
        AuxInlineTarget::SubcolumnTitle { col, subcol } => {
            if geom.h_tier2 <= 0.0 {
                return None;
            }
            let flat = geom.coord_to_flat_all(false, col, subcol);
            #[allow(clippy::cast_precision_loss)]
            let x0 = geom.col_header_rect.min.x + (flat as f32) * geom.subcol_w - scroll_offset.x;
            let y0 = geom.col_header_rect.min.y + geom.h_tier1;
            Some(Rect::from_min_size(pos2(x0, y0), vec2(geom.subcol_w, geom.h_tier2)).intersect(geom.col_header_rect))
        }
    }
}

fn cell_value_matches_parsed(cell: Option<&curvebook_doc::Cell>, parsed: &ParsedInlineCell) -> bool {
    let cur_excluded = cell.is_some_and(|c| c.excluded);
    if cur_excluded != parsed.excluded {
        return false;
    }
    match (cell.map(|c| &c.value), &parsed.value) {
        (None | Some(curvebook_doc::CellValue::Empty), serde_json::Value::Null) => true,
        (Some(curvebook_doc::CellValue::Number(cur)), serde_json::Value::Number(n)) => n.as_f64().is_some_and(|v| v.to_bits() == cur.to_bits()),
        (Some(curvebook_doc::CellValue::Text(cur)), serde_json::Value::String(s)) => cur == s,
        _ => false,
    }
}

fn current_column_title(arch: &curvebook_doc::TableArchetype, col: usize) -> Option<&str> {
    arch.column_title(col)
}

fn current_x_title(arch: &curvebook_doc::TableArchetype) -> Option<&str> {
    match arch {
        curvebook_doc::TableArchetype::Xy(xy) => Some(xy.x_title.as_str()),
        curvebook_doc::TableArchetype::Survival(s) => Some(s.time_title.as_str()),
        _ => None,
    }
}

fn current_subcolumn_title(arch: &curvebook_doc::TableArchetype, col: usize, subcol: usize) -> Option<&str> {
    match arch {
        curvebook_doc::TableArchetype::Nested(t) => t.groups.get(col).and_then(|g| g.subcolumn_titles.get(subcol)).map(String::as_str),
        curvebook_doc::TableArchetype::Xy(t) => t.data_sets.get(col).and_then(|d| d.subcolumn_titles.get(subcol)).map(String::as_str),
        curvebook_doc::TableArchetype::Grouped(t) => t.data_sets.get(col).and_then(|d| d.subcolumn_titles.get(subcol)).map(String::as_str),
        curvebook_doc::TableArchetype::Column(t) => t.data_sets.get(col).and_then(|d| d.subcolumn_titles.get(subcol)).map(String::as_str),
        _ => None,
    }
}

pub fn commit_standard_inline_edit(app: &UiApp, ds: &DataSheet, target: GridInlineEditTarget, draft: String, intents: &mut PendingUiIntents) {
    match target {
        GridInlineEditTarget::Cell(coord) => {
            let cur_cell = ds.cell(curvebook_doc::CellCoord::new(coord.row, coord.col, coord.subcol));
            if draft == initial_edit_text_for_cell(cur_cell, &app.locale_preset) {
                return;
            }
            let mode = ds.column_parse_mode(coord.col);
            let mut parsed = parse_inline_cell_with_exclusion(app, &draft, mode);
            if mode == curvebook_doc::CellParseMode::LiteralText
                && cur_cell.is_some_and(|c| c.excluded)
                && !matches!(parsed.value, serde_json::Value::Null)
            {
                parsed.excluded = true;
            }
            if cell_value_matches_parsed(cur_cell, &parsed) {
                return;
            }
            intents.push_engine(
                "table.setCell",
                json!({
                    "sheet_id": ds.id.as_str(),
                    "row": coord.row,
                    "col": coord.col,
                    "subcol": coord.subcol,
                    "value": parsed.value,
                    "excluded": parsed.excluded,
                    "decimal_separator": app.locale_preset.decimal_separator.to_string(),
                    "parse_asterisk_exclusion": false,
                }),
            );
        }
        GridInlineEditTarget::ColumnTitle { col } => {
            let trimmed = draft.trim();
            if current_column_title(&ds.archetype, col).is_some_and(|cur| {
                cur.trim() == trimmed
                    || (matches!(&ds.archetype, curvebook_doc::TableArchetype::Column(_))
                        && cur.is_empty()
                        && trimmed == curvebook_doc::default_column_label(col))
            }) {
                return;
            }
            intents.push_engine("table.setTitles", json!({ "sheet_id": ds.id.as_str(), "col": col, "title": trimmed }));
        }
        GridInlineEditTarget::RowTitle { row } => {
            let trimmed = draft.trim();
            if super::headers::row_title_at(&ds.archetype, row).trim() == trimmed {
                return;
            }
            intents.push_engine("table.setRowTitles", json!({ "sheet_id": ds.id.as_str(), "row": row, "title": trimmed }));
        }
    }
}

fn commit_aux_inline_edit(
    app: &UiApp,
    ds: &DataSheet,
    aux: &mut MultiGridAuxState,
    target: &AuxInlineTarget,
    draft: String,
    intents: &mut PendingUiIntents,
) {
    match *target {
        AuxInlineTarget::XCell { row, subcol } => {
            if draft.contains('\t') || draft.contains('\n') || draft.contains('\r') {
                push_x_cell_text_paste_intents(app, ds, row, subcol, &draft, intents);
            } else {
                let cur_cell = ds.archetype.x_or_time_cell(row, subcol);
                if draft != initial_edit_text_for_cell(cur_cell, &app.locale_preset) {
                    let parsed = parse_inline_cell_with_exclusion(app, &draft, curvebook_doc::CellParseMode::Numeric);
                    if !cell_value_matches_parsed(cur_cell, &parsed) {
                        intents.push_engine(
                            "table.setXCells",
                            json!({
                                "sheet_id": ds.id.as_str(),
                                "row": row,
                                "subcol": subcol,
                                "value": parsed.value,
                                "excluded": parsed.excluded,
                                "decimal_separator": app.locale_preset.decimal_separator.to_string(),
                                "parse_asterisk_exclusion": false,
                            }),
                        );
                    }
                }
            }
            let selecting_y_grid = intents
                .intents()
                .iter()
                .any(|it| matches!(it, UiIntent::SelectGridCell { .. } | UiIntent::ExtendGridSelection { .. } | UiIntent::ToggleGridCell { .. }));
            if !selecting_y_grid && aux.selected_x_cell.is_some() {
                aux.set_single_x((row, subcol));
            }
        }
        AuxInlineTarget::XTitle { .. } => {
            let trimmed = draft.trim();
            if current_x_title(&ds.archetype).is_some_and(|cur| cur.trim() == trimmed) {
                return;
            }
            intents.push_engine("table.setTitles", json!({ "sheet_id": ds.id.as_str(), "x_title": trimmed }));
        }
        AuxInlineTarget::SubcolumnTitle { col, subcol } => {
            let trimmed = draft.trim();
            let stored = current_subcolumn_title(&ds.archetype, col, subcol).map(str::trim).unwrap_or("");
            if stored == trimmed
                || (matches!(&ds.archetype, curvebook_doc::TableArchetype::Nested(_))
                    && stored.is_empty()
                    && trimmed == format!("Unit {}", subcol + 1))
            {
                return;
            }
            intents.push_engine("table.setSubcolumnTitles", json!({ "sheet_id": ds.id.as_str(), "col": col, "subcol": subcol, "title": trimmed }));
        }
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{DataSheet, NestedTable, SubcolumnMode, TableArchetype, XyTable};

    use super::*;

    #[test]
    fn unchanged_inline_title_edits_emit_no_mutating_intents() {
        let app = UiApp::new();
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy table");
        xy.x_title = String::from("Time");
        xy.data_sets[0].title = String::from("Signal");
        xy.row_titles = vec![String::from("R1"), String::new()];
        let ds_xy = DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).expect("ds xy");

        let mut intents = PendingUiIntents::default();
        commit_standard_inline_edit(&app, &ds_xy, GridInlineEditTarget::ColumnTitle { col: 0 }, String::from(" Signal "), &mut intents);
        commit_standard_inline_edit(&app, &ds_xy, GridInlineEditTarget::RowTitle { row: 0 }, String::from("R1"), &mut intents);
        commit_standard_inline_edit(&app, &ds_xy, GridInlineEditTarget::RowTitle { row: 1 }, String::from("   "), &mut intents);
        let mut aux = MultiGridAuxState::default();
        commit_aux_inline_edit(&app, &ds_xy, &mut aux, &AuxInlineTarget::XTitle { subcol: 0 }, String::from("Time"), &mut intents);
        assert!(intents.is_empty(), "unchanged titles must not emit mutating commands");

        let mut nested = NestedTable::new(1, 2, 2).expect("nested table");
        nested.groups[0].subcolumn_titles = vec![String::from("Mouse A"), String::new()];
        let ds_nest = DataSheet::new("nest-1", "Nested", TableArchetype::Nested(nested)).expect("ds nested");
        commit_aux_inline_edit(
            &app,
            &ds_nest,
            &mut aux,
            &AuxInlineTarget::SubcolumnTitle { col: 0, subcol: 0 },
            String::from("Mouse A"),
            &mut intents,
        );
        commit_aux_inline_edit(
            &app,
            &ds_nest,
            &mut aux,
            &AuxInlineTarget::SubcolumnTitle { col: 0, subcol: 1 },
            String::from("Unit 2"),
            &mut intents,
        );
        assert!(intents.is_empty(), "unchanged nested subcolumn titles must not emit mutating commands");

        // Changed titles must still emit their respective commands.
        commit_standard_inline_edit(&app, &ds_xy, GridInlineEditTarget::ColumnTitle { col: 0 }, String::from("Fluorescence"), &mut intents);
        commit_standard_inline_edit(&app, &ds_xy, GridInlineEditTarget::RowTitle { row: 0 }, String::from("Baseline"), &mut intents);
        commit_aux_inline_edit(&app, &ds_xy, &mut aux, &AuxInlineTarget::XTitle { subcol: 0 }, String::from("Minutes"), &mut intents);
        commit_aux_inline_edit(
            &app,
            &ds_nest,
            &mut aux,
            &AuxInlineTarget::SubcolumnTitle { col: 0, subcol: 0 },
            String::from("Mouse B"),
            &mut intents,
        );
        assert_eq!(intents.intents().len(), 4);
    }
}
