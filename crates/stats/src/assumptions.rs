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
pub(crate) const UNCHECKABLE_ASSUMPTIONS_TITLE: &str = "Uncheckable assumptions";

/// Canonical `ChecklistItem.assumption` title for the shared small-sample (`n <= 5`) note (`SP7.5`).
pub(crate) const SMALL_SAMPLE_NOTE_TITLE: &str = "Small-sample note (n <= 5)";

/// Inclusive group-size threshold at or below which the shared small-sample note is emitted (`SP7.5`).
pub(crate) const SMALL_SAMPLE_THRESHOLD: usize = 5;

/// Follow-up summary attached to [`UNCHECKABLE_ASSUMPTIONS_TITLE`] for time-to-event analyses
/// (`SP8.3`; Pocock, Clayton, & Altman 2002).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SurvivalFollowupSummary {
    /// Total subjects at risk at baseline (`t = 0` or earliest follow-up time).
    pub(crate) n_at_risk_start: usize,
    /// Median observed follow-up time across analyzed subjects, if defined and finite.
    pub(crate) median_followup: Option<f64>,
    /// Maximum observed follow-up time across analyzed subjects, if finite.
    pub(crate) max_followup: Option<f64>,
}

impl SurvivalFollowupSummary {
    /// Summarize observed follow-up times (finite values) and baseline count at risk.
    #[must_use]
    pub(crate) fn from_times(times: &[f64]) -> Self {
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
pub(crate) fn append_uncheckable_assumptions(checklist: &mut Vec<ChecklistItem>, survival_followup: Option<SurvivalFollowupSummary>) {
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
pub(crate) fn append_small_sample_note(checklist: &mut Vec<ChecklistItem>, group_ns: &[usize], unit_label: &str) {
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
pub(crate) fn append_survival_assumptions_and_small_n(
    checklist: &mut Vec<ChecklistItem>,
    group_ns: &[usize],
    unit_label: &str,
    followup_times: &[f64],
) {
    append_small_sample_note(checklist, group_ns, unit_label);
    append_uncheckable_assumptions(checklist, Some(SurvivalFollowupSummary::from_times(followup_times)));
}
