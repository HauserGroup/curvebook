//! Random / Stratified Row Sampling modal body and spec validator.

use crate::modal_predicates::ControlEnablement;
use curvebook_doc::{AnalysisKind, DataSheet, TransformAnalysisSpec};
use egui::{RichText, Ui};

use super::super::UiIntent;
use super::helpers::{TitleAtExt, TransformModalCtx, modal_checkbox, modal_radio_pill, modal_text_field};
use super::state::TransformModalsEguiState;

pub(super) fn render_random_sample_body(ui: &mut Ui, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let mut changed = false;

    ui.label(RichText::new("Deterministic Random / Stratified Row Sampling").strong().color(tokens.text_primary));
    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        row.label("Sample size (rows):");
        changed |= modal_text_field(
            row,
            meta,
            "edit.transform.random_sample.sample_size",
            "Sample Size",
            &mut state.random_sample.sample_size_draft,
            Some("5"),
            72.0,
        )
        .changed();
        row.label("RNG seed:");
        changed |=
            modal_text_field(row, meta, "edit.transform.random_sample.seed", "RNG Seed", &mut state.random_sample.seed_draft, Some("42"), 80.0)
                .changed();
    });

    ui.add_space(6.0);
    ui.label("Stratification column:");
    ui.horizontal_wrapped(|row| {
        if modal_radio_pill(
            row,
            tokens,
            meta,
            "edit.transform.random_sample.stratify.none",
            "None (Simple Random)",
            state.random_sample.stratify_col.is_none(),
        ) {
            state.random_sample.stratify_col = None;
            changed = true;
        }
        if let Some(sheet) = ds {
            for col in 0..sheet.archetype.column_count() {
                let lbl = sheet.title_at(col);
                if modal_radio_pill(
                    row,
                    tokens,
                    meta,
                    &format!("edit.transform.random_sample.stratify.{col}"),
                    &lbl,
                    state.random_sample.stratify_col == Some(col),
                ) {
                    state.random_sample.stratify_col = Some(col);
                    changed = true;
                }
            }
        }
    });

    ui.add_space(4.0);
    let proportional_enablement = if state.random_sample.stratify_col.is_some() {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Choose a stratification column to allocate samples across strata.")
    };
    changed |= modal_checkbox(
        ui,
        meta,
        "edit.transform.random_sample.proportional",
        "Proportional allocation across strata",
        &mut state.random_sample.proportional_allocation,
        &proportional_enablement,
    )
    .changed();

    match validate_and_build_random_sample_spec(ds, state) {
        Ok(tr_spec) => {
            state.validation_error = None;
            if from_edit
                && changed
                && let Some(mut spec) = app.canvas_dialogs.edit_params.draft.clone()
            {
                spec.kind = AnalysisKind::Transform(tr_spec);
                cx.intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec) });
            }
        }
        Err(err) => {
            state.validation_error = Some(err);
        }
    }
}

pub(super) fn validate_and_build_random_sample_spec(
    ds: Option<&DataSheet>,
    state: &TransformModalsEguiState,
) -> Result<TransformAnalysisSpec, String> {
    let sample_size = state
        .random_sample
        .sample_size_draft
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|&n| n >= 1)
        .ok_or_else(|| String::from("Sample size must be an integer >= 1."))?;
    let seed = state.random_sample.seed_draft.trim().parse::<u64>().map_err(|_| String::from("RNG seed must be a non-negative integer."))?;
    if let (Some(col), Some(sheet)) = (state.random_sample.stratify_col, ds)
        && col >= sheet.archetype.column_count()
    {
        return Err(format!("Stratification column index {col} is out of range for `{}`.", sheet.title));
    }
    Ok(TransformAnalysisSpec::RandomSample {
        seed,
        sample_size,
        stratify_column: state.random_sample.stratify_col,
        proportional_allocation: state.random_sample.proportional_allocation,
    })
}
