//! Provenance-tracked `LinkedDataRegion` live links, four-stage `ImportLinkSpec` pipeline, and
//! [`DataSheet`] (with `frozen: bool` mutation guards) (`docs/implementation/data-tables-and-transforms.md` §1.4 & §6).

use std::collections::{BTreeSet, HashSet};

use curvebook_palette::Rgba8;

use crate::TableKind;
use crate::analysis::BaselineOperation;
use crate::archetypes::{CellCoord, TableArchetype, default_column_label};
use crate::cell::{Cell, CellValue, SubcolumnMode};
use crate::error::{DocError, MAX_SUBCOLUMNS, validate_cell_grid, validate_subcolumns, validate_title};
use crate::ids::{FloatingNote, SheetId};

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
    /// Live link to an external delimited (`CSV` / `TSV`) file on disk.
    Charcoal,
}

/// Stage 1 of [`ImportLinkSpec`]: data origin (`docs/implementation/data-tables-and-transforms.md` §6.1).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LinkSource {
    /// One-shot unlinked paste from system or internal clipboard text (no reactive provenance border).
    Clipboard,
    /// Reactive link to an internal [`DataSheet`] or [`crate::ResultSheet`] cell range within the same project.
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
        /// Column field separator character (for example `','`, `'\t'`, or `';'`).
        delimiter: char,
        /// Decimal radix character (`'.'` or `','`).
        decimal_separator: char,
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
            Self::ExternalDelimitedFile { .. } => Some(LinkBorderColor::Charcoal),
        }
    }

    /// Upstream internal `SheetId` when this link participates in the project DAG.
    #[must_use]
    pub const fn upstream_sheet_id(&self) -> Option<&SheetId> {
        match self {
            Self::InternalSheet { sheet_id, .. } => Some(sheet_id),
            Self::Clipboard | Self::ExternalDelimitedFile { .. } => None,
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
    /// Top-left destination `(row, col, subcol)` cell coordinate on the target [`DataSheet`].
    pub anchor: CellCoord,
    /// When `true`, promotes the first imported row into target data-set column titles rather than data cells.
    pub propagate_title_header: bool,
    /// When `true`, drops completely blank rows from the filtered source grid prior to placement.
    pub skip_contiguous_blanks: bool,
    /// When `true`, transposes rows and columns via [`transpose_cell_grid`] prior to placement.
    pub transpose: bool,
    /// Optional block/plate reshaping applied after blank-skipping and transposition (`R10.33`).
    #[serde(default, skip_serializing_if = "ImportReshapeMode::is_none")]
    pub reshape: ImportReshapeMode,
}

/// Complete four-stage `Import & Paste Special` / `Paste Link` specification.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImportLinkSpec {
    /// Stage 1: clipboard, internal sheet range, or external delimited file origin.
    pub source: LinkSource,
    /// Stage 2: row/column slicing, decimation, unstacking, and `*` exclusion parsing rules.
    pub filter: ImportFilterSpec,
    /// Stage 3: destination anchor, header promotion, blank-row handling, and transposition rules.
    pub placement: ImportPlacementSpec,
}

/// Live provenance-tracked cell region embedded inside a [`DataSheet`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LinkedDataRegion {
    /// Unique identifier for this linked region within `DataSheet::linked_regions`.
    pub id: String,
    /// Persisted import/link pipeline specification used to refresh the region when upstream data changes.
    pub spec: ImportLinkSpec,
    /// Inclusive destination cell rectangle currently occupied on the owning [`DataSheet`].
    pub target_range: SheetCellRange,
    /// Human-readable provenance caption displayed in the inspector/status bar.
    pub provenance_summary: String,
    /// Optional sparse/empty owned-cell footprint (`Some(vec![])` = empty footprint owning no cells;
    /// `Some(coords)` = exact owned coordinates for ragged/uneven links; `None` = dense `target_range`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned_cells: Option<Vec<CellCoord>>,
}

impl LinkedDataRegion {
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

/// Auditable justification attached to an excluded cell (`QOL-3`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CellExclusionNote {
    /// Zero-based `(row, col, subcol)` coordinate of the excluded cell.
    pub coord: CellCoord,
    /// Short structured reason category (for example `"pipetting_error"`, `"instrument_fault"`, or `"rout_outlier"`).
    pub reason_tag: String,
    /// Free-form audit explanation entered by the analyst.
    pub note: String,
    /// Caller-supplied UTC timestamp recording when the exclusion note was attached.
    pub timestamp_utc: String,
}

/// Provenance mapping one cell coordinate on a [`DataSheet`] back to its source microplate well (`R17.7`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlateCellOrigin {
    /// Zero-based `(row, col, subcol)` coordinate on the owning [`DataSheet`].
    pub coord: CellCoord,
    /// Canonical microplate well identifier (for example `"A01"` or `"G12"`).
    pub well: String,
}

/// Project data-table sheet pairing metadata, freeze state, live linked regions, and floating notes
/// with one of the eight [`TableArchetype`] schemas (`docs/implementation/data-tables-and-transforms.md` §1).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DataSheet {
    /// Project-unique sheet identifier.
    pub id: SheetId,
    /// Display title shown in the `Data` navigator folder.
    pub title: String,
    /// Typed scientific table payload (`Xy`, `Column`, `Grouped`, `Contingency`, `Survival`, `PartsOfWhole`, `MultipleVariables`, or `Nested`).
    pub archetype: TableArchetype,
    /// When `true`, cell edits, pastes, structural edits, and formula changes return
    /// [`DocError::SheetFrozen`] while read-only inspection, analyses, and graphs remain active.
    pub frozen: bool,
    /// Optional paired [`crate::InfoSheet`] identifier supplying structured experimental constants for this table; `None` when unpaired.
    pub info_sheet_id: Option<SheetId>,
    /// Active live-linked sub-grid regions (`Paste Link` / external file links) refreshing into this sheet.
    pub linked_regions: Vec<LinkedDataRegion>,
    /// Sticky-note callouts attached to this data sheet.
    pub floating_notes: Vec<FloatingNote>,
    /// Optional navigator color swatch; `None` uses no color badge.
    pub color_tag: Option<Rgba8>,
    /// Sorted audit log of exclusion justifications for cells currently marked `excluded == true`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclusion_notes: Vec<CellExclusionNote>,
    /// Sorted well-origin provenance records mapping cells created by microplate import back to physical well IDs (`R17.7`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plate_well_origins: Vec<PlateCellOrigin>,
    /// Optional external import/merge origin metadata; `None` for natively authored sheets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::ids::SheetOrigin>,
}

#[derive(serde::Deserialize)]
pub(crate) struct RawDataSheet {
    id: SheetId,
    title: String,
    archetype: TableArchetype,
    frozen: bool,
    info_sheet_id: Option<SheetId>,
    linked_regions: Vec<LinkedDataRegion>,
    floating_notes: Vec<FloatingNote>,
    color_tag: Option<Rgba8>,
    #[serde(default)]
    exclusion_notes: Vec<CellExclusionNote>,
    #[serde(default)]
    plate_well_origins: Vec<PlateCellOrigin>,
    #[serde(default)]
    origin: Option<crate::ids::SheetOrigin>,
}

