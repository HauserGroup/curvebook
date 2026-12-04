//! Gardner–Altman (1986) and Cumming (2012) / Ho et al. (2019) bootstrap estimation plot builder.
//!
//! Renders two-group Gardner–Altman dual-axis figures (raw data + mean/CI alongside a scale-matched
//! floating difference axis with shaded BCa bootstrap half-violin) as well as stacked two-panel
//! Cumming estimation graphics for multi-group shared-control, paired/repeated-measures, adjacent-pairs,
//! standardized effect sizes (Hedges' *g* / `g_z`, Cliff's *delta*), and horizontal orientations.
//!
//! # References
//!
//! - Gardner, M. J., & Altman, D. G. (1986). Confidence intervals rather than *P* values:
//!   estimation rather than hypothesis testing. *BMJ* 292(6522):746–750.
//!   `doi:10.1136/bmj.292.6522.746`
//! - Cumming, G. (2012). *Understanding the New Statistics: Effect Sizes, Confidence Intervals, and
//!   Meta-Analysis*. Routledge. `doi:10.4324/9780203807002`
//! - Ho, J., Tumkaya, T., Aryal, S., Choi, H., & Claridge-Chang, A. (2019). Moving beyond
//!   *P* values: data analysis with estimation graphics. *Nature Methods* 16(7):565–566.
//!   `doi:10.1038/s41592-019-0470-3`

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};

use curvebook_doc::{
    AnalysisKind, AxisScale, AxisSegment, AxisSpec, BootstrapCiSpec, CartesianOrientation, DataSheet, EstimationComparisonMode, EstimationEffectSize,
    GraphSheet, ProjectDocument, ResultSheet, TableArchetype, TwoGroupMethod, VariableRole,
};
use curvebook_math::dist::student_t_two_sided_isf;
use curvebook_math::sum::SummaryMoments;
use curvebook_math::{ConfidenceLevel, SafeClamp, quantile_type6_sorted, sorted_finite};
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_stats::bootstrap::{BootstrapDensityCurve, BootstrapDistributionResult, bootstrap_two_group_effect_distribution};
use curvebook_stats::column::exact_binomial_median_ci;
use curvebook_stats::common::quartiles_hinge;
use curvebook_stats::two_group::{
    lognormal_unpaired_t_test, lognormal_welch_t_test, mann_whitney_u, paired_sign_test, ratio_paired_t_test, wilcoxon_matched_pairs,
};
use curvebook_text::{LocaleNumberPolicy, RichText};

use super::super::multivariate::{cell_token, column_categorical_levels};
use super::scatter_common::{diag_circle_marker, emit_empty_diagnostic, emit_vertical_whisker};
use super::{
    collect_ds_active_values_with_sources, find_matching_result_where, find_matching_result_where_checked, has_blocked_matching_result,
    resolve_analysis_source_data_sheet, resolve_source_data_sheet_checked,
};
use crate::column_grouped::{HalfViolinSpec, emit_half_violin_polygon};
use crate::markers::emit_marker;
use crate::scales::{compute_segment_tick_values, format_tick_series_rich};
use crate::scene::{
    ChartError, ChartScene, ChartWarning, FillPaint, Path2D, PlottedPointMeta, PointPt, PositionedText, RectPt, ScenePrimitive, SourceCellId,
    StrokePaint, TextAnchor,
};
use crate::survival_cat::{
    PlotMarginConfig, SegmentedFrameSpec, layout_and_render_segmented_chrome, solid_stroke, text_metrics, update_plot_rect_for_labels,
};
use crate::xy::{ChromeAxes, SegmentedAxis, format_point_value, is_log_like, render_cartesian_chrome_full};

const BOOTSTRAP_CACHE_CAPACITY: usize = 64;

type BootstrapCacheEntry = (u64, Result<BootstrapDistributionResult, String>);

thread_local! {
    static BOOTSTRAP_DIST_CACHE: RefCell<VecDeque<BootstrapCacheEntry>> =
        RefCell::new(VecDeque::with_capacity(BOOTSTRAP_CACHE_CAPACITY));
}

fn fnv1a_step(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn bootstrap_cache_key(
    paired: bool,
    effect: EstimationEffectSize,
    is_lognormal: bool,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    a: &[f64],
    b: &[f64],
) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    h = fnv1a_step(h, &[u8::from(paired), effect as u8, u8::from(is_lognormal), spec.method as u8]);
    h = fnv1a_step(h, &confidence.percent().to_bits().to_le_bytes());
    h = fnv1a_step(h, &spec.resamples.to_le_bytes());
    h = fnv1a_step(h, &spec.seed.to_le_bytes());
    h = fnv1a_step(h, &(a.len() as u64).to_le_bytes());
    for &v in a {
        h = fnv1a_step(h, &v.to_bits().to_le_bytes());
    }
    h = fnv1a_step(h, &(b.len() as u64).to_le_bytes());
    for &v in b {
        h = fnv1a_step(h, &v.to_bits().to_le_bytes());
    }
    h
}

fn lookup_cached_bootstrap(key: u64) -> Option<Result<BootstrapDistributionResult, String>> {
    BOOTSTRAP_DIST_CACHE.with(|cell| {
        let Ok(mut cache) = cell.try_borrow_mut() else {
            return None;
        };
        if let Some(pos) = cache.iter().position(|(k, _)| *k == key)
            && let Some(entry) = cache.remove(pos)
        {
            let cloned = entry.1.clone();
            cache.push_front(entry);
            return Some(cloned);
        }
        None
    })
}

fn store_cached_bootstrap(key: u64, val: Result<BootstrapDistributionResult, String>) {
    BOOTSTRAP_DIST_CACHE.with(|cell| {
        let Ok(mut cache) = cell.try_borrow_mut() else {
            return;
        };
        if cache.iter().any(|(k, _)| *k == key) {
            return;
        }
        if cache.len() >= BOOTSTRAP_CACHE_CAPACITY {
            let _ = cache.pop_back();
        }
        cache.push_front((key, val));
    });
}

fn metric_key_for_effect(effect: EstimationEffectSize, is_lognormal: bool) -> &'static str {
    match (effect, is_lognormal) {
        (EstimationEffectSize::MeanDifference, true) => "geom_ratio",
        (EstimationEffectSize::MeanDifference, false) => "mean_diff",
        (EstimationEffectSize::MedianDifference, _) => "median_diff",
        (EstimationEffectSize::HedgesG, _) => "hedges_g",
        (EstimationEffectSize::CliffsDelta, _) => "cliffs_delta",
    }
}

fn lookup_result_sheet_bootstrap(
    res: Option<&ResultSheet>,
    effect: EstimationEffectSize,
    is_lognormal: bool,
    paired: bool,
    ctrl_col: Option<usize>,
    test_col: Option<usize>,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Option<BootstrapDistributionResult> {
    let rs = res?;
    if !rs.is_computed_up_to_date() {
        return None;
    }
    let AnalysisKind::TwoGroupComparison(tg) = &rs.analysis.kind else {
        return None;
    };
    let res_paired = matches!(
        tg.method,
        TwoGroupMethod::PairedT | TwoGroupMethod::RatioPairedT | TwoGroupMethod::WilcoxonSignedRank | TwoGroupMethod::PairedSignTest
    );
    let res_is_lognormal = matches!(tg.method, TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT | TwoGroupMethod::RatioPairedT);
    if res_paired != paired || res_is_lognormal != is_lognormal {
        return None;
    }

    let (res_a, res_b) = if rs.analysis.selected_data_sets.len() >= 2 {
        (rs.analysis.selected_data_sets[0], rs.analysis.selected_data_sets[1])
    } else {
        (0, 1)
    };
    let negate = match (ctrl_col, test_col) {
        (Some(c), Some(t)) if (t, c) == (res_a, res_b) => false,
        (Some(c), Some(t)) if (c, t) == (res_a, res_b) => true,
        _ => return None,
    };

    let exponentiate_negated_log = negate && is_lognormal && effect == EstimationEffectSize::MeanDifference;
    let key = if exponentiate_negated_log { "mean_diff" } else { metric_key_for_effect(effect, is_lognormal) };
    let rec = rs.bootstrap_distributions.iter().find(|d| {
        d.metric == key
            && d.method == spec.method
            && d.resamples == spec.resamples
            && d.seed == spec.seed
            && (d.confidence_percent - confidence.percent()).abs() <= 1e-9
    })?;

    let (estimate, lower, upper, density_points, support_min, support_max) = if negate {
        let mut pts: Vec<(f64, f64)> = rec.density_points.iter().rev().map(|&(x, d)| (-x, d)).collect();
        let (mut est, mut lo, mut hi, mut smin, mut smax) = (-rec.estimate, -rec.upper, -rec.lower, -rec.support_max, -rec.support_min);
        if exponentiate_negated_log {
            est = est.exp();
            lo = lo.exp();
            hi = hi.exp();
            smin = smin.exp();
            smax = smax.exp();
            for pt in &mut pts {
                pt.0 = pt.0.exp();
            }
        }
        (est, lo, hi, pts, smin, smax)
    } else {
        (rec.estimate, rec.lower, rec.upper, rec.density_points.clone(), rec.support_min, rec.support_max)
    };

    let ci = curvebook_stats::bootstrap::BootstrapCiResult {
        estimate,
        lower,
        upper,
        bootstrap_se: rec.bootstrap_se,
        method: rec.method,
        resamples: rec.resamples,
        dropped_resamples: 0,
        seed: rec.seed,
        confidence_percent: rec.confidence_percent,
        bias_correction_z0: None,
        acceleration_a: None,
    };
    let density = (density_points.len() >= 2).then(|| BootstrapDensityCurve {
        points: density_points,
        bandwidth: 0.0,
        support_min,
        support_max,
    });
    Some(BootstrapDistributionResult { ci, density })
}

struct BootstrapQuery<'a> {
    linked_res: Option<&'a ResultSheet>,
    ctrl_col: Option<usize>,
    test_col: Option<usize>,
    a: &'a [f64],
    b: &'a [f64],
    paired: bool,
    effect: EstimationEffectSize,
    is_lognormal: bool,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
}

fn resolve_bootstrap_distribution(q: &BootstrapQuery<'_>) -> Result<BootstrapDistributionResult, String> {
    if let Some(found) =
        lookup_result_sheet_bootstrap(q.linked_res, q.effect, q.is_lognormal, q.paired, q.ctrl_col, q.test_col, q.confidence, q.spec)
    {
        return Ok(found);
    }
    let key = bootstrap_cache_key(q.paired, q.effect, q.is_lognormal, q.confidence, q.spec, q.a, q.b);
    if let Some(hit) = lookup_cached_bootstrap(key) {
        return hit;
    }

    let computed = if q.is_lognormal && matches!(q.effect, EstimationEffectSize::MeanDifference | EstimationEffectSize::MedianDifference) {
        if q.a.iter().any(|&v| v <= 0.0) || q.b.iter().any(|&v| v <= 0.0) {
            Err(String::from("lognormal bootstrap requires strictly positive values"))
        } else {
            let la: Vec<f64> = q.a.iter().map(|v| v.ln()).collect();
            let lb: Vec<f64> = q.b.iter().map(|v| v.ln()).collect();
            bootstrap_two_group_effect_distribution(&la, &lb, q.paired, q.effect, q.confidence, q.spec)
                .map(|mut dist| {
                    dist.ci.estimate = dist.ci.estimate.exp();
                    dist.ci.lower = dist.ci.lower.exp();
                    dist.ci.upper = dist.ci.upper.exp();
                    if let Some(ref mut d) = dist.density {
                        d.support_min = d.support_min.exp();
                        d.support_max = d.support_max.exp();
                        for pt in &mut d.points {
                            pt.0 = pt.0.exp();
                        }
                    }
                    dist
                })
                .map_err(|e| e.to_string())
        }
    } else {
        bootstrap_two_group_effect_distribution(q.a, q.b, q.paired, q.effect, q.confidence, q.spec).map_err(|e| e.to_string())
    };
    store_cached_bootstrap(key, computed.clone());
    computed
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EffectMode {
    ArithmeticMeanDiff,
    GeometricMeanRatio,
    SampleMedianDiff,
    HodgesLehmannMedianDiff,
}

#[derive(Clone)]
struct ObsPoint {
    value: f64,
    source: SourceCellId,
}

struct EstimationGroup {
    label: String,
    obs: Vec<ObsPoint>,
    mean: f64,
    ci_lo: f64,
    ci_hi: f64,
}

struct EstimationData {
    group_a: EstimationGroup,
    group_b: EstimationGroup,
    /// Effect estimate comparing Group A vs Group B (matching the linked result sheet).
    diff: f64,
    diff_ci: Option<(f64, f64)>,
    diff_density: Option<BootstrapDensityCurve>,
    confidence: ConfidenceLevel,
    paired: bool,
    draw_paired_lines: bool,
    effect_mode: EffectMode,
    /// Matched `(y_a, y_b)` pairs when `paired == true`.
    paired_links: Vec<(f64, f64)>,
}

fn effective_paired_lines(graph: &GraphSheet) -> bool {
    graph.spec.estimation.paired_lines || graph.spec.estimation_paired_lines
}

/// Compile a Gardner–Altman or Cumming bootstrap estimation plot into `scene`.
pub(in crate::multivariate_layout) fn compile_estimation_plot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
) -> Result<(), ChartError> {
    if should_use_cumming_layout(graph, doc) {
        return compile_cumming_estimation(graph, doc, scene);
    }
    compile_gardner_altman(graph, doc, scene)
}

fn should_use_cumming_layout(graph: &GraphSheet, doc: &ProjectDocument) -> bool {
    if graph.spec.orientation == CartesianOrientation::Horizontal {
        return true;
    }
    if matches!(graph.spec.estimation.effect_size, EstimationEffectSize::HedgesG | EstimationEffectSize::CliffsDelta) {
        return true;
    }
    let group_count = count_candidate_groups(graph, doc);
    if group_count >= 3 {
        return true;
    }
    false
}

