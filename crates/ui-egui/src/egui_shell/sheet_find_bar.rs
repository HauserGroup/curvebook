//! Non-blocking floating in-sheet Find bar and matching engine for `DataSheet` and `ResultSheet` (`R15`).
//!
//! Anchored top-right inside the active sheet viewport (`Order::Foreground`, `ZLayer::FloatingOverlay`)
//! with no backdrop scrim so users can continue inspecting or editing cells while navigating matches.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use curvebook_doc::{Cell, CellCoord, CellValue, DataSheet, ResultCell, ResultSheet, SheetId, TableArchetype, XColumnMode, default_column_label};
use curvebook_tools::GridCellCoord;
use egui::{CornerRadius, Id, Key, Modifiers, Order, Rect, RichText, Stroke, Ui, WidgetInfo, pos2, vec2};
use serde_json::json;

use crate::egui_shell::data_grid::{DataGridFindHighlight, format_cell_into_with_decimals};
use crate::egui_shell::results_view::{ResultsFindHighlight, format_result_cell_display_text_into};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::grid_view::data_set_subcolumn_count;
use crate::i18n::LocalePreset;
use crate::inspect::ZLayer;

/// Sentinel column index representing the pinned `X` (for `XY` tables) or `Time` (for `Survival`
/// tables) column in [`DataSheetFindMatch`] and [`crate::egui_shell::data_grid::DataGridScrollTarget`].
pub const X_OR_TIME_COL_SENTINEL: usize = usize::MAX;

/// Hard upper bound on collected find matches per sheet query (`CB-437`) to keep UI latency and
/// overlay memory bounded on dense 1M-row sheets.
pub const MAX_FIND_MATCHES: usize = 10_000;

/// Bounded, cheaply cloneable find result returned by cached find helpers (`CB-437`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundedFindMatches<T> {
    pub matches: Arc<[T]>,
    pub truncated: bool,
}

impl<T> Default for BoundedFindMatches<T> {
    fn default() -> Self {
        Self { matches: Arc::from([]), truncated: false }
    }
}

/// Cooperative per-frame cell budget for huge-sheet find scans (`CB-1174`).
/// Sheets with fewer cells than this complete synchronously on the first frame.
pub const FIND_INCREMENTAL_CELL_BUDGET: usize = 100_000;

struct CachedDataFindEntry {
    key: DataFindCacheKey,
    matches: Vec<DataSheetFindMatch>,
    truncated: bool,
    bounded: BoundedFindMatches<DataSheetFindMatch>,
    next_row: usize,
    titles_scanned: bool,
    complete: bool,
    highlight: Option<Arc<DataGridFindHighlight>>,
    highlight_active_idx: usize,
}

struct CachedResultFindEntry {
    key: ResultFindCacheKey,
    bounded: BoundedFindMatches<ResultSheetFindMatch>,
    highlight_tab_idx: usize,
    highlight_active_idx: usize,
    highlight: Option<Arc<ResultsFindHighlight>>,
}

thread_local! {
    static ACTIVE_FIND_LOCALE: RefCell<Option<(SheetId, LocalePreset)>> = const { RefCell::new(None) };
    static DATA_FIND_CACHE: RefCell<Option<CachedDataFindEntry>> = const { RefCell::new(None) };
    static RESULT_FIND_CACHE: RefCell<Option<CachedResultFindEntry>> = const { RefCell::new(None) };
}

/// Borrowed query parameters for cached data-sheet find + highlight lookup (`CB-1174`, `CB-1175`).
#[derive(Clone, Copy)]
pub(crate) struct DataFindRequest<'a> {
    pub(crate) mutation_seq: u64,
    pub(crate) query: &'a str,
    pub(crate) match_case: bool,
    pub(crate) match_entire_cell: bool,
    pub(crate) locale_preset: &'a LocalePreset,
    pub(crate) active_match_index: usize,
    pub(crate) cell_budget: Option<usize>,
}

/// Borrowed query parameters for cached result-sheet find + highlight lookup (`CB-1174`, `CB-1175`).
#[derive(Clone, Copy)]
pub(crate) struct ResultFindRequest<'a> {
    pub(crate) mutation_seq: u64,
    pub(crate) active_tab_idx: usize,
    pub(crate) all_tabs: bool,
    pub(crate) query: &'a str,
    pub(crate) match_case: bool,
    pub(crate) match_entire_cell: bool,
    pub(crate) active_match_index: usize,
}

impl DataFindCacheKey {
    fn matches_req(&self, sheet_id: &SheetId, req: &DataFindRequest<'_>) -> bool {
        self.mutation_seq == req.mutation_seq
            && self.sheet_id == *sheet_id
            && self.query == req.query
            && self.match_case == req.match_case
            && self.match_entire_cell == req.match_entire_cell
            && self.decimal_sep == req.locale_preset.decimal_separator
    }
}

impl ResultFindCacheKey {
    fn matches_req(&self, sheet_id: &SheetId, key_tab_idx: usize, req: &ResultFindRequest<'_>) -> bool {
        self.mutation_seq == req.mutation_seq
            && self.sheet_id == *sheet_id
            && self.active_tab_idx == key_tab_idx
            && self.all_tabs == req.all_tabs
            && self.query == req.query
            && self.match_case == req.match_case
            && self.match_entire_cell == req.match_entire_cell
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DataFindCacheKey {
    mutation_seq: u64,
    sheet_id: SheetId,
    query: String,
    match_case: bool,
    match_entire_cell: bool,
    decimal_sep: char,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResultFindCacheKey {
    mutation_seq: u64,
    sheet_id: SheetId,
    active_tab_idx: usize,
    all_tabs: bool,
    query: String,
    match_case: bool,
    match_entire_cell: bool,
}

pub(crate) fn set_active_find_locale(sheet_id: &SheetId, locale_preset: &LocalePreset) -> bool {
    ACTIVE_FIND_LOCALE.with(|slot| {
        let mut guard = slot.borrow_mut();
        let changed = guard.as_ref().is_none_or(|(sid, prev)| sid != sheet_id || prev.decimal_separator != locale_preset.decimal_separator);
        *guard = Some((sheet_id.clone(), locale_preset.clone()));
        changed
    })
}

fn clear_active_find_locale() {
    ACTIVE_FIND_LOCALE.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

fn active_find_locale_for(sheet_id: &SheetId) -> Option<LocalePreset> {
    ACTIVE_FIND_LOCALE.with(|slot| slot.borrow().as_ref().filter(|(sid, _)| sid == sheet_id).map(|(_, p)| p.clone()))
}

/// Persistent UI state for the floating in-sheet Find bar (`Cmd/Ctrl+F`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SheetFindBarState {
    pub open: bool,
    pub query: String,
    pub match_case: bool,
    pub match_entire_cell: bool,
    pub all_result_tabs: bool,
    pub active_match_index: usize,
    pub request_focus: bool,
    pub last_sheet_id: Option<SheetId>,
    pub last_match_count: usize,
    pub last_matches_truncated: bool,
    pub pending_scroll_to_active: bool,
}

impl SheetFindBarState {
    /// Open the find bar for `sheet_id` and focus the query input.
    pub fn open_for_sheet(&mut self, sheet_id: Option<SheetId>) {
        let sheet_changed = self.last_sheet_id != sheet_id;
        self.open = true;
        self.request_focus = true;
        if sheet_changed {
            self.last_sheet_id = sheet_id;
            self.active_match_index = 0;
        }
        if !self.query.is_empty() {
            self.pending_scroll_to_active = true;
        }
    }

    /// Close the find bar without clearing the last query so reopening restores it.
    pub fn close(&mut self) {
        self.open = false;
        self.request_focus = false;
        self.pending_scroll_to_active = false;
        clear_active_find_locale();
    }

    /// Clamp `active_match_index` against `match_count` and update `last_match_count`.
    pub fn sync_match_count(&mut self, match_count: usize) {
        self.sync_match_count_with_truncated(match_count, false);
    }

    /// Clamp `active_match_index` against `match_count` and update `last_match_count` + truncation flag.
    pub fn sync_match_count_with_truncated(&mut self, match_count: usize, truncated: bool) {
        self.last_match_count = match_count;
        self.last_matches_truncated = truncated;
        if match_count == 0 {
            self.active_match_index = 0;
        } else if self.active_match_index >= match_count {
            self.active_match_index %= match_count;
        }
    }

    /// Advance to the next match (wrapping around) and request scrolling to it.
    pub fn step_next(&mut self, match_count: usize) {
        self.last_match_count = match_count;
        if match_count == 0 {
            self.active_match_index = 0;
            return;
        }
        self.active_match_index = (self.active_match_index + 1) % match_count;
        self.pending_scroll_to_active = true;
    }

    /// Move to the previous match (wrapping around) and request scrolling to it.
    pub fn step_prev(&mut self, match_count: usize) {
        self.last_match_count = match_count;
        if match_count == 0 {
            self.active_match_index = 0;
            return;
        }
        self.active_match_index = if self.active_match_index == 0 { match_count - 1 } else { self.active_match_index - 1 };
        self.pending_scroll_to_active = true;
    }
}

/// Single find match inside a [`DataSheet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataSheetFindMatch {
    Cell(GridCellCoord),
    ColumnTitle { col: usize },
    RowTitle { row: usize },
}

/// Kind of cell matched inside a [`curvebook_doc::ResultTab`] (`T2C2-1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResultFindMatchKind {
    Header,
    RowLabel,
    DataCell,
}

/// Single find match inside a [`ResultSheet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ResultSheetFindMatch {
    pub tab_idx: usize,
    pub kind: ResultFindMatchKind,
    pub row_idx: usize,
    pub col_idx: usize,
}

