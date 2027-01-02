//! 5-Tab Graph Inspector studio surface (`Data`, `Axes`, `Legend`, `Annotations`, `Canvas`),
//! consolidating common and advanced graph & axis formatting directly in the Inspector (`R10.40`).

pub(super) mod advanced_mv_heatmap;
mod axes_tab;
mod caption_section;
mod colormap_controls;
mod data_tab;
mod figure_style_section;
mod legends_annotations_canvas;

use std::collections::BTreeMap;

use curvebook_doc::{
    AxisSpec, ColorChannelMapping, FigureStyle, GraphAxisScale, GraphSheet, GraphicalDataObject, MultivariatePlotMode, SeriesSpec, SheetId,
    SizeChannelMapping, TickLabelFormat,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{CvdKind, MarkerStyle, Rgba8};
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::egui_shell::unit_spinners::{ScrubUnitFieldState, ScrubUnitKind};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
use crate::i18n::tr;

use super::{GraphStudioTab, TrailingStudioContext, TrailingStudioEguiState};

/// Active dropdown popup inside the Graph Inspector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphInspectorPopup {
    SeriesColor,
    SymbolFill,
    LineStyle,
    ErrorBarMetric,
    Palette,
    CvdPreview,
    SpecializedScale,
    CategoricalTickSource,
    TickFormat,
    HeatmapColormap,
    ColormapBins,
    LegendPosition,
    EstimationEffectSize,
    EstimationComparisonMode,
    LinkAxisPeer,
}

/// Out-of-range clamp behavior for Multivariate continuous color ramps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorMvOorPolicy {
    #[default]
    ClampToBounds,
    Omit,
}

/// Cache key for [`collect_mv_levels`] in the Multivariate Graph Inspector (`CB-771`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MvLevelsCacheKey {
    pub(super) graph_sheet_id: SheetId,
    pub(super) mutation_seq: u64,
    pub(super) x_column: usize,
    pub(super) x_is_categorical_mode: bool,
    pub(super) x_level_order_override: Option<curvebook_doc::LevelOrderSpec>,
    pub(super) color_column: Option<usize>,
    pub(super) color_level_order_override: Option<curvebook_doc::LevelOrderSpec>,
}

