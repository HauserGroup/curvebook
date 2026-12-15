//! Figure legends, canvas `GraphAnnotation` primitive emission, and warning summaries.

use curvebook_math::SafeClamp;
use std::fmt::Write as FmtWrite;

use curvebook_doc::{AnnotationShapeKind, GraphAnnotation, GraphSpec, LegendSpec, ProjectDocument, SheetId, TableArchetype, TickLabelFormat};
use curvebook_math::AxisScale;
use curvebook_palette::{ColorRamp, LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_text::{
    ExportTypography, LocaleNumberPolicy, RichText, TextBoxAlign, measure_text_pt_with_typography, metrics::split_rich_text_lines, parse_markup,
    parse_text_box_directives,
};

use super::segments::sanitize_linear_range;
use super::ticks::{format_tick_markup, resolve_paired_info_id, resolve_template_hooks_with_info};
use crate::markers::ellipse_path;
use crate::scene::{
    ChartError, ChartScene, ChartWarning, FillPaint, LineCap, LineJoin, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive,
    StrokePaint, TextAnchor,
};

// ============================================================================
// 4. Legends & Canvas GraphAnnotations
// ============================================================================

/// Visual swatch + label entry rendered inside a figure legend.
#[derive(Debug, Clone, PartialEq)]
pub struct LegendEntry {
    pub label: String,
    pub swatch_color: Rgba8,
    pub stroke_color: Option<Rgba8>,
    pub marker_shape: Option<MarkerShape>,
    pub marker_fill_mode: MarkerFillMode,
    pub dash_style: Option<LineDashStyle>,
    pub is_box_swatch: bool,
}

impl LegendEntry {
    /// Construct a line-only legend swatch entry.
    #[must_use]
    pub fn line(label: String, color: Rgba8, dash: LineDashStyle) -> Self {
        Self {
            label,
            swatch_color: color,
            stroke_color: Some(color),
            marker_shape: None,
            marker_fill_mode: MarkerFillMode::Filled,
            dash_style: Some(dash),
            is_box_swatch: false,
        }
    }

    /// Construct a filled box legend swatch entry (bars, boxes, slices).
    #[must_use]
    pub fn box_swatch(label: String, fill_color: Rgba8, stroke_color: Option<Rgba8>) -> Self {
        Self {
            label,
            swatch_color: fill_color,
            stroke_color,
            marker_shape: None,
            marker_fill_mode: MarkerFillMode::Filled,
            dash_style: None,
            is_box_swatch: true,
        }
    }

    /// Construct a marker-only legend swatch entry.
    #[must_use]
    pub fn marker(label: String, marker: MarkerStyle) -> Self {
        Self {
            label,
            swatch_color: marker.fill_color,
            stroke_color: Some(marker.stroke_color),
            marker_shape: Some(marker.shape),
            marker_fill_mode: marker.fill_mode,
            dash_style: None,
            is_box_swatch: false,
        }
    }

    /// Construct a combined line + marker legend swatch entry.
    #[must_use]
    pub fn line_and_marker(label: String, line_color: Rgba8, dash: LineDashStyle, marker: MarkerStyle) -> Self {
        Self {
            label,
            swatch_color: line_color,
            stroke_color: Some(line_color),
            marker_shape: Some(marker.shape),
            marker_fill_mode: marker.fill_mode,
            dash_style: Some(dash),
            is_box_swatch: false,
        }
    }
}

/// Extract default [`LegendEntry`] rows from [`GraphSpec`] series bindings and dataset titles.
#[must_use]
pub fn legend_entries_from_graph_spec(graph: &GraphSpec, doc: &ProjectDocument) -> Vec<LegendEntry> {
    let mut entries = Vec::with_capacity(graph.series.len());
    for (idx, series) in graph.series.iter().enumerate() {
        let label = series
            .legend_label
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                crate::resolve_data_sheet_or_upstream(doc, &series.source_sheet_id)
                    .and_then(|ds| data_set_title(&ds.archetype, series.data_set_index))
                    .map(str::to_owned)
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| format!("Series {}", idx + 1));

        let entry = entry_from_gdo(label, &series.gdo, graph.palette.color_at(idx));
        entries.push(entry);
    }
    entries
}

pub(crate) fn data_set_title(archetype: &TableArchetype, idx: usize) -> Option<&str> {
    match archetype {
        TableArchetype::Xy(t) => t.data_sets.get(idx).map(|c| c.title.as_str()),
        TableArchetype::Column(t) => t.data_sets.get(idx).map(|c| c.title.as_str()),
        TableArchetype::Grouped(t) => t.data_sets.get(idx).map(|c| c.title.as_str()),
        TableArchetype::Contingency(t) => t.data_sets.get(idx).map(|c| c.title.as_str()),
        TableArchetype::Survival(t) => t.cohorts.get(idx).map(|c| c.title.as_str()),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(idx).map(|c| c.title.as_str()),
        TableArchetype::MultipleVariables(t) => t.variables.get(idx).map(|v| v.title.as_str()),
        TableArchetype::Nested(t) => t.groups.get(idx).map(|g| g.title.as_str()),
    }
}

pub(crate) fn entry_from_gdo(label: String, gdo: &curvebook_doc::GraphicalDataObject, fallback: Rgba8) -> LegendEntry {
    use curvebook_doc::GraphicalDataObject as Gdo;
    match gdo {
        Gdo::ScatterAndLine { marker, line, .. } => LegendEntry {
            label,
            swatch_color: marker.map_or_else(|| line.map_or(fallback, |l| l.color), |m| m.fill_color),
            stroke_color: marker.map(|m| m.stroke_color).or_else(|| line.map(|l| l.color)),
            marker_shape: marker.map(|m| m.shape),
            marker_fill_mode: marker.map_or(MarkerFillMode::Filled, |m| m.fill_mode),
            dash_style: line.map(|l| l.dash_style),
            is_box_swatch: false,
        },
        Gdo::BarWithReplicates { fill_color, border_color, .. } | Gdo::FloatingBar { fill_color, border_color, .. } => LegendEntry {
            label,
            swatch_color: *fill_color,
            stroke_color: Some(*border_color),
            marker_shape: None,
            marker_fill_mode: MarkerFillMode::Filled,
            dash_style: None,
            is_box_swatch: true,
        },
        Gdo::BoxAndWhisker { fill_color, stroke_color, .. } | Gdo::Violin { fill_color, stroke_color, .. } => LegendEntry {
            label,
            swatch_color: *fill_color,
            stroke_color: Some(*stroke_color),
            marker_shape: None,
            marker_fill_mode: MarkerFillMode::Filled,
            dash_style: None,
            is_box_swatch: true,
        },
        Gdo::AlignedDotPlot { marker, .. } => LegendEntry {
            label,
            swatch_color: marker.fill_color,
            stroke_color: Some(marker.stroke_color),
            marker_shape: Some(marker.shape),
            marker_fill_mode: marker.fill_mode,
            dash_style: None,
            is_box_swatch: false,
        },
        Gdo::BeforeAfterLines { marker, line_color, .. } => LegendEntry {
            label,
            swatch_color: *line_color,
            stroke_color: Some(*line_color),
            marker_shape: marker.map(|m| m.shape),
            marker_fill_mode: marker.map_or(MarkerFillMode::Filled, |m| m.fill_mode),
            dash_style: Some(LineDashStyle::Solid),
            is_box_swatch: false,
        },
        Gdo::KaplanMeierStep { line_color, .. } => LegendEntry {
            label,
            swatch_color: *line_color,
            stroke_color: Some(*line_color),
            marker_shape: None,
            marker_fill_mode: MarkerFillMode::Filled,
            dash_style: Some(LineDashStyle::Solid),
            is_box_swatch: false,
        },
        Gdo::PartsOfWhole { .. } => LegendEntry {
            label,
            swatch_color: fallback,
            stroke_color: Some(Rgba8::BLACK),
            marker_shape: None,
            marker_fill_mode: MarkerFillMode::Filled,
            dash_style: None,
            is_box_swatch: true,
        },
    }
}