/// Fast O(1) lookup overlay for highlighting visible [`DataSheet`] find matches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataSheetFindOverlay {
    pub active: Option<DataSheetFindMatch>,
    pub cells: HashSet<GridCellCoord>,
    pub col_titles: HashSet<usize>,
    pub row_titles: HashSet<usize>,
}

impl DataSheetFindOverlay {
    /// Build an O(1) highlight overlay from `matches` and `active_index`.
    #[must_use]
    pub fn from_matches(matches: &[DataSheetFindMatch], active_index: usize) -> Self {
        let mut overlay = Self::default();
        if matches.is_empty() {
            return overlay;
        }
        overlay.active = matches.get(active_index % matches.len()).copied();
        for &m in matches {
            match m {
                DataSheetFindMatch::Cell(coord) => {
                    overlay.cells.insert(coord);
                }
                DataSheetFindMatch::ColumnTitle { col } => {
                    overlay.col_titles.insert(col);
                }
                DataSheetFindMatch::RowTitle { row } => {
                    overlay.row_titles.insert(row);
                }
            }
        }
        overlay
    }

    /// Returns `true` when there are no matches in this overlay.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.col_titles.is_empty() && self.row_titles.is_empty()
    }

    /// Convert into [`DataGridFindHighlight`] for `ColumnGridEguiState::active_find_matches`.
    #[must_use]
    pub fn to_grid_highlight(&self) -> DataGridFindHighlight {
        let (active_cell, active_col_title, active_row_title) = match self.active {
            Some(DataSheetFindMatch::Cell(c)) => (Some(c), None, None),
            Some(DataSheetFindMatch::ColumnTitle { col }) => (None, Some(col), None),
            Some(DataSheetFindMatch::RowTitle { row }) => (None, None, Some(row)),
            None => (None, None, None),
        };
        DataGridFindHighlight {
            active_cell,
            active_col_title,
            active_row_title,
            matching_cells: self.cells.clone(),
            matching_col_titles: self.col_titles.clone(),
            matching_row_titles: self.row_titles.clone(),
        }
    }
}

/// Fast O(1) lookup overlay for highlighting visible [`ResultSheet`] find matches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResultSheetFindOverlay {
    pub active: Option<ResultSheetFindMatch>,
    pub matches: HashSet<ResultSheetFindMatch>,
}

impl ResultSheetFindOverlay {
    /// Build an O(1) highlight overlay from `matches` and `active_index`.
    #[must_use]
    pub fn from_matches(matches: &[ResultSheetFindMatch], active_index: usize) -> Self {
        let mut overlay = Self::default();
        if matches.is_empty() {
            return overlay;
        }
        overlay.active = matches.get(active_index % matches.len()).copied();
        overlay.matches.extend(matches.iter().copied());
        overlay
    }

    /// Returns `true` when there are no matches in this overlay.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.matches.is_empty()
    }

    /// Project this overlay onto `active_tab_idx` for `ResultsViewEguiState::active_find_matches`.
    #[must_use]
    pub fn to_results_highlight(&self, active_tab_idx: usize) -> ResultsFindHighlight {
        let mut active_header = None;
        let mut active_row_label = None;
        let mut active_match = None;
        if let Some(m) = self.active.filter(|m| m.tab_idx == active_tab_idx) {
            match m.kind {
                ResultFindMatchKind::Header => active_header = Some(m.col_idx),
                ResultFindMatchKind::RowLabel => active_row_label = Some(m.row_idx),
                ResultFindMatchKind::DataCell => active_match = Some((m.row_idx, m.col_idx)),
            }
        }
        let mut matching_headers = BTreeSet::new();
        let mut matching_row_labels = BTreeSet::new();
        let mut matching_cells = BTreeSet::new();
        for m in self.matches.iter().filter(|m| m.tab_idx == active_tab_idx) {
            match m.kind {
                ResultFindMatchKind::Header => {
                    matching_headers.insert(m.col_idx);
                }
                ResultFindMatchKind::RowLabel => {
                    matching_row_labels.insert(m.row_idx);
                }
                ResultFindMatchKind::DataCell => {
                    matching_cells.insert((m.row_idx, m.col_idx));
                }
            }
        }
        ResultsFindHighlight {
            tab_idx: active_tab_idx,
            active_header,
            matching_headers,
            active_row_label,
            matching_row_labels,
            active_match,
            matching_cells,
        }
    }
}

fn text_matches_with_buf(
    haystack: &str,
    needle: &str,
    needle_lower: Option<&str>,
    match_case: bool,
    match_entire_cell: bool,
    lower_buf: &mut String,
) -> bool {
    if haystack.is_empty() || needle.is_empty() {
        return false;
    }
    if match_case {
        if match_entire_cell { haystack == needle } else { haystack.contains(needle) }
    } else {
        lower_buf.clear();
        for ch in haystack.chars() {
            for lc in ch.to_lowercase() {
                lower_buf.push(lc);
            }
        }
        let n_lower = needle_lower.unwrap_or(needle);
        if match_entire_cell { lower_buf == n_lower } else { lower_buf.contains(n_lower) }
    }
}

