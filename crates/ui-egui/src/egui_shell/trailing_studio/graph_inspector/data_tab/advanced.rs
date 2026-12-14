//! Collapsible `Advanced` section of the Graph Inspector `Data` tab.

use curvebook_doc::{DiagnosticPlotKind, GraphKind, GraphSheet, GraphicalDataObject, ReplicateLineMode, SeriesSpec};
use curvebook_math::SafeClamp;
use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::ui_kit::{TickSliderSpec, TickSliderStop, tick_slider};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, UiIntent, widgets};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::super::helpers::{
    StudioCtx, StudioEditCtx, StudioSegmentedOption, StudioSeriesTarget, StudioSpinnerKind, StudioSpinnerRowSpec, StudioSwitchPatchSpec,
    studio_section_header, studio_segmented_patch_row, studio_series_spinner_row, studio_switch_patch_row,
};
use super::super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::super::{advanced_mv_heatmap, push_per_series_patches};
use super::palette::render_advanced_palette_and_cvd;
use super::{
    SeriesTarget, current_series_marker, extract_series_alpha_byte, push_existing_error_bar_patch, push_series_field, restore_or_build_display_gdo,
    restore_or_default_marker, series_matches_display, series_supports_markers, uniform_by,
};

pub(super) fn render_data_advanced_section(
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
    let group_gap = tokens.metrics.space_md;
    let sel_idx = state.graph_series_index;
    let apply_all = state.graph_inspector.apply_all_series && gs.spec.series.len() > 1;
    let is_heatmap = gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let is_mv = gs.spec.kind == GraphKind::MultipleVariables;

    if is_heatmap {
        advanced_mv_heatmap::render_heatmap_advanced(ui, app, gs, state, ctx_in, meta, intents);
        return;
    }
    if is_mv {
        advanced_mv_heatmap::render_mv_advanced(ui, app, gs, state, ctx_in, meta, intents);
        ui.add_space(group_gap);
        render_advanced_palette_and_cvd(ui, gs, state, ctx_in, meta, intents);
        return;
    }

    if let Some(series) = gs.spec.series.get(sel_idx) {
        let targets: &[SeriesSpec] = if apply_all { &gs.spec.series } else { std::slice::from_ref(series) };

        // Opacity (`V7.4` tick slider with labelled stops, visible value, arrow keys, click-to-tick).
        widgets::dim_name(ui, tr(locale, "fg.opacity"));
        ui.add_space(gap);
        let cur_alpha_pct = uniform_by(targets, |s| ((f64::from(extract_series_alpha_byte(&s.gdo)) / 255.0) * 100.0).round() as u8)
            .unwrap_or_else(|| ((f64::from(extract_series_alpha_byte(&series.gdo)) / 255.0) * 100.0).round() as u8);
        let val_text = format!("{cur_alpha_pct}%");
        let opacity_stops = [
            TickSliderStop { value: 25.0, label: "25%", widget_id: Some("inspector.graph.alpha.25") },
            TickSliderStop { value: 50.0, label: "50%", widget_id: Some("inspector.graph.alpha.50") },
            TickSliderStop { value: 75.0, label: "75%", widget_id: Some("inspector.graph.alpha.75") },
            TickSliderStop { value: 100.0, label: "100%", widget_id: Some("inspector.graph.alpha.100") },
        ];
        if let Some(next_pct) = tick_slider(
            ui,
            tokens,
            meta,
            &TickSliderSpec {
                widget_id: "inspector.graph.alpha_slider",
                label: tr(locale, "fg.opacity"),
                value: f64::from(cur_alpha_pct),
                min: 0.0,
                max: 100.0,
                step: 5.0,
                value_text: &val_text,
                ticks: &opacity_stops,
                width: None,
                compact: false,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
                tooltip: Some(tr(locale, "studio.tip.series_opacity")),
                z_layer: ZLayer::Workspace,
            },
        ) {
            let alpha_u8 = ((next_pct / 100.0) * 255.0).round().clamp_or_lo(0.0, 255.0) as u8;
            push_series_field(gs, sel_idx, apply_all, "alpha", json!(alpha_u8), intents);
        }

        render_show_symbols_and_display_controls(ui, SeriesTarget { gs, series, targets, sel_idx, apply_all }, state, ctx_in, meta, intents);

        // Connecting Line Mode (Summary center vs Individual trajectories)
        if targets.iter().any(|s| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. })) {
            let uniform_rl = uniform_by(targets, |s| match s.gdo {
                GraphicalDataObject::ScatterAndLine { replicate_lines, .. } => Some(replicate_lines),
                _ => None,
            })
            .flatten();
            ui.add_space(group_gap);
            widgets::dim_name(ui, tr(locale, "inspector.graph.connecting_line_mode"));
            ui.add_space(gap);
            let rl_modes = [
                StudioSegmentedOption::new(
                    "inspector.graph.replicate_lines.summary_center",
                    tr(locale, "inspector.graph.replicate_lines.summary_center"),
                    ReplicateLineMode::SummaryCenter,
                ),
                StudioSegmentedOption::new(
                    "inspector.graph.replicate_lines.individual_trajectories",
                    tr(locale, "inspector.graph.replicate_lines.individual"),
                    ReplicateLineMode::IndividualReplicateTrajectories,
                ),
            ];
            studio_segmented_patch_row(
                ui,
                &mut StudioCtx::new(tokens, meta),
                &rl_modes,
                uniform_rl,
                Some(tr(locale, "studio.tip.connect_replicates")),
                ctx_in.enabled,
                |rl| push_series_field(gs, sel_idx, apply_all, "replicate_lines", json!(rl), intents),
            );
        }

        // Bar Border Width
        let sample_bar_border = targets.iter().find_map(|s| match s.gdo {
            GraphicalDataObject::BarWithReplicates { border_width_pt, .. } | GraphicalDataObject::FloatingBar { border_width_pt, .. } => {
                Some(border_width_pt)
            }
            _ => None,
        });
        if let Some(border_width_pt) = sample_bar_border {
            ui.add_space(group_gap);
            studio_series_spinner_row(
                ui,
                &mut StudioEditCtx::new(app, tokens, meta, state, intents),
                StudioSeriesTarget { sheet_id: &gs.id, series_index: sel_idx, apply_all },
                &StudioSpinnerRowSpec {
                    widget_id: "inspector.graph.bar_border_width_pt",
                    label: tr(locale, "fg.bar_border"),
                    command_id: Some("graph.setSeries"),
                    field: "bar_border_width_pt",
                    value: border_width_pt,
                    min: 0.0,
                    max: 6.0,
                    step: 0.25,
                    enabled: ctx_in.enabled,
                    kind: StudioSpinnerKind::LengthPt { allow_unit_switch: true },
                },
                |st| &mut st.graph_inspector.bar_border_spinner,
                |_, w, intents| push_series_field(gs, sel_idx, apply_all, "border_width_pt", json!(w), intents),
            );
        }

        // Error Bar Stroke Width
        if let Some(eb) = series.y_error_bars.or_else(|| targets.iter().find_map(|s| s.y_error_bars)) {
            ui.add_space(group_gap);
            studio_series_spinner_row(
                ui,
                &mut StudioEditCtx::new(app, tokens, meta, state, intents),
                StudioSeriesTarget { sheet_id: &gs.id, series_index: sel_idx, apply_all },
                &StudioSpinnerRowSpec {
                    widget_id: "inspector.graph.error_bar_stroke_pt",
                    label: tr(locale, "fg.error_stroke"),
                    command_id: Some("graph.setSeries"),
                    field: "error_bar_stroke_pt",
                    value: eb.stroke_width_pt,
                    min: 0.25,
                    max: 6.0,
                    step: 0.25,
                    enabled: ctx_in.enabled,
                    kind: StudioSpinnerKind::LengthPt { allow_unit_switch: false },
                },
                |st| &mut st.graph_inspector.error_bar_stroke_spinner,
                |_, w, intents| push_existing_error_bar_patch(gs, sel_idx, apply_all, json!({ "stroke_width_pt": w }), intents),
            );
        }

        // Half-Violin + Points (Raincloud)
        if targets.iter().any(|s| matches!(s.gdo, GraphicalDataObject::Violin { .. })) {
            let all_half = targets
                .iter()
                .filter_map(|s| match s.gdo {
                    GraphicalDataObject::Violin { half_violin_with_points, .. } => Some(half_violin_with_points),
                    _ => None,
                })
                .all(|h| h);
            ui.add_space(group_gap);
            studio_switch_patch_row(
                ui,
                tokens,
                meta,
                &StudioSwitchPatchSpec::new(
                    "inspector.graph.half_violin_with_points",
                    tr(locale, "inspector.graph.half_violin_raincloud"),
                    all_half,
                    ctx_in.enabled,
                ),
                |next_half| {
                    if apply_all {
                        let patches: Vec<Value> = gs
                            .spec
                            .series
                            .iter()
                            .enumerate()
                            .filter_map(|(idx, s)| {
                                let mut next_gdo = s.gdo.clone();
                                if let GraphicalDataObject::Violin { half_violin_with_points, .. } = &mut next_gdo {
                                    *half_violin_with_points = next_half;
                                    Some(json!({ "series_index": idx, "gdo": next_gdo }))
                                } else {
                                    None
                                }
                            })
                            .collect();
                        push_per_series_patches(gs, patches, intents);
                    } else {
                        let mut next_gdo = series.gdo.clone();
                        if let GraphicalDataObject::Violin { half_violin_with_points, .. } = &mut next_gdo {
                            *half_violin_with_points = next_half;
                        }
                        push_series_field(gs, sel_idx, false, "gdo", json!(next_gdo), intents);
                    }
                },
            );
        }

        // Series Y Axis Binding (Left Y / Right Y2)
        ui.add_space(group_gap);
        studio_section_header(ui, tokens, tr(locale, "fg.series_y_axis"), None, true);
        let uniform_y2 = uniform_by(targets, |s| s.bind_to_right_y2);
        let axis_opts = [
            StudioSegmentedOption::new("inspector.graph.series_axis.left_y", tr(locale, "inspector.graph.axis.left_y"), false),
            StudioSegmentedOption::new("inspector.graph.series_axis.right_y2", tr(locale, "inspector.graph.axis.right_y2"), true),
        ];
        studio_segmented_patch_row(
            ui,
            &mut StudioCtx::new(tokens, meta),
            &axis_opts,
            uniform_y2,
            Some(tr(tokens.locale, "studio.tip.series_axis_bind")),
            ctx_in.enabled,
            |bind_y2| push_series_field(gs, sel_idx, apply_all, "bind_to_right_y2", json!(bind_y2), intents),
        );

        // Horizontal Nudge (X)
        ui.add_space(group_gap);
        studio_series_spinner_row(
            ui,
            &mut StudioEditCtx::new(app, tokens, meta, state, intents),
            StudioSeriesTarget { sheet_id: &gs.id, series_index: sel_idx, apply_all },
            &StudioSpinnerRowSpec {
                widget_id: "inspector.graph.series_offset_x",
                label: tr(locale, "inspector.graph.series_offset_x"),
                command_id: Some("graph.setSeries"),
                field: "series_offset_x",
                value: series.offset.x_data,
                min: -1000.0,
                max: 1000.0,
                step: 0.05,
                enabled: ctx_in.enabled,
                kind: StudioSpinnerKind::Numeric { decimals: 2 },
            },
            |st| &mut st.graph_inspector.series_offset_x_spinner,
            |_, x_val, intents| push_series_field(gs, sel_idx, apply_all, "offset", json!({ "x_data": x_val }), intents),
        );
    }

    // Forest Plot / Estimation Plot toggles
    if gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot) {
        ui.add_space(group_gap);
        studio_switch_patch_row(
            ui,
            tokens,
            meta,
            &StudioSwitchPatchSpec::new(
                "inspector.graph.forest_show_pooled_diamond",
                tr(locale, "inspector.graph.forest_pooled_diamond"),
                gs.spec.forest_show_pooled_diamond,
                ctx_in.enabled,
            ),
            |next| {
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "forest_show_pooled_diamond": next }));
            },
        );
    }
    ui.add_space(group_gap);
    render_advanced_palette_and_cvd(ui, gs, state, ctx_in, meta, intents);
}

