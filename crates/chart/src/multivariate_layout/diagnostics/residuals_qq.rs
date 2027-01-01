//! Regression residual scatter and normal/lognormal Q-Q diagnostic plot builders.

use curvebook_doc::{
    AnalysisKind, FigureStyleProfile, GraphSheet, ProjectDocument, ResidualKind, ResidualPlotKind, ResidualPlotXAxis, ResultSheet, ResultTab,
    ResultTabKind, SheetId, TableArchetype,
};
use curvebook_math::dist::norm_ppf;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_stats::common::quartiles_hinge;

use super::scatter_common::{
    DiagScatterStyle, apply_default_axis_titles, diag_circle_marker, diag_points_xy_extents, emit_diag_scatter_points, emit_empty_diagnostic,
    emit_horizontal_ref_line, emit_segmented_linear_ref_line, layout_diag_xy_frame, proportional_axis_pad,
};
use super::{
    DiagPoint, active_mv_xy_pairs_with_sources, active_xy_pairs_with_sources, blocks_raw_fallback_for_linked_result,
    collect_ds_active_values_with_sources, extract_diagnostic_coordinate_points, extract_residuals_tab_points, find_dataset_col, find_header_col,
    find_matching_result_where_checked, has_blocked_matching_result, is_ds_pre_summarized, ols_diag_points, resolve_analysis_source_data_sheet,
    resolve_source_data_sheet_checked, result_cell_num, selected_dataset_label_in_tab, tab_row_matches_dataset,
    warn_linked_result_without_diagnostic, warn_pre_summarized_summary_only,
};
use crate::scene::{ChartError, ChartScene, ChartWarning, SourceCellId};
use crate::survival_cat::{PlotMarginConfig, solid_stroke};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResidualScale {
    Raw,
    Weighted,
    Deviance,
    Pearson,
}

impl ResidualScale {
    fn for_result(res: &ResultSheet, legacy_v1: bool) -> Self {
        if legacy_v1 {
            return Self::Raw;
        }
        match res.residual_definition.as_ref().map(|d| d.kind) {
            Some(ResidualKind::Weighted) => Self::Weighted,
            Some(ResidualKind::GlmDeviance) => Self::Deviance,
            Some(ResidualKind::GlmPearson) => Self::Pearson,
            _ => Self::Raw,
        }
    }

    fn y_axis_title(self) -> &'static str {
        match self {
            Self::Raw => "Residual",
            Self::Weighted => "Weighted Residual",
            Self::Deviance => "Deviance Residual",
            Self::Pearson => "Pearson Residual",
        }
    }

    fn qq_y_axis_title(self) -> &'static str {
        match self {
            Self::Raw => "Residual Quantiles",
            Self::Weighted => "Weighted Residual Quantiles",
            Self::Deviance => "Deviance Residual Quantiles",
            Self::Pearson => "Pearson Residual Quantiles",
        }
    }

    fn find_column(self, headers: &[String]) -> Option<usize> {
        let needle = match self {
            Self::Raw => return None,
            Self::Weighted => "weighted residual",
            Self::Deviance => "deviance residual",
            Self::Pearson => "pearson residual",
        };
        find_header_col(headers, |h| h == needle || h.contains(needle))
    }
}

fn extract_scaled_residuals_from_tab(
    res: &ResultSheet,
    tab: &ResultTab,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scale: ResidualScale,
) -> Option<(Vec<DiagPoint>, usize)> {
    let y_col = scale.find_column(&tab.column_headers)?;
    let (ds_col, x_col, _, _) = super::extract_residuals_cols(&tab.column_headers);
    let mut omitted = 0_usize;
    let pts = super::extract_filtered_tab_diag_points(res, tab, ds_col, graph, doc, |i, _, row| {
        let Some(yv) = row.get(y_col).and_then(result_cell_num) else {
            omitted += 1;
            return None;
        };
        let xv = match x_col {
            Some(xc) => match row.get(xc).and_then(result_cell_num) {
                Some(v) => v,
                None => {
                    omitted += 1;
                    return None;
                }
            },
            None => (i + 1) as f64,
        };
        Some((xv, yv))
    });
    (!pts.is_empty()).then_some((pts, omitted))
}

// 2f. Residual Plot (Fitted vs Residual + Zero Baseline)

struct ExtractedResiduals {
    points: Vec<DiagPoint>,
    x_label: String,
    y_label: &'static str,
    x_summary_label: &'static str,
}

fn resolve_predictor_x_label(res: &ResultSheet, graph: &GraphSheet, doc: &ProjectDocument) -> String {
    if let Some(ds) = resolve_analysis_source_data_sheet(res, graph, doc) {
        match &ds.archetype {
            TableArchetype::Xy(xy) => {
                let t = xy.x_title.trim();
                if !t.is_empty() && t != "X" {
                    return t.to_owned();
                }
            }
            TableArchetype::MultipleVariables(mv) => {
                let col_idx = match &res.analysis.kind {
                    AnalysisKind::GeneralizedLinearModel(glm) if glm.predictor_columns.len() == 1 => glm.predictor_columns.first().copied(),
                    AnalysisKind::LinearRegression(_) => graph.spec.multivariate.as_ref().map(|m| m.x_column).or(Some(0)),
                    _ => None,
                };
                if let Some(v) = col_idx.and_then(|c| mv.variables.get(c)) {
                    let t = v.title.trim();
                    if !t.is_empty() {
                        return t.to_owned();
                    }
                }
            }
            _ => {}
        }
    }
    String::from("Predictor (X)")
}