fn count_candidate_groups(graph: &GraphSheet, doc: &ProjectDocument) -> usize {
    let mut dummy = Vec::new();
    if let Some(res) =
        find_matching_result_where(graph, doc, |r| matches!(r.analysis.kind, AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_)))
    {
        if matches!(res.analysis.kind, AnalysisKind::TwoGroupComparison(_)) {
            return 2;
        }
        if !res.analysis.selected_data_sets.is_empty() {
            return res.analysis.selected_data_sets.len();
        }
        if let Some(ds) = resolve_analysis_source_data_sheet(res, graph, doc) {
            return count_ds_groups(ds, graph);
        }
    }
    if let Some(ds) = resolve_source_data_sheet_checked(graph, doc, &mut dummy) {
        return count_ds_groups(ds, graph);
    }
    2
}

fn count_ds_groups(ds: &DataSheet, graph: &GraphSheet) -> usize {
    match &ds.archetype {
        TableArchetype::Column(col) => col.data_sets.len(),
        TableArchetype::Grouped(g) => g.data_sets.len(),
        TableArchetype::MultipleVariables(mv) => {
            let cat_idx = graph
                .spec
                .multivariate
                .as_ref()
                .map(|m| m.x_column)
                .filter(|&i| mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical))
                .or_else(|| mv.variables.iter().position(|v| v.role == VariableRole::Categorical));
            if let Some(ci) = cat_idx { column_categorical_levels(&mv.variables[ci], None).len() } else { mv.variables.len() }
        }
        _ => 2,
    }
}

fn compile_gardner_altman(graph: &GraphSheet, doc: &ProjectDocument, scene: &mut ChartScene) -> Result<(), ChartError> {
    let Some(data) = extract_estimation_data(graph, doc, &mut scene.warnings) else {
        return emit_empty_diagnostic(
            scene,
            "empty_estimation_plot",
            "insufficient two-group observations (need at least 2 finite values per group) for estimation plot",
        );
    };

    let mut frame_graph = graph.clone();
    if frame_graph.spec.y_axis.segments.len() > 1 {
        scene.warnings.push(ChartWarning::new(
            "estimation_plot_segmented_y_unsupported",
            "estimation plot requires a continuous single-segment Y axis; ignoring additional axis break segments",
        ));
        frame_graph.spec.y_axis.segments.truncate(1);
    }
    let requested_scale = frame_graph.spec.y_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
    let can_use_log = data.effect_mode == EffectMode::GeometricMeanRatio
        && is_log_like(requested_scale)
        && data.group_a.mean > 0.0
        && data.group_b.mean > 0.0
        && data.diff > 0.0
        && data.diff_ci.is_none_or(|(lo, _)| lo > 0.0)
        && data.diff_density.as_ref().is_none_or(|d| d.support_min > 0.0)
        && data.group_a.obs.iter().chain(data.group_b.obs.iter()).all(|o| o.value > 0.0);
    if !matches!(requested_scale, AxisScale::Linear) && !can_use_log {
        scene.warnings.push(ChartWarning::new(
            "estimation_plot_nonlinear_y_unsupported",
            format!("estimation plot floating effect axis is incompatible with {requested_scale:?} Y scale; rendered on Linear Y axis"),
        ));
        frame_graph.spec.y_axis.segments = vec![AxisSegment::default()];
    }
    let active_y_scale = frame_graph.spec.y_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
    let use_log_y = is_log_like(active_y_scale);

    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    let mut include_y = |v: f64| {
        if v.is_finite() && (!use_log_y || v > 0.0) {
            y_min = y_min.min(v);
            y_max = y_max.max(v);
        }
    };
    for o in data.group_a.obs.iter().chain(data.group_b.obs.iter()) {
        include_y(o.value);
    }
    let eff_anchor = effect_anchor_value(&data, data.diff);
    for v in [data.group_a.mean, data.group_a.ci_lo, data.group_a.ci_hi, data.group_b.mean, data.group_b.ci_lo, data.group_b.ci_hi, eff_anchor] {
        include_y(v);
    }
    if let Some((diff_ci_lo, diff_ci_hi)) = data.diff_ci {
        include_y(effect_anchor_value(&data, diff_ci_lo));
        include_y(effect_anchor_value(&data, diff_ci_hi));
    }
    if let Some(ref dens) = data.diff_density {
        include_y(effect_anchor_value(&data, dens.support_min));
        include_y(effect_anchor_value(&data, dens.support_max));
    }
    if !y_min.is_finite() || !y_max.is_finite() {
        y_min = if use_log_y { 0.1 } else { 0.0 };
        y_max = 1.0;
    }
    let y_bounds = if use_log_y || data.effect_mode == EffectMode::GeometricMeanRatio {
        let lo = (y_min / 1.15).max(1e-30);
        let hi = (y_max * 1.15).max(lo * 1.25);
        (lo, hi)
    } else {
        let raw_span = y_max - y_min;
        let y_pad = if raw_span > 1e-12 { raw_span * 0.12 } else { y_min.abs().max(1.0) * 0.15 };
        (y_min - y_pad, y_max + y_pad)
    };

    let right_budget_pt = crate::clamp_f64_safe(scene.width_pt * 0.36, 72.0, 165.0);
    frame_graph.spec.y2_axis = None;
    if frame_graph.spec.x_axis.title == "X" {
        frame_graph.spec.x_axis.title.clear();
    }
    if frame_graph.spec.y_axis.title == "Y" {
        frame_graph.spec.y_axis.title = String::from("Value");
    }

    let cat_x = vec![(0.0, data.group_a.label.clone()), (1.0, data.group_b.label.clone())];
    let (x_axis, y_axis, _) = layout_and_render_segmented_chrome(
        scene,
        &frame_graph,
        doc,
        &SegmentedFrameSpec {
            x_bounds: (-0.55, 1.55),
            y_bounds,
            y2_bounds: None,
            cat_x: Some(&cat_x),
            cat_y: None,
            margins: PlotMarginConfig { extra_right_pt: right_budget_pt, ..PlotMarginConfig::default() },
        },
    );

    let left_r = scene.plot_rect_pt;
    let Some((_, xa_pt)) = x_axis.map_value(0.0) else {
        return Ok(());
    };
    let Some((_, xb_pt)) = x_axis.map_value(1.0) else {
        return Ok(());
    };
    let slot_half_w = ((xb_pt - xa_pt).abs() * 0.28).clamp_or_lo(6.0, 22.0);
    let col_a = graph.spec.palette.color_at(0);
    let col_b = graph.spec.palette.color_at(1);

    if data.draw_paired_lines && !data.paired_links.is_empty() {
        let slope_stroke = solid_stroke(Rgba8::rgba(95, 105, 118, 165), 0.9, LineDashStyle::Solid);
        for &(va, vb) in &data.paired_links {
            if let (Some((_, ya)), Some((_, yb))) = (y_axis.map_value(va), y_axis.map_value(vb)) {
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(xa_pt, ya), PointPt::new(xb_pt, yb)),
                    fill: None,
                    stroke: Some(slope_stroke),
                    clip: Some(left_r),
                });
            }
        }
    }

    emit_group_observations(
        scene,
        graph,
        &data.group_a,
        &y_axis,
        GroupStripStyle { cx: xa_pt, max_half_w: slot_half_w, clip: left_r, color: col_a, paired: data.draw_paired_lines },
    );
    emit_group_observations(
        scene,
        graph,
        &data.group_b,
        &y_axis,
        GroupStripStyle { cx: xb_pt, max_half_w: slot_half_w, clip: left_r, color: col_b, paired: data.draw_paired_lines },
    );

    let bar_offset = if data.draw_paired_lines {
        (slot_half_w * 0.72).clamp_or_lo(7.0, 14.0)
    } else if slot_half_w >= 14.0 {
        slot_half_w + 5.0
    } else {
        0.0
    };
    let mean_a_x = if data.draw_paired_lines { (xa_pt - bar_offset).max(left_r.x + 5.0) } else { xa_pt };
    let mean_b_x = if data.draw_paired_lines { (xb_pt + bar_offset).min(left_r.right() - 5.0) } else { xb_pt };
    emit_group_mean_ci(scene, &data.group_a, mean_a_x, &y_axis, left_r, col_a, data.draw_paired_lines);
    emit_group_mean_ci(scene, &data.group_b, mean_b_x, &y_axis, left_r, col_b, data.draw_paired_lines);

    let right_avail_x0 = left_r.right() + 10.0;
    let right_avail_x1 = (scene.width_pt - 8.0).max(right_avail_x0 + 24.0);
    let right_w = right_avail_x1 - right_avail_x0;
    let effect_x = right_avail_x0 + (right_w * 0.22).clamp_or_lo(10.0, 26.0);
    let right_spine_x = (effect_x + (right_w * 0.28).clamp_or_lo(14.0, 32.0)).min(right_avail_x1 - 22.0);

    let align_stroke = solid_stroke(Rgba8::rgb(90, 98, 108), 0.9, LineDashStyle::Dashed);
    let full_span_clip = RectPt::new(left_r.x, left_r.y, (right_spine_x - left_r.x).max(1.0) + 2.0, left_r.height);
    if let Some((_, y_zero_pt)) = y_axis.map_value(data.group_a.mean) {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(mean_a_x, y_zero_pt), PointPt::new(right_spine_x, y_zero_pt)),
            fill: None,
            stroke: Some(align_stroke),
            clip: Some(full_span_clip),
        });
    }
    if let Some((_, y_diff_pt)) = y_axis.map_value(eff_anchor) {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(mean_b_x, y_diff_pt), PointPt::new(right_spine_x, y_diff_pt)),
            fill: None,
            stroke: Some(align_stroke),
            clip: Some(full_span_clip),
        });
    }

    render_floating_difference_axis(scene, graph, &data, &y_axis, FloatingAxisLayout { left_r, effect_x, right_spine_x, right_avail_x1 });

    Ok(())
}

struct GroupStripStyle {
    cx: f64,
    max_half_w: f64,
    clip: RectPt,
    color: Rgba8,
    paired: bool,
}

struct FloatingAxisLayout {
    left_r: RectPt,
    effect_x: f64,
    right_spine_x: f64,
    right_avail_x1: f64,
}

fn emit_group_observations(scene: &mut ChartScene, graph: &GraphSheet, group: &EstimationGroup, y_axis: &SegmentedAxis, style: GroupStripStyle) {
    let mut mapped: Vec<(usize, f64, &ObsPoint)> = Vec::with_capacity(group.obs.len());
    for (idx, obs) in group.obs.iter().enumerate() {
        if let Some((_, py)) = y_axis.map_value(obs.value) {
            mapped.push((idx, py, obs));
        }
    }
    let dot_r = 2.4_f64;
    let offsets = if style.paired { vec![0.0_f64; mapped.len()] } else { compute_beeswarm_x_offsets(&mapped, dot_r * 2.15, style.max_half_w) };
    let base_marker = diag_circle_marker(style.color.with_alpha(205), dot_r * 2.0, 0.45);
    for ((_, py, obs), dx) in mapped.into_iter().zip(offsets) {
        let Some(marker) = crate::resolve_overridden_marker_for_col(
            &graph.spec,
            &obs.source.sheet_id,
            obs.source.col,
            obs.source.row,
            Some(obs.source.subcol),
            base_marker,
        ) else {
            continue;
        };
        let center_pt = PointPt::new(style.cx + dx, py);
        emit_marker(&mut scene.primitives, center_pt, &marker, Some(style.clip));
        scene.plotted_points.push(PlottedPointMeta {
            center_pt,
            radius_pt: (marker.size_pt * 0.5).max(3.0),
            source_cell: obs.source.clone(),
            series_label: group.label.clone(),
            value_summary: format!("{} = {}", group.label, format_point_value(obs.value)),
        });
    }
}

fn compute_beeswarm_x_offsets(mapped: &[(usize, f64, &ObsPoint)], min_sep_pt: f64, max_half_w: f64) -> Vec<f64> {
    let n = mapped.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| mapped[a].1.total_cmp(&mapped[b].1).then_with(|| a.cmp(&b)));
    let mut offsets = vec![0.0_f64; n];
    let mut placed: Vec<(f64, f64)> = Vec::with_capacity(n);
    let step = (min_sep_pt * 0.65).max(1.5);
    let sep2 = min_sep_pt * min_sep_pt;

    for idx in order {
        let py = mapped[idx].1;
        let mut chosen = 0.0_f64;
        let mut ring = 0_usize;
        loop {
            let candidates: [f64; 2] = if ring == 0 {
                [0.0, 0.0]
            } else {
                let mag = (ring as f64) * step;
                if mag > max_half_w {
                    chosen = if idx % 2 == 0 { max_half_w } else { -max_half_w };
                    break;
                }
                if idx % 2 == 0 { [mag, -mag] } else { [-mag, mag] }
            };
            let count = if ring == 0 { 1 } else { 2 };
            let mut found = false;
            for &cand in &candidates[..count] {
                let collides = placed.iter().any(|&(ox, oy)| {
                    let dx = cand - ox;
                    let dy = py - oy;
                    dx * dx + dy * dy < sep2
                });
                if !collides {
                    chosen = cand;
                    found = true;
                    break;
                }
            }
            if found {
                break;
            }
            ring += 1;
            if ring > 32 {
                chosen = crate::clamp_f64_safe(if idx % 2 == 0 { max_half_w } else { -max_half_w }, -max_half_w, max_half_w);
                break;
            }
        }
        offsets[idx] = chosen;
        placed.push((chosen, py));
    }
    offsets
}

