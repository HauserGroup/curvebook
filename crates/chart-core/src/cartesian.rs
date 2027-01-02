//! Neutral shared cartesian margin, label measurement, and embedded sheet-grid helpers.
//!
//! Kept independent of `xy` and `survival_cat` so cartesian compilers share one acyclic
//! margin/grid foundation without circular module imports.

use curvebook_doc::{
    AspectMode, DataSheet, DiagnosticPlotKind, FigureStyleProfile, FramePreset, GraphKind, GraphSheet, GraphSpec, ProjectDocument, ResultCell,
    ResultTab, SheetId, TableArchetype,
};
use curvebook_math::AxisScale;
use curvebook_text::{
    ExportTypography, LocaleNumberPolicy, RichText, format_axis_tick, measure_text_pt_with_typography, metrics::split_rich_text_lines, parse_markup,
};

use crate::scene::{ChartScene, RectPt};

/// Threshold in degrees beyond which rotated X-axis tick labels reserve extra bottom margin.
pub(crate) const ROTATED_X_TICK_ANGLE_THRESHOLD_DEG: f64 = 15.0;

/// Build a semantic group identifier `"series-<1-based-index>"` or `"series-<1-based-index>-<slug>"`
/// from a zero-based series index and optional human-readable label.
pub(crate) fn series_group_id(index: usize, label: &str) -> String {
    let one_based = index.saturating_add(1);
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
            if slug.len() >= 32 {
                break;
            }
        } else if !slug.is_empty() && !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() { format!("series-{one_based}") } else { format!("series-{one_based}-{slug}") }
}

/// Margin calculation hints for dynamic `plot_rect_pt` sizing.
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct PlotMarginConfig {
    pub extra_top_pt: f64,
    pub extra_bottom_pt: f64,
    pub extra_left_pt: f64,
    pub min_left_pt: f64,
    pub extra_right_pt: f64,
    pub min_right_pt: f64,
    pub has_legend: bool,
    pub legend_box_width_pt: Option<f64>,
    pub has_colorbar: bool,
    pub suppress_y_axis_labels: bool,
    pub x_ticks_measured: bool,
    pub style_override: Option<crate::ResolvedFigureStyle>,
}

impl Default for PlotMarginConfig {
    fn default() -> Self {
        Self {
            extra_top_pt: 0.0,
            extra_bottom_pt: 0.0,
            extra_left_pt: 0.0,
            min_left_pt: 0.0,
            extra_right_pt: 0.0,
            min_right_pt: 0.0,
            has_legend: false,
            legend_box_width_pt: None,
            has_colorbar: false,
            suppress_y_axis_labels: false,
            x_ticks_measured: false,
            style_override: None,
        }
    }
}

/// Resolve a [`crate::ResolvedFigureStyle`] from `doc` when available, or from `spec.figure_style`.
pub(crate) fn resolve_style_for_spec(spec: &GraphSpec, doc: Option<&ProjectDocument>) -> crate::ResolvedFigureStyle {
    if let Some(d) = doc {
        return crate::resolve_figure_style(d, spec);
    }
    let mut style = match spec.figure_style.profile {
        curvebook_doc::FigureStyleProfile::UnifiedV1 => crate::figure_style::UNIFIED_V1_STYLE,
        curvebook_doc::FigureStyleProfile::LegacyV1 => crate::figure_style::legacy_figure_style_for_family(spec.kind),
    };
    style.apply_overrides(&spec.figure_style);
    style
}

/// Count non-empty display lines in a title/label string (at least 1 when non-blank).
pub(crate) fn title_line_count(raw: &str) -> usize {
    if raw.trim().is_empty() {
        return 0;
    }
    let rich = if raw.contains('<') { parse_markup(raw) } else { RichText::plain(raw) };
    split_rich_text_lines(&rich).len().max(1)
}

/// Measure `(left_ext, right_ext, bottom_ext)` in points relative to `(x_pt, spine_y)` for an X tick label.
pub(crate) fn x_tick_extents_pt(
    rich: &RichText,
    font_size_pt: f64,
    rotation_deg: f64,
    anchor: crate::scene::TextAnchor,
    label_y_offset_pt: f64,
    typography: &ExportTypography,
) -> (f64, f64, f64) {
    let lines = split_rich_text_lines(rich);
    let line_step = font_size_pt * 1.20;
    let rad = if rotation_deg.is_finite() { rotation_deg.to_radians() } else { 0.0 };
    let (sin_a, cos_a) = rad.sin_cos();
    let mut min_x = 0.0_f64;
    let mut max_x = 0.0_f64;
    let mut max_y = 0.0_f64;
    for (line_idx, line) in lines.iter().enumerate() {
        if line.plain_text().trim().is_empty() {
            continue;
        }
        let m = measure_text_pt_with_typography(line, font_size_pt, typography, None);
        let baseline_y = (line_idx as f64) * line_step;
        let (lx0, lx1) = match anchor {
            crate::scene::TextAnchor::Start => (0.0, m.width_pt),
            crate::scene::TextAnchor::Middle => (-0.5 * m.width_pt, 0.5 * m.width_pt),
            crate::scene::TextAnchor::End => (-m.width_pt, 0.0),
        };
        for lx in [lx0, lx1] {
            for ly in [baseline_y - m.ascent_pt, baseline_y + m.descent_pt] {
                let wx = lx * cos_a - ly * sin_a;
                let wy = label_y_offset_pt + lx * sin_a + ly * cos_a;
                min_x = min_x.min(wx);
                max_x = max_x.max(wx);
                max_y = max_y.max(wy);
            }
        }
    }
    ((-min_x).max(0.0), max_x.max(0.0), max_y.max(0.0))
}

/// Estimate extra bottom margin for rotated X ticks when individual tick labels are not provided.
pub(crate) fn fallback_rotated_x_tick_extra_pt(tick_angle_deg: f64, tick_font_pt: f64) -> f64 {
    if !tick_angle_deg.is_finite() || tick_angle_deg.abs() <= ROTATED_X_TICK_ANGLE_THRESHOLD_DEG {
        return 0.0;
    }
    let rad = tick_angle_deg.abs().min(90.0).to_radians();
    let est_label_w = tick_font_pt * 4.5;
    (est_label_w * rad.sin() + 0.35 * tick_font_pt * rad.cos() - 3.0).max(16.0)
}

/// Clamp `plot_rect_pt` inside `[0, canvas_w] x [0, canvas_h]` while scaling margins proportionally
/// on very small canvases so reserved margins are never crushed off-canvas.
pub(crate) fn clamp_plot_rect(canvas_w: f64, canvas_h: f64, mut left: f64, mut top: f64, mut right: f64, mut bottom: f64) -> RectPt {
    let cw = if canvas_w.is_finite() { canvas_w.max(0.0) } else { 0.0 };
    let ch = if canvas_h.is_finite() { canvas_h.max(0.0) } else { 0.0 };
    left = if left.is_finite() { left.max(0.0) } else { 0.0 };
    right = if right.is_finite() { right.max(0.0) } else { 0.0 };
    top = if top.is_finite() { top.max(0.0) } else { 0.0 };
    bottom = if bottom.is_finite() { bottom.max(0.0) } else { 0.0 };
    let min_plot_w = 24.0_f64.min(cw);
    let min_plot_h = 24.0_f64.min(ch);
    let max_lr = (cw - min_plot_w).max(0.0);
    if left + right > max_lr && (left + right) > 0.0 {
        let scale = max_lr / (left + right);
        left *= scale;
        right *= scale;
    }
    let max_tb = (ch - min_plot_h).max(0.0);
    if top + bottom > max_tb && (top + bottom) > 0.0 {
        let scale = max_tb / (top + bottom);
        top *= scale;
        bottom *= scale;
    }
    RectPt::new(left, top, (cw - left - right).max(0.0), (ch - top - bottom).max(0.0))
}

