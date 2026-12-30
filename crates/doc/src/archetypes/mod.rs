//! The eight typed scientific data-table archetypes (`XyTable`, `ColumnTable`, `GroupedTable`,
//! `ContingencyTable`, `SurvivalTable`, `PartsOfWholeTable`, `MultipleVariablesTable`,
//! `NestedTable`) and their unified [`TableArchetype`] sum type (`docs/implementation/data-tables-and-transforms.md` §2).

macro_rules! validated_serde_struct {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $(
                $(#[$fmeta:meta])*
                pub $field:ident: $ty:ty,
            )*
        }
        validate = |$self_ident:ident| $validate:expr;
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, serde::Serialize)]
        pub struct $name {
            $(
                $(#[$fmeta])*
                pub $field: $ty,
            )*
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                #[derive(serde::Deserialize)]
                struct Raw {
                    $(
                        $(#[$fmeta])*
                        $field: $ty,
                    )*
                }
                let raw = Raw::deserialize(deserializer)?;
                let $self_ident = Self { $($field: raw.$field),* };
                $validate.map_err(serde::de::Error::custom)?;
                Ok($self_ident)
            }
        }
    };
}

mod categorical;
mod column_grouped;
mod common;
mod multivariate;
mod nested;
mod xy;

pub use categorical::{ContingencyTable, PartsOfWholeTable, SliceFraction, SurvivalObservation, SurvivalStatus, SurvivalTable};
pub use column_grouped::{ColumnDesignHint, ColumnTable, GroupedTable, PairedRowsReport, ThreeWayColumnGrouping};
pub use common::{CellCoord, DataSetColumn, SequenceProgression, default_column_label};
pub use multivariate::{
    CategoricalLevelSummary, LevelOrderKind, LevelOrderSpec, MAX_CALCULATED_FORMULA_BYTES, MultipleVariablesTable, VariableColumn, VariableRole,
    VariableSource, natural_case_insensitive_cmp,
};
pub(crate) use nested::format_nested_subcolumn_title;
pub use nested::{NestedGroupColumn, NestedTable};
pub use xy::{XColumnMode, XyTable};

use crate::TableKind;
use crate::cell::{Cell, SubcolumnMode};
use crate::error::{DocError, validate_cell_grid};

// ============================================================================
// Unified TableArchetype Sum Type
// ============================================================================

/// Strongly typed table payload carried by every [`crate::DataSheet`] (`docs/implementation/data-tables-and-transforms.md` §1.1 & §2).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TableArchetype {
    /// Continuous *X* vs one or more *Y* response series ([`XyTable`]).
    Xy(XyTable),
    /// One-way group comparison columns ([`ColumnTable`]).
    Column(ColumnTable),
    /// Two-way or `2 × 2 × K` three-way factorial table ([`GroupedTable`]).
    Grouped(GroupedTable),
    /// Non-negative integer count cross-tabulation ([`ContingencyTable`]).
    Contingency(ContingencyTable),
    /// Elapsed-time and event/censoring survival table ([`SurvivalTable`]).
    Survival(SurvivalTable),
    /// Non-negative categorical slice proportions ([`PartsOfWholeTable`]).
    PartsOfWhole(PartsOfWholeTable),
    /// Multivariate tidy observation dataframe ([`MultipleVariablesTable`]).
    MultipleVariables(MultipleVariablesTable),
    /// Hierarchical treatment -> biological unit -> technical replicate table ([`NestedTable`]).
    Nested(NestedTable),
}

impl TableArchetype {
    /// Number of raw values behind each summary a graph draws for data set `index`: one entry for a
    /// column, one per row for grouped and XY tables, and the number of experimental units for a
    /// nested group. `None` when the table stores entered summaries or has no such data set.
    #[must_use]
    pub fn raw_group_sizes(&self, index: usize) -> Option<Vec<usize>> {
        let active = |cells: &[crate::Cell]| cells.iter().filter(|c| c.active_number().is_some()).count();
        match self {
            Self::Column(t) if !t.subcolumn_mode.is_pre_summarized() => Some(vec![t.data_sets.get(index)?.cells.iter().map(|row| active(row)).sum()]),
            Self::Grouped(t) if !t.subcolumn_mode.is_pre_summarized() => Some(t.data_sets.get(index)?.cells.iter().map(|row| active(row)).collect()),
            Self::Xy(t) if !t.y_subcolumn_mode.is_pre_summarized() => Some(t.data_sets.get(index)?.cells.iter().map(|row| active(row)).collect()),
            Self::Nested(t) => Some(vec![t.groups.get(index)?.active_unit_count()]),
            _ => None,
        }
    }

    /// Discriminant [`TableKind`] for this archetype.
    #[must_use]
    pub const fn kind(&self) -> TableKind {
        match self {
            Self::Xy(_) => TableKind::Xy,
            Self::Column(_) => TableKind::Column,
            Self::Grouped(_) => TableKind::Grouped,
            Self::Contingency(_) => TableKind::Contingency,
            Self::Survival(_) => TableKind::Survival,
            Self::PartsOfWhole(_) => TableKind::PartsOfWhole,
            Self::MultipleVariables(_) => TableKind::MultipleVariables,
            Self::Nested(_) => TableKind::Nested,
        }
    }

    /// Primary data-set [`SubcolumnMode`] for table families that support subcolumn summary modes
    /// (`Xy`, `Column`, `Grouped`); `None` for families without summary subcolumn modes.
    #[must_use]
    pub const fn primary_subcolumn_mode(&self) -> Option<SubcolumnMode> {
        match self {
            Self::Xy(t) => Some(t.y_subcolumn_mode),
            Self::Column(t) => Some(t.subcolumn_mode),
            Self::Grouped(t) => Some(t.subcolumn_mode),
            Self::Contingency(_) | Self::Survival(_) | Self::PartsOfWhole(_) | Self::MultipleVariables(_) | Self::Nested(_) => None,
        }
    }

    /// Validate rectangular row/subcolumn invariants, subcolumn mode rules, and dimension caps.
    pub fn validate(&self) -> Result<(), DocError> {
        match self {
            Self::Xy(t) => t.validate(),
            Self::Column(t) => t.validate(),
            Self::Grouped(t) => t.validate(),
            Self::Contingency(t) => t.validate(),
            Self::Survival(t) => t.validate(),
            Self::PartsOfWhole(t) => t.validate(),
            Self::MultipleVariables(t) => t.validate(),
            Self::Nested(t) => t.validate(),
        }
    }

