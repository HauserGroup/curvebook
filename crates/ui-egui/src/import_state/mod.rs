//! Unified import, Paste Special, Paste Link, and spreadsheet preview state model (`R16.33`).
//!
//! Consolidates the former `ImportPasteState`, `ImportPasteWizardState`, and
//! `SpreadsheetImportPreviewState` into one [`ImportState`] model with one unified commit pipeline
//! ([`commit_import`]) and shared file-loading, preview-extraction, and reshaping helpers.

pub mod commit;
mod delimited;
mod preview_infer;
pub mod reshape;

#[cfg(test)]
mod tests;

use std::path::Path;

use curvebook_doc::{
    Cell, CellValue, ColumnEqualsFilter, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InternalLinkKind, LinkBorderColor, LinkSource,
    ProjectDocument, SheetCellRange, SheetId, SubcolumnMode, TableKind, infer_number_separators,
};
use curvebook_engine::ExternalPathPolicy;
use curvebook_format::{
    CsvOptions, MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES, XlsxImportOptions, collapse_merged_header_rows, decode_delimited_text_bytes,
    import_csv_sheets_with_filter, import_xlsx_bytes_with_options, list_xlsx_sheets, parse_delimited_records, write_delimited_records,
};
use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::UiApp;
use crate::grid_view::{parse_localized_number_input, total_flat_data_subcolumns};
use crate::i18n::LocalePreset;

pub use commit::{ImportCommitMode, commit_import, commit_import_paste_dialog, commit_spreadsheet_import_preview};
pub use reshape::{
    ImportReshapeMode, ImportReshapeState, PlateLayoutSourceMode, PlateMatchWellsKind, PlateSourceReducerKind, PlateStatusKind,
    PlateValuesSourceMode, open_plate_map_editor_from_import_preview,
};

pub use delimited::{
    MAX_PREVIEW_COLS, MAX_PREVIEW_PARSE_BYTES, MAX_PREVIEW_PARSE_FIELDS, MAX_PREVIEW_PARSE_ROWS, MAX_PREVIEW_ROWS, UnstackGridOptions,
    UnstackGroupOrder, UnstackedCellGrid, canonical_encoding_id, encoding_display_label, normalize_text_for_encoding,
    parse_delimited_records_bounded, resolve_unstack_value_col, slice_delimited_preview_prefix, unstack_cell_grid,
};
pub use preview_infer::{datasheet_to_preview_table, table_kind_param_name};
use preview_infer::{
    detect_delimited_header_rows, detect_xlsx_header_rows, extract_xlsx_preview_grid_from_sheet, format_import_warning_line,
    infer_delimited_table_kind, transpose_string_matrix,
};

/// Active stage of the `Import & Paste Special` / `Paste Link` pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ImportWizardStage {
    #[default]
    Source,
    Filter,
    Placement,
    Provenance,
}

/// Origin type for an import or paste operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ImportOriginKind {
    #[default]
    Clipboard,
    InternalDataSheet,
    InternalResultSheet,
    ExternalDelimitedFile,
    XlsxWorkbook,
    Reshape,
}

/// Worksheet metadata and selection state for one worksheet inside an `.xlsx` workbook.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct XlsxSheetInfo {
    pub index: usize,
    pub name: String,
    #[serde(default)]
    pub rows: usize,
    #[serde(default)]
    pub cols: usize,
    #[serde(default)]
    pub hidden: bool,
    pub selected: bool,
}

/// Entry point that initiated a [`SpreadsheetImportRequest`] (`R10.38`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SpreadsheetImportTrigger {
    #[default]
    MenuOrCommand,
    Shortcut,
    CommandPalette,
    WelcomeHub,
    FileDrop,
}

/// Single typed spreadsheet-import request shared across native and in-window menus, keyboard
/// shortcut (`Cmd+I`), Command Palette, Welcome Hub, and desktop file drop (`R10.38`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SpreadsheetImportRequest {
    pub path: Option<String>,
    pub trigger: SpreadsheetImportTrigger,
}

impl SpreadsheetImportRequest {
    /// Construct a request that needs the host file chooser before opening preview.
    #[must_use]
    pub const fn choose_file(trigger: SpreadsheetImportTrigger) -> Self {
        Self { path: None, trigger }
    }

    /// Construct a request for an already chosen or dropped path (empty string collapses to `None`).
    #[must_use]
    pub fn for_path(path: impl Into<String>, trigger: SpreadsheetImportTrigger) -> Self {
        let trimmed = path.into().trim().to_owned();
        Self { path: (!trimmed.is_empty()).then_some(trimmed), trigger }
    }

    /// Decode a request from command JSON parameters (`{"path": "..."}`).
    #[must_use]
    pub fn from_command_params(params: &Value, trigger: SpreadsheetImportTrigger) -> Self {
        let path = params.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        Self { path, trigger }
    }

    /// Return `true` when the desktop host must supply the native file chooser.
    #[must_use]
    pub const fn needs_file(&self) -> bool {
        self.path.is_none()
    }
}

/// Spreadsheet file format handled by the unified import preview (`R10.38`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SpreadsheetFileKind {
    #[default]
    Csv,
    Tsv,
    Xlsx,
}

impl SpreadsheetFileKind {
    /// Classify a spreadsheet path by extension (`.xlsx`, `.csv`, `.tsv`, or `.txt`).
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("xlsx") => Some(Self::Xlsx),
            Some("tsv") => Some(Self::Tsv),
            Some("csv" | "txt") => Some(Self::Csv),
            _ => None,
        }
    }

    /// Short uppercase format badge shown in the preview header.
    #[must_use]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Xlsx => "XLSX",
            Self::Csv => "CSV",
            Self::Tsv => "TSV",
        }
    }

    /// Return `true` for delimited text files (`.csv` or `.tsv`).
    #[must_use]
    pub const fn is_delimited(self) -> bool {
        matches!(self, Self::Csv | Self::Tsv)
    }
}

/// Destination project behavior when committing a spreadsheet import (`R10.38`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SpreadsheetImportDestination {
    /// Add imported table(s) to the open project while preserving existing sheets (default).
    #[default]
    AddToCurrentProject,
    /// Replace the workspace with a new project containing only the imported table(s).
    OpenAsNewProject,
}

/// Column split / exact row-value filter mode under **More options › Row filtering**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SpreadsheetRowFilterMode {
    #[default]
    None,
    SplitByColumn,
    MatchColumnValue,
}

/// Extensible row-filtering options under **More options** (`R10.38`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpreadsheetRowFilterOptions {
    pub mode: SpreadsheetRowFilterMode,
    pub column_index: usize,
    pub match_equals: String,
    pub drop_match_column: bool,
    pub row_end: Option<usize>,
    pub col_start: Option<usize>,
    pub col_end: Option<usize>,
    pub decimate_every_k: Option<usize>,
    pub parse_asterisk_exclusions: bool,
}

impl Default for SpreadsheetRowFilterOptions {
    fn default() -> Self {
        Self {
            mode: SpreadsheetRowFilterMode::None,
            column_index: 0,
            match_equals: String::new(),
            drop_match_column: true,
            row_end: None,
            col_start: None,
            col_end: None,
            decimate_every_k: None,
            parse_asterisk_exclusions: true,
        }
    }
}

impl SpreadsheetRowFilterOptions {
    #[must_use]
    pub const fn split_by_column(&self) -> Option<usize> {
        match self.mode {
            SpreadsheetRowFilterMode::SplitByColumn => Some(self.column_index),
            SpreadsheetRowFilterMode::None | SpreadsheetRowFilterMode::MatchColumnValue => None,
        }
    }

    #[must_use]
    pub fn row_match(&self) -> Option<ColumnEqualsFilter> {
        match self.mode {
            SpreadsheetRowFilterMode::MatchColumnValue if !self.match_equals.trim().is_empty() => Some(ColumnEqualsFilter {
                column: self.column_index,
                equals: self.match_equals.trim().to_owned(),
                drop_column: self.drop_match_column,
            }),
            _ => None,
        }
    }
}

/// Block or plate reshaping mode under **More options › Reshaping** (`R10.38`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SpreadsheetReshapeKind {
    #[default]
    StandardGrid,
    Transpose,
    RowWrapBlock,
}

/// Extensible reshaping options under **More options** (`R10.38`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpreadsheetReshapeOptions {
    pub kind: SpreadsheetReshapeKind,
    pub skip_blank_rows: bool,
    pub fill_merged_cells: bool,
    pub values_per_row: usize,
}

