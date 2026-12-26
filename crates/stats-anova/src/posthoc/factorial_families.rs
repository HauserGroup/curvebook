use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{ChecklistStatus, FactorialComparisonFamilyMode, MultiplicityMethod, MultiplicitySpec, PValueFormat, ResultSheet};
use curvebook_math::{ConfidenceLevel, SafeClamp};

use super::families::{
    ContrastFamilyEval, CriticalValueMemo, PairwiseTabOpts, SimpleEffectsSpec, collect_factor_pairs, compare_contrast_family_with_memo,
    compare_independent_contrast_family, compare_independent_contrast_family_with_memo, eval_scheffe_contrast_entries, eval_tukey_contrast_entries,
    is_contrast_count_multiplicity_method, is_unequal_variance_method, push_pairwise_outputs_with_effective_method,
    push_pairwise_outputs_with_footnote, push_pairwise_outputs_with_opts, validate_dunnett_ctrl,
};
use super::{ContrastEstimate, FactorialPostHocContext, NamedSliceContrast, enumerate_cartesian};
use crate::factorial::FactorialObservations;
use crate::results::FactorialAnovaResult;
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::multiplicity::{MultiplicityProcedure, PairwiseComparisonDetail, PerSliceFamilyMeta};

/// Note which level of factors 0 and 1 each simple-effect group number stands for.
pub(super) fn record_simple_effect_cells(
    out: &mut ResultSheet,
    cfg: &SimpleEffectsSpec<'_>,
    cond_level: usize,
    groups: impl IntoIterator<Item = (usize, usize)>,
) {
    for (group, target_level) in groups {
        let (row, column) = if cfg.target_factor == 0 { (target_level, cond_level) } else { (cond_level, target_level) };
        out.comparison_cells.push(curvebook_doc::ComparisonCell { group, cell: curvebook_doc::ComparedCell { row, column } });
    }
}

/// Canonical `ChecklistItem.assumption` title for the Gelman & Stern (2006) simple-effects vs.
/// interaction note (`#2.5`, `SP1.4`, `SP1.5`, `SP10.1`).
pub(crate) const SIMPLE_EFFECTS_INTERACTION_NOTE_TITLE: &str = "Simple effects vs. interaction";

fn format_threshold_alpha(alpha: f64) -> String {
    if alpha > 0.0 && alpha < 1e-4 {
        return curvebook_math::format_adaptive_scalar(alpha, 4);
    }
    let raw = format!("{alpha:.6}");
    let trimmed = raw.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() { String::from("0") } else { String::from(trimmed) }
}

/// Emit the Gelman & Stern (2006) note as a single `ChecklistStatus::Info` item and return the
/// matching tab footnote ONLY WHEN:
/// (a) omnibus two-way `interaction_p` is `Some(p_int)` with finite `p_int >= alpha`, AND
/// (b) for the same pairwise comparison `(i, j)` across levels of the conditioning factor, at least
///     one slice has reported `P < pair_alpha` and another slice has reported `P >= pair_alpha`.
///
/// Reference: Gelman, A., & Stern, H. (2006). The difference between "significant" and "not
/// significant" is not itself statistically significant. *The American Statistician*, 60(4),
/// 328–331. `doi:10.1198/000313006X152649`.
pub(crate) fn maybe_emit_simple_effects_interaction_note(
    out: &mut ResultSheet,
    interaction_p: Option<f64>,
    pair_keys: &[(usize, usize)],
    details: &[PairwiseComparisonDetail],
    alpha: f64,
    pair_alpha: f64,
    p_fmt: PValueFormat,
) -> Option<String> {
    let p_int = interaction_p.filter(|p| p.is_finite() && *p >= alpha)?;
    let mut by_pair: BTreeMap<(usize, usize), (bool, bool)> = BTreeMap::new();
    for (&(a, b), d) in pair_keys.iter().zip(details.iter()) {
        if !d.adjusted_p_or_q.is_finite() {
            continue;
        }
        let key = (a.min(b), a.max(b));
        let entry = by_pair.entry(key).or_insert((false, false));
        if d.adjusted_p_or_q < pair_alpha {
            entry.0 = true;
        } else {
            entry.1 = true;
        }
    }
    if !by_pair.values().any(|&(has_sig, has_nonsig)| has_sig && has_nonsig) {
        return None;
    }
    let p_clause = curvebook_stats_core::common::format_p_clause_from_str("P", &p_fmt.format_p(p_int));
    let alpha_str = format_threshold_alpha(pair_alpha);
    let note = format!(
        "One slice comparison crossed the P < {alpha_str} threshold while another did not; the interaction test ({p_clause}) directly evaluates whether the effect differs across levels (Gelman & Stern, 2006)."
    );
    if !out.checklist.iter().any(|c| c.assumption == SIMPLE_EFFECTS_INTERACTION_NOTE_TITLE) {
        out.checklist.push(curvebook_stats_core::common::checklist_item(
            SIMPLE_EFFECTS_INTERACTION_NOTE_TITLE,
            ChecklistStatus::Info,
            Some(format!("Interaction {p_clause}")),
            note.clone(),
        ));
    }
    Some(note)
}

enum FactorialFamilyTarget {
    AllPairs { factor: usize },
    Control { factor: usize, control: usize },
    SelectedPairs { factor: usize, pairs: Vec<(usize, usize)> },
}

impl FactorialFamilyTarget {
    const fn factor(&self) -> usize {
        match self {
            Self::AllPairs { factor } | Self::Control { factor, .. } | Self::SelectedPairs { factor, .. } => *factor,
        }
    }

    const fn is_subset_target(&self) -> bool {
        matches!(self, Self::Control { .. } | Self::SelectedPairs { .. })
    }

    fn pair_indices(&self, k_var: usize) -> Vec<(usize, usize)> {
        match self {
            Self::AllPairs { .. } => {
                let mut pairs = Vec::with_capacity(k_var.saturating_mul(k_var.saturating_sub(1)) / 2);
                for a in 0..k_var {
                    for b in (a + 1)..k_var {
                        pairs.push((a, b));
                    }
                }
                pairs
            }
            Self::Control { control, .. } => (0..k_var).filter(|&tr| tr != *control).map(|tr| (tr, *control)).collect(),
            Self::SelectedPairs { pairs, .. } => pairs.clone(),
        }
    }
}

