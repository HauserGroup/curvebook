//! Specialized Heatmap (color mapping, labels, borders) and Multivariate (plot mode,
//! axis variables, color/size channels, categorical level ordering, overlays, color clamp)
//! controls rendered inside the Graph Inspector's collapsible `Advanced` section (`R10.40`).

use curvebook_doc::{
    ColorChannelMapping, GraphSheet, GraphicalDataObject, HeatmapColumnLabelAngle, HeatmapColumnLabelMode, HeatmapRowLabelMode, LevelOrderKind,
    LevelOrderSpec, MultivariateGraphEncoding, MultivariatePlotMode, ProjectDocument, SizeChannelMapping, TableArchetype, VariableRole,
    WhiskerMethod,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{ColorRamp, ColormapId, simulate_cvd};
use egui::{CornerRadius, Id, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::ui_kit::{SegmentedOption, SwitchRowSpec, TooltipMode, segmented_control, switch_row};
use crate::egui_shell::unit_spinners::ScrubUnitFieldConfig;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, rgba8_to_color32, widgets};
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{LocalePreset, tr};
use crate::inspect::ZLayer;

use super::super::helpers::{
    StudioChipSpec, StudioSpinnerOutcome, StudioTextInputSpec, format_localized_draft_f64, record_studio_error_label, studio_chip,
    studio_numeric_spinner, studio_text_input,
};
use super::super::{PendingStudioEditOp, TrailingStudioContext, TrailingStudioEguiState};
use super::InspectorMvOorPolicy;

fn colormap_label(locale: &str, cmap: ColormapId) -> &'static str {
    match cmap {
        ColormapId::Viridis => "Viridis",
        ColormapId::Cividis => tr(locale, "inspector.colormap.cividis_cvd"),
        ColormapId::Plasma => "Plasma",
        ColormapId::Batlow => "Batlow",
        ColormapId::Lipari => "Lipari",
        ColormapId::DivergingBlueRed => tr(locale, "inspector.colormap.diverging_blue_red"),
        ColormapId::Bam => "Bam",
        ColormapId::Berlin => "Berlin",
        ColormapId::PuOr => "PuOr",
        ColormapId::Grayscale => tr(locale, "inspector.cvd.grayscale"),
    }
}

fn current_heatmap_ramp(gs: &GraphSheet) -> (ColorRamp, Option<(f64, f64)>) {
    if let Some(enc) = &gs.spec.multivariate
        && let ColorChannelMapping::Continuous { ramp, domain_clamp, .. } = &enc.color
    {
        return (ramp.clone(), *domain_clamp);
    }
    (ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, None)
}

fn reverse_color_ramp(ramp: &ColorRamp) -> ColorRamp {
    match ramp {
        ColorRamp::Named { id, reversed } => ColorRamp::Named { id: *id, reversed: !*reversed },
        ColorRamp::Custom { stops } => {
            let mut reversed_stops: Vec<curvebook_palette::ColorStop> = stops
                .iter()
                .rev()
                .map(|s| curvebook_palette::ColorStop { position: (1.0 - s.position).clamp_or_lo(0.0, 1.0), color: s.color })
                .collect();
            if reversed_stops.len() < 2 {
                reversed_stops = stops.clone();
            }
            ColorRamp::Custom { stops: reversed_stops }
        }
    }
}

