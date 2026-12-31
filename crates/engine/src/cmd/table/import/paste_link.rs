//! `table.pasteLink` command handler and link-spec builder.

use std::collections::HashSet;

use curvebook_doc::{
    CellCoord, ImportLinkSpec, InternalLinkKind, LinkSource, PlacementMode, ProjectDocument, SheetCellRange, SheetId, SheetSection, XlsxLinkTarget,
};
use curvebook_format::{MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES, list_xlsx_sheets};
use curvebook_transform::ImportPipelineOptions;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{CommandOutcome, EngineError, ErrorCode, ExternalPathPolicy, dag};

use super::super::convert::{PreselectedCells, SourceRemapMeta, remap_dependents_on_append_columns};
use super::super::{
    BaselineInput, CellRangeInput, ImportFilterSchema, PlacementFields, ensure_insert_rows_does_not_split_linked_regions,
    ensure_mv_edit_preserves_calculated, ensure_range_outside_linked_regions, parse_import_filter_val, remap_after_insert_rows,
    resolve_baseline_adjustment, resolve_decimal_char, resolve_delimiter, validate_outbound_live_links_on_insert_rows, validate_project_cell_budget,
};
use crate::cmd::Ctx;
use crate::cmd::helpers::{
    column_subcolumn_count, ensure_sheet_not_frozen, locate_target_and_info_indices, parse_sheet_id, prune_shortened_series_overrides,
    require_data_sheet, select_result_tab, snapshot_active_series_lengths,
};
use crate::cmd::params::deserialize_strict;
use crate::cmd::project::recalculate_dirty_with_links_and_warnings;

use super::workbook_source::{extract_complete_workbook_source, workbook_warnings};
use super::{OwnedSourcePayload, apply_pipeline_with_split_info, resolve_initial_link_source_payload};

/// Boxed `.xlsx` shorthand fields for [`PasteLinkParams`] to keep `EngineCommand` compact.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PasteLinkXlsxFields {
    /// Shorthand `.xlsx` worksheet name when linking from an `.xlsx` `source_path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_sheet: Option<String>,
    /// Shorthand `.xlsx` A1 cell rectangle (e.g. `"B4:F24"`) paired with `xlsx_sheet`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_cell_range: Option<String>,
    /// Shorthand `.xlsx` structured Table name (`xl/tables/table*.xml`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_table_name: Option<String>,
    /// Shorthand `.xlsx` single-area workbook defined name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_defined_name: Option<String>,
    /// Worksheet that owns `xlsx_defined_name` (needed when several worksheets define the same name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_defined_name_scope: Option<String>,
    /// Include trailing totals row when linking to an Excel Table (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_include_totals_row: Option<bool>,
    /// Leading rows skipped before `xlsx_header_rows` inside the `.xlsx` target (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_skip_rows: Option<usize>,
    /// Header rows merged into column titles inside the `.xlsx` target (default 1).
    #[schemars(range(min = 0, max = 16))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_header_rows: Option<usize>,
    /// Treat first column of the `.xlsx` target as row titles (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_has_row_titles: Option<bool>,
    /// Expand OOXML `<mergeCell>` values across body rows before cropping (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_fill_merged_cells: Option<bool>,
}

