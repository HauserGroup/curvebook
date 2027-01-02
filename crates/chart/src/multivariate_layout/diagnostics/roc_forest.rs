//! ROC curve (sensitivity vs 1-specificity + AUC) and forest plot diagnostic builders.

use curvebook_doc::{
    AnalysisKind, FittedCurveOverlay, GlmFamily, GlmSpec, GraphSheet, ProjectDocument, ResultCell, ResultSheet, ResultTab, ResultTabKind,
    SubcolumnMode, SurvivalAnalysisSpec, TableArchetype, VariableRole,
};
use curvebook_math::dist::norm_two_sided_isf;
use curvebook_math::{AxisScale, ConfidenceLevel};
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_stats::common::values_equal_within_rounding;
use curvebook_stats::roc::{RocCiMethod, roc_curve_analysis};
use curvebook_text::{RichText, parse_markup};

use super::super::multivariate::{cell_token, column_categorical_levels};
use super::scatter_common::{
    apply_default_axis_titles, emit_empty_diagnostic, emit_mapped_polyline, emit_vertical_ref_line, format_diag_compact_value, layout_diag_xy_frame,
    proportional_axis_pad, warn_hidden_marks,
};
use super::{
    find_header_col, find_matching_result_where_checked, has_blocked_matching_result, raw_matching_results, resolve_source_data_sheet_checked,
    result_cell_num,
};
use crate::markers::emit_marker;
use crate::scene::{ChartError, ChartScene, ChartWarning, FillPaint, PointPt, PositionedText, ScenePrimitive, TextAnchor};
use crate::survival_cat::{PlotMarginConfig, SegmentedFrameSpec, layout_and_render_segmented_chrome, polygon_path, solid_stroke, text_metrics};
use crate::xy::is_log_like;

// 2d. ROC Curve (Sensitivity vs 1-Specificity + Diagonal + AUC)

fn roc_axis_scale_factor(axis: &curvebook_doc::AxisSpec) -> f64 {
    let seg_max = axis.segments.first().and_then(|s| s.max);
    let title_low = axis.title.to_ascii_lowercase();
    if seg_max.is_some_and(|m| m > 1.5) || title_low.contains('%') || title_low.contains("percent") { 100.0 } else { 1.0 }
}

pub(in crate::multivariate_layout) fn compile_roc_curve(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let Some((points, auc)) = extract_roc_data(graph, doc, &mut scene.warnings) else {
        return emit_empty_diagnostic(scene, "empty_roc", "no ROC operating points or controls/cases columns available");
    };

    let frame_graph = apply_default_axis_titles(graph, "1 - Specificity (FPR)", "Sensitivity (TPR)", true);
    let x_scale = roc_axis_scale_factor(&frame_graph.spec.x_axis);
    let y_scale = roc_axis_scale_factor(&frame_graph.spec.y_axis);
    let (x_axis, y_axis) = layout_diag_xy_frame(scene, &frame_graph, doc, (0.0, x_scale), (0.0, y_scale), PlotMarginConfig::default(), typography);
    let r = scene.plot_rect_pt;

    let chance_stroke = solid_stroke(Rgba8::rgb(130, 138, 148), 1.0, LineDashStyle::Dashed);
    emit_mapped_polyline(scene, &x_axis, &y_axis, [(0.0, 0.0), (x_scale, y_scale)].into_iter(), chance_stroke);

    let color = graph.spec.palette.color_at(0);
    let curve: Vec<(f64, f64)> =
        points.iter().map(|&(fpr, tpr)| (crate::clamp_f64_safe(fpr, 0.0, 1.0) * x_scale, crate::clamp_f64_safe(tpr, 0.0, 1.0) * y_scale)).collect();
    let hidden = curve.iter().filter(|&&(x, y)| x_axis.map_value(x).is_none() || y_axis.map_value(y).is_none()).count();
    warn_hidden_marks(scene, hidden, "ROC curve point");
    let style = crate::resolve_figure_style(doc, &graph.spec);
    crate::xy::emit_area_under_line(scene, &curve, (&x_axis, &y_axis), 0.0, color.with_alpha(34));
    let curve_stroke = solid_stroke(color, 2.0, LineDashStyle::Solid);
    let mut diag = crate::scales::ScaleDiagnostics::default();
    for part in crate::scales::split_polyline_across_segments(&curve, &x_axis.resolved, &y_axis.resolved, &mut diag) {
        let clip = part.clip_rect.expand(1.5);
        scene.primitives.push(ScenePrimitive::Path { path: part.path, fill: None, stroke: Some(curve_stroke), clip: Some(clip) });
    }

    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup(&format!("<b>AUC = {auc:.3}</b>")),
        anchor_pt: PointPt::new(r.right() - 8.0, r.bottom() - 12.0),
        anchor: TextAnchor::End,
        font_size_pt: style.annotation_pt,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    Ok(())
}

fn is_roc_or_logistic_analysis(kind: &AnalysisKind) -> bool {
    matches!(
        kind,
        AnalysisKind::RocCurve(_)
            | AnalysisKind::SimpleLogisticRegression(_)
            | AnalysisKind::GeneralizedLinearModel(GlmSpec { family: GlmFamily::Logistic, .. })
    )
}

fn is_roc_auc_scalar_key(key: &str) -> bool {
    let norm = key.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    matches!(norm.as_str(), "roc_auc" | "auc" | "area_under_roc_curve_(auc)")
}

fn find_roc_coords_tab(res: &ResultSheet) -> Option<&ResultTab> {
    res.tabs.iter().find(|t| t.id == "glm-logistic-roc")
}

fn extract_roc_points_from_tab(tab: &ResultTab) -> Vec<(f64, f64)> {
    let Some(fpr_col) = find_header_col(&tab.column_headers, |h| h.contains("1 - specificity") || h.contains("1-specificity") || h == "fpr") else {
        return Vec::new();
    };
    let Some(tpr_col) = find_header_col(&tab.column_headers, |h| h.contains("sensitivity") || h == "tpr") else {
        return Vec::new();
    };
    let mut pts: Vec<(f64, f64)> = tab
        .rows
        .iter()
        .filter_map(|row| {
            let fpr = result_cell_num(row.get(fpr_col)?)?;
            let tpr = result_cell_num(row.get(tpr_col)?)?;
            Some((fpr, tpr))
        })
        .collect();
    if pts.len() >= 2 && pts.first().is_some_and(|a| pts.last().is_some_and(|b| a.0 > b.0)) {
        pts.reverse();
    }
    pts
}

fn resolve_roc_auc_scalar(res: &ResultSheet, curve_ds_idx: usize, single_roc_curve: bool) -> Option<f64> {
    res.scalars
        .iter()
        .find(|s| s.data_set_index == Some(curve_ds_idx) && is_roc_auc_scalar_key(&s.key) && s.value.is_finite())
        .or_else(|| res.scalars.iter().find(|s| s.data_set_index.is_none() && is_roc_auc_scalar_key(&s.key) && s.value.is_finite()))
        .or_else(|| single_roc_curve.then(|| res.scalars.iter().find(|s| is_roc_auc_scalar_key(&s.key) && s.value.is_finite())).flatten())
        .map(|s| s.value)
}

