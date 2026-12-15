//! Column, grouped bar, replicate scatter, box-and-whisker, violin, floating bar,
//! before/after paired lines, and auto-stacked collision-free significance brackets.

mod brackets_cld;
mod items;

use curvebook_doc::{
    AxisSpec, CartesianOrientation, CategoricalTickSource, ColumnTable, ErrorBarMetric, ErrorBarSpec, GraphSheet, GraphicalDataObject,
    GroupedArrangement, GroupedTable, NestedGroupColumn, NestedTable, PairwiseDisplayMode, ProjectDocument, ReplicateOverlayStyle, SheetId,
    SubcolumnMode, SummaryMeasure, TableArchetype, TickLabelFormat,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::sum::SummaryMoments;
use curvebook_palette::{MarkerStyle, Rgba8};
use curvebook_stats::column::summarize_pre_summarized_points;

use crate::xy::is_log_like;
pub use brackets_cld::is_grouped_cell_comparison;
pub(crate) use brackets_cld::{CldSlotMeta, ResolvedCldLabels, cld_reserved_top_margin_pt, render_cld_labels, resolve_cld_overlay};
pub(crate) use items::{
    BoxWhiskerRenderCfg, FloatingBarRenderCfg, HalfViolinSpec, KDE_SAMPLES, ReplicateDotCtx, ViolinRenderCfg, emit_half_violin_polygon,
    emit_replicate_dots_oriented, render_box_whisker_obs, render_floating_bar_bounds, render_violin_obs,
};

use brackets_cld::{count_active_brackets, item_summary_value, render_cld_labels_oriented, render_pairwise_brackets_oriented};
use items::{ItemRenderFlags, render_before_after_connectors_oriented, render_single_item_oriented};

use crate::scene::{ChartError, ChartScene, ChartWarning, SourceCellId};
use crate::xy::{
    ChromeAxes, SegmentedAxis, YTickMarginLayout, compute_central_tendency, compute_raw_error_bounds, configure_plot_rect_for_y_ticks,
    estimate_categorical_x_margins_pt, estimate_y_preview_span, preview_y_ticks_for_axis, primary_info_sheet_id, render_cartesian_chrome_full,
    render_legend_and_annotations_with_offset, resolve_data_sheet, summarize_subcells,
};

#[derive(Debug, Clone)]
pub(crate) struct RawObs {
    pub(crate) value: f64,
    pub(crate) source: SourceCellId,
}

#[derive(Debug, Clone)]
enum ExtractedKind {
    Raw(Vec<RawObs>),
    PreSummarized { mode: SubcolumnMode, center: f64, lower: f64, upper: f64, source: SourceCellId },
}

#[derive(Debug, Clone)]
struct CategorySlotItem {
    group_key: usize,
    col_index: usize,
    override_series_index: Option<usize>,
    row_index: Option<usize>,
    match_label: String,
    alt_label: String,
    row_label: Option<String>,
    col_label: String,
    x_pos: f64,
    slot_width_data: f64,
    bar_width_override_pt: Option<f64>,
    gdo: GraphicalDataObject,
    y_error_bars: Option<ErrorBarSpec>,
    default_color: Rgba8,
    bind_to_right_y2: bool,
    payload: ExtractedKind,
    excluded_values: Vec<f64>,
    stack_group: Option<usize>,
    cached_unclipped_kde: Option<Vec<(f64, f64)>>,
}

/// Rendered slot geometry bound used by CLD label and pairwise comparison bracket layout.
///
/// `cat_pt` is the screen coordinate along the category axis (`x` in vertical orientation, `y` in
/// horizontal orientation). `val_ext_pt` is the farthest visual extent along the value axis
/// (topmost `y` in vertical orientation, rightmost `x` in horizontal orientation).
#[derive(Debug, Clone)]
pub(crate) struct RenderedSlotBound {
    pub(crate) group_key: usize,
    pub(crate) label: String,
    pub(crate) alt_label: String,
    pub(crate) row_label: Option<String>,
    pub(crate) col_label: String,
    pub(crate) cat_pt: f64,
    pub(crate) val_ext_pt: f64,
}

#[derive(Default)]
struct StackAccum {
    pos: Vec<f64>,
    neg: Vec<f64>,
}

#[derive(Clone, Copy)]
struct SlotGeom {
    cx: f64,
    width_pt: f64,
}

struct ConnectorAxes<'a> {
    x: &'a SegmentedAxis,
    y: &'a SegmentedAxis,
    y2: Option<&'a SegmentedAxis>,
}

/// Compile a column, grouped, or nested graph sheet into vector primitives inside `scene`.
pub fn compile_column_or_grouped_graph(graph: &GraphSheet, doc: &ProjectDocument, scene: &mut ChartScene) -> Result<(), ChartError> {
    compile_column_or_grouped_graph_with_typography(graph, doc, scene, curvebook_text::ExportTypography::bundled_only())
}

fn bracket_top_margin_pt(active_bracket_est: usize, legacy_v1: bool, scene_height_pt: f64) -> f64 {
    if active_bracket_est == 0 {
        0.0
    } else if legacy_v1 {
        ((active_bracket_est.min(4) as f64) * 16.0).min(64.0)
    } else {
        let (raw, height_frac): (f64, f64) = match active_bracket_est {
            1 => (14.0, 0.22),
            2 => (24.0, 0.22),
            3 => (36.0, 0.22),
            4 => (50.0, 0.22),
            5 => (58.0, 0.28),
            _ => (74.0, 0.36),
        };
        raw.min((scene_height_pt * height_frac).max(28.0))
    }
}

fn bracket_headroom_fraction(active_bracket_est: usize, has_cld: bool, legacy_v1: bool) -> f64 {
    let bracket_headroom = if active_bracket_est > 0 {
        if legacy_v1 { (0.14 + 0.04 * (active_bracket_est.saturating_sub(1).min(3) as f64)).min(0.26) } else { 0.06 }
    } else {
        0.05
    };
    if has_cld { if active_bracket_est > 0 { (bracket_headroom + 0.05).min(0.30) } else { 0.12 } } else { bracket_headroom }
}

struct HorizontalPlotLayout<'a> {
    has_y2: bool,
    legend_reserve: Option<crate::scales::AutoLegendReserve>,
    tick_positions: &'a [(f64, String)],
    active_bracket_est: usize,
    has_cld: bool,
}

fn configure_horizontal_plot_rect(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    layout: HorizontalPlotLayout<'_>,
    typography: &curvebook_text::ExportTypography,
) -> f64 {
    configure_plot_rect_for_y_ticks(
        graph,
        Some(doc),
        scene,
        &YTickMarginLayout { has_y2: layout.has_y2, legend_reserve: layout.legend_reserve, y_ticks: layout.tick_positions, ..Default::default() },
        typography,
    );
    let has_y_title = !graph.spec.y_axis.title.trim().is_empty();
    let max_cat_w_pt = layout
        .tick_positions
        .iter()
        .map(|(_, lbl)| curvebook_text::measure_text_pt_with_typography(&curvebook_text::RichText::plain(lbl), 8.0, typography, None).width_pt)
        .fold(0.0_f64, f64::max);
    if max_cat_w_pt > 0.0 {
        let min_left = if has_y_title { 28.0 + max_cat_w_pt + 10.0 } else { 14.0 + max_cat_w_pt + 8.0 };
        let right = scene.plot_rect_pt.right();
        let max_left = (scene.width_pt * 0.42).min((right - 40.0).max(scene.plot_rect_pt.x));
        let new_left = scene.plot_rect_pt.x.max(min_left).min(max_left);
        scene.plot_rect_pt.x = new_left;
        scene.plot_rect_pt.width = (right - new_left).max(40.0);
    }
    let extra_right = (if layout.active_bracket_est > 0 { ((layout.active_bracket_est.min(4) as f64) * 18.0).min(72.0) } else { 0.0 })
        + if layout.has_cld { 24.0 } else { 0.0 };
    if extra_right > 0.0 {
        let shrink = extra_right.min((scene.plot_rect_pt.width - 40.0).max(0.0));
        scene.plot_rect_pt.width -= shrink;
        shrink
    } else {
        0.0
    }
}

struct VerticalPlotLayout<'a> {
    has_y2: bool,
    top_extra_pt: f64,
    legend_reserve: Option<crate::scales::AutoLegendReserve>,
    tick_positions: &'a [(f64, String)],
    val_vals: &'a [f64],
    include_zero: bool,
    headroom: f64,
}

fn configure_vertical_plot_rect(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    layout: VerticalPlotLayout<'_>,
    typography: &curvebook_text::ExportTypography,
) {
    let (y_prev_bot, y_prev_top) = estimate_y_preview_span(graph, scene, layout.top_extra_pt);
    let y_preview_axis = SegmentedAxis::build(
        &graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        y_prev_bot,
        y_prev_top,
        layout.val_vals,
        layout.include_zero,
        layout.headroom,
    );
    let y_preview_ticks = preview_y_ticks_for_axis(graph, doc, &y_preview_axis, typography);
    let mut y_margin_layout = YTickMarginLayout {
        has_y2: layout.has_y2,
        top_bracket_extra_pt: layout.top_extra_pt,
        legend_reserve: layout.legend_reserve,
        y_ticks: &y_preview_ticks,
        ..Default::default()
    };
    configure_plot_rect_for_y_ticks(graph, Some(doc), scene, &y_margin_layout, typography);
    let cat_x = estimate_categorical_x_margins_pt(graph, doc, scene.plot_rect_pt.width, layout.tick_positions, typography);
    if cat_x.extra_bottom_pt > 0.0 || cat_x.min_left_pt > 0.0 {
        (y_margin_layout.extra_bottom_pt, y_margin_layout.min_left_pt) = (cat_x.extra_bottom_pt, cat_x.min_left_pt);
        configure_plot_rect_for_y_ticks(graph, Some(doc), scene, &y_margin_layout, typography);
    }
}

struct OrientedAxisDomains<'a> {
    is_horizontal: bool,
    has_y2: bool,
    cat_vals: &'a [f64],
    val_vals: &'a [f64],
    y2_vals: &'a [f64],
    include_zero: bool,
    headroom: f64,
}

