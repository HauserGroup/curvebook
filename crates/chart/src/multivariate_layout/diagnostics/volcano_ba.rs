//! Volcano plot (`-log10(p)` / `-log10(q)` vs `log2FC` / difference) at omics scale
//! and Bland–Altman agreement diagnostic plot builders (`R26.11`).

use std::collections::{HashMap, HashSet};

use curvebook_doc::{
    AnalysisKind, CropInsetsPt, DataSheet, GraphSheet, ImageMimeKind, LognormalRowTestMode, MAX_VOLCANO_AUTO_LABELS, MAX_VOLCANO_PINNED_LABELS,
    ProjectDocument, ResultCell, ResultSheet, ResultTab, ResultTabKind, TableArchetype, VolcanoLabelMode, VolcanoLabelRank, VolcanoNsRenderMode,
};
use curvebook_math::dist::norm_two_sided_isf;
use curvebook_math::sum::sample_sd;
use curvebook_math::{ConfidenceLevel, SafeClamp};
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_stats::two_group::bland_altman;
use curvebook_text::RichText;

use super::super::multivariate::cell_token;
use super::scatter_common::{
    DiagScatterStyle, apply_default_axis_titles, diag_circle_marker, diag_points_xy_extents, emit_diag_scatter_points, emit_empty_diagnostic,
    emit_horizontal_ref_line, emit_vertical_ref_line, format_diag_compact_value, is_kept, layout_diag_xy_frame, proportional_axis_pad,
    warn_hidden_marks,
};
use super::{
    DiagPoint, active_xy_pairs_with_sources, find_header_col, find_matching_result_checked, find_matching_result_where_checked,
    has_blocked_matching_result, resolve_analysis_source_data_sheet, resolve_source_data_sheet_checked, result_cell_num, result_cell_p_or_num,
};
use crate::PointOverrideIndex;
use crate::markers::{MarkerSizingMode, emit_marker};
use crate::scales::label_layout::{LabelRepelConfig, RepelLabelInput, place_repelled_labels};
use crate::scales::{LegendEntry, LegendPlacement, render_legend_with_placement};
use crate::scene::{
    ChartError, ChartScene, ChartWarning, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, SceneRasterImage, SourceCellId, TextAnchor,
};
use crate::survival_cat::{PlotMarginConfig, solid_stroke, text_metrics};
use crate::xy::format_point_value;

const VOLCANO_NS_RASTER_THRESHOLD: usize = 2_500;
const VOLCANO_P_ZERO_FLOOR: f64 = 1e-300;
const VOLCANO_MAX_OBSTACLE_HITS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VolcanoYMetric {
    RawP,
    AdjustedP,
    FdrQ,
    PreTransformedNegLog10,
}

impl VolcanoYMetric {
    fn axis_title(self) -> &'static str {
        match self {
            Self::FdrQ => "-log10(q)",
            Self::AdjustedP => "-log10(adj. P)",
            Self::RawP | Self::PreTransformedNegLog10 => "-log10(P)",
        }
    }

    fn summary_label(self) -> &'static str {
        match self {
            Self::FdrQ => "-log10q",
            Self::AdjustedP => "-log10adjP",
            Self::RawP | Self::PreTransformedNegLog10 => "-log10P",
        }
    }
}

struct VolcanoPoint {
    diag: DiagPoint,
    significant: Option<bool>,
    p_zero_capped: bool,
}

struct VolcanoExtracted {
    points: Vec<VolcanoPoint>,
    is_difference_units: bool,
    y_metric: VolcanoYMetric,
    result_p_threshold: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VolcanoClass {
    Up,
    Down,
    Ns,
}

// 2b. Volcano Plot (-log10(p) / -log10(q) vs log2FC or Difference + Omics-Scale Hygiene)

fn resolve_volcano_p_zero_ceiling(points: &mut [VolcanoPoint], p_thresh: f64, warnings: &mut Vec<ChartWarning>) -> Option<f64> {
    let mut y_finite_max = 0.0_f64;
    let mut capped_count = 0_usize;
    for pt in points.iter() {
        if pt.p_zero_capped {
            capped_count += 1;
        } else if pt.diag.y.is_finite() {
            y_finite_max = y_finite_max.max(pt.diag.y);
        }
    }
    if capped_count == 0 {
        return None;
    }
    let ceil_val = if y_finite_max > 0.0 { (y_finite_max * 1.08).max(p_thresh + 1.0) } else { (p_thresh + 1.0).max(10.0) };
    for pt in points.iter_mut() {
        if pt.p_zero_capped {
            pt.diag.y = ceil_val;
        }
    }
    warnings.push(ChartWarning::new(
        "volcano_p_zero_capped",
        format!("{capped_count} feature(s) with underflow p = 0 capped at ceiling {}", format_point_value(ceil_val)),
    ));
    Some(ceil_val)
}

fn classify_volcano_points(
    pts: &[VolcanoPoint],
    fc_cuts_opt: Option<(f64, f64)>,
    p_thresh: f64,
    use_result_sig: bool,
) -> (Vec<VolcanoClass>, usize, usize, usize) {
    const VOLCANO_FC_EPS: f64 = 1e-12;
    let mut classes = Vec::with_capacity(pts.len());
    let (mut n_up, mut n_down, mut n_ns) = (0_usize, 0_usize, 0_usize);
    for pt in pts {
        let (fc, neg_log_p) = (pt.diag.x, pt.diag.y);
        let is_sig = if use_result_sig && let Some(sig) = pt.significant { sig } else { neg_log_p >= p_thresh };
        let cls = match fc_cuts_opt {
            Some((_, fc_pos)) if is_sig && fc >= fc_pos - VOLCANO_FC_EPS * fc_pos.abs().max(1.0) => {
                n_up += 1;
                VolcanoClass::Up
            }
            Some((fc_neg, _)) if is_sig && fc <= fc_neg + VOLCANO_FC_EPS * fc_neg.abs().max(1.0) => {
                n_down += 1;
                VolcanoClass::Down
            }
            Some(_) => {
                n_ns += 1;
                VolcanoClass::Ns
            }
            None if is_sig && fc > 0.0 => {
                n_up += 1;
                VolcanoClass::Up
            }
            None if is_sig && fc < 0.0 => {
                n_down += 1;
                VolcanoClass::Down
            }
            None => {
                n_ns += 1;
                VolcanoClass::Ns
            }
        };
        classes.push(cls);
    }
    (classes, n_up, n_down, n_ns)
}

fn emit_volcano_ns_cloud(scene: &mut ChartScene, ns_raster_coords: &[(f64, f64)], mode: VolcanoNsRenderMode, ns_col: Rgba8, plot_rect: RectPt) {
    let use_raster_ns = match mode {
        VolcanoNsRenderMode::Raster => !ns_raster_coords.is_empty(),
        VolcanoNsRenderMode::Vector => false,
        VolcanoNsRenderMode::Auto => ns_raster_coords.len() > VOLCANO_NS_RASTER_THRESHOLD,
    };
    if use_raster_ns {
        if let Some(raster_prim) = rasterize_volcano_ns_cloud(ns_raster_coords, plot_rect, ns_col, 1.8) {
            scene.primitives.push(raster_prim);
        }
        return;
    }
    if ns_raster_coords.is_empty() {
        return;
    }
    let mut seen_cells: HashSet<(i32, i32)> = HashSet::with_capacity(ns_raster_coords.len().min(4096));
    let deduplicate = ns_raster_coords.len() > 400;
    let ns_marker = MarkerStyle {
        shape: MarkerShape::Circle,
        fill_mode: MarkerFillMode::Filled,
        size_pt: 3.6,
        fill_color: ns_col,
        stroke_color: ns_col,
        stroke_width_pt: 0.0,
    };
    for &(px, py) in ns_raster_coords {
        if deduplicate {
            let cell = ((px * 2.0).round() as i32, (py * 2.0).round() as i32);
            if !seen_cells.insert(cell) {
                continue;
            }
        }
        emit_marker(&mut scene.primitives, PointPt::new(px, py), &ns_marker, Some(plot_rect));
    }
}

fn emit_volcano_legend_or_counts(
    scene: &mut ChartScene,
    frame_graph: &GraphSheet,
    doc: &ProjectDocument,
    labels: (String, String, String),
    colors: (Rgba8, Rgba8, Rgba8),
    show_hit_counts: bool,
    typography: &curvebook_text::ExportTypography,
) {
    let (up_lbl, down_lbl, ns_lbl) = labels;
    let (up_col, down_col, ns_col) = colors;
    let r = scene.plot_rect_pt;
    if frame_graph.spec.legend.visible {
        let entries = vec![
            LegendEntry::marker(up_lbl, MarkerStyle { fill_color: up_col, stroke_color: up_col, size_pt: 5.0, ..MarkerStyle::default() }),
            LegendEntry::marker(down_lbl, MarkerStyle { fill_color: down_col, stroke_color: down_col, size_pt: 5.0, ..MarkerStyle::default() }),
            LegendEntry::marker(ns_lbl, MarkerStyle { fill_color: ns_col, stroke_color: ns_col, size_pt: 4.5, ..MarkerStyle::default() }),
        ];
        let info_id = doc.paired_info_sheet_id(&frame_graph.spec.primary_source_sheet_id);
        let style = crate::resolve_figure_style(doc, &frame_graph.spec);
        let _ = render_legend_with_placement(
            &frame_graph.spec.legend,
            &entries,
            doc,
            info_id,
            LegendPlacement {
                outside_right: true,
                marker_sizing: MarkerSizingMode::from_profile(style.profile),
                style: Some(style),
                ..Default::default()
            },
            scene,
            typography,
        );
    } else if show_hit_counts {
        let style = crate::resolve_figure_style(doc, &frame_graph.spec);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(format!("{up_lbl} · {down_lbl} · {ns_lbl}")),
            anchor_pt: PointPt::new(r.right() - 4.0, r.y + 10.0),
            anchor: TextAnchor::End,
            font_size_pt: style.dense_pt,
            rotation_deg: 0.0,
            color: Rgba8::rgb(45, 52, 64),
        }));
    }
}

