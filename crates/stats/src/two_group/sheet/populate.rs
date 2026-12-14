use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    BootstrapCiSpec, ChecklistItem, ChecklistStatus, EquivalenceBoundsUnit, PairedTrimmedEstimand, PairwiseComparisonRecord, ResultCell, ResultSheet,
    ResultTabKind, TwoGroupSpec,
};
use curvebook_math::ConfidenceLevel;

use super::super::nonparametric::{
    BRUNNER_MUNZEL_DEFAULT_PERMUTATIONS, BRUNNER_MUNZEL_DEFAULT_SEED, BrunnerMunzelPMethod, BrunnerMunzelResult, MannWhitneyResult,
    PairedSignTestResult, TwoSampleKsResult, WilcoxonMatchedResult, mann_whitney_max_achievable_coverage_percent,
};
use super::super::parametric::{PairedTResult, TostDecision, TostResult, UnpairedTResult};
use super::super::shift_function::ShiftFunctionResult;
use super::super::yuen::{PairedYuenResult, UnpairedYuenResult};
use super::{BootstrapRunCtx, GroupPairMeta, SheetFormatCtx};
use crate::CancellableStatsError;
use crate::bootstrap::{bootstrap_yuen_paired_studentized_t_cancellable, bootstrap_yuen_unpaired_studentized_t_cancellable};
use crate::column::{OneSampleTResult, shapiro_wilk, wilcoxon_max_achievable_coverage_percent};
use crate::common::{KvTabBuilder, TabBuilder, checklist_item, count_cell, num_cell, opt_ci_cell, opt_num_cell, p_cell_at_alpha, push_scalar};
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
    let mut tab = KvTabBuilder::new("two-group", out.method_label, ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
        .p("P value", out.p_value, p_fmt, alpha)
        .text("Hypothesis alternative", alt_label)
        .num("t statistic", out.t_statistic)
        .num("df", out.df)
        .num(if is_lognormal { format!("Mean of ln({lbl_a})") } else { format!("Mean ({lbl_a})") }, out.mean_a)
        .num(if is_lognormal { format!("Mean of ln({lbl_b})") } else { format!("Mean ({lbl_b})") }, out.mean_b)
        .num(if is_lognormal { "Difference of ln means (ln A - ln B)" } else { "Difference between means (A - B)" }, out.difference)
        .num(if is_lognormal { "SE of ln difference" } else { "SE of difference" }, out.se_difference)
        .ci(if is_lognormal { format!("{ci_lbl} CI of ln difference") } else { format!("{ci_lbl} CI of difference") }, out.ci.0, out.ci.1)
        .num(if is_lognormal { "F-test to compare ln variances (F)" } else { "F-test to compare variances (F)" }, out.f_test.f_statistic)
        .p(format!("F-test P value{suffix}"), out.f_test.p_value, p_fmt, alpha);
    if let Some(gmr) = out.geometric_mean_ratio {
        tab.push_num("Geometric mean ratio (A / B)", gmr).push_opt_ci(format!("{ci_lbl} CI of geometric ratio"), out.geometric_mean_ratio_ci);
    }
    if include_es {
        let std_grp = if is_lognormal { format!("ln({lbl_a})") } else { lbl_a.to_owned() };
        tab.push_num(format!("Cohen's d{suffix}"), out.effect_sizes.cohens_d)
            .push_opt_ci(format!("{pct}% CI of Cohen's d{suffix}"), out.effect_sizes.cohens_d_ci)
            .push_num(format!("Hedges' g{suffix}"), out.effect_sizes.hedges_g)
            .push_opt_ci(format!("{pct}% CI of Hedges' g{suffix}"), out.effect_sizes.hedges_g_ci)
            .push_opt_num(format!("Glass's Delta{suffix}"), out.effect_sizes.glass_delta)
            .push_text("Glass's Delta standardizing group", std_grp)
            .push_num(format!("R squared{suffix}"), out.effect_sizes.r_squared);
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
    if out.n_a < 5 || out.n_b < 5 {
        checklist.push(checklist_item(
            "Sample size adequacy",
            ChecklistStatus::Warn,
            Some(format!("n_A = {}, n_B = {}", out.n_a, out.n_b)),
            "Small group sample sizes (n < 5) limit statistical power and make normality and variance homogeneity tests inconclusive.",
        ));
    } else {
        checklist.push(checklist_item(
            "Sample size adequacy",
            ChecklistStatus::Pass,
            Some(format!("n_A = {}, n_B = {}", out.n_a, out.n_b)),
            "Both groups contain at least 5 observations.",
        ));
    }
    let assumes_equal_var = !matches!(out.method_label, "Welch's t test" | "Lognormal Welch's t test");
    let levene_opt = if has_raw_replicates { out.levene_median.as_ref() } else { None };
    let f_rejects = out.f_test.p_value <= alpha;
    let (diagnostic, statistic, p_value) = match levene_opt {
        Some(levene) if !assumes_equal_var || !f_rejects => ("Levene (median) test", levene.f_statistic, levene.p_value),
        _ => ("Variance F-test", out.f_test.f_statistic, out.f_test.p_value),
    };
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
    checklist.push(checklist_item(
        "Variance homogeneity check",
        status,
        Some(format!("{diagnostic}: F = {statistic:.3}, p = {p_value:.4}")),
        explanation,
    ));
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
    alpha: f64,
) {
    let prep =
        |slice: &[f64]| -> Vec<f64> { if is_lognormal { slice.iter().copied().filter(|&x| x > 0.0).map(f64::ln).collect() } else { slice.to_vec() } };
    let a = prep(vals_a);
    let b = prep(vals_b);
    let sw_a = shapiro_wilk(&a, alpha).ok();
    let sw_b = shapiro_wilk(&b, alpha).ok();
    if sw_a.is_none() && sw_b.is_none() {
        return;
    }
    let min_sw = [sw_a.as_ref(), sw_b.as_ref()].into_iter().flatten().min_by(|x, y| x.p_value.total_cmp(&y.p_value));
    if let Some(worst) = min_sw {
        let violated = !worst.passed;
        checklist.push(checklist_item(
            if is_lognormal { "Lognormality of group values" } else { "Normality of group values" },
            if violated { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            Some(format!("min Shapiro-Wilk W = {:.4}, p = {:.4}", worst.statistic, worst.p_value)),
            if violated {
                "Shapiro-Wilk test suggests at least one group departs from Gaussian normality; inspect group distributions and Normal Q-Q plots."
            } else {
                "No violation detected by Shapiro-Wilk among the groups tested. Small samples can give this check low power."
            },
        ));
    }
}

pub(super) fn append_paired_normality_checklist(checklist: &mut Vec<ChecklistItem>, vals_a: &[f64], vals_b: &[f64], is_ratio: bool, alpha: f64) {
    let diffs: Vec<f64> = vals_a
        .iter()
        .zip(vals_b.iter())
        .filter_map(|(&a, &b)| if is_ratio { (a > 0.0 && b > 0.0).then(|| (a / b).ln()) } else { Some(a - b) })
        .collect();
    if diffs.len() < 5 {
        checklist.push(checklist_item(
            "Normality of paired differences",
            ChecklistStatus::Warn,
            Some(format!("n = {} pairs", diffs.len())),
            format!(
                "Sample size (n = {} pairs) is too small to assess normality of paired differences reliably; assumption test is inconclusive.",
                diffs.len()
            ),
        ));
    } else if let Ok(sw) = shapiro_wilk(&diffs, alpha) {
        let violated = !sw.passed;
        checklist.push(checklist_item(
            "Normality of paired differences",
            if violated { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            Some(format!("Shapiro-Wilk W = {:.4}, p = {:.4}", sw.statistic, sw.p_value)),
            if violated {
                "Shapiro-Wilk test suggests paired differences depart from Gaussian normality; inspect the distribution of differences and a Normal Q-Q plot."
            } else {
                "No violation detected by Shapiro-Wilk for the paired differences. Small samples can give this check low power."
            },
        ));
    }
}

pub(super) fn populate_paired_t_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &PairedTResult, include_es: bool, fmt: SheetFormatCtx) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alpha = conf.alpha();
    let pct = conf.percent();
    let is_ratio = out.geometric_mean_ratio.is_some();
    let alt_label = paired_t_alt_label(out.alternative, is_ratio);
    let ci_lbl = ci_prefix(pct, out.alternative);
    let mut tab = KvTabBuilder::new("paired-t", out.method_label, ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
        .p("P value", out.p_value, p_fmt, alpha)
        .text("Hypothesis alternative", alt_label)
        .num("t statistic", out.t_statistic)
        .num("df", out.df)
        .count("Number of pairs", out.n_pairs)
        .num("Mean of differences (A - B)", out.mean_of_differences)
        .num("SD of differences", out.sd_of_differences)
        .ci(format!("{ci_lbl} CI of difference"), out.ci.0, out.ci.1)
        .opt_num("Pairing correlation (r)", out.pairing_r)
        .cell("Pairing effectiveness P", out.pairing_p.map_or(ResultCell::Empty, |p| p_cell_at_alpha(p, p_fmt, alpha)));
    if let Some(gmr) = out.geometric_mean_ratio {
        tab.push_num("Geometric mean of ratios (A / B)", gmr).push_opt_ci(format!("{ci_lbl} CI of ratio"), out.geometric_mean_ratio_ci);
    }
    if include_es {
        let suffix = if is_ratio { " (ln scale)" } else { "" };
        tab.push_num(format!("Cohen's dz{suffix}"), out.cohens_dz)
            .push_opt_num(format!("Hedges' gz{suffix}"), out.hedges_gz)
            .push_opt_ci(format!("{pct}% CI of Hedges' gz{suffix}"), out.hedges_gz_ci);
    }
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(alternative_footnote(alt_label, if is_ratio { "0 (and ratio 1)" } else { "0" }));
    }
    res.tabs.push(tab.build());
    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "t", None, out.t_statistic);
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
    let pairing_status = match (out.pairing_r, out.pairing_p) {
        (Some(r), Some(p)) if r > 0.0 && p <= conf.alpha() => ChecklistStatus::Pass,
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

fn format_hl_ci_row_and_warn(
    tab: &mut KvTabBuilder,
    checklist: &mut Vec<ChecklistItem>,
    target_desc: &str,
    ci: Option<(f64, f64)>,
    actual_conf_pct: Option<f64>,
    max_bound_pct: Option<f64>,
    conf: ConfidenceLevel,
) -> Option<String> {
    let nominal = conf.percent();
    let unattainable =
        actual_conf_pct.is_some_and(|a| a + 1e-9 < nominal) || (actual_conf_pct.is_none() && max_bound_pct.is_some_and(|m| m + 1e-9 < nominal));
    let ci_label = match actual_conf_pct {
        Some(actual) if actual + 1e-9 < nominal => format!("{actual:.2}% CI of {target_desc} (requested {nominal}%)"),
        _ => format!("{nominal}% CI of {target_desc}"),
    };
    tab.push_opt_ci(ci_label, ci).push_opt_num("HL CI actual confidence (%)", actual_conf_pct);

    if unattainable {
        let (metric, msg) = if let Some(actual) = actual_conf_pct {
            (
                Some(format!("achieved = {actual:.2}% (requested {nominal}%)")),
                format!(
                    "Requested {nominal}% Hodges-Lehmann confidence level is unattainable at this sample size; exact achieved coverage is {actual:.2}%."
                ),
            )
        } else if let Some(bound) = max_bound_pct {
            (
                Some(format!("max achievable <= {bound:.2}% (requested {nominal}%)")),
                format!(
                    "Requested {nominal}% Hodges-Lehmann confidence level is unattainable at this sample size (maximum distribution-free coverage <= {bound:.2}%)."
                ),
            )
        } else {
            (None, format!("Requested {nominal}% Hodges-Lehmann confidence level is unattainable at this sample size."))
        };
        checklist.push(checklist_item("Hodges-Lehmann CI achieved coverage", ChecklistStatus::Warn, metric, msg.clone()));
        Some(msg)
    } else {
        None
    }
}

fn two_group_rank_alt_label(alternative: AlternativeHypothesis) -> &'static str {
    match alternative {
        AlternativeHypothesis::TwoSided => "Two-sided (H1: A != B)",
        AlternativeHypothesis::Greater => "One-sided: Greater (H1: A > B)",
        AlternativeHypothesis::Less => "One-sided: Less (H1: A < B)",
    }
}

fn one_sample_wilcoxon_alt_label(alternative: AlternativeHypothesis) -> &'static str {
    match alternative {
        AlternativeHypothesis::TwoSided => "Two-sided (H1: median != mu0)",
        AlternativeHypothesis::Greater => "One-sided: Greater (H1: median > mu0)",
        AlternativeHypothesis::Less => "One-sided: Less (H1: median < mu0)",
    }
}

