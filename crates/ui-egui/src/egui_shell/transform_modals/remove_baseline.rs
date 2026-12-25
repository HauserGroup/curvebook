//! Remove Baseline modal body, validation, and draft sync helpers.

use curvebook_doc::{AnalysisKind, BaselineKind, BaselineOperation, DataSheet, TableKind, TransformAnalysisSpec};
use egui::RichText;

use crate::grid_view::{format_localized_draft_f64, parse_localized_number_input};
use crate::i18n::LocalePreset;
use crate::modal_predicates::ControlEnablement;

use super::super::UiIntent;
use super::super::form_ctx::{CheckItem, FormCtx, RadioItem};
use super::helpers::{TitleAtExt, TransformModalCtx, modal_checkbox, modal_secondary_btn, modal_text_field, toggle_col_nonempty};
use super::state::{BaselineSourceMode, RemoveBaselineDraft, TransformModalsEguiState};

pub(super) fn sync_remove_baseline_from_spec(
    baseline_columns: &[usize],
    operation: BaselineOperation,
    baseline_kind: Option<&BaselineKind>,
    retain_unselected_columns: bool,
    locale_preset: &LocalePreset,
    draft: &mut RemoveBaselineDraft,
) {
    draft.op = operation;
    draft.retain_unselected_columns = retain_unselected_columns;
    draft.cols = if baseline_columns.is_empty() { vec![0] } else { baseline_columns.to_vec() };
    match baseline_kind {
        None => {
            draft.source_mode = BaselineSourceMode::ColumnsRowWise;
        }
        Some(BaselineKind::ColumnsRowWise(cols)) => {
            draft.source_mode = BaselineSourceMode::ColumnsRowWise;
            if !cols.is_empty() {
                draft.cols = cols.clone();
            }
        }
        Some(BaselineKind::ColumnsMean(cols)) => {
            draft.source_mode = BaselineSourceMode::ColumnsMean;
            if !cols.is_empty() {
                draft.cols = cols.clone();
            }
        }
        Some(BaselineKind::RowRangeMean { start_row, end_row }) => {
            draft.source_mode = BaselineSourceMode::RowRangeMean;
            draft.start_row_draft = start_row.saturating_add(1).to_string();
            draft.end_row_draft = end_row.saturating_add(1).to_string();
        }
        Some(BaselineKind::Constant(v)) => {
            draft.source_mode = BaselineSourceMode::Constant;
            draft.constant_draft = format_localized_draft_f64(*v, locale_preset);
        }
        Some(BaselineKind::FirstAndLastLinear { first_k, last_k }) => {
            draft.source_mode = BaselineSourceMode::FirstAndLastLinear;
            draft.first_k_draft = (*first_k).max(1).to_string();
            draft.last_k_draft = (*last_k).max(1).to_string();
        }
        Some(BaselineKind::OlsLinearWithX { first_k, last_k }) => {
            draft.source_mode = BaselineSourceMode::OlsLinearWithX;
            draft.first_k_draft = (*first_k).max(1).to_string();
            draft.last_k_draft = (*last_k).max(1).to_string();
        }
        Some(BaselineKind::PairedEveryOtherColumn) => {
            draft.source_mode = BaselineSourceMode::PairedEveryOtherColumn;
        }
    }
}

fn parse_positive_row_int(raw: &str, label: &str, max_rows: usize) -> Result<usize, String> {
    let trimmed = raw.trim();
    let val = trimmed.parse::<usize>().ok().filter(|&n| n >= 1).ok_or_else(|| format!("{label}: enter an integer >= 1."))?;
    if max_rows > 0 && val > max_rows {
        return Err(format!("{label}: must be between 1 and {max_rows} (the table has {max_rows} rows)."));
    }
    Ok(val)
}

