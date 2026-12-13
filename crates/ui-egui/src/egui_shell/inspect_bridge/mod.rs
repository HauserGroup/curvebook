//! AccessKit + `FrameInspectMeta` -> `UiTreeSnapshot` bridge & Workspace Coexistence Arbiter (`R15.1`–`R15.5`).
//!
//! Coordinates native `egui` workspace surfaces and modal focus ownership, building settled
//! `ui.inspect` [`crate::inspect::UiTreeSnapshot`] output, enforcing `100%` `ZLayer::ModalBackdrop` outside
//! capture, and verifying AccessKit `Role::ScrollBar` non-overlap.

use curvebook_engine::EngineError;
use egui::{Pos2, Rect, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::egui_shell::fit_modal::is_nonlinear_fit_dialog_active;
use crate::egui_shell::power_studio::is_power_studio_dialog_active;
use crate::egui_shell::rasterizer::EguiScreenshotRegions;
use crate::egui_shell::stat_anova_modal::is_one_way_anova_dialog_active;
use crate::egui_shell::transform_modals::is_transform_edit_dialog_active;
use crate::egui_shell::{EguiShellViewState, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, UiIntentOutcome};
use crate::inspect::ZLayer;
use crate::interaction::ViewportMetrics;

mod input;
mod shell_frame;
mod snapshot;
#[cfg(test)]
mod tests;

pub(crate) use input::dispatch_gui_action;
pub use input::{
    ParsedInspectParams, ParsedPointerGestureParams, ParsedPressKeyParams, ParsedSwitchTabParams, ParsedSwitchTabTarget, ParsedTypeTextParams,
    PowerCurveHoverTarget, build_pointer_gesture_batches, build_press_key_batches, build_type_text_batches, clear_right_click_miss_context_menu,
    click_pos_batches, commit_active_grid_inline_edit, dispatch_egui_pointer_drag, ensure_widget_scrolled_into_view_state,
    execute_switch_tab_fallback, finalize_screenshot_payload_with_limit, find_non_grid_textbox_focus_center, find_switch_tab_widget_in_meta,
    format_pointer_gesture_result, format_press_key_result, format_type_text_result, is_grid_cell_widget_selected_without_inline_edit,
    parse_egui_key, parse_inspect_params, parse_pointer_gesture_params, parse_press_key_params, parse_switch_tab_params, parse_type_text_params,
    prepare_grid_type_text_target, resolve_power_curve_hover_target, resolve_widget_center_in_meta, resolve_widget_rect_in_meta, to_egui_modifiers,
    to_egui_pointer_button, try_switch_power_wizard_stage,
};
#[allow(unused_imports)]
pub(crate) use shell_frame::map_egui_key_to_shortcut_name;
#[cfg(any(test, feature = "test-support"))]
pub use shell_frame::{check_accesskit_scrollbar_non_overlap, render_minimal_shell_and_about};
pub(crate) use shell_frame::{consume_matching_shortcut, has_registered_shortcut, is_inline_canvas_text_editing};
pub use shell_frame::{render_egui_shell_frame, render_egui_shell_frame_with_host};
#[cfg(any(test, feature = "test-support"))]
pub use snapshot::physical_px_to_logical_pt;
pub use snapshot::{
    LiveInspectSnapshotInput, accesskit_role_to_inspect_role, build_live_ui_tree_snapshot, build_ui_tree_snapshot_from_egui,
    build_ui_tree_snapshot_from_egui_with_views, clipped_rect_to_bounds_px, inspect_live_egui_snapshot, logical_pt_to_physical_px,
};

/// Which modal surface currently holds focus & `ZLayer::ModalBackdrop` ownership (`R15.2+`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HybridModalSurface {
    /// No modal dialog open; center stage & chrome receive input normally.
    None,
    /// Standardized `egui` `Parameters: One-Way ANOVA` modal (`Case A`).
    EguiOneWayAnova,
    /// `egui` `Cmd/Ctrl+K` Command Palette modal overlay (`R15.3`).
    EguiCommandPalette,
    /// `egui` `About` modal (`R15.1` minimal shell parity + `app_modals`).
    EguiAbout,
    /// Native `egui` unsaved-changes confirmation dialog (`close_dialog_open` / `unsaved_changes_open`).
    HostUnsavedClose,
    /// Native `egui` `Manage Variables...` master-detail modal (`R15.4`).
    EguiManageVariables,
    /// Native `egui` 5-stage `Import & Paste Special` wizard / `ImportReshape` / `ConvertArchetype` (`R15.4`).
    EguiImportWizard,
    /// Native `egui` Transform / Baseline / MV Filter / Extract / Exclude modal (`R15.4`).
    EguiTransformModal,
    /// Native `egui` `Analyze...` picker modal (`R15.4`).
    EguiAnalyzeSheet,
    /// Native `egui` `DuplicateAnalysisPrompt` modal (`R15.4`).
    EguiDuplicateAnalysis,
    /// Native `egui` `ChangeDataAnalyzed` retargeting modal (`R15.4`).
    EguiChangeDataAnalyzed,
    /// Native `egui` statistical / GLM / Cox / PCA / PCR / Clustering / Survival / R9 modal (`R15.4`).
    EguiStatParams,
    /// Native `egui` 7-tab `Nonlinear Curve Fitting` modal (`R15.4`).
    EguiFitModal,
    /// Native `egui` 3-branch `Hook Constant` browser modal (`R15.4`).
    EguiHookPicker,
    /// Native `egui` 4-stage `Power & Sample Size Studio` (`R15.4`).
    EguiPowerStudio,
    /// Native `egui` Graph / Axes / Additional Ticks / Layout configuration modal (`R15.4`).
    EguiGraphModal,
    /// Native `egui` `Export Figure` / `Print` utility modal (`R15.4`).
    EguiAppModal,
    /// Native `egui` 4-category `Preferences` modal (`R15.4`).
    EguiPreferences,
    /// Native `egui` `Find & Replace` modal (`R15.4`).
    EguiFindReplace,
    /// Native `egui` Navigator sheet delete confirmation modal (`FA-SEC16-04`).
    EguiNavDeleteConfirm,
    /// Native `egui` blocking progress modal overlay (`AUD-08-15`).
    EguiProgressModal,
}