pub(super) fn populate_mann_whitney_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &MannWhitneyResult, fmt: SheetFormatCtx) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alpha = conf.alpha();
    let alt_label = two_group_rank_alt_label(out.alternative);
    let mut tab = KvTabBuilder::new("mann-whitney", "Mann-Whitney test", ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
        .p("P value", out.p_value, p_fmt, alpha)
        .text("Hypothesis alternative", alt_label)
        .boolean("Exact P used", out.exact_p_used)
        .num("Mann-Whitney U", out.u_min)
        .num("Hodges-Lehmann median diff.", out.hodges_lehmann_diff);
    let hl_warn = format_hl_ci_row_and_warn(
        &mut tab,
        &mut res.checklist,
        "median diff.",
        out.hodges_lehmann_ci,
        out.ci_actual_confidence_percent,
        mann_whitney_max_achievable_coverage_percent(out.n_a, out.n_b),
        conf,
    );
    tab.push_num("Cliff's delta", out.cliffs_delta).push_num("Rank-biserial r", out.rank_biserial_r);
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!("Evaluated for the pre-specified directional alternative: {alt_label}."));
    }
    if let Some(msg) = hl_warn {
        tab.push_footnote(msg);
    }
    res.tabs.push(tab.build());
    res.p_value_method = Some(if out.exact_p_used {
        curvebook_doc::RuntimePValueMethod::ExactConditionalPermutation
    } else {
        curvebook_doc::RuntimePValueMethod::AsymptoticNormal
    });
    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "MannWhitneyU", None, out.u_min);
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: idx_a,
        group_b: idx_b,
        label_a: lbl_a.to_owned(),
        label_b: lbl_b.to_owned(),
        estimate_diff: Some(out.hodges_lehmann_diff),
        raw_p_or_q: out.p_value,
        is_fdr_q: false,
        significant: out.p_value <= alpha,
    });
    res.checklist.push(checklist_item(
        "Nonparametric rank comparison",
        ChecklistStatus::Pass,
        Some(format!("n_A = {}, n_B = {}, exact P = {}", out.n_a, out.n_b, out.exact_p_used)),
        if out.exact_p_used {
            "Exact permutation DP computed under the conditional null rank distribution; does not assume Gaussian normality."
        } else {
            "Asymptotic continuity-corrected tie-adjusted normal approximation used; does not assume Gaussian normality."
        },
    ));
}

