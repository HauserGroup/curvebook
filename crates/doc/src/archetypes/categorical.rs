//! Archetypes 4, 5 & 6: [`ContingencyTable`], [`SurvivalTable`], and [`PartsOfWholeTable`].

use super::common::{DataSetColumn, default_column_label, validate_dataset_column_grid, validate_title_vec};
use crate::TableKind;
use crate::cell::{Cell, CellValue};
use crate::error::{DocError, validate_cell_grid, validate_data_sets, validate_rows, validate_title};

// ============================================================================
// 4. Contingency Table
// ============================================================================

validated_serde_struct! {
    /// Archetype 4: Categorical cross-tabulation of non-negative integer counts (`R × C`).
    pub struct ContingencyTable {
        /// Display name of the row classification variable (for example `"Exposure"`).
        pub row_factor_title: String,
        /// Display name of the column classification variable (for example `"Outcome"`).
        pub column_factor_title: String,
        /// Category labels for each row (`empty` or `len() == row_count()`).
        pub row_titles: Vec<String>,
        /// Single-subcolumn category columns storing non-negative integer counts.
        pub data_sets: Vec<DataSetColumn>,
    }
    validate = |table| table.validate();
}

impl ContingencyTable {
    /// Construct an `row_count × column_count` contingency table initialized with empty cells.
    pub fn new(column_count: usize, row_count: usize) -> Result<Self, DocError> {
        validate_data_sets(column_count)?;
        validate_rows(row_count)?;
        validate_cell_grid(row_count, column_count, 1, 0)?;
        let mut data_sets = Vec::with_capacity(column_count);
        for idx in 0..column_count {
            data_sets.push(DataSetColumn::new(default_column_label(idx), row_count, 1)?);
        }
        Ok(Self {
            row_factor_title: String::from("Outcome / Exposure"),
            column_factor_title: String::from("Group"),
            row_titles: vec![String::new(); row_count],
            data_sets,
        })
    }

