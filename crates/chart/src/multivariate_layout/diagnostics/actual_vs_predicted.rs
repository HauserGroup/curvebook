//! Actual (observed) vs predicted diagnostic scatter and Hosmer–Lemeshow calibration plot
//! with deterministic `y = x` identity reference line.
//!
//! Reference: Hosmer, D. W., Lemeshow, S., & Sturdivant, R. X. (2013). *Applied Logistic
//! Regression* (3rd ed.). Wiley.

use curvebook_doc::{AnalysisKind, GlmFamily, GlmSpec, GraphSheet, ProjectDocument, ResultSheet, ResultTab, ResultTabKind, TableArchetype};
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};

use super::scatter_common::{
    DiagScatterStyle, apply_default_axis_titles, diag_circle_marker, emit_diag_scatter_points, emit_diag_stat_badge, emit_empty_diagnostic,
    emit_mapped_polyline, emit_segmented_line_pairs, format_diag_p_eq, layout_diag_xy_frame, proportional_axis_pad, warn_hidden_marks,
};
use super::{
    DiagPoint, GLM_DIAG_TAB_IDS, active_mv_xy_pairs_with_sources, active_xy_pairs_with_sources, blocks_raw_fallback_for_linked_result,
    extract_diagnostic_coordinate_points, extract_filtered_tab_diag_points, extract_residuals_cols, find_header_col,
    find_matching_result_where_checked, find_preferred_diag_tab, has_blocked_matching_result, ols_diag_points, resolve_source_data_sheet_checked,
    result_cell_num, warn_linked_result_without_diagnostic,
};
use crate::markers::{MarkerSizingMode, emit_marker};
use crate::scales::{LegendEntry, LegendPlacement, render_legend_with_placement};
use crate::scene::{ChartError, ChartScene, ChartWarning, PlottedPointMeta, PointPt, SourceCellId};
use crate::survival_cat::{PlotMarginConfig, solid_stroke};
use crate::xy::format_point_value;

struct ActualVsPredExtracted {
    /// Row-level `(predicted, observed)` scatter points.
    points: Vec<DiagPoint>,
    /// Optional Hosmer–Lemeshow calibration bin points `(expected_rate, observed_rate, bin_label)`.
    calibration_bins: Vec<(f64, f64, String)>,
    x_label: String,
    y_label: String,
    is_probability_scale: bool,
    hl_badge: Option<String>,
}

fn is_actual_pred_tab(tab: &ResultTab) -> bool {
    if GLM_DIAG_TAB_IDS.contains(&tab.id.as_str()) || tab.id == "glm-logistic-calibration" {
        return true;
    }
    if matches!(tab.id.as_str(), "pca-scores" | "pca-standardized-data" | "cox-snell-residuals" | "cox-covariate-residuals") {
        return false;
    }
    if matches!(tab.kind, ResultTabKind::Residuals | ResultTabKind::Diagnostics) {
        let (_, x_col, y_col, obs_col) = extract_residuals_cols(&tab.column_headers);
        return x_col.is_some() && (obs_col.is_some() || y_col.is_some());
    }
    false
}

fn is_actual_pred_result(res: &ResultSheet) -> bool {
    !matches!(res.analysis.kind, AnalysisKind::BlandAltman(_)) && res.tabs.iter().any(is_actual_pred_tab)
}

