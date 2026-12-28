//! Compact `Fill Series…` modal dialog (`R34.8`).

use std::borrow::Cow;
use std::collections::BTreeMap;

use curvebook_doc::{MAX_ROWS, ProjectDocument, SheetId, TableArchetype, VariableSource, XColumnMode, default_column_label, validate_title};
use curvebook_engine::cmd::table::{FillSeriesParams, FillSeriesProgression, FillSeriesTarget};
use curvebook_math::SafeClamp;
use egui::{Id, RichText, Ui};

use crate::UiApp;
use crate::grid_view::format_localized_draft_f64;
use crate::i18n::{LocalePreset, tr};

use super::super::form_ctx::{FormCtx, NumericBounds, NumericFieldSpec, RadioItem, StepperRowSpec};
use super::super::ui_kit::{self, ButtonRole, egui_button};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::shell_actions::ShellActionModal;

const START_VAL_DRAFT_SALT: &str = "dialog.table.fill_series.start_value.draft";
const STEP_VAL_DRAFT_SALT: &str = "dialog.table.fill_series.step.draft";

/// Selectable destination row in the `Fill Series…` target dropdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillSeriesTargetChoice {
    pub target: FillSeriesTarget,
    pub label: String,
    pub disabled_reason: Option<String>,
}

/// Interactive state for the `Fill Series…` shell action modal.
#[derive(Debug, Clone, PartialEq)]
pub struct FillSeriesModalState {
    pub sheet_id: SheetId,
    pub targets: Vec<FillSeriesTargetChoice>,
    pub selected_target_idx: usize,
    pub start_row: usize,
    pub count: usize,
    pub start_value: f64,
    pub step: f64,
    pub progression: FillSeriesProgression,
    pub prefix: String,
    pub suffix: String,
    pub numeric_field_errors: BTreeMap<String, String>,
}

/// Clear transient `egui` temp text drafts when the Fill Series modal closes (`Pitfall #25`).
pub(super) fn clear_fill_series_ephemeral_state(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.remove::<String>(Id::unique(START_VAL_DRAFT_SALT));
        d.remove::<String>(Id::unique(STEP_VAL_DRAFT_SALT));
    });
}

/// Build [`ShellActionModal::FillSeries`] pre-targeted at the active cell or requested target.
#[must_use]
pub fn build_fill_series_modal(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    preferred_target: Option<FillSeriesTarget>,
    start_row: usize,
    default_count: usize,
    locale: &str,
) -> Option<ShellActionModal> {
    let ds = doc.data_sheet(sheet_id)?;
    let mut targets: Vec<FillSeriesTargetChoice> = Vec::new();
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let x_title = xy.x_title.trim();
            let label = if x_title.is_empty() || x_title.eq_ignore_ascii_case("X") { String::from("X Column") } else { format!("X ({x_title})") };
            let disabled_reason =
                matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }).then(|| tr(locale, "dialog.fill_series.err_generated_x").to_owned());
            targets.push(FillSeriesTargetChoice { target: FillSeriesTarget::XColumn { subcol: None }, label, disabled_reason });
        }
        TableArchetype::Survival(sv) => {
            let t_title = if sv.time_title.trim().is_empty() { String::from("Time") } else { sv.time_title.clone() };
            targets.push(FillSeriesTargetChoice {
                target: FillSeriesTarget::XColumn { subcol: None },
                label: format!("Time: {t_title}"),
                disabled_reason: None,
            });
        }
        _ => {}
    }

    let col_count = ds.archetype.column_count();
    for col in 0..col_count {
        let raw_title = ds.archetype.column_title(col).map(str::trim).unwrap_or("");
        let letter = default_column_label(col);
        let label = if raw_title.is_empty() || raw_title.eq_ignore_ascii_case(&letter) {
            format!("Column {letter}")
        } else {
            format!("{letter}: {raw_title}")
        };
        let disabled_reason = match &ds.archetype {
            TableArchetype::MultipleVariables(mv) if mv.variables.get(col).is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. })) => {
                Some(tr(locale, "dialog.fill_series.err_calculated_col").to_owned())
            }
            _ => None,
        };
        targets.push(FillSeriesTargetChoice { target: FillSeriesTarget::DataColumn { col, subcol: None }, label, disabled_reason });
    }

    let row_titles_lbl = if matches!(ds.archetype, TableArchetype::PartsOfWhole(_)) {
        tr(locale, "dialog.fill_series.target_slice_labels").to_owned()
    } else {
        tr(locale, "dialog.fill_series.target_row_titles").to_owned()
    };
    targets.push(FillSeriesTargetChoice { target: FillSeriesTarget::RowTitles, label: row_titles_lbl, disabled_reason: None });

    let selected_target_idx = preferred_target
        .and_then(|pref| match pref {
            FillSeriesTarget::XColumn { .. } => targets.iter().position(|c| matches!(c.target, FillSeriesTarget::XColumn { .. })),
            FillSeriesTarget::DataColumn { col, .. } => {
                targets.iter().position(|c| matches!(c.target, FillSeriesTarget::DataColumn { col: c_idx, .. } if c_idx == col))
            }
            FillSeriesTarget::RowTitles => targets.iter().position(|c| matches!(c.target, FillSeriesTarget::RowTitles)),
        })
        .or_else(|| targets.iter().position(|c| c.disabled_reason.is_none()))
        .unwrap_or(0);

    let count = default_count.clamp_or_lo(1, MAX_ROWS);
    Some(ShellActionModal::FillSeries(FillSeriesModalState {
        sheet_id: sheet_id.clone(),
        targets,
        selected_target_idx,
        start_row: start_row.min(MAX_ROWS.saturating_sub(1)),
        count,
        start_value: 1.0,
        step: 1.0,
        progression: FillSeriesProgression::Arithmetic,
        prefix: String::new(),
        suffix: String::new(),
        numeric_field_errors: BTreeMap::new(),
    }))
}

