//! Categorical level ordering, drag/button reordering, reference pinning, inline rename/merge,
//! and accessible modal widget recording helpers for [`super::render_manage_variables_modal`].

use curvebook_doc::{CategoricalLevelSummary, LevelOrderKind, LevelOrderSpec};
use egui::{Rect, RichText, Stroke, Ui, vec2};

use crate::i18n::tr;

use super::super::form_ctx::FormCtx;
use super::super::ui_kit::choice_pill;
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::{ManageVarsModalEguiState, ManageVarsSheetCtx};

pub(super) struct MvFieldMeta<'a> {
    pub wid: &'a str,
    pub label: &'a str,
    pub text: &'a str,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
}

pub(super) struct MvBtnMeta<'a> {
    pub wid: &'a str,
    pub label: &'a str,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
}

pub(super) fn record_mv_input(ui: &mut Ui, resp: &egui::Response, tokens: &Tokens, meta: &mut FrameInspectMeta, m: MvFieldMeta<'_>) {
    let ak = m.label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, m.enabled, ak.clone()));
    if !m.enabled
        && let Some(reason) = m.disabled_reason
    {
        let _ = super::super::ui_kit::show_tooltip_with_mode(
            resp,
            tokens,
            super::super::ui_kit::TooltipSpec::new(m.label).with_disabled_reason(reason),
            super::super::ui_kit::TooltipMode::ModalAlwaysOpen,
        );
    }
    let entry = crate::egui_shell::FrameInspectEntryInput::modal(m.wid, "textbox", m.label, Some(m.text.to_owned()), m.enabled);
    FormCtx::modal(ui, tokens, meta).record_modal_entry(
        resp,
        crate::egui_shell::FrameInspectEntryInput { disabled_reason: (!m.enabled).then_some(m.disabled_reason).flatten(), ..entry },
    );
}

pub(super) fn record_mv_btn(ui: &mut Ui, resp: &egui::Response, tokens: &Tokens, meta: &mut FrameInspectMeta, m: MvBtnMeta<'_>) {
    if !m.enabled
        && let Some(reason) = m.disabled_reason
    {
        let _ = super::super::ui_kit::show_tooltip_with_mode(
            resp,
            tokens,
            super::super::ui_kit::TooltipSpec::new(m.label).with_disabled_reason(reason),
            super::super::ui_kit::TooltipMode::ModalAlwaysOpen,
        );
    }
    let entry = crate::egui_shell::FrameInspectEntryInput::modal(m.wid, "button", m.label, None, m.enabled);
    FormCtx::modal(ui, tokens, meta).record_modal_entry(
        resp,
        crate::egui_shell::FrameInspectEntryInput { disabled_reason: (!m.enabled).then_some(m.disabled_reason).flatten(), ..entry },
    );
}

