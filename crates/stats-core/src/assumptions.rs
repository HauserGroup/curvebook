//! Shared `ResultSheet` checklist helpers for uncheckable study-design assumptions (`SP8.3`) and
//! the unified small-sample precision note (`SP7.5`), intended for the `Assumptions` details
//! drawer and methods report only (never a result-sheet banner, per `SP10.1`).
//!
//! # References
//!
//! - Lazic, S. E., Clarke-Williams, C. J., & Munafò, M. R. (2018). What exactly is 'N' in cell
//!   culture and animal experiments? *PLoS Biology* 16(4):e2005282. doi:10.1371/journal.pbio.2005282
//! - Pocock, S. J., Clayton, T. C., & Altman, D. G. (2002). Survival plots of time-to-event
//!   outcomes in clinical trials: good practice and pitfalls. *The Lancet* 359(9318):1686–1689.
//!   doi:10.1016/S0140-6736(02)08594-X
//! - Gelman, A., & Carlin, J. (2014). Beyond power calculations: Assessing Type S (sign) and
//!   Type M (magnitude) errors. *Perspectives on Psychological Science* 9(6):641–651.
//!   doi:10.1177/1745691614551642
//! - Mendeş, M., & Akkartal, E. (2010). Comparison of ANOVA F and Welch tests with their
//!   respective permutation versions in terms of Type I error rates and test power. *Kafkas
//!   Üniversitesi Veteriner Fakültesi Dergisi* 16(5):711–717.
//! - Krzywinski, M., & Altman, N. (2013). Power and sample size. *Nature Methods* 10(12):1139–1140.
//!   doi:10.1038/nmeth.2738

use curvebook_doc::{ChecklistItem, ChecklistStatus};

use crate::common::checklist_item;

/// Canonical `ChecklistItem.assumption` title for uncheckable study-design assumptions (`SP8.3`).
pub const UNCHECKABLE_ASSUMPTIONS_TITLE: &str = "Uncheckable assumptions";

/// Canonical `ChecklistItem.assumption` title for the shared small-sample (`n <= 5`) note (`SP7.5`).
pub const SMALL_SAMPLE_NOTE_TITLE: &str = "Small-sample note (n <= 5)";

/// Canonical `ChecklistItem.assumption` title for the zero-variance group detector (`#2.1`, `SPA18`, `SP10.3`).
pub const ZERO_VARIANCE_GROUP_TITLE: &str = "Zero-variance group";

/// Inclusive group-size threshold at or below which the shared small-sample note is emitted (`SP7.5`).
pub const SMALL_SAMPLE_THRESHOLD: usize = 5;

/// Return `Some(constant)` when `values` has `n >= 2` finite observations that are all identical
/// (or lie within 4 ULPs of a constant value, avoiding floating-point dust around non-dyadic
/// constants such as `0.1`; `pitfalls.md` #19).
#[must_use]
pub fn constant_sample_value(values: &[f64]) -> Option<f64> {
    if values.len() < 2 {
        return None;
    }
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for &v in values {
        if !v.is_finite() {
            return None;
        }
        if v < min_v {
            min_v = v;
        }
        if v > max_v {
            max_v = v;
        }
    }
    if min_v == max_v {
        return Some(curvebook_math::normalize_zero(min_v));
    }
    let span = max_v - min_v;
    let scale = min_v.abs().max(max_v.abs());
    if span.is_finite() && scale > 0.0 && span <= 4.0 * f64::EPSILON * scale {
        return Some(curvebook_math::normalize_zero(0.5 * (min_v + max_v)));
    }
    None
}

/// Detect analyzed groups with `n >= 2` whose active values are all identical (up to ULP dust).
#[must_use]
pub fn detect_zero_variance_slices<'a, I>(groups: I) -> Vec<(String, usize, f64)>
where
    I: IntoIterator<Item = (&'a str, &'a [f64])>,
{
    let mut out = Vec::new();
    for (label, vals) in groups {
        if let Some(constant) = constant_sample_value(vals) {
            out.push((label.to_owned(), vals.len(), constant));
        }
    }
    out
}

