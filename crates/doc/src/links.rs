//! Provenance-tracked `LinkedDataRegion` live links, four-stage `ImportLinkSpec` pipeline, and
//! [`DataSheet`] (with `frozen: bool` mutation guards) (`docs/implementation/data-tables-and-transforms.md` §1.4 & §6).

use std::collections::{BTreeSet, HashSet};

use curvebook_palette::Rgba8;

use crate::TableKind;
use crate::archetypes::{CellCoord, TableArchetype, default_column_label};
use crate::cell::{Cell, CellValue, SubcolumnMode};
use crate::error::{DocError, MAX_SUBCOLUMNS, validate_cell_grid, validate_subcolumns, validate_title};
use crate::ids::{FloatingNote, SheetId};

pub use crate::link_types::{
    ColumnEqualsFilter, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, ImportReshapeMode, InternalLinkKind, LinkBorderColor, LinkSource,
    LinkedDataRegion, PlacementMode, SheetCellRange, XlsxLinkTarget,
};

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
    /// Optional table- and cell-level formatting metadata preserved from interchange imports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_metadata: Option<crate::TableFormatMetadata>,
    /// Optional reusable study-role and quantity declaration (`R38.7`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study_design: Option<crate::StudyDeclaration>,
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
    #[serde(default)]
    format_metadata: Option<crate::TableFormatMetadata>,
    #[serde(default)]
    study_design: Option<crate::StudyDeclaration>,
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
            format_metadata: raw.format_metadata,
            study_design: raw.study_design.filter(|sd| !sd.is_empty()),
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
            format_metadata: None,
            study_design: None,
        };
        sheet.validate()?;
        Ok(sheet)
    }

    /// Return the optional navigator color tag assigned to this data sheet.
    #[must_use]
    pub const fn color_tag(&self) -> Option<Rgba8> {
        self.color_tag
    }

    /// Assign or clear the navigator color tag for this data sheet.
    pub fn set_color_tag(&mut self, color: Option<Rgba8>) {
        self.color_tag = color;
    }

    /// Validate identifier bounds, title bounds, table archetype invariants, plate well origins, origin metadata, and floating notes.
    pub fn validate(&self) -> Result<(), DocError> {
        self.id.validate_non_empty_bounded()?;
        validate_title(&self.title)?;
        if let Some(info_id) = &self.info_sheet_id {
            info_id.validate_non_empty_bounded()?;
        }
        crate::project_checks::validate_linked_regions(&self.linked_regions)?;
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
        if let Some(fmt) = &self.format_metadata {
            fmt.validate(self.archetype.kind(), self.archetype.row_count(), self.archetype.column_count())?;
        }
        if let Some(sd) = &self.study_design {
            sd.validate()?;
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
        if let Some(fmt) = &self.format_metadata {
            fmt.validate_finite(self.archetype.kind())?;
        }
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
            if let Some(fmt) = &mut self.format_metadata {
                fmt.validate_with_mode(self.archetype.kind(), self.archetype.row_count(), self.archetype.column_count(), mode, warnings)?;
            }
            if let Some(sd) = &mut self.study_design {
                sd.validate_with_mode(mode, warnings)?;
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

    /// Resolve the non-coercion [`crate::CellParseMode`] for newly entered, pasted, or imported
    /// cells targeting data column `col` (`R36.8`).
    #[must_use]
    pub fn column_parse_mode(&self, col: usize) -> crate::cell::CellParseMode {
        self.archetype.column_parse_mode(col)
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

    /// Rewrite the imported format metadata, dropping it when nothing is left.
    pub fn update_format_metadata(&mut self, update: impl FnOnce(&mut crate::TableFormatMetadata)) {
        if let Some(fmt) = &mut self.format_metadata {
            update(fmt);
            if fmt.is_empty() {
                self.format_metadata = None;
            }
        }
    }

    /// Remove any `plate_well_origins` entry whose target cell is out of bounds or empty, preserving
    /// origins attached to excluded numeric/text cells (`R17.7`), and cut imported format metadata
    /// to the current table shape.
    pub fn prune_stale_cell_metadata(&mut self) {
        let (rows, cols) = (self.archetype.row_count(), self.archetype.column_count());
        self.update_format_metadata(|fmt| fmt.fit_to_table(rows, cols));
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
    /// (enforces freeze state, non-generated X mode, and bounds). A new value drops the imported
    /// date or time label of that row, which would otherwise describe the old value.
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
        let value_changed = slot.value != cell.value;
        *slot = cell;
        if value_changed && subcol == 0 {
            self.update_format_metadata(|fmt| fmt.clear_x_label(row));
        }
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

    /// Attach a live [`LinkedDataRegion`] to this sheet (enforces freeze state and keeps sparse
    /// [`LinkedDataRegion::owned_cells`] sorted for binary-search queries).
    pub fn add_linked_region(&mut self, mut region: LinkedDataRegion) -> Result<(), DocError> {
        self.ensure_mutable()?;
        region.sort_owned_cells();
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
        let (rows, cols) = (self.archetype.row_count(), self.archetype.column_count());
        self.update_format_metadata(|fmt| {
            fmt.insert_rows(start_row, insert_rows);
            fmt.fit_to_table(rows, cols);
        });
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
        self.update_format_metadata(|fmt| fmt.select_rows(perm));
        Ok(())
    }

    /// Delete the strictly ascending, deduplicated row indices in `deleted_rows_sorted` across
    /// both the table archetype and sheet-level row-indexed metadata (`exclusion_notes`,
    /// `plate_well_origins`, `format_metadata`, and `linked_regions`).
    ///
    /// Returns `Ok(true)` if an [`XyTable`](crate::XyTable) materialized a generated X sequence
    /// into explicit `Numbers` so surviving `(X, Y)` pairs stay aligned.
    pub fn delete_rows(&mut self, deleted_rows_sorted: &[usize]) -> Result<bool, DocError> {
        self.ensure_mutable()?;
        if deleted_rows_sorted.is_empty() {
            return Ok(false);
        }
        let old_rows = self.archetype.row_count();
        let materialized_x = self.archetype.delete_rows(deleted_rows_sorted)?;
        let map_row = |r: usize| -> Option<usize> {
            match deleted_rows_sorted.binary_search(&r) {
                Ok(_) => None,
                Err(before) => Some(r.saturating_sub(before)),
            }
        };
        if !self.exclusion_notes.is_empty() {
            self.exclusion_notes.retain_mut(|note| {
                let Some(nr) = map_row(note.coord.row) else { return false };
                note.coord.row = nr;
                true
            });
            self.exclusion_notes.sort_by_key(|n| n.coord);
        }
        if !self.plate_well_origins.is_empty() {
            self.plate_well_origins.retain_mut(|origin| {
                let Some(nr) = map_row(origin.coord.row) else { return false };
                origin.coord.row = nr;
                true
            });
            self.plate_well_origins.sort_by_key(|o| o.coord);
        }
        let kept_rows: Vec<usize> = (0..old_rows).filter(|r| deleted_rows_sorted.binary_search(r).is_err()).collect();
        let (rows, cols) = (self.archetype.row_count(), self.archetype.column_count());
        self.update_format_metadata(|fmt| {
            fmt.select_rows(&kept_rows);
            fmt.fit_to_table(rows, cols);
        });
        for region in &mut self.linked_regions {
            if let Some(nr) = map_row(region.target_range.start.row) {
                region.target_range.start.row = nr;
            }
            if let Some(nr) = map_row(region.target_range.end.row) {
                region.target_range.end.row = nr;
            }
            if let Some(nr) = map_row(region.spec.placement.anchor.row) {
                region.spec.placement.anchor.row = nr;
            }
            if let Some(coords) = &mut region.owned_cells {
                coords.retain_mut(|coord| {
                    let Some(nr) = map_row(coord.row) else { return false };
                    coord.row = nr;
                    true
                });
            }
        }
        Ok(materialized_x)
    }

    /// Update column bindings in `study_design` across column insert, delete, or reorder; deleted
    /// targets become explicit [`StudySourceRef::Broken`](crate::StudySourceRef::Broken) conflicts.
    pub fn map_study_design_columns(&mut self, map_col: impl FnMut(usize) -> Option<usize>) {
        if let Some(sd) = &mut self.study_design {
            sd.map_columns(map_col);
        }
    }

    /// Delete the strictly ascending, deduplicated column indices in `deleted_cols_sorted` across
    /// both the table archetype and sheet-level column-indexed metadata (`exclusion_notes`,
    /// `plate_well_origins`, `format_metadata`, and `linked_regions`).
    ///
    /// Returns `Ok(true)` if a [`GroupedTable::three_way_grouping`](crate::GroupedTable::three_way_grouping)
    /// was cleared because the table no longer has 4 columns.
    pub fn delete_columns(&mut self, deleted_cols_sorted: &[usize]) -> Result<bool, DocError> {
        self.ensure_mutable()?;
        if deleted_cols_sorted.is_empty() {
            return Ok(false);
        }
        let cleared_three_way = self.archetype.delete_columns(deleted_cols_sorted)?;
        let map_col = |c: usize| -> Option<usize> {
            match deleted_cols_sorted.binary_search(&c) {
                Ok(_) => None,
                Err(before) => Some(c.saturating_sub(before)),
            }
        };
        if !self.exclusion_notes.is_empty() {
            self.exclusion_notes.retain_mut(|note| {
                let Some(nc) = map_col(note.coord.col) else { return false };
                note.coord.col = nc;
                true
            });
            self.exclusion_notes.sort_by_key(|n| n.coord);
        }
        if !self.plate_well_origins.is_empty() {
            self.plate_well_origins.retain_mut(|origin| {
                let Some(nc) = map_col(origin.coord.col) else { return false };
                origin.coord.col = nc;
                true
            });
            self.plate_well_origins.sort_by_key(|o| o.coord);
        }
        let (rows, cols) = (self.archetype.row_count(), self.archetype.column_count());
        self.update_format_metadata(|fmt| {
            fmt.map_columns(map_col);
            fmt.fit_to_table(rows, cols);
        });
        self.map_study_design_columns(map_col);
        for region in &mut self.linked_regions {
            if let Some(nc) = map_col(region.target_range.start.col) {
                region.target_range.start.col = nc;
            }
            if let Some(nc) = map_col(region.target_range.end.col) {
                region.target_range.end.col = nc;
            }
            if let Some(nc) = map_col(region.spec.placement.anchor.col) {
                region.spec.placement.anchor.col = nc;
            }
            if let Some(coords) = &mut region.owned_cells {
                coords.retain_mut(|coord| {
                    let Some(nc) = map_col(coord.col) else { return false };
                    coord.col = nc;
                    true
                });
            }
        }
        Ok(cleared_three_way)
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
        if let Some(mode) = opts.override_subcolumn_mode {
            mode.validate()?;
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
            cloned.update_format_metadata(|fmt| fmt.clear_row_values(!opts.keep_x_values));
        } else {
            cloned.prune_stale_cell_metadata();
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
    /// Optional compatible [`SubcolumnMode`] override for `Xy`, `Column`, `Grouped`, or `Nested` tables; takes precedence over `override_replicates` when both are supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub override_subcolumn_mode: Option<SubcolumnMode>,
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
    if let Some(mode) = opts.override_subcolumn_mode
        && !kind.allows_subcolumn_mode(mode)
    {
        return Err(DocError::IncompatibleSubcolumnMode { archetype: kind, mode });
    }
    if let Some(n) = opts.override_replicates {
        return Err(DocError::IncompatibleSubcolumnMode { archetype: kind, mode: SubcolumnMode::RawReplicates(n) });
    }
    Ok(())
}

fn resolve_target_subcolumn_mode(kind: TableKind, current: SubcolumnMode, opts: &CloneDataSheetOptions) -> Result<Option<SubcolumnMode>, DocError> {
    let requested = match (opts.override_subcolumn_mode, opts.override_replicates) {
        (Some(SubcolumnMode::RawReplicates(_)), Some(n)) => Some(SubcolumnMode::RawReplicates(n)),
        (Some(mode), _) => Some(mode),
        (None, Some(n)) => Some(SubcolumnMode::RawReplicates(n)),
        (None, None) => None,
    };
    let Some(mode) = requested else {
        return Ok(None);
    };
    mode.validate()?;
    if !kind.allows_subcolumn_mode(mode) {
        return Err(DocError::IncompatibleSubcolumnMode { archetype: kind, mode });
    }
    if !opts.clear_y_values && mode != current && (current.is_pre_summarized() || mode.is_pre_summarized()) {
        return Err(DocError::IncompatibleSubcolumnMode { archetype: kind, mode });
    }
    Ok(Some(mode))
}

fn apply_clone_options(arch: &mut TableArchetype, opts: &CloneDataSheetOptions) -> Result<(), DocError> {
    match arch {
        TableArchetype::Xy(t) => {
            let target_mode = resolve_target_subcolumn_mode(TableKind::Xy, t.y_subcolumn_mode, opts)?;
            if let Some(mode) = target_mode {
                validate_cell_grid(t.row_count(), t.data_sets.len(), mode.subcolumn_count(), t.x_mode.subcolumn_count())?;
            }
            if !opts.keep_x_values {
                clear_2d_cells(&mut t.x_cells);
            }
            if opts.clear_row_titles {
                clear_strings(&mut t.row_titles);
            }
            if let Some(mode) = target_mode {
                t.y_subcolumn_mode = mode;
            }
            let subs = t.y_subcolumn_mode.subcolumn_count();
            reset_data_sets(&mut t.data_sets, subs, opts.clear_y_values, opts.clear_column_titles)?;
        }
        TableArchetype::Column(t) => {
            if opts.override_subcolumn_mode.is_none() {
                reject_incompatible_override(TableKind::Column, opts)?;
            }
            let target_mode = resolve_target_subcolumn_mode(TableKind::Column, t.subcolumn_mode, opts)?;
            if let Some(mode) = target_mode {
                validate_cell_grid(t.row_count(), t.data_sets.len(), mode.subcolumn_count(), 0)?;
            }
            if opts.clear_row_titles {
                clear_strings(&mut t.row_titles);
            }
            if let Some(mode) = target_mode {
                t.subcolumn_mode = mode;
                if mode.is_pre_summarized() {
                    t.design_hint = crate::archetypes::ColumnDesignHint::PrecomputedError;
                } else if t.design_hint == crate::archetypes::ColumnDesignHint::PrecomputedError {
                    t.design_hint = crate::archetypes::ColumnDesignHint::UnpairedReplicates;
                }
            }
            let subs = t.subcolumn_mode.subcolumn_count();
            reset_data_sets(&mut t.data_sets, subs, opts.clear_y_values, opts.clear_column_titles)?;
        }
        TableArchetype::Grouped(t) => {
            let target_mode = resolve_target_subcolumn_mode(TableKind::Grouped, t.subcolumn_mode, opts)?;
            if let Some(mode) = target_mode {
                validate_cell_grid(t.row_count(), t.data_sets.len(), mode.subcolumn_count(), 0)?;
            }
            if opts.clear_row_titles {
                clear_strings(&mut t.row_titles);
            }
            if let Some(mode) = target_mode {
                t.subcolumn_mode = mode;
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
    let nested_override = match (opts.override_subcolumn_mode, opts.override_replicates) {
        (Some(SubcolumnMode::RawReplicates(n)), None) => Some(n),
        (Some(SubcolumnMode::RawReplicates(_)), Some(n)) => Some(n),
        (Some(other), _) => return Err(DocError::IncompatibleSubcolumnMode { archetype: TableKind::Nested, mode: other }),
        (None, n) => n,
    };
    if let Some(n) = nested_override {
        validate_cell_grid(t.row_count(), t.groups.len(), n, 0)?;
    }
    if opts.clear_row_titles {
        clear_strings(&mut t.row_titles);
    }
    for (idx, g) in t.groups.iter_mut().enumerate() {
        if opts.clear_column_titles {
            g.title = default_column_label(idx);
        }
        let units = nested_override.unwrap_or_else(|| g.biological_unit_count());
        if opts.clear_column_titles || nested_override.is_some() || g.subcolumn_titles.len() != units {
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
#[path = "links_tests.rs"]
mod batch_and_metadata_tests;