impl DataSheet {
    pub(crate) fn from_raw(mut raw: RawDataSheet) -> Self {
        for region in &mut raw.linked_regions {
            region.sort_owned_cells();
        }
        if !raw.exclusion_notes.is_sorted_by_key(|n| n.coord) {
            raw.exclusion_notes.sort_by_key(|n| n.coord);
        }
        if !raw.plate_well_origins.is_sorted_by_key(|e| e.coord) {
            raw.plate_well_origins.sort_by_key(|e| e.coord);
        }
        Self {
            id: raw.id,
            title: raw.title,
            archetype: raw.archetype,
            frozen: raw.frozen,
            info_sheet_id: raw.info_sheet_id,
            linked_regions: raw.linked_regions,
            floating_notes: raw.floating_notes,
            color_tag: raw.color_tag,
            exclusion_notes: raw.exclusion_notes,
            plate_well_origins: raw.plate_well_origins,
            origin: raw.origin,
        }
    }

    /// Deserialize a [`DataSheet`] using `mode` to either strictly reject or normalize recoverable anomalies.
    pub fn deserialize_with_mode<'de, D>(deserializer: D, mode: crate::error::ValidationMode, warnings: &mut Vec<String>) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = <RawDataSheet as serde::Deserialize>::deserialize(deserializer)?;
        let mut sheet = Self::from_raw(raw);
        sheet.validate_with_mode(mode, warnings).map_err(serde::de::Error::custom)?;
        sheet.validate_finite_metadata_with_mode(mode, warnings).map_err(serde::de::Error::custom)?;
        Ok(sheet)
    }
}

impl<'de> serde::Deserialize<'de> for DataSheet {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Self::deserialize_with_mode(deserializer, crate::error::ValidationMode::Strict, &mut Vec::new())
    }
}

impl DataSheet {
    /// Construct a validated, unfrozen `DataSheet`.
    pub fn new(id: impl Into<SheetId>, title: impl Into<String>, archetype: TableArchetype) -> Result<Self, DocError> {
        let id = id.into();
        let title = title.into();
        let sheet = Self {
            id,
            title,
            archetype,
            frozen: false,
            info_sheet_id: None,
            linked_regions: Vec::new(),
            floating_notes: Vec::new(),
            color_tag: None,
            exclusion_notes: Vec::new(),
            plate_well_origins: Vec::new(),
            origin: None,
        };
        sheet.validate()?;
        Ok(sheet)
    }

    /// Validate identifier bounds, title bounds, table archetype invariants, plate well origins, origin metadata, and floating notes.
    pub fn validate(&self) -> Result<(), DocError> {
        self.id.validate_non_empty_bounded()?;
        validate_title(&self.title)?;
        if let Some(info_id) = &self.info_sheet_id {
            info_id.validate_non_empty_bounded()?;
        }
        for region in &self.linked_regions {
            if let Some(src_id) = region.spec.source.upstream_sheet_id() {
                src_id.validate_non_empty_bounded()?;
            }
            if let Some(coords) = &region.owned_cells {
                debug_assert!(coords.is_sorted(), "LinkedDataRegion::owned_cells must stay sorted by CellCoord");
            }
        }
        debug_assert!(
            self.exclusion_notes.is_sorted_by_key(|n| n.coord),
            "DataSheet::exclusion_notes must stay sorted by CellCoord"
        );
        debug_assert!(
            self.plate_well_origins.is_sorted_by_key(|e| e.coord),
            "DataSheet::plate_well_origins must stay sorted by CellCoord"
        );
        self.archetype.validate()?;
        if !self.plate_well_origins.is_empty() {
            let mut seen = BTreeSet::new();
            for origin in &self.plate_well_origins {
                if origin.well.trim().is_empty() {
                    return Err(DocError::EmptyIdentifier);
                }
                validate_title(&origin.well)?;
                if self.archetype.data_cell(origin.coord).is_none() {
                    return Err(DocError::CellOutOfBounds { row: origin.coord.row, col: origin.coord.col, subcol: origin.coord.subcol });
                }
                if !seen.insert(origin.coord) {
                    return Err(DocError::InvalidIdentifier { reason: "duplicate plate well origin coordinate" });
                }
            }
        }
        crate::ids::validate_floating_notes_metadata(&self.floating_notes)?;
        let mut seen_notes = BTreeSet::new();
        for note in &self.exclusion_notes {
            if self.archetype.data_cell(note.coord).is_none() {
                return Err(DocError::CellOutOfBounds { row: note.coord.row, col: note.coord.col, subcol: note.coord.subcol });
            }
            if !seen_notes.insert(note.coord) {
                return Err(DocError::InvalidIdentifier { reason: "duplicate exclusion note coordinate" });
            }
            validate_title(&note.reason_tag)?;
            validate_title(&note.timestamp_utc)?;
            if note.note.len() > crate::ids::MAX_FLOATING_NOTE_BODY_BYTES {
                return Err(DocError::TitleTooLong { byte_len: note.note.len(), max: crate::ids::MAX_FLOATING_NOTE_BODY_BYTES });
            }
        }
        if let Some(origin) = &self.origin {
            origin.validate()?;
        }
        Ok(())
    }

    /// Validate finite table metadata floats (`GeneratedSequence` `start`/`step`, `GroupedTable::row_numeric_spacing`,
    /// and floating-note bounds).
    pub fn validate_finite_metadata(&self) -> Result<(), DocError> {
        match &self.archetype {
            TableArchetype::Xy(xy) => xy.x_mode.validate()?,
            TableArchetype::Grouped(g) => g.validate_finite()?,
            _ => {}
        }
        crate::ids::validate_floating_notes(&self.floating_notes)?;
        Ok(())
    }

    /// Strict validation additionally rejecting non-finite metadata floats (`GeneratedSequence`
    /// `start`/`step`, `GroupedTable::row_numeric_spacing`) and enforcing hook-safe IDs (`<= 256` bytes).
    pub fn validate_strict(&self) -> Result<(), DocError> {
        self.id.validate()?;
        self.validate()?;
        self.validate_finite_metadata()
    }

    /// Normalize recoverable metadata when `mode == ValidationMode::Normalize`, then run [`Self::validate`].
    pub fn validate_with_mode(&mut self, mode: crate::error::ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        if mode == crate::error::ValidationMode::Normalize {
            crate::error::validate_title_with_mode(&mut self.title, "data sheet title", mode, warnings)?;
            for origin in &mut self.plate_well_origins {
                crate::error::validate_title_with_mode(&mut origin.well, "plate well label", mode, warnings)?;
            }
            crate::ids::validate_floating_notes_with_mode(&mut self.floating_notes, false, mode, warnings)?;
            if let Some(sheet_origin) = &mut self.origin {
                sheet_origin.validate_with_mode(mode, warnings)?;
            }
        }
        self.validate()
    }

