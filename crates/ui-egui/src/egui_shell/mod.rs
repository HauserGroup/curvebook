//! Native desktop `egui 0.37` shell contracts, canonical layout/color tokens, single-commit
//! intent buffer, AccessKit inspection metadata, and adapted pure-`egui` widget helpers (`R15`).

use curvebook_doc::SheetId;

pub use crate::menus::ActionRank;

pub mod app_modals;
pub mod brand;
pub mod canvas_view;
pub mod center_stage;
pub mod column_profile;
pub mod command_palette;
pub mod control_bridge;
pub mod data_grid;
pub(crate) mod dialog_actions;
pub mod driver;
pub mod fit_modal;
pub mod fonts;
pub(crate) mod form_ctx;
pub use curvebook_ui_kit::frame_meta;
pub mod graph_modals;
pub mod icons;
pub mod import_preview;
pub mod import_wizard;
pub mod info_view;
pub mod inspect_bridge;
pub mod intents;
pub use curvebook_ui_kit::layout;
pub mod leading_dock;
pub mod manage_vars_modal;
pub use curvebook_ui_kit::memory_gc;
pub mod plate_editor;
pub mod portfolio_gallery;
pub mod power_studio;
pub mod rasterizer;
pub(crate) mod render_ctx;
pub mod results_view;
pub mod sheet_find_bar;
pub mod specimen;
pub mod stat_anova_modal;
pub mod stats_modals;
pub mod status_footer;
#[cfg(test)]
pub(crate) mod test_harness;
pub mod tex_cache;
pub mod tokens;
pub mod top_bar_fit;
pub mod top_chrome;
pub mod trailing_studio;
pub mod transform_modals;
pub mod ui_kit;
pub mod unit_spinners;
pub mod welcome_hub;
pub mod widgets;

pub use column_profile::ColumnProfileCache;
pub use frame_meta::{FrameInspectEntryInput, FrameInspectMeta, FrameInspectNodeMeta, GeometryStamp, MODAL_INSPECT_MIN_CLIP_EXTENT_PT};
pub use intents::{
    AnalyzePickerIntent, BatchErrorSummary, DonorPickerTarget, FitUserEquationIntent, PendingUiIntents, StatParamsIntent, UiIntent,
    UiIntentBatchResult, UiIntentOutcome,
};
pub use layout::{LayoutMetrics, ResponsiveShellLayout, ShellLayoutInput, SplitOrientation, ViewportTier};
pub use memory_gc::{EguiMemoryGc, insert_temp_gc, keep_alive_in_ctx, keep_alive_temp};
pub(in crate::egui_shell) use render_ctx::ShellRenderCtx;
pub use tokens::{BLUE_WHITE_VERMILION_STOPS, OKABE_ITO_SERIES_PALETTE, ScientificPaletteTokens, Tokens, color32_to_rgba8, rgba8_to_color32};

/// Shared lazy per-sheet excluded-cell count cache keyed by [`UiApp::mutation_seq`](crate::UiApp::mutation_seq) (`R10.54`).
///
/// Shared by `results_view.rs` and `trailing_studio/table_selection.rs` so mutations and Undo/Redo
/// invalidate stale counts once without duplicate project-wide scans.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExcludedCellCountCache {
    pub mutation_seq: u64,
    pub per_sheet: std::collections::BTreeMap<SheetId, usize>,
}

impl ExcludedCellCountCache {
    /// Return the whole-table excluded cell count for `sheet_id` at `mutation_seq`,
    /// populating lazily on miss and clearing stale entries whenever `mutation_seq` changes.
    #[must_use]
    pub fn data_sheet_excluded_count(&mut self, doc: &curvebook_doc::ProjectDocument, mutation_seq: u64, sheet_id: &SheetId) -> usize {
        if self.mutation_seq != mutation_seq {
            self.mutation_seq = mutation_seq;
            self.per_sheet.clear();
        }
        if let Some(&cached) = self.per_sheet.get(sheet_id) {
            return cached;
        }
        let count = doc.data_sheet(sheet_id).map_or(0, curvebook_doc::DataSheet::excluded_cell_count);
        self.per_sheet.insert(sheet_id.clone(), count);
        count
    }
}

