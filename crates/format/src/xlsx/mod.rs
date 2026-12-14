//! Pure-Rust OOXML workbook (`.xlsx`) importer backed by `crate::zip` and `quick_xml`.
//!
//! Enforces strict ZIP/XML size/depth bounds, path-traversal sanitization, cell-allocation caps,
//! and XXE (`<!DOCTYPE>`) rejection without any third-party XLSX or calendar dependencies.

mod merge;
mod styles;
#[cfg(test)]
mod tests;
mod worksheet;

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    Cell, CellValue, ColumnEqualsFilter, DataSheet, DocError, MAX_PROJECT_CELLS, MAX_SHEETS_PER_PROJECT, MAX_TITLE_BYTES, ProjectDocument, SheetId,
    SubcolumnMode, TableKind, truncate_utf8_to_bytes, validate_rows, validate_title,
};
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::archive::{MAX_ARCHIVE_FILE_BYTES, validate_archive_save_limits, validate_project_document_with_mode};
use crate::csv::{MAX_IMPORT_CELLS, collapse_merged_header_rows, make_deterministic_split_id};
use crate::error::{FormatError, ImportReport, ImportWarning, ImportWarningKind};
use crate::import_common::{
    TabularGridSource, assemble_tabular_datasheet, build_preamble_info_if_present, filter_tabular_rows_by_match, split_tabular_rows_by_column,
};
use crate::xml::{MAX_XML_BYTES, XmlLimits, parse_xml_with_limits};
use crate::zip::{ZipIndex, ZipLimits, sanitize_zip_path};

use self::merge::{expand_merged_cells, merge_anchor_range_for_import, parse_a1_cell_range};
use self::styles::{XlsxDateFormatKind, load_xlsx_styles};
use self::worksheet::{
    DateTimeWarningWindow, WorksheetParseConfig, append_entity, decode_ooxml_escapes, emit_date_time_column_warning, emit_stray_far_cell_warning,
    emit_worksheet_warnings, enter_depth, parse_worksheet_xml, reader_offset, reserve_text_bytes,
};

const DEFAULT_WORKBOOK_PATH: &str = "xl/workbook.xml";
const DEFAULT_SHARED_STRINGS_PATH: &str = "xl/sharedStrings.xml";
pub(super) const DEFAULT_STYLES_PATH: &str = "xl/styles.xml";
const MAX_SHARED_STRINGS: usize = 2_000_000;
pub(super) const MAX_STYLE_XFS: usize = 100_000;
/// Day offset between Excel's 1904 date system (`1904-01-01 = 0`) and 1900 date system (`>= 1900-03-01`).
pub(super) const EXCEL_1904_TO_1900_DAY_OFFSET: f64 = 1_462.0;
pub(super) const MAX_MERGED_RANGES_PER_SHEET: usize = 65_536;
pub(super) const MAX_IMPORT_TEXT_BYTES: usize = MAX_XML_BYTES;
/// Estimated heap bytes per unique entry in `ParsedWorksheet::cells` (`HashMap<(usize, usize), Cell>`),
/// covering key, `Cell`, and hash-table bucket slack/metadata.
pub(super) const ESTIMATED_SPARSE_CELL_BYTES: usize = std::mem::size_of::<(usize, usize)>() + std::mem::size_of::<Cell>() + 40;
/// Maximum estimated heap bytes allowed in `ParsedWorksheet::cells` before rejecting with `TooManyCells`.
pub(super) const MAX_XLSX_SPARSE_MAP_BYTES: usize = MAX_XML_BYTES;
/// Maximum unique sparse cells permitted under `MAX_XLSX_SPARSE_MAP_BYTES`.
pub(super) const MAX_XLSX_SPARSE_CELLS: usize = MAX_XLSX_SPARSE_MAP_BYTES / ESTIMATED_SPARSE_CELL_BYTES;
/// Generous upper bound for empty/styled sparse OOXML row indices (> Excel's 1,048,576; << `u32::MAX`)
/// preventing `usize::MAX + 1` overflow on untrusted coordinates while allowing styled Excel bottom rows.
pub(super) const MAX_XLSX_SPARSE_ROW: usize = 16_777_216;
/// Generous upper bound for sparse OOXML column indices (> `MAX_DATA_SETS * MAX_SUBCOLUMNS + 4`; << `u32::MAX`).
pub(super) const MAX_XLSX_SPARSE_COL: usize = 1_048_576;
const MAX_SHEET_ID_SUFFIX_HEADROOM: usize = 16;
/// Example coordinates listed in the warning for formula cells without a stored result.
pub(super) const MAX_UNCACHED_FORMULA_EXAMPLES: usize = 5;
/// Maximum UTF-8 byte length retained per diagnostic sample stored on [`ParsedWorksheet`].
const MAX_DIAGNOSTIC_SAMPLE_BYTES: usize = 256;

#[derive(Debug)]
pub(super) struct BoundedDiagnosticCounter<const MAX_SAMPLES: usize> {
    count: usize,
    samples: Vec<String>,
}

impl<const MAX_SAMPLES: usize> Default for BoundedDiagnosticCounter<MAX_SAMPLES> {
    fn default() -> Self {
        Self { count: 0, samples: Vec::new() }
    }
}

impl<const MAX_SAMPLES: usize> BoundedDiagnosticCounter<MAX_SAMPLES> {
    fn record(&mut self, cumulative_text_bytes: &mut usize, build_sample: impl FnOnce() -> String) -> Result<(), FormatError> {
        self.count = self.count.saturating_add(1);
        if self.samples.len() < MAX_SAMPLES {
            let raw = build_sample();
            let truncated = truncate_utf8_to_bytes(&raw, MAX_DIAGNOSTIC_SAMPLE_BYTES);
            reserve_text_bytes(cumulative_text_bytes, truncated.len(), "workbook")?;
            let sample = if truncated.len() == raw.len() { raw } else { truncated.to_owned() };
            self.samples.push(sample);
        }
        Ok(())
    }

    pub(super) fn count(&self) -> usize {
        self.count
    }

    fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn first(&self) -> Option<&str> {
        self.samples.first().map(String::as_str)
    }

    pub(super) fn samples(&self) -> &[String] {
        &self.samples
    }
}

/// Metadata describing one worksheet entry inside an `.xlsx` workbook.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct XlsxSheetInfo {
    pub index: usize,
    pub name: String,
    pub sheet_id: String,
    pub state: Option<String>,
    pub path: String,
}

/// Workbook sheet-selection and parsing options for `.xlsx` import.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct XlsxImportOptions {
    pub sheet_names: Option<Vec<String>>,
    pub sheet_indices: Option<Vec<usize>>,
    pub has_header: bool,
    pub header_rows: usize,
    pub has_row_titles: bool,
    pub table_kind: Option<TableKind>,
    pub subcolumn_mode: SubcolumnMode,
    pub include_hidden: bool,
    pub title: Option<String>,
    /// Optional A1 rectangle (e.g. `"B4:M11"`). Requires selecting a single worksheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_range: Option<String>,
    /// Leading rows skipped before `header_rows` (relative to `cell_range` when set).
    #[serde(default)]
    pub skip_rows: usize,
    /// When `true`, expand exact OOXML `<mergeCell>` ranges across body rows before cropping/slicing (default `false`).
    #[serde(default)]
    pub fill_merged_cells: bool,
    /// Split data rows into one sheet per distinct trimmed value in this zero-based column (mutually exclusive with `row_match`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_by_column: Option<usize>,
    /// Keep only data rows matching one trimmed value in a discriminator column (mutually exclusive with `split_by_column`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_match: Option<ColumnEqualsFilter>,
    /// When `true` and `skip_rows > 0`, save skipped `Key: Value` rows & notes into one shared linked `InfoSheet` (default `false`).
    #[serde(default)]
    pub extract_preamble_info: bool,
}