    /// Normalize floating-note geometry when `mode == ValidationMode::Normalize`, then run [`Self::validate_finite_metadata`].
    pub fn validate_finite_metadata_with_mode(&mut self, mode: crate::error::ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        if mode == crate::error::ValidationMode::Normalize {
            crate::ids::validate_floating_notes_with_mode(&mut self.floating_notes, true, mode, warnings)?;
        }
        self.validate_finite_metadata()
    }

    /// Validate or normalize data-sheet hook-safe IDs, structural bounds, and finite metadata according to `mode`.
    pub fn validate_strict_with_mode(&mut self, mode: crate::error::ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        self.id.validate()?;
        self.validate_with_mode(mode, warnings)?;
        self.validate_finite_metadata_with_mode(mode, warnings)
    }

    /// Return the [`TableKind`] discriminator of `self.archetype`.
    #[must_use]
    pub const fn kind(&self) -> TableKind {
        self.archetype.kind()
    }

    /// Guard helper returning `Err(DocError::SheetFrozen)` when `self.frozen` is `true`.
    pub fn ensure_mutable(&self) -> Result<(), DocError> {
        if self.frozen {
            return Err(DocError::SheetFrozen { sheet_id: self.id.clone() });
        }
        Ok(())
    }

    /// Rename this data sheet (permitted only when unfrozen and within [`crate::MAX_TITLE_BYTES`]).
    pub fn set_title(&mut self, title: impl Into<String>) -> Result<(), DocError> {
        self.ensure_mutable()?;
        let title = title.into();
        validate_title(&title)?;
        self.title = title;
        Ok(())
    }

    /// Read a data cell at `coord`.
    #[must_use]
    pub fn cell(&self, coord: CellCoord) -> Option<&Cell> {
        self.archetype.data_cell(coord)
    }

    /// Mutate a data cell at `coord` (enforces freeze state and bounds; refreshes inferred role on
    /// `MultipleVariables` columns; clears any stale [`PlateCellOrigin`] when the cell value changes).
    pub fn set_cell(&mut self, coord: CellCoord, cell: Cell) -> Result<(), DocError> {
        self.ensure_mutable()?;
        let Some(slot) = self.archetype.data_cell_mut(coord) else {
            return Err(DocError::CellOutOfBounds { row: coord.row, col: coord.col, subcol: coord.subcol });
        };
        let value_changed = slot.value != cell.value;
        *slot = cell;
        if !slot.excluded {
            self.exclusion_notes.retain(|entry| entry.coord != coord);
        }
        if value_changed && !self.plate_well_origins.is_empty() {
            self.plate_well_origins.retain(|entry| entry.coord != coord);
        }
        if let TableArchetype::MultipleVariables(mv) = &mut self.archetype
            && let Some(var) = mv.variables.get_mut(coord.col)
        {
            var.refresh_inferred_role();
        }
        Ok(())
    }

    /// Mutate multiple data cells in one batch (enforces freeze state and bounds; refreshes inferred
    /// roles on touched `MultipleVariables` columns and prunes cleared `exclusion_notes` /
    /// `plate_well_origins` once for the batch instead of per cell).
    pub fn set_cells_batch(&mut self, edits: impl IntoIterator<Item = (CellCoord, Cell)>) -> Result<usize, DocError> {
        self.ensure_mutable()?;
        let edits: Vec<(CellCoord, Cell)> = edits.into_iter().collect();
        for (coord, _) in &edits {
            if self.archetype.data_cell(*coord).is_none() {
                return Err(DocError::CellOutOfBounds { row: coord.row, col: coord.col, subcol: coord.subcol });
            }
        }
        let has_exclusion_notes = !self.exclusion_notes.is_empty();
        let has_plate_origins = !self.plate_well_origins.is_empty();
        let mut cleared_exclusion_coords: HashSet<CellCoord> = HashSet::new();
        let mut changed_origin_coords: HashSet<CellCoord> = HashSet::new();
        let mut touched_mv_cols = match &self.archetype {
            TableArchetype::MultipleVariables(mv) => vec![false; mv.variables.len()],
            _ => Vec::new(),
        };
        let mut count = 0usize;
        for (coord, cell) in edits {
            let Some(slot) = self.archetype.data_cell_mut(coord) else {
                return Err(DocError::CellOutOfBounds { row: coord.row, col: coord.col, subcol: coord.subcol });
            };
            let value_changed = slot.value != cell.value;
            *slot = cell;
            if has_exclusion_notes && !slot.excluded {
                cleared_exclusion_coords.insert(coord);
            }
            if has_plate_origins && value_changed {
                changed_origin_coords.insert(coord);
            }
            if let Some(flag) = touched_mv_cols.get_mut(coord.col) {
                *flag = true;
            }
            count = count.saturating_add(1);
        }
        if !cleared_exclusion_coords.is_empty() {
            self.exclusion_notes.retain(|entry| !cleared_exclusion_coords.contains(&entry.coord));
        }
        if !changed_origin_coords.is_empty() {
            self.plate_well_origins.retain(|entry| !changed_origin_coords.contains(&entry.coord));
        }
        if let TableArchetype::MultipleVariables(mv) = &mut self.archetype {
            for (col_idx, touched) in touched_mv_cols.into_iter().enumerate() {
                if touched && let Some(var) = mv.variables.get_mut(col_idx) {
                    var.refresh_inferred_role();
                }
            }
        }
        Ok(count)
    }

    /// Non-destructively set or clear the exclusion mask at `coord` (`table.excludeCells`).
    /// Clearing an exclusion also clears any attached [`CellExclusionNote`].
    pub fn set_excluded(&mut self, coord: CellCoord, excluded: bool) -> Result<(), DocError> {
        self.ensure_mutable()?;
        let Some(slot) = self.archetype.data_cell_mut(coord) else {
            return Err(DocError::CellOutOfBounds { row: coord.row, col: coord.col, subcol: coord.subcol });
        };
        slot.excluded = excluded;
        if !excluded {
            self.exclusion_notes.retain(|entry| entry.coord != coord);
        }
        Ok(())
    }

