//! Collapsible `Advanced` section of the Graph Inspector `Axes` tab:
//! specialized scales, categorical tick source, broken/multi-segment axes,
//! tick formatting/direction/minor-ticks, spine width, tick label angle, and thresholds.

use curvebook_doc::{
    AspectMode, AxisSegment, AxisSpec, BreakOrnament, CategoricalTickSource, GraphAxisScale, LogitDomain, TickDirection, TickLabelFormat,
};
use curvebook_math::SafeClamp;
use egui::Id;
use serde_json::{Value, json};

use crate::egui_shell::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use crate::egui_shell::{ui_kit, widgets};
use crate::grid_view::parse_localized_number_input;
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::super::helpers::{
    StudioAxisTarget, StudioButtonSpec, StudioChipSpec, StudioCtx, StudioDropdownOption, StudioEditCtx, StudioMenuPatchSpec, StudioSegmentedOption,
    StudioSpinnerKind, StudioSpinnerRowSpec, StudioSwitchPatchSpec, StudioTextInputSpec, effective_disabled_reason, record_studio_error_label,
    studio_axis_spinner_row, studio_chip, studio_dim_label_with_tooltip, studio_full_button, studio_menu_patch_row, studio_segmented_patch_row,
    studio_spec_spinner_row, studio_subheader_with_tooltip, studio_switch_patch_row, studio_text_input,
};
use super::super::super::{PendingStudioEditOp, TrailingStudioContext, TrailingStudioEguiState};
use super::super::{GraphInspectorPopup, overlay_pending_figure_style};
use super::bounds::seeded_next_segment_min;
use super::thresholds::render_additional_ticks_and_thresholds;
use super::{AxisEditBatch, AxisTarget, apply_scale_with_guard};

