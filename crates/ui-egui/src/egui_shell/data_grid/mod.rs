//! Virtualized `DataSheet` grid view in `egui 0.37` (`R15.2`, `R15.4`, `gui-layout-spec.md` §8.2).
//!
//! Renders the frozen 3-tier header band, frozen `#` row-index gutter (`48 pt`), collapsible
//! `Row Titles` column (`112 pt` / `34 pt`), two-axis virtualized viewport (`<= 16.67 ms` at
//! `1,000,000` cells), exclusion styling + tooltips, `LinkedDataRegion` guard popovers, and
//! buffered single-commit inline editing through [`PendingUiIntents`].

mod headers;
mod inline_edit;
mod linked_regions;
mod multi_archetype;
mod mv_roles;
mod nested_header;
mod shared;
pub(crate) mod shortcuts;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use curvebook_doc::{SheetId, TableArchetype};
use curvebook_tools::GridCellCoord;
use egui::{Rect, Ui, Vec2};

use crate::UiApp;

use super::{FrameInspectMeta, LayoutMetrics, PendingUiIntents, Tokens};

pub use headers::column_design_hint_tag;
pub use inline_edit::{commit_standard_inline_edit, take_active_grid_inline_edit_intents};
pub use multi_archetype::build_duplicate_column_intent_for_col;
pub use nested_header::{NestedHierarchyCounts, NestedHierarchyCountsCache, compute_nested_hierarchy_counts};
pub(in crate::egui_shell) use shared::{
    LinkedRegionIssue, ScrollCellTarget, effective_column_display_decimals, format_cell_into_with_decimals, is_linked_region_broken,
    linked_region_issue, scroll_cell_into_view,
};
pub use shortcuts::{
    ResolvedGridSelection, first_linked_region_in_selection, is_x_column_readonly, push_clear_selection_intent, push_exclude_selection_intent,
    resolve_grid_selection, selected_visual_subranges,
};

/// Target inside the data grid currently undergoing buffered inline text editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GridInlineEditTarget {
    Cell(GridCellCoord),
    ColumnTitle { col: usize },
    RowTitle { row: usize },
    XCell { row: usize, subcol: usize },
    XTitle { subcol: usize },
    SubcolumnTitle { col: usize, subcol: usize },
    RowFactorTitle,
}

/// Local `TextEdit` draft buffered in UI state until `Enter`, `Tab`, or focus-loss commits once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridInlineEditBuffer {
    /// Table the edit was opened in. It is committed there, whichever sheet is active by then.
    pub sheet_id: SheetId,
    pub target: GridInlineEditTarget,
    pub draft: String,
    pub focused_once: bool,
}

/// Active read-only guard popover displayed when attempting to edit a `LinkedDataRegion` cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedRegionPopover {
    pub region_id: String,
    pub upstream_sheet_id: Option<SheetId>,
    pub message: String,
}

/// Optional find-in-sheet highlight overlay painted on visible matching cells, column titles,
/// and row titles (`R15`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataGridFindHighlight {
    pub active_cell: Option<GridCellCoord>,
    pub active_col_title: Option<usize>,
    pub active_row_title: Option<usize>,
    pub matching_cells: HashSet<GridCellCoord>,
    pub matching_col_titles: HashSet<usize>,
    pub matching_row_titles: HashSet<usize>,
}

/// Deferred scroll target resolved on the next [`render_data_grid`] frame once layout geometry is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataGridScrollTarget {
    Cell(GridCellCoord),
    ColumnTitle { col: usize },
    RowTitle { row: usize },
}