/// Measure `(extra_left_pt, extra_right_pt, extra_bottom_pt)` needed for a slice of mapped X ticks
/// `(x_offset_from_plot_left_pt, label)` inside an estimated plot width.
pub(crate) fn measure_mapped_x_tick_margins_pt(
    mapped_ticks: &[(f64, &str)],
    plot_width_est_pt: f64,
    eff_angle_deg: f64,
    tick_font_pt: f64,
    typography: &ExportTypography,
) -> (f64, f64, f64) {
    if mapped_ticks.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let rotated = eff_angle_deg.abs() > ROTATED_X_TICK_ANGLE_THRESHOLD_DEG;
    let anchor = if rotated { crate::scene::TextAnchor::End } else { crate::scene::TextAnchor::Middle };
    let label_y_off = if rotated { 10.0 } else { 13.0 };
    let base_horiz_drop = 13.0 + 0.35 * tick_font_pt;
    let pw = plot_width_est_pt.max(24.0);
    let mut extra_left = 0.0_f64;
    let mut extra_right = 0.0_f64;
    let mut max_bottom = 0.0_f64;
    for &(x_off, lbl) in mapped_ticks {
        let rich = if lbl.contains('<') { parse_markup(lbl) } else { RichText::plain(lbl) };
        let (left_ext, right_ext, bottom_ext) = x_tick_extents_pt(&rich, tick_font_pt, eff_angle_deg, anchor, label_y_off, typography);
        extra_left = extra_left.max((left_ext - x_off).max(0.0));
        extra_right = extra_right.max((right_ext - (pw - x_off)).max(0.0));
        max_bottom = max_bottom.max(bottom_ext);
    }
    let extra_bottom = (max_bottom - base_horiz_drop).max(0.0);
    (extra_left, extra_right, extra_bottom)
}

/// Map categorical `(value, label)` tick positions into `[0, plot_width_est_pt]` for margin estimation.
pub(crate) fn map_categorical_x_preview(plot_width_est_pt: f64, tick_positions: &[(f64, String)]) -> Vec<(f64, &str)> {
    let min_x = tick_positions.iter().map(|(x, _)| *x).fold(f64::INFINITY, f64::min);
    let max_x = tick_positions.iter().map(|(x, _)| *x).fold(f64::NEG_INFINITY, f64::max);
    let span = (max_x - min_x + 1.0).max(1.0);
    let pw = plot_width_est_pt.max(24.0);
    tick_positions.iter().map(|(x, lbl)| (((x - (min_x - 0.5)) / span) * pw, lbl.as_str())).collect()
}

/// Compute a canvas/plot-safe `(anchor_pt, anchor)` for an axis threshold label, flipping vertical
/// X-axis threshold labels to the left of the line when they would overflow `plot_rect.right()`.
pub(crate) fn place_threshold_label(
    plot_rect: RectPt,
    pos: f64,
    is_x: bool,
    rich: &RichText,
    font_size_pt: f64,
    typography: &ExportTypography,
) -> (crate::scene::PointPt, crate::scene::TextAnchor) {
    let m = measure_text_pt_with_typography(rich, font_size_pt, typography, None);
    let r = plot_rect;
    if is_x {
        let min_y = r.y + m.ascent_pt.max(font_size_pt * 0.8) + 1.0;
        let max_y = (r.bottom() - m.descent_pt - 1.0).max(min_y);
        let y = (r.y + 10.0).max(min_y).min(max_y);
        if pos + 3.0 + m.width_pt <= r.right() - 2.0 {
            (crate::scene::PointPt::new(pos + 3.0, y), crate::scene::TextAnchor::Start)
        } else if pos - 3.0 - m.width_pt >= r.x + 2.0 {
            (crate::scene::PointPt::new(pos - 3.0, y), crate::scene::TextAnchor::End)
        } else {
            let max_x = (r.right() - 2.0 - m.width_pt).max(r.x + 2.0);
            let x = (pos + 3.0).min(max_x).max(r.x + 2.0);
            (crate::scene::PointPt::new(x, y), crate::scene::TextAnchor::Start)
        }
    } else {
        let min_y = r.y + m.ascent_pt.max(font_size_pt * 0.8) + 1.0;
        let max_y = (r.bottom() - m.descent_pt - 1.0).max(min_y);
        let y_above = pos - 3.0;
        let y = if y_above >= min_y { y_above.min(max_y) } else { (pos + 3.0 + m.ascent_pt).max(min_y).min(max_y) };
        let x = (r.right() - 4.0).max(r.x + m.width_pt + 2.0).min(r.right() - 2.0);
        (crate::scene::PointPt::new(x, y), crate::scene::TextAnchor::End)
    }
}

/// Clamp a rotated Y2 axis title's X anchor so it stays inside `[r.right() + 4, canvas_w - 2]`.
pub(crate) fn clamp_y2_title_x(
    plot_right: f64,
    canvas_w: f64,
    default_offset_pt: f64,
    rich: &RichText,
    font_size_pt: f64,
    typography: &ExportTypography,
) -> f64 {
    let (left_ext, _right_ext) = y_title_horizontal_extents_pt(rich, font_size_pt, typography);
    // At +90 deg rotation, local -y (ascent = left_ext) points in +x (rightward toward canvas edge).
    let max_x = (canvas_w - left_ext - 2.0).max(plot_right + 4.0).min((canvas_w - 2.0).max(0.0));
    (plot_right + default_offset_pt).min(max_x)
}

pub(crate) fn y_tick_left_extent_pt(rich: &RichText, font_size_pt: f64, rotation_deg: f64, typography: &ExportTypography) -> f64 {
    let lines = split_rich_text_lines(rich);
    let line_step = font_size_pt * 1.20;
    let rad = if rotation_deg.is_finite() { rotation_deg.to_radians() } else { 0.0 };
    let (sin_a, cos_a) = rad.sin_cos();
    let mut min_dx = 0.0_f64;
    for (line_idx, line) in lines.iter().enumerate() {
        if line.plain_text().trim().is_empty() {
            continue;
        }
        let m = measure_text_pt_with_typography(line, font_size_pt, typography, None);
        let baseline_y = (line_idx as f64) * line_step;
        for lx in [-m.width_pt, 0.0] {
            for ly in [baseline_y - m.ascent_pt, baseline_y + m.descent_pt] {
                let wx = lx * cos_a - ly * sin_a;
                min_dx = min_dx.min(wx);
            }
        }
    }
    (-min_dx).max(0.0)
}

pub(crate) fn y_title_horizontal_extents_pt(rich: &RichText, font_size_pt: f64, typography: &ExportTypography) -> (f64, f64) {
    let lines = split_rich_text_lines(rich);
    let line_step = font_size_pt * 1.20;
    let mut min_ly = 0.0_f64;
    let mut max_ly = 0.0_f64;
    for (line_idx, line) in lines.iter().enumerate() {
        if line.plain_text().trim().is_empty() {
            continue;
        }
        let m = measure_text_pt_with_typography(line, font_size_pt, typography, None);
        let baseline_y = (line_idx as f64) * line_step;
        min_ly = min_ly.min(baseline_y - m.ascent_pt);
        max_ly = max_ly.max(baseline_y + m.descent_pt);
    }
    ((-min_ly).max(0.0), max_ly.max(0.0))
}