pub(super) fn resolve_brunner_munzel_p_method(tg: &TwoGroupSpec) -> BrunnerMunzelPMethod {
    if tg.permutation_p {
        BrunnerMunzelPMethod::StudentizedPermutation {
            n_permutations: tg.permutation_count.unwrap_or(BRUNNER_MUNZEL_DEFAULT_PERMUTATIONS),
            seed: tg.permutation_seed.unwrap_or(BRUNNER_MUNZEL_DEFAULT_SEED),
        }
    } else {
        BrunnerMunzelPMethod::AsymptoticT
    }
}

pub(super) fn populate_brunner_munzel_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &BrunnerMunzelResult, fmt: SheetFormatCtx) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alpha = conf.alpha();
    let pct = conf.percent();
    let alt_label = match out.alternative {
        AlternativeHypothesis::TwoSided => "Two-sided (H1: p != 0.5)",
        AlternativeHypothesis::Greater => "One-sided: Greater (H1: p > 0.5, B > A)",
        AlternativeHypothesis::Less => "One-sided: Less (H1: p < 0.5, A > B)",
    };
    let mut tab = KvTabBuilder::new("brunner-munzel", "Brunner-Munzel test", ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
        .p("P value", out.p_value, p_fmt, alpha)
        .text("Hypothesis alternative", alt_label)
        .num("Brunner-Munzel W", out.statistic)
        .num("Degrees of freedom (df)", out.df)
        .num("Relative effect (p_hat = P(A < B) + 0.5*P(A = B))", out.relative_effect)
        .num("SE of relative effect", out.se_p_hat)
        .ci(format!("{pct}% CI of relative effect"), out.relative_effect_ci.0, out.relative_effect_ci.1)
        .num("Placement variance S1^2", out.s1_sq)
        .num("Placement variance S2^2", out.s2_sq);
    if out.permutation_p_value.is_some() {
        let eval_n = out.permutations_evaluated.unwrap_or(0);
        res.p_value_method = Some(if out.exact_permutation_used {
            curvebook_doc::RuntimePValueMethod::ExactPermutation { evaluations: eval_n }
        } else {
            curvebook_doc::RuntimePValueMethod::MonteCarloPermutation { evaluations: eval_n, seed: out.permutation_seed }
        });
        tab.push_p("Asymptotic t P value", out.asymptotic_p_value, p_fmt, alpha).push_boolean("Exact permutation used", out.exact_permutation_used);
        if let Some(eval_n) = out.permutations_evaluated {
            tab.push_num("Permutations evaluated", eval_n as f64);
        }
    } else {
        res.p_value_method = Some(curvebook_doc::RuntimePValueMethod::SatterthwaiteT);
    }
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!("Evaluated for the pre-specified directional alternative: {alt_label}."));
    }
    if out.all_tied {
        tab.push_footnote("All observations across both groups are identical (p_hat = 0.5, W = 0, P = 1).");
    } else if out.complete_separation_adjusted {
        tab.push_footnote(
            "Complete separation (p_hat = 0 or 1) yielded zero raw placement variance; Neubert & Brunner (2007) zero-variance adjustment (S1^2 = 1/(2*n_A), S2^2 = 1/(2*n_B)) was applied.",
        );
    }
    if let Some(eval_n) = out.permutations_evaluated {
        if out.exact_permutation_used {
            tab.push_footnote(format!(
                "Studentized permutation P value (Neubert & Brunner 2007) computed by exact enumeration over all {eval_n} group splits."
            ));
        } else {
            let seed_txt = out.permutation_seed.map_or_else(String::new, |s| format!(" (seed = {s})"));
            tab.push_footnote(format!(
                "Studentized permutation P value (Neubert & Brunner 2007) computed via {eval_n} seeded Monte Carlo permutations{seed_txt} using (count + 1) / (B + 1)."
            ));
        }
    }
    res.tabs.push(tab.build());
    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "BrunnerMunzelW", None, out.statistic);
    push_scalar(res, "RelativeEffect", None, out.relative_effect);
    push_scalar(res, "DegreesOfFreedom", None, out.df);
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: idx_a,
        group_b: idx_b,
        label_a: lbl_a.to_owned(),
        label_b: lbl_b.to_owned(),
        estimate_diff: Some(out.relative_effect - 0.5),
        raw_p_or_q: out.p_value,
        is_fdr_q: false,
        significant: out.p_value <= alpha,
    });
    if out.all_tied {
        res.checklist.push(checklist_item(
            "Brunner-Munzel rank dispersion",
            ChecklistStatus::Warn,
            Some(format!("n_A = {}, n_B = {}, all values tied", out.n_a, out.n_b)),
            "All observations across both groups are identical; W = 0, p_hat = 0.5, and P = 1.",
        ));
    } else if out.complete_separation_adjusted {
        res.checklist.push(checklist_item(
            "Complete separation (zero-variance adjustment)",
            ChecklistStatus::Warn,
            Some(format!("n_A = {}, n_B = {}, p_hat = {:.4}", out.n_a, out.n_b, out.relative_effect)),
            "Complete separation yields zero raw placement variance; Neubert & Brunner (2007) zero-variance adjustment (S1^2 = 1/(2*n_A), S2^2 = 1/(2*n_B)) was applied.",
        ));
    }
    res.checklist.push(checklist_item(
        "Nonparametric rank comparison (unequal variances)",
        ChecklistStatus::Pass,
        Some(if let Some(eval_n) = out.permutations_evaluated {
            format!("n_A = {}, n_B = {}, df = {:.2}, permutations = {} (exact = {})", out.n_a, out.n_b, out.df, eval_n, out.exact_permutation_used)
        } else {
            format!("n_A = {}, n_B = {}, Satterthwaite df = {:.2}", out.n_a, out.n_b, out.df)
        }),
        if out.permutation_p_value.is_some() {
            "Brunner-Munzel test with Neubert & Brunner (2007) studentized permutation P value; does not assume Gaussian normality or equal variances/shapes."
        } else {
            "Brunner-Munzel (2000) rank test with Satterthwaite Student-t approximation; does not assume Gaussian normality or equal variances/shapes."
        },
    ));
}

