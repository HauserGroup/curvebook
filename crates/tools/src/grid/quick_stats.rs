use curvebook_doc::{Cell, CellCoord, CellValue, DataSheet};
use curvebook_math::sum::SummaryMoments;
use serde::{Deserialize, Serialize};

use super::{GridCellCoord, GridToolState, normalized_flat_rect};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SelectionQuickStats {
    pub selected_cells: usize,
    pub numeric_count: usize,
    pub excluded_count: usize,
    pub sum: Option<f64>,
    pub mean: Option<f64>,
    pub sd: Option<f64>,
    #[serde(default)]
    pub sem: Option<f64>,
    #[serde(default)]
    pub median: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl SelectionQuickStats {
    /// Compute non-destructive summary statistics across inclusive rectangular range `[a, b]` on `sheet`,
    /// skipping excluded, empty, non-numeric, and non-finite cells without sorting `NaN`s.
    #[must_use]
    pub fn from_data_sheet(sheet: &DataSheet, a: GridCellCoord, b: GridCellCoord) -> Self {
        let Some((start_row, end_row, start_flat, end_flat)) = normalized_flat_rect(sheet, a, b) else {
            return Self::default();
        };
        let flat_cols: Vec<(usize, usize)> = (start_flat..=end_flat).filter_map(|fc| GridToolState::flat_col_to_coord(sheet, fc)).collect();
        let estimated_cells = (end_row - start_row + 1).saturating_mul(flat_cols.len()).min(65_536);
        let iter = (start_row..=end_row).flat_map(|row| flat_cols.iter().map(move |&(col, subcol)| sheet.cell(CellCoord::new(row, col, subcol))));
        Self::from_cell_iter(iter, estimated_cells)
    }

    /// Compute non-destructive summary statistics across an arbitrary (possibly discontiguous)
    /// slice of `coords` on `sheet` in a single pass, skipping excluded, empty, non-numeric, and
    /// non-finite cells.
    #[must_use]
    pub fn from_coords(sheet: &DataSheet, coords: &[GridCellCoord]) -> Self {
        let iter = coords.iter().map(|&coord| sheet.cell(CellCoord::from(coord)));
        Self::from_cell_iter(iter, coords.len().min(65_536))
    }

    fn from_cell_iter<'a>(cells: impl Iterator<Item = Option<&'a Cell>>, estimated_cap: usize) -> Self {
        let mut selected_cells = 0usize;
        let mut excluded_count = 0usize;
        let mut values = Vec::with_capacity(estimated_cap);
        let mut min: Option<f64> = None;
        let mut max: Option<f64> = None;

        for cell_opt in cells {
            selected_cells += 1;
            let Some(cell) = cell_opt else {
                continue;
            };
            if cell.excluded {
                excluded_count += 1;
                continue;
            }
            if let CellValue::Number(v) = cell.value
                && v.is_finite()
            {
                min = Some(match min {
                    Some(cur) if cur.total_cmp(&v).is_le() => cur,
                    _ => v,
                });
                max = Some(match max {
                    Some(cur) if cur.total_cmp(&v).is_ge() => cur,
                    _ => v,
                });
                values.push(v);
            }
        }

        Self::from_finite_values(selected_cells, excluded_count, &mut values, min, max)
    }

    fn from_finite_values(selected_cells: usize, excluded_count: usize, values: &mut [f64], min: Option<f64>, max: Option<f64>) -> Self {
        if values.is_empty() {
            return Self {
                selected_cells,
                numeric_count: 0,
                excluded_count,
                sum: None,
                mean: None,
                sd: None,
                sem: None,
                median: None,
                min: None,
                max: None,
            };
        }

        let numeric_count = values.len();
        let (sum, mean, sd, sem) = match SummaryMoments::from_slice(values) {
            Ok(moments) => {
                let sd = moments.sample_sd().ok().filter(|v| v.is_finite());
                let sem = moments.sem().ok().filter(|v| v.is_finite());
                (Some(moments.sum), Some(moments.mean), sd, sem)
            }
            Err(_) => (None, None, None, None),
        };

        let median = compute_median_in_place(values);

        Self { selected_cells, numeric_count, excluded_count, sum, mean, sd, sem, median, min, max }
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
