//! Shell action modals for decimal/P-value format, categorical level recoding,
//! row/column insertion, and the offline CurveBook User Manual.

use std::collections::BTreeSet;

use curvebook_doc::{ProjectDocument, SheetId, TableArchetype, VariableRole};
use egui::{Context, Key, Ui, Vec2};

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{self, ModalFrameCtx, ModalScrollMode, ModalShellSpec, show_modal_shell};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalsEguiState;
use super::external_links::{
    AuthorizeExternalLinksState, RelinkExternalSourceState, emit_authorize_external_links_commit, emit_relink_external_source_commit,
    render_authorize_external_links_body, render_relink_external_source_body,
};
use super::fill_series::{FillSeriesModalState, clear_fill_series_ephemeral_state, emit_fill_series_commit, render_fill_series_body};
use super::help_modals::{render_help_links_body, render_user_manual_body};
use super::helpers::{AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, modal_bounds, render_trailing_modal_footer};

/// Active shell action dialog rendered through [`super::render_app_modal`].
#[derive(Debug, Clone, PartialEq)]
pub enum ShellActionModal {
    RecodeLevels {
        sheet_id: SheetId,
        columns: Vec<(usize, String)>,
        selected_col_pos: usize,
        mappings: Vec<(String, String)>,
    },
    UserManual {
        section: usize,
    },
    HelpLinks,
    AuthorizeExternalLinks(AuthorizeExternalLinksState),
    RelinkExternalSource(RelinkExternalSourceState),
    FillSeries(FillSeriesModalState),
}

fn record_singleline_input(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    buf: &mut String,
    width: f32,
) -> egui::Response {
    let resp = ui_kit::input_border_scope(ui, tokens, |ui| ui.add(ui_kit::singleline_text_edit(buf).desired_width(width)));
    FormCtx::modal(ui, tokens, meta).record_input(&resp, widget_id, label, buf, true);
    resp
}

fn distinct_mv_levels(doc: &ProjectDocument, sheet_id: &SheetId, col: usize) -> Vec<(String, String)> {
    let Some(ds) = doc.data_sheet(sheet_id) else {
        return Vec::new();
    };
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return Vec::new();
    };
    let Some(var) = mv.variables.get(col) else {
        return Vec::new();
    };
    let mut seen = BTreeSet::new();
    for cell in &var.cells {
        if cell.excluded || cell.is_empty() {
            continue;
        }
        let s = match &cell.value {
            curvebook_doc::CellValue::Empty => String::new(),
            curvebook_doc::CellValue::Number(v) => format!("{v}"),
            curvebook_doc::CellValue::Text(t) => t.clone(),
        };
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            seen.insert(trimmed.to_owned());
        }
    }
    seen.into_iter().map(|lvl| (lvl.clone(), lvl)).collect()
}

/// Build [`ShellActionModal::RecodeLevels`] for a MultipleVariables sheet.
#[must_use]
pub fn build_recode_levels_modal(doc: &ProjectDocument, sheet_id: &SheetId, preferred_col: Option<usize>) -> Option<ShellActionModal> {
    let ds = doc.data_sheet(sheet_id)?;
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return None;
    };
    let columns: Vec<(usize, String)> =
        mv.variables.iter().enumerate().filter(|(_, v)| !matches!(v.role, VariableRole::Calculated)).map(|(i, v)| (i, v.title.clone())).collect();
    if columns.is_empty() {
        return None;
    }
    let selected_col_pos = preferred_col
        .and_then(|c| columns.iter().position(|(idx, _)| *idx == c))
        .or_else(|| columns.iter().position(|(idx, _)| mv.variables.get(*idx).is_some_and(|v| v.role == VariableRole::Categorical)))
        .unwrap_or(0);
    let col_idx = columns.get(selected_col_pos).map_or(0, |(idx, _)| *idx);
    let mappings = distinct_mv_levels(doc, sheet_id, col_idx);
    Some(ShellActionModal::RecodeLevels { sheet_id: sheet_id.clone(), columns, selected_col_pos, mappings })
}