fn build_oriented_axes(
    graph: &GraphSheet,
    r: crate::scene::RectPt,
    domains: &OrientedAxisDomains<'_>,
) -> (SegmentedAxis, SegmentedAxis, Option<SegmentedAxis>) {
    if domains.is_horizontal {
        let x_axis = SegmentedAxis::build(
            &graph.spec.x_axis,
            crate::scales::AxisOrientation::Horizontal,
            r.x,
            r.right(),
            domains.val_vals,
            domains.include_zero,
            domains.headroom,
        );
        let y_axis =
            SegmentedAxis::build(&graph.spec.y_axis, crate::scales::AxisOrientation::Vertical, r.bottom(), r.y, domains.cat_vals, false, 0.0);
        let y2_axis = domains.has_y2.then(|| {
            let y2_spec = graph.spec.y2_axis.clone().unwrap_or_else(|| AxisSpec::linear("Y2"));
            SegmentedAxis::build(&y2_spec, crate::scales::AxisOrientation::Vertical, r.bottom(), r.y, domains.cat_vals, false, 0.0)
        });
        (x_axis, y_axis, y2_axis)
    } else {
        let x_axis =
            SegmentedAxis::build(&graph.spec.x_axis, crate::scales::AxisOrientation::Horizontal, r.x, r.right(), domains.cat_vals, false, 0.0);
        let y_axis = SegmentedAxis::build(
            &graph.spec.y_axis,
            crate::scales::AxisOrientation::Vertical,
            r.bottom(),
            r.y,
            domains.val_vals,
            domains.include_zero,
            domains.headroom,
        );
        let y2_axis = domains.has_y2.then(|| {
            let y2_spec = graph.spec.y2_axis.clone().unwrap_or_else(|| AxisSpec::linear("Y2"));
            let source = if domains.y2_vals.is_empty() { domains.val_vals } else { domains.y2_vals };
            SegmentedAxis::build(&y2_spec, crate::scales::AxisOrientation::Vertical, r.bottom(), r.y, source, domains.include_zero, domains.headroom)
        });
        (x_axis, y_axis, y2_axis)
    }
}

fn emit_excluded_category_points(
    scene: &mut ChartScene,
    items: &[CategorySlotItem],
    axes: ConnectorAxes<'_>,
    is_horizontal: bool,
    marker_diameter_pt: f64,
) {
    let r = scene.plot_rect_pt;
    let excl_marker = crate::excluded_point_marker_style(marker_diameter_pt);
    for item in items {
        if item.excluded_values.is_empty() {
            continue;
        }
        let Some((_, cat_pt)) = axes.x.map_value(item.x_pos) else {
            continue;
        };
        let target_val = if !is_horizontal && item.bind_to_right_y2 { axes.y2.unwrap_or(axes.y) } else { axes.y };
        for &val in &item.excluded_values {
            if let Some((_, val_pt)) = target_val.map_value(val) {
                let pt = if is_horizontal { crate::scene::PointPt::new(val_pt, cat_pt) } else { crate::scene::PointPt::new(cat_pt, val_pt) };
                crate::markers::emit_marker(&mut scene.primitives, pt, &excl_marker, Some(r));
            }
        }
    }
}

fn render_non_connector_items(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex,
    items: &mut [CategorySlotItem],
    axes: ConnectorAxes<'_>,
    flags: ItemRenderFlags,
    bounds: &mut Vec<RenderedSlotBound>,
) {
    let r = scene.plot_rect_pt;
    let mut stacks = StackAccum::default();
    let default_val_ext = if flags.is_horizontal { r.x } else { r.bottom() };
    for item in items {
        if matches!(item.gdo, GraphicalDataObject::BeforeAfterLines { .. }) {
            continue;
        }
        let target_val = if !flags.is_horizontal && item.bind_to_right_y2 { axes.y2.unwrap_or(axes.y) } else { axes.y };
        let val_ext = render_single_item_oriented(scene, override_idx, item, axes.x, target_val, &mut stacks, flags);
        if let Some((_, cat_pt)) = axes.x.map_value(item.x_pos) {
            bounds.push(RenderedSlotBound {
                group_key: item.group_key,
                label: item.match_label.clone(),
                alt_label: item.alt_label.clone(),
                row_label: item.row_label.clone(),
                col_label: item.col_label.clone(),
                cat_pt,
                val_ext_pt: val_ext.unwrap_or(default_val_ext),
            });
        }
    }
}

pub(crate) fn compile_column_or_grouped_graph_with_typography(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let primary_opt = resolve_data_sheet(doc, &graph.spec.primary_source_sheet_id);
    if primary_opt.is_none() {
        scene
            .warnings
            .push(ChartWarning::new("missing_source_sheet", format!("primary data sheet '{}' not found", graph.spec.primary_source_sheet_id)));
    }
    let is_horizontal = matches!(graph.spec.orientation, CartesianOrientation::Horizontal);

    let has_y2 = graph.spec.y2_axis.is_some()
        || graph.spec.series.iter().any(|s| s.bind_to_right_y2)
        || matches!(graph.spec.frame_preset, curvebook_doc::FramePreset::DualYSecondaryRight);
    let mut tick_positions: Vec<(f64, String)> = Vec::new();
    let mut items = primary_opt.map(|primary| extract_items(graph, primary, &mut tick_positions, &mut scene.warnings)).unwrap_or_default();

    let draw_brackets =
        matches!(graph.spec.pairwise_display_mode, PairwiseDisplayMode::BracketsOnly | PairwiseDisplayMode::BracketsAndCompactLetterDisplay);
    let active_bracket_est = if draw_brackets { count_active_brackets(graph, doc, &items) } else { 0 };
    let slot_metas: Vec<CldSlotMeta<'_>> = items
        .iter()
        .map(|it| CldSlotMeta {
            group_key: it.group_key,
            match_label: it.match_label.as_str(),
            alt_label: it.alt_label.as_str(),
            row_label: it.row_label.as_deref(),
            col_label: it.col_label.as_str(),
            summary_value: item_summary_value(it),
            x_pos: it.x_pos,
        })
        .collect();
    let resolved_cld = resolve_cld_overlay(graph, doc, &slot_metas, &mut scene.warnings);
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let top_extra_pt = if is_horizontal {
        0.0
    } else {
        bracket_top_margin_pt(active_bracket_est, legacy_v1, scene.height_pt)
            + if resolved_cld.is_some() { cld_reserved_top_margin_pt(&graph.spec) } else { 0.0 }
    };
    let legend_items = primary_opt.map(|primary| build_legend_items(graph, primary)).unwrap_or_default();
    let info_id = primary_info_sheet_id(doc, &graph.spec.primary_source_sheet_id);
    let legend_reserve = crate::scales::auto_legend_reserve(
        &graph.spec.legend,
        legend_items.iter().map(|it| it.label.as_str()),
        doc,
        info_id,
        crate::scales::LegendReserveCanvas { canvas_w_pt: scene.width_pt, canvas_h_pt: scene.height_pt, has_y2 },
        typography,
    );

    let applied_extra_right = if is_horizontal {
        configure_horizontal_plot_rect(
            graph,
            doc,
            scene,
            HorizontalPlotLayout { has_y2, legend_reserve, tick_positions: &tick_positions, active_bracket_est, has_cld: resolved_cld.is_some() },
            typography,
        )
    } else {
        0.0
    };

    let Some(primary) = primary_opt else {
        if !is_horizontal {
            configure_plot_rect_for_y_ticks(
                graph,
                Some(doc),
                scene,
                &YTickMarginLayout { has_y2, top_bracket_extra_pt: top_extra_pt, legend_reserve, ..Default::default() },
                typography,
            );
        }
        render_empty_axes(graph, doc, scene, has_y2, typography);
        return Ok(());
    };

    if is_horizontal && items.iter().any(|it| it.bind_to_right_y2) {
        scene.warnings.push(ChartWarning::new(
            "horizontal_y2_unsupported",
            "right Y2 series binding is not supported in horizontal orientation; plotted against horizontal value axis",
        ));
    }

    let (cat_vals, mut val_vals, y2_vals) = collect_domain_values(graph, &mut items, &tick_positions, &mut scene.warnings);
    if is_horizontal {
        val_vals.extend(y2_vals.iter().copied());
    }
    if matches!(graph.spec.grouped_arrangement, GroupedArrangement::Superimposed) {
        prepare_superimposed_items(&mut items);
    }

    let include_zero = items.iter().any(|it| matches!(it.gdo, GraphicalDataObject::BarWithReplicates { .. }));
    let headroom = if is_horizontal {
        if active_bracket_est > 0 || resolved_cld.is_some() { 0.14 } else { 0.05 }
    } else {
        bracket_headroom_fraction(active_bracket_est, resolved_cld.is_some(), legacy_v1)
    };
    if !is_horizontal {
        configure_vertical_plot_rect(
            graph,
            doc,
            scene,
            VerticalPlotLayout { has_y2, top_extra_pt, legend_reserve, tick_positions: &tick_positions, val_vals: &val_vals, include_zero, headroom },
            typography,
        );
    }
    let r = scene.plot_rect_pt;
    let (x_axis, y_axis, y2_axis) = build_oriented_axes(
        graph,
        r,
        &OrientedAxisDomains { is_horizontal, has_y2, cat_vals: &cat_vals, val_vals: &val_vals, y2_vals: &y2_vals, include_zero, headroom },
    );

    let cat_ticks_opt = (!tick_positions.is_empty()).then_some(tick_positions.as_slice());
    render_cartesian_chrome_full(
        scene,
        graph,
        doc,
        &ChromeAxes {
            x: &x_axis,
            y: &y_axis,
            y2: y2_axis.as_ref(),
            cat_x: if is_horizontal { None } else { cat_ticks_opt },
            cat_y: if is_horizontal { cat_ticks_opt } else { None },
        },
        typography,
    );

    let (cat_axis, val_axis) = if is_horizontal { (&y_axis, &x_axis) } else { (&x_axis, &y_axis) };
    let override_idx = crate::PointOverrideIndex::new(&graph.spec);
    let mut bounds: Vec<RenderedSlotBound> = Vec::with_capacity(items.len());
    let connector_axes = ConnectorAxes { x: cat_axis, y: val_axis, y2: if is_horizontal { None } else { y2_axis.as_ref() } };
    render_before_after_connectors_oriented(scene, &override_idx, primary, &items, connector_axes, &mut bounds, is_horizontal);

    let item_legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    render_non_connector_items(
        scene,
        &override_idx,
        &mut items,
        ConnectorAxes { x: cat_axis, y: val_axis, y2: y2_axis.as_ref() },
        ItemRenderFlags { is_horizontal, legacy_v1: item_legacy_v1 },
        &mut bounds,
    );

    if crate::should_draw_excluded_points(&graph.spec) {
        emit_excluded_category_points(
            scene,
            &items,
            ConnectorAxes { x: cat_axis, y: val_axis, y2: y2_axis.as_ref() },
            is_horizontal,
            style.marker_diameter_pt,
        );
    }

    if let Some(cld) = &resolved_cld {
        render_cld_labels_oriented(scene, graph, cld, &mut bounds, is_horizontal, typography);
    }
    if draw_brackets {
        render_pairwise_brackets_oriented(scene, graph, doc, &bounds, is_horizontal, typography);
    }
    let _ = render_legend_and_annotations_with_offset(scene, graph, doc, &legend_items, applied_extra_right, typography)?;
    Ok(())
}

