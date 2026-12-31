//! Link source, filter, placement, and [`LinkedDataRegion`] data structures for live internal and
//! external (`CSV`/`TSV`/`.xlsx`) table links (`docs/implementation/data-tables-and-transforms.md` §6).

use std::collections::HashSet;

use crate::analysis::BaselineOperation;
use crate::archetypes::CellCoord;
use crate::ids::SheetId;

const fn default_one() -> usize {
    1
}

/// Inclusive rectangular sub-grid range `(start ..= end)` inside a data or result sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub struct SheetCellRange {
    /// Inclusive top-left `(row, col, subcol)` cell coordinate.
    pub start: CellCoord,
    /// Inclusive bottom-right `(row, col, subcol)` cell coordinate.
    pub end: CellCoord,
}

impl SheetCellRange {
    /// Construct an inclusive rectangular cell range from `start` through `end`.
    #[must_use]
    pub const fn new(start: CellCoord, end: CellCoord) -> Self {
        Self { start, end }
    }
}

/// Classification of an internal upstream sheet referenced by a live [`LinkedDataRegion`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum InternalLinkKind {
    /// Upstream `DataSheet` cell range (rendered with a blue provenance border).
    DataSheet,
    /// Upstream analyzable `ResultSheet` such as Transform, Normalize, or Transpose (green border).
    AnalyzableResultSheet,
    /// Terminal statistical or regression `ResultSheet` parameter cell (red border).
    TerminalResultSheet,
}

/// Provenance border colour rendered around a [`LinkedDataRegion`] in the spreadsheet grid
/// (`docs/implementation/data-tables-and-transforms.md` §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum LinkBorderColor {
    /// Live link to an internal `DataSheet` cell range.
    Blue,
    /// Live link to an analyzable `ResultSheet` (`Transform`, `Normalize`, `Transpose`).
    Green,
    /// Live link to a terminal statistical / regression `ResultSheet` cell.
    Red,
    /// Live link to an external file (`CSV` / `TSV` / `.xlsx`) on disk.
    Charcoal,
}

/// Selector locating a tabular region inside an external `.xlsx` workbook.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum XlsxLinkTarget {
    /// Whole worksheet or explicit A1 rectangle (e.g. `"B4:F24"`).
    WorksheetRange {
        /// Exact worksheet display name inside the workbook.
        sheet_name: String,
        /// Optional A1 rectangle within `sheet_name`; `None` imports the whole populated worksheet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cell_range: Option<String>,
    },
    /// OOXML structured Table (`xl/tables/table*.xml`, matched by `name` or `displayName`).
    ///
    /// Automatically tracks row/column growth in Excel and excludes optional totals rows by default.
    Table {
        /// Structured Excel table `name` or `displayName`.
        table_name: String,
        /// When `true`, include the table's trailing totals row (`totalsRowCount > 0`); defaults to `false`.
        #[serde(default)]
        include_totals_row: bool,
    },
    /// Workbook `<definedNames>` single-area worksheet reference (e.g. `dCt_Values`).
    DefinedName {
        /// Defined name identifier from `xl/workbook.xml`.
        name: String,
        /// Optional local worksheet scope name when the defined name is sheet-scoped.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope_sheet: Option<String>,
    },
}

impl XlsxLinkTarget {
    /// Concise user-facing label describing this target (e.g. `"Table: dCt_Summary"` or `"dCt!B4:F24"`).
    #[must_use]
    pub fn display_label(&self) -> String {
        match self {
            Self::WorksheetRange { sheet_name, cell_range: Some(range) } => format!("{sheet_name}!{range}"),
            Self::WorksheetRange { sheet_name, cell_range: None } => sheet_name.clone(),
            Self::Table { table_name, .. } => format!("Table: {table_name}"),
            Self::DefinedName { name, scope_sheet: Some(scope) } => format!("Name: {scope}!{name}"),
            Self::DefinedName { name, scope_sheet: None } => format!("Name: {name}"),
        }
    }
}