/// Compute `(left_margin_pt, max_y_tick_width_pt)` from formatted Y tick labels and an optional
/// expanded Y-axis title using `style`.
pub(crate) fn compute_y_left_margin_pt_with_style(
    spec: &GraphSpec,
    style: &crate::ResolvedFigureStyle,
    y_ticks: &[(f64, String)],
    y_title_override: Option<&str>,
    measure_tick_labels: bool,
    suppress_y_axis_labels: bool,
    typography: &ExportTypography,
) -> (f64, f64) {
    let tick_pt = if style.tick_pt.is_finite() && style.tick_pt > 0.0 { style.tick_pt } else { 8.5 };
    let axis_title_pt = if style.axis_title_pt.is_finite() && style.axis_title_pt > 0.0 { style.axis_title_pt } else { 10.0 };
    let max_y_w = if !suppress_y_axis_labels && measure_tick_labels {
        y_ticks
            .iter()
            .map(|(_, lbl)| {
                let rich = if lbl.contains('<') { parse_markup(lbl) } else { RichText::plain(lbl) };
                y_tick_left_extent_pt(&rich, tick_pt, spec.y_axis.tick_angle_deg, typography)
            })
            .fold(0.0_f64, f64::max)
    } else {
        0.0
    };
    let y_title = y_title_override.unwrap_or(&spec.y_axis.title);
    let has_y_title = !y_title.trim().is_empty();
    let spine_offset = if matches!(spec.frame_preset, FramePreset::OffsetRangeTufte) { style.spacing_sm_pt } else { 0.0 };
    let title_clearance = if !suppress_y_axis_labels && has_y_title {
        let title_rich = parse_markup(y_title);
        let (title_left_ext, title_right_ext) = y_title_horizontal_extents_pt(&title_rich, axis_title_pt, typography);
        let title_x = (title_left_ext + 3.0).max(14.0);
        title_x + title_right_ext + style.spacing_sm_pt
    } else {
        style.spacing_sm_pt
    };
    let y_title_space = if !suppress_y_axis_labels && has_y_title { (5.0 + axis_title_pt).max(15.0) } else { 0.0 };
    let measured_left = title_clearance + spine_offset + 6.5 + max_y_w;
    let legacy_left = max_y_w + y_title_space + 16.0;
    let left_base = if suppress_y_axis_labels { 20.0 } else { measured_left.max(legacy_left).max(38.0) };
    (left_base, max_y_w)
}

/// Extra margin needs derived from rotated categorical X-axis tick labels.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CategoricalXMarginNeeds {
    pub extra_bottom_pt: f64,
    pub min_left_pt: f64,
    pub extra_right_pt: f64,
}

/// Smallest type that names of groups are set in to keep them apart: the print minimum of the preflight.
const MIN_NAME_PT: f64 = 5.0;

/// Determine whether horizontal categorical X-axis tick labels would collide and, if so,
/// compute an automatic rotation angle (degrees, negative = slanted down-left) and the resulting
/// vertical descent below the X spine in points. The third value is the type size: upright names that
/// stand closer than their type is high get smaller type, down to [`MIN_NAME_PT`].
pub(crate) fn resolve_categorical_x_tick_layout(
    axis_angle_deg: f64,
    show_tick_labels: bool,
    mapped_ticks: &[(f64, &str)],
    tick_font_pt: f64,
    legacy_v1: bool,
    typography: &ExportTypography,
) -> (f64, f64, f64) {
    if !show_tick_labels || mapped_ticks.is_empty() {
        return (axis_angle_deg, 0.0, tick_font_pt);
    }
    let mut font_pt = tick_font_pt;
    let mut items: Vec<(f64, f64, f64)> = mapped_ticks
        .iter()
        .map(|&(x_pt, lbl)| {
            let m = measure_text_pt_with_typography(&RichText::plain(lbl), tick_font_pt, typography, None);
            (x_pt, m.width_pt, m.descent_pt)
        })
        .collect();
    items.sort_by(|a, b| a.0.total_cmp(&b.0));

    let max_w = items.iter().map(|&(_, w, _)| w).fold(0.0_f64, f64::max);
    let max_desc = items.iter().map(|&(_, _, d)| d).fold(0.35 * tick_font_pt, f64::max);
    let mut eff_angle = if axis_angle_deg.is_finite() { axis_angle_deg } else { 0.0 };

    if !legacy_v1 && eff_angle.abs() <= 1.0 && items.len() >= 2 {
        let mut collides = false;
        let mut min_dx = f64::INFINITY;
        for win in items.windows(2) {
            if let (Some(&(x0, w0, _)), Some(&(x1, w1, _))) = (win.first(), win.get(1)) {
                let dx = (x1 - x0).abs();
                if dx > 1e-6 {
                    min_dx = min_dx.min(dx);
                }
                if x0 + 0.5 * w0 + 3.0 > x1 - 0.5 * w1 {
                    collides = true;
                }
            }
        }
        if collides {
            let need_perp = tick_font_pt + 2.0;
            if min_dx * 35.0_f64.to_radians().sin() >= need_perp {
                eff_angle = -35.0;
            } else if min_dx * 45.0_f64.to_radians().sin() >= need_perp {
                eff_angle = -45.0;
            } else if min_dx * 60.0_f64.to_radians().sin() >= 0.8 * tick_font_pt {
                eff_angle = -60.0;
            } else {
                eff_angle = -90.0;
                font_pt = tick_font_pt.min((min_dx / 0.95).max(MIN_NAME_PT));
            }
        }
    }

    let drop_pt = if eff_angle.abs() > ROTATED_X_TICK_ANGLE_THRESHOLD_DEG {
        let rad = eff_angle.abs().min(90.0).to_radians();
        10.0 + max_w * (font_pt / tick_font_pt) * rad.sin() + max_desc * rad.cos()
    } else {
        13.0 + max_desc
    };
    (eff_angle, drop_pt, font_pt)
}

/// Estimate extra bottom and left margin needed when categorical X-axis labels are rotated
/// (either explicitly via `x_axis.tick_angle_deg` or automatically to avoid colliding).
pub(crate) fn estimate_categorical_x_margins_pt(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    plot_width_est_pt: f64,
    tick_positions: &[(f64, String)],
    typography: &ExportTypography,
) -> CategoricalXMarginNeeds {
    let plot_w = plot_width_est_pt.max(24.0);
    mapped_categorical_x_margins_pt(graph, doc, plot_w, &map_categorical_x_preview(plot_w, tick_positions), typography)
}

