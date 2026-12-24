//! Selection quick summary statistics (`n`, `excluded`, `mean`, `SD`, `SEM`, `median`, `sum`).

use curvebook_doc::{DataSheet, ProjectDocument};
use curvebook_tools::SelectionQuickStats;

use super::GridViewState;
use super::navigation::selection_cell_count;

const MAX_QUICK_STATS_CELLS_FOR_CLONE_PASS: usize = 50_000;

impl GridViewState {
    fn refresh_selection_stats_slice(&mut self, sheet: &DataSheet) {
        let coords = self.all_selected_coords(sheet);
        if coords.is_empty() {
            self.quick_stats = None;
            return;
        }
        let total = coords.len();
        if total <= MAX_QUICK_STATS_CELLS_FOR_CLONE_PASS {
            self.quick_stats = Some(SelectionQuickStats::from_coords(sheet, &coords));
        } else {
            self.quick_stats = None;
        }
    }

    pub(super) fn refresh_selection_stats_for_sheet(&mut self, sheet: &DataSheet) {
        if !self.selection_belongs_to(&sheet.id) {
            self.quick_stats = None;
            return;
        }
        if !self.selected_ranges.is_empty() {
            let total: usize = self.selected_ranges.iter().fold(0usize, |acc, r| {
                let rows = r.end.row.saturating_sub(r.start.row).saturating_add(1);
                let cols = r.end.col.saturating_sub(r.start.col).saturating_add(1);
                let subs = r.end.subcol.saturating_sub(r.start.subcol).saturating_add(1);
                acc.saturating_add(rows.saturating_mul(cols).saturating_mul(subs))
            });
            if total <= MAX_QUICK_STATS_CELLS_FOR_CLONE_PASS {
                self.refresh_selection_stats_slice(sheet);
            } else {
                self.quick_stats = None;
            }
            return;
        }
        if !self.selected_coords.is_empty() {
            self.refresh_selection_stats_slice(sheet);
            return;
        }
        let (Some(a), Some(b)) = (self.tool.anchor, self.tool.active) else {
            self.quick_stats = None;
            return;
        };
        let selected_cells = selection_cell_count(sheet, a, b);
        if selected_cells <= MAX_QUICK_STATS_CELLS_FOR_CLONE_PASS {
            self.quick_stats = Some(SelectionQuickStats::from_data_sheet(sheet, a, b));
        } else {
            self.quick_stats = None;
        }
    }

    /// Recompute quick summary statistics (`n`, `excluded`, `mean`, `SD`, `SEM`, `median`, `sum`)
    /// for the active data sheet selection.
    pub fn refresh_selection_stats(&mut self, doc: &ProjectDocument) {
        let Some(active_id) = &doc.active_sheet_id else {
            self.quick_stats = None;
            return;
        };
        let Some(sheet) = doc.data_sheet(active_id) else {
            self.quick_stats = None;
            return;
        };
        self.refresh_selection_stats_for_sheet(sheet);
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, TableArchetype};
    use curvebook_tools::{GridCellCoord, SelectionQuickStats};

    #[test]
    fn quick_stats_uses_scaled_moments_without_overflow_on_extreme_finite_values() -> Result<(), Box<dyn std::error::Error>> {
        let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?;
        table.data_sets[0].cells[0][0] = Cell::number(-1e200);
        table.data_sets[0].cells[1][0] = Cell::number(1e200);
        let sheet = DataSheet::new("ds-extreme", "Extreme", TableArchetype::Column(table))?;

        let a = GridCellCoord::new(0, 0, 0);
        let b = GridCellCoord::new(1, 0, 0);
        let rect_stats = SelectionQuickStats::from_data_sheet(&sheet, a, b);
        let coord_stats = SelectionQuickStats::from_coords(&sheet, &[a, b]);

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