    /// Non-destructively set or clear the exclusion mask for multiple cells in one batch
    /// (`table.excludeCells`). Enforces freeze state and bounds upfront, and prunes cleared
    /// [`CellExclusionNote`] entries once for the batch instead of scanning per cell.
    pub fn set_excluded_batch(&mut self, coords: impl IntoIterator<Item = CellCoord>, excluded: bool) -> Result<usize, DocError> {
        self.ensure_mutable()?;
        let coords: Vec<CellCoord> = coords.into_iter().collect();
        for &coord in &coords {
            if self.archetype.data_cell(coord).is_none() {
                return Err(DocError::CellOutOfBounds { row: coord.row, col: coord.col, subcol: coord.subcol });
            }
        }
        let prune_notes = !excluded && !self.exclusion_notes.is_empty();
        let mut cleared_exclusion_coords: HashSet<CellCoord> = if prune_notes { HashSet::with_capacity(coords.len()) } else { HashSet::new() };
        let mut count = 0usize;
        for coord in coords {
            let Some(slot) = self.archetype.data_cell_mut(coord) else {
                return Err(DocError::CellOutOfBounds { row: coord.row, col: coord.col, subcol: coord.subcol });
            };
            slot.excluded = excluded;
            if prune_notes {
                cleared_exclusion_coords.insert(coord);
            }
            count = count.saturating_add(1);
        }
        if !cleared_exclusion_coords.is_empty() {
            self.exclusion_notes.retain(|entry| !cleared_exclusion_coords.contains(&entry.coord));
        }
        Ok(count)
    }

    /// Non-destructively mark `coord` excluded together with an auditable [`CellExclusionNote`] (`QOL-3`).
    pub fn set_excluded_with_reason(
        &mut self,
        coord: CellCoord,
        reason_tag: impl Into<String>,
        note: impl Into<String>,
        timestamp_utc: impl Into<String>,
    ) -> Result<(), DocError> {
        let reason_tag = reason_tag.into();
        let note = note.into();
        let timestamp_utc = timestamp_utc.into();
        validate_title(&reason_tag)?;
        validate_title(&note)?;
        validate_title(&timestamp_utc)?;
        self.set_excluded(coord, true)?;
        let entry = CellExclusionNote { coord, reason_tag, note, timestamp_utc };
        if !self.exclusion_notes.is_sorted_by_key(|n| n.coord) {
            self.exclusion_notes.sort_by_key(|n| n.coord);
        }
        match self.exclusion_notes.binary_search_by_key(&coord, |n| n.coord) {
            Ok(idx) => {
                if let Some(existing) = self.exclusion_notes.get_mut(idx) {
                    *existing = entry;
                }
            }
            Err(idx) => self.exclusion_notes.insert(idx, entry),
        }
        Ok(())
    }

    /// Look up the exclusion reason note attached to `coord`, if any (`QOL-3`, `CB-1190`).
    #[must_use]
    pub fn exclusion_note(&self, coord: CellCoord) -> Option<&CellExclusionNote> {
        if self.exclusion_notes.len() <= 16 {
            return self.exclusion_notes.iter().find(|n| n.coord == coord);
        }
        self.exclusion_notes.binary_search_by_key(&coord, |n| n.coord).ok().and_then(|idx| self.exclusion_notes.get(idx))
    }

    /// Remove any `exclusion_notes` entry whose target cell is missing or no longer excluded.
    pub fn prune_stale_exclusion_notes(&mut self) {
        self.exclusion_notes.retain(|entry| self.archetype.data_cell(entry.coord).is_some_and(|c| c.excluded));
    }

    /// Look up the source microplate well ID mapped to `coord`, if any (`R17.7`, `CB-1190`).
    #[must_use]
    pub fn plate_well_origin(&self, coord: CellCoord) -> Option<&str> {
        if self.plate_well_origins.len() <= 16 {
            return self.plate_well_origins.iter().find(|entry| entry.coord == coord).map(|entry| entry.well.as_str());
        }
        self.plate_well_origins
            .binary_search_by_key(&coord, |entry| entry.coord)
            .ok()
            .and_then(|idx| self.plate_well_origins.get(idx))
            .map(|entry| entry.well.as_str())
    }

    /// Remove any `plate_well_origins` entry whose target cell is out of bounds or empty, preserving
    /// origins attached to excluded numeric/text cells (`R17.7`).
    pub fn prune_stale_plate_well_origins(&mut self) {
        if self.plate_well_origins.is_empty() {
            return;
        }
        self.plate_well_origins.retain(|entry| self.archetype.data_cell(entry.coord).is_some_and(|c| !matches!(c.value, CellValue::Empty)));
        self.plate_well_origins.sort_by_key(|entry| entry.coord);
        self.plate_well_origins.dedup_by_key(|entry| entry.coord);
    }

    /// Read an independent `X` (`Xy`) or elapsed-time (`Survival`, `subcol == 0`) cell.
    #[must_use]
    pub fn x_or_time_cell(&self, row: usize, subcol: usize) -> Option<&Cell> {
        self.archetype.x_or_time_cell(row, subcol)
    }

    /// Mutate an independent `X` (`Xy`) or elapsed-time (`Survival`, `subcol == 0`) cell
    /// (enforces freeze state, non-generated X mode, and bounds).
    pub fn set_x_or_time_cell(&mut self, row: usize, subcol: usize, cell: Cell) -> Result<(), DocError> {
        self.ensure_mutable()?;
        if let TableArchetype::Xy(xy) = &self.archetype
            && matches!(xy.x_mode, crate::archetypes::XColumnMode::GeneratedSequence { .. })
        {
            return Err(DocError::InvalidCellValue {
                archetype: TableKind::Xy,
                row,
                col: 0,
                reason: "generated X sequence cannot be edited directly; switch X mode to explicit values first",
            });
        }
        let Some(slot) = self.archetype.x_or_time_cell_mut(row, subcol) else {
            return Err(DocError::CellOutOfBounds { row, col: 0, subcol });
        };
        *slot = cell;
        Ok(())
    }

    /// Non-destructively set or clear the exclusion mask on an independent `X` (`Xy`) or
    /// elapsed-time (`Survival`, `subcol == 0`) cell.
    ///
    /// Lazily materializes row width `1` on [`crate::archetypes::XColumnMode::GeneratedSequence`] tables so generated `X`
    /// points can still carry exclusion masks.
    pub fn set_x_or_time_excluded(&mut self, row: usize, subcol: usize, excluded: bool) -> Result<(), DocError> {
        self.ensure_mutable()?;
        if let Some(slot) = self.archetype.x_or_time_cell_mut(row, subcol) {
            slot.excluded = excluded;
            return Ok(());
        }
        if let TableArchetype::Xy(xy) = &mut self.archetype
            && matches!(xy.x_mode, crate::archetypes::XColumnMode::GeneratedSequence { .. })
            && subcol == 0
            && row < xy.row_count()
        {
            let rows = xy.row_count();
            if xy.x_cells.len() != rows {
                xy.x_cells.resize_with(rows, Vec::new);
            }
            if xy.x_cells.iter().any(Vec::is_empty) {
                let mut materialized = Vec::with_capacity(rows);
                for r in 0..rows {
                    if let Some(existing) = xy.x_cells.get(r).and_then(|v| v.first()).cloned() {
                        materialized.push(vec![existing]);
                    } else {
                        materialized.push(vec![xy.materialized_x_cell_at(r)]);
                    }
                }
                xy.x_cells = materialized.into();
            }
            if let Some(slot) = xy.x_cells.get_mut(row).and_then(|v| v.get_mut(0)) {
                slot.excluded = excluded;
                return Ok(());
            }
        }
        Err(DocError::CellOutOfBounds { row, col: 0, subcol })
    }