/// [`estimate_categorical_x_margins_pt`] for labels whose places in `[0, plot_w]` are known.
pub(crate) fn mapped_categorical_x_margins_pt(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    plot_w: f64,
    mapped: &[(f64, &str)],
    typography: &ExportTypography,
) -> CategoricalXMarginNeeds {
    if !graph.spec.x_axis.show_tick_labels || mapped.is_empty() {
        return CategoricalXMarginNeeds::default();
    }
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let (eff_angle, drop_pt, name_pt) =
        resolve_categorical_x_tick_layout(graph.spec.x_axis.tick_angle_deg, true, mapped, style.tick_pt, legacy_v1, typography);
    let (over_l, extra_right_pt, _) = measure_mapped_x_tick_margins_pt(mapped, plot_w, eff_angle, name_pt, typography);
    if eff_angle.abs() <= ROTATED_X_TICK_ANGLE_THRESHOLD_DEG {
        return CategoricalXMarginNeeds { extra_bottom_pt: 0.0, min_left_pt: if over_l > 0.0 { over_l + 2.0 } else { 0.0 }, extra_right_pt };
    }
    let spine_offset = if matches!(graph.spec.frame_preset, FramePreset::OffsetRangeTufte) { 4.0 } else { 0.0 };
    let base_bottom_no_title = (19.5 + style.tick_pt).max(28.0);
    let extra_bottom_pt = (spine_offset + drop_pt + 4.0 - base_bottom_no_title).max(0.0);

    let mut min_left_pt = if over_l > 0.0 { over_l + 2.0 } else { 0.0 };
    if eff_angle < -ROTATED_X_TICK_ANGLE_THRESHOLD_DEG {
        let rad = eff_angle.abs().min(90.0).to_radians();
        let (sin_a, cos_a) = rad.sin_cos();
        for &(rel_x, lbl) in mapped {
            let m = measure_text_pt_with_typography(&RichText::plain(lbl), style.tick_pt, typography, None);
            let left_ext = m.width_pt * cos_a + m.ascent_pt * sin_a;
            let needed_left = left_ext - rel_x + 4.0;
            if needed_left > min_left_pt {
                min_left_pt = needed_left;
            }
        }
    }
    CategoricalXMarginNeeds { extra_bottom_pt, min_left_pt, extra_right_pt }
}

/// Adjust `scene.plot_rect_pt` dynamically from formatted Y tick label widths, Y axis title extent, and chrome budgets.
#[doc(hidden)]
pub fn update_plot_rect_for_labels(
    scene: &mut ChartScene,
    spec: &GraphSpec,
    y_ticks: &[(f64, String)],
    cfg: PlotMarginConfig,
    typography: &ExportTypography,
) -> f64 {
    update_plot_rect_for_labels_with_y_title(scene, spec, y_ticks, None, cfg, typography)
}

/// Adjust `scene.plot_rect_pt` dynamically with an optional pre-expanded `y_title_override`.
pub(crate) fn update_plot_rect_for_labels_with_y_title(
    scene: &mut ChartScene,
    spec: &GraphSpec,
    y_ticks: &[(f64, String)],
    y_title_override: Option<&str>,
    cfg: PlotMarginConfig,
    typography: &ExportTypography,
) -> f64 {
    let style = cfg.style_override.unwrap_or_else(|| resolve_style_for_spec(spec, None));
    let layout_ov = crate::scene::active_layout_overrides();
    if let Some(override_rect) = layout_ov.plot_rect_override {
        let cw = if scene.width_pt.is_finite() { scene.width_pt.max(0.0) } else { 0.0 };
        let ch = if scene.height_pt.is_finite() { scene.height_pt.max(0.0) } else { 0.0 };
        scene.plot_rect_pt = RectPt::new(
            override_rect.x.max(0.0).min(cw),
            override_rect.y.max(0.0).min(ch),
            override_rect.width.max(0.0).min((cw - override_rect.x.max(0.0)).max(0.0)),
            override_rect.height.max(0.0).min((ch - override_rect.y.max(0.0)).max(0.0)),
        );
        return 0.0;
    }

    let suppression = crate::scene::active_axis_label_suppression();
    let suppress_left_protrusion =
        cfg.suppress_y_axis_labels || (layout_ov.use_suppressed_protrusions && suppression.suppress_y_title && suppression.suppress_y_tick_labels);
    let suppress_bottom_protrusion = layout_ov.use_suppressed_protrusions && suppression.suppress_x_title && suppression.suppress_x_tick_labels;

    let (left_base, max_y_w) = compute_y_left_margin_pt_with_style(
        spec,
        &style,
        y_ticks,
        y_title_override,
        spec.y_axis.show_tick_labels,
        suppress_left_protrusion,
        typography,
    );
    let left = if layout_ov.use_suppressed_protrusions
        && suppression.suppress_y_title
        && suppression.suppress_y_tick_labels
        && !cfg.suppress_y_axis_labels
    {
        (style.tick_length_pt + 4.0).min(scene.width_pt * 0.48)
    } else {
        (left_base + cfg.extra_left_pt).max(cfg.min_left_pt).min(scene.width_pt * 0.48)
    };

    let title_lines = title_line_count(&spec.title);
    let top_base = if title_lines == 0 { 20.0 } else { (style.title_pt + 22.0) + ((title_lines - 1) as f64) * (style.title_pt * 1.20) };
    let top = (top_base + cfg.extra_top_pt.max(0.0)).min(scene.height_pt * 0.42);
    let right = crate::scales::right_gutter_for_guides(
        scene.width_pt,
        &spec.legend,
        cfg.has_legend,
        cfg.legend_box_width_pt,
        cfg.has_colorbar,
        cfg.extra_right_pt,
        style.spacing_xl_pt,
    )
    .max(cfg.min_right_pt.min(scene.width_pt * 0.45));

    let x_title_lines = title_line_count(&spec.x_axis.title);
    let x_title_space =
        if x_title_lines == 0 { 0.0 } else { (style.axis_title_pt + 5.0) + ((x_title_lines - 1) as f64) * (style.axis_title_pt * 1.20) };
    let rotated_tick_extra = if cfg.x_ticks_measured { 0.0 } else { fallback_rotated_x_tick_extra_pt(spec.x_axis.tick_angle_deg, style.tick_pt) };
    let bottom = if suppress_bottom_protrusion {
        (style.tick_length_pt + 4.0).min(scene.height_pt * 0.52)
    } else {
        (24.0 + x_title_space + rotated_tick_extra + cfg.extra_bottom_pt).min(scene.height_pt * 0.52)
    };

    scene.plot_rect_pt = clamp_plot_rect(scene.width_pt, scene.height_pt, left, top, right, bottom);
    max_y_w
}

/// Resolve the effective [`AspectMode`] for `spec`, honoring `LegacyV1` (`F2.11`) and defaulting
/// `AspectMode::Auto` to 1:1 scaling on `PcaBiplot`, `RocCurve`, and `ActualVsPredictedPlot` under `UnifiedV1`.
pub(crate) fn effective_aspect_mode(spec: &GraphSpec, profile: FigureStyleProfile, x_span_hint: Option<f64>, y_span_hint: Option<f64>) -> AspectMode {
    if spec.aspect_mode != AspectMode::Auto {
        return spec.aspect_mode;
    }
    if matches!(profile, FigureStyleProfile::LegacyV1) {
        return AspectMode::Auto;
    }
    match spec.kind {
        GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot | DiagnosticPlotKind::ActualVsPredictedPlot) => {
            if spec.x_axis.segments.len() == 1 && spec.y_axis.segments.len() == 1 { AspectMode::DataAspect } else { AspectMode::Auto }
        }
        GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve) => {
            if spec.x_axis.segments.len() == 1 && spec.y_axis.segments.len() == 1 {
                match (x_span_hint, y_span_hint) {
                    (Some(xs), Some(ys)) if xs > 0.0 && ys > 0.0 && (xs - ys).abs() > 1e-6 * xs.max(ys) => AspectMode::Fixed(1.0),
                    _ => AspectMode::DataAspect,
                }
            } else {
                AspectMode::Auto
            }
        }
        _ => AspectMode::Auto,
    }
}

