//! Graph Inspector `Data` tab: common series/bar/error-bar/arrangement/orientation controls
//! plus collapsible `Advanced` formatting (opacity, display mode, trajectories, borders,
//! right Y2 binding, horizontal nudge, regression overlays, full palettes/CVD, Heatmap, MV).

use curvebook_doc::{
    AnalysisKind, CartesianOrientation, ColorChannelMapping, ConnectingLineStyle, DiagnosticPlotKind, ErrorBarDirection, ErrorBarMetric,
    ErrorBarSpec, GraphKind, GraphSheet, GraphicalDataObject, GroupedArrangement, LineConnectionKind, ReplicateLineMode, ResultSheet, SeriesSpec,
    SummaryMeasure,
};
use curvebook_palette::{CvdKind, LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, PaletteId, Rgba8, simulate_cvd};
use egui::{CornerRadius, Sense, Vec2};
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::egui_shell::ui_kit::{
    ActionMenuAnchor, ActionMenuEntry, ActionMenuIcon, ActionMenuItem, ActionMenuSpec, ChoiceRowSpec, SegmentedOption, TooltipMode,
    action_menu_popup, choice_row, segmented_control,
};
use crate::egui_shell::unit_spinners::ScrubUnitFieldConfig;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, rgba8_to_color32, widgets};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::helpers::{
    StudioButtonSpec, StudioChipSpec, StudioLengthSpinnerSpec, StudioMenuTriggerSpec, studio_chip, studio_disclosure_button, studio_full_button,
    studio_length_spinner_pt, studio_menu_trigger, studio_numeric_spinner,
};
use super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::{GraphInspectorPopup, advanced_mv_heatmap, push_series_patch, series_primary_color, set_series_primary_color};

const COMMON_PALETTES: [(PaletteId, &str); 4] = [
    (PaletteId::OkabeIto, "Okabe-Ito"),
    (PaletteId::PaulTolBright, "Tol Bright"),
    (PaletteId::PaulTolMuted, "Tol Muted"),
    (PaletteId::MonochromePrint, "Mono"),
];

fn current_series_marker(series: &SeriesSpec) -> Option<MarkerStyle> {
    match &series.gdo {
        GraphicalDataObject::ScatterAndLine { marker, .. } | GraphicalDataObject::BeforeAfterLines { marker, .. } => *marker,
        GraphicalDataObject::AlignedDotPlot { marker, .. } => Some(*marker),
        _ => None,
    }
}

fn series_supports_markers(series: &SeriesSpec) -> bool {
    matches!(
        series.gdo,
        GraphicalDataObject::ScatterAndLine { .. } | GraphicalDataObject::BeforeAfterLines { .. } | GraphicalDataObject::AlignedDotPlot { .. }
    )
}

fn current_series_line(series: &SeriesSpec) -> Option<(LineDashStyle, f64)> {
    match &series.gdo {
        GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => Some((l.dash_style, l.stroke_width_pt)),
        GraphicalDataObject::BeforeAfterLines { stroke_width_pt, .. } => Some((LineDashStyle::Solid, *stroke_width_pt)),
        GraphicalDataObject::KaplanMeierStep { stroke_width_pt, .. } => Some((LineDashStyle::Solid, *stroke_width_pt)),
        _ => None,
    }
}

fn series_supports_line(series: &SeriesSpec) -> bool {
    matches!(
        series.gdo,
        GraphicalDataObject::ScatterAndLine { .. } | GraphicalDataObject::BeforeAfterLines { .. } | GraphicalDataObject::KaplanMeierStep { .. }
    )
}

fn series_supports_bars(series: &SeriesSpec) -> bool {
    matches!(series.gdo, GraphicalDataObject::BarWithReplicates { .. } | GraphicalDataObject::FloatingBar { .. })
}

const fn extract_series_alpha_byte(gdo: &GraphicalDataObject) -> u8 {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, area_fill, .. } => {
            if let Some(m) = marker {
                m.fill_color.a
            } else if let Some(l) = line {
                l.color.a
            } else if let Some(af) = area_fill {
                af.fill_color.a
            } else {
                255
            }
        }
        GraphicalDataObject::BarWithReplicates { fill_color, .. }
        | GraphicalDataObject::BoxAndWhisker { fill_color, .. }
        | GraphicalDataObject::Violin { fill_color, .. }
        | GraphicalDataObject::FloatingBar { fill_color, .. } => fill_color.a,
        GraphicalDataObject::AlignedDotPlot { marker, .. } => marker.fill_color.a,
        GraphicalDataObject::BeforeAfterLines { line_color, .. } | GraphicalDataObject::KaplanMeierStep { line_color, .. } => line_color.a,
        GraphicalDataObject::PartsOfWhole { .. } => 255,
    }
}

fn is_xy_overlay_compatible_result(rs: &ResultSheet) -> bool {
    matches!(
        rs.analysis.kind,
        AnalysisKind::LinearRegression(_)
            | AnalysisKind::NonlinearRegression(_)
            | AnalysisKind::FitSplineLowess(_)
            | AnalysisKind::SimpleLogisticRegression(_)
            | AnalysisKind::PassingBablok(_)
    )
}

const fn marker_fill_label(mode: MarkerFillMode) -> &'static str {
    match mode {
        MarkerFillMode::Filled => "Filled",
        MarkerFillMode::Open => "Open",
        MarkerFillMode::SemiFilledTop => "Semi-Top",
        MarkerFillMode::SemiFilledBottom => "Semi-Bottom",
        MarkerFillMode::SemiFilledLeft => "Semi-Left",
        MarkerFillMode::SemiFilledRight => "Semi-Right",
    }
}

const fn line_dash_label(dash: LineDashStyle) -> &'static str {
    match dash {
        LineDashStyle::Solid => "Solid",
        LineDashStyle::Dashed => "Dashed",
        LineDashStyle::Dotted => "Dotted",
        LineDashStyle::LongDash => "Long Dash",
        LineDashStyle::DashDot => "Dash-Dot",
        LineDashStyle::DashDotDot => "Dash-Dot-Dot",
    }
}

const fn error_bar_metric_label(metric: Option<ErrorBarMetric>) -> &'static str {
    match metric {
        None => "Off",
        Some(ErrorBarMetric::Sd) => "SD",
        Some(ErrorBarMetric::Sem) => "SEM",
        Some(ErrorBarMetric::ConfidenceInterval95) => "95% CI",
        Some(ErrorBarMetric::InterquartileRange) => "IQR",
        Some(ErrorBarMetric::Range) => "Range",
        Some(ErrorBarMetric::ExplicitSubcolumns) => "Explicit",
    }
}

