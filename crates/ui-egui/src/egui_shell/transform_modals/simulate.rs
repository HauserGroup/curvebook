//! Simulate XY / curve data modal body, draft sync, and parameter parser.

use curvebook_doc::{AnalysisKind, MAX_ROWS, MAX_SUBCOLUMNS, SimulationMode, SimulationNoise, TransformAnalysisSpec};
use egui::RichText;

use crate::UiApp;
use crate::grid_view::{format_localized_draft_f64, parse_localized_number_input};
use crate::i18n::LocalePreset;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::{PendingUiIntents, UiIntent};
use super::helpers::{TransformModalCtx, modal_text_field_with_enablement};
use super::state::{SimulateDraft, TransformModalsEguiState};

/// Re-localize a `Simulate` `name=value` parameter list draft in place when `decimal_separator`
/// switches mid-session, preserving unsaved valid edits and leaving invalid/empty drafts intact.
pub(super) fn relocalize_simulate_params_draft(draft: &mut String, old_preset: &LocalePreset, new_preset: &LocalePreset) {
    if draft.trim().is_empty() {
        return;
    }
    if let Ok(params) = parse_simulate_parameters(draft, old_preset) {
        let param_sep = if new_preset.decimal_separator == ',' { "; " } else { ", " };
        *draft = params.iter().map(|(k, v)| format!("{k}={}", format_localized_draft_f64(*v, new_preset))).collect::<Vec<_>>().join(param_sep);
    }
}

pub(super) fn existing_saved_simulate_seed(app: &UiApp) -> Option<u64> {
    let crate::dialogs_canvas::ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return None;
    };
    if app.canvas_dialogs.edit_params.pending_create {
        return None;
    }
    match app.document().result_sheet(result_sheet_id).map(|rs| &rs.analysis.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Simulate { seed, .. })) => Some(*seed),
        _ => None,
    }
}

pub(super) fn push_simulate_draft(app: &UiApp, mut tr_spec: TransformAnalysisSpec, intents: &mut PendingUiIntents) {
    if let Some(mut spec) = app.canvas_dialogs.edit_params.draft.clone() {
        if let (
            AnalysisKind::Transform(TransformAnalysisSpec::Simulate { simulation_mode: existing_mode, .. }),
            TransformAnalysisSpec::Simulate { simulation_mode: next_mode, .. },
        ) = (&spec.kind, &mut tr_spec)
        {
            *next_mode = existing_mode.clone();
        }
        spec.kind = AnalysisKind::Transform(tr_spec);
        intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec) });
    }
}

/// Return model-appropriate default parameter text/placeholder for `equation_id` (`CB-1551`),
/// formatted with `preset.decimal_separator` so comma-decimal locales parse cleanly.
pub(super) fn default_params_for_equation(equation_id: &str, preset: &crate::i18n::LocalePreset) -> String {
    let norm = equation_id.trim().to_ascii_lowercase();
    let en = match norm.as_str() {
        "hill_3pl" | "3pl" | "3pl sigmoidal" => "Bottom=0, Top=100, LogEC50=-6",
        "linear" => "Slope=1, Intercept=0",
        "quadratic" => "A=1, B=0, C=0",
        "one_phase_decay" | "1-phase decay" => "Y0=100, Plateau=0, K=0.5",
        "michaelis_menten" | "michaelis-menten" | "michaelis\u{2013}menten" => "Vmax=100, Km=5",
        "gaussian" => "Amplitude=100, Mean=0, SD=1",
        "sine" => "Amplitude=1, Frequency=1, Phase=0, Baseline=0",
        _ => "Bottom=0, Top=100, LogEC50=-6, HillSlope=1",
    };
    if preset.decimal_separator == '.' { en.to_owned() } else { en.replace('.', &preset.decimal_separator.to_string()) }
}

/// Default `(X min, X max)` text for `equation_id`: log concentrations, except where X itself is a
/// concentration and cannot be negative.
const fn default_x_range_for_equation(equation_id: &str) -> (&'static str, &'static str) {
    if equation_id.eq_ignore_ascii_case("michaelis_menten") { ("0", "50") } else { ("-9", "-3") }
}

/// Switch to preset `equation_id`, replacing parameters and X range only while they are untouched defaults.
pub(super) fn choose_simulate_preset(draft: &mut SimulateDraft, equation_id: &str, preset: &crate::i18n::LocalePreset) {
    let previous = draft.equation_id_draft.trim().to_owned();
    let cur_params = draft.params_draft.trim();
    if cur_params.is_empty() || cur_params == default_params_for_equation(&previous, preset) {
        draft.params_draft = default_params_for_equation(equation_id, preset);
    }
    if (draft.x_min_draft.trim(), draft.x_max_draft.trim()) == default_x_range_for_equation(&previous) {
        let (x_min, x_max) = default_x_range_for_equation(equation_id);
        draft.x_min_draft = x_min.to_owned();
        draft.x_max_draft = x_max.to_owned();
    }
    draft.equation_id_draft = equation_id.to_owned();
}

