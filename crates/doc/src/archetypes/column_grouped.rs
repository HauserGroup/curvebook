//! Archetypes 2 & 3: [`ColumnTable`] and [`GroupedTable`].

use super::common::{DataSetColumn, default_column_label, validate_dataset_column_grid, validate_table_subcolumn_mode, validate_title_vec};
use crate::TableKind;
use crate::cell::{Cell, CellValue, ReplicateStacking, SubcolumnMode, SummarizedPoint};
use crate::error::{DocError, SummaryPointError, validate_cell_grid, validate_data_sets, validate_rows, validate_title};

// ============================================================================
// 2. Column Table
// ============================================================================

/// Experimental row-index semantics for a [`ColumnTable`] (`docs/implementation/data-tables-and-transforms.md` §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ColumnDesignHint {
    /// Unmatched replicates stacked down each group column; row permutations within a single column
    /// leave unpaired test statistics invariant (`Row Titles` collapsed by default).
    #[default]
    UnpairedReplicates,
    /// Matched subject/block measured across columns at row `r`; `Row Titles` expanded by default
    /// and auto-created graph defaults to a before–after individual-value line plot.
    PairedRepeatedMeasures,
    /// Pre-computed group mean and spread entered directly.
    PrecomputedError,
}

validated_serde_struct! {
    /// Archetype 2: One-factor group comparison table (one treatment/group per column).
    pub struct ColumnTable {
        /// Experimental pairing/summary hint guiding default analyses and graph types.
        pub design_hint: ColumnDesignHint,
        /// Subcolumn mode shared across all columns (`Single`, `MeanSdN`, `MeanSemN`, or `MeanCvN`).
        pub subcolumn_mode: SubcolumnMode,
        /// Optional subject/replicate row titles (`empty` or `len() == row_count()`).
        pub row_titles: Vec<String>,
        /// Whether the `Row Titles` stub column is visibly expanded in the spreadsheet UI.
        pub row_titles_expanded: bool,
        /// Ordered treatment/group columns (`A`, `B`, ...).
        pub data_sets: Vec<DataSetColumn>,
    }
    validate = |table| table.validate();
}

impl ColumnTable {
    /// Whether each row holds one subject measured in every column, as raw values.
    #[must_use]
    pub fn is_matched(&self) -> bool {
        self.design_hint == ColumnDesignHint::PairedRepeatedMeasures && self.subcolumn_mode == SubcolumnMode::Single
    }

    /// Construct a `ColumnTable` whose subcolumn mode is chosen from `design_hint` (`Single` for raw designs, `MeanSdN` for `PrecomputedError`).
    pub fn new(design_hint: ColumnDesignHint, data_set_count: usize, row_count: usize) -> Result<Self, DocError> {
        let subcolumn_mode = match design_hint {
            ColumnDesignHint::UnpairedReplicates | ColumnDesignHint::PairedRepeatedMeasures => SubcolumnMode::Single,
            ColumnDesignHint::PrecomputedError => SubcolumnMode::MeanSdN,
        };
        Self::new_with_subcolumns(design_hint, subcolumn_mode, data_set_count, row_count)
    }

    /// Construct a `ColumnTable` with an explicit subcolumn layout (`Single`, `MeanSdN`,
    /// `MeanSemN`, or `MeanCvN`).
    pub fn new_with_subcolumns(
        design_hint: ColumnDesignHint,
        subcolumn_mode: SubcolumnMode,
        data_set_count: usize,
        row_count: usize,
    ) -> Result<Self, DocError> {
        validate_table_subcolumn_mode(TableKind::Column, subcolumn_mode)?;
        validate_data_sets(data_set_count)?;
        validate_rows(row_count)?;
        let subs = subcolumn_mode.subcolumn_count();
        validate_cell_grid(row_count, data_set_count, subs, 0)?;
        let mut data_sets = Vec::with_capacity(data_set_count);
        for idx in 0..data_set_count {
            data_sets.push(DataSetColumn::new(default_column_label(idx), row_count, subs)?);
        }
        Ok(Self {
            design_hint,
            subcolumn_mode,
            row_titles: vec![String::new(); row_count],
            row_titles_expanded: matches!(design_hint, ColumnDesignHint::PairedRepeatedMeasures),
            data_sets,
        })
    }

