//! Native `egui` async `ChartScene` / `LayoutScene` viewport (`docs/planning/gui-layout-spec.md`
//! §8.11A & §8.12, `R15.3`).

pub(crate) mod a11y_spatial;
mod async_raster;
mod context_menus;
mod distance_guides;
mod embedded_objects;
mod graph_overlays;
mod guide_editor;
mod inline_text;
mod layout_hud;
mod nudge;
mod spatial_hover;
mod state;
mod task_bar;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use curvebook_chart::{PointPt, RectPt};
use curvebook_doc::{GraphSheet, LayoutSheet, ProjectDocument, SheetId};
use curvebook_math::SafeClamp;
use curvebook_tools::canvas::{MAX_ZOOM, MIN_ZOOM, SnapGuide, compute_edge_scroll_delta};
use curvebook_tools::guides::UserGuide;
use egui::{CornerRadius, Id, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;

pub use async_raster::{CanvasAsyncWorkerStats, canvas_async_worker_busy, canvas_async_worker_stats};
pub(super) use async_raster::{render_gallery_scene_thumbnail, resolve_cached_scene};
pub use graph_overlays::resolve_live_equation_tex;
pub use layout_hud::compute_ruler_ticks;
pub(crate) use nudge::{flush_pending_nudge, take_pending_nudge_commands};
pub use state::{
    ActiveUserGuideDrag, CanvasHoverReadout, CanvasPerSheetViewportState, CanvasSceneRenderSlot, DEFAULT_SCREEN_PPI, ImageGestureKind,
    ImageTransformGestureState, InlineTextBoxEditState, LayoutPanelDragState, actual_print_size_scale,
};
pub(crate) use state::{
    apply_focused_actual_print_size_zoom, apply_focused_manual_zoom, apply_focused_pinch_zoom, apply_pane_pinch_zoom, focused_canvas_view,
    focused_pane_sheet_and_slot, reset_focused_zoom_to_fit, step_focused_manual_zoom,
};
pub use task_bar::{KeyedPlace, TaskBarPlace};

use async_raster::{AsyncRasterWorkerHandle, CompositeSceneSpec, composite_async_scene_texture, resolve_cached_scene_entry};
#[cfg(test)]
use async_raster::{AsyncRasterWorkerOwner, RasterWorkerResults};
use graph_overlays::{GraphHudInput, render_graph_hud_overlays};
use layout_hud::{
    CanvasRulersSpec, LayoutHudInput, UserGuidesInput, paint_and_interact_user_guides, render_canvas_rulers, render_layout_hud_overlays,
};
#[cfg(test)]
use spatial_hover::{PlottedPointSpatialIndex, hit_test_point_indexed};
use state::paint_canvas_grid_overlay;

const RULER_THICKNESS_PT: f32 = 24.0;
const BREADCRUMB_HEIGHT_PT: f32 = 28.0;

/// Persistent `egui_shell` viewport state for `GraphSheet` and `LayoutSheet` scenes (`R15.3`, `R20.4`).
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasViewEguiState {
    pub slot: CanvasSceneRenderSlot,
    pub hover_readout: Option<CanvasHoverReadout>,
    pub pan_pt: [f32; 2],
    /// Last observed `app.split.enabled` for this pane so toggling split mode preserves pan without jumping.
    pub last_split_enabled: Option<bool>,
    pub selected_panel_index: Option<usize>,
    pub active_snap_guides: Vec<SnapGuide>,
    pub layout_drag: Option<LayoutPanelDragState>,
    pub last_snap_readout: Option<String>,
    pub km_at_risk_rows: usize,
    pub tex_equation_count: usize,
    /// Render uncached scenes inline synchronously (used by software screenshot capture).
    pub synchronous_raster: bool,
    /// Defer synchronous rasterization on warmup layout passes (`pass == 0`) so offscreen capture
    /// does not rasterize transient pre-settlement canvas sizes twice.
    pub defer_synchronous_raster: bool,
    /// Active layout panel or canvas right-click context menu `(layout_sheet_id, opt_item_index, anchor_pos_pt)`.
    pub layout_context_menu: Option<(SheetId, Option<usize>, Pos2)>,
    /// Selected annotation index on the active `GraphSheet` (`EmbeddedResultTable` or `EmbeddedImage`).
    pub selected_graph_annotation: Option<usize>,
    /// Active `GraphSheet` right-click context menu `(graph_sheet_id, opt_ann_index, screen_anchor, scene_pt)`.
    pub graph_context_menu: Option<(SheetId, Option<usize>, Pos2, [f64; 2])>,
    /// Active move / corner-resize / rotation / endpoint gesture on a graph or layout embedded object.
    pub image_gesture: Option<ImageTransformGestureState>,
    /// Active drag gesture for a placed direct line-end series label (`F5.8`).
    pub direct_label_drag: Option<state::DirectLabelDragState>,
    /// Active inline text editor for a double-clicked `GraphAnnotation::TextBox`.
    pub editing_textbox: Option<InlineTextBoxEditState>,
    /// Active rich inline text session for a double-clicked graph title, axis title, or text box.
    pub inline_text_session: Option<curvebook_tools::InlineTextSession>,
    /// Whether the scientific symbol quick-insert popover is open alongside the inline text strip.
    pub inline_symbol_popover_open: bool,
    /// Last rendered active canvas sheet and paper rect/scene dimensions (for accurate footer cursor coords).
    pub last_active_paper_sheet_id: Option<SheetId>,
    pub last_paper_rect_pt: Option<Rect>,
    pub last_scene_size_pt: Option<[f64; 2]>,
    pub last_max_pan_pt: Option<[f32; 2]>,
    /// Sheet whose pan & selection are currently materialized in `pan_pt` / `selected_*`.
    pub active_viewport_sheet: Option<SheetId>,
    /// Saved pan & selection state keyed per [`SheetId`].
    pub sheet_viewports: BTreeMap<SheetId, CanvasPerSheetViewportState>,
    /// Whether `Fit` zoom is currently active on this viewport (`true` on open; recalculates on resize/split-drag;
    /// manual zoom overrides exit `Fit` and persist until `Fit` is re-selected; `R20.4`).
    pub fit_zoom_active: bool,
    /// Cached `fit_scale` from the most recent `Fit` calculation, anchored when manual zoom takes over.
    pub last_fit_scale: f32,
    /// Per-pane manual zoom multiplier applied relative to `last_fit_scale` when `!fit_zoom_active`.
    pub manual_zoom: f64,
    /// Whether the user explicitly zoomed the active sheet in this session (`R29.1`).
    pub user_zoomed_in_session: bool,
    /// Most recent effective scene-to-viewport scale (`eff_scale`) rendered in this pane (`R29.1`).
    pub last_effective_scale: f32,
    /// Active display density in logical points per physical inch (`96.0` default) used by
    /// "Actual Print Size" (100% physical zoom) so 1 pt equals `1/72` physical inch on screen.
    pub screen_ppi: f32,
    /// Active hover dwell target `(sheet_id, Some(point_index) | None for colorbar)` (`R20.21`).
    pub hover_dwell_key: Option<(SheetId, Option<usize>)>,
    /// Timestamp (`ui.time`) when the current hover dwell target started (`R20.21`).
    pub hover_dwell_started_sec: Option<f64>,
    /// Whether the `450 ms` canvas point/colorbar hover card is currently open (`R20.21`).
    pub hover_dwell_card_open: bool,
    /// Session-only user-placed ruler guides keyed per sheet (never persisted to `.curvebook`).
    pub user_guides: BTreeMap<SheetId, Vec<UserGuide>>,
    /// Active drag-out or reposition gesture for a session-only ruler guide.
    pub dragging_user_guide: Option<ActiveUserGuideDrag>,
    /// Active inline coordinate editor popover for a double-clicked session-only ruler guide.
    pub editing_user_guide: Option<guide_editor::UserGuideEditState>,
    /// Buffered arrow-key nudge state awaiting 350 ms debounce expiry or explicit flush.
    pub active_nudge: Option<nudge::CanvasNudgeState>,
    /// Remembered per-sheet drag offset for the contextual floating task bar.
    pub task_bar_place: KeyedPlace,
    /// Live raster layers that move a dragged graph annotation with the pointer.
    pub annotation_drag_preview: Option<async_raster::drag_preview::AnnotationDragPreview>,
    /// Bounded queue of `Live::Polite` AccessKit announcements for explicit canvas edits (`I9.6`, `R36.11`).
    pub live_announcements: a11y_spatial::LiveRegionQueue,
    /// Whether spring-loaded `Space`-drag canvas panning is currently engaged (`I4.8`, `DP4.4`, `R36.12`).
    pub space_pan_active: bool,
    /// Whether a primary-button drag is currently active during hold-to-engage `Space` panning.
    pub space_pan_dragging: bool,
}

impl Default for CanvasViewEguiState {
    fn default() -> Self {
        Self {
            slot: CanvasSceneRenderSlot::default(),
            hover_readout: None,
            pan_pt: [0.0, 0.0],
            last_split_enabled: None,
            selected_panel_index: None,
            active_snap_guides: Vec::new(),
            layout_drag: None,
            last_snap_readout: None,
            km_at_risk_rows: 0,
            tex_equation_count: 0,
            synchronous_raster: false,
            defer_synchronous_raster: false,
            layout_context_menu: None,
            selected_graph_annotation: None,
            graph_context_menu: None,
            image_gesture: None,
            direct_label_drag: None,
            editing_textbox: None,
            inline_text_session: None,
            inline_symbol_popover_open: false,
            last_active_paper_sheet_id: None,
            last_paper_rect_pt: None,
            last_scene_size_pt: None,
            last_max_pan_pt: None,
            active_viewport_sheet: None,
            sheet_viewports: BTreeMap::new(),
            fit_zoom_active: true,
            last_fit_scale: 1.0,
            manual_zoom: 1.0,
            user_zoomed_in_session: false,
            last_effective_scale: 1.0,
            screen_ppi: DEFAULT_SCREEN_PPI,
            hover_dwell_key: None,
            hover_dwell_started_sec: None,
            hover_dwell_card_open: false,
            user_guides: BTreeMap::new(),
            dragging_user_guide: None,
            editing_user_guide: None,
            active_nudge: None,
            task_bar_place: KeyedPlace::default(),
            annotation_drag_preview: None,
            live_announcements: a11y_spatial::LiveRegionQueue::default(),
            space_pan_active: false,
            space_pan_dragging: false,
        }
    }
}

impl CanvasViewEguiState {
    /// Return `(selected_panel_index, selected_graph_annotation)` scoped to `sheet_id` (`GAP-07-01`).
    ///
    /// Reads the live fields when `sheet_id` matches [`Self::active_viewport_sheet`] (or before the
    /// first viewport sync), and falls back to saved per-sheet state in [`Self::sheet_viewports`]
    /// so stale selections from a previously viewed sheet never leak into another sheet's inspector.
    #[must_use]
    pub fn selection_for_sheet(&self, sheet_id: Option<&SheetId>) -> (Option<usize>, Option<usize>) {
        let Some(target) = sheet_id else {
            return (self.selected_panel_index, self.selected_graph_annotation);
        };
        if self.active_viewport_sheet.as_ref() == Some(target) || self.active_viewport_sheet.is_none() {
            (self.selected_panel_index, self.selected_graph_annotation)
        } else if let Some(saved) = self.sheet_viewports.get(target) {
            (saved.selected_panel_index, saved.selected_graph_annotation)
        } else {
            (None, None)
        }
    }

    /// Exit `Fit` and apply manual `zoom` to this pane's active sheet (`R29.1`).
    pub fn apply_manual_zoom(&mut self, sheet_id: Option<&SheetId>, zoom: f64) {
        let clamped = if zoom.is_finite() { zoom.clamp_or_lo(0.1, 8.0) } else { 1.0 };
        self.manual_zoom = clamped;
        self.fit_zoom_active = false;
        self.user_zoomed_in_session = true;
        if let Some(sid) = sheet_id.or(self.active_viewport_sheet.as_ref()).cloned() {
            self.active_viewport_sheet.get_or_insert_with(|| sid.clone());
            let entry = self.sheet_viewports.entry(sid).or_default();
            entry.fit_zoom_active = false;
            entry.manual_zoom = clamped;
            entry.user_zoomed_in_session = true;
        }
    }

    /// Restore `Fit` zoom and center pan for this pane (`R29.1`).
    pub fn reset_to_fit(&mut self, sheet_id: Option<&SheetId>) {
        self.fit_zoom_active = true;
        self.manual_zoom = 1.0;
        self.user_zoomed_in_session = false;
        self.pan_pt = [0.0, 0.0];
        if let Some(sid) = sheet_id.or(self.active_viewport_sheet.as_ref())
            && let Some(vp) = self.sheet_viewports.get_mut(sid)
        {
            vp.pan_pt = [0.0, 0.0];
            vp.fit_zoom_active = true;
            vp.manual_zoom = 1.0;
            vp.user_zoomed_in_session = false;
        }
    }

    /// Whether an arrow-key nudge that moved something is still waiting for its pause.
    #[must_use]
    pub fn has_pending_nudge(&self) -> bool {
        self.active_nudge.as_ref().is_some_and(|n| n.accum_dx_pt.abs() > 1e-9 || n.accum_dy_pt.abs() > 1e-9)
    }

    /// Reconcile selected annotation, per-sheet saved selection, inline textbox editor,
    /// active drag/resize gesture, and context-menu target after removing annotation
    /// `removed_idx` from `sheet_id`.
    pub fn on_graph_annotation_removed(&mut self, sheet_id: &SheetId, removed_idx: usize) {
        if self.active_viewport_sheet.as_ref() == Some(sheet_id) || self.active_viewport_sheet.is_none() {
            adjust_index_after_removal(&mut self.selected_graph_annotation, removed_idx);
        }
        if let Some(vp) = self.sheet_viewports.get_mut(sheet_id) {
            adjust_index_after_removal(&mut vp.selected_graph_annotation, removed_idx);
        }
        if let Some(edit) = self.editing_textbox.as_mut()
            && edit.sheet_id == *sheet_id
        {
            if edit.annotation_index == removed_idx {
                self.editing_textbox = None;
            } else if edit.annotation_index > removed_idx {
                edit.annotation_index -= 1;
            }
        }
        if let Some(gesture) = self.image_gesture.as_mut()
            && !gesture.is_layout
            && gesture.sheet_id == *sheet_id
        {
            if gesture.target_index == removed_idx {
                self.image_gesture = None;
            } else if gesture.target_index > removed_idx {
                gesture.target_index -= 1;
            }
        }
        if let Some(nudge) = self.active_nudge.as_mut()
            && let nudge::CanvasNudgeTarget::GraphAnnotation { sheet_id: nudged_sheet, ann_index } = &mut nudge.target
            && nudged_sheet == sheet_id
        {
            if *ann_index == removed_idx {
                self.active_nudge = None;
            } else if *ann_index > removed_idx {
                *ann_index -= 1;
            }
        }
        if let Some((menu_sheet_id, opt_idx, _, _)) = self.graph_context_menu.as_mut()
            && menu_sheet_id == sheet_id
        {
            if *opt_idx == Some(removed_idx) {
                self.graph_context_menu = None;
            } else if let Some(idx) = *opt_idx
                && idx > removed_idx
            {
                *opt_idx = Some(idx - 1);
            }
        }
    }

    /// Reconcile selected layout panel, per-sheet saved selection, active drag/resize gesture,
    /// active nudge target, and context-menu target after moving panel `old_index` to `new_index`
    /// on `sheet_id` (`CB-1565`).
    pub fn on_layout_panel_reordered(&mut self, sheet_id: &SheetId, old_index: usize, new_index: usize) {
        if old_index == new_index {
            return;
        }
        if self.active_viewport_sheet.as_ref() == Some(sheet_id) || self.active_viewport_sheet.is_none() {
            remap_option_index_after_reorder(&mut self.selected_panel_index, old_index, new_index);
        }
        if let Some(vp) = self.sheet_viewports.get_mut(sheet_id) {
            remap_option_index_after_reorder(&mut vp.selected_panel_index, old_index, new_index);
        }
        if let Some(gesture) = self.image_gesture.as_mut()
            && gesture.is_layout
            && gesture.sheet_id == *sheet_id
        {
            gesture.target_index = remap_index_after_reorder(gesture.target_index, old_index, new_index);
        }
        if let Some(nudge) = self.active_nudge.as_mut()
            && let nudge::CanvasNudgeTarget::LayoutPanel { sheet_id: nudged_sheet, panel_index } = &mut nudge.target
            && nudged_sheet == sheet_id
        {
            *panel_index = remap_index_after_reorder(*panel_index, old_index, new_index);
        }
        if let Some((menu_sheet_id, opt_idx, _)) = self.layout_context_menu.as_mut()
            && menu_sheet_id == sheet_id
        {
            remap_option_index_after_reorder(opt_idx, old_index, new_index);
        }
    }
}

fn remap_index_after_reorder(idx: usize, old_idx: usize, new_idx: usize) -> usize {
    if idx == old_idx {
        new_idx
    } else if old_idx < new_idx && idx > old_idx && idx <= new_idx {
        idx - 1
    } else if new_idx < old_idx && idx >= new_idx && idx < old_idx {
        idx + 1
    } else {
        idx
    }
}

fn remap_option_index_after_reorder(slot: &mut Option<usize>, old_idx: usize, new_idx: usize) {
    if let Some(idx) = *slot {
        *slot = Some(remap_index_after_reorder(idx, old_idx, new_idx));
    }
}

fn adjust_index_after_removal(slot: &mut Option<usize>, removed_idx: usize) {
    if let Some(idx) = *slot {
        if idx == removed_idx {
            *slot = None;
        } else if idx > removed_idx {
            *slot = Some(idx - 1);
        }
    }
}

/// Input bundle passed to [`render_canvas_view`] (keeping argument count within `<= 7`).
#[derive(Debug, Clone, Copy)]
pub struct CanvasViewContext<'a> {
    pub tokens: &'a Tokens,
    pub enabled: bool,
    pub pane_focused: bool,
    pub is_secondary_split: bool,
    pub preserve_inline_text_session: bool,
}

