//! Collapsible `Advanced` section of the Graph Inspector `Data` tab, organized into titled
//! sub-groups with explicit spacing (`#1.3`, `I5.8`, `V4.3`).

use curvebook_doc::{DiagnosticPlotKind, GraphKind, GraphSheet, GraphicalDataObject, ReplicateLineMode, SeriesSpec};
use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, UiIntent};
use crate::i18n::tr;

use super::super::super::helpers::{
    StudioButtonSpec, StudioCtx, StudioEditCtx, StudioSegmentedOption, StudioSeriesTarget, StudioSpinnerKind, StudioSpinnerRowSpec,
    StudioSwitchPatchSpec, studio_field_label, studio_section_header_with_tooltip, studio_segmented_patch_row, studio_series_spinner_row,
    studio_sized_button, studio_switch_patch_row, studio_two_col_row,
};
use super::super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::super::{advanced_mv_heatmap, push_per_series_patches};
use super::palette::render_cvd_preview_section;
use super::{
    SeriesTarget, current_series_marker, push_existing_error_bar_patch, push_existing_series_field, push_series_field,
    restore_or_default_marker_patch, series_supports_markers, uniform_by,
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
    let sel_idx = state.graph_series_index;
    let apply_all = state.graph_inspector.apply_all_series && gs.spec.series.len() > 1;
    let is_heatmap = gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let is_mv = gs.spec.kind == GraphKind::MultipleVariables;

    if is_heatmap {
        advanced_mv_heatmap::render_heatmap_advanced(ui, app, gs, state, ctx_in, meta, intents);
        render_cvd_preview_section(ui, app, gs, state, ctx_in, meta, intents);
        return;
    }
    if is_mv {
        advanced_mv_heatmap::render_mv_advanced(ui, app, gs, state, ctx_in, meta, intents);
        render_cvd_preview_section(ui, app, gs, state, ctx_in, meta, intents);
        return;
    }

    let mut has_violin_raincloud = false;
    let mut has_box_whisker = false;
    if let Some(series) = gs.spec.series.get(sel_idx) {
        let targets: &[SeriesSpec] = if apply_all { &gs.spec.series } else { std::slice::from_ref(series) };
        let target = SeriesTarget { gs, series, targets, sel_idx, apply_all };
        has_violin_raincloud = targets.iter().any(|s| matches!(s.gdo, GraphicalDataObject::Violin { .. }));
        has_box_whisker = targets.iter().any(|s| matches!(s.gdo, GraphicalDataObject::BoxAndWhisker { .. }));

        // Group 0: Bulk dataset subset formatting & override resets (`R38.41`).
        super::subset_overrides::render_subset_picker_and_override_resets(ui, gs, state, ctx_in, meta, intents);

        // Group 1: Lines & Strokes (Show symbols, Connecting Line Mode, Bar Border, Error Bar Stroke).
        render_lines_and_strokes_group(ui, app, target, state, ctx_in, meta, intents);

        // Group 2: Axis & Position (Y Axis binding, Horizontal Nudge).
        render_axis_and_position_group(ui, app, target, state, ctx_in, meta, intents);
    }

    // Group 3: Plot Overrides (Show excluded points, Half-violin raincloud, Forest pooled diamond).
    let is_forest = gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    studio_section_header_with_tooltip(
        ui,
        tokens,
        tr(locale, "inspector.graph.adv.plot_overrides"),
        None,
        true,
        tr(locale, "tooltip.studio.data.plot_overrides"),
    );
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.graph.show_excluded_points",
            tr(locale, "inspector.graph.show_excluded_points"),
            !gs.spec.hide_excluded_points,
            ctx_in.enabled,
        )
        .with_tooltip(tr(locale, "inspector.graph.show_excluded_points.tooltip")),
        |next_show| {
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "hide_excluded_points": !next_show } }));
        },
    );
    if has_violin_raincloud || has_box_whisker || is_forest {
        if has_box_whisker && let Some(series) = gs.spec.series.get(sel_idx) {
            let targets: &[SeriesSpec] = if apply_all { &gs.spec.series } else { std::slice::from_ref(series) };
            let all_points = targets
                .iter()
                .filter_map(|s| match s.gdo {
                    GraphicalDataObject::BoxAndWhisker { show_all_points, .. } => Some(show_all_points),
                    _ => None,
                })
                .all(|v| v);
            studio_switch_patch_row(
                ui,
                tokens,
                meta,
                &StudioSwitchPatchSpec::new(
                    "inspector.graph.box_show_all_points",
                    tr(locale, "inspector.graph.show_all_points"),
                    all_points,
                    ctx_in.enabled,
                )
                .with_tooltip(tr(locale, "tooltip.studio.data.box_show_all_points")),
                |next_show| {
                    if apply_all {
                        let patches: Vec<Value> = gs
                            .spec
                            .series
                            .iter()
                            .enumerate()
                            .filter_map(|(idx, s)| {
                                let mut next_gdo = s.gdo.clone();
                                if let GraphicalDataObject::BoxAndWhisker { show_all_points, .. } = &mut next_gdo {
                                    *show_all_points = next_show;
                                    Some(json!({ "series_index": idx, "gdo": next_gdo }))
                                } else {
                                    None
                                }
                            })
                            .collect();
                        push_per_series_patches(gs, patches, intents);
                    } else {
                        let mut next_gdo = series.gdo.clone();
                        if let GraphicalDataObject::BoxAndWhisker { show_all_points, .. } = &mut next_gdo {
                            *show_all_points = next_show;
                        }
                        push_series_field(gs, sel_idx, false, "gdo", json!(next_gdo), intents);
                    }
                },
            );
        }
        if has_violin_raincloud && let Some(series) = gs.spec.series.get(sel_idx) {
            let targets: &[SeriesSpec] = if apply_all { &gs.spec.series } else { std::slice::from_ref(series) };
            let all_half = targets
                .iter()
                .filter_map(|s| match s.gdo {
                    GraphicalDataObject::Violin { half_violin_with_points, .. } => Some(half_violin_with_points),
                    _ => None,
                })
                .all(|h| h);
            studio_switch_patch_row(
                ui,
                tokens,
                meta,
                &StudioSwitchPatchSpec::new(
                    "inspector.graph.half_violin_with_points",
                    tr(locale, "inspector.graph.half_violin_raincloud"),
                    all_half,
                    ctx_in.enabled,
                )
                .with_tooltip(tr(locale, "tooltip.studio.data.half_violin")),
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
            if !all_half {
                let all_full_pts = targets
                    .iter()
                    .filter(|s| matches!(s.gdo, GraphicalDataObject::Violin { half_violin_with_points: false, .. }))
                    .all(|s| s.violin_show_all_points);
                studio_switch_patch_row(
                    ui,
                    tokens,
                    meta,
                    &StudioSwitchPatchSpec::new(
                        "inspector.graph.violin_show_all_points",
                        tr(locale, "inspector.graph.show_all_points"),
                        all_full_pts,
                        ctx_in.enabled,
                    )
                    .with_tooltip(tr(locale, "tooltip.studio.data.violin_show_all_points")),
                    |next_show| {
                        push_existing_series_field(
                            gs,
                            sel_idx,
                            apply_all,
                            "violin_show_all_points",
                            json!(next_show),
                            |s| matches!(s.gdo, GraphicalDataObject::Violin { half_violin_with_points: false, .. }),
                            intents,
                        );
                    },
                );
            }
        }
        if is_forest {
            studio_switch_patch_row(
                ui,
                tokens,
                meta,
                &StudioSwitchPatchSpec::new(
                    "inspector.graph.forest_show_pooled_diamond",
                    tr(locale, "inspector.graph.forest_pooled_diamond"),
                    gs.spec.forest_show_pooled_diamond,
                    ctx_in.enabled,
                )
                .with_tooltip(tr(locale, "tooltip.studio.data.forest_diamond")),
                |next| {
                    intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "forest_show_pooled_diamond": next }));
                },
            );
            let is_contrast_forest = app
                .document()
                .result_sheet(&gs.spec.primary_source_sheet_id)
                .is_some_and(|r| r.tabs.iter().any(|t| t.kind == curvebook_doc::ResultTabKind::MultipleComparisons && !t.rows.is_empty()));
            studio_switch_patch_row(
                ui,
                tokens,
                meta,
                &StudioSwitchPatchSpec::new(
                    "inspector.graph.forest_significant_only",
                    tr(locale, "inspector.graph.forest_significant_only"),
                    gs.spec.forest_significant_only,
                    ctx_in.enabled && is_contrast_forest,
                )
                .with_tooltip(if is_contrast_forest {
                    tr(locale, "tooltip.studio.data.forest_significant_only")
                } else {
                    "Applies only to forest plots linked to a multiple-comparisons contrast family."
                }),
                |next| {
                    intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "forest_significant_only": next }));
                },
            );
        }
    }

    // Group 4: Color Vision Preview (synced directly to live canvas preview filter).
    render_cvd_preview_section(ui, app, gs, state, ctx_in, meta, intents);
}