impl Default for SpreadsheetReshapeOptions {
    fn default() -> Self {
        Self { kind: SpreadsheetReshapeKind::StandardGrid, skip_blank_rows: false, fill_merged_cells: false, values_per_row: 12 }
    }
}

/// Source-linking and metadata options (`R10.38`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SpreadsheetSourceLinkOptions {
    /// Maintain a live `ExternalDelimitedFile` link on the imported table (supported for `.csv`/`.tsv`).
    pub link_to_source_file: bool,
    /// Optional custom link identifier when `link_to_source_file` is enabled.
    pub link_id: String,
    /// Extract skipped preamble `Key: Value` rows into a linked InfoSheet.
    pub extract_preamble_info: bool,
}

/// Materialized preview of the resulting table displayed inside the unified import preview modal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpreadsheetPreviewTable {
    pub sheet_title: String,
    pub resolved_kind: Option<TableKind>,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub total_rows: usize,
    pub total_cols: usize,
    pub truncated_rows: bool,
    pub truncated_cols: bool,
    pub emitted_sheet_count: usize,
    pub emitted_sheet_titles: Vec<String>,
    pub preamble_entry_count: usize,
}

/// Evaluated preview snapshot + inline warnings/skipped-input notices shown live before commit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpreadsheetPreviewSnapshot {
    pub table: Option<SpreadsheetPreviewTable>,
    pub warnings: Vec<String>,
    pub skipped_notices: Vec<String>,
    pub error: Option<String>,
}

/// Prepared delimited import specification shared between preview evaluation and engine commit.
#[derive(Debug, Clone)]
pub struct PreparedDelimitedImport {
    pub csv_text: String,
    pub use_disk_path: bool,
    pub csv_opts: CsvOptions,
    pub filter: ImportFilterSpec,
    pub raw_filter: ImportFilterSpec,
    pub resolved_kind: TableKind,
    pub split_by_column: Option<usize>,
    pub extract_preamble_info: bool,
    pub skipped_notices: Vec<String>,
}

fn default_header_rows() -> usize {
    1
}

fn default_true() -> bool {
    true
}

fn default_delimiter() -> char {
    '\t'
}

fn default_decimal_separator() -> char {
    '.'
}

fn default_link_id() -> String {
    String::from("link-1")
}

fn default_encoding() -> String {
    String::from("utf-8")
}

/// Single unified import state model powering File › Import preview, Paste Special / Paste Link
/// wizard, and Reshape / programmatic paste commits (`R16.33`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportState {
    // --- Lifecycle & Stage ---
    pub open: bool,
    pub stage: ImportWizardStage,
    pub revision: u64,

    // --- Source & File Payloads ---
    pub origin_kind: ImportOriginKind,
    pub file_kind: SpreadsheetFileKind,
    pub file_path: String,
    pub file_name: String,
    pub raw_text: String,
    #[serde(skip)]
    pub raw_bytes_cache: Vec<u8>,
    #[serde(skip)]
    pub xlsx_loaded_from_path: bool,
    #[serde(skip)]
    pub path_policy: ExternalPathPolicy,
    pub load_error: Option<String>,
    #[serde(default = "default_encoding")]
    pub encoding: String,

    // --- Internal Sheet Source ---
    pub source_sheet_id: Option<SheetId>,
    pub source_tab_id: Option<String>,
    pub source_range: SheetCellRange,

    // --- Delimited & Header Parsing ---
    #[serde(default = "default_delimiter")]
    pub delimiter: char,
    #[serde(default = "default_decimal_separator")]
    pub decimal_separator: char,
    #[serde(default = "default_header_rows")]
    pub header_rows: usize,
    #[serde(default = "default_header_rows")]
    pub detected_header_rows: usize,
    pub has_row_titles: bool,

    // --- XLSX Workbook Options ---
    pub xlsx_sheets: Vec<XlsxSheetInfo>,
    pub active_preview_sheet_index: usize,
    pub multi_select_sheets: bool,
    pub include_hidden_sheets: bool,
    pub skip_rows: usize,
    pub cell_range: String,

    // --- Filtering & Reshaping ---
    pub filter: ImportFilterSpec,
    pub row_filter: SpreadsheetRowFilterOptions,
    pub reshape: SpreadsheetReshapeOptions,
    pub split_by_column: Option<usize>,
    pub filter_pattern: String,
    pub exclude_predicate: String,
    pub row_wrap_width: usize,

    // --- Destination & Placement ---
    pub target_sheet_id: Option<SheetId>,
    pub target_kind: Option<TableKind>,
    pub target_existing_sheet: bool,
    pub destination: SpreadsheetImportDestination,
    pub project_has_content: bool,
    pub placement: ImportPlacementSpec,

    // --- Live Link & Provenance ---
    pub is_live_link: bool,
    #[serde(default = "default_link_id")]
    pub link_id: String,
    pub provenance_note: String,
    #[serde(default = "default_true")]
    pub record_in_info_sheet: bool,
    pub extract_preamble_info: bool,

    // --- Disclosure UI ---
    pub more_options_expanded: bool,
}

impl Default for ImportState {
    fn default() -> Self {
        Self {
            open: false,
            stage: ImportWizardStage::Source,
            revision: 0,
            origin_kind: ImportOriginKind::Clipboard,
            file_kind: SpreadsheetFileKind::Csv,
            file_path: String::new(),
            file_name: String::new(),
            raw_text: String::new(),
            raw_bytes_cache: Vec::new(),
            xlsx_loaded_from_path: false,
            path_policy: ExternalPathPolicy::Unconstrained,
            load_error: None,
            encoding: default_encoding(),
            source_sheet_id: None,
            source_tab_id: None,
            source_range: SheetCellRange::default(),
            delimiter: default_delimiter(),
            decimal_separator: default_decimal_separator(),
            header_rows: default_header_rows(),
            detected_header_rows: default_header_rows(),
            has_row_titles: false,
            xlsx_sheets: Vec::new(),
            active_preview_sheet_index: 0,
            multi_select_sheets: false,
            include_hidden_sheets: false,
            skip_rows: 0,
            cell_range: String::new(),
            filter: ImportFilterSpec::default(),
            row_filter: SpreadsheetRowFilterOptions::default(),
            reshape: SpreadsheetReshapeOptions::default(),
            split_by_column: None,
            filter_pattern: String::new(),
            exclude_predicate: String::new(),
            row_wrap_width: 0,
            target_sheet_id: None,
            target_kind: None,
            target_existing_sheet: false,
            destination: SpreadsheetImportDestination::AddToCurrentProject,
            project_has_content: false,
            placement: ImportPlacementSpec::default(),
            is_live_link: false,
            link_id: default_link_id(),
            provenance_note: String::new(),
            record_in_info_sheet: true,
            extract_preamble_info: false,
            more_options_expanded: false,
        }
    }
}

impl ImportState {
    /// Bump revision after any state edit so cached preview snapshots refresh cleanly.
    pub fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    /// Open the 5-stage Import & Paste Special / Paste Link wizard.
    pub fn open_wizard(&mut self, origin: ImportOriginKind, is_live_link: bool, target_sheet_id: Option<SheetId>, policy: ExternalPathPolicy) {
        self.open = true;
        self.origin_kind = origin;
        self.is_live_link = is_live_link;
        self.target_sheet_id = target_sheet_id;
        self.path_policy = policy;
        self.touch();
    }

    /// Close the 5-stage Import & Paste Special / Paste Link wizard.
    pub fn close_wizard(&mut self) {
        self.open = false;
        self.release_raw_buffers();
    }

    /// Drop the (potentially multi-megabyte) raw file buffers once the wizard is committed or cancelled.
    pub fn release_raw_buffers(&mut self) {
        self.raw_text = String::new();
        self.raw_bytes_cache = Vec::new();
    }

    /// Return `true` when spreadsheet bytes or delimited text are loaded and ready to preview.
    #[must_use]
    pub fn has_loaded_source(&self) -> bool {
        match self.file_kind {
            SpreadsheetFileKind::Xlsx => !self.raw_bytes_cache.is_empty(),
            SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => !self.raw_text.is_empty(),
        }
    }

