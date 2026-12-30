//! Graph Inspector `Axes` tab: common axis title, scale, bounds, major tick interval,
//! and frame preset controls, plus collapsible `Advanced` formatting (broken/multi-segment
//! axes, length shares & gaps, minor ticks, Logit/Probit/Reciprocal scales, categorical tick
//! source + guard, additional ticks & thresholds/gridlines, spine width & tick angle).

mod advanced;
mod bounds;
mod link_axes;
mod thresholds;

use curvebook_doc::{AxisSegment, AxisSpec, FramePreset, GraphAxisScale, GraphSheet, TickLabelFormat};
use curvebook_math::SafeClamp;
use egui::{CornerRadius, Id, Key, Stroke, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, widgets};
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{format_localized_draft_f64, tr};

use super::super::helpers::{
    StudioButtonSpec, StudioChipSpec, StudioCtx, StudioSegmentedOption, StudioTextInputSpec, record_studio_error_label, studio_chip,
    studio_dim_label_with_tooltip, studio_disclosure_button_with_tooltip, studio_full_button, studio_segmented_patch_row, studio_sized_button,
    studio_subheader_with_tooltip, studio_text_input,
};
use super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::push_axis_update;

use advanced::render_axes_advanced_section;
use bounds::{is_valid_seeded_min_for_scale, render_axes_bounds_controls};

fn sync_axis_drafts_from_spec(app: &UiApp, gs: &GraphSheet, target: u8, seg_idx: usize, axis: &AxisSpec, state: &mut TrailingStudioEguiState) {
    let seg = axis.segments.get(seg_idx);
    let gi = &mut state.graph_inspector;
    let context_changed = gi
        .axes_synced_key
        .as_ref()
        .is_none_or(|(sid, ax, sg, _, sep)| sid != &gs.id || *ax != target || *sg != seg_idx || *sep != app.locale_preset.decimal_separator);
    gi.axes_synced_key = Some((gs.id.clone(), target, seg_idx, app.mutation_seq(), app.locale_preset.decimal_separator));
    gi.axis_title_draft = axis.title.clone();
    gi.axis_min_draft = seg.and_then(|s| s.min).map(|v| format_localized_draft_f64(v, &app.locale_preset)).unwrap_or_default();
    gi.axis_max_draft = seg.and_then(|s| s.max).map(|v| format_localized_draft_f64(v, &app.locale_preset)).unwrap_or_default();
    gi.axis_bounds_error = None;
    gi.axis_major_interval_draft =
        seg.and_then(|s| s.major_tick_interval).map(|v| format_localized_draft_f64(v, &app.locale_preset)).unwrap_or_default();
    gi.axis_major_interval_error = None;
    gi.axis_minor_ticks_draft = seg.map_or(0, |s| {
        if s.scale == GraphAxisScale::Log10 && s.minor_ticks_per_interval == 0 && s.auto_log_minor_ticks { 8 } else { s.minor_ticks_per_interval }
    });
    gi.axis_minor_ticks_text = gi.axis_minor_ticks_draft.to_string();
    gi.axis_minor_ticks_opened_text = gi.axis_minor_ticks_text.clone();
    gi.axis_minor_ticks_edited = false;
    gi.axis_minor_ticks_error = None;
    let share = seg.map_or(1.0, |s| if s.length_share.is_finite() && s.length_share > 0.0 { s.length_share } else { 1.0 });
    gi.axis_length_share_draft = format_localized_draft_f64(share, &app.locale_preset);
    gi.axis_length_share_error = None;
    if context_changed {
        gi.add_tick_value_draft.clear();
        gi.add_tick_end_value_draft.clear();
        gi.add_tick_label_draft.clear();
        gi.add_tick_error = None;
        gi.clear_categorical_guard();
    }
}

/// Same-frame accumulator for whole-struct `graph.setAxes` edits so a later focus-loss commit
/// (e.g. a stepping or text-editing spinner) composes onto sibling edits emitted earlier in the
/// same frame instead of overwriting them from stale `raw_target_axis`.
pub(super) struct AxisEditBatch {
    pub(super) axis: AxisSpec,
    pub(super) dirty: bool,
    pub(super) y2_disabled: bool,
}

