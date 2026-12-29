//! Point-value formatting, legend/annotation emission, and embedded table rendering.

use curvebook_doc::{EmbeddedTableStyle, FramePreset, GraphSheet, ProjectDocument, ResultStatus, SheetId};
use curvebook_math::AxisScale;
use curvebook_palette::Rgba8;
use curvebook_text::{ExportTypography, LocaleNumberPolicy, RichText, SpanWeight, format_axis_tick, measure_text_pt_with_typography, parse_markup};

use super::segmented_axis::primary_info_sheet_id;
use crate::scene::{
    ChartError, ChartScene, ChartWarning, FillPaint, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor,
};

#[doc(hidden)]
pub fn format_point_value(value: f64) -> String {
    format_axis_tick(value, AxisScale::Linear, &LocaleNumberPolicy::default())
}

/// Append a formatted point value into `out`, avoiding intermediate `String` allocations
/// for common finite non-negative integers and simple decimals (`CB-1157`).
pub(crate) fn push_formatted_point_value(out: &mut String, value: f64) {
    use std::fmt::Write as _;
    if value == 0.0 {
        out.push('0');
        return;
    }
    if value.is_finite() && value > 0.0 && value < 1e6 && value.fract() == 0.0 {
        let _ = write!(out, "{}", value as u64);
        return;
    }
    out.push_str(&format_point_value(value));
}

/// Format `"<x_label>=<vx>, <y_label>=<vy>"` into a single pre-sized `String` (`CB-1157`).
#[doc(hidden)]
pub fn format_labeled_xy_summary(x_label: &str, vx: f64, y_label: &str, vy: f64) -> String {
    let mut out = String::with_capacity(x_label.len() + y_label.len() + 24);
    out.push_str(x_label);
    out.push('=');
    push_formatted_point_value(&mut out, vx);
    out.push_str(", ");
    out.push_str(y_label);
    out.push('=');
    push_formatted_point_value(&mut out, vy);
    out
}

/// Format `"X=<vx>, Y=<vy>"` into a single pre-sized `String` (`CB-1157`).
#[doc(hidden)]
pub fn format_xy_value_summary(vx: f64, vy: f64) -> String {
    format_labeled_xy_summary("X", vx, "Y", vy)
}

/// Emit `LegendSpec` and `GraphAnnotation` items via shared `scales` helpers.
pub(crate) fn render_legend_and_annotations(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    legend_items: &[crate::scales::LegendEntry],
    typography: &ExportTypography,
) -> Result<(), ChartError> {
    let _ = render_legend_and_annotations_with_offset(scene, graph, doc, legend_items, 0.0, typography)?;
    Ok(())
}

pub(crate) fn render_legend_and_annotations_with_offset(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    legend_items: &[crate::scales::LegendEntry],
    outside_right_offset_pt: f64,
    typography: &ExportTypography,
) -> Result<Option<RectPt>, ChartError> {
    let info_id = primary_info_sheet_id(doc, &graph.spec.primary_source_sheet_id);
    let mut budget = crate::scales::AnnotationBudget::default();
    let style = crate::resolve_figure_style(doc, &graph.spec);
    scene.with_group("annotations", |scene| {
        crate::scales::render_annotations_with_budget(&graph.spec.annotations, doc, info_id, &style, &mut budget, scene, typography)
    })?;
    let mut legend_bounds = None;
    if graph.spec.legend.visible && !legend_items.is_empty() {
        let has_right_y2 = graph.spec.y2_axis.is_some()
            || graph.spec.series.iter().any(|s| s.bind_to_right_y2)
            || matches!(graph.spec.frame_preset, FramePreset::DualYSecondaryRight);
        let y2_offset = if has_right_y2 { 48.0 } else { 0.0 };
        let has_x_title = !graph.spec.x_axis.title.trim().is_empty();
        let rot_extra = if graph.spec.x_axis.tick_angle_deg.abs() > 15.0 { 16.0 } else { 0.0 };
        let below_axis_offset_pt = (if has_x_title { 38.0 } else { 22.0 }) + rot_extra;
        legend_bounds = scene.with_group("legend", |scene| {
            crate::scales::render_legend_with_placement(
                &graph.spec.legend,
                legend_items,
                doc,
                info_id,
                crate::scales::LegendPlacement {
                    outside_right: true,
                    outside_right_offset_pt: outside_right_offset_pt.max(0.0) + y2_offset,
                    below_axis_offset_pt,
                    marker_sizing: crate::markers::MarkerSizingMode::from_profile(style.profile),
                    style: Some(style),
                },
                scene,
                typography,
            )
        });
    }
    Ok(legend_bounds)
}

