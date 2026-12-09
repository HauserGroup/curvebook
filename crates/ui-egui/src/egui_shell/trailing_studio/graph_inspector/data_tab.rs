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
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::ui_kit::{SegmentedOption, TickSliderSpec, TickSliderStop, segmented_control, tick_slider};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, rgba8_to_color32, widgets};
use crate::i18n::{tr, tr_or_fallback};
use crate::inspect::ZLayer;

use super::super::helpers::{
    SeriesChipSwatch, StudioButtonSpec, StudioChipSpec, StudioDropdownOption, StudioDropdownPopupSpec, StudioLengthSpinnerSpec,
    StudioMenuTriggerSpec, StudioPaletteTriggerSpec, StudioSeriesChipSpec, StudioSimpleSpinnerSpec, handle_studio_spinner_outcome,
    show_studio_dropdown_popup, studio_chip, studio_disclosure_button, studio_dropdown_menu, studio_full_button, studio_length_spinner_pt,
    studio_palette_menu_trigger, studio_section_header, studio_series_chip, studio_simple_numeric_spinner, studio_sized_button, studio_two_col_row,
};
use super::super::{PendingStudioEditOp, TrailingStudioContext, TrailingStudioEguiState};
use super::{GraphInspectorPopup, advanced_mv_heatmap, push_per_series_patches, push_series_patch, series_primary_color, set_series_primary_color};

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