/// Validate Remove Baseline modal inputs and build a typed [`TransformAnalysisSpec::RemoveBaseline`].
pub(super) fn validate_and_build_remove_baseline_spec(
    ds: Option<&DataSheet>,
    state: &TransformModalsEguiState,
    locale_preset: &LocalePreset,
) -> Result<TransformAnalysisSpec, String> {
    let col_count = ds.map_or(0, |s| s.archetype.column_count());
    let row_count = ds.map_or(0, |s| s.archetype.row_count());
    let b = &state.baseline;

    let (baseline_columns, baseline_kind) = match b.source_mode {
        BaselineSourceMode::ColumnsRowWise => {
            if b.cols.is_empty() {
                return Err(String::from("Select at least one baseline column."));
            }
            (b.cols.clone(), None)
        }
        BaselineSourceMode::ColumnsMean => {
            if b.cols.is_empty() {
                return Err(String::from("Select at least one baseline column."));
            }
            (b.cols.clone(), Some(BaselineKind::ColumnsMean(b.cols.clone())))
        }
        BaselineSourceMode::RowRangeMean => {
            if ds.is_some() && row_count == 0 {
                return Err(String::from("Table has no rows for a row-range baseline."));
            }
            let start_1 = parse_positive_row_int(&b.start_row_draft, "Start row", row_count)?;
            let end_1 = parse_positive_row_int(&b.end_row_draft, "End row", row_count)?;
            if start_1 > end_1 {
                return Err(format!("Start row ({start_1}) must be <= end row ({end_1}); adjust the row range."));
            }
            (Vec::new(), Some(BaselineKind::RowRangeMean { start_row: start_1 - 1, end_row: end_1 - 1 }))
        }
        BaselineSourceMode::Constant => {
            let trimmed = b.constant_draft.trim();
            if trimmed.is_empty() {
                return Err(String::from("Baseline constant: enter a finite numeric value."));
            }
            let v = parse_localized_number_input(trimmed, locale_preset)
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("Baseline constant: `{trimmed}` is not a finite number; enter a valid numeric value."))?;
            (Vec::new(), Some(BaselineKind::Constant(v)))
        }
        BaselineSourceMode::FirstAndLastLinear => {
            if ds.is_some() && row_count == 0 {
                return Err(String::from("Table has no rows for a linear-trend baseline."));
            }
            let first_k = parse_positive_row_int(&b.first_k_draft, "First K rows", row_count)?;
            let last_k = parse_positive_row_int(&b.last_k_draft, "Last K rows", row_count)?;
            (Vec::new(), Some(BaselineKind::FirstAndLastLinear { first_k, last_k }))
        }
        BaselineSourceMode::OlsLinearWithX => {
            if let Some(sheet) = ds
                && sheet.kind() != TableKind::Xy
            {
                return Err(String::from("OLS linear baseline against X requires an XY table."));
            }
            if ds.is_some() && row_count == 0 {
                return Err(String::from("Table has no rows for an OLS linear baseline."));
            }
            let first_k = parse_positive_row_int(&b.first_k_draft, "First K rows", row_count)?;
            let last_k = parse_positive_row_int(&b.last_k_draft, "Last K rows", row_count)?;
            (Vec::new(), Some(BaselineKind::OlsLinearWithX { first_k, last_k }))
        }
        BaselineSourceMode::PairedEveryOtherColumn => {
            if ds.is_some() && (col_count < 2 || !col_count.is_multiple_of(2)) {
                return Err(format!("Paired every-other-column baseline requires an even number of columns (at least 2); table has {col_count}."));
            }
            (Vec::new(), Some(BaselineKind::PairedEveryOtherColumn))
        }
    };

    Ok(TransformAnalysisSpec::RemoveBaseline {
        baseline_columns,
        operation: b.op,
        baseline_kind,
        retain_unselected_columns: b.retain_unselected_columns,
    })
}

