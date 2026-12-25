#![forbid(unsafe_code)]

//! Default filename suggestions for native Save As and single/multi-sheet export dialogs
//! (`CB-1875`, `CB-1973`).

use std::path::Path;

use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_ui_egui::os_integration::sanitize_filename_stem;
use serde_json::Value;

use super::file_ops::{NativeExportSpec, has_unpacked_dir_suffix};

fn is_generic_project_title(title: &str) -> bool {
    let trimmed = title.trim();
    trimmed.is_empty() || trimmed.eq_ignore_ascii_case("Untitled Project") || trimmed.eq_ignore_ascii_case("Untitled")
}

fn sheet_title_for_id<'a>(doc: &'a ProjectDocument, sheet_id: &SheetId) -> Option<&'a str> {
    if let Some(ds) = doc.data_sheet(sheet_id) {
        return Some(ds.title.as_str());
    }
    if let Some(gs) = doc.graph_sheet(sheet_id) {
        return Some(gs.title.as_str());
    }
    if let Some(ls) = doc.layout_sheet(sheet_id) {
        return Some(ls.title.as_str());
    }
    if let Some(rs) = doc.result_sheet(sheet_id) {
        return Some(rs.title());
    }
    if let Some(is) = doc.info_sheet(sheet_id) {
        return Some(is.title.as_str());
    }
    None
}

/// Suggest a default Save As filename from the active file path (if saved) or project title,
/// falling back to `"untitled.curvebook"` (`CB-1973`).
pub(super) fn suggest_save_as_file_name(existing_path: Option<&Path>, doc_title: &str) -> String {
    if let Some(path) = existing_path
        && let Some(raw_name) = path.file_name().and_then(|n| n.to_str()).map(str::trim).filter(|s| !s.is_empty())
    {
        if has_unpacked_dir_suffix(path) {
            let trimmed_stem = raw_name.get(..raw_name.len().saturating_sub(".curvebook.d".len())).unwrap_or(raw_name);
            let stem = sanitize_filename_stem(trimmed_stem, '_', 80, "untitled");
            return format!("{stem}.curvebook");
        }
        if raw_name.to_ascii_lowercase().ends_with(".curvebook") {
            return raw_name.to_owned();
        }
        let stem_raw = path.file_stem().and_then(|s| s.to_str()).unwrap_or(raw_name);
        let stem = sanitize_filename_stem(stem_raw, '_', 80, "untitled");
        return format!("{stem}.curvebook");
    }
    if !is_generic_project_title(doc_title) {
        let stem = sanitize_filename_stem(doc_title, '_', 80, "");
        if !stem.is_empty() {
            return format!("{stem}.curvebook");
        }
    }
    String::from("untitled.curvebook")
}

/// Suggest a default export filename derived from the target sheet's title (or project title for
/// multi-sheet / project-wide exports) with the format's extension (`CB-1875`).
pub(super) fn suggest_export_file_name(doc: &ProjectDocument, spec: &NativeExportSpec, target_sheet_id: Option<&SheetId>, params: &Value) -> String {
    let ext = if spec.command == "result.generateReport" {
        match params.get("format").and_then(Value::as_str).map(str::trim) {
            Some("latex" | "tex") => "tex",
            Some("plain" | "text" | "txt") => "txt",
            _ => "md",
        }
    } else {
        spec.extensions.first().copied().unwrap_or("bin")
    };

    let is_multi_pdf = matches!(spec.command, "export.pdf" | "graph.exportPdf")
        && params.get("sheet_ids").and_then(Value::as_array).is_some_and(|arr| arr.len() > 1);

    let title_candidate =
        if !is_multi_pdf { target_sheet_id.and_then(|sid| sheet_title_for_id(doc, sid)).filter(|t| !t.trim().is_empty()) } else { None };

    if let Some(title) = title_candidate {
        let stem = sanitize_filename_stem(title, '_', 80, "");
        if !stem.is_empty() {
            return format!("{stem}.{ext}");
        }
    }

    if !is_generic_project_title(&doc.title) {
        let stem = sanitize_filename_stem(&doc.title, '_', 80, "");
        if !stem.is_empty() {
            return format!("{stem}.{ext}");
        }
    }

    if spec.command == "result.generateReport" { format!("methods-report.{ext}") } else { spec.default_name.to_owned() }
}
