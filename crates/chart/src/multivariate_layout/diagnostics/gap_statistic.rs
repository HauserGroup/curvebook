//! Tibshirani, Walther & Hastie (2001) Gap statistic diagnostic plot (`Gap(k) ± s_k` vs `k`
//! with optimal-`k` reference marker) from K-Means consensus / Gap coordinates tabs.
//!
//! Reference: Tibshirani, R., Walther, G., & Hastie, T. (2001). Estimating the number of
//! clusters in a data set via the gap statistic. *Journal of the Royal Statistical Society:
//! Series B (Statistical Methodology)*, 63(2), 411–423.

use curvebook_doc::{ErrorBarSpec, GraphSheet, KMeansAlgorithm, ProjectDocument, ResultSheet, ResultTab, TableArchetype, VariableRole};
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_stats::multivariate::compute_gap_statistic;
use curvebook_text::RichText;

use super::scatter_common::{
    apply_default_axis_titles, diag_circle_marker, emit_empty_diagnostic, emit_mapped_polyline, emit_vertical_ref_line, layout_diag_xy_frame,
    warn_hidden_marks,
};
use super::{find_header_col, find_matching_result_where_checked, has_blocked_matching_result, resolve_source_data_sheet_checked, result_cell_num};
use crate::markers::emit_marker;
use crate::scene::{ChartError, ChartScene, ChartWarning, PlottedPointMeta, PointPt, PositionedText, ScenePrimitive, SourceCellId, TextAnchor};
use crate::survival_cat::{PlotMarginConfig, solid_stroke};
use crate::xy::{AxisErrorTarget, emit_directional_error_bar, format_point_value};

fn is_k_header(h: &str) -> bool {
    h.contains("cluster") || h == "k" || h.ends_with("(k)")
}

fn is_se_header(h: &str) -> bool {
    h.contains("se") || h.contains("s_k") || h.contains("sd")
}

#[derive(Debug, Clone, Copy)]
struct GapPoint {
    k: f64,
    gap: f64,
    se: f64,
}

struct GapExtracted {
    points: Vec<GapPoint>,
    optimal_k: Option<f64>,
}

fn find_gap_tab(res: &ResultSheet) -> Option<&ResultTab> {
    res.tabs.iter().find(|t| t.id == "gap-statistic").or_else(|| {
        res.tabs.iter().find(|t| {
            let has_k = find_header_col(&t.column_headers, is_k_header).is_some();
            let has_gap = find_header_col(&t.column_headers, |h| h.contains("gap")).is_some();
            has_k && has_gap
        })
    })
}

fn is_gap_result(res: &ResultSheet) -> bool {
    find_gap_tab(res).is_some()
}

fn select_first_se_max_k(points: &[GapPoint]) -> Option<f64> {
    if points.is_empty() {
        return None;
    }
    let last_idx = points.len() - 1;
    let first_local_max = points.windows(2).position(|w| matches!(w, [a, b] if a.gap >= b.gap)).unwrap_or(last_idx);
    let peak = points.get(first_local_max)?;
    let threshold = peak.gap - peak.se;
    for pt in points.iter().take(first_local_max + 1) {
        if pt.gap >= threshold {
            return Some(pt.k);
        }
    }
    Some(peak.k)
}