/// Parameters for rendering an embedded live result or data table onto a graph or layout scene.
#[doc(hidden)]
pub struct EmbeddedTableDrawSpec<'a> {
    pub sheet_id: &'a SheetId,
    pub tab_id: Option<&'a str>,
    pub bounds: RectPt,
    pub selected_rows: Option<&'a [usize]>,
    pub selected_cols: Option<&'a [usize]>,
    pub style: &'a EmbeddedTableStyle,
    pub missing_warning_code: &'static str,
}

fn embedded_table_rich(text: &str, bold: bool) -> RichText {
    let has_explicit_markup = text.contains("</")
        || text.contains("<sub>")
        || text.contains("<sup>")
        || text.contains("<b>")
        || text.contains("<i>")
        || text.contains('\\')
        || text.contains("^{")
        || text.contains("_{");
    let mut rich = if has_explicit_markup { parse_markup(text) } else { RichText::plain(text) };
    if bold {
        for span in &mut rich.spans {
            span.weight = SpanWeight::Bold;
        }
    }
    rich
}

fn resolve_embedded_grid(scene: &mut ChartScene, doc: &ProjectDocument, spec: &EmbeddedTableDrawSpec<'_>) -> Option<crate::cartesian::SheetGrid> {
    if let Some(res) = doc.result_sheet(spec.sheet_id) {
        if matches!(res.status, ResultStatus::Failed { .. }) {
            scene
                .warnings
                .push(ChartWarning::new("failed_embedded_result_table", format!("result sheet '{}' failed; omitted embedded table", spec.sheet_id)));
            return None;
        }
        if !res.has_displayable_output() {
            scene.warnings.push(ChartWarning::new(
                "pending_embedded_result_table",
                format!("result sheet '{}' is pending recalculation; embedded table omitted", spec.sheet_id),
            ));
            return None;
        }
        if res.tabs.is_empty() && res.scalars.is_empty() {
            scene.warnings.push(ChartWarning::new("empty_embedded_result_table", format!("result sheet '{}' has no tabs", spec.sheet_id)));
            return None;
        }
        let tab = if let Some(tid) = spec.tab_id {
            if let Some(found) = res.tabs.iter().find(|t| t.id == tid || t.title.eq_ignore_ascii_case(tid)) {
                Some(found)
            } else {
                scene.warnings.push(ChartWarning::new(
                    "missing_result_tab",
                    format!("tab '{tid}' not found on result sheet '{}'; omitted embedded table", spec.sheet_id),
                ));
                return None;
            }
        } else {
            res.tabs.first()
        };
        if let Some(t) = tab {
            let sig_figs = res.analysis.kind.output_significant_digits();
            let show_stars = res.analysis.show_significance_stars;
            let rows = t
                .rows
                .iter()
                .map(|r| r.iter().map(|cell| crate::cartesian::format_result_cell_with_sig_figs(cell, sig_figs, show_stars)).collect())
                .collect();
            return Some(crate::cartesian::SheetGrid {
                headers: t.column_headers.clone(),
                row_labels: t.row_labels.clone(),
                rows,
                truncated_rows: 0,
                rows_already_selected: false,
            });
        }
        if !res.scalars.is_empty() {
            return crate::cartesian::extract_sheet_grid_with_selection(
                doc,
                spec.sheet_id,
                spec.tab_id,
                spec.selected_rows,
                spec.selected_cols.is_some(),
            );
        }
    }
    if let Some(grid) =
        crate::cartesian::extract_sheet_grid_with_selection(doc, spec.sheet_id, spec.tab_id, spec.selected_rows, spec.selected_cols.is_some())
    {
        return Some(grid);
    }
    scene.warnings.push(ChartWarning::new(spec.missing_warning_code, format!("referenced table sheet '{}' not found", spec.sheet_id)));
    None
}