const LEGEND_FONT_SIZE_PT: f64 = 8.5;
const LEGEND_ROW_H_PT: f64 = 13.0;
const LEGEND_SWATCH_W_PT: f64 = 18.0;
const LEGEND_PAD_PT: f64 = 6.0;
const LEGEND_SWATCH_TEXT_GAP_PT: f64 = 6.0;
const LEGEND_OUTSIDE_GAP_PT: f64 = 8.0;
const LEGEND_OUTSIDE_RIGHT_BUFFER_PT: f64 = 2.0;

fn legend_box_width_for_text(max_text_w: f64) -> f64 {
    LEGEND_PAD_PT * 2.0 + LEGEND_SWATCH_W_PT + LEGEND_SWATCH_TEXT_GAP_PT + max_text_w
}

/// Reserved margin plan for an automatically placed figure legend (`CB-133`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum AutoLegendReserve {
    RightGutter(f64),
    BottomBand(f64),
}

struct BottomLegendPlan {
    cols: usize,
    col_w: f64,
    font_size: f64,
    row_line_h: f64,
    wrapped_lines: Vec<Vec<String>>,
    row_heights: Vec<f64>,
    box_w: f64,
    box_h: f64,
}

fn wrap_rich_plain_lines(text: &str, max_w: f64, font_size: f64, typography: &ExportTypography) -> Vec<String> {
    super::wrap_plain_lines_bounded(text, max_w, 3, font_size, typography)
}

fn plan_bottom_legend_layout(labels: &[String], canvas_w_pt: f64, avail_h_pt: f64, typography: &ExportTypography) -> BottomLegendPlan {
    let n = labels.len();
    let max_box_w = (canvas_w_pt - 16.0).max(72.0);
    let col_gap = 8.0_f64;
    let pad = 5.0_f64;
    let chrome_w = LEGEND_SWATCH_W_PT + LEGEND_SWATCH_TEXT_GAP_PT;

    for font_size in [7.5_f64, 6.8_f64, 6.2_f64] {
        let line_h = font_size * 1.22;
        let max_cols = if n >= 6 && max_box_w >= 260.0 {
            3
        } else if n >= 2 && max_box_w >= 160.0 {
            2
        } else {
            1
        };
        let mut best: Option<BottomLegendPlan> = None;
        for cols in 1..=max_cols {
            let eff_cols = cols.min(n);
            let col_w = ((max_box_w - pad * 2.0 - col_gap * ((eff_cols - 1) as f64)) / (eff_cols as f64)).max(44.0);
            let max_text_w = (col_w - chrome_w).max(20.0);
            let wrapped: Vec<Vec<String>> = labels.iter().map(|l| wrap_rich_plain_lines(l, max_text_w, font_size, typography)).collect();
            let rows = n.div_ceil(eff_cols);
            let mut row_heights = Vec::with_capacity(rows);
            for r in 0..rows {
                let mut max_lines = 1usize;
                for c in 0..eff_cols {
                    let idx = r * eff_cols + c;
                    if let Some(lines) = wrapped.get(idx) {
                        max_lines = max_lines.max(lines.len());
                    }
                }
                row_heights.push((max_lines as f64) * line_h + 2.5);
            }
            let total_h = pad * 2.0 + row_heights.iter().sum::<f64>();
            let box_w = if eff_cols == 1 {
                let actual_max = wrapped
                    .iter()
                    .flat_map(|ls| ls.iter())
                    .map(|l| measure_text_pt_with_typography(&curvebook_text::RichText::plain(l), font_size, typography, None).width_pt)
                    .fold(12.0_f64, f64::max);
                (pad * 2.0 + chrome_w + actual_max).min(max_box_w)
            } else {
                max_box_w
            };
            let cand =
                BottomLegendPlan { cols: eff_cols, col_w, font_size, row_line_h: line_h, wrapped_lines: wrapped, row_heights, box_w, box_h: total_h };
            let fits_h = total_h <= avail_h_pt;
            let replace = best.as_ref().is_none_or(|prev| {
                let prev_fits = prev.box_h <= avail_h_pt;
                (fits_h && !prev_fits) || (fits_h == prev_fits && cand.box_h < prev.box_h)
            });
            if replace {
                best = Some(cand);
            }
        }
        if let Some(plan) = best
            && (plan.box_h <= avail_h_pt || (font_size - 6.2).abs() < 1e-9)
        {
            return plan;
        }
    }
    BottomLegendPlan {
        cols: 1,
        col_w: (max_box_w - 10.0).max(40.0),
        font_size: 6.2,
        row_line_h: 7.6,
        wrapped_lines: labels.iter().map(|l| vec![l.clone()]).collect(),
        row_heights: vec![10.0; n],
        box_w: max_box_w,
        box_h: 10.0 + (n as f64) * 10.0,
    }
}

fn expand_nonempty_labels<'a>(labels: impl IntoIterator<Item = &'a str>, doc: &ProjectDocument, info_id: Option<&SheetId>) -> Vec<String> {
    labels.into_iter().map(|l| resolve_template_hooks_with_info(l, doc, info_id)).filter(|expanded| !expanded.trim().is_empty()).collect()
}

/// Measure the auto-placed legend box width (in points) for `labels` after expanding template hooks.
/// Returns `None` if `legend` is hidden, has an explicit user `position_pt`, or `labels` is empty.
pub(crate) fn auto_legend_box_width_pt<'a>(
    legend: &LegendSpec,
    labels: impl IntoIterator<Item = &'a str>,
    doc: &ProjectDocument,
    info_id: Option<&SheetId>,
    typography: &ExportTypography,
) -> Option<f64> {
    if !legend.visible || legend.position_pt.is_some() {
        return None;
    }
    let expanded = expand_nonempty_labels(labels, doc, info_id);
    if expanded.is_empty() {
        return None;
    }
    let mut max_text_w = 12.0_f64;
    for label in &expanded {
        let rich = parse_markup(label);
        max_text_w = max_text_w.max(measure_text_pt_with_typography(&rich, LEGEND_FONT_SIZE_PT, typography, None).width_pt);
    }
    Some(legend_box_width_for_text(max_text_w))
}

