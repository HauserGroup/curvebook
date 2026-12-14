//! Graph Inspector `Axes` tab: common axis title, scale, bounds, major tick interval,
//! and frame preset controls, plus collapsible `Advanced` formatting (broken/multi-segment
//! axes, length shares & gaps, minor ticks, Logit/Probit/Reciprocal scales, categorical tick
//! source + guard, additional ticks & thresholds/gridlines, spine width & tick angle).

use curvebook_doc::{
    AdditionalTick, AxisSegment, AxisSpec, AxisThreshold, BreakOrnament, CategoricalTickSource, CellValue, FramePreset, GraphAxisScale, GraphSheet,
    LogitDomain, ProjectDocument, TableArchetype, TickDirection, TickLabelFormat,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};
use egui::{CornerRadius, Id, Key, Stroke, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, widgets};
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{LocalePreset, format_localized_draft_f64, tr};

use super::super::helpers::{
    StudioButtonSpec, StudioChipSpec, StudioDropdownOption, StudioMenuPatchSpec, StudioRangeFieldSpec, StudioRangePairSpec, StudioSegmentedOption,
    StudioSpinnerKind, StudioSpinnerRowSpec, StudioSwitchPatchSpec, StudioTextInputSpec, record_studio_error_label, studio_axis_spinner_row,
    studio_chip, studio_disclosure_button, studio_full_button, studio_menu_patch_row, studio_range_pair_inputs, studio_segmented_patch_row,
    studio_sized_button, studio_switch_patch_row, studio_text_input,
};
use super::super::{PendingStudioEditOp, TrailingStudioContext, TrailingStudioEguiState};
use super::{GraphInspectorPopup, push_axis_update};

fn parse_optional_bound(raw: &str, label: &str, preset: &LocalePreset) -> Result<Option<f64>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    parse_localized_number_input(trimmed, preset).filter(|v| v.is_finite()).map(Some).ok_or_else(|| format!("Invalid {label} `{trimmed}`"))
}

fn validate_segment_bounds(seg: &AxisSegment, min: Option<f64>, max: Option<f64>) -> Result<(), String> {
    if min.is_some_and(|v| !v.is_finite()) || max.is_some_and(|v| !v.is_finite()) {
        return Err(String::from("Axis bounds must be finite numbers"));
    }
    if let (Some(lo), Some(hi)) = (min, max)
        && lo >= hi
    {
        return Err(format!("Axis minimum ({lo}) must be strictly less than maximum ({hi})"));
    }
    let mut trial = seg.clone();
    trial.min = min;
    trial.max = max;
    let trial_axis = AxisSpec { segments: vec![trial], ..AxisSpec::linear("") };
    trial_axis.validate().map_err(|e| e.to_string())
}

fn seeded_next_segment_min(prev: &AxisSegment) -> Option<f64> {
    let hi = prev.max.filter(|&hi| hi.is_finite() && prev.min.is_none_or(|lo| lo < hi))?;
    let cand = match prev.scale {
        GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln => hi * 2.0,
        GraphAxisScale::Logit(LogitDomain::Proportion) => (hi + 1.0) * 0.5,
        GraphAxisScale::Logit(LogitDomain::Percent) | GraphAxisScale::Probit => (hi + 100.0) * 0.5,
        GraphAxisScale::Linear | GraphAxisScale::Reciprocal => hi + prev.min.map_or(1.0, |lo| (hi - lo).abs().max(1.0) * 0.25),
    };
    (cand > hi && is_valid_seeded_min_for_scale(cand, prev.scale)).then_some(cand)
}

fn is_valid_seeded_min_for_scale(val: f64, scale: GraphAxisScale) -> bool {
    if !val.is_finite() {
        return false;
    }
    match scale {
        GraphAxisScale::Linear => true,
        GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln => val > 0.0,
        GraphAxisScale::Reciprocal => val != 0.0,
        GraphAxisScale::Logit(LogitDomain::Percent) | GraphAxisScale::Probit => val > 0.0 && val < 100.0,
        GraphAxisScale::Logit(LogitDomain::Proportion) => val > 0.0 && val < 1.0,
    }
}

fn default_manual_bounds_for_scale(scale: GraphAxisScale) -> (f64, f64) {
    match scale {
        GraphAxisScale::Linear => (0.0, 10.0),
        GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln => (1.0, 100.0),
        GraphAxisScale::Reciprocal => (1.0, 10.0),
        GraphAxisScale::Logit(LogitDomain::Percent) | GraphAxisScale::Probit => (1.0, 99.0),
        GraphAxisScale::Logit(LogitDomain::Proportion) => (0.01, 0.99),
    }
}

fn scan_cell_rows(rows: &[Vec<curvebook_doc::Cell>], scale: GraphAxisScale, lo: &mut f64, hi: &mut f64) {
    for row in rows {
        for cell in row {
            if !cell.excluded
                && let CellValue::Number(v) = cell.value
                && is_valid_seeded_min_for_scale(v, scale)
            {
                *lo = lo.min(v);
                *hi = hi.max(v);
            }
        }
    }
}

fn scan_datasets_for_axis(
    datasets: &[curvebook_doc::DataSetColumn],
    gs: &GraphSheet,
    want_y2: bool,
    scale: GraphAxisScale,
    lo: &mut f64,
    hi: &mut f64,
) {
    for series in &gs.spec.series {
        if series.bind_to_right_y2 == want_y2
            && let Some(col) = datasets.get(series.data_set_index)
        {
            scan_cell_rows(&col.cells, scale, lo, hi);
        }
    }
}