pub(crate) fn render_shell_action_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut AppModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let Some(mut dialog) = state.shell_action.take() else {
        return ModalCaptureReport::default();
    };
    let doc = app.document();
    let locale = normalize_locale(&app.locale);
    let close_lbl = tr(locale, "btn.close");
    let cancel_lbl = tr(locale, "btn.cancel");
    let commit_lbl = match &dialog {
        ShellActionModal::FillSeries(_) => tr(locale, "dialog.fill_series.btn_fill"),
        ShellActionModal::AuthorizeExternalLinks(_) => {
            crate::i18n::tr_or_fallback(locale, "dialog.external_links.btn_authorize_refresh", "Authorize & Refresh")
        }
        ShellActionModal::RelinkExternalSource(_) => crate::i18n::tr_or_fallback(locale, "dialog.external_links.btn_relink", "Relink & Refresh"),
        _ => tr(locale, "btn.ok"),
    };

    let (widget_id, title_owned, preferred_w) = match &dialog {
        ShellActionModal::RecodeLevels { .. } => ("dialog.table.recode_levels", String::from("Recode Levels"), 480.0),
        ShellActionModal::UserManual { .. } => ("dialog.help.manual", String::from("CurveBook User Manual"), 736.0),
        ShellActionModal::HelpLinks => ("dialog.help", String::from("Help & Feedback"), 496.0),
        ShellActionModal::AuthorizeExternalLinks(_) => (
            "dialog.external_links.authorize",
            crate::i18n::tr_or_fallback(locale, "dialog.external_links.authorize_title", "Authorize External Links").to_owned(),
            520.0,
        ),
        ShellActionModal::RelinkExternalSource(_) => (
            "dialog.external_links.relink",
            crate::i18n::tr_or_fallback(locale, "dialog.external_links.relink_title", "Relink External Source").to_owned(),
            520.0,
        ),
        ShellActionModal::FillSeries(_) => ("dialog.table.fill_series", tr(locale, "dialog.fill_series.title").to_owned(), 440.0),
    };
    let title: &str = &title_owned;
    let (inner_w, max_h, body_w) = modal_bounds(ctx, preferred_w);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        if matches!(dialog, ShellActionModal::HelpLinks) {
            super::help_modals::clear_help_links_ephemeral_state(ctx);
        } else if matches!(dialog, ShellActionModal::FillSeries(_)) {
            clear_fill_series_ephemeral_state(ctx);
        }
        intents.push(UiIntent::CloseShellActionModal);
        return ModalCaptureReport::default();
    }

    let mut close_now = false;
    let mut keep_open = true;
    let is_manual = matches!(dialog, ShellActionModal::UserManual { .. } | ShellActionModal::HelpLinks);
    let mut can_commit = true;
    let mut enter_submitted = false;

    let close_wid = format!("{widget_id}.close");
    let mut spec = ModalShellSpec::new(egui::Id::unique(("egui_shell_app_modal", widget_id)), widget_id, title);
    spec.scroll_id_salt = Some(egui::Id::unique((widget_id, "scroll")));
    spec.min_size = Vec2::new(inner_w, 0.0);
    spec.max_size = Vec2::new(inner_w, max_h);
    spec.render_default_title = !is_manual;
    spec.header_bottom_space = if is_manual { 0.0 } else { spec.header_bottom_space };
    spec.show_close_x = !is_manual;
    spec.close_widget_id = (!is_manual).then_some(close_wid.as_str());
    spec.close_label = (!is_manual).then_some(close_lbl);
    spec.post_header_space = if is_manual { 0.0 } else { 4.0 };
    spec.scroll_mode =
        ModalScrollMode::Vertical { drag_scroll: true, gutter_pt: if is_manual { 0.0 } else { (inner_w - body_w).max(0.0) }, always_visible: false };
    spec.scroll_max_height = if is_manual { Some((max_h - 32.0).max(120.0)) } else { Some((max_h - 110.0).max(120.0)) };

    let mut shared = (&mut dialog, &mut close_now, &mut keep_open, &mut can_commit, &mut enter_submitted, intents);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut shared,
        |_, _, _| {},
        |ui, scroll_w, _h, meta, (dialog_ref, close_ref, _, can_commit_ref, _enter_ref, intents)| {
            **can_commit_ref = match &mut **dialog_ref {
                ShellActionModal::RecodeLevels { sheet_id, columns, selected_col_pos, mappings } => {
                    render_recode_levels_body(ui, doc, tokens, meta, RecodeLevelsView { sheet_id, columns, selected_col_pos, mappings })
                }
                ShellActionModal::UserManual { section } => {
                    if render_user_manual_body(ui, close_lbl, tokens, scroll_w, meta, section) {
                        **close_ref = true;
                    }
                    false
                }
                ShellActionModal::HelpLinks => {
                    if render_help_links_body(ui, app, close_lbl, tokens, scroll_w, meta, intents) {
                        **close_ref = true;
                    }
                    false
                }
                ShellActionModal::AuthorizeExternalLinks(st) => render_authorize_external_links_body(ui, tokens, locale, st),
                ShellActionModal::RelinkExternalSource(st) => render_relink_external_source_body(ui, app, tokens, meta, locale, st),
                ShellActionModal::FillSeries(st) => render_fill_series_body(ui, app, tokens, meta, locale, st),
            };
        },
        |ui, meta, (dialog_ref, close_ref, keep_ref, can_commit_ref, enter_ref, intents)| {
            if is_manual {
                return;
            }
            ui.add_space(8.0);
            let leading: &[&str] = &[];
            let trailing: &[&str] = &[cancel_lbl, commit_lbl];
            let can_commit_val = **can_commit_ref;
            let mut footer_ctx = (&mut **keep_ref, &**dialog_ref, &mut **close_ref);
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: leading, trailing_labels: trailing, tokens },
                &mut footer_ctx,
                |_, _, _| {},
                |ui, meta, (keep_ref, dlg_ref, close_ref)| {
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.cancel",
                            label: cancel_lbl,
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        **close_ref = true;
                    }
                    let commit_disabled_reason = (!can_commit_val).then_some(match dlg_ref {
                        ShellActionModal::RecodeLevels { .. } => "Edit at least one level name before recoding",
                        ShellActionModal::AuthorizeExternalLinks(_) => "No unauthorized external links to approve",
                        ShellActionModal::RelinkExternalSource(_) => "Enter a source file path and target before relinking",
                        ShellActionModal::FillSeries(_)
                        | ShellActionModal::UserManual { .. }
                        | ShellActionModal::HelpLinks => "Enter valid values before continuing",
                    });
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.ok",
                            label: commit_lbl,
                            command_id: None,
                            selected: true,
                            enabled: can_commit_val,
                            disabled_reason: commit_disabled_reason,
                            role: AppBtnRole::Primary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        emit_shell_action_commit(dlg_ref, doc, intents);
                        **keep_ref = false;
                    }
                },
            );
            if !is_manual && can_commit_val && **keep_ref && !**close_ref {
                let enter_pressed = if **enter_ref {
                    let _ = crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Enter);
                    true
                } else {
                    !ctx.egui_wants_keyboard_input() && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Enter)
                };
                if enter_pressed {
                    emit_shell_action_commit(dialog_ref, doc, intents);
                    **keep_ref = false;
                }
            }
        },
    );

    let intents = shared.5;
    if out.backdrop_clicked || out.close_x_clicked || close_now || !keep_open {
        if matches!(dialog, ShellActionModal::HelpLinks) {
            super::help_modals::clear_help_links_ephemeral_state(ctx);
        } else if matches!(dialog, ShellActionModal::FillSeries(_)) {
            clear_fill_series_ephemeral_state(ctx);
        }
        intents.push(UiIntent::CloseShellActionModal);
    } else {
        state.shell_action = Some(dialog);
    }

    out.capture
}

