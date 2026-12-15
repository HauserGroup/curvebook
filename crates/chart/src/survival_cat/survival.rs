//! Kaplan-Meier survival step curves, Greenwood CI ribbons, censor ticks, and number-at-risk tables.

use curvebook_doc::{
    AnalysisKind, ErrorBarMetric, GraphSheet, GraphSpec, GraphicalDataObject, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab,
    ResultTabKind, SheetId, SurvivalAnalysisSpec, SurvivalDisplayMetric, SurvivalObservation, SurvivalStatus, TableArchetype,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_stats::survival::kaplan_meier_curve;
use curvebook_text::{RichText, measure_text_pt_with_typography, parse_markup};

use super::shared::{
    PlotMarginConfig, SegmentedFrameSpec, alpha_fill, draw_empty_open_frame, layout_and_render_segmented_chrome, path_line, path_move, polygon_path,
    resolve_fresh_data_sheet_or_upstream, solid_stroke,
};
use crate::markers::MarkerSizingMode;
use crate::scales::compute_segment_tick_values;
use crate::scales::{LegendEntry, LegendPlacement, render_legend_with_placement};
use crate::scene::{
    ChartError, ChartScene, ChartWarning, Path2D, PlottedPointMeta, PointPt, PositionedText, RectPt, ScenePrimitive, SourceCellId, TextAnchor,
};
use crate::xy::{SegmentedAxis, format_point_value};

// ============================================================================
// 1. Kaplan-Meier Survival Graph (Step Curve + CI Ribbon + Censors + At-Risk)
// ============================================================================

struct KmCurveData {
    sheet_id: Option<SheetId>,
    col_index: usize,
    label: String,
    color: Rgba8,
    stroke_width_pt: f64,
    show_censored_ticks: bool,
    show_greenwood_ci: bool,
    ci_dashed: bool,
    display_metric: SurvivalDisplayMetric,
    staircase: bool,
    error_display: Option<ErrorBarMetric>,
    n_total: usize,
    steps: Vec<KmPointStep>,
    censored_times: Vec<(f64, Option<usize>, usize)>,
    excluded_times: Vec<f64>,
    observations: Vec<SurvivalObservation>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct KmPointStep {
    pub(super) time: f64,
    pub(super) survival: f64,
    greenwood_se: f64,
    ci_lower: f64,
    ci_upper: f64,
    n_at_risk_before: usize,
}

#[derive(Debug, Clone)]
struct KmResolvedStyle {
    color: Rgba8,
    stroke_width_pt: f64,
    show_censored_ticks: bool,
    show_greenwood_ci: bool,
    ci_dashed: bool,
    display_metric: SurvivalDisplayMetric,
    staircase: bool,
    error_display: Option<ErrorBarMetric>,
    legend_label: Option<String>,
}

pub(super) fn compile_survival(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let cohorts = extract_km_cohorts(graph, doc, &mut scene.warnings);
    if cohorts.is_empty() {
        scene.warnings.push(ChartWarning::new("empty_survival_data", "no survival cohort observations or result curves available"));
        draw_empty_open_frame(scene);
        return Ok(());
    }

    let y_auto_max =
        cohorts.iter().map(|c| km_cohort_y_scale(&graph.spec, c.display_metric)).filter(|v| v.is_finite()).fold(0.0_f64, f64::max).max(1.0);
    let max_time = cohorts
        .iter()
        .flat_map(|c| c.steps.iter().map(|s| s.time).chain(c.censored_times.iter().map(|&(t, _, _)| t)))
        .filter(|t| t.is_finite())
        .fold(1.0_f64, f64::max)
        .max(1.0);

    let show_nar = graph.spec.survival_number_at_risk && cohorts.iter().any(|c| c.n_total > 0 || !c.observations.is_empty());
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let extra_bottom = if show_nar { 20.0 + (cohorts.len() as f64) * 13.0 } else { 0.0 };
    let (extra_left_pt, min_left_pt) = if show_nar {
        if legacy_v1 {
            let max_w = cohorts
                .iter()
                .map(|c| measure_text_pt_with_typography(&RichText::plain(c.label.as_str()), 8.0, typography, None).width_pt + 10.0)
                .fold(0.0_f64, f64::max);
            ((max_w - 36.0).max(0.0), 0.0)
        } else {
            let heading_w = measure_text_pt_with_typography(&parse_markup("<b>Number at risk</b>"), style.survival_nar_pt, typography, None).width_pt;
            let max_w = cohorts
                .iter()
                .map(|c| measure_text_pt_with_typography(&RichText::plain(c.label.as_str()), style.survival_nar_pt, typography, None).width_pt)
                .fold(heading_w, f64::max);
            (0.0, max_w + 24.0)
        }
    } else {
        (0.0, 0.0)
    };

    let info_id = doc.paired_info_sheet_id(&graph.spec.primary_source_sheet_id);
    let legend_box_width_pt =
        crate::scales::auto_legend_box_width_pt(&graph.spec.legend, cohorts.iter().map(|c| c.label.as_str()), doc, info_id, typography);
    let (x_axis, y_axis, _) = layout_and_render_segmented_chrome(
        scene,
        graph,
        doc,
        &SegmentedFrameSpec {
            x_bounds: (0.0, max_time * 1.05),
            y_bounds: (0.0, y_auto_max),
            y2_bounds: None,
            cat_x: None,
            cat_y: None,
            margins: PlotMarginConfig {
                extra_bottom_pt: extra_bottom,
                extra_left_pt,
                min_left_pt,
                has_legend: !cohorts.is_empty(),
                legend_box_width_pt,
                ..PlotMarginConfig::default()
            },
        },
        typography,
    );

    let r = scene.plot_rect_pt;
    let mut legend_entries = Vec::with_capacity(cohorts.len());
    let draw_excluded = crate::should_draw_excluded_points(&graph.spec);
    let excl_marker = crate::excluded_point_marker_style(style.marker_diameter_pt);
    let mut direct_candidates = Vec::with_capacity(cohorts.len());
    for (idx, cohort) in cohorts.iter().enumerate() {
        let cohort_scale = km_cohort_y_scale(&graph.spec, cohort.display_metric);
        draw_single_km_cohort(scene, cohort, &x_axis, &y_axis, cohort_scale, legacy_v1);
        if draw_excluded && !cohort.excluded_times.is_empty() {
            for &t in &cohort.excluded_times {
                if !t.is_finite() {
                    continue;
                }
                let y_val = transform_km_value(eval_km_at(&cohort.steps, t, cohort.staircase), cohort.display_metric, cohort_scale);
                if let (Some((_, px)), Some((_, py))) = (x_axis.map_value(t), y_axis.map_value(y_val)) {
                    crate::markers::emit_marker(&mut scene.primitives, PointPt::new(px, py), &excl_marker, Some(r));
                }
            }
        }
        if let Some(end_pt) = km_cohort_right_end_pt(cohort, &x_axis, &y_axis, cohort_scale) {
            direct_candidates.push(crate::scales::direct_labels::DirectLabelCandidate {
                series_index: idx,
                label: cohort.label.clone(),
                end_pt,
                color: cohort.color,
                user_offset_pt: graph.spec.series.get(idx).and_then(|s| s.direct_label_offset_pt),
            });
        }
        legend_entries.push(LegendEntry::line(cohort.label.clone(), cohort.color, LineDashStyle::Solid));
    }

    if show_nar {
        draw_number_at_risk_table(scene, r, &cohorts, &x_axis, &style, typography);
    }
    let direct_placed = direct_candidates.len() == cohorts.len()
        && crate::scales::direct_labels::try_place_and_render_direct_labels(scene, &graph.spec, doc, info_id, &style, &direct_candidates, typography);
    if !direct_placed {
        let _ = render_legend_with_placement(
            &graph.spec.legend,
            &legend_entries,
            doc,
            info_id,
            LegendPlacement { outside_right: true, marker_sizing: MarkerSizingMode::from_profile(style.profile), ..Default::default() },
            scene,
            typography,
        );
    }
    Ok(())
}

fn km_cohort_right_end_pt(cohort: &KmCurveData, x_axis: &SegmentedAxis, y_axis: &SegmentedAxis, scale_pct: f64) -> Option<PointPt> {
    let last_step = cohort.steps.last()?;
    let max_cens = cohort.censored_times.iter().map(|&(t, _, _)| t).filter(|t| t.is_finite()).max_by(f64::total_cmp);
    let tail_t = max_cens.map_or(last_step.time, |mc| mc.max(last_step.time));
    let tail_y = transform_km_value(last_step.survival, cohort.display_metric, scale_pct);
    if let (Some((_, px)), Some((_, py))) = (x_axis.map_value(tail_t), y_axis.map_value(tail_y)) {
        return Some(PointPt::new(px, py));
    }
    if let (Some((_, px)), Some((_, py))) = (x_axis.map_value(last_step.time), y_axis.map_value(tail_y)) {
        return Some(PointPt::new(px, py));
    }
    None
}

fn survival_y_scale_factor(spec: &GraphSpec) -> f64 {
    let seg_max = spec.y_axis.segments.first().and_then(|s| s.max);
    let title_low = spec.y_axis.title.to_ascii_lowercase();
    if seg_max.is_some_and(|m| m > 1.5) || title_low.contains('%') || title_low.contains("percent") { 100.0 } else { 1.0 }
}

fn km_cohort_y_scale(spec: &GraphSpec, metric: SurvivalDisplayMetric) -> f64 {
    match metric {
        SurvivalDisplayMetric::FractionSurvival => 1.0,
        SurvivalDisplayMetric::PercentCumulativeEvent => 100.0,
        SurvivalDisplayMetric::PercentSurvival => survival_y_scale_factor(spec),
    }
}

fn transform_km_value(surv: f64, metric: SurvivalDisplayMetric, scale_pct: f64) -> f64 {
    match metric {
        SurvivalDisplayMetric::PercentCumulativeEvent => (1.0 - surv) * scale_pct,
        SurvivalDisplayMetric::PercentSurvival | SurvivalDisplayMetric::FractionSurvival => surv * scale_pct,
    }
}

fn transform_km_ci(ci_lo: f64, ci_hi: f64, metric: SurvivalDisplayMetric, scale_pct: f64) -> (f64, f64) {
    match metric {
        SurvivalDisplayMetric::PercentCumulativeEvent => ((1.0 - ci_hi) * scale_pct, (1.0 - ci_lo) * scale_pct),
        SurvivalDisplayMetric::PercentSurvival | SurvivalDisplayMetric::FractionSurvival => (ci_lo * scale_pct, ci_hi * scale_pct),
    }
}

fn is_survival_result_for(res: &ResultSheet, primary: &SheetId) -> bool {
    res.analysis.source_sheet_id.as_ref() == Some(primary)
        && (matches!(res.analysis.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }))
            || (matches!(res.analysis.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. }))
                && (!res.fitted_curves.is_empty()
                    || res.tabs.iter().any(|t| matches!(t.id.as_str(), "cox-profile-survival" | "cox-baseline-survival")))))
}

