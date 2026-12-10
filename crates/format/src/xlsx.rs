//! Pure-Rust OOXML workbook (`.xlsx`) importer backed by `crate::zip` and `quick_xml`.
//!
//! Enforces strict ZIP/XML size/depth bounds, path-traversal sanitization, cell-allocation caps,
//! and XXE (`<!DOCTYPE>`) rejection without any third-party XLSX or calendar dependencies.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    Cell, CellValue, ColumnDesignHint, ColumnEqualsFilter, ColumnTable, ContingencyTable, DataSetColumn, DataSheet, DocError, GroupedTable,
    MAX_DATA_SETS, MAX_PROJECT_CELLS, MAX_ROWS, MAX_SHEETS_PER_PROJECT, MAX_SUBCOLUMNS, MAX_TITLE_BYTES, MultipleVariablesTable, NestedGroupColumn,
    NestedTable, PartsOfWholeTable, ProjectDocument, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, TableKind, XColumnMode, XyTable,
    truncate_utf8_to_bytes, validate_data_sets, validate_rows, validate_subcolumns, validate_title,
};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::archive::{MAX_ARCHIVE_FILE_BYTES, validate_archive_save_limits, validate_project_document_with_mode};
use crate::csv::{MAX_IMPORT_CELLS, collapse_merged_header_rows, detect_xy_x_subcolumn_header, make_deterministic_split_id};
use crate::error::{FormatError, ImportReport, ImportWarning, ImportWarningKind};
use crate::preamble::{build_preamble_info_sheet, extract_preamble_info};
use crate::xml::{MAX_XML_BYTES, MAX_XML_DEPTH, XmlLimits, decode_xml_entities, parse_xml_with_limits};
use crate::zip::{ZipArchive, ZipLimits, sanitize_zip_path};

const DEFAULT_WORKBOOK_PATH: &str = "xl/workbook.xml";
const DEFAULT_SHARED_STRINGS_PATH: &str = "xl/sharedStrings.xml";
const DEFAULT_STYLES_PATH: &str = "xl/styles.xml";
const MAX_SHARED_STRINGS: usize = 2_000_000;
const MAX_STYLE_XFS: usize = 100_000;
/// Day offset between Excel's 1904 date system (`1904-01-01 = 0`) and 1900 date system (`>= 1900-03-01`).
const EXCEL_1904_TO_1900_DAY_OFFSET: f64 = 1_462.0;
const MAX_MERGED_RANGES_PER_SHEET: usize = 65_536;
const MAX_IMPORT_TEXT_BYTES: usize = MAX_XML_BYTES;
/// Estimated heap bytes per unique entry in `ParsedWorksheet::cells` (`HashMap<(usize, usize), Cell>`),
/// covering key, `Cell`, and hash-table bucket slack/metadata.
const ESTIMATED_SPARSE_CELL_BYTES: usize = std::mem::size_of::<(usize, usize)>() + std::mem::size_of::<Cell>() + 40;
/// Maximum estimated heap bytes allowed in `ParsedWorksheet::cells` before rejecting with `TooManyCells`.
const MAX_XLSX_SPARSE_MAP_BYTES: usize = MAX_XML_BYTES;
/// Maximum unique sparse cells permitted under `MAX_XLSX_SPARSE_MAP_BYTES`.
const MAX_XLSX_SPARSE_CELLS: usize = MAX_XLSX_SPARSE_MAP_BYTES / ESTIMATED_SPARSE_CELL_BYTES;
/// Generous upper bound for empty/styled sparse OOXML row indices (> Excel's 1,048,576; << `u32::MAX`)
/// preventing `usize::MAX + 1` overflow on untrusted coordinates while allowing styled Excel bottom rows.
const MAX_XLSX_SPARSE_ROW: usize = 16_777_216;
/// Generous upper bound for sparse OOXML column indices (> `MAX_DATA_SETS * MAX_SUBCOLUMNS + 4`; << `u32::MAX`).
const MAX_XLSX_SPARSE_COL: usize = 1_048_576;
const MAX_SHEET_ID_SUFFIX_HEADROOM: usize = 16;
/// Example coordinates listed in the warning for formula cells without a stored result.
const MAX_UNCACHED_FORMULA_EXAMPLES: usize = 5;
/// Maximum UTF-8 byte length retained per diagnostic sample stored on [`ParsedWorksheet`].
const MAX_DIAGNOSTIC_SAMPLE_BYTES: usize = 256;

#[derive(Debug)]
struct BoundedDiagnosticCounter<const MAX_SAMPLES: usize> {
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

    fn count(&self) -> usize {
        self.count
    }

    fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn first(&self) -> Option<&str> {
        self.samples.first().map(String::as_str)
    }