struct RightGutterFit {
    font_size: f64,
    row_h: f64,
    box_w: f64,
}

const RIGHT_GUTTER_MAX_FRAC: f64 = 0.45;
const RIGHT_GUTTER_Y2_MAX_FRAC: f64 = 0.48;

fn legend_entry_height_pt(rich: &RichText, base_row_h: f64, font_size: f64) -> f64 {
    let lines = split_rich_text_lines(rich).len().max(1);
    base_row_h + ((lines - 1) as f64) * (font_size * 1.22)
}

fn fit_right_gutter_legend(
    rich_labels: &[RichText],
    max_text_w: f64,
    max_outside_box_w: f64,
    max_outside_h: f64,
    full_w_slack: f64,
    typography: &ExportTypography,
) -> Option<RightGutterFit> {
    let full_w = legend_box_width_for_text(max_text_w);
    let full_h = LEGEND_PAD_PT * 2.0 + rich_labels.iter().map(|r| legend_entry_height_pt(r, LEGEND_ROW_H_PT, LEGEND_FONT_SIZE_PT)).sum::<f64>();
    if full_w <= max_outside_box_w + full_w_slack && full_h <= max_outside_h {
        return Some(RightGutterFit { font_size: LEGEND_FONT_SIZE_PT, row_h: LEGEND_ROW_H_PT, box_w: full_w });
    }
    let chrome_w = LEGEND_PAD_PT * 2.0 + LEGEND_SWATCH_W_PT + LEGEND_SWATCH_TEXT_GAP_PT;
    if max_outside_box_w > chrome_w + 12.0 {
        let target_text_w = (max_outside_box_w - chrome_w - 0.5).max(12.0);
        let scale = (target_text_w / max_text_w).clamp_or_lo(0.65, 1.0);
        let font_size = (LEGEND_FONT_SIZE_PT * scale).max(5.5);
        let row_h = (LEGEND_ROW_H_PT * scale).max(9.5);
        let scaled_text_w =
            rich_labels.iter().map(|rich| measure_text_pt_with_typography(rich, font_size, typography, None).width_pt).fold(12.0_f64, f64::max);
        let scaled_w = legend_box_width_for_text(scaled_text_w);
        let scaled_h = LEGEND_PAD_PT * 2.0 + rich_labels.iter().map(|r| legend_entry_height_pt(r, row_h, font_size)).sum::<f64>();
        if scaled_w <= max_outside_box_w + 0.5 && scaled_h <= max_outside_h {
            return Some(RightGutterFit { font_size, row_h, box_w: scaled_w });
        }
    }
    None
}

/// Decide whether an automatic legend fits in the right gutter or should reserve a bottom band.
/// Canvas geometry passed to [`auto_legend_reserve`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct LegendReserveCanvas {
    pub canvas_w_pt: f64,
    pub canvas_h_pt: f64,
    pub has_y2: bool,
}

pub(crate) fn auto_legend_reserve<'a>(
    legend: &LegendSpec,
    labels: impl IntoIterator<Item = &'a str>,
    doc: &ProjectDocument,
    info_id: Option<&SheetId>,
    canvas: LegendReserveCanvas,
    typography: &ExportTypography,
) -> Option<AutoLegendReserve> {
    let LegendReserveCanvas { canvas_w_pt, canvas_h_pt, has_y2 } = canvas;
    if !legend.visible || legend.position_pt.is_some() {
        return None;
    }
    let expanded = expand_nonempty_labels(labels, doc, info_id);
    if expanded.is_empty() {
        return None;
    }
    let rich_labels: Vec<RichText> = expanded.iter().map(|label| parse_markup(label)).collect();
    let mut max_text_w = 12.0_f64;
    for rich in &rich_labels {
        max_text_w = max_text_w.max(measure_text_pt_with_typography(rich, LEGEND_FONT_SIZE_PT, typography, None).width_pt);
    }
    let max_right = if has_y2 { canvas_w_pt * RIGHT_GUTTER_Y2_MAX_FRAC } else { canvas_w_pt * RIGHT_GUTTER_MAX_FRAC };
    let y2_w = if has_y2 { 48.0 } else { 0.0 };
    let max_outside_box_w = max_right - y2_w - (LEGEND_OUTSIDE_GAP_PT + LEGEND_OUTSIDE_RIGHT_BUFFER_PT);
    let max_outside_h = (canvas_h_pt - 64.0).max(40.0);

    if let Some(fit) = fit_right_gutter_legend(&rich_labels, max_text_w, max_outside_box_w, max_outside_h, 0.0, typography) {
        return Some(AutoLegendReserve::RightGutter(fit.box_w));
    }

    let max_bottom_band = (canvas_h_pt * 0.52).max(48.0);
    let plan = plan_bottom_legend_layout(&expanded, canvas_w_pt, max_bottom_band, typography);
    Some(AutoLegendReserve::BottomBand(plan.box_h + 8.0))
}

/// Placement hints for automatic figure legend layout.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LegendPlacement {
    pub outside_right: bool,
    pub outside_right_offset_pt: f64,
    pub below_axis_offset_pt: f64,
    pub marker_sizing: crate::markers::MarkerSizingMode,
}

/// Compute the shared right-gutter margin (in points) for an outside-right legend or colour bar (`F2.8`).
#[must_use]
pub(crate) fn right_gutter_for_guides(
    canvas_width_pt: f64,
    legend: &LegendSpec,
    has_legend: bool,
    legend_box_width_pt: Option<f64>,
    has_colorbar: bool,
    extra_right_pt: f64,
) -> f64 {
    let base: f64 = if has_colorbar {
        76.0
    } else if has_legend && legend.visible && legend.position_pt.is_none() {
        legend_box_width_pt.map_or(86.0, |box_w| (box_w + 12.0).max(86.0))
    } else {
        18.0
    };
    let max_right = if has_colorbar || extra_right_pt > 0.0 || legend_box_width_pt.is_some() { canvas_width_pt * RIGHT_GUTTER_MAX_FRAC } else { canvas_width_pt * 0.34 };
    (base + extra_right_pt.max(0.0)).min(max_right)
}

const COLORBAR_STEPS: usize = 48;

