//! Homoscedasticity diagnostic plot (`|residual|` vs predicted value / group spread)
//! for ANOVA, Linear/Logistic/Poisson GLM diagnostics, nonlinear fits, and raw tables.

use std::collections::BTreeMap;

use curvebook_doc::{
    AnalysisKind, DataSheet, FactorialAnovaSpec, GraphSheet, OneWayMethod, ProjectDocument, ResultCell, ResultSheet, ResultTab, ResultTabKind,
    SheetId, TableArchetype, VariableRole,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};

use super::super::multivariate::cell_token;
use super::scatter_common::{
    DiagScatterStyle, apply_default_axis_titles, diag_circle_marker, diag_points_xy_extents, emit_diag_scatter_points, emit_diag_stat_badge,
    emit_empty_diagnostic, layout_diag_xy_frame,
};
use super::{
    DiagPoint, GLM_DIAG_TAB_IDS, active_mv_xy_pairs_with_sources, active_xy_pairs_with_sources, collect_ds_active_values_with_sources,
    extract_residuals_cols, extract_residuals_tab_points, find_matching_result_where_checked, find_preferred_diag_tab, has_blocked_matching_result,
    is_ds_pre_summarized, ols_diag_points, resolve_analysis_source_data_sheet, resolve_source_data_sheet_checked, result_cell_num,
    warn_pre_summarized_summary_only,
};
use crate::scene::{ChartError, ChartScene, ChartWarning, Path2D, PointPt, RectPt, ScenePrimitive, SourceCellId};
use crate::survival_cat::{PlotMarginConfig, solid_stroke};

struct HomoscedasticityExtracted {
    points: Vec<DiagPoint>,
    x_label: String,
    y_label: String,
    stat_badge: Option<String>,
}

fn is_tabular_homoscedasticity_tab(tab: &ResultTab) -> bool {
    if GLM_DIAG_TAB_IDS.contains(&tab.id.as_str()) {
        return true;
    }
    if matches!(
        tab.id.as_str(),
        "heteroscedasticity"
            | "variance-homogeneity"
            | "glm-logistic-calibration"
            | "glm-logistic-classification"
            | "pca-scores"
            | "pca-standardized-data"
            | "cox-snell-residuals"
            | "cox-covariate-residuals"
    ) {
        return false;
    }
    if tab.kind == ResultTabKind::Residuals {
        return true;
    }
    if tab.kind == ResultTabKind::Diagnostics {
        let (_, x_col, y_col, obs_col) = extract_residuals_cols(&tab.column_headers);
        return x_col.is_some() && (y_col.is_some() || obs_col.is_some());
    }
    false
}

fn find_homoscedasticity_tab(res: &ResultSheet) -> Option<&ResultTab> {
    find_preferred_diag_tab(res, |t| GLM_DIAG_TAB_IDS.contains(&t.id.as_str()), is_tabular_homoscedasticity_tab)
}

fn is_homoscedasticity_result(res: &ResultSheet) -> bool {
    find_homoscedasticity_tab(res).is_some() || matches!(res.analysis.kind, AnalysisKind::OneWayAnova(_) | AnalysisKind::FactorialAnova(_))
}

fn resolve_homoscedasticity_badge(res: &ResultSheet) -> Option<String> {
    let rho = res.scalars.iter().find(|s| s.key == "Heteroscedasticity Spearman rho" && s.value.is_finite()).map(|s| s.value);
    let p = res.scalars.iter().find(|s| s.key == "Heteroscedasticity P" && s.value.is_finite()).map(|s| s.value);
    if let (Some(r), Some(pv)) = (rho, p) {
        return Some(format!("Spearman \u{03c1} = {r:.3}, P = {pv:.4}"));
    }
    if let Some(tab) = res.tabs.iter().find(|t| t.id == "variance-homogeneity")
        && let Some(row) = tab.rows.first()
        && let Some(ResultCell::PValue { raw, .. }) = row.get(3)
        && raw.is_finite()
    {
        return Some(format!("Brown-Forsythe P = {raw:.4}"));
    }
    None
}

