use std::collections::{BTreeMap, HashSet};

use curvebook_doc::{
    Cell, CellCoord, CellValue, DataSetColumn, MultipleVariablesTable, SequenceProgression, TableArchetype, VariableColumn, VariableRole,
    VariableSource, XColumnMode, XyTable, validate_title,
};
use curvebook_math::normalize_zero;

use crate::error::TransformError;
use crate::sheet_helpers::{is_occupied, mv_cell_level_token, mv_row_count, set_dataset_cell, set_mv_cell};

pub(super) type SlottedBucketMap<T> = BTreeMap<(usize, usize), Vec<(usize, usize, T)>>;

pub(super) struct ConversionAcc<'a> {
    pub(super) tracked: &'a HashSet<CellCoord>,
    pub(super) coord_map: BTreeMap<CellCoord, CellCoord>,
    pub(super) preserved: usize,
    pub(super) dropped: usize,
    pub(super) warnings: Vec<String>,
    pub(super) schema_lossy: bool,
}

impl<'a> ConversionAcc<'a> {
    pub(super) fn new(tracked: &'a HashSet<CellCoord>) -> Self {
        Self { tracked, coord_map: BTreeMap::new(), preserved: 0, dropped: 0, warnings: Vec::new(), schema_lossy: false }
    }

    pub(super) fn record_preserved(&mut self, cell: &Cell) {
        if is_occupied(cell) {
            self.preserved += 1;
        }
    }

    pub(super) fn record_dropped(&mut self, cell: &Cell) {
        if is_occupied(cell) {
            self.dropped += 1;
        }
    }

    pub(super) fn drop_cells(&mut self, count: usize) {
        if count > 0 {
            self.dropped += count;
            self.schema_lossy = true;
        }
    }

    pub(super) fn drop_mv_columns(&mut self, mv: &MultipleVariablesTable, cols: impl IntoIterator<Item = usize>, rows: usize) -> bool {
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

    pub(super) fn warn(&mut self, msg: impl Into<String>) {
        self.warnings.push(msg.into());
    }

    pub(super) fn warn_lossy(&mut self, msg: impl Into<String>) {
        self.schema_lossy = true;
        self.warnings.push(msg.into());
    }

    pub(super) fn map_coord(&mut self, src: CellCoord, dst: CellCoord) {
        if !self.tracked.is_empty() && self.tracked.contains(&src) {
            self.coord_map.insert(src, dst);
        }
    }
}

/// Shared dataset/subcolumn copier and unpacker keeping `CellCoord` remapping and
/// occupied/dropped cell accounting consistent across all pairwise converters.
pub(super) struct DataSetSubcolumnUnpacker<'a, 't> {
    acc: &'a mut ConversionAcc<'t>,
    rows: usize,
}

impl<'a, 't> DataSetSubcolumnUnpacker<'a, 't> {
    pub(super) const fn new(acc: &'a mut ConversionAcc<'t>, rows: usize) -> Self {
        Self { acc, rows }
    }

    pub(super) fn copy_direct(
        &mut self,
        src: &[DataSetColumn],
        dst: &mut [DataSetColumn],
        src_col_offset: usize,
        dst_col_offset: usize,
        subs: usize,
    ) {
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

    pub(super) fn copy_primary_only(&mut self, src: &[DataSetColumn], dst: &mut [DataSetColumn], dst_col_offset: usize) -> bool {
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

    pub(super) fn unpack_to_mv(&mut self, src: &[DataSetColumn], mv: &mut MultipleVariablesTable, dst_col_offset: usize, subs: usize) {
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

    pub(super) fn copy_mv_vars_to_datasets(&mut self, mv: &MultipleVariablesTable, src_indices: &[usize], dst: &mut [DataSetColumn]) {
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
pub(super) struct LevelInterner {
    pub(super) levels: Vec<String>,
    pub(super) index: BTreeMap<String, usize>,
}

impl LevelInterner {
    pub(super) fn intern(&mut self, token: String) -> usize {
        if let Some(&idx) = self.index.get(&token) {
            idx
        } else {
            let idx = self.levels.len();
            self.index.insert(token.clone(), idx);
            self.levels.push(token);
            idx
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    pub(super) fn into_levels(self) -> Vec<String> {
        self.levels
    }
}

pub(super) struct MvPartition {
    pub(super) rows: usize,
    pub(super) cat_cols: Vec<usize>,
    pub(super) label_cols: Vec<usize>,
    pub(super) num_cols: Vec<usize>,
}

impl MvPartition {
    pub(super) fn from_table(mv: &MultipleVariablesTable) -> Result<Self, TransformError> {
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

pub(super) fn count_archetype_cells(arch: &TableArchetype, pred: impl Fn(&Cell) -> bool) -> usize {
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

pub(super) fn column_row_count(cols: &[DataSetColumn], row_titles_len: usize) -> usize {
    cols.iter().map(DataSetColumn::row_count).max().unwrap_or(row_titles_len).max(row_titles_len)
}

pub(super) fn has_non_empty_title(titles: &[String]) -> bool {
    titles.iter().any(|s| !s.trim().is_empty())
}

pub(super) fn require_non_empty_datasets(data_sets: &[DataSetColumn], msg: &str) -> Result<(), TransformError> {
    if data_sets.is_empty() {
        return Err(TransformError::InvalidInput { message: msg.to_owned() });
    }
    Ok(())
}

// ============================================================================
// Column <-> Grouped
// ============================================================================

pub(super) fn xy_row_count(xy: &XyTable) -> usize {
    column_row_count(&xy.data_sets, xy.x_cells.len().max(xy.row_titles.len()))
}

pub(super) fn count_var_occupied(var: &VariableColumn, rows: usize) -> usize {
    var.cells.iter().take(rows).filter(|c| is_occupied(c)).count()
}

pub(super) fn fill_mv_label_row_titles(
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

pub(super) struct XyRowTitles {
    pub(super) titles: Vec<String>,
    pub(super) spacing: Vec<Option<f64>>,
    pub(super) x_used_as_label: bool,
}

pub(super) fn build_xy_row_titles(xy: &XyTable, rows: usize) -> Result<XyRowTitles, TransformError> {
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

pub(super) fn format_normalized_f64(v: f64) -> String {
    let norm = normalize_zero(v);
    format!("{norm}")
}

pub(super) fn resized_titles(src: &[String], rows: usize) -> Vec<String> {
    let mut out: Vec<String> = src.iter().take(rows).cloned().collect();
    if out.len() < rows {
        out.resize(rows, String::new());
    }
    out
}

pub(super) fn count_excluded_generated_x(xy: &XyTable, rows: usize) -> usize {
    (0..rows).filter(|&r| xy.x_cells.get(r).and_then(|s| s.first()).is_some_and(|c| c.excluded)).count()
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
pub(super) fn xy_materialized_x_cell(xy: &XyTable, row: usize) -> Cell {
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

pub(super) fn xy_x_value_at_row(xy: &XyTable, row: usize) -> Option<f64> {
    xy_materialized_x_cell(xy, row).active_number()
}
