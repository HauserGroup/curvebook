//! `table.relinkSource` command handler: update an external linked region's file path and/or
//! `.xlsx` target, authorize the new path, refresh atomically, and recalculate downstream sheets.

use std::path::Path;

use curvebook_doc::{LinkSource, PlacementMode, XlsxLinkTarget};
use curvebook_format::{MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES};
use curvebook_transform::{ImportPipelineOptions, ImportSourcePayload, apply_import_link_pipeline};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::super::convert::{PreselectedCells, SourceRemapMeta, remap_dependents_on_append_columns};
use crate::cmd::Ctx;
use crate::cmd::helpers::{
    ensure_sheet_not_frozen, parse_sheet_id, prune_shortened_series_overrides, require_data_sheet, snapshot_active_series_lengths,
};
use crate::cmd::project::{extract_source_label, recalculate_dirty_with_links_and_warnings};
use crate::cmd::table::{resolve_decimal_char, resolve_delimiter, validate_project_cell_budget};
use crate::{CommandOutcome, EngineError, ErrorCode, dag};

use super::provenance::{compute_project_relative_link_path, short_sha256_hex, upsert_external_source_info_constants};
use super::workbook_source::{extract_complete_workbook_source, workbook_payload, workbook_warnings};

/// JSON-schema mirror of [`XlsxLinkTarget`] for `table.relinkSource`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum XlsxLinkTargetInput {
    /// Whole worksheet or explicit A1 rectangle.
    WorksheetRange {
        sheet_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cell_range: Option<String>,
    },
    /// OOXML structured Table (`xl/tables/table*.xml`).
    Table {
        table_name: String,
        #[serde(default)]
        include_totals_row: bool,
    },
    /// Single-area workbook `<definedName>`.
    DefinedName {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope_sheet: Option<String>,
    },
}

impl XlsxLinkTargetInput {
    fn into_doc(self) -> XlsxLinkTarget {
        match self {
            Self::WorksheetRange { sheet_name, cell_range } => XlsxLinkTarget::WorksheetRange { sheet_name, cell_range },
            Self::Table { table_name, include_totals_row } => XlsxLinkTarget::Table { table_name, include_totals_row },
            Self::DefinedName { name, scope_sheet } => XlsxLinkTarget::DefinedName { name, scope_sheet },
        }
    }
}

/// Parameters for `table.relinkSource`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelinkSourceParams {
    /// Target data sheet identifier owning the external linked region.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Identifier of the external linked region on `sheet_id` to update.
    #[schemars(length(min = 1))]
    pub region_id: String,
    /// Optional replacement filesystem path to the external `.xlsx` or delimited file (keeps current path when omitted).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Optional replacement `.xlsx` target object (`worksheet_range`, `table`, or `defined_name`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_target: Option<XlsxLinkTargetInput>,
    /// Shorthand replacement `.xlsx` worksheet name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_sheet: Option<String>,
    /// Shorthand replacement `.xlsx` A1 cell range (paired with `xlsx_sheet`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_cell_range: Option<String>,
    /// Shorthand replacement `.xlsx` structured Table name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_table_name: Option<String>,
    /// Shorthand replacement `.xlsx` workbook defined name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_defined_name: Option<String>,
    /// Worksheet that owns `xlsx_defined_name` (needed when several worksheets define the same name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_defined_name_scope: Option<String>,
    /// Include trailing totals row when relinking to an Excel Table (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_include_totals_row: Option<bool>,
    /// Optional delimiter override when relinking an external delimited file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Optional decimal separator override when relinking an external delimited file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_separator: Option<String>,
    /// Optional override controlling whether `Source File` / `Source Location` constants are updated on the paired InfoSheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_source_constants: Option<bool>,
}

