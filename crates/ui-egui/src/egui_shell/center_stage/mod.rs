//! 5-mode `CenterStage` orchestrator (`Welcome`, `ColumnGrid`, `InfoSheet`, `ResultSheet`,
//! `CanvasViewport`, `PortfolioGallery`, Split Comparison, Clamped `FloatingNote` overlays,
//! `QOL-7` bottom diagnostic/clipping/linked-region banners, and `chrono`-free Progress Modal;
//! `docs/planning/gui-layout-spec.md` §5, `R15.3`).

use curvebook_math::SafeClamp;
use std::collections::BTreeMap;

use curvebook_chart::preflight_check_scene;
use curvebook_doc::{FloatingNote, GraphSheet, ProjectDocument, SheetFolderKind, SheetId, TableArchetype};
use curvebook_text::expand_template_hooks;
use curvebook_tools::GridCellCoord;
use egui::{Color32, CornerRadius, FontId, Id, Key, Order, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::AssumptionDiagnosticBanner;
use crate::egui_shell::canvas_view::{CanvasViewContext, CanvasViewEguiState, render_canvas_view_for_sheet};
use crate::egui_shell::data_grid::{
    ColumnGridEguiState, ColumnGridRenderContext, DataGridScrollTarget, GridProfileTarget, render_data_grid_for_sheet_with_profiles,
};
use crate::egui_shell::info_view::{InfoViewEguiState, InfoViewRenderInput, render_info_view_for_sheet};
use crate::egui_shell::inspect_bridge::HybridCoexistenceDecision;
use crate::egui_shell::results_view::{
    ResultsViewEguiState, render_horizontal_line_comparison_popup, render_results_view_for_sheet_with_options, trigger_horizontal_line_comparison,
};
use crate::egui_shell::sheet_find_bar::{
    DataFindRequest, DataSheetFindMatch, FIND_INCREMENTAL_CELL_BUDGET, ResultFindRequest, SheetFindBarContext, find_data_sheet_matches_and_highlight,
    find_result_sheet_matches_and_highlight, render_sheet_find_bar, set_active_find_locale,
};
use crate::egui_shell::welcome_hub::render_welcome_hub;
use crate::egui_shell::widgets::dropdown;
use crate::egui_shell::{
    EguiShellViewState, FrameInspectEntryInput, FrameInspectMeta, LayoutMetrics, PendingUiIntents, ResponsiveShellLayout, SplitOrientation, Tokens,
    UiIntent, doc_sheet_title, rgba8_to_color32,
};
use crate::i18n::{tr, tr_or_fallback};
use crate::inspect::ZLayer;
use crate::workspace_nav::ActiveWorkspacePane;

use super::portfolio_gallery::GALLERY_DEFAULT_CARD_W_PT;
pub(super) use super::portfolio_gallery::compute_gallery_fit_zoom_pt;
pub use super::portfolio_gallery::{GalleryContextMenuState, GalleryInlineRenameState};

mod bottom_banner;
pub(crate) use bottom_banner::result_diagnostic_banner_key;
mod progress_modal;
pub(crate) use bottom_banner::quiet_result_note_text;
use progress_modal::render_progress_modal_if_open;
#[cfg(test)]
#[path = "tests.rs"]
mod floating_note_authoring_tests;
mod floating_notes;
mod split_stage;

use bottom_banner::{BottomBannerSpec, detect_bottom_banner, measure_bottom_banner_height_pt, render_bottom_banner};
#[cfg(test)]
use floating_notes::next_floating_note_color;
use floating_notes::{FloatingNotesSpec, active_sheet_floating_notes, collect_visible_floating_notes, render_floating_notes_overlay};
use split_stage::{compact_visible_slot, render_split_stage, resolve_split_orientation};

const MIN_SPLIT_RATIO: f32 = 0.15;
const MAX_SPLIT_RATIO: f32 = 0.85;
const DEFAULT_SPLIT_RATIO: f32 = 0.50;
const DATA_RESULTS_MIN_SPLIT_RATIO: f64 = 0.35;
const DATA_RESULTS_MAX_SPLIT_RATIO: f64 = 0.72;
const DATA_RESULTS_PADDING_PT: f32 = 16.0;
const SPLITTER_VISUAL_PT: f32 = 4.0;
const BOTTOM_BANNER_HEIGHT_PT: f32 = 32.0;
const FLOATING_NOTE_HEADER_H_PT: f32 = 26.0;
const FLOATING_NOTE_MIN_W_PT: f32 = 228.0;
const FLOATING_NOTE_MIN_H_PT: f32 = 76.0;
const FLOATING_NOTE_EDIT_MIN_H_PT: f32 = 140.0;
const FLOATING_NOTE_MARGIN_PT: f32 = 6.0;
/// Resolved presentation mode for the primary `CenterStage` pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CenterStageMode {
    /// No active project sheet (or launcher-only empty state): centered 3-pane `Welcome & Workspace Hub`.
    #[default]
    Welcome,
    /// Native virtualized `egui` `Column` table sheet (`R15.2`).
    ColumnGrid,
    /// Native virtualized `egui` grid for `XY`, `Grouped`, `Contingency`, `Survival`,
    /// `PartsOfWhole`, `MultipleVariables`, and `Nested` tables (`R15.4`).
    DataGrid,
    /// Native structured `38% / 62%` metadata constants and project notes editor (`§8.4`).
    InfoSheet,
    /// Native multi-tab reactive `ResultSheet` analysis report viewer (`§8.10`).
    ResultSheet,
    /// Native async `ChartScene` (`GraphSheet`) or `LayoutScene` (`LayoutSheet`) viewport (`§8.11A`, §8.12).
    CanvasViewport,
    /// Multi-card `Portfolio Gallery` thumbnail & filter grid (`§5`).
    Gallery,
}

/// Active split-view pane slot for `F6` focus cycling (`§5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SplitPaneSlot {
    /// Left (or top `<720 pt`) split pane.
    #[default]
    Primary,
    /// Right (or bottom `<720 pt`) split pane.
    Secondary,
}

/// Non-blocking or blocking background operation progress overlay (`chrono`-free; §5).
#[derive(Debug, Clone, PartialEq)]
pub struct ProgressModalState {
    /// Concise title describing the active operation (e.g., `"Opening Project"`, `"Exporting SVG"`).
    pub operation_label: String,
    /// Secondary detail line (filename, sheet count, or step status).
    pub detail: String,
    /// Determinate `0.0..=1.0` completion fraction, or `None` for indeterminate animated sweep.
    pub progress_0_to_1: Option<f32>,
    /// Whether the user may request cancellation via the `Cancel` button.
    pub cancellable: bool,
    /// Set to `true` when the user clicks `Cancel` (`modal.progress.cancel`).
    pub cancel_requested: bool,
}

/// Inline markdown edit draft for an active [`FloatingNote`] card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloatingNoteEditDraft {
    pub sheet_id: SheetId,
    pub note_id: String,
    pub draft_text: String,
}

