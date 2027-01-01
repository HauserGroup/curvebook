//! Principal Component Analysis biplot combining observation scores `(PC1, PC2)` with scaled
//! variable loading vectors (Gabriel 1971; Jolliffe 2002).
//!
//! References:
//! - Gabriel, K. R. (1971). The biplot graphic display of matrices with application to principal
//!   component analysis. *Biometrika*, 58(3), 453–467.
//! - Jolliffe, I. T. (2002). *Principal Component Analysis* (2nd ed.). Springer.

use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{AnalysisKind, Cell, GraphSheet, MultivariateSpec, ProjectDocument, ResultSheet, TableArchetype, VariableColumn, VariableRole};
use curvebook_math::linalg::DenseMatrix;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_stats::multivariate::pca_analysis;
use curvebook_text::RichText;

use super::scatter_common::{
    apply_default_axis_titles, diag_circle_marker, emit_empty_diagnostic, emit_horizontal_ref_line, emit_mapped_polyline, emit_vertical_ref_line,
    layout_diag_xy_frame, warn_hidden_marks, warn_hidden_marks_of,
};
use super::{find_matching_result_where_checked, has_blocked_matching_result, resolve_source_data_sheet_checked, result_cell_num};
use crate::markers::emit_marker;
use crate::scales::label_layout::{LabelRepelConfig, RepelLabelInput, place_repelled_labels};
use crate::scene::{
    ChartError, ChartScene, ChartWarning, Path2D, PlottedPointMeta, PointPt, PositionedText, ScenePrimitive, SourceCellId, TextAnchor,
};
use crate::survival_cat::{PlotMarginConfig, solid_stroke, text_metrics};
use crate::xy::format_point_value;

struct BiplotScore {
    label: String,
    pc1: f64,
    pc2: f64,
    group_idx: Option<usize>,
    group_label: Option<String>,
    source: SourceCellId,
}

struct BiplotLoading {
    label: String,
    pc1: f64,
    pc2: f64,
}

struct PcaBiplotExtracted {
    scores: Vec<BiplotScore>,
    loadings: Vec<BiplotLoading>,
    pc1_var_pct: Option<f64>,
    pc2_var_pct: Option<f64>,
    group_names: Vec<String>,
}

fn is_pca_result(res: &ResultSheet) -> bool {
    matches!(res.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { .. }))
        || (res.tabs.iter().any(|t| t.id == "pca-loadings") && res.tabs.iter().any(|t| t.id == "pca-eigenvalues"))
}

fn select_mv_numeric_cols(mv: &curvebook_doc::MultipleVariablesTable, selected_cols: &[usize]) -> Vec<usize> {
    if selected_cols.is_empty() {
        mv.variables
            .iter()
            .enumerate()
            .filter(|(_, v)| matches!(v.role, VariableRole::Continuous | VariableRole::Calculated))
            .map(|(i, _)| i)
            .collect()
    } else {
        selected_cols.iter().copied().filter(|&c| c < mv.variables.len()).collect()
    }
}

fn build_group_index(group_names: &[String]) -> BTreeMap<&str, usize> {
    group_names.iter().enumerate().map(|(idx, name)| (name.as_str(), idx)).collect()
}

fn ordered_observed_group_names(cat_var: &VariableColumn, observed: &BTreeSet<String>) -> Vec<String> {
    if observed.is_empty() {
        return Vec::new();
    }
    let mut names: Vec<String> =
        cat_var.ordered_levels_with(&cat_var.level_order).into_iter().map(|lv| lv.level).filter(|lv| observed.contains(lv)).collect();
    for g in observed {
        if !names.iter().any(|existing| existing == g) {
            names.push(g.clone());
        }
    }
    names
}

