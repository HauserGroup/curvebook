//! Split-pane center-stage layout, headers, ratio management, and two-way brushing.

use std::collections::HashMap;
use std::sync::Arc;

use super::{
    ActiveWorkspacePane, BTreeMap, CenterStageContext, CenterStageEguiState, CenterStageMode, CornerRadius, DATA_RESULTS_MAX_SPLIT_RATIO,
    DATA_RESULTS_MIN_SPLIT_RATIO, DATA_RESULTS_PADDING_PT, DEFAULT_SPLIT_RATIO, EguiShellViewState, FontId, FrameInspectMeta, GridCellCoord, Id,
    LayoutMetrics, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO, PendingUiIntents, ProjectDocument, Rect, RichText, SPLITTER_VISUAL_PT, SafeClamp, Sense,
    SheetId, SinglePaneTarget, SplitOrientation, SplitPaneSlot, Stroke, Tokens, UiApp, UiIntent, ZLayer, doc_sheet_title, dropdown, inspect_input,
    json, mode_for_sheet, pos2, record_region_meta, render_single_pane_mode, tr, tr_or_fallback, vec2,
};

pub(super) fn resolve_split_orientation(work_rect: Rect, metrics: &LayoutMetrics) -> SplitOrientation {
    if work_rect.width() >= metrics.split_vertical_breakpoint_w {
        SplitOrientation::Horizontal
    } else if work_rect.height() >= metrics.split_vertical_min_h {
        SplitOrientation::Vertical
    } else {
        SplitOrientation::CompactSinglePane
    }
}

/// Pane drawn when the window has room for only one: the one holding the active sheet, else the focused one.
pub(super) fn compact_visible_slot(
    doc: &ProjectDocument,
    primary_id: Option<&SheetId>,
    secondary_id: Option<&SheetId>,
    focused: SplitPaneSlot,
) -> SplitPaneSlot {
    if doc.active_sheet_id.as_ref() == secondary_id && primary_id != secondary_id {
        SplitPaneSlot::Secondary
    } else if doc.active_sheet_id.as_ref() == primary_id {
        SplitPaneSlot::Primary
    } else {
        focused
    }
}

fn resolve_effective_split_ratio(app: &UiApp, state: &mut CenterStageEguiState, current_pair: Option<&(SheetId, SheetId)>) -> f32 {
    if state.last_seen_app_split_ratio != Some(app.split.ratio) {
        if state.last_seen_app_split_ratio.is_some() && state.auto_ratio_pending_pair.as_ref() != current_pair {
            state.manual_ratio_pair = current_pair.cloned();
            state.auto_ratio_pending_pair = None;
        }
        state.last_seen_app_split_ratio = Some(app.split.ratio);
        state.split_ratio_override = Some((app.split.ratio as f32).clamp_or_lo(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO));
    }
    state.split_ratio_override.unwrap_or(app.split.ratio as f32).clamp_or_lo(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
}

fn resolve_data_results_pair(doc: &ProjectDocument, primary_id: Option<&SheetId>, secondary_id: Option<&SheetId>) -> Option<(SheetId, bool)> {
    let (Some(p), Some(s)) = (primary_id, secondary_id) else {
        return None;
    };
    if doc.data_sheet(p).is_some() && doc.result_sheet(s).is_some() {
        Some((s.clone(), false))
    } else if doc.result_sheet(p).is_some() && doc.data_sheet(s).is_some() {
        Some((p.clone(), true))
    } else {
        None
    }
}

fn compute_data_results_initial_split_ratio(
    natural_table_width_pt: f32,
    work_width_pt: f32,
    scrollbar_w_pt: f32,
    padding_pt: f32,
    results_is_primary: bool,
) -> f64 {
    let avail_w = f64::from((work_width_pt - SPLITTER_VISUAL_PT).max(1.0));
    let needed_results_w = f64::from((natural_table_width_pt + scrollbar_w_pt + padding_pt).max(0.0));
    let results_frac = needed_results_w / avail_w;
    let raw_primary = if results_is_primary { results_frac } else { 1.0 - results_frac };
    raw_primary.clamp_or_lo(DATA_RESULTS_MIN_SPLIT_RATIO, DATA_RESULTS_MAX_SPLIT_RATIO)
}

struct SplitPaneSpec<'a> {
    slot: SplitPaneSlot,
    pane_rect: Rect,
    sheet_id: Option<&'a SheetId>,
    other_sheet_id: Option<&'a SheetId>,
    last_active_data_sheet_id: Option<&'a SheetId>,
    locale: &'a str,
    enabled: bool,
    focused: bool,
}

struct SplitPaneHeaderSpec<'a> {
    slot: SplitPaneSlot,
    header_rect: Rect,
    sheet_id: Option<&'a SheetId>,
    other_sheet_id: Option<&'a SheetId>,
    last_active_data_sheet_id: Option<&'a SheetId>,
    locale: &'a str,
    tokens: &'a Tokens,
    enabled: bool,
    focused: bool,
}

pub(super) fn render_compact_split_stage(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    views: &mut EguiShellViewState,
    ctx_in: &CenterStageContext<'_>,
    work_rect: Rect,
    enabled: bool,
    report: &mut super::CenterStageFrameReport,
) {
    let doc = rcx.app.document();
    let (primary_owned, secondary_owned) = rcx.app.split.resolve_pane_sheets(doc);
    let (primary_id, secondary_id) = (primary_owned.as_ref(), secondary_owned.as_ref());
    let visible_slot = compact_visible_slot(doc, primary_id, secondary_id, views.center_stage.focused_split_pane);
    let show_secondary = visible_slot == SplitPaneSlot::Secondary;
    let visible_sheet = if show_secondary { secondary_id } else { primary_id };
    views.center_stage.focused_split_pane = visible_slot;
    report.primary_rect_pt = Some(work_rect);
    report.secondary_rect_pt = None;

    let header_h = rcx.tokens.metrics.panel_header_h.min(work_rect.height());
    let header_rect = Rect::from_min_max(work_rect.min, pos2(work_rect.right(), work_rect.top() + header_h));
    let body_rect = Rect::from_min_max(pos2(work_rect.left(), header_rect.bottom()), work_rect.max);
    let compact_click_in_pane = enabled
        && ui
            .input(|i| (i.pointer.primary_pressed() || i.pointer.primary_clicked()).then(|| i.pointer.interact_pos()).flatten())
            .is_some_and(|p| body_rect.contains(p) && ui.ctx().layer_id_at(p).is_none_or(|l| l.order <= ui.layer_id().order));
    if compact_click_in_pane && ctx_in.focused_pane != ActiveWorkspacePane::MainCanvasOrGrid {
        rcx.intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::MainCanvasOrGrid });
    }
    let compact_pane_focused = enabled && (ctx_in.focused_pane == ActiveWorkspacePane::MainCanvasOrGrid || compact_click_in_pane);
    render_compact_split_flip_header(ui, rcx, header_rect, (primary_id, secondary_id), (show_secondary, enabled, compact_pane_focused));
    let pane_mode = visible_sheet.map_or(CenterStageMode::Welcome, |id| mode_for_sheet(doc, id));
    let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body_rect).layout(egui::Layout::top_down(egui::Align::Min)));
    body_ui.set_clip_rect(body_rect);
    render_single_pane_mode(
        &mut body_ui,
        rcx,
        views,
        SinglePaneTarget {
            mode: pane_mode,
            sheet_id: visible_sheet,
            slot: visible_slot,
            allow_formula_bar: true,
            enabled,
            pane_focused: compact_pane_focused,
        },
        ctx_in,
        report,
    );
    sync_two_way_split_brushing(rcx.app, views, primary_id, secondary_id, rcx.intents);
}