pub(in crate::multivariate_layout) fn compile_volcano(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let mut extracted = extract_volcano_points(graph, doc, &mut scene.warnings);
    if extracted.points.is_empty() {
        return emit_empty_diagnostic(scene, "empty_volcano", "no fold-change / p-value observations for volcano plot");
    }

    let is_difference_units = extracted.is_difference_units;

    let volc = &graph.spec.volcano;
    let has_user_x_thresholds = !graph.spec.x_axis.thresholds.is_empty();
    let has_user_y_thresholds = !graph.spec.y_axis.thresholds.is_empty();
    let (fc_cuts_opt, default_p_thresh) = super::volcano_thresholds(&graph.spec, is_difference_units);
    let p_thresh = if let Some(p) = volc.p_threshold.filter(|p| p.is_finite() && *p > 0.0 && *p < 1.0) {
        -p.log10()
    } else if has_user_y_thresholds {
        default_p_thresh
    } else {
        extracted.result_p_threshold.unwrap_or(default_p_thresh)
    };

    let y_ceil = resolve_volcano_p_zero_ceiling(&mut extracted.points, p_thresh, &mut scene.warnings);
    let pts = extracted.points;
    let (x_min, x_max) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.diag.x), b.max(p.diag.x)));
    let (y_min, y_max) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.diag.y), b.max(p.diag.y)));
    let raw_x_abs = x_min.abs().max(x_max.abs());
    let x_abs = if let Some((fc_neg, fc_pos)) = fc_cuts_opt {
        let base = raw_x_abs.max(fc_neg.abs()).max(fc_pos.abs());
        if base > 0.0 { base * 1.1 } else { 1.1 }
    } else if raw_x_abs > 0.0 {
        raw_x_abs * 1.1
    } else {
        1.0
    };

    let default_x_title = if is_difference_units { "Difference (A - B)" } else { "log2 Fold Change" };
    let default_y_title = extracted.y_metric.axis_title();
    let mut frame_graph = apply_default_axis_titles(graph, default_x_title, default_y_title, true);
    let primary_row_factor = resolve_source_data_sheet_checked(graph, doc, &mut Vec::new()).and_then(|ds| match &ds.archetype {
        TableArchetype::Grouped(g) => Some(g.row_factor_title.as_str()),
        _ => None,
    });
    if matches!(frame_graph.spec.x_axis.title.trim(), "Row" | "Row factor")
        || primary_row_factor.is_some_and(|rf| frame_graph.spec.x_axis.title == rf)
    {
        frame_graph.spec.x_axis.title = String::from(default_x_title);
    }

    let up_col = volc.up_color.unwrap_or(Rgba8::rgb(213, 94, 0));
    let down_col = volc.down_color.unwrap_or(Rgba8::rgb(0, 114, 178));
    let ns_col = volc.ns_color.unwrap_or(Rgba8::rgb(145, 153, 163)).with_alpha((volc.ns_alpha.clamp_or_lo(0.05, 1.0) * 255.0).round() as u8);

    let (classes, n_up, n_down, n_ns) = classify_volcano_points(&pts, fc_cuts_opt, p_thresh, volc.p_threshold.is_none() && !has_user_y_thresholds);
    let up_lbl = if volc.show_hit_counts { format!("Up ({n_up})") } else { String::from("Up") };
    let down_lbl = if volc.show_hit_counts { format!("Down ({n_down})") } else { String::from("Down") };
    let ns_lbl = if volc.show_hit_counts { format!("Below threshold ({n_ns})") } else { String::from("Below threshold") };
    let legend_box_width_pt = crate::scales::auto_legend_box_width_pt(
        &frame_graph.spec.legend,
        [up_lbl.as_str(), down_lbl.as_str(), ns_lbl.as_str()],
        doc,
        None,
        typography,
    );

    let y_hi = (y_max.max(p_thresh + 0.5)) * 1.1;
    let (x_axis, y_axis) = layout_diag_xy_frame(
        scene,
        &frame_graph,
        doc,
        (-x_abs, x_abs),
        (0.0_f64.min(y_min), y_hi),
        PlotMarginConfig { has_legend: frame_graph.spec.legend.visible, legend_box_width_pt, ..PlotMarginConfig::default() },
        typography,
    );

    let r = scene.plot_rect_pt;
    let override_idx = PointOverrideIndex::new(&graph.spec);
    let x_summary_prefix = if is_difference_units { "Difference" } else { "log2FC" };
    let y_summary_prefix = extracted.y_metric.summary_label();

    let mut ns_raster_coords: Vec<(f64, f64)> = Vec::new();
    let mut vector_indices: Vec<usize> = Vec::new();
    let mut mapped_xy: Vec<Option<(f64, f64)>> = Vec::with_capacity(pts.len());
    if crate::scene::active_hover_meta_mode() != crate::scene::HoverMetaMode::Disabled {
        scene.plotted_points.reserve(pts.len());
    }

    for (idx, (pt, &cls)) in pts.iter().zip(classes.iter()).enumerate() {
        let (Some((_, px)), Some((_, py))) = (x_axis.map_value(pt.diag.x), y_axis.map_value(pt.diag.y)) else {
            mapped_xy.push(None);
            continue;
        };
        mapped_xy.push(Some((px, py)));
        let has_override =
            override_idx.has_override_for_col(&pt.diag.source.sheet_id, pt.diag.source.col, pt.diag.source.row, Some(pt.diag.source.subcol));
        if cls != VolcanoClass::Ns || pt.p_zero_capped || has_override {
            vector_indices.push(idx);
        } else {
            ns_raster_coords.push((px, py));
        }
        if !has_override {
            scene.push_plotted_point(PointPt::new(px, py), if cls == VolcanoClass::Ns { 3.0 } else { 3.5 }, || {
                let summary = if pt.p_zero_capped {
                    format!("{x_summary_prefix}={}, p = 0 (capped)", format_point_value(pt.diag.x))
                } else {
                    crate::xy::format_labeled_xy_summary(x_summary_prefix, pt.diag.x, y_summary_prefix, pt.diag.y)
                };
                (pt.diag.source.clone(), pt.diag.series_label.clone(), summary)
            });
        }
    }

    warn_hidden_marks(scene, pts.iter().zip(&mapped_xy).filter(|(p, m)| m.is_none() && is_kept(&override_idx, &p.diag)).count(), "point");
    emit_volcano_ns_cloud(scene, &ns_raster_coords, volc.ns_render_mode, ns_col, r);

    let crosshair_stroke = solid_stroke(Rgba8::rgb(110, 118, 128), 1.0, LineDashStyle::Dashed);
    if let Some((fc_neg, fc_pos)) = fc_cuts_opt {
        for xv in [fc_neg, fc_pos] {
            emit_vertical_ref_line(scene, &x_axis, &y_axis, xv, crosshair_stroke);
        }
    } else if !has_user_x_thresholds {
        emit_vertical_ref_line(scene, &x_axis, &y_axis, 0.0, crosshair_stroke);
    }
    emit_horizontal_ref_line(scene, &x_axis, &y_axis, p_thresh, crosshair_stroke);
    if let Some(ceil_y) = y_ceil {
        emit_horizontal_ref_line(scene, &x_axis, &y_axis, ceil_y, solid_stroke(Rgba8::rgba(120, 128, 140, 165), 0.75, LineDashStyle::Dotted));
    }

    for &idx in &vector_indices {
        let (Some(pt), Some(&cls), Some(Some((px, py)))) = (pts.get(idx), classes.get(idx), mapped_xy.get(idx).copied()) else {
            continue;
        };
        let col = match cls {
            VolcanoClass::Up => up_col,
            VolcanoClass::Down => down_col,
            VolcanoClass::Ns => ns_col,
        };
        let mut base_marker =
            diag_circle_marker(&graph.spec, col, if cls == VolcanoClass::Ns { 3.8 } else { 5.0 }, if cls == VolcanoClass::Ns { 0.0 } else { 0.4 });
        if pt.p_zero_capped {
            base_marker.shape = MarkerShape::TriangleUp;
            base_marker.size_pt = 6.0;
        }
        let Some(marker) = override_idx.resolve_marker_for_col(
            &pt.diag.source.sheet_id,
            pt.diag.source.col,
            pt.diag.source.row,
            Some(pt.diag.source.subcol),
            base_marker,
        ) else {
            continue;
        };
        let center_pt = PointPt::new(px, py);
        emit_marker(&mut scene.primitives, center_pt, &marker, Some(r));
        if override_idx.has_override_for_col(&pt.diag.source.sheet_id, pt.diag.source.col, pt.diag.source.row, Some(pt.diag.source.subcol)) {
            scene.push_plotted_point(center_pt, (marker.size_pt * 0.5).max(3.0), || {
                let summary = if pt.p_zero_capped {
                    format!("{x_summary_prefix}={}, p = 0 (capped)", format_point_value(pt.diag.x))
                } else {
                    crate::xy::format_labeled_xy_summary(x_summary_prefix, pt.diag.x, y_summary_prefix, pt.diag.y)
                };
                (pt.diag.source.clone(), pt.diag.series_label.clone(), summary)
            });
        }
    }

    let style = crate::resolve_figure_style(doc, &graph.spec);
    emit_volcano_labels(scene, graph, &style, VolcanoLabelData { pts: &pts, classes: &classes, mapped_xy: &mapped_xy }, r, typography);
    emit_volcano_legend_or_counts(scene, &frame_graph, doc, (up_lbl, down_lbl, ns_lbl), (up_col, down_col, ns_col), volc.show_hit_counts, typography);

    Ok(())
}