    fn samples(&self) -> &[String] {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum XlsxDateFormatKind {
    DateOrDateTime,
    TimeOnly,
    /// Locale-dependent built-in CJK format IDs (`34..=35`, `52..=53`, `55..=56`) that mean
    /// date in ja-JP/ko-KR and time-of-day in zh-CN/zh-TW; resolved from the numeric value magnitude.
    LocaleDateOrTime,
}

#[derive(Debug, Default)]
struct XlsxStyles {
    xf_date_kinds: Vec<Option<XlsxDateFormatKind>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct MergeRange {
    r1: usize,
    c1: usize,
    r2: usize,
    c2: usize,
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
enum XlsxCellType {
    Numeric,
    SharedString,
    InlineString,
    FormulaString,
    Boolean,
    Error,
    IsoDate,
}

impl XlsxCellType {
    fn from_attr(raw: Option<&str>) -> Self {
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

#[derive(Debug, Default)]
struct ParsedWorksheet {
    cells: HashMap<(usize, usize), Cell>,
    sparse_map_bytes: usize,
    max_row: Option<usize>,
    max_col: Option<usize>,
    merges: Vec<MergeRange>,
    seen_merges: HashSet<MergeRange>,
    merge_tag_count: usize,
    /// Formula cells with a usable typed stored result.
    cached_formula_cells: usize,
    /// Formula cells without a usable stored result (missing `<v>`/`<is>`, or empty non-string cache), imported as empty.
    uncached_formula_cells: BoundedDiagnosticCounter<MAX_UNCACHED_FORMULA_EXAMPLES>,
    error_cells: BoundedDiagnosticCounter<1>,
    coerced_numeric_cells: BoundedDiagnosticCounter<1>,
    date_time_cells: Vec<(usize, usize, XlsxDateFormatKind)>,
}

impl ParsedWorksheet {
    fn insert_sparse_cell(&mut self, coord: (usize, usize), cell: Cell, max_sparse_bytes: usize) -> Result<bool, FormatError> {
        let max_cells = (max_sparse_bytes / ESTIMATED_SPARSE_CELL_BYTES).min(MAX_XLSX_SPARSE_CELLS).min(MAX_IMPORT_CELLS);
        let current_len = self.cells.len();
        match self.cells.entry(coord) {
            Entry::Occupied(mut occupied) => {
                occupied.insert(cell);
                Ok(false)
            }
            Entry::Vacant(vacant) => {
                let next_bytes = self.sparse_map_bytes.saturating_add(ESTIMATED_SPARSE_CELL_BYTES);
                if next_bytes > max_sparse_bytes || current_len >= MAX_IMPORT_CELLS {
                    return Err(FormatError::Doc(DocError::TooManyCells { count: current_len.saturating_add(1), max: max_cells }));
                }
                self.sparse_map_bytes = next_bytes;
                vacant.insert(cell);
                Ok(true)
            }
        }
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
    let archive = ZipArchive::from_bytes_with_limits(bytes, ZipLimits::default())?;
    let manifest = parse_workbook_manifest(&archive)?;
    Ok(manifest.sheets)
}

/// Import all visible worksheets from raw `.xlsx` workbook bytes using default [`XlsxImportOptions`].
pub fn import_xlsx_bytes(bytes: &[u8]) -> Result<ImportReport, FormatError> {
    import_xlsx_bytes_with_options(bytes, &XlsxImportOptions::default())
}

/// Import selected or default worksheets from raw `.xlsx` bytes with explicit [`XlsxImportOptions`].
pub fn import_xlsx_bytes_with_options(bytes: &[u8], opts: &XlsxImportOptions) -> Result<ImportReport, FormatError> {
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

    let archive = ZipArchive::from_bytes_with_limits(bytes, ZipLimits::default())?;
    let mut manifest = parse_workbook_manifest(&archive)?;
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

    let shared_strings = load_shared_strings(&archive, manifest.shared_strings_path.as_deref())?;
    let styles = load_xlsx_styles(&archive, manifest.styles_path.as_deref())?;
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
        let Some(ws_bytes) = find_zip_entry(&archive, &sheet_info.path) else {
            return Err(FormatError::MissingArchiveEntry { path: sheet_info.path.clone() });
        };
        let ws_xml = decode_xml_entry(ws_bytes, &sheet_info.path)?;
        let mut parsed = parse_worksheet_xml(
            &ws_xml,
            &sheet_info.name,
            &shared_strings,
            &styles,
            manifest.date_1904,
            parsed_range,
            merge_anchor_range,
            &mut cumulative_text_bytes,
        )?;
        drop(ws_xml);
        emit_worksheet_warnings(&sheet_info.name, &parsed, effective_header_rows, opts.fill_merged_cells, parsed_range, &mut warnings);
        if opts.fill_merged_cells {
            expand_merged_cells(&mut parsed, parsed_range, &mut cumulative_text_bytes)?;
        }

        let sheet_title = clamp_title(if sheet_info.name.trim().is_empty() { "Sheet" } else { sheet_info.name.trim() }, "worksheet", &mut warnings);
        let built = build_datasheets_from_worksheet(
            sheet_info,
            &sheet_title,
            &mut parsed,
            manifest.date_1904,
            opts,
            parsed_range,
            effective_header_rows,
            &mut used_ids,
            &mut cumulative_text_bytes,
            &mut warnings,
        )?;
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
    validate_archive_save_limits(&doc)?;
    Ok(ImportReport::new(doc, warnings))
}

fn find_zip_entry<'a>(archive: &'a ZipArchive, target: &str) -> Option<&'a [u8]> {
    archive.get(target).or_else(|| archive.iter().find(|(path, _)| path.eq_ignore_ascii_case(target)).map(|(_, data)| data))
}

fn decode_xml_entry(bytes: &[u8], path: &str) -> Result<String, FormatError> {
    if bytes.len() > MAX_XML_BYTES {
        return Err(FormatError::FileTooLarge { path: path.to_owned(), actual_bytes: Some(bytes.len() as u64), limit_bytes: MAX_XML_BYTES });
    }
    let text =
        std::str::from_utf8(bytes).map_err(|err| FormatError::XmlParse { offset: 0, reason: format!("entry `{path}` is not valid UTF-8: {err}") })?;
    Ok(text.strip_prefix('\u{FEFF}').unwrap_or(text).to_owned())
}

fn parse_workbook_manifest(archive: &ZipArchive) -> Result<WorkbookManifest, FormatError> {
    let mut warnings = Vec::new();
    let workbook_path = resolve_root_workbook_path(archive)?;
    let Some(wb_bytes) = find_zip_entry(archive, &workbook_path) else {
        return Err(FormatError::MissingArchiveEntry { path: workbook_path });
    };
    let wb_xml = decode_xml_entry(wb_bytes, &workbook_path)?;
    let wb_root = parse_xml_with_limits(&wb_xml, XmlLimits::default())?;
    if wb_root.local_name() != "workbook" {
        return Err(FormatError::XmlParse {
            offset: 0,
            reason: format!("expected `<workbook>` root in `{workbook_path}`, found `<{}>`", wb_root.local_name()),
        });
    }

    let wb_dir = workbook_dir(&workbook_path);
    let rels_path = workbook_rels_path(&workbook_path);
    let rels = parse_relationships(archive, &rels_path, wb_dir)?;

    let shared_strings_path = rels
        .values()
        .find(|r| !r.external && r.rel_type.ends_with("/sharedStrings"))
        .map(|r| r.target.clone())
        .or_else(|| find_zip_entry(archive, DEFAULT_SHARED_STRINGS_PATH).map(|_| String::from(DEFAULT_SHARED_STRINGS_PATH)));
    let styles_path = rels
        .values()
        .find(|r| !r.external && r.rel_type.ends_with("/styles"))
        .map(|r| r.target.clone())
        .or_else(|| find_zip_entry(archive, DEFAULT_STYLES_PATH).map(|_| String::from(DEFAULT_STYLES_PATH)));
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

fn classify_builtin_num_fmt(id: u32) -> Option<XlsxDateFormatKind> {
    match id {
        // Common + locale-specific (CJK & Thai) built-in date/datetime IDs per ECMA-376 / OpenXML NumberingFormat.
        14..=17 | 22 | 27..=31 | 36 | 50..=51 | 54 | 57..=58 | 71..=75 | 79..=81 => Some(XlsxDateFormatKind::DateOrDateTime),
        // Common + locale-specific (CJK & Thai) built-in time-only IDs.
        18..=21 | 32..=33 | 45..=47 | 76..=78 => Some(XlsxDateFormatKind::TimeOnly),
        // Locale-ambiguous CJK built-in IDs: date in ja-JP/ko-KR, time-of-day in zh-CN/zh-TW.
        34..=35 | 52..=53 | 55..=56 => Some(XlsxDateFormatKind::LocaleDateOrTime),
        _ => None,
    }
}

fn classify_custom_date_format(code: &str) -> Option<XlsxDateFormatKind> {
    let mut has_date = false;
    let mut has_time = false;
    let mut has_m_date_or_time = false;
    let mut word = String::new();
    let mut chars = code.chars().peekable();
    let mut in_quotes = false;

    let flush_word = |w: &mut String, has_date: &mut bool, has_time: &mut bool, has_m: &mut bool, prev_sep: bool| {
        if w.is_empty() {
            return;
        }
        let lower = w.to_ascii_lowercase();
        let all_dt = lower.chars().all(|c| matches!(c, 'y' | 'm' | 'd' | 'h' | 's' | 'a' | 'p'));
        if all_dt && !matches!(lower.as_str(), "a" | "p" | "am" | "pm") {
            if lower.contains('y') || lower.contains('d') {
                *has_date = true;
            }
            if lower.contains('h') || lower.contains('s') {
                *has_time = true;
            }
            if lower.contains('m') && (lower.len() >= 2 || prev_sep) {
                *has_m = true;
            }
        }
        w.clear();
    };

    let mut prev_sep = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        match ch {
            '"' => {
                flush_word(&mut word, &mut has_date, &mut has_time, &mut has_m_date_or_time, prev_sep);
                in_quotes = true;
            }
            '\\' | '_' => {
                flush_word(&mut word, &mut has_date, &mut has_time, &mut has_m_date_or_time, prev_sep);
                let _ = chars.next();
            }
            '[' => {
                flush_word(&mut word, &mut has_date, &mut has_time, &mut has_m_date_or_time, prev_sep);
                let mut inner = String::new();
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                    inner.push(c);
                }
                let lower = inner.trim().to_ascii_lowercase();
                if matches!(lower.as_str(), "h" | "hh" | "m" | "mm" | "s" | "ss") {
                    has_time = true;
                }
            }
            c if c.is_ascii_alphabetic() => word.push(c),
            c => {
                let is_sep = matches!(c, ':' | '/' | '-');
                flush_word(&mut word, &mut has_date, &mut has_time, &mut has_m_date_or_time, prev_sep || is_sep);
                prev_sep = is_sep;
            }
        }
    }
    flush_word(&mut word, &mut has_date, &mut has_time, &mut has_m_date_or_time, prev_sep);

    if has_date {
        Some(XlsxDateFormatKind::DateOrDateTime)
    } else if has_time {
        Some(XlsxDateFormatKind::TimeOnly)
    } else if has_m_date_or_time {
        Some(XlsxDateFormatKind::DateOrDateTime)
    } else {
        None
    }
}

fn load_xlsx_styles(archive: &ZipArchive, styles_path: Option<&str>) -> Result<XlsxStyles, FormatError> {
    let Some(path) = styles_path else {
        return Ok(XlsxStyles::default());
    };
    let Some(bytes) = find_zip_entry(archive, path) else {
        return Ok(XlsxStyles::default());
    };
    let xml = decode_xml_entry(bytes, path)?;
    let root = parse_xml_with_limits(&xml, XmlLimits::default())?;
    let mut custom_formats: HashMap<u32, Option<XlsxDateFormatKind>> = HashMap::new();
    if let Some(num_fmts) = root.first_child("numFmts") {
        for nf in num_fmts.children_named("numFmt") {
            if let (Some(id_str), Some(code)) = (nf.attr("numFmtId"), nf.attr("formatCode"))
                && let Ok(id) = id_str.trim().parse::<u32>()
            {
                custom_formats.insert(id, classify_custom_date_format(code));
            }
        }
    }
    let mut xf_date_kinds = Vec::new();
    if let Some(cell_xfs) = root.first_child("cellXfs") {
        for xf in cell_xfs.children_named("xf").take(MAX_STYLE_XFS) {
            let apply_nf = xf.attr("applyNumberFormat").is_none_or(|v| !matches!(v.trim(), "0" | "false" | "FALSE"));
            let kind = if let Some(id_str) = xf.attr("numFmtId")
                && let Ok(id) = id_str.trim().parse::<u32>()
                && (apply_nf || id != 0)
            {
                custom_formats.get(&id).copied().flatten().or_else(|| classify_builtin_num_fmt(id))
            } else {
                None
            };
            xf_date_kinds.push(kind);
        }
    }
    Ok(XlsxStyles { xf_date_kinds })
}

fn resolve_root_workbook_path(archive: &ZipArchive) -> Result<String, FormatError> {
    if let Some(root_rels_bytes) = find_zip_entry(archive, "_rels/.rels") {
        let root_rels_xml = decode_xml_entry(root_rels_bytes, "_rels/.rels")?;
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

fn parse_relationships(archive: &ZipArchive, rels_path: &str, base_dir: &str) -> Result<HashMap<String, RelationshipTarget>, FormatError> {
    let Some(bytes) = find_zip_entry(archive, rels_path) else {
        return Err(FormatError::MissingArchiveEntry { path: rels_path.to_owned() });
    };
    let xml = decode_xml_entry(bytes, rels_path)?;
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

fn load_shared_strings(archive: &ZipArchive, shared_strings_path: Option<&str>) -> Result<Vec<String>, FormatError> {
    let Some(path) = shared_strings_path else {
        return Ok(Vec::new());
    };
    let Some(bytes) = find_zip_entry(archive, path) else {
        return Ok(Vec::new());
    };
    let xml = decode_xml_entry(bytes, path)?;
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

fn merge_anchor_range_for_import(
    parsed_range: Option<MergeRange>,
    fill_merged_cells: bool,
    skip_rows: usize,
    effective_header_rows: usize,
) -> Option<MergeRange> {
    let mr = parsed_range?;
    if fill_merged_cells {
        return Some(mr);
    }
    if effective_header_rows == 0 {
        return None;
    }
    let total_rows = mr.r2.saturating_sub(mr.r1).saturating_add(1);
    let skipped = skip_rows.min(total_rows);
    let remaining = total_rows.saturating_sub(skipped);
    let header_count = effective_header_rows.min(remaining);
    if header_count == 0 {
        return None;
    }
    let header_r1 = mr.r1.saturating_add(skipped);
    let header_r2 = header_r1.saturating_add(header_count - 1).min(mr.r2);
    Some(MergeRange { r1: header_r1, c1: mr.c1, r2: header_r2, c2: mr.c2 })
}

#[allow(clippy::too_many_arguments)]
fn parse_worksheet_xml(
    xml: &str,
    sheet_name: &str,
    shared_strings: &[String],
    styles: &XlsxStyles,
    date_1904: bool,
    parsed_range: Option<MergeRange>,
    anchor_range: Option<MergeRange>,
    cumulative_text_bytes: &mut usize,
) -> Result<ParsedWorksheet, FormatError> {
    parse_worksheet_xml_with_sparse_limit(
        xml,
        sheet_name,
        shared_strings,
        styles,
        date_1904,
        parsed_range,
        anchor_range,
        MAX_XLSX_SPARSE_MAP_BYTES,
        cumulative_text_bytes,
    )
}

#[allow(clippy::too_many_arguments)]
fn parse_worksheet_xml_with_sparse_limit(
    xml: &str,
    sheet_name: &str,
    shared_strings: &[String],
    styles: &XlsxStyles,
    date_1904: bool,
    parsed_range: Option<MergeRange>,
    anchor_range: Option<MergeRange>,
    max_sparse_bytes: usize,
    cumulative_text_bytes: &mut usize,
) -> Result<ParsedWorksheet, FormatError> {
    let merge_anchors = match anchor_range {
        Some(mr) => collect_overlapping_merge_anchors(xml, mr)?,
        None => HashSet::new(),
    };
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = true;
    let mut depth = 0_usize;
    let mut saw_root = false;
    let mut ws = ParsedWorksheet::default();

    let mut current_row_idx: Option<usize> = None;
    let mut next_row_guess: usize = 0;
    let mut next_col_in_row: usize = 0;

    let mut active_cell: Option<ActiveCellState> = None;
    let mut capture_tag = CaptureTag::None;
    let mut phonetic_depth = 0_usize;

    loop {
        let offset = reader_offset(&reader);
        let event = reader.read_event().map_err(|err| FormatError::XmlParse { offset, reason: format!("malformed worksheet XML: {err}") })?;
        match event {
            Event::Start(start) => {
                depth = enter_depth(depth)?;
                if depth == 1 {
                    saw_root = true;
                }
                handle_ws_start(
                    &start,
                    depth,
                    offset,
                    &mut current_row_idx,
                    &mut next_row_guess,
                    &mut next_col_in_row,
                    &mut active_cell,
                    &mut capture_tag,
                    &mut phonetic_depth,
                    &mut ws,
                )?;
            }
            Event::Empty(start) => {
                let _ = enter_depth(depth)?;
                if depth == 0 {
                    saw_root = true;
                }
                handle_ws_empty(
                    &start,
                    offset,
                    current_row_idx,
                    &mut next_row_guess,
                    &mut next_col_in_row,
                    &mut active_cell,
                    phonetic_depth,
                    &mut ws,
                )?;
            }
            Event::End(end) => {
                if depth == 0 {
                    return Err(FormatError::XmlParse { offset, reason: String::from("unexpected closing tag in worksheet XML") });
                }
                let name = end.local_name();
                match name.as_ref() {
                    "v" | "t" => {
                        capture_tag = CaptureTag::None;
                    }
                    "rPh" if phonetic_depth > 0 => {
                        phonetic_depth -= 1;
                    }
                    "c" => {
                        capture_tag = CaptureTag::None;
                        phonetic_depth = 0;
                        if let Some(cell_state) = active_cell.take() {
                            commit_cell(
                                cell_state,
                                sheet_name,
                                shared_strings,
                                styles,
                                date_1904,
                                parsed_range,
                                &merge_anchors,
                                max_sparse_bytes,
                                offset,
                                &mut ws,
                                cumulative_text_bytes,
                            )?;
                        }
                    }
                    "row" => {
                        current_row_idx = None;
                        next_col_in_row = 0;
                    }
                    _ => {}
                }
                depth -= 1;
            }
            Event::Text(text) => {
                if let Some(ref mut cell) = active_cell {
                    append_captured_text(cell, capture_tag, phonetic_depth, text.as_ref());
                }
            }
            Event::CData(cdata) => {
                if let Some(ref mut cell) = active_cell {
                    append_captured_text(cell, capture_tag, phonetic_depth, cdata.as_ref());
                }
            }
            Event::GeneralRef(entity) => {
                if let Some(ref mut cell) = active_cell {
                    append_captured_entity(cell, capture_tag, phonetic_depth, entity.as_ref(), offset)?;
                }
            }
            Event::DocType(_) => {
                return Err(FormatError::XmlParse { offset, reason: String::from("DOCTYPE declarations are forbidden in XLSX XML") });
            }
            Event::Eof => break,
            _ => {}
        }
    }

    if !saw_root || depth != 0 || active_cell.is_some() {
        return Err(FormatError::XmlParse {
            offset: reader_offset(&reader),
            reason: if !saw_root {
                String::from("empty worksheet XML document")
            } else {
                String::from("unexpected EOF with unclosed XML element in worksheet")
            },
        });
    }

    Ok(ws)
}

const fn is_xml_prefix_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.') || b >= 0x80
}

fn has_merge_cell_open_tag(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let mut search_from = 0_usize;
    while let Some(rel) = segment.get(search_from..).and_then(|s| s.find("mergeCell")) {
        let name_pos = search_from + rel;
        let after_name = name_pos + "mergeCell".len();
        let next_b = bytes.get(after_name).copied();
        let is_merge_tag_suffix = matches!(next_b, Some(b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>'))
            || (next_b == Some(b's') && bytes.get(after_name + 1).is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>')));
        if is_merge_tag_suffix {
            let mut tag_start = name_pos;
            if tag_start > 0 && bytes.get(tag_start - 1) == Some(&b':') {
                tag_start -= 1;
                let prefix_end = tag_start;
                while tag_start > 0 && bytes.get(tag_start - 1).is_some_and(|&b| is_xml_prefix_byte(b)) {
                    tag_start -= 1;
                }
                if tag_start == prefix_end {
                    search_from = after_name;
                    continue;
                }
            }
            if tag_start > 0 && bytes.get(tag_start - 1) == Some(&b'<') {
                return true;
            }
        }
        search_from = after_name;
    }
    false
}

/// XML 1.0 fast path locating the single `<[prefix:]mergeCells>...</[prefix:]mergeCells>` slice
/// without tokenizing `<sheetData>` when the document contains no comments, CDATA, declarations
/// (`<!`), or post-prolog processing instructions (`<?`). Returns `None` to fall back to a full
/// `quick_xml::Reader` pass on any ambiguity.
fn find_fast_merge_cells_slice(xml: &str) -> Option<(usize, &str)> {
    if xml.contains("<!") {
        return None;
    }
    let trimmed = xml.trim_start_matches([' ', '\t', '\r', '\n']);
    let after_decl = if let Some(rest) = trimmed.strip_prefix("<?xml")
        && rest.as_bytes().first().is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        && let Some((_, tail)) = rest.split_once("?>")
    {
        tail
    } else {
        trimmed
    };
    if after_decl.contains("<?") {
        return None;
    }

    let bytes = xml.as_bytes();
    let mut search_from = 0_usize;
    let mut found: Option<(usize, &str, usize)> = None;
    while let Some(rel) = xml.get(search_from..).and_then(|s| s.find("mergeCells")) {
        let name_pos = search_from + rel;
        let after_name = name_pos + "mergeCells".len();
        if bytes.get(after_name).is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>')) {
            let mut tag_start = name_pos;
            if tag_start > 0 && bytes.get(tag_start - 1) == Some(&b':') {
                tag_start -= 1;
                let prefix_end = tag_start;
                while tag_start > 0 && bytes.get(tag_start - 1).is_some_and(|&b| is_xml_prefix_byte(b)) {
                    tag_start -= 1;
                }
                if tag_start == prefix_end {
                    search_from = after_name;
                    continue;
                }
            }
            if tag_start > 0 && bytes.get(tag_start - 1) == Some(&b'<') {
                let open_lt = tag_start - 1;
                let full_name = xml.get(tag_start..after_name)?;
                found = Some((open_lt, full_name, after_name));
                break;
            }
        }
        search_from = after_name;
    }

    let (open_lt, full_name, after_name) = found?;
    let open_end_rel = crate::xml::find_xml_tag_end(xml.get(after_name..)?)?;
    let open_gt = after_name + open_end_rel;
    let is_self_closing = xml.get(after_name..open_gt)?.trim_end_matches([' ', '\t', '\r', '\n']).ends_with('/');
    let slice_end = if is_self_closing {
        open_gt + 1
    } else {
        let close_needle = format!("</{full_name}");
        let close_rel = xml.get(open_gt + 1..)?.find(&close_needle)?;
        let close_start = open_gt + 1 + close_rel;
        let after_close_name = close_start + close_needle.len();
        let close_rest = xml.get(after_close_name..)?;
        let ws_len = close_rest.bytes().take_while(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n')).count();
        if close_rest.as_bytes().get(ws_len) != Some(&b'>') {
            return None;
        }
        after_close_name + ws_len + 1
    };

    if has_merge_cell_open_tag(xml.get(..open_lt)?) || has_merge_cell_open_tag(xml.get(slice_end..)?) {
        return None;
    }
    Some((open_lt, xml.get(open_lt..slice_end)?))
}

fn collect_overlapping_merge_anchors(xml: &str, mr: MergeRange) -> Result<HashSet<(usize, usize)>, FormatError> {
    if !xml.contains("mergeCell") {
        return Ok(HashSet::new());
    }
    if let Some((base_offset, slice)) = find_fast_merge_cells_slice(xml) {
        return collect_merge_anchors_from_xml(slice, base_offset, mr);
    }
    collect_merge_anchors_from_xml(xml, 0, mr)
}

fn collect_merge_anchors_from_xml(xml: &str, base_offset: usize, mr: MergeRange) -> Result<HashSet<(usize, usize)>, FormatError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = true;
    let mut depth = 0_usize;
    let mut merge_tag_count = 0_usize;
    let mut anchors = HashSet::new();

    loop {
        let offset = base_offset.saturating_add(reader_offset(&reader));
        let event = reader.read_event().map_err(|err| FormatError::XmlParse { offset, reason: format!("malformed worksheet XML: {err}") })?;
        match event {
            Event::Start(start) => {
                depth = enter_depth(depth)?;
                if start.local_name().as_ref() == "mergeCell" {
                    if merge_tag_count >= MAX_MERGED_RANGES_PER_SHEET {
                        return Err(FormatError::ZipBomb { reason: format!("worksheet mergedCells count exceeds {MAX_MERGED_RANGES_PER_SHEET}") });
                    }
                    merge_tag_count = merge_tag_count.saturating_add(1);
                    if let Some(m) = parse_merge_cell_element(&start, offset)?
                        && m.intersects(mr)
                    {
                        anchors.insert((m.r1, m.c1));
                    }
                }
            }
            Event::Empty(start) => {
                let _ = enter_depth(depth)?;
                if start.local_name().as_ref() == "mergeCell" {
                    if merge_tag_count >= MAX_MERGED_RANGES_PER_SHEET {
                        return Err(FormatError::ZipBomb { reason: format!("worksheet mergedCells count exceeds {MAX_MERGED_RANGES_PER_SHEET}") });
                    }
                    merge_tag_count = merge_tag_count.saturating_add(1);
                    if let Some(m) = parse_merge_cell_element(&start, offset)?
                        && m.intersects(mr)
                    {
                        anchors.insert((m.r1, m.c1));
                    }
                }
            }
            Event::End(_) => {
                if depth == 0 {
                    return Err(FormatError::XmlParse { offset, reason: String::from("unexpected closing tag in worksheet XML") });
                }
                depth -= 1;
            }
            Event::DocType(_) => {
                return Err(FormatError::XmlParse { offset, reason: String::from("DOCTYPE declarations are forbidden in XLSX XML") });
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(anchors)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureTag {
    None,
    Value,
    InlineText,
}

#[derive(Debug)]
struct ActiveCellState {
    row: usize,
    col: usize,
    coord_label: Option<String>,
    cell_type: XlsxCellType,
    style_idx: Option<usize>,
    has_formula: bool,
    value_buf: String,
    inline_buf: String,
    saw_value: bool,
    saw_inline: bool,
}

#[allow(clippy::too_many_arguments)]
fn handle_ws_start(
    start: &BytesStart<'_>,
    depth: usize,
    offset: usize,
    current_row_idx: &mut Option<usize>,
    next_row_guess: &mut usize,
    next_col_in_row: &mut usize,
    active_cell: &mut Option<ActiveCellState>,
    capture_tag: &mut CaptureTag,
    phonetic_depth: &mut usize,
    ws: &mut ParsedWorksheet,
) -> Result<(), FormatError> {
    match start.local_name().as_ref() {
        "row" => {
            let row_idx = parse_row_attr(start, *next_row_guess, offset)?;
            *current_row_idx = Some(row_idx);
            *next_row_guess = row_idx.saturating_add(1);
            *next_col_in_row = 0;
        }
        "c" => {
            let row_fallback = current_row_idx.unwrap_or(*next_row_guess);
            let cell = begin_cell(start, row_fallback, next_col_in_row, offset)?;
            *active_cell = Some(cell);
            *capture_tag = CaptureTag::None;
            *phonetic_depth = 0;
        }
        "f" if active_cell.is_some() => {
            if let Some(cell) = active_cell.as_mut() {
                cell.has_formula = true;
            }
        }
        "v" if active_cell.is_some() => {
            if let Some(cell) = active_cell.as_mut() {
                cell.saw_value = true;
            }
            *capture_tag = CaptureTag::Value;
        }
        "rPh" if active_cell.is_some() => {
            *phonetic_depth = phonetic_depth.saturating_add(1);
        }
        "t" if active_cell.is_some() && *phonetic_depth == 0 => {
            if let Some(cell) = active_cell.as_mut() {
                cell.saw_inline = true;
            }
            *capture_tag = CaptureTag::InlineText;
        }
        "mergeCell" if depth <= MAX_XML_DEPTH => {
            record_merge_cell(start, offset, ws)?;
        }
        _ => {}
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_ws_empty(
    start: &BytesStart<'_>,
    offset: usize,
    current_row_idx: Option<usize>,
    next_row_guess: &mut usize,
    next_col_in_row: &mut usize,
    active_cell: &mut Option<ActiveCellState>,
    phonetic_depth: usize,
    ws: &mut ParsedWorksheet,
) -> Result<(), FormatError> {
    match start.local_name().as_ref() {
        "row" => {
            let row_idx = parse_row_attr(start, *next_row_guess, offset)?;
            *next_row_guess = row_idx.saturating_add(1);
        }
        "c" => {
            let row_fallback = current_row_idx.unwrap_or(*next_row_guess);
            let _ = begin_cell(start, row_fallback, next_col_in_row, offset)?;
        }
        "f" if active_cell.is_some() => {
            if let Some(cell) = active_cell.as_mut() {
                cell.has_formula = true;
            }
        }
        "v" if active_cell.is_some() => {
            if let Some(cell) = active_cell.as_mut() {
                cell.saw_value = true;
            }
        }
        "t" if active_cell.is_some() && phonetic_depth == 0 => {
            if let Some(cell) = active_cell.as_mut() {
                cell.saw_inline = true;
            }
        }
        "mergeCell" => {
            record_merge_cell(start, offset, ws)?;
        }
        _ => {}
    }
    Ok(())
}

fn parse_row_attr(start: &BytesStart<'_>, guess: usize, offset: usize) -> Result<usize, FormatError> {
    if let Some(raw_r) = find_attr(start, "r", offset)? {
        let r_one_based: usize =
            raw_r.trim().parse().map_err(|_| FormatError::XmlParse { offset, reason: format!("invalid worksheet `<row r=\"{raw_r}\">`") })?;
        if r_one_based == 0 {
            return Err(FormatError::XmlParse { offset, reason: String::from("worksheet `<row r=\"0\">` must be >= 1") });
        }
        if r_one_based > MAX_XLSX_SPARSE_ROW {
            return Err(FormatError::Doc(DocError::TooManyRows { count: r_one_based, max: MAX_ROWS }));
        }
        return Ok(r_one_based - 1);
    }
    if guess >= MAX_XLSX_SPARSE_ROW {
        return Err(FormatError::Doc(DocError::TooManyRows { count: guess.saturating_add(1), max: MAX_ROWS }));
    }
    Ok(guess)
}

impl ActiveCellState {
    fn coord_label(&self) -> String {
        self.coord_label.clone().unwrap_or_else(|| format!("R{}C{}", self.row.saturating_add(1), self.col.saturating_add(1)))
    }

    fn into_coord_label(self) -> String {
        self.coord_label.unwrap_or_else(|| format!("R{}C{}", self.row.saturating_add(1), self.col.saturating_add(1)))
    }
}

fn begin_cell(start: &BytesStart<'_>, row_fallback: usize, next_col_in_row: &mut usize, offset: usize) -> Result<ActiveCellState, FormatError> {
    let raw_ref = find_attr(start, "r", offset)?;
    let raw_type = find_attr(start, "t", offset)?;
    let raw_style = find_attr(start, "s", offset)?;
    let style_idx = raw_style.and_then(|s| s.trim().parse::<usize>().ok());
    let (row, col, coord_label) = match raw_ref {
        Some(r_str) => {
            let (col_idx, opt_row) = parse_cell_ref(&r_str, offset)?;
            let row_idx = opt_row.unwrap_or(row_fallback);
            if row_idx >= MAX_XLSX_SPARSE_ROW {
                return Err(FormatError::Doc(DocError::TooManyRows { count: row_idx.saturating_add(1), max: MAX_ROWS }));
            }
            *next_col_in_row = col_idx.saturating_add(1);
            (row_idx, col_idx, Some(r_str))
        }
        None => {
            let col_idx = *next_col_in_row;
            if row_fallback >= MAX_XLSX_SPARSE_ROW {
                return Err(FormatError::Doc(DocError::TooManyRows { count: row_fallback.saturating_add(1), max: MAX_ROWS }));
            }
            if col_idx >= MAX_XLSX_SPARSE_COL {
                return Err(FormatError::Doc(DocError::TooManyDataSets { count: col_idx.saturating_add(1), max: MAX_DATA_SETS }));
            }
            *next_col_in_row = col_idx.saturating_add(1);
            (row_fallback, col_idx, None)
        }
    };

    Ok(ActiveCellState {
        row,
        col,
        coord_label,
        cell_type: XlsxCellType::from_attr(raw_type.as_deref()),
        style_idx,
        has_formula: false,
        value_buf: String::new(),
        inline_buf: String::new(),
        saw_value: false,
        saw_inline: false,
    })
}

fn reserve_text_bytes(total: &mut usize, added: usize, ctx: &str) -> Result<(), FormatError> {
    let next = total.checked_add(added).ok_or_else(|| FormatError::ZipBomb { reason: format!("{ctx} decoded text size overflow") })?;
    if next > MAX_IMPORT_TEXT_BYTES {
        return Err(FormatError::ZipBomb { reason: format!("{ctx} decoded text exceeds {MAX_IMPORT_TEXT_BYTES} byte limit") });
    }
    *total = next;
    Ok(())
}

fn parse_merge_cell_element(start: &BytesStart<'_>, offset: usize) -> Result<Option<MergeRange>, FormatError> {
    let Some(ref_attr) = find_attr(start, "ref", offset)? else {
        return Ok(None);
    };
    let (start_ref, end_ref) = ref_attr.split_once(':').unwrap_or((&ref_attr, &ref_attr));
    let (c1, Some(r1)) = parse_cell_ref(start_ref.trim(), offset)? else {
        return Err(FormatError::XmlParse { offset, reason: format!("invalid mergeCell ref `{ref_attr}`") });
    };
    let (c2, Some(r2)) = parse_cell_ref(end_ref.trim(), offset)? else {
        return Err(FormatError::XmlParse { offset, reason: format!("invalid mergeCell ref `{ref_attr}`") });
    };
    Ok(Some(MergeRange { r1: r1.min(r2), c1: c1.min(c2), r2: r1.max(r2), c2: c1.max(c2) }))
}

fn record_merge_cell(start: &BytesStart<'_>, offset: usize, ws: &mut ParsedWorksheet) -> Result<(), FormatError> {
    if ws.merge_tag_count >= MAX_MERGED_RANGES_PER_SHEET {
        return Err(FormatError::ZipBomb { reason: format!("worksheet mergedCells count exceeds {MAX_MERGED_RANGES_PER_SHEET}") });
    }
    ws.merge_tag_count = ws.merge_tag_count.saturating_add(1);
    if let Some(range) = parse_merge_cell_element(start, offset)?
        && ws.seen_merges.insert(range)
    {
        ws.merges.push(range);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn commit_cell(
    state: ActiveCellState,
    sheet_name: &str,
    shared_strings: &[String],
    styles: &XlsxStyles,
    date_1904: bool,
    parsed_range: Option<MergeRange>,
    merge_anchors: &HashSet<(usize, usize)>,
    max_sparse_bytes: usize,
    offset: usize,
    ws: &mut ParsedWorksheet,
    cumulative_text_bytes: &mut usize,
) -> Result<(), FormatError> {
    let in_range = parsed_range.is_none_or(|mr| mr.contains(state.row, state.col));
    if !in_range && !merge_anchors.contains(&(state.row, state.col)) {
        return Ok(());
    }
    let max_cols = MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS).saturating_add(4);
    if !in_range && (state.row >= MAX_XLSX_SPARSE_ROW || state.col >= MAX_XLSX_SPARSE_COL) {
        return Ok(());
    }
    let mut precharged_text_bytes = false;
    let mut date_time_kind: Option<XlsxDateFormatKind> = None;
    let (cell, has_stored_cache) = match state.cell_type {
        XlsxCellType::SharedString => {
            if !state.saw_value {
                (Cell::empty(), false)
            } else {
                let idx_raw = state.value_buf.trim();
                if idx_raw.is_empty() {
                    (Cell::empty(), false)
                } else {
                    let idx: usize = idx_raw.parse().map_err(|_| FormatError::XmlParse {
                        offset,
                        reason: format!("invalid shared string index `{idx_raw}` in cell {}", state.coord_label()),
                    })?;
                    let text = shared_strings.get(idx).ok_or_else(|| FormatError::XmlParse {
                        offset,
                        reason: format!(
                            "shared string index {idx} out of bounds (table len {}) in cell {}",
                            shared_strings.len(),
                            state.coord_label()
                        ),
                    })?;
                    // Charge cumulative workbook text bytes BEFORE cloning to prevent shared-string OOM amplification.
                    reserve_text_bytes(cumulative_text_bytes, text.len(), "workbook")?;
                    precharged_text_bytes = true;
                    (Cell::text(text.clone()), true)
                }
            }
        }
        XlsxCellType::InlineString => {
            if !state.saw_inline {
                (Cell::empty(), false)
            } else {
                (Cell::text(decode_ooxml_escapes(&state.inline_buf)), true)
            }
        }
        XlsxCellType::FormulaString => {
            if !state.saw_value {
                (Cell::empty(), false)
            } else {
                (Cell::text(decode_ooxml_escapes(&state.value_buf)), true)
            }
        }
        XlsxCellType::Boolean => {
            if !state.saw_value {
                (Cell::empty(), false)
            } else {
                let trimmed = state.value_buf.trim();
                if trimmed.is_empty() {
                    (Cell::empty(), false)
                } else if trimmed == "1" || trimmed.eq_ignore_ascii_case("true") {
                    (Cell::text("TRUE"), true)
                } else if trimmed == "0" || trimmed.eq_ignore_ascii_case("false") {
                    (Cell::text("FALSE"), true)
                } else {
                    if in_range {
                        ws.coerced_numeric_cells.record(cumulative_text_bytes, || state.coord_label())?;
                    }
                    (Cell::text(trimmed.to_owned()), true)
                }
            }
        }
        XlsxCellType::Error => {
            if !state.saw_value {
                (Cell::empty(), false)
            } else {
                let err_txt = state.value_buf.trim();
                if err_txt.is_empty() {
                    (Cell::empty(), false)
                } else {
                    if in_range {
                        ws.error_cells.record(cumulative_text_bytes, || format!("{}={err_txt}", state.coord_label()))?;
                    }
                    (Cell::text(err_txt.to_owned()), true)
                }
            }
        }
        XlsxCellType::IsoDate => {
            if !state.saw_value {
                (Cell::empty(), false)
            } else {
                let txt = state.value_buf.trim();
                if txt.is_empty() {
                    (Cell::empty(), false)
                } else {
                    date_time_kind = Some(XlsxDateFormatKind::DateOrDateTime);
                    (Cell::text(txt.to_owned()), true)
                }
            }
        }
        XlsxCellType::Numeric => {
            if !state.saw_value {
                (Cell::empty(), false)
            } else {
                let raw = state.value_buf.trim();
                if raw.is_empty() {
                    (Cell::empty(), false)
                } else if let Ok(v) = raw.parse::<f64>()
                    && v.is_finite()
                {
                    let date_kind = state.style_idx.and_then(|s| styles.xf_date_kinds.get(s).copied().flatten()).map(|dk| match dk {
                        XlsxDateFormatKind::LocaleDateOrTime => {
                            if v.abs() >= 1.0 {
                                XlsxDateFormatKind::DateOrDateTime
                            } else {
                                XlsxDateFormatKind::TimeOnly
                            }
                        }
                        other => other,
                    });
                    if let Some(dk) = date_kind {
                        date_time_kind = Some(dk);
                        let normalized = if date_1904 && dk == XlsxDateFormatKind::DateOrDateTime { v + EXCEL_1904_TO_1900_DAY_OFFSET } else { v };
                        (Cell::number(normalized), true)
                    } else {
                        (Cell::number(v), true)
                    }
                } else {
                    if in_range {
                        ws.coerced_numeric_cells.record(cumulative_text_bytes, || state.coord_label())?;
                    }
                    (Cell::text(raw.to_owned()), true)
                }
            }
        }
    };

    if in_range && state.has_formula {
        if has_stored_cache {
            ws.cached_formula_cells = ws.cached_formula_cells.saturating_add(1);
        } else {
            // A formula without a usable stored result is not a blank cell: the workbook was saved
            // without calculating it (common for files written by scripts). Record it so the import can say so.
            ws.uncached_formula_cells.record(cumulative_text_bytes, || state.coord_label())?;
        }
    }

    if cell.is_empty() {
        return Ok(());
    }

    if !precharged_text_bytes && let CellValue::Text(ref s) = cell.value {
        reserve_text_bytes(cumulative_text_bytes, s.len(), "workbook")?;
    }

    if parsed_range.is_none() {
        if state.row >= MAX_ROWS {
            return Err(FormatError::WorksheetRangeExceeded {
                sheet_name: sheet_name.to_owned(),
                cell: state.into_coord_label(),
                detail: format!("exceeds maximum row count ({MAX_ROWS})"),
            });
        }
        if state.col >= max_cols {
            return Err(FormatError::WorksheetRangeExceeded {
                sheet_name: sheet_name.to_owned(),
                cell: state.into_coord_label(),
                detail: format!("exceeds maximum column count ({max_cols})"),
            });
        }
    }

    let coord = (state.row, state.col);
    let is_new_coord = ws.insert_sparse_cell(coord, cell, max_sparse_bytes)?;
    if in_range {
        if is_new_coord && let Some(dk) = date_time_kind {
            ws.date_time_cells.push((state.row, state.col, dk));
        }
        ws.max_row = Some(ws.max_row.map_or(state.row, |cur| cur.max(state.row)));
        ws.max_col = Some(ws.max_col.map_or(state.col, |cur| cur.max(state.col)));
    }
    Ok(())
}

/// Parse an Excel A1-style reference like `"C5"` into `(0-based col, Some(0-based row))`.
fn parse_cell_ref(raw: &str, offset: usize) -> Result<(usize, Option<usize>), FormatError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(FormatError::XmlParse { offset, reason: String::from("empty cell reference") });
    }
    let mut col = 0_usize;
    let mut saw_col = false;
    let mut split_idx = trimmed.len();
    for (idx, b) in trimmed.bytes().enumerate() {
        if b.is_ascii_alphabetic() {
            saw_col = true;
            let val = usize::from(b.to_ascii_uppercase() - b'A') + 1;
            col = col
                .checked_mul(26)
                .and_then(|c| c.checked_add(val))
                .ok_or_else(|| FormatError::XmlParse { offset, reason: format!("column overflow in `{raw}`") })?;
        } else {
            split_idx = idx;
            break;
        }
    }
    if !saw_col || col == 0 {
        return Err(FormatError::XmlParse { offset, reason: format!("missing column letters in cell reference `{raw}`") });
    }
    if col > MAX_XLSX_SPARSE_COL {
        return Err(FormatError::Doc(DocError::TooManyDataSets { count: col, max: MAX_DATA_SETS }));
    }
    let row_part = trimmed.get(split_idx..).unwrap_or("");
    let row = if row_part.is_empty() {
        None
    } else {
        let r_one_based: usize =
            row_part.parse().map_err(|_| FormatError::XmlParse { offset, reason: format!("invalid row index in cell reference `{raw}`") })?;
        if r_one_based == 0 {
            return Err(FormatError::XmlParse { offset, reason: format!("row index 0 in cell reference `{raw}` must be >= 1") });
        }
        if r_one_based > MAX_XLSX_SPARSE_ROW {
            return Err(FormatError::Doc(DocError::TooManyRows { count: r_one_based, max: MAX_ROWS }));
        }
        Some(r_one_based - 1)
    };
    Ok((col - 1, row))
}

fn append_captured_text(cell: &mut ActiveCellState, capture_tag: CaptureTag, phonetic_depth: usize, text: &str) {
    match capture_tag {
        CaptureTag::None => {}
        CaptureTag::Value => cell.value_buf.push_str(text),
        CaptureTag::InlineText if phonetic_depth == 0 => cell.inline_buf.push_str(text),
        CaptureTag::InlineText => {}
    }
}

fn append_captured_entity(
    cell: &mut ActiveCellState,
    capture_tag: CaptureTag,
    phonetic_depth: usize,
    entity_name: &str,
    offset: usize,
) -> Result<(), FormatError> {
    match capture_tag {
        CaptureTag::None => Ok(()),
        CaptureTag::Value => append_entity(&mut cell.value_buf, entity_name, offset),
        CaptureTag::InlineText if phonetic_depth == 0 => append_entity(&mut cell.inline_buf, entity_name, offset),
        CaptureTag::InlineText => Ok(()),
    }
}

fn find_attr(start: &BytesStart<'_>, target_local: &str, offset: usize) -> Result<Option<String>, FormatError> {
    for attr_res in start.attributes().with_checks(false) {
        let attr = attr_res.map_err(|err| FormatError::XmlParse { offset, reason: format!("malformed XML attribute: {err}") })?;
        if attr.key.local_name().as_ref() == target_local {
            return decode_xml_entities(attr.value.as_ref(), offset).map(Some);
        }
    }
    Ok(None)
}

fn append_entity(dst: &mut String, entity_name: &str, offset: usize) -> Result<(), FormatError> {
    let wrapped = format!("&{entity_name};");
    let decoded = decode_xml_entities(&wrapped, offset)?;
    dst.push_str(&decoded);
    Ok(())
}

fn enter_depth(current: usize) -> Result<usize, FormatError> {
    let next = current.saturating_add(1);
    if next > MAX_XML_DEPTH {
        return Err(FormatError::XmlDepthExceeded { depth: next, max: MAX_XML_DEPTH });
    }
    Ok(next)
}

fn reader_offset(reader: &Reader<&[u8]>) -> usize {
    usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX)
}

fn decode_ooxml_escapes(raw: &str) -> String {
    if !raw.contains("_x") {
        return raw.to_owned();
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut idx = 0_usize;
    while idx < bytes.len() {
        if bytes.get(idx..idx + 7).is_some_and(|win| {
            win.first() == Some(&b'_')
                && win.get(1) == Some(&b'x')
                && win.get(6) == Some(&b'_')
                && win.get(2..6).is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
        }) && let Some(hex_str) = raw.get(idx + 2..idx + 6)
            && let Ok(code) = u32::from_str_radix(hex_str, 16)
            && let Some(ch) = char::from_u32(code)
            && (ch == '\r' || ch == '\n' || ch == '\t' || ch == '_' || !ch.is_control())
        {
            out.push(ch);
            idx += 7;
            continue;
        }
        if let Some(rest) = raw.get(idx..)
            && let Some(ch) = rest.chars().next()
        {
            out.push(ch);
            idx += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn emit_worksheet_warnings(
    sheet_name: &str,
    ws: &ParsedWorksheet,
    header_rows: usize,
    fill_merged_cells: bool,
    parsed_range: Option<MergeRange>,
    warnings: &mut Vec<ImportWarning>,
) {
    if ws.cached_formula_cells > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            sheet_name,
            format!("worksheet `{sheet_name}` contained {} formula cell(s); imported their stored results", ws.cached_formula_cells),
        ));
    }
    if !ws.uncached_formula_cells.is_empty() {
        let more = if ws.uncached_formula_cells.count() > ws.uncached_formula_cells.samples().len() { ", ..." } else { "" };
        warnings.push(ImportWarning::new(
            ImportWarningKind::MissingCachedValue,
            sheet_name,
            format!(
                "worksheet `{sheet_name}` contained {} formula cell(s) without a stored result (first: {}{more}); \
                 they were imported as empty cells. Open the workbook in a spreadsheet application, recalculate, \
                 save it, and import again.",
                ws.uncached_formula_cells.count(),
                ws.uncached_formula_cells.samples().join(", ")
            ),
        ));
    }
    if !ws.error_cells.is_empty() {
        let sample = ws.error_cells.first().unwrap_or_default();
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            sheet_name,
            format!("worksheet `{sheet_name}` contained {} error cell(s) (first: {sample})", ws.error_cells.count()),
        ));
    }
    if !ws.coerced_numeric_cells.is_empty() {
        let sample = ws.coerced_numeric_cells.first().unwrap_or_default();
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            sheet_name,
            format!(
                "worksheet `{sheet_name}` had {} non-finite/non-numeric value(s) kept as text (first: {sample})",
                ws.coerced_numeric_cells.count()
            ),
        ));
    }
    let body_merges = ws
        .merges
        .iter()
        .filter(|m| {
            let in_range = parsed_range.is_none_or(|mr| m.intersects(mr));
            let body_lo = parsed_range.map_or(header_rows, |mr| mr.r1.saturating_add(header_rows));
            in_range && m.r2 >= body_lo
        })
        .count();
    if body_merges > 0 {
        if fill_merged_cells {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_name,
                format!("worksheet `{sheet_name}` expanded {body_merges} merged range(s) in data rows from their top-left cell values"),
            ));
        } else {
            warnings.push(ImportWarning::new(
                ImportWarningKind::IgnoredSection,
                sheet_name,
                format!("worksheet `{sheet_name}` had {body_merges} merged range(s) in data rows; kept top-left cell values"),
            ));
        }
    }
}

fn excel_col_label(col: usize) -> String {
    let mut n = col + 1;
    let mut letters = Vec::new();
    while n > 0 {
        let rem = (n - 1) % 26;
        letters.push((b'A' + rem as u8) as char);
        n = (n - 1) / 26;
    }
    letters.iter().rev().collect()
}

fn format_a1_coord(row: usize, col: usize) -> String {
    format!("{}{}", excel_col_label(col), row + 1)
}

#[allow(clippy::too_many_arguments)]
fn emit_date_time_column_warning(
    sheet_info: &XlsxSheetInfo,
    ws: &ParsedWorksheet,
    date_1904: bool,
    data_row_lo: usize,
    col_lo: usize,
    total_cols: usize,
    headers: &[String],
    warnings: &mut Vec<ImportWarning>,
) {
    if ws.date_time_cells.is_empty() {
        return;
    }
    let mut cols: BTreeSet<usize> = BTreeSet::new();
    for &(r, c, _) in &ws.date_time_cells {
        if r >= data_row_lo && c >= col_lo && c < col_lo.saturating_add(total_cols) {
            cols.insert(c - col_lo);
        }
    }
    if cols.is_empty() {
        return;
    }
    let col_names: Vec<String> = cols
        .into_iter()
        .map(|c_rel| {
            headers
                .get(c_rel)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("Column {}", excel_col_label(col_lo + c_rel)), str::to_owned)
        })
        .collect();
    let epoch_note = if date_1904 {
        "1904 date system (date serials normalized by +1462 days to the 1900 serial epoch)"
    } else {
        "1900 date system (numeric day/fraction serials)"
    };
    warnings.push(ImportWarning::new(
        ImportWarningKind::CoercedValue,
        &sheet_info.name,
        format!("worksheet `{}` imported Excel date/time column(s) ({}) using the {epoch_note}", sheet_info.name, col_names.join(", "),),
    ));
}

fn find_gap_cutoff(sorted_indices: &[usize], min_gap: usize) -> Option<usize> {
    sorted_indices.windows(2).rev().find_map(|w| match w {
        [prev, next] if next.saturating_sub(*prev) >= min_gap => Some(*next),
        _ => None,
    })
}

fn emit_stray_far_cell_warning(sheet_name: &str, ws: &ParsedWorksheet, total_rows: usize, total_cols: usize, warnings: &mut Vec<ImportWarning>) {
    if ws.cells.len() < 2 {
        return;
    }
    let total_grid = total_rows.saturating_mul(total_cols);
    if total_grid < 500 || ws.cells.len().saturating_mul(10) > total_grid {
        return;
    }
    let occ_rows: Vec<usize> = ws.cells.keys().map(|&(r, _)| r).collect::<BTreeSet<_>>().into_iter().collect();
    let occ_cols: Vec<usize> = ws.cells.keys().map(|&(_, c)| c).collect::<BTreeSet<_>>().into_iter().collect();

    let stray_row_start = find_gap_cutoff(&occ_rows, 50);
    let stray_col_start = find_gap_cutoff(&occ_cols, 10);

    let mut stray_pairs: Vec<(usize, usize)> = Vec::new();
    for &(r, c) in ws.cells.keys() {
        let in_stray_row = stray_row_start.is_some_and(|r_cut| r >= r_cut);
        let in_stray_col = stray_col_start.is_some_and(|c_cut| c >= c_cut);
        if in_stray_row || in_stray_col {
            stray_pairs.push((r, c));
            if stray_pairs.len() > 5 {
                return;
            }
        }
    }
    if stray_pairs.is_empty() || stray_pairs.len().saturating_mul(2) >= ws.cells.len() {
        return;
    }
    stray_pairs.sort_unstable();
    let stray_coords: Vec<String> = stray_pairs.into_iter().map(|(r, c)| format_a1_coord(r, c)).collect();
    warnings.push(ImportWarning::new(
        ImportWarningKind::IgnoredSection,
        sheet_name,
        format!(
            "worksheet `{sheet_name}` imported a mostly empty {total_rows}x{total_cols} area due to isolated distant cell(s): {} (specify `cell_range` to import only the dense table)",
            stray_coords.join(", "),
        ),
    ));
}

struct WorksheetBuildOutput {
    sheets: Vec<DataSheet>,
    info_sheet: Option<curvebook_doc::InfoSheet>,
}

fn parse_a1_cell_range(raw: &str) -> Result<MergeRange, FormatError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(FormatError::InvalidPipeline { reason: String::from("`cell_range` cannot be empty") });
    }
    let (start_raw, end_raw) = trimmed.split_once(':').unwrap_or((trimmed, trimmed));
    let (c1, Some(r1)) = parse_cell_ref(start_raw.trim(), 0)? else {
        return Err(FormatError::InvalidPipeline {
            reason: format!("invalid `cell_range` start reference `{start_raw}` (expected A1 notation like `B4:M11`)"),
        });
    };
    let (c2, Some(r2)) = parse_cell_ref(end_raw.trim(), 0)? else {
        return Err(FormatError::InvalidPipeline {
            reason: format!("invalid `cell_range` end reference `{end_raw}` (expected A1 notation like `B4:M11`)"),
        });
    };
    let mr = MergeRange { r1: r1.min(r2), c1: c1.min(c2), r2: r1.max(r2), c2: c1.max(c2) };
    let rows = mr.r2 - mr.r1 + 1;
    let cols = mr.c2 - mr.c1 + 1;
    validate_rows(rows)?;
    let max_cols = MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS).saturating_add(4);
    if cols > max_cols {
        return Err(FormatError::Doc(DocError::TooManyDataSets { count: cols, max: MAX_DATA_SETS }));
    }
    let cells = rows.checked_mul(cols).ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("`cell_range` dimensions overflow") })?;
    if cells > MAX_IMPORT_CELLS {
        return Err(FormatError::Doc(DocError::TooManyCells { count: cells, max: MAX_IMPORT_CELLS }));
    }
    Ok(mr)
}

fn expand_merged_cells(ws: &mut ParsedWorksheet, parsed_range: Option<MergeRange>, cumulative_text_bytes: &mut usize) -> Result<(), FormatError> {
    expand_merged_cells_with_sparse_limit(ws, parsed_range, MAX_XLSX_SPARSE_MAP_BYTES, cumulative_text_bytes)
}

fn expand_merged_cells_with_sparse_limit(
    ws: &mut ParsedWorksheet,
    parsed_range: Option<MergeRange>,
    max_sparse_bytes: usize,
    cumulative_text_bytes: &mut usize,
) -> Result<(), FormatError> {
    let merges = ws.merges.clone();
    let max_cols = MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS).saturating_add(4);
    let mut added = 0_usize;
    for m in merges {
        if let Some(mr) = parsed_range
            && !m.intersects(mr)
        {
            continue;
        }
        let Some(anchor) = ws.cells.get(&(m.r1, m.c1)).cloned() else {
            continue;
        };
        if anchor.is_empty() {
            continue;
        }
        let (r_start, r_end, c_start, c_end) = match parsed_range {
            Some(mr) => (m.r1.max(mr.r1), m.r2.min(mr.r2), m.c1.max(mr.c1), m.c2.min(mr.c2)),
            None => (m.r1, m.r2, m.c1, m.c2),
        };
        if r_end >= MAX_ROWS {
            return Err(FormatError::Doc(DocError::TooManyRows { count: r_end + 1, max: MAX_ROWS }));
        }
        if c_end >= max_cols {
            return Err(FormatError::Doc(DocError::TooManyDataSets { count: c_end + 1, max: MAX_DATA_SETS }));
        }
        let span_r = r_end.saturating_sub(r_start).saturating_add(1);
        let span_c = c_end.saturating_sub(c_start).saturating_add(1);
        let span_cells = span_r
            .checked_mul(span_c)
            .ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("merged cell range dimensions overflow") })?;
        added = added.saturating_add(span_cells);
        if added > MAX_IMPORT_CELLS {
            return Err(FormatError::Doc(DocError::TooManyCells { count: added, max: MAX_IMPORT_CELLS }));
        }
        let text_len = match &anchor.value {
            CellValue::Text(s) => s.len(),
            CellValue::Empty | CellValue::Number(_) => 0,
        };
        for r in r_start..=r_end {
            for c in c_start..=c_end {
                if (r, c) == (m.r1, m.c1) || ws.cells.contains_key(&(r, c)) {
                    continue;
                }
                if text_len > 0 {
                    reserve_text_bytes(cumulative_text_bytes, text_len, "expanded merged cells")?;
                }
                let _ = ws.insert_sparse_cell((r, c), anchor.clone(), max_sparse_bytes)?;
            }
        }
        ws.max_row = Some(ws.max_row.map_or(r_end, |cur| cur.max(r_end)));
        ws.max_col = Some(ws.max_col.map_or(c_end, |cur| cur.max(c_end)));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_datasheets_from_worksheet(
    sheet_info: &XlsxSheetInfo,
    sheet_title: &str,
    ws: &mut ParsedWorksheet,
    date_1904: bool,
    opts: &XlsxImportOptions,
    parsed_range: Option<MergeRange>,
    effective_header_rows: usize,
    used_ids: &mut HashSet<String>,
    cumulative_text_bytes: &mut usize,
    warnings: &mut Vec<ImportWarning>,
) -> Result<WorksheetBuildOutput, FormatError> {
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
        let preamble = extract_preamble_info(&raw_skipped, '.');
        if preamble.is_empty() {
            None
        } else {
            let info_id = make_unique_sheet_id(&format!("{}-info", sheet_info.name), sheet_info.index, used_ids);
            let info_title = clamp_title(&format!("{sheet_title} — Info"), "info sheet", warnings);
            build_preamble_info_sheet(info_id, info_title, &preamble, Vec::new())?
        }
    } else {
        None
    };

