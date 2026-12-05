//! Graph Inspector `Data` tab: series target selector (`All series` + colored-dot chips),
//! aligned per-series appearance controls (`Color`, `Symbol`, `Line`, `Bars`, `Error Bars`),
//! graph-wide styling (`Palette`, `Grouped Arrangement`, `Orientation`), and collapsible `Advanced`.

use curvebook_doc::{
    CartesianOrientation, ColorChannelMapping, ConnectingLineStyle, DiagnosticPlotKind, ErrorBarDirection, ErrorBarMetric, EstimationComparisonMode,
    EstimationEffectSize, GraphKind, GraphSheet, GraphicalDataObject, GroupedArrangement, LineConnectionKind, MAX_VOLCANO_AUTO_LABELS,
    ReplicateLineMode, ResultSheet, SeriesSpec, SummaryMeasure, VolcanoLabelMode, VolcanoLabelRank,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{CvdKind, LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, PaletteId, Rgba8, simulate_cvd};
use egui::{Color32, CornerRadius, Sense, Vec2};
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::egui_shell::ui_kit::{
    ActionMenuAnchor, ActionMenuEntry, ActionMenuIcon, ActionMenuItem, ActionMenuSpec, SegmentedOption, SwitchRowSpec, TickSliderSpec,
    TickSliderStop, TooltipMode, action_menu_popup, segmented_control, switch_row, tick_slider,
};
use crate::egui_shell::unit_spinners::ScrubUnitFieldConfig;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, rgba8_to_color32, widgets};
use crate::i18n::{tr, tr_or_fallback};
use crate::inspect::ZLayer;

use super::super::helpers::{
    SeriesChipSwatch, StudioButtonSpec, StudioChipSpec, StudioLengthSpinnerSpec, StudioMenuTriggerSpec, StudioPaletteTriggerSpec,
    StudioSeriesChipSpec, StudioSpinnerOutcome, studio_chip, studio_disclosure_button, studio_full_button, studio_length_spinner_pt,
    studio_menu_trigger, studio_numeric_spinner, studio_palette_menu_trigger, studio_section_header, studio_series_chip, studio_sized_button,
    studio_two_col_row,
};
use super::super::{PendingStudioEditOp, TrailingStudioContext, TrailingStudioEguiState};
use super::{GraphInspectorPopup, advanced_mv_heatmap, push_per_series_patches, push_series_patch, series_primary_color, set_series_primary_color};

const ALL_PALETTES: [PaletteId; 6] = [
    PaletteId::OkabeIto,
    PaletteId::PaulTolBright,
    PaletteId::PaulTolMuted,
    PaletteId::PaulTolHighContrast,
    PaletteId::PaulTolVibrant,
    PaletteId::MonochromePrint,
];

pub(in crate::egui_shell) fn common_palette_label(locale: &str, pal: PaletteId) -> &'static str {
    match pal {
        PaletteId::OkabeIto => "Okabe-Ito",
        PaletteId::PaulTolBright => "Tol Bright",
        PaletteId::PaulTolMuted => "Tol Muted",
        PaletteId::ColorBrewerSet2 => "Set2",
        PaletteId::ColorBrewerDark2 => "Dark2",
        PaletteId::MonochromePrint => tr(locale, "inspector.palette.mono"),
        _ => advanced_palette_label(locale, pal),
    }
}

fn advanced_palette_label(locale: &str, pal: PaletteId) -> &'static str {
    match pal {
        PaletteId::OkabeIto => tr(locale, "inspector.palette.okabe_ito_cvd"),
        PaletteId::PaulTolBright => "Paul Tol Bright",
        PaletteId::PaulTolMuted => "Paul Tol Muted",
        PaletteId::PaulTolHighContrast => tr(locale, "inspector.palette.paul_tol_high_contrast"),
        PaletteId::PaulTolVibrant => "Paul Tol Vibrant",
        PaletteId::ColorBrewerSet2 => "ColorBrewer Set2",
        PaletteId::ColorBrewerDark2 => "ColorBrewer Dark2",
        PaletteId::MonochromePrint => tr(locale, "inspector.palette.monochrome_print"),
    }
}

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

fn marker_fill_label(locale: &str, mode: MarkerFillMode) -> &'static str {
    match mode {
        MarkerFillMode::Filled => tr(locale, "inspector.graph.fill.filled"),
        MarkerFillMode::Open => tr(locale, "inspector.graph.fill.open"),
        MarkerFillMode::SemiFilledTop => tr(locale, "inspector.graph.fill.semi_top"),
        MarkerFillMode::SemiFilledBottom => tr(locale, "inspector.graph.fill.semi_bottom"),
        MarkerFillMode::SemiFilledLeft => tr(locale, "inspector.graph.fill.semi_left"),
        MarkerFillMode::SemiFilledRight => tr(locale, "inspector.graph.fill.semi_right"),
    }
}

fn line_dash_label(locale: &str, dash: LineDashStyle) -> &'static str {
    match dash {
        LineDashStyle::Solid => tr(locale, "inspector.graph.line_dash.solid"),
        LineDashStyle::Dashed => tr(locale, "inspector.graph.line_dash.dashed"),
        LineDashStyle::Dotted => tr(locale, "inspector.graph.line_dash.dotted"),
        LineDashStyle::LongDash => tr(locale, "inspector.graph.line_dash.long_dash"),
        LineDashStyle::DashDot => tr(locale, "inspector.graph.line_dash.dash_dot"),
        LineDashStyle::DashDotDot => tr(locale, "inspector.graph.line_dash.dash_dot_dot"),
    }
}

fn error_bar_metric_label(locale: &str, metric: Option<ErrorBarMetric>) -> &'static str {
    match metric {
        None => tr(locale, "import_preview.filter.none"),
        Some(ErrorBarMetric::Sd) => "SD",
        Some(ErrorBarMetric::Sem) => "SEM",
        Some(ErrorBarMetric::ConfidenceInterval95) => tr(locale, "inspector.graph.eb.ci95"),
        Some(ErrorBarMetric::InterquartileRange) => "IQR",
        Some(ErrorBarMetric::Range) => tr(locale, "inspector.graph.eb.range"),
        Some(ErrorBarMetric::ExplicitSubcolumns) => tr(locale, "inspector.graph.eb.explicit"),
    }
}

fn uniform_by<T: Copy + PartialEq>(targets: &[SeriesSpec], f: impl Fn(&SeriesSpec) -> T) -> Option<T> {
    let first = f(targets.first()?);
    targets[1..].iter().all(|s| f(s) == first).then_some(first)
}

fn uniform_rgb(targets: &[SeriesSpec]) -> Option<Rgba8> {
    let first = series_primary_color(targets.first()?);
    targets[1..]
        .iter()
        .all(|s| {
            let c = series_primary_color(s);
            c.r == first.r && c.g == first.g && c.b == first.b
        })
        .then_some(first)
}

fn uniform_eb_direction(targets: &[SeriesSpec]) -> Option<ErrorBarDirection> {
    let mut dirs = targets.iter().filter_map(|s| s.y_error_bars.map(|e| e.direction));
    let first = dirs.next()?;
    dirs.all(|d| d == first).then_some(first)
}

fn push_existing_error_bar_patch(gs: &GraphSheet, sel_idx: usize, apply_all: bool, eb_patch: Value, intents: &mut PendingUiIntents) {
    if apply_all {
        let all_enabled = gs.spec.series.iter().all(|s| s.y_error_bars.is_some());
        if all_enabled {
            let mut fields = Map::new();
            fields.insert(String::from("y_error_bars"), eb_patch);
            push_series_patch(gs, sel_idx, true, fields, intents);
        } else {
            let patches: Vec<Value> = gs
                .spec
                .series
                .iter()
                .enumerate()
                .filter(|(_, s)| s.y_error_bars.is_some())
                .map(|(idx, _)| json!({ "series_index": idx, "y_error_bars": eb_patch }))
                .collect();
            push_per_series_patches(gs, patches, intents);
        }
    } else {
        let mut fields = Map::new();
        fields.insert(String::from("y_error_bars"), eb_patch);
        push_series_patch(gs, sel_idx, false, fields, intents);
    }
}

fn series_matches_display(series: &SeriesSpec, target_bar: bool) -> bool {
    if target_bar {
        matches!(series.gdo, GraphicalDataObject::BarWithReplicates { .. })
    } else {
        matches!(series.gdo, GraphicalDataObject::ScatterAndLine { .. })
    }
}

fn same_rgb(a: Rgba8, b: Rgba8) -> bool {
    a.r == b.r && a.g == b.g && a.b == b.b
}

fn carry_rgb(existing: Rgba8, next_rgb: Rgba8) -> Rgba8 {
    Rgba8::rgba(next_rgb.r, next_rgb.g, next_rgb.b, existing.a)
}

fn restore_or_build_display_gdo(
    sheet_id: &curvebook_doc::SheetId,
    series_index: usize,
    current: &SeriesSpec,
    target_bar: bool,
    state: &mut TrailingStudioEguiState,
) -> GraphicalDataObject {
    let key = (sheet_id.clone(), series_index);
    match &current.gdo {
        GraphicalDataObject::ScatterAndLine { .. } => {
            state.graph_inspector.saved_scatter_gdo.insert(key.clone(), current.gdo.clone());
        }
        GraphicalDataObject::BarWithReplicates { .. } => {
            state.graph_inspector.saved_bar_gdo.insert(key.clone(), current.gdo.clone());
        }
        _ => {}
    }
    let cur_color = series_primary_color(current);
    let saved_opt =
        if target_bar { state.graph_inspector.saved_bar_gdo.get(&key).cloned() } else { state.graph_inspector.saved_scatter_gdo.get(&key).cloned() };
    if let Some(mut restored) = saved_opt {
        let saved_color = match &restored {
            GraphicalDataObject::ScatterAndLine { marker, line, .. } => {
                if let Some(m) = marker {
                    m.fill_color
                } else if let Some(l) = line {
                    l.color
                } else {
                    cur_color
                }
            }
            GraphicalDataObject::BarWithReplicates { fill_color, .. } => *fill_color,
            _ => cur_color,
        };
        if !same_rgb(saved_color, cur_color) {
            match &mut restored {
                GraphicalDataObject::ScatterAndLine { marker, line, area_fill, .. } => {
                    if let Some(m) = marker {
                        m.fill_color = carry_rgb(m.fill_color, cur_color);
                        m.stroke_color = carry_rgb(m.stroke_color, cur_color);
                    }
                    if let Some(l) = line {
                        l.color = carry_rgb(l.color, cur_color);
                    }
                    if let Some(af) = area_fill {
                        af.fill_color = carry_rgb(af.fill_color, cur_color);
                    }
                }
                GraphicalDataObject::BarWithReplicates { fill_color, border_color, .. } => {
                    *fill_color = carry_rgb(*fill_color, cur_color);
                    *border_color = carry_rgb(*border_color, cur_color);
                }
                _ => {}
            }
        }
        return restored;
    }
    build_display_gdo(target_bar, cur_color)
}

