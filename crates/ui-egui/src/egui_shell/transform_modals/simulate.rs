//! Simulate XY / curve data modal body, draft sync, and parameter parser.

use curvebook_doc::{AnalysisKind, MAX_ROWS, MAX_SUBCOLUMNS, SimulationNoise, TransformAnalysisSpec};
use egui::{RichText, Ui};

use crate::UiApp;
use crate::grid_view::parse_localized_number_input;

use super::super::{PendingUiIntents, UiIntent};
use super::helpers::{TransformModalCtx, modal_radio_pill, modal_text_field};
use super::state::TransformModalsEguiState;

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

pub(super) fn render_simulate_body(ui: &mut Ui, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let from_edit = cx.from_edit;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let mut changed = false;

    ui.label(RichText::new("Equation Preset & Curve Expression").strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        for (eq_id, lbl) in [
            ("hill_4pl", "4PL Sigmoidal"),
            ("hill_3pl", "3PL Sigmoidal"),
            ("linear", "Linear"),
            ("quadratic", "Quadratic"),
            ("one_phase_decay", "1-Phase Decay"),
            ("michaelis_menten", "Michaelis-Menten"),
            ("gaussian", "Gaussian"),
            ("sine", "Sine"),
        ] {
            let sel = state.simulate.equation_id_draft.trim().eq_ignore_ascii_case(eq_id);
            if modal_radio_pill(row, tokens, meta, &format!("edit.transform.simulate.equation.{eq_id}"), lbl, sel) {
                state.simulate.equation_id_draft = eq_id.to_owned();
                changed = true;
            }
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        row.label("Equation ID / formula:");
        changed |= modal_text_field(
            row,
            meta,
            "edit.transform.simulate.equation_id",
            "Equation ID",
            &mut state.simulate.equation_id_draft,
            Some("hill_4pl"),
            180.0,
        )
        .changed();
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        for (prefix, wid, lbl, buf, w) in [
            ("X min:", "edit.transform.simulate.x_min", "X Min", &mut state.simulate.x_min_draft, 64.0),
            ("X max:", "edit.transform.simulate.x_max", "X Max", &mut state.simulate.x_max_draft, 64.0),
            ("Rows:", "edit.transform.simulate.row_count", "Row Count", &mut state.simulate.row_count_draft, 56.0),
            ("Replicates:", "edit.transform.simulate.replicates", "Replicates", &mut state.simulate.replicates_draft, 48.0),
            ("Seed:", "edit.transform.simulate.seed", "RNG Seed", &mut state.simulate.seed_draft, 64.0),
        ] {
            row.label(prefix);
            changed |= modal_text_field(row, meta, wid, lbl, buf, None, w).changed();
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        row.label("Parameters (name=val, ...):");
        changed |= modal_text_field(
            row,
            meta,
            "edit.transform.simulate.params",
            "Parameters",
            &mut state.simulate.params_draft,
            Some("Bottom=0, Top=100, LogEC50=-6, HillSlope=1"),
            280.0,
        )
        .changed();
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        row.label("Noise:");
        for (idx, slug, lbl) in
            [(0usize, "none", "None"), (1, "gaussian", "Gaussian (SD)"), (2, "relative_cv", "Relative (%CV)"), (3, "poisson", "Poisson")]
        {
            if modal_radio_pill(row, tokens, meta, &format!("edit.transform.simulate.noise.{slug}"), lbl, state.simulate.noise_kind == idx) {
                state.simulate.noise_kind = idx;
                changed = true;
            }
        }
        if matches!(state.simulate.noise_kind, 1 | 2) {
            row.label(if state.simulate.noise_kind == 1 { "SD:" } else { "CV (%):" });
            changed |=
                modal_text_field(row, meta, "edit.transform.simulate.noise_param", "Noise Level", &mut state.simulate.noise_param_draft, None, 64.0)
                    .changed();
        }
    });

    match validate_and_build_simulate_spec(state, &app.locale_preset) {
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
) -> Result<TransformAnalysisSpec, String> {
    let eq = state.simulate.equation_id_draft.trim();
    if eq.is_empty() {
        return Err(String::from("Enter a simulation equation ID or expression."));
    }
    let seed = state.simulate.seed_draft.trim().parse::<u64>().map_err(|_| String::from("Simulation seed must be a non-negative integer."))?;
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
    if row_count > 1 && x_min >= x_max {
        return Err(String::from("X min must be strictly less than X max when rows > 1."));
    }
    if x_min > x_max {
        return Err(String::from("X min must not exceed X max."));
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
        simulation_mode: None,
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