    let remaining_rows = total_rows.saturating_sub(skipped);
    let header_count = effective_header_rows.min(remaining_rows);
    let headers = extract_xlsx_headers_window(ws, row_lo + skipped, col_lo, header_count, total_cols, cumulative_text_bytes)?;
    emit_date_time_column_warning(sheet_info, ws, date_1904, row_lo + skipped + header_count, col_lo, total_cols, &headers, warnings);
    if parsed_range.is_none() {
        emit_stray_far_cell_warning(&sheet_info.name, ws, total_rows, total_cols, warnings);
    }
    let data_start_rel = skipped + header_count;
    let data_row_count = total_rows.saturating_sub(data_start_rel);
    validate_rows(data_row_count)?;

    let mut data_rows: Vec<Vec<Cell>> = Vec::with_capacity(data_row_count);
    for r_rel in data_start_rel..total_rows {
        let r_abs = row_lo + r_rel;
        let mut row_cells = Vec::with_capacity(total_cols);
        for c_rel in 0..total_cols {
            let c_abs = col_lo + c_rel;
            row_cells.push(ws.cells.remove(&(r_abs, c_abs)).unwrap_or_else(Cell::empty));
        }
        data_rows.push(row_cells);
    }

    if let Some(disc_col) = opts.split_by_column {
        if disc_col >= total_cols {
            return Err(FormatError::InvalidPipeline {
                reason: format!("`split_by_column` index {disc_col} is out of bounds for {total_cols}-column worksheet `{}`", sheet_info.name),
            });
        }
        let mut block_order: Vec<String> = Vec::new();
        let mut block_rows_map: HashMap<String, Vec<Vec<Cell>>> = HashMap::new();
        let mut unlabeled_rows = 0_usize;
        for mut row in data_rows {
            if row.iter().all(|c| cell_as_label(c).is_empty()) {
                continue;
            }
            let key = row.get(disc_col).map(cell_as_label).unwrap_or_default();
            if key.is_empty() {
                unlabeled_rows = unlabeled_rows.saturating_add(1);
                continue;
            }
            if disc_col < row.len() {
                row.remove(disc_col);
            }
            if !block_rows_map.contains_key(&key) {
                block_order.push(key.clone());
            }
            block_rows_map.entry(key).or_default().push(row);
        }
        if unlabeled_rows > 0 {
            warnings.push(ImportWarning::new(
                ImportWarningKind::IgnoredSection,
                &sheet_info.name,
                format!("skipped {unlabeled_rows} non-empty row(s) with an empty value in `split_by_column` {disc_col}"),
            ));
        }
        if block_order.is_empty() {
            return Err(FormatError::InvalidPipeline {
                reason: format!("`split_by_column` {disc_col} produced no non-empty blocks in worksheet `{}`", sheet_info.name),
            });
        }
        let mut split_headers = headers;
        if disc_col < split_headers.len() {
            split_headers.remove(disc_col);
        }
        let eff_cols = total_cols.saturating_sub(1);
        let base_slug = sheet_base_slug(&sheet_info.name, sheet_info.index);
        let mut sheets = Vec::with_capacity(block_order.len());
        for block_label in block_order {
            let block_rows = block_rows_map.remove(&block_label).unwrap_or_default();
            let block_id = make_deterministic_split_id(&base_slug, &block_label, used_ids);
            let block_title = clamp_title(&format!("{sheet_title} — {block_label}"), "worksheet", warnings);
            let ds = finalize_xlsx_datasheet(block_id, block_title, &split_headers, &block_rows, eff_cols, opts)?;
            sheets.push(ds);
        }
        return Ok(WorksheetBuildOutput { sheets, info_sheet });
    }