/// Persistent `egui_shell` workspace state owned by `CenterStage` (`R15.3`).
#[derive(Debug, Clone, PartialEq)]
pub struct CenterStageEguiState {
    /// `true` while the user is actively dragging the Split Comparison divider bar.
    pub split_dragging: bool,
    /// `(sheet_id, message_key)` pairs whose bottom non-blocking diagnostic/clipping/linked banner was explicitly dismissed.
    pub dismissed_banner_keys: Vec<(SheetId, String)>,
    /// Armed when a project is reopened (`project.open` / `project.restoreCheckpoint`) so a quiet,
    /// dismissible stale/linked-source rollup banner appears (`R36.10`, `DP6`). Strictly session-only.
    pub reopen_rollup_armed: bool,
    /// Whether the user explicitly dismissed the project reopen rollup banner in this session (`R36.10`).
    pub reopen_rollup_dismissed: bool,
    /// Armed when a `.prism`/`.pzfx` open crosses `external_default_handler_tip_at_open`.
    pub external_default_handler_tip_armed: bool,
    /// Persisted count of `.prism`/`.pzfx` files opened in CurveBook (saturating).
    pub external_scientific_open_count: u32,
    /// Open count at which the default-handler tip may next appear (`None` = permanently dismissed; default `Some(2)`).
    pub external_default_handler_tip_at_open: Option<u32>,
    /// Active drag state for a `FloatingNote` header move gesture.
    pub active_floating_note_drag: Option<(SheetId, usize)>,
    /// Most recent resolved [`CenterStageMode`] across settled frames.
    pub last_active_mode: CenterStageMode,
    /// Focused half inside Split Comparison (`F6` / click).
    pub focused_split_pane: SplitPaneSlot,
    /// Active floating-note `(sheet_id, note_id)` carrying keyboard/F6 focus.
    pub focused_floating_note_id: Option<(SheetId, String)>,
    /// Split fraction clamped strictly to Spec §5 `[0.15, 0.85]`.
    pub split_ratio_override: Option<f32>,
    /// Snapshot of `app.split.ratio` used to detect external `ui.split.toggle` changes.
    pub last_seen_app_split_ratio: Option<f64>,
    /// Instant case-insensitive substring query filtering `Portfolio Gallery` cards.
    pub gallery_search: String,
    /// Desired thumbnail card width inside `Portfolio Gallery` (`120..=260 pt`).
    pub gallery_zoom_pt: f32,
    /// Repositioned `FloatingNote` top-left stage-relative coordinates keyed by `(sheet_id, note_id)`.
    pub note_positions_pt: BTreeMap<(SheetId, String), [f32; 2]>,
    /// Resized `FloatingNote` card dimensions keyed by `(sheet_id, note_id)`.
    pub note_sizes_pt: BTreeMap<(SheetId, String), [f32; 2]>,
    /// Local collapse state override keyed by `(sheet_id, note_id)`.
    pub note_collapsed: BTreeMap<(SheetId, String), bool>,
    /// Viewport-pinned state keyed by `(sheet_id, note_id)`.
    pub note_pinned: BTreeMap<(SheetId, String), bool>,
    /// Active resize corner gesture for a `FloatingNote` card.
    pub active_floating_note_resize: Option<(SheetId, usize)>,
    /// Active inline markdown edit draft for a `FloatingNote` card.
    pub editing_floating_note: Option<FloatingNoteEditDraft>,
    /// Pending initial keyboard focus request when a `FloatingNote` card enters inline edit mode.
    pub pending_floating_note_edit_focus: Option<(SheetId, String)>,
    /// Last `app.mutation_seq()` reconciled against local `FloatingNote` drag/resize/collapse caches.
    pub last_note_sync_mutation_seq: Option<u64>,
    /// Independent `DataGrid` view state when the secondary split pane displays a `DataSheet` (`R20.3`).
    pub secondary_column_grid: ColumnGridEguiState,
    /// Independent `InfoSheet` view state when the secondary split pane displays an `InfoSheet`.
    pub secondary_info_view: InfoViewEguiState,
    /// Independent `ResultSheet` view state when the secondary split pane displays a `ResultSheet`.
    pub secondary_results_view: ResultsViewEguiState,
    /// Independent viewport state when the secondary split pane displays a `GraphSheet`/`LayoutSheet`.
    pub secondary_canvas_view: CanvasViewEguiState,
    /// Sheet whose bottom banner `[Why?]` details drawer is expanded.
    pub banner_details_open: Option<SheetId>,
    /// Last active grid coordinate mirrored into two-way point brushing.
    pub last_synced_grid_coord: Option<GridCellCoord>,
    /// Anchor sheet ID for contiguous `Shift+Click` selection inside `Portfolio Gallery`.
    pub gallery_anchor_id: Option<SheetId>,
    /// Tracks whether `app.grid.formula_bar.active` was open on the previous pass (for initial focus).
    pub last_formula_bar_active: bool,
    /// Last `(primary, secondary)` sheet pair rendered in Split Comparison (`R20.13` initial ratio).
    pub last_split_pair: Option<(SheetId, SheetId)>,
    /// Split pair awaiting content-aware initial `Data || Results` split ratio computation.
    pub auto_ratio_pending_pair: Option<(SheetId, SheetId)>,
    /// Split pair whose ratio was manually adjusted by the user (preserved against auto-sizing).
    pub manual_ratio_pair: Option<(SheetId, SheetId)>,
    /// Most recent `DataSheet` ID active in the workspace (disambiguates `app.grid` header coordinate ownership).
    pub last_active_data_sheet_id: Option<SheetId>,
    /// Last synced gallery search string used to reconcile direct test/intent mutations cleanly.
    pub last_synced_gallery_search: String,
    /// Folders collapsed inside `Portfolio Gallery` `All` view (`NavigatorOrder` / `Type` sorts).
    pub gallery_collapsed_sections: Vec<SheetFolderKind>,
    /// Keyboard-focused card sheet ID inside `Portfolio Gallery`.
    pub gallery_focused_id: Option<SheetId>,
    /// Last measured stage width in points for footer `Fit` zoom calculations.
    pub gallery_last_stage_w_pt: f32,
    /// Open right-click card context menu inside `Portfolio Gallery`.
    pub gallery_context_menu: Option<GalleryContextMenuState>,
    /// Active inline rename editor for a gallery card.
    pub gallery_renaming: Option<GalleryInlineRenameState>,
    /// Memoized Portfolio Gallery cards keyed by `(mutation_seq, filter, query, sort, family_only, active_id)` (`CB-464`).
    pub gallery_cards_cache: Option<(GalleryCardsCacheKey, std::sync::Arc<Vec<crate::workspace_nav::PortfolioCard>>)>,
    /// `true` when workspace focus entered via keyboard navigation (`F6`/`Tab`), cleared on mouse clicks (`V2.6`, `V7.3`).
    pub keyboard_focus_visible: bool,
    /// Bounded queue of `Live::Polite` AccessKit announcements for async completions and workspace status notices (`I9.4`, `R36.11`).
    pub live_announcements: super::canvas_view::a11y_spatial::LiveRegionQueue,
    /// Most recent `StatusNotice::event_id` announced via the center-stage live region.
    pub last_announced_notice_event_id: Option<u64>,
    /// Most recent `status_banner` text announced via the center-stage live region.
    pub last_announced_status_banner: Option<String>,
}

