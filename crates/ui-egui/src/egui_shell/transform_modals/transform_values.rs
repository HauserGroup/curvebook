//! Transform Values (math / pharmacology presets, constant K, error propagation, hook picker) modal body.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, DataSheet, ErrorPropagationMode, MathTransformPreset, PharmacologyTransformPreset, TableKind, TransformAnalysisSpec,
};
use egui::{RichText, Stroke, Ui, vec2};

use crate::grid_view::{format_localized_draft_f64, parse_localized_number_input};
use crate::i18n::{LocalePreset, tr};
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::ui_kit::{ButtonSpec, ModalUnderlineTabSpec, ghost_button, modal_underline_tab_bar};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::{TransformModalCtx, modal_checkbox, modal_secondary_btn, modal_text_field, render_modal_dropdown};
use super::state::{ConstantKOp, TransformModalsEguiState};

/// Supported molar concentration units `(slug_suffix, short_symbol, dropdown_label, factor_to_molar)`.
pub(super) const MOLAR_UNITS: &[(&str, &str, &str, f64)] = &[
    ("m", "M", "M (mol/L)", 1.0),
    ("mm", "mM", "mM (10\u{207b}\u{00b3} M)", 1e-3),
    ("um", "\u{00b5}M", "\u{00b5}M (10\u{207b}\u{2076} M)", 1e-6),
    ("nm", "nM", "nM (10\u{207b}\u{2079} M)", 1e-9),
    ("pm", "pM", "pM (10\u{207b}\u{00b9}\u{00b2} M)", 1e-12),
];

/// Example zero-dose substitute for each entry of [`MOLAR_UNITS`]; every one is 1 pM.
const ZERO_X_EXAMPLES: [&str; 5] = ["1e-12", "1e-9", "1e-6", "1e-3", "1"];

fn match_molar_unit_idx(factor: f64) -> Option<usize> {
    if !factor.is_finite() || factor <= 0.0 {
        return None;
    }
    MOLAR_UNITS.iter().position(|&(_, _, _, u)| ((factor - u) / u).abs() < 1e-9)
}

/// Return `true` when `preset` is a logarithmic *X* transform that accepts `zero_x_substitute`.
pub(super) fn is_log_x_transform(preset: Option<MathTransformPreset>) -> bool {
    matches!(
        preset,
        Some(
            MathTransformPreset::Log10
                | MathTransformPreset::Ln
                | MathTransformPreset::Log2
                | MathTransformPreset::ConcentrationToLogM { .. }
                | MathTransformPreset::ConcentrationToNegativeLogM { .. }
        )
    )
}

/// Whether the dialog shows the substitute for X = 0: where a zero X would be lost (logarithms, 1/X
/// and the kinetics presets), and wherever a saved analysis already uses one.
pub(super) fn zero_x_field_shown(x: Option<MathTransformPreset>, pharmacology: Option<PharmacologyTransformPreset>, saved: Option<f64>) -> bool {
    is_log_x_transform(x) || x == Some(MathTransformPreset::Reciprocal) || pharmacology.is_some() || saved.is_some()
}

/// Substitute for X = 0 that confirming the dialog stores. Text that still shows `saved` returns it
/// unchanged, so confirming without an edit never alters or rejects a saved value.
pub(super) fn zero_x_substitute_to_store(raw: &str, saved: Option<f64>, locale_preset: &LocalePreset) -> Result<Option<f64>, String> {
    if saved.is_some_and(|v| format_localized_draft_f64(v, locale_preset) == raw) {
        return Ok(saved);
    }
    parse_zero_x_substitute(raw, locale_preset)
}

/// `zero_x_substitute` stored in an open analysis draft.
pub(super) const fn saved_zero_x_substitute(draft: Option<&AnalysisSpec>) -> Option<f64> {
    match draft {
        Some(AnalysisSpec { kind: AnalysisKind::Transform(TransformAnalysisSpec::Math { zero_x_substitute, .. }), .. }) => *zero_x_substitute,
        _ => None,
    }
}

/// Whether the shown Constant-K operation and text still describe `saved`, so nothing needs rewriting.
pub(super) fn constant_k_unchanged(saved: Option<MathTransformPreset>, op: ConstantKOp, raw_k: &str, locale_preset: &LocalePreset) -> bool {
    saved
        .and_then(ConstantKOp::infer_from_preset)
        .is_some_and(|(saved_op, k)| saved_op == op && format_localized_draft_f64(k, locale_preset) == raw_k)
}

/// Factor to molar when `preset` converts a concentration.
fn concentration_unit(preset: Option<MathTransformPreset>) -> Option<f64> {
    match preset {
        Some(
            MathTransformPreset::ConcentrationToLogM { molar_unit_factor } | MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor },
        ) => Some(molar_unit_factor),
        _ => None,
    }
}

/// Field label naming the unit of the substitute, and a placeholder whose example fits that unit.
pub(super) fn zero_x_label_and_placeholder(x: Option<MathTransformPreset>) -> (String, String) {
    let unit_idx = concentration_unit(x).and_then(match_molar_unit_idx);
    let label = unit_idx
        .and_then(|i| MOLAR_UNITS.get(i))
        .map_or_else(|| String::from("Substitute for X = 0:"), |unit| format!("Substitute for X = 0 ({}):", unit.1));
    let placeholder =
        unit_idx.and_then(|i| ZERO_X_EXAMPLES.get(i)).map_or_else(|| String::from("Optional"), |example| format!("Optional, e.g. {example}"));
    (label, placeholder)
}