pub(super) fn populate_wilcoxon_paired_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &WilcoxonMatchedResult, fmt: SheetFormatCtx) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alpha = conf.alpha();
    let alt_label = two_group_rank_alt_label(out.alternative);
    let mut tab = KvTabBuilder::new("wilcoxon-paired", "Wilcoxon matched-pairs test", ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
        .p("P value", out.p_value, p_fmt, alpha)
        .text("Hypothesis alternative", alt_label)
        .boolean("Exact P used", out.exact_p_used)
        .num("Sum of positive ranks (W+)", out.w_plus)
        .num("Sum of negative ranks (W-)", out.w_minus)
        .num("Hodges-Lehmann pseudomedian", out.hodges_lehmann_pseudomedian);
    res.p_value_method = Some(if out.exact_p_used {
        curvebook_doc::RuntimePValueMethod::ExactSignedRank
    } else {
        curvebook_doc::RuntimePValueMethod::AsymptoticNormal
    });
    let hl_warn = format_hl_ci_row_and_warn(
        &mut tab,
        &mut res.checklist,
        "pseudomedian",
        out.hodges_lehmann_ci,
        out.ci_actual_confidence_percent,
        wilcoxon_max_achievable_coverage_percent(out.n_pairs),
        conf,
    );
    tab.push_num("Rank-biserial r", out.rank_biserial_r);
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!("Evaluated for the pre-specified directional alternative: {alt_label}."));
    }
    if let Some(msg) = hl_warn {
        tab.push_footnote(msg);
    }
    tab.push_footnote(
        "Zero differences follow Pratt's (1959) method: all pairs (including exact zeros) are ranked by |d|, zero-difference ranks are excluded from W+ and W-, and exact small-sample P values are used when no zero differences or ties occur (n <= 25).",
    );
    res.tabs.push(tab.build());
    push_scalar(res, "PValue", None, out.p_value);
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: idx_a,
        group_b: idx_b,
        label_a: lbl_a.to_owned(),
        label_b: lbl_b.to_owned(),
        estimate_diff: Some(out.hodges_lehmann_pseudomedian),
        raw_p_or_q: out.p_value,
        is_fdr_q: false,
        significant: out.p_value <= alpha,
    });
    res.checklist.push(checklist_item(
        "Symmetry of paired differences",
        ChecklistStatus::Info,
        Some(format!("effective pairs = {} (Pratt zero handling)", out.n_effective)),
        "Wilcoxon signed-rank assumes paired differences are symmetrically distributed around the median; exact zero differences use Pratt (1959) zero-inclusion ranking.",
    ));
}

