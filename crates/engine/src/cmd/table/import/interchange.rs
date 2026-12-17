//! `.prism`, `.pzfx`, and `.xlsx` workbook/project import commands.

use std::collections::HashSet;

use curvebook_doc::{AnalysisKind, ProjectDocument, SheetId, SheetOrigin, validate_project_cells, validate_title};
use curvebook_format::registry::FormatRegistry;
use curvebook_format::{
    MAX_ARCHIVE_FILE_BYTES, MAX_XML_OPAQUE_BYTES, XlsxImportOptions, import_prism_bytes, import_pzfx_bytes, import_pzfx_str,
    import_xlsx_bytes_with_options, list_xlsx_sheets,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{CommandOutcome, EngineError, ErrorCode, dag};

use super::super::{ColumnEqualsFilterSchema, parse_table_kind};
use crate::cmd::Ctx;
use crate::cmd::helpers::{decode_base64, parse_subcolumn_mode, sync_info_linked_data_sheets};
use crate::cmd::project::{
    RecalcSummary, extract_source_label, merge_imported_document, merge_imported_document_with_remap, recalculate_dirty_with_links_and_warnings,
    resolve_optional_merged_at, stamp_document_origin,
};
use crate::services::finalize_promoted_imported_analyses_with_rollback;

use super::check_inline_payload_len;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportPrismParams {
    /// Filesystem path to a .prism file.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Base64-encoded .prism file bytes.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_base64: Option<String>,
    /// Raw byte array of .prism file contents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<Vec<u8>>,
    /// Merge imported sheets into existing document instead of replacing (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<bool>,
    /// Optional caller-supplied UTC timestamp (`unix:<seconds>` or ISO-8601 UTC) recorded on merged sheet origins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_at: Option<String>,
}

pub(crate) fn exec_import_prism(ctx: &mut Ctx<'_>, p: ImportPrismParams) -> Result<CommandOutcome, EngineError> {
    import_prism_with_params(ctx, p)
}

pub(super) fn format_import_warning_text(warning: &curvebook_format::ImportWarning) -> String {
    if warning.source.trim().is_empty() {
        format!("[{:?}] {}", warning.kind, warning.message)
    } else {
        format!("[{:?}] {}: {}", warning.kind, warning.source, warning.message)
    }
}

fn replace_session_document(session: &mut crate::Session, doc: ProjectDocument) -> Result<(), EngineError> {
    validate_project_cells(0, doc.total_allocated_cells()?)?;
    session.doc = doc;
    session.clear_authorized_external_link_paths();
    session.set_file_path(None, false);
    Ok(())
}

fn finish_project_import_report(
    ctx: &mut Ctx<'_>,
    command_id: &str,
    summary: &str,
    mut report: curvebook_format::ImportReport,
    merge: bool,
    origin: Option<SheetOrigin>,
) -> Result<CommandOutcome, EngineError> {
    if merge {
        if let Some(ref orig) = origin {
            stamp_document_origin(&mut report.document, orig);
        }
        merge_imported_document(&mut ctx.session.doc, report.document)?;
    } else {
        replace_session_document(ctx.session, report.document)?;
    }
    let doc = &mut ctx.session.doc;
    sync_info_linked_data_sheets(doc, &HashSet::new());
    let mut outcome = CommandOutcome::mutated(
        command_id,
        summary,
        json!({
            "title": doc.title,
            "sheet_count": doc.total_sheet_count(),
            "warnings": report.warnings,
        }),
    );
    outcome.warnings = report.warnings.iter().map(format_import_warning_text).collect();
    Ok(outcome)
}

pub(super) fn import_prism_with_params(ctx: &mut Ctx<'_>, p: ImportPrismParams) -> Result<CommandOutcome, EngineError> {
    let merged_at = resolve_optional_merged_at(p.merged_at.as_deref())?;
    let merge = p.merge.unwrap_or(false);
    let source_path = p.path.clone();
    let bytes = if let Some(path) = p.path.as_deref() {
        ctx.session.path_policy.read_binary_file(path, ".prism file", MAX_ARCHIVE_FILE_BYTES)?
    } else if let Some(b64) = p.bytes_base64.as_deref() {
        decode_base64(b64)?
    } else if let Some(raw_bytes) = p.bytes {
        check_inline_payload_len(raw_bytes.len(), MAX_ARCHIVE_FILE_BYTES, ".prism file")?;
        raw_bytes
    } else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importPrism requires `path`, `bytes_base64`, or `bytes`")
            .with_remediation("Supply a .prism `path`, `bytes_base64`, or `bytes`."));
    };

    let mut report = import_prism_bytes(&bytes)?;
    let origin = if merge {
        let format_id = FormatRegistry::default_registry().importer_by_format("prism").map_or(".prism", |imp| imp.descriptor().id);
        Some(SheetOrigin::new(extract_source_label(source_path.as_deref(), "inline.prism"), format_id, merged_at)?)
    } else {
        None
    };

    let mut promoted = std::mem::take(&mut report.promoted_analyses);
    let before_result_len = if merge { ctx.session.doc.result_sheets.len() } else { 0 };
    if merge {
        if let Some(ref orig) = origin {
            stamp_document_origin(&mut report.document, orig);
        }
        let id_map = merge_imported_document_with_remap(&mut ctx.session.doc, report.document)?;
        if !id_map.is_empty() {
            for pref in &mut promoted {
                if let Some(new_id) = id_map.get(&pref.sheet_id) {
                    pref.sheet_id = new_id.clone();
                }
            }
        }
    } else {
        replace_session_document(ctx.session, report.document)?;
    }
    sync_info_linked_data_sheets(&mut ctx.session.doc, &HashSet::new());

    // §6.1 / R25.1: Recompute promoted external `.prism` analyses and any remaining newly-imported
    // live (non-ImportedSnapshot) analyses inside the same single journaled undoable step while
    // preserving untouched `ResultStatus::Imported` snapshots.
    let mut handled_ids: HashSet<SheetId> = promoted.iter().map(|pref| pref.sheet_id.clone()).collect();
    let mut any_recalc = false;
    let mut recalculated_sheets = 0_usize;
    let mut refreshed_links = 0_usize;
    let mut failed_ids: Vec<SheetId> = Vec::new();

    let session = &mut *ctx.session;
    if let Some(promoted_report) = finalize_promoted_imported_analyses_with_rollback(
        &mut session.doc,
        &promoted,
        &mut report.warnings,
        Some(ctx.cancelled),
        true,
        Some(&mut session.recalc_fingerprints),
    )? {
        any_recalc = true;
        recalculated_sheets = recalculated_sheets.saturating_add(promoted_report.total_updated());
        for id in &promoted_report.updated_result_sheets {
            handled_ids.insert(id.clone());
        }
        for id in promoted_report.failed_result_sheets {
            handled_ids.insert(id.clone());
            if !failed_ids.contains(&id) {
                failed_ids.push(id);
            }
        }
    }

    let remaining_live_ids: Vec<SheetId> = ctx
        .session
        .doc
        .result_sheets
        .iter()
        .skip(before_result_len)
        .filter(|rs| !handled_ids.contains(&rs.id) && !matches!(rs.analysis.kind, AnalysisKind::ImportedSnapshot(_)) && !rs.is_imported())
        .map(|rs| rs.id.clone())
        .collect();
    let mut recalc_link_warnings: Vec<String> = Vec::new();
    if !remaining_live_ids.is_empty() {
        let session = &mut *ctx.session;
        let (recalc, link_warnings) = recalculate_dirty_with_links_and_warnings(
            &mut session.doc,
            &remaining_live_ids,
            None,
            Some(ctx.cancelled),
            &mut session.recalc_fingerprints,
        )?;
        any_recalc = true;
        recalculated_sheets = recalculated_sheets.saturating_add(recalc.recalculated_sheets);
        refreshed_links = refreshed_links.saturating_add(recalc.refreshed_links);
        recalc_link_warnings.extend(link_warnings);
        for failed in recalc.failed_result_sheets {
            if !failed_ids.contains(&failed.sheet_id) {
                failed_ids.push(failed.sheet_id);
            }
        }
    }

    let recalc_summary = RecalcSummary {
        recalculated_sheets,
        refreshed_links,
        failed_result_sheets: dag::collect_failed_result_sheets_for_ids(&ctx.session.doc, &failed_ids),
    };
    let mut message = String::from("imported .prism file");
    if any_recalc && let Some(note) = recalc_summary.failure_note() {
        message = format!("{message}{note}");
    }
    let mut payload = json!({
        "title": ctx.session.doc.title,
        "sheet_count": ctx.session.doc.total_sheet_count(),
        "warnings": report.warnings,
    });
    if any_recalc && let Some(obj) = payload.as_object_mut() {
        obj.insert(String::from("recalculated_sheets"), json!(recalc_summary.recalculated_sheets));
        obj.insert(String::from("refreshed_links"), json!(recalc_summary.refreshed_links));
        obj.insert(String::from("failed_count"), json!(recalc_summary.failed_result_sheets.len()));
        obj.insert(String::from("failed_result_sheets"), json!(recalc_summary.failed_json()));
    }
    let mut outcome = CommandOutcome::mutated("table.importPrism", message, payload);
    outcome.warnings = report.warnings.iter().map(format_import_warning_text).collect();
    outcome.warnings.extend(recalc_link_warnings);
    Ok(outcome)
}