struct RecodeLevelsView<'a> {
    sheet_id: &'a SheetId,
    columns: &'a [(usize, String)],
    selected_col_pos: &'a mut usize,
    mappings: &'a mut Vec<(String, String)>,
}

fn render_recode_levels_body(ui: &mut Ui, doc: &ProjectDocument, tokens: &Tokens, meta: &mut FrameInspectMeta, view: RecodeLevelsView<'_>) -> bool {
    let RecodeLevelsView { sheet_id, columns, selected_col_pos, mappings } = view;
    if columns.is_empty() {
        ui.label("No editable variables found.");
        return false;
    }
    let prev_pos = *selected_col_pos;
    ui.label("Variable column:");
    let cur_lbl = columns.get(*selected_col_pos).map_or("", |(_, l)| l.as_str()).to_owned();
    let dd_value = cur_lbl.clone();
    let dd = crate::egui_shell::widgets::dropdown("dialog.table.recode_levels.col", cur_lbl).emphasized_border(true).show_ui(ui, |ui| {
        for (i, (_, lbl)) in columns.iter().enumerate() {
            if ui
                .add(crate::egui_shell::ui_kit::egui_button(ui, lbl, crate::egui_shell::ui_kit::ButtonRole::Toggle, *selected_col_pos == i))
                .clicked()
            {
                *selected_col_pos = i;
            }
        }
    });
    FormCtx::modal(ui, tokens, meta).record_modal(
        &dd.response,
        "dialog.table.recode_levels.col",
        "combobox",
        "Variable column",
        Some(dd_value),
        true,
    );
    if *selected_col_pos != prev_pos
        && let Some((col_idx, _)) = columns.get(*selected_col_pos)
    {
        *mappings = distinct_mv_levels(doc, sheet_id, *col_idx);
    }

    ui.add_space(6.0);
    if mappings.is_empty() {
        ui.label(egui::RichText::new("Selected column has no non-empty values to recode.").color(tokens.text_muted));
        return false;
    }
    let mut has_change = false;
    for (idx, (from, to)) in mappings.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(format!("{from} →")).strong());
            record_singleline_input(ui, tokens, meta, &format!("dialog.table.recode_levels.to.{idx}"), "New label", to, 180.0);
        });
        if to.trim() != from.trim() && !to.trim().is_empty() {
            has_change = true;
        }
    }
    has_change
}