/// Persistent transient UI state for [`render_column_grid`].
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnGridEguiState {
    pub scroll_offset_pt: Vec2,
    pub row_titles_collapsed: bool,
    pub inline_edit: Option<GridInlineEditBuffer>,
    /// Draft of the most recently committed inline edit, exactly as typed. A host that blocks the
    /// commit (a background run is active) reopens the editor with it.
    pub last_committed_edit: Option<GridInlineEditBuffer>,
    /// Whether `last_committed_edit` was committed because its table had left this pane.
    pub(super) last_commit_off_screen: bool,
    /// Edits whose commit was blocked and that have no open editor. Each reopens when its table is shown again.
    pub kept_edits: Vec<GridInlineEditBuffer>,
    pub active_link_popover: Option<LinkedRegionPopover>,
    pub(super) context_menu: Option<shared::ContextMenuState>,
    /// Monotonic epoch bumped by [`Self::clear_ephemeral_state`] so cached per-sheet
    /// [`multi_archetype`] `aux_edit` and X-selection drafts are discarded on the next render.
    pub(crate) aux_reset_epoch: u64,
    pub last_visible_rows: Range<usize>,
    pub last_visible_subcols: Range<usize>,
    pub ellipsized_headers: usize,
    pub record_inspect_meta: bool,
    pub last_available_rect: Rect,
    pub active_find_matches: Option<Arc<DataGridFindHighlight>>,
    pub pending_scroll_target: Option<DataGridScrollTarget>,
    /// Fallback per-sheet column profiling cache used when [`render_data_grid`] is invoked standalone
    /// outside [`super::EguiShellViewState`] (the shell shares `views.column_profiles`).
    pub fallback_column_profiles: super::ColumnProfileCache,
    /// Revision-cached biological-unit and technical-measurement counts for [`TableArchetype::Nested`]
    /// (`pitfalls.md` #20).
    pub nested_counts_cache: NestedHierarchyCountsCache,
}

impl Default for ColumnGridEguiState {
    fn default() -> Self {
        Self {
            scroll_offset_pt: Vec2::ZERO,
            row_titles_collapsed: false,
            inline_edit: None,
            last_committed_edit: None,
            last_commit_off_screen: false,
            kept_edits: Vec::new(),
            active_link_popover: None,
            context_menu: None,
            aux_reset_epoch: 0,
            last_visible_rows: 0..0,
            last_visible_subcols: 0..0,
            ellipsized_headers: 0,
            record_inspect_meta: true,
            last_available_rect: Rect::NOTHING,
            active_find_matches: None,
            pending_scroll_target: None,
            fallback_column_profiles: super::ColumnProfileCache::default(),
            nested_counts_cache: NestedHierarchyCountsCache::default(),
        }
    }
}

impl ColumnGridEguiState {
    /// Request scrolling the grid viewport on the next render so `(row, col, subcol)` is brought into view.
    pub fn scroll_to_cell(&mut self, row: usize, col: usize, subcol: usize) {
        self.pending_scroll_target = Some(DataGridScrollTarget::Cell(GridCellCoord::new(row, col, subcol)));
    }

    /// Request scrolling the grid viewport horizontally on the next render so column `col` is brought into view.
    pub fn scroll_to_column_title(&mut self, col: usize) {
        self.pending_scroll_target = Some(DataGridScrollTarget::ColumnTitle { col });
    }

    /// Request scrolling the grid viewport vertically on the next render so row `row` is brought into view.
    pub fn scroll_to_row_title(&mut self, row: usize) {
        self.pending_scroll_target = Some(DataGridScrollTarget::RowTitle { row });
    }

    /// Request scrolling the grid viewport on the next render to bring `target` into view.
    pub fn scroll_to_target(&mut self, target: DataGridScrollTarget) {
        self.pending_scroll_target = Some(target);
    }

    /// Clear transient inline editors, popovers, context menus, and mark cached
    /// [`multi_archetype`] `aux_edit` / X-selection state stale for reset.
    pub(crate) fn clear_ephemeral_state(&mut self) {
        self.inline_edit = None;
        self.last_committed_edit = None;
        self.last_commit_off_screen = false;
        self.kept_edits.clear();
        self.active_link_popover = None;
        self.context_menu = None;
        self.aux_reset_epoch = self.aux_reset_epoch.wrapping_add(1);
    }
}