/// Persistent pure-UI `egui_shell` view states owned alongside [`UiApp`](crate::UiApp) (`R15.2+`).
#[derive(Debug, Clone, PartialEq)]
pub struct EguiShellViewState {
    pub column_grid: data_grid::ColumnGridEguiState,
    pub anova_modal: stat_anova_modal::AnovaModalEguiState,
    pub manage_vars_modal: manage_vars_modal::ManageVarsModalEguiState,
    pub import_wizard: import_wizard::ImportWizardEguiState,
    pub import_preview: import_preview::ImportPreviewEguiState,
    pub transform_modals: transform_modals::TransformModalsEguiState,
    pub stats_modals: stats_modals::StatsModalsEguiState,
    pub fit_modal: fit_modal::FitModalEguiState,
    pub power_studio: power_studio::PowerStudioEguiState,
    pub graph_modals: graph_modals::GraphModalEguiState,
    pub app_modals: app_modals::AppModalsEguiState,
    pub top_chrome: top_chrome::TopChromeEguiState,
    pub command_palette: command_palette::CommandPaletteEguiState,
    pub welcome_hub: welcome_hub::WelcomeHubEguiState,
    pub leading_dock: leading_dock::LeadingDockEguiState,
    pub center_stage: center_stage::CenterStageEguiState,
    pub info_view: info_view::InfoViewEguiState,
    pub results_view: results_view::ResultsViewEguiState,
    pub sheet_find: sheet_find_bar::SheetFindBarState,
    pub search_recents: crate::search_engine::SearchRecents,
    pub canvas_view: canvas_view::CanvasViewEguiState,
    pub trailing_studio: trailing_studio::TrailingStudioEguiState,
    pub status_footer: status_footer::StatusFooterEguiState,
    pub launcher_open: bool,
    pub leading_width_pt: Option<f32>,
    pub trailing_width_pt: Option<f32>,
    pub leading_collapsed_rail: bool,
    pub trailing_collapsed_rail: bool,
    pub leading_flyout_open: bool,
    pub trailing_flyout_open: bool,
    pub active_sheet_history: Vec<SheetId>,
    pub history_cursor: usize,
    /// Most-recently-visited [`SheetId`] per [`SheetSection`](curvebook_doc::SheetSection) (`Data`, `Info`, `Analyses`, `Graphs`, `Layouts`).
    pub kind_mru_sheets: [Option<SheetId>; 5],
    pub quick_stats_cache: status_footer::QuickStatsCache,
    pub excluded_cell_counts: ExcludedCellCountCache,
    pub column_profiles: ColumnProfileCache,
    pub progress_modal: Option<center_stage::ProgressModalState>,
    pub last_shell_layout: Option<ResponsiveShellLayout>,
    pub active_easter_egg: Option<crate::search_engine::SearchEasterEgg>,
}

impl Default for EguiShellViewState {
    fn default() -> Self {
        Self {
            column_grid: Default::default(),
            anova_modal: Default::default(),
            manage_vars_modal: Default::default(),
            import_wizard: Default::default(),
            import_preview: Default::default(),
            transform_modals: Default::default(),
            stats_modals: Default::default(),
            fit_modal: Default::default(),
            power_studio: Default::default(),
            graph_modals: Default::default(),
            app_modals: Default::default(),
            top_chrome: Default::default(),
            command_palette: Default::default(),
            welcome_hub: Default::default(),
            leading_dock: Default::default(),
            center_stage: Default::default(),
            info_view: Default::default(),
            results_view: Default::default(),
            sheet_find: Default::default(),
            search_recents: Default::default(),
            canvas_view: Default::default(),
            trailing_studio: Default::default(),
            status_footer: Default::default(),
            launcher_open: false,
            leading_width_pt: None,
            trailing_width_pt: None,
            leading_collapsed_rail: false,
            trailing_collapsed_rail: true,
            leading_flyout_open: false,
            trailing_flyout_open: false,
            active_sheet_history: Vec::new(),
            history_cursor: 0,
            kind_mru_sheets: Default::default(),
            quick_stats_cache: Default::default(),
            excluded_cell_counts: Default::default(),
            column_profiles: Default::default(),
            progress_modal: None,
            last_shell_layout: None,
            active_easter_egg: None,
        }
    }
}

/// Return `true` when any selectable `egui::Label` currently has an active text selection.
#[must_use]
pub fn has_label_text_selection(ctx: &egui::Context) -> bool {
    ctx.plugin::<egui::text_selection::LabelSelectionState>().lock().has_selection()
}

/// Resolve any sheet's display title by [`SheetId`] across all five folders.
#[must_use]
pub fn doc_sheet_title<'a>(doc: &'a curvebook_doc::ProjectDocument, id: &SheetId) -> Option<&'a str> {
    if let Some(ds) = doc.data_sheet(id) {
        return Some(ds.title.as_str());
    }
    if let Some(info) = doc.info_sheet(id) {
        return Some(info.title.as_str());
    }
    if let Some(rs) = doc.result_sheet(id) {
        return Some(rs.title());
    }
    if let Some(gs) = doc.graph_sheet(id) {
        return Some(gs.title.as_str());
    }
    doc.layout_sheet(id).map(|ls| ls.title.as_str())
}

impl EguiShellViewState {
    /// Whether an inspector edit or a canvas nudge is still waiting to be committed. Undo takes it back first.
    #[must_use]
    pub fn has_pending_edit(&self, doc: &curvebook_doc::ProjectDocument) -> bool {
        self.trailing_studio.has_effective_pending_edit(doc)
            || self.canvas_view.has_pending_nudge()
            || self.center_stage.secondary_canvas_view.has_pending_nudge()
    }