fn resolve_factorial_family_target(
    obs: &FactorialObservations,
    mult_spec: &MultiplicitySpec,
    control_factor: Option<usize>,
    all_pairs_factor: Option<usize>,
) -> Result<Option<FactorialFamilyTarget>, StatsError> {
    match curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult_spec)? {
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => match all_pairs_factor {
            Some(f) => {
                let Some(levels) = obs.factor_levels.get(f) else {
                    return Err(StatsError::InvalidParameter { name: "all_pairs_factor", value: f as f64 });
                };
                if levels.len() < 2 {
                    return Err(StatsError::InvalidParameter { name: "all_pairs_factor", value: f as f64 });
                }
                Ok(Some(FactorialFamilyTarget::AllPairs { factor: f }))
            }
            None => Ok(None),
        },
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(control_column) => {
            let target_f = match control_factor {
                Some(f) => {
                    let Some(levels) = obs.factor_levels.get(f) else {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    };
                    if levels.len() < 2 {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    }
                    if control_column >= levels.len() {
                        return Err(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 });
                    }
                    f
                }
                None => obs
                    .factor_levels
                    .iter()
                    .enumerate()
                    .find_map(|(f_idx, levels)| (levels.len() >= 2 && control_column < levels.len()).then_some(f_idx))
                    .ok_or(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })?,
            };
            Ok(Some(FactorialFamilyTarget::Control { factor: target_f, control: control_column }))
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            let max_idx = pairs.iter().map(|&(a, b)| a.max(b)).max().unwrap_or(0);
            let target_f = match control_factor {
                Some(f) => {
                    let Some(levels) = obs.factor_levels.get(f) else {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    };
                    if levels.len() < 2 {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    }
                    if max_idx >= levels.len() {
                        return Err(StatsError::InvalidParameter { name: "selected_pairs", value: max_idx as f64 });
                    }
                    f
                }
                None => obs
                    .factor_levels
                    .iter()
                    .enumerate()
                    .find_map(|(f_idx, levels)| (levels.len() >= 2 && max_idx < levels.len()).then_some(f_idx))
                    .ok_or(StatsError::InvalidParameter { name: "selected_pairs", value: max_idx as f64 })?,
            };
            Ok(Some(FactorialFamilyTarget::SelectedPairs { factor: target_f, pairs: pairs.to_vec() }))
        }
    }
}

fn format_cell_label(obs: &FactorialObservations, cell: &[usize]) -> String {
    cell.iter()
        .enumerate()
        .map(|(f_idx, &lvl)| obs.factor_levels.get(f_idx).and_then(|v| v.get(lvl)).map_or("?", String::as_str))
        .collect::<Vec<_>>()
        .join(":")
}

fn flatten_cell_index(radices: &[usize], cell: &[usize]) -> usize {
    let mut idx = 0_usize;
    for (&r, &c) in radices.iter().zip(cell.iter()) {
        idx = idx * r + c;
    }
    idx
}

fn unflatten_cell_index(radices: &[usize], mut flat: usize) -> Option<Vec<usize>> {
    let total: usize = radices.iter().try_fold(1_usize, |acc, &r| acc.checked_mul(r))?;
    if flat >= total {
        return None;
    }
    let mut out = vec![0_usize; radices.len()];
    for pos in (0..radices.len()).rev() {
        let r = radices[pos];
        out[pos] = flat % r;
        flat /= r;
    }
    Some(out)
}

fn apply_swap_direction(details: &mut [PairwiseComparisonDetail], proc_eff: MultiplicityProcedure) {
    let is_unsigned_q = matches!(
        proc_eff,
        MultiplicityProcedure::TukeyKramer | MultiplicityProcedure::NewmanKeuls | MultiplicityProcedure::Duncan | MultiplicityProcedure::GamesHowell
    );
    for d in details {
        std::mem::swap(&mut d.group_a, &mut d.group_b);
        std::mem::swap(&mut d.label_a, &mut d.label_b);
        d.mean_diff = -d.mean_diff;
        if !is_unsigned_q {
            d.statistic = -d.statistic;
        }
        if let Some((lo, hi)) = d.ci {
            d.ci = Some((-hi, -lo));
        }
    }
}

struct CellPairFamilyOptions<'a> {
    mult_spec: &'a MultiplicitySpec,
    confidence: ConfidenceLevel,
    swap_direction: bool,
    tukey_family_hint: Option<(usize, usize)>,
}

fn evaluate_cell_pair_family(
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    cell_pairs: &[(Vec<usize>, Vec<usize>)],
    opts: &CellPairFamilyOptions<'_>,
    crit_memo: &mut CriticalValueMemo,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    if cell_pairs.is_empty() {
        return Ok(Vec::new());
    }
    let mult_spec = opts.mult_spec;
    let unequal = is_unequal_variance_method(mult_spec.method);
    let radices: Vec<usize> = obs.factor_levels.iter().map(Vec::len).collect();

    let mut labels_owned: Vec<(usize, usize, String, String, ContrastEstimate)> = Vec::with_capacity(cell_pairs.len());
    for (ca, cb) in cell_pairs {
        let Some(est) = post_hoc.eval_cell_pair(ca, cb, unequal)? else {
            continue;
        };
        labels_owned.push((
            flatten_cell_index(&radices, ca),
            flatten_cell_index(&radices, cb),
            format_cell_label(obs, ca),
            format_cell_label(obs, cb),
            est,
        ));
    }
    if labels_owned.is_empty() {
        return Ok(Vec::new());
    }

    let entries: Vec<NamedSliceContrast<'_>> = labels_owned
        .iter()
        .map(|(ia, ib, la, lb, est)| NamedSliceContrast {
            id_a: *ia,
            id_b: *ib,
            label_a: la.as_str(),
            label_b: lb.as_str(),
            diff: est.diff,
            se: est.se,
            df: est.df,
        })
        .collect();

    finalize_named_cell_contrasts(obs, &entries, opts, crit_memo)
}