    /// Reset to an empty file preview waiting for the user to choose or enter a spreadsheet path.
    pub fn open_empty(&mut self, policy: &ExternalPathPolicy, project_has_content: bool) {
        let next_rev = self.revision.wrapping_add(1);
        *self = Self {
            delimiter: ',',
            path_policy: policy.clone(),
            project_has_content,
            destination: SpreadsheetImportDestination::AddToCurrentProject,
            link_id: String::new(),
            revision: next_rev,
            ..Self::default()
        };
    }

    /// Load a `.xlsx`, `.csv`, or `.tsv` file from `path` under `policy`, auto-detecting format,
    /// worksheets, delimiter/decimal separators, and headers.
    ///
    /// # Errors
    /// Returns an error string when the extension is unsupported, the path violates `policy`,
    /// or the file cannot be read or decoded.
    pub fn load_from_path(&mut self, path: &str, policy: &ExternalPathPolicy, project_has_content: bool) -> Result<(), String> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err(String::from("Enter or choose a .xlsx, .csv, or .tsv file path."));
        }
        let path_ref = Path::new(trimmed);
        let kind = SpreadsheetFileKind::from_path(path_ref)
            .ok_or_else(|| format!("Unsupported spreadsheet format for `{trimmed}` (expected .xlsx, .csv, or .tsv)."))?;
        let max_bytes = match kind {
            SpreadsheetFileKind::Xlsx => MAX_ARCHIVE_FILE_BYTES,
            SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => MAX_CSV_FILE_BYTES,
        };
        let bytes = read_file_bytes_with_policy(trimmed, policy, max_bytes, "spreadsheet")?;
        let file_name = path_ref.file_name().and_then(|n| n.to_str()).unwrap_or(trimmed).to_owned();

        let next_rev = self.revision.wrapping_add(1);
        let mut next = Self {
            origin_kind: if kind == SpreadsheetFileKind::Xlsx { ImportOriginKind::XlsxWorkbook } else { ImportOriginKind::ExternalDelimitedFile },
            file_path: trimmed.to_owned(),
            file_name,
            file_kind: kind,
            delimiter: ',',
            path_policy: policy.clone(),
            project_has_content,
            destination: SpreadsheetImportDestination::AddToCurrentProject,
            link_id: String::new(),
            revision: next_rev,
            ..Self::default()
        };

        match kind {
            SpreadsheetFileKind::Xlsx => {
                let infos = list_xlsx_sheets(&bytes).map_err(|err| format!("Could not read workbook `{}`: {err}", next.file_name))?;
                let any_visible = infos.iter().any(|s| !matches!(s.state.as_deref(), Some("hidden" | "veryHidden")));
                next.xlsx_sheets = infos
                    .into_iter()
                    .map(|s| {
                        let hidden = matches!(s.state.as_deref(), Some("hidden" | "veryHidden"));
                        XlsxSheetInfo { index: s.index, name: s.name, rows: 0, cols: 0, hidden, selected: if any_visible { !hidden } else { true } }
                    })
                    .collect();
                next.active_preview_sheet_index = next.xlsx_sheets.iter().position(|s| s.selected).unwrap_or(0);
                next.raw_bytes_cache = bytes;
                next.xlsx_loaded_from_path = true;
                let detected_hdr = detect_xlsx_header_rows(&next.raw_bytes_cache, next.active_preview_sheet_index);
                next.header_rows = detected_hdr;
                next.detected_header_rows = detected_hdr;
            }
            SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => {
                let fmt_id = if kind == SpreadsheetFileKind::Tsv { "tsv" } else { "csv" };
                let text = decode_delimited_text_bytes(&bytes, fmt_id).map_err(|err| format!("Could not decode `{}`: {err}", next.file_name))?;
                let detected = if kind == SpreadsheetFileKind::Tsv { CsvOptions::detect_tsv(&text) } else { CsvOptions::detect(&text) };
                next.delimiter = detected.delimiter;
                next.decimal_separator = detected.decimal_separator;
                let detected_hdr = detect_delimited_header_rows(&text, &detected);
                next.header_rows = detected_hdr;
                next.detected_header_rows = detected_hdr;
                next.raw_text = text;
            }
        }

        *self = next;
        Ok(())
    }

    /// Load `.xlsx` workbook bytes into the state, enumerating worksheets and selecting visible
    /// sheets by default (`R17.1`).
    ///
    /// # Errors
    /// Returns a descriptive error string when the payload exceeds archive limits or fails to parse.
    pub fn load_xlsx_bytes(&mut self, bytes: &[u8]) -> Result<usize, String> {
        if bytes.len() > MAX_ARCHIVE_FILE_BYTES {
            let msg = format!("workbook payload ({} bytes) exceeds {MAX_ARCHIVE_FILE_BYTES} byte limit", bytes.len());
            self.load_error = Some(msg.clone());
            return Err(msg);
        }
        let infos = list_xlsx_sheets(bytes).map_err(|err| {
            let msg = err.to_string();
            self.load_error = Some(msg.clone());
            msg
        })?;
        let preview_report = import_xlsx_bytes_with_options(
            bytes,
            &XlsxImportOptions { include_hidden: true, has_header: true, header_rows: self.header_rows.max(1), ..XlsxImportOptions::default() },
        )
        .ok();
        let any_visible = infos.iter().any(|s| s.state.as_deref() != Some("hidden") && s.state.as_deref() != Some("veryHidden"));
        let sheets: Vec<XlsxSheetInfo> = infos
            .into_iter()
            .enumerate()
            .map(|(pos, info)| {
                let hidden = matches!(info.state.as_deref(), Some("hidden" | "veryHidden"));
                let (rows, cols) = preview_report
                    .as_ref()
                    .and_then(|rep| rep.document.data_sheets.iter().find(|ds| ds.title == info.name).or_else(|| rep.document.data_sheets.get(pos)))
                    .map_or((0, 0), |ds| (ds.archetype.row_count(), total_flat_data_subcolumns(&ds.archetype)));
                XlsxSheetInfo { index: info.index, name: info.name, rows, cols, hidden, selected: !any_visible || !hidden }
            })
            .collect();
        let count = sheets.len();
        self.raw_bytes_cache = bytes.to_vec();
        self.xlsx_loaded_from_path = false;
        self.xlsx_sheets = sheets;
        self.active_preview_sheet_index = self.xlsx_sheets.iter().position(|s| s.selected).unwrap_or(0);
        self.load_error = None;
        self.file_kind = SpreadsheetFileKind::Xlsx;
        self.origin_kind = ImportOriginKind::XlsxWorkbook;
        self.touch();
        Ok(count)
    }

    /// Read `.xlsx` workbook bytes from [`Self::file_path`] under an explicit [`ExternalPathPolicy`].
    ///
    /// # Errors
    /// Returns a descriptive error string when the path is empty, disallowed by `policy`,
    /// or unreadable.
    pub fn load_xlsx_from_path_str_with_policy(&mut self, policy: &ExternalPathPolicy) -> Result<usize, String> {
        let raw_path = self.file_path.trim().to_owned();
        if raw_path.is_empty() {
            let msg = String::from("enter an .xlsx file path first");
            self.load_error = Some(msg.clone());
            return Err(msg);
        }
        let bytes = read_file_bytes_with_policy(&raw_path, policy, MAX_ARCHIVE_FILE_BYTES, "workbook").inspect_err(|msg| {
            self.load_error = Some(msg.clone());
        })?;
        let count = self.load_xlsx_bytes(&bytes)?;
        self.xlsx_loaded_from_path = true;
        Ok(count)
    }

    /// Read `.xlsx` workbook bytes from [`Self::file_path`] under [`Self::path_policy`].
    ///
    /// # Errors
    /// Returns a descriptive error string when the path is empty, invalid, disallowed by
    /// [`Self::path_policy`], or unreadable.
    pub fn load_xlsx_from_path_str(&mut self) -> Result<usize, String> {
        let policy = self.path_policy.clone();
        self.load_xlsx_from_path_str_with_policy(&policy)
    }

    /// Return the list of currently selected `.xlsx` worksheet names.
    #[must_use]
    pub fn selected_xlsx_sheet_names(&self) -> Vec<String> {
        self.xlsx_sheets.iter().filter(|s| s.selected).map(|s| s.name.clone()).collect()
    }

    /// Return `true` when all eligible worksheets are selected (default for multi-sheet `.xlsx`).
    #[must_use]
    pub fn all_eligible_xlsx_sheets_selected(&self) -> bool {
        if self.xlsx_sheets.is_empty() {
            return false;
        }
        let any_visible = self.xlsx_sheets.iter().any(|s| !s.hidden);
        self.xlsx_sheets.iter().all(|s| {
            let eligible = self.include_hidden_sheets || !any_visible || !s.hidden;
            s.selected == eligible
        })
    }

    /// Select a single `.xlsx` worksheet and focus the live preview on it.
    pub fn select_single_worksheet(&mut self, idx: usize) {
        if idx >= self.xlsx_sheets.len() {
            return;
        }
        for (i, sheet) in self.xlsx_sheets.iter_mut().enumerate() {
            sheet.selected = i == idx;
        }
        self.active_preview_sheet_index = idx;
        self.detected_header_rows = detect_xlsx_header_rows(&self.raw_bytes_cache, idx);
        self.touch();
    }

    /// Select all visible (or all, when `include_hidden_sheets`) `.xlsx` worksheets.
    pub fn select_all_eligible_worksheets(&mut self) {
        let any_visible = self.xlsx_sheets.iter().any(|s| !s.hidden);
        for sheet in &mut self.xlsx_sheets {
            sheet.selected = self.include_hidden_sheets || !any_visible || !sheet.hidden;
        }
        if let Some(first_sel) = self.xlsx_sheets.iter().position(|s| s.selected) {
            self.active_preview_sheet_index = first_sel;
        }
        self.touch();
    }

    /// Toggle one worksheet's inclusion in multi-sheet import, keeping the active preview valid.
    pub fn toggle_worksheet_selected(&mut self, idx: usize) {
        if let Some(sheet) = self.xlsx_sheets.get_mut(idx) {
            sheet.selected = !sheet.selected;
            if sheet.selected {
                self.active_preview_sheet_index = idx;
            } else if self.active_preview_sheet_index == idx
                && let Some(first_sel) = self.xlsx_sheets.iter().position(|s| s.selected)
            {
                self.active_preview_sheet_index = first_sel;
            }
            self.touch();
        }
    }

    /// Default title stem derived from `file_name` / `file_path`.
    #[must_use]
    pub fn default_title_stem(&self) -> String {
        let src = if !self.file_name.trim().is_empty() { self.file_name.as_str() } else { self.file_path.as_str() };
        Path::new(src).file_stem().and_then(|s| s.to_str()).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Imported Data").to_owned()
    }

    /// Advance to the next wizard stage (`Source -> Filter -> Placement -> Provenance`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn next_stage(&mut self) {
        self.stage = match self.stage {
            ImportWizardStage::Source => ImportWizardStage::Filter,
            ImportWizardStage::Filter => ImportWizardStage::Placement,
            ImportWizardStage::Placement | ImportWizardStage::Provenance => ImportWizardStage::Provenance,
        };
    }

    /// Build the [`LinkSource`] corresponding to Stage 1 settings.
    #[must_use]
    pub fn build_link_source(&self, doc: Option<&ProjectDocument>) -> LinkSource {
        match self.origin_kind {
            ImportOriginKind::Clipboard | ImportOriginKind::XlsxWorkbook | ImportOriginKind::Reshape => LinkSource::Clipboard,
            ImportOriginKind::InternalDataSheet => LinkSource::InternalSheet {
                sheet_id: self.source_sheet_id.clone().unwrap_or_else(|| SheetId::new("data-1")),
                kind: InternalLinkKind::DataSheet,
                tab_id: None,
                range: self.source_range,
            },
            ImportOriginKind::InternalResultSheet => {
                let sheet_id = self.source_sheet_id.clone().unwrap_or_else(|| SheetId::new("res-1"));
                let kind = doc.and_then(|d| d.result_sheet(&sheet_id)).map_or(InternalLinkKind::TerminalResultSheet, |rs| {
                    if rs.analyzable_data.is_some() { InternalLinkKind::AnalyzableResultSheet } else { InternalLinkKind::TerminalResultSheet }
                });
                LinkSource::InternalSheet { sheet_id, kind, tab_id: self.source_tab_id.clone(), range: self.source_range }
            }
            ImportOriginKind::ExternalDelimitedFile => LinkSource::ExternalDelimitedFile {
                path: self.file_path.clone(),
                delimiter: self.delimiter,
                decimal_separator: self.decimal_separator,
            },
        }
    }

    /// Assemble the full [`ImportLinkSpec`] across Stages 1–3.
    #[must_use]
    pub fn to_link_spec(&self, doc: Option<&ProjectDocument>) -> ImportLinkSpec {
        ImportLinkSpec { source: self.build_link_source(doc), filter: self.filter.clone(), placement: self.placement.clone() }
    }

    /// Determine the provenance border badge color that will surround the placed region.
    #[must_use]
    pub fn preview_border_color(&self, doc: Option<&ProjectDocument>) -> Option<LinkBorderColor> {
        if !self.is_live_link {
            return None;
        }
        self.build_link_source(doc).border_color()
    }

    /// Effective discriminator column for split-by-column across both wizard and preview modes.
    #[must_use]
    pub fn effective_split_by_column(&self) -> Option<usize> {
        self.split_by_column.or_else(|| self.row_filter.split_by_column())
    }

    /// Effective column-equals row match filter across both wizard and preview modes.
    #[must_use]
    pub fn effective_row_match(&self) -> Option<ColumnEqualsFilter> {
        self.filter.row_match.clone().or_else(|| self.row_filter.row_match())
    }

    /// Build exact JSON parameters for `table.importXlsx`.
    #[must_use]
    pub fn build_xlsx_import_params(&self) -> Option<Value> {
        let mut obj = serde_json::Map::new();
        let trimmed_path = self.file_path.trim();
        if self.xlsx_loaded_from_path && !trimmed_path.is_empty() {
            obj.insert(String::from("path"), json!(trimmed_path));
        } else if !self.raw_bytes_cache.is_empty() {
            obj.insert(String::from("bytes_base64"), json!(curvebook_platform::base64::encode(&self.raw_bytes_cache)));
        } else if !trimmed_path.is_empty() {
            obj.insert(String::from("path"), json!(trimmed_path));
        } else {
            return None;
        }

        let selected = self.selected_xlsx_sheet_names();
        if self.open {
            if !self.xlsx_sheets.is_empty() {
                obj.insert(String::from("sheets"), json!(selected));
            }
        } else {
            let use_explicit_sheets = !self.xlsx_sheets.is_empty() && !self.all_eligible_xlsx_sheets_selected();
            if use_explicit_sheets && !selected.is_empty() {
                obj.insert(String::from("sheets"), json!(selected));
            }
        }

        let merge = self.destination == SpreadsheetImportDestination::AddToCurrentProject;
        obj.insert(String::from("merge"), json!(merge));
        obj.insert(String::from("has_header"), json!(self.header_rows > 0 || self.placement.propagate_title_header));
        obj.insert(String::from("header_rows"), json!(self.header_rows));
        obj.insert(String::from("has_row_titles"), json!(self.has_row_titles));
        obj.insert(String::from("include_hidden"), json!(if self.open { true } else { self.include_hidden_sheets }));
        if let Some(kind) = self.target_kind {
            obj.insert(String::from("archetype"), json!(table_kind_param_name(kind)));
        }
        let range_trim = self.cell_range.trim();
        if !range_trim.is_empty() && (self.open || selected.len() <= 1) {
            obj.insert(String::from("cell_range"), json!(range_trim));
        }
        if self.skip_rows > 0 {
            obj.insert(String::from("skip_rows"), json!(self.skip_rows));
        }
        if self.reshape.fill_merged_cells {
            obj.insert(String::from("fill_merged_cells"), json!(true));
        }
        if let Some(col) = self.effective_split_by_column() {
            obj.insert(String::from("split_by_column"), json!(col));
        } else if let Some(rm) = self.effective_row_match() {
            obj.insert(String::from("row_match"), json!({ "column": rm.column, "equals": rm.equals, "drop_column": rm.drop_column }));
        }
        if self.extract_preamble_info {
            obj.insert(String::from("extract_preamble_info"), json!(true));
        }
        Some(Value::Object(obj))
    }

    /// Build `table.importCsv` engine parameters for multi-block `split_by_column` or new-sheet delimited imports.
    #[must_use]
    pub fn build_csv_import_params(&self, default_title: &str) -> Option<Value> {
        let mut map = serde_json::Map::new();
        if !self.raw_text.trim().is_empty() {
            map.insert(String::from("csv"), json!(self.raw_text));
        } else {
            let path = self.file_path.trim();
            if path.is_empty() {
                return None;
            }
            map.insert(String::from("path"), json!(path));
        }
        let delim = if self.delimiter == '\0' { String::from("\t") } else { self.delimiter.to_string() };
        let dec = if self.decimal_separator == ',' { "," } else { "." };
        let header_rows = self.header_rows;
        map.insert(String::from("title"), json!(default_title));
        map.insert(String::from("delimiter"), json!(delim));
        map.insert(String::from("decimal_separator"), json!(dec));
        map.insert(String::from("has_header"), json!(header_rows > 0 || self.placement.propagate_title_header));
        map.insert(String::from("header_rows"), json!(header_rows));
        map.insert(String::from("filter"), json!(self.filter));
        if let Some(col) = self.effective_split_by_column() {
            map.insert(String::from("split_by_column"), json!(col));
        }
        if self.extract_preamble_info {
            map.insert(String::from("extract_preamble_info"), json!(true));
        }
        Some(Value::Object(map))
    }

    /// Emit `"table.pasteLink"` (for live links) or `"table.paste"` (for static pastes).
    #[must_use]
    pub fn build_command_intent(&self, target_sheet_id: &SheetId, doc: Option<&ProjectDocument>) -> ToolCommandIntent {
        let spec = self.to_link_spec(doc);
        if self.is_live_link && !matches!(spec.source, LinkSource::Clipboard) {
            let link_id = (!self.link_id.trim().is_empty()).then_some(self.link_id.as_str());
            let provenance = (!self.provenance_note.trim().is_empty()).then_some(self.provenance_note.as_str());
            return ToolCommandIntent {
                command_id: String::from("table.pasteLink"),
                params: json!({
                    "target_sheet_id": target_sheet_id.as_str(),
                    "link_id": link_id,
                    "link_spec": spec,
                    "provenance": provenance,
                }),
            };
        }

        let delimiter = if self.delimiter == '\0' { String::from("\t") } else { self.delimiter.to_string() };
        let decimal_separator = if self.decimal_separator == ',' { "," } else { "." };
        ToolCommandIntent {
            command_id: String::from("table.paste"),
            params: json!({
                "sheet_id": target_sheet_id.as_str(),
                "text": self.raw_text,
                "delimiter": delimiter,
                "decimal_separator": decimal_separator,
                "anchor": self.placement.anchor,
                "mode": self.placement.mode,
                "transpose": self.placement.transpose,
                "propagate_title_header": self.placement.propagate_title_header,
                "skip_contiguous_blanks": self.placement.skip_contiguous_blanks,
                "filter": self.filter,
            }),
        }
    }

    fn build_xlsx_preview_options(&self) -> Option<XlsxImportOptions> {
        if self.raw_bytes_cache.is_empty() {
            return None;
        }
        let selected = (!self.xlsx_sheets.is_empty()).then(|| self.selected_xlsx_sheet_names());
        if selected.as_ref().is_some_and(Vec::is_empty) {
            return None;
        }
        let header_rows = self.header_rows;
        let cell_range = (!self.cell_range.trim().is_empty()).then(|| self.cell_range.trim().to_owned());
        let split_col = self.effective_split_by_column();
        let row_match = if split_col.is_some() { None } else { self.effective_row_match() };
        Some(XlsxImportOptions {
            sheet_names: selected,
            has_header: header_rows > 0 || self.placement.propagate_title_header,
            header_rows,
            has_row_titles: self.has_row_titles,
            include_hidden: true,
            cell_range,
            skip_rows: self.skip_rows,
            fill_merged_cells: self.reshape.fill_merged_cells,
            split_by_column: split_col,
            row_match,
            extract_preamble_info: self.extract_preamble_info,
            ..XlsxImportOptions::default()
        })
    }

    /// Parse the active `.xlsx` workbook preview once, returning `(grid, emitted_sheet_titles)` (`CB-326`).
    ///
    /// Applies [`ImportPlacementSpec::transpose`] to the returned preview grid when requested.
    ///
    /// # Errors
    /// Returns a descriptive error string when workbook parsing fails.
    pub fn preview_xlsx_grid_and_titles(&self) -> Result<(Vec<Vec<Cell>>, Vec<String>), String> {
        let Some(opts) = self.build_xlsx_preview_options() else {
            return Ok((Vec::new(), Vec::new()));
        };
        let report = import_xlsx_bytes_with_options(&self.raw_bytes_cache, &opts).map_err(|e| e.to_string())?;
        let titles: Vec<String> = report.document.data_sheets.iter().map(|ds| ds.title.clone()).collect();
        let mut grid = report.document.data_sheets.first().map(extract_xlsx_preview_grid_from_sheet).unwrap_or_default();
        if self.placement.transpose {
            grid = curvebook_doc::transpose_cell_grid(&grid);
        }
        Ok((grid, titles))
    }

    /// Return emitted worksheet/block titles for `.xlsx` live preview feedback.
    ///
    /// # Errors
    /// Returns a descriptive error string when workbook parsing fails.
    pub fn preview_xlsx_sheet_titles(&self) -> Result<Vec<String>, String> {
        self.preview_xlsx_grid_and_titles().map(|(_, titles)| titles)
    }

    /// Preview Stage 1–3 cells with strict delimited/workbook error propagation (`CB-301`).
    ///
    /// # Errors
    /// Returns a descriptive error string when delimited parsing, budget limits, or workbook parsing fail.
    pub fn try_preview_grid(&self, doc: Option<&ProjectDocument>) -> Result<Vec<Vec<Cell>>, String> {
        let mut grid = match self.origin_kind {
            ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile | ImportOriginKind::Reshape => {
                let delim = if self.delimiter == '\0' { '\t' } else { self.delimiter };
                let opts = CsvOptions {
                    delimiter: delim,
                    quote_char: '"',
                    decimal_separator: self.decimal_separator,
                    thousands_separator: None,
                    header_rows: self.header_rows,
                    has_row_titles: false,
                    parse_asterisk_exclusions: self.filter.parse_asterisk_exclusions,
                    missing_sentinels: Vec::new(),
                };
                let row_start_margin = self.filter.row_window.map_or(0, |(r0, _)| r0.min(1024));
                let preview_rows = MAX_PREVIEW_PARSE_ROWS.saturating_add(self.header_rows.min(16)).saturating_add(row_start_margin);
                let mut records = parse_delimited_records_bounded(&self.raw_text, &self.encoding, &opts, Some(preview_rows))?;
                records.retain(|row| row.iter().any(|cell| !cell.trim().is_empty()));
                let hdr_n = if self.header_rows > 1 && records.len() >= self.header_rows { self.header_rows } else { 0 };
                let collapsed_header = records.get(..hdr_n).filter(|_| hdr_n > 1).map(collapse_merged_header_rows);
                let raw_body_rows = records.get(hdr_n..).unwrap_or(&[]);
                let body_rows =
                    if raw_body_rows.len() > preview_rows { raw_body_rows.get(..preview_rows).unwrap_or(raw_body_rows) } else { raw_body_rows };
                let (_, detected_thousands) = infer_number_separators(body_rows.iter().flatten().map(String::as_str), delim);
                let thousands_sep = crate::i18n::effective_thousands_separator(self.decimal_separator, detected_thousands);
                let mut out_rows = Vec::with_capacity(body_rows.len() + usize::from(collapsed_header.is_some()));
                if let Some(hdr) = collapsed_header {
                    out_rows.push(hdr.into_iter().map(Cell::text).collect());
                }
                for row in body_rows {
                    out_rows.push(
                        row.iter()
                            .map(|tok| {
                                Cell::parse_import_token_with_thousands(
                                    tok,
                                    self.decimal_separator,
                                    thousands_sep,
                                    self.filter.parse_asterisk_exclusions,
                                )
                            })
                            .collect(),
                    );
                }
                out_rows
            }
            ImportOriginKind::XlsxWorkbook => {
                let (xgrid, _) = self.preview_xlsx_grid_and_titles()?;
                return Ok(xgrid);
            }
            ImportOriginKind::InternalDataSheet => doc
                .and_then(|d| self.source_sheet_id.as_ref().and_then(|id| d.data_sheet(id)))
                .map(|ds| ds.extract_cell_grid(self.source_range))
                .unwrap_or_default(),
            ImportOriginKind::InternalResultSheet => Vec::new(),
        };

        if let Some((r0, r1)) = self.filter.row_window {
            if r0 <= r1 && r0 < grid.len() {
                let end = r1.min(grid.len() - 1);
                grid = grid[r0..=end].to_vec();
            } else {
                grid.clear();
            }
        }
        if let Some(rm) = &self.filter.row_match {
            let target = rm.equals.trim();
            let header_n = self.header_rows.min(grid.len());
            let mut filtered = Vec::with_capacity(grid.len());
            for (r_idx, mut row) in grid.into_iter().enumerate() {
                if r_idx < header_n {
                    if rm.drop_column && rm.column < row.len() {
                        row.remove(rm.column);
                    }
                    filtered.push(row);
                    continue;
                }
                let matched = row.get(rm.column).is_some_and(|cell| {
                    let s = match &cell.value {
                        CellValue::Empty => String::new(),
                        CellValue::Number(v) => format!("{v}"),
                        CellValue::Text(t) => t.clone(),
                    };
                    s.trim() == target
                });
                if matched {
                    if rm.drop_column && rm.column < row.len() {
                        row.remove(rm.column);
                    }
                    filtered.push(row);
                }
            }
            grid = filtered;
        }
        if let Some((c0, c1)) = self.filter.col_window {
            for row in &mut grid {
                if c0 <= c1 && c0 < row.len() {
                    let end = c1.min(row.len() - 1);
                    *row = row[c0..=end].to_vec();
                } else {
                    row.clear();
                }
            }
        }
        if let Some(k) = self.filter.decimate_every_k
            && k >= 1
        {
            grid = grid.into_iter().step_by(k).collect();
        }
        if self.placement.transpose {
            grid = curvebook_doc::transpose_cell_grid(&grid);
        }
        Ok(grid)
    }

    /// Preview Stage 1–3 cells cleanly (honoring delimiter, decimal separator, `*` exclusion, and
    /// `transpose`) without mutating the document. Returns an empty grid on parse/budget failure.
    #[must_use]
    pub fn preview_grid(&self, doc: Option<&ProjectDocument>) -> Vec<Vec<Cell>> {
        self.try_preview_grid(doc).unwrap_or_default()
    }

    /// Evaluate the live preview table, warnings, and skipped-input summary using the exact same
    /// parsers that [`commit_spreadsheet_import_preview`] executes.
    #[must_use]
    pub fn compute_preview(&self) -> SpreadsheetPreviewSnapshot {
        if let Some(ref err) = self.load_error {
            return SpreadsheetPreviewSnapshot { error: Some(err.clone()), ..SpreadsheetPreviewSnapshot::default() };
        }
        if !self.has_loaded_source() {
            return SpreadsheetPreviewSnapshot::default();
        }
        match self.file_kind {
            SpreadsheetFileKind::Xlsx => self.compute_xlsx_preview(),
            SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => self.compute_delimited_preview(),
        }
    }

    fn compute_xlsx_preview(&self) -> SpreadsheetPreviewSnapshot {
        let selected_names = self.selected_xlsx_sheet_names();
        if !self.xlsx_sheets.is_empty() && selected_names.is_empty() {
            return SpreadsheetPreviewSnapshot {
                error: Some(String::from("Select at least one worksheet to preview and import.")),
                ..SpreadsheetPreviewSnapshot::default()
            };
        }

        let trimmed_range = self.cell_range.trim();
        let single_sheet = selected_names.len() <= 1;
        let active_range = if !trimmed_range.is_empty() && single_sheet { Some(trimmed_range.to_owned()) } else { None };
        let use_explicit_sheets = !self.xlsx_sheets.is_empty() && !self.all_eligible_xlsx_sheets_selected();
        let opts = XlsxImportOptions {
            sheet_names: use_explicit_sheets.then_some(selected_names.clone()),
            sheet_indices: None,
            has_header: self.header_rows > 0,
            header_rows: self.header_rows,
            has_row_titles: self.has_row_titles,
            table_kind: self.target_kind,
            subcolumn_mode: SubcolumnMode::Single,
            include_hidden: self.include_hidden_sheets,
            title: Some(self.default_title_stem()),
            cell_range: active_range.clone(),
            skip_rows: self.skip_rows,
            fill_merged_cells: self.reshape.fill_merged_cells,
            split_by_column: self.row_filter.split_by_column(),
            row_match: self.row_filter.row_match(),
            extract_preamble_info: self.extract_preamble_info,
        };

        let report = match import_xlsx_bytes_with_options(&self.raw_bytes_cache, &opts) {
            Ok(rep) => rep,
            Err(err) => {
                return SpreadsheetPreviewSnapshot { error: Some(err.to_string()), ..SpreadsheetPreviewSnapshot::default() };
            }
        };

        let mut skipped_notices = Vec::new();
        if self.skip_rows > 0 {
            skipped_notices.push(format!("Skipping {} leading row(s) before headers.", self.skip_rows));
        }
        if let Some(ref rng) = active_range {
            skipped_notices.push(format!("Source range cropped to {rng}."));
        } else if !trimmed_range.is_empty() && !single_sheet {
            skipped_notices.push(String::from("Cell range applies only when one worksheet is selected."));
        }
        if !self.include_hidden_sheets && !use_explicit_sheets {
            let hidden_count = self.xlsx_sheets.iter().filter(|s| s.hidden && !s.selected).count();
            if hidden_count > 0 {
                skipped_notices.push(format!("Skipping {hidden_count} hidden worksheet(s)."));
            }
        }
        if self.row_filter.mode == SpreadsheetRowFilterMode::MatchColumnValue && !self.row_filter.match_equals.trim().is_empty() {
            skipped_notices.push(format!(
                "Keeping rows where column {} equals \"{}\".",
                self.row_filter.column_index,
                self.row_filter.match_equals.trim()
            ));
        }

        let warnings: Vec<String> = report.warnings.iter().map(format_import_warning_line).collect();

        let active_sheet_name = self.xlsx_sheets.get(self.active_preview_sheet_index).map(|s| s.name.as_str());
        let preview_ds = active_sheet_name
            .and_then(|name| report.document.data_sheets.iter().find(|ds| ds.title == name || ds.title.starts_with(&format!("{name} —"))))
            .or_else(|| report.document.data_sheets.first());

        let emitted_sheet_titles: Vec<String> = report.document.data_sheets.iter().map(|ds| ds.title.clone()).collect();
        let preamble_entry_count: usize = report.document.info_sheets.iter().map(|info| info.constants.len()).sum();

        let table = preview_ds.map(|ds| {
            let mut tbl = datasheet_to_preview_table(ds, MAX_PREVIEW_ROWS, MAX_PREVIEW_COLS);
            tbl.emitted_sheet_count = emitted_sheet_titles.len();
            tbl.emitted_sheet_titles = emitted_sheet_titles;
            tbl.preamble_entry_count = preamble_entry_count;
            tbl
        });

        SpreadsheetPreviewSnapshot { table, warnings, skipped_notices, error: None }
    }

    fn compute_delimited_preview(&self) -> SpreadsheetPreviewSnapshot {
        let prepared = match self.prepare_delimited_for_import() {
            Ok(p) => p,
            Err(err) => return SpreadsheetPreviewSnapshot { error: Some(err), ..SpreadsheetPreviewSnapshot::default() },
        };

        let multi = match import_csv_sheets_with_filter(
            SheetId::new("preview"),
            self.default_title_stem(),
            &prepared.csv_text,
            prepared.resolved_kind,
            SubcolumnMode::Single,
            &prepared.csv_opts,
            &prepared.filter,
            prepared.split_by_column,
            prepared.extract_preamble_info,
        ) {
            Ok(res) => res,
            Err(err) => return SpreadsheetPreviewSnapshot { error: Some(err.to_string()), ..SpreadsheetPreviewSnapshot::default() },
        };

        let warnings: Vec<String> = multi.warnings.iter().map(format_import_warning_line).collect();
        let emitted_sheet_titles: Vec<String> = multi.sheets.iter().map(|ds| ds.title.clone()).collect();
        let preamble_entry_count = multi.info_sheet.as_ref().map_or(0, |info| info.constants.len());

        let mut skipped_notices = prepared.skipped_notices;
        if let Some(ds) = multi.sheets.first()
            && self.row_filter.mode == SpreadsheetRowFilterMode::MatchColumnValue
            && !self.row_filter.match_equals.trim().is_empty()
        {
            let kept = ds.archetype.row_count();
            skipped_notices.push(format!(
                "Keeping {kept} row(s) where column {} equals \"{}\".",
                self.row_filter.column_index,
                self.row_filter.match_equals.trim()
            ));
        }

        let table = multi.sheets.first().map(|ds| {
            let mut tbl = datasheet_to_preview_table(ds, MAX_PREVIEW_ROWS, MAX_PREVIEW_COLS);
            tbl.emitted_sheet_count = emitted_sheet_titles.len();
            tbl.emitted_sheet_titles = emitted_sheet_titles;
            tbl.preamble_entry_count = preamble_entry_count;
            tbl
        });

        SpreadsheetPreviewSnapshot { table, warnings, skipped_notices, error: None }
    }

    /// Whether the current delimited configuration matches [`ImportLinkSpec`] semantics cleanly
    /// (preview == unlinked == live-linked without silent divergence).
    #[must_use]
    pub fn supports_live_link(&self) -> bool {
        let transpose_with_post_filter = self.reshape.kind == SpreadsheetReshapeKind::Transpose
            && (self.row_filter.col_start.is_some()
                || self.row_filter.col_end.is_some()
                || self.row_filter.row_match().is_some()
                || self.row_filter.decimate_every_k.is_some_and(|k| k > 1));
        let row_match_and_decimate = self.row_filter.row_match().is_some() && self.row_filter.decimate_every_k.is_some_and(|k| k > 1);
        !self.file_path.trim().is_empty()
            && matches!(self.file_kind, SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv)
            && self.row_filter.split_by_column().is_none()
            && self.reshape.kind != SpreadsheetReshapeKind::RowWrapBlock
            && !self.reshape.skip_blank_rows
            && !transpose_with_post_filter
            && !row_match_and_decimate
            && self.header_rows <= 1
            && !self.has_row_titles
            && !self.extract_preamble_info
    }

    /// Prepare delimited CSV/TSV text, filter spec, options, and resolved archetype used identically
    /// by both [`Self::compute_preview`] and [`commit_spreadsheet_import_preview`].
    ///
    /// # Errors
    /// Returns an error if options are contradictory (e.g. invalid row/column window or reshape).
    pub fn prepare_delimited_for_import(&self) -> Result<PreparedDelimitedImport, String> {
        let delim = if self.delimiter == '\0' { '\t' } else { self.delimiter };
        let dec = if self.decimal_separator == ',' { ',' } else { '.' };
        let mut csv_opts = match (delim, dec) {
            ('\t', _) => CsvOptions::tsv(),
            (';', ',') => CsvOptions::european_csv(),
            _ => CsvOptions::csv(),
        };
        csv_opts.delimiter = delim;
        csv_opts.decimal_separator = dec;
        csv_opts.header_rows = self.header_rows;
        csv_opts.has_row_titles = self.has_row_titles;
        csv_opts.parse_asterisk_exclusions = self.row_filter.parse_asterisk_exclusions;

        let raw_row_window = match (self.skip_rows > 0, self.row_filter.row_end) {
            (false, None) => None,
            (true, None) => Some((self.skip_rows, usize::MAX / 2)),
            (_, Some(end)) => {
                if end < self.skip_rows {
                    return Err(format!("Last row ({end}) must be greater than or equal to skipped rows ({}).", self.skip_rows));
                }
                Some((self.skip_rows, end))
            }
        };

        let mut skipped_notices = Vec::new();
        let needs_text_transform = self.reshape.skip_blank_rows || self.reshape.kind != SpreadsheetReshapeKind::StandardGrid;

        let (effective_text, row_window) = if needs_text_transform {
            let mut records = parse_delimited_records(&self.raw_text, &csv_opts).map_err(|err| err.to_string())?;
            let total_before = records.len();
            if let Some(end) = self.row_filter.row_end {
                records.truncate(end.saturating_add(1));
            }
            let skipped_leading = self.skip_rows.min(records.len());
            if skipped_leading > 0 {
                records.drain(..skipped_leading);
                skipped_notices.push(format!("Skipping {skipped_leading} leading row(s) before headers."));
            }
            if self.reshape.skip_blank_rows {
                let before_blank = records.len();
                records.retain(|row| row.iter().any(|c| !c.trim().is_empty()));
                let blank_removed = before_blank.saturating_sub(records.len());
                if blank_removed > 0 {
                    skipped_notices.push(format!("Skipped {blank_removed} blank row(s)."));
                }
            }
            match self.reshape.kind {
                SpreadsheetReshapeKind::StandardGrid => {}
                SpreadsheetReshapeKind::Transpose => {
                    records = transpose_string_matrix(&records);
                    skipped_notices.push(String::from("Transposed rows and columns."));
                }
                SpreadsheetReshapeKind::RowWrapBlock => {
                    let per_row = self.reshape.values_per_row.max(1);
                    let flat: Vec<String> = records.into_iter().flatten().filter(|s| !s.trim().is_empty()).collect();
                    records = flat.chunks(per_row).map(<[String]>::to_vec).collect();
                    skipped_notices.push(format!("Wrapped values into {per_row} column(s) per row (from {total_before} raw rows)."));
                }
            }
            (write_delimited_records(&records, &csv_opts), None)
        } else {
            if self.skip_rows > 0 {
                skipped_notices.push(format!("Skipping {} leading row(s) before headers.", self.skip_rows));
            }
            (self.raw_text.clone(), raw_row_window)
        };

        if let Some(end) = self.row_filter.row_end {
            skipped_notices.push(format!("Row range limited to rows {}..={}.", self.skip_rows + 1, end + 1));
        }

        let col_window = match (self.row_filter.col_start, self.row_filter.col_end) {
            (None, None) => None,
            (Some(s), Some(e)) => {
                if e < s {
                    return Err(format!("Last column ({e}) must be greater than or equal to first column ({s})."));
                }
                skipped_notices.push(format!("Column range limited to columns {s}..={e}."));
                Some((s, e))
            }
            (Some(s), None) => {
                skipped_notices.push(format!("Skipping first {s} column(s)."));
                Some((s, usize::MAX / 2))
            }
            (None, Some(e)) => {
                skipped_notices.push(format!("Column range limited to columns 0..={e}."));
                Some((0, e))
            }
        };

        let decimate_every_k = match self.row_filter.decimate_every_k {
            Some(0) => return Err(String::from("Decimate step must be at least 1.")),
            Some(1) | None => None,
            Some(k) => {
                skipped_notices.push(format!("Keeping every {k}th data row."));
                Some(k)
            }
        };

        let filter = ImportFilterSpec {
            row_window,
            col_window,
            decimate_every_k,
            unstack_group_column: None,
            parse_asterisk_exclusions: self.row_filter.parse_asterisk_exclusions,
            row_match: self.row_filter.row_match(),
            ..ImportFilterSpec::default()
        };
        let raw_filter = ImportFilterSpec { row_window: raw_row_window, ..filter.clone() };

        let resolved_kind = match self.target_kind {
            Some(explicit) => explicit,
            None => infer_delimited_table_kind(&effective_text, &csv_opts, &filter, self.row_filter.split_by_column()),
        };

        let can_use_disk_path = !needs_text_transform && !self.file_path.trim().is_empty();
        Ok(PreparedDelimitedImport {
            csv_text: effective_text,
            use_disk_path: can_use_disk_path,
            csv_opts,
            filter,
            raw_filter,
            resolved_kind,
            split_by_column: self.row_filter.split_by_column(),
            extract_preamble_info: self.extract_preamble_info && !needs_text_transform,
            skipped_notices,
        })
    }

    /// Extract a numeric plate matrix (up to 96 or 384 wells) from the un-truncated parsed
    /// source table so clicking **Open Plate Map Editor** under **More options** hands off
    /// exact well coordinates without `MAX_PREVIEW_COLS` truncation or left-shifting (`DELTA-UI-2`).
    #[must_use]
    pub fn extract_plate_values_for_editor(&self) -> Option<(Vec<Option<f64>>, bool)> {
        if !self.has_loaded_source() || self.load_error.is_some() {
            return None;
        }
        let table = match self.file_kind {
            SpreadsheetFileKind::Xlsx => {
                let selected_names = self.selected_xlsx_sheet_names();
                if !self.xlsx_sheets.is_empty() && selected_names.is_empty() {
                    return None;
                }
                let trimmed_range = self.cell_range.trim();
                let single_sheet = selected_names.len() <= 1;
                let active_range = if !trimmed_range.is_empty() && single_sheet { Some(trimmed_range.to_owned()) } else { None };
                let use_explicit_sheets = !self.xlsx_sheets.is_empty() && !self.all_eligible_xlsx_sheets_selected();
                let opts = XlsxImportOptions {
                    sheet_names: use_explicit_sheets.then_some(selected_names),
                    sheet_indices: None,
                    has_header: self.header_rows > 0,
                    header_rows: self.header_rows,
                    has_row_titles: self.has_row_titles,
                    table_kind: self.target_kind,
                    subcolumn_mode: SubcolumnMode::Single,
                    include_hidden: self.include_hidden_sheets,
                    title: Some(self.default_title_stem()),
                    cell_range: active_range,
                    skip_rows: self.skip_rows,
                    fill_merged_cells: self.reshape.fill_merged_cells,
                    split_by_column: self.row_filter.split_by_column(),
                    row_match: self.row_filter.row_match(),
                    extract_preamble_info: self.extract_preamble_info,
                };
                let report = import_xlsx_bytes_with_options(&self.raw_bytes_cache, &opts).ok()?;
                let active_sheet_name = self.xlsx_sheets.get(self.active_preview_sheet_index).map(|s| s.name.as_str());
                let ds = active_sheet_name
                    .and_then(|name| report.document.data_sheets.iter().find(|ds| ds.title == name || ds.title.starts_with(&format!("{name} —"))))
                    .or_else(|| report.document.data_sheets.first())?;
                datasheet_to_preview_table(ds, usize::MAX, usize::MAX)
            }
            SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => {
                let prepared = self.prepare_delimited_for_import().ok()?;
                let multi = import_csv_sheets_with_filter(
                    SheetId::new("plate-extract"),
                    self.default_title_stem(),
                    &prepared.csv_text,
                    prepared.resolved_kind,
                    SubcolumnMode::Single,
                    &prepared.csv_opts,
                    &prepared.filter,
                    prepared.split_by_column,
                    prepared.extract_preamble_info,
                )
                .ok()?;
                let ds = multi.sheets.first()?;
                datasheet_to_preview_table(ds, usize::MAX, usize::MAX)
            }
        };

        let preset = LocalePreset::for_locale("en");
        let has_rt_col = table.headers.first().is_some_and(|h| h == "Row Title");
        let start_col = if has_rt_col {
            1
        } else {
            let max_cols = table.rows.iter().map(Vec::len).max().unwrap_or(0);
            let col0_all_non_numeric = max_cols > 1
                && table.rows.iter().all(|r| r.first().is_none_or(|c| parse_plate_cell_opt(c, &preset).is_none()))
                && table.rows.iter().any(|r| r.get(1..).is_some_and(|rest| rest.iter().any(|c| parse_plate_cell_opt(c, &preset).is_some())));
            usize::from(col0_all_non_numeric)
        };

        let mut vals = Vec::new();
        for row in &table.rows {
            for cell in row.get(start_col..).unwrap_or(&[]) {
                vals.push(parse_plate_cell_opt(cell, &preset));
            }
        }
        if vals.iter().all(Option::is_none) {
            return None;
        }
        let is_384 = vals.len() > 96;
        let target_len = if is_384 { 384 } else { 96 };
        vals.truncate(target_len);
        vals.resize(target_len, None);
        Some((vals, is_384))
    }
}

