//! Native `egui` `26 pt` Status & Telemetry Footer (`docs/implementation/gui-layout-spec.md` §7, `R31.4`).
//!
//! Renders the 11-slot navigation & telemetry bar: Navigator toggle, Back/Forward history,
//! Gallery toggle, five per-kind MRU sheet buttons (`Data`, `Info`, `Results`, `Graphs`, `Layouts`),
//! permanent Sheet selector dropdown, [`LinkedDataRegion`] provenance indicator, `< 0.5 ms` cached
//! selection Quick-Stats or live canvas cursor `(X, Y)` coordinates, Color-Vision/Print preview filter,
//! `ChartScene`/`LayoutScene`-only Rulers toggle, Zoom (`−`, `Fit`/percentage menu, `+`), and
//! Inspector toggle, with a deterministic width-collapse cascade down to `640 pt`.

use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use std::cmp::Ordering;

use curvebook_doc::{
    Cell, CellCoord, CellValue, DataSheet, LinkBorderColor, LinkedDataRegion, ProjectDocument, ResultStatus, SheetId, SheetSection, TableArchetype,
};
use curvebook_tools::GridCellCoord;
use egui::{Color32, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::canvas_view::CanvasHoverReadout;
use crate::egui_shell::icons::{
    ICON_BADGE_PT, ICON_INLINE_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, paint_icon_with_palette_at, sheet_section_icon,
};
use crate::egui_shell::ui_kit::{ActionMenuAnchor, ActionMenuEntry, ActionMenuIcon, ActionMenuItem, ActionMenuSpec, action_menu_popup};
use crate::egui_shell::{
    EguiShellViewState, FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, ResponsiveShellLayout, Tokens, UiIntent, doc_sheet_title,
};
use crate::grid_view::{resolve_flat_coord, total_flat_data_subcolumns};
use crate::i18n::{is_rtl_locale, tr, tr_or_fallback};
use crate::inspect::ZLayer;

/// Hard selection cell cap (`50,000`) preventing pathological UI stalls on 1M-row sheets (`§7.2`).
pub const QUICK_STATS_CELL_CAP: usize = 50_000;

const FOOTER_CTRL_H: f32 = 24.0;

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
        if let Some(mean) = self.mean {
            parts.push(format!("Mean={}", format_compact_stat(mean)));
        }
        if let Some(sd) = self.sd {
            parts.push(format!("SD={}", format_compact_stat(sd)));
        }
        if let Some(sem) = self.sem {
            parts.push(format!("SEM={}", format_compact_stat(sem)));
        }
        if let Some(med) = self.median {
            parts.push(format!("Median={}", format_compact_stat(med)));
        }
        if let Some(range) = self.range {
            parts.push(format!("Range={}", format_compact_stat(range)));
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
        if self.n == 0 {
            return self.format_telemetry(locale);
        }
        let mut parts = Vec::with_capacity(3);
        parts.push(format!("N={}", self.n));
        if let Some(mean) = self.mean {
            parts.push(format!("Mean={}", format_compact_stat(mean)));
        }
        if let Some(sd) = self.sd {
            parts.push(format!("SD={}", format_compact_stat(sd)));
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

    for &(col, subcol) in col_subcols {
        if remaining == 0 {
            break;
        }
        let rows_for_col = remaining.min(total_rows);
        let r_end = r0.saturating_add(rows_for_col - 1).min(r1);
        match &ds.archetype {
            TableArchetype::Xy(t) => {
                if let Some(c) = t.data_sets.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, &mut acc);
                }
            }
            TableArchetype::Column(t) => {
                if let Some(c) = t.data_sets.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, &mut acc);
                }
            }
            TableArchetype::Grouped(t) => {
                if let Some(c) = t.data_sets.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, &mut acc);
                }
            }
            TableArchetype::Contingency(t) => {
                if let Some(c) = t.data_sets.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, &mut acc);
                }
            }
            TableArchetype::Survival(t) => {
                if let Some(c) = t.cohorts.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, &mut acc);
                }
            }
            TableArchetype::PartsOfWhole(t) => {
                if let Some(c) = t.data_sets.get(col) {
                    scan_dataset_col_range(&c.cells, r0, r_end, subcol, &mut acc);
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
                    scan_dataset_col_range(&grp.cells, r0, r_end, subcol, &mut acc);
                }
            }
        }
        remaining = remaining.saturating_sub(rows_for_col);
    }

    (acc.finalize(total_selected, truncated_at_cap), total_selected)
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

    if cache.sheet_id == sheet_id
        && cache.mutation_seq == mutation_seq
        && cache.selection_bounds_key == bounds_key
        && cache.discontig_len == discontig_len
        && cache.discontig_hash == discontig_hash
    {
        return &cache.summary;
    }

    cache.sheet_id = sheet_id.clone();
    cache.mutation_seq = mutation_seq;
    cache.selection_bounds_key = bounds_key;
    cache.discontig_len = discontig_len;
    cache.discontig_hash = discontig_hash;
    cache.recompute_count = cache.recompute_count.saturating_add(1);

    let Some(ds) = sheet_id.as_ref().and_then(|id| doc.data_sheet(id).or_else(|| doc.result_sheet(id).and_then(|rs| rs.analyzable_data.as_ref())))
    else {
        cache.summary = QuickStatsSummary::default();
        return &cache.summary;
    };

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
fn format_compact_stat(val: f64) -> String {
    if !val.is_finite() {
        return String::from("—");
    }
    let abs = val.abs();
    if abs != 0.0 && !(1e-3..1e6).contains(&abs) {
        format!("{val:.2e}")
    } else if (val - val.round()).abs() < 1e-9 && abs < 1e6 {
        format!("{:.0}", val.round())
    } else {
        format!("{val:.3}")
    }
}

/// Persistent UI state for Footer popups (sheet switcher, kind menu, preview filter, zoom menu,
/// link details, stats details) and pre-Fit manual zoom restoration (`R27.8`, `I3.5`, `R31.4`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StatusFooterEguiState {
    pub sheet_switcher_open: bool,
    pub kind_menu_open: bool,
    pub preview_filter_open: bool,
    pub zoom_menu_open: bool,
    pub link_popover_open: bool,
    pub stats_popover_open: bool,
    pub pre_fit_zoom: Option<f64>,
    pub secondary_pre_fit_zoom: Option<f64>,
}

/// Preview-filter display tier in the status footer collapse cascade (`R31.4`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PreviewFilterCollapse {
    #[default]
    IconAndLabel,
    IconOnly,
    Hidden,
}

/// Quick-Stats verbosity tier in the status footer collapse cascade (`R31.4`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QuickStatsVerbosity {
    #[default]
    Full,
    Medium,
    Minimal,
}

/// Deterministic responsive collapse decisions for the 11-slot status footer (`R31.4`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FooterCollapseState {
    pub hide_rulers: bool,
    pub preview_filter: PreviewFilterCollapse,
    pub quick_stats: QuickStatsVerbosity,
    pub collapse_kind_buttons: bool,
    pub hide_gallery: bool,
    pub zoom_menu_only: bool,
    pub truncate_sheet_selector: bool,
    pub ultra_narrow: bool,
}

/// Input context bundle for [`render_status_footer`] (`<= 7` function arguments).
#[derive(Debug, Clone, Copy)]
pub struct StatusFooterContext<'a> {
    pub tokens: &'a Tokens,
    pub layout: ResponsiveShellLayout,
    pub history_can_back: bool,
    pub history_can_forward: bool,
    pub focused_sheet_id: Option<&'a SheetId>,
    pub hover_readout: Option<&'a CanvasHoverReadout>,
    pub enabled: bool,
}

/// Per-frame geometry & telemetry report emitted by [`render_status_footer`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StatusFooterFrameReport {
    pub footer_rect_pt: Option<egui::Rect>,
    pub section_pills_shown: bool,
    pub quick_stats_shown: bool,
    pub cursor_readout_shown: bool,
    pub zoom_controls_visible: bool,
    pub rulers_toggle_visible: bool,
    pub link_indicator_shown: bool,
    pub computed_quick_stats: Option<QuickStatsSummary>,
    pub collapse_state: FooterCollapseState,
}

/// Inspect active sheet provenance / [`LinkedDataRegion`] health for footer telemetry.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LinkHealthSummary {
    badge_text: String,
    tooltip: String,
    accent: Color32,
    broken: bool,
    upstream_links: Vec<(String, String, Option<SheetId>, Color32)>,
}

fn non_blue_text_color(color: Color32, tokens: &Tokens) -> Option<Color32> {
    (color != tokens.link_blue && color != tokens.accent).then_some(color)
}

fn summarize_sheet_links(app: &UiApp, focused_sheet_id: Option<&SheetId>, tokens: &Tokens) -> Option<LinkHealthSummary> {
    let doc = app.document();
    let active_id = focused_sheet_id?;
    if let Some(ds) = doc.data_sheet(active_id)
        && !ds.linked_regions.is_empty()
    {
        return Some(build_data_links_summary(doc, ds, tokens));
    }
    if let Some(rs) = doc.result_sheet(active_id) {
        let (accent, status_tag) = match rs.status {
            ResultStatus::UpToDate => (tokens.link_green, "Synced"),
            ResultStatus::Dirty => (tokens.stale, "Dirty"),
            ResultStatus::Imported => (tokens.link_blue, "Imported"),
            ResultStatus::ImportedStale => (tokens.stale, "Imported (stale)"),
            ResultStatus::Failed { .. } => (tokens.link_red, "Error"),
        };
        if let Some(src_id) = rs.analysis.source_sheet_id.as_ref() {
            let src_title = doc_sheet_title(doc, src_id).unwrap_or_else(|| src_id.as_str()).to_owned();
            return Some(LinkHealthSummary {
                badge_text: src_title.clone(),
                tooltip: format!("Upstream source: {src_title} ({status_tag})"),
                accent,
                broken: matches!(rs.status, ResultStatus::Failed { .. }),
                upstream_links: vec![(src_title, String::from(status_tag), Some(src_id.clone()), accent)],
            });
        }
        return Some(LinkHealthSummary {
            badge_text: String::from(status_tag),
            tooltip: format!("Result sheet ({status_tag}; unlinked)"),
            accent,
            broken: matches!(rs.status, ResultStatus::Failed { .. }),
            upstream_links: Vec::new(),
        });
    }
    if let Some(gs) = doc.graph_sheet(active_id) {
        let src_id = &gs.spec.primary_source_sheet_id;
        let src_title = doc_sheet_title(doc, src_id).unwrap_or_else(|| src_id.as_str()).to_owned();
        let missing = doc.sheet_section(src_id).is_none();
        let accent = if missing { tokens.link_red } else { tokens.link_blue };
        return Some(LinkHealthSummary {
            badge_text: if missing { format!("Broken: {src_title}") } else { src_title.clone() },
            tooltip: format!("Primary source: {src_title}{}", if missing { " (missing)" } else { "" }),
            accent,
            broken: missing,
            upstream_links: vec![(src_title, String::from(if missing { "Missing" } else { "Linked" }), (!missing).then_some(src_id.clone()), accent)],
        });
    }
    None
}

fn link_border_color(region: &LinkedDataRegion, doc: &ProjectDocument, tokens: &Tokens) -> (Color32, &'static str) {
    if region.provenance_summary.starts_with("[Conflict] ") {
        return (tokens.link_red, "Refresh conflict");
    }
    if region.provenance_summary.starts_with("[Unavailable] ") {
        return (tokens.link_red, "Upstream unavailable");
    }
    if let Some(up_id) = region.spec.source.upstream_sheet_id() {
        if let Some(rs) = doc.result_sheet(up_id)
            && matches!(rs.status, ResultStatus::Failed { .. })
        {
            return (tokens.link_red, "Upstream failed");
        }
        if doc.sheet_section(up_id).is_none() {
            return (tokens.link_red, "Upstream missing");
        }
    }
    match region.border_color() {
        Some(LinkBorderColor::Green) => (tokens.link_green, "Transform result"),
        Some(LinkBorderColor::Red) => (tokens.link_red, "Terminal result"),
        Some(LinkBorderColor::Blue) => (tokens.link_blue, "Linked sheet"),
        Some(LinkBorderColor::Charcoal) | None => (tokens.text_muted, "External link"),
    }
}

