//! Graph Inspector `Data` tab: series target selector (`All series` + colored-dot chips),
//! aligned per-series appearance controls (`Color`, `Symbol`, `Line`, `Bars`, `Error Bars`),
//! graph-wide styling (`Palette`, `Grouped Arrangement`, `Orientation`), and collapsible `Advanced`.

mod advanced;
mod palette;
mod series_controls;
mod specialized;
mod subset_overrides;

use curvebook_doc::{
    CartesianOrientation, ConnectingLineStyle, DiagnosticPlotKind, ErrorBarDirection, GraphKind, GraphSheet, GraphicalDataObject, GroupedArrangement,
    LineConnectionKind, ReplicateLineMode, SeriesSpec, SummaryMeasure,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, MarkerStyle, Rgba8};
use egui::{Color32, CornerRadius, Vec2};
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::egui_shell::ui_kit::{TickSliderSpec, TickSliderStop, tick_slider};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, rgba8_to_color32, widgets};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::helpers::{
    SeriesChipSwatch, StudioButtonSpec, StudioCtx, StudioSegmentedOption, StudioSeriesChipSpec, StudioSwitchPatchSpec, WhyDefaultDisclosureSpec,
    effective_disabled_reason, studio_disclosure_button_with_tooltip, studio_field_label, studio_full_button, studio_section_header_with_tooltip,
    studio_segmented_patch_row, studio_series_chip, studio_sized_button, studio_switch_patch_row, studio_two_col_row, studio_why_default_disclosure,
};
use super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::{push_per_series_patches, push_series_patch, series_primary_color};

pub(in crate::egui_shell) use palette::{apply_palette_intent, common_palette_label};

use advanced::render_data_advanced_section;
use palette::{render_palette_dropdown, render_series_color_picker};
use series_controls::{
    render_bar_width_controls, render_error_bar_controls, render_line_controls, render_regression_overlay_controls, render_symbol_controls,
};
use specialized::{render_estimation_plot_controls, render_volcano_controls};

pub(super) fn current_series_marker(series: &SeriesSpec) -> Option<MarkerStyle> {
    match &series.gdo {
        GraphicalDataObject::ScatterAndLine { marker, .. } | GraphicalDataObject::BeforeAfterLines { marker, .. } => *marker,
        GraphicalDataObject::AlignedDotPlot { marker, .. } => Some(*marker),
        _ => None,
    }
}

pub(super) fn resolved_series_marker(
    doc: &curvebook_doc::ProjectDocument,
    gs: &GraphSheet,
    series: &SeriesSpec,
    series_idx: usize,
) -> Option<MarkerStyle> {
    let mut marker = current_series_marker(series)?;
    let defaults = curvebook_doc::figure_style_defaults(gs.spec.figure_style.profile, gs.spec.kind);
    let diameter = gs
        .spec
        .figure_style
        .marker_role
        .diameter_pt
        .or_else(|| doc.figure_style.as_ref().and_then(|fs| fs.marker_role.diameter_pt))
        .unwrap_or(defaults.marker_diameter_pt);
    let outline = gs
        .spec
        .figure_style
        .marker_role
        .outline_pt
        .or_else(|| doc.figure_style.as_ref().and_then(|fs| fs.marker_role.outline_pt))
        .unwrap_or(defaults.marker_outline_pt);
    if !series.style_overrides.marker_size_pt && (marker.size_pt - 5.0).abs() <= 1e-9 {
        marker.size_pt = diameter;
    }
    if !series.style_overrides.marker_stroke_width_pt && (marker.stroke_width_pt - 1.0).abs() <= 1e-9 {
        marker.stroke_width_pt = outline;
    }
    let cycle = gs
        .spec
        .figure_style
        .marker_role
        .shape_cycle
        .as_deref()
        .or_else(|| doc.figure_style.as_ref().and_then(|fs| fs.marker_role.shape_cycle.as_deref()));
    let slot = series.palette_slot.unwrap_or(series_idx);
    if !series.style_overrides.marker_shape
        && let Some(c) = cycle
        && !c.is_empty()
        && marker.shape == curvebook_doc::default_marker_shape(slot)
        && let Some(&shaped) = c.get(slot % c.len())
    {
        marker.shape = shaped;
    }
    Some(marker)
}

