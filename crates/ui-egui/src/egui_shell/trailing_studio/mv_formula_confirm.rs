//! Confirmation modal for overwriting entered MV cells with a formula (`EW-A06`) and
//! searchable variable insertion list with column references and caret insertion (`EW-A07`).

use curvebook_doc::{DataSheet, MultipleVariablesTable, ProjectDocument, SheetId, TableArchetype, VariableSource, default_column_label};
use curvebook_math::SafeClamp;
use curvebook_ui_nav::search_match::matches_filter;
use egui::{Id, Key, Modifiers, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::inspect_bridge::ModalCaptureReport;
use crate::egui_shell::ui_kit::{ButtonRole, ButtonSpec, ModalFrameCtx, ModalShellSpec, button, secondary_button, show_modal_shell};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, widgets};
use crate::inspect::ZLayer;
use crate::tr;

use super::helpers::{StudioChipSpec, effective_disabled_reason, studio_chip, studio_subheader_with_tooltip};
use super::mv_formula::{role_label, unique_new_calc_title};
use super::{MvFormulaStudioState, MvOperandHighlight, TrailingStudioContext};

/// Pending confirmation state before overwriting a nonempty `Entered` MV column with a formula.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormulaOverwriteConfirmState {
    pub sheet_id: SheetId,
    pub col: usize,
    pub target_title: String,
    pub requested_title: Option<String>,
    pub new_col_title: String,
    pub formula: String,
    pub entered_cell_count: usize,
    pub excluded_cell_count: usize,
    pub close_formula_bar_on_commit: bool,
}

/// Inspect the target of a `table.setCalculatedVariable` edit and return confirmation state iff it
/// would replace one or more entered cells in an existing `VariableSource::Entered` column.
#[must_use]
pub fn check_formula_overwrite_target(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    col: Option<usize>,
    title: Option<&str>,
    formula: &str,
    close_formula_bar_on_commit: bool,
) -> Option<FormulaOverwriteConfirmState> {
    let ds = doc.data_sheet(sheet_id)?;
    if ds.frozen {
        return None;
    }
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return None;
    };
    let resolved_col = match col {
        Some(idx) if idx < mv.variables.len() => idx,
        Some(_) => return None,
        None => title.and_then(|t| mv.find_variable(t))?,
    };
    let var = mv.variables.get(resolved_col)?;
    if !matches!(var.source, VariableSource::Entered) {
        return None;
    }
    let entered_cell_count = var.cells.iter().filter(|c| c.has_entry()).count();
    let excluded_cell_count = var.cells.iter().filter(|c| c.excluded).count();
    if entered_cell_count == 0 {
        return None;
    }
    let requested_title = title.map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    let desired_title = requested_title.as_deref().unwrap_or(&var.title);
    let new_col_title = unique_new_calc_title(mv, desired_title);
    Some(FormulaOverwriteConfirmState {
        sheet_id: sheet_id.clone(),
        col: resolved_col,
        target_title: var.title.clone(),
        requested_title,
        new_col_title,
        formula: formula.trim().to_owned(),
        entered_cell_count,
        excluded_cell_count,
        close_formula_bar_on_commit,
    })
}

/// Insert `token` into `draft` at `caret_char` (character index) without discarding existing text,
/// returning the updated caret character position.
pub(super) fn insert_at_caret(draft: &mut String, caret_char: Option<usize>, token: &str, add_leading_space: bool) -> usize {
    let total_chars = draft.chars().count();
    let idx = caret_char.unwrap_or(total_chars).min(total_chars);
    let byte_idx = draft.char_indices().nth(idx).map_or(draft.len(), |(b, _)| b);
    let before = draft.get(..byte_idx).unwrap_or(draft.as_str());
    let needs_space = add_leading_space && !before.is_empty() && !before.ends_with(['(', ' ', '+', '-', '*', '/', '=', ',']);
    let mut inserted = String::with_capacity(usize::from(needs_space) + token.len());
    if needs_space {
        inserted.push(' ');
    }
    inserted.push_str(token);
    draft.insert_str(byte_idx, &inserted);
    idx + inserted.chars().count()
}

