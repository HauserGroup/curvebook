//! Shell action modals for sheet reorder, sheet rename, decimal/P-value format,
//! categorical level recoding, row/column insertion, and the offline CurveBook User Manual.

use std::collections::BTreeSet;

use curvebook_doc::{AnalysisKind, PValueFormat, ProjectDocument, SheetId, SheetSection, TableArchetype, VariableRole};
use curvebook_math::SafeClamp;
use egui::{Context, Key, Ui, Vec2};
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem, StepperRowSpec};
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{self, ModalScrollMode, ModalShellSpec, show_modal_shell};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalsEguiState;
use super::helpers::{AppBtn, app_button, modal_bounds, render_modal_close_x_button, render_trailing_modal_footer};

/// Active shell action dialog rendered through [`super::render_app_modal`].
#[derive(Debug, Clone, PartialEq)]
pub enum ShellActionModal {
    ReorderSheets {
        section: SheetSection,
        items: Vec<(SheetId, String)>,
        selected_idx: usize,
    },
    RenameSheet {
        sheet_id: SheetId,
        title: String,
    },
    DecimalFormat(DecimalFormatModalState),
    RecodeLevels {
        sheet_id: SheetId,
        columns: Vec<(usize, String)>,
        selected_col_pos: usize,
        mappings: Vec<(String, String)>,
    },
    InsertColumnOrRows {
        sheet_id: SheetId,
        is_mv: bool,
        insert_column: bool,
        row_count: usize,
        at_row: Option<usize>,
        insert_rows_at_selection: bool,
        col_title: String,
        at_col: Option<usize>,
        insert_col_at_selection: bool,
        mv_role_idx: usize,
    },
    UserManual {
        section: usize,
    },
    HelpLinks,
}

/// Target state for `Change › Decimal Format…`.
#[derive(Debug, Clone, PartialEq)]
pub enum DecimalFormatModalState {
    DataTable {
        sheet_id: SheetId,
        is_xy: bool,
        column_labels: Vec<String>,
        /// Stored display precision for each dropdown target (`[All Columns, (X Column if XY), col 0, col 1, ...]`).
        target_decimals: Vec<Option<u8>>,
        selected_target: usize,
        automatic: bool,
        decimals: u8,
    },
    ResultSheet {
        sheet_id: SheetId,
        supports_sig_digits: bool,
        is_nonlinear: bool,
        automatic_sig: bool,
        sig_digits: u8,
        p_value_format: PValueFormat,
    },
}

const ALL_SECTIONS: [SheetSection; 5] = [SheetSection::Data, SheetSection::Info, SheetSection::Analyses, SheetSection::Graphs, SheetSection::Layouts];

fn section_api_name(section: SheetSection) -> &'static str {
    match section {
        SheetSection::Data => "data",
        SheetSection::Info => "info",
        SheetSection::Analyses => "analyses",
        SheetSection::Graphs => "graphs",
        SheetSection::Layouts => "layouts",
    }
}

fn section_display_name(section: SheetSection) -> &'static str {
    match section {
        SheetSection::Data => "Data Tables",
        SheetSection::Info => "Info Sheets",
        SheetSection::Analyses => "Results",
        SheetSection::Graphs => "Graphs",
        SheetSection::Layouts => "Layouts",
    }
}