fn build_data_links_summary(doc: &ProjectDocument, ds: &DataSheet, tokens: &Tokens) -> LinkHealthSummary {
    let mut has_conflict = false;
    let mut has_broken = false;
    let mut has_green = false;
    let mut has_blue = false;
    let mut has_red = false;
    let mut conflict_count = 0usize;
    let mut broken_count = 0usize;
    let mut upstream_links = Vec::with_capacity(ds.linked_regions.len());

    for reg in &ds.linked_regions {
        let (clr, status_lbl) = link_border_color(reg, doc, tokens);
        let issue = crate::egui_shell::data_grid::linked_region_issue(doc, reg);
        match issue {
            Some(crate::egui_shell::data_grid::LinkedRegionIssue::Conflict) => {
                has_conflict = true;
                has_broken = true;
                conflict_count += 1;
                broken_count += 1;
            }
            Some(crate::egui_shell::data_grid::LinkedRegionIssue::Broken) => {
                has_broken = true;
                broken_count += 1;
            }
            None if clr == tokens.link_green => has_green = true,
            None if clr == tokens.link_blue => has_blue = true,
            None if clr == tokens.link_red => has_red = true,
            None => {}
        }
        let up_id = reg.spec.source.upstream_sheet_id().cloned();
        let up_label = up_id.as_ref().and_then(|sid| doc_sheet_title(doc, sid)).map_or_else(|| reg.provenance_summary.clone(), str::to_owned);
        upstream_links.push((up_label, String::from(status_lbl), up_id, clr));
    }

    let accent = if has_broken || has_red {
        tokens.link_red
    } else if has_green {
        tokens.link_green
    } else if has_blue {
        tokens.link_blue
    } else {
        tokens.text_muted
    };
    let n = ds.linked_regions.len();
    let badge_text = if n == 1 {
        let first = upstream_links.first().map_or("Link", |(t, _, _, _)| t.as_str());
        if has_conflict {
            format!("Conflict: {first}")
        } else if has_broken {
            format!("Broken: {first}")
        } else {
            first.to_owned()
        }
    } else if has_conflict {
        format!("Conflict: {conflict_count}/{n} links")
    } else if has_broken {
        format!("Broken: {broken_count}/{n} links")
    } else {
        format!("{n} links")
    };
    let tooltip = upstream_links.iter().map(|(name, st, _, _)| format!("{name} ({st})")).collect::<Vec<_>>().join(" • ");
    LinkHealthSummary { badge_text, tooltip, accent, broken: has_broken || has_red, upstream_links }
}

fn first_sheet_in_section(doc: &ProjectDocument, section: SheetSection) -> Option<&SheetId> {
    match section {
        SheetSection::Data => doc.data_sheets.first().map(|s| &s.id),
        SheetSection::Info => doc.info_sheets.first().map(|s| &s.id),
        SheetSection::Analyses => doc.result_sheets.first().map(|s| &s.id),
        SheetSection::Graphs => doc.graph_sheets.first().map(|s| &s.id),
        SheetSection::Layouts => doc.layout_sheets.first().map(|s| &s.id),
    }
}

#[must_use]
fn center_stage_cursor_coords(
    ui: &egui::Ui,
    app: &UiApp,
    views: &EguiShellViewState,
    layout: ResponsiveShellLayout,
    focused_sheet_id: Option<&SheetId>,
) -> Option<(f64, f64)> {
    let pos = ui.ctx().pointer_latest_pos()?;
    let doc = app.document();
    let focused_view = super::canvas_view::focused_canvas_view(app, views);
    if let Some(active_id) = focused_sheet_id
        && focused_view.last_active_paper_sheet_id.as_ref() == Some(active_id)
        && (doc.graph_sheet(active_id).is_some() || doc.layout_sheet(active_id).is_some())
        && let (Some(paper), Some([scene_w, scene_h])) = (focused_view.last_paper_rect_pt, focused_view.last_scene_size_pt)
    {
        if !paper.contains(pos) {
            return None;
        }
        let rel_x = f64::from(pos.x - paper.left()) / f64::from(paper.width().max(1.0)) * scene_w;
        let rel_y = f64::from(pos.y - paper.top()) / f64::from(paper.height().max(1.0)) * scene_h;
        return Some((rel_x, rel_y));
    }

    let stage_x = if layout.rtl_mirrored { layout.trailing_dock_w_pt } else { layout.leading_dock_w_pt };
    let stage_rect = Rect::from_min_size(
        Pos2::new(stage_x, layout.top_chrome_h_pt),
        Vec2::new(layout.center_stage_w_pt.max(0.0), layout.center_stage_h_pt.max(0.0)),
    );
    if !stage_rect.contains(pos) {
        return None;
    }
    let zoom = focused_view.manual_zoom.clamp_or_lo(0.1, 8.0);
    let pan = focused_view.pan_pt;
    let rel_x = f64::from(pos.x - stage_rect.min.x - pan[0]) / zoom;
    let rel_y = f64::from(pos.y - stage_rect.min.y - pan[1]) / zoom;
    Some((rel_x, rel_y))
}

#[inline]
fn footer_ui_scale(tokens: &Tokens) -> f32 {
    (tokens.metrics.font_ui_small_pt / 11.5).clamp_or_lo(0.75, 3.0)
}

#[inline]
fn footer_ctrl_h(tokens: &Tokens) -> f32 {
    (tokens.metrics.status_bar_h - 2.0).max(FOOTER_CTRL_H).min(tokens.metrics.min_hit_target_pt.max(FOOTER_CTRL_H))
}

#[inline]
fn is_footer_toggle_widget(widget_id: &str) -> bool {
    matches!(widget_id, "status.zoom.fit" | "status.rulers" | "status.gallery")
        || (widget_id.starts_with("status.kind.") && widget_id != "status.kind.menu")
}

struct FooterChipSpec<'a> {
    label: &'a str,
    icon: Option<IconId>,
    a11y_label: Option<&'a str>,
    tooltip: &'a str,
    max_w: f32,
    min_w: f32,
    monospace: bool,
    selected: bool,
    enabled: bool,
    accent_override: Option<Color32>,
    widget_id: &'a str,
    role: &'a str,
    command_id: Option<&'a str>,
    disabled_reason: Option<&'a str>,
}

fn draw_footer_chip(ui: &mut egui::Ui, tokens: &Tokens, spec: FooterChipSpec<'_>, meta: &mut FrameInspectMeta) -> Response {
    let FooterChipSpec {
        label,
        icon,
        a11y_label,
        tooltip,
        max_w,
        min_w,
        monospace,
        selected,
        enabled,
        accent_override,
        widget_id,
        role,
        command_id,
        disabled_reason,
    } = spec;
    let font_id = if monospace {
        egui::FontId::monospace(tokens.metrics.font_ui_small_pt)
    } else {
        egui::FontId::proportional(tokens.metrics.font_ui_small_pt)
    };
    let text_color = if !enabled {
        tokens.text_disabled
    } else if let Some(ov) = accent_override {
        ov
    } else if selected {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let s = footer_ui_scale(tokens);
    let ctrl_h = footer_ctrl_h(tokens);
    let scaled_max_w = max_w * s;
    let scaled_min_w = min_w * s;
    let icon_only = icon.is_some() && label.is_empty();
    let icon_sz = (if icon_only { ICON_INLINE_PT } else { ICON_BADGE_PT }) * s.min(1.5);
    let icon_gap = if icon.is_some() && !label.is_empty() { tokens.metrics.space_xs } else { 0.0 };
    let icon_reserve = if icon.is_some() { icon_sz + icon_gap } else { 0.0 };
    let pad_x = 12.0 * s;
    let max_text_w = (scaled_max_w - pad_x - icon_reserve).max(8.0);
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), font_id, text_color);
    job.wrap = egui::text::TextWrapping { max_rows: 1, break_anywhere: true, overflow_character: Some('…'), ..Default::default() };
    job.wrap.max_width = max_text_w;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let ellipsized = galley.elided;
    let content_w = if icon_only { icon_sz } else { icon_reserve + galley.size().x };
    let w = (content_w + pad_x).clamp_or_lo(scaled_min_w.min(scaled_max_w), scaled_max_w.max(12.0));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ctrl_h), if enabled { Sense::click() } else { Sense::hover() });

    if ui.is_rect_visible(rect) {
        paint_footer_chip_visuals(
            ui,
            tokens,
            &resp,
            FooterChipVisuals {
                rect,
                galley,
                text_color,
                content_w,
                icon_only,
                icon_sz,
                icon_gap,
                icon,
                widget_id,
                selected,
                enabled,
                accent_override,
            },
        );
    }

    let resolved_label = a11y_label.filter(|s| !s.is_empty()).unwrap_or(label);
    let acc_name = resolved_label.to_owned();
    let ak_role = match role {
        "menuitem" => egui::Role::MenuItem,
        "tab" => egui::Role::Tab,
        "text" => egui::Role::Label,
        _ => egui::Role::Button,
    };
    let is_toggle_chip = is_footer_toggle_widget(widget_id);
    resp.widget_info(move || {
        if is_toggle_chip || selected {
            egui::WidgetInfo::selected(ak_role, enabled, selected, acc_name.clone())
        } else {
            egui::WidgetInfo::labeled(ak_role, enabled, acc_name.clone())
        }
    });

    let resp = if !enabled {
        if let Some(reason) = disabled_reason { resp.on_disabled_hover_text(reason) } else { resp }
    } else if ellipsized {
        resp.on_hover_text(resolved_label)
    } else if !tooltip.is_empty() && tooltip != resolved_label {
        resp.on_hover_text(tooltip)
    } else {
        resp
    };

    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id,
                role,
                label: resolved_label,
                command_id,
                value: is_toggle_chip.then_some(serde_json::json!(selected)),
                enabled,
                disabled_reason: (!enabled).then_some(disabled_reason).flatten(),
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(resolved_label),
            },
        );
    }
    resp
}

struct FooterChipVisuals<'a> {
    rect: egui::Rect,
    galley: std::sync::Arc<egui::Galley>,
    text_color: Color32,
    content_w: f32,
    icon_only: bool,
    icon_sz: f32,
    icon_gap: f32,
    icon: Option<IconId>,
    widget_id: &'a str,
    selected: bool,
    enabled: bool,
    accent_override: Option<Color32>,
}

fn footer_chip_icon_ink(widget_id: &str, accent_override: Option<Color32>, tokens: &Tokens) -> ToolbarIconInk {
    match widget_id {
        "status.kind.data" => ToolbarIconInk::Blue,
        "status.kind.info" => ToolbarIconInk::Cyan,
        "status.kind.results" => ToolbarIconInk::Purple,
        "status.kind.graphs" | "status.kind.layouts" => ToolbarIconInk::Orange,
        "status.link_indicator" if accent_override == Some(tokens.link_red) => ToolbarIconInk::Red,
        "status.import_warnings" | "status.figure_export_warning" => ToolbarIconInk::Red,
        _ => ToolbarIconInk::Neutral,
    }
}

fn draw_footer_divider(ui: &mut egui::Ui, tokens: &Tokens) {
    let s = footer_ui_scale(tokens);
    let ctrl_h = footer_ctrl_h(tokens);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(5.0 * s, ctrl_h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let inset = 5.0 * s;
        super::ui_kit::paint_vline_snapped(
            ui.painter(),
            rect.center().x,
            rect.top() + inset,
            rect.bottom() - inset,
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
        );
    }
}