fn emit_group_mean_ci(scene: &mut ChartScene, group: &EstimationGroup, cx: f64, y_axis: &SegmentedAxis, clip: RectPt, color: Rgba8, paired: bool) {
    let ci_stroke = StrokePaint::solid(Rgba8::rgb(25, 28, 34), 1.5);
    if let (Some((_, y_lo_pt)), Some((_, y_hi_pt))) = (y_axis.map_value(group.ci_lo), y_axis.map_value(group.ci_hi)) {
        emit_vertical_whisker(scene, cx, y_lo_pt, y_hi_pt, 3.2, ci_stroke, clip);
    }
    if let Some((_, y_mean_pt)) = y_axis.map_value(group.mean) {
        if paired {
            let marker = MarkerStyle {
                shape: MarkerShape::Circle,
                fill_mode: MarkerFillMode::Filled,
                size_pt: 5.2,
                fill_color: color,
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: 0.9,
            };
            emit_marker(&mut scene.primitives, PointPt::new(cx, y_mean_pt), &marker, Some(clip));
        } else {
            let half_bar = 10.0;
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(cx - half_bar, y_mean_pt), PointPt::new(cx + half_bar, y_mean_pt)),
                fill: None,
                stroke: Some(StrokePaint::solid(Rgba8::BLACK, 2.0)),
                clip: Some(clip),
            });
        }
    }
}

fn effect_anchor_value(data: &EstimationData, v: f64) -> f64 {
    match data.effect_mode {
        EffectMode::GeometricMeanRatio => data.group_a.mean * v,
        EffectMode::ArithmeticMeanDiff | EffectMode::SampleMedianDiff | EffectMode::HodgesLehmannMedianDiff => data.group_a.mean + v,
    }
}

fn render_floating_difference_axis(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    data: &EstimationData,
    y_axis: &SegmentedAxis,
    layout: FloatingAxisLayout,
) {
    let FloatingAxisLayout { left_r, effect_x, right_spine_x, right_avail_x1 } = layout;
    let y_scale = y_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
    let is_ratio = data.effect_mode == EffectMode::GeometricMeanRatio;
    let is_log = is_log_like(y_scale);
    let (dom_lo, dom_hi) = y_axis
        .segments
        .first()
        .map_or((data.group_a.mean - 1.0, data.group_a.mean + 1.0), |s| (s.domain_min.min(s.domain_max), s.domain_min.max(s.domain_max)));
    let (max_diff_lo, max_diff_hi) = if is_ratio {
        let lo = (dom_lo / data.group_a.mean).max(1e-12);
        let hi = (dom_hi / data.group_a.mean).max(lo * 1.01);
        (lo, hi)
    } else {
        (dom_lo - data.group_a.mean, dom_hi - data.group_a.mean)
    };
    let baseline = if is_ratio { 1.0_f64 } else { 0.0_f64 };

    let mut d_lo = baseline.min(data.diff);
    let mut d_hi = baseline.max(data.diff);
    if let Some((diff_ci_lo, diff_ci_hi)) = data.diff_ci {
        d_lo = d_lo.min(diff_ci_lo);
        d_hi = d_hi.max(diff_ci_hi);
    }
    if let Some(ref dens) = data.diff_density {
        d_lo = d_lo.min(dens.support_min);
        d_hi = d_hi.max(dens.support_max);
    }
    if is_ratio {
        d_lo = (d_lo / 1.12).max(max_diff_lo);
        d_hi = (d_hi * 1.12).min(max_diff_hi);
    } else {
        let d_span = (d_hi - d_lo).abs();
        let d_pad = if d_span > 1e-12 { d_span * 0.12 } else { (max_diff_hi - max_diff_lo).abs().max(1.0) * 0.12 };
        d_lo = (d_lo - d_pad).max(max_diff_lo);
        d_hi = (d_hi + d_pad).min(max_diff_hi);
    }
    if d_hi <= d_lo + 1e-12 {
        d_lo = max_diff_lo;
        d_hi = max_diff_hi;
    }

    let diff_scale = if is_ratio && is_log { y_scale } else { AxisScale::Linear };
    let mut diff_axis_spec = AxisSpec::linear(if is_ratio { "Geometric mean ratio" } else { "Mean difference" });
    diff_axis_spec.segments = vec![AxisSegment { scale: diff_scale, ..AxisSegment::default() }];
    let (_, y_d_lo_pt) = y_axis.map_value(effect_anchor_value(data, d_lo)).unwrap_or((0, left_r.bottom()));
    let (_, y_d_hi_pt) = y_axis.map_value(effect_anchor_value(data, d_hi)).unwrap_or((0, left_r.y));
    let diff_axis = SegmentedAxis::build_exact(&diff_axis_spec, y_d_lo_pt, y_d_hi_pt, (d_lo, d_hi));

    let d_span = (d_hi - d_lo).abs();
    let mut tick_vals: Vec<f64> = Vec::new();
    let mut dummy_w = Vec::new();
    if let Some(seg) = diff_axis.segments.first() {
        let (majors, _) = compute_segment_tick_values(seg, None, false, &mut dummy_w);
        tick_vals.extend(majors.into_iter().filter(|&v| v >= max_diff_lo - 1e-9 && v <= max_diff_hi + 1e-9));
    }
    if !tick_vals.iter().any(|&v| (v - baseline).abs() <= 1e-9 * d_span.max(1.0)) && (max_diff_lo..=max_diff_hi).contains(&baseline) {
        tick_vals.push(baseline);
    }
    tick_vals.sort_by(f64::total_cmp);
    tick_vals.dedup_by(|a, b| (*a - *b).abs() <= 1e-9 * d_span.max(1.0));

    let spine_d_lo = tick_vals.first().copied().unwrap_or(d_lo).min(d_lo).max(max_diff_lo);
    let spine_d_hi = tick_vals.last().copied().unwrap_or(d_hi).max(d_hi).min(max_diff_hi);
    let (_, spine_bot_pt) = y_axis.map_value(effect_anchor_value(data, spine_d_lo)).unwrap_or((0, left_r.bottom()));
    let (_, spine_top_pt) = y_axis.map_value(effect_anchor_value(data, spine_d_hi)).unwrap_or((0, left_r.y));

    let axis_stroke = StrokePaint::solid(Rgba8::BLACK, graph.spec.y_axis.stroke_width_pt.max(0.9));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(right_spine_x, spine_top_pt), PointPt::new(right_spine_x, spine_bot_pt)),
        fill: None,
        stroke: Some(axis_stroke),
        clip: None,
    });

    let policy = LocaleNumberPolicy::default();
    let clean_vals: Vec<f64> = tick_vals
        .iter()
        .map(|&tv| if !is_ratio && tv.abs() < 1e-12 * d_span.max(1.0) { 0.0 } else { tv })
        .collect();
    let rich_labels = format_tick_series_rich(&clean_vals, diff_scale, graph.spec.y_axis.tick_format, &policy);
    let mut max_lbl_w = 0.0_f64;
    for (clean_v, rich) in clean_vals.into_iter().zip(rich_labels) {
        if let Some((_, y_pt)) = y_axis.map_value(effect_anchor_value(data, clean_v)) {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(right_spine_x, y_pt), PointPt::new(right_spine_x + 4.0, y_pt)),
                fill: None,
                stroke: Some(axis_stroke),
                clip: None,
            });
            max_lbl_w = max_lbl_w.max(text_metrics(&rich.plain_text(), 8.5).width_pt);
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich,
                anchor_pt: PointPt::new(right_spine_x + 6.5, y_pt + 3.0),
                anchor: TextAnchor::Start,
                font_size_pt: 8.5,
                rotation_deg: 0.0,
                color: Rgba8::BLACK,
            }));
        }
    }

    let right_title = graph.spec.y2_axis.as_ref().map(|a| a.title.trim()).filter(|t| !t.is_empty()).map(String::from).unwrap_or_else(|| {
        match (data.effect_mode, data.paired) {
            (EffectMode::GeometricMeanRatio, true) => format!("Ratio of paired geometric means ({} / {})", data.group_b.label, data.group_a.label),
            (EffectMode::GeometricMeanRatio, false) => format!("Ratio of geometric means ({} / {})", data.group_b.label, data.group_a.label),
            (EffectMode::SampleMedianDiff, true) => {
                format!("Paired median difference ({} \u{2212} {})", data.group_b.label, data.group_a.label)
            }
            (EffectMode::SampleMedianDiff, false) => {
                format!("Median difference ({} \u{2212} {})", data.group_b.label, data.group_a.label)
            }
            (EffectMode::HodgesLehmannMedianDiff, true) => {
                format!("Hodges\u{2013}Lehmann shift ({} \u{2212} {})", data.group_b.label, data.group_a.label)
            }
            (EffectMode::HodgesLehmannMedianDiff, false) => {
                format!("Hodges\u{2013}Lehmann diff. ({} \u{2212} {})", data.group_b.label, data.group_a.label)
            }
            (EffectMode::ArithmeticMeanDiff, true) => format!("Paired mean difference ({} \u{2212} {})", data.group_b.label, data.group_a.label),
            (EffectMode::ArithmeticMeanDiff, false) => format!("Mean difference ({} \u{2212} {})", data.group_b.label, data.group_a.label),
        }
    });
    let title_x = (right_spine_x + 12.0 + max_lbl_w + 8.0).min(right_avail_x1 - 4.0);
    let title_y = 0.5 * (spine_top_pt + spine_bot_pt);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain(&right_title),
        anchor_pt: PointPt::new(title_x, title_y),
        anchor: TextAnchor::Middle,
        font_size_pt: 8.5,
        rotation_deg: 90.0,
        color: Rgba8::BLACK,
    }));

    // Shaded bootstrap half-violin behind the BCa CI whisker and point dot (`R26.7`).
    let half_violin_w = (right_spine_x - effect_x - 3.0).clamp_or_lo(10.0, 26.0);
    let eff_clip = RectPt::new(effect_x - 14.0, left_r.y - 6.0, 14.0 + half_violin_w + 4.0, left_r.height + 12.0);
    if graph.spec.estimation.show_bootstrap_curve
        && let Some(ref dens) = data.diff_density
        && dens.points.len() >= 2
    {
        let mapped_profile: Vec<(f64, f64)> = dens.points.iter().map(|&(v, d)| (effect_anchor_value(data, v), d)).collect();
        let violin_col = graph.spec.palette.color_at(0);
        emit_half_violin_polygon(
            scene,
            &HalfViolinSpec {
                profile: &mapped_profile,
                base_coord_pt: effect_x,
                signed_max_width_pt: half_violin_w,
                val_axis: y_axis,
                is_horizontal: false,
                fill: FillPaint::solid(violin_col.with_alpha(95)),
                stroke: Some(StrokePaint::solid(violin_col.with_alpha(190), 0.85)),
                clip: eff_clip,
            },
        );
    }

    if let Some((diff_ci_lo, diff_ci_hi)) = data.diff_ci
        && let (Some((_, y_ci_lo)), Some((_, y_ci_hi))) =
            (y_axis.map_value(effect_anchor_value(data, diff_ci_lo)), y_axis.map_value(effect_anchor_value(data, diff_ci_hi)))
    {
        emit_vertical_whisker(scene, effect_x, y_ci_lo, y_ci_hi, 3.5, StrokePaint::solid(Rgba8::BLACK, 2.0), eff_clip);
    }
    if let Some((_, y_eff_pt)) = y_axis.map_value(effect_anchor_value(data, data.diff)) {
        let eff_marker = diag_circle_marker(Rgba8::BLACK, 6.8, 0.9);
        emit_marker(&mut scene.primitives, PointPt::new(effect_x, y_eff_pt), &eff_marker, Some(eff_clip));
    }

    let ci_suffix = if data.diff_ci.is_some() { format!(", {:.0}% CI", data.confidence.percent().round()) } else { String::new() };
    let (prefix, op) = match data.effect_mode {
        EffectMode::GeometricMeanRatio => ("Ratio", "/"),
        EffectMode::SampleMedianDiff | EffectMode::HodgesLehmannMedianDiff => ("\u{0394} med", "\u{2212}"),
        EffectMode::ArithmeticMeanDiff => ("\u{0394}", "\u{2212}"),
    };
    let delta_lbl = format!("{prefix} = {} ({} {op} {}{ci_suffix})", format_point_value(data.diff), data.group_b.label, data.group_a.label);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain(delta_lbl),
        anchor_pt: PointPt::new(effect_x, left_r.bottom() + 13.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 7.5,
        rotation_deg: 0.0,
        color: Rgba8::rgb(45, 50, 58),
    }));
}

fn retain_positive_lognormal_observations(
    obs_a: &mut Vec<ObsPoint>,
    obs_b: &mut Vec<ObsPoint>,
    paired_links: &mut Vec<(f64, f64)>,
    is_paired: bool,
    warnings: &mut Vec<ChartWarning>,
) {
    if is_paired {
        let mut filtered_a = Vec::with_capacity(obs_a.len());
        let mut filtered_b = Vec::with_capacity(obs_b.len());
        let mut filtered_links = Vec::with_capacity(paired_links.len());
        let mut dropped = 0_usize;
        for ((oa, ob), link) in obs_a.drain(..).zip(obs_b.drain(..)).zip(paired_links.drain(..)) {
            if oa.value > 0.0 && ob.value > 0.0 {
                filtered_a.push(oa);
                filtered_b.push(ob);
                filtered_links.push(link);
            } else {
                dropped += 1;
            }
        }
        if dropped > 0 {
            warnings.push(ChartWarning::new(
                "non_positive_lognormal_value",
                format!("excluded {dropped} non-positive pair(s) from ratio/lognormal estimation plot"),
            ));
        }
        *obs_a = filtered_a;
        *obs_b = filtered_b;
        *paired_links = filtered_links;
    } else {
        let orig_total = obs_a.len() + obs_b.len();
        obs_a.retain(|o| o.value > 0.0);
        obs_b.retain(|o| o.value > 0.0);
        let dropped = orig_total.saturating_sub(obs_a.len() + obs_b.len());
        if dropped > 0 {
            warnings.push(ChartWarning::new(
                "non_positive_lognormal_value",
                format!("excluded {dropped} non-positive observation(s) from ratio/lognormal estimation plot"),
            ));
        }
    }
}