// ---------------------------------------------------------------------------
// 17. table.importPzfx
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportPzfxParams {
    /// Inline .pzfx XML string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xml: Option<String>,
    /// Filesystem path to a .pzfx file.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Base64-encoded .pzfx file bytes.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_base64: Option<String>,
    /// Merge imported sheets into existing document instead of replacing (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<bool>,
    /// Optional caller-supplied UTC timestamp (`unix:<seconds>` or ISO-8601 UTC) recorded on merged sheet origins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_at: Option<String>,
}

pub(crate) fn exec_import_pzfx(ctx: &mut Ctx<'_>, p: ImportPzfxParams) -> Result<CommandOutcome, EngineError> {
    let merged_at = resolve_optional_merged_at(p.merged_at.as_deref())?;
    let merge = p.merge.unwrap_or(false);
    let source_path = p.path.clone();
    let report = if let Some(xml) = p.xml.as_deref() {
        check_inline_payload_len(xml.len(), MAX_XML_OPAQUE_BYTES, ".pzfx XML")?;
        import_pzfx_str(xml)?
    } else if let Some(path) = p.path.as_deref() {
        let bytes = ctx.session.path_policy.read_binary_file(path, ".pzfx file", MAX_XML_OPAQUE_BYTES)?;
        import_pzfx_bytes(&bytes)?
    } else if let Some(b64) = p.bytes_base64.as_deref() {
        let bytes = decode_base64(b64)?;
        import_pzfx_bytes(&bytes)?
    } else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importPzfx requires `path`, `xml`, or `bytes_base64`")
            .with_remediation("Provide a .pzfx `path`, inline `xml` string, or `bytes_base64`."));
    };

    let origin = if merge { Some(SheetOrigin::new(extract_source_label(source_path.as_deref(), "inline.pzfx"), "pzfx", merged_at)?) } else { None };
    finish_project_import_report(ctx, "table.importPzfx", "imported .pzfx file", report, merge, origin)
}

