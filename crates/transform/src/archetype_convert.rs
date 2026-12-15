//! Non-destructive table archetype preview and conversion (`QOL-1`).
//!
//! Supports lossless and lossy-guarded projections among `Column`, `Grouped`, `Xy`,
//! `MultipleVariables`, and `Contingency` (as a target) tables while preserving sheet metadata,
//! cell `excluded` masks, and remapping [`CellExclusionNote`] coordinates to their new [`CellCoord`]
//! positions.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use curvebook_doc::{
    Cell, CellCoord, CellExclusionNote, CellValue, ColumnDesignHint, ColumnTable, ContingencyTable, DataSetColumn, DataSheet, GroupedTable,
    MAX_DATA_SETS, MAX_ROWS, MultipleVariablesTable, PlateCellOrigin, SequenceProgression, SubcolumnMode, TableArchetype, TableKind, VariableColumn,
    VariableRole, VariableSource, XColumnMode, XyTable, default_column_label, validate_data_sets, validate_rows, validate_subcolumns, validate_title,
};

use curvebook_math::normalize_zero;

use crate::error::TransformError;
use crate::import::validate_cell_budget;
use crate::mv_pivot::{CoordFilter, GroupedSubcolAlign, MvPivotOptions, MvPivotOutput, MvPivotPlan, execute_mv_pivot_filtered};
use crate::sheet_helpers::{
    collect_tracked_source_coords, count_mv_row_occupied, is_occupied, mv_cell_level_token, mv_row_count, non_empty_or, parse_numeric_row_spacing,
    set_dataset_cell, set_mv_cell, set_x_cell, validate_title_slice,
};

/// Target table archetype supported by non-destructive table conversion (`QOL-1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TargetArchetypeKind {
    /// Convert into a one-factor [`ColumnTable`].
    Column,
    /// Convert into a two-factor [`GroupedTable`] with raw replicate subcolumns.
    Grouped,
    /// Convert into a continuous *X* vs *Y* [`XyTable`].
    Xy,
    /// Convert into a tidy observational [`MultipleVariablesTable`].
    MultipleVariables,
    /// Convert into an `R × C` non-negative integer count [`ContingencyTable`].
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

type SlottedBucketMap<T> = BTreeMap<(usize, usize), Vec<(usize, usize, T)>>;

struct ConversionAcc<'a> {
    tracked: &'a HashSet<CellCoord>,
    coord_map: BTreeMap<CellCoord, CellCoord>,
    preserved: usize,
    dropped: usize,
    warnings: Vec<String>,
    schema_lossy: bool,
}

impl<'a> ConversionAcc<'a> {
    fn new(tracked: &'a HashSet<CellCoord>) -> Self {
        Self { tracked, coord_map: BTreeMap::new(), preserved: 0, dropped: 0, warnings: Vec::new(), schema_lossy: false }
    }

    fn record_preserved(&mut self, cell: &Cell) {
        if is_occupied(cell) {
            self.preserved += 1;
        }
    }

    fn record_dropped(&mut self, cell: &Cell) {
        if is_occupied(cell) {
            self.dropped += 1;
        }
    }

    fn drop_cells(&mut self, count: usize) {
        if count > 0 {
            self.dropped += count;
            self.schema_lossy = true;
        }
    }

    fn drop_mv_columns(&mut self, mv: &MultipleVariablesTable, cols: impl IntoIterator<Item = usize>, rows: usize) -> bool {
        let mut any = false;
        for col in cols {
            if let Some(var) = mv.variables.get(col) {
                self.dropped += count_var_occupied(var, rows);
                self.schema_lossy = true;
                any = true;
            }
        }
        any
    }

    fn warn(&mut self, msg: impl Into<String>) {
        self.warnings.push(msg.into());
    }

    fn warn_lossy(&mut self, msg: impl Into<String>) {
        self.schema_lossy = true;
        self.warnings.push(msg.into());
    }

    fn map_coord(&mut self, src: CellCoord, dst: CellCoord) {
        if !self.tracked.is_empty() && self.tracked.contains(&src) {
            self.coord_map.insert(src, dst);
        }
    }
}

/// Shared dataset/subcolumn copier and unpacker keeping `CellCoord` remapping and
/// occupied/dropped cell accounting consistent across all pairwise converters.
struct DataSetSubcolumnUnpacker<'a, 't> {
    acc: &'a mut ConversionAcc<'t>,
    rows: usize,
}

impl<'a, 't> DataSetSubcolumnUnpacker<'a, 't> {
    const fn new(acc: &'a mut ConversionAcc<'t>, rows: usize) -> Self {
        Self { acc, rows }
    }

    fn copy_direct(&mut self, src: &[DataSetColumn], dst: &mut [DataSetColumn], src_col_offset: usize, dst_col_offset: usize, subs: usize) {
        for (i, src_ds) in src.iter().enumerate() {
            let src_c = src_col_offset + i;
            let dst_c = dst_col_offset + i;
            if let Some(dst_ds) = dst.get_mut(dst_c) {
                dst_ds.title = src_ds.title.clone();
                dst_ds.display_decimals = src_ds.display_decimals;
            }
            for (r, row_cells) in src_ds.cells.iter().enumerate().take(self.rows) {
                for s in 0..subs {
                    if let Some(cell) = row_cells.get(s) {
                        set_dataset_cell(dst, dst_c, r, s, cell.clone());
                        self.acc.map_coord(CellCoord::new(r, src_c, s), CellCoord::new(r, dst_c, s));
                        self.acc.record_preserved(cell);
                    }
                }
            }
        }
    }

    fn copy_primary_only(&mut self, src: &[DataSetColumn], dst: &mut [DataSetColumn], dst_col_offset: usize) -> bool {
        let mut had_extra_subcols = false;
        for (c, src_ds) in src.iter().enumerate() {
            let dst_c = dst_col_offset + c;
            if let Some(dst_ds) = dst.get_mut(dst_c) {
                dst_ds.title = src_ds.title.clone();
                dst_ds.display_decimals = src_ds.display_decimals;
            }
            for (r, row_cells) in src_ds.cells.iter().enumerate().take(self.rows) {
                for (s, cell) in row_cells.iter().enumerate() {
                    if s == 0 {
                        set_dataset_cell(dst, dst_c, r, 0, cell.clone());
                        self.acc.map_coord(CellCoord::new(r, c, 0), CellCoord::new(r, dst_c, 0));
                        self.acc.record_preserved(cell);
                    } else {
                        had_extra_subcols = true;
                        self.acc.record_dropped(cell);
                    }
                }
            }
        }
        had_extra_subcols
    }

    fn unpack_to_mv(&mut self, src: &[DataSetColumn], mv: &mut MultipleVariablesTable, dst_col_offset: usize, subs: usize) {
        for (c, src_ds) in src.iter().enumerate() {
            for s in 0..subs {
                let dst_c = dst_col_offset + c * subs + s;
                if let Some(var) = mv.variables.get_mut(dst_c) {
                    var.display_decimals = src_ds.display_decimals;
                }
                for (r, row_cells) in src_ds.cells.iter().enumerate().take(self.rows) {
                    if let Some(cell) = row_cells.get(s) {
                        set_mv_cell(mv, dst_c, r, cell.clone());
                        self.acc.map_coord(CellCoord::new(r, c, s), CellCoord::new(r, dst_c, 0));
                        self.acc.record_preserved(cell);
                    }
                }
            }
        }
    }

    fn copy_mv_vars_to_datasets(&mut self, mv: &MultipleVariablesTable, src_indices: &[usize], dst: &mut [DataSetColumn]) {
        for (dst_c, &src_c) in src_indices.iter().enumerate() {
            let Some(var) = mv.variables.get(src_c) else { continue };
            if let Some(dst_ds) = dst.get_mut(dst_c) {
                dst_ds.title = var.title.clone();
                dst_ds.display_decimals = var.display_decimals;
            }
            if matches!(var.source, VariableSource::Calculated { .. }) {
                self.acc.warn(format!("Calculated variable `{}` evaluated/frozen to static cells", var.title));
            }
            for (r, cell) in var.cells.iter().enumerate().take(self.rows) {
                set_dataset_cell(dst, dst_c, r, 0, cell.clone());
                self.acc.map_coord(CellCoord::new(r, src_c, 0), CellCoord::new(r, dst_c, 0));
                self.acc.record_preserved(cell);
            }
        }
    }
}

#[derive(Default)]
struct LevelInterner {
    levels: Vec<String>,
    index: BTreeMap<String, usize>,
}

impl LevelInterner {
    fn intern(&mut self, token: String) -> usize {
        if let Some(&idx) = self.index.get(&token) {
            idx
        } else {
            let idx = self.levels.len();
            self.index.insert(token.clone(), idx);
            self.levels.push(token);
            idx
        }
    }

    fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    fn into_levels(self) -> Vec<String> {
        self.levels
    }
}

struct MvPartition {
    rows: usize,
    cat_cols: Vec<usize>,
    label_cols: Vec<usize>,
    num_cols: Vec<usize>,
}

impl MvPartition {
    fn from_table(mv: &MultipleVariablesTable) -> Result<Self, TransformError> {
        if mv.variables.is_empty() {
            return Err(TransformError::InvalidInput { message: String::from("MultipleVariables table has no variables") });
        }
        let rows = mv_row_count(mv);
        let mut cat_cols = Vec::new();
        let mut label_cols = Vec::new();
        let mut num_cols = Vec::new();
        for (i, var) in mv.variables.iter().enumerate() {
            if var.role == VariableRole::Categorical {
                cat_cols.push(i);
            } else if var.role == VariableRole::Label {
                label_cols.push(i);
            } else if var.role_inferred && var.cells.iter().any(|c| !c.is_empty() && matches!(c.value, CellValue::Text(_))) {
                cat_cols.push(i);
            } else {
                num_cols.push(i);
            }
        }
        Ok(Self { rows, cat_cols, label_cols, num_cols })
    }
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

fn count_archetype_cells(arch: &TableArchetype, pred: impl Fn(&Cell) -> bool) -> usize {
    let count_grid = |grid: &[Vec<Cell>]| -> usize { grid.iter().map(|row| row.iter().filter(|c| pred(c)).count()).sum() };
    let count_ds = |cols: &[DataSetColumn]| -> usize { cols.iter().map(|ds| count_grid(&ds.cells)).sum() };
    match arch {
        TableArchetype::Xy(t) => count_ds(&t.data_sets) + count_grid(&t.x_cells),
        TableArchetype::Column(t) => count_ds(&t.data_sets),
        TableArchetype::Grouped(t) => count_ds(&t.data_sets),
        TableArchetype::Contingency(t) => count_ds(&t.data_sets),
        TableArchetype::Survival(t) => t.times.iter().filter(|c| pred(c)).count() + count_ds(&t.cohorts),
        TableArchetype::PartsOfWhole(t) => count_ds(&t.data_sets),
        TableArchetype::MultipleVariables(mv) => mv.variables.iter().map(|v| v.cells.iter().filter(|c| pred(c)).count()).sum(),
        TableArchetype::Nested(t) => t.groups.iter().map(|g| count_grid(&g.cells)).sum(),
    }
}

fn column_row_count(cols: &[DataSetColumn], row_titles_len: usize) -> usize {
    cols.iter().map(DataSetColumn::row_count).max().unwrap_or(row_titles_len).max(row_titles_len)
}

fn has_non_empty_title(titles: &[String]) -> bool {
    titles.iter().any(|s| !s.trim().is_empty())
}

fn require_non_empty_datasets(data_sets: &[DataSetColumn], msg: &str) -> Result<(), TransformError> {
    if data_sets.is_empty() {
        return Err(TransformError::InvalidInput { message: msg.to_owned() });
    }
    Ok(())
}

// ============================================================================
// Column <-> Grouped
// ============================================================================

fn convert_column_to_grouped(col: &ColumnTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&col.data_sets, "Column table has no data columns")?;
    let rows = column_row_count(&col.data_sets, col.row_titles.len());
    let target_mode = if col.subcolumn_mode == SubcolumnMode::Single { SubcolumnMode::RawReplicates(1) } else { col.subcolumn_mode };
    let mut grouped = GroupedTable::new(target_mode, col.data_sets.len(), rows)?;
    grouped.row_titles = resized_titles(&col.row_titles, rows);

    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&col.data_sets, &mut grouped.data_sets, 0, 0, target_mode.subcolumn_count());
    if col.design_hint == ColumnDesignHint::UnpairedReplicates {
        acc.warn("Unpaired Column rows mapped 1:1 to Grouped row levels");
    }
    Ok(TableArchetype::Grouped(grouped))
}