fn section_items_for_doc(doc: &ProjectDocument, section: SheetSection) -> Vec<(SheetId, String)> {
    match section {
        SheetSection::Data => doc.data_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect(),
        SheetSection::Info => doc.info_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect(),
        SheetSection::Analyses => doc.result_sheets.iter().map(|s| (s.id.clone(), s.title().to_owned())).collect(),
        SheetSection::Graphs => doc.graph_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect(),
        SheetSection::Layouts => doc.layout_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect(),
    }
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

/// Build the initial [`ShellActionModal::ReorderSheets`] state from the document.
#[must_use]
pub fn build_reorder_sheets_modal(doc: &ProjectDocument) -> ShellActionModal {
    let active_sec = doc.active_sheet_id.as_ref().and_then(|id| doc.sheet_section(id)).unwrap_or(SheetSection::Data);
    let mut section = active_sec;
    let mut items = section_items_for_doc(doc, section);
    if items.len() < 2 {
        for cand in ALL_SECTIONS {
            let cand_items = section_items_for_doc(doc, cand);
            if cand_items.len() >= 2 {
                section = cand;
                items = cand_items;
                break;
            }
        }
    }
    let selected_idx = doc.active_sheet_id.as_ref().and_then(|active| items.iter().position(|(id, _)| id == active)).unwrap_or(0);
    ShellActionModal::ReorderSheets { section, items, selected_idx }
}

/// Build [`ShellActionModal::RenameSheet`] for `sheet_id`.
#[must_use]
pub fn build_rename_sheet_modal(doc: &ProjectDocument, sheet_id: &SheetId) -> Option<ShellActionModal> {
    let title = super::super::doc_sheet_title(doc, sheet_id)?.to_owned();
    Some(ShellActionModal::RenameSheet { sheet_id: sheet_id.clone(), title })
}

/// Build [`ShellActionModal::DecimalFormat`] for an active Data or Result sheet.
#[must_use]
pub fn build_decimal_format_modal(doc: &ProjectDocument, sheet_id: &SheetId, preferred_col: Option<usize>) -> Option<ShellActionModal> {
    if let Some(ds) = doc.data_sheet(sheet_id) {
        let (is_xy, x_dec, column_labels, col_decimals): (bool, Option<u8>, Vec<String>, Vec<Option<u8>>) = match &ds.archetype {
            TableArchetype::Xy(t) => (
                true,
                t.x_display_decimals,
                t.data_sets.iter().map(|c| c.title.clone()).collect(),
                t.data_sets.iter().map(|c| c.display_decimals).collect(),
            ),
            TableArchetype::Column(t) => {
                (false, None, t.data_sets.iter().map(|c| c.title.clone()).collect(), t.data_sets.iter().map(|c| c.display_decimals).collect())
            }
            TableArchetype::Grouped(t) => {
                (false, None, t.data_sets.iter().map(|c| c.title.clone()).collect(), t.data_sets.iter().map(|c| c.display_decimals).collect())
            }
            TableArchetype::Contingency(t) => {
                (false, None, t.data_sets.iter().map(|c| c.title.clone()).collect(), t.data_sets.iter().map(|c| c.display_decimals).collect())
            }
            TableArchetype::PartsOfWhole(t) => {
                (false, None, t.data_sets.iter().map(|c| c.title.clone()).collect(), t.data_sets.iter().map(|c| c.display_decimals).collect())
            }
            TableArchetype::Survival(t) => {
                (false, None, t.cohorts.iter().map(|c| c.title.clone()).collect(), t.cohorts.iter().map(|c| c.display_decimals).collect())
            }
            TableArchetype::MultipleVariables(t) => {
                (false, None, t.variables.iter().map(|v| v.title.clone()).collect(), t.variables.iter().map(|v| v.display_decimals).collect())
            }
            TableArchetype::Nested(_) => return None,
        };
        let all_cols_dec = {
            let mut iter = is_xy.then_some(x_dec).into_iter().chain(col_decimals.iter().copied());
            match iter.next() {
                Some(first) if iter.all(|d| d == first) => first,
                _ => None,
            }
        };
        let mut target_decimals = Vec::with_capacity(1 + usize::from(is_xy) + col_decimals.len());
        target_decimals.push(all_cols_dec);
        if is_xy {
            target_decimals.push(x_dec);
        }
        target_decimals.extend(col_decimals);

        let selected_target = match preferred_col {
            Some(c) if c < column_labels.len() => usize::from(is_xy) + 1 + c,
            _ => 0,
        };
        let current_dec = target_decimals.get(selected_target).copied().flatten();
        return Some(ShellActionModal::DecimalFormat(DecimalFormatModalState::DataTable {
            sheet_id: sheet_id.clone(),
            is_xy,
            column_labels,
            target_decimals,
            selected_target,
            automatic: current_dec.is_none(),
            decimals: current_dec.unwrap_or(3),
        }));
    }

    if let Some(rs) = doc.result_sheet(sheet_id) {
        let is_nonlinear = matches!(rs.analysis.kind, AnalysisKind::NonlinearRegression(_));
        let is_descriptive = matches!(rs.analysis.kind, AnalysisKind::DescriptiveStats(_));
        let current_sig = rs.analysis.kind.output_significant_digits();
        return Some(ShellActionModal::DecimalFormat(DecimalFormatModalState::ResultSheet {
            sheet_id: sheet_id.clone(),
            supports_sig_digits: is_nonlinear || is_descriptive,
            is_nonlinear,
            automatic_sig: current_sig.is_none(),
            sig_digits: current_sig.unwrap_or(4).clamp_or_lo(1, 15),
            p_value_format: rs.analysis.p_value_format,
        }));
    }
    None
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

/// Build [`ShellActionModal::InsertColumnOrRows`] for `sheet_id`.
#[must_use]
pub fn build_insert_col_or_rows_modal(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    default_column: bool,
    at_row: Option<usize>,
    at_col: Option<usize>,
) -> Option<ShellActionModal> {
    let ds = doc.data_sheet(sheet_id)?;
    let is_mv = matches!(ds.archetype, TableArchetype::MultipleVariables(_));
    let next_label = if is_mv {
        format!("Variable {}", curvebook_doc::default_column_label(ds.archetype.column_count()))
    } else {
        curvebook_doc::default_column_label(ds.archetype.column_count())
    };
    Some(ShellActionModal::InsertColumnOrRows {
        sheet_id: sheet_id.clone(),
        is_mv,
        insert_column: default_column,
        row_count: 1,
        at_row,
        insert_rows_at_selection: at_row.is_some(),
        col_title: next_label,
        at_col,
        insert_col_at_selection: false,
        mv_role_idx: 0,
    })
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
        ShellActionModal::InsertColumnOrRows { .. } => tr(locale, "btn.insert"),
        _ => tr(locale, "btn.apply"),
    };

    let (widget_id, title_owned, preferred_w) = match &dialog {
        ShellActionModal::ReorderSheets { .. } => ("dialog.sheet.reorder", String::from("Reorder Sheets"), 440.0),
        ShellActionModal::RenameSheet { .. } => ("dialog.sheet.rename", String::from("Rename Sheet"), 400.0),
        ShellActionModal::DecimalFormat(_) => ("dialog.table.decimal_format", tr(locale, "dialog.decimal_format.title").to_owned(), 420.0),
        ShellActionModal::RecodeLevels { .. } => ("dialog.table.recode_levels", String::from("Recode Levels"), 480.0),
        ShellActionModal::InsertColumnOrRows { .. } => ("dialog.table.insert_col_rows", String::from("Insert Column or Rows"), 440.0),
        ShellActionModal::UserManual { .. } => ("dialog.help.manual", String::from("CurveBook User Manual"), 640.0),
        ShellActionModal::HelpLinks => ("dialog.help", String::from("Help & Feedback"), 440.0),
    };
    let title: &str = &title_owned;
    let (inner_w, max_h, body_w) = modal_bounds(ctx, preferred_w);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::CloseShellActionModal);
        return ModalCaptureReport::default();
    }

    let mut close_now = false;
    let mut keep_open = true;
    let is_manual = matches!(dialog, ShellActionModal::UserManual { .. } | ShellActionModal::HelpLinks);
    let mut can_commit = true;
    let mut enter_submitted = false;

    let mut spec = ModalShellSpec::new(egui::Id::unique(("egui_shell_app_modal", widget_id)), widget_id, title);
    spec.scroll_id_salt = Some(egui::Id::unique((widget_id, "scroll")));
    spec.min_size = Vec2::new(inner_w, 0.0);
    spec.max_size = Vec2::new(inner_w, max_h);
    spec.render_default_title = false;
    spec.header_bottom_space = 0.0;
    spec.post_header_space = 4.0;
    spec.scroll_mode = ModalScrollMode::Vertical { drag_scroll: true, gutter_pt: (inner_w - body_w).max(0.0), always_visible: false };
    spec.scroll_max_height = Some((max_h - 110.0).max(120.0));

    let mut shared = (&mut dialog, &mut close_now, &mut keep_open, &mut can_commit, &mut enter_submitted, intents);
    let out = show_modal_shell(
        ctx,
        tokens,
        meta,
        spec,
        &mut shared,
        |ui, meta, (_, close_ref, _, _, _, _)| {
            ui.horizontal(|ui| {
                ui.set_width(inner_w);
                ui.label(egui::RichText::new(title).font(crate::egui_shell::fonts::title_font_id(ui.ctx(), tokens)).color(tokens.text_strong));
                if render_modal_close_x_button(ui, &format!("{widget_id}.close"), close_lbl, tokens, meta) {
                    **close_ref = true;
                }
            });
        },
        |ui, _w, _h, meta, (dialog_ref, _, _, can_commit_ref, enter_ref, intents)| {
            **can_commit_ref = match &mut **dialog_ref {
                ShellActionModal::ReorderSheets { section, items, selected_idx } => {
                    render_reorder_body(ui, doc, tokens, meta, section, items, selected_idx)
                }
                ShellActionModal::RenameSheet { title: edit_title, .. } => {
                    let (valid, submitted) = render_rename_body(ui, tokens, meta, edit_title);
                    **enter_ref = submitted;
                    valid
                }
                ShellActionModal::DecimalFormat(df) => render_decimal_format_body(ui, tokens, meta, locale, df),
                ShellActionModal::RecodeLevels { sheet_id, columns, selected_col_pos, mappings } => {
                    render_recode_levels_body(ui, doc, tokens, meta, RecodeLevelsView { sheet_id, columns, selected_col_pos, mappings })
                }
                ShellActionModal::InsertColumnOrRows {
                    is_mv,
                    insert_column,
                    row_count,
                    at_row,
                    insert_rows_at_selection,
                    col_title,
                    at_col,
                    insert_col_at_selection,
                    mv_role_idx,
                    ..
                } => render_insert_body(
                    ui,
                    tokens,
                    meta,
                    *is_mv,
                    insert_column,
                    row_count,
                    *at_row,
                    insert_rows_at_selection,
                    col_title,
                    *at_col,
                    insert_col_at_selection,
                    mv_role_idx,
                ),
                ShellActionModal::UserManual { section } => {
                    render_user_manual_body(ui, app, tokens, body_w, meta, section, intents);
                    false
                }
                ShellActionModal::HelpLinks => {
                    render_help_links_body(ui, app, tokens, body_w, meta, intents);
                    false
                }
            };
        },
        |ui, meta, (dialog_ref, close_ref, keep_ref, can_commit_ref, enter_ref, intents)| {
            ui.add_space(8.0);
            let leading: &[&str] = &[];
            let trailing: &[&str] = if is_manual { &[close_lbl] } else { &[cancel_lbl, commit_lbl] };
            let can_commit_val = **can_commit_ref;
            let mut footer_ctx = (&mut **keep_ref, &**dialog_ref, &mut **close_ref);
            render_trailing_modal_footer(
                ui,
                meta,
                body_w,
                leading,
                trailing,
                tokens,
                &mut footer_ctx,
                |_, _, _| {},
                |ui, meta, (keep_ref, dlg_ref, close_ref)| {
                    if is_manual {
                        if app_button(
                            ui,
                            meta,
                            AppBtn {
                                widget_id: "modal.ok",
                                label: close_lbl,
                                command_id: None,
                                selected: true,
                                enabled: true,
                                disabled_reason: None,
                            },
                            tokens,
                        )
                        .clicked()
                        {
                            **close_ref = true;
                        }
                        return;
                    }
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
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        **close_ref = true;
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.ok",
                            label: commit_lbl,
                            command_id: None,
                            selected: true,
                            enabled: can_commit_val,
                            disabled_reason: (!can_commit_val).then_some("Enter valid values before applying"),
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        emit_shell_action_commit(dlg_ref, intents);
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
                    emit_shell_action_commit(dialog_ref, intents);
                    **keep_ref = false;
                }
            }
        },
    );

    let intents = shared.5;
    if out.backdrop_clicked || close_now || !keep_open {
        intents.push(UiIntent::CloseShellActionModal);
    } else {
        state.shell_action = Some(dialog);
    }

    out.capture
}