fn rasterize_volcano_ns_cloud(coords: &[(f64, f64)], plot_rect: RectPt, color: Rgba8, radius_pt: f64) -> Option<ScenePrimitive> {
    if coords.is_empty() || plot_rect.width <= 1.0 || plot_rect.height <= 1.0 || color.a == 0 {
        return None;
    }
    // 300 DPI rasterization capped at 2048 px on the longest side keeps RGBA payloads bounded.
    let base_scale: f64 = 300.0 / 72.0;
    let max_dim_pt = plot_rect.width.max(plot_rect.height);
    let scale = base_scale.min(2048.0 / max_dim_pt).max(1.0);
    let px_w = (plot_rect.width * scale).ceil().clamp_or_lo(1.0, 2048.0) as u32;
    let px_h = (plot_rect.height * scale).ceil().clamp_or_lo(1.0, 2048.0) as u32;
    let buf_len = (px_w as usize).checked_mul(px_h as usize)?.checked_mul(4)?;
    let mut rgba = vec![0_u8; buf_len];

    let r_px = (radius_pt * scale).max(1.2);
    let r_outer = r_px + 0.75;
    let r_inner = (r_px - 0.5).max(0.0);
    let src_a_base = f64::from(color.a) / 255.0;
    let sr = f64::from(color.r);
    let sg = f64::from(color.g);
    let sb = f64::from(color.b);
    let w_usize = px_w as usize;
    let h_usize = px_h as usize;

    for &(pt_x, pt_y) in coords {
        let cx = (pt_x - plot_rect.x) * scale;
        let cy = (pt_y - plot_rect.y) * scale;
        if cx < -r_outer || cy < -r_outer || cx > (px_w as f64) + r_outer || cy > (px_h as f64) + r_outer {
            continue;
        }
        let x0 = (cx - r_outer).floor().max(0.0) as usize;
        let x1 = ((cx + r_outer).ceil() as usize).min(w_usize.saturating_sub(1));
        let y0 = (cy - r_outer).floor().max(0.0) as usize;
        let y1 = ((cy + r_outer).ceil() as usize).min(h_usize.saturating_sub(1));

        for py in y0..=y1 {
            let dy = (py as f64 + 0.5) - cy;
            let row_base = py * w_usize;
            for px in x0..=x1 {
                let dx = (px as f64 + 0.5) - cx;
                let d = dx.hypot(dy);
                if d >= r_outer {
                    continue;
                }
                let cov = if d <= r_inner { 1.0 } else { ((r_outer - d) / (r_outer - r_inner)).clamp_or_lo(0.0, 1.0) };
                let sa = src_a_base * cov;
                if sa <= 1e-4 {
                    continue;
                }
                let idx = (row_base + px) * 4;
                if let Some([pr, pg, pb, pa]) = rgba.get_mut(idx..idx + 4) {
                    let da = f64::from(*pa) / 255.0;
                    let out_a = sa + da * (1.0 - sa);
                    if out_a > 1e-6 {
                        let dr = f64::from(*pr);
                        let dg = f64::from(*pg);
                        let db = f64::from(*pb);
                        *pr = ((sr * sa + dr * da * (1.0 - sa)) / out_a).round().clamp_or_lo(0.0, 255.0) as u8;
                        *pg = ((sg * sa + dg * da * (1.0 - sa)) / out_a).round().clamp_or_lo(0.0, 255.0) as u8;
                        *pb = ((sb * sa + db * da * (1.0 - sa)) / out_a).round().clamp_or_lo(0.0, 255.0) as u8;
                        *pa = (out_a * 255.0).round().clamp_or_lo(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }

    Some(ScenePrimitive::RasterImage(SceneRasterImage {
        asset_id: String::from("volcano-ns-cloud"),
        media_type: ImageMimeKind::Png,
        pixel_size: (px_w, px_h),
        rgba: curvebook_doc::SharedVec::from_vec(rgba),
        bounds_pt: plot_rect,
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: Some(plot_rect),
        content_hash: Default::default(),
    }))
}

struct VolcanoLabelData<'a> {
    pts: &'a [VolcanoPoint],
    classes: &'a [VolcanoClass],
    mapped_xy: &'a [Option<(f64, f64)>],
}

fn emit_volcano_labels(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    style: &crate::ResolvedFigureStyle,
    data: VolcanoLabelData<'_>,
    plot_rect: RectPt,
    typography: &curvebook_text::ExportTypography,
) {
    let VolcanoLabelData { pts, classes, mapped_xy } = data;
    let volc = &graph.spec.volcano;
    if volc.label_mode == VolcanoLabelMode::None {
        return;
    }

    let mut pinned_exact: HashSet<&str> = HashSet::new();
    let mut pinned_lower: HashSet<String> = HashSet::new();
    for raw in &volc.pinned_labels {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            pinned_exact.insert(trimmed);
            pinned_lower.insert(trimmed.to_ascii_lowercase());
        }
    }

    let mut chosen_indices: Vec<(usize, f64)> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();

    // 1. Always collect explicit pinned labels first (even if NS), capped to prevent quadratic repulsion.
    if !pinned_exact.is_empty() {
        let mut pinned_truncated = false;
        for (idx, (pt, mapped)) in pts.iter().zip(mapped_xy).enumerate() {
            if mapped.is_none() {
                continue;
            }
            if let Some(ref lbl) = pt.diag.label {
                let t = lbl.trim();
                if (pinned_exact.contains(t) || pinned_lower.contains(&t.to_ascii_lowercase())) && seen.insert(idx) {
                    if chosen_indices.len() >= MAX_VOLCANO_PINNED_LABELS {
                        pinned_truncated = true;
                        break;
                    }
                    // Give pinned labels highest priority so they remain stable.
                    chosen_indices.push((idx, 1e9 + pt.diag.y));
                }
            }
        }
        if pinned_truncated {
            scene.warnings.push(ChartWarning::new(
                "volcano_pinned_labels_truncated",
                format!("pinned volcano labels exceeded maximum of {MAX_VOLCANO_PINNED_LABELS} matched points; excess matches omitted"),
            ));
        }
    }

    // 2. Select Top-N significant hits when `TopN` mode is active.
    let top_n = usize::from(volc.top_n_labels.min(MAX_VOLCANO_AUTO_LABELS));
    if volc.label_mode == VolcanoLabelMode::TopN && top_n > 0 {
        let mut sig_ranked: Vec<(usize, f64)> = pts
            .iter()
            .zip(classes)
            .zip(mapped_xy)
            .enumerate()
            .filter_map(|(idx, ((pt, &cls), mapped))| {
                if cls == VolcanoClass::Ns || mapped.is_none() || seen.contains(&idx) {
                    return None;
                }
                let lbl = pt.diag.label.as_ref()?.trim();
                if lbl.is_empty() {
                    return None;
                }
                let score = match volc.label_rank_by {
                    VolcanoLabelRank::Combined => pt.diag.y * pt.diag.x.abs().max(0.1),
                    VolcanoLabelRank::Significance => pt.diag.y,
                    VolcanoLabelRank::EffectSize => pt.diag.x.abs(),
                };
                Some((idx, score))
            })
            .collect();
        sig_ranked.sort_by(|&(ia, sa), &(ib, sb)| {
            let la = pts.get(ia).and_then(|p| p.diag.label.as_deref()).unwrap_or("");
            let lb = pts.get(ib).and_then(|p| p.diag.label.as_deref()).unwrap_or("");
            sb.total_cmp(&sa).then_with(|| la.cmp(lb)).then_with(|| ia.cmp(&ib))
        });
        for (idx, score) in sig_ranked.into_iter().take(top_n) {
            if seen.insert(idx) {
                chosen_indices.push((idx, score));
            }
        }
    }

    if chosen_indices.is_empty() {
        return;
    }

    // Collect only significant hit anchors (capped) as point obstacles so layout stays < 1 ms at 50k points.
    let mut obstacles: Vec<PointPt> = Vec::with_capacity(VOLCANO_MAX_OBSTACLE_HITS);
    for (idx, _) in &chosen_indices {
        if obstacles.len() >= VOLCANO_MAX_OBSTACLE_HITS {
            break;
        }
        if let Some((px, py)) = mapped_xy.get(*idx).copied().flatten() {
            obstacles.push(PointPt::new(px, py));
        }
    }
    for (idx, (&cls, mapped)) in classes.iter().zip(mapped_xy).enumerate() {
        if obstacles.len() >= VOLCANO_MAX_OBSTACLE_HITS {
            break;
        }
        if cls != VolcanoClass::Ns
            && !seen.contains(&idx)
            && let Some((px, py)) = *mapped
        {
            obstacles.push(PointPt::new(px, py));
        }
    }

    let font_size_pt = style.pca_obs_label_pt;
    let mut repel_inputs: Vec<RepelLabelInput> = Vec::with_capacity(chosen_indices.len());
    let mut labels: Vec<String> = Vec::with_capacity(chosen_indices.len());
    for &(idx, prio) in &chosen_indices {
        let Some((px, py)) = mapped_xy.get(idx).copied().flatten() else {
            continue;
        };
        let Some(lbl) = pts.get(idx).and_then(|p| p.diag.label.as_ref()) else {
            continue;
        };
        let tm = text_metrics(lbl, font_size_pt, typography);
        repel_inputs.push(RepelLabelInput {
            anchor_pt: PointPt::new(px, py),
            width_pt: tm.width_pt + 2.0,
            height_pt: tm.height_pt().max(8.5),
            priority: prio,
        });
        labels.push(lbl.clone());
    }

    let repel_cfg = LabelRepelConfig { padding_pt: style.spacing_xs_pt, leader_min_dist_pt: style.spacing_md_pt, ..LabelRepelConfig::default() };
    let placements = place_repelled_labels(plot_rect, &repel_inputs, &obstacles, repel_cfg);
    let leader_stroke = solid_stroke(Rgba8::rgba(95, 104, 118, 175), style.leader_pt, LineDashStyle::Solid);
    for ((inp, pl), lbl) in repel_inputs.iter().zip(placements.iter()).zip(labels) {
        if let Some(end_pt) = pl.leader_end_pt {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(inp.anchor_pt, end_pt),
                fill: None,
                stroke: Some(leader_stroke),
                clip: Some(plot_rect),
            });
        }
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(lbl),
            anchor_pt: pl.text_anchor_pt,
            anchor: TextAnchor::Start,
            font_size_pt,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }
}

/// `true` when an effect-column header names a log2 fold change (`log2FC`, `log2 fold change`, `logFC`).
fn is_log2_fold_change_header(header: &str) -> bool {
    let l = header.to_ascii_lowercase();
    l.contains("log2") || l.contains("logfc") || l.contains("log fc") || (l.contains("log") && l.contains("fold"))
}

pub(super) fn volcano_is_difference_units(graph: &GraphSheet, doc: &ProjectDocument) -> bool {
    let extracted = extract_volcano_points(graph, doc, &mut Vec::new());
    if !extracted.points.is_empty() {
        return extracted.is_difference_units;
    }
    if let Some(res) = doc.result_sheet(&graph.spec.primary_source_sheet_id)
        && let AnalysisKind::MultipleRowTTests(mr) = &res.analysis.kind
    {
        return mr.lognormal_mode == LognormalRowTestMode::None;
    }
    let low = graph.spec.x_axis.title.to_ascii_lowercase();
    low.contains("difference") && !low.contains("log2")
}

fn build_row_title_map(ds_opt: Option<&DataSheet>) -> HashMap<&str, usize> {
    let mut map = HashMap::new();
    let Some(ds) = ds_opt else {
        return map;
    };
    let titles: &[String] = match &ds.archetype {
        TableArchetype::Xy(xy) => &xy.row_titles,
        TableArchetype::Column(col) => &col.row_titles,
        TableArchetype::Grouped(g) => &g.row_titles,
        TableArchetype::MultipleVariables(mv) => &mv.row_titles,
        _ => &[],
    };
    map.reserve(titles.len());
    for (idx, t) in titles.iter().enumerate() {
        let trimmed = t.trim();
        if !trimmed.is_empty() {
            map.entry(trimmed).or_insert(idx);
        }
    }
    map
}

fn parse_source_row_hint(tab: &ResultTab, tab_idx: usize, row_title_map: &HashMap<&str, usize>) -> usize {
    if let Some(lbl) = tab.row_labels.get(tab_idx).map(|s| s.trim())
        && !lbl.is_empty()
    {
        if let Some(&pos) = row_title_map.get(lbl) {
            return pos;
        }
        if let Some(num) = lbl.strip_prefix("Row ").and_then(|rest| rest.trim().parse::<usize>().ok())
            && num >= 1
        {
            return num - 1;
        }
    }
    tab_idx
}

fn header_indicates_pvalue_scale(hdr: &str) -> bool {
    let low = hdr.to_ascii_lowercase();
    if low.contains("log") {
        return false;
    }
    low.contains("p value")
        || low.contains("p-value")
        || low.contains("p_val")
        || low.contains("pval")
        || low.contains("adjusted p")
        || low.contains("adjusted q")
        || low.contains("adj. p")
        || low.contains("adj p")
        || low.contains("p_adj")
        || low.contains("padj")
        || low.contains("q value")
        || low.contains("q-value")
        || low.contains("q_val")
        || low.contains("qval")
        || low.contains("fdr")
        || low == "p"
        || low == "q"
}

fn apply_volcano_raw_y_transform(hdr: &str, pts: &mut Vec<VolcanoPoint>, warnings: &mut Vec<ChartWarning>) -> VolcanoYMetric {
    let low = hdr.to_ascii_lowercase();
    let explicitly_neg_log = low.contains("log");
    let header_is_p = header_indicates_pvalue_scale(hdr);
    let all_in_unit_interval = !pts.is_empty() && pts.iter().all(|pt| pt.diag.y >= 0.0 && pt.diag.y <= 1.0);
    if !explicitly_neg_log && (header_is_p || all_in_unit_interval) {
        let mut invalid_count = 0_usize;
        pts.retain_mut(|pt| {
            let v = pt.diag.y;
            if !(0.0..=1.0).contains(&v) {
                invalid_count += 1;
                return false;
            }
            if v == 0.0 || v < VOLCANO_P_ZERO_FLOOR {
                pt.diag.y = 0.0;
                pt.p_zero_capped = true;
            } else {
                pt.diag.y = -v.log10();
            }
            true
        });
        if invalid_count > 0 {
            warnings.push(ChartWarning::new(
                "volcano_invalid_p_value",
                format!("omitted {invalid_count} row(s) with P/q value outside [0, 1] in column `{hdr}`"),
            ));
        }
    }
    infer_y_metric_from_header(hdr)
}

fn infer_y_metric_from_header(header: &str) -> VolcanoYMetric {
    let low = header.to_ascii_lowercase();
    if ["q value", "q-value", "q_val", "qval", "fdr", "(q)"].iter().any(|k| low.contains(k)) || low.ends_with("log10q") || low == "q" {
        VolcanoYMetric::FdrQ
    } else if (!low.contains("unadj") && low.contains("adj")) || low.contains("p / q") {
        VolcanoYMetric::AdjustedP
    } else if low.contains("-log10") {
        VolcanoYMetric::PreTransformedNegLog10
    } else {
        VolcanoYMetric::RawP
    }
}

fn extract_volcano_points(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> VolcanoExtracted {
    let empty = VolcanoExtracted { points: Vec::new(), is_difference_units: false, y_metric: VolcanoYMetric::RawP, result_p_threshold: None };
    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, |r| matches!(r.analysis.kind, AnalysisKind::MultipleRowTTests(_)))
        .or_else(|| find_matching_result_checked(graph, doc, warnings))
        && (matches!(res.analysis.kind, AnalysisKind::MultipleRowTTests(_)) || doc.result_sheet(&graph.spec.primary_source_sheet_id).is_some())
    {
        let result_p_threshold = super::volcano_result_neg_log10_threshold(res);
        let ds_id = res.analysis.source_sheet_id.clone().unwrap_or_else(|| graph.spec.primary_source_sheet_id.clone());
        let ds_opt = resolve_analysis_source_data_sheet(res, graph, doc);
        let default_col = graph.spec.series.first().map_or(0, |s| s.data_set_index);
        let (is_mr, is_mr_lognormal) = match &res.analysis.kind {
            AnalysisKind::MultipleRowTTests(mr) => (true, mr.lognormal_mode != LognormalRowTestMode::None),
            _ => (false, false),
        };
        let is_fwer_adjusted = match &res.analysis.kind {
            AnalysisKind::OneWayAnova(s) => Some(curvebook_stats::anova::executed_one_way_multiplicity_method(s)),
            kind => kind.multiplicity_spec().map(|m| m.method),
        }
        .is_some_and(|m| !m.is_unadjusted() && !m.is_fdr());

        let mut pairs_fdr = false;
        let from_pairs: Vec<VolcanoPoint> = res
            .pairwise_comparisons
            .iter()
            .filter_map(|rec| {
                let diff = rec.estimate_diff?;
                if !diff.is_finite() || !rec.raw_p_or_q.is_finite() || rec.raw_p_or_q < 0.0 {
                    return None;
                }
                if rec.is_fdr_q {
                    pairs_fdr = true;
                }
                let p_zero_capped = rec.raw_p_or_q == 0.0 || rec.raw_p_or_q < VOLCANO_P_ZERO_FLOOR;
                let neg_log_p = if p_zero_capped { 0.0 } else { -rec.raw_p_or_q.min(1.0).log10() };
                let lbl = (!rec.label_a.trim().is_empty()).then(|| rec.label_a.clone());
                let series_label = lbl.clone().unwrap_or_else(|| graph.spec.title.clone());
                Some(VolcanoPoint {
                    diag: DiagPoint {
                        x: diff,
                        y: neg_log_p,
                        label: lbl,
                        source: SourceCellId { sheet_id: ds_id.clone(), row: rec.group_a, col: default_col, subcol: 0 },
                        series_label,
                    },
                    significant: Some(rec.significant),
                    p_zero_capped,
                })
            })
            .collect();
        if !from_pairs.is_empty() {
            let y_metric = if pairs_fdr {
                VolcanoYMetric::FdrQ
            } else if is_fwer_adjusted {
                VolcanoYMetric::AdjustedP
            } else {
                VolcanoYMetric::RawP
            };
            return VolcanoExtracted { points: from_pairs, is_difference_units: !is_mr_lognormal, y_metric, result_p_threshold };
        }

        if let Some(tab) = res
            .tabs
            .iter()
            .find(|t| t.kind == ResultTabKind::MultipleComparisons)
            .or_else(|| res.tabs.iter().find(|t| t.kind == ResultTabKind::MainSummary))
        {
            let diff_col = find_header_col(&tab.column_headers, |h| h.contains("log2"))
                .or_else(|| find_header_col(&tab.column_headers, |h| h.contains("diff") || h.contains("fold") || h == "fc" || h.contains("effect")));
            let p_col = find_header_col(&tab.column_headers, |h| {
                (!h.contains("unadj") && h.contains("adj")) || h.contains("q value") || h.contains("q-value") || h.contains("p / q")
            })
            .or_else(|| {
                find_header_col(&tab.column_headers, |h| {
                    h.contains("raw p") || h.contains("unadjusted p") || h.contains("p value") || h.contains("p-value")
                })
            })
            .or_else(|| tab.rows.first().and_then(|r| r.iter().position(|c| matches!(c, ResultCell::PValue { .. }))));
            let sig_col = find_header_col(&tab.column_headers, |h| h == "significant" || h.contains("discover"));
            if let (Some(dc), Some(pc)) = (diff_col, p_col) {
                let p_hdr = tab.column_headers.get(pc).map_or("", String::as_str);
                let already_neg_log = p_hdr.to_ascii_lowercase().contains("-log10");
                let y_metric = if is_mr && p_hdr.to_ascii_lowercase().contains("p / q") {
                    if let AnalysisKind::MultipleRowTTests(mr) = &res.analysis.kind {
                        if mr.multiplicity.method == curvebook_doc::MultiplicityMethod::None {
                            VolcanoYMetric::RawP
                        } else if matches!(
                            curvebook_stats::multiplicity::MultiplicityProcedure::from(mr.multiplicity.method),
                            curvebook_stats::multiplicity::MultiplicityProcedure::BenjaminiHochbergFdr
                                | curvebook_stats::multiplicity::MultiplicityProcedure::BenjaminiYekutieliFdr
                                | curvebook_stats::multiplicity::MultiplicityProcedure::TwoStageBkyFdr
                        ) {
                            VolcanoYMetric::FdrQ
                        } else {
                            VolcanoYMetric::AdjustedP
                        }
                    } else {
                        VolcanoYMetric::AdjustedP
                    }
                } else {
                    infer_y_metric_from_header(p_hdr)
                };
                let hdr_is_log2_fc = tab.column_headers.get(dc).is_some_and(|h| is_log2_fold_change_header(h));
                let row_title_map = build_row_title_map(ds_opt);
                let from_tab: Vec<VolcanoPoint> = tab
                    .rows
                    .iter()
                    .enumerate()
                    .filter_map(|(i, row)| {
                        let diff = result_cell_num(row.get(dc)?)?;
                        let p_raw = result_cell_p_or_num(row.get(pc)?)?;
                        let (neg_log_p, p_zero_capped) = if already_neg_log {
                            (p_raw, false)
                        } else if p_raw >= 0.0 {
                            let capped = p_raw == 0.0 || p_raw < VOLCANO_P_ZERO_FLOOR;
                            (if capped { 0.0 } else { -p_raw.min(1.0).log10() }, capped)
                        } else {
                            return None;
                        };
                        let significant = sig_col.and_then(|sc| match row.get(sc) {
                            Some(ResultCell::Boolean(b)) => Some(*b),
                            _ => None,
                        });
                        let lbl = tab.row_labels.get(i).filter(|s| !s.trim().is_empty()).cloned();
                        let row_idx = parse_source_row_hint(tab, i, &row_title_map);
                        let series_label = lbl.clone().unwrap_or_else(|| graph.spec.title.clone());
                        Some(VolcanoPoint {
                            diag: DiagPoint {
                                x: diff,
                                y: neg_log_p,
                                label: lbl,
                                source: SourceCellId { sheet_id: ds_id.clone(), row: row_idx, col: default_col, subcol: 0 },
                                series_label,
                            },
                            significant,
                            p_zero_capped,
                        })
                    })
                    .collect();
                if !from_tab.is_empty() {
                    return VolcanoExtracted {
                        points: from_tab,
                        is_difference_units: if is_mr { !is_mr_lognormal } else { !hdr_is_log2_fc },
                        y_metric,
                        result_p_threshold,
                    };
                }
            }
        }
    }

    if has_blocked_matching_result(graph, doc, |r| matches!(r.analysis.kind, AnalysisKind::MultipleRowTTests(_))) {
        return empty;
    }

    if let Some(ds) = resolve_source_data_sheet_checked(graph, doc, warnings) {
        match &ds.archetype {
            TableArchetype::MultipleVariables(mv) => {
                let (x_idx, y_idx) = graph.spec.multivariate.as_ref().map_or_else(
                    || match series_cols_for_sheet(graph, &ds.id, mv.variables.len()).as_slice() {
                        [a, b, ..] => (*a, *b),
                        _ => (0, 1),
                    },
                    |m| (m.x_column, m.y_column),
                );
                let lbl_idx = graph.spec.multivariate.as_ref().and_then(|m| m.label_column);
                if let (Some(xc), Some(yc)) = (mv.variables.get(x_idx), mv.variables.get(y_idx)) {
                    let mut raw = Vec::with_capacity(mv.row_count());
                    for r in 0..mv.row_count() {
                        if let (Some(x), Some(y)) = (
                            xc.cells.get(r).and_then(|c| c.active_number()).filter(|v| v.is_finite()),
                            yc.cells.get(r).and_then(|c| c.active_number()).filter(|v| v.is_finite()),
                        ) {
                            let lbl = lbl_idx
                                .and_then(|li| mv.variables.get(li))
                                .and_then(|c| cell_token(c, r))
                                .or_else(|| mv.row_titles.get(r).filter(|s| !s.trim().is_empty()).cloned());
                            raw.push(VolcanoPoint {
                                diag: DiagPoint {
                                    x,
                                    y,
                                    label: lbl,
                                    source: SourceCellId { sheet_id: ds.id.clone(), row: r, col: y_idx, subcol: 0 },
                                    series_label: yc.title.clone(),
                                },
                                significant: None,
                                p_zero_capped: false,
                            });
                        }
                    }
                    super::warn_incomplete_rows(ds, &[x_idx, y_idx], warnings);
                    let y_metric = apply_volcano_raw_y_transform(&yc.title, &mut raw, warnings);
                    let x_title_low = xc.title.to_ascii_lowercase();
                    let is_diff = x_title_low.contains("diff") && !x_title_low.contains("log2") && !x_title_low.contains("fold");
                    return VolcanoExtracted { points: raw, is_difference_units: is_diff, y_metric, result_p_threshold: None };
                }
            }
            TableArchetype::Xy(xy) => {
                let ds_idx = series_cols_for_sheet(graph, &ds.id, xy.data_sets.len()).first().copied().unwrap_or(0);
                let mut pts: Vec<VolcanoPoint> = active_xy_pairs_with_sources(&ds.id, xy, ds_idx)
                    .into_iter()
                    .map(|(x, y, source, series_label)| {
                        let label = xy.row_titles.get(source.row).filter(|s| !s.trim().is_empty()).cloned();
                        VolcanoPoint { diag: DiagPoint { x, y, label, source, series_label }, significant: None, p_zero_capped: false }
                    })
                    .collect();
                let y_hdr = xy.data_sets.get(ds_idx).map_or("", |d| d.title.as_str()).to_owned();
                let y_metric = apply_volcano_raw_y_transform(&y_hdr, &mut pts, warnings);
                let x_low = xy.x_title.to_ascii_lowercase();
                let is_diff = x_low.contains("diff") && !x_low.contains("log2") && !x_low.contains("fold");
                return VolcanoExtracted { points: pts, is_difference_units: is_diff, y_metric, result_p_threshold: None };
            }
            _ => {}
        }
    }
    empty
}

// 2c. Bland-Altman Agreement Plot (Difference vs Average + Bias ± 1.96*SD LoA)

pub(in crate::multivariate_layout) fn compile_bland_altman(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let Some(BlandAltmanData { points: pts, bias, loa_lo, loa_hi, loa_lo_label, loa_hi_label, percent_difference }) =
        extract_bland_altman_data(graph, doc, &mut scene.warnings)
    else {
        return emit_empty_diagnostic(scene, "empty_bland_altman", "insufficient paired observations for Bland-Altman plot");
    };

    let ((x_min, x_max), (raw_y_min, raw_y_max)) = diag_points_xy_extents(&pts);
    let y_min = raw_y_min.min(loa_lo);
    let y_max = raw_y_max.max(loa_hi);

    let x_pad = proportional_axis_pad(&graph.spec, x_min, x_max, 0.1);
    let y_pad = proportional_axis_pad(&graph.spec, y_min, y_max, 0.14);
    let frame_graph = apply_default_axis_titles(
        graph,
        "Average of Methods",
        if percent_difference { "Percent Difference (%)" } else { "Difference (A - B)" },
        true,
    );
    let (x_axis, y_axis) = layout_diag_xy_frame(
        scene,
        &frame_graph,
        doc,
        (x_min - x_pad, x_max + x_pad),
        (y_min - y_pad, y_max + y_pad),
        PlotMarginConfig::default(),
        typography,
    );

    let r = scene.plot_rect_pt;
    emit_diag_scatter_points(
        scene,
        &graph.spec,
        &pts,
        &x_axis,
        &y_axis,
        &DiagScatterStyle {
            base_marker: diag_circle_marker(&graph.spec, graph.spec.palette.color_at(0), 5.0, 0.6),
            x_summary_label: "Average",
            y_summary_label: "Difference",
        },
    );

    let style = crate::resolve_figure_style(doc, &graph.spec);
    let ref_specs = [
        (bias, solid_stroke(Rgba8::rgb(0, 114, 178), 1.4, LineDashStyle::Solid), format!("Bias: {}", format_diag_compact_value(bias))),
        (loa_hi, solid_stroke(Rgba8::rgb(213, 94, 0), 1.2, LineDashStyle::Dashed), loa_hi_label),
        (loa_lo, solid_stroke(Rgba8::rgb(213, 94, 0), 1.2, LineDashStyle::Dashed), loa_lo_label),
    ];
    for (val, stroke, label) in ref_specs {
        if let Some(yp) = emit_horizontal_ref_line(scene, &x_axis, &y_axis, val, stroke) {
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: RichText::plain(label),
                anchor_pt: PointPt::new(r.right() - 4.0, (yp - 3.5).max(r.y + 8.0)),
                anchor: TextAnchor::End,
                font_size_pt: style.dense_pt,
                rotation_deg: 0.0,
                color: stroke.color,
            }));
        } else {
            scene.warnings.push(ChartWarning::new("axis_segment_out_of_range", format!("{label} is outside axis range and not drawn")));
        }
    }
    Ok(())
}

