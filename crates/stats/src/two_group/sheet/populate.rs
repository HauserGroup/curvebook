use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    BootstrapCiSpec, ChecklistItem, ChecklistStatus, PairedTrimmedEstimand, PairwiseComparisonRecord, ResultCell, ResultSheet, ResultTabKind,
};
use curvebook_math::ConfidenceLevel;

use super::super::parametric::{PairedTResult, UnpairedTResult};
use super::super::shift_function::ShiftFunctionResult;
use super::super::yuen::{PairedYuenResult, UnpairedYuenResult};
use super::{BootstrapRunCtx, GroupPairMeta, SheetFormatCtx};
use crate::CancellableStatsError;
use crate::bootstrap::{bootstrap_yuen_paired_studentized_t_cancellable, bootstrap_yuen_unpaired_studentized_t_cancellable};
use crate::column::{OneSampleTResult, shapiro_wilk};
use crate::common::{
    KvTabBuilder, TabBuilder, append_small_sample_note, checklist_item, count_cell, num_cell, opt_ci_cell, opt_num_cell, p_cell_at_alpha, push_scalar,
};
use crate::lognormal::OneSampleRatioTResult;

pub(super) fn populate_unpaired_t_sheet(
    res: &mut ResultSheet,
    pair: GroupPairMeta<'_>,
    out: &UnpairedTResult,
    include_es: bool,
    fmt: SheetFormatCtx,
) {
    populate_unpaired_t_sheet_impl(res, pair, out, include_es, fmt, true);
}

fn unpaired_t_alt_label(alternative: AlternativeHypothesis, is_lognormal: bool) -> &'static str {
    match (alternative, is_lognormal) {
        (AlternativeHypothesis::TwoSided, false) => "Two-sided (H1: mean(A) != mean(B))",
        (AlternativeHypothesis::Greater, false) => "One-sided: Greater (H1: A > B, mean(A) - mean(B) > 0)",
        (AlternativeHypothesis::Less, false) => "One-sided: Less (H1: A < B, mean(A) - mean(B) < 0)",
        (AlternativeHypothesis::TwoSided, true) => "Two-sided (H1: GM(A) != GM(B))",
        (AlternativeHypothesis::Greater, true) => "One-sided: Greater (H1: GM(A) > GM(B), ln A - ln B > 0)",
        (AlternativeHypothesis::Less, true) => "One-sided: Less (H1: GM(A) < GM(B), ln A - ln B < 0)",
    }
}

fn paired_t_alt_label(alternative: AlternativeHypothesis, is_ratio: bool) -> &'static str {
    match (alternative, is_ratio) {
        (AlternativeHypothesis::TwoSided, false) => "Two-sided (H1: mean(A - B) != 0)",
        (AlternativeHypothesis::Greater, false) => "One-sided: Greater (H1: mean(A - B) > 0)",
        (AlternativeHypothesis::Less, false) => "One-sided: Less (H1: mean(A - B) < 0)",
        (AlternativeHypothesis::TwoSided, true) => "Two-sided (H1: GMR(A / B) != 1)",
        (AlternativeHypothesis::Greater, true) => "One-sided: Greater (H1: GMR(A / B) > 1, ln(A / B) > 0)",
        (AlternativeHypothesis::Less, true) => "One-sided: Less (H1: GMR(A / B) < 1, ln(A / B) < 0)",
    }
}