fn render_reorder_body(
    ui: &mut Ui,
    doc: &ProjectDocument,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    section: &mut SheetSection,
    items: &mut Vec<(SheetId, String)>,
    selected_idx: &mut usize,
) -> bool {
    let mut fctx = FormCtx::modal(ui, tokens, meta);
    fctx.section_title("Section");
    let sec_items = [
        RadioItem::new("dialog.sheet.reorder.sec.data", section_display_name(SheetSection::Data), SheetSection::Data),
        RadioItem::new("dialog.sheet.reorder.sec.info", section_display_name(SheetSection::Info), SheetSection::Info),
        RadioItem::new("dialog.sheet.reorder.sec.analyses", section_display_name(SheetSection::Analyses), SheetSection::Analyses),
        RadioItem::new("dialog.sheet.reorder.sec.graphs", section_display_name(SheetSection::Graphs), SheetSection::Graphs),
        RadioItem::new("dialog.sheet.reorder.sec.layouts", section_display_name(SheetSection::Layouts), SheetSection::Layouts),
    ];
    if let Some(picked_sec) = fctx.radio_grid(sec_items, |s| s == section)
        && picked_sec != *section
    {
        *section = picked_sec;
        *items = section_items_for_doc(doc, picked_sec);
        *selected_idx = 0;
    }
    ui.add_space(6.0);

    if items.is_empty() {
        ui.label(egui::RichText::new("No sheets in this section.").color(tokens.text_muted));
        return false;
    }
    if *selected_idx >= items.len() {
        *selected_idx = 0;
    }

    for (idx, (sid, label)) in items.iter().enumerate() {
        let selected = idx == *selected_idx;
        let disp = if label.trim().is_empty() { sid.as_str() } else { label.as_str() };
        let resp = FormCtx::modal(ui, tokens, meta).modal_button(ui_kit::ModalButtonSpec {
            widget_id: &format!("dialog.sheet.reorder.row.{idx}"),
            label: &format!("{}. {}", idx + 1, disp),
            command_id: None,
            selected,
            primary: false,
            enabled: true,
            disabled_reason: None,
            ranked: false,
        });
        if resp.clicked() {
            *selected_idx = idx;
        }
    }

    ui.add_space(6.0);
    let count = items.len();
    ui.horizontal(|ui| {
        let can_up = *selected_idx > 0 && count > 1;
        let can_down = *selected_idx + 1 < count;
        if app_button(
            ui,
            meta,
            AppBtn {
                widget_id: "dialog.sheet.reorder.up",
                label: "Move Up",
                command_id: None,
                selected: false,
                enabled: can_up,
                disabled_reason: None,
            },
            tokens,
        )
        .clicked()
            && can_up
        {
            items.swap(*selected_idx, *selected_idx - 1);
            *selected_idx -= 1;
        }
        if app_button(
            ui,
            meta,
            AppBtn {
                widget_id: "dialog.sheet.reorder.down",
                label: "Move Down",
                command_id: None,
                selected: false,
                enabled: can_down,
                disabled_reason: None,
            },
            tokens,
        )
        .clicked()
            && can_down
        {
            items.swap(*selected_idx, *selected_idx + 1);
            *selected_idx += 1;
        }
    });
    items.len() >= 2
}