fn compute_roc_from_samples(controls: &[f64], cases: &[f64], warnings: &mut Vec<ChartWarning>) -> Option<(Vec<(f64, f64)>, f64)> {
    match roc_curve_analysis(controls, cases, RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95) {
        Ok(res) => Some((res.points.into_iter().map(|p| (p.one_minus_specificity, p.sensitivity)).collect(), res.auc)),
        Err(err) => {
            warnings.push(ChartWarning::new("roc_computation_failed", format!("ROC curve computation skipped: {err}")));
            None
        }
    }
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

fn extract_roc_data(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<(Vec<(f64, f64)>, f64)> {
    let ds_idx = graph.spec.series.first().map_or(0, |s| s.data_set_index);
    let roc_res =
        find_matching_result_where_checked(graph, doc, warnings, |r| r.fitted_curves.iter().any(|fc| fc.equation_id.eq_ignore_ascii_case("ROC")))
            .or_else(|| find_matching_result_where_checked(graph, doc, warnings, |r| find_roc_coords_tab(r).is_some()))
            .or_else(|| find_matching_result_where_checked(graph, doc, warnings, |r| is_roc_or_logistic_analysis(&r.analysis.kind)));

    if let Some(res) = roc_res {
        let roc_curves: Vec<&FittedCurveOverlay> = res.fitted_curves.iter().filter(|fc| fc.equation_id.eq_ignore_ascii_case("ROC")).collect();
        if let Some(curve) = roc_curves.iter().copied().find(|fc| fc.data_set_index == ds_idx).or_else(|| roc_curves.first().copied()) {
            let mut pts: Vec<(f64, f64)> = curve.points.iter().filter(|p| p.x.is_finite() && p.y.is_finite()).map(|p| (p.x, p.y)).collect();
            if pts.len() >= 2 {
                if pts.first().is_some_and(|a| pts.last().is_some_and(|b| a.0 > b.0)) {
                    pts.reverse();
                }
                let auc = resolve_roc_auc_scalar(res, curve.data_set_index, roc_curves.len() == 1).unwrap_or_else(|| trapezoidal_auc(&pts));
                return Some((pts, auc));
            }
        }
        if let Some(tab) = find_roc_coords_tab(res) {
            let pts = extract_roc_points_from_tab(tab);
            if pts.len() >= 2 {
                let auc = resolve_roc_auc_scalar(res, ds_idx, true).unwrap_or_else(|| trapezoidal_auc(&pts));
                return Some((pts, auc));
            }
        }
        if is_roc_or_logistic_analysis(&res.analysis.kind) {
            warnings.push(ChartWarning::new("missing_roc_overlay", format!("logistic/ROC result sheet '{}' contains no ROC curve overlay", res.id)));
            return None;
        }
    }

    // Never silently fall through to raw XY `(Dose, {0,1})` data when a matching logistic/ROC
    // analysis result failed or lacks an `"ROC"` overlay (`AUD-13-06`).
    if raw_matching_results(graph, doc).iter().any(|r| is_roc_or_logistic_analysis(&r.analysis.kind)) {
        return None;
    }

    let ds = resolve_source_data_sheet_checked(graph, doc, warnings)?;
    match &ds.archetype {
        TableArchetype::Column(col) if col.data_sets.len() >= 2 => {
            let s_cols = series_cols_for_sheet(graph, &ds.id, col.data_sets.len());
            let (c0, c1) = match s_cols.as_slice() {
                [a, b, ..] => (*a, *b),
                _ => (0, 1),
            };
            let controls: Vec<f64> = col.data_sets.get(c0)?.cells.iter().filter_map(|s| s.first().and_then(|c| c.active_number())).collect();
            let cases: Vec<f64> = col.data_sets.get(c1)?.cells.iter().filter_map(|s| s.first().and_then(|c| c.active_number())).collect();
            compute_roc_from_samples(&controls, &cases, warnings)
        }
        TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 2 => {
            let (xi, yi) = graph.spec.multivariate.as_ref().map_or_else(
                || match series_cols_for_sheet(graph, &ds.id, mv.variables.len()).as_slice() {
                    [a, b, ..] => (*a, *b),
                    _ => (0, 1),
                },
                |m| (m.x_column, m.y_column),
            );
            let (Some(c0), Some(c1)) = (mv.variables.get(xi), mv.variables.get(yi)) else { return None };
            if c0.role == VariableRole::Categorical || c1.role == VariableRole::Categorical {
                let (cat_col, score_col) = if c0.role == VariableRole::Categorical { (c0, c1) } else { (c1, c0) };
                let levels = column_categorical_levels(cat_col, None);
                if levels.len() >= 2 {
                    let mut controls = Vec::new();
                    let mut cases = Vec::new();
                    for r in 0..mv.row_count() {
                        if let (Some(tok), Some(sc)) = (cell_token(cat_col, r), score_col.cells.get(r).and_then(|c| c.active_number())) {
                            if levels.first().is_some_and(|l| l == &tok) {
                                controls.push(sc);
                            } else if levels.get(1).is_some_and(|l| l == &tok) {
                                cases.push(sc);
                            }
                        }
                    }
                    if !controls.is_empty() && !cases.is_empty() {
                        return compute_roc_from_samples(&controls, &cases, warnings);
                    }
                }
            }
            let controls: Vec<f64> = c0.cells.iter().filter_map(|c| c.active_number()).collect();
            let cases: Vec<f64> = c1.cells.iter().filter_map(|c| c.active_number()).collect();
            compute_roc_from_samples(&controls, &cases, warnings)
        }
        TableArchetype::Xy(xy) => {
            let mut pts: Vec<(f64, f64)> = xy.active_xy_pairs(ds_idx).into_iter().filter(|(x, y)| x.is_finite() && y.is_finite()).collect();
            if pts.len() < 2 {
                return None;
            }
            if !pts.iter().all(|&(x, y)| (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)) {
                warnings.push(ChartWarning::new(
                    "invalid_roc_xy_coordinates",
                    "XY ROC plot requires pre-computed (1 - Specificity, Sensitivity) coordinates in [0, 1] or a logistic/ROC analysis result",
                ));
                return None;
            }
            pts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
            let auc = trapezoidal_auc(&pts);
            Some((pts, auc))
        }
        _ => None,
    }
}

fn trapezoidal_auc(pts: &[(f64, f64)]) -> f64 {
    let mut auc = 0.0;
    for win in pts.windows(2) {
        if let (Some(&(x0, y0)), Some(&(x1, y1))) = (win.first(), win.get(1)) {
            auc += (x1 - x0) * 0.5 * (y0 + y1);
        }
    }
    crate::clamp_f64_safe(auc, 0.0, 1.0)
}

// 2e. Forest Plot (OR/HR CIs + Diamond Pooled Estimate)

pub(super) struct ForestEntry {
    pub(super) label: String,
    pub(super) estimate: f64,
    pub(super) lower: f64,
    pub(super) upper: f64,
    pub(super) lower_open: bool,
    pub(super) upper_open: bool,
    pub(super) is_pooled: bool,
    pub(super) is_point_only: bool,
    pub(super) is_unavailable: bool,
    pub(super) is_dimmed: bool,
    pub(super) right_text_override: Option<String>,
}

impl ForestEntry {
    fn interval(label: String, estimate: f64, lower: f64, upper: f64, lower_open: bool, upper_open: bool, is_pooled: bool) -> Self {
        Self {
            label,
            estimate,
            lower,
            upper,
            lower_open,
            upper_open,
            is_pooled,
            is_point_only: false,
            is_unavailable: false,
            is_dimmed: false,
            right_text_override: None,
        }
    }
}

/// Whether an axis title names a ratio measure (`Odds ratio`, `HR (log scale)`). The logarithm of a
/// ratio (`Log odds ratio`, `ln(HR)`) is additive around zero and is not one.
pub(super) fn title_implies_ratio_scale(title: &str) -> bool {
    let mut tokens = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).peekable();
    while let Some(tok) = tokens.next() {
        let lower = tok.to_ascii_lowercase();
        let names_axis_scale = tokens.peek().is_some_and(|next| next.eq_ignore_ascii_case("scale") || next.eq_ignore_ascii_case("axis"));
        if matches!(lower.as_str(), "log" | "ln" | "log2" | "log10" | "loge" | "logarithm") && !names_axis_scale {
            return false;
        }
        if matches!(tok, "OR" | "HR" | "RR") || matches!(lower.as_str(), "ratio" | "odds" | "hazard") {
            return true;
        }
    }
    false
}

/// Whether a forest-plot row label names a pooled summary rather than a study: it says so
/// (`pooled`, `overall`, ...) and, outside parentheses, uses only words that describe an estimate
/// (`Pooled RR`, `Random effects (pooled)`), unlike `Pooled cohort 2019`. `Total` counts only on its
/// own, because a `Total effect` row belongs to a mediation analysis.
fn is_explicit_pooled_label(label: &str) -> bool {
    const POOLED: [&str; 3] = ["pooled", "overall", "summary"];
    #[rustfmt::skip]
    const ESTIMATE: [&str; 28] = [
        "estimate", "estimates", "effect", "effects", "size", "result", "fixed", "random", "common", "model", "mean", "difference",
        "standardized", "weighted", "odds", "risk", "hazard", "rate", "ratio", "or", "rr", "hr", "md", "smd", "fe", "re", "meta", "analysis",
    ];
    let lower = label.trim().to_ascii_lowercase();
    if lower.starts_with("pooled:") || lower.starts_with("overall:") {
        return true;
    }
    let words = |text: &str| text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let outside = words(lower.split('(').next().unwrap_or_default());
    outside == ["total"]
        || (outside.iter().all(|w| POOLED.contains(&w.as_str()) || ESTIMATE.contains(&w.as_str()))
            && words(&lower).iter().any(|w| POOLED.contains(&w.as_str())))
}

struct ForestExtracted {
    entries: Vec<ForestEntry>,
    is_covariate_regression: bool,
    is_contrast_family: bool,
    is_ratio_scale: bool,
    /// Estimates are differences of natural logarithms.
    is_log_difference: bool,
    confidence: ConfidenceLevel,
    /// `true` when `confidence` is an assumed 95% (raw data tables carry no interval level).
    confidence_assumed: bool,
    /// `true` when at least one row was omitted for having a zero-width / rounding-only CI.
    omitted_zero_width_ci: bool,
    coverage: Option<curvebook_doc::IntervalCoverage>,
    is_fdr: bool,
    is_unadjusted: bool,
    disclosure_label: Option<String>,
    /// Title of the estimate column of a raw table when it names a ratio (`Hazard ratio`).
    ratio_column: Option<String>,
}

pub(in crate::multivariate_layout) fn compile_forest_plot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let mut extracted = extract_forest_entries(graph, doc, &mut scene.warnings);
    if extracted.entries.is_empty() {
        return emit_empty_diagnostic(scene, "empty_forest", "no effect estimates & confidence intervals for forest plot");
    }

    let is_ratio = match graph.spec.forest_ratio_scale {
        Some(explicit_ratio) => explicit_ratio,
        None => {
            let x_scale_init = graph.spec.x_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
            let is_log_init = matches!(x_scale_init, AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln);
            let title_implies_ratio = title_implies_ratio_scale(&graph.spec.x_axis.title);
            // A value at or below zero cannot be a ratio, whatever its column is called.
            let column_implies_ratio = graph.spec.forest_ratio_from_title
                && extracted.ratio_column.is_some()
                && extracted.entries.iter().all(|e| e.estimate > 0.0 && e.lower > 0.0 && e.upper > 0.0);
            is_log_init || extracted.is_ratio_scale || title_implies_ratio || column_implies_ratio
        }
    };
    if let Some(title) = extracted.ratio_column.take().filter(|_| !is_ratio && graph.spec.forest_ratio_scale.is_none()) {
        let message = format!(
            "'{title}' sounds like a ratio, but the figure treats it as a difference (no effect = 0); turn on the ratio scale if it is a ratio"
        );
        scene.warnings.push(ChartWarning::new("forest_ratio_read_as_difference", message));
    }
    let available = || extracted.entries.iter().filter(|e| !e.is_unavailable);
    let all_positive = available().all(|e| (e.lower_open || e.lower > 0.0) && e.estimate > 0.0 && (e.upper_open || e.upper > 0.0));
    let any_negative = available().any(|e| (!e.lower_open && e.lower < 0.0) || e.estimate < 0.0 || (!e.upper_open && e.upper < 0.0));
    let mut working_graph = graph.clone();
    if is_ratio
        && let [seg] = working_graph.spec.x_axis.segments.as_mut_slice()
        && seg.scale == AxisScale::Linear
        && seg.min.is_none()
        && seg.max.is_none()
        && all_positive
    {
        seg.scale = AxisScale::Log10;
    }
    let ci_pct_raw = format!("{:.2}", extracted.confidence.percent());
    let ci_pct = curvebook_math::format::trim_decimal_trailing_zeros(&ci_pct_raw);
    let default_x_title = super::contrast_forest::default_forest_x_title(
        is_ratio,
        extracted.coverage,
        extracted.is_fdr,
        extracted.is_unadjusted,
        extracted.is_contrast_family,
        extracted.is_log_difference,
        ci_pct,
    );
    let working_graph = apply_default_axis_titles(&working_graph, default_x_title, "", true);
    let graph = &working_graph;

    let x_scale = graph.spec.x_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
    let is_log = matches!(x_scale, AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln);
    // A ratio of exactly 0 (a group without events) keeps the axis linear, but "no effect" is still 1.
    let ref_x: f64 = if is_log || (is_ratio && !any_negative) { 1.0 } else { 0.0 };

    maybe_append_pooled_forest_entry(&mut extracted, graph, is_log || (all_positive && is_ratio), &mut scene.warnings);
    let disclosure_label = extracted.disclosure_label.take();
    let entries = extracted.entries;

    let x_bounds = forest_x_bounds(&entries, graph, ref_x, is_log);

    let style = crate::resolve_figure_style(doc, &graph.spec);
    let ci_labels: Vec<String> = entries
        .iter()
        .map(|e| {
            if let Some(ref text) = e.right_text_override {
                return text.clone();
            }
            let lo_s = if e.lower_open { String::from("-\u{221E}") } else { format_diag_compact_value(e.lower) };
            let hi_s = if e.upper_open { String::from("+\u{221E}") } else { format_diag_compact_value(e.upper) };
            format!("{} [{lo_s}, {hi_s}]", format_diag_compact_value(e.estimate))
        })
        .collect();
    let max_ci_w = ci_labels.iter().map(|s| text_metrics(s, style.dense_pt, typography).width_pt).fold(0.0_f64, f64::max);
    let max_lbl_w = entries
        .iter()
        .map(|e| {
            let mut rich = RichText::plain(&e.label);
            if e.is_pooled {
                for sp in &mut rich.spans {
                    sp.weight = curvebook_text::SpanWeight::Bold;
                }
            }
            curvebook_text::measure_text_pt_with_typography(&rich, style.tick_pt, typography, None).width_pt
        })
        .fold(0.0_f64, f64::max);
    let empty_cat_y: [(f64, String); 0] = [];
    let (x_axis, y_axis, _) = layout_and_render_segmented_chrome(
        scene,
        graph,
        doc,
        &SegmentedFrameSpec {
            x_bounds,
            y_bounds: (0.0, entries.len() as f64),
            y2_bounds: None,
            cat_x: None,
            cat_y: Some(&empty_cat_y),
            margins: PlotMarginConfig {
                extra_left_pt: crate::clamp_f64_safe(max_lbl_w + 10.0, 32.0, crate::clamp_f64_safe(scene.width_pt * 0.38, 80.0, 160.0)),
                extra_right_pt: if max_ci_w > 0.0 {
                    crate::clamp_f64_safe(max_ci_w + 14.0, 56.0, crate::clamp_f64_safe(scene.width_pt * 0.36, 56.0, 150.0))
                } else {
                    0.0
                },
                has_legend: false,
                suppress_y_axis_labels: true,
                ..PlotMarginConfig::default()
            },
        },
        typography,
    );

    let r = scene.plot_rect_pt;
    let user_has_ref_line = graph.spec.x_axis.additional_ticks.iter().any(|t| t.draw_gridline && (t.value - ref_x).abs() <= 1e-9)
        || graph.spec.x_axis.thresholds.iter().any(|t| (t.value - ref_x).abs() <= 1e-9);
    if !user_has_ref_line {
        emit_vertical_ref_line(scene, &x_axis, &y_axis, ref_x, solid_stroke(Rgba8::rgb(120, 126, 134), 1.0, LineDashStyle::Dashed));
    }

    let row_h = r.height / (entries.len() as f64);
    let primary_col = graph.spec.palette.color_at(0);
    let pooled_col = graph.spec.palette.color_at(1);
    let avail_left_w = (r.x - 6.0 - 2.0).max(8.0);
    let avail_right_w = (scene.width_pt - 2.0 - (r.right() + 6.0)).max(8.0);
    let mut hidden_estimates = 0_usize;
    let mut hidden_limits = 0_usize;
    for (idx, (entry, ci_text)) in entries.iter().zip(ci_labels.iter()).enumerate() {
        let cy = r.y + ((idx as f64) + 0.5) * row_h;
        let mut raw_rich = RichText::plain(&entry.label);
        if entry.is_pooled {
            for sp in &mut raw_rich.spans {
                sp.weight = curvebook_text::SpanWeight::Bold;
            }
        }
        let raw_lbl_w = curvebook_text::measure_text_pt_with_typography(&raw_rich, style.tick_pt, typography, None).width_pt;
        let lbl_font_pt = if raw_lbl_w > avail_left_w && raw_lbl_w > 0.0 {
            crate::clamp_f64_safe(style.tick_pt * (avail_left_w / raw_lbl_w), 5.0, style.tick_pt)
        } else {
            style.tick_pt
        };
        let fitted_label = super::contrast_forest::fit_forest_text(&entry.label, entry.is_pooled, avail_left_w, lbl_font_pt, typography);
        let mut label_rich = RichText::plain(&fitted_label);
        if entry.is_pooled {
            for sp in &mut label_rich.spans {
                sp.weight = curvebook_text::SpanWeight::Bold;
            }
        }
        let (label_color, ci_color, row_primary, row_stroke) = forest_row_colors(entry.is_dimmed, primary_col);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: label_rich,
            anchor_pt: PointPt::new(r.x - 6.0, cy + 3.0),
            anchor: TextAnchor::End,
            font_size_pt: lbl_font_pt,
            rotation_deg: 0.0,
            color: label_color,
        }));

        let ci_raw_w = text_metrics(ci_text, style.dense_pt, typography).width_pt;
        let ci_font_pt = if ci_raw_w > avail_right_w && ci_raw_w > 0.0 {
            crate::clamp_f64_safe(style.dense_pt * (avail_right_w / ci_raw_w), 4.5, style.dense_pt)
        } else {
            style.dense_pt
        };
        let fitted_ci = super::contrast_forest::fit_forest_text(ci_text, false, avail_right_w, ci_font_pt, typography);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(fitted_ci),
            anchor_pt: PointPt::new(r.right() + 6.0, cy + 3.0),
            anchor: TextAnchor::Start,
            font_size_pt: ci_font_pt,
            rotation_deg: 0.0,
            color: ci_color,
        }));

        if entry.is_unavailable {
            continue;
        }
        let x_est_opt = x_axis.map_value(entry.estimate);
        hidden_estimates += usize::from(x_est_opt.is_none());
        let cut_end = |v: f64, open: bool| !open && !(is_log && v <= 0.0) && x_axis.map_value(v).is_none();
        if !entry.is_point_only {
            hidden_limits += usize::from(cut_end(entry.lower, entry.lower_open)) + usize::from(cut_end(entry.upper, entry.upper_open));
        }
        if is_log && (entry.lower <= 0.0 || entry.upper <= 0.0 || entry.estimate <= 0.0) {
            scene.warnings.push(ChartWarning::new(
                "log_axis_floor_clip",
                format!("clipped non-positive forest interval for '{}' to log axis floor", entry.label),
            ));
        }
        if is_log && entry.upper <= 0.0 {
            continue;
        }

        if entry.is_pooled {
            let dh = crate::clamp_f64_safe(row_h * 0.28, 3.5, 7.0);
            let diamond_half_h = |xv: f64| -> f64 {
                if xv <= entry.lower || xv >= entry.upper {
                    0.0
                } else if xv <= entry.estimate {
                    let denom = entry.estimate - entry.lower;
                    if denom > 0.0 { dh * ((xv - entry.lower) / denom) } else { dh }
                } else {
                    let denom = entry.upper - entry.estimate;
                    if denom > 0.0 { dh * ((entry.upper - xv) / denom) } else { dh }
                }
            };
            for seg in &x_axis.segments {
                let seg_lo = seg.domain_min.min(seg.domain_max);
                let seg_hi = seg.domain_min.max(seg.domain_max);
                if entry.upper < seg_lo || entry.lower > seg_hi {
                    continue;
                }
                let a = entry.lower.max(seg_lo);
                let b = entry.upper.min(seg_hi);
                let (Some(px_a), Some(px_b)) =
                    (seg.mapping().map_value(a, seg.span_start_pt, seg.span_end_pt), seg.mapping().map_value(b, seg.span_start_pt, seg.span_end_pt))
                else {
                    continue;
                };
                let ha = diamond_half_h(a);
                let hb = diamond_half_h(b);
                let mut upper_pts = Vec::with_capacity(3);
                let mut lower_pts = Vec::with_capacity(3);
                upper_pts.push((px_a, cy - ha));
                if ha > 0.0 {
                    lower_pts.push((px_a, cy + ha));
                }
                if entry.estimate > a
                    && entry.estimate < b
                    && let Some(px_m) = seg.mapping().map_value(entry.estimate, seg.span_start_pt, seg.span_end_pt)
                {
                    upper_pts.push((px_m, cy - dh));
                    lower_pts.push((px_m, cy + dh));
                }
                upper_pts.push((px_b, cy - hb));
                if hb > 0.0 {
                    lower_pts.push((px_b, cy + hb));
                }
                upper_pts.extend(lower_pts.into_iter().rev());
                let seg_clip = x_axis.segment_clip_rect(r, seg.segment_index);
                scene.primitives.push(ScenePrimitive::Path {
                    path: polygon_path(&upper_pts),
                    fill: Some(FillPaint::solid(pooled_col)),
                    stroke: Some(solid_stroke(Rgba8::BLACK, 0.8, LineDashStyle::Solid)),
                    clip: Some(seg_clip),
                });
            }
        } else {
            if !entry.is_point_only {
                super::contrast_forest::emit_forest_ci_whisker(scene, entry, &x_axis, r, cy, row_primary);
            }
            if let Some((seg_idx, x_est_pt)) = x_est_opt {
                let seg_clip = x_axis.segment_clip_rect(r, seg_idx);
                emit_marker(
                    &mut scene.primitives,
                    PointPt::new(x_est_pt, cy),
                    &MarkerStyle {
                        shape: MarkerShape::Square,
                        fill_mode: MarkerFillMode::Filled,
                        size_pt: 5.5,
                        fill_color: row_primary,
                        stroke_color: row_stroke,
                        stroke_width_pt: 0.6,
                    },
                    Some(seg_clip),
                );
            }
        }
    }
    warn_hidden_marks(scene, hidden_estimates, "estimate");
    warn_hidden_marks(scene, hidden_limits, "confidence limit");
    if let Some(lbl) = disclosure_label {
        super::contrast_forest::emit_comparison_disclosure_badge(scene, &lbl, typography);
    }
    Ok(())
}