fn build_heatmap_encoding(gs: &GraphSheet, ramp: ColorRamp, clamp: Option<(f64, f64)>) -> MultivariateGraphEncoding {
    let mut enc = gs.spec.multivariate.clone().unwrap_or_else(|| MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 0,
        color: ColorChannelMapping::Constant(gs.spec.palette.color_at(0)),
        size: SizeChannelMapping::Constant { radius_pt: 5.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let col = match enc.color {
        ColorChannelMapping::Continuous { column, .. } | ColorChannelMapping::Categorical { column, .. } => column,
        ColorChannelMapping::Constant(_) => enc.y_column,
    };
    enc.color = ColorChannelMapping::Continuous { column: col, ramp, domain_clamp: clamp };
    enc
}

fn parse_range_pair(min_raw: &str, max_raw: &str, label_prefix: &str, preset: &LocalePreset) -> Result<Option<(f64, f64)>, String> {
    let lo_s = min_raw.trim();
    let hi_s = max_raw.trim();
    if lo_s.is_empty() && hi_s.is_empty() {
        return Ok(None);
    }
    if lo_s.is_empty() || hi_s.is_empty() {
        return Err(format!("Enter both {label_prefix} Min and Max, or leave both empty for Auto"));
    }
    let Some(lo) = parse_localized_number_input(lo_s, preset).filter(|v| v.is_finite()) else {
        return Err(format!("Invalid {label_prefix} Min `{lo_s}`"));
    };
    let Some(hi) = parse_localized_number_input(hi_s, preset).filter(|v| v.is_finite()) else {
        return Err(format!("Invalid {label_prefix} Max `{hi_s}`"));
    };
    if lo >= hi {
        return Err(format!("{label_prefix} Min ({lo}) must be strictly less than Max ({hi})"));
    }
    Ok(Some((lo, hi)))
}

pub(super) fn render_heatmap_advanced(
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
    let (cur_ramp, cur_clamp) = current_heatmap_ramp(gs);
    let cur_named_cmap = match &cur_ramp {
        ColorRamp::Named { id, .. } => Some(*id),
        ColorRamp::Custom { .. } => None,
    };
    let cur_rev = match &cur_ramp {
        ColorRamp::Named { reversed, .. } => *reversed,
        ColorRamp::Custom { .. } => false,
    };

    let sync_key = (gs.id.clone(), app.mutation_seq());
    let min_id = Id::unique(("inspector_hm_min", gs.id.as_str()));
    let max_id = Id::unique(("inspector_hm_max", gs.id.as_str()));
    let inputs_focused = ui.ctx().memory(|m| m.has_focus(min_id) || m.has_focus(max_id));
    let sheet_changed = state.graph_inspector.heatmap_synced_key.as_ref().is_none_or(|(sid, _)| sid != &gs.id);
    if sheet_changed {
        state.graph_inspector.heatmap_range_error = None;
    }
    if sheet_changed
        || (state.graph_inspector.heatmap_synced_key.as_ref() != Some(&sync_key)
            && !inputs_focused
            && state.graph_inspector.heatmap_range_error.is_none())
    {
        state.graph_inspector.heatmap_synced_key = Some(sync_key);
        state.graph_inspector.heatmap_auto_range = cur_clamp.is_none();
        if let Some((lo, hi)) = cur_clamp {
            state.graph_inspector.heatmap_min_draft = format_localized_draft_f64(lo, &app.locale_preset);
            state.graph_inspector.heatmap_max_draft = format_localized_draft_f64(hi, &app.locale_preset);
        } else {
            state.graph_inspector.heatmap_min_draft = format_localized_draft_f64(-1.0, &app.locale_preset);
            state.graph_inspector.heatmap_max_draft = format_localized_draft_f64(1.0, &app.locale_preset);
        }
    }

    widgets::subheader_name(ui, tr(locale, "inspector.heatmap.color_mapping"));
    for (group_key, group_cmaps) in [
        ("inspector.colormap.group_sequential", ColormapId::SEQUENTIAL.as_slice()),
        ("inspector.colormap.group_diverging", ColormapId::DIVERGING.as_slice()),
    ] {
        ui.label(egui::RichText::new(tr(locale, group_key)).size(tokens.metrics.font_ui_section_pt).color(tokens.text_muted));
        ui.horizontal_wrapped(|row| {
            row.spacing_mut().item_spacing = Vec2::splat(gap);
            for &cmap in group_cmaps {
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec {
                        label: colormap_label(locale, cmap),
                        tooltip: tr(locale, "studio.tip.heatmap_colormap"),
                        max_w: 148.0,
                        selected: cur_named_cmap == Some(cmap),
                        pick_one: true,
                        enabled: ctx_in.enabled,
                        border_override: None,
                        widget_id: &format!("inspector.graph.heatmap.cmap.{cmap:?}"),
                        role: "button",
                        command_id: Some("graph.setSpec"),
                        disabled_reason: None,
                    },
                ) {
                    let enc = build_heatmap_encoding(gs, ColorRamp::Named { id: cmap, reversed: cur_rev }, cur_clamp);
                    intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": enc }));
                }
            }
        });
        ui.add_space(gap);
    }

    ui.add_space(gap);
    let ramp_w = ui.available_width().max(80.0);
    let ramp_h = tokens.metrics.space_lg + tokens.metrics.space_xs;
    let (ramp_rect, _) = ui.allocate_exact_size(Vec2::new(ramp_w, ramp_h), Sense::hover());
    let n = 24usize;
    let sw = ramp_rect.width() / (n as f32);
    for i in 0..n {
        let t = (i as f64) / ((n - 1) as f64);
        let c = cur_ramp.sample(t);
        let preview_c = match state.graph_inspector.cvd_preview {
            Some(kind) => simulate_cvd(c, kind, 1.0),
            None => c,
        };
        let cell = Rect::from_min_size(Pos2::new(ramp_rect.left() + (i as f32) * sw, ramp_rect.top()), Vec2::new(sw + 0.5, ramp_rect.height()));
        ui.painter().rect_filled(cell, CornerRadius::ZERO, rgba8_to_color32(preview_c));
    }
    ui.painter().rect_stroke(
        ramp_rect,
        CornerRadius::same(tokens.metrics.radius_sm),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border),
        StrokeKind::Inside,
    );

    ui.add_space(gap);
    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.heatmap.reversed",
            label: tr(locale, "fg.heatmap.reverse"),
            checked: cur_rev,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            tooltip: None,
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: serde_json::Value::Bool(cur_rev),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        let enc = build_heatmap_encoding(gs, reverse_color_ramp(&cur_ramp), cur_clamp);
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": enc }));
    }

    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.heatmap.auto_range",
            label: tr(locale, "fg.heatmap.auto_bounds"),
            checked: state.graph_inspector.heatmap_auto_range,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            tooltip: None,
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: serde_json::Value::Bool(state.graph_inspector.heatmap_auto_range),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        state.graph_inspector.heatmap_auto_range = !state.graph_inspector.heatmap_auto_range;
        state.graph_inspector.heatmap_range_error = None;
        if state.graph_inspector.heatmap_auto_range {
            let enc = build_heatmap_encoding(gs, cur_ramp.clone(), None);
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": enc }));
        } else if let Ok(Some(pair)) =
            parse_range_pair(&state.graph_inspector.heatmap_min_draft, &state.graph_inspector.heatmap_max_draft, "Heatmap", &app.locale_preset)
        {
            let enc = build_heatmap_encoding(gs, cur_ramp.clone(), Some(pair));
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": enc }));
        }
    }

    if !state.graph_inspector.heatmap_auto_range {
        ui.add_space(gap);
        let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
        let mut commit_range = false;
        let mut validate_range = false;
        ui.horizontal_wrapped(|row| {
            row.spacing_mut().item_spacing = Vec2::splat(gap);
            row.label(format!("{}:", tr(locale, "axes.min")));
            let min_r = studio_text_input(
                row,
                tokens,
                meta,
                &mut state.graph_inspector.heatmap_min_draft,
                &StudioTextInputSpec {
                    id: min_id,
                    widget_id: "inspector.graph.heatmap.min",
                    label: tr(locale, "inspector.heatmap.min"),
                    hint: tr(locale, "axes.min"),
                    width: 68.0,
                    enabled: ctx_in.enabled,
                },
            );
            row.label(format!("{}:", tr(locale, "axes.max")));
            let max_r = studio_text_input(
                row,
                tokens,
                meta,
                &mut state.graph_inspector.heatmap_max_draft,
                &StudioTextInputSpec {
                    id: max_id,
                    widget_id: "inspector.graph.heatmap.max",
                    label: tr(locale, "inspector.heatmap.max"),
                    hint: tr(locale, "axes.max"),
                    width: 68.0,
                    enabled: ctx_in.enabled,
                },
            );
            if min_r.changed() || max_r.changed() {
                validate_range = true;
            }
            if min_r.lost_focus() || max_r.lost_focus() || (enter_pressed && (min_r.has_focus() || max_r.has_focus())) {
                validate_range = true;
                commit_range = true;
            }
        });
        if validate_range {
            match parse_range_pair(&state.graph_inspector.heatmap_min_draft, &state.graph_inspector.heatmap_max_draft, "Heatmap", &app.locale_preset)
            {
                Ok(next_clamp) => {
                    state.graph_inspector.heatmap_range_error = None;
                    if commit_range && next_clamp != cur_clamp {
                        let enc = build_heatmap_encoding(gs, cur_ramp.clone(), next_clamp);
                        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": enc }));
                    }
                }
                Err(err) => {
                    state.graph_inspector.heatmap_range_error = Some(err);
                }
            }
        }
        if let Some(err) = state.graph_inspector.heatmap_range_error.clone() {
            record_studio_error_label(ui, tokens, meta, "inspector.graph.heatmap.range_error", &err);
        }
    }

    // Heatmap Labels & Borders
    ui.add_space(tokens.metrics.space_sm);
    widgets::subheader_name(ui, tr(locale, "inspector.heatmap.labels_borders"));
    let raw_hm_labels = gs.spec.heatmap_labels;
    let mut hm_labels = state.overlay_heatmap_labels(&gs.id, raw_hm_labels);
    let mut hm_labels_dirty = false;
    let mut hm_x_axis_angle: Option<f64> = None;
    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.heatmap.annotate_cells",
            label: tr(locale, "fg.heatmap.annotate_cells"),
            checked: hm_labels.annotate_cells,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            tooltip: None,
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: serde_json::Value::Bool(hm_labels.annotate_cells),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        hm_labels.annotate_cells = !hm_labels.annotate_cells;
        hm_labels_dirty = true;
    }

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "r13.heatmap.row_labels"));
    let row_modes = [
        ("inspector.graph.heatmap.row_labels.titles", tr(locale, "r13.heatmap.row_titles"), HeatmapRowLabelMode::RowTitles),
        ("inspector.graph.heatmap.row_labels.numbers", tr(locale, "r13.heatmap.row_numbers"), HeatmapRowLabelMode::RowNumbers),
        ("inspector.graph.heatmap.row_labels.none", tr(locale, "r13.common.none"), HeatmapRowLabelMode::None),
    ];
    let row_opts: Vec<SegmentedOption<'_>> = row_modes
        .iter()
        .map(|&(wid, lbl, _)| SegmentedOption { widget_id: wid, label: lbl, tooltip: Some(tr(locale, "studio.tip.heatmap_row_labels")), value: None })
        .collect();
    let active_row = row_modes.iter().position(|(_, _, m)| *m == hm_labels.row_labels).unwrap_or(usize::MAX);
    if let Some(chosen) = segmented_control(ui, tokens, meta, &row_opts, active_row, ctx_in.enabled, ZLayer::Workspace) {
        hm_labels.row_labels = row_modes[chosen].2;
        hm_labels_dirty = true;
    }

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "r13.heatmap.col_labels"));
    let col_modes = [
        ("inspector.graph.heatmap.col_labels.titles", tr(locale, "r13.heatmap.col_titles"), HeatmapColumnLabelMode::ColumnTitles),
        ("inspector.graph.heatmap.col_labels.letters", tr(locale, "r13.heatmap.col_letters"), HeatmapColumnLabelMode::ColumnLetters),
        ("inspector.graph.heatmap.col_labels.none", tr(locale, "r13.common.none"), HeatmapColumnLabelMode::None),
    ];
    let col_opts: Vec<SegmentedOption<'_>> = col_modes
        .iter()
        .map(|&(wid, lbl, _)| SegmentedOption { widget_id: wid, label: lbl, tooltip: Some(tr(locale, "studio.tip.heatmap_col_labels")), value: None })
        .collect();
    let active_col = col_modes.iter().position(|(_, _, m)| *m == hm_labels.column_labels).unwrap_or(usize::MAX);
    if let Some(chosen) = segmented_control(ui, tokens, meta, &col_opts, active_col, ctx_in.enabled, ZLayer::Workspace) {
        hm_labels.column_labels = col_modes[chosen].2;
        hm_labels_dirty = true;
    }

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "fg.heatmap.tick_angle"));
    let angle_modes = [
        ("inspector.graph.heatmap.angle.0", "0°", 0.0_f64, HeatmapColumnLabelAngle::Horizontal0),
        ("inspector.graph.heatmap.angle.45", "45°", 45.0_f64, HeatmapColumnLabelAngle::Angled45),
        ("inspector.graph.heatmap.angle.90", "90°", 90.0_f64, HeatmapColumnLabelAngle::Vertical90),
    ];
    let angle_opts: Vec<SegmentedOption<'_>> = angle_modes
        .iter()
        .map(|&(wid, lbl, _, _)| SegmentedOption {
            widget_id: wid,
            label: lbl,
            tooltip: Some(tr(locale, "studio.tip.heatmap_rotate_cols")),
            value: None,
        })
        .collect();
    let active_angle = angle_modes.iter().position(|(_, _, _, a)| *a == hm_labels.column_angle).unwrap_or(usize::MAX);
    if let Some(chosen) = segmented_control(ui, tokens, meta, &angle_opts, active_angle, ctx_in.enabled, ZLayer::Workspace) {
        hm_labels.column_angle = angle_modes[chosen].3;
        hm_labels_dirty = true;
        hm_x_axis_angle = Some(angle_modes[chosen].2);
    }

    ui.add_space(gap);
    let gap_cfg = ScrubUnitFieldConfig {
        command_id: Some("graph.setSpec"),
        step_per_pt: 0.5,
        decimals: 1,
        enabled: ctx_in.enabled,
        disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
        allow_unit_switch: false,
        ..ScrubUnitFieldConfig::new("inspector.graph.heatmap.cell_gap", tr(locale, "inspector.heatmap.tile_gap"), 0.0, 12.0)
    };
    match studio_numeric_spinner(ui, tokens, meta, raw_hm_labels.cell_gap_pt, &mut state.graph_inspector.heatmap_gap_spinner, gap_cfg) {
        StudioSpinnerOutcome::Pending(v) => {
            state.stage_pending_edit(
                ui,
                app,
                "inspector.graph.heatmap.cell_gap",
                PendingStudioEditOp::GraphSpec {
                    sheet_id: gs.id.clone(),
                    field: "heatmap_cell_gap",
                    value: v.clamp_or_lo(0.0, 12.0),
                    anchor: raw_hm_labels.cell_gap_pt,
                },
                false,
                intents,
            );
        }
        StudioSpinnerOutcome::Committed(v) => {
            state.retain_pending_for_direct_commit("inspector.graph.heatmap.cell_gap");
            hm_labels = state.overlay_heatmap_labels(&gs.id, hm_labels);
            hm_labels.cell_gap_pt = v.clamp_or_lo(0.0, 12.0);
            hm_labels_dirty = true;
        }
        StudioSpinnerOutcome::Cancelled => {
            state.clear_pending_for_control("inspector.graph.heatmap.cell_gap");
        }
        StudioSpinnerOutcome::Idle => {}
    }

    if hm_labels_dirty {
        if let Some(deg) = hm_x_axis_angle {
            let mut next_x = state.overlay_axis(&gs.id, 0, &gs.spec.x_axis);
            next_x.tick_angle_deg = deg;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "heatmap_labels": hm_labels, "x_axis": next_x }));
        } else {
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "heatmap_labels": hm_labels }));
        }
    }
}