/// Detect pre-summarized groups with `n >= 2` and `sd == 0.0`.
#[must_use]
pub fn detect_zero_variance_summaries<'a, I>(groups: I) -> Vec<(String, usize, f64)>
where
    I: IntoIterator<Item = (&'a str, f64, f64, f64)>,
{
    let mut out = Vec::new();
    for (label, n, mean, sd) in groups {
        if n.is_finite() && n >= 2.0 && mean.is_finite() && sd == 0.0 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let n_usize = n.round().max(2.0) as usize;
            out.push((label.to_owned(), n_usize, curvebook_math::normalize_zero(mean)));
        }
    }
    out
}

fn format_constant_value_tag(val: f64) -> (String, bool) {
    if (val - 1.0).abs() <= 4.0 * f64::EPSILON {
        (String::from("1"), true)
    } else if (val - 100.0).abs() <= 4.0 * f64::EPSILON * 100.0 {
        (String::from("100"), true)
    } else {
        (curvebook_math::format_adaptive_scalar(val, 4), false)
    }
}

/// Append a concise, factual, non-blocking [`ChecklistStatus::Warn`] item when one or more
/// analyzed groups/cells with `n >= 2` have identical active values (`#2.1`, `SPA18`, `SP10.3`).
///
/// Notes constant `1` or `100` values without ever offering one-sample tests against `1` or `100`.
pub fn append_zero_variance_groups_warning(checklist: &mut Vec<ChecklistItem>, zero_var_groups: &[(String, usize, f64)]) {
    if zero_var_groups.is_empty() || checklist.iter().any(|c| c.assumption == ZERO_VARIANCE_GROUP_TITLE) {
        return;
    }
    let mut has_one_or_hundred = false;
    let mut metric_parts = Vec::new();
    let mut name_parts = Vec::new();
    for (idx, (label, n, val)) in zero_var_groups.iter().enumerate() {
        let (val_str, is_norm_const) = format_constant_value_tag(*val);
        if is_norm_const {
            has_one_or_hundred = true;
        }
        if idx < 3 {
            metric_parts.push(format!("{label} (n = {n}, all = {val_str})"));
            name_parts.push(format!("\"{label}\""));
        }
    }
    if zero_var_groups.len() > 3 {
        let rem = zero_var_groups.len() - 3;
        metric_parts.push(format!("and {rem} more"));
        name_parts.push(format!("and {rem} more"));
    }
    let metric = metric_parts.join("; ");
    let explanation = match (zero_var_groups, has_one_or_hundred) {
        ([(label, n, val)], true) => {
            let (val_str, _) = format_constant_value_tag(*val);
            format!(
                "Group \"{label}\" has {n} identical observations equal to {val_str} (zero within-group variance). Constant 1 or 100 values commonly reflect control normalisation, which removes control variation from the comparison; analysing the unnormalised raw data (paired, blocked, or ratio analysis) preserves that variation."
            )
        }
        ([(label, n, val)], false) => {
            let (val_str, _) = format_constant_value_tag(*val);
            format!(
                "Group \"{label}\" has {n} identical observations equal to {val_str} (zero within-group variance), which affects variance estimates and standard errors."
            )
        }
        (_, true) => {
            format!(
                "Groups {} have identical observations within each group (zero within-group variance), including constant 1 or 100 values. Constant 1 or 100 values commonly reflect control normalisation, which removes control variation from the comparison; analysing the unnormalised raw data (paired, blocked, or ratio analysis) preserves that variation.",
                name_parts.join(", ")
            )
        }
        (_, false) => {
            format!(
                "Groups {} have identical observations within each group (zero within-group variance), which affects variance estimates and standard errors.",
                name_parts.join(", ")
            )
        }
    };
    checklist.push(checklist_item(ZERO_VARIANCE_GROUP_TITLE, ChecklistStatus::Warn, Some(metric), explanation));
}

/// Follow-up summary attached to [`UNCHECKABLE_ASSUMPTIONS_TITLE`] for time-to-event analyses
/// (`SP8.3`; Pocock, Clayton, & Altman 2002).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurvivalFollowupSummary {
    /// Total subjects at risk at baseline (`t = 0` or earliest follow-up time).
    pub n_at_risk_start: usize,
    /// Median observed follow-up time across analyzed subjects, if defined and finite.
    pub median_followup: Option<f64>,
    /// Maximum observed follow-up time across analyzed subjects, if finite.
    pub max_followup: Option<f64>,
}

impl SurvivalFollowupSummary {
    /// Summarize observed follow-up times (finite values) and baseline count at risk.
    #[must_use]
    pub fn from_times(times: &[f64]) -> Self {
        let sorted = crate::common::sorted_finite(times);
        let n_at_risk_start = sorted.len();
        let median_followup = crate::common::quantile_sorted(&sorted, 0.5);
        let max_followup = sorted.last().copied();
        Self { n_at_risk_start, median_followup, max_followup }
    }
}