/// Resolve the active X/Time selection bounds `(r0, r1, s0, s1)` for `ds` from cached grid aux
/// state or `app.grid.active_x_cell_for_sheet`, clamped to valid sheet dimensions (`CB-1830`).
#[must_use]
pub(in crate::egui_shell) fn selected_x_bounds_for_sheet(
    ctx: &egui::Context,
    app: &UiApp,
    ds: &curvebook_doc::DataSheet,
) -> Option<(usize, usize, usize, usize)> {
    let max_row = ds.archetype.row_count().checked_sub(1)?;
    let x_subs = match &ds.archetype {
        TableArchetype::Xy(xy) => xy.x_cells.first().map_or(1, Vec::len).max(1),
        TableArchetype::Survival(_) => 1,
        _ => return None,
    };
    let max_sub = x_subs.saturating_sub(1);
    for pane_salt in ["primary", "secondary"] {
        let aux_id = egui::Id::unique(("r15_4_multi_grid_aux", pane_salt, ds.id.as_str()));
        if let Some((r0, r1, s0, s1)) = ctx.data(|d| d.get_temp::<shared::MultiGridAuxState>(aux_id).and_then(|a| a.selected_x_bounds()))
            && r0 <= max_row
            && s0 <= max_sub
        {
            return Some((r0, r1.min(max_row), s0, s1.min(max_sub)));
        }
    }
    let ((ar, asub), (xr, xs)) = app.grid.active_x_range_for_sheet(&ds.id)?;
    let (r0, r1) = (ar.min(xr), ar.max(xr));
    let (s0, s1) = (asub.min(xs), asub.max(xs));
    (r0 <= max_row && s0 <= max_sub).then_some((r0, r1.min(max_row), s0, s1.min(max_sub)))
}

/// Per-frame layout/rendering options passed into [`render_column_grid`].
#[derive(Debug, Clone, Copy)]
pub struct ColumnGridRenderContext<'a> {
    pub tokens: &'a Tokens,
    pub metrics: LayoutMetrics,
    pub modal_blocked: bool,
    pub pane_salt: &'static str,
    pub pane_focused: bool,
}

impl<'a> ColumnGridRenderContext<'a> {
    /// Construct render options inheriting `tokens.metrics`.
    #[must_use]
    pub const fn new(tokens: &'a Tokens, modal_blocked: bool) -> Self {
        Self { tokens, metrics: tokens.metrics, modal_blocked, pane_salt: "primary", pane_focused: true }
    }

    /// Scope egui transient IDs to an explicit split-pane slot (`"primary"` / `"secondary"`).
    #[must_use]
    pub const fn with_pane_salt(mut self, pane_salt: &'static str) -> Self {
        self.pane_salt = pane_salt;
        self
    }

    /// Control whether this grid pane owns keyboard shortcuts (`true` for standalone views,
    /// computed per split slot in `center_stage.rs`).
    #[must_use]
    pub const fn with_pane_focused(mut self, pane_focused: bool) -> Self {
        self.pane_focused = pane_focused;
        self
    }
}

/// Frame geometry and inspection diagnostics returned by [`render_column_grid`].
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnGridFrameReport {
    pub grid_rect_pt: Rect,
    pub rendered_cells: usize,
    pub visible_rows: Range<usize>,
    pub visible_subcols: Range<usize>,
    pub vertical_scrollbar_rect_pt: Option<Rect>,
    pub horizontal_scrollbar_rect_pt: Option<Rect>,
    pub rendered_modal_guard_open: bool,
    pub outside_click_blocked: bool,
}

impl Default for ColumnGridFrameReport {
    fn default() -> Self {
        Self {
            grid_rect_pt: Rect::NOTHING,
            rendered_cells: 0,
            visible_rows: 0..0,
            visible_subcols: 0..0,
            vertical_scrollbar_rect_pt: None,
            horizontal_scrollbar_rect_pt: None,
            rendered_modal_guard_open: false,
            outside_click_blocked: false,
        }
    }
}