fn forest_row_colors(is_dimmed: bool, primary_col: Rgba8) -> (Rgba8, Rgba8, Rgba8, Rgba8) {
    if is_dimmed {
        (
            Rgba8::rgba(0, 0, 0, 95),
            Rgba8::rgba(35, 35, 35, 95),
            Rgba8::rgba(primary_col.r, primary_col.g, primary_col.b, 95),
            Rgba8::rgba(0, 0, 0, 95),
        )
    } else {
        (Rgba8::BLACK, Rgba8::rgb(35, 35, 35), primary_col, Rgba8::BLACK)
    }
}

fn maybe_append_pooled_forest_entry(extracted: &mut ForestExtracted, graph: &GraphSheet, on_log_scale: bool, warnings: &mut Vec<ChartWarning>) {
    if !graph.spec.forest_show_pooled_diamond || extracted.entries.iter().any(|e| e.is_pooled) {
        return;
    }
    if extracted.is_contrast_family {
        if extracted.entries.len() >= 2 {
            warnings.push(ChartWarning::new(
                "pooled_diamond_suppressed_for_contrasts",
                "fixed-effect pooled summary diamond is not applicable to pairwise contrast families and was omitted",
            ));
        }
    } else if extracted.is_covariate_regression {
        if extracted.entries.len() >= 2 {
            warnings.push(ChartWarning::new(
                "pooled_diamond_suppressed_for_covariates",
                "fixed-effect pooled summary diamond is not applicable to heterogeneous regression covariates and was omitted",
            ));
        }
    } else if extracted.omitted_zero_width_ci {
        warnings.push(ChartWarning::new(
            "pooled_diamond_degenerate_ci",
            "omitted pooled fixed-effect diamond: one or more rows had a zero-width or non-finite CI",
        ));
    } else if extracted.entries.len() >= 2
        && let Some(mut pooled) = compute_pooled_forest_entry(&extracted.entries, on_log_scale, extracted.confidence, warnings)
    {
        // Raw data tables record no confidence level, so the pooled standard errors assume
        // two-sided 95% study intervals. State that on the figure itself rather than as a
        // warning, which would fire on every ordinary raw-table forest plot (`R0.36`).
        if extracted.confidence_assumed {
            pooled.label = String::from("Pooled (FE, 95% CIs assumed)");
        }
        extracted.entries.push(pooled);
    }
}

