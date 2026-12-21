//! Prune Rows modal body.

use crate::modal_predicates::ControlEnablement;
use curvebook_doc::{AnalysisKind, AnalysisSpec, TransformAnalysisSpec};
use egui::RichText;

use super::super::form_ctx::FormCtx;
use super::super::{PendingUiIntents, UiIntent};
use super::helpers::{TransformModalCtx, modal_checkbox, modal_text_field};

pub(super) fn render_prune_rows_body(form: &mut FormCtx<'_>, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let state = &mut *cx.state;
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

    form.ui.label(RichText::new("Row Pruning Options:").strong().color(tokens.text_primary));
    form.horizontal(|row| {
        row.ui.label("Keep every K rows:");
        let min_btn = egui::vec2(row.tokens.metrics.min_hit_target_pt, row.tokens.metrics.min_hit_target_pt);
        let can_dec = every_k > 1;
        let minus = row.ui.add_enabled(
            can_dec,
            crate::egui_shell::ui_kit::egui_button(row.ui, "\u{2212}", crate::egui_shell::ui_kit::ButtonRole::Secondary, false).min_size(min_btn),
        );
        minus.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can_dec, String::from("Decrease keep-every-K-rows")));
        let minus = crate::egui_shell::ui_kit::show_tooltip(
            &minus,
            row.tokens,
            crate::egui_shell::ui_kit::TooltipSpec::new(if can_dec { "Decrease keep-every-K-rows" } else { "Already at minimum interval (1 row)." }),
        );
        row.record_response(
            &minus,
            crate::egui_shell::FrameInspectEntryInput::new("edit.transform.prune.every_k.minus", "button", "Decrease keep-every-K-rows")
                .enabled(can_dec)
                .disabled_reason((!can_dec).then_some("Already at minimum interval (1 row).")),
        );
        if minus.clicked() {
            let next_k = every_k.saturating_sub(1).max(1);
            state.transpose_prune.prune_every_k_rows = next_k;
            state.transpose_prune.prune_every_k_draft = next_k.to_string();
            state.validation_error = None;
            push_prune(next_k, avg_win, &mut draft_spec, intents);
        }

        let k_edit = modal_text_field(
            row,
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
        let plus = row.ui.add_enabled(
            can_inc,
            crate::egui_shell::ui_kit::egui_button(row.ui, "+", crate::egui_shell::ui_kit::ButtonRole::Secondary, false).min_size(min_btn),
        );
        plus.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can_inc, String::from("Increase keep-every-K-rows")));
        let plus = crate::egui_shell::ui_kit::show_tooltip(
            &plus,
            row.tokens,
            crate::egui_shell::ui_kit::TooltipSpec::new(if can_inc {
                "Increase keep-every-K-rows"
            } else {
                "Already at maximum interval (1000 rows)."
            }),
        );
        row.record_response(
            &plus,
            crate::egui_shell::FrameInspectEntryInput::new("edit.transform.prune.every_k.plus", "button", "Increase keep-every-K-rows")
                .enabled(can_inc)
                .disabled_reason((!can_inc).then_some("Already at maximum interval (1000 rows).")),
        );
        if plus.clicked() {
            let next_k = (every_k + 1).min(1000);
            state.transpose_prune.prune_every_k_rows = next_k;
            state.transpose_prune.prune_every_k_draft = next_k.to_string();
            state.validation_error = None;
            push_prune(next_k, avg_win, &mut draft_spec, intents);
        }
    });

    form.ui.add_space(4.0);
    let avg_chk =
        modal_checkbox(form, "edit.transform.prune.average_window", "Average each K-row block", &mut avg_win, &ControlEnablement::enabled());
    if avg_chk.changed() {
        state.transpose_prune.prune_average_window = avg_win;
        push_prune(state.transpose_prune.prune_every_k_rows.max(1), avg_win, &mut draft_spec, intents);
    }
}