/// Shared metadata descriptor passed into [`finalize_egui_modal_response`].
#[derive(Debug, Clone, Copy)]
pub struct ModalCaptureSpec<'a> {
    pub widget_id: &'a str,
    pub title: &'a str,
    pub z_dialog: ZLayer,
}

/// Shared backdrop capture and dialog bounds emitted by [`finalize_egui_modal_response`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModalCaptureReport {
    pub dialog_rect_pt: Option<Rect>,
    pub outside_click_captured: bool,
    pub outside_wheel_captured: bool,
    pub resolved_test_banner: String,
}

fn modal_inspect_node(
    egui_id: egui::Id,
    widget_id: String,
    role: &str,
    label: String,
    unclipped_rect: Rect,
    clipped_rect: Rect,
    z_layer: ZLayer,
) -> FrameInspectNodeMeta {
    FrameInspectNodeMeta {
        egui_id,
        accesskit_id: egui_id.accesskit_id(),
        widget_id,
        role: role.to_owned(),
        label,
        command_id: None,
        value: None,
        enabled: true,
        disabled_reason: None,
        unclipped_rect,
        clipped_rect,
        z_layer,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    }
}

/// Record `modal.backdrop` + `dialog.*` into [`FrameInspectMeta`] and absorb outside clicks/wheel.
pub fn finalize_egui_modal_response<T>(
    ctx: &egui::Context,
    modal_resp: &egui::ModalResponse<T>,
    spec: ModalCaptureSpec<'_>,
    meta: &mut FrameInspectMeta,
) -> ModalCaptureReport {
    let viewport = ctx.content_rect();
    meta.record(modal_inspect_node(
        modal_resp.backdrop_response.id,
        String::from("modal.backdrop"),
        "backdrop",
        String::from("Modal Backdrop"),
        viewport,
        viewport,
        ZLayer::ModalBackdrop,
    ));

    let pointer_pos = ctx.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()));
    let dlg_rect = modal_resp.response.rect;
    let outside = pointer_pos.is_some_and(|p| !dlg_rect.contains(p));
    let outside_click_captured = modal_resp.backdrop_response.clicked()
        || (outside
            && (modal_resp.backdrop_response.secondary_clicked()
                || ctx.input(|i| {
                    i.pointer.primary_clicked()
                        || i.pointer.secondary_clicked()
                        || i.events.iter().any(|ev| matches!(ev, egui::Event::PointerButton { pos, pressed: false, .. } if !dlg_rect.contains(*pos)))
                })));

    let has_wheel = ctx.input(|i| i.smooth_scroll_delta.length_sq() > 0.0 || i.events.iter().any(|ev| matches!(ev, egui::Event::MouseWheel { .. })));
    let mut outside_wheel_captured = false;
    if has_wheel && (outside || !dlg_rect.is_positive()) {
        ctx.input_mut(|i| {
            i.smooth_scroll_delta = Vec2::ZERO;
            i.events.retain(|ev| !matches!(ev, egui::Event::MouseWheel { .. }));
        });
        outside_wheel_captured = true;
    }

    meta.record(modal_inspect_node(
        modal_resp.response.id,
        spec.widget_id.to_owned(),
        "dialog",
        spec.title.to_owned(),
        dlg_rect,
        meta.viewport_rect.intersect(dlg_rect),
        spec.z_dialog,
    ));

    ModalCaptureReport { dialog_rect_pt: Some(dlg_rect), outside_click_captured, outside_wheel_captured, resolved_test_banner: String::new() }
}

