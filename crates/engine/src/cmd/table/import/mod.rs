//! Data-import commands: the import-link pipeline shared by `table.pasteLink` and
//! `table.importCsv`, plus `table.importPrism`, `table.importPzfx`, `table.importPlateMap`, and
//! `table.importTidyLong`. Command specs stay in the parent `table` module.

use curvebook_doc::{Cell, DataSheet, ImportLinkSpec, InfoSheet, LinkSource, ProjectDocument, ResultSheet, SheetId};
use curvebook_format::{MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES, XlsxExtractOptions, extract_xlsx_typed_grid};
use curvebook_transform::{ImportPipelineOptions, ImportPipelineReport, ImportSourcePayload, apply_import_link_pipeline};

use crate::{EngineError, ErrorCode, ExternalPathPolicy, dag};

use super::validate_project_cell_budget_after_change;
use crate::cmd::helpers::{next_unique_sheet_id_excluding, parse_sheet_id};

mod csv;
mod interchange;
mod paste_link;
mod plate_map;
pub(crate) mod provenance;
mod relink;
#[cfg(test)]
mod tests;
mod tidy;

pub use csv::ImportCsvParams;
pub(crate) use csv::exec_import_csv;
#[cfg(test)]
use interchange::import_prism_with_params;
pub use interchange::{ImportPrismParams, ImportPzfxParams, ImportXlsxParams};
pub(crate) use interchange::{exec_import_prism, exec_import_pzfx, exec_import_xlsx};
pub use paste_link::PasteLinkParams;
pub(crate) use paste_link::exec_paste_link;
pub(crate) use plate_map::exec_import_plate_map;
pub use plate_map::{ImportPlateMapParams, PlateGeometryInput, PlateReducerInput, PlateSourceInput, PlateValuesInput, PlateXWindowMeanInput};
pub use relink::RelinkSourceParams;
pub(crate) use relink::exec_relink_source;
pub(crate) use tidy::exec_import_tidy_long;
pub use tidy::{ImportTidyLongParams, TidyColRef, TidyMappingInput};

pub(super) fn check_inline_payload_len(len: usize, max_bytes: usize, label: &str) -> Result<(), EngineError> {
    if len > max_bytes {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("{label} payload size ({len} bytes) exceeds maximum ({max_bytes} bytes)"),
        ));
    }
    Ok(())
}

pub(super) enum OwnedSourcePayload {
    Data { sheet: Box<DataSheet>, propagate_titles: bool },
    Result(Box<ResultSheet>),
    Delimited { text: String, delimiter: char, decimal_separator: char, source_digest: String },
    TypedGrid { rows: Vec<Vec<Cell>>, row_titles: Vec<String>, resolved_range: String, source_digest: String },
}

pub(super) fn resolve_initial_link_source_payload(
    doc: &ProjectDocument,
    source: &LinkSource,
    policy: &ExternalPathPolicy,
) -> Result<Option<OwnedSourcePayload>, EngineError> {
    match source {
        LinkSource::Clipboard => Ok(None),
        LinkSource::InternalSheet { sheet_id, kind, tab_id, .. } => {
            if doc.data_sheet(sheet_id).is_none()
                && let Some(src_rs) = doc.result_sheet(sheet_id)
                && let Err((code, detail)) = dag::check_upstream_result_status(src_rs, sheet_id)
            {
                return Err(EngineError::with_code(code, format!("cannot create live link to `{sheet_id}`: {detail}")));
            }
            Ok(dag::resolve_internal_link_source(doc, sheet_id, *kind, tab_id.as_deref()).map(|resolved| match resolved {
                dag::ResolvedInternalLinkSource::Data { sheet, propagate_titles } => {
                    OwnedSourcePayload::Data { sheet: Box::new(sheet.clone()), propagate_titles }
                }
                dag::ResolvedInternalLinkSource::Result(rs) => OwnedSourcePayload::Result(Box::new(rs.clone())),
            }))
        }
        LinkSource::ExternalDelimitedFile { path, delimiter, decimal_separator, .. } => {
            let bytes = policy.read_binary_file(path, "linked file", MAX_CSV_FILE_BYTES)?;
            let source_digest = provenance::short_sha256_hex(&bytes);
            let text = curvebook_format::decode_delimited_text_bytes(&bytes, "linked file")?;
            Ok(Some(OwnedSourcePayload::Delimited { text, delimiter: *delimiter, decimal_separator: *decimal_separator, source_digest }))
        }
        LinkSource::ExternalXlsx { path, target, skip_rows, header_rows, has_row_titles, fill_merged_cells, .. } => {
            let bytes = policy.read_binary_file(path, "linked workbook", MAX_ARCHIVE_FILE_BYTES)?;
            let source_digest = provenance::short_sha256_hex(&bytes);
            let grid = extract_xlsx_typed_grid(
                &bytes,
                target,
                &XlsxExtractOptions {
                    skip_rows: *skip_rows,
                    header_rows: *header_rows,
                    has_row_titles: *has_row_titles,
                    fill_merged_cells: *fill_merged_cells,
                    include_header_row: *header_rows > 0,
                },
            )?;
            if grid.uncached_formula_cells > 0 {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    provenance::format_uncached_formulas_message(path, grid.uncached_formula_cells, &grid.uncached_formula_examples),
                )
                .with_remediation("Open and save the workbook in Excel or LibreOffice Calc so cached formula values are written, then retry."));
            }
            Ok(Some(OwnedSourcePayload::TypedGrid {
                rows: grid.rows,
                row_titles: grid.row_titles,
                resolved_range: grid.resolved_range,
                source_digest,
            }))
        }
    }
}