struct BlandAltmanData {
    points: Vec<DiagPoint>,
    bias: f64,
    loa_lo: f64,
    loa_hi: f64,
    loa_lo_label: String,
    loa_hi_label: String,
    percent_difference: bool,
}

fn find_scalar_ci(res: &ResultSheet, key_pred: impl Fn(&str) -> bool) -> Option<f64> {
    res.scalars.iter().find(|s| key_pred(&s.key.to_ascii_lowercase()) && s.value.is_finite()).map(|s| s.value)
}

fn find_tab_row_value(res: &ResultSheet, label_pred: impl Fn(&str) -> bool) -> Option<f64> {
    for tab in &res.tabs {
        for (idx, lbl) in tab.row_labels.iter().enumerate() {
            if label_pred(&lbl.to_ascii_lowercase())
                && let Some(val) = tab.rows.get(idx).and_then(|r| r.iter().find_map(result_cell_num))
            {
                return Some(val);
            }
        }
    }
    None
}

struct BlandAltmanExtractedPairs {
    sources: Vec<SourceCellId>,
    a: Vec<f64>,
    b: Vec<f64>,
    series_label: String,
}

fn format_bland_altman_loa_labels(
    bias: f64,
    loa_lo: f64,
    loa_hi: f64,
    sd_bias_opt: Option<f64>,
    z_expected: f64,
    force_nonparametric: bool,
) -> (String, String) {
    let (hi_s, lo_s) = (format_diag_compact_value(loa_hi), format_diag_compact_value(loa_lo));
    if !force_nonparametric {
        if let Some(sd) = sd_bias_opt.filter(|s| s.is_finite() && *s > 0.0) {
            let (k_hi, k_lo) = ((loa_hi - bias) / sd, (bias - loa_lo) / sd);
            if k_hi.is_finite() && k_lo.is_finite() && k_hi > 0.0 && k_lo > 0.0 && (k_hi - k_lo).abs() <= 1e-2 {
                let k = 0.5 * (k_hi + k_lo);
                return (format!("+{k:.2} SD: {hi_s}"), format!("-{k:.2} SD: {lo_s}"));
            }
        } else {
            let (d_hi, d_lo) = (loa_hi - bias, bias - loa_lo);
            if d_hi.is_finite() && d_lo.is_finite() && d_hi > 0.0 && d_lo > 0.0 && (d_hi - d_lo).abs() <= 1e-6 * bias.abs().max(d_hi) {
                return (format!("+{z_expected:.2} SD: {hi_s}"), format!("-{z_expected:.2} SD: {lo_s}"));
            }
        }
    }
    (format!("Upper LoA: {hi_s}"), format!("Lower LoA: {lo_s}"))
}