fn try_apply_data_results_initial_ratio(
    ui: &egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    views: &mut EguiShellViewState,
    work_width_pt: f32,
    current_pair: Option<&(SheetId, SheetId)>,
    data_results_config: Option<&(SheetId, bool)>,
    pre_render: bool,
) -> Option<f32> {
    let app = rcx.app;
    let intents = &mut *rcx.intents;
    let pair = current_pair?;
    let (rs_id, results_is_primary) = data_results_config?;
    if views.center_stage.auto_ratio_pending_pair.as_ref() != Some(pair) || views.center_stage.manual_ratio_pair.as_ref() == Some(pair) {
        return None;
    }
    let doc = app.document();
    let res_state = if *results_is_primary { &views.results_view } else { &views.center_stage.secondary_results_view };
    let active_tab_idx =
        doc.result_sheet(rs_id).map_or(0, |rs| res_state.active_tab_for_sheet(rs_id, rs.tabs.len(), app.canvas_dialogs.result_view.active_tab_index));
    let nat_w = if pre_render {
        res_state
            .natural_table_width_for_sheet(rs_id, active_tab_idx)
            .or_else(|| views.results_view.natural_table_width_for_sheet(rs_id, active_tab_idx))
            .or_else(|| views.center_stage.secondary_results_view.natural_table_width_for_sheet(rs_id, active_tab_idx))
    } else {
        res_state.natural_table_width_for_sheet(rs_id, active_tab_idx)
    };
    let Some(nat_w) = nat_w.filter(|w| w.is_finite() && *w > 0.0) else {
        if !pre_render {
            views.center_stage.auto_ratio_pending_pair = None;
        }
        return None;
    };
    let scroll_w = ui.spacing().scroll.allocated_width().max(crate::egui_shell::LayoutMetrics::CANONICAL.scrollbar_gutter_pt());
    let init_ratio = compute_data_results_initial_split_ratio(nat_w, work_width_pt, scroll_w, DATA_RESULTS_PADDING_PT, *results_is_primary);
    views.center_stage.split_ratio_override = Some(init_ratio as f32);
    views.center_stage.last_seen_app_split_ratio = Some(init_ratio);
    views.center_stage.auto_ratio_pending_pair = None;
    if (app.split.ratio - init_ratio).abs() > 1e-4 {
        intents.push(UiIntent::SetSplitRatio { ratio: init_ratio });
    }
    if !pre_render {
        ui.ctx().request_repaint();
    }
    Some(init_ratio as f32)
}

fn sync_split_pane_click_focus(
    ui: &egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    ctx_in: &CenterStageContext<'_>,
    views: &mut CenterStageEguiState,
    pair: (Option<&SheetId>, Option<&SheetId>),
    rects: (Rect, Rect, Rect),
    enabled: bool,
) -> Option<SplitPaneSlot> {
    let doc = rcx.app.document();
    let intents = &mut *rcx.intents;
    let (primary_id, secondary_id) = pair;
    let (primary_rect, secondary_rect, divider_hit_rect) = rects;
    if !enabled {
        return None;
    }
    let panel_h = ctx_in.tokens.metrics.panel_header_h;
    let body_of = |r: Rect| Rect::from_min_max(pos2(r.left(), r.top() + panel_h.min(r.height())), r.max);
    let click_pos = ui
        .input(|i| {
            (i.pointer.primary_pressed() || i.pointer.primary_clicked() || i.pointer.secondary_pressed() || i.pointer.secondary_clicked())
                .then(|| i.pointer.interact_pos())
                .flatten()
        })
        .filter(|p| !divider_hit_rect.contains(*p) && ui.ctx().layer_id_at(*p).is_none_or(|l| l.order <= ui.layer_id().order))?;
    let slot = if body_of(primary_rect).contains(click_pos) {
        SplitPaneSlot::Primary
    } else if body_of(secondary_rect).contains(click_pos) {
        SplitPaneSlot::Secondary
    } else {
        return None;
    };
    let slot_changed = views.focused_split_pane != slot;
    views.focused_split_pane = slot;
    if ctx_in.focused_pane != ActiveWorkspacePane::MainCanvasOrGrid {
        intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::MainCanvasOrGrid });
    }
    let target_sid = match slot {
        SplitPaneSlot::Primary => primary_id,
        SplitPaneSlot::Secondary => secondary_id,
    };
    if let Some(sid) = target_sid
        && doc.active_sheet_id.as_ref() != Some(sid)
    {
        intents.push_engine("sheet.select", json!({ "sheet_id": sid.as_str(), "mode": "family" }));
    }
    if slot_changed {
        let te_id = Id::unique("formula_bar.input");
        ui.ctx().memory_mut(|m| {
            if m.focused() == Some(te_id) {
                m.surrender_focus(te_id);
            }
        });
        if rcx.app.grid.formula_bar.active {
            intents.push(UiIntent::CancelFormulaBar);
        }
        ui.ctx().request_repaint();
    }
    Some(slot)
}