pub(super) fn populate_ks_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &TwoSampleKsResult, fmt: SheetFormatCtx) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alpha = conf.alpha();
    res.tabs.push(
        KvTabBuilder::new("ks-two-sample", "Kolmogorov-Smirnov test", ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
            .p("P value", out.p_value, p_fmt, alpha)
            .num("Kolmogorov-Smirnov D", out.d_statistic)
            .boolean("Exact P used", out.exact_p_used)
            .build(),
    );
    res.p_value_method = Some(if out.exact_p_used {
        curvebook_doc::RuntimePValueMethod::ExactSmirnov
    } else {
        curvebook_doc::RuntimePValueMethod::AsymptoticKolmogorov
    });
    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "KSD", None, out.d_statistic);
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: idx_a,
        group_b: idx_b,
        label_a: lbl_a.to_owned(),
        label_b: lbl_b.to_owned(),
        estimate_diff: None,
        raw_p_or_q: out.p_value,
        is_fdr_q: false,
        significant: out.p_value <= conf.alpha(),
    });
    res.checklist.push(checklist_item(
        "Two-sample empirical CDF test",
        ChecklistStatus::Pass,
        Some(format!("D = {:.4}", out.d_statistic)),
        "Sensitive to differences in location, spread, and distributional shape.",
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
    for (idx, d) in out.deciles.iter().enumerate() {
        let decile_pct = (idx + 1) * 10;
        if d.excludes_zero {
            n_excluding_zero += 1;
        }
        tab.push_row(
            format!("{decile_pct}th percentile"),
            [
                num_cell(d.quantile),
                num_cell(d.group_a_quantile),
                num_cell(d.group_b_quantile),
                num_cell(d.difference),
                num_cell(d.bootstrap_se),
                num_cell(d.ci_lower),
                num_cell(d.ci_upper),
                ResultCell::Boolean(d.excludes_zero),
            ],
        );
        push_scalar(res, format!("ShiftD{decile_pct}"), None, d.difference);
    }

    tab.push_footnote(format!(
        "Doksum (1974) decile shift function comparing {lbl_a} (n = {}) minus {lbl_b} (n = {}) across deciles 0.1..=0.9 using Harrell-Davis (1982) quantiles. {pct}% simultaneous confidence band calibrated via deterministic studentized sup-t bootstrap across all 9 deciles (B = {}, seed = {}, critical value c_sim = {:.4}; Wilcox 1995; Montiel Olea & Plagborg-Møller 2019).",
        out.n_a, out.n_b, out.resamples, out.seed, out.simultaneous_critical_value
    ));
    res.tabs.push(tab.build());

    if let Some(med) = out.deciles.get(4) {
        push_scalar(res, "ShiftMedian", None, med.difference);
        push_scalar(res, "ShiftMedianSimCiLower", None, med.ci_lower);
        push_scalar(res, "ShiftMedianSimCiUpper", None, med.ci_upper);
    }
    push_scalar(res, "SimultaneousCriticalValue", None, out.simultaneous_critical_value);
    push_scalar(res, "BootstrapResamples", None, f64::from(out.resamples));
    if out.seed <= BootstrapCiSpec::MAX_SEED {
        push_scalar(res, "BootstrapSeed", None, out.seed as f64);
    }
    push_scalar(res, "N_A", None, out.n_a as f64);
    push_scalar(res, "N_B", None, out.n_b as f64);

    res.checklist.push(checklist_item(
        "Doksum decile shift function",
        ChecklistStatus::Pass,
        Some(format!("{n_excluding_zero} / 9 deciles exclude zero")),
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
        .num("Hypothetical mean", out.hypothetical_mean)
        .num("Sample mean", out.sample_mean)
        .num("Discrepancy", out.discrepancy)
        .num("t statistic", out.t_statistic)
        .num("df", out.df)
        .p("P value", out.p_value, p_fmt, conf.alpha())
        .text("Hypothesis alternative", alt_label)
        .ci(format!("{ci_lbl} CI of discrepancy"), out.ci.0, out.ci.1)
        .opt_num("Hedges' g", out.hedges_g);
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(alternative_footnote(alt_label, "0"));
    }
    res.tabs.push(tab.build());
    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "t", None, out.t_statistic);

    if let Some(raw_vals) = values {
        let (status, metric, explanation) = if out.n < 5 {
            (
                ChecklistStatus::Warn,
                Some(format!("n = {}", out.n)),
                format!("Sample size (n = {}) is too small to assess Gaussian normality reliably; assumption test is inconclusive.", out.n),
            )
        } else if let Ok(sw) = shapiro_wilk(raw_vals, conf.alpha())
            && !sw.passed
        {
            (
                ChecklistStatus::Warn,
                Some(format!("n = {}, Shapiro-Wilk W = {:.4}, p = {:.4}", out.n, sw.statistic, sw.p_value)),
                String::from("Shapiro-Wilk test indicates significant departure from Gaussian normality."),
            )
        } else {
            (
                ChecklistStatus::Pass,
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
        .num("Hypothetical geometric mean", out.hypothetical_geo_mean)
        .num("Geometric mean", out.geometric_mean)
        .num("Geometric SD factor", out.geometric_sd_factor)
        .ci(format!("{ci_lbl} CI of geometric mean"), out.geometric_mean_ci.0, out.geometric_mean_ci.1)
        .num("Geometric mean ratio (GM / Hypothetical)", out.ratio_gm_over_hypothetical)
        .ci(format!("{ci_lbl} CI of ratio"), out.ratio_ci.0, out.ratio_ci.1)
        .num("Mean of ln(Y)", out.mean_ln)
        .num("Discrepancy (ln scale)", out.discrepancy_ln)
        .ci(format!("{ci_lbl} CI of ln discrepancy"), out.ci_ln.0, out.ci_ln.1)
        .num("t statistic", out.t_statistic)
        .num("df", out.df)
        .p("P value", out.p_value, p_fmt, conf.alpha())
        .text("Hypothesis alternative", alt_label)
        .opt_num("Hedges' g (ln scale)", out.hedges_g)
        .footnote("One-sample ratio t-test evaluates Student's t on ln(Y) against ln(hypothetical geometric mean) and back-transforms the geometric mean, ratio, and asymmetric confidence intervals.");
    if alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(alternative_footnote(alt_label, "0 (and ratio 1)"));
    }
    res.tabs.push(tab.build());
    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "t", None, out.t_statistic);
    push_scalar(res, "GeometricMean", None, out.geometric_mean);
    push_scalar(res, "GeometricMeanRatio", None, out.ratio_gm_over_hypothetical);

    let logs: Vec<f64> = values.iter().map(|v| v.ln()).collect();
    let (status, metric, explanation) = if out.n < 5 {
        (
            ChecklistStatus::Warn,
            Some(format!("n = {}", out.n)),
            format!("Sample size (n = {}) is too small to assess lognormal normality reliably; assumption test is inconclusive.", out.n),
        )
    } else if let Ok(sw) = shapiro_wilk(&logs, conf.alpha())
        && !sw.passed
    {
        (
            ChecklistStatus::Warn,
            Some(format!("n = {}, Shapiro-Wilk(ln) W = {:.4}, p = {:.4}", out.n, sw.statistic, sw.p_value)),
            String::from("Shapiro-Wilk test on ln(Y) indicates significant departure from a lognormal distribution."),
        )
    } else {
        (
            ChecklistStatus::Pass,
            Some(format!("n = {}", out.n)),
            String::from("One-sample ratio t test assumes strictly positive independent observations from an approximately lognormal population."),
        )
    };
    res.checklist.push(checklist_item("One-sample lognormal assumption", status, metric, explanation));
}

pub(super) fn populate_paired_sign_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &PairedSignTestResult, fmt: SheetFormatCtx) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let pair_hdr = format!("{lbl_a} vs. {lbl_b}");
    let alt_label = two_group_rank_alt_label(out.alternative);
    let mut tab = KvTabBuilder::new("paired-sign-test", "Paired sign test", ResultTabKind::MainSummary, pair_hdr.clone())
        .p("P value", out.p_value, p_fmt, conf.alpha())
        .text("Hypothesis alternative", alt_label)
        .num("Median difference (A - B)", out.median_difference)
        .opt_ci(format!("{}% CI of median difference", conf.percent()), out.ci)
        .opt_num("Median CI actual confidence (%)", out.ci_actual_confidence_percent)
        .count("Positive differences (n+)", out.n_positive)
        .count("Negative differences (n-)", out.n_negative)
        .count("Zero ties (n0)", out.n_ties)
        .count("Effective pairs (n+ + n-)", out.n_nonzero);
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!("Evaluated for the pre-specified directional alternative: {alt_label}."));
    }
    res.tabs.push(tab.build());

    let pos_prop = if out.n_nonzero > 0 { Some((out.n_positive as f64) / (out.n_nonzero as f64)) } else { None };
    res.tabs.push(
        KvTabBuilder::new("paired-sign-diagnostics", "Paired sign test diagnostics", ResultTabKind::Diagnostics, pair_hdr)
            .count("Total matched pairs", out.n_total)
            .count("Effective non-tie pairs", out.n_nonzero)
            .count("Dropped exact zero ties", out.n_ties)
            .opt_num("Positive sign proportion", pos_prop)
            .num("Null binomial probability (p0)", 0.5)
            .build(),
    );

    push_scalar(res, "median_difference", None, out.median_difference);
    push_scalar(res, "p_value", None, out.p_value);
    push_scalar(res, "n_positive", None, out.n_positive as f64);
    push_scalar(res, "n_negative", None, out.n_negative as f64);
    push_scalar(res, "n_ties", None, out.n_ties as f64);

    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: idx_a,
        group_b: idx_b,
        label_a: lbl_a.to_owned(),
        label_b: lbl_b.to_owned(),
        estimate_diff: Some(out.median_difference),
        raw_p_or_q: out.p_value,
        is_fdr_q: false,
        significant: out.p_value <= conf.alpha(),
    });

    let status = if out.n_nonzero < 6 || out.n_ties > 0 { ChecklistStatus::Info } else { ChecklistStatus::Pass };
    res.checklist.push(checklist_item(
        "Paired sign test assumptions",
        status,
        Some(format!("n+ = {}, n- = {}, ties = {}", out.n_positive, out.n_negative, out.n_ties)),
        "Exact binomial sign test evaluates sign concordance without assuming normality or symmetry; exact zero ties are excluded from the binomial denominator.",
    ));
}