fn collect_mv_variable_names(doc: &ProjectDocument, gs: &GraphSheet) -> Vec<String> {
    let Some(ds) = doc
        .data_sheet(&gs.spec.primary_source_sheet_id)
        .or_else(|| doc.result_sheet(&gs.spec.primary_source_sheet_id).and_then(|r| r.analyzable_data.as_ref()))
    else {
        return Vec::new();
    };
    match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => mv.variables.iter().map(|v| v.title.clone()).collect(),
        _ => Vec::new(),
    }
}

fn collect_mv_levels(doc: &ProjectDocument, gs: &GraphSheet, enc: &MultivariateGraphEncoding) -> (Vec<String>, bool) {
    let Some(ds) = doc
        .data_sheet(&gs.spec.primary_source_sheet_id)
        .or_else(|| doc.result_sheet(&gs.spec.primary_source_sheet_id).and_then(|r| r.analyzable_data.as_ref()))
    else {
        return (Vec::new(), true);
    };
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return (Vec::new(), true);
    };
    if let Some(col) = mv
        .variables
        .get(enc.x_column)
        .filter(|col| col.role == VariableRole::Categorical || matches!(enc.plot_mode, MultivariatePlotMode::CategoricalSummary { .. }))
    {
        let lvls: Vec<String> =
            col.ordered_levels_with(enc.x_level_order_override.as_ref().unwrap_or(&col.level_order)).into_iter().map(|l| l.level).collect();
        if !lvls.is_empty() {
            return (lvls, true);
        }
    }
    if let ColorChannelMapping::Categorical { column, level_order_override, .. } = &enc.color
        && let Some(col) = mv.variables.get(*column)
    {
        let lvls: Vec<String> =
            col.ordered_levels_with(level_order_override.as_ref().unwrap_or(&col.level_order)).into_iter().map(|l| l.level).collect();
        if !lvls.is_empty() {
            return (lvls, false);
        }
    }
    (Vec::new(), true)
}

