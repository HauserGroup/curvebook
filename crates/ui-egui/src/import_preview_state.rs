//! Unified desktop spreadsheet import preview state, live preview evaluation, and commit pipeline
//! for `.xlsx`, `.csv`, and `.tsv` files (`R10.38`).
//!
//! Designed so both **Import Data** (File menu, Welcome Hub, host command) and desktop spreadsheet
//! drag-and-drop populate the exact same [`SpreadsheetImportPreviewState`], render one unified
//! preview modal with a collapsible **More options** section, and commit through canonical engine
//! commands (`table.importXlsx`, `table.importCsv`, `table.pasteLink`, `project.new`) with full
//! preview-to-commit cell parity.
//!
//! The nested option groups ([`SpreadsheetRowFilterOptions`], [`SpreadsheetReshapeOptions`], and
//! [`SpreadsheetSourceLinkOptions`]) provide explicit extension seams for `R10.33` file-import
//! options under **More options**.

use std::path::Path;

use curvebook_doc::{
    Cell, CellValue, ColumnEqualsFilter, DataSheet, ImportFilterSpec, SheetId, SubcolumnMode, TableArchetype, TableKind, XColumnMode,
};
#[cfg(not(target_arch = "wasm32"))]
use curvebook_doc::{ErrorCode, ImportLinkSpec, ImportPlacementSpec, LinkSource, PlacementMode};
#[cfg(not(target_arch = "wasm32"))]
use curvebook_engine::EngineError;
use curvebook_engine::ExternalPathPolicy;
use curvebook_format::{
    CsvOptions, ImportWarning, MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES, XlsxImportOptions, decode_delimited_text_bytes,
    import_csv_sheets_with_filter, import_xlsx_bytes_with_options, list_xlsx_sheets, parse_delimited_records, write_delimited_records,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[cfg(not(target_arch = "wasm32"))]
use crate::UiApp;
#[cfg(not(target_arch = "wasm32"))]
use crate::dialogs_canvas::ActiveDialog;
#[cfg(not(target_arch = "wasm32"))]
use crate::egui_shell::UiIntentOutcome;
#[cfg(not(target_arch = "wasm32"))]
use crate::grid_view::ImportReshapeMode;
use crate::grid_view::format_cell_display;
use crate::i18n::LocalePreset;

/// Maximum data rows materialized in the live preview table to keep per-frame layout bounded.
pub const MAX_PREVIEW_ROWS: usize = 40;

/// Maximum columns materialized in the live preview table to keep horizontal scrolling responsive.
pub const MAX_PREVIEW_COLS: usize = 24;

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
///
/// - When `path` is `None` (`needs_file() == true`), the desktop host supplies the native file
///   chooser (`xlsx`, `csv`, `tsv`) and re-enters the same request with `path: Some(chosen)`.
/// - When `path` is `Some(...)`, the host skips the chooser and opens the unified preview directly
///   for that file.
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

/// Extensible row-filtering options under **More options** (`R10.38`; extension seam for `R10.33`).
///
/// Future `R10.33` rules (`skip_rows_until`, `skip_rows_after`, `skip_every_row_where`,
/// `decimate_cols`) attach directly to this struct.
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

/// Block or plate reshaping mode under **More options › Reshaping** (`R10.38`; extension seam for `R10.33`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SpreadsheetReshapeKind {
    #[default]
    StandardGrid,
    Transpose,
    RowWrapBlock,
}

/// Extensible reshaping options under **More options** (`R10.38`; extension seam for `R10.33`).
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

/// Extensible source-linking and metadata options under **More options** (`R10.38`; extension seam for `R10.33`).
///
/// Future `R10.33` rules (`auto_update_on_change`, `rename_table_mode`) attach directly to this struct.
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

/// Worksheet metadata row displayed in the unified `.xlsx` import preview (`R10.38`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewXlsxSheetInfo {
    pub index: usize,
    pub name: String,
    pub hidden: bool,
    pub selected: bool,
}

/// Unified state for importing `.xlsx`, `.csv`, and `.tsv` spreadsheets (`R10.38`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpreadsheetImportPreviewState {
    pub file_path: String,
    pub file_name: String,
    pub file_kind: SpreadsheetFileKind,
    #[serde(skip)]
    pub raw_bytes_cache: Vec<u8>,
    #[serde(skip)]
    pub raw_text_cache: String,
    #[serde(skip)]
    pub path_policy: ExternalPathPolicy,
    pub load_error: Option<String>,
    /// Available worksheets in a loaded `.xlsx` workbook.
    pub xlsx_sheets: Vec<PreviewXlsxSheetInfo>,
    /// Zero-based index into `xlsx_sheets` currently displayed in the live preview.
    pub active_preview_sheet_index: usize,
    /// When true, clicking a worksheet pill toggles its inclusion instead of single-selecting it.
    #[serde(default)]
    pub multi_select_sheets: bool,
    /// Whether hidden worksheets are eligible when importing all sheets.
    pub include_hidden_sheets: bool,
    /// Leading rows skipped before column headers (works for `.xlsx`, `.csv`, and `.tsv`).
    pub skip_rows: usize,
    /// Optional A1 range (`B4:M11`) for single-worksheet `.xlsx` import.
    pub cell_range: String,
    /// Delimiter for `.csv` / `.tsv` (auto-detected on load).
    pub delimiter: char,
    /// Decimal separator for `.csv` / `.tsv` (`.` or `,`, auto-detected on load).
    pub decimal_separator: char,
    /// Number of header rows merged into column titles (`0`..=`3`; auto-detected on load).
    pub header_rows: usize,
    /// Detected default header rows on load (displayed for transparency).
    pub detected_header_rows: usize,
    /// Treat first column as row titles.
    pub has_row_titles: bool,
    /// Target table archetype (`None` = Auto-detect per table).
    pub target_kind: Option<TableKind>,
    /// Destination mode (`AddToCurrentProject` by default in an open project).
    pub destination: SpreadsheetImportDestination,
    /// Whether the active project already has sheets or unsaved changes when opened.
    pub project_has_content: bool,
    /// Whether the collapsible **More options** disclosure is currently expanded.
    pub more_options_expanded: bool,
    pub row_filter: SpreadsheetRowFilterOptions,
    pub reshape: SpreadsheetReshapeOptions,
    pub source_link: SpreadsheetSourceLinkOptions,
    /// Monotonic revision bumped whenever options or source bytes change for preview memoization.
    pub revision: u64,
}