/// Compute the continuous axis span in transformed axis coordinates for `DataAspect` locking.
pub(crate) fn axis_aspect_span(axis: &crate::xy::SegmentedAxis) -> Option<f64> {
    if axis.segments.len() != 1 {
        return None;
    }
    let seg = axis.segments.first()?;
    if seg.scale == AxisScale::Linear {
        let span = (seg.domain_max - seg.domain_min).abs();
        (span.is_finite() && span > 0.0).then_some(span)
    } else {
        let t0 = crate::scales::scale_transform(seg.scale, seg.domain_min)?;
        let t1 = crate::scales::scale_transform(seg.scale, seg.domain_max)?;
        let span = (t1 - t0).abs();
        (span.is_finite() && span > 0.0).then_some(span)
    }
}

/// Shrink `plot_rect` cleanly inside itself to satisfy `mode` without overflowing margins or collapsing tiny canvases.
///
/// A layout protrusion grid that pins this panel's plot rectangle (`plot_rect_override`) wins over the
/// aspect mode: shrinking the pinned rectangle would break the axis alignment the grid exists to provide.
pub(crate) fn apply_aspect_mode_to_plot_rect(plot_rect: RectPt, mode: AspectMode, x_span: Option<f64>, y_span: Option<f64>) -> RectPt {
    if crate::scene::active_layout_overrides().plot_rect_override.is_some() {
        return plot_rect;
    }
    let w = plot_rect.width;
    let h = plot_rect.height;
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return plot_rect;
    }
    let target_ratio = match mode {
        AspectMode::Auto => return plot_rect,
        AspectMode::DataAspect => match (x_span, y_span) {
            (Some(xs), Some(ys)) if xs.is_finite() && ys.is_finite() && xs > 0.0 && ys > 0.0 => {
                let r = xs / ys;
                if r.is_finite() && r > 0.0 { r } else { return plot_rect }
            }
            _ => return plot_rect,
        },
        AspectMode::Fixed(ratio) => {
            if ratio.is_finite() && ratio > 0.0 {
                ratio
            } else {
                return plot_rect;
            }
        }
    };
    let cur_ratio = w / h;
    if !cur_ratio.is_finite() || (cur_ratio - target_ratio).abs() <= 1e-12 * cur_ratio.max(target_ratio) {
        return plot_rect;
    }
    let (new_w, new_h) = if cur_ratio > target_ratio {
        let cand_w = (h * target_ratio).min(w).max(1.0_f64.min(w));
        (cand_w, h)
    } else {
        let cand_h = (w / target_ratio).min(h).max(1.0_f64.min(h));
        (w, cand_h)
    };
    let new_x = plot_rect.x + 0.5 * (w - new_w);
    let new_y = plot_rect.y + 0.5 * (h - new_h);
    RectPt::new(new_x, new_y, new_w, new_h)
}

/// Anchor specification for placing an axis-end scientific multiplier (`× 10ⁿ`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct AxisEndMultiplierLayout {
    pub plot_rect: RectPt,
    pub spine_coord_pt: f64,
    pub is_horizontal: bool,
    pub is_left: bool,
    pub last_tick_right_pt: f64,
    pub tick_drop_pt: f64,
    pub font_size_pt: f64,
    pub canvas_size: (f64, f64),
}

/// Emit a single `× 10ⁿ` multiplier anchored at the end of an axis, returning extra bottom drop
/// in points if an X-axis multiplier wrapped below the tick labels.
pub(crate) fn emit_axis_end_scientific_multiplier(
    primitives: &mut Vec<crate::scene::ScenePrimitive>,
    rich: &RichText,
    layout: AxisEndMultiplierLayout,
    typography: &ExportTypography,
) -> f64 {
    use crate::scene::{PointPt, PositionedText, ScenePrimitive, TextAnchor};
    let (cw, ch) = layout.canvas_size;
    if !cw.is_finite() || !ch.is_finite() || cw <= 4.0 || ch <= 4.0 {
        return 0.0;
    }
    let m = measure_text_pt_with_typography(rich, layout.font_size_pt, typography, None);
    let r = layout.plot_rect;
    let color = curvebook_palette::Rgba8::BLACK;
    if layout.is_horizontal {
        let inline_x = (layout.last_tick_right_pt + 5.0).max(r.right() + 4.0);
        let inline_y = (layout.spine_coord_pt + 13.0).min((ch - m.descent_pt - 1.0).max(m.ascent_pt + 1.0));
        if inline_x + m.width_pt <= cw - 2.0 {
            primitives.push(ScenePrimitive::Text(PositionedText {
                rich: rich.clone(),
                anchor_pt: PointPt::new(inline_x, inline_y),
                anchor: TextAnchor::Start,
                font_size_pt: layout.font_size_pt,
                rotation_deg: 0.0,
                color,
            }));
            0.0
        } else {
            let below_x = r.right().min(cw - 2.0).max(m.width_pt + 2.0);
            let drop_pt = if layout.tick_drop_pt.is_finite() { layout.tick_drop_pt.max(13.0) } else { 13.0 };
            let below_y = (layout.spine_coord_pt + drop_pt + layout.font_size_pt * 1.15).min((ch - m.descent_pt - 1.0).max(m.ascent_pt + 1.0));
            primitives.push(ScenePrimitive::Text(PositionedText {
                rich: rich.clone(),
                anchor_pt: PointPt::new(below_x, below_y),
                anchor: TextAnchor::End,
                font_size_pt: layout.font_size_pt,
                rotation_deg: 0.0,
                color,
            }));
            below_y - layout.spine_coord_pt + m.descent_pt
        }
    } else if layout.is_left {
        let x = layout.spine_coord_pt.max(2.0).min((cw - m.width_pt - 2.0).max(2.0));
        let y = (r.y - 4.0 - m.descent_pt).max(m.ascent_pt + 1.0).min((ch - 2.0).max(m.ascent_pt + 1.0));
        primitives.push(ScenePrimitive::Text(PositionedText {
            rich: rich.clone(),
            anchor_pt: PointPt::new(x, y),
            anchor: TextAnchor::Start,
            font_size_pt: layout.font_size_pt,
            rotation_deg: 0.0,
            color,
        }));
        0.0
    } else {
        let x = layout.spine_coord_pt.min(cw - 2.0).max(m.width_pt + 2.0);
        let y = (r.y - 4.0 - m.descent_pt).max(m.ascent_pt + 1.0).min((ch - 2.0).max(m.ascent_pt + 1.0));
        primitives.push(ScenePrimitive::Text(PositionedText {
            rich: rich.clone(),
            anchor_pt: PointPt::new(x, y),
            anchor: TextAnchor::End,
            font_size_pt: layout.font_size_pt,
            rotation_deg: 0.0,
            color,
        }));
        0.0
    }
}

