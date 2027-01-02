//! Column, grouped bar, replicate scatter, box-and-whisker, violin, floating bar,
//! before/after paired lines, and auto-stacked collision-free significance brackets.

mod bracket_geometry;
mod brackets_cld;
pub(crate) mod comparison_family;
mod items;
pub(crate) mod nested;
mod raincloud;
pub(crate) mod summary_bars;

use curvebook_doc::{
    AxisSpec, CartesianOrientation, CategoricalTickSource, ColumnTable, ErrorBarMetric, ErrorBarSpec, GraphSheet, GraphicalDataObject,
    GroupedArrangement, GroupedTable, PairwiseDisplayMode, ProjectDocument, ReplicateOverlayStyle, SheetId, SmallNErrorBars, SubcolumnMode,
    SummaryMeasure, TableArchetype, TickLabelFormat,
};
use curvebook_math::ConfidenceLevel;
use curvebook_palette::{FillPattern, Rgba8};
use curvebook_stats::column::summarize_pre_summarized_points;

use crate::xy::is_log_like;
pub use brackets_cld::is_grouped_cell_comparison;
#[doc(hidden)]
pub use brackets_cld::{
    CldSlotMeta, ResolvedCldLabels, cld_reserved_bottom_margin_pt, cld_reserved_top_margin_pt, render_cld_labels, resolve_cld_overlay,
};
pub use comparison_family::{ComparisonFamilyDisclosure, describe_comparison_family_disclosure, explicit_family_counts};
#[doc(hidden)]
pub use items::{
    BoxWhiskerRenderCfg, HalfViolinSpec, KDE_SAMPLES, ReplicateDotCtx, ViolinRenderCfg, emit_half_violin_polygon, emit_replicate_dots_oriented,
    render_box_whisker_obs, render_violin_obs,
};
pub use nested::{
    infer_nested_replicate_noun, infer_nested_unit_noun, nested_graph_unit_summary, nested_graph_unit_summary_for_sheet, pluralize_nested_noun,
};
#[doc(hidden)]
pub use raincloud::{RaincloudRenderCfg, render_raincloud_obs};
#[doc(hidden)]
pub use summary_bars::{FloatingBarRenderCfg, render_floating_bar_bounds, warn_hidden_summary};

use brackets_cld::{count_active_brackets, item_summary_value, render_cld_labels_oriented, render_pairwise_brackets_oriented};
use items::{ItemRenderFlags, render_before_after_connectors_oriented, render_single_item_oriented};
use nested::{
    extract_nested_items, nested_caption_reserved_bottom_pt, render_nested_subordinate_observations, render_nested_unit_caption,
    split_nested_unit_caption_lines,
};

use crate::scene::{ChartError, ChartScene, ChartWarning, SourceCellId};
use crate::xy::{
    ChromeAxes, SegmentedAxis, YTickMarginLayout, compute_central_tendency, compute_raw_error_bounds, configure_plot_rect_for_y_ticks,
    estimate_categorical_x_margins_pt, estimate_y_preview_span, preview_y_ticks_for_axis, primary_info_sheet_id, render_cartesian_chrome_full,
    render_legend_and_annotations_with_offset, resolve_data_sheet, summarize_subcells,
};

#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct RawObs {
    pub value: f64,
    pub source: SourceCellId,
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
    fill_pattern: FillPattern,
    style_overrides: curvebook_doc::SeriesStyleOverrideFlags,
    violin_show_all_points: bool,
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
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct RenderedSlotBound {
    /// Table cell drawn in this slot of a Grouped graph.
    pub cell: Option<curvebook_doc::ComparedCell>,
    pub group_key: usize,
    pub label: String,
    pub alt_label: String,
    pub row_label: Option<String>,
    pub col_label: String,
    pub cat_pt: f64,
    pub val_ext_pt: f64,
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
    legend_repeats_axis: bool,
    tick_positions: &'a [(f64, String)],
    active_bracket_est: usize,
    has_cld: bool,
    bottom_caption_extra_pt: f64,
}