impl Default for SpreadsheetImportPreviewState {
    fn default() -> Self {
        Self {
            file_path: String::new(),
            file_name: String::new(),
            file_kind: SpreadsheetFileKind::Csv,
            raw_bytes_cache: Vec::new(),
            raw_text_cache: String::new(),
            path_policy: ExternalPathPolicy::Unconstrained,
            load_error: None,
            xlsx_sheets: Vec::new(),
            active_preview_sheet_index: 0,
            multi_select_sheets: false,
            include_hidden_sheets: false,
            skip_rows: 0,
            cell_range: String::new(),
            delimiter: ',',
            decimal_separator: '.',
            header_rows: 1,
            detected_header_rows: 1,
            has_row_titles: false,
            target_kind: None,
            destination: SpreadsheetImportDestination::AddToCurrentProject,
            project_has_content: false,
            more_options_expanded: false,
            row_filter: SpreadsheetRowFilterOptions::default(),
            reshape: SpreadsheetReshapeOptions::default(),
            source_link: SpreadsheetSourceLinkOptions::default(),
            revision: 0,
        }
    }
}

impl SpreadsheetImportPreviewState {
    /// Bump revision after any state edit so cached preview snapshots refresh cleanly.
    pub fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    /// Return `true` when spreadsheet bytes or delimited text are loaded and ready to preview.
    #[must_use]
    pub fn has_loaded_source(&self) -> bool {
        match self.file_kind {
            SpreadsheetFileKind::Xlsx => !self.raw_bytes_cache.is_empty(),
            SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => !self.raw_text_cache.is_empty(),
        }
    }

    /// Reset to an empty preview waiting for the user to choose or enter a spreadsheet file path.
    pub fn open_empty(&mut self, policy: &ExternalPathPolicy, project_has_content: bool) {
        let next_rev = self.revision.wrapping_add(1);
        *self = Self {
            path_policy: policy.clone(),
            project_has_content,
            destination: SpreadsheetImportDestination::AddToCurrentProject,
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
        let bytes = read_spreadsheet_bytes_with_policy(trimmed, policy, max_bytes)?;
        let file_name = path_ref.file_name().and_then(|n| n.to_str()).unwrap_or(trimmed).to_owned();

        let next_rev = self.revision.wrapping_add(1);
        let mut next = Self {
            file_path: trimmed.to_owned(),
            file_name,
            file_kind: kind,
            path_policy: policy.clone(),
            project_has_content,
            destination: SpreadsheetImportDestination::AddToCurrentProject,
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
                        PreviewXlsxSheetInfo { index: s.index, name: s.name, hidden, selected: if any_visible { !hidden } else { true } }
                    })
                    .collect();
                next.active_preview_sheet_index = next.xlsx_sheets.iter().position(|s| s.selected).unwrap_or(0);
                next.raw_bytes_cache = bytes;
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
                next.raw_text_cache = text;
            }
        }

        *self = next;
        Ok(())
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

    /// Evaluate the live preview table, warnings, and skipped-input summary using the exact same
    /// parsers that `commit_spreadsheet_import_preview` executes.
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
            extract_preamble_info: self.source_link.extract_preamble_info,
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

        // Pick the previewed worksheet matching `active_preview_sheet_index` when possible.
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

    /// Prepare delimited CSV/TSV text, filter spec, options, and resolved archetype used identically
    /// by both [`Self::compute_preview`] and `commit_spreadsheet_import_preview`.
    ///
    /// # Errors
    /// Returns an error if options are contradictory (e.g. invalid row/column window or reshape).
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
            && !self.source_link.extract_preamble_info
    }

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
            let mut records = parse_delimited_records(&self.raw_text_cache, &csv_opts).map_err(|err| err.to_string())?;
            let total_before = records.len();
            // Slice the raw source row window [skip_rows..=row_end] BEFORE blank-row dropping,
            // transpose, or wrapping so preview, unlinked commit, and notices share identical rows.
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
            (self.raw_text_cache.clone(), raw_row_window)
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
            extract_preamble_info: self.source_link.extract_preamble_info && !needs_text_transform,
            skipped_notices,
        })
    }

    /// Build exact JSON parameters for `table.importXlsx`.
    #[must_use]
    pub fn build_xlsx_import_params(&self) -> Option<Value> {
        let mut obj = serde_json::Map::new();
        if !self.file_path.trim().is_empty() {
            obj.insert(String::from("path"), json!(self.file_path.trim()));
        } else if !self.raw_bytes_cache.is_empty() {
            obj.insert(String::from("bytes_base64"), json!(curvebook_platform::base64::encode(&self.raw_bytes_cache)));
        } else {
            return None;
        }

        let selected = self.selected_xlsx_sheet_names();
        let use_explicit_sheets = !self.xlsx_sheets.is_empty() && !self.all_eligible_xlsx_sheets_selected();
        if use_explicit_sheets && !selected.is_empty() {
            obj.insert(String::from("sheets"), json!(selected));
        }

        let merge = self.destination == SpreadsheetImportDestination::AddToCurrentProject;
        obj.insert(String::from("merge"), json!(merge));
        obj.insert(String::from("has_header"), json!(self.header_rows > 0));
        obj.insert(String::from("header_rows"), json!(self.header_rows));
        obj.insert(String::from("has_row_titles"), json!(self.has_row_titles));
        obj.insert(String::from("include_hidden"), json!(self.include_hidden_sheets));
        if let Some(kind) = self.target_kind {
            obj.insert(String::from("archetype"), json!(table_kind_param_name(kind)));
        }
        let range_trim = self.cell_range.trim();
        if !range_trim.is_empty() && selected.len() <= 1 {
            obj.insert(String::from("cell_range"), json!(range_trim));
        }
        if self.skip_rows > 0 {
            obj.insert(String::from("skip_rows"), json!(self.skip_rows));
        }
        if self.reshape.fill_merged_cells {
            obj.insert(String::from("fill_merged_cells"), json!(true));
        }
        if let Some(col) = self.row_filter.split_by_column() {
            obj.insert(String::from("split_by_column"), json!(col));
        } else if let Some(rm) = self.row_filter.row_match() {
            obj.insert(String::from("row_match"), json!({ "column": rm.column, "equals": rm.equals, "drop_column": rm.drop_column }));
        }
        if self.source_link.extract_preamble_info {
            obj.insert(String::from("extract_preamble_info"), json!(true));
        }
        Some(Value::Object(obj))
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
                    extract_preamble_info: self.source_link.extract_preamble_info,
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

fn parse_plate_cell_opt(raw: &str, preset: &LocalePreset) -> Option<f64> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    crate::grid_view::parse_localized_number_input(t, preset)
        .filter(|v| v.is_finite())
        .or_else(|| t.replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite()))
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