fn render_rename_body(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, title: &mut String) -> (bool, bool) {
    ui.label("Sheet name:");
    let input_resp = record_singleline_input(ui, tokens, meta, "dialog.sheet.rename.input", "Sheet name", title, 280.0);
    let enter_submitted = input_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let trimmed = title.trim();
    let valid = if trimmed.is_empty() {
        ui.label(egui::RichText::new("Name cannot be empty.").small().color(tokens.error));
        false
    } else if trimmed.len() > curvebook_doc::MAX_TITLE_BYTES {
        ui.label(egui::RichText::new(format!("Name must be <= {} bytes.", curvebook_doc::MAX_TITLE_BYTES)).small().color(tokens.error));
        false
    } else {
        true
    };
    (valid, enter_submitted)
}

fn render_decimal_format_body(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, locale: &str, state: &mut DecimalFormatModalState) -> bool {
    match state {
        DecimalFormatModalState::DataTable { is_xy, column_labels, target_decimals, selected_target, automatic, decimals, .. } => {
            let mut choices: Vec<String> = vec![String::from("All Columns")];
            if *is_xy {
                choices.push(String::from("X Column"));
            }
            for (idx, lbl) in column_labels.iter().enumerate() {
                let text = if lbl.trim().is_empty() { curvebook_doc::default_column_label(idx) } else { lbl.clone() };
                choices.push(text);
            }
            ui.label("Target column:");
            let prev_target = *selected_target;
            let cur_lbl = choices.get(*selected_target).map_or("All Columns", String::as_str).to_owned();
            let dd_value = cur_lbl.clone();
            let dd = crate::egui_shell::widgets::dropdown("dialog.table.decimal_format.col", cur_lbl).emphasized_border(true).show_ui(ui, |ui| {
                for (i, ch) in choices.iter().enumerate() {
                    if ui
                        .add(crate::egui_shell::ui_kit::egui_button(ui, ch, crate::egui_shell::ui_kit::ButtonRole::Toggle, *selected_target == i))
                        .clicked()
                    {
                        *selected_target = i;
                    }
                }
            });
            FormCtx::modal(ui, tokens, meta).record_modal(
                &dd.response,
                "dialog.table.decimal_format.col",
                "combobox",
                "Target column",
                Some(dd_value),
                true,
            );
            if *selected_target != prev_target {
                let next_dec = target_decimals.get(*selected_target).copied().flatten();
                *automatic = next_dec.is_none();
                *decimals = next_dec.unwrap_or(3);
            }
            ui.add_space(6.0);
            let mut fctx = FormCtx::modal(ui, tokens, meta);
            let mode_items = [
                RadioItem::new("dialog.table.decimal_format.auto", "Automatic", true),
                RadioItem::new("dialog.table.decimal_format.fixed", "Fixed Decimal Places", false),
            ];
            if let Some(next_auto) = fctx.radio_grid(mode_items, |v| v == automatic) {
                *automatic = next_auto;
            }
            if !*automatic {
                ui.add_space(4.0);
                let dec_text = decimals.to_string();
                let step = FormCtx::modal(ui, tokens, meta).stepper_row(StepperRowSpec::new(
                    "dialog.table.decimal_format.decimals",
                    "Decimals (0-15)",
                    &dec_text,
                ));
                if step < 0 {
                    *decimals = decimals.saturating_sub(1);
                } else if step > 0 {
                    *decimals = decimals.saturating_add(1).min(15);
                }
            }
            true
        }
        DecimalFormatModalState::ResultSheet { supports_sig_digits, automatic_sig, sig_digits, p_value_format, .. } => {
            if *supports_sig_digits {
                FormCtx::modal(ui, tokens, meta).section_title(tr(locale, "dialog.decimal_format.sig_digits"));
                ui.add_space(tokens.metrics.space_xxs);
                let mut fctx = FormCtx::modal(ui, tokens, meta);
                if fctx.modal_radio(
                    "dialog.table.decimal_format.sig_auto",
                    tr(locale, "dialog.decimal_format.automatic"),
                    *automatic_sig,
                    &ControlEnablement::enabled(),
                ) {
                    *automatic_sig = true;
                }
                if fctx.modal_radio(
                    "dialog.table.decimal_format.sig_fixed",
                    tr(locale, "dialog.decimal_format.fixed"),
                    !*automatic_sig,
                    &ControlEnablement::enabled(),
                ) {
                    *automatic_sig = false;
                }
                if !*automatic_sig {
                    let sig_text = sig_digits.to_string();
                    let step = indented_stepper(
                        ui,
                        tokens,
                        meta,
                        "dialog.table.decimal_format.sig_digits",
                        tr(locale, "dialog.decimal_format.digits"),
                        &sig_text,
                    );
                    *sig_digits = step_u8(*sig_digits, step).clamp_or_lo(1, 15);
                }
                ui.add_space(tokens.metrics.space_lg);
            }
            FormCtx::modal(ui, tokens, meta).section_title(tr(locale, "dialog.decimal_format.p_format"));
            ui.add_space(tokens.metrics.space_xxs);
            let custom_decimals = match p_value_format {
                PValueFormat::Custom { decimals, .. } => *decimals,
                _ => 4,
            };
            // Each choice shows how a typical and a very small P value would read, produced by the
            // same formatter the result sheet uses, so the examples can never drift from the output.
            let choices = [
                ("dialog.table.decimal_format.p_4dec", "dialog.decimal_format.p_four_decimal", PValueFormat::FourDecimal),
                ("dialog.table.decimal_format.p_apa", "dialog.decimal_format.p_apa", PValueFormat::Apa),
                ("dialog.table.decimal_format.p_nejm", "dialog.decimal_format.p_nejm", PValueFormat::Nejm),
                ("dialog.table.decimal_format.p_custom", "dialog.decimal_format.custom", PValueFormat::new_custom(custom_decimals, None)),
            ];
            let mut picked = None;
            let body_font = egui::FontId::proportional(tokens.metrics.font_ui_body_pt);
            let label_w = choices
                .iter()
                .map(|(_, key, _)| ui.painter().layout_no_wrap(tr(locale, key).to_owned(), body_font.clone(), tokens.text_primary).size().x)
                .fold(0.0_f32, f32::max);
            // Radio glyph + gap + widest label, so no choice label is ever elided.
            let choice_col_w = label_w + tokens.metrics.space_xl + tokens.metrics.space_md;
            egui::Grid::new("dialog.table.decimal_format.p_grid")
                .num_columns(2)
                .min_col_width(choice_col_w)
                .spacing(Vec2::new(tokens.metrics.space_lg, ui.spacing().item_spacing.y))
                .show(ui, |grid| {
                    for (widget_id, label_key, fmt) in choices {
                        let selected = std::mem::discriminant(&fmt) == std::mem::discriminant(p_value_format);
                        if FormCtx::modal(grid, tokens, meta).modal_radio(widget_id, tr(locale, label_key), selected, &ControlEnablement::enabled()) {
                            picked = Some(fmt);
                        }
                        let example = format!("{}  \u{b7}  {}", fmt.format_p(P_EXAMPLE_TYPICAL), fmt.format_p(P_EXAMPLE_TINY));
                        grid.label(egui::RichText::new(example).font(body_font.clone()).color(tokens.text_muted));
                        grid.end_row();
                    }
                });
            if let Some(next) = picked
                && std::mem::discriminant(&next) != std::mem::discriminant(p_value_format)
            {
                *p_value_format = next;
            }
            if let PValueFormat::Custom { decimals, .. } = p_value_format {
                let p_text = decimals.to_string();
                let step = indented_stepper(
                    ui,
                    tokens,
                    meta,
                    "dialog.table.decimal_format.p_decimals",
                    tr(locale, "dialog.decimal_format.decimal_places"),
                    &p_text,
                );
                *decimals = step_u8(*decimals, step).clamp_or_lo(1, 15);
            }
            true
        }
    }
}

