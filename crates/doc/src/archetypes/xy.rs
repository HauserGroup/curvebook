//! Archetype 1: Continuous *X* vs one or more *Y* response series ([`XyTable`]).

use super::common::{
    DataSetColumn, SequenceProgression, default_column_label, validate_dataset_column_grid, validate_display_decimals, validate_subcolumn_titles,
    validate_table_subcolumn_mode, validate_title_vec,
};
use crate::TableKind;
use crate::cell::{Cell, CellValue, SubcolumnMode, SummarizedPoint};
use crate::error::{DocError, MAX_SUBCOLUMNS, SummaryPointError, validate_cell_grid, validate_data_sets, validate_rows, validate_title};

/// Independent X-column configuration for an [`XyTable`] (`docs/implementation/data-tables-and-transforms.md` §2).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub enum XColumnMode {
    /// Explicit numeric X coordinates with optional error subcolumns (`Single`, `MeanSdN`, etc.).
    Numbers {
        /// Subcolumn layout of `XyTable::x_cells` (commonly [`SubcolumnMode::Single`], or `MeanSdN`/`MeanSemN` when *X* carries horizontal error bars).
        subcolumn_mode: SubcolumnMode,
    },
    /// Elapsed time or date coordinates accompanied by a unit label.
    DateOrElapsedTime {
        /// Elapsed-time or calendar unit suffix displayed in headers and axis labels (for example `"min"`, `"h"`, or `"days"`).
        unit_label: String,
    },
    /// Automatically generated arithmetic or geometric series (`X0`, `Delta X`).
    GeneratedSequence {
        /// Initial coordinate `X_0` at `row == 0`.
        start: f64,
        /// Additive increment (`X_r = start + r * step` for [`SequenceProgression::Arithmetic`]) or multiplicative ratio (`X_r = start * step^r` for [`SequenceProgression::Geometric`]).
        step: f64,
        /// Arithmetic vs geometric recurrence rule.
        progression: SequenceProgression,
    },
}

#[derive(serde::Deserialize)]
enum RawXColumnMode {
    Numbers { subcolumn_mode: SubcolumnMode },
    DateOrElapsedTime { unit_label: String },
    GeneratedSequence { start: f64, step: f64, progression: SequenceProgression },
}

impl<'de> serde::Deserialize<'de> for XColumnMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = RawXColumnMode::deserialize(deserializer)?;
        let mode = match raw {
            RawXColumnMode::Numbers { subcolumn_mode } => Self::Numbers { subcolumn_mode },
            RawXColumnMode::DateOrElapsedTime { unit_label } => Self::DateOrElapsedTime { unit_label },
            RawXColumnMode::GeneratedSequence { start, step, progression } => Self::GeneratedSequence { start, step, progression },
        };
        mode.validate().map_err(serde::de::Error::custom)?;
        Ok(mode)
    }
}

impl Default for XColumnMode {
    fn default() -> Self {
        Self::Numbers { subcolumn_mode: SubcolumnMode::Single }
    }
}

impl XColumnMode {
    /// Number of stored `x_cells` subcolumns per row (`0` for [`Self::GeneratedSequence`], `1` for [`Self::DateOrElapsedTime`], or `subcolumn_mode.subcolumn_count()` for [`Self::Numbers`]).
    #[must_use]
    pub const fn subcolumn_count(&self) -> usize {
        match self {
            Self::Numbers { subcolumn_mode } => subcolumn_mode.subcolumn_count(),
            Self::DateOrElapsedTime { .. } => 1,
            Self::GeneratedSequence { .. } => 0,
        }
    }

    /// Validate X-column mode constraints (`MAX_SUBCOLUMNS`, non-zero raw replicates, unit label length)
    /// without checking numeric sequence finiteness (used by `XyTable::validate` so higher-level
    /// non-finite float sweeps can report `NonFiniteFloat` directly).
    pub fn validate_subcolumn_only(&self) -> Result<(), DocError> {
        match self {
            Self::Numbers { subcolumn_mode } => subcolumn_mode.validate(),
            Self::DateOrElapsedTime { unit_label } => validate_title(unit_label),
            Self::GeneratedSequence { .. } => Ok(()),
        }
    }