/// Cache key for memoizing `PortfolioCard` builds in [`CenterStageEguiState`] (`CB-464`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryCardsCacheKey {
    pub mutation_seq: u64,
    pub filter_folder: Option<SheetFolderKind>,
    pub search_query: String,
    pub sort_order: crate::workspace_nav::GallerySortOrder,
    pub current_family_only: bool,
    pub active_sheet_id: Option<SheetId>,
}

impl CenterStageEguiState {
    /// Count one `.prism`/`.pzfx` open (saturating) and arm the default-handler tip banner on macOS
    /// and Windows once the count reaches `external_default_handler_tip_at_open` (`Some(2)`
    /// initially, `+5` after "Remind me later", `None` after "Don't ask again"). Other commands are
    /// not counted.
    pub(crate) fn record_external_scientific_open(&mut self, command_id: &str) {
        if !matches!(command_id, "table.importPrism" | "table.importPzfx") {
            return;
        }
        self.external_scientific_open_count = self.external_scientific_open_count.saturating_add(1);
        if cfg!(any(target_os = "macos", target_os = "windows"))
            && self.external_default_handler_tip_at_open.is_some_and(|n| self.external_scientific_open_count >= n)
        {
            self.external_default_handler_tip_armed = true;
        }
    }
}

impl Default for CenterStageEguiState {
    fn default() -> Self {
        Self {
            split_dragging: false,
            dismissed_banner_keys: Vec::new(),
            reopen_rollup_armed: false,
            reopen_rollup_dismissed: false,
            external_default_handler_tip_armed: false,
            external_scientific_open_count: 0,
            external_default_handler_tip_at_open: Some(2),
            active_floating_note_drag: None,
            last_active_mode: CenterStageMode::default(),
            focused_split_pane: SplitPaneSlot::Primary,
            focused_floating_note_id: None,
            split_ratio_override: None,
            last_seen_app_split_ratio: None,
            gallery_search: String::new(),
            gallery_zoom_pt: GALLERY_DEFAULT_CARD_W_PT,
            note_positions_pt: BTreeMap::new(),
            note_sizes_pt: BTreeMap::new(),
            note_collapsed: BTreeMap::new(),
            note_pinned: BTreeMap::new(),
            active_floating_note_resize: None,
            editing_floating_note: None,
            pending_floating_note_edit_focus: None,
            last_note_sync_mutation_seq: None,
            secondary_column_grid: ColumnGridEguiState::default(),
            secondary_info_view: InfoViewEguiState::default(),
            secondary_results_view: ResultsViewEguiState::default(),
            secondary_canvas_view: CanvasViewEguiState::default(),
            banner_details_open: None,
            last_synced_grid_coord: None,
            gallery_anchor_id: None,
            last_formula_bar_active: false,
            last_split_pair: None,
            auto_ratio_pending_pair: None,
            manual_ratio_pair: None,
            last_active_data_sheet_id: None,
            last_synced_gallery_search: String::new(),
            gallery_collapsed_sections: Vec::new(),
            gallery_focused_id: None,
            gallery_last_stage_w_pt: 720.0,
            gallery_context_menu: None,
            gallery_renaming: None,
            gallery_cards_cache: None,
            keyboard_focus_visible: false,
            live_announcements: super::canvas_view::a11y_spatial::LiveRegionQueue::default(),
            last_announced_notice_event_id: None,
            last_announced_status_banner: None,
        }
    }
}

/// Per-frame environment context passed into [`render_center_stage`].
#[derive(Debug, Clone, Copy)]
pub struct CenterStageContext<'a> {
    /// Active semantic theme tokens & spacing metrics.
    pub tokens: &'a Tokens,
    /// Hybrid coexistence decision governing legacy vs native pane routing.
    pub decision: &'a HybridCoexistenceDecision,
    /// Responsive shell geometry computed by `LayoutMetrics::solve_shell_layout`.
    pub layout: ResponsiveShellLayout,
    /// Outer workspace focus pane from `UiApp::nav.active_pane`.
    pub focused_pane: ActiveWorkspacePane,
    /// `false` when a top-level modal backdrop blocks underlying interactions.
    pub enabled: bool,
}

/// Per-frame geometry & interaction summary returned by [`render_center_stage`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CenterStageFrameReport {
    /// Bounds of the primary (or sole) stage pane in logical points.
    pub primary_rect_pt: Option<egui::Rect>,
    /// Bounds of the secondary split pane in logical points, if split comparison is active.
    pub secondary_rect_pt: Option<egui::Rect>,
    /// Active scrollbar rect reported for non-overlap verification.
    pub scrollbar_rect_pt: Option<egui::Rect>,
    /// Bounds of the bottom-edge `28–36 pt` `QOL-7` banner when visible.
    pub diagnostic_banner_rect_pt: Option<egui::Rect>,
    /// `true` when the active CenterStage mode rendered natively in `egui` (rather than deferred).
    pub handled_natively: bool,
    /// `true` when the non-exported Canvas Grid alignment overlay was painted on `paper_rect`.
    pub grid_overlay_shown: bool,
}

fn record_region_meta(meta: &mut FrameInspectMeta, ui: &egui::Ui, resp: &egui::Response, input: FrameInspectEntryInput<'_>) {
    meta.record_response(ui, resp, input);
}

pub(super) fn inspect_input<'a>(
    widget_id: &'a str,
    role: &'a str,
    label: &'a str,
    command_id: Option<&'a str>,
    value: Option<serde_json::Value>,
    enabled: bool,
    z_layer: ZLayer,
) -> FrameInspectEntryInput<'a> {
    FrameInspectEntryInput {
        widget_id,
        role,
        label,
        command_id,
        value,
        enabled,
        disabled_reason: (!enabled).then_some("Blocked by modal"),
        z_layer,
        ellipsized: false,
        full_label: None,
    }
}

/// Resolve which [`CenterStageMode`] owns the primary stage pane for `(app, views)`.
#[must_use]
pub fn resolve_center_stage_mode(app: &UiApp, views: &EguiShellViewState) -> CenterStageMode {
    let doc = app.document();
    if app.nav.gallery.open {
        return CenterStageMode::Gallery;
    }
    if views.launcher_open || app.nav.welcome.open || doc.total_sheet_count() == 0 {
        return CenterStageMode::Welcome;
    }
    doc.active_sheet_id.as_ref().map_or(CenterStageMode::Welcome, |id| mode_for_sheet(doc, id))
}

fn mode_for_sheet(doc: &ProjectDocument, sheet_id: &SheetId) -> CenterStageMode {
    if let Some(ds) = doc.data_sheet(sheet_id) {
        if matches!(ds.archetype, TableArchetype::Column(_)) { CenterStageMode::ColumnGrid } else { CenterStageMode::DataGrid }
    } else if doc.info_sheet(sheet_id).is_some() {
        CenterStageMode::InfoSheet
    } else if doc.result_sheet(sheet_id).is_some() {
        CenterStageMode::ResultSheet
    } else if doc.graph_sheet(sheet_id).is_some() || doc.layout_sheet(sheet_id).is_some() {
        CenterStageMode::CanvasViewport
    } else {
        CenterStageMode::Welcome
    }
}