pub(super) fn render_split_stage(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    views: &mut EguiShellViewState,
    ctx_in: &CenterStageContext<'_>,
    work_rect: Rect,
    enabled: bool,
    report: &mut super::CenterStageFrameReport,
) {
    let doc = rcx.app.document();
    let orientation = resolve_split_orientation(work_rect, &rcx.tokens.metrics);
    let (primary_id, secondary_id) = rcx.app.split.resolve_pane_sheets(doc);

    if orientation == SplitOrientation::CompactSinglePane {
        render_compact_split_stage(ui, rcx, views, ctx_in, work_rect, enabled, report);
        return;
    }

    let current_pair = primary_id.clone().zip(secondary_id.clone());
    let data_results_config = resolve_data_results_pair(doc, primary_id.as_ref(), secondary_id.as_ref());
    if views.center_stage.last_split_pair != current_pair {
        views.center_stage.last_split_pair = current_pair.clone();
        views.center_stage.manual_ratio_pair = None;
        views.center_stage.auto_ratio_pending_pair =
            if orientation == SplitOrientation::Horizontal && data_results_config.is_some() { current_pair.clone() } else { None };
    }

    let mut ratio = resolve_effective_split_ratio(rcx.app, &mut views.center_stage, current_pair.as_ref());
    if orientation == SplitOrientation::Horizontal
        && let Some(init_ratio) =
            try_apply_data_results_initial_ratio(ui, rcx, views, work_rect.width(), current_pair.as_ref(), data_results_config.as_ref(), true)
    {
        ratio = init_ratio;
    }

    let (mut primary_rect, mut divider_visual_rect, divider_hit_rect, mut secondary_rect) =
        compute_split_geometries(work_rect, orientation, ratio, ctx_in.tokens.metrics.splitter_hit_slop_w);

    let divider_resp =
        ui.interact(divider_hit_rect, Id::unique("center_stage.split.divider"), if enabled { Sense::click_and_drag() } else { Sense::hover() });
    divider_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, enabled, "Split Comparison Divider"));
    if enabled {
        let cursor = match orientation {
            SplitOrientation::Horizontal => egui::CursorIcon::ResizeHorizontal,
            SplitOrientation::Vertical | SplitOrientation::CompactSinglePane => egui::CursorIcon::ResizeVertical,
        };
        if divider_resp.hovered() || divider_resp.dragged() {
            ui.ctx().set_cursor_icon(cursor);
        }
        let mut new_ratio: Option<f32> = None;
        if divider_resp.double_clicked() {
            let is_data_graph = primary_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some())
                && secondary_id.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some());
            views.center_stage.manual_ratio_pair = current_pair.clone();
            views.center_stage.auto_ratio_pending_pair = None;
            new_ratio = Some(if is_data_graph { 0.40 } else { DEFAULT_SPLIT_RATIO });
        } else if divider_resp.dragged() {
            views.center_stage.split_dragging = true;
            views.center_stage.manual_ratio_pair = current_pair.clone();
            views.center_stage.auto_ratio_pending_pair = None;
            if let Some(pointer) = divider_resp.interact_pointer_pos() {
                let raw = match orientation {
                    SplitOrientation::Horizontal => (pointer.x - work_rect.left()) / work_rect.width().max(1.0),
                    SplitOrientation::Vertical | SplitOrientation::CompactSinglePane => (pointer.y - work_rect.top()) / work_rect.height().max(1.0),
                };
                new_ratio = Some(raw.clamp_or_lo(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO));
            }
        } else {
            views.center_stage.split_dragging = false;
        }
        if let Some(r) = new_ratio {
            ratio = r;
            views.center_stage.split_ratio_override = Some(ratio);
            views.center_stage.last_seen_app_split_ratio = Some(f64::from(ratio).clamp_or_lo(0.15, 0.85));
            rcx.intents.push(UiIntent::SetSplitRatio { ratio: f64::from(ratio) });
            (primary_rect, divider_visual_rect, _, secondary_rect) =
                compute_split_geometries(work_rect, orientation, ratio, ctx_in.tokens.metrics.splitter_hit_slop_w);
        }
    }

    let is_horizontal_split = matches!(orientation, SplitOrientation::Horizontal);
    let active_sash = enabled && (divider_resp.hovered() || divider_resp.dragged());
    let track_bg = if active_sash { ctx_in.tokens.hover_bg } else { ctx_in.tokens.panel_bg };
    let track_rect = if is_horizontal_split {
        Rect::from_center_size(divider_visual_rect.center(), vec2(divider_visual_rect.width().max(5.0), divider_visual_rect.height()))
    } else {
        Rect::from_center_size(divider_visual_rect.center(), vec2(divider_visual_rect.width(), divider_visual_rect.height().max(5.0)))
    };
    ui.painter().rect_filled(track_rect, CornerRadius::ZERO, track_bg);
    crate::egui_shell::ui_kit::paint_splitter_gutter(
        ui.painter(),
        ctx_in.tokens,
        track_rect,
        !is_horizontal_split,
        enabled,
        divider_resp.hovered(),
        divider_resp.dragged(),
    );
    // Centered draggable grip handle pill + subtle dots (#40).
    let grip_col = if active_sash { ctx_in.tokens.accent } else { ctx_in.tokens.text_muted };
    let grip_pill_size = if is_horizontal_split { vec2(3.0, 28.0) } else { vec2(28.0, 3.0) };
    let grip_pill = Rect::from_center_size(track_rect.center(), grip_pill_size);
    ui.painter().rect_filled(grip_pill, CornerRadius::same(2), grip_col.linear_multiply(if active_sash { 0.85 } else { 0.35 }));
    for step in [-1.0_f32, 0.0, 1.0] {
        let dot_pos = if is_horizontal_split {
            pos2(track_rect.center().x, track_rect.center().y + step * 6.0)
        } else {
            pos2(track_rect.center().x + step * 6.0, track_rect.center().y)
        };
        ui.painter().circle_filled(dot_pos, 1.25, grip_col);
    }
    rcx.meta.record_response(
        ui,
        &divider_resp,
        inspect_input("split.divider", "separator", "Split Comparison Divider", None, Some(json!({ "ratio": ratio })), enabled, ZLayer::SplitHandle),
    );

    report.primary_rect_pt = Some(primary_rect);
    report.secondary_rect_pt = Some(secondary_rect);

    let clicked_slot = sync_split_pane_click_focus(
        ui,
        rcx,
        ctx_in,
        &mut views.center_stage,
        (primary_id.as_ref(), secondary_id.as_ref()),
        (primary_rect, secondary_rect, divider_hit_rect),
        enabled,
    );

    let stage_has_focus = ctx_in.focused_pane == ActiveWorkspacePane::MainCanvasOrGrid || clicked_slot.is_some();
    let locale = rcx.app.locale.as_str();
    let last_ds_id = views.center_stage.last_active_data_sheet_id.clone();

    {
        let primary_focused = stage_has_focus && views.center_stage.focused_split_pane == SplitPaneSlot::Primary;
        render_split_pane_container(
            ui,
            rcx,
            views,
            ctx_in,
            SplitPaneSpec {
                slot: SplitPaneSlot::Primary,
                pane_rect: primary_rect,
                sheet_id: primary_id.as_ref(),
                other_sheet_id: secondary_id.as_ref(),
                last_active_data_sheet_id: last_ds_id.as_ref(),
                locale,
                enabled,
                focused: primary_focused,
            },
            report,
        );

        let secondary_focused = stage_has_focus && views.center_stage.focused_split_pane == SplitPaneSlot::Secondary;
        render_split_pane_container(
            ui,
            rcx,
            views,
            ctx_in,
            SplitPaneSpec {
                slot: SplitPaneSlot::Secondary,
                pane_rect: secondary_rect,
                sheet_id: secondary_id.as_ref(),
                other_sheet_id: primary_id.as_ref(),
                last_active_data_sheet_id: last_ds_id.as_ref(),
                locale,
                enabled,
                focused: secondary_focused,
            },
            report,
        );
    }

    if orientation == SplitOrientation::Horizontal {
        let _ = try_apply_data_results_initial_ratio(ui, rcx, views, work_rect.width(), current_pair.as_ref(), data_results_config.as_ref(), false);
    }

    sync_two_way_split_brushing(rcx.app, views, primary_id.as_ref(), secondary_id.as_ref(), rcx.intents);
}