/// Stage 1 of [`ImportLinkSpec`]: data origin (`docs/implementation/data-tables-and-transforms.md` §6.1).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LinkSource {
    /// One-shot unlinked paste from system or internal clipboard text (no reactive provenance border).
    Clipboard,
    /// Reactive link to an internal [`crate::DataSheet`] or [`crate::ResultSheet`] cell range within the same project.
    InternalSheet {
        /// Upstream sheet identifier.
        sheet_id: SheetId,
        /// Whether `sheet_id` refers to a raw data sheet, an analyzable transform result, or a terminal statistical/fit result.
        kind: InternalLinkKind,
        /// Target [`crate::ResultTab::id`] when linking from a `TerminalResultSheet`; `None` for data sheets or primary tabs.
        tab_id: Option<String>,
        /// Inclusive source sub-grid rectangle extracted from `sheet_id`.
        range: SheetCellRange,
    },
    /// External CSV/TSV delimited text file path with explicit field and decimal delimiters.
    ExternalDelimitedFile {
        /// Filesystem path or display identifier of the delimited source file.
        path: String,
        /// Optional slash-normalized path relative to the `.curvebook` project directory for cross-machine folder portability.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relative_path: Option<String>,
        /// Column field separator character (for example `','`, `'\t'`, or `';'`).
        delimiter: char,
        /// Decimal radix character (`'.'` or `','`).
        decimal_separator: char,
    },
    /// External `.xlsx` workbook table, defined name, or worksheet/A1 cell range.
    ExternalXlsx {
        /// Canonical/explicit filesystem path to the `.xlsx` workbook.
        path: String,
        /// Optional slash-normalized path relative to the `.curvebook` project directory for cross-machine folder portability.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relative_path: Option<String>,
        /// Target table, defined name, or worksheet/cell range inside the workbook.
        target: XlsxLinkTarget,
        /// Leading rows skipped before `header_rows` (relative to the target range).
        #[serde(default)]
        skip_rows: usize,
        /// Number of header rows merged into column titles (`0` = no header row).
        #[serde(default = "default_one")]
        header_rows: usize,
        /// Treat the first extracted column as row titles.
        #[serde(default)]
        has_row_titles: bool,
        /// Expand OOXML `<mergeCell>` values across body rows before cropping.
        #[serde(default)]
        fill_merged_cells: bool,
    },
}

impl LinkSource {
    /// Provenance border badge colour (`None` for one-shot unlinked clipboard paste).
    #[must_use]
    pub const fn border_color(&self) -> Option<LinkBorderColor> {
        match self {
            Self::Clipboard => None,
            Self::InternalSheet { kind: InternalLinkKind::DataSheet, .. } => Some(LinkBorderColor::Blue),
            Self::InternalSheet { kind: InternalLinkKind::AnalyzableResultSheet, .. } => Some(LinkBorderColor::Green),
            Self::InternalSheet { kind: InternalLinkKind::TerminalResultSheet, .. } => Some(LinkBorderColor::Red),
            Self::ExternalDelimitedFile { .. } | Self::ExternalXlsx { .. } => Some(LinkBorderColor::Charcoal),
        }
    }

    /// Upstream internal `SheetId` when this link participates in the project DAG.
    #[must_use]
    pub const fn upstream_sheet_id(&self) -> Option<&SheetId> {
        match self {
            Self::InternalSheet { sheet_id, .. } => Some(sheet_id),
            Self::Clipboard | Self::ExternalDelimitedFile { .. } | Self::ExternalXlsx { .. } => None,
        }
    }

    /// Return `true` when this link reads from an external file on disk (`CSV`/`TSV`/`.xlsx`).
    #[must_use]
    pub const fn is_external(&self) -> bool {
        matches!(self, Self::ExternalDelimitedFile { .. } | Self::ExternalXlsx { .. })
    }

    /// Stored filesystem path for external links (`None` for clipboard and internal links).
    #[must_use]
    pub fn external_path(&self) -> Option<&str> {
        match self {
            Self::ExternalDelimitedFile { path, .. } | Self::ExternalXlsx { path, .. } => Some(path.as_str()),
            Self::Clipboard | Self::InternalSheet { .. } => None,
        }
    }

    /// Mutable access to the stored filesystem path for external links.
    pub fn external_path_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::ExternalDelimitedFile { path, .. } | Self::ExternalXlsx { path, .. } => Some(path),
            Self::Clipboard | Self::InternalSheet { .. } => None,
        }
    }

    /// Optional slash-normalized project-relative path for external links.
    #[must_use]
    pub fn external_relative_path(&self) -> Option<&str> {
        match self {
            Self::ExternalDelimitedFile { relative_path, .. } | Self::ExternalXlsx { relative_path, .. } => relative_path.as_deref(),
            Self::Clipboard | Self::InternalSheet { .. } => None,
        }
    }

    /// Mutable access to the optional project-relative path for external links.
    pub fn external_relative_path_mut(&mut self) -> Option<&mut Option<String>> {
        match self {
            Self::ExternalDelimitedFile { relative_path, .. } | Self::ExternalXlsx { relative_path, .. } => Some(relative_path),
            Self::Clipboard | Self::InternalSheet { .. } => None,
        }
    }
}