impl Default for XlsxImportOptions {
    fn default() -> Self {
        Self {
            sheet_names: None,
            sheet_indices: None,
            has_header: true,
            header_rows: 1,
            has_row_titles: false,
            table_kind: None,
            subcolumn_mode: SubcolumnMode::Single,
            include_hidden: false,
            title: None,
            cell_range: None,
            skip_rows: 0,
            fill_merged_cells: false,
            split_by_column: None,
            row_match: None,
            extract_preamble_info: false,
        }
    }
}

#[derive(Debug, Clone)]
struct RelationshipTarget {
    rel_type: String,
    target: String,
    external: bool,
}

#[derive(Debug, Clone)]
struct WorkbookManifest {
    sheets: Vec<XlsxSheetInfo>,
    shared_strings_path: Option<String>,
    styles_path: Option<String>,
    date_1904: bool,
    warnings: Vec<ImportWarning>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct MergeRange {
    pub(super) r1: usize,
    pub(super) c1: usize,
    pub(super) r2: usize,
    pub(super) c2: usize,
}

impl MergeRange {
    fn intersects(self, other: Self) -> bool {
        self.r2 >= other.r1 && self.r1 <= other.r2 && self.c2 >= other.c1 && self.c1 <= other.c2
    }

    fn contains(self, row: usize, col: usize) -> bool {
        row >= self.r1 && row <= self.r2 && col >= self.c1 && col <= self.c2
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum XlsxCellType {
    Numeric,
    SharedString,
    InlineString,
    FormulaString,
    Boolean,
    Error,
    IsoDate,
}

impl XlsxCellType {
    pub(super) fn from_attr(raw: Option<&str>) -> Self {
        match raw {
            Some("s") => Self::SharedString,
            Some("inlineStr") => Self::InlineString,
            Some("str") => Self::FormulaString,
            Some("b") => Self::Boolean,
            Some("e") => Self::Error,
            Some("d") => Self::IsoDate,
            _ => Self::Numeric,
        }
    }
}

/// Row-major sorted sparse worksheet storage (`CB-1200`): O(1) push in ascending XML row/col
/// order without per-cell SipHash or HashMap bucket overhead, plus O(log R + log C) random access.
#[derive(Debug, Default)]
pub(super) struct SparseWorksheetCells {
    rows: Vec<(usize, Vec<(usize, Cell)>)>,
    count: usize,
}

impl SparseWorksheetCells {
    pub(super) const fn len(&self) -> usize {
        self.count
    }

    pub(super) fn get(&self, &(row, col): &(usize, usize)) -> Option<&Cell> {
        let r_idx = self.rows.binary_search_by_key(&row, |&(r, _)| r).ok()?;
        let cols = &self.rows.get(r_idx)?.1;
        let c_idx = cols.binary_search_by_key(&col, |&(c, _)| c).ok()?;
        cols.get(c_idx).map(|(_, cell)| cell)
    }

    pub(super) fn contains_key(&self, coord: &(usize, usize)) -> bool {
        self.get(coord).is_some()
    }

    pub(super) fn row_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows.iter().map(|&(r, _)| r)
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.rows.iter().flat_map(|(r, cols)| cols.iter().map(move |&(c, _)| (*r, c)))
    }

    /// Insert or replace `(row, col)`. Returns `true` if a new coordinate was inserted.
    fn insert_or_replace(&mut self, row: usize, col: usize, cell: Cell) -> bool {
        if let Some((last_r, last_cols)) = self.rows.last_mut() {
            if *last_r == row {
                if let Some((last_c, last_cell)) = last_cols.last_mut() {
                    if col > *last_c {
                        last_cols.push((col, cell));
                        self.count += 1;
                        return true;
                    }
                    if col == *last_c {
                        *last_cell = cell;
                        return false;
                    }
                } else {
                    last_cols.push((col, cell));
                    self.count += 1;
                    return true;
                }
                return match last_cols.binary_search_by_key(&col, |&(c, _)| c) {
                    Ok(idx) => {
                        if let Some((_, slot)) = last_cols.get_mut(idx) {
                            *slot = cell;
                        }
                        false
                    }
                    Err(idx) => {
                        last_cols.insert(idx, (col, cell));
                        self.count += 1;
                        true
                    }
                };
            }
            if row > *last_r {
                self.rows.push((row, vec![(col, cell)]));
                self.count += 1;
                return true;
            }
        } else {
            self.rows.push((row, vec![(col, cell)]));
            self.count += 1;
            return true;
        }

        match self.rows.binary_search_by_key(&row, |&(r, _)| r) {
            Ok(r_idx) => {
                if let Some((_, cols)) = self.rows.get_mut(r_idx) {
                    match cols.binary_search_by_key(&col, |&(c, _)| c) {
                        Ok(c_idx) => {
                            if let Some((_, slot)) = cols.get_mut(c_idx) {
                                *slot = cell;
                            }
                            false
                        }
                        Err(c_idx) => {
                            cols.insert(c_idx, (col, cell));
                            self.count += 1;
                            true
                        }
                    }
                } else {
                    false
                }
            }
            Err(r_idx) => {
                self.rows.insert(r_idx, (row, vec![(col, cell)]));
                self.count += 1;
                true
            }
        }
    }

    /// Densify rows `[row_start..row_start + row_count]` and columns `[col_lo..col_lo + total_cols]`
    /// by moving cells out of the row-major sparse storage in a single linear pass (`CB-1200`).
    fn take_dense_window(&mut self, row_start: usize, row_count: usize, col_lo: usize, total_cols: usize) -> Vec<Vec<Cell>> {
        let mut out: Vec<Vec<Cell>> = Vec::with_capacity(row_count);
        let row_end = row_start.saturating_add(row_count);
        let col_end = col_lo.saturating_add(total_cols);
        let mut cursor = self.rows.partition_point(|&(r, _)| r < row_start);
        for r_abs in row_start..row_end {
            let mut row_cells = vec![Cell::empty(); total_cols];
            if let Some((stored_r, cols)) = self.rows.get_mut(cursor)
                && *stored_r == r_abs
            {
                for (c_abs, cell) in cols.drain(..) {
                    self.count = self.count.saturating_sub(1);
                    if c_abs >= col_lo
                        && c_abs < col_end
                        && let Some(slot) = row_cells.get_mut(c_abs - col_lo)
                    {
                        *slot = cell;
                    }
                }
                cursor += 1;
            }
            out.push(row_cells);
        }
        out
    }
}

#[derive(Debug, Default)]
pub(super) struct ParsedWorksheet {
    pub(super) cells: SparseWorksheetCells,
    sparse_map_bytes: usize,
    max_row: Option<usize>,
    max_col: Option<usize>,
    merges: Vec<MergeRange>,
    seen_merges: HashSet<MergeRange>,
    merge_tag_count: usize,
    /// Formula cells with a usable typed stored result.
    cached_formula_cells: usize,
    /// Formula cells without a usable stored result (missing `<v>`/`<is>`, or empty non-string cache), imported as empty.
    pub(super) uncached_formula_cells: BoundedDiagnosticCounter<MAX_UNCACHED_FORMULA_EXAMPLES>,
    pub(super) error_cells: BoundedDiagnosticCounter<1>,
    coerced_numeric_cells: BoundedDiagnosticCounter<1>,
    date_time_cells: Vec<(usize, usize, XlsxDateFormatKind)>,
}

impl ParsedWorksheet {
    fn insert_sparse_cell(&mut self, coord: (usize, usize), cell: Cell, max_sparse_bytes: usize) -> Result<bool, FormatError> {
        let max_cells = (max_sparse_bytes / ESTIMATED_SPARSE_CELL_BYTES).min(MAX_XLSX_SPARSE_CELLS).min(MAX_IMPORT_CELLS);
        if self.cells.contains_key(&coord) {
            self.cells.insert_or_replace(coord.0, coord.1, cell);
            return Ok(false);
        }
        let current_len = self.cells.len();
        let next_bytes = self.sparse_map_bytes.saturating_add(ESTIMATED_SPARSE_CELL_BYTES);
        if next_bytes > max_sparse_bytes || current_len >= MAX_IMPORT_CELLS {
            return Err(FormatError::Doc(DocError::TooManyCells { count: current_len.saturating_add(1), max: max_cells }));
        }
        self.sparse_map_bytes = next_bytes;
        self.cells.insert_or_replace(coord.0, coord.1, cell);
        Ok(true)
    }
}

/// Enumerate worksheet tabs inside raw `.xlsx` workbook bytes without materializing cell grids.
pub fn list_xlsx_sheets(bytes: &[u8]) -> Result<Vec<XlsxSheetInfo>, FormatError> {
    if bytes.len() > MAX_ARCHIVE_FILE_BYTES {
        return Err(FormatError::FileTooLarge {
            path: String::from(".xlsx"),
            actual_bytes: Some(bytes.len() as u64),
            limit_bytes: MAX_ARCHIVE_FILE_BYTES,
        });
    }
    let mut index = ZipIndex::from_bytes_strict_budget(bytes, ZipLimits::default())?;
    let manifest = parse_workbook_manifest(&mut index)?;
    Ok(manifest.sheets)
}

/// Import all visible worksheets from raw `.xlsx` workbook bytes using default [`XlsxImportOptions`].
pub fn import_xlsx_bytes(bytes: &[u8]) -> Result<ImportReport, FormatError> {
    import_xlsx_bytes_with_options(bytes, &XlsxImportOptions::default())
}

/// Import selected or default worksheets from raw `.xlsx` bytes with explicit [`XlsxImportOptions`].
pub fn import_xlsx_bytes_with_options(bytes: &[u8], opts: &XlsxImportOptions) -> Result<ImportReport, FormatError> {
    import_xlsx_bytes_inner(bytes, opts, false)
}

/// Import selected or default worksheets from raw `.xlsx` bytes for preview-only callers,
/// skipping the post-import native archive save-limit serialization check (`CB-1198`).
pub fn import_xlsx_bytes_preview_with_options(bytes: &[u8], opts: &XlsxImportOptions) -> Result<ImportReport, FormatError> {
    import_xlsx_bytes_inner(bytes, opts, true)
}

fn import_xlsx_bytes_inner(bytes: &[u8], opts: &XlsxImportOptions, skip_archive_limit_check: bool) -> Result<ImportReport, FormatError> {
    if bytes.len() > MAX_ARCHIVE_FILE_BYTES {
        return Err(FormatError::FileTooLarge {
            path: String::from(".xlsx"),
            actual_bytes: Some(bytes.len() as u64),
            limit_bytes: MAX_ARCHIVE_FILE_BYTES,
        });
    }
    opts.subcolumn_mode.validate()?;
    if let Some(kind) = opts.table_kind {
        let effective = effective_subcolumn_mode(kind, opts.subcolumn_mode);
        effective.validate()?;
        if !kind.allows_subcolumn_mode(effective) {
            return Err(FormatError::Doc(DocError::IncompatibleSubcolumnMode { archetype: kind, mode: effective }));
        }
    }

    if opts.split_by_column.is_some() && opts.row_match.is_some() {
        return Err(FormatError::InvalidPipeline {
            reason: String::from("cannot combine `split_by_column` and `row_match` in the same .xlsx import"),
        });
    }
    let parsed_range = opts.cell_range.as_deref().map(parse_a1_cell_range).transpose()?;

    // Lazy central-directory index (`CB-1194`): inflate only workbook/rels/sharedStrings/styles
    // and the selected worksheet XML parts, leaving unselected sheets and media uninflated.
    let mut index = ZipIndex::from_bytes_strict_budget(bytes, ZipLimits::default())?;
    let mut manifest = parse_workbook_manifest(&mut index)?;
    let mut warnings = std::mem::take(&mut manifest.warnings);

    if manifest.sheets.is_empty() {
        return Err(FormatError::InvalidPipeline { reason: String::from("workbook contains no worksheets") });
    }

    let selected = select_target_sheets(&manifest.sheets, opts, &mut warnings)?;
    if parsed_range.is_some() && selected.len() > 1 {
        return Err(FormatError::InvalidPipeline {
            reason: format!(
                "`cell_range` requires importing a single worksheet, but {} worksheets were selected; specify `sheets` or `sheet_indices`",
                selected.len()
            ),
        });
    }
    if selected.len() > MAX_SHEETS_PER_PROJECT {
        return Err(FormatError::Doc(DocError::TooManySheets { count: selected.len(), max: MAX_SHEETS_PER_PROJECT }));
    }

    let shared_strings = load_shared_strings(&mut index, manifest.shared_strings_path.as_deref())?;
    let styles = load_xlsx_styles(&mut index, manifest.styles_path.as_deref())?;
    let project_title = opts
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| clamp_title(s, "project", &mut warnings))
        .unwrap_or_else(|| String::from("Imported Workbook"));
    let mut doc = ProjectDocument::new(project_title)?;
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut cumulative_cells = 0_usize;
    let mut cumulative_text_bytes = 0_usize;