impl PasteLinkXlsxFields {
    const fn has_any(&self) -> bool {
        self.xlsx_sheet.is_some()
            || self.xlsx_cell_range.is_some()
            || self.xlsx_table_name.is_some()
            || self.xlsx_defined_name.is_some()
            || self.xlsx_defined_name_scope.is_some()
            || self.xlsx_include_totals_row.is_some()
            || self.xlsx_skip_rows.is_some()
            || self.xlsx_header_rows.is_some()
            || self.xlsx_has_row_titles.is_some()
            || self.xlsx_fill_merged_cells.is_some()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PasteLinkParams {
    /// Destination data sheet identifier.
    #[schemars(length(min = 1))]
    pub target_sheet_id: String,
    /// Direct ImportLinkSpec payload.
    #[schemars(with = "Option<Map<String, Value>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_spec: Option<Value>,
    /// Internal source Data or Result sheet ID.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sheet_id: Option<String>,
    /// Explicit source kind: data, result, analyzable_result, terminal_result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_kind: Option<String>,
    /// Result sheet tab ID or title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    /// Optional source range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_range: Option<CellRangeInput>,
    /// External delimited or `.xlsx` file path.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    /// Shorthand `.xlsx` target & extraction options when linking from an `.xlsx` `source_path`.
    #[serde(flatten)]
    pub xlsx: Box<PasteLinkXlsxFields>,
    /// Upsert basename-only `Source File` / `Source Location` constants on the paired InfoSheet (defaults to true for external links).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_source_constants: Option<bool>,
    /// Column delimiter (`auto`, `,`, `\\t`/`tab`, `;`, or single character).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Decimal separator (`.`, `,`, `dot`, `comma`, `period`, or `auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_separator: Option<String>,
    /// Infer European decimal separator when ambiguous.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize_decimal: Option<bool>,
    /// Optional import filter specification.
    #[schemars(with = "Option<ImportFilterSchema>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Value>,
    /// Optional baseline adjustment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<BaselineInput>,
    /// Optional predicate excluding matching linked rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude_row_predicate: Option<String>,
    /// Custom link identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_id: Option<String>,
    /// Custom provenance note recorded in linked InfoSheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<String>,
    #[serde(flatten)]
    pub placement: PlacementFields,
}

pub(super) fn summarize_link_source(source: &LinkSource) -> String {
    match source {
        LinkSource::Clipboard => String::from("Clipboard paste"),
        LinkSource::InternalSheet { sheet_id, kind, .. } => format!("Link from {kind:?} `{sheet_id}`"),
        LinkSource::ExternalDelimitedFile { path, .. } => format!("Link from `{path}`"),
        LinkSource::ExternalXlsx { path, target, .. } => {
            format!("Link from `{}` · {}", crate::cmd::project::extract_source_label(Some(path), "workbook.xlsx"), target.display_label())
        }
    }
}

fn validate_internal_link_kind(doc: &ProjectDocument, src_id: &SheetId, kind: InternalLinkKind) -> Result<(), EngineError> {
    match doc.sheet_section(src_id) {
        Some(SheetSection::Data) => match kind {
            InternalLinkKind::DataSheet => Ok(()),
            InternalLinkKind::AnalyzableResultSheet | InternalLinkKind::TerminalResultSheet => Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("source sheet `{src_id}` is a Data sheet and cannot use link source kind `{kind:?}`"),
            )
            .with_remediation("Omit `source_kind` or pass `data` when linking from a Data sheet.")),
        },
        Some(SheetSection::Analyses) => match kind {
            InternalLinkKind::DataSheet => Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("source sheet `{src_id}` is a Result sheet and cannot use link source kind `DataSheet`"),
            )
            .with_remediation("Omit `source_kind` or pass `result`, `analyzable_result`, or `terminal_result`.")),
            InternalLinkKind::AnalyzableResultSheet => {
                let res = doc
                    .result_sheet(src_id)
                    .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{src_id}` not found")))?;
                if res.analyzable_data.is_none() {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("result sheet `{src_id}` has no analyzable data table and cannot use `AnalyzableResultSheet`"),
                    )
                    .with_remediation("Use `terminal_result` or omit `source_kind` to link from a result tab."));
                }
                Ok(())
            }
            InternalLinkKind::TerminalResultSheet => Ok(()),
        },
        Some(other) => Err(EngineError::with_code(ErrorCode::BadInput, format!("sheet `{src_id}` in section {other:?} cannot be link source"))),
        None => Err(EngineError::with_code(ErrorCode::NotFound, format!("source sheet `{src_id}` not found"))),
    }
}

pub(super) fn resolve_internal_link_kind(doc: &ProjectDocument, src_id: &SheetId, explicit: Option<&str>) -> Result<InternalLinkKind, EngineError> {
    if let Some(raw) = explicit {
        let norm: String = raw.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
        let kind = match norm.as_str() {
            "data" | "datasheet" => InternalLinkKind::DataSheet,
            "analyzableresult" | "analyzableresultsheet" => InternalLinkKind::AnalyzableResultSheet,
            "terminalresult" | "terminalresultsheet" => InternalLinkKind::TerminalResultSheet,
            "result" | "resultsheet" => {
                let res = doc
                    .result_sheet(src_id)
                    .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{src_id}` not found")))?;
                if res.analyzable_data.is_some() { InternalLinkKind::AnalyzableResultSheet } else { InternalLinkKind::TerminalResultSheet }
            }
            _ => return Err(EngineError::with_code(ErrorCode::BadInput, format!("unknown link source kind `{raw}`"))),
        };
        validate_internal_link_kind(doc, src_id, kind)?;
        return Ok(kind);
    }
    match doc.sheet_section(src_id) {
        Some(SheetSection::Data) => Ok(InternalLinkKind::DataSheet),
        Some(SheetSection::Analyses) => {
            let res =
                doc.result_sheet(src_id).ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{src_id}` not found")))?;
            Ok(if res.analyzable_data.is_some() { InternalLinkKind::AnalyzableResultSheet } else { InternalLinkKind::TerminalResultSheet })
        }
        Some(other) => Err(EngineError::with_code(ErrorCode::BadInput, format!("sheet `{src_id}` in section {other:?} cannot be link source"))),
        None => Err(EngineError::with_code(ErrorCode::NotFound, format!("source sheet `{src_id}` not found"))),
    }
}

pub(super) fn default_full_source_range(
    doc: &ProjectDocument,
    src_id: &SheetId,
    kind: InternalLinkKind,
    tab_id: Option<&str>,
) -> Result<SheetCellRange, EngineError> {
    let resolved = dag::resolve_internal_link_source(doc, src_id, kind, tab_id).ok_or_else(|| {
        let label = match kind {
            InternalLinkKind::DataSheet => "source data sheet",
            InternalLinkKind::AnalyzableResultSheet | InternalLinkKind::TerminalResultSheet => "source result sheet",
        };
        EngineError::with_code(ErrorCode::NotFound, format!("{label} `{src_id}` not found"))
    })?;
    match resolved {
        dag::ResolvedInternalLinkSource::Data { sheet: ds, .. } => {
            let max_r = ds.archetype.row_count().saturating_sub(1);
            let max_c = ds.archetype.column_count().saturating_sub(1);
            let max_s = (0..ds.archetype.column_count()).map(|c| column_subcolumn_count(&ds.archetype, c)).max().unwrap_or(1).saturating_sub(1);
            Ok(SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(max_r, max_c, max_s)))
        }
        dag::ResolvedInternalLinkSource::Result(res) => {
            let tab = select_result_tab(res, tab_id)?;
            let max_r = tab.rows.len().saturating_sub(1);
            let max_c = tab.column_headers.len().max(tab.rows.first().map_or(0, Vec::len)).saturating_sub(1);
            Ok(SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(max_r, max_c, 0)))
        }
    }
}

pub(super) fn build_paste_link_spec(
    doc: &ProjectDocument,
    target_id: &SheetId,
    p: &PasteLinkParams,
    policy: &ExternalPathPolicy,
) -> Result<(ImportLinkSpec, Option<OwnedSourcePayload>), EngineError> {
    let resolved_baseline = resolve_baseline_adjustment(p.baseline.clone())?;
    if let Some(raw_spec) = &p.link_spec {
        for (present, ptr, name) in [
            (p.source_sheet_id.is_some(), "/source_sheet_id", "source_sheet_id"),
            (p.source_kind.is_some(), "/source_kind", "source_kind"),
            (p.tab_id.is_some(), "/tab_id", "tab_id"),
            (p.source_range.is_some(), "/source_range", "source_range"),
            (p.source_path.is_some(), "/source_path", "source_path"),
            (p.xlsx.has_any(), "/xlsx_sheet", "xlsx_*"),
            (p.delimiter.is_some(), "/delimiter", "delimiter"),
            (p.decimal_separator.is_some(), "/decimal_separator", "decimal_separator"),
            (p.normalize_decimal.is_some(), "/normalize_decimal", "normalize_decimal"),
            (p.filter.is_some(), "/filter", "filter"),
            (p.placement.start_row.is_some(), "/start_row", "start_row"),
            (p.placement.start_col.is_some(), "/start_col", "start_col"),
            (p.placement.start_subcol.is_some(), "/start_subcol", "start_subcol"),
            (p.placement.mode.is_some(), "/mode", "mode"),
            (p.placement.skip_contiguous_blanks.is_some(), "/skip_contiguous_blanks", "skip_contiguous_blanks"),
        ] {
            if present {
                return Err(crate::cmd::helpers::bad_input_ptr(ptr, format!("`{name}` cannot be combined with `link_spec`")));
            }
        }
        let mut parsed: ImportLinkSpec = deserialize_strict(raw_spec, "/link_spec").map_err(|mut err| {
            if err.remediation.is_none() {
                err.remediation = Some(String::from("Provide a valid ImportLinkSpec object or omit `link_spec` to use shorthand parameters."));
            }
            err
        })?;
        policy.normalize_stored_link_source(&mut parsed.source)?;
        if let LinkSource::InternalSheet { sheet_id, kind, tab_id, .. } = &mut parsed.source {
            validate_internal_link_kind(doc, sheet_id, *kind)?;
            if *kind == InternalLinkKind::DataSheet && tab_id.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    "/link_spec/source/tab_id",
                    "`tab_id` applies only when linking from a ResultSheet, not a DataSheet",
                ));
            }
            if matches!(kind, InternalLinkKind::AnalyzableResultSheet | InternalLinkKind::TerminalResultSheet)
                && let Some(raw_tab) = tab_id.as_mut()
                && let Some(res) = doc.result_sheet(sheet_id)
            {
                let tab = select_result_tab(res, Some(raw_tab))?;
                *raw_tab = tab.id.clone();
            }
        }
        if p.placement.anchor.is_some() {
            parsed.placement.anchor = p.placement.resolve_anchor();
        }
        if let Some(t) = p.placement.transpose {
            parsed.placement.transpose = t;
        }
        if let Some(prop) = p.placement.propagate_title_header {
            parsed.placement.propagate_title_header = prop;
        }
        if let Some(baseline) = resolved_baseline {
            parsed.filter.baseline = Some(baseline);
        }
        if let Some(ref pred) = p.exclude_row_predicate {
            parsed.filter.exclude_row_predicate = Some(pred.clone());
        }
        let conflicts = curvebook_doc::find_conflicting_sentinels(&parsed.filter.missing_sentinels, &parsed.filter.excluded_sentinels);
        if !conflicts.is_empty() {
            return Err(crate::cmd::helpers::bad_input_ptr(
                "/link_spec/filter/excluded_sentinels",
                format!("conflicting missing and excluded sentinel token(s): {}", conflicts.join(", ")),
            ));
        }
        return Ok((parsed, None));
    }

    let anchor = p.placement.resolve_anchor();
    let transpose = p.placement.transpose.unwrap_or(false);
    let default_prop = transpose && anchor.row == 0;
    let placement = p.placement.to_placement_spec(default_prop)?;
    let mut filter = parse_import_filter_val(p.filter.as_ref())?;
    if let Some(baseline) = resolved_baseline {
        filter.baseline = Some(baseline);
    }
    if let Some(ref pred) = p.exclude_row_predicate {
        filter.exclude_row_predicate = Some(pred.clone());
    }

    let mut preread_payload = None;
    let source = if let Some(src_str) = p.source_sheet_id.as_deref() {
        for (present, ptr, name) in [
            (p.source_path.is_some(), "/source_path", "source_path"),
            (p.xlsx.has_any(), "/xlsx_sheet", "xlsx_*"),
            (p.delimiter.is_some(), "/delimiter", "delimiter"),
            (p.decimal_separator.is_some(), "/decimal_separator", "decimal_separator"),
            (p.normalize_decimal.is_some(), "/normalize_decimal", "normalize_decimal"),
            (p.record_source_constants == Some(true), "/record_source_constants", "record_source_constants"),
        ] {
            if present {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    ptr,
                    format!("`{name}` is not applicable when linking from internal `source_sheet_id`"),
                ));
            }
        }
        let src_id = parse_sheet_id(src_str)?;
        if &src_id == target_id {
            return Err(EngineError::with_code(ErrorCode::CycleDetected, format!("self-link on `{target_id}` would create a DAG cycle"))
                .with_remediation("Link from a different upstream data or result sheet."));
        }
        let kind = resolve_internal_link_kind(doc, &src_id, p.source_kind.as_deref())?;
        if kind == InternalLinkKind::DataSheet && p.tab_id.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/tab_id", "`tab_id` applies only when linking from a ResultSheet, not a DataSheet"));
        }
        let tab_id = match p.tab_id.as_deref() {
            Some(raw_tab) if matches!(kind, InternalLinkKind::AnalyzableResultSheet | InternalLinkKind::TerminalResultSheet) => {
                let res = doc
                    .result_sheet(&src_id)
                    .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("source result sheet `{src_id}` not found")))?;
                let tab = select_result_tab(res, Some(raw_tab))?;
                Some(tab.id.clone())
            }
            _ => p.tab_id.clone(),
        };
        let range = match &p.source_range {
            Some(r) => r.resolve()?,
            None => default_full_source_range(doc, &src_id, kind, tab_id.as_deref())?,
        };
        LinkSource::InternalSheet { sheet_id: src_id, kind, tab_id, range }
    } else if let Some(path) = p.source_path.as_deref() {
        for (present, ptr, name) in [
            (p.source_kind.is_some(), "/source_kind", "source_kind"),
            (p.tab_id.is_some(), "/tab_id", "tab_id"),
            (p.source_range.is_some(), "/source_range", "source_range"),
        ] {
            if present {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    ptr,
                    format!("`{name}` applies only to internal `source_sheet_id` links, not external `source_path`"),
                ));
            }
        }
        let is_xlsx = path.to_ascii_lowercase().ends_with(".xlsx")
            || p.xlsx.xlsx_sheet.is_some()
            || p.xlsx.xlsx_cell_range.is_some()
            || p.xlsx.xlsx_table_name.is_some()
            || p.xlsx.xlsx_defined_name.is_some();
        if is_xlsx {
            for (present, ptr, name) in [
                (p.delimiter.is_some(), "/delimiter", "delimiter"),
                (p.decimal_separator.is_some(), "/decimal_separator", "decimal_separator"),
                (p.normalize_decimal.is_some(), "/normalize_decimal", "normalize_decimal"),
            ] {
                if present {
                    return Err(crate::cmd::helpers::bad_input_ptr(
                        ptr,
                        format!("`{name}` applies only to delimited CSV/TSV links, not `.xlsx` links"),
                    ));
                }
            }
            let selector_count = usize::from(p.xlsx.xlsx_table_name.is_some())
                + usize::from(p.xlsx.xlsx_defined_name.is_some())
                + usize::from(p.xlsx.xlsx_sheet.is_some());
            if selector_count > 1 {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    "specify at most one of `xlsx_table_name`, `xlsx_defined_name`, or `xlsx_sheet`",
                ));
            }
            if p.xlsx.xlsx_table_name.is_some() {
                if p.xlsx.xlsx_cell_range.is_some() {
                    return Err(crate::cmd::helpers::bad_input_ptr(
                        "/xlsx_cell_range",
                        "`xlsx_cell_range` cannot be combined with `xlsx_table_name`",
                    ));
                }
                if p.xlsx.xlsx_defined_name_scope.is_some() {
                    return Err(crate::cmd::helpers::bad_input_ptr(
                        "/xlsx_defined_name_scope",
                        "`xlsx_defined_name_scope` requires `xlsx_defined_name`",
                    ));
                }
            } else if p.xlsx.xlsx_defined_name.is_some() {
                if p.xlsx.xlsx_cell_range.is_some() {
                    return Err(crate::cmd::helpers::bad_input_ptr(
                        "/xlsx_cell_range",
                        "`xlsx_cell_range` cannot be combined with `xlsx_defined_name`",
                    ));
                }
                if p.xlsx.xlsx_include_totals_row.is_some() {
                    return Err(crate::cmd::helpers::bad_input_ptr(
                        "/xlsx_include_totals_row",
                        "`xlsx_include_totals_row` requires `xlsx_table_name`",
                    ));
                }
            } else {
                if p.xlsx.xlsx_include_totals_row.is_some() {
                    return Err(crate::cmd::helpers::bad_input_ptr(
                        "/xlsx_include_totals_row",
                        "`xlsx_include_totals_row` requires `xlsx_table_name`",
                    ));
                }
                if p.xlsx.xlsx_defined_name_scope.is_some() {
                    return Err(crate::cmd::helpers::bad_input_ptr(
                        "/xlsx_defined_name_scope",
                        "`xlsx_defined_name_scope` requires `xlsx_defined_name`",
                    ));
                }
            }
            let bytes = policy.read_binary_file(path, "linked workbook", MAX_ARCHIVE_FILE_BYTES)?;
            let source_digest = super::provenance::short_sha256_hex(&bytes);
            let target = if let Some(ref table_name) = p.xlsx.xlsx_table_name {
                XlsxLinkTarget::Table {
                    table_name: table_name.trim().to_owned(),
                    include_totals_row: p.xlsx.xlsx_include_totals_row.unwrap_or(false),
                }
            } else if let Some(ref name) = p.xlsx.xlsx_defined_name {
                XlsxLinkTarget::DefinedName { name: name.trim().to_owned(), scope_sheet: p.xlsx.xlsx_defined_name_scope.clone() }
            } else {
                let sheet_name = match p.xlsx.xlsx_sheet.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(name) => name.to_owned(),
                    None => list_xlsx_sheets(&bytes)?
                        .into_iter()
                        .next()
                        .map(|s| s.name)
                        .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "workbook contains no worksheets"))?,
                };
                XlsxLinkTarget::WorksheetRange {
                    sheet_name,
                    cell_range: p.xlsx.xlsx_cell_range.as_ref().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
                }
            };
            let skip_rows = p.xlsx.xlsx_skip_rows.unwrap_or(0);
            let header_rows = p.xlsx.xlsx_header_rows.unwrap_or(1);
            let has_row_titles = p.xlsx.xlsx_has_row_titles.unwrap_or(false);
            let fill_merged_cells = p.xlsx.xlsx_fill_merged_cells.unwrap_or(false);
            let mut src = LinkSource::ExternalXlsx {
                path: path.to_owned(),
                relative_path: None,
                target,
                skip_rows,
                header_rows,
                has_row_titles,
                fill_merged_cells,
            };
            let grid = Box::new(extract_complete_workbook_source(&bytes, &src)?);
            policy.normalize_stored_link_source(&mut src)?;
            preread_payload = Some(OwnedSourcePayload::Workbook { grid, source_digest });
            src
        } else {
            if p.xlsx.has_any() {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    "/source_path",
                    "`xlsx_*` parameters apply only to `.xlsx` workbook links, not delimited CSV/TSV files",
                ));
            }
            let raw_bytes = policy.read_binary_file(path, "external link file", MAX_CSV_FILE_BYTES)?;
            let source_digest = super::provenance::short_sha256_hex(&raw_bytes);
            let preview_text = curvebook_format::decode_delimited_text_bytes(&raw_bytes, "external link file")?;
            let delimiter = resolve_delimiter(p.delimiter.as_deref(), p.decimal_separator.as_deref(), &preview_text)?;
            let decimal_separator =
                resolve_decimal_char(p.decimal_separator.as_deref(), p.normalize_decimal.unwrap_or(false), &preview_text, delimiter)?;
            let mut src = LinkSource::ExternalDelimitedFile { path: path.to_owned(), relative_path: None, delimiter, decimal_separator };
            policy.normalize_stored_link_source(&mut src)?;
            // Keep the validated text as the initial payload so the file is read only once.
            preread_payload = Some(OwnedSourcePayload::Delimited { text: preview_text, delimiter, decimal_separator, source_digest });
            src
        }
    } else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.pasteLink requires `link_spec`, `source_sheet_id`, or `source_path`")
            .with_remediation("Specify an internal `source_sheet_id` or an external `source_path`."));
    };

    Ok((ImportLinkSpec { source, filter, placement }, preread_payload))
}

pub(crate) fn exec_paste_link(ctx: &mut Ctx<'_>, p: PasteLinkParams) -> Result<CommandOutcome, EngineError> {
    let target_id = parse_sheet_id(&p.target_sheet_id)?;
    let policy = ctx.session.path_policy.clone();
    let project_dir = ctx.session.file_path().and_then(|fp| fp.parent()).map(std::path::Path::to_path_buf);
    let session = &mut *ctx.session;
    let doc = &mut session.doc;

    let (info_id, existing_rows_before) = {
        let target_ds = require_data_sheet(doc, &target_id)?;
        ensure_sheet_not_frozen(target_ds)?;
        (target_ds.info_sheet_id.clone(), target_ds.archetype.row_count())
    };
    let before_active = snapshot_active_series_lengths(doc, &target_id);

    let (mut spec, preread_payload) = build_paste_link_spec(doc, &target_id, &p, &policy)?;
    if let Some(proj_dir) = project_dir.as_deref()
        && let Some(norm_path) = spec.source.external_path().map(str::to_owned)
        && let Some(rel_slot) = spec.source.external_relative_path_mut()
    {
        *rel_slot = super::provenance::compute_project_relative_link_path(proj_dir, std::path::Path::new(&norm_path));
    }
    if matches!(spec.source, LinkSource::ExternalXlsx { header_rows, .. } if header_rows > 0) && p.placement.propagate_title_header.is_none() {
        spec.placement.propagate_title_header = true;
    }
    let payload = match preread_payload {
        Some(payload) => payload,
        None => resolve_initial_link_source_payload(doc, &spec.source, &policy)?
            .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "table.pasteLink requires an internal sheet or external file source"))?,
    };
    let (target_idx, info_idx) = locate_target_and_info_indices(doc, &target_id, info_id.as_ref())?;
    let prev_ds = doc.data_sheets.get(target_idx).cloned();

    let existing_link_ids: HashSet<String> = prev_ds.as_ref().map(|d| d.linked_regions.iter().map(|r| r.id.clone()).collect()).unwrap_or_default();
    let link_id = if let Some(raw_id) = p.link_id {
        let trimmed = raw_id.trim();
        if trimmed.is_empty() {
            return Err(EngineError::with_code(ErrorCode::BadInput, "`link_id` must not be empty"));
        }
        if existing_link_ids.contains(trimmed) {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("live linked region `{trimmed}` already exists on `{}`", target_id.as_str()),
            ));
        }
        trimmed.to_owned()
    } else {
        let mut seq = prev_ds.as_ref().map_or(1, |d| d.linked_regions.len().saturating_add(1));
        loop {
            let candidate = format!("link-{}-{seq}", target_id.as_str());
            if !existing_link_ids.contains(&candidate) {
                break candidate;
            }
            seq = seq.saturating_add(1);
        }
    };
    let provenance_summary = p.provenance.unwrap_or_else(|| summarize_link_source(&spec.source));
    let opts = ImportPipelineOptions {
        baseline: spec.filter.baseline,
        exclude_coords: Vec::new(),
        exclude_row_predicate: spec.filter.exclude_row_predicate.clone(),
        link_id: Some(link_id),
        provenance_summary: Some(provenance_summary),
        ..ImportPipelineOptions::default()
    };

    // `Session::execute` rolls back the full document on any error (`CB-1648`).
    let preselected = PreselectedCells::capture(doc, &target_id);
    let pre_insert_entry_orders = (spec.placement.mode == PlacementMode::InsertRows && spec.placement.anchor.row < existing_rows_before)
        .then(|| super::super::sort_rows::capture_mv_entry_order_snapshot(doc, &target_id, 1));
    let report = apply_pipeline_with_split_info(doc, target_idx, info_idx, &spec, &payload, &opts)?;
    if let Some(old_ds) = prev_ds.as_ref()
        && report.rows_placed > 0
        && report.cols_placed > 0
    {
        ensure_range_outside_linked_regions(old_ds, report.target_range, "paste-link over")?;
        if matches!(spec.placement.mode, PlacementMode::InsertRows) {
            let shift_span = SheetCellRange::new(
                CellCoord::new(spec.placement.anchor.row, report.target_range.start.col, report.target_range.start.subcol),
                CellCoord::new(usize::MAX, report.target_range.end.col, report.target_range.end.subcol),
            );
            ensure_range_outside_linked_regions(old_ds, shift_span, "insert linked rows into")?;
            ensure_insert_rows_does_not_split_linked_regions(old_ds, spec.placement.anchor.row)?;
            if spec.placement.anchor.row < existing_rows_before {
                validate_outbound_live_links_on_insert_rows(doc, &target_id, spec.placement.anchor.row)?;
            }
        }
    }
    if let (Some(old_ds), Some(new_ds)) = (prev_ds.as_ref(), doc.data_sheets.get(target_idx)) {
        ensure_mv_edit_preserves_calculated(old_ds, new_ds, report.cols_placed, report.target_range)?;
        if let Some(conflict_detail) = dag::find_linked_mv_header_conflict(doc, old_ds, new_ds) {
            return Err(EngineError::with_code(ErrorCode::Conflict, conflict_detail)
                .with_remediation("Disable `propagate_title_header` or adjust calculated variable formulas before linking headers."));
        }
    }
    validate_project_cell_budget(doc)?;
    let _ = dag::topological_order(doc)?;

    let record_source_constants = p.record_source_constants.unwrap_or(spec.source.is_external());
    let (payload_digest, payload_resolved_range) = match &payload {
        OwnedSourcePayload::Delimited { source_digest, .. } => (Some(source_digest.clone()), None),
        OwnedSourcePayload::Workbook { source_digest, grid } => (Some(source_digest.clone()), Some(grid.resolved_range.clone())),
        OwnedSourcePayload::Data { .. } | OwnedSourcePayload::Result(_) => (None, None),
    };
    if let Some(ds) = doc.data_sheets.get_mut(target_idx)
        && let Some(reg) = ds.linked_regions.last_mut()
    {
        if let Some(ref digest) = payload_digest {
            reg.source_digest = Some(digest.clone());
        }
        reg.record_source_constants = record_source_constants;
    }
    if record_source_constants
        && spec.source.is_external()
        && let Some(idx) = info_idx
        && let Some(info) = doc.info_sheets.get_mut(idx)
    {
        super::provenance::upsert_external_source_info_constants(info, &spec.source, None, payload_resolved_range.as_deref());
    }

    let mut extra_warnings = report.warnings;
    if spec.placement.mode == PlacementMode::InsertRows && spec.placement.anchor.row < existing_rows_before && report.rows_placed > 0 {
        if let Some(snap) = pre_insert_entry_orders {
            let _ = super::super::sort_rows::apply_mv_entry_order_snapshot(doc, &target_id, snap);
        }
        extra_warnings.extend(remap_after_insert_rows(doc, &target_id, spec.placement.anchor.row, report.rows_placed, existing_rows_before)?);
    } else if spec.placement.mode == PlacementMode::AppendRows {
        let appended_rows = doc.data_sheets.get(target_idx).map_or(0, |d| d.archetype.row_count()).saturating_sub(existing_rows_before);
        if appended_rows > 0 {
            extra_warnings.extend(remap_after_insert_rows(doc, &target_id, existing_rows_before, appended_rows, existing_rows_before)?);
        }
    }
    if let Some(old_ds) = prev_ds.as_ref() {
        let old_cols = old_ds.archetype.column_count();
        let new_cols = doc.data_sheets.get(target_idx).map_or(old_cols, |d| d.archetype.column_count());
        if new_cols > old_cols {
            let source_meta = SourceRemapMeta::from_data_sheet(old_ds);
            extra_warnings.extend(remap_dependents_on_append_columns(doc, &target_id, old_ds.kind(), old_cols, new_cols, &source_meta));
            if spec.placement.mode == PlacementMode::AppendColumns {
                super::super::structure::extend_matching_graph_series(doc, &target_id, old_cols, new_cols, None);
            }
        }
    }

    PreselectedCells::follow_size_change(preselected, doc, &target_id);
    let mut dirty_seeds = vec![target_id.clone()];
    if info_idx.is_some()
        && let Some(ref iid) = info_id
    {
        dirty_seeds.push(iid.clone());
    }
    let (recalc, mut link_warnings) =
        recalculate_dirty_with_links_and_warnings(doc, &dirty_seeds, None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;
    link_warnings.extend(extra_warnings);
    prune_shortened_series_overrides(doc, &target_id, &before_active);
    let failed_count = recalc.failed_result_sheets.len();
    let failed_json = recalc.failed_json();
    let msg = match recalc.failure_note() {
        Some(note) => {
            link_warnings.push(format!("dependent result sheet(s) failed during pasteLink: {}", note.trim()));
            format!("created live linked region{note}")
        }
        None => String::from("created live linked region"),
    };
    let mut outcome = CommandOutcome::mutated(
        "table.pasteLink",
        msg,
        json!({
            "target_sheet_id": target_id.as_str(),
            "rows_placed": report.rows_placed,
            "cols_placed": report.cols_placed,
            "target_range": &report.target_range,
            "linked_regions": doc.data_sheet(&target_id).map_or(0, |d| d.linked_regions.len()),
            "recalculated_sheets": recalc.recalculated_sheets,
            "refreshed_links": recalc.refreshed_links,
            "failed_count": failed_count,
            "failed_result_sheets": failed_json,
        }),
    );
    if let Some(path) = spec.source.external_path() {
        let _ = ctx.session.authorize_external_link_path(std::path::Path::new(path))?;
    }
    if let OwnedSourcePayload::Workbook { grid, .. } = &payload {
        link_warnings.extend(workbook_warnings(grid));
    }
    outcome.warnings = link_warnings;
    Ok(outcome)
}

#[cfg(test)]
mod f36_f41_tests {
    use curvebook_doc::{EmbeddedTableStyle, GraphAnnotation, LayoutItem, RectPt, SheetId};
    use serde_json::json;

    use crate::Session;

    #[test]
    fn f36_set_cell_fast_path_bails_and_undo_restores_embedded_and_live_table_selected_rows() {
        let mut s = Session::new();
        s.execute(
            "table.importCsv",
            json!({ "sheet_id": "mv", "archetype": "multiple_variables", "csv": "Grp,Cov,Y\nA,1,10\nA,2,12\nA,3,14\nB,1,30\nB,2,33\nB,3,36\n" }),
        )
        .unwrap();
        s.execute(
            "stats.run",
            json!({ "sheet_id": "r1", "source_sheet_id": "mv", "kind": "ancova", "group_column": 0, "covariate_columns": [1], "response_column": 2 }),
        )
        .unwrap();
        s.execute("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "mv", "kind": "multiple_variables" })).unwrap();
        s.execute("layout.create", json!({ "sheet_id": "l1", "title": "L1" })).unwrap();
        let tab_id = s
            .document()
            .result_sheet(&SheetId::new("r1"))
            .unwrap()
            .tabs
            .iter()
            .find(|t| t.row_labels == ["A", "B"])
            .expect("adjusted means tab with [A, B]")
            .id
            .clone();
        let b_row = 1_usize;

        let mut doc = s.document().clone();
        doc.graph_sheet_mut(&SheetId::new("g1")).unwrap().spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("r1"),
            tab_id: Some(tab_id.clone()),
            bounds_pt: RectPt::new(10.0, 10.0, 120.0, 60.0),
            selected_rows: Some(vec![b_row]),
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        });
        doc.layout_sheet_mut(&SheetId::new("l1")).unwrap().spec.items.push(LayoutItem::LiveTable {
            id: String::from("lt-1"),
            source_sheet_id: SheetId::new("r1"),
            tab_id: Some(tab_id.clone()),
            bounds_pt: RectPt::new(10.0, 10.0, 120.0, 60.0),
            selected_rows: Some(vec![b_row]),
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        });
        let mut s = Session::from_document(doc);

        // Flip EntryOrder from [A, B] -> [B, A] via table.setCell (would take SingleCellDelta without F36).
        s.execute("table.setCell", json!({ "sheet_id": "mv", "row": 0, "col": 0, "value": "B" })).unwrap();
        let g_rows = |sess: &Session| -> Vec<usize> {
            let GraphAnnotation::EmbeddedResultTable { selected_rows: Some(r), .. } =
                &sess.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.annotations[0]
            else {
                panic!("expected EmbeddedResultTable");
            };
            r.clone()
        };
        let l_rows = |sess: &Session| -> Vec<usize> {
            let LayoutItem::LiveTable { selected_rows: Some(r), .. } = &sess.document().layout_sheet(&SheetId::new("l1")).unwrap().spec.items[0]
            else {
                panic!("expected LiveTable");
            };
            r.clone()
        };
        let b_row_after = s
            .document()
            .result_sheet(&SheetId::new("r1"))
            .unwrap()
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .unwrap()
            .row_labels
            .iter()
            .position(|l| l == "B")
            .unwrap();
        assert_ne!(b_row_after, b_row, "row `B` index must actually move on EntryOrder flip");
        assert_eq!(g_rows(&s), vec![b_row_after]);
        assert_eq!(l_rows(&s), vec![b_row_after]);

        // Undo must restore both selected_rows back to original `b_row`!
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(g_rows(&s), vec![b_row], "undo must restore EmbeddedResultTable::selected_rows");
        assert_eq!(l_rows(&s), vec![b_row], "undo must restore LiveTable::selected_rows");
    }

    #[test]
    fn f41_paste_overwrite_append_multi_subcol_and_paste_link_lock_multiple_row_t_tests() {
        // 1. Overwrite expanding 4 -> 6 cols locks unselected MultipleRowTTests to [0, 1, 2, 3].
        let mut s = Session::new();
        s.execute("table.importCsv", json!({ "sheet_id": "c4", "archetype": "column", "csv": "C1,C2,D1,D2\n1,2,10,11\n2,3,11,12\n3,4,12,13\n" }))
            .unwrap();
        s.execute("stats.run", json!({ "sheet_id": "mr", "source_sheet_id": "c4", "kind": "multiple_row_t_tests" })).unwrap();
        s.execute(
            "table.paste",
            json!({ "sheet_id": "c4", "rows": [[1.0, 2.0, 10.0, 11.0, 50.0, 51.0], [2.0, 3.0, 11.0, 12.0, 52.0, 53.0], [3.0, 4.0, 12.0, 13.0, 54.0, 55.0]] }),
        )
        .unwrap();
        assert_eq!(s.document().result_sheet(&SheetId::new("mr")).unwrap().analysis.selected_data_sets, vec![0, 1, 2, 3]);

        // 2. AppendColumns >= 2 cols on a multi-subcolumn Grouped table preserves LiveTable::selected_cols.
        let mut sg = Session::new();
        sg.execute("sheet.createData", json!({ "sheet_id": "g2", "kind": "grouped", "cols": 2, "rows": 2, "replicates": 2 })).unwrap();
        sg.execute("layout.create", json!({ "sheet_id": "lg", "title": "LG" })).unwrap();
        let mut docg = sg.document().clone();
        docg.layout_sheet_mut(&SheetId::new("lg")).unwrap().spec.items.push(LayoutItem::LiveTable {
            id: String::from("lt-g"),
            source_sheet_id: SheetId::new("g2"),
            tab_id: None,
            bounds_pt: RectPt::new(10.0, 10.0, 120.0, 60.0),
            selected_rows: None,
            selected_cols: Some(vec![2, 3]),
            style: EmbeddedTableStyle::default(),
        });
        let mut sg = Session::from_document(docg);
        sg.execute("table.paste", json!({ "sheet_id": "g2", "mode": "append_columns", "rows": [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]] }))
            .unwrap();
        let LayoutItem::LiveTable { selected_cols: Some(cols), .. } = &sg.document().layout_sheet(&SheetId::new("lg")).unwrap().spec.items[0] else {
            panic!("expected LiveTable");
        };
        assert_eq!(cols, &vec![2, 3], "multi-col AppendColumns must preserve multi-subcol LiveTable::selected_cols");

        // 3. pasteLink expanding columns locks unselected MultipleRowTTests and live-link refresh expansion locks too.
        let mut sl = Session::new();
        sl.execute("table.importCsv", json!({ "sheet_id": "src", "archetype": "column", "csv": "E1,E2\n50,51\n52,53\n54,55\n" })).unwrap();
        sl.execute("table.importCsv", json!({ "sheet_id": "dst", "archetype": "column", "csv": "C1,C2,D1,D2\n1,2,10,11\n2,3,11,12\n3,4,12,13\n" }))
            .unwrap();
        sl.execute("stats.run", json!({ "sheet_id": "mr-l", "source_sheet_id": "dst", "kind": "multiple_row_t_tests" })).unwrap();
        sl.execute("table.pasteLink", json!({ "source_sheet_id": "src", "target_sheet_id": "dst", "mode": "append_columns" })).unwrap();
        assert_eq!(sl.document().result_sheet(&SheetId::new("mr-l")).unwrap().analysis.selected_data_sets, vec![0, 1, 2, 3]);

        // 4. Live-link refresh growing target columns (unstacked MV link) locks unselected MultipleRowTTests on recalc.
        let mut sr = Session::new();
        sr.execute(
            "table.importCsv",
            json!({
                "sheet_id": "src2",
                "archetype": "multiple_variables",
                "csv": "Grp,Val\nC1,1\nC1,2\nC1,3\nC1,4\nC2,2\nC2,3\nC2,4\nC2,5\nD1,10\nD1,11\nD1,12\nD2,11\nD2,12\nD2,13\n"
            }),
        )
        .unwrap();
        sr.execute("sheet.createData", json!({ "sheet_id": "dst2", "kind": "column", "cols": 4, "rows": 4 })).unwrap();
        sr.execute(
            "table.pasteLink",
            json!({
                "source_sheet_id": "src2",
                "target_sheet_id": "dst2",
                "filter": { "unstack_group_column": 0 }
            }),
        )
        .unwrap();
        sr.execute("stats.run", json!({ "sheet_id": "mr-r", "source_sheet_id": "dst2", "kind": "multiple_row_t_tests" })).unwrap();
        // Reassign two existing rows within the linked source range to new groups E1 and E2 -> dst2 widens 4 -> 6 cols on refresh.
        sr.execute(
            "table.setCells",
            json!({ "sheet_id": "src2", "edits": [{ "row": 3, "col": 0, "value": "E1" }, { "row": 7, "col": 0, "value": "E2" }] }),
        )
        .unwrap();
        assert_eq!(sr.document().data_sheet(&SheetId::new("dst2")).unwrap().archetype.column_count(), 6);
        assert_eq!(sr.document().result_sheet(&SheetId::new("mr-r")).unwrap().analysis.selected_data_sets, vec![0, 1, 2, 3]);
    }

    #[test]
    fn f66_paste_link_insert_rows_pins_mv_entry_order() {
        use curvebook_doc::{LevelOrderKind, TableArchetype};

        let mut s = Session::new();
        s.execute("table.importCsv", json!({ "sheet_id": "src", "archetype": "multiple_variables", "csv": "Treatment,Y\nDrug,25\n" })).unwrap();
        s.execute(
            "table.importCsv",
            json!({ "sheet_id": "dst", "archetype": "multiple_variables", "csv": "Treatment,Y\nControl,10\nDrug,20\nControl,12\nDrug,22\n" }),
        )
        .unwrap();
        s.execute("table.pasteLink", json!({ "source_sheet_id": "src", "target_sheet_id": "dst", "mode": "insert_rows", "start_row": 0 })).unwrap();
        let TableArchetype::MultipleVariables(mv) = &s.document().data_sheet(&SheetId::new("dst")).unwrap().archetype else {
            panic!("expected MV");
        };
        assert_eq!(mv.variables[0].level_order.order, LevelOrderKind::Explicit(vec![String::from("Control"), String::from("Drug")]));
    }

    #[test]
    fn f63_paste_link_append_rows_guards_last_row_anchor() {
        use crate::ErrorCode;

        let mut s = Session::new();
        s.execute("table.importCsv", json!({ "sheet_id": "src", "archetype": "column", "csv": "A\n999\n" })).unwrap();
        s.execute("table.importCsv", json!({ "sheet_id": "dst", "archetype": "column", "csv": "A\n10\n50\n100\n" })).unwrap();
        s.execute(
            "transform.run",
            json!({ "sheet_id": "n1", "source_sheet_id": "dst", "kind": "normalize", "zero_anchor": "first_row", "hundred_anchor": "last_row" }),
        )
        .unwrap();
        let err = s.execute("table.pasteLink", json!({ "source_sheet_id": "src", "target_sheet_id": "dst", "mode": "append_rows" })).unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict, "pasteLink AppendRows must reject shifting LastRow anchor: {err:?}");
    }
}

// ---------------------------------------------------------------------------
// 14. table.importCsv
// ---------------------------------------------------------------------------