impl AxisEditBatch {
    fn new(axis: AxisSpec) -> Self {
        Self { axis, dirty: false, y2_disabled: false }
    }

    pub(super) fn stage(&mut self, next: AxisSpec) {
        self.axis = next;
        self.dirty = true;
    }

    pub(super) fn update(&mut self, mutate: impl FnOnce(&mut AxisSpec)) {
        let mut next = self.axis.clone();
        mutate(&mut next);
        self.stage(next);
    }

    pub(super) fn update_validated(&mut self, mutate: impl FnOnce(&mut AxisSpec)) {
        let mut next = self.axis.clone();
        mutate(&mut next);
        if next.validate().is_ok() {
            self.stage(next);
        }
    }

    pub(super) fn update_segment(&mut self, seg_idx: usize, mutate: impl FnOnce(&mut AxisSegment)) {
        self.update(|axis| {
            if let Some(seg) = axis.segments.get_mut(seg_idx) {
                mutate(seg);
            }
        });
    }
}

pub(super) fn apply_scale_with_guard(
    gs_id: &curvebook_doc::SheetId,
    target: u8,
    seg_idx: usize,
    axis_batch: &mut AxisEditBatch,
    scale: GraphAxisScale,
    state: &mut TrailingStudioEguiState,
) {
    let is_categorical = matches!(axis_batch.axis.tick_format, TickLabelFormat::Categorical(_));
    if is_categorical {
        state.graph_inspector.guard_pending_axis = Some(target);
        state.graph_inspector.guard_pending_scale = Some(scale);
        state.graph_inspector.guard_pending_tick_format = Some(TickLabelFormat::Decimal);
        state.graph_inspector.guard_confirmed = false;
        return;
    }
    if let Some(prev_seg) = axis_batch.axis.segments.get(seg_idx) {
        match prev_seg.scale {
            GraphAxisScale::Symlog10 { linthresh } if !matches!(scale, GraphAxisScale::Symlog10 { .. }) => {
                state.graph_inspector.saved_axis_symlog_linthresh.insert((gs_id.clone(), target, seg_idx), linthresh);
            }
            GraphAxisScale::Asinh { scale: prev_s } if !matches!(scale, GraphAxisScale::Asinh { .. }) => {
                state.graph_inspector.saved_axis_asinh_scale.insert((gs_id.clone(), target, seg_idx), prev_s);
            }
            _ => {}
        }
    }
    let mut collapsed_to_zero = false;
    axis_batch.update_validated(|next_axis| {
        if let Some(seg) = next_axis.segments.get_mut(seg_idx) {
            seg.scale = scale;
            if seg.min.is_some_and(|v| !is_valid_seeded_min_for_scale(v, scale)) {
                seg.min = None;
            }
            if seg.max.is_some_and(|v| !is_valid_seeded_min_for_scale(v, scale)) {
                seg.max = None;
            }
        }
        let is_log = matches!(scale, GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln);
        if seg_idx == 1 && !is_log && next_axis.segments.first().is_some_and(|s| s.zero_dose_anchor) {
            if next_axis.segments.len() == 2 {
                if let Some(mut main_seg) = next_axis.segments.pop() {
                    main_seg.length_share = 1.0;
                    main_seg.zero_dose_anchor = false;
                    next_axis.segments = vec![main_seg];
                    collapsed_to_zero = true;
                }
            } else if let Some(anchor) = next_axis.segments.first_mut() {
                anchor.zero_dose_anchor = false;
            }
        }
    });
    if collapsed_to_zero {
        state.graph_inspector.axes_selected_segment = 0;
    }
}

/// Selected axis target bundle shared by controls in the Axes tab.
#[derive(Clone, Copy)]
pub(super) struct AxisTarget<'a> {
    pub(super) gs: &'a GraphSheet,
    pub(super) target: u8,
    pub(super) seg_idx: usize,
}