    let effective_header_rows = if opts.has_header { opts.header_rows.max(1) } else { 0 };
    let merge_anchor_range = merge_anchor_range_for_import(parsed_range, opts.fill_merged_cells, opts.skip_rows, effective_header_rows);
    for sheet_info in selected {
        let Some(ws_bytes) = read_zip_entry(&mut index, &sheet_info.path)? else {
            return Err(FormatError::MissingArchiveEntry { path: sheet_info.path.clone() });
        };
        let ws_xml = decode_xml_entry(&ws_bytes, &sheet_info.path)?;
        drop(ws_bytes);
        let parse_cfg = WorksheetParseConfig {
            sheet_name: &sheet_info.name,
            shared_strings: &shared_strings,
            styles: &styles,
            date_1904: manifest.date_1904,
            parsed_range,
            anchor_range: merge_anchor_range,
            max_sparse_bytes: MAX_XLSX_SPARSE_MAP_BYTES,
        };
        let mut parsed = parse_worksheet_xml(&ws_xml, &parse_cfg, &mut cumulative_text_bytes)?;
        drop(ws_xml);
        emit_worksheet_warnings(&sheet_info.name, &parsed, effective_header_rows, opts.fill_merged_cells, parsed_range, &mut warnings);
        if opts.fill_merged_cells {
            expand_merged_cells(&mut parsed, parsed_range, &mut cumulative_text_bytes)?;
        }

        let sheet_title = clamp_title(if sheet_info.name.trim().is_empty() { "Sheet" } else { sheet_info.name.trim() }, "worksheet", &mut warnings);
        let build_ctx =
            WorksheetBuildContext { sheet_info, sheet_title: &sheet_title, date_1904: manifest.date_1904, opts, parsed_range, effective_header_rows };
        let built = build_datasheets_from_worksheet(&build_ctx, &mut parsed, &mut used_ids, &mut cumulative_text_bytes, &mut warnings)?;
        let mut emitted_ids = Vec::with_capacity(built.sheets.len());
        let shared_info_id = built.info_sheet.as_ref().map(|info| info.id.clone());
        for mut ds in built.sheets {
            if let Some(ref info_id) = shared_info_id {
                ds.info_sheet_id = Some(info_id.clone());
            }
            if doc.total_sheet_count() >= MAX_SHEETS_PER_PROJECT {
                return Err(FormatError::Doc(DocError::TooManySheets {
                    count: doc.total_sheet_count().saturating_add(1),
                    max: MAX_SHEETS_PER_PROJECT,
                }));
            }
            cumulative_cells = cumulative_cells
                .checked_add(ds.archetype.allocated_cell_slots())
                .ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("workbook cell count overflow") })?;
            if cumulative_cells > MAX_PROJECT_CELLS {
                return Err(FormatError::Doc(DocError::TooManyCells { count: cumulative_cells, max: MAX_PROJECT_CELLS }));
            }
            emitted_ids.push(ds.id.clone());
            doc.add_data_sheet(ds)?;
        }
        if let Some(mut info) = built.info_sheet {
            if doc.total_sheet_count() >= MAX_SHEETS_PER_PROJECT {
                return Err(FormatError::Doc(DocError::TooManySheets {
                    count: doc.total_sheet_count().saturating_add(1),
                    max: MAX_SHEETS_PER_PROJECT,
                }));
            }
            info.linked_data_sheets = emitted_ids;
            doc.add_info_sheet(info)?;
        }
    }

    doc.active_sheet_id = doc.data_sheets.first().map(|s| s.id.clone());
    let mut doc_warnings = Vec::new();
    validate_project_document_with_mode(&mut doc, curvebook_doc::ValidationMode::Normalize, &mut doc_warnings)?;
    for msg in doc_warnings {
        warnings.push(ImportWarning::new(ImportWarningKind::TruncatedMetadata, "xlsx", msg));
    }
    if !skip_archive_limit_check {
        validate_archive_save_limits(&doc)?;
    }
    Ok(ImportReport::new(doc, warnings))
}