pub(super) fn format_multiple_row_skipped_summary(domain: &[String], zero_var: &[String], insufficient: &[String]) -> Option<String> {
    let mut parts = Vec::new();
    if !domain.is_empty() {
        parts.push(format!("nonpositive lognormal value ({}): {}", domain.len(), domain.join(", ")));
    }
    if !zero_var.is_empty() {
        parts.push(format!("zero variance ({}): {}", zero_var.len(), zero_var.join(", ")));
    }
    if !insufficient.is_empty() {
        parts.push(format!("insufficient observations ({}): {}", insufficient.len(), insufficient.join(", ")));
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

fn ci_prefix(pct: f64, alternative: AlternativeHypothesis) -> String {
    if alternative == AlternativeHypothesis::TwoSided { format!("{pct}%") } else { format!("One-sided {pct}%") }
}

fn alternative_footnote(alt_label: &str, null_ref: &str) -> String {
    format!(
        "Evaluated for the pre-specified directional alternative: {alt_label}. The reported one-sided confidence interval excludes {null_ref} iff P < alpha."
    )
}

fn one_sample_t_alt_label(alternative: AlternativeHypothesis, is_ratio: bool) -> &'static str {
    match (alternative, is_ratio) {
        (AlternativeHypothesis::TwoSided, false) => "Two-sided (H1: mean != mu0)",
        (AlternativeHypothesis::Greater, false) => "One-sided: Greater (H1: mean > mu0)",
        (AlternativeHypothesis::Less, false) => "One-sided: Less (H1: mean < mu0)",
        (AlternativeHypothesis::TwoSided, true) => "Two-sided (H1: GM != hypothetical)",
        (AlternativeHypothesis::Greater, true) => "One-sided: Greater (H1: GM > hypothetical)",
        (AlternativeHypothesis::Less, true) => "One-sided: Less (H1: GM < hypothetical)",
    }
}

pub(super) fn populate_unpaired_t_sheet_impl(
    res: &mut ResultSheet,
    pair: GroupPairMeta<'_>,
    out: &UnpairedTResult,
    include_es: bool,
    fmt: SheetFormatCtx,
    has_raw_replicates: bool,
) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let is_lognormal = out.geometric_mean_ratio.is_some();
    let alpha = conf.alpha();
    let pct = conf.percent();
    let suffix = if is_lognormal { " (ln scale)" } else { "" };
    let alt_label = unpaired_t_alt_label(out.alternative, is_lognormal);
    let ci_lbl = ci_prefix(pct, out.alternative);
    let mut tab = KvTabBuilder::new("two-group", out.method_label, ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"));
    if let Some(gmr) = out.geometric_mean_ratio {
        tab.push_num("Geometric mean ratio (A / B)", gmr).push_opt_ci(format!("{ci_lbl} CI of geometric ratio"), out.geometric_mean_ratio_ci);
    }
    tab.push_num(if is_lognormal { "Difference of ln means (ln A - ln B)" } else { "Difference between means (A - B)" }, out.difference)
        .push_num(if is_lognormal { "SE of ln difference" } else { "SE of difference" }, out.se_difference)
        .push_ci(if is_lognormal { format!("{ci_lbl} CI of ln difference") } else { format!("{ci_lbl} CI of difference") }, out.ci.0, out.ci.1)
        .push_num(if is_lognormal { format!("Mean of ln({lbl_a})") } else { format!("Mean ({lbl_a})") }, out.mean_a)
        .push_num(if is_lognormal { format!("Mean of ln({lbl_b})") } else { format!("Mean ({lbl_b})") }, out.mean_b);
    if include_es {
        let std_grp = if is_lognormal { format!("ln({lbl_a})") } else { lbl_a.to_owned() };
        tab.push_num(format!("Hedges' g_s (pooled SD){suffix}"), out.effect_sizes.hedges_g)
            .push_opt_ci(format!("{pct}% CI of Hedges' g_s (pooled SD){suffix}"), out.effect_sizes.hedges_g_ci)
            .push_num(format!("Cohen's d_s (pooled SD){suffix}"), out.effect_sizes.cohens_d)
            .push_opt_ci(format!("{pct}% CI of Cohen's d_s (pooled SD){suffix}"), out.effect_sizes.cohens_d_ci)
            .push_opt_num(format!("Glass's Delta (group A SD){suffix}"), out.effect_sizes.glass_delta)
            .push_opt_ci(format!("{pct}% CI of Glass's Delta (group A SD){suffix}"), out.effect_sizes.glass_delta_ci)
            .push_text("Glass's Delta standardizing group", std_grp)
            .push_num(format!("R squared (descriptive){suffix}"), out.effect_sizes.r_squared);
    }
    let f_label = if is_lognormal { "F-test to compare ln variances (F)" } else { "F-test to compare variances (F)" };
    tab.push_num("t statistic", out.t_statistic)
        .push_num("df", out.df)
        .push_p("P value", out.p_value, p_fmt, alpha)
        .push_text("Hypothesis alternative", alt_label);
    if out.f_test.f_statistic.is_finite() && out.f_test.p_value.is_finite() {
        tab.push_num(f_label, out.f_test.f_statistic).push_p(format!("F-test P value{suffix}"), out.f_test.p_value, p_fmt, alpha);
    } else {
        tab.push_cell(f_label, ResultCell::Empty)
            .push_cell(format!("F-test P value{suffix}"), ResultCell::Empty)
            .push_footnote(
                "Variance F-test is not computable because at least one group has zero variance; refer to Levene's median test in the assumptions checklist.",
            );
    }
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(alternative_footnote(alt_label, if is_lognormal { "0 (and geometric ratio 1)" } else { "0" }));
    }
    if is_lognormal {
        let note = if out.method_label == "Lognormal Welch's t test" {
            "Lognormal Welch t-test evaluates Welch-Satterthwaite t on ln(Y) without assuming equal log-scale variances; log-scale means, differences, CIs, and effect sizes are reported alongside the back-transformed geometric mean ratio."
        } else {
            "Lognormal unpaired t-test evaluates Student's t on ln(Y); log-scale means, differences, CIs, and effect sizes are on the natural-log scale alongside the back-transformed geometric mean ratio."
        };
        tab.push_footnote(note);
    }
    if include_es {
        if out.effect_sizes.glass_delta.is_none() {
            let msg = format!(
                "Glass's Delta standardizes by group \"{lbl_a}\" SD and is unavailable because \"{lbl_a}\" has zero SD (group \"{lbl_b}\" SD is not substituted)."
            );
            tab.push_footnote(msg.clone());
            res.checklist.push(checklist_item("Glass's Delta standardizing SD", ChecklistStatus::Info, Some(format!("SD({lbl_a}) = 0")), msg));
        } else {
            tab.push_footnote(format!("Glass's Delta standardizes by group \"{lbl_a}\" SD."));
        }
    }
    res.tabs.push(tab.build());
    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "t", None, out.t_statistic);
    push_scalar(res, "CohensD", None, out.effect_sizes.cohens_d);
    push_scalar(res, "HedgesG", None, out.effect_sizes.hedges_g);
    if let Some(gmr) = out.geometric_mean_ratio {
        push_scalar(res, "GeometricMeanRatio", None, gmr);
    }
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: idx_a,
        group_b: idx_b,
        label_a: lbl_a.to_owned(),
        label_b: lbl_b.to_owned(),
        estimate_diff: Some(out.difference),
        raw_p_or_q: out.p_value,
        is_fdr_q: false,
        significant: out.p_value <= alpha,
    });
    append_unpaired_checklist(&mut res.checklist, out, alpha, has_raw_replicates);
}