fn warn_grouped_metadata_loss(grp: &GroupedTable, include_row_spacing: bool, target_label: &str, acc: &mut ConversionAcc) {
    let loses_three_way = grp.three_way_grouping.is_some();
    let loses_spacing = include_row_spacing && grp.row_numeric_spacing.is_some();
    match (loses_three_way, loses_spacing) {
        (true, true) => acc.warn_lossy(format!(
            "Grouped three-way column grouping and numeric row spacing cannot be represented in {target_label} tables and will be discarded"
        )),
        (true, false) => {
            acc.warn_lossy(format!("Grouped three-way column grouping cannot be represented in {target_label} tables and will be discarded"))
        }
        (false, true) => acc.warn_lossy(format!("Grouped numeric row spacing cannot be represented in {target_label} tables and will be discarded")),
        (false, false) => {}
    }
}

fn convert_grouped_to_column(grp: &GroupedTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&grp.data_sets, "Grouped table has no data columns")?;
    let cols = grp.data_sets.len();
    let rows = column_row_count(&grp.data_sets, grp.row_titles.len());

    match grp.subcolumn_mode {
        SubcolumnMode::Single | SubcolumnMode::RawReplicates(1) => {
            let hint =
                if has_non_empty_title(&grp.row_titles) { ColumnDesignHint::PairedRepeatedMeasures } else { ColumnDesignHint::UnpairedReplicates };
            let out = copy_grouped_direct_to_column(grp, hint, SubcolumnMode::Single, rows, acc)?;
            warn_grouped_metadata_loss(grp, true, "Column", acc);
            Ok(TableArchetype::Column(out))
        }
        SubcolumnMode::RawReplicates(n) => convert_grouped_multi_rep_to_column(grp, cols, rows, n, acc),
        SubcolumnMode::MeanSdN
        | SubcolumnMode::MeanSemN
        | SubcolumnMode::MeanCvN
        | SubcolumnMode::MeanSd
        | SubcolumnMode::MeanSem
        | SubcolumnMode::MeanLowHigh
        | SubcolumnMode::UpperLowerLimits
        | SubcolumnMode::MedianIqr => {
            let out = copy_grouped_direct_to_column(grp, ColumnDesignHint::PrecomputedError, grp.subcolumn_mode, rows, acc)?;
            warn_grouped_metadata_loss(grp, true, "Column", acc);
            Ok(TableArchetype::Column(out))
        }
    }
}

fn copy_grouped_direct_to_column(
    grp: &GroupedTable,
    hint: ColumnDesignHint,
    mode: SubcolumnMode,
    rows: usize,
    acc: &mut ConversionAcc,
) -> Result<ColumnTable, TransformError> {
    let mut out = ColumnTable::new_with_subcolumns(hint, mode, grp.data_sets.len(), rows)?;
    out.row_titles = resized_titles(&grp.row_titles, rows);
    out.row_titles_expanded = has_non_empty_title(&out.row_titles);
    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&grp.data_sets, &mut out.data_sets, 0, 0, mode.subcolumn_count());
    Ok(out)
}

fn build_grouped_truncated_column(
    grp: &GroupedTable,
    rows: usize,
    warning: String,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let mut out = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, grp.data_sets.len(), rows)?;
    out.row_titles = resized_titles(&grp.row_titles, rows);
    DataSetSubcolumnUnpacker::new(acc, rows).copy_primary_only(&grp.data_sets, &mut out.data_sets, 0);
    acc.warn_lossy(warning);
    warn_grouped_metadata_loss(grp, true, "Column", acc);
    Ok(TableArchetype::Column(out))
}

fn convert_grouped_multi_rep_to_column(
    grp: &GroupedTable,
    cols: usize,
    rows: usize,
    n: usize,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    if rows <= 1 {
        let mut out = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, cols, n)?;
        for (c, src_ds) in grp.data_sets.iter().enumerate() {
            if let Some(dst_ds) = out.data_sets.get_mut(c) {
                dst_ds.title = src_ds.title.clone();
                dst_ds.display_decimals = src_ds.display_decimals;
            }
            if let Some(row_cells) = src_ds.cells.first() {
                stack_replicates_into_column(&mut out.data_sets, row_cells, c, (0, c), n, acc);
            }
        }
        acc.warn("Grouped replicate subcolumns stacked vertically down Column rows");
        warn_grouped_metadata_loss(grp, true, "Column", acc);
        return Ok(TableArchetype::Column(out));
    }

    if let Some(total_cols) = cols.checked_mul(rows)
        && total_cols <= MAX_DATA_SETS
    {
        let mut expanded_titles = Vec::with_capacity(total_cols);
        for src_ds in &grp.data_sets {
            for r in 0..rows {
                let row_lbl = grp.row_titles.get(r).map(|s| s.trim()).filter(|s| !s.is_empty());
                let title = match row_lbl {
                    Some(lbl) => format!("{} - {lbl}", src_ds.title),
                    None => format!("{} - Row {}", src_ds.title, r + 1),
                };
                validate_title(&title)?;
                expanded_titles.push(title);
            }
        }
        let mut out = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, total_cols, n)?;
        for (c, src_ds) in grp.data_sets.iter().enumerate() {
            for r in 0..rows {
                let dst_col = c * rows + r;
                if let Some(dst_ds) = out.data_sets.get_mut(dst_col) {
                    if let Some(title) = expanded_titles.get(dst_col) {
                        dst_ds.title = title.clone();
                    }
                    dst_ds.display_decimals = src_ds.display_decimals;
                }
                if let Some(row_cells) = src_ds.cells.get(r) {
                    stack_replicates_into_column(&mut out.data_sets, row_cells, dst_col, (r, c), n, acc);
                }
            }
        }
        acc.warn("Grouped (Row x Column) cells expanded into Column groups with stacked replicates");
        warn_grouped_metadata_loss(grp, true, "Column", acc);
        return Ok(TableArchetype::Column(out));
    }

    // Exceeds MAX_DATA_SETS if expanded; fall back to keeping subcolumn 0 only (lossy).
    build_grouped_truncated_column(grp, rows, format!("Expanded column count exceeds {MAX_DATA_SETS}; truncated replicate subcolumns beyond Y1"), acc)
}

fn stack_replicates_into_column(
    dst: &mut [DataSetColumn],
    row_cells: &[Cell],
    dst_col: usize,
    src_rc: (usize, usize),
    n: usize,
    acc: &mut ConversionAcc,
) {
    let (src_r, src_c) = src_rc;
    for s in 0..n {
        if let Some(cell) = row_cells.get(s) {
            set_dataset_cell(dst, dst_col, s, 0, cell.clone());
            acc.map_coord(CellCoord::new(src_r, src_c, s), CellCoord::new(s, dst_col, 0));
            acc.record_preserved(cell);
        }
    }
}

// ============================================================================
// Column <-> XY
// ============================================================================

fn convert_column_to_xy(col: &ColumnTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&col.data_sets, "Column table has no data columns")?;
    let cols = col.data_sets.len();
    let rows = column_row_count(&col.data_sets, col.row_titles.len());
    let subs = col.subcolumn_mode.subcolumn_count();

    if cols == 1 {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, col.subcolumn_mode, 1, rows)?;
        xy.row_titles = resized_titles(&col.row_titles, rows);
        xy.row_titles_expanded = col.row_titles_expanded;
        populate_generated_or_titled_x(&mut xy, &col.row_titles, rows);
        DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(col.data_sets.get(..1).unwrap_or_default(), &mut xy.data_sets, 0, 0, subs);
        acc.warn("Single Column series mapped to Y with sequential/parsed X coordinates");
        return Ok(TableArchetype::Xy(xy));
    }

    let Some((first_ds, rest_ds)) = col.data_sets.split_first() else {
        return Err(TransformError::InvalidSpec { message: String::from("Column table has no data columns") });
    };
    let x_mode = XColumnMode::Numbers { subcolumn_mode: col.subcolumn_mode };
    let mut xy = XyTable::new_with_x_mode(x_mode, col.subcolumn_mode, cols - 1, rows)?;
    xy.x_title = first_ds.title.clone();
    xy.x_display_decimals = first_ds.display_decimals;
    xy.row_titles = resized_titles(&col.row_titles, rows);
    xy.row_titles_expanded = col.row_titles_expanded;

    let mut text_in_x = 0_usize;
    for (r, row_cells) in first_ds.cells.iter().enumerate().take(rows) {
        for s in 0..subs {
            if let Some(cell) = row_cells.get(s) {
                match &cell.value {
                    CellValue::Text(txt) if !txt.trim().is_empty() => {
                        text_in_x += 1;
                        acc.dropped += 1;
                        set_x_cell(&mut xy, r, s, Cell { value: CellValue::Empty, excluded: cell.excluded });
                    }
                    _ => {
                        set_x_cell(&mut xy, r, s, cell.clone());
                        acc.record_preserved(cell);
                    }
                }
            }
        }
    }
    if text_in_x > 0 {
        acc.warn_lossy(format!("Column 0 contains {text_in_x} non-numeric text cell(s) incompatible with numeric XY X coordinates"));
    }

    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(rest_ds, &mut xy.data_sets, 1, 0, subs);
    Ok(TableArchetype::Xy(xy))
}

fn populate_generated_or_titled_x(xy: &mut XyTable, row_titles: &[String], rows: usize) {
    let parsed: Vec<Option<f64>> =
        (0..rows).map(|r| row_titles.get(r).and_then(|s| s.trim().parse::<f64>().ok()).filter(|v| v.is_finite())).collect();
    let all_numeric = has_non_empty_title(row_titles)
        && row_titles.iter().enumerate().all(|(r, s)| s.trim().is_empty() || parsed.get(r).copied().flatten().is_some());
    for (r, row_x) in xy.x_cells.iter_mut().enumerate().take(rows) {
        if let Some(slot) = row_x.first_mut() {
            if all_numeric {
                *slot = parsed.get(r).copied().flatten().map_or_else(Cell::empty, Cell::number);
            } else {
                #[allow(clippy::cast_precision_loss)]
                {
                    *slot = Cell::number((r + 1) as f64);
                }
            }
        }
    }
}

fn convert_xy_to_column(xy: &XyTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&xy.data_sets, "XY table has no Y data columns")?;
    let rows = xy_row_count(xy);
    let y_cols = xy.data_sets.len();

    if let SubcolumnMode::RawReplicates(n) = xy.y_subcolumn_mode
        && n >= 2
    {
        return convert_xy_replicates_to_column(xy, rows, y_cols, n, acc);
    }
    if xy.y_subcolumn_mode.is_pre_summarized() {
        return convert_xy_parametric_to_column(xy, rows, y_cols, acc);
    }

    acc.schema_lossy |= xy.x_mode.subcolumn_count() > 1;
    let mut col = init_xy_to_column_table(xy, 1 + y_cols, rows, acc)?;
    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&xy.data_sets, &mut col.data_sets, 0, 1, 1);
    Ok(TableArchetype::Column(col))
}

fn init_xy_to_column_table(xy: &XyTable, total_cols: usize, rows: usize, acc: &mut ConversionAcc) -> Result<ColumnTable, TransformError> {
    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PairedRepeatedMeasures, SubcolumnMode::Single, total_cols, rows)?;
    col.row_titles = resized_titles(&xy.row_titles, rows);
    col.row_titles_expanded = xy.row_titles_expanded;
    if let Some(first_ds) = col.data_sets.first_mut() {
        first_ds.title = xy.x_title.clone();
        first_ds.display_decimals = xy.x_display_decimals;
    }
    copy_xy_x_into_column0(xy, &mut col, rows, acc);
    Ok(col)
}

fn convert_xy_replicates_to_column(
    xy: &XyTable,
    rows: usize,
    y_cols: usize,
    n: usize,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let needed = y_cols.checked_mul(n).and_then(|v| v.checked_add(1));
    if needed.is_none_or(|tot| tot > MAX_DATA_SETS) {
        return convert_xy_lossy_single_column(xy, rows, y_cols, acc);
    }
    let mut expanded_titles = Vec::with_capacity(y_cols * n);
    for src_ds in &xy.data_sets {
        for s in 0..n {
            let title = format!("{} (Y{})", src_ds.title, s + 1);
            validate_title(&title)?;
            expanded_titles.push(title);
        }
    }

    acc.schema_lossy |= xy.x_mode.subcolumn_count() > 1;
    acc.warn("XY replicate subcolumns expanded into individual Column columns");
    let mut col = init_xy_to_column_table(xy, 1 + y_cols * n, rows, acc)?;

    for (c, src_ds) in xy.data_sets.iter().enumerate() {
        for s in 0..n {
            let title_idx = c * n + s;
            let dst_c = 1 + title_idx;
            if let Some(title) = expanded_titles.get(title_idx)
                && let Some(dst_ds) = col.data_sets.get_mut(dst_c)
            {
                dst_ds.title = title.clone();
            }
            for (r, row_cells) in src_ds.cells.iter().enumerate().take(rows) {
                if let Some(cell) = row_cells.get(s) {
                    set_dataset_cell(&mut col.data_sets, dst_c, r, 0, cell.clone());
                    acc.map_coord(CellCoord::new(r, c, s), CellCoord::new(r, dst_c, 0));
                    acc.record_preserved(cell);
                }
            }
        }
    }

    Ok(TableArchetype::Column(col))
}