/// Render `CenterStage`: single or split modes, `PortfolioGallery`, `F6` pane focus ring,
/// clamped `FloatingNote` overlays, bottom `28–36 pt` banners, and `chrono`-free progress modal.
pub fn render_center_stage(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    ctx_in: CenterStageContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> CenterStageFrameReport {
    let mut report = CenterStageFrameReport::default();
    let stage_rect = ui.available_rect_before_wrap();
    if !stage_rect.is_positive() {
        render_progress_modal_if_open(ui, app, views, ctx_in.tokens, meta);
        return report;
    }

    ensure_solid_stage_scrollbars(ui, ctx_in.tokens);
    let mode = resolve_center_stage_mode(app, views);
    views.center_stage.last_active_mode = mode;

    let doc = app.document();
    let active_sheet_id = doc.active_sheet_id.clone();
    if let Some(aid) = active_sheet_id.as_ref().filter(|id| doc.data_sheet(id).is_some()) {
        views.center_stage.last_active_data_sheet_id = Some(aid.clone());
    } else if let Some(prev_ds) = views.center_stage.last_active_data_sheet_id.as_ref()
        && doc.data_sheet(prev_ds).is_none()
    {
        views.center_stage.last_active_data_sheet_id = None;
    }

    let split_active = app.split.enabled && !matches!(mode, CenterStageMode::Welcome | CenterStageMode::Gallery);
    if !split_active {
        views.center_stage.last_split_pair = None;
        views.center_stage.auto_ratio_pending_pair = None;
        views.center_stage.manual_ratio_pair = None;
    }

    let modal_blocked = !ctx_in.enabled || views.progress_modal.is_some();
    let stage_enabled = !modal_blocked;

    // Reserve bottom 32 pt for QOL-7 banner when visible so scrollbars and footer stay unoccluded.
    // In split view, the primary pane's sheet owns the singleton bottom banner.
    let banner_sheet_id = if split_active { app.split.resolve_sheets(doc).0.or_else(|| active_sheet_id.clone()) } else { active_sheet_id.clone() };
    let banner_kind = if !matches!(mode, CenterStageMode::Welcome | CenterStageMode::Gallery) {
        detect_bottom_banner(ui.ctx(), app, views, ctx_in.layout, banner_sheet_id.as_ref())
    } else {
        None
    };

    let (work_rect, banner_rect) = if let Some(ref banner) = banner_kind
        && stage_rect.height() >= 120.0
    {
        let banner_h = measure_bottom_banner_height_pt(ui.ctx(), app, banner, stage_rect.width(), ctx_in.tokens);
        let top = Rect::from_min_max(stage_rect.min, pos2(stage_rect.right(), (stage_rect.bottom() - banner_h).max(stage_rect.top())));
        let bot = Rect::from_min_max(pos2(stage_rect.left(), top.bottom()), stage_rect.max);
        (top, Some(bot))
    } else {
        (stage_rect, None)
    };

    let split_orientation = resolve_split_orientation(work_rect, &ctx_in.tokens.metrics);
    let had_pane_cycle_intent =
        intents.intents().iter().any(|intent| matches!(intent, UiIntent::UiCommand { command_id, .. } if command_id == "ui.pane.cycle"));
    let wants_kbd = ui.ctx().egui_wants_keyboard_input();
    let (any_pointer_click, kbd_focus_nav) = ui.ctx().input(|i| {
        let clicked = i.pointer.any_pressed() || i.pointer.any_click();
        let kbd_nav = i.key_pressed(Key::F6) || (!wants_kbd && i.key_pressed(Key::Tab));
        (clicked, kbd_nav)
    });
    if any_pointer_click {
        views.center_stage.keyboard_focus_visible = false;
    }
    if had_pane_cycle_intent || kbd_focus_nav {
        views.center_stage.keyboard_focus_visible = true;
    }
    sync_open_edits_to_shown_tables(app, views, mode, split_active, split_orientation, intents);
    if mode == CenterStageMode::Welcome
        && stage_enabled
        && (had_pane_cycle_intent
            || crate::egui_shell::ui_kit::consume_key_if_ctx(ui.ctx(), true, egui::Modifiers::NONE, Key::F6)
            || crate::egui_shell::ui_kit::consume_key_if_ctx(ui.ctx(), true, egui::Modifiers::SHIFT, Key::F6))
    {
        views.welcome_hub.focus_requested = true;
    }
    let mut rcx = super::ShellRenderCtx::new(app, ctx_in.tokens, meta, intents, ZLayer::Workspace);
    handle_f6_split_and_note_focus(ui, &mut rcx, views, &ctx_in, split_active, split_orientation, active_sheet_id.as_ref());
    let sheet_find_sync = sync_sheet_find_before_stage(ui.ctx(), rcx.app, views, mode, active_sheet_id.as_ref(), rcx.intents);

    if mode == CenterStageMode::Gallery {
        report.primary_rect_pt = Some(work_rect);
        report.handled_natively = true;
        let mut gal_io = super::portfolio_gallery::GalleryFrameIo { views, meta: rcx.meta, intents: rcx.intents };
        report.scrollbar_rect_pt = super::portfolio_gallery::render_portfolio_gallery(ui, rcx.app, work_rect, rcx.tokens, stage_enabled, &mut gal_io);
        draw_focus_ring_if_active(
            ui,
            work_rect,
            rcx.tokens,
            views.center_stage.keyboard_focus_visible && ctx_in.focused_pane == ActiveWorkspacePane::MainCanvasOrGrid,
        );
        render_progress_modal_if_open(ui, rcx.app, views, rcx.tokens, rcx.meta);
        return report;
    }

    if split_active {
        render_split_stage(ui, &mut rcx, views, &ctx_in, work_rect, stage_enabled, &mut report);
    } else {
        let single_click_in_pane = stage_enabled
            && mode != CenterStageMode::Welcome
            && ui
                .input(|i| (i.pointer.primary_pressed() || i.pointer.primary_clicked()).then(|| i.pointer.interact_pos()).flatten())
                .is_some_and(|p| work_rect.contains(p) && ui.ctx().layer_id_at(p).is_none_or(|l| l.order <= ui.layer_id().order));
        if single_click_in_pane && ctx_in.focused_pane != ActiveWorkspacePane::MainCanvasOrGrid {
            rcx.intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::MainCanvasOrGrid });
        }
        let pane_focused = stage_enabled && (ctx_in.focused_pane == ActiveWorkspacePane::MainCanvasOrGrid || single_click_in_pane);
        report.primary_rect_pt = Some(work_rect);
        let mut pane_ui = ui.new_child(egui::UiBuilder::new().max_rect(work_rect).layout(egui::Layout::top_down(egui::Align::Min)));
        pane_ui.set_clip_rect(work_rect);
        render_single_pane_mode(
            &mut pane_ui,
            &mut rcx,
            views,
            SinglePaneTarget {
                mode,
                sheet_id: active_sheet_id.as_ref(),
                slot: SplitPaneSlot::Primary,
                allow_formula_bar: true,
                enabled: stage_enabled,
                pane_focused,
            },
            &ctx_in,
            &mut report,
        );
        draw_focus_ring_if_active(
            ui,
            work_rect,
            ctx_in.tokens,
            views.center_stage.keyboard_focus_visible
                && !single_click_in_pane
                && ctx_in.focused_pane == ActiveWorkspacePane::MainCanvasOrGrid
                && mode != CenterStageMode::Welcome,
        );
    }

    if let (Some(banner), Some(b_rect)) = (banner_kind, banner_rect) {
        report.diagnostic_banner_rect_pt = Some(b_rect);
        render_bottom_banner(
            ui,
            app,
            views,
            BottomBannerSpec { kind: &banner, rect: b_rect, tokens: ctx_in.tokens, enabled: stage_enabled },
            meta,
            intents,
        );
    }

    if mode != CenterStageMode::CanvasViewport {
        views.canvas_view.last_active_paper_sheet_id = None;
        views.canvas_view.last_paper_rect_pt = None;
        views.canvas_view.last_scene_size_pt = None;
    }

    if !matches!(mode, CenterStageMode::Welcome | CenterStageMode::Gallery) {
        let notes = collect_visible_floating_notes(doc, active_sheet_id.as_ref(), &views.center_stage.note_pinned);
        if !notes.is_empty() {
            render_floating_notes_overlay(
                ui,
                app,
                views,
                FloatingNotesSpec {
                    notes,
                    stage_bounds: work_rect,
                    tokens: ctx_in.tokens,
                    enabled: stage_enabled,
                    notes_pane_focused: ctx_in.focused_pane == ActiveWorkspacePane::FloatingNotes,
                },
                meta,
                intents,
            );
        }
    }

    if stage_enabled && let Some((is_data, is_result, match_count)) = sheet_find_sync {
        let sec_focused = app.split.enabled && views.center_stage.focused_split_pane == SplitPaneSlot::Secondary;
        let anchor_rect = if sec_focused { report.secondary_rect_pt.or(report.primary_rect_pt) } else { report.primary_rect_pt }.unwrap_or(work_rect);
        let still_open = render_sheet_find_bar(
            ui.ctx(),
            SheetFindBarContext { anchor_rect, is_data_sheet: is_data, is_result_sheet: is_result, match_count },
            &mut views.sheet_find,
            ctx_in.tokens,
            meta,
            intents,
        );
        if !still_open {
            clear_all_find_matches(views);
        }
    }

    sync_and_emit_center_stage_live_region(ui, app, views);
    render_progress_modal_if_open(ui, app, views, ctx_in.tokens, meta);
    report
}