fn finalize_named_cell_contrasts(
    obs: &FactorialObservations,
    entries: &[NamedSliceContrast<'_>],
    opts: &CellPairFamilyOptions<'_>,
    crit_memo: &mut CriticalValueMemo,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let mult_spec = opts.mult_spec;
    let ci_alpha = opts.confidence.alpha();
    let sig_alpha = mult_spec.effective_significance_alpha(ci_alpha);
    let mut details = if matches!(mult_spec.method, MultiplicityMethod::TukeyHsd | MultiplicityMethod::GamesHowell) {
        let (n_slices, k_means) = opts.tukey_family_hint.unwrap_or_else(|| {
            let mut uniq = BTreeSet::new();
            for e in entries {
                uniq.insert(e.id_a);
                uniq.insert(e.id_b);
            }
            (1, uniq.len().max(2))
        });
        eval_tukey_contrast_entries(entries, n_slices, k_means, sig_alpha, ci_alpha, mult_spec.report_confidence_intervals, crit_memo)?
    } else if mult_spec.method == MultiplicityMethod::Scheffe {
        let (n_slices, k_means) = opts.tukey_family_hint.unwrap_or_else(|| {
            let total_cells: usize = obs.factor_levels.iter().map(Vec::len).product();
            (1, total_cells.max(2))
        });
        eval_scheffe_contrast_entries(entries, n_slices, k_means, sig_alpha, ci_alpha, mult_spec.report_confidence_intervals)?
    } else {
        let proc_req = MultiplicityProcedure::from(mult_spec.method);
        if matches!(proc_req, MultiplicityProcedure::Dunnett { .. } | MultiplicityProcedure::NewmanKeuls | MultiplicityProcedure::Duncan) {
            return Err(StatsError::IncompatibleAnalysisSpec {
                expected: "a multiplicity procedure supported for arbitrary cell-pair subsets (None, TukeyHsd, GamesHowell, Scheffe, Bonferroni, Sidak, HolmBonferroni, Hochberg, Hommel, HolmSidak, TamhaneT2, DunnettT3, FisherLsd, or FDR); use Standard, PerSliceFamilies, TwoFactorFamilies, or SingleGrandFamily for Duncan/NewmanKeuls",
            });
        }
        compare_independent_contrast_family_with_memo(entries, proc_req, sig_alpha, ci_alpha, mult_spec.report_confidence_intervals, crit_memo)?
    };
    if opts.swap_direction {
        apply_swap_direction(&mut details, MultiplicityProcedure::from(mult_spec.method));
    }
    Ok(details)
}

type CellCoordPair = (Vec<usize>, Vec<usize>);

fn collect_one_factor_diff_pairs_by_factor(obs: &FactorialObservations, varying_factor: usize) -> Result<Vec<CellCoordPair>, StatsError> {
    let n_factors = obs.factor_levels.len();
    let other_factors: Vec<usize> = (0..n_factors).filter(|&f| f != varying_factor).collect();
    let other_radices: Vec<usize> = other_factors.iter().map(|&f| obs.factor_levels[f].len()).collect();
    let other_tuples = enumerate_cartesian(&other_radices)?;
    let k_var = obs.factor_levels[varying_factor].len();
    let mut pairs = Vec::new();
    for tup in &other_tuples {
        for a in 0..k_var {
            for b in (a + 1)..k_var {
                let mut ca = vec![0_usize; n_factors];
                let mut cb = vec![0_usize; n_factors];
                for (&f, &v) in other_factors.iter().zip(tup.iter()) {
                    ca[f] = v;
                    cb[f] = v;
                }
                ca[varying_factor] = a;
                cb[varying_factor] = b;
                pairs.push((ca, cb));
            }
        }
    }
    Ok(pairs)
}

fn swap_standard_multiplicity_outputs(out: &mut ResultSheet, start_tabs: usize, start_pairs: usize, method: MultiplicityMethod) {
    let is_unsigned_q = matches!(
        method,
        MultiplicityMethod::TukeyHsd | MultiplicityMethod::NewmanKeuls | MultiplicityMethod::Duncan | MultiplicityMethod::GamesHowell
    );
    for rec in &mut out.pairwise_comparisons[start_pairs..] {
        std::mem::swap(&mut rec.group_a, &mut rec.group_b);
        std::mem::swap(&mut rec.label_a, &mut rec.label_b);
        if let Some(d) = rec.estimate_diff {
            rec.estimate_diff = Some(-d);
        }
    }
    let mut pair_cursor = start_pairs;
    for tab in &mut out.tabs[start_tabs..] {
        if tab.kind != curvebook_doc::ResultTabKind::MultipleComparisons {
            continue;
        }
        // CB-1618: Rebuild swapped row labels from stored `label_a` / `label_b` on the matching
        // pairwise records instead of splitting on `" vs. "` (which scrambles level names containing `" vs. "`).
        for lbl in &mut tab.row_labels {
            if let Some(rec) = out.pairwise_comparisons.get(pair_cursor) {
                *lbl = format!("{} vs. {}", rec.label_a, rec.label_b);
                pair_cursor += 1;
            }
        }
        for row in &mut tab.rows {
            if let Some(curvebook_doc::ResultCell::Number { value, .. }) = row.first_mut() {
                *value = -*value;
            }
            if !is_unsigned_q && let Some(curvebook_doc::ResultCell::Number { value, .. }) = row.get_mut(2) {
                *value = -*value;
            }
            if let Some(curvebook_doc::ResultCell::ConfidenceInterval { lower, upper }) = row.get_mut(6) {
                let new_lo = match *upper {
                    curvebook_doc::CiBound::Finite(u) => curvebook_doc::CiBound::Finite(-u),
                    curvebook_doc::CiBound::Open => curvebook_doc::CiBound::Open,
                    curvebook_doc::CiBound::Unavailable => curvebook_doc::CiBound::Unavailable,
                };
                let new_hi = match *lower {
                    curvebook_doc::CiBound::Finite(l) => curvebook_doc::CiBound::Finite(-l),
                    curvebook_doc::CiBound::Open => curvebook_doc::CiBound::Open,
                    curvebook_doc::CiBound::Unavailable => curvebook_doc::CiBound::Unavailable,
                };
                *lower = new_lo;
                *upper = new_hi;
            }
        }
    }
}

pub(crate) struct FactorialMultiplicityOpts<'a> {
    pub(crate) mult_spec: &'a MultiplicitySpec,
    pub(crate) control_factor: Option<usize>,
    pub(crate) all_pairs_factor: Option<usize>,
    pub(crate) family_mode: FactorialComparisonFamilyMode,
    pub(crate) preselected_pairs: &'a [(usize, usize)],
    pub(crate) swap_direction: bool,
    pub(crate) p_fmt: PValueFormat,
    pub(crate) confidence: ConfidenceLevel,
    /// Omnibus two-way interaction *P* value (`None` when no interaction term is in the model or when `n_factors != 2`).
    pub(crate) two_way_interaction_p: Option<f64>,
}

#[derive(Clone, Copy)]
struct SliceEvalOpts<'a> {
    mult_spec: &'a MultiplicitySpec,
    confidence: ConfidenceLevel,
    swap_direction: bool,
    per_slice: bool,
    two_way_interaction_p: Option<f64>,
}

struct SliceEvalOutcome {
    details: Vec<PairwiseComparisonDetail>,
    pair_keys: Vec<(usize, usize)>,
    slice_meta: PerSliceFamilyMeta,
    extra_note: Option<String>,
}