/// Render the searchable MV variable insertion list showing column reference tags, titles, and roles (`EW-A07`).
pub(super) fn render_mv_variable_insertion_list(
    ui: &mut egui::Ui,
    ds: &DataSheet,
    mv: &MultipleVariablesTable,
    mv_state: &mut MvFormulaStudioState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let editable = ctx_in.enabled && !ds.frozen;
    let frozen_reason = ds.frozen.then_some(tr(locale, "studio.disabled.sheet_frozen_ro"));

    ui.add_space(tokens.metrics.space_xs);
    let var_filter_id = ui.make_persistent_id("inspector.mv.var_filter");
    let var_filter_hint = tr(locale, "mv.panel.search_vars");
    let var_filter_disabled = effective_disabled_reason(ctx_in.enabled, None, locale);
    let enabled = ctx_in.enabled;
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let var_filter_h = tokens.metrics.min_hit_target_pt;
    let var_filter_top = ui.cursor().top();
    let var_filter_focused = ui.ctx().memory(|m| m.has_focus(var_filter_id));
    if !var_filter_focused && (var_filter_top >= vis_clip.bottom() || var_filter_top + var_filter_h <= vis_clip.top()) {
        ui.allocate_space(Vec2::new(ui.available_width().max(72.0), var_filter_h));
    } else {
        ui.horizontal(|row| {
            row.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
            studio_subheader_with_tooltip(row, tokens, tr(locale, "mv.panel.column_vars"), tr(locale, "tooltip.studio.mv.column_vars"));
            let filter_w = row.available_width().max(72.0);
            let mut var_filter_edit = crate::egui_shell::ui_kit::singleline_text_edit(&mut mv_state.var_filter)
                .id(var_filter_id)
                .desired_width(filter_w)
                .hint_text(var_filter_hint);
            if !ctx_in.enabled {
                var_filter_edit = var_filter_edit.interactive(false);
            }
            let var_filter_resp = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| ui.add(var_filter_edit));
            var_filter_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, enabled, String::from(var_filter_hint)));
            FormCtx::workspace(row, tokens, meta).record_visible(
                &var_filter_resp,
                crate::egui_shell::FrameInspectEntryInput::new("inspector.mv.var_filter", "textbox", var_filter_hint)
                    .value(Some(json!(mv_state.var_filter)))
                    .enabled(ctx_in.enabled)
                    .disabled_reason(var_filter_disabled),
            );
        });
    }

    ui.add_space(tokens.metrics.space_xs);
    let var_scroll_h = super::helpers::SECTION_BTN_H + 2.0 * tokens.metrics.space_xs;
    let var_inner_max_w = (ui.available_width() - super::helpers::SCROLL_BAR_RESERVE_PT).max(120.0);
    let var_scroll_top = ui.cursor().top();
    let avail_vis_h = (vis_clip.bottom() - var_scroll_top).max(0.0);
    if var_scroll_top + var_scroll_h <= vis_clip.top() || avail_vis_h < 40.0_f32.min(var_scroll_h) {
        ui.allocate_space(Vec2::new(var_inner_max_w + super::helpers::SCROLL_BAR_RESERVE_PT, var_scroll_h));
    } else {
        let clamped_h = var_scroll_h.min(avail_vis_h);
        let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(ui, tokens);
        let scroll_out = egui::ScrollArea::vertical()
            .id_salt("egui_shell.mv_var_list.scroll")
            .min_scrolled_height(0.0)
            .max_height(clamped_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                saved_scroll.restore(ui);
                ui.set_max_width(var_inner_max_w);
                let mut matched_any = false;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(tokens.metrics.space_xs, tokens.metrics.space_xs);
                    let max_w = var_inner_max_w.max(96.0);
                    for (idx, var) in mv.variables.iter().enumerate() {
                        let col_ref = format!("Col {}", default_column_label(idx));
                        let role_txt = role_label(locale, var.role);
                        if !matches_filter(&mv_state.var_filter, &[col_ref.as_str(), var.title.as_str(), role_txt]) {
                            continue;
                        }
                        matched_any = true;
                        let hl = mv_state.operand_highlights.iter().find(|h| h.variable_index == idx).map(MvOperandHighlight::color32);
                        let wid = format!("inspector.mv.insert_var.{idx}");
                        let chip_label = format!("{col_ref} · [{}] · {role_txt}", var.title);
                        let r = studio_chip(
                            ui,
                            tokens,
                            meta,
                            &StudioChipSpec::new(&wid, &chip_label, tr(locale, "studio.tip.mv_insert_var"), max_w, editable)
                                .with_operand_highlight(hl)
                                .with_disabled_reason(frozen_reason),
                        );
                        if r {
                            let token = format!("[{}]", var.title);
                            let next_caret = insert_at_caret(&mut mv_state.formula_draft, mv_state.formula_caret, &token, true);
                            mv_state.formula_caret = Some(next_caret);
                            mv_state.draft_dirty = true;
                        }
                    }
                });
                if !matched_any {
                    widgets::dim_name(ui, "No matching variables.");
                }
            });
        saved_scroll.restore(ui);
        crate::egui_shell::ui_kit::paint_vertical_scroll_overflow_cue(
            ui,
            tokens,
            scroll_out.inner_rect,
            scroll_out.content_size,
            scroll_out.state.clamped_offset(),
        );
    }
}