fn convert_xy_parametric_to_column(xy: &XyTable, rows: usize, y_cols: usize, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let y_subs = xy.y_subcolumn_mode.subcolumn_count();

    if let XColumnMode::Numbers { subcolumn_mode } = &xy.x_mode
        && *subcolumn_mode == xy.y_subcolumn_mode
    {
        let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, xy.y_subcolumn_mode, 1 + y_cols, rows)?;
        col.row_titles = resized_titles(&xy.row_titles, rows);
        col.row_titles_expanded = xy.row_titles_expanded;
        if let Some(first_ds) = col.data_sets.first_mut() {
            first_ds.title = xy.x_title.clone();
            first_ds.display_decimals = xy.x_display_decimals;
        }

        for (r, x_row) in xy.x_cells.iter().enumerate().take(rows) {
            for s in 0..y_subs {
                if let Some(cell) = x_row.get(s) {
                    set_dataset_cell(&mut col.data_sets, 0, r, s, cell.clone());
                    acc.record_preserved(cell);
                }
            }
        }
        DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&xy.data_sets, &mut col.data_sets, 0, 1, y_subs);
        return Ok(TableArchetype::Column(col));
    }

    // X does not carry matching (Mean, Spread, N) subcolumns: place only Y arms in PrecomputedError
    // columns and promote active X coordinates into row_titles so column analyses never fail with
    // MissingSpread on a half-populated X column.
    let xy_rows = build_xy_row_titles(xy, rows)?;
    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        let excluded_gen_x = count_excluded_generated_x(xy, rows);
        if excluded_gen_x > 0 {
            acc.drop_cells(excluded_gen_x);
            acc.warn_lossy(format!("Dropped {excluded_gen_x} excluded generated X value(s) unsupported by Column row titles"));
        }
    } else {
        for (r, x_val) in xy_rows.spacing.iter().enumerate() {
            let has_explicit = xy.row_titles.get(r).is_some_and(|s| !s.trim().is_empty());
            let skip_first = !has_explicit && x_val.is_some();
            if let Some(row) = xy.x_cells.get(r) {
                acc.dropped += row.iter().skip(usize::from(skip_first)).filter(|c| is_occupied(c)).count();
            }
        }
    }

    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, xy.y_subcolumn_mode, y_cols, rows)?;
    col.row_titles_expanded = has_non_empty_title(&xy_rows.titles);
    col.row_titles = xy_rows.titles;
    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&xy.data_sets, &mut col.data_sets, 0, 0, y_subs);
    acc.warn_lossy("XY X values moved to Column row titles (numeric X spacing dropped to preserve valid PrecomputedError Y columns)");
    Ok(TableArchetype::Column(col))
}

fn convert_xy_lossy_single_column(xy: &XyTable, rows: usize, y_cols: usize, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    acc.warn_lossy(format!(
        "Expanded column count for {:?} exceeds {MAX_DATA_SETS}; subcolumns beyond subcolumn 0 will be dropped",
        xy.y_subcolumn_mode
    ));
    let mut col = init_xy_to_column_table(xy, 1 + y_cols, rows, acc)?;
    DataSetSubcolumnUnpacker::new(acc, rows).copy_primary_only(&xy.data_sets, &mut col.data_sets, 1);
    Ok(TableArchetype::Column(col))
}

fn copy_xy_x_into_column0(xy: &XyTable, col: &mut ColumnTable, rows: usize, acc: &mut ConversionAcc) {
    match &xy.x_mode {
        XColumnMode::GeneratedSequence { .. } => {
            for r in 0..rows {
                set_dataset_cell(&mut col.data_sets, 0, r, 0, xy_materialized_x_cell(xy, r));
            }
            acc.warn("Generated X sequence materialized into static Column 0 values");
        }
        XColumnMode::DateOrElapsedTime { .. } | XColumnMode::Numbers { .. } => {
            let mut dropped_x_subs = 0_usize;
            for (r, x_row) in xy.x_cells.iter().enumerate().take(rows) {
                for (s, cell) in x_row.iter().enumerate() {
                    if s == 0 {
                        set_dataset_cell(&mut col.data_sets, 0, r, 0, cell.clone());
                        acc.record_preserved(cell);
                    } else if is_occupied(cell) {
                        acc.dropped += 1;
                        dropped_x_subs += 1;
                    }
                }
            }
            if dropped_x_subs > 0 {
                acc.warn(format!("Dropped {dropped_x_subs} X error subcolumn cell(s) unsupported by Column tables"));
            }
        }
    }
}

// ============================================================================
// Grouped <-> MultipleVariables
// ============================================================================

fn convert_grouped_to_mv(grp: &GroupedTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&grp.data_sets, "Grouped table has no data columns")?;
    let rows = column_row_count(&grp.data_sets, grp.row_titles.len());
    let row_title = non_empty_or(&grp.row_factor_title, "Row Factor");
    let col_title = non_empty_or(&grp.column_factor_title, "Column Factor");

    match grp.subcolumn_mode {
        SubcolumnMode::RawReplicates(n) => convert_grouped_reps_to_mv(grp, rows, n, row_title, col_title, acc),
        _ => convert_grouped_summary_to_mv(grp, rows, row_title, col_title, acc),
    }
}

fn init_grouped_factor_mv(
    out_rows: usize,
    row_title: String,
    col_title: String,
    extra_titles: Vec<String>,
    budget_context: &'static str,
) -> Result<MultipleVariablesTable, TransformError> {
    let var_count = 2 + extra_titles.len();
    validate_rows(out_rows)?;
    validate_cell_budget(out_rows, var_count, 1, 0, budget_context)?;
    let mut mv = MultipleVariablesTable::new(var_count, out_rows)?;
    if let [v0, v1, rest @ ..] = mv.variables.as_mut_slice() {
        v0.title = row_title;
        v0.lock_role(VariableRole::Categorical);
        v1.title = col_title;
        v1.lock_role(VariableRole::Categorical);
        for (var, title) in rest.iter_mut().zip(extra_titles) {
            var.title = title;
        }
    }
    Ok(mv)
}

fn finalize_grouped_mv(mv: &mut MultipleVariablesTable) {
    mv.row_titles_expanded = has_non_empty_title(&mv.row_titles);
    for var in mv.variables.iter_mut().skip(2) {
        var.refresh_inferred_role();
    }
}

fn resolve_stacked_display_decimals(data_sets: &[DataSetColumn], rows: usize, subcols: usize, acc: &mut ConversionAcc) -> Option<u8> {
    let mut populated_decimals = BTreeSet::new();
    for ds in data_sets {
        let populated = (0..rows).any(|r| ds.cells.get(r).is_some_and(|rc| rc.iter().take(subcols).any(is_occupied)));
        if populated {
            populated_decimals.insert(ds.display_decimals);
        }
    }
    let distinct = if populated_decimals.is_empty() {
        data_sets.iter().map(|ds| ds.display_decimals).collect::<BTreeSet<Option<u8>>>()
    } else {
        populated_decimals
    };
    if distinct.len() == 1 {
        distinct.into_iter().next().flatten()
    } else if distinct.len() > 1 {
        acc.warn_lossy("Multiple column display_decimals settings cannot be preserved in a single stacked Value variable");
        None
    } else {
        None
    }
}

fn convert_grouped_reps_to_mv(
    grp: &GroupedTable,
    rows: usize,
    n: usize,
    row_title: String,
    col_title: String,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let mut out_rows = 0_usize;
    for r in 0..rows {
        for ds in &grp.data_sets {
            if let Some(row_cells) = ds.cells.get(r)
                && row_cells.iter().take(n).any(is_occupied)
            {
                let add = if n == 1 { usize::from(row_cells.first().is_some_and(is_occupied)) } else { n };
                out_rows = out_rows
                    .checked_add(add)
                    .ok_or_else(|| TransformError::InvalidSpec { message: String::from("Grouped-to-MultipleVariables row count overflows") })?;
                if out_rows > MAX_ROWS {
                    validate_rows(out_rows)?;
                }
            }
        }
    }

    let extra_titles = if n > 1 { vec![String::from("Replicate"), String::from("Value")] } else { vec![String::from("Value")] };
    let val_col_idx = 1 + extra_titles.len();
    let mut mv = init_grouped_factor_mv(out_rows, row_title, col_title, extra_titles, "Grouped-to-MultipleVariables replicate reshape")?;
    if let Some(val_var) = mv.variables.get_mut(val_col_idx) {
        val_var.display_decimals = resolve_stacked_display_decimals(&grp.data_sets, rows, n, acc);
    }
    let col_labels: Vec<String> = grp.data_sets.iter().enumerate().map(|(c, ds)| non_empty_or(&ds.title, &default_column_label(c))).collect();

    let mut out_r = 0_usize;
    for r in 0..rows {
        let row_cell = grouped_row_factor_cell(grp, r);
        for (c, ds) in grp.data_sets.iter().enumerate() {
            if let Some(row_cells) = ds.cells.get(r)
                && row_cells.iter().take(n).any(is_occupied)
            {
                let col_cell = Cell::text(col_labels.get(c).cloned().unwrap_or_default());
                for s in 0..n {
                    let val = row_cells.get(s).cloned().unwrap_or_default();
                    if n == 1 && !is_occupied(&val) {
                        continue;
                    }
                    if let (Some(title), Some(dst)) = (grp.row_titles.get(r), mv.row_titles.get_mut(out_r)) {
                        dst.clone_from(title);
                    }
                    set_mv_cell(&mut mv, 0, out_r, row_cell.clone());
                    set_mv_cell(&mut mv, 1, out_r, col_cell.clone());
                    if n > 1 {
                        #[allow(clippy::cast_precision_loss)]
                        set_mv_cell(&mut mv, 2, out_r, Cell::number((s + 1) as f64));
                    }
                    acc.record_preserved(&val);
                    set_mv_cell(&mut mv, val_col_idx, out_r, val);
                    acc.map_coord(CellCoord::new(r, c, s), CellCoord::new(out_r, val_col_idx, 0));
                    out_r += 1;
                }
            }
        }
    }
    finalize_grouped_mv(&mut mv);
    warn_grouped_metadata_loss(grp, false, "MultipleVariables", acc);
    Ok(TableArchetype::MultipleVariables(mv))
}

fn convert_grouped_summary_to_mv(
    grp: &GroupedTable,
    rows: usize,
    row_title: String,
    col_title: String,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let sub_labels = grp.subcolumn_mode.subcolumn_labels();
    let sub_count = sub_labels.len();
    let mut out_rows = 0_usize;
    for r in 0..rows {
        for ds in &grp.data_sets {
            if let Some(row_cells) = ds.cells.get(r)
                && row_cells.iter().take(sub_count).any(is_occupied)
            {
                out_rows = out_rows
                    .checked_add(1)
                    .ok_or_else(|| TransformError::InvalidSpec { message: String::from("Grouped-to-MultipleVariables row count overflows") })?;
                if out_rows > MAX_ROWS {
                    validate_rows(out_rows)?;
                }
            }
        }
    }

    let mut mv = init_grouped_factor_mv(out_rows, row_title, col_title, sub_labels, "Grouped-to-MultipleVariables summary reshape")?;
    let col_labels: Vec<String> = grp.data_sets.iter().enumerate().map(|(c, ds)| non_empty_or(&ds.title, &default_column_label(c))).collect();

    let mut out_r = 0_usize;
    for r in 0..rows {
        let row_cell = grouped_row_factor_cell(grp, r);
        for (c, ds) in grp.data_sets.iter().enumerate() {
            let Some(row_cells) = ds.cells.get(r) else { continue };
            if row_cells.iter().take(sub_count).any(is_occupied) {
                if let (Some(title), Some(dst)) = (grp.row_titles.get(r), mv.row_titles.get_mut(out_r)) {
                    dst.clone_from(title);
                }
                set_mv_cell(&mut mv, 0, out_r, row_cell.clone());
                set_mv_cell(&mut mv, 1, out_r, Cell::text(col_labels.get(c).cloned().unwrap_or_default()));
                for s in 0..sub_count {
                    let val = row_cells.get(s).cloned().unwrap_or_default();
                    acc.record_preserved(&val);
                    set_mv_cell(&mut mv, 2 + s, out_r, val);
                    acc.map_coord(CellCoord::new(r, c, s), CellCoord::new(out_r, 2 + s, 0));
                }
                out_r += 1;
            }
        }
    }
    finalize_grouped_mv(&mut mv);

    if grp.subcolumn_mode.is_pre_summarized() {
        acc.warn_lossy(format!(
            "Pre-summarized {:?} subcolumns flattened into independent Continuous variables; summary moment semantics lost",
            grp.subcolumn_mode
        ));
    }
    warn_grouped_metadata_loss(grp, false, "MultipleVariables", acc);
    Ok(TableArchetype::MultipleVariables(mv))
}