pub(super) fn paint_split_header_chrome(ui: &egui::Ui, header_rect: Rect, tokens: &Tokens, focused: bool) {
    ui.painter().rect_filled(header_rect, CornerRadius::ZERO, tokens.workspace_header_bg);
    crate::egui_shell::ui_kit::paint_hline_snapped(
        ui.painter(),
        header_rect.left(),
        header_rect.right(),
        header_rect.bottom(),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
    if focused {
        crate::egui_shell::ui_kit::paint_hline_snapped(
            ui.painter(),
            header_rect.left(),
            header_rect.right(),
            header_rect.top() + 1.0,
            Stroke::new(tokens.metrics.stroke_focus_pt, tokens.accent),
        );
    }
}

fn render_compact_split_flip_header(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    header_rect: Rect,
    pair: (Option<&SheetId>, Option<&SheetId>),
    flags: (bool, bool, bool),
) {
    let doc = rcx.app.document();
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let (primary_id, secondary_id) = pair;
    let (show_secondary, enabled, focused) = flags;
    paint_split_header_chrome(ui, header_rect, tokens, focused);

    let p_title = primary_id.and_then(|id| doc_sheet_title(doc, id)).unwrap_or("Sheet 1");
    let s_title = secondary_id.and_then(|id| doc_sheet_title(doc, id)).unwrap_or("Sheet 2");

    let mut hdr_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(header_rect.shrink2(vec2(tokens.metrics.space_md, tokens.metrics.space_xxs)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    hdr_ui.set_clip_rect(header_rect);

    let close_w = 48.0;
    let seg_w = (hdr_ui.available_width() - close_w - tokens.metrics.space_md).max(120.0);
    hdr_ui.allocate_ui(vec2(seg_w, tokens.metrics.min_hit_target_pt + tokens.metrics.space_xs), |seg_ui| {
        let dis_reason = (!enabled).then_some(crate::i18n::tr(tokens.locale, "studio.disabled.modal_dialog_active"));
        let opts = [
            crate::egui_shell::ui_kit::SegmentedOption {
                widget_id: "split.compact.primary",
                label: p_title,
                tooltip: Some(p_title),
                value: None,
                disabled_reason: dis_reason,
            },
            crate::egui_shell::ui_kit::SegmentedOption {
                widget_id: "split.compact.secondary",
                label: s_title,
                tooltip: Some(s_title),
                value: None,
                disabled_reason: dis_reason,
            },
        ];
        if let Some(chosen) =
            crate::egui_shell::ui_kit::segmented_control(seg_ui, tokens, meta, &opts, usize::from(show_secondary), enabled, ZLayer::Workspace)
        {
            let target = if chosen == 1 { secondary_id } else { primary_id };
            if let Some(sid) = target {
                intents.push_engine("sheet.select", json!({ "sheet_id": sid.as_str(), "mode": "family" }));
            }
        }
    });

    hdr_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |right_ui| {
        let (_, clicked) = crate::egui_shell::ui_kit::secondary_button(
            right_ui,
            tokens,
            Some(meta),
            crate::egui_shell::ui_kit::ButtonSpec {
                widget_id: "split.close",
                command_id: Some("ui.split.toggle"),
                enabled,
                accent_text_when_selected: true,
                width: crate::egui_shell::ui_kit::ButtonWidth::FitText {
                    min_w: tokens.metrics.min_hit_target_pt,
                    max_w: right_ui.available_width().max(tokens.metrics.min_hit_target_pt),
                    pad_x: tokens.metrics.space_lg,
                },
                height: tokens.metrics.min_hit_target_pt,
                action_rank: Some(crate::menus::ActionRank::Secondary),
                ..crate::egui_shell::ui_kit::ButtonSpec::new("Close")
            },
        );
        if clicked {
            intents.push_ui("ui.split.toggle", json!({ "enabled": false }));
        }
    });
}

fn render_split_pane_container(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    views: &mut EguiShellViewState,
    ctx_in: &CenterStageContext<'_>,
    pane: SplitPaneSpec<'_>,
    report: &mut super::CenterStageFrameReport,
) {
    let SplitPaneSpec { slot, pane_rect, sheet_id, other_sheet_id, last_active_data_sheet_id, locale, enabled, focused } = pane;
    let doc = rcx.app.document();
    let header_h = rcx.tokens.metrics.panel_header_h.min(pane_rect.height());
    let header_rect = Rect::from_min_max(pane_rect.min, pos2(pane_rect.right(), pane_rect.top() + header_h));
    let body_rect = Rect::from_min_max(pos2(pane_rect.left(), header_rect.bottom()), pane_rect.max);

    render_split_pane_header(
        ui,
        rcx.app,
        SplitPaneHeaderSpec { slot, header_rect, sheet_id, other_sheet_id, last_active_data_sheet_id, locale, tokens: rcx.tokens, enabled, focused },
        rcx.meta,
        rcx.intents,
    );

    let pane_mode = sheet_id.map_or(CenterStageMode::Welcome, |id| mode_for_sheet(doc, id));
    let mut body_ui =
        ui.new_child(egui::UiBuilder::new().id_salt(("split_pane_body", slot)).max_rect(body_rect).layout(egui::Layout::top_down(egui::Align::Min)));
    body_ui.set_clip_rect(body_rect);

    let allow_formula_bar = !(slot == SplitPaneSlot::Secondary && other_sheet_id.is_some() && other_sheet_id == sheet_id);
    render_single_pane_mode(
        &mut body_ui,
        rcx,
        views,
        SinglePaneTarget { mode: pane_mode, sheet_id, slot, allow_formula_bar, enabled, pane_focused: focused },
        ctx_in,
        report,
    );

    let meta = &mut *rcx.meta;

    let pane_wid = match slot {
        SplitPaneSlot::Primary => "center.pane.primary",
        SplitPaneSlot::Secondary => "center.pane.secondary",
    };
    let pane_lbl = match slot {
        SplitPaneSlot::Primary => "Primary Split Pane",
        SplitPaneSlot::Secondary => "Secondary Split Pane",
    };
    let pane_a11y = ui.interact(pane_rect, Id::unique(("center_stage_pane_a11y", pane_wid)), Sense::hover());
    pane_a11y.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Region, enabled, pane_lbl));
    record_region_meta(meta, ui, &pane_a11y, inspect_input(pane_wid, "region", pane_lbl, None, None, enabled, ZLayer::Workspace));
}

