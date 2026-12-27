//! Normalize Series modal body, validation, and draft sync helpers.

use curvebook_doc::{AnalysisKind, DataSheet, NormalizeAnchor, TransformAnalysisSpec};
use egui::RichText;

use crate::UiApp;
use crate::grid_view::{format_localized_draft_f64, parse_localized_number_input};
use crate::i18n::LocalePreset;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::{PendingUiIntents, UiIntent};
use super::helpers::{TitleAtExt, TransformModalCtx, modal_checkbox, modal_text_field, render_modal_dropdown};
use super::state::TransformModalsEguiState;

const ZERO_CUSTOM_IDX: usize = 3;
const ZERO_CONTROL_COL_IDX: usize = 4;
const HUNDRED_CUSTOM_IDX: usize = 3;
const HUNDRED_CONTROL_COL_IDX: usize = 4;

fn parse_anchor_custom_f64(raw: &str, label: &str, locale_preset: &LocalePreset) -> Result<f64, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{label}: enter a finite numeric value."));
    }
    parse_localized_number_input(trimmed, locale_preset)
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("{label}: `{trimmed}` is not a finite number; enter a valid numeric value."))
}

fn resolve_zero_anchor(
    ds: Option<&DataSheet>,
    state: &TransformModalsEguiState,
    existing: Option<&NormalizeAnchor>,
    locale_preset: &LocalePreset,
) -> Result<NormalizeAnchor, String> {
    match state.normalize.zero_idx {
        Some(0) => Ok(NormalizeAnchor::ColumnMin),
        Some(1) => Ok(NormalizeAnchor::FirstRow),
        Some(2) => Ok(NormalizeAnchor::FixedValue(0.0)),
        Some(ZERO_CUSTOM_IDX) => {
            let v = parse_anchor_custom_f64(&state.normalize.zero_custom_draft, "0% anchor value", locale_preset)?;
            Ok(NormalizeAnchor::FixedValue(v))
        }
        Some(ZERO_CONTROL_COL_IDX) => {
            let col = state.normalize.zero_control_col;
            if let Some(sheet) = ds
                && col >= sheet.archetype.column_count()
            {
                return Err(format!("0% control column index {} is out of range for `{}`.", col + 1, sheet.title));
            }
            Ok(NormalizeAnchor::ControlColumnMean { column: col })
        }
        Some(_) => Ok(NormalizeAnchor::ColumnMin),
        None => Ok(existing.cloned().unwrap_or(NormalizeAnchor::ColumnMin)),
    }
}

fn resolve_hundred_anchor(
    ds: Option<&DataSheet>,
    state: &TransformModalsEguiState,
    existing: Option<&NormalizeAnchor>,
    locale_preset: &LocalePreset,
) -> Result<NormalizeAnchor, String> {
    match state.normalize.hundred_idx {
        Some(0) => Ok(NormalizeAnchor::ColumnMax),
        Some(1) => Ok(NormalizeAnchor::ColumnSum),
        Some(2) => Ok(NormalizeAnchor::LastRow),
        Some(HUNDRED_CUSTOM_IDX) => {
            let v = parse_anchor_custom_f64(&state.normalize.hundred_custom_draft, "100% anchor value", locale_preset)?;
            Ok(NormalizeAnchor::FixedValue(v))
        }
        Some(HUNDRED_CONTROL_COL_IDX) => {
            let col = state.normalize.hundred_control_col;
            if let Some(sheet) = ds
                && col >= sheet.archetype.column_count()
            {
                return Err(format!("100% control column index {} is out of range for `{}`.", col + 1, sheet.title));
            }
            Ok(NormalizeAnchor::ControlColumnMean { column: col })
        }
        Some(_) => Ok(NormalizeAnchor::ColumnMax),
        None => Ok(existing.cloned().unwrap_or(NormalizeAnchor::ColumnMax)),
    }
}