pub(super) fn render_data_tab(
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
    let is_heatmap = gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let is_mv = gs.spec.kind == GraphKind::MultipleVariables;
    let sel_idx = state.graph_series_index;

    if !is_heatmap && !is_mv {
        widgets::subheader(ui, "Series");
        render_series_selector(ui, gs, state, tokens, ctx_in.enabled, meta);

        if gs.spec.series.len() > 1
            && choice_row(
                ui,
                tokens,
                meta,
                ChoiceRowSpec {
                    widget_id: "inspector.graph.apply_all",
                    label: tr(locale, "fg.apply_globally"),
                    checked: state.graph_inspector.apply_all_series,
                    is_radio: false,
                    enabled: ctx_in.enabled,
                    disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
                    font_size: tokens.metrics.font_ui_body_pt,
                    row_height: tokens.metrics.min_hit_target_pt,
                    z_layer: ZLayer::Workspace,
                    value: Value::Bool(state.graph_inspector.apply_all_series),
                    tooltip_mode: TooltipMode::Standard,
                },
            )
        {
            state.graph_inspector.apply_all_series = !state.graph_inspector.apply_all_series;
        }
    }

    // Palette presets (applies to series & MV categorical channels)
    if !is_heatmap {
        ui.add_space(gap);
        widgets::subheader(ui, "Palette");
        render_common_palette_chips(ui, gs, tokens, ctx_in.enabled, meta, intents);
    }

    if let Some(series) = gs.spec.series.get(sel_idx)
        && !is_heatmap
        && !is_mv
    {
        let apply_all = state.graph_inspector.apply_all_series;

        // Series Color picker popup
        ui.add_space(gap);
        render_series_color_picker(ui, gs, series, sel_idx, apply_all, state, ctx_in, meta, intents);

        // Symbol shape / size / fill
        if series_supports_markers(series) {
            render_symbol_controls(ui, gs, series, sel_idx, apply_all, state, ctx_in, meta, intents);
        }

        // Line style / width
        if series_supports_line(series) {
            render_line_controls(ui, gs, series, sel_idx, apply_all, state, ctx_in, meta, intents);
        }

        // Bar width (R10.31)
        if series_supports_bars(series) {
            render_bar_width_controls(ui, gs, series, sel_idx, apply_all, state, ctx_in, meta, intents);
        }

        // Error bars (metric + direction)
        render_error_bar_controls(ui, gs, series, sel_idx, apply_all, state, ctx_in, meta, intents);

        // Data points overlay toggle
        ui.add_space(gap);
        if choice_row(
            ui,
            tokens,
            meta,
            ChoiceRowSpec {
                widget_id: "inspector.graph.show_raw_data",
                label: "Data points",
                checked: series.show_raw_data,
                is_radio: false,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
                font_size: tokens.metrics.font_ui_body_pt,
                row_height: tokens.metrics.min_hit_target_pt,
                z_layer: ZLayer::Workspace,
                value: Value::Bool(series.show_raw_data),
                tooltip_mode: TooltipMode::Standard,
            },
        ) {
            let mut fields = Map::new();
            fields.insert(String::from("show_raw_data"), json!(!series.show_raw_data));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        }
    }

    // Grouped Arrangement (Column & Grouped graphs)
    if matches!(gs.spec.kind, GraphKind::Column | GraphKind::Grouped) {
        ui.add_space(gap);
        widgets::subheader(ui, "Grouped Arrangement");
        ui.horizontal_wrapped(|row| {
            row.spacing_mut().item_spacing = Vec2::splat(gap);
            for (arr, lbl) in [
                (GroupedArrangement::Interleaved, "Interleaved"),
                (GroupedArrangement::Separated, "Separated"),
                (GroupedArrangement::Stacked, "Stacked"),
                (GroupedArrangement::Superimposed, "Superimposed"),
            ] {
                let wid = format!("inspector.graph.arr.{arr:?}");
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec {
                        label: lbl,
                        tooltip: "Grouped bar or point cluster arrangement",
                        max_w: 92.0,
                        selected: gs.spec.grouped_arrangement == arr,
                        enabled: ctx_in.enabled,
                        border_override: None,
                        widget_id: &wid,
                        role: "button",
                        command_id: Some("graph.setSpec"),
                        disabled_reason: None,
                    },
                ) {
                    intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "grouped_arrangement": arr } }));
                }
            }
        });
    }

    // Plot Orientation (Column / Grouped graphs)
    render_graph_orientation_chips(ui, gs, ctx_in, meta, intents);

    // Collapsible Advanced section
    ui.add_space(tokens.metrics.space_sm);
    if studio_disclosure_button(
        ui,
        tokens,
        meta,
        "inspector.graph.data.advanced_toggle",
        tr(locale, "inspector.advanced"),
        state.graph_inspector.data_advanced_open,
        ctx_in.enabled,
    ) {
        state.graph_inspector.data_advanced_open = !state.graph_inspector.data_advanced_open;
    }

    if state.graph_inspector.data_advanced_open {
        ui.add_space(gap);
        render_data_advanced_section(ui, app, gs, state, ctx_in, meta, intents);
    }

    // Footer contextual utility triggers (Bubble Plot on MV, Apply Style From)
    ui.add_space(tokens.metrics.space_sm);
    widgets::divider(ui);
    ui.add_space(gap);
    if is_mv
        && studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: "Bubble & MV Encoding",
                tooltip: "Open Multivariate Bubble Plot settings",
                selected: false,
                enabled: ctx_in.enabled,
                primary: false,
                widget_id: "inspector.graph.more_bubble",
                command_id: Some("ui.graph.bubblePlot.open"),
                disabled_reason: None,
            },
        )
    {
        intents.push_ui("ui.graph.bubblePlot.open", json!({ "sheet_id": gs.id.as_str() }));
    }
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: "Apply Style From",
            tooltip: "Clone graph styling from another sheet",
            selected: false,
            enabled: ctx_in.enabled,
            primary: false,
            widget_id: "inspector.graph.apply_style",
            command_id: Some("ui.applyStyleFrom.open"),
            disabled_reason: None,
        },
    ) {
        intents.push_ui("ui.applyStyleFrom.open", json!({ "sheet_id": gs.id.as_str() }));
    }
}

