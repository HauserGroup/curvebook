use std::collections::BTreeMap;

use curvebook_doc::{
    AnalysisKind, BootstrapCiSpec, DataSheet, EstimationComparisonMode, EstimationEffectSize, GraphSheet, IntervalCoverage, OneWayMethod,
    PairedTrimmedEstimand, ProjectDocument, ResultSheet, TableArchetype, TwoGroupMethod, VariableRole,
};
use curvebook_math::sum::SummaryMoments;
use curvebook_math::{ConfidenceLevel, sorted_finite, varies_only_by_rounding};
use curvebook_palette::Rgba8;
use curvebook_stats::bootstrap::{BootstrapDensityCurve, two_group_cliffs_delta_stat};
use curvebook_stats::column::summarize_trimmed_mean;
use curvebook_stats::common::{paired_diffs_vary_only_by_rounding, quartiles_hinge};
use curvebook_stats::two_group::{
    lognormal_unpaired_t_test, lognormal_welch_t_test, mann_whitney_u, paired_sign_test, ratio_paired_t_test, wilcoxon_matched_pairs,
};

use super::super::super::multivariate::{cell_token, column_categorical_levels};
use super::super::{
    collect_ds_active_values_with_sources, find_matching_result_where_checked, has_blocked_matching_result, resolve_analysis_source_data_sheet,
    resolve_source_data_sheet_checked,
};
use super::shared::{
    BootstrapQuery, ObsPoint, TrimmedContrastQuery, effective_paired_lines, group_mean_ci, resolve_bootstrap_distribution, resolve_trimmed_contrast,
    sanitize_ci_bounds, unpaired_diff_ci,
};
use crate::scene::{ChartWarning, SourceCellId};

pub(super) struct CummingGroup {
    pub(super) label: String,
    pub(super) col_index: usize,
    pub(super) obs: Vec<ObsPoint>,
    pub(super) center: f64,
    pub(super) spread_lo: f64,
    pub(super) spread_hi: f64,
    pub(super) x_pos: f64,
    pub(super) color: Rgba8,
}

pub(super) struct CummingContrast {
    /// Index into `groups` beneath which this contrast's half-violin & CI whisker sits.
    pub(super) plot_group_idx: usize,
    pub(super) estimate: f64,
    pub(super) ci: Option<(f64, f64)>,
    pub(super) ci_coverage: Option<IntervalCoverage>,
    pub(super) density: Option<BootstrapDensityCurve>,
    pub(super) color: Rgba8,
}

pub(super) struct CummingData {
    pub(super) groups: Vec<CummingGroup>,
    pub(super) contrasts: Vec<CummingContrast>,
    pub(super) control_group_idx: usize,
    /// Paired line polylines (list of `(group_idx, value)` segments for each matched subject).
    pub(super) paired_trajectories: Vec<Vec<(usize, f64)>>,
    pub(super) effect: EstimationEffectSize,
    pub(super) is_lognormal: bool,
    pub(super) is_hodges_lehmann: bool,
    pub(super) is_trimmed: bool,
    pub(super) is_rank_based: bool,
    pub(super) is_adjacent: bool,
    pub(super) paired: bool,
    pub(super) draw_paired_lines: bool,
    pub(super) x_bounds: (f64, f64),
    pub(super) cat_coords: Vec<(f64, String)>,
}

struct CummingLinkContext<'a> {
    confidence: ConfidenceLevel,
    linked_boot_spec: Option<BootstrapCiSpec>,
    linked_res_opt: Option<&'a ResultSheet>,
    has_linked_analysis: bool,
    is_one_way_anova: bool,
    is_rm_one_way: bool,
    linked_method: Option<TwoGroupMethod>,
    linked_two_group_paired: Option<bool>,
    is_lognormal: bool,
    is_hodges_lehmann: bool,
    is_rank_based: bool,
    is_sample_median: bool,
    is_trimmed: bool,
    trim_proportion: f64,
    paired_trimmed_estimand: PairedTrimmedEstimand,
    selected_cols: Option<Vec<usize>>,
    mv_group_col: Option<usize>,
    mv_resp_col: Option<usize>,
    subject_variable: Option<usize>,
    linked_control_col: Option<usize>,
    reverse_direction: bool,
    source_ds: Option<&'a DataSheet>,
}

