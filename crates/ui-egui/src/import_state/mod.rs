//! Unified import, Paste Special, Paste Link, and spreadsheet preview state model (`R16.33`).
//!
//! Consolidates the former `ImportPasteState`, `ImportPasteWizardState`, and
//! `SpreadsheetImportPreviewState` into one [`ImportState`] model with one unified commit pipeline
//! ([`commit_import`]) and shared file-loading, preview-extraction, and reshaping helpers.

mod command_params;
pub mod commit;
mod delimited;
mod preview_eval;
mod preview_infer;
pub mod reshape;
mod source_load;
mod text_sync;
mod types;

#[cfg(test)]
mod tests;

use curvebook_doc::{ImportFilterSpec, ImportPlacementSpec, SheetCellRange, SheetId, TableKind};
use curvebook_engine::ExternalPathPolicy;
use serde::{Deserialize, Serialize};

pub use commit::{ImportCommitMode, commit_import, commit_import_paste_dialog, commit_spreadsheet_import_preview};
pub use delimited::{
    MAX_PREVIEW_COLS, MAX_PREVIEW_PARSE_BYTES, MAX_PREVIEW_PARSE_FIELDS, MAX_PREVIEW_PARSE_ROWS, MAX_PREVIEW_ROWS, UnstackGridOptions,
    UnstackGroupOrder, UnstackedCellGrid, canonical_encoding_id, encoding_display_label, normalize_text_for_encoding,
    parse_delimited_records_bounded, resolve_unstack_value_col, slice_delimited_preview_prefix, unstack_cell_grid,
};
pub(crate) use preview_infer::detect_delimited_header_rows;
pub use preview_infer::{datasheet_to_preview_table, table_kind_param_name};
pub use reshape::{
    ImportReshapeMode, ImportReshapeState, PlateLayoutSourceMode, PlateMatchWellsKind, PlateSourceReducerKind, PlateStatusKind,
    PlateValuesSourceMode, open_plate_map_editor_from_import_preview,
};
pub use text_sync::on_text_field_changed;
pub(crate) use text_sync::sync_text_buffers_into_state;
pub use types::{
    ImportOriginKind, ImportWizardStage, PreparedDelimitedImport, SpreadsheetFileKind, SpreadsheetImportDestination, SpreadsheetImportRequest,
    SpreadsheetImportTrigger, SpreadsheetPreviewSnapshot, SpreadsheetPreviewTable, SpreadsheetReshapeKind, SpreadsheetReshapeOptions,
    SpreadsheetRowFilterMode, SpreadsheetRowFilterOptions, SpreadsheetSourceLinkOptions, XlsxSheetInfo, XlsxTargetMode,
};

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
    #[serde(skip)]
    pub open_seq: u64,

    // --- Source & File Payloads ---
    pub origin_kind: ImportOriginKind,
    pub file_kind: SpreadsheetFileKind,
    pub file_path: String,
    pub file_name: String,
    pub raw_text: String,
    #[serde(skip)]
    pub raw_bytes_cache: std::sync::Arc<[u8]>,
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
    /// Whether the user explicitly picked `delimiter`, so later text edits leave it alone.
    #[serde(skip)]
    pub delimiter_chosen: bool,
    #[serde(default = "default_decimal_separator")]
    pub decimal_separator: char,
    /// Whether the user explicitly picked `decimal_separator`, so later text edits leave it alone.
    #[serde(skip)]
    pub decimal_separator_chosen: bool,
    /// Optional thousands grouping separator override (`Auto` infers from tokens; never equals `decimal_separator`).
    #[serde(default)]
    pub thousands_separator: crate::dialogs_canvas::ImportThousandsSeparator,
    #[serde(default = "default_header_rows")]
    pub header_rows: usize,
    #[serde(default = "default_header_rows")]
    pub detected_header_rows: usize,
    /// Whether the user (or a saved preset) picked `header_rows`, so later detection leaves it alone.
    #[serde(skip)]
    pub header_rows_chosen: bool,
    pub has_row_titles: bool,

    // --- XLSX Workbook Options ---
    pub xlsx_sheets: Vec<XlsxSheetInfo>,
    pub xlsx_tables: Vec<curvebook_format::XlsxTableInfo>,
    pub xlsx_defined_names: Vec<curvebook_format::XlsxDefinedNameInfo>,
    pub xlsx_target_mode: XlsxTargetMode,
    pub selected_xlsx_table: Option<String>,
    pub selected_xlsx_defined_name: Option<String>,
    /// Worksheet that scopes [`Self::selected_xlsx_defined_name`]; `None` for a workbook-wide name.
    #[serde(default)]
    pub selected_xlsx_defined_name_scope: Option<String>,
    pub include_totals_row: bool,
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
    /// Explicit per-column variable role overrides (`Continuous`, `Categorical`, `Label`) keyed by
    /// zero-based data-column index (`EW-A02`, `R39.1`), passed identically to preview and commit.
    #[serde(default)]
    pub column_roles: std::collections::BTreeMap<usize, curvebook_doc::VariableRole>,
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
    pub record_source_constants: bool,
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
            open_seq: 0,
            origin_kind: ImportOriginKind::Clipboard,
            file_kind: SpreadsheetFileKind::Csv,
            file_path: String::new(),
            file_name: String::new(),
            raw_text: String::new(),
            raw_bytes_cache: std::sync::Arc::from([]),
            xlsx_loaded_from_path: false,
            path_policy: ExternalPathPolicy::Unconstrained,
            load_error: None,
            encoding: default_encoding(),
            source_sheet_id: None,
            source_tab_id: None,
            source_range: SheetCellRange::default(),
            delimiter: default_delimiter(),
            delimiter_chosen: false,
            decimal_separator: default_decimal_separator(),
            decimal_separator_chosen: false,
            thousands_separator: crate::dialogs_canvas::ImportThousandsSeparator::Auto,
            header_rows: default_header_rows(),
            detected_header_rows: default_header_rows(),
            header_rows_chosen: false,
            has_row_titles: false,
            xlsx_sheets: Vec::new(),
            xlsx_tables: Vec::new(),
            xlsx_defined_names: Vec::new(),
            xlsx_target_mode: XlsxTargetMode::WorksheetRange,
            selected_xlsx_table: None,
            selected_xlsx_defined_name: None,
            selected_xlsx_defined_name_scope: None,
            include_totals_row: false,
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
            column_roles: std::collections::BTreeMap::new(),
            target_existing_sheet: false,
            destination: SpreadsheetImportDestination::AddToCurrentProject,
            project_has_content: false,
            placement: ImportPlacementSpec { propagate_title_header: default_header_rows() > 0, ..ImportPlacementSpec::default() },
            is_live_link: false,
            link_id: default_link_id(),
            provenance_note: String::new(),
            record_in_info_sheet: true,
            record_source_constants: false,
            extract_preamble_info: false,
            more_options_expanded: false,
        }
    }
}

impl ImportState {
    /// Canonical header flag derived from [`Self::header_rows`] so header-row controls and
    /// `table.paste` / `table.importCsv` / live-link parameters never disagree (`CB-1924`).
    #[must_use]
    pub const fn has_header_row(&self) -> bool {
        self.header_rows > 0
    }

    /// Update [`Self::header_rows`] and keep [`ImportPlacementSpec::propagate_title_header`] in sync (`CB-1924`).
    pub fn set_header_rows(&mut self, rows: usize) {
        self.header_rows = rows;
        self.placement.propagate_title_header = rows > 0;
    }

    /// Set a header row count picked by the user, which later detection must not replace.
    pub fn choose_header_rows(&mut self, rows: usize) {
        self.set_header_rows(rows);
        self.header_rows_chosen = true;
    }
}