/// Preview of a zero X: the substitute, its unit, and the value after the X transform.
pub(super) fn zero_x_preview(substitute: f64, x: Option<MathTransformPreset>, locale_preset: &LocalePreset) -> String {
    let unit = concentration_unit(x).and_then(format_molar_unit_symbol).map_or_else(String::new, |symbol| format!(" {symbol}"));
    let mut out = format!("X=0 \u{2192} {}{unit}", format_localized_draft_f64(substitute, locale_preset));
    if let Some(preset) = x {
        let result = curvebook_transform::math_preset_value(preset, substitute).filter(|v| v.is_finite());
        let shown = result.map_or_else(|| String::from("blank"), |v| format_localized_draft_f64((v * 1e4).round() / 1e4, locale_preset));
        out.push_str(&format!(" \u{2192} {shown}"));
    }
    out
}

/// Parse optional `zero_x_substitute` input (blank -> `Ok(None)`, non-blank -> finite `> 0`).
pub(super) fn parse_zero_x_substitute(raw: &str, locale_preset: &LocalePreset) -> Result<Option<f64>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    parse_localized_number_input(trimmed, locale_preset).filter(|v| v.is_finite() && *v > 0.0).map(Some).ok_or_else(|| {
        format!("Substitute for X = 0 (`{trimmed}`) must be a number above 0 in the units of the X column; enter a value or leave blank.")
    })
}

/// Compute enablement for the `Interchange X and Y` checkbox.
pub(super) fn interchange_xy_enablement(ds: Option<&DataSheet>, selected_cols: &[usize]) -> ControlEnablement {
    let Some(sheet) = ds else {
        return ControlEnablement::disabled("Select an XY data table with a single Y data set to interchange X and Y.");
    };
    if sheet.kind() != TableKind::Xy {
        return ControlEnablement::disabled("Interchange X and Y is available only for XY tables.");
    }
    let effective_y_count = if selected_cols.is_empty() { sheet.archetype.column_count() } else { selected_cols.len() };
    if effective_y_count != 1 {
        return ControlEnablement::disabled("Interchange X and Y requires a single selected Y data set.");
    }
    ControlEnablement::enabled()
}

pub(super) fn parse_k_constant(raw: &str, locale_preset: &LocalePreset) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    parse_localized_number_input(trimmed, locale_preset).filter(|v| v.is_finite())
}

pub(super) fn build_linear_scale_for_k(op: ConstantKOp, raw_k: &str, locale_preset: &LocalePreset) -> Result<MathTransformPreset, String> {
    let trimmed = raw_k.trim();
    if trimmed.is_empty() {
        return Err(String::from("Enter a numeric value for Constant K."));
    }
    let Some(k) = parse_k_constant(trimmed, locale_preset) else {
        return Err(format!("Invalid numeric constant `{trimmed}`."));
    };
    match op {
        ConstantKOp::Add => Ok(MathTransformPreset::LinearScale { slope: 1.0, intercept: k }),
        ConstantKOp::Multiply => Ok(MathTransformPreset::LinearScale { slope: k, intercept: 0.0 }),
        ConstantKOp::Divide => {
            if k == 0.0 {
                Err(String::from("Constant K cannot be 0 when dividing (Y / K)."))
            } else if !(1.0 / k).is_finite() {
                Err(format!("Constant K `{trimmed}` is too small to divide by."))
            } else {
                Ok(MathTransformPreset::LinearScale { slope: 1.0 / k, intercept: 0.0 })
            }
        }
    }
}