type EstimationStatsTuple = (f64, f64, f64, f64, f64, f64, f64, Option<(f64, f64)>);

fn summarize_paired_estimation(
    paired_links: &[(f64, f64)],
    confidence: ConfidenceLevel,
    effect_mode: EffectMode,
    linked_method: Option<TwoGroupMethod>,
) -> Option<EstimationStatsTuple> {
    if paired_links.len() < 2 {
        return None;
    }
    let vals_a: Vec<f64> = paired_links.iter().map(|&(a, _)| a).collect();
    let vals_b: Vec<f64> = paired_links.iter().map(|&(_, b)| b).collect();
    match effect_mode {
        EffectMode::GeometricMeanRatio => {
            let (ma, loa, hia) = group_geom_mean_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_geom_mean_ci(&vals_b, confidence)?;
            let res = ratio_paired_t_test(&vals_b, &vals_a, true, confidence).ok()?;
            let ratio = res.geometric_mean_ratio?;
            Some((ma, loa, hia, mb, lob, hib, ratio, res.geometric_mean_ratio_ci))
        }
        EffectMode::SampleMedianDiff => {
            let (ma, loa, hia) = group_median_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_median_ci(&vals_b, confidence)?;
            let res = paired_sign_test(&vals_b, &vals_a, true, confidence).ok()?;
            Some((ma, loa, hia, mb, lob, hib, res.median_difference, res.ci))
        }
        EffectMode::HodgesLehmannMedianDiff => {
            let (ma, loa, hia) = group_median_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_median_ci(&vals_b, confidence)?;
            let (est, ci) = if matches!(linked_method, Some(TwoGroupMethod::PairedSignTest)) {
                let res = paired_sign_test(&vals_b, &vals_a, true, confidence).ok()?;
                (res.median_difference, res.ci)
            } else {
                let res = wilcoxon_matched_pairs(&vals_b, &vals_a, true, confidence, false).ok()?;
                (res.hodges_lehmann_pseudomedian, res.hodges_lehmann_ci)
            };
            Some((ma, loa, hia, mb, lob, hib, est, ci))
        }
        EffectMode::ArithmeticMeanDiff => {
            let diffs: Vec<f64> = paired_links.iter().map(|&(a, b)| b - a).collect();
            let (ma, loa, hia) = group_mean_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_mean_ci(&vals_b, confidence)?;
            let (d, dlo, dhi) = group_mean_ci(&diffs, confidence)?;
            let zero_var = (dhi - dlo).abs() <= 1e-12 * d.abs().max(1.0);
            Some((ma, loa, hia, mb, lob, hib, d, (!zero_var).then_some((dlo, dhi))))
        }
    }
}

fn summarize_unpaired_estimation(
    obs_a: &[ObsPoint],
    obs_b: &[ObsPoint],
    confidence: ConfidenceLevel,
    effect_mode: EffectMode,
    welch: bool,
) -> Option<EstimationStatsTuple> {
    if obs_a.len() < 2 || obs_b.len() < 2 {
        return None;
    }
    let vals_a: Vec<f64> = obs_a.iter().map(|o| o.value).collect();
    let vals_b: Vec<f64> = obs_b.iter().map(|o| o.value).collect();
    match effect_mode {
        EffectMode::GeometricMeanRatio => {
            let (ma, loa, hia) = group_geom_mean_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_geom_mean_ci(&vals_b, confidence)?;
            let res = if welch {
                lognormal_welch_t_test(&vals_b, &vals_a, true, confidence).ok()?
            } else {
                lognormal_unpaired_t_test(&vals_b, &vals_a, true, confidence).ok()?
            };
            let ratio = res.geometric_mean_ratio?;
            Some((ma, loa, hia, mb, lob, hib, ratio, res.geometric_mean_ratio_ci))
        }
        EffectMode::SampleMedianDiff => {
            let (ma, loa, hia) = group_median_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_median_ci(&vals_b, confidence)?;
            let d = mb - ma;
            Some((ma, loa, hia, mb, lob, hib, d, None))
        }
        EffectMode::HodgesLehmannMedianDiff => {
            let (ma, loa, hia) = group_median_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_median_ci(&vals_b, confidence)?;
            let res = mann_whitney_u(&vals_b, &vals_a, true, confidence).ok()?;
            Some((ma, loa, hia, mb, lob, hib, res.hodges_lehmann_diff, res.hodges_lehmann_ci))
        }
        EffectMode::ArithmeticMeanDiff => {
            let (ma, loa, hia) = group_mean_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_mean_ci(&vals_b, confidence)?;
            let (d, ci_opt) = unpaired_diff_ci(&vals_b, &vals_a, confidence, welch)?;
            Some((ma, loa, hia, mb, lob, hib, d, ci_opt))
        }
    }
}

fn extract_estimation_data(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<EstimationData> {
    let mut confidence = ConfidenceLevel::DEFAULT_95;
    let mut linked_method: Option<TwoGroupMethod> = None;
    let mut linked_boot_spec: Option<BootstrapCiSpec> = None;
    let mut linked_res_opt: Option<&ResultSheet> = None;
    let mut stat_paired: Option<bool> = None;
    let mut welch = false;
    let mut effect_mode = EffectMode::ArithmeticMeanDiff;
    let mut preferred_cols: Option<(usize, usize)> = None;
    let mut mv_group_col: Option<usize> = None;
    let mut mv_resp_col: Option<usize> = None;
    let mut source_ds: Option<&DataSheet> = None;

    let want_paired_lines = effective_paired_lines(graph);
    let comp_mode = graph.spec.estimation.comparison_mode;

    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, |r| matches!(r.analysis.kind, AnalysisKind::TwoGroupComparison(_)))
        && let AnalysisKind::TwoGroupComparison(tg) = &res.analysis.kind
    {
        linked_res_opt = Some(res);
        confidence = res.analysis.confidence_level;
        linked_method = Some(tg.method);
        linked_boot_spec = tg.bootstrap_ci;
        let method_paired = matches!(
            tg.method,
            TwoGroupMethod::PairedT | TwoGroupMethod::RatioPairedT | TwoGroupMethod::WilcoxonSignedRank | TwoGroupMethod::PairedSignTest
        );
        stat_paired = Some(method_paired);
        if !method_paired && (want_paired_lines || comp_mode == EstimationComparisonMode::PairedRepeated) {
            warnings.push(ChartWarning::new(
                "paired_lines_ignored_for_unpaired_test",
                format!("paired slope lines ignored because linked {:?} analysis is unpaired", tg.method),
            ));
        }
        welch = matches!(tg.method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT);
        effect_mode = match tg.method {
            TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT | TwoGroupMethod::RatioPairedT => EffectMode::GeometricMeanRatio,
            TwoGroupMethod::PairedSignTest => EffectMode::SampleMedianDiff,
            TwoGroupMethod::MannWhitneyU | TwoGroupMethod::BrunnerMunzel | TwoGroupMethod::WilcoxonSignedRank | TwoGroupMethod::KolmogorovSmirnov => {
                EffectMode::HodgesLehmannMedianDiff
            }
            _ => EffectMode::ArithmeticMeanDiff,
        };
        if matches!(tg.method, TwoGroupMethod::KolmogorovSmirnov) {
            warnings.push(ChartWarning::new(
                "estimation_plot_ks_median_shift",
                "Kolmogorov-Smirnov tests distributional equality; floating difference axis displays Hodges-Lehmann median shift",
            ));
        }
        mv_group_col = tg.mv_group_column;
        mv_resp_col = tg.mv_response_column;
        if res.analysis.selected_data_sets.len() >= 2 {
            preferred_cols = Some((res.analysis.selected_data_sets[0], res.analysis.selected_data_sets[1]));
        }
        source_ds = resolve_analysis_source_data_sheet(res, graph, doc);
    } else if has_blocked_matching_result(graph, doc, |r| matches!(r.analysis.kind, AnalysisKind::TwoGroupComparison(_))) {
        return None;
    }

    if graph.spec.estimation.effect_size == EstimationEffectSize::MedianDifference && effect_mode == EffectMode::ArithmeticMeanDiff {
        effect_mode = EffectMode::SampleMedianDiff;
    }

    let is_paired = stat_paired.unwrap_or_else(|| match comp_mode {
        EstimationComparisonMode::PairedRepeated => true,
        EstimationComparisonMode::Auto => want_paired_lines,
        EstimationComparisonMode::SharedControl | EstimationComparisonMode::AdjacentPairs => false,
    });
    let draw_paired_lines = is_paired && (want_paired_lines || comp_mode == EstimationComparisonMode::PairedRepeated);

    let ds = source_ds.or_else(|| resolve_source_data_sheet_checked(graph, doc, warnings))?;
    let (label_a, mut obs_a, label_b, mut obs_b, mut paired_links) =
        extract_two_groups_from_sheet(ds, graph, preferred_cols, mv_group_col, mv_resp_col, is_paired, warnings)?;

    if effect_mode == EffectMode::GeometricMeanRatio {
        retain_positive_lognormal_observations(&mut obs_a, &mut obs_b, &mut paired_links, is_paired, warnings);
    }

    let (center_a, ci_a_lo, ci_a_hi, center_b, ci_b_lo, ci_b_hi, mut diff, mut diff_ci) = if is_paired {
        summarize_paired_estimation(&paired_links, confidence, effect_mode, linked_method)?
    } else {
        summarize_unpaired_estimation(&obs_a, &obs_b, confidence, effect_mode, welch)?
    };

    let use_bootstrap = linked_boot_spec.is_some()
        || linked_res_opt.is_none()
        || (graph.spec.estimation.effect_size == EstimationEffectSize::MedianDifference && effect_mode == EffectMode::SampleMedianDiff);

    let mut diff_density: Option<BootstrapDensityCurve> = None;
    if use_bootstrap {
        let boot_spec = linked_boot_spec.unwrap_or(graph.spec.estimation.bootstrap);
        let is_lognormal = effect_mode == EffectMode::GeometricMeanRatio;
        let (vals_a, vals_b): (Vec<f64>, Vec<f64>) = if is_paired {
            (paired_links.iter().map(|&(a, _)| a).collect(), paired_links.iter().map(|&(_, b)| b).collect())
        } else {
            (obs_a.iter().map(|o| o.value).collect(), obs_b.iter().map(|o| o.value).collect())
        };
        let eff_kind = if graph.spec.estimation.effect_size == EstimationEffectSize::MedianDifference
            || matches!(effect_mode, EffectMode::SampleMedianDiff | EffectMode::HodgesLehmannMedianDiff)
        {
            EstimationEffectSize::MedianDifference
        } else {
            EstimationEffectSize::MeanDifference
        };
        let (ctrl_col, test_col) = match (obs_a.first(), obs_b.first()) {
            (Some(oa), Some(ob)) if oa.source.col != ob.source.col => (Some(oa.source.col), Some(ob.source.col)),
            _ => preferred_cols.map_or((Some(0), Some(1)), |(a, b)| (Some(a), Some(b))),
        };
        let query = BootstrapQuery {
            linked_res: linked_res_opt,
            ctrl_col,
            test_col,
            a: &vals_b,
            b: &vals_a,
            paired: is_paired,
            effect: eff_kind,
            is_lognormal,
            confidence,
            spec: boot_spec,
        };
        match resolve_bootstrap_distribution(&query) {
            Ok(dist) => {
                // Only override parametric CI when bootstrap CI was explicitly requested on the linked
                // analysis or the graph is unlinked / explicitly showing SampleMedianDiff.
                if linked_boot_spec.is_some() || linked_res_opt.is_none() || effect_mode == EffectMode::SampleMedianDiff {
                    diff = dist.ci.estimate;
                    diff_ci = Some((dist.ci.lower, dist.ci.upper));
                    if effect_mode == EffectMode::HodgesLehmannMedianDiff {
                        effect_mode = EffectMode::SampleMedianDiff;
                    }
                }
                diff_density = dist.density;
            }
            Err(reason) => {
                warnings.push(ChartWarning::new(
                    "estimation_bootstrap_degenerate",
                    format!("bootstrap CI unavailable: {reason}"),
                ));
            }
        }
    }

    if diff_ci.is_none() {
        if !warnings.iter().any(|w| w.code == "estimation_bootstrap_degenerate") {
            let zero_var_groups = obs_a.windows(2).all(|w| (w[0].value - w[1].value).abs() <= 1e-12)
                && obs_b.windows(2).all(|w| (w[0].value - w[1].value).abs() <= 1e-12);
            if zero_var_groups {
                warnings.push(ChartWarning::new(
                    "estimation_bootstrap_degenerate",
                    "zero-variance groups: confidence interval omitted",
                ));
            }
        }
        warnings.push(ChartWarning::new(
            "estimation_plot_ci_unavailable",
            format!(
                "confidence interval could not be computed for the effect estimate at {:.0}% confidence; omitting CI whisker",
                confidence.percent()
            ),
        ));
    }

    Some(EstimationData {
        group_a: EstimationGroup { label: label_a, obs: obs_a, mean: center_a, ci_lo: ci_a_lo, ci_hi: ci_a_hi },
        group_b: EstimationGroup { label: label_b, obs: obs_b, mean: center_b, ci_lo: ci_b_lo, ci_hi: ci_b_hi },
        diff,
        diff_ci,
        diff_density,
        confidence,
        paired: is_paired,
        draw_paired_lines,
        effect_mode,
        paired_links: if is_paired { paired_links } else { Vec::new() },
    })
}

