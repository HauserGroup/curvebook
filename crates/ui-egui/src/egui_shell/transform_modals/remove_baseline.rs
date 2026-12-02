//! Remove Baseline modal body.

use curvebook_doc::{AnalysisKind, BaselineOperation, TransformAnalysisSpec};
use egui::{RichText, Ui};

use super::super::UiIntent;
use super::helpers::{TitleAtExt, TransformModalCtx, modal_pill_with_val, modal_radio_pill, modal_secondary_btn, toggle_col_nonempty};

pub(super) fn render_remove_baseline_body(ui: &mut Ui, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;
    let mut draft_spec = app.canvas_dialogs.edit_params.draft.clone();
    let (cur_cols, cur_op) = match draft_spec.as_ref().map(|s| &s.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns, operation, .. })) => {
            (baseline_columns.clone(), *operation)
        }
        _ => (
            if state.baseline_cols.is_empty() { vec![0] } else { state.baseline_cols.clone() },
            match state.baseline_op {
                1 => BaselineOperation::Ratio,
                2 => BaselineOperation::PercentChange,
                3 => BaselineOperation::FractionalChange,
                4 => BaselineOperation::Add,
                5 => BaselineOperation::Multiply,
                _ => BaselineOperation::Difference,
            },
        ),
    };

    ui.label(RichText::new("Baseline Columns (row-wise mean when multiple selected):").strong().color(tokens.text_primary));
    let col_count = ds.map_or(2, |s| s.archetype.column_count());
    let mut patch_rb = |update: &dyn Fn(&mut Vec<usize>, &mut BaselineOperation)| {
        if from_edit
            && let Some(spec) = draft_spec.as_mut()
            && let AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns, operation, .. }) = &mut spec.kind
        {
            update(baseline_columns, operation);
            intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
        }
    };
    ui.horizontal_wrapped(|row| {
        for c in 0..col_count {
            let selected = cur_cols.contains(&c);
            let title = ds.map_or_else(|| format!("Col {}", c + 1), |s| s.title_at(c));
            if modal_pill_with_val(row, tokens, meta, &format!("edit.transform.baseline_col.{c}"), "checkbox", &title, (selected, true)) {
                let mut next_cols = cur_cols.clone();
                toggle_col_nonempty(&mut next_cols, c);
                if from_edit {
                    patch_rb(&|cols, _| *cols = next_cols.clone());
                } else {
                    state.baseline_cols = next_cols;
                }
            }
        }
    });

    ui.add_space(6.0);
    ui.label(RichText::new("Baseline Operation:").strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        for (idx, op, slug, lbl) in [
            (0usize, BaselineOperation::Difference, "difference", "Difference (Y - B)"),
            (1, BaselineOperation::Ratio, "ratio", "Ratio (Y / B)"),
            (2, BaselineOperation::PercentChange, "percent", "Percent Change 100*(Y-B)/B"),
            (3, BaselineOperation::FractionalChange, "fraction", "Fractional (Y-B)/B"),
        ] {
            if modal_radio_pill(row, tokens, meta, &format!("edit.transform.baseline_operation.{slug}"), lbl, cur_op == op) {
                if from_edit {
                    patch_rb(&|_, operation| *operation = op);
                } else {
                    state.baseline_op = idx;
                }
            }
        }
        if modal_secondary_btn(row, meta, "edit.transform.baseline_operation", "Cycle Operation", "Baseline Operation") {
            if from_edit {
                let next = match cur_op {
                    BaselineOperation::Difference => BaselineOperation::Ratio,
                    BaselineOperation::Ratio => BaselineOperation::PercentChange,
                    BaselineOperation::PercentChange => BaselineOperation::FractionalChange,
                    BaselineOperation::Add => BaselineOperation::Multiply,
                    BaselineOperation::FractionalChange | BaselineOperation::Multiply => BaselineOperation::Difference,
                };
                patch_rb(&|_, operation| *operation = next);
            } else {
                state.baseline_op = (state.baseline_op + 1) % 4;
            }
        }
    });

    state.validation_error = if cur_cols.is_empty() { Some(String::from("Select at least one baseline column.")) } else { None };
}