fn render_empty_axes(graph: &GraphSheet, doc: &ProjectDocument, scene: &mut ChartScene, has_y2: bool, typography: &curvebook_text::ExportTypography) {
    let r = scene.plot_rect_pt;
    let x_axis = SegmentedAxis::build(&graph.spec.x_axis, crate::scales::AxisOrientation::Horizontal, r.x, r.right(), &[0.0, 1.0], false, 0.0);
    let y_axis = SegmentedAxis::build(&graph.spec.y_axis, crate::scales::AxisOrientation::Vertical, r.bottom(), r.y, &[0.0, 1.0], false, 0.0);
    let y2_axis = if has_y2 {
        let y2_spec = graph.spec.y2_axis.clone().unwrap_or_else(|| curvebook_doc::AxisSpec::linear("Y2"));
        Some(SegmentedAxis::build(&y2_spec, crate::scales::AxisOrientation::Vertical, r.bottom(), r.y, &[0.0, 1.0], false, 0.0))
    } else {
        None
    };
    render_cartesian_chrome_full(
        scene,
        graph,
        doc,
        &ChromeAxes { x: &x_axis, y: &y_axis, y2: y2_axis.as_ref(), cat_x: None, cat_y: None },
        typography,
    );
}

fn item_z_footprint(item: &CategorySlotItem) -> (f64, f64) {
    let val_extent = match &item.payload {
        ExtractedKind::PreSummarized { center, upper, .. } => center.abs().max(upper.abs()),
        ExtractedKind::Raw(obs) => {
            let summary = gdo_summary_measure(&item.gdo);
            if matches!(summary, SummaryMeasure::Mean) {
                let mut sum = 0.0;
                let mut count = 0_usize;
                for o in obs {
                    if o.value.is_finite() {
                        sum += o.value;
                        count += 1;
                    }
                }
                if count > 0 { (sum / (count as f64)).abs() } else { 0.0 }
            } else {
                let mut tmp_warnings = Vec::new();
                let vals = raw_values(obs);
                compute_central_tendency(&vals, summary, &mut tmp_warnings).map_or(0.0, f64::abs)
            }
        }
    };
    let marker_size = match &item.gdo {
        GraphicalDataObject::AlignedDotPlot { marker, .. } => marker.size_pt,
        GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } | GraphicalDataObject::BeforeAfterLines { marker: Some(m), .. } => m.size_pt,
        _ => 0.0,
    };
    if matches!(item.gdo, GraphicalDataObject::AlignedDotPlot { .. } | GraphicalDataObject::ScatterAndLine { .. }) {
        (marker_size, val_extent)
    } else {
        (val_extent, marker_size)
    }
}

/// Precompute item footprints once in $O(S)$, z-sort in $O(S \log S)$, and narrow co-located
/// superimposed bars in $O(S \log S)$ instead of scanning prior slots quadratically (`GAP-02-07`).
fn prepare_superimposed_items(items: &mut Vec<CategorySlotItem>) {
    if items.len() <= 1 {
        return;
    }
    let mut tagged: Vec<((f64, f64), CategorySlotItem)> = std::mem::take(items).into_iter().map(|it| (item_z_footprint(&it), it)).collect();
    tagged.sort_by(|(za, a), (zb, b)| zb.0.total_cmp(&za.0).then_with(|| zb.1.total_cmp(&za.1)).then_with(|| a.group_key.cmp(&b.group_key)));
    *items = tagged.into_iter().map(|(_, it)| it).collect();

    let mut x_order: Vec<(f64, usize)> = items.iter().enumerate().filter_map(|(pos, it)| it.x_pos.is_finite().then_some((it.x_pos, pos))).collect();
    x_order.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut start = 0_usize;
    while let Some(&(anchor_x, _)) = x_order.get(start) {
        let mut end = start + 1;
        while x_order.get(end).is_some_and(|&(x, _)| (x - anchor_x).abs() < 1e-6) {
            end += 1;
        }
        if end - start > 1
            && let Some(cluster) = x_order.get_mut(start..end)
        {
            if cluster.windows(2).any(|w| matches!(w, [a, b] if a.1 > b.1)) {
                cluster.sort_unstable_by_key(|&(_, pos)| pos);
            }
            for (rank_at_x, &(_, pos)) in cluster.iter().enumerate().skip(1) {
                if let Some(item) = items.get_mut(pos)
                    && matches!(item.gdo, GraphicalDataObject::BarWithReplicates { .. } | GraphicalDataObject::FloatingBar { .. })
                {
                    let narrow = (1.0 - 0.12 * (rank_at_x as f64).min(4.0)).max(0.35);
                    item.slot_width_data *= narrow;
                    if let Some(ref mut w_pt) = item.bar_width_override_pt {
                        *w_pt *= narrow;
                    }
                }
            }
        }
        start = end;
    }
}

struct ResolvedSeriesStyle {
    gdo: GraphicalDataObject,
    y_error_bars: Option<ErrorBarSpec>,
    default_color: Rgba8,
    bind_to_right_y2: bool,
    bar_width_override_pt: Option<f64>,
}

fn sanitize_bar_width_override(width_pt: Option<f64>) -> Option<f64> {
    width_pt.filter(|v| v.is_finite() && *v > 0.0)
}

fn resolve_series_style(graph: &GraphSheet, col_idx: usize) -> ResolvedSeriesStyle {
    let palette_color = graph.spec.palette.color_at(col_idx);
    if let Some(s) = graph.spec.series.iter().find(|s| s.data_set_index == col_idx) {
        return ResolvedSeriesStyle {
            gdo: s.gdo.clone(),
            y_error_bars: s.y_error_bars,
            default_color: palette_color,
            bind_to_right_y2: s.bind_to_right_y2,
            bar_width_override_pt: sanitize_bar_width_override(s.bar_width_override_pt),
        };
    }
    if let Some(first) = graph.spec.series.first() {
        let mut gdo = first.gdo.clone();
        if graph.spec.series.len() == 1 {
            tint_gdo(&mut gdo, palette_color);
        }
        return ResolvedSeriesStyle {
            gdo,
            y_error_bars: first.y_error_bars,
            default_color: palette_color,
            bind_to_right_y2: first.bind_to_right_y2,
            bar_width_override_pt: sanitize_bar_width_override(first.bar_width_override_pt),
        };
    }
    let gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Mean,
        fill_color: palette_color.with_alpha(210),
        border_color: Rgba8::BLACK,
        border_width_pt: 1.0,
        replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
    };
    ResolvedSeriesStyle {
        gdo,
        y_error_bars: Some(ErrorBarSpec::default()),
        default_color: palette_color,
        bind_to_right_y2: false,
        bar_width_override_pt: None,
    }
}

fn tint_gdo(gdo: &mut GraphicalDataObject, swatch: Rgba8) {
    match gdo {
        GraphicalDataObject::BarWithReplicates { fill_color, .. } | GraphicalDataObject::FloatingBar { fill_color, .. } => {
            *fill_color = swatch.with_alpha(fill_color.a);
        }
        GraphicalDataObject::AlignedDotPlot { marker, .. } => {
            marker.fill_color = swatch;
            marker.stroke_color = swatch;
        }
        GraphicalDataObject::BoxAndWhisker { fill_color, .. } | GraphicalDataObject::Violin { fill_color, .. } => {
            *fill_color = swatch.with_alpha(fill_color.a);
        }
        GraphicalDataObject::BeforeAfterLines { marker, line_color, .. } => {
            *line_color = swatch;
            if let Some(m) = marker {
                m.fill_color = swatch;
                m.stroke_color = swatch;
            }
        }
        _ => {}
    }
}

fn extract_items(
    graph: &GraphSheet,
    sheet: &curvebook_doc::DataSheet,
    tick_positions: &mut Vec<(f64, String)>,
    warnings: &mut Vec<ChartWarning>,
) -> Vec<CategorySlotItem> {
    match &sheet.archetype {
        TableArchetype::Column(col) => extract_column_items(graph, &sheet.id, col, tick_positions, warnings),
        TableArchetype::Nested(nested) => extract_nested_items(graph, &sheet.id, nested, tick_positions, warnings),
        TableArchetype::Grouped(grouped) => extract_grouped_items(graph, &sheet.id, grouped, tick_positions, warnings),
        _ => {
            warnings.push(ChartWarning::new("incompatible_table_archetype", "sheet archetype is not a Column, Grouped, or Nested table"));
            Vec::new()
        }
    }
}

fn effective_presum_err_spec<'a>(
    gdo: &GraphicalDataObject,
    y_error_bars: &'a Option<ErrorBarSpec>,
    scratch: &'a mut Option<ErrorBarSpec>,
) -> Option<&'a ErrorBarSpec> {
    if let Some(eb) = y_error_bars {
        return Some(eb);
    }
    if matches!(gdo, GraphicalDataObject::BoxAndWhisker { .. } | GraphicalDataObject::Violin { .. } | GraphicalDataObject::FloatingBar { .. }) {
        *scratch = Some(ErrorBarSpec { metric: ErrorBarMetric::ExplicitSubcolumns, ..ErrorBarSpec::default() });
        return scratch.as_ref();
    }
    None
}

fn category_axis(graph: &GraphSheet) -> &AxisSpec {
    if matches!(graph.spec.orientation, CartesianOrientation::Horizontal) { &graph.spec.y_axis } else { &graph.spec.x_axis }
}

fn extract_column_items(
    graph: &GraphSheet,
    sheet_id: &SheetId,
    table: &ColumnTable,
    tick_positions: &mut Vec<(f64, String)>,
    warnings: &mut Vec<ChartWarning>,
) -> Vec<CategorySlotItem> {
    let mut items = Vec::with_capacity(table.data_sets.len());
    let cat_axis = category_axis(graph);
    for (c, ds) in table.data_sets.iter().enumerate() {
        let style = resolve_series_style(graph, c);
        let x_pos = (c as f64) + 0.5;
        let label = match cat_axis.tick_format {
            TickLabelFormat::Categorical(CategoricalTickSource::RowNumbers) => format!("{}", c + 1),
            _ => ds.title.clone(),
        };
        tick_positions.push((x_pos, label.clone()));

        let mut excluded_values = Vec::new();
        let payload = if table.subcolumn_mode.is_pre_summarized() {
            if let Some(val) = ds.cells.first().and_then(|s| s.first()).and_then(curvebook_doc::Cell::excluded_number_value) {
                excluded_values.push(val);
            }
            let mut scratch = None;
            let eff_err = effective_presum_err_spec(&style.gdo, &style.y_error_bars, &mut scratch);
            extract_column_presummarized(sheet_id, c, table, gdo_summary_measure(&style.gdo), eff_err, warnings)
        } else {
            let mut obs = Vec::new();
            for (row, subcells) in ds.cells.iter().enumerate() {
                for (subcol, cell) in subcells.iter().enumerate() {
                    if let Some(value) = cell.active_number() {
                        obs.push(RawObs { value, source: SourceCellId { sheet_id: sheet_id.clone(), row, col: c, subcol } });
                    } else if let Some(value) = cell.excluded_number_value() {
                        excluded_values.push(value);
                    }
                }
            }
            ExtractedKind::Raw(obs)
        };

        items.push(CategorySlotItem {
            group_key: c,
            col_index: c,
            override_series_index: crate::override_series_index_for_col(&graph.spec, &graph.spec.primary_source_sheet_id, c),
            row_index: None,
            match_label: ds.title.clone(),
            alt_label: label,
            row_label: None,
            col_label: ds.title.clone(),
            x_pos,
            slot_width_data: 0.68,
            bar_width_override_pt: style.bar_width_override_pt,
            gdo: style.gdo,
            y_error_bars: style.y_error_bars,
            default_color: style.default_color,
            bind_to_right_y2: style.bind_to_right_y2,
            payload,
            excluded_values,
            stack_group: None,
            cached_unclipped_kde: None,
        });
    }
    items
}

