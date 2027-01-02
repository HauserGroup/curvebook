//! Tabular CSV and JSON document/sheet export.

use curvebook_chart::ChartWarning;
use curvebook_doc::{DataSheet, ErrorCode, ProjectDocument, ResultSheet};
use curvebook_format::{
    CsvOptions, count_excluded_cells, export_datasheet_to_csv, export_result_sheet_json, result_sheet_export_warning,
    try_export_result_sheet_tidy_csv_with_warnings, try_export_result_tab_csv_with_warnings,
};
use serde::Serialize;
use serde_json::json;

use crate::EngineError;

use super::{ExportTarget, ExportedArtifact, pending_result_sheet_warning};

enum TabularTarget<'a> {
    Data(&'a DataSheet),
    Result(&'a ResultSheet),
}

fn resolve_tabular_target<'a>(
    doc: &'a ProjectDocument,
    target: &ExportTarget,
    requires_result: bool,
    tab_desc: Option<&str>,
) -> Result<TabularTarget<'a>, EngineError> {
    let explicit_id = match target {
        ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id)) => Some(id),
        ExportTarget::AutoOrExplicit(None) => None,
    };
    if let Some(id) = explicit_id {
        if let Some(rs) = doc.result_sheet(id) {
            return Ok(TabularTarget::Result(rs));
        }
        if let Some(ds) = doc.data_sheet(id) {
            if requires_result {
                let label = tab_desc.unwrap_or("tab");
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    format!("{label} requires a ResultSheet, but `{}` is a DataSheet", id.as_str()),
                ));
            }
            return Ok(TabularTarget::Data(ds));
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("data or result sheet `{}` not found", id.as_str()))
            .with_details(json!({ "sheet_id": id.as_str() })));
    }

    if requires_result {
        if let Some(active) = &doc.active_sheet_id
            && let Some(rs) = doc.result_sheet(active)
        {
            return Ok(TabularTarget::Result(rs));
        }
        if let Some(rs) = doc.result_sheets.first() {
            return Ok(TabularTarget::Result(rs));
        }
        if tab_desc == Some("`tidy: true`") && !doc.data_sheets.is_empty() {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                "`tidy: true` requires a ResultSheet, but this project contains only DataSheets",
            )
            .with_details(json!({ "pointer": "/tidy" })));
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, "no ResultSheet available for tab CSV export"));
    }

    if let Some(active) = &doc.active_sheet_id {
        if let Some(rs) = doc.result_sheet(active) {
            return Ok(TabularTarget::Result(rs));
        }
        if let Some(ds) = doc.data_sheet(active) {
            return Ok(TabularTarget::Data(ds));
        }
    }
    if let Some(ds) = doc.data_sheets.first() {
        return Ok(TabularTarget::Data(ds));
    }
    if let Some(rs) = doc.result_sheets.first() {
        return Ok(TabularTarget::Result(rs));
    }
    Err(EngineError::with_code(ErrorCode::NotFound, "no tabular data or result sheet available to export"))
}