fn render_show_symbols_and_display_controls(
    ui: &mut egui::Ui,
    target: SeriesTarget<'_>,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SeriesTarget { gs, series, targets, sel_idx, apply_all } = target;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let group_gap = tokens.metrics.space_md;

    if targets.iter().any(|s| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. } | GraphicalDataObject::BeforeAfterLines { .. })) {
        let show_symbols = targets.iter().all(|s| current_series_marker(s).is_some());
        ui.add_space(group_gap);
        studio_switch_patch_row(
            ui,
            tokens,
            meta,
            &StudioSwitchPatchSpec::new("inspector.graph.show_symbols", tr(locale, "inspector.graph.show_symbols"), show_symbols, ctx_in.enabled),
            |next_show| {
                if !next_show {
                    if apply_all {
                        for (idx, s) in gs.spec.series.iter().enumerate() {
                            if let Some(m) = current_series_marker(s) {
                                state.graph_inspector.saved_series_marker.insert((gs.id.clone(), idx), m);
                            }
                        }
                    } else if let Some(m) = current_series_marker(series) {
                        state.graph_inspector.saved_series_marker.insert((gs.id.clone(), sel_idx), m);
                    }
                    push_series_field(gs, sel_idx, apply_all, "marker", Value::Null, intents);
                } else if apply_all {
                    let cmds: Vec<(String, Value)> = gs
                        .spec
                        .series
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| series_supports_markers(s) && current_series_marker(s).is_none())
                        .map(|(idx, s)| {
                            let restored = restore_or_default_marker(&gs.id, idx, s, state);
                            (
                                String::from("graph.setSeries"),
                                json!({
                                    "sheet_id": gs.id.as_str(),
                                    "series_index": idx,
                                    "marker": restored,
                                }),
                            )
                        })
                        .collect();
                    if !cmds.is_empty() {
                        intents.push(UiIntent::EngineCommandGroup { commands: cmds });
                    }
                } else {
                    let restored = restore_or_default_marker(&gs.id, sel_idx, series, state);
                    push_series_field(gs, sel_idx, false, "marker", json!(restored), intents);
                }
            },
        );
    }

    if matches!(gs.spec.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped) {
        let all_scatter = targets.iter().all(|s| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. }));
        let all_bar = targets.iter().all(|s| matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. }));
        ui.add_space(group_gap);
        widgets::dim_name(ui, tr(locale, "inspector.graph.series_display"));
        ui.add_space(gap);
        let display_opts = [
            StudioSegmentedOption::new("inspector.graph.series_gdo.scatter_line", tr(locale, "inspector.graph.display.scatter_line"), false),
            StudioSegmentedOption::new("inspector.graph.series_gdo.bar_replicates", tr(locale, "inspector.graph.display.bar_replicates"), true),
        ];
        let cur_display = if all_scatter {
            Some(false)
        } else if all_bar {
            Some(true)
        } else {
            None
        };
        studio_segmented_patch_row(
            ui,
            &mut StudioCtx::new(tokens, meta),
            &display_opts,
            cur_display,
            Some(tr(locale, "studio.tip.switch_gdo")),
            ctx_in.enabled,
            |target_bar| {
                if apply_all {
                    let patches: Vec<Value> = gs
                        .spec
                        .series
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| !series_matches_display(s, target_bar))
                        .map(|(idx, s)| {
                            let next_gdo = restore_or_build_display_gdo(&gs.id, idx, s, target_bar, state);
                            json!({ "series_index": idx, "gdo": next_gdo })
                        })
                        .collect();
                    if !patches.is_empty() {
                        push_per_series_patches(gs, patches, intents);
                    }
                } else if !series_matches_display(series, target_bar) {
                    let next_gdo = restore_or_build_display_gdo(&gs.id, sel_idx, series, target_bar, state);
                    push_series_field(gs, sel_idx, false, "gdo", json!(next_gdo), intents);
                }
            },
        );
    }
}