    /// Number of logical rows in the table.
    #[must_use]
    pub fn row_count(&self) -> usize {
        match self {
            Self::Xy(t) => t.row_count(),
            Self::Column(t) => t.row_count(),
            Self::Grouped(t) => t.row_count(),
            Self::Contingency(t) => t.row_count(),
            Self::Survival(t) => t.row_count(),
            Self::PartsOfWhole(t) => t.row_count(),
            Self::MultipleVariables(t) => t.row_count(),
            Self::Nested(t) => t.row_count(),
        }
    }

    /// Borrow the slice of [`DataSetColumn`] columns for the six data-set-backed archetypes
    /// (`Xy`, `Column`, `Grouped`, `Contingency`, `Survival`, `PartsOfWhole`); returns `None` for
    /// `MultipleVariables` and `Nested`.
    #[must_use]
    pub fn data_set_columns(&self) -> Option<&[DataSetColumn]> {
        match self {
            Self::Xy(t) => Some(&t.data_sets),
            Self::Column(t) => Some(&t.data_sets),
            Self::Grouped(t) => Some(&t.data_sets),
            Self::Contingency(t) => Some(&t.data_sets),
            Self::Survival(t) => Some(&t.cohorts),
            Self::PartsOfWhole(t) => Some(&t.data_sets),
            Self::MultipleVariables(_) | Self::Nested(_) => None,
        }
    }

    /// Mutably borrow the slice of [`DataSetColumn`] columns for the six data-set-backed archetypes
    /// (`Xy`, `Column`, `Grouped`, `Contingency`, `Survival`, `PartsOfWhole`); returns `None` for
    /// `MultipleVariables` and `Nested`.
    #[must_use]
    pub fn data_set_columns_mut(&mut self) -> Option<&mut [DataSetColumn]> {
        match self {
            Self::Xy(t) => Some(&mut t.data_sets),
            Self::Column(t) => Some(&mut t.data_sets),
            Self::Grouped(t) => Some(&mut t.data_sets),
            Self::Contingency(t) => Some(&mut t.data_sets),
            Self::Survival(t) => Some(&mut t.cohorts),
            Self::PartsOfWhole(t) => Some(&mut t.data_sets),
            Self::MultipleVariables(_) | Self::Nested(_) => None,
        }
    }

    /// Number of primary data-set / cohort / variable / group columns.
    #[must_use]
    pub fn column_count(&self) -> usize {
        if let Some(cols) = self.data_set_columns() {
            return cols.len();
        }
        match self {
            Self::MultipleVariables(t) => t.variables.len(),
            Self::Nested(t) => t.groups.len(),
            Self::Xy(_) | Self::Column(_) | Self::Grouped(_) | Self::Contingency(_) | Self::Survival(_) | Self::PartsOfWhole(_) => 0,
        }
    }

    /// Raw column title for primary data-set / cohort / variable / group column `col`,
    /// or `None` when `col` is out of bounds.
    #[must_use]
    pub fn column_title(&self, col: usize) -> Option<&str> {
        if let Some(cols) = self.data_set_columns() {
            return cols.get(col).map(|c| c.title.as_str());
        }
        match self {
            Self::MultipleVariables(t) => t.variables.get(col).map(|v| v.title.as_str()),
            Self::Nested(t) => t.groups.get(col).map(|g| g.title.as_str()),
            Self::Xy(_) | Self::Column(_) | Self::Grouped(_) | Self::Contingency(_) | Self::Survival(_) | Self::PartsOfWhole(_) => None,
        }
    }

    /// Borrow the row-title slice (`slice_labels` for [`TableArchetype::PartsOfWhole`],
    /// `row_titles` for all other archetypes).
    #[must_use]
    pub fn row_titles(&self) -> &[String] {
        match self {
            Self::Xy(t) => &t.row_titles,
            Self::Column(t) => &t.row_titles,
            Self::Grouped(t) => &t.row_titles,
            Self::Contingency(t) => &t.row_titles,
            Self::Survival(t) => &t.row_titles,
            Self::PartsOfWhole(t) => &t.slice_labels,
            Self::MultipleVariables(t) => &t.row_titles,
            Self::Nested(t) => &t.row_titles,
        }
    }

    /// Mutable counterpart of [`Self::row_titles`].
    pub fn row_titles_mut(&mut self) -> &mut Vec<String> {
        match self {
            Self::Xy(t) => &mut t.row_titles,
            Self::Column(t) => &mut t.row_titles,
            Self::Grouped(t) => &mut t.row_titles,
            Self::Contingency(t) => &mut t.row_titles,
            Self::Survival(t) => &mut t.row_titles,
            Self::PartsOfWhole(t) => &mut t.slice_labels,
            Self::MultipleVariables(t) => &mut t.row_titles,
            Self::Nested(t) => &mut t.row_titles,
        }
    }

    /// Raw row title (or slice label for [`TableArchetype::PartsOfWhole`]) at `row`, if present.
    #[must_use]
    pub fn row_title(&self, row: usize) -> Option<&str> {
        self.row_titles().get(row).map(String::as_str)
    }

    /// Resolve the [`crate::CellParseMode`] for newly entered, pasted, or imported cells in
    /// column `col` (`docs/design-philosophy.md` §1.1, `DP4`, `R36.8`).
    ///
    /// `MultipleVariables` columns with [`VariableRole::Categorical`] or [`VariableRole::Label`]
    /// preserve entered/pasted/imported text verbatim (`LiteralText`), except that plain numbers stay
    /// numbers while the categorical role is only inferred (`InferredText`); numeric/continuous/count/
    /// survival/calculated columns parse numbers and `*` exclusions (`Numeric`).
    #[must_use]
    pub fn column_parse_mode(&self, col: usize) -> crate::cell::CellParseMode {
        match self {
            Self::MultipleVariables(mv) => mv.variables.get(col).map_or(crate::cell::CellParseMode::Numeric, |v| match v.role {
                VariableRole::Categorical if v.role_inferred => crate::cell::CellParseMode::InferredText,
                VariableRole::Categorical | VariableRole::Label => crate::cell::CellParseMode::LiteralText,
                VariableRole::Continuous | VariableRole::Calculated => crate::cell::CellParseMode::Numeric,
            }),
            Self::Xy(_) | Self::Column(_) | Self::Grouped(_) | Self::Contingency(_) | Self::Survival(_) | Self::PartsOfWhole(_) | Self::Nested(_) => {
                crate::cell::CellParseMode::Numeric
            }
        }
    }