/// Exact trimmed text-equality row filter targeting one zero-based column in a raw source table (`R17.7`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ColumnEqualsFilter {
    /// Zero-based column index in the raw source grid whose cell text is compared.
    pub column: usize,
    /// Exact text matched after leading/trailing whitespace trimming.
    pub equals: String,
    /// When `true` (default), removes `column` from the filtered output grid.
    #[serde(default = "crate::default_true")]
    pub drop_column: bool,
}

impl ColumnEqualsFilter {
    /// Construct a [`ColumnEqualsFilter`] matching trimmed `equals` in `column` and dropping `column`.
    #[must_use]
    pub fn new(column: usize, equals: impl Into<String>) -> Self {
        Self { column, equals: equals.into(), drop_column: true }
    }
}

/// Stage 2 of [`ImportLinkSpec`]: slicing, periodic decimation, unstacking, `*` exclusion parsing,
/// baseline normalization, column-equality row matching, and row-exclusion predicates.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImportFilterSpec {
    /// Optional inclusive `(start_row, end_row)` zero-based row slice applied to the source grid; `None` keeps all rows.
    pub row_window: Option<(usize, usize)>,
    /// Optional inclusive `(start_col, end_col)` zero-based column slice applied to the source grid; `None` keeps all columns.
    pub col_window: Option<(usize, usize)>,
    /// Optional stride `k >= 1` retaining every `k`-th row after windowing; `None` retains every row.
    pub decimate_every_k: Option<usize>,
    /// Optional zero-based grouping column index used to unstack long-format rows into separate columns; `None` leaves columns as-is.
    pub unstack_group_column: Option<usize>,
    /// When `true` (default), leading or trailing `*` markers (`45.6*`) import as numeric cells with `excluded = true`.
    pub parse_asterisk_exclusions: bool,
    /// Optional baseline adjustment `(baseline_col, operation)` applied against `baseline_col` in the filtered grid; `None` leaves values unadjusted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<(usize, BaselineOperation)>,
    /// Optional row-level exclusion predicate formula (rows evaluating true have all cells marked `excluded = true`); `None` applies no predicate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude_row_predicate: Option<String>,
    /// Optional exact trimmed text-equality filter keeping only rows matching one value in a discriminator column (`R17.7`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_match: Option<ColumnEqualsFilter>,
    /// Optional custom missing-value sentinel tokens (e.g. `["ND", "BLQ"]`); empty falls back to [`crate::default_missing_sentinels`] (`R10.33`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_sentinels: Vec<String>,
    /// Optional custom excluded-value sentinel tokens (e.g. `["BAD", "QC_FAIL"]`); matching
    /// unquoted cells import with `excluded = true` while preserving their value/text (`R39.2`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_sentinels: Vec<String>,
    /// Optional case-insensitive substring pattern marking matching cells `excluded = true` (`R10.33`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter_pattern: Option<String>,
}

impl Default for ImportFilterSpec {
    fn default() -> Self {
        Self {
            row_window: None,
            col_window: None,
            decimate_every_k: None,
            unstack_group_column: None,
            parse_asterisk_exclusions: true,
            baseline: None,
            exclude_row_predicate: None,
            row_match: None,
            missing_sentinels: Vec::new(),
            excluded_sentinels: Vec::new(),
            filter_pattern: None,
        }
    }
}

/// Block/plate reshaping mode applied during Stage 3 of [`ImportLinkSpec`] (`R10.33`).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ImportReshapeMode {
    /// Keep the filtered grid dimensions unchanged.
    #[default]
    None,
    /// Reflow flattened cells row-major into `values_per_row` columns, optionally wrapping into
    /// side-by-side column blocks after `wrap_after_rows` rows (for example 96- or 384-well plates).
    ByRows {
        /// Number of values per row (`>= 1`, e.g. `12` for 96-well or `24` for 384-well).
        values_per_row: usize,
        /// Optional number of rows per block before wrapping into the next side-by-side column block.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wrap_after_rows: Option<usize>,
    },
    /// Stack columns vertically into a single column, or into columns of `values_per_col` rows.
    ByColumns {
        /// Optional number of values per column before starting the next column; `None` stacks all columns into one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        values_per_col: Option<usize>,
    },
}

