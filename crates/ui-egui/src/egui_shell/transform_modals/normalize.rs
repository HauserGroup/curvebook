//! Normalize Series modal body and draft sync helpers.

use crate::modal_predicates::ControlEnablement;
use curvebook_doc::{AnalysisKind, NormalizeAnchor, TransformAnalysisSpec};
use egui::RichText;

use crate::UiApp;

use super::super::form_ctx::FormCtx;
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
        } else if let Some(idx) = state.normalize.zero_idx
            && matches!(zero_anchor, NormalizeAnchor::ColumnMin | NormalizeAnchor::FirstRow | NormalizeAnchor::FixedValue(0.0))
        {
            *zero_anchor = normalize_zero_anchor_from_idx(idx);
        }
        if let Some(h) = hundred_override {
            *hundred_anchor = h;
        } else if let Some(idx) = state.normalize.hundred_idx
            && matches!(hundred_anchor, NormalizeAnchor::ColumnMax | NormalizeAnchor::ColumnSum | NormalizeAnchor::LastRow)
        {
            *hundred_anchor = normalize_hundred_anchor_from_idx(idx);
        }
        *output_percent = state.normalize.percent;
        *per_data_set = state.normalize.per_dataset;
        intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec) });
    }
}

fn format_normalize_anchor(
    anchor: &NormalizeAnchor,
    doc: &curvebook_doc::ProjectDocument,
    ds: Option<&curvebook_doc::DataSheet>,
    locale_preset: &crate::i18n::LocalePreset,
) -> String {
    match anchor {
        NormalizeAnchor::ColumnMin => String::from("Smallest value"),
        NormalizeAnchor::ColumnMax => String::from("Largest value"),
        NormalizeAnchor::ColumnSum => String::from("Sum of column"),
        NormalizeAnchor::FirstRow => String::from("First row"),
        NormalizeAnchor::LastRow => String::from("Last row"),
        NormalizeAnchor::FixedValue(v) => crate::grid_view::format_localized_draft_f64(*v, locale_preset),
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
        },
    }
}

pub(super) fn render_normalize_body(form: &mut FormCtx<'_>, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    form.ui.label(RichText::new(format!("Normalize Series ({})", ds.map_or("Sheet", |s| s.title.as_str()))).strong().color(tokens.text_primary));
    let custom_anchors = if from_edit
        && let Some(AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. })) =
            app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
    {
        (Some(zero_anchor.clone()), Some(hundred_anchor.clone()))
    } else {
        (None, None)
    };
    form.horizontal_wrapped(|row| {
        row.ui.label("0% Anchor:");
        for (idx, lbl) in [(0usize, "Smallest value"), (1, "First row"), (2, "Fixed 0.0")] {
            if modal_pill_with_val(row, &format!("edit.transform.norm_zero.{idx}"), "radio", lbl, (state.normalize.zero_idx == Some(idx), false)) {
                state.normalize.zero_idx = Some(idx);
                if from_edit {
                    push_normalize_edit_draft(app, state, Some(normalize_zero_anchor_from_idx(idx)), None, intents);
                }
            }
        }
        if state.normalize.zero_idx.is_none()
            && let Some(anchor) = &custom_anchors.0
        {
            let custom_lbl = format!("(Custom: {})", format_normalize_anchor(anchor, app.document(), ds, &app.locale_preset));
            row.ui.label(RichText::new(custom_lbl).color(tokens.text_muted).size(tokens.metrics.font_ui_small_pt));
        }
    });
    form.horizontal_wrapped(|row| {
        row.ui.label("100% Anchor:");
        for (idx, lbl) in [(0usize, "Largest value"), (1, "Sum of column"), (2, "Last row")] {
            if modal_pill_with_val(
                row,
                &format!("edit.transform.norm_hundred.{idx}"),
                "radio",
                lbl,
                (state.normalize.hundred_idx == Some(idx), false),
            ) {
                state.normalize.hundred_idx = Some(idx);
                if from_edit {
                    push_normalize_edit_draft(app, state, None, Some(normalize_hundred_anchor_from_idx(idx)), intents);
                }
            }
        }
        if state.normalize.hundred_idx.is_none()
            && let Some(anchor) = &custom_anchors.1
        {
            let custom_lbl = format!("(Custom: {})", format_normalize_anchor(anchor, app.document(), ds, &app.locale_preset));
            row.ui.label(RichText::new(custom_lbl).color(tokens.text_muted).size(tokens.metrics.font_ui_small_pt));
        }
    });
    form.horizontal_wrapped(|row| {
        let pct_resp = modal_checkbox(
            row,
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
            "edit.transform.norm_per_dataset",
            "Normalize each data set independently",
            &mut state.normalize.per_dataset,
            &ControlEnablement::enabled(),
        );
        if ds_resp.changed() && from_edit {
            push_normalize_edit_draft(app, state, None, None, intents);
        }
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
            row,
            "edit.transform.normalize.create_graph",
            "Create new graph of normalized results",
            &mut state.create_new_graph,
            &create_graph_enablement,
        );
    });
}
