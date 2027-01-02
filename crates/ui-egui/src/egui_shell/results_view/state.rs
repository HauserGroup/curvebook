//! State, layout cache, and visible-row models for the results viewer.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use curvebook_doc::{PValueFormat, ResultCell, ResultSheet, ResultTab, ResultTabKind, SheetId};
use curvebook_math::SafeClamp;
use egui::{Pos2, Rect};

use crate::egui_shell::sheet_find_bar::ResultFindMatchKind;

/// Semantic classification of a [`ResultTab`] per `gui-layout-spec.md` §8.10.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResultTabCategory {
    InferentialReport,
    PlotReadyMatrix,
}

impl ResultTabCategory {
    /// Classify `kind` into an inferential narrative/summary report vs a plot-ready derived matrix.
    #[must_use]
    pub const fn for_kind(kind: ResultTabKind) -> Self {
        match kind {
            ResultTabKind::Residuals
            | ResultTabKind::CurveCoordinates
            | ResultTabKind::InterpolatedUnknowns
            | ResultTabKind::NumberAtRisk
            | ResultTabKind::CovarianceMatrix
            | ResultTabKind::NormalQq
            | ResultTabKind::BaselineSurvival
            | ResultTabKind::LogMinusLog => Self::PlotReadyMatrix,
            ResultTabKind::MainSummary
            | ResultTabKind::AnovaTable
            | ResultTabKind::MultipleComparisons
            | ResultTabKind::ParametersAndConfidenceIntervals
            | ResultTabKind::ModelComparison
            | ResultTabKind::DescriptiveSummary
            | ResultTabKind::Diagnostics => Self::InferentialReport,
        }
    }

    /// Classify a concrete [`ResultTab`] using both its [`ResultTabKind`] and producer tab semantics
    /// (for example PCA component loadings, which are a plot-ready matrix per `gui-layout-spec.md`).
    #[must_use]
    pub fn for_tab(tab: &curvebook_doc::ResultTab) -> Self {
        if tab.id == "pca-loadings" {
            return Self::PlotReadyMatrix;
        }
        Self::for_kind(tab.kind)
    }

    /// Concise badge label surfaced on the tab sub-header.
    #[must_use]
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::InferentialReport => "Inferential Report",
            Self::PlotReadyMatrix => "Plot-Ready Matrix",
        }
    }
}

/// Optional find-in-sheet highlight overlay painted on matching cells in the active `ResultSheet` tab (`R15`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResultsFindHighlight {
    pub tab_idx: usize,
    pub active_header: Option<usize>,
    pub matching_headers: BTreeSet<usize>,
    pub active_row_label: Option<usize>,
    pub matching_row_labels: BTreeSet<usize>,
    pub active_match: Option<(usize, usize)>,
    pub matching_cells: BTreeSet<(usize, usize)>,
}

/// Cached null-model comparison readout for `R20.6`'s `Compare vs. Horizontal Line` banner action.
#[derive(Debug, Clone, PartialEq)]
pub struct HorizontalLineReadout {
    pub sheet_id: SheetId,
    pub mutation_seq: u64,
    pub title: String,
    pub overall_summary: String,
    pub detail_lines: Vec<String>,
    pub error_message: Option<String>,
}

/// Cached CI-first per-column geometry for [`render_result_tab_table`].
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub struct CachedResultTableLayout {
    pub sheet_id: SheetId,
    pub tab_idx: usize,
    pub mutation_seq: u64,
    pub row_count: usize,
    pub col_count: usize,
    pub avail_w_q: i32,
    pub vis_bucket: usize,
    pub font_size_q: i32,
    pub p_fmt: PValueFormat,
    pub sig_figs: Option<u8>,
    pub locale: String,
    pub decimal_separator: char,
    pub manual_col_widths_rev: u64,
    pub row_stub_w: f32,
    pub col_widths: Vec<f32>,
    pub col_x_offsets: Vec<f32>,
    pub total_w: f32,
    pub natural_table_width_pt: f32,
    pub preferred_table_width_pt: f32,
}