fn extract_km_cohorts(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Vec<KmCurveData> {
    let primary = &graph.spec.primary_source_sheet_id;
    if let Some(res) = doc.result_sheet(primary) {
        if matches!(res.status, ResultStatus::Failed { .. }) {
            warnings
                .push(ChartWarning::new("failed_result_sheet", format!("survival result sheet '{}' failed; omitted failed result curves", res.id)));
            return Vec::new();
        }
        if !res.has_displayable_output() {
            warnings.push(ChartWarning::new(
                "pending_analysis_result",
                format!("survival result sheet '{}' is pending recalculation; omitted stale result curves", res.id),
            ));
            return Vec::new();
        }
        if !res.fitted_curves.is_empty() || matches!(res.analysis.kind, AnalysisKind::Survival(_)) {
            return build_km_from_result_sheet(graph, res);
        }
    }

    let km_result = doc
        .result_sheets
        .iter()
        .find(|r| {
            r.analysis.source_sheet_id.as_ref() == Some(primary)
                && r.has_displayable_output()
                && matches!(r.analysis.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }))
        })
        .or_else(|| {
            doc.result_sheets.iter().find(|r| {
                r.analysis.source_sheet_id.as_ref() == Some(primary)
                    && r.has_displayable_output()
                    && matches!(r.analysis.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. }))
                    && (!r.fitted_curves.is_empty()
                        || r.tabs.iter().any(|t| matches!(t.id.as_str(), "cox-profile-survival" | "cox-baseline-survival")))
            })
        });
    if km_result.is_none() {
        if let Some(failed) = doc.result_sheets.iter().find(|r| is_survival_result_for(r, primary) && matches!(r.status, ResultStatus::Failed { .. }))
        {
            warnings.push(ChartWarning::new(
                "failed_result_sheet",
                format!("survival result sheet '{}' failed; fell back to raw survival table", failed.id),
            ));
        } else if let Some(pending) = doc.result_sheets.iter().find(|r| is_survival_result_for(r, primary) && !r.has_displayable_output()) {
            warnings.push(ChartWarning::new(
                "pending_analysis_result",
                format!("survival result sheet '{}' is pending recalculation; omitted stale result curves", pending.id),
            ));
        }
    }

    if let Some(ds) = resolve_fresh_data_sheet_or_upstream(doc, primary, warnings)
        && let TableArchetype::Survival(surv) = &ds.archetype
    {
        return build_km_from_survival_table(graph, &ds.id, surv, km_result, warnings);
    }

    if let Some(res) = km_result {
        return build_km_from_result_sheet(graph, res);
    }

    Vec::new()
}