fn extract_column_presummarized(
    sheet_id: &SheetId,
    col: usize,
    table: &ColumnTable,
    summary: SummaryMeasure,
    err_spec: Option<&ErrorBarSpec>,
    warnings: &mut Vec<ChartWarning>,
) -> ExtractedKind {
    let Some(ds) = table.data_sets.get(col) else {
        return ExtractedKind::Raw(Vec::new());
    };
    let mode = table.subcolumn_mode;
    if mode.supports_parametric_moments() {
        let mut points = Vec::new();
        let mut first_row = None;
        for row in 0..ds.cells.len() {
            match table.summarized_point(row, col) {
                Ok(Some(pt)) => {
                    first_row.get_or_insert(row);
                    points.push(pt);
                }
                Ok(None) => {}
                Err(err) => {
                    warnings.push(ChartWarning::new("invalid_pre_summarized_point", err.to_string()));
                }
            }
        }
        let (Some(row0), Ok(pooled)) = (first_row, summarize_pre_summarized_points(&ds.title, &points, ConfidenceLevel::DEFAULT_95)) else {
            return ExtractedKind::Raw(Vec::new());
        };
        if !pooled.mean.is_finite() {
            return ExtractedKind::Raw(Vec::new());
        }
        if matches!(summary, SummaryMeasure::Median | SummaryMeasure::GeometricMean)
            && !warnings.iter().any(|w| w.code == "incompatible_presummarized_summary")
        {
            warnings.push(ChartWarning::new(
                "incompatible_presummarized_summary",
                format!("pre-summarized parametric ({mode:?}) table encodes arithmetic Mean; plotting Mean instead of {summary:?}"),
            ));
        }
        let center = pooled.mean;
        let (lower, upper) = if let Some(eb) = err_spec {
            match eb.metric {
                ErrorBarMetric::Sd => {
                    let sd = pooled.sd.unwrap_or(match points.as_slice() {
                        [only] => only.sd,
                        _ => 0.0,
                    });
                    (center - sd, center + sd)
                }
                ErrorBarMetric::Sem => {
                    let sem = pooled.sem.unwrap_or_else(|| match points.as_slice() {
                        [only] => only.sd / only.n.sqrt(),
                        _ => 0.0,
                    });
                    (center - sem, center + sem)
                }
                ErrorBarMetric::ConfidenceInterval95 => {
                    if let Some((lo, hi)) = pooled.mean_ci {
                        (lo, hi)
                    } else {
                        warnings.push(ChartWarning::new(
                            "insufficient_sample_size_for_ci",
                            format!("95% CI requires N >= 2 (got N = {}); error bar omitted", pooled.total_n),
                        ));
                        (center, center)
                    }
                }
                ErrorBarMetric::InterquartileRange | ErrorBarMetric::Range => {
                    if !warnings.iter().any(|w| w.code == "incompatible_summary_error_bar") {
                        warnings.push(ChartWarning::new(
                            "incompatible_summary_error_bar",
                            format!("{:?} cannot be derived from pre-summarized parametric ({mode:?}) data; error bar omitted", eb.metric),
                        ));
                    }
                    (center, center)
                }
                ErrorBarMetric::ExplicitSubcolumns => {
                    if points.len() == 1
                        && let Some(b) = ds.cells.get(row0).and_then(|subs| mode.explicit_bounds(subs))
                    {
                        (b.lower, b.upper)
                    } else {
                        let spread = match mode {
                            SubcolumnMode::MeanSemN => pooled.sem.or(pooled.sd).unwrap_or(0.0),
                            _ => pooled.sd.unwrap_or(0.0),
                        };
                        (center - spread, center + spread)
                    }
                }
            }
        } else {
            (center, center)
        };
        if !lower.is_finite() || !upper.is_finite() {
            return ExtractedKind::Raw(Vec::new());
        }
        return ExtractedKind::PreSummarized {
            mode,
            center,
            lower,
            upper,
            source: SourceCellId { sheet_id: sheet_id.clone(), row: row0, col, subcol: 0 },
        };
    }

    let mut first_plottable = None;
    let mut populated_rows = 0_usize;
    for (row, subcells) in ds.cells.iter().enumerate() {
        if subcells.first().and_then(curvebook_doc::Cell::active_number).is_none() {
            continue;
        }
        populated_rows += 1;
        if first_plottable.is_none()
            && let Some((center, lower, upper)) = summarize_subcells(mode, subcells, SummaryMeasure::Mean, err_spec, warnings)
        {
            first_plottable = Some(ExtractedKind::PreSummarized {
                mode,
                center,
                lower,
                upper,
                source: SourceCellId { sheet_id: sheet_id.clone(), row, col, subcol: 0 },
            });
        }
    }
    if populated_rows > 1 {
        warnings.push(ChartWarning::new(
            "multiple_unpoolable_summary_rows",
            format!(
                "column `{}` has {populated_rows} pre-summarized {mode:?} rows without sample size N; plotted first active summary row only",
                ds.title
            ),
        ));
    }
    first_plottable.unwrap_or_else(|| ExtractedKind::Raw(Vec::new()))
}

/// Minimum number of experimental (biological) units required to draw a unit-level
/// box-and-whisker or violin distribution on a nested table (`R24.8`, `SP2.3`, `SP3.6`).
const NESTED_DISTRIBUTION_MIN_UNITS: usize = 5;

const fn is_inferential_error_bar(metric: ErrorBarMetric) -> bool {
    matches!(metric, ErrorBarMetric::Sem | ErrorBarMetric::ConfidenceInterval95)
}

const fn error_bar_metric_label(metric: ErrorBarMetric) -> &'static str {
    match metric {
        ErrorBarMetric::Sd => "SD",
        ErrorBarMetric::Sem => "SEM",
        ErrorBarMetric::ConfidenceInterval95 => "95% CI",
        ErrorBarMetric::InterquartileRange => "IQR",
        ErrorBarMetric::Range => "Range",
        ErrorBarMetric::ExplicitSubcolumns => "Explicit",
    }
}

fn nested_unit_points_fallback_gdo(fill_color: Rgba8, stroke_color: Rgba8) -> GraphicalDataObject {
    GraphicalDataObject::AlignedDotPlot {
        summary: SummaryMeasure::Median,
        marker: MarkerStyle { fill_color, stroke_color, ..MarkerStyle::default() },
        show_crossbar: false,
    }
}

fn extract_nested_group_unit_means(sheet_id: &SheetId, g_idx: usize, group: &NestedGroupColumn) -> Vec<RawObs> {
    let mut unit_means = Vec::new();
    for b in 0..group.biological_unit_count() {
        let mut unit_vals = Vec::new();
        let mut first_row: Option<usize> = None;
        for (r, row_cells) in group.cells.iter().enumerate() {
            if let Some(v) = row_cells.get(b).and_then(curvebook_doc::Cell::active_number) {
                first_row.get_or_insert(r);
                unit_vals.push(v);
            }
        }
        if !unit_vals.is_empty()
            && let Ok(m) = SummaryMoments::from_slice(&unit_vals)
        {
            unit_means.push(RawObs {
                value: m.mean,
                source: SourceCellId { sheet_id: sheet_id.clone(), row: first_row.unwrap_or(0), col: g_idx, subcol: b },
            });
        }
    }
    unit_means
}

fn extract_nested_items(
    graph: &GraphSheet,
    sheet_id: &SheetId,
    table: &NestedTable,
    tick_positions: &mut Vec<(f64, String)>,
    warnings: &mut Vec<ChartWarning>,
) -> Vec<CategorySlotItem> {
    let mut items = Vec::with_capacity(table.groups.len());
    let cat_axis = category_axis(graph);
    let mut has_distribution_series = false;
    let mut low_n_dist_groups: Vec<String> = Vec::new();

    for (g_idx, group) in table.groups.iter().enumerate() {
        let style = resolve_series_style(graph, g_idx);
        let x_pos = (g_idx as f64) + 0.5;
        let label = match cat_axis.tick_format {
            TickLabelFormat::Categorical(CategoricalTickSource::RowNumbers) => format!("{}", g_idx + 1),
            _ => group.title.clone(),
        };
        tick_positions.push((x_pos, label.clone()));

        // Always summarize nested tables at the experimental-unit mean level (`R24.8`, `SP3.6`, `SPA6`).
        let unit_means = extract_nested_group_unit_means(sheet_id, g_idx, group);
        let n_units = unit_means.len();

        let mut gdo = style.gdo;
        let mut y_error_bars = style.y_error_bars;

        if n_units == 1 {
            if let Some(eb) = y_error_bars
                && is_inferential_error_bar(eb.metric)
            {
                y_error_bars = None;
                warnings.push(ChartWarning::new(
                    "nested_single_unit_no_inferential_bar",
                    format!(
                        "group '{}' has n = 1 experimental unit; inferential error bar ({}) omitted rather than computed from technical replicates",
                        group.title,
                        error_bar_metric_label(eb.metric),
                    ),
                ));
            } else {
                y_error_bars = None;
                warnings.push(ChartWarning::new(
                    "nested_single_unit",
                    format!(
                        "group '{}' has n = 1 experimental unit; summary reflects a single biological unit rather than between-unit variability",
                        group.title,
                    ),
                ));
            }
        }

        if let GraphicalDataObject::BoxAndWhisker { fill_color, stroke_color, .. } | GraphicalDataObject::Violin { fill_color, stroke_color, .. } =
            gdo
        {
            has_distribution_series = true;
            if n_units < NESTED_DISTRIBUTION_MIN_UNITS {
                gdo = nested_unit_points_fallback_gdo(fill_color, stroke_color);
                y_error_bars = None;
                low_n_dist_groups.push(format!("'{}' (n = {n_units})", group.title));
            }
        }

        let mut excluded_values = Vec::new();
        for row_cells in &group.cells {
            for cell in row_cells {
                if let Some(value) = cell.excluded_number_value() {
                    excluded_values.push(value);
                }
            }
        }
        items.push(CategorySlotItem {
            group_key: g_idx,
            col_index: g_idx,
            override_series_index: crate::override_series_index_for_col(&graph.spec, &graph.spec.primary_source_sheet_id, g_idx),
            row_index: None,
            match_label: group.title.clone(),
            alt_label: label,
            row_label: None,
            col_label: group.title.clone(),
            x_pos,
            slot_width_data: 0.68,
            bar_width_override_pt: style.bar_width_override_pt,
            gdo,
            y_error_bars,
            default_color: style.default_color,
            bind_to_right_y2: style.bind_to_right_y2,
            payload: ExtractedKind::Raw(unit_means),
            excluded_values,
            stack_group: None,
            cached_unclipped_kde: None,
        });
    }

    if has_distribution_series {
        let message = if low_n_dist_groups.is_empty() {
            String::from(
                "nested box/violin graph summarizes experimental-unit means across all groups (each observation is one biological unit mean)",
            )
        } else {
            format!(
                "nested box/violin graph summarizes experimental-unit means across all groups (never mixing technical replicates); groups below n = {NESTED_DISTRIBUTION_MIN_UNITS} experimental units ({}) are shown as raw unit-mean points. Use a SuperPlot view to inspect technical-replicate spread alongside unit means.",
                low_n_dist_groups.join(", "),
            )
        };
        warnings.push(ChartWarning::new("nested_summary_level", message));
    }

    items
}