pub(super) fn validate_transform_k(active_k_op: Option<ConstantKOp>, raw_k: &str, locale_preset: &LocalePreset) -> Option<String> {
    if let Some(op) = active_k_op {
        return build_linear_scale_for_k(op, raw_k, locale_preset).err();
    }
    let trimmed = raw_k.trim();
    if !trimmed.is_empty() && parse_k_constant(trimmed, locale_preset).is_none() {
        return Some(format!("Invalid numeric constant `{trimmed}`."));
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum XChoiceKind {
    None,
    Log10,
    Ln,
    Exp10,
    ConcLogM,
    ConcNegLogM,
}

fn x_choice_matches(cur_x: Option<MathTransformPreset>, kind: XChoiceKind) -> bool {
    match kind {
        XChoiceKind::None => cur_x.is_none(),
        XChoiceKind::Log10 => cur_x == Some(MathTransformPreset::Log10),
        XChoiceKind::Ln => cur_x == Some(MathTransformPreset::Ln),
        XChoiceKind::Exp10 => cur_x == Some(MathTransformPreset::Exp10),
        XChoiceKind::ConcLogM => matches!(cur_x, Some(MathTransformPreset::ConcentrationToLogM { .. })),
        XChoiceKind::ConcNegLogM => matches!(cur_x, Some(MathTransformPreset::ConcentrationToNegativeLogM { .. })),
    }
}

pub(super) fn render_transform_values_body(form: &mut FormCtx<'_>, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let mut draft_spec = app.canvas_dialogs.edit_params.draft.clone();
    if !from_edit {
        cx.state.values.selected_k_op = cx.state.values.standalone_y_preset.as_deref().and_then(ConstantKOp::from_slug);
    }
    let active_k_op = cx.state.values.selected_k_op;
    let (cur_x, cur_y, cur_ep, cur_pharm, cur_interchange) = match draft_spec.as_ref().map(|s| &s.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform,
            y_transform,
            error_propagation,
            pharmacology_preset,
            interchange_xy,
            ..
        })) if from_edit => {
            let eff_y = active_k_op
                .map(|op| build_linear_scale_for_k(op, &cx.state.values.constant_k_draft, &app.locale_preset).ok())
                .unwrap_or(*y_transform);
            (*x_transform, eff_y, *error_propagation, *pharmacology_preset, *interchange_xy)
        }
        _ => {
            let eff_y = match active_k_op {
                Some(op) => build_linear_scale_for_k(op, &cx.state.values.constant_k_draft, &app.locale_preset).ok(),
                None => cx.state.values.standalone_y_preset.as_deref().and_then(parse_math_slug),
            };
            (
                cx.state.values.standalone_x_preset.as_deref().and_then(parse_math_slug),
                eff_y,
                cx.state.values.standalone_error_propagation,
                cx.state.values.standalone_pharmacology_preset,
                cx.state.values.interchange_xy,
            )
        }
    };

    if let Some(
        MathTransformPreset::ConcentrationToLogM { molar_unit_factor } | MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor },
    ) = cur_x
    {
        cx.state.values.conc_unit_factor = molar_unit_factor;
    }

    let current_mode_tab = usize::from(cx.state.values.pharmacology_mode);
    let mode_tabs = [
        ModalUnderlineTabSpec::new("edit.transform.mode.standard", "Standard Functions"),
        ModalUnderlineTabSpec::new("edit.transform.mode.pharmacology", "Pharmacology & Kinetics"),
    ];
    if let Some(tab_idx) = modal_underline_tab_bar(form.ui, tokens, form.meta, &mode_tabs, current_mode_tab, form.z_layer) {
        if tab_idx == 0 {
            cx.state.values.pharmacology_mode = false;
            // Visiting `Standard Functions` is view-only: never clear a saved or chosen pharmacology
            // preset merely by switching tabs (`Pitfall #36`). Only undo the fresh standalone auto-seed.
            if !from_edit && cx.state.values.pharmacology_seeded_x && cx.state.values.standalone_x_preset.as_deref() == Some("neg_log_m_um") {
                cx.state.values.standalone_x_preset = None;
            }
            cx.state.values.pharmacology_seeded_x = false;
        } else {
            cx.state.values.pharmacology_mode = true;
            // Never overwrite an existing X transform when opening the Pharmacology tab (`CB-1914`);
            // only seed the default `-log10[M]` preset in fresh standalone mode when X is unset, and
            // undo that seed if the user switches back to Standard Functions.
            if !from_edit && cur_pharm.is_none() && cur_x.is_none() && cx.state.values.standalone_x_preset.is_none() {
                cx.state.values.standalone_x_preset = Some(String::from("neg_log_m_um"));
                cx.state.values.conc_unit_factor = 1e-6;
                cx.state.values.pharmacology_seeded_x = true;
            }
        }
    }

    if cx.state.values.pharmacology_mode {
        render_pharmacology_section(form, cur_pharm, from_edit, cx.state, draft_spec.as_mut(), cx.intents);
    }

    let mut effective_pharm = cur_pharm;
    let (effective_x, interchange_checked) =
        render_x_transform_section(form, cx, (cur_x, &mut effective_pharm, cur_interchange), draft_spec.as_mut());
    render_y_transform_section(form, cx, (active_k_op, cur_y, &mut effective_pharm), draft_spec.as_mut());
    if cx.state.values.hook_picker_open {
        form.ui.add_space(tokens.metrics.space_xs);
        render_inline_hook_picker(form.ui, cx, form.tokens, form.meta);
    }

    render_error_prop_and_preview(form, cx, (effective_x, effective_pharm, cur_y, cur_ep, interchange_checked), draft_spec.as_mut());
}