pub(super) fn resolved_error_bar_stroke_pt(doc: &curvebook_doc::ProjectDocument, gs: &GraphSheet, eb: &curvebook_doc::ErrorBarSpec) -> f64 {
    eb.stroke_width_pt.unwrap_or_else(|| {
        let base = curvebook_doc::figure_style_defaults(gs.spec.figure_style.profile, gs.spec.kind).error_bar_pt;
        gs.spec
            .figure_style
            .stroke_roles
            .error_bar_pt
            .or_else(|| doc.figure_style.as_ref().and_then(|fs| fs.stroke_roles.error_bar_pt))
            .unwrap_or(base)
    })
}

pub(super) fn series_supports_markers(series: &SeriesSpec) -> bool {
    matches!(
        series.gdo,
        GraphicalDataObject::ScatterAndLine { .. } | GraphicalDataObject::BeforeAfterLines { .. } | GraphicalDataObject::AlignedDotPlot { .. }
    )
}

pub(super) fn current_series_line(series: &SeriesSpec) -> Option<(LineDashStyle, f64)> {
    match &series.gdo {
        GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => Some((l.dash_style, l.stroke_width_pt)),
        GraphicalDataObject::BeforeAfterLines { stroke_width_pt, .. } => Some((LineDashStyle::Solid, *stroke_width_pt)),
        GraphicalDataObject::KaplanMeierStep { stroke_width_pt, .. } => Some((LineDashStyle::Solid, *stroke_width_pt)),
        _ => None,
    }
}

pub(super) fn series_supports_line(series: &SeriesSpec) -> bool {
    matches!(
        series.gdo,
        GraphicalDataObject::ScatterAndLine { .. } | GraphicalDataObject::BeforeAfterLines { .. } | GraphicalDataObject::KaplanMeierStep { .. }
    )
}

pub(super) fn series_supports_bars(series: &SeriesSpec) -> bool {
    matches!(series.gdo, GraphicalDataObject::BarWithReplicates { .. } | GraphicalDataObject::FloatingBar { .. })
}

/// Whether `kind`'s chart compiler honours `SeriesSpec::show_raw_data` (`CB-1818`).
pub(super) const fn graph_kind_supports_raw_data(kind: GraphKind) -> bool {
    matches!(kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped | GraphKind::Histogram)
}

/// Whether `kind`'s chart compiler renders `SeriesSpec::y_error_bars` (`CB-1818`).
pub(super) const fn graph_kind_supports_error_bars(kind: GraphKind) -> bool {
    matches!(kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped)
}

#[cfg(test)]
pub(super) fn resolve_volcano_fc_cutoffs_for_test(
    doc: &curvebook_doc::ProjectDocument,
    gs: &GraphSheet,
    volc: &curvebook_doc::VolcanoSpec,
) -> Option<(f64, f64)> {
    specialized::resolve_volcano_fc_cutoffs(doc, gs, volc)
}

pub(super) const fn extract_series_alpha_byte(gdo: &GraphicalDataObject) -> u8 {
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
        | GraphicalDataObject::Raincloud { fill_color, .. }
        | GraphicalDataObject::FloatingBar { fill_color, .. } => fill_color.a,
        GraphicalDataObject::AlignedDotPlot { marker, .. } => marker.fill_color.a,
        GraphicalDataObject::BeforeAfterLines { line_color, .. } | GraphicalDataObject::KaplanMeierStep { line_color, .. } => line_color.a,
        GraphicalDataObject::PartsOfWhole { .. } => 255,
    }
}

pub(super) fn uniform_by<T: Copy + PartialEq>(targets: &[SeriesSpec], f: impl Fn(&SeriesSpec) -> T) -> Option<T> {
    let first = f(targets.first()?);
    targets[1..].iter().all(|s| f(s) == first).then_some(first)
}

pub(super) fn uniform_rgb(targets: &[SeriesSpec]) -> Option<Rgba8> {
    let first = series_primary_color(targets.first()?);
    targets[1..]
        .iter()
        .all(|s| {
            let c = series_primary_color(s);
            c.r == first.r && c.g == first.g && c.b == first.b
        })
        .then_some(first)
}

pub(super) fn uniform_eb_direction(targets: &[SeriesSpec]) -> Option<ErrorBarDirection> {
    let mut dirs = targets.iter().filter_map(|s| s.y_error_bars.map(|e| e.direction));
    let first = dirs.next()?;
    dirs.all(|d| d == first).then_some(first)
}