fn render_series_selector(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
) {
    if gs.spec.series.is_empty() {
        return;
    }
    let gap = tokens.metrics.space_xs;
    let sel_idx = state.graph_series_index;
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for (idx, s) in gs.spec.series.iter().enumerate() {
            let base_lbl = s.legend_label.clone().unwrap_or_else(|| format!("Series {}", idx + 1));
            let lbl = format!("● {base_lbl}");
            let rgba = series_primary_color(s);
            let swatch = rgba8_to_color32(rgba.with_alpha(255));
            let wid = format!("inspector.graph.series.{idx}");
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec {
                    label: &lbl,
                    tooltip: "Select series to format",
                    max_w: 120.0,
                    selected: idx == sel_idx,
                    enabled,
                    border_override: Some(swatch),
                    widget_id: &wid,
                    role: "button",
                    command_id: None,
                    disabled_reason: None,
                },
            ) && state.graph_series_index != idx
            {
                state.graph_series_index = idx;
                state.graph_inspector.active_popup = None;
                state.graph_inspector.reset_series_spinners();
            }
        }
    });
}

fn apply_palette_intent(gs: &GraphSheet, pal: PaletteId, intents: &mut PendingUiIntents) {
    let mut spec_patch = Map::new();
    spec_patch.insert(String::from("palette"), json!(pal));
    if !gs.spec.series.is_empty() {
        let mut next_series = gs.spec.series.clone();
        for (i, s) in next_series.iter_mut().enumerate() {
            set_series_primary_color(s, pal.color_at(i));
        }
        spec_patch.insert(String::from("series"), json!(next_series));
    }
    if let Some(mut enc) = gs.spec.multivariate.clone()
        && let ColorChannelMapping::Categorical { palette, .. } = &mut enc.color
    {
        *palette = pal;
        spec_patch.insert(String::from("multivariate"), json!(enc));
    }
    intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": Value::Object(spec_patch) }));
}