/// Render the confirmation modal shown when a formula targets a nonempty `Entered` column (`EW-A06`).
pub fn render_formula_overwrite_confirm_modal(
    ctx: &egui::Context,
    app: &UiApp,
    mv_state: &mut MvFormulaStudioState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let Some(confirm) = mv_state.overwrite_confirm.clone() else {
        return ModalCaptureReport::default();
    };
    let doc = app.document();
    // Dismiss automatically if the sheet/column became unavailable, frozen, empty, or already Calculated.
    let still_needed = check_formula_overwrite_target(
        doc,
        &confirm.sheet_id,
        Some(confirm.col),
        confirm.requested_title.as_deref(),
        &confirm.formula,
        confirm.close_formula_bar_on_commit,
    );
    let Some(live_confirm) = still_needed else {
        mv_state.overwrite_confirm = None;
        return ModalCaptureReport::default();
    };
    if live_confirm.entered_cell_count != confirm.entered_cell_count
        || live_confirm.excluded_cell_count != confirm.excluded_cell_count
        || live_confirm.target_title != confirm.target_title
        || live_confirm.requested_title != confirm.requested_title
    {
        mv_state.overwrite_confirm = Some(live_confirm.clone());
    }

    let locale = app.locale.as_str();
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        mv_state.overwrite_confirm = None;
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        return ModalCaptureReport::default();
    }
    let enter_creates_new = crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter);

    let mut close_confirm = false;
    let mut create_new = enter_creates_new;
    let mut overwrite = false;
    let modal_w = (ctx.content_rect().width() - 48.0).clamp_or_lo(300.0, 480.0);

    let mut spec =
        ModalShellSpec::new(Id::unique("mv_formula_overwrite_confirm_modal"), "dialog.mv_formula_overwrite_confirm", "Overwrite Entered Data?");
    spec.min_size = Vec2::new(modal_w, 0.0);
    spec.max_size = Vec2::new(modal_w, 0.0);
    spec.use_window_frame = true;
    spec.header_bottom_space = tokens.metrics.space_md;
    spec.footer_separator = true;

    let count = live_confirm.entered_cell_count;
    let noun = if count == 1 { "cell" } else { "cells" };
    let mut shared = (&mut close_confirm, &mut create_new, &mut overwrite);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut shared,
        |_, _, _| {},
        |ui, _w, _h, _meta, _shared| {
            ui.add(
                egui::Label::new(format!(
                    "Column \"{}\" contains {count} manually entered {noun}. Applying this formula in place will replace those values.",
                    live_confirm.target_title
                ))
                .wrap(),
            );
            if live_confirm.excluded_cell_count > 0 {
                let excl = live_confirm.excluded_cell_count;
                let excl_noun = if excl == 1 { "exclusion" } else { "exclusions" };
                ui.add_space(tokens.metrics.space_xs);
                ui.add(
                    egui::Label::new(egui::RichText::new(format!("{excl} {excl_noun} in this column will be cleared.")).color(tokens.warning)).wrap(),
                );
            }
            ui.add_space(tokens.metrics.space_sm);
            ui.add(
                egui::Label::new(format!(
                    "Recommended: create a new calculated column \"{}\" to keep your entered data intact.",
                    live_confirm.new_col_title
                ))
                .wrap(),
            );
            ui.add_space(tokens.metrics.space_sm);
            let undo_key = if cfg!(target_os = "macos") { "Cmd+Z" } else { "Ctrl+Z" };
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "Overwriting is a single undoable step ({undo_key} restores all entered cells and exclusion notes)."
                    ))
                    .small()
                    .color(tokens.text_muted),
                )
                .wrap(),
            );
        },
        |ui, meta, (close_ref, create_ref, overwrite_ref)| {
            let wrap_footer = ui.ctx().content_rect().width() < 640.0;
            // Place destructive Overwrite Column on the leading side, separated from Cancel and the safe primary default.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = tokens.metrics.space_sm;
                let (_, overwrite_clicked) = button(
                    ui,
                    tokens,
                    Some(&mut *meta),
                    ButtonRole::DestructiveSecondary,
                    ButtonSpec {
                        widget_id: "mv.overwrite_confirm.overwrite",
                        command_id: Some("table.setCalculatedVariable"),
                        value: Some(json!({
                            "sheet_id": live_confirm.sheet_id.as_str(),
                            "col": live_confirm.col,
                            "overwrite_entered": true,
                        })),
                        z_layer: ZLayer::ModalDialog,
                        ..ButtonSpec::new("Overwrite Column")
                    },
                );
                if overwrite_clicked {
                    **overwrite_ref = true;
                    **close_ref = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(wrap_footer), |ui| {
                    ui.spacing_mut().item_spacing.x = tokens.metrics.space_sm;
                    // Primary safe default first (rightmost in RTL footer / Enter key).
                    let (_, new_clicked) = button(
                        ui,
                        tokens,
                        Some(&mut *meta),
                        ButtonRole::Primary,
                        ButtonSpec {
                            widget_id: "mv.overwrite_confirm.create_new",
                            command_id: Some("table.setCalculatedVariable"),
                            value: Some(json!({ "sheet_id": live_confirm.sheet_id.as_str(), "title": live_confirm.new_col_title })),
                            strong_text: true,
                            z_layer: ZLayer::ModalDialog,
                            ..ButtonSpec::new("Create New Calculated Column")
                        },
                    );
                    if new_clicked {
                        **create_ref = true;
                        **close_ref = true;
                    }
                    let (_, cancel_clicked) = secondary_button(
                        ui,
                        tokens,
                        Some(&mut *meta),
                        ButtonSpec {
                            widget_id: "mv.overwrite_confirm.cancel",
                            z_layer: ZLayer::ModalDialog,
                            ..ButtonSpec::new(tr(locale, "btn.cancel"))
                        },
                    );
                    if cancel_clicked {
                        **close_ref = true;
                    }
                });
            });
        },
    );

    if create_new {
        mv_state.draft_dirty = false;
        mv_state.added_title = Some(live_confirm.new_col_title.clone());
        intents.push_engine(
            "table.setCalculatedVariable",
            json!({
                "sheet_id": live_confirm.sheet_id.as_str(),
                "title": live_confirm.new_col_title,
                "formula": live_confirm.formula,
            }),
        );
        if live_confirm.close_formula_bar_on_commit {
            intents.push(UiIntent::CancelFormulaBar);
        }
        close_confirm = true;
    } else if overwrite {
        let final_title = live_confirm.requested_title.as_deref().unwrap_or(&live_confirm.target_title);
        mv_state.draft_dirty = false;
        intents.push_engine(
            "table.setCalculatedVariable",
            json!({
                "sheet_id": live_confirm.sheet_id.as_str(),
                "col": live_confirm.col,
                "title": final_title,
                "formula": live_confirm.formula,
                "overwrite_entered": true,
            }),
        );
        if live_confirm.close_formula_bar_on_commit {
            intents.push(UiIntent::CancelFormulaBar);
        }
        close_confirm = true;
    }
    if close_confirm {
        mv_state.overwrite_confirm = None;
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
    }
    out.capture
}