/// Compile [`curvebook_doc::DiagnosticPlotKind::ActualVsPredictedPlot`].
pub(in crate::multivariate_layout) fn compile_actual_vs_predicted_plot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let extracted = extract_actual_vs_pred(graph, doc, &mut scene.warnings);
    let pts: Vec<DiagPoint> = extracted.points.into_iter().filter(|p| p.x.is_finite() && p.y.is_finite()).collect();
    let cal_bins: Vec<(f64, f64, String)> = extracted.calibration_bins.into_iter().filter(|(x, y, _)| x.is_finite() && y.is_finite()).collect();

    if pts.is_empty() && cal_bins.is_empty() {
        return emit_empty_diagnostic(scene, "empty_actual_vs_predicted", "no observed / predicted coordinate pairs available");
    }

    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in &pts {
        lo = lo.min(p.x).min(p.y);
        hi = hi.max(p.x).max(p.y);
    }
    for &(x, y, _) in &cal_bins {
        lo = lo.min(x).min(y);
        hi = hi.max(x).max(y);
    }
    let (x_bounds, y_bounds) = if extracted.is_probability_scale && lo >= -1e-6 && hi <= 1.0 + 1e-6 {
        ((-0.04, 1.04), (-0.04, 1.04))
    } else {
        let pad = proportional_axis_pad(&graph.spec, lo, hi, 0.08);
        ((lo - pad, hi + pad), (lo - pad, hi + pad))
    };

    let frame_graph = apply_default_axis_titles(graph, extracted.x_label, extracted.y_label, true);
    let has_both = !pts.is_empty() && !cal_bins.is_empty();
    let info_id = doc.paired_info_sheet_id(&frame_graph.spec.primary_source_sheet_id);
    let legend_box_width_pt = if has_both {
        crate::scales::auto_legend_box_width_pt(&frame_graph.spec.legend, ["Observations", "Calibration bins"], doc, info_id, typography)
    } else {
        None
    };

    let (x_axis, y_axis) = layout_diag_xy_frame(
        scene,
        &frame_graph,
        doc,
        x_bounds,
        y_bounds,
        PlotMarginConfig { has_legend: has_both, legend_box_width_pt, ..PlotMarginConfig::default() },
        typography,
    );
    let r = scene.plot_rect_pt;

    // Deterministic y = x identity reference line across every active (seg_x, seg_y) pair.
    emit_identity_reference_line(scene, &x_axis, &y_axis);

    let obs_color = graph.spec.palette.color_at(0);
    let cal_color = if has_both { graph.spec.palette.color_at(1) } else { obs_color };

    // 1. Row-level observed vs predicted scatter points.
    emit_diag_scatter_points(
        scene,
        &graph.spec,
        &pts,
        &x_axis,
        &y_axis,
        &DiagScatterStyle {
            base_marker: diag_circle_marker(
                &graph.spec,
                if has_both { obs_color.with_alpha(150) } else { obs_color },
                if has_both { 3.8 } else { 4.8 },
                0.45,
            ),
            x_summary_label: "Predicted",
            y_summary_label: "Observed",
        },
    );

    // 2. Hosmer–Lemeshow calibration bins (Expected rate vs Observed rate) + connecting polyline.
    if !cal_bins.is_empty() {
        let mut sorted_bins = cal_bins;
        sorted_bins.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
        emit_mapped_polyline(
            scene,
            &x_axis,
            &y_axis,
            sorted_bins.iter().map(|&(exp_r, obs_r, _)| (exp_r, obs_r)),
            solid_stroke(cal_color, 1.6, LineDashStyle::Solid),
        );
        let n_bins = sorted_bins.len();
        let mapped_bins: Vec<_> = sorted_bins
            .into_iter()
            .filter_map(|(exp_r, obs_r, lbl)| match (x_axis.map_value(exp_r), y_axis.map_value(obs_r)) {
                (Some((_, px)), Some((_, py))) => Some((PointPt::new(px, py), exp_r, obs_r, lbl)),
                _ => None,
            })
            .collect();
        warn_hidden_marks(scene, n_bins - mapped_bins.len(), "calibration bin");
        let bin_marker = MarkerStyle {
            shape: MarkerShape::Diamond,
            fill_mode: MarkerFillMode::Filled,
            size_pt: 5.8,
            fill_color: cal_color,
            stroke_color: Rgba8::BLACK,
            stroke_width_pt: 0.6,
        };
        let sheet_id = graph.spec.primary_source_sheet_id.clone();
        for (idx, (center_pt, exp_r, obs_r, lbl)) in mapped_bins.into_iter().enumerate() {
            emit_marker(&mut scene.primitives, center_pt, &bin_marker, Some(r));
            scene.plotted_points.push(PlottedPointMeta {
                center_pt,
                radius_pt: 3.5,
                source_cell: SourceCellId { sheet_id: sheet_id.clone(), row: idx, col: 0, subcol: 0 },
                series_label: if lbl.is_empty() { String::from("Calibration bin") } else { lbl },
                value_summary: format!("Expected={}, Observed={}", format_point_value(exp_r), format_point_value(obs_r)),
            });
        }
    }

    if let Some(badge) = extracted.hl_badge {
        emit_diag_stat_badge(scene, badge, r.bottom() - 8.0);
    }

    if has_both {
        let entries = vec![
            LegendEntry::marker(
                String::from("Observations"),
                MarkerStyle { fill_color: obs_color, stroke_color: obs_color, size_pt: 4.5, ..MarkerStyle::default() },
            ),
            LegendEntry::line_and_marker(
                String::from("Calibration bins"),
                cal_color,
                LineDashStyle::Solid,
                MarkerStyle {
                    shape: MarkerShape::Diamond,
                    fill_color: cal_color,
                    stroke_color: Rgba8::BLACK,
                    size_pt: 5.2,
                    ..MarkerStyle::default()
                },
            ),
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
    }

    Ok(())
}