pub(super) fn render_axes_advanced_section(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    axis_target: AxisTarget<'_>,
    raw_target_axis: &AxisSpec,
    axis_batch: &mut AxisEditBatch,
    ids: (Id, Id, bool),
    ctx: (&mut TrailingStudioEguiState, TrailingStudioContext<'_>, &mut Option<usize>),
) {
    let (share_id, minor_id, enter_pressed) = ids;
    let (state, ctx_in, pending_seg_switch) = ctx;
    render_specialized_scales_and_categorical(ui, rcx, axis_target, axis_batch, state, ctx_in);
    render_broken_axis_segments(ui, rcx, axis_target, raw_target_axis, axis_batch, (share_id, enter_pressed), (state, ctx_in, pending_seg_switch));
    render_ticks_and_spine_controls(ui, rcx, axis_target, raw_target_axis, axis_batch, (minor_id, enter_pressed), (state, ctx_in));
    ui.add_space(ctx_in.tokens.metrics.space_sm);
    render_additional_ticks_and_thresholds(ui, rcx.app, axis_target, axis_batch, state, ctx_in, &mut *rcx.meta);
    ui.add_space(ctx_in.tokens.metrics.space_sm);
    super::link_axes::render_linked_axes_controls(ui, rcx, axis_target, state, ctx_in);
}

fn render_specialized_scales_and_categorical(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    axis_target: AxisTarget<'_>,
    axis_batch: &mut AxisEditBatch,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
) {
    let AxisTarget { gs, target, seg_idx } = axis_target;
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

    // Specialized Scales (`Logit`, `Probit`, `Reciprocal`, `Symlog10`, `Asinh`)
    let logit_prop_lbl = format!("{} (0..1)", tr(locale, "inspector.axes.scale.logit"));
    let spec_scale_tip = tr(tokens.locale, "studio.tip.axis_scale_specialized");
    let cur_spec_lbl = match cur_scale {
        GraphAxisScale::Logit(LogitDomain::Percent) => tr(locale, "inspector.axes.scale.logit"),
        GraphAxisScale::Logit(LogitDomain::Proportion) => logit_prop_lbl.as_str(),
        GraphAxisScale::Probit => tr(locale, "inspector.axes.scale.probit"),
        GraphAxisScale::Reciprocal => tr(locale, "inspector.axes.scale.reciprocal"),
        GraphAxisScale::Symlog10 { .. } => tr(locale, "inspector.axes.scale.symlog10"),
        GraphAxisScale::Asinh { .. } => tr(locale, "inspector.axes.scale.asinh"),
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
        StudioDropdownOption::new(
            "inspector.graph.scale.Symlog10",
            tr(locale, "inspector.axes.scale.symlog10"),
            matches!(cur_scale, GraphAxisScale::Symlog10 { .. }),
            match cur_scale {
                GraphAxisScale::Symlog10 { linthresh } => GraphAxisScale::Symlog10 { linthresh },
                _ => GraphAxisScale::Symlog10 {
                    linthresh: state.graph_inspector.saved_axis_symlog_linthresh.get(&(gs.id.clone(), target, seg_idx)).copied().unwrap_or(1.0),
                },
            },
        ),
        StudioDropdownOption::new(
            "inspector.graph.scale.Asinh",
            tr(locale, "inspector.axes.scale.asinh"),
            matches!(cur_scale, GraphAxisScale::Asinh { .. }),
            match cur_scale {
                GraphAxisScale::Asinh { scale } => GraphAxisScale::Asinh { scale },
                _ => GraphAxisScale::Asinh {
                    scale: state.graph_inspector.saved_axis_asinh_scale.get(&(gs.id.clone(), target, seg_idx)).copied().unwrap_or(1.0),
                },
            },
        ),
    ];
    let mut picked_spec_scale = None;
    studio_menu_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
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
        None,
        |sc| picked_spec_scale = Some(sc),
    );
    if let Some(sc) = picked_spec_scale {
        apply_scale_with_guard(&gs.id, target, seg_idx, axis_batch, sc, state);
    }

    match cur_scale {
        GraphAxisScale::Symlog10 { linthresh } => {
            ui.add_space(gap);
            let symlog_lbl = tr(locale, "inspector.axes.symlog_linthresh");
            let cfg = ScrubUnitFieldConfig {
                command_id: Some("graph.setAxes"),
                step_per_pt: (linthresh.abs() * 0.05).clamp_or_lo(1e-12, 0.5),
                decimals: 3,
                enabled: ctx_in.enabled,
                disabled_reason: effective_disabled_reason(ctx_in.enabled, None, locale),
                allow_unit_switch: false,
                z_layer: ZLayer::Workspace,
                ..ScrubUnitFieldConfig::new("inspector.graph.scale.symlog_linthresh", symlog_lbl, 1e-12_f64.min(linthresh), 1e6_f64.max(linthresh))
            };
            let out = render_scrub_unit_field(ui, linthresh, &mut state.graph_inspector.axis_symlog_linthresh_spinner, cfg, tokens, meta);
            if ctx_in.enabled {
                let _ = ui_kit::show_domain_tooltip(
                    &out.response,
                    tokens,
                    symlog_lbl,
                    false,
                    ui_kit::TooltipSpec::new(symlog_lbl).with_summary(tr(locale, "tooltip.studio.axes.symlog_linthresh")),
                );
            }
            if let Some(next_val) = out
                .committed_value
                .filter(|v| v.is_finite() && *v > 0.0 && (*v - linthresh).abs() > (linthresh.abs().max(v.abs()) * 1e-12).max(f64::MIN_POSITIVE))
            {
                axis_batch.update_validated(|next_axis| {
                    if let Some(seg) = next_axis.segments.get_mut(seg_idx) {
                        seg.scale = GraphAxisScale::Symlog10 { linthresh: next_val };
                    }
                });
            }
        }
        GraphAxisScale::Asinh { scale } => {
            ui.add_space(gap);
            let asinh_lbl = tr(locale, "inspector.axes.asinh_scale");
            let cfg = ScrubUnitFieldConfig {
                command_id: Some("graph.setAxes"),
                step_per_pt: (scale.abs() * 0.05).clamp_or_lo(1e-12, 0.5),
                decimals: 3,
                enabled: ctx_in.enabled,
                disabled_reason: effective_disabled_reason(ctx_in.enabled, None, locale),
                allow_unit_switch: false,
                z_layer: ZLayer::Workspace,
                ..ScrubUnitFieldConfig::new("inspector.graph.scale.asinh_scale", asinh_lbl, 1e-12_f64.min(scale), 1e6_f64.max(scale))
            };
            let out = render_scrub_unit_field(ui, scale, &mut state.graph_inspector.axis_asinh_scale_spinner, cfg, tokens, meta);
            if ctx_in.enabled {
                let _ = ui_kit::show_domain_tooltip(
                    &out.response,
                    tokens,
                    asinh_lbl,
                    false,
                    ui_kit::TooltipSpec::new(asinh_lbl).with_summary(tr(locale, "tooltip.studio.axes.asinh_scale")),
                );
            }
            if let Some(next_val) = out
                .committed_value
                .filter(|v| v.is_finite() && *v > 0.0 && (*v - scale).abs() > (scale.abs().max(v.abs()) * 1e-12).max(f64::MIN_POSITIVE))
            {
                axis_batch.update_validated(|next_axis| {
                    if let Some(seg) = next_axis.segments.get_mut(seg_idx) {
                        seg.scale = GraphAxisScale::Asinh { scale: next_val };
                    }
                });
            }
        }
        _ => {}
    }

    ui.add_space(gap);
    let axes_unbroken = gs.spec.x_axis.segments.len() == 1 && gs.spec.y_axis.segments.len() == 1;
    let can_lock_aspect = ctx_in.enabled && axes_unbroken;
    let aspect_locked = gs.spec.aspect_mode == AspectMode::DataAspect;
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new("inspector.graph.aspect_lock", tr(locale, "inspector.axes.aspect_lock"), aspect_locked, can_lock_aspect)
            .with_tooltip(tr(locale, "studio.tip.axis_aspect_lock"))
            .with_disabled_reason((ctx_in.enabled && !axes_unbroken).then_some(tr(locale, "tooltip.studio.axes.disabled.aspect_broken"))),
        |next| {
            let mode = if next { "DataAspect" } else { "Auto" };
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "aspect_mode": mode } }));
        },
    );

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
            &mut StudioCtx::new(tokens, meta),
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
            None,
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
}