pub(in crate::multivariate_layout) fn compile_residual_plot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let extracted = extract_residual_points(graph, doc, &mut scene.warnings);
    if extracted.points.is_empty() {
        return emit_empty_diagnostic(scene, "empty_residuals", "no fitted/residual pairs available");
    }

    let ((x_min, x_max), (raw_y_min, raw_y_max)) = diag_points_xy_extents(&extracted.points);
    let (y_min, y_max) = (raw_y_min.min(0.0), raw_y_max.max(0.0));
    let x_pad = proportional_axis_pad(&graph.spec, x_min, x_max, 0.08);
    let y_pad = proportional_axis_pad(&graph.spec, y_min, y_max, 0.12);
    let frame_graph = apply_default_axis_titles(graph, extracted.x_label, extracted.y_label, false);

    let (x_axis, y_axis) = layout_diag_xy_frame(
        scene,
        &frame_graph,
        doc,
        (x_min - x_pad, x_max + x_pad),
        (y_min - y_pad, y_max + y_pad),
        PlotMarginConfig::default(),
        typography,
    );

    emit_horizontal_ref_line(scene, &x_axis, &y_axis, 0.0, solid_stroke(Rgba8::rgb(110, 118, 128), 1.0, LineDashStyle::Dashed));

    emit_diag_scatter_points(
        scene,
        &graph.spec,
        &extracted.points,
        &x_axis,
        &y_axis,
        &DiagScatterStyle {
            base_marker: diag_circle_marker(&graph.spec, graph.spec.palette.color_at(0), 4.8, 0.5),
            x_summary_label: extracted.x_summary_label,
            y_summary_label: extracted.y_label,
        },
    );
    Ok(())
}

fn extract_residuals_tab_with_labels(
    res: &ResultSheet,
    tab: &ResultTab,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    legacy_v1: bool,
    warnings: &mut Vec<ChartWarning>,
) -> ExtractedResiduals {
    let headers = &tab.column_headers;
    let ds_col = find_dataset_col(headers);
    let pred_x_col = find_header_col(headers, |h| h == "x" || h == "predictor (x)" || h == "predictor");
    // Respect persisted residual_x_axis / residual_y_kind choices (`F2.11`, `VP4.4`):
    // None defaults to FittedValue / Raw so saved graphs remain unchanged.
    let want_predictor_x = graph.spec.residual_x_axis == Some(ResidualPlotXAxis::Predictor);
    let want_weighted_y = !legacy_v1 && graph.spec.residual_y_kind == Some(ResidualPlotKind::Weighted);
    let use_predictor_x =
        want_predictor_x && pred_x_col.is_some_and(|xc| tab.rows.iter().any(|r| r.get(xc).and_then(result_cell_num).is_some_and(f64::is_finite)));

    let w_res_col = find_header_col(headers, |h| h.contains("weighted") && (h.contains("residual") || h.contains("resid")));
    let raw_res_col = find_header_col(headers, |h| {
        (h.contains("residual") || h.contains("resid"))
            && !h.contains("weighted")
            && !h.contains("studentized")
            && !h.contains("normal")
            && !h.contains("qq")
            && !h.contains("q-q")
            && !h.contains("expected")
            && !h.contains("abs")
            && !h.contains("squared")
    });
    let use_weighted_y = want_weighted_y && w_res_col.is_some();

    if use_predictor_x || use_weighted_y {
        let x_col = if use_predictor_x {
            pred_x_col
        } else {
            find_header_col(headers, |h| {
                (h.contains("predicted") && !h.contains("class"))
                    || h.contains("fitted")
                    || h.contains("y_hat")
                    || h.contains("yhat")
                    || h.contains("y-hat")
                    || h.contains('\u{0177}')
                    || h.contains("model y")
            })
        };
        let y_col = if use_weighted_y { w_res_col } else { raw_res_col.or(w_res_col) };
        if let (Some(xc), Some(yc)) = (x_col, y_col) {
            let mut omitted = 0_usize;
            let points = super::extract_filtered_tab_diag_points(res, tab, ds_col, graph, doc, |_, _, row| {
                let (Some(xv), Some(yv)) = (row.get(xc).and_then(result_cell_num), row.get(yc).and_then(result_cell_num)) else {
                    omitted += 1;
                    return None;
                };
                Some((xv, yv))
            });
            if !points.is_empty() {
                emit_omitted_diagnostic_rows_warning(omitted, warnings);
                let x_label = if use_predictor_x { resolve_predictor_x_label(res, graph, doc) } else { String::from("Fitted Value") };
                return ExtractedResiduals {
                    points,
                    x_label,
                    y_label: if use_weighted_y { "Weighted Residual" } else { "Residual" },
                    x_summary_label: if use_predictor_x { "Predictor" } else { "Fitted" },
                };
            }
        }
    }

    ExtractedResiduals {
        points: extract_residuals_tab_points(res, tab, graph, doc),
        x_label: String::from("Fitted Value"),
        y_label: "Residual",
        x_summary_label: "Fitted",
    }
}

