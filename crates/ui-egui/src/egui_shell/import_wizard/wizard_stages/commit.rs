//! Atomic commit pipeline and text/preamble preparation for the five-stage import wizard.

use curvebook_doc::{Cell, ConstantValue};
use curvebook_format::extract_preamble_info;
use serde_json::{Value, json};

use crate::egui_shell::UiIntent;
use crate::grid_view::ImportOriginKind;
use crate::import_state::encoding_display_label;

use super::super::{ImportModalCtx, PendingImportWizardCommit, WizardBlockReshape};
use super::preview::{prepare_wizard_import_data, serialize_grid_for_import};
use super::steps::sync_wizard_filter_from_drafts;

pub(in crate::egui_shell::import_wizard) fn commit_wizard_import(cx: &mut ImportModalCtx<'_, '_>) {
    sync_wizard_filter_from_drafts(cx.wiz.to_mut(), &cx.state.wizard);
    if cx.wiz.origin_kind == ImportOriginKind::XlsxWorkbook {
        let commit_wiz = cx.wiz.as_ref().clone();
        cx.state.wizard.pending_commit = None;
        cx.intents.push(UiIntent::UpdateImportWizard(Box::new(commit_wiz)));
        cx.intents.push(UiIntent::DialogButtonAction { action: String::from("__import_wizard_commit") });
        cx.wiz_dirty = false;
        return;
    }

    let is_live_link = cx.wiz.is_live_link && cx.wiz.origin_kind != ImportOriginKind::Clipboard;
    let is_split_csv = matches!(cx.wiz.origin_kind, ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile)
        && !is_live_link
        && cx.wiz.split_by_column.is_some();

    let doc = cx.app.document();
    let prepared = if is_split_csv {
        // CB-398: Run full Stage 3/4/5 transforms and preamble metadata extraction while keeping
        // all split groups intact so `table.importCsv` splits the transformed grid into sheets.
        let mut prep_wiz = cx.wiz.as_ref().clone();
        prep_wiz.split_by_column = None;
        prepare_wizard_import_data(cx.app, &prep_wiz, &cx.state.wizard, false)
    } else {
        prepare_wizard_import_data(cx.app, &cx.wiz, &cx.state.wizard, false)
    };
    if let Some(err) = prepared.parse_error {
        cx.state.wizard.parse_error = Some(err);
        return;
    }
    cx.state.wizard.parse_error = None;
    if let Some(err) = prepared.unstack_error {
        cx.state.wizard.unstack_error = Some(err);
        return;
    }
    cx.state.wizard.unstack_error = None;
    let row_count = prepared.grid.len();
    let col_count = prepared.grid.iter().map(Vec::len).max().unwrap_or(0);

    let is_empty_file_import = doc.data_sheets.is_empty()
        && cx.wiz.origin_kind == ImportOriginKind::ExternalDelimitedFile
        && !cx.wiz.is_live_link
        && cx.wiz.raw_text.trim().is_empty()
        && !cx.wiz.file_path.trim().is_empty();

    let mut commit_wiz = cx.wiz.as_ref().clone();
    if !is_live_link && !is_empty_file_import {
        let split_col_after_window = if is_split_csv {
            commit_wiz.split_by_column.map(|scol| match commit_wiz.filter.col_window {
                Some((c0, _)) if commit_wiz.filter.unstack_group_column.is_none() => scol.saturating_sub(c0),
                _ => scol,
            })
        } else {
            None
        };
        commit_wiz.raw_text = serialize_grid_for_import(
            &prepared.grid,
            commit_wiz.delimiter,
            commit_wiz.decimal_separator,
            commit_wiz.filter.parse_asterisk_exclusions,
        );
        // Clear transforms already baked into `raw_clipboard_text` so `table.paste` / `table.importCsv`
        // does not double-apply them.
        commit_wiz.filter.row_window = None;
        commit_wiz.filter.col_window = None;
        commit_wiz.filter.decimate_every_k = None;
        commit_wiz.filter.unstack_group_column = None;
        commit_wiz.filter.row_match = None;
        commit_wiz.split_by_column = split_col_after_window;
        commit_wiz.placement.transpose = false;
        commit_wiz.placement.skip_contiguous_blanks = false;
        commit_wiz.extract_preamble_info = false;
    }

    let extracted_kv_json: Vec<(String, String)> =
        prepared.extracted_kv.into_iter().filter_map(|(k, v)| serde_json::to_string(&v).ok().map(|s| (k, s))).collect();
    let mut note_parts = Vec::new();
    if !prepared.extracted_notes.trim().is_empty() {
        note_parts.push(prepared.extracted_notes.trim().to_owned());
    }
    if !is_live_link && cx.wiz.record_in_info_sheet && !cx.wiz.provenance_note.trim().is_empty() {
        note_parts.push(cx.wiz.provenance_note.trim().to_owned());
    }
    if cx.state.wizard.add_floating_note {
        let origin_label = match cx.wiz.origin_kind {
            ImportOriginKind::Clipboard => "Clipboard",
            ImportOriginKind::ExternalDelimitedFile => "External delimited file",
            ImportOriginKind::XlsxWorkbook => "Excel workbook",
            ImportOriginKind::InternalDataSheet => "Data table",
            ImportOriginKind::InternalResultSheet => "Result sheet",
            ImportOriginKind::Reshape => "Reshape / Plate map",
        };
        let reshape_label = match cx.state.wizard.block_reshape {
            WizardBlockReshape::None => "None",
            WizardBlockReshape::Plate96 => "96-well plate",
            WizardBlockReshape::Plate384 => "384-well plate",
            WizardBlockReshape::RowWrapBlock => "Row-wrapped block",
        };
        let mut summary = format!(
            "[Import Summary] {row_count} rows x {col_count} cols · Origin: {origin_label} · Encoding: {} · Reshape: {reshape_label}",
            encoding_display_label(&cx.wiz.encoding),
        );
        if !cx.wiz.provenance_note.trim().is_empty() && note_parts.is_empty() {
            summary.push_str(&format!(" · Note: {}", cx.wiz.provenance_note.trim()));
        }
        note_parts.push(summary);
    }
    let info_note_text = (!note_parts.is_empty()).then(|| note_parts.join("\n"));

    cx.state.wizard.pending_commit = Some(PendingImportWizardCommit { extracted_kv_json, info_note_text });
    cx.intents.push(UiIntent::UpdateImportWizard(Box::new(commit_wiz)));
    cx.intents.push(UiIntent::DialogButtonAction { action: String::from("__import_wizard_commit") });
    cx.wiz_dirty = false;
}