fn grouped_row_tick_label(table: &GroupedTable, cat_axis: &AxisSpec, r: usize) -> String {
    match cat_axis.tick_format {
        TickLabelFormat::Categorical(CategoricalTickSource::RowNumbers) => format!("{}", r + 1),
        _ => row_display_label(&table.row_titles, r),
    }
}

fn extract_grouped_items(
    graph: &GraphSheet,
    sheet_id: &SheetId,
    table: &GroupedTable,
    tick_positions: &mut Vec<(f64, String)>,
    warnings: &mut Vec<ChartWarning>,
) -> Vec<CategorySlotItem> {
    let nrows = table.row_count();
    let ncols = table.data_sets.len();
    if nrows == 0 || ncols == 0 {
        return Vec::new();
    }
    let arrangement = graph.spec.grouped_arrangement;
    let numeric_rows = grouped_row_x_positions(table, graph);
    let cat_axis = category_axis(graph);
    let mut items = Vec::with_capacity(nrows * ncols);

    match arrangement {
        GroupedArrangement::Interleaved => {
            for (r, &cx) in numeric_rows.iter().enumerate().take(nrows) {
                let step = if r + 1 < nrows { numeric_rows.get(r + 1).map_or(1.0, |&next_x| (next_x - cx).abs().max(0.5)) } else { 1.0 };
                let dodged = crate::scales::position::dodge_cluster_slots(
                    cx,
                    step,
                    ncols,
                    crate::scales::position::INTERLEAVED_CLUSTER_FILL_RATIO,
                    crate::scales::position::INTERLEAVED_BAR_FILL_RATIO,
                );
                let row_label = grouped_row_tick_label(table, cat_axis, r);
                if matches!(cat_axis.tick_format, TickLabelFormat::Categorical(_)) || table.row_numeric_spacing.is_none() {
                    tick_positions.push((cx, row_label));
                }
                for (c, d) in dodged.into_iter().enumerate() {
                    let slot = GroupedSlotPlacement { r, c, x_pos: d.center, slot_w: d.width, stack_group: None };
                    push_grouped_cell(&mut items, graph, sheet_id, table, slot, warnings);
                }
            }
        }
        GroupedArrangement::Separated => {
            let group_stride = (nrows as f64) + 0.9;
            for c in 0..ncols {
                for r in 0..nrows {
                    let slot_x = (c as f64) * group_stride + (r as f64) + 0.5;
                    let row_label = row_display_label(&table.row_titles, r);
                    let col_title = table.data_sets.get(c).map_or("", |d| d.title.as_str());
                    let label = match cat_axis.tick_format {
                        TickLabelFormat::Categorical(CategoricalTickSource::ColumnTitles) => {
                            if col_title.is_empty() {
                                format!("Col {}", c + 1)
                            } else {
                                col_title.to_owned()
                            }
                        }
                        TickLabelFormat::Categorical(CategoricalTickSource::RowTitles) => row_label,
                        TickLabelFormat::Categorical(CategoricalTickSource::RowNumbers) => format!("{}", r + 1),
                        _ => format!("{col_title}:{row_label}"),
                    };
                    tick_positions.push((slot_x, label));
                    let slot = GroupedSlotPlacement { r, c, x_pos: slot_x, slot_w: 0.72, stack_group: None };
                    push_grouped_cell(&mut items, graph, sheet_id, table, slot, warnings);
                }
            }
        }
        GroupedArrangement::Stacked | GroupedArrangement::Superimposed => {
            let stack_for_row = matches!(arrangement, GroupedArrangement::Stacked);
            for (r, &cx) in numeric_rows.iter().enumerate().take(nrows) {
                let row_label = grouped_row_tick_label(table, cat_axis, r);
                if matches!(cat_axis.tick_format, TickLabelFormat::Categorical(_)) || table.row_numeric_spacing.is_none() {
                    tick_positions.push((cx, row_label));
                }
                for c in 0..ncols {
                    let slot = GroupedSlotPlacement { r, c, x_pos: cx, slot_w: 0.62, stack_group: stack_for_row.then_some(r) };
                    push_grouped_cell(&mut items, graph, sheet_id, table, slot, warnings);
                }
            }
        }
    }
    items
}

fn grouped_row_x_positions(table: &GroupedTable, graph: &GraphSheet) -> Vec<f64> {
    let nrows = table.row_count();
    let cat_axis = if matches!(graph.spec.orientation, CartesianOrientation::Horizontal) { &graph.spec.y_axis } else { &graph.spec.x_axis };
    if !matches!(cat_axis.tick_format, TickLabelFormat::Categorical(_))
        && let Some(spacing) = &table.row_numeric_spacing
    {
        let mut out = Vec::with_capacity(nrows);
        let mut all_valid = spacing.len() == nrows;
        for opt in spacing {
            if let Some(v) = opt
                && v.is_finite()
            {
                out.push(*v);
            } else {
                all_valid = false;
                break;
            }
        }
        if all_valid {
            return out;
        }
    }
    (0..nrows).map(|r| (r as f64) + 0.5).collect()
}

fn row_display_label(titles: &[String], r: usize) -> String {
    titles.get(r).map(|s| s.trim()).filter(|s| !s.is_empty()).map_or_else(|| format!("Row {}", r + 1), str::to_owned)
}

#[derive(Clone, Copy)]
struct GroupedSlotPlacement {
    r: usize,
    c: usize,
    x_pos: f64,
    slot_w: f64,
    stack_group: Option<usize>,
}

fn raw_values(obs: &[RawObs]) -> Vec<f64> {
    obs.iter().map(|o| o.value).collect()
}

fn sorted_finite_obs(obs: &[RawObs]) -> Vec<RawObs> {
    let mut out: Vec<RawObs> = obs.iter().filter(|o| o.value.is_finite()).cloned().collect();
    out.sort_by(|a, b| a.value.total_cmp(&b.value));
    out
}

fn push_grouped_cell(
    out: &mut Vec<CategorySlotItem>,
    graph: &GraphSheet,
    sheet_id: &SheetId,
    table: &GroupedTable,
    slot: GroupedSlotPlacement,
    warnings: &mut Vec<ChartWarning>,
) {
    let r = slot.r;
    let c = slot.c;
    let style = resolve_series_style(graph, c);
    let col_title = table.data_sets.get(c).map_or_else(|| format!("Col {}", c + 1), |d| d.title.clone());
    let row_label = row_display_label(&table.row_titles, r);
    let subcells = table.data_sets.get(c).and_then(|d| d.cells.get(r));
    let mut excluded_values = Vec::new();
    let payload = if table.subcolumn_mode.is_pre_summarized() {
        let cells = subcells.map_or(&[][..], Vec::as_slice);
        if let Some(val) = cells.first().and_then(curvebook_doc::Cell::excluded_number_value) {
            excluded_values.push(val);
        }
        let mut scratch = None;
        let eff_err = effective_presum_err_spec(&style.gdo, &style.y_error_bars, &mut scratch);
        if let Some((center, lower, upper)) = summarize_subcells(table.subcolumn_mode, cells, SummaryMeasure::Mean, eff_err, warnings) {
            ExtractedKind::PreSummarized {
                mode: table.subcolumn_mode,
                center,
                lower,
                upper,
                source: SourceCellId { sheet_id: sheet_id.clone(), row: r, col: c, subcol: 0 },
            }
        } else {
            ExtractedKind::Raw(Vec::new())
        }
    } else {
        let mut obs = Vec::new();
        if let Some(cells) = subcells {
            for (subcol, cell) in cells.iter().enumerate() {
                if let Some(value) = cell.active_number() {
                    obs.push(RawObs { value, source: SourceCellId { sheet_id: sheet_id.clone(), row: r, col: c, subcol } });
                } else if let Some(value) = cell.excluded_number_value() {
                    excluded_values.push(value);
                }
            }
        }
        ExtractedKind::Raw(obs)
    };

    let idx = out.len();
    out.push(CategorySlotItem {
        group_key: idx,
        col_index: c,
        override_series_index: crate::override_series_index_for_col(&graph.spec, &graph.spec.primary_source_sheet_id, c),
        row_index: Some(r),
        match_label: format!("{col_title}:{row_label}"),
        alt_label: col_title.clone(),
        row_label: Some(row_label),
        col_label: col_title,
        x_pos: slot.x_pos,
        slot_width_data: slot.slot_w,
        bar_width_override_pt: style.bar_width_override_pt,
        gdo: style.gdo,
        y_error_bars: style.y_error_bars,
        default_color: style.default_color,
        bind_to_right_y2: style.bind_to_right_y2,
        payload,
        excluded_values,
        stack_group: slot.stack_group,
        cached_unclipped_kde: None,
    });
}

