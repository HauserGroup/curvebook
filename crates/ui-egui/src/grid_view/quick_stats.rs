//! Selection quick summary statistics (`n`, `excluded`, `mean`, `SD`, `SEM`, `median`, `sum`).

use curvebook_doc::{CellCoord, CellValue, DataSheet, ProjectDocument};
use curvebook_tools::{GridCellCoord, SelectionQuickStats};
use serde::{Deserialize, Serialize};

use super::GridViewState;
#[cfg(any(test, feature = "test-support"))]
use super::formatting::format_compact_f64;
use super::navigation::{flat_index_for_coord, resolve_flat_coord, selection_cell_count, total_flat_data_subcolumns};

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
        let row_count = sheet.archetype.row_count();
        let col_count = sheet.archetype.column_count();
        if row_count == 0 || col_count == 0 {
            return Self::default();
        }
        let r0 = a.row.min(b.row);
        let r1 = a.row.max(b.row);
        if r0 >= row_count {
            return Self::default();
        }
        let r1 = r1.min(row_count - 1);

        let f0 = flat_index_for_coord(&sheet.archetype, a.col, a.subcol);
        let f1 = flat_index_for_coord(&sheet.archetype, b.col, b.subcol);
        let start_flat = f0.min(f1);
        let end_flat = f0.max(f1);
        let total_flat = total_flat_data_subcolumns(&sheet.archetype);
        if total_flat == 0 || start_flat >= total_flat {
            return Self::default();
        }
        let end_flat = end_flat.min(total_flat - 1);

        let mut coords = Vec::with_capacity(end_flat - start_flat + 1);
        for flat in start_flat..=end_flat {
            if let Some((c, s)) = resolve_flat_coord(&sheet.archetype, flat) {
                coords.push((c, s));
            }
        }

        let mut selected_cells = 0usize;
        let mut excluded = 0usize;
        let estimated_cells = (r1 - r0 + 1).saturating_mul(coords.len()).min(MAX_QUICK_STATS_CELLS_FOR_CLONE_PASS);
        let mut values = Vec::with_capacity(estimated_cells);
        for r in r0..=r1 {
            for &(c, s) in &coords {
                selected_cells += 1;
                if let Some(cell) = sheet.cell(CellCoord::new(r, c, s)) {
                    if cell.excluded {
                        excluded += 1;
                        continue;
                    }
                    if let CellValue::Number(v) = cell.value
                        && v.is_finite()
                    {
                        values.push(v);
                    }
                }
            }
        }

        Self::from_values(selected_cells, excluded, &mut values)
    }

    /// Compute descriptive quick stats across an arbitrary (possibly discontiguous) slice of `coords`.
    #[must_use]
    pub fn from_coords(sheet: &DataSheet, coords: &[GridCellCoord]) -> Self {
        let mut selected_cells = 0usize;
        let mut excluded = 0usize;
        let mut values = Vec::with_capacity(coords.len().min(MAX_QUICK_STATS_CELLS_FOR_CLONE_PASS));
        for &coord in coords {
            selected_cells += 1;
            if let Some(cell) = sheet.cell(CellCoord::from(coord)) {
                if cell.excluded {
                    excluded += 1;
                    continue;
                }
                if let CellValue::Number(v) = cell.value
                    && v.is_finite()
                {
                    values.push(v);
                }
            }
        }
        Self::from_values(selected_cells, excluded, &mut values)
    }

    #[must_use]
    fn from_values(selected_cells: usize, excluded: usize, values: &mut [f64]) -> Self {
        if values.is_empty() {
            return Self { selected_cells, n: 0, excluded, ..Self::default() };
        }
        let n = values.len();
        let mut sum = 0.0;
        let mut comp = 0.0;
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for &v in values.iter() {
            let t = sum + v;
            comp += if sum.abs() >= v.abs() { (sum - t) + v } else { (v - t) + sum };
            sum = t;
            min = min.min(v);
            max = max.max(v);
        }
        sum += comp;
        let mean = sum / (n as f64);

        let (sd, sem) = if n > 1 {
            let mut sq_sum = 0.0;
            for &v in values.iter() {
                let d = v - mean;
                sq_sum += d * d;
            }
            let sample_sd = (sq_sum / ((n - 1) as f64)).sqrt();
            (Some(sample_sd), Some(sample_sd / (n as f64).sqrt()))
        } else {
            (None, None)
        };

        let median = compute_median_in_place(values);

        Self { selected_cells, n, excluded, sum: Some(sum), mean: Some(mean), sd, sem, median, min: Some(min), max: Some(max) }
    }

    #[must_use]
    const fn to_selection_quick_stats(self) -> SelectionQuickStats {
        SelectionQuickStats {
            selected_cells: self.selected_cells,
            numeric_count: self.n,
            excluded_count: self.excluded,
            sum: self.sum,
            mean: self.mean,
            sd: self.sd,
            sem: self.sem,
            median: self.median,
            min: self.min,
            max: self.max,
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

fn compute_median_in_place(values: &mut [f64]) -> Option<f64> {
    let n = values.len();
    if n == 0 {
        return None;
    }
    let half = n / 2;
    let (left, mid_ref, _) = values.select_nth_unstable_by(half, f64::total_cmp);
    let hi = *mid_ref;
    if n % 2 == 1 {
        return Some(hi);
    }
    let lo = left.iter().copied().max_by(f64::total_cmp)?;
    let diff = hi - lo;
    let mid = if diff.is_finite() { lo + 0.5 * diff } else { 0.5 * lo + 0.5 * hi };
    mid.is_finite().then_some(mid)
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
            let ext = GridQuickStats::from_coords(sheet, &coords);
            self.extended_stats = Some(ext);
            self.quick_stats = Some(ext.to_selection_quick_stats());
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
            let ext = GridQuickStats::from_data_sheet(sheet, a, b);
            self.extended_stats = Some(ext);
            self.quick_stats = Some(ext.to_selection_quick_stats());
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