fn eval_series_at(start_value: f64, step: f64, progression: FillSeriesProgression, i: usize) -> Option<f64> {
    let raw = match progression {
        FillSeriesProgression::Arithmetic => {
            #[allow(clippy::cast_precision_loss)]
            let idx_f = i as f64;
            start_value + idx_f * step
        }
        FillSeriesProgression::Geometric => {
            let exp = i32::try_from(i).ok()?;
            let factor = step.powi(exp);
            if !factor.is_finite() {
                return None;
            }
            start_value * factor
        }
    };
    raw.is_finite().then_some(if raw == 0.0 { 0.0 } else { raw })
}

/// Validate current modal parameters and build an $O(1)$ live preview string of the first 5 + last values.
pub(crate) fn fill_series_preview_text(state: &FillSeriesModalState, locale: &str, locale_preset: &LocalePreset) -> Result<String, String> {
    if let Some(choice) = state.targets.get(state.selected_target_idx)
        && let Some(ref reason) = choice.disabled_reason
    {
        return Err(reason.clone());
    }
    if let Some(first_err) = state.numeric_field_errors.values().next() {
        return Err(first_err.clone());
    }
    if state.count == 0 {
        return Err(tr(locale, "dialog.fill_series.err_count").to_owned());
    }
    if state.start_row.saturating_add(state.count) > MAX_ROWS {
        return Err(tr(locale, "dialog.fill_series.err_row_limit").to_owned());
    }
    if !state.start_value.is_finite() || !state.step.is_finite() {
        return Err(tr(locale, "dialog.fill_series.err_finite").to_owned());
    }
    if state.step == 0.0 {
        return Err(tr(locale, "dialog.fill_series.err_step_zero").to_owned());
    }
    if state.progression == FillSeriesProgression::Geometric {
        if state.start_value == 0.0 {
            return Err(tr(locale, "dialog.fill_series.err_geom_start").to_owned());
        }
        if state.step <= 0.0 {
            return Err(tr(locale, "dialog.fill_series.err_geom_step").to_owned());
        }
    }

    let is_row_titles = state.targets.get(state.selected_target_idx).is_some_and(|c| matches!(c.target, FillSeriesTarget::RowTitles));
    let fmt_item = |v: f64| -> Result<String, String> {
        if is_row_titles {
            let s = format!("{}{v}{}", state.prefix, state.suffix);
            validate_title(&s).map_err(|e| e.to_string())?;
            Ok(s)
        } else {
            Ok(format_localized_draft_f64(v, locale_preset))
        }
    };

    let head_count = state.count.min(5);
    let mut parts: Vec<String> = Vec::with_capacity(6);
    for i in 0..head_count {
        let v = eval_series_at(state.start_value, state.step, state.progression, i)
            .ok_or_else(|| tr(locale, "dialog.fill_series.err_overflow").to_owned())?;
        parts.push(fmt_item(v)?);
    }
    let last_val = eval_series_at(state.start_value, state.step, state.progression, state.count - 1)
        .ok_or_else(|| tr(locale, "dialog.fill_series.err_overflow").to_owned())?;
    if state.count == 6 {
        parts.push(fmt_item(last_val)?);
        Ok(parts.join(", "))
    } else if state.count > 6 {
        let last_str = fmt_item(last_val)?;
        Ok(format!("{}, \u{2026}, {last_str}", parts.join(", ")))
    } else {
        Ok(parts.join(", "))
    }
}