    /// Attach a live [`LinkedDataRegion`] to this sheet (enforces freeze state).
    pub fn add_linked_region(&mut self, region: LinkedDataRegion) -> Result<(), DocError> {
        self.ensure_mutable()?;
        self.linked_regions.push(region);
        Ok(())
    }

    /// Total number of cells currently marked `excluded == true` across all buffers of this data sheet.
    #[must_use]
    pub fn excluded_cell_count(&self) -> usize {
        self.archetype.excluded_cell_count()
    }

    /// Shift rows in `[start_row .. existing_rows)` down by `insert_rows` across both the table
    /// archetype and sheet-level row-indexed metadata (`exclusion_notes` and `linked_regions`).
    ///
    /// Mirrors [`TableArchetype::shift_rows_down`] early-exit invariants and is a no-op when
    /// `self.frozen` is `true`, `insert_rows == 0`, `start_row >= existing_rows`, or
    /// `existing_rows + insert_rows` overflows `usize`.
    pub fn shift_rows_down(&mut self, start_row: usize, insert_rows: usize, existing_rows: usize) {
        if self.frozen || insert_rows == 0 || start_row >= existing_rows || existing_rows.checked_add(insert_rows).is_none() {
            return;
        }
        self.archetype.shift_rows_down(start_row, insert_rows, existing_rows);
        for note in &mut self.exclusion_notes {
            if note.coord.row >= start_row {
                note.coord.row = note.coord.row.saturating_add(insert_rows);
            }
        }
        for origin in &mut self.plate_well_origins {
            if origin.coord.row >= start_row {
                origin.coord.row = origin.coord.row.saturating_add(insert_rows);
            }
        }
        for region in &mut self.linked_regions {
            if region.target_range.start.row >= start_row {
                region.target_range.start.row = region.target_range.start.row.saturating_add(insert_rows);
            }
            if region.target_range.end.row >= start_row {
                region.target_range.end.row = region.target_range.end.row.saturating_add(insert_rows);
            }
            if region.spec.placement.anchor.row >= start_row {
                region.spec.placement.anchor.row = region.spec.placement.anchor.row.saturating_add(insert_rows);
            }
            if let Some(coords) = &mut region.owned_cells {
                for coord in coords {
                    if coord.row >= start_row {
                        coord.row = coord.row.saturating_add(insert_rows);
                    }
                }
            }
        }
    }

    /// Permute rows according to `perm` (`new_row` receives old row `perm[new_row]`) across both
    /// the table archetype and sheet-level row-indexed metadata (`exclusion_notes` and
    /// `plate_well_origins`), enforcing freeze guards and re-sorting metadata by [`CellCoord`].
    pub fn permute_rows(&mut self, perm: &[usize]) -> Result<(), DocError> {
        self.ensure_mutable()?;
        self.archetype.permute_rows(perm)?;
        if perm.iter().enumerate().all(|(new_row, &old_row)| new_row == old_row) {
            return Ok(());
        }
        let mut inv_perm = vec![0usize; perm.len()];
        for (new_row, &old_row) in perm.iter().enumerate() {
            if let Some(slot) = inv_perm.get_mut(old_row) {
                *slot = new_row;
            }
        }
        if !self.exclusion_notes.is_empty() {
            for note in &mut self.exclusion_notes {
                if let Some(&new_row) = inv_perm.get(note.coord.row) {
                    note.coord.row = new_row;
                }
            }
            self.exclusion_notes.sort_by_key(|n| n.coord);
        }
        if !self.plate_well_origins.is_empty() {
            for origin in &mut self.plate_well_origins {
                if let Some(&new_row) = inv_perm.get(origin.coord.row) {
                    origin.coord.row = new_row;
                }
            }
            self.plate_well_origins.sort_by_key(|o| o.coord);
        }
        Ok(())
    }

    /// Extract a 2D slice of cells `[row][flat_subcol]` across inclusive `range` (`start ..= end`),
    /// clamped safely against sheet dimensions and preserving raw values and `excluded` masks
    /// losslessly for cross-table `Paste Link`.
    #[must_use]
    pub fn extract_cell_grid(&self, range: SheetCellRange) -> Vec<Vec<Cell>> {
        let row_count = self.archetype.row_count();
        let col_count = self.archetype.column_count();
        if row_count == 0
            || col_count == 0
            || range.end.row < range.start.row
            || range.end.col < range.start.col
            || range.start.row >= row_count
            || range.start.col >= col_count
        {
            return Vec::new();
        }
        let end_row = range.end.row.min(row_count - 1);
        let end_col = range.end.col.min(col_count - 1);
        let mut out = Vec::with_capacity(end_row - range.start.row + 1);
        for r in range.start.row..=end_row {
            let mut row_cells = Vec::new();
            for c in range.start.col..=end_col {
                let max_sub = subcolumn_upper_index(&self.archetype, c);
                let s_min = if c == range.start.col { range.start.subcol } else { 0 };
                let s_max = if c == range.end.col { range.end.subcol.min(max_sub) } else { max_sub };
                if s_max < s_min {
                    continue;
                }
                for s in s_min..=s_max {
                    row_cells.push(self.cell(CellCoord::new(r, c, s)).cloned().unwrap_or_default());
                }
            }
            if row_cells.is_empty() {
                return Vec::new();
            }
            out.push(row_cells);
        }
        out
    }

    /// Clone this sheet's archetype structure for `sheet.clonePipeline` ("Clone Family"), optionally
    /// clearing Y values, titles, or overriding raw replicate count (`docs/implementation/data-tables-and-transforms.md` §7).
    pub fn clone_structure(&self, new_id: impl Into<SheetId>, opts: &CloneDataSheetOptions) -> Result<Self, DocError> {
        let new_id = new_id.into();
        if new_id.as_str().trim().is_empty() {
            return Err(DocError::EmptyIdentifier);
        }
        validate_title(&opts.title)?;
        if let Some(n) = opts.override_replicates {
            validate_subcolumns(n)?;
        }

        let mut cloned = self.clone();
        cloned.id = new_id;
        cloned.title = opts.title.clone();
        cloned.frozen = false;
        cloned.linked_regions.clear();
        cloned.floating_notes.clear();
        cloned.origin = None;
        apply_clone_options(&mut cloned.archetype, opts)?;
        cloned.prune_stale_exclusion_notes();
        if opts.clear_y_values {
            cloned.plate_well_origins.clear();
        } else {
            cloned.prune_stale_plate_well_origins();
        }
        cloned.validate()?;
        Ok(cloned)
    }
}