    let (eff_headers, eff_rows, eff_cols) = if let Some(ref rm) = opts.row_match {
        if rm.column >= total_cols {
            return Err(FormatError::InvalidPipeline {
                reason: format!("`row_match.column` index {} is out of bounds for {total_cols}-column worksheet `{}`", rm.column, sheet_info.name),
            });
        }
        let needle = rm.equals.trim();
        let mut kept_rows = Vec::new();
        for mut row in data_rows {
            let matches = row.get(rm.column).is_some_and(|cell| cell_as_label(cell) == needle);
            if !matches {
                continue;
            }
            if rm.drop_column && rm.column < row.len() {
                row.remove(rm.column);
            }
            kept_rows.push(row);
        }
        let mut h = headers;
        let cols_out = if rm.drop_column {
            if rm.column < h.len() {
                h.remove(rm.column);
            }
            total_cols.saturating_sub(1)
        } else {
            total_cols
        };
        (h, kept_rows, cols_out)
    } else {
        (headers, data_rows, total_cols)
    };

    let sheet_id = make_unique_sheet_id(&sheet_info.name, sheet_info.index, used_ids);
    let ds = finalize_xlsx_datasheet(sheet_id, sheet_title.to_owned(), &eff_headers, &eff_rows, eff_cols, opts)?;
    Ok(WorksheetBuildOutput { sheets: vec![ds], info_sheet })
}