fn render_x_transform_section(
    form: &mut FormCtx<'_>,
    cx: &mut TransformModalCtx<'_>,
    (cur_x, cur_pharm, cur_interchange): (Option<MathTransformPreset>, &mut Option<PharmacologyTransformPreset>, bool),
    mut draft_spec: Option<&mut AnalysisSpec>,
) -> (Option<MathTransformPreset>, bool) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    let tokens = form.tokens;
    form.ui.add_space(tokens.metrics.space_xs);
    // Transform X choices (`edit.transform.x_transform`).
    form.section_title("Transform X values");
    let x_items = [
        RadioItem::new("edit.transform.x_transform.none", "None", XChoiceKind::None),
        RadioItem::new("edit.transform.x_transform.log10", "log10(X)", XChoiceKind::Log10),
        RadioItem::new("edit.transform.x_transform.ln", "ln(X)", XChoiceKind::Ln),
        RadioItem::new("edit.transform.x_transform.exp10", "10^X", XChoiceKind::Exp10),
        RadioItem::new("edit.transform.x_transform.conc_log_m", "Concentration \u{2192} log10[M]", XChoiceKind::ConcLogM)
            .with_tooltip("Recommended for log dose-response fits (e.g., 1 \u{00b5}M \u{2192} \u{2212}6)."),
        RadioItem::new("edit.transform.x_transform.conc_neg_log_m", "Concentration \u{2192} \u{2212}log10[M] (pX)", XChoiceKind::ConcNegLogM)
            .with_tooltip("Converts molar concentration to pX = \u{2212}log10[M] (e.g., 1 \u{00b5}M \u{2192} 6)."),
    ];
    let mut effective_x = cur_x;
    if let Some(choice) = form.radio_grid(x_items, |&k| x_choice_matches(cur_x, k)) {
        state.values.pharmacology_seeded_x = false;
        let factor =
            if state.values.conc_unit_factor.is_finite() && state.values.conc_unit_factor > 0.0 { state.values.conc_unit_factor } else { 1e-6 };
        let next_x = match choice {
            XChoiceKind::None => None,
            XChoiceKind::Log10 => Some(MathTransformPreset::Log10),
            XChoiceKind::Ln => Some(MathTransformPreset::Ln),
            XChoiceKind::Exp10 => Some(MathTransformPreset::Exp10),
            XChoiceKind::ConcLogM => Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: factor }),
            XChoiceKind::ConcNegLogM => Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: factor }),
        };
        let edited_standard_x = next_x.is_some() || !x_choice_matches(cur_x, choice);
        if edited_standard_x {
            *cur_pharm = None;
            state.values.standalone_pharmacology_preset = None;
        }
        effective_x = next_x;
        let next_zero_sub = if zero_x_field_shown(next_x, *cur_pharm, None) {
            parse_zero_x_substitute(&state.values.zero_x_substitute_draft, &app.locale_preset).ok()
        } else {
            Some(None)
        };
        if from_edit {
            apply_math_patch(draft_spec.as_deref_mut(), Some(next_x), None, None, intents);
            if let Some(zsub) = next_zero_sub {
                apply_math_extra_patch(draft_spec.as_deref_mut(), Some(zsub), None, intents);
            }
        } else {
            state.values.standalone_x_preset = next_x.map(math_preset_to_slug);
        }
    }

    // Compact molar concentration unit picker when a concentration mode is selected.
    if let Some((is_log_m, cur_factor)) = match effective_x {
        Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor }) => Some((true, molar_unit_factor)),
        Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor }) => Some((false, molar_unit_factor)),
        _ => None,
    } {
        let matched_idx = match_molar_unit_idx(cur_factor);
        let display_unit = matched_idx
            .map_or_else(|| format!("\u{00d7} {} M", format_localized_draft_f64(cur_factor, &app.locale_preset)), |i| MOLAR_UNITS[i].2.to_owned());
        let unit_opts: Vec<(String, String, usize)> = MOLAR_UNITS
            .iter()
            .enumerate()
            .map(|(i, &(slug_sfx, _, lbl, _))| (format!("edit.transform.x_conc_unit.opt.{slug_sfx}"), lbl.to_owned(), i))
            .collect();
        form.horizontal_wrapped(|row| {
            row.ui.label("Concentration unit:");
            if let Some(picked_idx) =
                render_modal_dropdown(row, "edit.transform.x_conc_unit", "Concentration unit", &display_unit, 152.0, &unit_opts, matched_idx)
                && let Some(&(_, _, _, new_factor)) = MOLAR_UNITS.get(picked_idx)
            {
                state.values.conc_unit_factor = new_factor;
                *cur_pharm = None;
                state.values.standalone_pharmacology_preset = None;
                let updated = if is_log_m {
                    MathTransformPreset::ConcentrationToLogM { molar_unit_factor: new_factor }
                } else {
                    MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: new_factor }
                };
                effective_x = Some(updated);
                if from_edit {
                    apply_math_patch(draft_spec.as_deref_mut(), Some(Some(updated)), None, None, intents);
                } else {
                    state.values.standalone_x_preset = Some(math_preset_to_slug(updated));
                }
            }
            let hint = if is_log_m { "Matches log dose-response fits (1 \u{00b5}M \u{2192} \u{2212}6)" } else { "pX scale (1 \u{00b5}M \u{2192} 6)" };
            row.ui.label(RichText::new(hint).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        });
    }

    // Optional substitute for X = 0.
    let saved_zero = if from_edit { saved_zero_x_substitute(draft_spec.as_deref()) } else { None };
    if zero_x_field_shown(effective_x, *cur_pharm, saved_zero) {
        let (label, placeholder) = zero_x_label_and_placeholder(effective_x);
        form.horizontal_wrapped(|row| {
            row.ui.label(label);
            let zr = modal_text_field(
                row,
                "edit.transform.zero_x_substitute",
                "Substitute for X = 0, in the units of the X column",
                &mut state.values.zero_x_substitute_draft,
                Some(&placeholder),
                140.0,
            );
            if zr.changed()
                && from_edit
                && let Ok(parsed_sub) = parse_zero_x_substitute(&state.values.zero_x_substitute_draft, &app.locale_preset)
            {
                apply_math_extra_patch(draft_spec.as_deref_mut(), Some(parsed_sub), None, intents);
            }
        });
    }

    let selected_cols_for_interchange: Vec<usize> = if from_edit {
        draft_spec.as_ref().map(|s| s.selected_data_sets.clone()).unwrap_or_default()
    } else {
        state.standalone_selected_cols.clone()
    };
    let interchange_en = interchange_xy_enablement(ds, &selected_cols_for_interchange);
    let mut interchange_checked = if from_edit { cur_interchange } else { state.values.interchange_xy };
    if !interchange_en.enabled && !from_edit {
        interchange_checked = false;
        state.values.interchange_xy = false;
    }
    let interchange_resp = modal_checkbox(form, "edit.transform.interchange_xy", "Interchange X and Y", &mut interchange_checked, &interchange_en);
    if interchange_resp.changed() {
        state.values.interchange_xy = interchange_checked;
        if from_edit {
            apply_math_extra_patch(draft_spec, None, Some(interchange_checked), intents);
        }
    }

    (effective_x, interchange_checked)
}

/// Return the display label of an active specialist Y transform for the collapsed
/// `"More transforms: <choice>"` disclosure header (`I5.6`, `R36.13`).
pub(super) fn specialist_y_transform_label(active_k_op: Option<ConstantKOp>, cur_y: Option<MathTransformPreset>) -> Option<&'static str> {
    if let Some(k_op) = active_k_op {
        return match k_op {
            ConstantKOp::Add => Some("Y + K"),
            ConstantKOp::Multiply | ConstantKOp::Divide => None,
        };
    }
    match cur_y {
        Some(MathTransformPreset::Exp10) => Some("10^Y"),
        Some(MathTransformPreset::Reciprocal) => Some("1/Y"),
        Some(MathTransformPreset::Sqrt) => Some("sqrt(Y)"),
        Some(MathTransformPreset::Logit) => Some("logit(Y)"),
        Some(MathTransformPreset::Exp) => Some("exp(Y)"),
        Some(MathTransformPreset::Square) => Some("Y\u{00b2}"),
        Some(MathTransformPreset::Probit) => Some("probit(Y)"),
        Some(MathTransformPreset::ArcsinSqrt) => Some("arcsin(sqrt(Y))"),
        Some(MathTransformPreset::LinearScale { slope, intercept }) if (slope - 1.0).abs() < 1e-12 && intercept.abs() >= 1e-12 => Some("Y + K"),
        _ => None,
    }
}