fn grouped_row_factor_cell(grp: &GroupedTable, r: usize) -> Cell {
    if let Some(Some(num)) = grp.row_numeric_spacing.as_ref().and_then(|v| v.get(r))
        && num.is_finite()
    {
        return Cell::number(*num);
    }
    match grp.row_titles.get(r).map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(s) => Cell::text(s.to_owned()),
        None => Cell::text(format!("Row {}", r + 1)),
    }
}

fn convert_mv_to_grouped(mv: &MultipleVariablesTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let part = MvPartition::from_table(mv)?;
    let archetype = if part.cat_cols.len() >= 2 && !part.num_cols.is_empty() {
        pivot_mv_two_way_to_grouped(mv, &part, acc)?
    } else if part.cat_cols.len() == 1 && !part.num_cols.is_empty() {
        pivot_mv_one_factor_to_grouped(mv, &part, acc)?
    } else {
        // No categorical grouping columns (or only categorical/label columns): direct column projection.
        let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(1), mv.variables.len(), part.rows)?;
        grouped.row_titles = resized_titles(&mv.row_titles, part.rows);
        let all_cols: Vec<usize> = (0..mv.variables.len()).collect();
        DataSetSubcolumnUnpacker::new(acc, part.rows).copy_mv_vars_to_datasets(mv, &all_cols, &mut grouped.data_sets);
        return Ok(TableArchetype::Grouped(grouped));
    };
    warn_if_row_factor_coerced_to_text(mv, &part, &archetype, acc);
    Ok(archetype)
}

fn warn_if_row_factor_coerced_to_text(
    mv: &MultipleVariablesTable,
    part: &MvPartition,
    archetype: &TableArchetype,
    acc: &mut ConversionAcc<'_>,
) {
    let TableArchetype::Grouped(grouped) = archetype else {
        return;
    };
    if grouped.row_numeric_spacing.is_some() {
        return;
    }
    let Some(row_fac_var) = part.cat_cols.first().and_then(|&c| mv.variables.get(c)) else {
        return;
    };
    let numeric_count = row_fac_var.cells.iter().take(part.rows).filter(|c| c.active_number().is_some()).count();
    if numeric_count > 0 {
        acc.warn_lossy(format!(
            "Factor `{}` mixes numeric and text levels; its {numeric_count} numeric value(s) become text row titles",
            row_fac_var.title
        ));
    }
}

fn build_grouped_shell(
    mode: SubcolumnMode,
    row_levels: Vec<String>,
    col_titles: &[String],
    factor_titles: (&str, Option<&str>),
    budget_context: &'static str,
) -> Result<GroupedTable, TransformError> {
    let n_rows = row_levels.len();
    let n_cols = col_titles.len();
    validate_data_sets(n_cols)?;
    validate_rows(n_rows)?;
    validate_subcolumns(mode.subcolumn_count())?;
    validate_title_slice(&row_levels)?;
    validate_title_slice(col_titles)?;
    validate_cell_budget(n_rows, n_cols, mode.subcolumn_count(), 0, budget_context)?;

    let mut grouped = GroupedTable::new(mode, n_cols, n_rows)?;
    grouped.row_factor_title = factor_titles.0.to_owned();
    if let Some(cf) = factor_titles.1 {
        grouped.column_factor_title = cf.to_owned();
    }
    grouped.row_numeric_spacing = parse_numeric_row_spacing(&row_levels);
    grouped.row_titles = row_levels;
    for (ds, title) in grouped.data_sets.iter_mut().zip(col_titles.iter()) {
        ds.title = title.clone();
    }
    Ok(grouped)
}

fn pivot_mv_two_way_to_grouped(
    mv: &MultipleVariablesTable,
    part: &MvPartition,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let [row_fac_col, col_fac_col, ..] = part.cat_cols.as_slice() else {
        return Err(TransformError::InvalidSpec { message: String::from("two-way Grouped pivot requires at least 2 categorical columns") });
    };
    let (row_fac_col, col_fac_col) = (*row_fac_col, *col_fac_col);

    if let Some((mode, summary_cols)) = detect_mv_summary_triple(mv, &part.num_cols) {
        return pivot_mv_summary_to_grouped(mv, (row_fac_col, col_fac_col), &summary_cols, mode, part, acc);
    }

    let (rep_col, val_col, extra_num_cols) = split_replicate_and_value(mv, &part.num_cols);
    let mut extra_warnings = Vec::new();
    let extra_cols = part.cat_cols.iter().skip(2).chain(part.label_cols.iter()).chain(extra_num_cols.iter()).copied();
    if acc.drop_mv_columns(mv, extra_cols, part.rows) {
        extra_warnings.push(String::from(
            "MultipleVariables contains more than two factor columns or extra response columns that cannot fit in a 2-way Grouped table",
        ));
    }

    let pivot_out = execute_mv_pivot_filtered(
        mv,
        MvPivotPlan::Grouped {
            row_factor_col: row_fac_col,
            col_factor_col: col_fac_col,
            response_col: val_col,
            subcol_align: rep_col.map(GroupedSubcolAlign::Replicate),
        },
        &MvPivotOptions::default(),
        CoordFilter::Only(acc.tracked),
    )?;
    Ok(merge_mv_pivot_into_built(acc, extra_warnings, pivot_out))
}

fn merge_mv_pivot_into_built(acc: &mut ConversionAcc<'_>, extra_warnings: Vec<String>, mut out: MvPivotOutput) -> TableArchetype {
    acc.preserved += out.preserved_cells;
    acc.dropped += out.dropped_cells;
    acc.schema_lossy |= out.schema_lossy;
    if acc.coord_map.is_empty() {
        acc.coord_map = out.coord_map;
    } else {
        acc.coord_map.append(&mut out.coord_map);
    }
    acc.warnings.extend(extra_warnings);
    acc.warnings.extend(out.warnings);
    out.archetype
}

fn pivot_mv_summary_to_grouped(
    mv: &MultipleVariablesTable,
    factors: (usize, usize),
    summary_cols: &[usize; 3],
    mode: SubcolumnMode,
    part: &MvPartition,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let (row_fac_col, col_fac_col) = factors;
    let extra_cols =
        part.cat_cols.iter().skip(2).chain(part.label_cols.iter()).chain(part.num_cols.iter().filter(|c| !summary_cols.contains(c))).copied();
    acc.drop_mv_columns(mv, extra_cols, part.rows);

    let mut row_levels = LevelInterner::default();
    let mut col_levels = LevelInterner::default();
    let mut entries: Vec<(usize, usize, usize, [Cell; 3])> = Vec::new();
    let mut seen_pairs: BTreeSet<(usize, usize)> = BTreeSet::new();

    let row_fac_var = mv.variables.get(row_fac_col);
    let col_fac_var = mv.variables.get(col_fac_col);
    for r in 0..part.rows {
        let r_tok = mv_cell_level_token(row_fac_var.and_then(|v| v.cells.get(r)));
        let c_tok = mv_cell_level_token(col_fac_var.and_then(|v| v.cells.get(r)));
        let triplet = [
            mv.variables.get(summary_cols[0]).and_then(|v| v.cells.get(r)).cloned().unwrap_or_default(),
            mv.variables.get(summary_cols[1]).and_then(|v| v.cells.get(r)).cloned().unwrap_or_default(),
            mv.variables.get(summary_cols[2]).and_then(|v| v.cells.get(r)).cloned().unwrap_or_default(),
        ];
        let (Some(rk), Some(ck)) = (r_tok, c_tok) else {
            let skipped = count_mv_row_occupied(mv, [row_fac_col, col_fac_col], r) + triplet.iter().filter(|c| is_occupied(c)).count();
            acc.drop_cells(skipped);
            continue;
        };
        let ri = row_levels.intern(rk);
        let ci = col_levels.intern(ck);
        if !seen_pairs.insert((ri, ci)) {
            acc.drop_cells(2 + triplet.iter().filter(|c| is_occupied(c)).count());
            continue;
        }
        entries.push((ri, ci, r, triplet));
    }

    if col_levels.is_empty() || row_levels.is_empty() {
        return Err(TransformError::InvalidInput {
            message: String::from("MultipleVariables summary Grouped pivot requires at least one row factor level and one column factor level"),
        });
    }
    let col_titles = col_levels.into_levels();
    let row_fac_title = row_fac_var.map_or("", |v| v.title.as_str());
    let col_fac_title = col_fac_var.map_or("", |v| v.title.as_str());
    let mut grouped = build_grouped_shell(
        mode,
        row_levels.into_levels(),
        &col_titles,
        (row_fac_title, Some(col_fac_title)),
        "MultipleVariables summary Grouped pivot",
    )?;

    acc.preserved += entries.len() * 2;
    for (ri, ci, old_r, triplet) in entries {
        for (s, (cell, &src_col)) in triplet.into_iter().zip(summary_cols.iter()).enumerate() {
            acc.record_preserved(&cell);
            set_dataset_cell(&mut grouped.data_sets, ci, ri, s, cell);
            acc.map_coord(CellCoord::new(old_r, src_col, 0), CellCoord::new(ri, ci, s));
        }
    }
    if acc.schema_lossy {
        acc.warn("Extra columns or duplicate factor pairs were dropped during Grouped summary pivot");
    }
    Ok(TableArchetype::Grouped(grouped))
}

fn pivot_mv_one_factor_to_grouped(
    mv: &MultipleVariablesTable,
    part: &MvPartition,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let Some(&row_fac_col) = part.cat_cols.first() else {
        return Err(TransformError::InvalidSpec { message: String::from("one-factor Grouped pivot requires at least 1 categorical column") });
    };
    let row_fac_var = mv.variables.get(row_fac_col);
    acc.drop_mv_columns(mv, part.label_cols.iter().copied(), part.rows);

    let mut row_levels = LevelInterner::default();
    let mut row_slot_count: BTreeMap<usize, usize> = BTreeMap::new();
    let mut buckets: SlottedBucketMap<Cell> = BTreeMap::new();

    for r in 0..part.rows {
        let Some(rk) = mv_cell_level_token(row_fac_var.and_then(|v| v.cells.get(r))) else {
            let skipped = count_mv_row_occupied(mv, std::iter::once(row_fac_col).chain(part.num_cols.iter().copied()), r);
            acc.drop_cells(skipped);
            continue;
        };
        acc.preserved += 1;
        let ri = row_levels.intern(rk);
        if part.num_cols.iter().any(|&nc| mv.variables.get(nc).and_then(|v| v.cells.get(r)).is_some_and(is_occupied)) {
            let slot_entry = row_slot_count.entry(ri).or_insert(0);
            let slot = *slot_entry;
            *slot_entry += 1;
            for (ci, &nc) in part.num_cols.iter().enumerate() {
                if let Some(cell) = mv.variables.get(nc).and_then(|v| v.cells.get(r))
                    && is_occupied(cell)
                {
                    buckets.entry((ri, ci)).or_default().push((slot, r, cell.clone()));
                }
            }
        }
    }

    let max_reps = row_slot_count.values().copied().max().unwrap_or(1).max(1);
    let col_titles: Vec<String> = part.num_cols.iter().filter_map(|&nc| mv.variables.get(nc).map(|v| v.title.clone())).collect();
    let row_fac_title = row_fac_var.map_or("", |v| v.title.as_str());
    let mut grouped = build_grouped_shell(
        SubcolumnMode::RawReplicates(max_reps),
        row_levels.into_levels(),
        &col_titles,
        (row_fac_title, None),
        "MultipleVariables one-factor Grouped pivot",
    )?;

    for ((ri, ci), entries) in buckets {
        let Some(&old_col) = part.num_cols.get(ci) else { continue };
        for (s, old_r, cell) in entries {
            set_dataset_cell(&mut grouped.data_sets, ci, ri, s, cell);
            acc.map_coord(CellCoord::new(old_r, old_col, 0), CellCoord::new(ri, ci, s));
            acc.preserved += 1;
        }
    }
    if acc.schema_lossy {
        acc.warn("Unmatched label/missing-factor cells were dropped during Grouped pivot");
    }
    Ok(TableArchetype::Grouped(grouped))
}

fn detect_mv_summary_triple(mv: &MultipleVariablesTable, num_cols: &[usize]) -> Option<(SubcolumnMode, [usize; 3])> {
    let &[c0, c1, c2] = num_cols else {
        return None;
    };
    let candidates = [
        SubcolumnMode::MeanSdN,
        SubcolumnMode::MeanSemN,
        SubcolumnMode::MeanCvN,
        SubcolumnMode::MeanLowHigh,
        SubcolumnMode::UpperLowerLimits,
        SubcolumnMode::MedianIqr,
    ];
    let cols = [c0, c1, c2];
    for mode in candidates {
        let labels = mode.subcolumn_labels();
        if labels.len() >= 3
            && cols.iter().zip(labels.iter()).all(|(&c, lbl)| mv.variables.get(c).is_some_and(|v| v.title.trim().eq_ignore_ascii_case(lbl)))
        {
            return Some((mode, cols));
        }
    }
    None
}