fn render_broken_axis_segments(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    axis_target: AxisTarget<'_>,
    raw_target_axis: &AxisSpec,
    axis_batch: &mut AxisEditBatch,
    ids: (Id, bool),
    ctx: (&mut TrailingStudioEguiState, TrailingStudioContext<'_>, &mut Option<usize>),
) {
    let AxisTarget { gs, target, seg_idx } = axis_target;
    let (share_id, enter_pressed) = ids;
    let (state, ctx_in, pending_seg_switch) = ctx;
    let app = rcx.app;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;

    // Discontinuous / Broken Axis Segments (1..=3)
    ui.add_space(gap);
    studio_subheader_with_tooltip(
        ui,
        tokens,
        &format!("{} ({})", tr(locale, "inspector.axes.broken_segments"), axis_batch.axis.segments.len()),
        tr(locale, "tooltip.studio.axes.broken_segments"),
    );

    // One-click "Show 0 on broken axis" toggle for logarithmic X axes (`R33.21`).
    let has_zero_anchor = axis_batch.axis.segments.first().is_some_and(|s| s.zero_dose_anchor);
    let x_has_log_scale =
        axis_batch.axis.segments.iter().any(|s| matches!(s.scale, GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln));
    if target == 0 && (x_has_log_scale || has_zero_anchor) {
        studio_switch_patch_row(
            ui,
            tokens,
            meta,
            &StudioSwitchPatchSpec::new(
                "inspector.graph.axes.zero_dose_anchor",
                tr(locale, "inspector.axes.show_zero_on_broken_axis"),
                has_zero_anchor,
                ctx_in.enabled,
            )
            .with_tooltip(tr(locale, "tooltip.studio.axes.zero_dose_anchor")),
            |next| {
                let mut next_axis = axis_batch.axis.clone();
                if next {
                    let is_log = |s: &AxisSegment| matches!(s.scale, GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln);
                    let anchor_seg =
                        AxisSegment { scale: GraphAxisScale::Linear, length_share: 0.12, zero_dose_anchor: true, ..AxisSegment::default() };
                    if next_axis.segments.len() == 1 {
                        let mut log_seg = next_axis
                            .segments
                            .first()
                            .cloned()
                            .unwrap_or_else(|| AxisSegment { scale: GraphAxisScale::Log10, ..AxisSegment::default() });
                        log_seg.zero_dose_anchor = false;
                        log_seg.length_share = 0.88;
                        next_axis.segments = vec![anchor_seg, log_seg];
                    } else if next_axis.segments.get(1).is_some_and(is_log) {
                        if let Some(seg0) = next_axis.segments.first_mut() {
                            *seg0 = anchor_seg;
                        }
                        if next_axis.segments.len() == 2
                            && let Some(seg1) = next_axis.segments.get_mut(1)
                        {
                            seg1.zero_dose_anchor = false;
                            seg1.length_share = 0.88;
                        }
                    } else if let Some(log_pos) = next_axis.segments.iter().position(is_log)
                        && let Some(found_log) = next_axis.segments.get(log_pos).cloned()
                    {
                        let mut log_seg = found_log;
                        log_seg.zero_dose_anchor = false;
                        if next_axis.segments.len() == 2
                            && log_pos == 0
                            && let Some(mut tail) = next_axis.segments.get(1).cloned()
                        {
                            tail.zero_dose_anchor = false;
                            log_seg.length_share = 0.44;
                            tail.length_share = 0.44;
                            next_axis.segments = vec![anchor_seg, log_seg, tail];
                        } else {
                            log_seg.length_share = 0.88;
                            next_axis.segments = vec![anchor_seg, log_seg];
                        }
                    }
                    next_axis.break_ornament = BreakOrnament::DoubleSlash;
                    if next_axis.validate().is_ok() {
                        axis_batch.stage(next_axis);
                        *pending_seg_switch = Some(1);
                    }
                } else if next_axis.segments.first().is_some_and(|s| s.zero_dose_anchor) && next_axis.segments.len() >= 2 {
                    let _ = next_axis.segments.try_remove(0);
                    if next_axis.segments.len() == 1
                        && let Some(only) = next_axis.segments.first_mut()
                    {
                        only.zero_dose_anchor = false;
                        only.length_share = 1.0;
                    }
                    if next_axis.validate().is_ok() {
                        axis_batch.stage(next_axis);
                        *pending_seg_switch = Some(0);
                    }
                }
            },
        );
        ui.add_space(gap);
    }

    if axis_batch.axis.segments.len() >= 2 {
        let seg_labels: Vec<(String, String)> = (0..axis_batch.axis.segments.len())
            .map(|idx| (format!("inspector.graph.axes.segment.select.{idx}"), format!("{} {}", tr(locale, "inspector.axes.seg_short"), idx + 1)))
            .collect();
        let seg_opts: Vec<StudioSegmentedOption<'_, usize>> =
            seg_labels.iter().enumerate().map(|(idx, (wid, lbl))| StudioSegmentedOption::new(wid, lbl, idx)).collect();
        studio_segmented_patch_row(
            ui,
            &mut StudioCtx::new(tokens, meta),
            &seg_opts,
            Some(seg_idx),
            (Some(tr(tokens.locale, "studio.tip.axis_segment_select")), None),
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
        if next_axis.segments.len() == 1
            && let Some(only) = next_axis.segments.first_mut()
        {
            only.zero_dose_anchor = false;
        }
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
        studio_dim_label_with_tooltip(ui, tokens, tr(locale, "inspector.axes.segment_length_share"), tr(locale, "tooltip.studio.axes.length_share"));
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
            None,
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
            &mut StudioCtx::new(tokens, meta),
            &break_modes,
            Some(axis_batch.axis.break_ornament),
            (Some(tr(tokens.locale, "studio.tip.axis_break_ornament")), None),
            ctx_in.enabled,
            |orn| axis_batch.update(|next_axis| next_axis.break_ornament = orn),
        );
        ui.add_space(gap);
        studio_axis_spinner_row(
            ui,
            &mut StudioEditCtx::new(app, tokens, meta, state, intents),
            StudioAxisTarget { sheet_id: &gs.id, axis_target: target, segment_index: seg_idx },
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
}

fn render_ticks_and_spine_controls(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    axis_target: AxisTarget<'_>,
    raw_target_axis: &AxisSpec,
    axis_batch: &mut AxisEditBatch,
    ids: (Id, bool),
    ctx: (&mut TrailingStudioEguiState, TrailingStudioContext<'_>),
) {
    let AxisTarget { gs, target, seg_idx } = axis_target;
    let (minor_id, enter_pressed) = ids;
    let (state, ctx_in) = ctx;
    let app = rcx.app;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let is_categorical = matches!(axis_batch.axis.tick_format, TickLabelFormat::Categorical(_));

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
        &mut StudioCtx::new(tokens, meta),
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
        None,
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
        &mut StudioCtx::new(tokens, meta),
        &tick_dirs,
        Some(axis_batch.axis.tick_direction),
        (Some(tr(tokens.locale, "studio.tip.axis_tick_direction")), None),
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
        )
        .with_tooltip(tr(locale, "tooltip.studio.axes.show_tick_labels")),
        |next| axis_batch.update(|next_axis| next_axis.show_tick_labels = next),
    );

    // Minor Ticks per Interval
    ui.add_space(gap);
    studio_dim_label_with_tooltip(ui, tokens, tr(locale, "inspector.axes.minor_ticks_per_interval"), tr(locale, "tooltip.studio.axes.minor_ticks"));
    let raw_minor_ticks = raw_target_axis.segments.get(seg_idx).map_or(0, |s| {
        if s.scale == GraphAxisScale::Log10 && s.minor_ticks_per_interval == 0 && s.auto_log_minor_ticks { 8 } else { s.minor_ticks_per_interval }
    });
    let commit_minor_ticks = |next_val: u8, state: &mut TrailingStudioEguiState, axis_batch: &mut AxisEditBatch| {
        let mut next_axis = state.overlay_axis(&gs.id, target, &axis_batch.axis);
        let changed_seg = if let Some(seg) = next_axis.segments.get_mut(seg_idx) {
            let prev_minor = seg.minor_ticks_per_interval;
            let prev_auto = seg.auto_log_minor_ticks;
            seg.minor_ticks_per_interval = next_val;
            if seg.scale == GraphAxisScale::Log10 && next_val == 0 {
                seg.auto_log_minor_ticks = false;
            }
            seg.minor_ticks_per_interval != prev_minor || seg.auto_log_minor_ticks != prev_auto
        } else {
            false
        };
        if changed_seg {
            state.retain_pending_for_direct_commit("inspector.graph.axes.minor_ticks");
            axis_batch.stage(next_axis);
        }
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
            state.graph_inspector.axis_minor_ticks_opened_text = state.graph_inspector.axis_minor_ticks_text.clone();
            state.graph_inspector.axis_minor_ticks_edited = false;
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
            None,
        );
        if m_resp.gained_focus() {
            state.graph_inspector.axis_minor_ticks_opened_text = state.graph_inspector.axis_minor_ticks_text.clone();
            state.graph_inspector.axis_minor_ticks_edited = false;
        }
        if m_resp.changed() {
            state.graph_inspector.axis_minor_ticks_edited = true;
        }
        let m_commit = m_resp.lost_focus() || (enter_pressed && m_resp.has_focus());
        if m_resp.changed() || (m_commit && state.graph_inspector.axis_minor_ticks_edited) {
            let trimmed = state.graph_inspector.axis_minor_ticks_text.trim();
            if m_commit && trimmed == state.graph_inspector.axis_minor_ticks_opened_text.trim() {
                state.graph_inspector.axis_minor_ticks_error = None;
                state.graph_inspector.axis_minor_ticks_edited = false;
            } else if trimmed.is_empty() {
                if m_commit {
                    state.graph_inspector.axis_minor_ticks_draft = 0;
                    state.graph_inspector.axis_minor_ticks_text = String::from("0");
                    state.graph_inspector.axis_minor_ticks_opened_text = String::from("0");
                    state.graph_inspector.axis_minor_ticks_edited = false;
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
                        state.graph_inspector.axis_minor_ticks_opened_text = state.graph_inspector.axis_minor_ticks_text.clone();
                        state.graph_inspector.axis_minor_ticks_edited = false;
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
            state.graph_inspector.axis_minor_ticks_opened_text = state.graph_inspector.axis_minor_ticks_text.clone();
            state.graph_inspector.axis_minor_ticks_edited = false;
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
        &mut StudioEditCtx::new(app, tokens, meta, state, intents),
        StudioAxisTarget { sheet_id: &gs.id, axis_target: target, segment_index: seg_idx },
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
        &mut StudioCtx::new(tokens, meta),
        &tick_angles,
        active_angle,
        (Some(tr(tokens.locale, "studio.tip.axis_rotate_ticks")), None),
        ctx_in.enabled,
        |deg| axis_batch.update(|next_axis| next_axis.tick_angle_deg = deg),
    );

    // Axis Tick Label & Title Font Sizes (graph-level FigureStyle type roles)
    let pending_fs = overlay_pending_figure_style(&gs.id, &gs.spec.figure_style, state.buffered.pending_edit.as_ref());
    let resolved_style = if pending_fs == gs.spec.figure_style {
        curvebook_chart::resolve_figure_style(app.document(), &gs.spec)
    } else {
        let mut staged_spec = gs.spec.clone();
        staged_spec.figure_style = pending_fs;
        curvebook_chart::resolve_figure_style(app.document(), &staged_spec)
    };

    ui.add_space(gap);
    studio_spec_spinner_row(
        ui,
        &mut StudioEditCtx::new(app, tokens, meta, state, intents),
        &gs.id,
        &StudioSpinnerRowSpec {
            widget_id: "inspector.graph.axes.tick_font_size_pt",
            label: tr(locale, "inspector.axes.tick_font_size"),
            command_id: Some("graph.setSpec"),
            field: "figure_tick_pt",
            value: resolved_style.tick_pt,
            min: 4.0,
            max: 36.0,
            step: 0.5,
            enabled: ctx_in.enabled,
            kind: StudioSpinnerKind::LengthPt { allow_unit_switch: false },
        },
        |st| &mut st.graph_inspector.axis_tick_font_spinner,
        |v| v.clamp_or_lo(4.0, 36.0),
        |_, next_pt, intents_out| {
            let mut next_style = gs.spec.figure_style.clone();
            next_style.type_roles.tick_pt = Some(next_pt);
            intents_out.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "figure_style": next_style } }));
        },
    );

    ui.add_space(gap);
    studio_spec_spinner_row(
        ui,
        &mut StudioEditCtx::new(app, tokens, meta, state, intents),
        &gs.id,
        &StudioSpinnerRowSpec {
            widget_id: "inspector.graph.axes.title_font_size_pt",
            label: tr(locale, "inspector.axes.title_font_size"),
            command_id: Some("graph.setSpec"),
            field: "figure_axis_title_pt",
            value: resolved_style.axis_title_pt,
            min: 5.0,
            max: 48.0,
            step: 0.5,
            enabled: ctx_in.enabled,
            kind: StudioSpinnerKind::LengthPt { allow_unit_switch: false },
        },
        |st| &mut st.graph_inspector.axis_title_font_spinner,
        |v| v.clamp_or_lo(5.0, 48.0),
        |_, next_pt, intents_out| {
            let mut next_style = gs.spec.figure_style.clone();
            next_style.type_roles.axis_title_pt = Some(next_pt);
            intents_out.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "figure_style": next_style } }));
        },
    );

    if gs.spec.figure_style.type_roles.tick_pt.is_some() || gs.spec.figure_style.type_roles.axis_title_pt.is_some() {
        ui.add_space(gap);
        if studio_chip(
            ui,
            tokens,
            meta,
            &StudioChipSpec::new(
                "inspector.graph.axes.reset_font_sizes",
                tr(locale, "inspector.axes.reset_font_sizes"),
                tr(locale, "studio.tip.axis_tick_font_size"),
                96.0,
                ctx_in.enabled,
            )
            .with_command_id(Some("graph.setSpec")),
        ) {
            intents.push_engine(
                "graph.setSpec",
                json!({
                    "sheet_id": gs.id.as_str(),
                    "spec": { "figure_style": { "type_roles": { "tick_pt": null, "axis_title_pt": null } } }
                }),
            );
        }
    }
}
