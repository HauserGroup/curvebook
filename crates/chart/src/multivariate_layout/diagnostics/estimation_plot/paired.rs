use std::collections::BTreeMap;

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{DataSheet, GraphSheet, PairedTrimmedEstimand, TableArchetype, TwoGroupMethod, VariableRole};
use curvebook_math::{ConfidenceLevel, varies_only_by_rounding};
use curvebook_stats::column::summarize_trimmed_mean;
use curvebook_stats::common::paired_diffs_vary_only_by_rounding;
use curvebook_stats::two_group::{paired_sign_test, ratio_paired_t_test, wilcoxon_matched_pairs, yuen_paired_test};

use super::super::super::multivariate::{cell_token, column_categorical_levels};
use super::super::collect_ds_active_values_with_sources;
use super::shared::{EffectMode, ObsPoint, group_geom_mean_ci, group_mean_ci, group_median_ci, sanitize_ci_bounds};
use crate::scene::{ChartWarning, SourceCellId};

pub(super) type EstimationStatsTuple = (f64, f64, f64, f64, f64, f64, f64, Option<(f64, f64)>);

pub(super) fn retain_positive_lognormal_observations(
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

pub(super) fn summarize_paired_estimation(
    paired_links: &[(f64, f64)],
    confidence: ConfidenceLevel,
    effect_mode: EffectMode,
    linked_method: Option<TwoGroupMethod>,
    trim_proportion: f64,
    paired_trimmed_estimand: PairedTrimmedEstimand,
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
            Some((ma, loa, hia, mb, lob, hib, ratio, sanitize_ci_bounds(res.geometric_mean_ratio_ci, true)))
        }
        EffectMode::SampleMedianDiff => {
            let (ma, loa, hia) = group_median_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_median_ci(&vals_b, confidence)?;
            let res = paired_sign_test(&vals_b, &vals_a, true, confidence).ok()?;
            Some((ma, loa, hia, mb, lob, hib, res.median_difference, sanitize_ci_bounds(res.ci, false)))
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
            Some((ma, loa, hia, mb, lob, hib, est, sanitize_ci_bounds(ci, false)))
        }
        EffectMode::TrimmedMeanDiff => {
            let tm_a = summarize_trimmed_mean(&vals_a, trim_proportion, confidence).ok()?;
            let tm_b = summarize_trimmed_mean(&vals_b, trim_proportion, confidence).ok()?;
            let (loa, hia) = if varies_only_by_rounding(&vals_a) {
                (tm_a.trimmed_mean, tm_a.trimmed_mean)
            } else {
                tm_a.trimmed_mean_ci.unwrap_or((tm_a.trimmed_mean, tm_a.trimmed_mean))
            };
            let (lob, hib) = if varies_only_by_rounding(&vals_b) {
                (tm_b.trimmed_mean, tm_b.trimmed_mean)
            } else {
                tm_b.trimmed_mean_ci.unwrap_or((tm_b.trimmed_mean, tm_b.trimmed_mean))
            };
            match yuen_paired_test(&vals_b, &vals_a, trim_proportion, paired_trimmed_estimand, AlternativeHypothesis::TwoSided, confidence) {
                Ok(res) => Some((tm_a.trimmed_mean, loa, hia, tm_b.trimmed_mean, lob, hib, res.estimate, sanitize_ci_bounds(Some(res.ci), false))),
                Err(_) => {
                    let est = match paired_trimmed_estimand {
                        PairedTrimmedEstimand::WithinPairDifferences => {
                            let diffs: Vec<f64> = paired_links.iter().map(|&(a, b)| b - a).collect();
                            summarize_trimmed_mean(&diffs, trim_proportion, confidence)
                                .map_or(tm_b.trimmed_mean - tm_a.trimmed_mean, |t| t.trimmed_mean)
                        }
                        PairedTrimmedEstimand::MarginalTrimmedMeans => tm_b.trimmed_mean - tm_a.trimmed_mean,
                    };
                    Some((tm_a.trimmed_mean, loa, hia, tm_b.trimmed_mean, lob, hib, est, None))
                }
            }
        }
        EffectMode::ArithmeticMeanDiff => {
            let diffs: Vec<f64> = paired_links.iter().map(|&(a, b)| b - a).collect();
            let (ma, loa, hia) = group_mean_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_mean_ci(&vals_b, confidence)?;
            let (d, dlo, dhi) = group_mean_ci(&diffs, confidence)?;
            let ci = if paired_diffs_vary_only_by_rounding(&vals_b, &vals_a, &diffs) { None } else { sanitize_ci_bounds(Some((dlo, dhi)), false) };
            Some((ma, loa, hia, mb, lob, hib, d, ci))
        }
    }
}