fn var_name<'a>(names: &'a [String], idx: usize, locale: &str) -> &'a str {
    names.get(idx).map_or_else(|| tr(locale, "inspector.mv.var_fallback"), String::as_str)
}

fn clamp_mv_max_radius_pt(min_radius_pt: f64, max_val: f64) -> (f64, f64) {
    let lo = if min_radius_pt.is_finite() { min_radius_pt.max(1.0) } else { 2.5 };
    let hi_cap = lo.max(36.0);
    let hi = if max_val.is_finite() { max_val.clamp_or_lo(lo, hi_cap) } else { hi_cap };
    (lo, hi)
}

fn reorder_levels_vec(levels: &mut Vec<String>, selected: &str, op: &str) -> bool {
    let Some(idx) = levels.iter().position(|l| l == selected) else {
        return false;
    };
    let len = levels.len();
    if len <= 1 {
        return false;
    }
    match op {
        "top" if idx > 0 => {
            let item = levels.remove(idx);
            levels.insert(0, item);
            true
        }
        "up" if idx > 0 => {
            levels.swap(idx, idx - 1);
            true
        }
        "down" if idx + 1 < len => {
            levels.swap(idx, idx + 1);
            true
        }
        "end" if idx + 1 < len => {
            let item = levels.remove(idx);
            levels.push(item);
            true
        }
        _ => false,
    }
}