/// Options for [`DataSheet::clone_structure`] (`sheet.clonePipeline`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CloneDataSheetOptions {
    /// Display title assigned to the newly cloned [`DataSheet`].
    pub title: String,
    /// When `true`, retains `X` (`Xy`) or elapsed-time (`Survival`) cells in the cloned table; when `false`, clears them to [`Cell::empty`].
    pub keep_x_values: bool,
    /// When `true`, clears all `Y` / count / variable / replicate data cells to [`Cell::empty`].
    pub clear_y_values: bool,
    /// When `true`, resets data-set / variable / group column titles to default alphabetical labels (`A`, `B`, `C`, ...).
    pub clear_column_titles: bool,
    /// When `true`, clears row titles (or slice labels on `PartsOfWhole`) to empty strings.
    pub clear_row_titles: bool,
    /// Optional raw replicate count (`1..=MAX_SUBCOLUMNS`) overriding subcolumn width on `Xy`, `Grouped`, or `Nested` tables; `None` preserves the source layout.
    pub override_replicates: Option<usize>,
}

/// Losslessly transpose a 2D cell grid (`rows × cols` -> `cols × rows`) while preserving `excluded` flags.
///
/// Ragged inputs only pad each transposed row `c` up to `last_row_for_col[c] + 1`, avoiding
/// quadratic output growth on sparse ragged grids.
#[must_use]
pub fn transpose_cell_grid(grid: &[Vec<Cell>]) -> Vec<Vec<Cell>> {
    let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0);
    if max_cols == 0 {
        return Vec::new();
    }
    let mut row_lens = vec![0usize; max_cols];
    for (r, row) in grid.iter().enumerate() {
        for len_slot in row_lens.iter_mut().take(row.len()) {
            *len_slot = r + 1;
        }
    }
    let mut out: Vec<Vec<Cell>> = row_lens.into_iter().map(|len| vec![Cell::empty(); len]).collect();
    for (r, row) in grid.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            if let Some(target_row) = out.get_mut(c)
                && let Some(slot) = target_row.get_mut(r)
            {
                *slot = cell.clone();
            }
        }
    }
    out
}

fn subcolumn_upper_index(arch: &TableArchetype, col: usize) -> usize {
    let count = match arch {
        TableArchetype::Xy(t) => t.y_subcolumn_mode.subcolumn_count(),
        TableArchetype::Column(t) => t.subcolumn_mode.subcolumn_count(),
        TableArchetype::Grouped(t) => t.subcolumn_mode.subcolumn_count(),
        TableArchetype::Nested(t) => t.groups.get(col).map_or(0, |g| g.biological_unit_count()),
        TableArchetype::Contingency(_) | TableArchetype::Survival(_) | TableArchetype::PartsOfWhole(_) | TableArchetype::MultipleVariables(_) => 1,
    };
    count.min(MAX_SUBCOLUMNS).saturating_sub(1)
}

fn reject_incompatible_override(kind: TableKind, opts: &CloneDataSheetOptions) -> Result<(), DocError> {
    if let Some(n) = opts.override_replicates {
        return Err(DocError::IncompatibleSubcolumnMode { archetype: kind, mode: SubcolumnMode::RawReplicates(n) });
    }
    Ok(())
}

fn apply_clone_options(arch: &mut TableArchetype, opts: &CloneDataSheetOptions) -> Result<(), DocError> {
    match arch {
        TableArchetype::Xy(t) => {
            if let Some(n) = opts.override_replicates {
                if !opts.clear_y_values && t.y_subcolumn_mode.is_pre_summarized() {
                    return Err(DocError::IncompatibleSubcolumnMode { archetype: TableKind::Xy, mode: SubcolumnMode::RawReplicates(n) });
                }
                validate_cell_grid(t.row_count(), t.data_sets.len(), n, t.x_mode.subcolumn_count())?;
            }
            if !opts.keep_x_values {
                clear_2d_cells(&mut t.x_cells);
            }
            if opts.clear_row_titles {
                clear_strings(&mut t.row_titles);
            }
            if let Some(n) = opts.override_replicates {
                t.y_subcolumn_mode = SubcolumnMode::RawReplicates(n);
            }
            let subs = t.y_subcolumn_mode.subcolumn_count();
            reset_data_sets(&mut t.data_sets, subs, opts.clear_y_values, opts.clear_column_titles)?;
        }
        TableArchetype::Column(t) => {
            reject_incompatible_override(TableKind::Column, opts)?;
            if opts.clear_row_titles {
                clear_strings(&mut t.row_titles);
            }
            let subs = t.subcolumn_mode.subcolumn_count();
            reset_data_sets(&mut t.data_sets, subs, opts.clear_y_values, opts.clear_column_titles)?;
        }
        TableArchetype::Grouped(t) => {
            if let Some(n) = opts.override_replicates {
                if !opts.clear_y_values && t.subcolumn_mode.is_pre_summarized() {
                    return Err(DocError::IncompatibleSubcolumnMode { archetype: TableKind::Grouped, mode: SubcolumnMode::RawReplicates(n) });
                }
                validate_cell_grid(t.row_count(), t.data_sets.len(), n, 0)?;
            }
            if opts.clear_row_titles {
                clear_strings(&mut t.row_titles);
            }
            if let Some(n) = opts.override_replicates {
                t.subcolumn_mode = SubcolumnMode::RawReplicates(n);
            }
            let subs = t.subcolumn_mode.subcolumn_count();
            reset_data_sets(&mut t.data_sets, subs, opts.clear_y_values, opts.clear_column_titles)?;
        }
        TableArchetype::Contingency(t) => {
            reject_incompatible_override(TableKind::Contingency, opts)?;
            if opts.clear_row_titles {
                clear_strings(&mut t.row_titles);
            }
            reset_data_sets(&mut t.data_sets, 1, opts.clear_y_values, opts.clear_column_titles)?;
        }
        TableArchetype::Survival(t) => {
            reject_incompatible_override(TableKind::Survival, opts)?;
            if !opts.keep_x_values {
                for c in &mut t.times {
                    *c = Cell::empty();
                }
            }
            if opts.clear_row_titles {
                clear_strings(&mut t.row_titles);
            }
            reset_data_sets(&mut t.cohorts, 1, opts.clear_y_values, opts.clear_column_titles)?;
        }
        TableArchetype::PartsOfWhole(t) => {
            reject_incompatible_override(TableKind::PartsOfWhole, opts)?;
            if opts.clear_row_titles {
                clear_strings(&mut t.slice_labels);
            }
            reset_data_sets(&mut t.data_sets, 1, opts.clear_y_values, opts.clear_column_titles)?;
        }
        TableArchetype::MultipleVariables(t) => {
            reject_incompatible_override(TableKind::MultipleVariables, opts)?;
            if opts.clear_row_titles {
                clear_strings(&mut t.row_titles);
            }
            for (idx, var) in t.variables.iter_mut().enumerate() {
                if opts.clear_column_titles {
                    var.title = format!("Variable {}", default_column_label(idx));
                }
                if opts.clear_y_values {
                    for c in &mut var.cells {
                        *c = Cell::empty();
                    }
                }
            }
        }
        TableArchetype::Nested(t) => {
            reset_nested_groups(t, opts)?;
        }
    }
    Ok(())
}

