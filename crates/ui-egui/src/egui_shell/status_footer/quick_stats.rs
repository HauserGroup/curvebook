//! Cached selection Quick-Stats computation and compact telemetry formatting (`§7.2`, `R31.4`).

use std::cmp::Ordering;

use curvebook_doc::{Cell, CellCoord, CellValue, DataSheet, SheetCellRange, SheetId, TableArchetype};
use curvebook_tools::GridCellCoord;

use crate::UiApp;
use crate::grid_view::{resolve_flat_coord, total_flat_data_subcolumns};
use crate::i18n::tr_or_fallback;

/// Hard selection cell cap (`50,000`) preventing pathological UI stalls on 1M-row sheets (`§7.2`).
pub const QUICK_STATS_CELL_CAP: usize = 50_000;

/// Cached summary statistics over the active sheet selection (`N`, `Mean`, `SD`, `SEM`, `Median`, `Range`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuickStatsSummary {
    pub n: usize,
    pub excluded_count: usize,
    pub selected_cells: usize,
    pub mean: Option<f64>,
    pub sd: Option<f64>,
    pub sem: Option<f64>,
    pub median: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub range: Option<f64>,
    pub sum: Option<f64>,
    pub truncated_at_cap: bool,
}

impl QuickStatsSummary {
    /// Format compact full-telemetry status line (`N`, `Mean`, `SD`, `SEM`, `Median`, `Range`).
    #[must_use]
    pub fn format_telemetry(&self, locale: &str) -> String {
        self.format_telemetry_with_preset(locale, &crate::i18n::LocalePreset::for_locale(locale))
    }

    /// Format full Quick-Stats telemetry using `preset` for decimal-separator localization.
    #[must_use]
    pub fn format_telemetry_with_preset(&self, locale: &str, preset: &crate::i18n::LocalePreset) -> String {
        if self.n == 0 {
            return if self.excluded_count > 0 {
                format!("N = 0 (Excl {})", self.excluded_count)
            } else if self.selected_cells > 0 {
                String::from("N = 0")
            } else {
                String::from(tr_or_fallback(locale, "w6.view.status.ready", "Ready"))
            };
        }
        let mut parts = Vec::with_capacity(7);
        parts.push(format!("N={}", self.n));
        if self.n > 1 {
            if let Some(mean) = self.mean {
                parts.push(format!("Mean={}", format_compact_stat(mean, preset)));
            }
            if let Some(sd) = self.sd {
                parts.push(format!("SD={}", format_compact_stat(sd, preset)));
            }
            if let Some(sem) = self.sem {
                parts.push(format!("SEM={}", format_compact_stat(sem, preset)));
            }
            if let Some(med) = self.median {
                parts.push(format!("Median={}", format_compact_stat(med, preset)));
            }
            if let Some(range) = self.range {
                parts.push(format!("Range={}", format_compact_stat(range, preset)));
            }
        }
        if self.excluded_count > 0 {
            parts.push(format!("Excl={}", self.excluded_count));
        }
        if self.truncated_at_cap {
            parts.push(String::from("[50k cap]"));
        }
        parts.join("  ")
    }

    /// Format medium Quick-Stats telemetry (`N=… · Mean=… · SD=…`) for intermediate widths (`R31.4`).
    #[must_use]
    pub fn format_medium_telemetry(&self, locale: &str) -> String {
        self.format_medium_telemetry_with_preset(locale, &crate::i18n::LocalePreset::for_locale(locale))
    }

    /// Format medium Quick-Stats telemetry using `preset` for decimal-separator localization.
    #[must_use]
    pub fn format_medium_telemetry_with_preset(&self, locale: &str, preset: &crate::i18n::LocalePreset) -> String {
        if self.n == 0 {
            return self.format_telemetry_with_preset(locale, preset);
        }
        let mut parts = Vec::with_capacity(3);
        parts.push(format!("N={}", self.n));
        if self.n > 1 {
            if let Some(mean) = self.mean {
                parts.push(format!("Mean={}", format_compact_stat(mean, preset)));
            }
            if let Some(sd) = self.sd {
                parts.push(format!("SD={}", format_compact_stat(sd, preset)));
            }
        }
        parts.join(" · ")
    }