pub(super) fn render_axes_tab(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;

    studio_subheader_with_tooltip(ui, tokens, tr(locale, "inspector.axes.heading"), tr(locale, "tooltip.studio.axes.heading"));
    if gs.spec.kind == curvebook_doc::GraphKind::PartsOfWhole {
        ui.add_space(gap);
        widgets::dim_name(ui, tr(locale, "inspector.axes.parts_of_whole_note"));
        return;
    }
    let mut pending_target_switch: Option<u8> = None;
    let target_opts = [
        StudioSegmentedOption::new("inspector.graph.axes.target.X", "X", 0u8),
        StudioSegmentedOption::new("inspector.graph.axes.target.Y", "Y", 1u8),
        StudioSegmentedOption::new("inspector.graph.axes.target.Y2", "Y2", 2u8),
    ];
    studio_segmented_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &target_opts,
        Some(state.graph_axis_target),
        (Some(tr(locale, "studio.tip.axis_target")), None),
        ctx_in.enabled,
        |next_t| pending_target_switch = Some(next_t),
    );

    let target = state.graph_axis_target;
    if target == 2 && gs.spec.y2_axis.is_none() {
        ui.add_space(gap);
        widgets::dim_name(ui, tr(locale, "inspector.axes.y2_disabled_note"));
        ui.add_space(gap);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.graph.axes.enable_y2",
                tr(locale, "axes.enable_y2"),
                tr(locale, "studio.tip.axis_enable_y2"),
                ctx_in.enabled,
            )
            .with_primary(true)
            .with_command_id(Some("graph.setAxes")),
        ) {
            intents.push_engine(
                "graph.setAxes",
                json!({
                    "sheet_id": gs.id.as_str(),
                    "y2_axis": AxisSpec::linear("Right Y"),
                    "frame_preset": FramePreset::DualYSecondaryRight,
                }),
            );
        }
        if let Some(next_t) = pending_target_switch {
            state.graph_axis_target = next_t;
            state.graph_inspector.axes_selected_segment = 0;
            state.graph_inspector.clear_categorical_guard();
        }
        return;
    }

    let default_y2 = AxisSpec::linear("Right Y");
    let raw_target_axis: &AxisSpec = match target {
        0 => &gs.spec.x_axis,
        2 => gs.spec.y2_axis.as_ref().unwrap_or(&default_y2),
        _ => &gs.spec.y_axis,
    };
    let mut axis_batch = AxisEditBatch::new(state.overlay_axis(&gs.id, target, raw_target_axis));
    let seg_count = axis_batch.axis.segments.len().max(1);
    let seg_idx = state.graph_inspector.axes_selected_segment.min(seg_count - 1);
    state.graph_inspector.axes_selected_segment = seg_idx;

    let title_id = Id::unique(("inspector_axis_title", gs.id.as_str(), target));
    let min_id = Id::unique(("inspector_axis_min", gs.id.as_str(), target, seg_idx));
    let max_id = Id::unique(("inspector_axis_max", gs.id.as_str(), target, seg_idx));
    let major_id = Id::unique(("inspector_axis_major", gs.id.as_str(), target, seg_idx));
    let share_id = Id::unique(("inspector_axis_share", gs.id.as_str(), target, seg_idx));
    let minor_id = Id::unique(("inspector_axis_minor", gs.id.as_str(), target, seg_idx));
    let any_axis_input_focused = ui.ctx().memory(|m| {
        m.has_focus(title_id) || m.has_focus(min_id) || m.has_focus(max_id) || m.has_focus(major_id) || m.has_focus(share_id) || m.has_focus(minor_id)
    });

    let desired_sync_key = (gs.id.clone(), target, seg_idx, app.mutation_seq(), app.locale_preset.decimal_separator);
    let key_changed = state.graph_inspector.axes_synced_key.as_ref() != Some(&desired_sync_key);
    let sheet_or_axis_or_seg_changed =
        state.graph_inspector.axes_synced_key.as_ref().is_none_or(|(sid, ax, sg, _, _)| sid != &gs.id || *ax != target || *sg != seg_idx);
    if sheet_or_axis_or_seg_changed {
        state.graph_inspector.clear_categorical_guard();
    }
    if sheet_or_axis_or_seg_changed || (key_changed && !any_axis_input_focused) {
        sync_axis_drafts_from_spec(app, gs, target, seg_idx, &axis_batch.axis, state);
    }

    let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));

    // 1. Axis Title (common)
    ui.add_space(gap);
    let axis_title_lbl = tr(locale, "axes.title_label").trim_end_matches([':', '：', ' ']);
    widgets::dim_name(ui, axis_title_lbl);
    let title_w = ui.available_width().max(80.0);
    let title_resp = studio_text_input(
        ui,
        tokens,
        meta,
        &mut state.graph_inspector.axis_title_draft,
        &StudioTextInputSpec {
            id: title_id,
            widget_id: "inspector.graph.axes.title",
            label: axis_title_lbl,
            hint: tr(locale, "inspector.axes.title_hint"),
            width: title_w,
            enabled: ctx_in.enabled,
        },
        None,
    );
    if ctx_in.enabled
        && (title_resp.lost_focus() || (enter_pressed && title_resp.has_focus()))
        && state.graph_inspector.axis_title_draft != axis_batch.axis.title
    {
        let next_title = state.graph_inspector.axis_title_draft.clone();
        axis_batch.update(|next_axis| next_axis.title = next_title);
    }

    // Inline Categorical Guard banner when triggered
    if state.graph_inspector.guard_pending_axis == Some(target) {
        ui.add_space(gap);
        render_categorical_guard_banner(ui, seg_idx, &mut axis_batch, state, ctx_in, meta);
    }

    // 2. Common Scale Transform (`Linear`, `Log10`, `Log2`, `Ln`)
    let cur_seg_is_zero_anchor = axis_batch.axis.segments.get(seg_idx).is_some_and(|s| s.zero_dose_anchor);
    let cur_scale = axis_batch.axis.segments.get(seg_idx).map_or(GraphAxisScale::Linear, |s| s.scale);
    ui.add_space(gap);
    studio_dim_label_with_tooltip(ui, tokens, tr(locale, "axes.scale.heading"), tr(locale, "tooltip.studio.axes.scale"));
    let common_scales = [
        StudioSegmentedOption::new("inspector.graph.scale.Linear", tr(locale, "inspector.axes.scale.linear"), GraphAxisScale::Linear),
        StudioSegmentedOption::new("inspector.graph.scale.Log10", "Log10", GraphAxisScale::Log10),
        StudioSegmentedOption::new("inspector.graph.scale.Log2", "Log2", GraphAxisScale::Log2),
        StudioSegmentedOption::new("inspector.graph.scale.Ln", "Ln", GraphAxisScale::Ln),
    ];
    let anchor_disabled_reason = (ctx_in.enabled && cur_seg_is_zero_anchor).then_some(tr(locale, "studio.disabled.zero_dose_anchor_auto"));
    studio_segmented_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &common_scales,
        Some(cur_scale),
        (Some(tr(locale, "studio.tip.axis_scale")), anchor_disabled_reason),
        ctx_in.enabled && !cur_seg_is_zero_anchor,
        |chosen_scale| apply_scale_with_guard(&gs.id, target, seg_idx, &mut axis_batch, chosen_scale, state),
    );

    // 3. Bounds / Range (`Min`, `Max`, `Auto`)
    let seg = axis_batch.axis.segments.get(seg_idx).cloned().unwrap_or_default();
    let auto_lbl = tr(locale, "axes.auto");
    let axis_target = AxisTarget { gs, target, seg_idx };
    render_axes_bounds_controls(ui, app, axis_target, &seg, (min_id, max_id), &mut axis_batch, (state, ctx_in, meta));

    // 4. Major Tick Interval
    ui.add_space(gap);
    studio_dim_label_with_tooltip(ui, tokens, tr(locale, "inspector.axes.major_tick_interval"), tr(locale, "tooltip.studio.axes.major_interval"));
    let major_w = ui.available_width().clamp_or_lo(72.0, 120.0);
    let major_resp = studio_text_input(
        ui,
        tokens,
        meta,
        &mut state.graph_inspector.axis_major_interval_draft,
        &StudioTextInputSpec {
            id: major_id,
            widget_id: "inspector.graph.axes.major_tick_interval",
            label: tr(locale, "inspector.axes.major_tick_interval"),
            hint: auto_lbl,
            width: major_w,
            enabled: ctx_in.enabled,
        },
        None,
    );
    let major_changed = major_resp.changed();
    let major_commit = major_resp.lost_focus() || (enter_pressed && major_resp.has_focus());
    if major_changed || major_commit {
        let trimmed = state.graph_inspector.axis_major_interval_draft.trim();
        if trimmed.is_empty() {
            state.graph_inspector.axis_major_interval_error = None;
            if major_commit && seg.major_tick_interval.is_some() {
                axis_batch.update_segment(seg_idx, |s| s.major_tick_interval = None);
            }
        } else if let Some(val) = parse_localized_number_input(trimmed, &app.locale_preset).filter(|v| v.is_finite() && *v > 0.0) {
            state.graph_inspector.axis_major_interval_error = None;
            if major_commit && seg.major_tick_interval != Some(val) {
                axis_batch.update_segment(seg_idx, |s| s.major_tick_interval = Some(val));
            }
        } else {
            state.graph_inspector.axis_major_interval_error = Some(format!("Invalid major tick interval `{trimmed}` (must be > 0)"));
        }
    }
    if let Some(err) = state.graph_inspector.axis_major_interval_error.clone() {
        record_studio_error_label(ui, tokens, meta, "inspector.graph.axes.ticks_error", &err);
    }

    // 5. Frame Preset (common) — balanced 3+2 bordered button rows so every option has button chrome and nothing dangles alone.
    ui.add_space(gap);
    studio_dim_label_with_tooltip(ui, tokens, tr(locale, "axes.frame.heading"), tr(locale, "tooltip.studio.axes.frame"));
    let frame_rows: [&[(FramePreset, &str, &str)]; 2] = [
        &[
            (FramePreset::OpenL, "inspector.graph.frame.OpenL", tr(locale, "inspector.axes.frame.open_l")),
            (FramePreset::OffsetRangeTufte, "inspector.graph.frame.OffsetRangeTufte", tr(locale, "inspector.axes.frame.tufte")),
            (FramePreset::PlainBoxed, "inspector.graph.frame.PlainBoxed", tr(locale, "inspector.axes.frame.boxed")),
        ],
        &[
            (FramePreset::DualYSecondaryRight, "inspector.graph.frame.DualYSecondaryRight", tr(locale, "inspector.axes.frame.dual_y")),
            (FramePreset::OriginCrossing, "inspector.graph.frame.OriginCrossing", tr(locale, "inspector.axes.frame.origin")),
        ],
    ];
    let frame_tip = tr(locale, "studio.tip.axis_frame_spine");
    let mut picked_frame: Option<FramePreset> = None;
    let avail_frame_w = ui.available_width().max(120.0);
    for (row_idx, row_items) in frame_rows.iter().enumerate() {
        if row_idx > 0 {
            ui.add_space(gap);
        }
        let n = row_items.len() as f32;
        let cell_w = ((avail_frame_w - gap * (n - 1.0)) / n).max(48.0);
        ui.horizontal(|row| {
            row.spacing_mut().item_spacing.x = gap;
            for &(fp, wid, lbl) in *row_items {
                if studio_sized_button(
                    row,
                    tokens,
                    meta,
                    cell_w,
                    &StudioButtonSpec::new(wid, lbl, frame_tip, ctx_in.enabled)
                        .with_selected(gs.spec.frame_preset == fp)
                        .with_pick_one(true)
                        .with_command_id(Some("graph.setAxes")),
                ) {
                    picked_frame = Some(fp);
                }
            }
        });
    }
    if let Some(fp) = picked_frame {
        if fp == FramePreset::DualYSecondaryRight && gs.spec.y2_axis.is_none() {
            intents.push_engine(
                "graph.setAxes",
                json!({
                    "sheet_id": gs.id.as_str(),
                    "frame_preset": fp,
                    "y2_axis": default_y2,
                }),
            );
        } else if gs.spec.frame_preset == FramePreset::DualYSecondaryRight
            && fp != FramePreset::DualYSecondaryRight
            && gs.spec.y2_axis.as_ref() == Some(&default_y2)
            && !gs.spec.series.iter().any(|series| series.bind_to_right_y2)
            && (target != 2 || axis_batch.axis == default_y2)
        {
            intents.push_engine(
                "graph.setAxes",
                json!({
                    "sheet_id": gs.id.as_str(),
                    "frame_preset": fp,
                    "y2_axis": serde_json::Value::Null,
                }),
            );
            if state.graph_axis_target == 2 {
                pending_target_switch = Some(1);
            }
        } else {
            intents.push_engine("graph.setAxes", json!({ "sheet_id": gs.id.as_str(), "frame_preset": fp }));
        }
    }

    // 6. Collapsible Advanced Section
    ui.add_space(tokens.metrics.space_lg);
    if studio_disclosure_button_with_tooltip(
        ui,
        tokens,
        meta,
        ("inspector.graph.axes.advanced_toggle", tr(locale, "inspector.advanced"), Some(tr(locale, "tooltip.studio.axes.advanced"))),
        state.graph_inspector.axes_advanced_open,
        ctx_in.enabled,
    ) {
        state.graph_inspector.axes_advanced_open = !state.graph_inspector.axes_advanced_open;
    }

    let mut pending_seg_switch: Option<usize> = None;
    if state.graph_inspector.axes_advanced_open {
        ui.add_space(gap);
        render_axes_advanced_section(
            ui,
            &mut crate::egui_shell::ShellRenderCtx::new(app, ctx_in.tokens, meta, intents, crate::inspect::ZLayer::Workspace),
            axis_target,
            raw_target_axis,
            &mut axis_batch,
            (share_id, minor_id, enter_pressed),
            (state, ctx_in, &mut pending_seg_switch),
        );
    }

    if axis_batch.dirty && !axis_batch.y2_disabled {
        let propagate = match target {
            0 => app.document().axis_link_group_for_graph(&gs.id, curvebook_doc::AxisSlot::X).is_some_and(|g| g.members.len() >= 2),
            1 => app.document().axis_link_group_for_graph(&gs.id, curvebook_doc::AxisSlot::Y).is_some_and(|g| g.members.len() >= 2),
            _ => false,
        };
        if propagate {
            let axis_key = if target == 0 { "x_axis" } else { "y_axis" };
            intents.push_engine(
                "graph.setAxes",
                json!({
                    "sheet_id": gs.id.as_str(),
                    axis_key: &axis_batch.axis,
                    "propagate_to_link_group": true,
                }),
            );
        } else {
            push_axis_update(gs, target, &axis_batch.axis, intents);
        }
    }

    if let Some(next_seg) = pending_seg_switch {
        state.graph_inspector.axes_selected_segment = next_seg.min(axis_batch.axis.segments.len().saturating_sub(1));
        state.graph_inspector.axes_synced_key = None;
    }
    if let Some(next_t) = pending_target_switch {
        state.graph_axis_target = next_t;
        state.graph_inspector.axes_selected_segment = 0;
        state.graph_inspector.axes_synced_key = None;
        state.graph_inspector.clear_categorical_guard();
    }
}