/// Returns the width taken on the right for comparisons, and `false` when the legend has to go: it
/// only repeats the names beside the axis, and the page is too narrow for both.
fn configure_horizontal_plot_rect(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    layout: HorizontalPlotLayout<'_>,
    typography: &curvebook_text::ExportTypography,
) -> (f64, bool) {
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let mut margins = YTickMarginLayout {
        has_y2: layout.has_y2,
        extra_bottom_pt: cld_reserved_bottom_margin_pt(layout.has_cld) + layout.bottom_caption_extra_pt,
        legend_reserve: layout.legend_reserve,
        y_ticks: layout.tick_positions,
        ..Default::default()
    };
    configure_plot_rect_for_y_ticks(graph, Some(doc), scene, &margins, typography);
    let has_y_title = !graph.spec.y_axis.title.trim().is_empty();
    let name_pt = if legacy_v1 { 8.0 } else { style.tick_pt };
    let max_cat_w_pt = layout
        .tick_positions
        .iter()
        .map(|(_, lbl)| curvebook_text::measure_text_pt_with_typography(&curvebook_text::RichText::plain(lbl), name_pt, typography, None).width_pt)
        .fold(0.0_f64, f64::max);
    let mut legend_fits = true;
    if max_cat_w_pt > 0.0 {
        let min_left = if has_y_title { 28.0 + max_cat_w_pt + 10.0 } else { 14.0 + max_cat_w_pt + 8.0 };
        let max_left_frac = if legacy_v1 { 0.42 } else { 0.65 };
        let max_left = |r: crate::scene::RectPt, canvas_w: f64| (canvas_w * max_left_frac).min((r.right() - 40.0).max(r.x));
        if !legacy_v1
            && layout.legend_repeats_axis
            && matches!(layout.legend_reserve, Some(crate::scales::AutoLegendReserve::RightGutter(_)))
            && min_left > max_left(scene.plot_rect_pt, scene.width_pt)
        {
            legend_fits = false;
            margins.legend_reserve = None;
            configure_plot_rect_for_y_ticks(graph, Some(doc), scene, &margins, typography);
        }
        // A legend below takes height, which the names need to stand one above the other.
        let row_h = scene.plot_rect_pt.height / (layout.tick_positions.len().max(1) as f64);
        if !legacy_v1
            && layout.legend_repeats_axis
            && matches!(layout.legend_reserve, Some(crate::scales::AutoLegendReserve::BottomBand(_)))
            && row_h < name_pt * 1.15
        {
            legend_fits = false;
            margins.legend_reserve = None;
            configure_plot_rect_for_y_ticks(graph, Some(doc), scene, &margins, typography);
        }
        let right = scene.plot_rect_pt.right();
        let new_left = scene.plot_rect_pt.x.max(min_left).min(max_left(scene.plot_rect_pt, scene.width_pt));
        scene.plot_rect_pt.x = new_left;
        scene.plot_rect_pt.width = (right - new_left).max(40.0);
    }
    let extra_right = (if layout.active_bracket_est > 0 { ((layout.active_bracket_est.min(4) as f64) * 18.0).min(72.0) } else { 0.0 })
        + if layout.has_cld { 24.0 } else { 0.0 };
    if extra_right > 0.0 {
        let shrink = extra_right.min((scene.plot_rect_pt.width - 40.0).max(0.0));
        scene.plot_rect_pt.width -= shrink;
        (shrink, legend_fits)
    } else {
        (0.0, legend_fits)
    }
}

struct VerticalPlotLayout<'a> {
    has_y2: bool,
    top_extra_pt: f64,
    bottom_extra_pt: f64,
    legend_reserve: Option<crate::scales::AutoLegendReserve>,
    legend_repeats_axis: bool,
    tick_positions: &'a [(f64, String)],
    cat_vals: &'a [f64],
    val_vals: &'a [f64],
    include_zero: bool,
    headroom: f64,
}

/// Returns `false` when the legend has to go: it only repeats the slanted names under the axis, and
/// the page is too short for both.
fn configure_vertical_plot_rect(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    layout: VerticalPlotLayout<'_>,
    typography: &curvebook_text::ExportTypography,
) -> bool {
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let (y_prev_bot, y_prev_top) = estimate_y_preview_span(graph, scene, layout.top_extra_pt);
    let y_preview_axis = SegmentedAxis::build_with_legacy_v1_mode(
        &graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        (y_prev_bot, y_prev_top),
        layout.val_vals,
        layout.include_zero,
        layout.headroom,
        legacy_v1,
    );
    let y_preview_ticks = preview_y_ticks_for_axis(graph, doc, &y_preview_axis, typography);
    let mut y_margin_layout = YTickMarginLayout {
        has_y2: layout.has_y2,
        top_bracket_extra_pt: layout.top_extra_pt,
        extra_bottom_pt: layout.bottom_extra_pt,
        legend_reserve: layout.legend_reserve,
        y_ticks: &y_preview_ticks,
        ..Default::default()
    };
    configure_plot_rect_for_y_ticks(graph, Some(doc), scene, &y_margin_layout, typography);
    let names_need = |plot_w: f64| {
        if legacy_v1 {
            return estimate_categorical_x_margins_pt(graph, doc, plot_w, layout.tick_positions, typography);
        }
        let axis = build_category_axis(
            &graph.spec.x_axis,
            crate::scales::AxisOrientation::Horizontal,
            0.0,
            plot_w,
            layout.cat_vals,
            !layout.tick_positions.is_empty(),
            legacy_v1,
        );
        let mapped: Vec<(f64, &str)> =
            layout.tick_positions.iter().filter_map(|(x, name)| axis.map_value(*x).map(|(_, x_pt)| (x_pt, name.as_str()))).collect();
        crate::cartesian::mapped_categorical_x_margins_pt(graph, doc, plot_w, &mapped, typography)
    };
    let mut cat_x = names_need(scene.plot_rect_pt.width);
    // Slanted names narrow the plot, and a narrower plot may turn them further.
    for _ in 0..if legacy_v1 { 1 } else { 5 } {
        if cat_x.extra_bottom_pt > 0.0 || cat_x.min_left_pt > 0.0 {
            (y_margin_layout.extra_bottom_pt, y_margin_layout.min_left_pt) = (cat_x.extra_bottom_pt + layout.bottom_extra_pt, cat_x.min_left_pt);
            configure_plot_rect_for_y_ticks(graph, Some(doc), scene, &y_margin_layout, typography);
        }
        let again = names_need(scene.plot_rect_pt.width);
        if legacy_v1 || (again.extra_bottom_pt <= cat_x.extra_bottom_pt + 0.1 && again.min_left_pt <= scene.plot_rect_pt.x + 0.1) {
            break;
        }
        // Only grow: a wider plot would turn the names back and ask for the other margin again.
        cat_x.extra_bottom_pt = cat_x.extra_bottom_pt.max(again.extra_bottom_pt);
        cat_x.min_left_pt = cat_x.min_left_pt.max(again.min_left_pt);
    }
    if !legacy_v1
        && layout.legend_repeats_axis
        && cat_x.extra_bottom_pt > 0.0
        && let Some(crate::scales::AutoLegendReserve::BottomBand(band_pt)) = layout.legend_reserve
    {
        let with_legend = scene.plot_rect_pt;
        y_margin_layout.legend_reserve = None;
        configure_plot_rect_for_y_ticks(graph, Some(doc), scene, &y_margin_layout, typography);
        let names_only = scene.plot_rect_pt;
        if names_only.bottom() - with_legend.bottom() < band_pt - 0.5 {
            return false;
        }
        scene.plot_rect_pt = with_legend;
    }
    true
}