fn compute_auto_axis_bounds(doc: &ProjectDocument, gs: &GraphSheet, target: u8, seg: &AxisSegment) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let ds_opt = doc
        .data_sheet(&gs.spec.primary_source_sheet_id)
        .or_else(|| doc.result_sheet(&gs.spec.primary_source_sheet_id).and_then(|r| r.analyzable_data.as_ref()));

    if let Some(ds) = ds_opt {
        let want_y2 = target == 2;
        match &ds.archetype {
            TableArchetype::Xy(xy) if target == 0 => scan_cell_rows(&xy.x_cells, seg.scale, &mut lo, &mut hi),
            TableArchetype::Xy(xy) => scan_datasets_for_axis(&xy.data_sets, gs, want_y2, seg.scale, &mut lo, &mut hi),
            TableArchetype::Column(col_tbl) if target == 0 && !col_tbl.data_sets.is_empty() => {
                lo = 0.0;
                hi = col_tbl.data_sets.len() as f64;
            }
            TableArchetype::Column(col_tbl) => scan_datasets_for_axis(&col_tbl.data_sets, gs, want_y2, seg.scale, &mut lo, &mut hi),
            TableArchetype::Grouped(grp) if target == 0 => {
                lo = 0.0;
                hi = grp.row_titles.len().max(1) as f64;
            }
            TableArchetype::Grouped(grp) => scan_datasets_for_axis(&grp.data_sets, gs, want_y2, seg.scale, &mut lo, &mut hi),
            TableArchetype::MultipleVariables(mv) => {
                if let Some(enc) = &gs.spec.multivariate
                    && let Some(var) = mv.variables.get(if target == 0 { enc.x_column } else { enc.y_column })
                {
                    for cell in &var.cells {
                        if !cell.excluded
                            && let CellValue::Number(v) = cell.value
                            && is_valid_seeded_min_for_scale(v, seg.scale)
                        {
                            lo = lo.min(v);
                            hi = hi.max(v);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if lo.is_finite() && hi.is_finite() {
        let candidate = if lo < hi {
            (lo, hi)
        } else {
            match seg.scale {
                GraphAxisScale::Linear => (lo - 1.0, hi + 1.0),
                GraphAxisScale::Reciprocal if lo < 0.0 => ((lo * 2.0).min(lo - 1.0), (hi * 0.5).min(-1e-6)),
                GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln | GraphAxisScale::Reciprocal => {
                    ((lo * 0.5).max(1e-6), (hi * 2.0).max(lo + 1.0))
                }
                GraphAxisScale::Logit(LogitDomain::Percent) | GraphAxisScale::Probit => ((lo * 0.5).max(0.1), (hi + (100.0 - hi) * 0.5).min(99.9)),
                GraphAxisScale::Logit(LogitDomain::Proportion) => ((lo * 0.5).max(0.001), (hi + (1.0 - hi) * 0.5).min(0.999)),
            }
        };
        if validate_segment_bounds(seg, Some(candidate.0), Some(candidate.1)).is_ok() {
            return candidate;
        }
    }
    default_manual_bounds_for_scale(seg.scale)
}

fn sync_axis_drafts_from_spec(app: &UiApp, gs: &GraphSheet, target: u8, seg_idx: usize, axis: &AxisSpec, state: &mut TrailingStudioEguiState) {
    let seg = axis.segments.get(seg_idx);
    let gi = &mut state.graph_inspector;
    gi.axes_synced_key = Some((gs.id.clone(), target, seg_idx, app.mutation_seq()));
    gi.axis_title_draft = axis.title.clone();
    gi.axis_min_draft = seg.and_then(|s| s.min).map(|v| format_localized_draft_f64(v, &app.locale_preset)).unwrap_or_default();
    gi.axis_max_draft = seg.and_then(|s| s.max).map(|v| format_localized_draft_f64(v, &app.locale_preset)).unwrap_or_default();
    gi.axis_bounds_error = None;
    gi.axis_major_interval_draft =
        seg.and_then(|s| s.major_tick_interval).map(|v| format_localized_draft_f64(v, &app.locale_preset)).unwrap_or_default();
    gi.axis_major_interval_error = None;
    gi.axis_minor_ticks_draft = seg.map_or(0, |s| {
        if s.scale == GraphAxisScale::Log10 && s.minor_ticks_per_interval == 0 && s.auto_log_minor_ticks {
            8
        } else {
            s.minor_ticks_per_interval.min(10)
        }
    });
    gi.axis_minor_ticks_text = gi.axis_minor_ticks_draft.to_string();
    gi.axis_minor_ticks_error = None;
    let share = seg.map_or(1.0, |s| if s.length_share.is_finite() && s.length_share > 0.0 { s.length_share } else { 1.0 });
    gi.axis_length_share_draft = format_localized_draft_f64(share, &app.locale_preset);
    gi.axis_length_share_error = None;
}

/// Same-frame accumulator for whole-struct `graph.setAxes` edits so a later focus-loss commit
/// (e.g. a stepping or text-editing spinner) composes onto sibling edits emitted earlier in the
/// same frame instead of overwriting them from stale `raw_target_axis`.
struct AxisEditBatch {
    axis: AxisSpec,
    dirty: bool,
    y2_disabled: bool,
}

impl AxisEditBatch {
    fn new(axis: AxisSpec) -> Self {
        Self { axis, dirty: false, y2_disabled: false }
    }

    fn stage(&mut self, next: AxisSpec) {
        self.axis = next;
        self.dirty = true;
    }

    fn update(&mut self, mutate: impl FnOnce(&mut AxisSpec)) {
        let mut next = self.axis.clone();
        mutate(&mut next);
        self.stage(next);
    }

    fn update_validated(&mut self, mutate: impl FnOnce(&mut AxisSpec)) {
        let mut next = self.axis.clone();
        mutate(&mut next);
        if next.validate().is_ok() {
            self.stage(next);
        }
    }

    fn update_segment(&mut self, seg_idx: usize, mutate: impl FnOnce(&mut AxisSegment)) {
        self.update(|axis| {
            if let Some(seg) = axis.segments.get_mut(seg_idx) {
                mutate(seg);
            }
        });
    }
}

fn apply_scale_with_guard(target: u8, seg_idx: usize, axis_batch: &mut AxisEditBatch, scale: GraphAxisScale, state: &mut TrailingStudioEguiState) {
    let is_categorical = matches!(axis_batch.axis.tick_format, TickLabelFormat::Categorical(_));
    if is_categorical {
        state.graph_inspector.guard_pending_axis = Some(target);
        state.graph_inspector.guard_pending_scale = Some(scale);
        state.graph_inspector.guard_pending_tick_format = Some(TickLabelFormat::Decimal);
        state.graph_inspector.guard_confirmed = false;
        return;
    }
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
    });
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

    widgets::subheader_name(ui, tr(locale, "inspector.axes.heading"));
    let mut pending_target_switch: Option<u8> = None;
    let target_opts = [
        StudioSegmentedOption::new("inspector.graph.axes.target.X", "X", 0u8),
        StudioSegmentedOption::new("inspector.graph.axes.target.Y", "Y", 1u8),
        StudioSegmentedOption::new("inspector.graph.axes.target.Y2", "Y2", 2u8),
    ];
    studio_segmented_patch_row(
        ui,
        tokens,
        meta,
        &target_opts,
        Some(state.graph_axis_target),
        Some(tr(locale, "studio.tip.axis_target")),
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

    let desired_sync_key = (gs.id.clone(), target, seg_idx, app.mutation_seq());
    let key_changed = state.graph_inspector.axes_synced_key.as_ref() != Some(&desired_sync_key);
    let sheet_or_axis_or_seg_changed =
        state.graph_inspector.axes_synced_key.as_ref().is_none_or(|(sid, ax, sg, _)| sid != &gs.id || *ax != target || *sg != seg_idx);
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
    let cur_scale = axis_batch.axis.segments.get(seg_idx).map_or(GraphAxisScale::Linear, |s| s.scale);
    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "axes.scale.heading"));
    let common_scales = [
        StudioSegmentedOption::new("inspector.graph.scale.Linear", tr(locale, "inspector.axes.scale.linear"), GraphAxisScale::Linear),
        StudioSegmentedOption::new("inspector.graph.scale.Log10", "Log10", GraphAxisScale::Log10),
        StudioSegmentedOption::new("inspector.graph.scale.Log2", "Log2", GraphAxisScale::Log2),
        StudioSegmentedOption::new("inspector.graph.scale.Ln", "Ln", GraphAxisScale::Ln),
    ];
    studio_segmented_patch_row(
        ui,
        tokens,
        meta,
        &common_scales,
        Some(cur_scale),
        Some(tr(locale, "studio.tip.axis_scale")),
        ctx_in.enabled,
        |chosen_scale| apply_scale_with_guard(target, seg_idx, &mut axis_batch, chosen_scale, state),
    );

    // 3. Bounds / Range (`Min`, `Max`, `Auto`)
    let seg = axis_batch.axis.segments.get(seg_idx).cloned().unwrap_or_default();
    let auto_lbl = tr(locale, "axes.auto");
    let axis_target = AxisTarget { gs, target, seg_idx };
    render_axes_bounds_controls(ui, app, axis_target, &seg, (min_id, max_id), &mut axis_batch, (state, ctx_in, meta));

    // 4. Major Tick Interval
    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "inspector.axes.major_tick_interval"));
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
    widgets::dim_name(ui, tr(locale, "axes.frame.heading"));
    let frame_rows: [&[(FramePreset, &str, &str)]; 2] = [
        &[
            (FramePreset::OpenL, "inspector.graph.frame.OpenL", tr(locale, "inspector.axes.frame.open_l")),
            (FramePreset::OffsetRangeTufte, "inspector.graph.frame.OffsetRangeTufte", "Tufte"),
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
    if studio_disclosure_button(
        ui,
        tokens,
        meta,
        "inspector.graph.axes.advanced_toggle",
        tr(locale, "inspector.advanced"),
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
        push_axis_update(gs, target, &axis_batch.axis, intents);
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

/// Selected axis target bundle shared by controls in the Axes tab.
#[derive(Clone, Copy)]
struct AxisTarget<'a> {
    gs: &'a GraphSheet,
    target: u8,
    seg_idx: usize,
}

fn render_axes_bounds_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    axis_target: AxisTarget<'_>,
    seg: &AxisSegment,
    ids: (Id, Id),
    axis_batch: &mut AxisEditBatch,
    ctx: (&mut TrailingStudioEguiState, TrailingStudioContext<'_>, &mut FrameInspectMeta),
) {
    let AxisTarget { gs, target, seg_idx } = axis_target;
    let (min_id, max_id) = ids;
    let (state, ctx_in, meta) = ctx;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let auto_lbl = tr(locale, "axes.auto");
    // #41a: Group Range label + Auto toggle cleanly on a compact row and show explicit Min / Max labels.
    ui.add_space(gap);
    let is_auto = state.graph_inspector.axis_min_draft.trim().is_empty()
        && state.graph_inspector.axis_max_draft.trim().is_empty()
        && seg.min.is_none()
        && seg.max.is_none();
    let mut auto_toggled = false;
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = tokens.metrics.space_sm;
        widgets::dim_name(row, tr(locale, "inspector.axes.range"));
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec::new("inspector.graph.axes.auto", auto_lbl, tr(locale, "studio.tip.axis_auto_range"), 64.0, ctx_in.enabled)
                .with_selected(is_auto)
                .with_border((!is_auto).then_some(tokens.divider))
                .with_command_id(Some("graph.setAxes")),
        ) {
            auto_toggled = true;
        }
    });
    if auto_toggled {
        if is_auto {
            let (lo, hi) = compute_auto_axis_bounds(app.document(), gs, target, seg);
            state.graph_inspector.axis_min_draft = format_localized_draft_f64(lo, &app.locale_preset);
            state.graph_inspector.axis_max_draft = format_localized_draft_f64(hi, &app.locale_preset);
            state.graph_inspector.axis_bounds_error = None;
            axis_batch.update_validated(|next_axis| {
                if let Some(s) = next_axis.segments.get_mut(seg_idx) {
                    s.min = Some(lo);
                    s.max = Some(hi);
                }
            });
        } else {
            state.graph_inspector.axis_min_draft.clear();
            state.graph_inspector.axis_max_draft.clear();
            state.graph_inspector.axis_bounds_error = None;
            axis_batch.update_segment(seg_idx, |s| {
                s.min = None;
                s.max = None;
            });
        }
    }
    ui.add_space(gap);
    studio_range_pair_inputs(
        ui,
        tokens,
        meta,
        &mut state.graph_inspector.axis_min_draft,
        &mut state.graph_inspector.axis_max_draft,
        &mut state.graph_inspector.axis_bounds_error,
        &StudioRangePairSpec {
            min: StudioRangeFieldSpec {
                id: min_id,
                widget_id: "inspector.graph.axes.min",
                label: tr(locale, "axes.min"),
                hint: auto_lbl,
                inline_prefix: Some(tr(locale, "axes.min")),
            },
            max: StudioRangeFieldSpec {
                id: max_id,
                widget_id: "inspector.graph.axes.max",
                label: tr(locale, "axes.max"),
                hint: auto_lbl,
                inline_prefix: Some(tr(locale, "axes.max")),
            },
            width: 58.0,
            enabled: ctx_in.enabled,
            track_events: !auto_toggled,
            error_widget_id: "inspector.graph.axes.bounds_error",
        },
        |min_s, max_s, commit| {
            let lo_opt = parse_optional_bound(min_s, "axis minimum", &app.locale_preset)?;
            let hi_opt = parse_optional_bound(max_s, "axis maximum", &app.locale_preset)?;
            validate_segment_bounds(seg, lo_opt, hi_opt)?;
            if commit && (seg.min != lo_opt || seg.max != hi_opt) {
                let mut next_axis = axis_batch.axis.clone();
                if let Some(s) = next_axis.segments.get_mut(seg_idx) {
                    s.min = lo_opt;
                    s.max = hi_opt;
                }
                if next_axis.validate().is_ok() {
                    axis_batch.stage(next_axis);
                }
            }
            Ok(())
        },
    );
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
    egui::Frame::group(ui.style())
        .fill(tokens.header_bg)
        .stroke(Stroke::new(tokens.metrics.stroke_focus_pt, tokens.accent))
        .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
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

fn render_axes_advanced_section(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    axis_target: AxisTarget<'_>,
    raw_target_axis: &AxisSpec,
    axis_batch: &mut AxisEditBatch,
    ids: (Id, Id, bool),
    ctx: (&mut TrailingStudioEguiState, TrailingStudioContext<'_>, &mut Option<usize>),
) {
    let AxisTarget { gs, target, seg_idx } = axis_target;
    let (share_id, minor_id, enter_pressed) = ids;
    let (state, ctx_in, pending_seg_switch) = ctx;
    let app = rcx.app;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let is_categorical = matches!(axis_batch.axis.tick_format, TickLabelFormat::Categorical(_));
    let cur_scale = axis_batch.axis.segments.get(seg_idx).map_or(GraphAxisScale::Linear, |s| s.scale);

    // Disable Right Y2 when active
    if target == 2 && gs.spec.y2_axis.is_some() {
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.graph.axes.disable_y2",
                tr(locale, "inspector.axes.disable_y2"),
                tr(tokens.locale, "studio.tip.axis_remove_y2"),
                ctx_in.enabled,
            )
            .with_command_id(Some("graph.setAxes")),
        ) {
            axis_batch.y2_disabled = true;
            axis_batch.dirty = false;
            intents.push_engine("graph.setAxes", json!({ "sheet_id": gs.id.as_str(), "y2_axis": Value::Null }));
        }
        ui.add_space(gap);
    }

    // Specialized Scales (`Logit`, `Probit`, `Reciprocal`)
    let logit_prop_lbl = format!("{} (0..1)", tr(locale, "inspector.axes.scale.logit"));
    let spec_scale_tip = tr(tokens.locale, "studio.tip.axis_scale_specialized");
    let cur_spec_lbl = match cur_scale {
        GraphAxisScale::Logit(LogitDomain::Percent) => tr(locale, "inspector.axes.scale.logit"),
        GraphAxisScale::Logit(LogitDomain::Proportion) => logit_prop_lbl.as_str(),
        GraphAxisScale::Probit => tr(locale, "inspector.axes.scale.probit"),
        GraphAxisScale::Reciprocal => tr(locale, "inspector.axes.scale.reciprocal"),
        _ => "—",
    };
    let spec_scale_opts = [
        StudioDropdownOption::new(
            "inspector.graph.scale.Logit",
            tr(locale, "inspector.axes.scale.logit"),
            cur_scale == GraphAxisScale::Logit(LogitDomain::Percent),
            GraphAxisScale::Logit(LogitDomain::Percent),
        ),
        StudioDropdownOption::new(
            "inspector.graph.scale.LogitProportion",
            logit_prop_lbl.as_str(),
            cur_scale == GraphAxisScale::Logit(LogitDomain::Proportion),
            GraphAxisScale::Logit(LogitDomain::Proportion),
        ),
        StudioDropdownOption::new(
            "inspector.graph.scale.Probit",
            tr(locale, "inspector.axes.scale.probit"),
            cur_scale == GraphAxisScale::Probit,
            GraphAxisScale::Probit,
        ),
        StudioDropdownOption::new(
            "inspector.graph.scale.Reciprocal",
            tr(locale, "inspector.axes.scale.reciprocal"),
            cur_scale == GraphAxisScale::Reciprocal,
            GraphAxisScale::Reciprocal,
        ),
    ];
    let mut picked_spec_scale = None;
    studio_menu_patch_row(
        ui,
        tokens,
        meta,
        &mut state.graph_inspector.active_popup,
        &StudioMenuPatchSpec {
            popup_tag: GraphInspectorPopup::SpecializedScale,
            widget_id: "inspector.graph.axes.specialized_scale",
            label: tr(locale, "inspector.axes.specialized_scales"),
            value_text: cur_spec_lbl,
            is_mixed: false,
            tooltip: spec_scale_tip,
            swatch: None,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setAxes"),
            popup_id: Id::unique(("inspector_graph_spec_scale_popup", gs.id.as_str(), target)),
            popup_widget_id: "popup.inspector.graph.axes.specialized_scale",
            popup_title: tr(locale, "inspector.axes.specialized_scales"),
        },
        &spec_scale_opts,
        |sc| picked_spec_scale = Some(sc),
    );
    if let Some(sc) = picked_spec_scale {
        apply_scale_with_guard(target, seg_idx, axis_batch, sc, state);
    }

    // Categorical Tick Source (when categorical)
    if is_categorical {
        ui.add_space(gap);
        let cur_src = match axis_batch.axis.tick_format {
            TickLabelFormat::Categorical(src) => src,
            _ => CategoricalTickSource::RowTitles,
        };
        let cat_tip = tr(tokens.locale, "studio.tip.axis_cat_label_source");
        let cur_src_lbl = match cur_src {
            CategoricalTickSource::RowTitles => tr(locale, "r13.heatmap.row_titles"),
            CategoricalTickSource::ColumnTitles => tr(locale, "r13.heatmap.col_titles"),
            CategoricalTickSource::RowNumbers => tr(locale, "r13.heatmap.row_numbers"),
        };
        let cat_opts = [
            StudioDropdownOption::new(
                "inspector.graph.axes.tick_source.row_titles",
                tr(locale, "r13.heatmap.row_titles"),
                cur_src == CategoricalTickSource::RowTitles,
                CategoricalTickSource::RowTitles,
            ),
            StudioDropdownOption::new(
                "inspector.graph.axes.tick_source.column_titles",
                tr(locale, "r13.heatmap.col_titles"),
                cur_src == CategoricalTickSource::ColumnTitles,
                CategoricalTickSource::ColumnTitles,
            ),
            StudioDropdownOption::new(
                "inspector.graph.axes.tick_source.row_numbers",
                tr(locale, "r13.heatmap.row_numbers"),
                cur_src == CategoricalTickSource::RowNumbers,
                CategoricalTickSource::RowNumbers,
            ),
        ];
        studio_menu_patch_row(
            ui,
            tokens,
            meta,
            &mut state.graph_inspector.active_popup,
            &StudioMenuPatchSpec {
                popup_tag: GraphInspectorPopup::CategoricalTickSource,
                widget_id: "inspector.graph.axes.tick_source",
                label: tr(locale, "axes.categorical.heading"),
                value_text: cur_src_lbl,
                is_mixed: false,
                tooltip: cat_tip,
                swatch: None,
                enabled: ctx_in.enabled,
                command_id: Some("graph.setAxes"),
                popup_id: Id::unique(("inspector_graph_cat_src_popup", gs.id.as_str(), target)),
                popup_widget_id: "popup.inspector.graph.axes.tick_source",
                popup_title: tr(locale, "axes.categorical.heading"),
            },
            &cat_opts,
            |src| {
                let mut next_axis = axis_batch.axis.clone();
                next_axis.tick_format = TickLabelFormat::Categorical(src);
                axis_batch.stage(next_axis);
            },
        );
        ui.add_space(gap);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.graph.axes.switch_to_continuous",
                tr(locale, "axes.categorical.switch_btn"),
                tr(tokens.locale, "studio.tip.axis_cat_to_num_prompt"),
                ctx_in.enabled,
            )
            .with_command_id(Some("graph.setAxes")),
        ) {
            state.graph_inspector.guard_pending_axis = Some(target);
            state.graph_inspector.guard_pending_scale = Some(GraphAxisScale::Linear);
            state.graph_inspector.guard_pending_tick_format = Some(TickLabelFormat::Decimal);
            state.graph_inspector.guard_confirmed = false;
        }
    }

    // Discontinuous / Broken Axis Segments (1..=3)
    ui.add_space(gap);
    widgets::subheader_name(ui, &format!("{} ({})", tr(locale, "inspector.axes.broken_segments"), axis_batch.axis.segments.len()));
    if axis_batch.axis.segments.len() >= 2 {
        let seg_labels: Vec<(String, String)> = (0..axis_batch.axis.segments.len())
            .map(|idx| (format!("inspector.graph.axes.segment.select.{idx}"), format!("{} {}", tr(locale, "inspector.axes.seg_short"), idx + 1)))
            .collect();
        let seg_opts: Vec<StudioSegmentedOption<'_, usize>> =
            seg_labels.iter().enumerate().map(|(idx, (wid, lbl))| StudioSegmentedOption::new(wid, lbl, idx)).collect();
        studio_segmented_patch_row(
            ui,
            tokens,
            meta,
            &seg_opts,
            Some(seg_idx),
            Some(tr(tokens.locale, "studio.tip.axis_segment_select")),
            ctx_in.enabled,
            |chosen| *pending_seg_switch = Some(chosen),
        );
        ui.add_space(gap);
    }

    let can_add = axis_batch.axis.segments.len() < 3;
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.axes.segment.add",
            tr(locale, "axes.add_segment"),
            tr(tokens.locale, "studio.tip.axis_add_segment"),
            ctx_in.enabled && can_add,
        )
        .with_command_id(Some("graph.setAxes"))
        .with_disabled_reason((!can_add).then_some(tr(tokens.locale, "studio.disabled.max_segments"))),
    ) {
        let mut next_axis = axis_batch.axis.clone();
        let next_seg = if let Some(prev) = next_axis.segments.last() {
            AxisSegment { scale: prev.scale, min: seeded_next_segment_min(prev), max: None, ..AxisSegment::default() }
        } else {
            AxisSegment::default()
        };
        next_axis.segments.push(next_seg);
        if next_axis.validate().is_ok() {
            axis_batch.stage(next_axis);
        }
    }
    let can_remove = axis_batch.axis.segments.len() > 1;
    ui.add_space(gap);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.axes.segment.remove",
            tr(locale, "axes.remove_segment"),
            tr(tokens.locale, "studio.tip.axis_remove_segment"),
            ctx_in.enabled && can_remove,
        )
        .with_command_id(Some("graph.setAxes"))
        .with_disabled_reason((!can_remove).then_some(tr(tokens.locale, "studio.disabled.min_one_segment"))),
    ) {
        let mut next_axis = axis_batch.axis.clone();
        next_axis.segments.pop();
        let new_max = next_axis.segments.len().saturating_sub(1);
        if state.graph_inspector.axes_selected_segment > new_max {
            state.graph_inspector.axes_selected_segment = new_max;
        }
        if next_axis.validate().is_ok() {
            axis_batch.stage(next_axis);
        }
    }

    if axis_batch.axis.segments.len() >= 2 {
        // Segment Length Share
        ui.add_space(gap);
        widgets::dim_name(ui, tr(locale, "inspector.axes.segment_length_share"));
        let cur_share = axis_batch.axis.segments.get(seg_idx).map_or(1.0, |s| s.length_share);
        let share_resp = studio_text_input(
            ui,
            tokens,
            meta,
            &mut state.graph_inspector.axis_length_share_draft,
            &StudioTextInputSpec {
                id: share_id,
                widget_id: "inspector.graph.axes.length_share",
                label: tr(locale, "inspector.axes.segment_length_share"),
                hint: "1",
                width: 84.0,
                enabled: ctx_in.enabled,
            },
        );
        let share_changed = share_resp.changed();
        let share_commit = share_resp.lost_focus() || (enter_pressed && share_resp.has_focus());
        if share_changed || share_commit {
            let trimmed = state.graph_inspector.axis_length_share_draft.trim();
            if let Some(val) = parse_localized_number_input(trimmed, &app.locale_preset).filter(|v| v.is_finite() && *v > 0.0) {
                state.graph_inspector.axis_length_share_error = None;
                if share_commit && (cur_share - val).abs() > 1e-12 {
                    let mut next_axis = axis_batch.axis.clone();
                    if let Some(s) = next_axis.segments.get_mut(seg_idx) {
                        s.length_share = val;
                    }
                    axis_batch.stage(next_axis);
                }
            } else {
                state.graph_inspector.axis_length_share_error = Some(format!("Invalid segment length share `{trimmed}` (must be > 0)"));
            }
        }
        if let Some(err) = state.graph_inspector.axis_length_share_error.clone() {
            record_studio_error_label(ui, tokens, meta, "inspector.graph.axes.length_share_error", &err);
        }

        // Break Ornament & Gap Width
        ui.add_space(gap);
        widgets::dim_name(ui, tr(locale, "inspector.axes.break_style"));
        let slash_lbl = format!("// {}", tr(locale, "inspector.axes.break.slash"));
        let break_modes = [
            StudioSegmentedOption::new("inspector.graph.axes.break_ornament.slash", slash_lbl.as_str(), BreakOrnament::DoubleSlash),
            StudioSegmentedOption::new(
                "inspector.graph.axes.break_ornament.zigzag",
                tr(locale, "inspector.axes.break.zigzag"),
                BreakOrnament::Zigzag,
            ),
            StudioSegmentedOption::new(
                "inspector.graph.axes.break_ornament.blank",
                tr(locale, "inspector.axes.break.blank_gap"),
                BreakOrnament::BlankGap,
            ),
        ];
        studio_segmented_patch_row(
            ui,
            tokens,
            meta,
            &break_modes,
            Some(axis_batch.axis.break_ornament),
            Some(tr(tokens.locale, "studio.tip.axis_break_ornament")),
            ctx_in.enabled,
            |orn| axis_batch.update(|next_axis| next_axis.break_ornament = orn),
        );
        ui.add_space(gap);
        studio_axis_spinner_row(
            ui,
            app,
            tokens,
            meta,
            state,
            intents,
            &gs.id,
            target,
            seg_idx,
            &StudioSpinnerRowSpec {
                widget_id: "inspector.graph.axes.gap_width_pt",
                label: tr(locale, "axes.break_gap_width"),
                command_id: Some("graph.setAxes"),
                field: "gap_width_pt",
                value: raw_target_axis.gap_width_pt,
                min: 2.0,
                max: 48.0,
                step: 0.5,
                enabled: ctx_in.enabled,
                kind: StudioSpinnerKind::LengthPt { allow_unit_switch: true },
            },
            |st| &mut st.graph_inspector.axis_gap_spinner,
            |st, gap_w, _| {
                let mut next_axis = st.overlay_axis(&gs.id, target, &axis_batch.axis);
                next_axis.gap_width_pt = gap_w;
                axis_batch.stage(next_axis);
            },
        );
    }

    // Tick Format, Direction, Show Tick Labels, Minor Ticks
    ui.add_space(gap);
    let abs_lbl = format!("|x| {}", tr(locale, "inspector.axes.tick_fmt.abs"));
    let tick_fmt_tip = tr(tokens.locale, "studio.tip.axis_num_format");
    let cur_tick_fmt = axis_batch.axis.tick_format;
    let cur_fmt_lbl = match cur_tick_fmt {
        TickLabelFormat::Decimal => tr(locale, "inspector.axes.tick_fmt.decimal"),
        TickLabelFormat::PowerOfTenSuperscript => "10^x",
        TickLabelFormat::ScientificE => "1e-3",
        TickLabelFormat::Antilog => tr(locale, "inspector.axes.tick_fmt.antilog"),
        TickLabelFormat::EngineeringSi => tr(locale, "inspector.axes.tick_fmt.si_prefix"),
        TickLabelFormat::AbsoluteDecimal => abs_lbl.as_str(),
        TickLabelFormat::Categorical(_) => tr(locale, "axes.categorical.heading"),
    };
    let tick_fmt_opts = [
        StudioDropdownOption::new(
            "inspector.graph.axes.tick_format.decimal",
            tr(locale, "inspector.axes.tick_fmt.decimal"),
            cur_tick_fmt == TickLabelFormat::Decimal,
            TickLabelFormat::Decimal,
        ),
        StudioDropdownOption::new(
            "inspector.graph.axes.tick_format.power10",
            "10^x",
            cur_tick_fmt == TickLabelFormat::PowerOfTenSuperscript,
            TickLabelFormat::PowerOfTenSuperscript,
        ),
        StudioDropdownOption::new(
            "inspector.graph.axes.tick_format.sci_e",
            "1e-3",
            cur_tick_fmt == TickLabelFormat::ScientificE,
            TickLabelFormat::ScientificE,
        ),
        StudioDropdownOption::new(
            "inspector.graph.axes.tick_format.antilog",
            tr(locale, "inspector.axes.tick_fmt.antilog"),
            cur_tick_fmt == TickLabelFormat::Antilog,
            TickLabelFormat::Antilog,
        ),
        StudioDropdownOption::new(
            "inspector.graph.axes.tick_format.si",
            tr(locale, "inspector.axes.tick_fmt.si_prefix"),
            cur_tick_fmt == TickLabelFormat::EngineeringSi,
            TickLabelFormat::EngineeringSi,
        ),
        StudioDropdownOption::new(
            "inspector.graph.axes.tick_format.abs_decimal",
            abs_lbl.as_str(),
            cur_tick_fmt == TickLabelFormat::AbsoluteDecimal,
            TickLabelFormat::AbsoluteDecimal,
        ),
    ];
    let mut picked_tick_fmt = None;
    studio_menu_patch_row(
        ui,
        tokens,
        meta,
        &mut state.graph_inspector.active_popup,
        &StudioMenuPatchSpec {
            popup_tag: GraphInspectorPopup::TickFormat,
            widget_id: "inspector.graph.axes.tick_format",
            label: tr(locale, "axes.ticks.heading"),
            value_text: cur_fmt_lbl,
            is_mixed: false,
            tooltip: tick_fmt_tip,
            swatch: None,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setAxes"),
            popup_id: Id::unique(("inspector_graph_tick_fmt_popup", gs.id.as_str(), target)),
            popup_widget_id: "popup.inspector.graph.axes.tick_format",
            popup_title: tr(locale, "axes.ticks.heading"),
        },
        &tick_fmt_opts,
        |fmt| picked_tick_fmt = Some(fmt),
    );
    if let Some(fmt) = picked_tick_fmt {
        if is_categorical {
            state.graph_inspector.guard_pending_axis = Some(target);
            state.graph_inspector.guard_pending_scale = Some(GraphAxisScale::Linear);
            state.graph_inspector.guard_pending_tick_format = Some(fmt);
            state.graph_inspector.guard_confirmed = false;
        } else {
            let mut next_axis = axis_batch.axis.clone();
            next_axis.tick_format = fmt;
            axis_batch.stage(next_axis);
        }
    }

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "r13.axes.tick_direction"));
    let tick_dirs = [
        StudioSegmentedOption::new("inspector.graph.axes.tick_dir.outside", tr(locale, "r13.axes.dir_outside"), TickDirection::Outside),
        StudioSegmentedOption::new("inspector.graph.axes.tick_dir.inside", tr(locale, "r13.axes.dir_inside"), TickDirection::Inside),
        StudioSegmentedOption::new("inspector.graph.axes.tick_dir.both", tr(locale, "r13.axes.dir_both"), TickDirection::Both),
        StudioSegmentedOption::new("inspector.graph.axes.tick_dir.none", tr(locale, "r13.common.none"), TickDirection::None),
    ];
    studio_segmented_patch_row(
        ui,
        tokens,
        meta,
        &tick_dirs,
        Some(axis_batch.axis.tick_direction),
        Some(tr(tokens.locale, "studio.tip.axis_tick_direction")),
        ctx_in.enabled,
        |dir| axis_batch.update(|next_axis| next_axis.tick_direction = dir),
    );

    ui.add_space(gap);
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.graph.axes.show_tick_labels",
            tr(locale, "r13.axes.show_tick_labels"),
            axis_batch.axis.show_tick_labels,
            ctx_in.enabled,
        ),
        |next| axis_batch.update(|next_axis| next_axis.show_tick_labels = next),
    );

    // Minor Ticks per Interval
    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "inspector.axes.minor_ticks_per_interval"));
    let raw_minor_ticks = raw_target_axis.segments.get(seg_idx).map_or(0, |s| {
        if s.scale == GraphAxisScale::Log10 && s.minor_ticks_per_interval == 0 && s.auto_log_minor_ticks {
            8
        } else {
            s.minor_ticks_per_interval.min(10)
        }
    });
    let commit_minor_ticks = |next_val: u8, state: &mut TrailingStudioEguiState, axis_batch: &mut AxisEditBatch| {
        state.retain_pending_for_direct_commit("inspector.graph.axes.minor_ticks");
        let mut next_axis = state.overlay_axis(&gs.id, target, &axis_batch.axis);
        if let Some(seg) = next_axis.segments.get_mut(seg_idx) {
            seg.minor_ticks_per_interval = next_val;
            if seg.scale == GraphAxisScale::Log10 && next_val == 0 {
                seg.auto_log_minor_ticks = false;
            }
        }
        axis_batch.stage(next_axis);
    };
    let mut staged_minor_ticks: Option<u8> = None;
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = gap;
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec::new(
                "inspector.graph.axes.minor_ticks.minus",
                "-",
                tr(tokens.locale, "studio.tip.axis_minor_dec"),
                28.0,
                ctx_in.enabled && state.graph_inspector.axis_minor_ticks_draft > 0,
            )
            .with_command_id(Some("graph.setAxes"))
            .with_disabled_reason(
                (state.graph_inspector.axis_minor_ticks_draft == 0).then_some(tr(tokens.locale, "studio.disabled.min_minor_ticks")),
            ),
        ) {
            let next_v = state.graph_inspector.axis_minor_ticks_draft.saturating_sub(1);
            state.graph_inspector.axis_minor_ticks_draft = next_v;
            state.graph_inspector.axis_minor_ticks_text = next_v.to_string();
            state.graph_inspector.axis_minor_ticks_error = None;
            staged_minor_ticks = Some(next_v);
        }
        let m_resp = studio_text_input(
            row,
            tokens,
            meta,
            &mut state.graph_inspector.axis_minor_ticks_text,
            &StudioTextInputSpec {
                id: minor_id,
                widget_id: "inspector.graph.axes.minor_ticks_per_interval",
                label: tr(locale, "inspector.axes.minor_ticks_per_interval"),
                hint: "0",
                width: 44.0,
                enabled: ctx_in.enabled,
            },
        );
        let m_commit = m_resp.lost_focus() || (enter_pressed && m_resp.has_focus());
        if m_resp.changed() || m_commit {
            let trimmed = state.graph_inspector.axis_minor_ticks_text.trim();
            if trimmed.is_empty() {
                if m_commit {
                    state.graph_inspector.axis_minor_ticks_draft = 0;
                    state.graph_inspector.axis_minor_ticks_text = String::from("0");
                    state.graph_inspector.axis_minor_ticks_error = None;
                    commit_minor_ticks(0, state, axis_batch);
                } else {
                    state.graph_inspector.axis_minor_ticks_error = Some(String::from("Enter integer 0..=10"));
                }
            } else if let Ok(parsed) = trimmed.parse::<u16>() {
                if parsed <= 10 {
                    let v = parsed as u8;
                    state.graph_inspector.axis_minor_ticks_draft = v;
                    state.graph_inspector.axis_minor_ticks_error = None;
                    if m_commit {
                        commit_minor_ticks(v, state, axis_batch);
                    }
                } else {
                    state.graph_inspector.axis_minor_ticks_error = Some(format!("Minor ticks `{trimmed}` exceeds maximum 10."));
                }
            } else {
                state.graph_inspector.axis_minor_ticks_error = Some(format!("Invalid minor ticks `{trimmed}` (must be 0..=10)."));
            }
        }
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec::new(
                "inspector.graph.axes.minor_ticks.plus",
                "+",
                tr(tokens.locale, "studio.tip.axis_minor_inc"),
                28.0,
                ctx_in.enabled && state.graph_inspector.axis_minor_ticks_draft < 10,
            )
            .with_command_id(Some("graph.setAxes"))
            .with_disabled_reason(
                (state.graph_inspector.axis_minor_ticks_draft >= 10).then_some(tr(tokens.locale, "studio.disabled.max_minor_ticks")),
            ),
        ) {
            let next_v = state.graph_inspector.axis_minor_ticks_draft.saturating_add(1).min(10);
            state.graph_inspector.axis_minor_ticks_draft = next_v;
            state.graph_inspector.axis_minor_ticks_text = next_v.to_string();
            state.graph_inspector.axis_minor_ticks_error = None;
            staged_minor_ticks = Some(next_v);
        }
    });
    if let Some(next_v) = staged_minor_ticks {
        state.stage_pending_edit(
            ui,
            app,
            "inspector.graph.axes.minor_ticks",
            PendingStudioEditOp::GraphAxis {
                sheet_id: gs.id.clone(),
                axis_target: target,
                segment_index: seg_idx,
                field: "minor_ticks",
                value: f64::from(next_v),
                anchor: f64::from(raw_minor_ticks),
            },
            true,
            intents,
        );
    }
    if let Some(err) = state.graph_inspector.axis_minor_ticks_error.clone() {
        record_studio_error_label(ui, tokens, meta, "inspector.graph.axes.minor_ticks_error", &err);
    }

    // Axis Spine Width & Tick Angle
    ui.add_space(gap);
    studio_axis_spinner_row(
        ui,
        app,
        tokens,
        meta,
        state,
        intents,
        &gs.id,
        target,
        seg_idx,
        &StudioSpinnerRowSpec {
            widget_id: "inspector.graph.axes.stroke_width_pt",
            label: tr(locale, "inspector.axes.spine_width"),
            command_id: Some("graph.setAxes"),
            field: "stroke_width_pt",
            value: raw_target_axis.stroke_width_pt,
            min: 0.25,
            max: 6.0,
            step: 0.25,
            enabled: ctx_in.enabled,
            kind: StudioSpinnerKind::LengthPt { allow_unit_switch: true },
        },
        |st| &mut st.graph_inspector.axis_stroke_spinner,
        |st, sw, _| {
            let mut next_axis = st.overlay_axis(&gs.id, target, &axis_batch.axis);
            next_axis.stroke_width_pt = sw;
            axis_batch.stage(next_axis);
        },
    );

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "inspector.axes.tick_label_angle"));
    let tick_angles = [
        StudioSegmentedOption::new("inspector.graph.axes.tick_angle.0", "0°", 0.0_f64),
        StudioSegmentedOption::new("inspector.graph.axes.tick_angle.-45", "-45°", -45.0_f64),
        StudioSegmentedOption::new("inspector.graph.axes.tick_angle.45", "45°", 45.0_f64),
        StudioSegmentedOption::new("inspector.graph.axes.tick_angle.90", "90°", 90.0_f64),
    ];
    let active_angle = tick_angles.iter().find(|opt| (axis_batch.axis.tick_angle_deg - opt.value).abs() < 0.1).map(|opt| opt.value);
    studio_segmented_patch_row(
        ui,
        tokens,
        meta,
        &tick_angles,
        active_angle,
        Some(tr(tokens.locale, "studio.tip.axis_rotate_ticks")),
        ctx_in.enabled,
        |deg| axis_batch.update(|next_axis| next_axis.tick_angle_deg = deg),
    );

    // Additional Ticks, Gridlines & Reference Thresholds / Shaded Zones
    ui.add_space(tokens.metrics.space_sm);
    render_additional_ticks_and_thresholds(ui, app, AxisTarget { gs, target, seg_idx }, axis_batch, state, ctx_in, meta);
}