/// Persistent Graph Inspector UI state (collapsible Advanced sections, live draft inputs,
/// scrub spinners, active popups, and inline categorical guard state).
/// Per-graph custom bracket label draft state (`CB-1519`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BracketCustomLabelDraft {
    pub custom_mode: bool,
    pub draft: String,
    pub dirty: bool,
    pub synced_seq: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphInspectorEguiState {
    pub(crate) live_caption: caption_section::LiveCaptionCache,
    pub data_advanced_open: bool,
    pub axes_advanced_open: bool,
    pub annotations_advanced_open: bool,
    pub apply_all_series: bool,
    pub selected_series_subset: Vec<usize>,
    pub subset_picker_open: bool,
    pub series_scope_sheet: Option<SheetId>,
    pub active_popup: Option<GraphInspectorPopup>,
    pub cvd_preview: Option<CvdKind>,

    // Series spinners
    pub symbol_size_spinner: ScrubUnitFieldState,
    pub line_width_spinner: ScrubUnitFieldState,
    pub bar_width_spinner: ScrubUnitFieldState,
    pub bar_border_spinner: ScrubUnitFieldState,
    pub error_bar_stroke_spinner: ScrubUnitFieldState,
    pub series_offset_x_spinner: ScrubUnitFieldState,

    // Legend label draft
    pub legend_label_draft: String,
    pub legend_synced_key: Option<(SheetId, usize, u64)>,

    // Axis drafts & sync tracking
    pub axes_selected_segment: usize,
    pub axes_synced_key: Option<(SheetId, u8, usize, u64, char)>,
    pub axis_title_draft: String,
    pub axis_min_draft: String,
    pub axis_max_draft: String,
    pub axis_bounds_error: Option<String>,
    pub axis_major_interval_draft: String,
    pub axis_major_interval_error: Option<String>,
    pub axis_minor_ticks_draft: u8,
    pub axis_minor_ticks_text: String,
    pub axis_minor_ticks_opened_text: String,
    pub axis_minor_ticks_edited: bool,
    pub axis_minor_ticks_error: Option<String>,
    pub axis_length_share_draft: String,
    pub axis_length_share_error: Option<String>,
    pub axis_gap_spinner: ScrubUnitFieldState,
    pub axis_stroke_spinner: ScrubUnitFieldState,
    pub axis_tick_font_spinner: ScrubUnitFieldState,
    pub axis_title_font_spinner: ScrubUnitFieldState,
    pub axis_symlog_linthresh_spinner: ScrubUnitFieldState,
    pub axis_asinh_scale_spinner: ScrubUnitFieldState,
    pub colormap_linthresh_spinner: ScrubUnitFieldState,
    pub colormap_center_spinner: ScrubUnitFieldState,

    // Categorical axis guard confirmation state
    pub guard_pending_axis: Option<u8>,
    pub guard_pending_scale: Option<GraphAxisScale>,
    pub guard_pending_tick_format: Option<TickLabelFormat>,
    pub guard_confirmed: bool,

    // Additional ticks & thresholds inline add form
    pub add_tick_value_draft: String,
    pub add_tick_end_value_draft: String,
    pub add_tick_label_draft: String,
    pub add_tick_draw_gridline: bool,
    pub add_tick_show_line: bool,
    pub add_tick_shaded_zone: bool,
    pub add_tick_error: Option<String>,

    // Heatmap drafts & spinner
    pub heatmap_synced_key: Option<(SheetId, u64, char)>,
    pub heatmap_auto_range: bool,
    pub heatmap_min_draft: String,
    pub heatmap_max_draft: String,
    pub heatmap_range_error: Option<String>,
    pub heatmap_gap_spinner: ScrubUnitFieldState,

    // Multivariate drafts & spinners
    pub mv_synced_key: Option<(SheetId, u64, char)>,
    pub mv_selected_level: Option<String>,
    pub(super) mv_levels_cache: Option<(MvLevelsCacheKey, (Vec<String>, bool))>,
    pub mv_clamp_min_draft: String,
    pub mv_clamp_max_draft: String,
    pub mv_clamp_error: Option<String>,
    pub mv_out_of_range: InspectorMvOorPolicy,
    pub mv_min_radius_spinner: ScrubUnitFieldState,
    pub mv_max_radius_spinner: ScrubUnitFieldState,

    // Pairwise one-click auto-add brackets picker (`R10.51`)
    pub auto_brackets_picker_open: Option<SheetId>,

    // Per-graph custom bracket label drafts (`F4.6`, `CB-1519`) & Figure Style / default-rationale disclosures (`F2.7`, `SP10.4`)
    pub bracket_custom_labels: BTreeMap<SheetId, BracketCustomLabelDraft>,
    pub figure_style_open: bool,
    pub why_default_open: bool,

    // Volcano plot spinners (`R26.11`)
    pub volcano_p_spinner: ScrubUnitFieldState,
    pub volcano_fc_lower_spinner: ScrubUnitFieldState,
    pub volcano_fc_spinner: ScrubUnitFieldState,
    pub volcano_top_n_spinner: ScrubUnitFieldState,
    pub volcano_ns_alpha_spinner: ScrubUnitFieldState,

    // Per-window session style caches for switch-away-and-back restoration (`R27.8`, `I3.5`)
    pub saved_scatter_gdo: BTreeMap<(SheetId, usize), GraphicalDataObject>,
    pub saved_bar_gdo: BTreeMap<(SheetId, usize), GraphicalDataObject>,
    pub saved_series_marker: BTreeMap<(SheetId, usize), (MarkerStyle, curvebook_doc::SeriesStyleOverrideFlags)>,
    pub saved_mv_cat_summary: BTreeMap<SheetId, MultivariatePlotMode>,
    pub saved_mv_color_constant: BTreeMap<SheetId, ColorChannelMapping>,
    pub saved_mv_color_categorical: BTreeMap<SheetId, ColorChannelMapping>,
    pub saved_mv_color_continuous: BTreeMap<SheetId, ColorChannelMapping>,
    pub saved_mv_size_constant: BTreeMap<SheetId, SizeChannelMapping>,
    pub saved_mv_size_variable: BTreeMap<SheetId, SizeChannelMapping>,
    pub saved_axis_symlog_linthresh: BTreeMap<(SheetId, u8, usize), f64>,
    pub saved_axis_asinh_scale: BTreeMap<(SheetId, u8, usize), f64>,
    pub saved_colormap_symlog_linthresh: BTreeMap<SheetId, f64>,
    pub saved_colormap_clips: BTreeMap<SheetId, (Option<Rgba8>, Option<Rgba8>)>,
    pub saved_colormap_nan_color: BTreeMap<SheetId, Rgba8>,
    pub saved_colormap_center: BTreeMap<SheetId, f64>,
    pub saved_volcano_fc_cutoffs: BTreeMap<SheetId, (f64, f64)>,
    pub saved_mv_domain_clamp: BTreeMap<SheetId, (f64, f64)>,
    pub saved_bar_width_pt: BTreeMap<(SheetId, usize), f64>,
    pub saved_regression_overlay: BTreeMap<(SheetId, usize), curvebook_doc::RegressionOverlaySpec>,
}