/// Render a shared continuous colour-bar guide from `ramp` over `[min_v, max_v]` inside `bar_rect` (`F2.8`).
pub(crate) fn draw_colorbar(
    scene: &mut ChartScene,
    ramp: &ColorRamp,
    min_v: f64,
    max_v: f64,
    title: &str,
    bar_rect: RectPt,
    style: &crate::ResolvedFigureStyle,
) {
    let typography = ExportTypography::bundled_only();
    let step_h = bar_rect.height / (COLORBAR_STEPS as f64);
    for i in 0..COLORBAR_STEPS {
        let color = ramp.sample(1.0 - ((i as f64) + 0.5) / (COLORBAR_STEPS as f64));
        let y = bar_rect.y + (i as f64) * step_h;
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(bar_rect.x, y, bar_rect.width, step_h + 0.5)),
            fill: Some(FillPaint::solid(color)),
            stroke: None,
            clip: None,
        });
    }
    let border_w = if style.reference_pt.is_finite() && style.reference_pt > 0.0 { style.reference_pt } else { 1.0 };
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(bar_rect),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, border_w)),
        clip: None,
    });

    if !title.trim().is_empty() {
        let title_rich = if title.contains('<') { parse_markup(title) } else { RichText::plain(title) };
        let tm = measure_text_pt_with_typography(&title_rich, style.colorbar_title_pt, typography, None);
        let half_w = tm.width_pt * 0.5;
        let tx = (bar_rect.x + bar_rect.width * 0.5).clamp_or_lo(half_w + 2.0, (scene.width_pt - half_w - 2.0).max(half_w + 2.0));
        let min_ty = tm.ascent_pt.max(style.colorbar_title_pt * 0.85) + 1.0;
        let ty = (bar_rect.y - 5.0).max(min_ty).min((scene.height_pt - 2.0).max(min_ty));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: title_rich, anchor_pt: PointPt::new(tx, ty), anchor: TextAnchor::Middle, font_size_pt: style.colorbar_title_pt, rotation_deg: 0.0, color: Rgba8::BLACK,
        }));
    }

    let (lo, hi) = sanitize_linear_range(min_v, max_v, (0.0, 1.0));
    let policy = LocaleNumberPolicy::default();
    let tick_x = bar_rect.right() + 4.0;
    let avail_tick_w = (scene.width_pt - tick_x - 2.0).max(8.0);
    let fmt = |v: f64| if v.is_finite() { format_tick_markup(v, AxisScale::Linear, TickLabelFormat::Decimal, &policy) } else { String::new() };
    let ticks_raw = [(fmt(hi), bar_rect.y + 4.0), (fmt(lo * 0.5 + hi * 0.5), bar_rect.y + bar_rect.height * 0.5 + 3.0), (fmt(lo), bar_rect.bottom())];
    let max_tick_w = ticks_raw
        .iter()
        .map(|(lbl, _)| measure_text_pt_with_typography(&RichText::plain(lbl), style.colorbar_tick_pt, typography, None).width_pt)
        .fold(0.0_f64, f64::max);
    let tick_fs = if max_tick_w > avail_tick_w && max_tick_w > 0.0 {
        (style.colorbar_tick_pt * (avail_tick_w / max_tick_w)).clamp_or_lo(5.5, style.colorbar_tick_pt)
    } else {
        style.colorbar_tick_pt
    };
    let min_y = tick_fs + 1.0;
    let max_y = (scene.height_pt - 2.0).max(min_y);
    for (lbl, y) in ticks_raw {
        let fitted = super::truncate_plain_to_width_pt(&lbl, avail_tick_w, tick_fs, typography);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(fitted),
            anchor_pt: PointPt::new(tick_x.min((scene.width_pt - 2.0).max(0.0)), y.clamp_or_lo(min_y, max_y)),
            anchor: TextAnchor::Start,
            font_size_pt: tick_fs,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }
}

/// Render a figure legend from `legend` and `entries` into `scene`.
pub fn render_legend(legend: &LegendSpec, entries: &[LegendEntry], doc: &ProjectDocument, primary_id: Option<&SheetId>, scene: &mut ChartScene) {
    let info_id = resolve_paired_info_id(doc, primary_id);
    let _ = render_legend_with_placement(legend, entries, doc, info_id, LegendPlacement::default(), scene, ExportTypography::bundled_only());
}

fn auto_legend_origin(scene: &ChartScene, box_w: f64, placement: LegendPlacement) -> (f64, f64) {
    let r = scene.plot_rect_pt;
    let start_x = r.right() + placement.outside_right_offset_pt.max(0.0) + LEGEND_OUTSIDE_GAP_PT;
    if placement.outside_right && scene.width_pt - start_x + 0.5 >= box_w + LEGEND_OUTSIDE_RIGHT_BUFFER_PT {
        (start_x, r.y)
    } else if placement.outside_right {
        ((r.right() - box_w - 4.0).max(r.x + 2.0), r.y + 4.0)
    } else {
        ((r.right() - box_w - 6.0).max(r.x + 4.0), r.y + 6.0)
    }
}

fn rects_intersect_strict(a: RectPt, b: RectPt) -> bool {
    a.x < b.right() - 0.5 && a.right() > b.x + 0.5 && a.y < b.bottom() - 0.5 && a.bottom() > b.y + 0.5
}