/// Execute the configured unified spreadsheet import preview against `app.session` (`R10.38`).
///
/// Guarantees cells and headers match the live preview, preserves existing sheets under
/// [`SpreadsheetImportDestination::AddToCurrentProject`], replaces the workspace cleanly under
/// [`SpreadsheetImportDestination::OpenAsNewProject`], and records warnings on `app.import_warnings`
/// without popping up a redundant post-import warning dialog.
///
/// # Errors
/// Returns an [`EngineError`] if no file is loaded, worksheet/filter validation fails, or the
/// underlying engine command returns an error.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn commit_spreadsheet_import_preview(app: &mut UiApp) -> Result<UiIntentOutcome, EngineError> {
    let st = app.grid.import_preview.clone();
    if !st.has_loaded_source() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "choose a .xlsx, .csv, or .tsv file before importing"));
    }
    let merge = st.destination == SpreadsheetImportDestination::AddToCurrentProject;
    let source_label = if !st.file_name.trim().is_empty() { st.file_name.clone() } else { st.file_path.clone() };

    let (command_id, outcome) = match st.file_kind {
        SpreadsheetFileKind::Xlsx => {
            if !st.xlsx_sheets.is_empty() && st.selected_xlsx_sheet_names().is_empty() {
                return Err(EngineError::with_code(ErrorCode::BadInput, "select at least one worksheet before importing"));
            }
            let Some(params) = st.build_xlsx_import_params() else {
                return Err(EngineError::with_code(ErrorCode::BadInput, "choose a valid .xlsx workbook before importing"));
            };
            let out = app.execute_session_ui_cmd("table.importXlsx", params)?;
            if !merge {
                app.session_mut().set_file_path(None, false);
            }
            if let Some(first_id) =
                out.payload.get("imported_sheet_ids").and_then(Value::as_array).and_then(|arr| arr.first()).and_then(Value::as_str)
            {
                let _ = app.execute_typed(curvebook_engine::EngineCommand::SheetSelect(curvebook_engine::cmd::sheet::SelectSheetParams {
                    sheet_id: first_id.to_owned(),
                    mode: None,
                }));
            }
            (String::from("table.importXlsx"), out)
        }
        SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => {
            let prepared = st.prepare_delimited_for_import().map_err(|msg| EngineError::with_code(ErrorCode::BadInput, msg))?;
            let title = st.default_title_stem();
            let archetype_str = table_kind_param_name(prepared.resolved_kind);
            let delim_str = prepared.csv_opts.delimiter.to_string();
            let dec_str = prepared.csv_opts.decimal_separator.to_string();
            let use_live_link = st.source_link.link_to_source_file && st.supports_live_link();

            app.execute_atomic_group(|a| {
                if !merge {
                    a.execute_session_typed_cmd(curvebook_engine::EngineCommand::ProjectNew(curvebook_engine::cmd::project::NewProjectParams {
                        title: Some(title.clone()),
                    }))?;
                }
                let (cmd_id, out) = if use_live_link {
                    let created = a.execute_session_typed_cmd(curvebook_engine::EngineCommand::SheetCreateData(
                        curvebook_engine::cmd::sheet::CreateDataParams {
                            kind: Some(archetype_str.to_owned()),
                            title: Some(title.clone()),
                            auto_graph: Some(false),
                            ..Default::default()
                        },
                    ))?;
                    let target_id = created
                        .payload
                        .get("sheet_id")
                        .and_then(Value::as_str)
                        .and_then(|s| SheetId::try_new(s).ok())
                        .or_else(|| a.session().document().data_sheets.last().map(|s| s.id.clone()))
                        .ok_or_else(|| EngineError::with_code(ErrorCode::Conflict, "failed to create target data sheet for linked import"))?;
                    let link_spec = ImportLinkSpec {
                        source: LinkSource::ExternalDelimitedFile {
                            path: st.file_path.trim().to_owned(),
                            delimiter: prepared.csv_opts.delimiter,
                            decimal_separator: prepared.csv_opts.decimal_separator,
                        },
                        filter: prepared.raw_filter.clone(),
                        placement: ImportPlacementSpec {
                            mode: PlacementMode::Overwrite,
                            transpose: st.reshape.kind == SpreadsheetReshapeKind::Transpose,
                            propagate_title_header: st.header_rows > 0,
                            skip_contiguous_blanks: st.reshape.skip_blank_rows,
                            ..ImportPlacementSpec::default()
                        },
                    };
                    let link_id = (!st.source_link.link_id.trim().is_empty()).then(|| st.source_link.link_id.trim().to_owned());
                    let out = a.execute_session_typed_cmd(curvebook_engine::EngineCommand::TablePasteLink(
                        curvebook_engine::cmd::table::PasteLinkParams {
                            target_sheet_id: target_id.as_str().to_owned(),
                            link_id,
                            link_spec: Some(json!(link_spec)),
                            ..Default::default()
                        },
                    ))?;
                    let _ = a.execute_typed(curvebook_engine::EngineCommand::SheetSelect(curvebook_engine::cmd::sheet::SelectSheetParams {
                        sheet_id: target_id.as_str().to_owned(),
                        mode: None,
                    }));
                    (String::from("table.pasteLink"), out)
                } else {
                    let mut csv_params = curvebook_engine::cmd::table::ImportCsvParams {
                        title: Some(title.clone()),
                        archetype: Some(archetype_str.to_owned()),
                        delimiter: Some(delim_str.clone()),
                        decimal_separator: Some(dec_str.clone()),
                        has_header: Some(st.header_rows > 0),
                        header_rows: Some(st.header_rows),
                        has_row_titles: Some(st.has_row_titles),
                        split_by_column: prepared.split_by_column,
                        extract_preamble_info: prepared.extract_preamble_info.then_some(true),
                        ..Default::default()
                    };
                    if prepared.use_disk_path {
                        csv_params.path = Some(st.file_path.trim().to_owned());
                    } else {
                        csv_params.csv = Some(prepared.csv_text.clone());
                    }
                    if prepared.filter != ImportFilterSpec::default() {
                        csv_params.filter = Some(json!(prepared.filter));
                    }
                    let out = a.execute_session_typed_cmd(curvebook_engine::EngineCommand::TableImportCsv(csv_params))?;
                    if let Some(first_id) = out.payload.get("sheet_id").and_then(Value::as_str).or_else(|| {
                        out.payload.get("imported_sheet_ids").and_then(Value::as_array).and_then(|arr| arr.first()).and_then(Value::as_str)
                    }) {
                        let _ = a.execute_typed(curvebook_engine::EngineCommand::SheetSelect(curvebook_engine::cmd::sheet::SelectSheetParams {
                            sheet_id: first_id.to_owned(),
                            mode: None,
                        }));
                    }
                    (String::from("table.importCsv"), out)
                };
                Ok::<_, EngineError>((cmd_id, out))
            })?
        }
    };

    // Warnings were already surfaced directly on the preview before commit; persist them to
    // `app.import_warnings` so the status footer pill & File > Import > Import Warnings stay accurate
    // without blocking the workspace with a duplicate popup.
    app.record_import_warnings_with_modal(&command_id, &source_label, &outcome, false);
    app.canvas_dialogs.active_dialog = ActiveDialog::None;
    app.nav.welcome.open = false;
    app.sync_views();
    Ok(UiIntentOutcome::Engine { command_id, outcome })
}