pub(super) fn push_series_field(gs: &GraphSheet, sel_idx: usize, apply_all: bool, key: &str, value: Value, intents: &mut PendingUiIntents) {
    let mut fields = Map::new();
    fields.insert(key.to_owned(), value);
    push_series_patch(gs, sel_idx, apply_all, fields, intents);
}

pub(super) fn push_existing_series_field(
    gs: &GraphSheet,
    sel_idx: usize,
    apply_all: bool,
    key: &str,
    value: Value,
    has_feature: impl Fn(&SeriesSpec) -> bool,
    intents: &mut PendingUiIntents,
) {
    if apply_all {
        if gs.spec.series.iter().all(&has_feature) {
            push_series_field(gs, sel_idx, true, key, value, intents);
        } else {
            let patches: Vec<Value> = gs
                .spec
                .series
                .iter()
                .enumerate()
                .filter(|(_, s)| has_feature(s))
                .map(|(idx, _)| {
                    let mut m = Map::new();
                    m.insert(String::from("series_index"), json!(idx));
                    m.insert(key.to_owned(), value.clone());
                    Value::Object(m)
                })
                .collect();
            push_per_series_patches(gs, patches, intents);
        }
    } else if gs.spec.series.get(sel_idx).is_some_and(&has_feature) {
        push_series_field(gs, sel_idx, false, key, value, intents);
    }
}

pub(super) fn push_existing_error_bar_patch(gs: &GraphSheet, sel_idx: usize, apply_all: bool, eb_patch: Value, intents: &mut PendingUiIntents) {
    push_existing_series_field(gs, sel_idx, apply_all, "y_error_bars", eb_patch, |s| s.y_error_bars.is_some(), intents);
}

pub(super) fn series_matches_display(series: &SeriesSpec, target_bar: bool) -> bool {
    if target_bar {
        matches!(series.gdo, GraphicalDataObject::BarWithReplicates { .. })
    } else {
        matches!(series.gdo, GraphicalDataObject::ScatterAndLine { .. })
    }
}

pub(super) fn same_rgb(a: Rgba8, b: Rgba8) -> bool {
    a.r == b.r && a.g == b.g && a.b == b.b
}

pub(super) fn carry_rgb(existing: Rgba8, next_rgb: Rgba8) -> Rgba8 {
    Rgba8::rgba(next_rgb.r, next_rgb.g, next_rgb.b, existing.a)
}

pub(super) fn restore_or_build_display_gdo(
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
    let slot = current.palette_slot.unwrap_or(series_index);
    build_display_gdo(target_bar, slot, cur_color)
}

/// Build a minimal `marker` JSON patch when re-enabling symbols (`CB-1817`), sending only fields
/// that were explicitly overridden or non-default before hiding so figure-style updates still reach
/// default series while custom GDO marker styles restore faithfully.
pub(super) fn restore_or_default_marker_patch(
    sheet_id: &curvebook_doc::SheetId,
    series_index: usize,
    series: &SeriesSpec,
    state: &TrailingStudioEguiState,
) -> Value {
    let cur_color = series_primary_color(series);
    let mut obj = Map::new();
    if let Some((mut saved, saved_ov)) = state.graph_inspector.saved_series_marker.get(&(sheet_id.clone(), series_index)).copied() {
        if !same_rgb(saved.stroke_color, cur_color) && !same_rgb(saved.fill_color, cur_color) {
            saved.fill_color = carry_rgb(saved.fill_color, cur_color);
            saved.stroke_color = carry_rgb(saved.stroke_color, cur_color);
        }
        let slot = series.palette_slot.unwrap_or(series_index);
        obj.insert(String::from("fill_color"), json!(saved.fill_color));
        obj.insert(String::from("stroke_color"), json!(saved.stroke_color));
        obj.insert(String::from("fill_mode"), json!(saved.fill_mode));
        if saved_ov.marker_shape || saved.shape != curvebook_doc::default_marker_shape(slot) {
            obj.insert(String::from("shape"), json!(saved.shape));
        }
        if saved_ov.marker_size_pt || (saved.size_pt - 5.0).abs() > 1e-9 {
            obj.insert(String::from("size_pt"), json!(saved.size_pt));
        }
        if saved_ov.marker_stroke_width_pt || (saved.stroke_width_pt - 1.0).abs() > 1e-9 {
            obj.insert(String::from("stroke_width_pt"), json!(saved.stroke_width_pt));
        }
    } else {
        obj.insert(String::from("fill_color"), json!(cur_color));
        obj.insert(String::from("stroke_color"), json!(cur_color));
    }
    Value::Object(obj)
}