fn append_unpaired_checklist(checklist: &mut Vec<ChecklistItem>, out: &UnpairedTResult, alpha: f64, has_raw_replicates: bool) {
    append_small_sample_note(checklist, &[out.n_a, out.n_b], "per group");
    let assumes_equal_var = !matches!(out.method_label, "Welch's t test" | "Lognormal Welch's t test");
    let levene_opt = if has_raw_replicates { out.levene_median.as_ref() } else { None };
    let f_valid = out.f_test.f_statistic.is_finite() && out.f_test.p_value.is_finite();
    let f_rejects = f_valid && out.f_test.p_value <= alpha;
    let chosen = match levene_opt {
        Some(levene) if levene.f_statistic.is_finite() && (!assumes_equal_var || !f_rejects) => {
            Some(("Levene (median) test", levene.f_statistic, levene.p_value))
        }
        _ if f_valid => Some(("Variance F-test", out.f_test.f_statistic, out.f_test.p_value)),
        _ => None,
    };
    if let Some((diagnostic, statistic, p_value)) = chosen {
        let (status, explanation) = match (p_value <= alpha, assumes_equal_var) {
            (true, true) => (
                ChecklistStatus::Warn,
                format!(
                    "{diagnostic} suggests unequal group variances. The reported pooled-variance P value and confidence interval rely on equal variances."
                ),
            ),
            (true, false) => {
                (ChecklistStatus::Info, format!("{diagnostic} suggests unequal group variances. The Welch calculation allows unequal variances."))
            }
            (false, _) => (
                ChecklistStatus::Info,
                format!("No violation detected by the {diagnostic} at the chosen alpha. Small samples can give this check low power."),
            ),
        };
        let p_clause = curvebook_stats_core::common::format_checklist_p_clause("p", p_value);
        checklist.push(checklist_item(
            "Variance homogeneity check",
            status,
            Some(format!("{diagnostic}: F = {}, {p_clause}", curvebook_math::format_adaptive_scalar(statistic, 4))),
            explanation,
        ));
    } else {
        checklist.push(checklist_item(
            "Variance homogeneity check",
            ChecklistStatus::Info,
            Some(String::from("Variance F-test: not computable (zero-variance group)")),
            "Variance F-test is not computable because at least one group has zero variance.",
        ));
    }
    if !has_raw_replicates {
        checklist.push(checklist_item(
            "Pre-summarized input mode",
            ChecklistStatus::Info,
            None,
            "Moments were reconstructed from entered Mean, Spread, and N; normality and Levene median tests require raw replicates.",
        ));
    }
}

pub(super) fn append_unpaired_normality_checklist(
    checklist: &mut Vec<ChecklistItem>,
    vals_a: &[f64],
    vals_b: &[f64],
    is_lognormal: bool,
    is_welch: bool,
    alpha: f64,
) {
    let prep =
        |slice: &[f64]| -> Vec<f64> { if is_lognormal { slice.iter().copied().filter(|&x| x > 0.0).map(f64::ln).collect() } else { slice.to_vec() } };
    let a = prep(vals_a);
    let b = prep(vals_b);
    let sw_a = shapiro_wilk(&a, alpha).ok();
    let sw_b = shapiro_wilk(&b, alpha).ok();
    if let Some(worst) = [sw_a.as_ref(), sw_b.as_ref()].into_iter().flatten().min_by(|x, y| x.p_value.total_cmp(&y.p_value)) {
        let violated = !worst.passed;
        let p_clause = curvebook_stats_core::common::format_checklist_p_clause("p", worst.p_value);
        checklist.push(checklist_item(
            if is_lognormal { "Lognormality of group values" } else { "Normality of group values" },
            if violated { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            Some(format!("min Shapiro-Wilk W = {:.4}, {p_clause}", worst.statistic)),
            if violated {
                "Shapiro-Wilk test suggests at least one group departs from Gaussian normality; inspect group distributions and Normal Q-Q plots."
            } else {
                "No violation detected by Shapiro-Wilk among the groups tested. Small samples can give this check low power."
            },
        ));
    }
    let mres = match (is_welch, is_lognormal) {
        (true, true) => curvebook_stats_core::residuals::welch_group_standardized_residuals(&[vals_a, vals_b], true, "Lognormal Welch t-test"),
        (true, false) => {
            curvebook_stats_core::residuals::welch_group_standardized_residuals(&[vals_a, vals_b], false, "Welch unequal-variance t-test")
        }
        (false, true) => curvebook_stats_core::residuals::pooled_group_residuals(&[vals_a, vals_b], true, "Lognormal unpaired t-test"),
        (false, false) => curvebook_stats_core::residuals::pooled_group_residuals(&[vals_a, vals_b], false, "Unpaired Student's t-test"),
    };
    checklist.push(curvebook_stats_core::residuals::build_residual_normality_checklist(&mres, alpha));
}

pub(super) fn append_paired_normality_checklist(checklist: &mut Vec<ChecklistItem>, vals_a: &[f64], vals_b: &[f64], is_ratio: bool, alpha: f64) {
    let diffs: Vec<f64> = vals_a
        .iter()
        .zip(vals_b.iter())
        .filter_map(|(&a, &b)| if is_ratio { (a > 0.0 && b > 0.0).then(|| (a / b).ln()) } else { Some(a - b) })
        .collect();
    append_small_sample_note(checklist, &[diffs.len()], "pairs");
    if diffs.len() >= 3
        && let Ok(sw) = shapiro_wilk(&diffs, alpha)
    {
        let violated = !sw.passed;
        let p_clause = curvebook_stats_core::common::format_checklist_p_clause("p", sw.p_value);
        checklist.push(checklist_item(
            "Normality of paired differences",
            if violated { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            Some(format!("Shapiro-Wilk W = {:.4}, {p_clause}", sw.statistic)),
            if violated {
                "Shapiro-Wilk test suggests paired differences depart from Gaussian normality; inspect the distribution of differences and a Normal Q-Q plot."
            } else {
                "No violation detected by Shapiro-Wilk for the paired differences. Small samples can give this check low power."
            },
        ));
    }
    let mres = curvebook_stats_core::residuals::paired_difference_residuals(
        &diffs,
        is_ratio,
        if is_ratio { "Ratio paired t-test" } else { "Paired t-test" },
    );
    checklist.push(curvebook_stats_core::residuals::build_residual_normality_checklist(&mres, alpha));
}

pub(super) fn populate_paired_t_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &PairedTResult, include_es: bool, fmt: SheetFormatCtx) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alpha = conf.alpha();
    let pct = conf.percent();
    let is_ratio = out.geometric_mean_ratio.is_some();
    let alt_label = paired_t_alt_label(out.alternative, is_ratio);
    let ci_lbl = ci_prefix(pct, out.alternative);
    let mut tab = KvTabBuilder::new("paired-t", out.method_label, ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"));
    if let Some(gmr) = out.geometric_mean_ratio {
        tab.push_num("Geometric mean of ratios (A / B)", gmr).push_opt_ci(format!("{ci_lbl} CI of ratio"), out.geometric_mean_ratio_ci);
    }
    let (mean_diff_lbl, ci_diff_lbl, sd_diff_lbl, pair_r_lbl) = if is_ratio {
        ("Mean of log ratios (ln(A / B))", format!("{ci_lbl} CI of log ratio"), "SD of log ratios", "Pairing correlation (r, ln scale)")
    } else {
        ("Mean of differences (A - B)", format!("{ci_lbl} CI of difference"), "SD of differences", "Pairing correlation (r)")
    };
    tab.push_num(mean_diff_lbl, out.mean_of_differences)
        .push_ci(ci_diff_lbl, out.ci.0, out.ci.1)
        .push_num(sd_diff_lbl, out.sd_of_differences)
        .push_count("Number of pairs", out.n_pairs);
    if include_es {
        let suffix = if is_ratio { " (ln scale)" } else { "" };
        tab.push_opt_num(format!("Hedges' g_z (SD of differences){suffix}"), out.hedges_gz)
            .push_opt_ci(format!("{pct}% CI of Hedges' g_z (SD of differences){suffix}"), out.hedges_gz_ci)
            .push_num(format!("Cohen's d_z (SD of differences){suffix}"), out.cohens_dz)
            .push_opt_ci(format!("{pct}% CI of Cohen's d_z (SD of differences){suffix}"), out.cohens_dz_ci);
    }
    tab.push_num("t statistic", out.t_statistic)
        .push_num("df", out.df)
        .push_p("P value", out.p_value, p_fmt, alpha)
        .push_text("Hypothesis alternative", alt_label)
        .push_opt_num(pair_r_lbl, out.pairing_r)
        .push_cell("Pairing effectiveness P", out.pairing_p.map_or(ResultCell::Empty, |p| p_cell_at_alpha(p, p_fmt, alpha)));
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(alternative_footnote(alt_label, if is_ratio { "0 (and ratio 1)" } else { "0" }));
    }
    res.tabs.push(tab.build());
    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "t", None, out.t_statistic);
    push_scalar(res, "CohensDz", None, out.cohens_dz);
    if let Some(gz) = out.hedges_gz {
        push_scalar(res, "HedgesGz", None, gz);
    }
    if let Some(gmr) = out.geometric_mean_ratio {
        push_scalar(res, "GeometricMeanRatio", None, gmr);
    }
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: idx_a,
        group_b: idx_b,
        label_a: lbl_a.to_owned(),
        label_b: lbl_b.to_owned(),
        estimate_diff: Some(out.mean_of_differences),
        raw_p_or_q: out.p_value,
        is_fdr_q: false,
        significant: out.p_value <= conf.alpha(),
    });
    append_small_sample_note(&mut res.checklist, &[out.n_pairs], "pairs");
    let pairing_status = match (out.pairing_r, out.pairing_p) {
        (Some(r), Some(p)) if r > 0.0 && p <= conf.alpha() => ChecklistStatus::Info,
        (Some(_), Some(_)) => ChecklistStatus::Warn,
        _ => ChecklistStatus::Info,
    };
    res.checklist.push(checklist_item(
        "Pairing effectiveness",
        pairing_status,
        out.pairing_r.map(|r| format!("r = {r:.4}")),
        "Evaluates two-sided Pearson correlation r; positive significant covariance reduces paired-difference variance.",
    ));
}