/// High-water observed numeric/CI column widths for a specific `(sheet, tab, formatting)` tuple (`R27.5`).
///
/// Cleared automatically whenever mutation sequence, locale, p-value format, significant figures,
/// or numeral font size changes so columns shrink back when formatting becomes narrower.
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedNumericColWidths {
    pub sheet_id: SheetId,
    pub tab_idx: usize,
    pub mutation_seq: u64,
    pub row_count: usize,
    pub col_count: usize,
    pub font_size_q: i32,
    pub p_fmt: PValueFormat,
    pub sig_figs: Option<u8>,
    pub locale: String,
    pub decimal_separator: char,
    pub col_floors: Vec<f32>,
}

/// Discontiguous multi-cell selection `(sheet_id, tab_idx, set of (raw_row, col))` toggled via `Cmd/Ctrl+Click`.
pub type DiscontiguousResultCells = (SheetId, usize, BTreeSet<(usize, usize)>);

#[doc(hidden)]
pub type ScopedExcludedCountsCache = Option<(u64, BTreeMap<SheetId, (usize, usize)>)>;

/// Persistent `egui_shell` state for the multi-tab `ResultSheet` viewer (`R15.3`, `R13.4`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResultsViewEguiState {
    pub scroll_offset_y: f32,
    pub scroll_offset_x: f32,
    pub hovered_row: Option<usize>,
    pub selection_anchor: Option<(SheetId, usize, usize, usize)>,
    pub selected_cell: Option<(SheetId, usize, usize, usize)>,
    /// Discontiguous multi-cell selection `(sheet_id, tab_idx, set of (raw_row, col))` toggled via `Cmd/Ctrl+Click`.
    pub discontiguous_cells: Option<DiscontiguousResultCells>,
    pub dragging_selection: bool,
    pub context_menu: Option<(SheetId, usize, Pos2)>,
    pub collapsed_sections: BTreeSet<String>,
    /// Monotonic revision bumped whenever `collapsed_sections` is toggled through the table UI (`CB-327`).
    #[doc(hidden)]
    pub collapsed_sections_rev: u64,
    pub tab_strip_scroll_x: f32,
    pub tab_overflow_open: bool,
    /// Last `(sheet_id, active_tab_index, quantized_view_width)` scrolled into view in the horizontal tab strip.
    #[doc(hidden)]
    pub last_scrolled_tab: Option<(SheetId, usize, u32)>,
    /// Bounded retry counter for converging `ScrollArea` horizontal offset on stale first-frame content size (`V9.4`).
    #[doc(hidden)]
    pub tab_strip_scroll_retries: u8,
    pub active_find_matches: Option<Arc<ResultsFindHighlight>>,
    pub pending_scroll_to_match: Option<(SheetId, usize, ResultFindMatchKind, usize, usize)>,
    /// Per-sheet active tab index so split-pane secondary `ResultSheet` views switch tabs independently.
    pub per_sheet_active_tab: BTreeMap<SheetId, usize>,
    /// Last `(sheet_id, tab_index)` observed from `app.canvas_dialogs.result_view.active_tab_index` on the primary sheet.
    pub last_synced_primary_tab: Option<(SheetId, usize)>,
    /// Set when programmatic selection changes (e.g. Find navigation) must be mirrored via `SyncResultSelection`.
    pub selection_sync_needed: bool,
    /// Latest natural table content width (`row_stub + sum(natural_col_widths)`) for `R20.13` split auto-sizing.
    pub last_natural_table_width_pt: f32,
    /// Cached `(mutation_seq, result_id -> (scoped_excluded, whole_source_excluded))` (`CB-1179`).
    #[doc(hidden)]
    pub scoped_excluded_counts_cache: ScopedExcludedCountsCache,
    /// `(sheet_id, tab_id)` pairs whose long footnote lists have been expanded (`CB-1228`).
    pub expanded_footnotes: BTreeSet<(SheetId, String)>,
    /// Per-(sheet, tab) natural table content widths in logical points.
    pub natural_table_widths: BTreeMap<(SheetId, usize), f32>,
    /// Sheet whose `Compare vs. Horizontal Line` null-model comparison readout popover is open.
    pub compare_horizontal_open_sheet: Option<SheetId>,
    /// Cached null-model comparison summary & per-dataset diagnostics.
    pub compare_horizontal_cached: Option<HorizontalLineReadout>,
    /// Sheet whose standalone nonlinear banner `Why?` popover is open.
    pub standalone_banner_why_open: Option<SheetId>,
    /// `(sheet_id, message_key)` pairs dismissed while running standalone `render_results_view_for_sheet`.
    pub standalone_dismissed_banners: BTreeSet<(SheetId, String)>,
    /// Sheet whose multi-source `View source data` chooser popup is open (`R10.41`).
    pub source_picker_open_sheet: Option<SheetId>,
    /// Sheet whose multi-graph `View graph` chooser popup is open (`R10.41`).
    pub graph_picker_open_sheet: Option<SheetId>,
    /// Sheet whose multi-graph `Add Brackets to Graph` chooser popup is open (`R10.51`).
    pub brackets_picker_open_sheet: Option<SheetId>,
    /// Deferred horizontal match scroll target until column x-offsets are resolved.
    #[doc(hidden)]
    pub pending_scroll_to_match_col: Option<(SheetId, usize, ResultFindMatchKind, usize)>,
    /// Keyboard-accessible full-value readout bar open for the focused cell (`R27.5`).
    pub full_value_reveal_open: bool,
    /// High-water observed numeric/CI column widths from scrolled-into-view rows (`R27.5`).
    #[doc(hidden)]
    pub observed_numeric_widths: Option<ObservedNumericColWidths>,
    /// Per-`(sheet_id, tab_idx, col_idx)` manual column width overrides in logical points.
    pub manual_col_widths: BTreeMap<(SheetId, usize, usize), f32>,
    /// Per-`(sheet_id, tab_idx)` manual row-stub column width overrides in logical points.
    pub manual_row_stub_widths: BTreeMap<(SheetId, usize), f32>,
    /// Monotonic revision bumped whenever manual column widths change, for `CachedResultTableLayout` invalidation.
    #[doc(hidden)]
    pub manual_col_widths_rev: u64,
    /// Last `(sheet_id, active_tab_index)` rendered, used to dismiss stale Results term popovers on switch.
    #[doc(hidden)]
    pub last_rendered_sheet_tab: Option<(SheetId, usize)>,
}