    /// Number of row categories in the contingency table.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.data_sets.first().map_or(self.row_titles.len(), DataSetColumn::row_count)
    }

    /// Extract a validated non-negative integer count at `(row, col)`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    pub fn count_at(&self, row: usize, col: usize) -> Result<Option<u64>, DocError> {
        let Some(cell) = self.data_sets.get(col).and_then(|ds| ds.cell(row, 0)) else {
            return Err(DocError::CellOutOfBounds { row, col, subcol: 0 });
        };
        if cell.excluded || cell.is_empty() {
            return Ok(None);
        }
        match &cell.value {
            CellValue::Empty => Ok(None),
            CellValue::Number(v) if v.is_finite() && *v >= 0.0 && v.fract() == 0.0 && *v < ((1_u128 << 64) as f64) => Ok(Some(*v as u64)),
            CellValue::Number(v) if v.is_finite() && *v >= 0.0 && v.fract() != 0.0 => Err(DocError::InvalidCellValue {
                archetype: TableKind::Contingency,
                row,
                col,
                reason: "contingency tests require whole-number raw counts, not percentages or decimals",
            }),
            _ => Err(DocError::InvalidCellValue {
                archetype: TableKind::Contingency,
                row,
                col,
                reason: "contingency tests require non-negative whole-number raw counts, not percentages or decimals",
            }),
        }
    }

    /// Validate that every non-excluded non-empty cell is a non-negative integer count.
    pub fn validate_counts(&self) -> Result<(), DocError> {
        for col in 0..self.data_sets.len() {
            for row in 0..self.row_count() {
                let _ = self.count_at(row, col)?;
            }
        }
        Ok(())
    }

    /// Validate rectangular row/subcolumn invariants, factor titles, and dimension caps.
    pub fn validate(&self) -> Result<(), DocError> {
        validate_title(&self.row_factor_title)?;
        validate_title(&self.column_factor_title)?;
        let row_count = self.row_count();
        validate_rows(row_count)?;
        validate_cell_grid(row_count, self.data_sets.len(), 1, 0)?;
        validate_title_vec(TableKind::Contingency, &self.row_titles, row_count, "row title count does not match table row count")?;
        validate_dataset_column_grid(TableKind::Contingency, &self.data_sets, row_count, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contingency_validate_counts_accepts_non_negative_integers_and_rejects_invalid_cells() {
        let mut table = ContingencyTable::new(2, 2).expect("2x2 contingency table");
        *table.data_sets[0].cell_mut(0, 0).expect("cell (0,0)") = Cell::number(0.0);
        *table.data_sets[0].cell_mut(1, 0).expect("cell (1,0)") = Cell::number(14.0);
        // Excluded non-integer cell is ignored by count validation.
        let mut excluded_bad = Cell::number(-3.5);
        excluded_bad.excluded = true;
        *table.data_sets[1].cell_mut(0, 0).expect("cell (0,1)") = excluded_bad;
        assert!(table.validate_counts().is_ok());

        // Negative count must be rejected.
        *table.data_sets[1].cell_mut(1, 0).expect("cell (1,1)") = Cell::number(-1.0);
        assert!(matches!(table.validate_counts(), Err(DocError::InvalidCellValue { archetype: TableKind::Contingency, row: 1, col: 1, .. })));

        // Fractional count must be rejected.
        *table.data_sets[1].cell_mut(1, 0).expect("cell (1,1)") = Cell::number(2.5);
        assert!(matches!(table.validate_counts(), Err(DocError::InvalidCellValue { archetype: TableKind::Contingency, row: 1, col: 1, .. })));

        // Text cell must be rejected.
        *table.data_sets[1].cell_mut(1, 0).expect("cell (1,1)") = Cell::text("abc");
        assert!(matches!(table.validate_counts(), Err(DocError::InvalidCellValue { archetype: TableKind::Contingency, row: 1, col: 1, .. })));
    }
}

// ============================================================================
// 5. Survival Table
// ============================================================================

/// Subject endpoint status in a [`SurvivalTable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SurvivalStatus {
    /// Subject experienced the endpoint event of interest (death, relapse, failure) at `time`.
    Event,
    /// Subject was right-censored (lost to follow-up or study end without event) at `time`.
    Censored,
}

/// Validated time-to-event record for a single subject.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SurvivalObservation {
    /// Zero-based originating row index in [`SurvivalTable`].
    pub row: usize,
    /// Non-negative elapsed follow-up time (`>= 0.0`, finite) in the table's time units.
    pub time: f64,
    /// Endpoint event vs right-censored indicator.
    pub status: SurvivalStatus,
}

validated_serde_struct! {
    /// Archetype 5: Time-to-event survival table (`t >= 0`, configurable event/censored status codes).
    pub struct SurvivalTable {
        /// Display header for the elapsed-time column (default `"Elapsed Time"`).
        pub time_title: String,
        /// Per-row non-negative elapsed follow-up time cells (`len() == row_count()`).
        pub times: crate::SharedVec<Cell>,
        /// Integer indicator code denoting [`SurvivalStatus::Event`] (default `1`).
        pub event_code: i64,
        /// Integer indicator code denoting [`SurvivalStatus::Censored`] (default `0`).
        pub censored_code: i64,
        /// Optional subject row identifiers (`empty` or `len() == row_count()`).
        pub row_titles: Vec<String>,
        /// Whether the `Row Titles` stub column is visibly expanded in the spreadsheet UI.
        pub row_titles_expanded: bool,
        /// Treatment/cohort arm columns; each non-empty cell in cohort `c` at row `r` holds `event_code` or `censored_code` for a subject at `times[r]`.
        pub cohorts: Vec<DataSetColumn>,
    }
    validate = |table| table.validate();
}