/// Validate Normalize modal inputs and build a typed [`TransformAnalysisSpec::Normalize`].
pub(super) fn validate_and_build_normalize_spec(
    ds: Option<&DataSheet>,
    state: &TransformModalsEguiState,
    existing_anchors: (Option<&NormalizeAnchor>, Option<&NormalizeAnchor>),
    locale_preset: &LocalePreset,
) -> Result<TransformAnalysisSpec, String> {
    let zero_anchor = resolve_zero_anchor(ds, state, existing_anchors.0, locale_preset)?;
    let hundred_anchor = resolve_hundred_anchor(ds, state, existing_anchors.1, locale_preset)?;
    if let (NormalizeAnchor::FixedValue(z), NormalizeAnchor::FixedValue(h)) = (&zero_anchor, &hundred_anchor)
        && z == h
    {
        return Err(String::from("0% and 100% fixed anchors cannot be equal (zero span); enter distinct values."));
    }
    if let (NormalizeAnchor::ControlColumnMean { column: zc }, NormalizeAnchor::ControlColumnMean { column: hc }) = (&zero_anchor, &hundred_anchor)
        && zc == hc
    {
        return Err(String::from("0% and 100% anchors cannot use the same control column (zero span); choose two different columns."));
    }
    Ok(TransformAnalysisSpec::Normalize {
        zero_anchor,
        hundred_anchor,
        output_percent: state.normalize.percent,
        per_data_set: state.normalize.per_dataset,
    })
}

pub(super) fn sync_normalize_from_spec(
    zero_anchor: &NormalizeAnchor,
    hundred_anchor: &NormalizeAnchor,
    output_percent: bool,
    per_data_set: bool,
    locale_preset: &LocalePreset,
    draft: &mut super::state::NormalizeDraft,
) {
    match zero_anchor {
        NormalizeAnchor::ColumnMin => draft.zero_idx = Some(0),
        NormalizeAnchor::FirstRow => draft.zero_idx = Some(1),
        NormalizeAnchor::FixedValue(v) if *v == 0.0 => draft.zero_idx = Some(2),
        NormalizeAnchor::FixedValue(v) => {
            draft.zero_idx = Some(ZERO_CUSTOM_IDX);
            draft.zero_custom_draft = format_localized_draft_f64(*v, locale_preset);
        }
        NormalizeAnchor::ControlColumnMean { column } => {
            draft.zero_idx = Some(ZERO_CONTROL_COL_IDX);
            draft.zero_control_col = *column;
        }
        _ => draft.zero_idx = None,
    }
    match hundred_anchor {
        NormalizeAnchor::ColumnMax => draft.hundred_idx = Some(0),
        NormalizeAnchor::ColumnSum => draft.hundred_idx = Some(1),
        NormalizeAnchor::LastRow => draft.hundred_idx = Some(2),
        NormalizeAnchor::FixedValue(v) => {
            draft.hundred_idx = Some(HUNDRED_CUSTOM_IDX);
            draft.hundred_custom_draft = format_localized_draft_f64(*v, locale_preset);
        }
        NormalizeAnchor::ControlColumnMean { column } => {
            draft.hundred_idx = Some(HUNDRED_CONTROL_COL_IDX);
            draft.hundred_control_col = *column;
        }
        _ => draft.hundred_idx = None,
    }
    draft.percent = output_percent;
    draft.per_dataset = per_data_set;
}

fn push_normalize_edit_draft(app: &UiApp, tr_spec: TransformAnalysisSpec, intents: &mut PendingUiIntents) {
    let Some(mut spec) = app.canvas_dialogs.edit_params.draft.clone() else {
        return;
    };
    spec.kind = AnalysisKind::Transform(tr_spec);
    intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec) });
}

fn format_normalize_anchor(
    anchor: &NormalizeAnchor,
    doc: &curvebook_doc::ProjectDocument,
    ds: Option<&DataSheet>,
    locale_preset: &LocalePreset,
) -> String {
    match anchor {
        NormalizeAnchor::ColumnMin => String::from("Smallest value"),
        NormalizeAnchor::ColumnMax => String::from("Largest value"),
        NormalizeAnchor::ColumnSum => String::from("Sum of column"),
        NormalizeAnchor::FirstRow => String::from("First row"),
        NormalizeAnchor::LastRow => String::from("Last row"),
        NormalizeAnchor::FixedValue(v) => format_localized_draft_f64(*v, locale_preset),
        NormalizeAnchor::ControlColumnMean { column } => {
            let col_lbl = ds
                .and_then(|s| s.archetype.column_title(*column))
                .filter(|t| !t.trim().is_empty())
                .map_or_else(|| format!("Column {}", column + 1), str::to_owned);
            format!("Mean of {col_lbl}")
        }
        NormalizeAnchor::Hooked(src) => match src {
            curvebook_doc::HookSource::InfoConstant { info_sheet_id, constant_name } => {
                let sheet = info_sheet_id.as_ref().and_then(|id| doc.info_sheet(id).map(|s| s.title.as_str())).unwrap_or("Info Sheet");
                format!("Linked constant ({sheet}: {constant_name})")
            }
            curvebook_doc::HookSource::ResultScalar { result_sheet_id, parameter_key, .. } => {
                let sheet = doc.result_sheet(result_sheet_id).map_or("Result", |s| s.title());
                format!("Linked result ({sheet}: {parameter_key})")
            }
            curvebook_doc::HookSource::ColumnTitleValue { data_sheet_id, data_set_index } => {
                let target_ds = doc.data_sheet(data_sheet_id);
                let sheet = target_ds.map_or("Data Table", |s| s.title.as_str());
                let col = target_ds
                    .and_then(|s| s.archetype.column_title(*data_set_index))
                    .filter(|t| !t.trim().is_empty())
                    .map_or_else(|| format!("Column {}", data_set_index + 1), str::to_owned);
                format!("Linked title ({sheet}: {col})")
            }
            curvebook_doc::HookSource::FileConstant(kind) => format!("Linked file constant ({})", kind.token_key()),
        },
    }
}