fn split_replicate_and_value(mv: &MultipleVariablesTable, num_cols: &[usize]) -> (Option<usize>, usize, Vec<usize>) {
    if num_cols.len() >= 2
        && let Some(&rep_col) = num_cols.iter().find(|&&c| {
            mv.variables.get(c).is_some_and(|v| {
                let t = v.title.trim().to_ascii_lowercase();
                t == "replicate" || t == "rep"
            })
        })
    {
        let others: Vec<usize> = num_cols.iter().copied().filter(|&c| c != rep_col).collect();
        if let Some((&val_col, rest)) = others.split_first() {
            return (Some(rep_col), val_col, rest.to_vec());
        }
    }
    match num_cols.split_first() {
        Some((&first, rest)) => (None, first, rest.to_vec()),
        None => (None, 0, Vec::new()),
    }
}

// ============================================================================
// XY <-> MultipleVariables
// ============================================================================

fn convert_xy_to_mv(xy: &XyTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&xy.data_sets, "XY table has no Y data columns")?;
    let rows = xy_row_count(xy);
    let x_subs = xy.x_mode.subcolumn_count();

    if xy.y_subcolumn_mode == SubcolumnMode::Single && x_subs <= 1 {
        return convert_xy_single_to_mv(xy, rows, acc);
    }
    if let SubcolumnMode::RawReplicates(n) = xy.y_subcolumn_mode
        && n >= 2
        && x_subs <= 1
    {
        return convert_xy_reps_to_mv(xy, rows, n, acc);
    }
    convert_xy_wide_to_mv(xy, rows, x_subs, acc)
}

fn convert_xy_single_to_mv(xy: &XyTable, rows: usize, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let var_count = 1 + xy.data_sets.len();
    validate_cell_budget(rows, var_count, 1, 0, "XY-to-MultipleVariables reshape")?;
    let mut mv = MultipleVariablesTable::new(var_count, rows)?;
    mv.row_titles = resized_titles(&xy.row_titles, rows);
    mv.row_titles_expanded = xy.row_titles_expanded;
    if let Some((v0, rest)) = mv.variables.split_first_mut() {
        v0.title = non_empty_or(&xy.x_title, "X");
        v0.display_decimals = xy.x_display_decimals;
        for (var, src_ds) in rest.iter_mut().zip(xy.data_sets.iter()) {
            var.title = src_ds.title.clone();
        }
    }

    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        acc.warn("Generated X sequence materialized into Continuous variable column");
    }
    acc.preserved += populate_xy_mv_x_cells(xy, &mut mv, rows, 1);
    DataSetSubcolumnUnpacker::new(acc, rows).unpack_to_mv(&xy.data_sets, &mut mv, 1, 1);
    for var in &mut mv.variables {
        var.refresh_inferred_role();
    }
    Ok(TableArchetype::MultipleVariables(mv))
}

fn xy_row_has_unpaired_x_only(xy: &XyTable, row: usize) -> bool {
    match &xy.x_mode {
        XColumnMode::GeneratedSequence { .. } => xy.x_cells.get(row).and_then(|s| s.first()).is_some_and(|c| c.excluded),
        XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => xy.x_cells.get(row).and_then(|s| s.first()).is_some_and(is_occupied),
    }
}

fn count_xy_reps_mv_rows(xy: &XyTable, rows: usize, n: usize) -> Result<usize, TransformError> {
    let mut out_rows = 0_usize;
    for r in 0..rows {
        let mut any_y = false;
        for ds in &xy.data_sets {
            if let Some(row_cells) = ds.cells.get(r)
                && row_cells.iter().take(n).any(is_occupied)
            {
                any_y = true;
                out_rows = out_rows
                    .checked_add(n)
                    .ok_or_else(|| TransformError::InvalidSpec { message: String::from("XY-to-MultipleVariables row count overflows") })?;
                if out_rows > MAX_ROWS {
                    validate_rows(out_rows)?;
                }
            }
        }
        if !any_y && xy_row_has_unpaired_x_only(xy, r) {
            out_rows = out_rows
                .checked_add(1)
                .ok_or_else(|| TransformError::InvalidSpec { message: String::from("XY-to-MultipleVariables row count overflows") })?;
            if out_rows > MAX_ROWS {
                validate_rows(out_rows)?;
            }
        }
    }
    Ok(out_rows)
}

fn convert_xy_reps_to_mv(xy: &XyTable, rows: usize, n: usize, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let out_rows = count_xy_reps_mv_rows(xy, rows, n)?;
    validate_rows(out_rows)?;
    validate_cell_budget(out_rows, 4, 1, 0, "XY-to-MultipleVariables replicate reshape")?;
    let mut mv = MultipleVariablesTable::new(4, out_rows)?;
    if let [v0, v1, v2, v3] = mv.variables.as_mut_slice() {
        v0.title = non_empty_or(&xy.x_title, "X");
        v0.display_decimals = xy.x_display_decimals;
        v1.title = String::from("Group");
        v1.lock_role(VariableRole::Categorical);
        v2.title = String::from("Replicate");
        v3.title = String::from("Value");
    }

    if let Some(val_var) = mv.variables.get_mut(3) {
        val_var.display_decimals = resolve_stacked_display_decimals(&xy.data_sets, rows, n, acc);
    }
    let mut paired_y_rows = BTreeSet::new();
    let mut counted_x_rows = BTreeSet::new();
    let grp_labels: Vec<String> = xy.data_sets.iter().enumerate().map(|(c, ds)| non_empty_or(&ds.title, &default_column_label(c))).collect();
    let mut seen_populated_labels = BTreeSet::new();
    let mut duplicate_labels = BTreeSet::new();
    for (c, ds) in xy.data_sets.iter().enumerate() {
        let populated = (0..rows).any(|r| ds.cells.get(r).is_some_and(|rc| rc.iter().take(n).any(is_occupied)));
        if populated
            && let Some(label) = grp_labels.get(c)
            && !seen_populated_labels.insert(label.as_str())
        {
            duplicate_labels.insert(label.as_str());
        }
    }
    if !duplicate_labels.is_empty() {
        let joined = duplicate_labels.into_iter().collect::<Vec<_>>().join(", ");
        acc.warn_lossy(format!("Multiple XY series share the same title ({joined}) and will be pooled into a single Group in MultipleVariables"));
    }
    let mut out_r = 0_usize;

    for r in 0..rows {
        let x_cell = xy_materialized_x_cell(xy, r);
        for (c, ds) in xy.data_sets.iter().enumerate() {
            if let Some(row_cells) = ds.cells.get(r)
                && row_cells.iter().take(n).any(is_occupied)
            {
                paired_y_rows.insert(r);
                let grp_cell = Cell::text(grp_labels.get(c).cloned().unwrap_or_default());
                for s in 0..n {
                    let yc = row_cells.get(s).cloned().unwrap_or_default();
                    if is_occupied(&x_cell) && counted_x_rows.insert(r) {
                        acc.preserved += 1;
                    }
                    if let Some(title) = xy.row_titles.get(r)
                        && let Some(dst) = mv.row_titles.get_mut(out_r)
                    {
                        dst.clone_from(title);
                    }
                    set_mv_cell(&mut mv, 0, out_r, x_cell.clone());
                    set_mv_cell(&mut mv, 1, out_r, grp_cell.clone());
                    #[allow(clippy::cast_precision_loss)]
                    set_mv_cell(&mut mv, 2, out_r, Cell::number((s + 1) as f64));
                    if is_occupied(&yc) {
                        acc.preserved += 1;
                        acc.map_coord(CellCoord::new(r, c, s), CellCoord::new(out_r, 3, 0));
                    }
                    set_mv_cell(&mut mv, 3, out_r, yc);
                    out_r += 1;
                }
            }
        }
    }

    // Preserve any occupied X-only row (including excluded GeneratedSequence X) not paired with Y.
    for r in 0..rows {
        if !paired_y_rows.contains(&r) && xy_row_has_unpaired_x_only(xy, r) {
            let x_cell = xy_materialized_x_cell(xy, r);
            acc.preserved += 1;
            if let Some(title) = xy.row_titles.get(r)
                && let Some(dst) = mv.row_titles.get_mut(out_r)
            {
                dst.clone_from(title);
            }
            set_mv_cell(&mut mv, 0, out_r, x_cell);
            out_r += 1;
        }
    }

    mv.row_titles_expanded = xy.row_titles_expanded || has_non_empty_title(&mv.row_titles);
    for var in &mut mv.variables {
        var.refresh_inferred_role();
    }
    acc.warn("XY replicate subcolumns reshaped to tidy long (X, Group, Replicate, Value) variables");
    Ok(TableArchetype::MultipleVariables(mv))
}

fn push_dataset_subcolumn_titles(data_sets: &[DataSetColumn], mode: SubcolumnMode, out: &mut Vec<String>) -> Result<(), TransformError> {
    let subs = mode.subcolumn_count();
    let labels = mode.subcolumn_labels();
    for src_ds in data_sets {
        for lbl in labels.iter().take(subs) {
            let t = if subs == 1 { src_ds.title.clone() } else { format!("{} ({lbl})", src_ds.title) };
            validate_title(&t)?;
            out.push(t);
        }
    }
    Ok(())
}

fn collect_xy_wide_mv_titles(xy: &XyTable, x_subs: usize, total_vars: usize) -> Result<Vec<String>, TransformError> {
    let mut var_titles = Vec::with_capacity(total_vars);
    let x_base = non_empty_or(&xy.x_title, "X");
    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        validate_title(&x_base)?;
        var_titles.push(x_base);
    } else {
        let x_labels = match &xy.x_mode {
            XColumnMode::Numbers { subcolumn_mode } => subcolumn_mode.subcolumn_labels(),
            _ => vec![String::from("X")],
        };
        for x_lbl in x_labels.iter().take(x_subs) {
            let t = if x_subs == 1 { x_base.clone() } else { format!("{x_base} ({x_lbl})") };
            validate_title(&t)?;
            var_titles.push(t);
        }
    }
    push_dataset_subcolumn_titles(&xy.data_sets, xy.y_subcolumn_mode, &mut var_titles)?;
    Ok(var_titles)
}

fn populate_xy_mv_x_cells(xy: &XyTable, mv: &mut MultipleVariablesTable, rows: usize, x_subs: usize) -> usize {
    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        for r in 0..rows {
            set_mv_cell(mv, 0, r, xy_materialized_x_cell(xy, r));
        }
        return 0;
    }
    let mut preserved = 0_usize;
    for s in 0..x_subs {
        for (r, x_row) in xy.x_cells.iter().enumerate().take(rows) {
            if let Some(cell) = x_row.get(s) {
                set_mv_cell(mv, s, r, cell.clone());
                if is_occupied(cell) {
                    preserved += 1;
                }
            }
        }
    }
    preserved
}

fn convert_xy_wide_to_mv(xy: &XyTable, rows: usize, x_subs: usize, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let x_var_count = if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) { 1 } else { x_subs };
    let y_subs = xy.y_subcolumn_mode.subcolumn_count();
    let total_vars = xy
        .data_sets
        .len()
        .checked_mul(y_subs)
        .and_then(|y_vars| x_var_count.checked_add(y_vars))
        .ok_or_else(|| TransformError::InvalidSpec { message: String::from("XY-to-MultipleVariables column count overflows") })?;
    validate_data_sets(total_vars)?;
    validate_cell_budget(rows, total_vars, 1, 0, "XY-to-MultipleVariables wide reshape")?;

    let var_titles = collect_xy_wide_mv_titles(xy, x_subs, total_vars)?;
    let mut mv = MultipleVariablesTable::new(total_vars, rows)?;
    mv.row_titles = resized_titles(&xy.row_titles, rows);
    mv.row_titles_expanded = xy.row_titles_expanded;
    for (idx, t) in var_titles.into_iter().enumerate() {
        if let Some(var) = mv.variables.get_mut(idx) {
            var.title = t;
        }
    }

    acc.preserved += populate_xy_mv_x_cells(xy, &mut mv, rows, x_subs);
    DataSetSubcolumnUnpacker::new(acc, rows).unpack_to_mv(&xy.data_sets, &mut mv, x_var_count, y_subs);
    for var in &mut mv.variables {
        var.refresh_inferred_role();
    }

    let x_sub_lossy = matches!(&xy.x_mode, XColumnMode::Numbers { subcolumn_mode } if *subcolumn_mode != SubcolumnMode::Single);
    let y_sub_lossy = xy.y_subcolumn_mode.is_pre_summarized() || matches!(xy.y_subcolumn_mode, SubcolumnMode::RawReplicates(n) if n >= 2);
    if x_sub_lossy || y_sub_lossy {
        acc.warn_lossy(format!(
            "XY subcolumn structure ({:?}) flattened into independent Continuous variables; summary/replicate semantics lost",
            xy.y_subcolumn_mode
        ));
    }
    Ok(TableArchetype::MultipleVariables(mv))
}