    /// Format minimal Quick-Stats telemetry (`N=…`) for narrow widths (`R31.4`).
    #[must_use]
    pub fn format_minimal_telemetry(&self, locale: &str) -> String {
        if self.n == 0 {
            return self.format_telemetry(locale);
        }
        format!("N={}", self.n)
    }
}

#[derive(Debug, Clone, Default)]
struct ScratchFloats(Vec<f64>);

impl PartialEq for ScratchFloats {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// Memoization cache avoiding per-frame scans over active grid selections (`O(1)` steady frame).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuickStatsCache {
    sheet_id: Option<SheetId>,
    mutation_seq: u64,
    selection_bounds_key: Option<(usize, usize, usize, usize, usize, usize)>,
    discontig_len: usize,
    discontig_hash: u64,
    selected_ranges: Vec<SheetCellRange>,
    pub summary: QuickStatsSummary,
    /// Number of cold recomputations performed since initialization.
    pub recompute_count: u64,
    scratch_values: ScratchFloats,
}

#[inline]
fn hash_discontiguous_coords(coords: &[GridCellCoord]) -> u64 {
    let len = coords.len();
    if len == 0 {
        return 0;
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |acc: &mut u64, c: GridCellCoord| {
        for v in [c.row as u64, c.col as u64, c.subcol as u64] {
            *acc ^= v;
            *acc = acc.wrapping_mul(0x1000_0000_01b3);
        }
    };
    if len <= 16 {
        for &c in coords {
            mix(&mut h, c);
        }
    } else {
        let step = (len / 16).max(1);
        let mut idx = 0usize;
        while idx < len {
            mix(&mut h, coords[idx]);
            idx = idx.saturating_add(step);
        }
        if let Some(&last) = coords.last() {
            mix(&mut h, last);
        }
    }
    h
}

#[inline]
fn flat_index_for_coord_fast(arch: &TableArchetype, col: usize, subcol: usize) -> usize {
    match arch {
        TableArchetype::Xy(t) => {
            let subs = t.y_subcolumn_mode.subcolumn_count().max(1);
            col.saturating_mul(subs).saturating_add(subcol.min(subs - 1))
        }
        TableArchetype::Column(t) => {
            let subs = t.subcolumn_mode.subcolumn_count().max(1);
            col.saturating_mul(subs).saturating_add(subcol.min(subs - 1))
        }
        TableArchetype::Grouped(t) => {
            let subs = t.subcolumn_mode.subcolumn_count().max(1);
            col.saturating_mul(subs).saturating_add(subcol.min(subs - 1))
        }
        TableArchetype::Contingency(_) | TableArchetype::Survival(_) | TableArchetype::PartsOfWhole(_) | TableArchetype::MultipleVariables(_) => col,
        TableArchetype::Nested(t) => {
            let mut offset = 0usize;
            for (idx, grp) in t.groups.iter().enumerate() {
                let units = grp.biological_unit_count().max(1);
                if idx == col {
                    return offset.saturating_add(subcol.min(units - 1));
                }
                offset = offset.saturating_add(units);
            }
            offset
        }
    }
}

#[inline]
fn finite_f64_cmp(a: &f64, b: &f64) -> Ordering {
    if a < b {
        Ordering::Less
    } else if a > b {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

struct StatsAccum<'a> {
    values: &'a mut Vec<f64>,
    sum: f64,
    anchor: f64,
    has_anchor: bool,
    sum_d: f64,
    sum_dd: f64,
    min: f64,
    max: f64,
    excluded_count: usize,
}

impl<'a> StatsAccum<'a> {
    #[inline]
    fn new(values: &'a mut Vec<f64>, cap: usize) -> Self {
        values.clear();
        if values.capacity() < cap {
            values.reserve(cap - values.capacity());
        }
        Self {
            values,
            sum: 0.0,
            anchor: 0.0,
            has_anchor: false,
            sum_d: 0.0,
            sum_dd: 0.0,
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            excluded_count: 0,
        }
    }

    #[inline(always)]
    fn push_cell(&mut self, cell: &Cell) {
        if cell.excluded {
            self.excluded_count = self.excluded_count.saturating_add(1);
            return;
        }
        if let CellValue::Number(v) = cell.value
            && v.is_finite()
        {
            self.values.push(v);
            self.sum += v;
            if !self.has_anchor {
                self.anchor = v;
                self.has_anchor = true;
            }
            let d = v - self.anchor;
            self.sum_d += d;
            self.sum_dd += d * d;
            if v < self.min {
                self.min = v;
            }
            if v > self.max {
                self.max = v;
            }
        }
    }

    fn finalize(self, total_selected: usize, truncated_at_cap: bool) -> QuickStatsSummary {
        let n = self.values.len();
        if n == 0 {
            return QuickStatsSummary {
                n: 0,
                excluded_count: self.excluded_count,
                selected_cells: total_selected,
                mean: None,
                sd: None,
                sem: None,
                median: None,
                min: None,
                max: None,
                range: None,
                sum: None,
                truncated_at_cap,
            };
        }

        let nf = n as f64;
        let raw_mean = self.anchor + (self.sum_d / nf);
        let mean = if raw_mean.is_finite() {
            raw_mean
        } else {
            let mut w_mean = 0.0_f64;
            for (idx, &x) in self.values.iter().enumerate() {
                let k = (idx + 1) as f64;
                let delta = x - w_mean;
                if delta.is_finite() {
                    w_mean += delta / k;
                } else {
                    w_mean = w_mean * ((k - 1.0) / k) + (x / k);
                }
            }
            w_mean
        };
        let (sd, sem) = if n >= 2 {
            let raw_span = self.max - self.min;
            let span = if raw_span.is_finite() { raw_span.max(1e-9) } else { f64::INFINITY };
            let max_abs = self.min.abs().max(self.max.abs());
            let fast_ok = self.sum_d.is_finite()
                && self.sum_dd.is_finite()
                && (self.sum_d * self.sum_d).is_finite()
                && raw_span.is_finite()
                && max_abs <= 1e5 * span;
            let s = if fast_ok {
                let m2 = (self.sum_dd - (self.sum_d * self.sum_d) / nf).max(0.0);
                (m2 / ((n - 1) as f64)).max(0.0).sqrt()
            } else {
                let half_scale = self
                    .values
                    .iter()
                    .map(|&x| {
                        let d = x - mean;
                        if d.is_finite() { d.abs() * 0.5 } else { (0.5 * x - 0.5 * mean).abs() }
                    })
                    .fold(0.0_f64, f64::max);
                if half_scale == 0.0 || !half_scale.is_finite() {
                    0.0
                } else {
                    let inv = 1.0 / half_scale;
                    let mut scaled_m2 = 0.0_f64;
                    for &x in self.values.iter() {
                        let d = x - mean;
                        let half_d = if d.is_finite() { d * 0.5 } else { 0.5 * x - 0.5 * mean };
                        let q = half_d * inv;
                        scaled_m2 += q * q;
                    }
                    let rms = (scaled_m2 / ((n - 1) as f64)).max(0.0).sqrt();
                    let scaled_sd = rms * half_scale;
                    if (scaled_sd * 2.0).is_finite() { scaled_sd * 2.0 } else { f64::INFINITY }
                }
            };
            let sem_val = if s.is_finite() { s / nf.sqrt() } else { f64::INFINITY };
            (Some(s), Some(sem_val))
        } else {
            (None, None)
        };

        let median = if n == 1 {
            Some(self.values[0])
        } else if n % 2 == 1 {
            let mid = n / 2;
            let (_, &mut med, _) = self.values.select_nth_unstable_by(mid, finite_f64_cmp);
            Some(med)
        } else {
            let mid = n / 2;
            let (left, &mut upper, _) = self.values.select_nth_unstable_by(mid, finite_f64_cmp);
            let mut lower = f64::NEG_INFINITY;
            for &v in left.iter() {
                if v > lower {
                    lower = v;
                }
            }
            let diff = upper - lower;
            Some(if diff.is_finite() { lower + 0.5 * diff } else { 0.5 * lower + 0.5 * upper })
        };

        let min = Some(self.min);
        let max = Some(self.max);
        let range = Some((self.max - self.min).max(0.0));
        QuickStatsSummary {
            n,
            excluded_count: self.excluded_count,
            selected_cells: total_selected,
            mean: Some(mean),
            sd,
            sem,
            median,
            min,
            max,
            range,
            sum: Some(self.sum),
            truncated_at_cap,
        }
    }
}

#[inline]
fn scan_dataset_col_range(rows: &[Vec<Cell>], r0: usize, r_end_incl: usize, subcol: usize, acc: &mut StatsAccum<'_>) {
    if rows.is_empty() {
        return;
    }
    let hi = r_end_incl.min(rows.len() - 1);
    let Some(slice) = rows.get(r0..=hi) else {
        return;
    };
    for row_cells in slice {
        if let Some(cell) = row_cells.get(subcol) {
            acc.push_cell(cell);
        }
    }
}

fn scan_rect_selection(
    ds: &DataSheet,
    r0: usize,
    r1: usize,
    col_subcols: &[(usize, usize)],
    scratch_values: &mut Vec<f64>,
) -> (QuickStatsSummary, usize) {
    let total_rows = r1.saturating_sub(r0).saturating_add(1);
    let total_selected = total_rows.saturating_mul(col_subcols.len());
    let truncated_at_cap = total_selected > QUICK_STATS_CELL_CAP;
    let cap_budget = total_selected.min(QUICK_STATS_CELL_CAP);
    let mut acc = StatsAccum::new(scratch_values, cap_budget);
    let mut remaining = cap_budget;
    scan_rect_into(ds, r0, r1, col_subcols, &mut remaining, &mut acc);
    (acc.finalize(total_selected, truncated_at_cap), total_selected)
}

/// Add rows `r0..=r1` of every `(col, subcol)` to `acc`, stopping once `remaining` cells were visited.
fn scan_rect_into(ds: &DataSheet, r0: usize, r1: usize, col_subcols: &[(usize, usize)], remaining: &mut usize, acc: &mut StatsAccum<'_>) {
    let total_rows = r1.saturating_sub(r0).saturating_add(1);
    for &(col, subcol) in col_subcols {
        if *remaining == 0 {
            break;
        }
        let rows_for_col = (*remaining).min(total_rows);
        let r_end = r0.saturating_add(rows_for_col - 1).min(r1);
        match &ds.archetype {
            TableArchetype::Xy(t) => {
                if let Some(c) = t.data_sets.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, acc);
                }
            }
            TableArchetype::Column(t) => {
                if let Some(c) = t.data_sets.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, acc);
                }
            }
            TableArchetype::Grouped(t) => {
                if let Some(c) = t.data_sets.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, acc);
                }
            }
            TableArchetype::Contingency(t) => {
                if let Some(c) = t.data_sets.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, acc);
                }
            }
            TableArchetype::Survival(t) => {
                if let Some(c) = t.cohorts.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, acc);
                }
            }
            TableArchetype::PartsOfWhole(t) => {
                if let Some(c) = t.data_sets.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, acc);
                }
            }
            TableArchetype::MultipleVariables(t) => {
                if subcol == 0
                    && let Some(var) = t.variables.get(col)
                    && !var.cells.is_empty()
                {
                    let hi = r_end.min(var.cells.len() - 1);
                    if let Some(slice) = var.cells.get(r0..=hi) {
                        for cell in slice {
                            acc.push_cell(cell);
                        }
                    }
                }
            }
            TableArchetype::Nested(t) => {
                if let Some(grp) = t.groups.get(col) {
                    scan_dataset_col_range(&grp.cells, r0, r_end, subcol, acc);
                }
            }
        }
        *remaining = remaining.saturating_sub(rows_for_col);
    }
}