fn evaluate_target_factor_slices(
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    target_f: usize,
    target_pairs: &[(usize, usize)],
    opts: SliceEvalOpts<'_>,
) -> Result<SliceEvalOutcome, StatsError> {
    let SliceEvalOpts { mult_spec, confidence, swap_direction, per_slice, .. } = opts;
    let n_factors = obs.factor_levels.len();
    let k_var = obs.factor_levels[target_f].len();
    if k_var < 2 || target_pairs.is_empty() {
        return Ok(SliceEvalOutcome {
            details: Vec::new(),
            pair_keys: Vec::new(),
            slice_meta: PerSliceFamilyMeta { n_slices: 0, max_slice_comparisons: 0 },
            extra_note: None,
        });
    }
    let unequal = is_unequal_variance_method(mult_spec.method);
    let radices: Vec<usize> = obs.factor_levels.iter().map(Vec::len).collect();
    let other_factors: Vec<usize> = (0..n_factors).filter(|&f| f != target_f).collect();
    let other_radices: Vec<usize> = other_factors.iter().map(|&f| obs.factor_levels[f].len()).collect();
    let other_tuples = enumerate_cartesian(&other_radices)?;

    let mut slice_groups = Vec::with_capacity(other_tuples.len());
    for tup in &other_tuples {
        let slice_levels: Vec<(usize, String)> = (0..k_var)
            .map(|lvl| {
                let mut cell = vec![0_usize; n_factors];
                for (&f, &v) in other_factors.iter().zip(tup.iter()) {
                    cell[f] = v;
                }
                cell[target_f] = lvl;
                (flatten_cell_index(&radices, &cell), format_cell_label(obs, &cell))
            })
            .collect();
        let mut pairs = Vec::with_capacity(target_pairs.len());
        for &(i, j) in target_pairs {
            let est_opt = if other_factors.len() == 1 {
                post_hoc.eval_simple_pair(other_factors[0], tup[0], target_f, i, j, unequal)?
            } else {
                let mut ca = vec![0_usize; n_factors];
                let mut cb = vec![0_usize; n_factors];
                for (&f, &v) in other_factors.iter().zip(tup.iter()) {
                    ca[f] = v;
                    cb[f] = v;
                }
                ca[target_f] = i;
                cb[target_f] = j;
                post_hoc.eval_cell_pair(&ca, &cb, unequal)?
            };
            if let Some(est) = est_opt {
                pairs.push((i, j, est));
            }
        }
        if !pairs.is_empty() {
            slice_groups.push((slice_levels, pairs));
        }
    }
    if slice_groups.is_empty() {
        return Ok(SliceEvalOutcome {
            details: Vec::new(),
            pair_keys: Vec::new(),
            slice_meta: PerSliceFamilyMeta { n_slices: 0, max_slice_comparisons: 0 },
            extra_note: None,
        });
    }
    let n_slices = slice_groups.len();
    let max_slice_comparisons = slice_groups.iter().map(|(_, pairs)| pairs.len()).max().unwrap_or(0);
    let pair_keys: Vec<(usize, usize)> = slice_groups.iter().flat_map(|(_, pairs)| pairs.iter().map(|&(i, j, _)| (i, j))).collect();
    let mut extra_note: Option<String> = None;
    let mut details = if !per_slice && is_contrast_count_multiplicity_method(mult_spec.method) {
        let mut flat_refs = Vec::new();
        for (slice_levels, pairs) in &slice_groups {
            for &(i, j, ref est) in pairs {
                flat_refs.push(NamedSliceContrast {
                    id_a: slice_levels[i].0,
                    id_b: slice_levels[j].0,
                    label_a: slice_levels[i].1.as_str(),
                    label_b: slice_levels[j].1.as_str(),
                    diff: est.diff,
                    se: est.se,
                    df: est.df,
                });
            }
        }
        let sig_alpha = mult_spec.effective_significance_alpha(confidence.alpha());
        compare_independent_contrast_family(
            &flat_refs,
            mult_spec.method.into(),
            sig_alpha,
            confidence.alpha(),
            mult_spec.report_confidence_intervals,
        )?
    } else {
        let level_means: Vec<Option<f64>> = vec![None; k_var];
        let eff_slices = if per_slice { 1 } else { n_slices };
        let mut all_det = Vec::new();
        let mut crit_memo = CriticalValueMemo::new();
        for (slice_levels, pairs) in slice_groups {
            let (slice_det, note_opt) = compare_contrast_family_with_memo(
                ContrastFamilyEval { levels: &slice_levels, level_means: &level_means, mult_spec, confidence, n_slices: eff_slices, pairs },
                &mut crit_memo,
            )?;
            if extra_note.is_none() {
                extra_note = note_opt;
            }
            all_det.extend(slice_det);
        }
        all_det
    };
    if swap_direction {
        apply_swap_direction(&mut details, MultiplicityProcedure::from(mult_spec.method));
    }
    Ok(SliceEvalOutcome { details, pair_keys, slice_meta: PerSliceFamilyMeta { n_slices, max_slice_comparisons }, extra_note })
}

/// Maximum number of pairwise cell comparisons allowed in a single grand family (CB-786).
const MAX_GRAND_FAMILY_PAIRS: usize = 50_000;

fn evaluate_cell_pair_family_indexed(
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    all_cells: &[Vec<usize>],
    pair_indices: &[(usize, usize)],
    opts: &CellPairFamilyOptions<'_>,
    crit_memo: &mut CriticalValueMemo,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    if pair_indices.is_empty() {
        return Ok(Vec::new());
    }
    let mult_spec = opts.mult_spec;
    let unequal = is_unequal_variance_method(mult_spec.method);
    let radices: Vec<usize> = obs.factor_levels.iter().map(Vec::len).collect();
    let cell_ids: Vec<usize> = all_cells.iter().map(|c| flatten_cell_index(&radices, c)).collect();
    let cell_labels: Vec<String> = all_cells.iter().map(|c| format_cell_label(obs, c)).collect();

    let mut evaluated: Vec<(usize, usize, ContrastEstimate)> = Vec::with_capacity(pair_indices.len());
    for &(ia, ib) in pair_indices {
        let Some(est) = post_hoc.eval_cell_pair(&all_cells[ia], &all_cells[ib], unequal)? else {
            continue;
        };
        evaluated.push((ia, ib, est));
    }
    if evaluated.is_empty() {
        return Ok(Vec::new());
    }
    let entries: Vec<NamedSliceContrast<'_>> = evaluated
        .iter()
        .map(|(ia, ib, est)| NamedSliceContrast {
            id_a: cell_ids[*ia],
            id_b: cell_ids[*ib],
            label_a: cell_labels[*ia].as_str(),
            label_b: cell_labels[*ib].as_str(),
            diff: est.diff,
            se: est.se,
            df: est.df,
        })
        .collect();
    finalize_named_cell_contrasts(obs, &entries, opts, crit_memo)
}

fn run_single_grand_family_posthoc(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    mult_spec: &MultiplicitySpec,
    swap_direction: bool,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let radices: Vec<usize> = obs.factor_levels.iter().map(Vec::len).collect();
    let all_cells = enumerate_cartesian(&radices)?;
    let total_cells = all_cells.len();
    let n_pairs = total_cells.saturating_mul(total_cells.saturating_sub(1)) / 2;
    if n_pairs > MAX_GRAND_FAMILY_PAIRS {
        return Err(StatsError::InvalidParameter { name: "grand_family_pairs", value: n_pairs as f64 });
    }
    let mut crit_memo = CriticalValueMemo::new();
    let details = if matches!(mult_spec.method, MultiplicityMethod::Duncan | MultiplicityMethod::NewmanKeuls) {
        let unequal = is_unequal_variance_method(mult_spec.method);
        let cell_levels: Vec<(usize, String)> = all_cells.iter().map(|c| (flatten_cell_index(&radices, c), format_cell_label(obs, c))).collect();
        let cell_means: Vec<Option<f64>> = all_cells.iter().map(|c| Some(post_hoc.predict_cell(c))).collect();
        let mut pairs = Vec::with_capacity(n_pairs);
        for i in 0..total_cells {
            for j in (i + 1)..total_cells {
                if let Some(est) = post_hoc.eval_cell_pair(&all_cells[i], &all_cells[j], unequal)? {
                    pairs.push((i, j, est));
                }
            }
        }
        let (mut det, _) = compare_contrast_family_with_memo(
            ContrastFamilyEval { levels: &cell_levels, level_means: &cell_means, mult_spec, confidence, n_slices: 1, pairs },
            &mut crit_memo,
        )?;
        if swap_direction {
            apply_swap_direction(&mut det, MultiplicityProcedure::from(mult_spec.method));
        }
        det
    } else {
        let mut pair_indices: Vec<(usize, usize)> = Vec::with_capacity(n_pairs);
        for i in 0..total_cells {
            for j in (i + 1)..total_cells {
                pair_indices.push((i, j));
            }
        }
        evaluate_cell_pair_family_indexed(
            obs,
            post_hoc,
            &all_cells,
            &pair_indices,
            &CellPairFamilyOptions { mult_spec, confidence, swap_direction, tukey_family_hint: Some((1, total_cells)) },
            &mut crit_memo,
        )?
    };
    let note = format!("Single grand family pooling all {} pairwise cell comparisons across {} cells.", details.len(), total_cells);
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons-grand-family",
        "Multiple comparisons: single grand family",
        p_fmt,
        confidence,
        Some(note),
    );
    Ok(())
}