fn build_display_gdo(target_bar: bool, slot: usize, color: Rgba8) -> GraphicalDataObject {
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
            marker: Some(MarkerStyle {
                shape: curvebook_doc::default_marker_shape(slot),
                fill_color: color,
                stroke_color: color,
                ..MarkerStyle::default()
            }),
            line: Some(ConnectingLineStyle { kind: LineConnectionKind::PointToPoint, dash_style: LineDashStyle::Solid, stroke_width_pt: 1.5, color }),
            area_fill: None,
            replicate_lines: ReplicateLineMode::SummaryCenter,
        }
    }
}

/// Selected series target bundle shared by per-series controls in the Data tab.
#[derive(Clone, Copy)]
pub(super) struct SeriesTarget<'a> {
    pub(super) gs: &'a GraphSheet,
    pub(super) series: &'a SeriesSpec,
    pub(super) targets: &'a [SeriesSpec],
    pub(super) sel_idx: usize,
    pub(super) apply_all: bool,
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
    // Enforce exact 4 pt (`space_xs`) intra-group rhythm across the Data tab (`V4.1`, `V4.3`)
    // so sibling rows do not double-stack egui's default item spacing with manual gaps.
    ui.spacing_mut().item_spacing.y = tokens.metrics.space_xs;
    let inter_group_extra = tokens.metrics.space_md;
    let is_heatmap = gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let is_mv = gs.spec.kind == GraphKind::MultipleVariables;
    let sel_idx = state.graph_series_index;

    // 1. Selected Series target & per-series appearance controls (above the divider).
    if let Some(series) = gs.spec.series.get(sel_idx)
        && !is_heatmap
        && !is_mv
    {
        // 1. Series target, Series Display, Color, Opacity & Data points
        let apply_all = state.graph_inspector.apply_all_series && gs.spec.series.len() > 1;
        render_series_section_header(ui, gs, sel_idx, apply_all, tokens);
        render_series_selector(ui, gs, state, tokens, ctx_in.enabled, meta);
        subset_overrides::render_subset_picker_and_override_resets(ui, gs, state, ctx_in, meta, intents);

        let apply_all = state.graph_inspector.apply_all_series && gs.spec.series.len() > 1;
        let targets: &[SeriesSpec] = if apply_all { &gs.spec.series } else { std::slice::from_ref(series) };
        let target = SeriesTarget { gs, series, targets, sel_idx, apply_all };

        let has_subset = !apply_all && !state.graph_inspector.selected_series_subset.is_empty();
        let subset_indices = has_subset.then(|| subset_overrides::resolved_target_indices(gs, state)).unwrap_or_default();
        let subset_specs: Vec<SeriesSpec> = subset_indices.iter().filter_map(|&i| gs.spec.series.get(i).cloned()).collect();
        let style_target =
            if !subset_specs.is_empty() { SeriesTarget { gs, series, targets: &subset_specs, sel_idx, apply_all: false } } else { target };

        if matches!(gs.spec.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped) {
            render_series_display_control(ui, target, state, ctx_in, meta, intents);
        }

        render_series_color_picker(ui, style_target, &subset_indices, state, ctx_in, meta, intents);
        render_series_opacity_slider(ui, style_target, &subset_indices, ctx_in, meta, intents);

        // `CB-1818`: show raw-data toggle only on graph kinds whose chart compiler honours it.
        if graph_kind_supports_raw_data(gs.spec.kind) {
            let all_raw_shown = targets.iter().all(|s| s.show_raw_data);
            studio_switch_patch_row(
                ui,
                tokens,
                meta,
                &StudioSwitchPatchSpec::new(
                    "inspector.graph.show_raw_data",
                    tr(locale, "inspector.graph.show_raw_data"),
                    all_raw_shown,
                    ctx_in.enabled,
                )
                .with_tooltip(tr(locale, "tooltip.studio.data.show_raw_data")),
                |next| push_series_field(gs, sel_idx, apply_all, "show_raw_data", json!(next), intents),
            );
        }

        // Symbol (shape / size / fill)
        if targets.iter().any(series_supports_markers) {
            render_symbol_controls(ui, app, target, state, ctx_in, meta, intents);
        }

        // Line (style / width)
        if targets.iter().any(series_supports_line) {
            render_line_controls(ui, app, target, state, ctx_in, meta, intents);
        }

        // Regression Overlay (XY graphs with compatible fits) — paired beside Line controls above the fold
        render_regression_overlay_controls(ui, app, target, state, ctx_in, meta, intents);

        // Bars (width + auto reset)
        if targets.iter().any(series_supports_bars) {
            render_bar_width_controls(ui, app, target, state, ctx_in, meta, intents);
        }

        // Error Bars (metric + direction) — only for graph kinds that draw `SeriesSpec::y_error_bars` (`CB-1818`).
        if graph_kind_supports_error_bars(gs.spec.kind) {
            render_error_bar_controls(ui, target, state, ctx_in, meta, intents);
        }

        // Discreet `"Why this default?"` disclosure for group graphs using individual points + 95% CI (`SP4.1`, `SP10.4`).
        let graph_rationales = cached_graph_rationales(ui.ctx(), app, gs);
        if !graph_rationales.is_empty() {
            ui.add_space(tokens.metrics.space_xs);
            let panel_w = ui.available_width().max(120.0);
            studio_why_default_disclosure(
                ui,
                &graph_rationales,
                &mut state.graph_inspector.why_default_open,
                WhyDefaultDisclosureSpec {
                    toggle_widget_id: "inspector.graph.why_default_toggle",
                    copy_widget_prefix: "inspector.graph.why_default_copy",
                    tooltip_key: "tooltip.studio.data.why_default",
                    panel_w,
                },
                ctx_in,
                meta,
            );
        }
    }

    // 2. Graph-wide styling (clearly separated from per-series controls by a `space_lg` divider gutter).
    if !is_heatmap {
        if !is_mv && !gs.spec.series.is_empty() {
            let sep_h = (tokens.metrics.space_lg - 2.0 * ui.spacing().item_spacing.y).max(tokens.metrics.space_xs);
            let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(48.0), sep_h), egui::Sense::hover());
            if ui.is_rect_visible(sep_rect) {
                ui.painter().hline(sep_rect.x_range(), sep_rect.center().y, egui::Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider));
            }
        }
        render_palette_dropdown(ui, gs, state, ctx_in, meta, intents);
    }

    render_graph_orientation_control(ui, gs, ctx_in, meta, intents);

    if gs.spec.kind == GraphKind::Grouped {
        studio_section_header_with_tooltip(
            ui,
            tokens,
            tr(locale, "inspector.graph.grouped_arrangement"),
            None,
            true,
            tr(locale, "tooltip.studio.data.grouped_arrangement"),
        );
        render_grouped_arrangement_grid(ui, gs, ctx_in, meta, intents);
    }

    if gs.spec.kind == GraphKind::Survival {
        ui.add_space(inter_group_extra);
        studio_switch_patch_row(
            ui,
            tokens,
            meta,
            &StudioSwitchPatchSpec::new(
                "inspector.graph.survival_number_at_risk",
                tr(locale, "inspector.graph.survival_number_at_risk"),
                gs.spec.survival_number_at_risk,
                ctx_in.enabled,
            )
            .with_tooltip(tr(locale, "tooltip.studio.data.survival_at_risk")),
            |next| intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "survival_number_at_risk": next })),
        );
    }

    if gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot) {
        render_estimation_plot_controls(ui, gs, state, ctx_in, meta, intents);
    }

    if gs.spec.kind == GraphKind::Diagnostic(DiagnosticPlotKind::Volcano) {
        render_volcano_controls(ui, app, gs, state, ctx_in, meta, intents);
    }

    // 3. Collapsible Advanced section (`space_md + item_spacing.y = 12 pt = space_lg`, `V4.3`).
    ui.add_space(inter_group_extra);
    if studio_disclosure_button_with_tooltip(
        ui,
        tokens,
        meta,
        ("inspector.graph.data.advanced_toggle", tr(locale, "inspector.advanced"), Some(tr(locale, "tooltip.studio.data.advanced"))),
        state.graph_inspector.data_advanced_open,
        ctx_in.enabled,
    ) {
        state.graph_inspector.data_advanced_open = !state.graph_inspector.data_advanced_open;
    }

    if state.graph_inspector.data_advanced_open {
        render_data_advanced_section(ui, app, gs, state, ctx_in, meta, intents);
    }

    // 4. Footer contextual utility triggers
    ui.add_space(inter_group_extra);
    widgets::divider(ui);
    if is_mv
        && studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.graph.more_bubble",
                tr(locale, "inspector.graph.bubble_mv_encoding"),
                tr(locale, "studio.tip.mv_open_bubble_dialog"),
                ctx_in.enabled,
            )
            .with_command_id(Some("ui.graph.bubblePlot.open")),
        )
    {
        intents.push_ui("ui.graph.bubblePlot.open", json!({ "sheet_id": gs.id.as_str() }));
    }
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.apply_style",
            tr(locale, "cmd.ui.applyStyleFrom.open"),
            tr(locale, "studio.tip.apply_style_from"),
            ctx_in.enabled,
        )
        .with_command_id(Some("ui.applyStyleFrom.open")),
    ) {
        intents.push_ui("ui.applyStyleFrom.open", json!({ "sheet_id": gs.id.as_str() }));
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
    studio_section_header_with_tooltip(
        ui,
        tokens,
        tr(locale, "inspector.graph.series"),
        scope_text.as_deref(),
        false,
        tr(locale, "tooltip.studio.data.series"),
    );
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
                        state.graph_inspector.selected_series_subset.clear();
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
                        state.graph_inspector.selected_series_subset.clear();
                        state.graph_inspector.active_popup = None;
                        state.graph_inspector.reset_series_spinners();
                    }
                }
            });
        });
}