fn extract_residual_points(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> ExtractedResiduals {
    let legacy_v1 = matches!(graph.spec.figure_style.profile, FigureStyleProfile::LegacyV1);
    let has_resid_tab =
        |r: &ResultSheet| !matches!(r.analysis.kind, AnalysisKind::BlandAltman(_)) && r.tabs.iter().any(|t| t.kind == ResultTabKind::Residuals);
    let want_custom_axes =
        graph.spec.residual_x_axis == Some(ResidualPlotXAxis::Predictor) || graph.spec.residual_y_kind == Some(ResidualPlotKind::Weighted);
    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, has_resid_tab) {
        let scale = ResidualScale::for_result(res, legacy_v1);
        if !want_custom_axes
            && graph.spec.residual_y_kind.is_none()
            && matches!(scale, ResidualScale::Deviance | ResidualScale::Pearson)
            && let Some(tab) = res.tabs.iter().find(|t| t.kind == ResultTabKind::Residuals)
            && let Some((pts, omitted)) = extract_scaled_residuals_from_tab(res, tab, graph, doc, scale)
        {
            emit_omitted_diagnostic_rows_warning(omitted, warnings);
            return ExtractedResiduals {
                points: pts,
                x_label: String::from("Fitted Value"),
                y_label: scale.y_axis_title(),
                x_summary_label: "Fitted",
            };
        }
        if !want_custom_axes
            && let Some((coords, pts)) = extract_diagnostic_coordinate_points(res, graph, doc, |r| Some((r.predicted?, r.residual?)))
            && !pts.is_empty()
        {
            emit_omitted_diagnostic_rows_warning(coords.omitted_row_count, warnings);
            return ExtractedResiduals { points: pts, x_label: String::from("Fitted Value"), y_label: "Residual", x_summary_label: "Fitted" };
        }
        if let Some(tab) = res.tabs.iter().find(|t| t.kind == ResultTabKind::Residuals) {
            let extracted = extract_residuals_tab_with_labels(res, tab, graph, doc, legacy_v1, warnings);
            if !extracted.points.is_empty() {
                return extracted;
            }
            // Never silently fall back to raw data columns when a matching result sheet owns a Residuals tab (`R38.40`).
            return ExtractedResiduals {
                points: Vec::new(),
                x_label: extracted.x_label,
                y_label: extracted.y_label,
                x_summary_label: extracted.x_summary_label,
            };
        }
    }
    if has_blocked_matching_result(graph, doc, has_resid_tab) {
        return ExtractedResiduals { points: Vec::new(), x_label: String::from("Fitted Value"), y_label: "Residual", x_summary_label: "Fitted" };
    }
    if blocks_raw_fallback_for_linked_result(graph, doc) {
        warn_linked_result_without_diagnostic(graph, doc, "residual", warnings);
        return ExtractedResiduals { points: Vec::new(), x_label: String::from("Fitted Value"), y_label: "Residual", x_summary_label: "Fitted" };
    }

    let Some(ds) = resolve_source_data_sheet_checked(graph, doc, warnings) else {
        return ExtractedResiduals { points: Vec::new(), x_label: String::from("Fitted Value"), y_label: "Residual", x_summary_label: "Fitted" };
    };
    let ds_idx = super::resolve_diagnostic_dataset_index(graph, doc, None);
    let pairs_with_sources: Vec<(f64, f64, SourceCellId, String)> = match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let pairs = active_xy_pairs_with_sources(&ds.id, xy, ds_idx);
            if !pairs.is_empty() && xy.y_subcolumn_mode.is_pre_summarized() {
                warn_pre_summarized_summary_only(warnings);
            }
            pairs
        }
        TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 2 => {
            let xi = graph.spec.multivariate.as_ref().map_or(0, |m| m.x_column);
            let yi = graph.spec.multivariate.as_ref().map_or(1, |m| m.y_column);
            let (raw, y_lbl) = active_mv_xy_pairs_with_sources(&ds.id, mv, xi, yi, "Residual");
            if y_lbl.to_ascii_lowercase().contains("resid") {
                return ExtractedResiduals {
                    points: raw.into_iter().map(|(x, y, source, series_label)| DiagPoint { x, y, label: None, source, series_label }).collect(),
                    x_label: String::from("Fitted Value"),
                    y_label: "Residual",
                    x_summary_label: "Fitted",
                };
            }
            raw
        }
        TableArchetype::Column(_) | TableArchetype::Grouped(_) => {
            let (val_sources, lbl) = collect_ds_active_values_with_sources(ds, ds_idx);
            if !val_sources.is_empty() && is_ds_pre_summarized(ds) {
                warn_pre_summarized_summary_only(warnings);
            }
            let mean = if val_sources.is_empty() { 0.0 } else { val_sources.iter().map(|(v, _)| *v).sum::<f64>() / (val_sources.len() as f64) };
            return ExtractedResiduals {
                points: val_sources
                    .into_iter()
                    .enumerate()
                    .map(|(i, (v, source))| DiagPoint { x: (i + 1) as f64, y: v - mean, label: None, source, series_label: lbl.clone() })
                    .collect(),
                x_label: String::from("Fitted Value"),
                y_label: "Residual",
                x_summary_label: "Fitted",
            };
        }
        _ => Vec::new(),
    };
    ExtractedResiduals {
        points: ols_diag_points(pairs_with_sources, |_, fitted, resid, _| (fitted, resid)),
        x_label: String::from("Fitted Value"),
        y_label: "Residual",
        x_summary_label: "Fitted",
    }
}