// ============================================================================
// Shared Extraction Helpers
// ============================================================================

pub(super) type ExtractedTwoGroups = (String, Vec<ObsPoint>, String, Vec<ObsPoint>, Vec<(f64, f64)>);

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

type PairedMvGroups = (Vec<ObsPoint>, Vec<ObsPoint>, Vec<(f64, f64)>);

fn pair_mv_groups(
    raw_a: Vec<(ObsPoint, Option<String>)>,
    raw_b: Vec<(ObsPoint, Option<String>)>,
    strict_subject_id: bool,
    warnings: &mut Vec<ChartWarning>,
) -> Option<PairedMvGroups> {
    let orig_a = raw_a.len();
    let orig_b = raw_b.len();
    let norm = |id: Option<String>| id.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let raw_a: Vec<(ObsPoint, Option<String>)> = raw_a.into_iter().map(|(p, id)| (p, norm(id))).collect();
    let raw_b: Vec<(ObsPoint, Option<String>)> = raw_b.into_iter().map(|(p, id)| (p, norm(id))).collect();
    let all_labeled = !raw_a.is_empty() && !raw_b.is_empty() && raw_a.iter().all(|(_, id)| id.is_some()) && raw_b.iter().all(|(_, id)| id.is_some());

    let mut matched_a = Vec::new();
    let mut matched_b = Vec::new();
    let mut links = Vec::new();

    if strict_subject_id || all_labeled {
        let mut by_id: BTreeMap<String, (Vec<ObsPoint>, Vec<ObsPoint>)> = BTreeMap::new();
        for (pa, id_opt) in raw_a {
            if let Some(id) = id_opt {
                by_id.entry(id).or_default().0.push(pa);
            }
        }
        for (pb, id_opt) in raw_b {
            if let Some(id) = id_opt {
                by_id.entry(id).or_default().1.push(pb);
            }
        }
        for (subj_id, (va, mut vb)) in by_id {
            if strict_subject_id && (va.len() > 1 || vb.len() > 1) {
                warnings.push(ChartWarning::new(
                    "duplicate_subject_group_entry",
                    format!("duplicate active entry for subject '{subj_id}'; omitted paired estimation plot"),
                ));
                return None;
            }
            vb.reverse();
            for pa in va {
                if let Some(pb) = vb.pop() {
                    links.push((pa.value, pb.value));
                    matched_a.push(pa);
                    matched_b.push(pb);
                }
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
    Some((matched_a, matched_b, links))
}

fn series_col_pair(graph: &GraphSheet, ds: &DataSheet, limit: usize) -> Option<(usize, usize)> {
    let has_own = graph.spec.series.iter().any(|s| s.source_sheet_id == ds.id);
    let mut first: Option<usize> = None;
    for s in &graph.spec.series {
        if (!has_own || s.source_sheet_id == ds.id) && s.data_set_index < limit {
            match first {
                None => first = Some(s.data_set_index),
                Some(a) if a != s.data_set_index => return Some((a, s.data_set_index)),
                Some(_) => {}
            }
        }
    }
    None
}

pub(super) struct TwoGroupExtractOpts {
    pub(super) preferred_cols: Option<(usize, usize)>,
    pub(super) mv_group_col: Option<usize>,
    pub(super) mv_resp_col: Option<usize>,
    pub(super) subject_variable: Option<usize>,
    pub(super) linked_control_col: Option<usize>,
    pub(super) is_one_way_anova: bool,
    pub(super) paired: bool,
    pub(super) reverse_direction: bool,
}

fn orient_pair_for_control((a, b): (usize, usize), control_col: Option<usize>) -> (usize, usize) {
    if control_col == Some(b) && a != b { (b, a) } else { (a, b) }
}

fn maybe_reverse_extracted(mut out: ExtractedTwoGroups, reverse: bool) -> ExtractedTwoGroups {
    if reverse {
        std::mem::swap(&mut out.0, &mut out.2);
        std::mem::swap(&mut out.1, &mut out.3);
        for pair in &mut out.4 {
            std::mem::swap(&mut pair.0, &mut pair.1);
        }
    }
    out
}

pub(super) fn extract_two_groups_from_sheet(
    ds: &DataSheet,
    graph: &GraphSheet,
    opts: &TwoGroupExtractOpts,
    warnings: &mut Vec<ChartWarning>,
) -> Option<ExtractedTwoGroups> {
    let extracted = extract_two_groups_from_sheet_inner(ds, graph, opts, warnings)?;
    Some(maybe_reverse_extracted(extracted, opts.reverse_direction))
}

fn extract_two_groups_from_sheet_inner(
    ds: &DataSheet,
    graph: &GraphSheet,
    opts: &TwoGroupExtractOpts,
    warnings: &mut Vec<ChartWarning>,
) -> Option<ExtractedTwoGroups> {
    let preferred_cols = opts.preferred_cols;
    let mv_group_col = opts.mv_group_col;
    let mv_resp_col = opts.mv_resp_col;
    let paired = opts.paired;
    let is_one_way_anova = opts.is_one_way_anova;
    match &ds.archetype {
        TableArchetype::Column(col) if col.data_sets.len() >= 2 => {
            let (ca, cb) = orient_pair_for_control(
                preferred_cols
                    .filter(|&(a, b)| a < col.data_sets.len() && b < col.data_sets.len() && a != b)
                    .or_else(|| series_col_pair(graph, ds, col.data_sets.len()))
                    .unwrap_or((0, 1)),
                opts.linked_control_col,
            );
            if paired {
                let (Some(ds_a), Some(ds_b)) = (col.data_sets.get(ca), col.data_sets.get(cb)) else {
                    return None;
                };
                Some(extract_paired_col_pair(ds, col.row_count(), (ca, cb), (ds_a.title.clone(), ds_b.title.clone()), |c, r| {
                    col.data_sets
                        .get(c)
                        .and_then(|d| d.cells.get(r))
                        .and_then(|s| s.first())
                        .and_then(|cell| cell.active_number())
                        .filter(|v| v.is_finite())
                }))
            } else {
                Some(extract_unpaired_col_pair(ds, ca, cb))
            }
        }
        TableArchetype::Grouped(g) if g.data_sets.len() >= 2 => {
            let (ca, cb) = orient_pair_for_control(
                preferred_cols
                    .filter(|&(a, b)| a < g.data_sets.len() && b < g.data_sets.len() && a != b)
                    .or_else(|| series_col_pair(graph, ds, g.data_sets.len()))
                    .unwrap_or((0, 1)),
                opts.linked_control_col,
            );
            if paired {
                let (Some(ds_a), Some(ds_b)) = (g.data_sets.get(ca), g.data_sets.get(cb)) else {
                    return None;
                };
                let label_a = ds_a.title.clone();
                let label_b = ds_b.title.clone();
                let mut obs_a = Vec::new();
                let mut obs_b = Vec::new();
                let mut links = Vec::new();
                let pre_sum = g.subcolumn_mode.is_pre_summarized();
                for r in 0..g.row_count() {
                    let (Some(row_a), Some(row_b)) = (ds_a.cells.get(r), ds_b.cells.get(r)) else {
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
            let cat_idx = if is_one_way_anova {
                None
            } else {
                mv_group_col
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
                let ri = mv_resp_col
                    .filter(|&i| i < mv.variables.len() && i != ci && Some(i) != opts.subject_variable)
                    .or_else(|| {
                        graph
                            .spec
                            .multivariate
                            .as_ref()
                            .map(|m| m.y_column)
                            .filter(|&i| i < mv.variables.len() && i != ci && Some(i) != opts.subject_variable)
                    })
                    .or_else(|| {
                        mv.variables.iter().enumerate().position(|(i, v)| {
                            i != ci && Some(i) != opts.subject_variable && matches!(v.role, VariableRole::Continuous | VariableRole::Calculated)
                        })
                    })?;
                let cat_col = mv.variables.get(ci)?;
                let resp_col = mv.variables.get(ri)?;
                let strict_subject_id = opts.subject_variable.is_some();
                let subj_col = opts
                    .subject_variable
                    .filter(|&i| i < mv.variables.len() && i != ci && i != ri)
                    .or_else(|| mv.variables.iter().position(|v| v.role == VariableRole::Label));
                let levels = column_categorical_levels(cat_col, None);
                let [first_lvl, second_lvl, ..] = levels.as_slice() else {
                    return None;
                };
                let la = first_lvl.clone();
                let lb = second_lvl.clone();
                let mut raw_a: Vec<(ObsPoint, Option<String>)> = Vec::new();
                let mut raw_b: Vec<(ObsPoint, Option<String>)> = Vec::new();
                for r in 0..mv.row_count() {
                    if let (Some(tok), Some(val)) =
                        (cell_token(cat_col, r), resp_col.cells.get(r).and_then(|c| c.active_number()).filter(|v| v.is_finite()))
                    {
                        let pt = ObsPoint { value: val, source: SourceCellId { sheet_id: ds.id.clone(), row: r, col: ri, subcol: 0 } };
                        let subj = subj_col.and_then(|sc| mv.variables.get(sc)).and_then(|v| cell_token(v, r));
                        if tok == la {
                            raw_a.push((pt, subj));
                        } else if tok == lb {
                            raw_b.push((pt, subj));
                        }
                    }
                }
                if paired {
                    let (obs_a, obs_b, links) = pair_mv_groups(raw_a, raw_b, strict_subject_id, warnings)?;
                    return Some((la, obs_a, lb, obs_b, links));
                }
                let obs_a = raw_a.into_iter().map(|(pt, _)| pt).collect();
                let obs_b = raw_b.into_iter().map(|(pt, _)| pt).collect();
                return Some((la, obs_a, lb, obs_b, Vec::new()));
            }
            let is_allowed_mv_col = |i: usize| {
                mv.variables.get(i).is_some_and(|v| !is_one_way_anova || !matches!(v.role, VariableRole::Categorical | VariableRole::Label))
            };
            let mv_series_pair = || -> Option<(usize, usize)> {
                let has_own = graph.spec.series.iter().any(|s| s.source_sheet_id == ds.id);
                let mut first: Option<usize> = None;
                for s in &graph.spec.series {
                    if (!has_own || s.source_sheet_id == ds.id) && is_allowed_mv_col(s.data_set_index) {
                        match first {
                            None => first = Some(s.data_set_index),
                            Some(a) if a != s.data_set_index => return Some((a, s.data_set_index)),
                            Some(_) => {}
                        }
                    }
                }
                None
            };
            let mv_numeric_fallback = || -> Option<(usize, usize)> {
                let mut it = (0..mv.variables.len()).filter(|&i| is_allowed_mv_col(i));
                Some((it.next()?, it.next()?))
            };
            let (ca, cb) = orient_pair_for_control(
                preferred_cols
                    .filter(|&(a, b)| is_allowed_mv_col(a) && is_allowed_mv_col(b) && a != b)
                    .or_else(|| {
                        (!is_one_way_anova)
                            .then(|| graph.spec.multivariate.as_ref().map(|m| (m.x_column, m.y_column)))
                            .flatten()
                            .filter(|&(a, b)| is_allowed_mv_col(a) && is_allowed_mv_col(b) && a != b)
                    })
                    .or_else(mv_series_pair)
                    .or_else(mv_numeric_fallback)?,
                opts.linked_control_col,
            );
            if paired {
                let (Some(var_a), Some(var_b)) = (mv.variables.get(ca), mv.variables.get(cb)) else {
                    return None;
                };
                Some(extract_paired_col_pair(ds, mv.row_count(), (ca, cb), (var_a.title.clone(), var_b.title.clone()), |c, r| {
                    mv.variables.get(c).and_then(|v| v.cells.get(r)).and_then(|cell| cell.active_number()).filter(|v| v.is_finite())
                }))
            } else {
                Some(extract_unpaired_col_pair(ds, ca, cb))
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::PairedTrimmedEstimand;
    use curvebook_math::ConfidenceLevel;

    use super::summarize_paired_estimation;
    use crate::multivariate_layout::diagnostics::estimation_plot::shared::EffectMode;

    #[test]
    fn summarize_paired_estimation_handles_rounding_constant_large_offset_and_extreme_scales() {
        let conf = ConfidenceLevel::DEFAULT_95;
        let run = |links: &[(f64, f64)]| {
            summarize_paired_estimation(links, conf, EffectMode::ArithmeticMeanDiff, None, 0.2, PairedTrimmedEstimand::WithinPairDifferences)
                .expect("paired summary")
        };

        // 1-ULP-constant paired differences omit diff CI.
        let (_, _, _, _, _, _, d_const, ci_const) = run(&[(1.0, 1.1), (2.0, 2.1), (3.0, 3.1), (4.0, 4.1)]);
        assert!((d_const - 0.1).abs() <= 1e-15);
        assert!(ci_const.is_none(), "1-ULP-constant paired diffs must omit CI: {ci_const:?}");

        // Genuine variation (`SD = 1.0`) on large offset (`1e14`) preserves finite diff CI.
        let (_, _, _, _, _, _, d_off, ci_off) = run(&[(0.0, 1e14 + 1.0), (0.0, 1e14 + 2.0), (0.0, 1e14 + 3.0)]);
        let (lo_off, hi_off) = ci_off.expect("genuine variation on 1e14 offset must keep paired CI");
        assert!(lo_off < d_off && d_off < hi_off);

        // Extreme scales `1e-165` and `1e160` remain finite and scale-equivariant.
        let (_, _, _, _, _, _, _, ci_unit) = run(&[(1.0, 2.0), (2.0, 5.0), (3.0, 7.0)]);
        let (u_lo, u_hi) = ci_unit.expect("unit CI");
        for scale in [1e-165_f64, 1e160_f64] {
            let (_, _, _, _, _, _, d, ci) = run(&[(1.0 * scale, 2.0 * scale), (2.0 * scale, 5.0 * scale), (3.0 * scale, 7.0 * scale)]);
            let (lo, hi) = ci.unwrap_or_else(|| panic!("scale={scale:e} must keep paired CI"));
            assert!(d.is_finite() && lo.is_finite() && hi.is_finite() && lo < d && d < hi);
            assert!((lo / scale - u_lo).abs() <= 1e-12 * u_lo.abs().max(1.0));
            assert!((hi / scale - u_hi).abs() <= 1e-12 * u_hi.abs().max(1.0));
        }
    }
}
