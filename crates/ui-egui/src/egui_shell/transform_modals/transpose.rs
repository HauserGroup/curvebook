//! Transpose table modal body.

use crate::modal_predicates::ControlEnablement;
use curvebook_doc::{AnalysisKind, TransformAnalysisSpec};
use egui::{RichText, Ui};

use super::super::UiIntent;
use super::helpers::{TransformModalCtx, modal_checkbox};

pub(super) fn render_transpose_body(ui: &mut Ui, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let from_edit = cx.from_edit;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;
    let mut draft_spec = app.canvas_dialogs.edit_params.draft.clone();
    let mut swap_titles = match draft_spec.as_ref().map(|d| &d.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles })) => *swap_row_and_column_titles,
        _ => state.transpose_prune.transpose_swap_titles,
    };

    ui.label(RichText::new("Transpose Orientation:").strong().color(tokens.text_primary));
    ui.label(RichText::new("Flip rows and columns into a transposed output table.").size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
    ui.add_space(4.0);
    let chk = modal_checkbox(
        ui,
        meta,
        "edit.transform.transpose.swap_titles",
        "Swap row and column titles",
        &mut swap_titles,
        &ControlEnablement::enabled(),
    );
    if chk.changed() {
        state.transpose_prune.transpose_swap_titles = swap_titles;
        if from_edit && let Some(spec) = draft_spec.as_mut() {
            spec.kind = AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: swap_titles });
            intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
        }
    }
}