struct PreparedEmbeddedGrid {
    headers: Vec<String>,
    row_labels: Vec<String>,
    rows: Vec<Vec<String>>,
    data_col_count: usize,
    show_hdr_row: bool,
    show_row_col: bool,
    total_vis_cols: usize,
}

fn prepare_embedded_table_grid(grid: &crate::cartesian::SheetGrid, spec: &EmbeddedTableDrawSpec<'_>) -> PreparedEmbeddedGrid {
    let row_indices: Vec<usize> = if grid.rows_already_selected {
        (0..grid.rows.len()).collect()
    } else {
        match spec.selected_rows {
            Some(rs) => rs.iter().copied().filter(|&r| r < grid.rows.len()).collect(),
            None => (0..grid.rows.len()).collect(),
        }
    };
    let max_raw_cols = grid.headers.len().max(grid.rows.iter().map(Vec::len).max().unwrap_or(0));
    let col_indices: Vec<usize> = match spec.selected_cols {
        Some(cs) => cs.iter().copied().filter(|&c| c < max_raw_cols).collect(),
        None => (0..max_raw_cols).collect(),
    };

    let mut headers: Vec<String> = col_indices.iter().map(|&c| grid.headers.get(c).cloned().unwrap_or_default()).collect();
    let mut row_labels: Vec<String> = row_indices.iter().map(|&r| grid.row_labels.get(r).cloned().unwrap_or_default()).collect();
    let mut rows: Vec<Vec<String>> = row_indices
        .iter()
        .map(|&r| col_indices.iter().map(|&c| grid.rows.get(r).and_then(|row| row.get(c)).cloned().unwrap_or_default()).collect())
        .collect();

    if spec.style.transpose {
        let old_hdrs = std::mem::take(&mut headers);
        let old_rlbls = std::mem::take(&mut row_labels);
        let old_rows = std::mem::take(&mut rows);
        let n_old_rows = old_rows.len();
        let n_old_cols = old_hdrs.len().max(old_rows.iter().map(Vec::len).max().unwrap_or(0));
        headers = (0..n_old_rows).map(|r| old_rlbls.get(r).cloned().unwrap_or_default()).collect();
        row_labels = (0..n_old_cols).map(|c| old_hdrs.get(c).cloned().unwrap_or_default()).collect();
        rows = (0..n_old_cols)
            .map(|c| (0..n_old_rows).map(|r| old_rows.get(r).and_then(|row| row.get(c)).cloned().unwrap_or_default()).collect())
            .collect();
    }

    let data_col_count = headers.len().max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let show_hdr_row = spec.style.show_column_titles && headers.iter().any(|h| !h.trim().is_empty());
    let show_row_col = spec.style.show_row_titles && row_labels.iter().any(|l| !l.trim().is_empty());
    let total_vis_cols = (usize::from(show_row_col) + data_col_count).max(1);
    PreparedEmbeddedGrid { headers, row_labels, rows, data_col_count, show_hdr_row, show_row_col, total_vis_cols }
}