// 2g / 2h. Normal & Lognormal Q-Q Plot Shared Rendering + Extraction

struct QqPlotConfig {
    empty_code: &'static str,
    empty_msg: &'static str,
    default_x_title: &'static str,
    default_y_title: &'static str,
    force_identity_line: bool,
    fallback_identity_line: bool,
    x_summary_label: &'static str,
    y_summary_label: &'static str,
}

fn compile_qq_plot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    mut pts: Vec<DiagPoint>,
    cfg: &QqPlotConfig,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    pts.retain(|pt| pt.x.is_finite() && pt.y.is_finite());
    if pts.len() < 3 {
        return emit_empty_diagnostic(scene, cfg.empty_code, cfg.empty_msg);
    }

    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y)));
    let ((x_min, x_max), (y_min, y_max)) = diag_points_xy_extents(&pts);
    let x_pad = proportional_axis_pad(&graph.spec, x_min, x_max, 0.1);
    let y_pad = proportional_axis_pad(&graph.spec, y_min, y_max, 0.1);
    let frame_graph = apply_default_axis_titles(graph, cfg.default_x_title, cfg.default_y_title, true);

    let (x_axis, y_axis) = layout_diag_xy_frame(
        scene,
        &frame_graph,
        doc,
        (x_min - x_pad, x_max + x_pad),
        (y_min - y_pad, y_max + y_pad),
        PlotMarginConfig::default(),
        typography,
    );

    let mut xs: Vec<f64> = pts.iter().map(|p| p.x).collect();
    let mut ys: Vec<f64> = pts.iter().map(|p| p.y).collect();
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);
    let ref_line = if cfg.force_identity_line {
        Some((1.0, 0.0))
    } else {
        match (quartiles_hinge(&xs), quartiles_hinge(&ys)) {
            (Some((qx1, _, qx3)), Some((qy1, _, qy3))) if (qx3 - qx1).abs() > 1e-12 => {
                let slope = (qy3 - qy1) / (qx3 - qx1);
                Some((slope, qy1 - slope * qx1))
            }
            _ if cfg.fallback_identity_line => Some((1.0, 0.0)),
            _ => None,
        }
    };
    if let Some((slope, intercept)) = ref_line {
        emit_segmented_linear_ref_line(
            scene,
            &x_axis,
            &y_axis,
            slope,
            intercept,
            solid_stroke(Rgba8::rgb(120, 128, 138), 1.1, LineDashStyle::Dashed),
        );
    }

    emit_diag_scatter_points(
        scene,
        &graph.spec,
        &pts,
        &x_axis,
        &y_axis,
        &DiagScatterStyle {
            base_marker: diag_circle_marker(&graph.spec, graph.spec.palette.color_at(0), 4.8, 0.5),
            x_summary_label: cfg.x_summary_label,
            y_summary_label: cfg.y_summary_label,
        },
    );
    Ok(())
}

pub(in crate::multivariate_layout) fn compile_normal_qq_plot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let (pts, is_residual, force_identity_line, scale) = extract_qq_points(graph, doc, &mut scene.warnings);
    compile_qq_plot(
        graph,
        doc,
        scene,
        pts,
        &QqPlotConfig {
            empty_code: "insufficient_qq_sample",
            empty_msg: if is_residual {
                "at least 3 finite residuals required for residual Normal Q-Q plot"
            } else {
                "at least 3 finite observations required for Normal Q-Q plot"
            },
            default_x_title: "Theoretical Normal Quantiles",
            default_y_title: if is_residual { scale.qq_y_axis_title() } else { "Sample Quantiles" },
            force_identity_line,
            fallback_identity_line: false,
            x_summary_label: "Theoretical",
            y_summary_label: if is_residual { scale.y_axis_title() } else { "Sample" },
        },
        typography,
    )
}

/// Compile [`curvebook_doc::DiagnosticPlotKind::LognormalQqPlot`] using the `lognormal-qq`
/// (or lognormal columns of `normal-qq`) coordinate tab from `curvebook-stats`, falling back to
/// Blom (1958) quantiles on strictly positive observations (`ln(Y)`).
///
/// Reference: Blom, G. (1958). *Statistical Estimates and Transformed Beta-Variables*. Wiley.
pub(in crate::multivariate_layout) fn compile_lognormal_qq_plot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let pts = extract_lognormal_qq_points(graph, doc, &mut scene.warnings);
    compile_qq_plot(
        graph,
        doc,
        scene,
        pts,
        &QqPlotConfig {
            empty_code: "insufficient_lognormal_qq_sample",
            empty_msg: "at least 3 finite strictly positive observations required for Lognormal Q-Q plot",
            default_x_title: "Theoretical Lognormal Quantiles (ln)",
            default_y_title: "Sample Quantiles ln(Y)",
            force_identity_line: false,
            fallback_identity_line: true,
            x_summary_label: "Expected ln",
            y_summary_label: "Observed ln",
        },
        typography,
    )
}

struct QqTabSourceCtx {
    ds_col: Option<usize>,
    target_label: Option<String>,
    ds_col_idx: usize,
    sorted_ds_vals: Vec<(f64, SourceCellId)>,
    series_label: String,
    fallback_sheet_id: SheetId,
}