fn sync_and_emit_center_stage_live_region(ui: &mut egui::Ui, app: &UiApp, views: &mut EguiShellViewState) {
    if let Some(notice) = app.canvas_dialogs.active_notice() {
        if views.center_stage.last_announced_notice_event_id != Some(notice.event_id) {
            views.center_stage.last_announced_notice_event_id = Some(notice.event_id);
            views.center_stage.last_announced_status_banner = Some(notice.message.clone());
            views.center_stage.live_announcements.push_polite("center_stage", notice.copy_text(), None);
        }
    } else if let Some(banner) = app.canvas_dialogs.status_banner.as_deref().map(str::trim).filter(|s| !s.is_empty())
        && views.center_stage.last_announced_status_banner.as_deref() != Some(banner)
    {
        views.center_stage.last_announced_status_banner = Some(banner.to_owned());
        views.center_stage.live_announcements.push_polite("center_stage", banner, None);
    }
    let desktop_host_owns_status_live =
        ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::NULL.with("cb.desktop_host_owns_status_live_region")).unwrap_or(false));
    let has_active_unannounced_status = app.canvas_dialogs.active_notice().is_some_and(|n| !n.announced)
        || (app.canvas_dialogs.active_notice().is_none() && app.canvas_dialogs.status_banner.as_deref().is_some_and(|s| !s.trim().is_empty()));
    let live_msg =
        if !desktop_host_owns_status_live && has_active_unannounced_status { views.center_stage.live_announcements.latest() } else { None };
    super::canvas_view::a11y_spatial::emit_polite_live_region(ui, "center_stage_status", crate::tr(&app.locale, "a11y.live_region.status"), live_msg);
}

fn clear_all_find_matches(views: &mut EguiShellViewState) {
    views.column_grid.active_find_matches = None;
    views.results_view.active_find_matches = None;
    views.center_stage.secondary_column_grid.active_find_matches = None;
    views.center_stage.secondary_results_view.active_find_matches = None;
}

fn sync_sheet_find_before_stage(
    ctx: &egui::Context,
    app: &UiApp,
    views: &mut EguiShellViewState,
    mode: CenterStageMode,
    active_sheet_id: Option<&SheetId>,
    intents: &mut PendingUiIntents,
) -> Option<(bool, bool, usize)> {
    if !views.sheet_find.open || matches!(mode, CenterStageMode::Welcome | CenterStageMode::Gallery) {
        clear_all_find_matches(views);
        return None;
    }

    let doc = app.document();
    let sec_focused = app.split.enabled && views.center_stage.focused_split_pane == SplitPaneSlot::Secondary;
    let target_sheet_id = if app.split.enabled { app.split.focused_pane_sheet(doc, sec_focused) } else { active_sheet_id.cloned() };
    let Some(sheet_id) = target_sheet_id.as_ref() else {
        clear_all_find_matches(views);
        return None;
    };
    let is_data = doc.data_sheet(sheet_id).is_some();
    let is_result = doc.result_sheet(sheet_id).is_some();
    if !is_data && !is_result {
        clear_all_find_matches(views);
        return None;
    }

    if views.sheet_find.last_sheet_id.as_ref() != Some(sheet_id) {
        views.sheet_find.last_sheet_id = Some(sheet_id.clone());
        views.sheet_find.active_match_index = 0;
        views.sheet_find.pending_scroll_to_active = true;
    }

    clear_all_find_matches(views);
    if is_data && let Some(ds) = doc.data_sheet(sheet_id) {
        let _ = set_active_find_locale(sheet_id, &app.locale_preset);
        let req = DataFindRequest {
            mutation_seq: app.mutation_seq(),
            query: &views.sheet_find.query,
            match_case: views.sheet_find.match_case,
            match_entire_cell: views.sheet_find.match_entire_cell,
            locale_preset: &app.locale_preset,
            active_match_index: views.sheet_find.active_match_index,
            cell_budget: Some(FIND_INCREMENTAL_CELL_BUDGET),
        };
        let (found, highlight, scan_complete) = find_data_sheet_matches_and_highlight(ds, &req);
        if !scan_complete {
            ctx.request_repaint();
        }
        views.sheet_find.sync_match_count_with_truncated(found.matches.len(), found.truncated);
        let target_grid = if sec_focused { &mut views.center_stage.secondary_column_grid } else { &mut views.column_grid };
        target_grid.active_find_matches = highlight;
        if views.sheet_find.pending_scroll_to_active {
            if let Some(active) = found.matches.get(views.sheet_find.active_match_index) {
                let target = match active {
                    DataSheetFindMatch::Cell(coord) => DataGridScrollTarget::Cell(*coord),
                    DataSheetFindMatch::ColumnTitle { col } => DataGridScrollTarget::ColumnTitle { col: *col },
                    DataSheetFindMatch::RowTitle { row } => DataGridScrollTarget::RowTitle { row: *row },
                };
                target_grid.scroll_to_target(target);
            }
            if scan_complete || !found.matches.is_empty() {
                views.sheet_find.pending_scroll_to_active = false;
            }
        }
        return Some((true, false, found.matches.len()));
    }

    if is_result && let Some(rs) = doc.result_sheet(sheet_id) {
        let _ = set_active_find_locale(sheet_id, &app.locale_preset);
        let target_res = if sec_focused { &mut views.center_stage.secondary_results_view } else { &mut views.results_view };
        let active_tab_idx = target_res.active_tab_for_sheet(sheet_id, rs.tabs.len(), app.canvas_dialogs.result_view.active_tab_index);
        let req = ResultFindRequest {
            mutation_seq: app.mutation_seq(),
            active_tab_idx,
            all_tabs: views.sheet_find.all_result_tabs,
            query: &views.sheet_find.query,
            match_case: views.sheet_find.match_case,
            match_entire_cell: views.sheet_find.match_entire_cell,
            active_match_index: views.sheet_find.active_match_index,
        };
        let (found, highlight) = find_result_sheet_matches_and_highlight(rs, &req);
        views.sheet_find.sync_match_count_with_truncated(found.matches.len(), found.truncated);
        target_res.active_find_matches = highlight;
        if views.sheet_find.pending_scroll_to_active {
            if let Some(active) = found.matches.get(views.sheet_find.active_match_index) {
                if active.tab_idx != active_tab_idx {
                    target_res.per_sheet_active_tab.insert(sheet_id.clone(), active.tab_idx);
                    if !sec_focused {
                        intents.push(UiIntent::SelectResultTab { index: active.tab_idx, sheet_id: Some(sheet_id.clone()) });
                    }
                }
                target_res.scroll_to_match(sheet_id.clone(), active.tab_idx, active.kind, active.row_idx, active.col_idx);
            }
            views.sheet_find.pending_scroll_to_active = false;
        }
        return Some((false, true, found.matches.len()));
    }

    None
}