fn forest_x_bounds(entries: &[ForestEntry], graph: &GraphSheet, ref_x: f64, is_log: bool) -> (f64, f64) {
    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    for e in entries {
        for v in [e.lower, e.estimate, e.upper] {
            if v.is_finite() && (!is_log || v > 0.0) {
                x_min = x_min.min(v);
                x_max = x_max.max(v);
            }
        }
    }
    if ref_x.is_finite() && (!is_log || ref_x > 0.0) {
        x_min = x_min.min(ref_x);
        x_max = x_max.max(ref_x);
    }
    if !x_min.is_finite() || !x_max.is_finite() {
        x_min = if is_log { 0.5 } else { -1.0 };
        x_max = if is_log { 2.0 } else { 1.0 };
    }
    for tick in &graph.spec.x_axis.additional_ticks {
        if tick.value.is_finite() && (!is_log || tick.value > 0.0) {
            x_min = x_min.min(tick.value);
            x_max = x_max.max(tick.value);
        }
    }
    for thr in &graph.spec.x_axis.thresholds {
        if thr.value.is_finite() && (!is_log || thr.value > 0.0) {
            x_min = x_min.min(thr.value);
            x_max = x_max.max(thr.value);
        }
        if let Some(end_v) = thr.shade_to
            && end_v.is_finite()
            && (!is_log || end_v > 0.0)
        {
            x_min = x_min.min(end_v);
            x_max = x_max.max(end_v);
        }
    }
    if is_log {
        (x_min * 0.8, x_max * 1.25)
    } else {
        let pad = proportional_axis_pad(&graph.spec, x_min, x_max, 0.1);
        (x_min - pad, x_max + pad)
    }
}

