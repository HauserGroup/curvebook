//! `Exclude with Reason...` modal renderer.

use curvebook_doc::{SheetCellRange, SheetId};
use curvebook_math::SafeClamp;
use egui::{Align, Context, Key, Layout, Modifiers, RichText, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, ExcludeWithReasonDialogState};
use crate::egui_shell::data_grid::{ResolvedGridSelection, resolve_grid_selection, selected_x_bounds_for_sheet};
use crate::i18n::tr;

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ModalFrameCtx, ModalShellSpec, show_modal_shell};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::state::TransformModalsEguiState;

enum ExcludeReasonTarget {
    XRange { sheet_id: SheetId, r0: usize, r1: usize, s0: usize, s1: usize },
    DataRanges { sheet_id: SheetId, ranges: Vec<SheetCellRange> },
    ExplicitDialogCoords,
}

impl ExcludeReasonTarget {
    fn resolve(app: &UiApp) -> (Option<Self>, usize) {
        let state = &app.canvas_dialogs.exclude_with_reason;
        if let Some(sheet_id) = state.sheet_id.as_ref()
            && let Some(ds) = app.document().data_sheet(sheet_id)
        {
            if let Some((r0, r1, s0, s1)) = selected_x_bounds_for_sheet(app, ds) {
                let count = r1.saturating_sub(r0).saturating_add(1).saturating_mul(s1.saturating_sub(s0).saturating_add(1));
                return (Some(Self::XRange { sheet_id: sheet_id.clone(), r0, r1, s0, s1 }), count);
            }
            if let Some(sel) = resolve_grid_selection(app, ds) {
                match sel {
                    ResolvedGridSelection::Ranges(ranges) if !ranges.is_empty() => {
                        let count = ranges.iter().fold(0usize, |acc, r| {
                            let rows = r.end.row.saturating_sub(r.start.row).saturating_add(1);
                            let cols = r.end.col.saturating_sub(r.start.col).saturating_add(1);
                            let subs = r.end.subcol.saturating_sub(r.start.subcol).saturating_add(1);
                            acc.saturating_add(rows.saturating_mul(cols).saturating_mul(subs))
                        });
                        return (Some(Self::DataRanges { sheet_id: sheet_id.clone(), ranges }), count);
                    }
                    ResolvedGridSelection::Discontiguous(coords) if !coords.is_empty() => {
                        let ranges: Vec<SheetCellRange> = coords.into_iter().map(|c| SheetCellRange::new(c.into(), c.into())).collect();
                        let count = ranges.len();
                        return (Some(Self::DataRanges { sheet_id: sheet_id.clone(), ranges }), count);
                    }
                    _ => {}
                }
            }
        }
        let n = state.coords.len();
        ((n > 0).then_some(Self::ExplicitDialogCoords), n)
    }

    fn push_commit_intents(&self, app: &UiApp, reason_tag: &str, note: &str, intents: &mut PendingUiIntents) {
        let tag = reason_tag.trim();
        let ts = app.canvas_dialogs.exclude_with_reason.timestamp_utc.as_deref().map(str::trim).filter(|s| !s.is_empty());
        match self {
            Self::XRange { sheet_id, r0, r1, s0, s1 } => {
                if r0 == r1 && s0 == s1 {
                    intents.push_engine(
                        "table.excludeCells",
                        json!({ "sheet_id": sheet_id.as_str(), "target": "x", "row": r0, "subcol": s0, "excluded": true }),
                    );
                } else {
                    intents.push_engine(
                        "table.excludeCells",
                        json!({
                            "sheet_id": sheet_id.as_str(),
                            "target": "x",
                            "row_start": r0,
                            "row_end": r1,
                            "subcol_start": s0,
                            "subcol_end": s1,
                            "excluded": true,
                        }),
                    );
                }
                intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
            }
            Self::DataRanges { sheet_id, ranges } => {
                let make_params = |range: &SheetCellRange| -> Value {
                    let mut p = json!({
                        "sheet_id": sheet_id.as_str(),
                        "range": range,
                        "reason_tag": tag,
                        "note": note,
                    });
                    if let (Some(t), Some(obj)) = (ts, p.as_object_mut()) {
                        obj.insert(String::from("timestamp_utc"), Value::String(t.to_owned()));
                    }
                    p
                };
                match ranges.as_slice() {
                    [] => {}
                    [single] => intents.push_engine("table.excludeCellsWithReason", make_params(single)),
                    many => {
                        let commands = many.iter().map(|r| (String::from("table.excludeCellsWithReason"), make_params(r))).collect();
                        intents.push(UiIntent::EngineCommandGroup { commands });
                    }
                }
                intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
            }
            Self::ExplicitDialogCoords => {
                intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
            }
        }
    }
}