fn compute_embedded_col_xs(
    bounds: RectPt,
    prepared: &PreparedEmbeddedGrid,
    bold_headers: bool,
    max_data_rows: usize,
    font_pt: f64,
    typography: &ExportTypography,
) -> (Vec<f64>, Vec<f64>) {
    let mut desired_widths = vec![24.0_f64; prepared.total_vis_cols];
    if prepared.show_row_col {
        let w = prepared
            .row_labels
            .iter()
            .take(max_data_rows)
            .map(|l| measure_text_pt_with_typography(&embedded_table_rich(l, bold_headers), font_pt, typography, None).width_pt + 10.0)
            .fold(24.0_f64, f64::max);
        if let Some(first_w) = desired_widths.first_mut() {
            *first_w = w;
        }
    }
    let dc_offset = usize::from(prepared.show_row_col);
    for c in 0..prepared.data_col_count {
        let mut w = if prepared.show_hdr_row {
            prepared
                .headers
                .get(c)
                .map_or(24.0, |h| measure_text_pt_with_typography(&embedded_table_rich(h, bold_headers), font_pt, typography, None).width_pt + 10.0)
        } else {
            24.0
        };
        for r in 0..max_data_rows {
            if let Some(cell) = prepared.rows.get(r).and_then(|row| row.get(c)) {
                w = w.max(measure_text_pt_with_typography(&embedded_table_rich(cell, false), font_pt, typography, None).width_pt + 10.0);
            }
        }
        if let Some(slot) = desired_widths.get_mut(dc_offset + c) {
            *slot = w;
        }
    }
    let total_desired: f64 = desired_widths.iter().sum::<f64>().max(1.0);
    let col_widths: Vec<f64> = if total_desired > bounds.width {
        crate::table_layout::shrink_auto_columns(&desired_widths, bounds.width)
    } else {
        desired_widths.into_iter().map(|w| w * bounds.width / total_desired).collect()
    };
    let mut col_xs = Vec::with_capacity(col_widths.len() + 1);
    let mut cur_x = bounds.x;
    col_xs.push(cur_x);
    for &cw in &col_widths {
        cur_x += cw;
        col_xs.push(cur_x);
    }
    (col_widths, col_xs)
}

fn resolve_embedded_row_budget(
    rows_len: usize,
    extra_truncated: usize,
    fit_rows: usize,
    sheet_id: &SheetId,
    warnings: &mut Vec<ChartWarning>,
) -> (usize, Option<usize>) {
    let has_truncation = rows_len > fit_rows || extra_truncated > 0;
    if !has_truncation {
        return (rows_len, None);
    }
    let (shown, footer_opt) = if fit_rows >= 2 {
        let shown = (fit_rows - 1).min(rows_len);
        let omitted = rows_len.saturating_sub(shown).saturating_add(extra_truncated);
        (shown, Some(omitted))
    } else {
        let shown = fit_rows.min(rows_len);
        (shown, None)
    };
    let omitted = rows_len.saturating_sub(shown).saturating_add(extra_truncated);
    if omitted > 0 {
        warnings
            .push(ChartWarning::new("embedded_table_truncated", format!("embedded table '{sheet_id}' omitted {omitted} row(s) that did not fit")));
    }
    (shown, footer_opt)
}

fn embedded_result_status_banner(doc: &ProjectDocument, sheet_id: &SheetId, warnings: &mut Vec<ChartWarning>) -> Option<(&'static str, bool)> {
    let res = doc.result_sheet(sheet_id)?;
    match res.status {
        ResultStatus::FrozenStale => {
            warnings.push(ChartWarning::new(
                "stale_embedded_result_table",
                format!("embedded result table '{sheet_id}' uses frozen stale output; upstream data may have changed"),
            ));
            Some(("Frozen (stale)", true))
        }
        ResultStatus::ImportedStale => {
            warnings.push(ChartWarning::new(
                "stale_embedded_result_table",
                format!("embedded result table '{sheet_id}' uses stale imported output; upstream data may have changed"),
            ));
            Some(("Imported (stale)", true))
        }
        ResultStatus::Imported => Some(("Imported", false)),
        ResultStatus::UpToDate if res.is_imported() => Some(("Imported", false)),
        _ => None,
    }
}