impl ImportReshapeMode {
    /// Return `true` when no block/plate reshaping is configured.
    #[must_use]
    pub const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }
}

/// Placement mode at anchor cell `(row, col, subcol)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum PlacementMode {
    /// Overwrite cells starting at [`ImportPlacementSpec::anchor`], growing sheet dimensions if needed.
    #[default]
    Overwrite,
    /// Splice incoming rows before `anchor.row`, shifting existing rows downward.
    InsertRows,
    /// Append incoming rows immediately after the last non-empty row of the target sheet.
    AppendRows,
    /// Append incoming columns after the rightmost existing data-set column.
    AppendColumns,
}

/// Stage 3 of [`ImportLinkSpec`]: placement anchor, blank-skipping, header promotion, and reactive
/// transposition (`Grouped` <-> `Column`; `docs/implementation/data-tables-and-transforms.md` §6.3).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct ImportPlacementSpec {
    /// How incoming cells merge into existing rows and columns.
    pub mode: PlacementMode,
    /// Top-left destination `(row, col, subcol)` cell coordinate on the target [`crate::DataSheet`].
    pub anchor: CellCoord,
    /// When `true`, promotes the first imported row into target data-set column titles rather than data cells.
    pub propagate_title_header: bool,
    /// When `true`, drops completely blank rows from the filtered source grid prior to placement.
    pub skip_contiguous_blanks: bool,
    /// When `true`, transposes rows and columns via [`crate::transpose_cell_grid`] prior to placement.
    pub transpose: bool,
    /// Optional block/plate reshaping applied after blank-skipping and transposition (`R10.33`).
    #[serde(default, skip_serializing_if = "ImportReshapeMode::is_none")]
    pub reshape: ImportReshapeMode,
    /// When `true`, the region was created by importing a whole range as a new table, so a refresh
    /// follows that table's import layout: the leading column(s) feed the XY `X`, Survival time or
    /// Parts-of-whole slice column, and `:suffix` parts of subcolumn headers are not column titles.
    #[serde(default, skip_serializing_if = "is_false")]
    pub import_layout: bool,
}

/// Complete four-stage `Import & Paste Special` / `Paste Link` specification.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImportLinkSpec {
    /// Stage 1: clipboard, internal sheet range, external delimited file, or external `.xlsx` origin.
    pub source: LinkSource,
    /// Stage 2: row/column slicing, decimation, unstacking, and `*` exclusion parsing rules.
    pub filter: ImportFilterSpec,
    /// Stage 3: destination anchor, header promotion, blank-row handling, and transposition rules.
    pub placement: ImportPlacementSpec,
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// Live provenance-tracked cell region embedded inside a [`crate::DataSheet`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LinkedDataRegion {
    /// Unique identifier for this linked region within `DataSheet::linked_regions`.
    pub id: String,
    /// Persisted import/link pipeline specification used to refresh the region when upstream data changes.
    pub spec: ImportLinkSpec,
    /// Inclusive destination cell rectangle currently occupied on the owning [`crate::DataSheet`].
    pub target_range: SheetCellRange,
    /// Human-readable provenance caption displayed in the inspector/status bar.
    pub provenance_summary: String,
    /// Optional sparse/empty owned-cell footprint (`Some(vec![])` = empty footprint owning no cells;
    /// `Some(coords)` = exact owned coordinates for ragged/uneven links; `None` = dense `target_range`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned_cells: Option<Vec<CellCoord>>,
    /// Optional truncated SHA-256 hex digest of the last extracted external payload for auditability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_digest: Option<String>,
    /// When `true`, external link creation/refresh/relink upserts basename-only `Source File` /
    /// `Source Location` constants on the owning table's paired `InfoSheet`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub record_source_constants: bool,
}

