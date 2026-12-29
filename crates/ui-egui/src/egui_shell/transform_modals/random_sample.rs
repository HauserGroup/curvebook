//! Random / Stratified Row Sampling modal body and spec validator.

use crate::modal_predicates::ControlEnablement;
use curvebook_doc::{AnalysisKind, DataSheet, TransformAnalysisSpec};

use super::super::UiIntent;
use super::super::form_ctx::{FormCtx, RadioItem};
use super::helpers::{TitleAtExt, TransformModalCtx, modal_checkbox, modal_text_field};
use super::state::TransformModalsEguiState;

pub(super) fn existing_saved_random_sample_seed(app: &crate::UiApp) -> Option<u64> {
    let crate::dialogs_canvas::ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return None;
    };
    if app.canvas_dialogs.edit_params.pending_create {
        return None;
    }
    match app.document().result_sheet(result_sheet_id).map(|rs| &rs.analysis.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { seed, .. })) => Some(*seed),
        _ => None,
    }
}

pub(super) fn render_random_sample_body(form: &mut FormCtx<'_>, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let state = &mut *cx.state;
    let mut changed = false;

    form.section_title("Random / Stratified Row Sampling");
    form.ui.add_space(tokens.metrics.space_xs);
    form.horizontal_wrapped(|row| {
        row.ui.label("Sample size (rows):");
        changed |= modal_text_field(
            row,
            "edit.transform.random_sample.sample_size",
            "Sample Size",
            &mut state.random_sample.sample_size_draft,
            Some("10"),
            72.0,
        )
        .changed();
        row.ui.label("RNG seed:");
        changed |= modal_text_field(row, "edit.transform.random_sample.seed", "RNG Seed", &mut state.random_sample.seed_draft, None, 168.0).changed();
    });

    form.ui.add_space(tokens.metrics.space_md);
    form.ui.label("Stratification column:");
    let mut strat_items = vec![RadioItem::new("edit.transform.random_sample.stratify.none", "None (Simple Random)", None)];
    if let Some(sheet) = ds {
        for col in 0..sheet.archetype.column_count() {
            strat_items.push(RadioItem::new(format!("edit.transform.random_sample.stratify.{col}"), sheet.title_at(col), Some(col)));
        }
    }
    if let Some(picked_col) = form.radio_grid(strat_items, |&c| state.random_sample.stratify_col == c) {
        state.random_sample.stratify_col = picked_col;
        changed = true;
    }

    form.ui.add_space(4.0);
    let proportional_enablement = if state.random_sample.stratify_col.is_some() {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Choose a stratification column to allocate samples across strata.")
    };
    changed |= modal_checkbox(
        form,
        "edit.transform.random_sample.proportional",
        "Proportional allocation across strata",
        &mut state.random_sample.proportional_allocation,
        &proportional_enablement,
    )
    .changed();

    let saved_seed = if from_edit { existing_saved_random_sample_seed(app) } else { None };
    match validate_and_build_random_sample_spec(ds, state, saved_seed) {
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
    existing_saved_seed: Option<u64>,
) -> Result<TransformAnalysisSpec, String> {
    let sample_size = state
        .random_sample
        .sample_size_draft
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|&n| n >= 1)
        .ok_or_else(|| String::from("Sample size must be an integer >= 1."))?;
    let seed = state
        .random_sample
        .seed_draft
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|&s| (1..=curvebook_platform::MAX_JS_SAFE_SEED).contains(&s) || existing_saved_seed == Some(s))
        .ok_or_else(|| format!("RNG seed must be a whole number from 1 to {}.", curvebook_platform::MAX_JS_SAFE_SEED))?;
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