fn render_lines_and_strokes_group(
    ui: &mut egui::Ui,
    app: &UiApp,
    target: SeriesTarget<'_>,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SeriesTarget { gs, series, targets, sel_idx, apply_all } = target;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;

    let has_show_symbols =
        targets.iter().any(|s| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. } | GraphicalDataObject::BeforeAfterLines { .. }));
    let has_connecting_mode = targets.iter().any(|s| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. }));
    let sample_bar_border = targets.iter().find_map(|s| match s.gdo {
        GraphicalDataObject::BarWithReplicates { border_width_pt, .. } | GraphicalDataObject::FloatingBar { border_width_pt, .. } => {
            Some(border_width_pt)
        }
        _ => None,
    });
    let sample_eb = series.y_error_bars.or_else(|| targets.iter().find_map(|s| s.y_error_bars));

    if !has_show_symbols && !has_connecting_mode && sample_bar_border.is_none() && sample_eb.is_none() {
        return;
    }

    studio_section_header_with_tooltip(
        ui,
        tokens,
        tr(locale, "inspector.graph.adv.lines_strokes"),
        None,
        true,
        tr(locale, "tooltip.studio.data.lines_strokes"),
    );

    if has_show_symbols {
        render_show_symbols_switch(ui, target, state, ctx_in, meta, intents);
    }

    if has_connecting_mode {
        let uniform_rl = uniform_by(targets, |s| match s.gdo {
            GraphicalDataObject::ScatterAndLine { replicate_lines, .. } => Some(replicate_lines),
            _ => None,
        })
        .flatten();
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
        ui.vertical(|col| {
            col.spacing_mut().item_spacing.y = tokens.metrics.space_xxs;
            studio_field_label(col, tokens, tr(locale, "inspector.graph.connecting_line_mode"), ctx_in.enabled);
            studio_segmented_patch_row(
                col,
                &mut StudioCtx::new(tokens, meta),
                &rl_modes,
                uniform_rl,
                (Some(tr(locale, "studio.tip.connect_replicates")), None),
                ctx_in.enabled,
                |rl| push_series_field(gs, sel_idx, apply_all, "replicate_lines", json!(rl), intents),
            );
        });

        let uniform_spread = uniform_by(targets, |s| s.replicate_spread);
        let spread_modes = [
            StudioSegmentedOption::new(
                "inspector.graph.replicate_spread.aligned",
                tr(locale, "inspector.graph.replicate_spread.aligned"),
                curvebook_doc::ReplicateOverlayStyle::AlignedColumn,
            ),
            StudioSegmentedOption::new(
                "inspector.graph.replicate_spread.beeswarm",
                tr(locale, "inspector.graph.replicate_spread.beeswarm"),
                curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm,
            ),
            StudioSegmentedOption::new(
                "inspector.graph.replicate_spread.jitter",
                tr(locale, "inspector.graph.replicate_spread.jitter"),
                curvebook_doc::ReplicateOverlayStyle::DeterministicJitter,
            ),
        ];
        ui.vertical(|col| {
            col.spacing_mut().item_spacing.y = tokens.metrics.space_xxs;
            studio_field_label(col, tokens, tr(locale, "inspector.graph.replicate_spread"), ctx_in.enabled);
            studio_segmented_patch_row(
                col,
                &mut StudioCtx::new(tokens, meta),
                &spread_modes,
                uniform_spread,
                (Some(tr(locale, "studio.tip.replicate_spread")), None),
                ctx_in.enabled,
                |rs| push_series_field(gs, sel_idx, apply_all, "replicate_spread", json!(rs), intents),
            );
        });
    }

    if let Some(border_width_pt) = sample_bar_border {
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
            None,
            |st| &mut st.graph_inspector.bar_border_spinner,
            |_, w, intents| push_series_field(gs, sel_idx, apply_all, "border_width_pt", json!(w), intents),
        );
    }

    if let Some(eb) = sample_eb {
        studio_series_spinner_row(
            ui,
            &mut StudioEditCtx::new(app, tokens, meta, state, intents),
            StudioSeriesTarget { sheet_id: &gs.id, series_index: sel_idx, apply_all },
            &StudioSpinnerRowSpec {
                widget_id: "inspector.graph.error_bar_stroke_pt",
                label: tr(locale, "fg.error_stroke"),
                command_id: Some("graph.setSeries"),
                field: "error_bar_stroke_pt",
                value: super::resolved_error_bar_stroke_pt(app.document(), gs, &eb),
                min: 0.25,
                max: 6.0,
                step: 0.25,
                enabled: ctx_in.enabled,
                kind: StudioSpinnerKind::LengthPt { allow_unit_switch: false },
            },
            None,
            |st| &mut st.graph_inspector.error_bar_stroke_spinner,
            |_, w, intents| push_existing_error_bar_patch(gs, sel_idx, apply_all, json!({ "stroke_width_pt": w }), intents),
        );
    }
}