fn data_sheet_x_column_title(arch: &TableArchetype) -> Option<&str> {
    match arch {
        TableArchetype::Xy(t) => Some(if t.x_title.is_empty() { "X" } else { t.x_title.as_str() }),
        TableArchetype::Survival(t) => Some(if t.time_title.is_empty() { "Time" } else { t.time_title.as_str() }),
        _ => None,
    }
}

fn data_sheet_column_title(arch: &TableArchetype, col: usize) -> String {
    match arch {
        TableArchetype::Column(t) => {
            let raw = t.data_sets.get(col).map_or("", |d| d.title.as_str());
            if raw.is_empty() { default_column_label(col) } else { raw.to_owned() }
        }
        TableArchetype::Xy(t) => t.data_sets.get(col).map_or_else(String::new, |d| d.title.clone()),
        TableArchetype::Grouped(t) => t.data_sets.get(col).map_or_else(String::new, |d| d.title.clone()),
        TableArchetype::Contingency(t) => t.data_sets.get(col).map_or_else(String::new, |d| d.title.clone()),
        TableArchetype::Survival(t) => t.cohorts.get(col).map_or_else(String::new, |d| d.title.clone()),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(col).map_or_else(String::new, |d| d.title.clone()),
        TableArchetype::MultipleVariables(t) => t.variables.get(col).map_or_else(String::new, |v| v.title.clone()),
        TableArchetype::Nested(t) => t.groups.get(col).map_or_else(String::new, |g| g.title.clone()),
    }
}

fn data_sheet_row_titles(arch: &TableArchetype) -> &[String] {
    match arch {
        TableArchetype::Column(t) => &t.row_titles,
        TableArchetype::Xy(t) => &t.row_titles,
        TableArchetype::Grouped(t) => &t.row_titles,
        TableArchetype::Contingency(t) => &t.row_titles,
        TableArchetype::Survival(t) => &t.row_titles,
        TableArchetype::PartsOfWhole(t) => &t.slice_labels,
        TableArchetype::MultipleVariables(t) => &t.row_titles,
        TableArchetype::Nested(t) => &t.row_titles,
    }
}

#[derive(Clone, Copy)]
struct FindQuerySpec<'a> {
    query: &'a str,
    needle_lower: Option<&'a str>,
    match_case: bool,
    match_entire_cell: bool,
    can_match_number: bool,
}

/// Return `true` when `query` could possibly match a formatted number (digits, signs, separators,
/// scientific `e`/`E`, or `NaN`/`Inf` letters). Short-circuits numeric formatting for prose queries (`CB-1174`).
fn needle_can_match_number(query: &str) -> bool {
    !query.chars().any(|c| c.is_alphabetic() && !matches!(c.to_ascii_lowercase(), 'e' | 'n' | 'a' | 'i' | 'f'))
}

fn cell_matches_query(cell: &Cell, locale_preset: &LocalePreset, spec: FindQuerySpec<'_>, cell_buf: &mut String, lower_buf: &mut String) -> bool {
    match &cell.value {
        CellValue::Empty => false,
        CellValue::Text(s) if !cell.excluded => {
            text_matches_with_buf(s, spec.query, spec.needle_lower, spec.match_case, spec.match_entire_cell, lower_buf)
        }
        CellValue::Number(_) if !spec.can_match_number => false,
        _ => {
            cell_buf.clear();
            format_cell_into_with_decimals(cell, locale_preset, None, cell_buf);
            text_matches_with_buf(cell_buf, spec.query, spec.needle_lower, spec.match_case, spec.match_entire_cell, lower_buf)
        }
    }
}

/// Find all matches across column titles, X/Time headers and cells, row titles, and cell values of `sheet`
/// using the active shell locale when open, or the default locale otherwise.
#[must_use]
pub fn find_matches_in_data_sheet(sheet: &DataSheet, query: &str, match_case: bool, match_entire_cell: bool) -> Vec<DataSheetFindMatch> {
    let locale_preset = active_find_locale_for(&sheet.id).unwrap_or_default();
    find_matches_in_data_sheet_with_locale(sheet, query, match_case, match_entire_cell, &locale_preset)
}

fn push_bounded<T>(out: &mut Vec<T>, item: T, truncated: &mut bool) -> bool {
    if out.len() >= MAX_FIND_MATCHES {
        *truncated = true;
        return false;
    }
    out.push(item);
    true
}

fn build_data_grid_highlight(matches: &[DataSheetFindMatch], active_index: usize) -> Option<Arc<DataGridFindHighlight>> {
    if matches.is_empty() {
        return None;
    }
    let active = matches.get(active_index % matches.len()).copied();
    let (active_cell, active_col_title, active_row_title) = match active {
        Some(DataSheetFindMatch::Cell(c)) => (Some(c), None, None),
        Some(DataSheetFindMatch::ColumnTitle { col }) => (None, Some(col), None),
        Some(DataSheetFindMatch::RowTitle { row }) => (None, None, Some(row)),
        None => (None, None, None),
    };
    let mut matching_cells = HashSet::new();
    let mut matching_col_titles = HashSet::new();
    let mut matching_row_titles = HashSet::new();
    for &m in matches {
        match m {
            DataSheetFindMatch::Cell(coord) => {
                matching_cells.insert(coord);
            }
            DataSheetFindMatch::ColumnTitle { col } => {
                matching_col_titles.insert(col);
            }
            DataSheetFindMatch::RowTitle { row } => {
                matching_row_titles.insert(row);
            }
        }
    }
    Some(Arc::new(DataGridFindHighlight {
        active_cell,
        active_col_title,
        active_row_title,
        matching_cells,
        matching_col_titles,
        matching_row_titles,
    }))
}

fn update_data_grid_highlight_active(highlight: &mut Option<Arc<DataGridFindHighlight>>, matches: &[DataSheetFindMatch], active_index: usize) {
    let Some(hl_arc) = highlight.as_mut() else {
        return;
    };
    let active = (!matches.is_empty()).then(|| matches.get(active_index % matches.len()).copied()).flatten();
    let (active_cell, active_col_title, active_row_title) = match active {
        Some(DataSheetFindMatch::Cell(c)) => (Some(c), None, None),
        Some(DataSheetFindMatch::ColumnTitle { col }) => (None, Some(col), None),
        Some(DataSheetFindMatch::RowTitle { row }) => (None, None, Some(row)),
        None => (None, None, None),
    };
    if hl_arc.active_cell == active_cell && hl_arc.active_col_title == active_col_title && hl_arc.active_row_title == active_row_title {
        return;
    }
    let hl = Arc::make_mut(hl_arc);
    hl.active_cell = active_cell;
    hl.active_col_title = active_col_title;
    hl.active_row_title = active_row_title;
}

