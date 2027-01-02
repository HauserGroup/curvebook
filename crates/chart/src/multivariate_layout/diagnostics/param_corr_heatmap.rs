//! Symmetric `p x p` diverging parameter correlation heatmap (`[-1, 1]`) for Linear/Logistic/Poisson
//! GLMs (`glm-*-correlation`), Cox PH (`cox-covariance`), nonlinear covariance, and correlation/PCA matrices.

use curvebook_doc::{
    AnalysisKind, CorrelationMethod, GraphSheet, MultivariateSpec, ProjectDocument, ResultCell, ResultSheet, ResultTab, ResultTabKind,
    TableArchetype, VariableRole,
};
use curvebook_math::{SafeClamp, varies_only_by_rounding};
use curvebook_palette::{ColorRamp, ColormapId};
use curvebook_stats::multivariate::correlation_matrix;

use super::heatmap_grid::{
    HeatmapCellTextStyle, HeatmapColorbarSpec, HeatmapGridSpec, cap_matrix_dimensions, draw_heatmap_border_and_colorbar,
    draw_heatmap_tiles_and_labels, measure_heatmap_labels, resolve_heatmap_color_spec, slant_for_colliding_names,
};
use super::scatter_common::emit_empty_diagnostic;
use super::{find_matching_result_where_checked, has_blocked_matching_result, resolve_source_data_sheet_checked};
use crate::scene::{ChartError, ChartScene, ChartWarning};
use crate::survival_cat::{PlotMarginConfig, update_plot_rect_for_labels};

/// Maximum cells for automatic numeric value annotations inside correlation matrix tiles.
const MAX_PARAM_CORR_ANNOTATED_CELLS: usize = 625;

const DIRECT_CORR_TAB_IDS: &[&str] =
    &["glm-linear-correlation", "glm-logistic-correlation", "glm-poisson-correlation", "glm-negbin-correlation", "cox-covariance", "corr-matrix-r"];

struct ParamCorrMatrix {
    row_labels: Vec<String>,
    col_labels: Vec<String>,
    values: Vec<Vec<Option<f64>>>,
    colorbar_title: &'static str,
}

fn correlation_colorbar_title(res: &ResultSheet) -> &'static str {
    if let AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { method, spearman_rank }) = &res.analysis.kind {
        let eff = method.unwrap_or(if *spearman_rank { CorrelationMethod::Spearman } else { CorrelationMethod::Pearson });
        match eff {
            CorrelationMethod::Pearson => "r",
            CorrelationMethod::Spearman => "\u{03C1}",
            CorrelationMethod::KendallTauB => "\u{03C4}-b",
        }
    } else {
        "r"
    }
}

fn find_param_corr_tab(res: &ResultSheet) -> Option<&ResultTab> {
    res.tabs
        .iter()
        .find(|t| DIRECT_CORR_TAB_IDS.contains(&t.id.as_str()))
        .or_else(|| {
            res.tabs.iter().find(|t| {
                let id_l = t.id.to_ascii_lowercase();
                let title_l = t.title.to_ascii_lowercase();
                (id_l.contains("correlation") || title_l.contains("correlation"))
                    && matches!(t.kind, ResultTabKind::CovarianceMatrix | ResultTabKind::MainSummary)
            })
        })
        .or_else(|| res.tabs.iter().find(|t| t.id == "pca-cov-corr-matrix"))
        .or_else(|| {
            res.tabs.iter().find(|t| {
                t.kind == ResultTabKind::CovarianceMatrix && !matches!(t.id.as_str(), "clustering-distance-matrix" | "cophenetic-distance-matrix")
            })
        })
        .or_else(|| {
            matches!(res.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { .. }))
                .then(|| res.tabs.iter().find(|t| t.kind == ResultTabKind::MainSummary))
                .flatten()
        })
}

fn is_param_corr_result(res: &ResultSheet) -> bool {
    find_param_corr_tab(res).is_some()
}

