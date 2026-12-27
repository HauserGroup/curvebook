//! Unified buffered single-commit inline text editors and commit intent dispatch for all 8 data
//! grid archetypes.

use curvebook_doc::{DataSheet, SheetId};
use curvebook_tools::GridCellCoord;
use egui::{CornerRadius, FontFamily, FontId, Id, Key, Modifiers, Rect, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::inspect::ZLayer;

use super::super::{FrameInspectEntryInput, PendingUiIntents, UiIntent};
use super::shared::{
    MultiGridAuxState, MultiGridCtx, MultiGridFrameState, MultiGridGeom, ParsedInlineCell, initial_edit_text_for_cell,
    parse_inline_cell_with_exclusion, pending_commit_key, pressed_key_event_modifiers, push_select_x_if_needed, record_meta_if_enabled,
};
use super::shortcuts::{extract_multiline_or_tab_x_input, push_x_cell_text_paste_intents, step_cell_horiz};
use super::{ColumnGridEguiState, DataGridScrollTarget, GridInlineEditBuffer, GridInlineEditTarget};

/// Commit any currently open inline edit on `fstate` before replacing it so a scrolled-away or
/// interrupted edit never silently drops its draft (`CB-1825`).
pub(super) fn flush_open_inline_edits(mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>) {
    if let Some(prev) = fstate.state.inline_edit.take() {
        commit_and_remember_draft(mctx, fstate, &prev);
    }
}

/// Emit the commit for `edit` and keep its draft, so a host that refuses the commit can reopen the
/// editor with exactly what the user typed.
fn commit_and_remember_draft(mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>, edit: &GridInlineEditBuffer) {
    commit_standard_inline_edit_with_aux(mctx.app, mctx.ds, Some(fstate.aux), edit.target, edit.draft.clone(), fstate.intents);
    fstate.state.last_committed_edit = Some(edit.clone());
    fstate.state.last_commit_off_screen = false;
}

/// Scroll position that shows the edited cell or title, or `None` when no scrolling can show it.
fn scroll_target_for_standard(geom: &MultiGridGeom, scroll_offset: Vec2, target: &GridInlineEditTarget) -> Option<DataGridScrollTarget> {
    const X_COL: usize = crate::egui_shell::sheet_find_bar::X_OR_TIME_COL_SENTINEL;
    match *target {
        GridInlineEditTarget::Cell(c) => (c.row < geom.row_count && c.col < geom.col_count).then_some(DataGridScrollTarget::Cell(c)),
        GridInlineEditTarget::ColumnTitle { col } => (col < geom.col_count).then_some(DataGridScrollTarget::ColumnTitle { col }),
        GridInlineEditTarget::RowTitle { row } => (row < geom.row_count && geom.row_title_w > 0.0).then_some(DataGridScrollTarget::RowTitle { row }),
        GridInlineEditTarget::XCell { row, subcol } => {
            (row < geom.row_count && subcol < geom.x_subcols).then_some(DataGridScrollTarget::Cell(GridCellCoord::new(row, X_COL, subcol)))
        }
        GridInlineEditTarget::XTitle { subcol } => (subcol < geom.x_subcols).then_some(DataGridScrollTarget::ColumnTitle { col: X_COL }),
        GridInlineEditTarget::SubcolumnTitle { col, subcol } => {
            // Name the first fully visible row so that only the horizontal position changes.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let top_row = (scroll_offset.y / geom.row_h).ceil().max(0.0) as usize;
            (col < geom.col_count && geom.h_tier2 > 0.0).then_some(DataGridScrollTarget::Cell(GridCellCoord::new(top_row, col, subcol)))
        }
        GridInlineEditTarget::RowFactorTitle => None,
    }
}

fn widget_id_for_target(target: &GridInlineEditTarget) -> String {
    match *target {
        GridInlineEditTarget::Cell(c) => format!("grid.cell.{}.{}.{}", c.row, c.col, c.subcol),
        GridInlineEditTarget::ColumnTitle { col } => format!("grid.col_title.{col}"),
        GridInlineEditTarget::RowTitle { row } => format!("grid.row_title.{row}"),
        GridInlineEditTarget::XCell { row, subcol } => format!("grid.xcell.{row}.{subcol}"),
        GridInlineEditTarget::XTitle { subcol } => format!("grid.x_title.{subcol}"),
        GridInlineEditTarget::SubcolumnTitle { col, subcol } => format!("grid.subcol_title.{col}.{subcol}"),
        GridInlineEditTarget::RowFactorTitle => String::from("grid.row_titles.band"),
    }
}

pub(super) fn begin_inline_edit(
    ui: &Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    target: GridInlineEditTarget,
    initial: String,
) {
    // Forget older commits, but not the one made here for an editor this edit replaces.
    fstate.state.last_committed_edit = None;
    flush_open_inline_edits(mctx, fstate);
    let scroll_offset = fstate.state.scroll_offset_pt;
    if !rect_for_standard_target(mctx.geom, scroll_offset, &target).is_some_and(|r| r.is_positive())
        && let Some(scroll_to) = scroll_target_for_standard(mctx.geom, scroll_offset, &target)
    {
        fstate.state.scroll_to_target(scroll_to);
    }
    fstate.state.inline_edit = Some(GridInlineEditBuffer { sheet_id: mctx.ds.id.clone(), target, draft: initial, focused_once: false });
    ui.ctx().request_repaint();
}

/// Extract any open data-grid inline edit (Y-cell, X-cell, column/row/X/subcolumn/row-factor
/// title) into pending intents and close the editor cleanly (`CB-1831`).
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
    let views = &mut app.egui_views;
    let mut edits = views.column_grid.take_open_and_kept_edits();
    edits.extend(views.center_stage.secondary_column_grid.take_open_and_kept_edits());
    for edit in edits {
        if let Some(egui_ctx) = ctx {
            egui_ctx.data_mut(|d| d.remove::<PendingCommit>(pending_commit_key(&edit.sheet_id)));
        }
        commit_edit_to_own_table(app, &edit, &mut intents);
    }
    intents
}

