//! Neutral shared cartesian margin, label measurement, and embedded sheet-grid helpers.
//!
//! Kept independent of `xy` and `survival_cat` so cartesian compilers share one acyclic
//! margin/grid foundation without circular module imports.

use curvebook_doc::{DataSheet, FramePreset, GraphSheet, GraphSpec, ProjectDocument, ResultCell, ResultTab, SheetId, TableArchetype};
use curvebook_math::AxisScale;
use curvebook_text::{
    ExportTypography, LocaleNumberPolicy, RichText, format_axis_tick, measure_text_pt_with_typography, metrics::split_rich_text_lines, parse_markup,
};

use crate::scene::{ChartScene, RectPt};

/// Threshold in degrees beyond which rotated X-axis tick labels reserve extra bottom margin.
pub(crate) const ROTATED_X_TICK_ANGLE_THRESHOLD_DEG: f64 = 15.0;

/// Margin calculation hints for dynamic `plot_rect_pt` sizing.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlotMarginConfig {
    pub extra_top_pt: f64,
    pub extra_bottom_pt: f64,
    pub extra_left_pt: f64,
    pub min_left_pt: f64,
    pub extra_right_pt: f64,
    pub has_legend: bool,
    pub legend_box_width_pt: Option<f64>,
    pub has_colorbar: bool,
    pub suppress_y_axis_labels: bool,
}

impl Default for PlotMarginConfig {
    fn default() -> Self {
        Self {
            extra_top_pt: 0.0,
            extra_bottom_pt: 0.0,
            extra_left_pt: 0.0,
            min_left_pt: 0.0,
            extra_right_pt: 0.0,
            has_legend: false,
            legend_box_width_pt: None,
            has_colorbar: false,
            suppress_y_axis_labels: false,
        }
    }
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

/// Resolved axis tick and title font sizes in PostScript points for margin calculation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AxisFontSizesPt {
    pub tick_pt: f64,
    pub axis_title_pt: f64,
}

/// Compute `(left_margin_pt, max_y_tick_width_pt)` from formatted Y tick labels and an optional
/// expanded Y-axis title without cloning `GraphSpec`.
pub(crate) fn compute_y_left_margin_pt(
    spec: &GraphSpec,
    y_ticks: &[(f64, String)],
    y_title_override: Option<&str>,
    measure_tick_labels: bool,
    suppress_y_axis_labels: bool,
    fonts: AxisFontSizesPt,
    typography: &ExportTypography,
) -> (f64, f64) {
    let tick_pt = if fonts.tick_pt.is_finite() && fonts.tick_pt > 0.0 { fonts.tick_pt } else { 8.5 };
    let axis_title_pt = if fonts.axis_title_pt.is_finite() && fonts.axis_title_pt > 0.0 { fonts.axis_title_pt } else { 10.0 };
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
    let spine_offset = if matches!(spec.frame_preset, FramePreset::OffsetRangeTufte) { 4.0 } else { 0.0 };
    let title_clearance = if !suppress_y_axis_labels && has_y_title {
        let title_rich = parse_markup(y_title);
        let (title_left_ext, title_right_ext) = y_title_horizontal_extents_pt(&title_rich, axis_title_pt, typography);
        let title_x = (title_left_ext + 3.0).max(14.0);
        title_x + title_right_ext + 4.0
    } else {
        4.0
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
}

/// Determine whether horizontal categorical X-axis tick labels would collide and, if so,
/// compute an automatic rotation angle (degrees, negative = slanted down-left) and the resulting
/// vertical descent below the X spine in points.
pub(crate) fn resolve_categorical_x_tick_layout(
    axis_angle_deg: f64,
    show_tick_labels: bool,
    mapped_ticks: &[(f64, &str)],
    tick_font_pt: f64,
    legacy_v1: bool,
    typography: &ExportTypography,
) -> (f64, f64) {
    if !show_tick_labels || mapped_ticks.is_empty() {
        return (axis_angle_deg, 0.0);
    }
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
            } else {
                eff_angle = -60.0;
            }
        }
    }

    let drop_pt = if eff_angle.abs() > ROTATED_X_TICK_ANGLE_THRESHOLD_DEG {
        let rad = eff_angle.abs().min(90.0).to_radians();
        10.0 + max_w * rad.sin() + max_desc * rad.cos()
    } else {
        13.0 + max_desc
    };
    (eff_angle, drop_pt)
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
    if !graph.spec.x_axis.show_tick_labels || tick_positions.is_empty() {
        return CategoricalXMarginNeeds::default();
    }
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let min_x = tick_positions.iter().map(|(x, _)| *x).fold(f64::INFINITY, f64::min);
    let max_x = tick_positions.iter().map(|(x, _)| *x).fold(f64::NEG_INFINITY, f64::max);
    let span = (max_x - min_x + 1.0).max(1.0);
    let plot_w = plot_width_est_pt.max(24.0);
    let mapped: Vec<(f64, &str)> = tick_positions
        .iter()
        .map(|(x, lbl)| {
            let x_pt = ((x - (min_x - 0.5)) / span) * plot_w;
            (x_pt, lbl.as_str())
        })
        .collect();
    let (eff_angle, drop_pt) =
        resolve_categorical_x_tick_layout(graph.spec.x_axis.tick_angle_deg, true, &mapped, style.tick_pt, legacy_v1, typography);
    if eff_angle.abs() <= ROTATED_X_TICK_ANGLE_THRESHOLD_DEG {
        return CategoricalXMarginNeeds::default();
    }
    let spine_offset = if matches!(graph.spec.frame_preset, FramePreset::OffsetRangeTufte) { 4.0 } else { 0.0 };
    let base_bottom_no_title = (19.5 + style.tick_pt).max(28.0);
    let extra_bottom_pt = (spine_offset + drop_pt + 4.0 - base_bottom_no_title).max(0.0);

    let mut min_left_pt = 0.0_f64;
    if eff_angle < -ROTATED_X_TICK_ANGLE_THRESHOLD_DEG {
        let rad = eff_angle.abs().min(90.0).to_radians();
        let (sin_a, cos_a) = rad.sin_cos();
        for &(rel_x, lbl) in &mapped {
            let m = measure_text_pt_with_typography(&RichText::plain(lbl), style.tick_pt, typography, None);
            let left_ext = m.width_pt * cos_a + m.ascent_pt * sin_a;
            let needed_left = left_ext - rel_x + 4.0;
            if needed_left > min_left_pt {
                min_left_pt = needed_left;
            }
        }
    }
    CategoricalXMarginNeeds { extra_bottom_pt, min_left_pt }
}