pub(super) fn render_simulate_body(form: &mut FormCtx<'_>, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let state = &mut *cx.state;
    let mut changed = false;

    const SIMULATE_PRESETS: [(&str, &str); 8] = [
        ("log_agonist_vs_response_4pl", "4PL Sigmoidal"),
        ("hill_3pl", "3PL Sigmoidal"),
        ("linear", "Linear"),
        ("quadratic", "Quadratic"),
        ("one_phase_decay", "1-Phase Decay"),
        ("michaelis_menten", "Michaelis\u{2013}Menten"),
        ("gaussian", "Gaussian"),
        ("sine", "Sine"),
    ];
    let preset_matches = |draft: &str, preset_id: &str| -> bool {
        let trimmed = draft.trim();
        trimmed.eq_ignore_ascii_case(preset_id) || (preset_id == "log_agonist_vs_response_4pl" && trimmed.eq_ignore_ascii_case("hill_4pl"))
    };

    let is_column_mode = matches!(state.simulate.simulation_mode, Some(SimulationMode::Column(_)));
    let is_contingency_mode = matches!(state.simulate.simulation_mode, Some(SimulationMode::Contingency2x2(_)));
    let xy_en = if is_column_mode {
        ControlEnablement::disabled(
            "Column simulation uses its saved column means and within-column SD; XY curve equation, X range, replicates, and curve noise do not apply.",
        )
    } else if is_contingency_mode {
        ControlEnablement::disabled(
            "2x2 contingency simulation uses its saved contingency design and counts; XY curve equation, X range, replicates, and curve noise do not apply.",
        )
    } else {
        ControlEnablement::enabled()
    };
    let rows_en = if is_contingency_mode {
        ControlEnablement::disabled("2x2 contingency simulation determines table dimensions from its saved design; row count does not apply.")
    } else {
        ControlEnablement::enabled()
    };
    let seed_en = ControlEnablement::enabled();

    if is_column_mode {
        form.ui.label(
            RichText::new("Column simulation mode active: Row Count and RNG Seed apply; XY curve settings are disabled.")
                .small()
                .color(tokens.text_muted),
        );
        form.ui.add_space(tokens.metrics.space_xs);
    } else if is_contingency_mode {
        form.ui.label(
            RichText::new("2x2 contingency simulation mode active: RNG Seed applies; XY curve settings and Row Count are disabled.")
                .small()
                .color(tokens.text_muted),
        );
        form.ui.add_space(tokens.metrics.space_xs);
    }

    form.section_title("Equation Preset & Curve Expression");
    let eq_items = SIMULATE_PRESETS
        .map(|(eq_id, lbl)| RadioItem::new(format!("edit.transform.simulate.equation.{eq_id}"), lbl, eq_id).with_enablement(xy_en.clone()));
    if let Some(eq_id) = form.radio_grid(eq_items, |eq| preset_matches(&state.simulate.equation_id_draft, eq)) {
        choose_simulate_preset(&mut state.simulate, eq_id, &app.locale_preset);
        changed = true;
    }

    let matched_preset_label = SIMULATE_PRESETS.iter().find(|(id, _)| preset_matches(&state.simulate.equation_id_draft, id)).map(|(_, lbl)| *lbl);
    form.ui.add_space(tokens.metrics.space_xs);
    form.horizontal_wrapped(|row| {
        row.ui.label("Model or Custom Equation:");
        let mut display_draft = matched_preset_label.map_or_else(|| state.simulate.equation_id_draft.clone(), str::to_owned);
        let resp = modal_text_field_with_enablement(
            row,
            "edit.transform.simulate.equation_id",
            "Model or Custom Equation",
            &mut display_draft,
            Some("4PL Sigmoidal or Y = A * X + B"),
            200.0,
            &xy_en,
        );
        if resp.changed() {
            let trimmed = display_draft.trim();
            state.simulate.equation_id_draft = SIMULATE_PRESETS
                .iter()
                .find(|(id, lbl)| trimmed.eq_ignore_ascii_case(lbl) || trimmed.eq_ignore_ascii_case(id))
                .map_or_else(|| display_draft.clone(), |(id, _)| (*id).to_owned());
            changed = true;
        }
    });

    form.ui.add_space(4.0);
    form.horizontal_wrapped(|row| {
        for (prefix, wid, lbl, buf, w, field_en) in [
            ("X min:", "edit.transform.simulate.x_min", "X Min", &mut state.simulate.x_min_draft, 64.0, &xy_en),
            ("X max:", "edit.transform.simulate.x_max", "X Max", &mut state.simulate.x_max_draft, 64.0, &xy_en),
            ("Rows:", "edit.transform.simulate.row_count", "Row Count", &mut state.simulate.row_count_draft, 56.0, &rows_en),
            ("Replicates:", "edit.transform.simulate.replicates", "Replicates", &mut state.simulate.replicates_draft, 48.0, &xy_en),
            ("Seed:", "edit.transform.simulate.seed", "RNG Seed", &mut state.simulate.seed_draft, 148.0, &seed_en),
        ] {
            row.ui.label(prefix);
            changed |= modal_text_field_with_enablement(row, wid, lbl, buf, None, w, field_en).changed();
        }
    });

    let params_hint = default_params_for_equation(&state.simulate.equation_id_draft, &app.locale_preset);
    form.ui.add_space(4.0);
    form.horizontal_wrapped(|row| {
        row.ui.label("Parameters (name=val, ...):");
        changed |= modal_text_field_with_enablement(
            row,
            "edit.transform.simulate.params",
            "Parameters",
            &mut state.simulate.params_draft,
            Some(params_hint.as_str()),
            280.0,
            &xy_en,
        )
        .changed();
    });

    form.ui.add_space(form.tokens.metrics.space_xs);
    form.ui.label("Noise:");
    let noise_items = [
        RadioItem::new("edit.transform.simulate.noise.none", "None", 0usize).with_enablement(xy_en.clone()),
        RadioItem::new("edit.transform.simulate.noise.gaussian", "Gaussian (SD)", 1).with_enablement(xy_en.clone()),
        RadioItem::new("edit.transform.simulate.noise.relative_cv", "Relative (%CV)", 2).with_enablement(xy_en.clone()),
        RadioItem::new("edit.transform.simulate.noise.poisson", "Poisson", 3).with_enablement(xy_en.clone()),
    ];
    if let Some(idx) = form.radio_grid(noise_items, |&i| state.simulate.noise_kind == i) {
        state.simulate.noise_kind = idx;
        changed = true;
    }
    if matches!(state.simulate.noise_kind, 1 | 2) {
        form.horizontal(|row| {
            row.ui.label(if state.simulate.noise_kind == 1 { "SD:" } else { "CV (%):" });
            changed |= modal_text_field_with_enablement(
                row,
                "edit.transform.simulate.noise_param",
                "Noise Level",
                &mut state.simulate.noise_param_draft,
                None,
                64.0,
                &xy_en,
            )
            .changed();
        });
    }

    let saved_seed = if from_edit { existing_saved_simulate_seed(app) } else { None };
    match validate_and_build_simulate_spec(state, &app.locale_preset, saved_seed) {
        Ok(tr_spec) => {
            state.validation_error = None;
            if from_edit && changed {
                push_simulate_draft(app, tr_spec, cx.intents);
            }
        }
        Err(err) => {
            state.validation_error = Some(err);
        }
    }
}