fn build_results_find_highlight(
    matches: &[ResultSheetFindMatch],
    active_tab_idx: usize,
    active_index: usize,
) -> Option<Arc<ResultsFindHighlight>> {
    if matches.is_empty() {
        return None;
    }
    let active = matches.get(active_index % matches.len()).copied();
    let mut active_header = None;
    let mut active_row_label = None;
    let mut active_match = None;
    if let Some(m) = active.filter(|m| m.tab_idx == active_tab_idx) {
        match m.kind {
            ResultFindMatchKind::Header => active_header = Some(m.col_idx),
            ResultFindMatchKind::RowLabel => active_row_label = Some(m.row_idx),
            ResultFindMatchKind::DataCell => active_match = Some((m.row_idx, m.col_idx)),
        }
    }
    let mut matching_headers = BTreeSet::new();
    let mut matching_row_labels = BTreeSet::new();
    let mut matching_cells = BTreeSet::new();
    for m in matches.iter().filter(|m| m.tab_idx == active_tab_idx) {
        match m.kind {
            ResultFindMatchKind::Header => {
                matching_headers.insert(m.col_idx);
            }
            ResultFindMatchKind::RowLabel => {
                matching_row_labels.insert(m.row_idx);
            }
            ResultFindMatchKind::DataCell => {
                matching_cells.insert((m.row_idx, m.col_idx));
            }
        }
    }
    Some(Arc::new(ResultsFindHighlight {
        tab_idx: active_tab_idx,
        active_header,
        matching_headers,
        active_row_label,
        matching_row_labels,
        active_match,
        matching_cells,
    }))
}

fn update_results_find_highlight_active(
    highlight: &mut Option<Arc<ResultsFindHighlight>>,
    matches: &[ResultSheetFindMatch],
    active_tab_idx: usize,
    active_index: usize,
) {
    let Some(hl_arc) = highlight.as_mut() else {
        return;
    };
    let active = (!matches.is_empty()).then(|| matches.get(active_index % matches.len()).copied()).flatten();
    let mut active_header = None;
    let mut active_row_label = None;
    let mut active_match = None;
    if let Some(m) = active.filter(|m| m.tab_idx == active_tab_idx) {
        match m.kind {
            ResultFindMatchKind::Header => active_header = Some(m.col_idx),
            ResultFindMatchKind::RowLabel => active_row_label = Some(m.row_idx),
            ResultFindMatchKind::DataCell => active_match = Some((m.row_idx, m.col_idx)),
        }
    }
    if hl_arc.active_header == active_header && hl_arc.active_row_label == active_row_label && hl_arc.active_match == active_match {
        return;
    }
    let hl = Arc::make_mut(hl_arc);
    hl.active_header = active_header;
    hl.active_row_label = active_row_label;
    hl.active_match = active_match;
}

struct DataScanProgress<'a> {
    out: &'a mut Vec<DataSheetFindMatch>,
    truncated: &'a mut bool,
    titles_scanned: &'a mut bool,
    next_row: &'a mut usize,
}

fn advance_data_sheet_find_scan(
    sheet: &DataSheet,
    req: &DataFindRequest<'_>,
    progress: &mut DataScanProgress<'_>,
) -> bool {
    if req.query.is_empty() {
        *progress.titles_scanned = true;
        *progress.next_row = sheet.archetype.row_count();
        return true;
    }
    let needle_lower = (!req.match_case).then(|| req.query.to_lowercase());
    let spec = FindQuerySpec {
        query: req.query,
        needle_lower: needle_lower.as_deref(),
        match_case: req.match_case,
        match_entire_cell: req.match_entire_cell,
        can_match_number: needle_can_match_number(req.query),
    };
    let locale_preset = req.locale_preset;
    let out = &mut *progress.out;
    let truncated = &mut *progress.truncated;
    let titles_scanned = &mut *progress.titles_scanned;
    let next_row = &mut *progress.next_row;
    let cell_budget = req.cell_budget;
    let mut cell_buf = String::with_capacity(32);
    let mut lower_buf = String::with_capacity(32);
    let col_count = sheet.archetype.column_count();

    if !*titles_scanned {
        *titles_scanned = true;
        if let Some(x_title) = data_sheet_x_column_title(&sheet.archetype)
            && text_matches_with_buf(x_title, spec.query, spec.needle_lower, spec.match_case, spec.match_entire_cell, &mut lower_buf)
            && !push_bounded(out, DataSheetFindMatch::ColumnTitle { col: X_OR_TIME_COL_SENTINEL }, truncated)
        {
            return true;
        }
        for col in 0..col_count {
            let title = data_sheet_column_title(&sheet.archetype, col);
            if text_matches_with_buf(&title, spec.query, spec.needle_lower, spec.match_case, spec.match_entire_cell, &mut lower_buf)
                && !push_bounded(out, DataSheetFindMatch::ColumnTitle { col }, truncated)
            {
                return true;
            }
        }
        for (row, title) in data_sheet_row_titles(&sheet.archetype).iter().enumerate() {
            if text_matches_with_buf(title, spec.query, spec.needle_lower, spec.match_case, spec.match_entire_cell, &mut lower_buf)
                && !push_bounded(out, DataSheetFindMatch::RowTitle { row }, truncated)
            {
                return true;
            }
        }
    }

    let col_subcols: Vec<usize> = (0..col_count).map(|c| data_set_subcolumn_count(&sheet.archetype, c).max(1)).collect();
    let row_count = sheet.archetype.row_count();
    let mut cells_visited = 0usize;

    while *next_row < row_count {
        let row = *next_row;
        *next_row += 1;
        match &sheet.archetype {
            TableArchetype::Xy(xy) => {
                // A generated sequence has no stored X subcolumns but still shows one X column.
                let x_subcols = xy.x_mode.subcolumn_count().max(usize::from(matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. })));
                for subcol in 0..x_subcols {
                    cells_visited += 1;
                    if let Some(cell) = crate::grid_view::effective_x_or_time_cell(&sheet.archetype, row, subcol)
                        && cell_matches_query(&cell, locale_preset, spec, &mut cell_buf, &mut lower_buf)
                        && !push_bounded(out, DataSheetFindMatch::Cell(GridCellCoord::new(row, X_OR_TIME_COL_SENTINEL, subcol)), truncated)
                    {
                        return true;
                    }
                }
            }
            TableArchetype::Survival(surv) => {
                cells_visited += 1;
                if let Some(cell) = surv.times.get(row)
                    && cell_matches_query(cell, locale_preset, spec, &mut cell_buf, &mut lower_buf)
                    && !push_bounded(out, DataSheetFindMatch::Cell(GridCellCoord::new(row, X_OR_TIME_COL_SENTINEL, 0)), truncated)
                {
                    return true;
                }
            }
            _ => {}
        }

        for (col, &subcols) in col_subcols.iter().enumerate() {
            for subcol in 0..subcols {
                cells_visited += 1;
                let Some(cell) = sheet.archetype.data_cell(CellCoord::new(row, col, subcol)) else {
                    continue;
                };
                if cell_matches_query(cell, locale_preset, spec, &mut cell_buf, &mut lower_buf)
                    && !push_bounded(out, DataSheetFindMatch::Cell(GridCellCoord::new(row, col, subcol)), truncated)
                {
                    return true;
                }
            }
        }

        if let Some(budget) = cell_budget
            && cells_visited >= budget
            && *next_row < row_count
        {
            return false;
        }
    }

    true
}

fn find_matches_in_data_sheet_bounded(
    sheet: &DataSheet,
    query: &str,
    match_case: bool,
    match_entire_cell: bool,
    locale_preset: &LocalePreset,
) -> (Vec<DataSheetFindMatch>, bool) {
    let mut out = Vec::new();
    let mut truncated = false;
    let mut titles_scanned = false;
    let mut next_row = 0usize;
    let req = DataFindRequest {
        mutation_seq: 0,
        query,
        match_case,
        match_entire_cell,
        locale_preset,
        active_match_index: 0,
        cell_budget: None,
    };
    let mut progress = DataScanProgress { out: &mut out, truncated: &mut truncated, titles_scanned: &mut titles_scanned, next_row: &mut next_row };
    let _ = advance_data_sheet_find_scan(sheet, &req, &mut progress);
    (out, truncated)
}