fn extract_optional_mv_meta(
    doc: &ProjectDocument,
    source_sheet_id: Option<&curvebook_doc::SheetId>,
    selected_cols: &[usize],
    expected_n: usize,
) -> (Vec<Option<String>>, Vec<String>, Option<Vec<SourceCellId>>) {
    let Some(sid) = source_sheet_id else {
        return (vec![None; expected_n], Vec::new(), None);
    };
    let Some(ds) = doc.resolve_source_data_sheet(sid) else {
        return (vec![None; expected_n], Vec::new(), None);
    };
    match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let cat_col = mv.variables.iter().position(|v| v.role == VariableRole::Categorical);
            let num_cols = select_mv_numeric_cols(mv, selected_cols);
            let Some(&primary_col) = num_cols.first() else {
                return (vec![None; expected_n], Vec::new(), None);
            };
            if num_cols.len() < 2 {
                return (vec![None; expected_n], Vec::new(), None);
            }
            let mut row_groups = Vec::new();
            let mut row_sources = Vec::new();
            let mut observed = BTreeSet::new();
            for r in 0..mv.row_count() {
                let complete = num_cols
                    .iter()
                    .all(|&c| mv.variables.get(c).and_then(|v| v.cells.get(r)).and_then(Cell::active_number).is_some_and(f64::is_finite));
                if !complete {
                    continue;
                }
                row_sources.push(SourceCellId { sheet_id: ds.id.clone(), row: r, col: primary_col, subcol: 0 });
                let grp = cat_col.and_then(|cc| categorical_cell_label(mv.variables.get(cc)?.cells.get(r)?));
                if let Some(ref g) = grp {
                    observed.insert(g.clone());
                }
                row_groups.push(grp);
            }
            let group_names = cat_col.and_then(|cc| mv.variables.get(cc)).map_or_else(Vec::new, |v| ordered_observed_group_names(v, &observed));
            let sources_opt = (row_sources.len() == expected_n).then_some(row_sources);
            if row_groups.len() != expected_n || group_names.is_empty() {
                return (vec![None; expected_n], Vec::new(), sources_opt);
            }
            (row_groups, group_names, sources_opt)
        }
        TableArchetype::Column(col) => {
            let cols: Vec<usize> = if selected_cols.is_empty() {
                (0..col.data_sets.len()).collect()
            } else {
                selected_cols.iter().copied().filter(|&c| c < col.data_sets.len()).collect()
            };
            let Some(&primary_col) = cols.first() else {
                return (vec![None; expected_n], Vec::new(), None);
            };
            if cols.len() < 2 {
                return (vec![None; expected_n], Vec::new(), None);
            }
            let mut row_sources = Vec::new();
            for r in 0..col.row_count() {
                let complete = cols.iter().all(|&c| {
                    col.data_sets
                        .get(c)
                        .and_then(|d| d.cells.get(r))
                        .and_then(|s| s.first())
                        .and_then(Cell::active_number)
                        .is_some_and(f64::is_finite)
                });
                if complete {
                    row_sources.push(SourceCellId { sheet_id: ds.id.clone(), row: r, col: primary_col, subcol: 0 });
                }
            }
            let sources_opt = (row_sources.len() == expected_n).then_some(row_sources);
            (vec![None; expected_n], Vec::new(), sources_opt)
        }
        _ => (vec![None; expected_n], Vec::new(), None),
    }
}

fn compute_biplot_from_datasheet(
    ds: &curvebook_doc::DataSheet,
    selected: &[usize],
    standardize: bool,
    warnings: &mut Vec<ChartWarning>,
) -> Option<PcaBiplotExtracted> {
    let (var_labels, obs_labels, rows, row_groups, group_names, row_sources) = match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let num_cols = select_mv_numeric_cols(mv, selected);
            if num_cols.len() < 2 {
                return None;
            }
            let primary_col = *num_cols.first()?;
            super::warn_incomplete_rows(ds, &num_cols, warnings);
            let label_col = mv.variables.iter().position(|v| v.role == VariableRole::Label);
            let cat_col = mv.variables.iter().position(|v| v.role == VariableRole::Categorical);
            let v_labels: Vec<String> = num_cols.iter().filter_map(|&c| mv.variables.get(c).map(|v| v.title.clone())).collect();
            let mut o_labels = Vec::new();
            let mut mat_rows = Vec::new();
            let mut r_groups = Vec::new();
            let mut r_sources = Vec::new();
            let mut observed = BTreeSet::new();
            for r in 0..mv.row_count() {
                let vals: Option<Vec<f64>> =
                    num_cols.iter().map(|&c| mv.variables.get(c)?.cells.get(r)?.active_number().filter(|v| v.is_finite())).collect();
                if let Some(v) = vals {
                    let ol = label_col
                        .and_then(|lc| mv.variables.get(lc)?.cells.get(r)?.active_text().map(str::to_owned))
                        .or_else(|| mv.row_titles.get(r).filter(|s| !s.trim().is_empty()).cloned())
                        .unwrap_or_else(|| format!("Obs {}", r + 1));
                    let grp = cat_col.and_then(|cc| categorical_cell_label(mv.variables.get(cc)?.cells.get(r)?));
                    if let Some(ref g) = grp {
                        observed.insert(g.clone());
                    }
                    o_labels.push(ol);
                    mat_rows.push(v);
                    r_groups.push(grp);
                    r_sources.push(SourceCellId { sheet_id: ds.id.clone(), row: r, col: primary_col, subcol: 0 });
                }
            }
            let g_names = cat_col.and_then(|cc| mv.variables.get(cc)).map_or_else(Vec::new, |v| ordered_observed_group_names(v, &observed));
            (v_labels, o_labels, mat_rows, r_groups, g_names, r_sources)
        }
        TableArchetype::Column(col) => {
            if col.subcolumn_mode.is_pre_summarized() || col.data_sets.len() < 2 {
                return None;
            }
            let cols: Vec<usize> = if selected.is_empty() {
                (0..col.data_sets.len()).collect()
            } else {
                selected.iter().copied().filter(|&c| c < col.data_sets.len()).collect()
            };
            if cols.len() < 2 {
                return None;
            }
            let primary_col = *cols.first()?;
            super::warn_incomplete_rows(ds, &cols, warnings);
            let v_labels: Vec<String> = cols.iter().filter_map(|&c| col.data_sets.get(c).map(|d| d.title.clone())).collect();
            let mut o_labels = Vec::new();
            let mut mat_rows = Vec::new();
            let mut r_sources = Vec::new();
            for r in 0..col.row_count() {
                let vals: Option<Vec<f64>> =
                    cols.iter().map(|&c| col.data_sets.get(c)?.cells.get(r)?.first()?.active_number().filter(|v| v.is_finite())).collect();
                if let Some(v) = vals {
                    o_labels.push(format!("Row {}", r + 1));
                    mat_rows.push(v);
                    r_sources.push(SourceCellId { sheet_id: ds.id.clone(), row: r, col: primary_col, subcol: 0 });
                }
            }
            let n = mat_rows.len();
            (v_labels, o_labels, mat_rows, vec![None; n], Vec::new(), r_sources)
        }
        _ => return None,
    };

    let n = rows.len();
    let p = var_labels.len();
    if n < 3 || p < 2 {
        return None;
    }
    let flat: Vec<f64> = rows.into_iter().flat_map(IntoIterator::into_iter).collect();
    let mat = match DenseMatrix::from_row_major(n, p, flat) {
        Ok(m) => m,
        Err(err) => {
            warnings.push(ChartWarning::new("pca_computation_failed", format!("PCA biplot matrix construction failed: {err}")));
            return None;
        }
    };
    let pca = match pca_analysis(&mat, &var_labels, standardize, None) {
        Ok(p) => p,
        Err(err) => {
            warnings.push(ChartWarning::new("pca_computation_failed", format!("PCA biplot computation skipped: {err}")));
            return None;
        }
    };
    if pca.eigenvalues.len() < 2 {
        return None;
    }
    let g_index = build_group_index(&group_names);
    let scores = pca
        .scores
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            let pc1 = *row.first()?;
            let pc2 = *row.get(1)?;
            let gl = row_groups.get(i).cloned().flatten();
            let g_idx = gl.as_deref().and_then(|g| g_index.get(g).copied());
            let source = row_sources.get(i).cloned().unwrap_or_else(|| SourceCellId { sheet_id: ds.id.clone(), row: i, col: 0, subcol: 0 });
            Some(BiplotScore {
                label: obs_labels.get(i).cloned().unwrap_or_else(|| format!("Obs {}", i + 1)),
                pc1,
                pc2,
                group_idx: g_idx,
                group_label: gl,
                source,
            })
        })
        .collect();
    let loadings = pca
        .loadings
        .iter()
        .enumerate()
        .filter_map(|(j, row)| {
            Some(BiplotLoading {
                label: var_labels.get(j).cloned().unwrap_or_else(|| format!("Var {}", j + 1)),
                pc1: *row.first()?,
                pc2: *row.get(1)?,
            })
        })
        .collect();

    Some(PcaBiplotExtracted {
        scores,
        loadings,
        pc1_var_pct: pca.variance_proportion.first().map(|v| v * 100.0),
        pc2_var_pct: pca.variance_proportion.get(1).map(|v| v * 100.0),
        group_names,
    })
}