impl SurvivalTable {
    /// Construct a `SurvivalTable` with `cohort_count` arms, `row_count` rows, `event_code = 1`, and `censored_code = 0`.
    pub fn new(cohort_count: usize, row_count: usize) -> Result<Self, DocError> {
        validate_data_sets(cohort_count)?;
        validate_rows(row_count)?;
        validate_cell_grid(row_count, cohort_count, 1, 1)?;
        let mut cohorts = Vec::with_capacity(cohort_count);
        for idx in 0..cohort_count {
            cohorts.push(DataSetColumn::new(default_column_label(idx), row_count, 1)?);
        }
        Ok(Self {
            time_title: String::from("Elapsed Time"),
            times: crate::SharedVec::from_vec(vec![Cell::empty(); row_count]),
            event_code: 1,
            censored_code: 0,
            row_titles: vec![String::new(); row_count],
            row_titles_expanded: false,
            cohorts,
        })
    }

    /// Number of allocated subject rows in the survival table.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.times.len()
    }

    /// Extract validated `(time, Event | Censored)` observations for `cohort_idx`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub fn cohort_observations(&self, cohort_idx: usize) -> Result<Vec<SurvivalObservation>, DocError> {
        let Some(cohort) = self.cohorts.get(cohort_idx) else {
            return Err(DocError::CellOutOfBounds { row: 0, col: cohort_idx, subcol: 0 });
        };
        let mut out = Vec::new();
        for (row, status_subs) in cohort.cells.iter().enumerate() {
            let Some(status_cell) = status_subs.first() else {
                continue;
            };
            if status_cell.excluded || status_cell.is_empty() {
                continue;
            }
            let Some(time_cell) = self.times.get(row) else {
                continue;
            };
            if time_cell.excluded || time_cell.is_empty() {
                continue;
            }
            let Some(t) = time_cell.active_number() else {
                return Err(DocError::InvalidCellValue {
                    archetype: TableKind::Survival,
                    row,
                    col: 0,
                    reason: "elapsed survival time must be numeric",
                });
            };
            if t < 0.0 {
                return Err(DocError::InvalidCellValue { archetype: TableKind::Survival, row, col: 0, reason: "elapsed survival time must be >= 0" });
            }
            let Some(code_f) = status_cell.active_number() else {
                return Err(DocError::InvalidCellValue {
                    archetype: TableKind::Survival,
                    row,
                    col: cohort_idx,
                    reason: "survival status code must be an integer matching event_code or censored_code",
                });
            };
            if code_f.fract() != 0.0 || code_f < (i64::MIN as f64) || code_f >= ((1_u128 << 63) as f64) {
                return Err(DocError::InvalidCellValue {
                    archetype: TableKind::Survival,
                    row,
                    col: cohort_idx,
                    reason: "survival status code must be an exact integer",
                });
            }
            let code = code_f as i64;
            let status = if code == self.event_code {
                SurvivalStatus::Event
            } else if code == self.censored_code {
                SurvivalStatus::Censored
            } else {
                return Err(DocError::InvalidCellValue {
                    archetype: TableKind::Survival,
                    row,
                    col: cohort_idx,
                    reason: "unrecognized survival status code",
                });
            };
            out.push(SurvivalObservation { row, time: t, status });
        }
        Ok(out)
    }

    /// Validate rectangular row/subcolumn invariants, time title, and dimension caps.
    pub fn validate(&self) -> Result<(), DocError> {
        validate_title(&self.time_title)?;
        if self.event_code == self.censored_code {
            return Err(DocError::InvalidCellValue {
                archetype: TableKind::Survival,
                row: 0,
                col: 0,
                reason: "survival event_code and censored_code must differ",
            });
        }
        let row_count = self.row_count();
        validate_rows(row_count)?;
        validate_cell_grid(row_count, self.cohorts.len(), 1, 1)?;
        validate_title_vec(TableKind::Survival, &self.row_titles, row_count, "row title count does not match table row count")?;
        validate_dataset_column_grid(TableKind::Survival, &self.cohorts, row_count, 1)
    }
}