/// Append the `Uncheckable assumptions` `ChecklistStatus::Info` item to `checklist` if not already
/// present (`SP8.3`; Lazic et al. 2018; Pocock et al. 2002).
///
/// Always uses `ChecklistStatus::Info` so the UI displays it in the `Assumptions` details drawer
/// and methods report without raising a result-sheet banner (`SP10.1`).
pub fn append_uncheckable_assumptions(checklist: &mut Vec<ChecklistItem>, survival_followup: Option<SurvivalFollowupSummary>) {
    if checklist.iter().any(|c| c.assumption == UNCHECKABLE_ASSUMPTIONS_TITLE) {
        return;
    }
    let (metric, explanation) = match survival_followup {
        Some(sf) => {
            let followup_metric = match (sf.median_followup.filter(|v| v.is_finite()), sf.max_followup.filter(|v| v.is_finite())) {
                (Some(med), Some(max_t)) => {
                    Some(format!("median follow-up = {med:.4}, max = {max_t:.4}, N at risk (start) = {}", sf.n_at_risk_start))
                }
                (Some(med), None) => Some(format!("median follow-up = {med:.4}, N at risk (start) = {}", sf.n_at_risk_start)),
                (None, Some(max_t)) => Some(format!("max follow-up = {max_t:.4}, N at risk (start) = {}", sf.n_at_risk_start)),
                (None, None) => Some(format!("N at risk (start) = {}", sf.n_at_risk_start)),
            };
            (
                followup_metric,
                "Data alone cannot verify independence of experimental units, representative sampling, or that the replicate level matches the unit of assignment. For time-to-event inference, non-informative censoring (censoring independent of future event risk) also cannot be verified from observed data; interpret estimates alongside follow-up extent and the number at risk over time.",
            )
        }
        None => (
            None,
            "Data alone cannot verify independence of experimental units, representative sampling, or that the replicate level matches the unit of assignment.",
        ),
    };
    checklist.push(checklist_item(UNCHECKABLE_ASSUMPTIONS_TITLE, ChecklistStatus::Info, metric, explanation));
}

/// Append the shared `n <= 5` small-sample precision note (`ChecklistStatus::Info`) when any
/// independent group count in `group_ns` is at most [`SMALL_SAMPLE_THRESHOLD`] (`SP7.5`;
/// Gelman & Carlin 2014; Mendeş & Akkartal 2010; Krzywinski & Altman 2013).
///
/// Emits at most one item per checklist and always uses `ChecklistStatus::Info` so it stays in the
/// `Assumptions` details drawer and methods report rather than raising a result-sheet banner
/// (`SP10.1`).
pub fn append_small_sample_note(checklist: &mut Vec<ChecklistItem>, group_ns: &[usize], unit_label: &str) {
    let Some(min_n) = group_ns.iter().copied().filter(|&n| n > 0).min() else {
        return;
    };
    if min_n > SMALL_SAMPLE_THRESHOLD || checklist.iter().any(|c| c.assumption == SMALL_SAMPLE_NOTE_TITLE) {
        return;
    }
    let metric = if unit_label.is_empty() { format!("min n = {min_n}") } else { format!("min n = {min_n} ({unit_label})") };
    checklist.push(checklist_item(
        SMALL_SAMPLE_NOTE_TITLE,
        ChecklistStatus::Info,
        Some(metric),
        "At n <= 5, variance and uncertainty are imprecisely estimated, strong skew or extreme values can make approximate P values (including Welch's) unreliable, and statistically significant small-sample estimates tend to overstate true effects.",
    ));
}

/// Append both [`SMALL_SAMPLE_NOTE_TITLE`] (when any group has `n <= 5`) and survival
/// [`UNCHECKABLE_ASSUMPTIONS_TITLE`] (including follow-up extent and non-informative censoring).
pub fn append_survival_assumptions_and_small_n(checklist: &mut Vec<ChecklistItem>, group_ns: &[usize], unit_label: &str, followup_times: &[f64]) {
    append_small_sample_note(checklist, group_ns, unit_label);
    append_uncheckable_assumptions(checklist, Some(SurvivalFollowupSummary::from_times(followup_times)));
}
