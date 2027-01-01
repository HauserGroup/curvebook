//! Honest methods-report narration for direct curve parameter contrasts and relative potency ratios.

use curvebook_doc::{
    CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, DataSheet, ModelComparisonQuestion, NonlinearFitSpec,
    PotencyRatioDirection, ResultSheet, ResultTab,
};

use super::super::{TextRun, format_exact_float, plain};

fn scalar_f64(res: &ResultSheet, key: &str) -> Option<f64> {
    res.scalars.iter().find(|sc| sc.key == key).map(|sc| sc.value).filter(|v| v.is_finite())
}

fn scalar_usize(res: &ResultSheet, key: &str) -> usize {
    scalar_f64(res, key).filter(|v| *v >= 0.0).map_or(0, |v| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            v.round() as usize
        }
    })
}

fn format_p_clause(res: &ResultSheet, p_val: f64) -> String {
    let formatted = res.analysis.p_value_format.format_p(p_val);
    if formatted.starts_with('<') || formatted.starts_with('>') { format!("P {formatted}") } else { format!("P = {formatted}") }
}

fn executed_potency_direction(tab: &ResultTab, fallback: PotencyRatioDirection) -> PotencyRatioDirection {
    if tab.column_headers.iter().any(|h| h.starts_with("Relative potency")) {
        PotencyRatioDirection::RelativePotencyAOverB
    } else if tab.column_headers.iter().any(|h| h.starts_with("Fold-change")) {
        PotencyRatioDirection::FoldChangeBOverA
    } else {
        fallback
    }
}

fn describe_potency_direction(dir: PotencyRatioDirection) -> &'static str {
    match dir {
        PotencyRatioDirection::RelativePotencyAOverB => {
            "relative potency (EC50_ref / EC50_test, where values > 1 indicate higher potency of the test curve)"
        }
        PotencyRatioDirection::FoldChangeBOverA => {
            "potency fold-change (EC50_test / EC50_ref, where values < 1 indicate higher potency of the test curve)"
        }
    }
}

fn describe_executed_ratio_ci(res: &ResultSheet, ci_pct: &str) -> Option<String> {
    let prof_n = scalar_usize(res, "contrast_ratio_profile_ci_count");
    let fieller_n = scalar_usize(res, "contrast_fieller_ci_count");
    let fieller_open_n = scalar_usize(res, "contrast_fieller_open_count");
    let wald_n = scalar_usize(res, "contrast_ratio_wald_ci_count");
    let omit_n = scalar_usize(res, "contrast_ratio_omitted_ci_count");
    let total = prof_n + fieller_n + wald_n + omit_n;
    if total == 0 {
        return None;
    }

    let open_note = if fieller_open_n > 0 {
        format!(
            " ({fieller_open_n} Fieller interval(s) left open/unbounded because g >= 1, indicating the reference potency estimate was not bounded away from zero)"
        )
    } else {
        String::new()
    };

    let desc = match (prof_n > 0, fieller_n > 0, wald_n > 0, omit_n > 0) {
        (true, false, false, false) => format!("{ci_pct}% profile likelihood ratio confidence intervals"),
        (false, true, false, false) => format!("{ci_pct}% Fieller exact ratio confidence intervals (Fieller 1954){open_note}"),
        (false, false, true, false) => format!("{ci_pct}% joint-covariance Wald ratio confidence intervals"),
        (false, false, false, true) => {
            format!(
                "omitted ratio confidence intervals ({omit_n} contrast(s) unidentifiable, non-positive linear potency, or under Robust regression)"
            )
        }
        _ => {
            let mut parts = Vec::new();
            if prof_n > 0 {
                parts.push(format!("{prof_n} profile likelihood"));
            }
            if fieller_n > 0 {
                parts.push(format!("{fieller_n} Fieller exact ratio"));
            }
            if wald_n > 0 {
                parts.push(format!("{wald_n} joint-covariance Wald"));
            }
            if omit_n > 0 {
                parts.push(format!("{omit_n} omitted"));
            }
            format!("{ci_pct}% ratio confidence intervals ({}){open_note}", parts.join(", "))
        }
    };
    Some(desc)
}