fn km_series_style(graph: &GraphSheet, data_set_idx: usize, fallback_idx: usize) -> KmResolvedStyle {
    let default_col = graph.spec.palette.color_at(fallback_idx);
    let series = graph.spec.series.iter().find(|s| s.data_set_index == data_set_idx).or_else(|| graph.spec.series.get(fallback_idx));
    if let Some(s) = series {
        if let GraphicalDataObject::KaplanMeierStep {
            line_color,
            stroke_width_pt,
            show_censored_ticks,
            show_greenwood_ci,
            ci_dashed,
            display_metric,
            staircase,
            error_display,
        } = s.gdo
        {
            return KmResolvedStyle {
                color: line_color,
                stroke_width_pt,
                show_censored_ticks,
                show_greenwood_ci,
                ci_dashed,
                display_metric,
                staircase,
                error_display,
                legend_label: s.legend_label.clone(),
            };
        }
        return KmResolvedStyle {
            color: default_col,
            stroke_width_pt: 1.8,
            show_censored_ticks: true,
            show_greenwood_ci: true,
            ci_dashed: false,
            display_metric: SurvivalDisplayMetric::default(),
            staircase: true,
            error_display: None,
            legend_label: s.legend_label.clone(),
        };
    }
    KmResolvedStyle {
        color: default_col,
        stroke_width_pt: 1.8,
        show_censored_ticks: true,
        show_greenwood_ci: true,
        ci_dashed: false,
        display_metric: SurvivalDisplayMetric::default(),
        staircase: true,
        error_display: None,
        legend_label: None,
    }
}

fn lookup_step_greenwood_se(computed: &[KmPointStep], time: f64, ci_lo: f64, ci_hi: f64) -> f64 {
    if let Some(exact) = computed.iter().find(|s| (s.time - time).abs() <= 1e-12) {
        return exact.greenwood_se;
    }
    ((ci_hi - ci_lo) / (2.0 * 1.959_963_984_540_054)).max(0.0)
}

fn build_km_from_survival_table(
    graph: &GraphSheet,
    sheet_id: &SheetId,
    surv: &curvebook_doc::SurvivalTable,
    km_result: Option<&ResultSheet>,
    warnings: &mut Vec<ChartWarning>,
) -> Vec<KmCurveData> {
    let indices: Vec<usize> = if graph.spec.series.is_empty() {
        (0..surv.cohorts.len()).collect()
    } else {
        graph.spec.series.iter().filter(|s| s.data_set_index < surv.cohorts.len()).map(|s| s.data_set_index).collect()
    };

    let mut out = Vec::with_capacity(indices.len());
    for (pos, &c_idx) in indices.iter().enumerate() {
        let Some(cohort_col) = surv.cohorts.get(c_idx) else { continue };
        let raw_obs = match surv.cohort_observations(c_idx) {
            Ok(obs) => obs,
            Err(err) => {
                warnings.push(ChartWarning::new(
                    "invalid_survival_cohort",
                    format!("survival cohort '{}' omitted due to invalid cell(s): {err}", cohort_col.title),
                ));
                continue;
            }
        };
        let obs = filter_finite_survival_observations(raw_obs);
        if obs.is_empty() {
            continue;
        }
        let style = km_series_style(graph, c_idx, pos);
        let label = style.legend_label.clone().unwrap_or_else(|| cohort_col.title.clone());
        let censored_times: Vec<(f64, Option<usize>, usize)> =
            obs.iter().filter(|o| o.status == SurvivalStatus::Censored).map(|o| (o.time, Some(o.row), c_idx)).collect();
        let mut excluded_times = Vec::new();
        for (row_idx, time_cell) in surv.times.iter().enumerate() {
            let Some(ev_cell) = cohort_col.cell(row_idx, 0) else { continue };
            if ev_cell.is_empty() {
                continue;
            }
            if let Some(t) = time_cell.excluded_number_value() {
                if t >= 0.0 {
                    excluded_times.push(t);
                }
            } else if ev_cell.excluded
                && let Some(t) = time_cell.active_number()
                && t >= 0.0
            {
                excluded_times.push(t);
            }
        }

        if let Some(res) = km_result
            && let Some(curve) = res.fitted_curves.iter().find(|fc| fc.data_set_index == c_idx)
            && !curve.points.is_empty()
        {
            let computed_steps = compute_km_steps_guarded(&label, &obs).map_or_else(Vec::new, |(_, s)| s);
            let steps: Vec<KmPointStep> = curve
                .points
                .iter()
                .filter(|p| p.x.is_finite() && p.y.is_finite())
                .map(|p| {
                    let ci_lo = p.ci_lower.filter(|v| v.is_finite()).unwrap_or(p.y);
                    let ci_hi = p.ci_upper.filter(|v| v.is_finite()).unwrap_or(p.y);
                    let se = lookup_step_greenwood_se(&computed_steps, p.x, ci_lo, ci_hi);
                    KmPointStep {
                        time: p.x,
                        survival: p.y,
                        greenwood_se: se,
                        ci_lower: ci_lo,
                        ci_upper: ci_hi,
                        n_at_risk_before: obs.iter().filter(|o| o.time >= p.x).count(),
                    }
                })
                .collect();
            if !steps.is_empty() {
                out.push(KmCurveData {
                    sheet_id: Some(sheet_id.clone()),
                    col_index: c_idx,
                    label,
                    color: style.color,
                    stroke_width_pt: style.stroke_width_pt,
                    show_censored_ticks: style.show_censored_ticks,
                    show_greenwood_ci: style.show_greenwood_ci,
                    ci_dashed: style.ci_dashed,
                    display_metric: style.display_metric,
                    staircase: style.staircase,
                    error_display: style.error_display,
                    n_total: obs.len(),
                    steps,
                    censored_times,
                    excluded_times,
                    observations: obs,
                });
                continue;
            }
        }

        match compute_km_steps_result(&label, &obs) {
            Ok((n_total, steps)) => {
                out.push(KmCurveData {
                    sheet_id: Some(sheet_id.clone()),
                    col_index: c_idx,
                    label,
                    color: style.color,
                    stroke_width_pt: style.stroke_width_pt,
                    show_censored_ticks: style.show_censored_ticks,
                    show_greenwood_ci: style.show_greenwood_ci,
                    ci_dashed: style.ci_dashed,
                    display_metric: style.display_metric,
                    staircase: style.staircase,
                    error_display: style.error_display,
                    n_total,
                    steps,
                    censored_times,
                    excluded_times,
                    observations: obs,
                });
            }
            Err(err) => {
                warnings.push(ChartWarning::new(
                    "invalid_survival_cohort",
                    format!("survival cohort '{}' omitted because Kaplan-Meier computation failed: {err}", cohort_col.title),
                ));
            }
        }
    }
    out
}

fn filter_finite_survival_observations(obs: Vec<curvebook_doc::SurvivalObservation>) -> Vec<curvebook_doc::SurvivalObservation> {
    obs.into_iter().filter(|o| o.time.is_finite()).collect()
}

