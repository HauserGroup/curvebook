//! Shared extraction of external `.xlsx` link sources for import, paste, relink and refresh.

use curvebook_doc::LinkSource;
use curvebook_format::{FormatError, XlsxExtractOptions, XlsxExtractedGrid, extract_xlsx_typed_grid};
use curvebook_transform::ImportSourcePayload;

use super::provenance::format_uncached_formulas_message;
use crate::{EngineError, ErrorCode};

/// Extract the grid described by an [`LinkSource::ExternalXlsx`] source from workbook `bytes`.
pub(crate) fn extract_workbook_source(bytes: &[u8], source: &LinkSource) -> Result<XlsxExtractedGrid, FormatError> {
    let LinkSource::ExternalXlsx { target, skip_rows, header_rows, has_row_titles, fill_merged_cells, .. } = source else {
        return Err(FormatError::InvalidPipeline { reason: String::from("link source is not an .xlsx workbook") });
    };
    let opts = XlsxExtractOptions {
        skip_rows: *skip_rows,
        header_rows: *header_rows,
        has_row_titles: *has_row_titles,
        fill_merged_cells: *fill_merged_cells,
        include_header_row: *header_rows > 0,
    };
    extract_xlsx_typed_grid(bytes, target, &opts)
}

/// Like [`extract_workbook_source`], but refuses formula cells without cached values.
pub(super) fn extract_complete_workbook_source(bytes: &[u8], source: &LinkSource) -> Result<XlsxExtractedGrid, EngineError> {
    let grid = extract_workbook_source(bytes, source)?;
    if grid.uncached_formula_cells > 0 {
        let path = source.external_path().unwrap_or("workbook.xlsx");
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format_uncached_formulas_message(path, grid.uncached_formula_cells, &grid.uncached_formula_examples),
        )
        .with_remediation("Open and save the workbook in Excel or LibreOffice Calc so cached formula values are written, then retry."));
    }
    Ok(grid)
}

/// Borrow an extracted grid as an import-pipeline payload.
pub(crate) fn workbook_payload(grid: &XlsxExtractedGrid) -> ImportSourcePayload<'_> {
    ImportSourcePayload::WorkbookGrid {
        rows: &grid.rows,
        leading_zero_rows: &grid.leading_zero_rows,
        row_titles: &grid.row_titles,
        has_header_row: grid.has_header_row,
    }
}

/// Import warnings of an extracted grid as user-facing text.
pub(crate) fn workbook_warnings(grid: &XlsxExtractedGrid) -> impl Iterator<Item = String> + '_ {
    grid.warnings.iter().map(super::interchange::format_import_warning_text)
}
