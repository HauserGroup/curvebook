//! Non-destructive table archetype preview and conversion (`QOL-1`).
//!
//! Supports lossless and lossy-guarded projections among `Column`, `Grouped`, `Xy`,
//! `MultipleVariables`, and `Contingency` (as a target) tables while preserving sheet metadata,
//! cell `excluded` masks, and remapping [`CellExclusionNote`] coordinates to their new [`CellCoord`](curvebook_doc::CellCoord)
//! positions.

mod col_grouped_xy;
mod helpers;
mod to_mv;

use curvebook_doc::{CellExclusionNote, DataSheet, PlateCellOrigin, TableArchetype, TableKind};

use crate::error::TransformError;
use crate::sheet_helpers::{collect_tracked_source_coords, is_occupied};

use col_grouped_xy::{
    convert_column_to_contingency, convert_column_to_grouped, convert_column_to_xy, convert_grouped_to_column, convert_grouped_to_contingency,
    convert_grouped_to_xy, convert_mv_to_contingency, convert_xy_to_column, convert_xy_to_contingency, convert_xy_to_grouped,
};
use helpers::{ConversionAcc, count_archetype_cells};
use to_mv::{convert_column_to_mv, convert_grouped_to_mv, convert_mv_to_column, convert_mv_to_grouped, convert_mv_to_xy, convert_xy_to_mv};

/// Target table archetype supported by non-destructive table conversion (`QOL-1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TargetArchetypeKind {
    /// Convert into a one-factor [`ColumnTable`](curvebook_doc::ColumnTable).
    Column,
    /// Convert into a two-factor [`GroupedTable`](curvebook_doc::GroupedTable) with raw replicate subcolumns.
    Grouped,
    /// Convert into a continuous *X* vs *Y* [`XyTable`](curvebook_doc::XyTable).
    Xy,
    /// Convert into a tidy observational [`MultipleVariablesTable`](curvebook_doc::MultipleVariablesTable).
    MultipleVariables,
    /// Convert into an `R × C` non-negative integer count [`ContingencyTable`](curvebook_doc::ContingencyTable).
    Contingency,
}

impl TargetArchetypeKind {
    /// Convert into the corresponding [`TableKind`] discriminant.
    #[must_use]
    pub const fn as_table_kind(self) -> TableKind {
        match self {
            Self::Column => TableKind::Column,
            Self::Grouped => TableKind::Grouped,
            Self::Xy => TableKind::Xy,
            Self::MultipleVariables => TableKind::MultipleVariables,
            Self::Contingency => TableKind::Contingency,
        }
    }

    /// Neutral human-readable label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        self.as_table_kind().label()
    }
}

/// Non-mutating impact summary produced before or during archetype conversion (`QOL-1`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConversionPreview {
    /// Archetype of the input [`DataSheet`].
    pub source_kind: TableKind,
    /// Requested destination [`TargetArchetypeKind`].
    pub target_kind: TargetArchetypeKind,
    /// Count of non-empty cells carried over into the converted table.
    pub preserved_cells: usize,
    /// Count of non-empty cells that cannot be represented in `target_kind` (for example non-integer/negative values when targeting `Contingency` or collapsed replicate cells).
    pub dropped_cells: usize,
    /// Count of `excluded == true` cell flags preserved across the coordinate remapping.
    pub preserved_exclusions: usize,
    /// Plain-language descriptions of any structural simplifications, coerced cells, or dropped subcolumns.
    pub warnings: Vec<String>,
    /// `true` when conversion drops cells, coerces values, or discards structural metadata (refused by [`convert_datasheet_archetype`] unless `allow_lossy == true`).
    pub lossy: bool,
}