fn extract_pca_biplot_data(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<PcaBiplotExtracted> {
    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, is_pca_result) {
        let ev_tab = res.tabs.iter().find(|t| t.id == "pca-eigenvalues");
        let load_tab = res.tabs.iter().find(|t| t.id == "pca-loadings");
        let score_tab = res.tabs.iter().find(|t| t.id == "pca-scores");

        if let (Some(lt), Some(st)) = (load_tab, score_tab)
            && lt.column_headers.len() >= 2
            && st.column_headers.len() >= 2
        {
            let pc1_var_pct = ev_tab.and_then(|t| t.rows.first()).and_then(|r| r.get(1)).and_then(result_cell_num);
            let pc2_var_pct = ev_tab.and_then(|t| t.rows.get(1)).and_then(|r| r.get(1)).and_then(result_cell_num);

            let (row_groups, group_names, row_sources) = if res.is_computed_up_to_date() {
                extract_optional_mv_meta(doc, res.analysis.source_sheet_id.as_ref(), &res.analysis.selected_data_sets, st.rows.len())
            } else {
                (vec![None; st.rows.len()], Vec::new(), None)
            };
            let g_index = build_group_index(&group_names);

            let scores: Vec<BiplotScore> = st
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, row)| {
                    let pc1 = result_cell_num(row.first()?)?;
                    let pc2 = result_cell_num(row.get(1)?)?;
                    let gl = row_groups.get(i).cloned().flatten();
                    let g_idx = gl.as_deref().and_then(|g| g_index.get(g).copied());
                    let source = row_sources.as_ref().and_then(|srcs| srcs.get(i).cloned()).unwrap_or_else(|| SourceCellId {
                        sheet_id: res.id.clone(),
                        row: i,
                        col: 0,
                        subcol: 0,
                    });
                    Some(BiplotScore {
                        label: st.row_labels.get(i).cloned().unwrap_or_else(|| format!("Obs {}", i + 1)),
                        pc1,
                        pc2,
                        group_idx: g_idx,
                        group_label: gl,
                        source,
                    })
                })
                .collect();

            let loadings: Vec<BiplotLoading> = lt
                .rows
                .iter()
                .enumerate()
                .filter_map(|(j, row)| {
                    let pc1 = result_cell_num(row.first()?)?;
                    let pc2 = result_cell_num(row.get(1)?)?;
                    Some(BiplotLoading { label: lt.row_labels.get(j).cloned().unwrap_or_else(|| format!("Var {}", j + 1)), pc1, pc2 })
                })
                .collect();

            if !scores.is_empty() && !loadings.is_empty() {
                return Some(PcaBiplotExtracted { scores, loadings, pc1_var_pct, pc2_var_pct, group_names });
            }
        }

        // Legacy PCA result sheet without `pca-scores` tab: recompute from source DataSheet using the spec's `standardize` flag.
        if !res.is_computed_up_to_date() {
            return None;
        }
        let standardize = match &res.analysis.kind {
            AnalysisKind::Multivariate(MultivariateSpec::Pca { standardize, .. }) => *standardize,
            _ => true,
        };
        if let Some(src_ds) = res.analysis.source_sheet_id.as_ref().and_then(|sid| doc.resolve_source_data_sheet(sid)) {
            return compute_biplot_from_datasheet(src_ds, &res.analysis.selected_data_sets, standardize, warnings);
        }
    }

    if has_blocked_matching_result(graph, doc, is_pca_result) {
        return None;
    }

    let ds = resolve_source_data_sheet_checked(graph, doc, warnings)?;
    compute_biplot_from_datasheet(ds, &[], true, warnings)
}