#[derive(Clone, PartialEq, Eq)]
struct CleanModalSnapshot {
    dialog: ActiveDialog,
    fingerprint: u64,
}

/// Snapshot the initial `ActiveDialog` state on open and dismiss on a backdrop click iff the
/// dialog is unchanged, permits clean dismissal (not a confirmation/destructive prompt), and no
/// child dropdown/popup is currently open (`#33`).
pub fn maybe_dismiss_clean_modal_on_backdrop(
    ctx: &egui::Context,
    app: &UiApp,
    backdrop_clicked: bool,
    intents: &mut super::PendingUiIntents,
) -> bool {
    let key = egui::Id::unique("cb_clean_modal_snapshot_v1");
    let active = &app.canvas_dialogs.active_dialog;
    let Some(cur_fp) = app.canvas_dialogs.active_dialog_fingerprint(app.grid.import.revision, &app.grid.import_reshape) else {
        ctx.data_mut(|d| d.remove::<CleanModalSnapshot>(key));
        return false;
    };
    let initial_fp = ctx.data_mut(|d| {
        let entry = d.get_temp_mut_or_insert_with(key, || CleanModalSnapshot { dialog: active.clone(), fingerprint: cur_fp });
        if entry.dialog != *active {
            entry.dialog = active.clone();
            entry.fingerprint = cur_fp;
        }
        entry.fingerprint
    });
    if backdrop_clicked && active.allows_clean_backdrop_dismiss() && cur_fp == initial_fp && !egui::Popup::is_any_open(ctx) {
        ctx.data_mut(|d| d.remove::<CleanModalSnapshot>(key));
        intents.push(super::UiIntent::DialogButtonAction { action: String::from("cancel") });
        return true;
    }
    false
}

/// Arbitration decision resolved once per frame by [`HybridCoexistenceArbiter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HybridCoexistenceDecision {
    pub modal_surface: HybridModalSurface,
    pub modal_backdrop_active: bool,
    pub blocks_egui_grid: bool,
}

/// Pure, stateless arbiter controlling focus ownership, Z-order, and raw-input routing
/// across native `egui` workspace surfaces and modals (`R15.5`).
pub struct HybridCoexistenceArbiter;

impl HybridCoexistenceArbiter {
    /// Classify the active modal layer for `app` and optional host close modal.
    #[must_use]
    pub fn evaluate(app: &UiApp, host_close_dialog_open: bool) -> HybridCoexistenceDecision {
        Self::evaluate_with_views(app, &app.egui_views, host_close_dialog_open)
    }

    /// Classify the active modal layer using explicit `views` state alongside `app`.
    #[must_use]
    pub fn evaluate_with_views(app: &UiApp, views: &EguiShellViewState, host_close_dialog_open: bool) -> HybridCoexistenceDecision {
        let modal_surface = match app.active_modal_kind_with_views(views, host_close_dialog_open) {
            None => HybridModalSurface::None,
            Some(crate::ActiveModalKind::WriteConflict | crate::ActiveModalKind::ShellAction) => HybridModalSurface::EguiAppModal,
            Some(crate::ActiveModalKind::UnsavedChanges) => HybridModalSurface::HostUnsavedClose,
            Some(crate::ActiveModalKind::Preferences) => HybridModalSurface::EguiPreferences,
            Some(crate::ActiveModalKind::FindReplace) => HybridModalSurface::EguiFindReplace,
            Some(crate::ActiveModalKind::ManageVariables) => HybridModalSurface::EguiManageVariables,
            Some(crate::ActiveModalKind::ImportWizard) => HybridModalSurface::EguiImportWizard,
            Some(crate::ActiveModalKind::TransformModal) => HybridModalSurface::EguiTransformModal,
            Some(crate::ActiveModalKind::NavDeleteConfirm) => HybridModalSurface::EguiNavDeleteConfirm,
            Some(crate::ActiveModalKind::ProgressModal) => HybridModalSurface::EguiProgressModal,
            Some(crate::ActiveModalKind::CanvasDialog) => classify_active_dialog_surface(app),
        };

        let modal_backdrop_active = modal_surface != HybridModalSurface::None;
        let blocks_egui_grid = modal_backdrop_active;

        HybridCoexistenceDecision { modal_surface, modal_backdrop_active, blocks_egui_grid }
    }
}