struct ForestEntrySink<'a> {
    entries: Vec<ForestEntry>,
    warnings: &'a mut Vec<ChartWarning>,
    omitted_zero_width_ci: bool,
}

impl ForestEntrySink<'_> {
    /// Append a row with a finite, non-degenerate interval. `is_pooled` is the caller's reading of
    /// the label, since a regression covariate may be called `Total`.
    fn push_validated(&mut self, (label, is_pooled): (String, bool), est: f64, s1: f64, s2: f64) {
        let lo = s1.min(s2);
        let hi = s1.max(s2);
        if !est.is_finite() || !lo.is_finite() || !hi.is_finite() || est < lo - 1e-12 || est > hi + 1e-12 {
            self.warnings.push(ChartWarning::new(
                "invalid_forest_interval",
                format!("omitted forest row '{label}': estimate {est} lies outside [{lo}, {hi}]"),
            ));
            return;
        }
        if lo >= hi || values_equal_within_rounding(lo, hi) {
            self.omitted_zero_width_ci = true;
            self.warnings.push(ChartWarning::new(
                "invalid_forest_interval",
                format!("omitted forest row '{label}': degenerate zero-width interval [{lo}, {hi}]"),
            ));
            return;
        }
        self.entries.push(ForestEntry::interval(label, est, lo.min(est), hi.max(est), false, false, is_pooled));
    }
}