pub(super) fn populate_shift_function_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &ShiftFunctionResult, conf: ConfidenceLevel) {
    let GroupPairMeta { lbl_a, lbl_b, .. } = pair;
    let pct = conf.percent();
    let mut tab = TabBuilder::new("shift-function", "Doksum Shift Function (Deciles)", ResultTabKind::MainSummary).headers([
        "Decile (q)",
        &format!("{lbl_a} Quantile (HD)"),
        &format!("{lbl_b} Quantile (HD)"),
        &format!("Difference ({lbl_a} - {lbl_b})"),
        "Bootstrap SE",
        &format!("{pct}% Simultaneous CI Lower"),
        &format!("{pct}% Simultaneous CI Upper"),
        "Excludes Zero (Simultaneous)",
    ]);

    let mut n_excluding_zero = 0_usize;
    let mut n_evaluated = 0_usize;
    let mut any_zero_se = false;
    for (idx, d) in out.deciles.iter().enumerate() {
        let decile_pct = (idx + 1) * 10;
        let has_ci = d.bootstrap_se > 0.0;
        if has_ci {
            n_evaluated += 1;
            if d.excludes_zero {
                n_excluding_zero += 1;
            }
        } else {
            any_zero_se = true;
        }
        tab.push_row(
            format!("{decile_pct}th percentile"),
            [
                num_cell(d.quantile),
                num_cell(d.group_a_quantile),
                num_cell(d.group_b_quantile),
                num_cell(d.difference),
                num_cell(d.bootstrap_se),
                if has_ci { num_cell(d.ci_lower) } else { ResultCell::Empty },
                if has_ci { num_cell(d.ci_upper) } else { ResultCell::Empty },
                if has_ci { ResultCell::Boolean(d.excludes_zero) } else { ResultCell::Empty },
            ],
        );
        push_scalar(res, format!("ShiftD{decile_pct}"), None, d.difference);
    }

    tab.push_footnote(format!(
        "Doksum (1974) decile shift function comparing {lbl_a} (n = {}) minus {lbl_b} (n = {}) across deciles 0.1..=0.9 using Harrell-Davis (1982) quantiles. {pct}% simultaneous confidence band calibrated via deterministic studentized sup-t bootstrap across all 9 deciles (B = {}, seed = {}, critical value c_sim = {:.4}; Wilcox 1995; Montiel Olea & Plagborg-Møller 2019).",
        out.n_a, out.n_b, out.resamples, out.seed, out.simultaneous_critical_value
    ));
    if any_zero_se {
        tab.push_footnote(
            "Simultaneous confidence band bounds and zero-exclusion indicators are omitted for deciles with zero bootstrap SE (constant or rounding-identical groups) because no finite sampling-error interval is defined.",
        );
    }
    res.tabs.push(tab.build());

    if let Some(med) = out.deciles.get(4) {
        push_scalar(res, "ShiftMedian", None, med.difference);
        if med.bootstrap_se > 0.0 {
            push_scalar(res, "ShiftMedianSimCiLower", None, med.ci_lower);
            push_scalar(res, "ShiftMedianSimCiUpper", None, med.ci_upper);
        }
    }
    push_scalar(res, "SimultaneousCriticalValue", None, out.simultaneous_critical_value);
    push_scalar(res, "BootstrapResamples", None, f64::from(out.resamples));
    if out.seed <= BootstrapCiSpec::MAX_SEED {
        push_scalar(res, "BootstrapSeed", None, out.seed as f64);
    }
    push_scalar(res, "N_A", None, out.n_a as f64);
    push_scalar(res, "N_B", None, out.n_b as f64);

    let shift_metric = if n_evaluated == 0 {
        String::from("Simultaneous CI omitted (0 / 9 deciles have non-zero bootstrap SE)")
    } else if any_zero_se {
        format!("{n_excluding_zero} / {n_evaluated} evaluated deciles exclude zero ({} omitted: SE = 0)", out.deciles.len() - n_evaluated)
    } else {
        format!("{n_excluding_zero} / 9 deciles exclude zero")
    };
    res.checklist.push(checklist_item(
        "Doksum decile shift function",
        ChecklistStatus::Info,
        Some(shift_metric),
        format!(
            "Harrell-Davis decile differences computed with {pct}% simultaneous sup-t bootstrap confidence band (B = {}, seed = {}).",
            out.resamples, out.seed
        ),
    ));
}

