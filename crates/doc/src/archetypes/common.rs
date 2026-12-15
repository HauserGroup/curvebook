//! Shared table building blocks (`CellCoord`, `DataSetColumn`, `SequenceProgression`) and validation helpers.

use crate::TableKind;
use crate::cell::{Cell, SubcolumnMode};
use crate::error::{
    DocError, MAX_DISPLAY_DECIMALS, MAX_SUBCOLUMNS, validate_cell_grid, validate_data_sets, validate_rows, validate_subcolumns, validate_title,
};

/// Zero-based 3D cell address `(row, col, subcol)` inside a data table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, serde::Serialize, serde::Deserialize)]
pub struct CellCoord {
    /// Zero-based row index (`0..row_count`).
    pub row: usize,
    /// Zero-based data-set, cohort, variable, or group column index (`0..column_count`).
    pub col: usize,
    /// Zero-based replicate, summary, or biological-unit subcolumn index (`0..subcolumn_count`).
    pub subcol: usize,
}

impl CellCoord {
    /// Construct a zero-based `(row, col, subcol)` cell coordinate.
    #[must_use]
    pub const fn new(row: usize, col: usize, subcol: usize) -> Self {
        Self { row, col, subcol }
    }
}

/// Default spreadsheet-style column title (`A`, `B`, ..., `Z`, `AA`, `AB`, ...).
#[must_use]
pub fn default_column_label(mut index: usize) -> String {
    let mut chars = Vec::new();
    loop {
        let rem = (index % 26) as u8;
        chars.push(char::from(b'A' + rem));
        if index < 26 {
            break;
        }
        index = (index / 26) - 1;
    }
    chars.reverse();
    chars.into_iter().collect()
}

/// Named data-set column (`A`, `B`, ...) storing `[row][subcolumn]` cells.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DataSetColumn {
    /// Column header title (`<= MAX_TITLE_BYTES` UTF-8 bytes; numeric titles can also supply hooked concentrations via [`crate::HookSource::ColumnTitleValue`]).
    pub title: String,
    /// Optional per-subcolumn display titles (`empty` or `len() == subcolumn_count()`, each `<= MAX_TITLE_BYTES`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subcolumn_titles: Vec<String>,
    /// Optional fixed decimal places for grid display formatting (`0..=15`; `None` uses automatic formatting).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_decimals: Option<u8>,
    /// Rectangular 2D grid indexed as `cells[row][subcol]`.
    pub cells: crate::SharedVec<Vec<Cell>>,
}

impl DataSetColumn {
    /// Allocate an empty `DataSetColumn` validated against dimension and title caps.
    pub fn new(title: impl Into<String>, row_count: usize, subcolumn_count: usize) -> Result<Self, DocError> {
        let title = title.into();
        validate_title(&title)?;
        validate_rows(row_count)?;
        validate_subcolumns(subcolumn_count)?;
        validate_cell_grid(row_count, 1, subcolumn_count, 0)?;
        Ok(Self {
            title,
            subcolumn_titles: Vec::new(),
            display_decimals: None,
            cells: crate::SharedVec::from_vec(vec![vec![Cell::empty(); subcolumn_count]; row_count]),
        })
    }

    /// Number of allocated rows in this data-set column.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.cells.len()
    }

    /// Number of subcolumns per row (`0` when `row_count == 0`).
    #[must_use]
    pub fn subcolumn_count(&self) -> usize {
        self.cells.first().map_or(0, Vec::len)
    }

    /// Borrow the cell at `(row, subcol)`, returning `None` if out of bounds.
    #[must_use]
    pub fn cell(&self, row: usize, subcol: usize) -> Option<&Cell> {
        self.cells.get(row).and_then(|r| r.get(subcol))
    }

    /// Mutably borrow the cell at `(row, subcol)`, returning `None` if out of bounds.
    pub fn cell_mut(&mut self, row: usize, subcol: usize) -> Option<&mut Cell> {
        self.cells.get_mut(row).and_then(|r| r.get_mut(subcol))
    }

    /// Grow row count to at least `min_rows` using `subcolumn_count` empty cells per added row.
    pub fn ensure_rows(&mut self, min_rows: usize, subcolumn_count: usize) -> Result<(), DocError> {
        validate_rows(min_rows)?;
        validate_subcolumns(subcolumn_count)?;
        validate_cell_grid(min_rows, 1, subcolumn_count, 0)?;
        if self.cells.len() < min_rows {
            self.cells.resize_with(min_rows, || vec![Cell::empty(); subcolumn_count]);
        }
        Ok(())
    }
}