/// Hand off from the unified spreadsheet preview into the interactive Plate Map Editor (`R10.38`).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open_plate_map_editor_from_import_preview(app: &mut UiApp) {
    if let Some((vals, is_384)) = app.grid.import_preview.extract_plate_values_for_editor() {
        app.grid.import_reshape.mode = if is_384 { ImportReshapeMode::Plate384 } else { ImportReshapeMode::Plate96 };
        app.grid.import_reshape.plate_values = vals;
        let expected = if is_384 { 384 } else { 96 };
        if app.grid.import_reshape.plate_roles.len() != expected {
            app.grid.import_reshape.plate_roles =
                crate::egui_shell::import_wizard::default_plate_roles(is_384, app.grid.import_reshape.subtract_blank_mean);
        }
        let stem = app.grid.import_preview.default_title_stem();
        if !stem.is_empty() {
            app.grid.import_reshape.title = stem;
        }
    }
    app.canvas_dialogs.open_import_reshape();
    app.sync_views();
}

/// Canonical parameter string accepted by `table.importXlsx`, `table.importCsv`, and `sheet.createData`.
#[must_use]
pub const fn table_kind_param_name(kind: TableKind) -> &'static str {
    match kind {
        TableKind::Xy => "xy",
        TableKind::Column => "column",
        TableKind::Grouped => "grouped",
        TableKind::Contingency => "contingency",
        TableKind::Survival => "survival",
        TableKind::PartsOfWhole => "parts_of_whole",
        TableKind::MultipleVariables => "multiple_variables",
        TableKind::Nested => "nested",
    }
}