/// Compile [`curvebook_doc::DiagnosticPlotKind::PcaBiplot`] combining observation scores
/// `(PC1, PC2)` with Gabriel-scaled variable loading arrows and variance-explained axis titles.
pub(in crate::multivariate_layout) fn compile_pca_biplot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let Some(mut data) = extract_pca_biplot_data(graph, doc, &mut scene.warnings) else {
        return emit_empty_diagnostic(
            scene,
            "empty_pca_biplot",
            "no PCA scores and loadings available for biplot (requires >= 2 variables and >= 3 observations)",
        );
    };
    data.scores.retain(|s| s.pc1.is_finite() && s.pc2.is_finite());
    data.loadings.retain(|l| l.pc1.is_finite() && l.pc2.is_finite());
    if data.scores.is_empty() || data.loadings.is_empty() {
        return emit_empty_diagnostic(scene, "empty_pca_biplot", "no finite PC1/PC2 coordinates available for biplot");
    }

    // Gabriel biplot arrow scaling: scale unit-norm loading vectors to ~80% of the score radius.
    let score_radius = data.scores.iter().map(|s| s.pc1.abs().max(s.pc2.abs())).fold(0.0_f64, f64::max).max(1e-6);
    let max_loading_norm = data.loadings.iter().map(|l| l.pc1.hypot(l.pc2)).fold(0.0_f64, f64::max).max(1e-6);
    let arrow_scale = 0.80 * score_radius / max_loading_norm;

    let mut x_min = 0.0_f64;
    let mut x_max = 0.0_f64;
    let mut y_min = 0.0_f64;
    let mut y_max = 0.0_f64;
    for s in &data.scores {
        x_min = x_min.min(s.pc1);
        x_max = x_max.max(s.pc1);
        y_min = y_min.min(s.pc2);
        y_max = y_max.max(s.pc2);
    }
    for l in &data.loadings {
        let lx = l.pc1 * arrow_scale;
        let ly = l.pc2 * arrow_scale;
        x_min = x_min.min(lx);
        x_max = x_max.max(lx);
        y_min = y_min.min(ly);
        y_max = y_max.max(ly);
    }
    let x_pad = (x_max - x_min).max(1e-3) * 0.18;
    let y_pad = (y_max - y_min).max(1e-3) * 0.18;

    let default_pc1 = match data.pc1_var_pct {
        Some(pct) if pct.is_finite() => format!("PC1 ({pct:.1}%)"),
        _ => String::from("PC1"),
    };
    let default_pc2 = match data.pc2_var_pct {
        Some(pct) if pct.is_finite() => format!("PC2 ({pct:.1}%)"),
        _ => String::from("PC2"),
    };
    let frame_graph = apply_default_axis_titles(graph, default_pc1, default_pc2, true);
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

    // 1. Subtle dashed origin crosshairs (PC1 = 0, PC2 = 0).
    let origin_stroke = solid_stroke(Rgba8::rgba(130, 138, 150, 140), 0.75, LineDashStyle::Dashed);
    emit_vertical_ref_line(scene, &x_axis, &y_axis, 0.0, origin_stroke);
    emit_horizontal_ref_line(scene, &x_axis, &y_axis, 0.0, origin_stroke);

    // 2. Observation score scatter markers.
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let min_x = 2.0_f64;
    let max_x = (scene.width_pt - 2.0).max(min_x);
    let max_y = (scene.height_pt - 2.0).max(2.0);
    let ungrouped_color = Rgba8::rgb(125, 132, 144);
    let show_obs_labels = data.scores.len() <= 28;
    let scatter_start = scene.primitives.len();
    let mut emitted_count = 0_usize;
    let mut pending_obs_labels: Vec<(f64, f64, &str)> = Vec::new();
    let mut hidden_scores = 0_usize;
    for sc in &data.scores {
        let (Some((_, px)), Some((_, py))) = (x_axis.map_value(sc.pc1), y_axis.map_value(sc.pc2)) else {
            hidden_scores += 1;
            continue;
        };
        let col = if data.group_names.is_empty() {
            graph.spec.palette.color_at(0)
        } else {
            sc.group_idx.map_or(ungrouped_color, |gi| graph.spec.palette.color_at(gi))
        };
        let marker = diag_circle_marker(&graph.spec, col, 5.2, 0.6);
        let center = PointPt::new(px, py);
        emit_marker(&mut scene.primitives, center, &marker, Some(r));
        emitted_count += 1;
        if show_obs_labels {
            pending_obs_labels.push((px, py, sc.label.as_str()));
        }
        scene.plotted_points.push(PlottedPointMeta {
            center_pt: center,
            radius_pt: 3.5,
            source_cell: sc.source.clone(),
            series_label: sc.group_label.clone().unwrap_or_else(|| String::from(if data.group_names.is_empty() { "Scores" } else { "Ungrouped" })),
            value_summary: format!("{}: PC1={}, PC2={}", sc.label, format_point_value(sc.pc1), format_point_value(sc.pc2)),
        });
    }
    warn_hidden_marks(scene, hidden_scores, "point");
    scene.record_scatter_layer_if_dense(&graph.spec, "pca-scores", scatter_start, emitted_count, r, Some(r));
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let mut spread_labels: Vec<SpreadLabel> = Vec::new();
    for (px, py, label) in pending_obs_labels {
        if !legacy_v1 {
            spread_labels.push(SpreadLabel {
                anchor_pt: PointPt::new(px, py),
                text: label.to_owned(),
                font_size_pt: style.pca_obs_label_pt,
                color: Rgba8::rgb(70, 76, 86),
                priority: 0.0,
            });
            continue;
        }
        let lbl_w = curvebook_text::measure_text_pt_with_typography(&RichText::plain(label), style.pca_obs_label_pt, typography, None).width_pt;
        let (lbl_x, anchor) = if px + 4.0 + lbl_w <= max_x {
            ((px + 4.0).max(min_x), TextAnchor::Start)
        } else if px - 4.0 - lbl_w >= min_x {
            ((px - 4.0).min(max_x), TextAnchor::End)
        } else {
            (crate::clamp_f64_safe(px + 4.0, min_x, (max_x - lbl_w).max(min_x)), TextAnchor::Start)
        };
        let y_lo = (r.y + style.pca_obs_label_pt).min(max_y);
        let y_hi = (r.bottom() - 2.0).min(max_y).max(y_lo);
        let lbl_y = crate::clamp_f64_safe(py - 3.5, y_lo, y_hi);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(label),
            anchor_pt: PointPt::new(lbl_x, lbl_y),
            anchor,
            font_size_pt: style.pca_obs_label_pt,
            rotation_deg: 0.0,
            color: Rgba8::rgb(70, 76, 86),
        }));
    }

    // 3. Scaled variable loading vectors (shared F2.12 arrow routine + variable labels).
    let arrow_color = Rgba8::rgb(204, 51, 51);
    let origin_pt = x_axis.map_value(0.0).zip(y_axis.map_value(0.0)).map(|((_, ox), (_, oy))| PointPt::new(ox, oy));
    let mut cut_loadings = 0_usize;
    {
        for load in &data.loadings {
            let lx = load.pc1 * arrow_scale;
            let ly = load.pc2 * arrow_scale;
            let (Some(origin), Some((_, tx)), Some((_, ty))) = (origin_pt, x_axis.map_value(lx), y_axis.map_value(ly)) else {
                // Keep the part on the axes, without an arrow head: its tip or its start is elsewhere.
                let shaft = solid_stroke(arrow_color, style.arrow_pt, LineDashStyle::Solid);
                emit_mapped_polyline(scene, &x_axis, &y_axis, [(0.0, 0.0), (lx, ly)].into_iter(), shaft);
                cut_loadings += 1;
                continue;
            };
            let PointPt { x: ox, y: oy } = origin;
            let tip = PointPt::new(tx, ty);
            let dx = tx - ox;
            let dy = ty - oy;
            let len = dx.hypot(dy);
            if len > 2.0 {
                crate::scales::draw_arrow(&mut scene.primitives, origin, tip, arrow_color, style.arrow_pt, LineDashStyle::Solid, Some(r));
                if !legacy_v1 {
                    spread_labels.push(SpreadLabel {
                        anchor_pt: tip,
                        text: load.label.clone(),
                        font_size_pt: style.pca_loading_label_pt,
                        color: arrow_color,
                        priority: 1.0,
                    });
                    continue;
                }
                let ux = dx / len;
                let uy = dy / len;
                let lbl_w =
                    curvebook_text::measure_text_pt_with_typography(&RichText::plain(&load.label), style.pca_loading_label_pt, typography, None)
                        .width_pt;
                let raw_x = tx + ux * 5.0;
                let (lbl_x, anchor) = if ux > 0.25 {
                    if raw_x + lbl_w <= max_x {
                        (raw_x.max(min_x), TextAnchor::Start)
                    } else if tx - 5.0 - lbl_w >= min_x {
                        ((tx - 5.0).min(max_x), TextAnchor::End)
                    } else {
                        (crate::clamp_f64_safe(raw_x, min_x, (max_x - lbl_w).max(min_x)), TextAnchor::Start)
                    }
                } else if ux < -0.25 {
                    if raw_x - lbl_w >= min_x {
                        (raw_x.min(max_x), TextAnchor::End)
                    } else if tx + 5.0 + lbl_w <= max_x {
                        ((tx + 5.0).max(min_x), TextAnchor::Start)
                    } else {
                        (crate::clamp_f64_safe(raw_x, (min_x + lbl_w).min(max_x), max_x), TextAnchor::End)
                    }
                } else {
                    let half = 0.5 * lbl_w;
                    let lo = (min_x + half).min(max_x);
                    let hi = (max_x - half).max(lo);
                    (crate::clamp_f64_safe(raw_x, lo, hi), TextAnchor::Middle)
                };
                let y_lo = (r.y + style.pca_loading_label_pt).min(max_y);
                let y_hi = (r.bottom() - 4.0).min(max_y).max(y_lo);
                let lbl_y = crate::clamp_f64_safe(ty + uy * 5.0, y_lo, y_hi);
                scene.primitives.push(ScenePrimitive::Text(PositionedText {
                    rich: RichText::plain(load.label.clone()),
                    anchor_pt: PointPt::new(lbl_x, lbl_y),
                    anchor,
                    font_size_pt: style.pca_loading_label_pt,
                    rotation_deg: 0.0,
                    color: arrow_color,
                }));
            } else if len > 1e-6 {
                let arrow_stroke = solid_stroke(arrow_color, style.arrow_pt, LineDashStyle::Solid);
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(origin, tip),
                    fill: None,
                    stroke: Some(arrow_stroke),
                    clip: Some(r),
                });
            }
        }
    }

    warn_hidden_marks_of(scene, cut_loadings, "loading arrow", "with an end");
    emit_spread_labels(scene, &spread_labels, &style, typography);

    // 4. Compact group legend when categorical groups colored the score points.
    if !data.group_names.is_empty() && graph.spec.legend.visible {
        let has_ungrouped = data.scores.iter().any(|s| s.group_idx.is_none());
        let max_named = if has_ungrouped { 7 } else { 8 };
        let mut legend_entries: Vec<(Rgba8, String)> =
            data.group_names.iter().take(max_named).enumerate().map(|(idx, gname)| (graph.spec.palette.color_at(idx), gname.clone())).collect();
        if has_ungrouped {
            legend_entries.push((ungrouped_color, String::from("Ungrouped")));
        }
        let lx = (r.right() - 6.0).min(max_x - 2.0);
        let text_right_x = lx - 10.0;
        let max_lbl_w = (text_right_x - (r.x + 2.0).max(min_x)).max(12.0);
        let avail_h = (r.bottom().min(max_y) - (r.y + 8.0)).max(6.0);
        let step_y =
            if legend_entries.len() > 1 { crate::clamp_f64_safe((avail_h - 4.0) / ((legend_entries.len() - 1) as f64), 6.5, 11.0) } else { 11.0 };
        let leg_font_pt = crate::clamp_f64_safe(style.legend_pt * (step_y / 11.0), 5.0, style.legend_pt);
        let mut ly = (r.y + 10.0).min(r.bottom().min(max_y) - 2.0);
        for (col, gname) in legend_entries {
            if ly > r.bottom().min(max_y) - 1.5 {
                break;
            }
            let fitted = crate::scales::truncate_plain_to_width_pt(&gname, max_lbl_w, leg_font_pt, typography);
            let m = diag_circle_marker(&graph.spec, col, 4.6, 0.5);
            emit_marker(&mut scene.primitives, PointPt::new(lx - 4.0, ly - 2.5), &m, Some(r));
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: RichText::plain(fitted),
                anchor_pt: PointPt::new(text_right_x, ly),
                anchor: TextAnchor::End,
                font_size_pt: leg_font_pt,
                rotation_deg: 0.0,
                color: Rgba8::rgb(45, 50, 60),
            }));
            ly += step_y;
        }
    }

    Ok(())
}