pub(super) fn render_mv_advanced(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Some(raw_enc) = gs.spec.multivariate.as_ref() else {
        widgets::dim_name(ui, tr(ctx_in.tokens.locale, "inspector.mv.no_encoding"));
        return;
    };
    let mut enc = state.overlay_multivariate(&gs.id, raw_enc);
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let doc = app.document();
    let var_names = collect_mv_variable_names(doc, gs);
    let mut enc_changed = false;

    let min_id = Id::unique(("inspector_mv_clamp_min", gs.id.as_str()));
    let max_id = Id::unique(("inspector_mv_clamp_max", gs.id.as_str()));
    let clamp_focused = ui.ctx().memory(|m| m.has_focus(min_id) || m.has_focus(max_id));
    let sync_key = (gs.id.clone(), app.mutation_seq());
    let sheet_changed = state.graph_inspector.mv_synced_key.as_ref().is_none_or(|(sid, _)| sid != &gs.id);
    if sheet_changed {
        state.graph_inspector.mv_clamp_error = None;
    }
    if sheet_changed
        || (state.graph_inspector.mv_synced_key.as_ref() != Some(&sync_key) && !clamp_focused && state.graph_inspector.mv_clamp_error.is_none())
    {
        state.graph_inspector.mv_synced_key = Some(sync_key);
        if let ColorChannelMapping::Continuous { domain_clamp: Some((lo, hi)), .. } = &enc.color {
            state.graph_inspector.mv_clamp_min_draft = format_localized_draft_f64(*lo, &app.locale_preset);
            state.graph_inspector.mv_clamp_max_draft = format_localized_draft_f64(*hi, &app.locale_preset);
            state.graph_inspector.mv_out_of_range = InspectorMvOorPolicy::ClampToBounds;
        } else {
            state.graph_inspector.mv_clamp_min_draft.clear();
            state.graph_inspector.mv_clamp_max_draft.clear();
        }
    }

    // Plot Mode
    widgets::subheader_name(ui, tr(locale, "inspector.mv.channels"));
    let is_bubble = matches!(enc.plot_mode, MultivariatePlotMode::BubbleScatter);
    let is_cat_summary = matches!(enc.plot_mode, MultivariatePlotMode::CategoricalSummary { .. });
    let plot_mode_opts = [
        SegmentedOption {
            widget_id: "inspector.graph.mv.plot_mode.bubble_scatter",
            label: tr(locale, "fg.mv.bubble_scatter"),
            tooltip: Some(tr(locale, "studio.tip.mv_bubble_scatter")),
            value: None,
        },
        SegmentedOption {
            widget_id: "inspector.graph.mv.plot_mode.categorical_summary",
            label: tr(locale, "fg.mv.categorical_summary"),
            tooltip: Some(tr(locale, "studio.tip.mv_cat_summary")),
            value: None,
        },
    ];
    let active_plot_mode = if is_bubble {
        0
    } else if is_cat_summary {
        1
    } else {
        usize::MAX
    };
    if let Some(chosen) = segmented_control(ui, tokens, meta, &plot_mode_opts, active_plot_mode, ctx_in.enabled, ZLayer::Workspace) {
        if matches!(enc.plot_mode, MultivariatePlotMode::CategoricalSummary { .. }) {
            state.graph_inspector.saved_mv_cat_summary.insert(gs.id.clone(), enc.plot_mode.clone());
        }
        if chosen == 0 {
            enc.plot_mode = MultivariatePlotMode::BubbleScatter;
        } else if let Some(saved) = state.graph_inspector.saved_mv_cat_summary.get(&gs.id).cloned() {
            enc.plot_mode = saved;
        } else {
            let swatch = gs.spec.palette.color_at(0);
            enc.plot_mode = MultivariatePlotMode::CategoricalSummary {
                gdo: GraphicalDataObject::BoxAndWhisker {
                    whiskers: WhiskerMethod::Tukey1_5Iqr,
                    fill_color: swatch.with_alpha(190),
                    stroke_color: curvebook_palette::Rgba8::BLACK,
                    show_outliers: true,
                    show_all_points: false,
                },
                y_error_bars: None,
            };
        }
        enc_changed = true;
    }

    // X / Y variables
    ui.add_space(gap);
    widgets::dim_name(
        ui,
        &format!(
            "X: #{} {} · Y: #{} {}",
            enc.x_column + 1,
            var_name(&var_names, enc.x_column, locale),
            enc.y_column + 1,
            var_name(&var_names, enc.y_column, locale)
        ),
    );
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec {
                label: tr(locale, "inspector.mv.next_x_col"),
                tooltip: tr(locale, "studio.tip.mv_cycle_x"),
                max_w: 120.0,
                selected: false,
                pick_one: false,
                enabled: ctx_in.enabled && !var_names.is_empty(),
                border_override: None,
                widget_id: "inspector.graph.mv.x_next",
                role: "button",
                command_id: Some("graph.setSpec"),
                disabled_reason: None,
            },
        ) && !var_names.is_empty()
        {
            enc.x_column = (enc.x_column + 1) % var_names.len();
            enc.x_level_order_override = None;
            enc_changed = true;
        }
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec {
                label: tr(locale, "inspector.mv.next_y_col"),
                tooltip: tr(locale, "studio.tip.mv_cycle_y"),
                max_w: 120.0,
                selected: false,
                pick_one: false,
                enabled: ctx_in.enabled && !var_names.is_empty(),
                border_override: None,
                widget_id: "inspector.graph.mv.y_next",
                role: "button",
                command_id: Some("graph.setSpec"),
                disabled_reason: None,
            },
        ) && !var_names.is_empty()
        {
            enc.y_column = (enc.y_column + 1) % var_names.len();
            enc_changed = true;
        }
    });

    // Color channel mapping
    if render_mv_color_channel_controls(ui, gs, &mut enc, &var_names, state, ctx_in, meta) {
        enc_changed = true;
    }

    // Categorical Level Ordering
    let (mut levels, level_is_x) = collect_mv_levels(doc, gs, &enc);
    if !levels.is_empty() {
        let sel_level = state
            .graph_inspector
            .mv_selected_level
            .as_deref()
            .and_then(|s| levels.iter().find(|l| l.as_str() == s).cloned())
            .or_else(|| levels.first().cloned())
            .unwrap_or_default();
        state.graph_inspector.mv_selected_level = Some(sel_level.clone());
        ui.add_space(gap);
        widgets::dim_name(
            ui,
            &format!(
                "{} ({}): {}",
                tr(locale, "inspector.mv.levels"),
                if level_is_x { "X" } else { tr(locale, "inspector.graph.color") },
                levels.join(" › ")
            ),
        );
        ui.horizontal_wrapped(|row| {
            row.spacing_mut().item_spacing = Vec2::splat(gap);
            for (wid, op, lbl) in [
                ("inspector.graph.mv.level_cycle", "cycle", tr(locale, "inspector.mv.level.next")),
                ("inspector.graph.mv.level_top", "top", tr(locale, "inspector.mv.level.top")),
                ("inspector.graph.mv.level_up", "up", tr(locale, "inspector.mv.level.up")),
                ("inspector.graph.mv.level_down", "down", tr(locale, "inspector.mv.level.down")),
                ("inspector.graph.mv.level_end", "end", tr(locale, "inspector.mv.level.end")),
            ] {
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec {
                        label: lbl,
                        tooltip: tr(locale, "studio.tip.mv_reorder_cat"),
                        max_w: 80.0,
                        selected: false,
                        pick_one: false,
                        enabled: ctx_in.enabled,
                        border_override: None,
                        widget_id: wid,
                        role: "button",
                        command_id: (op != "cycle").then_some("graph.setSpec"),
                        disabled_reason: None,
                    },
                ) {
                    if op == "cycle" {
                        let cur = levels.iter().position(|l| l == &sel_level).unwrap_or(0);
                        let next = (cur + 1) % levels.len();
                        state.graph_inspector.mv_selected_level = levels.get(next).cloned();
                    } else if reorder_levels_vec(&mut levels, &sel_level, op) {
                        let spec = LevelOrderSpec { order: LevelOrderKind::Explicit(levels.clone()), reversed: false };
                        if level_is_x {
                            enc.x_level_order_override = Some(spec);
                        } else if let ColorChannelMapping::Categorical { level_order_override, .. } = &mut enc.color {
                            *level_order_override = Some(spec);
                        }
                        enc_changed = true;
                    }
                }
            }
        });
    }

    // Layer Overlays
    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "inspector.mv.layer_overlays"));
    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.mv.confidence_ellipses",
            label: tr(locale, "fg.mv.ellipses"),
            checked: enc.show_confidence_ellipses,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            tooltip: None,
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: serde_json::Value::Bool(enc.show_confidence_ellipses),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        enc.show_confidence_ellipses = !enc.show_confidence_ellipses;
        enc_changed = true;
    }
    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.mv.convex_hulls",
            label: tr(locale, "fg.mv.hulls"),
            checked: enc.show_convex_hulls,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            tooltip: None,
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: serde_json::Value::Bool(enc.show_convex_hulls),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        enc.show_convex_hulls = !enc.show_convex_hulls;
        enc_changed = true;
    }

    // Symbol Sizing Mode
    if render_mv_symbol_sizing_controls(ui, app, gs, raw_enc, &mut enc, &var_names, state, ctx_in, meta, intents) {
        enc_changed = true;
    }

    // Color Domain Clamp (Continuous color channel)
    let is_cont_now = matches!(enc.color, ColorChannelMapping::Continuous { .. });
    if !is_cont_now {
        state.graph_inspector.mv_clamp_error = None;
    }
    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "inspector.mv.color_domain_clamp"));
    let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
    let mut validate_clamp = false;
    let mut commit_clamp = false;
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        row.label(format!("{}:", tr(locale, "axes.min")));
        let min_r = studio_text_input(
            row,
            tokens,
            meta,
            &mut state.graph_inspector.mv_clamp_min_draft,
            &StudioTextInputSpec {
                id: min_id,
                widget_id: "inspector.graph.mv.color_clamp_min",
                label: tr(locale, "inspector.mv.clamp_min"),
                hint: tr(locale, "axes.auto"),
                width: 68.0,
                enabled: ctx_in.enabled && is_cont_now,
            },
        );
        row.label(format!("{}:", tr(locale, "axes.max")));
        let max_r = studio_text_input(
            row,
            tokens,
            meta,
            &mut state.graph_inspector.mv_clamp_max_draft,
            &StudioTextInputSpec {
                id: max_id,
                widget_id: "inspector.graph.mv.color_clamp_max",
                label: tr(locale, "inspector.mv.clamp_max"),
                hint: tr(locale, "axes.auto"),
                width: 68.0,
                enabled: ctx_in.enabled && is_cont_now,
            },
        );
        if is_cont_now && (min_r.changed() || max_r.changed()) {
            validate_clamp = true;
        }
        if is_cont_now && (min_r.lost_focus() || max_r.lost_focus() || (enter_pressed && (min_r.has_focus() || max_r.has_focus()))) {
            validate_clamp = true;
            commit_clamp = true;
        }
    });
    if validate_clamp {
        match parse_range_pair(&state.graph_inspector.mv_clamp_min_draft, &state.graph_inspector.mv_clamp_max_draft, "Clamp", &app.locale_preset) {
            Ok(pair_opt) => {
                state.graph_inspector.mv_clamp_error = None;
                if commit_clamp
                    && let ColorChannelMapping::Continuous { column, ramp, domain_clamp } = &enc.color
                    && *domain_clamp != pair_opt
                {
                    if pair_opt.is_some() {
                        state.graph_inspector.mv_out_of_range = InspectorMvOorPolicy::ClampToBounds;
                    }
                    enc.color = ColorChannelMapping::Continuous { column: *column, ramp: ramp.clone(), domain_clamp: pair_opt };
                    enc_changed = true;
                }
            }
            Err(err) => {
                state.graph_inspector.mv_clamp_error = Some(err);
            }
        }
    }
    if let Some(err) = state.graph_inspector.mv_clamp_error.clone() {
        record_studio_error_label(ui, tokens, meta, "inspector.graph.mv.color_clamp_error", &err);
    }

    ui.add_space(gap);
    let oor_disabled = (!is_cont_now).then_some(tr(locale, "studio.disabled.switch_color_continuous"));
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec {
                label: tr(locale, "fg.mv.clamp_to_bounds"),
                tooltip: tr(locale, "studio.tip.mv_clamp_color"),
                max_w: 148.0,
                selected: is_cont_now && state.graph_inspector.mv_out_of_range == InspectorMvOorPolicy::ClampToBounds,
                pick_one: true,
                enabled: ctx_in.enabled && is_cont_now,
                border_override: None,
                widget_id: "inspector.graph.mv.oor_clamp",
                role: "button",
                command_id: Some("graph.setSpec"),
                disabled_reason: oor_disabled,
            },
        ) {
            state.graph_inspector.mv_out_of_range = InspectorMvOorPolicy::ClampToBounds;
            if let Ok(pair_opt) =
                parse_range_pair(&state.graph_inspector.mv_clamp_min_draft, &state.graph_inspector.mv_clamp_max_draft, "Clamp", &app.locale_preset)
                && let ColorChannelMapping::Continuous { column, ramp, domain_clamp } = &enc.color
                && *domain_clamp != pair_opt
            {
                enc.color = ColorChannelMapping::Continuous { column: *column, ramp: ramp.clone(), domain_clamp: pair_opt };
                enc_changed = true;
            }
        }
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec {
                label: tr(locale, "fg.mv.auto_scale_no_clamp"),
                tooltip: tr(locale, "studio.tip.mv_clear_clamp"),
                max_w: 160.0,
                selected: is_cont_now && state.graph_inspector.mv_out_of_range == InspectorMvOorPolicy::Omit,
                pick_one: true,
                enabled: ctx_in.enabled && is_cont_now,
                border_override: None,
                widget_id: "inspector.graph.mv.oor_omit",
                role: "button",
                command_id: Some("graph.setSpec"),
                disabled_reason: oor_disabled,
            },
        ) {
            state.graph_inspector.mv_out_of_range = InspectorMvOorPolicy::Omit;
            state.graph_inspector.mv_clamp_error = None;
            state.graph_inspector.mv_clamp_min_draft.clear();
            state.graph_inspector.mv_clamp_max_draft.clear();
            if let ColorChannelMapping::Continuous { column, ramp, domain_clamp: Some(_) } = &enc.color {
                enc.color = ColorChannelMapping::Continuous { column: *column, ramp: ramp.clone(), domain_clamp: None };
                enc_changed = true;
            }
        }
    });

    if enc_changed {
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": enc }));
    }
}