fn collect_domain_values(
    graph: &GraphSheet,
    items: &mut [CategorySlotItem],
    tick_positions: &[(f64, String)],
    warnings: &mut Vec<ChartWarning>,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let mut x_vals = Vec::new();
    let mut y_vals = Vec::new();
    let mut y2_vals = Vec::new();

    for &(tx, _) in tick_positions {
        x_vals.push(tx - 0.5);
        x_vals.push(tx + 0.5);
    }
    let mut stack_pos: Vec<f64> = Vec::new();
    let mut stack_neg: Vec<f64> = Vec::new();

    for it in &mut *items {
        x_vals.push(it.x_pos - 0.6 * it.slot_width_data);
        x_vals.push(it.x_pos + 0.6 * it.slot_width_data);
        let target_y = if it.bind_to_right_y2 { &mut y2_vals } else { &mut y_vals };

        match &it.payload {
            ExtractedKind::PreSummarized { center, lower, upper, .. } => {
                if let Some(sg) = it.stack_group {
                    record_stack_extents(*center, *lower, *upper, sg, &mut stack_pos, &mut stack_neg, target_y);
                } else {
                    target_y.push(*center);
                    if it.y_error_bars.is_some()
                        || matches!(
                            it.gdo,
                            GraphicalDataObject::BoxAndWhisker { .. } | GraphicalDataObject::Violin { .. } | GraphicalDataObject::FloatingBar { .. }
                        )
                    {
                        target_y.push(*lower);
                        target_y.push(*upper);
                    }
                }
            }
            ExtractedKind::Raw(obs) => {
                let vals = raw_values(obs);
                for &v in &vals {
                    target_y.push(v);
                }
                if matches!(it.gdo, GraphicalDataObject::Violin { clip_to_observed_range: false, .. }) {
                    let mut sorted = vals.clone();
                    sorted.sort_by(f64::total_cmp);
                    if let Some(curve) = curvebook_stats::bootstrap::gaussian_kde_profile_sorted(&sorted, KDE_SAMPLES, false, None) {
                        let target_axis = if it.bind_to_right_y2 { graph.spec.y2_axis.as_ref() } else { Some(&graph.spec.y_axis) };
                        let has_log = target_axis.is_some_and(|ax| ax.segments.iter().any(|s| is_log_like(s.scale)));
                        if let Some(&(kde_lo, _)) = curve.points.first()
                            && (!has_log || kde_lo > 0.0)
                        {
                            target_y.push(kde_lo);
                        }
                        if let Some(&(kde_hi, _)) = curve.points.last()
                            && (!has_log || kde_hi > 0.0)
                        {
                            target_y.push(kde_hi);
                        }
                        it.cached_unclipped_kde = Some(curve.points);
                    }
                }
                let summary = gdo_summary_measure(&it.gdo);
                if let Some(center) = compute_central_tendency(&vals, summary, warnings) {
                    let (lo, hi) = if let Some(eb) = &it.y_error_bars {
                        compute_raw_error_bounds(&vals, center, summary, eb.metric, 0.05, warnings)
                    } else {
                        (center, center)
                    };
                    if let Some(sg) = it.stack_group {
                        record_stack_extents(center, lo, hi, sg, &mut stack_pos, &mut stack_neg, target_y);
                    } else {
                        target_y.push(lo);
                        target_y.push(hi);
                    }
                }
            }
        }
    }

    if x_vals.is_empty() && !items.is_empty() {
        x_vals.push(0.0);
        x_vals.push((items.len() as f64).max(1.0));
    }
    let _ = graph;
    (x_vals, y_vals, y2_vals)
}

fn record_stack_extents(center: f64, lo: f64, hi: f64, sg: usize, pos: &mut Vec<f64>, neg: &mut Vec<f64>, target: &mut Vec<f64>) {
    if pos.len() <= sg {
        pos.resize(sg + 1, 0.0);
        neg.resize(sg + 1, 0.0);
    }
    if center >= 0.0 {
        if let Some(p) = pos.get_mut(sg) {
            *p += center;
            target.push(*p);
            target.push(*p + (hi - center).max(0.0));
        }
    } else if let Some(n) = neg.get_mut(sg) {
        *n += center;
        target.push(*n);
        target.push(*n - (center - lo).max(0.0));
    }
}

const fn gdo_summary_measure(gdo: &GraphicalDataObject) -> SummaryMeasure {
    match gdo {
        GraphicalDataObject::BarWithReplicates { summary, .. } | GraphicalDataObject::AlignedDotPlot { summary, .. } => *summary,
        GraphicalDataObject::FloatingBar { summary: Some(s), .. } => *s,
        _ => SummaryMeasure::Mean,
    }
}