pub(super) fn populate_one_sample_t_sheet_impl(
    res: &mut ResultSheet,
    label: &str,
    values: Option<&[f64]>,
    out: &OneSampleTResult,
    fmt: SheetFormatCtx,
) {
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alt_label = one_sample_t_alt_label(out.alternative, false);
    let ci_lbl = ci_prefix(conf.percent(), out.alternative);
    let mut tab = KvTabBuilder::new("one-sample-t", "One-sample t test", ResultTabKind::MainSummary, label)
        .num("Discrepancy", out.discrepancy)
        .ci(format!("{ci_lbl} CI of discrepancy"), out.ci.0, out.ci.1)
        .num("Sample mean", out.sample_mean)
        .num("Hypothetical mean", out.hypothetical_mean)
        .opt_num("Hedges' g (sample SD)", out.hedges_g)
        .opt_ci(format!("{}% CI of Hedges' g (sample SD)", conf.percent()), out.hedges_g_ci)
        .num("t statistic", out.t_statistic)
        .num("df", out.df)
        .p("P value", out.p_value, p_fmt, conf.alpha())
        .text("Hypothesis alternative", alt_label);
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(alternative_footnote(alt_label, "0"));
    }
    res.tabs.push(tab.build());
    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "t", None, out.t_statistic);

    append_small_sample_note(&mut res.checklist, &[out.n], "observations");
    if let Some(raw_vals) = values {
        let (status, metric, explanation) = if let Ok(sw) = shapiro_wilk(raw_vals, conf.alpha())
            && !sw.passed
        {
            let p_str = curvebook_math::format_checklist_p_value(sw.p_value);
            let p_clause = if p_str.starts_with('<') { format!("p {p_str}") } else { format!("p = {p_str}") };
            (
                ChecklistStatus::Warn,
                Some(format!("n = {}, Shapiro-Wilk W = {:.4}, {p_clause}", out.n, sw.statistic)),
                String::from("Shapiro-Wilk test indicates significant departure from Gaussian normality."),
            )
        } else {
            (
                ChecklistStatus::Info,
                Some(format!("n = {}", out.n)),
                String::from("One-sample t test assumes independent observations from an approximately Gaussian population."),
            )
        };
        res.checklist.push(checklist_item("One-sample Gaussian assumption", status, metric, explanation));
    } else {
        res.checklist.push(checklist_item(
            "Pre-summarized input mode",
            ChecklistStatus::Info,
            Some(format!("n = {}", out.n)),
            "Moments were reconstructed from entered Mean, Spread, and N; Gaussian normality tests require raw replicates.",
        ));
    }
}