/// Typical and below-floor example P values shown beside each format choice.
const P_EXAMPLE_TYPICAL: f64 = 0.0123;
const P_EXAMPLE_TINY: f64 = 0.000_04;

fn step_u8(value: u8, step: i8) -> u8 {
    match step {
        s if s < 0 => value.saturating_sub(1),
        s if s > 0 => value.saturating_add(1),
        _ => value,
    }
}

/// Render a stepper row indented under the radio it belongs to, capped to a compact width so the
/// label sits next to its control instead of being pushed to the far edge of the dialog.
fn indented_stepper(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, id_prefix: &str, label: &str, value_text: &str) -> i8 {
    let indent = tokens.metrics.space_xl + tokens.metrics.space_xs;
    let mut step = 0;
    ui.horizontal(|row| {
        row.add_space(indent);
        row.vertical(|col| {
            col.set_max_width(250.0);
            step = FormCtx::modal(col, tokens, meta).stepper_row(StepperRowSpec::new(id_prefix, label, value_text));
        });
    });
    step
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
            ui.label(egui::RichText::new(format!("{from} ->")).strong());
            record_singleline_input(ui, tokens, meta, &format!("dialog.table.recode_levels.to.{idx}"), "New label", to, 180.0);
        });
        if to.trim() != from.trim() && !to.trim().is_empty() {
            has_change = true;
        }
    }
    has_change
}