fn compute_km_steps_result(label: &str, obs: &[curvebook_doc::SurvivalObservation]) -> Result<(usize, Vec<KmPointStep>), String> {
    let finite_obs: Vec<curvebook_doc::SurvivalObservation> = obs.iter().copied().filter(|o| o.time.is_finite()).collect();
    if finite_obs.is_empty() {
        return Err(String::from("no finite survival observations"));
    }
    let km = kaplan_meier_curve(label, &finite_obs, false, ConfidenceLevel::DEFAULT_95).map_err(|e| e.to_string())?;
    let mut steps = Vec::with_capacity(km.steps.len() + 1);
    steps.push(KmPointStep { time: 0.0, survival: 1.0, greenwood_se: 0.0, ci_lower: 1.0, ci_upper: 1.0, n_at_risk_before: km.n_total });
    for s in &km.steps {
        steps.push(KmPointStep {
            time: s.time,
            survival: s.survival,
            greenwood_se: s.greenwood_se,
            ci_lower: s.ci_lower,
            ci_upper: s.ci_upper,
            n_at_risk_before: s.n_at_risk,
        });
    }
    Ok((km.n_total, steps))
}

pub(super) fn compute_km_steps_guarded(label: &str, obs: &[curvebook_doc::SurvivalObservation]) -> Option<(usize, Vec<KmPointStep>)> {
    compute_km_steps_result(label, obs).ok()
}

fn cox_profile_label_from_tab(res: &ResultSheet, prof_idx: usize) -> String {
    if let Some(tab) = res.tabs.iter().find(|t| t.id == "cox-profile-survival") {
        let s_col = 2 * prof_idx + 2;
        if let Some(lbl) = tab.column_headers.get(s_col).and_then(|h| h.strip_suffix(" S(t)")).map(str::trim).filter(|s| !s.is_empty()) {
            return lbl.to_owned();
        }
        let h_col = 2 * prof_idx + 1;
        if let Some(lbl) = tab.column_headers.get(h_col).and_then(|h| h.strip_suffix(" H(t)")).map(str::trim).filter(|s| !s.is_empty()) {
            return lbl.to_owned();
        }
    }
    format!("Profile {}", prof_idx + 1)
}

fn result_curve_label(res: &ResultSheet, fc: &curvebook_doc::FittedCurveOverlay, idx: usize) -> String {
    if let Some(rest) = fc.equation_id.strip_prefix("cox_profile:") {
        let prof_idx = rest.trim().parse::<usize>().unwrap_or(fc.data_set_index);
        return cox_profile_label_from_tab(res, prof_idx);
    }
    match fc.equation_id.as_str() {
        "cox_baseline" => String::from("Baseline"),
        "cox_covariate" => {
            let param_tab = res.tabs.iter().find(|t| t.kind == ResultTabKind::ParametersAndConfidenceIntervals || t.id == "cox-ph");
            fc.data_set_index
                .checked_sub(1)
                .and_then(|cov_idx| param_tab.and_then(|t| t.row_labels.get(cov_idx)))
                .filter(|s| !s.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| format!("Covariate {}", fc.data_set_index))
        }
        _ => res
            .tabs
            .iter()
            .find(|t| t.kind == ResultTabKind::MainSummary)
            .and_then(|t| t.row_labels.get(idx))
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Cohort {}", fc.data_set_index + 1)),
    }
}

fn km_result_curve_style(graph: &GraphSheet, fc: &curvebook_doc::FittedCurveOverlay, idx: usize) -> KmResolvedStyle {
    // `cox_profile:{idx}` overlays carry 0-based profile indices that overlap `cox_baseline` (0)
    // and `cox_covariate` (1..=p); resolve by flat curve slot `idx` so each profile receives a
    // distinct palette color instead of colliding with `cox_baseline`.
    if fc.equation_id.starts_with("cox_profile:") {
        let default_col = graph.spec.palette.color_at(idx);
        if let Some(s) = graph.spec.series.get(idx)
            && let GraphicalDataObject::KaplanMeierStep {
                line_color,
                stroke_width_pt,
                show_censored_ticks,
                show_greenwood_ci,
                ci_dashed,
                display_metric,
                staircase,
                error_display,
            } = s.gdo
        {
            return KmResolvedStyle {
                color: line_color,
                stroke_width_pt,
                show_censored_ticks,
                show_greenwood_ci,
                ci_dashed,
                display_metric,
                staircase,
                error_display,
                legend_label: s.legend_label.clone(),
            };
        }
        return KmResolvedStyle {
            color: default_col,
            stroke_width_pt: 1.8,
            show_censored_ticks: false,
            show_greenwood_ci: false,
            ci_dashed: false,
            display_metric: SurvivalDisplayMetric::default(),
            staircase: true,
            error_display: None,
            legend_label: None,
        };
    }
    km_series_style(graph, fc.data_set_index, idx)
}

fn build_km_from_cox_profile_tab(graph: &GraphSheet, tab: &ResultTab) -> Vec<KmCurveData> {
    let time_col = tab.column_headers.iter().position(|h| h.eq_ignore_ascii_case("time")).unwrap_or(0);
    let mut surv_cols: Vec<(usize, String)> = Vec::new();
    for (ci, hdr) in tab.column_headers.iter().enumerate() {
        if ci == time_col {
            continue;
        }
        if let Some(prefix) = hdr.strip_suffix(" S(t)").or_else(|| hdr.strip_suffix(" S0(t)")) {
            let lbl = prefix.trim();
            surv_cols.push((ci, if lbl.is_empty() { String::from("Baseline") } else { lbl.to_owned() }));
        } else if hdr.to_ascii_lowercase().contains("survival") {
            surv_cols.push((ci, hdr.clone()));
        }
    }
    let mut out = Vec::with_capacity(surv_cols.len());
    for (idx, (scol, label)) in surv_cols.into_iter().enumerate() {
        let steps: Vec<KmPointStep> = tab
            .rows
            .iter()
            .filter_map(|row| {
                let t = match row.get(time_col).and_then(ResultCell::as_f64) {
                    Some(value) if value.is_finite() => value,
                    _ => return None,
                };
                let s = match row.get(scol).and_then(ResultCell::as_f64) {
                    Some(value) if value.is_finite() => value,
                    _ => return None,
                };
                Some(KmPointStep { time: t, survival: s, greenwood_se: 0.0, ci_lower: s, ci_upper: s, n_at_risk_before: 0 })
            })
            .collect();
        if steps.is_empty() {
            continue;
        }
        out.push(KmCurveData {
            sheet_id: None,
            col_index: idx,
            label,
            color: graph.spec.palette.color_at(idx),
            stroke_width_pt: 1.8,
            show_censored_ticks: false,
            show_greenwood_ci: false,
            ci_dashed: false,
            display_metric: SurvivalDisplayMetric::default(),
            staircase: true,
            error_display: None,
            n_total: 0,
            steps,
            censored_times: Vec::new(),
            excluded_times: Vec::new(),
            observations: Vec::new(),
        });
    }
    out
}

