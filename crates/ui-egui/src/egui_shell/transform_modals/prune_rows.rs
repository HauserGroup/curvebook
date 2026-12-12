//! Prune Rows modal body.

use crate::modal_predicates::ControlEnablement;
use curvebook_doc::{AnalysisKind, AnalysisSpec, TransformAnalysisSpec};
use egui::{RichText, Ui};

use super::super::form_ctx::FormCtx;
use super::super::{PendingUiIntents, UiIntent};
use super::helpers::{TransformModalCtx, modal_checkbox, modal_text_field};

pub(super) fn render_prune_rows_body(ui: &mut Ui, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let from_edit = cx.from_edit;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;
    let mut draft_spec = app.canvas_dialogs.edit_params.draft.clone();
    let (every_k, mut avg_win) = match draft_spec.as_ref().map(|d| &d.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::PruneRows { every_k_rows, average_window })) => ((*every_k_rows).max(1), *average_window),
        _ => (state.transpose_prune.prune_every_k_rows.max(1), state.transpose_prune.prune_average_window),
    };

    let push_prune = |k: usize, avg: bool, draft_spec: &mut Option<AnalysisSpec>, intents: &mut PendingUiIntents| {
        if from_edit && let Some(spec) = draft_spec.as_mut() {
            spec.kind = AnalysisKind::Transform(TransformAnalysisSpec::PruneRows { every_k_rows: k, average_window: avg });
            intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
        }
    };

    ui.label(RichText::new("Row Pruning Options:").strong().color(tokens.text_primary));
    ui.horizontal(|row| {
        row.label("Keep every K rows:");
        let can_dec = every_k > 1;
        let minus =
            row.add_enabled(can_dec, crate::egui_shell::ui_kit::egui_button(row, "-", crate::egui_shell::ui_kit::ButtonRole::Secondary, false));
        FormCtx::modal(row, tokens, meta).record_modal(&minus, "edit.transform.prune.every_k.minus", "button", "-", None, can_dec);
        if minus.clicked() {
            let next_k = every_k.saturating_sub(1).max(1);
            state.transpose_prune.prune_every_k_rows = next_k;
            state.transpose_prune.prune_every_k_draft = next_k.to_string();
            state.validation_error = None;
            push_prune(next_k, avg_win, &mut draft_spec, intents);
        }

        let k_edit = modal_text_field(
            row,
            meta,
            "edit.transform.prune.every_k_rows",
            "Keep every K rows",
            &mut state.transpose_prune.prune_every_k_draft,
            Some("2"),
            56.0,
        );
        if k_edit.changed() {
            match state.transpose_prune.prune_every_k_draft.trim().parse::<usize>() {
                Ok(k) if (1..=1000).contains(&k) => {
                    state.transpose_prune.prune_every_k_rows = k;
                    state.validation_error = None;
                    push_prune(k, avg_win, &mut draft_spec, intents);
                }
                _ => {
                    state.validation_error = Some(String::from("Keep every K rows must be an integer between 1 and 1000."));
                }
            }
        }

        let can_inc = every_k < 1000;
        let plus =
            row.add_enabled(can_inc, crate::egui_shell::ui_kit::egui_button(row, "+", crate::egui_shell::ui_kit::ButtonRole::Secondary, false));
        FormCtx::modal(row, tokens, meta).record_modal(&plus, "edit.transform.prune.every_k.plus", "button", "+", None, can_inc);
        if plus.clicked() {
            let next_k = (every_k + 1).min(1000);
            state.transpose_prune.prune_every_k_rows = next_k;
            state.transpose_prune.prune_every_k_draft = next_k.to_string();
            state.validation_error = None;
            push_prune(next_k, avg_win, &mut draft_spec, intents);
        }
    });

    ui.add_space(4.0);
    let avg_chk =
        modal_checkbox(ui, meta, "edit.transform.prune.average_window", "Average each K-row block", &mut avg_win, &ControlEnablement::enabled());
    if avg_chk.changed() {
        state.transpose_prune.prune_average_window = avg_win;
        push_prune(state.transpose_prune.prune_every_k_rows.max(1), avg_win, &mut draft_spec, intents);
    }
}