/// Compile [`curvebook_doc::DiagnosticPlotKind::HomoscedasticityPlot`] (`|residual|` vs predicted).
pub(in crate::multivariate_layout) fn compile_homoscedasticity_plot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let extracted = extract_homoscedasticity_points(graph, doc, &mut scene.warnings);
    let pts: Vec<DiagPoint> = extracted.points.into_iter().filter(|p| p.x.is_finite() && p.y.is_finite() && p.y >= 0.0).collect();
    if pts.is_empty() {
        return emit_empty_diagnostic(
            scene,
            "empty_homoscedasticity",
            "no predicted / absolute-residual observations available for homoscedasticity plot",
        );
    }

    let ((x_min, x_max), (_, raw_y_max)) = diag_points_xy_extents(&pts);
    let y_max = raw_y_max.max(0.0);
    let x_pad = (x_max - x_min).max(1.0) * 0.08;
    let y_top = if y_max > 0.0 { y_max * 1.15 } else { 1.0 };

    let frame_graph = apply_default_axis_titles(graph, extracted.x_label, extracted.y_label, true);
    let (x_axis, y_axis) =
        layout_diag_xy_frame(scene, &frame_graph, doc, (x_min - x_pad, x_max + x_pad), (0.0, y_top), PlotMarginConfig::default(), typography);
    let r = scene.plot_rect_pt;

    emit_homoscedasticity_reference_line(scene, &pts, &x_axis, &y_axis, r);

    emit_diag_scatter_points(
        scene,
        &graph.spec,
        &pts,
        &x_axis,
        &y_axis,
        &DiagScatterStyle {
            base_marker: diag_circle_marker(&graph.spec, graph.spec.palette.color_at(0), 4.8, 0.5),
            x_summary_label: "Predicted",
            y_summary_label: "|Residual|",
        },
    );

    if let Some(badge) = extracted.stat_badge {
        emit_diag_stat_badge(scene, badge, r.y + 11.0);
    }
    Ok(())
}

fn emit_homoscedasticity_reference_line(
    scene: &mut ChartScene,
    pts: &[DiagPoint],
    x_axis: &crate::xy::SegmentedAxis,
    y_axis: &crate::xy::SegmentedAxis,
    r: RectPt,
) {
    let n = pts.len() as f64;
    let mx = pts.iter().map(|p| p.x).sum::<f64>() / n;
    let my = pts.iter().map(|p| p.y).sum::<f64>() / n;
    let sxx = pts.iter().map(|p| (p.x - mx) * (p.x - mx)).sum::<f64>();
    let sxy = pts.iter().map(|p| (p.x - mx) * (p.y - my)).sum::<f64>();
    let (slope, intercept) = if pts.len() >= 2 && sxx > 1e-12 {
        let b1 = sxy / sxx;
        (b1, my - b1 * mx)
    } else {
        (0.0, my)
    };
    let ref_stroke = solid_stroke(Rgba8::rgb(110, 118, 128), 1.0, LineDashStyle::Dashed);
    for seg_x in &x_axis.segments {
        let sx0 = seg_x.domain_min.min(seg_x.domain_max);
        let sx1 = seg_x.domain_min.max(seg_x.domain_max);
        let raw_y0 = intercept + slope * sx0;
        let raw_y1 = intercept + slope * sx1;
        if raw_y0 < 0.0 && raw_y1 < 0.0 {
            continue;
        }
        let (cx0, sy0, cx1, sy1) = if raw_y0 < 0.0 && slope > 0.0 {
            ((-intercept / slope).clamp_or_lo(sx0, sx1), 0.0, sx1, raw_y1)
        } else if raw_y1 < 0.0 && slope < 0.0 {
            (sx0, raw_y0, (-intercept / slope).clamp_or_lo(sx0, sx1), 0.0)
        } else {
            (sx0, raw_y0.max(0.0), sx1, raw_y1.max(0.0))
        };
        if (cx1 - cx0).abs() <= 1e-12 && (sy1 - sy0).abs() <= 1e-12 {
            continue;
        }
        if let (Some(px0), Some(px1), Some((_, py0)), Some((_, py1))) = (
            seg_x.mapping().map_value(cx0, seg_x.span_start_pt, seg_x.span_end_pt),
            seg_x.mapping().map_value(cx1, seg_x.span_start_pt, seg_x.span_end_pt),
            y_axis.map_value(sy0),
            y_axis.map_value(sy1),
        ) {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(px0, py0), PointPt::new(px1, py1)),
                fill: None,
                stroke: Some(ref_stroke),
                clip: Some(r),
            });
        }
    }
}