impl ResultsViewEguiState {
    /// Resolve the active tab index for `sheet_id` using per-sheet state when present.
    #[must_use]
    pub fn active_tab_for_sheet(&self, sheet_id: &SheetId, tab_count: usize, fallback_tab_index: usize) -> usize {
        if tab_count == 0 {
            return 0;
        }
        self.per_sheet_active_tab.get(sheet_id).copied().unwrap_or(fallback_tab_index).min(tab_count - 1)
    }

    /// Cached natural table width (`row_stub + sum(natural_col_widths)`) in logical points when available.
    #[must_use]
    pub fn natural_table_width_for_sheet(&self, sheet_id: &SheetId, tab_idx: usize) -> Option<f32> {
        self.natural_table_widths.get(&(sheet_id.clone(), tab_idx)).copied()
    }

    /// Request scrolling the results table to `(tab_idx, kind, row_idx, col_idx)` and selecting data cells.
    pub fn scroll_to_match(&mut self, sheet_id: SheetId, tab_idx: usize, kind: ResultFindMatchKind, row_idx: usize, col_idx: usize) {
        self.per_sheet_active_tab.insert(sheet_id.clone(), tab_idx);
        if kind == ResultFindMatchKind::DataCell {
            self.discontiguous_cells = None;
            self.selection_anchor = Some((sheet_id.clone(), tab_idx, row_idx, col_idx));
            self.selected_cell = Some((sheet_id.clone(), tab_idx, row_idx, col_idx));
            self.selection_sync_needed = true;
        }
        self.pending_scroll_to_match = Some((sheet_id.clone(), tab_idx, kind, row_idx, col_idx));
        self.pending_scroll_to_match_col = Some((sheet_id, tab_idx, kind, col_idx));
    }

    /// Active discontiguous cell set when bound to `(sheet_id, tab_idx)` and non-empty.
    #[must_use]
    pub fn discontiguous_cells_for(&self, sheet_id: &SheetId, tab_idx: usize) -> Option<&BTreeSet<(usize, usize)>> {
        self.discontiguous_cells.as_ref().filter(|(sid, t, cells)| sid == sheet_id && *t == tab_idx && !cells.is_empty()).map(|(_, _, cells)| cells)
    }