fn extract_subcolumn_forest_entries(mode: SubcolumnMode, rows: &[Vec<curvebook_doc::Cell>], row_titles: &[String], sink: &mut ForestEntrySink<'_>) {
    for (r, subs) in rows.iter().enumerate() {
        if let (Some(est), Some(s1), Some(s2)) =
            (subs.first().and_then(|c| c.active_number()), subs.get(1).and_then(|c| c.active_number()), subs.get(2).and_then(|c| c.active_number()))
        {
            let label = row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Study {}", r + 1));
            let (lo, hi) = if mode == SubcolumnMode::MeanLowHigh {
                if !est.is_finite() || !s1.is_finite() || !s2.is_finite() || s1 < 0.0 || s2 < 0.0 {
                    sink.warnings.push(ChartWarning::new(
                        "invalid_forest_interval",
                        format!("omitted forest row '{label}': negative or non-finite error delta ({s1}, {s2})"),
                    ));
                    continue;
                }
                (est - s1, est + s2)
            } else {
                (s1, s2)
            };
            let is_pooled = is_explicit_pooled_label(&label);
            sink.push_validated((label, is_pooled), est, lo, hi);
        }
    }
}

fn is_covariate_regression_kind(kind: &AnalysisKind) -> bool {
    matches!(
        kind,
        AnalysisKind::GeneralizedLinearModel(_)
            | AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. })
            | AnalysisKind::SimpleLogisticRegression(_)
            | AnalysisKind::LinearRegression(_)
            | AnalysisKind::NonlinearRegression(_)
    )
}

fn is_forest_result_sheet(res: &ResultSheet) -> bool {
    is_covariate_regression_kind(&res.analysis.kind)
        || super::contrast_forest::is_contrast_family_result(res)
        || res.tabs.iter().any(|t| {
            (t.kind == ResultTabKind::ParametersAndConfidenceIntervals || t.kind == ResultTabKind::MainSummary)
                && t.rows.iter().any(|r| r.iter().any(|c| matches!(c, ResultCell::ConfidenceInterval { .. })))
        })
}

fn is_excluded_forest_est_header(lower: &str) -> bool {
    lower.contains("ci")
        || lower.contains("likelihood")
        || lower.contains("p value")
        || lower.contains("p-value")
        || lower.contains("wald")
        || lower.contains("schoenfeld")
        || lower == "se"
        || lower.contains("std. error")
        || lower.contains("asymptotic se")
}

fn find_forest_ci_col(tab: &ResultTab, preferred_idx: Option<usize>) -> Option<usize> {
    let has_ci_cell = |col: usize| tab.rows.iter().any(|r| matches!(r.get(col), Some(ResultCell::ConfidenceInterval { .. })));
    if let Some(pref) = preferred_idx
        && has_ci_cell(pref)
    {
        return Some(pref);
    }
    let ratio_ci = tab.column_headers.iter().enumerate().position(|(idx, h)| {
        let l = h.to_ascii_lowercase();
        has_ci_cell(idx) && (l.contains("(hr)") || l.contains("(or)") || l.contains("(rr)") || l.contains("ratio"))
    });
    if ratio_ci.is_some() {
        return ratio_ci;
    }
    (0..tab.column_headers.len())
        .find(|&idx| has_ci_cell(idx))
        .or_else(|| tab.rows.iter().find_map(|r| r.iter().position(|c| matches!(c, ResultCell::ConfidenceInterval { .. }))))
}

/// Select `(estimate_col, ci_col, is_ratio_scale)` for a parameter/summary result tab so ratio
/// columns (`Hazard Ratio`, `Odds Ratio`, `Rate Ratio`) are preferred over log-scale `"beta"`
/// whenever paired with a ratio-scale CI (`GAP-02-02`).
fn select_forest_columns(tab: &ResultTab) -> (Option<usize>, Option<usize>, bool) {
    let ratio_col = tab.column_headers.iter().position(|h| {
        let l = h.to_ascii_lowercase();
        !is_excluded_forest_est_header(&l)
            && (l.contains("ratio") || l.contains("(or)") || l.contains("(hr)") || l.contains("(rr)") || l == "hr" || l == "or" || l == "rr")
    });
    if let Some(rc) = ratio_col {
        let ci_col = find_forest_ci_col(tab, Some(rc + 1));
        let ci_is_beta = ci_col.and_then(|c| tab.column_headers.get(c)).is_some_and(|h| {
            let l = h.to_ascii_lowercase();
            l.contains("beta") || l.contains("log(")
        });
        if !ci_is_beta {
            return (Some(rc), ci_col, true);
        }
    }
    let ci_col = find_forest_ci_col(tab, None);
    let est_col = tab
        .column_headers
        .iter()
        .position(|h| {
            let l = h.to_ascii_lowercase();
            !is_excluded_forest_est_header(&l) && (l.contains("estimate") || l.contains("best-fit") || l.contains("diff") || l.contains("effect"))
        })
        .or_else(|| {
            tab.column_headers.iter().position(|h| {
                let l = h.to_ascii_lowercase();
                !is_excluded_forest_est_header(&l) && (l.contains("beta") || l.contains("coef"))
            })
        })
        .or_else(|| (ci_col != Some(0)).then_some(0));
    (est_col, ci_col, false)
}