fn clamp_corr_matrix(raw: Vec<Vec<Option<f64>>>) -> Vec<Vec<Option<f64>>> {
    raw.into_iter().map(|row| row.into_iter().map(|v| v.map(|x| x.clamp_or_lo(-1.0, 1.0))).collect()).collect()
}

/// Convert a square covariance matrix into a correlation matrix (`[-1, 1]`) when entries are not
/// already normalized correlations.
fn normalize_matrix_to_correlation(raw: Vec<Vec<Option<f64>>>, already_correlation: bool) -> Vec<Vec<Option<f64>>> {
    let n = raw.len();
    if n == 0 {
        return raw;
    }
    let is_square = raw.iter().all(|row| row.len() == n);
    if !is_square {
        return clamp_corr_matrix(raw);
    }
    let diag_looks_unit = raw.iter().enumerate().all(|(i, row)| row.get(i).copied().flatten().is_none_or(|d| (d - 1.0).abs() <= 1e-4));
    let all_in_unit = raw.iter().flatten().flatten().all(|&v| v.abs() <= 1.0 + 1e-4);
    if already_correlation || (diag_looks_unit && all_in_unit) {
        return clamp_corr_matrix(raw);
    }

    let mut out = vec![vec![None; n]; n];
    for (i, (raw_row, out_row)) in raw.iter().zip(out.iter_mut()).enumerate() {
        let Some(vii) = raw_row.get(i).copied().flatten().filter(|v| v.is_finite() && *v > 0.0) else {
            continue;
        };
        let si = vii.sqrt();
        for (j, (raw_cell, out_cell)) in raw_row.iter().zip(out_row.iter_mut()).enumerate() {
            if i == j {
                *out_cell = Some(1.0);
                continue;
            }
            let Some(vjj) = raw.get(j).and_then(|r| r.get(j)).copied().flatten().filter(|v| v.is_finite() && *v > 0.0) else {
                continue;
            };
            if let Some(cij) = raw_cell.filter(|v| v.is_finite()) {
                let r = cij / (si * vjj.sqrt());
                if r.is_finite() {
                    *out_cell = Some(r.clamp_or_lo(-1.0, 1.0));
                }
            }
        }
    }
    out
}

fn format_corr_tile_value(val: f64) -> String {
    format!("{val:.2}")
}