/// Canonical factor iteration order: within-row (varying column factor = 1 first for 2-way,
/// matching R oracle), then within-column (factor = 0), then any higher-order factors.
fn factorial_factor_order(n_factors: usize) -> Vec<usize> {
    if n_factors >= 2 {
        let mut ord = vec![1, 0];
        ord.extend(2..n_factors);
        ord
    } else {
        (0..n_factors).collect()
    }
}

fn maybe_append_per_slice_fwer_upper_bound(
    out: &mut ResultSheet,
    f_name: &str,
    n_slices: usize,
    mult_spec: &MultiplicitySpec,
    confidence: ConfidenceLevel,
) -> Option<String> {
    if n_slices < 2 || mult_spec.method.is_fdr() || mult_spec.method.is_unadjusted() {
        return None;
    }
    let alpha = mult_spec.effective_significance_alpha(confidence.alpha());
    let expected_fp_families = (n_slices as f64) * alpha;
    let fwer_upper_bound = expected_fp_families.clamp_or_lo(0.0, 1.0);
    let note = format!(
        "Per-slice adjustment controls FWER within each of the {n_slices} separate slice families at alpha = {alpha:.4}, not across the whole table: under the global null, the expected number of false-positive families is S * alpha = {expected_fp_families:.4}, and the table-wide FWER upper bound is <= {fwer_upper_bound:.4} ({:.1}%).",
        100.0 * fwer_upper_bound
    );
    out.checklist.push(curvebook_stats_core::common::checklist_item(
        format!("Per-slice family-wise error upper bound ({f_name})"),
        ChecklistStatus::Info,
        Some(format!("S = {n_slices} families, E[FP families] = {expected_fp_families:.4}, table-wide FWER upper bound <= {fwer_upper_bound:.4}")),
        note.clone(),
    ));
    Some(note)
}

fn run_factor_slice_families(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    family_target: Option<&FactorialFamilyTarget>,
    opts: SliceEvalOpts<'_>,
    p_fmt: PValueFormat,
) -> Result<(), StatsError> {
    let SliceEvalOpts { mult_spec, confidence, swap_direction, per_slice, two_way_interaction_p } = opts;
    let ci_alpha = confidence.alpha();
    let pair_alpha = mult_spec.effective_significance_alpha(ci_alpha);
    let tab_prefix = if per_slice { "multiple-comparisons-per-slice-factor" } else { "multiple-comparisons-family-factor" };
    let emit_slice_tab = |out: &mut ResultSheet, f_var: usize, eval: &SliceEvalOutcome, mut note: String| {
        if eval.details.is_empty() {
            return;
        }
        let n_slices = eval.slice_meta.n_slices;
        let f_name = obs.factor_names.get(f_var).map_or("Factor", String::as_str);
        let tab_id = format!("{tab_prefix}-{}", f_var + 1);
        let title = if per_slice {
            format!("Multiple comparisons (per-slice families): {f_name}")
        } else {
            format!("Multiple comparisons: family varying {f_name}")
        };
        if let Some(extra) = &eval.extra_note {
            note.push(' ');
            note.push_str(extra);
        }
        if per_slice && let Some(bound_note) = maybe_append_per_slice_fwer_upper_bound(out, f_name, n_slices, mult_spec, confidence) {
            note.push(' ');
            note.push_str(&bound_note);
        }
        if obs.factor_levels.len() == 2
            && let Some(inote) =
                maybe_emit_simple_effects_interaction_note(out, two_way_interaction_p, &eval.pair_keys, &eval.details, ci_alpha, pair_alpha, p_fmt)
        {
            note.push(' ');
            note.push_str(&inote);
        }
        push_pairwise_outputs_with_opts(
            out,
            &eval.details,
            PairwiseTabOpts {
                tab_id: &tab_id,
                title: &title,
                p_fmt,
                confidence,
                effective_method_override: None,
                per_slice_meta: per_slice.then_some(eval.slice_meta),
                extra_footnote: Some(note),
            },
        );
    };

    if let Some(target) = family_target {
        let target_f = target.factor();
        let k_var = obs.factor_levels[target_f].len();
        let target_pairs = target.pair_indices(k_var);
        let eval = evaluate_target_factor_slices(
            obs,
            post_hoc,
            target_f,
            &target_pairs,
            SliceEvalOpts { mult_spec, confidence, swap_direction, per_slice, two_way_interaction_p },
        )?;
        let n_slices = eval.slice_meta.n_slices;
        let f_name = obs.factor_names.get(target_f).map_or("Factor", String::as_str);
        let note = match (per_slice, target) {
            (false, FactorialFamilyTarget::AllPairs { .. }) => format!(
                "Multiplicity adjusted across the single family of {} all-pairwise simple-effect comparisons varying {f_name}.",
                eval.details.len()
            ),
            (false, FactorialFamilyTarget::Control { control, .. }) => {
                let ctrl_lbl = obs.factor_levels[target_f].get(*control).map_or("control", String::as_str);
                format!(
                    "Multiplicity adjusted across the single family of {} control-versus-all comparisons varying {f_name} against `{ctrl_lbl}`.",
                    eval.details.len()
                )
            }
            (false, FactorialFamilyTarget::SelectedPairs { pairs, .. }) => format!(
                "Multiplicity adjusted across the single family of {} planned comparison(s) ({} selected pair(s) per slice) varying {f_name}.",
                eval.details.len(),
                pairs.len()
            ),
            (true, FactorialFamilyTarget::AllPairs { .. }) => {
                format!("Each slice of {} levels of {f_name} is adjusted independently as its own comparison family ({n_slices} slices).", k_var)
            }
            (true, FactorialFamilyTarget::Control { control, .. }) => {
                let ctrl_lbl = obs.factor_levels[target_f].get(*control).map_or("control", String::as_str);
                format!(
                    "Each slice compares {} non-control levels of {f_name} against `{ctrl_lbl}` as its own comparison family ({n_slices} slices).",
                    k_var.saturating_sub(1)
                )
            }
            (true, FactorialFamilyTarget::SelectedPairs { pairs, .. }) => {
                format!("Each slice compares {} selected pair(s) of {f_name} as its own comparison family ({n_slices} slices).", pairs.len())
            }
        };
        emit_slice_tab(out, target_f, &eval, note);
        return Ok(());
    }

    for f_var in factorial_factor_order(obs.factor_levels.len()) {
        let k_var = obs.factor_levels[f_var].len();
        if k_var < 2 {
            continue;
        }
        let mut all_pairs = Vec::with_capacity(k_var * (k_var - 1) / 2);
        for a in 0..k_var {
            for b in (a + 1)..k_var {
                all_pairs.push((a, b));
            }
        }
        let eval = evaluate_target_factor_slices(
            obs,
            post_hoc,
            f_var,
            &all_pairs,
            SliceEvalOpts { mult_spec, confidence, swap_direction, per_slice, two_way_interaction_p },
        )?;
        let n_slices = eval.slice_meta.n_slices;
        let f_name = obs.factor_names.get(f_var).map_or("Factor", String::as_str);
        let note = if per_slice {
            format!("Each slice of {} levels of {f_name} is adjusted independently as its own comparison family ({} slices).", k_var, n_slices)
        } else {
            format!("Multiplicity adjusted within the factor family of {} comparisons varying {f_name}.", eval.details.len())
        };
        emit_slice_tab(out, f_var, &eval, note);
    }
    Ok(())
}