fn extract_forest_entries(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> ForestExtracted {
    let empty = ForestExtracted {
        entries: Vec::new(),
        is_covariate_regression: false,
        is_contrast_family: false,
        is_ratio_scale: false,
        is_log_difference: false,
        confidence: ConfidenceLevel::DEFAULT_95,
        confidence_assumed: true,
        omitted_zero_width_ci: false,
        coverage: None,
        is_fdr: false,
        is_unadjusted: false,
        disclosure_label: None,
        ratio_column: None,
    };
    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, is_forest_result_sheet) {
        if let Some(cf) = super::contrast_forest::extract_contrast_forest_entries(graph, res, warnings) {
            return ForestExtracted {
                entries: cf.entries,
                is_covariate_regression: false,
                is_contrast_family: true,
                is_ratio_scale: cf.is_ratio_scale,
                is_log_difference: cf.is_log_difference,
                confidence: cf.confidence,
                confidence_assumed: false,
                omitted_zero_width_ci: false,
                coverage: cf.coverage,
                is_fdr: cf.is_fdr,
                is_unadjusted: cf.is_unadjusted,
                disclosure_label: cf.disclosure_label,
                ratio_column: None,
            };
        }
        if let Some(tab) = res.tabs.iter().find(|t| t.kind == ResultTabKind::ParametersAndConfidenceIntervals || t.kind == ResultTabKind::MainSummary)
        {
            let mut sink = ForestEntrySink { entries: Vec::new(), warnings, omitted_zero_width_ci: false };
            let is_log_x = is_log_like(graph.spec.x_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale));
            let (est_col_opt, ci_col_opt, is_ratio_scale) = select_forest_columns(tab);
            for (r, row) in tab.rows.iter().enumerate() {
                let ci_cell = ci_col_opt
                    .and_then(|ci_c| match row.get(ci_c) {
                        Some(ResultCell::ConfidenceInterval { lower, upper }) => Some((*lower, *upper)),
                        _ => None,
                    })
                    .or_else(|| {
                        row.iter().find_map(|c| match c {
                            ResultCell::ConfidenceInterval { lower, upper } => Some((*lower, *upper)),
                            _ => None,
                        })
                    });
                let Some((lo_b, hi_b)) = ci_cell else {
                    continue;
                };
                let label = tab.row_labels.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Study {}", r + 1));
                let is_pooled = !is_covariate_regression_kind(&res.analysis.kind) && is_explicit_pooled_label(&label);
                let is_intercept = {
                    let t = label.trim().to_ascii_lowercase();
                    t == "(intercept)" || t == "intercept"
                };
                if is_covariate_regression_kind(&res.analysis.kind) && is_intercept && !graph.spec.forest_include_intercept {
                    continue;
                }
                let est_opt = est_col_opt.and_then(|ec| row.get(ec)).and_then(ResultCell::as_f64).filter(|v| v.is_finite());
                match (lo_b, hi_b) {
                    (curvebook_doc::CiBound::Finite(lo), curvebook_doc::CiBound::Finite(hi)) => {
                        let est = match est_opt {
                            Some(value) => value,
                            None if (is_log_x || is_ratio_scale) && lo > 0.0 && hi > 0.0 => (lo * hi).sqrt(),
                            None => 0.5 * (lo + hi),
                        };
                        sink.push_validated((label, is_pooled), est, lo, hi);
                    }
                    (curvebook_doc::CiBound::Open, curvebook_doc::CiBound::Finite(hi)) => {
                        let Some(est) = est_opt.filter(|&e| hi.is_finite() && e <= hi + 1e-12) else {
                            sink.warnings.push(ChartWarning::new(
                                "forest_open_ci",
                                format!("omitted forest row '{label}': open lower CI without valid estimate"),
                            ));
                            continue;
                        };
                        sink.warnings.push(ChartWarning::new(
                            "forest_open_ci",
                            format!("forest row '{label}' has an unbounded lower confidence limit; rendered with an open arrow"),
                        ));
                        sink.entries.push(ForestEntry::interval(label, est, est, hi.max(est), true, false, is_pooled));
                    }
                    (curvebook_doc::CiBound::Finite(lo), curvebook_doc::CiBound::Open) => {
                        let Some(est) = est_opt.filter(|&e| lo.is_finite() && e >= lo - 1e-12) else {
                            sink.warnings.push(ChartWarning::new(
                                "forest_open_ci",
                                format!("omitted forest row '{label}': open upper CI without valid estimate"),
                            ));
                            continue;
                        };
                        sink.warnings.push(ChartWarning::new(
                            "forest_open_ci",
                            format!("forest row '{label}' has an unbounded upper confidence limit; rendered with an open arrow"),
                        ));
                        sink.entries.push(ForestEntry::interval(label, est, lo.min(est), est, false, true, is_pooled));
                    }
                    (curvebook_doc::CiBound::Open, curvebook_doc::CiBound::Open) => {
                        let Some(est) = est_opt else {
                            sink.warnings.push(ChartWarning::new(
                                "forest_open_ci",
                                format!("omitted forest row '{label}': unbounded CI without finite estimate"),
                            ));
                            continue;
                        };
                        sink.warnings.push(ChartWarning::new(
                            "forest_open_ci",
                            format!("forest row '{label}' has unbounded confidence limits; rendered with open arrows"),
                        ));
                        sink.entries.push(ForestEntry::interval(label, est, est, est, true, true, is_pooled));
                    }
                    _ => {
                        sink.warnings.push(ChartWarning::new(
                            "forest_unavailable_ci",
                            format!("omitted forest row '{label}': confidence interval unavailable"),
                        ));
                    }
                }
            }
            if !sink.entries.is_empty() || sink.omitted_zero_width_ci || is_covariate_regression_kind(&res.analysis.kind) {
                return ForestExtracted {
                    entries: sink.entries,
                    is_covariate_regression: is_covariate_regression_kind(&res.analysis.kind),
                    is_contrast_family: false,
                    is_ratio_scale,
                    is_log_difference: false,
                    confidence: res.analysis.confidence_level,
                    confidence_assumed: false,
                    omitted_zero_width_ci: sink.omitted_zero_width_ci,
                    coverage: None,
                    is_fdr: false,
                    is_unadjusted: false,
                    disclosure_label: None,
                    ratio_column: None,
                };
            }
        }
    }

    // Never silently fall back to raw MultipleVariables columns (e.g. Time/Status/Dose) when a
    // linked regression/survival/forest result is pending recalculation or failed (`GAP-02-02`/`GAP-06-03`).
    if has_blocked_matching_result(graph, doc, is_forest_result_sheet) {
        return empty;
    }

    let Some(ds) = resolve_source_data_sheet_checked(graph, doc, warnings) else { return empty };
    let mut ratio_column = None;
    let mut sink = ForestEntrySink { entries: Vec::new(), warnings, omitted_zero_width_ci: false };
    match &ds.archetype {
        TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 3 => {
            let series_num_cols: Vec<usize> = series_cols_for_sheet(graph, &ds.id, mv.variables.len())
                .into_iter()
                .filter(|&i| mv.variables.get(i).is_some_and(|v| v.role != VariableRole::Label && v.role != VariableRole::Categorical))
                .collect();
            let num_cols: Vec<usize> = if series_num_cols.len() >= 3 {
                series_num_cols
            } else {
                mv.variables
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.role != VariableRole::Label && v.role != VariableRole::Categorical)
                    .map(|(i, _)| i)
                    .collect()
            };
            let lbl_col = graph
                .spec
                .multivariate
                .as_ref()
                .and_then(|m| m.label_column)
                .or_else(|| mv.variables.iter().position(|v| v.role == VariableRole::Label || v.role == VariableRole::Categorical));
            let (Some(&c_est), Some(&c_lo), Some(&c_hi)) = (num_cols.first(), num_cols.get(1), num_cols.get(2)) else {
                return empty;
            };
            super::warn_incomplete_rows(ds, &[c_est, c_lo, c_hi], sink.warnings);
            let names_ratio = mv.variables.get(c_est).is_some_and(|v| title_implies_ratio_scale(&v.title));
            ratio_column = mv.variables.get(c_est).filter(|_| names_ratio).map(|v| v.title.clone());
            for r in 0..mv.row_count() {
                if let (Some(est), Some(s1), Some(s2)) = (
                    mv.variables.get(c_est).and_then(|v| v.cells.get(r)).and_then(|c| c.active_number()),
                    mv.variables.get(c_lo).and_then(|v| v.cells.get(r)).and_then(|c| c.active_number()),
                    mv.variables.get(c_hi).and_then(|v| v.cells.get(r)).and_then(|c| c.active_number()),
                ) {
                    let label = lbl_col
                        .and_then(|lc| mv.variables.get(lc))
                        .and_then(|v| cell_token(v, r))
                        .or_else(|| mv.row_titles.get(r).filter(|s| !s.is_empty()).cloned())
                        .unwrap_or_else(|| format!("Study {}", r + 1));
                    let is_pooled = is_explicit_pooled_label(&label);
                    sink.push_validated((label, is_pooled), est, s1, s2);
                }
            }
        }
        TableArchetype::Grouped(grouped) if matches!(grouped.subcolumn_mode, SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits) => {
            let col_idx = series_cols_for_sheet(graph, &ds.id, grouped.data_sets.len()).first().copied().unwrap_or(0);
            let Some(ds_col) = grouped.data_sets.get(col_idx) else { return empty };
            extract_subcolumn_forest_entries(grouped.subcolumn_mode, &ds_col.cells, &grouped.row_titles, &mut sink);
        }
        TableArchetype::Column(col) if matches!(col.subcolumn_mode, SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits) => {
            let col_idx = series_cols_for_sheet(graph, &ds.id, col.data_sets.len()).first().copied().unwrap_or(0);
            let Some(ds_col) = col.data_sets.get(col_idx) else { return empty };
            extract_subcolumn_forest_entries(col.subcolumn_mode, &ds_col.cells, &col.row_titles, &mut sink);
        }
        TableArchetype::Column(col) if col.data_sets.len() >= 3 => {
            let s_cols = series_cols_for_sheet(graph, &ds.id, col.data_sets.len());
            let (c0, c1, c2) = match s_cols.as_slice() {
                [a, b, c, ..] => (*a, *b, *c),
                _ => (0, 1, 2),
            };
            super::warn_incomplete_rows(ds, &[c0, c1, c2], sink.warnings);
            for r in 0..col.row_count() {
                if let (Some(est), Some(s1), Some(s2)) = (
                    col.data_sets.get(c0).and_then(|d| d.cells.get(r)).and_then(|c| c.first()).and_then(|c| c.active_number()),
                    col.data_sets.get(c1).and_then(|d| d.cells.get(r)).and_then(|c| c.first()).and_then(|c| c.active_number()),
                    col.data_sets.get(c2).and_then(|d| d.cells.get(r)).and_then(|c| c.first()).and_then(|c| c.active_number()),
                ) {
                    let label = col.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Study {}", r + 1));
                    let is_pooled = is_explicit_pooled_label(&label);
                    sink.push_validated((label, is_pooled), est, s1, s2);
                }
            }
        }
        TableArchetype::Xy(xy) if matches!(xy.y_subcolumn_mode, SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits) => {
            let col_idx = series_cols_for_sheet(graph, &ds.id, xy.data_sets.len()).first().copied().unwrap_or(0);
            let Some(ds_col) = xy.data_sets.get(col_idx) else { return empty };
            extract_subcolumn_forest_entries(xy.y_subcolumn_mode, &ds_col.cells, &xy.row_titles, &mut sink);
        }
        _ => {}
    }
    ForestExtracted {
        entries: sink.entries,
        is_covariate_regression: false,
        is_contrast_family: false,
        is_ratio_scale: false,
        is_log_difference: false,
        confidence: ConfidenceLevel::DEFAULT_95,
        confidence_assumed: true,
        omitted_zero_width_ci: sink.omitted_zero_width_ci,
        coverage: None,
        is_fdr: false,
        is_unadjusted: false,
        disclosure_label: None,
        ratio_column,
    }
}