    /// Read a data-set / variable cell by `(row, col, subcol)`.
    #[must_use]
    pub fn data_cell(&self, coord: CellCoord) -> Option<&Cell> {
        if let Some(cols) = self.data_set_columns() {
            return cols.get(coord.col)?.cell(coord.row, coord.subcol);
        }
        match self {
            Self::MultipleVariables(t) => (coord.subcol == 0).then(|| t.variables.get(coord.col)?.cells.get(coord.row)).flatten(),
            Self::Nested(t) => t.groups.get(coord.col)?.cells.get(coord.row)?.get(coord.subcol),
            Self::Xy(_) | Self::Column(_) | Self::Grouped(_) | Self::Contingency(_) | Self::Survival(_) | Self::PartsOfWhole(_) => None,
        }
    }

    /// Mutably borrow a data-set / variable cell by `(row, col, subcol)`.
    pub fn data_cell_mut(&mut self, coord: CellCoord) -> Option<&mut Cell> {
        match self {
            Self::MultipleVariables(t) => {
                if coord.subcol != 0 {
                    return None;
                }
                t.variables.get_mut(coord.col)?.cells.get_mut(coord.row)
            }
            Self::Nested(t) => t.groups.get_mut(coord.col)?.cells.get_mut(coord.row)?.get_mut(coord.subcol),
            Self::Xy(_) | Self::Column(_) | Self::Grouped(_) | Self::Contingency(_) | Self::Survival(_) | Self::PartsOfWhole(_) => {
                self.data_set_columns_mut()?.get_mut(coord.col)?.cell_mut(coord.row, coord.subcol)
            }
        }
    }

    /// Read an independent `X` (`XyTable`) or elapsed-time (`SurvivalTable`, `subcol == 0`) cell.
    #[must_use]
    pub fn x_or_time_cell(&self, row: usize, subcol: usize) -> Option<&Cell> {
        match self {
            Self::Xy(t) => t.x_cells.get(row)?.get(subcol),
            Self::Survival(t) => (subcol == 0).then(|| t.times.get(row)).flatten(),
            Self::Column(_) | Self::Grouped(_) | Self::Contingency(_) | Self::PartsOfWhole(_) | Self::MultipleVariables(_) | Self::Nested(_) => None,
        }
    }

    /// Mutably borrow an independent `X` (`XyTable`) or elapsed-time (`SurvivalTable`, `subcol == 0`) cell.
    pub fn x_or_time_cell_mut(&mut self, row: usize, subcol: usize) -> Option<&mut Cell> {
        match self {
            Self::Xy(t) => t.x_cells.get_mut(row)?.get_mut(subcol),
            Self::Survival(t) => {
                if subcol != 0 {
                    return None;
                }
                t.times.get_mut(row)
            }
            Self::Column(_) | Self::Grouped(_) | Self::Contingency(_) | Self::PartsOfWhole(_) | Self::MultipleVariables(_) | Self::Nested(_) => None,
        }
    }

    /// Exact number of allocated [`Cell`] slots held across all internal buffers of this archetype
    /// (`G10` single source of truth for import budget checks).
    #[must_use]
    pub fn allocated_cell_slots(&self) -> usize {
        let sum_grid = |rows: &[Vec<Cell>]| rows.iter().map(Vec::len).fold(0usize, usize::saturating_add);
        let dataset_slots = self.data_set_columns().map_or(0, |cols| cols.iter().map(|c| sum_grid(&c.cells)).fold(0usize, usize::saturating_add));
        match self {
            Self::Xy(t) => sum_grid(&t.x_cells).saturating_add(dataset_slots),
            Self::Survival(t) => t.times.len().saturating_add(dataset_slots),
            Self::Column(_) | Self::Grouped(_) | Self::Contingency(_) | Self::PartsOfWhole(_) => dataset_slots,
            Self::MultipleVariables(t) => t.variables.iter().map(|v| v.cells.len()).fold(0usize, usize::saturating_add),
            Self::Nested(t) => t.groups.iter().map(|g| sum_grid(&g.cells)).fold(0usize, usize::saturating_add),
        }
    }

    /// Total number of cells currently marked `excluded == true` across all buffers of this table
    /// (including `XyTable::x_cells` and `SurvivalTable::times`).
    #[must_use]
    pub fn excluded_cell_count(&self) -> usize {
        let dataset_excluded: usize = self
            .data_set_columns()
            .map_or(0, |cols| cols.iter().flat_map(|c| c.cells.iter()).flat_map(|row| row.iter()).filter(|cell| cell.excluded).count());
        match self {
            Self::Xy(t) => t.x_cells.iter().flat_map(|r| r.iter()).filter(|c| c.excluded).count() + dataset_excluded,
            Self::Survival(t) => t.times.iter().filter(|c| c.excluded).count() + dataset_excluded,
            Self::Column(_) | Self::Grouped(_) | Self::Contingency(_) | Self::PartsOfWhole(_) => dataset_excluded,
            Self::MultipleVariables(t) => t.variables.iter().flat_map(|v| v.cells.iter()).filter(|c| c.excluded).count(),
            Self::Nested(t) => t.groups.iter().flat_map(|g| g.cells.iter()).flat_map(|r| r.iter()).filter(|c| c.excluded).count(),
        }
    }