    /// Returns `true` if `(row, col)` is selected in `(sheet_id, tab_idx)` via either discontiguous or contiguous selection.
    #[must_use]
    pub fn is_cell_selected(&self, sheet_id: &SheetId, tab_idx: usize, row: usize, col: usize) -> bool {
        if let Some(cells) = self.discontiguous_cells_for(sheet_id, tab_idx) {
            return cells.contains(&(row, col));
        }
        self.selected_range(sheet_id, tab_idx).is_some_and(|(r0, r1, c0, c1)| row >= r0 && row <= r1 && col >= c0 && col <= c1)
    }

    /// Toggle a single cell `(row, col)` in the discontiguous multi-selection for `(sheet_id, tab_idx)`.
    pub fn toggle_discontiguous_cell(&mut self, sheet_id: &SheetId, tab_idx: usize, row: usize, col: usize, visible_rows: &ResultVisibleRows) {
        let mut cells = self.take_or_seed_discontiguous_cells(sheet_id, tab_idx, visible_rows);
        if !cells.remove(&(row, col)) {
            cells.insert((row, col));
        }
        if cells.is_empty() {
            self.discontiguous_cells = None;
            self.selection_anchor = None;
            self.selected_cell = None;
        } else {
            self.selection_anchor = Some((sheet_id.clone(), tab_idx, row, col));
            self.selected_cell = Some((sheet_id.clone(), tab_idx, row, col));
            self.discontiguous_cells = Some((sheet_id.clone(), tab_idx, cells));
        }
    }

    /// Toggle all visible data rows in `col` within the discontiguous multi-selection for `(sheet_id, tab_idx)`.
    pub fn toggle_discontiguous_column(&mut self, sheet_id: &SheetId, tab_idx: usize, col: usize, visible_rows: &ResultVisibleRows) {
        let mut cells = self.take_or_seed_discontiguous_cells(sheet_id, tab_idx, visible_rows);
        let col_rows: Vec<usize> = visible_rows.rows().iter().filter(|vr| !vr.is_section).map(|vr| vr.raw_row).collect();
        let all_selected = !col_rows.is_empty() && col_rows.iter().all(|&r| cells.contains(&(r, col)));
        if all_selected {
            for r in &col_rows {
                cells.remove(&(*r, col));
            }
        } else {
            for r in &col_rows {
                cells.insert((*r, col));
            }
        }
        if cells.is_empty() {
            self.discontiguous_cells = None;
            self.selection_anchor = None;
            self.selected_cell = None;
        } else {
            if let (Some(&r0), Some(&r1)) = (col_rows.first(), col_rows.last()) {
                self.selection_anchor = Some((sheet_id.clone(), tab_idx, r0, col));
                self.selected_cell = Some((sheet_id.clone(), tab_idx, r1, col));
            }
            self.discontiguous_cells = Some((sheet_id.clone(), tab_idx, cells));
        }
    }

    fn take_or_seed_discontiguous_cells(&mut self, sheet_id: &SheetId, tab_idx: usize, visible_rows: &ResultVisibleRows) -> BTreeSet<(usize, usize)> {
        if let Some((sid, t, cells)) = self.discontiguous_cells.take()
            && sid == *sheet_id
            && t == tab_idx
        {
            return cells;
        }
        let mut seeded = BTreeSet::new();
        if let Some((r0, r1, c0, c1)) = self.selected_range(sheet_id, tab_idx) {
            for vr in visible_rows.rows() {
                if !vr.is_section && vr.raw_row >= r0 && vr.raw_row <= r1 {
                    for c in c0..=c1 {
                        seeded.insert((vr.raw_row, c));
                    }
                }
            }
        }
        seeded
    }

    /// Set a manual width override for data column `col_idx` in `(sheet_id, tab_idx)`.
    pub fn set_manual_col_width(&mut self, sheet_id: &SheetId, tab_idx: usize, col_idx: usize, width_pt: f32) {
        self.manual_col_widths.insert((sheet_id.clone(), tab_idx, col_idx), width_pt.clamp_or_lo(48.0, 600.0));
        self.manual_col_widths_rev = self.manual_col_widths_rev.wrapping_add(1);
    }