fn render_common_palette_chips(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let gap = tokens.metrics.space_xs;
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for (pal, lbl) in COMMON_PALETTES {
            let wid = format!("inspector.graph.palette.{pal:?}");
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec {
                    label: lbl,
                    tooltip: pal.label(),
                    max_w: 86.0,
                    selected: gs.spec.palette == pal,
                    enabled,
                    border_override: None,
                    widget_id: &wid,
                    role: "button",
                    command_id: Some("graph.setSpec"),
                    disabled_reason: None,
                },
            ) {
                apply_palette_intent(gs, pal, intents);
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn render_series_color_picker(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    series: &SeriesSpec,
    sel_idx: usize,
    apply_all: bool,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let cur = series_primary_color(series);
    let hex = format!("#{:02X}{:02X}{:02X}", cur.r, cur.g, cur.b);
    let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::SeriesColor);
    let (resp, clicked) = studio_menu_trigger(
        ui,
        tokens,
        meta,
        &StudioMenuTriggerSpec {
            widget_id: "inspector.graph.series_color",
            label: "Color",
            value_text: &hex,
            tooltip: "Choose series color from palette or neutral inks",
            swatch: Some(rgba8_to_color32(cur.with_alpha(255))),
            open: is_open,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setSeries"),
        },
    );
    if clicked {
        state.graph_inspector.active_popup = if is_open { None } else { Some(GraphInspectorPopup::SeriesColor) };
    }
    if state.graph_inspector.active_popup == Some(GraphInspectorPopup::SeriesColor) && ctx_in.enabled {
        let mut choices: Vec<(String, String, Rgba8)> = gs
            .spec
            .palette
            .swatches()
            .iter()
            .take(8)
            .enumerate()
            .map(|(i, &c)| (format!("inspector.graph.color.{i}"), format!("Swatch {} (#{:02X}{:02X}{:02X})", i + 1, c.r, c.g, c.b), c))
            .collect();
        choices.push((String::from("inspector.graph.color.black"), String::from("Black (#000000)"), Rgba8::BLACK));
        choices.push((String::from("inspector.graph.color.gray"), String::from("Gray (#777777)"), Rgba8::rgb(119, 119, 119)));

        let entries: Vec<ActionMenuEntry<'_>> = choices
            .iter()
            .map(|(wid, lbl, c)| {
                let checked = c.r == cur.r && c.g == cur.g && c.b == cur.b;
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, lbl)
                        .command_id(Some("graph.setSeries"))
                        .selected(checked)
                        .icon(Some(ActionMenuIcon::Check(checked))),
                )
            })
            .collect();
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique(("inspector_graph_color_popup", gs.id.as_str())),
                "popup.inspector.graph.series_color",
                "Series Color",
                ActionMenuAnchor::Trigger(resp.rect),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some((_, _, picked)) = choices.get(hit)
        {
            let mut fields = Map::new();
            fields.insert(String::from("color"), json!(picked));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
            state.graph_inspector.active_popup = None;
        } else if out.dismissed {
            state.graph_inspector.active_popup = None;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_symbol_controls(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    series: &SeriesSpec,
    sel_idx: usize,
    apply_all: bool,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let marker_opt = current_series_marker(series);
    let marker = marker_opt.unwrap_or_default();

    ui.add_space(gap);
    widgets::subheader(ui, "Symbol");
    let shapes = [
        (MarkerShape::Circle, "●", "inspector.graph.shape.Circle"),
        (MarkerShape::Square, "■", "inspector.graph.shape.Square"),
        (MarkerShape::TriangleUp, "▲", "inspector.graph.shape.TriangleUp"),
        (MarkerShape::Diamond, "◆", "inspector.graph.shape.Diamond"),
    ];
    let active_shape_idx = marker_opt.and_then(|m| shapes.iter().position(|(s, _, _)| *s == m.shape)).unwrap_or(usize::MAX);
    let seg_opts: Vec<SegmentedOption<'_>> = shapes
        .iter()
        .map(|(_, lbl, wid)| SegmentedOption { widget_id: wid, label: lbl, tooltip: Some("Set series marker shape"), value: None })
        .collect();
    if let Some(chosen_idx) = segmented_control(ui, tokens, meta, &seg_opts, active_shape_idx, ctx_in.enabled, ZLayer::Workspace) {
        let mut fields = Map::new();
        fields.insert(String::from("marker"), json!({ "shape": shapes[chosen_idx].0 }));
        push_series_patch(gs, sel_idx, apply_all, fields, intents);
    }

    ui.add_space(gap);
    if let Some(size_pt) = studio_length_spinner_pt(
        ui,
        tokens,
        meta,
        &StudioLengthSpinnerSpec {
            widget_id: "inspector.graph.symbol_size_pt",
            label: tr(locale, "fg.symbol_size"),
            command_id: Some("graph.setSeries"),
            value_pt: marker.size_pt,
            min_pt: 1.0,
            max_pt: 24.0,
            step_pt: 0.5,
            enabled: ctx_in.enabled && marker_opt.is_some(),
            allow_unit_switch: true,
        },
        &mut state.graph_inspector.symbol_size_spinner,
    ) {
        let mut fields = Map::new();
        fields.insert(String::from("marker"), json!({ "size_pt": size_pt }));
        push_series_patch(gs, sel_idx, apply_all, fields, intents);
    }

    ui.add_space(gap);
    let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::SymbolFill);
    let fill_text = if marker_opt.is_some() { marker_fill_label(marker.fill_mode) } else { "Hidden" };
    let (resp, clicked) = studio_menu_trigger(
        ui,
        tokens,
        meta,
        &StudioMenuTriggerSpec {
            widget_id: "inspector.graph.symbol_fill",
            label: tr(locale, "fg.symbol_fill"),
            value_text: fill_text,
            tooltip: "Choose symbol interior fill style",
            swatch: None,
            open: is_open,
            enabled: ctx_in.enabled && marker_opt.is_some(),
            command_id: Some("graph.setSeries"),
        },
    );
    if clicked {
        state.graph_inspector.active_popup = if is_open { None } else { Some(GraphInspectorPopup::SymbolFill) };
    }
    if state.graph_inspector.active_popup == Some(GraphInspectorPopup::SymbolFill) && ctx_in.enabled {
        let modes = [
            ("inspector.graph.fill.filled", "Filled", MarkerFillMode::Filled),
            ("inspector.graph.fill.open", "Open", MarkerFillMode::Open),
            ("inspector.graph.fill.semi_top", "Semi-Top", MarkerFillMode::SemiFilledTop),
            ("inspector.graph.fill.semi_bottom", "Semi-Bottom", MarkerFillMode::SemiFilledBottom),
        ];
        let entries: Vec<ActionMenuEntry<'_>> = modes
            .iter()
            .map(|(wid, lbl, m)| {
                let checked = marker.fill_mode == *m;
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, lbl)
                        .command_id(Some("graph.setSeries"))
                        .selected(checked)
                        .icon(Some(ActionMenuIcon::Check(checked))),
                )
            })
            .collect();
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique(("inspector_graph_fill_popup", gs.id.as_str())),
                "popup.inspector.graph.symbol_fill",
                "Symbol Fill",
                ActionMenuAnchor::Trigger(resp.rect),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(&(_, _, mode)) = modes.get(hit)
        {
            let mut fields = Map::new();
            fields.insert(String::from("marker"), json!({ "fill_mode": mode }));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
            state.graph_inspector.active_popup = None;
        } else if out.dismissed {
            state.graph_inspector.active_popup = None;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_line_controls(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    series: &SeriesSpec,
    sel_idx: usize,
    apply_all: bool,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let line_info = current_series_line(series);
    let is_scatter = matches!(series.gdo, GraphicalDataObject::ScatterAndLine { .. });

    ui.add_space(gap);
    widgets::subheader(ui, "Line");

    if is_scatter {
        let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::LineStyle);
        let style_text = line_info.map_or("None", |(dash, _)| line_dash_label(dash));
        let (resp, clicked) = studio_menu_trigger(
            ui,
            tokens,
            meta,
            &StudioMenuTriggerSpec {
                widget_id: "inspector.graph.line_dash",
                label: tr(locale, "fg.line_dash"),
                value_text: style_text,
                tooltip: "Set connecting line dash pattern or hide line",
                swatch: None,
                open: is_open,
                enabled: ctx_in.enabled,
                command_id: Some("graph.setSeries"),
            },
        );
        if clicked {
            state.graph_inspector.active_popup = if is_open { None } else { Some(GraphInspectorPopup::LineStyle) };
        }
        if state.graph_inspector.active_popup == Some(GraphInspectorPopup::LineStyle) && ctx_in.enabled {
            let options: [(&str, &str, Option<LineDashStyle>); 5] = [
                ("inspector.graph.line_dash.solid", "Solid", Some(LineDashStyle::Solid)),
                ("inspector.graph.line_dash.dashed", "Dashed", Some(LineDashStyle::Dashed)),
                ("inspector.graph.line_dash.dotted", "Dotted", Some(LineDashStyle::Dotted)),
                ("inspector.graph.line_dash.long_dash", "Long Dash", Some(LineDashStyle::LongDash)),
                ("inspector.graph.line_dash.none", "None", None),
            ];
            let cur_dash = line_info.map(|(d, _)| d);
            let entries: Vec<ActionMenuEntry<'_>> = options
                .iter()
                .map(|(wid, lbl, opt)| {
                    let checked = cur_dash == *opt;
                    ActionMenuEntry::Item(
                        ActionMenuItem::menu_item(wid, lbl)
                            .command_id(Some("graph.setSeries"))
                            .selected(checked)
                            .icon(Some(ActionMenuIcon::Check(checked))),
                    )
                })
                .collect();
            let out = action_menu_popup(
                ui.ctx(),
                tokens,
                Some(meta),
                ActionMenuSpec::dropdown(
                    egui::Id::unique(("inspector_graph_line_popup", gs.id.as_str())),
                    "popup.inspector.graph.line_dash",
                    "Line Style",
                    ActionMenuAnchor::Trigger(resp.rect),
                ),
                &entries,
            );
            if let Some(hit) = out.clicked_entry
                && let Some(&(_, _, opt)) = options.get(hit)
            {
                let mut fields = Map::new();
                match opt {
                    Some(dash) => {
                        let color = series_primary_color(series);
                        fields.insert(String::from("connecting_line"), json!({ "dash_style": dash, "color": color }));
                    }
                    None => {
                        fields.insert(String::from("connecting_line"), Value::Null);
                    }
                }
                push_series_patch(gs, sel_idx, apply_all, fields, intents);
                state.graph_inspector.active_popup = None;
            } else if out.dismissed {
                state.graph_inspector.active_popup = None;
            }
        }
        ui.add_space(gap);
    }

    let cur_width = line_info.map_or(1.5, |(_, w)| w);
    if let Some(width_pt) = studio_length_spinner_pt(
        ui,
        tokens,
        meta,
        &StudioLengthSpinnerSpec {
            widget_id: "inspector.graph.line_width_pt",
            label: "Line Width",
            command_id: Some("graph.setSeries"),
            value_pt: cur_width,
            min_pt: 0.25,
            max_pt: 8.0,
            step_pt: 0.25,
            enabled: ctx_in.enabled && line_info.is_some(),
            allow_unit_switch: true,
        },
        &mut state.graph_inspector.line_width_spinner,
    ) {
        if matches!(series.gdo, GraphicalDataObject::BeforeAfterLines { .. }) {
            let mut next_gdo = series.gdo.clone();
            if let GraphicalDataObject::BeforeAfterLines { stroke_width_pt, .. } = &mut next_gdo {
                *stroke_width_pt = width_pt;
            }
            let mut fields = Map::new();
            fields.insert(String::from("gdo"), json!(next_gdo));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        } else {
            let mut fields = Map::new();
            fields.insert(String::from("connecting_line"), json!({ "stroke_width_pt": width_pt }));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_bar_width_controls(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    series: &SeriesSpec,
    sel_idx: usize,
    apply_all: bool,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let cur_override = series.bar_width_override_pt;
    let disp_w = cur_override.unwrap_or(24.0);

    ui.add_space(gap);
    widgets::subheader(ui, tr(locale, "fg.bar_width"));
    if let Some(width_pt) = studio_length_spinner_pt(
        ui,
        tokens,
        meta,
        &StudioLengthSpinnerSpec {
            widget_id: "inspector.graph.bar_width_pt",
            label: tr(locale, "fg.bar_width"),
            command_id: Some("graph.setSeries"),
            value_pt: disp_w,
            min_pt: 2.0,
            max_pt: 120.0,
            step_pt: 1.0,
            enabled: ctx_in.enabled,
            allow_unit_switch: true,
        },
        &mut state.graph_inspector.bar_width_spinner,
    ) {
        let mut fields = Map::new();
        fields.insert(String::from("bar_width_pt"), json!(width_pt));
        push_series_patch(gs, sel_idx, apply_all, fields, intents);
    }

    ui.add_space(gap);
    let is_auto = cur_override.is_none();
    if studio_chip(
        ui,
        tokens,
        meta,
        &StudioChipSpec {
            label: tr(locale, "fg.bar_width_auto"),
            tooltip: "Reset bar width to automatic slot sizing",
            max_w: 112.0,
            selected: is_auto,
            enabled: ctx_in.enabled && !is_auto,
            border_override: None,
            widget_id: "inspector.graph.bar_width_auto",
            role: "button",
            command_id: Some("graph.setSeries"),
            disabled_reason: is_auto.then_some("Bar width is already set to Auto"),
        },
    ) {
        let mut fields = Map::new();
        fields.insert(String::from("bar_width_pt"), Value::Null);
        push_series_patch(gs, sel_idx, apply_all, fields, intents);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_error_bar_controls(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    series: &SeriesSpec,
    sel_idx: usize,
    apply_all: bool,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let gap = tokens.metrics.space_xs;
    let cur_eb = series.y_error_bars;
    let cur_metric = cur_eb.map(|e| e.metric);

    ui.add_space(gap);
    widgets::subheader(ui, "Error Bars");

    let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::ErrorBarMetric);
    let (resp, clicked) = studio_menu_trigger(
        ui,
        tokens,
        meta,
        &StudioMenuTriggerSpec {
            widget_id: "inspector.graph.eb_metric",
            label: "Metric",
            value_text: error_bar_metric_label(cur_metric),
            tooltip: "Select Y error bar dispersion metric",
            swatch: None,
            open: is_open,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setSeries"),
        },
    );
    if clicked {
        state.graph_inspector.active_popup = if is_open { None } else { Some(GraphInspectorPopup::ErrorBarMetric) };
    }
    if state.graph_inspector.active_popup == Some(GraphInspectorPopup::ErrorBarMetric) && ctx_in.enabled {
        let options = [
            ("inspector.graph.eb.off", "Off", None),
            ("inspector.graph.eb.sd", "SD", Some(ErrorBarMetric::Sd)),
            ("inspector.graph.eb.sem", "SEM", Some(ErrorBarMetric::Sem)),
            ("inspector.graph.eb.ci95", "95% CI", Some(ErrorBarMetric::ConfidenceInterval95)),
            ("inspector.graph.eb.iqr", "IQR", Some(ErrorBarMetric::InterquartileRange)),
            ("inspector.graph.eb.range", "Range", Some(ErrorBarMetric::Range)),
        ];
        let entries: Vec<ActionMenuEntry<'_>> = options
            .iter()
            .map(|(wid, lbl, m)| {
                let checked = cur_metric == *m;
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, lbl)
                        .command_id(Some("graph.setSeries"))
                        .selected(checked)
                        .icon(Some(ActionMenuIcon::Check(checked))),
                )
            })
            .collect();
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique(("inspector_graph_eb_popup", gs.id.as_str())),
                "popup.inspector.graph.eb_metric",
                "Error Bar Metric",
                ActionMenuAnchor::Trigger(resp.rect),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(&(_, _, opt)) = options.get(hit)
        {
            let val = match opt {
                None => Value::Null,
                Some(m) => json!(ErrorBarSpec {
                    metric: m,
                    direction: cur_eb.map_or(ErrorBarDirection::Both, |e| e.direction),
                    ..cur_eb.unwrap_or_default()
                }),
            };
            let mut fields = Map::new();
            fields.insert(String::from("y_error_bars"), val);
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
            state.graph_inspector.active_popup = None;
        } else if out.dismissed {
            state.graph_inspector.active_popup = None;
        }
    }

    if let Some(eb) = cur_eb {
        ui.add_space(gap);
        let dirs = [
            (ErrorBarDirection::Both, "Both", "inspector.graph.eb_dir.both"),
            (ErrorBarDirection::UpperOnly, "Upper", "inspector.graph.eb_dir.upper"),
            (ErrorBarDirection::LowerOnly, "Lower", "inspector.graph.eb_dir.lower"),
        ];
        let active_dir = dirs.iter().position(|(d, _, _)| *d == eb.direction).unwrap_or(0);
        let opts: Vec<SegmentedOption<'_>> = dirs
            .iter()
            .map(|(_, lbl, wid)| SegmentedOption { widget_id: wid, label: lbl, tooltip: Some("Set error bar direction"), value: None })
            .collect();
        if let Some(chosen) = segmented_control(ui, tokens, meta, &opts, active_dir, ctx_in.enabled, ZLayer::Workspace) {
            let mut next_eb = eb;
            next_eb.direction = dirs[chosen].0;
            let mut fields = Map::new();
            fields.insert(String::from("y_error_bars"), json!(next_eb));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        }
    }
}

fn render_graph_orientation_chips(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !matches!(gs.spec.kind, GraphKind::Column | GraphKind::Grouped) {
        return;
    }
    let gap = ctx_in.tokens.metrics.space_xs;
    ui.add_space(gap);
    widgets::subheader(ui, "Orientation");
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for (slug, lbl, target) in
            [("vertical", "Vertical", CartesianOrientation::Vertical), ("horizontal", "Horizontal", CartesianOrientation::Horizontal)]
        {
            if studio_chip(
                row,
                ctx_in.tokens,
                meta,
                &StudioChipSpec {
                    label: lbl,
                    tooltip: "Orient column or grouped plot vertically or horizontally",
                    max_w: 96.0,
                    selected: gs.spec.orientation == target,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: &format!("inspector.graph.orientation.{slug}"),
                    role: "button",
                    command_id: Some("graph.setSpec"),
                    disabled_reason: None,
                },
            ) {
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "orientation": slug }));
            }
        }
    });
}