fn render_mv_color_channel_controls(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    enc: &mut MultivariateGraphEncoding,
    var_names: &[String],
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) -> bool {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let mut enc_changed = false;

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "inspector.mv.color_channel"));
    let is_const = matches!(enc.color, ColorChannelMapping::Constant(_));
    let is_cat = matches!(enc.color, ColorChannelMapping::Categorical { .. });
    let is_cont = matches!(enc.color, ColorChannelMapping::Continuous { .. });
    let color_opts = [
        SegmentedOption {
            widget_id: "inspector.graph.mv.color_constant",
            label: tr(locale, "inspector.mv.uniform"),
            tooltip: Some(tr(locale, "studio.tip.mv_color_const")),
            value: None,
        },
        SegmentedOption {
            widget_id: "inspector.graph.mv.color_categorical",
            label: tr(locale, "inspector.mv.categorical"),
            tooltip: Some(tr(locale, "studio.tip.mv_color_cat")),
            value: None,
        },
        SegmentedOption {
            widget_id: "inspector.graph.mv.color_continuous",
            label: tr(locale, "inspector.mv.continuous"),
            tooltip: Some(tr(locale, "studio.tip.mv_color_cont")),
            value: None,
        },
    ];
    let active_color = if is_const {
        0
    } else if is_cat {
        1
    } else if is_cont {
        2
    } else {
        usize::MAX
    };
    if let Some(chosen) = segmented_control(ui, tokens, meta, &color_opts, active_color, ctx_in.enabled, ZLayer::Workspace) {
        match &enc.color {
            ColorChannelMapping::Constant(_) => {
                state.graph_inspector.saved_mv_color_constant.insert(gs.id.clone(), enc.color.clone());
            }
            ColorChannelMapping::Categorical { .. } => {
                state.graph_inspector.saved_mv_color_categorical.insert(gs.id.clone(), enc.color.clone());
            }
            ColorChannelMapping::Continuous { .. } => {
                state.graph_inspector.saved_mv_color_continuous.insert(gs.id.clone(), enc.color.clone());
            }
        }
        enc.color = match chosen {
            0 => state
                .graph_inspector
                .saved_mv_color_constant
                .get(&gs.id)
                .cloned()
                .unwrap_or_else(|| ColorChannelMapping::Constant(gs.spec.palette.color_at(0))),
            1 => state.graph_inspector.saved_mv_color_categorical.get(&gs.id).cloned().unwrap_or(ColorChannelMapping::Categorical {
                column: enc.x_column,
                palette: gs.spec.palette,
                level_order_override: None,
            }),
            _ => state.graph_inspector.saved_mv_color_continuous.get(&gs.id).cloned().unwrap_or_else(|| ColorChannelMapping::Continuous {
                column: enc.y_column,
                ramp: ColorRamp::default(),
                domain_clamp: None,
            }),
        };
        state.graph_inspector.mv_clamp_error = None;
        enc_changed = true;
    }
    let is_cat = matches!(enc.color, ColorChannelMapping::Categorical { .. });
    let is_cont = matches!(enc.color, ColorChannelMapping::Continuous { .. });
    ui.add_space(gap);
    let col_btn_lbl = match &enc.color {
        ColorChannelMapping::Categorical { column, .. } | ColorChannelMapping::Continuous { column, .. } => {
            format!("{}: #{} {}", tr(locale, "inspector.graph.color"), column + 1, var_name(var_names, *column, locale))
        }
        ColorChannelMapping::Constant(_) => tr(locale, "inspector.mv.next_color_col").to_owned(),
    };
    if studio_chip(
        ui,
        tokens,
        meta,
        &StudioChipSpec {
            label: &col_btn_lbl,
            tooltip: tr(locale, "studio.tip.mv_cycle_color"),
            max_w: 180.0,
            selected: false,
            pick_one: false,
            enabled: ctx_in.enabled && (is_cat || is_cont) && !var_names.is_empty(),
            border_override: None,
            widget_id: "inspector.graph.mv.color_col_next",
            role: "button",
            command_id: Some("graph.setSpec"),
            disabled_reason: (!is_cat && !is_cont).then_some(tr(locale, "studio.disabled.need_color_mapping")),
        },
    ) && !var_names.is_empty()
    {
        match &mut enc.color {
            ColorChannelMapping::Categorical { column, level_order_override, .. } => {
                *column = (*column + 1) % var_names.len();
                *level_order_override = None;
                enc_changed = true;
            }
            ColorChannelMapping::Continuous { column, .. } => {
                *column = (*column + 1) % var_names.len();
                enc_changed = true;
            }
            ColorChannelMapping::Constant(_) => {}
        }
    }
    enc_changed
}