/// Return `true` when the active Y transform is staged inside `"More transforms"` (`I5.6`, `R36.13`).
#[must_use]
pub(super) fn is_specialist_y_transform(active_k_op: Option<ConstantKOp>, cur_y: Option<MathTransformPreset>) -> bool {
    specialist_y_transform_label(active_k_op, cur_y).is_some()
}

fn render_y_transform_section(
    form: &mut FormCtx<'_>,
    cx: &mut TransformModalCtx<'_>,
    (active_k_op, cur_y, cur_pharm): (Option<ConstantKOp>, Option<MathTransformPreset>, &mut Option<PharmacologyTransformPreset>),
    mut draft_spec: Option<&mut AnalysisSpec>,
) {
    let app = cx.app;
    let from_edit = cx.from_edit;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    let tokens = form.tokens;
    form.ui.add_space(tokens.metrics.space_md);
    // Transform Y choices (`edit.transform.y_transform`).
    form.section_title("Transform Y values");
    let is_y_selected = |&(slug, preset_opt): &(&str, Option<MathTransformPreset>)| match ConstantKOp::from_slug(slug) {
        Some(k_op) => active_k_op == Some(k_op),
        None => active_k_op.is_none() && cur_y == preset_opt,
    };
    let y_primary_items = [
        RadioItem::new("edit.transform.y_transform.none", "None", ("none", None)),
        RadioItem::new("edit.transform.y_transform.log10", "log10(Y)", ("log10", Some(MathTransformPreset::Log10))),
        RadioItem::new("edit.transform.y_transform.ln", "ln(Y)", ("ln", Some(MathTransformPreset::Ln))),
        RadioItem::new("edit.transform.y_transform.log2", "log2(Y)", ("log2", Some(MathTransformPreset::Log2))),
        RadioItem::new("edit.transform.y_transform.multiply_k", "Y * K", ("multiply_k", None)),
        RadioItem::new("edit.transform.y_transform.divide_k", "Y / K", ("divide_k", None)),
    ];
    let mut picked_y = form.radio_grid(y_primary_items, is_y_selected);

    if form.modal_method_disclosure_with_tooltip(
        "edit.transform.y_more_toggle",
        tr(tokens.locale, "transform.more_transforms"),
        state.values.y_more_open,
        specialist_y_transform_label(active_k_op, cur_y),
        "Show antilog, reciprocal, square-root, logit, and additive shift transforms for Y.",
    ) {
        state.values.y_more_open = !state.values.y_more_open;
    }
    if state.values.y_more_open {
        let card_tokens = form.tokens;
        let card_meta = &mut *form.meta;
        crate::egui_shell::ui_kit::settings_card(form.ui, card_tokens, None, |ui| {
            let mut sub = FormCtx::modal(ui, card_tokens, card_meta);
            sub.disclosure_subgroup_title(
                "Additional Y Transforms",
                Some("Power, reciprocal, square-root, logit, and additive constant transforms for Y."),
                true,
            );
            let y_more_items = [
                RadioItem::new("edit.transform.y_transform.exp10", "10^Y", ("exp10", Some(MathTransformPreset::Exp10))),
                RadioItem::new("edit.transform.y_transform.reciprocal", "1/Y", ("reciprocal", Some(MathTransformPreset::Reciprocal))),
                RadioItem::new("edit.transform.y_transform.sqrt", "sqrt(Y)", ("sqrt", Some(MathTransformPreset::Sqrt))),
                RadioItem::new("edit.transform.y_transform.logit", "logit(Y)", ("logit", Some(MathTransformPreset::Logit))),
                RadioItem::new("edit.transform.y_transform.affine_k", "Y + K", ("affine_k", None)),
            ];
            if let Some(choice) = sub.radio_two_col(y_more_items, is_y_selected) {
                picked_y = Some(choice);
            }
        });
    }

    if let Some((slug, preset_opt)) = picked_y {
        if let Some(k_op) = ConstantKOp::from_slug(slug) {
            state.values.selected_k_op = Some(k_op);
            let had_pharm = cur_pharm.is_some();
            *cur_pharm = None;
            state.values.standalone_pharmacology_preset = None;
            if from_edit {
                if let Ok(linear) = build_linear_scale_for_k(k_op, &state.values.constant_k_draft, &app.locale_preset) {
                    apply_math_patch(draft_spec.as_deref_mut(), None, Some(Some(linear)), None, intents);
                } else if had_pharm {
                    apply_math_pharmacology_patch(draft_spec.as_deref_mut(), None, intents);
                }
            } else {
                state.values.standalone_y_preset = Some(slug.to_owned());
            }
        } else {
            let edited_standard_y = preset_opt.is_some() || cur_y != preset_opt || active_k_op.is_some();
            state.values.selected_k_op = None;
            if edited_standard_y {
                *cur_pharm = None;
                state.values.standalone_pharmacology_preset = None;
            }
            if from_edit {
                apply_math_patch(draft_spec.as_deref_mut(), None, Some(preset_opt), None, intents);
            } else {
                state.values.standalone_y_preset = (slug != "none").then(|| slug.to_owned());
            }
        }
    }

    form.ui.add_space(tokens.metrics.space_xs);
    // Constant `K` & Hook Constant (`🔗`).
    form.horizontal(|row| {
        row.ui.label("Constant K:");
        let kr = modal_text_field(row, "edit.transform.constant_k", "Constant K", &mut state.values.constant_k_draft, Some("0.0"), 96.0);
        if kr.changed()
            && from_edit
            && let Some(k_op) = state.values.selected_k_op
            && let Ok(linear) = build_linear_scale_for_k(k_op, &state.values.constant_k_draft, &app.locale_preset)
        {
            *cur_pharm = None;
            state.values.standalone_pharmacology_preset = None;
            apply_math_patch(draft_spec, None, Some(Some(linear)), None, intents);
        }
        if modal_secondary_btn(row, "edit.transform.hook_k", "Insert Constant", "Insert Constant Value") {
            state.values.hook_picker_open = !state.values.hook_picker_open;
        }
    });
}