fn ensure_solid_stage_scrollbars(ui: &mut egui::Ui, tokens: &Tokens) {
    super::ui_kit::apply_platform_scroll_style(ui, tokens);
}

fn draw_focus_ring_if_active(ui: &egui::Ui, rect: Rect, tokens: &Tokens, keyboard_focused: bool) {
    // V2.6 / V6.4 / V6.7 / V7.3: reserve the pixel-snapped 2 pt focus ring strictly for
    // keyboard pane focus (`F6` / `Tab`), never mouse clicks (`single_click_in_pane`).
    if keyboard_focused && rect.is_positive() {
        super::ui_kit::paint_focus_ring_snapped(ui.painter(), rect.shrink(1.0), CornerRadius::same(tokens.metrics.radius_sm), tokens);
    }
}

/// Commit any cell or title edit whose table is no longer drawn in its pane (another sheet was selected,
/// the split changed, or a gallery covers it), so no hidden editor keeps an uncommitted value.
fn sync_open_edits_to_shown_tables(
    app: &UiApp,
    views: &mut EguiShellViewState,
    mode: CenterStageMode,
    split_active: bool,
    orientation: SplitOrientation,
    intents: &mut PendingUiIntents,
) {
    let doc = app.document();
    let (primary, secondary) = if split_active {
        let (primary, secondary) = app.split.resolve_pane_sheets(doc);
        if orientation == SplitOrientation::CompactSinglePane {
            match compact_visible_slot(doc, primary.as_ref(), secondary.as_ref(), views.center_stage.focused_split_pane) {
                SplitPaneSlot::Primary => (primary, None),
                SplitPaneSlot::Secondary => (None, secondary),
            }
        } else {
            (primary, secondary)
        }
    } else if matches!(mode, CenterStageMode::Welcome | CenterStageMode::Gallery) {
        (None, None)
    } else {
        (doc.active_sheet_id.clone(), None)
    };
    views.column_grid.sync_edit_to_shown_table(app, primary.as_ref(), intents);
    views.center_stage.secondary_column_grid.sync_edit_to_shown_table(app, secondary.as_ref(), intents);
}

fn handle_f6_split_and_note_focus(
    ui: &egui::Ui,
    rcx: &mut super::ShellRenderCtx<'_>,
    views: &mut EguiShellViewState,
    ctx_in: &CenterStageContext<'_>,
    split_active: bool,
    split_orientation: SplitOrientation,
    active_sheet_id: Option<&SheetId>,
) {
    let app = rcx.app;
    let intents = &mut *rcx.intents;
    if !ctx_in.enabled {
        return;
    }

    let doc = app.document();
    let (primary_id, secondary_id) = app.split.resolve_pane_sheets(doc);
    let focus_slot = |slot: SplitPaneSlot, cs: &mut CenterStageEguiState, intents: &mut PendingUiIntents| {
        cs.focused_split_pane = slot;
        let target = match slot {
            SplitPaneSlot::Primary => primary_id.as_ref(),
            SplitPaneSlot::Secondary => secondary_id.as_ref(),
        };
        if let Some(sid) = target
            && doc.active_sheet_id.as_ref() != Some(sid)
        {
            intents.push_engine("sheet.select", json!({ "sheet_id": sid.as_str(), "mode": "family" }));
        }
        ui.ctx().request_repaint();
    };
    let both_panes_visible = split_active && split_orientation != SplitOrientation::CompactSinglePane;

    let mut cycle_reverse: Option<bool> = None;
    let mut found_cycle = false;
    for intent in intents.intents() {
        if let UiIntent::UiCommand { command_id, params } = intent
            && command_id == "ui.pane.cycle"
        {
            found_cycle = true;
            cycle_reverse = Some(params.get("reverse").and_then(serde_json::Value::as_bool).unwrap_or(false));
        }
    }

    let dismiss_formula_bar = |ui: &egui::Ui, intents: &mut PendingUiIntents| {
        let te_id = Id::unique("formula_bar.input");
        ui.ctx().memory_mut(|m| {
            if m.focused() == Some(te_id) {
                m.surrender_focus(te_id);
            }
        });
        if app.grid.formula_bar.active {
            intents.push(UiIntent::CancelFormulaBar);
        }
    };

    if found_cycle {
        views.column_grid.commit_open_edit(app, intents);
        views.center_stage.secondary_column_grid.commit_open_edit(app, intents);
        dismiss_formula_bar(ui, intents);
        if !both_panes_visible {
            return;
        }
        let reverse = cycle_reverse.unwrap_or(false);
        if ctx_in.focused_pane == ActiveWorkspacePane::MainCanvasOrGrid {
            let next_slot = match (views.center_stage.focused_split_pane, reverse) {
                (SplitPaneSlot::Primary, false) => Some(SplitPaneSlot::Secondary),
                (SplitPaneSlot::Secondary, true) => Some(SplitPaneSlot::Primary),
                _ => None,
            };
            if let Some(slot) = next_slot {
                focus_slot(slot, &mut views.center_stage, intents);
                strip_pane_cycle_intent(intents);
            }
        } else if reverse && ctx_in.focused_pane == ActiveWorkspacePane::Inspector {
            focus_slot(SplitPaneSlot::Secondary, &mut views.center_stage, intents);
        } else if !reverse
            && (ctx_in.focused_pane == ActiveWorkspacePane::FamilyStrip
                || (ctx_in.focused_pane == ActiveWorkspacePane::Navigator && !app.is_workspace_pane_visible(ActiveWorkspacePane::FamilyStrip)))
        {
            focus_slot(SplitPaneSlot::Primary, &mut views.center_stage, intents);
        }
        return;
    }

    // Standalone `render_center_stage` fallback when outer `inspect_bridge` shortcut handler wasn't run.
    let (f6_pressed, shift_held) = if crate::egui_shell::ui_kit::consume_key_if_ctx(ui.ctx(), true, egui::Modifiers::SHIFT, Key::F6) {
        (true, true)
    } else if crate::egui_shell::ui_kit::consume_key_if_ctx(ui.ctx(), true, egui::Modifiers::NONE, Key::F6) {
        (true, false)
    } else {
        (false, false)
    };
    if !f6_pressed {
        return;
    }
    // F6 leaves the table, so an open cell, title, or formula-bar edit is settled first.
    views.column_grid.commit_open_edit(app, intents);
    views.center_stage.secondary_column_grid.commit_open_edit(app, intents);
    dismiss_formula_bar(ui, intents);

    let has_notes = active_sheet_id.is_some_and(|id| !active_sheet_floating_notes(doc, id).is_empty());
    if ctx_in.focused_pane == ActiveWorkspacePane::MainCanvasOrGrid {
        if both_panes_visible {
            if !shift_held && views.center_stage.focused_split_pane == SplitPaneSlot::Primary {
                focus_slot(SplitPaneSlot::Secondary, &mut views.center_stage, intents);
            } else if shift_held && views.center_stage.focused_split_pane == SplitPaneSlot::Secondary {
                focus_slot(SplitPaneSlot::Primary, &mut views.center_stage, intents);
            } else if !shift_held && has_notes {
                intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::FloatingNotes });
            } else {
                intents.push_ui("ui.pane.cycle", json!({ "reverse": shift_held }));
            }
        } else if !shift_held && has_notes {
            intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::FloatingNotes });
        } else if !shift_held {
            intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::Inspector });
        } else {
            intents.push_ui("ui.pane.cycle", json!({ "reverse": true }));
        }
    } else if ctx_in.focused_pane == ActiveWorkspacePane::FloatingNotes {
        if both_panes_visible {
            let target = if shift_held { SplitPaneSlot::Secondary } else { SplitPaneSlot::Primary };
            focus_slot(target, &mut views.center_stage, intents);
        }
        intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::MainCanvasOrGrid });
    }
}