    /// Shift existing rows in `start_row..existing_rows` downward by `insert_rows` inside
    /// pre-grown row storage so newly inserted rows occupy `start_row..start_row + insert_rows`.
    ///
    /// Callers must grow the archetype's row storage to at least `existing_rows + insert_rows`
    /// before invoking this method. Any slice shorter than `existing_rows + insert_rows` is left
    /// untouched; if `insert_rows == 0` or `start_row >= existing_rows`, this is a no-op.
    /// Shift existing rows starting at `start_row` down by `insert_rows` when inserting into `existing_rows`.
    ///
    /// Note: this only shifts cells and row metadata owned directly by [`TableArchetype`]. Callers
    /// holding a [`crate::DataSheet`] should call [`crate::DataSheet::shift_rows_down`] so
    /// sheet-level `exclusion_notes` and `linked_regions` stay aligned with moved rows.
    pub fn shift_rows_down(&mut self, start_row: usize, insert_rows: usize, existing_rows: usize) {
        if insert_rows == 0 || start_row >= existing_rows {
            return;
        }
        let Some(end) = existing_rows.checked_add(insert_rows) else {
            return;
        };
        if let Some(cols) = self.data_set_columns_mut() {
            for ds in cols {
                rotate_rows_down(&mut ds.cells, start_row, insert_rows, end);
            }
        }
        match self {
            Self::Xy(t) => {
                rotate_rows_down(&mut t.x_cells, start_row, insert_rows, end);
                rotate_rows_down(&mut t.row_titles, start_row, insert_rows, end);
            }
            Self::Column(t) => rotate_rows_down(&mut t.row_titles, start_row, insert_rows, end),
            Self::Grouped(t) => {
                rotate_rows_down(&mut t.row_titles, start_row, insert_rows, end);
                if let Some(spacing) = &mut t.row_numeric_spacing {
                    rotate_rows_down(spacing, start_row, insert_rows, end);
                }
            }
            Self::Contingency(t) => rotate_rows_down(&mut t.row_titles, start_row, insert_rows, end),
            Self::Survival(t) => {
                rotate_rows_down(&mut t.times, start_row, insert_rows, end);
                rotate_rows_down(&mut t.row_titles, start_row, insert_rows, end);
            }
            Self::PartsOfWhole(t) => rotate_rows_down(&mut t.slice_labels, start_row, insert_rows, end),
            Self::MultipleVariables(mv) => {
                rotate_rows_down(&mut mv.row_titles, start_row, insert_rows, end);
                for var in &mut mv.variables {
                    rotate_rows_down(&mut var.cells, start_row, insert_rows, end);
                }
            }
            Self::Nested(t) => {
                rotate_rows_down(&mut t.row_titles, start_row, insert_rows, end);
                for grp in &mut t.groups {
                    rotate_rows_down(&mut grp.cells, start_row, insert_rows, end);
                }
            }
        }
    }

    /// Permute all row-indexed storage across this table according to `perm`, where
    /// `new_row` receives the contents previously stored at `old_row = perm[new_row]`.
    ///
    /// Validates that `perm` is a bijection of `0..self.row_count()` prior to mutating any buffer.
    /// When an [`XyTable`] uses [`XColumnMode::GeneratedSequence`] and `perm` is non-identity,
    /// `x_cells` are auto-materialized (preserving exclusion flags) and `x_mode` is converted to
    /// `XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }` so `(X, Y)` pairs remain
    /// paired after reordering.
    ///
    /// Note: callers holding a [`crate::DataSheet`] should call [`crate::DataSheet::permute_rows`]
    /// so `frozen` guards, `exclusion_notes`, and `plate_well_origins` stay aligned.
    pub fn permute_rows(&mut self, perm: &[usize]) -> Result<(), DocError> {
        let row_count = self.row_count();
        validate_row_permutation(self.kind(), perm, row_count)?;
        let is_identity = perm.iter().enumerate().all(|(new_row, &old_row)| new_row == old_row);
        if is_identity {
            return Ok(());
        }
        if let Self::Xy(t) = self
            && matches!(t.x_mode, XColumnMode::GeneratedSequence { .. })
        {
            validate_cell_grid(row_count, t.data_sets.len(), t.y_subcolumn_mode.subcolumn_count(), 1)?;
            let materialized: Vec<Vec<Cell>> = (0..row_count).map(|r| vec![t.materialized_x_cell_at(r)]).collect();
            t.x_cells = materialized.into();
            t.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single };
        }
        if let Some(cols) = self.data_set_columns_mut() {
            for ds in cols {
                permute_vec_by(&mut ds.cells, perm);
            }
        }
        match self {
            Self::Xy(t) => {
                permute_vec_by(&mut t.x_cells, perm);
                permute_vec_by(&mut t.row_titles, perm);
            }
            Self::Column(t) => permute_vec_by(&mut t.row_titles, perm),
            Self::Grouped(t) => {
                permute_vec_by(&mut t.row_titles, perm);
                if let Some(spacing) = &mut t.row_numeric_spacing {
                    permute_vec_by(spacing, perm);
                }
            }
            Self::Contingency(t) => permute_vec_by(&mut t.row_titles, perm),
            Self::Survival(t) => {
                permute_vec_by(&mut t.times, perm);
                permute_vec_by(&mut t.row_titles, perm);
            }
            Self::PartsOfWhole(t) => permute_vec_by(&mut t.slice_labels, perm),
            Self::MultipleVariables(mv) => {
                permute_vec_by(&mut mv.row_titles, perm);
                for var in &mut mv.variables {
                    permute_vec_by(&mut var.cells, perm);
                }
            }
            Self::Nested(t) => {
                permute_vec_by(&mut t.row_titles, perm);
                for grp in &mut t.groups {
                    permute_vec_by(&mut grp.cells, perm);
                }
            }
        }
        Ok(())
    }

    /// Delete the strictly ascending, deduplicated row indices in `deleted_rows_sorted` across
    /// all row-indexed buffers of this archetype.
    ///
    /// When an [`XyTable`] uses [`XColumnMode::GeneratedSequence`] and any deleted row shifts a
    /// surviving row upward, generated X values are materialized into
    /// `XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }` so `(X, Y)` pairs stay
    /// intact; returns `Ok(true)` if generated X was materialized.
    pub fn delete_rows(&mut self, deleted_rows_sorted: &[usize]) -> Result<bool, DocError> {
        if deleted_rows_sorted.is_empty() {
            return Ok(false);
        }
        let row_count = self.row_count();
        for (i, &r) in deleted_rows_sorted.iter().enumerate() {
            if r >= row_count {
                return Err(DocError::InvalidCellValue { archetype: self.kind(), row: r, col: 0, reason: "row index out of bounds" });
            }
            if i > 0 && deleted_rows_sorted.get(i - 1).is_some_and(|&prev| r <= prev) {
                return Err(DocError::InvalidCellValue {
                    archetype: self.kind(),
                    row: r,
                    col: 0,
                    reason: "deleted row indices must be strictly ascending",
                });
            }
        }
        let new_rows = row_count.saturating_sub(deleted_rows_sorted.len());
        let shifts_surviving = deleted_rows_sorted.first().is_some_and(|&first| first < new_rows);
        let mut materialized_generated_x = false;
        if let Self::Xy(t) = self
            && shifts_surviving
            && matches!(t.x_mode, XColumnMode::GeneratedSequence { .. })
        {
            validate_cell_grid(new_rows, t.data_sets.len(), t.y_subcolumn_mode.subcolumn_count(), 1)?;
            let mut materialized = Vec::with_capacity(new_rows);
            for r in 0..row_count {
                if deleted_rows_sorted.binary_search(&r).is_err() {
                    materialized.push(vec![t.materialized_x_cell_at(r)]);
                }
            }
            t.x_cells = materialized.into();
            t.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single };
            materialized_generated_x = true;
        }
        if let Some(cols) = self.data_set_columns_mut() {
            for ds in cols {
                remove_sorted_indices(&mut ds.cells, deleted_rows_sorted);
            }
        }
        match self {
            Self::Xy(t) => {
                if !materialized_generated_x {
                    remove_sorted_indices(&mut t.x_cells, deleted_rows_sorted);
                }
                remove_sorted_indices(&mut t.row_titles, deleted_rows_sorted);
            }
            Self::Column(t) => remove_sorted_indices(&mut t.row_titles, deleted_rows_sorted),
            Self::Grouped(t) => {
                remove_sorted_indices(&mut t.row_titles, deleted_rows_sorted);
                if let Some(spacing) = &mut t.row_numeric_spacing {
                    remove_sorted_indices(spacing, deleted_rows_sorted);
                }
            }
            Self::Contingency(t) => remove_sorted_indices(&mut t.row_titles, deleted_rows_sorted),
            Self::Survival(t) => {
                remove_sorted_indices(&mut t.times, deleted_rows_sorted);
                remove_sorted_indices(&mut t.row_titles, deleted_rows_sorted);
            }
            Self::PartsOfWhole(t) => remove_sorted_indices(&mut t.slice_labels, deleted_rows_sorted),
            Self::MultipleVariables(mv) => {
                remove_sorted_indices(&mut mv.row_titles, deleted_rows_sorted);
                for var in &mut mv.variables {
                    remove_sorted_indices(&mut var.cells, deleted_rows_sorted);
                }
            }
            Self::Nested(t) => {
                remove_sorted_indices(&mut t.row_titles, deleted_rows_sorted);
                for grp in &mut t.groups {
                    remove_sorted_indices(&mut grp.cells, deleted_rows_sorted);
                }
            }
        }
        Ok(materialized_generated_x)
    }

    /// Delete the strictly ascending, deduplicated column indices in `deleted_cols_sorted`.
    ///
    /// Enforces that at least one column remains on every archetype. Returns `Ok(true)` if a
    /// [`GroupedTable::three_way_grouping`] had to be cleared because fewer than 4 columns remain.
    pub fn delete_columns(&mut self, deleted_cols_sorted: &[usize]) -> Result<bool, DocError> {
        if deleted_cols_sorted.is_empty() {
            return Ok(false);
        }
        let col_count = self.column_count();
        for (i, &c) in deleted_cols_sorted.iter().enumerate() {
            if c >= col_count {
                return Err(DocError::InvalidCellValue { archetype: self.kind(), row: 0, col: c, reason: "column index out of bounds" });
            }
            if i > 0 && deleted_cols_sorted.get(i - 1).is_some_and(|&prev| c <= prev) {
                return Err(DocError::InvalidCellValue {
                    archetype: self.kind(),
                    row: 0,
                    col: c,
                    reason: "deleted column indices must be strictly ascending",
                });
            }
        }
        if deleted_cols_sorted.len() >= col_count {
            return Err(DocError::InvalidCellValue {
                archetype: self.kind(),
                row: 0,
                col: 0,
                reason: "a data table must retain at least one column",
            });
        }
        let mut cleared_three_way = false;
        match self {
            Self::Xy(t) => remove_sorted_indices(&mut t.data_sets, deleted_cols_sorted),
            Self::Column(t) => remove_sorted_indices(&mut t.data_sets, deleted_cols_sorted),
            Self::Grouped(t) => {
                remove_sorted_indices(&mut t.data_sets, deleted_cols_sorted);
                if t.three_way_grouping.is_some() && t.data_sets.len() != 4 {
                    t.three_way_grouping = None;
                    cleared_three_way = true;
                }
            }
            Self::Contingency(t) => remove_sorted_indices(&mut t.data_sets, deleted_cols_sorted),
            Self::Survival(t) => remove_sorted_indices(&mut t.cohorts, deleted_cols_sorted),
            Self::PartsOfWhole(t) => remove_sorted_indices(&mut t.data_sets, deleted_cols_sorted),
            Self::MultipleVariables(mv) => remove_sorted_indices(&mut mv.variables, deleted_cols_sorted),
            Self::Nested(t) => remove_sorted_indices(&mut t.groups, deleted_cols_sorted),
        }
        Ok(cleared_three_way)
    }
}