fn convert_mv_to_xy(mv: &MultipleVariablesTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let part = MvPartition::from_table(mv)?;
    if part.cat_cols.len() == 1 && part.num_cols.len() >= 2 {
        return pivot_mv_grouped_xy(mv, &part, acc);
    }

    acc.drop_mv_columns(mv, part.cat_cols.iter().copied(), part.rows);

    let mut row_titles = resized_titles(&mv.row_titles, part.rows);
    if let [label_col] = part.label_cols.as_slice()
        && !has_non_empty_title(&row_titles)
    {
        fill_mv_label_row_titles(mv, *label_col, &mut row_titles, acc)?;
    } else {
        acc.drop_mv_columns(mv, part.label_cols.iter().copied(), part.rows);
    }

    if part.num_cols.is_empty() {
        return Err(TransformError::InvalidSpec { message: String::from("MultipleVariables table has no numeric variables to map to XY") });
    }
    if acc.schema_lossy {
        acc.warn("Categorical/text variables cannot be represented directly in XY columns and will be dropped");
    }

    let y_count = if part.num_cols.len() == 1 { 1 } else { part.num_cols.len() - 1 };
    let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::Single, y_count, part.rows)?;
    xy.row_titles = row_titles;
    xy.row_titles_expanded = has_non_empty_title(&xy.row_titles);

    match part.num_cols.as_slice() {
        &[yc] => {
            if let Some(y_var) = mv.variables.get(yc) {
                if let Some(dst_ds) = xy.data_sets.first_mut() {
                    dst_ds.title = y_var.title.clone();
                    dst_ds.display_decimals = y_var.display_decimals;
                }
                let row_titles_copy = xy.row_titles.clone();
                populate_generated_or_titled_x(&mut xy, &row_titles_copy, part.rows);
                for (r, cell) in y_var.cells.iter().enumerate().take(part.rows) {
                    if let Some(slot) = xy.data_sets.first_mut().and_then(|d| d.cells.get_mut(r)).and_then(|row| row.first_mut()) {
                        *slot = cell.clone();
                        acc.record_preserved(cell);
                    }
                    acc.map_coord(CellCoord::new(r, yc, 0), CellCoord::new(r, 0, 0));
                }
            }
            acc.warn("Single numeric variable mapped to Y with sequential X coordinates");
        }
        &[xc, ref y_cols @ ..] => {
            if let Some(x_var) = mv.variables.get(xc) {
                xy.x_title = x_var.title.clone();
                xy.x_display_decimals = x_var.display_decimals;
                let mut text_in_x = 0_usize;
                for (r, cell) in x_var.cells.iter().enumerate().take(part.rows) {
                    if let Some(slot) = xy.x_cells.get_mut(r).and_then(|row| row.first_mut())
                        && copy_mv_cell_to_xy_numeric(slot, cell, acc)
                    {
                        text_in_x += 1;
                    }
                }
                if text_in_x > 0 {
                    acc.warn_lossy(format!(
                        "X variable `{}` contains {text_in_x} non-numeric text cell(s) incompatible with numeric XY X coordinates",
                        x_var.title
                    ));
                }
            }
            for (yi, &yc) in y_cols.iter().enumerate() {
                if let Some(y_var) = mv.variables.get(yc) {
                    if let Some(dst_ds) = xy.data_sets.get_mut(yi) {
                        dst_ds.title = y_var.title.clone();
                        dst_ds.display_decimals = y_var.display_decimals;
                    }
                    for (r, cell) in y_var.cells.iter().enumerate().take(part.rows) {
                        if let Some(slot) = xy.data_sets.get_mut(yi).and_then(|d| d.cells.get_mut(r)).and_then(|row| row.first_mut()) {
                            *slot = cell.clone();
                            acc.record_preserved(cell);
                        }
                        acc.map_coord(CellCoord::new(r, yc, 0), CellCoord::new(r, yi, 0));
                    }
                }
            }
        }
        [] => {}
    }

    Ok(TableArchetype::Xy(xy))
}

fn copy_mv_cell_to_xy_numeric(dst: &mut Cell, src: &Cell, acc: &mut ConversionAcc) -> bool {
    match &src.value {
        CellValue::Text(s) if !s.trim().is_empty() => {
            acc.drop_cells(1);
            *dst = Cell { value: CellValue::Empty, excluded: src.excluded };
            true
        }
        _ => {
            *dst = src.clone();
            acc.record_preserved(src);
            false
        }
    }
}

fn pivot_mv_grouped_xy(mv: &MultipleVariablesTable, part: &MvPartition, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let Some(&group_col) = part.cat_cols.first() else {
        return Err(TransformError::InvalidSpec { message: String::from("grouped XY pivot requires a categorical grouping column") });
    };
    let Some((&x_col, rest_nums)) = part.num_cols.split_first() else {
        return Err(TransformError::InvalidSpec { message: String::from("grouped XY pivot requires numeric X and Y columns") });
    };
    let (rep_col, y_col, extra_nums) = split_replicate_and_value(mv, rest_nums);

    let mut extra_warnings = Vec::new();
    if acc.drop_mv_columns(mv, part.label_cols.iter().chain(extra_nums.iter()).copied(), part.rows) {
        extra_warnings.push(String::from("Extra numeric/label variables cannot fit in a single grouped XY pivot and will be dropped"));
    }

    let pivot_out = execute_mv_pivot_filtered(
        mv,
        MvPivotPlan::Xy { x_col, response_col: y_col, group_col: Some(group_col), replicate_col: rep_col },
        &MvPivotOptions::default(),
        CoordFilter::Only(acc.tracked),
    )?;
    Ok(merge_mv_pivot_into_built(acc, extra_warnings, pivot_out))
}

// ============================================================================
// Column <-> MultipleVariables
// ============================================================================

fn convert_column_to_mv(col: &ColumnTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&col.data_sets, "Column table has no data columns")?;
    let rows = column_row_count(&col.data_sets, col.row_titles.len());
    let subs = col.subcolumn_mode.subcolumn_count();
    let total_vars = col
        .data_sets
        .len()
        .checked_mul(subs)
        .ok_or_else(|| TransformError::InvalidSpec { message: String::from("Column-to-MultipleVariables column count overflows") })?;
    validate_data_sets(total_vars)?;
    validate_cell_budget(rows, total_vars, 1, 0, "Column-to-MultipleVariables reshape")?;

    let mut var_titles = Vec::with_capacity(total_vars);
    push_dataset_subcolumn_titles(&col.data_sets, col.subcolumn_mode, &mut var_titles)?;

    let mut mv = MultipleVariablesTable::new(total_vars, rows)?;
    mv.row_titles = resized_titles(&col.row_titles, rows);
    mv.row_titles_expanded = col.row_titles_expanded;
    for (idx, t) in var_titles.into_iter().enumerate() {
        if let Some(var) = mv.variables.get_mut(idx) {
            var.title = t;
        }
    }

    DataSetSubcolumnUnpacker::new(acc, rows).unpack_to_mv(&col.data_sets, &mut mv, 0, subs);
    for var in &mut mv.variables {
        var.refresh_inferred_role();
    }

    if col.subcolumn_mode.is_pre_summarized() {
        acc.warn_lossy(format!(
            "Pre-summarized {:?} subcolumns flattened into independent Continuous variables; summary moment semantics lost",
            col.subcolumn_mode
        ));
    }
    Ok(TableArchetype::MultipleVariables(mv))
}

fn convert_mv_to_column(mv: &MultipleVariablesTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let part = MvPartition::from_table(mv)?;
    if let (&[cat_col], &[num_col]) = (part.cat_cols.as_slice(), part.num_cols.as_slice())
        && mv.variables.len() == 2
    {
        return unstack_mv_to_column(mv, cat_col, num_col, part.rows, acc);
    }

    let mut col_tbl = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, mv.variables.len(), part.rows)?;
    col_tbl.row_titles = resized_titles(&mv.row_titles, part.rows);
    col_tbl.row_titles_expanded = mv.row_titles_expanded;
    let all_cols: Vec<usize> = (0..mv.variables.len()).collect();
    DataSetSubcolumnUnpacker::new(acc, part.rows).copy_mv_vars_to_datasets(mv, &all_cols, &mut col_tbl.data_sets);
    Ok(TableArchetype::Column(col_tbl))
}

fn unstack_mv_to_column(
    mv: &MultipleVariablesTable,
    grp_col: usize,
    val_col: usize,
    _rows: usize,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let pivot_out = execute_mv_pivot_filtered(
        mv,
        MvPivotPlan::Column { group_col: grp_col, response_col: val_col, subject_col: None, row_title_col: None },
        &MvPivotOptions::default(),
        CoordFilter::Only(acc.tracked),
    )?;
    Ok(merge_mv_pivot_into_built(acc, vec![String::from("Unstacked tidy (Group, Value) pairs into Column data sets")], pivot_out))
}

// ============================================================================
// Grouped <-> XY
// ============================================================================

fn convert_grouped_to_xy(grp: &GroupedTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&grp.data_sets, "Grouped table has no data columns")?;
    let rows = column_row_count(&grp.data_sets, grp.row_titles.len());
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, grp.subcolumn_mode, grp.data_sets.len(), rows)?;
    xy.x_title = non_empty_or(&grp.row_factor_title, "X");
    xy.row_titles = resized_titles(&grp.row_titles, rows);
    xy.row_titles_expanded = has_non_empty_title(&xy.row_titles);

    if let Some(spacing) = &grp.row_numeric_spacing {
        for r in 0..rows {
            set_x_cell(&mut xy, r, 0, spacing.get(r).and_then(|&v| v).filter(|v| v.is_finite()).map_or_else(Cell::empty, Cell::number));
        }
    } else {
        populate_generated_or_titled_x(&mut xy, &grp.row_titles, rows);
        acc.warn("Grouped row factor mapped to parsed or sequential X coordinates");
    }

    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&grp.data_sets, &mut xy.data_sets, 0, 0, grp.subcolumn_mode.subcolumn_count());
    warn_grouped_metadata_loss(grp, false, "XY", acc);
    Ok(TableArchetype::Xy(xy))
}

fn convert_xy_to_grouped(xy: &XyTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&xy.data_sets, "XY table has no Y data columns")?;
    let rows = xy_row_count(xy);
    let target_mode = if xy.y_subcolumn_mode == SubcolumnMode::Single { SubcolumnMode::RawReplicates(1) } else { xy.y_subcolumn_mode };
    let xy_rows = build_xy_row_titles(xy, rows)?;

    let mut grouped = GroupedTable::new(target_mode, xy.data_sets.len(), rows)?;
    grouped.row_factor_title = non_empty_or(&xy.x_title, "Row Factor");
    grouped.row_titles = xy_rows.titles;
    grouped.row_numeric_spacing = Some(xy_rows.spacing);

    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        let excluded_gen_x = count_excluded_generated_x(xy, rows);
        if excluded_gen_x > 0 {
            acc.drop_cells(excluded_gen_x);
            acc.warn_lossy(format!("Dropped {excluded_gen_x} excluded generated X value(s) unsupported by Grouped row spacing"));
        }
    } else {
        let mut dropped_x_primary = 0_usize;
        let mut dropped_x_subs = 0_usize;
        for x_row in xy.x_cells.iter().take(rows) {
            for (s, cell) in x_row.iter().enumerate() {
                if !is_occupied(cell) {
                    continue;
                }
                if s == 0 && cell.active_number().is_some() {
                    acc.preserved += 1;
                } else {
                    acc.drop_cells(1);
                    if s > 0 {
                        dropped_x_subs += 1;
                    } else {
                        dropped_x_primary += 1;
                    }
                }
            }
        }
        if dropped_x_primary > 0 {
            acc.warn(format!("Dropped {dropped_x_primary} excluded or non-numeric X cell(s) unsupported by Grouped row spacing"));
        }
        if dropped_x_subs > 0 {
            acc.warn(format!("Dropped {dropped_x_subs} X error subcolumn cell(s) unsupported by Grouped row spacing"));
        }
    }

    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&xy.data_sets, &mut grouped.data_sets, 0, 0, target_mode.subcolumn_count());
    Ok(TableArchetype::Grouped(grouped))
}

// ============================================================================
// * -> Contingency
// ============================================================================

fn convert_column_to_contingency(col: &ColumnTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&col.data_sets, "Column table has no data columns")?;
    build_contingency_from_datasets(&col.data_sets, &col.row_titles, None, None, acc)
}

fn convert_grouped_to_contingency(grp: &GroupedTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&grp.data_sets, "Grouped table has no data columns")?;
    let archetype = build_contingency_from_datasets(
        &grp.data_sets,
        &grp.row_titles,
        Some(grp.row_factor_title.as_str()),
        Some(grp.column_factor_title.as_str()),
        acc,
    )?;
    warn_grouped_metadata_loss(grp, true, "Contingency", acc);
    Ok(archetype)
}