    /// Clear a manual width override for data column `col_idx` in `(sheet_id, tab_idx)` (auto-fit).
    pub fn clear_manual_col_width(&mut self, sheet_id: &SheetId, tab_idx: usize, col_idx: usize) {
        if self.manual_col_widths.remove(&(sheet_id.clone(), tab_idx, col_idx)).is_some() {
            self.manual_col_widths_rev = self.manual_col_widths_rev.wrapping_add(1);
        }
    }

    /// Set a manual width override for the row-stub column in `(sheet_id, tab_idx)`.
    pub fn set_manual_row_stub_width(&mut self, sheet_id: &SheetId, tab_idx: usize, width_pt: f32) {
        self.manual_row_stub_widths.insert((sheet_id.clone(), tab_idx), width_pt.clamp_or_lo(60.0, 600.0));
        self.manual_col_widths_rev = self.manual_col_widths_rev.wrapping_add(1);
    }

    /// Clear a manual width override for the row-stub column in `(sheet_id, tab_idx)` (auto-fit).
    pub fn clear_manual_row_stub_width(&mut self, sheet_id: &SheetId, tab_idx: usize) {
        if self.manual_row_stub_widths.remove(&(sheet_id.clone(), tab_idx)).is_some() {
            self.manual_col_widths_rev = self.manual_col_widths_rev.wrapping_add(1);
        }
    }

    /// Active rectangular selection `(min_row, max_row, min_col, max_col)` when bound to `(sheet_id, tab_idx)`.
    #[must_use]
    pub fn selected_range(&self, sheet_id: &SheetId, tab_idx: usize) -> Option<(usize, usize, usize, usize)> {
        let (sid_f, t_f, rf, cf) = self.selected_cell.as_ref()?;
        if sid_f != sheet_id || *t_f != tab_idx {
            return None;
        }
        let (ra, ca) = self
            .selection_anchor
            .as_ref()
            .filter(|(sid_a, t_a, _, _)| sid_a == sheet_id && *t_a == tab_idx)
            .map_or((*rf, *cf), |(_, _, ra, ca)| (*ra, *ca));
        Some((ra.min(*rf), ra.max(*rf), ca.min(*cf), ca.max(*cf)))
    }
}

/// Per-frame region & active-tab report returned by [`super::render_results_view`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResultsViewFrameReport {
    pub header_rect_pt: Option<Rect>,
    pub body_rect_pt: Option<Rect>,
    pub card_rect_pt: Option<Rect>,
    pub scrollbar_rect_pt: Option<Rect>,
    pub active_tab_index: usize,
    pub active_tab_category: Option<ResultTabCategory>,
    pub has_ambiguity_callout: bool,
    pub natural_table_width_pt: f32,
}

/// One visible row in a [`ResultTab`] after collapsed-section filtering (`R10.56`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibleResultRow {
    /// Raw index into `tab.rows` and `tab.row_labels`.
    pub raw_row: usize,
    /// `true` when this row is a collapsible section header (non-empty label and all empty cells).
    pub is_section: bool,
}

/// Unified visible-row mapping for a [`ResultTab`] honouring `collapsed_sections` (`R10.56`).
///
/// Serves as the single source of truth for table rendering, Find scrolling, keyboard navigation,
/// AccessKit row indices, and visible-row range copy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResultVisibleRows {
    rows: Vec<VisibleResultRow>,
    num_cols: usize,
}

impl ResultVisibleRows {
    /// Return `true` if `raw_row` is a collapsible section header (non-empty row label and all empty cells).
    #[must_use]
    pub fn is_section_row(tab: &ResultTab, raw_row: usize) -> bool {
        let Some(cells) = tab.rows.get(raw_row) else {
            return false;
        };
        let lbl = tab.row_labels.get(raw_row).map_or("", String::as_str);
        !lbl.is_empty() && cells.iter().all(|c| matches!(c, ResultCell::Empty))
    }

    /// Canonical collapse-state key for a section header at `raw_row`.
    #[must_use]
    pub fn section_key(sheet_id: &SheetId, tab: &ResultTab, raw_row: usize) -> String {
        format!("{}:{}:{raw_row}", sheet_id.as_str(), tab.id)
    }