fn resolve_shorthand_xlsx_target(p: &RelinkSourceParams, existing_target: Option<&XlsxLinkTarget>) -> Result<Option<XlsxLinkTarget>, EngineError> {
    let has_ws_shorthand = p.xlsx_sheet.is_some() || p.xlsx_cell_range.is_some();
    let has_any_shorthand = p.xlsx_table_name.is_some()
        || p.xlsx_defined_name.is_some()
        || has_ws_shorthand
        || p.xlsx_defined_name_scope.is_some()
        || p.xlsx_include_totals_row.is_some();
    if p.xlsx_target.is_some() && has_any_shorthand {
        return Err(EngineError::with_code(ErrorCode::BadInput, "cannot combine `xlsx_target` with shorthand `xlsx_*` target parameters"));
    }
    if let Some(ref target) = p.xlsx_target {
        return Ok(Some(target.clone().into_doc()));
    }
    let count = usize::from(p.xlsx_table_name.is_some()) + usize::from(p.xlsx_defined_name.is_some()) + usize::from(has_ws_shorthand);
    if count > 1 {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "specify at most one of `xlsx_target`, `xlsx_table_name`, `xlsx_defined_name`, or `xlsx_sheet`/`xlsx_cell_range`",
        ));
    }
    if p.xlsx_defined_name_scope.is_some() && p.xlsx_defined_name.is_none() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "`xlsx_defined_name_scope` requires `xlsx_defined_name`"));
    }
    if p.xlsx_include_totals_row.is_some() && p.xlsx_table_name.is_none() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "`xlsx_include_totals_row` requires `xlsx_table_name`"));
    }
    if let Some(ref table_name) = p.xlsx_table_name {
        return Ok(Some(XlsxLinkTarget::Table {
            table_name: table_name.trim().to_owned(),
            include_totals_row: p.xlsx_include_totals_row.unwrap_or(false),
        }));
    }
    if let Some(ref name) = p.xlsx_defined_name {
        return Ok(Some(XlsxLinkTarget::DefinedName { name: name.trim().to_owned(), scope_sheet: p.xlsx_defined_name_scope.clone() }));
    }
    if let Some(ref sheet_name) = p.xlsx_sheet {
        return Ok(Some(XlsxLinkTarget::WorksheetRange {
            sheet_name: sheet_name.trim().to_owned(),
            cell_range: p.xlsx_cell_range.as_ref().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
        }));
    }
    if let Some(ref raw_range) = p.xlsx_cell_range {
        let trimmed = raw_range.trim();
        let cell_range = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        if let Some(XlsxLinkTarget::WorksheetRange { sheet_name, .. }) = existing_target {
            return Ok(Some(XlsxLinkTarget::WorksheetRange { sheet_name: sheet_name.clone(), cell_range }));
        }
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "`xlsx_cell_range` requires `xlsx_sheet` unless the existing link already targets a worksheet range",
        ));
    }
    Ok(None)
}