fn build_contingency_from_datasets(
    data_sets: &[DataSetColumn],
    row_titles: &[String],
    row_factor: Option<&str>,
    col_factor: Option<&str>,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let rows = column_row_count(data_sets, row_titles.len());
    let mut cont = ContingencyTable::new(data_sets.len(), rows)?;
    cont.row_titles = resized_titles(row_titles, rows);
    if let Some(rf) = row_factor {
        cont.row_factor_title = non_empty_or(rf, "Outcome / Exposure");
    }
    if let Some(cf) = col_factor {
        cont.column_factor_title = non_empty_or(cf, "Group");
    }

    if DataSetSubcolumnUnpacker::new(acc, rows).copy_primary_only(data_sets, &mut cont.data_sets, 0) {
        acc.warn_lossy("Extra subcolumns beyond primary value column cannot be stored in Contingency count cells and were dropped");
    }
    cont.validate_counts()?;
    Ok(TableArchetype::Contingency(cont))
}

fn convert_xy_to_contingency(xy: &XyTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&xy.data_sets, "XY table has no Y data columns")?;
    let rows = xy_row_count(xy);
    let xy_rows = build_xy_row_titles(xy, rows)?;

    let archetype = build_contingency_from_datasets(&xy.data_sets, &xy_rows.titles, Some(xy.x_title.as_str()), None, acc)?;
    if xy_rows.x_used_as_label {
        acc.warn_lossy("XY X values converted to Contingency row labels (numeric X spacing dropped)");
    } else if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) && rows > 0 {
        acc.warn_lossy("XY generated X sequence cannot be represented in Contingency tables and will be discarded");
    }
    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        let excluded_gen_x = count_excluded_generated_x(xy, rows);
        if excluded_gen_x > 0 {
            acc.drop_cells(excluded_gen_x);
            acc.warn_lossy(format!("Dropped {excluded_gen_x} excluded generated X value(s) unsupported by Contingency row labels"));
        }
    } else {
        let mut x_primary_dropped = 0_usize;
        let mut x_extra = 0_usize;
        for (r, x_row) in xy.x_cells.iter().enumerate().take(rows) {
            for (s, cell) in x_row.iter().enumerate() {
                if !is_occupied(cell) {
                    continue;
                }
                let mapped_to_label = s == 0 && xy.row_titles.get(r).is_none_or(|t| t.trim().is_empty()) && cell.active_number().is_some();
                if !mapped_to_label {
                    acc.drop_cells(1);
                    if s > 0 {
                        x_extra += 1;
                    } else {
                        x_primary_dropped += 1;
                    }
                }
            }
        }
        if x_primary_dropped > 0 {
            acc.warn(format!(
                "Dropped {x_primary_dropped} X cell(s) (excluded, non-numeric, or overridden by row titles) unsupported by Contingency row labels"
            ));
        }
        if x_extra > 0 {
            acc.warn(format!("Dropped {x_extra} X subcolumn cell(s) unsupported by Contingency row labels"));
        }
    }

    Ok(archetype)
}

fn convert_mv_to_contingency(mv: &MultipleVariablesTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let part = MvPartition::from_table(mv)?;
    if let &[cat0, cat1] = part.cat_cols.as_slice()
        && mv.variables.get(cat0).is_some_and(|v| v.role == VariableRole::Categorical)
        && mv.variables.get(cat1).is_some_and(|v| v.role == VariableRole::Categorical)
    {
        if part.num_cols.is_empty() {
            return crosstab_mv_to_contingency(mv, &part, None, acc);
        }
        if let &[count_col] = part.num_cols.as_slice()
            && mv.variables.len() == 3 + part.label_cols.len()
        {
            return crosstab_mv_to_contingency(mv, &part, Some(count_col), acc);
        }
    }

    let label_col =
        part.label_cols.first().copied().filter(|_| part.label_cols.len() == 1 && !part.num_cols.is_empty() && !has_non_empty_title(&mv.row_titles));
    let data_indices: Vec<usize> = (0..mv.variables.len()).filter(|&i| Some(i) != label_col).collect();
    if data_indices.is_empty() {
        return Err(TransformError::InvalidSpec {
            message: String::from("MultipleVariables table has no count variables to convert to Contingency"),
        });
    }
    validate_data_sets(data_indices.len())?;

    let mut cont = ContingencyTable::new(data_indices.len(), part.rows)?;
    if let Some(lc) = label_col {
        let label_title = mv.variables.get(lc).map_or("", |v| v.title.as_str());
        cont.row_factor_title = non_empty_or(label_title, "Outcome / Exposure");
        fill_mv_label_row_titles(mv, lc, &mut cont.row_titles, acc)?;
    } else {
        cont.row_titles = resized_titles(&mv.row_titles, part.rows);
    }

    DataSetSubcolumnUnpacker::new(acc, part.rows).copy_mv_vars_to_datasets(mv, &data_indices, &mut cont.data_sets);
    cont.validate_counts()?;
    Ok(TableArchetype::Contingency(cont))
}

fn crosstab_mv_to_contingency(
    mv: &MultipleVariablesTable,
    part: &MvPartition,
    count_col: Option<usize>,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let [row_fac_col, col_fac_col, ..] = part.cat_cols.as_slice() else {
        return Err(TransformError::InvalidSpec { message: String::from("Contingency cross-tabulation requires 2 categorical columns") });
    };
    let (row_fac_col, col_fac_col) = (*row_fac_col, *col_fac_col);
    let mut extra_warnings = Vec::new();
    if acc.drop_mv_columns(mv, part.label_cols.iter().copied(), part.rows) {
        extra_warnings.push(String::from("Label variable(s) cannot be represented in Contingency cross-tabulation and will be dropped"));
    }
    let pivot_out = execute_mv_pivot_filtered(
        mv,
        MvPivotPlan::Contingency { row_factor_col: row_fac_col, col_factor_col: col_fac_col, count_col },
        &MvPivotOptions::default(),
        CoordFilter::Only(acc.tracked),
    )?;
    Ok(merge_mv_pivot_into_built(acc, extra_warnings, pivot_out))
}

// ============================================================================
// Shared cell/title/X helpers
// ============================================================================

fn xy_row_count(xy: &XyTable) -> usize {
    column_row_count(&xy.data_sets, xy.x_cells.len().max(xy.row_titles.len()))
}

fn count_var_occupied(var: &VariableColumn, rows: usize) -> usize {
    var.cells.iter().take(rows).filter(|c| is_occupied(c)).count()
}

fn fill_mv_label_row_titles(
    mv: &MultipleVariablesTable,
    label_col: usize,
    row_titles: &mut [String],
    acc: &mut ConversionAcc,
) -> Result<(), TransformError> {
    let mut dropped_labels = 0_usize;
    let label_var = mv.variables.get(label_col);
    for (r, slot) in row_titles.iter_mut().enumerate() {
        let cell = label_var.and_then(|v| v.cells.get(r));
        if let Some(tok) = mv_cell_level_token(cell) {
            validate_title(&tok)?;
            *slot = tok;
            acc.preserved += 1;
        } else if cell.is_some_and(is_occupied) {
            acc.drop_cells(1);
            dropped_labels += 1;
        }
    }
    if dropped_labels > 0 {
        acc.warn(format!("Dropped {dropped_labels} excluded or non-representable label cell(s) when building row titles"));
    }
    Ok(())
}

struct XyRowTitles {
    titles: Vec<String>,
    spacing: Vec<Option<f64>>,
    x_used_as_label: bool,
}

fn build_xy_row_titles(xy: &XyTable, rows: usize) -> Result<XyRowTitles, TransformError> {
    let mut titles = Vec::with_capacity(rows);
    let mut spacing = Vec::with_capacity(rows);
    let mut x_used_as_label = false;
    for r in 0..rows {
        let x_val = xy_x_value_at_row(xy, r);
        spacing.push(x_val);
        let explicit = xy.row_titles.get(r).map(|s| s.trim()).filter(|s| !s.is_empty());
        let lbl = match (explicit, x_val) {
            (Some(s), _) => s.to_owned(),
            (None, Some(v)) => {
                x_used_as_label = true;
                format_normalized_f64(v)
            }
            (None, None) => String::new(),
        };
        validate_title(&lbl)?;
        titles.push(lbl);
    }
    Ok(XyRowTitles { titles, spacing, x_used_as_label })
}

fn format_normalized_f64(v: f64) -> String {
    let norm = normalize_zero(v);
    format!("{norm}")
}

fn resized_titles(src: &[String], rows: usize) -> Vec<String> {
    let mut out: Vec<String> = src.iter().take(rows).cloned().collect();
    if out.len() < rows {
        out.resize(rows, String::new());
    }
    out
}