pub(crate) fn render_legend_with_placement(
    legend: &LegendSpec,
    entries: &[LegendEntry],
    doc: &ProjectDocument,
    info_id: Option<&SheetId>,
    placement: LegendPlacement,
    scene: &mut ChartScene,
    typography: &ExportTypography,
) -> Option<RectPt> {
    if !legend.visible || entries.is_empty() {
        return None;
    }
    let mut active_entries: Vec<(&LegendEntry, String, curvebook_text::RichText)> = Vec::with_capacity(entries.len());
    let mut max_text_w = 12.0_f64;
    for entry in entries {
        let expanded = resolve_template_hooks_with_info(&entry.label, doc, info_id);
        if expanded.trim().is_empty() {
            continue;
        }
        let rich = if expanded.contains('<') || expanded.contains('\\') || expanded.contains("^{") || expanded.contains("_{") {
            parse_markup(&expanded)
        } else {
            curvebook_text::RichText::plain(&expanded)
        };
        max_text_w = max_text_w.max(measure_text_pt_with_typography(&rich, LEGEND_FONT_SIZE_PT, typography, None).width_pt);
        active_entries.push((entry, expanded, rich));
    }
    if active_entries.is_empty() {
        return None;
    }

    let mut font_size = LEGEND_FONT_SIZE_PT;
    let mut row_h = LEGEND_ROW_H_PT;
    let swatch_w = LEGEND_SWATCH_W_PT;
    let pad = LEGEND_PAD_PT;
    let mut box_w = legend_box_width_for_text(max_text_w);
    let mut use_bottom_multi = false;

    if placement.outside_right && legend.position_pt.is_none() {
        let avail_right = scene.width_pt - (scene.plot_rect_pt.right() + placement.outside_right_offset_pt.max(0.0));
        let max_outside_box_w = avail_right - (LEGEND_OUTSIDE_GAP_PT + LEGEND_OUTSIDE_RIGHT_BUFFER_PT);
        let avail_right_h = (scene.height_pt - scene.plot_rect_pt.y - 6.0).max(20.0);
        let rich_labels: Vec<RichText> = active_entries.iter().map(|(_, _, rich)| rich.clone()).collect();
        if let Some(fit) = fit_right_gutter_legend(&rich_labels, max_text_w, max_outside_box_w, avail_right_h, 0.5, typography) {
            font_size = fit.font_size;
            row_h = fit.row_h;
            box_w = fit.box_w;
        } else {
            use_bottom_multi = true;
        }
    }

    if use_bottom_multi {
        let below_off = if placement.below_axis_offset_pt > 0.0 { placement.below_axis_offset_pt } else { 34.0 };
        let by0 = (scene.plot_rect_pt.bottom() + below_off).min((scene.height_pt - 24.0).max(scene.plot_rect_pt.bottom() + 4.0));
        let avail_h = (scene.height_pt - by0 - 4.0).max(20.0);
        let plain_labels: Vec<String> = active_entries.iter().map(|(_, _, rich)| rich.plain_text()).collect();
        let plan = plan_bottom_legend_layout(&plain_labels, scene.width_pt, avail_h, typography);
        let clamped_w = plan.box_w.min((scene.width_pt - 4.0).max(0.0));
        let clamped_h = plan.box_h.min((scene.height_pt - 4.0).max(0.0));
        let bx = ((scene.width_pt - clamped_w) * 0.5).clamp_or_lo(2.0, (scene.width_pt - clamped_w - 2.0).max(2.0));
        let by_pref = (scene.height_pt - clamped_h - 4.0).max(scene.plot_rect_pt.bottom() + below_off);
        let by = by_pref.clamp_or_lo(2.0, (scene.height_pt - clamped_h - 2.0).max(2.0));
        let box_rect = RectPt::new(bx, by, clamped_w, clamped_h);

        if legend.bordered {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::rect(box_rect),
                fill: Some(FillPaint::solid(Rgba8::rgba(255, 255, 255, 235))),
                stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.8)),
                clip: None,
            });
        }
        scene.primitives.push(ScenePrimitive::PushClip { rect: box_rect });
        let bpad = 5.0;
        let col_gap = 8.0;
        let mut cur_y = by + bpad;
        for (row_idx, &row_ht) in plan.row_heights.iter().enumerate() {
            if cur_y >= box_rect.bottom() {
                break;
            }
            for col_idx in 0..plan.cols {
                let idx = row_idx * plan.cols + col_idx;
                let Some((entry, _, _)) = active_entries.get(idx) else { continue };
                let Some(lines) = plan.wrapped_lines.get(idx) else { continue };
                let sx0 = bx + bpad + (col_idx as f64) * (plan.col_w + col_gap);
                let row_cy = cur_y + row_ht * 0.5;
                emit_legend_swatch(entry, sx0, row_cy, swatch_w, placement.marker_sizing, scene);
                let line_block_top = row_cy - ((lines.len() as f64) * plan.row_line_h) * 0.5 + plan.font_size * 0.85;
                for (li, line_text) in lines.iter().enumerate() {
                    scene.primitives.push(ScenePrimitive::Text(PositionedText {
                        rich: curvebook_text::RichText::plain(line_text),
                        anchor_pt: PointPt::new(sx0 + swatch_w + LEGEND_SWATCH_TEXT_GAP_PT, line_block_top + (li as f64) * plan.row_line_h),
                        anchor: TextAnchor::Start,
                        font_size_pt: plan.font_size,
                        rotation_deg: 0.0,
                        color: Rgba8::BLACK,
                    }));
                }
            }
            cur_y += row_ht;
        }
        scene.primitives.push(ScenePrimitive::PopClip);
        if plan.font_size < LEGEND_FONT_SIZE_PT - 0.1 {
            scene
                .warnings
                .push(ChartWarning::new("legend_text_shrunk", format!("legend text scaled to {:.1} pt to fit canvas layout", plan.font_size)));
        }
        if rects_intersect_strict(box_rect, scene.plot_rect_pt) {
            scene
                .warnings
                .push(ChartWarning::new("legend_overlaps_plot", "legend box overlaps plot area because canvas height cannot fit below-axis legend"));
        }
        if box_rect.right() > scene.width_pt + 0.5 || box_rect.bottom() > scene.height_pt + 0.5 {
            scene.warnings.push(ChartWarning::new(
                "legend_layout_overflow",
                format!(
                    "legend box ({:.1}x{:.1} pt) extends outside canvas ({:.1}x{:.1} pt)",
                    box_rect.right(),
                    box_rect.bottom(),
                    scene.width_pt,
                    scene.height_pt
                ),
            ));
        }
        return Some(box_rect);
    }

    let entry_heights: Vec<f64> = active_entries.iter().map(|(_, _, rich)| legend_entry_height_pt(rich, row_h, font_size)).collect();
    let natural_h = pad * 2.0 + entry_heights.iter().sum::<f64>();
    let clamped_w = box_w.min((scene.width_pt - 4.0).max(0.0));
    let clamped_h = natural_h.min((scene.height_pt - 4.0).max(0.0));
    let (raw_bx, raw_by) = match legend.position_pt {
        Some((px, py)) if px.is_finite() && py.is_finite() => (px, py),
        Some((px, py)) => {
            scene.warnings.push(ChartWarning::new(
                "non_finite_legend_position",
                format!("ignored non-finite legend position ({px}, {py}); placed automatically"),
            ));
            auto_legend_origin(scene, clamped_w, placement)
        }
        None => auto_legend_origin(scene, clamped_w, placement),
    };
    let bx = raw_bx.clamp_or_lo(2.0, (scene.width_pt - clamped_w - 2.0).max(2.0));
    let by = raw_by.clamp_or_lo(2.0, (scene.height_pt - clamped_h - 2.0).max(2.0));
    let box_rect = RectPt::new(bx, by, clamped_w, clamped_h);
    let needs_clip = clamped_w + 0.5 < box_w || clamped_h + 0.5 < natural_h;

    if legend.bordered {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(box_rect),
            fill: Some(FillPaint::solid(Rgba8::rgba(255, 255, 255, 235))),
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.8)),
            clip: None,
        });
    }
    if needs_clip {
        scene.primitives.push(ScenePrimitive::PushClip { rect: box_rect });
    }

    let mut cur_y = by + pad;
    for ((entry, _, rich), entry_h) in active_entries.into_iter().zip(entry_heights) {
        if cur_y >= box_rect.bottom() {
            break;
        }
        let row_cy = cur_y + row_h * 0.5;
        let sx0 = bx + pad;
        emit_legend_swatch(entry, sx0, row_cy, swatch_w, placement.marker_sizing, scene);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich,
            anchor_pt: PointPt::new(sx0 + swatch_w + 6.0, row_cy + font_size * 0.34),
            anchor: TextAnchor::Start,
            font_size_pt: font_size,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        cur_y += entry_h;
    }
    if needs_clip {
        scene.primitives.push(ScenePrimitive::PopClip);
    }
    if font_size < LEGEND_FONT_SIZE_PT - 0.1 {
        scene.warnings.push(ChartWarning::new("legend_text_shrunk", format!("legend text scaled to {font_size:.1} pt to fit right gutter")));
    }
    if legend.position_pt.is_none() && rects_intersect_strict(box_rect, scene.plot_rect_pt) {
        scene.warnings.push(ChartWarning::new("legend_overlaps_plot", "legend box overlaps plot area"));
    }
    if box_rect.right() > scene.width_pt + 0.5 || box_rect.bottom() > scene.height_pt + 0.5 {
        scene.warnings.push(ChartWarning::new(
            "legend_layout_overflow",
            format!("legend box ({:.1}x{:.1} pt) extends outside canvas", box_rect.right(), box_rect.bottom()),
        ));
    }
    Some(box_rect)
}