/// A score or loading label, before its place beside its point or arrow tip is chosen.
struct SpreadLabel {
    anchor_pt: PointPt,
    text: String,
    font_size_pt: f64,
    color: Rgba8,
    priority: f64,
}

/// Draw score and loading labels side by side instead of over each other or over the points.
fn emit_spread_labels(
    scene: &mut ChartScene,
    labels: &[SpreadLabel],
    style: &crate::ResolvedFigureStyle,
    typography: &curvebook_text::ExportTypography,
) {
    let inputs: Vec<RepelLabelInput> = labels
        .iter()
        .map(|l| {
            let m = text_metrics(&l.text, l.font_size_pt, typography);
            RepelLabelInput { anchor_pt: l.anchor_pt, width_pt: m.width_pt + 2.0, height_pt: m.height_pt().max(8.5), priority: l.priority }
        })
        .collect();
    let obstacles: Vec<PointPt> = labels.iter().map(|l| l.anchor_pt).collect();
    let cfg = LabelRepelConfig { padding_pt: style.spacing_xs_pt, leader_min_dist_pt: style.spacing_md_pt, ..LabelRepelConfig::default() };
    let placements = place_repelled_labels(scene.plot_rect_pt, &inputs, &obstacles, cfg);
    for ((l, input), placement) in labels.iter().zip(&inputs).zip(placements) {
        // A label wider than the plot area may use the margin, but not leave the page.
        let x = placement.text_anchor_pt.x.min(scene.width_pt - input.width_pt).max(2.0);
        if let Some(end_pt) = placement.leader_end_pt {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(l.anchor_pt, end_pt),
                fill: None,
                stroke: Some(solid_stroke(l.color.with_alpha(175), style.leader_pt, LineDashStyle::Solid)),
                clip: Some(scene.plot_rect_pt),
            });
        }
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(l.text.clone()),
            anchor_pt: PointPt::new(x, placement.text_anchor_pt.y),
            anchor: TextAnchor::Start,
            font_size_pt: l.font_size_pt,
            rotation_deg: 0.0,
            color: l.color,
        }));
    }
}