fn emit_shell_action_commit(dialog: &ShellActionModal, doc: &ProjectDocument, intents: &mut PendingUiIntents) {
    match dialog {
        ShellActionModal::RecodeLevels { sheet_id, columns, selected_col_pos, mappings } => {
            if let Some((col_idx, _)) = columns.get(*selected_col_pos) {
                let mut map = std::collections::BTreeMap::new();
                for (from, to) in mappings {
                    let next = to.trim();
                    if !next.is_empty() && next != from.trim() {
                        map.insert(from.clone(), next.to_owned());
                    }
                }
                if !map.is_empty() {
                    intents.push_exec(curvebook_engine::EngineCommand::TableRecodeLevels(curvebook_engine::cmd::table::RecodeLevelsParams {
                        sheet_id: sheet_id.as_str().to_owned(),
                        col: Some(curvebook_engine::cmd::table::ColRef::Index(*col_idx)),
                        title: None,
                        mappings: curvebook_engine::cmd::table::RecodeMappingsInput::Map(map),
                    }));
                }
            }
        }
        ShellActionModal::AuthorizeExternalLinks(st) => emit_authorize_external_links_commit(st, intents),
        ShellActionModal::RelinkExternalSource(st) => emit_relink_external_source_commit(st, doc, intents),
        ShellActionModal::FillSeries(st) => emit_fill_series_commit(st, intents),
        ShellActionModal::UserManual { .. } | ShellActionModal::HelpLinks => {}
    }
}