fn classify_active_dialog_surface(app: &UiApp) -> HybridModalSurface {
    match &app.canvas_dialogs.active_dialog {
        ActiveDialog::None => HybridModalSurface::None,
        ActiveDialog::About => HybridModalSurface::EguiAbout,
        ActiveDialog::Cite
        | ActiveDialog::ExportFigure { .. }
        | ActiveDialog::ExportPptx
        | ActiveDialog::ExportDocx
        | ActiveDialog::Print { .. }
        | ActiveDialog::Checkpoints
        | ActiveDialog::ImportWarnings
        | ActiveDialog::ImportProjectMode { .. }
        | ActiveDialog::CsvExportOptions(_)
        | ActiveDialog::ExportAllTablesExistingFiles { .. }
        | ActiveDialog::PzfxExportConfirm { .. }
        | ActiveDialog::ArchiveExportConfirm { .. } => HybridModalSurface::EguiAppModal,
        ActiveDialog::CommandPalette => HybridModalSurface::EguiCommandPalette,
        ActiveDialog::AnalyzeSheet { .. } => HybridModalSurface::EguiAnalyzeSheet,
        ActiveDialog::DuplicateAnalysisPrompt { .. } => HybridModalSurface::EguiDuplicateAnalysis,
        ActiveDialog::ChangeDataAnalyzed { .. } => HybridModalSurface::EguiChangeDataAnalyzed,
        ActiveDialog::ConstantHookPicker { .. } => HybridModalSurface::EguiHookPicker,
        ActiveDialog::PowerAndSampleSize => HybridModalSurface::EguiPowerStudio,
        ActiveDialog::ImportReshape | ActiveDialog::ImportDataPreview | ActiveDialog::ConvertArchetype { .. } => HybridModalSurface::EguiImportWizard,
        ActiveDialog::ExcludeWithReason { .. } => HybridModalSurface::EguiTransformModal,
        ActiveDialog::EditAnalysisParameters { .. } => {
            if is_one_way_anova_dialog_active(app) {
                HybridModalSurface::EguiOneWayAnova
            } else if is_transform_edit_dialog_active(app) {
                HybridModalSurface::EguiTransformModal
            } else if is_nonlinear_fit_dialog_active(app) {
                HybridModalSurface::EguiFitModal
            } else if is_power_studio_dialog_active(app) {
                HybridModalSurface::EguiPowerStudio
            } else {
                HybridModalSurface::EguiStatParams
            }
        }
        ActiveDialog::RandomizeGroups
        | ActiveDialog::RandomSampleRows { .. }
        | ActiveDialog::SimulateDistributions
        | ActiveDialog::ResultViewer { .. } => HybridModalSurface::EguiStatParams,
        _ => HybridModalSurface::EguiGraphModal,
    }
}

/// Result emitted by `render_minimal_shell_and_about` and [`render_egui_shell_frame`] for
/// testing, `ui.inspect`, `ui.screenshot`, and `apps/curvebook` viewport sync.
#[derive(Debug, Clone, Default)]
pub struct ShellAboutFrameReport {
    pub regions: EguiScreenshotRegions,
    pub outside_click_captured: bool,
    pub outside_wheel_captured: bool,
    pub scrollbar_rect_pt: Option<egui::Rect>,
    pub resolved_test_banner: String,
    pub decision: Option<HybridCoexistenceDecision>,
    pub tier1_rect_pt: Option<egui::Rect>,
    pub tier2_rect_pt: Option<egui::Rect>,
    pub leading_dock_rect_pt: Option<egui::Rect>,
    pub trailing_dock_rect_pt: Option<egui::Rect>,
    pub footer_rect_pt: Option<egui::Rect>,
    pub menu_popup_open: bool,
    pub center_stage_handled_natively: bool,
    pub grid_overlay_shown: bool,
}