fn prepare_qq_tab_source_ctx(
    res: &ResultSheet,
    tab: &ResultTab,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    positive_only: bool,
    fallback_sheet_id: SheetId,
) -> QqTabSourceCtx {
    let ds_idx = super::resolve_diagnostic_dataset_index(graph, doc, Some(res));
    let ds_col = find_dataset_col(&tab.column_headers);
    let target_label = selected_dataset_label_in_tab(res, tab, ds_col, graph, doc);
    let ds_opt = resolve_analysis_source_data_sheet(res, graph, doc);
    let ds_col_idx = match ds_opt.map(|d| &d.archetype) {
        Some(TableArchetype::MultipleVariables(_)) => graph.spec.multivariate.as_ref().map_or(ds_idx, |m| m.x_column),
        _ => ds_idx,
    };
    let (mut vals, ds_label) = ds_opt.map_or_else(|| (Vec::new(), String::new()), |ds| collect_ds_active_values_with_sources(ds, ds_col_idx));
    if positive_only {
        vals.retain(|(v, _)| v.is_finite() && *v > 0.0);
    }
    vals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.row.cmp(&b.1.row)).then_with(|| a.1.subcol.cmp(&b.1.subcol)));
    let series_label = if ds_label.is_empty() { target_label.clone().unwrap_or_else(|| graph.spec.title.clone()) } else { ds_label };
    QqTabSourceCtx { ds_col, target_label, ds_col_idx, sorted_ds_vals: vals, series_label, fallback_sheet_id }
}

fn extract_qq_pairs_from_tab(
    tab: &ResultTab,
    ec: usize,
    oc: usize,
    ctx: &QqTabSourceCtx,
    transform_ds: impl Fn(f64) -> f64,
) -> Option<Vec<DiagPoint>> {
    let pairs: Vec<(usize, f64, f64)> = tab
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            if !tab_row_matches_dataset(row, ctx.ds_col, ctx.target_label.as_deref()) {
                return None;
            }
            Some((i, result_cell_num(row.get(ec)?)?, result_cell_num(row.get(oc)?)?))
        })
        .collect();
    if pairs.len() < 3 {
        return None;
    }
    let can_zip_sorted = ctx.sorted_ds_vals.len() == pairs.len()
        && ctx.sorted_ds_vals.iter().zip(pairs.iter()).all(|((dv, _), (_, _, obs))| {
            let expected_obs = transform_ds(*dv);
            (expected_obs - obs).abs() <= 1e-6 * expected_obs.abs().max(1.0)
        });
    let pts = pairs
        .into_iter()
        .enumerate()
        .map(|(k, (tab_i, exp, obs))| {
            let source = if can_zip_sorted && let Some((_, src)) = ctx.sorted_ds_vals.get(k) {
                src.clone()
            } else {
                SourceCellId { sheet_id: ctx.fallback_sheet_id.clone(), row: tab_i, col: ctx.ds_col_idx, subcol: 0 }
            };
            DiagPoint { x: exp, y: obs, label: None, source, series_label: ctx.series_label.clone() }
        })
        .collect();
    Some(pts)
}

fn extract_raw_qq_tagged_values(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Vec<(f64, SourceCellId, String)> {
    let Some(ds) = resolve_source_data_sheet_checked(graph, doc, warnings) else {
        return Vec::new();
    };
    let ds_idx = super::resolve_diagnostic_dataset_index(graph, doc, None);
    let target_col = match &ds.archetype {
        TableArchetype::MultipleVariables(_) => graph.spec.multivariate.as_ref().map_or(ds_idx, |m| m.x_column),
        _ => ds_idx,
    };
    let (val_sources, label) = collect_ds_active_values_with_sources(ds, target_col);
    if !val_sources.is_empty() && is_ds_pre_summarized(ds) {
        warn_pre_summarized_summary_only(warnings);
    }
    let series_label = if label.is_empty() { graph.spec.title.clone() } else { label };
    val_sources.into_iter().map(|(v, src)| (v, src, series_label.clone())).collect()
}

/// Sorted values paired with Blom normal scores for a normal Q-Q plot.
///
/// The `i`-th smallest of `n` values (1-based) is plotted against `Phi^{-1}((i - 3/8) / (n + 1/4))`,
/// the plotting positions of Blom, G. (1958), *Statistical Estimates and Transformed Beta-Variables*,
/// Wiley — the same positions the nonlinear-fit residual tab uses
/// (`curvebook_fit` `append_nonlinear_residuals_tab`), so raw and result-sourced Q-Q plots agree.
fn values_to_qq_diag_points(mut vals: Vec<(f64, SourceCellId, String)>) -> Vec<DiagPoint> {
    vals.retain(|(v, _, _)| v.is_finite());
    vals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.row.cmp(&b.1.row)).then_with(|| a.1.subcol.cmp(&b.1.subcol)));
    let n = vals.len();
    if n < 3 {
        return Vec::new();
    }
    vals.into_iter()
        .enumerate()
        .filter_map(|(i, (y, source, series_label))| {
            // 0-based rank i: (i + 1 - 3/8) / (n + 1/4) = (i + 0.625) / (n + 0.25).
            let p = ((i as f64) + 0.625) / ((n as f64) + 0.25);
            let z = norm_ppf(p).ok()?;
            Some(DiagPoint { x: z, y, label: None, source, series_label })
        })
        .collect()
}