/// Per-frame viewport report returned by [`render_canvas_view`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CanvasViewFrameReport {
    pub canvas_rect_pt: Option<Rect>,
    pub canvas_widget_id: Option<egui::Id>,
    pub hover_readout: Option<CanvasHoverReadout>,
    pub layout_breadcrumb_shown: bool,
    pub paper_rect_pt: Option<Rect>,
    pub km_track_rect_pt: Option<Rect>,
    pub snap_guide_count: usize,
    pub distance_guide_count: usize,
    pub tex_equation_rects_pt: Vec<Rect>,
    pub colorbar_hovered: bool,
    pub async_rendering_in_flight: bool,
    pub grid_overlay_shown: bool,
    pub space_pan_active: bool,
}

/// Render the active `GraphSheet` or `LayoutSheet` inside `CenterStage` (`§8.11A` / `§8.12`).
pub fn render_canvas_view(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut CanvasViewEguiState,
    ctx_in: CanvasViewContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> CanvasViewFrameReport {
    let active_id = app.document().active_sheet_id.clone();
    render_canvas_view_for_sheet(ui, app, active_id.as_ref(), state, ctx_in, meta, intents)
}

/// Render a specific `GraphSheet` or `LayoutSheet` inside `ui` (`§8.11A` / `§8.12`).
pub fn render_canvas_view_for_sheet(
    ui: &mut egui::Ui,
    app: &UiApp,
    sheet_id: Option<&SheetId>,
    state: &mut CanvasViewEguiState,
    ctx_in: CanvasViewContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> CanvasViewFrameReport {
    let mut report = CanvasViewFrameReport::default();
    let full_rect = ui.available_rect_before_wrap();
    if !full_rect.is_positive() {
        return report;
    }

    let tokens = ctx_in.tokens;
    let doc = app.document();
    let Some(target_id) = sheet_id else {
        return report;
    };

    let gs_opt = doc.graph_sheet(target_id);
    let ls_opt = doc.layout_sheet(target_id);
    if gs_opt.is_none() && ls_opt.is_none() {
        return report;
    }

    nudge::flush_nudge_if_sheet_changed(app, target_id, state, intents);
    sync_canvas_sheet_viewport_state(state, doc, &app.canvas_dialogs, target_id);
    if let Some(worker) = AsyncRasterWorkerHandle::try_get(ui.ctx()) {
        worker.prune_deleted_sheets(doc);
    }

    // Clear stale layout drill-down breadcrumb when target layout no longer exists or user returned to layout.
    if ls_opt.is_some() && state.slot.layout_return_breadcrumb.as_ref() == Some(target_id) {
        state.slot.layout_return_breadcrumb = None;
    } else if let Some(bc_id) = state.slot.layout_return_breadcrumb.as_ref()
        && doc.layout_sheet(bc_id).is_none()
    {
        state.slot.layout_return_breadcrumb = None;
    }

    let mut content_rect = full_rect;
    if gs_opt.is_some()
        && let Some(layout_id) = state.slot.layout_return_breadcrumb.clone()
        && let Some(ls) = doc.layout_sheet(&layout_id)
        && content_rect.height() >= BREADCRUMB_HEIGHT_PT + 40.0
    {
        let bc_rect = Rect::from_min_size(content_rect.min, vec2(content_rect.width(), BREADCRUMB_HEIGHT_PT));
        content_rect = Rect::from_min_max(pos2(content_rect.left(), bc_rect.bottom()), content_rect.max);
        render_layout_breadcrumb_bar(ui, bc_rect, (ls, gs_opt), state, &ctx_in, meta, intents);
        report.layout_breadcrumb_shown = true;
    }

    let mut mat_rect = content_rect;
    let show_rulers = app.canvas_dialogs.rulers_visible && mat_rect.width() > 96.0 && mat_rect.height() > 96.0;
    let (top_ruler_rect, left_ruler_rect) = if show_rulers {
        let top_r = Rect::from_min_size(
            pos2(mat_rect.left() + RULER_THICKNESS_PT, mat_rect.top()),
            vec2((mat_rect.width() - RULER_THICKNESS_PT).max(1.0), RULER_THICKNESS_PT),
        );
        let left_r = Rect::from_min_size(
            pos2(mat_rect.left(), mat_rect.top() + RULER_THICKNESS_PT),
            vec2(RULER_THICKNESS_PT, (mat_rect.height() - RULER_THICKNESS_PT).max(1.0)),
        );
        mat_rect = Rect::from_min_max(pos2(mat_rect.left() + RULER_THICKNESS_PT, mat_rect.top() + RULER_THICKNESS_PT), mat_rect.max);
        (Some(top_r), Some(left_r))
    } else {
        (None, None)
    };

    report.canvas_rect_pt = Some(mat_rect);
    let slot_tag = if ctx_in.is_secondary_split { "split" } else { "main" };
    let wid = if ctx_in.is_secondary_split { "canvas.split.viewport" } else { "canvas.viewport" };
    ui.advance_cursor_after_rect(mat_rect);
    let resp = ui.interact(
        mat_rect,
        Id::unique(("egui_shell.canvas_viewport", slot_tag)),
        if ctx_in.enabled { Sense::click_and_drag() } else { Sense::hover() },
    );
    let canvas_enabled = ctx_in.enabled;
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Canvas, canvas_enabled, String::from("Graph / Layout Canvas")));
    report.canvas_widget_id = Some(resp.id);
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: wid,
            role: "canvas",
            label: "Graph / Layout Canvas",
            command_id: None,
            value: None,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );

    ui.painter().rect_filled(mat_rect, CornerRadius::ZERO, tokens.canvas_mat);

    let cached_scene = resolve_cached_scene_entry(ui.ctx(), app, target_id);
    let scene = cached_scene.as_ref().map(|entry| entry.scene.clone());
    let point_index = cached_scene.as_ref().and_then(|entry| entry.point_index.as_deref());
    let (scene_w_pt, scene_h_pt) = scene.as_ref().map_or((480.0_f32, 340.0_f32), |s| (s.width_pt.max(60.0) as f32, s.height_pt.max(60.0) as f32));

    #[allow(clippy::cast_possible_truncation)]
    let zoom = (state.manual_zoom as f32).clamp_or_lo(MIN_ZOOM as f32, MAX_ZOOM as f32);
    let pairwise_hud_clearance = graph_overlays::pairwise_hud_clearance_pt(gs_opt, doc, mat_rect);
    let fit_scale = ((mat_rect.width() - 28.0).max(40.0) / scene_w_pt)
        .min((mat_rect.height() - 28.0 - pairwise_hud_clearance).max(40.0) / scene_h_pt)
        .clamp_or_lo(0.05, 4.0);
    if state.fit_zoom_active {
        state.last_fit_scale = fit_scale;
    }
    let eff_scale = if state.fit_zoom_active { fit_scale } else { zoom.clamp_or_lo(0.1, 8.0) };
    if (state.last_effective_scale - eff_scale).abs() > 1e-4 {
        ui.ctx().request_repaint();
    }
    state.last_effective_scale = eff_scale;
    let paper_size = vec2(scene_w_pt * eff_scale, scene_h_pt * eff_scale);
    let pan = resolve_canvas_pan(app, state, ctx_in.is_secondary_split, paper_size, mat_rect);
    let unpanned_paper_center =
        pos2(mat_rect.center().x, mat_rect.top() + pairwise_hud_clearance + (mat_rect.height() - pairwise_hud_clearance) * 0.5);
    let paper_center = unpanned_paper_center + pan;
    let paper_rect = Rect::from_center_size(paper_center, paper_size);
    report.paper_rect_pt = Some(paper_rect);
    state.last_active_paper_sheet_id = Some(target_id.clone());
    state.last_paper_rect_pt = Some(paper_rect);
    state.last_scene_size_pt = Some([f64::from(scene_w_pt), f64::from(scene_h_pt)]);

    state::cancel_active_canvas_drag_on_escape(ui, ctx_in.enabled, state);

    if let (Some(tr_r), Some(lr_r)) = (top_ruler_rect, left_ruler_rect) {
        let ruler_dpi = if ls_opt.is_some() {
            ui.ctx().data(|d| d.get_temp::<u16>(egui::Id::unique("curvebook.trailing_studio.layout_dpi"))).map_or(300.0, f32::from)
        } else {
            96.0
        };
        render_canvas_rulers(
            ui,
            CanvasRulersSpec {
                sheet_id: target_id,
                mat_rect,
                top_r: tr_r,
                left_r: lr_r,
                paper_rect,
                scene_w_pt,
                scene_h_pt,
                eff_scale,
                unit: app.canvas_dialogs.ruler_unit,
                dpi: ruler_dpi,
                enabled: ctx_in.enabled,
                is_secondary_split: ctx_in.is_secondary_split,
                tokens,
            },
            state,
            meta,
        );
    }

    // Paint paper card (`paper_white`, `card_edge`, two-layer `elevation_strip`) inside clipped mat_rect.
    let clipped_painter = ui.painter().with_clip_rect(mat_rect);
    let snapped_paper = crate::egui_shell::ui_kit::snap_rect_px(paper_rect, clipped_painter.pixels_per_point());
    crate::egui_shell::ui_kit::paint_elevation_shadows(&clipped_painter, snapped_paper, CornerRadius::ZERO, tokens.elevation_strip);
    let edge_col = crate::egui_shell::ui_kit::card_edge_color(tokens);
    crate::egui_shell::ui_kit::paint_rect_snapped(
        &clipped_painter,
        snapped_paper,
        CornerRadius::ZERO,
        tokens.paper_white,
        Stroke::new(tokens.metrics.stroke_thin_pt, edge_col),
        StrokeKind::Inside,
    );

    if let Some(ref sc) = scene {
        composite_async_scene_texture(
            ui,
            app,
            CompositeSceneSpec {
                scene: sc,
                sheet_id: target_id,
                paper_rect: snapped_paper,
                viewport_rect: mat_rect,
                slot_tag,
                painter: &clipped_painter,
            },
            state,
        );
    }
    report.async_rendering_in_flight = state.slot.rendering_in_flight;

    if app.canvas_dialogs.grid_overlay_visible {
        paint_canvas_grid_overlay(&clipped_painter, mat_rect, paper_rect, scene_w_pt, scene_h_pt, app.canvas_dialogs.grid_overlay_spacing_pt, tokens);
        report.grid_overlay_shown = true;
    }

    let pointer_pos = ui.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.latest_pos()));
    let pointer_owns_layer = |p: egui::Pos2| ui.ctx().layer_id_at(p).is_none_or(|top| top == ui.layer_id());
    let over_canvas = pointer_pos.is_some_and(|p| mat_rect.contains(p) && pointer_owns_layer(p)) || (pointer_pos.is_none() && resp.hovered());
    let space_pan_engaged = state::sync_space_pan_engaged(ui, app, state, ctx_in.enabled, over_canvas);
    report.space_pan_active = space_pan_engaged;
    let hud_ctx_in = CanvasViewContext { enabled: ctx_in.enabled && !space_pan_engaged, ..ctx_in };

    paint_and_interact_user_guides(
        ui,
        app,
        &UserGuidesInput {
            painter: &clipped_painter,
            sheet_id: target_id,
            mat_rect,
            paper_rect,
            scene_size_pt: (scene_w_pt, scene_h_pt),
            enabled: hud_ctx_in.enabled,
            is_secondary_split: ctx_in.is_secondary_split,
            tokens,
        },
        state,
    );

    if let Some(gs) = gs_opt
        && let Some(ref sc) = scene
    {
        render_graph_hud_overlays(
            ui,
            GraphHudInput {
                painter: &clipped_painter,
                app,
                gs,
                scene: sc,
                point_index,
                mat_rect,
                paper_rect,
                canvas_resp: &resp,
                ctx_in: &hud_ctx_in,
            },
            state,
            meta,
            intents,
            &mut report,
        );
    } else if let Some(ls) = ls_opt {
        render_layout_hud_overlays(
            ui,
            LayoutHudInput {
                painter: &clipped_painter,
                app,
                ls,
                scene: scene.as_deref(),
                mat_rect,
                paper_rect,
                eff_scale,
                canvas_resp: &resp,
                ctx_in: &hud_ctx_in,
            },
            state,
            meta,
            intents,
            &mut report,
        );
    }

    async_raster::drag_preview::paint_pending_drag_overlay(&clipped_painter, state);

    let live_region_id = if ctx_in.is_secondary_split { "canvas_secondary" } else { "canvas_primary" };
    a11y_spatial::emit_polite_live_region(ui, live_region_id, crate::tr(&app.locale, "a11y.live_region.canvas"), state.live_announcements.latest());

    // Edge-scrolling during active layout/annotation drag when pointer is held near a canvas edge.
    if hud_ctx_in.enabled
        && (state.layout_drag.is_some() || state.image_gesture.is_some())
        && let Some(ptr) = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()))
    {
        let vp = RectPt::new(f64::from(mat_rect.left()), f64::from(mat_rect.top()), f64::from(mat_rect.width()), f64::from(mat_rect.height()));
        let delta =
            compute_edge_scroll_delta(vp, PointPt::new(f64::from(ptr.x), f64::from(ptr.y)), [f64::from(pan.x), f64::from(pan.y)], 28.0, 12.0, 2000.0);
        if delta[0].abs() > 1e-4 || delta[1].abs() > 1e-4 {
            #[allow(clippy::cast_possible_truncation)]
            intents.push(UiIntent::CanvasPanDelta { secondary: ctx_in.is_secondary_split, delta_x: delta[0] as f32, delta_y: delta[1] as f32 });
            ui.ctx().request_repaint();
        }
    }

    // Canvas image drag-and-drop: embed PNG/JPEG/TIFF at drop scene coordinates via Session::execute.
    if ctx_in.enabled {
        handle_canvas_image_drop(
            ui,
            &ImageDropCtx {
                painter: &clipped_painter,
                sheet_id: target_id,
                is_layout: ls_opt.is_some(),
                mat_rect,
                paper_rect,
                scene_size_pt: (scene_w_pt, scene_h_pt),
                tokens,
            },
            intents,
        );
    }

    // Hold-to-engage Space-drag (A-B-A) panning (`I4.8`, `DP4.4`, `R36.12`): view navigation stays off Undo.
    if space_pan_engaged {
        state::handle_space_pan_drag(ui, &resp, state, ctx_in.is_secondary_split, intents);
    }

    // Pan gesture when dragging empty canvas with middle-mouse
    if ctx_in.enabled && resp.dragged_by(egui::PointerButton::Middle) {
        let drag_delta = resp.drag_delta();
        if drag_delta != egui::Vec2::ZERO {
            intents.push(UiIntent::CanvasPanDelta { secondary: ctx_in.is_secondary_split, delta_x: drag_delta.x, delta_y: drag_delta.y });
        }
    }

    // Wheel pan / Ctrl+Meta wheel zoom / trackpad pinch zoom over canvas viewport (`I4.8`, `ID13`)
    if ctx_in.enabled && over_canvas {
        let anchor = pointer_pos.unwrap_or(unpanned_paper_center);
        let anchor_pt = [f64::from(anchor.x - unpanned_paper_center.x), f64::from(anchor.y - unpanned_paper_center.y)];
        let zoom_delta = ui.input(|i| i.zoom_delta());
        if zoom_delta.is_finite() && (zoom_delta - 1.0).abs() > 1e-4 {
            intents.push(UiIntent::CanvasPinchZoom { secondary: ctx_in.is_secondary_split, scale_delta: f64::from(zoom_delta), anchor_pt });
        }
        let (scroll_delta, mods) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers));
        if scroll_delta != egui::Vec2::ZERO {
            if mods.ctrl || mods.command || mods.mac_cmd {
                let scale_delta = (f64::from(-scroll_delta.y) * 0.002).exp().clamp_or_lo(0.5, 2.0);
                intents.push(UiIntent::CanvasPinchZoom { secondary: ctx_in.is_secondary_split, scale_delta, anchor_pt });
            } else {
                intents.push(UiIntent::CanvasPanDelta { secondary: ctx_in.is_secondary_split, delta_x: scroll_delta.x, delta_y: scroll_delta.y });
            }
            ui.input_mut(|i| {
                i.smooth_scroll_delta = egui::Vec2::ZERO;
            });
        }
    }

    state.sheet_viewports.insert(
        target_id.clone(),
        CanvasPerSheetViewportState {
            pan_pt: state.pan_pt,
            selected_panel_index: state.selected_panel_index,
            selected_graph_annotation: state.selected_graph_annotation,
            fit_zoom_active: state.fit_zoom_active,
            last_fit_scale: state.last_fit_scale,
            manual_zoom: state.manual_zoom,
            user_zoomed_in_session: state.user_zoomed_in_session,
        },
    );

    report.hover_readout = state.hover_readout.clone();
    report
}