fn paint_footer_chip_visuals(ui: &egui::Ui, tokens: &Tokens, resp: &Response, v: FooterChipVisuals<'_>) {
    let bg = if !v.enabled {
        Color32::TRANSPARENT
    } else if resp.is_pointer_button_down_on() || v.selected {
        tokens.active_bg
    } else if resp.hovered() {
        tokens.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    let is_hc = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    let border_stroke = if v.enabled && resp.has_focus() {
        Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
    } else if is_hc && v.enabled && (v.selected || resp.hovered()) {
        let stroke = super::ui_kit::control_stroke(tokens, true, v.selected, resp.hovered());
        if v.selected { Stroke::new(stroke.width, v.accent_override.unwrap_or(tokens.accent)) } else { stroke }
    } else {
        Stroke::NONE
    };
    let paint_rect = v.rect.shrink2(Vec2::new(0.0, 2.0));
    let radius = egui::CornerRadius::same(tokens.metrics.radius_md);
    if bg != Color32::TRANSPARENT || border_stroke != Stroke::NONE {
        super::ui_kit::paint_rect_snapped(ui.painter(), paint_rect, radius, bg, border_stroke, StrokeKind::Inside);
    }
    let is_toggle_chip = is_footer_toggle_widget(v.widget_id);
    let icon_ink = footer_chip_icon_ink(v.widget_id, v.accent_override, tokens);
    let icon_palette = if v.enabled
        && let Some(ov) = v.accent_override
    {
        IconPalette::from_colors(ov, ov, ov)
    } else {
        IconPalette::toolbar_solid(tokens, icon_ink, v.enabled, false)
    };
    if v.icon_only {
        if let Some(icon_id) = v.icon {
            let icon_weight = if is_toggle_chip && v.selected && icon_id.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
            paint_icon_with_palette_at(ui.painter(), v.rect.center(), v.icon_sz, icon_id, icon_weight, icon_palette);
        }
        return;
    }
    let start_x = v.rect.min.x + ((v.rect.width() - v.content_w) * 0.5).max(5.0);
    let painter = ui.painter().with_clip_rect(v.rect.shrink2(Vec2::new(3.0, 1.0)));
    let mut text_x = start_x;
    if let Some(icon_id) = v.icon {
        let icon_weight = if is_toggle_chip && v.selected && icon_id.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
        paint_icon_with_palette_at(&painter, Pos2::new(start_x + v.icon_sz * 0.5, v.rect.center().y), v.icon_sz, icon_id, icon_weight, icon_palette);
        text_x += v.icon_sz + v.icon_gap;
    }
    let text_pos = Pos2::new(text_x, v.rect.center().y - v.galley.size().y * 0.5);
    painter.galley(text_pos, v.galley, v.text_color);
}

struct FooterSummarySpec<'a> {
    text: &'a str,
    tooltip: &'a str,
    min_w: f32,
    max_w: f32,
    aligned_numerals: bool,
    clickable: bool,
    enabled: bool,
    widget_id: &'a str,
}

fn draw_footer_summary_label(ui: &mut egui::Ui, tokens: &Tokens, spec: FooterSummarySpec<'_>, meta: &mut FrameInspectMeta) -> Response {
    let font_id = if spec.aligned_numerals {
        egui::FontId::monospace(tokens.metrics.font_ui_small_pt)
    } else {
        egui::FontId::proportional(tokens.metrics.font_ui_small_pt)
    };
    let text_color = if spec.enabled { tokens.text_primary } else { tokens.text_disabled };
    let mut job = egui::text::LayoutJob::simple_singleline(spec.text.to_owned(), font_id, text_color);
    job.wrap = egui::text::TextWrapping { max_rows: 1, break_anywhere: true, overflow_character: Some('…'), ..Default::default() };
    job.wrap.max_width = (spec.max_w - 8.0).max(8.0);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let ellipsized = galley.elided;
    let max_w = spec.max_w.max(8.0);
    let min_w = spec.min_w.clamp_or_lo(24.0_f32.min(max_w), max_w);
    let w = (galley.size().x + 8.0).clamp_or_lo(min_w, max_w);
    let active_clickable = spec.clickable && spec.enabled;
    let ctrl_h = footer_ctrl_h(tokens);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ctrl_h), if active_clickable { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        if active_clickable && resp.hovered() {
            let hover_rect = Rect::from_min_size(rect.min, Vec2::new((galley.size().x + 8.0).min(rect.width()), rect.height()));
            ui.painter().rect_filled(hover_rect, 4.0, tokens.hover_bg);
        }
        let text_pos = Pos2::new(rect.min.x + 4.0, rect.center().y - galley.size().y * 0.5);
        let painter = ui.painter().with_clip_rect(rect.shrink2(Vec2::new(2.0, 1.0)));
        painter.galley(text_pos, galley, text_color);
    }
    let acc_sum = spec.text.to_owned();
    let sum_role = if spec.clickable { egui::Role::Button } else { egui::Role::Label };
    let sum_en = spec.enabled;
    resp.widget_info(move || egui::WidgetInfo::labeled(sum_role, sum_en, acc_sum.clone()));

    let resp = if ellipsized {
        resp.on_hover_text(spec.text)
    } else if !spec.tooltip.is_empty() && spec.tooltip != spec.text {
        resp.on_hover_text(spec.tooltip)
    } else {
        resp
    };
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: if spec.clickable { "button" } else { "text" },
                label: spec.text,
                command_id: None,
                value: None,
                enabled: spec.enabled,
                disabled_reason: (!spec.enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(spec.text),
            },
        );
    }
    resp
}

fn doc_has_any_sheet(doc: &ProjectDocument) -> bool {
    !doc.data_sheets.is_empty()
        || !doc.info_sheets.is_empty()
        || !doc.result_sheets.is_empty()
        || !doc.graph_sheets.is_empty()
        || !doc.layout_sheets.is_empty()
}

fn show_stats_popover(ctx: &egui::Context, tokens: &Tokens, anchor: Rect, stats: &QuickStatsSummary) -> (Rect, bool) {
    let m = tokens.metrics;
    let viewport = ctx.content_rect();
    let safe = viewport.shrink(m.space_xs);
    let rows = [
        ("N", stats.n.to_string()),
        ("Selected", stats.selected_cells.to_string()),
        ("Excluded", stats.excluded_count.to_string()),
        ("Mean", stats.mean.map_or(String::from("—"), format_compact_stat)),
        ("SD", stats.sd.map_or(String::from("—"), format_compact_stat)),
        ("SEM", stats.sem.map_or(String::from("—"), format_compact_stat)),
        ("Median", stats.median.map_or(String::from("—"), format_compact_stat)),
        ("Range", stats.range.map_or(String::from("—"), format_compact_stat)),
        ("Min", stats.min.map_or(String::from("—"), format_compact_stat)),
        ("Max", stats.max.map_or(String::from("—"), format_compact_stat)),
        ("Sum", stats.sum.map_or(String::from("—"), format_compact_stat)),
    ];

    let font = egui::FontId::proportional(m.font_ui_small_pt);
    let measured_inner_w = ctx.fonts_mut(|f| {
        rows.iter()
            .map(|(k, v)| {
                let kw = f.layout_no_wrap((*k).to_owned(), font.clone(), tokens.text_muted).size().x.ceil();
                let vw = f.layout_no_wrap(v.clone(), font.clone(), tokens.text_primary).size().x.ceil();
                kw + m.space_xl + vw + m.space_md
            })
            .fold(0.0_f32, f32::max)
    });
    #[allow(clippy::cast_possible_truncation)]
    let margin_i8 = m.space_sm.round() as i8;
    let frame_pad = (f32::from(margin_i8) + m.stroke_thin_pt) * 2.0;
    let max_outer_w = (viewport.width() - m.space_xl).clamp_or_lo(120.0, 260.0);
    let min_outer_w = 176.0_f32.min(max_outer_w);
    let outer_w = (measured_inner_w + frame_pad).ceil().clamp_or_lo(min_outer_w, max_outer_w);
    let inner_w = (outer_w - frame_pad).max(96.0);
    let est_h = (rows.len() as f32) * 18.0 + frame_pad;
    let raw_x = anchor.left();
    let est_x = raw_x.clamp_or_lo(safe.left(), (safe.right() - outer_w).max(safe.left()));
    let est_y = (anchor.top() - m.space_xs).max(safe.top() + est_h);

    let area_resp = egui::Area::new(egui::Id::unique("egui_shell.footer.stats_popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(est_x.round(), est_y.round()))
        .default_size(Vec2::new(outer_w, est_h))
        .fade_in(false)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .show(ctx, |ui| {
            let frame = egui::Frame::NONE
                .fill(tokens.surface_bg)
                .stroke(Stroke::new(m.stroke_thin_pt, tokens.border))
                .corner_radius(egui::CornerRadius::same(m.radius_lg))
                .inner_margin(egui::Margin::same(margin_i8));
            frame.show(ui, |ui| {
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                for (k, v) in &rows {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(*k).size(m.font_ui_small_pt).color(tokens.text_muted));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(v.as_str()).size(m.font_ui_small_pt).strong().color(tokens.text_primary));
                        });
                    });
                }
            });
        });

    let popup_rect = area_resp.response.rect;
    let esc_dismiss = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let click_outside = ctx.input(|i| {
        i.pointer.primary_clicked()
            && i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()).is_some_and(|p| !popup_rect.contains(p) && !anchor.contains(p))
    });
    (popup_rect, esc_dismiss || click_outside)
}

#[derive(Default)]
struct FooterAnchors {
    kind_menu: Option<Rect>,
    sheet: Option<Rect>,
    link: Option<Rect>,
    stats: Option<Rect>,
    preview_filter: Option<Rect>,
    zoom_menu: Option<Rect>,
}

#[derive(Clone, Copy)]
struct FooterTrailingFlags {
    collapse: FooterCollapseState,
    gallery_open: bool,
    show_zoom: bool,
    show_rulers: bool,
    fit_zoom_active: bool,
    focused_secondary: bool,
}

struct FooterPopoverData<'a> {
    tokens: &'a Tokens,
    anchors: &'a FooterAnchors,
    focused_sheet_id: Option<&'a SheetId>,
    link_summary: Option<&'a LinkHealthSummary>,
    active_stats: Option<&'a QuickStatsSummary>,
    gallery_open: bool,
    fit_zoom_active: bool,
    focused_secondary: bool,
}

#[derive(Debug, Clone, Copy)]
struct FooterKindDef {
    section: SheetSection,
    widget_id: &'static str,
    menu_item_id: &'static str,
    short_label: &'static str,
    full_label_key: &'static str,
}

const FOOTER_KIND_DEFS: [FooterKindDef; 5] = [
    FooterKindDef {
        section: SheetSection::Data,
        widget_id: "status.kind.data",
        menu_item_id: "status.kind.menu.data",
        short_label: "Data",
        full_label_key: "nav.data_tables",
    },
    FooterKindDef {
        section: SheetSection::Info,
        widget_id: "status.kind.info",
        menu_item_id: "status.kind.menu.info",
        short_label: "Info",
        full_label_key: "nav.info",
    },
    FooterKindDef {
        section: SheetSection::Analyses,
        widget_id: "status.kind.results",
        menu_item_id: "status.kind.menu.results",
        short_label: "Results",
        full_label_key: "nav.results",
    },
    FooterKindDef {
        section: SheetSection::Graphs,
        widget_id: "status.kind.graphs",
        menu_item_id: "status.kind.menu.graphs",
        short_label: "Graphs",
        full_label_key: "nav.graphs",
    },
    FooterKindDef {
        section: SheetSection::Layouts,
        widget_id: "status.kind.layouts",
        menu_item_id: "status.kind.menu.layouts",
        short_label: "Layouts",
        full_label_key: "nav.layouts",
    },
];

const PREVIEW_FILTER_DEFS: [(CanvasPreviewFilter, &str, &str, &str); 5] = [
    (CanvasPreviewFilter::Normal, "normal", "status.preview_filter.item.normal", "Normal Vision"),
    (CanvasPreviewFilter::Deuteranopia, "deuteranopia", "status.preview_filter.item.deuteranopia", "Deuteranopia"),
    (CanvasPreviewFilter::Protanopia, "protanopia", "status.preview_filter.item.protanopia", "Protanopia"),
    (CanvasPreviewFilter::Tritanopia, "tritanopia", "status.preview_filter.item.tritanopia", "Tritanopia"),
    (CanvasPreviewFilter::GrayscalePrint, "grayscale", "status.preview_filter.item.grayscale", "Grayscale Print"),
];