struct OrientedAxisDomains<'a> {
    is_horizontal: bool,
    has_y2: bool,
    has_categorical_ticks: bool,
    cat_vals: &'a [f64],
    val_vals: &'a [f64],
    y2_vals: &'a [f64],
    include_zero: bool,
    headroom: f64,
}

fn build_category_axis(
    spec: &AxisSpec,
    orientation: crate::scales::AxisOrientation,
    px_start: f64,
    px_end: f64,
    cat_vals: &[f64],
    has_categorical_ticks: bool,
    legacy_v1: bool,
) -> SegmentedAxis {
    // Categorical axes use synthetic `[0.0, N]` slot bounds padded symmetrically on both sides;
    // do not let numeric-data `clamp_positive_min_at_zero` clip the left pad to `0.0` while
    // padding the right side (which shifts clusters asymmetrically left).
    SegmentedAxis::build_with_legacy_v1_mode(spec, orientation, (px_start, px_end), cat_vals, false, 0.0, has_categorical_ticks || legacy_v1)
}

fn build_oriented_axes(
    graph: &GraphSheet,
    r: crate::scene::RectPt,
    domains: &OrientedAxisDomains<'_>,
) -> (SegmentedAxis, SegmentedAxis, Option<SegmentedAxis>) {
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    if domains.is_horizontal {
        let x_axis = SegmentedAxis::build_with_legacy_v1_mode(
            &graph.spec.x_axis,
            crate::scales::AxisOrientation::Horizontal,
            (r.x, r.right()),
            domains.val_vals,
            domains.include_zero,
            domains.headroom,
            legacy_v1,
        );
        let y_axis = build_category_axis(
            &graph.spec.y_axis,
            crate::scales::AxisOrientation::Vertical,
            r.bottom(),
            r.y,
            domains.cat_vals,
            domains.has_categorical_ticks,
            legacy_v1,
        );
        let y2_axis = domains.has_y2.then(|| {
            let y2_spec = graph.spec.y2_axis.clone().unwrap_or_else(|| AxisSpec::linear("Y2"));
            build_category_axis(
                &y2_spec,
                crate::scales::AxisOrientation::Vertical,
                r.bottom(),
                r.y,
                domains.cat_vals,
                domains.has_categorical_ticks,
                legacy_v1,
            )
        });
        (x_axis, y_axis, y2_axis)
    } else {
        let x_axis = build_category_axis(
            &graph.spec.x_axis,
            crate::scales::AxisOrientation::Horizontal,
            r.x,
            r.right(),
            domains.cat_vals,
            domains.has_categorical_ticks,
            legacy_v1,
        );
        let y_axis = SegmentedAxis::build_with_legacy_v1_mode(
            &graph.spec.y_axis,
            crate::scales::AxisOrientation::Vertical,
            (r.bottom(), r.y),
            domains.val_vals,
            domains.include_zero,
            domains.headroom,
            legacy_v1,
        );
        let y2_axis = domains.has_y2.then(|| {
            let y2_spec = graph.spec.y2_axis.clone().unwrap_or_else(|| AxisSpec::linear("Y2"));
            let source = if domains.y2_vals.is_empty() { domains.val_vals } else { domains.y2_vals };
            SegmentedAxis::build_with_legacy_v1_mode(
                &y2_spec,
                crate::scales::AxisOrientation::Vertical,
                (r.bottom(), r.y),
                source,
                domains.include_zero,
                domains.headroom,
                legacy_v1,
            )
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
    let mut hidden_excluded = 0_usize;
    for item in items {
        if item.excluded_values.is_empty() {
            continue;
        }
        let Some((_, cat_pt)) = axes.x.map_value(item.x_pos) else {
            hidden_excluded += item.excluded_values.len();
            continue;
        };
        let target_val = if !is_horizontal && item.bind_to_right_y2 { axes.y2.unwrap_or(axes.y) } else { axes.y };
        for &val in &item.excluded_values {
            if let Some((_, val_pt)) = target_val.map_value(val) {
                let pt = if is_horizontal { crate::scene::PointPt::new(val_pt, cat_pt) } else { crate::scene::PointPt::new(cat_pt, val_pt) };
                crate::markers::emit_marker(&mut scene.primitives, pt, &excl_marker, Some(r));
            } else {
                hidden_excluded += 1;
            }
        }
    }
    if hidden_excluded > 0 {
        scene.warnings.push(ChartWarning::new(
            "excluded_points_outside_axis",
            format!("{hidden_excluded} excluded point(s) lie outside the visible axis range"),
        ));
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
    let order = series_draw_order(items, flags.legacy_v1);
    let mut slot_bounds: Vec<(usize, RenderedSlotBound)> = Vec::with_capacity(order.len());
    for run in order.chunk_by(|a, b| a.0 == b.0) {
        let Some(group_id) = run.first().and_then(|&(series, idx)| Some((series, items.get(idx)?))).map(|(series, item)| {
            let label = if item.row_index.is_some() { &item.col_label } else { &item.match_label };
            crate::cartesian::series_group_id(series, label)
        }) else {
            continue;
        };
        scene.with_group(group_id, |scene| {
            for &(_, idx) in run {
                let Some(item) = items.get_mut(idx) else {
                    continue;
                };
                let target_val = if !flags.is_horizontal && item.bind_to_right_y2 { axes.y2.unwrap_or(axes.y) } else { axes.y };
                let val_ext = render_single_item_oriented(scene, override_idx, item, axes.x, target_val, &mut stacks, flags);
                if let Some((_, cat_pt)) = axes.x.map_value(item.x_pos) {
                    slot_bounds.push((
                        idx,
                        RenderedSlotBound {
                            cell: item.row_index.map(|row| curvebook_doc::ComparedCell { row, column: item.col_index }),
                            group_key: item.group_key,
                            label: item.match_label.clone(),
                            alt_label: item.alt_label.clone(),
                            row_label: item.row_label.clone(),
                            col_label: item.col_label.clone(),
                            cat_pt,
                            val_ext_pt: val_ext.unwrap_or(default_val_ext),
                        },
                    ));
                }
            }
        });
    }
    slot_bounds.sort_by_key(|(idx, _)| *idx);
    bounds.extend(slot_bounds.into_iter().map(|(_, bound)| bound));
}

/// Series index naming the semantic group of `item`: the data set for grouped tables, else the slot.
fn series_group_index(item: &CategorySlotItem) -> usize {
    if item.row_index.is_some() { item.col_index } else { item.group_key }
}

/// `(series, item index)` pairs in drawing order, with each series contiguous so it forms one semantic group
/// (`CB-2023`).
///
/// Superimposed slots share an X position and are already sorted back to front; when that order
/// differs from series order it wins, and a series may then span several groups. `LegacyV1` figures
/// keep their original drawing order for the same reason.
fn series_draw_order(items: &[CategorySlotItem], legacy_v1: bool) -> Vec<(usize, usize)> {
    let mut draw_order: Vec<(usize, usize)> = items
        .iter()
        .enumerate()
        .filter(|(_, it)| !matches!(it.gdo, GraphicalDataObject::BeforeAfterLines { .. }))
        .map(|(idx, it)| (series_group_index(it), idx))
        .collect();
    let mut by_slot: Vec<(f64, usize)> = draw_order.iter().filter_map(|&(series, idx)| Some((items.get(idx)?.x_pos, series))).collect();
    by_slot.sort_by(|a, b| a.0.total_cmp(&b.0));
    let overlaps_out_of_order = by_slot.windows(2).any(|w| matches!(w, [a, b] if (a.0 - b.0).abs() < 1e-6 && a.1 > b.1));
    if !legacy_v1 && !overlaps_out_of_order {
        draw_order.sort_by_key(|&(series, _)| series);
    }
    draw_order
}

/// True when every legend entry only repeats the name of a group on the axis.
///
/// In a grouped table the axis names the rows and the legend the columns, also when the names are equal.
fn legend_repeats_axis_names(items: &[CategorySlotItem], legend: &[crate::scales::LegendEntry], ticks: &[(f64, String)]) -> bool {
    items.iter().all(|it| it.row_label.is_none()) && legend.iter().all(|it| ticks.iter().any(|(_, name)| name.trim() == it.label.trim()))
}

fn leave_out_legend_unless(fits: bool, legend: &mut Vec<crate::scales::LegendEntry>, warnings: &mut Vec<ChartWarning>) {
    if fits {
        return;
    }
    legend.clear();
    warnings.push(ChartWarning::new(
        "legend_omitted_repeats_axis",
        "legend left out: it repeats the group names on the axis, and the page has no room for both",
    ));
}

#[doc(hidden)]
pub fn compile_column_or_grouped_graph_with_typography(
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
    let mut legend_items = primary_opt.map(|primary| build_legend_items(graph, primary, Some(doc))).unwrap_or_default();
    let info_id = primary_info_sheet_id(doc, &graph.spec.primary_source_sheet_id);
    let legend_reserve = crate::scales::auto_legend_reserve(
        &graph.spec.legend,
        legend_items.iter().map(|it| it.label.as_str()),
        doc,
        info_id,
        crate::scales::LegendReserveCanvas { canvas_w_pt: scene.width_pt, canvas_h_pt: scene.height_pt, has_y2, style: Some(style) },
        typography,
    );

    let (nested_caption_lines, bottom_caption_extra_pt) = resolve_nested_caption_lines(graph, primary_opt, scene.width_pt, typography);

    let legend_repeats_axis = legend_repeats_axis_names(&items, &legend_items, &tick_positions);
    let (applied_extra_right, mut legend_fits) = if is_horizontal {
        configure_horizontal_plot_rect(
            graph,
            doc,
            scene,
            HorizontalPlotLayout {
                has_y2,
                legend_reserve,
                legend_repeats_axis,
                tick_positions: &tick_positions,
                active_bracket_est,
                has_cld: resolved_cld.is_some(),
                bottom_caption_extra_pt,
            },
            typography,
        )
    } else {
        (0.0, true)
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

    let (cat_vals, mut val_vals, mut y2_vals) = collect_domain_values(graph, &mut items, &tick_positions, &mut scene.warnings);
    extend_domain_with_nested_subordinates(graph, &primary.archetype, legacy_v1, &items, &mut val_vals, &mut y2_vals);
    if is_horizontal {
        val_vals.extend(y2_vals.iter().copied());
    }
    if matches!(graph.spec.grouped_arrangement, GroupedArrangement::Superimposed) {
        prepare_superimposed_items(&mut items);
    }

    let has_bar = items.iter().any(|it| matches!(it.gdo, GraphicalDataObject::BarWithReplicates { .. }));
    let declared_ratio = crate::xy::sheet_declares_ratio(doc, &graph.spec.primary_source_sheet_id);
    if has_bar && declared_ratio {
        val_vals.push(1.0);
    }
    let include_zero = has_bar && !declared_ratio;
    let headroom = if is_horizontal {
        if active_bracket_est > 0 || resolved_cld.is_some() { 0.14 } else { 0.05 }
    } else {
        bracket_headroom_fraction(active_bracket_est, resolved_cld.is_some(), legacy_v1)
    };
    if !is_horizontal {
        legend_fits = configure_vertical_plot_rect(
            graph,
            doc,
            scene,
            VerticalPlotLayout {
                has_y2,
                top_extra_pt,
                bottom_extra_pt: cld_reserved_bottom_margin_pt(resolved_cld.is_some()) + bottom_caption_extra_pt,
                legend_reserve,
                legend_repeats_axis,
                tick_positions: &tick_positions,
                cat_vals: &cat_vals,
                val_vals: &val_vals,
                include_zero,
                headroom,
            },
            typography,
        );
    }
    leave_out_legend_unless(legend_fits, &mut legend_items, &mut scene.warnings);
    if matches!(graph.spec.aspect_mode, curvebook_doc::AspectMode::Fixed(_)) {
        scene.plot_rect_pt = crate::cartesian::apply_aspect_mode_to_plot_rect(scene.plot_rect_pt, graph.spec.aspect_mode, None, None);
    }
    let r = scene.plot_rect_pt;
    let (x_axis, y_axis, y2_axis) = build_oriented_axes(
        graph,
        r,
        &OrientedAxisDomains {
            is_horizontal,
            has_y2,
            has_categorical_ticks: !tick_positions.is_empty(),
            cat_vals: &cat_vals,
            val_vals: &val_vals,
            y2_vals: &y2_vals,
            include_zero,
            headroom,
        },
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
    if !item_legacy_v1 && let TableArchetype::Nested(nested) = &primary.archetype {
        render_nested_subordinate_observations(
            scene,
            nested,
            &items,
            ConnectorAxes { x: cat_axis, y: val_axis, y2: y2_axis.as_ref() },
            is_horizontal,
        );
    }
    render_non_connector_items(
        scene,
        &override_idx,
        &mut items,
        ConnectorAxes { x: cat_axis, y: val_axis, y2: y2_axis.as_ref() },
        ItemRenderFlags { is_horizontal, legacy_v1: item_legacy_v1, declared_ratio, style },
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
    if !nested_caption_lines.is_empty() {
        let cld_caption_offset = cld_reserved_bottom_margin_pt(resolved_cld.as_ref().is_some_and(|c| !c.caption.trim().is_empty()));
        render_nested_unit_caption(scene, &nested_caption_lines, cld_caption_offset, typography);
    }
    Ok(())
}

fn render_empty_axes(graph: &GraphSheet, doc: &ProjectDocument, scene: &mut ChartScene, has_y2: bool, typography: &curvebook_text::ExportTypography) {
    let r = scene.plot_rect_pt;
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let x_axis = SegmentedAxis::build_with_legacy_v1_mode(
        &graph.spec.x_axis,
        crate::scales::AxisOrientation::Horizontal,
        (r.x, r.right()),
        &[0.0, 1.0],
        false,
        0.0,
        legacy_v1,
    );
    let y_axis = SegmentedAxis::build_with_legacy_v1_mode(
        &graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        (r.bottom(), r.y),
        &[0.0, 1.0],
        false,
        0.0,
        legacy_v1,
    );
    let y2_axis = if has_y2 {
        let y2_spec = graph.spec.y2_axis.clone().unwrap_or_else(|| curvebook_doc::AxisSpec::linear("Y2"));
        Some(SegmentedAxis::build_with_legacy_v1_mode(
            &y2_spec,
            crate::scales::AxisOrientation::Vertical,
            (r.bottom(), r.y),
            &[0.0, 1.0],
            false,
            0.0,
            legacy_v1,
        ))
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
    fill_pattern: FillPattern,
    style_overrides: curvebook_doc::SeriesStyleOverrideFlags,
    violin_show_all_points: bool,
    y_error_bars: Option<ErrorBarSpec>,
    default_color: Rgba8,
    bind_to_right_y2: bool,
    bar_width_override_pt: Option<f64>,
}

fn sanitize_bar_width_override(width_pt: Option<f64>) -> Option<f64> {
    width_pt.filter(|v| v.is_finite() && *v > 0.0)
}

fn resolve_series_style(graph: &GraphSheet, col_idx: usize, group_count: usize) -> ResolvedSeriesStyle {
    let palette_color = graph.spec.palette.color_at(col_idx);
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    if let Some(s) = graph.spec.series.iter().find(|s| s.data_set_index == col_idx) {
        let slot_idx = s.palette_slot.unwrap_or(col_idx);
        return ResolvedSeriesStyle {
            gdo: s.gdo.clone(),
            fill_pattern: crate::hatching::resolve_fill_pattern(s.fill_pattern, graph.spec.palette, slot_idx, group_count, legacy_v1),
            style_overrides: s.style_overrides,
            violin_show_all_points: s.violin_show_all_points,
            y_error_bars: s.y_error_bars,
            default_color: graph.spec.palette.color_at(slot_idx),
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
            fill_pattern: crate::hatching::resolve_fill_pattern(first.fill_pattern, graph.spec.palette, col_idx, group_count, legacy_v1),
            style_overrides: first.style_overrides,
            violin_show_all_points: first.violin_show_all_points,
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
        fill_pattern: crate::hatching::resolve_fill_pattern(FillPattern::Solid, graph.spec.palette, col_idx, group_count, legacy_v1),
        style_overrides: curvebook_doc::SeriesStyleOverrideFlags::default(),
        violin_show_all_points: false,
        // Only files whose graph lists no series get here, so they keep the look they were saved with.
        y_error_bars: Some(ErrorBarSpec { small_n: SmallNErrorBars::BeforeSchema16, ..ErrorBarSpec::default() }),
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
        GraphicalDataObject::BoxAndWhisker { fill_color, .. }
        | GraphicalDataObject::Violin { fill_color, .. }
        | GraphicalDataObject::Raincloud { fill_color, .. } => {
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
    if matches!(
        gdo,
        GraphicalDataObject::BoxAndWhisker { .. }
            | GraphicalDataObject::Violin { .. }
            | GraphicalDataObject::Raincloud { .. }
            | GraphicalDataObject::FloatingBar { .. }
    ) {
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
        let style = resolve_series_style(graph, c, table.data_sets.len());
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
            fill_pattern: style.fill_pattern,
            style_overrides: style.style_overrides,
            violin_show_all_points: style.violin_show_all_points,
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
                    if let Some(sd) = pooled.sd {
                        (center - sd, center + sd)
                    } else {
                        warnings.push(ChartWarning::new(
                            "insufficient_sample_size_for_error_bar",
                            format!("SD error bar requires N >= 2 (got N = {}); error bar omitted", pooled.total_n),
                        ));
                        (center, center)
                    }
                }
                ErrorBarMetric::Sem => {
                    if let Some(sem) = pooled.sem {
                        (center - sem, center + sem)
                    } else {
                        warnings.push(ChartWarning::new(
                            "insufficient_sample_size_for_error_bar",
                            format!("SEM error bar requires N >= 2 (got N = {}); error bar omitted", pooled.total_n),
                        ));
                        (center, center)
                    }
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
                    if pooled.total_n < 2.0 {
                        warnings.push(ChartWarning::new(
                            "insufficient_sample_size_for_error_bar",
                            format!("pre-summarized {mode:?} error bar requires N >= 2 (got N = {}); error bar omitted", pooled.total_n),
                        ));
                        (center, center)
                    } else if points.len() == 1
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
        let (lower, upper) = if lower.is_finite() && upper.is_finite() {
            (lower, upper)
        } else {
            if !warnings.iter().any(|w| w.code == "error_bar_overflow") {
                warnings.push(ChartWarning::new(
                    "error_bar_overflow",
                    format!("error bar for column `{}` around {center:.4e} overflowed finite f64 range; error bar omitted", ds.title),
                ));
            }
            (center, center)
        };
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
            let mut sorted_rows: Vec<f64> = numeric_rows.iter().copied().take(nrows).filter(|v| v.is_finite()).collect();
            sorted_rows.sort_by(f64::total_cmp);
            let min_gap = sorted_rows
                .windows(2)
                .filter_map(|w| match w {
                    [a, b] if (b - a).abs() > 1e-9 => Some((b - a).abs()),
                    _ => None,
                })
                .fold(f64::INFINITY, f64::min);
            let uniform_step = if min_gap.is_finite() { min_gap } else { 1.0 };
            for (r, &cx) in numeric_rows.iter().enumerate().take(nrows) {
                let dodged = crate::scales::position::dodge_cluster_slots(
                    cx,
                    uniform_step,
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
            let is_bar = |c| matches!(resolve_series_style(graph, c, ncols).gdo, GraphicalDataObject::BarWithReplicates { .. });
            if stack_for_row && !(0..ncols).all(is_bar) {
                warnings.push(ChartWarning::new(
                    "stacked_requires_bars",
                    "only bars can be stacked; the other series are drawn at their own values on top of each other",
                ));
            }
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
    let style = resolve_series_style(graph, c, table.data_sets.len());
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
        fill_pattern: style.fill_pattern,
        style_overrides: style.style_overrides,
        violin_show_all_points: style.violin_show_all_points,
        y_error_bars: style.y_error_bars,
        default_color: style.default_color,
        bind_to_right_y2: style.bind_to_right_y2,
        payload,
        excluded_values,
        stack_group: slot.stack_group,
        cached_unclipped_kde: None,
    });
}

fn resolve_nested_caption_lines(
    graph: &GraphSheet,
    primary_opt: Option<&curvebook_doc::DataSheet>,
    width_pt: f64,
    typography: &curvebook_text::ExportTypography,
) -> (Vec<String>, f64) {
    let lines = primary_opt
        .and_then(|primary| match &primary.archetype {
            TableArchetype::Nested(nested) => nested_graph_unit_summary_for_sheet(graph, primary, nested),
            _ => None,
        })
        .map(|caption| split_nested_unit_caption_lines(&caption, width_pt, typography))
        .unwrap_or_default();
    let extra_pt = if lines.is_empty() { 0.0 } else { nested_caption_reserved_bottom_pt(&lines) };
    (lines, extra_pt)
}

fn extend_domain_with_nested_subordinates(
    graph: &GraphSheet,
    archetype: &TableArchetype,
    legacy_v1: bool,
    items: &[CategorySlotItem],
    val_vals: &mut Vec<f64>,
    y2_vals: &mut Vec<f64>,
) {
    let TableArchetype::Nested(nested) = archetype else {
        return;
    };
    if legacy_v1 {
        return;
    }
    for item in items {
        let Some(group) = nested.groups.get(item.col_index) else {
            continue;
        };
        let target_axis = if item.bind_to_right_y2 { graph.spec.y2_axis.as_ref() } else { Some(&graph.spec.y_axis) };
        let has_log = target_axis.is_some_and(|ax| ax.segments.iter().any(|s| is_log_like(s.scale)));
        let target_vals = if item.bind_to_right_y2 { &mut *y2_vals } else { &mut *val_vals };
        for row_cells in &group.cells {
            for cell in row_cells {
                if let Some(v) = cell.active_number()
                    && v.is_finite()
                    && (!has_log || v > 0.0)
                {
                    target_vals.push(v);
                }
            }
        }
    }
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
        // Only bars are drawn on top of each other; points and boxes keep their own values.
        let stack_group = it.stack_group.filter(|_| matches!(it.gdo, GraphicalDataObject::BarWithReplicates { .. }));
        x_vals.push(it.x_pos - 0.6 * it.slot_width_data);
        x_vals.push(it.x_pos + 0.6 * it.slot_width_data);
        let target_y = if it.bind_to_right_y2 { &mut y2_vals } else { &mut y_vals };
        if crate::should_draw_excluded_points(&graph.spec) && !it.excluded_values.is_empty() {
            let target_axis = if it.bind_to_right_y2 { graph.spec.y2_axis.as_ref() } else { Some(&graph.spec.y_axis) };
            let has_log = target_axis.is_some_and(|ax| ax.segments.iter().any(|s| is_log_like(s.scale)));
            for &ev in &it.excluded_values {
                if ev.is_finite() && (!has_log || ev > 0.0) {
                    target_y.push(ev);
                }
            }
        }

        match &it.payload {
            ExtractedKind::PreSummarized { center, lower, upper, .. } => {
                if let Some(sg) = stack_group {
                    record_stack_extents(*center, *lower, *upper, sg, &mut stack_pos, &mut stack_neg, target_y);
                } else {
                    target_y.push(*center);
                    if it.y_error_bars.is_some()
                        || matches!(
                            it.gdo,
                            GraphicalDataObject::BoxAndWhisker { .. }
                                | GraphicalDataObject::Violin { .. }
                                | GraphicalDataObject::Raincloud { .. }
                                | GraphicalDataObject::FloatingBar { .. }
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
                if matches!(
                    it.gdo,
                    GraphicalDataObject::Violin { clip_to_observed_range: false, .. }
                        | GraphicalDataObject::Raincloud { clip_to_observed_range: false, .. }
                ) {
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
                    let (lo, hi) = summary_bars::effective_raw_error_bars_for_graph(it, vals.len(), graph)
                        .map_or((center, center), |eb| compute_raw_error_bounds(&vals, center, summary, eb.metric, 0.05, warnings));
                    if let Some(sg) = stack_group {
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

/// Legend entry for a categorical slot. Marker-and-line series plot markers only on a category axis,
/// so their key shows no connecting line (`CB-2022`).
fn categorical_legend_entry(label: String, gdo: &GraphicalDataObject, palette_color: Rgba8) -> crate::scales::LegendEntry {
    let mut drawn = gdo.clone();
    if let GraphicalDataObject::ScatterAndLine { line, .. } = &mut drawn {
        *line = None;
    }
    crate::scales::annotations::entry_from_gdo(label, &drawn, palette_color)
}

fn build_legend_items(graph: &GraphSheet, sheet: &curvebook_doc::DataSheet, doc: Option<&ProjectDocument>) -> Vec<crate::scales::LegendEntry> {
    if !matches!(sheet.archetype, TableArchetype::Grouped(_)) && graph.spec.series.len() <= 1 {
        return Vec::new();
    }
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    if let TableArchetype::Grouped(g) = &sheet.archetype {
        let group_count = g.data_sets.len();
        return g
            .data_sets
            .iter()
            .enumerate()
            .filter_map(|(c, ds)| {
                let series_spec = graph.spec.series.iter().find(|s| s.source_sheet_id == sheet.id && s.data_set_index == c);
                if let Some(ss) = series_spec
                    && ((!ss.show_raw_data && ss.regression_overlay.is_none()) || ss.legend_label.as_ref().is_some_and(|l| l.trim().is_empty()))
                {
                    return None;
                }
                let label = series_spec.and_then(|s| s.legend_label.clone()).unwrap_or_else(|| ds.title.clone());
                if label.trim().is_empty() {
                    return None;
                }
                let style = resolve_series_style(graph, c, group_count);
                let swatch_color = series_spec.and_then(|s| s.palette_slot).map_or(style.default_color, |slot| graph.spec.palette.color_at(slot));
                let mut entry = categorical_legend_entry(label, &style.gdo, swatch_color);
                entry.fill_pattern = style.fill_pattern;
                Some(entry)
            })
            .collect();
    }
    let series_count = graph.spec.series.len();
    graph
        .spec
        .series
        .iter()
        .enumerate()
        .filter_map(|(idx, s)| {
            if (!s.show_raw_data && s.regression_overlay.is_none()) || s.legend_label.as_ref().is_some_and(|l| l.trim().is_empty()) {
                return None;
            }
            let series_sheet = doc.and_then(|d| d.resolve_source_data_sheet(&s.source_sheet_id)).unwrap_or(sheet);
            let label = s
                .legend_label
                .clone()
                .or_else(|| {
                    crate::scales::annotations::data_set_title(&series_sheet.archetype, s.data_set_index)
                        .filter(|t| !t.trim().is_empty())
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| format!("Group {}", idx + 1));
            if label.trim().is_empty() {
                return None;
            }
            let slot_idx = s.palette_slot.unwrap_or(idx);
            let mut entry = categorical_legend_entry(label, &s.gdo, graph.spec.palette.color_at(slot_idx));
            entry.fill_pattern = crate::hatching::resolve_fill_pattern(s.fill_pattern, graph.spec.palette, slot_idx, series_count, legacy_v1);
            Some(entry)
        })
        .collect()
}

#[cfg(test)]
mod tests;