/// Statistics over separate selection blocks, sharing one [`QUICK_STATS_CELL_CAP`] budget.
fn scan_selected_ranges(ds: &DataSheet, ranges: &[SheetCellRange], scratch_values: &mut Vec<f64>) -> QuickStatsSummary {
    let (Some(last_row), Some(last_col)) = (ds.archetype.row_count().checked_sub(1), ds.archetype.column_count().checked_sub(1)) else {
        return QuickStatsSummary::default();
    };
    let mut total_selected = 0usize;
    let mut blocks = Vec::with_capacity(ranges.len());
    for range in ranges.iter().filter(|r| r.start.row <= last_row) {
        let r1 = range.end.row.min(last_row);
        let col_subcols: Vec<(usize, usize)> = (range.start.col..=range.end.col.min(last_col))
            .flat_map(|col| {
                let subs = crate::grid_view::data_set_subcolumn_count(&ds.archetype, col);
                (range.start.subcol..=range.end.subcol).take_while(move |&subcol| subcol < subs).map(move |subcol| (col, subcol))
            })
            .collect();
        let rows = r1.saturating_sub(range.start.row).saturating_add(1);
        total_selected = total_selected.saturating_add(rows.saturating_mul(col_subcols.len()));
        blocks.push((range.start.row, r1, col_subcols));
    }
    let mut remaining = total_selected.min(QUICK_STATS_CELL_CAP);
    let mut acc = StatsAccum::new(scratch_values, remaining);
    for (r0, r1, col_subcols) in &blocks {
        scan_rect_into(ds, *r0, *r1, col_subcols, &mut remaining, &mut acc);
    }
    acc.finalize(total_selected, total_selected > QUICK_STATS_CELL_CAP)
}