fn resolve_canvas_pan(app: &UiApp, state: &mut CanvasViewEguiState, is_secondary_split: bool, paper_size: egui::Vec2, mat_rect: Rect) -> egui::Vec2 {
    if !is_secondary_split
        && let Some(prev_split) = state.last_split_enabled
        && prev_split != app.split.enabled
    {
        #[allow(clippy::cast_possible_truncation)]
        let shared = [app.canvas_dialogs.canvas.pan_pt.x as f32, app.canvas_dialogs.canvas.pan_pt.y as f32];
        if app.split.enabled {
            state.pan_pt[0] += shared[0];
            state.pan_pt[1] += shared[1];
        } else {
            state.pan_pt[0] -= shared[0];
            state.pan_pt[1] -= shared[1];
        }
    }
    state.last_split_enabled = Some(app.split.enabled);
    let max_pan_x = (paper_size.x * 0.5 + mat_rect.width() * 0.5 - 32.0).max(0.0);
    let max_pan_y = (paper_size.y * 0.5 + mat_rect.height() * 0.5 - 32.0).max(0.0);
    state.last_max_pan_pt = Some([max_pan_x, max_pan_y]);
    if app.split.enabled {
        state.pan_pt[0] = state.pan_pt[0].clamp_or_lo(-max_pan_x, max_pan_x);
        state.pan_pt[1] = state.pan_pt[1].clamp_or_lo(-max_pan_y, max_pan_y);
        vec2(state.pan_pt[0], state.pan_pt[1])
    } else {
        #[allow(clippy::cast_possible_truncation)]
        let raw = vec2(state.pan_pt[0] + app.canvas_dialogs.canvas.pan_pt.x as f32, state.pan_pt[1] + app.canvas_dialogs.canvas.pan_pt.y as f32);
        vec2(raw.x.clamp_or_lo(-max_pan_x, max_pan_x), raw.y.clamp_or_lo(-max_pan_y, max_pan_y))
    }
}