impl Default for GraphInspectorEguiState {
    fn default() -> Self {
        Self {
            live_caption: Default::default(),
            data_advanced_open: false,
            axes_advanced_open: false,
            annotations_advanced_open: false,
            apply_all_series: false,
            selected_series_subset: Vec::new(),
            subset_picker_open: false,
            series_scope_sheet: None,
            active_popup: None,
            cvd_preview: None,
            symbol_size_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            line_width_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            bar_width_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            bar_border_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            error_bar_stroke_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            series_offset_x_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            legend_label_draft: String::new(),
            legend_synced_key: None,
            axes_selected_segment: 0,
            axes_synced_key: None,
            axis_title_draft: String::new(),
            axis_min_draft: String::new(),
            axis_max_draft: String::new(),
            axis_bounds_error: None,
            axis_major_interval_draft: String::new(),
            axis_major_interval_error: None,
            axis_minor_ticks_draft: 0,
            axis_minor_ticks_text: String::from("0"),
            axis_minor_ticks_opened_text: String::from("0"),
            axis_minor_ticks_edited: false,
            axis_minor_ticks_error: None,
            axis_length_share_draft: String::from("1"),
            axis_length_share_error: None,
            axis_gap_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            axis_stroke_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            axis_tick_font_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            axis_title_font_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            axis_symlog_linthresh_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            axis_asinh_scale_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            colormap_linthresh_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            colormap_center_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            guard_pending_axis: None,
            guard_pending_scale: None,
            guard_pending_tick_format: None,
            guard_confirmed: false,
            add_tick_value_draft: String::new(),
            add_tick_end_value_draft: String::new(),
            add_tick_label_draft: String::new(),
            add_tick_draw_gridline: true,
            add_tick_show_line: false,
            add_tick_shaded_zone: false,
            add_tick_error: None,
            heatmap_synced_key: None,
            heatmap_auto_range: true,
            heatmap_min_draft: String::from("-1"),
            heatmap_max_draft: String::from("1"),
            heatmap_range_error: None,
            heatmap_gap_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            mv_synced_key: None,
            mv_selected_level: None,
            mv_clamp_min_draft: String::new(),
            mv_clamp_max_draft: String::new(),
            mv_clamp_error: None,
            mv_out_of_range: InspectorMvOorPolicy::Omit,
            mv_min_radius_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            mv_max_radius_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            auto_brackets_picker_open: None,
            bracket_custom_labels: BTreeMap::new(),
            figure_style_open: false,
            why_default_open: false,
            volcano_p_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            volcano_fc_lower_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            volcano_fc_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            volcano_top_n_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            volcano_ns_alpha_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            saved_scatter_gdo: BTreeMap::new(),
            saved_bar_gdo: BTreeMap::new(),
            saved_series_marker: BTreeMap::new(),
            saved_mv_cat_summary: BTreeMap::new(),
            saved_mv_color_constant: BTreeMap::new(),
            saved_mv_color_categorical: BTreeMap::new(),
            saved_mv_color_continuous: BTreeMap::new(),
            saved_mv_size_constant: BTreeMap::new(),
            saved_mv_size_variable: BTreeMap::new(),
            saved_axis_symlog_linthresh: BTreeMap::new(),
            saved_axis_asinh_scale: BTreeMap::new(),
            saved_colormap_symlog_linthresh: BTreeMap::new(),
            saved_colormap_clips: BTreeMap::new(),
            saved_colormap_nan_color: BTreeMap::new(),
            saved_colormap_center: BTreeMap::new(),
            saved_volcano_fc_cutoffs: BTreeMap::new(),
            saved_mv_domain_clamp: BTreeMap::new(),
            saved_bar_width_pt: BTreeMap::new(),
            saved_regression_overlay: BTreeMap::new(),
            mv_levels_cache: None,
        }
    }
}