fn emit_embedded_status_banner(
    scene: &mut ChartScene,
    bounds: RectPt,
    banner_h: f64,
    font_pt: f64,
    status_banner: Option<(&'static str, bool)>,
    grid_stroke: Option<StrokePaint>,
    border_segments: &mut Vec<crate::table_layout::TableBorderSegment>,
) {
    let Some((banner_text, is_stale)) = status_banner else {
        return;
    };
    let banner_bg = if is_stale { Rgba8::rgb(254, 243, 199) } else { Rgba8::rgb(236, 242, 248) };
    let banner_fg = if is_stale { Rgba8::rgb(146, 64, 14) } else { Rgba8::rgb(55, 65, 81) };
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(bounds.x, bounds.y, bounds.width, banner_h)),
        fill: Some(FillPaint::solid(banner_bg)),
        stroke: None,
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: embedded_table_rich(banner_text, true),
        anchor_pt: PointPt::new(bounds.x + 4.0, bounds.y + font_pt + 2.0),
        anchor: TextAnchor::Start,
        font_size_pt: font_pt,
        rotation_deg: 0.0,
        color: banner_fg,
    }));
    if let Some(gs) = grid_stroke {
        border_segments.push(crate::table_layout::TableBorderSegment::horizontal(
            bounds.y + banner_h,
            bounds.x,
            bounds.right(),
            gs,
            crate::table_layout::StrokePriority::CellStroke,
        ));
    }
}