fn render_error_prop_and_preview(
    form: &mut FormCtx<'_>,
    cx: &mut TransformModalCtx<'_>,
    (cur_x, cur_pharm, cur_y, cur_ep, interchange_checked): (
        Option<MathTransformPreset>,
        Option<PharmacologyTransformPreset>,
        Option<MathTransformPreset>,
        ErrorPropagationMode,
        bool,
    ),
    draft_spec: Option<&mut AnalysisSpec>,
) {
    let tokens = form.tokens;
    let from_edit = cx.from_edit;
    let ds = cx.ds;
    let locale_preset = &cx.app.locale_preset;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    form.ui.add_space(tokens.metrics.space_xs);
    let saved_zero = if from_edit { saved_zero_x_substitute(draft_spec.as_deref()) } else { None };
    form.ui.label("Error Propagation:");
    let ep_items = [
        RadioItem::new("edit.transform.error_propagation.asymmetric", "Asymmetric Endpoints", ErrorPropagationMode::ReplicateEndpoints),
        RadioItem::new("edit.transform.error_propagation.delta", "Delta Method SE", ErrorPropagationMode::FirstOrderDeltaMethod),
    ];
    if let Some(mode) = form.radio_grid(ep_items, |&m| cur_ep == m) {
        if from_edit {
            apply_math_patch(draft_spec, None, None, Some(mode), intents);
        } else {
            state.values.standalone_error_propagation = mode;
        }
    }

    let k_err = validate_transform_k(state.values.selected_k_op, &state.values.constant_k_draft, locale_preset);
    let zero_sub_res = if zero_x_field_shown(cur_x, cur_pharm, saved_zero) {
        zero_x_substitute_to_store(&state.values.zero_x_substitute_draft, saved_zero, locale_preset)
    } else {
        Ok(None)
    };
    state.validation_error = k_err.or_else(|| zero_sub_res.as_ref().err().cloned());

    let y_preview = match (state.values.selected_k_op, cur_y) {
        (_, Some(p)) => format_math_transform_preset(p, locale_preset),
        (Some(_), None) => String::from("Invalid Constant K"),
        (None, None) => String::from("Unchanged"),
    };
    let mut extras = String::new();
    if let Some(pharm) = cur_pharm {
        extras.push_str(&format!(" | Kinetics: {}", format_pharmacology_preset(pharm)));
    }
    if let Ok(Some(sub)) = zero_sub_res {
        extras.push_str(&format!(" | {}", zero_x_preview(sub, cur_x, locale_preset)));
    }
    if interchange_checked {
        extras.push_str(" | Swap X/Y");
    }
    let preview = format!(
        "Preview ({}): X \u{2192} {}, Y \u{2192} {} | Error: {}{extras}",
        ds.map_or("No sheet", |s| s.title.as_str()),
        cur_x.map_or_else(|| String::from("Unchanged"), |p| format_math_transform_preset(p, locale_preset)),
        y_preview,
        format_error_propagation_mode(cur_ep),
    );
    form.ui.add_space(tokens.metrics.space_md);
    egui::Frame::new()
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(1.0, tokens.divider))
        .corner_radius(tokens.metrics.radius_md)
        .inner_margin(vec2(tokens.metrics.space_md, tokens.metrics.space_xs))
        .show(form.ui, |box_ui| {
            box_ui.add(egui::Label::new(RichText::new(preview).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted)).wrap());
        });
}

fn format_molar_unit_symbol(molar_unit_factor: f64) -> Option<&'static str> {
    match_molar_unit_idx(molar_unit_factor).and_then(|i| MOLAR_UNITS.get(i).map(|u| u.1))
}

fn format_math_transform_preset(preset: MathTransformPreset, locale_preset: &LocalePreset) -> String {
    match preset {
        MathTransformPreset::Ln => String::from("ln(u)"),
        MathTransformPreset::Log10 => String::from("log10(u)"),
        MathTransformPreset::Log2 => String::from("log2(u)"),
        MathTransformPreset::Exp10 => String::from("10^u"),
        MathTransformPreset::Exp => String::from("exp(u)"),
        MathTransformPreset::Reciprocal => String::from("1 / u"),
        MathTransformPreset::Sqrt => String::from("sqrt(u)"),
        MathTransformPreset::Square => String::from("u\u{00b2}"),
        MathTransformPreset::Logit => String::from("logit(u)"),
        MathTransformPreset::Probit => String::from("probit(u)"),
        MathTransformPreset::ArcsinSqrt => String::from("arcsin(sqrt(u))"),
        MathTransformPreset::LinearScale { slope, intercept } => {
            let s = format_localized_draft_f64(slope, locale_preset);
            let b = format_localized_draft_f64(intercept, locale_preset);
            if intercept == 0.0 {
                format!("{s} \u{00d7} u")
            } else if slope == 1.0 {
                format!("u + {b}")
            } else {
                format!("{s} \u{00d7} u + {b}")
            }
        }
        MathTransformPreset::ConcentrationToLogM { molar_unit_factor } => {
            if let Some(unit) = format_molar_unit_symbol(molar_unit_factor) {
                format!("{unit} \u{2192} log10[M]")
            } else {
                format!("log10(u \u{00d7} {})", format_localized_draft_f64(molar_unit_factor, locale_preset))
            }
        }
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            if let Some(unit) = format_molar_unit_symbol(molar_unit_factor) {
                format!("{unit} \u{2192} \u{2212}log10[M]")
            } else {
                format!("\u{2212}log10(u \u{00d7} {})", format_localized_draft_f64(molar_unit_factor, locale_preset))
            }
        }
    }
}