/// Synchronize live `text_field_buffers` edits for `import_paste.input.*` into unified `app.grid.import`
/// and `app.grid.import_reshape`.
pub fn on_text_field_changed(app: &mut UiApp, field_id: &str, text: &str) {
    if !field_id.starts_with("import_paste.input.") {
        return;
    }
    apply_single_text_field(app, field_id, text);
    app.grid.import.touch();
}

pub(crate) fn sync_text_buffers_into_state(app: &mut UiApp) {
    let entries: Vec<(String, String)> = app
        .interaction
        .text_field_buffers
        .iter()
        .filter(|(k, _)| k.starts_with("import_paste.input."))
        .map(|(k, v)| (k.clone(), v.text.clone()))
        .collect();
    for (wid, text) in entries {
        apply_single_text_field(app, &wid, &text);
    }
}

fn apply_single_text_field(app: &mut UiApp, wid: &str, text: &str) {
    match wid {
        "import_paste.input.title" => app.grid.import_reshape.title = text.to_owned(),
        "import_paste.input.x_title" => app.grid.import_reshape.x_title = text.to_owned(),
        "import_paste.input.csv" => {
            app.grid.import.raw_text = text.to_owned();
            app.grid.import_reshape.tidy_csv = text.to_owned();
        }
        "import_paste.input.path" => {
            app.grid.import.file_path = text.to_owned();
        }
        "import_paste.input.plate_values" => {
            if text.trim().is_empty() {
                app.grid.import_reshape.plate_values.clear();
            } else {
                let mut preset = LocalePreset::period_comma("en-US");
                preset.decimal_separator = app.grid.import_reshape.decimal_separator;
                if let Ok(vals) = reshape::parse_plate_values_text_with_locale(text, &preset) {
                    app.grid.import_reshape.plate_values = vals;
                }
            }
        }
        "import_paste.input.group_col" => app.grid.import_reshape.group_col = text.to_owned(),
        "import_paste.input.value_col" => app.grid.import_reshape.value_col = text.to_owned(),
        "import_paste.input.x_col" => app.grid.import_reshape.x_col = (!text.trim().is_empty()).then(|| text.trim().to_owned()),
        "import_paste.input.replicate_col" => app.grid.import_reshape.replicate_col = (!text.trim().is_empty()).then(|| text.trim().to_owned()),
        "import_paste.input.excluded_col" => app.grid.import_reshape.excluded_col = (!text.trim().is_empty()).then(|| text.trim().to_owned()),
        "import_paste.input.filter_pattern" => app.grid.import.filter_pattern = text.to_owned(),
        "import_paste.input.exclude_predicate" => app.grid.import.exclude_predicate = text.to_owned(),
        "import_paste.input.link_id" => app.grid.import.link_id = text.to_owned(),
        "import_paste.input.notes" => app.grid.import.provenance_note = text.to_owned(),
        _ => {}
    }
}