pub(crate) fn format_result_cell_with_sig_figs(cell: &ResultCell, sig_figs: Option<u8>, show_significance_stars: bool) -> String {
    let fmt_num = |v: f64| match sig_figs {
        Some(d) => curvebook_doc::format_significant_digits(v, d),
        None => crate::scales::format_scalar_clean(v),
    };
    match cell {
        ResultCell::Empty => String::new(),
        ResultCell::Number { value, prefix, units } => {
            let mut out = String::new();
            if let Some(p) = prefix {
                out.push_str(p);
            }
            out.push_str(&fmt_num(*value));
            if let Some(u) = units
                && !u.is_empty()
            {
                out.push(' ');
                out.push_str(u);
            }
            out
        }
        ResultCell::Integer(n) => n.to_string(),
        ResultCell::ConfidenceInterval { lower, upper } => {
            if matches!(lower, curvebook_doc::CiBound::Unavailable) && matches!(upper, curvebook_doc::CiBound::Unavailable) {
                return String::from("Unavailable");
            }
            let fmt_b = |b: &curvebook_doc::CiBound, open_str: &str| match b {
                curvebook_doc::CiBound::Finite(v) => fmt_num(*v),
                curvebook_doc::CiBound::Open => String::from(open_str),
                curvebook_doc::CiBound::Unavailable => String::from("Unavailable"),
            };
            format!("[{}, {}]", fmt_b(lower, "-∞"), fmt_b(upper, "+∞"))
        }
        ResultCell::PValue { formatted, stars, .. } => {
            if !show_significance_stars || stars.trim().is_empty() {
                formatted.clone()
            } else {
                format!("{formatted} {stars}")
            }
        }
        ResultCell::Text(formatted) => formatted.clone(),
        ResultCell::Boolean(b) => String::from(if *b { "Yes" } else { "No" }),
    }
}

pub(crate) struct SheetGrid {
    pub headers: Vec<String>,
    pub row_labels: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub truncated_rows: usize,
    pub rows_already_selected: bool,
}

#[cfg(test)]
pub(crate) fn extract_sheet_grid(doc: &ProjectDocument, source_sheet_id: &SheetId, tab_id: Option<&str>) -> Option<SheetGrid> {
    extract_sheet_grid_with_selection(doc, source_sheet_id, tab_id, None, false)
}

pub(crate) fn extract_sheet_grid_with_selection(
    doc: &ProjectDocument,
    source_sheet_id: &SheetId,
    tab_id: Option<&str>,
    selected_rows: Option<&[usize]>,
    has_col_selection: bool,
) -> Option<SheetGrid> {
    if let Some(res) = doc.result_sheet(source_sheet_id) {
        if !res.has_displayable_output() {
            return None;
        }
        let tab: Option<&ResultTab> = if let Some(tid) = tab_id {
            let found = res.tabs.iter().find(|t| t.id == tid || t.title.eq_ignore_ascii_case(tid))?;
            Some(found)
        } else {
            res.tabs.first()
        };
        if let Some(t) = tab {
            let sig_figs = res.analysis.kind.output_significant_digits();
            let show_stars = res.analysis.show_significance_stars;
            let rows = t.rows.iter().map(|r| r.iter().map(|c| format_result_cell_with_sig_figs(c, sig_figs, show_stars)).collect()).collect();
            return Some(SheetGrid {
                headers: t.column_headers.clone(),
                row_labels: t.row_labels.clone(),
                rows,
                truncated_rows: 0,
                rows_already_selected: false,
            });
        }
        let finite_scalars: Vec<_> = res.scalars.iter().filter(|s| s.value.is_finite()).collect();
        if !finite_scalars.is_empty() {
            let policy = LocaleNumberPolicy::default();
            let headers = vec![String::from("Value")];
            let row_labels = finite_scalars.iter().map(|s| s.key.clone()).collect();
            let rows = finite_scalars.iter().map(|s| vec![format_axis_tick(s.value, AxisScale::Linear, &policy)]).collect();
            return Some(SheetGrid { headers, row_labels, rows, truncated_rows: 0, rows_already_selected: false });
        }
        if let Some(ds) = res.analyzable_data.as_ref() {
            return Some(extract_data_sheet_grid(ds, selected_rows, has_col_selection));
        }
    }
    if let Some(ds) = doc.data_sheet(source_sheet_id) {
        return Some(extract_data_sheet_grid(ds, selected_rows, has_col_selection));
    }
    if let Some(info) = doc.info_sheet(source_sheet_id) {
        let headers = vec![String::from("Value"), String::from("Units")];
        let row_labels = info.constants.iter().map(|c| c.name.clone()).collect();
        let rows = info.constants.iter().map(|c| vec![c.value.display_text(), c.units.clone().unwrap_or_default()]).collect();
        return Some(SheetGrid { headers, row_labels, rows, truncated_rows: 0, rows_already_selected: false });
    }
    None
}

fn select_embedded_row_indices(total_rows: usize, selected_rows: Option<&[usize]>, max_rows: usize) -> (Vec<usize>, usize) {
    let all_wanted: Vec<usize> = match selected_rows {
        Some(sel) => sel.iter().copied().filter(|&r| r < total_rows).collect(),
        None => (0..total_rows).collect(),
    };
    let truncated = all_wanted.len().saturating_sub(max_rows);
    let kept = all_wanted.into_iter().take(max_rows).collect();
    (kept, truncated)
}

fn fmt_embedded_cell(c: &curvebook_doc::Cell) -> String {
    let base = match &c.value {
        curvebook_doc::CellValue::Empty => return String::new(),
        curvebook_doc::CellValue::Number(v) if v.is_finite() => crate::scales::format_scalar_clean(*v),
        curvebook_doc::CellValue::Number(_) => String::from("NaN"),
        curvebook_doc::CellValue::Text(t) => t.clone(),
    };
    if c.excluded { format!("{base}*") } else { base }
}

fn fmt_embedded_subcol_header(ds_title: &str, sub_titles: &[String], sc: usize, total_subs: usize) -> String {
    if total_subs <= 1 {
        return ds_title.to_owned();
    }
    if let Some(sub) = sub_titles.get(sc).filter(|s| !s.trim().is_empty()) { format!("{ds_title}: {sub}") } else { format!("{ds_title}:{}", sc + 1) }
}

fn extract_subcol_table_grid(
    data_sets: &[curvebook_doc::DataSetColumn],
    row_titles: &[String],
    total_rows: usize,
    n_subs: usize,
    default_row_prefix: &str,
    selected_rows: Option<&[usize]>,
) -> SheetGrid {
    let n_subs = n_subs.max(1);
    let mut headers = Vec::with_capacity(data_sets.len().saturating_mul(n_subs));
    for d in data_sets {
        for sc in 0..n_subs {
            headers.push(fmt_embedded_subcol_header(&d.title, &d.subcolumn_titles, sc, n_subs));
        }
    }
    let (indices, truncated_rows) = select_embedded_row_indices(total_rows, selected_rows, 200);
    let mut rows = Vec::with_capacity(indices.len());
    let mut row_labels = Vec::with_capacity(indices.len());
    for r in indices {
        let lbl = row_titles
            .get(r)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| if default_row_prefix.is_empty() { format!("{}", r + 1) } else { format!("{default_row_prefix} {}", r + 1) });
        row_labels.push(lbl);
        let mut row_cells = Vec::with_capacity(headers.len());
        for d in data_sets {
            for sc in 0..n_subs {
                row_cells.push(d.cells.get(r).and_then(|s| s.get(sc)).map_or_else(String::new, fmt_embedded_cell));
            }
        }
        rows.push(row_cells);
    }
    SheetGrid { headers, row_labels, rows, truncated_rows, rows_already_selected: selected_rows.is_some() }
}