/// Canonical alias for unified multi-archetype grid state (`R15.4`).
pub type DataGridEguiState = ColumnGridEguiState;
/// Canonical alias for unified multi-archetype grid render context (`R15.4`).
pub type DataGridRenderContext<'a> = ColumnGridRenderContext<'a>;
/// Canonical alias for unified multi-archetype grid frame report (`R15.4`).
pub type DataGridFrameReport = ColumnGridFrameReport;

/// Render the active `Column` `DataSheet` virtualized grid into `ui` without mutating `Session`.
///
/// Delegates to the unified multi-archetype grid renderer (`x_subcols == 0`), returning an empty
/// report if the active sheet is not a `Column` table.
pub fn render_column_grid(
    ui: &mut Ui,
    app: &UiApp,
    state: &mut ColumnGridEguiState,
    render_ctx: ColumnGridRenderContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ColumnGridFrameReport {
    let is_column = app
        .document()
        .active_sheet_id
        .as_ref()
        .and_then(|id| app.document().data_sheet(id))
        .is_some_and(|ds| matches!(ds.archetype, TableArchetype::Column(_)));
    if !is_column {
        let available = ui.available_rect_before_wrap();
        state.ellipsized_headers = 0;
        state.last_visible_rows = 0..0;
        state.last_visible_subcols = 0..0;
        return ColumnGridFrameReport {
            grid_rect_pt: available,
            rendered_modal_guard_open: state.active_link_popover.is_some(),
            ..ColumnGridFrameReport::default()
        };
    }
    multi_archetype::render_multi_archetype_grid(
        ui,
        app,
        GridProfileTarget { sheet_id: app.document().active_sheet_id.as_ref(), profile_cache: None },
        state,
        render_ctx,
        meta,
        intents,
    )
}

/// Render the active `DataSheet` natively for all 8 table archetypes (`Column`, `XY`, `Grouped`,
/// `Contingency`, `Survival`, `PartsOfWhole`, `MultipleVariables`, `Nested`) without mutating
/// `Session` during layout (`R15.4`, `gui-layout-spec.md` §8.2).
pub fn render_data_grid(
    ui: &mut Ui,
    app: &UiApp,
    state: &mut DataGridEguiState,
    render_ctx: DataGridRenderContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> DataGridFrameReport {
    render_data_grid_for_sheet(ui, app, app.document().active_sheet_id.as_ref(), state, render_ctx, meta, intents)
}

/// Target sheet and optional shared revision-cached column profiler passed to grid rendering (`R36.8`).
pub struct GridProfileTarget<'a> {
    pub sheet_id: Option<&'a SheetId>,
    pub profile_cache: Option<&'a mut super::ColumnProfileCache>,
}

/// Render an explicit `sheet_id` `DataSheet` using the unified virtualized grid renderer (`R20.3`).
pub fn render_data_grid_for_sheet(
    ui: &mut Ui,
    app: &UiApp,
    sheet_id: Option<&SheetId>,
    state: &mut DataGridEguiState,
    render_ctx: DataGridRenderContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> DataGridFrameReport {
    render_data_grid_for_sheet_with_profiles(ui, app, GridProfileTarget { sheet_id, profile_cache: None }, state, render_ctx, meta, intents)
}

/// Render an explicit `sheet_id` `DataSheet`, sharing the caller's revision-cached
/// [`super::ColumnProfileCache`] when supplied (`R36.8`).
pub fn render_data_grid_for_sheet_with_profiles(
    ui: &mut Ui,
    app: &UiApp,
    target: GridProfileTarget<'_>,
    state: &mut DataGridEguiState,
    render_ctx: DataGridRenderContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> DataGridFrameReport {
    multi_archetype::render_multi_archetype_grid(ui, app, target, state, render_ctx, meta, intents)
}