/// Adjust `scene.plot_rect_pt` dynamically from formatted Y tick label widths, Y axis title extent, and chrome budgets.
pub(crate) fn update_plot_rect_for_labels(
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
    let defaults = curvebook_doc::figure_style_defaults(spec.figure_style.profile, spec.kind);
    let fonts = AxisFontSizesPt {
        tick_pt: spec.figure_style.type_roles.tick_pt.unwrap_or(defaults.tick_pt),
        axis_title_pt: spec.figure_style.type_roles.axis_title_pt.unwrap_or(defaults.axis_title_pt),
    };
    let (left_base, max_y_w) =
        compute_y_left_margin_pt(spec, y_ticks, y_title_override, spec.y_axis.show_tick_labels, cfg.suppress_y_axis_labels, fonts, typography);
    let left = (left_base + cfg.extra_left_pt).max(cfg.min_left_pt).min(scene.width_pt * 0.48);

    let top = (if spec.title.trim().is_empty() { 20.0 } else { 34.0 } + cfg.extra_top_pt.max(0.0)).min(scene.height_pt * 0.42);
    let right = crate::scales::right_gutter_for_guides(
        scene.width_pt,
        &spec.legend,
        cfg.has_legend,
        cfg.legend_box_width_pt,
        cfg.has_colorbar,
        cfg.extra_right_pt,
    );

    let x_title_space = if !spec.x_axis.title.trim().is_empty() { 15.0 } else { 0.0 };
    let rotated_tick_extra = if spec.x_axis.tick_angle_deg.abs() > ROTATED_X_TICK_ANGLE_THRESHOLD_DEG { 16.0 } else { 0.0 };
    let bottom = (24.0 + x_title_space + rotated_tick_extra + cfg.extra_bottom_pt).min(scene.height_pt * 0.52);

    let w = (scene.width_pt - left - right).max(24.0);
    let h = (scene.height_pt - top - bottom).max(24.0);
    scene.plot_rect_pt = RectPt::new(left, top, w, h);
    max_y_w
}

pub(crate) fn format_result_cell(cell: &ResultCell) -> String {
    format_result_cell_with_sig_figs(cell, None)
}