fn build_km_from_result_sheet(graph: &GraphSheet, res: &ResultSheet) -> Vec<KmCurveData> {
    let nar_tab = res.tabs.iter().find(|t| t.kind == ResultTabKind::NumberAtRisk);
    let mut out = Vec::with_capacity(res.fitted_curves.len());
    for (idx, fc) in res.fitted_curves.iter().filter(|fc| !fc.equation_id.eq_ignore_ascii_case("ROC")).enumerate() {
        let style = km_result_curve_style(graph, fc, idx);
        let canonical_label = result_curve_label(res, fc, idx);
        let label = style.legend_label.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| canonical_label.clone());
        let nar_rows = nar_tab.map_or_else(Vec::new, |tab| cohort_nar_rows(tab, res, idx, &canonical_label));
        let steps: Vec<KmPointStep> = fc
            .points
            .iter()
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .map(|p| {
                let ci_lo = p.ci_lower.filter(|v| v.is_finite()).unwrap_or(p.y);
                let ci_hi = p.ci_upper.filter(|v| v.is_finite()).unwrap_or(p.y);
                let se = ((ci_hi - ci_lo) / (2.0 * 1.959_963_984_540_054)).max(0.0);
                KmPointStep {
                    time: p.x,
                    survival: p.y,
                    greenwood_se: se,
                    ci_lower: ci_lo,
                    ci_upper: ci_hi,
                    n_at_risk_before: nar_at_time(&nar_rows, p.x).unwrap_or(0),
                }
            })
            .collect();
        if steps.is_empty() {
            continue;
        }
        let has_ci = fc
            .points
            .iter()
            .any(|p| p.x.is_finite() && p.y.is_finite() && p.ci_lower.is_some_and(f64::is_finite) && p.ci_upper.is_some_and(f64::is_finite));
        let n_total = steps.first().map_or(0, |s| s.n_at_risk_before);
        let mut censored_times = Vec::new();
        extract_censored_from_nar_rows(&nar_rows, fc.data_set_index, &mut censored_times);
        out.push(KmCurveData {
            sheet_id: None,
            col_index: fc.data_set_index,
            label,
            color: style.color,
            stroke_width_pt: style.stroke_width_pt,
            show_censored_ticks: style.show_censored_ticks,
            show_greenwood_ci: style.show_greenwood_ci && has_ci,
            ci_dashed: style.ci_dashed,
            display_metric: style.display_metric,
            staircase: style.staircase,
            error_display: style.error_display,
            n_total,
            steps,
            censored_times,
            excluded_times: Vec::new(),
            observations: Vec::new(),
        });
    }
    if out.is_empty()
        && let Some(tab) = res
            .tabs
            .iter()
            .find(|t| t.id == "cox-profile-survival")
            .or_else(|| res.tabs.iter().find(|t| t.id == "cox-baseline-survival" || t.kind == ResultTabKind::BaselineSurvival))
    {
        return build_km_from_cox_profile_tab(graph, tab);
    }
    out
}

/// One parsed `NumberAtRisk` schedule row: `(time, at_risk_before, events)`.
type NarRow = (f64, usize, usize);

fn parse_nar_row(row: &[ResultCell]) -> Option<(&str, NarRow)> {
    let Some(ResultCell::Text(lbl)) = row.first() else { return None };
    let row_t = row.get(1).and_then(ResultCell::as_f64)?;
    let risk = row.get(2).and_then(ResultCell::as_f64)?;
    let events = row.get(3).and_then(ResultCell::as_f64)?;
    if !row_t.is_finite() || !risk.is_finite() || !events.is_finite() || risk < 0.0 || events < 0.0 {
        return None;
    }
    Some((lbl.as_str(), (row_t, risk as usize, events as usize)))
}