impl ShellAboutFrameReport {
    pub(super) const fn apply_modal_capture(
        &mut self,
        dialog_rect_pt: Option<egui::Rect>,
        outside_click_captured: bool,
        outside_wheel_captured: bool,
    ) {
        self.regions.dialog_rect_pt = dialog_rect_pt;
        self.outside_click_captured = outside_click_captured;
        self.outside_wheel_captured = outside_wheel_captured;
    }
}

pub(super) fn viewport_geom_for_app(app: &UiApp, metrics: ViewportMetrics) -> (f32, f32, f32) {
    #[allow(clippy::cast_possible_truncation)]
    let w_pt = metrics.logical_width.max(1.0) as f32;
    #[allow(clippy::cast_possible_truncation)]
    let h_pt = metrics.logical_height.max(1.0) as f32;
    #[allow(clippy::cast_possible_truncation)]
    let ppp = metrics.clamped_scale_factor() as f32;
    let zoom = app.ui_scale();
    let native_ppp = (ppp / zoom).max(0.05);
    (w_pt, h_pt, native_ppp)
}

pub(super) fn configure_ctx_for_app(ctx: &egui::Context, app: &UiApp) {
    let zoom = app.ui_scale();
    ctx.options_mut(|o| {
        o.zoom_with_keyboard = false;
        o.zoom_factor = zoom;
    });
}

fn new_offscreen_egui_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    ctx
}

pub(super) fn configure_offscreen_egui_ctx(app: &UiApp, metrics: ViewportMetrics) -> (egui::Context, f32, f32, f32) {
    let ctx = new_offscreen_egui_ctx();
    configure_ctx_for_app(&ctx, app);
    let (w_pt, h_pt, native_ppp) = viewport_geom_for_app(app, metrics);
    (ctx, w_pt, h_pt, native_ppp)
}

pub(super) fn acquire_headless_egui_ctx(app: &UiApp, metrics: ViewportMetrics) -> (egui::Context, f32, f32, f32, f64) {
    let (w_pt, h_pt, native_ppp) = viewport_geom_for_app(app, metrics);
    let existing = app.headless_egui.inner.lock().ok().map(|mut guard| {
        if let Some((ctx, t)) = guard.as_ref() {
            (ctx.clone(), *t)
        } else {
            let ctx = new_offscreen_egui_ctx();
            *guard = Some((ctx.clone(), 0.0));
            (ctx, 0.0)
        }
    });
    let (ctx, time_sec) = existing.unwrap_or_else(|| (new_offscreen_egui_ctx(), 0.0));
    let monotonic_t = time_sec.max(ctx.input(|i| i.time));
    configure_ctx_for_app(&ctx, app);
    (ctx, w_pt, h_pt, native_ppp, monotonic_t)
}

pub(super) fn store_headless_egui_time(app: &UiApp, time_sec: f64) {
    if let Ok(mut guard) = app.headless_egui.inner.lock()
        && let Some((_, ref mut slot_t)) = *guard
    {
        *slot_t = time_sec;
    }
}

pub(super) fn build_offscreen_raw_input((w_pt, h_pt, native_ppp): (f32, f32, f32), time_sec: f64, events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(w_pt, h_pt))),
        time: Some(time_sec),
        predicted_dt: 1.0 / 60.0,
        focused: true,
        events,
        viewports: [(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(native_ppp), ..Default::default() })]
            .into_iter()
            .collect(),
        ..Default::default()
    }
}

pub(super) fn step_egui_shell_with_events(
    ctx: &egui::Context,
    app: &mut UiApp,
    views: &mut EguiShellViewState,
    meta: &mut FrameInspectMeta,
    geom: (f32, f32, f32),
    time_sec: f64,
    initial_events: Vec<egui::Event>,
) -> Result<Vec<UiIntentOutcome>, EngineError> {
    let (outcomes, _, _) = step_egui_shell_with_events_and_ak_repaint(ctx, app, views, meta, geom, time_sec, initial_events)?;
    Ok(outcomes)
}