fn is_supported_image_extension(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "tif" | "tiff"))
}

struct ImageDropCtx<'a> {
    painter: &'a egui::Painter,
    sheet_id: &'a SheetId,
    is_layout: bool,
    mat_rect: Rect,
    paper_rect: Rect,
    scene_size_pt: (f32, f32),
    tokens: &'a Tokens,
}

fn handle_canvas_image_drop(ui: &egui::Ui, drop: &ImageDropCtx<'_>, intents: &mut PendingUiIntents) {
    let ImageDropCtx { painter, sheet_id, is_layout, mat_rect, paper_rect, scene_size_pt, tokens } = *drop;
    let pointer_pos = ui.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.latest_pos()));
    let over_canvas = pointer_pos.is_some_and(|p| mat_rect.contains(p) && ui.ctx().layer_id_at(p).is_none_or(|top| top == ui.layer_id()));
    let hovering_image = over_canvas
        && ui.input(|i| {
            i.raw.hovered_files.iter().any(|f| f.path.as_deref().is_some_and(is_supported_image_extension) || f.mime.starts_with("image/"))
        });
    if hovering_image {
        painter.rect_stroke(mat_rect.shrink(2.0), CornerRadius::ZERO, Stroke::new(2.0, tokens.accent), StrokeKind::Inside);
    }

    let dropped = ui.input(|i| i.raw.dropped_files.clone());
    if dropped.is_empty() || !over_canvas {
        return;
    }
    let sx = (paper_rect.width() / scene_size_pt.0.max(1.0)).max(1e-4);
    let sy = (paper_rect.height() / scene_size_pt.1.max(1.0)).max(1e-4);
    let anchor = pointer_pos.unwrap_or(paper_rect.center());
    let scene_w = f64::from(scene_size_pt.0.max(1.0));
    let scene_h = f64::from(scene_size_pt.1.max(1.0));
    let drop_x = f64::from((anchor.x - paper_rect.left()) / sx);
    let drop_y = f64::from((anchor.y - paper_rect.top()) / sy);
    let cmd = if is_layout { "layout.insertImage" } else { "graph.insertImage" };

    for (offset_idx, file) in dropped.iter().enumerate() {
        let shift = (offset_idx as f64) * 14.0;
        let clamped = state::hard_clamp_rect_to_scene(curvebook_doc::RectPt::new(drop_x + shift, drop_y + shift, 180.0, 120.0), scene_w, scene_h);
        let bounds = [clamped.x, clamped.y, clamped.width, clamped.height];
        let path = file.path();
        if is_supported_image_extension(path)
            && let Some(path_str) = path.to_str()
        {
            // Path confinement (`WorkdirGuard`) and `MAX_IMAGE_ASSET_BYTES` are enforced by `Session::execute`.
            intents.push_engine(cmd, json!({ "sheet_id": sheet_id.as_str(), "path": path_str, "bounds_pt": bounds }));
        }
    }
}