// ============================================================================
// 6. Parts of Whole Table
// ============================================================================

/// Validated non-negative slice observation and normalized fraction of total.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SliceFraction {
    /// Zero-based row index of the slice.
    pub row: usize,
    /// Category label for the slice.
    pub label: String,
    /// Raw non-negative slice magnitude (`>= 0.0`).
    pub value: f64,
    /// Unit proportion `value / sum(values)` in `[0.0, 1.0]` (`0.0` when the series sum is `0.0`).
    pub fraction: f64,
}

validated_serde_struct! {
    /// Archetype 6: Mutually exclusive categorical slices summing to a whole.
    pub struct PartsOfWholeTable {
        /// Per-row category labels (`empty` or `len() == row_count()`).
        pub slice_labels: Vec<String>,
        /// Single-subcolumn series of non-negative slice magnitudes.
        pub data_sets: Vec<DataSetColumn>,
    }
    validate = |table| table.validate();
}

impl PartsOfWholeTable {
    /// Construct a `PartsOfWholeTable` with `series_count` series and `row_count` slice rows.
    pub fn new(series_count: usize, row_count: usize) -> Result<Self, DocError> {
        validate_data_sets(series_count)?;
        validate_rows(row_count)?;
        validate_cell_grid(row_count, series_count, 1, 0)?;
        let mut data_sets = Vec::with_capacity(series_count);
        for idx in 0..series_count {
            data_sets.push(DataSetColumn::new(default_column_label(idx), row_count, 1)?);
        }
        Ok(Self { slice_labels: vec![String::new(); row_count], data_sets })
    }

    /// Number of slice rows in the table.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.data_sets.first().map_or(self.slice_labels.len(), DataSetColumn::row_count)
    }

    /// Compute `(label, value, fraction)` for all non-excluded slices in `data_set`.
    pub fn fractions_for_series(&self, data_set: usize) -> Result<Vec<SliceFraction>, DocError> {
        let Some(ds) = self.data_sets.get(data_set) else {
            return Err(DocError::CellOutOfBounds { row: 0, col: data_set, subcol: 0 });
        };
        let mut raw_slices = Vec::with_capacity(ds.cells.len());
        let mut max_val = 0.0_f64;
        for (row, subs) in ds.cells.iter().enumerate() {
            let Some(cell) = subs.first() else { continue };
            let Some(val) = cell.active_number() else { continue };
            if val < 0.0 {
                return Err(DocError::InvalidCellValue {
                    archetype: TableKind::PartsOfWhole,
                    row,
                    col: data_set,
                    reason: "parts-of-whole slice values must be >= 0",
                });
            }
            if val > max_val {
                max_val = val;
            }
            let label = self.slice_labels.get(row).cloned().unwrap_or_default();
            raw_slices.push((row, label, val));
        }
        let scaled_total: f64 = if max_val > 0.0 { raw_slices.iter().map(|(_, _, val)| *val / max_val).sum() } else { 0.0 };
        Ok(raw_slices
            .into_iter()
            .map(|(row, label, value)| SliceFraction {
                row,
                label,
                value,
                fraction: if max_val > 0.0 && scaled_total > 0.0 { (value / max_val) / scaled_total } else { 0.0 },
            })
            .collect())
    }

    /// Validate rectangular row/subcolumn invariants, slice labels, and dimension caps.
    pub fn validate(&self) -> Result<(), DocError> {
        let row_count = self.row_count();
        validate_rows(row_count)?;
        validate_cell_grid(row_count, self.data_sets.len(), 1, 0)?;
        validate_title_vec(TableKind::PartsOfWhole, &self.slice_labels, row_count, "slice label count does not match table row count")?;
        validate_dataset_column_grid(TableKind::PartsOfWhole, &self.data_sets, row_count, 1)
    }
}