#[derive(Debug, Clone)]
struct SplitDocCacheKey {
    mutation_seq: u64,
    doc_counts: [usize; 5],
    first_data_id: Option<SheetId>,
    first_data_title: Option<String>,
    last_data_id: Option<SheetId>,
    first_result_id: Option<SheetId>,
    first_graph_id: Option<SheetId>,
    first_layout_id: Option<SheetId>,
}

impl SplitDocCacheKey {
    fn from_app(app: &UiApp) -> Self {
        let doc = app.document();
        Self {
            mutation_seq: app.mutation_seq(),
            doc_counts: [doc.data_sheets.len(), doc.info_sheets.len(), doc.result_sheets.len(), doc.graph_sheets.len(), doc.layout_sheets.len()],
            first_data_id: doc.data_sheets.first().map(|s| s.id.clone()),
            first_data_title: doc.data_sheets.first().map(|s| s.title.clone()),
            last_data_id: doc.data_sheets.last().map(|s| s.id.clone()),
            first_result_id: doc.result_sheets.first().map(|s| s.id.clone()),
            first_graph_id: doc.graph_sheets.first().map(|s| s.id.clone()),
            first_layout_id: doc.layout_sheets.first().map(|s| s.id.clone()),
        }
    }

    fn matches(&self, app: &UiApp) -> bool {
        let doc = app.document();
        self.mutation_seq == app.mutation_seq()
            && self.doc_counts
                == [doc.data_sheets.len(), doc.info_sheets.len(), doc.result_sheets.len(), doc.graph_sheets.len(), doc.layout_sheets.len()]
            && self.first_data_id.as_ref() == doc.data_sheets.first().map(|s| &s.id)
            && self.first_data_title.as_deref() == doc.data_sheets.first().map(|s| s.title.as_str())
            && self.last_data_id.as_ref() == doc.data_sheets.last().map(|s| &s.id)
            && self.first_result_id.as_ref() == doc.result_sheets.first().map(|s| &s.id)
            && self.first_graph_id.as_ref() == doc.graph_sheets.first().map(|s| &s.id)
            && self.first_layout_id.as_ref() == doc.layout_sheets.first().map(|s| &s.id)
    }
}

#[derive(Debug, Clone)]
pub(super) struct CachedSplitHeaderDisambiguation {
    key: SplitDocCacheKey,
    pub(super) disambig: BTreeMap<SheetId, crate::workspace_nav::SheetDisambiguation>,
}

pub(super) fn cached_split_header_disambiguation(ctx: &egui::Context, app: &UiApp) -> Arc<CachedSplitHeaderDisambiguation> {
    let cache_id = Id::unique("curvebook_split_header_disambiguation_cache");
    if let Some(cached) = ctx.data(|d| d.get_temp::<Arc<CachedSplitHeaderDisambiguation>>(cache_id))
        && cached.key.matches(app)
    {
        return cached;
    }
    let built = Arc::new(CachedSplitHeaderDisambiguation {
        key: SplitDocCacheKey::from_app(app),
        disambig: crate::workspace_nav::compute_sheet_disambiguation(app.document()),
    });
    ctx.data_mut(|d| d.insert_temp(cache_id, Arc::clone(&built)));
    built
}

#[derive(Debug, Clone)]
pub(super) struct CachedGraphUpstreamDeps {
    key: SplitDocCacheKey,
    graph_deps: HashMap<SheetId, Vec<SheetId>>,
}

impl CachedGraphUpstreamDeps {
    pub(super) fn graph_depends_on(&self, graph_id: &SheetId, target_id: &SheetId) -> bool {
        self.graph_deps.get(graph_id).is_some_and(|deps| deps.binary_search(target_id).is_ok())
    }
}

pub(super) fn cached_graph_upstream_deps(ctx: &egui::Context, app: &UiApp) -> Arc<CachedGraphUpstreamDeps> {
    let cache_id = Id::unique("curvebook_split_graph_upstream_deps_cache");
    if let Some(cached) = ctx.data(|d| d.get_temp::<Arc<CachedGraphUpstreamDeps>>(cache_id))
        && cached.key.matches(app)
    {
        return cached;
    }
    let doc = app.document();
    let idx = doc.sheet_index();
    let mut graph_deps = HashMap::with_capacity(doc.graph_sheets.len());
    for graph in &doc.graph_sheets {
        graph_deps.insert(graph.id.clone(), idx.upstream_dependencies(&graph.id));
    }
    let built = Arc::new(CachedGraphUpstreamDeps { key: SplitDocCacheKey::from_app(app), graph_deps });
    ctx.data_mut(|d| d.insert_temp(cache_id, Arc::clone(&built)));
    built
}