pub(super) fn parse_opt_window(start_s: &str, end_s: &str) -> Option<(usize, usize)> {
    let a = start_s.trim().parse::<usize>().ok();
    let b = end_s.trim().parse::<usize>().ok();
    match (a, b) {
        (Some(s), Some(e)) => (s <= e).then_some((s, e)),
        (Some(s), None) => Some((s, usize::MAX / 2)),
        (None, Some(e)) => Some((0, e)),
        (None, None) => None,
    }
}

#[derive(Clone, Default)]
pub(super) struct PreparedWizardImport {
    pub(super) grid: Vec<Vec<Cell>>,
    pub(super) extracted_kv: Vec<(String, Value)>,
    pub(super) extracted_notes: String,
    pub(super) split_blocks: Vec<String>,
    pub(super) unstack_warning: Option<String>,
    pub(super) unstack_error: Option<String>,
    pub(super) parse_error: Option<String>,
}

fn constant_value_to_json(val: &ConstantValue) -> Value {
    match val {
        ConstantValue::Empty => Value::Null,
        ConstantValue::Number(v) if v.is_finite() => json!(v),
        ConstantValue::Number(_) => Value::Null,
        ConstantValue::Text(s) | ConstantValue::Date(s) => Value::String(s.clone()),
    }
}

pub(super) fn extract_delimited_preamble(
    records: &mut Vec<Vec<String>>,
    row_window_start: usize,
    extract_enabled: bool,
    decimal_sep: char,
) -> (Vec<(String, Value)>, String) {
    if !extract_enabled || records.is_empty() {
        return (Vec::new(), String::new());
    }
    let preamble = if row_window_start > 0 {
        let n = row_window_start.min(records.len());
        extract_preamble_info(records.get(..n).unwrap_or(&[]), decimal_sep)
    } else {
        let mut peeled = 0usize;
        for row in records.iter() {
            let all_empty = row.iter().all(|c| c.trim().is_empty());
            if all_empty || !extract_preamble_info(std::slice::from_ref(row), decimal_sep).constants.is_empty() {
                peeled += 1;
            } else {
                break;
            }
        }
        let info = extract_preamble_info(records.get(..peeled).unwrap_or(&[]), decimal_sep);
        if peeled > 0 {
            records.drain(..peeled);
        }
        info
    };
    let kvs = preamble.constants.into_iter().map(|(k, v)| (k, constant_value_to_json(&v))).collect();
    (kvs, preamble.notes_markdown)
}