    /// Validate X-column mode constraints (`MAX_SUBCOLUMNS`, non-zero raw replicates, unit label length,
    /// and finite `GeneratedSequence` `start`/`step`).
    pub fn validate(&self) -> Result<(), DocError> {
        self.validate_subcolumn_only()?;
        if let Self::GeneratedSequence { start, step, .. } = self
            && (!start.is_finite() || !step.is_finite())
        {
            return Err(DocError::InvalidCellValue { archetype: TableKind::Xy, row: 0, col: 0, reason: "x_mode.generated_sequence" });
        }
        Ok(())
    }
}

validated_serde_struct! {
    /// Archetype 1: Continuous independent X variable paired with one or more Y response series.
    pub struct XyTable {
        /// Display title of the independent *X* column (default `"X"`).
        pub x_title: String,
        /// Optional per-subcolumn display titles for the independent *X* column (`empty` or `len() == x_mode.subcolumn_count()`, each `<= MAX_TITLE_BYTES`).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub x_subcolumn_titles: Vec<String>,
        /// Optional fixed decimal places for *X* column grid display formatting (`0..=15`; `None` uses automatic formatting).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub x_display_decimals: Option<u8>,
        /// Storage and evaluation mode of the independent *X* column.
        pub x_mode: XColumnMode,
        /// Per-row *X* cells (`x_cells[row][subcol]`; width matches [`XColumnMode::subcolumn_count`], or optional `0..=1` exclusion-carrier cells under `GeneratedSequence`).
        pub x_cells: crate::SharedVec<Vec<Cell>>,
        /// Optional per-row stub labels (`empty` or `len() == row_count()`).
        pub row_titles: Vec<String>,
        /// Whether the `Row Titles` stub column is visibly expanded in the spreadsheet UI.
        pub row_titles_expanded: bool,
        /// Replicate or pre-summarized subcolumn layout shared across all *Y* [`Self::data_sets`].
        pub y_subcolumn_mode: SubcolumnMode,
        /// Ordered *Y* response series columns (`A`, `B`, ...).
        pub data_sets: Vec<DataSetColumn>,
    }
    validate = |table| table.validate();
}

impl XyTable {
    /// Construct an `XyTable` with default single-column numeric *X* (`XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }`).
    pub fn new(y_subcolumn_mode: SubcolumnMode, data_set_count: usize, row_count: usize) -> Result<Self, DocError> {
        Self::new_with_x_mode(XColumnMode::default(), y_subcolumn_mode, data_set_count, row_count)
    }

    /// Construct an `XyTable` with explicit X-column mode (including optional X error subcolumns).
    pub fn new_with_x_mode(x_mode: XColumnMode, y_subcolumn_mode: SubcolumnMode, data_set_count: usize, row_count: usize) -> Result<Self, DocError> {
        x_mode.validate()?;
        validate_table_subcolumn_mode(TableKind::Xy, y_subcolumn_mode)?;
        validate_data_sets(data_set_count)?;
        validate_rows(row_count)?;
        let x_subs = x_mode.subcolumn_count();
        let y_subs = y_subcolumn_mode.subcolumn_count();
        validate_cell_grid(row_count, data_set_count, y_subs, x_subs)?;
        let mut data_sets = Vec::with_capacity(data_set_count);
        for idx in 0..data_set_count {
            data_sets.push(DataSetColumn::new(default_column_label(idx), row_count, y_subs)?);
        }
        Ok(Self {
            x_title: String::from("X"),
            x_subcolumn_titles: Vec::new(),
            x_display_decimals: None,
            x_mode,
            x_cells: vec![vec![Cell::empty(); x_subs]; row_count].into(),
            row_titles: vec![String::new(); row_count],
            row_titles_expanded: false,
            y_subcolumn_mode,
            data_sets,
        })
    }