pub(super) fn populate_one_sample_ratio_t_sheet(
    res: &mut ResultSheet,
    label: &str,
    values: &[f64],
    out: &OneSampleRatioTResult,
    alternative: AlternativeHypothesis,
    fmt: SheetFormatCtx,
) {
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let pct = conf.percent();
    let alt_label = one_sample_t_alt_label(alternative, true);
    let ci_lbl = ci_prefix(pct, alternative);
    let mut tab = KvTabBuilder::new("one-sample-ratio-t", "One-sample ratio t test", ResultTabKind::MainSummary, label)
        .num("Geometric mean ratio (GM / Hypothetical)", out.ratio_gm_over_hypothetical)
        .ci(format!("{ci_lbl} CI of ratio"), out.ratio_ci.0, out.ratio_ci.1)
        .num("Geometric mean", out.geometric_mean)
        .ci(format!("{ci_lbl} CI of geometric mean"), out.geometric_mean_ci.0, out.geometric_mean_ci.1)
        .num("Geometric SD factor", out.geometric_sd_factor)
        .num("Hypothetical geometric mean", out.hypothetical_geo_mean)
        .num("Discrepancy (ln scale)", out.discrepancy_ln)
        .ci(format!("{ci_lbl} CI of ln discrepancy"), out.ci_ln.0, out.ci_ln.1)
        .num("Mean of ln(Y)", out.mean_ln)
        .opt_num("Hedges' g (sample SD, ln scale)", out.hedges_g)
        .opt_ci(format!("{pct}% CI of Hedges' g (sample SD, ln scale)"), out.hedges_g_ci)
        .num("t statistic", out.t_statistic)
        .num("df", out.df)
        .p("P value", out.p_value, p_fmt, conf.alpha())
        .text("Hypothesis alternative", alt_label)
        .footnote("One-sample ratio t-test evaluates Student's t on ln(Y) against ln(hypothetical geometric mean) and back-transforms the geometric mean, ratio, and asymmetric confidence intervals.");
    if alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(alternative_footnote(alt_label, "0 (and ratio 1)"));
    }
    res.tabs.push(tab.build());
    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "t", None, out.t_statistic);
    push_scalar(res, "GeometricMean", None, out.geometric_mean);
    push_scalar(res, "GeometricMeanRatio", None, out.ratio_gm_over_hypothetical);

    append_small_sample_note(&mut res.checklist, &[out.n], "observations");
    let logs: Vec<f64> = values.iter().map(|v| v.ln()).collect();
    let (status, metric, explanation) = if let Ok(sw) = shapiro_wilk(&logs, conf.alpha())
        && !sw.passed
    {
        let p_clause = curvebook_stats_core::common::format_checklist_p_clause("p", sw.p_value);
        (
            ChecklistStatus::Warn,
            Some(format!("n = {}, Shapiro-Wilk(ln) W = {:.4}, {p_clause}", out.n, sw.statistic)),
            String::from("Shapiro-Wilk test on ln(Y) indicates significant departure from a lognormal distribution."),
        )
    } else {
        (
            ChecklistStatus::Info,
            Some(format!("n = {}", out.n)),
            String::from("One-sample ratio t test assumes strictly positive independent observations from an approximately lognormal population."),
        )
    };
    res.checklist.push(checklist_item("One-sample lognormal assumption", status, metric, explanation));
}

pub(super) fn populate_unpaired_yuen_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &UnpairedYuenResult, fmt: SheetFormatCtx) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alpha = conf.alpha();
    let pct = conf.percent();
    let trim_pct = out.trim_proportion * 100.0;
    let alt_label = match out.alternative {
        AlternativeHypothesis::TwoSided => "Two-sided (H1: mu_t,A != mu_t,B)",
        AlternativeHypothesis::Greater => "One-sided: Greater (H1: mu_t,A > mu_t,B)",
        AlternativeHypothesis::Less => "One-sided: Less (H1: mu_t,A < mu_t,B)",
    };

    let ci_lbl = ci_prefix(pct, out.alternative);
    let mut tab = KvTabBuilder::new("yuen-t", "Yuen's trimmed-mean t test", ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
        .num("Difference of trimmed means (A - B)", out.difference)
        .num("SE of trimmed-mean difference", out.se_difference)
        .ci(format!("{ci_lbl} CI of trimmed-mean difference"), out.ci.0, out.ci.1)
        .num(format!("Trimmed mean ({lbl_a})"), out.trimmed_mean_a)
        .num(format!("Trimmed mean ({lbl_b})"), out.trimmed_mean_b)
        .num("Yuen t statistic", out.t_statistic)
        .num("Welch-type degrees of freedom (df)", out.df)
        .p("P value", out.p_value, p_fmt, alpha)
        .text("Hypothesis alternative", alt_label)
        .text("Target estimand", "Difference of population trimmed means (mu_t,A - mu_t,B)")
        .num("Trimming proportion per tail", out.trim_proportion)
        .num(format!("Winsorized SD ({lbl_a})"), out.winsorized_sd_a)
        .num(format!("Winsorized SD ({lbl_b})"), out.winsorized_sd_b)
        .num(format!("Values trimmed per tail ({lbl_a})"), out.trimmed_per_tail_a as f64)
        .num(format!("Values trimmed per tail ({lbl_b})"), out.trimmed_per_tail_b as f64)
        .num(format!("Effective N after trimming ({lbl_a})"), out.effective_n_a as f64)
        .num(format!("Effective N after trimming ({lbl_b})"), out.effective_n_b as f64)
        .num(format!("N ({lbl_a})"), out.n_a as f64)
        .num(format!("N ({lbl_b})"), out.n_b as f64)
        .footnote(format!(
            "Yuen's unpaired trimmed-mean t test (Yuen 1974; Wilcox 2017, §5.3) compares population trimmed means (not arithmetic means) with {trim_pct:.1}% trimmed from each tail ({} trimmed per tail in {lbl_a}, effective h = {}; {} trimmed per tail in {lbl_b}, effective h = {}).",
            out.trimmed_per_tail_a, out.effective_n_a, out.trimmed_per_tail_b, out.effective_n_b
        ));
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(alternative_footnote(alt_label, "0"));
    }
    res.tabs.push(tab.build());
    res.p_value_method = Some(curvebook_doc::RuntimePValueMethod::SatterthwaiteT);

    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "TStatistic", None, out.t_statistic);
    push_scalar(res, "DF", None, out.df);
    push_scalar(res, "TrimmedMeanDifference", None, out.difference);
    push_scalar(res, "SEOfDifference", None, out.se_difference);
    push_scalar(res, "CILower", None, out.ci.0);
    push_scalar(res, "CIUpper", None, out.ci.1);
    push_scalar(res, "TrimProportion", None, out.trim_proportion);
    push_scalar(res, "TrimmedMean", Some(idx_a), out.trimmed_mean_a);
    push_scalar(res, "TrimmedMean", Some(idx_b), out.trimmed_mean_b);
    push_scalar(res, "WinsorizedSD", Some(idx_a), out.winsorized_sd_a);
    push_scalar(res, "WinsorizedSD", Some(idx_b), out.winsorized_sd_b);
    push_scalar(res, "TrimmedPerTail", Some(idx_a), out.trimmed_per_tail_a as f64);
    push_scalar(res, "TrimmedPerTail", Some(idx_b), out.trimmed_per_tail_b as f64);
    push_scalar(res, "TrimmedEffectiveN", Some(idx_a), out.effective_n_a as f64);
    push_scalar(res, "TrimmedEffectiveN", Some(idx_b), out.effective_n_b as f64);
    push_scalar(res, "N", Some(idx_a), out.n_a as f64);
    push_scalar(res, "N", Some(idx_b), out.n_b as f64);

    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: idx_a,
        group_b: idx_b,
        label_a: lbl_a.to_owned(),
        label_b: lbl_b.to_owned(),
        estimate_diff: Some(out.difference),
        raw_p_or_q: out.p_value,
        is_fdr_q: false,
        significant: out.p_value <= alpha,
    });
    append_small_sample_note(&mut res.checklist, &[out.n_a, out.n_b], "per group");
    res.checklist.push(checklist_item(
        "Trimmed-mean population estimand",
        ChecklistStatus::Info,
        Some(format!(
            "{trim_pct:.1}%/tail ({} per tail in {lbl_a}, {} per tail in {lbl_b})",
            out.trimmed_per_tail_a, out.trimmed_per_tail_b
        )),
        "Yuen's test compares population trimmed means rather than arithmetic means and accommodates unequal variances via Welch-type degrees of freedom (Yuen 1974).",
    ));
}