fn remove_sorted_indices<T>(items: &mut Vec<T>, deleted_sorted: &[usize]) {
    if items.is_empty() || deleted_sorted.is_empty() {
        return;
    }
    let mut del_pos = 0usize;
    let mut idx = 0usize;
    items.retain(|_| {
        let cur = idx;
        idx += 1;
        while deleted_sorted.get(del_pos).is_some_and(|&d| d < cur) {
            del_pos += 1;
        }
        deleted_sorted.get(del_pos) != Some(&cur)
    });
}

fn validate_row_permutation(archetype: TableKind, perm: &[usize], row_count: usize) -> Result<(), DocError> {
    if perm.len() != row_count {
        return Err(DocError::InvalidCellValue {
            archetype,
            row: perm.len(),
            col: 0,
            reason: "row permutation length does not match table row count",
        });
    }
    let mut seen = vec![false; row_count];
    for (new_row, &old_row) in perm.iter().enumerate() {
        let Some(slot) = seen.get_mut(old_row) else {
            return Err(DocError::InvalidCellValue {
                archetype,
                row: new_row,
                col: 0,
                reason: "row permutation contains an out-of-bounds row index",
            });
        };
        if *slot {
            return Err(DocError::InvalidCellValue { archetype, row: new_row, col: 0, reason: "row permutation contains a duplicate row index" });
        }
        *slot = true;
    }
    Ok(())
}

fn permute_vec_by<T>(rows: &mut Vec<T>, perm: &[usize]) {
    if rows.len() != perm.len() || rows.len() <= 1 {
        return;
    }
    let mut slots: Vec<Option<T>> = rows.drain(..).map(Some).collect();
    rows.reserve(perm.len());
    for &old_idx in perm {
        if let Some(slot) = slots.get_mut(old_idx)
            && let Some(item) = slot.take()
        {
            rows.push(item);
        }
    }
}