fn reset_nested_groups(t: &mut crate::archetypes::NestedTable, opts: &CloneDataSheetOptions) -> Result<(), DocError> {
    if let Some(n) = opts.override_replicates {
        validate_cell_grid(t.row_count(), t.groups.len(), n, 0)?;
    }
    if opts.clear_row_titles {
        clear_strings(&mut t.row_titles);
    }
    for (idx, g) in t.groups.iter_mut().enumerate() {
        if opts.clear_column_titles {
            g.title = default_column_label(idx);
        }
        let units = opts.override_replicates.unwrap_or_else(|| g.biological_unit_count());
        if opts.clear_column_titles || opts.override_replicates.is_some() || g.subcolumn_titles.len() != units {
            g.subcolumn_titles = (1..=units).map(|i| crate::archetypes::format_nested_subcolumn_title(&g.title, i)).collect();
        }
        if opts.clear_y_values {
            g.cells = vec![vec![Cell::empty(); units]; g.cells.len()].into();
        } else {
            for row in &mut g.cells {
                if row.len() != units {
                    row.resize(units, Cell::empty());
                }
            }
        }
    }
    Ok(())
}

fn clear_2d_cells(grid: &mut [Vec<Cell>]) {
    for row in grid {
        for cell in row {
            *cell = Cell::empty();
        }
    }
}

fn clear_strings(titles: &mut [String]) {
    for s in titles {
        s.clear();
    }
}