/// Convert any [`DataSheet`] into a bounded [`SpreadsheetPreviewTable`] reflecting exact headers,
/// row titles, X/Time columns, and formatted cells.
#[must_use]
pub fn datasheet_to_preview_table(ds: &DataSheet, max_rows: usize, max_cols: usize) -> SpreadsheetPreviewTable {
    let preset = LocalePreset::for_locale("en");
    let total_rows = ds.archetype.row_count();
    let shown_rows = total_rows.min(max_rows);
    let (mut headers, mut rows) = match &ds.archetype {
        TableArchetype::Xy(t) => preview_xy_table(t, shown_rows, &preset),
        TableArchetype::Column(t) => preview_dataset_table(&t.row_titles, false, SubcolumnMode::Single, &t.data_sets, shown_rows, &preset),
        TableArchetype::Grouped(t) => preview_dataset_table(&t.row_titles, false, t.subcolumn_mode, &t.data_sets, shown_rows, &preset),
        TableArchetype::Contingency(t) => preview_dataset_table(&t.row_titles, false, SubcolumnMode::Single, &t.data_sets, shown_rows, &preset),
        TableArchetype::Survival(t) => preview_survival_table(t, shown_rows, &preset),
        TableArchetype::PartsOfWhole(t) => preview_dataset_table(&t.slice_labels, false, SubcolumnMode::Single, &t.data_sets, shown_rows, &preset),
        TableArchetype::MultipleVariables(t) => preview_mv_table(t, shown_rows, &preset),
        TableArchetype::Nested(t) => preview_nested_table(t, shown_rows, &preset),
    };

    let total_cols = headers.len().max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let truncated_cols = total_cols > max_cols;
    if truncated_cols {
        headers.truncate(max_cols);
        for row in &mut rows {
            row.truncate(max_cols);
        }
    }

    SpreadsheetPreviewTable {
        sheet_title: ds.title.clone(),
        resolved_kind: Some(ds.archetype.kind()),
        headers,
        rows,
        total_rows,
        total_cols,
        truncated_rows: total_rows > max_rows,
        truncated_cols,
        emitted_sheet_count: 1,
        emitted_sheet_titles: vec![ds.title.clone()],
        preamble_entry_count: 0,
    }
}

fn push_dataset_headers(headers: &mut Vec<String>, mode: SubcolumnMode, data_sets: &[curvebook_doc::DataSetColumn]) {
    for col in data_sets {
        let subs = col.subcolumn_count();
        if subs <= 1 {
            headers.push(col.title.clone());
        } else {
            for s in 0..subs {
                let suf = subcolumn_suffix(mode, &col.subcolumn_titles, s);
                headers.push(format!("{}:{suf}", col.title));
            }
        }
    }
}

fn push_dataset_row_cells(row: &mut Vec<String>, r: usize, data_sets: &[curvebook_doc::DataSetColumn], preset: &LocalePreset) {
    for col in data_sets {
        let subs = col.subcolumn_count().max(1);
        for s in 0..subs {
            row.push(col.cell(r, s).map_or_else(String::new, |c| format_cell_display(c, preset)));
        }
    }
}

fn preview_xy_table(t: &curvebook_doc::XyTable, shown_rows: usize, preset: &LocalePreset) -> (Vec<String>, Vec<Vec<String>>) {
    let has_rt = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty());
    let is_gen_x = matches!(t.x_mode, XColumnMode::GeneratedSequence { .. });
    let x_subs = if is_gen_x { 1 } else { t.x_mode.subcolumn_count().max(1) };
    let mut headers = Vec::new();
    if has_rt {
        headers.push(String::from("Row Title"));
    }
    for sx in 0..x_subs {
        let lbl = if x_subs <= 1 {
            t.x_title.clone()
        } else {
            t.x_subcolumn_titles.get(sx).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("{}:{}", t.x_title, sx + 1))
        };
        headers.push(lbl);
    }
    push_dataset_headers(&mut headers, t.y_subcolumn_mode, &t.data_sets);

    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        let mut row = Vec::with_capacity(headers.len());
        if has_rt {
            row.push(t.row_titles.get(r).cloned().unwrap_or_default());
        }
        for sx in 0..x_subs {
            let text = if is_gen_x && sx == 0 {
                format_cell_display(&t.materialized_x_cell_at(r), preset)
            } else {
                t.x_cells.get(r).and_then(|subs| subs.get(sx)).map_or_else(String::new, |c| format_cell_display(c, preset))
            };
            row.push(text);
        }
        push_dataset_row_cells(&mut row, r, &t.data_sets, preset);
        rows.push(row);
    }
    (headers, rows)
}

fn preview_dataset_table(
    row_titles: &[String],
    row_titles_expanded: bool,
    mode: SubcolumnMode,
    data_sets: &[curvebook_doc::DataSetColumn],
    shown_rows: usize,
    preset: &LocalePreset,
) -> (Vec<String>, Vec<Vec<String>>) {
    let has_rt = row_titles_expanded || row_titles.iter().any(|s| !s.trim().is_empty());
    let mut headers = Vec::new();
    if has_rt {
        headers.push(String::from("Row Title"));
    }
    push_dataset_headers(&mut headers, mode, data_sets);
    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        let mut row = Vec::with_capacity(headers.len());
        if has_rt {
            row.push(row_titles.get(r).cloned().unwrap_or_default());
        }
        push_dataset_row_cells(&mut row, r, data_sets, preset);
        rows.push(row);
    }
    (headers, rows)
}

fn preview_survival_table(t: &curvebook_doc::SurvivalTable, shown_rows: usize, preset: &LocalePreset) -> (Vec<String>, Vec<Vec<String>>) {
    let has_rt = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty());
    let mut headers = Vec::new();
    if has_rt {
        headers.push(String::from("Row Title"));
    }
    headers.push(t.time_title.clone());
    push_dataset_headers(&mut headers, SubcolumnMode::Single, &t.cohorts);
    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        let mut row = Vec::with_capacity(headers.len());
        if has_rt {
            row.push(t.row_titles.get(r).cloned().unwrap_or_default());
        }
        row.push(t.times.get(r).map_or_else(String::new, |c| format_cell_display(c, preset)));
        push_dataset_row_cells(&mut row, r, &t.cohorts, preset);
        rows.push(row);
    }
    (headers, rows)
}

fn preview_mv_table(t: &curvebook_doc::MultipleVariablesTable, shown_rows: usize, preset: &LocalePreset) -> (Vec<String>, Vec<Vec<String>>) {
    let headers: Vec<String> = t.variables.iter().map(|v| v.title.clone()).collect();
    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        let mut row = Vec::with_capacity(headers.len());
        for var in &t.variables {
            row.push(var.cells.get(r).map_or_else(String::new, |c| format_cell_display(c, preset)));
        }
        rows.push(row);
    }
    (headers, rows)
}

