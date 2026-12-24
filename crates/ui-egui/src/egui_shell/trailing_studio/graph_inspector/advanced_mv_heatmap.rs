//! Specialized Heatmap (color mapping, labels, borders) and Multivariate (plot mode,
//! axis variables, color/size channels, categorical level ordering, overlays, color clamp)
//! controls rendered inside the Graph Inspector's collapsible `Advanced` section (`R10.40`).

use curvebook_doc::{
    ColorChannelMapping, GraphSheet, GraphicalDataObject, HeatmapColumnLabelAngle, HeatmapColumnLabelMode, HeatmapRowLabelMode, LevelOrderKind,
    LevelOrderSpec, MultivariateGraphEncoding, MultivariatePlotMode, ProjectDocument, SizeChannelMapping, TableArchetype, VariableRole,
    WhiskerMethod,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{ColorRamp, ColormapId, simulate_preview_filter};
use egui::{CornerRadius, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, rgba8_to_color32, widgets};
use crate::i18n::{format_localized_draft_f64, tr};

use super::super::helpers::{
    StudioChipOption, StudioChipSpec, StudioCtx, StudioDropdownOption, StudioEditCtx, StudioMenuPatchSpec, StudioRangeFieldSpec, StudioRangePairSpec,
    StudioSegmentedOption, StudioSpinnerKind, StudioSpinnerRowSpec, StudioSwitchPatchSpec, parse_studio_range_pair, studio_action_grid, studio_chip,
    studio_dim_label_with_tooltip, studio_menu_patch_row, studio_range_pair_inputs, studio_segmented_patch_row, studio_spec_spinner_row,
    studio_subheader_with_tooltip, studio_switch_patch_row,
};
use super::super::{TrailingStudioContext, TrailingStudioEguiState, clamp_mv_max_radius_pt};
use super::{GraphInspectorPopup, InspectorMvOorPolicy};

fn colormap_label(locale: &str, cmap: ColormapId) -> &'static str {
    match cmap {
        ColormapId::Cividis => tr(locale, "inspector.colormap.cividis_cvd"),
        ColormapId::DivergingBlueRed => tr(locale, "inspector.colormap.diverging_blue_red"),
        ColormapId::Bam => "Bam",
        ColormapId::Berlin => tr(locale, "inspector.colormap.berlin_dark_center"),
        ColormapId::PuOr => tr(locale, "inspector.colormap.puor_unbalanced"),
        ColormapId::Grayscale => tr(locale, "inspector.cvd.grayscale"),
        ColormapId::Viridis | ColormapId::Plasma | ColormapId::Batlow | ColormapId::Lipari => cmap.label(),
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
    let (col, scale, color_bins, lowclip, highclip, nan_color, prev_center, was_div) = match enc.color {
        ColorChannelMapping::Continuous { column, ramp: prev_ramp, scale, color_bins, lowclip, highclip, nan_color, center, .. } => {
            let wd = matches!(&prev_ramp, ColorRamp::Named { id, .. } if id.kind() == curvebook_palette::ColormapKind::Diverging);
            (column, scale, color_bins, lowclip, highclip, nan_color, center, wd)
        }
        ColorChannelMapping::Categorical { column, .. } => (column, Default::default(), None, None, None, None, None, false),
        ColorChannelMapping::Constant(_) => (enc.y_column, Default::default(), None, None, None, None, None, false),
    };
    let is_div = matches!(&ramp, ColorRamp::Named { id, .. } if id.kind() == curvebook_palette::ColormapKind::Diverging);
    let legacy = matches!(gs.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let center = if is_div && !was_div && !legacy { prev_center.or(Some(0.0)) } else { prev_center };
    enc.color = ColorChannelMapping::Continuous { column: col, ramp, domain_clamp: clamp, scale, color_bins, lowclip, highclip, nan_color, center };
    enc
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

    let sync_key = (gs.id.clone(), app.mutation_seq(), app.locale_preset.decimal_separator);
    let min_id = Id::unique(("inspector_hm_min", gs.id.as_str()));
    let max_id = Id::unique(("inspector_hm_max", gs.id.as_str()));
    let inputs_focused = ui.ctx().memory(|m| m.has_focus(min_id) || m.has_focus(max_id));
    let sheet_changed = state.graph_inspector.heatmap_synced_key.as_ref().is_none_or(|(sid, _, _)| sid != &gs.id);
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
        let (lo, hi) = cur_clamp.unwrap_or_else(|| super::colormap_controls::compute_drawn_heatmap_range(app.document(), gs));
        state.graph_inspector.heatmap_min_draft = format_localized_draft_f64(lo, &app.locale_preset);
        state.graph_inspector.heatmap_max_draft = format_localized_draft_f64(hi, &app.locale_preset);
    }

    studio_subheader_with_tooltip(ui, tokens, tr(locale, "inspector.heatmap.color_mapping"), tr(locale, "tooltip.studio.heatmap.color_mapping"));
    let cmap_tip = tr(locale, "studio.tip.heatmap_colormap");
    let all_cmaps: Vec<ColormapId> = ColormapId::SEQUENTIAL.iter().chain(ColormapId::DIVERGING.iter()).copied().collect();
    let cmap_wids: Vec<String> = all_cmaps.iter().map(|cmap| format!("inspector.graph.heatmap.cmap.{cmap:?}")).collect();
    let cmap_opts: Vec<StudioDropdownOption<'_, ColormapId>> = all_cmaps
        .iter()
        .zip(cmap_wids.iter())
        .map(|(&cmap, wid)| StudioDropdownOption::new(wid.as_str(), colormap_label(locale, cmap), cur_named_cmap == Some(cmap), cmap))
        .collect();
    let cur_cmap_lbl = cur_named_cmap.map_or("—", |c| colormap_label(locale, c));
    studio_menu_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &mut state.graph_inspector.active_popup,
        &StudioMenuPatchSpec {
            popup_tag: GraphInspectorPopup::HeatmapColormap,
            widget_id: "inspector.graph.heatmap.cmap",
            label: tr(locale, "inspector.graph.palette"),
            value_text: cur_cmap_lbl,
            is_mixed: false,
            tooltip: cmap_tip,
            swatch: Some(rgba8_to_color32(cur_ramp.sample(0.5))),
            enabled: ctx_in.enabled,
            command_id: Some("graph.setSpec"),
            popup_id: Id::unique(("inspector_graph_heatmap_cmap_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.heatmap.cmap",
            popup_title: tr(locale, "inspector.heatmap.color_mapping"),
        },
        &cmap_opts,
        None,
        |cmap| {
            let enc = build_heatmap_encoding(gs, ColorRamp::Named { id: cmap, reversed: cur_rev }, cur_clamp);
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": enc }));
        },
    );

    ui.add_space(gap);
    let ramp_w = ui.available_width().max(80.0);
    let ramp_h = tokens.metrics.space_lg + tokens.metrics.space_xs;
    let (ramp_rect, _) = ui.allocate_exact_size(Vec2::new(ramp_w, ramp_h), Sense::hover());
    let n = 24usize;
    let sw = ramp_rect.width() / (n as f32);
    for i in 0..n {
        let t = (i as f64) / ((n - 1) as f64);
        let c = cur_ramp.sample(t);
        let preview_c = simulate_preview_filter(c, app.preview_filter);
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
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new("inspector.graph.heatmap.reversed", tr(locale, "fg.heatmap.reverse"), cur_rev, ctx_in.enabled),
        |_| {
            let enc = build_heatmap_encoding(gs, reverse_color_ramp(&cur_ramp), cur_clamp);
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": enc }));
        },
    );

    if studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.graph.heatmap.auto_range",
            tr(locale, "fg.heatmap.auto_bounds"),
            state.graph_inspector.heatmap_auto_range,
            ctx_in.enabled,
        ),
        |next| {
            if next {
                let enc = build_heatmap_encoding(gs, cur_ramp.clone(), None);
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": enc }));
            }
        },
    ) {
        state.graph_inspector.heatmap_auto_range = !state.graph_inspector.heatmap_auto_range;
        state.graph_inspector.heatmap_range_error = None;
        if !state.graph_inspector.heatmap_auto_range {
            let pair = parse_studio_range_pair(
                &state.graph_inspector.heatmap_min_draft,
                &state.graph_inspector.heatmap_max_draft,
                "Heatmap",
                &app.locale_preset,
            )
            .ok()
            .flatten()
            .unwrap_or_else(|| super::colormap_controls::compute_drawn_heatmap_range(app.document(), gs));
            let enc = build_heatmap_encoding(gs, cur_ramp.clone(), Some(pair));
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": enc }));
        }
    }

    if !state.graph_inspector.heatmap_auto_range {
        ui.add_space(gap);
        let (min_prefix, max_prefix) = (tr(locale, "axes.min"), tr(locale, "axes.max"));
        let gi = &mut state.graph_inspector;
        studio_range_pair_inputs(
            ui,
            &mut StudioCtx::new(tokens, meta),
            (&mut gi.heatmap_min_draft, &mut gi.heatmap_max_draft, &mut gi.heatmap_range_error),
            &StudioRangePairSpec {
                min: StudioRangeFieldSpec {
                    id: min_id,
                    widget_id: "inspector.graph.heatmap.min",
                    label: tr(locale, "inspector.heatmap.min"),
                    hint: tr(locale, "axes.min"),
                    inline_prefix: Some(min_prefix),
                },
                max: StudioRangeFieldSpec {
                    id: max_id,
                    widget_id: "inspector.graph.heatmap.max",
                    label: tr(locale, "inspector.heatmap.max"),
                    hint: tr(locale, "axes.max"),
                    inline_prefix: Some(max_prefix),
                },
                width: 68.0,
                enabled: ctx_in.enabled,
                track_events: true,
                error_widget_id: "inspector.graph.heatmap.range_error",
            },
            None,
            |min_s, max_s, commit| {
                let next_clamp = parse_studio_range_pair(min_s, max_s, "Heatmap", &app.locale_preset)?;
                if commit && next_clamp != cur_clamp {
                    let enc = build_heatmap_encoding(gs, cur_ramp.clone(), next_clamp);
                    intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": enc }));
                }
                Ok(())
            },
        );
    }

    let mut hm_enc = build_heatmap_encoding(gs, cur_ramp.clone(), cur_clamp);
    if super::colormap_controls::render_continuous_colormap_controls(ui, gs, &mut hm_enc, state, ctx_in, meta) {
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": hm_enc }));
    }

    // Heatmap Labels & Borders
    ui.add_space(tokens.metrics.space_sm);
    studio_subheader_with_tooltip(ui, tokens, tr(locale, "inspector.heatmap.labels_borders"), tr(locale, "tooltip.studio.heatmap.labels_borders"));
    let raw_hm_labels = gs.spec.heatmap_labels;
    let mut hm_labels = state.overlay_heatmap_labels(&gs.id, raw_hm_labels);
    let mut hm_labels_dirty = false;
    let mut hm_x_axis_angle: Option<f64> = None;
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.graph.heatmap.annotate_cells",
            tr(locale, "fg.heatmap.annotate_cells"),
            hm_labels.annotate_cells,
            ctx_in.enabled,
        ),
        |next| {
            hm_labels.annotate_cells = next;
            hm_labels_dirty = true;
        },
    );

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "r13.heatmap.row_labels"));
    let row_opts = [
        StudioSegmentedOption::new("inspector.graph.heatmap.row_labels.titles", tr(locale, "r13.heatmap.row_titles"), HeatmapRowLabelMode::RowTitles),
        StudioSegmentedOption::new(
            "inspector.graph.heatmap.row_labels.numbers",
            tr(locale, "r13.heatmap.row_numbers"),
            HeatmapRowLabelMode::RowNumbers,
        ),
        StudioSegmentedOption::new("inspector.graph.heatmap.row_labels.none", tr(locale, "r13.common.none"), HeatmapRowLabelMode::None),
    ];
    studio_segmented_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &row_opts,
        Some(hm_labels.row_labels),
        (Some(tr(locale, "studio.tip.heatmap_row_labels")), None),
        ctx_in.enabled,
        |mode| {
            hm_labels.row_labels = mode;
            hm_labels_dirty = true;
        },
    );

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "r13.heatmap.col_labels"));
    let col_opts = [
        StudioSegmentedOption::new(
            "inspector.graph.heatmap.col_labels.titles",
            tr(locale, "r13.heatmap.col_titles"),
            HeatmapColumnLabelMode::ColumnTitles,
        ),
        StudioSegmentedOption::new(
            "inspector.graph.heatmap.col_labels.letters",
            tr(locale, "r13.heatmap.col_letters"),
            HeatmapColumnLabelMode::ColumnLetters,
        ),
        StudioSegmentedOption::new("inspector.graph.heatmap.col_labels.none", tr(locale, "r13.common.none"), HeatmapColumnLabelMode::None),
    ];
    studio_segmented_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &col_opts,
        Some(hm_labels.column_labels),
        (Some(tr(locale, "studio.tip.heatmap_col_labels")), None),
        ctx_in.enabled,
        |mode| {
            hm_labels.column_labels = mode;
            hm_labels_dirty = true;
        },
    );

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "fg.heatmap.tick_angle"));
    let angle_opts = [
        StudioSegmentedOption::new("inspector.graph.heatmap.angle.0", "0°", (0.0_f64, HeatmapColumnLabelAngle::Horizontal0)),
        StudioSegmentedOption::new("inspector.graph.heatmap.angle.45", "45°", (45.0_f64, HeatmapColumnLabelAngle::Angled45)),
        StudioSegmentedOption::new("inspector.graph.heatmap.angle.90", "90°", (90.0_f64, HeatmapColumnLabelAngle::Vertical90)),
    ];
    let cur_angle_pair = angle_opts.iter().find(|opt| opt.value.1 == hm_labels.column_angle).map(|opt| opt.value);
    studio_segmented_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &angle_opts,
        cur_angle_pair,
        (Some(tr(locale, "studio.tip.heatmap_rotate_cols")), None),
        ctx_in.enabled,
        |(deg, ang)| {
            hm_labels.column_angle = ang;
            hm_labels_dirty = true;
            hm_x_axis_angle = Some(deg);
        },
    );

    ui.add_space(gap);
    studio_spec_spinner_row(
        ui,
        &mut StudioEditCtx::new(app, tokens, meta, state, intents),
        &gs.id,
        &StudioSpinnerRowSpec {
            widget_id: "inspector.graph.heatmap.cell_gap",
            label: tr(locale, "inspector.heatmap.tile_gap"),
            command_id: Some("graph.setSpec"),
            field: "heatmap_cell_gap",
            value: raw_hm_labels.cell_gap_pt,
            min: 0.0,
            max: 12.0,
            step: 0.5,
            enabled: ctx_in.enabled,
            kind: StudioSpinnerKind::Numeric { decimals: 1 },
        },
        |st| &mut st.graph_inspector.heatmap_gap_spinner,
        |v| v.clamp_or_lo(0.0, 12.0),
        |st, v, _| {
            hm_labels = st.overlay_heatmap_labels(&gs.id, hm_labels);
            hm_labels.cell_gap_pt = v;
            hm_labels_dirty = true;
        },
    );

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

