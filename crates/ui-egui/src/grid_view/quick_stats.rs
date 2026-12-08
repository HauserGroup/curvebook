//! Selection quick summary statistics (`n`, `excluded`, `mean`, `SD`, `SEM`, `median`, `sum`).

use curvebook_doc::{DataSheet, ProjectDocument};
use curvebook_tools::{GridCellCoord, SelectionQuickStats};
use serde::{Deserialize, Serialize};

use super::GridViewState;
#[cfg(any(test, feature = "test-support"))]
use super::formatting::format_compact_f64;
use super::navigation::selection_cell_count;

const MAX_QUICK_STATS_CELLS_FOR_CLONE_PASS: usize = 50_000;

/// Selection summary statistics footer (`n`, `excluded`, `mean`, `SD`, `SEM`, `median`, `sum`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct GridQuickStats {
    pub selected_cells: usize,
    pub n: usize,
    pub excluded: usize,
    pub sum: Option<f64>,
    pub mean: Option<f64>,
    pub sd: Option<f64>,
    pub sem: Option<f64>,
    pub median: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl GridQuickStats {
    /// Compute quick summary statistics across `[a, b]` directly from `sheet` without cloning cells.
    #[must_use]
    pub fn from_data_sheet(sheet: &DataSheet, a: GridCellCoord, b: GridCellCoord) -> Self {
        Self::from_selection_quick_stats(SelectionQuickStats::from_data_sheet(sheet, a, b))
    }

    /// Compute descriptive quick stats across an arbitrary (possibly discontiguous) slice of `coords`.
    #[must_use]
    pub fn from_coords(sheet: &DataSheet, coords: &[GridCellCoord]) -> Self {
        Self::from_selection_quick_stats(SelectionQuickStats::from_coords(sheet, coords))
    }

    #[must_use]
    const fn from_selection_quick_stats(stats: SelectionQuickStats) -> Self {
        Self {
            selected_cells: stats.selected_cells,
            n: stats.numeric_count,
            excluded: stats.excluded_count,
            sum: stats.sum,
            mean: stats.mean,
            sd: stats.sd,
            sem: stats.sem,
            median: stats.median,
            min: stats.min,
            max: stats.max,
        }
    }

    /// Format a concise status-bar summary (`n`, `excluded`, `mean`, `SD`, `SEM`, `median`, `sum`).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn format_footer(&self) -> String {
        let mut parts = vec![format!("n={}", self.n), format!("excluded={}", self.excluded)];
        if let Some(mean) = self.mean {
            parts.push(format!("mean={}", format_compact_f64(mean, '.')));
        }
        if let Some(sd) = self.sd {
            parts.push(format!("SD={}", format_compact_f64(sd, '.')));
        }
        if let Some(sem) = self.sem {
            parts.push(format!("SEM={}", format_compact_f64(sem, '.')));
        }
        if let Some(median) = self.median {
            parts.push(format!("median={}", format_compact_f64(median, '.')));
        }
        if let Some(sum) = self.sum {
            parts.push(format!("sum={}", format_compact_f64(sum, '.')));
        }
        parts.join(" | ")
    }
}

impl GridViewState {
    fn refresh_selection_stats_slice(&mut self, sheet: &DataSheet) {
        let coords = self.all_selected_coords(sheet);
        if coords.is_empty() {
            self.quick_stats = None;
            self.extended_stats = None;
            return;
        }
        let total = coords.len();
        if total <= MAX_QUICK_STATS_CELLS_FOR_CLONE_PASS {
            let stats = SelectionQuickStats::from_coords(sheet, &coords);
            self.extended_stats = Some(GridQuickStats::from_selection_quick_stats(stats));
            self.quick_stats = Some(stats);
        } else {
            self.extended_stats = Some(GridQuickStats { selected_cells: total, ..GridQuickStats::default() });
            self.quick_stats = None;
        }
    }

    pub(super) fn refresh_selection_stats_for_sheet(&mut self, sheet: &DataSheet) {
        if !self.selection_belongs_to(&sheet.id) {
            self.quick_stats = None;
            self.extended_stats = None;
            return;
        }
        if !self.selected_coords.is_empty() {
            self.refresh_selection_stats_slice(sheet);
            return;
        }
        let (Some(a), Some(b)) = (self.tool.anchor, self.tool.active) else {
            self.quick_stats = None;
            self.extended_stats = None;
            return;
        };
        let selected_cells = selection_cell_count(sheet, a, b);
        if selected_cells <= MAX_QUICK_STATS_CELLS_FOR_CLONE_PASS {
            let stats = SelectionQuickStats::from_data_sheet(sheet, a, b);
            self.extended_stats = Some(GridQuickStats::from_selection_quick_stats(stats));
            self.quick_stats = Some(stats);
        } else {
            self.extended_stats = Some(GridQuickStats { selected_cells, ..GridQuickStats::default() });
            self.quick_stats = None;
        }
    }

    /// Recompute quick summary statistics (`n`, `excluded`, `mean`, `SD`, `SEM`, `median`, `sum`)
    /// for the active data sheet selection.
    pub fn refresh_selection_stats(&mut self, doc: &ProjectDocument) {
        let Some(active_id) = &doc.active_sheet_id else {
            self.quick_stats = None;
            self.extended_stats = None;
            return;
        };
        let Some(sheet) = doc.data_sheet(active_id) else {
            self.quick_stats = None;
            self.extended_stats = None;
            return;
        };
        self.refresh_selection_stats_for_sheet(sheet);
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, TableArchetype};
    use curvebook_tools::GridCellCoord;

    use super::GridQuickStats;

    #[test]
    fn quick_stats_uses_scaled_moments_without_overflow_on_extreme_finite_values() -> Result<(), Box<dyn std::error::Error>> {
        let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?;
        table.data_sets[0].cells[0][0] = Cell::number(-1e200);
        table.data_sets[0].cells[1][0] = Cell::number(1e200);
        let sheet = DataSheet::new("ds-extreme", "Extreme", TableArchetype::Column(table))?;

        let a = GridCellCoord::new(0, 0, 0);
        let b = GridCellCoord::new(1, 0, 0);
        let rect_stats = GridQuickStats::from_data_sheet(&sheet, a, b);
        let coord_stats = GridQuickStats::from_coords(&sheet, &[a, b]);

        for stats in [rect_stats, coord_stats] {
            let sd = stats.sd.ok_or("expected finite SD")?;
            let sem = stats.sem.ok_or("expected finite SEM")?;
            assert!(sd.is_finite(), "SD must not overflow on [-1e200, 1e200], got {sd}");
            assert!(sem.is_finite(), "SEM must not overflow on [-1e200, 1e200], got {sem}");
            assert!((sd - std::f64::consts::SQRT_2 * 1e200).abs() / (std::f64::consts::SQRT_2 * 1e200) < 1e-12);
            assert!((sem - 1e200).abs() / 1e200 < 1e-12);
        }
        Ok(())
    }
}