fn render_axis_and_position_group(
    ui: &mut egui::Ui,
    app: &UiApp,
    target: SeriesTarget<'_>,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SeriesTarget { gs, series, targets, sel_idx, apply_all } = target;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;

    studio_section_header_with_tooltip(
        ui,
        tokens,
        tr(locale, "inspector.graph.adv.axis_position"),
        None,
        true,
        tr(locale, "tooltip.studio.data.axis_position"),
    );

    let uniform_y2 = uniform_by(targets, |s| s.bind_to_right_y2);
    let axis_opts = [
        StudioSegmentedOption::new("inspector.graph.series_axis.left_y", tr(locale, "inspector.graph.axis.left_y"), false),
        StudioSegmentedOption::new("inspector.graph.series_axis.right_y2", tr(locale, "inspector.graph.axis.right_y2"), true),
    ];
    let axis_tip = tr(locale, "studio.tip.series_axis_bind");
    studio_two_col_row(ui, tokens, tr(locale, "inspector.graph.adv.y_axis"), ctx_in.enabled, |right_ui, _| {
        studio_segmented_patch_row(
            right_ui,
            &mut StudioCtx::new(tokens, meta),
            &axis_opts,
            uniform_y2,
            (Some(axis_tip), None),
            ctx_in.enabled,
            |bind_y2| {
                push_series_field(gs, sel_idx, apply_all, "bind_to_right_y2", json!(bind_y2), intents);
            },
        );
    });

    if gs.spec.kind == GraphKind::Xy {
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
            None,
            |st| &mut st.graph_inspector.series_offset_x_spinner,
            |_, x_val, intents| push_series_field(gs, sel_idx, apply_all, "offset", json!({ "x_data": x_val }), intents),
        );
    }

    if gs.spec.series.len() > 1 {
        render_series_reorder_row(ui, gs, state, ctx_in, meta, intents);
    }
}