/// Emit the commit of `edit` for the table it was opened in. A table that no longer exists takes no commit.
fn commit_edit_to_own_table(app: &UiApp, edit: &GridInlineEditBuffer, intents: &mut PendingUiIntents) {
    if let Some(ds) = app.document().data_sheet(&edit.sheet_id) {
        commit_standard_inline_edit(app, ds, edit.target, edit.draft.clone(), intents);
    }
}

impl ColumnGridEguiState {
    /// Kept edits first, then the open one, so the newest entry for a cell is committed last.
    fn take_open_and_kept_edits(&mut self) -> Vec<GridInlineEditBuffer> {
        let mut edits = std::mem::take(&mut self.kept_edits);
        edits.extend(self.inline_edit.take());
        edits
    }

    /// Commit and close the open editor, if any.
    pub(in crate::egui_shell) fn commit_open_edit(&mut self, app: &UiApp, intents: &mut PendingUiIntents) {
        if let Some(edit) = self.inline_edit.take() {
            commit_edit_to_own_table(app, &edit, intents);
            self.last_committed_edit = Some(edit);
            self.last_commit_off_screen = false;
        }
    }

    /// Match the editor to `shown`, the table this pane draws (`None` when it draws no table): an edit
    /// of any other table is committed to its own table, and an edit kept for `shown` reopens.
    pub(in crate::egui_shell) fn sync_edit_to_shown_table(&mut self, app: &UiApp, shown: Option<&SheetId>, intents: &mut PendingUiIntents) {
        if self.inline_edit.as_ref().is_some_and(|e| Some(&e.sheet_id) != shown) {
            self.commit_open_edit(app, intents);
            self.last_commit_off_screen = true;
        }
        if self.inline_edit.is_none()
            && let Some(pos) = self.kept_edits.iter().position(|e| Some(&e.sheet_id) == shown)
        {
            self.inline_edit = Some(self.kept_edits.remove(pos));
        }
    }