fn extract_qq_points(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> (Vec<DiagPoint>, bool, bool, ResidualScale) {
    let legacy_v1 = matches!(graph.spec.figure_style.profile, FigureStyleProfile::LegacyV1);
    // 1. Prefer explicit ResultTabKind::NormalQq (excluding BlandAltman), prioritizing `normal-qq` over `lognormal-qq`.
    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, |r| {
        !matches!(r.analysis.kind, AnalysisKind::BlandAltman(_)) && r.tabs.iter().any(|t| t.kind == ResultTabKind::NormalQq)
    }) && let Some(tab) = res
        .tabs
        .iter()
        .find(|t| t.id == "normal-qq")
        .or_else(|| res.tabs.iter().find(|t| t.kind == ResultTabKind::NormalQq && t.id != "lognormal-qq"))
        .or_else(|| res.tabs.iter().find(|t| t.kind == ResultTabKind::NormalQq))
    {
        let fallback_sheet_id = res.analysis.source_sheet_id.clone().unwrap_or_else(|| graph.spec.primary_source_sheet_id.clone());
        let ctx = prepare_qq_tab_source_ctx(res, tab, graph, doc, false, fallback_sheet_id);
        let exp_col = find_header_col(&tab.column_headers, |h| {
            (h.contains("expected") || h.contains("theoretical") || h.contains("normal q")) && !h.contains("lognormal")
        })
        .or_else(|| find_header_col(&tab.column_headers, |h| h.contains("expected") || h.contains("theoretical")));
        let obs_col = find_header_col(&tab.column_headers, |h| {
            (h.contains("observed") || h.contains("sample") || h.contains("residual")) && !h.contains("lognormal")
        })
        .or_else(|| find_header_col(&tab.column_headers, |h| h.contains("observed") || h.contains("sample") || h.contains("residual")));

        let (xc, yc) = match (exp_col, obs_col) {
            (Some(e), Some(o)) => (Some(e), Some(o)),
            _ => {
                let mut num_cols = Vec::new();
                for (ci, h) in tab.column_headers.iter().enumerate() {
                    let hl = h.to_ascii_lowercase();
                    if ctx.ds_col == Some(ci) || hl.contains("order") || hl == "index" {
                        continue;
                    }
                    if tab.rows.first().and_then(|r| r.get(ci)).and_then(result_cell_num).is_some() {
                        num_cols.push(ci);
                    }
                }
                if num_cols.is_empty()
                    && let Some(first_row) = tab.rows.first()
                {
                    for (ci, cell) in first_row.iter().enumerate() {
                        if result_cell_num(cell).is_some() {
                            num_cols.push(ci);
                        }
                    }
                }
                match num_cols.as_slice() {
                    [a, b, ..] => (Some(*a), Some(*b)),
                    [a] => (None, Some(*a)),
                    [] => (None, None),
                }
            }
        };

        let is_descriptive = matches!(res.analysis.kind, AnalysisKind::DescriptiveStats(_));
        let is_resid_tab =
            !is_descriptive && obs_col.and_then(|c| tab.column_headers.get(c)).is_some_and(|h| h.to_ascii_lowercase().contains("resid"));
        if !is_descriptive && let (Some(ec), Some(oc)) = (xc, yc) {
            if let Some(pts) = extract_qq_pairs_from_tab(tab, ec, oc, &ctx, |v| v) {
                let force_identity = is_resid_tab
                    && res.residual_definition.as_ref().and_then(|d| d.qq_reference_line.or_else(|| d.kind.default_qq_reference_line(pts.len())))
                        == Some(curvebook_doc::QqReferenceLineMode::IdentityLine);
                return (pts, is_resid_tab, force_identity, ResidualScale::Raw);
            }
        } else if let Some(oc) = yc {
            let vals: Vec<(usize, f64)> = tab
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, row)| {
                    if !tab_row_matches_dataset(row, ctx.ds_col, ctx.target_label.as_deref()) {
                        return None;
                    }
                    Some((i, result_cell_num(row.get(oc)?)?))
                })
                .collect();
            if vals.len() >= 3 {
                let mut tab_sorted: Vec<(usize, f64)> = vals.clone();
                tab_sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
                let can_zip = ctx.sorted_ds_vals.len() == tab_sorted.len()
                    && ctx.sorted_ds_vals.iter().zip(tab_sorted.iter()).all(|((dv, _), (_, ov))| (dv - ov).abs() <= 1e-6 * dv.abs().max(1.0));
                let inputs: Vec<(f64, SourceCellId, String)> = if can_zip {
                    ctx.sorted_ds_vals.into_iter().map(|(v, src)| (v, src, ctx.series_label.clone())).collect()
                } else {
                    vals.into_iter()
                        .map(|(tab_i, v)| {
                            (
                                v,
                                SourceCellId { sheet_id: ctx.fallback_sheet_id.clone(), row: tab_i, col: ctx.ds_col_idx, subcol: 0 },
                                ctx.series_label.clone(),
                            )
                        })
                        .collect()
                };
                let pts = values_to_qq_diag_points(inputs);
                if pts.len() >= 3 {
                    return (pts, is_resid_tab, false, ResidualScale::Raw);
                }
            }
        }
    }

    // 2. Prefer result-bound DiagnosticCoordinateSet (R39.22, R38.39), then legacy Residuals tab.
    let has_qq_or_resid = |r: &ResultSheet| {
        !matches!(r.analysis.kind, AnalysisKind::BlandAltman(_))
            && r.tabs.iter().any(|t| matches!(t.kind, ResultTabKind::NormalQq | ResultTabKind::Residuals))
    };
    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, |r| {
        !matches!(r.analysis.kind, AnalysisKind::BlandAltman(_)) && r.tabs.iter().any(|t| t.kind == ResultTabKind::Residuals)
    }) {
        let scale = ResidualScale::for_result(res, legacy_v1);
        if scale != ResidualScale::Raw
            && let Some(tab) = res.tabs.iter().find(|t| t.kind == ResultTabKind::Residuals)
            && let Some((scaled_pts, omitted)) = extract_scaled_residuals_from_tab(res, tab, graph, doc, scale)
        {
            let vals: Vec<(f64, SourceCellId, String)> = scaled_pts.into_iter().map(|pt| (pt.y, pt.source, pt.series_label)).collect();
            let pairs = values_to_qq_diag_points(vals);
            if pairs.len() >= 3 {
                emit_omitted_diagnostic_rows_warning(omitted, warnings);
                let force_identity =
                    res.residual_definition.as_ref().and_then(|d| d.qq_reference_line.or_else(|| d.kind.default_qq_reference_line(pairs.len())))
                        == Some(curvebook_doc::QqReferenceLineMode::IdentityLine);
                return (pairs, true, force_identity, scale);
            }
        }
        if let Some((coords, qq_pts)) = extract_diagnostic_coordinate_points(res, graph, doc, |r| Some((r.expected_normal_quantile?, r.residual?))) {
            let force_identity = coords.qq_reference_line == Some(curvebook_doc::QqReferenceLineMode::IdentityLine);
            if qq_pts.len() >= 3 {
                emit_omitted_diagnostic_rows_warning(coords.omitted_row_count, warnings);
                // Re-rank theoretical normal quantiles when filtering to a subset of rows (`SP8.1`).
                let out_pts = if qq_pts.len() < coords.rows.len() {
                    let vals: Vec<(f64, SourceCellId, String)> = qq_pts.into_iter().map(|pt| (pt.y, pt.source, pt.series_label)).collect();
                    values_to_qq_diag_points(vals)
                } else {
                    qq_pts
                };
                return (out_pts, true, force_identity, ResidualScale::Raw);
            }
        }
        if let Some((coords, resid_pts)) = extract_diagnostic_coordinate_points(res, graph, doc, |r| Some((r.predicted?, r.residual?))) {
            let force_identity = coords.qq_reference_line == Some(curvebook_doc::QqReferenceLineMode::IdentityLine);
            let vals: Vec<(f64, SourceCellId, String)> = resid_pts.into_iter().map(|pt| (pt.y, pt.source, pt.series_label)).collect();
            let pairs = values_to_qq_diag_points(vals);
            if pairs.len() >= 3 {
                emit_omitted_diagnostic_rows_warning(coords.omitted_row_count, warnings);
                return (pairs, true, force_identity, ResidualScale::Raw);
            }
        }
        if let Some(tab) = res.tabs.iter().find(|t| t.kind == ResultTabKind::Residuals) {
            let vals: Vec<(f64, SourceCellId, String)> =
                extract_residuals_tab_points(res, tab, graph, doc).into_iter().map(|pt| (pt.y, pt.source, pt.series_label)).collect();
            let pairs = values_to_qq_diag_points(vals);
            if pairs.len() >= 3 {
                return (pairs, true, false, ResidualScale::Raw);
            }
        }
    }
    if has_blocked_matching_result(graph, doc, has_qq_or_resid) {
        return (Vec::new(), true, false, ResidualScale::Raw);
    }
    if blocks_raw_fallback_for_linked_result(graph, doc) {
        warn_linked_result_without_diagnostic(graph, doc, "residual Q-Q", warnings);
        return (Vec::new(), true, false, ResidualScale::Raw);
    }

    // 3. Fallback to raw DataSheet observations (only when graph targets a DataSheet directly).
    (values_to_qq_diag_points(extract_raw_qq_tagged_values(graph, doc, warnings)), false, false, ResidualScale::Raw)
}