/// Cached data-sheet find + `Arc<DataGridFindHighlight>` lookup with optional cooperative per-frame
/// cell budget (`CB-1174`, `CB-1175`). Returns `(matches, highlight, scan_complete)`.
#[must_use]
pub(crate) fn find_data_sheet_matches_and_highlight(
    sheet: &DataSheet,
    req: &DataFindRequest<'_>,
) -> (BoundedFindMatches<DataSheetFindMatch>, Option<Arc<DataGridFindHighlight>>, bool) {
    DATA_FIND_CACHE.with(|cache| {
        let mut guard = cache.borrow_mut();
        let hit = guard.as_ref().is_some_and(|e| e.key.matches_req(&sheet.id, req));

        if !hit {
            *guard = Some(CachedDataFindEntry {
                key: DataFindCacheKey {
                    mutation_seq: req.mutation_seq,
                    sheet_id: sheet.id.clone(),
                    query: req.query.to_owned(),
                    match_case: req.match_case,
                    match_entire_cell: req.match_entire_cell,
                    decimal_sep: req.locale_preset.decimal_separator,
                },
                matches: Vec::new(),
                truncated: false,
                bounded: BoundedFindMatches::default(),
                next_row: 0,
                titles_scanned: false,
                complete: false,
                highlight: None,
                highlight_active_idx: req.active_match_index,
            });
        }

        let Some(entry) = guard.as_mut() else {
            return (BoundedFindMatches::default(), None, true);
        };

        if !entry.complete {
            let mut progress = DataScanProgress {
                out: &mut entry.matches,
                truncated: &mut entry.truncated,
                titles_scanned: &mut entry.titles_scanned,
                next_row: &mut entry.next_row,
            };
            let done = advance_data_sheet_find_scan(sheet, req, &mut progress);
            entry.complete = done;
            entry.bounded = BoundedFindMatches { matches: Arc::from(entry.matches.as_slice()), truncated: entry.truncated };
            entry.highlight = build_data_grid_highlight(&entry.matches, req.active_match_index);
            entry.highlight_active_idx = req.active_match_index;
        } else if entry.highlight_active_idx != req.active_match_index {
            update_data_grid_highlight_active(&mut entry.highlight, &entry.matches, req.active_match_index);
            entry.highlight_active_idx = req.active_match_index;
        }

        (entry.bounded.clone(), entry.highlight.clone(), entry.complete)
    })
}

/// Find matches (capped at [`MAX_FIND_MATCHES`]) across `sheet` formatted with `locale_preset`,
/// including `XY` X and `Survival` Time columns.
#[must_use]
pub fn find_matches_in_data_sheet_with_locale(
    sheet: &DataSheet,
    query: &str,
    match_case: bool,
    match_entire_cell: bool,
    locale_preset: &LocalePreset,
) -> Vec<DataSheetFindMatch> {
    find_matches_in_data_sheet_bounded(sheet, query, match_case, match_entire_cell, locale_preset).0
}

/// Zero-copy `Arc`-cached bounded variant of [`find_matches_in_data_sheet_with_locale`] (`CB-437`).
#[must_use]
pub fn find_matches_in_data_sheet_cached_bounded(
    mutation_seq: u64,
    sheet: &DataSheet,
    query: &str,
    match_case: bool,
    match_entire_cell: bool,
    locale_preset: &LocalePreset,
) -> BoundedFindMatches<DataSheetFindMatch> {
    let req = DataFindRequest { mutation_seq, query, match_case, match_entire_cell, locale_preset, active_match_index: 0, cell_budget: None };
    find_data_sheet_matches_and_highlight(sheet, &req).0
}

/// Cached variant of [`find_matches_in_data_sheet_with_locale`] keyed by `mutation_seq` and search inputs.
#[must_use]
pub fn find_matches_in_data_sheet_cached(
    mutation_seq: u64,
    sheet: &DataSheet,
    query: &str,
    match_case: bool,
    match_entire_cell: bool,
    locale_preset: &LocalePreset,
) -> Vec<DataSheetFindMatch> {
    find_matches_in_data_sheet_cached_bounded(mutation_seq, sheet, query, match_case, match_entire_cell, locale_preset).matches.to_vec()
}

fn find_matches_in_result_sheet_bounded(
    sheet: &ResultSheet,
    active_tab_idx: usize,
    all_tabs: bool,
    query: &str,
    match_case: bool,
    match_entire_cell: bool,
) -> (Vec<ResultSheetFindMatch>, bool) {
    if query.is_empty() || sheet.tabs.is_empty() {
        return (Vec::new(), false);
    }
    let needle_lower = (!match_case).then(|| query.to_lowercase());
    let needle_lower_ref = needle_lower.as_deref();
    let can_match_num = needle_can_match_number(query);
    let tab_range = if all_tabs {
        0..sheet.tabs.len()
    } else {
        let idx = active_tab_idx.min(sheet.tabs.len().saturating_sub(1));
        idx..(idx + 1)
    };

    let mut out = Vec::new();
    let mut truncated = false;
    let mut cell_buf = String::with_capacity(64);
    let mut lower_buf = String::with_capacity(64);
    for tab_idx in tab_range {
        let Some(tab) = sheet.tabs.get(tab_idx) else {
            continue;
        };
        if tab.rows.is_empty() {
            continue;
        }

        for (col_idx, header) in tab.column_headers.iter().enumerate() {
            if text_matches_with_buf(header, query, needle_lower_ref, match_case, match_entire_cell, &mut lower_buf)
                && !push_bounded(&mut out, ResultSheetFindMatch { tab_idx, kind: ResultFindMatchKind::Header, row_idx: 0, col_idx }, &mut truncated)
            {
                return (out, true);
            }
        }

        for (row_idx, row) in tab.rows.iter().enumerate() {
            if let Some(row_label) = tab.row_labels.get(row_idx)
                && text_matches_with_buf(row_label, query, needle_lower_ref, match_case, match_entire_cell, &mut lower_buf)
                && !push_bounded(&mut out, ResultSheetFindMatch { tab_idx, kind: ResultFindMatchKind::RowLabel, row_idx, col_idx: 0 }, &mut truncated)
            {
                return (out, true);
            }
            for (col_idx, cell) in row.iter().enumerate() {
                match cell {
                    ResultCell::Empty => continue,
                    ResultCell::Integer(_) | ResultCell::Number { prefix: None, units: None, .. } if !can_match_num => continue,
                    _ => {}
                }
                let formatted = format_result_cell_display_text_into(cell, sheet, tab, &mut cell_buf);
                if text_matches_with_buf(formatted, query, needle_lower_ref, match_case, match_entire_cell, &mut lower_buf)
                    && !push_bounded(
                        &mut out,
                        ResultSheetFindMatch { tab_idx, kind: ResultFindMatchKind::DataCell, row_idx, col_idx },
                        &mut truncated,
                    )
                {
                    return (out, true);
                }
            }
        }
    }

    (out, truncated)
}