fn has_zip_entry(index: &ZipIndex<'_>, target: &str) -> bool {
    index.contains(target) || index.entry_names().any(|path| path.eq_ignore_ascii_case(target))
}

pub(super) fn read_zip_entry(index: &mut ZipIndex<'_>, target: &str) -> Result<Option<Vec<u8>>, FormatError> {
    if index.contains(target) {
        return index.read_entry(target);
    }
    let matched = index.entry_names().find(|path| path.eq_ignore_ascii_case(target)).map(str::to_owned);
    match matched {
        Some(path) => index.read_entry(&path),
        None => Ok(None),
    }
}

pub(super) fn decode_xml_entry(bytes: &[u8], path: &str) -> Result<String, FormatError> {
    if bytes.len() > MAX_XML_BYTES {
        return Err(FormatError::FileTooLarge { path: path.to_owned(), actual_bytes: Some(bytes.len() as u64), limit_bytes: MAX_XML_BYTES });
    }
    let text =
        std::str::from_utf8(bytes).map_err(|err| FormatError::XmlParse { offset: 0, reason: format!("entry `{path}` is not valid UTF-8: {err}") })?;
    Ok(text.strip_prefix('\u{FEFF}').unwrap_or(text).to_owned())
}

fn parse_workbook_manifest(index: &mut ZipIndex<'_>) -> Result<WorkbookManifest, FormatError> {
    let mut warnings = Vec::new();
    let workbook_path = resolve_root_workbook_path(index)?;
    let Some(wb_bytes) = read_zip_entry(index, &workbook_path)? else {
        return Err(FormatError::MissingArchiveEntry { path: workbook_path });
    };
    let wb_xml = decode_xml_entry(&wb_bytes, &workbook_path)?;
    let wb_root = parse_xml_with_limits(&wb_xml, XmlLimits::default())?;
    if wb_root.local_name() != "workbook" {
        return Err(FormatError::XmlParse {
            offset: 0,
            reason: format!("expected `<workbook>` root in `{workbook_path}`, found `<{}>`", wb_root.local_name()),
        });
    }

    let wb_dir = workbook_dir(&workbook_path);
    let rels_path = workbook_rels_path(&workbook_path);
    let rels = parse_relationships(index, &rels_path, wb_dir)?;

    let shared_strings_path = rels
        .values()
        .find(|r| !r.external && r.rel_type.ends_with("/sharedStrings"))
        .map(|r| r.target.clone())
        .or_else(|| has_zip_entry(index, DEFAULT_SHARED_STRINGS_PATH).then(|| String::from(DEFAULT_SHARED_STRINGS_PATH)));
    let styles_path = rels
        .values()
        .find(|r| !r.external && r.rel_type.ends_with("/styles"))
        .map(|r| r.target.clone())
        .or_else(|| has_zip_entry(index, DEFAULT_STYLES_PATH).then(|| String::from(DEFAULT_STYLES_PATH)));
    let date_1904 = wb_root.first_child("workbookPr").and_then(|el| el.attr("date1904")).is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE"));

    let mut sheets = Vec::new();
    if let Some(sheets_el) = wb_root.first_child("sheets") {
        for sheet_el in sheets_el.children_named("sheet") {
            let name = sheet_el.attr("name").unwrap_or("").to_owned();
            let sheet_id = sheet_el.attr("sheetId").unwrap_or("").to_owned();
            let state = sheet_el.attr("state").map(str::to_owned);
            let rel_id = sheet_el.attr("r:id").or_else(|| sheet_el.attr("id"));

            let resolved = match rel_id {
                Some(id) => match rels.get(id) {
                    Some(rel) if rel.external => {
                        warnings.push(ImportWarning::new(
                            ImportWarningKind::IgnoredSection,
                            name.clone(),
                            format!("skipped external worksheet relationship `{id}`"),
                        ));
                        continue;
                    }
                    Some(rel) if !rel.rel_type.is_empty() && !rel.rel_type.ends_with("/worksheet") => {
                        warnings.push(ImportWarning::new(
                            ImportWarningKind::UnsupportedTableType,
                            name.clone(),
                            format!("skipped non-worksheet tab (`{}`)", rel.rel_type),
                        ));
                        continue;
                    }
                    Some(rel) => rel.target.clone(),
                    None => {
                        return Err(FormatError::MissingArchiveEntry { path: format!("relationship `{id}` referenced by sheet `{name}`") });
                    }
                },
                None => {
                    let guessed = format!("{wb_dir}{}worksheets/sheet{}.xml", if wb_dir.is_empty() { "" } else { "/" }, sheets.len() + 1);
                    sanitize_zip_path(&guessed)?
                }
            };

            sheets.push(XlsxSheetInfo { index: sheets.len(), name, sheet_id, state, path: resolved });
        }
    }

    Ok(WorkbookManifest { sheets, shared_strings_path, styles_path, date_1904, warnings })
}