/// Inverse-variance fixed-effect pooled estimate for the forest-plot summary diamond.
///
/// Follows Borenstein, Hedges, Higgins & Rothstein (2009), *Introduction to Meta-Analysis*,
/// Wiley, ch. 11 "Fixed-Effect Model": weights `W_i = 1 / V_i`, pooled
/// `M = sum(W_i Y_i) / sum(W_i)`, `V_M = 1 / sum(W_i)`, and limits `M -/+ z_{1-alpha/2} sqrt(V_M)`.
/// Each study's standard error is recovered from its reported symmetric two-sided interval at
/// `confidence` as `SE_i = (upper - lower) / (2 z_{1-alpha/2})`; ratio measures (odds, hazard,
/// risk ratios) are pooled on the natural-log scale with `SE_i = (ln upper - ln lower) / (2 z)` and
/// back-transformed (Borenstein et al. 2009, ch. 5 "Effect Sizes Based on Binary Data").
/// Returns `None` (with a `pooled_diamond_degenerate_ci` warning for zero-width intervals) when any
/// entry is non-positive on the log scale or has a non-finite or zero-width interval.
fn compute_pooled_forest_entry(
    entries: &[ForestEntry],
    on_log_scale: bool,
    confidence: ConfidenceLevel,
    warnings: &mut Vec<ChartWarning>,
) -> Option<ForestEntry> {
    let z = norm_two_sided_isf(confidence.alpha()).unwrap_or(1.959_963_984_540_054);
    let mut sum_w = 0.0;
    let mut sum_wy = 0.0;
    for e in entries {
        if e.lower_open || e.upper_open {
            warnings.push(ChartWarning::new(
                "pooled_diamond_degenerate_ci",
                format!("omitted pooled fixed-effect diamond: entry '{}' has an unbounded CI", e.label),
            ));
            return None;
        }
        if on_log_scale && (e.estimate <= 0.0 || e.lower <= 0.0 || e.upper <= 0.0) {
            return None;
        }
        let (y, half_width) =
            if on_log_scale { (e.estimate.ln(), 0.5 * (e.upper.ln() - e.lower.ln())) } else { (e.estimate, 0.5 * (e.upper - e.lower)) };
        if !y.is_finite() || !half_width.is_finite() || half_width <= 0.0 || values_equal_within_rounding(e.lower, e.upper) {
            warnings.push(ChartWarning::new(
                "pooled_diamond_degenerate_ci",
                format!("omitted pooled fixed-effect diamond: entry '{}' has zero-width or non-finite CI", e.label),
            ));
            return None;
        }
        let se = half_width / z;
        let w = 1.0 / (se * se);
        if !w.is_finite() || w <= 0.0 {
            return None;
        }
        sum_w += w;
        sum_wy += w * y;
    }
    if !sum_w.is_finite() || sum_w <= 0.0 {
        return None;
    }
    let y_pool = sum_wy / sum_w;
    let se_pool = (1.0 / sum_w).sqrt();
    let (est, lo, hi) = if on_log_scale {
        (y_pool.exp(), (y_pool - z * se_pool).exp(), (y_pool + z * se_pool).exp())
    } else {
        (y_pool, y_pool - z * se_pool, y_pool + z * se_pool)
    };
    if !est.is_finite() || !lo.is_finite() || !hi.is_finite() {
        return None;
    }
    Some(ForestEntry::interval(String::from("Pooled (FE)"), est, lo, hi, false, false, true))
}

#[cfg(test)]
#[path = "roc_forest_tests.rs"]
mod tests;