fn restore_or_default_marker(
    sheet_id: &curvebook_doc::SheetId,
    series_index: usize,
    series: &SeriesSpec,
    state: &TrailingStudioEguiState,
) -> MarkerStyle {
    let cur_color = series_primary_color(series);
    if let Some(mut saved) = state.graph_inspector.saved_series_marker.get(&(sheet_id.clone(), series_index)).copied() {
        if !same_rgb(saved.stroke_color, cur_color) && !same_rgb(saved.fill_color, cur_color) {
            saved.fill_color = carry_rgb(saved.fill_color, cur_color);
            saved.stroke_color = carry_rgb(saved.stroke_color, cur_color);
        }
        return saved;
    }
    MarkerStyle { fill_color: cur_color, stroke_color: cur_color, ..MarkerStyle::default() }
}

fn build_display_gdo(target_bar: bool, color: Rgba8) -> GraphicalDataObject {
    if target_bar {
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
            line: Some(ConnectingLineStyle { kind: LineConnectionKind::PointToPoint, dash_style: LineDashStyle::Solid, stroke_width_pt: 1.5, color }),
            area_fill: None,
            replicate_lines: ReplicateLineMode::SummaryCenter,
        }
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
    let section_gap = tokens.metrics.space_lg;
    let is_heatmap = gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let is_mv = gs.spec.kind == GraphKind::MultipleVariables;
    let sel_idx = state.graph_series_index;

    // 1. Selected Series target & per-series appearance controls (above the divider).
    if let Some(series) = gs.spec.series.get(sel_idx)
        && !is_heatmap
        && !is_mv
    {
        // 1. Series target, Color & Data points
        let apply_all = state.graph_inspector.apply_all_series && gs.spec.series.len() > 1;
        render_series_section_header(ui, gs, sel_idx, apply_all, tokens);
        render_series_selector(ui, gs, state, tokens, ctx_in.enabled, meta);

        let apply_all = state.graph_inspector.apply_all_series && gs.spec.series.len() > 1;
        let targets: &[SeriesSpec] = if apply_all { &gs.spec.series } else { std::slice::from_ref(series) };

        ui.add_space(tokens.metrics.space_sm);
        render_series_color_picker(ui, gs, targets, sel_idx, apply_all, state, ctx_in, meta, intents);

        let all_raw_shown = targets.iter().all(|s| s.show_raw_data);
        ui.add_space(gap);
        if switch_row(
            ui,
            tokens,
            meta,
            SwitchRowSpec {
                widget_id: "inspector.graph.show_raw_data",
                label: tr(locale, "inspector.graph.show_raw_data"),
                checked: all_raw_shown,
                tooltip: None,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
                font_size: tokens.metrics.font_ui_body_pt,
                row_height: tokens.metrics.min_hit_target_pt,
                z_layer: ZLayer::Workspace,
                value: Value::Bool(all_raw_shown),
                tooltip_mode: TooltipMode::Standard,
            },
        ) {
            let mut fields = Map::new();
            fields.insert(String::from("show_raw_data"), json!(!all_raw_shown));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        }

        // Symbol (shape / size / fill)
        if targets.iter().any(series_supports_markers) {
            render_symbol_controls(ui, app, gs, series, targets, sel_idx, apply_all, state, ctx_in, meta, intents);
        }

        // Line (style / width)
        if targets.iter().any(series_supports_line) {
            render_line_controls(ui, app, gs, series, targets, sel_idx, apply_all, state, ctx_in, meta, intents);
        }

        // Bars (width + auto reset)
        if targets.iter().any(series_supports_bars) {
            render_bar_width_controls(ui, app, gs, series, targets, sel_idx, apply_all, state, ctx_in, meta, intents);
        }

        // Error Bars (metric + direction)
        render_error_bar_controls(ui, gs, targets, sel_idx, apply_all, state, ctx_in, meta, intents);

        // Regression Overlay (XY graphs) — main Data tab
        render_regression_overlay_controls(ui, app, gs, targets, sel_idx, apply_all, ctx_in, meta, intents);
    }

    // 2. Graph-wide styling (clearly separated from per-series controls).
    if !is_heatmap {
        if !is_mv && !gs.spec.series.is_empty() {
            let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(48.0), 10.0), Sense::hover());
            if ui.is_rect_visible(sep_rect) {
                ui.painter().hline(sep_rect.x_range(), sep_rect.center().y, egui::Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider));
            }
        }
        render_palette_dropdown(ui, gs, state, ctx_in, meta, intents);
    }

    if matches!(gs.spec.kind, GraphKind::Column | GraphKind::Grouped) {
        studio_section_header(ui, tokens, tr(locale, "inspector.graph.grouped_arrangement"), None, true);
        render_grouped_arrangement_grid(ui, gs, ctx_in, meta, intents);
    }

    render_graph_orientation_control(ui, gs, ctx_in, meta, intents);

    if gs.spec.kind == GraphKind::Survival {
        ui.add_space(section_gap);
        if switch_row(
            ui,
            tokens,
            meta,
            SwitchRowSpec {
                widget_id: "inspector.graph.survival_number_at_risk",
                label: tr(locale, "inspector.graph.survival_number_at_risk"),
                checked: gs.spec.survival_number_at_risk,
                tooltip: None,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
                font_size: tokens.metrics.font_ui_body_pt,
                row_height: tokens.metrics.min_hit_target_pt,
                z_layer: ZLayer::Workspace,
                value: Value::Bool(gs.spec.survival_number_at_risk),
                tooltip_mode: TooltipMode::Standard,
            },
        ) {
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "survival_number_at_risk": !gs.spec.survival_number_at_risk }));
        }
    }

    if gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot) {
        ui.add_space(section_gap);
        render_estimation_plot_controls(ui, gs, state, ctx_in, meta, intents);
    }

    if gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::Volcano) {
        ui.add_space(section_gap);
        render_volcano_controls(ui, app, gs, state, ctx_in, meta, intents);
    }

    // 3. Collapsible Advanced section
    ui.add_space(section_gap);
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
        ui.add_space(tokens.metrics.space_md);
        render_data_advanced_section(ui, app, gs, state, ctx_in, meta, intents);
    }

    // 4. Footer contextual utility triggers
    ui.add_space(section_gap);
    widgets::divider(ui);
    ui.add_space(gap);
    if is_mv
        && studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: tr(locale, "inspector.graph.bubble_mv_encoding"),
                tooltip: tr(locale, "studio.tip.mv_open_bubble_dialog"),
                selected: false,
                pick_one: false,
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
            label: tr(locale, "btn.apply_style_from"),
            tooltip: tr(locale, "studio.tip.apply_style_from"),
            selected: false,
            pick_one: false,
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

fn is_overlay_eligible_for_series(rs: &ResultSheet, series: &SeriesSpec) -> bool {
    if matches!(rs.status, curvebook_doc::ResultStatus::Failed { .. }) {
        return false;
    }
    let has_non_roc_curve = rs.fitted_curves.iter().any(|fc| !fc.equation_id.eq_ignore_ascii_case("ROC"));
    let kind_ok = crate::egui_shell::dialog_actions::is_xy_overlay_compatible_result(rs)
        || (matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::ImportedSnapshot(_)) && has_non_roc_curve);
    if !kind_ok {
        return false;
    }
    if rs.analysis.source_sheet_id.as_ref().is_some_and(|src| series.source_sheet_id != *src) {
        return false;
    }
    if has_non_roc_curve {
        rs.fitted_curves.iter().any(|fc| !fc.equation_id.eq_ignore_ascii_case("ROC") && fc.data_set_index == series.data_set_index)
    } else if rs.status == curvebook_doc::ResultStatus::Dirty {
        rs.analysis.selected_data_sets.is_empty() || rs.analysis.selected_data_sets.contains(&series.data_set_index)
    } else {
        false
    }
}