fn finalize_xlsx_datasheet(
    sheet_id: SheetId,
    title: String,
    headers: &[String],
    data_rows: &[Vec<Cell>],
    total_cols: usize,
    opts: &XlsxImportOptions,
) -> Result<DataSheet, FormatError> {
    let target_kind = opts.table_kind.unwrap_or_else(|| infer_xlsx_table_kind(data_rows, total_cols, opts));
    let subcolumn_mode = effective_subcolumn_mode(target_kind, opts.subcolumn_mode);
    subcolumn_mode.validate()?;
    if !target_kind.allows_subcolumn_mode(subcolumn_mode) {
        return Err(FormatError::Doc(DocError::IncompatibleSubcolumnMode { archetype: target_kind, mode: subcolumn_mode }));
    }
    assemble_datasheet(sheet_id, title, target_kind, subcolumn_mode, opts.has_row_titles, headers, data_rows, total_cols)
}

fn create_empty_datasheet(
    sheet_id: SheetId,
    title: String,
    kind: TableKind,
    sub_mode: SubcolumnMode,
    ds_count: usize,
) -> Result<DataSheet, FormatError> {
    assemble_datasheet(sheet_id, title, kind, sub_mode, false, &[], &[], ds_count)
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

#[allow(clippy::too_many_arguments)]
fn assemble_datasheet(
    sheet_id: SheetId,
    title: String,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    has_row_titles_flag: bool,
    headers: &[String],
    data_rows: &[Vec<Cell>],
    raw_col_count: usize,
) -> Result<DataSheet, FormatError> {
    let row_count = data_rows.len();
    let has_row_titles = has_row_titles_flag && raw_col_count > 0;
    let mut col_offset = usize::from(has_row_titles);

    let arch = match target_kind {
        TableKind::Xy => {
            let header_strs: Vec<&str> = headers.iter().map(String::as_str).collect();
            let detected_x = detect_xy_x_subcolumn_header(&header_strs, col_offset);
            let x_sub_mode = detected_x.as_ref().map_or(SubcolumnMode::Single, |(_, m)| *m);
            let x_subs = x_sub_mode.subcolumn_count();
            let x_title = detected_x.map(|(base, _)| base).or_else(|| header_at(headers, col_offset)).unwrap_or_else(|| String::from("X"));
            let x_col_idx = col_offset;
            let available_x_cols = raw_col_count.saturating_sub(col_offset).min(x_subs);
            col_offset = col_offset.saturating_add(available_x_cols);
            let subs = subcolumn_mode.subcolumn_count();
            let ds_count = raw_col_count.saturating_sub(col_offset).div_ceil(subs);
            validate_data_sets(ds_count)?;
            let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: x_sub_mode }, subcolumn_mode, ds_count, row_count)?;
            xy.x_title = clamp_header_title(&x_title)?;
            assign_xlsx_row_titles(&mut xy.row_titles, data_rows, has_row_titles);
            xy.row_titles_expanded = has_row_titles;
            for (r, rec) in data_rows.iter().enumerate() {
                for s in 0..available_x_cols {
                    if let Some(cell) = rec.get(x_col_idx + s) {
                        xy.set_x_subcell(r, s, cell.clone())?;
                    }
                }
            }
            populate_xlsx_datasets(&mut xy.data_sets, data_rows, headers, col_offset, subs)?;
            TableArchetype::Xy(xy)
        }
        TableKind::Column => {
            let subs = subcolumn_mode.subcolumn_count();
            let ds_count = raw_col_count.saturating_sub(col_offset).div_ceil(subs);
            validate_data_sets(ds_count)?;
            let hint = if subcolumn_mode.is_pre_summarized() { ColumnDesignHint::PrecomputedError } else { ColumnDesignHint::UnpairedReplicates };
            let mut col = ColumnTable::new_with_subcolumns(hint, subcolumn_mode, ds_count, row_count)?;
            assign_xlsx_row_titles(&mut col.row_titles, data_rows, has_row_titles);
            col.row_titles_expanded = has_row_titles;
            populate_xlsx_datasets(&mut col.data_sets, data_rows, headers, col_offset, subs)?;
            TableArchetype::Column(col)
        }
        TableKind::Grouped => {
            let subs = subcolumn_mode.subcolumn_count();
            let ds_count = raw_col_count.saturating_sub(col_offset).div_ceil(subs);
            validate_data_sets(ds_count)?;
            let mut grp = GroupedTable::new(subcolumn_mode, ds_count, row_count)?;
            assign_xlsx_row_titles(&mut grp.row_titles, data_rows, has_row_titles);
            populate_xlsx_datasets(&mut grp.data_sets, data_rows, headers, col_offset, subs)?;
            TableArchetype::Grouped(grp)
        }
        TableKind::Contingency => {
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            let mut cont = ContingencyTable::new(ds_count, row_count)?;
            assign_xlsx_row_titles(&mut cont.row_titles, data_rows, has_row_titles);
            populate_xlsx_datasets(&mut cont.data_sets, data_rows, headers, col_offset, 1)?;
            TableArchetype::Contingency(cont)
        }
        TableKind::Survival => {
            let time_title = header_at(headers, col_offset).unwrap_or_else(|| String::from("Elapsed Time"));
            let time_col = col_offset;
            if raw_col_count > col_offset {
                col_offset += 1;
            }
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            let mut surv = SurvivalTable::new(ds_count, row_count)?;
            surv.time_title = clamp_header_title(&time_title)?;
            assign_xlsx_row_titles(&mut surv.row_titles, data_rows, has_row_titles);
            surv.row_titles_expanded = has_row_titles;
            for (r, rec) in data_rows.iter().enumerate() {
                if let Some(cell) = rec.get(time_col)
                    && let Some(slot) = surv.times.get_mut(r)
                {
                    *slot = cell.clone();
                }
            }
            populate_xlsx_datasets(&mut surv.cohorts, data_rows, headers, col_offset, 1)?;
            TableArchetype::Survival(surv)
        }
        TableKind::PartsOfWhole => {
            let label_col = col_offset;
            if raw_col_count > col_offset && !has_row_titles {
                col_offset += 1;
            }
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            let mut pow = PartsOfWholeTable::new(ds_count, row_count)?;
            if has_row_titles {
                assign_xlsx_row_titles(&mut pow.slice_labels, data_rows, true);
            } else if raw_col_count > label_col {
                for (slot, rec) in pow.slice_labels.iter_mut().zip(data_rows.iter()) {
                    if let Some(cell) = rec.get(label_col) {
                        *slot = cell_as_label(cell);
                    }
                }
            }
            populate_xlsx_datasets(&mut pow.data_sets, data_rows, headers, col_offset, 1)?;
            TableArchetype::PartsOfWhole(pow)
        }
        TableKind::MultipleVariables => {
            let var_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(var_count)?;
            let mut mv = MultipleVariablesTable::new(var_count, row_count)?;
            assign_xlsx_row_titles(&mut mv.row_titles, data_rows, has_row_titles);
            mv.row_titles_expanded = has_row_titles;
            for (idx, var) in mv.variables.iter_mut().enumerate() {
                let c = col_offset + idx;
                if let Some(h) = header_at(headers, c) {
                    var.title = clamp_header_title(&h)?;
                }
                for (r, rec) in data_rows.iter().enumerate() {
                    if let Some(cell) = rec.get(c)
                        && let Some(slot) = var.cells.get_mut(r)
                    {
                        *slot = cell.clone();
                    }
                }
                var.refresh_inferred_role();
            }
            TableArchetype::MultipleVariables(mv)
        }
        TableKind::Nested => {
            let total_data_cols = raw_col_count.saturating_sub(col_offset);
            let subs = match subcolumn_mode {
                SubcolumnMode::RawReplicates(n) => n.max(1),
                SubcolumnMode::Single
                | SubcolumnMode::MeanSd
                | SubcolumnMode::MeanSem
                | SubcolumnMode::MeanSdN
                | SubcolumnMode::MeanSemN
                | SubcolumnMode::MeanCvN
                | SubcolumnMode::MeanLowHigh
                | SubcolumnMode::UpperLowerLimits
                | SubcolumnMode::MedianIqr => 1,
            };
            validate_subcolumns(subs)?;
            let group_count = total_data_cols.div_ceil(subs);
            validate_data_sets(group_count)?;
            let mut groups: Vec<NestedGroupColumn> = Vec::with_capacity(group_count);
            for g in 0..group_count {
                let title_idx = col_offset + g.saturating_mul(subs);
                let title_str = header_at(headers, title_idx)
                    .map(|h| clamp_header_title(&h))
                    .transpose()?
                    .unwrap_or_else(|| format!("Group {}", curvebook_doc::default_column_label(g)));
                let mut subcolumn_titles = Vec::with_capacity(subs);
                for s in 0..subs {
                    let c = col_offset + g.saturating_mul(subs) + s;
                    let sub_title =
                        header_at(headers, c).map(|h| clamp_header_title(&h)).transpose()?.unwrap_or_else(|| format!("Subcolumn {}", s + 1));
                    subcolumn_titles.push(sub_title);
                }
                let mut cells = vec![vec![Cell::empty(); subs]; row_count];
                for (r, rec) in data_rows.iter().enumerate() {
                    if let Some(cell_row) = cells.get_mut(r) {
                        for (s, slot) in cell_row.iter_mut().enumerate() {
                            let c = col_offset + g.saturating_mul(subs) + s;
                            if let Some(cell) = rec.get(c) {
                                *slot = cell.clone();
                            }
                        }
                    }
                }
                groups.push(NestedGroupColumn { title: title_str, subcolumn_titles, cells });
            }
            let mut nested = NestedTable { row_titles: vec![String::new(); row_count], row_titles_expanded: has_row_titles, groups };
            assign_xlsx_row_titles(&mut nested.row_titles, data_rows, has_row_titles);
            TableArchetype::Nested(nested)
        }
    };

    Ok(DataSheet::new(sheet_id, title, arch)?)
}