/// Inspect how converting `sheet` into `target` will map cells, exclusions, and subcolumns
/// without mutating `sheet`.
///
/// Low-level archetype conversion does not remap [`DataSheet::linked_regions`]; if the source sheet
/// has attached live links, a non-lossy informational warning is reported so higher-level callers
/// (such as `curvebook-engine`) can re-attach or detach them explicitly.
pub fn preview_datasheet_conversion(sheet: &DataSheet, target: TargetArchetypeKind) -> Result<ConversionPreview, TransformError> {
    let (_, preview) = build_converted_datasheet(sheet, target)?;
    Ok(preview)
}

/// Convert `sheet` into `target`, preserving metadata, cell `excluded` masks, and remapped
/// [`CellExclusionNote`] coordinates.
///
/// Live [`DataSheet::linked_regions`] are not automatically remapped by this low-level routine and
/// are left empty on the returned [`DataSheet`] (emitting an informational warning when present on
/// `sheet`); higher-level orchestrators (`curvebook-engine`) remap or guard incoming links
/// separately.
///
/// Refuses lossy conversions with [`TransformError::InvalidSpec`] when `allow_lossy` is `false`.
pub fn convert_datasheet_archetype(
    sheet: &DataSheet,
    target: TargetArchetypeKind,
    allow_lossy: bool,
) -> Result<(DataSheet, ConversionPreview), TransformError> {
    let (converted, preview) = build_converted_datasheet(sheet, target)?;
    if preview.lossy && !allow_lossy {
        let reason = preview.warnings.first().map_or("conversion would drop data or schema structure", String::as_str);
        return Err(TransformError::InvalidSpec {
            message: format!(
                "lossy conversion from {} to {} refused without allow_lossy=true ({} dropped cell(s)): {reason}",
                preview.source_kind.label(),
                preview.target_kind.label(),
                preview.dropped_cells
            ),
        });
    }
    Ok((converted, preview))
}

fn build_converted_datasheet(sheet: &DataSheet, target: TargetArchetypeKind) -> Result<(DataSheet, ConversionPreview), TransformError> {
    let source_kind = sheet.kind();
    if source_kind == target.as_table_kind() {
        return Ok(build_identity_result(sheet, target));
    }

    let tracked = collect_tracked_source_coords(&sheet.exclusion_notes, &sheet.plate_well_origins);
    let mut acc = ConversionAcc::new(&tracked);
    let archetype = match (&sheet.archetype, target) {
        (TableArchetype::Column(col), TargetArchetypeKind::Grouped) => convert_column_to_grouped(col, &mut acc)?,
        (TableArchetype::Grouped(grp), TargetArchetypeKind::Column) => convert_grouped_to_column(grp, &mut acc)?,
        (TableArchetype::Column(col), TargetArchetypeKind::Xy) => convert_column_to_xy(col, &mut acc)?,
        (TableArchetype::Xy(xy), TargetArchetypeKind::Column) => convert_xy_to_column(xy, &mut acc)?,
        (TableArchetype::Grouped(grp), TargetArchetypeKind::MultipleVariables) => convert_grouped_to_mv(grp, &mut acc)?,
        (TableArchetype::MultipleVariables(mv), TargetArchetypeKind::Grouped) => convert_mv_to_grouped(mv, &mut acc)?,
        (TableArchetype::Xy(xy), TargetArchetypeKind::MultipleVariables) => convert_xy_to_mv(xy, &mut acc)?,
        (TableArchetype::MultipleVariables(mv), TargetArchetypeKind::Xy) => convert_mv_to_xy(mv, &mut acc)?,
        (TableArchetype::Column(col), TargetArchetypeKind::MultipleVariables) => convert_column_to_mv(col, &mut acc)?,
        (TableArchetype::MultipleVariables(mv), TargetArchetypeKind::Column) => convert_mv_to_column(mv, &mut acc)?,
        (TableArchetype::Grouped(grp), TargetArchetypeKind::Xy) => convert_grouped_to_xy(grp, &mut acc)?,
        (TableArchetype::Xy(xy), TargetArchetypeKind::Grouped) => convert_xy_to_grouped(xy, &mut acc)?,
        (TableArchetype::Column(col), TargetArchetypeKind::Contingency) => convert_column_to_contingency(col, &mut acc)?,
        (TableArchetype::Grouped(grp), TargetArchetypeKind::Contingency) => convert_grouped_to_contingency(grp, &mut acc)?,
        (TableArchetype::Xy(xy), TargetArchetypeKind::Contingency) => convert_xy_to_contingency(xy, &mut acc)?,
        (TableArchetype::MultipleVariables(mv), TargetArchetypeKind::Contingency) => convert_mv_to_contingency(mv, &mut acc)?,
        _ => return Err(TransformError::IncompatibleTable { operation: "convert_datasheet_archetype", kind: source_kind }),
    };

    assemble_datasheet(sheet, target, archetype, acc)
}