impl LinkedDataRegion {
    /// Construct a new [`LinkedDataRegion`] with optional metadata fields initialized to their defaults.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        spec: ImportLinkSpec,
        target_range: SheetCellRange,
        provenance_summary: impl Into<String>,
        owned_cells: Option<Vec<CellCoord>>,
    ) -> Self {
        Self {
            id: id.into(),
            spec,
            target_range,
            provenance_summary: provenance_summary.into(),
            owned_cells,
            source_digest: None,
            record_source_constants: false,
        }
    }

    /// Grid border colour derived from the link source.
    #[must_use]
    pub const fn border_color(&self) -> Option<LinkBorderColor> {
        self.spec.source.border_color()
    }

    /// Whether this link currently resolves to an empty footprint (owning zero cells).
    #[must_use]
    pub fn is_empty_footprint(&self) -> bool {
        self.owned_cells.as_ref().is_some_and(Vec::is_empty)
    }

    /// Build an `O(1)` lookup set for sparse [`Self::owned_cells`] footprints (`None` for dense ranges).
    #[must_use]
    pub fn owned_cells_set(&self) -> Option<HashSet<CellCoord>> {
        self.owned_cells.as_ref().map(|coords| coords.iter().copied().collect())
    }

    /// Whether `coord` is owned by this linked region using a pre-indexed sparse `owned_set` when available.
    #[must_use]
    pub fn owns_coord_with_set(&self, coord: CellCoord, owned_set: Option<&HashSet<CellCoord>>) -> bool {
        if let Some(set) = owned_set {
            return set.contains(&coord);
        }
        self.owns_coord(coord)
    }

    /// Sort and deduplicate sparse [`Self::owned_cells`] coordinates so lookups use binary search (`CB-1185`).
    pub fn sort_owned_cells(&mut self) {
        if let Some(coords) = &mut self.owned_cells {
            if !coords.is_sorted() {
                coords.sort_unstable();
            }
            coords.dedup();
        }
    }

    /// Whether `coord` is owned by this linked region (respecting empty and sparse/ragged footprints).
    #[must_use]
    pub fn owns_coord(&self, coord: CellCoord) -> bool {
        if let Some(coords) = &self.owned_cells {
            return coords.binary_search(&coord).is_ok();
        }
        let min_r = self.target_range.start.row.min(self.target_range.end.row);
        let max_r = self.target_range.start.row.max(self.target_range.end.row);
        let a_cs = (self.target_range.start.col, self.target_range.start.subcol);
        let b_cs = (self.target_range.end.col, self.target_range.end.subcol);
        let (min_cs, max_cs) = if a_cs <= b_cs { (a_cs, b_cs) } else { (b_cs, a_cs) };
        let cs = (coord.col, coord.subcol);
        coord.row >= min_r && coord.row <= max_r && cs >= min_cs && cs <= max_cs
    }

    /// Whether this linked region owns at least one cell inside the inclusive rectangular box
    /// `(start.row..=end.row) x (start.col..=end.col) x (start.subcol..=end.subcol)`.
    #[must_use]
    pub fn overlaps_cell_box(&self, range: SheetCellRange) -> bool {
        let r0 = range.start.row.min(range.end.row);
        let r1 = range.start.row.max(range.end.row);
        let c0 = range.start.col.min(range.end.col);
        let c1 = range.start.col.max(range.end.col);
        let s0 = range.start.subcol.min(range.end.subcol);
        let s1 = range.start.subcol.max(range.end.subcol);
        if let Some(coords) = &self.owned_cells {
            let start = coords.partition_point(|c| c.row < r0);
            if let Some(tail) = coords.get(start..) {
                for &coord in tail {
                    if coord.row > r1 {
                        break;
                    }
                    if coord.col >= c0 && coord.col <= c1 && coord.subcol >= s0 && coord.subcol <= s1 {
                        return true;
                    }
                }
            }
            return false;
        }
        let min_r = self.target_range.start.row.min(self.target_range.end.row);
        let max_r = self.target_range.start.row.max(self.target_range.end.row);
        if r0 > max_r || min_r > r1 {
            return false;
        }
        let a_cs = (self.target_range.start.col, self.target_range.start.subcol);
        let b_cs = (self.target_range.end.col, self.target_range.end.subcol);
        let ((rc0, rs0), (rc1, rs1)) = if a_cs <= b_cs { (a_cs, b_cs) } else { (b_cs, a_cs) };
        let col_lo = c0.max(rc0);
        let col_hi = c1.min(rc1);
        if col_lo > col_hi {
            return false;
        }
        if col_lo.saturating_add(1) < col_hi {
            return true;
        }
        let col_overlaps = |c: usize| {
            let sub_lo = s0.max(if c == rc0 { rs0 } else { 0 });
            let sub_hi = s1.min(if c == rc1 { rs1 } else { usize::MAX });
            sub_lo <= sub_hi
        };
        col_overlaps(col_lo) || (col_hi != col_lo && col_overlaps(col_hi))
    }
}