const ZOOM_PRESET_PERCENTS: [u32; 6] = [50, 75, 100, 125, 150, 200];

const KIND_CHIP_MAX_W: f32 = 76.0;

fn footer_kind_label(def: FooterKindDef, locale: &str) -> String {
    if def.section == SheetSection::Data && locale.starts_with("en") {
        String::from(def.short_label)
    } else {
        tr_or_fallback(locale, def.full_label_key, def.short_label).to_owned()
    }
}

fn preview_filter_short_label(filter: CanvasPreviewFilter) -> &'static str {
    match filter {
        CanvasPreviewFilter::Normal => "Preview",
        CanvasPreviewFilter::Deuteranopia => "Deuteranopia",
        CanvasPreviewFilter::Protanopia => "Protanopia",
        CanvasPreviewFilter::Tritanopia => "Tritanopia",
        CanvasPreviewFilter::GrayscalePrint => "Grayscale",
    }
}

fn resolve_kind_target_sheet(doc: &ProjectDocument, views: &EguiShellViewState, section: SheetSection) -> Option<SheetId> {
    if let Some(mru) = views.mru_sheet_for_kind(doc, section) {
        return Some(mru.clone());
    }
    first_sheet_in_section(doc, section).cloned()
}

fn emit_select_sheet_from_footer(gallery_open: bool, target_id: &SheetId, intents: &mut PendingUiIntents) {
    if gallery_open {
        intents.push_ui("ui.gallery.toggle", json!({ "open": false }));
    }
    intents.push_engine("sheet.select", json!({ "sheet_id": target_id.as_str() }));
}

fn emit_fit_zoom_toggle(
    app: &UiApp,
    views: &mut EguiShellViewState,
    gallery_open: bool,
    fit_zoom_active: bool,
    focused_secondary: bool,
    intents: &mut PendingUiIntents,
) {
    const GALLERY_MIN_ZOOM_PT: f32 = 120.0;
    const GALLERY_MAX_ZOOM_PT: f32 = 260.0;
    if gallery_open {
        views.center_stage.gallery_zoom_pt =
            super::center_stage::compute_gallery_fit_zoom_pt(views.center_stage.gallery_last_stage_w_pt, app.nav.gallery.cards.len())
                .clamp_or_lo(GALLERY_MIN_ZOOM_PT, GALLERY_MAX_ZOOM_PT);
        return;
    }
    let focused_view = if focused_secondary { &views.center_stage.secondary_canvas_view } else { &views.canvas_view };
    let zoom = focused_view.manual_zoom;
    let pre_fit_slot = if focused_secondary { &mut views.status_footer.secondary_pre_fit_zoom } else { &mut views.status_footer.pre_fit_zoom };
    if fit_zoom_active {
        let restore_zoom = pre_fit_slot.take().unwrap_or(1.0);
        intents.push(UiIntent::SetCanvasZoom { zoom: restore_zoom });
    } else {
        *pre_fit_slot = Some(zoom);
        intents.push_ui("ui.zoom.fitSheet", json!({}));
    }
}

struct FooterCollapseInputs {
    eff_w: f32,
    show_rulers: bool,
    show_zoom: bool,
    has_quick_stats: bool,
    has_link: bool,
    is_graph_or_layout: bool,
    kind_buttons_eff_w: f32,
    preview_label_eff_w: f32,
}

fn measure_kind_buttons_eff_w(ui: &egui::Ui, tokens: &Tokens) -> f32 {
    let s = footer_ui_scale(tokens);
    let font_id = egui::FontId::proportional(tokens.metrics.font_ui_small_pt);
    let icon_reserve = ICON_BADGE_PT * s.min(1.5) + tokens.metrics.space_xs;
    let mut sum_eff = 0.0_f32;
    for def in FOOTER_KIND_DEFS {
        let label = footer_kind_label(def, tokens.locale);
        let text_w = ui.fonts_mut(|f| f.layout_no_wrap(label, font_id.clone(), tokens.text_primary).size().x);
        let chip_eff_w = ((icon_reserve + text_w) / s + 12.0).clamp_or_lo(40.0, KIND_CHIP_MAX_W);
        sum_eff += chip_eff_w + 4.0;
    }
    sum_eff
}

fn measure_preview_label_eff_w(ui: &egui::Ui, tokens: &Tokens, filter: CanvasPreviewFilter) -> f32 {
    let s = footer_ui_scale(tokens);
    let font_id = egui::FontId::proportional(tokens.metrics.font_ui_small_pt);
    let icon_reserve = ICON_BADGE_PT * s.min(1.5) + tokens.metrics.space_xs;
    let label = preview_filter_short_label(filter);
    let text_w = ui.fonts_mut(|f| f.layout_no_wrap(label.to_owned(), font_id, tokens.text_primary).size().x);
    ((icon_reserve + text_w) / s + 12.0).clamp_or_lo(56.0, 108.0)
}

fn required_footer_eff_w(state: FooterCollapseState, inp: &FooterCollapseInputs) -> f32 {
    let mut left = 56.0 + 9.0; // back + forward + divider
    if !state.hide_gallery {
        left += 28.0;
    }
    left += if state.collapse_kind_buttons { 88.0 } else { inp.kind_buttons_eff_w };
    left += 9.0; // divider before sheet switcher
    left += if state.truncate_sheet_selector { 72.0 } else { 144.0 };
    if inp.has_link {
        left += if state.truncate_sheet_selector { 72.0 } else { 116.0 };
    }

    let center = if inp.has_quick_stats {
        match state.quick_stats {
            QuickStatsVerbosity::Full => 320.0,
            QuickStatsVerbosity::Medium => 170.0,
            QuickStatsVerbosity::Minimal => 72.0,
        }
    } else if inp.is_graph_or_layout {
        136.0
    } else {
        112.0
    };

    let mut right = 0.0_f32;
    if inp.show_zoom {
        right += if state.zoom_menu_only { 90.0 } else { 146.0 };
    }
    let has_view_toggles = (inp.show_rulers && !state.hide_rulers) || !matches!(state.preview_filter, PreviewFilterCollapse::Hidden);
    if inp.show_zoom && has_view_toggles {
        right += 9.0;
    }
    if inp.show_rulers && !state.hide_rulers {
        right += 74.0;
    }
    right += match state.preview_filter {
        PreviewFilterCollapse::IconAndLabel => inp.preview_label_eff_w + 4.0,
        PreviewFilterCollapse::IconOnly => 28.0,
        PreviewFilterCollapse::Hidden => 0.0,
    };

    left + center + right
}

/// Deterministic width-collapse cascade (`R31.4`):
/// `Rulers (hide)` -> `Preview filter (icon-only -> hide)` -> `Quick-Stats (n · Mean · SD -> n)`
/// -> `Kind buttons merge into one kind dropdown` -> `Gallery (hide)`
/// -> `Zoom shrinks to Fit/% menu only` -> `Sheet selector truncates to minimum width`.
fn solve_footer_collapse_state(inp: &FooterCollapseInputs) -> FooterCollapseState {
    let mut state = FooterCollapseState::default();
    if required_footer_eff_w(state, inp) <= inp.eff_w {
        return state;
    }
    if inp.show_rulers {
        state.hide_rulers = true;
        if required_footer_eff_w(state, inp) <= inp.eff_w {
            return state;
        }
    }
    state.preview_filter = PreviewFilterCollapse::IconOnly;
    if required_footer_eff_w(state, inp) <= inp.eff_w {
        return state;
    }
    state.preview_filter = PreviewFilterCollapse::Hidden;
    if required_footer_eff_w(state, inp) <= inp.eff_w {
        return state;
    }
    if inp.has_quick_stats {
        state.quick_stats = QuickStatsVerbosity::Medium;
        if required_footer_eff_w(state, inp) <= inp.eff_w {
            return state;
        }
        state.quick_stats = QuickStatsVerbosity::Minimal;
        if required_footer_eff_w(state, inp) <= inp.eff_w {
            return state;
        }
    }
    state.collapse_kind_buttons = true;
    if required_footer_eff_w(state, inp) <= inp.eff_w {
        return state;
    }
    state.hide_gallery = true;
    if required_footer_eff_w(state, inp) <= inp.eff_w {
        return state;
    }
    if inp.show_zoom {
        state.zoom_menu_only = true;
        if required_footer_eff_w(state, inp) <= inp.eff_w {
            return state;
        }
    }
    state.truncate_sheet_selector = true;
    state.ultra_narrow = inp.eff_w < 540.0;
    state
}

fn trailing_controls_budget_pt(tokens: &Tokens, flags: FooterTrailingFlags, preview_filter: CanvasPreviewFilter, preview_eff_w: f32) -> f32 {
    let s = footer_ui_scale(tokens);
    let mut w = 0.0_f32;
    if flags.show_zoom {
        let zoom_eff = if flags.collapse.ultra_narrow {
            52.0
        } else if flags.collapse.zoom_menu_only {
            90.0
        } else {
            146.0
        };
        w += zoom_eff * s;
    }
    let has_view_toggles =
        (flags.show_rulers && !flags.collapse.hide_rulers) || !matches!(flags.collapse.preview_filter, PreviewFilterCollapse::Hidden);
    if flags.show_zoom && has_view_toggles {
        w += 9.0 * s;
    }
    if flags.show_rulers && !flags.collapse.hide_rulers {
        w += 74.0 * s;
    }
    w += match flags.collapse.preview_filter {
        PreviewFilterCollapse::IconAndLabel => (preview_eff_w + 4.0) * s,
        PreviewFilterCollapse::IconOnly => 28.0 * s,
        PreviewFilterCollapse::Hidden => 0.0,
    };
    let _ = preview_filter;
    w + 8.0 * s
}

#[derive(Clone, Copy)]
struct FooterNavLayout {
    collapse: FooterCollapseState,
    extra_eff_w: f32,
}