fn preview_nested_table(t: &curvebook_doc::NestedTable, shown_rows: usize, preset: &LocalePreset) -> (Vec<String>, Vec<Vec<String>>) {
    let has_rt = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty());
    let mut headers = Vec::new();
    if has_rt {
        headers.push(String::from("Row Title"));
    }
    for grp in &t.groups {
        for (s_idx, sub_title) in grp.subcolumn_titles.iter().enumerate() {
            let sub_lbl = if sub_title.trim().is_empty() { format!("Sub {}", s_idx + 1) } else { sub_title.clone() };
            headers.push(format!("{}: {sub_lbl}", grp.title));
        }
    }
    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        let mut row = Vec::with_capacity(headers.len());
        if has_rt {
            row.push(t.row_titles.get(r).cloned().unwrap_or_default());
        }
        for grp in &t.groups {
            for s in 0..grp.biological_unit_count() {
                let cell = grp.cells.get(r).and_then(|subs| subs.get(s));
                row.push(cell.map_or_else(String::new, |c| format_cell_display(c, preset)));
            }
        }
        rows.push(row);
    }
    (headers, rows)
}

fn subcolumn_suffix(mode: SubcolumnMode, explicit_titles: &[String], sub_idx: usize) -> String {
    if let Some(title) = explicit_titles.get(sub_idx).filter(|s| !s.trim().is_empty()) {
        return title.clone();
    }
    match mode {
        SubcolumnMode::Single => String::from("Y"),
        SubcolumnMode::RawReplicates(_) => format!("Y{}", sub_idx + 1),
        SubcolumnMode::MeanSd => ["Mean", "SD"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MeanSem => ["Mean", "SEM"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MeanSdN => ["Mean", "SD", "N"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MeanSemN => ["Mean", "SEM", "N"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MeanCvN => ["Mean", "%CV", "N"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MeanLowHigh => ["Mean", "+Err", "-Err"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::UpperLowerLimits => ["Mean", "Upper", "Lower"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MedianIqr => ["Median", "Q1", "Q3"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
    }
}

fn read_spreadsheet_bytes_with_policy(raw_path: &str, policy: &ExternalPathPolicy, max_bytes: usize) -> Result<Vec<u8>, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (raw_path, policy, max_bytes);
        Err(String::from("reading spreadsheet files by filesystem path is unavailable on wasm32"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if raw_path.contains('\0') {
            return Err(String::from("spreadsheet path contains an invalid NUL byte"));
        }
        let resolved = match policy {
            ExternalPathPolicy::Unconstrained => std::path::PathBuf::from(raw_path),
            ExternalPathPolicy::RejectExternal => {
                return Err(format!("external filesystem reads are disabled by path policy for `{raw_path}`"));
            }
            ExternalPathPolicy::Workdir(guard) => {
                guard.resolve(raw_path).map_err(|err| format!("spreadsheet `{raw_path}` blocked by workdir policy: {err}"))?
            }
        };
        curvebook_platform::fs::read_regular_file_bytes(&resolved, max_bytes).map_err(|err| format!("failed to read spreadsheet `{raw_path}`: {err}"))
    }
}

fn format_import_warning_line(w: &ImportWarning) -> String {
    if w.source.trim().is_empty() { w.message.clone() } else { format!("{}: {}", w.source, w.message) }
}

fn detect_xlsx_header_rows(bytes: &[u8], sheet_index: usize) -> usize {
    let opts = XlsxImportOptions {
        sheet_indices: Some(vec![sheet_index]),
        has_header: false,
        header_rows: 0,
        has_row_titles: false,
        table_kind: Some(TableKind::MultipleVariables),
        subcolumn_mode: SubcolumnMode::Single,
        include_hidden: true,
        ..XlsxImportOptions::default()
    };
    let Ok(report) = import_xlsx_bytes_with_options(bytes, &opts) else {
        return 1;
    };
    let Some(ds) = report.document.data_sheets.first() else {
        return 1;
    };
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return 1;
    };
    if mv.row_count() == 0 {
        return 1;
    }
    let first_row_has_text = mv.variables.iter().any(|v| v.cells.first().is_some_and(|c| matches!(c.value, CellValue::Text(_))));
    usize::from(first_row_has_text)
}

fn detect_delimited_header_rows(text: &str, opts: &CsvOptions) -> usize {
    let Ok(records) = parse_delimited_records(text, opts) else {
        return 1;
    };
    let Some(first) = records.iter().find(|r| r.iter().any(|c| !c.trim().is_empty())) else {
        return 1;
    };
    let has_text = first.iter().any(|tok| {
        let cell = curvebook_format::parse_cell_token(tok, opts);
        matches!(cell.value, CellValue::Text(_))
    });
    usize::from(has_text)
}

fn infer_delimited_table_kind(text: &str, opts: &CsvOptions, filter: &ImportFilterSpec, split_by_column: Option<usize>) -> TableKind {
    let Ok(records) = parse_delimited_records(text, opts) else {
        return TableKind::Column;
    };
    let (r_start, r_end) = match filter.row_window {
        Some((s, e)) if e >= s => (s.min(records.len()), Some(e)),
        _ => (0, None),
    };
    let sliced = match r_end {
        Some(e) => {
            let end = e.min(records.len().saturating_sub(1));
            if r_start >= records.len() || end < r_start { &[][..] } else { records.get(r_start..=end).unwrap_or(&[]) }
        }
        None => records.get(r_start..).unwrap_or(&[]),
    };
    let header_n = opts.header_rows.min(sliced.len());
    let data_rows = sliced.get(header_n..).unwrap_or(&[]);
    let total_cols = sliced.iter().map(Vec::len).max().unwrap_or(0);
    let dropped_disc = usize::from(split_by_column.is_some() || filter.row_match.as_ref().is_some_and(|rm| rm.drop_column));
    let row_title_cols = usize::from(opts.has_row_titles && total_cols > dropped_disc);
    let active_cols = total_cols.saturating_sub(dropped_disc).saturating_sub(row_title_cols);
    if active_cols <= 1 {
        return TableKind::Column;
    }
    let has_text_data = data_rows.iter().take(32).any(|row| {
        row.iter().enumerate().any(|(c_idx, tok)| {
            if split_by_column == Some(c_idx) {
                return false;
            }
            if filter.row_match.as_ref().is_some_and(|rm| rm.drop_column && rm.column == c_idx) {
                return false;
            }
            if opts.has_row_titles && c_idx == 0 {
                return false;
            }
            let cell = curvebook_format::parse_cell_token(tok, opts);
            matches!(cell, Cell { value: CellValue::Text(_), .. })
        })
    });
    if has_text_data { TableKind::MultipleVariables } else { TableKind::Xy }
}

fn transpose_string_matrix(rows: &[Vec<String>]) -> Vec<Vec<String>> {
    let max_cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if max_cols == 0 || rows.is_empty() {
        return Vec::new();
    }
    let mut out = vec![vec![String::new(); rows.len()]; max_cols];
    for (r_idx, row) in rows.iter().enumerate() {
        for (c_idx, val) in row.iter().enumerate() {
            if let Some(target_row) = out.get_mut(c_idx)
                && let Some(slot) = target_row.get_mut(r_idx)
            {
                *slot = val.clone();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_ui_1_2_7_import_preview_plate_window_and_raw_filter() {
        let mut csv = String::from("Label,C1,C2\n");
        for i in 0..110 {
            csv.push_str(&format!("Row{i},{i},{}\n", i * 2));
        }
        let mut st = SpreadsheetImportPreviewState {
            file_kind: SpreadsheetFileKind::Csv,
            raw_text_cache: csv,
            header_rows: 1,
            has_row_titles: false,
            ..SpreadsheetImportPreviewState::default()
        };
        let (vals, is_384) = st.extract_plate_values_for_editor().expect("plate extraction should succeed");
        assert!(is_384);
        assert_eq!(vals.len(), 384);
        assert_eq!(vals[0], Some(0.0));
        assert_eq!(vals[210], Some(105.0));
        assert_eq!(vals[211], Some(210.0));
        assert_eq!(vals[383], None);

        st.skip_rows = 2;
        st.row_filter.row_end = Some(5);
        let prep = st.prepare_delimited_for_import().expect("delimited prepare must succeed");
        assert_eq!(prep.raw_filter.row_window, Some((2, 5)));
        assert!(prep.skipped_notices.iter().any(|n| n.contains("3..=6")), "1-based row window notice expected, got {:?}", prep.skipped_notices);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn preview_and_unlinked_commit_slice_raw_window_before_blank_drop_and_gate_live_link() {
        use curvebook_doc::CellCoord;

        let dir = std::env::temp_dir().join(format!("cb_t1e3_blank_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let csv_path = dir.join("sample.csv");
        // Raw rows (0-based): 0..1 preamble, 2 header, 3 blank, 4..5 kept data, 6..7 outside row_end=5.
        let raw_csv = "Preamble1\nPreamble2\nA,B\n,\n10,20\n30,40\n50,60\n70,80\n";
        std::fs::write(&csv_path, raw_csv).expect("write csv");

        let mut st = SpreadsheetImportPreviewState {
            file_path: csv_path.to_string_lossy().into_owned(),
            file_name: String::from("sample.csv"),
            file_kind: SpreadsheetFileKind::Csv,
            raw_text_cache: raw_csv.to_owned(),
            skip_rows: 2,
            header_rows: 1,
            has_row_titles: false,
            target_kind: Some(TableKind::Column),
            ..SpreadsheetImportPreviewState::default()
        };
        st.row_filter.row_end = Some(5);
        st.reshape.skip_blank_rows = true;
        st.source_link.link_to_source_file = true;

        assert!(!st.supports_live_link(), "skip_blank_rows differs from ImportLinkSpec::skip_contiguous_blanks and must gate live-link");
        let prep = st.prepare_delimited_for_import().expect("prepare delimited");
        assert_eq!(prep.filter.row_window, None, "transformed text must not be windowed a second time");
        assert_eq!(prep.raw_filter.row_window, Some((2, 5)));
        assert!(prep.skipped_notices.iter().any(|n| n.contains("3..=6.")), "expected 1-based notice 3..=6, got {:?}", prep.skipped_notices);

        let preview = st.compute_preview();
        assert!(preview.error.is_none(), "preview error: {:?}", preview.error);
        let ptable = preview.table.expect("preview table");
        assert_eq!(ptable.headers, vec!["A", "B"]);
        assert_eq!(ptable.rows, vec![vec!["10", "20"], vec!["30", "40"]]);

        let mut app = UiApp::new();
        app.grid.import_preview = st;
        let outcome = commit_spreadsheet_import_preview(&mut app).expect("unlinked commit must succeed");
        match outcome {
            UiIntentOutcome::Engine { command_id, .. } => {
                assert_eq!(command_id, "table.importCsv");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        let ds = app.document().data_sheets.last().expect("imported sheet");
        assert!(ds.linked_regions.is_empty(), "live link must be gated off");
        assert_eq!(ds.archetype.row_count(), 2, "raw rows 6..=7 must be excluded by row_end=5 before blank drop");
        assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.value.finite_f64()), Some(10.0));
        assert_eq!(ds.cell(CellCoord::new(1, 1, 0)).and_then(|c| c.value.finite_f64()), Some(40.0));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn transpose_with_row_window_matches_across_preview_unlinked_and_live_link() {
        use curvebook_doc::CellCoord;

        let dir = std::env::temp_dir().join(format!("cb_t1e3_transpose_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let csv_path = dir.join("transposed.csv");
        // Raw rows: 0 preamble, 1..=3 three groups, 4 extra group outside row_end=3.
        let raw_csv = "Instrument Export\nGroupA,10,20\nGroupB,30,40\nGroupC,50,60\nGroupD,70,80\n";
        std::fs::write(&csv_path, raw_csv).expect("write csv");

        let mut st = SpreadsheetImportPreviewState {
            file_path: csv_path.to_string_lossy().into_owned(),
            file_name: String::from("transposed.csv"),
            file_kind: SpreadsheetFileKind::Csv,
            raw_text_cache: raw_csv.to_owned(),
            skip_rows: 1,
            header_rows: 1,
            has_row_titles: false,
            target_kind: Some(TableKind::Column),
            ..SpreadsheetImportPreviewState::default()
        };
        st.row_filter.row_end = Some(3);
        st.reshape.kind = SpreadsheetReshapeKind::Transpose;

        assert!(st.supports_live_link(), "pure Transpose + row_window should support live-link");
        let prep = st.prepare_delimited_for_import().expect("prepare transpose");
        assert_eq!(prep.filter.row_window, None);
        assert_eq!(prep.raw_filter.row_window, Some((1, 3)));
        assert!(prep.skipped_notices.iter().any(|n| n.contains("2..=4.")), "notices={:?}", prep.skipped_notices);

        let preview = st.compute_preview();
        let ptable = preview.table.expect("preview table");
        assert_eq!(ptable.headers, vec!["GroupA", "GroupB", "GroupC"]);
        assert_eq!(ptable.rows, vec![vec!["10", "30", "50"], vec!["20", "40", "60"]]);

        // Unlinked commit
        let mut unlinked_app = UiApp::new();
        unlinked_app.grid.import_preview = st.clone();
        commit_spreadsheet_import_preview(&mut unlinked_app).expect("unlinked transpose commit");
        let unlinked_ds = unlinked_app.document().data_sheets.last().expect("unlinked sheet");

        // Live-linked commit
        st.source_link.link_to_source_file = true;
        let mut linked_app = UiApp::new();
        linked_app.grid.import_preview = st;
        let linked_out = commit_spreadsheet_import_preview(&mut linked_app).expect("linked transpose commit");
        match linked_out {
            UiIntentOutcome::Engine { command_id, .. } => {
                assert_eq!(command_id, "table.pasteLink");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        let linked_ds = linked_app.document().data_sheets.last().expect("linked sheet");
        assert_eq!(linked_ds.linked_regions.len(), 1);

        let titles = |ds: &DataSheet| match &ds.archetype {
            TableArchetype::Column(t) => t.data_sets.iter().map(|c| c.title.clone()).collect::<Vec<_>>(),
            other => panic!("expected Column, got {other:?}"),
        };
        assert_eq!(titles(unlinked_ds), vec!["GroupA", "GroupB", "GroupC"]);
        assert_eq!(titles(linked_ds), vec!["GroupA", "GroupB", "GroupC"]);
        for r in 0..2 {
            for c in 0..3 {
                assert_eq!(
                    unlinked_ds.cell(CellCoord::new(r, c, 0)).and_then(|x| x.value.finite_f64()),
                    linked_ds.cell(CellCoord::new(r, c, 0)).and_then(|x| x.value.finite_f64()),
                    "cell parity mismatch at ({r}, {c})"
                );
            }
        }
        assert_eq!(unlinked_ds.archetype.row_count(), 2);
        for r in 2..linked_ds.archetype.row_count() {
            for c in 0..3 {
                assert!(
                    linked_ds.cell(CellCoord::new(r, c, 0)).is_none_or(|x| x.value.is_empty()),
                    "unexpected non-empty trailing cell at ({r}, {c}): excluded GroupD leaked into live link"
                );
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn transpose_with_col_window_row_match_or_decimate_gates_live_link_for_parity() {
        let mut base = SpreadsheetImportPreviewState {
            file_path: String::from("example.csv"),
            file_kind: SpreadsheetFileKind::Csv,
            raw_text_cache: String::from("Group,A,B\nG1,1,2\nG2,3,4\n"),
            header_rows: 1,
            ..SpreadsheetImportPreviewState::default()
        };
        base.reshape.kind = SpreadsheetReshapeKind::Transpose;
        assert!(base.supports_live_link());

        let mut with_col = base.clone();
        with_col.row_filter.col_start = Some(1);
        assert!(!with_col.supports_live_link());

        let mut with_match = base.clone();
        with_match.row_filter.mode = SpreadsheetRowFilterMode::MatchColumnValue;
        with_match.row_filter.column_index = 0;
        with_match.row_filter.match_equals = String::from("1");
        assert!(!with_match.supports_live_link());

        let mut with_decimate = base.clone();
        with_decimate.row_filter.decimate_every_k = Some(2);
        assert!(!with_decimate.supports_live_link());

        let mut std_match_and_decimate = base;
        std_match_and_decimate.reshape.kind = SpreadsheetReshapeKind::StandardGrid;
        std_match_and_decimate.row_filter.mode = SpreadsheetRowFilterMode::MatchColumnValue;
        std_match_and_decimate.row_filter.column_index = 0;
        std_match_and_decimate.row_filter.match_equals = String::from("1");
        std_match_and_decimate.row_filter.decimate_every_k = Some(2);
        assert!(!std_match_and_decimate.supports_live_link());
    }
}
