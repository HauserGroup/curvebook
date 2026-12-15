//! Normal and lognormal Q-Q plot tab helpers for column descriptive analyses (Blom 1958).

use std::collections::HashMap;

use curvebook_doc::{ResultCell, ResultTab, ResultTabKind};

use super::super::moments::{blom_normal_quantiles, qq_pairs_from_sorted_and_z};
use super::IndexedRawSeries;
use crate::common::{TabBuilder, count_cell, num_cell, opt_num_cell, text_cell};
use crate::error::StatsError;

pub(super) struct SharedQqSeries<'a> {
    label: &'a str,
    normal_pairs: Option<Vec<(f64, f64)>>,
    lognormal_pairs: Option<Vec<(f64, f64)>>,
}

pub(super) fn compute_shared_qq_series<'a>(
    raw_series: &'a [IndexedRawSeries],
    sorted_series: &[Vec<f64>],
    need_normal: bool,
) -> Result<Vec<SharedQqSeries<'a>>, StatsError> {
    let mut z_cache: HashMap<usize, Vec<f64>> = HashMap::new();
    let mut out = Vec::with_capacity(raw_series.len());
    for (series, sorted) in raw_series.iter().zip(sorted_series) {
        if sorted.is_empty() {
            continue;
        }
        let n = sorted.len();
        if let std::collections::hash_map::Entry::Vacant(entry) = z_cache.entry(n) {
            entry.insert(blom_normal_quantiles(n)?);
        }
        let Some(blom_z) = z_cache.get(&n) else {
            return Err(StatsError::EmptyInput);
        };
        let normal_pairs = if need_normal { Some(qq_pairs_from_sorted_and_z(sorted, blom_z)?) } else { None };
        let lognormal_pairs = if sorted[0] > 0.0 {
            let sorted_logs: Vec<f64> = sorted.iter().map(|v| v.ln()).collect();
            qq_pairs_from_sorted_and_z(&sorted_logs, blom_z).ok()
        } else {
            None
        };
        out.push(SharedQqSeries { label: &series.label, normal_pairs, lognormal_pairs });
    }
    Ok(out)
}

pub(super) fn build_normal_qq_tab(qq_series: &[SharedQqSeries<'_>]) -> Option<ResultTab> {
    if qq_series.is_empty() {
        return None;
    }
    let mut tab = TabBuilder::new("normal-qq", "Normal & Lognormal Q-Q Quantiles", ResultTabKind::NormalQq).headers([
        "Data Set",
        "Order Index",
        "Normal Expected",
        "Normal Observed",
        "Lognormal Expected (ln)",
        "Lognormal Observed ln(Y)",
    ]);
    let mut row_count = 0_usize;

    for series in qq_series {
        let Some(normal_pairs) = series.normal_pairs.as_ref() else {
            continue;
        };
        let label = series.label;
        if series.lognormal_pairs.is_none() {
            tab.push_footnote(format!("{label}: lognormal Q-Q coordinates omitted because one or more values are <= 0."));
        }
        for (idx, &(exp_n, obs_n)) in normal_pairs.iter().enumerate() {
            let (exp_ln, obs_ln) = match series.lognormal_pairs.as_ref().and_then(|v| v.get(idx)) {
                Some(&(e, o)) => (Some(e), Some(o)),
                None => (None, None),
            };
            tab.push_row(
                format!("{label} #{}", idx + 1),
                [text_cell(label.to_owned()), count_cell(idx + 1), num_cell(exp_n), num_cell(obs_n), opt_num_cell(exp_ln), opt_num_cell(obs_ln)],
            );
            row_count += 1;
        }
    }

    (row_count > 0).then(|| tab.build())
}

pub(super) fn build_lognormal_qq_tab(qq_series: &[SharedQqSeries<'_>]) -> Option<ResultTab> {
    if qq_series.is_empty() {
        return None;
    }
    let mut tab = TabBuilder::new("lognormal-qq", "Lognormal Q-Q Quantiles", ResultTabKind::NormalQq).headers([
        "Data Set",
        "Order Index",
        "Lognormal Expected (ln)",
        "Lognormal Observed ln(Y)",
        "Lognormal Expected (original scale)",
        "Observed Y",
    ]);
    let mut row_count = 0_usize;

    for series in qq_series {
        let label = series.label;
        let Some(lognormal_pairs) = series.lognormal_pairs.as_ref() else {
            tab.push_footnote(format!("{label}: lognormal Q-Q coordinates omitted because one or more values are <= 0."));
            continue;
        };
        for (idx, &(exp_ln, obs_ln)) in lognormal_pairs.iter().enumerate() {
            let exp_orig = exp_ln.exp();
            let obs_orig = obs_ln.exp();
            tab.push_row(
                format!("{label} #{}", idx + 1),
                [
                    text_cell(label.to_owned()),
                    count_cell(idx + 1),
                    num_cell(exp_ln),
                    num_cell(obs_ln),
                    if exp_orig.is_finite() { num_cell(exp_orig) } else { ResultCell::Empty },
                    if obs_orig.is_finite() { num_cell(obs_orig) } else { ResultCell::Empty },
                ],
            );
            row_count += 1;
        }
    }

    (row_count > 0).then(|| tab.build())
}