/// Compile [`curvebook_doc::DiagnosticPlotKind::GapStatisticPlot`] (`G(k) ± s_k` vs `k`).
pub(in crate::multivariate_layout) fn compile_gap_statistic_plot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let mut extracted = extract_gap_data(graph, doc, &mut scene.warnings);
    extracted.points.retain(|p| p.k.is_finite() && p.gap.is_finite());
    for pt in &mut extracted.points {
        if !pt.se.is_finite() || pt.se < 0.0 {
            pt.se = 0.0;
        }
    }
    if extracted.points.is_empty() {
        return emit_empty_diagnostic(scene, "empty_gap_statistic", "no Gap statistic G(k) coordinates available");
    }

    extracted.points.sort_by(|a, b| a.k.total_cmp(&b.k));
    let pts = &extracted.points;
    let optimal_k =
        extracted.optimal_k.filter(|ok| ok.is_finite() && pts.iter().any(|p| (p.k - *ok).abs() <= 1e-6)).or_else(|| select_first_se_max_k(pts));

    let k_min = pts.first().map_or(1.0, |p| p.k);
    let k_max = pts.last().map_or(1.0, |p| p.k);
    let (y_min, y_max) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.gap - p.se), b.max(p.gap + p.se)));
    let y_pad = (y_max - y_min).max(0.25) * 0.16;

    let mut frame_graph = apply_default_axis_titles(graph, "Number of Clusters (k)", "Gap Statistic G(k)", true);
    let all_integer_k = pts.iter().all(|p| (p.k - p.k.round()).abs() <= 1e-9);
    if all_integer_k
        && (k_max - k_min) <= 15.0
        && let Some(seg) = frame_graph.spec.x_axis.segments.first_mut()
        && seg.major_tick_interval.is_none()
    {
        // Whole numbers only, as many as have room.
        let style = crate::resolve_figure_style(doc, &graph.spec);
        let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
        let pt_per_k = 0.7 * scene.width_pt / (k_max - k_min + 1.0);
        seg.major_tick_interval = Some(if legacy_v1 { 1.0 } else { (1.6 * style.tick_pt / pt_per_k).ceil().max(1.0) });
    }

    let (x_axis, y_axis) = layout_diag_xy_frame(
        scene,
        &frame_graph,
        doc,
        (k_min - 0.5, k_max + 0.5),
        (y_min - y_pad, y_max + y_pad),
        PlotMarginConfig::default(),
        typography,
    );
    let r = scene.plot_rect_pt;

    let primary = graph.spec.palette.color_at(0);
    let accent = graph.spec.palette.color_at(1);

    // 1. Optimal-k vertical dashed marker line + inside-plot callout.
    if let Some(k_opt) = optimal_k
        && let Some(x_opt_pt) = emit_vertical_ref_line(scene, &x_axis, &y_axis, k_opt, solid_stroke(accent, 1.1, LineDashStyle::Dashed))
    {
        let k_text = if (k_opt - k_opt.round()).abs() <= 1e-9 { format!("k* = {}", k_opt.round() as i64) } else { format!("k* = {k_opt:.2}") };
        let place_left = x_opt_pt > r.x + r.width * 0.72;
        let (lbl_x, anchor) = if place_left {
            ((x_opt_pt - 4.0).max(r.x + 28.0), TextAnchor::End)
        } else {
            ((x_opt_pt + 4.0).min(r.right() - 28.0), TextAnchor::Start)
        };
        let style = crate::resolve_figure_style(doc, &graph.spec);
        let paper = scene.background.unwrap_or(Rgba8::WHITE);
        let label_color = if matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1) {
            accent
        } else {
            accent.closest_passing_contrast(paper, 4.5).unwrap_or(Rgba8::BLACK)
        };
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(k_text),
            anchor_pt: PointPt::new(lbl_x, r.y + 11.0),
            anchor,
            font_size_pt: style.threshold_label_pt,
            rotation_deg: 0.0,
            color: label_color,
        }));
    }

    // 2. Connecting polyline across (k, Gap(k)).
    if pts.len() >= 2 {
        emit_mapped_polyline(scene, &x_axis, &y_axis, pts.iter().map(|p| (p.k, p.gap)), solid_stroke(primary, 1.6, LineDashStyle::Solid));
    }

    // 3. ± s_k error bars + point markers (highlighting optimal k).
    let sheet_id = graph.spec.primary_source_sheet_id.clone();
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let base_eb =
        ErrorBarSpec { stroke_width_pt: Some(style.error_bar_pt), cap_width_pt: Some(6.4), color: Some(primary), ..ErrorBarSpec::default() };
    let opt_eb =
        ErrorBarSpec { stroke_width_pt: Some(style.error_bar_pt * 1.15), cap_width_pt: Some(6.4), color: Some(accent), ..ErrorBarSpec::default() };
    let mut hidden = 0_usize;
    for (idx, pt) in pts.iter().enumerate() {
        let (Some((_, px)), Some((y_seg_idx, py))) = (x_axis.map_value(pt.k), y_axis.map_value(pt.gap)) else {
            hidden += 1;
            continue;
        };
        let is_opt = optimal_k.is_some_and(|ok| (pt.k - ok).abs() <= 1e-6);

        if pt.se > 0.0 {
            let seg_clip = y_axis.segment_clip_rect(r, y_seg_idx);
            let eb_spec = if is_opt { &opt_eb } else { &base_eb };
            emit_directional_error_bar(
                scene,
                px,
                pt.gap,
                pt.gap - pt.se,
                pt.gap + pt.se,
                AxisErrorTarget { axis: &y_axis, is_vertical: true, spec: eb_spec, default_color: primary, clip: seg_clip, style: &style },
            );
        }

        let marker = if is_opt {
            MarkerStyle {
                shape: MarkerShape::Diamond,
                fill_mode: MarkerFillMode::Filled,
                size_pt: 6.6,
                fill_color: accent,
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: 0.75,
            }
        } else {
            diag_circle_marker(&graph.spec, primary, 5.0, 0.6)
        };
        let center_pt = PointPt::new(px, py);
        emit_marker(&mut scene.primitives, center_pt, &marker, Some(r));
        scene.plotted_points.push(PlottedPointMeta {
            center_pt,
            radius_pt: (marker.size_pt * 0.5).max(3.0),
            source_cell: SourceCellId { sheet_id: sheet_id.clone(), row: idx, col: 0, subcol: 0 },
            series_label: String::from("Gap(k)"),
            value_summary: format!("k={}, Gap={} (SE = {})", format_point_value(pt.k), format_point_value(pt.gap), format_point_value(pt.se)),
        });
    }
    warn_hidden_marks(scene, hidden, "gap value");

    Ok(())
}