    /// Build the ordered visible-row mapping for `(sheet_id, tab)` honouring `collapsed_sections`.
    #[must_use]
    pub fn build(sheet_id: &SheetId, tab: &ResultTab, collapsed_sections: &BTreeSet<String>) -> Self {
        let mut rows = Vec::with_capacity(tab.rows.len());
        let mut num_cols = tab.column_headers.len();
        let mut current_collapsed = false;
        for (raw_row, row_cells) in tab.rows.iter().enumerate() {
            num_cols = num_cols.max(row_cells.len());
            if Self::is_section_row(tab, raw_row) {
                current_collapsed = !collapsed_sections.is_empty() && collapsed_sections.contains(&Self::section_key(sheet_id, tab, raw_row));
                rows.push(VisibleResultRow { raw_row, is_section: true });
            } else if !current_collapsed {
                rows.push(VisibleResultRow { raw_row, is_section: false });
            }
        }
        Self { rows, num_cols }
    }

    /// Expand the section containing `target_row` (if collapsed) and return the updated visible-row mapping.
    pub fn expand_for_raw_row(sheet_id: &SheetId, tab: &ResultTab, target_row: usize, collapsed_sections: &mut BTreeSet<String>) -> Self {
        if !collapsed_sections.is_empty() && !tab.rows.is_empty() {
            let upper = target_row.min(tab.rows.len().saturating_sub(1));
            for r in (0..=upper).rev() {
                if Self::is_section_row(tab, r) {
                    collapsed_sections.remove(&Self::section_key(sheet_id, tab, r));
                    break;
                }
            }
        }
        Self::build(sheet_id, tab, collapsed_sections)
    }

    /// Cached maximum column count across headers and all rows in the tab (`CB-1179`).
    #[must_use]
    pub const fn num_cols(&self) -> usize {
        self.num_cols
    }

    /// Ordered slice of visible rows.
    #[must_use]
    pub fn rows(&self) -> &[VisibleResultRow] {
        &self.rows
    }

    /// Number of visible rows (including visible section headers).
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// `true` when there are no visible rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Look up the visible row at `vis_idx`.
    #[must_use]
    pub fn get(&self, vis_idx: usize) -> Option<VisibleResultRow> {
        self.rows.get(vis_idx).copied()
    }

    /// Map a raw `tab.rows` index to its visible row index, or `None` if hidden inside a collapsed section.
    #[must_use]
    pub fn visible_index_of_raw(&self, raw_row: usize) -> Option<usize> {
        self.rows.binary_search_by_key(&raw_row, |r| r.raw_row).ok()
    }

    /// First visible non-section data row as `(vis_idx, raw_row)`.
    #[must_use]
    pub fn first_data_row(&self) -> Option<(usize, usize)> {
        self.rows.iter().enumerate().find(|(_, r)| !r.is_section).map(|(vis, r)| (vis, r.raw_row))
    }

    /// Last visible non-section data row as `(vis_idx, raw_row)`.
    #[must_use]
    pub fn last_data_row(&self) -> Option<(usize, usize)> {
        self.rows.iter().enumerate().rev().find(|(_, r)| !r.is_section).map(|(vis, r)| (vis, r.raw_row))
    }

    /// Resolve the nearest visible data row for `raw_row` (returning itself if visible and non-section).
    #[must_use]
    pub fn nearest_data_row_for_raw(&self, raw_row: usize) -> Option<(usize, usize)> {
        let pos = self.rows.partition_point(|r| r.raw_row < raw_row);
        if let Some(r) = self.rows.get(pos)
            && !r.is_section
        {
            return Some((pos, r.raw_row));
        }
        self.nearest_data_row_from_vis(pos.min(self.rows.len().saturating_sub(1)), true)
    }