const fn format_error_propagation_mode(mode: ErrorPropagationMode) -> &'static str {
    match mode {
        ErrorPropagationMode::ReplicateEndpoints => "Asymmetric endpoints",
        ErrorPropagationMode::FirstOrderDeltaMethod => "Delta method SE",
    }
}

const fn format_pharmacology_preset(preset: PharmacologyTransformPreset) -> &'static str {
    match preset {
        PharmacologyTransformPreset::LineweaverBurk => "Lineweaver-Burk",
        PharmacologyTransformPreset::EadieHofstee => "Eadie-Hofstee",
        PharmacologyTransformPreset::HanesWoolf => "Hanes-Woolf",
        PharmacologyTransformPreset::Scatchard => "Scatchard",
        PharmacologyTransformPreset::Hill { .. } => "Hill",
    }
}

fn render_pharmacology_section(
    form: &mut FormCtx<'_>,
    cur_pharm: Option<PharmacologyTransformPreset>,
    from_edit: bool,
    state: &mut TransformModalsEguiState,
    draft_spec: Option<&mut AnalysisSpec>,
    intents: &mut PendingUiIntents,
) {
    let tokens = form.tokens;
    form.ui.add_space(tokens.metrics.space_xs);
    form.section_title(tr(tokens.locale, "transform.pharmacology.kinetics_heading"));
    let pharm_items = [
        RadioItem::new("edit.transform.pharmacology.none", "None (use X/Y above)", None),
        RadioItem::new(
            "edit.transform.pharmacology.lineweaver_burk",
            tr(tokens.locale, "transform.pharmacology.lineweaver_burk"),
            Some(PharmacologyTransformPreset::LineweaverBurk),
        ),
        RadioItem::new("edit.transform.pharmacology.eadie_hofstee", "Eadie-Hofstee (Y/X vs Y)", Some(PharmacologyTransformPreset::EadieHofstee)),
        RadioItem::new("edit.transform.pharmacology.hanes_woolf", "Hanes-Woolf (X vs X/Y)", Some(PharmacologyTransformPreset::HanesWoolf)),
        RadioItem::new("edit.transform.pharmacology.scatchard", "Scatchard (Y vs Y/X)", Some(PharmacologyTransformPreset::Scatchard)),
    ];
    if let Some(preset) = form.radio_grid(pharm_items, |p| cur_pharm == *p) {
        apply_standalone_pharmacology_preset(state, preset, from_edit);
        if from_edit {
            apply_math_pharmacology_patch(draft_spec, preset, intents);
        }
    }
    let warn_key = match cur_pharm {
        Some(PharmacologyTransformPreset::LineweaverBurk) => Some("transform.pharmacology.lineweaver_burk_warn"),
        Some(
            PharmacologyTransformPreset::EadieHofstee
            | PharmacologyTransformPreset::HanesWoolf
            | PharmacologyTransformPreset::Scatchard
            | PharmacologyTransformPreset::Hill { .. },
        ) => Some("transform.pharmacology.linearize_display_only_warn"),
        None => None,
    };
    if let Some(key) = warn_key {
        let warn_text = tr(tokens.locale, key);
        let r = form.ui.add(egui::Label::new(RichText::new(warn_text).small().color(tokens.warning)).wrap().selectable(true));
        form.record_modal(&r, "edit.transform.pharmacology.linearize_warn", "note", warn_text, None, true);
    }
}

pub(super) fn render_inline_hook_picker(ui: &mut Ui, cx: &mut TransformModalCtx<'_>, tokens: &Tokens, meta: &mut FrameInspectMeta) {
    let app = cx.app;
    let from_edit = cx.from_edit;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    egui::Frame::new()
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(1.0, tokens.divider))
        .corner_radius(tokens.metrics.radius_md)
        .inner_margin(vec2(tokens.metrics.space_md, tokens.metrics.space_xs))
        .show(ui, |box_ui| {
            box_ui.label(RichText::new("Insert Constant Value from Info Sheet (snapshot):").strong().color(tokens.text_primary));
            let mut found = 0usize;
            for info in &app.document().info_sheets {
                for c in &info.constants {
                    if let Some(num) = c.value.as_finite_f64() {
                        let lbl = format!("{} -> {num}", c.name);
                        let (r_opt, clicked) =
                            ghost_button(box_ui, tokens, None, ButtonSpec { height: tokens.metrics.min_hit_target_pt, ..ButtonSpec::new(&lbl) });
                        if let Some(r) = r_opt.as_ref() {
                            FormCtx::modal(box_ui, tokens, meta).record_modal(
                                r,
                                &format!("edit.transform.hook_item.{found}"),
                                "menuitem",
                                &lbl,
                                None,
                                true,
                            );
                        }
                        found += 1;
                        if clicked {
                            state.values.constant_k_draft = format_localized_draft_f64(num, &app.locale_preset);
                            state.values.hook_picker_open = false;
                            state.validation_error =
                                validate_transform_k(state.values.selected_k_op, &state.values.constant_k_draft, &app.locale_preset);
                            if from_edit
                                && let Some(k_op) = state.values.selected_k_op
                                && let Ok(linear) = build_linear_scale_for_k(k_op, &state.values.constant_k_draft, &app.locale_preset)
                            {
                                let mut draft_spec = app.canvas_dialogs.edit_params.draft.clone();
                                apply_math_patch(draft_spec.as_mut(), None, Some(Some(linear)), None, intents);
                            }
                        }
                    }
                }
            }
            if found == 0 {
                box_ui.label(
                    RichText::new("No numeric Info constants found in active document.")
                        .size(tokens.metrics.font_ui_small_pt)
                        .color(tokens.text_muted),
                );
            }
        });
}