/// Compile [`curvebook_doc::DiagnosticPlotKind::ParameterCorrelationHeatmap`].
pub(in crate::multivariate_layout) fn compile_parameter_correlation_heatmap(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let Some(mat) = extract_param_corr_matrix(graph, doc, &mut scene.warnings) else {
        return emit_empty_diagnostic(scene, "empty_correlation_heatmap", "no parameter correlation or covariance matrix available");
    };

    let n_rows = mat.values.len();
    let n_cols = mat.col_labels.len();
    if n_rows == 0 || n_cols == 0 || !mat.values.iter().flatten().any(|v| v.is_some_and(f64::is_finite)) {
        return emit_empty_diagnostic(scene, "empty_correlation_heatmap", "no finite numeric entries available for correlation heatmap");
    }

    let color_spec = resolve_heatmap_color_spec(
        graph,
        |_| (-1.0, 1.0),
        || (ColorRamp::Named { id: ColormapId::DivergingBlueRed, reversed: false }, -1.0, 1.0),
        &mut scene.warnings,
    );

    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let mut lbl_spec = graph.spec.heatmap_labels;
    let page_rect = scene.plot_rect_pt;
    let (label_metrics, grid) = loop {
        let label_metrics = measure_heatmap_labels(
            &super::heatmap_grid::HeatmapLabelInputs {
                spec: lbl_spec,
                row_labels: &mat.row_labels,
                col_labels: &mat.col_labels,
                n_rows,
                n_cols,
                horiz_h: 16.0,
                min_rot_h: 18.0,
            },
            typography,
        );
        let extra_left_raw = label_metrics.max_row_lbl_w.max(label_metrics.col0_left_overhang_pt) + 8.0;
        let _ = update_plot_rect_for_labels(
            scene,
            &graph.spec,
            &[],
            PlotMarginConfig {
                extra_bottom_pt: (label_metrics.col_lbl_proj_h - 6.0).max(16.0).min(scene.height_pt * 0.35),
                extra_left_pt: crate::clamp_f64_safe(extra_left_raw, 14.0, 110.0),
                has_colorbar: true,
                suppress_y_axis_labels: true,
                ..PlotMarginConfig::default()
            },
            typography,
        );

        let grid = scene.plot_rect_pt;
        // Names that do not fit side by side are slanted, as on any other graph.
        let slant = slant_for_colliding_names(lbl_spec, &label_metrics.resolved_col_labels, grid.width / (n_cols as f64), typography);
        match slant.filter(|_| !legacy_v1) {
            Some(angle) => lbl_spec.column_angle = angle,
            None => break (label_metrics, grid),
        }
        scene.plot_rect_pt = page_rect;
    };
    let row_order: Vec<usize> = (0..n_rows).collect();
    let col_order: Vec<usize> = (0..n_cols).collect();
    let total_cells = n_rows.saturating_mul(n_cols);
    let _ = draw_heatmap_tiles_and_labels(
        scene,
        &HeatmapGridSpec {
            grid,
            row_label_x: grid.x - 5.0,
            values: &mat.values,
            row_labels: &mat.row_labels,
            resolved_col_labels: &label_metrics.resolved_col_labels,
            row_order: &row_order,
            col_order: &col_order,
            color: &color_spec,
            lbl_spec,
            keep_all_names: legacy_v1,
            max_gap_frac: 0.35,
            cell_border_alpha: 180,
            cell_text: HeatmapCellTextStyle {
                enabled: total_cells <= MAX_PARAM_CORR_ANNOTATED_CELLS,
                min_tile_size: Some((16.0, 9.0)),
                font_scale: 0.30,
                format_val: format_corr_tile_value,
            },
        },
        typography,
    );

    let style = crate::resolve_figure_style(doc, &graph.spec);
    draw_heatmap_border_and_colorbar(
        scene,
        grid,
        &HeatmapColorbarSpec { color: &color_spec, title: mat.colorbar_title, y_inset_pt: 8.0, height_inset_pt: 12.0 },
        &style,
    );
    Ok(())
}

fn extract_tab_matrix(tab: &ResultTab, colorbar_title: &'static str, warnings: &mut Vec<ChartWarning>) -> ParamCorrMatrix {
    let (n_rows, n_cols, _, _) = cap_matrix_dimensions(tab.rows.len(), tab.column_headers.len(), warnings);
    let mut raw = Vec::with_capacity(n_rows);
    for row in tab.rows.iter().take(n_rows) {
        let mut vals = Vec::with_capacity(n_cols);
        for c in 0..n_cols {
            let v = row.get(c).and_then(ResultCell::as_f64).filter(|v| v.is_finite());
            vals.push(v);
        }
        raw.push(vals);
    }
    let already_corr = DIRECT_CORR_TAB_IDS.contains(&tab.id.as_str())
        || tab.id.to_ascii_lowercase().contains("correlation")
        || tab.title.to_ascii_lowercase().contains("correlation");
    let values = normalize_matrix_to_correlation(raw, already_corr);
    let row_labels: Vec<String> =
        (0..n_rows).map(|i| tab.row_labels.get(i).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("P{}", i + 1))).collect();
    let col_labels: Vec<String> =
        (0..n_cols).map(|i| tab.column_headers.get(i).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("P{}", i + 1))).collect();
    ParamCorrMatrix { row_labels, col_labels, values, colorbar_title }
}