pub(super) fn render_levels_inspector(
    ui: &mut Ui,
    sheet: ManageVarsSheetCtx<'_>,
    levels: &[CategoricalLevelSummary],
    state: &mut ManageVarsModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ManageVarsSheetCtx { ds, col, tokens, .. } = sheet;
    let mut explicit_names: Vec<String> = levels.iter().map(|l| l.level.clone()).collect();
    let sel_idx = state.selected_level.as_ref().and_then(|s| explicit_names.iter().position(|x| x == s));

    let frozen_reason = ds.frozen.then_some("Table is frozen");
    // Toolbar Move Top / Up / Down / End.
    ui.horizontal_wrapped(|bar| {
        let can_up = !ds.frozen && sel_idx.is_some_and(|i| i > 0);
        let can_dn = !ds.frozen && sel_idx.is_some_and(|i| i + 1 < explicit_names.len());
        let up_reason = frozen_reason
            .or_else(|| sel_idx.is_none().then_some("Select a level first"))
            .or_else(|| (!can_up).then_some("Selected level is already at the top"));
        let dn_reason = frozen_reason
            .or_else(|| sel_idx.is_none().then_some("Select a level first"))
            .or_else(|| (!can_dn).then_some("Selected level is already at the bottom"));
        let top_lbl = tr(tokens.locale, "w7.mv.move_to_top");
        let up_lbl = tr(tokens.locale, "w7.mv.move_up");
        let dn_lbl = tr(tokens.locale, "w7.mv.move_down");
        let end_lbl = tr(tokens.locale, "w7.mv.move_to_end");

        for (wid, lbl, en, reason, target_pos) in [
            ("mv_formula.vars.move_top", top_lbl, can_up, up_reason, 0usize),
            ("mv_formula.vars.move_up", up_lbl, can_up, up_reason, sel_idx.unwrap_or(0).saturating_sub(1)),
            ("mv_formula.vars.move_down", dn_lbl, can_dn, dn_reason, (sel_idx.unwrap_or(0) + 1).min(explicit_names.len().saturating_sub(1))),
            ("mv_formula.vars.move_end", end_lbl, can_dn, dn_reason, explicit_names.len().saturating_sub(1)),
        ] {
            let r = choice_pill(bar, tokens, lbl, false, en);
            record_mv_btn(bar, &r, tokens, meta, MvBtnMeta { wid, label: lbl, enabled: en, disabled_reason: reason });
            if r.clicked()
                && let Some(i) = sel_idx
                && i < explicit_names.len()
            {
                let item = explicit_names.remove(i);
                explicit_names.insert(target_pos.min(explicit_names.len()), item);
                intents.push(UiIntent::ApplyManageVarOrder {
                    sheet_id: ds.id.clone(),
                    column: col,
                    order: LevelOrderSpec { order: LevelOrderKind::Explicit(explicit_names.clone()), reversed: false },
                    reference_level: None,
                });
                break;
            }
        }
    });

    if levels.is_empty() {
        ui.label(RichText::new("No categorical levels in this variable.").color(tokens.text_muted));
        return;
    }

    let mut row_rects: Vec<(usize, Rect)> = Vec::new();
    let mut commit_reorder: Option<(usize, usize)> = None;
    const LEVEL_ROW_H: f32 = 34.0;
    const VIRTUALIZE_LEVELS_THRESHOLD: usize = 25;

    let mut render_level_rows = |ui: &mut Ui, row_range: std::ops::Range<usize>| {
        for idx in row_range {
            let Some(item) = levels.get(idx) else {
                continue;
            };
            let is_selected = state.selected_level.as_deref() == Some(item.level.as_str());
            if is_selected && state.synced_level_key.as_deref() != Some(item.level.as_str()) {
                state.begin_level_rename(&(ds.id.clone(), col), &item.level);
            }
            let frame_fill = if is_selected { tokens.active_bg } else { tokens.panel_bg };
            let resp_frame = egui::Frame::new()
                .fill(frame_fill)
                .stroke(Stroke::new(1.0, if idx == 0 { tokens.accent } else { tokens.border }))
                .corner_radius(4.0)
                .inner_margin(vec2(6.0, 3.0))
                .show(ui, |row| {
                    row.horizontal(|h| {
                        let drag_lbl = "::";
                        let dr =
                            h.add_enabled(!ds.frozen, egui::Label::new(RichText::new(drag_lbl).color(tokens.text_muted)).sense(egui::Sense::drag()));
                        if dr.drag_started() {
                            state.dragging_level = Some(idx);
                            state.selected_level = Some(item.level.clone());
                        }

                        let title_lbl = if idx == 0 { format!("{} [Ref]", item.level) } else { item.level.clone() };
                        let lvl_r = choice_pill(h, tokens, &title_lbl, is_selected, true);
                        FormCtx::modal(h, tokens, meta).record_modal_button(&lvl_r, &format!("mv_formula.vars.level.{idx}"), &title_lbl, true);
                        if lvl_r.clicked() {
                            state.selected_level = Some(item.level.clone());
                            state.begin_level_rename(&(ds.id.clone(), col), &item.level);
                        }

                        h.label(
                            RichText::new(format!("{} incl / {} excl", item.included_count, item.excluded_count))
                                .size(tokens.metrics.font_ui_small_pt)
                                .color(tokens.text_muted),
                        );

                        let row_can_up = !ds.frozen && idx > 0;
                        let up_r = choice_pill(h, tokens, "Up", false, row_can_up);
                        record_mv_btn(
                            h,
                            &up_r,
                            tokens,
                            meta,
                            MvBtnMeta {
                                wid: &format!("mv_formula.vars.level_up.{idx}"),
                                label: "Move Level Up",
                                enabled: row_can_up,
                                disabled_reason: frozen_reason.or_else(|| (!row_can_up).then_some("Already first level")),
                            },
                        );
                        if up_r.clicked() {
                            commit_reorder = Some((idx, idx.saturating_sub(1)));
                        }

                        let row_can_dn = !ds.frozen && idx + 1 < levels.len();
                        let dn_r = choice_pill(h, tokens, "Dn", false, row_can_dn);
                        record_mv_btn(
                            h,
                            &dn_r,
                            tokens,
                            meta,
                            MvBtnMeta {
                                wid: &format!("mv_formula.vars.level_dn.{idx}"),
                                label: "Move Level Down",
                                enabled: row_can_dn,
                                disabled_reason: frozen_reason.or_else(|| (!row_can_dn).then_some("Already last level")),
                            },
                        );
                        if dn_r.clicked() {
                            commit_reorder = Some((idx, idx + 1));
                        }

                        let ref_r = choice_pill(h, tokens, "Pin Ref", idx == 0, !ds.frozen);
                        record_mv_btn(
                            h,
                            &ref_r,
                            tokens,
                            meta,
                            MvBtnMeta {
                                wid: &format!("mv_formula.vars.level_ref.{idx}"),
                                label: "Pin Ref",
                                enabled: !ds.frozen,
                                disabled_reason: frozen_reason,
                            },
                        );
                        if ref_r.clicked() {
                            intents.push(UiIntent::ApplyManageVarOrder {
                                sheet_id: ds.id.clone(),
                                column: col,
                                order: LevelOrderSpec { order: LevelOrderKind::Explicit(explicit_names.clone()), reversed: false },
                                reference_level: Some(item.level.clone()),
                            });
                        }
                    });
                });
            row_rects.push((idx, resp_frame.response.rect));
        }
    };

    if levels.len() > VIRTUALIZE_LEVELS_THRESHOLD {
        egui::ScrollArea::vertical().id_salt(("mv_vars_levels_scroll", ds.id.as_str(), col)).max_height(220.0).auto_shrink([false, true]).show_rows(
            ui,
            LEVEL_ROW_H,
            levels.len(),
            |ui, row_range| {
                render_level_rows(ui, row_range);
            },
        );
    } else {
        render_level_rows(ui, 0..levels.len());
    }

    if let Some(idx) = sel_idx
        && let Some(item) = levels.get(idx)
    {
        if state.synced_level_key.as_deref() != Some(item.level.as_str()) {
            state.begin_level_rename(&(ds.id.clone(), col), &item.level);
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|edit_row| {
            edit_row.label("Rename/Merge to:");
            let er = super::super::ui_kit::input_border_scope(edit_row, tokens, |ui| {
                ui.add_enabled(
                    !ds.frozen,
                    super::super::ui_kit::singleline_text_edit(&mut state.rename_draft).hint_text("New level name").desired_width(105.0),
                )
            });
            record_mv_input(
                edit_row,
                &er,
                tokens,
                meta,
                MvFieldMeta {
                    wid: &format!("mv_formula.vars.level_rename.{idx}"),
                    label: "Inline Level Rename",
                    text: &state.rename_draft,
                    enabled: !ds.frozen,
                    disabled_reason: frozen_reason,
                },
            );
            let mr_lbl = tr(tokens.locale, "mv.vars.apply_rename_merge");
            let trimmed = state.rename_draft.trim();
            let can_recode = !ds.frozen && !trimmed.is_empty() && trimmed != item.level;
            let recode_reason = frozen_reason.or_else(|| (!can_recode).then_some("Enter a different non-empty level name"));
            let mr = edit_row.add_enabled(
                can_recode,
                crate::egui_shell::ui_kit::egui_button(edit_row, mr_lbl, crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
            );
            record_mv_btn(
                edit_row,
                &mr,
                tokens,
                meta,
                MvBtnMeta { wid: &format!("mv_formula.vars.level_merge.{idx}"), label: mr_lbl, enabled: can_recode, disabled_reason: recode_reason },
            );
            if mr.clicked()
                || (er.lost_focus()
                    && can_recode
                    && crate::egui_shell::ui_kit::consume_key_if_ctx(&er.ctx, true, egui::Modifiers::NONE, egui::Key::Enter))
            {
                intents.push_exec(curvebook_engine::EngineCommand::TableRecodeLevels(curvebook_engine::cmd::table::RecodeLevelsParams {
                    sheet_id: ds.id.as_str().to_owned(),
                    col: Some(curvebook_engine::cmd::table::ColRef::Index(col)),
                    title: None,
                    mappings: curvebook_engine::cmd::table::RecodeMappingsInput::Pairs(vec![curvebook_engine::cmd::table::RecodeEntryInput {
                        from: item.level.clone(),
                        to: trimmed.to_owned(),
                    }]),
                }));
                if let Some(pending) = state.staged_level_renames.get_mut(&(ds.id.clone(), col)) {
                    pending.retain(|(from, _)| *from != item.level);
                }
                state.selected_level = Some(trimmed.to_owned());
                state.synced_level_key = None;
            }
        });
    }

    // Complete pointer drag-to-reorder on pointer release.
    if let Some(drag_src) = state.dragging_level
        && ui.input(|i| i.pointer.any_released())
    {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos())
            && let Some(&(dst, _)) = row_rects.iter().find(|(_, r)| r.contains(pos))
            && dst != drag_src
        {
            commit_reorder = Some((drag_src, dst));
        }
        state.dragging_level = None;
    }

    if let Some((src, dst)) = commit_reorder
        && src < explicit_names.len()
        && dst < explicit_names.len()
        && src != dst
    {
        let moved = explicit_names.remove(src);
        explicit_names.insert(dst.min(explicit_names.len()), moved);
        intents.push(UiIntent::ApplyManageVarOrder {
            sheet_id: ds.id.clone(),
            column: col,
            order: LevelOrderSpec { order: LevelOrderKind::Explicit(explicit_names), reversed: false },
            reference_level: None,
        });
    }
}
