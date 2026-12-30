//! Sequential residual vs observation index (row order) diagnostic plot with `y = 0` reference line
//! for Linear/Logistic/Poisson GLMs, Cox PH residuals (`cox-snell-residuals`, `cox-covariate-residuals`),
//! nonlinear fits, and raw data tables.

use curvebook_doc::{GraphSheet, ProjectDocument, ResultSheet, ResultTab, ResultTabKind, TableArchetype};
use curvebook_palette::{LineDashStyle, Rgba8};

use super::scatter_common::{
    DiagScatterStyle, apply_default_axis_titles, diag_circle_marker, diag_points_xy_extents, emit_diag_scatter_points, emit_empty_diagnostic,
    emit_horizontal_ref_line, emit_mapped_polyline, layout_diag_xy_frame, proportional_axis_pad,
};
use super::{
    DiagPoint, GLM_DIAG_TAB_IDS, active_mv_xy_pairs_with_sources, active_xy_pairs_with_sources, blocks_raw_fallback_for_linked_result,
    collect_ds_active_values_with_sources, extract_filtered_tab_diag_points, extract_residuals_cols, find_header_col,
    find_matching_result_where_checked, find_preferred_diag_tab, has_blocked_matching_result, is_ds_pre_summarized, ols_diag_points,
    resolve_source_data_sheet_checked, result_cell_num, warn_linked_result_without_diagnostic, warn_pre_summarized_summary_only,
};
use crate::scene::{ChartError, ChartScene, ChartWarning};
use crate::survival_cat::{PlotMarginConfig, solid_stroke};

fn is_preferred_row_diag_tab_id(id: &str) -> bool {
    GLM_DIAG_TAB_IDS.contains(&id) || matches!(id, "cox-snell-residuals" | "cox-covariate-residuals")
}

fn select_row_residual_col(headers: &[String]) -> Option<usize> {
    let preferred_exact = [
        "raw residual",
        "residual",
        "martingale residual",
        "pearson residual",
        "deviance residual",
        "standardized residual",
        "studentized residual",
        "cox-snell residual",
    ];
    for target in preferred_exact {
        if let Some(idx) = find_header_col(headers, |h| h == target) {
            return Some(idx);
        }
    }
    find_header_col(headers, |h| {
        (h.contains("residual") || h.contains("resid"))
            && !h.contains("normal")
            && !h.contains("qq")
            && !h.contains("q-q")
            && !h.contains("expected")
            && !h.contains("abs")
            && !h.contains("squared")
    })
}

fn is_row_residual_tab(tab: &ResultTab) -> bool {
    if is_preferred_row_diag_tab_id(&tab.id) {
        return true;
    }
    if matches!(
        tab.id.as_str(),
        "pca-scores"
            | "pca-standardized-data"
            | "glm-logistic-calibration"
            | "glm-logistic-classification"
            | "heteroscedasticity"
            | "variance-homogeneity"
    ) {
        return false;
    }
    if tab.kind == ResultTabKind::Residuals {
        return true;
    }
    if tab.kind == ResultTabKind::Diagnostics {
        if select_row_residual_col(&tab.column_headers).is_some() {
            return true;
        }
        let (_, x_col, _, obs_col) = extract_residuals_cols(&tab.column_headers);
        return x_col.is_some() && obs_col.is_some();
    }
    false
}

fn find_row_residual_tab(res: &ResultSheet) -> Option<&ResultTab> {
    find_preferred_diag_tab(res, |t| is_preferred_row_diag_tab_id(&t.id), is_row_residual_tab)
}

fn is_row_residual_result(res: &ResultSheet) -> bool {
    find_row_residual_tab(res).is_some()
}

/// Compile [`curvebook_doc::DiagnosticPlotKind::ResidualVsRowPlot`] (residuals vs observation row order).
pub(in crate::multivariate_layout) fn compile_residual_vs_row_plot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let (pts, y_label) = extract_residual_vs_row_points(graph, doc, &mut scene.warnings);
    let pts: Vec<DiagPoint> = pts.into_iter().filter(|p| p.x.is_finite() && p.y.is_finite()).collect();
    if pts.is_empty() {
        return emit_empty_diagnostic(scene, "empty_residuals", "no residual observations available for residual-vs-row plot");
    }

    let ((x_min, x_max), (raw_y_min, raw_y_max)) = diag_points_xy_extents(&pts);
    let (y_min, y_max) = (raw_y_min.min(0.0), raw_y_max.max(0.0));
    let x_pad = if (x_max - x_min).abs() < 1e-12 { 0.5 } else { (x_max - x_min) * 0.06 };
    let y_pad = proportional_axis_pad(&graph.spec, y_min, y_max, 0.12);

    let frame_graph = apply_default_axis_titles(graph, "Observation Index (Row Order)", y_label, true);
    let (x_axis, y_axis) = layout_diag_xy_frame(
        scene,
        &frame_graph,
        doc,
        ((x_min - x_pad).max(0.0), x_max + x_pad),
        (y_min - y_pad, y_max + y_pad),
        PlotMarginConfig::default(),
        typography,
    );

    // Horizontal y = 0 reference line.
    emit_horizontal_ref_line(scene, &x_axis, &y_axis, 0.0, solid_stroke(Rgba8::rgb(110, 118, 128), 1.0, LineDashStyle::Dashed));

    let color = graph.spec.palette.color_at(0);

    // Subtle sequential connecting line to reveal serial drift / autocorrelation along row order.
    if pts.len() >= 2 {
        emit_mapped_polyline(scene, &x_axis, &y_axis, pts.iter().map(|p| (p.x, p.y)), solid_stroke(color.with_alpha(105), 0.9, LineDashStyle::Solid));
    }

    emit_diag_scatter_points(
        scene,
        &graph.spec,
        &pts,
        &x_axis,
        &y_axis,
        &DiagScatterStyle { base_marker: diag_circle_marker(&graph.spec, color, 4.8, 0.5), x_summary_label: "Row", y_summary_label: "Residual" },
    );

    Ok(())
}