fn render_data_advanced_section(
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
    let sel_idx = state.graph_series_index;
    let apply_all = state.graph_inspector.apply_all_series;
    let is_heatmap = gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let is_mv = gs.spec.kind == GraphKind::MultipleVariables;

    if is_heatmap {
        advanced_mv_heatmap::render_heatmap_advanced(ui, app, gs, state, ctx_in, meta, intents);
        return;
    }
    if is_mv {
        advanced_mv_heatmap::render_mv_advanced(ui, app, gs, state, ctx_in, meta, intents);
        ui.add_space(gap);
        render_advanced_palette_and_cvd(ui, gs, state, ctx_in, meta, intents);
        return;
    }

    if let Some(series) = gs.spec.series.get(sel_idx) {
        // Opacity
        widgets::dim_label(ui, tr(locale, "fg.opacity"));
        let cur_alpha = extract_series_alpha_byte(&series.gdo);
        let cur_pct = ((f64::from(cur_alpha) / 255.0) * 100.0).round() as u8;
        ui.horizontal_wrapped(|row| {
            row.spacing_mut().item_spacing = Vec2::splat(gap);
            for pct in [25u8, 50, 75, 100] {
                let lbl = format!("{pct}%");
                let wid = format!("inspector.graph.alpha.{pct}");
                let alpha_u8 = ((f64::from(pct) / 100.0) * 255.0).round().clamp(0.0, 255.0) as u8;
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec {
                        label: &lbl,
                        tooltip: "Set series opacity percentage",
                        max_w: 48.0,
                        selected: cur_pct.abs_diff(pct) <= 4,
                        enabled: ctx_in.enabled,
                        border_override: None,
                        widget_id: &wid,
                        role: "button",
                        command_id: Some("graph.setSeries"),
                        disabled_reason: None,
                    },
                ) {
                    let mut fields = Map::new();
                    fields.insert(String::from("alpha"), json!(alpha_u8));
                    push_series_patch(gs, sel_idx, apply_all, fields, intents);
                }
            }
        });

        // Show symbols toggle (ScatterAndLine / BeforeAfterLines)
        if matches!(series.gdo, GraphicalDataObject::ScatterAndLine { .. } | GraphicalDataObject::BeforeAfterLines { .. }) {
            let show_symbols = current_series_marker(series).is_some();
            ui.add_space(gap);
            if choice_row(
                ui,
                tokens,
                meta,
                ChoiceRowSpec {
                    widget_id: "inspector.graph.show_symbols",
                    label: "Show symbols",
                    checked: show_symbols,
                    is_radio: false,
                    enabled: ctx_in.enabled,
                    disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
                    font_size: tokens.metrics.font_ui_body_pt,
                    row_height: tokens.metrics.min_hit_target_pt,
                    z_layer: ZLayer::Workspace,
                    value: Value::Bool(show_symbols),
                    tooltip_mode: TooltipMode::Standard,
                },
            ) {
                let mut fields = Map::new();
                if show_symbols {
                    fields.insert(String::from("marker"), Value::Null);
                } else {
                    let color = series_primary_color(series);
                    fields.insert(String::from("marker"), json!(MarkerStyle { fill_color: color, stroke_color: color, ..MarkerStyle::default() }));
                }
                push_series_patch(gs, sel_idx, apply_all, fields, intents);
            }
        }

        // Series Display switch (Scatter / Line vs Bar with Replicates)
        if matches!(gs.spec.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped) {
            let is_scatter = matches!(series.gdo, GraphicalDataObject::ScatterAndLine { .. });
            let is_bar = matches!(series.gdo, GraphicalDataObject::BarWithReplicates { .. });
            ui.add_space(gap);
            widgets::dim_label(ui, "Series Display");
            ui.horizontal_wrapped(|row| {
                row.spacing_mut().item_spacing = Vec2::splat(gap);
                for (slug, lbl, target_bar, selected) in
                    [("scatter_line", "Scatter / Line", false, is_scatter), ("bar_replicates", "Bar with Replicates", true, is_bar)]
                {
                    if studio_chip(
                        row,
                        tokens,
                        meta,
                        &StudioChipSpec {
                            label: lbl,
                            tooltip: "Switch series graphical representation",
                            max_w: 132.0,
                            selected,
                            enabled: ctx_in.enabled,
                            border_override: None,
                            widget_id: &format!("inspector.graph.series_gdo.{slug}"),
                            role: "button",
                            command_id: Some("graph.setSeries"),
                            disabled_reason: None,
                        },
                    ) {
                        let color = series_primary_color(series);
                        let next_gdo = if target_bar {
                            GraphicalDataObject::BarWithReplicates {
                                summary: SummaryMeasure::Mean,
                                fill_color: color.with_alpha(200),
                                border_color: color,
                                border_width_pt: 1.0,
                                replicate_overlay: None,
                            }
                        } else {
                            GraphicalDataObject::ScatterAndLine {
                                marker: Some(MarkerStyle { fill_color: color, stroke_color: color, ..MarkerStyle::default() }),
                                line: Some(ConnectingLineStyle {
                                    kind: LineConnectionKind::PointToPoint,
                                    dash_style: LineDashStyle::Solid,
                                    stroke_width_pt: 1.5,
                                    color,
                                }),
                                area_fill: None,
                                replicate_lines: ReplicateLineMode::SummaryCenter,
                            }
                        };
                        let mut fields = Map::new();
                        fields.insert(String::from("gdo"), json!(next_gdo));
                        push_series_patch(gs, sel_idx, apply_all, fields, intents);
                    }
                }
            });
        }

        // Connecting Line Mode (Summary center vs Individual trajectories)
        if let GraphicalDataObject::ScatterAndLine { replicate_lines, .. } = series.gdo {
            ui.add_space(gap);
            widgets::dim_label(ui, "Connecting Line Mode");
            ui.horizontal_wrapped(|row| {
                row.spacing_mut().item_spacing = Vec2::splat(gap);
                for (slug, lbl, mode) in [
                    ("summary_center", "Summary center", ReplicateLineMode::SummaryCenter),
                    ("individual_trajectories", "Individual trajectories", ReplicateLineMode::IndividualReplicateTrajectories),
                ] {
                    if studio_chip(
                        row,
                        tokens,
                        meta,
                        &StudioChipSpec {
                            label: lbl,
                            tooltip: "Connect replicate centers or individual subject trajectories",
                            max_w: 140.0,
                            selected: replicate_lines == mode,
                            enabled: ctx_in.enabled,
                            border_override: None,
                            widget_id: &format!("inspector.graph.replicate_lines.{slug}"),
                            role: "button",
                            command_id: Some("graph.setSeries"),
                            disabled_reason: None,
                        },
                    ) {
                        let mut fields = Map::new();
                        fields.insert(String::from("replicate_lines"), json!(mode));
                        push_series_patch(gs, sel_idx, apply_all, fields, intents);
                    }
                }
            });
        }

        // Bar Border Width
        if let GraphicalDataObject::BarWithReplicates { border_width_pt, .. } | GraphicalDataObject::FloatingBar { border_width_pt, .. } = series.gdo
        {
            ui.add_space(gap);
            if let Some(w) = studio_length_spinner_pt(
                ui,
                tokens,
                meta,
                &StudioLengthSpinnerSpec {
                    widget_id: "inspector.graph.bar_border_width_pt",
                    label: tr(locale, "fg.bar_border"),
                    command_id: Some("graph.setSeries"),
                    value_pt: border_width_pt,
                    min_pt: 0.0,
                    max_pt: 6.0,
                    step_pt: 0.25,
                    enabled: ctx_in.enabled,
                    allow_unit_switch: true,
                },
                &mut state.graph_inspector.bar_border_spinner,
            ) {
                let mut fields = Map::new();
                fields.insert(String::from("border_width_pt"), json!(w));
                push_series_patch(gs, sel_idx, apply_all, fields, intents);
            }
        }

        // Error Bar Stroke Width
        if let Some(eb) = series.y_error_bars {
            ui.add_space(gap);
            if let Some(w) = studio_length_spinner_pt(
                ui,
                tokens,
                meta,
                &StudioLengthSpinnerSpec {
                    widget_id: "inspector.graph.error_bar_stroke_pt",
                    label: tr(locale, "fg.error_stroke"),
                    command_id: Some("graph.setSeries"),
                    value_pt: eb.stroke_width_pt,
                    min_pt: 0.25,
                    max_pt: 6.0,
                    step_pt: 0.25,
                    enabled: ctx_in.enabled,
                    allow_unit_switch: false,
                },
                &mut state.graph_inspector.error_bar_stroke_spinner,
            ) {
                let mut next_eb = eb;
                next_eb.stroke_width_pt = w;
                let mut fields = Map::new();
                fields.insert(String::from("y_error_bars"), json!(next_eb));
                push_series_patch(gs, sel_idx, apply_all, fields, intents);
            }
        }

        // Half-Violin + Points (Raincloud)
        if let GraphicalDataObject::Violin { half_violin_with_points, .. } = series.gdo {
            ui.add_space(gap);
            if choice_row(
                ui,
                tokens,
                meta,
                ChoiceRowSpec {
                    widget_id: "inspector.graph.half_violin_with_points",
                    label: "Half-Violin + Points (Raincloud)",
                    checked: half_violin_with_points,
                    is_radio: false,
                    enabled: ctx_in.enabled,
                    disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
                    font_size: tokens.metrics.font_ui_body_pt,
                    row_height: tokens.metrics.min_hit_target_pt,
                    z_layer: ZLayer::Workspace,
                    value: Value::Bool(half_violin_with_points),
                    tooltip_mode: TooltipMode::Standard,
                },
            ) {
                let mut next_gdo = series.gdo.clone();
                if let GraphicalDataObject::Violin { half_violin_with_points: ref mut half, .. } = next_gdo {
                    *half = !*half;
                }
                let mut fields = Map::new();
                fields.insert(String::from("gdo"), json!(next_gdo));
                push_series_patch(gs, sel_idx, apply_all, fields, intents);
            }
        }

        // Series Y Axis Binding (Left Y / Right Y2)
        ui.add_space(gap);
        widgets::dim_label(ui, tr(locale, "fg.series_y_axis"));
        ui.horizontal_wrapped(|row| {
            row.spacing_mut().item_spacing = Vec2::splat(gap);
            for (slug, lbl, y2_target) in [("left_y", "Left Y", false), ("right_y2", "Right Y2", true)] {
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec {
                        label: lbl,
                        tooltip: "Bind series to Left Y or Right Y2 axis",
                        max_w: 84.0,
                        selected: series.bind_to_right_y2 == y2_target,
                        enabled: ctx_in.enabled,
                        border_override: None,
                        widget_id: &format!("inspector.graph.series_axis.{slug}"),
                        role: "button",
                        command_id: Some("graph.setSeries"),
                        disabled_reason: None,
                    },
                ) {
                    let mut fields = Map::new();
                    fields.insert(String::from("bind_to_right_y2"), json!(y2_target));
                    push_series_patch(gs, sel_idx, apply_all, fields, intents);
                }
            }
        });

        // Horizontal Nudge (X)
        ui.add_space(gap);
        let off_cfg = ScrubUnitFieldConfig {
            command_id: Some("graph.setSeries"),
            step_per_pt: 0.05,
            decimals: 2,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
            allow_unit_switch: false,
            ..ScrubUnitFieldConfig::new("inspector.graph.series_offset_x", "Horizontal Nudge (X)", -1000.0, 1000.0)
        };
        if let Some(x_val) =
            studio_numeric_spinner(ui, tokens, meta, series.offset.x_data, &mut state.graph_inspector.series_offset_x_spinner, off_cfg)
        {
            let mut fields = Map::new();
            fields.insert(String::from("offset"), json!({ "x_data": x_val }));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        }

        // Regression Overlay (XY graphs)
        if gs.spec.kind == GraphKind::Xy {
            let compatible_fits: Vec<&ResultSheet> = app.document().result_sheets.iter().filter(|rs| is_xy_overlay_compatible_result(rs)).collect();
            if !compatible_fits.is_empty() || series.regression_overlay.is_some() {
                ui.add_space(gap);
                widgets::dim_label(ui, tr(locale, "fg.regression_overlay"));
                ui.horizontal_wrapped(|row| {
                    row.spacing_mut().item_spacing = Vec2::splat(gap);
                    for (idx, rs) in compatible_fits.iter().enumerate() {
                        let selected = series.regression_overlay.as_ref().is_some_and(|o| o.result_sheet_id == rs.id);
                        if studio_chip(
                            row,
                            tokens,
                            meta,
                            &StudioChipSpec {
                                label: rs.title(),
                                tooltip: "Attach fitted regression curve overlay to series",
                                max_w: 140.0,
                                selected,
                                enabled: ctx_in.enabled,
                                border_override: None,
                                widget_id: &format!("inspector.graph.overlay.attach.{idx}"),
                                role: "button",
                                command_id: Some("graph.setRegressionOverlay"),
                                disabled_reason: None,
                            },
                        ) {
                            let mut payload = Map::new();
                            payload.insert(String::from("sheet_id"), json!(gs.id.as_str()));
                            payload.insert(String::from("result_sheet_id"), json!(rs.id.as_str()));
                            payload.insert(String::from("show_confidence_band"), json!(true));
                            payload.insert(String::from("show_prediction_band"), json!(false));
                            if apply_all {
                                payload.insert(String::from("all_series"), json!(true));
                            } else {
                                payload.insert(String::from("series_index"), json!(sel_idx));
                            }
                            intents.push_engine("graph.setRegressionOverlay", Value::Object(payload));
                        }
                    }
                    if series.regression_overlay.is_some()
                        && studio_chip(
                            row,
                            tokens,
                            meta,
                            &StudioChipSpec {
                                label: tr(locale, "fg.clear_overlay"),
                                tooltip: "Remove regression curve overlay from series",
                                max_w: 96.0,
                                selected: false,
                                enabled: ctx_in.enabled,
                                border_override: None,
                                widget_id: "inspector.graph.overlay.clear",
                                role: "button",
                                command_id: Some("graph.setRegressionOverlay"),
                                disabled_reason: None,
                            },
                        )
                    {
                        let mut payload = Map::new();
                        payload.insert(String::from("sheet_id"), json!(gs.id.as_str()));
                        payload.insert(String::from("clear"), json!(true));
                        if apply_all {
                            payload.insert(String::from("all_series"), json!(true));
                        } else {
                            payload.insert(String::from("series_index"), json!(sel_idx));
                        }
                        intents.push_engine("graph.setRegressionOverlay", Value::Object(payload));
                    }
                });
            }

            if series.regression_overlay.is_some() {
                ui.add_space(gap);
                if choice_row(
                    ui,
                    tokens,
                    meta,
                    ChoiceRowSpec {
                        widget_id: "inspector.graph.hide_fitted_curve",
                        label: "Fitted curve overlay",
                        checked: true,
                        is_radio: false,
                        enabled: ctx_in.enabled,
                        disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
                        font_size: tokens.metrics.font_ui_body_pt,
                        row_height: tokens.metrics.min_hit_target_pt,
                        z_layer: ZLayer::Workspace,
                        value: Value::Bool(true),
                        tooltip_mode: TooltipMode::Standard,
                    },
                ) {
                    let mut fields = Map::new();
                    fields.insert(String::from("regression_overlay"), Value::Null);
                    push_series_patch(gs, sel_idx, apply_all, fields, intents);
                }
            }
        }
    }

    // Forest Plot / Estimation Plot toggles
    if gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot) {
        ui.add_space(gap);
        if choice_row(
            ui,
            tokens,
            meta,
            ChoiceRowSpec {
                widget_id: "inspector.graph.forest_show_pooled_diamond",
                label: "Show pooled summary diamond",
                checked: gs.spec.forest_show_pooled_diamond,
                is_radio: false,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
                font_size: tokens.metrics.font_ui_body_pt,
                row_height: tokens.metrics.min_hit_target_pt,
                z_layer: ZLayer::Workspace,
                value: Value::Bool(gs.spec.forest_show_pooled_diamond),
                tooltip_mode: TooltipMode::Standard,
            },
        ) {
            intents.push_engine(
                "graph.setSpec",
                json!({ "sheet_id": gs.id.as_str(), "forest_show_pooled_diamond": !gs.spec.forest_show_pooled_diamond }),
            );
        }
    }
    if gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot) {
        ui.add_space(gap);
        if choice_row(
            ui,
            tokens,
            meta,
            ChoiceRowSpec {
                widget_id: "inspector.graph.estimation_paired_lines",
                label: "Connect matched pairs with slope lines",
                checked: gs.spec.estimation_paired_lines,
                is_radio: false,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
                font_size: tokens.metrics.font_ui_body_pt,
                row_height: tokens.metrics.min_hit_target_pt,
                z_layer: ZLayer::Workspace,
                value: Value::Bool(gs.spec.estimation_paired_lines),
                tooltip_mode: TooltipMode::Standard,
            },
        ) {
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation_paired_lines": !gs.spec.estimation_paired_lines }));
        }
    }

    ui.add_space(gap);
    render_advanced_palette_and_cvd(ui, gs, state, ctx_in, meta, intents);
}