pub(super) fn export_csv_artifact(
    doc: &ProjectDocument,
    target: &ExportTarget,
    options: &CsvOptions,
    tab_id: Option<&str>,
    tab_index: Option<usize>,
    tidy: bool,
) -> Result<ExportedArtifact, EngineError> {
    if tidy && (tab_id.is_some() || tab_index.is_some()) {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "export `tidy: true` cannot be combined with `tab_id` or `tab_index`; omit `tidy` or pass `tidy: false` to export a specific tab",
        ));
    }
    if tab_id.is_some() && tab_index.is_some() {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "export cannot combine both `tab_id` and `tab_index`; supply at most one tab selector",
        ));
    }
    let tab_desc = tab_id
        .map(|id| format!("tab `{id}`"))
        .or_else(|| tab_index.map(|idx| format!("tab index {idx}")))
        .or_else(|| tidy.then(|| String::from("`tidy: true`")));
    let (target_id, csv_text, warnings) = match resolve_tabular_target(doc, target, tab_desc.is_some(), tab_desc.as_deref())? {
        TabularTarget::Data(ds) => {
            let excluded_count = count_excluded_cells(ds);
            let mut warns = Vec::new();
            if excluded_count > 0 && options.excluded_mode.omits_exclusion_flags() {
                warns.push(ChartWarning::new(
                    "excluded_flags_dropped",
                    format!(
                        "{excluded_count} excluded cell(s) exported with excluded_mode `{}`; exclusion flags are not embedded in the output",
                        options.excluded_mode.as_str()
                    ),
                ));
            }
            (ds.id.as_str().to_owned(), export_datasheet_to_csv(ds, options)?, warns)
        }
        TabularTarget::Result(rs) => {
            if options.excluded_mode != curvebook_format::ExcludedExportMode::Marked {
                return Err(EngineError::with_code(ErrorCode::BadInput, "`excluded_mode` applies only to data sheets, not result sheets")
                    .with_details(serde_json::json!({ "pointer": "/excluded_mode", "sheet_id": rs.id.as_str() })));
            }
            let mut omitted_tabs_warning = None;
            let (text, raw_warnings) = if tidy {
                try_export_result_sheet_tidy_csv_with_warnings(rs, options)?
            } else if let Some(tid) = tab_id {
                let tab = rs.tabs.iter().find(|t| t.id == tid).ok_or_else(|| {
                    EngineError::with_code(ErrorCode::NotFound, format!("tab `{tid}` not found on result sheet `{}`", rs.id.as_str()))
                })?;
                try_export_result_tab_csv_with_warnings(rs, tab, options)?
            } else if let Some(idx) = tab_index {
                let tab = rs.tabs.get(idx).ok_or_else(|| {
                    EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{}` has no tab at index {idx}", rs.id.as_str()))
                })?;
                try_export_result_tab_csv_with_warnings(rs, tab, options)?
            } else if let Some(first_tab) = rs.tabs.first() {
                if rs.tabs.len() > 1 {
                    let omitted: Vec<&str> = rs.tabs.iter().skip(1).map(|t| t.title.as_str()).collect();
                    omitted_tabs_warning = Some(curvebook_chart::ChartWarning::new(
                        "result_tabs_omitted",
                        format!(
                            "single-tab export of result sheet `{}` exported only `{}` and omitted {} additional tab(s): {}; use tidy export or specify `tab_id`/`tab_index`",
                            rs.id.as_str(),
                            first_tab.title,
                            omitted.len(),
                            omitted.join(", ")
                        ),
                    ));
                }
                try_export_result_tab_csv_with_warnings(rs, first_tab, options)?
            } else {
                try_export_result_sheet_tidy_csv_with_warnings(rs, options)?
            };
            let mut warnings: Vec<_> = raw_warnings.into_iter().map(|msg| super::imported_result_warning(rs, msg)).collect();
            if let Some(w) = omitted_tabs_warning {
                warnings.push(w);
            }
            if let Some(w) = pending_result_sheet_warning(rs) {
                warnings.push(w);
            }
            (rs.id.as_str().to_owned(), text, warnings)
        }
    };
    Ok(ExportedArtifact { target_id, bytes: csv_text.into_bytes(), page_count: 1, width_pt: None, height_pt: None, warnings, raster: None })
}

fn serialize_json_bytes(value: &impl Serialize, pretty: bool) -> Result<Vec<u8>, EngineError> {
    let text = if pretty { serde_json::to_string_pretty(value) } else { serde_json::to_string(value) }
        .map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("JSON serialization failed: {err}")))?;
    Ok(text.into_bytes())
}

pub(super) fn export_json_artifact(doc: &ProjectDocument, target: &ExportTarget, pretty: bool) -> Result<ExportedArtifact, EngineError> {
    let explicit_id = match target {
        ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id)) => Some(id),
        ExportTarget::AutoOrExplicit(None) => None,
    };
    let mut warnings = Vec::new();
    let (target_id, bytes) = if let Some(id) = explicit_id {
        if let Some(rs) = doc.result_sheet(id) {
            if let Some(msg) = result_sheet_export_warning(rs) {
                warnings.push(super::imported_result_warning(rs, msg));
            }
            if let Some(w) = pending_result_sheet_warning(rs) {
                warnings.push(w);
            }
            (id.as_str().to_owned(), export_result_sheet_json(rs, pretty)?.into_bytes())
        } else if let Some(ds) = doc.data_sheet(id) {
            (id.as_str().to_owned(), serialize_json_bytes(ds, pretty)?)
        } else if let Some(info) = doc.info_sheet(id) {
            (id.as_str().to_owned(), serialize_json_bytes(info, pretty)?)
        } else if let Some(gs) = doc.graph_sheet(id) {
            (id.as_str().to_owned(), serialize_json_bytes(gs, pretty)?)
        } else if let Some(ls) = doc.layout_sheet(id) {
            (id.as_str().to_owned(), serialize_json_bytes(ls, pretty)?)
        } else {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("sheet `{}` not found", id.as_str()))
                .with_details(json!({ "sheet_id": id.as_str() })));
        }
    } else {
        for rs in &doc.result_sheets {
            if let Some(w) = pending_result_sheet_warning(rs) {
                warnings.push(w);
            }
        }
        (String::from("project"), serialize_json_bytes(doc, pretty)?)
    };
    Ok(ExportedArtifact { target_id, bytes, page_count: 1, width_pt: None, height_pt: None, warnings, raster: None })
}