fn render_additional_ticks_and_thresholds(
    ui: &mut egui::Ui,
    app: &UiApp,
    axis_target: AxisTarget<'_>,
    axis_batch: &mut AxisEditBatch,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) {
    let AxisTarget { gs, target, .. } = axis_target;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let axis_snapshot = axis_batch.axis.clone();
    widgets::subheader_name(
        ui,
        &format!(
            "{} ({} / {})",
            tr(locale, "inspector.axes.additional_ticks_gridlines"),
            axis_snapshot.additional_ticks.len(),
            axis_snapshot.thresholds.len()
        ),
    );

    if axis_snapshot.additional_ticks.is_empty() && axis_snapshot.thresholds.is_empty() {
        widgets::dim_name(ui, tr(locale, "inspector.axes.additional_ticks_empty"));
    } else {
        for (idx, tick) in axis_snapshot.additional_ticks.iter().enumerate() {
            let lbl_part = tick.label.as_deref().unwrap_or_else(|| tr(locale, "axes.auto"));
            let grid_part = if tick.draw_gridline { format!(" + {}", tr(locale, "inspector.axes.grid_short")) } else { String::new() };
            let val_s = format_localized_draft_f64(tick.value, &app.locale_preset);
            let btn_lbl = format!("✕ {val_s} [{lbl_part}]{grid_part}");
            if studio_full_button(
                ui,
                tokens,
                meta,
                &StudioButtonSpec::new(
                    &format!("inspector.graph.axes.add_tick.delete.{idx}"),
                    &btn_lbl,
                    tr(locale, "studio.tip.axis_del_tick"),
                    ctx_in.enabled,
                )
                .with_command_id(Some("graph.setAxes")),
            ) {
                let mut next_axis = axis_batch.axis.clone();
                if idx < next_axis.additional_ticks.len() {
                    next_axis.additional_ticks.remove(idx);
                    axis_batch.stage(next_axis);
                }
            }
        }
        for (idx, th) in axis_snapshot.thresholds.iter().enumerate() {
            let val_s = format_localized_draft_f64(th.value, &app.locale_preset);
            let span = match th.shade_to {
                Some(end) => {
                    let end_s = format_localized_draft_f64(end, &app.locale_preset);
                    format!("{val_s}..{end_s} ({})", tr(locale, "inspector.axes.threshold.shaded"))
                }
                None => format!("{val_s} ({})", tr(locale, "inspector.axes.threshold.line")),
            };
            let btn_lbl = format!("✕ {span} {}", th.label.as_deref().unwrap_or(""));
            if studio_full_button(
                ui,
                tokens,
                meta,
                &StudioButtonSpec::new(
                    &format!("inspector.graph.axes.threshold.delete.{idx}"),
                    btn_lbl.trim(),
                    tr(locale, "studio.tip.axis_del_threshold"),
                    ctx_in.enabled,
                )
                .with_command_id(Some("graph.setAxes")),
            ) {
                let mut next_axis = axis_batch.axis.clone();
                if idx < next_axis.thresholds.len() {
                    next_axis.thresholds.remove(idx);
                    axis_batch.stage(next_axis);
                }
            }
        }
    }

    ui.add_space(gap);
    let val_id = Id::unique(("inspector_add_tick_val", gs.id.as_str(), target));
    let lbl_id = Id::unique(("inspector_add_tick_lbl", gs.id.as_str(), target));
    let end_id = Id::unique(("inspector_add_tick_end", gs.id.as_str(), target));
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        let _ = studio_text_input(
            row,
            tokens,
            meta,
            &mut state.graph_inspector.add_tick_value_draft,
            &StudioTextInputSpec {
                id: val_id,
                widget_id: "inspector.graph.axes.add_tick.value",
                label: tr(locale, "inspector.axes.add_tick.value_label"),
                hint: tr(locale, "inspector.value"),
                width: 72.0,
                enabled: ctx_in.enabled,
            },
        );
        let _ = studio_text_input(
            row,
            tokens,
            meta,
            &mut state.graph_inspector.add_tick_label_draft,
            &StudioTextInputSpec {
                id: lbl_id,
                widget_id: "inspector.graph.axes.add_tick.label",
                label: tr(locale, "inspector.axes.add_tick.label_label"),
                hint: tr(locale, "inspector.label"),
                width: 96.0,
                enabled: ctx_in.enabled,
            },
        );
    });

    if FormCtx::workspace(ui, tokens, meta).workspace_checkbox_row(
        "inspector.graph.axes.add_tick.gridline",
        tr(locale, "axes.draw_gridline"),
        state.graph_inspector.add_tick_draw_gridline,
        ctx_in.enabled,
    ) {
        state.graph_inspector.add_tick_draw_gridline = !state.graph_inspector.add_tick_draw_gridline;
    }
    if FormCtx::workspace(ui, tokens, meta).workspace_checkbox_row(
        "inspector.graph.axes.add_tick.show_line",
        tr(locale, "axes.show_threshold_rule"),
        state.graph_inspector.add_tick_show_line,
        ctx_in.enabled,
    ) {
        state.graph_inspector.add_tick_show_line = !state.graph_inspector.add_tick_show_line;
    }
    if FormCtx::workspace(ui, tokens, meta).workspace_checkbox_row(
        "inspector.graph.axes.add_tick.shaded_zone",
        tr(locale, "axes.shaded_zone_band"),
        state.graph_inspector.add_tick_shaded_zone,
        ctx_in.enabled,
    ) {
        state.graph_inspector.add_tick_shaded_zone = !state.graph_inspector.add_tick_shaded_zone;
    }

    if state.graph_inspector.add_tick_shaded_zone {
        let _ = studio_text_input(
            ui,
            tokens,
            meta,
            &mut state.graph_inspector.add_tick_end_value_draft,
            &StudioTextInputSpec {
                id: end_id,
                widget_id: "inspector.graph.axes.add_tick.end_value",
                label: tr(locale, "inspector.axes.add_tick.shade_to"),
                hint: tr(locale, "inspector.axes.add_tick.end_value"),
                width: 96.0,
                enabled: ctx_in.enabled,
            },
        );
    }

    if let Some(err) = state.graph_inspector.add_tick_error.clone() {
        record_studio_error_label(ui, tokens, meta, "inspector.graph.axes.add_tick.error", &err);
    }

    ui.add_space(gap);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.axes.add_tick.save",
            tr(locale, "axes.add_tick.save"),
            tr(locale, "studio.tip.axis_add_tick"),
            ctx_in.enabled,
        )
        .with_command_id(Some("graph.setAxes")),
    ) {
        match parse_localized_number_input(&state.graph_inspector.add_tick_value_draft, &app.locale_preset).filter(|v| v.is_finite()) {
            Some(val) => {
                let label_opt = (!state.graph_inspector.add_tick_label_draft.trim().is_empty())
                    .then(|| state.graph_inspector.add_tick_label_draft.trim().to_owned());
                let mut next_axis = axis_batch.axis.clone();
                if state.graph_inspector.add_tick_show_line || state.graph_inspector.add_tick_shaded_zone {
                    let shade_to = if state.graph_inspector.add_tick_shaded_zone {
                        match parse_localized_number_input(&state.graph_inspector.add_tick_end_value_draft, &app.locale_preset)
                            .filter(|v| v.is_finite())
                        {
                            Some(end) => Some(end),
                            None => {
                                state.graph_inspector.add_tick_error = Some(String::from("Enter a valid finite End Value for Shaded Zone"));
                                return;
                            }
                        }
                    } else {
                        None
                    };
                    next_axis.thresholds.push(AxisThreshold {
                        value: val,
                        shade_to,
                        color: Rgba8::BLACK,
                        dash_style: LineDashStyle::Dashed,
                        stroke_width_pt: 1.0,
                        label: label_opt.clone(),
                    });
                }
                if !state.graph_inspector.add_tick_shaded_zone {
                    next_axis.additional_ticks.push(AdditionalTick {
                        value: val,
                        label: label_opt,
                        draw_gridline: state.graph_inspector.add_tick_draw_gridline,
                    });
                }
                axis_batch.stage(next_axis);
                state.graph_inspector.add_tick_error = None;
                state.graph_inspector.add_tick_value_draft.clear();
                state.graph_inspector.add_tick_end_value_draft.clear();
                state.graph_inspector.add_tick_label_draft.clear();
            }
            None => {
                state.graph_inspector.add_tick_error = Some(String::from("Enter a valid finite numeric value"));
            }
        }
    }
}