enum SplitHeaderBadge {
    DataCoord { label: String },
    LinkedBrush { label: String, clear_widget_id: &'static str },
}

fn resolve_split_header_badge(
    ctx: &egui::Context,
    doc: &ProjectDocument,
    app: &UiApp,
    slot: SplitPaneSlot,
    sheet_id: Option<&SheetId>,
    other_sheet_id: Option<&SheetId>,
    last_active_data_sheet_id: Option<&SheetId>,
) -> Option<SplitHeaderBadge> {
    let sid = sheet_id?;
    if doc.data_sheet(sid).is_some() {
        let data_sheet_owns_grid = doc.active_sheet_id.as_ref() == Some(sid)
            || (!doc.active_sheet_id.as_ref().is_some_and(|aid| doc.data_sheet(aid).is_some())
                && (last_active_data_sheet_id == Some(sid)
                    || (last_active_data_sheet_id.is_none() && !other_sheet_id.is_some_and(|oid| doc.data_sheet(oid).is_some()))));
        let coord = if data_sheet_owns_grid {
            if let Some((xr, xs)) = app.grid.active_x_cell_for_sheet(sid) {
                Some(format!("R{}X{}", xr + 1, xs + 1))
            } else {
                app.grid.active_cell_for_sheet(sid).map(|c| format!("R{}C{}", c.row + 1, c.col + 1))
            }
        } else {
            app.brushed_cell.as_ref().filter(|b| &b.sheet_id == sid).map(|b| format!("R{}C{}", b.row + 1, b.col + 1))
        };
        return coord.map(|label| SplitHeaderBadge::DataCoord { label });
    }
    if doc.graph_sheet(sid).is_some()
        && let Some(brushed) = app.brushed_cell.as_ref()
    {
        let upstream = cached_graph_upstream_deps(ctx, app);
        if upstream.graph_depends_on(sid, &brushed.sheet_id) {
            let other_also_linked = other_sheet_id.is_some_and(|oid| upstream.graph_depends_on(oid, &brushed.sheet_id));
            let clear_widget_id = if slot == SplitPaneSlot::Primary && other_also_linked { "split.clear_brush.primary" } else { "split.clear_brush" };
            return Some(SplitHeaderBadge::LinkedBrush { label: format!("Brushed: R{}C{}", brushed.row + 1, brushed.col + 1), clear_widget_id });
        }
    }
    None
}

fn render_split_pane_header(
    ui: &mut egui::Ui,
    app: &UiApp,
    spec: SplitPaneHeaderSpec<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SplitPaneHeaderSpec { slot, header_rect, sheet_id, other_sheet_id, last_active_data_sheet_id, locale, tokens, enabled, focused } = spec;
    let doc = app.document();
    paint_split_header_chrome(ui, header_rect, tokens, focused);

    let header_wid = match slot {
        SplitPaneSlot::Primary => "split.header.primary",
        SplitPaneSlot::Secondary => "split.header.secondary",
    };
    let hdr_region = ui.interact(header_rect, Id::unique(("split_pane_header_region", header_wid)), Sense::hover());
    hdr_region.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Region, enabled, "Split Pane Header"));
    meta.record_response(ui, &hdr_region, inspect_input(header_wid, "region", "Split Pane Header", None, None, enabled, ZLayer::Workspace));
    crate::egui_shell::ui_kit::register_pane_header_rect(ui.ctx(), header_rect);

    let mut hdr_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(header_rect.shrink2(vec2(tokens.metrics.space_md, tokens.metrics.space_xs)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    hdr_ui.set_clip_rect(header_rect);
    hdr_ui.spacing_mut().item_spacing.x = tokens.metrics.space_xs;

    let sheet_section = sheet_id.and_then(|id| doc.sheet_section(id));
    let archetype_badge_opt = sheet_id.and_then(|id| doc.data_sheet(id)).map(|ds| (ds.id.clone(), crate::i18n::table_kind_label(locale, ds.kind())));

    let disambig_cache = cached_split_header_disambiguation(ui.ctx(), app);
    let disambig = &disambig_cache.disambig;
    let current_display: String = sheet_id
        .and_then(|id| doc_sheet_title(doc, id).map(|t| format_split_selector_label(id, t, disambig)))
        .unwrap_or_else(|| String::from("(None)"));
    let current_title = current_display.as_str();
    let sel_wid = match slot {
        SplitPaneSlot::Primary => "split.primary_selector",
        SplitPaneSlot::Secondary => "split.secondary_selector",
    };
    let header_badge = resolve_split_header_badge(ui.ctx(), doc, app, slot, sheet_id, other_sheet_id, last_active_data_sheet_id);
    let small_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let badge_needed_w = match &header_badge {
        Some(SplitHeaderBadge::DataCoord { label }) => {
            hdr_ui.painter().layout_no_wrap(label.clone(), small_font.clone(), tokens.text_primary).size().x + 6.0
        }
        Some(SplitHeaderBadge::LinkedBrush { label, .. }) => {
            let text_w = hdr_ui.painter().layout_no_wrap(label.clone(), small_font.clone(), tokens.text_primary).size().x;
            text_w + tokens.metrics.space_sm * 2.0 + 10.0 + hdr_ui.spacing().item_spacing.x + tokens.metrics.min_hit_target_pt
        }
        None => 0.0,
    };
    let body_font = FontId::proportional(tokens.metrics.font_ui_body_pt);
    let close_lbl = tr_or_fallback(locale, "w5.split.close", "Close");
    let swap_lbl = tr_or_fallback(locale, "w5.split.swap", "Swap");
    let close_w =
        (hdr_ui.painter().layout_no_wrap(close_lbl.to_owned(), body_font.clone(), tokens.text_primary).size().x + tokens.metrics.space_lg + 4.0)
            .max(tokens.metrics.min_hit_target_pt);
    let show_swap = matches!(slot, SplitPaneSlot::Secondary);
    let swap_w = if show_swap {
        (hdr_ui.painter().layout_no_wrap(swap_lbl.to_owned(), body_font, tokens.text_primary).size().x + tokens.metrics.space_lg + 4.0)
            .max(tokens.metrics.min_hit_target_pt)
    } else {
        0.0
    };
    let arch_w = archetype_badge_opt.as_ref().map_or(0.0, |(_, lbl)| {
        (hdr_ui.painter().layout_no_wrap((*lbl).to_owned(), small_font.clone(), tokens.text_primary).size().x + tokens.metrics.space_md + 4.0)
            .max(tokens.metrics.min_hit_target_pt)
            + tokens.metrics.space_xs
    });
    let right_reserve =
        (close_w + swap_w + arch_w + tokens.metrics.space_xs * 2.0 + tokens.metrics.space_sm).max(if show_swap { 104.0 } else { 56.0 });
    let item_sp = hdr_ui.spacing().item_spacing.x;
    let kind_icon_reserve = if sheet_section.is_some() { crate::egui_shell::icons::ICON_TEXT_PT + item_sp } else { 0.0 };
    let badge_reserve = if badge_needed_w > 0.0 { badge_needed_w + item_sp * 2.0 } else { 0.0 };
    let min_combo_w = if matches!(header_badge, Some(SplitHeaderBadge::LinkedBrush { .. })) { 32.0 } else { 72.0 };
    let combo_cap_w = (hdr_ui.available_width() - kind_icon_reserve - right_reserve - badge_reserve - item_sp).max(min_combo_w);
    let combo_w = (header_rect.width() * 0.48).clamp_or_lo(min_combo_w, 220.0).min(combo_cap_w);
    if let Some(section) = sheet_section {
        let (icon_rect, _) =
            hdr_ui.allocate_exact_size(vec2(crate::egui_shell::icons::ICON_TEXT_PT, crate::egui_shell::icons::ICON_TEXT_PT), Sense::hover());
        let icon_color = if focused { tokens.text_strong } else { tokens.icon };
        crate::egui_shell::icons::paint_icon(
            hdr_ui.painter(),
            icon_rect,
            crate::egui_shell::icons::sheet_section_icon(section),
            crate::egui_shell::icons::IconWeight::Regular,
            icon_color,
        );
    }
    let title_color = if focused { tokens.text_strong } else { tokens.text_muted };
    let combo = dropdown(("split_pane_sheet", slot), RichText::new(current_title).size(tokens.metrics.font_ui_body_pt).color(title_color))
        .width(combo_w)
        .enabled(enabled)
        .show_ui(&mut hdr_ui, |combo_ui| {
            let all_sheets = collect_all_sheet_ids(doc, disambig);
            for (cand_id, cand_title, kind_badge) in &all_sheets {
                let selected = sheet_id == Some(cand_id);
                if combo_ui
                    .add(crate::egui_shell::ui_kit::egui_button(
                        combo_ui,
                        format!("[{kind_badge}] {cand_title}"),
                        crate::egui_shell::ui_kit::ButtonRole::Toggle,
                        selected,
                    ))
                    .clicked()
                    && enabled
                {
                    let param_key = match slot {
                        SplitPaneSlot::Primary => "primary_sheet_id",
                        SplitPaneSlot::Secondary => "secondary_sheet_id",
                    };
                    intents.push_ui("ui.split.toggle", json!({ "enabled": true, param_key: cand_id.as_str() }));
                    if focused {
                        intents.push_engine("sheet.select", json!({ "sheet_id": cand_id.as_str(), "mode": "family" }));
                    }
                }
            }
        });
    let mut inspect = inspect_input(sel_wid, "combobox", current_title, Some("ui.split.toggle"), None, enabled, ZLayer::Workspace);
    inspect.ellipsized = combo.ellipsized;
    inspect.full_label = combo.ellipsized.then_some(current_title);
    meta.record_response(&hdr_ui, &combo.response, inspect);

    if let Some(badge) = header_badge
        && (hdr_ui.available_width() - right_reserve) >= badge_needed_w - 1.0
    {
        match badge {
            SplitHeaderBadge::DataCoord { label } => {
                let coord_wid = match slot {
                    SplitPaneSlot::Primary => "split.header.coord.primary",
                    SplitPaneSlot::Secondary => "split.header.coord.secondary",
                };
                let mut rt = RichText::new(&label).small();
                rt = if focused { rt.strong().color(tokens.text_strong) } else { rt.color(tokens.text_muted) };
                let resp = hdr_ui.label(rt);
                meta.record_response(&hdr_ui, &resp, inspect_input(coord_wid, "label", &label, None, None, true, ZLayer::Workspace));
            }
            SplitHeaderBadge::LinkedBrush { label, clear_widget_id } => {
                let brush_wid = match slot {
                    SplitPaneSlot::Primary => "split.header.brush.primary",
                    SplitPaneSlot::Secondary => "split.header.brush.secondary",
                };
                let pill_resp = crate::egui_shell::ui_kit::status_badge(
                    &mut hdr_ui,
                    tokens,
                    crate::egui_shell::ui_kit::StatusBadgeSpec::new(&label, crate::egui_shell::ui_kit::StatusBadgeTone::Provenance)
                        .with_cue(crate::egui_shell::ui_kit::StatusBadgeCue::Dot),
                );
                meta.record_response(&hdr_ui, &pill_resp, inspect_input(brush_wid, "label", &label, None, None, true, ZLayer::Workspace));
                let clear_lbl = tr_or_fallback(locale, "w5.split.close", "Close");
                let (_, clear_alloc) = hdr_ui.allocate_exact_size(
                    egui::Vec2::splat(tokens.metrics.min_hit_target_pt),
                    if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                );
                let clear_resp = crate::egui_shell::ui_kit::paint_icon_button_named(
                    &mut hdr_ui,
                    clear_alloc,
                    crate::egui_shell::icons::IconId::X,
                    clear_lbl,
                    clear_lbl,
                    false,
                );
                meta.record_response(
                    &hdr_ui,
                    &clear_resp,
                    inspect_input(clear_widget_id, "button", clear_lbl, None, None, enabled, ZLayer::Workspace),
                );
                if clear_resp.clicked() && enabled {
                    intents.push(UiIntent::ClearBrush);
                }
            }
        }
    }

    let (close_wid, swap_wid, arch_wid) = match slot {
        SplitPaneSlot::Primary => ("split.header.close.primary", "split.header.swap.primary", "split.header.archetype.primary"),
        SplitPaneSlot::Secondary => ("split.close", "split.swap", "split.header.archetype.secondary"),
    };
    hdr_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |right_ui| {
        right_ui.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
        let (_, close_clicked) = crate::egui_shell::ui_kit::secondary_button(
            right_ui,
            tokens,
            Some(meta),
            crate::egui_shell::ui_kit::ButtonSpec {
                widget_id: close_wid,
                command_id: Some("ui.split.toggle"),
                enabled,
                accent_text_when_selected: true,
                width: crate::egui_shell::ui_kit::ButtonWidth::FitText {
                    min_w: tokens.metrics.min_hit_target_pt,
                    max_w: right_ui.available_width().max(tokens.metrics.min_hit_target_pt),
                    pad_x: tokens.metrics.space_lg,
                },
                height: tokens.metrics.min_hit_target_pt,
                action_rank: Some(crate::menus::ActionRank::Secondary),
                ..crate::egui_shell::ui_kit::ButtonSpec::new(close_lbl)
            },
        );
        if close_clicked {
            intents.push_ui("ui.split.toggle", json!({ "enabled": false }));
        }

        if show_swap {
            let swap_enabled = enabled && sheet_id.is_some() && other_sheet_id.is_some();
            let (_, swap_clicked) = crate::egui_shell::ui_kit::secondary_button(
                right_ui,
                tokens,
                Some(meta),
                crate::egui_shell::ui_kit::ButtonSpec {
                    widget_id: swap_wid,
                    command_id: Some("ui.split.toggle"),
                    enabled: swap_enabled,
                    disabled_reason: (!swap_enabled).then_some(if !enabled {
                        "Close the open dialog first"
                    } else {
                        "Open two sheets to swap panes"
                    }),
                    accent_text_when_selected: true,
                    width: crate::egui_shell::ui_kit::ButtonWidth::FitText {
                        min_w: tokens.metrics.min_hit_target_pt,
                        max_w: right_ui.available_width().max(tokens.metrics.min_hit_target_pt),
                        pad_x: tokens.metrics.space_lg,
                    },
                    height: tokens.metrics.min_hit_target_pt,
                    action_rank: Some(crate::menus::ActionRank::Secondary),
                    ..crate::egui_shell::ui_kit::ButtonSpec::new(swap_lbl)
                },
            );
            if swap_clicked && let (Some(cur), Some(other)) = (sheet_id, other_sheet_id) {
                let (next_prim, next_sec) = match slot {
                    SplitPaneSlot::Primary => (other, cur),
                    SplitPaneSlot::Secondary => (cur, other),
                };
                intents.push_ui(
                    "ui.split.toggle",
                    json!({
                        "enabled": true,
                        "primary_sheet_id": next_prim.as_str(),
                        "secondary_sheet_id": next_sec.as_str(),
                    }),
                );
            }
        }

        if let Some((ds_id, arch_lbl)) = archetype_badge_opt {
            let arch_tip = tr(locale, "cmd.ui.table.convertArchetype.open");
            let (_, arch_clicked) = crate::egui_shell::ui_kit::secondary_button(
                right_ui,
                tokens,
                Some(meta),
                crate::egui_shell::ui_kit::ButtonSpec {
                    widget_id: arch_wid,
                    command_id: Some("ui.table.convertArchetype.open"),
                    value: Some(json!({ "sheet_id": ds_id.as_str() })),
                    tooltip: Some(arch_tip),
                    enabled,
                    width: crate::egui_shell::ui_kit::ButtonWidth::FitText {
                        min_w: tokens.metrics.min_hit_target_pt,
                        max_w: right_ui.available_width().max(tokens.metrics.min_hit_target_pt),
                        pad_x: tokens.metrics.space_md,
                    },
                    height: tokens.metrics.min_hit_target_pt,
                    font_size: tokens.metrics.font_ui_small_pt,
                    action_rank: Some(crate::menus::ActionRank::Secondary),
                    ..crate::egui_shell::ui_kit::ButtonSpec::new(arch_lbl)
                },
            );
            if arch_clicked {
                intents.push_ui("ui.table.convertArchetype.open", json!({ "sheet_id": ds_id.as_str() }));
            }
        }
    });
}