fn resolve_root_workbook_path(index: &mut ZipIndex<'_>) -> Result<String, FormatError> {
    if let Some(root_rels_bytes) = read_zip_entry(index, "_rels/.rels")? {
        let root_rels_xml = decode_xml_entry(&root_rels_bytes, "_rels/.rels")?;
        let rels = parse_rels_xml(&root_rels_xml, "")?;
        if let Some(doc_rel) = rels.values().find(|r| !r.external && r.rel_type.ends_with("/officeDocument")) {
            return Ok(doc_rel.target.clone());
        }
    }
    Ok(String::from(DEFAULT_WORKBOOK_PATH))
}

fn workbook_dir(workbook_path: &str) -> &str {
    workbook_path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn workbook_rels_path(workbook_path: &str) -> String {
    match workbook_path.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{workbook_path}.rels"),
    }
}

fn parse_relationships(index: &mut ZipIndex<'_>, rels_path: &str, base_dir: &str) -> Result<HashMap<String, RelationshipTarget>, FormatError> {
    let Some(bytes) = read_zip_entry(index, rels_path)? else {
        return Err(FormatError::MissingArchiveEntry { path: rels_path.to_owned() });
    };
    let xml = decode_xml_entry(&bytes, rels_path)?;
    parse_rels_xml(&xml, base_dir)
}

fn parse_rels_xml(xml: &str, base_dir: &str) -> Result<HashMap<String, RelationshipTarget>, FormatError> {
    let root = parse_xml_with_limits(xml, XmlLimits::default())?;
    let mut out = HashMap::new();
    for rel_el in root.children_named("Relationship") {
        let Some(id) = rel_el.attr("Id") else {
            continue;
        };
        let rel_type = rel_el.attr("Type").unwrap_or("").to_owned();
        let target_raw = rel_el.attr("Target").unwrap_or("");
        let external = rel_el.attr("TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External"));
        let target = if external { target_raw.to_owned() } else { resolve_ooxml_target(base_dir, target_raw)? };
        out.insert(id.to_owned(), RelationshipTarget { rel_type, target, external });
    }
    Ok(out)
}

fn resolve_ooxml_target(base_dir: &str, raw_target: &str) -> Result<String, FormatError> {
    if raw_target.is_empty() || raw_target.contains('\0') || raw_target.contains('\\') {
        return Err(FormatError::UnsafePath { path: raw_target.to_owned() });
    }
    let mut stack: Vec<&str> = Vec::new();
    let is_root_relative = raw_target.starts_with('/');
    if !is_root_relative && !base_dir.is_empty() {
        for seg in base_dir.split('/').filter(|s| !s.is_empty()) {
            stack.push(seg);
        }
    }
    let trimmed = raw_target.trim_start_matches('/');
    for seg in trimmed.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if stack.pop().is_none() {
                    return Err(FormatError::UnsafePath { path: raw_target.to_owned() });
                }
            }
            part => {
                if part.contains(':') {
                    return Err(FormatError::UnsafePath { path: raw_target.to_owned() });
                }
                stack.push(part);
            }
        }
    }
    let joined = stack.join("/");
    sanitize_zip_path(&joined)
}

fn select_target_sheets<'a>(
    sheets: &'a [XlsxSheetInfo],
    opts: &XlsxImportOptions,
    warnings: &mut Vec<ImportWarning>,
) -> Result<Vec<&'a XlsxSheetInfo>, FormatError> {
    if opts.sheet_names.is_none() && opts.sheet_indices.is_none() {
        let mut selected = Vec::new();
        for sheet in sheets {
            let is_hidden = sheet.state.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("hidden") || s.eq_ignore_ascii_case("veryHidden"));
            if is_hidden && !opts.include_hidden {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::IgnoredSection,
                    sheet.name.clone(),
                    format!("skipped hidden worksheet `{}`", sheet.name),
                ));
                continue;
            }
            selected.push(sheet);
        }
        if selected.is_empty() {
            return Ok(sheets.iter().collect());
        }
        return Ok(selected);
    }

    let mut chosen_indices = BTreeSet::new();
    if let Some(ref names) = opts.sheet_names {
        if names.is_empty() {
            return Err(FormatError::InvalidPipeline { reason: String::from("no worksheets selected in `sheet_names`") });
        }
        for req in names {
            let found = sheets.iter().find(|s| s.name == *req).or_else(|| sheets.iter().find(|s| s.name.eq_ignore_ascii_case(req.trim())));
            let Some(sheet) = found else {
                let available: Vec<&str> = sheets.iter().map(|s| s.name.as_str()).collect();
                return Err(FormatError::InvalidPipeline { reason: format!("worksheet `{req}` not found (available: {})", available.join(", ")) });
            };
            chosen_indices.insert(sheet.index);
        }
    }
    if let Some(ref indices) = opts.sheet_indices {
        if indices.is_empty() {
            return Err(FormatError::InvalidPipeline { reason: String::from("no worksheets selected in `sheet_indices`") });
        }
        for &idx in indices {
            if idx >= sheets.len() {
                return Err(FormatError::InvalidPipeline {
                    reason: format!("worksheet index {idx} out of range (workbook has {} sheet(s))", sheets.len()),
                });
            }
            chosen_indices.insert(idx);
        }
    }

    let mut out = Vec::with_capacity(chosen_indices.len());
    for idx in chosen_indices {
        if let Some(sheet) = sheets.get(idx) {
            out.push(sheet);
        }
    }
    Ok(out)
}

fn load_shared_strings(index: &mut ZipIndex<'_>, shared_strings_path: Option<&str>) -> Result<Vec<String>, FormatError> {
    let Some(path) = shared_strings_path else {
        return Ok(Vec::new());
    };
    let Some(bytes) = read_zip_entry(index, path)? else {
        return Ok(Vec::new());
    };
    let xml = decode_xml_entry(&bytes, path)?;
    parse_shared_strings_xml(&xml)
}