fn extract_gap_data(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> GapExtracted {
    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, is_gap_result)
        && let Some(tab) = find_gap_tab(res)
    {
        let k_col = find_header_col(&tab.column_headers, is_k_header).unwrap_or(0);
        let gap_col = find_header_col(&tab.column_headers, |h| h.contains("gap")).unwrap_or(3);
        let se_col = find_header_col(&tab.column_headers, is_se_header);

        let points: Vec<GapPoint> = tab
            .rows
            .iter()
            .filter_map(|row| {
                let k = result_cell_num(row.get(k_col)?)?;
                let gap = result_cell_num(row.get(gap_col)?)?;
                let se = se_col.and_then(|sc| row.get(sc)).and_then(result_cell_num).filter(|&v| v >= 0.0).unwrap_or(0.0);
                Some(GapPoint { k, gap, se })
            })
            .collect();

        let voted_gap_k = res.tabs.iter().find(|t| t.id == "consensus-k-votes").and_then(|vtab| {
            vtab.row_labels
                .iter()
                .position(|lbl| lbl.trim().eq_ignore_ascii_case("gap"))
                .and_then(|ri| vtab.rows.get(ri))
                .and_then(|r| r.first())
                .and_then(result_cell_num)
        });
        return GapExtracted { points, optimal_k: voted_gap_k };
    }

    if has_blocked_matching_result(graph, doc, is_gap_result) {
        return GapExtracted { points: Vec::new(), optimal_k: None };
    }

    let Some(ds) = resolve_source_data_sheet_checked(graph, doc, warnings) else {
        return GapExtracted { points: Vec::new(), optimal_k: None };
    };
    match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let titles: Vec<String> = mv.variables.iter().map(|v| v.title.clone()).collect();
            let k_col = find_header_col(&titles, is_k_header);
            let gap_col = find_header_col(&titles, |h| h.contains("gap"));
            if let (Some(kc), Some(gc)) = (k_col, gap_col) {
                let se_col = find_header_col(&titles, is_se_header);
                let points: Vec<GapPoint> = (0..mv.row_count())
                    .filter_map(|r| {
                        let k = mv.variables.get(kc)?.cells.get(r)?.active_number().filter(|v| v.is_finite())?;
                        let gap = mv.variables.get(gc)?.cells.get(r)?.active_number().filter(|v| v.is_finite())?;
                        let se = se_col
                            .and_then(|sc| mv.variables.get(sc)?.cells.get(r)?.active_number())
                            .filter(|v| v.is_finite() && *v >= 0.0)
                            .unwrap_or(0.0);
                        Some(GapPoint { k, gap, se })
                    })
                    .collect();
                return GapExtracted { points, optimal_k: None };
            }

            // Compute Gap statistic directly from a numeric multivariate matrix (4..=200 complete rows).
            let num_cols: Vec<usize> = mv
                .variables
                .iter()
                .enumerate()
                .filter(|(_, v)| matches!(v.role, VariableRole::Continuous | VariableRole::Calculated))
                .map(|(i, _)| i)
                .collect();
            if num_cols.is_empty() {
                return GapExtracted { points: Vec::new(), optimal_k: None };
            }
            super::warn_incomplete_rows(ds, &num_cols, warnings);
            let rows: Vec<Vec<f64>> = (0..mv.row_count())
                .filter_map(|r| {
                    let vals: Option<Vec<f64>> =
                        num_cols.iter().map(|&c| mv.variables.get(c)?.cells.get(r)?.active_number().filter(|v| v.is_finite())).collect();
                    vals
                })
                .collect();
            if (4..=200).contains(&rows.len()) {
                let k_max = 6.min(rows.len() - 1).max(2);
                if let Ok((curve, k_opt)) = compute_gap_statistic(&rows, k_max, 20, KMeansAlgorithm::Lloyd, 0xC105_7E57) {
                    let points = curve.into_iter().map(|g| GapPoint { k: g.k as f64, gap: g.gap, se: g.se_sim }).collect();
                    return GapExtracted { points, optimal_k: Some(k_opt as f64) };
                }
            }
            GapExtracted { points: Vec::new(), optimal_k: None }
        }
        TableArchetype::Xy(xy) => {
            let has_own = graph.spec.series.iter().any(|s| s.source_sheet_id == ds.id);
            let mut s_cols = Vec::new();
            for s in &graph.spec.series {
                if (!has_own || s.source_sheet_id == ds.id) && s.data_set_index < xy.data_sets.len() && !s_cols.contains(&s.data_set_index) {
                    s_cols.push(s.data_set_index);
                }
            }
            let (gap_idx, se_idx) = match s_cols.as_slice() {
                [g, se, ..] => (*g, Some(*se)),
                [g] => (*g, None),
                [] => (0, Some(1)),
            };
            let mut points = Vec::new();
            let gap_ds = xy.data_sets.get(gap_idx);
            let se_ds = se_idx.and_then(|i| xy.data_sets.get(i));
            if let Some(gds) = gap_ds {
                for r in 0..xy.row_count() {
                    let Some(k) = xy.x_summary_at(r).ok().flatten().filter(|v| v.is_finite()) else { continue };
                    let Some(gap) = gds.cells.get(r).and_then(|s| s.first()).and_then(|c| c.active_number()).filter(|v| v.is_finite()) else {
                        continue;
                    };
                    let se = se_ds
                        .and_then(|sds| sds.cells.get(r))
                        .and_then(|s| s.first())
                        .and_then(|c| c.active_number())
                        .filter(|v| v.is_finite() && *v >= 0.0)
                        .unwrap_or(0.0);
                    points.push(GapPoint { k, gap, se });
                }
            }
            GapExtracted { points, optimal_k: None }
        }
        _ => GapExtracted { points: Vec::new(), optimal_k: None },
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        Cell, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };

    #[test]
    fn gap_statistic_point_summary_labels_se_explicitly_without_bare_plus_minus() {
        let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).unwrap();
        xy.data_sets[0].title = String::from("Gap");
        xy.data_sets[1].title = String::from("SE");
        for (r, (k, gap, se)) in [(1.0, 0.12, 0.04), (2.0, 0.45, 0.08), (3.0, 0.39, 0.06)].into_iter().enumerate() {
            xy.x_cells[r][0] = Cell::number(k);
            xy.data_sets[0].cells[r][0] = Cell::number(gap);
            xy.data_sets[1].cells[r][0] = Cell::number(se);
        }
        let ds = DataSheet::new(SheetId::new("ds-gap"), "Gap", TableArchetype::Xy(xy)).unwrap();
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).unwrap();
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-gap"), &ds).unwrap();
        gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::GapStatisticPlot);

        let scene = crate::compile_graph(&gs, &doc).unwrap();
        assert_eq!(scene.plotted_points.len(), 3);
        for pt in &scene.plotted_points {
            assert!(pt.value_summary.contains("SE ="), "SP1.2 requires explicit SE label, got: {}", pt.value_summary);
            assert!(!pt.value_summary.contains('±'), "SP1.2 forbids bare `±` without spread label, got: {}", pt.value_summary);
        }
    }
}