pub(super) fn render_fill_series_body(
    ui: &mut Ui,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    state: &mut FillSeriesModalState,
) -> bool {
    let locale_preset = &app.locale_preset;

    // Target selector
    let target_lbl = tr(locale, "dialog.fill_series.target");
    ui.label(target_lbl);
    let selected_text = state.targets.get(state.selected_target_idx).map_or("", |c| c.label.as_str()).to_owned();
    let dd_val = selected_text.clone();
    let dd = crate::egui_shell::widgets::dropdown("dialog.table.fill_series.target", selected_text)
        .emphasized_border(true)
        .accessible_name(target_lbl)
        .show_ui(ui, |ui| {
            for (idx, choice) in state.targets.iter().enumerate() {
                if ui.add(egui_button(ui, &choice.label, ButtonRole::Toggle, state.selected_target_idx == idx)).clicked() {
                    state.selected_target_idx = idx;
                }
            }
        });
    FormCtx::modal(ui, tokens, meta).record_modal(&dd.response, "dialog.table.fill_series.target", "combobox", target_lbl, Some(dd_val), true);

    ui.add_space(6.0);

    // Progression radio group
    let prog_title = tr(locale, "dialog.fill_series.progression");
    let arith_lbl = tr(locale, "dialog.fill_series.progression_arithmetic");
    let geom_lbl = tr(locale, "dialog.fill_series.progression_geometric");
    {
        let mut fctx = FormCtx::modal(ui, tokens, meta);
        fctx.section_title(prog_title);
        let items = [
            RadioItem::new("dialog.table.fill_series.progression.arithmetic", arith_lbl, FillSeriesProgression::Arithmetic),
            RadioItem::new("dialog.table.fill_series.progression.geometric", geom_lbl, FillSeriesProgression::Geometric),
        ];
        if let Some(next_prog) = fctx.radio_grid(items, |v| *v == state.progression) {
            state.progression = next_prog;
            if next_prog == FillSeriesProgression::Geometric && state.step == 1.0 {
                state.step = 2.0;
                ui.ctx().data_mut(|d| {
                    d.insert_temp(Id::unique(STEP_VAL_DRAFT_SALT), format_localized_draft_f64(state.step, locale_preset));
                });
            }
        }
    }

    ui.add_space(6.0);

    // Start row & Count steppers
    let start_row_text = (state.start_row + 1).to_string();
    let start_step = FormCtx::modal(ui, tokens, meta).stepper_row(StepperRowSpec::new(
        "dialog.table.fill_series.start_row",
        tr(locale, "dialog.fill_series.start_row"),
        &start_row_text,
    ));
    if start_step < 0 {
        state.start_row = state.start_row.saturating_sub(1);
    } else if start_step > 0 {
        state.start_row = state.start_row.saturating_add(1).min(MAX_ROWS.saturating_sub(1));
    }

    let count_text = state.count.to_string();
    let count_step = FormCtx::modal(ui, tokens, meta).stepper_row(StepperRowSpec::new(
        "dialog.table.fill_series.count",
        tr(locale, "dialog.fill_series.count"),
        &count_text,
    ));
    if count_step < 0 {
        state.count = state.count.saturating_sub(1).clamp_or_lo(1, MAX_ROWS);
    } else if count_step > 0 {
        state.count = state.count.saturating_add(1).clamp_or_lo(1, MAX_ROWS);
    }

    ui.add_space(6.0);

    // Start value & Step localized numeric inputs
    let start_val_lbl = tr(locale, "dialog.fill_series.start_value");
    let step_lbl = if state.progression == FillSeriesProgression::Geometric {
        tr(locale, "dialog.fill_series.step_ratio")
    } else {
        tr(locale, "dialog.fill_series.step")
    };
    let finite_err = tr(locale, "dialog.fill_series.err_finite");
    ui.horizontal(|ui| {
        if let Some(parsed) = FormCtx::modal(ui, tokens, meta).f64_input(
            NumericFieldSpec {
                widget_id: "dialog.table.fill_series.start_value",
                error_key: "start_value",
                draft_id: Id::unique(START_VAL_DRAFT_SALT),
                label: start_val_lbl,
                width_pt: 96.0,
                bounds: NumericBounds::AnyFinite,
                invalid_message: Cow::Borrowed(finite_err),
            },
            state.start_value,
            locale_preset,
            &mut state.numeric_field_errors,
        ) {
            state.start_value = parsed;
        }
        ui.add_space(10.0);
        if let Some(parsed) = FormCtx::modal(ui, tokens, meta).f64_input(
            NumericFieldSpec {
                widget_id: "dialog.table.fill_series.step",
                error_key: "step",
                draft_id: Id::unique(STEP_VAL_DRAFT_SALT),
                label: step_lbl,
                width_pt: 96.0,
                bounds: NumericBounds::AnyFinite,
                invalid_message: Cow::Borrowed(finite_err),
            },
            state.step,
            locale_preset,
            &mut state.numeric_field_errors,
        ) {
            state.step = parsed;
        }
    });

    // Optional Prefix / Suffix for Row Titles target
    let is_row_titles = state.targets.get(state.selected_target_idx).is_some_and(|c| matches!(c.target, FillSeriesTarget::RowTitles));
    if is_row_titles {
        ui.add_space(6.0);
        let prefix_lbl = tr(locale, "dialog.fill_series.prefix");
        let suffix_lbl = tr(locale, "dialog.fill_series.suffix");
        ui.horizontal(|ui| {
            ui.label(prefix_lbl);
            let p_resp = ui_kit::input_border_scope(ui, tokens, |ui| ui.add(ui_kit::singleline_text_edit(&mut state.prefix).desired_width(96.0)));
            FormCtx::modal(ui, tokens, meta).record_input(&p_resp, "dialog.table.fill_series.prefix", prefix_lbl, &state.prefix, true);
            ui.add_space(8.0);
            ui.label(suffix_lbl);
            let s_resp = ui_kit::input_border_scope(ui, tokens, |ui| ui.add(ui_kit::singleline_text_edit(&mut state.suffix).desired_width(96.0)));
            FormCtx::modal(ui, tokens, meta).record_input(&s_resp, "dialog.table.fill_series.suffix", suffix_lbl, &state.suffix, true);
        });
    }

    // Live preview card (first 5 + last values) or inline validation message
    ui.add_space(8.0);
    let preview_lbl = tr(locale, "dialog.fill_series.preview");
    FormCtx::modal(ui, tokens, meta).section_title(preview_lbl);
    let preview_result = fill_series_preview_text(state, locale, locale_preset);
    let frame = egui::Frame::NONE
        .fill(tokens.surface_recessed)
        .stroke(egui::Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 8));
    let frame_resp = frame.show(ui, |ui| {
        ui.set_min_width((ui.available_width() - 4.0).max(160.0));
        match &preview_result {
            Ok(text) => {
                ui.add(egui::Label::new(RichText::new(text).monospace().color(tokens.text_primary)).wrap());
            }
            Err(err) => {
                ui.add(egui::Label::new(RichText::new(err).small().color(tokens.error)).wrap());
            }
        }
    });
    let preview_val = preview_result.as_ref().ok().cloned();
    FormCtx::modal(ui, tokens, meta).record_modal(&frame_resp.response, "dialog.table.fill_series.preview", "status", preview_lbl, preview_val, true);

    preview_result.is_ok()
}

pub(super) fn emit_fill_series_commit(state: &FillSeriesModalState, intents: &mut PendingUiIntents) {
    let Some(choice) = state.targets.get(state.selected_target_idx) else {
        return;
    };
    if choice.disabled_reason.is_some() {
        return;
    }
    let is_row_titles = matches!(choice.target, FillSeriesTarget::RowTitles);
    let prefix = if is_row_titles && !state.prefix.is_empty() { Some(state.prefix.clone()) } else { None };
    let suffix = if is_row_titles && !state.suffix.is_empty() { Some(state.suffix.clone()) } else { None };
    intents.push_exec(curvebook_engine::EngineCommand::TableFillSeries(FillSeriesParams {
        sheet_id: state.sheet_id.as_str().to_owned(),
        target: choice.target.clone(),
        start_row: state.start_row,
        count: state.count,
        start_value: state.start_value,
        step: state.step,
        progression: state.progression,
        prefix,
        suffix,
    }));
}