fn render_categorical_guard_banner(
    ui: &mut egui::Ui,
    seg_idx: usize,
    axis_batch: &mut AxisEditBatch,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    egui::Frame::NONE
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.warning))
        .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
        .inner_margin(egui::Margin::same(tokens.metrics.space_md as i8))
        .show(ui, |ui| {
            record_studio_error_label(ui, tokens, meta, "inspector.graph.axes.guard.warning", tr(locale, "axes.guard.warning"));
            if FormCtx::workspace(ui, tokens, meta).workspace_checkbox_row(
                "inspector.graph.axes.guard.confirm_checkbox",
                tr(locale, "axes.guard.confirm_chk"),
                state.graph_inspector.guard_confirmed,
                ctx_in.enabled,
            ) {
                state.graph_inspector.guard_confirmed = !state.graph_inspector.guard_confirmed;
            }
            ui.add_space(gap);
            ui.horizontal_wrapped(|row| {
                row.spacing_mut().item_spacing = Vec2::splat(gap);
                let can_confirm = ctx_in.enabled && state.graph_inspector.guard_confirmed;
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec::new(
                        "inspector.graph.axes.guard.confirm_btn",
                        tr(locale, "axes.guard.confirm_btn"),
                        tr(locale, "studio.tip.axis_cat_to_num_confirm"),
                        168.0,
                        can_confirm,
                    )
                    .with_selected(can_confirm)
                    .with_command_id(Some("graph.setAxes"))
                    .with_disabled_reason((!can_confirm).then_some(tr(locale, "studio.disabled.check_confirm_first"))),
                ) {
                    let mut next_axis = axis_batch.axis.clone();
                    next_axis.tick_format = state.graph_inspector.guard_pending_tick_format.unwrap_or(TickLabelFormat::Decimal);
                    if let Some(sc) = state.graph_inspector.guard_pending_scale
                        && let Some(seg) = next_axis.segments.get_mut(seg_idx)
                    {
                        seg.scale = sc;
                        if seg.min.is_some_and(|v| !is_valid_seeded_min_for_scale(v, sc)) {
                            seg.min = None;
                        }
                        if seg.max.is_some_and(|v| !is_valid_seeded_min_for_scale(v, sc)) {
                            seg.max = None;
                        }
                    }
                    if next_axis.validate().is_ok() {
                        axis_batch.stage(next_axis);
                    }
                    state.graph_inspector.clear_categorical_guard();
                }
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec::new(
                        "inspector.graph.axes.guard.cancel_btn",
                        tr(locale, "axes.guard.cancel_btn"),
                        tr(locale, "studio.tip.axis_keep_cat"),
                        136.0,
                        ctx_in.enabled,
                    ),
                ) {
                    state.graph_inspector.clear_categorical_guard();
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{AxisSpec, GraphSheet, SheetId};

    #[test]
    fn sync_axis_drafts_tracks_decimal_separator_and_clears_transient_tick_and_guard_state() {
        let mut app = UiApp::new();
        app.locale_preset = crate::i18n::LocalePreset::for_locale("de");
        let mut axis = AxisSpec::linear("Y");
        axis.segments[0].min = Some(0.5);
        axis.segments[0].max = Some(2.75);
        let ds = curvebook_doc::DataSheet::new(
            "data-1",
            "D",
            curvebook_doc::TableArchetype::Column(
                curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap(),
            ),
        )
        .unwrap();
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::try_new("graph-1").unwrap(), &ds).unwrap();
        gs.spec.y_axis = axis.clone();

        let mut state = TrailingStudioEguiState::default();
        state.graph_inspector.add_tick_value_draft = String::from("1.5");
        state.graph_inspector.add_tick_end_value_draft = String::from("2.0");
        state.graph_inspector.add_tick_label_draft = String::from("T");
        state.graph_inspector.add_tick_error = Some(String::from("bad tick"));
        state.graph_inspector.guard_pending_axis = Some(1);
        state.graph_inspector.guard_pending_scale = Some(GraphAxisScale::Log10);
        state.graph_inspector.guard_pending_tick_format = Some(TickLabelFormat::Decimal);
        state.graph_inspector.guard_confirmed = true;

        sync_axis_drafts_from_spec(&app, &gs, 1, 0, &axis, &mut state);

        assert_eq!(state.graph_inspector.axes_synced_key, Some((gs.id.clone(), 1, 0, app.mutation_seq(), ',')));
        assert_eq!(state.graph_inspector.axis_min_draft, "0,5");
        assert_eq!(state.graph_inspector.axis_max_draft, "2,75");
        assert!(state.graph_inspector.add_tick_value_draft.is_empty());
        assert!(state.graph_inspector.add_tick_end_value_draft.is_empty());
        assert!(state.graph_inspector.add_tick_label_draft.is_empty());
        assert!(state.graph_inspector.add_tick_error.is_none());
        assert!(state.graph_inspector.guard_pending_axis.is_none());
        assert!(state.graph_inspector.guard_pending_scale.is_none());
        assert!(state.graph_inspector.guard_pending_tick_format.is_none());
        assert!(!state.graph_inspector.guard_confirmed);
    }
}