    /// Bring back the edit that was open `before_frame` after the host refused its commit: in its editor,
    /// or among [`Self::kept_edits`] when its table left the pane or another editor has opened since.
    /// The draft is the one committed during the frame when the grid recorded it.
    pub fn restore_blocked_edit(&mut self, before_frame: Option<GridInlineEditBuffer>) -> bool {
        let committed = self.last_committed_edit.take();
        let off_screen = std::mem::take(&mut self.last_commit_off_screen);
        let Some(mut edit) = before_frame else { return false };
        let committed = committed.filter(|c| c.target == edit.target && c.sheet_id == edit.sheet_id);
        if self.inline_edit.is_some() && committed.is_none() {
            return false;
        }
        if let Some(committed) = committed {
            edit.draft = committed.draft;
        }
        edit.focused_once = false;
        if off_screen || self.inline_edit.is_some() {
            self.kept_edits.retain(|e| e.target != edit.target || e.sheet_id != edit.sheet_id);
            self.kept_edits.push(edit);
        } else {
            self.inline_edit = Some(edit);
        }
        true
    }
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

/// Commit requested in a layout pass that egui then discarded. The repeated pass sees no key events,
/// so the Enter or Tab that moves the selection is carried over with it.
#[derive(Debug, Clone, Copy, Default)]
struct PendingCommit {
    enter: Option<Modifiers>,
    tab: Option<Modifiers>,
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
        ui.data_mut(|d| d.remove::<PendingCommit>(spec.pending_key));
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
    let carried = ui.data(|d| d.get_temp::<PendingCommit>(spec.pending_key));
    if carried.is_some() || enter.is_some() || tab.is_some() || lost {
        if enter.is_some() {
            let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::Enter);
            let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::SHIFT, Key::Enter);
        } else if tab.is_some() {
            let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::Tab);
            let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::SHIFT, Key::Tab);
        }
        let PendingCommit { enter: carried_enter, tab: carried_tab } = carried.unwrap_or_default();
        let (enter, tab) = (enter.or(carried_enter), tab.or(carried_tab));
        let retry_discard = ui.ctx().will_discard();
        if retry_discard {
            crate::egui_shell::insert_temp_gc(ui.ctx(), spec.pending_key, PendingCommit { enter, tab });
        } else {
            ui.data_mut(|d| d.remove::<PendingCommit>(spec.pending_key));
            ui.memory_mut(|m| m.surrender_focus(spec.te_id));
            ui.ctx().request_repaint();
        }
        return InlineEditOutcome::Commit { enter, tab, retry_discard };
    }
    InlineEditOutcome::KeepOpen
}