fn rotate_rows_down<T>(rows: &mut [T], start_row: usize, shift: usize, end_row: usize) {
    if let Some(slice) = rows.get_mut(start_row..end_row)
        && shift < slice.len()
    {
        slice.rotate_right(shift);
    }
}

#[cfg(test)]
mod shift_rows_tests {
    use super::{
        ColumnDesignHint, ColumnTable, ContingencyTable, GroupedTable, MultipleVariablesTable, NestedTable, PartsOfWholeTable, SubcolumnMode,
        SurvivalTable, TableArchetype, XyTable,
    };
    use crate::cell::Cell;

    #[test]
    fn shift_rows_down_rotates_all_eight_archetypes() {
        // Xy
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
        xy.x_cells[0][0] = Cell::number(1.0);
        xy.x_cells[1][0] = Cell::number(2.0);
        xy.row_titles = vec!["r0".into(), "r1".into(), String::new()];
        xy.data_sets[0].cells[0][0] = Cell::number(10.0);
        xy.data_sets[0].cells[1][0] = Cell::number(20.0);
        let mut arch = TableArchetype::Xy(xy);
        arch.shift_rows_down(1, 1, 2);
        if let TableArchetype::Xy(t) = arch {
            assert_eq!(t.x_cells[2][0], Cell::number(2.0));
            assert_eq!(t.row_titles, vec!["r0", "", "r1"]);
            assert_eq!(t.data_sets[0].cells[2][0], Cell::number(20.0));
        }

        // Column
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap();
        col.row_titles = vec!["r0".into(), "r1".into(), String::new()];
        col.data_sets[0].cells[0][0] = Cell::number(10.0);
        col.data_sets[0].cells[1][0] = Cell::number(20.0);
        let mut arch = TableArchetype::Column(col);
        arch.shift_rows_down(0, 1, 2);
        if let TableArchetype::Column(t) = arch {
            assert_eq!(t.row_titles, vec!["", "r0", "r1"]);
            assert_eq!(t.data_sets[0].cells[1][0], Cell::number(10.0));
        }

        // Grouped (including row_numeric_spacing)
        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 1, 3).unwrap();
        grp.row_titles = vec!["r0".into(), "r1".into(), String::new()];
        grp.row_numeric_spacing = Some(vec![Some(10.0), Some(20.0), None]);
        grp.data_sets[0].cells[0][0] = Cell::number(10.0);
        grp.data_sets[0].cells[1][0] = Cell::number(20.0);
        let mut arch = TableArchetype::Grouped(grp);
        arch.shift_rows_down(1, 1, 2);
        if let TableArchetype::Grouped(t) = arch {
            assert_eq!(t.row_titles, vec!["r0", "", "r1"]);
            assert_eq!(t.row_numeric_spacing, Some(vec![Some(10.0), None, Some(20.0)]));
            assert_eq!(t.data_sets[0].cells[2][0], Cell::number(20.0));
        }

        // Contingency
        let mut cont = ContingencyTable::new(1, 3).unwrap();
        cont.row_titles = vec!["r0".into(), "r1".into(), String::new()];
        cont.data_sets[0].cells[0][0] = Cell::number(10.0);
        cont.data_sets[0].cells[1][0] = Cell::number(20.0);
        let mut arch = TableArchetype::Contingency(cont);
        arch.shift_rows_down(1, 1, 2);
        if let TableArchetype::Contingency(t) = arch {
            assert_eq!(t.row_titles, vec!["r0", "", "r1"]);
            assert_eq!(t.data_sets[0].cells[2][0], Cell::number(20.0));
        }

        // Survival
        let mut surv = SurvivalTable::new(1, 3).unwrap();
        surv.times = vec![Cell::number(5.0), Cell::number(10.0), Cell::empty()].into();
        surv.row_titles = vec!["r0".into(), "r1".into(), String::new()];
        surv.cohorts[0].cells[0][0] = Cell::number(1.0);
        surv.cohorts[0].cells[1][0] = Cell::number(0.0);
        let mut arch = TableArchetype::Survival(surv);
        arch.shift_rows_down(1, 1, 2);
        if let TableArchetype::Survival(t) = arch {
            assert_eq!(t.times[2], Cell::number(10.0));
            assert_eq!(t.row_titles, vec!["r0", "", "r1"]);
            assert_eq!(t.cohorts[0].cells[2][0], Cell::number(0.0));
        }

        // PartsOfWhole
        let mut pow = PartsOfWholeTable::new(1, 3).unwrap();
        pow.slice_labels = vec!["s0".into(), "s1".into(), String::new()];
        pow.data_sets[0].cells[0][0] = Cell::number(10.0);
        pow.data_sets[0].cells[1][0] = Cell::number(20.0);
        let mut arch = TableArchetype::PartsOfWhole(pow);
        arch.shift_rows_down(1, 1, 2);
        if let TableArchetype::PartsOfWhole(t) = arch {
            assert_eq!(t.slice_labels, vec!["s0", "", "s1"]);
            assert_eq!(t.data_sets[0].cells[2][0], Cell::number(20.0));
        }

        // MultipleVariables
        let mut mv = MultipleVariablesTable::new(1, 3).unwrap();
        mv.row_titles = vec!["r0".into(), "r1".into(), String::new()];
        mv.variables[0].cells[0] = Cell::number(10.0);
        mv.variables[0].cells[1] = Cell::number(20.0);
        let mut arch = TableArchetype::MultipleVariables(mv);
        arch.shift_rows_down(1, 1, 2);
        if let TableArchetype::MultipleVariables(t) = arch {
            assert_eq!(t.row_titles, vec!["r0", "", "r1"]);
            assert_eq!(t.variables[0].cells[2], Cell::number(20.0));
        }