fn categorical_cell_label(cell: &Cell) -> Option<String> {
    cell.categorical_token().map(std::borrow::Cow::into_owned)
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        Cell, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, MultipleVariablesTable, ProjectDocument, SheetId, SizePt, TableArchetype,
        VariableRole,
    };
    use curvebook_text::{ExportTypography, measure_text_pt_with_typography};

    use crate::{ScenePrimitive, TextAnchor, compile_graph};

    #[test]
    fn pca_biplot_labels_and_legend_stay_within_canvas() {
        let mut mv = MultipleVariablesTable::new(4, 9).expect("mv");
        mv.variables[0].title = "Very Long Biomarker Expression Feature One".into();
        mv.variables[1].title = "Very Long Biomarker Expression Feature Two".into();
        mv.variables[2].title = "Very Long Biomarker Expression Feature Three".into();
        mv.variables[3].title = "Group".into();
        mv.variables[3].role = VariableRole::Categorical;
        for r in 0..9 {
            mv.row_titles[r] = format!("LongObservationSampleName_{r:02}");
            mv.variables[0].cells[r] = Cell::number((r as f64) * 1.3 - 4.0);
            mv.variables[1].cells[r] = Cell::number(((r * 3) % 7) as f64 - 2.5);
            mv.variables[2].cells[r] = Cell::number(10.0 - (r as f64) * 0.9);
            mv.variables[3].cells[r] = Cell::text(format!("LongCohortGroup_{r}"));
        }
        let ds = DataSheet::new(SheetId::new("mv-pca"), "MvPca", TableArchetype::MultipleVariables(mv)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-pca"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot);
        gs.spec.canvas_size_pt = SizePt { width: 220.0, height: 150.0 };
        let scene = compile_graph(&gs, &doc).expect("compile");
        let typo = ExportTypography::default();
        for p in &scene.primitives {
            if let ScenePrimitive::Text(t) = p
                && t.rotation_deg == 0.0
                && t.anchor_pt.y >= scene.plot_rect_pt.y
                && t.anchor_pt.y <= scene.plot_rect_pt.bottom()
            {
                let w = measure_text_pt_with_typography(&t.rich, t.font_size_pt, &typo, None).width_pt;
                let (x0, x1) = match t.anchor {
                    TextAnchor::Start => (t.anchor_pt.x, t.anchor_pt.x + w),
                    TextAnchor::Middle => (t.anchor_pt.x - 0.5 * w, t.anchor_pt.x + 0.5 * w),
                    TextAnchor::End => (t.anchor_pt.x - w, t.anchor_pt.x),
                };
                assert!(x0 >= -0.5, "biplot label '{}' clipped left: x0={x0}", t.rich.plain_text());
                assert!(x1 <= scene.width_pt + 0.5, "biplot label '{}' clipped right: x1={x1} > {}", t.rich.plain_text(), scene.width_pt);
            }
        }
    }

    #[test]
    fn direct_pca_biplot_preserves_numeric_coded_categorical_group_labels() {
        let mut mv = MultipleVariablesTable::new(3, 6).expect("mv");
        mv.variables[0].title = "X1".into();
        mv.variables[1].title = "X2".into();
        mv.variables[2].title = "GroupCode".into();
        mv.variables[2].role = VariableRole::Categorical;
        let rows = [(-3.0, -1.0, 0.0), (-2.5, -0.5, 0.0), (0.1, 0.2, 1.0), (0.3, -0.1, 1.0), (3.0, 1.0, 2.0), (2.8, 1.2, 2.0)];
        for (r, (x1, x2, grp)) in rows.into_iter().enumerate() {
            mv.variables[0].cells[r] = Cell::number(x1);
            mv.variables[1].cells[r] = Cell::number(x2);
            mv.variables[2].cells[r] = Cell::number(grp);
        }
        let ds = DataSheet::new(SheetId::new("mv-num-cat"), "NumCat", TableArchetype::MultipleVariables(mv)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-num-cat"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot);
        let scene = compile_graph(&gs, &doc).expect("compile");
        let texts: Vec<String> =
            scene.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None }).collect();
        for code in ["0", "1", "2"] {
            assert!(texts.iter().any(|t| t == code), "missing numeric-coded categorical legend group '{code}' in {texts:?}");
        }
    }

    #[test]
    fn pca_biplot_respects_level_order_and_skips_live_groups_when_frozen_stale() {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, LevelOrderKind, LevelOrderSpec, MultivariateSpec, PcaRetentionRule, ResultCell, ResultSheet, ResultStatus,
            ResultTab, ResultTabKind,
        };

        let build_mv = |reversed: bool| {
            let mut mv = MultipleVariablesTable::new(3, 6).expect("mv");
            mv.variables[0].title = "Group".into();
            mv.variables[0].lock_role(VariableRole::Categorical);
            mv.variables[1].title = "X1".into();
            mv.variables[2].title = "X2".into();
            let mut rows =
                [("Ctrl", -3.0, -1.0), ("Ctrl", -2.6, -0.5), ("Ctrl", -2.8, -1.2), ("Drug", 3.0, 1.0), ("Drug", 2.7, 0.8), ("Drug", 3.2, 1.3)];
            if reversed {
                rows.reverse();
                mv.variables[0].level_order = LevelOrderSpec { order: LevelOrderKind::Explicit(vec!["Ctrl".into(), "Drug".into()]), reversed: false };
            }
            for (r, (g, x1, x2)) in rows.into_iter().enumerate() {
                mv.variables[0].cells[r] = Cell::text(g);
                mv.variables[1].cells[r] = Cell::number(x1);
                mv.variables[2].cells[r] = Cell::number(x2);
            }
            DataSheet::new(SheetId::new("mv-ord"), "MvOrd", TableArchetype::MultipleVariables(mv)).expect("ds")
        };

        let legend_y = |scene: &crate::ChartScene, label: &str| {
            scene
                .primitives
                .iter()
                .find_map(|p| match p {
                    ScenePrimitive::Text(t) if t.rich.plain_text() == label => Some(t.anchor_pt.y),
                    _ => None,
                })
                .expect("legend label")
        };
        let marker_colors = |scene: &crate::ChartScene| -> Vec<curvebook_palette::Rgba8> {
            scene
                .primitives
                .iter()
                .filter_map(|p| match p {
                    ScenePrimitive::Path { fill: Some(f), clip: Some(_), .. } => Some(f.color),
                    _ => None,
                })
                .collect()
        };

        // 1. Reversed rows with pinned Explicit level_order preserve Ctrl = slot 0, Drug = slot 1.
        let ds_rev = build_mv(true);
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds_rev.clone()).expect("add ds");
        let mut gs_raw = GraphSheet::new_uninitialized_for_data(SheetId::new("g-raw"), &ds_rev).expect("gs");
        gs_raw.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot);
        let sc_raw = compile_graph(&gs_raw, &doc).expect("compile raw");
        assert!(legend_y(&sc_raw, "Ctrl") < legend_y(&sc_raw, "Drug"), "Ctrl must stay first in legend");
        let colors = marker_colors(&sc_raw);
        let c0 = gs_raw.spec.palette.color_at(0);
        let c1 = gs_raw.spec.palette.color_at(1);
        // First 3 rows in reversed table are Drug (slot 1), next 3 rows are Ctrl (slot 0).
        assert_eq!(&colors[0..3], &[c1, c1, c1], "Drug points must keep palette slot 1 after reverseRows");
        assert_eq!(&colors[3..6], &[c0, c0, c0], "Ctrl points must keep palette slot 0 after reverseRows");

        // 2. FrozenStale PCA ResultSheet must NOT attach live reversed-row groups onto frozen scores.
        let spec = AnalysisSpec::new(
            SheetId::new("res-pca-fs"),
            ds_rev.id.clone(),
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: None,
                pcr_outcome_column: None,
                retention_rule: PcaRetentionRule::FixedCount(2),
                emit_extra_matrices: false,
            }),
        )
        .expect("spec");
        let mut res = ResultSheet::new(spec).expect("res");
        res.frozen = true;
        res.status = ResultStatus::FrozenStale;
        let num = |v: f64| ResultCell::Number { value: v, prefix: None, units: None };
        res.tabs.push(ResultTab {
            id: "pca-eigenvalues".into(),
            title: "Eigen".into(),
            kind: ResultTabKind::MainSummary,
            column_headers: vec!["Eigenvalue".into(), "Proportion (%)".into()],
            row_labels: vec!["PC1".into(), "PC2".into()],
            rows: vec![vec![num(1.8), num(90.0)], vec![num(0.2), num(10.0)]],
            footnotes: Vec::new(),
        });
        res.tabs.push(ResultTab {
            id: "pca-loadings".into(),
            title: "Loadings".into(),
            kind: ResultTabKind::Diagnostics,
            column_headers: vec!["PC1".into(), "PC2".into()],
            row_labels: vec!["X1".into(), "X2".into()],
            rows: vec![vec![num(0.7), num(0.7)], vec![num(0.7), num(-0.7)]],
            footnotes: Vec::new(),
        });
        res.tabs.push(ResultTab {
            id: "pca-scores".into(),
            title: "Scores".into(),
            kind: ResultTabKind::Diagnostics,
            column_headers: vec!["PC1".into(), "PC2".into()],
            row_labels: (1..=6).map(|i| format!("Row {i}")).collect(),
            rows: vec![
                vec![num(-1.5), num(0.1)],
                vec![num(-1.3), num(-0.1)],
                vec![num(-1.4), num(0.2)],
                vec![num(1.5), num(-0.1)],
                vec![num(1.3), num(0.1)],
                vec![num(1.4), num(-0.2)],
            ],
            footnotes: Vec::new(),
        });
        doc.add_result_sheet(res.clone()).expect("add res");
        let mut gs_res = GraphSheet::new_uninitialized_for_data(SheetId::new("g-fs"), &ds_rev).expect("gs");
        gs_res.spec.primary_source_sheet_id = res.id.clone();
        gs_res.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot);
        let sc_fs = compile_graph(&gs_res, &doc).expect("compile frozen stale");
        assert_eq!(sc_fs.plotted_points.len(), 6);
        assert!(sc_fs.plotted_points.iter().all(|p| p.series_label == "Scores"), "FrozenStale must not attach live sorted row groups");
        assert!(sc_fs.plotted_points.iter().all(|p| p.source_cell.sheet_id == res.id), "FrozenStale points must reference frozen result sheet");
        let fs_texts: Vec<String> =
            sc_fs.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None }).collect();
        assert!(!fs_texts.iter().any(|t| t == "Ctrl" || t == "Drug"), "FrozenStale biplot must not emit stale-row group legend: {fs_texts:?}");
    }
}