// ---------------------------------------------------------------------------
// 17b. table.importXlsx
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportXlsxParams {
    /// Filesystem path to `.xlsx` workbook.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Base64-encoded `.xlsx` workbook bytes.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_base64: Option<String>,
    /// Raw byte array of `.xlsx` workbook.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<Vec<u8>>,
    /// Worksheet tab names to import (imports all visible sheets if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheets: Option<Vec<String>>,
    /// Zero-based worksheet indices to import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_indices: Option<Vec<usize>>,
    /// When true, enumerate workbook sheet names/indices without mutating the document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_sheets: Option<bool>,
    /// Treat first row(s) of each sheet as column headers (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_header: Option<bool>,
    /// Number of top header rows to merge into column titles (default 1 when `has_header` is true).
    #[schemars(range(min = 0, max = 16))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_rows: Option<usize>,
    /// Treat first column of each sheet as row titles (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_row_titles: Option<bool>,
    /// Optional target archetype (XY, Column, Grouped, Contingency, Survival, PartsOfWhole, MultipleVariables, Nested); inferred per sheet when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archetype: Option<String>,
    /// Subcolumn mode name or object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcolumn_mode: Option<Value>,
    /// Include hidden worksheets when no explicit `sheets`/`sheet_indices` are supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_hidden: Option<bool>,
    /// Merge imported worksheets into the current project instead of replacing it (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<bool>,
    /// Optional project title override (defaults to the workbook filename stem when omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional A1 cell rectangle (e.g. `"B4:M11"`). Requires selecting a single worksheet.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_range: Option<String>,
    /// Leading rows skipped before `header_rows` (relative to `cell_range` when set; default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_rows: Option<usize>,
    /// Expand exact OOXML `<mergeCell>` top-left values across body rows before cropping/slicing (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_merged_cells: Option<bool>,
    /// Split data rows into one sheet per distinct trimmed value in this zero-based column (mutually exclusive with `row_match`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_by_column: Option<usize>,
    /// Retain only data rows matching one trimmed value in a zero-based discriminator column (mutually exclusive with `split_by_column`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_match: Option<ColumnEqualsFilterSchema>,
    /// When true and `skip_rows > 0`, store skipped preamble `Key: Value` rows and notes in one shared linked InfoSheet (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract_preamble_info: Option<bool>,
    /// Optional caller-supplied UTC timestamp (`unix:<seconds>` or ISO-8601 UTC) recorded on merged sheet origins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_at: Option<String>,
}