fn emit_identity_reference_line(scene: &mut ChartScene, x_axis: &crate::xy::SegmentedAxis, y_axis: &crate::xy::SegmentedAxis) {
    let ref_stroke = solid_stroke(Rgba8::rgb(115, 123, 134), 1.1, LineDashStyle::Dashed);
    emit_segmented_line_pairs(scene, x_axis, y_axis, ref_stroke, |sx_lo, sx_hi, sy_lo, sy_hi| {
        let lo = sx_lo.max(sy_lo);
        let hi = sx_hi.min(sy_hi);
        (lo.is_finite() && hi.is_finite() && hi > lo).then_some((lo, hi, lo, hi))
    });
}

fn extract_calibration_bins(tab: &ResultTab) -> Vec<(f64, f64, String)> {
    let exp_rate = find_header_col(&tab.column_headers, |h| h.contains("expected") && h.contains("rate"))
        .or_else(|| find_header_col(&tab.column_headers, |h| h.contains("expected") && h.contains("prob")));
    let obs_rate = find_header_col(&tab.column_headers, |h| h.contains("observed") && h.contains("rate"))
        .or_else(|| find_header_col(&tab.column_headers, |h| h.contains("observed") && h.contains("prob")));
    let (exp_col, obs_col) = match (exp_rate, obs_rate) {
        (Some(e), Some(o)) => (Some(e), Some(o)),
        _ => (find_header_col(&tab.column_headers, |h| h.contains("expected")), find_header_col(&tab.column_headers, |h| h.contains("observed"))),
    };
    let (Some(ec), Some(oc)) = (exp_col, obs_col) else {
        return Vec::new();
    };
    tab.rows
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            let ex = result_cell_num(row.get(ec)?)?;
            let ob = result_cell_num(row.get(oc)?)?;
            let lbl = tab.row_labels.get(i).cloned().unwrap_or_else(|| format!("Bin {}", i + 1));
            Some((ex, ob, lbl))
        })
        .collect()
}

fn extract_actual_pred_tab_points(res: &ResultSheet, tab: &ResultTab, graph: &GraphSheet, doc: &ProjectDocument) -> (Vec<DiagPoint>, String, String) {
    let (ds_col, x_col, y_col, obs_col) = extract_residuals_cols(&tab.column_headers);
    let x_hdr = x_col.and_then(|c| tab.column_headers.get(c)).cloned().unwrap_or_else(|| String::from("Predicted Value"));
    let y_hdr = obs_col.and_then(|c| tab.column_headers.get(c)).cloned().unwrap_or_else(|| String::from("Observed Value"));

    let pts = extract_filtered_tab_diag_points(res, tab, ds_col, graph, doc, |_, _, row| {
        let (pred, obs) = match (x_col, obs_col, y_col) {
            (Some(xc), Some(oc), _) => (result_cell_num(row.get(xc)?)?, result_cell_num(row.get(oc)?)?),
            (Some(xc), None, Some(yc)) => {
                let fitted = result_cell_num(row.get(xc)?)?;
                let resid = result_cell_num(row.get(yc)?)?;
                (fitted, fitted + resid)
            }
            _ => return None,
        };
        (pred.is_finite() && obs.is_finite()).then_some((pred, obs))
    });
    (pts, x_hdr, y_hdr)
}

