//! `.prism`, `.pzfx`, and `.xlsx` workbook/project import commands.

use std::collections::HashSet;

use curvebook_doc::{
    AnalysisKind, CellCoord, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, PlacementMode, ProjectDocument,
    SheetCellRange, SheetId, SheetOrigin, XlsxLinkTarget, validate_project_cells, validate_title,
};
use curvebook_format::registry::FormatRegistry;
use curvebook_format::{
    MAX_ARCHIVE_FILE_BYTES, MAX_EXTERNAL_ARCHIVE_FILE_BYTES, MAX_XML_OPAQUE_BYTES, XlsxImportOptions, import_prism_bytes, import_pzfx_bytes,
    import_pzfx_str, import_xlsx_bytes_with_options, inspect_xlsx_targets, list_xlsx_sheets,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{CommandOutcome, EngineError, ErrorCode, dag};

use super::super::{ColumnEqualsFilterSchema, parse_table_kind};
use crate::cmd::Ctx;
use crate::cmd::helpers::{decode_base64, decode_base64_capped, parse_subcolumn_mode, sync_info_linked_data_sheets};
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
    let source_count = usize::from(p.path.is_some()) + usize::from(p.bytes_base64.is_some()) + usize::from(p.bytes.is_some());
    if source_count > 1 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importPrism accepts only one of `path`, `bytes_base64`, or `bytes`"));
    }
    let merge = p.merge.unwrap_or(false);
    if !merge && p.merged_at.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/merged_at", "`merged_at` requires `merge: true`"));
    }
    let merged_at = resolve_optional_merged_at(p.merged_at.as_deref())?;
    let source_path = p.path.clone();
    let bytes = if let Some(path) = p.path.as_deref() {
        ctx.session.path_policy.read_binary_file(path, ".prism file", MAX_EXTERNAL_ARCHIVE_FILE_BYTES)?
    } else if let Some(b64) = p.bytes_base64.as_deref() {
        decode_base64_capped(b64, MAX_EXTERNAL_ARCHIVE_FILE_BYTES, "/bytes_base64")?
    } else if let Some(raw_bytes) = p.bytes {
        check_inline_payload_len(raw_bytes.len(), MAX_EXTERNAL_ARCHIVE_FILE_BYTES, ".prism file")?;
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
    let source_count = usize::from(p.xml.is_some()) + usize::from(p.path.is_some()) + usize::from(p.bytes_base64.is_some());
    if source_count > 1 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importPzfx accepts only one of `path`, `xml`, or `bytes_base64`"));
    }
    let merge = p.merge.unwrap_or(false);
    if !merge && p.merged_at.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/merged_at", "`merged_at` requires `merge: true`"));
    }
    let merged_at = resolve_optional_merged_at(p.merged_at.as_deref())?;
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
    /// When true, enumerate worksheets, OOXML structured tables, and single-area defined names without mutating the document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_targets: Option<bool>,
    /// Optional OOXML structured Table name (`xl/tables/table*.xml`, mutually exclusive with `cell_range` and `defined_name`).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_name: Option<String>,
    /// Optional single-area workbook `<definedName>` (mutually exclusive with `cell_range` and `table_name`).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defined_name: Option<String>,
    /// Worksheet that owns `defined_name` (needed when several worksheets define the same name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defined_name_scope: Option<String>,
    /// Include trailing totals row when importing an Excel Table (`totalsRowCount > 0`; default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_totals_row: Option<bool>,
    /// When true (with `path` and a single target without `split_by_column`), keep a live external `.xlsx` link on the imported table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<bool>,
    /// Upsert basename-only `Source File` / `Source Location` constants on a paired InfoSheet (defaults to true for live links, false for one-shot imports).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_source_constants: Option<bool>,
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