impl GraphInspectorEguiState {
    pub(super) fn clear_categorical_guard(&mut self) {
        self.guard_pending_axis = None;
        self.guard_pending_scale = None;
        self.guard_pending_tick_format = None;
        self.guard_confirmed = false;
    }

    pub(super) fn clear_all_stepping(&mut self) {
        for sp in [
            &mut self.symbol_size_spinner,
            &mut self.line_width_spinner,
            &mut self.bar_width_spinner,
            &mut self.bar_border_spinner,
            &mut self.error_bar_stroke_spinner,
            &mut self.series_offset_x_spinner,
            &mut self.axis_gap_spinner,
            &mut self.axis_stroke_spinner,
            &mut self.axis_tick_font_spinner,
            &mut self.axis_title_font_spinner,
            &mut self.axis_symlog_linthresh_spinner,
            &mut self.axis_asinh_scale_spinner,
            &mut self.colormap_linthresh_spinner,
            &mut self.colormap_center_spinner,
            &mut self.heatmap_gap_spinner,
            &mut self.mv_min_radius_spinner,
            &mut self.mv_max_radius_spinner,
            &mut self.volcano_p_spinner,
            &mut self.volcano_fc_lower_spinner,
            &mut self.volcano_fc_spinner,
            &mut self.volcano_top_n_spinner,
            &mut self.volcano_ns_alpha_spinner,
        ] {
            sp.clear_stepping();
        }
    }

    pub(super) fn reset_series_spinners(&mut self) {
        for sp in [
            &mut self.symbol_size_spinner,
            &mut self.line_width_spinner,
            &mut self.bar_width_spinner,
            &mut self.bar_border_spinner,
            &mut self.error_bar_stroke_spinner,
            &mut self.series_offset_x_spinner,
        ] {
            sp.editing = false;
            sp.dragging = false;
            sp.stepping = false;
            sp.draft_text.clear();
        }
    }

    pub(crate) fn clear_saved_toggle_memory(&mut self) {
        self.saved_scatter_gdo.clear();
        self.saved_bar_gdo.clear();
        self.saved_series_marker.clear();
        self.saved_mv_cat_summary.clear();
        self.saved_mv_color_constant.clear();
        self.saved_mv_color_categorical.clear();
        self.saved_mv_color_continuous.clear();
        self.saved_mv_size_constant.clear();
        self.saved_mv_size_variable.clear();
        self.saved_axis_symlog_linthresh.clear();
        self.saved_axis_asinh_scale.clear();
        self.saved_colormap_symlog_linthresh.clear();
        self.saved_colormap_clips.clear();
        self.saved_colormap_nan_color.clear();
        self.saved_colormap_center.clear();
        self.saved_volcano_fc_cutoffs.clear();
        self.saved_mv_domain_clamp.clear();
        self.saved_bar_width_pt.clear();
        self.saved_regression_overlay.clear();
    }
}

pub(crate) fn series_primary_color(series: &SeriesSpec) -> Rgba8 {
    match &series.gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => {
            if let Some(m) = marker {
                m.fill_color
            } else if let Some(l) = line {
                l.color
            } else {
                Rgba8::BLACK
            }
        }
        GraphicalDataObject::BarWithReplicates { fill_color, .. }
        | GraphicalDataObject::BoxAndWhisker { fill_color, .. }
        | GraphicalDataObject::Violin { fill_color, .. }
        | GraphicalDataObject::Raincloud { fill_color, .. }
        | GraphicalDataObject::FloatingBar { fill_color, .. } => *fill_color,
        GraphicalDataObject::AlignedDotPlot { marker, .. } => marker.fill_color,
        GraphicalDataObject::BeforeAfterLines { line_color, .. } | GraphicalDataObject::KaplanMeierStep { line_color, .. } => *line_color,
        GraphicalDataObject::PartsOfWhole { .. } => Rgba8::BLACK,
    }
}