fn same_schedule_time(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

/// Rows of the `NumberAtRisk` schedule tab belonging to fitted curve `curve_idx`.
///
/// The Kaplan-Meier producer (`curvebook_stats::survival`) writes one schedule row per curve step,
/// cohort after cohort in `fitted_curves` order, so cohort `k` occupies the rows after the steps of
/// cohorts `0..k` (each curve stores a leading `(0, 1)` point plus one point per step). That
/// positional slice is used when its labels and times agree with the curve, so two cohorts with the
/// same title never share rows. Older or hand-edited tabs fall back to label matching, split into
/// runs wherever the time stops increasing, and take the run whose rank among equally labelled
/// curves matches this curve.
fn cohort_nar_rows(tab: &ResultTab, res: &ResultSheet, curve_idx: usize, cohort_label: &str) -> Vec<NarRow> {
    let Some(fc) = res.fitted_curves.get(curve_idx) else { return Vec::new() };
    let offset: usize = res.fitted_curves.iter().take(curve_idx).map(|c| c.points.len().saturating_sub(1)).sum();
    let n_steps = fc.points.len().saturating_sub(1);
    if n_steps > 0
        && let Some(slice) = offset.checked_add(n_steps).and_then(|end| tab.rows.get(offset..end))
    {
        let positional: Option<Vec<NarRow>> = slice
            .iter()
            .zip(fc.points.iter().skip(1))
            .map(|(row, pt)| {
                let (lbl, parsed) = parse_nar_row(row)?;
                (lbl == cohort_label && same_schedule_time(parsed.0, pt.x)).then_some(parsed)
            })
            .collect();
        if let Some(rows) = positional {
            return rows;
        }
    }

    let mut runs: Vec<Vec<NarRow>> = Vec::new();
    let mut prev_matching = false;
    for row in &tab.rows {
        let Some((lbl, parsed)) = parse_nar_row(row) else { continue };
        if lbl != cohort_label {
            prev_matching = false;
            continue;
        }
        let continues_run = prev_matching && runs.last().and_then(|r| r.last()).is_some_and(|&(t_prev, _, _)| parsed.0 > t_prev);
        if continues_run {
            if let Some(run) = runs.last_mut() {
                run.push(parsed);
            }
        } else {
            runs.push(vec![parsed]);
        }
        prev_matching = true;
    }
    let rank = res.fitted_curves.iter().enumerate().take(curve_idx).filter(|(j, c)| result_curve_label(res, c, *j) == cohort_label).count();
    runs.into_iter().nth(rank).unwrap_or_default()
}

fn nar_at_time(rows: &[NarRow], t: f64) -> Option<usize> {
    rows.iter().find(|&&(row_t, _, _)| row_t >= t - 1e-9).map(|&(_, risk, _)| risk)
}

fn extract_censored_from_nar_rows(rows: &[NarRow], col_idx: usize, out: &mut Vec<(f64, Option<usize>, usize)>) {
    // Each KM schedule row i records (t_i, n_i = at_risk_before, d_i = events at t_i)
    // with recurrence n_{i+1} = n_i - d_i - c_i (and n_m = 0 after the final row m - 1).
    // Therefore c_i = n_i - d_i - n_{i+1} subjects are censored at time t_i.
    for (i, &(t_i, n_i, d_i)) in rows.iter().enumerate() {
        let next_n = rows.get(i + 1).map_or(0, |&(_, n_next, _)| n_next);
        if n_i > d_i.saturating_add(next_n) {
            out.push((t_i, None, col_idx));
        }
    }
}

fn km_stroke_clips(r: RectPt, stroke_width_pt: f64, legacy_v1: bool) -> (RectPt, RectPt) {
    if legacy_v1 { (r, r) } else { (r.expand((0.5 * stroke_width_pt + 0.5).max(1.5)), r.expand(4.0)) }
}

fn build_km_step_path(cohort: &KmCurveData, x_axis: &SegmentedAxis, y_axis: &SegmentedAxis, scale_pct: f64) -> Path2D {
    let max_cens = cohort.censored_times.iter().map(|&(t, _, _)| t).filter(|t| t.is_finite()).max_by(f64::total_cmp);
    let mut step_path = Path2D::new();
    for seg_x in &x_axis.segments {
        let seg_lo = seg_x.domain_min.min(seg_x.domain_max);
        let seg_hi = seg_x.domain_min.max(seg_x.domain_max);
        let (Some(first_all), Some(last_all)) = (cohort.steps.first(), cohort.steps.last()) else {
            continue;
        };
        let tail_hi = max_cens.map_or(last_all.time, |mc| mc.max(last_all.time));
        if tail_hi < seg_lo || first_all.time > seg_hi {
            continue;
        }

        let mut started = false;
        let mut prev_ya: Option<f64> = None;
        let mut prev_yseg: Option<usize> = None;
        if first_all.time < seg_lo {
            let y0_val = transform_km_value(eval_km_at(&cohort.steps, seg_lo, cohort.staircase), cohort.display_metric, scale_pct);
            if let (Some(x0), Some((y0_seg, y0))) = (seg_x.map_strict(seg_lo), y_axis.map_value(y0_val)) {
                path_move(&mut step_path, PointPt::new(x0, y0));
                started = true;
                prev_ya = Some(y0);
                prev_yseg = Some(y0_seg);
            }
        }
        for st in &cohort.steps {
            if st.time < seg_lo - 1e-12 || st.time > seg_hi + 1e-12 {
                continue;
            }
            let y_val = transform_km_value(st.survival, cohort.display_metric, scale_pct);
            let (Some(xb), Some((yb_seg, yb))) = (seg_x.map_strict(st.time), y_axis.map_value(y_val)) else {
                prev_ya = None;
                prev_yseg = None;
                started = false;
                continue;
            };
            if !started {
                path_move(&mut step_path, PointPt::new(xb, yb));
                started = true;
            } else if prev_yseg != Some(yb_seg) {
                // Never draw a segment across a broken Y-axis gap: finish the horizontal run in the
                // previous Y segment and restart the path inside the new one.
                if cohort.staircase
                    && let Some(ya) = prev_ya
                {
                    path_line(&mut step_path, PointPt::new(xb, ya));
                }
                path_move(&mut step_path, PointPt::new(xb, yb));
            } else {
                if cohort.staircase
                    && let Some(ya) = prev_ya
                {
                    path_line(&mut step_path, PointPt::new(xb, ya));
                }
                path_line(&mut step_path, PointPt::new(xb, yb));
            }
            prev_ya = Some(yb);
            prev_yseg = Some(yb_seg);
        }
        if tail_hi > last_all.time && last_all.time <= seg_hi {
            let last_val = transform_km_value(last_all.survival, cohort.display_metric, scale_pct);
            if let (Some(xe), Some((_, yl))) = (seg_x.map_strict(tail_hi.min(seg_hi)), y_axis.map_value(last_val)) {
                if started {
                    path_line(&mut step_path, PointPt::new(xe, yl));
                } else if let Some(xs) = seg_x.map_strict(seg_lo.max(last_all.time)) {
                    path_move(&mut step_path, PointPt::new(xs, yl));
                    path_line(&mut step_path, PointPt::new(xe, yl));
                }
            }
        }
    }
    step_path
}

fn draw_single_km_cohort(
    scene: &mut ChartScene,
    cohort: &KmCurveData,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    scale_pct: f64,
    legacy_v1: bool,
) {
    let r = scene.plot_rect_pt;
    let (stroke_clip, censor_clip) = km_stroke_clips(r, cohort.stroke_width_pt, legacy_v1);
    if cohort.steps.is_empty() {
        return;
    }

    let show_ci_band = match cohort.error_display {
        Some(ErrorBarMetric::ConfidenceInterval95) => true,
        Some(_) => false,
        None => cohort.show_greenwood_ci,
    };
    if show_ci_band {
        draw_km_ci_band(scene, r, stroke_clip, cohort, x_axis, y_axis, scale_pct);
    }

    let step_path = build_km_step_path(cohort, x_axis, y_axis, scale_pct);
    scene.primitives.push(ScenePrimitive::Path {
        path: step_path,
        fill: None,
        stroke: Some(solid_stroke(cohort.color, cohort.stroke_width_pt, LineDashStyle::Solid)),
        clip: Some(stroke_clip),
    });

    if matches!(cohort.error_display, Some(ErrorBarMetric::Sem)) {
        let se_stroke = solid_stroke(cohort.color, (cohort.stroke_width_pt * 0.75).max(0.85), LineDashStyle::Solid);
        for st in &cohort.steps {
            if st.time <= 0.0 || !st.greenwood_se.is_finite() || st.greenwood_se <= 0.0 {
                continue;
            }
            let lo_raw = (st.survival - st.greenwood_se).clamp_or_lo(0.0, 1.0);
            let hi_raw = (st.survival + st.greenwood_se).clamp_or_lo(0.0, 1.0);
            let (lo_v, hi_v) = transform_km_ci(lo_raw, hi_raw, cohort.display_metric, scale_pct);
            if let (Some((_, xp)), Some((_, yp_lo)), Some((_, yp_hi))) = (x_axis.map_value(st.time), y_axis.map_value(lo_v), y_axis.map_value(hi_v)) {
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(xp, yp_lo), PointPt::new(xp, yp_hi)),
                    fill: None,
                    stroke: Some(se_stroke),
                    clip: Some(stroke_clip),
                });
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(xp - 2.0, yp_lo), PointPt::new(xp + 2.0, yp_lo)),
                    fill: None,
                    stroke: Some(se_stroke),
                    clip: Some(stroke_clip),
                });
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(xp - 2.0, yp_hi), PointPt::new(xp + 2.0, yp_hi)),
                    fill: None,
                    stroke: Some(se_stroke),
                    clip: Some(stroke_clip),
                });
            }
        }
    }

    if let Some(sheet_id) = &cohort.sheet_id {
        for obs in &cohort.observations {
            if obs.status != SurvivalStatus::Event {
                continue;
            }
            let s_val = transform_km_value(eval_km_at(&cohort.steps, obs.time, cohort.staircase), cohort.display_metric, scale_pct);
            if let (Some((_, xe)), Some((_, ye))) = (x_axis.map_value(obs.time), y_axis.map_value(s_val)) {
                scene.plotted_points.push(PlottedPointMeta {
                    center_pt: PointPt::new(xe, ye),
                    radius_pt: 4.0,
                    source_cell: SourceCellId { sheet_id: sheet_id.clone(), row: obs.row, col: cohort.col_index, subcol: 0 },
                    series_label: cohort.label.clone(),
                    value_summary: format!("t={}, S={}", format_point_value(obs.time), format_point_value(s_val)),
                });
            }
        }
    }

    if cohort.show_censored_ticks {
        let censor_stroke = solid_stroke(cohort.color, (cohort.stroke_width_pt * 0.85).max(1.0), LineDashStyle::Solid);
        for &(tc, row_opt, col_idx) in &cohort.censored_times {
            let s_val = transform_km_value(eval_km_at(&cohort.steps, tc, cohort.staircase), cohort.display_metric, scale_pct);
            if let (Some((_, xc)), Some((_, yc))) = (x_axis.map_value(tc), y_axis.map_value(s_val)) {
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(xc, yc - 3.5), PointPt::new(xc, yc + 3.5)),
                    fill: None,
                    stroke: Some(censor_stroke),
                    clip: Some(censor_clip),
                });
                if let (Some(sheet_id), Some(row)) = (&cohort.sheet_id, row_opt) {
                    scene.plotted_points.push(PlottedPointMeta {
                        center_pt: PointPt::new(xc, yc),
                        radius_pt: 4.5,
                        source_cell: SourceCellId { sheet_id: sheet_id.clone(), row, col: col_idx, subcol: 0 },
                        series_label: cohort.label.clone(),
                        value_summary: format!("t={}, S={}", format_point_value(tc), format_point_value(s_val)),
                    });
                }
            }
        }
    }
}

