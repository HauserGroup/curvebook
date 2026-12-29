//! `Change › Decimal Format…` shell action modal for Data Tables and Result Sheets.

use curvebook_doc::{AnalysisKind, PValueFormat, ProjectDocument, SheetId, TableArchetype};
use curvebook_math::SafeClamp;
use egui::{Ui, Vec2};
use serde_json::{Map, Value, json};

use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem, StepperRowSpec};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::shell_actions::ShellActionModal;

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
        /// True when columns disagree on `display_decimals` so `"All Columns"` is mixed.
        all_cols_mixed: bool,
        /// True once the user edits Automatic/Fixed or the decimal count for the active target.
        dirty: bool,
    },
    ResultSheet {
        sheet_id: SheetId,
        supports_sig_digits: bool,
        is_nonlinear: bool,
        automatic_sig: bool,
        sig_digits: u8,
        p_value_format: PValueFormat,
        /// Exact saved significant digits on open so untouched OK skips emitting `AnalysisUpdateParams`
        /// and never clamps an existing value.
        initial_sig_digits: Option<u8>,
        /// Exact saved P-value format on open for net-change detection.
        initial_p_value_format: PValueFormat,
        /// Remembered `(decimals, scientific_below)` for `PValueFormat::Custom` across toggle-away-and-back.
        saved_custom_p_format: (u8, Option<f64>),
        /// True once the user actually edits significant digits.
        sig_dirty: bool,
        /// True once the user actually edits the P-value format or custom decimals.
        p_dirty: bool,
    },
}

/// Typical and below-floor example P values shown beside each format choice.
const P_EXAMPLE_TYPICAL: f64 = 0.0123;
const P_EXAMPLE_TINY: f64 = 0.000_04;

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
        let (all_cols_dec, all_cols_mixed) = {
            let mut iter = is_xy.then_some(x_dec).into_iter().chain(col_decimals.iter().copied());
            match iter.next() {
                Some(first) if iter.all(|d| d == first) => (first, false),
                Some(_) => (None, true),
                None => (None, false),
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
            all_cols_mixed,
            dirty: false,
        }));
    }

    if let Some(rs) = doc.result_sheet(sheet_id) {
        let is_nonlinear = matches!(rs.analysis.kind, AnalysisKind::NonlinearRegression(_));
        let is_descriptive = matches!(rs.analysis.kind, AnalysisKind::DescriptiveStats(_));
        let current_sig = rs.analysis.kind.output_significant_digits();
        let saved_custom_p_format = match rs.analysis.p_value_format {
            PValueFormat::Custom { decimals, scientific_below } => (decimals, scientific_below),
            _ => (4, None),
        };
        return Some(ShellActionModal::DecimalFormat(DecimalFormatModalState::ResultSheet {
            sheet_id: sheet_id.clone(),
            supports_sig_digits: is_nonlinear || is_descriptive,
            is_nonlinear,
            automatic_sig: current_sig.is_none(),
            sig_digits: current_sig.unwrap_or(4),
            p_value_format: rs.analysis.p_value_format,
            initial_sig_digits: current_sig,
            initial_p_value_format: rs.analysis.p_value_format,
            saved_custom_p_format,
            sig_dirty: false,
            p_dirty: false,
        }));
    }
    None
}