// ============================================================================
// Cumming Multi-Group & Standardized Contrast Estimation Layout (R26.7)
// ============================================================================

struct CummingGroup {
    label: String,
    col_index: usize,
    obs: Vec<ObsPoint>,
    center: f64,
    spread_lo: f64,
    spread_hi: f64,
    x_pos: f64,
    color: Rgba8,
}

struct CummingContrast {
    /// Index into `groups` beneath which this contrast's half-violin & CI whisker sits.
    plot_group_idx: usize,
    estimate: f64,
    ci: Option<(f64, f64)>,
    density: Option<BootstrapDensityCurve>,
    color: Rgba8,
}

struct CummingData {
    groups: Vec<CummingGroup>,
    contrasts: Vec<CummingContrast>,
    /// Paired line polylines (list of `(group_idx, value)` segments for each matched subject).
    paired_trajectories: Vec<Vec<(usize, f64)>>,
    effect: EstimationEffectSize,
    is_lognormal: bool,
    is_hodges_lehmann: bool,
    is_adjacent: bool,
    paired: bool,
    draw_paired_lines: bool,
    x_bounds: (f64, f64),
    cat_coords: Vec<(f64, String)>,
}

fn compute_cumming_bounds(data: &CummingData) -> ((f64, f64), (f64, f64), String) {
    let mut raw_min = f64::INFINITY;
    let mut raw_max = f64::NEG_INFINITY;
    for g in &data.groups {
        for o in &g.obs {
            raw_min = raw_min.min(o.value);
            raw_max = raw_max.max(o.value);
        }
        raw_min = raw_min.min(g.spread_lo).min(g.center);
        raw_max = raw_max.max(g.spread_hi).max(g.center);
    }
    if !raw_min.is_finite() || !raw_max.is_finite() {
        raw_min = if data.is_lognormal { 0.1 } else { 0.0 };
        raw_max = 1.0;
    }
    let raw_span = raw_max - raw_min;
    let raw_pad = if raw_span > 1e-12 { raw_span * 0.12 } else { raw_min.abs().max(1.0) * 0.15 };
    let raw_bounds = if data.is_lognormal {
        ((raw_min / 1.15).max(1e-12), (raw_max * 1.15).max(raw_min * 1.25))
    } else {
        (raw_min - raw_pad, raw_max + raw_pad)
    };

    let baseline = if data.is_lognormal { 1.0_f64 } else { 0.0_f64 };
    let mut eff_min = baseline;
    let mut eff_max = baseline;
    for c in &data.contrasts {
        eff_min = eff_min.min(c.estimate);
        eff_max = eff_max.max(c.estimate);
        if let Some((lo, hi)) = c.ci {
            eff_min = eff_min.min(lo);
            eff_max = eff_max.max(hi);
        }
        if let Some(ref d) = c.density {
            eff_min = eff_min.min(d.support_min);
            eff_max = eff_max.max(d.support_max);
        }
    }
    let mut eff_bounds = if data.is_lognormal {
        ((eff_min / 1.15).max(1e-12), (eff_max * 1.15).max(eff_min * 1.25))
    } else {
        let eff_span = eff_max - eff_min;
        let eff_pad = if eff_span > 1e-12 { eff_span * 0.14 } else { 0.5 };
        (eff_min - eff_pad, eff_max + eff_pad)
    };
    if data.effect == EstimationEffectSize::CliffsDelta {
        eff_bounds.0 = eff_bounds.0.clamp_or_lo(-1.05, -0.05);
        eff_bounds.1 = eff_bounds.1.clamp_or_lo(0.05, 1.05);
    }

    let base_title = if data.is_lognormal {
        if data.paired { "Ratio of paired geometric means" } else { "Ratio of geometric means" }
    } else if data.is_hodges_lehmann {
        if data.paired { "Hodges\u{2013}Lehmann shift" } else { "Hodges\u{2013}Lehmann diff." }
    } else {
        match (data.effect, data.paired) {
            (EstimationEffectSize::MeanDifference, true) => "Paired mean difference",
            (EstimationEffectSize::MeanDifference, false) => "Mean difference",
            (EstimationEffectSize::MedianDifference, true) => "Paired median difference",
            (EstimationEffectSize::MedianDifference, false) => "Median difference",
            (EstimationEffectSize::HedgesG, true) => "Hedges' g_z",
            (EstimationEffectSize::HedgesG, false) => "Hedges' g",
            (EstimationEffectSize::CliffsDelta, _) => "Cliff's \u{03b4}",
        }
    };
    let dir_suffix = if data.groups.len() == 2 {
        let op = if data.is_lognormal { "/" } else { "\u{2212}" };
        format!(" ({} {op} {})", data.groups[1].label, data.groups[0].label)
    } else if !data.is_adjacent {
        format!(" (vs. {})", data.groups[0].label)
    } else if data.is_lognormal {
        String::from(" (test / control)")
    } else {
        String::from(" (test \u{2212} control)")
    };
    (raw_bounds, eff_bounds, format!("{base_title}{dir_suffix}"))
}

fn emit_cumming_paired_trajectories(
    scene: &mut ChartScene,
    data: &CummingData,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    is_horizontal: bool,
    clip: RectPt,
) {
    if !data.draw_paired_lines {
        return;
    }
    let slope_stroke = solid_stroke(Rgba8::rgba(95, 105, 118, 155), 0.85, LineDashStyle::Solid);
    for traj in &data.paired_trajectories {
        let mut pts = Vec::with_capacity(traj.len());
        for &(gi, v) in traj {
            let mapped = if is_horizontal {
                x_axis.map_value(v).zip(y_axis.map_value(data.groups[gi].x_pos))
            } else {
                x_axis.map_value(data.groups[gi].x_pos).zip(y_axis.map_value(v))
            };
            if let Some(((_, px), (_, py))) = mapped {
                pts.push(PointPt::new(px, py));
            }
        }
        for win in pts.windows(2) {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(win[0], win[1]),
                fill: None,
                stroke: Some(slope_stroke),
                clip: Some(clip),
            });
        }
    }
}

fn emit_cumming_contrasts(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    data: &CummingData,
    eff_axes: (&SegmentedAxis, &SegmentedAxis),
    is_horizontal: bool,
    eff_rect: RectPt,
) {
    let (eff_x_axis, eff_y_axis) = eff_axes;
    let null_val = if data.is_lognormal { 1.0 } else { 0.0 };
    let zero_line = if is_horizontal {
        eff_x_axis.map_value(null_val).map(|(_, x0)| (PointPt::new(x0, eff_rect.y), PointPt::new(x0, eff_rect.bottom())))
    } else {
        eff_y_axis.map_value(null_val).map(|(_, y0)| (PointPt::new(eff_rect.x, y0), PointPt::new(eff_rect.right(), y0)))
    };
    if let Some((p0, p1)) = zero_line {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(p0, p1),
            fill: None,
            stroke: Some(solid_stroke(Rgba8::rgb(95, 105, 118), 0.9, LineDashStyle::Dashed)),
            clip: Some(eff_rect),
        });
    }

    let n_groups = data.groups.len().max(2) as f64;
    let max_half_extent = if is_horizontal {
        ((eff_rect.height / n_groups) * 0.42).clamp_or_lo(10.0, 26.0)
    } else {
        ((eff_rect.width / n_groups) * 0.42).clamp_or_lo(10.0, 28.0)
    };
    for c in &data.contrasts {
        let group_x = data.groups[c.plot_group_idx].x_pos;
        let Some((_, base_coord)) = (if is_horizontal { eff_y_axis.map_value(group_x) } else { eff_x_axis.map_value(group_x) }) else {
            continue;
        };
        let val_axis = if is_horizontal { eff_x_axis } else { eff_y_axis };
        if graph.spec.estimation.show_bootstrap_curve
            && let Some(ref dens) = c.density
            && dens.points.len() >= 2
        {
            emit_half_violin_polygon(
                scene,
                &HalfViolinSpec {
                    profile: &dens.points,
                    base_coord_pt: base_coord,
                    signed_max_width_pt: if is_horizontal { -max_half_extent } else { max_half_extent },
                    val_axis,
                    is_horizontal,
                    fill: FillPaint::solid(c.color.with_alpha(95)),
                    stroke: Some(StrokePaint::solid(c.color.with_alpha(190), 0.85)),
                    clip: eff_rect,
                },
            );
        }
        if let Some((ci_lo, ci_hi)) = c.ci
            && let (Some((_, p_lo)), Some((_, p_hi))) = (val_axis.map_value(ci_lo), val_axis.map_value(ci_hi))
        {
            if is_horizontal {
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(p_lo, base_coord), PointPt::new(p_hi, base_coord)),
                    fill: None,
                    stroke: Some(StrokePaint::solid(Rgba8::BLACK, 2.0)),
                    clip: Some(eff_rect),
                });
            } else {
                emit_vertical_whisker(scene, base_coord, p_lo, p_hi, 3.2, StrokePaint::solid(Rgba8::BLACK, 2.0), eff_rect);
            }
        }
        if let Some((_, p_est)) = val_axis.map_value(c.estimate) {
            let center = if is_horizontal { PointPt::new(p_est, base_coord) } else { PointPt::new(base_coord, p_est) };
            let marker = diag_circle_marker(Rgba8::BLACK, 6.2, 0.85);
            emit_marker(&mut scene.primitives, center, &marker, Some(eff_rect));
        }
    }
}

fn compile_cumming_horizontal(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    data: &CummingData,
    bounds: ((f64, f64), (f64, f64), &str, &str),
) {
    let (raw_bounds, eff_bounds, raw_y_title, contrast_title) = bounds;
    let mut frame_cfg = graph.clone();
    frame_cfg.spec.y2_axis = None;
    frame_cfg.spec.y_axis.title.clear();
    frame_cfg.spec.x_axis.title = raw_y_title.to_owned();
    let _ = update_plot_rect_for_labels(scene, &frame_cfg.spec, &data.cat_coords, PlotMarginConfig::default());
    let union_r = scene.plot_rect_pt;
    let gap_pt = 16.0_f64;
    let raw_w = ((union_r.width - gap_pt) * 0.57).max(40.0);
    let eff_w = (union_r.width - gap_pt - raw_w).max(36.0);
    let raw_rect = RectPt::new(union_r.x, union_r.y, raw_w, union_r.height);
    let eff_rect = RectPt::new(raw_rect.right() + gap_pt, union_r.y, eff_w, union_r.height);

    let mut left_graph = frame_cfg.clone();
    left_graph.spec.x_axis.segments = vec![AxisSegment::default()];
    left_graph.spec.y_axis.segments = vec![AxisSegment::default()];
    let raw_x_axis = SegmentedAxis::build_exact(&left_graph.spec.x_axis, raw_rect.x, raw_rect.right(), raw_bounds);
    let cat_y_axis = SegmentedAxis::build_exact(&left_graph.spec.y_axis, raw_rect.bottom(), raw_rect.y, data.x_bounds);
    scene.plot_rect_pt = raw_rect;
    render_cartesian_chrome_full(
        scene,
        &left_graph,
        doc,
        &ChromeAxes { x: &raw_x_axis, y: &cat_y_axis, y2: None, cat_x: None, cat_y: Some(&data.cat_coords) },
    );

    let mut right_graph = frame_cfg;
    right_graph.spec.title.clear();
    right_graph.spec.x_axis.title = contrast_title.to_owned();
    right_graph.spec.x_axis.segments = vec![AxisSegment::default()];
    right_graph.spec.y_axis.segments = vec![AxisSegment::default()];
    right_graph.spec.y_axis.show_tick_labels = false;
    let eff_x_axis = SegmentedAxis::build_exact(&right_graph.spec.x_axis, eff_rect.x, eff_rect.right(), eff_bounds);
    let eff_y_axis = SegmentedAxis::build_exact(&right_graph.spec.y_axis, eff_rect.bottom(), eff_rect.y, data.x_bounds);
    scene.plot_rect_pt = eff_rect;
    render_cartesian_chrome_full(
        scene,
        &right_graph,
        doc,
        &ChromeAxes { x: &eff_x_axis, y: &eff_y_axis, y2: None, cat_x: None, cat_y: Some(&data.cat_coords) },
    );

    emit_cumming_paired_trajectories(scene, data, &raw_x_axis, &cat_y_axis, true, raw_rect);
    let slot_h = if data.groups.len() >= 2 { ((raw_rect.height / (data.groups.len() as f64)) * 0.28).clamp_or_lo(5.0, 18.0) } else { 12.0 };
    for g in &data.groups {
        if let Some((_, cy)) = cat_y_axis.map_value(g.x_pos) {
            emit_cumming_raw_group(
                scene,
                &CummingRawGroupSlot {
                    graph,
                    group: g,
                    val_axis: &raw_x_axis,
                    center_coord: cy,
                    slot_half_span: slot_h,
                    clip: raw_rect,
                    paired: data.draw_paired_lines,
                    is_horizontal: true,
                },
            );
        }
    }
    emit_cumming_contrasts(scene, graph, data, (&eff_x_axis, &eff_y_axis), true, eff_rect);
    scene.plot_rect_pt = union_r;
}