fn extract_homoscedasticity_points(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> HomoscedasticityExtracted {
    let default_out = |points: Vec<DiagPoint>, x_label: &str, y_label: &str, stat_badge: Option<String>| HomoscedasticityExtracted {
        points,
        x_label: String::from(x_label),
        y_label: String::from(y_label),
        stat_badge,
    };

    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, is_homoscedasticity_result) {
        let badge = resolve_homoscedasticity_badge(res);
        if let Some(tab) = find_homoscedasticity_tab(res) {
            let (_, x_col, y_col, _) = extract_residuals_cols(&tab.column_headers);
            let x_hdr = x_col.and_then(|c| tab.column_headers.get(c)).cloned().unwrap_or_else(|| String::from("Predicted Value"));
            let y_hdr = y_col.and_then(|c| tab.column_headers.get(c)).map(|h| format!("|{h}|")).unwrap_or_else(|| String::from("|Residual|"));
            let pts: Vec<DiagPoint> = extract_residuals_tab_points(res, tab, graph, doc)
                .into_iter()
                .map(|mut p| {
                    p.y = p.y.abs();
                    p
                })
                .collect();
            return HomoscedasticityExtracted { points: pts, x_label: x_hdr, y_label: y_hdr, stat_badge: badge };
        }

        if let AnalysisKind::OneWayAnova(ow) = &res.analysis.kind {
            let lognormal = matches!(
                ow.method,
                OneWayMethod::LognormalOrdinary
                    | OneWayMethod::LognormalWelch
                    | OneWayMethod::LognormalWelchBf
                    | OneWayMethod::LognormalRepeatedMeasures { .. }
            );
            if let Some(ds) = resolve_analysis_source_data_sheet(res, graph, doc) {
                let pts = extract_one_way_group_spread(ds, &res.analysis.selected_data_sets, lognormal, warnings);
                let x_lbl = if lognormal { "Predicted Mean ln(Y)" } else { "Predicted Group Mean" };
                let y_lbl = if lognormal { "|Residual ln(Y)|" } else { "|Residual|" };
                return default_out(pts, x_lbl, y_lbl, badge);
            }
        }

        if let AnalysisKind::FactorialAnova(fac) = &res.analysis.kind {
            let pts = extract_factorial_group_spread(res, fac, graph, doc);
            return default_out(pts, "Predicted Cell Mean", "|Residual|", badge);
        }
    }

    if has_blocked_matching_result(graph, doc, is_homoscedasticity_result) || doc.result_sheet(&graph.spec.primary_source_sheet_id).is_some() {
        return default_out(Vec::new(), "Predicted Value", "|Residual|", None);
    }

    let Some(ds) = resolve_source_data_sheet_checked(graph, doc, warnings) else {
        return default_out(Vec::new(), "Predicted Value", "|Residual|", None);
    };
    let ds_idx = graph.spec.series.first().map_or(0, |s| s.data_set_index);
    match &ds.archetype {
        TableArchetype::Column(_) => {
            let pts = extract_one_way_group_spread(ds, &[], false, warnings);
            default_out(pts, "Predicted Group Mean", "|Residual|", None)
        }
        TableArchetype::Grouped(g) => {
            let pts = extract_grouped_table_spread(&ds.id, g, &[]);
            default_out(pts, "Predicted Cell Mean", "|Residual|", None)
        }
        TableArchetype::Xy(xy) => {
            let pairs = active_xy_pairs_with_sources(&ds.id, xy, ds_idx);
            if !pairs.is_empty() && xy.y_subcolumn_mode.is_pre_summarized() {
                warn_pre_summarized_summary_only(warnings);
            }
            let pts = ols_diag_points(pairs, |_, fitted, resid, _| (fitted, resid.abs()));
            default_out(pts, "Predicted Value", "|Residual|", None)
        }
        TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 2 => {
            let xi = graph.spec.multivariate.as_ref().map_or(0, |m| m.x_column);
            let yi = graph.spec.multivariate.as_ref().map_or(1, |m| m.y_column);
            if let (Some(cx), Some(_)) = (mv.variables.get(xi), mv.variables.get(yi))
                && cx.role == VariableRole::Categorical
            {
                let pts = extract_mv_categorical_spread(&ds.id, mv, xi, yi, false);
                return default_out(pts, "Predicted Group Mean", "|Residual|", None);
            }
            let (raw, y_lbl) = active_mv_xy_pairs_with_sources(&ds.id, mv, xi, yi, "Residual");
            if y_lbl.to_ascii_lowercase().contains("resid") {
                let pts =
                    raw.into_iter().map(|(x, y, source, series_label)| DiagPoint { x, y: y.abs(), label: None, source, series_label }).collect();
                return default_out(pts, "Predicted Value", "|Residual|", None);
            }
            let pts = ols_diag_points(raw, |_, fitted, resid, _| (fitted, resid.abs()));
            default_out(pts, "Predicted Value", "|Residual|", None)
        }
        _ => default_out(Vec::new(), "Predicted Value", "|Residual|", None),
    }
}