pub(crate) fn exec_import_xlsx(ctx: &mut Ctx<'_>, p: ImportXlsxParams) -> Result<CommandOutcome, EngineError> {
    let merged_at = resolve_optional_merged_at(p.merged_at.as_deref())?;
    let source_path = p.path.clone();
    if let Some(ref title) = p.title {
        validate_title(title)?;
        if title.trim().is_empty() {
            return Err(EngineError::with_code(ErrorCode::BadInput, "table.importXlsx `title` must not be empty"));
        }
    }
    let bytes = if let Some(path) = p.path.as_deref() {
        ctx.session.path_policy.read_binary_file(path, "workbook", MAX_ARCHIVE_FILE_BYTES)?
    } else if let Some(b64) = p.bytes_base64.as_deref() {
        decode_base64(b64)?
    } else if let Some(raw_bytes) = p.bytes {
        check_inline_payload_len(raw_bytes.len(), MAX_ARCHIVE_FILE_BYTES, "workbook")?;
        raw_bytes
    } else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importXlsx requires `path`, `bytes_base64`, or `bytes`")
            .with_remediation("Supply a `.xlsx` file `path`, `bytes_base64`, or `bytes`."));
    };

    if p.list_sheets.unwrap_or(false) {
        let sheets = list_xlsx_sheets(&bytes)?;
        return Ok(CommandOutcome::read_only(
            "table.importXlsx",
            format!("listed {} worksheet(s) from .xlsx workbook", sheets.len()),
            json!({
                "sheet_count": sheets.len(),
                "sheets": sheets,
            }),
        ));
    }

    let has_header = p.has_header.unwrap_or(true);
    let header_rows = match p.header_rows {
        Some(n) => n,
        None => usize::from(has_header),
    };
    let table_kind = p.archetype.as_deref().map(parse_table_kind).transpose()?;
    let subcolumn_mode = parse_subcolumn_mode(p.subcolumn_mode.as_ref(), 1, table_kind)?;
    let title = p.title.map(|t| t.trim().to_owned()).or_else(|| {
        p.path.as_deref().and_then(|raw_path| {
            std::path::Path::new(raw_path).file_stem().and_then(|s| s.to_str()).filter(|s| !s.trim().is_empty()).map(str::to_owned)
        })
    });

    let opts = XlsxImportOptions {
        sheet_names: p.sheets,
        sheet_indices: p.sheet_indices,
        has_header,
        header_rows,
        has_row_titles: p.has_row_titles.unwrap_or(false),
        table_kind,
        subcolumn_mode,
        include_hidden: p.include_hidden.unwrap_or(false),
        title,
        cell_range: p.cell_range,
        skip_rows: p.skip_rows.unwrap_or(0),
        fill_merged_cells: p.fill_merged_cells.unwrap_or(false),
        split_by_column: p.split_by_column,
        row_match: p.row_match.map(ColumnEqualsFilterSchema::into_doc),
        extract_preamble_info: p.extract_preamble_info.unwrap_or(false),
    };

    let mut report = import_xlsx_bytes_with_options(&bytes, &opts)?;
    let (imported_ids, info_sheet_id): (Vec<String>, Option<String>) = if p.merge.unwrap_or(false) {
        let doc = &mut ctx.session.doc;
        let origin = SheetOrigin::new(extract_source_label(source_path.as_deref(), "inline.xlsx"), "xlsx", merged_at)?;
        stamp_document_origin(&mut report.document, &origin);
        let before_count = doc.data_sheets.len();
        let before_info_count = doc.info_sheets.len();
        merge_imported_document(doc, report.document)?;
        let data_ids = doc.data_sheets.iter().skip(before_count).map(|s| s.id.as_str().to_owned()).collect();
        let info_id = doc.info_sheets.get(before_info_count).map(|s| s.id.as_str().to_owned());
        (data_ids, info_id)
    } else {
        let data_ids = report.document.data_sheets.iter().map(|s| s.id.as_str().to_owned()).collect();
        let info_id = report.document.info_sheets.first().map(|s| s.id.as_str().to_owned());
        replace_session_document(ctx.session, report.document)?;
        (data_ids, info_id)
    };
    let doc = &mut ctx.session.doc;
    sync_info_linked_data_sheets(doc, &HashSet::new());
    let mut payload = json!({
        "title": doc.title,
        "sheet_count": doc.total_sheet_count(),
        "imported_sheet_ids": imported_ids,
        "warnings": report.warnings,
    });
    if let Some(ref info_id) = info_sheet_id
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert(String::from("info_sheet_id"), json!(info_id));
    }
    let mut outcome =
        CommandOutcome::mutated("table.importXlsx", format!("imported {} worksheet(s) from .xlsx workbook", imported_ids.len()), payload);
    outcome.warnings = report.warnings.iter().map(format_import_warning_text).collect();
    Ok(outcome)
}

// ---------------------------------------------------------------------------
// 18-21. MultipleVariables Commands
// ---------------------------------------------------------------------------