fn strip_pane_cycle_intent(intents: &mut PendingUiIntents) {
    let preserved: Vec<UiIntent> = intents
        .intents()
        .iter()
        .filter(|intent| !matches!(intent, UiIntent::UiCommand { command_id, .. } if command_id == "ui.pane.cycle"))
        .cloned()
        .collect();
    intents.clear();
    for intent in preserved {
        intents.push(intent);
    }
}

struct SinglePaneTarget<'a> {
    mode: CenterStageMode,
    sheet_id: Option<&'a SheetId>,
    slot: SplitPaneSlot,
    allow_formula_bar: bool,
    enabled: bool,
    pane_focused: bool,
}

fn render_single_pane_mode(
    ui: &mut egui::Ui,
    rcx: &mut super::ShellRenderCtx<'_>,
    views: &mut EguiShellViewState,
    target: SinglePaneTarget<'_>,
    ctx_in: &CenterStageContext<'_>,
    report: &mut CenterStageFrameReport,
) {
    let SinglePaneTarget { mode, sheet_id, slot, allow_formula_bar, enabled, pane_focused } = target;
    let app = rcx.app;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    if mode != CenterStageMode::InfoSheet {
        let info_state = match slot {
            SplitPaneSlot::Primary => &mut views.info_view,
            SplitPaneSlot::Secondary => &mut views.center_stage.secondary_info_view,
        };
        info_state.flush_pending_edits(app.document(), &app.locale_preset, intents);
    }
    match mode {
        CenterStageMode::Welcome => {
            report.handled_natively = true;
            let _ = render_welcome_hub(ui, app, &mut views.welcome_hub, ctx_in.tokens, enabled, meta, intents);
        }
        CenterStageMode::ColumnGrid | CenterStageMode::DataGrid => {
            report.handled_natively = true;
            if allow_formula_bar {
                render_mv_formula_bar_if_active(
                    ui,
                    app,
                    views,
                    FormulaBarPane { sheet_id, tokens: ctx_in.tokens, enabled, pane_focused },
                    meta,
                    intents,
                );
            }
            let (grid_state, pane_salt) = match slot {
                SplitPaneSlot::Primary => (&mut views.column_grid, "primary"),
                SplitPaneSlot::Secondary => (&mut views.center_stage.secondary_column_grid, "secondary"),
            };
            let grid_rep = render_data_grid_for_sheet_with_profiles(
                ui,
                app,
                GridProfileTarget { sheet_id, profile_cache: Some(&mut views.column_profiles) },
                grid_state,
                ColumnGridRenderContext::new(ctx_in.tokens, !enabled || ctx_in.decision.blocks_egui_grid)
                    .with_pane_salt(pane_salt)
                    .with_pane_focused(pane_focused),
                meta,
                intents,
            );
            report.scrollbar_rect_pt = grid_rep.vertical_scrollbar_rect_pt.or(grid_rep.horizontal_scrollbar_rect_pt).or(report.scrollbar_rect_pt);
        }
        CenterStageMode::InfoSheet => {
            report.handled_natively = true;
            let info_state = match slot {
                SplitPaneSlot::Primary => &mut views.info_view,
                SplitPaneSlot::Secondary => &mut views.center_stage.secondary_info_view,
            };
            let _ = render_info_view_for_sheet(ui, InfoViewRenderInput { app, sheet_id, tokens: ctx_in.tokens, enabled }, info_state, meta, intents);
        }
        CenterStageMode::ResultSheet => {
            report.handled_natively = true;
            let res_state = match slot {
                SplitPaneSlot::Primary => &mut views.results_view,
                SplitPaneSlot::Secondary => &mut views.center_stage.secondary_results_view,
            };
            let mut res_rcx = super::ShellRenderCtx::new(app, ctx_in.tokens, meta, intents, ZLayer::Workspace);
            let res_rep = render_results_view_for_sheet_with_options(
                ui,
                &mut res_rcx,
                sheet_id,
                res_state,
                Some(&mut views.excluded_cell_counts),
                super::results_view::ResultsViewOptions { enabled, pane_focused, suppress_nl_banner: true },
            );
            if report.scrollbar_rect_pt.is_none() {
                report.scrollbar_rect_pt = res_rep.scrollbar_rect_pt;
            }
        }
        CenterStageMode::CanvasViewport => {
            report.handled_natively = true;
            let preserve_inline_text_session = views.top_chrome.open_dropdown_id.as_deref().is_some_and(|id| id.starts_with("toolbar.text_"))
                || views.top_chrome.active_in_window_menu.is_some()
                || views.top_chrome.overflow_menu_open;
            let canvas_state = match slot {
                SplitPaneSlot::Primary => &mut views.canvas_view,
                SplitPaneSlot::Secondary => &mut views.center_stage.secondary_canvas_view,
            };
            let c_rep = render_canvas_view_for_sheet(
                ui,
                app,
                sheet_id,
                canvas_state,
                CanvasViewContext {
                    tokens: ctx_in.tokens,
                    enabled,
                    pane_focused,
                    is_secondary_split: slot == SplitPaneSlot::Secondary,
                    preserve_inline_text_session,
                },
                meta,
                intents,
            );
            report.grid_overlay_shown |= c_rep.grid_overlay_shown;
        }
        CenterStageMode::Gallery => {
            report.handled_natively = true;
        }
    }
}