        // Nested
        let mut nested = NestedTable::new(1, 1, 3).unwrap();
        nested.row_titles = vec!["r0".into(), "r1".into(), String::new()];
        nested.groups[0].cells[0][0] = Cell::number(10.0);
        nested.groups[0].cells[1][0] = Cell::number(20.0);
        let mut arch = TableArchetype::Nested(nested);
        arch.shift_rows_down(1, 1, 2);
        if let TableArchetype::Nested(t) = arch {
            assert_eq!(t.row_titles, vec!["r0", "", "r1"]);
            assert_eq!(t.groups[0].cells[2][0], Cell::number(20.0));
        }
    }

    #[test]
    fn shift_rows_down_noops_on_zero_or_past_end() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
        col.row_titles = vec!["r0".into(), "r1".into()];
        let mut arch = TableArchetype::Column(col);
        arch.shift_rows_down(0, 0, 2);
        arch.shift_rows_down(2, 1, 2);
        arch.shift_rows_down(0, usize::MAX, 2);
        if let TableArchetype::Column(t) = arch {
            assert_eq!(t.row_titles, vec!["r0", "r1"]);
        }
    }

    #[test]
    fn permute_rows_reorders_xy_column_grouped_and_contingency() {
        let perm = [2, 0, 1];

        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
        xy.x_cells = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)], vec![Cell::number(30.0)]].into();
        xy.row_titles = vec!["r0".into(), "r1".into(), "r2".into()];
        xy.data_sets[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)], vec![Cell::number(3.0)]].into();
        let mut arch = TableArchetype::Xy(xy);
        arch.permute_rows(&perm).unwrap();
        if let TableArchetype::Xy(t) = arch {
            assert_eq!(t.x_cells, vec![vec![Cell::number(30.0)], vec![Cell::number(10.0)], vec![Cell::number(20.0)]]);
            assert_eq!(t.row_titles, vec!["r2", "r0", "r1"]);
            assert_eq!(t.data_sets[0].cells, vec![vec![Cell::number(3.0)], vec![Cell::number(1.0)], vec![Cell::number(2.0)]]);
        }

        let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 1, 3).unwrap();
        col.row_titles = vec!["s0".into(), "s1".into(), "s2".into()];
        col.data_sets[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)], vec![Cell::number(3.0)]].into();
        let mut arch = TableArchetype::Column(col);
        arch.permute_rows(&perm).unwrap();
        if let TableArchetype::Column(t) = arch {
            assert_eq!(t.row_titles, vec!["s2", "s0", "s1"]);
            assert_eq!(t.data_sets[0].cells[0][0], Cell::number(3.0));
        }

        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 1, 3).unwrap();
        grp.row_titles = vec!["g0".into(), "g1".into(), "g2".into()];
        grp.row_numeric_spacing = Some(vec![Some(0.0), Some(15.0), Some(60.0)]);
        grp.data_sets[0].cells =
            vec![vec![Cell::number(1.0), Cell::number(1.5)], vec![Cell::number(2.0), Cell::number(2.5)], vec![Cell::number(3.0), Cell::number(3.5)]]
                .into();
        let mut arch = TableArchetype::Grouped(grp);
        arch.permute_rows(&perm).unwrap();
        if let TableArchetype::Grouped(t) = arch {
            assert_eq!(t.row_titles, vec!["g2", "g0", "g1"]);
            assert_eq!(t.row_numeric_spacing, Some(vec![Some(60.0), Some(0.0), Some(15.0)]));
            assert_eq!(t.data_sets[0].cells[0], vec![Cell::number(3.0), Cell::number(3.5)]);
        }

        let mut cont = ContingencyTable::new(1, 3).unwrap();
        cont.row_titles = vec!["c0".into(), "c1".into(), "c2".into()];
        cont.data_sets[0].cells = vec![vec![Cell::number(5.0)], vec![Cell::number(10.0)], vec![Cell::number(15.0)]].into();
        let mut arch = TableArchetype::Contingency(cont);
        arch.permute_rows(&perm).unwrap();
        if let TableArchetype::Contingency(t) = arch {
            assert_eq!(t.row_titles, vec!["c2", "c0", "c1"]);
            assert_eq!(t.data_sets[0].cells[0][0], Cell::number(15.0));
        }
    }

    #[test]
    fn permute_rows_reorders_survival_parts_mv_and_nested() {
        let perm = [2, 0, 1];

        let mut surv = SurvivalTable::new(1, 3).unwrap();
        surv.times = vec![Cell::number(4.0), Cell::number(8.0), Cell::number(12.0)].into();
        surv.row_titles = vec!["p0".into(), "p1".into(), "p2".into()];
        surv.cohorts[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(0.0)], vec![Cell::number(1.0)]].into();
        let mut arch = TableArchetype::Survival(surv);
        arch.permute_rows(&perm).unwrap();
        if let TableArchetype::Survival(t) = arch {
            assert_eq!(t.times, vec![Cell::number(12.0), Cell::number(4.0), Cell::number(8.0)]);
            assert_eq!(t.row_titles, vec!["p2", "p0", "p1"]);
            assert_eq!(t.cohorts[0].cells[2][0], Cell::number(0.0));
        }

        let mut pow = PartsOfWholeTable::new(1, 3).unwrap();
        pow.slice_labels = vec!["A".into(), "B".into(), "C".into()];
        pow.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)], vec![Cell::number(70.0)]].into();
        let mut arch = TableArchetype::PartsOfWhole(pow);
        arch.permute_rows(&perm).unwrap();
        if let TableArchetype::PartsOfWhole(t) = arch {
            assert_eq!(t.slice_labels, vec!["C", "A", "B"]);
            assert_eq!(t.data_sets[0].cells[0][0], Cell::number(70.0));
        }

        let mut mv = MultipleVariablesTable::new(2, 3).unwrap();
        mv.row_titles = vec!["u0".into(), "u1".into(), "u2".into()];
        mv.variables[0].cells = vec![Cell::text("low"), Cell::text("mid"), Cell::text("high")].into();
        mv.variables[1].cells = vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0)].into();
        let mut arch = TableArchetype::MultipleVariables(mv);
        arch.permute_rows(&perm).unwrap();
        if let TableArchetype::MultipleVariables(t) = arch {
            assert_eq!(t.row_titles, vec!["u2", "u0", "u1"]);
            assert_eq!(t.variables[0].cells[0], Cell::text("high"));
            assert_eq!(t.variables[1].cells[1], Cell::number(1.0));
        }

        let mut nested = NestedTable::new(1, 2, 3).unwrap();
        nested.row_titles = vec!["n0".into(), "n1".into(), "n2".into()];
        nested.groups[0].cells = vec![
            vec![Cell::number(1.0), Cell::number(10.0)],
            vec![Cell::number(2.0), Cell::number(20.0)],
            vec![Cell::number(3.0), Cell::number(30.0)],
        ]
        .into();
        let mut arch = TableArchetype::Nested(nested);
        arch.permute_rows(&perm).unwrap();
        if let TableArchetype::Nested(t) = arch {
            assert_eq!(t.row_titles, vec!["n2", "n0", "n1"]);
            assert_eq!(t.groups[0].cells[0], vec![Cell::number(3.0), Cell::number(30.0)]);
        }
    }

    #[test]
    fn permute_rows_materializes_generated_x_validates_bijection_and_remaps_metadata() {
        use super::{CellCoord, SequenceProgression, XColumnMode};
        use crate::links::{DataSheet, PlateCellOrigin};

        let perm = [2, 0, 1];
        let mut xy_gen = XyTable::new_with_x_mode(
            XColumnMode::GeneratedSequence { start: 5.0, step: 10.0, progression: SequenceProgression::Arithmetic },
            SubcolumnMode::Single,
            1,
            3,
        )
        .unwrap();
        xy_gen.data_sets[0].cells = vec![vec![Cell::number(100.0)], vec![Cell::number(200.0)], vec![Cell::number(300.0)]].into();
        let mut gen_sheet = DataSheet::new("xy-gen", "Generated", TableArchetype::Xy(xy_gen)).unwrap();
        gen_sheet.set_x_or_time_excluded(1, 0, true).unwrap();
        gen_sheet.permute_rows(&[0, 1, 2]).unwrap();
        assert!(matches!(&gen_sheet.archetype, TableArchetype::Xy(t) if matches!(t.x_mode, XColumnMode::GeneratedSequence { .. })));

        gen_sheet.permute_rows(&perm).unwrap();
        let TableArchetype::Xy(t) = &gen_sheet.archetype else { panic!("expected Xy") };
        assert_eq!(t.x_mode, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single });
        assert_eq!(t.x_cells, vec![vec![Cell::number(25.0)], vec![Cell::number(5.0)], vec![Cell::excluded_number(15.0)]]);
        assert_eq!(t.data_sets[0].cells, vec![vec![Cell::number(300.0)], vec![Cell::number(100.0)], vec![Cell::number(200.0)]]);
        t.validate().unwrap();

        let mut col_err = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap();
        col_err.row_titles = vec!["a".into(), "b".into(), "c".into()];
        let mut arch_err = TableArchetype::Column(col_err);
        assert!(arch_err.permute_rows(&[0, 1]).is_err());
        assert!(arch_err.permute_rows(&[0, 1, 3]).is_err());
        assert!(arch_err.permute_rows(&[0, 1, 1]).is_err());
        if let TableArchetype::Column(c) = arch_err {
            assert_eq!(c.row_titles, vec!["a", "b", "c"]);
        }

        let mut col_ds = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap();
        col_ds.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)], vec![Cell::number(30.0)]].into();
        let mut ds = DataSheet::new("ds-perm", "Permute Metadata", TableArchetype::Column(col_ds)).unwrap();
        ds.set_excluded_with_reason(CellCoord::new(0, 0, 0), "outlier", "row 0 note", "unix:1").unwrap();
        ds.set_excluded_with_reason(CellCoord::new(2, 0, 0), "fault", "row 2 note", "unix:2").unwrap();
        ds.plate_well_origins = vec![
            PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A01") },
            PlateCellOrigin { coord: CellCoord::new(2, 0, 0), well: String::from("C01") },
        ];
        ds.frozen = true;
        assert!(matches!(ds.permute_rows(&perm), Err(crate::error::DocError::SheetFrozen { .. })));
        ds.frozen = false;
        ds.permute_rows(&perm).unwrap();
        assert_eq!(
            ds.exclusion_notes.iter().map(|n| (n.coord, n.note.as_str())).collect::<Vec<_>>(),
            vec![(CellCoord::new(0, 0, 0), "row 2 note"), (CellCoord::new(1, 0, 0), "row 0 note")]
        );
        assert_eq!(
            ds.plate_well_origins,
            vec![
                PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("C01") },
                PlateCellOrigin { coord: CellCoord::new(1, 0, 0), well: String::from("A01") },
            ]
        );
    }

    #[test]
    fn column_and_row_title_accessors_cover_all_eight_archetypes() {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
        xy.data_sets[0].title = String::from("XY-Y");
        xy.row_titles = vec![String::from("r0"), String::from("r1")];

        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
        col.data_sets[0].title = String::from("Col-A");
        col.row_titles = vec![String::from("c0"), String::from("c1")];

        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 1, 2).unwrap();
        grp.data_sets[0].title = String::from("Grp-A");
        grp.row_titles = vec![String::from("g0"), String::from("g1")];

        let mut cont = ContingencyTable::new(1, 2).unwrap();
        cont.data_sets[0].title = String::from("Cont-A");
        cont.row_titles = vec![String::from("ct0"), String::from("ct1")];

        let mut surv = SurvivalTable::new(1, 2).unwrap();
        surv.cohorts[0].title = String::from("Cohort-1");
        surv.row_titles = vec![String::from("s0"), String::from("s1")];

        let mut pow = PartsOfWholeTable::new(1, 2).unwrap();
        pow.data_sets[0].title = String::from("Slice-Val");
        pow.slice_labels = vec![String::from("Slice-0"), String::from("Slice-1")];

        let mut mv = MultipleVariablesTable::new(1, 2).unwrap();
        mv.variables[0].title = String::from("Var-1");
        mv.row_titles = vec![String::from("m0"), String::from("m1")];

        let mut nested = NestedTable::new(1, 2, 2).unwrap();
        nested.groups[0].title = String::from("Nest-1");
        nested.row_titles = vec![String::from("n0"), String::from("n1")];

        let cases = [
            (TableArchetype::Xy(xy), "XY-Y", "r0", "r1"),
            (TableArchetype::Column(col), "Col-A", "c0", "c1"),
            (TableArchetype::Grouped(grp), "Grp-A", "g0", "g1"),
            (TableArchetype::Contingency(cont), "Cont-A", "ct0", "ct1"),
            (TableArchetype::Survival(surv), "Cohort-1", "s0", "s1"),
            (TableArchetype::PartsOfWhole(pow), "Slice-Val", "Slice-0", "Slice-1"),
            (TableArchetype::MultipleVariables(mv), "Var-1", "m0", "m1"),
            (TableArchetype::Nested(nested), "Nest-1", "n0", "n1"),
        ];
        for (arch, expected_col, expected_r0, expected_r1) in cases {
            assert_eq!(arch.column_title(0), Some(expected_col));
            assert_eq!(arch.column_title(1), None);
            assert_eq!(arch.row_title(0), Some(expected_r0));
            assert_eq!(arch.row_title(1), Some(expected_r1));
            assert_eq!(arch.row_title(2), None);
            assert_eq!(arch.row_titles(), &[String::from(expected_r0), String::from(expected_r1)]);
        }
    }
}