fn cached_mv_levels(
    cache: &mut Option<(super::MvLevelsCacheKey, (Vec<String>, bool))>,
    doc: &ProjectDocument,
    mutation_seq: u64,
    gs: &GraphSheet,
    enc: &MultivariateGraphEncoding,
) -> (Vec<String>, bool) {
    let (color_column, color_level_order_override) = match &enc.color {
        ColorChannelMapping::Categorical { column, level_order_override, .. } => (Some(*column), level_order_override.clone()),
        _ => (None, None),
    };
    let key = super::MvLevelsCacheKey {
        graph_sheet_id: gs.id.clone(),
        mutation_seq,
        x_column: enc.x_column,
        x_is_categorical_mode: matches!(enc.plot_mode, MultivariatePlotMode::CategoricalSummary { .. }),
        x_level_order_override: enc.x_level_order_override.clone(),
        color_column,
        color_level_order_override,
    };
    if let Some((cached_key, cached_val)) = cache.as_ref()
        && *cached_key == key
    {
        return cached_val.clone();
    }
    let val = collect_mv_levels(doc, gs, enc);
    *cache = Some((key, val.clone()));
    val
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
    let sync_key = (gs.id.clone(), app.mutation_seq(), app.locale_preset.decimal_separator);
    let sheet_changed = state.graph_inspector.mv_synced_key.as_ref().is_none_or(|(sid, _, _)| sid != &gs.id);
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
            state.graph_inspector.mv_out_of_range = InspectorMvOorPolicy::Omit;
        }
    }

    // Plot Mode
    studio_subheader_with_tooltip(ui, tokens, tr(locale, "inspector.mv.channels"), tr(locale, "tooltip.studio.mv.channels"));
    let cur_plot_mode = match enc.plot_mode {
        MultivariatePlotMode::BubbleScatter => Some(0u8),
        MultivariatePlotMode::CategoricalSummary { .. } => Some(1u8),
    };
    let plot_mode_opts = [
        StudioSegmentedOption::new("inspector.graph.mv.plot_mode.bubble_scatter", tr(locale, "fg.mv.bubble_scatter"), 0u8)
            .with_tooltip(tr(locale, "studio.tip.mv_bubble_scatter")),
        StudioSegmentedOption::new("inspector.graph.mv.plot_mode.categorical_summary", tr(locale, "fg.mv.categorical_summary"), 1u8)
            .with_tooltip(tr(locale, "studio.tip.mv_cat_summary")),
    ];
    studio_segmented_patch_row(ui, &mut StudioCtx::new(tokens, meta), &plot_mode_opts, cur_plot_mode, (None, None), ctx_in.enabled, |chosen| {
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
    });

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
    let xy_enabled = ctx_in.enabled && !var_names.is_empty();
    let prev_lbl = tr(locale, "inspector.mv.prev");
    let prev_x_lbl = format!("{prev_lbl} X");
    let prev_y_lbl = format!("{prev_lbl} Y");
    studio_action_grid(
        ui,
        &mut StudioCtx::new(tokens, meta),
        2,
        false,
        Some("graph.setSpec"),
        [
            StudioChipOption::new("inspector.graph.mv.x_prev", &prev_x_lbl, tr(locale, "studio.tip.mv_cycle_x"), false, xy_enabled, 0u8),
            StudioChipOption::new(
                "inspector.graph.mv.x_next",
                tr(locale, "inspector.mv.next_x_col"),
                tr(locale, "studio.tip.mv_cycle_x"),
                false,
                xy_enabled,
                1u8,
            ),
            StudioChipOption::new("inspector.graph.mv.y_prev", &prev_y_lbl, tr(locale, "studio.tip.mv_cycle_y"), false, xy_enabled, 2u8),
            StudioChipOption::new(
                "inspector.graph.mv.y_next",
                tr(locale, "inspector.mv.next_y_col"),
                tr(locale, "studio.tip.mv_cycle_y"),
                false,
                xy_enabled,
                3u8,
            ),
        ],
        |action| {
            let n = var_names.len();
            if n > 0 {
                match action {
                    0 => {
                        enc.x_column = (enc.x_column + n - 1) % n;
                        enc.x_level_order_override = None;
                    }
                    1 => {
                        enc.x_column = (enc.x_column + 1) % n;
                        enc.x_level_order_override = None;
                    }
                    2 => {
                        enc.y_column = (enc.y_column + n - 1) % n;
                    }
                    _ => {
                        enc.y_column = (enc.y_column + 1) % n;
                    }
                }
                enc_changed = true;
            }
        },
    );

    // Color channel mapping
    if render_mv_color_channel_controls(ui, gs, &mut enc, &var_names, state, ctx_in, meta) {
        enc_changed = true;
    }

    // Categorical Level Ordering
    let (mut levels, level_is_x) = cached_mv_levels(&mut state.graph_inspector.mv_levels_cache, doc, app.mutation_seq(), gs, &enc);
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
                ("inspector.graph.mv.level_prev", "prev", prev_lbl),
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
                    &StudioChipSpec::new(wid, lbl, tr(locale, "studio.tip.mv_reorder_cat"), 80.0, ctx_in.enabled)
                        .with_command_id((op != "cycle" && op != "prev").then_some("graph.setSpec")),
                ) {
                    if op == "prev" {
                        let cur = levels.iter().position(|l| l == &sel_level).unwrap_or(0);
                        let prev = (cur + levels.len() - 1) % levels.len();
                        state.graph_inspector.mv_selected_level = levels.get(prev).cloned();
                    } else if op == "cycle" {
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
    studio_dim_label_with_tooltip(ui, tokens, tr(locale, "inspector.mv.layer_overlays"), tr(locale, "tooltip.studio.mv.layer_overlays"));
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.graph.mv.confidence_ellipses",
            tr(locale, "fg.mv.ellipses"),
            enc.show_confidence_ellipses,
            ctx_in.enabled,
        ),
        |next| {
            enc.show_confidence_ellipses = next;
            enc_changed = true;
        },
    );
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new("inspector.graph.mv.convex_hulls", tr(locale, "fg.mv.hulls"), enc.show_convex_hulls, ctx_in.enabled),
        |next| {
            enc.show_convex_hulls = next;
            enc_changed = true;
        },
    );

    // Symbol Sizing Mode
    let mut rcx = crate::egui_shell::ShellRenderCtx::new(app, ctx_in.tokens, meta, intents, crate::inspect::ZLayer::Workspace);
    if render_mv_symbol_sizing_controls(ui, &mut rcx, gs, (raw_enc, &mut enc), &var_names, state, ctx_in) {
        enc_changed = true;
    }

    // Color Domain Clamp (Continuous color channel)
    let is_cont_now = matches!(enc.color, ColorChannelMapping::Continuous { .. });
    if !is_cont_now {
        state.graph_inspector.mv_clamp_error = None;
    }
    ui.add_space(gap);
    studio_dim_label_with_tooltip(ui, tokens, tr(locale, "inspector.mv.color_domain_clamp"), tr(locale, "tooltip.studio.mv.color_clamp"));
    let min_prefix = tr(locale, "axes.min");
    let max_prefix = tr(locale, "axes.max");
    let mut set_oor_clamp = false;
    studio_range_pair_inputs(
        ui,
        &mut StudioCtx::new(tokens, meta),
        (&mut state.graph_inspector.mv_clamp_min_draft, &mut state.graph_inspector.mv_clamp_max_draft, &mut state.graph_inspector.mv_clamp_error),
        &StudioRangePairSpec {
            min: StudioRangeFieldSpec {
                id: min_id,
                widget_id: "inspector.graph.mv.color_clamp_min",
                label: tr(locale, "inspector.mv.clamp_min"),
                hint: tr(locale, "axes.auto"),
                inline_prefix: Some(min_prefix),
            },
            max: StudioRangeFieldSpec {
                id: max_id,
                widget_id: "inspector.graph.mv.color_clamp_max",
                label: tr(locale, "inspector.mv.clamp_max"),
                hint: tr(locale, "axes.auto"),
                inline_prefix: Some(max_prefix),
            },
            width: 68.0,
            enabled: ctx_in.enabled && is_cont_now,
            track_events: is_cont_now,
            error_widget_id: "inspector.graph.mv.color_clamp_error",
        },
        (ctx_in.enabled && !is_cont_now).then_some(tr(locale, "studio.disabled.switch_color_continuous")),
        |min_s, max_s, commit| {
            let pair_opt = parse_studio_range_pair(min_s, max_s, "Clamp", &app.locale_preset)?;
            if commit
                && let ColorChannelMapping::Continuous { domain_clamp, .. } = &mut enc.color
                && *domain_clamp != pair_opt
            {
                if pair_opt.is_some() {
                    set_oor_clamp = true;
                }
                *domain_clamp = pair_opt;
                enc_changed = true;
            }
            Ok(())
        },
    );
    if set_oor_clamp {
        state.graph_inspector.mv_out_of_range = InspectorMvOorPolicy::ClampToBounds;
    }

    ui.add_space(gap);
    let oor_disabled = (!is_cont_now).then_some(tr(locale, "studio.disabled.switch_color_continuous"));
    let has_clamp = matches!(&enc.color, ColorChannelMapping::Continuous { domain_clamp: Some(_), .. });
    state.graph_inspector.mv_out_of_range = if has_clamp { InspectorMvOorPolicy::ClampToBounds } else { InspectorMvOorPolicy::Omit };
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec::new(
                "inspector.graph.mv.oor_clamp",
                tr(locale, "fg.mv.clamp_to_bounds"),
                tr(locale, "studio.tip.mv_clamp_color"),
                148.0,
                ctx_in.enabled && is_cont_now,
            )
            .with_selected(is_cont_now && has_clamp)
            .with_pick_one(true)
            .with_command_id(Some("graph.setSpec"))
            .with_disabled_reason(oor_disabled),
        ) && let Ok(Some(pair)) =
            parse_studio_range_pair(&state.graph_inspector.mv_clamp_min_draft, &state.graph_inspector.mv_clamp_max_draft, "Clamp", &app.locale_preset)
            && let ColorChannelMapping::Continuous { domain_clamp, .. } = &mut enc.color
            && *domain_clamp != Some(pair)
        {
            *domain_clamp = Some(pair);
            state.graph_inspector.mv_out_of_range = InspectorMvOorPolicy::ClampToBounds;
            enc_changed = true;
        }
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec::new(
                "inspector.graph.mv.oor_omit",
                tr(locale, "fg.mv.auto_scale_no_clamp"),
                tr(locale, "studio.tip.mv_clear_clamp"),
                160.0,
                ctx_in.enabled && is_cont_now,
            )
            .with_selected(is_cont_now && !has_clamp)
            .with_pick_one(true)
            .with_command_id(Some("graph.setSpec"))
            .with_disabled_reason(oor_disabled),
        ) {
            state.graph_inspector.mv_out_of_range = InspectorMvOorPolicy::Omit;
            state.graph_inspector.mv_clamp_error = None;
            state.graph_inspector.mv_clamp_min_draft.clear();
            state.graph_inspector.mv_clamp_max_draft.clear();
            if let ColorChannelMapping::Continuous { domain_clamp, .. } = &mut enc.color
                && domain_clamp.is_some()
            {
                *domain_clamp = None;
                enc_changed = true;
            }
        }
    });

    if is_cont_now && super::colormap_controls::render_continuous_colormap_controls(ui, gs, &mut enc, state, ctx_in, meta) {
        enc_changed = true;
    }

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
    let active_color_mode = match enc.color {
        ColorChannelMapping::Constant(_) => Some(0u8),
        ColorChannelMapping::Categorical { .. } => Some(1u8),
        ColorChannelMapping::Continuous { .. } => Some(2u8),
    };
    let color_opts = [
        StudioSegmentedOption::new("inspector.graph.mv.color_constant", tr(locale, "inspector.mv.uniform"), 0u8)
            .with_tooltip(tr(locale, "studio.tip.mv_color_const")),
        StudioSegmentedOption::new("inspector.graph.mv.color_categorical", tr(locale, "inspector.mv.categorical"), 1u8)
            .with_tooltip(tr(locale, "studio.tip.mv_color_cat")),
        StudioSegmentedOption::new("inspector.graph.mv.color_continuous", tr(locale, "inspector.mv.continuous"), 2u8)
            .with_tooltip(tr(locale, "studio.tip.mv_color_cont")),
    ];
    studio_segmented_patch_row(ui, &mut StudioCtx::new(tokens, meta), &color_opts, active_color_mode, (None, None), ctx_in.enabled, |chosen| {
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
            _ => state
                .graph_inspector
                .saved_mv_color_continuous
                .get(&gs.id)
                .cloned()
                .unwrap_or_else(|| ColorChannelMapping::continuous(enc.y_column, ColorRamp::default(), None)),
        };
        state.graph_inspector.mv_clamp_error = None;
        enc_changed = true;
    });
    let is_cat = matches!(enc.color, ColorChannelMapping::Categorical { .. });
    let is_cont = matches!(enc.color, ColorChannelMapping::Continuous { .. });
    ui.add_space(gap);
    let col_btn_lbl = match &enc.color {
        ColorChannelMapping::Categorical { column, .. } | ColorChannelMapping::Continuous { column, .. } => {
            format!("{}: #{} {}", tr(locale, "inspector.graph.color"), column + 1, var_name(var_names, *column, locale))
        }
        ColorChannelMapping::Constant(_) => tr(locale, "inspector.mv.next_color_col").to_owned(),
    };
    let color_col_enabled = ctx_in.enabled && (is_cat || is_cont) && !var_names.is_empty();
    let color_disabled_reason = (!is_cat && !is_cont).then_some(tr(locale, "studio.disabled.need_color_mapping"));
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec::new(
                "inspector.graph.mv.color_col_prev",
                tr(locale, "inspector.mv.prev"),
                tr(locale, "studio.tip.mv_cycle_color"),
                64.0,
                color_col_enabled,
            )
            .with_command_id(Some("graph.setSpec"))
            .with_disabled_reason(color_disabled_reason),
        ) && !var_names.is_empty()
        {
            let n = var_names.len();
            match &mut enc.color {
                ColorChannelMapping::Categorical { column, level_order_override, .. } => {
                    *column = (*column + n - 1) % n;
                    *level_order_override = None;
                    enc_changed = true;
                }
                ColorChannelMapping::Continuous { column, .. } => {
                    *column = (*column + n - 1) % n;
                    enc_changed = true;
                }
                ColorChannelMapping::Constant(_) => {}
            }
        }
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec::new(
                "inspector.graph.mv.color_col_next",
                &col_btn_lbl,
                tr(locale, "studio.tip.mv_cycle_color"),
                160.0,
                color_col_enabled,
            )
            .with_command_id(Some("graph.setSpec"))
            .with_disabled_reason(color_disabled_reason),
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
    });
    enc_changed
}