pub(crate) fn format_result_cell_with_sig_figs(cell: &ResultCell, sig_figs: Option<u8>) -> String {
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
            if stars.trim().is_empty() {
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
}

pub(crate) fn extract_sheet_grid(doc: &ProjectDocument, source_sheet_id: &SheetId, tab_id: Option<&str>) -> Option<SheetGrid> {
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
            let rows = t.rows.iter().map(|r| r.iter().map(format_result_cell).collect()).collect();
            return Some(SheetGrid { headers: t.column_headers.clone(), row_labels: t.row_labels.clone(), rows });
        }
        let finite_scalars: Vec<_> = res.scalars.iter().filter(|s| s.value.is_finite()).collect();
        if !finite_scalars.is_empty() {
            let policy = LocaleNumberPolicy::default();
            let headers = vec![String::from("Value")];
            let row_labels = finite_scalars.iter().map(|s| s.key.clone()).collect();
            let rows = finite_scalars.iter().map(|s| vec![format_axis_tick(s.value, AxisScale::Linear, &policy)]).collect();
            return Some(SheetGrid { headers, row_labels, rows });
        }
        if let Some(ds) = res.analyzable_data.as_ref() {
            return Some(extract_data_sheet_grid(ds));
        }
    }
    if let Some(ds) = doc.data_sheet(source_sheet_id) {
        return Some(extract_data_sheet_grid(ds));
    }
    if let Some(info) = doc.info_sheet(source_sheet_id) {
        let headers = vec![String::from("Value"), String::from("Units")];
        let row_labels = info.constants.iter().map(|c| c.name.clone()).collect();
        let rows = info.constants.iter().map(|c| vec![c.value.display_text(), c.units.clone().unwrap_or_default()]).collect();
        return Some(SheetGrid { headers, row_labels, rows });
    }
    None
}

fn trim_trailing_zeros(buf: &mut String) {
    let trimmed_len = curvebook_math::trim_decimal_trailing_zeros(buf).len();
    buf.truncate(trimmed_len);
}

fn extract_data_sheet_grid(ds: &DataSheet) -> SheetGrid {
    let fmt_cell = |c: &curvebook_doc::Cell| -> String {
        match &c.value {
            curvebook_doc::CellValue::Empty => String::new(),
            curvebook_doc::CellValue::Number(v) if v.is_finite() => {
                let mut s = format!("{v:.4}");
                trim_trailing_zeros(&mut s);
                s
            }
            curvebook_doc::CellValue::Number(_) => String::from("NaN"),
            curvebook_doc::CellValue::Text(t) => t.clone(),
        }
    };
    match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let headers = mv.variables.iter().map(|v| v.title.clone()).collect();
            let nrows = mv.row_count().min(20);
            let mut rows = Vec::with_capacity(nrows);
            let mut row_labels = Vec::with_capacity(nrows);
            for r in 0..nrows {
                row_labels.push(mv.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("{}", r + 1)));
                rows.push(mv.variables.iter().map(|v| v.cells.get(r).map_or_else(String::new, fmt_cell)).collect());
            }
            SheetGrid { headers, row_labels, rows }
        }
        TableArchetype::Column(col) => {
            let headers = col.data_sets.iter().map(|d| d.title.clone()).collect();
            let nrows = col.row_count().min(20);
            let mut rows = Vec::with_capacity(nrows);
            let mut row_labels = Vec::with_capacity(nrows);
            for r in 0..nrows {
                row_labels.push(col.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("{}", r + 1)));
                rows.push(col.data_sets.iter().map(|d| d.cells.get(r).and_then(|s| s.first()).map_or_else(String::new, fmt_cell)).collect());
            }
            SheetGrid { headers, row_labels, rows }
        }
        TableArchetype::Contingency(c) => {
            let headers = c.data_sets.iter().map(|d| d.title.clone()).collect();
            let nrows = c.row_count().min(20);
            let mut rows = Vec::with_capacity(nrows);
            let mut row_labels = Vec::with_capacity(nrows);
            for r in 0..nrows {
                row_labels.push(c.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1)));
                rows.push(c.data_sets.iter().map(|d| d.cells.get(r).and_then(|s| s.first()).map_or_else(String::new, fmt_cell)).collect());
            }
            SheetGrid { headers, row_labels, rows }
        }
        _ => SheetGrid {
            headers: vec![String::from("Sheet")],
            row_labels: vec![ds.title.clone()],
            rows: vec![vec![format!("{} rows", ds.archetype.row_count())]],
        },
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::ResultCell;

    use super::format_result_cell_with_sig_figs;

    #[test]
    fn exact_integer_cells_ignore_sig_fig_rounding_while_floats_honor_it() {
        let n123 = ResultCell::Integer(123);
        let disp_2 = format_result_cell_with_sig_figs(&n123, Some(2));
        assert_eq!(disp_2, "123");
        assert_ne!(disp_2, "120");

        let n1234 = ResultCell::Integer(1234);
        let disp_3 = format_result_cell_with_sig_figs(&n1234, Some(3));
        assert_eq!(disp_3, "1234");
        assert_ne!(disp_3, "1230");

        let mean = ResultCell::Number { value: 12.0, prefix: None, units: None };
        assert_eq!(format_result_cell_with_sig_figs(&mean, Some(4)), "12.00");
    }
}