pub(super) fn apply_math_patch(
    draft: Option<&mut AnalysisSpec>,
    new_x: Option<Option<MathTransformPreset>>,
    new_y: Option<Option<MathTransformPreset>>,
    new_ep: Option<ErrorPropagationMode>,
    intents: &mut PendingUiIntents,
) {
    let Some(spec) = draft else { return };
    if let AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, y_transform, error_propagation, pharmacology_preset, .. }) =
        &mut spec.kind
    {
        let mut clear_pharm = false;
        if let Some(x) = new_x {
            if x.is_some() || *x_transform != x {
                clear_pharm = true;
            }
            *x_transform = x;
        }
        if let Some(y) = new_y {
            if y.is_some() || *y_transform != y {
                clear_pharm = true;
            }
            *y_transform = y;
        }
        if clear_pharm {
            *pharmacology_preset = None;
        }
        if let Some(ep) = new_ep {
            *error_propagation = ep;
        }
        intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
    }
}

pub(super) fn apply_math_extra_patch(
    draft: Option<&mut AnalysisSpec>,
    new_zero_x_sub: Option<Option<f64>>,
    new_interchange_xy: Option<bool>,
    intents: &mut PendingUiIntents,
) {
    let Some(spec) = draft else { return };
    if let AnalysisKind::Transform(TransformAnalysisSpec::Math { zero_x_substitute, interchange_xy, .. }) = &mut spec.kind {
        if let Some(z) = new_zero_x_sub {
            *zero_x_substitute = z;
        }
        if let Some(swap) = new_interchange_xy {
            *interchange_xy = swap;
        }
        intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
    }
}

pub(super) fn apply_standalone_pharmacology_preset(
    state: &mut TransformModalsEguiState,
    preset: Option<PharmacologyTransformPreset>,
    from_edit: bool,
) {
    state.values.standalone_pharmacology_preset = preset;
    // Kinetics presets (Lineweaver-Burk, Eadie-Hofstee, Hanes-Woolf, Scatchard) define both axes
    // directly; clear any prior X/Y presets (such as the tab-default `-log10[M]`) so they do not
    // silently stack on top of `1/S` or `V/S` (`N10-5`).
    if preset.is_some() {
        state.values.standalone_x_preset = None;
        state.values.standalone_y_preset = None;
        state.values.selected_k_op = None;
    }
    if preset == Some(PharmacologyTransformPreset::LineweaverBurk) && !from_edit {
        state.create_new_graph = true;
    }
}

pub(super) fn apply_math_pharmacology_patch(
    draft: Option<&mut AnalysisSpec>,
    preset: Option<PharmacologyTransformPreset>,
    intents: &mut PendingUiIntents,
) {
    let Some(spec) = draft else { return };
    if let AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, y_transform, pharmacology_preset, .. }) = &mut spec.kind {
        *pharmacology_preset = preset;
        if preset.is_some() {
            *x_transform = None;
            *y_transform = None;
        }
        intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
    }
}

pub(super) fn parse_math_slug(slug: &str) -> Option<MathTransformPreset> {
    match slug {
        "log10" => Some(MathTransformPreset::Log10),
        "ln" => Some(MathTransformPreset::Ln),
        "log2" => Some(MathTransformPreset::Log2),
        "exp10" => Some(MathTransformPreset::Exp10),
        "exp" => Some(MathTransformPreset::Exp),
        "reciprocal" => Some(MathTransformPreset::Reciprocal),
        "sqrt" => Some(MathTransformPreset::Sqrt),
        "square" => Some(MathTransformPreset::Square),
        "logit" => Some(MathTransformPreset::Logit),
        "probit" => Some(MathTransformPreset::Probit),
        "arcsin_sqrt" => Some(MathTransformPreset::ArcsinSqrt),
        "log_m_m" => Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1.0 }),
        "log_m_mm" => Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-3 }),
        "log_m_um" => Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-6 }),
        "log_m_nm" => Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-9 }),
        "log_m_pm" => Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-12 }),
        "neg_log_m_m" => Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1.0 }),
        "neg_log_m_mm" => Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-3 }),
        "neg_log_m_um" => Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 }),
        "neg_log_m_nm" => Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-9 }),
        "neg_log_m_pm" => Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-12 }),
        _ => None,
    }
}

pub(super) fn math_preset_to_slug(preset: MathTransformPreset) -> String {
    String::from(match preset {
        MathTransformPreset::Log10 => "log10",
        MathTransformPreset::Ln => "ln",
        MathTransformPreset::Log2 => "log2",
        MathTransformPreset::Exp10 => "exp10",
        MathTransformPreset::Exp => "exp",
        MathTransformPreset::Reciprocal => "reciprocal",
        MathTransformPreset::Sqrt => "sqrt",
        MathTransformPreset::Square => "square",
        MathTransformPreset::Logit => "logit",
        MathTransformPreset::Probit => "probit",
        MathTransformPreset::ArcsinSqrt => "arcsin_sqrt",
        MathTransformPreset::LinearScale { .. } => "affine_k",
        MathTransformPreset::ConcentrationToLogM { molar_unit_factor } => match match_molar_unit_idx(molar_unit_factor) {
            Some(0) => "log_m_m",
            Some(1) => "log_m_mm",
            Some(3) => "log_m_nm",
            Some(4) => "log_m_pm",
            _ => "log_m_um",
        },
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => match match_molar_unit_idx(molar_unit_factor) {
            Some(0) => "neg_log_m_m",
            Some(1) => "neg_log_m_mm",
            Some(3) => "neg_log_m_nm",
            Some(4) => "neg_log_m_pm",
            _ => "neg_log_m_um",
        },
    })
}