fn push_series_field(gs: &GraphSheet, sel_idx: usize, apply_all: bool, key: &str, value: Value, intents: &mut PendingUiIntents) {
    let mut fields = Map::new();
    fields.insert(key.to_owned(), value);
    push_series_patch(gs, sel_idx, apply_all, fields, intents);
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
                GraphicalDataObject::BarWithReplicates { fill_color, .. } => {
                    *fill_color = carry_rgb(*fill_color, cur_color);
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
            border_color: Rgba8::BLACK,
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
        if FormCtx::workspace(ui, tokens, meta).workspace_switch_row(
            "inspector.graph.show_raw_data",
            tr(locale, "inspector.graph.show_raw_data"),
            all_raw_shown,
            None,
            ctx_in.enabled,
        ) {
            push_series_field(gs, sel_idx, apply_all, "show_raw_data", json!(!all_raw_shown), intents);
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
        if FormCtx::workspace(ui, tokens, meta).workspace_switch_row(
            "inspector.graph.survival_number_at_risk",
            tr(locale, "inspector.graph.survival_number_at_risk"),
            gs.spec.survival_number_at_risk,
            None,
            ctx_in.enabled,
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

    if any_overlay {
        ui.add_space(gap);
        if FormCtx::workspace(ui, tokens, meta).workspace_switch_row(
            "inspector.graph.hide_fitted_curve",
            tr(locale, "inspector.graph.fitted_curve_overlay"),
            true,
            None,
            ctx_in.enabled,
        ) {
            push_series_field(gs, sel_idx, apply_all, "regression_overlay", Value::Null, intents);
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
        let choices: Vec<(String, &'static str, PaletteId)> =
            PaletteId::ALL.iter().map(|&pal| (format!("inspector.graph.palette.{pal:?}"), advanced_palette_label(locale, pal), pal)).collect();
        let options: Vec<StudioDropdownOption<'_, PaletteId>> =
            choices.iter().map(|(wid, lbl, pal)| StudioDropdownOption { widget_id: wid, label: lbl, selected: *pal == cur, value: *pal }).collect();
        if let Some(picked) = show_studio_dropdown_popup(
            ui.ctx(),
            tokens,
            meta,
            resp.rect,
            &mut state.graph_inspector.active_popup,
            GraphInspectorPopup::Palette,
            ctx_in.enabled,
            &StudioDropdownPopupSpec {
                popup_id: egui::Id::unique(("inspector_graph_palette_popup", gs.id.as_str())),
                popup_widget_id: "popup.inspector.graph.palette",
                popup_title: tr(locale, "inspector.graph.palette"),
                command_id: Some("graph.setSpec"),
            },
            &options,
        ) && picked != cur
        {
            apply_palette_intent(gs, picked, intents);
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
    let options: Vec<StudioDropdownOption<'_, Rgba8>> = choices
        .iter()
        .map(|(wid, lbl, c)| StudioDropdownOption {
            widget_id: wid,
            label: lbl,
            selected: uniform.is_some_and(|cur| c.r == cur.r && c.g == cur.g && c.b == cur.b),
            value: *c,
        })
        .collect();
    if let Some(picked) = studio_dropdown_menu(
        ui,
        tokens,
        meta,
        &mut state.graph_inspector.active_popup,
        GraphInspectorPopup::SeriesColor,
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
        &StudioDropdownPopupSpec {
            popup_id: egui::Id::unique(("inspector_graph_color_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.series_color",
            popup_title: tr(locale, "inspector.graph.series_color"),
            command_id: Some("graph.setSeries"),
        },
        &options,
    ) {
        push_series_field(gs, sel_idx, apply_all, "color", json!(picked), intents);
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
        ("inspector.graph.shape.Circle", "●", MarkerShape::Circle),
        ("inspector.graph.shape.Square", "■", MarkerShape::Square),
        ("inspector.graph.shape.TriangleUp", "▲", MarkerShape::TriangleUp),
        ("inspector.graph.shape.Diamond", "◆", MarkerShape::Diamond),
    ];
    let uniform_shape = uniform_by(targets, |s| current_series_marker(s).map(|m| m.shape)).flatten();
    let active_shape_idx = uniform_shape.and_then(|sh| shapes.iter().position(|(_, _, s)| *s == sh)).unwrap_or(usize::MAX);
    let mut chosen_shape = None;
    studio_two_col_row(ui, tokens, tr_or_fallback(locale, "fg.symbol_shape", "Shape"), ctx_in.enabled && any_marker, |right_ui, _| {
        chosen_shape = FormCtx::workspace(right_ui, tokens, meta).workspace_segmented_row(
            &shapes,
            active_shape_idx,
            Some(tr(locale, "studio.tip.marker_shape")),
            ctx_in.enabled,
        );
    });
    if let Some(shape) = chosen_shape {
        push_series_field(gs, sel_idx, apply_all, "marker", json!({ "shape": shape }), intents);
    }

    ui.add_space(gap);
    let sym_outcome = studio_length_spinner_pt(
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
    );
    handle_studio_spinner_outcome(
        ui,
        app,
        state,
        "inspector.graph.symbol_size_pt",
        sym_outcome,
        |size_pt| PendingStudioEditOp::GraphSeries {
            sheet_id: gs.id.clone(),
            series_index: sel_idx,
            apply_all,
            field: "symbol_size_pt",
            value: size_pt,
            anchor: marker.size_pt,
        },
        |_, size_pt, intents| push_series_field(gs, sel_idx, apply_all, "marker", json!({ "size_pt": size_pt }), intents),
        intents,
    );

    ui.add_space(gap);
    let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::SymbolFill);
    let uniform_fill = uniform_by(targets, |s| current_series_marker(s).map(|m| m.fill_mode));
    let fill_text = match uniform_fill {
        Some(Some(mode)) => marker_fill_label(locale, mode),
        Some(None) => tr(locale, "inspector.graph.fill.hidden"),
        None => tr(locale, "inspector.mixed"),
    };
    let fill_options = [
        ("inspector.graph.fill.filled", MarkerFillMode::Filled),
        ("inspector.graph.fill.open", MarkerFillMode::Open),
        ("inspector.graph.fill.semi_top", MarkerFillMode::SemiFilledTop),
        ("inspector.graph.fill.semi_bottom", MarkerFillMode::SemiFilledBottom),
    ]
    .map(|(wid, m)| StudioDropdownOption {
        widget_id: wid,
        label: marker_fill_label(locale, m),
        selected: uniform_fill == Some(Some(m)),
        value: m,
    });
    if let Some(mode) = studio_dropdown_menu(
        ui,
        tokens,
        meta,
        &mut state.graph_inspector.active_popup,
        GraphInspectorPopup::SymbolFill,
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
        &StudioDropdownPopupSpec {
            popup_id: egui::Id::unique(("inspector_graph_fill_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.symbol_fill",
            popup_title: tr(locale, "inspector.graph.symbol_fill"),
            command_id: Some("graph.setSeries"),
        },
        &fill_options,
    ) {
        push_series_field(gs, sel_idx, apply_all, "marker", json!({ "fill_mode": mode }), intents);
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
        let options = [
            ("inspector.graph.line_dash.solid", Some(LineDashStyle::Solid)),
            ("inspector.graph.line_dash.dashed", Some(LineDashStyle::Dashed)),
            ("inspector.graph.line_dash.dotted", Some(LineDashStyle::Dotted)),
            ("inspector.graph.line_dash.long_dash", Some(LineDashStyle::LongDash)),
            ("inspector.graph.line_dash.none", None),
        ]
        .map(|(wid, opt)| StudioDropdownOption {
            widget_id: wid,
            label: opt.map_or_else(|| tr(locale, "r13.common.none"), |d| line_dash_label(locale, d)),
            selected: uniform_dash == Some(opt),
            value: opt,
        });
        if let Some(opt) = studio_dropdown_menu(
            ui,
            tokens,
            meta,
            &mut state.graph_inspector.active_popup,
            GraphInspectorPopup::LineStyle,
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
            &StudioDropdownPopupSpec {
                popup_id: egui::Id::unique(("inspector_graph_line_popup", gs.id.as_str())),
                popup_widget_id: "popup.inspector.graph.line_dash",
                popup_title: tr(locale, "inspector.graph.line_style"),
                command_id: Some("graph.setSeries"),
            },
            &options,
        ) {
            let val = opt.map_or(Value::Null, |dash| json!({ "dash_style": dash }));
            push_series_field(gs, sel_idx, apply_all, "connecting_line", val, intents);
        }
        ui.add_space(gap);
    }

    let cur_width = sample_line.map_or(1.5, |(_, w)| w);
    let line_outcome = studio_length_spinner_pt(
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
    );
    handle_studio_spinner_outcome(
        ui,
        app,
        state,
        "inspector.graph.line_width_pt",
        line_outcome,
        |width_pt| PendingStudioEditOp::GraphSeries {
            sheet_id: gs.id.clone(),
            series_index: sel_idx,
            apply_all,
            field: "line_width_pt",
            value: width_pt,
            anchor: cur_width,
        },
        |_, width_pt, intents| push_series_field(gs, sel_idx, apply_all, "connecting_line", json!({ "stroke_width_pt": width_pt }), intents),
        intents,
    );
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
    let bar_outcome = studio_length_spinner_pt(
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
    );
    handle_studio_spinner_outcome(
        ui,
        app,
        state,
        "inspector.graph.bar_width_pt",
        bar_outcome,
        |width_pt| PendingStudioEditOp::GraphSeries {
            sheet_id: gs.id.clone(),
            series_index: sel_idx,
            apply_all,
            field: "bar_width_pt",
            value: width_pt,
            anchor: disp_w,
        },
        |_, width_pt, intents| push_series_field(gs, sel_idx, apply_all, "bar_width_pt", json!(width_pt), intents),
        intents,
    );

    ui.add_space(gap);
    if FormCtx::workspace(ui, tokens, meta).workspace_switch_row(
        "inspector.graph.bar_width_auto",
        tr(locale, "fg.bar_width_auto"),
        all_auto,
        Some(tr(locale, "studio.tip.bar_width_auto")),
        ctx_in.enabled,
    ) {
        let val = if all_auto { json!(disp_w) } else { Value::Null };
        push_series_field(gs, sel_idx, apply_all, "bar_width_pt", val, intents);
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

    let eb_options = [
        StudioDropdownOption {
            widget_id: "inspector.graph.eb.off",
            label: error_bar_metric_label(locale, None),
            selected: uniform_metric == Some(None),
            value: None,
        },
        StudioDropdownOption {
            widget_id: "inspector.graph.eb.sd",
            label: error_bar_metric_label(locale, Some(ErrorBarMetric::Sd)),
            selected: uniform_metric == Some(Some(ErrorBarMetric::Sd)),
            value: Some(ErrorBarMetric::Sd),
        },
        StudioDropdownOption {
            widget_id: "inspector.graph.eb.sem",
            label: error_bar_metric_label(locale, Some(ErrorBarMetric::Sem)),
            selected: uniform_metric == Some(Some(ErrorBarMetric::Sem)),
            value: Some(ErrorBarMetric::Sem),
        },
        StudioDropdownOption {
            widget_id: "inspector.graph.eb.ci95",
            label: error_bar_metric_label(locale, Some(ErrorBarMetric::ConfidenceInterval95)),
            selected: uniform_metric == Some(Some(ErrorBarMetric::ConfidenceInterval95)),
            value: Some(ErrorBarMetric::ConfidenceInterval95),
        },
        StudioDropdownOption {
            widget_id: "inspector.graph.eb.iqr",
            label: error_bar_metric_label(locale, Some(ErrorBarMetric::InterquartileRange)),
            selected: uniform_metric == Some(Some(ErrorBarMetric::InterquartileRange)),
            value: Some(ErrorBarMetric::InterquartileRange),
        },
        StudioDropdownOption {
            widget_id: "inspector.graph.eb.range",
            label: error_bar_metric_label(locale, Some(ErrorBarMetric::Range)),
            selected: uniform_metric == Some(Some(ErrorBarMetric::Range)),
            value: Some(ErrorBarMetric::Range),
        },
    ];
    let eb_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::ErrorBarMetric);
    if let Some(opt) = studio_dropdown_menu(
        ui,
        tokens,
        meta,
        &mut state.graph_inspector.active_popup,
        GraphInspectorPopup::ErrorBarMetric,
        &StudioMenuTriggerSpec {
            widget_id: "inspector.graph.eb_metric",
            label: tr(locale, "inspector.graph.eb.metric"),
            value_text: metric_text,
            is_mixed: uniform_metric.is_none(),
            tooltip: tr(locale, "studio.tip.error_bar_metric"),
            swatch: None,
            open: eb_open,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setSeries"),
        },
        &StudioDropdownPopupSpec {
            popup_id: egui::Id::unique(("inspector_graph_eb_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.eb_metric",
            popup_title: tr(locale, "inspector.graph.eb.metric_title"),
            command_id: Some("graph.setSeries"),
        },
        &eb_options,
    ) {
        let val = opt.map_or(Value::Null, |m| json!({ "metric": m }));
        push_series_field(gs, sel_idx, apply_all, "y_error_bars", val, intents);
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

    let eff_options = [
        StudioDropdownOption {
            widget_id: "inspector.graph.estimation_effect_size.mean_difference",
            label: estimation_effect_label(locale, EstimationEffectSize::MeanDifference),
            selected: est.effect_size == EstimationEffectSize::MeanDifference,
            value: EstimationEffectSize::MeanDifference,
        },
        StudioDropdownOption {
            widget_id: "inspector.graph.estimation_effect_size.median_difference",
            label: estimation_effect_label(locale, EstimationEffectSize::MedianDifference),
            selected: est.effect_size == EstimationEffectSize::MedianDifference,
            value: EstimationEffectSize::MedianDifference,
        },
        StudioDropdownOption {
            widget_id: "inspector.graph.estimation_effect_size.hedges_g",
            label: estimation_effect_label(locale, EstimationEffectSize::HedgesG),
            selected: est.effect_size == EstimationEffectSize::HedgesG,
            value: EstimationEffectSize::HedgesG,
        },
        StudioDropdownOption {
            widget_id: "inspector.graph.estimation_effect_size.cliffs_delta",
            label: estimation_effect_label(locale, EstimationEffectSize::CliffsDelta),
            selected: est.effect_size == EstimationEffectSize::CliffsDelta,
            value: EstimationEffectSize::CliffsDelta,
        },
    ];
    let eff_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::EstimationEffectSize);
    if let Some(picked) = studio_dropdown_menu(
        ui,
        tokens,
        meta,
        &mut state.graph_inspector.active_popup,
        GraphInspectorPopup::EstimationEffectSize,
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
        &StudioDropdownPopupSpec {
            popup_id: egui::Id::unique(("inspector_graph_est_eff_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.estimation_effect_size",
            popup_title: tr(locale, "inspector.graph.estimation_effect_size"),
            command_id: Some("graph.setSpec"),
        },
        &eff_options,
    ) {
        let mut next = *est;
        next.effect_size = picked;
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation": next }));
    }

    ui.add_space(gap);
    let mode_options = [
        StudioDropdownOption {
            widget_id: "inspector.graph.estimation_comparison_mode.auto",
            label: estimation_comparison_label(locale, EstimationComparisonMode::Auto),
            selected: est.comparison_mode == EstimationComparisonMode::Auto,
            value: EstimationComparisonMode::Auto,
        },
        StudioDropdownOption {
            widget_id: "inspector.graph.estimation_comparison_mode.shared_control",
            label: estimation_comparison_label(locale, EstimationComparisonMode::SharedControl),
            selected: est.comparison_mode == EstimationComparisonMode::SharedControl,
            value: EstimationComparisonMode::SharedControl,
        },
        StudioDropdownOption {
            widget_id: "inspector.graph.estimation_comparison_mode.paired_repeated",
            label: estimation_comparison_label(locale, EstimationComparisonMode::PairedRepeated),
            selected: est.comparison_mode == EstimationComparisonMode::PairedRepeated,
            value: EstimationComparisonMode::PairedRepeated,
        },
        StudioDropdownOption {
            widget_id: "inspector.graph.estimation_comparison_mode.adjacent_pairs",
            label: estimation_comparison_label(locale, EstimationComparisonMode::AdjacentPairs),
            selected: est.comparison_mode == EstimationComparisonMode::AdjacentPairs,
            value: EstimationComparisonMode::AdjacentPairs,
        },
    ];
    let mode_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::EstimationComparisonMode);
    if let Some(picked) = studio_dropdown_menu(
        ui,
        tokens,
        meta,
        &mut state.graph_inspector.active_popup,
        GraphInspectorPopup::EstimationComparisonMode,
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
        &StudioDropdownPopupSpec {
            popup_id: egui::Id::unique(("inspector_graph_est_mode_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.estimation_comparison_mode",
            popup_title: tr(locale, "inspector.graph.estimation_comparison_mode"),
            command_id: Some("graph.setSpec"),
        },
        &mode_options,
    ) {
        let mut next = *est;
        next.comparison_mode = picked;
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation": next }));
    }

    ui.add_space(gap);
    if FormCtx::workspace(ui, tokens, meta).workspace_switch_row(
        "inspector.graph.estimation_show_bootstrap",
        tr(locale, "inspector.graph.estimation_show_bootstrap"),
        est.show_bootstrap_curve,
        None,
        ctx_in.enabled,
    ) {
        let mut next = *est;
        next.show_bootstrap_curve = !est.show_bootstrap_curve;
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation": next }));
    }

    let paired_checked = gs.spec.estimation_paired_lines || est.paired_lines;
    ui.add_space(gap);
    if FormCtx::workspace(ui, tokens, meta).workspace_switch_row(
        "inspector.graph.estimation_paired_lines",
        tr(locale, "inspector.graph.estimation_paired_lines"),
        paired_checked,
        None,
        ctx_in.enabled,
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
    let p_outcome = studio_simple_numeric_spinner(
        ui,
        tokens,
        meta,
        &StudioSimpleSpinnerSpec {
            widget_id: "inspector.graph.volcano_p_threshold",
            label: tr(locale, "inspector.graph.volcano_p_threshold"),
            command_id: Some("graph.setSpec"),
            value: p_cur,
            min: 0.0001,
            max: 0.5,
            step: 0.005,
            decimals: 4,
            enabled: ctx_in.enabled,
        },
        &mut state.graph_inspector.volcano_p_spinner,
    );
    handle_studio_spinner_outcome(
        ui,
        app,
        state,
        "inspector.graph.volcano_p_threshold",
        p_outcome,
        |val| PendingStudioEditOp::GraphSpec {
            sheet_id: gs.id.clone(),
            field: "volcano_p_threshold",
            value: val.clamp_or_lo(0.0001, 0.5),
            anchor: p_cur,
        },
        |_, val, intents| {
            let mut next = cur_vol.clone();
            next.p_threshold = Some(val.clamp_or_lo(0.0001, 0.5));
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
        },
        intents,
    );

    ui.add_space(gap);
    let fc_cur = cur_vol.fc_upper.or_else(|| cur_vol.fc_lower.map(f64::abs)).unwrap_or(1.0).clamp_or_lo(0.0, 10.0);
    let fc_outcome = studio_simple_numeric_spinner(
        ui,
        tokens,
        meta,
        &StudioSimpleSpinnerSpec {
            widget_id: "inspector.graph.volcano_fc_cutoff",
            label: tr(locale, "inspector.graph.volcano_fc_cutoff"),
            command_id: Some("graph.setSpec"),
            value: fc_cur,
            min: 0.0,
            max: 10.0,
            step: 0.1,
            decimals: 2,
            enabled: ctx_in.enabled,
        },
        &mut state.graph_inspector.volcano_fc_spinner,
    );
    handle_studio_spinner_outcome(
        ui,
        app,
        state,
        "inspector.graph.volcano_fc_cutoff",
        fc_outcome,
        |val| PendingStudioEditOp::GraphSpec {
            sheet_id: gs.id.clone(),
            field: "volcano_fc_cutoff",
            value: val.clamp_or_lo(0.0, 10.0),
            anchor: fc_cur,
        },
        |_, val, intents| {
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
        },
        intents,
    );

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
    let active_mode = label_modes.iter().position(|(_, _, m)| *m == cur_vol.label_mode).unwrap_or(1);
    if let Some(mode) = FormCtx::workspace(ui, tokens, meta).workspace_segmented_row(&label_modes, active_mode, None, ctx_in.enabled) {
        let mut next = cur_vol.clone();
        next.label_mode = mode;
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
    }

    if cur_vol.label_mode == VolcanoLabelMode::TopN {
        ui.add_space(gap);
        let top_n_cur = f64::from(cur_vol.top_n_labels.min(MAX_VOLCANO_AUTO_LABELS));
        let top_n_outcome = studio_simple_numeric_spinner(
            ui,
            tokens,
            meta,
            &StudioSimpleSpinnerSpec {
                widget_id: "inspector.graph.volcano_top_n",
                label: tr(locale, "inspector.graph.volcano_top_n"),
                command_id: Some("graph.setSpec"),
                value: top_n_cur,
                min: 0.0,
                max: f64::from(MAX_VOLCANO_AUTO_LABELS),
                step: 1.0,
                decimals: 0,
                enabled: ctx_in.enabled,
            },
            &mut state.graph_inspector.volcano_top_n_spinner,
        );
        handle_studio_spinner_outcome(
            ui,
            app,
            state,
            "inspector.graph.volcano_top_n",
            top_n_outcome,
            |val| PendingStudioEditOp::GraphSpec {
                sheet_id: gs.id.clone(),
                field: "volcano_top_n",
                value: val.round().clamp_or_lo(0.0, f64::from(MAX_VOLCANO_AUTO_LABELS)),
                anchor: top_n_cur,
            },
            |_, val, intents| {
                let mut next = cur_vol.clone();
                next.top_n_labels = val.round().clamp_or_lo(0.0, f64::from(MAX_VOLCANO_AUTO_LABELS)) as u16;
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
            },
            intents,
        );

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
        let active_rank = rank_modes.iter().position(|(_, _, r)| *r == cur_vol.label_rank_by).unwrap_or(0);
        if let Some(rank_by) = FormCtx::workspace(ui, tokens, meta).workspace_segmented_row(&rank_modes, active_rank, None, ctx_in.enabled) {
            let mut next = cur_vol.clone();
            next.label_rank_by = rank_by;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
        }
    }

    ui.add_space(gap);
    let ns_alpha_cur = f64::from(cur_vol.ns_alpha).clamp_or_lo(0.05, 1.0);
    let ns_outcome = studio_simple_numeric_spinner(
        ui,
        tokens,
        meta,
        &StudioSimpleSpinnerSpec {
            widget_id: "inspector.graph.volcano_ns_alpha",
            label: tr(locale, "inspector.graph.volcano_ns_alpha"),
            command_id: Some("graph.setSpec"),
            value: ns_alpha_cur,
            min: 0.05,
            max: 1.0,
            step: 0.05,
            decimals: 2,
            enabled: ctx_in.enabled,
        },
        &mut state.graph_inspector.volcano_ns_alpha_spinner,
    );
    handle_studio_spinner_outcome(
        ui,
        app,
        state,
        "inspector.graph.volcano_ns_alpha",
        ns_outcome,
        |val| PendingStudioEditOp::GraphSpec {
            sheet_id: gs.id.clone(),
            field: "volcano_ns_alpha",
            value: val.clamp_or_lo(0.05, 1.0),
            anchor: ns_alpha_cur,
        },
        |_, val, intents| {
            let mut next = cur_vol.clone();
            next.ns_alpha = val.clamp_or_lo(0.05, 1.0) as f32;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
        },
        intents,
    );

    ui.add_space(gap);
    if FormCtx::workspace(ui, tokens, meta).workspace_switch_row(
        "inspector.graph.volcano_show_hit_counts",
        tr(locale, "inspector.graph.volcano_show_hit_counts"),
        cur_vol.show_hit_counts,
        None,
        ctx_in.enabled,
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
            push_series_field(gs, sel_idx, apply_all, "alpha", json!(alpha_u8), intents);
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
            let active_rl = uniform_rl.and_then(|m| rl_modes.iter().position(|(_, _, mode)| *mode == m)).unwrap_or(usize::MAX);
            if let Some(rl) = FormCtx::workspace(ui, tokens, meta).workspace_segmented_row(
                &rl_modes,
                active_rl,
                Some(tr(locale, "studio.tip.connect_replicates")),
                ctx_in.enabled,
            ) {
                push_series_field(gs, sel_idx, apply_all, "replicate_lines", json!(rl), intents);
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
            let border_outcome = studio_length_spinner_pt(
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
            );
            handle_studio_spinner_outcome(
                ui,
                app,
                state,
                "inspector.graph.bar_border_width_pt",
                border_outcome,
                |w| PendingStudioEditOp::GraphSeries {
                    sheet_id: gs.id.clone(),
                    series_index: sel_idx,
                    apply_all,
                    field: "bar_border_width_pt",
                    value: w,
                    anchor: border_width_pt,
                },
                |_, w, intents| {
                    push_series_field(gs, sel_idx, apply_all, "border_width_pt", json!(w), intents);
                },
                intents,
            );
        }

        // Error Bar Stroke Width
        if let Some(eb) = series.y_error_bars.or_else(|| targets.iter().find_map(|s| s.y_error_bars)) {
            ui.add_space(group_gap);
            let eb_stroke_outcome = studio_length_spinner_pt(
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
            );
            handle_studio_spinner_outcome(
                ui,
                app,
                state,
                "inspector.graph.error_bar_stroke_pt",
                eb_stroke_outcome,
                |w| PendingStudioEditOp::GraphSeries {
                    sheet_id: gs.id.clone(),
                    series_index: sel_idx,
                    apply_all,
                    field: "error_bar_stroke_pt",
                    value: w,
                    anchor: eb.stroke_width_pt,
                },
                |_, w, intents| {
                    push_existing_error_bar_patch(gs, sel_idx, apply_all, json!({ "stroke_width_pt": w }), intents);
                },
                intents,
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
            if FormCtx::workspace(ui, tokens, meta).workspace_switch_row(
                "inspector.graph.half_violin_with_points",
                tr(locale, "inspector.graph.half_violin_raincloud"),
                all_half,
                None,
                ctx_in.enabled,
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
                    push_series_field(gs, sel_idx, false, "gdo", json!(next_gdo), intents);
                }
            }
        }

        // Series Y Axis Binding (Left Y / Right Y2)
        ui.add_space(group_gap);
        widgets::dim_name(ui, tr(locale, "fg.series_y_axis"));
        ui.add_space(gap);
        let uniform_y2 = uniform_by(targets, |s| s.bind_to_right_y2);
        let axis_opts = [
            ("inspector.graph.series_axis.left_y", tr(locale, "inspector.graph.axis.left_y"), false),
            ("inspector.graph.series_axis.right_y2", tr(locale, "inspector.graph.axis.right_y2"), true),
        ];
        let active_y2 = match uniform_y2 {
            Some(false) => 0,
            Some(true) => 1,
            None => usize::MAX,
        };
        if let Some(bind_y2) = FormCtx::workspace(ui, tokens, meta).workspace_segmented_row(
            &axis_opts,
            active_y2,
            Some(tr(tokens.locale, "studio.tip.series_axis_bind")),
            ctx_in.enabled,
        ) {
            push_series_field(gs, sel_idx, apply_all, "bind_to_right_y2", json!(bind_y2), intents);
        }

        // Horizontal Nudge (X)
        ui.add_space(group_gap);
        let off_outcome = studio_simple_numeric_spinner(
            ui,
            tokens,
            meta,
            &StudioSimpleSpinnerSpec {
                widget_id: "inspector.graph.series_offset_x",
                label: tr(locale, "inspector.graph.series_offset_x"),
                command_id: Some("graph.setSeries"),
                value: series.offset.x_data,
                min: -1000.0,
                max: 1000.0,
                step: 0.05,
                decimals: 2,
                enabled: ctx_in.enabled,
            },
            &mut state.graph_inspector.series_offset_x_spinner,
        );
        handle_studio_spinner_outcome(
            ui,
            app,
            state,
            "inspector.graph.series_offset_x",
            off_outcome,
            |x_val| PendingStudioEditOp::GraphSeries {
                sheet_id: gs.id.clone(),
                series_index: sel_idx,
                apply_all,
                field: "series_offset_x",
                value: x_val,
                anchor: series.offset.x_data,
            },
            |_, x_val, intents| {
                push_series_field(gs, sel_idx, apply_all, "offset", json!({ "x_data": x_val }), intents);
            },
            intents,
        );
    }

    // Forest Plot / Estimation Plot toggles
    if gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot) {
        ui.add_space(group_gap);
        if FormCtx::workspace(ui, tokens, meta).workspace_switch_row(
            "inspector.graph.forest_show_pooled_diamond",
            tr(locale, "inspector.graph.forest_pooled_diamond"),
            gs.spec.forest_show_pooled_diamond,
            None,
            ctx_in.enabled,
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
        if FormCtx::workspace(ui, tokens, meta).workspace_switch_row(
            "inspector.graph.show_symbols",
            tr(locale, "inspector.graph.show_symbols"),
            show_symbols,
            None,
            ctx_in.enabled,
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
        }
    }

    if matches!(gs.spec.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped) {
        let all_scatter = targets.iter().all(|s| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. }));
        let all_bar = targets.iter().all(|s| matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. }));
        ui.add_space(group_gap);
        widgets::dim_name(ui, tr(locale, "inspector.graph.series_display"));
        ui.add_space(gap);
        let display_opts = [
            ("inspector.graph.series_gdo.scatter_line", tr(locale, "inspector.graph.display.scatter_line"), false),
            ("inspector.graph.series_gdo.bar_replicates", tr(locale, "inspector.graph.display.bar_replicates"), true),
        ];
        let active_display = if all_scatter {
            0
        } else if all_bar {
            1
        } else {
            usize::MAX
        };
        if let Some(target_bar) = FormCtx::workspace(ui, tokens, meta).workspace_segmented_row(
            &display_opts,
            active_display,
            Some(tr(locale, "studio.tip.switch_gdo")),
            ctx_in.enabled,
        ) {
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