fn render_footer_navigation_cluster(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    ctx_in: StatusFooterContext<'_>,
    nav_layout: FooterNavLayout,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> (Option<Rect>, Option<Rect>, Option<LinkHealthSummary>) {
    let FooterNavLayout { collapse, extra_eff_w } = nav_layout;
    let doc = app.document();
    let locale = &ctx_in.tokens.locale;
    let is_rtl = is_rtl_locale(locale);
    let gallery_open = app.nav.gallery.open;
    let is_welcome = (app.nav.welcome.open || views.launcher_open || ctx_in.focused_sheet_id.is_none()) && !gallery_open;
    let active_section = if gallery_open || is_welcome { None } else { ctx_in.focused_sheet_id.and_then(|sid| doc.sheet_section(sid)) };

    // 1. Back, Forward history buttons
    let back_resp = draw_footer_chip(
        ui,
        ctx_in.tokens,
        FooterChipSpec {
            label: "",
            icon: Some(if is_rtl { IconId::CaretRight } else { IconId::CaretLeft }),
            a11y_label: Some("Previous sheet in history"),
            tooltip: "Previous sheet in history",
            max_w: 24.0,
            min_w: 24.0,
            monospace: false,
            selected: false,
            enabled: ctx_in.enabled && ctx_in.history_can_back,
            accent_override: None,
            widget_id: "status.history.back",
            role: "button",
            command_id: None,
            disabled_reason: (!ctx_in.history_can_back).then_some("no back history"),
        },
        meta,
    );
    if back_resp.clicked() {
        intents.push(UiIntent::HistoryBack);
    }

    let fwd_resp = draw_footer_chip(
        ui,
        ctx_in.tokens,
        FooterChipSpec {
            label: "",
            icon: Some(if is_rtl { IconId::CaretLeft } else { IconId::CaretRight }),
            a11y_label: Some("Next sheet in history"),
            tooltip: "Next sheet in history",
            max_w: 24.0,
            min_w: 24.0,
            monospace: false,
            selected: false,
            enabled: ctx_in.enabled && ctx_in.history_can_forward,
            accent_override: None,
            widget_id: "status.history.forward",
            role: "button",
            command_id: None,
            disabled_reason: (!ctx_in.history_can_forward).then_some("no forward history"),
        },
        meta,
    );
    if fwd_resp.clicked() {
        intents.push(UiIntent::HistoryForward);
    }

    // 3. Gallery toggle (`ui.gallery.toggle`)
    if !collapse.hide_gallery {
        let gal_tip = tr_or_fallback(locale, "cmd.ui.gallery.toggle", "Sheet Gallery");
        if draw_footer_chip(
            ui,
            ctx_in.tokens,
            FooterChipSpec {
                label: "",
                icon: Some(IconId::SquaresFour),
                a11y_label: Some(gal_tip),
                tooltip: gal_tip,
                max_w: 24.0,
                min_w: 24.0,
                monospace: false,
                selected: gallery_open,
                enabled: ctx_in.enabled,
                accent_override: None,
                widget_id: "status.gallery",
                role: "button",
                command_id: Some("ui.gallery.toggle"),
                disabled_reason: None,
            },
            meta,
        )
        .clicked()
        {
            intents.push_ui("ui.gallery.toggle", json!({}));
        }
    }

    // 4. Five sheet-kind buttons (or collapsed kind dropdown)
    draw_footer_divider(ui, ctx_in.tokens);
    let mut kind_menu_anchor = None;
    if !collapse.collapse_kind_buttons {
        views.status_footer.kind_menu_open = false;
        for def in FOOTER_KIND_DEFS {
            let target_sheet = resolve_kind_target_sheet(doc, views, def.section);
            let lbl = footer_kind_label(def, locale);
            let full_tip = tr_or_fallback(locale, def.full_label_key, def.short_label);
            let selected = active_section == Some(def.section);
            let resp = draw_footer_chip(
                ui,
                ctx_in.tokens,
                FooterChipSpec {
                    label: &lbl,
                    icon: Some(sheet_section_icon(def.section)),
                    a11y_label: None,
                    tooltip: full_tip,
                    max_w: KIND_CHIP_MAX_W,
                    min_w: 40.0,
                    monospace: false,
                    selected,
                    enabled: ctx_in.enabled && target_sheet.is_some(),
                    accent_override: None,
                    widget_id: def.widget_id,
                    role: "button",
                    command_id: Some("sheet.select"),
                    disabled_reason: target_sheet.is_none().then_some("no sheets of this kind"),
                },
                meta,
            );
            if resp.clicked()
                && let Some(ref target_id) = target_sheet
            {
                emit_select_sheet_from_footer(gallery_open, target_id, intents);
            }
        }
    } else {
        let any_sheet = doc_has_any_sheet(doc);
        let active_def = active_section.and_then(|sec| FOOTER_KIND_DEFS.iter().find(|d| d.section == sec));
        let kind_lbl = match active_def {
            Some(def) => format!("{} ▾", footer_kind_label(*def, locale)),
            None => String::from("Kind ▾"),
        };
        let kind_icon = active_section.map(sheet_section_icon).unwrap_or(IconId::Folder);
        let km_lbl = if collapse.ultra_narrow { String::new() } else { kind_lbl };
        let km_resp = draw_footer_chip(
            ui,
            ctx_in.tokens,
            FooterChipSpec {
                label: &km_lbl,
                icon: Some(kind_icon),
                a11y_label: Some("Switch sheet kind"),
                tooltip: "Switch sheet kind",
                max_w: if collapse.ultra_narrow { 24.0 } else { 88.0 },
                min_w: if collapse.ultra_narrow { 24.0 } else { 56.0 },
                monospace: false,
                selected: views.status_footer.kind_menu_open,
                enabled: ctx_in.enabled && any_sheet,
                accent_override: None,
                widget_id: "status.kind.menu",
                role: "button",
                command_id: None,
                disabled_reason: (!any_sheet).then_some("project has no sheets"),
            },
            meta,
        );
        kind_menu_anchor = Some(km_resp.rect);
        if km_resp.clicked() {
            let next = !views.status_footer.kind_menu_open;
            close_all_footer_popovers(&mut views.status_footer);
            views.status_footer.kind_menu_open = next;
        }
    }

    // 5. Permanent Sheet selector dropdown (always shown)
    draw_footer_divider(ui, ctx_in.tokens);
    let active_label = if gallery_open {
        String::from("Gallery ▾")
    } else if is_welcome {
        String::from("Welcome ▾")
    } else if let Some(sid) = ctx_in.focused_sheet_id {
        let title = doc_sheet_title(doc, sid).unwrap_or_else(|| sid.as_str());
        format!("{title} ▾")
    } else {
        String::from("Sheets ▾")
    };
    let (switcher_min_w, switcher_max_w) = if collapse.ultra_narrow {
        (44.0, 58.0)
    } else if collapse.truncate_sheet_selector {
        (60.0, 72.0)
    } else {
        (84.0, (140.0 + extra_eff_w * 0.5).min(230.0))
    };
    let any_sheet = doc_has_any_sheet(doc);
    let sw_resp = draw_footer_chip(
        ui,
        ctx_in.tokens,
        FooterChipSpec {
            label: &active_label,
            icon: None,
            a11y_label: None,
            tooltip: "Switch active sheet",
            max_w: switcher_max_w,
            min_w: switcher_min_w,
            monospace: false,
            selected: views.status_footer.sheet_switcher_open,
            enabled: ctx_in.enabled && any_sheet,
            accent_override: None,
            widget_id: "status.sheet_switcher",
            role: "button",
            command_id: Some("sheet.select"),
            disabled_reason: (!any_sheet).then_some("project has no sheets"),
        },
        meta,
    );
    let sheet_anchor = Some(sw_resp.rect);
    if sw_resp.clicked() {
        let next = !views.status_footer.sheet_switcher_open;
        close_all_footer_popovers(&mut views.status_footer);
        views.status_footer.sheet_switcher_open = next;
    }

    let link_summary = if !gallery_open { summarize_sheet_links(app, ctx_in.focused_sheet_id, ctx_in.tokens) } else { None };
    (kind_menu_anchor, sheet_anchor, link_summary)
}

#[derive(Clone, Copy)]
struct FooterCenterSpec {
    budget: f32,
    verbosity: QuickStatsVerbosity,
}

fn render_footer_center_readout(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    ctx_in: StatusFooterContext<'_>,
    center: FooterCenterSpec,
    meta: &mut FrameInspectMeta,
    report: &mut StatusFooterFrameReport,
) -> (Option<Rect>, Option<QuickStatsSummary>) {
    let center_budget = center.budget;
    let verbosity = center.verbosity;
    let doc = app.document();
    let locale = &ctx_in.tokens.locale;
    let gallery_open = app.nav.gallery.open;
    let active_section = ctx_in.focused_sheet_id.and_then(|sid| doc.sheet_section(sid));
    let is_welcome = (app.nav.welcome.open || views.launcher_open || ctx_in.focused_sheet_id.is_none()) && !gallery_open;
    let is_graph_or_layout = !gallery_open && !is_welcome && matches!(active_section, Some(SheetSection::Graphs | SheetSection::Layouts));

    if is_graph_or_layout {
        let cursor_pt =
            if app.canvas_dialogs.rulers_visible { center_stage_cursor_coords(ui, app, views, ctx_in.layout, ctx_in.focused_sheet_id) } else { None };
        let mut readout_parts = Vec::with_capacity(2);
        if let Some(hr) = ctx_in.hover_readout {
            let base = if hr.value_summary.is_empty() { hr.label.clone() } else { format!("{}: {}", hr.label, hr.value_summary) };
            readout_parts.push(base);
        }
        if let Some((cx, cy)) = cursor_pt {
            readout_parts.push(format!("X: {cx:.1}, Y: {cy:.1} pt"));
        }
        let summary_text = if readout_parts.is_empty() {
            String::new()
        } else {
            report.cursor_readout_shown = true;
            readout_parts.join("  •  ")
        };
        draw_footer_summary_label(
            ui,
            ctx_in.tokens,
            FooterSummarySpec {
                text: &summary_text,
                tooltip: &summary_text,
                min_w: center_budget,
                max_w: center_budget,
                aligned_numerals: true,
                clickable: false,
                enabled: ctx_in.enabled,
                widget_id: "status.summary",
            },
            meta,
        );
        return (None, None);
    }

    if !gallery_open
        && !is_welcome
        && ctx_in
            .focused_sheet_id
            .is_some_and(|sid| doc.data_sheet(sid).is_some() || doc.result_sheet(sid).is_some_and(|r| r.analyzable_data.is_some()))
    {
        let stats = compute_cached_quick_stats_for_sheet(app, ctx_in.focused_sheet_id, &mut views.quick_stats_cache).clone();
        report.quick_stats_shown = stats.n > 0 || stats.selected_cells > 0;
        let full_text = stats.format_telemetry(locale);
        let mut text = match verbosity {
            QuickStatsVerbosity::Full => full_text.clone(),
            QuickStatsVerbosity::Medium => stats.format_medium_telemetry(locale),
            QuickStatsVerbosity::Minimal => stats.format_minimal_telemetry(locale),
        };
        let active_ds =
            ctx_in.focused_sheet_id.and_then(|sid| doc.data_sheet(sid).or_else(|| doc.result_sheet(sid).and_then(|r| r.analyzable_data.as_ref())));
        let mut full_tooltip = full_text;
        if let Some(ds) = active_ds
            && let Some(active_coord) = app.grid.active_cell_for_sheet(&ds.id)
            && let Some(well) = ds.plate_well_origin(CellCoord::from(active_coord))
        {
            let prefix = tr_or_fallback(locale, "grid.tooltip.source_well", "Source well");
            full_tooltip = format!("{full_tooltip}  ·  {prefix}: {well}");
            if verbosity == QuickStatsVerbosity::Full {
                text = full_tooltip.clone();
            }
        }
        report.computed_quick_stats = Some(stats.clone());
        let resp = draw_footer_summary_label(
            ui,
            ctx_in.tokens,
            FooterSummarySpec {
                text: &text,
                tooltip: &full_tooltip,
                min_w: center_budget,
                max_w: center_budget,
                aligned_numerals: true,
                clickable: true,
                enabled: ctx_in.enabled,
                widget_id: "status.summary",
            },
            meta,
        );
        if resp.clicked() && ctx_in.enabled {
            let next = !views.status_footer.stats_popover_open;
            close_all_footer_popovers(&mut views.status_footer);
            views.status_footer.stats_popover_open = next;
        }
        return (Some(resp.rect), Some(stats));
    }

    let status_text = if gallery_open {
        let shown = app.nav.gallery.cards.len();
        let selected = app.nav.gallery.selected_ids.len();
        let prefix = tr_or_fallback(locale, "w5.gallery.status_prefix", "Gallery");
        let shown_lbl = tr_or_fallback(locale, "status.gallery.shown", "shown");
        if selected > 0 {
            format!("{prefix}: {shown} {shown_lbl} · {selected} {}", crate::i18n::tr(locale, "nav.selected_suffix"))
        } else {
            format!("{prefix}: {shown} {shown_lbl}")
        }
    } else if is_welcome {
        String::from("Welcome Hub")
    } else if let Some(sid) = ctx_in.focused_sheet_id {
        let focused_view = super::canvas_view::focused_canvas_view(app, views);
        if let Some([w_pt, h_pt]) = focused_view.last_scene_size_pt
            && (doc.graph_sheet(sid).is_some() || doc.layout_sheet(sid).is_some())
        {
            let fit_tag = if focused_view.fit_zoom_active { "Fit" } else { "Manual" };
            format!("{w_pt:.0} × {h_pt:.0} pt · {fit_tag}")
        } else {
            let title = doc_sheet_title(doc, sid).unwrap_or_else(|| sid.as_str());
            title.to_owned()
        }
    } else {
        String::from(tr_or_fallback(locale, "w6.view.status.ready", "Ready"))
    };
    draw_footer_summary_label(
        ui,
        ctx_in.tokens,
        FooterSummarySpec {
            text: &status_text,
            tooltip: &status_text,
            min_w: center_budget,
            max_w: center_budget,
            aligned_numerals: false,
            clickable: false,
            enabled: ctx_in.enabled,
            widget_id: "status.summary",
        },
        meta,
    );
    (None, None)
}

fn render_footer_trailing_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    ctx_in: StatusFooterContext<'_>,
    flags: FooterTrailingFlags,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> (Option<Rect>, Option<Rect>) {
    const GALLERY_DEFAULT_ZOOM_PT: f32 = 168.0;
    const GALLERY_MIN_ZOOM_PT: f32 = 120.0;
    const GALLERY_MAX_ZOOM_PT: f32 = 260.0;
    const GALLERY_STEP_PT: f32 = 20.0;

    let mut preview_anchor = None;
    let mut zoom_anchor = None;

    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0 * footer_ui_scale(ctx_in.tokens);

        // Zoom (`−`, percentage menu, `+`, `Fit` — graph and layout / gallery only; NO slider)
        // Rendered in right_to_left order: `Fit`, `+`, `% menu`, `−` => visual left-to-right: `−`, `% menu`, `+`, `Fit`.
        if flags.show_zoom && flags.gallery_open {
            let cur_w = views.center_stage.gallery_zoom_pt.clamp_or_lo(GALLERY_MIN_ZOOM_PT, GALLERY_MAX_ZOOM_PT);
            if !flags.collapse.ultra_narrow
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: tr_or_fallback(&app.locale, "status.zoom.fit", "Fit"),
                        icon: None,
                        a11y_label: None,
                        tooltip: tr_or_fallback(&app.locale, "status.gallery.zoom_fit.tip", "Fit gallery cards to stage width"),
                        max_w: 36.0,
                        min_w: 28.0,
                        monospace: false,
                        selected: false,
                        enabled: ctx_in.enabled,
                        accent_override: None,
                        widget_id: "status.zoom.fit",
                        role: "button",
                        command_id: None,
                        disabled_reason: None,
                    },
                    meta,
                )
                .clicked()
            {
                emit_fit_zoom_toggle(app, views, true, false, flags.focused_secondary, intents);
            }

            if !flags.collapse.zoom_menu_only
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: "",
                        icon: Some(IconId::Plus),
                        a11y_label: Some("Increase gallery thumbnail size"),
                        tooltip: "Increase gallery thumbnail size",
                        max_w: 24.0,
                        min_w: 24.0,
                        monospace: false,
                        selected: false,
                        enabled: ctx_in.enabled && cur_w < GALLERY_MAX_ZOOM_PT - 0.5,
                        accent_override: None,
                        widget_id: "status.zoom.in",
                        role: "button",
                        command_id: None,
                        disabled_reason: (cur_w >= GALLERY_MAX_ZOOM_PT - 0.5).then_some("at maximum gallery zoom"),
                    },
                    meta,
                )
                .clicked()
            {
                views.center_stage.gallery_zoom_pt = (cur_w + GALLERY_STEP_PT).clamp_or_lo(GALLERY_MIN_ZOOM_PT, GALLERY_MAX_ZOOM_PT);
            }

            let zpct = format!("{:.0}%", (cur_w / GALLERY_DEFAULT_ZOOM_PT) * 100.0);
            let zm_resp = draw_footer_chip(
                ui,
                ctx_in.tokens,
                FooterChipSpec {
                    label: &zpct,
                    icon: None,
                    a11y_label: None,
                    tooltip: "Choose gallery zoom percentage",
                    max_w: 48.0,
                    min_w: 48.0,
                    monospace: true,
                    selected: views.status_footer.zoom_menu_open,
                    enabled: ctx_in.enabled,
                    accent_override: None,
                    widget_id: "status.zoom.reset",
                    role: "button",
                    command_id: None,
                    disabled_reason: None,
                },
                meta,
            );
            zoom_anchor = Some(zm_resp.rect);
            if zm_resp.clicked() {
                let next = !views.status_footer.zoom_menu_open;
                close_all_footer_popovers(&mut views.status_footer);
                views.status_footer.zoom_menu_open = next;
            }

            if !flags.collapse.zoom_menu_only
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: "",
                        icon: Some(IconId::Minus),
                        a11y_label: Some("Decrease gallery thumbnail size"),
                        tooltip: "Decrease gallery thumbnail size",
                        max_w: 24.0,
                        min_w: 24.0,
                        monospace: false,
                        selected: false,
                        enabled: ctx_in.enabled && cur_w > GALLERY_MIN_ZOOM_PT + 0.5,
                        accent_override: None,
                        widget_id: "status.zoom.out",
                        role: "button",
                        command_id: None,
                        disabled_reason: (cur_w <= GALLERY_MIN_ZOOM_PT + 0.5).then_some("at minimum gallery zoom"),
                    },
                    meta,
                )
                .clicked()
            {
                views.center_stage.gallery_zoom_pt = (cur_w - GALLERY_STEP_PT).clamp_or_lo(GALLERY_MIN_ZOOM_PT, GALLERY_MAX_ZOOM_PT);
            }
        } else if flags.show_zoom {
            let focused_view = if flags.focused_secondary { &views.center_stage.secondary_canvas_view } else { &views.canvas_view };
            let zoom = focused_view.manual_zoom;
            let eff_scale = f64::from(focused_view.last_effective_scale.max(0.05));

            if !flags.collapse.ultra_narrow
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: tr_or_fallback(&app.locale, "status.zoom.fit", "Fit"),
                        icon: None,
                        a11y_label: None,
                        tooltip: "Fit canvas to viewport (ui.zoom.fitSheet)",
                        max_w: 34.0,
                        min_w: 26.0,
                        monospace: false,
                        selected: flags.fit_zoom_active,
                        enabled: ctx_in.enabled,
                        accent_override: None,
                        widget_id: "status.zoom.fit",
                        role: "button",
                        command_id: Some("ui.zoom.fitSheet"),
                        disabled_reason: None,
                    },
                    meta,
                )
                .clicked()
            {
                emit_fit_zoom_toggle(app, views, false, flags.fit_zoom_active, flags.focused_secondary, intents);
            }

            if !flags.collapse.zoom_menu_only
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: "",
                        icon: Some(IconId::Plus),
                        a11y_label: Some("Zoom in"),
                        tooltip: "Zoom in",
                        max_w: 24.0,
                        min_w: 24.0,
                        monospace: false,
                        selected: false,
                        enabled: ctx_in.enabled && zoom < 7.99,
                        accent_override: None,
                        widget_id: "status.zoom.in",
                        role: "button",
                        command_id: None,
                        disabled_reason: (zoom >= 7.99).then_some("at maximum zoom"),
                    },
                    meta,
                )
                .clicked()
            {
                intents.push(UiIntent::SetCanvasZoom { zoom: (zoom * 1.25).clamp_or_lo(0.1, 8.0) });
            }

            let zpct = format!("{:.0}%", eff_scale * 100.0);
            let zm_resp = draw_footer_chip(
                ui,
                ctx_in.tokens,
                FooterChipSpec {
                    label: &zpct,
                    icon: None,
                    a11y_label: None,
                    tooltip: "Choose zoom level or Fit",
                    max_w: 48.0,
                    min_w: 48.0,
                    monospace: true,
                    selected: views.status_footer.zoom_menu_open,
                    enabled: ctx_in.enabled,
                    accent_override: None,
                    widget_id: "status.zoom.reset",
                    role: "button",
                    command_id: None,
                    disabled_reason: None,
                },
                meta,
            );
            zoom_anchor = Some(zm_resp.rect);
            if zm_resp.clicked() {
                let next = !views.status_footer.zoom_menu_open;
                close_all_footer_popovers(&mut views.status_footer);
                views.status_footer.zoom_menu_open = next;
            }

            if !flags.collapse.zoom_menu_only
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: "",
                        icon: Some(IconId::Minus),
                        a11y_label: Some("Zoom out"),
                        tooltip: "Zoom out",
                        max_w: 24.0,
                        min_w: 24.0,
                        monospace: false,
                        selected: false,
                        enabled: ctx_in.enabled && zoom > 0.11,
                        accent_override: None,
                        widget_id: "status.zoom.out",
                        role: "button",
                        command_id: None,
                        disabled_reason: (zoom <= 0.11).then_some("at minimum zoom"),
                    },
                    meta,
                )
                .clicked()
            {
                intents.push(UiIntent::SetCanvasZoom { zoom: (zoom * 0.8).clamp_or_lo(0.1, 8.0) });
            }
        }

        let has_view_toggles =
            (flags.show_rulers && !flags.collapse.hide_rulers) || !matches!(flags.collapse.preview_filter, PreviewFilterCollapse::Hidden);
        if flags.show_zoom && has_view_toggles {
            draw_footer_divider(ui, ctx_in.tokens);
        }

        // 9. Rulers toggle (`ui.rulers.toggle`, graph and layout only)
        if flags.show_rulers && !flags.collapse.hide_rulers {
            let rulers_on = app.canvas_dialogs.rulers_visible;
            if draw_footer_chip(
                ui,
                ctx_in.tokens,
                FooterChipSpec {
                    label: "Rulers",
                    icon: Some(IconId::Ruler),
                    a11y_label: Some("Rulers"),
                    tooltip: "Toggle page rulers & margin guides",
                    max_w: 70.0,
                    min_w: 26.0,
                    monospace: false,
                    selected: rulers_on,
                    enabled: ctx_in.enabled,
                    accent_override: None,
                    widget_id: "status.rulers",
                    role: "button",
                    command_id: Some("ui.rulers.toggle"),
                    disabled_reason: None,
                },
                meta,
            )
            .clicked()
            {
                intents.push_ui("ui.rulers.toggle", json!({}));
            }
        }

        // 8. Preview filter (`ui.previewFilter.set` — CVD / Grayscale Print)
        if flags.collapse.preview_filter != PreviewFilterCollapse::Hidden {
            let filter = app.preview_filter;
            let short_lbl = preview_filter_short_label(filter);
            let is_icon_only = flags.collapse.preview_filter == PreviewFilterCollapse::IconOnly;
            let lbl = if is_icon_only { "" } else { short_lbl };
            let tip = format!("Color Vision & Print Preview: {short_lbl}");
            let pf_resp = draw_footer_chip(
                ui,
                ctx_in.tokens,
                FooterChipSpec {
                    label: lbl,
                    icon: Some(IconId::Palette),
                    a11y_label: is_icon_only.then_some(tip.as_str()),
                    tooltip: &tip,
                    max_w: if is_icon_only { 24.0 } else { 108.0 },
                    min_w: if is_icon_only { 24.0 } else { 56.0 },
                    monospace: false,
                    selected: filter != CanvasPreviewFilter::Normal || views.status_footer.preview_filter_open,
                    enabled: ctx_in.enabled,
                    accent_override: None,
                    widget_id: "status.preview_filter",
                    role: "button",
                    command_id: Some("ui.previewFilter.set"),
                    disabled_reason: None,
                },
                meta,
            );
            preview_anchor = Some(pf_resp.rect);
            if pf_resp.clicked() {
                let next = !views.status_footer.preview_filter_open;
                close_all_footer_popovers(&mut views.status_footer);
                views.status_footer.preview_filter_open = next;
            }
        }
    });

    (preview_anchor, zoom_anchor)
}