/// One contiguous `(upper, lower)` CI polyline pair lying inside a single pair of Y-axis segments.
type CiRun = (Vec<(f64, f64)>, Vec<(f64, f64)>);

/// Mapped CI band edge: `(upper_segment, y_upper, lower_segment, y_lower)`.
type CiYs = (usize, f64, usize, f64);

/// Appends `xs` at the mapped CI heights to the current run, starting a new run whenever the
/// band crosses into a different pair of Y-axis segments (a band never spans a broken-axis gap).
fn push_ci_run(runs: &mut Vec<CiRun>, cur_key: &mut Option<(usize, usize)>, xs: &[f64], ys: Option<CiYs>) {
    let Some((hi_seg, y_hi, lo_seg, y_lo)) = ys else {
        *cur_key = None;
        return;
    };
    if *cur_key != Some((hi_seg, lo_seg)) || runs.is_empty() {
        runs.push((Vec::new(), Vec::new()));
        *cur_key = Some((hi_seg, lo_seg));
    }
    if let Some((up, lo)) = runs.last_mut() {
        for &x in xs {
            up.push((x, y_hi));
            lo.push((x, y_lo));
        }
    }
}

fn draw_km_ci_band(
    scene: &mut ChartScene,
    r: RectPt,
    stroke_clip: RectPt,
    cohort: &KmCurveData,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    scale_pct: f64,
) {
    let max_cens = cohort.censored_times.iter().map(|&(t, _, _)| t).filter(|t| t.is_finite()).max_by(f64::total_cmp);
    let y_dom_lo = y_axis.segments.iter().map(|s| s.domain_min.min(s.domain_max)).fold(f64::INFINITY, f64::min);
    let y_dom_hi = y_axis.segments.iter().map(|s| s.domain_min.max(s.domain_max)).fold(f64::NEG_INFINITY, f64::max);
    let map_ci_y = |ci_lo: f64, ci_hi: f64| -> Option<CiYs> {
        let (lo_v, hi_v) = transform_km_ci(ci_lo, ci_hi, cohort.display_metric, scale_pct);
        let (lo_b, hi_b) = (lo_v.min(hi_v), lo_v.max(hi_v));
        if !lo_b.is_finite() || !hi_b.is_finite() || hi_b < y_dom_lo - 1e-12 || lo_b > y_dom_hi + 1e-12 {
            return None;
        }
        let (hi_seg, y_hi, _) = y_axis.map_clamped_to_nearest(hi_b);
        let (lo_seg, y_lo, _) = y_axis.map_clamped_to_nearest(lo_b);
        Some((hi_seg, y_hi, lo_seg, y_lo))
    };

    for seg_x in &x_axis.segments {
        let seg_lo = seg_x.domain_min.min(seg_x.domain_max);
        let seg_hi = seg_x.domain_min.max(seg_x.domain_max);
        // Runs of consecutive points sharing the same Y segments; a Y-axis break starts a new run.
        let mut runs: Vec<CiRun> = Vec::new();
        let mut cur_key: Option<(usize, usize)> = None;
        if cohort.staircase {
            for win in cohort.steps.windows(2) {
                let (Some(a), Some(b)) = (win.first(), win.get(1)) else { continue };
                if b.time < seg_lo - 1e-12 || a.time > seg_hi + 1e-12 {
                    continue;
                }
                let t0 = a.time.max(seg_lo);
                let t1 = b.time.min(seg_hi);
                let (Some(xa), Some(xb)) = (seg_x.map_strict(t0), seg_x.map_strict(t1)) else {
                    continue;
                };
                push_ci_run(&mut runs, &mut cur_key, &[xa, xb], map_ci_y(a.ci_lower, a.ci_upper));
            }
        } else {
            for st in &cohort.steps {
                if st.time < seg_lo - 1e-12 || st.time > seg_hi + 1e-12 {
                    continue;
                }
                let Some(xs) = seg_x.map_strict(st.time) else { continue };
                push_ci_run(&mut runs, &mut cur_key, &[xs], map_ci_y(st.ci_lower, st.ci_upper));
            }
        }

        if let Some(last_all) = cohort.steps.last() {
            let tail_hi = max_cens.map_or(last_all.time, |mc| mc.max(last_all.time));
            if tail_hi > last_all.time && tail_hi >= seg_lo - 1e-12 && last_all.time <= seg_hi + 1e-12 {
                let t0 = last_all.time.max(seg_lo);
                let t1 = tail_hi.min(seg_hi);
                if t1 > t0
                    && let (Some(xa), Some(xb)) = (seg_x.map_strict(t0), seg_x.map_strict(t1))
                    && let Some(ys) = map_ci_y(last_all.ci_lower, last_all.ci_upper)
                {
                    // A linear band continues the open run with just the end point; a staircase band,
                    // or a tail that starts a fresh run, needs both ends of the flat segment.
                    let continues_run = cur_key == Some((ys.0, ys.2)) && !runs.is_empty();
                    if cohort.staircase || !continues_run {
                        push_ci_run(&mut runs, &mut cur_key, &[xa, xb], Some(ys));
                    } else {
                        push_ci_run(&mut runs, &mut cur_key, &[xb], Some(ys));
                    }
                }
            }
        }
        for (upper_pts, lower_pts) in runs {
            if upper_pts.is_empty() || lower_pts.is_empty() {
                continue;
            }

            if cohort.ci_dashed {
                let mut up_p = Path2D::new();
                if let Some(&(x0, y0)) = upper_pts.first() {
                    path_move(&mut up_p, PointPt::new(x0, y0));
                    for &(x, y) in upper_pts.iter().skip(1) {
                        path_line(&mut up_p, PointPt::new(x, y));
                    }
                }
                let mut lo_p = Path2D::new();
                if let Some(&(x0, y0)) = lower_pts.first() {
                    path_move(&mut lo_p, PointPt::new(x0, y0));
                    for &(x, y) in lower_pts.iter().skip(1) {
                        path_line(&mut lo_p, PointPt::new(x, y));
                    }
                }
                let dash_stroke = solid_stroke(cohort.color, 1.0, LineDashStyle::Dashed);
                scene.primitives.push(ScenePrimitive::Path { path: up_p, fill: None, stroke: Some(dash_stroke), clip: Some(stroke_clip) });
                scene.primitives.push(ScenePrimitive::Path { path: lo_p, fill: None, stroke: Some(dash_stroke), clip: Some(stroke_clip) });
            } else {
                let mut poly = Vec::with_capacity(upper_pts.len() + lower_pts.len());
                poly.extend(upper_pts);
                poly.extend(lower_pts.into_iter().rev());
                scene.primitives.push(ScenePrimitive::Path {
                    path: polygon_path(&poly),
                    fill: Some(alpha_fill(cohort.color, 46)),
                    stroke: None,
                    clip: Some(r),
                });
            }
        }
    }
}