fn compute_split_geometries(work_rect: Rect, orientation: SplitOrientation, ratio: f32, hit_slop: f32) -> (Rect, Rect, Rect, Rect) {
    let half_vis = SPLITTER_VISUAL_PT * 0.5;
    let half_hit = hit_slop.max(SPLITTER_VISUAL_PT) * 0.5;
    match orientation {
        SplitOrientation::Horizontal => {
            let split_x = (work_rect.left() + work_rect.width() * ratio).clamp_or_lo(work_rect.left() + 48.0, work_rect.right() - 48.0);
            let left = Rect::from_min_max(work_rect.min, pos2(split_x - half_vis, work_rect.bottom()));
            let right = Rect::from_min_max(pos2(split_x + half_vis, work_rect.top()), work_rect.max);
            let vis = Rect::from_min_max(pos2(split_x - half_vis, work_rect.top()), pos2(split_x + half_vis, work_rect.bottom()));
            let hit = Rect::from_min_max(pos2(split_x - half_hit, work_rect.top()), pos2(split_x + half_hit, work_rect.bottom()));
            (left, vis, hit, right)
        }
        SplitOrientation::Vertical | SplitOrientation::CompactSinglePane => {
            let split_y = (work_rect.top() + work_rect.height() * ratio).clamp_or_lo(work_rect.top() + 48.0, work_rect.bottom() - 48.0);
            let top = Rect::from_min_max(work_rect.min, pos2(work_rect.right(), split_y - half_vis));
            let bottom = Rect::from_min_max(pos2(work_rect.left(), split_y + half_vis), work_rect.max);
            let vis = Rect::from_min_max(pos2(work_rect.left(), split_y - half_vis), pos2(work_rect.right(), split_y + half_vis));
            let hit = Rect::from_min_max(pos2(work_rect.left(), split_y - half_hit), pos2(work_rect.right(), split_y + half_hit));
            (top, vis, hit, bottom)
        }
    }
}