fn sync_canvas_sheet_viewport_state(
    state: &mut CanvasViewEguiState,
    doc: &ProjectDocument,
    canvas_dialogs: &crate::dialogs_canvas::CanvasDialogState,
    target_id: &SheetId,
) {
    state.sheet_viewports.retain(|sid, _| doc.graph_sheet(sid).is_some() || doc.layout_sheet(sid).is_some());
    if state.active_viewport_sheet.as_ref() == Some(target_id) {
        return;
    }
    if let Some(prev_id) = state.active_viewport_sheet.as_ref() {
        state.sheet_viewports.insert(
            prev_id.clone(),
            CanvasPerSheetViewportState {
                pan_pt: state.pan_pt,
                selected_panel_index: state.selected_panel_index,
                selected_graph_annotation: state.selected_graph_annotation,
                fit_zoom_active: state.fit_zoom_active,
                last_fit_scale: state.last_fit_scale,
                manual_zoom: state.manual_zoom,
                user_zoomed_in_session: state.user_zoomed_in_session,
            },
        );
    }
    if let Some(saved) = state.sheet_viewports.get(target_id).cloned() {
        state.pan_pt = saved.pan_pt;
        state.selected_panel_index = saved.selected_panel_index;
        state.selected_graph_annotation = saved.selected_graph_annotation;
        state.last_fit_scale = saved.last_fit_scale;
        // Do not restore a saved `fit = false` unless the user explicitly zoomed this sheet in this session (`R29.1`).
        let zoomed_in_session = saved.user_zoomed_in_session && canvas_dialogs.is_sheet_zoomed_in_session(target_id);
        if zoomed_in_session {
            state.fit_zoom_active = saved.fit_zoom_active;
            state.manual_zoom = saved.manual_zoom;
            state.user_zoomed_in_session = true;
        } else {
            state.fit_zoom_active = true;
            state.manual_zoom = 1.0;
            state.user_zoomed_in_session = false;
        }
    } else if state.active_viewport_sheet.is_some() {
        state.pan_pt = [0.0, 0.0];
        state.selected_panel_index = None;
        state.selected_graph_annotation = None;
        state.fit_zoom_active = true;
        state.last_fit_scale = 1.0;
        state.manual_zoom = 1.0;
        state.user_zoomed_in_session = false;
    } else if !state.user_zoomed_in_session {
        state.fit_zoom_active = true;
        state.last_fit_scale = 1.0;
        state.manual_zoom = 1.0;
    }
    state.editing_textbox = None;
    state.editing_user_guide = None;
    state.image_gesture = None;
    state.space_pan_active = false;
    state.space_pan_dragging = false;
    state.active_viewport_sheet = Some(target_id.clone());
}

