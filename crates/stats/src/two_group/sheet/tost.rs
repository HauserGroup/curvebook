use curvebook_doc::{ChecklistStatus, EquivalenceBoundsUnit, ResultSheet, ResultTabKind};

use super::super::parametric::{TostDecision, TostResult};
use super::SheetFormatCtx;
use crate::common::{KvTabBuilder, checklist_item, push_scalar};

pub(super) fn populate_tost_sheet(res: &mut ResultSheet, header: &str, tost: &TostResult, fmt: SheetFormatCtx) {
    let SheetFormatCtx { p_fmt, .. } = fmt;
    let unit_label = match tost.bounds_unit {
        EquivalenceBoundsUnit::Raw => "Raw data units",
        EquivalenceBoundsUnit::Standardized => "Standardized (Cohen's d)",
    };
    let mut tab = KvTabBuilder::new("tost-equivalence", "TOST Equivalence Test", ResultTabKind::MainSummary, header)
        .text("TOST method", tost.method_label)
        .text("Equivalence decision", tost.decision.label())
        .p("TOST P value (max)", tost.p_tost, p_fmt, tost.alpha)
        .num("Lower bound t (t_lower)", tost.t_lower)
        .p("Lower bound P (p_lower)", tost.p_lower, p_fmt, tost.alpha)
        .num("Upper bound t (t_upper)", tost.t_upper)
        .p("Upper bound P (p_upper)", tost.p_upper, p_fmt, tost.alpha)
        .num("df", tost.df)
        .ci(format!("{:.4}% TOST CI", tost.ci_percent).replace(".0000%", "%"), tost.ci_tost.0, tost.ci_tost.1)
        .num("Lower equivalence bound (raw)", tost.raw_bounds.0)
        .num("Upper equivalence bound (raw)", tost.raw_bounds.1)
        .text("Bounds unit", unit_label);
    if let (Some(sd), Some(sd_label)) = (tost.standardizing_sd, tost.standardizing_sd_label) {
        let ci_label = format!("{:.4}% TOST CI (Cohen's d)", tost.ci_percent).replace(".0000%", "%");
        tab.push_num("Specified lower bound (d)", tost.specified_bounds.0)
            .push_num("Specified upper bound (d)", tost.specified_bounds.1)
            .push_ci(ci_label, tost.ci_tost.0 / sd, tost.ci_tost.1 / sd)
            .push_num("Standardizing SD", sd)
            .push_text("Standardizing SD basis", sd_label);
        tab.push_footnote(format!(
            "Standardized equivalence bounds [{}, {}] ({sd_label} = {:.6}, raw-unit display bounds [{:.6}, {:.6}]) were evaluated via noncentral-t tails and noncentral-t (1 - 2*alpha) confidence limits accounting for sampling variability in {sd_label} (Steiger & Fouladi 1997; Lakens 2017; Goulet-Pelletier & Cousineau 2018).",
            tost.specified_bounds.0, tost.specified_bounds.1, sd, tost.raw_bounds.0, tost.raw_bounds.1
        ));
    } else {
        tab.push_footnote(format!(
            "Two One-Sided Tests (TOST) evaluated equivalence within raw bounds [{}, {}] at one-sided alpha = {:.4} (Schuirmann 1987; Lakens 2017).",
            tost.raw_bounds.0, tost.raw_bounds.1, tost.alpha
        ));
    }
    res.tabs.push(tab.build());

    push_scalar(res, "TostPValue", None, tost.p_tost);
    push_scalar(res, "TostTLower", None, tost.t_lower);
    push_scalar(res, "TostPLower", None, tost.p_lower);
    push_scalar(res, "TostTUpper", None, tost.t_upper);
    push_scalar(res, "TostPUpper", None, tost.p_upper);
    push_scalar(res, "TostDf", None, tost.df);
    push_scalar(res, "TostCiLower", None, tost.ci_tost.0);
    push_scalar(res, "TostCiUpper", None, tost.ci_tost.1);
    push_scalar(res, "TostBoundLowerRaw", None, tost.raw_bounds.0);
    push_scalar(res, "TostBoundUpperRaw", None, tost.raw_bounds.1);

    let (status, explanation) = match tost.decision {
        TostDecision::Equivalent => (
            ChecklistStatus::Pass,
            format!(
                "Equivalent: both one-sided tests rejected non-equivalence (p_TOST < {:.4}) and the {:.1}% CI lies strictly inside [{:.4}, {:.4}].",
                tost.alpha, tost.ci_percent, tost.raw_bounds.0, tost.raw_bounds.1
            ),
        ),
        TostDecision::NotEquivalent => (
            ChecklistStatus::Info,
            format!(
                "Not equivalent: the {:.1}% TOST CI lies completely outside [{:.4}, {:.4}] (p_TOST = {:.4}).",
                tost.ci_percent, tost.raw_bounds.0, tost.raw_bounds.1, tost.p_tost
            ),
        ),
        TostDecision::Inconclusive => (
            ChecklistStatus::Warn,
            format!(
                "Inconclusive: equivalence was not established (p_TOST = {:.4}); the {:.1}% TOST CI overlaps [{:.4}, {:.4}] (two-sided NHST p = {:.4}).",
                tost.p_tost, tost.ci_percent, tost.raw_bounds.0, tost.raw_bounds.1, tost.nhst_p_two_sided
            ),
        ),
    };
    res.checklist.push(checklist_item(
        "TOST equivalence conclusion",
        status,
        Some(format!("{} (p_TOST = {:.4})", tost.decision.label(), tost.p_tost)),
        explanation,
    ));
}