fn control_col_options(ds: Option<&DataSheet>, wid_prefix: &str) -> Vec<(String, String, usize)> {
    let col_count = ds.map_or(0, |s| s.archetype.column_count());
    (0..col_count)
        .map(|c| {
            let title = ds.map_or_else(|| format!("Column {}", c + 1), |s| s.title_at(c));
            (format!("{wid_prefix}.opt.{c}"), title, c)
        })
        .collect()
}

pub(super) fn render_normalize_body(form: &mut FormCtx<'_>, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    let mut changed = false;

    form.section_title(&format!("Normalize Series ({})", ds.map_or("Sheet", |s| s.title.as_str())));
    let existing_anchors = if from_edit
        && let Some(AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. })) =
            app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
    {
        (Some(zero_anchor.clone()), Some(hundred_anchor.clone()))
    } else {
        (None, None)
    };
    let col_count = ds.map_or(0, |s| s.archetype.column_count());
    let control_col_enablement = if col_count > 0 {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Table has no data columns to use as a control column.")
    };

    form.ui.label("0% Anchor:");
    let zero_items = [
        RadioItem::new("edit.transform.norm_zero.0", "Smallest value", 0usize),
        RadioItem::new("edit.transform.norm_zero.1", "First row", 1),
        RadioItem::new("edit.transform.norm_zero.2", "Fixed 0.0", 2),
        RadioItem::new("edit.transform.norm_zero.3", "Custom value", ZERO_CUSTOM_IDX),
        RadioItem::new("edit.transform.norm_zero.4", "Mean of control column", ZERO_CONTROL_COL_IDX).with_enablement(control_col_enablement.clone()),
    ];
    if let Some(idx) = form.radio_grid(zero_items, |&i| state.normalize.zero_idx == Some(i)) {
        state.normalize.zero_idx = Some(idx);
        if idx == ZERO_CONTROL_COL_IDX && col_count > 0 && state.normalize.zero_control_col >= col_count {
            state.normalize.zero_control_col = 0;
        }
        changed = true;
    }
    if state.normalize.zero_idx == Some(ZERO_CUSTOM_IDX) {
        form.horizontal(|row| {
            row.ui.label("0% value:");
            if modal_text_field(
                row,
                "edit.transform.norm_zero.custom_value",
                "0% anchor value",
                &mut state.normalize.zero_custom_draft,
                Some("0.0"),
                110.0,
            )
            .changed()
            {
                changed = true;
            }
        });
    } else if state.normalize.zero_idx == Some(ZERO_CONTROL_COL_IDX) && col_count > 0 {
        let cur_col = state.normalize.zero_control_col.min(col_count - 1);
        let opts = control_col_options(ds, "edit.transform.norm_zero.control_col");
        let display = ds.map_or_else(|| format!("Column {}", cur_col + 1), |s| s.title_at(cur_col));
        form.horizontal(|row| {
            row.ui.label("0% control column:");
            if let Some(picked) =
                render_modal_dropdown(row, "edit.transform.norm_zero.control_col", "0% control column", &display, 200.0, &opts, Some(cur_col))
            {
                state.normalize.zero_control_col = picked;
                changed = true;
            }
        });
    } else if state.normalize.zero_idx.is_none()
        && let Some(anchor) = &existing_anchors.0
    {
        let custom_lbl = format!("(Custom: {})", format_normalize_anchor(anchor, app.document(), ds, &app.locale_preset));
        form.ui.label(RichText::new(custom_lbl).color(tokens.text_muted).size(tokens.metrics.font_ui_small_pt));
    }

    form.ui.add_space(tokens.metrics.space_xs);
    form.ui.label("100% Anchor:");
    let hundred_items = [
        RadioItem::new("edit.transform.norm_hundred.0", "Largest value", 0usize),
        RadioItem::new("edit.transform.norm_hundred.1", "Sum of column", 1),
        RadioItem::new("edit.transform.norm_hundred.2", "Last row", 2),
        RadioItem::new("edit.transform.norm_hundred.3", "Custom value", HUNDRED_CUSTOM_IDX),
        RadioItem::new("edit.transform.norm_hundred.4", "Mean of control column", HUNDRED_CONTROL_COL_IDX).with_enablement(control_col_enablement),
    ];
    if let Some(idx) = form.radio_grid(hundred_items, |&i| state.normalize.hundred_idx == Some(i)) {
        state.normalize.hundred_idx = Some(idx);
        if idx == HUNDRED_CONTROL_COL_IDX && col_count > 0 && state.normalize.hundred_control_col >= col_count {
            state.normalize.hundred_control_col = if col_count > 1 { 1 } else { 0 };
        }
        changed = true;
    }
    if state.normalize.hundred_idx == Some(HUNDRED_CUSTOM_IDX) {
        form.horizontal(|row| {
            row.ui.label("100% value:");
            if modal_text_field(
                row,
                "edit.transform.norm_hundred.custom_value",
                "100% anchor value",
                &mut state.normalize.hundred_custom_draft,
                Some("100.0"),
                110.0,
            )
            .changed()
            {
                changed = true;
            }
        });
    } else if state.normalize.hundred_idx == Some(HUNDRED_CONTROL_COL_IDX) && col_count > 0 {
        let cur_col = state.normalize.hundred_control_col.min(col_count - 1);
        let opts = control_col_options(ds, "edit.transform.norm_hundred.control_col");
        let display = ds.map_or_else(|| format!("Column {}", cur_col + 1), |s| s.title_at(cur_col));
        form.horizontal(|row| {
            row.ui.label("100% control column:");
            if let Some(picked) =
                render_modal_dropdown(row, "edit.transform.norm_hundred.control_col", "100% control column", &display, 200.0, &opts, Some(cur_col))
            {
                state.normalize.hundred_control_col = picked;
                changed = true;
            }
        });
    } else if state.normalize.hundred_idx.is_none()
        && let Some(anchor) = &existing_anchors.1
    {
        let custom_lbl = format!("(Custom: {})", format_normalize_anchor(anchor, app.document(), ds, &app.locale_preset));
        form.ui.label(RichText::new(custom_lbl).color(tokens.text_muted).size(tokens.metrics.font_ui_small_pt));
    }

    form.ui.add_space(tokens.metrics.space_xs);
    let pct_resp = modal_checkbox(
        form,
        "edit.transform.norm_percent",
        "Scale output to 0-100% (unchecked = 0-1 fraction)",
        &mut state.normalize.percent,
        &ControlEnablement::enabled(),
    );
    changed |= pct_resp.changed();
    let ds_resp = modal_checkbox(
        form,
        "edit.transform.norm_per_dataset",
        "Normalize each data set independently",
        &mut state.normalize.per_dataset,
        &ControlEnablement::enabled(),
    );
    changed |= ds_resp.changed();

    let graph_already_exists = from_edit
        && !app.canvas_dialogs.edit_params.pending_create
        && matches!(
            &app.canvas_dialogs.active_dialog,
            crate::dialogs_canvas::ActiveDialog::EditAnalysisParameters { result_sheet_id }
                if app.document().graph_sheets.iter().any(|g| g.spec.primary_source_sheet_id == *result_sheet_id)
        );
    if graph_already_exists {
        state.create_new_graph = false;
    }
    let create_graph_enablement = if graph_already_exists {
        ControlEnablement::disabled("A graph of these normalized results already exists")
    } else {
        ControlEnablement::enabled()
    };
    let _ = modal_checkbox(
        form,
        "edit.transform.normalize.create_graph",
        "Create new graph of normalized results",
        &mut state.create_new_graph,
        &create_graph_enablement,
    );

    match validate_and_build_normalize_spec(ds, state, (existing_anchors.0.as_ref(), existing_anchors.1.as_ref()), &app.locale_preset) {
        Ok(tr_spec) => {
            state.validation_error = None;
            if from_edit && changed {
                push_normalize_edit_draft(app, tr_spec, intents);
            }
        }
        Err(err) => {
            state.validation_error = Some(err);
        }
    }
}