fn render_layout_breadcrumb_bar(
    ui: &mut egui::Ui,
    bc_rect: Rect,
    (ls, gs_opt): (&LayoutSheet, Option<&GraphSheet>),
    state: &mut CanvasViewEguiState,
    ctx_in: &CanvasViewContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    ui.painter().rect_filled(bc_rect, CornerRadius::ZERO, tokens.header_bg);
    ui.painter().line_segment([bc_rect.left_bottom(), bc_rect.right_bottom()], Stroke::new(1.0, tokens.divider));

    ui.scope_builder(egui::UiBuilder::new().max_rect(bc_rect.shrink2(vec2(8.0, 2.0))), |ui| {
        ui.set_clip_rect(bc_rect);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let ret_lbl = "← Return to Layout";
            let ret_btn = crate::egui_shell::ui_kit::egui_button(
                ui,
                egui::RichText::new(ret_lbl).strong().color(tokens.text_strong),
                crate::egui_shell::ui_kit::ButtonRole::Secondary,
                false,
            )
            .fill(tokens.active_bg);
            let ret_resp = ui.add_enabled(enabled, ret_btn);
            meta.record_response(
                ui,
                &ret_resp,
                FrameInspectEntryInput {
                    widget_id: "canvas.return_to_layout",
                    role: "button",
                    label: ret_lbl,
                    command_id: Some("sheet.select"),
                    value: Some(json!({ "layout_sheet_id": ls.id.as_str() })),
                    enabled,
                    disabled_reason: (!enabled).then_some("modal dialog is active"),
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
            if ret_resp.clicked() && enabled {
                let target_layout = ls.id.clone();
                state.slot.layout_return_breadcrumb = None;
                intents.push_engine("sheet.select", json!({ "sheet_id": target_layout.as_str() }));
            }

            let graph_title = gs_opt.map_or("Graph", |g| g.title.as_str());
            ui.colored_label(tokens.text_muted, format!("{}  ›  {}", ls.title, graph_title));
        });
    });
}