fn emit_legend_swatch(entry: &LegendEntry, x0: f64, cy: f64, width: f64, marker_sizing: crate::markers::MarkerSizingMode, scene: &mut ChartScene) {
    if entry.is_box_swatch {
        let swatch_rect = RectPt::new(x0 + 2.0, cy - 4.0, (width - 4.0).max(6.0), 8.0);
        let stroke = entry.stroke_color.map(|c| StrokePaint::solid(c, 0.8));
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(swatch_rect),
            fill: Some(FillPaint::solid(entry.swatch_color)),
            stroke,
            clip: None,
        });
        return;
    }

    if let Some(dash) = entry.dash_style {
        let col = entry.stroke_color.unwrap_or(entry.swatch_color);
        let stroke = StrokePaint { color: col, width_pt: 1.4, dash, cap: LineCap::Butt, join: LineJoin::Miter };
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(x0, cy), PointPt::new(x0 + width, cy)),
            fill: None,
            stroke: Some(stroke),
            clip: None,
        });
    }

    if entry.marker_shape.is_some() || entry.dash_style.is_none() {
        let cx = x0 + 0.5 * width;
        let shape = entry.marker_shape.unwrap_or(MarkerShape::Circle);
        let style = MarkerStyle {
            shape,
            size_pt: 6.0,
            fill_mode: entry.marker_fill_mode,
            fill_color: entry.swatch_color,
            stroke_color: entry.stroke_color.unwrap_or(entry.swatch_color),
            stroke_width_pt: if entry.stroke_color.is_some() { 0.9 } else { 0.0 },
        };
        crate::markers::emit_marker_with_mode(&mut scene.primitives, PointPt::new(cx, cy), &style, None, marker_sizing);
    }
}

/// Shared per-scene resource budgets and decoded-image cache for graph annotations.
#[derive(Debug, Default)]
pub(crate) struct AnnotationBudget {
    pub image_pixels: u64,
    pub table_work: usize,
    pub image_cache: crate::image_decode::DecodedImageCache,
}

fn rect_is_finite_nonneg(rect: RectPt) -> bool {
    rect.x.is_finite() && rect.y.is_finite() && rect.width.is_finite() && rect.height.is_finite() && rect.width >= 0.0 && rect.height >= 0.0
}

/// Render all [`GraphAnnotation`] items (`TextBox`, `LineOrArrow`, `Shape`, `EmbeddedResultTable`,
/// `ModelEquation`, `EmbeddedImage`) onto `scene`.
pub fn render_annotations(annotations: &[GraphAnnotation], doc: &ProjectDocument, primary_id: Option<&SheetId>, scene: &mut ChartScene) {
    let info_id = resolve_paired_info_id(doc, primary_id);
    let mut budget = AnnotationBudget::default();
    let style = crate::resolve_layout_figure_style(doc);
    if let Err(err) = render_annotations_with_budget(annotations, doc, info_id, &style, &mut budget, scene, ExportTypography::bundled_only()) {
        scene.warnings.push(ChartWarning::new("embedded_table_budget_exceeded", err.to_string()));
    }
}

/// Shared graph-annotation renderer enforcing cumulative pixel, table primitive, finite-geometry,
/// and per-scene decoded-image caching budgets across all graph families.
pub(crate) fn render_annotations_with_budget(
    annotations: &[GraphAnnotation],
    doc: &ProjectDocument,
    info_id: Option<&SheetId>,
    style: &crate::ResolvedFigureStyle,
    budget: &mut AnnotationBudget,
    scene: &mut ChartScene,
    typography: &ExportTypography,
) -> Result<(), ChartError> {
    for (annotation_index, ann) in annotations.iter().enumerate() {
        let start = scene.primitives.len();
        render_one_annotation(ann, doc, info_id, style, budget, scene, typography)?;
        let end = scene.primitives.len();
        if end > start {
            scene.annotation_spans.push(crate::AnnotationPrimitiveSpan { annotation_index, primitives: start..end });
        }
    }
    Ok(())
}

fn render_one_annotation(
    ann: &GraphAnnotation,
    doc: &ProjectDocument,
    info_id: Option<&SheetId>,
    style: &crate::ResolvedFigureStyle,
    budget: &mut AnnotationBudget,
    scene: &mut ChartScene,
    typography: &ExportTypography,
) -> Result<(), ChartError> {
    match ann {
        GraphAnnotation::TextBox { bounds_pt, markdown, bordered } => {
            render_textbox_annotation((RectPt::from(*bounds_pt), markdown, *bordered), doc, info_id, style, scene, typography);
        }
        GraphAnnotation::LineOrArrow { start_pt, end_pt, arrowhead, dash, color, width_pt } => {
            render_line_or_arrow_annotation(
                &LineOrArrowParams { start_pt: *start_pt, end_pt: *end_pt, arrowhead: *arrowhead, dash: *dash, color: *color, width_pt: *width_pt },
                style,
                scene,
            );
        }
        GraphAnnotation::Shape { kind, bounds_pt, stroke_color, stroke_width_pt, dash, fill_color } => {
            render_shape_annotation(*kind, RectPt::from(*bounds_pt), *stroke_color, *stroke_width_pt, *dash, *fill_color, scene);
        }
        GraphAnnotation::EmbeddedResultTable { result_sheet_id, tab_id, bounds_pt, selected_rows, selected_cols, style } => {
            let bounds = RectPt::from(*bounds_pt);
            if !rect_is_finite_nonneg(bounds) {
                scene.warnings.push(ChartWarning::new("non_finite_annotation", "skipped EmbeddedResultTable annotation with invalid bounds"));
                return Ok(());
            }
            crate::xy::render_styled_embedded_table_with_typography(
                scene,
                doc,
                &crate::xy::EmbeddedTableDrawSpec {
                    sheet_id: result_sheet_id,
                    tab_id: tab_id.as_deref(),
                    bounds,
                    selected_rows: selected_rows.as_deref(),
                    selected_cols: selected_cols.as_deref(),
                    style,
                    missing_warning_code: "missing_embedded_result_table",
                },
                Some(&mut budget.table_work),
                typography,
            )?;
        }
        GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, mode, bounds_pt, font_size_pt, bordered } => {
            let bounds = RectPt::from(*bounds_pt);
            if !rect_is_finite_nonneg(bounds) || !font_size_pt.is_finite() || *font_size_pt <= 0.0 {
                scene.warnings.push(ChartWarning::new("non_finite_annotation", "skipped ModelEquation annotation with non-finite geometry"));
                return Ok(());
            }
            crate::equation_box::render_model_equation_annotation_with_typography(
                scene,
                doc,
                &crate::equation_box::ModelEquationParams {
                    result_sheet_id,
                    data_set_index: *data_set_index,
                    mode: *mode,
                    bounds_pt: *bounds_pt,
                    font_size_pt: *font_size_pt,
                    bordered: *bordered,
                },
                typography,
            );
        }
        GraphAnnotation::EmbeddedImage { asset_id, bounds_pt, rotation_deg, crop, border, .. } => {
            let bounds = RectPt::from(*bounds_pt);
            if !rect_is_finite_nonneg(bounds) || !rotation_deg.is_finite() {
                scene.warnings.push(ChartWarning::new("non_finite_annotation", "skipped EmbeddedImage annotation with non-finite geometry"));
                return Ok(());
            }
            crate::image_decode::emit_embedded_image_primitive_cached(
                scene,
                doc,
                &crate::image_decode::EmbeddedImageDrawSpec {
                    asset_id,
                    bounds_pt: *bounds_pt,
                    rotation_deg: *rotation_deg,
                    crop: *crop,
                    border: *border,
                    clip: None,
                    badge_override: None,
                },
                Some(&mut budget.image_pixels),
                Some(&mut budget.image_cache),
            );
        }
    }
    Ok(())
}

