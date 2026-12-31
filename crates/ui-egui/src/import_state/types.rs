//! Shared data types, enums, and options for the unified import wizard and spreadsheet preview.

use std::path::Path;

use curvebook_doc::{ColumnEqualsFilter, ImportFilterSpec, TableKind};
use curvebook_format::CsvOptions;
use serde::{Deserialize, Serialize};
use serde_json::Value;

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

/// Selection mode for targeting tabular data inside an `.xlsx` workbook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum XlsxTargetMode {
    /// Whole worksheet(s) or an optional A1 cell rectangle.
    #[default]
    WorksheetRange,
    /// OOXML structured Excel Table (`xl/tables/table*.xml`).
    Table,
    /// Workbook single-area `<definedName>`.
    DefinedName,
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
    /// Index of the first data column in `headers` / `rows` (`1` when a leading `"Row Title"` column is shown, else `0`).
    pub column_data_start: usize,
    /// Detected or overridden [`curvebook_doc::VariableRole`] per preview column (`None` for the leading `"Row Title"` stub).
    pub column_roles: Vec<Option<curvebook_doc::VariableRole>>,
    /// Whether each column's role was automatically inferred (`true`) vs explicitly overridden by the user (`false`).
    pub column_role_inferred: Vec<bool>,
    /// Number of non-numeric active text cells detected in each numeric/`Continuous` column (across the previewed/materialized rows).
    pub column_non_numeric_counts: Vec<usize>,
    /// Per-cell malformed numeric flags aligned with `rows` (`true` for non-numeric text inside a numeric/`Continuous` column).
    pub malformed_cells: Vec<Vec<bool>>,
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
    pub cached_formula_cells: usize,
    pub uncached_formula_cells: usize,
    pub uncached_formula_examples: Vec<String>,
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