#[allow(clippy::too_many_arguments)]
fn render_mv_symbol_sizing_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    raw_enc: &MultivariateGraphEncoding,
    enc: &mut MultivariateGraphEncoding,
    var_names: &[String],
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let mut enc_changed = false;

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "inspector.mv.symbol_sizing"));
    let is_var_size = matches!(enc.size, SizeChannelMapping::Variable { .. });
    let size_opts = [
        SegmentedOption {
            widget_id: "inspector.graph.mv.size_uniform",
            label: tr(locale, "inspector.mv.uniform"),
            tooltip: Some(tr(locale, "studio.tip.mv_fixed_radius")),
            value: None,
        },
        SegmentedOption {
            widget_id: "inspector.graph.mv.size_variable",
            label: tr(locale, "inspector.mv.continuous_var"),
            tooltip: Some(tr(locale, "studio.tip.mv_scale_radius")),
            value: None,
        },
    ];
    let active_size = usize::from(is_var_size);
    if let Some(chosen) = segmented_control(ui, tokens, meta, &size_opts, active_size, ctx_in.enabled, ZLayer::Workspace) {
        match enc.size {
            SizeChannelMapping::Constant { .. } => {
                state.graph_inspector.saved_mv_size_constant.insert(gs.id.clone(), enc.size);
            }
            SizeChannelMapping::Variable { .. } => {
                state.graph_inspector.saved_mv_size_variable.insert(gs.id.clone(), enc.size);
            }
        }
        enc.size = if chosen == 0 {
            state.graph_inspector.saved_mv_size_constant.get(&gs.id).copied().unwrap_or(SizeChannelMapping::Constant { radius_pt: 5.0 })
        } else {
            state.graph_inspector.saved_mv_size_variable.get(&gs.id).copied().unwrap_or(SizeChannelMapping::Variable {
                column: enc.y_column,
                min_radius_pt: 2.5,
                max_radius_pt: 14.0,
            })
        };
        enc_changed = true;
    }

    ui.add_space(gap);
    match enc.size {
        SizeChannelMapping::Constant { radius_pt } => {
            let raw_radius_pt = match raw_enc.size {
                SizeChannelMapping::Constant { radius_pt: r } => r,
                _ => radius_pt,
            };
            let cfg = ScrubUnitFieldConfig {
                command_id: Some("graph.setSpec"),
                step_per_pt: 0.5,
                decimals: 1,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
                allow_unit_switch: false,
                ..ScrubUnitFieldConfig::new("inspector.graph.mv.constant_radius", tr(locale, "inspector.mv.radius"), 1.0, 24.0)
            };
            match studio_numeric_spinner(ui, tokens, meta, raw_radius_pt, &mut state.graph_inspector.mv_min_radius_spinner, cfg) {
                StudioSpinnerOutcome::Pending(val) => {
                    state.stage_pending_edit(
                        ui,
                        app,
                        "inspector.graph.mv.constant_radius",
                        PendingStudioEditOp::GraphSpec {
                            sheet_id: gs.id.clone(),
                            field: "mv_constant_radius",
                            value: val.clamp_or_lo(1.0, 24.0),
                            anchor: raw_radius_pt,
                        },
                        false,
                        intents,
                    );
                }
                StudioSpinnerOutcome::Committed(val) => {
                    state.retain_pending_for_direct_commit("inspector.graph.mv.constant_radius");
                    enc.size = SizeChannelMapping::Constant { radius_pt: val.clamp_or_lo(1.0, 24.0) };
                    enc_changed = true;
                }
                StudioSpinnerOutcome::Cancelled => {
                    state.clear_pending_for_control("inspector.graph.mv.constant_radius");
                }
                StudioSpinnerOutcome::Idle => {}
            }
        }
        SizeChannelMapping::Variable { column, min_radius_pt, max_radius_pt } => {
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: &format!("{}: #{} {}", tr(locale, "inspector.mv.size_col"), column + 1, var_name(var_names, column, locale)),
                    tooltip: tr(locale, "studio.tip.mv_cycle_size"),
                    max_w: 160.0,
                    selected: false,
                    pick_one: false,
                    enabled: ctx_in.enabled && !var_names.is_empty(),
                    border_override: None,
                    widget_id: "inspector.graph.mv.size_col_next",
                    role: "button",
                    command_id: Some("graph.setSpec"),
                    disabled_reason: None,
                },
            ) && !var_names.is_empty()
            {
                enc.size = SizeChannelMapping::Variable { column: (column + 1) % var_names.len(), min_radius_pt, max_radius_pt };
                enc_changed = true;
            }
            ui.add_space(gap);
            let (raw_min_r, raw_max_r) = match raw_enc.size {
                SizeChannelMapping::Variable { min_radius_pt: lo, max_radius_pt: hi, .. } => (lo, hi),
                _ => (min_radius_pt, max_radius_pt),
            };
            let cur_min = if raw_min_r.is_finite() { raw_min_r.max(1.0) } else { 2.5 };
            let mut active_min = if min_radius_pt.is_finite() { min_radius_pt.max(1.0) } else { 2.5 };
            let cur_max = if raw_max_r.is_finite() { raw_max_r.max(cur_min) } else { cur_min.max(14.0) };
            let mut active_max = if max_radius_pt.is_finite() { max_radius_pt.max(active_min) } else { active_min.max(14.0) };
            let active_col = match enc.size {
                SizeChannelMapping::Variable { column: c, .. } => c,
                _ => column,
            };
            let min_cfg = ScrubUnitFieldConfig {
                command_id: Some("graph.setSpec"),
                step_per_pt: 0.5,
                decimals: 1,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
                allow_unit_switch: false,
                ..ScrubUnitFieldConfig::new("inspector.graph.mv.min_radius", tr(locale, "inspector.mv.min_radius"), 1.0, cur_min.max(24.0))
            };
            match studio_numeric_spinner(ui, tokens, meta, cur_min, &mut state.graph_inspector.mv_min_radius_spinner, min_cfg) {
                StudioSpinnerOutcome::Pending(min_val) => {
                    let clamped_min = if min_val.is_finite() { min_val.clamp_or_lo(1.0, 24.0) } else { 2.5 };
                    state.stage_pending_edit(
                        ui,
                        app,
                        "inspector.graph.mv.min_radius",
                        PendingStudioEditOp::GraphSpec { sheet_id: gs.id.clone(), field: "mv_min_radius", value: clamped_min, anchor: cur_min },
                        false,
                        intents,
                    );
                }
                StudioSpinnerOutcome::Committed(min_val) => {
                    state.retain_pending_for_direct_commit("inspector.graph.mv.min_radius");
                    active_min = if min_val.is_finite() { min_val.clamp_or_lo(1.0, 24.0) } else { 2.5 };
                    active_max = active_max.max(active_min);
                    enc.size = SizeChannelMapping::Variable { column: active_col, min_radius_pt: active_min, max_radius_pt: active_max };
                    enc_changed = true;
                }
                StudioSpinnerOutcome::Cancelled => {
                    state.clear_pending_for_control("inspector.graph.mv.min_radius");
                }
                StudioSpinnerOutcome::Idle => {}
            }
            ui.add_space(gap);
            let max_cfg = ScrubUnitFieldConfig {
                command_id: Some("graph.setSpec"),
                step_per_pt: 0.5,
                decimals: 1,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
                allow_unit_switch: false,
                ..ScrubUnitFieldConfig::new("inspector.graph.mv.max_radius", tr(locale, "inspector.mv.max_radius"), 1.0, active_min.max(36.0))
            };
            match studio_numeric_spinner(ui, tokens, meta, cur_max, &mut state.graph_inspector.mv_max_radius_spinner, max_cfg) {
                StudioSpinnerOutcome::Pending(max_val) => {
                    let (_, hi) = clamp_mv_max_radius_pt(active_min, max_val);
                    state.stage_pending_edit(
                        ui,
                        app,
                        "inspector.graph.mv.max_radius",
                        PendingStudioEditOp::GraphSpec { sheet_id: gs.id.clone(), field: "mv_max_radius", value: hi, anchor: cur_max },
                        false,
                        intents,
                    );
                }
                StudioSpinnerOutcome::Committed(max_val) => {
                    state.retain_pending_for_direct_commit("inspector.graph.mv.max_radius");
                    let (lo, hi) = clamp_mv_max_radius_pt(active_min, max_val);
                    enc.size = SizeChannelMapping::Variable { column: active_col, min_radius_pt: lo, max_radius_pt: hi };
                    enc_changed = true;
                }
                StudioSpinnerOutcome::Cancelled => {
                    state.clear_pending_for_control("inspector.graph.mv.max_radius");
                }
                StudioSpinnerOutcome::Idle => {}
            }
        }
    }
    enc_changed
}