fn build_identity_result(sheet: &DataSheet, target: TargetArchetypeKind) -> (DataSheet, ConversionPreview) {
    let preview = ConversionPreview {
        source_kind: sheet.kind(),
        target_kind: target,
        preserved_cells: count_archetype_cells(&sheet.archetype, is_occupied),
        dropped_cells: 0,
        preserved_exclusions: count_archetype_cells(&sheet.archetype, |c| c.excluded),
        warnings: Vec::new(),
        lossy: false,
    };
    (sheet.clone(), preview)
}

fn assemble_datasheet(
    source: &DataSheet,
    target: TargetArchetypeKind,
    archetype: TableArchetype,
    mut acc: ConversionAcc<'_>,
) -> Result<(DataSheet, ConversionPreview), TransformError> {
    let mut out = DataSheet::new(source.id.clone(), source.title.clone(), archetype)?;
    out.frozen = source.frozen;
    out.info_sheet_id = source.info_sheet_id.clone();
    out.floating_notes = source.floating_notes.clone();
    out.color_tag = source.color_tag;

    let mut dropped_notes = 0_usize;
    for note in &source.exclusion_notes {
        if let Some(&new_coord) = acc.coord_map.get(&note.coord) {
            out.exclusion_notes.push(CellExclusionNote {
                coord: new_coord,
                reason_tag: note.reason_tag.clone(),
                note: note.note.clone(),
                timestamp_utc: note.timestamp_utc.clone(),
            });
        } else {
            dropped_notes += 1;
            acc.warn(format!(
                "Exclusion note at (row={}, col={}, subcol={}) could not be remapped to target data cells",
                note.coord.row, note.coord.col, note.coord.subcol
            ));
        }
    }
    out.exclusion_notes.sort_by_key(|n| n.coord);
    if !source.linked_regions.is_empty() {
        acc.warn(format!(
            "{} live linked data region(s) are not automatically remapped by archetype conversion and must be re-attached or detached by the caller",
            source.linked_regions.len()
        ));
    }

    for origin in &source.plate_well_origins {
        if let Some(&new_coord) = acc.coord_map.get(&origin.coord) {
            out.plate_well_origins.push(PlateCellOrigin { coord: new_coord, well: origin.well.clone() });
        }
    }
    out.plate_well_origins.sort_by_key(|o| o.coord);
    out.plate_well_origins.dedup_by_key(|o| o.coord);
    out.prune_stale_plate_well_origins();

    let preserved_exclusions = count_archetype_cells(&out.archetype, |c| c.excluded);
    let lossy = acc.dropped > 0 || dropped_notes > 0 || acc.schema_lossy;
    let preview = ConversionPreview {
        source_kind: source.kind(),
        target_kind: target,
        preserved_cells: acc.preserved,
        dropped_cells: acc.dropped,
        preserved_exclusions,
        warnings: acc.warnings,
        lossy,
    };
    Ok((out, preview))
}

#[cfg(test)]
#[path = "../archetype_convert_tests.rs"]
mod conversion_tests;