fn count_excluded_generated_x(xy: &XyTable, rows: usize) -> usize {
    (0..rows).filter(|&r| xy.x_cells.get(r).and_then(|s| s.first()).is_some_and(|c| c.excluded)).count()
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
fn xy_materialized_x_cell(xy: &XyTable, row: usize) -> Cell {
    match &xy.x_mode {
        XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => {
            xy.x_cells.get(row).and_then(|subs| subs.first()).cloned().unwrap_or_default()
        }
        XColumnMode::GeneratedSequence { start, step, progression } => {
            let excluded = xy.x_cells.get(row).and_then(|subs| subs.first()).is_some_and(|c| c.excluded);
            let val = match progression {
                SequenceProgression::Arithmetic => *start + (row as f64) * *step,
                SequenceProgression::Geometric => *start * step.powi(row.min(i32::MAX as usize) as i32),
            };
            if val.is_finite() { Cell { value: CellValue::Number(val), excluded } } else { Cell { value: CellValue::Empty, excluded } }
        }
    }
}

fn xy_x_value_at_row(xy: &XyTable, row: usize) -> Option<f64> {
    xy_materialized_x_cell(xy, row).active_number()
}

#[cfg(test)]
mod conversion_tests {
    use curvebook_doc::{
        Cell, CellCoord, DataSheet, DocError, GroupedTable, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion,
        MAX_SUBCOLUMNS, SequenceProgression, SheetCellRange, SubcolumnMode, TableArchetype, ThreeWayColumnGrouping, VariableRole, XColumnMode,
        XyTable,
    };

    use super::{ConversionPreview, TargetArchetypeKind as K, convert_datasheet_archetype as conv, preview_datasheet_conversion as prev};
    use crate::error::TransformError;
    use crate::test_helpers as th;

    fn assert_lossy(p: &ConversionPreview, min_dropped: usize) {
        assert!(p.lossy && p.dropped_cells >= min_dropped && !p.warnings.is_empty(), "{p:?}");
    }

    #[test]
    fn aud_04_11_generated_sequence_x_exclusions_preserved_or_flagged_lossy() {
        let mut xy = th::xy_gen_seq(0.0, 10.0, SequenceProgression::Arithmetic, SubcolumnMode::Single, 1, 3);
        xy.data_sets[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)], vec![Cell::number(3.0)]].into();
        let mut sheet = DataSheet::new("xy-gen-excl", "GenSeq", TableArchetype::Xy(xy)).unwrap();
        sheet.set_x_or_time_excluded(1, 0, true).unwrap();

        for k in [K::Column, K::MultipleVariables] {
            let (out, p) = conv(&sheet, k, false).unwrap();
            assert!(!p.lossy && out.cell(CellCoord::new(1, 0, 0)).unwrap().excluded, "{k:?}");
        }
        for k in [K::Grouped, K::Contingency] {
            assert_lossy(&prev(&sheet, k).unwrap(), 1);
            assert!(matches!(conv(&sheet, k, false), Err(TransformError::InvalidSpec { .. })));
        }
    }

    #[test]
    fn aud_04_29_crosstab_rejects_above_2_to_53_and_sum_overflow() {
        let cat = Some(VariableRole::Categorical);
        let mk = |cnt: &[f64]| {
            th::mv_sheet("mv", &[("RowFac", cat, th::texts(&["A", "A"])), ("ColFac", cat, th::texts(&["X", "X"])), ("Count", None, th::nums(cnt))])
        };
        assert!(matches!(conv(&mk(&[9_007_199_254_740_992.0, 1.0]), K::Contingency, true), Err(TransformError::InvalidInput { .. })));
        assert!(matches!(
            conv(&mk(&[18_446_744_073_709_551_616.0, 0.0]), K::Contingency, true),
            Err(TransformError::Doc(DocError::InvalidCellValue { .. }))
        ));
    }

    #[test]
    fn aud_04_33_xy_reps_blank_title_uses_fallback_and_locks_group_categorical() {
        let mut xy =
            XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::RawReplicates(2), 1, 2).unwrap();
        xy.data_sets[0].title = String::new();
        xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
        xy.data_sets[0].cells = vec![th::nums(&[10.0, 11.0]), th::nums(&[20.0, 21.0])].into();
        let s = DataSheet::new("xy-blank", "BlankTitle", TableArchetype::Xy(xy)).unwrap();
        let (mv_s, p) = conv(&s, K::MultipleVariables, false).unwrap();
        assert!(!p.lossy);
        let mv = th::as_mv(&mv_s);
        assert_eq!((mv.variables[1].role, mv.variables[1].role_inferred), (VariableRole::Categorical, false));
        assert!(mv.variables[1].cells.iter().all(|c| c.active_text() == Some("A")));

        let (xy_rt, rt_p) = conv(&mv_s, K::Xy, false).unwrap();
        assert!(!rt_p.lossy);
        assert_eq!(th::as_xy(&xy_rt).active_xy_pairs(0), vec![(1.0, 10.0), (1.0, 11.0), (2.0, 20.0), (2.0, 21.0)]);
    }

    #[test]
    fn aud_04_34_grouped_three_way_and_spacing_loss_flagged_lossy() {
        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 4, 2).unwrap();
        (grp.row_titles, grp.row_numeric_spacing) = (vec![String::from("Low"), String::from("High")], Some(vec![Some(1.0), Some(10.0)]));
        grp.three_way_grouping = Some(ThreeWayColumnGrouping {
            factor_1_name: String::from("Drug"),
            factor_1_levels: [String::from("Vehicle"), String::from("Active")],
            factor_2_name: String::from("Sex"),
            factor_2_levels: [String::from("F"), String::from("M")],
        });
        for ds in &mut grp.data_sets {
            ds.cells = vec![vec![Cell::number(5.0)], vec![Cell::number(6.0)]].into();
        }
        let s = DataSheet::new("grp-3way", "3Way", TableArchetype::Grouped(grp)).unwrap();
        for k in [K::Column, K::Xy, K::MultipleVariables, K::Contingency] {
            assert_lossy(&prev(&s, k).unwrap(), 0);
            assert!(matches!(conv(&s, k, false), Err(TransformError::InvalidSpec { .. })));
        }
    }

    #[test]
    fn aud_04_35_and_44_mv_xy_text_y_consistency_warnings_and_duplicate_rep_ordering() {
        let y = vec![Cell::number(10.0), Cell::text("BLQ")];
        let s = th::mv_sheet("mv-blq", &[("Dose", None, th::nums(&[1.0, 2.0])), ("Response", Some(VariableRole::Continuous), y)]);
        let (xy_s, p) = conv(&s, K::Xy, false).unwrap();
        assert!(!p.lossy && th::as_xy(&xy_s).data_sets[0].cells[1][0].active_text() == Some("BLQ"));

        let mut xy_gen = th::xy_gen_seq(1.0, 2.0, SequenceProgression::Arithmetic, SubcolumnMode::Single, 1, 2);
        xy_gen.data_sets[0].cells = vec![vec![Cell::number(4.0)], vec![Cell::number(9.0)]].into();
        assert_lossy(&prev(&DataSheet::new("xy-gen-cnt", "GenCnt", TableArchetype::Xy(xy_gen)).unwrap(), K::Contingency).unwrap(), 0);

        let cat = Some(VariableRole::Categorical);
        let cols = [
            ("Dose", cat, th::texts(&["1", "1"])),
            ("Arm", cat, th::texts(&["A", "A"])),
            ("Replicate", None, th::nums(&[2.0, 2.0])),
            ("Value", None, th::nums(&[100.0, 200.0])),
        ];
        let mut s_dup = th::mv_sheet("mv-dup-rep", &cols);
        let (grp_dup, dup_p) = conv(&s_dup, K::Grouped, false).unwrap();
        let row0 = &th::as_grp(&grp_dup).data_sets[0].cells[0];
        assert!(row0[0].is_empty() && row0[1].active_number() == Some(100.0) && row0[2].active_number() == Some(200.0));
        assert!(dup_p.warnings.iter().any(|w| w.contains("collision")));

        s_dup.linked_regions.push(LinkedDataRegion {
            id: String::from("l1"),
            spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: ImportFilterSpec::default(), placement: ImportPlacementSpec::default() },
            target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
            provenance_summary: String::from("test"),
            owned_cells: None,
        });
        let lnk_p = prev(&s_dup, K::Grouped).unwrap();
        assert!(!lnk_p.lossy && lnk_p.warnings.iter().any(|w| w.contains("linked data region")));
    }

    #[test]
    fn aud_04_22_grouped_and_xy_to_mv_reject_over_max_rows_before_allocating_tuples() {
        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(250), 10, 500).unwrap();
        let mut xy =
            XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::RawReplicates(250), 10, 500)
                .unwrap();
        for ds in grp.data_sets.iter_mut().chain(xy.data_sets.iter_mut()) {
            for r in 0..500 {
                ds.cells[r][0] = Cell::number(1.0);
            }
        }
        for arch in [TableArchetype::Grouped(grp), TableArchetype::Xy(xy)] {
            let s = DataSheet::new("big-mv", "Big", arch).unwrap();
            assert!(matches!(prev(&s, K::MultipleVariables), Err(TransformError::Doc(DocError::TooManyRows { .. }))));
        }
    }

    #[test]
    fn aud_04_35_all_drop_paths_emit_non_empty_warnings() {
        let c_g = vec![Cell::text("Ctrl"), Cell::empty()];
        let s_col = th::mv_sheet("mv-drop", &[("Group", Some(VariableRole::Categorical), c_g), ("Val", None, th::nums(&[1.0, 2.0]))]);
        assert_lossy(&prev(&s_col, K::Column).unwrap(), 1);

        let c_x = vec![Cell::number(1.0), Cell::text("bad_x")];
        let s_xy = th::mv_sheet("mv-xy", &[("X", Some(VariableRole::Continuous), c_x), ("Y", None, th::nums(&[10.0, 20.0]))]);
        let p_xy = prev(&s_xy, K::Xy).unwrap();
        assert!(p_xy.lossy && p_xy.dropped_cells == 1 && !p_xy.warnings.is_empty());

        let mut xy_gen = th::xy_gen_seq(1.0, 2.0, SequenceProgression::Arithmetic, SubcolumnMode::Single, 1, 2);
        xy_gen.row_titles = vec![String::from("R1"), String::from("R2")];
        xy_gen.data_sets[0].cells = vec![vec![Cell::number(4.0)], vec![Cell::number(9.0)]].into();
        assert_lossy(&prev(&DataSheet::new("xy-gen-titled", "GenTitled", TableArchetype::Xy(xy_gen)).unwrap(), K::Contingency).unwrap(), 0);
    }

    #[test]
    fn aud_04_11_and_22_overflowing_excluded_generated_sequence_x_with_replicates_no_panic() {
        let mut xy = th::xy_gen_seq(1e308, 10.0, SequenceProgression::Geometric, SubcolumnMode::RawReplicates(2), 1, 3);
        xy.row_titles = vec![String::from("R0"), String::from("R1"), String::from("R2")];
        (xy.data_sets[0].cells[0], xy.data_sets[0].cells[1]) = (th::nums(&[1.0, 2.0]), th::nums(&[10.0, 20.0]));
        let mut sheet = DataSheet::new("xy-gen-ovf", "GenOvf", TableArchetype::Xy(xy)).unwrap();
        sheet.set_x_or_time_excluded(1, 0, true).unwrap();
        sheet.set_x_or_time_excluded(2, 0, true).unwrap();

        let (mv_sheet, p) = conv(&sheet, K::MultipleVariables, false).unwrap();
        assert!(!p.lossy);
        let mv = th::as_mv(&mv_sheet);
        assert_eq!((mv.row_count(), mv.row_titles[4].as_str()), (5, "R2"));
        assert!(mv.variables[0].cells[2].excluded && mv.variables[0].cells[3].excluded && mv.variables[0].cells[4].excluded);
    }

    #[test]
    fn aud_04_44_duplicate_replicate_collisions_fail_fast_at_max_subcolumns() {
        let (n, cat) = (MAX_SUBCOLUMNS + 2_000, Some(VariableRole::Categorical));
        let cols = [
            ("Dose", cat, vec![Cell::text("1"); n]),
            ("Arm", cat, vec![Cell::text("A"); n]),
            ("Replicate", None, vec![Cell::number(1.0); n]),
            ("Value", None, vec![Cell::number(5.0); n]),
        ];
        let err = prev(&th::mv_sheet("mv-dup-ovf", &cols), K::Grouped).unwrap_err();
        assert!(matches!(err, TransformError::Doc(DocError::TooManySubcolumns { .. })), "got {err:?}");
    }

    #[test]
    fn grouped_reps_to_mv_flags_mixed_fixed_and_automatic_decimals_lossy() {
        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).unwrap();
        grp.data_sets[0].title = String::from("G1");
        grp.data_sets[0].display_decimals = Some(2);
        grp.data_sets[0].cells = vec![th::nums(&[1.25, 1.5]), th::nums(&[2.25, 2.5])].into();
        grp.data_sets[1].title = String::from("G2");
        grp.data_sets[1].display_decimals = None;
        grp.data_sets[1].cells = vec![th::nums(&[3.125, 3.375]), th::nums(&[4.125, 4.375])].into();
        let sheet = DataSheet::new("grp-dec", "MixedDec", TableArchetype::Grouped(grp)).unwrap();

        let preview = prev(&sheet, K::MultipleVariables).unwrap();
        assert!(preview.lossy, "mixed fixed + Automatic display_decimals must be lossy");
        assert!(preview.warnings.iter().any(|w| w.contains("display_decimals")), "expected display_decimals warning, got {:?}", preview.warnings);
        assert!(conv(&sheet, K::MultipleVariables, false).is_err(), "allow_lossy=false must reject mixed decimals");

        let (converted, _) = conv(&sheet, K::MultipleVariables, true).unwrap();
        let mv = th::as_mv(&converted);
        assert_eq!(mv.variables[3].display_decimals, None, "Value column must remain Automatic when input precisions differ");
    }

    #[test]
    fn xy_reps_to_mv_flags_same_titled_series_pooling_lossy() {
        let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 2).unwrap();
        xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
        xy.data_sets[0].title = String::from("Control");
        xy.data_sets[0].cells = vec![th::nums(&[10.0, 12.0]), th::nums(&[20.0, 22.0])].into();
        xy.data_sets[1].title = String::from("Control");
        xy.data_sets[1].cells = vec![th::nums(&[100.0, 102.0]), th::nums(&[200.0, 202.0])].into();
        let sheet = DataSheet::new("xy-dup-title", "DupTitle", TableArchetype::Xy(xy)).unwrap();

        let preview = prev(&sheet, K::MultipleVariables).unwrap();
        assert!(preview.lossy, "same-titled XY series must be marked lossy before pooling into one Group");
        assert!(preview.warnings.iter().any(|w| w.contains("Control")), "expected duplicate title warning, got {:?}", preview.warnings);
        assert!(conv(&sheet, K::MultipleVariables, false).is_err(), "allow_lossy=false must block silent pooling");

        let (converted, _) = conv(&sheet, K::MultipleVariables, true).unwrap();
        let mv = th::as_mv(&converted);
        assert_eq!(mv.row_count(), 8);
    }

    #[test]
    fn xy_reps_to_mv_preserves_shared_y_display_decimals_and_warns_when_mixed() {
        let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 2).unwrap();
        xy.x_display_decimals = Some(2);
        xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
        xy.data_sets[0].title = String::from("Control");
        xy.data_sets[0].display_decimals = Some(4);
        xy.data_sets[0].cells = vec![th::nums(&[1.1234, 1.2345]), th::nums(&[2.1234, 2.2345])].into();
        xy.data_sets[1].title = String::from("Treated");
        xy.data_sets[1].display_decimals = Some(4);
        xy.data_sets[1].cells = vec![th::nums(&[3.1234, 3.2345]), th::nums(&[4.1234, 4.2345])].into();
        let sheet = DataSheet::new("xy-dec-shared", "SharedDec", TableArchetype::Xy(xy.clone())).unwrap();

        let (converted, preview) = conv(&sheet, K::MultipleVariables, false).unwrap();
        assert!(!preview.lossy, "shared Y display_decimals should convert losslessly");
        let mv = th::as_mv(&converted);
        assert_eq!(mv.variables[0].display_decimals, Some(2));
        assert_eq!(mv.variables[3].display_decimals, Some(4));

        xy.data_sets[1].display_decimals = None;
        let mixed_sheet = DataSheet::new("xy-dec-mixed", "MixedDec", TableArchetype::Xy(xy)).unwrap();
        let mixed_preview = prev(&mixed_sheet, K::MultipleVariables).unwrap();
        assert!(mixed_preview.lossy, "mixed Y display_decimals must be flagged lossy");
        assert!(mixed_preview.warnings.iter().any(|w| w.contains("display_decimals")));
    }
}