fn validate_xlsx_listing_only(p: &ImportXlsxParams) -> Result<(), EngineError> {
    let checks: [(bool, &str, &str); 23] = [
        (p.sheets.is_some(), "/sheets", "sheets"),
        (p.sheet_indices.is_some(), "/sheet_indices", "sheet_indices"),
        (p.table_name.is_some(), "/table_name", "table_name"),
        (p.defined_name.is_some(), "/defined_name", "defined_name"),
        (p.defined_name_scope.is_some(), "/defined_name_scope", "defined_name_scope"),
        (p.include_totals_row.is_some(), "/include_totals_row", "include_totals_row"),
        (p.link.is_some(), "/link", "link"),
        (p.record_source_constants.is_some(), "/record_source_constants", "record_source_constants"),
        (p.has_header.is_some(), "/has_header", "has_header"),
        (p.header_rows.is_some(), "/header_rows", "header_rows"),
        (p.has_row_titles.is_some(), "/has_row_titles", "has_row_titles"),
        (p.archetype.is_some(), "/archetype", "archetype"),
        (p.subcolumn_mode.is_some(), "/subcolumn_mode", "subcolumn_mode"),
        (p.include_hidden.is_some(), "/include_hidden", "include_hidden"),
        (p.merge.is_some(), "/merge", "merge"),
        (p.title.is_some(), "/title", "title"),
        (p.cell_range.is_some(), "/cell_range", "cell_range"),
        (p.skip_rows.is_some(), "/skip_rows", "skip_rows"),
        (p.fill_merged_cells.is_some(), "/fill_merged_cells", "fill_merged_cells"),
        (p.split_by_column.is_some(), "/split_by_column", "split_by_column"),
        (p.row_match.is_some(), "/row_match", "row_match"),
        (p.extract_preamble_info.is_some(), "/extract_preamble_info", "extract_preamble_info"),
        (p.merged_at.is_some(), "/merged_at", "merged_at"),
    ];
    for (present, ptr, name) in checks {
        if present {
            return Err(crate::cmd::helpers::bad_input_ptr(
                ptr,
                format!("`{name}` cannot be combined with `list_sheets: true` or `list_targets: true`"),
            ));
        }
    }
    Ok(())
}

struct XlsxImportFlags {
    keep_link: bool,
    record_source_constants: bool,
    has_header: bool,
    header_rows: usize,
}

fn validate_xlsx_import_flags(p: &ImportXlsxParams, has_path: bool) -> Result<XlsxImportFlags, EngineError> {
    if p.include_totals_row.is_some() && p.table_name.is_none() {
        return Err(crate::cmd::helpers::bad_input_ptr("/include_totals_row", "`include_totals_row` requires `table_name`"));
    }
    if p.defined_name_scope.is_some() && p.defined_name.is_none() {
        return Err(crate::cmd::helpers::bad_input_ptr("/defined_name_scope", "`defined_name_scope` requires `defined_name`"));
    }
    if p.include_hidden == Some(true) && (p.sheets.is_some() || p.sheet_indices.is_some() || p.table_name.is_some() || p.defined_name.is_some()) {
        return Err(crate::cmd::helpers::bad_input_ptr(
            "/include_hidden",
            "`include_hidden: true` applies only when auto-selecting worksheets without explicit `sheets`, `sheet_indices`, `table_name`, or `defined_name`",
        ));
    }
    if p.extract_preamble_info == Some(true) && p.skip_rows.unwrap_or(0) == 0 {
        return Err(crate::cmd::helpers::bad_input_ptr("/extract_preamble_info", "`extract_preamble_info: true` requires `skip_rows > 0`"));
    }
    if p.record_source_constants == Some(true) && !has_path {
        return Err(crate::cmd::helpers::bad_input_ptr("/record_source_constants", "`record_source_constants: true` requires a file `path`"));
    }
    if matches!((p.has_header, p.header_rows), (Some(false), Some(n)) if n > 0) {
        return Err(crate::cmd::helpers::bad_input_ptr("/header_rows", "contradictory `has_header: false` and `header_rows > 0`"));
    }
    if matches!((p.has_header, p.header_rows), (Some(true), Some(0))) {
        return Err(crate::cmd::helpers::bad_input_ptr("/header_rows", "contradictory `has_header: true` and `header_rows: 0`"));
    }

    let keep_link = p.link.unwrap_or(false);
    let record_source_constants = p.record_source_constants.unwrap_or(keep_link);
    if keep_link && !has_path {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importXlsx with `link: true` requires a file `path`")
            .with_remediation("Provide a local `.xlsx` file `path` when creating a live link."));
    }
    if keep_link && p.split_by_column.is_some() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importXlsx with `link: true` cannot be combined with `split_by_column`"));
    }

    let header_rows = match (p.has_header, p.header_rows) {
        (Some(false), _) => 0,
        (None, Some(0)) => 0,
        (_, Some(n)) => n,
        (Some(true) | None, None) => 1,
    };
    Ok(XlsxImportFlags { keep_link, record_source_constants, has_header: header_rows > 0, header_rows })
}