#[allow(clippy::too_many_arguments)]
fn render_insert_body(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    is_mv: bool,
    insert_column: &mut bool,
    row_count: &mut usize,
    at_row: Option<usize>,
    insert_rows_at_selection: &mut bool,
    col_title: &mut String,
    at_col: Option<usize>,
    insert_col_at_selection: &mut bool,
    mv_role_idx: &mut usize,
) -> bool {
    let mut fctx = FormCtx::modal(ui, tokens, meta);
    fctx.section_title("Insert Type");
    let kind_items = [
        RadioItem::new("dialog.table.insert.mode.rows", "Insert Rows", false),
        RadioItem::new("dialog.table.insert.mode.column", "Insert Column", true),
    ];
    if let Some(next_col_mode) = fctx.radio_grid(kind_items, |v| v == insert_column) {
        *insert_column = next_col_mode;
    }
    ui.add_space(6.0);

    if !*insert_column {
        let count_text = row_count.to_string();
        let step =
            FormCtx::modal(ui, tokens, meta).stepper_row(StepperRowSpec::new("dialog.table.insert.row_count", "Number of blank rows", &count_text));
        if step < 0 {
            *row_count = row_count.saturating_sub(1).clamp_or_lo(1, 500);
        } else if step > 0 {
            *row_count = row_count.saturating_add(1).clamp_or_lo(1, 500);
        }
        if let Some(sel_r) = at_row {
            let label = format!("Insert above selected row {}", sel_r + 1);
            if FormCtx::modal(ui, tokens, meta).modal_checkbox(
                "dialog.table.insert.at_row",
                &label,
                *insert_rows_at_selection,
                &ControlEnablement::enabled(),
            ) {
                *insert_rows_at_selection = !*insert_rows_at_selection;
            }
        }
        true
    } else {
        ui.label("Column title (optional):");
        record_singleline_input(ui, tokens, meta, "dialog.table.insert.col_title", "Column title", col_title, 260.0);
        if let Some(sel_c) = at_col {
            let label = format!("Insert before selected column {}", sel_c + 1);
            if FormCtx::modal(ui, tokens, meta).modal_checkbox(
                "dialog.table.insert.at_col",
                &label,
                *insert_col_at_selection,
                &ControlEnablement::enabled(),
            ) {
                *insert_col_at_selection = !*insert_col_at_selection;
            }
        }
        if is_mv {
            ui.add_space(4.0);
            let mut fctx = FormCtx::modal(ui, tokens, meta);
            fctx.section_title("Variable Role");
            let role_items = [
                RadioItem::new("dialog.table.insert.role.auto", "Auto / Continuous", 0usize),
                RadioItem::new("dialog.table.insert.role.cat", "Categorical", 1usize),
                RadioItem::new("dialog.table.insert.role.lbl", "Label", 2usize),
            ];
            if let Some(next_role) = fctx.radio_grid(role_items, |v| v == mv_role_idx) {
                *mv_role_idx = next_role;
            }
        }
        col_title.trim().len() <= curvebook_doc::MAX_TITLE_BYTES
    }
}

fn format_env_info() -> String {
    let ver = env!("CARGO_PKG_VERSION");
    let sha = option_env!("CURVEBOOK_BUILD_SHA").unwrap_or("dev");
    format!("CurveBook {ver} ({sha})\nOS: {} ({})", std::env::consts::OS, std::env::consts::ARCH)
}

fn render_feedback_section(
    ui: &mut egui::Ui,
    app: &UiApp,
    tokens: &Tokens,
    body_w: f32,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let is_hc = tokens.mode == crate::theme::UiThemeMode::HighContrast;
    let card_stroke = egui::Stroke::new(tokens.metrics.stroke_thin_pt, if is_hc { tokens.border } else { tokens.card_edge });
    ui.label(
        egui::RichText::new("Feedback & Support").font(crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens)).color(tokens.text_strong),
    );
    ui.add_space(4.0);
    egui::Frame::new()
        .fill(tokens.surface_recessed)
        .stroke(card_stroke)
        .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_lg))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width((body_w - 24.0).max(160.0));
            ui_kit::wrapped_prose(
                ui,
                egui::RichText::new("Found a bug, numerical edge case, or missing workflow? Open an issue on GitHub or email Jakob directly.")
                    .size(tokens.metrics.font_ui_small_pt)
                    .color(tokens.text_muted),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if app_button(
                    ui,
                    meta,
                    AppBtn {
                        widget_id: "dialog.help.github_issues",
                        label: "GitHub Issues ↗",
                        command_id: None,
                        selected: false,
                        enabled: true,
                        disabled_reason: None,
                    },
                    tokens,
                )
                .clicked()
                {
                    intents.push(UiIntent::OpenGitHubIssues);
                }
                if app_button(
                    ui,
                    meta,
                    AppBtn {
                        widget_id: "dialog.help.email",
                        label: "Email jakob@curvebook.org",
                        command_id: None,
                        selected: false,
                        enabled: true,
                        disabled_reason: None,
                    },
                    tokens,
                )
                .clicked()
                {
                    intents.push(UiIntent::OpenHelpEmail);
                }
                let copied_id = egui::Id::unique(("egui_shell_app_modal", "dialog.help.env_copied"));
                let copied = ui.ctx().data(|d| d.get_temp::<bool>(copied_id).unwrap_or(false));
                let copy_lbl = if copied { "Copied Env Info" } else { "Copy Env Info" };
                if app_button(
                    ui,
                    meta,
                    AppBtn {
                        widget_id: "dialog.help.copy_env",
                        label: copy_lbl,
                        command_id: None,
                        selected: false,
                        enabled: true,
                        disabled_reason: None,
                    },
                    tokens,
                )
                .clicked()
                    && !ui.ctx().will_discard()
                {
                    let status = app
                        .write_clipboard_text(&format_env_info())
                        .unwrap_or_else(|err| crate::os_integration::OsAdapterStatus::unavailable("os-pasteboard", err));
                    ui.ctx().data_mut(|d| d.insert_temp(copied_id, status.available));
                }
            });
        });
}