pub(in crate::egui_shell) use data_tab::{apply_palette_intent, common_palette_label};

pub(super) fn push_series_patch(gs: &GraphSheet, sel_idx: usize, apply_all: bool, mut fields: Map<String, Value>, intents: &mut PendingUiIntents) {
    fields.insert(String::from("sheet_id"), json!(gs.id.as_str()));
    if apply_all {
        fields.insert(String::from("all_series"), json!(true));
    } else {
        fields.insert(String::from("series_index"), json!(sel_idx));
    }
    intents.push_engine("graph.setSeries", Value::Object(fields));
}

pub(super) fn push_per_series_patches(gs: &GraphSheet, patches: Vec<Value>, intents: &mut PendingUiIntents) {
    if patches.is_empty() {
        return;
    }
    intents.push_engine("graph.setSeries", json!({ "sheet_id": gs.id.as_str(), "series": patches }));
}

pub(super) fn push_axis_update(gs: &GraphSheet, target: u8, next_axis: &AxisSpec, intents: &mut PendingUiIntents) {
    let axis_key = match target {
        0 => "x_axis",
        2 => "y2_axis",
        _ => "y_axis",
    };
    let mut payload = Map::new();
    payload.insert(String::from("sheet_id"), json!(gs.id.as_str()));
    payload.insert(String::from(axis_key), json!(next_axis));
    intents.push_engine("graph.setAxes", Value::Object(payload));
}

pub(in crate::egui_shell::trailing_studio) fn render_graph_studio_tabs(
    ui: &mut egui::Ui,
    state: &mut TrailingStudioEguiState,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
) {
    let locale = tokens.locale;
    let tab_kinds = [GraphStudioTab::Data, GraphStudioTab::Axes, GraphStudioTab::Legends, GraphStudioTab::Annotations, GraphStudioTab::Canvas];
    let tab_specs = [
        crate::egui_shell::ui_kit::UnderlineTabSpec {
            widget_id: "inspector.graph.tab.data",
            label: tr(locale, "stat_params.tab.data"),
            tooltip: Some(tr(locale, "studio.tip.tab_data")),
        },
        crate::egui_shell::ui_kit::UnderlineTabSpec {
            widget_id: "inspector.graph.tab.axes",
            label: tr(locale, "toolbar.axes"),
            tooltip: Some(tr(locale, "studio.tip.tab_axes")),
        },
        crate::egui_shell::ui_kit::UnderlineTabSpec {
            widget_id: "inspector.graph.tab.legends",
            label: tr(locale, "inspector.graph.tab.legend"),
            tooltip: Some(tr(locale, "studio.tip.tab_legends")),
        },
        crate::egui_shell::ui_kit::UnderlineTabSpec {
            widget_id: "inspector.graph.tab.annotations",
            label: tr(locale, "inspector.graph.tab.annotations"),
            tooltip: Some(tr(locale, "studio.tip.tab_annotations")),
        },
        crate::egui_shell::ui_kit::UnderlineTabSpec {
            widget_id: "inspector.graph.tab.canvas",
            label: tr(locale, "inspector.graph.tab.canvas"),
            tooltip: Some(tr(locale, "studio.tip.tab_canvas")),
        },
    ];
    let cur_tab_idx = tab_kinds.iter().position(|&k| k == state.graph_tab).unwrap_or(0);
    if let Some(clicked_idx) = crate::egui_shell::ui_kit::underline_tab_bar_with_enabled(
        ui,
        tokens,
        meta,
        &tab_specs,
        cur_tab_idx,
        enabled,
        crate::inspect::ZLayer::Workspace,
    ) && enabled
    {
        if state.graph_tab != tab_kinds[clicked_idx] {
            state.graph_inspector.active_popup = None;
        }
        state.graph_tab = tab_kinds[clicked_idx];
    }
    ui.add_space(tokens.metrics.space_xs);
}