fn extract_residual_vs_row_points(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> (Vec<DiagPoint>, String) {
    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, is_row_residual_result)
        && let Some(tab) = find_row_residual_tab(res)
    {
        return extract_row_residuals_from_tab(res, tab, graph, doc);
    }
    if has_blocked_matching_result(graph, doc, is_row_residual_result) {
        return (Vec::new(), String::from("Residual"));
    }
    if blocks_raw_fallback_for_linked_result(graph, doc) {
        warn_linked_result_without_diagnostic(graph, doc, "residual", warnings);
        return (Vec::new(), String::from("Residual"));
    }

    let Some(ds) = resolve_source_data_sheet_checked(graph, doc, warnings) else {
        return (Vec::new(), String::from("Residual"));
    };
    let ds_idx = super::resolve_diagnostic_dataset_index(graph, doc, None);
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let pairs = active_xy_pairs_with_sources(&ds.id, xy, ds_idx);
            if !pairs.is_empty() && xy.y_subcolumn_mode.is_pre_summarized() {
                warn_pre_summarized_summary_only(warnings);
            }
            let pts = ols_diag_points(pairs, |i, _, resid, _| ((i + 1) as f64, resid));
            (pts, String::from("Residual"))
        }
        TableArchetype::Column(_) | TableArchetype::Grouped(_) => {
            let (val_sources, lbl) = collect_ds_active_values_with_sources(ds, ds_idx);
            if !val_sources.is_empty() && is_ds_pre_summarized(ds) {
                warn_pre_summarized_summary_only(warnings);
            }
            let mean = if val_sources.is_empty() { 0.0 } else { val_sources.iter().map(|(v, _)| *v).sum::<f64>() / (val_sources.len() as f64) };
            let pts = val_sources
                .into_iter()
                .enumerate()
                .map(|(i, (v, source))| DiagPoint { x: (i + 1) as f64, y: v - mean, label: None, source, series_label: lbl.clone() })
                .collect();
            (pts, String::from("Residual"))
        }
        TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 2 => {
            let xi = graph.spec.multivariate.as_ref().map_or(0, |m| m.x_column);
            let yi = graph.spec.multivariate.as_ref().map_or(1, |m| m.y_column);
            let (raw, y_lbl) = active_mv_xy_pairs_with_sources(&ds.id, mv, xi, yi, "Residual");
            if y_lbl.to_ascii_lowercase().contains("resid") {
                let pts = raw
                    .into_iter()
                    .enumerate()
                    .map(|(i, (_, y, source, series_label))| DiagPoint { x: (i + 1) as f64, y, label: None, source, series_label })
                    .collect();
                return (pts, y_lbl);
            }
            let pts = ols_diag_points(raw, |i, _, resid, _| ((i + 1) as f64, resid));
            (pts, String::from("Residual"))
        }
        _ => (Vec::new(), String::from("Residual")),
    }
}

fn extract_row_residuals_from_tab(res: &ResultSheet, tab: &ResultTab, graph: &GraphSheet, doc: &ProjectDocument) -> (Vec<DiagPoint>, String) {
    let (ds_col, x_col, _, obs_col) = extract_residuals_cols(&tab.column_headers);
    let resid_col = select_row_residual_col(&tab.column_headers);
    let y_hdr = resid_col.and_then(|c| tab.column_headers.get(c)).cloned().unwrap_or_else(|| String::from("Residual"));

    let pts = extract_filtered_tab_diag_points(res, tab, ds_col, graph, doc, |_, k, row| {
        let rv = match (resid_col, x_col, obs_col) {
            (Some(rc), _, _) => result_cell_num(row.get(rc)?)?,
            (None, Some(xc), Some(oc)) if xc != oc => result_cell_num(row.get(oc)?)? - result_cell_num(row.get(xc)?)?,
            _ => row.iter().find_map(result_cell_num)?,
        };
        rv.is_finite().then_some(((k + 1) as f64, rv))
    });
    (pts, y_hdr)
}