fn render_series_reorder_row(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let sel_idx = state.graph_series_index;
    let count = gs.spec.series.len();
    let apply_all = state.graph_inspector.apply_all_series && count > 1;
    let can_up = ctx_in.enabled && !apply_all && sel_idx > 0;
    let can_down = ctx_in.enabled && !apply_all && sel_idx + 1 < count;
    let up_reason = if !ctx_in.enabled {
        None
    } else if apply_all {
        Some(tr(locale, "inspector.graph.series.reorder_disabled_all"))
    } else if sel_idx == 0 {
        Some(tr(locale, "inspector.graph.series.reorder_disabled_first"))
    } else {
        None
    };
    let down_reason = if !ctx_in.enabled {
        None
    } else if apply_all {
        Some(tr(locale, "inspector.graph.series.reorder_disabled_all"))
    } else if sel_idx + 1 >= count {
        Some(tr(locale, "inspector.graph.series.reorder_disabled_last"))
    } else {
        None
    };
    let cell_w = ((ui.available_width() - gap) * 0.5).max(72.0);
    let mut swap_target: Option<usize> = None;
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = gap;
        if studio_sized_button(
            row,
            tokens,
            meta,
            cell_w,
            &StudioButtonSpec::new(
                "inspector.graph.series_reorder.up",
                tr(locale, "inspector.graph.series.move_up"),
                tr(locale, "inspector.graph.series.move_up.tooltip"),
                can_up,
            )
            .with_command_id(Some("graph.setSpec"))
            .with_disabled_reason(up_reason),
        ) {
            swap_target = Some(sel_idx.saturating_sub(1));
        }
        if studio_sized_button(
            row,
            tokens,
            meta,
            cell_w,
            &StudioButtonSpec::new(
                "inspector.graph.series_reorder.down",
                tr(locale, "inspector.graph.series.move_down"),
                tr(locale, "inspector.graph.series.move_down.tooltip"),
                can_down,
            )
            .with_command_id(Some("graph.setSpec"))
            .with_disabled_reason(down_reason),
        ) {
            swap_target = Some(sel_idx + 1);
        }
    });
    if let Some(target_idx) = swap_target
        && sel_idx < count
        && target_idx < count
        && sel_idx != target_idx
    {
        let mut next_series = gs.spec.series.clone();
        next_series.swap(sel_idx, target_idx);
        state.graph_series_index = target_idx;
        state.graph_inspector.active_popup = None;
        state.graph_inspector.reset_series_spinners();
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "series": next_series } }));
    }
}