    /// Number of allocated rows in the table.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.data_sets.first().map_or(self.x_cells.len(), DataSetColumn::row_count)
    }

    /// Evaluate or read the active independent `X` value at `row`.
    #[must_use]
    pub fn x_value_at(&self, row: usize) -> Option<f64> {
        if self.x_cells.get(row).and_then(|subs| subs.first()).is_some_and(|c| c.excluded) {
            return None;
        }
        self.raw_x_value_at(row)
    }

    /// Read or evaluate the finite `X` value at `row` regardless of cell exclusion status.
    #[must_use]
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    pub fn raw_x_value_at(&self, row: usize) -> Option<f64> {
        if row >= self.row_count() {
            return None;
        }
        match &self.x_mode {
            XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => {
                self.x_cells.get(row).and_then(|subs| subs.first()).and_then(|c| c.value.finite_f64())
            }
            XColumnMode::GeneratedSequence { start, step, progression } => {
                let val = match progression {
                    SequenceProgression::Arithmetic => *start + (row as f64) * *step,
                    SequenceProgression::Geometric => *start * step.powi(row.min(i32::MAX as usize) as i32),
                };
                val.is_finite().then_some(val)
            }
        }
    }

    /// Materialize the primary `X` cell at `row`, preserving both raw value and `excluded` mask.
    #[must_use]
    pub fn materialized_x_cell_at(&self, row: usize) -> Cell {
        if row >= self.row_count() {
            return Cell::empty();
        }
        match &self.x_mode {
            XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => {
                self.x_cells.get(row).and_then(|subs| subs.first()).cloned().unwrap_or_else(Cell::empty)
            }
            XColumnMode::GeneratedSequence { .. } => {
                let excluded = self.x_cells.get(row).and_then(|subs| subs.first()).is_some_and(|c| c.excluded);
                match self.raw_x_value_at(row) {
                    Some(v) => Cell { value: CellValue::Number(v), excluded },
                    None => Cell { value: CellValue::Empty, excluded },
                }
            }
        }
    }

    /// Audit the independent `X` row at `row`, returning `(excluded, non_numeric, has_entry)`
    /// consistently across [`XColumnMode::Numbers`], [`XColumnMode::DateOrElapsedTime`], and
    /// [`XColumnMode::GeneratedSequence`].
    ///
    /// - Under `GeneratedSequence`, `excluded` reads the exclusion carrier at `x_cells[row][0]`,
    ///   `non_numeric` is always `false` (stale text in `x_cells` is never evaluated), and
    ///   `has_entry` is `excluded || raw_x_value_at(row).is_some()`.
    /// - Under `Numbers` and `DateOrElapsedTime`, all subcells in `x_cells[row]` are inspected for
    ///   `excluded`, ignored non-numeric/non-finite content, and any non-empty or excluded entry.
    #[must_use]
    pub fn x_cell_audit_at(&self, row: usize) -> (bool, bool, bool) {
        if row >= self.row_count() {
            return (false, false, false);
        }
        match &self.x_mode {
            XColumnMode::GeneratedSequence { .. } => {
                let excluded = self.x_cells.get(row).and_then(|subs| subs.first()).is_some_and(|c| c.excluded);
                (excluded, false, excluded || self.raw_x_value_at(row).is_some())
            }
            XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => {
                let Some(subs) = self.x_cells.get(row) else {
                    return (false, false, false);
                };
                let excluded = subs.iter().any(|c| c.excluded);
                let non_numeric = subs.iter().any(crate::result_builder::is_ignored_non_numeric_cell);
                let has_entry = subs.iter().any(|c| c.excluded || !c.is_empty());
                (excluded, non_numeric, has_entry)
            }
        }
    }

    /// Set the primary `X` cell at `row` (subcolumn `0`).
    pub fn set_x_cell(&mut self, row: usize, cell: Cell) -> Result<(), DocError> {
        self.set_x_subcell(row, 0, cell)
    }

    /// Set an `X` cell or `X` error subcolumn at `(row, subcol)`.
    pub fn set_x_subcell(&mut self, row: usize, subcol: usize, cell: Cell) -> Result<(), DocError> {
        let Some(subs) = self.x_cells.get_mut(row) else {
            return Err(DocError::CellOutOfBounds { row, col: 0, subcol });
        };
        let Some(slot) = subs.get_mut(subcol) else {
            return Err(DocError::CellOutOfBounds { row, col: 0, subcol });
        };
        *slot = cell;
        Ok(())
    }

    /// Reconstruct parametric `(Mean, SD, N, SS_within)` for pre-summarized X rows.
    pub fn summarized_x_point(&self, row: usize) -> Result<Option<SummarizedPoint>, SummaryPointError> {
        let XColumnMode::Numbers { subcolumn_mode } = self.x_mode else {
            return Err(SummaryPointError::NotParametricSummaryMode { mode: SubcolumnMode::Single });
        };
        let Some(subcells) = self.x_cells.get(row) else {
            return Ok(None);
        };
        SummarizedPoint::reconstruct(subcolumn_mode, subcells)
    }

    /// Resolve the canonical scalar summary `X` value at `row` across every [`XColumnMode`].
    ///
    /// - `GeneratedSequence` / `DateOrElapsedTime`: delegates to [`Self::x_value_at`].
    /// - `Numbers` with `Single`: reads subcolumn `0` active numeric value.
    /// - `RawReplicates(_)`: compensated mean over all active finite replicates in `x_cells[row]` (`None` if none).
    /// - `MeanSdN | MeanSemN | MeanCvN`: validates and reconstructs [`SummarizedPoint`] via [`Self::summarized_x_point`],
    ///   returning `Ok(Some(pt.mean))` (or propagating [`SummaryPointError`]).
    /// - `MeanLowHigh | UpperLowerLimits | MedianIqr`: returns subcolumn `0` active numeric center.
    pub fn x_summary_at(&self, row: usize) -> Result<Option<f64>, SummaryPointError> {
        if row >= self.row_count() {
            return Ok(None);
        }
        match &self.x_mode {
            XColumnMode::GeneratedSequence { .. } | XColumnMode::DateOrElapsedTime { .. } => Ok(self.x_value_at(row)),
            XColumnMode::Numbers { subcolumn_mode } => match subcolumn_mode {
                SubcolumnMode::Single
                | SubcolumnMode::MeanSd
                | SubcolumnMode::MeanSem
                | SubcolumnMode::MeanLowHigh
                | SubcolumnMode::UpperLowerLimits
                | SubcolumnMode::MedianIqr => Ok(self.x_cells.get(row).and_then(|subs| subs.first()).and_then(Cell::active_number)),
                SubcolumnMode::RawReplicates(_) => {
                    let Some(subs) = self.x_cells.get(row) else {
                        return Ok(None);
                    };
                    let mut sum = 0.0_f64;
                    let mut comp = 0.0_f64;
                    let mut count = 0usize;
                    let mut max_abs = 0.0_f64;
                    for v in subs.iter().filter_map(Cell::active_number) {
                        let t = sum + v;
                        if sum.abs() >= v.abs() {
                            comp += (sum - t) + v;
                        } else {
                            comp += (v - t) + sum;
                        }
                        sum = t;
                        max_abs = max_abs.max(v.abs());
                        count += 1;
                    }
                    if count == 0 {
                        return Ok(None);
                    }
                    let total = sum + comp;
                    let mean = if total.is_finite() {
                        total / (count as f64)
                    } else if max_abs > 0.0 {
                        let mut scaled_sum = 0.0_f64;
                        let mut scaled_comp = 0.0_f64;
                        for v in subs.iter().filter_map(Cell::active_number) {
                            let sv = v / max_abs;
                            let t = scaled_sum + sv;
                            if scaled_sum.abs() >= sv.abs() {
                                scaled_comp += (scaled_sum - t) + sv;
                            } else {
                                scaled_comp += (sv - t) + scaled_sum;
                            }
                            scaled_sum = t;
                        }
                        ((scaled_sum + scaled_comp) / (count as f64)) * max_abs
                    } else {
                        0.0
                    };
                    Ok(mean.is_finite().then_some(mean))
                }
                SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN | SubcolumnMode::MeanCvN => {
                    self.summarized_x_point(row).map(|opt| opt.map(|pt| pt.mean))
                }
            },
        }
    }

    /// Reconstruct parametric `(Mean, SD, N, SS_within)` for pre-summarized Y rows.
    pub fn summarized_y_point(&self, row: usize, data_set: usize) -> Result<Option<SummarizedPoint>, SummaryPointError> {
        let Some(ds) = self.data_sets.get(data_set) else {
            return Ok(None);
        };
        let Some(subcells) = ds.cells.get(row) else {
            return Ok(None);
        };
        SummarizedPoint::reconstruct(self.y_subcolumn_mode, subcells)
    }

    /// Collect all non-excluded finite `(x, y)` replicate observations for `data_set`.
    #[must_use]
    pub fn active_xy_pairs(&self, data_set: usize) -> Vec<(f64, f64)> {
        let Some(ds) = self.data_sets.get(data_set) else {
            return Vec::new();
        };
        let mut pairs = Vec::with_capacity(ds.cells.len());
        for (row, subcells) in ds.cells.iter().enumerate() {
            let Some(x) = self.x_summary_at(row).ok().flatten() else {
                continue;
            };
            if self.y_subcolumn_mode.supports_parametric_moments() {
                if let Some(pt) = SummarizedPoint::reconstruct(self.y_subcolumn_mode, subcells).ok().flatten() {
                    pairs.push((x, pt.mean));
                }
            } else if self.y_subcolumn_mode.is_pre_summarized() {
                if let Some(mean) = subcells.first().and_then(Cell::active_number) {
                    pairs.push((x, mean));
                }
            } else {
                for cell in subcells {
                    if let Some(y) = cell.active_number() {
                        pairs.push((x, y));
                    }
                }
            }
        }
        pairs
    }

    /// Validate rectangular row/subcolumn invariants, X-column mode, display metadata, and dimension caps.
    pub fn validate(&self) -> Result<(), DocError> {
        validate_title(&self.x_title)?;
        self.x_mode.validate()?;
        validate_subcolumn_titles(TableKind::Xy, 0, &self.x_subcolumn_titles, self.x_mode.subcolumn_count())?;
        validate_display_decimals(TableKind::Xy, 0, self.x_display_decimals)?;
        validate_table_subcolumn_mode(TableKind::Xy, self.y_subcolumn_mode)?;
        let row_count = self.row_count();
        validate_rows(row_count)?;
        validate_rows(self.x_cells.len())?;
        if self.x_cells.len() != row_count {
            return Err(DocError::InvalidCellValue {
                archetype: TableKind::Xy,
                row: self.x_cells.len(),
                col: 0,
                reason: "X column row count does not match table row count",
            });
        }
        let x_subs = match &self.x_mode {
            XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => {
                let expected = self.x_mode.subcolumn_count();
                for (row_idx, row) in self.x_cells.iter().enumerate() {
                    if row.len() > MAX_SUBCOLUMNS {
                        return Err(DocError::TooManySubcolumns { count: row.len(), max: MAX_SUBCOLUMNS });
                    }
                    if row.len() != expected {
                        return Err(DocError::InvalidCellValue {
                            archetype: TableKind::Xy,
                            row: row_idx,
                            col: 0,
                            reason: "X row subcolumn count does not match X column mode",
                        });
                    }
                }
                expected
            }
            XColumnMode::GeneratedSequence { .. } => {
                let width = self.x_cells.first().map_or(0, Vec::len);
                if width > MAX_SUBCOLUMNS {
                    return Err(DocError::TooManySubcolumns { count: width, max: MAX_SUBCOLUMNS });
                }
                for (row_idx, row) in self.x_cells.iter().enumerate() {
                    if row.len() > MAX_SUBCOLUMNS {
                        return Err(DocError::TooManySubcolumns { count: row.len(), max: MAX_SUBCOLUMNS });
                    }
                    if row.len() != width {
                        return Err(DocError::InvalidCellValue {
                            archetype: TableKind::Xy,
                            row: row_idx,
                            col: 0,
                            reason: "X cell row widths are not rectangular",
                        });
                    }
                }
                width
            }
        };
        let y_subs = self.y_subcolumn_mode.subcolumn_count();
        validate_cell_grid(row_count, self.data_sets.len(), y_subs, x_subs)?;
        validate_title_vec(TableKind::Xy, &self.row_titles, row_count, "row title count does not match table row count")?;
        validate_dataset_column_grid(TableKind::Xy, &self.data_sets, row_count, y_subs)
    }
}