pub(super) fn validate_and_build_simulate_spec(
    state: &TransformModalsEguiState,
    preset: &crate::i18n::LocalePreset,
    existing_saved_seed: Option<u64>,
) -> Result<TransformAnalysisSpec, String> {
    let is_non_xy_mode = matches!(state.simulate.simulation_mode, Some(SimulationMode::Column { .. } | SimulationMode::Contingency2x2 { .. }));
    let eq = state.simulate.equation_id_draft.trim();
    if !is_non_xy_mode && eq.is_empty() {
        return Err(String::from("Choose a model preset or enter a custom equation."));
    }
    let seed = state
        .simulate
        .seed_draft
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|&s| (1..=curvebook_platform::MAX_JS_SAFE_SEED).contains(&s) || existing_saved_seed == Some(s))
        .ok_or_else(|| format!("RNG seed must be a whole number from 1 to {}.", curvebook_platform::MAX_JS_SAFE_SEED))?;
    let row_count = state
        .simulate
        .row_count_draft
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|&n| (1..=MAX_ROWS).contains(&n))
        .ok_or_else(|| format!("Row count must be between 1 and {MAX_ROWS}."))?;
    let replicates = state
        .simulate
        .replicates_draft
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|&n| (1..=MAX_SUBCOLUMNS).contains(&n))
        .ok_or_else(|| format!("Replicates must be between 1 and {MAX_SUBCOLUMNS}."))?;
    let x_min = parse_localized_number_input(state.simulate.x_min_draft.trim(), preset)
        .filter(|v| v.is_finite())
        .ok_or_else(|| String::from("X min must be a finite number."))?;
    let x_max = parse_localized_number_input(state.simulate.x_max_draft.trim(), preset)
        .filter(|v| v.is_finite())
        .ok_or_else(|| String::from("X max must be a finite number."))?;
    if !is_non_xy_mode {
        if row_count > 1 && x_min >= x_max {
            return Err(String::from("X min must be strictly less than X max when rows > 1."));
        }
        if x_min > x_max {
            return Err(String::from("X min must not exceed X max."));
        }
    }
    let parameters = parse_simulate_parameters(&state.simulate.params_draft, preset)?;
    let noise = match state.simulate.noise_kind {
        1 => {
            let sd = parse_localized_number_input(state.simulate.noise_param_draft.trim(), preset)
                .filter(|v| v.is_finite() && *v >= 0.0)
                .ok_or_else(|| String::from("Gaussian SD must be finite and >= 0."))?;
            SimulationNoise::Gaussian { sd }
        }
        2 => {
            let cv_percent = parse_localized_number_input(state.simulate.noise_param_draft.trim(), preset)
                .filter(|v| v.is_finite() && *v >= 0.0)
                .ok_or_else(|| String::from("Relative %CV must be finite and >= 0."))?;
            SimulationNoise::RelativePercent { cv_percent }
        }
        3 => SimulationNoise::Poisson,
        _ => SimulationNoise::None,
    };
    Ok(TransformAnalysisSpec::Simulate {
        seed,
        row_count,
        replicates,
        x_min,
        x_max,
        equation_id: eq.to_owned(),
        parameters,
        noise,
        simulation_mode: state.simulate.simulation_mode.clone(),
    })
}