#[allow(clippy::too_many_arguments)]
fn render_regression_overlay_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    targets: &[SeriesSpec],
    sel_idx: usize,
    apply_all: bool,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if gs.spec.kind != GraphKind::Xy {
        return;
    }
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let compatible_fits: Vec<&ResultSheet> = app
        .document()
        .result_sheets
        .iter()
        .filter(|rs| !targets.is_empty() && targets.iter().any(|s| is_overlay_eligible_for_series(rs, s)))
        .collect();
    let any_overlay = targets.iter().any(|s| s.regression_overlay.is_some());
    if !compatible_fits.is_empty() || any_overlay {
        studio_section_header(ui, tokens, tr(locale, "fg.regression_overlay"), None, true);
        if compatible_fits.len() == 1 && !any_overlay {
            let rs = compatible_fits[0];
            let mut eligible = targets.iter().filter(|s| is_overlay_eligible_for_series(rs, s)).peekable();
            let selected =
                eligible.peek().is_some() && eligible.all(|s| s.regression_overlay.as_ref().is_some_and(|o| o.result_sheet_id == rs.id));
            studio_two_col_row(ui, tokens, tr_or_fallback(locale, "inspector.graph.curve_overlay_short", "Curve"), ctx_in.enabled, |row, right_w| {
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec {
                        label: rs.title(),
                        tooltip: tr(locale, "studio.tip.attach_overlay"),
                        max_w: right_w,
                        selected,
                        pick_one: false,
                        enabled: ctx_in.enabled,
                        border_override: Some(tokens.divider),
                        widget_id: "inspector.graph.overlay.attach.0",
                        role: "button",
                        command_id: Some("graph.setRegressionOverlay"),
                        disabled_reason: None,
                    },
                ) {
                    let mut payload = Map::new();
                    payload.insert(String::from("sheet_id"), json!(gs.id.as_str()));
                    if selected {
                        payload.insert(String::from("clear"), json!(true));
                    } else {
                        let existing_ov = targets.iter().find_map(|s| s.regression_overlay.as_ref());
                        let show_ci = existing_ov.is_none_or(|o| o.show_confidence_band);
                        let show_pi = existing_ov.is_some_and(|o| o.show_prediction_band);
                        payload.insert(String::from("result_sheet_id"), json!(rs.id.as_str()));
                        payload.insert(String::from("show_confidence_band"), json!(show_ci));
                        payload.insert(String::from("show_prediction_band"), json!(show_pi));
                    }
                    if apply_all {
                        payload.insert(String::from("all_series"), json!(true));
                    } else {
                        payload.insert(String::from("series_index"), json!(sel_idx));
                    }
                    intents.push_engine("graph.setRegressionOverlay", Value::Object(payload));
                }
            });
        } else {
            ui.horizontal_wrapped(|row| {
                row.spacing_mut().item_spacing = Vec2::splat(gap);
                let chip_max_w = row.available_width().max(140.0);
                for (idx, rs) in compatible_fits.iter().enumerate() {
                    let mut eligible = targets.iter().filter(|s| is_overlay_eligible_for_series(rs, s)).peekable();
                    let selected =
                        eligible.peek().is_some() && eligible.all(|s| s.regression_overlay.as_ref().is_some_and(|o| o.result_sheet_id == rs.id));
                    if studio_chip(
                        row,
                        tokens,
                        meta,
                        &StudioChipSpec {
                            label: rs.title(),
                            tooltip: tr(locale, "studio.tip.attach_overlay"),
                            max_w: chip_max_w,
                            selected,
                            pick_one: false,
                            enabled: ctx_in.enabled,
                            border_override: Some(tokens.divider),
                            widget_id: &format!("inspector.graph.overlay.attach.{idx}"),
                            role: "button",
                            command_id: Some("graph.setRegressionOverlay"),
                            disabled_reason: None,
                        },
                    ) {
                        let mut payload = Map::new();
                        payload.insert(String::from("sheet_id"), json!(gs.id.as_str()));
                        if selected {
                            payload.insert(String::from("clear"), json!(true));
                        } else {
                            let existing_ov = targets.iter().find_map(|s| s.regression_overlay.as_ref());
                            let show_ci = existing_ov.is_none_or(|o| o.show_confidence_band);
                            let show_pi = existing_ov.is_some_and(|o| o.show_prediction_band);
                            payload.insert(String::from("result_sheet_id"), json!(rs.id.as_str()));
                            payload.insert(String::from("show_confidence_band"), json!(show_ci));
                            payload.insert(String::from("show_prediction_band"), json!(show_pi));
                        }
                        if apply_all {
                            payload.insert(String::from("all_series"), json!(true));
                        } else {
                            payload.insert(String::from("series_index"), json!(sel_idx));
                        }
                        intents.push_engine("graph.setRegressionOverlay", Value::Object(payload));
                    }
                }
                if any_overlay
                    && studio_chip(
                        row,
                        tokens,
                        meta,
                        &StudioChipSpec {
                            label: tr(locale, "fg.clear_overlay"),
                            tooltip: tr(locale, "studio.tip.clear_overlay"),
                            max_w: 120.0,
                            selected: false,
                            pick_one: false,
                            enabled: ctx_in.enabled,
                            border_override: Some(tokens.divider),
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
    }

    if any_overlay {
        ui.add_space(gap);
        if switch_row(
            ui,
            tokens,
            meta,
            SwitchRowSpec {
                widget_id: "inspector.graph.hide_fitted_curve",
                label: tr(locale, "inspector.graph.fitted_curve_overlay"),
                checked: true,
                tooltip: None,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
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

fn render_series_section_header(ui: &mut egui::Ui, gs: &GraphSheet, sel_idx: usize, apply_all: bool, tokens: &Tokens) {
    let locale = tokens.locale;
    let count = gs.spec.series.len();
    let scope_text = if count > 1 {
        Some(if apply_all { format!("{} ({count})", tr(locale, "results.filter_all")) } else { format!("{} of {count}", sel_idx + 1) })
    } else {
        None
    };
    studio_section_header(ui, tokens, tr(locale, "inspector.graph.series"), scope_text.as_deref(), false);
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
    let apply_all = state.graph_inspector.apply_all_series && gs.spec.series.len() > 1;
    let locale = tokens.locale;
    let avail_w = ui.available_width().max(120.0);

    // Compact recessed swatch-strip container so series selection feels intentional rather than loose floating dots.
    egui::Frame::NONE
        .fill(tokens.surface_recessed)
        .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
        .inner_margin(egui::Margin::same(3))
        .show(ui, |box_ui| {
            box_ui.set_width((avail_w - 6.0).max(80.0));
            box_ui.horizontal_wrapped(|row| {
                row.spacing_mut().item_spacing = Vec2::splat(gap * 0.75);

                if gs.spec.series.len() > 1 {
                    let multi_swatches: Vec<Color32> =
                        gs.spec.series.iter().take(3).map(|s| rgba8_to_color32(series_primary_color(s).with_alpha(255))).collect();
                    if studio_series_chip(
                        row,
                        tokens,
                        meta,
                        &StudioSeriesChipSpec {
                            label: tr(locale, "results.filter_all"),
                            tooltip: tr(locale, "studio.tip.all_series"),
                            max_w: 84.0,
                            selected: apply_all,
                            enabled,
                            swatch: SeriesChipSwatch::Multi(&multi_swatches),
                            widget_id: "inspector.graph.apply_all",
                        },
                    ) {
                        state.graph_inspector.apply_all_series = !state.graph_inspector.apply_all_series;
                        state.graph_inspector.active_popup = None;
                        state.graph_inspector.reset_series_spinners();
                    }
                }

                let compact_numbered = gs.spec.series.len() > 1;
                for (idx, s) in gs.spec.series.iter().enumerate() {
                    let full_lbl = s.legend_label.clone().unwrap_or_else(|| format!("{} {}", tr(locale, "inspector.graph.series"), idx + 1));
                    let chip_lbl = if compact_numbered { format!("{}", idx + 1) } else { full_lbl.clone() };
                    let rgba = series_primary_color(s);
                    let swatch = rgba8_to_color32(rgba.with_alpha(255));
                    let wid = format!("inspector.graph.series.{idx}");
                    if studio_series_chip(
                        row,
                        tokens,
                        meta,
                        &StudioSeriesChipSpec {
                            label: &chip_lbl,
                            tooltip: &full_lbl,
                            max_w: if compact_numbered { 48.0 } else { 180.0 },
                            selected: !apply_all && idx == sel_idx,
                            enabled,
                            swatch: SeriesChipSwatch::Single(swatch),
                            widget_id: &wid,
                        },
                    ) && (state.graph_series_index != idx || state.graph_inspector.apply_all_series)
                    {
                        state.graph_series_index = idx;
                        state.graph_inspector.apply_all_series = false;
                        state.graph_inspector.active_popup = None;
                        state.graph_inspector.reset_series_spinners();
                    }
                }
            });
        });
}

pub(in crate::egui_shell) fn apply_palette_intent(gs: &GraphSheet, pal: PaletteId, intents: &mut PendingUiIntents) {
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

fn render_palette_dropdown(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let cur = gs.spec.palette;
    let swatches = [
        rgba8_to_color32(cur.color_at(0).with_alpha(255)),
        rgba8_to_color32(cur.color_at(1).with_alpha(255)),
        rgba8_to_color32(cur.color_at(2).with_alpha(255)),
        rgba8_to_color32(cur.color_at(3).with_alpha(255)),
    ];
    let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::Palette);
    let (resp, clicked) = studio_palette_menu_trigger(
        ui,
        tokens,
        meta,
        &StudioPaletteTriggerSpec {
            widget_id: "inspector.graph.palette",
            label: tr(locale, "inspector.graph.palette"),
            value_text: common_palette_label(locale, cur),
            tooltip: cur.label(),
            swatches,
            open: is_open,
            enabled: ctx_in.enabled,
        },
    );
    if clicked {
        state.graph_inspector.active_popup = if is_open { None } else { Some(GraphInspectorPopup::Palette) };
    }
    if state.graph_inspector.active_popup == Some(GraphInspectorPopup::Palette) && ctx_in.enabled {
        let choices: Vec<(String, &'static str, PaletteId)> = ALL_PALETTES
            .iter()
            .map(|&pal| (format!("inspector.graph.palette.{pal:?}"), advanced_palette_label(locale, pal), pal))
            .collect();
        let entries: Vec<ActionMenuEntry<'_>> = choices
            .iter()
            .map(|(wid, lbl, pal)| {
                let checked = *pal == cur;
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, *lbl)
                        .command_id(Some("graph.setSpec"))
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
                egui::Id::unique(("inspector_graph_palette_popup", gs.id.as_str())),
                "popup.inspector.graph.palette",
                tr(locale, "inspector.graph.palette"),
                ActionMenuAnchor::Trigger(resp.rect),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(&(_, _, picked)) = choices.get(hit)
        {
            if picked != cur {
                apply_palette_intent(gs, picked, intents);
            }
            state.graph_inspector.active_popup = None;
        } else if out.dismissed {
            state.graph_inspector.active_popup = None;
        }
    }
}

fn render_grouped_arrangement_grid(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let cell_w = ((ui.available_width() - gap) * 0.5).max(72.0);
    let options = [
        (GroupedArrangement::Interleaved, tr(locale, "inspector.graph.arr.interleaved")),
        (GroupedArrangement::Separated, tr(locale, "inspector.graph.arr.separated")),
        (GroupedArrangement::Stacked, tr(locale, "inspector.graph.arr.stacked")),
        (GroupedArrangement::Superimposed, tr(locale, "inspector.graph.arr.superimposed")),
    ];
    for pair in options.chunks(2) {
        ui.horizontal(|row| {
            row.spacing_mut().item_spacing.x = gap;
            for &(arr, lbl) in pair {
                let wid = format!("inspector.graph.arr.{arr:?}");
                if studio_sized_button(
                    row,
                    tokens,
                    meta,
                    cell_w,
                    &StudioButtonSpec {
                        label: lbl,
                        tooltip: tr(locale, "studio.tip.grouped_arrangement"),
                        selected: gs.spec.grouped_arrangement == arr,
                        pick_one: true,
                        enabled: ctx_in.enabled,
                        primary: false,
                        widget_id: &wid,
                        command_id: Some("graph.setSpec"),
                        disabled_reason: None,
                    },
                ) {
                    intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "grouped_arrangement": arr } }));
                }
            }
        });
        ui.add_space(gap);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_series_color_picker(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    targets: &[SeriesSpec],
    sel_idx: usize,
    apply_all: bool,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let uniform = uniform_rgb(targets);
    let value_text = uniform.map_or_else(|| tr(locale, "inspector.mixed").to_owned(), |c| format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b));
    let swatch = uniform.map(|c| rgba8_to_color32(c.with_alpha(255)));
    let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::SeriesColor);
    let (resp, clicked) = studio_menu_trigger(
        ui,
        tokens,
        meta,
        &StudioMenuTriggerSpec {
            widget_id: "inspector.graph.series_color",
            label: tr(locale, "inspector.graph.color"),
            value_text: &value_text,
            is_mixed: uniform.is_none(),
            tooltip: tr(locale, "studio.tip.palette_choose"),
            swatch,
            open: is_open,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setSeries"),
        },
    );
    if clicked {
        state.graph_inspector.active_popup = if is_open { None } else { Some(GraphInspectorPopup::SeriesColor) };
    }
    if state.graph_inspector.active_popup == Some(GraphInspectorPopup::SeriesColor) && ctx_in.enabled {
        let swatch_lbl = tr(locale, "inspector.graph.swatch");
        let mut choices: Vec<(String, String, Rgba8)> = gs
            .spec
            .palette
            .swatches()
            .iter()
            .take(8)
            .enumerate()
            .map(|(i, &c)| (format!("inspector.graph.color.{i}"), format!("{swatch_lbl} {} (#{:02X}{:02X}{:02X})", i + 1, c.r, c.g, c.b), c))
            .collect();
        choices.push((String::from("inspector.graph.color.black"), format!("{} (#000000)", tr(locale, "inspector.color.black")), Rgba8::BLACK));
        choices.push((
            String::from("inspector.graph.color.gray"),
            format!("{} (#777777)", tr(locale, "inspector.color.gray")),
            Rgba8::rgb(119, 119, 119),
        ));

        let entries: Vec<ActionMenuEntry<'_>> = choices
            .iter()
            .map(|(wid, lbl, c)| {
                let checked = uniform.is_some_and(|cur| c.r == cur.r && c.g == cur.g && c.b == cur.b);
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
                tr(locale, "inspector.graph.series_color"),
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
    app: &UiApp,
    gs: &GraphSheet,
    series: &SeriesSpec,
    targets: &[SeriesSpec],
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
    let sample_marker = current_series_marker(series).or_else(|| targets.iter().find_map(current_series_marker));
    let any_marker = sample_marker.is_some();
    let marker = sample_marker.unwrap_or_default();

    studio_section_header(ui, tokens, tr(locale, "inspector.graph.symbol"), None, true);

    let shapes = [
        (MarkerShape::Circle, "●", "inspector.graph.shape.Circle"),
        (MarkerShape::Square, "■", "inspector.graph.shape.Square"),
        (MarkerShape::TriangleUp, "▲", "inspector.graph.shape.TriangleUp"),
        (MarkerShape::Diamond, "◆", "inspector.graph.shape.Diamond"),
    ];
    let uniform_shape = uniform_by(targets, |s| current_series_marker(s).map(|m| m.shape)).flatten();
    let active_shape_idx = uniform_shape.and_then(|sh| shapes.iter().position(|(s, _, _)| *s == sh)).unwrap_or(usize::MAX);
    let seg_opts: Vec<SegmentedOption<'_>> = shapes
        .iter()
        .map(|(_, lbl, wid)| SegmentedOption { widget_id: wid, label: lbl, tooltip: Some(tr(locale, "studio.tip.marker_shape")), value: None })
        .collect();
    let mut chosen_shape = None;
    studio_two_col_row(ui, tokens, tr_or_fallback(locale, "fg.symbol_shape", "Shape"), ctx_in.enabled && any_marker, |right_ui, _| {
        chosen_shape = segmented_control(right_ui, tokens, meta, &seg_opts, active_shape_idx, ctx_in.enabled, ZLayer::Workspace);
    });
    if let Some(chosen_idx) = chosen_shape {
        let mut fields = Map::new();
        fields.insert(String::from("marker"), json!({ "shape": shapes[chosen_idx].0 }));
        push_series_patch(gs, sel_idx, apply_all, fields, intents);
    }

    ui.add_space(gap);
    match studio_length_spinner_pt(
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
            enabled: ctx_in.enabled && any_marker,
            allow_unit_switch: true,
        },
        &mut state.graph_inspector.symbol_size_spinner,
    ) {
        StudioSpinnerOutcome::Pending(size_pt) => {
            state.stage_pending_edit(
                ui,
                app,
                "inspector.graph.symbol_size_pt",
                PendingStudioEditOp::GraphSeries {
                    sheet_id: gs.id.clone(),
                    series_index: sel_idx,
                    apply_all,
                    field: "symbol_size_pt",
                    value: size_pt,
                    anchor: marker.size_pt,
                },
                false,
                intents,
            );
        }
        StudioSpinnerOutcome::Committed(size_pt) => {
            state.retain_pending_for_direct_commit("inspector.graph.symbol_size_pt");
            let mut fields = Map::new();
            fields.insert(String::from("marker"), json!({ "size_pt": size_pt }));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        }
        StudioSpinnerOutcome::Cancelled => {
            state.clear_pending_for_control("inspector.graph.symbol_size_pt");
        }
        StudioSpinnerOutcome::Idle => {}
    }

    ui.add_space(gap);
    let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::SymbolFill);
    let uniform_fill = uniform_by(targets, |s| current_series_marker(s).map(|m| m.fill_mode));
    let fill_text = match uniform_fill {
        Some(Some(mode)) => marker_fill_label(locale, mode),
        Some(None) => tr(locale, "inspector.graph.fill.hidden"),
        None => tr(locale, "inspector.mixed"),
    };
    let (resp, clicked) = studio_menu_trigger(
        ui,
        tokens,
        meta,
        &StudioMenuTriggerSpec {
            widget_id: "inspector.graph.symbol_fill",
            label: tr(locale, "fg.symbol_fill"),
            value_text: fill_text,
            is_mixed: uniform_fill.is_none(),
            tooltip: tr(locale, "studio.tip.marker_fill"),
            swatch: None,
            open: is_open,
            enabled: ctx_in.enabled && any_marker,
            command_id: Some("graph.setSeries"),
        },
    );
    if clicked {
        state.graph_inspector.active_popup = if is_open { None } else { Some(GraphInspectorPopup::SymbolFill) };
    }
    if state.graph_inspector.active_popup == Some(GraphInspectorPopup::SymbolFill) && ctx_in.enabled {
        let modes = [
            ("inspector.graph.fill.filled", MarkerFillMode::Filled),
            ("inspector.graph.fill.open", MarkerFillMode::Open),
            ("inspector.graph.fill.semi_top", MarkerFillMode::SemiFilledTop),
            ("inspector.graph.fill.semi_bottom", MarkerFillMode::SemiFilledBottom),
        ];
        let entries: Vec<ActionMenuEntry<'_>> = modes
            .iter()
            .map(|(wid, m)| {
                let checked = uniform_fill == Some(Some(*m));
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, marker_fill_label(locale, *m))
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
                tr(locale, "inspector.graph.symbol_fill"),
                ActionMenuAnchor::Trigger(resp.rect),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(&(_, mode)) = modes.get(hit)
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
    app: &UiApp,
    gs: &GraphSheet,
    series: &SeriesSpec,
    targets: &[SeriesSpec],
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
    let sample_line = current_series_line(series).or_else(|| targets.iter().find_map(current_series_line));
    let any_scatter = targets.iter().any(|s| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. }));

    studio_section_header(ui, tokens, tr(locale, "inspector.graph.line"), None, true);

    if any_scatter {
        let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::LineStyle);
        let uniform_dash = uniform_by(targets, |s| current_series_line(s).map(|(d, _)| d));
        let style_text = match uniform_dash {
            Some(Some(dash)) => line_dash_label(locale, dash),
            Some(None) => tr(locale, "r13.common.none"),
            None => tr(locale, "inspector.mixed"),
        };
        let (resp, clicked) = studio_menu_trigger(
            ui,
            tokens,
            meta,
            &StudioMenuTriggerSpec {
                widget_id: "inspector.graph.line_dash",
                label: tr(locale, "fg.line_dash"),
                value_text: style_text,
                is_mixed: uniform_dash.is_none(),
                tooltip: tr(locale, "studio.tip.line_dash"),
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
            let options: [(&str, Option<LineDashStyle>); 5] = [
                ("inspector.graph.line_dash.solid", Some(LineDashStyle::Solid)),
                ("inspector.graph.line_dash.dashed", Some(LineDashStyle::Dashed)),
                ("inspector.graph.line_dash.dotted", Some(LineDashStyle::Dotted)),
                ("inspector.graph.line_dash.long_dash", Some(LineDashStyle::LongDash)),
                ("inspector.graph.line_dash.none", None),
            ];
            let entries: Vec<ActionMenuEntry<'_>> = options
                .iter()
                .map(|(wid, opt)| {
                    let lbl = opt.map_or_else(|| tr(locale, "r13.common.none"), |d| line_dash_label(locale, d));
                    let checked = uniform_dash == Some(*opt);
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
                    tr(locale, "inspector.graph.line_style"),
                    ActionMenuAnchor::Trigger(resp.rect),
                ),
                &entries,
            );
            if let Some(hit) = out.clicked_entry
                && let Some(&(_, opt)) = options.get(hit)
            {
                let mut fields = Map::new();
                match opt {
                    Some(dash) => {
                        fields.insert(String::from("connecting_line"), json!({ "dash_style": dash }));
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

    let cur_width = sample_line.map_or(1.5, |(_, w)| w);
    match studio_length_spinner_pt(
        ui,
        tokens,
        meta,
        &StudioLengthSpinnerSpec {
            widget_id: "inspector.graph.line_width_pt",
            label: tr(locale, "inspector.width"),
            command_id: Some("graph.setSeries"),
            value_pt: cur_width,
            min_pt: 0.25,
            max_pt: 8.0,
            step_pt: 0.25,
            enabled: ctx_in.enabled && sample_line.is_some(),
            allow_unit_switch: true,
        },
        &mut state.graph_inspector.line_width_spinner,
    ) {
        StudioSpinnerOutcome::Pending(width_pt) => {
            state.stage_pending_edit(
                ui,
                app,
                "inspector.graph.line_width_pt",
                PendingStudioEditOp::GraphSeries {
                    sheet_id: gs.id.clone(),
                    series_index: sel_idx,
                    apply_all,
                    field: "line_width_pt",
                    value: width_pt,
                    anchor: cur_width,
                },
                false,
                intents,
            );
        }
        StudioSpinnerOutcome::Committed(width_pt) => {
            state.retain_pending_for_direct_commit("inspector.graph.line_width_pt");
            let mut fields = Map::new();
            fields.insert(String::from("connecting_line"), json!({ "stroke_width_pt": width_pt }));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        }
        StudioSpinnerOutcome::Cancelled => {
            state.clear_pending_for_control("inspector.graph.line_width_pt");
        }
        StudioSpinnerOutcome::Idle => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn render_bar_width_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    series: &SeriesSpec,
    targets: &[SeriesSpec],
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
    let disp_w = series.bar_width_override_pt.or_else(|| targets.iter().find_map(|s| s.bar_width_override_pt)).unwrap_or(24.0);
    let all_auto = targets.iter().all(|s| s.bar_width_override_pt.is_none());

    studio_section_header(ui, tokens, tr(locale, "fg.bar_width"), None, true);
    match studio_length_spinner_pt(
        ui,
        tokens,
        meta,
        &StudioLengthSpinnerSpec {
            widget_id: "inspector.graph.bar_width_pt",
            label: tr(locale, "inspector.width"),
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
        StudioSpinnerOutcome::Pending(width_pt) => {
            state.stage_pending_edit(
                ui,
                app,
                "inspector.graph.bar_width_pt",
                PendingStudioEditOp::GraphSeries {
                    sheet_id: gs.id.clone(),
                    series_index: sel_idx,
                    apply_all,
                    field: "bar_width_pt",
                    value: width_pt,
                    anchor: disp_w,
                },
                false,
                intents,
            );
        }
        StudioSpinnerOutcome::Committed(width_pt) => {
            state.retain_pending_for_direct_commit("inspector.graph.bar_width_pt");
            let mut fields = Map::new();
            fields.insert(String::from("bar_width_pt"), json!(width_pt));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        }
        StudioSpinnerOutcome::Cancelled => {
            state.clear_pending_for_control("inspector.graph.bar_width_pt");
        }
        StudioSpinnerOutcome::Idle => {}
    }

    ui.add_space(gap);
    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.bar_width_auto",
            label: tr(locale, "fg.bar_width_auto"),
            checked: all_auto,
            tooltip: Some(tr(locale, "studio.tip.bar_width_auto")),
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: Value::Bool(all_auto),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        let mut fields = Map::new();
        if all_auto {
            fields.insert(String::from("bar_width_pt"), json!(disp_w));
        } else {
            fields.insert(String::from("bar_width_pt"), Value::Null);
        }
        push_series_patch(gs, sel_idx, apply_all, fields, intents);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_error_bar_controls(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    targets: &[SeriesSpec],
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
    let uniform_metric = uniform_by(targets, |s| s.y_error_bars.map(|e| e.metric));
    let any_eb = targets.iter().any(|s| s.y_error_bars.is_some());
    let metric_text = uniform_metric.map_or_else(|| tr(locale, "inspector.mixed"), |m| error_bar_metric_label(locale, m));

    studio_section_header(ui, tokens, tr(locale, "w5.graph_type.error_bars"), None, true);

    let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::ErrorBarMetric);
    let (resp, clicked) = studio_menu_trigger(
        ui,
        tokens,
        meta,
        &StudioMenuTriggerSpec {
            widget_id: "inspector.graph.eb_metric",
            label: tr(locale, "inspector.graph.eb.metric"),
            value_text: metric_text,
            is_mixed: uniform_metric.is_none(),
            tooltip: tr(locale, "studio.tip.error_bar_metric"),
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
            ("inspector.graph.eb.off", None),
            ("inspector.graph.eb.sd", Some(ErrorBarMetric::Sd)),
            ("inspector.graph.eb.sem", Some(ErrorBarMetric::Sem)),
            ("inspector.graph.eb.ci95", Some(ErrorBarMetric::ConfidenceInterval95)),
            ("inspector.graph.eb.iqr", Some(ErrorBarMetric::InterquartileRange)),
            ("inspector.graph.eb.range", Some(ErrorBarMetric::Range)),
        ];
        let entries: Vec<ActionMenuEntry<'_>> = options
            .iter()
            .map(|(wid, m)| {
                let checked = uniform_metric == Some(*m);
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, error_bar_metric_label(locale, *m))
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
                tr(locale, "inspector.graph.eb.metric_title"),
                ActionMenuAnchor::Trigger(resp.rect),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(&(_, opt)) = options.get(hit)
        {
            let val = match opt {
                None => Value::Null,
                Some(m) => json!({ "metric": m }),
            };
            let mut fields = Map::new();
            fields.insert(String::from("y_error_bars"), val);
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
            state.graph_inspector.active_popup = None;
        } else if out.dismissed {
            state.graph_inspector.active_popup = None;
        }
    }

    if any_eb {
        ui.add_space(gap);
        let dirs = [
            (ErrorBarDirection::Both, tr(locale, "r13.axes.dir_both"), "inspector.graph.eb_dir.both"),
            (ErrorBarDirection::UpperOnly, tr(locale, "inspector.graph.eb_dir.upper"), "inspector.graph.eb_dir.upper"),
            (ErrorBarDirection::LowerOnly, tr(locale, "inspector.graph.eb_dir.lower"), "inspector.graph.eb_dir.lower"),
        ];
        let uniform_dir = uniform_eb_direction(targets);
        let active_dir = uniform_dir.and_then(|dir| dirs.iter().position(|(d, _, _)| *d == dir)).unwrap_or(usize::MAX);
        let opts: Vec<SegmentedOption<'_>> = dirs
            .iter()
            .map(|(_, lbl, wid)| SegmentedOption {
                widget_id: wid,
                label: lbl,
                tooltip: Some(tr(locale, "studio.tip.error_bar_direction")),
                value: None,
            })
            .collect();
        let mut chosen_dir = None;
        studio_two_col_row(ui, tokens, tr_or_fallback(locale, "inspector.graph.eb.direction", "Direction"), ctx_in.enabled, |right_ui, _| {
            chosen_dir = segmented_control(right_ui, tokens, meta, &opts, active_dir, ctx_in.enabled, ZLayer::Workspace);
        });
        if let Some(chosen) = chosen_dir {
            push_existing_error_bar_patch(gs, sel_idx, apply_all, json!({ "direction": dirs[chosen].0 }), intents);
        }
    }
}

fn render_graph_orientation_control(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !matches!(gs.spec.kind, GraphKind::Column | GraphKind::Grouped) {
        return;
    }
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    ui.add_space(tokens.metrics.space_md);
    widgets::subheader_name(ui, tr(locale, "inspector.graph.orientation"));
    ui.add_space(tokens.metrics.space_xs);
    let opts = [
        SegmentedOption {
            widget_id: "inspector.graph.orientation.vertical",
            label: tr(locale, "inspector.graph.orientation.vertical"),
            tooltip: Some(tr(locale, "studio.tip.orient_vertical")),
            value: Some(json!("vertical")),
        },
        SegmentedOption {
            widget_id: "inspector.graph.orientation.horizontal",
            label: tr(locale, "inspector.graph.orientation.horizontal"),
            tooltip: Some(tr(locale, "studio.tip.orient_horizontal")),
            value: Some(json!("horizontal")),
        },
    ];
    let selected = usize::from(gs.spec.orientation == CartesianOrientation::Horizontal);
    if let Some(chosen) = segmented_control(ui, tokens, meta, &opts, selected, ctx_in.enabled, ZLayer::Workspace) {
        let slug = if chosen == 1 { "horizontal" } else { "vertical" };
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "orientation": slug }));
    }
}

fn estimation_effect_label(locale: &str, effect: EstimationEffectSize) -> &'static str {
    match effect {
        EstimationEffectSize::MeanDifference => tr(locale, "inspector.graph.estimation_effect_size.mean_difference"),
        EstimationEffectSize::MedianDifference => tr(locale, "inspector.graph.estimation_effect_size.median_difference"),
        EstimationEffectSize::HedgesG => tr(locale, "inspector.graph.estimation_effect_size.hedges_g"),
        EstimationEffectSize::CliffsDelta => tr(locale, "inspector.graph.estimation_effect_size.cliffs_delta"),
    }
}

fn estimation_comparison_label(locale: &str, mode: EstimationComparisonMode) -> &'static str {
    match mode {
        EstimationComparisonMode::Auto => tr(locale, "inspector.graph.estimation_comparison_mode.auto"),
        EstimationComparisonMode::SharedControl => tr(locale, "inspector.graph.estimation_comparison_mode.shared_control"),
        EstimationComparisonMode::PairedRepeated => tr(locale, "inspector.graph.estimation_comparison_mode.paired_repeated"),
        EstimationComparisonMode::AdjacentPairs => tr(locale, "inspector.graph.estimation_comparison_mode.adjacent_pairs"),
    }
}

fn render_estimation_plot_controls(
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
    let est = &gs.spec.estimation;

    widgets::subheader_name(ui, tr(locale, "inspector.graph.estimation_title"));
    ui.add_space(gap);

    let eff_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::EstimationEffectSize);
    let (eff_resp, eff_clicked) = studio_menu_trigger(
        ui,
        tokens,
        meta,
        &StudioMenuTriggerSpec {
            widget_id: "inspector.graph.estimation_effect_size",
            label: tr(locale, "inspector.graph.estimation_effect_size"),
            value_text: estimation_effect_label(locale, est.effect_size),
            is_mixed: false,
            tooltip: tr(locale, "inspector.graph.estimation_effect_size"),
            swatch: None,
            open: eff_open,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setSpec"),
        },
    );
    if eff_clicked {
        state.graph_inspector.active_popup = if eff_open { None } else { Some(GraphInspectorPopup::EstimationEffectSize) };
    }
    if state.graph_inspector.active_popup == Some(GraphInspectorPopup::EstimationEffectSize) && ctx_in.enabled {
        let options = [
            ("inspector.graph.estimation_effect_size.mean_difference", EstimationEffectSize::MeanDifference),
            ("inspector.graph.estimation_effect_size.median_difference", EstimationEffectSize::MedianDifference),
            ("inspector.graph.estimation_effect_size.hedges_g", EstimationEffectSize::HedgesG),
            ("inspector.graph.estimation_effect_size.cliffs_delta", EstimationEffectSize::CliffsDelta),
        ];
        let entries: Vec<ActionMenuEntry<'_>> = options
            .iter()
            .map(|(wid, eff)| {
                let checked = est.effect_size == *eff;
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, estimation_effect_label(locale, *eff))
                        .command_id(Some("graph.setSpec"))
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
                egui::Id::unique(("inspector_graph_est_eff_popup", gs.id.as_str())),
                "popup.inspector.graph.estimation_effect_size",
                tr(locale, "inspector.graph.estimation_effect_size"),
                ActionMenuAnchor::Trigger(eff_resp.rect),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(&(_, picked)) = options.get(hit)
        {
            let mut next = *est;
            next.effect_size = picked;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation": next }));
            state.graph_inspector.active_popup = None;
        } else if out.dismissed {
            state.graph_inspector.active_popup = None;
        }
    }

    ui.add_space(gap);
    let mode_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::EstimationComparisonMode);
    let (mode_resp, mode_clicked) = studio_menu_trigger(
        ui,
        tokens,
        meta,
        &StudioMenuTriggerSpec {
            widget_id: "inspector.graph.estimation_comparison_mode",
            label: tr(locale, "inspector.graph.estimation_comparison_mode"),
            value_text: estimation_comparison_label(locale, est.comparison_mode),
            is_mixed: false,
            tooltip: tr(locale, "inspector.graph.estimation_comparison_mode"),
            swatch: None,
            open: mode_open,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setSpec"),
        },
    );
    if mode_clicked {
        state.graph_inspector.active_popup = if mode_open { None } else { Some(GraphInspectorPopup::EstimationComparisonMode) };
    }
    if state.graph_inspector.active_popup == Some(GraphInspectorPopup::EstimationComparisonMode) && ctx_in.enabled {
        let options = [
            ("inspector.graph.estimation_comparison_mode.auto", EstimationComparisonMode::Auto),
            ("inspector.graph.estimation_comparison_mode.shared_control", EstimationComparisonMode::SharedControl),
            ("inspector.graph.estimation_comparison_mode.paired_repeated", EstimationComparisonMode::PairedRepeated),
            ("inspector.graph.estimation_comparison_mode.adjacent_pairs", EstimationComparisonMode::AdjacentPairs),
        ];
        let entries: Vec<ActionMenuEntry<'_>> = options
            .iter()
            .map(|(wid, mode)| {
                let checked = est.comparison_mode == *mode;
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, estimation_comparison_label(locale, *mode))
                        .command_id(Some("graph.setSpec"))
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
                egui::Id::unique(("inspector_graph_est_mode_popup", gs.id.as_str())),
                "popup.inspector.graph.estimation_comparison_mode",
                tr(locale, "inspector.graph.estimation_comparison_mode"),
                ActionMenuAnchor::Trigger(mode_resp.rect),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(&(_, picked)) = options.get(hit)
        {
            let mut next = *est;
            next.comparison_mode = picked;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation": next }));
            state.graph_inspector.active_popup = None;
        } else if out.dismissed {
            state.graph_inspector.active_popup = None;
        }
    }

    ui.add_space(gap);
    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.estimation_show_bootstrap",
            label: tr(locale, "inspector.graph.estimation_show_bootstrap"),
            checked: est.show_bootstrap_curve,
            tooltip: None,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: Value::Bool(est.show_bootstrap_curve),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        let mut next = *est;
        next.show_bootstrap_curve = !est.show_bootstrap_curve;
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation": next }));
    }

    let paired_checked = gs.spec.estimation_paired_lines || est.paired_lines;
    ui.add_space(gap);
    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.estimation_paired_lines",
            label: tr(locale, "inspector.graph.estimation_paired_lines"),
            checked: paired_checked,
            tooltip: None,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: Value::Bool(paired_checked),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        let next_paired = !paired_checked;
        let mut next = *est;
        next.paired_lines = next_paired;
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation": next, "estimation_paired_lines": next_paired }));
    }
}

fn render_volcano_controls(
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
    let cur_vol = state.overlay_volcano(&gs.id, &gs.spec.volcano);

    widgets::subheader_name(ui, tr(locale, "inspector.graph.volcano_title"));
    ui.add_space(gap);

    let p_cur = cur_vol.p_threshold.unwrap_or(0.05).clamp_or_lo(0.0001, 0.5);
    let p_cfg = ScrubUnitFieldConfig {
        command_id: Some("graph.setSpec"),
        step_per_pt: 0.005,
        decimals: 4,
        enabled: ctx_in.enabled,
        disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
        allow_unit_switch: false,
        ..ScrubUnitFieldConfig::new("inspector.graph.volcano_p_threshold", tr(locale, "inspector.graph.volcano_p_threshold"), 0.0001, 0.5)
    };
    match studio_numeric_spinner(ui, tokens, meta, p_cur, &mut state.graph_inspector.volcano_p_spinner, p_cfg) {
        StudioSpinnerOutcome::Pending(val) => {
            let clamped = val.clamp_or_lo(0.0001, 0.5);
            state.stage_pending_edit(
                ui,
                app,
                "inspector.graph.volcano_p_threshold",
                PendingStudioEditOp::GraphSpec { sheet_id: gs.id.clone(), field: "volcano_p_threshold", value: clamped, anchor: p_cur },
                false,
                intents,
            );
        }
        StudioSpinnerOutcome::Committed(val) => {
            state.retain_pending_for_direct_commit("inspector.graph.volcano_p_threshold");
            let mut next = cur_vol.clone();
            next.p_threshold = Some(val.clamp_or_lo(0.0001, 0.5));
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
        }
        StudioSpinnerOutcome::Cancelled => {
            state.clear_pending_for_control("inspector.graph.volcano_p_threshold");
        }
        StudioSpinnerOutcome::Idle => {}
    }

    ui.add_space(gap);
    let fc_cur = cur_vol.fc_upper.or_else(|| cur_vol.fc_lower.map(f64::abs)).unwrap_or(1.0).clamp_or_lo(0.0, 10.0);
    let fc_cfg = ScrubUnitFieldConfig {
        command_id: Some("graph.setSpec"),
        step_per_pt: 0.1,
        decimals: 2,
        enabled: ctx_in.enabled,
        disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
        allow_unit_switch: false,
        ..ScrubUnitFieldConfig::new("inspector.graph.volcano_fc_cutoff", tr(locale, "inspector.graph.volcano_fc_cutoff"), 0.0, 10.0)
    };
    match studio_numeric_spinner(ui, tokens, meta, fc_cur, &mut state.graph_inspector.volcano_fc_spinner, fc_cfg) {
        StudioSpinnerOutcome::Pending(val) => {
            let clamped = val.clamp_or_lo(0.0, 10.0);
            state.stage_pending_edit(
                ui,
                app,
                "inspector.graph.volcano_fc_cutoff",
                PendingStudioEditOp::GraphSpec { sheet_id: gs.id.clone(), field: "volcano_fc_cutoff", value: clamped, anchor: fc_cur },
                false,
                intents,
            );
        }
        StudioSpinnerOutcome::Committed(val) => {
            state.retain_pending_for_direct_commit("inspector.graph.volcano_fc_cutoff");
            let mag = val.clamp_or_lo(0.0, 10.0);
            let mut next = cur_vol.clone();
            if mag <= 1e-9 {
                next.fc_lower = None;
                next.fc_upper = None;
            } else {
                next.fc_lower = Some(-mag);
                next.fc_upper = Some(mag);
            }
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
        }
        StudioSpinnerOutcome::Cancelled => {
            state.clear_pending_for_control("inspector.graph.volcano_fc_cutoff");
        }
        StudioSpinnerOutcome::Idle => {}
    }

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "inspector.graph.volcano_label_mode"));
    ui.add_space(gap);
    let label_modes = [
        ("inspector.graph.volcano_label_mode.none", tr(locale, "inspector.graph.volcano_label_mode.none"), VolcanoLabelMode::None),
        ("inspector.graph.volcano_label_mode.top_n", tr(locale, "inspector.graph.volcano_label_mode.top_n"), VolcanoLabelMode::TopN),
        (
            "inspector.graph.volcano_label_mode.pinned_only",
            tr(locale, "inspector.graph.volcano_label_mode.pinned_only"),
            VolcanoLabelMode::PinnedOnly,
        ),
    ];
    let mode_opts: Vec<SegmentedOption<'_>> =
        label_modes.iter().map(|&(wid, lbl, _)| SegmentedOption { widget_id: wid, label: lbl, tooltip: None, value: None }).collect();
    let active_mode = label_modes.iter().position(|(_, _, m)| *m == cur_vol.label_mode).unwrap_or(1);
    if let Some(chosen) = segmented_control(ui, tokens, meta, &mode_opts, active_mode, ctx_in.enabled, ZLayer::Workspace) {
        let mut next = cur_vol.clone();
        next.label_mode = label_modes[chosen].2;
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
    }

    if cur_vol.label_mode == VolcanoLabelMode::TopN {
        ui.add_space(gap);
        let top_n_cur = f64::from(cur_vol.top_n_labels.min(MAX_VOLCANO_AUTO_LABELS));
        let top_n_cfg = ScrubUnitFieldConfig {
            command_id: Some("graph.setSpec"),
            step_per_pt: 1.0,
            decimals: 0,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            allow_unit_switch: false,
            ..ScrubUnitFieldConfig::new(
                "inspector.graph.volcano_top_n",
                tr(locale, "inspector.graph.volcano_top_n"),
                0.0,
                f64::from(MAX_VOLCANO_AUTO_LABELS),
            )
        };
        match studio_numeric_spinner(ui, tokens, meta, top_n_cur, &mut state.graph_inspector.volcano_top_n_spinner, top_n_cfg) {
            StudioSpinnerOutcome::Pending(val) => {
                let clamped = val.round().clamp_or_lo(0.0, f64::from(MAX_VOLCANO_AUTO_LABELS));
                state.stage_pending_edit(
                    ui,
                    app,
                    "inspector.graph.volcano_top_n",
                    PendingStudioEditOp::GraphSpec { sheet_id: gs.id.clone(), field: "volcano_top_n", value: clamped, anchor: top_n_cur },
                    false,
                    intents,
                );
            }
            StudioSpinnerOutcome::Committed(val) => {
                state.retain_pending_for_direct_commit("inspector.graph.volcano_top_n");
                let mut next = cur_vol.clone();
                next.top_n_labels = val.round().clamp_or_lo(0.0, f64::from(MAX_VOLCANO_AUTO_LABELS)) as u16;
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
            }
            StudioSpinnerOutcome::Cancelled => {
                state.clear_pending_for_control("inspector.graph.volcano_top_n");
            }
            StudioSpinnerOutcome::Idle => {}
        }

        ui.add_space(gap);
        widgets::dim_name(ui, tr(locale, "inspector.graph.volcano_label_rank"));
        ui.add_space(gap);
        let rank_modes = [
            ("inspector.graph.volcano_label_rank.combined", tr(locale, "inspector.graph.volcano_label_rank.combined"), VolcanoLabelRank::Combined),
            (
                "inspector.graph.volcano_label_rank.significance",
                tr(locale, "inspector.graph.volcano_label_rank.significance"),
                VolcanoLabelRank::Significance,
            ),
            (
                "inspector.graph.volcano_label_rank.effect_size",
                tr(locale, "inspector.graph.volcano_label_rank.effect_size"),
                VolcanoLabelRank::EffectSize,
            ),
        ];
        let rank_opts: Vec<SegmentedOption<'_>> =
            rank_modes.iter().map(|&(wid, lbl, _)| SegmentedOption { widget_id: wid, label: lbl, tooltip: None, value: None }).collect();
        let active_rank = rank_modes.iter().position(|(_, _, r)| *r == cur_vol.label_rank_by).unwrap_or(0);
        if let Some(chosen) = segmented_control(ui, tokens, meta, &rank_opts, active_rank, ctx_in.enabled, ZLayer::Workspace) {
            let mut next = cur_vol.clone();
            next.label_rank_by = rank_modes[chosen].2;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
        }
    }

    ui.add_space(gap);
    let ns_alpha_cur = f64::from(cur_vol.ns_alpha).clamp_or_lo(0.05, 1.0);
    let ns_alpha_cfg = ScrubUnitFieldConfig {
        command_id: Some("graph.setSpec"),
        step_per_pt: 0.05,
        decimals: 2,
        enabled: ctx_in.enabled,
        disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
        allow_unit_switch: false,
        ..ScrubUnitFieldConfig::new("inspector.graph.volcano_ns_alpha", tr(locale, "inspector.graph.volcano_ns_alpha"), 0.05, 1.0)
    };
    match studio_numeric_spinner(ui, tokens, meta, ns_alpha_cur, &mut state.graph_inspector.volcano_ns_alpha_spinner, ns_alpha_cfg) {
        StudioSpinnerOutcome::Pending(val) => {
            let clamped = val.clamp_or_lo(0.05, 1.0);
            state.stage_pending_edit(
                ui,
                app,
                "inspector.graph.volcano_ns_alpha",
                PendingStudioEditOp::GraphSpec { sheet_id: gs.id.clone(), field: "volcano_ns_alpha", value: clamped, anchor: ns_alpha_cur },
                false,
                intents,
            );
        }
        StudioSpinnerOutcome::Committed(val) => {
            state.retain_pending_for_direct_commit("inspector.graph.volcano_ns_alpha");
            let mut next = cur_vol.clone();
            next.ns_alpha = val.clamp_or_lo(0.05, 1.0) as f32;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
        }
        StudioSpinnerOutcome::Cancelled => {
            state.clear_pending_for_control("inspector.graph.volcano_ns_alpha");
        }
        StudioSpinnerOutcome::Idle => {}
    }

    ui.add_space(gap);
    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.volcano_show_hit_counts",
            label: tr(locale, "inspector.graph.volcano_show_hit_counts"),
            checked: cur_vol.show_hit_counts,
            tooltip: None,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: Value::Bool(cur_vol.show_hit_counts),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        let mut next = cur_vol;
        next.show_hit_counts = !next.show_hit_counts;
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
    }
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
            let mut fields = Map::new();
            fields.insert(String::from("alpha"), json!(alpha_u8));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        }

        render_show_symbols_and_display_controls(ui, gs, series, targets, sel_idx, apply_all, state, ctx_in, meta, intents);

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
                (
                    "inspector.graph.replicate_lines.summary_center",
                    tr(locale, "inspector.graph.replicate_lines.summary_center"),
                    ReplicateLineMode::SummaryCenter,
                ),
                (
                    "inspector.graph.replicate_lines.individual_trajectories",
                    tr(locale, "inspector.graph.replicate_lines.individual"),
                    ReplicateLineMode::IndividualReplicateTrajectories,
                ),
            ];
            let rl_opts: Vec<SegmentedOption<'_>> = rl_modes
                .iter()
                .map(|&(wid, lbl, _)| SegmentedOption {
                    widget_id: wid,
                    label: lbl,
                    tooltip: Some(tr(locale, "studio.tip.connect_replicates")),
                    value: None,
                })
                .collect();
            let active_rl = uniform_rl.and_then(|m| rl_modes.iter().position(|(_, _, mode)| *mode == m)).unwrap_or(usize::MAX);
            if let Some(chosen) = segmented_control(ui, tokens, meta, &rl_opts, active_rl, ctx_in.enabled, ZLayer::Workspace) {
                let mut fields = Map::new();
                fields.insert(String::from("replicate_lines"), json!(rl_modes[chosen].2));
                push_series_patch(gs, sel_idx, apply_all, fields, intents);
            }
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
            match studio_length_spinner_pt(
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
                StudioSpinnerOutcome::Pending(w) => {
                    state.stage_pending_edit(
                        ui,
                        app,
                        "inspector.graph.bar_border_width_pt",
                        PendingStudioEditOp::GraphSeries {
                            sheet_id: gs.id.clone(),
                            series_index: sel_idx,
                            apply_all,
                            field: "bar_border_width_pt",
                            value: w,
                            anchor: border_width_pt,
                        },
                        false,
                        intents,
                    );
                }
                StudioSpinnerOutcome::Committed(w) => {
                    state.retain_pending_for_direct_commit("inspector.graph.bar_border_width_pt");
                    let mut fields = Map::new();
                    fields.insert(String::from("border_width_pt"), json!(w));
                    push_series_patch(gs, sel_idx, apply_all, fields, intents);
                }
                StudioSpinnerOutcome::Cancelled => {
                    state.clear_pending_for_control("inspector.graph.bar_border_width_pt");
                }
                StudioSpinnerOutcome::Idle => {}
            }
        }

        // Error Bar Stroke Width
        if let Some(eb) = series.y_error_bars.or_else(|| targets.iter().find_map(|s| s.y_error_bars)) {
            ui.add_space(group_gap);
            match studio_length_spinner_pt(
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
                StudioSpinnerOutcome::Pending(w) => {
                    state.stage_pending_edit(
                        ui,
                        app,
                        "inspector.graph.error_bar_stroke_pt",
                        PendingStudioEditOp::GraphSeries {
                            sheet_id: gs.id.clone(),
                            series_index: sel_idx,
                            apply_all,
                            field: "error_bar_stroke_pt",
                            value: w,
                            anchor: eb.stroke_width_pt,
                        },
                        false,
                        intents,
                    );
                }
                StudioSpinnerOutcome::Committed(w) => {
                    state.retain_pending_for_direct_commit("inspector.graph.error_bar_stroke_pt");
                    push_existing_error_bar_patch(gs, sel_idx, apply_all, json!({ "stroke_width_pt": w }), intents);
                }
                StudioSpinnerOutcome::Cancelled => {
                    state.clear_pending_for_control("inspector.graph.error_bar_stroke_pt");
                }
                StudioSpinnerOutcome::Idle => {}
            }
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
            if switch_row(
                ui,
                tokens,
                meta,
                SwitchRowSpec {
                    widget_id: "inspector.graph.half_violin_with_points",
                    label: tr(locale, "inspector.graph.half_violin_raincloud"),
                    checked: all_half,
                    tooltip: None,
                    enabled: ctx_in.enabled,
                    disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
                    font_size: tokens.metrics.font_ui_body_pt,
                    row_height: tokens.metrics.min_hit_target_pt,
                    z_layer: ZLayer::Workspace,
                    value: Value::Bool(all_half),
                    tooltip_mode: TooltipMode::Standard,
                },
            ) {
                let next_half = !all_half;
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
                    let mut fields = Map::new();
                    fields.insert(String::from("gdo"), json!(next_gdo));
                    push_series_patch(gs, sel_idx, false, fields, intents);
                }
            }
        }

        // Series Y Axis Binding (Left Y / Right Y2)
        ui.add_space(group_gap);
        widgets::dim_name(ui, tr(locale, "fg.series_y_axis"));
        ui.add_space(gap);
        let uniform_y2 = uniform_by(targets, |s| s.bind_to_right_y2);
        let axis_opts = [
            SegmentedOption {
                widget_id: "inspector.graph.series_axis.left_y",
                label: tr(locale, "inspector.graph.axis.left_y"),
                tooltip: Some(tr(tokens.locale, "studio.tip.series_axis_bind")),
                value: None,
            },
            SegmentedOption {
                widget_id: "inspector.graph.series_axis.right_y2",
                label: tr(locale, "inspector.graph.axis.right_y2"),
                tooltip: Some(tr(tokens.locale, "studio.tip.series_axis_bind")),
                value: None,
            },
        ];
        let active_y2 = match uniform_y2 {
            Some(false) => 0,
            Some(true) => 1,
            None => usize::MAX,
        };
        if let Some(chosen) = segmented_control(ui, tokens, meta, &axis_opts, active_y2, ctx_in.enabled, ZLayer::Workspace) {
            let mut fields = Map::new();
            fields.insert(String::from("bind_to_right_y2"), json!(chosen == 1));
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        }

        // Horizontal Nudge (X)
        ui.add_space(group_gap);
        let off_cfg = ScrubUnitFieldConfig {
            command_id: Some("graph.setSeries"),
            step_per_pt: 0.05,
            decimals: 2,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            allow_unit_switch: false,
            ..ScrubUnitFieldConfig::new("inspector.graph.series_offset_x", tr(locale, "inspector.graph.series_offset_x"), -1000.0, 1000.0)
        };
        match studio_numeric_spinner(ui, tokens, meta, series.offset.x_data, &mut state.graph_inspector.series_offset_x_spinner, off_cfg) {
            StudioSpinnerOutcome::Pending(x_val) => {
                state.stage_pending_edit(
                    ui,
                    app,
                    "inspector.graph.series_offset_x",
                    PendingStudioEditOp::GraphSeries {
                        sheet_id: gs.id.clone(),
                        series_index: sel_idx,
                        apply_all,
                        field: "series_offset_x",
                        value: x_val,
                        anchor: series.offset.x_data,
                    },
                    false,
                    intents,
                );
            }
            StudioSpinnerOutcome::Committed(x_val) => {
                state.retain_pending_for_direct_commit("inspector.graph.series_offset_x");
                let mut fields = Map::new();
                fields.insert(String::from("offset"), json!({ "x_data": x_val }));
                push_series_patch(gs, sel_idx, apply_all, fields, intents);
            }
            StudioSpinnerOutcome::Cancelled => {
                state.clear_pending_for_control("inspector.graph.series_offset_x");
            }
            StudioSpinnerOutcome::Idle => {}
        }
    }

    // Forest Plot / Estimation Plot toggles
    if gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot) {
        ui.add_space(group_gap);
        if switch_row(
            ui,
            tokens,
            meta,
            SwitchRowSpec {
                widget_id: "inspector.graph.forest_show_pooled_diamond",
                label: tr(locale, "inspector.graph.forest_pooled_diamond"),
                checked: gs.spec.forest_show_pooled_diamond,
                tooltip: None,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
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
    ui.add_space(group_gap);
    render_advanced_palette_and_cvd(ui, gs, state, ctx_in, meta, intents);
}

#[allow(clippy::too_many_arguments)]
fn render_show_symbols_and_display_controls(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    series: &SeriesSpec,
    targets: &[SeriesSpec],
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
    let group_gap = tokens.metrics.space_md;

    if targets.iter().any(|s| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. } | GraphicalDataObject::BeforeAfterLines { .. })) {
        let show_symbols = targets.iter().all(|s| current_series_marker(s).is_some());
        ui.add_space(group_gap);
        if switch_row(
            ui,
            tokens,
            meta,
            SwitchRowSpec {
                widget_id: "inspector.graph.show_symbols",
                label: tr(locale, "inspector.graph.show_symbols"),
                checked: show_symbols,
                tooltip: None,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
                font_size: tokens.metrics.font_ui_body_pt,
                row_height: tokens.metrics.min_hit_target_pt,
                z_layer: ZLayer::Workspace,
                value: Value::Bool(show_symbols),
                tooltip_mode: TooltipMode::Standard,
            },
        ) {
            if show_symbols {
                if apply_all {
                    for (idx, s) in gs.spec.series.iter().enumerate() {
                        if let Some(m) = current_series_marker(s) {
                            state.graph_inspector.saved_series_marker.insert((gs.id.clone(), idx), m);
                        }
                    }
                } else if let Some(m) = current_series_marker(series) {
                    state.graph_inspector.saved_series_marker.insert((gs.id.clone(), sel_idx), m);
                }
                let mut fields = Map::new();
                fields.insert(String::from("marker"), Value::Null);
                push_series_patch(gs, sel_idx, apply_all, fields, intents);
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
                let mut fields = Map::new();
                let restored = restore_or_default_marker(&gs.id, sel_idx, series, state);
                fields.insert(String::from("marker"), json!(restored));
                push_series_patch(gs, sel_idx, false, fields, intents);
            }
        }
    }

    if matches!(gs.spec.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped) {
        let all_scatter = targets.iter().all(|s| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. }));
        let all_bar = targets.iter().all(|s| matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. }));
        ui.add_space(group_gap);
        widgets::dim_name(ui, tr(locale, "inspector.graph.series_display"));
        ui.add_space(gap);
        let display_opts = [
            SegmentedOption {
                widget_id: "inspector.graph.series_gdo.scatter_line",
                label: tr(locale, "inspector.graph.display.scatter_line"),
                tooltip: Some(tr(locale, "studio.tip.switch_gdo")),
                value: None,
            },
            SegmentedOption {
                widget_id: "inspector.graph.series_gdo.bar_replicates",
                label: tr(locale, "inspector.graph.display.bar_replicates"),
                tooltip: Some(tr(locale, "studio.tip.switch_gdo")),
                value: None,
            },
        ];
        let active_display = if all_scatter {
            0
        } else if all_bar {
            1
        } else {
            usize::MAX
        };
        if let Some(chosen) = segmented_control(ui, tokens, meta, &display_opts, active_display, ctx_in.enabled, ZLayer::Workspace) {
            let target_bar = chosen == 1;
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
                let mut fields = Map::new();
                fields.insert(String::from("gdo"), json!(next_gdo));
                push_series_patch(gs, sel_idx, false, fields, intents);
            }
        }
    }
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
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    widgets::dim_name(ui, tr(locale, "inspector.graph.all_palettes"));
    ui.add_space(gap);
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for &pal in &PaletteId::ALL {
            let wid = format!("inspector.graph.adv_palette.{pal:?}");
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec {
                    label: advanced_palette_label(locale, pal),
                    tooltip: pal.label(),
                    max_w: 148.0,
                    selected: gs.spec.palette == pal,
                    pick_one: true,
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

    ui.add_space(tokens.metrics.space_sm);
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

    ui.add_space(tokens.metrics.space_sm);
    widgets::dim_name(ui, tr(locale, "inspector.graph.cvd_preview"));
    ui.add_space(gap);
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for (slug, lbl, cvd) in [
            ("none", tr(locale, "inspector.cvd.normal"), None),
            ("protan", tr(locale, "inspector.cvd.protan"), Some(CvdKind::Protanopia)),
            ("deutan", tr(locale, "inspector.cvd.deutan"), Some(CvdKind::Deuteranopia)),
            ("tritan", tr(locale, "inspector.cvd.tritan"), Some(CvdKind::Tritanopia)),
            ("achroma", tr(locale, "inspector.cvd.grayscale"), Some(CvdKind::Achromatopsia)),
        ] {
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec {
                    label: lbl,
                    tooltip: tr(locale, "studio.tip.cvd_sim"),
                    max_w: 96.0,
                    selected: state.graph_inspector.cvd_preview == cvd,
                    pick_one: true,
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

#[cfg(test)]
mod tests {
    use super::{LineDashStyle, MarkerFillMode, MarkerShape, render_data_tab};
    use crate::UiApp;
    use crate::egui_shell::layout::{LayoutMetrics, ShellLayoutInput};
    use crate::egui_shell::trailing_studio::{TrailingStudioContext, TrailingStudioEguiState};
    use curvebook_doc::{DataSheet, GraphSheet, GraphicalDataObject, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_engine::Session;
    use serde_json::json;

    #[test]
    fn apply_all_show_symbols_and_series_display_preserve_existing_series_specs() {
        let mut doc = ProjectDocument::new("Graph Inspector All-Series Test").unwrap();
        let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).unwrap();
        xy.x_cells[0][0] = curvebook_doc::Cell::number(1.0);
        xy.data_sets[0].cells[0][0] = curvebook_doc::Cell::number(2.0);
        xy.data_sets[1].cells[0][0] = curvebook_doc::Cell::number(4.0);
        let ds = DataSheet::new("xy-1", "Data", TableArchetype::Xy(xy)).unwrap();
        let gid = SheetId::new("g-1");
        let gs = GraphSheet::new_uninitialized_for_data(gid.clone(), &ds).unwrap();
        doc.add_data_sheet(ds).unwrap();
        doc.add_graph_sheet(gs).unwrap();

        let mut app = UiApp::from_session(Session::from_document(doc));
        // Customize series 0 with open Square marker (10pt) and series 1 with markerless Dashed line.
        app.execute_command(
            "graph.setSeries",
            json!({
                "sheet_id": "g-1",
                "series_index": 0,
                "marker": {
                    "shape": "Square",
                    "size_pt": 10.0,
                    "fill_mode": "Open",
                    "stroke_color": [20, 40, 200, 255],
                    "fill_color": [255, 255, 255, 255],
                    "stroke_width_pt": 1.2
                }
            }),
        )
        .unwrap();
        app.execute_command(
            "graph.setSeries",
            json!({
                "sheet_id": "g-1",
                "series_index": 1,
                "marker": null,
                "gdo": serde_json::to_value(GraphicalDataObject::ScatterAndLine {
                    marker: None,
                    line: Some(curvebook_doc::ConnectingLineStyle {
                        kind: Default::default(),
                        dash_style: LineDashStyle::Dashed,
                        stroke_width_pt: 2.5,
                        color: curvebook_palette::Rgba8::rgb(180, 30, 30),
                    }),
                    area_fill: None,
                    replicate_lines: Default::default(),
                }).unwrap()
            }),
        )
        .unwrap();
        app.sync_views();

        let ctx = egui::Context::default();
        let tokens = crate::egui_shell::Tokens::default();
        let layout = LayoutMetrics::default().solve_shell_layout(ShellLayoutInput {
            viewport_w_pt: 1280.0,
            viewport_h_pt: 960.0,
            empty_workspace: false,
            navigator_open: true,
            inspector_open: true,
            family_open: false,
            leading_user_collapsed: false,
            trailing_user_collapsed: false,
            leading_width_override_pt: None,
            trailing_width_override_pt: None,
            host_draws_menu_bar: false,
            is_rtl: false,
        });
        let mut studio = TrailingStudioEguiState::default();
        studio.graph_inspector.apply_all_series = true;
        studio.graph_inspector.data_advanced_open = true;

        let click_id = |app: &mut UiApp, studio: &mut TrailingStudioEguiState, wid: &str| {
            let gs = app.document().graph_sheet(&gid).unwrap().clone();
            let mut meta = crate::egui_shell::FrameInspectMeta {
                viewport_rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 2400.0)),
                ..Default::default()
            };
            let raw =
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 2400.0))), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                let cx = TrailingStudioContext {
                    tokens: &tokens,
                    layout,
                    enabled: true,
                    focused: true,
                    selected_panel_index: None,
                    selected_graph_annotation: None,
                };
                render_data_tab(ui, app, &gs, studio, cx, &mut meta, &mut crate::egui_shell::PendingUiIntents::default());
            });
            out.textures_delta.clear();
            let pos = meta.entries.iter().find(|e| e.widget_id == wid).unwrap_or_else(|| panic!("missing {wid}")).clipped_rect.center();
            let mut intents = crate::egui_shell::PendingUiIntents::default();
            for pressed in [true, false] {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 2400.0))),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE },
                    ],
                    ..Default::default()
                };
                let mut out_ev = ctx.run_ui(raw, |ui| {
                    let cx = TrailingStudioContext {
                        tokens: &tokens,
                        layout,
                        enabled: true,
                        focused: true,
                        selected_panel_index: None,
                        selected_graph_annotation: None,
                    };
                    let mut step_meta = crate::egui_shell::FrameInspectMeta {
                        viewport_rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 2400.0)),
                        ..Default::default()
                    };
                    render_data_tab(ui, app, &gs, studio, cx, &mut step_meta, &mut intents);
                });
                out_ev.textures_delta.clear();
            }
            let _ = intents.commit_if_settled(app, false);
        };

        // Enable Show symbols with All series ON -> preserves series 0 Square/10pt/Open, adds marker to series 1.
        click_id(&mut app, &mut studio, "inspector.graph.show_symbols");
        {
            let gs = app.document().graph_sheet(&gid).unwrap();
            match &gs.spec.series[0].gdo {
                GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } => {
                    assert_eq!(m.shape, MarkerShape::Square);
                    assert!((m.size_pt - 10.0).abs() < 1e-6);
                    assert_eq!(m.fill_mode, MarkerFillMode::Open);
                }
                other => panic!("unexpected series 0 gdo: {other:?}"),
            }
            match &gs.spec.series[1].gdo {
                GraphicalDataObject::ScatterAndLine { marker: Some(_), line: Some(l), .. } => {
                    assert_eq!(l.dash_style, LineDashStyle::Dashed);
                }
                other => panic!("unexpected series 1 gdo: {other:?}"),
            }
        }

        // Click Scatter / Line with All series ON -> skips already-ScatterAndLine series 0 and 1.
        click_id(&mut app, &mut studio, "inspector.graph.series_gdo.scatter_line");
        let gs = app.document().graph_sheet(&gid).unwrap();
        match &gs.spec.series[0].gdo {
            GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } => {
                assert_eq!(m.shape, MarkerShape::Square);
                assert_eq!(m.fill_mode, MarkerFillMode::Open);
            }
            other => panic!("series 0 overwritten by scatter_line: {other:?}"),
        }
        match &gs.spec.series[1].gdo {
            GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => {
                assert_eq!(l.dash_style, LineDashStyle::Dashed);
            }
            other => panic!("series 1 line overwritten by scatter_line: {other:?}"),
        }
    }
}