fn step_egui_shell_with_events_and_ak_repaint(
    ctx: &egui::Context,
    app: &mut UiApp,
    views: &mut EguiShellViewState,
    meta: &mut FrameInspectMeta,
    geom: (f32, f32, f32),
    time_sec: f64,
    initial_events: Vec<egui::Event>,
) -> Result<(Vec<UiIntentOutcome>, Option<egui::accesskit::TreeUpdate>, bool), EngineError> {
    let mut pending_events = initial_events;
    let mut carried_intents = PendingUiIntents::default();
    for pass in 0..6_u32 {
        let raw_input = build_offscreen_raw_input(geom, time_sec + f64::from(pass) * 0.0005, std::mem::take(&mut pending_events));
        let mut settled = false;
        let mut output = ctx.run_ui(raw_input, |ui| {
            let mut pass_intents = PendingUiIntents::default();
            let _ = render_egui_shell_frame(ui, app, views, meta, &mut pass_intents);
            carried_intents.merge_pass(pass_intents);
            settled = !ui.ctx().will_discard();
        });
        let immediate_repaint = output.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.repaint_delay == std::time::Duration::ZERO);
        output.textures_delta.clear();
        if (settled && !output.platform_output.requested_discard()) || pass == 5 {
            let ak_update = output.platform_output.accesskit_update.take();
            let outcomes = super::control_bridge::commit_settled_pending_intents(app, views, &mut carried_intents, false)?;
            return Ok((outcomes, ak_update, immediate_repaint));
        }
    }
    Ok((Vec::new(), None, false))
}

/// Clear a stale non-grid textbox `app.focus_widget_id` after `egui` keyboard focus drops.
pub fn clear_stale_non_grid_textbox_focus(app: &mut UiApp, meta: &FrameInspectMeta, ever_wanted_kb: bool, now_wants_kb: bool) {
    if ever_wanted_kb
        && !now_wants_kb
        && let Some(fid) = app.focus_widget_id.as_deref()
        && !fid.starts_with("grid.")
        && meta.find_by_widget_id(fid).is_none_or(|e| matches!(e.role.as_str(), "textbox" | "input" | "textinput" | "searchbox" | "text"))
    {
        app.focus_widget_id = None;
    }
}

pub(super) fn step_headless_batches(
    app: &mut UiApp,
    metrics: ViewportMetrics,
    batches: Vec<Vec<egui::Event>>,
) -> Result<(FrameInspectMeta, Option<egui::accesskit::TreeUpdate>, Vec<UiIntentOutcome>), EngineError> {
    app.sync_views();
    let (ctx, w_pt, h_pt, native_ppp, mut time_sec) = acquire_headless_egui_ctx(app, metrics);
    let geom = (w_pt, h_pt, native_ppp);
    let mut views = app.egui_views.clone();
    let mut meta = FrameInspectMeta::default();
    let mut all_outcomes = Vec::new();
    let mut last_ak = None;

    let mut ever_wanted_kb = ctx.egui_wants_keyboard_input();

    if time_sec == 0.0 {
        time_sec = time_sec.max(ctx.input(|i| i.time)) + 1.0 / 60.0;
        let _ = step_egui_shell_with_events_and_ak_repaint(&ctx, app, &mut views, &mut meta, geom, time_sec, Vec::new())?;
        ever_wanted_kb |= ctx.egui_wants_keyboard_input();
    }

    for events in batches {
        time_sec = time_sec.max(ctx.input(|i| i.time)) + 1.0 / 60.0;
        let (outcomes, ak, _) = step_egui_shell_with_events_and_ak_repaint(&ctx, app, &mut views, &mut meta, geom, time_sec, events)?;
        all_outcomes.extend(outcomes);
        last_ak = ak;
        ever_wanted_kb |= ctx.egui_wants_keyboard_input();
    }

    // Settle layout / modal auto_shrink / immediate repaint passes cleanly before returning `meta`.
    for _ in 0..8_u32 {
        time_sec = time_sec.max(ctx.input(|i| i.time)) + 1.0 / 60.0;
        let (tail_outcomes, tail_ak, immediate_repaint) =
            step_egui_shell_with_events_and_ak_repaint(&ctx, app, &mut views, &mut meta, geom, time_sec, Vec::new())?;
        all_outcomes.extend(tail_outcomes);
        if tail_ak.is_some() {
            last_ak = tail_ak;
        }
        ever_wanted_kb |= ctx.egui_wants_keyboard_input();
        if !immediate_repaint {
            break;
        }
    }
    clear_stale_non_grid_textbox_focus(app, &meta, ever_wanted_kb, ctx.egui_wants_keyboard_input());
    app.egui_views = views;
    let final_t = time_sec.max(ctx.input(|i| i.time));
    store_headless_egui_time(app, final_t);
    Ok((meta, last_ak, all_outcomes))
}