fn extract_actual_vs_pred(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> ActualVsPredExtracted {
    let empty = ActualVsPredExtracted {
        points: Vec::new(),
        calibration_bins: Vec::new(),
        x_label: String::from("Predicted Value"),
        y_label: String::from("Observed Value"),
        is_probability_scale: false,
        hl_badge: None,
    };

    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, is_actual_pred_result) {
        let is_logistic = matches!(
            res.analysis.kind,
            AnalysisKind::GeneralizedLinearModel(GlmSpec { family: GlmFamily::Logistic, .. }) | AnalysisKind::SimpleLogisticRegression(_)
        );
        let calibration_bins = res.tabs.iter().find(|t| t.id == "glm-logistic-calibration").map(extract_calibration_bins).unwrap_or_default();
        let hl_badge = res
            .scalars
            .iter()
            .find(|s| s.key == "Hosmer-Lemeshow P" && s.value.is_finite())
            .map(|s| format!("Hosmer-Lemeshow {}", format_diag_p_eq(s.value)));

        let row_tab = find_preferred_diag_tab(
            res,
            |t| GLM_DIAG_TAB_IDS.contains(&t.id.as_str()),
            |t| t.id != "glm-logistic-calibration" && is_actual_pred_tab(t),
        );

        let (points, x_hdr, y_hdr) = match row_tab {
            Some(tab) => {
                if !GLM_DIAG_TAB_IDS.contains(&tab.id.as_str())
                    && let Some((_, coord_pts)) = extract_diagnostic_coordinate_points(res, graph, doc, |r| Some((r.predicted?, r.actual?)))
                    && !coord_pts.is_empty()
                {
                    let (_, x_col, _, obs_col) = extract_residuals_cols(&tab.column_headers);
                    let x_hdr = x_col.and_then(|c| tab.column_headers.get(c)).cloned().unwrap_or_else(|| String::from("Predicted Value"));
                    let y_hdr = obs_col.and_then(|c| tab.column_headers.get(c)).cloned().unwrap_or_else(|| String::from("Observed Value"));
                    (coord_pts, x_hdr, y_hdr)
                } else {
                    extract_actual_pred_tab_points(res, tab, graph, doc)
                }
            }
            None => (
                Vec::new(),
                if !calibration_bins.is_empty() { String::from("Expected Rate") } else { String::from("Predicted Value") },
                if !calibration_bins.is_empty() { String::from("Observed Rate") } else { String::from("Observed Value") },
            ),
        };
        let prob_scale = is_logistic || (!calibration_bins.is_empty() && points.is_empty());
        return ActualVsPredExtracted { points, calibration_bins, x_label: x_hdr, y_label: y_hdr, is_probability_scale: prob_scale, hl_badge };
    }

    if has_blocked_matching_result(graph, doc, is_actual_pred_result) {
        return empty;
    }
    if blocks_raw_fallback_for_linked_result(graph, doc) {
        warn_linked_result_without_diagnostic(graph, doc, "actual-vs-predicted", warnings);
        return empty;
    }

    let Some(ds) = resolve_source_data_sheet_checked(graph, doc, warnings) else {
        return empty;
    };
    let ds_idx = super::resolve_diagnostic_dataset_index(graph, doc, None);
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let pts = ols_diag_points(active_xy_pairs_with_sources(&ds.id, xy, ds_idx), |_, fitted, _, obs_y| (fitted, obs_y));
            ActualVsPredExtracted { points: pts, ..empty }
        }
        TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 2 => {
            let xi = graph.spec.multivariate.as_ref().map_or(0, |m| m.x_column);
            let yi = graph.spec.multivariate.as_ref().map_or(1, |m| m.y_column);
            let x_title = mv.variables.get(xi).map_or_else(|| String::from("Predicted Value"), |v| v.title.clone());
            let (raw, y_title) = active_mv_xy_pairs_with_sources(&ds.id, mv, xi, yi, "Observed Value");
            let xl = x_title.to_ascii_lowercase();
            let yl = y_title.to_ascii_lowercase();
            if xl.contains("pred") || xl.contains("fit") || xl.contains("expect") || yl.contains("obs") || yl.contains("actual") {
                let pts = raw.into_iter().map(|(x, y, source, series_label)| DiagPoint { x, y, label: None, source, series_label }).collect();
                return ActualVsPredExtracted { points: pts, x_label: x_title, y_label: y_title, ..empty };
            }
            let pts = ols_diag_points(raw, |_, fitted, _, obs_y| (fitted, obs_y));
            ActualVsPredExtracted { points: pts, ..empty }
        }
        _ => empty,
    }
}