/// Find matches (capped at [`MAX_FIND_MATCHES`]) across formatted [`ResultCell`] values and
/// row/column headers in `sheet`.
#[must_use]
pub fn find_matches_in_result_sheet(
    sheet: &ResultSheet,
    active_tab_idx: usize,
    all_tabs: bool,
    query: &str,
    match_case: bool,
    match_entire_cell: bool,
) -> Vec<ResultSheetFindMatch> {
    find_matches_in_result_sheet_bounded(sheet, active_tab_idx, all_tabs, query, match_case, match_entire_cell).0
}

/// Cached result-sheet find + `Arc<ResultsFindHighlight>` lookup (`CB-1174`, `CB-1175`).
#[must_use]
pub(crate) fn find_result_sheet_matches_and_highlight(
    sheet: &ResultSheet,
    req: &ResultFindRequest<'_>,
) -> (BoundedFindMatches<ResultSheetFindMatch>, Option<Arc<ResultsFindHighlight>>) {
    let key_tab_idx = if req.all_tabs { 0 } else { req.active_tab_idx };
    RESULT_FIND_CACHE.with(|cache| {
        let mut guard = cache.borrow_mut();
        let hit = guard.as_ref().is_some_and(|e| e.key.matches_req(&sheet.id, key_tab_idx, req));
        if hit && let Some(entry) = guard.as_mut() {
            if entry.highlight_tab_idx != req.active_tab_idx {
                entry.highlight = build_results_find_highlight(&entry.bounded.matches, req.active_tab_idx, req.active_match_index);
                entry.highlight_tab_idx = req.active_tab_idx;
                entry.highlight_active_idx = req.active_match_index;
            } else if entry.highlight_active_idx != req.active_match_index {
                update_results_find_highlight_active(&mut entry.highlight, &entry.bounded.matches, req.active_tab_idx, req.active_match_index);
                entry.highlight_active_idx = req.active_match_index;
            }
            return (entry.bounded.clone(), entry.highlight.clone());
        }
        let (fresh, truncated) =
            find_matches_in_result_sheet_bounded(sheet, req.active_tab_idx, req.all_tabs, req.query, req.match_case, req.match_entire_cell);
        let bounded = BoundedFindMatches { matches: Arc::from(fresh), truncated };
        let highlight = build_results_find_highlight(&bounded.matches, req.active_tab_idx, req.active_match_index);
        let entry = CachedResultFindEntry {
            key: ResultFindCacheKey {
                mutation_seq: req.mutation_seq,
                sheet_id: sheet.id.clone(),
                active_tab_idx: key_tab_idx,
                all_tabs: req.all_tabs,
                query: req.query.to_owned(),
                match_case: req.match_case,
                match_entire_cell: req.match_entire_cell,
            },
            bounded: bounded.clone(),
            highlight_tab_idx: req.active_tab_idx,
            highlight_active_idx: req.active_match_index,
            highlight: highlight.clone(),
        };
        *guard = Some(entry);
        (bounded, highlight)
    })
}

/// Zero-copy `Arc`-cached bounded variant of [`find_matches_in_result_sheet`] (`CB-437`).
#[must_use]
pub fn find_matches_in_result_sheet_cached_bounded(
    mutation_seq: u64,
    sheet: &ResultSheet,
    active_tab_idx: usize,
    all_tabs: bool,
    query: &str,
    match_case: bool,
    match_entire_cell: bool,
) -> BoundedFindMatches<ResultSheetFindMatch> {
    let req = ResultFindRequest { mutation_seq, active_tab_idx, all_tabs, query, match_case, match_entire_cell, active_match_index: 0 };
    find_result_sheet_matches_and_highlight(sheet, &req).0
}

/// Cached variant of [`find_matches_in_result_sheet`] keyed by `mutation_seq` and search inputs.
#[must_use]
pub fn find_matches_in_result_sheet_cached(
    mutation_seq: u64,
    sheet: &ResultSheet,
    active_tab_idx: usize,
    all_tabs: bool,
    query: &str,
    match_case: bool,
    match_entire_cell: bool,
) -> Vec<ResultSheetFindMatch> {
    find_matches_in_result_sheet_cached_bounded(mutation_seq, sheet, active_tab_idx, all_tabs, query, match_case, match_entire_cell).matches.to_vec()
}

struct FindWidgetMeta<'a> {
    widget_id: &'a str,
    role: &'a str,
    label: &'a str,
    value: Option<serde_json::Value>,
    enabled: bool,
}

fn record_find_widget(ui: &Ui, meta: &mut FrameInspectMeta, resp: &egui::Response, spec: FindWidgetMeta<'_>) {
    meta.record_response(
        ui,
        resp,
        FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: spec.role,
            label: spec.label,
            command_id: None,
            value: spec.value,
            enabled: spec.enabled,
            disabled_reason: (!spec.enabled).then_some("no matches"),
            z_layer: ZLayer::FloatingOverlay,
            ellipsized: false,
            full_label: None,
        },
    );
}

fn render_toggle_pill(
    ui: &mut Ui,
    widget_id: &str,
    label: &str,
    tooltip: &str,
    active: &mut bool,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
) -> bool {
    let role = if *active { super::ui_kit::ButtonRole::Toggle } else { super::ui_kit::ButtonRole::Ghost };
    let resp = ui.add_sized(
        vec2(0.0, 24.0),
        super::ui_kit::egui_button(ui, RichText::new(label).small(), role, *active).corner_radius(CornerRadius::same(tokens.metrics.radius_sm)),
    );
    let ak_label = tooltip.to_owned();
    let is_active = *active;
    resp.widget_info(move || WidgetInfo::selected(egui::Role::Button, true, is_active, ak_label.clone()));
    record_find_widget(ui, meta, &resp, FindWidgetMeta { widget_id, role: "button", label, value: Some(json!(is_active)), enabled: true });
    let clicked = resp.clicked();
    let _ = super::ui_kit::show_tooltip(&resp, tokens, super::ui_kit::TooltipSpec::new(tooltip));
    if clicked {
        *active = !*active;
    }
    clicked
}

struct FindBarRowFlags {
    is_data_sheet: bool,
    is_result_sheet: bool,
    match_count: usize,
    query_id: Id,
}

struct FindBarRowOutcome {
    replace_requested: bool,
    query_or_toggle_changed: bool,
}