fn sync_two_way_split_brushing(
    app: &UiApp,
    views: &mut EguiShellViewState,
    primary_id: Option<&SheetId>,
    secondary_id: Option<&SheetId>,
    intents: &mut PendingUiIntents,
) {
    let doc = app.document();
    let grid_sheet_id = doc
        .active_sheet_id
        .as_ref()
        .filter(|id| doc.data_sheet(id).is_some())
        .cloned()
        .or_else(|| [primary_id, secondary_id].into_iter().flatten().find(|id| doc.data_sheet(id).is_some()).cloned());
    let Some(grid_id) = grid_sheet_id else {
        return;
    };

    let mut has_brush_intent = false;
    let mut selected_coord: Option<(Option<SheetId>, GridCellCoord)> = None;
    for intent in intents.intents() {
        match intent {
            UiIntent::BrushPoint { .. } | UiIntent::ClearBrush => has_brush_intent = true,
            UiIntent::SelectGridCell { sheet_id, coord } | UiIntent::ExtendGridSelection { sheet_id, coord } => {
                selected_coord = Some((sheet_id.clone(), *coord));
            }
            _ => {}
        }
    }

    if let Some((sel_sheet_id, coord)) = selected_coord {
        let brush_sheet = sel_sheet_id.filter(|id| doc.data_sheet(id).is_some()).unwrap_or(grid_id);
        views.center_stage.last_synced_grid_coord = Some(coord);
        if !has_brush_intent {
            intents.push(UiIntent::BrushPoint { sheet_id: brush_sheet, coord });
        }
        return;
    }

    if !has_brush_intent
        && doc.active_sheet_id.as_ref() == Some(&grid_id)
        && app.grid.selection_belongs_to(&grid_id)
        && app.grid.tool.active != views.center_stage.last_synced_grid_coord
    {
        views.center_stage.last_synced_grid_coord = app.grid.tool.active;
        if let Some(coord) = app.grid.tool.active {
            intents.push(UiIntent::BrushPoint { sheet_id: grid_id, coord });
        }
    }
}

fn format_split_selector_label(id: &SheetId, title: &str, disambig: &BTreeMap<SheetId, crate::workspace_nav::SheetDisambiguation>) -> String {
    match disambig.get(id) {
        Some(info) if info.has_duplicate_title => match info.subtitle.as_deref() {
            Some(sub) => format!("{title} \u{2014} {sub}"),
            None => title.to_owned(),
        },
        _ => title.to_owned(),
    }
}

fn collect_all_sheet_ids(
    doc: &ProjectDocument,
    disambig: &BTreeMap<SheetId, crate::workspace_nav::SheetDisambiguation>,
) -> Vec<(SheetId, String, &'static str)> {
    let mut out = Vec::with_capacity(doc.total_sheet_count());
    for s in &doc.data_sheets {
        out.push((s.id.clone(), format_split_selector_label(&s.id, &s.title, disambig), "Data"));
    }
    for s in &doc.info_sheets {
        out.push((s.id.clone(), format_split_selector_label(&s.id, &s.title, disambig), "Info"));
    }
    for s in &doc.result_sheets {
        out.push((s.id.clone(), format_split_selector_label(&s.id, s.title(), disambig), "Result"));
    }
    for s in &doc.graph_sheets {
        out.push((s.id.clone(), format_split_selector_label(&s.id, &s.title, disambig), "Graph"));
    }
    for s in &doc.layout_sheets {
        out.push((s.id.clone(), format_split_selector_label(&s.id, &s.title, disambig), "Layout"));
    }
    out
}
