//! Normalize Series modal body and draft sync helpers.

use crate::modal_predicates::ControlEnablement;
use curvebook_doc::{AnalysisKind, NormalizeAnchor, TransformAnalysisSpec};
use egui::{RichText, Ui};

use crate::UiApp;

use super::super::{PendingUiIntents, UiIntent};
use super::helpers::{TransformModalCtx, modal_checkbox, modal_pill_with_val};
use super::state::TransformModalsEguiState;

fn normalize_zero_anchor_from_idx(idx: usize) -> NormalizeAnchor {
    match idx {
        1 => NormalizeAnchor::FirstRow,
        2 => NormalizeAnchor::FixedValue(0.0),
        _ => NormalizeAnchor::ColumnMin,
    }
}

fn normalize_hundred_anchor_from_idx(idx: usize) -> NormalizeAnchor {
    match idx {
        1 => NormalizeAnchor::ColumnSum,
        2 => NormalizeAnchor::LastRow,
        _ => NormalizeAnchor::ColumnMax,
    }
}

fn push_normalize_edit_draft(
    app: &UiApp,
    state: &TransformModalsEguiState,
    zero_override: Option<NormalizeAnchor>,
    hundred_override: Option<NormalizeAnchor>,
    intents: &mut PendingUiIntents,
) {
    let Some(mut spec) = app.canvas_dialogs.edit_params.draft.clone() else {
        return;
    };
    if let AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, output_percent, per_data_set }) = &mut spec.kind {
        if let Some(z) = zero_override {
            *zero_anchor = z;
        } else if matches!(zero_anchor, NormalizeAnchor::ColumnMin | NormalizeAnchor::FirstRow | NormalizeAnchor::FixedValue(0.0)) {
            *zero_anchor = normalize_zero_anchor_from_idx(state.normalize.zero_idx);
        }
        if let Some(h) = hundred_override {
            *hundred_anchor = h;
        } else if matches!(hundred_anchor, NormalizeAnchor::ColumnMax | NormalizeAnchor::ColumnSum | NormalizeAnchor::LastRow) {
            *hundred_anchor = normalize_hundred_anchor_from_idx(state.normalize.hundred_idx);
        }
        *output_percent = state.normalize.percent;
        *per_data_set = state.normalize.per_dataset;
        intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec) });
    }
}

pub(super) fn render_normalize_body(ui: &mut Ui, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;
    ui.label(RichText::new(format!("Normalize Series ({})", ds.map_or("Sheet", |s| s.title.as_str()))).strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        row.label("0% Anchor:");
        for (idx, lbl) in [(0usize, "Smallest value"), (1, "First row"), (2, "Fixed 0.0")] {
            if modal_pill_with_val(
                row,
                tokens,
                meta,
                &format!("edit.transform.norm_zero.{idx}"),
                "radio",
                lbl,
                (state.normalize.zero_idx == idx, false),
            ) {
                state.normalize.zero_idx = idx;
                if from_edit {
                    push_normalize_edit_draft(app, state, Some(normalize_zero_anchor_from_idx(idx)), None, intents);
                }
            }
        }
    });
    ui.horizontal_wrapped(|row| {
        row.label("100% Anchor:");
        for (idx, lbl) in [(0usize, "Largest value"), (1, "Sum of column"), (2, "Last row")] {
            if modal_pill_with_val(
                row,
                tokens,
                meta,
                &format!("edit.transform.norm_hundred.{idx}"),
                "radio",
                lbl,
                (state.normalize.hundred_idx == idx, false),
            ) {
                state.normalize.hundred_idx = idx;
                if from_edit {
                    push_normalize_edit_draft(app, state, None, Some(normalize_hundred_anchor_from_idx(idx)), intents);
                }
            }
        }
    });
    ui.horizontal_wrapped(|row| {
        let pct_resp = modal_checkbox(
            row,
            meta,
            "edit.transform.norm_percent",
            "Scale output to 0-100% (unchecked = 0-1 fraction)",
            &mut state.normalize.percent,
            &ControlEnablement::enabled(),
        );
        if pct_resp.changed() && from_edit {
            push_normalize_edit_draft(app, state, None, None, intents);
        }
        let ds_resp = modal_checkbox(
            row,
            meta,
            "edit.transform.norm_per_dataset",
            "Normalize each data set independently",
            &mut state.normalize.per_dataset,
            &ControlEnablement::enabled(),
        );
        if ds_resp.changed() && from_edit {
            push_normalize_edit_draft(app, state, None, None, intents);
        }
        let _ = modal_checkbox(
            row,
            meta,
            "edit.transform.normalize.create_graph",
            "Create new graph of normalized results",
            &mut state.create_new_graph,
            &ControlEnablement::enabled(),
        );
    });
}