fn compile_cumming_estimation(graph: &GraphSheet, doc: &ProjectDocument, scene: &mut ChartScene) -> Result<(), ChartError> {
    let Some(data) = extract_cumming_data(graph, doc, &mut scene.warnings) else {
        return emit_empty_diagnostic(
            scene,
            "empty_estimation_plot",
            "insufficient multi-group observations (need at least 2 finite values per group) for estimation plot",
        );
    };
    let (raw_bounds, eff_bounds, contrast_title) = compute_cumming_bounds(&data);
    let raw_y_title = if graph.spec.y_axis.title == "Y" || graph.spec.y_axis.title.trim().is_empty() {
        String::from("Value")
    } else {
        graph.spec.y_axis.title.clone()
    };

    if graph.spec.orientation == CartesianOrientation::Horizontal {
        compile_cumming_horizontal(graph, doc, scene, &data, (raw_bounds, eff_bounds, &raw_y_title, &contrast_title));
        return Ok(());
    }

    let policy = LocaleNumberPolicy::default();
    let mut preview_spec = graph.spec.clone();
    preview_spec.y2_axis = None;
    preview_spec.y_axis.title = raw_y_title.clone();
    preview_spec.x_axis.title.clear();
    let y_raw_preview = SegmentedAxis::build_exact(&AxisSpec::linear(&raw_y_title), scene.height_pt - 40.0, 20.0, raw_bounds);
    let y_eff_preview = SegmentedAxis::build_exact(&AxisSpec::linear(&contrast_title), scene.height_pt - 40.0, 20.0, eff_bounds);
    let y_preview_ticks: Vec<(f64, String)> =
        y_raw_preview.preview_tick_labels(&policy).into_iter().chain(y_eff_preview.preview_tick_labels(&policy)).map(|lbl| (0.0, lbl)).collect();
    let _ = update_plot_rect_for_labels(scene, &preview_spec, &y_preview_ticks, PlotMarginConfig::default());
    let union_r = scene.plot_rect_pt;

    let panel_gap = 16.0_f64;
    let raw_h = ((union_r.height - panel_gap) * 0.56).max(36.0);
    let eff_h = (union_r.height - panel_gap - raw_h).max(32.0);
    let raw_rect = RectPt::new(union_r.x, union_r.y, union_r.width, raw_h);
    let eff_rect = RectPt::new(union_r.x, raw_rect.bottom() + panel_gap, union_r.width, eff_h);

    let mut top_graph = graph.clone();
    top_graph.spec.y2_axis = None;
    top_graph.spec.y_axis.title = raw_y_title;
    top_graph.spec.y_axis.segments = vec![AxisSegment::default()];
    top_graph.spec.x_axis.title.clear();
    top_graph.spec.x_axis.show_tick_labels = false;
    top_graph.spec.x_axis.segments = vec![AxisSegment::default()];
    let top_x_axis = SegmentedAxis::build_exact(&top_graph.spec.x_axis, raw_rect.x, raw_rect.right(), data.x_bounds);
    let top_y_axis = SegmentedAxis::build_exact(&top_graph.spec.y_axis, raw_rect.bottom(), raw_rect.y, raw_bounds);
    scene.plot_rect_pt = raw_rect;
    render_cartesian_chrome_full(
        scene,
        &top_graph,
        doc,
        &ChromeAxes { x: &top_x_axis, y: &top_y_axis, y2: None, cat_x: Some(&data.cat_coords), cat_y: None },
    );

    let mut bot_graph = graph.clone();
    bot_graph.spec.title.clear();
    bot_graph.spec.y2_axis = None;
    bot_graph.spec.y_axis.title = contrast_title;
    bot_graph.spec.y_axis.segments = vec![AxisSegment::default()];
    if bot_graph.spec.x_axis.title == "X" {
        bot_graph.spec.x_axis.title.clear();
    }
    bot_graph.spec.x_axis.segments = vec![AxisSegment::default()];
    let bot_x_axis = SegmentedAxis::build_exact(&bot_graph.spec.x_axis, eff_rect.x, eff_rect.right(), data.x_bounds);
    let bot_y_axis = SegmentedAxis::build_exact(&bot_graph.spec.y_axis, eff_rect.bottom(), eff_rect.y, eff_bounds);
    scene.plot_rect_pt = eff_rect;
    render_cartesian_chrome_full(
        scene,
        &bot_graph,
        doc,
        &ChromeAxes { x: &bot_x_axis, y: &bot_y_axis, y2: None, cat_x: Some(&data.cat_coords), cat_y: None },
    );

    emit_cumming_paired_trajectories(scene, &data, &top_x_axis, &top_y_axis, false, raw_rect);
    let slot_half_w = ((raw_rect.width / (data.groups.len().max(2) as f64)) * 0.24).clamp_or_lo(5.0, 18.0);
    for g in &data.groups {
        if let Some((_, cx)) = top_x_axis.map_value(g.x_pos) {
            emit_cumming_raw_group(
                scene,
                &CummingRawGroupSlot {
                    graph,
                    group: g,
                    val_axis: &top_y_axis,
                    center_coord: cx,
                    slot_half_span: slot_half_w,
                    clip: raw_rect,
                    paired: data.draw_paired_lines,
                    is_horizontal: false,
                },
            );
        }
    }
    emit_cumming_contrasts(scene, graph, &data, (&bot_x_axis, &bot_y_axis), false, eff_rect);
    scene.plot_rect_pt = union_r;
    Ok(())
}

struct CummingRawGroupSlot<'a> {
    graph: &'a GraphSheet,
    group: &'a CummingGroup,
    val_axis: &'a SegmentedAxis,
    center_coord: f64,
    slot_half_span: f64,
    clip: RectPt,
    paired: bool,
    is_horizontal: bool,
}

fn emit_cumming_raw_group(scene: &mut ChartScene, slot: &CummingRawGroupSlot<'_>) {
    let mut mapped: Vec<(usize, f64, &ObsPoint)> = Vec::with_capacity(slot.group.obs.len());
    for (idx, obs) in slot.group.obs.iter().enumerate() {
        if let Some((_, pv)) = slot.val_axis.map_value(obs.value) {
            mapped.push((idx, pv, obs));
        }
    }
    let dot_r = 2.2_f64;
    let offsets = if slot.paired { vec![0.0_f64; mapped.len()] } else { compute_beeswarm_x_offsets(&mapped, dot_r * 2.1, slot.slot_half_span) };
    let base_marker = diag_circle_marker(slot.group.color.with_alpha(205), dot_r * 2.0, 0.4);
    for ((_, pv, obs), off) in mapped.into_iter().zip(offsets) {
        let Some(marker) = crate::resolve_overridden_marker_for_col(
            &slot.graph.spec,
            &obs.source.sheet_id,
            obs.source.col,
            obs.source.row,
            Some(obs.source.subcol),
            base_marker,
        ) else {
            continue;
        };
        let center_pt = if slot.is_horizontal { PointPt::new(pv, slot.center_coord + off) } else { PointPt::new(slot.center_coord + off, pv) };
        emit_marker(&mut scene.primitives, center_pt, &marker, Some(slot.clip));
        scene.plotted_points.push(PlottedPointMeta {
            center_pt,
            radius_pt: (marker.size_pt * 0.5).max(3.0),
            source_cell: obs.source.clone(),
            series_label: slot.group.label.clone(),
            value_summary: format!("{} = {}", slot.group.label, format_point_value(obs.value)),
        });
    }

    let gap_half = 2.2_f64;
    let bar_stroke = StrokePaint::solid(Rgba8::rgb(35, 40, 48), 1.4);
    let Some((_, v_c)) = slot.val_axis.map_value(slot.group.center) else {
        return;
    };
    let Some((_, v_lo)) = slot.val_axis.map_value(slot.group.spread_lo) else {
        return;
    };
    let Some((_, v_hi)) = slot.val_axis.map_value(slot.group.spread_hi) else {
        return;
    };
    if slot.is_horizontal {
        let bar_y = (slot.center_coord - if slot.paired { 7.0 } else { slot.slot_half_span + 4.0 }).max(slot.clip.y + 3.0);
        if v_lo < v_c - gap_half {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(v_lo, bar_y), PointPt::new(v_c - gap_half, bar_y)),
                fill: None,
                stroke: Some(bar_stroke),
                clip: Some(slot.clip),
            });
        }
        if v_hi > v_c + gap_half {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(v_c + gap_half, bar_y), PointPt::new(v_hi, bar_y)),
                fill: None,
                stroke: Some(bar_stroke),
                clip: Some(slot.clip),
            });
        }
    } else {
        let bar_x = (slot.center_coord + if slot.paired { 7.0 } else { slot.slot_half_span + 4.0 }).min(slot.clip.right() - 3.0);
        if v_hi < v_c - gap_half {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(bar_x, v_hi), PointPt::new(bar_x, v_c - gap_half)),
                fill: None,
                stroke: Some(bar_stroke),
                clip: Some(slot.clip),
            });
        }
        if v_lo > v_c + gap_half {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(bar_x, v_c + gap_half), PointPt::new(bar_x, v_lo)),
                fill: None,
                stroke: Some(bar_stroke),
                clip: Some(slot.clip),
            });
        }
    }
}

fn summarize_group_center_spread(vals: &[f64], use_median: bool, is_lognormal: bool) -> (f64, f64, f64) {
    if is_lognormal {
        let pos: Vec<f64> = vals.iter().copied().filter(|&v| v.is_finite() && v > 0.0).collect();
        if !pos.is_empty() {
            let ln_vals: Vec<f64> = pos.iter().map(|v| v.ln()).collect();
            if let Ok(m) = SummaryMoments::from_slice(&ln_vals) {
                let sd = m.sample_sd().unwrap_or(0.0);
                return (m.mean.exp(), (m.mean - sd).exp(), (m.mean + sd).exp());
            }
        }
    }
    if use_median {
        let sorted = sorted_finite(vals);
        if let Some((q1, med, q3)) = quartiles_hinge(&sorted) {
            return (med, q1, q3);
        }
    }
    if let Ok(m) = SummaryMoments::from_slice(vals) {
        let sd = m.sample_sd().unwrap_or(0.0);
        return (m.mean, m.mean - sd, m.mean + sd);
    }
    (0.0, 0.0, 0.0)
}

struct CummingLinkContext<'a> {
    confidence: ConfidenceLevel,
    linked_boot_spec: Option<BootstrapCiSpec>,
    linked_res_opt: Option<&'a ResultSheet>,
    linked_method: Option<TwoGroupMethod>,
    linked_two_group_paired: Option<bool>,
    is_lognormal: bool,
    is_hodges_lehmann: bool,
    selected_cols: Option<Vec<usize>>,
    source_ds: Option<&'a DataSheet>,
}

fn resolve_cumming_link_context<'a>(
    graph: &GraphSheet,
    doc: &'a ProjectDocument,
    warnings: &mut Vec<ChartWarning>,
) -> Option<CummingLinkContext<'a>> {
    let mut ctx = CummingLinkContext {
        confidence: ConfidenceLevel::DEFAULT_95,
        linked_boot_spec: None,
        linked_res_opt: None,
        linked_method: None,
        linked_two_group_paired: None,
        is_lognormal: false,
        is_hodges_lehmann: false,
        selected_cols: None,
        source_ds: None,
    };
    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, |r| {
        matches!(r.analysis.kind, AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_))
    }) {
        ctx.confidence = res.analysis.confidence_level;
        match &res.analysis.kind {
            AnalysisKind::TwoGroupComparison(tg) => {
                ctx.linked_res_opt = Some(res);
                ctx.linked_method = Some(tg.method);
                ctx.linked_boot_spec = tg.bootstrap_ci;
                ctx.linked_two_group_paired = Some(matches!(
                    tg.method,
                    TwoGroupMethod::PairedT | TwoGroupMethod::RatioPairedT | TwoGroupMethod::WilcoxonSignedRank | TwoGroupMethod::PairedSignTest
                ));
                if graph.spec.estimation.effect_size == EstimationEffectSize::MeanDifference {
                    ctx.is_lognormal =
                        matches!(tg.method, TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT | TwoGroupMethod::RatioPairedT);
                    ctx.is_hodges_lehmann = tg.bootstrap_ci.is_none()
                        && matches!(
                            tg.method,
                            TwoGroupMethod::MannWhitneyU
                                | TwoGroupMethod::BrunnerMunzel
                                | TwoGroupMethod::WilcoxonSignedRank
                                | TwoGroupMethod::KolmogorovSmirnov
                        );
                }
                if res.analysis.selected_data_sets.len() >= 2 {
                    ctx.selected_cols = Some(vec![res.analysis.selected_data_sets[0], res.analysis.selected_data_sets[1]]);
                }
            }
            AnalysisKind::OneWayAnova(_) if !res.analysis.selected_data_sets.is_empty() => {
                ctx.selected_cols = Some(res.analysis.selected_data_sets.clone());
            }
            _ => {}
        }
        ctx.source_ds = resolve_analysis_source_data_sheet(res, graph, doc);
    } else if has_blocked_matching_result(graph, doc, |r| {
        matches!(r.analysis.kind, AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_))
    }) {
        return None;
    }
    Some(ctx)
}