pub(super) fn render_decimal_format_body(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    state: &mut DecimalFormatModalState,
) -> bool {
    match state {
        DecimalFormatModalState::DataTable {
            is_xy,
            column_labels,
            target_decimals,
            selected_target,
            automatic,
            decimals,
            all_cols_mixed,
            dirty,
            ..
        } => {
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
                *dirty = false;
            }
            let is_mixed_all = *selected_target == 0 && *all_cols_mixed && !*dirty;
            ui.add_space(6.0);
            let mut fctx = FormCtx::modal(ui, tokens, meta);
            let mode_items = [
                RadioItem::new("dialog.table.decimal_format.auto", "Automatic", true),
                RadioItem::new("dialog.table.decimal_format.fixed", "Fixed Decimal Places", false),
            ];
            if let Some(next_auto) = fctx.radio_grid(mode_items, |v| !is_mixed_all && v == automatic)
                && (is_mixed_all || next_auto != *automatic)
            {
                *automatic = next_auto;
                *dirty = true;
            }
            if !*automatic && !is_mixed_all {
                ui.add_space(4.0);
                let dec_text = decimals.to_string();
                let step = FormCtx::modal(ui, tokens, meta).stepper_row(StepperRowSpec::new(
                    "dialog.table.decimal_format.decimals",
                    "Decimals (0-15)",
                    &dec_text,
                ));
                if step < 0 {
                    *decimals = decimals.saturating_sub(1);
                    *dirty = true;
                } else if step > 0 {
                    *decimals = decimals.saturating_add(1).min(15);
                    *dirty = true;
                }
            }
            true
        }
        DecimalFormatModalState::ResultSheet {
            supports_sig_digits,
            automatic_sig,
            sig_digits,
            p_value_format,
            saved_custom_p_format,
            sig_dirty,
            p_dirty,
            ..
        } => {
            if *supports_sig_digits {
                FormCtx::modal(ui, tokens, meta).section_title(tr(locale, "dialog.decimal_format.sig_digits"));
                ui.add_space(tokens.metrics.space_xxs);
                let mut fctx = FormCtx::modal(ui, tokens, meta);
                if fctx.modal_radio(
                    "dialog.table.decimal_format.sig_auto",
                    tr(locale, "dialog.decimal_format.automatic"),
                    *automatic_sig,
                    &ControlEnablement::enabled(),
                ) && !*automatic_sig
                {
                    *automatic_sig = true;
                    *sig_dirty = true;
                }
                if fctx.modal_radio(
                    "dialog.table.decimal_format.sig_fixed",
                    tr(locale, "dialog.decimal_format.fixed"),
                    !*automatic_sig,
                    &ControlEnablement::enabled(),
                ) && *automatic_sig
                {
                    *automatic_sig = false;
                    *sig_dirty = true;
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
                    if step != 0 {
                        *sig_digits = step_u8(*sig_digits, step).clamp_or_lo(1, 15);
                        *sig_dirty = true;
                    }
                }
                ui.add_space(tokens.metrics.space_lg);
            }
            FormCtx::modal(ui, tokens, meta).section_title(tr(locale, "dialog.decimal_format.p_format"));
            ui.add_space(tokens.metrics.space_xxs);
            let custom_choice = match *p_value_format {
                PValueFormat::Custom { decimals, scientific_below } => {
                    *saved_custom_p_format = (decimals, scientific_below);
                    PValueFormat::Custom { decimals, scientific_below }
                }
                _ => PValueFormat::Custom { decimals: saved_custom_p_format.0, scientific_below: saved_custom_p_format.1 },
            };
            // Each choice shows how a typical and a very small P value would read, produced by the
            // same formatter the result sheet uses, so the examples can never drift from the output.
            let choices = [
                ("dialog.table.decimal_format.p_4dec", "dialog.decimal_format.p_four_decimal", PValueFormat::FourDecimal),
                ("dialog.table.decimal_format.p_apa", "dialog.decimal_format.p_apa", PValueFormat::Apa),
                ("dialog.table.decimal_format.p_nejm", "dialog.decimal_format.p_nejm", PValueFormat::Nejm),
                ("dialog.table.decimal_format.p_custom", "dialog.decimal_format.custom", custom_choice),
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
                        let ex_resp = grid.label(egui::RichText::new(&example).font(body_font.clone()).color(tokens.text_muted));
                        if widget_id == "dialog.table.decimal_format.p_custom" {
                            FormCtx::modal(grid, tokens, meta).record_modal(
                                &ex_resp,
                                "dialog.table.decimal_format.p_custom.example",
                                "label",
                                &example,
                                Some(example.clone()),
                                true,
                            );
                        }
                        grid.end_row();
                    }
                });
            if let Some(next) = picked
                && std::mem::discriminant(&next) != std::mem::discriminant(p_value_format)
            {
                *p_value_format = next;
                *p_dirty = true;
            }
            if let PValueFormat::Custom { decimals, scientific_below } = p_value_format {
                let p_text = decimals.to_string();
                let step = indented_stepper(
                    ui,
                    tokens,
                    meta,
                    "dialog.table.decimal_format.p_decimals",
                    tr(locale, "dialog.decimal_format.decimal_places"),
                    &p_text,
                );
                if step != 0 {
                    *decimals = step_u8(*decimals, step).clamp_or_lo(1, 15);
                    *saved_custom_p_format = (*decimals, *scientific_below);
                    *p_dirty = true;
                }
            }
            true
        }
    }
}

pub(super) fn emit_decimal_format_commit(state: &DecimalFormatModalState, intents: &mut PendingUiIntents) {
    match state {
        DecimalFormatModalState::DataTable {
            sheet_id, is_xy, target_decimals, all_cols_mixed, selected_target, automatic, decimals, dirty, ..
        } => {
            if !*dirty {
                return;
            }
            let dec_val = (!*automatic).then_some(*decimals);
            let initial_dec = target_decimals.get(*selected_target).copied().flatten();
            let is_mixed_all_target = *selected_target == 0 && *all_cols_mixed;
            if !is_mixed_all_target && dec_val == initial_dec {
                return;
            }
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
        DecimalFormatModalState::ResultSheet {
            sheet_id,
            supports_sig_digits,
            is_nonlinear,
            automatic_sig,
            sig_digits,
            p_value_format,
            initial_sig_digits,
            initial_p_value_format,
            sig_dirty,
            p_dirty,
            ..
        } => {
            let next_sig = (!*automatic_sig).then_some(*sig_digits);
            let sig_changed = *supports_sig_digits && *sig_dirty && next_sig != *initial_sig_digits;
            let p_changed = *p_dirty && p_value_format != initial_p_value_format;
            if !sig_changed && !p_changed {
                return;
            }
            let params = if sig_changed {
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
                p_value_format: p_changed.then(|| serde_json::to_value(p_value_format).ok()).flatten(),
                params,
                ..Default::default()
            }));
        }
    }
}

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