fn describe_parallelism_outcome(res: &ResultSheet) -> Option<String> {
    let slope_shared = scalar_f64(res, "contrast_slope_shared").is_some_and(|v| v >= 0.5);
    let par_f = scalar_f64(res, "contrast_parallelism_f_stat");
    let par_p = scalar_f64(res, "contrast_parallelism_f_p");
    let par_df_num = scalar_usize(res, "contrast_parallelism_f_df_num");
    let par_df_den = scalar_usize(res, "contrast_parallelism_f_df_den");
    let non_par_warn = scalar_usize(res, "contrast_non_parallel_count") > 0 || res.checklist.iter().any(|c| c.assumption == "Curve parallelism");
    let asym_warn =
        scalar_usize(res, "contrast_asymptote_mismatch_count") > 0 || res.checklist.iter().any(|c| c.assumption == "Curve asymptote compatibility");

    let mut sentences = Vec::new();
    if slope_shared {
        sentences.push(String::from("Parallelism was enforced by sharing HillSlope across curves via global constraint."));
    } else if let (Some(f_stat), Some(p_val)) = (par_f, par_p) {
        let f_str = format_exact_float((f_stat * 100.0).round() / 100.0);
        let p_clause = format_p_clause(res, p_val);
        sentences.push(format!(
            "Parallelism was evaluated with a joint extra sum-of-squares F-test of a common HillSlope (F({par_df_num}, {par_df_den}) = {f_str}, {p_clause})."
        ));
    }

    match (non_par_warn, asym_warn) {
        (true, true) => sentences.push(String::from(
            "Non-parallel slopes and incompatible curve asymptotes (Top/Bottom) were flagged, so relative potency compares half-maximal relative responses at different ceilings rather than a constant ratio across response levels.",
        )),
        (true, false) => sentences.push(String::from(
            "Non-parallel slopes were flagged across curves, so potency ratios depend on the response level evaluated.",
        )),
        (false, true) => sentences.push(String::from(
            "Incompatible curve asymptotes (Top/Bottom) were flagged, so relative potency compares half-maximal relative responses at different ceilings rather than a constant ratio across response levels.",
        )),
        (false, false) => {}
    }

    (!sentences.is_empty()).then(|| sentences.join(" "))
}