fn is_nonparametric_bland_altman(res: &ResultSheet) -> bool {
    let is_np_text = |text: &str| {
        let lower = text.to_ascii_lowercase();
        lower.contains("quantile") || lower.contains("percentile") || lower.contains("nonparametric") || lower.contains("non-parametric")
    };
    res.scalars.iter().any(|s| is_np_text(&s.key))
        || res.tabs.iter().any(|tab| is_np_text(&tab.title) || tab.row_labels.iter().any(|lbl| is_np_text(lbl)))
}

fn collect_ba_pairs(
    sheet_id: &curvebook_doc::SheetId,
    row_count: usize,
    col_a: usize,
    series_label: String,
    pair_at: impl Fn(usize) -> Option<(f64, f64)>,
) -> BlandAltmanExtractedPairs {
    let (mut sources, mut a, mut b) = (Vec::new(), Vec::new(), Vec::new());
    for r in 0..row_count {
        if let Some((x, y)) = pair_at(r) {
            sources.push(SourceCellId { sheet_id: sheet_id.clone(), row: r, col: col_a, subcol: 0 });
            a.push(x);
            b.push(y);
        }
    }
    BlandAltmanExtractedPairs { sources, a, b, series_label }
}

fn extract_bland_altman_pairs_from_ds(
    ds: &DataSheet,
    col_a: usize,
    col_b: usize,
    xy_compare_x_vs_y: Option<bool>,
    xy_y_column: Option<usize>,
    from_analysis: bool,
    graph: &GraphSheet,
) -> Option<BlandAltmanExtractedPairs> {
    match &ds.archetype {
        TableArchetype::Column(col) if col.data_sets.len() >= 2 && col_a != col_b => {
            let label = col.data_sets.get(col_a).map_or_else(|| String::from("Method A"), |d| d.title.clone());
            Some(collect_ba_pairs(&ds.id, col.row_count(), col_a, label, |r| {
                Some((
                    col.data_sets.get(col_a)?.cells.get(r)?.first()?.active_number()?,
                    col.data_sets.get(col_b)?.cells.get(r)?.first()?.active_number()?,
                ))
            }))
        }
        TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 2 => {
            let (xi, yi) =
                if from_analysis { (col_a, col_b) } else { graph.spec.multivariate.as_ref().map_or((col_a, col_b), |m| (m.x_column, m.y_column)) };
            if xi == yi {
                return None;
            }
            let label = mv.variables.get(xi).map_or_else(|| String::from("Method A"), |v| v.title.clone());
            Some(collect_ba_pairs(&ds.id, mv.row_count(), xi, label, |r| {
                Some((mv.variables.get(xi)?.cells.get(r)?.active_number()?, mv.variables.get(yi)?.cells.get(r)?.active_number()?))
            }))
        }
        TableArchetype::Xy(xy) => {
            if xy_compare_x_vs_y.unwrap_or(xy.data_sets.len() == 1) {
                let target_col = xy_y_column.unwrap_or(if col_a < xy.data_sets.len() { col_a } else { 0 });
                let label = xy.data_sets.get(target_col)?.title.clone();
                let pairs = active_xy_pairs_with_sources(&ds.id, xy, target_col);
                let (mut sources, mut a, mut b) = (Vec::with_capacity(pairs.len()), Vec::with_capacity(pairs.len()), Vec::with_capacity(pairs.len()));
                for (x, y, src, _) in pairs {
                    sources.push(src);
                    a.push(x);
                    b.push(y);
                }
                Some(BlandAltmanExtractedPairs { sources, a, b, series_label: label })
            } else if col_a != col_b {
                let (ds_a, ds_b) = (xy.data_sets.get(col_a)?, xy.data_sets.get(col_b)?);
                Some(collect_ba_pairs(&ds.id, xy.row_count(), col_a, ds_a.title.clone(), |r| {
                    Some((
                        ds_a.cells.get(r)?.first()?.active_number().filter(|v| v.is_finite())?,
                        ds_b.cells.get(r)?.first()?.active_number().filter(|v| v.is_finite())?,
                    ))
                }))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn extract_bland_altman_from_result(res: &ResultSheet, graph: &GraphSheet, doc: &ProjectDocument, title_pct_diff: bool) -> Option<BlandAltmanData> {
    let AnalysisKind::BlandAltman(ba_spec) = &res.analysis.kind else {
        return None;
    };
    let (col_a, col_b, spec_pct, xy_compare_x_vs_y, xy_y_column) =
        (ba_spec.column_a, ba_spec.column_b, ba_spec.percent_difference, ba_spec.xy_compare_x_vs_y, ba_spec.xy_y_column);
    let mut raw_pts: Vec<(f64, f64)> = res
        .fitted_curves
        .iter()
        .find(|c| c.equation_id == "BlandAltman")
        .map(|c| c.points.iter().filter(|p| p.x.is_finite() && p.y.is_finite()).map(|p| (p.x, p.y)).collect())
        .unwrap_or_default();

    if raw_pts.is_empty()
        && let Some(tab) = res
            .tabs
            .iter()
            .find(|t| t.id.contains("bland-altman") && t.kind == ResultTabKind::Residuals)
            .or_else(|| res.tabs.iter().find(|t| t.kind == ResultTabKind::Residuals))
    {
        let x_col = find_header_col(&tab.column_headers, |h| h.contains("average") || h.contains("mean")).unwrap_or(0);
        let y_col = find_header_col(&tab.column_headers, |h| h.contains("difference") || h.contains("diff")).unwrap_or(1);
        raw_pts = tab.rows.iter().filter_map(|row| Some((result_cell_num(row.get(x_col)?)?, result_cell_num(row.get(y_col)?)?))).collect();
    }

    let mut bias_opt = find_scalar_ci(res, |k| k == "bias").or_else(|| find_tab_row_value(res, |l| l == "bias"));
    let mut loa_lo_opt = find_scalar_ci(res, |k| k == "loalower" || k == "loa_lower")
        .or_else(|| find_tab_row_value(res, |l| l.contains("lower") && l.contains("loa")));
    let mut loa_hi_opt = find_scalar_ci(res, |k| k == "loaupper" || k == "loa_upper")
        .or_else(|| find_tab_row_value(res, |l| l.contains("upper") && l.contains("loa")));
    let mut sd_bias_opt = find_scalar_ci(res, |k| k == "sdbias" || k == "sd_bias").or_else(|| find_tab_row_value(res, |l| l.contains("sd of bias")));

    let is_up_to_date = res.is_computed_up_to_date();
    let ds_opt = is_up_to_date.then(|| resolve_analysis_source_data_sheet(res, graph, doc)).flatten();
    let ds_pairs = ds_opt.and_then(|ds| extract_bland_altman_pairs_from_ds(ds, col_a, col_b, xy_compare_x_vs_y, xy_y_column, true, graph));
    if (raw_pts.is_empty() || bias_opt.is_none() || loa_lo_opt.is_none() || loa_hi_opt.is_none())
        && let Some(ref extracted) = ds_pairs
        && let Ok(ba) = bland_altman(&extracted.a, &extracted.b, spec_pct, res.analysis.confidence_level)
    {
        if raw_pts.is_empty() {
            raw_pts = ba.points;
        }
        bias_opt = bias_opt.or(Some(ba.bias));
        loa_lo_opt = loa_lo_opt.or(Some(ba.loa_lower));
        loa_hi_opt = loa_hi_opt.or(Some(ba.loa_upper));
        sd_bias_opt = sd_bias_opt.or(Some(ba.sd_bias));
    }
    if raw_pts.len() < 2 {
        let _ = title_pct_diff;
        return None;
    }

    let diffs: Vec<f64> = raw_pts.iter().map(|p| p.1).collect();
    let bias = bias_opt.unwrap_or_else(|| diffs.iter().sum::<f64>() / (diffs.len() as f64));
    let sd_fallback = sample_sd(&diffs).unwrap_or(0.0);
    let sd_bias = sd_bias_opt.unwrap_or(sd_fallback);
    let z_expected = norm_two_sided_isf(res.analysis.confidence_level.alpha()).unwrap_or(1.959_963_984_540_054);
    let (loa_lo, loa_hi) = (loa_lo_opt.unwrap_or(bias - z_expected * sd_bias), loa_hi_opt.unwrap_or(bias + z_expected * sd_bias));
    let (loa_hi_label, loa_lo_label) =
        format_bland_altman_loa_labels(bias, loa_lo, loa_hi, sd_bias_opt.or(Some(sd_fallback)), z_expected, is_nonparametric_bland_altman(res));
    let fallback_id = if is_up_to_date {
        res.analysis.source_sheet_id.clone().unwrap_or_else(|| graph.spec.primary_source_sheet_id.clone())
    } else {
        res.id.clone()
    };
    let (matched_sources, series_label) = match ds_pairs {
        Some(extracted) if extracted.sources.len() == raw_pts.len() => (Some(extracted.sources), extracted.series_label),
        Some(extracted) => (None, extracted.series_label),
        None => (None, graph.spec.title.clone()),
    };
    let points: Vec<DiagPoint> = raw_pts
        .into_iter()
        .enumerate()
        .map(|(idx, (x, y))| {
            let source = matched_sources.as_ref().and_then(|v| v.get(idx)).cloned().unwrap_or(SourceCellId {
                sheet_id: fallback_id.clone(),
                row: idx,
                col: if is_up_to_date { col_a } else { 0 },
                subcol: 0,
            });
            DiagPoint { x, y, label: None, source, series_label: series_label.clone() }
        })
        .collect();
    Some(BlandAltmanData { points, bias, loa_lo, loa_hi, loa_lo_label, loa_hi_label, percent_difference: spec_pct })
}

fn series_cols_for_sheet(graph: &GraphSheet, sheet_id: &curvebook_doc::SheetId, limit: usize) -> Vec<usize> {
    let has_own = graph.spec.series.iter().any(|s| s.source_sheet_id == *sheet_id);
    let mut out = Vec::new();
    for s in &graph.spec.series {
        if (!has_own || s.source_sheet_id == *sheet_id) && s.data_set_index < limit && !out.contains(&s.data_set_index) {
            out.push(s.data_set_index);
        }
    }
    out
}

fn extract_bland_altman_data(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<BlandAltmanData> {
    let title_pct_diff = graph.spec.y_axis.title.contains('%') || graph.spec.y_axis.title.to_ascii_lowercase().contains("percent");

    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, |r| matches!(r.analysis.kind, AnalysisKind::BlandAltman(_)))
        && let Some(data) = extract_bland_altman_from_result(res, graph, doc, title_pct_diff)
    {
        return Some(data);
    }
    if has_blocked_matching_result(graph, doc, |r| matches!(r.analysis.kind, AnalysisKind::BlandAltman(_))) {
        return None;
    }

    let z_default = norm_two_sided_isf(ConfidenceLevel::DEFAULT_95.alpha()).unwrap_or(1.959_963_984_540_054);
    let ds = resolve_source_data_sheet_checked(graph, doc, warnings)?;
    let s_cols = series_cols_for_sheet(graph, &ds.id, ds.archetype.column_count());
    let (ba_a, ba_b) = match s_cols.as_slice() {
        [a, b, ..] => (*a, *b),
        [a] => (*a, usize::from(*a == 0)),
        [] => (0, 1),
    };
    if let TableArchetype::Xy(xy) = &ds.archetype
        && (xy.data_sets.len() == 1 || s_cols.len() == 1)
        && graph.spec.y_axis.title.to_ascii_lowercase().contains("diff")
    {
        let pairs = active_xy_pairs_with_sources(&ds.id, xy, ba_a);
        if pairs.len() >= 2 {
            let diffs: Vec<f64> = pairs.iter().map(|p| p.1).collect();
            let bias = diffs.iter().sum::<f64>() / (diffs.len() as f64);
            let sd = sample_sd(&diffs).unwrap_or(0.0);
            let (loa_lo, loa_hi) = (bias - z_default * sd, bias + z_default * sd);
            let (loa_hi_label, loa_lo_label) = format_bland_altman_loa_labels(bias, loa_lo, loa_hi, Some(sd), z_default, false);
            let points = pairs.into_iter().map(|(x, y, source, series_label)| DiagPoint { x, y, label: None, source, series_label }).collect();
            return Some(BlandAltmanData { points, bias, loa_lo, loa_hi, loa_lo_label, loa_hi_label, percent_difference: title_pct_diff });
        }
    }
    let xy_one = matches!(&ds.archetype, TableArchetype::Xy(_)) && s_cols.len() == 1;
    let extracted = extract_bland_altman_pairs_from_ds(ds, ba_a, ba_b, xy_one.then_some(true), xy_one.then_some(ba_a), false, graph)?;
    if !xy_one {
        let mv = graph.spec.multivariate.as_ref().filter(|_| matches!(&ds.archetype, TableArchetype::MultipleVariables(_)));
        super::warn_incomplete_rows(ds, &mv.map_or([ba_a, ba_b], |m| [m.x_column, m.y_column]), warnings);
    }
    let ba = bland_altman(&extracted.a, &extracted.b, title_pct_diff, ConfidenceLevel::DEFAULT_95).ok()?;
    let (loa_hi_label, loa_lo_label) = format_bland_altman_loa_labels(ba.bias, ba.loa_lower, ba.loa_upper, Some(ba.sd_bias), z_default, false);
    let points = ba
        .points
        .into_iter()
        .zip(extracted.sources)
        .map(|((x, y), source)| DiagPoint { x, y, label: None, source, series_label: extracted.series_label.clone() })
        .collect();
    let (bias, loa_lo, loa_hi) = (ba.bias, ba.loa_lower, ba.loa_upper);
    Some(BlandAltmanData { points, bias, loa_lo, loa_hi, loa_lo_label, loa_hi_label, percent_difference: title_pct_diff })
}