fn eval_km_at(steps: &[KmPointStep], t: f64, staircase: bool) -> f64 {
    if !staircase && steps.len() >= 2 {
        let idx = steps.partition_point(|s| s.time <= t);
        if idx == 0 {
            return steps.first().map_or(1.0, |s| s.survival);
        }
        if idx >= steps.len() {
            return steps.last().map_or(1.0, |s| s.survival);
        }
        if let (Some(&a), Some(&b)) = (steps.get(idx - 1), steps.get(idx)) {
            let span = b.time - a.time;
            if span.abs() > 1e-12 {
                let w = ((t - a.time) / span).clamp_or_lo(0.0, 1.0);
                return a.survival + w * (b.survival - a.survival);
            }
            return b.survival;
        }
    }
    let mut current = steps.first().map_or(1.0, |s| s.survival);
    for s in steps {
        if s.time <= t + 1e-12 {
            current = s.survival;
        } else {
            break;
        }
    }
    current
}

fn truncate_nar_label(label: &str, max_w: f64, font_pt: f64, typography: &curvebook_text::ExportTypography) -> String {
    if measure_text_pt_with_typography(&RichText::plain(label), font_pt, typography, None).width_pt <= max_w {
        return label.to_owned();
    }
    let chars: Vec<char> = label.chars().collect();
    let (mut lo, mut hi) = (0_usize, chars.len());
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let cand: String = chars.iter().take(mid).copied().chain(std::iter::once('…')).collect();
        if measure_text_pt_with_typography(&RichText::plain(&cand), font_pt, typography, None).width_pt <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 { "…".to_owned() } else { chars.into_iter().take(lo).chain(std::iter::once('…')).collect() }
}

fn draw_number_at_risk_table(
    scene: &mut ChartScene,
    r: RectPt,
    cohorts: &[KmCurveData],
    x_axis: &SegmentedAxis,
    style: &crate::ResolvedFigureStyle,
    typography: &curvebook_text::ExportTypography,
) {
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let label_right_x = if legacy_v1 { r.x - 6.0 } else { r.x - 12.0 };
    let n_rows = cohorts.len();
    let avail_h = (scene.height_pt - 2.0 - r.bottom()).max(14.0);
    let default_rows_h = if n_rows > 0 { 13.0 + ((n_rows - 1) as f64) * 12.5 } else { 0.0 };
    let default_total = 40.0 + default_rows_h + (style.survival_nar_pt * 0.28).max(2.0);
    let (top_y, first_gap, row_step, font_pt) = if default_total <= avail_h {
        (r.bottom() + 40.0, 13.0, 12.5, style.survival_nar_pt)
    } else {
        let top_y = r.bottom() + 40.0_f64.min((avail_h - (n_rows as f64 + 1.0) * 6.5).max(16.0)).min((avail_h - 6.0).max(6.0));
        let rem_h = (scene.height_pt - 2.0 - top_y).max(4.0);
        let scale = (rem_h / (default_rows_h + (style.survival_nar_pt * 0.28).max(2.0)).max(1.0)).clamp_or_lo(0.35, 1.0);
        let font_pt = (style.survival_nar_pt * scale).clamp_or_lo(4.5, style.survival_nar_pt);
        let usable = (rem_h - (font_pt * 0.28).max(1.5)).max(1.0);
        let row_step = (12.5 * scale).min(usable / if n_rows > 0 { 1.04 + ((n_rows - 1) as f64) } else { 1.0 });
        (top_y, (13.0 * scale).min(row_step * 1.04), row_step, font_pt)
    };
    let max_label_w = (label_right_x - 2.0).max(8.0);
    let mut heading_rich = parse_markup("<b>Number at risk</b>");
    let mut heading_font = font_pt;
    if !legacy_v1 {
        let hw = measure_text_pt_with_typography(&heading_rich, font_pt, typography, None).width_pt;
        if hw > max_label_w && hw > 0.0 {
            heading_font = (font_pt * (max_label_w / hw)).clamp_or_lo(4.5, font_pt);
        }
        if measure_text_pt_with_typography(&heading_rich, heading_font, typography, None).width_pt > max_label_w {
            heading_rich = RichText::plain(truncate_nar_label("Number at risk", max_label_w, heading_font, typography));
        }
    }
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: heading_rich,
        anchor_pt: PointPt::new(label_right_x, top_y),
        anchor: TextAnchor::End,
        font_size_pt: heading_font,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let (mut dummy_warnings, mut tick_points) = (Vec::new(), Vec::new());
    for seg in &x_axis.segments {
        let (majors, _) = compute_segment_tick_values(seg, None, false, &mut dummy_warnings);
        for t_val in majors {
            if let Some(x_pt) = seg.map_strict(t_val)
                && x_pt >= r.x - 2.0
                && x_pt <= r.right() + 2.0
            {
                tick_points.push((t_val, x_pt));
            }
        }
    }
    if !legacy_v1 {
        for &(t_val, x_pt) in &tick_points {
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: RichText::plain(format_point_value(t_val)),
                anchor_pt: PointPt::new(x_pt, top_y),
                anchor: TextAnchor::Middle,
                font_size_pt: font_pt,
                rotation_deg: 0.0,
                color: Rgba8::rgb(70, 76, 84),
            }));
        }
    }
    for (idx, cohort) in cohorts.iter().enumerate() {
        let row_y = top_y + first_gap + (idx as f64) * row_step;
        let fitted = truncate_nar_label(&cohort.label, max_label_w, font_pt, typography);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(fitted),
            anchor_pt: PointPt::new(label_right_x, row_y),
            anchor: TextAnchor::End,
            font_size_pt: font_pt,
            rotation_deg: 0.0,
            color: cohort.color,
        }));
        for &(t_val, x_pt) in &tick_points {
            let n_risk = if !cohort.observations.is_empty() {
                cohort.observations.iter().filter(|o| o.time >= t_val - 1e-9).count()
            } else if t_val <= 1e-9 {
                cohort.n_total
            } else {
                cohort.steps.iter().find(|s| s.time >= t_val - 1e-9).map_or(0, |s| s.n_at_risk_before)
            };
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: RichText::plain(format!("{n_risk}")),
                anchor_pt: PointPt::new(x_pt, row_y),
                anchor: TextAnchor::Middle,
                font_size_pt: font_pt,
                rotation_deg: 0.0,
                color: Rgba8::rgb(25, 25, 25),
            }));
        }
    }
}