pub(super) fn populate_paired_yuen_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &PairedYuenResult, fmt: SheetFormatCtx) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alpha = conf.alpha();
    let pct = conf.percent();
    let trim_pct = out.trim_proportion * 100.0;
    let (estimand_label, estimand_code, alt_label) = match out.estimand {
        PairedTrimmedEstimand::WithinPairDifferences => (
            "Trimmed mean of within-pair differences (mu_t(A - B))",
            0.0,
            match out.alternative {
                AlternativeHypothesis::TwoSided => "Two-sided (H1: mu_t(A - B) != 0)",
                AlternativeHypothesis::Greater => "One-sided: Greater (H1: mu_t(A - B) > 0)",
                AlternativeHypothesis::Less => "One-sided: Less (H1: mu_t(A - B) < 0)",
            },
        ),
        PairedTrimmedEstimand::MarginalTrimmedMeans => (
            "Difference of marginal population trimmed means (mu_t(A) - mu_t(B))",
            1.0,
            match out.alternative {
                AlternativeHypothesis::TwoSided => "Two-sided (H1: mu_t(A) - mu_t(B) != 0)",
                AlternativeHypothesis::Greater => "One-sided: Greater (H1: mu_t(A) - mu_t(B) > 0)",
                AlternativeHypothesis::Less => "One-sided: Less (H1: mu_t(A) - mu_t(B) < 0)",
            },
        ),
    };

    let ci_lbl = ci_prefix(pct, out.alternative);
    let mut tab = KvTabBuilder::new("paired-yuen-t", "Paired Yuen trimmed-mean t test", ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
        .num("Trimmed-mean contrast estimate", out.estimate)
        .num("SE of estimate", out.se_estimate)
        .ci(format!("{ci_lbl} CI of trimmed-mean contrast"), out.ci.0, out.ci.1)
        .num(format!("Marginal trimmed mean ({lbl_a})"), out.trimmed_mean_a)
        .num(format!("Marginal trimmed mean ({lbl_b})"), out.trimmed_mean_b)
        .num("Number of pairs (n)", out.n_pairs as f64)
        .num("Effective pairs after trimming (h)", out.effective_n as f64)
        .num("Paired Yuen t statistic", out.t_statistic)
        .num("Degrees of freedom (df)", out.df)
        .p("P value", out.p_value, p_fmt, alpha)
        .text("Hypothesis alternative", alt_label)
        .text("Target estimand", estimand_label)
        .num("Trimming proportion per tail", out.trim_proportion)
        .num("Winsorized SD of paired contrast", out.winsorized_sd_diff)
        .num("Values trimmed per tail", out.trimmed_per_tail as f64)
        .footnote(format!(
            "Paired Yuen trimmed-mean t test (Wilcox 2017, §5.9) targets the {estimand_label} (not arithmetic means) with {trim_pct:.1}% trimmed from each tail ({} trimmed per tail out of {} pairs, effective h = {}, df = {}).",
            out.trimmed_per_tail, out.n_pairs, out.effective_n, out.df
        ));
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(alternative_footnote(alt_label, "0"));
    }
    res.tabs.push(tab.build());

    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "TStatistic", None, out.t_statistic);
    push_scalar(res, "DF", None, out.df);
    push_scalar(res, "TrimmedMeanDifference", None, out.estimate);
    push_scalar(res, "SEOfDifference", None, out.se_estimate);
    push_scalar(res, "CILower", None, out.ci.0);
    push_scalar(res, "CIUpper", None, out.ci.1);
    push_scalar(res, "TrimProportion", None, out.trim_proportion);
    push_scalar(res, "PairedTrimmedEstimandCode", None, estimand_code);
    push_scalar(res, "TrimmedMean", Some(idx_a), out.trimmed_mean_a);
    push_scalar(res, "TrimmedMean", Some(idx_b), out.trimmed_mean_b);
    push_scalar(res, "WinsorizedSDOfDiff", None, out.winsorized_sd_diff);
    push_scalar(res, "TrimmedPerTail", None, out.trimmed_per_tail as f64);
    push_scalar(res, "TrimmedEffectiveN", None, out.effective_n as f64);
    push_scalar(res, "NPairs", None, out.n_pairs as f64);

    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: idx_a,
        group_b: idx_b,
        label_a: lbl_a.to_owned(),
        label_b: lbl_b.to_owned(),
        estimate_diff: Some(out.estimate),
        raw_p_or_q: out.p_value,
        is_fdr_q: false,
        significant: out.p_value <= alpha,
    });
    append_small_sample_note(&mut res.checklist, &[out.n_pairs], "pairs");
    res.checklist.push(checklist_item(
        "Paired trimmed-mean estimand",
        ChecklistStatus::Info,
        Some(format!("{estimand_label}; {trim_pct:.1}%/tail ({} trimmed per tail)", out.trimmed_per_tail)),
        "Paired trimmed-mean comparison targets trimmed population parameters rather than arithmetic means; within-pair difference trimmed means and differences of marginal trimmed means are distinct estimands under asymmetry.",
    ));
}

