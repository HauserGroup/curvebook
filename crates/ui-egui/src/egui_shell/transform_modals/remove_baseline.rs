//! Remove Baseline modal body.

use curvebook_doc::{AnalysisKind, BaselineOperation, TransformAnalysisSpec};

use super::super::UiIntent;
use super::super::form_ctx::{CheckItem, FormCtx, RadioItem};
use super::helpers::{TitleAtExt, TransformModalCtx, modal_secondary_btn, toggle_col_nonempty};

pub(super) fn render_remove_baseline_body(form: &mut FormCtx<'_>, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    let mut draft_spec = app.canvas_dialogs.edit_params.draft.clone();
    let (cur_cols, cur_op) = match draft_spec.as_ref().map(|s| &s.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns, operation, .. })) => {
            (baseline_columns.clone(), *operation)
        }
        _ => (if state.baseline.cols.is_empty() { vec![0] } else { state.baseline.cols.clone() }, state.baseline.op),
    };

    form.section_title("Baseline Columns (row-wise mean when multiple selected)");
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
    let col_items: Vec<CheckItem<'_, usize>> = (0..col_count)
        .map(|c| {
            let selected = cur_cols.contains(&c);
            let title = ds.map_or_else(|| format!("Col {}", c + 1), |s| s.title_at(c));
            CheckItem::new(format!("edit.transform.baseline_col.{c}"), title, selected, c)
        })
        .collect();
    let mut toggled_col = None;
    form.check_list(col_items, |c| toggled_col = Some(c));
    if let Some(c) = toggled_col {
        let mut next_cols = cur_cols.clone();
        toggle_col_nonempty(&mut next_cols, c);
        if from_edit {
            patch_rb(&|cols, _| *cols = next_cols.clone());
        } else {
            state.baseline.cols = next_cols;
        }
    }

    form.ui.add_space(form.tokens.metrics.space_md);
    form.section_title("Baseline Operation");
    let op_items = [
        RadioItem::new("edit.transform.baseline_operation.difference", "Difference (Y - B)", BaselineOperation::Difference),
        RadioItem::new("edit.transform.baseline_operation.ratio", "Ratio (Y / B)", BaselineOperation::Ratio),
        RadioItem::new("edit.transform.baseline_operation.percent", "Percent Change 100*(Y-B)/B", BaselineOperation::PercentChange),
        RadioItem::new("edit.transform.baseline_operation.fraction", "Fractional (Y-B)/B", BaselineOperation::FractionalChange),
    ];
    if let Some(op) = form.radio_grid(op_items, |&o| cur_op == o) {
        if from_edit {
            patch_rb(&|_, operation| *operation = op);
        } else {
            state.baseline.op = op;
        }
    }
    if modal_secondary_btn(form, "edit.transform.baseline_operation", "Cycle Operation", "Baseline Operation") {
        if from_edit {
            let next = next_baseline_operation(cur_op);
            patch_rb(&|_, operation| *operation = next);
        } else {
            state.baseline.op = next_baseline_operation(state.baseline.op);
        }
    }

    state.validation_error = if cur_cols.is_empty() { Some(String::from("Select at least one baseline column.")) } else { None };
}

/// Next operation in the "Cycle Operation" order (shared by edit and standalone modes).
fn next_baseline_operation(op: BaselineOperation) -> BaselineOperation {
    match op {
        BaselineOperation::Difference => BaselineOperation::Ratio,
        BaselineOperation::Ratio => BaselineOperation::PercentChange,
        BaselineOperation::PercentChange => BaselineOperation::FractionalChange,
        BaselineOperation::Add => BaselineOperation::Multiply,
        BaselineOperation::FractionalChange | BaselineOperation::Multiply => BaselineOperation::Difference,
    }
}
