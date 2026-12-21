//! Additional custom ticks, gridlines, and reference thresholds / shaded zones in the Axes tab.

use curvebook_doc::{AdditionalTick, AxisThreshold};
use curvebook_palette::{LineDashStyle, Rgba8};
use egui::{Id, Vec2};

use crate::UiApp;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectMeta, widgets};
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{format_localized_draft_f64, tr};

use super::super::super::helpers::{
    StudioButtonSpec, StudioTextInputSpec, record_studio_error_label, studio_full_button, studio_subheader_with_tooltip, studio_text_input,
};
use super::super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::{AxisEditBatch, AxisTarget};

pub(super) fn render_additional_ticks_and_thresholds(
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
    studio_subheader_with_tooltip(
        ui,
        tokens,
        &format!(
            "{} ({} / {})",
            tr(locale, "inspector.axes.additional_ticks_gridlines"),
            axis_snapshot.additional_ticks.len(),
            axis_snapshot.thresholds.len()
        ),
        tr(locale, "tooltip.studio.axes.additional_ticks"),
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
            None,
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
            None,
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
            None,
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
