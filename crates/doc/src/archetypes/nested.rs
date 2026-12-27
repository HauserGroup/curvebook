//! Archetype 8: Hierarchical treatment -> biological unit -> technical replicate table ([`NestedTable`]).

use super::common::{default_column_label, validate_title_vec};
use crate::TableKind;
use crate::cell::Cell;
use crate::error::{
    DocError, MAX_SUBCOLUMNS, MAX_TITLE_BYTES, truncate_utf8_to_bytes, validate_cell_grid, validate_data_sets, validate_rows, validate_sheet_cells,
    validate_subcolumns, validate_title,
};

// ============================================================================
// 8. Nested Table
// ============================================================================

/// Experimental group (`A`, `B`, ...) containing biological-unit subcolumns (`A:1`, `A:2`, ...)
/// with technical replicates stacked down rows (`docs/implementation/data-tables-and-transforms.md` §2).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NestedGroupColumn {
    /// Top-level experimental treatment group title (for example `"Control"` or `"Treated"`).
    pub title: String,
    /// Second-level biological sub-unit labels (`len() == biological_unit_count()`, for example `["A:1", "A:2", "A:3"]`).
    pub subcolumn_titles: Vec<String>,
    /// Technical replicate grid indexed as `cells[tech_replicate_row][bio_unit_subcol]`.
    pub cells: crate::SharedVec<Vec<Cell>>,
}

/// Format a default nested subcolumn label `"{group_title}:{unit_one_based}"` bounded to
/// [`crate::error::MAX_TITLE_BYTES`] on a UTF-8 character boundary.
pub(crate) fn format_nested_subcolumn_title(group_title: &str, unit_one_based: usize) -> String {
    let suffix = format!(":{unit_one_based}");
    let max_prefix = MAX_TITLE_BYTES.saturating_sub(suffix.len());
    let prefix = truncate_utf8_to_bytes(group_title, max_prefix);
    format!("{prefix}{suffix}")
}

impl NestedGroupColumn {
    /// Allocate an empty `NestedGroupColumn` with `biological_unit_count` subcolumns and `row_count` technical-replicate rows.
    pub fn new(title: impl Into<String>, biological_unit_count: usize, row_count: usize) -> Result<Self, DocError> {
        let title = title.into();
        validate_title(&title)?;
        validate_subcolumns(biological_unit_count)?;
        validate_rows(row_count)?;
        validate_cell_grid(row_count, 1, biological_unit_count, 0)?;
        let subcolumn_titles = (1..=biological_unit_count).map(|i| format_nested_subcolumn_title(&title, i)).collect();
        Ok(Self { title, subcolumn_titles, cells: crate::SharedVec::from_vec(vec![vec![Cell::empty(); biological_unit_count]; row_count]) })
    }

    /// Number of nested biological experimental units (subcolumns) inside this group.
    #[must_use]
    pub fn biological_unit_count(&self) -> usize {
        self.subcolumn_titles.len()
    }

    /// Number of biological units with at least one active numeric value.
    #[must_use]
    pub fn active_unit_count(&self) -> usize {
        (0..self.biological_unit_count()).filter(|&b| self.cells.iter().any(|row| row.get(b).and_then(crate::Cell::active_number).is_some())).count()
    }
}

validated_serde_struct! {
    /// Archetype 8: Hierarchical two-level design (experimental groups -> biological units -> technical replicates).
    pub struct NestedTable {
        /// Optional per-row technical-replicate stub labels (`empty` or `len() == row_count()`).
        pub row_titles: Vec<String>,
        /// Whether the `Row Titles` stub column is visibly expanded in the spreadsheet UI.
        pub row_titles_expanded: bool,
        /// Ordered top-level experimental treatment groups.
        pub groups: Vec<NestedGroupColumn>,
    }
    validate = |table| table.validate();
}

impl NestedTable {
    /// Construct a `NestedTable` with `group_count` treatments, `biological_units_per_group` subcolumns per treatment, and `row_count` technical-replicate rows.
    pub fn new(group_count: usize, biological_units_per_group: usize, row_count: usize) -> Result<Self, DocError> {
        validate_data_sets(group_count)?;
        validate_subcolumns(biological_units_per_group)?;
        validate_rows(row_count)?;
        validate_cell_grid(row_count, group_count, biological_units_per_group, 0)?;
        let mut groups = Vec::with_capacity(group_count);
        for idx in 0..group_count {
            groups.push(NestedGroupColumn::new(default_column_label(idx), biological_units_per_group, row_count)?);
        }
        Ok(Self { row_titles: vec![String::new(); row_count], row_titles_expanded: false, groups })
    }

    /// Number of technical-replicate rows in the table.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.groups.first().map_or(self.row_titles.len(), |g| g.cells.len())
    }

    /// Non-excluded finite technical replicates inside `(group_idx, biological_unit_idx)`.
    #[must_use]
    pub fn active_technical_replicates(&self, group_idx: usize, bio_unit_idx: usize) -> Vec<f64> {
        let Some(group) = self.groups.get(group_idx) else {
            return Vec::new();
        };
        group.cells.iter().filter_map(|row| row.get(bio_unit_idx).and_then(Cell::active_number)).collect()
    }

    /// Validate rectangular row/subcolumn invariants across groups, unit headers, and dimension caps.
    pub fn validate(&self) -> Result<(), DocError> {
        let row_count = self.row_count();
        validate_rows(row_count)?;
        validate_data_sets(self.groups.len())?;
        validate_title_vec(TableKind::Nested, &self.row_titles, row_count, "row title count does not match table row count")?;
        let mut total_cells: usize = 0;
        for (g_idx, grp) in self.groups.iter().enumerate() {
            validate_title(&grp.title)?;
            let units = grp.biological_unit_count();
            validate_subcolumns(units)?;
            for sub_title in &grp.subcolumn_titles {
                validate_title(sub_title)?;
            }
            validate_rows(grp.cells.len())?;
            if grp.cells.len() != row_count {
                return Err(DocError::InvalidCellValue {
                    archetype: TableKind::Nested,
                    row: grp.cells.len(),
                    col: g_idx,
                    reason: "nested group row count does not match table row count",
                });
            }
            let group_cells = row_count
                .checked_mul(units)
                .and_then(|c| total_cells.checked_add(c))
                .ok_or(DocError::TooManyCells { count: usize::MAX, max: crate::error::MAX_SHEET_CELLS })?;
            validate_sheet_cells(group_cells)?;
            total_cells = group_cells;
            for (row_idx, row) in grp.cells.iter().enumerate() {
                if row.len() > MAX_SUBCOLUMNS {
                    return Err(DocError::TooManySubcolumns { count: row.len(), max: MAX_SUBCOLUMNS });
                }
                if row.len() != units {
                    return Err(DocError::InvalidCellValue {
                        archetype: TableKind::Nested,
                        row: row_idx,
                        col: g_idx,
                        reason: "nested group subcolumn count does not match biological unit count",
                    });
                }
            }
        }
        Ok(())
    }
}