fn close_all_footer_popovers(state: &mut StatusFooterEguiState) {
    state.sheet_switcher_open = false;
    state.kind_menu_open = false;
    state.preview_filter_open = false;
    state.zoom_menu_open = false;
    state.link_popover_open = false;
    state.stats_popover_open = false;
}

fn render_footer_popovers(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    data: FooterPopoverData<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    const GALLERY_DEFAULT_ZOOM_PT: f32 = 168.0;
    const GALLERY_MIN_ZOOM_PT: f32 = 120.0;
    const GALLERY_MAX_ZOOM_PT: f32 = 260.0;

    let tokens = data.tokens;
    let anchors = data.anchors;
    let doc = app.document();
    let gallery_open = data.gallery_open;

    if views.status_footer.kind_menu_open
        && let Some(anchor) = anchors.kind_menu
    {
        let active_section = if gallery_open { None } else { data.focused_sheet_id.and_then(|sid| doc.sheet_section(sid)) };
        let rows: Vec<(SheetSection, &'static str, String, Option<SheetId>, bool)> = FOOTER_KIND_DEFS
            .iter()
            .map(|&def| {
                let target = resolve_kind_target_sheet(doc, views, def.section);
                let lbl = tr_or_fallback(tokens.locale, def.full_label_key, def.short_label).to_owned();
                let selected = active_section == Some(def.section);
                (def.section, def.menu_item_id, lbl, target, selected)
            })
            .collect();
        let entries: Vec<ActionMenuEntry<'_>> = rows
            .iter()
            .map(|(_, wid, lbl, target, selected)| {
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, lbl)
                        .command_id(Some("sheet.select"))
                        .icon(Some(ActionMenuIcon::Check(*selected)))
                        .selected(*selected)
                        .enabled(target.is_some()),
                )
            })
            .collect();
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique("egui_shell.footer.kind_menu"),
                "popup.status.kind_menu",
                "Sheet Kinds",
                ActionMenuAnchor::TriggerAbove(anchor),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some((_, _, _, Some(sid), _)) = rows.get(hit)
        {
            emit_select_sheet_from_footer(gallery_open, sid, intents);
            views.status_footer.kind_menu_open = false;
        } else if out.dismissed {
            views.status_footer.kind_menu_open = false;
        }
    } else {
        views.status_footer.kind_menu_open = false;
    }

    if views.status_footer.sheet_switcher_open
        && let Some(anchor) = anchors.sheet
    {
        enum SwitcherEntry {
            Header(&'static str),
            Sheet { sid: SheetId, wid: String, label: String, selected: bool },
        }
        let mut model_rows: Vec<SwitcherEntry> = Vec::new();
        let sections: [(&str, Vec<(SheetId, String)>); 5] = [
            (
                tr_or_fallback(tokens.locale, "nav.data_tables", "Data Tables"),
                doc.data_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect(),
            ),
            (tr_or_fallback(tokens.locale, "nav.info", "Info"), doc.info_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect()),
            (
                tr_or_fallback(tokens.locale, "nav.results", "Results"),
                doc.result_sheets.iter().map(|s| (s.id.clone(), s.title().to_owned())).collect(),
            ),
            (tr_or_fallback(tokens.locale, "nav.graphs", "Graphs"), doc.graph_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect()),
            (tr_or_fallback(tokens.locale, "nav.layouts", "Layouts"), doc.layout_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect()),
        ];
        for (hdr, sheets) in sections {
            if sheets.is_empty() {
                continue;
            }
            model_rows.push(SwitcherEntry::Header(hdr));
            for (sid, title) in sheets {
                let selected = !gallery_open && data.focused_sheet_id == Some(&sid);
                let wid = format!("status.sheet_switcher.item.{}", sid.as_str());
                model_rows.push(SwitcherEntry::Sheet { sid, wid, label: title, selected });
            }
        }
        let entries: Vec<ActionMenuEntry<'_>> = model_rows
            .iter()
            .map(|row| match row {
                SwitcherEntry::Header(hdr) => ActionMenuEntry::Header(hdr),
                SwitcherEntry::Sheet { wid, label, selected, .. } => ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, label)
                        .command_id(Some("sheet.select"))
                        .icon(Some(ActionMenuIcon::Check(*selected)))
                        .selected(*selected),
                ),
            })
            .collect();
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique("egui_shell.footer.sheet_switcher"),
                "popup.status.sheet_switcher",
                "Switch Sheet",
                ActionMenuAnchor::TriggerAbove(anchor),
            )
            .max_height(360.0),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(SwitcherEntry::Sheet { sid, .. }) = model_rows.get(hit)
        {
            emit_select_sheet_from_footer(gallery_open, sid, intents);
            views.status_footer.sheet_switcher_open = false;
        } else if out.dismissed {
            views.status_footer.sheet_switcher_open = false;
        }
    } else {
        views.status_footer.sheet_switcher_open = false;
    }

    if views.status_footer.link_popover_open
        && let Some(anchor) = anchors.link
        && let Some(link_info) = data.link_summary
    {
        let link_rows: Vec<(String, String, Option<SheetId>, Color32)> = link_info
            .upstream_links
            .iter()
            .enumerate()
            .map(|(idx, (name, st, up_id, clr))| (format!("status.link_indicator.item.{idx}"), format!("{name} ({st})"), up_id.clone(), *clr))
            .collect();
        let entries: Vec<ActionMenuEntry<'_>> = link_rows
            .iter()
            .map(|(wid, lbl, up_id, clr)| {
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, lbl)
                        .command_id(up_id.as_ref().map(|_| "sheet.select"))
                        .text_color(non_blue_text_color(*clr, tokens)),
                )
            })
            .collect();
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique("egui_shell.footer.link_popover"),
                "popup.status.link_indicator",
                "Upstream Links",
                ActionMenuAnchor::TriggerAbove(anchor),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some((_, _, up_id, _)) = link_rows.get(hit)
        {
            if let Some(sid) = up_id {
                intents.push_engine("sheet.select", json!({ "sheet_id": sid.as_str() }));
            }
            views.status_footer.link_popover_open = false;
        } else if out.dismissed {
            views.status_footer.link_popover_open = false;
        }
    } else {
        views.status_footer.link_popover_open = false;
    }

    if views.status_footer.preview_filter_open
        && let Some(anchor) = anchors.preview_filter
    {
        let entries: Vec<ActionMenuEntry<'_>> = PREVIEW_FILTER_DEFS
            .iter()
            .map(|&(filter, _, wid, lbl)| {
                let selected = app.preview_filter == filter;
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, lbl)
                        .command_id(Some("ui.previewFilter.set"))
                        .icon(Some(ActionMenuIcon::Check(selected)))
                        .selected(selected),
                )
            })
            .collect();
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique("egui_shell.footer.preview_filter"),
                "popup.status.preview_filter",
                "Color Vision Preview",
                ActionMenuAnchor::TriggerAbove(anchor),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(&(_, slug, ..)) = PREVIEW_FILTER_DEFS.get(hit)
        {
            intents.push_ui("ui.previewFilter.set", json!({ "filter": slug }));
            views.status_footer.preview_filter_open = false;
        } else if out.dismissed {
            views.status_footer.preview_filter_open = false;
        }
    } else {
        views.status_footer.preview_filter_open = false;
    }

    if views.status_footer.zoom_menu_open
        && let Some(anchor) = anchors.zoom_menu
    {
        let current_pct = if gallery_open {
            f64::from((views.center_stage.gallery_zoom_pt / GALLERY_DEFAULT_ZOOM_PT) * 100.0)
        } else {
            let focused_view = if data.focused_secondary { &views.center_stage.secondary_canvas_view } else { &views.canvas_view };
            f64::from(focused_view.last_effective_scale.max(0.05)) * 100.0
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let gallery_min_pct = ((GALLERY_MIN_ZOOM_PT / GALLERY_DEFAULT_ZOOM_PT) * 100.0).ceil() as u32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let gallery_max_pct = ((GALLERY_MAX_ZOOM_PT / GALLERY_DEFAULT_ZOOM_PT) * 100.0).floor() as u32;
        let zoom_rows: Vec<(Option<u32>, String, String)> = ZOOM_PRESET_PERCENTS
            .iter()
            .copied()
            .filter(|&pct| !gallery_open || (pct >= gallery_min_pct && pct <= gallery_max_pct))
            .map(|pct| (Some(pct), format!("status.zoom.menu.{pct}"), format!("{pct}%")))
            .collect();
        let mut entries: Vec<ActionMenuEntry<'_>> = Vec::with_capacity(zoom_rows.len() + 2);
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("status.zoom.menu.fit", tr_or_fallback(&app.locale, "status.zoom.fit", "Fit"))
                .command_id((!gallery_open).then_some("ui.zoom.fitSheet"))
                .icon(Some(ActionMenuIcon::Check(data.fit_zoom_active && !gallery_open)))
                .selected(data.fit_zoom_active && !gallery_open),
        ));
        entries.push(ActionMenuEntry::Separator);
        for (_, wid, lbl) in &zoom_rows {
            let pct_match =
                (!data.fit_zoom_active || gallery_open) && lbl.trim_end_matches('%').parse::<f64>().is_ok_and(|p| (current_pct - p).abs() < 1.0);
            entries.push(ActionMenuEntry::Item(ActionMenuItem::menu_item(wid, lbl).icon(Some(ActionMenuIcon::Check(pct_match))).selected(pct_match)));
        }
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique("egui_shell.footer.zoom_menu"),
                "popup.status.zoom_menu",
                "Zoom",
                ActionMenuAnchor::TriggerAbove(anchor),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry {
            if hit == 0 {
                emit_fit_zoom_toggle(app, views, gallery_open, false, data.focused_secondary, intents);
            } else if let Some((Some(pct), ..)) = hit.checked_sub(2).and_then(|idx| zoom_rows.get(idx)) {
                if gallery_open {
                    views.center_stage.gallery_zoom_pt =
                        (GALLERY_DEFAULT_ZOOM_PT * (*pct as f32 / 100.0)).clamp_or_lo(GALLERY_MIN_ZOOM_PT, GALLERY_MAX_ZOOM_PT);
                } else {
                    intents.push(UiIntent::SetCanvasZoom { zoom: (f64::from(*pct) / 100.0).clamp_or_lo(0.1, 8.0) });
                }
            }
            views.status_footer.zoom_menu_open = false;
        } else if out.dismissed {
            views.status_footer.zoom_menu_open = false;
        }
    } else {
        views.status_footer.zoom_menu_open = false;
    }

    if views.status_footer.stats_popover_open
        && let Some(anchor) = anchors.stats
        && let Some(stats) = data.active_stats
    {
        let (_, dismissed) = show_stats_popover(ui.ctx(), tokens, anchor, stats);
        if dismissed {
            views.status_footer.stats_popover_open = false;
        }
    } else {
        views.status_footer.stats_popover_open = false;
    }
}