/// Rationales for `gs`, recomputed only after an edit because they count the values of its table.
fn cached_graph_rationales(ctx: &egui::Context, app: &UiApp, gs: &GraphSheet) -> Vec<&'static curvebook_doc::StatisticalDefaultRationale> {
    type Cached = (u64, Vec<&'static curvebook_doc::StatisticalDefaultRationale>);
    let cache_id = egui::Id::unique(("inspector_graph_rationales", gs.id.as_str()));
    let seq = app.mutation_seq();
    if let Some((cached_seq, cached)) = ctx.data(|d| d.get_temp::<Cached>(cache_id))
        && cached_seq == seq
    {
        return cached;
    }
    let source = app.document().resolve_source_data_sheet(&gs.spec.primary_source_sheet_id);
    let rationales = curvebook_doc::default_rationales_for_graph(&gs.spec, source);
    ctx.data_mut(|d| d.insert_temp::<Cached>(cache_id, (seq, rationales.clone())));
    rationales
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
    let all_bars = gs.spec.series.iter().all(|s| matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. }));
    for pair in options.chunks(2) {
        ui.horizontal(|row| {
            row.spacing_mut().item_spacing.x = gap;
            for &(arr, lbl) in pair {
                let available = all_bars || arr != GroupedArrangement::Stacked;
                let wid = format!("inspector.graph.arr.{arr:?}");
                if studio_sized_button(
                    row,
                    tokens,
                    meta,
                    cell_w,
                    &StudioButtonSpec::new(&wid, lbl, tr(locale, "studio.tip.grouped_arrangement"), ctx_in.enabled && available)
                        .with_disabled_reason((!available).then(|| tr(locale, "inspector.graph.arr.stacked_needs_bars")))
                        .with_selected(gs.spec.grouped_arrangement == arr)
                        .with_pick_one(true)
                        .with_command_id(Some("graph.setSpec")),
                ) {
                    intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "grouped_arrangement": arr } }));
                }
            }
        });
    }
}