/// Parse a multi-line markup block once and split the styled spans into per-line [`RichText`] values.
///
/// Preserves inline styles (`<u>`, `<b>`, `<i>`, colors, scripts) across line breaks and matches
/// `str::lines()` trailing-newline handling.
pub(crate) fn parse_multiline_markup(body: &str) -> Vec<RichText> {
    let mut lines = split_rich_text_lines(&parse_markup(body));
    if lines.len() > 1 && lines.last().is_some_and(RichText::is_empty) && (body.ends_with('\n') || body.ends_with('\r')) {
        lines.pop();
    }
    lines
}

fn render_textbox_annotation(
    (raw_rect, markdown, bordered): (RectPt, &str, bool),
    doc: &ProjectDocument,
    info_id: Option<&SheetId>,
    style: &crate::ResolvedFigureStyle,
    scene: &mut ChartScene,
    typography: &ExportTypography,
) {
    if !rect_is_finite_nonneg(raw_rect) {
        scene.warnings.push(ChartWarning::new("non_finite_annotation", "skipped TextBox annotation with non-finite bounds"));
        return;
    }
    let has_box = raw_rect.width > 0.0 && raw_rect.height > 0.0;
    let rect = if has_box {
        let cw = raw_rect.width.min(scene.width_pt.max(0.0));
        let ch = raw_rect.height.min(scene.height_pt.max(0.0));
        let cx = raw_rect.x.clamp_or_lo(0.0, (scene.width_pt - cw).max(0.0));
        let cy = raw_rect.y.clamp_or_lo(0.0, (scene.height_pt - ch).max(0.0));
        RectPt::new(cx, cy, cw, ch)
    } else {
        RectPt::new(raw_rect.x.clamp_or_lo(2.0, (scene.width_pt - 2.0).max(2.0)), raw_rect.y.clamp_or_lo(2.0, (scene.height_pt - 2.0).max(2.0)), 0.0, 0.0)
    };
    if bordered && has_box {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(rect),
            fill: Some(FillPaint::solid(Rgba8::rgba(255, 255, 255, 240))),
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, style.border_pt)),
            clip: None,
        });
    }
    let expanded = resolve_template_hooks_with_info(markdown, doc, info_id);
    let (align, explicit_size, body) = parse_text_box_directives(&expanded);
    let font_size = explicit_size.unwrap_or(style.annotation_pt);
    let line_h = font_size * 1.3;
    let (anchor_x, anchor) = match align {
        TextBoxAlign::Left => (rect.x + 4.0, TextAnchor::Start),
        TextBoxAlign::Center => (rect.x + rect.width * 0.5, TextAnchor::Middle),
        TextBoxAlign::Right => (rect.x + (rect.width - 4.0).max(0.0), TextAnchor::End),
    };
    let max_inner_w = (rect.width - 8.0).max(12.0);
    let max_lines = if has_box { ((rect.height - 4.0).max(line_h) / line_h).ceil() as usize } else { usize::MAX };
    let mut display_lines: Vec<RichText> = Vec::new();
    for rich in parse_multiline_markup(body) {
        if has_box && measure_text_pt_with_typography(&rich, font_size, typography, None).width_pt > max_inner_w {
            let rem = max_lines.saturating_sub(display_lines.len()).max(1);
            for wrapped in super::wrap_plain_lines_bounded(&rich.plain_text(), max_inner_w, rem, font_size, typography) {
                display_lines.push(RichText::plain(wrapped));
            }
        } else {
            display_lines.push(rich);
        }
    }
    if has_box {
        scene.primitives.push(ScenePrimitive::PushClip { rect });
    }
    for (idx, rich) in display_lines.into_iter().enumerate() {
        let y_pt = rect.y + 4.0 + font_size + (idx as f64) * line_h;
        if has_box && y_pt > rect.bottom() {
            break;
        }
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich,
            anchor_pt: PointPt::new(anchor_x, y_pt),
            anchor,
            font_size_pt: font_size,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }
    if has_box {
        scene.primitives.push(ScenePrimitive::PopClip);
    }
}