pub(super) fn append_yuen_bootstrap_tab(
    res: &mut ResultSheet,
    pair: GroupPairMeta<'_>,
    vals_a: &[f64],
    vals_b: &[f64],
    trim_proportion: f64,
    paired_estimand: Option<PairedTrimmedEstimand>,
    boot: BootstrapRunCtx<'_>,
) -> Result<(), CancellableStatsError> {
    let BootstrapRunCtx { boot_spec, conf, cancelled } = boot;
    let pct = conf.percent();
    let trim_pct = trim_proportion * 100.0;
    let (row_label, resampling_note, outcome) = match paired_estimand {
        None => (
            format!("Trimmed-mean difference ({trim_pct:.0}%/tail): {} - {}", pair.lbl_a, pair.lbl_b),
            "independent within-group resampling",
            match bootstrap_yuen_unpaired_studentized_t_cancellable(vals_a, vals_b, trim_proportion, conf, boot_spec, cancelled) {
                Ok(b) => Ok(b),
                Err(CancellableStatsError::Stats(e)) => Err(e),
                Err(CancellableStatsError::Cancelled) => return Err(CancellableStatsError::Cancelled),
            },
        ),
        Some(PairedTrimmedEstimand::WithinPairDifferences) => (
            format!("Trimmed mean of within-pair differences ({trim_pct:.0}%/tail): {} - {}", pair.lbl_a, pair.lbl_b),
            "whole-pair resampling (target: trimmed mean of within-pair differences)",
            match bootstrap_yuen_paired_studentized_t_cancellable(
                vals_a,
                vals_b,
                trim_proportion,
                PairedTrimmedEstimand::WithinPairDifferences,
                conf,
                boot_spec,
                cancelled,
            ) {
                Ok(b) => Ok(b),
                Err(CancellableStatsError::Stats(e)) => Err(e),
                Err(CancellableStatsError::Cancelled) => return Err(CancellableStatsError::Cancelled),
            },
        ),
        Some(PairedTrimmedEstimand::MarginalTrimmedMeans) => (
            format!("Difference of marginal trimmed means ({trim_pct:.0}%/tail): {} - {}", pair.lbl_a, pair.lbl_b),
            "whole-pair resampling (target: difference of marginal trimmed means)",
            match bootstrap_yuen_paired_studentized_t_cancellable(
                vals_a,
                vals_b,
                trim_proportion,
                PairedTrimmedEstimand::MarginalTrimmedMeans,
                conf,
                boot_spec,
                cancelled,
            ) {
                Ok(b) => Ok(b),
                Err(CancellableStatsError::Stats(e)) => Err(e),
                Err(CancellableStatsError::Cancelled) => return Err(CancellableStatsError::Cancelled),
            },
        ),
    };

    let mut tab = TabBuilder::new("bootstrap-ci", "Bootstrap Confidence Intervals", ResultTabKind::ParametersAndConfidenceIntervals).headers([
        "Estimate",
        "Bootstrap SE",
        &format!("{pct}% Studentized Bootstrap-t CI"),
        "Method",
        "Resamples (B)",
        "Seed",
    ]);

    match outcome {
        Ok(b) => {
            tab.push_row(
                row_label,
                [
                    num_cell(b.estimate),
                    num_cell(b.bootstrap_se),
                    opt_ci_cell(Some((b.lower, b.upper))),
                    ResultCell::Text(String::from("Studentized bootstrap-t (Type-6 quantiles)")),
                    count_cell(b.resamples as usize),
                    ResultCell::Text(b.seed.to_string()),
                ],
            );
            push_scalar(res, "BootstrapTrimmedDiffEstimate", None, b.estimate);
            push_scalar(res, "BootstrapTrimmedDiffLower", None, b.lower);
            push_scalar(res, "BootstrapTrimmedDiffUpper", None, b.upper);
            push_scalar(res, "BootstrapTrimmedDiffSe", None, b.bootstrap_se);
            push_scalar(res, "BootstrapResamples", None, f64::from(b.resamples));
            if b.seed <= BootstrapCiSpec::MAX_SEED {
                push_scalar(res, "BootstrapSeed", None, b.seed as f64);
            }
            if b.dropped_resamples > 0 {
                tab.push_footnote(format!(
                    "{} degenerate bootstrap resample(s) out of {} (zero Winsorized variance) were omitted.",
                    b.dropped_resamples, b.resamples
                ));
            }
        }
        Err(err) => {
            tab.push_row(
                row_label,
                [
                    opt_num_cell(None),
                    opt_num_cell(None),
                    ResultCell::Text(format!("N/A ({err})")),
                    ResultCell::Text(String::from("Studentized bootstrap-t (Type-6 quantiles)")),
                    count_cell(boot_spec.resamples as usize),
                    ResultCell::Text(boot_spec.seed.to_string()),
                ],
            );
            tab.push_footnote(format!("Studentized bootstrap-t CI unavailable: {err}."));
        }
    }
    tab.push_footnote(format!(
        "Deterministic studentized bootstrap-t CI with Hyndman–Fan Type-6 quantiles using {resampling_note} (B = {}, seed = {}; Hesterberg 2015; Wilcox 2017, §5.3.2 & §5.9.2).",
        boot_spec.resamples, boot_spec.seed
    ));
    res.tabs.push(tab.build());
    Ok(())
}