fn corr_matrix_from_columns(labels: &[String], opt_cols: &[Vec<Option<f64>>]) -> Option<ParamCorrMatrix> {
    let refs: Vec<(&str, &[Option<f64>])> = labels.iter().zip(opt_cols.iter()).map(|(l, v)| (l.as_str(), v.as_slice())).collect();
    let corr = correlation_matrix(&refs, false).ok()?;
    let values = corr.r_matrix.into_iter().map(|row| row.into_iter().map(|v| v.is_finite().then(|| v.clamp_or_lo(-1.0, 1.0))).collect()).collect();
    Some(ParamCorrMatrix { row_labels: corr.labels.clone(), col_labels: corr.labels, values, colorbar_title: "r" })
}

fn single_column_corr_matrix(label: &str, vals: &[f64]) -> Option<ParamCorrMatrix> {
    if vals.len() < 2 || varies_only_by_rounding(vals) {
        return None;
    }
    Some(ParamCorrMatrix {
        row_labels: vec![label.to_owned()],
        col_labels: vec![label.to_owned()],
        values: vec![vec![Some(1.0)]],
        colorbar_title: "r",
    })
}

fn extract_param_corr_matrix(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<ParamCorrMatrix> {
    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, is_param_corr_result)
        && let Some(tab) = find_param_corr_tab(res)
    {
        return Some(extract_tab_matrix(tab, correlation_colorbar_title(res), warnings));
    }
    if has_blocked_matching_result(graph, doc, is_param_corr_result) {
        return None;
    }

    let ds = resolve_source_data_sheet_checked(graph, doc, warnings)?;
    match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let num_cols: Vec<(usize, String)> = mv
                .variables
                .iter()
                .enumerate()
                .filter(|(_, v)| matches!(v.role, VariableRole::Continuous | VariableRole::Calculated))
                .map(|(i, v)| (i, v.title.clone()))
                .collect();
            if num_cols.is_empty() {
                return None;
            }
            // Direct square correlation matrix table (including 1x1).
            if mv.row_count() == num_cols.len() {
                let raw: Vec<Vec<Option<f64>>> = (0..mv.row_count())
                    .map(|r| {
                        num_cols
                            .iter()
                            .map(|(ci, _)| {
                                mv.variables.get(*ci).and_then(|v| v.cells.get(r)).and_then(|c| c.active_number()).filter(|x| x.is_finite())
                            })
                            .collect()
                    })
                    .collect();
                let all_in_unit = raw.iter().flatten().flatten().all(|&v| v.abs() <= 1.0 + 1e-4);
                let has_diag_one = raw.iter().enumerate().any(|(i, row)| row.get(i).copied().flatten().is_some_and(|v| (v - 1.0).abs() <= 1e-4));
                let diag_ones =
                    has_diag_one && raw.iter().enumerate().all(|(i, row)| row.get(i).copied().flatten().is_none_or(|v| (v - 1.0).abs() <= 1e-4));
                if all_in_unit && diag_ones {
                    let col_labels: Vec<String> = num_cols.iter().map(|(_, t)| t.clone()).collect();
                    let row_labels: Vec<String> = col_labels
                        .iter()
                        .enumerate()
                        .take(raw.len())
                        .map(|(r, col_lbl)| mv.row_titles.get(r).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| col_lbl.clone()))
                        .collect();
                    return Some(ParamCorrMatrix { row_labels, col_labels, values: normalize_matrix_to_correlation(raw, true), colorbar_title: "r" });
                }
            }
            if let [(ci, only_lbl)] = num_cols.as_slice() {
                let vals: Vec<f64> = mv
                    .variables
                    .get(*ci)
                    .map(|v| v.cells.iter().filter_map(|c| c.active_number().filter(|x| x.is_finite())).collect())
                    .unwrap_or_default();
                return single_column_corr_matrix(only_lbl, &vals);
            }
            let labels: Vec<String> = num_cols.iter().map(|(_, t)| t.clone()).collect();
            let opt_cols: Vec<Vec<Option<f64>>> = num_cols
                .iter()
                .map(|(ci, _)| {
                    mv.variables.get(*ci).map(|v| v.cells.iter().map(|c| c.active_number().filter(|x| x.is_finite())).collect()).unwrap_or_default()
                })
                .collect();
            corr_matrix_from_columns(&labels, &opt_cols)
        }
        TableArchetype::Column(col) => {
            if col.data_sets.is_empty() {
                return None;
            }
            if let [only_ds] = col.data_sets.as_slice() {
                let vals: Vec<f64> =
                    only_ds.cells.iter().filter_map(|s| s.first().and_then(|c| c.active_number()).filter(|v| v.is_finite())).collect();
                return single_column_corr_matrix(&only_ds.title, &vals);
            }
            let labels: Vec<String> = col.data_sets.iter().map(|d| d.title.clone()).collect();
            let opt_cols: Vec<Vec<Option<f64>>> = col
                .data_sets
                .iter()
                .map(|d| d.cells.iter().map(|s| s.first().and_then(|c| c.active_number()).filter(|v| v.is_finite())).collect())
                .collect();
            corr_matrix_from_columns(&labels, &opt_cols)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        Cell, ColumnDesignHint, ColumnTable, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, MultipleVariablesTable, ProjectDocument, SheetId,
        TableArchetype,
    };

    use crate::{ScenePrimitive, compile_graph};

    fn compile_corr_scene(ds: DataSheet) -> crate::ChartScene {
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-corr-test"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ParameterCorrelationHeatmap);
        gs.spec.multivariate = None;
        compile_graph(&gs, &doc).expect("compile")
    }

    #[test]
    fn single_column_degenerate_data_emits_empty_warning_instead_of_r_one() {
        for (tag, vals) in [("n1", &[5.0][..]), ("const", &[5.0, 5.0, 5.0, 5.0][..]), ("ulp_const", &[0.3, 0.1 + 0.2, 0.3, 0.3][..])] {
            // Column table
            let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, vals.len()).expect("col");
            col.data_sets[0].title = "OnlyCol".into();
            for (r, &v) in vals.iter().enumerate() {
                col.data_sets[0].cells[r][0] = Cell::number(v);
            }
            let sc_col = compile_corr_scene(DataSheet::new(SheetId::new(format!("col-{tag}")), "Col", TableArchetype::Column(col)).expect("ds"));
            assert!(
                sc_col.warnings.iter().any(|w| w.code == "empty_correlation_heatmap"),
                "Column {tag} must emit empty_correlation_heatmap, got {:?}",
                sc_col.warnings
            );
            assert!(
                !sc_col.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "1.00")),
                "Column {tag} must not fabricate r = 1.00"
            );

            // MultipleVariables table
            let mut mv = MultipleVariablesTable::new(1, vals.len()).expect("mv");
            mv.variables[0].title = "OnlyVar".into();
            for (r, &v) in vals.iter().enumerate() {
                mv.variables[0].cells[r] = Cell::number(v);
            }
            let sc_mv =
                compile_corr_scene(DataSheet::new(SheetId::new(format!("mv-{tag}")), "MV", TableArchetype::MultipleVariables(mv)).expect("ds"));
            assert!(
                sc_mv.warnings.iter().any(|w| w.code == "empty_correlation_heatmap"),
                "MV {tag} must emit empty_correlation_heatmap, got {:?}",
                sc_mv.warnings
            );
            assert!(
                !sc_mv.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "1.00")),
                "MV {tag} must not fabricate r = 1.00"
            );
        }

        // Varying 1-column data still has well-defined self-correlation r = 1.00.
        let mut col_ok = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).expect("col");
        col_ok.data_sets[0].title = "Varying".into();
        for (r, v) in [1.0, 2.0, 3.0].into_iter().enumerate() {
            col_ok.data_sets[0].cells[r][0] = Cell::number(v);
        }
        let sc_ok = compile_corr_scene(DataSheet::new(SheetId::new("col-var"), "ColVar", TableArchetype::Column(col_ok)).expect("ds"));
        assert!(sc_ok.warnings.is_empty(), "varying 1-col warnings: {:?}", sc_ok.warnings);
        assert!(sc_ok.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "1.00")));
    }
}