    /// Nearest visible data row starting at `vis_idx`, preferring `prefer_forward` direction first.
    #[must_use]
    pub fn nearest_data_row_from_vis(&self, vis_idx: usize, prefer_forward: bool) -> Option<(usize, usize)> {
        if self.rows.is_empty() {
            return None;
        }
        let clamped = vis_idx.min(self.rows.len() - 1);
        if !self.rows[clamped].is_section {
            return Some((clamped, self.rows[clamped].raw_row));
        }
        if prefer_forward {
            if let Some(found) = self.rows[clamped..].iter().enumerate().find(|(_, r)| !r.is_section).map(|(off, r)| (clamped + off, r.raw_row)) {
                return Some(found);
            }
            self.rows[..clamped].iter().enumerate().rev().find(|(_, r)| !r.is_section).map(|(i, r)| (i, r.raw_row))
        } else {
            if let Some(found) = self.rows[..=clamped].iter().enumerate().rev().find(|(_, r)| !r.is_section).map(|(i, r)| (i, r.raw_row)) {
                return Some(found);
            }
            self.rows[clamped..].iter().enumerate().find(|(_, r)| !r.is_section).map(|(off, r)| (clamped + off, r.raw_row))
        }
    }

    /// Next visible data row strictly after `from_vis`, or `None` if already at the last data row.
    #[must_use]
    pub fn next_data_row(&self, from_vis: usize) -> Option<(usize, usize)> {
        let start = from_vis.saturating_add(1);
        if start >= self.rows.len() {
            return None;
        }
        self.rows[start..].iter().enumerate().find(|(_, r)| !r.is_section).map(|(off, r)| (start + off, r.raw_row))
    }

    /// Previous visible data row strictly before `from_vis`, or `None` if already at the first data row.
    #[must_use]
    pub fn prev_data_row(&self, from_vis: usize) -> Option<(usize, usize)> {
        let end = from_vis.min(self.rows.len());
        self.rows[..end].iter().enumerate().rev().find(|(_, r)| !r.is_section).map(|(i, r)| (i, r.raw_row))
    }
}

/// Compute a fast deterministic FNV-1a fingerprint of `collapsed_sections` (`CB-327`).
/// Returns `0` in O(1) when empty so common uncollapsed result tabs pay zero loop work.
pub(super) fn collapsed_sections_fingerprint(collapsed_sections: &BTreeSet<String>) -> u64 {
    if collapsed_sections.is_empty() {
        return 0;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for key in collapsed_sections {
        for &b in key.as_bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Cached [`ResultVisibleRows`] stored in `egui::Context` temp data keyed by sheet, tab, mutation
/// sequence, row count, and collapsed-section state (`CB-327`).
#[derive(Debug, Clone)]
pub(super) struct CachedResultVisibleRows {
    pub(super) sheet_id: SheetId,
    pub(super) tab_idx: usize,
    pub(super) mutation_seq: u64,
    pub(super) tab_id: String,
    pub(super) row_count: usize,
    pub(super) collapsed_sections_rev: u64,
    pub(super) collapsed_count: usize,
    pub(super) collapsed_hash: u64,
    pub(super) visible_rows: Arc<ResultVisibleRows>,
}

impl CachedResultVisibleRows {
    pub(super) fn matches(
        &self,
        sheet_id: &SheetId,
        tab_idx: usize,
        mutation_seq: u64,
        tab: &ResultTab,
        state: &ResultsViewEguiState,
        collapsed_hash: u64,
    ) -> bool {
        self.sheet_id == *sheet_id
            && self.tab_idx == tab_idx
            && self.mutation_seq == mutation_seq
            && self.tab_id == tab.id
            && self.row_count == tab.rows.len()
            && self.collapsed_sections_rev == state.collapsed_sections_rev
            && self.collapsed_count == state.collapsed_sections.len()
            && self.collapsed_hash == collapsed_hash
    }
}

/// Options controlling how a results sheet renders inside a single or split pane.
#[derive(Debug, Clone, Copy)]
pub(in crate::egui_shell) struct ResultsViewOptions {
    pub enabled: bool,
    pub pane_focused: bool,
    pub suppress_nl_banner: bool,
}

/// Active result sheet + tab descriptor paired with [`crate::egui_shell::ShellRenderCtx`].
#[derive(Clone, Copy)]
pub(super) struct ResultTabTarget<'a> {
    pub(super) rs: &'a ResultSheet,
    pub(super) tab: &'a ResultTab,
    pub(super) tab_idx: usize,
    pub(super) enabled: bool,
    pub(super) is_survival_summary: bool,
}