struct FormulaBarPane<'a> {
    sheet_id: Option<&'a SheetId>,
    tokens: &'a Tokens,
    enabled: bool,
    pane_focused: bool,
}

fn render_mv_formula_bar_if_active(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    pane: FormulaBarPane<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FormulaBarPane { sheet_id: pane_sheet_id, tokens, enabled, pane_focused } = pane;
    let fb = &app.grid.formula_bar;
    if !fb.active {
        views.center_stage.last_formula_bar_active = false;
        return;
    }
    let doc = app.document();
    let Some(ds) = pane_sheet_id.and_then(|id| doc.data_sheet(id)) else {
        return;
    };
    let fb_matches_sheet = match fb.target_sheet_id.as_ref() {
        Some(tid) => tid == &ds.id,
        None => doc.active_sheet_id.as_ref() == Some(&ds.id) && matches!(ds.archetype, curvebook_doc::TableArchetype::MultipleVariables(_)),
    };
    if !fb_matches_sheet {
        return;
    }
    let ds_frozen = ds.frozen;

    let input_enabled = enabled && pane_focused && !ds_frozen;
    let has_target = fb.target_column.is_some() || !fb.target_title.trim().is_empty();
    let commit_enabled = input_enabled && has_target && fb.is_valid && fb.parse_error.is_none();
    let commit_reason = if !enabled {
        Some("modal dialog is active")
    } else if !pane_focused {
        Some("Pane is not focused.")
    } else if ds_frozen {
        Some("Data sheet is frozen (read-only).")
    } else if !has_target {
        Some("Formula bar is not active.")
    } else if fb.parse_error.is_some() {
        fb.parse_error.as_deref()
    } else if !fb.is_valid {
        Some("Formula cannot be empty or invalid.")
    } else {
        None
    };

    let te_id = Id::unique("formula_bar.input");
    let was_focused = ui.ctx().memory(|m| m.focused() == Some(te_id));
    if !pane_focused && was_focused {
        ui.ctx().memory_mut(|m| m.surrender_focus(te_id));
    }
    let enter_pressed = input_enabled && was_focused && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Enter);
    let esc_pressed = input_enabled
        && (was_focused || app.focus_widget_id.as_deref() == Some("formula_bar.input"))
        && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Escape);
    let tab_pressed = input_enabled
        && was_focused
        && !fb.completions.is_empty()
        && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Tab);

    egui::Frame::NONE.fill(tokens.surface_backdrop).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |bar| {
        bar.horizontal(|row| {
            let target_lbl = if fb.target_title.trim().is_empty() { "fx" } else { fb.target_title.as_str() };
            row.label(RichText::new(format!("fx ({target_lbl}) =")).small().strong().color(tokens.text_strong));

            let mut draft = fb.input.clone();
            let edit_w = (row.available_width() - 150.0).max(120.0);
            let mut edit = super::ui_kit::singleline_text_edit(&mut draft)
                .id(te_id)
                .desired_width(edit_w)
                .hint_text("= [Variable A] + [Variable B]")
                .lock_focus(true);
            if !input_enabled {
                edit = edit.interactive(false);
            }
            let edit_resp = super::ui_kit::input_border_scope(row, tokens, |ui| ui.add(edit));
            if pane_focused
                && (!views.center_stage.last_formula_bar_active || app.focus_widget_id.as_deref() == Some("formula_bar.input"))
                && input_enabled
                && row.ctx().memory(|m| m.focused().is_none())
            {
                edit_resp.request_focus();
            }
            let mut edit_meta = inspect_input(
                "formula_bar.input",
                "textbox",
                "Formula bar",
                None,
                Some(json!({
                    "active": fb.active,
                    "target_column": fb.target_column,
                    "target_title": fb.target_title,
                    "input": draft,
                    "is_valid": fb.is_valid,
                    "parse_error": fb.parse_error,
                })),
                input_enabled,
                ZLayer::Workspace,
            );
            edit_meta.disabled_reason = if !enabled {
                Some("modal dialog is active")
            } else if !pane_focused {
                Some("Pane is not focused.")
            } else if ds_frozen {
                Some("Data sheet is frozen (read-only).")
            } else {
                None
            };
            meta.record_response(row, &edit_resp, edit_meta);
            if draft != fb.input && input_enabled {
                intents.push(UiIntent::SetFormulaBarInput { text: draft });
            }
            if enter_pressed && input_enabled {
                intents.push(UiIntent::CommitFormulaBar);
            } else if esc_pressed && input_enabled {
                intents.push(UiIntent::CancelFormulaBar);
            } else if tab_pressed && input_enabled {
                intents.push(UiIntent::AcceptFormulaBarCompletion);
            }

            let apply_resp = row.add_enabled(
                commit_enabled,
                crate::egui_shell::ui_kit::egui_button(
                    row,
                    RichText::new("Apply").size(tokens.metrics.font_ui_body_pt),
                    crate::egui_shell::ui_kit::ButtonRole::Secondary,
                    false,
                ),
            );
            let mut apply_meta = inspect_input(
                "formula_bar.commit",
                "button",
                "Apply formula",
                Some("table.setCalculatedVariable"),
                Some(json!({ "target_column": fb.target_column, "is_valid": fb.is_valid, "parse_error": fb.parse_error })),
                commit_enabled,
                ZLayer::Workspace,
            );
            apply_meta.disabled_reason = commit_reason;
            meta.record_response(row, &apply_resp, apply_meta);
            if apply_resp.clicked() && commit_enabled {
                intents.push(UiIntent::CommitFormulaBar);
            }

            let cancel_resp = row.add_enabled(
                enabled,
                crate::egui_shell::ui_kit::egui_button(
                    row,
                    RichText::new("Cancel").size(tokens.metrics.font_ui_body_pt),
                    crate::egui_shell::ui_kit::ButtonRole::Secondary,
                    false,
                ),
            );
            let mut cancel_meta = inspect_input(
                "formula_bar.cancel",
                "button",
                "Cancel formula",
                None,
                Some(json!({ "active": fb.active })),
                enabled,
                ZLayer::Workspace,
            );
            cancel_meta.disabled_reason = (!enabled).then_some("modal dialog is active");
            meta.record_response(row, &cancel_resp, cancel_meta);
            if cancel_resp.clicked() && enabled {
                intents.push(UiIntent::CancelFormulaBar);
            }
        });
    });

    views.center_stage.last_formula_bar_active = true;
}
