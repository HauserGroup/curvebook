//! Neutral shared cartesian margin, label measurement, and embedded sheet-grid helpers.
//!
//! Kept independent of `xy` and `survival_cat` so cartesian compilers share one acyclic
//! margin/grid foundation without circular module imports.

use curvebook_doc::{DataSheet, FramePreset, GraphSpec, ProjectDocument, ResultCell, ResultTab, SheetId, TableArchetype};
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

/// Compute `(left_margin_pt, max_y_tick_width_pt)` from formatted Y tick labels and an optional
/// expanded Y-axis title without cloning `GraphSpec`.
pub(crate) fn compute_y_left_margin_pt(
    spec: &GraphSpec,
    y_ticks: &[(f64, String)],
    y_title_override: Option<&str>,
    measure_tick_labels: bool,
    suppress_y_axis_labels: bool,
    typography: &ExportTypography,
) -> (f64, f64) {
    let max_y_w = if !suppress_y_axis_labels && measure_tick_labels {
        y_ticks
            .iter()
            .map(|(_, lbl)| {
                let rich = if lbl.contains('<') { parse_markup(lbl) } else { RichText::plain(lbl) };
                y_tick_left_extent_pt(&rich, 8.5, spec.y_axis.tick_angle_deg, typography)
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
        let (title_left_ext, title_right_ext) = y_title_horizontal_extents_pt(&title_rich, 10.0, typography);
        let title_x = (title_left_ext + 3.0).max(14.0);
        title_x + title_right_ext + 4.0
    } else {
        4.0
    };
    let y_title_space = if !suppress_y_axis_labels && has_y_title { 15.0 } else { 0.0 };
    let measured_left = title_clearance + spine_offset + 6.5 + max_y_w;
    let legacy_left = max_y_w + y_title_space + 16.0;
    let left_base = if suppress_y_axis_labels { 20.0 } else { measured_left.max(legacy_left).max(38.0) };
    (left_base, max_y_w)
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
    let (left_base, max_y_w) =
        compute_y_left_margin_pt(spec, y_ticks, y_title_override, spec.y_axis.show_tick_labels, cfg.suppress_y_axis_labels, typography);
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