    /// Number of allocated rows in the table.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.data_sets.first().map_or(self.row_titles.len(), DataSetColumn::row_count)
    }

    /// Reconstruct parametric `(Mean, SD, N, SS_within)` for pre-summarized column cells.
    pub fn summarized_point(&self, row: usize, col: usize) -> Result<Option<SummarizedPoint>, SummaryPointError> {
        let Some(ds) = self.data_sets.get(col) else {
            return Ok(None);
        };
        let Some(subcells) = ds.cells.get(row) else {
            return Ok(None);
        };
        SummarizedPoint::reconstruct(self.subcolumn_mode, subcells)
    }

    /// Non-excluded finite observations in column `col` (subcolumn `0`).
    #[must_use]
    pub fn active_column_values(&self, col: usize) -> Vec<f64> {
        let Some(ds) = self.data_sets.get(col) else {
            return Vec::new();
        };
        ds.cells.iter().filter_map(|subs| subs.first().and_then(Cell::active_number)).collect()
    }

    /// Complete subject blocks across `cols` where every selected column has an active finite value at row `r`.
    #[must_use]
    pub fn complete_paired_rows(&self, cols: &[usize]) -> Vec<Vec<f64>> {
        self.complete_paired_rows_with_report(cols).blocks
    }

    /// Complete subject blocks across `cols` plus counts of omitted incomplete/excluded subject rows
    /// and non-numeric cells encountered in numeric columns.
    #[must_use]
    pub fn complete_paired_rows_with_report(&self, cols: &[usize]) -> PairedRowsReport {
        if cols.is_empty() {
            return PairedRowsReport::default();
        }
        let rows = self.row_count();
        let active_end = (0..rows)
            .rfind(|&r| {
                cols.iter().any(|&c| self.data_sets.get(c).and_then(|ds| ds.cell(r, 0)).is_some_and(|cell| cell.excluded || !cell.value.is_empty()))
            })
            .map_or(0, |last| last + 1);
        let mut blocks = Vec::new();
        let mut skipped_incomplete_rows = 0_usize;
        let mut non_numeric_cells = 0_usize;
        let mut row_vals = Vec::with_capacity(cols.len());
        for r in 0..active_end {
            row_vals.clear();
            let mut complete = true;
            let mut row_has_entry = false;
            for &c in cols {
                let cell = self.data_sets.get(c).and_then(|ds| ds.cell(r, 0));
                if let Some(cell) = cell {
                    if cell.excluded || !cell.value.is_empty() {
                        row_has_entry = true;
                    }
                    if !cell.excluded {
                        match &cell.value {
                            CellValue::Text(s) if !s.trim().is_empty() => non_numeric_cells += 1,
                            CellValue::Number(v) if !v.is_finite() => non_numeric_cells += 1,
                            _ => {}
                        }
                    }
                }
                if let Some(val) = cell.and_then(Cell::active_number) {
                    row_vals.push(val);
                } else {
                    complete = false;
                }
            }
            if complete {
                blocks.push(std::mem::replace(&mut row_vals, Vec::with_capacity(cols.len())));
            } else if row_has_entry {
                skipped_incomplete_rows += 1;
            }
        }
        PairedRowsReport { blocks, skipped_incomplete_rows, non_numeric_cells }
    }

    /// Validate rectangular row/subcolumn invariants, subcolumn mode compatibility, and dimension caps.
    pub fn validate(&self) -> Result<(), DocError> {
        validate_table_subcolumn_mode(TableKind::Column, self.subcolumn_mode)?;
        let row_count = self.row_count();
        validate_rows(row_count)?;
        let subs = self.subcolumn_mode.subcolumn_count();
        validate_cell_grid(row_count, self.data_sets.len(), subs, 0)?;
        validate_title_vec(TableKind::Column, &self.row_titles, row_count, "row title count does not match table row count")?;
        validate_dataset_column_grid(TableKind::Column, &self.data_sets, row_count, subs)
    }
}