fn build_legend_items(graph: &GraphSheet, sheet: &curvebook_doc::DataSheet) -> Vec<crate::scales::LegendEntry> {
    if !matches!(sheet.archetype, TableArchetype::Grouped(_)) && graph.spec.series.len() <= 1 {
        return Vec::new();
    }
    if let TableArchetype::Grouped(g) = &sheet.archetype {
        return g
            .data_sets
            .iter()
            .enumerate()
            .filter_map(|(c, ds)| {
                let series_spec = graph.spec.series.iter().find(|s| s.data_set_index == c);
                if let Some(ss) = series_spec
                    && ((!ss.show_raw_data && ss.regression_overlay.is_none()) || ss.legend_label.as_ref().is_some_and(|l| l.trim().is_empty()))
                {
                    return None;
                }
                let label = series_spec.and_then(|s| s.legend_label.clone()).unwrap_or_else(|| ds.title.clone());
                if label.trim().is_empty() {
                    return None;
                }
                let style = resolve_series_style(graph, c);
                Some(crate::scales::annotations::entry_from_gdo(label, &style.gdo, graph.spec.palette.color_at(c)))
            })
            .collect();
    }
    graph
        .spec
        .series
        .iter()
        .enumerate()
        .filter_map(|(idx, s)| {
            if (!s.show_raw_data && s.regression_overlay.is_none()) || s.legend_label.as_ref().is_some_and(|l| l.trim().is_empty()) {
                return None;
            }
            let label = s
                .legend_label
                .clone()
                .or_else(|| {
                    crate::scales::annotations::data_set_title(&sheet.archetype, s.data_set_index).filter(|t| !t.trim().is_empty()).map(str::to_owned)
                })
                .unwrap_or_else(|| format!("Group {}", idx + 1));
            if label.trim().is_empty() {
                return None;
            }
            Some(crate::scales::annotations::entry_from_gdo(label, &s.gdo, graph.spec.palette.color_at(idx)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        BracketLabelMode, BracketStyle, Cell, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, GraphicalDataObject, GroupedArrangement,
        GroupedTable, PairwiseBracketSpec, PointStyleOverride, ProjectDocument, ReplicateOverlayStyle, SheetId, SubcolumnMode, SummaryMeasure,
        TableArchetype,
    };
    use curvebook_palette::{MarkerShape, Rgba8};

    use crate::{ScenePrimitive, compile_graph};

    #[test]
    fn column_point_overrides_restyle_and_hide_individual_points() {
        let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).expect("column table");
        table.data_sets[0].cells = vec![vec![Cell::number(4.0)], vec![Cell::number(7.0)], vec![Cell::number(11.0)]].into();
        let ds = DataSheet::new(SheetId::new("col_1"), "Samples", TableArchetype::Column(table)).expect("data sheet");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_1"), &ds).expect("graph sheet");
        gs.spec.series[0].gdo = GraphicalDataObject::AlignedDotPlot {
            summary: SummaryMeasure::Mean,
            marker: curvebook_palette::MarkerStyle::default(),
            show_crossbar: false,
        };
        let custom_color = Rgba8::rgb(204, 121, 167);
        gs.spec.point_overrides = vec![
            PointStyleOverride {
                series_index: 0,
                point_index: 1,
                color: Some(custom_color),
                symbol: Some(MarkerShape::Diamond),
                size_pt: Some(9.0),
                ..PointStyleOverride::default()
            },
            PointStyleOverride { series_index: 0, point_index: 2, hidden: true, ..PointStyleOverride::default() },
        ];

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add data");
        doc.add_graph_sheet(gs.clone()).expect("add graph");
        let scene = compile_graph(&gs, &doc).expect("compile graph");

        assert_eq!(scene.plotted_points.len(), 2, "hidden row should not emit plotted point metadata");
        assert!(scene.plotted_points.iter().all(|p| p.source_cell.row != 2));
        let overridden_meta = scene.plotted_points.iter().find(|p| p.source_cell.row == 1).expect("row 1 plotted");
        assert!((overridden_meta.radius_pt - 4.5).abs() < 1e-6);
        assert!(scene.primitives.iter().any(|prim| { matches!(prim, ScenePrimitive::Path { fill: Some(f), .. } if f.color == custom_color) }));
    }

    #[test]
    fn stacked_grouped_guards_intra_stack_brackets_and_clamps_inter_stack_brackets() {
        let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 2).expect("grouped");
        g.row_titles = vec![String::from("Day 1"), String::from("Day 2")];
        g.data_sets[0].title = String::from("Drug A");
        g.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)]].into();
        g.data_sets[1].title = String::from("Drug B");
        g.data_sets[1].cells = vec![vec![Cell::number(15.0)], vec![Cell::number(25.0)]].into();
        let ds = DataSheet::new(SheetId::new("grp_1"), "Grouped", TableArchetype::Grouped(g)).expect("sheet");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_1"), &ds).expect("graph");
        gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
        gs.spec.comparisons = vec![
            // Intra-stack (Day 1 Drug A vs Day 1 Drug B at same X): must be guarded cleanly.
            PairwiseBracketSpec {
                result_sheet_id: SheetId::new("res_missing"),
                group_a: 0,
                group_b: 1,
                style: BracketStyle::Square,
                label_mode: BracketLabelMode::Custom(String::from("intra")),
                hide_if_non_significant: false,
                stroke_width_pt: 1.0,
                font_size_pt: 8.5,
                bracket_step_pt: 14.0,
            },
            // Inter-stack (Day 1 vs Day 2 across distinct X positions): placed cleanly above stack summit inside canvas.
            PairwiseBracketSpec {
                result_sheet_id: SheetId::new("res_missing"),
                group_a: 0,
                group_b: 2,
                style: BracketStyle::Square,
                label_mode: BracketLabelMode::Custom(String::from("p=0.01")),
                hide_if_non_significant: false,
                stroke_width_pt: 1.0,
                font_size_pt: 8.5,
                bracket_step_pt: 14.0,
            },
        ];

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add data");
        doc.add_graph_sheet(gs.clone()).expect("add graph");
        let scene = compile_graph(&gs, &doc).expect("compile stacked");

        assert!(scene.warnings.iter().any(|w| w.code == "stacked_bracket_guarded"));
        assert!(!scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "intra")));
        let inter_label = scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Text(t) if t.rich.plain_text() == "p=0.01" => Some(t.anchor_pt.y),
                _ => None,
            })
            .expect("inter-stack bracket label rendered");
        assert!(inter_label >= 24.0 && inter_label < scene.plot_rect_pt.bottom(), "bracket y={inter_label} out of panel frame");
    }

    #[test]
    fn superimposed_grouped_draws_larger_bars_behind_smaller_bars() {
        let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 1).expect("grouped");
        g.row_titles = vec![String::from("Baseline")];
        // Series 0 is shorter (10.0) than Series 1 (30.0); in Superimposed order Series 1 renders BEFORE Series 0 so Series 0 is in front.
        g.data_sets[0].title = String::from("Short");
        g.data_sets[0].cells = vec![vec![Cell::number(10.0)]].into();
        g.data_sets[1].title = String::from("Tall");
        g.data_sets[1].cells = vec![vec![Cell::number(30.0)]].into();
        let ds = DataSheet::new(SheetId::new("grp_sup"), "Superimposed", TableArchetype::Grouped(g)).expect("sheet");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_sup"), &ds).expect("graph");
        gs.spec.grouped_arrangement = GroupedArrangement::Superimposed;
        gs.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgb(0, 114, 178),
            border_color: Rgba8::rgb(0, 114, 178),
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        };
        gs.spec.series[1].gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgb(213, 94, 0),
            border_color: Rgba8::rgb(213, 94, 0),
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        };

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add data");
        doc.add_graph_sheet(gs.clone()).expect("add graph");
        let scene = compile_graph(&gs, &doc).expect("compile superimposed");

        let bar_colors: Vec<Rgba8> = scene
            .primitives
            .iter()
            .filter_map(|prim| match prim {
                ScenePrimitive::Path { fill: Some(f), clip: Some(_), .. }
                    if f.color == Rgba8::rgb(0, 114, 178) || f.color == Rgba8::rgb(213, 94, 0) =>
                {
                    Some(f.color)
                }
                _ => None,
            })
            .collect();
        assert_eq!(bar_colors.first().copied(), Some(Rgba8::rgb(213, 94, 0)));
        assert_eq!(bar_colors.last().copied(), Some(Rgba8::rgb(0, 114, 178)));
    }

    #[test]
    fn cld_display_modes_avoid_bracket_and_title_collisions_across_bar_and_box() {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, CompactLetterDisplaySpec, OneWayAnovaSpec, PairwiseComparisonRecord, PairwiseDisplayMode, ResultSheet,
            ResultStatus,
        };

        let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).expect("column table");
        table.data_sets[0].title = String::from("Ctrl");
        table.data_sets[1].title = String::from("Mid");
        table.data_sets[2].title = String::from("High");
        for (c, base) in [(0, 10.0), (1, 14.0), (2, 22.0)] {
            table.data_sets[c].cells =
                vec![vec![Cell::number(base - 1.0)], vec![Cell::number(base)], vec![Cell::number(base + 1.0)], vec![Cell::number(base)]].into();
        }
        let ds = DataSheet::new(SheetId::new("col_cld"), "Treatment", TableArchetype::Column(table)).expect("ds");

        let spec = AnalysisSpec::new(SheetId::new("res_anova"), SheetId::new("col_cld"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))
            .expect("spec");
        let mut res = ResultSheet::new(spec).expect("res");
        res.status = ResultStatus::UpToDate;
        res.pairwise_comparisons = vec![
            PairwiseComparisonRecord {
                group_a: 0,
                group_b: 1,
                label_a: String::from("Ctrl"),
                label_b: String::from("Mid"),
                estimate_diff: Some(-4.0),
                raw_p_or_q: 0.14,
                is_fdr_q: false,
                significant: false,
            },
            PairwiseComparisonRecord {
                group_a: 0,
                group_b: 2,
                label_a: String::from("Ctrl"),
                label_b: String::from("High"),
                estimate_diff: Some(-12.0),
                raw_p_or_q: 0.001,
                is_fdr_q: false,
                significant: true,
            },
            PairwiseComparisonRecord {
                group_a: 1,
                group_b: 2,
                label_a: String::from("Mid"),
                label_b: String::from("High"),
                estimate_diff: Some(-8.0),
                raw_p_or_q: 0.12,
                is_fdr_q: false,
                significant: false,
            },
        ];

        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_cld"), &ds).expect("gs");
        gs.spec.title = String::from("CLD Height Title");
        gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res_anova")));
        gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
        gs.spec.comparisons = vec![PairwiseBracketSpec {
            result_sheet_id: SheetId::new("res_anova"),
            group_a: 0,
            group_b: 2,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::Custom(String::from("**sig**")),
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 8.5,
            bracket_step_pt: 14.0,
        }];

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add ds");
        doc.add_result_sheet(res).expect("add res");
        doc.add_graph_sheet(gs.clone()).expect("add gs");

        // 1. CompactLetterDisplayOnly: letters appear (`a` for High, `ab` for Mid, `b` for Ctrl), brackets suppressed.
        let scene_only = compile_graph(&gs, &doc).expect("compile cld only");
        assert!(scene_only.warnings.is_empty(), "unexpected warnings: {:?}", scene_only.warnings);
        let texts: Vec<(f64, f64, String)> = scene_only
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => Some((t.anchor_pt.x, t.anchor_pt.y, t.rich.plain_text())),
                _ => None,
            })
            .collect();
        assert!(!texts.iter().any(|(_, _, s)| s == "sig"), "CompactLetterDisplayOnly must suppress brackets");
        let a_lbl = texts.iter().find(|(_, _, s)| s == "a").expect("label a");
        let ab_lbl = texts.iter().find(|(_, _, s)| s == "ab").expect("label ab");
        let b_lbl = texts.iter().find(|(_, _, s)| s == "b").expect("label b");
        assert!(b_lbl.0 < ab_lbl.0 && ab_lbl.0 < a_lbl.0, "High should sit rightmost as 'a', Ctrl leftmost as 'b'");
        assert!(a_lbl.1 >= 24.0 && ab_lbl.1 >= 24.0 && b_lbl.1 >= 24.0, "CLD letters must sit below title");

        // 2. BracketsAndCompactLetterDisplay: brackets render ABOVE CLD letters with zero overlap.
        let mut gs_both = gs.clone();
        gs_both.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsAndCompactLetterDisplay;
        let scene_both = compile_graph(&gs_both, &doc).expect("compile cld + brackets");
        let cld_top_a = scene_both
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) if matches!(t.rich.plain_text().as_str(), "a" | "ab" | "b") => Some(t.anchor_pt.y - t.font_size_pt),
                _ => None,
            })
            .fold(f64::INFINITY, f64::min);
        let sig_y = scene_both
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Text(t) if t.rich.plain_text() == "sig" => Some(t.anchor_pt.y),
                _ => None,
            })
            .expect("bracket text rendered");
        assert!(sig_y + 3.5 < cld_top_a, "bracket baseline+leg ({sig_y}+3.5) must clear top of CLD labels ({cld_top_a})");
        assert!(sig_y >= 24.0, "bracket text must clear title floor");

        // 3. BoxAndWhisker variant preserves CLD letters cleanly.
        let mut gs_box = gs;
        for s in &mut gs_box.spec.series {
            s.gdo = GraphicalDataObject::BoxAndWhisker {
                whiskers: curvebook_doc::WhiskerMethod::MinToMax,
                fill_color: Rgba8::rgb(86, 180, 233),
                stroke_color: Rgba8::BLACK,
                show_outliers: false,
                show_all_points: false,
            };
        }
        let scene_box = compile_graph(&gs_box, &doc).expect("compile box cld");
        assert!(scene_box.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "ab")));
    }

    #[test]
    fn cld_handles_missing_failed_incompatible_and_stacked_gracefully() {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, CompactLetterDisplaySpec, ErrorCode, OneWayAnovaSpec, PairwiseComparisonRecord, PairwiseDisplayMode,
            ResultSheet, ResultStatus,
        };

        let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 1).expect("grouped");
        g.row_titles = vec![String::from("Day 1")];
        g.data_sets[0].title = String::from("Drug A");
        g.data_sets[0].cells = vec![vec![Cell::number(10.0)]].into();
        g.data_sets[1].title = String::from("Drug B");
        g.data_sets[1].cells = vec![vec![Cell::number(20.0)]].into();
        let ds = DataSheet::new(SheetId::new("grp_cld"), "Grouped", TableArchetype::Grouped(g)).expect("ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_grp"), &ds).expect("gs");
        gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
        gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
        gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res_missing")));

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add ds");
        doc.add_graph_sheet(gs.clone()).expect("add gs");

        let s_missing = compile_graph(&gs, &doc).expect("missing result");
        assert!(s_missing.warnings.iter().any(|w| w.code == "missing_cld_result"));

        let spec_fail = AnalysisSpec::new(SheetId::new("res_fail"), SheetId::new("grp_cld"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))
            .expect("spec_fail");
        let mut res_fail = ResultSheet::new(spec_fail).expect("res_fail");
        res_fail.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("boom") };
        doc.add_result_sheet(res_fail).expect("add failed");
        gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res_fail")));
        let s_failed = compile_graph(&gs, &doc).expect("failed result");
        assert!(s_failed.warnings.iter().any(|w| w.code == "failed_cld_result"));

        // 3 groups missing pair (0,2) -> incomplete matrix (e.g. Dunnett) -> incompatible_cld_result warning.
        let spec_inc = AnalysisSpec::new(SheetId::new("res_inc"), SheetId::new("grp_cld"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))
            .expect("spec_inc");
        let mut res_inc = ResultSheet::new(spec_inc).expect("res_inc");
        res_inc.status = ResultStatus::UpToDate;
        res_inc.pairwise_comparisons = vec![
            PairwiseComparisonRecord {
                group_a: 0,
                group_b: 1,
                label_a: String::from("A"),
                label_b: String::from("B"),
                estimate_diff: Some(-5.0),
                raw_p_or_q: 0.01,
                is_fdr_q: false,
                significant: true,
            },
            PairwiseComparisonRecord {
                group_a: 0,
                group_b: 2,
                label_a: String::from("A"),
                label_b: String::from("C"),
                estimate_diff: Some(-8.0),
                raw_p_or_q: 0.01,
                is_fdr_q: false,
                significant: true,
            },
        ];
        doc.add_result_sheet(res_inc).expect("add incomplete");
        gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res_inc")));
        let s_inc = compile_graph(&gs, &doc).expect("incomplete result");
        assert!(s_inc.warnings.iter().any(|w| w.code == "incompatible_cld_result"));

        // Stacked coinciding X -> stacked_cld_guarded warning.
        let spec_stk = AnalysisSpec::new(SheetId::new("res_stk"), SheetId::new("grp_cld"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))
            .expect("spec_stk");
        let mut res_stk = ResultSheet::new(spec_stk).expect("res_stk");
        res_stk.status = ResultStatus::UpToDate;
        res_stk.pairwise_comparisons = vec![PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: String::from("Drug A:Day 1"),
            label_b: String::from("Drug B:Day 1"),
            estimate_diff: Some(-10.0),
            raw_p_or_q: 0.01,
            is_fdr_q: false,
            significant: true,
        }];
        doc.add_result_sheet(res_stk).expect("add stacked");
        gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res_stk")));
        let s_stk = compile_graph(&gs, &doc).expect("stacked cld");
        assert!(s_stk.warnings.iter().any(|w| w.code == "stacked_cld_guarded"));
    }

    #[test]
    fn column_nested_and_contingency_legends_fall_back_to_data_set_titles() {
        use curvebook_doc::{ContingencyTable, NestedTable};

        // 1. Column graph: actual column titles appear in both build_legend_items and compiled scene,
        // while explicit legend_label overrides and out-of-bounds indices fall back to "Group N".
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2).expect("column table");
        col.data_sets[0].title = String::from("Vehicle");
        col.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(12.0)]].into();
        col.data_sets[1].title = String::from("Drug X");
        col.data_sets[1].cells = vec![vec![Cell::number(18.0)], vec![Cell::number(20.0)]].into();
        col.data_sets[2].title = String::from("Drug Y");
        col.data_sets[2].cells = vec![vec![Cell::number(25.0)], vec![Cell::number(27.0)]].into();
        let col_ds = DataSheet::new(SheetId::new("col_leg"), "Column", TableArchetype::Column(col)).expect("col ds");
        let mut col_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_col_leg"), &col_ds).expect("col gs");
        col_gs.spec.legend.visible = true;
        col_gs.spec.series[0].legend_label = None;
        col_gs.spec.series[1].legend_label = None;
        col_gs.spec.series[2].legend_label = Some(String::from("Custom Override"));

        let col_items = super::build_legend_items(&col_gs, &col_ds);
        let col_labels: Vec<&str> = col_items.iter().map(|it| it.label.as_str()).collect();
        assert_eq!(col_labels, vec!["Vehicle", "Drug X", "Custom Override"]);

        // Out-of-bounds data_set_index falls back to "Group N".
        let mut oob_gs = col_gs.clone();
        oob_gs.spec.series[1].data_set_index = 99;
        let oob_items = super::build_legend_items(&oob_gs, &col_ds);
        assert_eq!(oob_items[1].label, "Group 2");

        // End-to-end compile_graph check: rendered scene contains column titles, not "Group 1"/"Group 2".
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(col_ds).expect("add col ds");
        doc.add_graph_sheet(col_gs.clone()).expect("add col gs");
        let scene = compile_graph(&col_gs, &doc).expect("compile col graph");
        let texts: Vec<String> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "Vehicle"), "expected Vehicle in legend texts: {texts:?}");
        assert!(texts.iter().any(|t| t == "Drug X"), "expected Drug X in legend texts: {texts:?}");
        assert!(texts.iter().any(|t| t == "Custom Override"), "expected Custom Override in legend texts: {texts:?}");
        assert!(!texts.iter().any(|t| t == "Group 1" || t == "Group 2"), "unexpected Group N fallback in scene texts: {texts:?}");

        // 2. Nested graph: falls back to NestedGroupColumn::title.
        let mut nested = NestedTable::new(2, 2, 2).expect("nested table");
        nested.groups[0].title = String::from("Wildtype");
        nested.groups[1].title = String::from("Knockout");
        let nested_ds = DataSheet::new(SheetId::new("nst_leg"), "Nested", TableArchetype::Nested(nested)).expect("nested ds");
        let mut nested_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_nst_leg"), &nested_ds).expect("nested gs");
        for s in &mut nested_gs.spec.series {
            s.legend_label = None;
        }
        let nested_labels: Vec<String> = super::build_legend_items(&nested_gs, &nested_ds).into_iter().map(|it| it.label).collect();
        assert_eq!(nested_labels, vec!["Wildtype", "Knockout"]);

        // 3. Contingency graph: falls back to ContingencyTable data_sets title.
        let mut cont = ContingencyTable::new(2, 2).expect("contingency table");
        cont.data_sets[0].title = String::from("Responder");
        cont.data_sets[1].title = String::from("Non-responder");
        let cont_ds = DataSheet::new(SheetId::new("ctg_leg"), "Contingency", TableArchetype::Contingency(cont)).expect("cont ds");
        let mut cont_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_ctg_leg"), &cont_ds).expect("cont gs");
        for s in &mut cont_gs.spec.series {
            s.legend_label = None;
        }
        let cont_labels: Vec<String> = super::build_legend_items(&cont_gs, &cont_ds).into_iter().map(|it| it.label).collect();
        assert_eq!(cont_labels, vec!["Responder", "Non-responder"]);
    }

    #[test]
    fn column_grouped_and_floating_bars_honor_bar_width_override_vertical_and_horizontal() {
        use curvebook_doc::CartesianOrientation;

        use crate::PathCmd;

        let bar_spans = |scene: &crate::ChartScene, fill_color: Rgba8, is_horizontal: bool| -> Vec<(f64, f64)> {
            scene
                .primitives
                .iter()
                .filter_map(|prim| match prim {
                    ScenePrimitive::Path { path, fill: Some(f), clip: Some(_), .. } if f.color == fill_color => {
                        let coords: Vec<f64> = path
                            .commands
                            .iter()
                            .filter_map(|cmd| match *cmd {
                                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(if is_horizontal { p.y } else { p.x }),
                                _ => None,
                            })
                            .collect();
                        if coords.len() < 4 {
                            return None;
                        }
                        let lo = coords.iter().copied().fold(f64::INFINITY, f64::min);
                        let hi = coords.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                        Some((0.5 * (lo + hi), hi - lo))
                    }
                    _ => None,
                })
                .collect()
        };

        let c0 = Rgba8::rgb(40, 120, 200);
        let c1 = Rgba8::rgb(210, 90, 40);
        let border = Rgba8::rgb(15, 25, 45);

        // 1. Column BarWithReplicates (vertical & horizontal) with replicate beeswarm dots.
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).expect("column table");
        col.data_sets[0].title = String::from("Ctrl");
        col.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(10.0)], vec![Cell::number(10.5)], vec![Cell::number(11.0)]].into();
        col.data_sets[1].title = String::from("Drug");
        col.data_sets[1].cells = vec![vec![Cell::number(20.0)], vec![Cell::number(21.0)], vec![Cell::number(19.0)], vec![Cell::number(22.0)]].into();
        let col_ds = DataSheet::new(SheetId::new("col_bw"), "Column BW", TableArchetype::Column(col)).expect("col ds");
        let mut col_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_col_bw"), &col_ds).expect("col gs");
        for (idx, fill_color) in [(0, c0), (1, c1)] {
            col_gs.spec.series[idx].gdo = GraphicalDataObject::BarWithReplicates {
                summary: SummaryMeasure::Mean,
                fill_color,
                border_color: border,
                border_width_pt: 1.0,
                replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
            };
        }
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(col_ds).expect("add col ds");
        doc.add_graph_sheet(col_gs.clone()).expect("add col gs");

        for (orientation, is_horiz, override_w) in [(CartesianOrientation::Vertical, false, 22.0), (CartesianOrientation::Horizontal, true, 16.0)] {
            let mut auto_gs = col_gs.clone();
            auto_gs.spec.orientation = orientation;
            let auto_scene = compile_graph(&auto_gs, &doc).expect("compile auto col");
            let (auto_c0, auto_w0) = bar_spans(&auto_scene, c0, is_horiz)[0];
            let (_, auto_w1) = bar_spans(&auto_scene, c1, is_horiz)[0];
            assert!(auto_w0 > 4.0 && auto_w1 > 4.0 && (auto_w0 - override_w).abs() > 1.0);

            let mut ov_gs = auto_gs.clone();
            ov_gs.spec.series[0].bar_width_override_pt = Some(override_w);
            let ov_scene = compile_graph(&ov_gs, &doc).expect("compile override col");
            let (ov_c0, ov_w0) = bar_spans(&ov_scene, c0, is_horiz)[0];
            let (_, ov_w1) = bar_spans(&ov_scene, c1, is_horiz)[0];
            assert!((ov_w0 - override_w).abs() < 1e-6, "expected override {override_w}, got {ov_w0} ({orientation:?})");
            assert!((ov_c0 - auto_c0).abs() < 1e-6, "bar must stay centered on slot center ({orientation:?})");
            assert!((ov_w1 - auto_w1).abs() < 1e-6, "unmodified series must fall back to auto width ({orientation:?})");
            for pt in ov_scene.plotted_points.iter().filter(|p| p.source_cell.col == 0) {
                let coord = if is_horiz { pt.center_pt.y } else { pt.center_pt.x };
                assert!(
                    (coord - ov_c0).abs() <= override_w * 0.40 + 1e-6,
                    "replicate dot offset {} exceeded effective bar width half-bound ({orientation:?})",
                    (coord - ov_c0).abs()
                );
            }
        }

        // 2. Grouped Interleaved bars (vertical & horizontal).
        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 2).expect("grouped");
        grp.row_titles = vec![String::from("R1"), String::from("R2")];
        grp.data_sets[0].title = String::from("A");
        grp.data_sets[0].cells = vec![vec![Cell::number(12.0)], vec![Cell::number(18.0)]].into();
        grp.data_sets[1].title = String::from("B");
        grp.data_sets[1].cells = vec![vec![Cell::number(15.0)], vec![Cell::number(22.0)]].into();
        let grp_ds = DataSheet::new(SheetId::new("grp_bw"), "Grouped BW", TableArchetype::Grouped(grp)).expect("grp ds");
        let mut grp_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_grp_bw"), &grp_ds).expect("grp gs");
        grp_gs.spec.grouped_arrangement = GroupedArrangement::Interleaved;
        for (idx, fill_color) in [(0, c0), (1, c1)] {
            grp_gs.spec.series[idx].gdo = GraphicalDataObject::BarWithReplicates {
                summary: SummaryMeasure::Mean,
                fill_color,
                border_color: border,
                border_width_pt: 1.0,
                replicate_overlay: None,
            };
        }
        doc.add_data_sheet(grp_ds).expect("add grp ds");
        doc.add_graph_sheet(grp_gs.clone()).expect("add grp gs");

        for (orientation, is_horiz) in [(CartesianOrientation::Vertical, false), (CartesianOrientation::Horizontal, true)] {
            let mut auto_gs = grp_gs.clone();
            auto_gs.spec.orientation = orientation;
            let auto_scene = compile_graph(&auto_gs, &doc).expect("compile auto grp");
            let auto_s1 = bar_spans(&auto_scene, c1, is_horiz);
            assert_eq!(auto_s1.len(), 2);

            let mut ov_gs = auto_gs;
            ov_gs.spec.series[0].bar_width_override_pt = Some(12.0);
            let ov_scene = compile_graph(&ov_gs, &doc).expect("compile override grp");
            let ov_s0 = bar_spans(&ov_scene, c0, is_horiz);
            let ov_s1 = bar_spans(&ov_scene, c1, is_horiz);
            assert_eq!(ov_s0.len(), 2);
            assert!(ov_s0.iter().all(|&(_, w)| (w - 12.0).abs() < 1e-6), "grouped bars must obey 12.0 pt ({orientation:?})");
            for ((_, a), (_, b)) in auto_s1.iter().zip(ov_s1.iter()) {
                assert!((a - b).abs() < 1e-6, "grouped auto fallback mismatch ({orientation:?})");
            }
        }

        // 3. FloatingBar (vertical & horizontal).
        let mut flt_gs = col_gs;
        for (idx, fill_color) in [(0, c0), (1, c1)] {
            flt_gs.spec.series[idx].gdo =
                GraphicalDataObject::FloatingBar { summary: Some(SummaryMeasure::Mean), fill_color, border_color: border, border_width_pt: 1.0 };
        }
        for (orientation, is_horiz) in [(CartesianOrientation::Vertical, false), (CartesianOrientation::Horizontal, true)] {
            let mut auto_gs = flt_gs.clone();
            auto_gs.spec.orientation = orientation;
            let auto_scene = compile_graph(&auto_gs, &doc).expect("compile auto floating");
            let (_, auto_w1) = bar_spans(&auto_scene, c1, is_horiz)[0];

            let mut ov_gs = auto_gs;
            ov_gs.spec.series[0].bar_width_override_pt = Some(18.0);
            let ov_scene = compile_graph(&ov_gs, &doc).expect("compile override floating");
            let (_, ov_w0) = bar_spans(&ov_scene, c0, is_horiz)[0];
            let (_, ov_w1) = bar_spans(&ov_scene, c1, is_horiz)[0];
            assert!((ov_w0 - 18.0).abs() < 1e-6, "floating bar override must be 18.0 pt ({orientation:?})");
            assert!((ov_w1 - auto_w1).abs() < 1e-6, "floating bar auto fallback mismatch ({orientation:?})");
        }
    }
}