pub(super) fn render_remove_baseline_body(form: &mut FormCtx<'_>, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    let mut changed = false;

    let col_count = ds.map_or(2, |s| s.archetype.column_count());
    let row_count = ds.map_or(0, |s| s.archetype.row_count());
    let is_xy = ds.is_some_and(|s| s.kind() == TableKind::Xy);

    form.section_title("Baseline Source");
    let ols_enablement = if is_xy {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("OLS linear baseline against X is available only for XY tables.")
    };
    let paired_enablement = if col_count >= 2 && col_count.is_multiple_of(2) {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Paired every-other-column baseline requires an even number of columns (at least 2).")
    };
    let source_items = [
        RadioItem::new("edit.transform.baseline_source.columns_row_wise", "Row-wise mean of columns", BaselineSourceMode::ColumnsRowWise),
        RadioItem::new("edit.transform.baseline_source.columns_mean", "Grand mean of columns", BaselineSourceMode::ColumnsMean),
        RadioItem::new("edit.transform.baseline_source.row_range_mean", "Mean of row range", BaselineSourceMode::RowRangeMean),
        RadioItem::new("edit.transform.baseline_source.constant", "Fixed constant", BaselineSourceMode::Constant),
        RadioItem::new(
            "edit.transform.baseline_source.first_last_linear",
            "Linear trend (first & last rows)",
            BaselineSourceMode::FirstAndLastLinear,
        ),
        RadioItem::new("edit.transform.baseline_source.ols_linear_x", "OLS linear trend vs X", BaselineSourceMode::OlsLinearWithX)
            .with_enablement(ols_enablement),
        RadioItem::new("edit.transform.baseline_source.paired_every_other", "Paired every-other column", BaselineSourceMode::PairedEveryOtherColumn)
            .with_enablement(paired_enablement),
    ];
    if let Some(mode) = form.radio_grid(source_items, |&m| state.baseline.source_mode == m) {
        state.baseline.source_mode = mode;
        if matches!(mode, BaselineSourceMode::ColumnsRowWise | BaselineSourceMode::ColumnsMean) && state.baseline.cols.is_empty() && col_count > 0 {
            state.baseline.cols = vec![0];
        }
        changed = true;
    }

    form.ui.add_space(tokens.metrics.space_xs);
    match state.baseline.source_mode {
        BaselineSourceMode::ColumnsRowWise | BaselineSourceMode::ColumnsMean => {
            let subheading = if state.baseline.source_mode == BaselineSourceMode::ColumnsRowWise {
                "Baseline Columns (row-wise mean when multiple selected)"
            } else {
                "Baseline Columns (single grand mean across selected columns and all rows)"
            };
            form.ui.label(RichText::new(subheading).color(tokens.text_muted).size(tokens.metrics.font_ui_small_pt));
            let cur_cols = state.baseline.cols.clone();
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
                toggle_col_nonempty(&mut state.baseline.cols, c);
                changed = true;
            }
        }
        BaselineSourceMode::RowRangeMean => {
            form.horizontal_wrapped(|row| {
                row.ui.label("Start row (1-based):");
                changed |=
                    modal_text_field(row, "edit.transform.baseline.start_row", "Start row", &mut state.baseline.start_row_draft, Some("1"), 72.0)
                        .changed();
                row.ui.label("End row:");
                changed |=
                    modal_text_field(row, "edit.transform.baseline.end_row", "End row", &mut state.baseline.end_row_draft, Some("1"), 72.0).changed();
                if row_count > 0 {
                    row.ui.label(RichText::new(format!("(1–{row_count}, inclusive)")).color(tokens.text_muted).size(tokens.metrics.font_ui_small_pt));
                }
            });
        }
        BaselineSourceMode::Constant => {
            form.horizontal(|row| {
                row.ui.label("Baseline constant:");
                changed |= modal_text_field(
                    row,
                    "edit.transform.baseline.constant",
                    "Baseline constant",
                    &mut state.baseline.constant_draft,
                    Some("0.0"),
                    110.0,
                )
                .changed();
            });
        }
        BaselineSourceMode::FirstAndLastLinear | BaselineSourceMode::OlsLinearWithX => {
            form.horizontal_wrapped(|row| {
                row.ui.label("First K rows:");
                changed |=
                    modal_text_field(row, "edit.transform.baseline.first_k", "First K rows", &mut state.baseline.first_k_draft, Some("1"), 72.0)
                        .changed();
                row.ui.label("Last K rows:");
                changed |= modal_text_field(row, "edit.transform.baseline.last_k", "Last K rows", &mut state.baseline.last_k_draft, Some("1"), 72.0)
                    .changed();
                if row_count > 0 {
                    row.ui.label(RichText::new(format!("(1–{row_count} rows)")).color(tokens.text_muted).size(tokens.metrics.font_ui_small_pt));
                }
            });
        }
        BaselineSourceMode::PairedEveryOtherColumn => {
            form.ui.label(
                RichText::new("Uses odd columns (1, 3, …) as row-wise baselines for paired even columns (2, 4, …).")
                    .color(tokens.text_muted)
                    .size(tokens.metrics.font_ui_small_pt),
            );
        }
    }

    form.ui.add_space(tokens.metrics.space_md);
    form.section_title("Baseline Operation");
    let op_items = [
        RadioItem::new("edit.transform.baseline_operation.difference", "Difference (Y - B)", BaselineOperation::Difference),
        RadioItem::new("edit.transform.baseline_operation.ratio", "Ratio (Y / B)", BaselineOperation::Ratio),
        RadioItem::new("edit.transform.baseline_operation.percent", "Percent Change 100*(Y-B)/B", BaselineOperation::PercentChange),
        RadioItem::new("edit.transform.baseline_operation.fraction", "Fractional (Y-B)/B", BaselineOperation::FractionalChange),
        RadioItem::new("edit.transform.baseline_operation.add", "Add (Y + B)", BaselineOperation::Add),
        RadioItem::new("edit.transform.baseline_operation.multiply", "Multiply (Y * B)", BaselineOperation::Multiply),
    ];
    if let Some(op) = form.radio_grid(op_items, |&o| state.baseline.op == o) {
        state.baseline.op = op;
        changed = true;
    }
    if modal_secondary_btn(form, "edit.transform.baseline_operation", "Cycle Operation", "Baseline Operation") {
        state.baseline.op = next_baseline_operation(state.baseline.op);
        changed = true;
    }

    form.ui.add_space(tokens.metrics.space_xs);
    let retain_resp = modal_checkbox(
        form,
        "edit.transform.baseline.retain_unselected",
        "Keep baseline / unselected columns in output",
        &mut state.baseline.retain_unselected_columns,
        &ControlEnablement::enabled(),
    );
    changed |= retain_resp.changed();

    match validate_and_build_remove_baseline_spec(ds, state, &app.locale_preset) {
        Ok(tr_spec) => {
            state.validation_error = None;
            if from_edit
                && changed
                && let Some(mut spec) = app.canvas_dialogs.edit_params.draft.clone()
            {
                spec.kind = AnalysisKind::Transform(tr_spec);
                intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec) });
            }
        }
        Err(err) => {
            state.validation_error = Some(err);
        }
    }
}

/// Next operation in the "Cycle Operation" order (shared by edit and standalone modes).
fn next_baseline_operation(op: BaselineOperation) -> BaselineOperation {
    match op {
        BaselineOperation::Difference => BaselineOperation::Ratio,
        BaselineOperation::Ratio => BaselineOperation::PercentChange,
        BaselineOperation::PercentChange => BaselineOperation::FractionalChange,
        BaselineOperation::FractionalChange => BaselineOperation::Add,
        BaselineOperation::Add => BaselineOperation::Multiply,
        BaselineOperation::Multiply => BaselineOperation::Difference,
    }
}