/// Complete subject blocks and listwise-exclusion summary returned by
/// [`ColumnTable::complete_paired_rows_with_report`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PairedRowsReport {
    /// Complete subject rows; each inner `Vec<f64>` has length `cols.len()` with active finite values across every requested column.
    pub blocks: Vec<Vec<f64>>,
    /// Count of non-blank subject rows omitted listwise because at least one selected column was empty, non-numeric, or excluded.
    pub skipped_incomplete_rows: usize,
    /// Count of non-excluded text or non-finite cells encountered inside the selected numeric columns.
    pub non_numeric_cells: usize,
}

// ============================================================================
// 3. Grouped Table
// ============================================================================

/// Optional `2 × 2 × K` Three-Way ANOVA column factor metadata mapping 4 data-set columns
/// `((F1_0, F2_0), (F1_0, F2_1), (F1_1, F2_0), (F1_1, F2_1))` (`docs/implementation/data-tables-and-transforms.md` §2.2).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ThreeWayColumnGrouping {
    /// Display name of the outer two-level column factor *B* (columns `{0, 1}` vs `{2, 3}`).
    pub factor_1_name: String,
    /// Labels `[B_0, B_1]` of the two levels of `factor_1_name`.
    pub factor_1_levels: [String; 2],
    /// Display name of the inner two-level column factor *C* (columns `{0, 2}` vs `{1, 3}`).
    pub factor_2_name: String,
    /// Labels `[C_0, C_1]` of the two levels of `factor_2_name`.
    pub factor_2_levels: [String; 2],
}

validated_serde_struct! {
    /// Archetype 3: Two-factor (or `2 × 2 × K` three-factor) tensor `(Row r × Column c × Subcolumn s)`.
    pub struct GroupedTable {
        /// Display name of the row factor *A* (for example `"Time Point"` or `"Dose"`).
        pub row_factor_title: String,
        /// Display name of the primary column factor *B* (for example `"Genotype"` or `"Treatment"`).
        pub column_factor_title: String,
        /// Labels for each level `r` of the row factor (`empty` or `len() == row_count()`).
        pub row_titles: Vec<String>,
        /// Optional quantitative *X* coordinates corresponding to each row factor level (`len() == row_count()`) for proportional horizontal spacing on grouped line graphs; `None` spaces levels evenly.
        pub row_numeric_spacing: Option<Vec<Option<f64>>>,
        /// Replicate or pre-summarized subcolumn layout (`Single` is disallowed on `GroupedTable`).
        pub subcolumn_mode: SubcolumnMode,
        /// Retired legacy-compatibility field retained with `#[serde(default)]` so existing `v17`
        /// `.curvebook` archives deserialize losslessly without a schema bump; never exposed in UI.
        #[serde(default)]
        pub replicate_stacking: ReplicateStacking,
        /// Optional `2 × 2` column-factor cross-classification enabling three-way factorial ANOVA across 4 data-set columns; `None` for two-way designs.
        pub three_way_grouping: Option<ThreeWayColumnGrouping>,
        /// Ordered column-factor data sets (`A`, `B`, ...).
        pub data_sets: Vec<DataSetColumn>,
    }
    validate = |table| table.validate().and_then(|()| table.validate_finite());
}