fn run_one_factor_diff_posthoc(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    mult_spec: &MultiplicitySpec,
    swap_direction: bool,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let mut all_pairs = Vec::new();
    for f_var in factorial_factor_order(obs.factor_levels.len()) {
        all_pairs.extend(collect_one_factor_diff_pairs_by_factor(obs, f_var)?);
    }
    let total_cells: usize = obs.factor_levels.iter().map(Vec::len).product();
    let mut crit_memo = CriticalValueMemo::new();
    let details = evaluate_cell_pair_family(
        obs,
        post_hoc,
        &all_pairs,
        &CellPairFamilyOptions { mult_spec, confidence, swap_direction, tukey_family_hint: Some((1, total_cells)) },
        &mut crit_memo,
    )?;
    let note = format!("Single family across all {} cell pairs differing by exactly one factor.", details.len());
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons-one-factor-diff",
        "Multiple comparisons: cells differing by one factor",
        p_fmt,
        confidence,
        Some(note),
    );
    Ok(())
}

/// Whether `mode` can be combined with the post-hoc test and comparison subset in `mult_spec`.
///
/// Newman–Keuls and Duncan step through complete sets of ordered means, so they need a family that
/// contains every pair of its cells. Comparisons with a control or between chosen levels select
/// within one factor, which a family that spans several factors cannot express.
///
/// References: Keuls, M. (1952), *Euphytica* 1:112–122; Duncan, D. B. (1955), *Biometrics* 11(1):1–42.
#[must_use]
pub const fn factorial_family_mode_is_supported(mode: FactorialComparisonFamilyMode, mult_spec: &MultiplicitySpec) -> bool {
    if matches!(mult_spec.method, MultiplicityMethod::None) {
        return true;
    }
    let targeted = mult_spec.effective_control_column().is_some() || mult_spec.selected_pairs.is_some();
    match mode {
        FactorialComparisonFamilyMode::Standard
        | FactorialComparisonFamilyMode::PerSliceFamilies
        | FactorialComparisonFamilyMode::TwoFactorFamilies => true,
        FactorialComparisonFamilyMode::SingleGrandFamily => !targeted,
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor | FactorialComparisonFamilyMode::PreselectedPairs => {
            !targeted && !matches!(mult_spec.method, MultiplicityMethod::NewmanKeuls | MultiplicityMethod::Duncan)
        }
    }
}

pub(crate) fn run_factorial_multiplicity_with_options(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    result: &FactorialAnovaResult,
    opts: &FactorialMultiplicityOpts<'_>,
) -> Result<(), StatsError> {
    let FactorialMultiplicityOpts {
        mult_spec,
        control_factor,
        all_pairs_factor,
        family_mode,
        preselected_pairs,
        swap_direction,
        p_fmt,
        confidence,
        two_way_interaction_p,
    } = *opts;
    if mult_spec.method == MultiplicityMethod::None {
        if mult_spec.control_column.is_some() || mult_spec.selected_pairs.is_some() {
            let _ = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult_spec)?;
        }
        return Ok(());
    }
    if matches!(mult_spec.method, MultiplicityMethod::DunnRankSum | MultiplicityMethod::LinearTrend) {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "parametric pairwise, vs-control, or selected-pairs factorial post-hoc procedure (None, TukeyHsd, NewmanKeuls, Dunnett, GamesHowell, TamhaneT2, DunnettT3, Bonferroni, Sidak, HolmSidak, FisherLsd, or FDR)",
        });
    }
    // CB-1423: REML contrasts use one model-based covariance, so an unequal-variance procedure
    // would silently run on pooled standard errors under its own name.
    if matches!(post_hoc, FactorialPostHocContext::Reml(_)) && is_unequal_variance_method(mult_spec.method) {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "post-hoc procedure compatible with a mixed-effects REML factorial fit (None, TukeyHsd, NewmanKeuls, Dunnett, Bonferroni, Sidak, HolmSidak, FisherLsd, or FDR); Games-Howell, Tamhane's T2 and Dunnett's T3 need separate group variances",
        });
    }
    let effective_all_pairs_factor = if matches!(
        family_mode,
        FactorialComparisonFamilyMode::Standard | FactorialComparisonFamilyMode::TwoFactorFamilies | FactorialComparisonFamilyMode::PerSliceFamilies
    ) {
        all_pairs_factor
    } else {
        None
    };
    let family_target = resolve_factorial_family_target(obs, mult_spec, control_factor, effective_all_pairs_factor)?;
    if let (FactorialPostHocContext::Reml(model), Some(target)) = (post_hoc, &family_target)
        && !model.subsets.iter().any(|subset| subset.contains(&target.factor()))
    {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "planned or control comparisons of a factor that is in the model formula" });
    }
    if !result.df_residual.is_finite() || result.df_residual < 1.0 || !result.ms_residual.is_finite() || result.ms_residual < 0.0 {
        return Ok(());
    }

    match family_mode {
        FactorialComparisonFamilyMode::Standard => {
            let start_tabs = out.tabs.len();
            let start_pairs = out.pairwise_comparisons.len();
            run_factorial_multiplicity_standard(out, obs, post_hoc, family_target.as_ref(), opts)?;
            if swap_direction {
                swap_standard_multiplicity_outputs(out, start_tabs, start_pairs, mult_spec.method);
            }
            Ok(())
        }
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor => {
            if family_target.as_ref().is_some_and(FactorialFamilyTarget::is_subset_target) {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "Standard, PerSliceFamilies, or TwoFactorFamilies comparison_family_mode for control-vs-all or selected-pairs factorial comparisons",
                });
            }
            run_one_factor_diff_posthoc(out, obs, post_hoc, mult_spec, swap_direction, p_fmt, confidence)
        }
        FactorialComparisonFamilyMode::SingleGrandFamily => {
            if family_target.as_ref().is_some_and(FactorialFamilyTarget::is_subset_target) {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "Standard, PerSliceFamilies, or TwoFactorFamilies comparison_family_mode for control-vs-all or selected-pairs factorial comparisons",
                });
            }
            run_single_grand_family_posthoc(out, obs, post_hoc, mult_spec, swap_direction, p_fmt, confidence)
        }
        FactorialComparisonFamilyMode::TwoFactorFamilies => run_factor_slice_families(
            out,
            obs,
            post_hoc,
            family_target.as_ref(),
            SliceEvalOpts { mult_spec, confidence, swap_direction, per_slice: false, two_way_interaction_p },
            p_fmt,
        ),
        FactorialComparisonFamilyMode::PerSliceFamilies => run_factor_slice_families(
            out,
            obs,
            post_hoc,
            family_target.as_ref(),
            SliceEvalOpts { mult_spec, confidence, swap_direction, per_slice: true, two_way_interaction_p },
            p_fmt,
        ),
        FactorialComparisonFamilyMode::PreselectedPairs => {
            if family_target.as_ref().is_some_and(FactorialFamilyTarget::is_subset_target) {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "Standard, PerSliceFamilies, or TwoFactorFamilies comparison_family_mode for control-vs-all or selected-pairs factorial comparisons",
                });
            }
            if preselected_pairs.is_empty() {
                return Err(StatsError::EmptyInput);
            }
            let radices: Vec<usize> = obs.factor_levels.iter().map(Vec::len).collect();
            let mut pairs = Vec::with_capacity(preselected_pairs.len());
            for &(idx_a, idx_b) in preselected_pairs {
                if idx_a == idx_b {
                    return Err(StatsError::InvalidParameter { name: "preselected_pairs", value: idx_a as f64 });
                }
                let ca =
                    unflatten_cell_index(&radices, idx_a).ok_or(StatsError::InvalidParameter { name: "preselected_pairs", value: idx_a as f64 })?;
                let cb =
                    unflatten_cell_index(&radices, idx_b).ok_or(StatsError::InvalidParameter { name: "preselected_pairs", value: idx_b as f64 })?;
                pairs.push((ca, cb));
            }
            let mut crit_memo = CriticalValueMemo::new();
            let details = evaluate_cell_pair_family(
                obs,
                post_hoc,
                &pairs,
                &CellPairFamilyOptions { mult_spec, confidence, swap_direction, tukey_family_hint: None },
                &mut crit_memo,
            )?;
            let note = format!("Multiplicity adjusted across {} user-preselected cell pair(s).", details.len());
            push_pairwise_outputs_with_footnote(
                out,
                &details,
                "multiple-comparisons-preselected",
                "Multiple comparisons: preselected pairs",
                p_fmt,
                confidence,
                Some(note),
            );
            Ok(())
        }
    }
}