/// Shared bounded file reader enforcing [`ExternalPathPolicy`] across all import entrypoints.
pub(crate) fn read_file_bytes_with_policy(
    raw_path: &str,
    policy: &ExternalPathPolicy,
    max_bytes: usize,
    kind_label: &str,
) -> Result<Vec<u8>, String> {
    if raw_path.contains('\0') {
        return Err(format!("{kind_label} path contains an invalid NUL byte"));
    }
    match policy {
        ExternalPathPolicy::Unconstrained => curvebook_platform::fs::read_regular_file_bytes(std::path::Path::new(raw_path), max_bytes)
            .map_err(|err| format!("failed to read {kind_label} `{raw_path}`: {err}")),
        ExternalPathPolicy::RejectExternal => Err(format!("external filesystem reads are disabled by path policy for `{raw_path}`")),
        ExternalPathPolicy::Workdir(guard) => guard.read_regular_file_bytes(raw_path, max_bytes).map_err(|err| match err {
            curvebook_platform::PlatformError::PathEscape { .. } => {
                format!("{kind_label} `{raw_path}` blocked by workdir policy: {err}")
            }
            other => format!("failed to read {kind_label} `{raw_path}`: {other}"),
        }),
    }
}

fn is_english_thousands_grouped(t: &str) -> bool {
    let s = t.strip_prefix(['+', '-']).unwrap_or(t);
    let (mantissa, _exp) = s.split_once(['e', 'E']).unwrap_or((s, ""));
    let (int_part, frac_part) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if !frac_part.is_empty() && !frac_part.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut groups = int_part.split(',');
    let Some(first) = groups.next() else {
        return false;
    };
    if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut saw_group = false;
    for g in groups {
        if g.len() != 3 || !g.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        saw_group = true;
    }
    saw_group
}

fn parse_plate_cell_opt(raw: &str, preset: &LocalePreset) -> Option<f64> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(v) = parse_localized_number_input(t, preset).filter(|v| v.is_finite()) {
        return Some(v);
    }
    if preset.decimal_separator == '.' && is_english_thousands_grouped(t) {
        return t.replace(',', "").parse::<f64>().ok().filter(|v| v.is_finite());
    }
    if preset.decimal_separator == ',' && !t.contains(',') {
        return t.parse::<f64>().ok().filter(|v| v.is_finite());
    }
    None
}