fn parse_shared_strings_xml(xml: &str) -> Result<Vec<String>, FormatError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = true;
    let mut depth = 0_usize;
    let mut saw_root = false;
    let mut in_si = false;
    let mut phonetic_depth = 0_usize;
    let mut in_text = false;
    let mut current = String::new();
    let mut strings = Vec::new();
    let mut total_text_bytes = 0_usize;

    loop {
        let offset = reader_offset(&reader);
        let event = reader.read_event().map_err(|err| FormatError::XmlParse { offset, reason: format!("malformed sharedStrings XML: {err}") })?;
        match event {
            Event::Start(start) => {
                depth = enter_depth(depth)?;
                if depth == 1 {
                    saw_root = true;
                }
                let name = start.local_name();
                match name.as_ref() {
                    "si" if depth == 2 => {
                        if strings.len() >= MAX_SHARED_STRINGS {
                            return Err(FormatError::ZipBomb { reason: format!("sharedStrings count exceeds maximum of {MAX_SHARED_STRINGS}") });
                        }
                        in_si = true;
                        current.clear();
                    }
                    "rPh" if in_si => {
                        phonetic_depth = phonetic_depth.saturating_add(1);
                    }
                    "t" if in_si && phonetic_depth == 0 => {
                        in_text = true;
                    }
                    _ => {}
                }
            }
            Event::Empty(start) => {
                let _ = enter_depth(depth)?;
                if depth == 0 {
                    saw_root = true;
                }
                if start.local_name().as_ref() == "si" && depth + 1 == 2 {
                    if strings.len() >= MAX_SHARED_STRINGS {
                        return Err(FormatError::ZipBomb { reason: format!("sharedStrings count exceeds maximum of {MAX_SHARED_STRINGS}") });
                    }
                    strings.push(String::new());
                }
            }
            Event::End(end) => {
                if depth == 0 {
                    return Err(FormatError::XmlParse { offset, reason: String::from("unexpected closing tag in sharedStrings XML") });
                }
                let name = end.local_name();
                match name.as_ref() {
                    "t" if in_text => {
                        in_text = false;
                    }
                    "rPh" if phonetic_depth > 0 => {
                        phonetic_depth -= 1;
                    }
                    "si" if in_si && depth == 2 => {
                        let decoded = decode_ooxml_escapes(&current);
                        total_text_bytes = total_text_bytes.saturating_add(decoded.len());
                        if total_text_bytes > MAX_XML_BYTES {
                            return Err(FormatError::ZipBomb { reason: format!("sharedStrings decoded text exceeds {MAX_XML_BYTES} byte limit") });
                        }
                        strings.push(decoded);
                        in_si = false;
                        current.clear();
                    }
                    _ => {}
                }
                depth -= 1;
            }
            Event::Text(text) if in_text => {
                current.push_str(text.as_ref());
            }
            Event::CData(cdata) if in_text => {
                current.push_str(cdata.as_ref());
            }
            Event::GeneralRef(entity) if in_text => {
                append_entity(&mut current, entity.as_ref(), offset)?;
            }
            Event::DocType(_) => {
                return Err(FormatError::XmlParse { offset, reason: String::from("DOCTYPE declarations are forbidden in XLSX XML") });
            }
            Event::Eof => break,
            _ => {}
        }
    }

    if !saw_root || depth != 0 || in_si || in_text {
        return Err(FormatError::XmlParse {
            offset: reader_offset(&reader),
            reason: if !saw_root {
                String::from("empty sharedStrings XML document")
            } else {
                String::from("unexpected EOF with unclosed XML element in sharedStrings")
            },
        });
    }

    Ok(strings)
}

struct WorksheetBuildOutput {
    sheets: Vec<DataSheet>,
    info_sheet: Option<curvebook_doc::InfoSheet>,
}

struct WorksheetBuildContext<'a> {
    sheet_info: &'a XlsxSheetInfo,
    sheet_title: &'a str,
    date_1904: bool,
    opts: &'a XlsxImportOptions,
    parsed_range: Option<MergeRange>,
    effective_header_rows: usize,
}

fn build_datasheets_from_worksheet(
    ctx: &WorksheetBuildContext<'_>,
    ws: &mut ParsedWorksheet,
    used_ids: &mut HashSet<String>,
    cumulative_text_bytes: &mut usize,
    warnings: &mut Vec<ImportWarning>,
) -> Result<WorksheetBuildOutput, FormatError> {
    let WorksheetBuildContext { sheet_info, sheet_title, date_1904, opts, parsed_range, effective_header_rows } = *ctx;
    let (row_lo, col_lo, total_rows, total_cols) = if let Some(mr) = parsed_range {
        (mr.r1, mr.c1, mr.r2 - mr.r1 + 1, mr.c2 - mr.c1 + 1)
    } else {
        let Some(max_row) = ws.max_row else {
            let sheet_id = make_unique_sheet_id(&sheet_info.name, sheet_info.index, used_ids);
            let kind = opts.table_kind.unwrap_or(TableKind::Column);
            let sub_mode = effective_subcolumn_mode(kind, opts.subcolumn_mode);
            let ds_count = usize::from(!matches!(kind, TableKind::Xy | TableKind::Survival));
            return Ok(WorksheetBuildOutput {
                sheets: vec![create_empty_datasheet(sheet_id, sheet_title.to_owned(), kind, sub_mode, ds_count)?],
                info_sheet: None,
            });
        };
        let Some(max_col) = ws.max_col else {
            let sheet_id = make_unique_sheet_id(&sheet_info.name, sheet_info.index, used_ids);
            let kind = opts.table_kind.unwrap_or(TableKind::Column);
            let sub_mode = effective_subcolumn_mode(kind, opts.subcolumn_mode);
            return Ok(WorksheetBuildOutput {
                sheets: vec![create_empty_datasheet(sheet_id, sheet_title.to_owned(), kind, sub_mode, 1)?],
                info_sheet: None,
            });
        };
        let rows = max_row.checked_add(1).ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("worksheet row dimension overflow") })?;
        let cols =
            max_col.checked_add(1).ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("worksheet column dimension overflow") })?;
        (0_usize, 0_usize, rows, cols)
    };

    let total_grid_cells =
        total_rows.checked_mul(total_cols).ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("worksheet dimensions overflow") })?;
    if total_grid_cells > MAX_IMPORT_CELLS {
        return Err(FormatError::Doc(DocError::TooManyCells { count: total_grid_cells, max: MAX_IMPORT_CELLS }));
    }

    let skipped = opts.skip_rows.min(total_rows);
    let info_sheet = if opts.extract_preamble_info && skipped > 0 {
        let mut raw_skipped = Vec::with_capacity(skipped);
        for r_rel in 0..skipped {
            let r_abs = row_lo + r_rel;
            let mut row_strs = Vec::with_capacity(total_cols);
            for c_rel in 0..total_cols {
                let c_abs = col_lo + c_rel;
                row_strs.push(ws.cells.get(&(r_abs, c_abs)).map(bounded_header_text).unwrap_or_default());
            }
            raw_skipped.push(row_strs);
        }
        build_preamble_info_if_present(
            &raw_skipped,
            '.',
            || make_unique_sheet_id(&format!("{}-info", sheet_info.name), sheet_info.index, used_ids),
            || clamp_title(&format!("{sheet_title} — Info"), "info sheet", warnings),
        )?
    } else {
        None
    };

    let remaining_rows = total_rows.saturating_sub(skipped);
    let header_count = effective_header_rows.min(remaining_rows);
    let headers = extract_xlsx_headers_window(ws, row_lo + skipped, col_lo, header_count, total_cols, cumulative_text_bytes)?;
    emit_date_time_column_warning(
        sheet_info,
        ws,
        DateTimeWarningWindow { date_1904, data_row_lo: row_lo + skipped + header_count, col_lo, total_cols },
        &headers,
        warnings,
    );
    if parsed_range.is_none() {
        emit_stray_far_cell_warning(&sheet_info.name, ws, total_rows, total_cols, warnings);
    }
    let data_start_rel = skipped + header_count;
    let data_row_count = total_rows.saturating_sub(data_start_rel);
    validate_rows(data_row_count)?;

    let data_rows = ws.cells.take_dense_window(row_lo.saturating_add(data_start_rel), data_row_count, col_lo, total_cols);

    let ws_context = format!("worksheet `{}`", sheet_info.name);
    if let Some(disc_col) = opts.split_by_column {
        let (split_headers, blocks) = split_tabular_rows_by_column(
            headers,
            data_rows,
            disc_col,
            disc_col,
            total_cols,
            1,
            &sheet_info.name,
            &ws_context,
            warnings,
            |row, col| row.get(col).map(cell_as_label).unwrap_or_default(),
            |row| row.iter().all(|c| cell_as_label(c).is_empty()),
            |row, col| {
                if col < row.len() {
                    row.remove(col);
                }
            },
        )?;
        let eff_cols = total_cols.saturating_sub(1);
        let base_slug = sheet_base_slug(&sheet_info.name, sheet_info.index);
        let mut sheets = Vec::with_capacity(blocks.len());
        for block in blocks {
            let block_id = make_deterministic_split_id(&base_slug, &block.label, used_ids);
            let block_title = clamp_title(&format!("{sheet_title} — {}", block.label), "worksheet", warnings);
            let ds = finalize_xlsx_datasheet(block_id, block_title, &split_headers, block.rows, eff_cols, opts)?;
            sheets.push(ds);
        }
        return Ok(WorksheetBuildOutput { sheets, info_sheet });
    }

    let (eff_headers, eff_rows, eff_cols) = if let Some(ref rm) = opts.row_match {
        filter_tabular_rows_by_match(
            headers,
            data_rows,
            rm,
            rm.column,
            total_cols,
            1,
            &ws_context,
            |row, col| row.get(col).map(cell_as_label).unwrap_or_default(),
            |row, col| {
                if col < row.len() {
                    row.remove(col);
                }
            },
        )?
    } else {
        (headers, data_rows, total_cols)
    };

    let sheet_id = make_unique_sheet_id(&sheet_info.name, sheet_info.index, used_ids);
    let ds = finalize_xlsx_datasheet(sheet_id, sheet_title.to_owned(), &eff_headers, eff_rows, eff_cols, opts)?;
    Ok(WorksheetBuildOutput { sheets: vec![ds], info_sheet })
}