fn reset_data_sets(
    data_sets: &mut [crate::archetypes::DataSetColumn],
    subcolumn_count: usize,
    clear_values: bool,
    clear_titles: bool,
) -> Result<(), DocError> {
    validate_subcolumns(subcolumn_count)?;
    for (idx, ds) in data_sets.iter_mut().enumerate() {
        if clear_titles {
            ds.title = default_column_label(idx);
            ds.subcolumn_titles.clear();
        } else if !ds.subcolumn_titles.is_empty() && ds.subcolumn_titles.len() != subcolumn_count {
            ds.subcolumn_titles.clear();
        }
        if clear_values {
            ds.cells = vec![vec![Cell::empty(); subcolumn_count]; ds.row_count()].into();
        } else if ds.subcolumn_count() != subcolumn_count {
            for row in &mut ds.cells {
                row.resize(subcolumn_count, Cell::empty());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod batch_and_metadata_tests {
    use super::*;
    use crate::archetypes::{MultipleVariablesTable, VariableRole};

    #[test]
    fn set_cells_batch_and_binary_search_metadata_match_single_cell_semantics() {
        let mut mv = MultipleVariablesTable::new(2, 4).expect("mv table");
        for var in &mut mv.variables {
            var.role = VariableRole::Continuous;
            var.role_inferred = true;
            for (r, slot) in var.cells.iter_mut().enumerate() {
                *slot = Cell::number((r + 1) as f64);
            }
        }
        let mut ds = DataSheet::new("mv-batch", "MV Batch", TableArchetype::MultipleVariables(mv)).expect("ds");
        ds.set_excluded_with_reason(CellCoord::new(2, 0, 0), "outlier", "r2", "unix:2").expect("note r2");
        ds.set_excluded_with_reason(CellCoord::new(0, 0, 0), "outlier", "r0", "unix:1").expect("note r0");
        ds.set_excluded_with_reason(CellCoord::new(2, 0, 0), "outlier", "r2-updated", "unix:3").expect("update r2");
        assert_eq!(ds.exclusion_notes.len(), 2);
        assert_eq!(ds.exclusion_note(CellCoord::new(0, 0, 0)).map(|n| n.note.as_str()), Some("r0"));
        assert_eq!(ds.exclusion_note(CellCoord::new(2, 0, 0)).map(|n| n.note.as_str()), Some("r2-updated"));
        assert_eq!(ds.exclusion_note(CellCoord::new(1, 0, 0)), None);

        ds.plate_well_origins = vec![
            PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A01") },
            PlateCellOrigin { coord: CellCoord::new(1, 0, 0), well: String::from("B01") },
            PlateCellOrigin { coord: CellCoord::new(3, 1, 0), well: String::from("D02") },
        ];
        assert_eq!(ds.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"));
        assert_eq!(ds.plate_well_origin(CellCoord::new(1, 0, 0)), Some("B01"));
        assert_eq!(ds.plate_well_origin(CellCoord::new(2, 0, 0)), None);

        let count = ds
            .set_cells_batch(vec![
                // Unexclude (0,0,0) with changed text value -> clears exclusion note, clears plate origin, flips col 0 role to Categorical
                (CellCoord::new(0, 0, 0), Cell::text("GroupA")),
                // Write same value to (1,0,0) -> preserves plate origin B01
                (CellCoord::new(1, 0, 0), Cell::number(2.0)),
                // Write new numeric value to (3,1,0) -> clears plate origin D02, keeps col 1 Continuous
                (CellCoord::new(3, 1, 0), Cell::number(99.0)),
            ])
            .expect("batch");
        assert_eq!(count, 3);
        assert_eq!(ds.exclusion_note(CellCoord::new(0, 0, 0)), None);
        assert_eq!(ds.exclusion_note(CellCoord::new(2, 0, 0)).map(|n| n.note.as_str()), Some("r2-updated"));
        assert_eq!(ds.plate_well_origin(CellCoord::new(0, 0, 0)), None);
        assert_eq!(ds.plate_well_origin(CellCoord::new(1, 0, 0)), Some("B01"));
        assert_eq!(ds.plate_well_origin(CellCoord::new(3, 1, 0)), None);
        if let TableArchetype::MultipleVariables(t) = &ds.archetype {
            assert_eq!(t.variables[0].role, VariableRole::Categorical);
            assert_eq!(t.variables[1].role, VariableRole::Continuous);
        }

        // Unsorted pub Vec metadata (e.g. direct caller mutation or JSON deserialization) must still resolve.
        ds.plate_well_origins = vec![
            PlateCellOrigin { coord: CellCoord::new(3, 1, 0), well: String::from("D02") },
            PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A01") },
            PlateCellOrigin { coord: CellCoord::new(2, 0, 0), well: String::from("H12") },
        ];
        assert_eq!(ds.plate_well_origin(CellCoord::new(2, 0, 0)), Some("H12"));
        assert_eq!(ds.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"));
        assert_eq!(ds.plate_well_origin(CellCoord::new(3, 1, 0)), Some("D02"));

        ds.exclusion_notes = vec![
            CellExclusionNote {
                coord: CellCoord::new(3, 0, 0),
                reason_tag: String::from("outlier"),
                note: String::from("r3"),
                timestamp_utc: String::from("unix:4"),
            },
            CellExclusionNote {
                coord: CellCoord::new(1, 0, 0),
                reason_tag: String::from("outlier"),
                note: String::from("r1"),
                timestamp_utc: String::from("unix:5"),
            },
        ];
        assert_eq!(ds.exclusion_note(CellCoord::new(1, 0, 0)).map(|n| n.note.as_str()), Some("r1"));
        assert_eq!(ds.exclusion_note(CellCoord::new(3, 0, 0)).map(|n| n.note.as_str()), Some("r3"));
        ds.set_excluded_with_reason(CellCoord::new(1, 0, 0), "outlier", "r1-updated", "unix:6").expect("update unsorted");
        assert_eq!(ds.exclusion_note(CellCoord::new(1, 0, 0)).map(|n| n.note.as_str()), Some("r1-updated"));
    }

    #[test]
    fn linked_region_sparse_owned_cells_binary_search_and_partition_point() {
        let mut region = LinkedDataRegion {
            id: String::from("lnk-sparse"),
            spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: ImportFilterSpec::default(), placement: ImportPlacementSpec::default() },
            target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(100, 3, 1)),
            provenance_summary: String::from("sparse test"),
            owned_cells: Some(vec![
                CellCoord::new(50, 2, 1),
                CellCoord::new(10, 1, 0),
                CellCoord::new(10, 1, 0), // duplicate
                CellCoord::new(25, 0, 0),
                CellCoord::new(50, 2, 0),
            ]),
        };
        region.sort_owned_cells();
        assert_eq!(
            region.owned_cells.as_deref(),
            Some([CellCoord::new(10, 1, 0), CellCoord::new(25, 0, 0), CellCoord::new(50, 2, 0), CellCoord::new(50, 2, 1)].as_slice())
        );

        // owns_coord hits and misses via binary search
        assert!(region.owns_coord(CellCoord::new(10, 1, 0)));
        assert!(region.owns_coord(CellCoord::new(25, 0, 0)));
        assert!(region.owns_coord(CellCoord::new(50, 2, 1)));
        assert!(!region.owns_coord(CellCoord::new(10, 0, 0)));
        assert!(!region.owns_coord(CellCoord::new(26, 0, 0)));
        assert!(!region.owns_coord(CellCoord::new(99, 3, 1)));

        // overlaps_cell_box via partition_point across row/col/subcol boundaries
        assert!(!region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(9, 3, 1))));
        assert!(region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(10, 1, 0), CellCoord::new(10, 1, 0))));
        assert!(!region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(10, 2, 0), CellCoord::new(24, 3, 1))));
        assert!(region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(20, 0, 0), CellCoord::new(30, 0, 0))));
        assert!(!region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(50, 2, 2), CellCoord::new(50, 2, 3))));
        assert!(region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(50, 2, 1), CellCoord::new(60, 3, 1))));
        assert!(!region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(51, 0, 0), CellCoord::new(100, 3, 1))));

        // Empty sparse footprint owns nothing and overlaps nothing
        let empty = LinkedDataRegion { owned_cells: Some(Vec::new()), ..region.clone() };
        assert!(empty.is_empty_footprint());
        assert!(!empty.owns_coord(CellCoord::new(10, 1, 0)));
        assert!(!empty.overlaps_cell_box(SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(100, 3, 1))));

        // DataSheet deserialization normalizes unsorted owned_cells so validate + lookups work
        let col = crate::archetypes::ColumnTable::new(crate::archetypes::ColumnDesignHint::UnpairedReplicates, 4, 60).expect("col");
        let mut ds = DataSheet::new("ds-lnk", "Linked", TableArchetype::Column(col)).expect("ds");
        ds.linked_regions.push(LinkedDataRegion {
            owned_cells: Some(vec![CellCoord::new(50, 2, 0), CellCoord::new(10, 1, 0)]),
            ..region
        });
        let json = serde_json::to_string(&ds).expect("serialize");
        let rt: DataSheet = serde_json::from_str(&json).expect("deserialize");
        rt.validate().expect("validate sorted");
        let rt_reg = rt.linked_regions.first().expect("region");
        assert!(rt_reg.owns_coord(CellCoord::new(10, 1, 0)));
        assert!(rt_reg.owns_coord(CellCoord::new(50, 2, 0)));
        assert!(!rt_reg.owns_coord(CellCoord::new(25, 0, 0)));
    }

    #[test]
    fn large_exclusion_notes_and_plate_well_origins_use_binary_search() {
        let rows = 64_usize;
        let mut col = crate::archetypes::ColumnTable::new(crate::archetypes::ColumnDesignHint::UnpairedReplicates, 2, rows).expect("col");
        for ds_col in &mut col.data_sets {
            for (r, row_cells) in ds_col.cells.iter_mut().enumerate() {
                if let Some(cell) = row_cells.first_mut() {
                    *cell = Cell::number(r as f64);
                }
            }
        }
        let mut ds = DataSheet::new("ds-plate-bs", "Plate Binary Search", TableArchetype::Column(col)).expect("ds");

        // Insert >16 exclusion notes in reverse order; set_excluded_with_reason keeps them sorted.
        for r in (0..rows).step_by(2).rev() {
            ds.set_excluded_with_reason(CellCoord::new(r, 0, 0), "outlier", format!("note-{r}"), "unix:1").expect("set excl");
        }
        assert_eq!(ds.exclusion_notes.len(), 32);
        assert!(ds.exclusion_notes.is_sorted_by_key(|n| n.coord));

        // Populate >16 plate well origins in unsorted order and verify serde roundtrip sorts them.
        for r in (0..rows).step_by(2).rev() {
            ds.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(r, 1, 0), well: format!("W{r:02}") });
        }
        let json = serde_json::to_string(&ds).expect("serialize");
        let rt: DataSheet = serde_json::from_str(&json).expect("deserialize");
        rt.validate().expect("validate");
        assert!(rt.plate_well_origins.is_sorted_by_key(|e| e.coord));

        // Verify binary-search hits and misses across start, middle, and end
        for r in 0..rows {
            if r % 2 == 0 {
                assert_eq!(rt.exclusion_note(CellCoord::new(r, 0, 0)).map(|n| n.note.as_str()), Some(format!("note-{r}").as_str()));
                assert_eq!(rt.plate_well_origin(CellCoord::new(r, 1, 0)), Some(format!("W{r:02}").as_str()));
            } else {
                assert_eq!(rt.exclusion_note(CellCoord::new(r, 0, 0)), None);
                assert_eq!(rt.plate_well_origin(CellCoord::new(r, 1, 0)), None);
            }
        }
        assert_eq!(rt.exclusion_note(CellCoord::new(rows + 5, 0, 0)), None);
        assert_eq!(rt.plate_well_origin(CellCoord::new(rows + 5, 1, 0)), None);
    }
}