/// Render the `26 pt` bottom Status & Telemetry Footer.
pub fn render_status_footer(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    ctx_in: StatusFooterContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> StatusFooterFrameReport {
    let mut report = StatusFooterFrameReport::default();
    if ctx_in.layout.status_bar_h_pt <= 0.5 {
        return report;
    }

    let doc = app.document();
    if let Some(sid) = ctx_in.focused_sheet_id {
        views.record_kind_mru(doc, sid);
    }

    let gallery_open = app.nav.gallery.open;
    let is_welcome = (app.nav.welcome.open || views.launcher_open || ctx_in.focused_sheet_id.is_none()) && !gallery_open;
    let active_section = ctx_in.focused_sheet_id.and_then(|sid| doc.sheet_section(sid));
    let is_graph_or_layout = !gallery_open && !is_welcome && matches!(active_section, Some(SheetSection::Graphs | SheetSection::Layouts));
    let show_zoom = gallery_open || is_graph_or_layout;
    let show_rulers = is_graph_or_layout;
    let has_quick_stats = !gallery_open
        && !is_welcome
        && ctx_in
            .focused_sheet_id
            .is_some_and(|sid| doc.data_sheet(sid).is_some() || doc.result_sheet(sid).is_some_and(|r| r.analyzable_data.is_some()));
    let has_link = !gallery_open && summarize_sheet_links(app, ctx_in.focused_sheet_id, ctx_in.tokens).is_some();

    report.zoom_controls_visible = show_zoom;
    report.rulers_toggle_visible = show_rulers;

    let footer_frame = egui::Frame::NONE.fill(ctx_in.tokens.surface_backdrop).inner_margin(egui::Margin::symmetric(6, 1));

    let resp = egui::Panel::bottom("egui_shell.status_footer")
        .exact_size(ctx_in.layout.status_bar_h_pt.max(26.0))
        .frame(footer_frame)
        .show(ui, |ui| {
            let seam_y = ui.max_rect().top();
            let seam_left = ui.max_rect().left() - 6.0;
            let seam_right = ui.max_rect().right() + 6.0;
            super::ui_kit::paint_hline_snapped(
                ui.painter(),
                seam_left,
                seam_right,
                seam_y,
                Stroke::new(ctx_in.tokens.metrics.stroke_thin_pt, ctx_in.tokens.divider),
            );
            let total_w = ui.available_width().max(80.0);
            let s = footer_ui_scale(ctx_in.tokens);
            let eff_w = (total_w / s).max(80.0);
            let kind_buttons_eff_w = measure_kind_buttons_eff_w(ui, ctx_in.tokens);
            let preview_label_eff_w = measure_preview_label_eff_w(ui, ctx_in.tokens, app.preview_filter);
            let collapse_inputs = FooterCollapseInputs {
                eff_w,
                show_rulers,
                show_zoom,
                has_quick_stats,
                has_link,
                is_graph_or_layout,
                kind_buttons_eff_w,
                preview_label_eff_w,
            };
            let collapse = solve_footer_collapse_state(&collapse_inputs);
            let extra_eff_w = (eff_w - required_footer_eff_w(collapse, &collapse_inputs)).max(0.0);
            report.collapse_state = collapse;
            report.section_pills_shown = !collapse.collapse_kind_buttons;

            let focused_secondary = app.split.enabled && views.center_stage.focused_split_pane == super::center_stage::SplitPaneSlot::Secondary;
            let fit_zoom_active = super::canvas_view::focused_canvas_view(app, views).fit_zoom_active;
            let trailing_flags = FooterTrailingFlags { collapse, gallery_open, show_zoom, show_rulers, fit_zoom_active, focused_secondary };
            let right_budget = trailing_controls_budget_pt(ctx_in.tokens, trailing_flags, app.preview_filter, preview_label_eff_w);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0 * s;
                let mut anchors = FooterAnchors::default();

                let (kind_menu_anchor, sheet_anchor, link_summary) =
                    render_footer_navigation_cluster(ui, app, views, ctx_in, FooterNavLayout { collapse, extra_eff_w }, meta, intents);
                anchors.kind_menu = kind_menu_anchor;
                anchors.sheet = sheet_anchor;

                if let Some(ref link_info) = link_summary {
                    report.link_indicator_shown = true;
                    let chip_accent = non_blue_text_color(link_info.accent, ctx_in.tokens);
                    let link_max_w = if collapse.ultra_narrow {
                        24.0
                    } else if collapse.truncate_sheet_selector {
                        72.0
                    } else if collapse.collapse_kind_buttons {
                        104.0
                    } else {
                        (134.0 + extra_eff_w * 0.45).min(210.0)
                    };
                    let link_lbl = if collapse.ultra_narrow { "" } else { link_info.badge_text.as_str() };
                    let link_resp = draw_footer_chip(
                        ui,
                        ctx_in.tokens,
                        FooterChipSpec {
                            label: link_lbl,
                            icon: Some(if link_info.broken { IconId::LinkBreak } else { IconId::Link }),
                            a11y_label: collapse.ultra_narrow.then_some(link_info.badge_text.as_str()),
                            tooltip: &link_info.tooltip,
                            max_w: link_max_w,
                            min_w: if collapse.ultra_narrow { 24.0 } else { 36.0 },
                            monospace: false,
                            selected: views.status_footer.link_popover_open,
                            enabled: ctx_in.enabled,
                            accent_override: chip_accent,
                            widget_id: "status.link_indicator",
                            role: "button",
                            command_id: None,
                            disabled_reason: None,
                        },
                        meta,
                    );
                    anchors.link = Some(link_resp.rect);
                    if link_resp.clicked() {
                        let next = !views.status_footer.link_popover_open;
                        close_all_footer_popovers(&mut views.status_footer);
                        views.status_footer.link_popover_open = next;
                    }
                }

                if !app.import_warnings.warnings.is_empty() && ui.available_width() > right_budget + 80.0 * s {
                    let count = app.import_warnings.warnings.len();
                    let pill_word = app.tr("import.warnings.status_pill");
                    let pill_label = format!("{count} {pill_word}");
                    let pill_tip = if app.import_warnings.source_label.is_empty() {
                        app.tr("import.warnings.title").to_owned()
                    } else {
                        format!("{}: {}", app.tr("import.warnings.title"), app.import_warnings.source_label)
                    };
                    let warn_resp = draw_footer_chip(
                        ui,
                        ctx_in.tokens,
                        FooterChipSpec {
                            label: &pill_label,
                            icon: Some(IconId::WarningTriangle),
                            a11y_label: None,
                            tooltip: &pill_tip,
                            max_w: if collapse.truncate_sheet_selector { 82.0 } else { 132.0 },
                            min_w: 44.0,
                            monospace: false,
                            selected: app.canvas_dialogs.active_dialog == crate::dialogs_canvas::ActiveDialog::ImportWarnings,
                            enabled: ctx_in.enabled,
                            accent_override: Some(ctx_in.tokens.warning),
                            widget_id: "status.import_warnings",
                            role: "button",
                            command_id: Some("ui.import.warnings.open"),
                            disabled_reason: None,
                        },
                        meta,
                    );
                    if warn_resp.clicked() {
                        if app.canvas_dialogs.active_dialog == crate::dialogs_canvas::ActiveDialog::ImportWarnings {
                            intents.push(UiIntent::CloseAllModals);
                        } else {
                            intents.push_ui("ui.import.warnings.open", serde_json::json!({}));
                        }
                    }
                }

                if !app.host_draws_status_toast
                    && let Some(warning) = app.canvas_dialogs.figure_export_warning.as_deref()
                    && ui.available_width() > right_budget + 80.0 * s
                {
                    // Figure-export warnings (`GAP-06-02`): the web build has no host toast, so the
                    // shared shell shows them here; clicking the chip dismisses it (`R0.36`).
                    let remaining_w = ((ui.available_width() - right_budget - 8.0 * s) / s.max(0.5)).max(44.0);
                    let warn_resp = draw_footer_chip(
                        ui,
                        ctx_in.tokens,
                        FooterChipSpec {
                            label: warning,
                            icon: Some(IconId::WarningTriangle),
                            a11y_label: None,
                            tooltip: warning,
                            max_w: remaining_w.min(if collapse.truncate_sheet_selector { 120.0 } else { 260.0 }),
                            min_w: 44.0,
                            monospace: false,
                            selected: false,
                            enabled: ctx_in.enabled,
                            accent_override: Some(ctx_in.tokens.warning),
                            widget_id: "status.figure_export_warning",
                            role: "button",
                            command_id: None,
                            disabled_reason: None,
                        },
                        meta,
                    );
                    if warn_resp.clicked() {
                        intents.push(UiIntent::DismissFigureExportWarning);
                    }
                    warn_resp.context_menu(|menu| {
                        let copy_msg_lbl = tr(ctx_in.tokens.locale, "status.copy_message");
                        if menu.button(copy_msg_lbl).clicked() {
                            menu.ctx().copy_text(warning.to_owned());
                            menu.close();
                        }
                        if menu.button(tr(ctx_in.tokens.locale, "results.banner.dismiss")).clicked() {
                            intents.push(UiIntent::DismissFigureExportWarning);
                            menu.close();
                        }
                    });
                }

                if !app.host_draws_status_toast
                    && !views.launcher_open
                    && app.document().total_sheet_count() > 0
                    && let Some(banner) = app.canvas_dialogs.status_banner.as_deref()
                    && ui.available_width() > right_budget + 80.0 * s
                {
                    // Surface batch/export errors and non-Welcome-hub status notices in the shared
                    // shell footer; clicking the chip dismisses it (`R0.36`, `R10.48`).
                    let banner_tooltip = match app.canvas_dialogs.status_banner_remediation.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                        Some(rem) => std::borrow::Cow::Owned(format!("{banner}\n{rem}")),
                        None => std::borrow::Cow::Borrowed(banner),
                    };
                    let remaining_w = ((ui.available_width() - right_budget - 8.0 * s) / s.max(0.5)).max(44.0);
                    let banner_resp = draw_footer_chip(
                        ui,
                        ctx_in.tokens,
                        FooterChipSpec {
                            label: banner,
                            icon: Some(IconId::XCircle),
                            a11y_label: None,
                            tooltip: &banner_tooltip,
                            max_w: remaining_w.min(if collapse.truncate_sheet_selector { 120.0 } else { 260.0 }),
                            min_w: 44.0,
                            monospace: false,
                            selected: false,
                            enabled: ctx_in.enabled,
                            accent_override: Some(ctx_in.tokens.error),
                            widget_id: "status.banner_notice",
                            role: "button",
                            command_id: None,
                            disabled_reason: None,
                        },
                        meta,
                    );
                    if banner_resp.clicked() {
                        intents.push(UiIntent::DismissStatusBanner);
                    }
                    let copy_payload = banner_tooltip.into_owned();
                    banner_resp.context_menu(|menu| {
                        let copy_msg_lbl = tr(ctx_in.tokens.locale, "status.copy_message");
                        if menu.button(copy_msg_lbl).clicked() {
                            menu.ctx().copy_text(copy_payload.clone());
                            menu.close();
                        }
                        if menu.button(tr(ctx_in.tokens.locale, "results.banner.dismiss")).clicked() {
                            intents.push(UiIntent::DismissStatusBanner);
                            menu.close();
                        }
                    });
                    if ui.available_width() > right_budget + 32.0 * s {
                        let copy_tip = tr(ctx_in.tokens.locale, "status.copy_message");
                        let copy_resp = draw_footer_chip(
                            ui,
                            ctx_in.tokens,
                            FooterChipSpec {
                                label: "",
                                icon: Some(IconId::Copy),
                                a11y_label: Some(copy_tip),
                                tooltip: copy_tip,
                                max_w: 26.0,
                                min_w: 24.0,
                                monospace: false,
                                selected: false,
                                enabled: ctx_in.enabled,
                                accent_override: Some(ctx_in.tokens.error),
                                widget_id: "status.banner_notice.copy",
                                role: "button",
                                command_id: None,
                                disabled_reason: None,
                            },
                            meta,
                        );
                        if copy_resp.clicked() {
                            ui.ctx().copy_text(copy_payload);
                        }
                    }
                }

                let summary_max_slot = if collapse.truncate_sheet_selector { 260.0 } else { 420.0 } * s;
                let avail_for_summary = ui.available_width() - right_budget;
                let (stats_anchor, active_stats) = if avail_for_summary >= 24.0 * s {
                    let center_budget = avail_for_summary.min(summary_max_slot);
                    render_footer_center_readout(
                        ui,
                        app,
                        views,
                        ctx_in,
                        FooterCenterSpec { budget: center_budget, verbosity: collapse.quick_stats },
                        meta,
                        &mut report,
                    )
                } else {
                    (None, None)
                };
                anchors.stats = stats_anchor;

                let (preview_anchor, zoom_anchor) = render_footer_trailing_controls(ui, app, views, ctx_in, trailing_flags, meta, intents);
                anchors.preview_filter = preview_anchor;
                anchors.zoom_menu = zoom_anchor;

                if !ctx_in.enabled {
                    close_all_footer_popovers(&mut views.status_footer);
                } else {
                    render_footer_popovers(
                        ui,
                        app,
                        views,
                        FooterPopoverData {
                            tokens: ctx_in.tokens,
                            anchors: &anchors,
                            focused_sheet_id: ctx_in.focused_sheet_id,
                            link_summary: link_summary.as_ref(),
                            active_stats: active_stats.as_ref(),
                            gallery_open,
                            fit_zoom_active,
                            focused_secondary,
                        },
                        meta,
                        intents,
                    );
                }
            });
        })
        .response
        .rect;

    report.footer_rect_pt = Some(resp);
    report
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
}