fn render_user_manual_body(
    ui: &mut Ui,
    app: &UiApp,
    tokens: &Tokens,
    body_w: f32,
    meta: &mut FrameInspectMeta,
    section: &mut usize,
    intents: &mut PendingUiIntents,
) {
    const SECTIONS: [(&str, &str); 5] = [
        (
            "1. Tables & Archetypes",
            "CurveBook supports eight scientific table structures: XY (dose-response & curves), Column (one-way groups), Grouped (two-factor designs), Contingency (counts), Survival (time-to-event), Parts of Whole, Multiple Variables (regression, PCA, clustering), and Nested (hierarchical biological/technical units).\n\nUse Insert > Insert Column or Rows… to expand tables cleanly, Change > Decimal Format… to set display precision, and Info sheets to store linked experiment constants.",
        ),
        (
            "2. Variables & Formulas",
            "In Multiple Variables tables, assign roles (Continuous, Categorical, Label), recode categorical levels via Change > Recode Levels…, or add live Calculated Variables (`= [Dose] / [Weight]`).\n\nLive Paste Link and row/column exclusions maintain upstream-to-downstream provenance across the project.",
        ),
        (
            "3. Analyses & Curve Fitting",
            "Use Analyze or the Quick Analysis toolbar presets matched to your active table archetype.\n\nEach Result sheet tracks its source data, parameters, exclusion count, and diagnostics. Click Save as Default for Future Analyses in parameter dialogs to persist statistical method preferences across new analyses. Derived numeric result tables (such as Normalize or Transform) can be extracted or chained into downstream analyses and graphs.",
        ),
        (
            "4. Graphs, Annotations & Text",
            "Select any data table or graph and click Format Graph or Format Points to customize symbols, lines, error bars, and axes — linked Data/MV tables resolve automatically to their graphs.\n\nUse Insert > Insert Object… > Link Constant to embed live Info/Analysis constants inside titles, text boxes, and layout callouts, and use Compact Letter Display or Pairwise Brackets for post-hoc comparisons. Select any Text Box or Layout Callout to adjust font, size, weight, color, and alignment.",
        ),
        (
            "5. Keyboard Shortcuts & Export",
            "Press Cmd/Ctrl+K to open the Command Palette for any action or command ID.\n\nExport publication figures cleanly to SVG, PDF, PNG, TIFF, or EMF, and share tabular data or scripts offline without network dependencies or telemetry.",
        ),
    ];

    if *section >= SECTIONS.len() {
        *section = 0;
    }
    ui.horizontal_wrapped(|ui| {
        for (idx, (tab_lbl, _)) in SECTIONS.iter().enumerate() {
            if app_button(
                ui,
                meta,
                AppBtn {
                    widget_id: &format!("dialog.help.manual.sec.{idx}"),
                    label: tab_lbl,
                    command_id: None,
                    selected: *section == idx,
                    enabled: true,
                    disabled_reason: None,
                },
                tokens,
            )
            .clicked()
            {
                *section = idx;
            }
        }
    });
    ui.add_space(8.0);
    let (heading, body) = SECTIONS[*section];
    ui.label(egui::RichText::new(heading).strong().size(tokens.metrics.font_ui_section_pt));
    ui.add_space(4.0);
    ui.label(egui::RichText::new(body).color(tokens.text_primary));
    ui.add_space(12.0);
    render_feedback_section(ui, app, tokens, body_w, meta, intents);
}

fn render_help_links_body(ui: &mut egui::Ui, app: &UiApp, tokens: &Tokens, body_w: f32, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let entries = [(
        "dialog.help.website",
        crate::egui_shell::icons::IconId::Globe,
        Some(crate::egui_shell::icons::ToolbarIconInk::Cyan),
        "CurveBook Manual ↗",
        "curvebook.org/manual/latest/index.html",
        crate::os_integration::MANUAL_WEBSITE_URL,
        UiIntent::OpenManualWebsite,
    )];

    ui.spacing_mut().item_spacing.y = 8.0;
    let is_hc = tokens.mode == crate::theme::UiThemeMode::HighContrast;
    for (wid, icon_id, ink, title, url_short, full_url, intent) in entries {
        let card_h = 52.0_f32;
        let (rect, mut resp) = ui.allocate_exact_size(egui::Vec2::new(body_w, card_h), egui::Sense::click());
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let hovered = resp.hovered();
        let bg = if hovered { tokens.hover_bg } else { tokens.surface_recessed };
        let stroke = if resp.has_focus() {
            egui::Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
        } else {
            egui::Stroke::new(tokens.metrics.stroke_thin_pt, if is_hc { tokens.border } else { tokens.card_edge })
        };
        ui_kit::paint_rect_snapped(ui.painter(), rect, egui::CornerRadius::same(tokens.metrics.radius_lg), bg, stroke, egui::StrokeKind::Inside);

        let icon_center = egui::Pos2::new(rect.left() + 24.0, rect.center().y);
        let icon_fg = if hovered { tokens.text_strong } else { tokens.icon };
        if let Some(ink) = ink {
            let pal = crate::egui_shell::icons::IconPalette::toolbar_solid(tokens, ink, true, false);
            crate::egui_shell::icons::paint_icon_with_palette_at(
                ui.painter(),
                icon_center,
                20.0,
                icon_id,
                crate::egui_shell::icons::IconWeight::Toolbar,
                pal,
            );
        } else {
            crate::egui_shell::icons::paint_icon_at(ui.painter(), icon_center, 20.0, icon_id, crate::egui_shell::icons::IconWeight::Regular, icon_fg);
        }

        let text_left = rect.left() + 46.0;
        let text_max_w = (rect.right() - 12.0 - text_left).max(40.0);
        let title_col = tokens.text_strong;
        let (title_galley, _) =
            ui_kit::elided_galley(ui.painter(), title, egui::FontId::proportional(tokens.metrics.font_ui_body_pt), title_col, text_max_w, false);
        let sub_text = format!("Opens in browser  ·  {url_short}");
        let (sub_galley, _) = ui_kit::elided_galley(
            ui.painter(),
            &sub_text,
            egui::FontId::proportional(tokens.metrics.font_ui_small_pt),
            tokens.text_muted,
            text_max_w,
            false,
        );
        let total_text_h = title_galley.size().y + 2.0 + sub_galley.size().y;
        let y0 = rect.center().y - total_text_h * 0.5;
        let clip = ui.painter().with_clip_rect(rect.shrink2(egui::Vec2::new(8.0, 2.0)));
        clip.galley(egui::Pos2::new(text_left, y0), title_galley.clone(), title_col);
        clip.galley(egui::Pos2::new(text_left, y0 + title_galley.size().y + 2.0), sub_galley, tokens.text_muted);

        let a11y = format!("{title} (opens in browser)");
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Link, true, a11y.clone()));
        let summary_tip = format!("Opens {full_url} in your browser");
        let resp =
            ui_kit::show_tooltip(&resp, tokens, ui_kit::TooltipSpec { title, shortcut: None, summary: Some(&summary_tip), disabled_reason: None });
        meta.record_response(
            ui,
            &resp,
            crate::egui_shell::FrameInspectEntryInput {
                widget_id: wid,
                role: "link",
                label: title,
                command_id: None,
                value: None,
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::ModalDialog,
                ellipsized: false,
                full_label: None,
            },
        );
        if resp.clicked() {
            intents.push(intent);
        }
    }

    ui.add_space(4.0);
    render_feedback_section(ui, app, tokens, body_w, meta, intents);
}