fn render_standard_inline_editor(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>, scroll_offset: Vec2) -> bool {
    let Some(mut edit) = fstate.state.inline_edit.take() else { return false };
    let wid = widget_id_for_target(&edit.target);
    let te_id = ui.make_persistent_id(("multi_std_inline", mctx.ds.id.as_str(), &wid));
    let pending_key = pending_commit_key(&mctx.ds.id);
    let rect_opt = rect_for_standard_target(mctx.geom, scroll_offset, &edit.target);
    let Some(rect) = rect_opt.filter(|r| r.is_positive()) else {
        if ui.ctx().will_discard() {
            fstate.state.inline_edit = Some(edit);
        } else if !edit.focused_once
            && let Some(scroll_to) = scroll_target_for_standard(mctx.geom, scroll_offset, &edit.target)
        {
            // The user has not seen this editor yet: bring it into view instead of committing the
            // first keystroke on its own.
            fstate.state.scroll_to_target(scroll_to);
            fstate.state.inline_edit = Some(edit);
            ui.ctx().request_repaint();
        } else {
            // Commit and close when the edited cell scrolls out of view so it neither blocks grid
            // shortcuts nor loses its draft when another cell is edited (`CB-1825`).
            commit_and_remember_draft(mctx, fstate, &edit);
            ui.data_mut(|d| d.remove::<PendingCommit>(pending_key));
            ui.memory_mut(|m| m.surrender_focus(te_id));
            ui.ctx().request_repaint();
        }
        return false;
    };
    let first_frame = !edit.focused_once;
    if matches!(edit.target, GridInlineEditTarget::XCell { .. })
        && (!first_frame || ui.memory(|m| m.has_focus(te_id)))
        && let Some(multi_text) = extract_multiline_or_tab_x_input(ui, mctx.app)
    {
        edit.draft = multi_text;
        commit_and_remember_draft(mctx, fstate, &edit);
        ui.data_mut(|d| d.remove::<PendingCommit>(pending_key));
        return true;
    }
    let uses_aux_loss_guard = matches!(
        edit.target,
        GridInlineEditTarget::XCell { .. }
            | GridInlineEditTarget::XTitle { .. }
            | GridInlineEditTarget::SubcolumnTitle { .. }
            | GridInlineEditTarget::RowFactorTitle
    );
    let suppress_loss_commit = if uses_aux_loss_guard {
        if first_frame {
            fstate.aux.suppress_loss_commit_once = true;
            true
        } else {
            std::mem::take(&mut fstate.aux.suppress_loss_commit_once)
        }
    } else {
        false
    };
    edit.focused_once = true;
    let spec = InlineEditShellSpec {
        rect,
        widget_id: &wid,
        te_id,
        pending_key,
        is_cell: matches!(edit.target, GridInlineEditTarget::Cell(_) | GridInlineEditTarget::XCell { .. }),
        first_frame,
        suppress_loss_commit,
    };
    match run_inline_editor_shell(ui, mctx, fstate, spec, &mut edit.draft) {
        InlineEditOutcome::Cancel => true,
        InlineEditOutcome::Commit { enter, tab, retry_discard } => {
            if retry_discard {
                fstate.state.inline_edit = Some(edit);
                return false;
            }
            commit_and_remember_draft(mctx, fstate, &edit);
            match edit.target {
                GridInlineEditTarget::Cell(coord) => {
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
                GridInlineEditTarget::XCell { row, subcol } => {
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
                GridInlineEditTarget::ColumnTitle { .. }
                | GridInlineEditTarget::RowTitle { .. }
                | GridInlineEditTarget::XTitle { .. }
                | GridInlineEditTarget::SubcolumnTitle { .. }
                | GridInlineEditTarget::RowFactorTitle => {}
            }
            enter.is_some() || tab.is_some()
        }
        InlineEditOutcome::KeepOpen => {
            fstate.state.inline_edit = Some(edit);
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
        GridInlineEditTarget::XCell { row, subcol } => {
            #[allow(clippy::cast_precision_loss)]
            let x0 = geom.body_rect.min.x + (subcol as f32) * geom.subcol_w - scroll_offset.x;
            #[allow(clippy::cast_precision_loss)]
            let y0 = geom.body_rect.min.y + (row as f32) * geom.row_h - scroll_offset.y;
            Some(Rect::from_min_size(pos2(x0, y0), vec2(geom.subcol_w, geom.row_h)).intersect(geom.body_inner_clip))
        }
        GridInlineEditTarget::XTitle { subcol } => {
            #[allow(clippy::cast_precision_loss)]
            let x0 = geom.col_header_rect.min.x + (subcol as f32) * geom.subcol_w - scroll_offset.x;
            let y0 = geom.col_header_rect.min.y;
            Some(Rect::from_min_size(pos2(x0, y0), vec2(geom.subcol_w, geom.h_tier1)).intersect(geom.col_header_rect))
        }
        GridInlineEditTarget::SubcolumnTitle { col, subcol } => {
            if geom.h_tier2 <= 0.0 {
                return None;
            }
            let flat = geom.coord_to_flat_all(false, col, subcol);
            #[allow(clippy::cast_precision_loss)]
            let x0 = geom.col_header_rect.min.x + (flat as f32) * geom.subcol_w - scroll_offset.x;
            let y0 = geom.col_header_rect.min.y + geom.h_tier1;
            Some(Rect::from_min_size(pos2(x0, y0), vec2(geom.subcol_w, geom.h_tier2)).intersect(geom.col_header_rect))
        }
        GridInlineEditTarget::RowFactorTitle => {
            if geom.row_titles_collapsed {
                return None;
            }
            let cr = geom.corner_rect;
            Some(Rect::from_min_max(pos2(cr.min.x + geom.row_num_w, cr.min.y), pos2(cr.max.x, cr.min.y + geom.h_tier1)))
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
    commit_standard_inline_edit_with_aux(app, ds, None, target, draft, intents);
}

fn commit_standard_inline_edit_with_aux(
    app: &UiApp,
    ds: &DataSheet,
    aux: Option<&mut MultiGridAuxState>,
    target: GridInlineEditTarget,
    draft: String,
    intents: &mut PendingUiIntents,
) {
    match target {
        GridInlineEditTarget::Cell(coord) => {
            let cur_cell = ds.cell(curvebook_doc::CellCoord::new(coord.row, coord.col, coord.subcol));
            if draft == initial_edit_text_for_cell(cur_cell, &app.locale_preset) {
                return;
            }
            let mode = ds.column_parse_mode(coord.col);
            let mut parsed = parse_inline_cell_with_exclusion(app, &draft, mode);
            if mode != curvebook_doc::CellParseMode::Numeric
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
        GridInlineEditTarget::XCell { row, subcol } => {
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
            if let Some(aux) = aux
                && !selecting_y_grid
                && aux.selected_x_cell.is_some()
            {
                aux.set_single_x((row, subcol));
            }
        }
        GridInlineEditTarget::XTitle { .. } => {
            let trimmed = draft.trim();
            if current_x_title(&ds.archetype).is_some_and(|cur| cur.trim() == trimmed) {
                return;
            }
            intents.push_engine("table.setTitles", json!({ "sheet_id": ds.id.as_str(), "x_title": trimmed }));
        }
        GridInlineEditTarget::SubcolumnTitle { col, subcol } => {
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
        GridInlineEditTarget::RowFactorTitle => {
            let trimmed = draft.trim();
            if super::headers::current_row_factor_title(&ds.archetype).is_some_and(|cur| cur.trim() == trimmed) {
                return;
            }
            intents.push_engine("table.setTitles", json!({ "sheet_id": ds.id.as_str(), "row_factor_title": trimmed }));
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
        commit_standard_inline_edit(&app, &ds_xy, GridInlineEditTarget::XTitle { subcol: 0 }, String::from("Time"), &mut intents);
        assert!(intents.is_empty(), "unchanged titles must not emit mutating commands");

        let mut nested = NestedTable::new(1, 2, 2).expect("nested table");
        nested.groups[0].subcolumn_titles = vec![String::from("Mouse A"), String::new()];
        let ds_nest = DataSheet::new("nest-1", "Nested", TableArchetype::Nested(nested)).expect("ds nested");
        commit_standard_inline_edit(
            &app,
            &ds_nest,
            GridInlineEditTarget::SubcolumnTitle { col: 0, subcol: 0 },
            String::from("Mouse A"),
            &mut intents,
        );
        commit_standard_inline_edit(&app, &ds_nest, GridInlineEditTarget::SubcolumnTitle { col: 0, subcol: 1 }, String::from("Unit 2"), &mut intents);
        assert!(intents.is_empty(), "unchanged nested subcolumn titles must not emit mutating commands");

        // Changed titles must still emit their respective commands.
        commit_standard_inline_edit(&app, &ds_xy, GridInlineEditTarget::ColumnTitle { col: 0 }, String::from("Fluorescence"), &mut intents);
        commit_standard_inline_edit(&app, &ds_xy, GridInlineEditTarget::RowTitle { row: 0 }, String::from("Baseline"), &mut intents);
        commit_standard_inline_edit(&app, &ds_xy, GridInlineEditTarget::XTitle { subcol: 0 }, String::from("Minutes"), &mut intents);
        commit_standard_inline_edit(
            &app,
            &ds_nest,
            GridInlineEditTarget::SubcolumnTitle { col: 0, subcol: 0 },
            String::from("Mouse B"),
            &mut intents,
        );
        assert_eq!(intents.intents().len(), 4);
    }

    #[test]
    fn issue_647_blocked_x_cell_and_title_edits_preserve_draft() {
        use curvebook_doc::{GroupedTable, ProjectDocument, SheetId};
        use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};

        use crate::egui_shell::data_grid::{ColumnGridEguiState, ColumnGridRenderContext, render_data_grid_for_sheet};
        use crate::egui_shell::{FrameInspectMeta, Tokens};
        use crate::i18n::LocalePreset;

        fn run_grid_frame(
            ctx: &egui::Context,
            app: &UiApp,
            sheet_id: &SheetId,
            state: &mut ColumnGridEguiState,
            events: Vec<Event>,
        ) -> (FrameInspectMeta, PendingUiIntents) {
            let tokens = Tokens::default();
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::default();
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960.0, 520.0))), events, ..Default::default() };
            let output = ctx.run_ui(raw, |ui| {
                let _ =
                    render_data_grid_for_sheet(ui, app, Some(sheet_id), state, ColumnGridRenderContext::new(&tokens, false), &mut meta, &mut intents);
            });
            output.drop_without_applying_deltas();
            (meta, intents)
        }

        fn click_widget(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId, state: &mut ColumnGridEguiState, widget_id: &str, clicks: usize) {
            let (meta, _) = run_grid_frame(ctx, app, sheet_id, state, vec![]);
            let rect = meta.find_by_widget_id(widget_id).unwrap_or_else(|| panic!("missing grid widget `{widget_id}`")).clipped_rect;
            let pos = rect.center();
            let click_events = vec![
                Event::PointerMoved(pos),
                Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
                Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
            ];
            for _ in 0..clicks {
                let _ = run_grid_frame(ctx, app, sheet_id, state, click_events.clone());
            }
        }

        fn type_and_enter(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId, state: &mut ColumnGridEguiState, draft: &str) -> PendingUiIntents {
            // Focus editor on first frame, select all, then replace text and commit with Enter.
            let _ = run_grid_frame(ctx, app, sheet_id, state, vec![]);
            let _ = run_grid_frame(
                ctx,
                app,
                sheet_id,
                state,
                vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }],
            );
            let _ = run_grid_frame(ctx, app, sheet_id, state, vec![Event::Text(draft.to_owned())]);
            let (_, intents) = run_grid_frame(
                ctx,
                app,
                sheet_id,
                state,
                vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
            );
            intents
        }

        for (locale, preset, x_draft) in [("en", LocalePreset::period_comma("en"), "12.5"), ("de", LocalePreset::comma_semicolon("de"), "12,5")] {
            let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 3).expect("xy table");
            xy.x_title = String::from("Time");
            xy.data_sets[0].title = String::from("Signal");
            let xy_id = SheetId::new("xy-blocked");
            let mut doc = ProjectDocument::new("Blocked Edits").expect("doc");
            doc.add_data_sheet(DataSheet::new(xy_id.clone(), "XY", TableArchetype::Xy(xy)).expect("ds xy")).expect("add xy");

            let mut nested = NestedTable::new(1, 2, 2).expect("nested table");
            nested.groups[0].subcolumn_titles = vec![String::from("Mouse 1"), String::from("Mouse 2")];
            let nest_id = SheetId::new("nest-blocked");
            doc.add_data_sheet(DataSheet::new(nest_id.clone(), "Nested", TableArchetype::Nested(nested)).expect("ds nest")).expect("add nest");

            let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).expect("grouped table");
            grp.row_factor_title = String::from("Condition");
            let grp_id = SheetId::new("grp-blocked");
            doc.add_data_sheet(DataSheet::new(grp_id.clone(), "Grouped", TableArchetype::Grouped(grp)).expect("ds grp")).expect("add grp");

            let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
            app.locale = String::from(locale);
            app.locale_preset = preset;

            // 1. X-cell edit
            {
                let ctx = egui::Context::default();
                let mut state = ColumnGridEguiState::default();
                click_widget(&ctx, &app, &xy_id, &mut state, "grid.xcell.0.0", 2);
                let before_commit = state.inline_edit.clone();
                assert!(before_commit.is_some(), "locale={locale}: X-cell edit must live in ColumnGridEguiState::inline_edit");
                let intents = type_and_enter(&ctx, &app, &xy_id, &mut state, x_draft);
                assert!(
                    intents.intents().iter().any(|i| matches!(i, UiIntent::EngineCommand { command_id, .. } if command_id == "table.setXCells")),
                    "locale={locale}: expected table.setXCells commit"
                );
                let remembered = state.last_committed_edit.clone().expect("X-cell commit must remember draft");
                assert_eq!(remembered.target, before_commit.expect("before").target);
                assert_eq!(remembered.draft, x_draft, "locale={locale}: X-cell draft must match exactly as typed");
            }

            // 2. X-title edit
            {
                let ctx = egui::Context::default();
                let mut state = ColumnGridEguiState::default();
                click_widget(&ctx, &app, &xy_id, &mut state, "grid.x_title.0", 1);
                let before_commit = state.inline_edit.clone();
                assert!(before_commit.is_some(), "locale={locale}: X-title edit must live in ColumnGridEguiState::inline_edit");
                let intents = type_and_enter(&ctx, &app, &xy_id, &mut state, "Minutes");
                assert!(
                    intents.intents().iter().any(|i| matches!(i, UiIntent::EngineCommand { command_id, .. } if command_id == "table.setTitles")),
                    "locale={locale}: expected table.setTitles commit for X-title"
                );
                let remembered = state.last_committed_edit.clone().expect("X-title commit must remember draft");
                assert_eq!(remembered.target, before_commit.expect("before").target);
                assert_eq!(remembered.draft, "Minutes");
            }

            // 3. Subcolumn title edit (Nested table)
            {
                let ctx = egui::Context::default();
                let mut state = ColumnGridEguiState::default();
                click_widget(&ctx, &app, &nest_id, &mut state, "grid.subcol_title.0.0", 1);
                let before_commit = state.inline_edit.clone();
                assert!(before_commit.is_some(), "locale={locale}: SubcolumnTitle edit must live in ColumnGridEguiState::inline_edit");
                let intents = type_and_enter(&ctx, &app, &nest_id, &mut state, "Rep A");
                assert!(
                    intents
                        .intents()
                        .iter()
                        .any(|i| matches!(i, UiIntent::EngineCommand { command_id, .. } if command_id == "table.setSubcolumnTitles")),
                    "locale={locale}: expected table.setSubcolumnTitles commit"
                );
                let remembered = state.last_committed_edit.clone().expect("SubcolumnTitle commit must remember draft");
                assert_eq!(remembered.target, before_commit.expect("before").target);
                assert_eq!(remembered.draft, "Rep A");
            }

            // 4. Row factor title edit (Grouped table)
            {
                let ctx = egui::Context::default();
                let mut state = ColumnGridEguiState::default();
                click_widget(&ctx, &app, &grp_id, &mut state, "grid.row_titles.band", 2);
                let before_commit = state.inline_edit.clone();
                assert!(before_commit.is_some(), "locale={locale}: RowFactorTitle edit must live in ColumnGridEguiState::inline_edit");
                let intents = type_and_enter(&ctx, &app, &grp_id, &mut state, "Dose Group");
                assert!(
                    intents.intents().iter().any(|i| matches!(i, UiIntent::EngineCommand { command_id, .. } if command_id == "table.setTitles")),
                    "locale={locale}: expected table.setTitles commit for RowFactorTitle"
                );
                let remembered = state.last_committed_edit.clone().expect("RowFactorTitle commit must remember draft");
                assert_eq!(remembered.target, before_commit.expect("before").target);
                assert_eq!(remembered.draft, "Dose Group");
            }

            // 5. Column title and Row title edits also keep their drafts in `last_committed_edit`.
            {
                let ctx = egui::Context::default();
                let mut state = ColumnGridEguiState::default();
                click_widget(&ctx, &app, &xy_id, &mut state, "grid.col_title.0", 2);
                let before_commit = state.inline_edit.clone();
                assert!(before_commit.is_some(), "locale={locale}: ColumnTitle edit must live in inline_edit");
                let intents = type_and_enter(&ctx, &app, &xy_id, &mut state, "Fluorescence");
                assert!(intents.intents().iter().any(|i| matches!(i, UiIntent::EngineCommand { command_id, .. } if command_id == "table.setTitles")));
                let remembered = state.last_committed_edit.clone().expect("ColumnTitle commit must remember draft");
                assert_eq!(remembered.target, before_commit.expect("before").target);
                assert_eq!(remembered.draft, "Fluorescence");
            }
        }
    }

    #[test]
    fn enter_and_tab_still_move_the_selection_when_the_commit_pass_is_repeated() {
        for (key, target, expected) in [
            (Key::Enter, GridInlineEditTarget::Cell(GridCellCoord::new(0, 0, 0)), "cell 1,0,0"),
            (Key::Tab, GridInlineEditTarget::Cell(GridCellCoord::new(0, 0, 0)), "cell 0,1,0"),
            (Key::Enter, GridInlineEditTarget::XCell { row: 0, subcol: 0 }, "x 1,0"),
            (Key::Tab, GridInlineEditTarget::XCell { row: 0, subcol: 0 }, "cell 0,0,0"),
        ] {
            for discard in [false, true] {
                let mut doc = curvebook_doc::ProjectDocument::new("Repeat").expect("doc");
                let id = SheetId::new("xy");
                let xy = XyTable::new(SubcolumnMode::Single, 2, 4).expect("xy table");
                doc.add_data_sheet(DataSheet::new(id.clone(), "XY", TableArchetype::Xy(xy)).expect("sheet")).expect("add");
                let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
                let ctx = egui::Context::default();
                let mut state = ColumnGridEguiState {
                    inline_edit: Some(GridInlineEditBuffer { sheet_id: id.clone(), target, draft: String::from("7"), focused_once: false }),
                    ..ColumnGridEguiState::default()
                };
                let mut frame = |events: Vec<egui::Event>, discard: bool| {
                    let mut intents = PendingUiIntents::default();
                    let mut first_pass = true;
                    let raw =
                        egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 400.0))), events, ..Default::default() };
                    let output = ctx.run_ui(raw, |ui| {
                        if std::mem::take(&mut first_pass) && discard {
                            ui.ctx().request_discard("repeat this pass");
                        }
                        let tokens = super::super::super::Tokens::default();
                        let _ = super::super::render_data_grid_for_sheet(
                            ui,
                            &app,
                            Some(&id),
                            &mut state,
                            super::super::ColumnGridRenderContext::new(&tokens, false),
                            &mut super::super::super::FrameInspectMeta::default(),
                            &mut intents,
                        );
                    });
                    output.drop_without_applying_deltas();
                    intents
                };
                for _ in 0..3 {
                    let _ = frame(Vec::new(), false);
                }
                let press = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
                let intents = frame(vec![press], discard);
                let commits = intents.intents().iter().filter(|i| matches!(i, UiIntent::EngineCommand { .. })).count();
                let moved = intents.intents().iter().rev().find_map(|i| match i {
                    UiIntent::SelectGridCell { coord, .. } => Some(format!("cell {},{},{}", coord.row, coord.col, coord.subcol)),
                    UiIntent::SelectXCell { row, subcol, .. } => Some(format!("x {row},{subcol}")),
                    _ => None,
                });
                assert_eq!((commits, moved.as_deref()), (1, Some(expected)), "{key:?} {target:?} discard={discard}");
            }
        }
    }
}