fn run_factorial_multiplicity_standard(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    family_target: Option<&FactorialFamilyTarget>,
    opts: &FactorialMultiplicityOpts<'_>,
) -> Result<(), StatsError> {
    let FactorialMultiplicityOpts { mult_spec, p_fmt, confidence, two_way_interaction_p, .. } = *opts;
    let unequal = is_unequal_variance_method(mult_spec.method);
    let mut next_group_id = 0_usize;
    let mut crit_memo = CriticalValueMemo::new();

    for (f_idx, levels) in obs.factor_levels.iter().enumerate() {
        let k = levels.len();
        if k < 2 {
            continue;
        }
        if let Some(target) = family_target
            && f_idx != target.factor()
        {
            continue;
        }
        validate_dunnett_ctrl(mult_spec, k)?;
        let base_id = next_group_id;
        next_group_id += k;
        let numbered_levels: Vec<(usize, String)> = levels.iter().enumerate().map(|(i, l)| (base_id + i, l.clone())).collect();
        let pairs = collect_factor_pairs(k, mult_spec, |i, j| post_hoc.eval_marginal_pair(f_idx, i, j, unequal))?;
        if pairs.is_empty() {
            continue;
        }
        let mut level_means = Vec::with_capacity(k);
        for lvl in 0..k {
            level_means.push(post_hoc.level_mean_estimate(f_idx, lvl)?);
        }
        let (details, fam_note) = compare_contrast_family_with_memo(
            ContrastFamilyEval { levels: &numbered_levels, level_means: &level_means, mult_spec, confidence, n_slices: 1, pairs },
            &mut crit_memo,
        )?;
        let tab_id = match f_idx {
            0 => String::from("multiple-comparisons-factor-a"),
            1 => String::from("multiple-comparisons-factor-b"),
            n => format!("multiple-comparisons-factor-{}", n + 1),
        };
        let f_name = obs.factor_names.get(f_idx).map_or("Factor", String::as_str);
        let title = format!("Multiple comparisons: {f_name} (marginal means)");
        let mut notes = Vec::new();
        if let Some(target) = family_target
            && obs.factor_levels.len() >= 2
        {
            match target {
                FactorialFamilyTarget::AllPairs { .. } => {
                    notes.push(format!("All-pairwise comparisons target {f_name}."));
                }
                FactorialFamilyTarget::Control { control, .. } => {
                    let ctrl_lbl = levels.get(*control).map_or("control", String::as_str);
                    let label = if matches!(mult_spec.method, MultiplicityMethod::Dunnett { .. }) {
                        "Dunnett many-to-one comparisons"
                    } else {
                        "Control-versus-all comparisons"
                    };
                    notes.push(format!("{label} target {f_name} against control level `{ctrl_lbl}` (index {control})."));
                }
                FactorialFamilyTarget::SelectedPairs { pairs, .. } => {
                    notes.push(format!("Planned pairwise comparisons target {f_name} across {} selected pair(s).", pairs.len()));
                }
            }
        }
        if let Some(fn_str) = fam_note {
            notes.push(fn_str);
        }
        let extra_note = if notes.is_empty() { None } else { Some(notes.join(" ")) };
        push_pairwise_outputs_with_footnote(out, &details, &tab_id, &title, p_fmt, confidence, extra_note);
    }

    if obs.factor_levels.len() >= 2 {
        let name_a = obs.factor_names.first().map_or("Factor A", String::as_str);
        let name_b = obs.factor_names.get(1).map_or("Factor B", String::as_str);
        if family_target.is_none_or(|t| t.factor() == 0) {
            let title_a_within_b = format!("Simple effects: {name_a} within {name_b}");
            run_simple_effects_for_pair(
                out,
                obs,
                post_hoc,
                &SimpleEffectsSpec {
                    cond_factor: 1,
                    target_factor: 0,
                    mult_spec,
                    tab_id: "multiple-comparisons-simple-a-within-b",
                    title: &title_a_within_b,
                    p_fmt,
                    confidence,
                    interaction_p: two_way_interaction_p,
                },
                &mut next_group_id,
                &mut crit_memo,
            )?;
        }
        if family_target.is_none_or(|t| t.factor() == 1) {
            let title_b_within_a = format!("Simple effects: {name_b} within {name_a}");
            run_simple_effects_for_pair(
                out,
                obs,
                post_hoc,
                &SimpleEffectsSpec {
                    cond_factor: 0,
                    target_factor: 1,
                    mult_spec,
                    tab_id: "multiple-comparisons-simple-b-within-a",
                    title: &title_b_within_a,
                    p_fmt,
                    confidence,
                    interaction_p: two_way_interaction_p,
                },
                &mut next_group_id,
                &mut crit_memo,
            )?;
        }
    }

    Ok(())
}