fn render_advanced_palette_and_cvd(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let gap = tokens.metrics.space_xs;
    widgets::dim_label(ui, "All Color Palettes");
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for &pal in &PaletteId::ALL {
            let wid = format!("inspector.graph.adv_palette.{pal:?}");
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec {
                    label: pal.label(),
                    tooltip: pal.label(),
                    max_w: 112.0,
                    selected: gs.spec.palette == pal,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: &wid,
                    role: "button",
                    command_id: Some("graph.setSpec"),
                    disabled_reason: None,
                },
            ) {
                apply_palette_intent(gs, pal, intents);
            }
        }
    });

    ui.add_space(gap);
    let sw_w = tokens.metrics.space_xl;
    let sw_h = tokens.metrics.space_md + tokens.metrics.space_xs;
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = tokens.metrics.space_xxs;
        for idx in 0..gs.spec.palette.swatches().len().min(8) {
            let base = gs.spec.palette.color_at(idx);
            let shown = match state.graph_inspector.cvd_preview {
                Some(kind) => simulate_cvd(base, kind, 1.0),
                None => base,
            };
            let (r, _) = row.allocate_exact_size(Vec2::new(sw_w, sw_h), Sense::hover());
            row.painter().rect_filled(r, CornerRadius::same(tokens.metrics.radius_sm), rgba8_to_color32(shown));
        }
    });

    ui.add_space(gap);
    widgets::dim_label(ui, "CVD Swatch Preview");
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for (slug, lbl, cvd) in [
            ("none", "Normal", None),
            ("protan", "Protan", Some(CvdKind::Protanopia)),
            ("deutan", "Deutan", Some(CvdKind::Deuteranopia)),
            ("tritan", "Tritan", Some(CvdKind::Tritanopia)),
            ("achroma", "Grayscale", Some(CvdKind::Achromatopsia)),
        ] {
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec {
                    label: lbl,
                    tooltip: "Simulate color vision deficiency on palette swatches",
                    max_w: 76.0,
                    selected: state.graph_inspector.cvd_preview == cvd,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: &format!("inspector.graph.cvd.{slug}"),
                    role: "button",
                    command_id: None,
                    disabled_reason: None,
                },
            ) {
                state.graph_inspector.cvd_preview = cvd;
            }
        }
    });
}