    /// Record an active sheet visit onto `< >` navigation history unless already at the cursor.
    pub fn record_active_sheet_visit(&mut self, sheet_id: &SheetId) {
        if let Some(current) = self.active_sheet_history.get(self.history_cursor)
            && current == sheet_id
        {
            return;
        }
        if self.history_cursor + 1 < self.active_sheet_history.len() {
            self.active_sheet_history.truncate(self.history_cursor + 1);
        }
        self.active_sheet_history.push(sheet_id.clone());
        self.history_cursor = self.active_sheet_history.len().saturating_sub(1);
    }

    /// Prune deleted sheets cleanly, adjust cursor for removed predecessors, collapse adjacent
    /// duplicates, and record `active_sheet_id` when missing from cursor.
    pub fn sync_history_with_document(&mut self, doc: &curvebook_doc::ProjectDocument) {
        let old_cursor = self.history_cursor;
        let mut new_history = Vec::with_capacity(self.active_sheet_history.len());
        let mut new_cursor = 0usize;
        let mut cursor_mapped = false;
        for (idx, id) in self.active_sheet_history.drain(..).enumerate() {
            if doc_sheet_title(doc, &id).is_none() {
                continue;
            }
            if new_history.last() != Some(&id) {
                new_history.push(id);
            }
            if idx <= old_cursor {
                new_cursor = new_history.len().saturating_sub(1);
                cursor_mapped = true;
            }
        }
        self.active_sheet_history = new_history;
        if self.active_sheet_history.is_empty() || !cursor_mapped {
            self.history_cursor = 0;
        } else {
            self.history_cursor = new_cursor.min(self.active_sheet_history.len() - 1);
        }
        if let Some(active) = doc.active_sheet_id.as_ref() {
            self.record_active_sheet_visit(active);
        }
        self.sync_kind_mru_with_document(doc);
    }

    /// Map [`SheetSection`](curvebook_doc::SheetSection) to its `[0..5)` index in [`Self::kind_mru_sheets`].
    #[must_use]
    pub const fn sheet_kind_index(section: curvebook_doc::SheetSection) -> usize {
        match section {
            curvebook_doc::SheetSection::Data => 0,
            curvebook_doc::SheetSection::Info => 1,
            curvebook_doc::SheetSection::Analyses => 2,
            curvebook_doc::SheetSection::Graphs => 3,
            curvebook_doc::SheetSection::Layouts => 4,
        }
    }

    /// Record `sheet_id` as the most-recently-visited sheet for its [`SheetSection`](curvebook_doc::SheetSection).
    pub fn record_kind_mru(&mut self, doc: &curvebook_doc::ProjectDocument, sheet_id: &SheetId) {
        if let Some(section) = doc.sheet_section(sheet_id) {
            self.kind_mru_sheets[Self::sheet_kind_index(section)] = Some(sheet_id.clone());
        }
    }

    /// Prune deleted/moved MRU entries against `doc` and record `doc.active_sheet_id` when present.
    pub fn sync_kind_mru_with_document(&mut self, doc: &curvebook_doc::ProjectDocument) {
        const SECTIONS: [curvebook_doc::SheetSection; 5] = [
            curvebook_doc::SheetSection::Data,
            curvebook_doc::SheetSection::Info,
            curvebook_doc::SheetSection::Analyses,
            curvebook_doc::SheetSection::Graphs,
            curvebook_doc::SheetSection::Layouts,
        ];
        for (idx, section) in SECTIONS.into_iter().enumerate() {
            if let Some(ref sid) = self.kind_mru_sheets[idx]
                && doc.sheet_section(sid) != Some(section)
            {
                self.kind_mru_sheets[idx] = None;
            }
        }
        if let Some(active) = doc.active_sheet_id.as_ref() {
            self.record_kind_mru(doc, active);
        }
    }

    /// Return the valid MRU [`SheetId`] for `section` if still present in `doc`.
    #[must_use]
    pub fn mru_sheet_for_kind(&self, doc: &curvebook_doc::ProjectDocument, section: curvebook_doc::SheetSection) -> Option<&SheetId> {
        let sid = self.kind_mru_sheets[Self::sheet_kind_index(section)].as_ref()?;
        (doc.sheet_section(sid) == Some(section)).then_some(sid)
    }

    /// Return `true` when stepping Back (`<`) moves to an earlier visited sheet.
    #[must_use]
    pub const fn can_go_back(&self) -> bool {
        self.history_cursor > 0 && !self.active_sheet_history.is_empty()
    }

    /// Return `true` when stepping Forward (`>`) moves to a newer visited sheet.
    #[must_use]
    pub const fn can_go_forward(&self) -> bool {
        self.history_cursor + 1 < self.active_sheet_history.len()
    }
}