fn render_find_bar_controls(
    ui: &mut Ui,
    flags: FindBarRowFlags,
    state: &mut SheetFindBarState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> FindBarRowOutcome {
    let mut out = FindBarRowOutcome { replace_requested: false, query_or_toggle_changed: false };
    let locale = tokens.locale;
    let query_label = crate::i18n::tr(locale, "find.in_sheet");
    let previous_label = crate::i18n::tr(locale, "find.btn.previous");
    let next_label = crate::i18n::tr(locale, "find.btn.next");
    let replace_label = crate::i18n::tr(locale, "find.replace");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;

        let query_resp = super::ui_kit::input_border_scope(ui, tokens, |ui| {
            ui.add(super::ui_kit::singleline_text_edit(&mut state.query).id(flags.query_id).desired_width(156.0).hint_text(query_label))
        });
        if state.request_focus {
            query_resp.request_focus();
            state.request_focus = false;
        }
        query_resp.widget_info(move || WidgetInfo::labeled(egui::Role::TextInput, true, query_label));
        record_find_widget(
            ui,
            meta,
            &query_resp,
            FindWidgetMeta { widget_id: "sheet_find.query", role: "textbox", label: query_label, value: Some(json!(state.query)), enabled: true },
        );
        if query_resp.changed() {
            out.query_or_toggle_changed = true;
        }

        let match_count = flags.match_count;
        let count_text = if match_count == 0 {
            String::from("0 / 0")
        } else if state.last_matches_truncated {
            format!("{} / {match_count}+", state.active_match_index + 1)
        } else {
            format!("{} / {match_count}", state.active_match_index + 1)
        };
        let count_col = if !state.query.is_empty() && match_count == 0 { tokens.error } else { tokens.text_muted };
        let count_resp = ui.add(egui::Label::new(RichText::new(&count_text).small().monospace().color(count_col)));
        record_find_widget(
            ui,
            meta,
            &count_resp,
            FindWidgetMeta { widget_id: "sheet_find.count", role: "label", label: &count_text, value: Some(json!(match_count)), enabled: true },
        );

        let has_matches = match_count > 0;
        let prev_resp = ui.add_enabled(
            has_matches,
            super::ui_kit::egui_button(ui, RichText::new("↑").size(tokens.metrics.font_ui_body_pt), super::ui_kit::ButtonRole::Ghost, false)
                .min_size(vec2(24.0, 24.0)),
        );
        prev_resp.widget_info(move || WidgetInfo::labeled(egui::Role::Button, has_matches, previous_label));
        record_find_widget(
            ui,
            meta,
            &prev_resp,
            FindWidgetMeta { widget_id: "sheet_find.prev", role: "button", label: previous_label, value: None, enabled: has_matches },
        );
        if prev_resp.clicked() {
            state.step_prev(match_count);
        }
        let _ = super::ui_kit::show_tooltip(&prev_resp, tokens, super::ui_kit::TooltipSpec::new(&format!("{previous_label} (Shift+Enter)")));

        let next_resp = ui.add_enabled(
            has_matches,
            super::ui_kit::egui_button(ui, RichText::new("↓").size(tokens.metrics.font_ui_body_pt), super::ui_kit::ButtonRole::Ghost, false)
                .min_size(vec2(24.0, 24.0)),
        );
        next_resp.widget_info(move || WidgetInfo::labeled(egui::Role::Button, has_matches, next_label));
        record_find_widget(
            ui,
            meta,
            &next_resp,
            FindWidgetMeta { widget_id: "sheet_find.next", role: "button", label: next_label, value: None, enabled: has_matches },
        );
        if next_resp.clicked() {
            state.step_next(match_count);
        }
        let _ = super::ui_kit::show_tooltip(&next_resp, tokens, super::ui_kit::TooltipSpec::new(&format!("{next_label} (Enter)")));

        if render_toggle_pill(ui, "sheet_find.match_case", "Aa", crate::i18n::tr(locale, "find.match_case"), &mut state.match_case, tokens, meta) {
            out.query_or_toggle_changed = true;
        }
        if render_toggle_pill(
            ui,
            "sheet_find.entire_cell",
            "[]",
            crate::i18n::tr(locale, "find.match_entire_cell"),
            &mut state.match_entire_cell,
            tokens,
            meta,
        ) {
            out.query_or_toggle_changed = true;
        }
        if flags.is_result_sheet
            && render_toggle_pill(
                ui,
                "sheet_find.all_tabs",
                crate::i18n::tr(locale, "find.all_tabs"),
                crate::i18n::tr(locale, "find.all_tabs_tip"),
                &mut state.all_result_tabs,
                tokens,
                meta,
            )
        {
            out.query_or_toggle_changed = true;
        }
        if flags.is_data_sheet {
            let repl_resp = ui.add_sized(
                vec2(0.0, 24.0),
                super::ui_kit::egui_button(
                    ui,
                    RichText::new(replace_label).size(tokens.metrics.font_ui_body_pt),
                    super::ui_kit::ButtonRole::Ghost,
                    false,
                ),
            );
            repl_resp.widget_info(move || WidgetInfo::labeled(egui::Role::Button, true, replace_label));
            record_find_widget(
                ui,
                meta,
                &repl_resp,
                FindWidgetMeta { widget_id: "sheet_find.replace", role: "button", label: replace_label, value: None, enabled: true },
            );
            if repl_resp.clicked() {
                let initial_query = (!state.query.is_empty()).then(|| state.query.clone());
                intents.push(UiIntent::OpenFindReplace { initial_query });
                state.close();
                out.replace_requested = true;
            }
        }

        let (_, close_alloc) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::click());
        let close_resp = super::ui_kit::paint_icon_button_named(ui, close_alloc, super::icons::IconId::X, "Close Find Bar", "Close (Esc)", false);
        record_find_widget(
            ui,
            meta,
            &close_resp,
            FindWidgetMeta { widget_id: "sheet_find.close", role: "button", label: "Close Find Bar", value: None, enabled: true },
        );
        if close_resp.clicked() {
            state.close();
        }
    });
    out
}

fn handle_find_bar_keys(ctx: &egui::Context, query_focused: bool, match_count: usize, state: &mut SheetFindBarState) {
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        state.close();
        return;
    }
    if !query_focused {
        return;
    }
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::SHIFT, Key::Enter) {
        state.step_prev(match_count);
    } else if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter) {
        state.step_next(match_count);
    }
}