fn summarize_group_center_spread(vals: &[f64], use_median: bool, ctx: &CummingLinkContext<'_>) -> (f64, f64, f64) {
    if ctx.is_lognormal {
        let pos: Vec<f64> = vals.iter().copied().filter(|&v| v.is_finite() && v > 0.0).collect();
        if !pos.is_empty() {
            let ln_vals: Vec<f64> = pos.iter().map(|v| v.ln()).collect();
            if let Ok(m) = SummaryMoments::from_slice(&ln_vals) {
                let gm = m.mean.exp();
                if varies_only_by_rounding(&pos) || !gm.is_finite() {
                    return (gm, gm, gm);
                }
                let sd = m.sample_sd().unwrap_or(0.0);
                let (lo, hi) = ((m.mean - sd).exp(), (m.mean + sd).exp());
                return if lo.is_finite() && hi.is_finite() && lo < hi { (gm, lo, hi) } else { (gm, gm, gm) };
            }
        }
    }
    if ctx.is_trimmed
        && let Ok(tm) = summarize_trimmed_mean(vals, ctx.trim_proportion, ctx.confidence)
    {
        let (lo, hi) = if varies_only_by_rounding(vals) {
            (tm.trimmed_mean, tm.trimmed_mean)
        } else {
            tm.trimmed_mean_ci.unwrap_or((tm.trimmed_mean, tm.trimmed_mean))
        };
        return (tm.trimmed_mean, lo, hi);
    }
    if use_median {
        let sorted = sorted_finite(vals);
        if let Some((q1, med, q3)) = quartiles_hinge(&sorted) {
            return if varies_only_by_rounding(&sorted) { (med, med, med) } else { (med, q1, q3) };
        }
    }
    if let Ok(m) = SummaryMoments::from_slice(vals) {
        if varies_only_by_rounding(vals) {
            return (m.mean, m.mean, m.mean);
        }
        let sd = m.sample_sd().unwrap_or(0.0);
        let (lo, hi) = (m.mean - sd, m.mean + sd);
        return if sd.is_finite() && lo.is_finite() && hi.is_finite() && lo < hi { (m.mean, lo, hi) } else { (m.mean, m.mean, m.mean) };
    }
    (0.0, 0.0, 0.0)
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
        has_linked_analysis: false,
        is_one_way_anova: false,
        is_rm_one_way: false,
        linked_method: None,
        linked_two_group_paired: None,
        is_lognormal: false,
        is_hodges_lehmann: false,
        is_rank_based: false,
        is_sample_median: false,
        is_trimmed: false,
        trim_proportion: 0.20,
        paired_trimmed_estimand: PairedTrimmedEstimand::WithinPairDifferences,
        selected_cols: None,
        mv_group_col: None,
        mv_resp_col: None,
        subject_variable: None,
        linked_control_col: None,
        reverse_direction: false,
        source_ds: None,
    };
    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, |r| {
        matches!(r.analysis.kind, AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_))
    }) {
        ctx.has_linked_analysis = true;
        ctx.confidence = res.analysis.confidence_level;
        match &res.analysis.kind {
            AnalysisKind::TwoGroupComparison(tg) => {
                ctx.linked_res_opt = Some(res);
                ctx.linked_method = Some(tg.method);
                ctx.linked_boot_spec = tg.bootstrap_ci;
                ctx.linked_two_group_paired = Some(tg.method.is_paired());
                ctx.trim_proportion = tg.trim_proportion;
                ctx.paired_trimmed_estimand = tg.paired_trimmed_estimand;
                ctx.mv_group_col = tg.mv_group_column;
                ctx.mv_resp_col = tg.mv_response_column;
                ctx.subject_variable = tg.subject_variable;
                ctx.reverse_direction = !tg.effective_difference_direction().is_reversed();
                if graph.spec.estimation.effect_size == EstimationEffectSize::MeanDifference {
                    ctx.is_lognormal =
                        matches!(tg.method, TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT | TwoGroupMethod::RatioPairedT);
                    ctx.is_sample_median = matches!(tg.method, TwoGroupMethod::PairedSignTest | TwoGroupMethod::ShiftFunction);
                    ctx.is_trimmed = matches!(tg.method, TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT);
                    ctx.is_hodges_lehmann = tg.bootstrap_ci.is_none()
                        && matches!(
                            tg.method,
                            TwoGroupMethod::MannWhitneyU
                                | TwoGroupMethod::BrunnerMunzel
                                | TwoGroupMethod::WilcoxonSignedRank
                                | TwoGroupMethod::KolmogorovSmirnov
                        );
                }
                if let [a, b, ..] = res.analysis.selected_data_sets.as_slice() {
                    ctx.selected_cols = Some(vec![*a, *b]);
                }
            }
            AnalysisKind::OneWayAnova(anova) => {
                ctx.linked_res_opt = Some(res);
                ctx.is_one_way_anova = true;
                ctx.is_rm_one_way = matches!(
                    anova.method,
                    OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } | OneWayMethod::Friedman
                );
                ctx.is_rank_based = matches!(anova.method, OneWayMethod::KruskalWallis | OneWayMethod::Friedman);
                if graph.spec.estimation.effect_size == EstimationEffectSize::MeanDifference {
                    ctx.is_lognormal = matches!(
                        anova.method,
                        OneWayMethod::LognormalOrdinary
                            | OneWayMethod::LognormalWelch
                            | OneWayMethod::LognormalWelchBf
                            | OneWayMethod::LognormalRepeatedMeasures { .. }
                    );
                }
                ctx.linked_control_col = anova.multiplicity.effective_control_column().or_else(|| {
                    let first = res.pairwise_comparisons.first()?;
                    res.pairwise_comparisons.iter().all(|r| r.group_b == first.group_b).then_some(first.group_b)
                });
                if !res.analysis.selected_data_sets.is_empty() {
                    ctx.selected_cols = Some(res.analysis.selected_data_sets.clone());
                }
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

fn cumming_col_indices(graph: &GraphSheet, ds: &DataSheet, ctx: &CummingLinkContext<'_>, limit: usize) -> Vec<usize> {
    if let Some(sel) = ctx.selected_cols.as_deref() {
        return sel.iter().copied().filter(|&i| i < limit).collect();
    }
    let is_two_group = ctx.linked_res_opt.is_some() && !ctx.is_one_way_anova;
    let use_series = !ctx.has_linked_analysis || is_two_group || (ctx.is_one_way_anova && ctx.linked_control_col.is_none());
    if use_series {
        let has_own = graph.spec.series.iter().any(|s| s.source_sheet_id == ds.id);
        let mut from_series = Vec::new();
        for s in &graph.spec.series {
            if (!has_own || s.source_sheet_id == ds.id) && s.data_set_index < limit && !from_series.contains(&s.data_set_index) {
                from_series.push(s.data_set_index);
            }
        }
        if from_series.len() >= 2 {
            if is_two_group {
                from_series.truncate(2);
            }
            return from_series;
        }
        if is_two_group {
            return (0..limit.min(2)).collect();
        }
    }
    (0..limit).collect()
}

fn collect_cumming_raw_groups(graph: &GraphSheet, ds: &DataSheet, ctx: &CummingLinkContext<'_>) -> Option<Vec<(usize, String, Vec<ObsPoint>)>> {
    let mut raw_groups: Vec<(usize, String, Vec<ObsPoint>)> = Vec::new();
    match &ds.archetype {
        TableArchetype::Column(col) if col.data_sets.len() >= 2 => {
            for ci in cumming_col_indices(graph, ds, ctx, col.data_sets.len()) {
                let (vals, lbl) = collect_ds_active_values_with_sources(ds, ci);
                let obs: Vec<ObsPoint> = vals.into_iter().map(|(value, source)| ObsPoint { value, source }).collect();
                if obs.len() >= 2 {
                    raw_groups.push((ci, lbl, obs));
                }
            }
        }
        TableArchetype::Grouped(g) if g.data_sets.len() >= 2 => {
            for ci in cumming_col_indices(graph, ds, ctx, g.data_sets.len()) {
                let (vals, lbl) = collect_ds_active_values_with_sources(ds, ci);
                let obs: Vec<ObsPoint> = vals.into_iter().map(|(value, source)| ObsPoint { value, source }).collect();
                if obs.len() >= 2 {
                    raw_groups.push((ci, lbl, obs));
                }
            }
        }
        TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 2 => {
            let cat_idx = if ctx.is_one_way_anova {
                None
            } else {
                ctx.mv_group_col
                    .filter(|&i| i < mv.variables.len())
                    .or_else(|| {
                        graph
                            .spec
                            .multivariate
                            .as_ref()
                            .map(|m| m.x_column)
                            .filter(|&i| mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical))
                    })
                    .or_else(|| mv.variables.iter().position(|v| v.role == VariableRole::Categorical))
            };
            if let Some(ci) = cat_idx {
                let ri = ctx
                    .mv_resp_col
                    .filter(|&i| i < mv.variables.len() && i != ci && Some(i) != ctx.subject_variable)
                    .or_else(|| {
                        graph
                            .spec
                            .multivariate
                            .as_ref()
                            .map(|m| m.y_column)
                            .filter(|&i| i < mv.variables.len() && i != ci && Some(i) != ctx.subject_variable)
                    })
                    .or_else(|| {
                        mv.variables.iter().enumerate().position(|(i, v)| {
                            i != ci && Some(i) != ctx.subject_variable && matches!(v.role, VariableRole::Continuous | VariableRole::Calculated)
                        })
                    })?;
                let cat_var = mv.variables.get(ci)?;
                let resp_var = mv.variables.get(ri)?;
                for (lvl_idx, lvl) in column_categorical_levels(cat_var, None).into_iter().enumerate() {
                    let mut obs = Vec::new();
                    for r in 0..mv.row_count() {
                        if cell_token(cat_var, r).as_deref() == Some(lvl.as_str())
                            && let Some(val) = resp_var.cells.get(r).and_then(|c| c.active_number()).filter(|v| v.is_finite())
                        {
                            obs.push(ObsPoint { value: val, source: SourceCellId { sheet_id: ds.id.clone(), row: r, col: ri, subcol: 0 } });
                        }
                    }
                    if obs.len() >= 2 {
                        raw_groups.push((lvl_idx, lvl, obs));
                    }
                }
            } else {
                for vi in cumming_col_indices(graph, ds, ctx, mv.variables.len()) {
                    if ctx.is_one_way_anova && mv.variables.get(vi).is_some_and(|v| matches!(v.role, VariableRole::Categorical | VariableRole::Label))
                    {
                        continue;
                    }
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

fn emit_ci_unavailable_warning(warnings: &mut Vec<ChartWarning>, confidence: ConfidenceLevel) {
    warnings.push(ChartWarning::new(
        "estimation_plot_ci_unavailable",
        format!("confidence interval could not be computed for the effect estimate at {:.0}% confidence; omitting CI whisker", confidence.percent()),
    ));
}

fn push_analytic_contrast(
    contrasts: &mut Vec<CummingContrast>,
    warnings: &mut Vec<ChartWarning>,
    confidence: ConfidenceLevel,
    plot_group_idx: usize,
    estimate: f64,
    ci: Option<(f64, f64)>,
    color: Rgba8,
) {
    if ci.is_none() {
        emit_ci_unavailable_warning(warnings, confidence);
    }
    contrasts.push(CummingContrast { plot_group_idx, estimate, ci, ci_coverage: None, density: None, color });
}

/// Build a stable `row_index -> block_id` map when every active row carries a unique non-empty
/// block/day identifier (`row_titles`), ensuring paired trajectories stay invariant under row shuffles.
fn unique_row_block_ids(ds: &DataSheet) -> Option<BTreeMap<usize, String>> {
    let titles: &[String] = match &ds.archetype {
        TableArchetype::Column(c) => &c.row_titles,
        TableArchetype::Grouped(g) => &g.row_titles,
        _ => return None,
    };
    let mut map = BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    for (r, raw) in titles.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !seen.insert(trimmed.to_owned()) {
            return None;
        }
        map.insert(r, trimmed.to_owned());
    }
    (!map.is_empty()).then_some(map)
}

fn mv_subject_row_map(ds: &DataSheet, subject_col: Option<usize>) -> Option<BTreeMap<usize, String>> {
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return None;
    };
    let s_col = subject_col?;
    let s_var = mv.variables.get(s_col)?;
    let mut map = BTreeMap::new();
    for r in 0..mv.row_count() {
        if let Some(tok) = cell_token(s_var, r).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()) {
            map.insert(r, tok);
        }
    }
    Some(map)
}

fn pair_cumming_obs(
    test_obs: &[ObsPoint],
    ctrl_obs: &[ObsPoint],
    subject_map: Option<&BTreeMap<usize, String>>,
    warnings: &mut Vec<ChartWarning>,
) -> Option<(Vec<f64>, Vec<f64>)> {
    let Some(smap) = subject_map else {
        let mut ctrl_by_row: BTreeMap<usize, f64> = BTreeMap::new();
        for o in ctrl_obs {
            ctrl_by_row.insert(o.source.row, o.value);
        }
        let (mut vt, mut vc) = (Vec::new(), Vec::new());
        for o in test_obs {
            if let Some(&cv) = ctrl_by_row.get(&o.source.row) {
                vt.push(o.value);
                vc.push(cv);
            }
        }
        return Some((vt, vc));
    };
    let mut by_id: BTreeMap<String, (Vec<f64>, Vec<f64>)> = BTreeMap::new();
    for o in ctrl_obs {
        if let Some(id) = smap.get(&o.source.row) {
            by_id.entry(id.clone()).or_default().0.push(o.value);
        }
    }
    for o in test_obs {
        if let Some(id) = smap.get(&o.source.row) {
            by_id.entry(id.clone()).or_default().1.push(o.value);
        }
    }
    let (mut vt, mut vc) = (Vec::new(), Vec::new());
    for (id, (c_vals, t_vals)) in by_id {
        if c_vals.len() > 1 || t_vals.len() > 1 {
            warnings.push(ChartWarning::new(
                "duplicate_subject_group_entry",
                format!("duplicate active entry for subject '{id}'; omitted paired estimation contrast"),
            ));
            return None;
        }
        if let (Some(&cv), Some(&tv)) = (c_vals.first(), t_vals.first()) {
            vc.push(cv);
            vt.push(tv);
        }
    }
    let dropped = ctrl_obs.len().saturating_sub(vc.len()) + test_obs.len().saturating_sub(vt.len());
    if dropped > 0 {
        warnings.push(ChartWarning::new(
            "unmatched_mv_paired_observations_omitted",
            format!("excluded {dropped} unmatched observation(s) in paired MultipleVariables estimation plot"),
        ));
    }
    Some((vt, vc))
}

fn build_paired_trajectories(ds: &DataSheet, groups: &[CummingGroup], subject_map: Option<&BTreeMap<usize, String>>) -> Vec<Vec<(usize, f64)>> {
    let mut trajectories = Vec::new();
    if let Some(smap) = subject_map {
        let mut by_id: BTreeMap<String, Vec<(usize, f64)>> = BTreeMap::new();
        for (gi, g) in groups.iter().enumerate() {
            for o in &g.obs {
                if let Some(id) = smap.get(&o.source.row) {
                    by_id.entry(id.clone()).or_default().push((gi, o.value));
                }
            }
        }
        for (_, mut segs) in by_id {
            if segs.len() >= 2 {
                segs.sort_by_key(|&(gi, _)| gi);
                trajectories.push(segs);
            }
        }
    } else if let Some(id_map) = unique_row_block_ids(ds) {
        let mut by_block: BTreeMap<String, Vec<(usize, f64)>> = BTreeMap::new();
        for (gi, g) in groups.iter().enumerate() {
            for o in &g.obs {
                let key = id_map.get(&o.source.row).cloned().unwrap_or_else(|| format!("__row_{}", o.source.row));
                by_block.entry(key).or_default().push((gi, o.value));
            }
        }
        for (_, mut segs) in by_block {
            if segs.len() >= 2 {
                segs.sort_by_key(|&(gi, _)| gi);
                trajectories.push(segs);
            }
        }
    } else {
        let mut by_row: BTreeMap<usize, Vec<(usize, f64)>> = BTreeMap::new();
        for (gi, g) in groups.iter().enumerate() {
            for o in &g.obs {
                by_row.entry(o.source.row).or_default().push((gi, o.value));
            }
        }
        for (_, mut segs) in by_row {
            if segs.len() >= 2 {
                segs.sort_by_key(|&(gi, _)| gi);
                trajectories.push(segs);
            }
        }
    }
    trajectories
}

/// Bind a single contrast directly to the linked `OneWayAnova` result's `pairwise_comparisons`,
/// preserving its exact estimate, interval bounds, and coverage without recomputing an unrelated bootstrap.
fn resolve_linked_anova_contrast(
    res: &ResultSheet,
    ctrl_group: &CummingGroup,
    test_group: &CummingGroup,
    plot_idx: usize,
    is_lognormal: bool,
    confidence: ConfidenceLevel,
    warnings: &mut Vec<ChartWarning>,
) -> Option<CummingContrast> {
    let (ctrl_col, test_col) = (ctrl_group.col_index, test_group.col_index);
    let Some(rec) = res
        .pairwise_comparisons
        .iter()
        .find(|r| (r.group_a == test_col && r.group_b == ctrl_col) || (r.group_a == ctrl_col && r.group_b == test_col))
    else {
        warnings.push(ChartWarning::new(
            "estimation_linked_contrast_missing",
            format!("linked result does not contain a contrast for {} vs {}; omitted estimate and interval", test_group.label, ctrl_group.label),
        ));
        return None;
    };
    let Some(raw_est) = rec.estimate_diff.filter(|v| v.is_finite()) else {
        warnings.push(ChartWarning::new(
            "estimation_linked_contrast_missing",
            format!("linked contrast for {} vs {} has no additive estimate", test_group.label, ctrl_group.label),
        ));
        return None;
    };
    let reversed = rec.group_a == ctrl_col && rec.group_b == test_col;
    let signed_est = if reversed { -raw_est } else { raw_est };
    let estimate = if is_lognormal { signed_est.exp() } else { signed_est };
    if !estimate.is_finite() {
        return None;
    }
    let raw_ci = rec.interval().map(|(lo, hi)| if reversed { (-hi, -lo) } else { (lo, hi) });
    let ci = if is_lognormal { sanitize_ci_bounds(raw_ci.map(|(lo, hi)| (lo.exp(), hi.exp())), true) } else { sanitize_ci_bounds(raw_ci, false) };
    if ci.is_none() {
        let reason = match rec.ci_coverage {
            Some(IntervalCoverage::Omitted) => "interval omitted by linked procedure",
            _ => "confidence interval unavailable in linked result",
        };
        warnings.push(ChartWarning::new(
            "estimation_plot_ci_unavailable",
            format!("{reason} for {} vs {} at {:.0}% confidence; omitting CI whisker", test_group.label, ctrl_group.label, confidence.percent()),
        ));
    }
    Some(CummingContrast { plot_group_idx: plot_idx, estimate, ci, ci_coverage: rec.ci_coverage, density: None, color: test_group.color })
}

fn build_cumming_contrasts(
    groups: &[CummingGroup],
    contrast_pairs: &[(usize, usize, usize)],
    pairing: (bool, Option<&BTreeMap<usize, String>>),
    effective_effect: EstimationEffectSize,
    ctx: &CummingLinkContext<'_>,
    boot_spec: BootstrapCiSpec,
    warnings: &mut Vec<ChartWarning>,
) -> Vec<CummingContrast> {
    let (is_paired, subject_map) = pairing;
    let use_median = matches!(effective_effect, EstimationEffectSize::MedianDifference | EstimationEffectSize::CliffsDelta);
    let mut contrasts = Vec::with_capacity(contrast_pairs.len());
    for &(ctrl_idx, test_idx, plot_idx) in contrast_pairs {
        let (Some(ctrl_group), Some(test_group), Some(plot_group)) = (groups.get(ctrl_idx), groups.get(test_idx), groups.get(plot_idx)) else {
            continue;
        };
        // Linked OneWayAnova (including RM, REML, and run-blocked) binds directly to the producing
        // result's pairwise comparisons only when the requested effect size matches what the result
        // estimates (`MeanDifference`, or mean rank difference on Kruskal-Wallis/Friedman).
        if ctx.is_one_way_anova
            && effective_effect == EstimationEffectSize::MeanDifference
            && let Some(res) = ctx.linked_res_opt
        {
            if let Some(bound) = resolve_linked_anova_contrast(res, ctrl_group, test_group, plot_idx, ctx.is_lognormal, ctx.confidence, warnings) {
                contrasts.push(bound);
            }
            continue;
        }

        let (vals_test, vals_ctrl): (Vec<f64>, Vec<f64>) = if is_paired {
            let Some(pair) = pair_cumming_obs(&test_group.obs, &ctrl_group.obs, subject_map, warnings) else {
                continue;
            };
            pair
        } else {
            (test_group.obs.iter().map(|o| o.value).collect(), ctrl_group.obs.iter().map(|o| o.value).collect())
        };

        if vals_test.len() < 2 || vals_ctrl.len() < 2 {
            warnings.push(ChartWarning::new(
                "estimation_bootstrap_degenerate",
                format!("insufficient matched observations for contrast {} vs {}", test_group.label, ctrl_group.label),
            ));
            continue;
        }

        if ctx.is_lognormal && ctx.linked_res_opt.is_some() && ctx.linked_boot_spec.is_none() {
            let ratio_res = match ctx.linked_method {
                Some(TwoGroupMethod::LognormalWelchT) => lognormal_welch_t_test(&vals_test, &vals_ctrl, true, ctx.confidence)
                    .ok()
                    .map(|r| (r.geometric_mean_ratio, r.geometric_mean_ratio_ci)),
                Some(TwoGroupMethod::RatioPairedT) => ratio_paired_t_test(&vals_test, &vals_ctrl, true, ctx.confidence)
                    .ok()
                    .map(|r| (r.geometric_mean_ratio, r.geometric_mean_ratio_ci)),
                _ => lognormal_unpaired_t_test(&vals_test, &vals_ctrl, true, ctx.confidence)
                    .ok()
                    .map(|r| (r.geometric_mean_ratio, r.geometric_mean_ratio_ci)),
            };
            if let Some((Some(est), ci_opt)) = ratio_res {
                push_analytic_contrast(&mut contrasts, warnings, ctx.confidence, plot_idx, est, sanitize_ci_bounds(ci_opt, true), plot_group.color);
                continue;
            }
        }

        if ctx.is_hodges_lehmann
            && ctx.linked_res_opt.is_some()
            && ctx.linked_boot_spec.is_none()
            && effective_effect == EstimationEffectSize::MeanDifference
        {
            let hl_res = match ctx.linked_method {
                Some(TwoGroupMethod::WilcoxonSignedRank) => wilcoxon_matched_pairs(&vals_test, &vals_ctrl, true, ctx.confidence, false)
                    .ok()
                    .map(|r| (r.hodges_lehmann_pseudomedian, r.hodges_lehmann_ci)),
                Some(TwoGroupMethod::MannWhitneyU | TwoGroupMethod::BrunnerMunzel | TwoGroupMethod::KolmogorovSmirnov) => {
                    if is_paired {
                        wilcoxon_matched_pairs(&vals_test, &vals_ctrl, true, ctx.confidence, false)
                            .ok()
                            .map(|r| (r.hodges_lehmann_pseudomedian, r.hodges_lehmann_ci))
                    } else {
                        mann_whitney_u(&vals_test, &vals_ctrl, true, ctx.confidence).ok().map(|r| (r.hodges_lehmann_diff, r.hodges_lehmann_ci))
                    }
                }
                _ => None,
            };
            if let Some((est, ci_opt)) = hl_res {
                push_analytic_contrast(&mut contrasts, warnings, ctx.confidence, plot_idx, est, sanitize_ci_bounds(ci_opt, false), plot_group.color);
                continue;
            }
        }

        if ctx.is_trimmed && ctx.linked_res_opt.is_some() && effective_effect == EstimationEffectSize::MeanDifference {
            let (est, ci) = resolve_trimmed_contrast(
                &TrimmedContrastQuery {
                    ctrl_label: &ctrl_group.label,
                    test_label: &test_group.label,
                    ctrl_col: ctrl_group.col_index,
                    test_col: test_group.col_index,
                    ctrl_center: ctrl_group.center,
                    test_center: test_group.center,
                    vals_test: &vals_test,
                    vals_ctrl: &vals_ctrl,
                    is_paired,
                    trim_proportion: ctx.trim_proportion,
                    paired_estimand: ctx.paired_trimmed_estimand,
                    confidence: ctx.confidence,
                    use_bootstrap: ctx.linked_boot_spec.is_some(),
                    linked_res: (groups.len() == 2).then_some(ctx.linked_res_opt).flatten(),
                },
                warnings,
            );
            push_analytic_contrast(&mut contrasts, warnings, ctx.confidence, plot_idx, est, sanitize_ci_bounds(ci, false), plot_group.color);
            continue;
        }

        if ctx.linked_method == Some(TwoGroupMethod::PairedSignTest)
            && ctx.linked_res_opt.is_some()
            && ctx.linked_boot_spec.is_none()
            && matches!(effective_effect, EstimationEffectSize::MeanDifference | EstimationEffectSize::MedianDifference)
            && let Ok(res) = paired_sign_test(&vals_test, &vals_ctrl, true, ctx.confidence)
        {
            push_analytic_contrast(
                &mut contrasts,
                warnings,
                ctx.confidence,
                plot_idx,
                res.median_difference,
                sanitize_ci_bounds(res.ci, false),
                plot_group.color,
            );
            continue;
        }

        // Parametric linked two-group comparisons without an explicit bootstrap CI must use the
        // matching analytic t-interval with zero bootstrap density (even on a cache hit).
        if ctx.linked_res_opt.is_some()
            && ctx.linked_boot_spec.is_none()
            && effective_effect == EstimationEffectSize::MeanDifference
            && matches!(ctx.linked_method, Some(TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT | TwoGroupMethod::PairedT))
        {
            let analytic = if is_paired {
                let diffs: Vec<f64> = vals_test.iter().zip(&vals_ctrl).map(|(&t, &c)| t - c).collect();
                group_mean_ci(&diffs, ctx.confidence).map(|(d, dlo, dhi)| {
                    let ci = if paired_diffs_vary_only_by_rounding(&vals_test, &vals_ctrl, &diffs) {
                        None
                    } else {
                        sanitize_ci_bounds(Some((dlo, dhi)), false)
                    };
                    (d, ci)
                })
            } else {
                let welch = ctx.linked_method == Some(TwoGroupMethod::WelchT);
                unpaired_diff_ci(&vals_test, &vals_ctrl, ctx.confidence, welch)
            };
            if let Some((est, ci)) = analytic {
                push_analytic_contrast(&mut contrasts, warnings, ctx.confidence, plot_idx, est, ci, plot_group.color);
                continue;
            }
        }

        let compute_fallback_est = || {
            if effective_effect == EstimationEffectSize::CliffsDelta {
                two_group_cliffs_delta_stat(&vals_test, &vals_ctrl).unwrap_or(f64::NAN)
            } else if ctx.is_lognormal {
                let lt = SummaryMoments::from_slice(&vals_test.iter().map(|v| v.ln()).collect::<Vec<_>>()).map(|m| m.mean).unwrap_or(0.0);
                let lc = SummaryMoments::from_slice(&vals_ctrl.iter().map(|v| v.ln()).collect::<Vec<_>>()).map(|m| m.mean).unwrap_or(0.0);
                (lt - lc).exp()
            } else if use_median {
                test_group.center - ctrl_group.center
            } else {
                let mt = SummaryMoments::from_slice(&vals_test).map(|m| m.mean).unwrap_or(0.0);
                let mc = SummaryMoments::from_slice(&vals_ctrl).map(|m| m.mean).unwrap_or(0.0);
                mt - mc
            }
        };

        // Never fall back to an unrelated cached/computed bootstrap distribution for a linked
        // non-bootstrap analysis whose analytic inference is unavailable (explicit standardized
        // effect-size requests like Hedges' g / Cliff's delta and non-sign-test MedianDifference
        // overrides still use their requested bootstrap path).
        let suppress_bootstrap_fallback = ctx.linked_res_opt.is_some()
            && ctx.linked_boot_spec.is_none()
            && !matches!(ctx.linked_method, Some(TwoGroupMethod::ShiftFunction))
            && (effective_effect == EstimationEffectSize::MeanDifference
                || (effective_effect == EstimationEffectSize::MedianDifference && ctx.linked_method == Some(TwoGroupMethod::PairedSignTest)));
        if suppress_bootstrap_fallback {
            emit_ci_unavailable_warning(warnings, ctx.confidence);
            let fallback_est = compute_fallback_est();
            if fallback_est.is_finite() && effective_effect != EstimationEffectSize::HedgesG {
                contrasts.push(CummingContrast {
                    plot_group_idx: plot_idx,
                    estimate: fallback_est,
                    ci: None,
                    ci_coverage: None,
                    density: None,
                    color: plot_group.color,
                });
            }
            continue;
        }

        let use_linked_res = if groups.len() == 2 { ctx.linked_res_opt } else { None };
        let query = BootstrapQuery {
            linked_res: use_linked_res,
            ctrl_col: Some(ctrl_group.col_index),
            test_col: Some(test_group.col_index),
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
                ci: sanitize_ci_bounds(Some((dist.ci.lower, dist.ci.upper)), ctx.is_lognormal),
                ci_coverage: None,
                density: dist.density,
                color: plot_group.color,
            }),
            Err(reason) => {
                warnings.push(ChartWarning::new(
                    "estimation_bootstrap_degenerate",
                    format!("bootstrap CI unavailable for {} vs {}: {reason}", test_group.label, ctrl_group.label),
                ));
                let fallback_est = compute_fallback_est();
                if fallback_est.is_finite() && effective_effect != EstimationEffectSize::HedgesG {
                    contrasts.push(CummingContrast {
                        plot_group_idx: plot_idx,
                        estimate: fallback_est,
                        ci: None,
                        ci_coverage: None,
                        density: None,
                        color: plot_group.color,
                    });
                }
            }
        }
    }
    contrasts
}

pub(super) fn extract_cumming_data(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<CummingData> {
    let est_spec = &graph.spec.estimation;
    let ctx = resolve_cumming_link_context(graph, doc, warnings)?;
    let ds = ctx.source_ds.or_else(|| resolve_source_data_sheet_checked(graph, doc, warnings))?;
    let mut raw_groups = collect_cumming_raw_groups(graph, ds, &ctx)?;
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

    let mode = est_spec.comparison_mode;
    let is_adjacent = mode == EstimationComparisonMode::AdjacentPairs;
    if !is_adjacent
        && let Some(cc) = ctx.linked_control_col
        && !raw_groups.iter().any(|(ci, _, _)| *ci == cc)
    {
        let ctrl_name = ds.archetype.column_title(cc).filter(|t| !t.trim().is_empty()).map_or_else(|| format!("column {}", cc + 1), str::to_owned);
        warnings.push(ChartWarning::new(
            "estimation_missing_control_group",
            format!("linked control group '{ctrl_name}' has fewer than 2 finite observations; omitted estimation contrasts"),
        ));
        return None;
    }
    if raw_groups.len() < 2 {
        return None;
    }
    if is_adjacent && raw_groups.len() % 2 == 1 {
        warnings.push(ChartWarning::new("estimation_adjacent_trailing_column", "adjacent-pairs mode ignored trailing unpaired column"));
        raw_groups.pop();
    }
    if raw_groups.len() < 2 {
        return None;
    }

    let want_paired_lines = effective_paired_lines(graph);
    let is_paired = if ctx.is_one_way_anova {
        ctx.is_rm_one_way
    } else {
        match ctx.linked_two_group_paired {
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
        }
    };
    let draw_paired_lines = is_paired && (want_paired_lines || mode == EstimationComparisonMode::PairedRepeated || ctx.is_rm_one_way);

    let use_median =
        matches!(est_spec.effect_size, EstimationEffectSize::MedianDifference | EstimationEffectSize::CliffsDelta) || ctx.is_sample_median;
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
    for (idx, ((col_index, label, obs), &x_pos)) in raw_groups.into_iter().zip(&x_positions).enumerate() {
        let vals: Vec<f64> = obs.iter().map(|o| o.value).collect();
        let (center, spread_lo, spread_hi) = summarize_group_center_spread(&vals, use_median, &ctx);
        let color = if is_adjacent { graph.spec.palette.color_at(idx / 2) } else { graph.spec.palette.color_at(idx) };
        cat_coords.push((x_pos, label.clone()));
        groups.push(CummingGroup { label, col_index, obs, center, spread_lo, spread_hi, x_pos, color });
    }
    let x_bounds = (-0.55, x_positions.last().copied().unwrap_or(1.0) + 0.55);

    let control_group_idx = if is_adjacent {
        0
    } else if let Some(cc) = ctx.linked_control_col {
        groups.iter().position(|g| g.col_index == cc)?
    } else if ctx.reverse_direction && groups.len() == 2 {
        1
    } else {
        0
    };
    let contrast_pairs: Vec<(usize, usize, usize)> = if is_adjacent {
        (0..(groups.len() / 2)).map(|m| (2 * m, 2 * m + 1, 2 * m + 1)).collect()
    } else {
        (0..groups.len()).filter(|&j| j != control_group_idx).map(|j| (control_group_idx, j, j)).collect()
    };

    let subject_map = if is_paired { mv_subject_row_map(ds, ctx.subject_variable) } else { None };
    let paired_trajectories = if is_paired { build_paired_trajectories(ds, &groups, subject_map.as_ref()) } else { Vec::new() };

    let mut effective_effect = if ctx.is_sample_median { EstimationEffectSize::MedianDifference } else { est_spec.effect_size };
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
        (is_paired, subject_map.as_ref()),
        effective_effect,
        &ctx,
        ctx.linked_boot_spec.unwrap_or(est_spec.bootstrap),
        warnings,
    );
    if contrasts.is_empty() {
        return None;
    }
    if ctx.is_one_way_anova
        && let Some(res) = ctx.linked_res_opt
        && contrasts.len() < res.pairwise_comparisons.len()
        && let Some(ctrl) = groups.get(control_group_idx)
    {
        warnings.push(ChartWarning::advisory(
            "estimation_subset_shown",
            format!("{} of {} comparisons shown; versus {}", contrasts.len(), res.pairwise_comparisons.len(), ctrl.label),
            "Choose SharedControl explicitly or switch to a contrast forest plot to inspect every planned pair.",
        ));
    }

    Some(CummingData {
        groups,
        contrasts,
        control_group_idx,
        paired_trajectories,
        effect: effective_effect,
        is_lognormal: ctx.is_lognormal,
        is_hodges_lehmann: ctx.is_hodges_lehmann,
        is_trimmed: ctx.is_trimmed,
        is_rank_based: ctx.is_rank_based && effective_effect == EstimationEffectSize::MeanDifference,
        is_adjacent,
        paired: is_paired,
        draw_paired_lines,
        x_bounds,
        cat_coords,
    })
}