/// Text grid of `ds`. A saved column selection on a Column table counts data sets, so with
/// `has_col_selection` the grid has one column per data set (its first subcolumn).
fn extract_data_sheet_grid(ds: &DataSheet, selected_rows: Option<&[usize]>, has_col_selection: bool) -> SheetGrid {
    const MAX_EMBEDDED_ROWS: usize = 200;
    let rows_already_selected = selected_rows.is_some();
    match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let headers = mv.variables.iter().map(|v| v.title.clone()).collect();
            let (indices, truncated_rows) = select_embedded_row_indices(mv.row_count(), selected_rows, MAX_EMBEDDED_ROWS);
            let mut rows = Vec::with_capacity(indices.len());
            let mut row_labels = Vec::with_capacity(indices.len());
            for r in indices {
                row_labels.push(mv.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("{}", r + 1)));
                rows.push(mv.variables.iter().map(|v| v.cells.get(r).map_or_else(String::new, fmt_embedded_cell)).collect());
            }
            SheetGrid { headers, row_labels, rows, truncated_rows, rows_already_selected }
        }
        TableArchetype::Column(col) => {
            let n_subs = if has_col_selection { 1 } else { col.subcolumn_mode.subcolumn_count() };
            extract_subcol_table_grid(&col.data_sets, &col.row_titles, col.row_count(), n_subs, "", selected_rows)
        }
        TableArchetype::Contingency(c) => extract_subcol_table_grid(&c.data_sets, &c.row_titles, c.row_count(), 1, "Row", selected_rows),
        TableArchetype::Xy(xy) => {
            let y_subs = xy.y_subcolumn_mode.subcolumn_count().max(1);
            let mut headers = Vec::with_capacity(1 + xy.data_sets.len().saturating_mul(y_subs));
            headers.push(if xy.x_title.trim().is_empty() { String::from("X") } else { xy.x_title.clone() });
            for d in &xy.data_sets {
                for sc in 0..y_subs {
                    headers.push(fmt_embedded_subcol_header(&d.title, &d.subcolumn_titles, sc, y_subs));
                }
            }
            let (indices, truncated_rows) = select_embedded_row_indices(xy.row_count(), selected_rows, MAX_EMBEDDED_ROWS);
            let mut rows = Vec::with_capacity(indices.len());
            let mut row_labels = Vec::with_capacity(indices.len());
            for r in indices {
                row_labels.push(xy.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("{}", r + 1)));
                let mut row_cells = Vec::with_capacity(headers.len());
                let x_cell_str = if let Some(x_cell) = xy.x_cells.get(r).and_then(|s| s.first())
                    && !matches!(x_cell.value, curvebook_doc::CellValue::Empty)
                {
                    fmt_embedded_cell(x_cell)
                } else if let Some(xv) = xy.x_value_at(r) {
                    let s = crate::scales::format_scalar_clean(xv);
                    if xy.x_cells.get(r).and_then(|s| s.first()).is_some_and(|c| c.excluded) { format!("{s}*") } else { s }
                } else {
                    String::new()
                };
                row_cells.push(x_cell_str);
                for d in &xy.data_sets {
                    for sc in 0..y_subs {
                        row_cells.push(d.cells.get(r).and_then(|s| s.get(sc)).map_or_else(String::new, fmt_embedded_cell));
                    }
                }
                rows.push(row_cells);
            }
            SheetGrid { headers, row_labels, rows, truncated_rows, rows_already_selected }
        }
        TableArchetype::Grouped(grp) => {
            extract_subcol_table_grid(&grp.data_sets, &grp.row_titles, grp.row_count(), grp.subcolumn_mode.subcolumn_count(), "Row", selected_rows)
        }
        TableArchetype::Nested(nes) => {
            let mut headers = Vec::new();
            for g in &nes.groups {
                let n_units = g.biological_unit_count();
                for u in 0..n_units {
                    headers.push(fmt_embedded_subcol_header(&g.title, &g.subcolumn_titles, u, n_units));
                }
            }
            let (indices, truncated_rows) = select_embedded_row_indices(nes.row_count(), selected_rows, MAX_EMBEDDED_ROWS);
            let mut rows = Vec::with_capacity(indices.len());
            let mut row_labels = Vec::with_capacity(indices.len());
            for r in indices {
                row_labels.push(nes.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("{}", r + 1)));
                let mut row_cells = Vec::with_capacity(headers.len());
                for g in &nes.groups {
                    let n_units = g.biological_unit_count();
                    for u in 0..n_units {
                        row_cells.push(g.cells.get(r).and_then(|s| s.get(u)).map_or_else(String::new, fmt_embedded_cell));
                    }
                }
                rows.push(row_cells);
            }
            SheetGrid { headers, row_labels, rows, truncated_rows, rows_already_selected }
        }
        TableArchetype::Survival(surv) => {
            let mut headers = Vec::with_capacity(1 + surv.cohorts.len());
            headers.push(if surv.time_title.trim().is_empty() { String::from("Time") } else { surv.time_title.clone() });
            headers.extend(surv.cohorts.iter().map(|c| c.title.clone()));
            let (indices, truncated_rows) = select_embedded_row_indices(surv.row_count(), selected_rows, MAX_EMBEDDED_ROWS);
            let mut rows = Vec::with_capacity(indices.len());
            let mut row_labels = Vec::with_capacity(indices.len());
            for r in indices {
                row_labels.push(surv.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("{}", r + 1)));
                let mut row_cells = Vec::with_capacity(headers.len());
                row_cells.push(surv.times.get(r).map_or_else(String::new, fmt_embedded_cell));
                for c in &surv.cohorts {
                    row_cells.push(c.cells.get(r).and_then(|s| s.first()).map_or_else(String::new, fmt_embedded_cell));
                }
                rows.push(row_cells);
            }
            SheetGrid { headers, row_labels, rows, truncated_rows, rows_already_selected }
        }
        TableArchetype::PartsOfWhole(pow) => extract_subcol_table_grid(&pow.data_sets, &pow.slice_labels, pow.row_count(), 1, "Slice", selected_rows),
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::ResultCell;

    use super::format_result_cell_with_sig_figs;

    #[test]
    fn exact_integer_cells_ignore_sig_fig_rounding_while_floats_honor_it() {
        let n123 = ResultCell::Integer(123);
        let disp_2 = format_result_cell_with_sig_figs(&n123, Some(2), false);
        assert_eq!(disp_2, "123");
        assert_ne!(disp_2, "120");

        let n1234 = ResultCell::Integer(1234);
        let disp_3 = format_result_cell_with_sig_figs(&n1234, Some(3), false);
        assert_eq!(disp_3, "1234");
        assert_ne!(disp_3, "1230");

        let mean = ResultCell::Number { value: 12.0, prefix: None, units: None };
        assert_eq!(format_result_cell_with_sig_figs(&mean, Some(4), false), "12.00");
    }

    #[test]
    fn clamp_plot_rect_keeps_tiny_canvases_in_bounds_and_preserves_margins() {
        for (cw, ch) in [(30.0, 30.0), (60.0, 50.0), (16.0, 12.0), (0.0, 0.0)] {
            let r = super::clamp_plot_rect(cw, ch, 40.0, 30.0, 40.0, 35.0);
            assert!(r.x >= 0.0 && r.y >= 0.0, "negative origin for ({cw}, {ch}): {r:?}");
            assert!(r.right() <= cw + 1e-9, "right overflow for ({cw}, {ch}): {r:?}");
            assert!(r.bottom() <= ch + 1e-9, "bottom overflow for ({cw}, {ch}): {r:?}");
        }
    }

    #[test]
    fn rotated_x_tick_extents_and_threshold_y2_clamping_prevent_overflow() {
        let typo = curvebook_text::ExportTypography::bundled_only();
        let mapped = [(5.0, "LongCategoryLabel"), (100.0, "1000000")];
        let (over_l_45, _, extra_b_45) = super::measure_mapped_x_tick_margins_pt(&mapped, 100.0, -45.0, 8.5, typo);
        let (_, _, extra_b_90) = super::measure_mapped_x_tick_margins_pt(&mapped, 100.0, -90.0, 8.5, typo);
        assert!(over_l_45 > 10.0, "negative 45 deg angle must measure left overhang: {over_l_45}");
        assert!(extra_b_90 > extra_b_45 && extra_b_45 > 16.0, "90 deg must exceed 45 deg > 16 pt: {extra_b_45} vs {extra_b_90}");
        let (_, over_r_horiz, _) = super::measure_mapped_x_tick_margins_pt(&mapped, 100.0, 0.0, 8.5, typo);
        assert!(over_r_horiz > 5.0, "rightmost horizontal tick half-width overhang expected: {over_r_horiz}");

        let plot = super::RectPt::new(40.0, 20.0, 120.0, 80.0);
        let rich = curvebook_text::RichText::plain("Threshold Label");
        let (pt, anchor) = super::place_threshold_label(plot, plot.right() - 4.0, true, &rich, 8.5, typo);
        assert_eq!(anchor, crate::scene::TextAnchor::End, "vertical threshold near right edge should flip left");
        assert!(pt.x <= plot.right(), "threshold anchor must stay inside plot: {}", pt.x);

        let y2_x = super::clamp_y2_title_x(80.0, 100.0, 42.0, &curvebook_text::RichText::plain("Secondary Y"), 10.0, typo);
        assert!(y2_x <= 98.0, "Y2 title must clamp inside narrow 100 pt panel: {y2_x}");
    }

    #[test]
    fn embedded_result_table_honors_show_significance_stars_flag() {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, OneWayAnovaSpec, ProjectDocument, ResultSheet, ResultStatus,
            ResultTab, ResultTabKind, SheetId, TableArchetype,
        };

        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).expect("col");
        let ds = DataSheet::new(SheetId::new("d-stars"), "Data", TableArchetype::Column(col)).expect("ds");
        let mut spec = AnalysisSpec::new("r-stars", "d-stars", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec");
        spec.show_significance_stars = false;
        let mut res = ResultSheet::new(spec).expect("res");
        res.status = ResultStatus::UpToDate;
        res.tabs = vec![ResultTab {
            id: String::from("t"),
            title: String::from("T"),
            kind: ResultTabKind::AnovaTable,
            column_headers: vec![String::from("P")],
            row_labels: vec![String::from("Row")],
            rows: vec![vec![ResultCell::PValue { raw: 0.0004, formatted: String::from("0.0004"), stars: String::from("***") }]],
            footnotes: Vec::new(),
        }]
        .into();

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("ds");
        doc.add_result_sheet(res.clone()).expect("res");

        let grid_off = super::extract_sheet_grid(&doc, &SheetId::new("r-stars"), None).expect("grid off");
        assert_eq!(grid_off.rows[0][0], "0.0004");

        let mut res_on = res;
        res_on.id = SheetId::new("r-stars-on");
        res_on.analysis.show_significance_stars = true;
        doc.add_result_sheet(res_on).expect("res on");
        let grid_on = super::extract_sheet_grid(&doc, &SheetId::new("r-stars-on"), None).expect("grid on");
        assert_eq!(grid_on.rows[0][0], "0.0004 ***");
    }

    #[test]
    fn embedded_data_sheet_grid_marks_excluded_preserves_small_values_and_extracts_all_archetypes() {
        use curvebook_doc::{
            Cell, DataSheet, GroupedTable, NestedTable, PartsOfWholeTable, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, XyTable,
        };

        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy");
        xy.x_title = String::from("Conc");
        xy.x_cells[0][0] = Cell::number(1e-9);
        xy.x_cells[1][0] = Cell::number(2e-9);
        xy.data_sets[0].title = String::from("Resp");
        xy.data_sets[0].cells[0][0] = Cell::number(3e-6);
        xy.data_sets[0].cells[1][0] = Cell { value: curvebook_doc::CellValue::Number(42.5), excluded: true };
        let xy_ds = DataSheet::new(SheetId::new("xy"), "XY", TableArchetype::Xy(xy)).expect("xy ds");
        let xy_grid = super::extract_data_sheet_grid(&xy_ds, None, false);
        assert_eq!(xy_grid.headers, vec!["Conc", "Resp"]);
        assert_ne!(xy_grid.rows[0][0], "0", "nanomolar value must not collapse to 0: {:?}", xy_grid.rows);
        assert_ne!(xy_grid.rows[0][1], "0", "micromolar value must not collapse to 0: {:?}", xy_grid.rows);
        assert_eq!(xy_grid.rows[1][1], "42.5*", "excluded cell must be distinctly marked");

        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 1, 2).expect("grp");
        grp.row_titles = vec![String::from("R1"), String::from("R2")];
        grp.data_sets[0].title = String::from("Trt");
        grp.data_sets[0].cells[0][0] = Cell::number(7.5);
        let grp_grid = super::extract_data_sheet_grid(&DataSheet::new(SheetId::new("g"), "G", TableArchetype::Grouped(grp)).expect("g"), None, false);
        assert_eq!(grp_grid.rows[0][0], "7.5");
        assert_eq!(grp_grid.row_labels[0], "R1");

        let mut nes = NestedTable::new(1, 2, 2).expect("nes");
        nes.groups[0].cells[0][0] = Cell::number(9.25);
        let nes_grid = super::extract_data_sheet_grid(&DataSheet::new(SheetId::new("n"), "N", TableArchetype::Nested(nes)).expect("n"), None, false);
        assert_eq!(nes_grid.rows[0][0], "9.25");

        let mut surv = SurvivalTable::new(1, 2).expect("surv");
        surv.times[0] = Cell::number(14.0);
        surv.cohorts[0].cells[0][0] = Cell::number(1.0);
        let surv_grid =
            super::extract_data_sheet_grid(&DataSheet::new(SheetId::new("s"), "S", TableArchetype::Survival(surv)).expect("s"), None, false);
        assert_eq!(surv_grid.rows[0][0], "14");
        assert_eq!(surv_grid.rows[0][1], "1");

        let mut pow = PartsOfWholeTable::new(1, 2).expect("pow");
        pow.slice_labels = vec![String::from("Alpha"), String::from("Beta")];
        pow.data_sets[0].cells[0][0] = Cell::number(60.0);
        let pow_grid =
            super::extract_data_sheet_grid(&DataSheet::new(SheetId::new("p"), "P", TableArchetype::PartsOfWhole(pow)).expect("p"), None, false);
        assert_eq!(pow_grid.row_labels[0], "Alpha");
        assert_eq!(pow_grid.rows[0][0], "60");
    }
}