fn split_simulate_param_entries(raw: &str, comma_decimal: bool) -> Vec<&str> {
    let mut entries = Vec::new();
    for semi_seg in raw.split(';') {
        if !comma_decimal {
            for tok in semi_seg.split(',') {
                let t = tok.trim();
                if !t.is_empty() {
                    entries.push(t);
                }
            }
            continue;
        }
        let mut start = 0usize;
        for (idx, ch) in semi_seg.char_indices() {
            if ch != ',' {
                continue;
            }
            let after = semi_seg.get(idx + 1..).unwrap_or("").trim_start();
            let starts_new_assignment = after.split_once('=').is_some_and(|(lhs, _)| {
                let k = lhs.trim();
                !k.is_empty()
                    && k.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            });
            if starts_new_assignment {
                let piece = semi_seg.get(start..idx).unwrap_or("").trim();
                if !piece.is_empty() {
                    entries.push(piece);
                }
                start = idx + 1;
            }
        }
        let tail = semi_seg.get(start..).unwrap_or("").trim();
        if !tail.is_empty() {
            entries.push(tail);
        }
    }
    entries
}

fn parse_simulate_parameters(raw: &str, preset: &crate::i18n::LocalePreset) -> Result<Vec<(String, f64)>, String> {
    let mut out = Vec::new();
    let comma_decimal = preset.decimal_separator == ',';
    for entry in split_simulate_param_entries(raw, comma_decimal) {
        let Some((name, val_s)) = entry.split_once('=') else {
            return Err(format!("Parameter `{entry}` must use `name=value` syntax."));
        };
        let key = name.trim();
        if key.is_empty() {
            return Err(String::from("Parameter name must not be empty."));
        }
        let val = parse_localized_number_input(val_s.trim(), preset)
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("Parameter `{key}` has non-numeric value `{}`.", val_s.trim()))?;
        out.push((key.to_owned(), val));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{default_params_for_equation, parse_simulate_parameters};
    use crate::i18n::LocalePreset;

    #[test]
    fn cb_1551_default_params_match_equation_schema() {
        let en = LocalePreset::for_locale("en");
        let hill_3pl = default_params_for_equation("hill_3pl", &en);
        assert!(hill_3pl.contains("Bottom=") && hill_3pl.contains("Top=") && hill_3pl.contains("LogEC50="));
        assert!(!hill_3pl.contains("HillSlope"), "3PL default must omit HillSlope: {hill_3pl}");

        let hill_4pl = default_params_for_equation("hill_4pl", &en);
        assert!(hill_4pl.contains("HillSlope="));

        let presets = ["hill_4pl", "hill_3pl", "one_phase_decay", "one_phase_assoc", "michaelis_menten", "linear", "quadratic", "gaussian"];
        for locale in ["en", "de"] {
            let preset = LocalePreset::for_locale(locale);
            for eq_id in presets {
                let raw = default_params_for_equation(eq_id, &preset);
                let parsed = parse_simulate_parameters(&raw, &preset).unwrap_or_else(|e| panic!("{eq_id} ({locale}): {e}"));
                assert!(!parsed.is_empty(), "expected non-empty default params for {eq_id}");
            }
        }
    }
}