/// Recompute [`QuickStatsSummary`] only when `(sheet_id, mutation_seq, selection_key)` changed,
/// preserving `O(1)` steady-frame cost on unchanged frames and `< 0.5 ms` on 50k selected cells.
pub fn compute_cached_quick_stats<'a>(app: &UiApp, cache: &'a mut QuickStatsCache) -> &'a QuickStatsSummary {
    compute_cached_quick_stats_for_sheet(app, app.document().active_sheet_id.as_ref(), cache)
}

/// Recompute [`QuickStatsSummary`] for an explicit target sheet (`R29.3`).
pub fn compute_cached_quick_stats_for_sheet<'a>(
    app: &UiApp,
    target_sheet_id: Option<&SheetId>,
    cache: &'a mut QuickStatsCache,
) -> &'a QuickStatsSummary {
    let doc = app.document();
    let sheet_id = target_sheet_id.cloned();
    let mutation_seq = app.mutation_seq();
    let bounds_key =
        sheet_id.as_ref().and_then(|sid| app.grid.selection_bounds_for_sheet(sid)).map(|(a, b)| (a.row, a.col, a.subcol, b.row, b.col, b.subcol));
    let selected_coords = sheet_id.as_ref().map_or(&[][..], |sid| app.grid.selected_coords_for_sheet(sid));
    let discontig_len = selected_coords.len();
    let discontig_hash = hash_discontiguous_coords(selected_coords);
    let selected_ranges = sheet_id.as_ref().map_or(&[][..], |sid| app.grid.selected_ranges_for_sheet(sid));

    if cache.sheet_id == sheet_id
        && cache.mutation_seq == mutation_seq
        && cache.selection_bounds_key == bounds_key
        && cache.discontig_len == discontig_len
        && cache.discontig_hash == discontig_hash
        && cache.selected_ranges == selected_ranges
    {
        return &cache.summary;
    }

    cache.sheet_id = sheet_id.clone();
    cache.mutation_seq = mutation_seq;
    cache.selection_bounds_key = bounds_key;
    cache.discontig_len = discontig_len;
    cache.discontig_hash = discontig_hash;
    cache.selected_ranges = selected_ranges.to_vec();
    cache.recompute_count = cache.recompute_count.saturating_add(1);

    let Some(ds) = sheet_id.as_ref().and_then(|id| doc.data_sheet(id).or_else(|| doc.result_sheet(id).and_then(|rs| rs.analyzable_data.as_ref())))
    else {
        cache.summary = QuickStatsSummary::default();
        return &cache.summary;
    };

    if !selected_ranges.is_empty() {
        cache.summary = scan_selected_ranges(ds, selected_ranges, &mut cache.scratch_values.0);
        return &cache.summary;
    }

    if discontig_len > 1 {
        let total_selected = discontig_len;
        let truncated_at_cap = total_selected > QUICK_STATS_CELL_CAP;
        let cap = total_selected.min(QUICK_STATS_CELL_CAP);
        let mut acc = StatsAccum::new(&mut cache.scratch_values.0, cap);
        for &coord in selected_coords.iter().take(cap) {
            if let Some(cell) = ds.cell(CellCoord::from(coord)) {
                acc.push_cell(cell);
            }
        }
        cache.summary = acc.finalize(total_selected, truncated_at_cap);
        return &cache.summary;
    }

    let rect_bounds = bounds_key.or_else(|| selected_coords.first().map(|c| (c.row, c.col, c.subcol, c.row, c.col, c.subcol)));
    let Some((ar, ac, asub, br, bc, bsub)) = rect_bounds else {
        cache.summary = QuickStatsSummary::default();
        return &cache.summary;
    };

    let row_count = ds.archetype.row_count();
    let total_flat = total_flat_data_subcolumns(&ds.archetype);
    if row_count == 0 || total_flat == 0 {
        cache.summary = QuickStatsSummary::default();
        return &cache.summary;
    }

    let r0 = ar.min(br);
    if r0 >= row_count {
        cache.summary = QuickStatsSummary::default();
        return &cache.summary;
    }
    let r1 = ar.max(br).min(row_count - 1);
    let fa = flat_index_for_coord_fast(&ds.archetype, ac, asub);
    let fb = flat_index_for_coord_fast(&ds.archetype, bc, bsub);
    let lo = fa.min(fb);
    if lo >= total_flat {
        cache.summary = QuickStatsSummary::default();
        return &cache.summary;
    }
    let hi = fa.max(fb).min(total_flat - 1);
    let col_subcols: Vec<(usize, usize)> = (lo..=hi).filter_map(|flat| resolve_flat_coord(&ds.archetype, flat)).collect();
    if col_subcols.is_empty() {
        cache.summary = QuickStatsSummary::default();
        return &cache.summary;
    }

    let (summary, _) = scan_rect_selection(ds, r0, r1, &col_subcols, &mut cache.scratch_values.0);
    cache.summary = summary;
    &cache.summary
}