fn collect_cumming_raw_groups(graph: &GraphSheet, ds: &DataSheet, selected_cols: Option<&[usize]>) -> Option<Vec<(usize, String, Vec<ObsPoint>)>> {
    let mut raw_groups: Vec<(usize, String, Vec<ObsPoint>)> = Vec::new();
    match &ds.archetype {
        TableArchetype::Column(col) if col.data_sets.len() >= 2 => {
            let indices: Vec<usize> = selected_cols
                .map_or_else(|| (0..col.data_sets.len()).collect(), |s| s.iter().copied().filter(|&i| i < col.data_sets.len()).collect());
            for ci in indices {
                let (vals, lbl) = collect_ds_active_values_with_sources(ds, ci);
                let obs: Vec<ObsPoint> = vals.into_iter().map(|(value, source)| ObsPoint { value, source }).collect();
                if obs.len() >= 2 {
                    raw_groups.push((ci, lbl, obs));
                }
            }
        }
        TableArchetype::Grouped(g) if g.data_sets.len() >= 2 => {
            let indices: Vec<usize> =
                selected_cols.map_or_else(|| (0..g.data_sets.len()).collect(), |s| s.iter().copied().filter(|&i| i < g.data_sets.len()).collect());
            for ci in indices {
                let (vals, lbl) = collect_ds_active_values_with_sources(ds, ci);
                let obs: Vec<ObsPoint> = vals.into_iter().map(|(value, source)| ObsPoint { value, source }).collect();
                if obs.len() >= 2 {
                    raw_groups.push((ci, lbl, obs));
                }
            }
        }
        TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 2 => {
            let cat_idx = graph
                .spec
                .multivariate
                .as_ref()
                .map(|m| m.x_column)
                .filter(|&i| mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical))
                .or_else(|| mv.variables.iter().position(|v| v.role == VariableRole::Categorical));
            if let Some(ci) = cat_idx {
                let ri = graph.spec.multivariate.as_ref().map(|m| m.y_column).filter(|&i| i < mv.variables.len() && i != ci).or_else(|| {
                    mv.variables
                        .iter()
                        .enumerate()
                        .position(|(i, v)| i != ci && matches!(v.role, VariableRole::Continuous | VariableRole::Calculated))
                })?;
                for (lvl_idx, lvl) in column_categorical_levels(&mv.variables[ci], None).into_iter().enumerate() {
                    let mut obs = Vec::new();
                    for r in 0..mv.row_count() {
                        if cell_token(&mv.variables[ci], r).as_deref() == Some(lvl.as_str())
                            && let Some(val) = mv.variables[ri].cells.get(r).and_then(|c| c.active_number()).filter(|v| v.is_finite())
                        {
                            obs.push(ObsPoint { value: val, source: SourceCellId { sheet_id: ds.id.clone(), row: r, col: ri, subcol: 0 } });
                        }
                    }
                    if obs.len() >= 2 {
                        raw_groups.push((lvl_idx, lvl, obs));
                    }
                }
            } else {
                for vi in 0..mv.variables.len() {
                    let (vals, lbl) = collect_ds_active_values_with_sources(ds, vi);
                    let obs: Vec<ObsPoint> = vals.into_iter().map(|(value, source)| ObsPoint { value, source }).collect();
                    if obs.len() >= 2 {
                        raw_groups.push((vi, lbl, obs));
                    }
                }
            }
        }
        _ => return None,
    }
    Some(raw_groups)
}

fn build_cumming_contrasts(
    groups: &[CummingGroup],
    contrast_pairs: &[(usize, usize, usize)],
    is_paired: bool,
    effective_effect: EstimationEffectSize,
    ctx: &CummingLinkContext<'_>,
    boot_spec: BootstrapCiSpec,
    warnings: &mut Vec<ChartWarning>,
) -> Vec<CummingContrast> {
    let use_median = matches!(effective_effect, EstimationEffectSize::MedianDifference | EstimationEffectSize::CliffsDelta);
    let mut contrasts = Vec::with_capacity(contrast_pairs.len());
    for &(ctrl_idx, test_idx, plot_idx) in contrast_pairs {
        let (vals_test, vals_ctrl): (Vec<f64>, Vec<f64>) = if is_paired {
            let mut ctrl_by_row: BTreeMap<usize, f64> = BTreeMap::new();
            for o in &groups[ctrl_idx].obs {
                ctrl_by_row.insert(o.source.row, o.value);
            }
            let (mut vt, mut vc) = (Vec::new(), Vec::new());
            for o in &groups[test_idx].obs {
                if let Some(&cv) = ctrl_by_row.get(&o.source.row) {
                    vt.push(o.value);
                    vc.push(cv);
                }
            }
            (vt, vc)
        } else {
            (groups[test_idx].obs.iter().map(|o| o.value).collect(), groups[ctrl_idx].obs.iter().map(|o| o.value).collect())
        };

        if vals_test.len() < 2 || vals_ctrl.len() < 2 {
            warnings.push(ChartWarning::new(
                "estimation_bootstrap_degenerate",
                format!("insufficient matched observations for contrast {} vs {}", groups[test_idx].label, groups[ctrl_idx].label),
            ));
            continue;
        }

        if ctx.is_lognormal && ctx.linked_res_opt.is_some() && ctx.linked_boot_spec.is_none() {
            let ratio_res = match ctx.linked_method {
                Some(TwoGroupMethod::LognormalWelchT) => {
                    lognormal_welch_t_test(&vals_test, &vals_ctrl, true, ctx.confidence).ok().map(|r| (r.geometric_mean_ratio, r.geometric_mean_ratio_ci))
                }
                Some(TwoGroupMethod::RatioPairedT) => {
                    ratio_paired_t_test(&vals_test, &vals_ctrl, true, ctx.confidence).ok().map(|r| (r.geometric_mean_ratio, r.geometric_mean_ratio_ci))
                }
                _ => {
                    lognormal_unpaired_t_test(&vals_test, &vals_ctrl, true, ctx.confidence).ok().map(|r| (r.geometric_mean_ratio, r.geometric_mean_ratio_ci))
                }
            };
            if let Some((Some(est), ci_opt)) = ratio_res {
                contrasts.push(CummingContrast {
                    plot_group_idx: plot_idx,
                    estimate: est,
                    ci: ci_opt,
                    density: None,
                    color: groups[plot_idx].color,
                });
                continue;
            }
        }

        if ctx.is_hodges_lehmann && ctx.linked_res_opt.is_some() && ctx.linked_boot_spec.is_none() && effective_effect == EstimationEffectSize::MeanDifference {
            let hl_res = match ctx.linked_method {
                Some(TwoGroupMethod::WilcoxonSignedRank) => {
                    wilcoxon_matched_pairs(&vals_test, &vals_ctrl, true, ctx.confidence, false)
                        .ok()
                        .map(|r| (r.hodges_lehmann_pseudomedian, r.hodges_lehmann_ci))
                }
                Some(TwoGroupMethod::MannWhitneyU) => {
                    mann_whitney_u(&vals_test, &vals_ctrl, true, ctx.confidence).ok().map(|r| (r.hodges_lehmann_diff, r.hodges_lehmann_ci))
                }
                _ => None,
            };
            if let Some((est, ci_opt)) = hl_res {
                contrasts.push(CummingContrast {
                    plot_group_idx: plot_idx,
                    estimate: est,
                    ci: ci_opt,
                    density: None,
                    color: groups[plot_idx].color,
                });
                continue;
            }
        }

        let use_linked_res = if groups.len() == 2 { ctx.linked_res_opt } else { None };
        let query = BootstrapQuery {
            linked_res: use_linked_res,
            ctrl_col: Some(groups[ctrl_idx].col_index),
            test_col: Some(groups[test_idx].col_index),
            a: &vals_test,
            b: &vals_ctrl,
            paired: is_paired,
            effect: effective_effect,
            is_lognormal: ctx.is_lognormal,
            confidence: ctx.confidence,
            spec: boot_spec,
        };
        match resolve_bootstrap_distribution(&query) {
            Ok(dist) => contrasts.push(CummingContrast {
                plot_group_idx: plot_idx,
                estimate: dist.ci.estimate,
                ci: Some((dist.ci.lower, dist.ci.upper)),
                density: dist.density,
                color: groups[plot_idx].color,
            }),
            Err(reason) => {
                warnings.push(ChartWarning::new(
                    "estimation_bootstrap_degenerate",
                    format!("bootstrap CI unavailable for {} vs {}: {reason}", groups[test_idx].label, groups[ctrl_idx].label),
                ));
                let fallback_est = if ctx.is_lognormal {
                    let lt = SummaryMoments::from_slice(&vals_test.iter().map(|v| v.ln()).collect::<Vec<_>>()).map(|m| m.mean).unwrap_or(0.0);
                    let lc = SummaryMoments::from_slice(&vals_ctrl.iter().map(|v| v.ln()).collect::<Vec<_>>()).map(|m| m.mean).unwrap_or(0.0);
                    (lt - lc).exp()
                } else if use_median {
                    groups[test_idx].center - groups[ctrl_idx].center
                } else {
                    let mt = SummaryMoments::from_slice(&vals_test).map(|m| m.mean).unwrap_or(0.0);
                    let mc = SummaryMoments::from_slice(&vals_ctrl).map(|m| m.mean).unwrap_or(0.0);
                    mt - mc
                };
                if fallback_est.is_finite() && effective_effect != EstimationEffectSize::HedgesG {
                    contrasts.push(CummingContrast {
                        plot_group_idx: plot_idx,
                        estimate: fallback_est,
                        ci: None,
                        density: None,
                        color: groups[plot_idx].color,
                    });
                }
            }
        }
    }
    contrasts
}