// ============================================================================
// 1. XY Table
// ============================================================================

/// Progression rule for generated X sequences (`X0`, `Delta X`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum SequenceProgression {
    /// `X_r = start + r * step`.
    #[default]
    Arithmetic,
    /// `X_r = start * step^r`.
    Geometric,
}

/// Check that `titles` is either empty (omitted/legacy) or matches `row_count` and every string is within `MAX_TITLE_BYTES`.
pub(super) fn validate_title_vec(kind: TableKind, titles: &[String], row_count: usize, mismatch_reason: &'static str) -> Result<(), DocError> {
    if !titles.is_empty() && titles.len() != row_count {
        return Err(DocError::InvalidCellValue { archetype: kind, row: titles.len(), col: 0, reason: mismatch_reason });
    }
    for title in titles {
        validate_title(title)?;
    }
    Ok(())
}

/// Check that optional fixed grid display decimal places lie within `0..=MAX_DISPLAY_DECIMALS`.
pub(super) fn validate_display_decimals(kind: TableKind, col_idx: usize, decimals: Option<u8>) -> Result<(), DocError> {
    if decimals.is_some_and(|d| d > MAX_DISPLAY_DECIMALS) {
        return Err(DocError::InvalidCellValue { archetype: kind, row: 0, col: col_idx, reason: "display_decimals must be in 0..=15" });
    }
    Ok(())
}

/// Check that optional per-subcolumn display titles are either empty or match `expected_subcols`
/// and every entry stays within [`crate::MAX_TITLE_BYTES`].
pub(super) fn validate_subcolumn_titles(kind: TableKind, col_idx: usize, titles: &[String], expected_subcols: usize) -> Result<(), DocError> {
    if !titles.is_empty() && titles.len() != expected_subcols {
        return Err(DocError::InvalidCellValue {
            archetype: kind,
            row: titles.len(),
            col: col_idx,
            reason: "subcolumn_titles length does not match subcolumn count",
        });
    }
    for title in titles {
        validate_title(title)?;
    }
    Ok(())
}

/// Check that every [`DataSetColumn`] has rectangular dimensions `(row_count × expected_subcols)`
/// and valid titles, display metadata, and subcolumn bounds.
pub(super) fn validate_dataset_column_grid(
    kind: TableKind,
    columns: &[DataSetColumn],
    row_count: usize,
    expected_subcols: usize,
) -> Result<(), DocError> {
    validate_data_sets(columns.len())?;
    validate_subcolumns(expected_subcols)?;
    for (col_idx, col) in columns.iter().enumerate() {
        validate_title(&col.title)?;
        validate_subcolumn_titles(kind, col_idx, &col.subcolumn_titles, expected_subcols)?;
        validate_display_decimals(kind, col_idx, col.display_decimals)?;
        validate_rows(col.cells.len())?;
        if col.cells.len() != row_count {
            return Err(DocError::InvalidCellValue {
                archetype: kind,
                row: col.cells.len(),
                col: col_idx,
                reason: "column row count does not match table row count",
            });
        }
        for (row_idx, row) in col.cells.iter().enumerate() {
            if row.len() > MAX_SUBCOLUMNS {
                return Err(DocError::TooManySubcolumns { count: row.len(), max: MAX_SUBCOLUMNS });
            }
            if row.len() != expected_subcols {
                return Err(DocError::InvalidCellValue {
                    archetype: kind,
                    row: row_idx,
                    col: col_idx,
                    reason: "row subcolumn count does not match table subcolumn mode",
                });
            }
        }
    }
    Ok(())
}

/// Validate a primary `SubcolumnMode` against `kind` and subcolumn count caps.
pub(super) fn validate_table_subcolumn_mode(kind: TableKind, mode: SubcolumnMode) -> Result<(), DocError> {
    mode.validate()?;
    if !kind.allows_subcolumn_mode(mode) {
        return Err(DocError::IncompatibleSubcolumnMode { archetype: kind, mode });
    }
    Ok(())
}