/// Shared multi-column embedded table renderer used by all graph annotations and layout live tables.
#[doc(hidden)]
pub fn render_styled_embedded_table_with_typography(
    scene: &mut ChartScene,
    doc: &ProjectDocument,
    spec: &EmbeddedTableDrawSpec<'_>,
    extra_table_work: Option<&mut usize>,
    typography: &ExportTypography,
) -> Result<(), ChartError> {
    let bounds = spec.bounds;
    if !bounds.x.is_finite()
        || !bounds.y.is_finite()
        || !bounds.width.is_finite()
        || !bounds.height.is_finite()
        || bounds.width < 0.0
        || bounds.height < 0.0
    {
        scene.warnings.push(ChartWarning::new("non_finite_annotation", "skipped embedded table with invalid bounds"));
        return Ok(());
    }
    let Some(grid) = resolve_embedded_grid(scene, doc, spec) else {
        if let Some(extra_work) = extra_table_work.as_deref() {
            crate::scene::check_layout_primitive_budget(scene.primitives.len().saturating_add(*extra_work), 1, "layout missing table placeholder")?;
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::rect(bounds),
                fill: None,
                stroke: Some(StrokePaint::solid(Rgba8::rgb(160, 160, 160), 0.75)),
                clip: None,
            });
        }
        return Ok(());
    };

    let status_banner = embedded_result_status_banner(doc, spec.sheet_id, &mut scene.warnings);
    let prepared = prepare_embedded_table_grid(&grid, spec);
    let PreparedEmbeddedGrid { headers, row_labels, rows, data_col_count, show_hdr_row, show_row_col, total_vis_cols } = &prepared;
    let (data_col_count, show_hdr_row, show_row_col, total_vis_cols) = (*data_col_count, *show_hdr_row, *show_row_col, *total_vis_cols);
    let style = spec.style;

    let prims_before = scene.primitives.len();
    let font_pt = if style.font_size_pt.is_finite() && style.font_size_pt > 0.0 { style.font_size_pt } else { 7.5 };
    let row_h = (font_pt * 1.65).max(10.5);
    let banner_h = if status_banner.is_some() { row_h } else { 0.0 };
    let content_top_y = bounds.y + banner_h;
    let avail_h = (bounds.height - banner_h).max(0.0);
    let fit_rows = ((avail_h / row_h).floor() as usize).saturating_sub(usize::from(show_hdr_row));
    let extra_truncated = if style.transpose { 0 } else { grid.truncated_rows };
    let (max_data_rows, omitted_footer_count) =
        resolve_embedded_row_budget(rows.len(), extra_truncated, fit_rows, spec.sheet_id, &mut scene.warnings);
    let show_footer_row = omitted_footer_count.is_some_and(|n| n > 0);
    let total_drawn_body_rows = max_data_rows + usize::from(show_footer_row);
    let est_cells = (total_drawn_body_rows.saturating_add(usize::from(show_hdr_row)))
        .saturating_mul(total_vis_cols)
        .saturating_add(usize::from(status_banner.is_some()));
    if let Some(extra_work) = extra_table_work.as_deref() {
        crate::scene::check_layout_primitive_budget(scene.primitives.len().saturating_add(*extra_work), est_cells, "layout table")?;
    }

    if bounds.width <= 4.0 || bounds.height <= 4.0 {
        if let Some(extra_work) = extra_table_work {
            *extra_work = extra_work.saturating_add(est_cells);
        }
        return Ok(());
    }

    let dc_offset = usize::from(show_row_col);
    let (col_widths, col_xs) = compute_embedded_col_xs(bounds, &prepared, style.bold_headers, max_data_rows, font_pt, typography);

    scene.primitives.push(ScenePrimitive::PushClip { rect: bounds });
    if let Some(bg) = style.fill_color {
        scene.primitives.push(ScenePrimitive::Path { path: Path2D::rect(bounds), fill: Some(FillPaint::solid(bg)), stroke: None, clip: None });
        if show_hdr_row {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::rect(RectPt::new(bounds.x, content_top_y, bounds.width, row_h)),
                fill: Some(FillPaint::solid(Rgba8::rgb(238, 241, 246))),
                stroke: None,
                clip: None,
            });
        }
    }

    let draw_grid = style.gridline_width_pt.is_finite() && style.gridline_width_pt > 0.0;
    let grid_stroke = if draw_grid {
        let ga = ((u16::from(style.border_color.a) * 140) / 255).max(40) as u8;
        Some(StrokePaint::solid(style.border_color.with_alpha(ga), style.gridline_width_pt))
    } else {
        None
    };

    let mut border_segments: Vec<crate::table_layout::TableBorderSegment> = Vec::new();
    emit_embedded_status_banner(scene, bounds, banner_h, font_pt, status_banner, grid_stroke, &mut border_segments);

    if show_hdr_row {
        for c in 0..data_col_count {
            let Some(&col_x) = col_xs.get(dc_offset + c) else { continue };
            let x = col_x + 4.0;
            let hdr = headers.get(c).map(String::as_str).unwrap_or("");
            if hdr.trim().is_empty() {
                continue;
            }
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: embedded_table_rich(hdr, style.bold_headers),
                anchor_pt: PointPt::new(x, content_top_y + font_pt + 2.5),
                anchor: TextAnchor::Start,
                font_size_pt: font_pt,
                rotation_deg: 0.0,
                color: Rgba8::BLACK,
            }));
        }
    }

    for r in 0..max_data_rows {
        let row_idx_visual = r + usize::from(show_hdr_row);
        let y_top = content_top_y + (row_idx_visual as f64) * row_h;
        if let Some(gs) = grid_stroke
            && row_idx_visual > 0
        {
            let prio = if show_hdr_row && row_idx_visual == 1 {
                crate::table_layout::StrokePriority::CellStroke
            } else {
                crate::table_layout::StrokePriority::GridStroke
            };
            border_segments.push(crate::table_layout::TableBorderSegment::horizontal(y_top, bounds.x, bounds.right(), gs, prio));
        }
        let baseline_y = y_top + font_pt + 2.0;
        if show_row_col && let Some(&first_x) = col_xs.first() {
            let lbl = row_labels.get(r).map(String::as_str).unwrap_or("");
            if !lbl.trim().is_empty() {
                scene.primitives.push(ScenePrimitive::Text(PositionedText {
                    rich: embedded_table_rich(lbl, style.bold_headers),
                    anchor_pt: PointPt::new(first_x + 4.0, baseline_y),
                    anchor: TextAnchor::Start,
                    font_size_pt: font_pt,
                    rotation_deg: 0.0,
                    color: Rgba8::BLACK,
                }));
            }
        }
        if let Some(row_cells) = rows.get(r) {
            for c in 0..data_col_count {
                let Some(&col_x) = col_xs.get(dc_offset + c) else { continue };
                let cell_txt = row_cells.get(c).map(String::as_str).unwrap_or("");
                if cell_txt.is_empty() {
                    continue;
                }
                scene.primitives.push(ScenePrimitive::Text(PositionedText {
                    rich: embedded_table_rich(cell_txt, false),
                    anchor_pt: PointPt::new(col_x + 4.0, baseline_y),
                    anchor: TextAnchor::Start,
                    font_size_pt: font_pt,
                    rotation_deg: 0.0,
                    color: Rgba8::rgb(25, 25, 25),
                }));
            }
        }
    }

    if let Some(omitted) = omitted_footer_count.filter(|&n| n > 0) {
        let row_idx_visual = max_data_rows + usize::from(show_hdr_row);
        let y_top = content_top_y + (row_idx_visual as f64) * row_h;
        if let Some(gs) = grid_stroke
            && row_idx_visual > 0
        {
            border_segments.push(crate::table_layout::TableBorderSegment::horizontal(
                y_top,
                bounds.x,
                bounds.right(),
                gs,
                crate::table_layout::StrokePriority::GridStroke,
            ));
        }
        let footer_text = if omitted == 1 { String::from("+1 more row") } else { format!("+{omitted} more rows") };
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: embedded_table_rich(&footer_text, false),
            anchor_pt: PointPt::new(bounds.x + 4.0, y_top + font_pt + 2.0),
            anchor: TextAnchor::Start,
            font_size_pt: font_pt,
            rotation_deg: 0.0,
            color: Rgba8::rgb(95, 100, 110),
        }));
    }

    if let Some(gs) = grid_stroke {
        let vis_rows_total = total_drawn_body_rows + usize::from(show_hdr_row);
        let table_h = ((vis_rows_total as f64) * row_h).min(avail_h);
        for &vx in col_xs.iter().skip(1).take(col_widths.len().saturating_sub(1)) {
            border_segments.push(crate::table_layout::TableBorderSegment::vertical(
                vx,
                content_top_y,
                content_top_y + table_h,
                gs,
                crate::table_layout::StrokePriority::GridStroke,
            ));
        }
    }
    let outer_stroke = (style.outer_border_width_pt.is_finite() && style.outer_border_width_pt > 0.0).then(|| {
        let mut outer = StrokePaint::solid(style.border_color, style.outer_border_width_pt);
        outer.cap = crate::scene::LineCap::Square;
        outer
    });
    if let Some(outer) = outer_stroke {
        border_segments.extend(crate::table_layout::TableBorderSegment::rect_frame(bounds, outer, crate::table_layout::StrokePriority::ExplicitLine));
    }

    let coalesced_borders = crate::table_layout::coalesce_table_borders(&border_segments);
    for seg in coalesced_borders.iter().filter(|s| s.priority != crate::table_layout::StrokePriority::ExplicitLine) {
        scene.primitives.push(seg.to_scene_primitive());
    }
    scene.primitives.push(ScenePrimitive::PopClip);

    let explicit: Vec<crate::table_layout::TableBorderSegment> =
        coalesced_borders.iter().filter(|s| s.priority == crate::table_layout::StrokePriority::ExplicitLine).copied().collect();
    if let Some(outer) = outer_stroke
        && explicit_matches_outer_frame(&explicit, bounds, outer)
    {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(bounds),
            fill: None,
            stroke: Some(StrokePaint::solid(style.border_color, style.outer_border_width_pt)),
            clip: None,
        });
    } else {
        for seg in explicit {
            scene.primitives.push(seg.to_scene_primitive());
        }
    }

    if let Some(extra_work) = extra_table_work {
        let pushed = scene.primitives.len().saturating_sub(prims_before);
        *extra_work = extra_work.saturating_add(est_cells.saturating_sub(pushed));
        crate::scene::check_layout_primitive_budget(scene.primitives.len().saturating_add(*extra_work), 0, "layout table")?;
    }
    Ok(())
}