fn emit_shell_action_commit(dialog: &ShellActionModal, intents: &mut PendingUiIntents) {
    match dialog {
        ShellActionModal::ReorderSheets { section, items, .. } => {
            let order: Vec<String> = items.iter().map(|(id, _)| id.as_str().to_owned()).collect();
            intents.push_exec(curvebook_engine::EngineCommand::SheetReorder(curvebook_engine::cmd::sheet::ReorderSheetParams {
                folder: None,
                section: Some(section_api_name(*section).to_owned()),
                from_index: None,
                to_index: None,
                sheet_id: None,
                index: None,
                order: Some(order),
            }));
        }
        ShellActionModal::RenameSheet { sheet_id, title } => {
            let trimmed = title.trim();
            if !trimmed.is_empty() {
                intents.push_exec(curvebook_engine::EngineCommand::SheetRename(curvebook_engine::cmd::sheet::RenameSheetParams {
                    sheet_id: sheet_id.as_str().to_owned(),
                    title: trimmed.to_owned(),
                }));
            }
        }
        ShellActionModal::DecimalFormat(DecimalFormatModalState::DataTable { sheet_id, is_xy, selected_target, automatic, decimals, .. }) => {
            let dec_val = (!*automatic).then_some(*decimals);
            let (col, x_column) = if *is_xy && *selected_target == 1 {
                (None, Some(true))
            } else if *selected_target > usize::from(*is_xy) {
                let col_idx = selected_target.saturating_sub(1 + usize::from(*is_xy));
                (Some(col_idx), (*is_xy).then_some(false))
            } else {
                (None, None)
            };
            intents.push_exec(curvebook_engine::EngineCommand::TableSetDisplayDecimals(curvebook_engine::cmd::table::SetDisplayDecimalsParams {
                sheet_id: sheet_id.as_str().to_owned(),
                col,
                decimals: dec_val,
                x_column,
            }));
        }
        ShellActionModal::DecimalFormat(DecimalFormatModalState::ResultSheet {
            sheet_id,
            supports_sig_digits,
            is_nonlinear,
            automatic_sig,
            sig_digits,
            p_value_format,
        }) => {
            let params = if *supports_sig_digits {
                let sig_val = if *automatic_sig { Value::Null } else { json!(*sig_digits) };
                let key = if *is_nonlinear { "output_significant_digits" } else { "significant_digits" };
                let mut inner = Map::new();
                inner.insert(String::from(key), sig_val);
                Some(Value::Object(inner))
            } else {
                None
            };
            intents.push_exec(curvebook_engine::EngineCommand::AnalysisUpdateParams(curvebook_engine::cmd::analysis::AnalysisUpdateParams {
                sheet_id: sheet_id.as_str().to_owned(),
                kind: None,
                title: None,
                confidence_percent: None,
                selected_data_sets: None,
                p_value_format: serde_json::to_value(p_value_format).ok(),
                show_significance_stars: None,
                params,
                allow_failed: None,
                extra: Map::new(),
            }));
        }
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
        ShellActionModal::InsertColumnOrRows {
            sheet_id,
            is_mv,
            insert_column,
            row_count,
            at_row,
            insert_rows_at_selection,
            col_title,
            at_col,
            insert_col_at_selection,
            mv_role_idx,
        } => {
            if !*insert_column {
                intents.push_exec(curvebook_engine::EngineCommand::TableInsertRows(curvebook_engine::cmd::table::InsertRowsParams {
                    sheet_id: sheet_id.as_str().to_owned(),
                    at_row: (*insert_rows_at_selection).then_some(*at_row).flatten(),
                    count: Some((*row_count).max(1)),
                }));
            } else {
                let trimmed = col_title.trim();
                let title = (!trimmed.is_empty()).then(|| trimmed.to_owned());
                let at_col = (*insert_col_at_selection).then_some(*at_col).flatten();
                let role =
                    if *is_mv && *mv_role_idx > 0 { Some(String::from(if *mv_role_idx == 1 { "categorical" } else { "label" })) } else { None };
                intents.push_exec(curvebook_engine::EngineCommand::TableInsertColumn(curvebook_engine::cmd::table::InsertColumnParams {
                    sheet_id: sheet_id.as_str().to_owned(),
                    at_col,
                    title,
                    role,
                }));
            }
        }
        ShellActionModal::UserManual { .. } | ShellActionModal::HelpLinks => {}
    }
}