fn push_group_abs_residuals<K>(
    cells: BTreeMap<K, Vec<(f64, usize)>>,
    sheet_id: &SheetId,
    col: usize,
    label_of: impl Fn(&K) -> String,
) -> Vec<DiagPoint> {
    let mut out = Vec::new();
    for (key, items) in cells {
        if items.is_empty() {
            continue;
        }
        let mean = items.iter().map(|(v, _)| *v).sum::<f64>() / (items.len() as f64);
        let lbl = label_of(&key);
        for (y, row) in items {
            out.push(DiagPoint {
                x: mean,
                y: (y - mean).abs(),
                label: Some(lbl.clone()),
                source: SourceCellId { sheet_id: sheet_id.clone(), row, col, subcol: 0 },
                series_label: lbl.clone(),
            });
        }
    }
    out
}

fn extract_one_way_group_spread(ds: &DataSheet, selected: &[usize], lognormal: bool, warnings: &mut Vec<ChartWarning>) -> Vec<DiagPoint> {
    let cols: Vec<usize> = match &ds.archetype {
        TableArchetype::Column(col) => {
            if is_ds_pre_summarized(ds) {
                warn_pre_summarized_summary_only(warnings);
            }
            if selected.is_empty() {
                (0..col.data_sets.len()).collect()
            } else {
                selected.iter().copied().filter(|&c| c < col.data_sets.len()).collect()
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            if selected.is_empty() {
                mv.variables
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !matches!(v.role, VariableRole::Categorical | VariableRole::Label))
                    .map(|(i, _)| i)
                    .collect()
            } else {
                selected.iter().copied().filter(|&c| c < mv.variables.len()).collect()
            }
        }
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    for c in cols {
        let (vals, lbl) = collect_ds_active_values_with_sources(ds, c);
        let transformed: Vec<(f64, SourceCellId)> = vals
            .into_iter()
            .filter_map(|(v, src)| {
                let y = if lognormal { (v > 0.0).then(|| v.ln())? } else { v };
                y.is_finite().then_some((y, src))
            })
            .collect();
        if transformed.is_empty() {
            continue;
        }
        let mean = transformed.iter().map(|(v, _)| *v).sum::<f64>() / (transformed.len() as f64);
        for (y, source) in transformed {
            out.push(DiagPoint { x: mean, y: (y - mean).abs(), label: Some(lbl.clone()), source, series_label: lbl.clone() });
        }
    }
    out
}

fn extract_mv_categorical_spread(
    sheet_id: &SheetId,
    mv: &curvebook_doc::MultipleVariablesTable,
    cat_col: usize,
    y_col: usize,
    lognormal: bool,
) -> Vec<DiagPoint> {
    let (Some(cc), Some(yc)) = (mv.variables.get(cat_col), mv.variables.get(y_col)) else {
        return Vec::new();
    };
    let mut groups: BTreeMap<String, Vec<(f64, usize)>> = BTreeMap::new();
    for r in 0..mv.row_count() {
        let Some(tok) = cell_token(cc, r) else { continue };
        let Some(raw) = yc.cells.get(r).and_then(|c| c.active_number()).filter(|v| v.is_finite()) else {
            continue;
        };
        let y = if lognormal {
            if raw <= 0.0 {
                continue;
            }
            raw.ln()
        } else {
            raw
        };
        if y.is_finite() {
            groups.entry(tok).or_default().push((y, r));
        }
    }
    push_group_abs_residuals(groups, sheet_id, y_col, Clone::clone)
}

fn extract_grouped_table_spread(sheet_id: &SheetId, g: &curvebook_doc::GroupedTable, selected: &[usize]) -> Vec<DiagPoint> {
    let cols: Vec<usize> =
        if selected.is_empty() { (0..g.data_sets.len()).collect() } else { selected.iter().copied().filter(|&c| c < g.data_sets.len()).collect() };
    let mut out = Vec::new();
    for &c in &cols {
        let Some(ds_col) = g.data_sets.get(c) else { continue };
        let lbl = ds_col.title.clone();
        for r in 0..g.row_count() {
            let Some(row_cells) = ds_col.cells.get(r) else { continue };
            let reps: Vec<(f64, usize)> = if g.subcolumn_mode.is_pre_summarized() {
                row_cells.first().and_then(|cell| cell.active_number()).filter(|v| v.is_finite()).map(|v| vec![(v, 0)]).unwrap_or_default()
            } else {
                row_cells.iter().enumerate().filter_map(|(sc, cell)| cell.active_number().filter(|v| v.is_finite()).map(|v| (v, sc))).collect()
            };
            if reps.is_empty() {
                continue;
            }
            let mean = reps.iter().map(|(v, _)| *v).sum::<f64>() / (reps.len() as f64);
            for (y, subcol) in reps {
                out.push(DiagPoint {
                    x: mean,
                    y: (y - mean).abs(),
                    label: Some(lbl.clone()),
                    source: SourceCellId { sheet_id: sheet_id.clone(), row: r, col: c, subcol },
                    series_label: lbl.clone(),
                });
            }
        }
    }
    out
}

fn extract_factorial_group_spread(res: &ResultSheet, fac: &FactorialAnovaSpec, graph: &GraphSheet, doc: &ProjectDocument) -> Vec<DiagPoint> {
    if let Some(ds) = resolve_analysis_source_data_sheet(res, graph, doc) {
        let from_ds = match &ds.archetype {
            TableArchetype::Grouped(g) => extract_grouped_table_spread(&ds.id, g, &res.analysis.selected_data_sets),
            TableArchetype::MultipleVariables(mv) => {
                let y_col = fac
                    .response_column
                    .or_else(|| mv.variables.iter().position(|v| matches!(v.role, VariableRole::Continuous | VariableRole::Calculated)));
                if let Some(yi) = y_col {
                    let factor_cols: Vec<usize> = if !fac.multifactor_columns.is_empty() {
                        fac.multifactor_columns.iter().copied().filter(|&c| c < mv.variables.len() && c != yi).collect()
                    } else {
                        mv.variables.iter().enumerate().filter(|&(i, v)| i != yi && v.role == VariableRole::Categorical).map(|(i, _)| i).collect()
                    };
                    if factor_cols.is_empty() {
                        Vec::new()
                    } else {
                        let mut cells: BTreeMap<Vec<String>, Vec<(f64, usize)>> = BTreeMap::new();
                        for r in 0..mv.row_count() {
                            let Some(y) = mv.variables.get(yi).and_then(|v| v.cells.get(r)).and_then(|c| c.active_number()).filter(|v| v.is_finite())
                            else {
                                continue;
                            };
                            let mut key = Vec::with_capacity(factor_cols.len());
                            let mut valid = true;
                            for &fc in &factor_cols {
                                if let Some(tok) = mv.variables.get(fc).and_then(|v| cell_token(v, r)) {
                                    key.push(tok);
                                } else {
                                    valid = false;
                                    break;
                                }
                            }
                            if valid {
                                cells.entry(key).or_default().push((y, r));
                            }
                        }
                        push_group_abs_residuals(cells, &ds.id, yi, |key| key.join(" / "))
                    }
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };
        if !from_ds.is_empty() {
            return from_ds;
        }
    }

    if let Some(tab) = res.tabs.iter().find(|t| t.id == "consolidated-data")
        && tab.column_headers.len() >= 2
    {
        let val_col = tab.column_headers.len() - 1;
        let mut cells: BTreeMap<Vec<String>, Vec<(f64, usize)>> = BTreeMap::new();
        for (i, row) in tab.rows.iter().enumerate() {
            let Some(y) = row.get(val_col).and_then(result_cell_num) else { continue };
            let key: Vec<String> = row
                .iter()
                .take(val_col)
                .map(|c| match c {
                    ResultCell::Text(s) => s.clone(),
                    ResultCell::Number { value, .. } => format!("{value}"),
                    ResultCell::Integer(n) => n.to_string(),
                    _ => String::new(),
                })
                .collect();
            cells.entry(key).or_default().push((y, i));
        }
        let out = push_group_abs_residuals(cells, &res.id, val_col, |key| key.join(" / "));
        if !out.is_empty() {
            return out;
        }
    }

    Vec::new()
}