fn render_mv_symbol_sizing_controls(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    gs: &GraphSheet,
    encs: (&MultivariateGraphEncoding, &mut MultivariateGraphEncoding),
    var_names: &[String],
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
) -> bool {
    let app = rcx.app;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let (raw_enc, enc) = encs;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let mut enc_changed = false;

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "inspector.mv.symbol_sizing"));
    let is_var_size = matches!(enc.size, SizeChannelMapping::Variable { .. });
    let size_opts = [
        StudioSegmentedOption::new("inspector.graph.mv.size_uniform", tr(locale, "inspector.mv.uniform"), false)
            .with_tooltip(tr(locale, "studio.tip.mv_fixed_radius")),
        StudioSegmentedOption::new("inspector.graph.mv.size_variable", tr(locale, "inspector.mv.continuous_var"), true)
            .with_tooltip(tr(locale, "studio.tip.mv_scale_radius")),
    ];
    studio_segmented_patch_row(ui, &mut StudioCtx::new(tokens, meta), &size_opts, Some(is_var_size), (None, None), ctx_in.enabled, |want_var| {
        match enc.size {
            SizeChannelMapping::Constant { .. } => {
                state.graph_inspector.saved_mv_size_constant.insert(gs.id.clone(), enc.size);
            }
            SizeChannelMapping::Variable { .. } => {
                state.graph_inspector.saved_mv_size_variable.insert(gs.id.clone(), enc.size);
            }
        }
        enc.size = if !want_var {
            state.graph_inspector.saved_mv_size_constant.get(&gs.id).copied().unwrap_or(SizeChannelMapping::Constant { radius_pt: 5.0 })
        } else {
            state.graph_inspector.saved_mv_size_variable.get(&gs.id).copied().unwrap_or(SizeChannelMapping::Variable {
                column: enc.y_column,
                min_radius_pt: 2.5,
                max_radius_pt: 14.0,
            })
        };
        enc_changed = true;
    });

    ui.add_space(gap);
    match enc.size {
        SizeChannelMapping::Constant { radius_pt } => {
            let raw_radius_pt = match raw_enc.size {
                SizeChannelMapping::Constant { radius_pt: r } => r,
                _ => radius_pt,
            };
            studio_spec_spinner_row(
                ui,
                &mut StudioEditCtx::new(app, tokens, meta, state, intents),
                &gs.id,
                &StudioSpinnerRowSpec {
                    widget_id: "inspector.graph.mv.constant_radius",
                    label: tr(locale, "inspector.mv.radius"),
                    command_id: Some("graph.setSpec"),
                    field: "mv_constant_radius",
                    value: raw_radius_pt,
                    min: 1.0,
                    max: 24.0,
                    step: 0.5,
                    enabled: ctx_in.enabled,
                    kind: StudioSpinnerKind::Numeric { decimals: 1 },
                },
                |st| &mut st.graph_inspector.mv_min_radius_spinner,
                |val| val.clamp_or_lo(1.0, 24.0),
                |_, val, _| {
                    enc.size = SizeChannelMapping::Constant { radius_pt: val };
                    enc_changed = true;
                },
            );
        }
        SizeChannelMapping::Variable { column, min_radius_pt, max_radius_pt } => {
            let size_col_enabled = ctx_in.enabled && !var_names.is_empty();
            ui.horizontal_wrapped(|row| {
                row.spacing_mut().item_spacing = Vec2::splat(gap);
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec::new(
                        "inspector.graph.mv.size_col_prev",
                        tr(locale, "inspector.mv.prev"),
                        tr(locale, "studio.tip.mv_cycle_size"),
                        64.0,
                        size_col_enabled,
                    )
                    .with_command_id(Some("graph.setSpec")),
                ) && !var_names.is_empty()
                {
                    let n = var_names.len();
                    enc.size = SizeChannelMapping::Variable { column: (column + n - 1) % n, min_radius_pt, max_radius_pt };
                    enc_changed = true;
                }
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec::new(
                        "inspector.graph.mv.size_col_next",
                        &format!("{}: #{} {}", tr(locale, "inspector.mv.size_col"), column + 1, var_name(var_names, column, locale)),
                        tr(locale, "studio.tip.mv_cycle_size"),
                        160.0,
                        size_col_enabled,
                    )
                    .with_command_id(Some("graph.setSpec")),
                ) && !var_names.is_empty()
                {
                    enc.size = SizeChannelMapping::Variable { column: (column + 1) % var_names.len(), min_radius_pt, max_radius_pt };
                    enc_changed = true;
                }
            });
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
            studio_spec_spinner_row(
                ui,
                &mut StudioEditCtx::new(app, tokens, meta, state, intents),
                &gs.id,
                &StudioSpinnerRowSpec {
                    widget_id: "inspector.graph.mv.min_radius",
                    label: tr(locale, "inspector.mv.min_radius"),
                    command_id: Some("graph.setSpec"),
                    field: "mv_min_radius",
                    value: cur_min,
                    min: 1.0,
                    max: cur_min.max(24.0),
                    step: 0.5,
                    enabled: ctx_in.enabled,
                    kind: StudioSpinnerKind::Numeric { decimals: 1 },
                },
                |st| &mut st.graph_inspector.mv_min_radius_spinner,
                |min_val| if min_val.is_finite() { min_val.clamp_or_lo(1.0, 24.0) } else { 2.5 },
                |_, min_val, _| {
                    active_min = min_val;
                    active_max = active_max.max(active_min);
                    enc.size = SizeChannelMapping::Variable { column: active_col, min_radius_pt: active_min, max_radius_pt: active_max };
                    enc_changed = true;
                },
            );
            ui.add_space(gap);
            studio_spec_spinner_row(
                ui,
                &mut StudioEditCtx::new(app, tokens, meta, state, intents),
                &gs.id,
                &StudioSpinnerRowSpec {
                    widget_id: "inspector.graph.mv.max_radius",
                    label: tr(locale, "inspector.mv.max_radius"),
                    command_id: Some("graph.setSpec"),
                    field: "mv_max_radius",
                    value: cur_max,
                    min: 1.0,
                    max: active_min.max(36.0),
                    step: 0.5,
                    enabled: ctx_in.enabled,
                    kind: StudioSpinnerKind::Numeric { decimals: 1 },
                },
                |st| &mut st.graph_inspector.mv_max_radius_spinner,
                |max_val| clamp_mv_max_radius_pt(active_min, max_val).1,
                |_, hi, _| {
                    let (lo, hi) = clamp_mv_max_radius_pt(active_min, hi);
                    enc.size = SizeChannelMapping::Variable { column: active_col, min_radius_pt: lo, max_radius_pt: hi };
                    enc_changed = true;
                },
            );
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
            color: ColorChannelMapping::continuous(0, custom_ramp.clone(), Some((-6.0, 6.0))),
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
        assert_eq!(cleared.color, ColorChannelMapping::continuous(0, custom_ramp.clone(), None));

        // Updating bounds must also preserve the custom palette.
        let updated = build_heatmap_encoding(&gs, cur_ramp.clone(), Some((-2.0, 4.0)));
        assert_eq!(updated.color, ColorChannelMapping::continuous(0, custom_ramp.clone(), Some((-2.0, 4.0))));

        // Explicit palette switch replaces the ramp with the selected named preset.
        let named = build_heatmap_encoding(&gs, ColorRamp::Named { id: ColormapId::Plasma, reversed: false }, None);
        assert_eq!(named.color, ColorChannelMapping::continuous(0, ColorRamp::Named { id: ColormapId::Plasma, reversed: false }, None));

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