/// Render `Exclude with Reason...` modal when `ActiveDialog::ExcludeWithReason` is active.
pub fn render_exclude_with_reason_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut TransformModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. }) {
        state.exclude.session_synced = false;
        state.exclude.synced_tag.clear();
        return ModalCaptureReport::default();
    }

    if !state.exclude.session_synced {
        state.exclude.session_synced = true;
        state.exclude.synced_tag = app.canvas_dialogs.exclude_with_reason.reason_tag.clone();
        state.exclude.reason_draft = app.canvas_dialogs.exclude_with_reason.reason_tag.clone();
        state.exclude.note_draft = app.canvas_dialogs.exclude_with_reason.note.clone();
    }

    let title = tr(tokens.locale, "w6.view.modal.exclude_with_reason");
    let vp = ctx.content_rect();
    let dlg_w = (vp.width() - 24.0).clamp_or_lo(280.0, 460.0);

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let inner_w = (dlg_w - 24.0).max(240.0);
    let mut spec = ModalShellSpec::new(egui::Id::unique("egui_shell_exclude_reason_modal"), "dialog.exclude_with_reason", title);
    spec.min_size = Vec2::new(inner_w, 0.0);
    spec.max_size = Vec2::new(inner_w, 0.0);
    spec.show_close_x = true;
    spec.close_widget_id = Some("dialog.exclude_with_reason.close");
    spec.close_label = Some(tr(tokens.locale, "btn.close"));
    spec.post_header_space = 6.0;

    let (resolved_target, resolved_count) = ExcludeReasonTarget::resolve(app);
    let mut shared = (state, intents);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut shared,
        |_, _, _| {},
        |ui, _w, _h, meta, (state, intents)| {
            ui.set_width(inner_w);
            let n_pts = resolved_count;
            let count_copy = if n_pts == 1 { String::from("Exclude 1 data point") } else { format!("Exclude {n_pts} data points") };
            ui.label(RichText::new(count_copy).color(tokens.text_muted));
            ui.add_space(tokens.metrics.space_xs);
            FormCtx::modal(ui, tokens, meta).section_title("Reason");
            ui.add_space(tokens.metrics.space_xxs);
            let mut preset_clicked = false;
            let preset_items: Vec<RadioItem<'_, &str>> = ExcludeWithReasonDialogState::preset_reason_tags()
                .iter()
                .enumerate()
                .map(|(idx, &tag)| RadioItem::new(format!("exclude.preset.{idx}"), tag, tag))
                .collect();
            if let Some(tag) = FormCtx::modal(ui, tokens, meta).radio_grid(preset_items, |t| app.canvas_dialogs.exclude_with_reason.reason_tag == *t)
            {
                preset_clicked = true;
                state.exclude.reason_draft = tag.to_owned();
                intents.push(UiIntent::SetExcludeWithReason { reason_tag: Some(tag.to_owned()), note: None });
            }

            ui.add_space(tokens.metrics.space_xs);
            let min_h = tokens.metrics.min_hit_target_pt;
            ui.horizontal_wrapped(|row| {
                let reason_lbl = row.label("Custom reason:");
                let reason_id = egui::Id::unique("exclude.reason_tag.input");
                if !preset_clicked
                    && !row.ctx().memory(|m| m.has_focus(reason_id))
                    && state.exclude.reason_draft != app.canvas_dialogs.exclude_with_reason.reason_tag
                {
                    state.exclude.reason_draft = app.canvas_dialogs.exclude_with_reason.reason_tag.clone();
                }
                let tr_box = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add_sized(
                        Vec2::new(180.0, min_h),
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut state.exclude.reason_draft)
                            .id(reason_id)
                            .hint_text(RichText::new("Reason").color(tokens.text_muted)),
                    )
                })
                .labelled_by(reason_lbl.id);
                FormCtx::modal(row, tokens, meta).record_modal(
                    &tr_box,
                    "exclude.reason_tag",
                    "textbox",
                    "Reason",
                    Some(state.exclude.reason_draft.clone()),
                    true,
                );
                if tr_box.changed() {
                    intents.push(UiIntent::SetExcludeWithReason { reason_tag: Some(state.exclude.reason_draft.clone()), note: None });
                }
            });
            ui.add_space(tokens.metrics.space_xs);
            let note_lbl = ui.label("Note (optional)");
            let note_id = egui::Id::unique("exclude.note.input");
            if !ui.ctx().memory(|m| m.has_focus(note_id)) && state.exclude.note_draft != app.canvas_dialogs.exclude_with_reason.note {
                state.exclude.note_draft = app.canvas_dialogs.exclude_with_reason.note.clone();
            }
            let nr = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
                ui.add(
                    crate::egui_shell::ui_kit::multiline_text_edit(&mut state.exclude.note_draft)
                        .id(note_id)
                        .hint_text(RichText::new("Optional note").color(tokens.text_muted))
                        .desired_rows(2)
                        .desired_width((dlg_w - 44.0).max(160.0)),
                )
            })
            .labelled_by(note_lbl.id);
            FormCtx::modal(ui, tokens, meta).record_modal(
                &nr,
                "exclude.note",
                "textbox",
                "Note (optional)",
                Some(state.exclude.note_draft.clone()),
                true,
            );
            if nr.changed() {
                intents.push(UiIntent::SetExcludeWithReason { reason_tag: None, note: Some(state.exclude.note_draft.clone()) });
            }

            ui.add_space(tokens.metrics.space_md);
            ui.separator();
            ui.add_space(tokens.metrics.space_xs);
            ui.allocate_ui_with_layout(egui::Vec2::new(inner_w, tokens.metrics.min_hit_target_pt), Layout::right_to_left(Align::Center), |rhs| {
                let ok_lbl = "Exclude";
                let can_ok = !state.exclude.reason_draft.trim().is_empty() && resolved_target.is_some();
                let (ok_resp, ok_clicked) = crate::egui_shell::ui_kit::primary_button(
                    rhs,
                    tokens,
                    None,
                    crate::egui_shell::ui_kit::ButtonSpec::new(ok_lbl).with_enabled(can_ok),
                );
                if let Some(r) = ok_resp.as_ref() {
                    FormCtx::modal(rhs, tokens, meta).record_modal(r, "modal.ok", "button", ok_lbl, None, can_ok);
                }
                if ok_clicked && let Some(target) = resolved_target.as_ref() {
                    let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(rhs.ctx());
                    target.push_commit_intents(app, &state.exclude.reason_draft, &state.exclude.note_draft, intents);
                }

                let cancel_lbl = tr(tokens.locale, "btn.cancel");
                let (cancel_resp, cancel_clicked) =
                    crate::egui_shell::ui_kit::secondary_button(rhs, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(cancel_lbl));
                if let Some(r) = cancel_resp.as_ref() {
                    FormCtx::modal(rhs, tokens, meta).record_modal(r, "modal.cancel", "button", cancel_lbl, None, true);
                }
                if cancel_clicked {
                    let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(rhs.ctx());
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            });
        },
        |_, _, _| {},
    );

    let (state, intents) = shared;
    if out.close_x_clicked {
        let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }
    if super::super::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents) {
        let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
    }
    let can_ok = !state.exclude.reason_draft.trim().is_empty() && resolved_target.is_some();
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if can_ok && let Some(target) = resolved_target.as_ref() {
        let cmd_enter = crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::COMMAND, Key::Enter)
            || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::Enter)
            || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::MAC_CMD, Key::Enter);
        let plain_enter =
            crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, !wants_kb_before && !ctx.egui_wants_keyboard_input(), Modifiers::NONE, Key::Enter);
        if cmd_enter || plain_enter {
            let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
            target.push_commit_intents(app, &state.exclude.reason_draft, &state.exclude.note_draft, intents);
        }
    }
    out.capture
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, TableArchetype};
    use curvebook_engine::Session;
    use curvebook_tools::GridCellCoord;

    use super::*;

    #[test]
    fn exclude_reason_handles_over_4096_cells_and_x_selection_cb1830() {
        let mut doc = ProjectDocument::default();
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5_000).expect("col");
        doc.add_data_sheet(DataSheet::new("ds-big", "Big", TableArchetype::Column(col)).expect("ds")).expect("add");
        doc.select_in_navigator(&SheetId::new("ds-big")).expect("sel");
        let mut app = UiApp::from_session(Session::from_document(doc));
        let sid = SheetId::new("ds-big");
        let ds = app.document().data_sheet(&sid).expect("ds").clone();
        app.grid.select_single_for_sheet(&sid, GridCellCoord::new(0, 0, 0));
        app.grid.extend_shift_range(&ds, GridCellCoord::new(4_999, 0, 0));

        app.canvas_dialogs.exclude_with_reason.sheet_id = Some(sid.clone());
        let (target_opt, cell_count) = ExcludeReasonTarget::resolve(&app);
        let target = target_opt.expect("target");
        assert_eq!(cell_count, 5_000, "exclude reason must not cap at 4096 cells");
        let mut intents = PendingUiIntents::new();
        target.push_commit_intents(&app, "Outlier", "instrument spike", &mut intents);
        assert!(
            intents.intents().iter().any(|it| matches!(it, UiIntent::EngineCommand { command_id, params } if command_id == "table.excludeCellsWithReason" && params["range"]["end"]["row"] == 4_999)),
            "expected uncapped range commit intent, got {:?}",
            intents.intents()
        );

        // X-column selection also resolves and emits `table.excludeCells` with `"target": "x"`.
        let mut xy_app = UiApp::new();
        xy_app.execute_command("sheet.createData", json!({ "sheet_id": "xy-1", "kind": "xy", "cols": 1, "rows": 3 })).expect("xy");
        xy_app.execute_command("sheet.select", json!({ "sheet_id": "xy-1" })).expect("sel xy");
        let x_target = ExcludeReasonTarget::XRange { sheet_id: SheetId::new("xy-1"), r0: 0, r1: 1, s0: 0, s1: 0 };
        let mut x_intents = PendingUiIntents::new();
        x_target.push_commit_intents(&xy_app, "Outlier", "bad timepoint", &mut x_intents);
        assert!(
            x_intents.intents().iter().any(|it| matches!(it, UiIntent::EngineCommand { command_id, params } if command_id == "table.excludeCells" && params["target"] == "x" && params["row_end"] == 1)),
            "expected X exclusion intent, got {:?}",
            x_intents.intents()
        );

        // F16: when Y-cell is selected in app.grid, ExcludeReasonTarget resolves Y-cell even if
        // another pane previously cached X-selection aux state for the same XY sheet.
        xy_app.grid.select_single_for_sheet(&SheetId::new("xy-1"), GridCellCoord::new(2, 0, 0));
        xy_app.canvas_dialogs.exclude_with_reason.sheet_id = Some(SheetId::new("xy-1"));
        let (y_target, y_count) = ExcludeReasonTarget::resolve(&xy_app);
        assert_eq!(y_count, 1);
        let mut y_intents = PendingUiIntents::new();
        y_target.expect("y target").push_commit_intents(&xy_app, "Outlier", "y cell", &mut y_intents);
        assert!(
            y_intents.intents().iter().any(|it| matches!(it, UiIntent::EngineCommand { command_id, params } if command_id == "table.excludeCellsWithReason" && params["range"]["start"]["row"] == 2)),
            "F16: expected Y-cell exclusion at row 2, got {:?}",
            y_intents.intents()
        );
    }
}