pub(super) fn describe_parameter_contrasts_runs(
    s: &NonlinearFitSpec,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
    manuscript: bool,
) -> Option<Vec<TextRun>> {
    let is_curve_comp = matches!(
        s.effective_comparison(),
        Some((_, ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { .. } | ModelComparisonQuestion::SingleGlobalCurveVsSeparate))
    );
    let runtime_tab = res.is_computed_readable().then(|| res.tabs.iter().find(|t| t.id == "curve_parameter_contrasts")).flatten();
    if s.parameter_contrasts.is_none() && runtime_tab.is_none() && !is_curve_comp {
        return None;
    }

    let eff_spec = s
        .parameter_contrasts
        .clone()
        .unwrap_or_else(|| CurveParameterContrastSpec { prefer_profile_ci: s.profile_likelihood_ci, ..CurveParameterContrastSpec::default() });
    let alpha = crate::clean_alpha_cutoff(res.analysis.confidence_level.alpha());
    let ci_pct = format_exact_float(res.analysis.confidence_level.percent());
    let family_text = match eff_spec.family {
        CurveContrastFamily::AllPairs => "all curve pairs".to_owned(),
        CurveContrastFamily::VsControl { control_dataset_index } => {
            let ctrl_lbl = super::super::dataset_or_curve_label(res, source_ds, control_dataset_index);
            format!("each curve versus control {ctrl_lbl}")
        }
    };
    let mult_text = match eff_spec.adjustment {
        CurveContrastAdjustment::Holm => format!("Holm-Bonferroni step-down FWER adjustment (alpha = {})", format_exact_float(alpha)),
        CurveContrastAdjustment::BenjaminiHochbergFdr => {
            format!("Benjamini-Hochberg step-up FDR adjustment (Q = {})", format_exact_float(alpha))
        }
        CurveContrastAdjustment::Unadjusted => format!("no multiplicity adjustment (per-comparison alpha = {})", format_exact_float(alpha)),
    };

    if let Some(tab) = runtime_tab {
        let m = scalar_usize(res, "contrast_family_size");
        let df = scalar_usize(res, "contrast_joint_df");
        let prof_n = scalar_usize(res, "contrast_profile_ci_count");
        let wald_n = scalar_usize(res, "contrast_wald_ci_count");
        let omit_n = scalar_usize(res, "contrast_omitted_ci_count");

        let ci_exec_desc = match (prof_n > 0, wald_n > 0, omit_n > 0) {
            (true, false, false) => format!("{ci_pct}% reparameterized profile-likelihood confidence intervals from the joint global fit"),
            (false, true, false) => {
                if eff_spec.prefer_profile_ci {
                    format!("{ci_pct}% joint-covariance Wald confidence intervals from the joint global fit (fallback from profile likelihood)")
                } else {
                    format!("{ci_pct}% joint-covariance Wald confidence intervals from the joint global fit")
                }
            }
            (true, true, false) => format!(
                "{ci_pct}% reparameterized profile-likelihood confidence intervals ({prof_n} contrast(s)) with joint-covariance Wald fallback ({wald_n} contrast(s)) from the joint global fit"
            ),
            (false, false, true) => {
                format!("omitted confidence intervals ({omit_n} contrast(s) unidentifiable, ambiguous, singular, or under Robust regression)")
            }
            _ => format!(
                "{ci_pct}% confidence intervals from the joint global fit ({prof_n} profile likelihood, {wald_n} joint-covariance Wald fallback, {omit_n} omitted)"
            ),
        };

        let mut msg = if manuscript {
            format!(
                "Direct curve parameter contrasts (Delta = theta_B - theta_A) were estimated from the joint global fit (df = {df}) across {family_text} (family size m = {m} per parameter), reporting {ci_exec_desc} with {mult_text}."
            )
        } else {
            format!(
                "Direct parameter contrasts (joint global fit, df = {df}): {family_text} (family size m = {m} per parameter); executed CI method: {ci_exec_desc}; multiplicity: {mult_text}."
            )
        };

        let tab_has_ratio_col = tab.column_headers.iter().any(|h| h.starts_with("Relative potency") || h.starts_with("Fold-change"));
        let has_potency_ratios = scalar_usize(res, "contrast_potency_ratio_count") > 0 || tab_has_ratio_col;
        if has_potency_ratios {
            let exec_dir = executed_potency_direction(tab, eff_spec.potency_ratio_direction);
            let dir_text = describe_potency_direction(exec_dir);
            if let Some(ratio_ci_text) = describe_executed_ratio_ci(res, &ci_pct) {
                msg.push_str(&format!(" Potency comparisons reported {dir_text} using {ratio_ci_text}."));
            } else {
                msg.push_str(&format!(" Potency comparisons reported {dir_text}."));
            }
        }

        if let Some(parallelism_text) = describe_parallelism_outcome(res) {
            msg.push(' ');
            msg.push_str(&parallelism_text);
        }

        return Some(vec![plain(msg)]);
    }

    if res.is_computed_readable()
        && let Some(skipped) =
            res.checklist.iter().find(|c| matches!(c.assumption.as_str(), "Parameter contrasts (excluded control)" | "Parameter contrasts"))
    {
        return Some(vec![plain(skipped.explanation.clone())]);
    }

    // Spec-based fallback only when ResultSheet is Dirty / Imported or contrasts were skipped.
    let requested_ci = if eff_spec.prefer_profile_ci {
        "reparameterized profile-likelihood CIs (with joint-covariance Wald / Fieller fallback)"
    } else {
        "joint-covariance Wald / Fieller ratio CIs"
    };
    let dir_text = describe_potency_direction(eff_spec.potency_ratio_direction);
    let msg = format!("Configured direct curve parameter contrasts across {family_text} using {requested_ci}, {dir_text}, and {mult_text}.");
    Some(vec![plain(msg)])
}