fn assign_xlsx_row_titles(dst: &mut [String], data_rows: &[Vec<Cell>], has_row_titles: bool) {
    if !has_row_titles {
        return;
    }
    for (slot, rec) in dst.iter_mut().zip(data_rows.iter()) {
        if let Some(cell) = rec.first() {
            *slot = cell_as_label(cell);
        }
    }
}

fn populate_xlsx_datasets(
    data_sets: &mut [DataSetColumn],
    data_rows: &[Vec<Cell>],
    headers: &[String],
    col_offset: usize,
    subs: usize,
) -> Result<(), FormatError> {
    for (ds_idx, ds) in data_sets.iter_mut().enumerate() {
        let header_idx = col_offset + ds_idx * subs;
        if let Some(h) = header_at(headers, header_idx) {
            ds.title = clamp_header_title(&h)?;
        }
        for (r, rec) in data_rows.iter().enumerate() {
            if let Some(cell_row) = ds.cells.get_mut(r) {
                for (s, slot) in cell_row.iter_mut().enumerate() {
                    let c = col_offset + ds_idx * subs + s;
                    if let Some(cell) = rec.get(c) {
                        *slot = cell.clone();
                    }
                }
            }
        }
    }
    Ok(())
}

fn header_at(headers: &[String], col_idx: usize) -> Option<String> {
    headers.get(col_idx).map(|s| s.trim()).filter(|s| !s.is_empty()).map(str::to_owned)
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

fn clamp_title(raw: &str, kind: &str, warnings: &mut Vec<ImportWarning>) -> String {
    let trimmed = raw.trim();
    if trimmed.len() <= MAX_TITLE_BYTES && validate_title(trimmed).is_ok() {
        return trimmed.to_owned();
    }
    let clipped = truncate_utf8_to_bytes(trimmed, MAX_TITLE_BYTES.saturating_sub(3));
    warnings.push(ImportWarning::new(
        ImportWarningKind::TruncatedTitle,
        trimmed.chars().take(64).collect::<String>(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::ZipWriter;

    fn build_xlsx_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut zw = ZipWriter::new();
        for (path, body) in entries {
            zw.add_file(path, body.as_bytes().to_vec()).expect("add zip entry");
        }
        zw.finish().expect("finish zip")
    }

    #[test]
    fn parses_all_xlsx_cell_types_sparse_coords_and_rich_strings() {
        let rels_root = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;
        let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="Assay Data" sheetId="1" r:id="rId1"/>
    <sheet name="Summary" sheetId="2" r:id="rId2"/>
  </sheets>
</workbook>"#;
        let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="/xl/worksheets/sheet2.xml"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>
</Relationships>"#;
        let shared = r#"<?xml version="1.0" encoding="UTF-8"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="4" uniqueCount="4">
  <si><t>Dose</t></si>
  <si><r><t xml:space="preserve">Response </t></r><r><rPr><b/></rPr><t>A</t></r><rPh><t>IGNORED</t></rPh></si>
  <si><t>Condition</t></si>
  <si><t>Ctrl</t></si>
</sst>"#;
        let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1">
      <c r="A1" t="s"><v>0</v></c>
      <c r="B1" t="s"><v>1</v></c>
      <c r="C1" t="inlineStr"><is><t>Flag</t></is></c>
      <c r="D1" t="s"><v>2</v></c>
    </row>
    <row r="2">
      <c r="A2"><v>0.125</v></c>
      <c r="B2"><f>A2*10</f><v>1.25</v></c>
      <c r="C2" t="b"><v>1</v></c>
      <c r="D2" t="str"><f>"Tag"&amp;A2</f><v>Tag0.125</v></c>
    </row>
    <row r="5">
      <c r="A5" t="s"><v>3</v></c>
      <c r="B5" t="e"><v>#DIV/0!</v></c>
      <c r="C5"><v>99.5</v></c>
      <c r="D5" t="b"><v>0</v></c>
    </row>
    <row r="1048576">
      <c r="A1048576" s="1"/>
    </row>
  </sheetData>
</worksheet>"#;
        let sheet2 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>X</t></is></c><c r="B1" t="inlineStr"><is><t>Y</t></is></c></row>
    <row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>2</v></c></row>
  </sheetData>
</worksheet>"#;

        let bytes = build_xlsx_zip(&[
            ("_rels/.rels", rels_root),
            ("xl/workbook.xml", workbook),
            ("xl/_rels/workbook.xml.rels", wb_rels),
            ("xl/sharedStrings.xml", shared),
            ("xl/worksheets/sheet1.xml", sheet1),
            ("xl/worksheets/sheet2.xml", sheet2),
        ]);

        let listed = list_xlsx_sheets(&bytes).expect("list sheets");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed.first().map(|s| s.name.as_str()), Some("Assay Data"));
        assert_eq!(listed.get(1).map(|s| s.name.as_str()), Some("Summary"));

        let report = import_xlsx_bytes(&bytes).expect("import all sheets");
        assert_eq!(report.document.data_sheets.len(), 2);
        assert!(report.warnings.iter().any(|w| w.message.contains("formula cell(s)")));
        assert!(report.warnings.iter().any(|w| w.message.contains("#DIV/0!")));

        let s1 = report.document.data_sheets.first().expect("sheet 1");
        assert_eq!(s1.title, "Assay Data");
        let TableArchetype::MultipleVariables(mv) = &s1.archetype else {
            panic!("expected MultipleVariables due to mixed text/bool columns, got {:?}", s1.archetype);
        };
        assert_eq!(mv.variables.len(), 4);
        assert_eq!(mv.variables.first().map(|v| v.title.as_str()), Some("Dose"));
        assert_eq!(mv.variables.get(1).map(|v| v.title.as_str()), Some("Response A"));
        assert_eq!(mv.variables.get(2).map(|v| v.title.as_str()), Some("Flag"));
        assert_eq!(mv.variables.get(3).map(|v| v.title.as_str()), Some("Condition"));
        // Row 5 in Excel -> index 4 total -> data row 3 (rows 1 and 2 skipped as sparse empty!)
        assert_eq!(mv.variables.first().and_then(|v| v.cells.first()), Some(&Cell::number(0.125)));
        assert_eq!(mv.variables.first().and_then(|v| v.cells.get(1)), Some(&Cell::empty()));
        assert_eq!(mv.variables.first().and_then(|v| v.cells.get(2)), Some(&Cell::empty()));
        assert_eq!(mv.variables.first().and_then(|v| v.cells.get(3)), Some(&Cell::text("Ctrl")));
        assert_eq!(mv.variables.get(1).and_then(|v| v.cells.first()), Some(&Cell::number(1.25)));
        assert_eq!(mv.variables.get(1).and_then(|v| v.cells.get(3)), Some(&Cell::text("#DIV/0!")));
        assert_eq!(mv.variables.get(2).and_then(|v| v.cells.first()), Some(&Cell::text("TRUE")));
        assert_eq!(mv.variables.get(2).and_then(|v| v.cells.get(3)), Some(&Cell::number(99.5)));
        assert_eq!(mv.variables.get(3).and_then(|v| v.cells.first()), Some(&Cell::text("Tag0.125")));
        assert_eq!(mv.variables.get(3).and_then(|v| v.cells.get(3)), Some(&Cell::text("FALSE")));

        // Single-sheet selection by name + by index
        let by_name = import_xlsx_bytes_with_options(
            &bytes,
            &XlsxImportOptions { sheet_names: Some(vec![String::from("Summary")]), ..XlsxImportOptions::default() },
        )
        .expect("import by sheet name");
        assert_eq!(by_name.document.data_sheets.len(), 1);
        assert_eq!(by_name.document.data_sheets.first().map(|s| s.title.as_str()), Some("Summary"));
    }

    #[test]
    fn merged_multi_row_headers_and_security_guards() {
        let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Merged" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
        let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
        let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Drug A</t></is></c></row>
    <row r="2"><c r="B2" t="inlineStr"><is><t>Rep 1</t></is></c><c r="C2" t="inlineStr"><is><t>Rep 2</t></is></c></row>
    <row r="3"><c r="A3"><v>1</v></c><c r="B3"><v>10</v></c><c r="C3"><v>12</v></c></row>
  </sheetData>
  <mergeCells count="1"><mergeCell ref="B1:C1"/></mergeCells>
</worksheet>"#;

        let bytes = build_xlsx_zip(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", wb_rels), ("xl/worksheets/sheet1.xml", sheet1)]);
        let opts = XlsxImportOptions {
            header_rows: 2,
            table_kind: Some(TableKind::Xy),
            subcolumn_mode: SubcolumnMode::RawReplicates(2),
            ..XlsxImportOptions::default()
        };
        let report = import_xlsx_bytes_with_options(&bytes, &opts).expect("merged headers");
        let sheet = report.document.data_sheets.first().expect("sheet");
        let TableArchetype::Xy(xy) = &sheet.archetype else {
            panic!("expected XY table");
        };
        assert_eq!(xy.x_title, "Dose");
        assert_eq!(xy.data_sets.first().map(|d| d.title.as_str()), Some("Drug A - Rep 1"));
        assert_eq!(xy.data_sets.first().and_then(|d| d.cells.first()), Some(&vec![Cell::number(10.0), Cell::number(12.0)]));

        // Reject XXE DOCTYPE inside worksheet XML
        let evil_sheet = r#"<?xml version="1.0"?><!DOCTYPE foo [<!ENTITY xxe "boom">]><worksheet><sheetData/></worksheet>"#;
        let evil_bytes =
            build_xlsx_zip(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", wb_rels), ("xl/worksheets/sheet1.xml", evil_sheet)]);
        assert!(matches!(import_xlsx_bytes(&evil_bytes), Err(FormatError::XmlParse { .. })));

        // Reject path traversal in relationship Target
        let traversal_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="../../etc/passwd"/>
</Relationships>"#;
        let traversal_bytes = build_xlsx_zip(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", traversal_rels)]);
        assert!(matches!(list_xlsx_sheets(&traversal_bytes), Err(FormatError::UnsafePath { .. })));
    }

    #[test]
    fn xlsx_1904_localized_builtin_date_style_55_normalizes_consistently() {
        // CB-217: 1904 workbook with common built-in date style 14, localized CJK date style 55,
        // and time-only control style 18.
        let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <workbookPr date1904="1"/>
  <sheets><sheet name="Dates" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
        let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <cellXfs count="4">
    <xf numFmtId="0"/>
    <xf numFmtId="14" applyNumberFormat="1"/>
    <xf numFmtId="55" applyNumberFormat="1"/>
    <xf numFmtId="18" applyNumberFormat="1"/>
  </cellXfs>
</styleSheet>"#;
        let wb_rels_with_styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;
        let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1">
      <c r="A1" t="inlineStr"><is><t>StdDate</t></is></c>
      <c r="B1" t="inlineStr"><is><t>LocDate55</t></is></c>
      <c r="C1" t="inlineStr"><is><t>TimeOnly18</t></is></c>
    </row>
    <row r="2">
      <c r="A2" s="1"><v>43830</v></c>
      <c r="B2" s="2"><v>43830</v></c>
      <c r="C2" s="3"><v>0.5</v></c>
    </row>
  </sheetData>
</worksheet>"#;
        let _ = wb_rels;
        let bytes = build_xlsx_zip(&[
            ("xl/workbook.xml", workbook),
            ("xl/_rels/workbook.xml.rels", wb_rels_with_styles),
            ("xl/styles.xml", styles),
            ("xl/worksheets/sheet1.xml", sheet1),
        ]);
        let report = import_xlsx_bytes(&bytes).expect("1904 workbook import");
        let sheet = report.document.data_sheets.first().expect("sheet");
        let TableArchetype::Xy(xy) = &sheet.archetype else {
            panic!("expected Xy table, got {:?}", sheet.archetype);
        };
        assert_eq!(xy.x_cells.first().and_then(|r| r.first()), Some(&Cell::number(45292.0)), "style 14 should shift +1462");
        assert_eq!(
            xy.data_sets.first().and_then(|d| d.cells.first()).and_then(|r| r.first()),
            Some(&Cell::number(45292.0)),
            "style 55 should shift +1462"
        );
        assert_eq!(
            xy.data_sets.get(1).and_then(|d| d.cells.first()).and_then(|r| r.first()),
            Some(&Cell::number(0.5)),
            "style 18 time-only must not shift"
        );
        assert!(
            report.warnings.iter().any(|w| w.message.contains("LocDate55") && w.message.contains("StdDate")),
            "expected date warning mentioning both date columns, got {:?}",
            report.warnings
        );
    }

    #[test]
    fn bounded_diagnostic_counter_caps_samples_for_one_million_events() {
        let mut counter = BoundedDiagnosticCounter::<1>::default();
        let mut cumulative_text_bytes = 0_usize;
        let mut built_samples = 0_usize;

        for idx in 0..1_000_000_usize {
            counter
                .record(&mut cumulative_text_bytes, || {
                    built_samples += 1;
                    format!("B{idx}=#DIV/0!")
                })
                .expect("record diagnostic");
        }

        assert_eq!(counter.count(), 1_000_000);
        assert!(!counter.is_empty());
        assert_eq!(counter.samples().len(), 1);
        assert_eq!(counter.first(), Some("B0=#DIV/0!"));
        assert_eq!(built_samples, 1);
        assert_eq!(cumulative_text_bytes, "B0=#DIV/0!".len());
    }

    #[test]
    fn bounded_diagnostic_counter_enforces_text_budget_and_skips_past_cap() {
        let mut counter = BoundedDiagnosticCounter::<2>::default();
        let mut cumulative_text_bytes = MAX_IMPORT_TEXT_BYTES - 5;

        counter.record(&mut cumulative_text_bytes, || String::from("A1=OK")).expect("first sample fits budget");
        assert_eq!(cumulative_text_bytes, MAX_IMPORT_TEXT_BYTES);
        assert_eq!(counter.samples(), ["A1=OK"]);

        let err = counter.record(&mut cumulative_text_bytes, || String::from("B2=ERR")).expect_err("second sample exceeds budget");
        assert!(matches!(err, FormatError::ZipBomb { .. }));
        assert_eq!(cumulative_text_bytes, MAX_IMPORT_TEXT_BYTES);
        assert_eq!(counter.samples(), ["A1=OK"]);

        let mut capped = BoundedDiagnosticCounter::<1>::default();
        let mut exact_budget = MAX_IMPORT_TEXT_BYTES - 2;
        capped.record(&mut exact_budget, || String::from("A1")).expect("first sample fills budget");
        assert_eq!(exact_budget, MAX_IMPORT_TEXT_BYTES);

        let mut callback_called = false;
        capped
            .record(&mut exact_budget, || {
                callback_called = true;
                String::from("B2")
            })
            .expect("events past MAX_SAMPLES charge zero additional bytes");
        assert!(!callback_called);
        assert_eq!(exact_budget, MAX_IMPORT_TEXT_BYTES);
        assert_eq!(capped.count(), 2);
        assert_eq!(capped.first(), Some("A1"));
    }

    #[test]
    fn bounded_diagnostic_counter_truncates_oversized_utf8_samples() {
        let mut counter = BoundedDiagnosticCounter::<1>::default();
        let mut cumulative_text_bytes = 0_usize;
        let oversized = "€".repeat(200); // 600 UTF-8 bytes (3 bytes per char)

        counter.record(&mut cumulative_text_bytes, || oversized).expect("record oversized sample");

        let sample = counter.first().expect("retained sample");
        assert!(sample.len() <= MAX_DIAGNOSTIC_SAMPLE_BYTES);
        assert_eq!(sample, "€".repeat(MAX_DIAGNOSTIC_SAMPLE_BYTES / 3));
        assert_eq!(cumulative_text_bytes, sample.len());
    }

    #[test]
    fn sparse_map_budget_rejects_before_exceeding_cap_and_allows_boundary_overwrites() {
        let cap = 8_usize;
        let max_bytes = cap * ESTIMATED_SPARSE_CELL_BYTES;
        let mut ws = ParsedWorksheet::default();

        for i in 0..cap {
            assert!(ws.insert_sparse_cell((i, 0), Cell::number(i as f64), max_bytes).expect("cell within budget"));
        }
        assert_eq!(ws.cells.len(), cap);
        assert_eq!(ws.sparse_map_bytes, max_bytes);

        // Overwriting existing coordinates must not double-charge or reject at the boundary.
        for i in 0..cap {
            assert!(!ws.insert_sparse_cell((i, 0), Cell::number((i + 100) as f64), max_bytes).expect("duplicate coord overwrite"));
        }
        assert_eq!(ws.cells.len(), cap);
        assert_eq!(ws.sparse_map_bytes, max_bytes);

        // Inserting one more unique coordinate must fail BEFORE growing `ws.cells`.
        let err = ws.insert_sparse_cell((cap, 0), Cell::number(999.0), max_bytes).expect_err("must reject over budget");
        assert!(
            matches!(err, FormatError::Doc(DocError::TooManyCells { count, max }) if count == cap + 1 && max == cap),
            "unexpected error: {err:?}"
        );
        assert_eq!(ws.cells.len(), cap, "HashMap must not grow past sparse cap");
        assert_eq!(ws.sparse_map_bytes, max_bytes);

        // End-to-end XML parse with exact boundary + duplicate overwrites (including date-styled duplicates).
        let styles = XlsxStyles { xf_date_kinds: vec![None, Some(XlsxDateFormatKind::DateOrDateTime)] };
        let mut xml_ok = String::from(r#"<?xml version="1.0"?><worksheet><sheetData>"#);
        for r in 1..=cap {
            xml_ok.push_str(&format!(r#"<row r="{r}"><c r="A{r}" s="1"><v>{r}</v></c></row>"#));
        }
        // Duplicate coordinate overwrite of A1..A3 at the exact limit.
        xml_ok.push_str(r#"<row r="1"><c r="A1" s="1"><v>42</v></c></row>"#);
        xml_ok.push_str(r#"<row r="2"><c r="A2" s="1"><v>43</v></c></row>"#);
        xml_ok.push_str("</sheetData></worksheet>");
        let mut text_bytes = 0_usize;
        let parsed_ok = parse_worksheet_xml_with_sparse_limit(&xml_ok, "Boundary", &[], &styles, false, None, None, max_bytes, &mut text_bytes)
            .expect("exact boundary with duplicates must succeed");
        assert_eq!(parsed_ok.cells.len(), cap);
        assert_eq!(parsed_ok.sparse_map_bytes, max_bytes);
        assert_eq!(parsed_ok.cells.get(&(0, 0)), Some(&Cell::number(42.0)));
        assert_eq!(parsed_ok.date_time_cells.len(), cap, "duplicate date coords must not double-push");

        // Adding one more unique cell exceeds the sparse budget and rejects.
        let mut xml_over = String::from(r#"<?xml version="1.0"?><worksheet><sheetData>"#);
        for r in 1..=(cap + 5) {
            xml_over.push_str(&format!(r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c></row>"#));
        }
        xml_over.push_str("</sheetData></worksheet>");
        let mut text_bytes_over = 0_usize;
        let err_xml = parse_worksheet_xml_with_sparse_limit(&xml_over, "Hostile", &[], &styles, false, None, None, max_bytes, &mut text_bytes_over)
            .expect_err("hostile worksheet exceeding sparse cap must fail");
        assert!(
            matches!(err_xml, FormatError::Doc(DocError::TooManyCells { count, max }) if count == cap + 1 && max == cap),
            "unexpected XML error: {err_xml:?}"
        );

        // Merge expansion must also respect the sparse-map budget before inserting.
        let merge_xml = r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A1:A20"/></mergeCells></worksheet>"#;
        let mut merge_text = 0_usize;
        let mut parsed_merge =
            parse_worksheet_xml_with_sparse_limit(merge_xml, "Merge", &[], &XlsxStyles::default(), false, None, None, max_bytes, &mut merge_text)
                .expect("anchor parses within budget");
        let merge_err = expand_merged_cells_with_sparse_limit(&mut parsed_merge, None, max_bytes, &mut merge_text)
            .expect_err("merge expansion exceeding sparse budget must fail");
        assert!(
            matches!(merge_err, FormatError::Doc(DocError::TooManyCells { count, max }) if count == cap + 1 && max == cap),
            "unexpected merge expansion error: {merge_err:?}"
        );
        assert_eq!(parsed_merge.cells.len(), cap);
    }

    #[test]
    fn small_cell_range_drops_out_of_range_cells_and_preserves_overlapping_merge_anchor() {
        let mut ws_xml = String::from(
            r#"<?xml version="1.0"?><worksheet><sheetData>
<row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c></row>
<row r="2"><c r="A2"><v>3</v></c><c r="B2"><v>4</v></c></row>
<row r="6"><c r="A6" t="inlineStr"><is><t>Anchor</t></is></c></row>"#,
        );
        // 20,000 out-of-range numeric cells (rows 10..=2009, cols 0..10).
        for r in 10..2010 {
            ws_xml.push_str(&format!(r#"<row r="{r}">"#));
            for c in 0..10 {
                let col_lbl = excel_col_label(c);
                ws_xml.push_str(&format!(r#"<c r="{col_lbl}{r}"><v>{c}</v></c>"#));
            }
            ws_xml.push_str("</row>");
        }
        ws_xml.push_str(r#"</sheetData><mergeCells count="2"><mergeCell ref="A6:B6"/><mergeCell ref="C20:D21"/></mergeCells></worksheet>"#);

        let mr_a1_b2 = parse_a1_cell_range("A1:B2").expect("A1:B2");
        let mut text_bytes = 0_usize;
        let parsed_small = parse_worksheet_xml_with_sparse_limit(
            &ws_xml,
            "Big",
            &[],
            &XlsxStyles::default(),
            false,
            Some(mr_a1_b2),
            None,
            4 * ESTIMATED_SPARSE_CELL_BYTES,
            &mut text_bytes,
        )
        .expect("20k out-of-range cells must not be materialized");
        assert_eq!(parsed_small.cells.len(), 4);

        // Range B6:C7 overlaps merge A6:B6 whose anchor A6 is outside the range.
        let mr_b6_c7 = parse_a1_cell_range("B6:C7").expect("B6:C7");
        let mut tb_no_fill = 0_usize;
        let parsed_no_fill = parse_worksheet_xml_with_sparse_limit(
            &ws_xml,
            "Big",
            &[],
            &XlsxStyles::default(),
            false,
            Some(mr_b6_c7),
            None,
            4 * ESTIMATED_SPARSE_CELL_BYTES,
            &mut tb_no_fill,
        )
        .expect("no-fill range");
        assert_eq!(parsed_no_fill.cells.len(), 0, "anchor A6 must not be materialized when fill_merged_cells is false");

        let mut tb_fill = 0_usize;
        let mut parsed_fill = parse_worksheet_xml_with_sparse_limit(
            &ws_xml,
            "Big",
            &[],
            &XlsxStyles::default(),
            false,
            Some(mr_b6_c7),
            Some(mr_b6_c7),
            4 * ESTIMATED_SPARSE_CELL_BYTES,
            &mut tb_fill,
        )
        .expect("fill range");
        assert_eq!(parsed_fill.cells.len(), 1, "only overlapping merge anchor A6 should be materialized");
        assert_eq!(parsed_fill.cells.get(&(5, 0)), Some(&Cell::text("Anchor")));
        expand_merged_cells(&mut parsed_fill, Some(mr_b6_c7), &mut tb_fill).expect("expand overlapping merge");
        assert_eq!(parsed_fill.cells.get(&(5, 1)), Some(&Cell::text("Anchor")));
    }

    #[test]
    fn merge_cells_fast_slice_hits_clean_xml10_and_falls_back_on_comments_cdata_pi_or_multi_blocks() {
        let mr = parse_a1_cell_range("B1:D4").expect("B1:D4");

        // 1. Clean XML 1.0 with declaration and large sheetData uses the fast path.
        let clean = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><mergeCells count="2"><mergeCell ref="A1:D1"/><mergeCell ref="E5:F6"/></mergeCells></worksheet>"#;
        let (off, slice) = find_fast_merge_cells_slice(clean).expect("clean XML should take fast path");
        assert!(slice.starts_with("<mergeCells") && slice.ends_with("</mergeCells>"));
        assert_eq!(clean.get(off..off + slice.len()), Some(slice));
        assert_eq!(collect_overlapping_merge_anchors(clean, mr).expect("clean anchors"), HashSet::from([(0, 0)]));

        // 2. Namespace-prefixed <x:mergeCells> uses the fast path.
        let prefixed =
            r#"<?xml version="1.0"?><x:worksheet><x:sheetData/><x:mergeCells count="1"><x:mergeCell ref="A1:C1"/></x:mergeCells></x:worksheet>"#;
        let (_, p_slice) = find_fast_merge_cells_slice(prefixed).expect("prefixed XML should take fast path");
        assert!(p_slice.starts_with("<x:mergeCells") && p_slice.ends_with("</x:mergeCells>"));
        assert_eq!(collect_overlapping_merge_anchors(prefixed, mr).expect("prefixed anchors"), HashSet::from([(0, 0)]));

        // 3. Self-closing <mergeCells/> uses the fast path and returns empty anchors.
        let self_closing = r#"<worksheet><sheetData/><mergeCells count="0"/></worksheet>"#;
        assert!(find_fast_merge_cells_slice(self_closing).is_some());
        assert!(collect_overlapping_merge_anchors(self_closing, mr).expect("empty anchors").is_empty());

        // 4. Comments, CDATA, post-prolog PI, and multiple <mergeCells> blocks safely fall back to full quick_xml scan.
        let with_comment = r#"<?xml version="1.0"?><worksheet><!-- <mergeCells><mergeCell ref="Z9:Z10"/></mergeCells> --><sheetData/><mergeCells count="1"><mergeCell ref="A1:D1"/></mergeCells></worksheet>"#;
        assert!(find_fast_merge_cells_slice(with_comment).is_none());
        assert_eq!(collect_overlapping_merge_anchors(with_comment, mr).expect("comment fallback"), HashSet::from([(0, 0)]));

        let with_cdata = r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t><![CDATA[<mergeCells>fake</mergeCells>]]></t></is></c></row></sheetData><mergeCells count="1"><mergeCell ref="A1:D1"/></mergeCells></worksheet>"#;
        assert!(find_fast_merge_cells_slice(with_cdata).is_none());
        assert_eq!(collect_overlapping_merge_anchors(with_cdata, mr).expect("cdata fallback"), HashSet::from([(0, 0)]));

        let with_pi =
            r#"<?xml version="1.0"?><worksheet><?custom pi?><sheetData/><mergeCells count="1"><mergeCell ref="A1:D1"/></mergeCells></worksheet>"#;
        assert!(find_fast_merge_cells_slice(with_pi).is_none());
        assert_eq!(collect_overlapping_merge_anchors(with_pi, mr).expect("pi fallback"), HashSet::from([(0, 0)]));

        let multi_blocks = r#"<worksheet><sheetData/><mergeCells><mergeCell ref="A1:B1"/></mergeCells><mergeCells><mergeCell ref="A2:C2"/></mergeCells></worksheet>"#;
        assert!(find_fast_merge_cells_slice(multi_blocks).is_none());
        assert_eq!(collect_overlapping_merge_anchors(multi_blocks, mr).expect("multi-block fallback"), HashSet::from([(0, 0), (1, 0)]));
    }
}