pub(in crate::egui_shell::trailing_studio) fn overlay_pending_figure_style(
    sheet_id: &SheetId,
    base: &FigureStyle,
    pending: Option<&super::PendingStudioEdit>,
) -> FigureStyle {
    let mut next = base.clone();
    if let Some(p) = pending
        && let super::PendingStudioEditOp::GraphSpec { sheet_id: sid, field, value, .. } = &p.op
        && sid == sheet_id
    {
        match *field {
            "figure_tick_pt" => next.type_roles.tick_pt = Some(value.clamp_or_lo(4.0, 36.0)),
            "figure_axis_title_pt" => next.type_roles.axis_title_pt = Some(value.clamp_or_lo(5.0, 48.0)),
            _ => {}
        }
    }
    next
}

pub(in crate::egui_shell::trailing_studio) fn build_figure_style_spec_intent(
    gs: &GraphSheet,
    field: &str,
    value: f64,
) -> Option<(&'static str, Value)> {
    let mut next = gs.spec.figure_style.clone();
    match field {
        "figure_tick_pt" => next.type_roles.tick_pt = Some(value.clamp_or_lo(4.0, 36.0)),
        "figure_axis_title_pt" => next.type_roles.axis_title_pt = Some(value.clamp_or_lo(5.0, 48.0)),
        _ => return None,
    }
    if next == gs.spec.figure_style {
        return None;
    }
    Some(("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "figure_style": next } })))
}

pub(in crate::egui_shell::trailing_studio) fn render_graph_inspector_studio(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if state.graph_inspector.series_scope_sheet.as_ref() != Some(&gs.id) {
        state.graph_inspector.series_scope_sheet = Some(gs.id.clone());
        state.graph_inspector.apply_all_series = false;
        state.graph_inspector.selected_series_subset.clear();
        state.graph_inspector.subset_picker_open = false;
        state.graph_inspector.active_popup = None;
    }
    let series_count = gs.spec.series.len();
    if series_count <= 1 {
        state.graph_inspector.apply_all_series = false;
        state.graph_inspector.selected_series_subset.clear();
        state.graph_inspector.subset_picker_open = false;
    } else {
        state.graph_inspector.selected_series_subset.retain(|&idx| idx < series_count);
    }
    if series_count > 0 && state.graph_series_index >= series_count {
        state.graph_series_index = 0;
    }

    match state.graph_tab {
        GraphStudioTab::Data => data_tab::render_data_tab(ui, app, gs, state, ctx_in, meta, intents),
        GraphStudioTab::Axes => axes_tab::render_axes_tab(ui, app, gs, state, ctx_in, meta, intents),
        GraphStudioTab::Legends => legends_annotations_canvas::render_legends_tab(ui, app, gs, state, ctx_in, meta, intents),
        GraphStudioTab::Annotations => legends_annotations_canvas::render_annotations_tab(ui, app, gs, state, ctx_in, meta, intents),
        GraphStudioTab::Canvas => legends_annotations_canvas::render_canvas_tab(ui, app, gs, state, ctx_in, meta, intents),
    }
}

#[cfg(test)]
pub(in crate::egui_shell::trailing_studio) fn compute_drawn_heatmap_range_for_test(
    doc: &curvebook_doc::ProjectDocument,
    gs: &GraphSheet,
) -> (f64, f64) {
    colormap_controls::compute_drawn_heatmap_range(doc, gs)
}

#[cfg(test)]
pub(in crate::egui_shell::trailing_studio) fn resolve_volcano_fc_cutoffs_for_test(
    doc: &curvebook_doc::ProjectDocument,
    gs: &GraphSheet,
    volc: &curvebook_doc::VolcanoSpec,
) -> Option<(f64, f64)> {
    data_tab::resolve_volcano_fc_cutoffs_for_test(doc, gs, volc)
}

#[cfg(test)]
pub(in crate::egui_shell::trailing_studio) fn restore_or_build_display_gdo_for_test(
    sheet_id: &SheetId,
    series_index: usize,
    series: &curvebook_doc::SeriesSpec,
    target_bar: bool,
    state: &mut TrailingStudioEguiState,
) -> GraphicalDataObject {
    data_tab::restore_or_build_display_gdo(sheet_id, series_index, series, target_bar, state)
}

#[cfg(test)]
pub(in crate::egui_shell::trailing_studio) fn restore_or_default_marker_patch_for_test(
    sheet_id: &SheetId,
    series_index: usize,
    series: &curvebook_doc::SeriesSpec,
    state: &TrailingStudioEguiState,
) -> serde_json::Value {
    data_tab::restore_or_default_marker_patch(sheet_id, series_index, series, state)
}

#[cfg(test)]
pub(in crate::egui_shell::trailing_studio) const fn graph_kind_supports_raw_data_for_test(kind: curvebook_doc::GraphKind) -> bool {
    data_tab::graph_kind_supports_raw_data(kind)
}

#[cfg(test)]
pub(in crate::egui_shell::trailing_studio) const fn graph_kind_supports_error_bars_for_test(kind: curvebook_doc::GraphKind) -> bool {
    data_tab::graph_kind_supports_error_bars(kind)
}

#[cfg(test)]
mod clear_stepping_tests {
    use super::GraphInspectorEguiState;

    #[test]
    fn clear_all_stepping_resets_every_graph_inspector_spinner() {
        let mut st = GraphInspectorEguiState::default();
        for sp in [
            &mut st.symbol_size_spinner,
            &mut st.line_width_spinner,
            &mut st.bar_width_spinner,
            &mut st.bar_border_spinner,
            &mut st.error_bar_stroke_spinner,
            &mut st.series_offset_x_spinner,
            &mut st.axis_gap_spinner,
            &mut st.axis_stroke_spinner,
            &mut st.axis_tick_font_spinner,
            &mut st.axis_title_font_spinner,
            &mut st.axis_symlog_linthresh_spinner,
            &mut st.axis_asinh_scale_spinner,
            &mut st.colormap_linthresh_spinner,
            &mut st.colormap_center_spinner,
            &mut st.heatmap_gap_spinner,
            &mut st.mv_min_radius_spinner,
            &mut st.mv_max_radius_spinner,
            &mut st.volcano_p_spinner,
            &mut st.volcano_fc_lower_spinner,
            &mut st.volcano_fc_spinner,
            &mut st.volcano_top_n_spinner,
            &mut st.volcano_ns_alpha_spinner,
        ] {
            sp.stepping = true;
        }
        st.clear_all_stepping();
        for (name, stepping) in [
            ("symbol_size", st.symbol_size_spinner.stepping),
            ("line_width", st.line_width_spinner.stepping),
            ("bar_width", st.bar_width_spinner.stepping),
            ("bar_border", st.bar_border_spinner.stepping),
            ("error_bar_stroke", st.error_bar_stroke_spinner.stepping),
            ("series_offset_x", st.series_offset_x_spinner.stepping),
            ("axis_gap", st.axis_gap_spinner.stepping),
            ("axis_stroke", st.axis_stroke_spinner.stepping),
            ("axis_tick_font", st.axis_tick_font_spinner.stepping),
            ("axis_title_font", st.axis_title_font_spinner.stepping),
            ("axis_symlog_linthresh", st.axis_symlog_linthresh_spinner.stepping),
            ("axis_asinh_scale", st.axis_asinh_scale_spinner.stepping),
            ("colormap_linthresh", st.colormap_linthresh_spinner.stepping),
            ("colormap_center", st.colormap_center_spinner.stepping),
            ("heatmap_gap", st.heatmap_gap_spinner.stepping),
            ("mv_min_radius", st.mv_min_radius_spinner.stepping),
            ("mv_max_radius", st.mv_max_radius_spinner.stepping),
            ("volcano_p", st.volcano_p_spinner.stepping),
            ("volcano_fc_lower", st.volcano_fc_lower_spinner.stepping),
            ("volcano_fc", st.volcano_fc_spinner.stepping),
            ("volcano_top_n", st.volcano_top_n_spinner.stepping),
            ("volcano_ns_alpha", st.volcano_ns_alpha_spinner.stepping),
        ] {
            assert!(!stepping, "clear_all_stepping left `{name}` stepping=true");
        }
    }
}