fn finalize_xlsx_datasheet(
    sheet_id: SheetId,
    title: String,
    headers: &[String],
    data_rows: Vec<Vec<Cell>>,
    total_cols: usize,
    opts: &XlsxImportOptions,
) -> Result<DataSheet, FormatError> {
    let target_kind = opts.table_kind.unwrap_or_else(|| infer_xlsx_table_kind(&data_rows, total_cols, opts));
    let subcolumn_mode = effective_subcolumn_mode(target_kind, opts.subcolumn_mode);
    subcolumn_mode.validate()?;
    if !target_kind.allows_subcolumn_mode(subcolumn_mode) {
        return Err(FormatError::Doc(DocError::IncompatibleSubcolumnMode { archetype: target_kind, mode: subcolumn_mode }));
    }
    assemble_datasheet(
        sheet_id,
        title,
        AssembleDatasheetSpec { target_kind, subcolumn_mode, has_row_titles: opts.has_row_titles, raw_col_count: total_cols },
        headers,
        data_rows,
    )
}

fn create_empty_datasheet(
    sheet_id: SheetId,
    title: String,
    kind: TableKind,
    sub_mode: SubcolumnMode,
    ds_count: usize,
) -> Result<DataSheet, FormatError> {
    assemble_datasheet(
        sheet_id,
        title,
        AssembleDatasheetSpec { target_kind: kind, subcolumn_mode: sub_mode, has_row_titles: false, raw_col_count: ds_count },
        &[],
        Vec::new(),
    )
}

fn extract_xlsx_headers_window(
    ws: &ParsedWorksheet,
    row_lo: usize,
    col_lo: usize,
    header_count: usize,
    total_cols: usize,
    cumulative_text_bytes: &mut usize,
) -> Result<Vec<String>, FormatError> {
    if header_count == 0 {
        return Ok(Vec::new());
    }
    let row_hi = row_lo.saturating_add(header_count);
    let col_hi = col_lo.saturating_add(total_cols);
    let mut raw_rows = vec![vec![String::new(); total_cols]; header_count];
    for r_rel in 0..header_count {
        let r_abs = row_lo + r_rel;
        for c_rel in 0..total_cols {
            let c_abs = col_lo + c_rel;
            if let Some(cell) = ws.cells.get(&(r_abs, c_abs))
                && let Some(row_vec) = raw_rows.get_mut(r_rel)
                && let Some(slot) = row_vec.get_mut(c_rel)
            {
                let text = bounded_header_text(cell);
                reserve_text_bytes(cumulative_text_bytes, text.len(), "workbook headers")?;
                *slot = text;
            }
        }
    }
    let max_header_merge_cells = header_count.saturating_mul(total_cols).min(MAX_IMPORT_CELLS);
    let mut merge_cells_visited = 0_usize;
    for merge in &ws.merges {
        if merge.r2 < row_lo || merge.r1 >= row_hi || merge.c2 < col_lo || merge.c1 >= col_hi {
            continue;
        }
        let r_start = merge.r1.max(row_lo);
        let r_end = merge.r2.min(row_hi.saturating_sub(1));
        let c_start = merge.c1.max(col_lo);
        let c_end = merge.c2.min(col_hi.saturating_sub(1));
        let span = (r_end - r_start + 1).saturating_mul(c_end - c_start + 1);
        merge_cells_visited = merge_cells_visited.saturating_add(span);
        if merge_cells_visited > max_header_merge_cells {
            return Err(FormatError::ZipBomb { reason: String::from("overlapping worksheet header mergeCell ranges exceed grid area") });
        }
        let anchor_val = ws.cells.get(&(merge.r1, merge.c1)).map(bounded_header_text).unwrap_or_default();
        if anchor_val.trim().is_empty() {
            continue;
        }
        for r_abs in r_start..=r_end {
            for c_abs in c_start..=c_end {
                let r_rel = r_abs - row_lo;
                let c_rel = c_abs - col_lo;
                if let Some(row_vec) = raw_rows.get_mut(r_rel)
                    && let Some(slot) = row_vec.get_mut(c_rel)
                    && slot.trim().is_empty()
                {
                    reserve_text_bytes(cumulative_text_bytes, anchor_val.len(), "workbook headers")?;
                    *slot = anchor_val.clone();
                }
            }
        }
    }
    Ok(collapse_merged_header_rows(&raw_rows))
}

