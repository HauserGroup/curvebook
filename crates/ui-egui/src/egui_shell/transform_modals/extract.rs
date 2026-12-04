//! Extract & Rearrange modal body and column-binding resolver.

use curvebook_doc::{AnalysisKind, DataSheet, TableArchetype, TableKind, TransformAnalysisSpec};
use egui::{RichText, Ui};

use super::super::widgets;
use super::helpers::{
    TargetArchetypePickerCtx, TitleAtExt, TransformModalCtx, modal_pill_with_val, modal_text_field, render_target_archetype_selector,
};
use super::state::TransformModalsEguiState;

pub(super) fn render_extract_and_rearrange_body(ui: &mut Ui, cx: &mut TransformModalCtx<'_>) {
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;
    let mut draft_spec = cx.app.canvas_dialogs.edit_params.draft.clone();
    let target_kind = state.extract_target_kind.unwrap_or_else(|| match draft_spec.as_ref().map(|d| &d.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { target_archetype, .. })) => *target_archetype,
        _ => TableKind::Xy,
    });

    ui.horizontal(|tabs| {
        for (idx, wid, lbl) in [(0usize, "edit.tab.target_format", "1. Target Table Format"), (1, "edit.tab.data_arrangement", "2. Data Arrangement")]
        {
            if modal_pill_with_val(tabs, tokens, meta, wid, "tab", lbl, (state.active_tab == idx, true)) {
                state.active_tab = idx;
            }
        }
    });
    widgets::divider(ui);

    if state.active_tab == 0 {
        render_target_archetype_selector(
            ui,
            TargetArchetypePickerCtx { tokens, meta, state, from_edit, draft_spec: &mut draft_spec, intents },
            target_kind,
        );
    } else {
        ui.label(RichText::new("Map source columns into target table roles (comma-separated titles supported)").color(tokens.text_muted));
        ui.add_space(4.0);
        let sheet_cols: Vec<String> = ds.map(|s| (0..s.archetype.column_count()).map(|c| s.title_at(c)).collect()).unwrap_or_default();
        if !sheet_cols.is_empty() {
            ui.label(
                RichText::new(format!("Available columns: {}", sheet_cols.join(", "))).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted),
            );
            ui.add_space(2.0);
            ui.horizontal_wrapped(|row| {
                row.label("Predictor / X:");
                let _ = modal_text_field(
                    row,
                    meta,
                    "edit.transform.extract.binding_x",
                    "Predictor / X",
                    &mut state.extract_binding_x,
                    Some(sheet_cols[0].as_str()),
                    100.0,
                );
                row.label("Response / Y:");
                let _ = modal_text_field(
                    row,
                    meta,
                    "edit.transform.extract.binding_y",
                    "Response / Y",
                    &mut state.extract_binding_y,
                    Some(sheet_cols.get(1).map_or("Y", String::as_str)),
                    100.0,
                );
                if matches!(target_kind, TableKind::Grouped | TableKind::Nested | TableKind::Survival) {
                    row.label("Group / Factor:");
                    let _ = modal_text_field(
                        row,
                        meta,
                        "edit.transform.extract.binding_grp",
                        "Group / Factor",
                        &mut state.extract_binding_grp,
                        Some("Group"),
                        90.0,
                    );
                }
            });
        }
    }

    state.validation_error = ds.and_then(|sheet| resolve_extract_column_bindings(sheet, state, target_kind).err());
}

pub(super) fn resolve_extract_column_bindings(
    ds: &DataSheet,
    state: &TransformModalsEguiState,
    target_kind: TableKind,
) -> Result<Option<Vec<usize>>, String> {
    let mut raw_fields = vec![state.extract_binding_x.trim(), state.extract_binding_y.trim()];
    if matches!(target_kind, TableKind::Grouped | TableKind::Nested | TableKind::Survival) {
        raw_fields.push(state.extract_binding_grp.trim());
    }
    let non_empty: Vec<&str> = raw_fields.into_iter().filter(|s| !s.is_empty()).collect();
    if non_empty.is_empty() {
        return Ok(None);
    }

    let col_count = ds.archetype.column_count();
    let titles: Vec<String> = (0..col_count).map(|c| ds.title_at(c)).collect();
    let axis_title = match &ds.archetype {
        TableArchetype::Xy(t) => Some(if t.x_title.trim().is_empty() { String::from("X") } else { t.x_title.clone() }),
        TableArchetype::Survival(t) => Some(if t.time_title.trim().is_empty() { String::from("Time") } else { t.time_title.clone() }),
        _ => None,
    };

    let mut cols = Vec::new();
    for field in non_empty {
        if let Some(idx) = match_single_column_title(&titles, field) {
            if !cols.contains(&idx) {
                cols.push(idx);
            }
            continue;
        }
        if axis_title.as_deref().is_some_and(|at| at.trim().eq_ignore_ascii_case(field)) {
            continue;
        }
        for tok in field.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(idx) = match_single_column_title(&titles, tok) {
                if !cols.contains(&idx) {
                    cols.push(idx);
                }
            } else if axis_title.as_deref().is_some_and(|at| at.trim().eq_ignore_ascii_case(tok)) {
                continue;
            } else {
                return Err(format!("Unknown column binding `{tok}` on sheet `{}`.", ds.title));
            }
        }
    }
    Ok(if cols.is_empty() { None } else { Some(cols) })
}

fn match_single_column_title(titles: &[String], needle: &str) -> Option<usize> {
    titles.iter().position(|t| t.trim() == needle).or_else(|| titles.iter().position(|t| t.trim().eq_ignore_ascii_case(needle)))
}