fn render_series_display_control(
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
    let all_scatter = targets.iter().all(|s| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. }));
    let all_bar = targets.iter().all(|s| matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. }));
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
        (Some(tr(locale, "studio.tip.switch_gdo")), None),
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

fn render_series_opacity_slider(
    ui: &mut egui::Ui,
    target: SeriesTarget<'_>,
    subset_indices: &[usize],
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SeriesTarget { gs, series, targets, sel_idx, apply_all } = target;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let uniform_alpha_pct = uniform_by(targets, |s| ((f64::from(extract_series_alpha_byte(&s.gdo)) / 255.0) * 100.0).round() as u8);
    let cur_alpha_pct = uniform_alpha_pct.unwrap_or_else(|| ((f64::from(extract_series_alpha_byte(&series.gdo)) / 255.0) * 100.0).round() as u8);
    let val_text = uniform_alpha_pct.map_or_else(|| tr(locale, "inspector.mixed").to_owned(), |pct| format!("{pct}%"));
    let opacity_stops = [
        TickSliderStop { value: 0.0, label: "0%", widget_id: Some("inspector.graph.alpha.0") },
        TickSliderStop { value: 25.0, label: "25%", widget_id: Some("inspector.graph.alpha.25") },
        TickSliderStop { value: 50.0, label: "50%", widget_id: Some("inspector.graph.alpha.50") },
        TickSliderStop { value: 75.0, label: "75%", widget_id: Some("inspector.graph.alpha.75") },
        TickSliderStop { value: 100.0, label: "100%", widget_id: Some("inspector.graph.alpha.100") },
    ];
    let val_fg = if !ctx_in.enabled {
        tokens.text_disabled
    } else if uniform_alpha_pct.is_none() {
        tokens.text_muted
    } else {
        tokens.text_strong
    };
    let avail_w = ui.available_width().max(96.0);
    ui.vertical(|col| {
        col.spacing_mut().item_spacing.y = 0.0;
        col.allocate_ui_with_layout(
            Vec2::new(avail_w, tokens.metrics.line_height_ui_body_pt),
            egui::Layout::left_to_right(egui::Align::Center),
            |hdr| {
                studio_field_label(hdr, tokens, tr(locale, "fg.opacity"), ctx_in.enabled);
                hdr.with_layout(egui::Layout::right_to_left(egui::Align::Center), |r| {
                    r.label(egui::RichText::new(&val_text).size(tokens.metrics.font_ui_body_pt).color(val_fg));
                });
            },
        );
        if let Some(next_pct) = tick_slider(
            col,
            tokens,
            meta,
            &TickSliderSpec {
                widget_id: "inspector.graph.alpha_slider",
                label: tr(locale, "fg.opacity"),
                value: f64::from(cur_alpha_pct),
                min: 0.0,
                max: 100.0,
                step: 5.0,
                value_text: "",
                ticks: &opacity_stops,
                width: None,
                compact: false,
                enabled: ctx_in.enabled,
                disabled_reason: effective_disabled_reason(ctx_in.enabled, None, locale),
                tooltip: Some(tr(locale, "studio.tip.series_opacity")),
                z_layer: ZLayer::Workspace,
            },
        ) {
            let alpha_u8 = ((next_pct / 100.0) * 255.0).round().clamp_or_lo(0.0, 255.0) as u8;
            if !subset_indices.is_empty() {
                let mut fields = Map::new();
                fields.insert(String::from("alpha"), json!(alpha_u8));
                subset_overrides::push_subset_series_patch(gs, subset_indices, fields, intents);
            } else {
                push_series_field(gs, sel_idx, apply_all, "alpha", json!(alpha_u8), intents);
            }
        }
    });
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
    let opts = [
        StudioSegmentedOption::new("inspector.graph.orientation.vertical", tr(locale, "inspector.graph.orientation.vertical"), "vertical")
            .with_tooltip(tr(locale, "studio.tip.orient_vertical"))
            .with_inspect_value(json!("vertical")),
        StudioSegmentedOption::new("inspector.graph.orientation.horizontal", tr(locale, "inspector.graph.orientation.horizontal"), "horizontal")
            .with_tooltip(tr(locale, "studio.tip.orient_horizontal"))
            .with_inspect_value(json!("horizontal")),
    ];
    let cur_orient = if gs.spec.orientation == CartesianOrientation::Horizontal { "horizontal" } else { "vertical" };
    studio_two_col_row(ui, tokens, tr(locale, "inspector.graph.orientation"), ctx_in.enabled, |right_ui, _| {
        studio_segmented_patch_row(right_ui, &mut StudioCtx::new(tokens, meta), &opts, Some(cur_orient), (None, None), ctx_in.enabled, |slug| {
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "orientation": slug }));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::render_data_tab;
    use crate::UiApp;
    use crate::egui_shell::layout::{LayoutMetrics, ShellLayoutInput};
    use crate::egui_shell::trailing_studio::{TrailingStudioContext, TrailingStudioEguiState};
    use curvebook_doc::{DataSheet, GraphSheet, GraphicalDataObject, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_engine::Session;
    use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape};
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