fn emit_omitted_diagnostic_rows_warning(omitted_count: usize, warnings: &mut Vec<ChartWarning>) {
    if omitted_count > 0 && !warnings.iter().any(|w| w.code == "diagnostic_rows_omitted") {
        warnings.push(ChartWarning::new(
            "diagnostic_rows_omitted",
            format!("{omitted_count} residual table row(s) had missing or non-finite coordinates and were omitted"),
        ));
    }
}

fn find_lognormal_qq_tab(res: &ResultSheet) -> Option<&ResultTab> {
    if matches!(res.analysis.kind, AnalysisKind::BlandAltman(_)) {
        return None;
    }
    res.tabs.iter().find(|t| t.id == "lognormal-qq").or_else(|| {
        res.tabs.iter().find(|t| {
            t.kind == ResultTabKind::NormalQq
                && t.column_headers.iter().any(|h| {
                    let lo = h.to_ascii_lowercase();
                    lo.contains("lognormal") || lo.contains("ln(")
                })
        })
    })
}

fn values_to_lognormal_qq_diag_points(mut vals: Vec<(f64, SourceCellId, String)>, warnings: &mut Vec<ChartWarning>) -> Vec<DiagPoint> {
    vals.retain(|(v, _, _)| v.is_finite());
    if vals.iter().any(|(v, _, _)| *v <= 0.0) {
        warnings.push(ChartWarning::new(
            "non_positive_lognormal_qq",
            "lognormal Q-Q coordinates require strictly positive observations (values <= 0 found)",
        ));
        return Vec::new();
    }
    vals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.row.cmp(&b.1.row)).then_with(|| a.1.subcol.cmp(&b.1.subcol)));
    if vals.len() < 3 {
        return Vec::new();
    }
    let raw: Vec<f64> = vals.iter().map(|(v, _, _)| *v).collect();
    let Ok(pairs) = curvebook_stats::column::qq_expected_quantiles(&raw, true) else {
        return Vec::new();
    };
    pairs
        .into_iter()
        .zip(vals)
        .map(|((exp_ln, obs_ln), (_, source, series_label))| DiagPoint { x: exp_ln, y: obs_ln, label: None, source, series_label })
        .collect()
}

