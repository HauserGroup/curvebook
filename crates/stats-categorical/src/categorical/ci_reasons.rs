//! Explicit `SP10.3` explanations for unavailable or unbounded (`∞`) contingency effect-size CIs.
//!
//! References:
//! - Baptista, J., & Pike, M. C. (1977). Exact two-sided confidence limits for the odds ratio in a
//!   2 x 2 table. *Applied Statistics*, 26(2), 214-220. `doi:10.2307/2347041`.
//! - Koopman, P. A. R. (1984). Confidence intervals for the ratio of two binomial proportions.
//!   *Biometrics*, 40(2), 513-517. `doi:10.2307/2531405`.
//! - Newcombe, R. G. (1998). Interval estimation for the difference between independent proportions:
//!   comparison of eleven methods. *Statistics in Medicine*, 17(8), 873-890.
//!   `doi:10.1002/(SICI)1097-0258(19980430)17:8<873::AID-SIM779>3.0.CO;2-I`.
//! - Altman, D. G. (1998). Confidence intervals for the number needed to treat. *BMJ*, 317(7168),
//!   1309-1312. `doi:10.1136/bmj.317.7168.1309`.

use curvebook_doc::{ChecklistStatus, ContingencySpec, ResultCell, ResultSheet};
use curvebook_stats_core::common::{TabBuilder, checklist_item, num_cell, opt_ci_cell, text_cell};

use super::types::TwoByTwoRatiosResult;

pub(super) struct TwoByTwoOrientation<'a> {
    pub(super) kept_rows: [usize; 2],
    pub(super) kept_cols: [usize; 2],
    pub(super) selected_cols: &'a [usize],
    pub(super) row0_label: &'a str,
    pub(super) row1_label: &'a str,
    pub(super) col0_label: &'a str,
}

pub(super) fn opt_ratio_cell(val: Option<f64>) -> ResultCell {
    match val {
        Some(v) if v.is_finite() => num_cell(v),
        Some(v) if v.is_infinite() && v.is_sign_positive() => ResultCell::Text(String::from("∞")),
        _ => ResultCell::Empty,
    }
}

pub(super) struct TwoByTwoCiReasons {
    pub(super) or_reason: &'static str,
    pub(super) rr_reason: &'static str,
    pub(super) rec_or_reason: &'static str,
    pub(super) rd_reason: &'static str,
    pub(super) sens_reason: &'static str,
    pub(super) spec_reason: &'static str,
    pub(super) notes: Vec<String>,
}

/// Render an effect-size CI cell preserving finite bounds and `CiBound::Open` (`∞`), or emitting an
/// explicit `SP10.3` textual reason when unavailable instead of leaving the cell silently blank.
pub(super) fn explain_ci_cell(ci: Option<(f64, f64)>, unavailable_reason: &str) -> ResultCell {
    match ci {
        Some(bounds) => opt_ci_cell(Some(bounds)),
        None => text_cell(unavailable_reason),
    }
}

/// Derive specific `SP10.3` explanations for unavailable or unbounded 2 x 2 effect-size intervals.
pub(super) fn two_by_two_ci_reasons(counts: &[Vec<u64>], r2x2: &TwoByTwoRatiosResult, cont_spec: &ContingencySpec) -> TwoByTwoCiReasons {
    let (a, b, c, d) = (counts[0][0], counts[0][1], counts[1][0], counts[1][1]);
    let zero_col = a.saturating_add(c) == 0 || b.saturating_add(d) == 0;
    let zero_row = a.saturating_add(b) == 0 || c.saturating_add(d) == 0;
    let perf_off_diag = b == 0 && c == 0 && a > 0 && d > 0;
    let perf_diag = a == 0 && d == 0 && b > 0 && c > 0;

    let or_reason = if zero_col {
        "Undefined: zero column margin"
    } else if zero_row {
        "Undefined: zero row margin"
    } else if perf_off_diag || perf_diag {
        "Undefined: perfect separation"
    } else {
        "Undefined: Baptista-Pike CI unavailable for sparse counts"
    };
    let rr_reason = if a.saturating_add(c) == 0 {
        "Undefined: zero column margin (no events)"
    } else if zero_row {
        "Undefined: zero row margin"
    } else if c == 0 && a > 0 {
        "Undefined: Koopman CI unavailable (zero cell in reference group)"
    } else {
        "Undefined: Koopman CI unavailable for sparse counts"
    };
    let rd_reason = "Undefined: Newcombe score CI unavailable";
    let sens_reason = "Undefined: zero column margin";
    let spec_reason = "Undefined: zero column margin";

    let mut notes = Vec::new();
    if cont_spec.compute_odds_and_risk_ratios {
        match r2x2.or_baptista_pike_ci {
            None => notes.push(format!("Odds ratio CI unavailable ({or_reason}).")),
            Some((_, hi)) if hi.is_infinite() => notes.push(if perf_off_diag {
                String::from("Odds ratio upper CI bound is ∞ (perfect separation: zero off-diagonal cells).")
            } else {
                String::from("Odds ratio upper CI bound is ∞ (zero cell).")
            }),
            Some((lo, _)) if lo == 0.0 && r2x2.odds_ratio == Some(0.0) => notes.push(if perf_diag {
                String::from("Odds ratio lower CI bound is 0 (perfect separation: zero diagonal cells).")
            } else {
                String::from("Odds ratio lower CI bound is 0 (zero cell).")
            }),
            Some(_) => {}
        }
        match r2x2.rr_koopman_ci {
            None => notes.push(format!("Relative risk CI unavailable ({rr_reason}).")),
            Some((_, hi)) if hi.is_infinite() => {
                notes.push(String::from("Relative risk upper CI bound is ∞ (zero cell in reference group)."));
            }
            Some(_) => {}
        }
        if r2x2.rd_newcombe_ci.is_none() {
            notes.push(format!("Risk difference CI unavailable ({rd_reason})."));
        }
    }
    if cont_spec.compute_sensitivity_specificity {
        if r2x2.sensitivity_wilson_ci.is_none() {
            notes.push(format!("Sensitivity CI unavailable ({sens_reason})."));
        }
        if r2x2.specificity_wilson_ci.is_none() {
            notes.push(format!("Specificity CI unavailable ({spec_reason})."));
        }
    }

    TwoByTwoCiReasons { or_reason, rr_reason, rec_or_reason: or_reason, rd_reason, sens_reason, spec_reason, notes }
}

/// Push any unavailable/unbounded CI notes onto `tab` and record a single summary checklist item.
pub(super) fn append_ci_notes(tab: &mut TabBuilder, out: &mut ResultSheet, notes: &[String]) {
    if notes.is_empty() {
        return;
    }
    for note in notes {
        tab.push_footnote(note.clone());
    }
    out.checklist.push(checklist_item(
        "Unavailable or unbounded effect-size intervals",
        ChecklistStatus::Info,
        Some(format!("{} note(s)", notes.len())),
        notes.join(" "),
    ));
}