fn run_simple_effects_for_pair(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    cfg: &SimpleEffectsSpec<'_>,
    next_group_id: &mut usize,
    crit_memo: &mut CriticalValueMemo,
) -> Result<(), StatsError> {
    let cond_levels = &obs.factor_levels[cfg.cond_factor];
    let target_levels = &obs.factor_levels[cfg.target_factor];
    let k_t = target_levels.len();
    if k_t < 2 {
        return Ok(());
    }
    validate_dunnett_ctrl(cfg.mult_spec, k_t)?;
    let unequal = is_unequal_variance_method(cfg.mult_spec.method);
    let ci_alpha = cfg.confidence.alpha();

    if k_t == 2 {
        let (idx_a, idx_b) = if let Some(pairs) = cfg.mult_spec.selected_pairs.as_deref()
            && let Some(&(a, b)) = pairs.first()
        {
            (a, b)
        } else {
            match cfg.mult_spec.effective_control_column() {
                Some(0) => (1, 0),
                _ => (0, 1),
            }
        };
        struct TwoLvlItem {
            id_a: usize,
            id_b: usize,
            lbl_a: String,
            lbl_b: String,
            est: ContrastEstimate,
        }
        let mut items = Vec::with_capacity(cond_levels.len());
        for (c_idx, cond_label) in cond_levels.iter().enumerate() {
            if let Some(est) = post_hoc.eval_simple_pair(cfg.cond_factor, c_idx, cfg.target_factor, idx_a, idx_b, unequal)? {
                let id_a = *next_group_id;
                let id_b = *next_group_id + 1;
                *next_group_id += 2;
                items.push(TwoLvlItem {
                    id_a,
                    id_b,
                    lbl_a: format!("{cond_label} | {}", target_levels[idx_a]),
                    lbl_b: format!("{cond_label} | {}", target_levels[idx_b]),
                    est,
                });
            }
        }
        let slice_refs: Vec<NamedSliceContrast<'_>> = items
            .iter()
            .map(|it| NamedSliceContrast {
                id_a: it.id_a,
                id_b: it.id_b,
                label_a: it.lbl_a.as_str(),
                label_b: it.lbl_b.as_str(),
                diff: it.est.diff,
                se: it.est.se,
                df: it.est.df,
            })
            .collect();
        let scheffe_replaced_with_sidak = cfg.mult_spec.method == MultiplicityMethod::Scheffe;
        let eff_proc = if scheffe_replaced_with_sidak { MultiplicityProcedure::Sidak } else { MultiplicityProcedure::from(cfg.mult_spec.method) };
        let sig_alpha = cfg.mult_spec.effective_significance_alpha(ci_alpha);
        let combined = compare_independent_contrast_family_with_memo(
            &slice_refs,
            eff_proc,
            sig_alpha,
            ci_alpha,
            cfg.mult_spec.report_confidence_intervals,
            crit_memo,
        )?;
        let note = if scheffe_replaced_with_sidak {
            Some(format!(
                "Scheffe correction was replaced with Sidak for 2-level simple effects (1 df per slice), adjusted across all {} simple-effect comparisons.",
                combined.len()
            ))
        } else if combined.len() >= 2 && !matches!(cfg.mult_spec.method, MultiplicityMethod::None | MultiplicityMethod::FisherLsd) {
            Some(format!("Multiplicity adjusted across all {} simple-effect comparisons.", combined.len()))
        } else {
            None
        };
        let method_override = scheffe_replaced_with_sidak.then_some(MultiplicityMethod::Sidak);
        push_pairwise_outputs_with_effective_method(out, &combined, (cfg.tab_id, cfg.title), cfg.p_fmt, cfg.confidence, method_override, note);
        return Ok(());
    }

    let mut slice_groups = Vec::with_capacity(cond_levels.len());
    for (c_idx, cond_label) in cond_levels.iter().enumerate() {
        let base_id = *next_group_id;
        *next_group_id += k_t;
        let slice_levels: Vec<(usize, String)> =
            target_levels.iter().enumerate().map(|(i, l)| (base_id + i, format!("{cond_label} | {l}"))).collect();
        let pairs =
            collect_factor_pairs(k_t, cfg.mult_spec, |i, j| post_hoc.eval_simple_pair(cfg.cond_factor, c_idx, cfg.target_factor, i, j, unequal))?;
        if !pairs.is_empty() {
            slice_groups.push((slice_levels, pairs));
        }
    }
    if slice_groups.is_empty() {
        return Ok(());
    }

    let n_slices = slice_groups.len();
    let mut dunnett_fallback_note: Option<String> = None;
    let combined = if is_contrast_count_multiplicity_method(cfg.mult_spec.method) {
        let mut flat_refs = Vec::new();
        for (slice_levels, pairs) in &slice_groups {
            for &(i, j, ref est) in pairs {
                flat_refs.push(NamedSliceContrast {
                    id_a: slice_levels[i].0,
                    id_b: slice_levels[j].0,
                    label_a: slice_levels[i].1.as_str(),
                    label_b: slice_levels[j].1.as_str(),
                    diff: est.diff,
                    se: est.se,
                    df: est.df,
                });
            }
        }
        let sig_alpha = cfg.mult_spec.effective_significance_alpha(ci_alpha);
        compare_independent_contrast_family_with_memo(
            &flat_refs,
            cfg.mult_spec.method.into(),
            sig_alpha,
            ci_alpha,
            cfg.mult_spec.report_confidence_intervals,
            crit_memo,
        )?
    } else {
        let level_means: Vec<Option<f64>> = vec![None; k_t];
        let mut all_details = Vec::new();
        for (slice_levels, pairs) in slice_groups {
            let (details, note_opt) = compare_contrast_family_with_memo(
                ContrastFamilyEval {
                    levels: &slice_levels,
                    level_means: &level_means,
                    mult_spec: cfg.mult_spec,
                    confidence: cfg.confidence,
                    n_slices,
                    pairs,
                },
                crit_memo,
            )?;
            if dunnett_fallback_note.is_none() {
                dunnett_fallback_note = note_opt;
            }
            all_details.extend(details);
        }
        all_details
    };

    let mut notes = Vec::new();
    if combined.len() >= 2 && !matches!(cfg.mult_spec.method, MultiplicityMethod::None | MultiplicityMethod::FisherLsd) {
        notes.push(format!("Multiplicity adjusted across all {} simple-effect comparisons.", combined.len()));
    }
    if let Some(dn) = dunnett_fallback_note {
        notes.push(dn);
    }
    let merged_note = if notes.is_empty() { None } else { Some(notes.join(" ")) };
    push_pairwise_outputs_with_footnote(out, &combined, cfg.tab_id, cfg.title, cfg.p_fmt, cfg.confidence, merged_note);
    Ok(())
}