#[cfg(test)]
mod tests {
    use super::{build_heatmap_encoding, current_heatmap_ramp, reverse_color_ramp};
    use curvebook_doc::{
        ColorChannelMapping, DataSheet, GraphKind, GraphSheet, MultivariateGraphEncoding, MultivariatePlotMode, SheetId, SizeChannelMapping,
        SubcolumnMode, TableArchetype,
    };
    use curvebook_palette::{ColorRamp, ColorStop, ColormapId, Rgba8};

    #[test]
    fn heatmap_bounds_edit_preserves_custom_color_ramp() {
        let grp = curvebook_doc::GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 2).expect("grouped table");
        let ds = DataSheet::new(SheetId::new("hm-ds"), "HM", TableArchetype::Grouped(grp)).expect("data sheet");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("hm-g"), &ds).expect("graph sheet");
        gs.spec.kind = GraphKind::Diagnostic(curvebook_doc::DiagnosticPlotKind::Heatmap);
        let custom_ramp = ColorRamp::Custom {
            stops: vec![ColorStop { position: 0.0, color: Rgba8::rgb(10, 20, 200) }, ColorStop { position: 1.0, color: Rgba8::rgb(220, 40, 30) }],
        };
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 0,
            y_column: 0,
            color: ColorChannelMapping::Continuous { column: 0, ramp: custom_ramp.clone(), domain_clamp: Some((-6.0, 6.0)) },
            size: SizeChannelMapping::Constant { radius_pt: 5.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });

        let (cur_ramp, cur_clamp) = current_heatmap_ramp(&gs);
        assert_eq!(cur_ramp, custom_ramp, "custom ramp must not be collapsed to Viridis");
        assert_eq!(cur_clamp, Some((-6.0, 6.0)));

        // Clearing bounds (Auto Bounds) must preserve the custom palette.
        let cleared = build_heatmap_encoding(&gs, cur_ramp.clone(), None);
        assert_eq!(cleared.color, ColorChannelMapping::Continuous { column: 0, ramp: custom_ramp.clone(), domain_clamp: None });

        // Updating bounds must also preserve the custom palette.
        let updated = build_heatmap_encoding(&gs, cur_ramp.clone(), Some((-2.0, 4.0)));
        assert_eq!(updated.color, ColorChannelMapping::Continuous { column: 0, ramp: custom_ramp.clone(), domain_clamp: Some((-2.0, 4.0)) });

        // Explicit palette switch replaces the ramp with the selected named preset.
        let named = build_heatmap_encoding(&gs, ColorRamp::Named { id: ColormapId::Plasma, reversed: false }, None);
        assert_eq!(
            named.color,
            ColorChannelMapping::Continuous { column: 0, ramp: ColorRamp::Named { id: ColormapId::Plasma, reversed: false }, domain_clamp: None }
        );

        // Reversing a custom ramp reverses its stops without replacing it with Viridis.
        let rev = reverse_color_ramp(&custom_ramp);
        assert_eq!(
            rev,
            ColorRamp::Custom {
                stops: vec![ColorStop { position: 0.0, color: Rgba8::rgb(220, 40, 30) }, ColorStop { position: 1.0, color: Rgba8::rgb(10, 20, 200) },]
            }
        );
    }
}