fn explicit_matches_outer_frame(explicit: &[crate::table_layout::TableBorderSegment], bounds: RectPt, outer: StrokePaint) -> bool {
    if explicit.len() != 4 {
        return false;
    }
    let expected = crate::table_layout::TableBorderSegment::rect_frame(bounds, outer, crate::table_layout::StrokePriority::ExplicitLine);
    expected.iter().all(|exp| {
        explicit.iter().any(|got| {
            got.orientation == exp.orientation
                && (got.fixed_pt - exp.fixed_pt).abs() <= 1e-9
                && (got.start_pt - exp.start_pt).abs() <= 1e-9
                && (got.end_pt - exp.end_pt).abs() <= 1e-9
                && got.stroke == exp.stroke
        })
    })
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        Cell, ColumnDesignHint, ColumnTable, DataSheet, EmbeddedTableStyle, ProjectDocument, SheetId, SubcolumnMode, TableArchetype,
    };
    use curvebook_text::ExportTypography;

    use super::{EmbeddedTableDrawSpec, render_styled_embedded_table_with_typography};
    use crate::scene::{ChartScene, RectPt, ScenePrimitive};

    #[test]
    fn cb_1711_embedded_table_selects_rows_before_limit_expands_column_subcols_and_reports_truncation() {
        let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 1, 30).expect("col");
        col.data_sets[0].title = String::from("GroupA");
        for r in 0..30 {
            col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64 * 10.0);
            col.data_sets[0].cells[r][1] = Cell::number(1.5);
            col.data_sets[0].cells[r][2] = Cell::number(4.0);
        }
        let ds = DataSheet::new(SheetId::new("col-30"), "Col30", TableArchetype::Column(col)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add ds");
        let typo = ExportTypography::bundled_only();

        // 1. Selecting row index 24 (25th row) of a 30-row table must render value "250" and subcols.
        let mut sc_sel = ChartScene::new("s1", "S1", 400.0, 200.0, None);
        let style = EmbeddedTableStyle::default();
        render_styled_embedded_table_with_typography(
            &mut sc_sel,
            &doc,
            &EmbeddedTableDrawSpec {
                sheet_id: &SheetId::new("col-30"),
                tab_id: None,
                selected_rows: Some(&[24]),
                selected_cols: None,
                bounds: RectPt::new(10.0, 10.0, 300.0, 80.0),
                style: &style,
                missing_warning_code: "missing_table",
            },
            None,
            typo,
        )
        .expect("render selected");
        let texts_sel: Vec<String> = sc_sel
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect();
        assert!(texts_sel.iter().any(|t| t == "250"), "CB-1711: row 25 value must render after row selection: {texts_sel:?}");
        assert!(texts_sel.iter().any(|t| t == "1.5"), "CB-1711: Column table subcolumn 2 must render: {texts_sel:?}");
        assert!(sc_sel.warnings.is_empty(), "selected single row fits without truncation warning");

        // 2. Rendering all 30 rows in a short box must emit "+N more rows" footer + warning.
        let mut sc_trunc = ChartScene::new("s2", "S2", 400.0, 200.0, None);
        render_styled_embedded_table_with_typography(
            &mut sc_trunc,
            &doc,
            &EmbeddedTableDrawSpec {
                sheet_id: &SheetId::new("col-30"),
                tab_id: None,
                selected_rows: None,
                selected_cols: None,
                bounds: RectPt::new(10.0, 10.0, 300.0, 75.0),
                style: &style,
                missing_warning_code: "missing_table",
            },
            None,
            typo,
        )
        .expect("render truncated");
        let texts_trunc: Vec<String> = sc_trunc
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect();
        assert!(
            texts_trunc.iter().any(|t| t.starts_with('+') && t.contains("more rows")),
            "CB-1711: truncated table must show '+N more rows' footer: {texts_trunc:?}"
        );
        assert!(
            sc_trunc.warnings.iter().any(|w| w.code == "embedded_table_truncated"),
            "CB-1711: truncated table must emit embedded_table_truncated warning: {:?}",
            sc_trunc.warnings
        );
    }
}