pub(crate) fn exec_relink_source(ctx: &mut Ctx<'_>, p: RelinkSourceParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&p.sheet_id)?;
    let policy = ctx.session.path_policy.clone();
    let project_dir = ctx.session.file_path().and_then(|fp| fp.parent()).map(Path::to_path_buf);
    let session = &mut *ctx.session;
    let doc = &mut session.doc;

    let ds_idx = doc
        .data_sheets
        .iter()
        .position(|d| d.id == sheet_id)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{sheet_id}` not found")))?;
    let (reg_idx, old_region, info_id) = {
        let ds = require_data_sheet(doc, &sheet_id)?;
        ensure_sheet_not_frozen(ds)?;
        let idx = ds
            .linked_regions
            .iter()
            .position(|r| r.id == p.region_id)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("linked region `{}` not found on `{sheet_id}`", p.region_id)))?;
        let Some(reg) = ds.linked_regions.get(idx) else {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("linked region `{}` not found", p.region_id)));
        };
        if !reg.spec.source.is_external() {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("linked region `{}` on `{sheet_id}` is not an external file link", p.region_id),
            )
            .with_remediation("Only external CSV/TSV or .xlsx links can be relinked with `table.relinkSource`."));
        }
        (idx, reg.clone(), ds.info_sheet_id.clone())
    };
    let before_active = snapshot_active_series_lengths(doc, &sheet_id);

    let mut new_spec = old_region.spec.clone();
    let existing_xlsx_target = match &old_region.spec.source {
        LinkSource::ExternalXlsx { target, .. } => Some(target),
        _ => None,
    };
    let replacement_target = resolve_shorthand_xlsx_target(&p, existing_xlsx_target)?;
    match &mut new_spec.source {
        LinkSource::ExternalXlsx { path, target, .. } => {
            if p.delimiter.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    "/delimiter",
                    "`delimiter` applies only to delimited CSV/TSV linked regions, not `.xlsx` links",
                ));
            }
            if p.decimal_separator.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    "/decimal_separator",
                    "`decimal_separator` applies only to delimited CSV/TSV linked regions, not `.xlsx` links",
                ));
            }
            if let Some(ref next_path) = p.path {
                *path = next_path.clone();
            }
            if let Some(next_target) = replacement_target {
                *target = next_target;
            }
        }
        LinkSource::ExternalDelimitedFile { path, .. } => {
            if replacement_target.is_some() {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    "cannot apply `.xlsx` target parameters to a delimited CSV/TSV linked region",
                ));
            }
            if let Some(ref next_path) = p.path {
                *path = next_path.clone();
            }
        }
        LinkSource::Clipboard | LinkSource::InternalSheet { .. } => {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("linked region `{}` on `{sheet_id}` is not an external file link", p.region_id),
            ));
        }
    }
    policy.normalize_stored_link_source(&mut new_spec.source)?;
    if let Some(dir) = project_dir.as_deref()
        && let Some(norm_path) = new_spec.source.external_path().map(str::to_owned)
        && let Some(rel_slot) = new_spec.source.external_relative_path_mut()
    {
        *rel_slot = compute_project_relative_link_path(dir, Path::new(&norm_path));
    }
    if let LinkSource::ExternalDelimitedFile { path, delimiter, decimal_separator, .. } = &mut new_spec.source
        && (p.delimiter.is_some() || p.decimal_separator.is_some())
    {
        let sample = policy.read_delimited_text_file(path, "relinked file", MAX_CSV_FILE_BYTES)?;
        if p.delimiter.is_some() {
            *delimiter = resolve_delimiter(p.delimiter.as_deref(), p.decimal_separator.as_deref(), &sample)?;
        }
        if p.decimal_separator.is_some() {
            *decimal_separator = resolve_decimal_char(p.decimal_separator.as_deref(), false, &sample, *delimiter)?;
        }
    }

    let is_legacy_unverified = doc.legacy_unverified_links.iter().any(|l| l.sheet_id == sheet_id && l.region_id == old_region.id);
    let mut source_warnings: Vec<String> = Vec::new();
    let (resolved_range, source_digest, provenance_summary, pipe_report, staged_ds) = {
        let target_ds = doc.data_sheets.get(ds_idx).ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "missing target sheet"))?;
        let mut staged = target_ds.clone();
        dag::clear_linked_region_cells_for_relink(&mut staged, &old_region);
        let saved_regions = std::mem::take(&mut staged.linked_regions);

        let mut refresh_spec = new_spec.clone();
        refresh_spec.placement.mode = PlacementMode::Overwrite;
        refresh_spec.placement.anchor = old_region.target_range.start;

        let (resolved_range, source_digest, pipe_report) = match &new_spec.source {
            LinkSource::ExternalXlsx { path, target, .. } => {
                let bytes = policy.read_binary_file(path, "linked workbook", MAX_ARCHIVE_FILE_BYTES)?;
                let digest = short_sha256_hex(&bytes);
                let grid = extract_complete_workbook_source(&bytes, &new_spec.source)?;
                let prov = format!("Link from `{}` · {}", extract_source_label(Some(path), "workbook.xlsx"), target.display_label());
                let opts = ImportPipelineOptions {
                    baseline: new_spec.filter.baseline,
                    exclude_coords: Vec::new(),
                    exclude_row_predicate: new_spec.filter.exclude_row_predicate.clone(),
                    link_id: Some(old_region.id.clone()),
                    provenance_summary: Some(prov),
                    ..ImportPipelineOptions::default()
                };
                let rep = apply_import_link_pipeline(&mut staged, &refresh_spec, workbook_payload(&grid), &opts, None)?;
                source_warnings.extend(workbook_warnings(&grid));
                (Some(grid.resolved_range), digest, rep)
            }
            LinkSource::ExternalDelimitedFile { path, delimiter, decimal_separator, .. } => {
                let raw_bytes = policy.read_binary_file(path, "linked file", MAX_CSV_FILE_BYTES)?;
                let digest = short_sha256_hex(&raw_bytes);
                let text = curvebook_format::decode_delimited_text_bytes(&raw_bytes, "linked file")?;
                let prov = format!("Link from `{}`", extract_source_label(Some(path), "file.csv"));
                let opts = ImportPipelineOptions {
                    baseline: new_spec.filter.baseline,
                    exclude_coords: Vec::new(),
                    exclude_row_predicate: new_spec.filter.exclude_row_predicate.clone(),
                    link_id: Some(old_region.id.clone()),
                    provenance_summary: Some(prov),
                    ..ImportPipelineOptions::default()
                };
                let rep = apply_import_link_pipeline(
                    &mut staged,
                    &refresh_spec,
                    ImportSourcePayload::DelimitedText { text: &text, delimiter: *delimiter, decimal_separator: *decimal_separator },
                    &opts,
                    None,
                )?;
                (None, digest, rep)
            }
            LinkSource::Clipboard | LinkSource::InternalSheet { .. } => {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    format!("linked region `{}` on `{sheet_id}` is not an external file link", p.region_id),
                ));
            }
        };

        staged.linked_regions = saved_regions;
        source_warnings.extend(pipe_report.warnings.iter().cloned());
        if pipe_report.rows_placed > 0
            && pipe_report.cols_placed > 0
            && let Some(conflict_msg) = dag::find_link_expansion_conflict_for_relink(
                target_ds,
                reg_idx,
                &old_region,
                pipe_report.target_range,
                pipe_report.owned_cells.as_deref(),
                &staged,
            )
        {
            return Err(EngineError::with_code(ErrorCode::Conflict, conflict_msg)
                .with_remediation("Clear conflicting adjacent cells or unlink the region before relinking."));
        }
        if let Some(conflict_detail) = dag::find_linked_mv_header_conflict(doc, target_ds, &staged) {
            return Err(EngineError::with_code(ErrorCode::Conflict, conflict_detail)
                .with_remediation("Adjust calculated variable formulas or disable header propagation before relinking."));
        }
        if is_legacy_unverified
            && old_region.owned_cells.is_none()
            && let Some(warn) = dag::preserve_unwritten_legacy_cells_for_relink(target_ds, &old_region, &pipe_report, &mut staged)
        {
            source_warnings.push(warn);
        }
        staged.prune_stale_exclusion_notes();
        staged.prune_stale_cell_metadata();
        let prov = pipe_report.provenance_summary.clone();
        if let Some(slot) = staged.linked_regions.get_mut(reg_idx) {
            slot.spec = new_spec.clone();
            slot.target_range = pipe_report.target_range;
            slot.provenance_summary.clone_from(&prov);
            slot.owned_cells.clone_from(&pipe_report.owned_cells);
            slot.source_digest = Some(source_digest.clone());
            if let Some(flag) = p.record_source_constants {
                slot.record_source_constants = flag;
            }
        }
        (resolved_range, source_digest, prov, pipe_report, staged)
    };

    // `Session::execute` rolls back the full document on any error (`CB-1648`).
    let preselected = PreselectedCells::capture(doc, &sheet_id);
    let old_col_info = doc.data_sheets.get(ds_idx).map(|d| (d.kind(), d.archetype.column_count(), SourceRemapMeta::from_data_sheet(d)));
    let new_cols = staged_ds.archetype.column_count();
    if let Some(slot) = doc.data_sheets.get_mut(ds_idx) {
        *slot = staged_ds;
    }
    if let Some((table_kind, old_cols, source_meta)) = old_col_info
        && new_cols > old_cols
    {
        source_warnings.extend(remap_dependents_on_append_columns(doc, &sheet_id, table_kind, old_cols, new_cols, &source_meta));
    }
    PreselectedCells::follow_size_change(preselected, doc, &sheet_id);
    validate_project_cell_budget(doc)?;
    if is_legacy_unverified {
        doc.legacy_unverified_links.retain(|l| !(l.sheet_id == sheet_id && l.region_id == old_region.id));
    }

    let record_constants = p.record_source_constants.unwrap_or(old_region.record_source_constants);
    let mut dirty_seeds = vec![sheet_id.clone()];
    let sheet_title = doc.data_sheet(&sheet_id).map_or_else(|| sheet_id.as_str().to_owned(), |d| d.title.clone());
    if let Some(ref iid) = info_id
        && let Some(info) = doc.info_sheet_mut(iid)
    {
        if !info.notes_markdown.is_empty() {
            info.notes_markdown.push('\n');
        }
        info.notes_markdown.push_str(&format!("- Relink `{sheet_title}`: {provenance_summary}"));
        if record_constants {
            upsert_external_source_info_constants(info, &new_spec.source, Some(&old_region.spec.source), resolved_range.as_deref());
        }
        dirty_seeds.push(iid.clone());
    }

    let (recalc, link_warnings) =
        recalculate_dirty_with_links_and_warnings(doc, &dirty_seeds, None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;
    prune_shortened_series_overrides(doc, &sheet_id, &before_active);

    if let Some(norm_path) = new_spec.source.external_path() {
        let _ = session.authorize_external_link_path(Path::new(norm_path))?;
    }

    let payload = json!({
        "sheet_id": sheet_id.as_str(),
        "region_id": p.region_id,
        "path": new_spec.source.external_path(),
        "resolved_range": resolved_range,
        "source_digest": source_digest,
        "rows_placed": pipe_report.rows_placed,
        "cols_placed": pipe_report.cols_placed,
        "recalculated_sheets": recalc.recalculated_sheets,
        "refreshed_links": recalc.refreshed_links,
        "failed_count": recalc.failed_result_sheets.len(),
        "failed_result_sheets": recalc.failed_json(),
    });
    let mut outcome = CommandOutcome::mutated("table.relinkSource", format!("relinked external source for `{}`", p.region_id), payload);
    outcome.warnings = link_warnings;
    outcome.warnings.extend(source_warnings);
    Ok(outcome)
}