#[must_use]
pub(super) fn format_compact_stat(val: f64, preset: &crate::i18n::LocalePreset) -> String {
    if !val.is_finite() {
        return String::from("—");
    }
    if val == 0.0 {
        return String::from("0");
    }
    let abs = val.abs();
    let raw = if (1.0..1e6).contains(&abs) && (val - val.round()).abs() < 1e-9 {
        format!("{:.0}", val.round())
    } else if (1e3..1e6).contains(&abs) {
        // Keep every integer digit plus one fractional digit so non-integer statistics in
        // `[1000, 1e6)` never lose their ones place (e.g. `10001.5`, `12345.6`).
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let int_digits = abs.floor().log10().floor().max(0.0) as usize + 1;
        curvebook_math::format_sig_figs_trimmed(val, (int_digits + 1).min(7))
    } else {
        // Four trimmed significant digits: plain decimals in `[1e-4, 1000)` and trimmed scientific
        // notation (`5e-5`, `1e6`, `1.235e6`) outside `[1e-4, 1e6)` (`CB-1892`).
        curvebook_math::format_sig_figs_trimmed(val, 4)
    };
    crate::grid_view::localize_decimal_str(raw, preset)
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, MultipleVariablesTable, TableArchetype};

    use super::{StatsAccum, scan_dataset_col_range, scan_rect_selection};

    #[test]
    fn quick_stats_empty_column_vec_at_r0_zero_does_not_panic() {
        let mut scratch = Vec::new();
        let mut acc = StatsAccum::new(&mut scratch, 16);
        scan_dataset_col_range(&[], 0, 5, 0, &mut acc);
        let summary = acc.finalize(6, false);
        assert_eq!(summary.n, 0);
        assert_eq!(summary.mean, None);

        // Also exercise `scan_rect_selection` on ragged empty column vectors (Column and MultipleVariables).
        let col_tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).expect("column table");
        let mut ds_col = DataSheet::new("ds-empty-col", "Empty Col", TableArchetype::Column(col_tbl)).expect("ds");
        if let TableArchetype::Column(ref mut c) = ds_col.archetype {
            c.data_sets[0].cells.clear();
        }
        let (col_summary, _) = scan_rect_selection(&ds_col, 0, 3, &[(0, 0)], &mut scratch);
        assert_eq!(col_summary.n, 0);
        assert_eq!(col_summary.mean, None);

        let mv_tbl = MultipleVariablesTable::new(1, 1).expect("mv table");
        let mut ds_mv = DataSheet::new("ds-empty-mv", "Empty MV", TableArchetype::MultipleVariables(mv_tbl)).expect("ds");
        if let TableArchetype::MultipleVariables(ref mut mv) = ds_mv.archetype {
            mv.variables[0].cells.clear();
        }
        let (mv_summary, _) = scan_rect_selection(&ds_mv, 0, 3, &[(0, 0)], &mut scratch);
        assert_eq!(mv_summary.n, 0);
        assert_eq!(mv_summary.mean, None);
    }

    #[test]
    fn quick_stats_handles_extreme_magnitudes_without_overflow_or_nan() {
        use curvebook_doc::Cell;

        let mut scratch = Vec::new();
        let mut acc = StatsAccum::new(&mut scratch, 4);
        acc.push_cell(&Cell::number(1e308));
        acc.push_cell(&Cell::number(1e308));
        let same_huge = acc.finalize(2, false);
        assert_eq!(same_huge.mean, Some(1e308));
        assert_eq!(same_huge.sd, Some(0.0));
        assert_eq!(same_huge.sem, Some(0.0));
        assert_eq!(same_huge.median, Some(1e308));

        let mut acc_sym = StatsAccum::new(&mut scratch, 4);
        acc_sym.push_cell(&Cell::number(-1e308));
        acc_sym.push_cell(&Cell::number(1e308));
        let sym = acc_sym.finalize(2, false);
        assert!(sym.mean.is_some_and(|m| m.is_finite() && m.abs() < 1e295), "mean={:?}", sym.mean);
        assert!(sym.median.is_some_and(|m| m.is_finite() && m.abs() < 1e295), "median={:?}", sym.median);
        assert!(sym.sd.is_some_and(|s| s.is_finite() && s > 1e307), "sd={:?}", sym.sd);
        assert!(sym.sem.is_some_and(|s| s.is_finite() && s > 9e307), "sem={:?}", sym.sem);

        let mut acc_large = StatsAccum::new(&mut scratch, 4);
        acc_large.push_cell(&Cell::number(1e200));
        acc_large.push_cell(&Cell::number(1e200 + 1e199));
        let large = acc_large.finalize(2, false);
        assert!(large.mean.is_some_and(|m| m.is_finite()), "mean={:?}", large.mean);
        assert!(large.sd.is_some_and(|s| s.is_finite() && s > 0.0), "sd={:?}", large.sd);
        assert!(large.sem.is_some_and(|s| s.is_finite() && s > 0.0), "sem={:?}", large.sem);
    }

    #[test]
    fn quick_stats_single_cell_hides_mean_median_range_noise() {
        use curvebook_doc::Cell;

        let mut scratch = Vec::new();
        let mut acc = StatsAccum::new(&mut scratch, 4);
        acc.push_cell(&Cell::number(42.5));
        let single = acc.finalize(1, false);
        assert_eq!(single.n, 1);
        assert_eq!(single.format_telemetry("en"), "N=1");
        assert_eq!(single.format_medium_telemetry("en"), "N=1");
    }

    #[test]
    fn quick_stats_telemetry_uses_locale_preset_decimal_separator() {
        use curvebook_doc::Cell;

        let mut scratch = Vec::new();
        let mut acc = StatsAccum::new(&mut scratch, 4);
        acc.push_cell(&Cell::number(1.25));
        acc.push_cell(&Cell::number(2.75));
        let summary = acc.finalize(2, false);
        let de = crate::i18n::LocalePreset::comma_semicolon("de");
        let full = summary.format_telemetry_with_preset("de", &de);
        assert!(full.contains(','), "expected comma decimal in German telemetry: `{full}`");
        assert!(!full.contains("1.06"), "unexpected dot decimal in German telemetry: `{full}`");
    }

    #[test]
    fn cb_1892_format_compact_stat_preserves_significant_digits_for_small_values() {
        let us = crate::i18n::LocalePreset::for_locale("en");
        assert_eq!(super::format_compact_stat(0.00125, &us), "0.00125");
        assert_eq!(super::format_compact_stat(0.004567, &us), "0.004567");
        assert_eq!(super::format_compact_stat(12.5, &us), "12.5");
        assert_eq!(super::format_compact_stat(0.0, &us), "0");
    }

    #[test]
    fn issue_647_footer_stats_significant_digits() {
        let us = crate::i18n::LocalePreset::period_comma("en");
        let de = crate::i18n::LocalePreset::comma_semicolon("de");

        // Non-integers in [1000, 1e6) must not lose their integer ones digit.
        assert_eq!(super::format_compact_stat(10001.5, &us), "10001.5");
        assert_eq!(super::format_compact_stat(10001.5, &de), "10001,5");
        assert_eq!(super::format_compact_stat(12345.6, &us), "12345.6");
        assert_eq!(super::format_compact_stat(100001.5, &us), "100001.5");

        // Small values below 1e-3 and boundary values must stay smooth without trailing zeros.
        assert_eq!(super::format_compact_stat(0.0005, &us), "0.0005");
        assert_eq!(super::format_compact_stat(0.0005, &de), "0,0005");
        assert_eq!(super::format_compact_stat(0.00099999, &us), "0.001");
        assert_eq!(super::format_compact_stat(0.0001234, &us), "0.0001234");

        // Scientific notation outside [1e-4, 1e6) must trim trailing zeros cleanly and never round tiny nonzeros to 0.
        assert_eq!(super::format_compact_stat(5e-5, &us), "5e-5");
        assert_eq!(super::format_compact_stat(1.25e-5, &us), "1.25e-5");
        assert_eq!(super::format_compact_stat(1e-12, &us), "1e-12");
        assert_eq!(super::format_compact_stat(3.25e-10, &us), "3.25e-10");
        assert_eq!(super::format_compact_stat(-10001.5, &us), "-10001.5");
        assert_eq!(super::format_compact_stat(-0.0005, &de), "-0,0005");
        assert_eq!(super::format_compact_stat(1e6, &us), "1e6");
        assert_eq!(super::format_compact_stat(999_999.99, &us), "1e6");
        assert_eq!(super::format_compact_stat(1.2346e6, &us), "1.235e6");
        assert_eq!(super::format_compact_stat(1.2346e6, &de), "1,235e6");
    }

    #[test]
    fn quick_stats_cover_every_block_of_a_large_ctrl_click_selection() {
        use super::{QuickStatsCache, compute_cached_quick_stats_for_sheet};
        use curvebook_doc::{Cell, SheetId};
        use curvebook_tools::GridCellCoord;

        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5000).expect("column table");
        for row in 0..5000 {
            col.data_sets[0].cells[row][0] = Cell::number(1.0);
        }
        col.data_sets[0].cells[2500][0] = Cell::number(1.0e6);
        col.data_sets[2].cells[0][0] = Cell::number(5001.0);
        let ds = DataSheet::new("ds", "Large", TableArchetype::Column(col)).expect("ds");
        let mut doc = curvebook_doc::ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add");
        let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let sid = SheetId::new("ds");
        let mut cache = QuickStatsCache::default();

        app.grid.select_single_for_sheet(&sid, GridCellCoord::new(0, 0, 0));
        app.grid.extend_shift_range(&ds, GridCellCoord::new(4999, 0, 0));
        assert_eq!(compute_cached_quick_stats_for_sheet(&app, Some(&sid), &mut cache).n, 5000);

        app.grid.toggle_cmd_selection(&ds, GridCellCoord::new(2500, 0, 0));
        let punched = compute_cached_quick_stats_for_sheet(&app, Some(&sid), &mut cache);
        assert_eq!((punched.n, punched.mean), (4999, Some(1.0)));

        app.grid.toggle_cmd_selection(&ds, GridCellCoord::new(0, 2, 0));
        let added = compute_cached_quick_stats_for_sheet(&app, Some(&sid), &mut cache);
        assert_eq!((added.n, added.mean), (5000, Some(2.0)));
    }
}