fn extract_cumming_data(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<CummingData> {
    let est_spec = &graph.spec.estimation;
    let ctx = resolve_cumming_link_context(graph, doc, warnings)?;
    let ds = ctx.source_ds.or_else(|| resolve_source_data_sheet_checked(graph, doc, warnings))?;
    let mut raw_groups = collect_cumming_raw_groups(graph, ds, ctx.selected_cols.as_deref())?;
    if ctx.is_lognormal {
        let mut dropped = 0_usize;
        for (_, _, obs) in &mut raw_groups {
            let orig = obs.len();
            obs.retain(|o| o.value > 0.0);
            dropped += orig.saturating_sub(obs.len());
        }
        if dropped > 0 {
            warnings.push(ChartWarning::new(
                "non_positive_lognormal_value",
                format!("excluded {dropped} non-positive observation(s) from ratio/lognormal estimation plot"),
            ));
        }
        raw_groups.retain(|(_, _, obs)| obs.len() >= 2);
    }
    if raw_groups.len() < 2 {
        return None;
    }

    let mode = est_spec.comparison_mode;
    let is_adjacent = mode == EstimationComparisonMode::AdjacentPairs;
    if is_adjacent && raw_groups.len() % 2 == 1 {
        warnings.push(ChartWarning::new("estimation_adjacent_trailing_column", "adjacent-pairs mode ignored trailing unpaired column"));
        raw_groups.pop();
    }
    if raw_groups.len() < 2 {
        return None;
    }

    let want_paired_lines = effective_paired_lines(graph);
    let is_paired = match ctx.linked_two_group_paired {
        Some(linked_paired) => {
            if !linked_paired && (want_paired_lines || mode == EstimationComparisonMode::PairedRepeated) {
                warnings.push(ChartWarning::new(
                    "paired_lines_ignored_for_unpaired_test",
                    format!(
                        "paired slope lines ignored because linked {:?} analysis is unpaired",
                        ctx.linked_method.unwrap_or(TwoGroupMethod::UnpairedT)
                    ),
                ));
            }
            linked_paired
        }
        None => match mode {
            EstimationComparisonMode::PairedRepeated => true,
            EstimationComparisonMode::Auto => want_paired_lines,
            EstimationComparisonMode::SharedControl | EstimationComparisonMode::AdjacentPairs => false,
        },
    };
    let draw_paired_lines = is_paired && (want_paired_lines || mode == EstimationComparisonMode::PairedRepeated);

    let use_median = matches!(est_spec.effect_size, EstimationEffectSize::MedianDifference | EstimationEffectSize::CliffsDelta);
    let mut x_positions: Vec<f64> = Vec::with_capacity(raw_groups.len());
    let mut cur_x = 0.0_f64;
    for idx in 0..raw_groups.len() {
        if idx > 0 {
            cur_x += if is_adjacent && idx % 2 == 0 { 1.45 } else { 1.0 };
        }
        x_positions.push(cur_x);
    }

    let mut groups: Vec<CummingGroup> = Vec::with_capacity(raw_groups.len());
    let mut cat_coords: Vec<(f64, String)> = Vec::with_capacity(raw_groups.len());
    for (idx, (col_index, label, obs)) in raw_groups.into_iter().enumerate() {
        let vals: Vec<f64> = obs.iter().map(|o| o.value).collect();
        let (center, spread_lo, spread_hi) = summarize_group_center_spread(&vals, use_median, ctx.is_lognormal);
        let color = if is_adjacent { graph.spec.palette.color_at(idx / 2) } else { graph.spec.palette.color_at(idx) };
        let x_pos = x_positions[idx];
        cat_coords.push((x_pos, label.clone()));
        groups.push(CummingGroup { label, col_index, obs, center, spread_lo, spread_hi, x_pos, color });
    }
    let x_bounds = (-0.55, x_positions.last().copied().unwrap_or(1.0) + 0.55);

    let contrast_pairs: Vec<(usize, usize, usize)> = if is_adjacent {
        (0..(groups.len() / 2)).map(|m| (2 * m, 2 * m + 1, 2 * m + 1)).collect()
    } else {
        (1..groups.len()).map(|j| (0, j, j)).collect()
    };

    let mut paired_trajectories: Vec<Vec<(usize, f64)>> = Vec::new();
    if is_paired {
        let mut by_row: BTreeMap<usize, Vec<(usize, f64)>> = BTreeMap::new();
        for (gi, g) in groups.iter().enumerate() {
            for o in &g.obs {
                by_row.entry(o.source.row).or_default().push((gi, o.value));
            }
        }
        for (_, mut segs) in by_row {
            if segs.len() >= 2 {
                segs.sort_by_key(|&(gi, _)| gi);
                paired_trajectories.push(segs);
            }
        }
    }

    let mut effective_effect = est_spec.effect_size;
    if is_paired && effective_effect == EstimationEffectSize::CliffsDelta {
        warnings.push(ChartWarning::new(
            "cliffs_delta_unpaired_only",
            "Cliff's delta requires an unpaired comparison; falling back to paired median difference",
        ));
        effective_effect = EstimationEffectSize::MedianDifference;
    }

    let contrasts = build_cumming_contrasts(
        &groups,
        &contrast_pairs,
        is_paired,
        effective_effect,
        &ctx,
        ctx.linked_boot_spec.unwrap_or(est_spec.bootstrap),
        warnings,
    );
    if contrasts.is_empty() {
        return None;
    }

    Some(CummingData {
        groups,
        contrasts,
        paired_trajectories,
        effect: effective_effect,
        is_lognormal: ctx.is_lognormal,
        is_hodges_lehmann: ctx.is_hodges_lehmann,
        is_adjacent,
        paired: is_paired,
        draw_paired_lines,
        x_bounds,
        cat_coords,
    })
}

// ============================================================================
// Shared Extraction Helpers
// ============================================================================

type ExtractedTwoGroups = (String, Vec<ObsPoint>, String, Vec<ObsPoint>, Vec<(f64, f64)>);

fn extract_unpaired_col_pair(ds: &DataSheet, ca: usize, cb: usize) -> ExtractedTwoGroups {
    let (raw_a, la) = collect_ds_active_values_with_sources(ds, ca);
    let (raw_b, lb) = collect_ds_active_values_with_sources(ds, cb);
    let obs_a = raw_a.into_iter().map(|(value, source)| ObsPoint { value, source }).collect();
    let obs_b = raw_b.into_iter().map(|(value, source)| ObsPoint { value, source }).collect();
    (la, obs_a, lb, obs_b, Vec::new())
}

fn extract_paired_col_pair(
    ds: &DataSheet,
    row_count: usize,
    cols: (usize, usize),
    labels: (String, String),
    cell_val: impl Fn(usize, usize) -> Option<f64>,
) -> ExtractedTwoGroups {
    let (ca, cb) = cols;
    let mut obs_a = Vec::new();
    let mut obs_b = Vec::new();
    let mut links = Vec::new();
    for r in 0..row_count {
        if let (Some(va), Some(vb)) = (cell_val(ca, r), cell_val(cb, r)) {
            obs_a.push(ObsPoint { value: va, source: SourceCellId { sheet_id: ds.id.clone(), row: r, col: ca, subcol: 0 } });
            obs_b.push(ObsPoint { value: vb, source: SourceCellId { sheet_id: ds.id.clone(), row: r, col: cb, subcol: 0 } });
            links.push((va, vb));
        }
    }
    (labels.0, obs_a, labels.1, obs_b, links)
}

fn pair_mv_groups(
    raw_a: Vec<(ObsPoint, Option<String>)>,
    raw_b: Vec<(ObsPoint, Option<String>)>,
    warnings: &mut Vec<ChartWarning>,
) -> (Vec<ObsPoint>, Vec<ObsPoint>, Vec<(f64, f64)>) {
    let orig_a = raw_a.len();
    let orig_b = raw_b.len();
    let all_labeled = !raw_a.is_empty() && !raw_b.is_empty() && raw_a.iter().all(|(_, id)| id.is_some()) && raw_b.iter().all(|(_, id)| id.is_some());

    let mut matched_a = Vec::new();
    let mut matched_b = Vec::new();
    let mut links = Vec::new();

    if all_labeled {
        let mut by_id_b: BTreeMap<String, Vec<ObsPoint>> = BTreeMap::new();
        for (pt, id_opt) in raw_b {
            if let Some(id) = id_opt {
                by_id_b.entry(id).or_default().push(pt);
            }
        }
        for bucket in by_id_b.values_mut() {
            bucket.reverse();
        }
        for (pa, id_opt) in raw_a {
            if let Some(id) = id_opt
                && let Some(bucket) = by_id_b.get_mut(&id)
                && let Some(pb) = bucket.pop()
            {
                links.push((pa.value, pb.value));
                matched_a.push(pa);
                matched_b.push(pb);
            }
        }
    } else {
        for ((pa, _), (pb, _)) in raw_a.into_iter().zip(raw_b) {
            links.push((pa.value, pb.value));
            matched_a.push(pa);
            matched_b.push(pb);
        }
    }

    let dropped = orig_a.saturating_sub(matched_a.len()) + orig_b.saturating_sub(matched_b.len());
    if dropped > 0 {
        warnings.push(ChartWarning::new(
            "unmatched_mv_paired_observations_omitted",
            format!("excluded {dropped} unmatched observation(s) in paired MultipleVariables estimation plot"),
        ));
    }
    (matched_a, matched_b, links)
}

fn extract_two_groups_from_sheet(
    ds: &DataSheet,
    graph: &GraphSheet,
    preferred_cols: Option<(usize, usize)>,
    mv_group_col: Option<usize>,
    mv_resp_col: Option<usize>,
    paired: bool,
    warnings: &mut Vec<ChartWarning>,
) -> Option<ExtractedTwoGroups> {
    match &ds.archetype {
        TableArchetype::Column(col) if col.data_sets.len() >= 2 => {
            let (ca, cb) = preferred_cols
                .filter(|&(a, b)| a < col.data_sets.len() && b < col.data_sets.len() && a != b)
                .or_else(|| {
                    if graph.spec.series.len() >= 2 {
                        let a = graph.spec.series[0].data_set_index;
                        let b = graph.spec.series[1].data_set_index;
                        (a < col.data_sets.len() && b < col.data_sets.len() && a != b).then_some((a, b))
                    } else {
                        None
                    }
                })
                .unwrap_or((0, 1));
            if paired {
                Some(extract_paired_col_pair(
                    ds,
                    col.row_count(),
                    (ca, cb),
                    (col.data_sets[ca].title.clone(), col.data_sets[cb].title.clone()),
                    |c, r| col.data_sets[c].cells.get(r).and_then(|s| s.first()).and_then(|cell| cell.active_number()).filter(|v| v.is_finite()),
                ))
            } else {
                Some(extract_unpaired_col_pair(ds, ca, cb))
            }
        }
        TableArchetype::Grouped(g) if g.data_sets.len() >= 2 => {
            let (ca, cb) = preferred_cols.filter(|&(a, b)| a < g.data_sets.len() && b < g.data_sets.len() && a != b).unwrap_or((0, 1));
            if paired {
                let label_a = g.data_sets[ca].title.clone();
                let label_b = g.data_sets[cb].title.clone();
                let mut obs_a = Vec::new();
                let mut obs_b = Vec::new();
                let mut links = Vec::new();
                let pre_sum = g.subcolumn_mode.is_pre_summarized();
                for r in 0..g.row_count() {
                    let (Some(row_a), Some(row_b)) = (g.data_sets[ca].cells.get(r), g.data_sets[cb].cells.get(r)) else {
                        continue;
                    };
                    let sub_count = if pre_sum { 1.min(row_a.len()).min(row_b.len()) } else { row_a.len().min(row_b.len()) };
                    for sub in 0..sub_count {
                        if let (Some(va), Some(vb)) = (
                            row_a.get(sub).and_then(|c| c.active_number()).filter(|v| v.is_finite()),
                            row_b.get(sub).and_then(|c| c.active_number()).filter(|v| v.is_finite()),
                        ) {
                            obs_a.push(ObsPoint { value: va, source: SourceCellId { sheet_id: ds.id.clone(), row: r, col: ca, subcol: sub } });
                            obs_b.push(ObsPoint { value: vb, source: SourceCellId { sheet_id: ds.id.clone(), row: r, col: cb, subcol: sub } });
                            links.push((va, vb));
                        }
                    }
                }
                Some((label_a, obs_a, label_b, obs_b, links))
            } else {
                Some(extract_unpaired_col_pair(ds, ca, cb))
            }
        }
        TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 2 => {
            let cat_idx = mv_group_col
                .filter(|&i| i < mv.variables.len())
                .or_else(|| {
                    graph
                        .spec
                        .multivariate
                        .as_ref()
                        .map(|m| m.x_column)
                        .filter(|&i| mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical))
                })
                .or_else(|| mv.variables.iter().position(|v| v.role == VariableRole::Categorical));
            if let Some(ci) = cat_idx {
                let ri = mv_resp_col
                    .filter(|&i| i < mv.variables.len() && i != ci)
                    .or_else(|| graph.spec.multivariate.as_ref().map(|m| m.y_column).filter(|&i| i < mv.variables.len() && i != ci))
                    .or_else(|| {
                        mv.variables
                            .iter()
                            .enumerate()
                            .position(|(i, v)| i != ci && matches!(v.role, VariableRole::Continuous | VariableRole::Calculated))
                    })?;
                let cat_col = &mv.variables[ci];
                let resp_col = &mv.variables[ri];
                let subj_col = mv.variables.iter().position(|v| v.role == VariableRole::Label);
                let levels = column_categorical_levels(cat_col, None);
                if levels.len() < 2 {
                    return None;
                }
                let la = levels[0].clone();
                let lb = levels[1].clone();
                let mut raw_a: Vec<(ObsPoint, Option<String>)> = Vec::new();
                let mut raw_b: Vec<(ObsPoint, Option<String>)> = Vec::new();
                for r in 0..mv.row_count() {
                    if let (Some(tok), Some(val)) =
                        (cell_token(cat_col, r), resp_col.cells.get(r).and_then(|c| c.active_number()).filter(|v| v.is_finite()))
                    {
                        let pt = ObsPoint { value: val, source: SourceCellId { sheet_id: ds.id.clone(), row: r, col: ri, subcol: 0 } };
                        let subj = subj_col.and_then(|sc| cell_token(&mv.variables[sc], r));
                        if tok == la {
                            raw_a.push((pt, subj));
                        } else if tok == lb {
                            raw_b.push((pt, subj));
                        }
                    }
                }
                if paired {
                    let (obs_a, obs_b, links) = pair_mv_groups(raw_a, raw_b, warnings);
                    return Some((la, obs_a, lb, obs_b, links));
                }
                let obs_a = raw_a.into_iter().map(|(pt, _)| pt).collect();
                let obs_b = raw_b.into_iter().map(|(pt, _)| pt).collect();
                return Some((la, obs_a, lb, obs_b, Vec::new()));
            }
            let (ca, cb) = preferred_cols.filter(|&(a, b)| a < mv.variables.len() && b < mv.variables.len() && a != b).unwrap_or((0, 1));
            if paired {
                Some(extract_paired_col_pair(
                    ds,
                    mv.row_count(),
                    (ca, cb),
                    (mv.variables[ca].title.clone(), mv.variables[cb].title.clone()),
                    |c, r| mv.variables[c].cells.get(r).and_then(|cell| cell.active_number()).filter(|v| v.is_finite()),
                ))
            } else {
                Some(extract_unpaired_col_pair(ds, ca, cb))
            }
        }
        _ => None,
    }
}

fn group_geom_mean_ci(vals: &[f64], confidence: ConfidenceLevel) -> Option<(f64, f64, f64)> {
    if vals.len() < 2 || vals.iter().any(|&v| !v.is_finite() || v <= 0.0) {
        return None;
    }
    let ln_vals: Vec<f64> = vals.iter().map(|v| v.ln()).collect();
    let (m_ln, lo_ln, hi_ln) = group_mean_ci(&ln_vals, confidence)?;
    Some((m_ln.exp(), lo_ln.exp(), hi_ln.exp()))
}

fn group_median_ci(vals: &[f64], confidence: ConfidenceLevel) -> Option<(f64, f64, f64)> {
    let sorted = sorted_finite(vals);
    if sorted.len() < 2 {
        return None;
    }
    let med = quantile_type6_sorted(&sorted, 0.5)?;
    let (lo, hi) = match exact_binomial_median_ci(vals, confidence) {
        Ok(mci) => (mci.lower, mci.upper),
        Err(_) => quartiles_hinge(&sorted).map_or((med, med), |(q1, _, q3)| (q1, q3)),
    };
    Some((med, lo, hi))
}

fn group_mean_ci(vals: &[f64], confidence: ConfidenceLevel) -> Option<(f64, f64, f64)> {
    if vals.len() < 2 {
        return None;
    }
    let mom = SummaryMoments::from_slice(vals).ok()?;
    let sd = mom.sample_sd().unwrap_or(0.0);
    let n = vals.len() as f64;
    let se = sd / n.sqrt();
    let half = if se > 0.0 {
        let t_crit = student_t_two_sided_isf(confidence.alpha(), n - 1.0).ok()?;
        t_crit * se
    } else {
        0.0
    };
    Some((mom.mean, mom.mean - half, mom.mean + half))
}

fn unpaired_diff_ci(a: &[f64], b: &[f64], confidence: ConfidenceLevel, welch: bool) -> Option<(f64, Option<(f64, f64)>)> {
    if a.len() < 2 || b.len() < 2 {
        return None;
    }
    let ma = SummaryMoments::from_slice(a).ok()?;
    let mb = SummaryMoments::from_slice(b).ok()?;
    let na = a.len() as f64;
    let nb = b.len() as f64;
    let va = ma.sample_variance().unwrap_or(0.0);
    let vb = mb.sample_variance().unwrap_or(0.0);
    let diff = ma.mean - mb.mean;
    let (se, df) = if welch {
        let se2 = va / na + vb / nb;
        if se2 <= 0.0 {
            return Some((diff, None));
        }
        let qa = va / na;
        let qb = vb / nb;
        let denom = (qa * qa) / (na - 1.0) + (qb * qb) / (nb - 1.0);
        let df_w = if denom > 0.0 { (se2 * se2) / denom } else { na + nb - 2.0 };
        (se2.sqrt(), df_w.max(1.0))
    } else {
        let df_p = na + nb - 2.0;
        let sp2 = ((na - 1.0) * va + (nb - 1.0) * vb) / df_p;
        let se2 = sp2 * (1.0 / na + 1.0 / nb);
        if se2 <= 0.0 {
            return Some((diff, None));
        }
        (se2.sqrt(), df_p)
    };
    let t_crit = student_t_two_sided_isf(confidence.alpha(), df).ok()?;
    let half = t_crit * se;
    Some((diff, Some((diff - half, diff + half))))
}
