//! Source-table cells behind the group numbers of pairwise comparisons.

use super::ResultSheet;
use crate::graph::{ComparedCell, PairwiseBracketSpec};
use crate::schema::{SchemaNode, integer_schema, object_schema};

/// Group number used by a pairwise comparison and the Grouped-table cell it stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComparisonCell {
    /// Group number as used in [`PairwiseComparisonRecord::group_a`](super::PairwiseComparisonRecord::group_a) and `group_b`.
    pub group: usize,
    /// Cell of the source table.
    pub cell: ComparedCell,
}

impl ComparisonCell {
    pub(crate) fn schema() -> SchemaNode {
        let index = || integer_schema().with_minimum_i64(0);
        let cell = object_schema(vec![("row", index()), ("column", index())], &["row", "column"], false);
        object_schema(vec![("group", index()), ("cell", cell)], &["group", "cell"], false)
    }
}

impl ResultSheet {
    /// Source-table cell that group number `group` stands for, when it is one cell of a Grouped table.
    #[must_use]
    pub fn comparison_cell(&self, group: usize) -> Option<ComparedCell> {
        self.comparison_cells.iter().find(|c| c.group == group).map(|c| c.cell)
    }

    /// Source-table cells of a bracket between two group numbers, when each stands for one cell.
    #[must_use]
    pub fn bracket_cells(&self, group_a: usize, group_b: usize) -> Option<[ComparedCell; 2]> {
        Some([self.comparison_cell(group_a)?, self.comparison_cell(group_b)?])
    }

    /// Group numbers that `bracket` compares in this result, or `None` when the cells it marks are not
    /// compared here.
    ///
    /// One cell can have several numbers (one per comparison family), so the pair is looked up as a pair.
    #[must_use]
    pub fn bracket_groups(&self, bracket: &PairwiseBracketSpec) -> Option<(usize, usize)> {
        let Some([a, b]) = bracket.cells.filter(|_| !self.comparison_cells.is_empty()) else {
            return Some((bracket.group_a, bracket.group_b));
        };
        let groups_of = |cell: ComparedCell| self.comparison_cells.iter().filter(|c| c.cell == cell).map(|c| c.group).collect::<Vec<_>>();
        let (in_a, in_b) = (groups_of(a), groups_of(b));
        self.pairwise_comparisons.iter().find_map(|record| {
            if in_a.contains(&record.group_a) && in_b.contains(&record.group_b) {
                Some((record.group_a, record.group_b))
            } else if in_a.contains(&record.group_b) && in_b.contains(&record.group_a) {
                Some((record.group_b, record.group_a))
            } else {
                None
            }
        })
    }
}