pub(crate) fn exec_import_xlsx(ctx: &mut Ctx<'_>, mut p: ImportXlsxParams) -> Result<CommandOutcome, EngineError> {
    let source_count = usize::from(p.path.is_some()) + usize::from(p.bytes_base64.is_some()) + usize::from(p.bytes.is_some());
    if source_count > 1 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importXlsx accepts only one of `path`, `bytes_base64`, or `bytes`"));
    }
    let list_targets = p.list_targets.unwrap_or(false);
    let list_sheets = p.list_sheets.unwrap_or(false);
    if list_targets && list_sheets {
        return Err(crate::cmd::helpers::bad_input_ptr("/list_targets", "cannot combine `list_targets: true` and `list_sheets: true`"));
    }
    if list_targets || list_sheets {
        validate_xlsx_listing_only(&p)?;
    }
    let merge = p.merge.unwrap_or(false);
    if !merge && p.merged_at.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/merged_at", "`merged_at` requires `merge: true`"));
    }
    if merge && p.title.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/title", "`title` sets the project title and cannot be combined with `merge: true`"));
    }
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
    } else if let Some(raw_bytes) = p.bytes.take() {
        check_inline_payload_len(raw_bytes.len(), MAX_ARCHIVE_FILE_BYTES, "workbook")?;
        raw_bytes
    } else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importXlsx requires `path`, `bytes_base64`, or `bytes`")
            .with_remediation("Supply a `.xlsx` file `path`, `bytes_base64`, or `bytes`."));
    };

    if list_targets {
        let targets = inspect_xlsx_targets(&bytes)?;
        return Ok(CommandOutcome::read_only(
            "table.importXlsx",
            format!(
                "listed {} worksheet(s), {} table(s), and {} defined name(s) from .xlsx workbook",
                targets.sheets.len(),
                targets.tables.len(),
                targets.defined_names.len()
            ),
            json!({
                "sheet_count": targets.sheets.len(),
                "sheets": targets.sheets,
                "table_count": targets.tables.len(),
                "tables": targets.tables,
                "defined_name_count": targets.defined_names.len(),
                "defined_names": targets.defined_names,
            }),
        ));
    }

    if list_sheets {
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

    let XlsxImportFlags { keep_link, record_source_constants, has_header, header_rows: effective_header_rows } =
        validate_xlsx_import_flags(&p, source_path.is_some())?;
    let header_rows = effective_header_rows;
    let table_kind = p.archetype.as_deref().map(parse_table_kind).transpose()?;
    let subcolumn_mode = parse_subcolumn_mode(p.subcolumn_mode.as_ref(), None, table_kind)?;
    let title = p.title.map(|t| t.trim().to_owned()).or_else(|| {
        p.path.as_deref().and_then(|raw_path| {
            std::path::Path::new(raw_path).file_stem().and_then(|s| s.to_str()).filter(|s| !s.trim().is_empty()).map(str::to_owned)
        })
    });
    let row_match_doc = p.row_match.map(ColumnEqualsFilterSchema::into_doc);

    let opts = XlsxImportOptions {
        sheet_names: p.sheets.clone(),
        sheet_indices: p.sheet_indices.clone(),
        has_header,
        header_rows,
        has_row_titles: p.has_row_titles.unwrap_or(false),
        table_kind,
        subcolumn_mode,
        include_hidden: p.include_hidden.unwrap_or(false),
        title,
        cell_range: p.cell_range.clone(),
        skip_rows: p.skip_rows.unwrap_or(0),
        fill_merged_cells: p.fill_merged_cells.unwrap_or(false),
        split_by_column: p.split_by_column,
        row_match: row_match_doc.clone(),
        extract_preamble_info: p.extract_preamble_info.unwrap_or(false),
        table_name: p.table_name.clone(),
        defined_name: p.defined_name.clone(),
        defined_name_scope: p.defined_name_scope.clone(),
        include_totals_row: p.include_totals_row.unwrap_or(false),
    };

    let mut report = import_xlsx_bytes_with_options(&bytes, &opts)?;
    let first_imported_sheet_name = || -> Result<String, EngineError> {
        let all_sheets = list_xlsx_sheets(&bytes)?;
        if let Some(name) = p.sheets.as_ref().and_then(|v| v.first()) {
            return Ok(all_sheets.iter().find(|s| s.name.eq_ignore_ascii_case(name)).map_or_else(|| name.clone(), |s| s.name.clone()));
        }
        let is_visible = |state: Option<&str>| !state.is_some_and(|st| st.eq_ignore_ascii_case("hidden") || st.eq_ignore_ascii_case("veryHidden"));
        let chosen = match p.sheet_indices.as_ref().and_then(|v| v.first()) {
            Some(&idx) => all_sheets.get(idx),
            None => all_sheets.iter().find(|s| opts.include_hidden || is_visible(s.state.as_deref())).or_else(|| all_sheets.first()),
        };
        chosen.map(|s| s.name.clone()).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "workbook contains no matching worksheet"))
    };
    let mut linked_target_info: Option<(LinkSource, String, String)> = None;
    if keep_link {
        if report.document.data_sheets.len() != 1 {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!(
                    "table.importXlsx with `link: true` requires selecting a single worksheet, table, or defined name (resolved {} sheets)",
                    report.document.data_sheets.len()
                ),
            )
            .with_remediation("Specify `table_name`, `defined_name`, or a single sheet in `sheets` / `sheet_indices`."));
        }
        let target = if let Some(ref table_name) = p.table_name {
            XlsxLinkTarget::Table { table_name: table_name.trim().to_owned(), include_totals_row: p.include_totals_row.unwrap_or(false) }
        } else if let Some(ref name) = p.defined_name {
            XlsxLinkTarget::DefinedName { name: name.trim().to_owned(), scope_sheet: p.defined_name_scope.clone() }
        } else {
            let sheet_name = first_imported_sheet_name()?;
            XlsxLinkTarget::WorksheetRange { sheet_name, cell_range: p.cell_range.clone() }
        };
        let raw_path = source_path.clone().unwrap_or_default();
        let mut source = LinkSource::ExternalXlsx {
            path: raw_path,
            relative_path: None,
            target: target.clone(),
            skip_rows: opts.skip_rows,
            header_rows: effective_header_rows,
            has_row_titles: opts.has_row_titles,
            fill_merged_cells: opts.fill_merged_cells,
        };
        let extracted = super::workbook_source::extract_complete_workbook_source(&bytes, &source)?;
        ctx.session.path_policy.normalize_stored_link_source(&mut source)?;
        if let Some(proj_dir) = ctx.session.file_path().and_then(|fp| fp.parent())
            && let Some(norm_p) = source.external_path().map(str::to_owned)
            && let Some(rel_slot) = source.external_relative_path_mut()
        {
            *rel_slot = super::provenance::compute_project_relative_link_path(proj_dir, std::path::Path::new(&norm_p));
        }
        let digest = super::provenance::short_sha256_hex(&bytes);
        if let Some(ds) = report.document.data_sheets.first_mut() {
            let max_r = ds.archetype.row_count().saturating_sub(1);
            let max_c = ds.archetype.column_count().saturating_sub(1);
            let max_s = (0..ds.archetype.column_count())
                .map(|c| crate::cmd::helpers::column_subcolumn_count(&ds.archetype, c))
                .max()
                .unwrap_or(1)
                .saturating_sub(1);
            let target_range = SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(max_r, max_c, max_s));
            let owned_cells = (ds.archetype.row_count() == 0 || ds.archetype.column_count() == 0).then(Vec::new);
            let prov = format!("Link from `{}` · {}", extract_source_label(source.external_path(), "workbook.xlsx"), target.display_label());
            let mut region = LinkedDataRegion::new(
                format!("link-{}-xlsx", ds.id.as_str()),
                ImportLinkSpec {
                    source: source.clone(),
                    filter: ImportFilterSpec { row_match: row_match_doc, ..ImportFilterSpec::default() },
                    placement: ImportPlacementSpec {
                        mode: PlacementMode::Overwrite,
                        anchor: CellCoord::default(),
                        propagate_title_header: effective_header_rows > 0,
                        skip_contiguous_blanks: false,
                        transpose: false,
                        import_layout: true,
                        ..ImportPlacementSpec::default()
                    },
                },
                target_range,
                prov,
                owned_cells,
            );
            region.source_digest = Some(digest.clone());
            region.record_source_constants = record_source_constants;
            ds.add_linked_region(region)?;
        }
        linked_target_info = Some((source, extracted.resolved_range, digest));
    }

    let per_sheet_ws_names: Vec<String> = if !keep_link && record_source_constants && p.table_name.is_none() && p.defined_name.is_none() {
        let all_sheets = list_xlsx_sheets(&bytes)?;
        let is_visible = |state: Option<&str>| !state.is_some_and(|st| st.eq_ignore_ascii_case("hidden") || st.eq_ignore_ascii_case("veryHidden"));
        let selected_names: Vec<String> = if let Some(ref names) = p.sheets {
            names.iter().map(|n| all_sheets.iter().find(|s| s.name.eq_ignore_ascii_case(n)).map_or_else(|| n.clone(), |s| s.name.clone())).collect()
        } else if let Some(ref idxs) = p.sheet_indices {
            idxs.iter().filter_map(|&idx| all_sheets.get(idx).map(|s| s.name.clone())).collect()
        } else {
            all_sheets.iter().filter(|s| opts.include_hidden || is_visible(s.state.as_deref())).map(|s| s.name.clone()).collect()
        };
        let fallback_name = selected_names.first().cloned().or_else(|| all_sheets.first().map(|s| s.name.clone())).unwrap_or_default();
        report
            .document
            .data_sheets
            .iter()
            .enumerate()
            .map(|(i, ds)| {
                let title = ds.title.trim();
                all_sheets
                    .iter()
                    .find(|s| s.name.trim() == title)
                    .or_else(|| all_sheets.iter().find(|s| s.name.trim().eq_ignore_ascii_case(title)))
                    .or_else(|| {
                        all_sheets.iter().find(|s| {
                            let ws = s.name.trim();
                            !ws.is_empty() && (title.starts_with(&format!("{ws} — ")) || title.starts_with(&format!("{ws} - ")))
                        })
                    })
                    .map(|s| s.name.clone())
                    .or_else(|| selected_names.get(i).cloned())
                    .unwrap_or_else(|| fallback_name.clone())
            })
            .collect()
    } else {
        Vec::new()
    };

    let (imported_ids, mut info_sheet_id): (Vec<String>, Option<String>) = if p.merge.unwrap_or(false) {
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
    if record_source_constants {
        let ensure_paired_info = |doc: &mut ProjectDocument, sid: &SheetId| -> Result<SheetId, EngineError> {
            if let Some(existing) = doc.paired_info_sheet_id(sid).cloned() {
                return Ok(existing);
            }
            let base_id = format!("info-{}", sid.as_str());
            let new_id = crate::cmd::helpers::next_unique_sheet_id_excluding(doc, &base_id, &[])?;
            let title = doc.data_sheet(sid).map(|ds| format!("{} Info", ds.title)).unwrap_or_else(|| String::from("Info"));
            let mut info = curvebook_doc::InfoSheet::new_preseeded(new_id.clone(), title)?;
            info.linked_data_sheets.push(sid.clone());
            doc.add_info_sheet(info)?;
            if let Some(ds) = doc.data_sheet_mut(sid) {
                ds.info_sheet_id = Some(new_id.clone());
            }
            Ok(new_id)
        };
        if let Some((ref src, ref resolved_range, _)) = linked_target_info {
            for sid_str in &imported_ids {
                let sid = SheetId::new(sid_str.as_str());
                let iid = ensure_paired_info(doc, &sid)?;
                if info_sheet_id.is_none() {
                    info_sheet_id = Some(iid.as_str().to_owned());
                }
                if let Some(info) = doc.info_sheet_mut(&iid) {
                    super::provenance::upsert_external_source_info_constants(info, src, None, Some(resolved_range.as_str()));
                }
            }
        } else if let Some(ref raw_p) = source_path {
            let shared_target = if let Some(ref table_name) = p.table_name {
                Some(XlsxLinkTarget::Table { table_name: table_name.clone(), include_totals_row: p.include_totals_row.unwrap_or(false) })
            } else {
                p.defined_name.as_ref().map(|name| XlsxLinkTarget::DefinedName { name: name.clone(), scope_sheet: p.defined_name_scope.clone() })
            };
            let default_sheet_name =
                if shared_target.is_none() && per_sheet_ws_names.len() < imported_ids.len() { Some(first_imported_sheet_name()?) } else { None };
            for (idx, sid_str) in imported_ids.iter().enumerate() {
                let target = if let Some(ref t) = shared_target {
                    t.clone()
                } else {
                    let sheet_name = per_sheet_ws_names.get(idx).cloned().or_else(|| default_sheet_name.clone()).unwrap_or_default();
                    XlsxLinkTarget::WorksheetRange { sheet_name, cell_range: p.cell_range.clone() }
                };
                let temp_src = LinkSource::ExternalXlsx {
                    path: raw_p.clone(),
                    relative_path: None,
                    target,
                    skip_rows: opts.skip_rows,
                    header_rows: opts.header_rows,
                    has_row_titles: opts.has_row_titles,
                    fill_merged_cells: opts.fill_merged_cells,
                };
                let sid = SheetId::new(sid_str.as_str());
                let iid = ensure_paired_info(doc, &sid)?;
                if info_sheet_id.is_none() {
                    info_sheet_id = Some(iid.as_str().to_owned());
                }
                if let Some(info) = doc.info_sheet_mut(&iid) {
                    super::provenance::upsert_external_source_info_constants(info, &temp_src, None, None);
                }
            }
        }
    }
    if let Some((ref src, _, _)) = linked_target_info
        && let Some(norm_p) = src.external_path()
    {
        let _ = ctx.session.authorize_external_link_path(std::path::Path::new(norm_p))?;
    }
    let doc = &ctx.session.doc;
    let mut payload = json!({
        "title": doc.title,
        "sheet_count": doc.total_sheet_count(),
        "imported_sheet_ids": imported_ids,
        "linked": keep_link,
        "warnings": report.warnings,
    });
    if let Some((_, ref resolved_range, ref digest)) = linked_target_info
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert(String::from("resolved_range"), json!(resolved_range));
        obj.insert(String::from("source_digest"), json!(digest));
    }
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