fn extract_lognormal_qq_points(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Vec<DiagPoint> {
    let has_ln_qq_tab = |r: &ResultSheet| find_lognormal_qq_tab(r).is_some();

    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, has_ln_qq_tab)
        && let Some(tab) = find_lognormal_qq_tab(res)
    {
        let is_explicit_lognormal_tab = tab.id == "lognormal-qq";
        let exp_col = find_header_col(&tab.column_headers, |h| {
            h.contains("lognormal") && (h.contains("expected") || h.contains("theoretical")) && !h.contains("original")
        })
        .or_else(|| find_header_col(&tab.column_headers, |h| h.contains("lognormal") && (h.contains("expected") || h.contains("theoretical"))))
        .or_else(|| find_header_col(&tab.column_headers, |h| h.contains("ln(") && (h.contains("expected") || h.contains("theoretical"))))
        .or_else(|| {
            is_explicit_lognormal_tab.then(|| find_header_col(&tab.column_headers, |h| h.contains("expected") || h.contains("theoretical"))).flatten()
        });

        let obs_col = find_header_col(&tab.column_headers, |h| {
            h.contains("lognormal") && (h.contains("observed") || h.contains("sample") || h.contains("ln("))
        })
        .or_else(|| find_header_col(&tab.column_headers, |h| h.contains("ln(") && !h.contains("expected") && !h.contains("theoretical")))
        .or_else(|| {
            is_explicit_lognormal_tab.then(|| find_header_col(&tab.column_headers, |h| h.contains("observed") || h.contains("sample"))).flatten()
        });

        let fallback_sheet_id = res.analysis.source_sheet_id.clone().unwrap_or_else(|| res.id.clone());
        let ctx = prepare_qq_tab_source_ctx(res, tab, graph, doc, true, fallback_sheet_id);

        if let (Some(ec), Some(oc)) = (exp_col, obs_col) {
            if let Some(pts) = extract_qq_pairs_from_tab(tab, ec, oc, &ctx, f64::ln) {
                return pts;
            }
            // If an explicit lognormal-qq/normal-qq tab existed for this dataset but had no valid
            // lognormal pairs (e.g. non-positive values), do not silently bypass the result sheet.
            return Vec::new();
        }
    }

    if has_blocked_matching_result(graph, doc, has_ln_qq_tab) {
        return Vec::new();
    }
    if blocks_raw_fallback_for_linked_result(graph, doc) {
        warn_linked_result_without_diagnostic(graph, doc, "lognormal Q-Q", warnings);
        return Vec::new();
    }

    // Fallback to raw DataSheet observations.
    values_to_lognormal_qq_diag_points(extract_raw_qq_tagged_values(graph, doc, warnings), warnings)
}

#[cfg(test)]
mod tests {
    use curvebook_testkit::oracle::CaseFile;

    use super::values_to_qq_diag_points;
    use crate::scene::SourceCellId;

    #[test]
    fn qq_points_use_blom_positions() {
        let oracles = CaseFile::from_json_str(
            "crates/chart/tests/oracles/chart_diagnostics.json",
            include_str!("../../../tests/oracles/chart_diagnostics.json"),
        )
        .expect("load legacy chart oracles");
        let case = oracles.case("qq_points_use_blom_positions").expect("qq case");
        let raw_vals = case.input_f64_vec(&oracles.file, "values").expect("values");
        let vals: Vec<(f64, SourceCellId, String)> = raw_vals
            .into_iter()
            .enumerate()
            .map(|(row, v)| (v, SourceCellId { sheet_id: curvebook_doc::SheetId::new("qq"), row, col: 0, subcol: 0 }, String::from("S")))
            .collect();
        let pts = values_to_qq_diag_points(vals);
        assert_eq!(pts.len(), 5);
        let xs: Vec<f64> = pts.iter().map(|pt| pt.x).collect();
        let ys: Vec<f64> = pts.iter().map(|pt| pt.y).collect();
        oracles.assert_case("qq_points_use_blom_positions", &[("blom_quantiles", xs.into()), ("sorted_values", ys.into())]);
    }
}