/// Draw a single-headed arrow from `start` to `end` using the shared `F2.12` proportions:
/// filled triangular head `5.5 × 4.5` stem widths (length at least `3.0 pt` and at most `60%` of
/// total length), with the stem terminated cleanly at the head base (`LineCap::Butt`) so zero stem
/// ink protrudes past the tip.
pub fn draw_arrow(
    primitives: &mut Vec<ScenePrimitive>,
    start: PointPt,
    end: PointPt,
    color: Rgba8,
    stem_width_pt: f64,
    dash: LineDashStyle,
    clip: Option<RectPt>,
) {
    if !start.x.is_finite() || !start.y.is_finite() || !end.x.is_finite() || !end.y.is_finite() {
        return;
    }
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let total_len = dx.hypot(dy);
    if !total_len.is_finite() || total_len <= 1e-6 {
        return;
    }
    let w = if stem_width_pt.is_finite() && stem_width_pt > 0.0 { stem_width_pt } else { 1.0 };
    let ux = dx / total_len;
    let uy = dy / total_len;
    let nx = -uy;
    let ny = ux;

    let head_len = (5.5 * w).max(3.0).min(0.60 * total_len);
    let half_w = 0.5 * (4.5 * w);
    let base = PointPt::new(end.x - ux * head_len, end.y - uy * head_len);

    if total_len > head_len + 1e-9 {
        let stroke = StrokePaint { color, width_pt: w, dash, cap: LineCap::Butt, join: LineJoin::Miter };
        primitives.push(ScenePrimitive::Path { path: Path2D::line(start, base), fill: None, stroke: Some(stroke), clip });
    }

    let head = Path2D {
        commands: vec![
            PathCmd::MoveTo(end),
            PathCmd::LineTo(PointPt::new(base.x + nx * half_w, base.y + ny * half_w)),
            PathCmd::LineTo(PointPt::new(base.x - nx * half_w, base.y - ny * half_w)),
            PathCmd::Close,
        ],
    };
    primitives.push(ScenePrimitive::Path { path: head, fill: Some(FillPaint::solid(color)), stroke: None, clip });
}

struct LineOrArrowParams {
    start_pt: (f64, f64),
    end_pt: (f64, f64),
    arrowhead: bool,
    dash: LineDashStyle,
    color: Rgba8,
    width_pt: Option<f64>,
}

fn render_line_or_arrow_annotation(params: &LineOrArrowParams, style: &crate::ResolvedFigureStyle, scene: &mut ChartScene) {
    let LineOrArrowParams { start_pt, end_pt, arrowhead, dash, color, width_pt } = *params;
    if !start_pt.0.is_finite() || !start_pt.1.is_finite() || !end_pt.0.is_finite() || !end_pt.1.is_finite() {
        scene.warnings.push(ChartWarning::new("non_finite_annotation", "skipped LineOrArrow annotation with non-finite coordinates"));
        return;
    }
    if width_pt.is_some_and(|w| !w.is_finite() || w <= 0.0) {
        scene.warnings.push(ChartWarning::new("non_finite_annotation", "skipped LineOrArrow annotation with invalid width_pt"));
        return;
    }
    let p0 = PointPt::new(start_pt.0, start_pt.1);
    let p1 = PointPt::new(end_pt.0, end_pt.1);
    let resolved_w = width_pt.unwrap_or(style.arrow_pt);

    if !arrowhead {
        let stroke = StrokePaint { color, width_pt: resolved_w, dash, cap: LineCap::Round, join: LineJoin::Round };
        scene.primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(stroke), clip: None });
        return;
    }

    if style.profile == curvebook_doc::FigureStyleProfile::LegacyV1 && width_pt.is_none() {
        // Preserve pre-R24.5 saved arrow geometry under F2.11.
        let stroke = StrokePaint { color, width_pt: style.arrow_pt, dash, cap: LineCap::Round, join: LineJoin::Round };
        scene.primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(stroke), clip: None });
        let dx = p1.x - p0.x;
        let dy = p1.y - p0.y;
        let len = (dx * dx + dy * dy).sqrt();
        if len > 1e-6 {
            let ux = dx / len;
            let uy = dy / len;
            let nx = -uy;
            let ny = ux;
            let head_len = 7.0_f64.min(len * 0.6);
            let half_w = 3.0_f64;
            let base_x = p1.x - ux * head_len;
            let base_y = p1.y - uy * head_len;
            let head = Path2D {
                commands: vec![
                    PathCmd::MoveTo(p1),
                    PathCmd::LineTo(PointPt::new(base_x + nx * half_w, base_y + ny * half_w)),
                    PathCmd::LineTo(PointPt::new(base_x - nx * half_w, base_y - ny * half_w)),
                    PathCmd::Close,
                ],
            };
            scene.primitives.push(ScenePrimitive::Path { path: head, fill: Some(FillPaint::solid(color)), stroke: None, clip: None });
        }
        return;
    }

    draw_arrow(&mut scene.primitives, p0, p1, color, resolved_w, dash, None);
}

fn render_shape_annotation(
    kind: AnnotationShapeKind,
    rect: RectPt,
    stroke_color: Rgba8,
    stroke_width_pt: f64,
    dash: LineDashStyle,
    fill_color: Option<Rgba8>,
    scene: &mut ChartScene,
) {
    if !rect_is_finite_nonneg(rect) || !stroke_width_pt.is_finite() || stroke_width_pt < 0.0 {
        scene.warnings.push(ChartWarning::new("non_finite_annotation", "skipped Shape annotation with non-finite geometry"));
        return;
    }
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    let path = match kind {
        AnnotationShapeKind::Rectangle => Path2D::rect(rect),
        AnnotationShapeKind::RoundedRectangle => rounded_rect_path(rect),
        AnnotationShapeKind::Ellipse => ellipse_path(rect),
    };
    let fill = fill_color.map(FillPaint::solid);
    let stroke = (stroke_width_pt.is_finite() && stroke_width_pt > 0.0).then_some(StrokePaint {
        color: stroke_color,
        width_pt: stroke_width_pt,
        dash,
        cap: LineCap::Butt,
        join: LineJoin::Miter,
    });
    scene.primitives.push(ScenePrimitive::Path { path, fill, stroke, clip: None });
}

fn rounded_rect_path(r: RectPt) -> Path2D {
    let rad = crate::clamp_f64_safe(r.width.min(r.height) * 0.15, 1.0, 8.0);
    let x0 = r.x;
    let x1 = r.right();
    let y0 = r.y;
    let y1 = r.bottom();
    Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(x0 + rad, y0)),
            PathCmd::LineTo(PointPt::new(x1 - rad, y0)),
            PathCmd::QuadTo { control: PointPt::new(x1, y0), to: PointPt::new(x1, y0 + rad) },
            PathCmd::LineTo(PointPt::new(x1, y1 - rad)),
            PathCmd::QuadTo { control: PointPt::new(x1, y1), to: PointPt::new(x1 - rad, y1) },
            PathCmd::LineTo(PointPt::new(x0 + rad, y1)),
            PathCmd::QuadTo { control: PointPt::new(x0, y1), to: PointPt::new(x0, y1 - rad) },
            PathCmd::LineTo(PointPt::new(x0, y0 + rad)),
            PathCmd::QuadTo { control: PointPt::new(x0, y0), to: PointPt::new(x0 + rad, y0) },
            PathCmd::Close,
        ],
    }
}

/// Format an arbitrary slice of [`ChartWarning`] entries into a deterministic diagnostic report line.
#[must_use]
pub fn summarize_warnings(warnings: &[ChartWarning]) -> String {
    let mut out = String::new();
    for (idx, w) in warnings.iter().enumerate() {
        if idx > 0 {
            out.push_str("; ");
        }
        let _ = write!(out, "[{}] {}", w.code, w.message);
    }
    out
}