pub(super) fn populate_one_sample_w_sheet(res: &mut ResultSheet, label: &str, out: &crate::column::OneSampleWilcoxonResult, fmt: SheetFormatCtx) {
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alt_label = one_sample_wilcoxon_alt_label(out.alternative);
    let mut tab = KvTabBuilder::new("one-sample-w", "One-sample Wilcoxon test", ResultTabKind::MainSummary, label)
        .num("Hypothetical median", out.hypothetical_median)
        .num("Sample median", out.sample_median)
        .num("W statistic (W+ - W-)", out.w_stat)
        .p("P value", out.p_value, p_fmt, conf.alpha())
        .text("Hypothesis alternative", alt_label)
        .num("Hodges-Lehmann pseudomedian", out.pseudomedian_hl);
    let hl_warn = format_hl_ci_row_and_warn(
        &mut tab,
        &mut res.checklist,
        "pseudomedian",
        out.pseudomedian_ci,
        out.ci_actual_confidence_percent,
        wilcoxon_max_achievable_coverage_percent(out.n_total),
        conf,
    );
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!("Evaluated for the pre-specified directional alternative: {alt_label}."));
    }
    if let Some(msg) = hl_warn {
        tab.push_footnote(msg);
    }
    res.tabs.push(tab.build());
    res.p_value_method = Some(if out.exact_p_used {
        curvebook_doc::RuntimePValueMethod::ExactSignedRank
    } else {
        curvebook_doc::RuntimePValueMethod::AsymptoticNormal
    });
    push_scalar(res, "PValue", None, out.p_value);
    res.checklist.push(checklist_item(
        "One-sample symmetry",
        ChecklistStatus::Info,
        Some(format!("n_nonzero = {}", out.n_nonzero)),
        "One-sample Wilcoxon test assumes observations are symmetrically distributed around the population median.",
    ));
}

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

    let tab = KvTabBuilder::new("yuen-t", "Yuen's trimmed-mean t test", ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
        .p("P value", out.p_value, p_fmt, alpha)
        .text("Hypothesis alternative", alt_label)
        .text("Target estimand", "Difference of population trimmed means (mu_t,A - mu_t,B)")
        .num("Yuen t statistic", out.t_statistic)
        .num("Welch-type degrees of freedom (df)", out.df)
        .num("Trimming proportion per tail", out.trim_proportion)
        .num(format!("Trimmed mean ({lbl_a})"), out.trimmed_mean_a)
        .num(format!("Trimmed mean ({lbl_b})"), out.trimmed_mean_b)
        .num("Difference of trimmed means (A - B)", out.difference)
        .num("SE of trimmed-mean difference", out.se_difference)
        .ci(format!("{pct}% CI of trimmed-mean difference"), out.ci.0, out.ci.1)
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
        ))
        .build();
    res.tabs.push(tab);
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

    let tab = KvTabBuilder::new("paired-yuen-t", "Paired Yuen trimmed-mean t test", ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
        .p("P value", out.p_value, p_fmt, alpha)
        .text("Hypothesis alternative", alt_label)
        .text("Target estimand", estimand_label)
        .num("Paired Yuen t statistic", out.t_statistic)
        .num("Degrees of freedom (df)", out.df)
        .num("Trimming proportion per tail", out.trim_proportion)
        .num("Trimmed-mean contrast estimate", out.estimate)
        .num("SE of estimate", out.se_estimate)
        .ci(format!("{pct}% CI of trimmed-mean contrast"), out.ci.0, out.ci.1)
        .num(format!("Marginal trimmed mean ({lbl_a})"), out.trimmed_mean_a)
        .num(format!("Marginal trimmed mean ({lbl_b})"), out.trimmed_mean_b)
        .num("Winsorized SD of paired contrast", out.winsorized_sd_diff)
        .num("Values trimmed per tail", out.trimmed_per_tail as f64)
        .num("Effective pairs after trimming (h)", out.effective_n as f64)
        .num("Number of pairs (n)", out.n_pairs as f64)
        .footnote(format!(
            "Paired Yuen trimmed-mean t test (Wilcox 2017, §5.9) targets the {estimand_label} (not arithmetic means) with {trim_pct:.1}% trimmed from each tail ({} trimmed per tail out of {} pairs, effective h = {}, df = {}).",
            out.trimmed_per_tail, out.n_pairs, out.effective_n, out.df
        ))
        .build();
    res.tabs.push(tab);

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