impl GroupedTable {
    /// Construct a validated `GroupedTable` with `subcolumn_mode` (`RawReplicates(n)` or a pre-summarized mode).
    pub fn new(subcolumn_mode: SubcolumnMode, data_set_count: usize, row_count: usize) -> Result<Self, DocError> {
        validate_table_subcolumn_mode(TableKind::Grouped, subcolumn_mode)?;
        validate_data_sets(data_set_count)?;
        validate_rows(row_count)?;
        let subs = subcolumn_mode.subcolumn_count();
        validate_cell_grid(row_count, data_set_count, subs, 0)?;
        let mut data_sets = Vec::with_capacity(data_set_count);
        for idx in 0..data_set_count {
            data_sets.push(DataSetColumn::new(default_column_label(idx), row_count, subs)?);
        }
        Ok(Self {
            row_factor_title: String::from("Row Factor"),
            column_factor_title: String::from("Column Factor"),
            row_titles: vec![String::new(); row_count],
            row_numeric_spacing: None,
            subcolumn_mode,
            replicate_stacking: ReplicateStacking::SideBySide,
            three_way_grouping: None,
            data_sets,
        })
    }

    /// Number of allocated rows in the table.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.data_sets.first().map_or(self.row_titles.len(), DataSetColumn::row_count)
    }

    /// Read observation `y_{r, c, s}` at `(row_factor, col_factor, subcol_replicate)`.
    #[must_use]
    pub fn observation(&self, row: usize, col: usize, subcol: usize) -> Option<&Cell> {
        self.data_sets.get(col).and_then(|ds| ds.cell(row, subcol))
    }

    /// Non-excluded finite replicates in cell `(row, col)`.
    #[must_use]
    pub fn active_replicates(&self, row: usize, col: usize) -> Vec<f64> {
        let Some(subcells) = self.data_sets.get(col).and_then(|ds| ds.cells.get(row)) else {
            return Vec::new();
        };
        subcells.iter().filter_map(Cell::active_number).collect()
    }

    /// True if any `(row, col)` raw-replicate cell has missing or excluded subcolumns (indicating an
    /// unbalanced design or incomplete repeated-measures block requiring REML mixed effects).
    #[must_use]
    pub fn has_missing_replicates(&self) -> bool {
        let SubcolumnMode::RawReplicates(expected) = self.subcolumn_mode else {
            return false;
        };
        for ds in &self.data_sets {
            for row in &ds.cells {
                let active = row.iter().filter(|c| c.active_number().is_some()).count();
                if active < expected {
                    return true;
                }
            }
        }
        false
    }

    /// Validate rectangular row/subcolumn invariants, factor metadata, subcolumn mode, and dimension caps.
    pub fn validate(&self) -> Result<(), DocError> {
        validate_title(&self.row_factor_title)?;
        validate_title(&self.column_factor_title)?;
        if let Some(ref three_way) = self.three_way_grouping {
            validate_title(&three_way.factor_1_name)?;
            validate_title(&three_way.factor_2_name)?;
            for lbl in &three_way.factor_1_levels {
                validate_title(lbl)?;
            }
            for lbl in &three_way.factor_2_levels {
                validate_title(lbl)?;
            }
        }
        validate_table_subcolumn_mode(TableKind::Grouped, self.subcolumn_mode)?;
        let row_count = self.row_count();
        validate_rows(row_count)?;
        let subs = self.subcolumn_mode.subcolumn_count();
        validate_cell_grid(row_count, self.data_sets.len(), subs, 0)?;
        validate_title_vec(TableKind::Grouped, &self.row_titles, row_count, "row title count does not match table row count")?;
        if let Some(ref spacing) = self.row_numeric_spacing
            && spacing.len() != row_count
        {
            return Err(DocError::InvalidCellValue {
                archetype: TableKind::Grouped,
                row: spacing.len(),
                col: 0,
                reason: "row numeric spacing count does not match table row count",
            });
        }
        validate_dataset_column_grid(TableKind::Grouped, &self.data_sets, row_count, subs)
    }

    /// Reject non-finite values in `row_numeric_spacing` (enforced on deserialization and strict validation).
    pub fn validate_finite(&self) -> Result<(), DocError> {
        if let Some(ref spacing) = self.row_numeric_spacing
            && spacing.iter().any(|v| v.is_some_and(|x| !x.is_finite()))
        {
            return Err(DocError::InvalidCellValue { archetype: TableKind::Grouped, row: 0, col: 0, reason: "row_numeric_spacing" });
        }
        Ok(())
    }
}