fn bounded_header_text(cell: &Cell) -> String {
    match &cell.value {
        CellValue::Empty => String::new(),
        CellValue::Text(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                String::new()
            } else if s.len() <= MAX_TITLE_BYTES {
                s.clone()
            } else {
                truncate_utf8_to_bytes(trimmed, MAX_TITLE_BYTES).to_owned()
            }
        }
        CellValue::Number(v) => v.to_string(),
    }
}

fn cell_as_label(cell: &Cell) -> String {
    match &cell.value {
        CellValue::Empty => String::new(),
        CellValue::Text(s) => s.trim().to_owned(),
        CellValue::Number(v) => v.to_string(),
    }
}

fn infer_xlsx_table_kind(data_rows: &[Vec<Cell>], total_cols: usize, opts: &XlsxImportOptions) -> TableKind {
    let col_offset = usize::from(opts.has_row_titles && total_cols > 0);
    let active_cols = total_cols.saturating_sub(col_offset);
    if active_cols <= 1 || opts.subcolumn_mode != SubcolumnMode::Single {
        return TableKind::Column;
    }

    let has_text_col0 = data_rows.iter().any(|row| row.get(col_offset).is_some_and(|cell| cell.active_text().is_some()));
    let has_text_later =
        data_rows.iter().any(|row| (col_offset + 1..total_cols).any(|c| row.get(c).is_some_and(|cell| cell.active_text().is_some())));

    if has_text_col0 || has_text_later {
        return TableKind::MultipleVariables;
    }
    TableKind::Xy
}

fn effective_subcolumn_mode(kind: TableKind, requested: SubcolumnMode) -> SubcolumnMode {
    if matches!(kind, TableKind::Grouped | TableKind::Nested) && requested == SubcolumnMode::Single {
        SubcolumnMode::RawReplicates(1)
    } else {
        requested
    }
}

#[derive(Clone, Copy)]
struct AssembleDatasheetSpec {
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    has_row_titles: bool,
    raw_col_count: usize,
}

struct XlsxGridSource<'a> {
    headers: &'a [String],
    data_rows: RefCell<Vec<Vec<Cell>>>,
    row_count: usize,
    raw_col_count: usize,
}

impl TabularGridSource for XlsxGridSource<'_> {
    fn row_count(&self) -> usize {
        self.row_count
    }

    fn raw_col_count(&self) -> usize {
        self.raw_col_count
    }

    fn header_raw(&self, col: usize) -> Option<&str> {
        self.headers.get(col).map(String::as_str)
    }

    fn format_header_title(&self, col: usize, strip_subcol_suffix: bool) -> Result<Option<String>, FormatError> {
        let Some(raw) = self.headers.get(col).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let base = if strip_subcol_suffix { raw.rsplit_once(':').map_or(raw, |(lhs, _)| lhs) } else { raw };
        clamp_header_title(base).map(Some)
    }

    fn format_title_text(&self, raw: &str) -> Result<String, FormatError> {
        if raw.trim().is_empty() { Ok(String::new()) } else { clamp_header_title(raw) }
    }

    fn cell_at(&self, row: usize, col: usize) -> Option<Cell> {
        self.data_rows.borrow_mut().get_mut(row).and_then(|rec| rec.get_mut(col)).map(|slot| std::mem::replace(slot, Cell::empty()))
    }

    fn label_at(&self, row: usize, col: usize) -> Option<String> {
        self.data_rows.borrow().get(row).and_then(|rec| rec.get(col)).map(cell_as_label)
    }

    fn check_cell_budget(&self, total_cells: usize) -> Result<(), FormatError> {
        if total_cells > MAX_IMPORT_CELLS {
            return Err(FormatError::Doc(DocError::TooManyCells { count: total_cells, max: MAX_IMPORT_CELLS }));
        }
        Ok(())
    }

    fn overflow_error(&self) -> FormatError {
        FormatError::InvalidPipeline { reason: String::from("worksheet dimensions overflow") }
    }
}

fn assemble_datasheet(
    sheet_id: SheetId,
    title: String,
    spec: AssembleDatasheetSpec,
    headers: &[String],
    data_rows: Vec<Vec<Cell>>,
) -> Result<DataSheet, FormatError> {
    let AssembleDatasheetSpec { target_kind, subcolumn_mode, has_row_titles: has_row_titles_flag, raw_col_count } = spec;
    let row_count = data_rows.len();
    let src = XlsxGridSource { headers, data_rows: RefCell::new(data_rows), row_count, raw_col_count };
    assemble_tabular_datasheet(sheet_id, title, target_kind, subcolumn_mode, None, has_row_titles_flag, &src)
}

fn clamp_header_title(raw: &str) -> Result<String, FormatError> {
    let trimmed = raw.trim();
    if trimmed.len() <= MAX_TITLE_BYTES {
        validate_title(trimmed)?;
        return Ok(trimmed.to_owned());
    }
    let clipped = truncate_utf8_to_bytes(trimmed, MAX_TITLE_BYTES).trim().to_owned();
    validate_title(&clipped)?;
    Ok(clipped)
}

fn sanitize_title_control_chars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        if ch.is_control() {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out.trim().to_owned()
}

fn clamp_title(raw: &str, kind: &str, warnings: &mut Vec<ImportWarning>) -> String {
    let sanitized = sanitize_title_control_chars(raw);
    if sanitized.len() <= MAX_TITLE_BYTES {
        return sanitized;
    }
    let clipped = truncate_utf8_to_bytes(&sanitized, MAX_TITLE_BYTES.saturating_sub(3));
    warnings.push(ImportWarning::new(
        ImportWarningKind::TruncatedTitle,
        sanitized.chars().take(64).collect::<String>(),
        format!("truncated oversized {kind} title to {MAX_TITLE_BYTES} bytes"),
    ));
    format!("{clipped}...")
}

fn sheet_base_slug(raw_name: &str, index: usize) -> String {
    let fallback = format!("xlsx-{}", index + 1);
    let mut slug = String::with_capacity(raw_name.len());
    let mut prev_dash = false;
    for ch in raw_name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if matches!(ch, '_' | '-') {
            slug.push(ch);
            prev_dash = ch == '-';
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-');
    let max_len = MAX_SHEET_ID_BYTES.saturating_sub(MAX_SHEET_ID_SUFFIX_HEADROOM);
    let base_raw = truncate_utf8_to_bytes(trimmed, max_len).trim_end_matches('-');
    if base_raw.is_empty() || SheetId::try_new(base_raw).is_err() { fallback } else { base_raw.to_owned() }
}

fn make_unique_sheet_id(raw_name: &str, index: usize, used: &mut HashSet<String>) -> SheetId {
    let base = sheet_base_slug(raw_name, index);
    if used.insert(base.clone())
        && let Ok(id) = SheetId::try_new(&base)
    {
        return id;
    }
    let mut n = 2_usize;
    loop {
        let candidate = format!("{base}-{n}");
        if used.insert(candidate.clone())
            && let Ok(id) = SheetId::try_new(&candidate)
        {
            return id;
        }
        n = n.saturating_add(1);
    }
}