fn render_show_symbols_switch(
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
    let show_symbols = targets.iter().all(|s| current_series_marker(s).is_some());
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new("inspector.graph.show_symbols", tr(locale, "inspector.graph.show_symbols"), show_symbols, ctx_in.enabled)
            .with_tooltip(tr(locale, "tooltip.studio.data.show_symbols")),
        |next_show| {
            if !next_show {
                if apply_all {
                    for (idx, s) in gs.spec.series.iter().enumerate() {
                        if let Some(m) = current_series_marker(s) {
                            state.graph_inspector.saved_series_marker.insert((gs.id.clone(), idx), (m, s.style_overrides));
                        }
                    }
                } else if let Some(m) = current_series_marker(series) {
                    state.graph_inspector.saved_series_marker.insert((gs.id.clone(), sel_idx), (m, series.style_overrides));
                }
                push_series_field(gs, sel_idx, apply_all, "marker", Value::Null, intents);
            } else if apply_all {
                let mut cmds: Vec<(String, Value)> = Vec::new();
                for (idx, s) in gs.spec.series.iter().enumerate() {
                    if series_supports_markers(s) && current_series_marker(s).is_none() {
                        push_restore_marker_cmds(&mut cmds, gs, idx, s, state);
                    }
                }
                if !cmds.is_empty() {
                    intents.push(UiIntent::EngineCommandGroup { commands: cmds });
                }
            } else {
                let mut cmds: Vec<(String, Value)> = Vec::new();
                push_restore_marker_cmds(&mut cmds, gs, sel_idx, series, state);
                intents.push(UiIntent::EngineCommandGroup { commands: cmds });
            }
        },
    );
}

/// Restore or initialize a hidden series marker without pinning `overrides.marker_shape` for
/// default shapes (`CB-1817`), while honoring `CB-1809` (partial marker patches without `shape`
/// never resurrect hidden markers, so an explicit `{}` creation step precedes non-shape patches).
fn push_restore_marker_cmds(cmds: &mut Vec<(String, Value)>, gs: &GraphSheet, idx: usize, series: &SeriesSpec, state: &TrailingStudioEguiState) {
    let restored = restore_or_default_marker_patch(&gs.id, idx, series, state);
    let creates_directly = restored.get("shape").is_some() || restored.as_object().is_some_and(serde_json::Map::is_empty);
    if !creates_directly {
        cmds.push((String::from("graph.setSeries"), json!({ "sheet_id": gs.id.as_str(), "series_index": idx, "marker": {} })));
    }
    cmds.push((String::from("graph.setSeries"), json!({ "sheet_id": gs.id.as_str(), "series_index": idx, "marker": restored })));
}