/// Render the non-blocking floating in-sheet Find bar anchored top-right inside `anchor_rect`.
///
/// Returns `true` while the Find bar remains open (`state.open`), and `false` once dismissed via
/// `Esc`, `×`, or the `Replace…` handoff (`UiIntent::OpenFindReplace`).
#[allow(clippy::too_many_arguments)]
pub fn render_sheet_find_bar(
    ctx: &egui::Context,
    anchor_rect: Rect,
    is_data_sheet: bool,
    is_result_sheet: bool,
    match_count: usize,
    state: &mut SheetFindBarState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    if !state.open || !anchor_rect.is_positive() {
        clear_active_find_locale();
        return false;
    }
    if is_data_sheet
        && let Some(ref sid) = state.last_sheet_id
        && active_find_locale_for(sid).is_none()
        && set_active_find_locale(sid, &LocalePreset::for_locale(tokens.locale))
    {
        ctx.request_repaint();
    }
    state.sync_match_count(match_count);

    let query_id = Id::unique("egui_shell.sheet_find.query");
    let query_focused = ctx.memory(|m| m.focused()) == Some(query_id);
    handle_find_bar_keys(ctx, query_focused, match_count, state);
    if !state.open {
        return false;
    }

    let est_w = if is_data_sheet || is_result_sheet { 480.0_f32 } else { 400.0_f32 };
    let bar_w = est_w.min((anchor_rect.width() - 16.0).max(240.0));
    let pos_x = (anchor_rect.right() - bar_w - 12.0).max(anchor_rect.left() + 8.0);
    let pos_y = anchor_rect.top() + 8.0;

    let mut outcome = FindBarRowOutcome { replace_requested: false, query_or_toggle_changed: false };
    let area_id = Id::unique("egui_shell.sheet_find.area");
    egui::Area::new(area_id).fixed_pos(pos2(pos_x, pos_y)).order(Order::Foreground).show(ctx, |ui| {
        egui::Frame::popup(ui.style())
            .fill(tokens.panel_bg)
            .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border))
            .corner_radius(CornerRadius::same(tokens.metrics.radius_lg))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                outcome = render_find_bar_controls(
                    ui,
                    FindBarRowFlags { is_data_sheet, is_result_sheet, match_count, query_id },
                    state,
                    tokens,
                    meta,
                    intents,
                );
            });
    });

    if outcome.query_or_toggle_changed {
        state.active_match_index = 0;
        if !state.query.is_empty() {
            state.pending_scroll_to_active = true;
        }
    }

    state.open
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSetColumn, DescriptiveSpec, ResultStatus, ResultTab, ResultTabKind,
    };

    fn sample_data_sheet() -> DataSheet {
        let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).expect("column table");
        table.data_sets[0] = DataSetColumn {
            title: String::from("Control"),
            cells: vec![vec![Cell::number(12.5)], vec![Cell::text("Alpha")], vec![Cell::text("alpha")]].into(),
            subcolumn_titles: Vec::new(),
            display_decimals: None,
        };
        table.data_sets[1] = DataSetColumn {
            title: String::from("Treated"),
            cells: vec![vec![Cell::number(125.0)], vec![Cell::text("Beta")], vec![Cell::text("AlphaBeta")]].into(),
            subcolumn_titles: Vec::new(),
            display_decimals: None,
        };
        table.row_titles = vec![String::from("Baseline"), String::from("Peak"), String::from("Recovery")];
        DataSheet::new("ds_find", "Dose Table", TableArchetype::Column(table)).expect("data sheet")
    }

    fn sample_result_sheet() -> ResultSheet {
        let tab0 = ResultTab {
            id: String::from("summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Estimate"), String::from("P Value")],
            row_labels: vec![String::from("Slope"), String::from("Intercept")],
            rows: vec![
                vec![ResultCell::Number { value: 2.5, prefix: None, units: None }, ResultCell::Text(String::from("Significant"))],
                vec![ResultCell::Number { value: 0.75, prefix: None, units: None }, ResultCell::Text(String::from("ns"))],
            ],
            footnotes: Vec::new(),
        };
        let tab1 = ResultTab {
            id: String::from("diag"),
            title: String::from("Diagnostics"),
            kind: ResultTabKind::Diagnostics,
            column_headers: vec![String::from("Metric")],
            row_labels: vec![String::from("Slope Check")],
            rows: vec![vec![ResultCell::Text(String::from("Significant drift"))]],
            footnotes: Vec::new(),
        };
        let spec = AnalysisSpec::new("rs_find", "ds_find", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("analysis spec");
        let mut rs = ResultSheet::new(spec).expect("result sheet");
        rs.status = ResultStatus::UpToDate;
        rs.tabs = vec![tab0, tab1].into();
        rs
    }

    #[test]
    fn data_sheet_find_case_and_entire_cell() {
        let ds = sample_data_sheet();

        let ci_sub = find_matches_in_data_sheet(&ds, "alpha", false, false);
        assert_eq!(
            ci_sub,
            vec![
                DataSheetFindMatch::Cell(GridCellCoord::new(1, 0, 0)),
                DataSheetFindMatch::Cell(GridCellCoord::new(2, 0, 0)),
                DataSheetFindMatch::Cell(GridCellCoord::new(2, 1, 0)),
            ]
        );

        let cs_sub = find_matches_in_data_sheet(&ds, "Alpha", true, false);
        assert_eq!(cs_sub, vec![DataSheetFindMatch::Cell(GridCellCoord::new(1, 0, 0)), DataSheetFindMatch::Cell(GridCellCoord::new(2, 1, 0)),]);

        let cs_exact = find_matches_in_data_sheet(&ds, "Alpha", true, true);
        assert_eq!(cs_exact, vec![DataSheetFindMatch::Cell(GridCellCoord::new(1, 0, 0))]);

        let title_matches = find_matches_in_data_sheet(&ds, "control", false, true);
        assert_eq!(title_matches, vec![DataSheetFindMatch::ColumnTitle { col: 0 }]);

        let row_matches = find_matches_in_data_sheet(&ds, "peak", false, true);
        assert_eq!(row_matches, vec![DataSheetFindMatch::RowTitle { row: 1 }]);
    }

    #[test]
    fn result_sheet_find_active_tab_vs_all_tabs() {
        let rs = sample_result_sheet();

        let active_only = find_matches_in_result_sheet(&rs, 0, false, "significant", false, false);
        assert_eq!(active_only, vec![ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 1 }]);

        let all_tabs = find_matches_in_result_sheet(&rs, 0, true, "significant", false, false);
        assert_eq!(
            all_tabs,
            vec![
                ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 1 },
                ResultSheetFindMatch { tab_idx: 1, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 0 },
            ]
        );

        let exact = find_matches_in_result_sheet(&rs, 0, true, "Significant", true, true);
        assert_eq!(exact, vec![ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 1 }]);

        let row_hdr = find_matches_in_result_sheet(&rs, 0, true, "slope", false, false);
        assert_eq!(
            row_hdr,
            vec![
                ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::RowLabel, row_idx: 0, col_idx: 0 },
                ResultSheetFindMatch { tab_idx: 1, kind: ResultFindMatchKind::RowLabel, row_idx: 0, col_idx: 0 },
            ]
        );
    }

    #[test]
    fn result_sheet_find_keeps_colliding_header_row_label_and_cell_distinct() {
        let mut rs = sample_result_sheet();
        rs.tabs[0].column_headers[0] = String::from("Mean");
        rs.tabs[0].row_labels[0] = String::from("Mean");
        rs.tabs[0].rows[0][0] = ResultCell::Text(String::from("Mean"));

        let matches = find_matches_in_result_sheet(&rs, 0, false, "Mean", true, true);
        assert_eq!(
            matches,
            vec![
                ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::Header, row_idx: 0, col_idx: 0 },
                ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::RowLabel, row_idx: 0, col_idx: 0 },
                ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 0 },
            ]
        );

        let overlay = ResultSheetFindOverlay::from_matches(&matches, 1);
        let hl = overlay.to_results_highlight(0);
        assert!(hl.matching_headers.contains(&0) && hl.active_header.is_none());
        assert!(hl.matching_row_labels.contains(&0) && hl.active_row_label == Some(0));
        assert!(hl.matching_cells.contains(&(0, 0)) && hl.active_match.is_none());
    }

    #[test]
    fn wrap_around_navigation_and_overlays() {
        let mut state = SheetFindBarState::default();
        assert!(!state.all_result_tabs);
        state.step_next(3);
        assert_eq!(state.active_match_index, 1);
        assert!(state.pending_scroll_to_active);
        state.step_next(3);
        assert_eq!(state.active_match_index, 2);
        state.step_next(3);
        assert_eq!(state.active_match_index, 0);
        state.step_prev(3);
        assert_eq!(state.active_match_index, 2);

        let matches = vec![
            DataSheetFindMatch::ColumnTitle { col: 1 },
            DataSheetFindMatch::RowTitle { row: 2 },
            DataSheetFindMatch::Cell(GridCellCoord::new(0, 1, 0)),
        ];
        let overlay = DataSheetFindOverlay::from_matches(&matches, 2);
        let grid_hl = overlay.to_grid_highlight();
        assert_eq!(grid_hl.active_cell, Some(GridCellCoord::new(0, 1, 0)));
        assert!(grid_hl.matching_col_titles.contains(&1));
        assert!(grid_hl.matching_row_titles.contains(&2));
        assert!(grid_hl.matching_cells.contains(&GridCellCoord::new(0, 1, 0)));
    }
}