pub(super) fn run_import_pipeline(
    target_ds: &mut DataSheet,
    spec: &ImportLinkSpec,
    payload: &OwnedSourcePayload,
    opts: &ImportPipelineOptions,
    info_sheet: Option<&mut InfoSheet>,
) -> Result<ImportPipelineReport, EngineError> {
    let report = match payload {
        OwnedSourcePayload::Data { sheet: src, propagate_titles: true } => {
            apply_import_link_pipeline(target_ds, spec, ImportSourcePayload::InternalData(src), opts, info_sheet)?
        }
        OwnedSourcePayload::Data { sheet: src, propagate_titles: false } => {
            apply_import_link_pipeline(target_ds, spec, ImportSourcePayload::InternalDataWithoutTitles(src), opts, info_sheet)?
        }
        OwnedSourcePayload::Result(src) => apply_import_link_pipeline(target_ds, spec, ImportSourcePayload::InternalResult(src), opts, info_sheet)?,
        OwnedSourcePayload::Delimited { text, delimiter, decimal_separator, .. } => {
            let src = ImportSourcePayload::DelimitedText { text, delimiter: *delimiter, decimal_separator: *decimal_separator };
            apply_import_link_pipeline(target_ds, spec, src, opts, info_sheet)?
        }
        OwnedSourcePayload::TypedGrid { rows, row_titles, .. } => {
            let rep = apply_import_link_pipeline(target_ds, spec, ImportSourcePayload::TypedGrid(rows), opts, info_sheet)?;
            if !row_titles.is_empty() && !spec.placement.transpose {
                provenance::apply_row_titles_to_sheet(target_ds, rep.target_range.start.row, row_titles);
            }
            rep
        }
    };
    target_ds.prune_stale_exclusion_notes();
    target_ds.prune_stale_plate_well_origins();
    Ok(report)
}

pub(super) fn apply_pipeline_with_split_info(
    doc: &mut ProjectDocument,
    target_idx: usize,
    info_idx: Option<usize>,
    spec: &ImportLinkSpec,
    payload: &OwnedSourcePayload,
    opts: &ImportPipelineOptions,
) -> Result<ImportPipelineReport, EngineError> {
    let ProjectDocument { data_sheets, info_sheets, .. } = doc;
    let target_ds =
        data_sheets.get_mut(target_idx).ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "target data sheet index out of bounds"))?;
    let target_info = info_idx.and_then(|idx| info_sheets.get_mut(idx));
    run_import_pipeline(target_ds, spec, payload, opts, target_info)
}

// ---------------------------------------------------------------------------
// Shared Deserialization & Parsing Types
// ---------------------------------------------------------------------------

pub(super) fn assign_and_add_imported_sheet(
    doc: &mut ProjectDocument,
    mut sheet: DataSheet,
    explicit_sheet_id: Option<&str>,
) -> Result<(SheetId, String, usize, usize), EngineError> {
    if let Some(raw_id) = explicit_sheet_id {
        sheet.id = parse_sheet_id(raw_id)?;
    } else {
        sheet.id = next_unique_sheet_id_excluding(doc, sheet.id.as_str(), &[])?;
    }
    let sheet_id = sheet.id.clone();
    let title = sheet.title.clone();
    let rows = sheet.archetype.row_count();
    let cols = sheet.archetype.column_count();
    validate_project_cell_budget_after_change(doc, None, sheet.archetype.allocated_cell_slots())?;
    doc.add_data_sheet(sheet)?;
    Ok((sheet_id, title, rows, cols))
}
