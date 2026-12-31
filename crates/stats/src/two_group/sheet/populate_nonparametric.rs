use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{ChecklistItem, ChecklistStatus, PairwiseComparisonRecord, ResultSheet, ResultTabKind, TwoGroupSpec};
use curvebook_math::{ConfidenceLevel, SafeClamp};

use super::super::nonparametric::{
    BRUNNER_MUNZEL_DEFAULT_PERMUTATIONS, BRUNNER_MUNZEL_DEFAULT_SEED, BrunnerMunzelPMethod, BrunnerMunzelResult, MannWhitneyResult,
    PairedSignTestResult, TwoSampleKsResult, WilcoxonMatchedResult,
};
use super::{GroupPairMeta, SheetFormatCtx};
use crate::column::wilcoxon_max_achievable_coverage_percent;
use crate::common::{KvTabBuilder, append_small_sample_note, checklist_item, push_scalar};
use crate::exact_min_p::{
    attach_kv_unreachable_alpha_note, build_mc_permutation_unreachable_alpha_note, exact_min_p_mann_whitney, exact_min_p_sign_test,
    exact_min_p_signed_rank, exact_min_p_two_sample_ks,
};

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

fn mann_whitney_max_achievable_coverage_percent(na: usize, nb: usize) -> Option<f64> {
    if na >= 1 && nb >= 1 && na <= 30 && nb <= 30 {
        let (n1, n2) = if na <= nb { (na, nb) } else { (nb, na) };
        let mut total_ways = 1_u128;
        for k in 1..=n1 {
            total_ways = total_ways * ((n2 + k) as u128) / (k as u128);
        }
        Some(100.0 * (1.0 - 2.0 / (total_ways as f64)).clamp_or_lo(0.0, 1.0))
    } else {
        None
    }
}

pub(super) fn populate_mann_whitney_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &MannWhitneyResult, fmt: SheetFormatCtx) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alpha = conf.alpha();
    let alt_label = two_group_rank_alt_label(out.alternative);
    let mut tab = KvTabBuilder::new("mann-whitney", "Mann-Whitney test", ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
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
    let pct = conf.percent();
    tab.push_num("Cliff's delta (dominance)", out.cliffs_delta)
        .push_opt_ci(format!("{pct}% CI of Cliff's delta"), out.cliffs_delta_ci)
        .push_num("Rank-biserial r (= Cliff's delta)", out.rank_biserial_r)
        .push_num("Mann-Whitney U", out.u_min)
        .push_p("P value", out.p_value, p_fmt, alpha)
        .push_boolean("Exact P used", out.exact_p_used)
        .push_text("Hypothesis alternative", alt_label);
    if out.hodges_lehmann_ci.is_none() && out.n_a + out.n_b >= 4 {
        tab.push_footnote(
            "Hodges-Lehmann confidence interval is omitted because pairwise differences have zero spread (constant or heavily tied groups).",
        );
    }
    if out.cliffs_delta_ci.is_none() {
        tab.push_footnote(
            "Asymptotic Cliff's delta CI (Cliff 1996) is omitted because group sizes are < 2, groups are completely separated (|delta| = 1), or all observations are tied.",
        );
    }
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!("Evaluated for the pre-specified directional alternative: {alt_label}."));
    }
    if let Some(msg) = hl_warn {
        tab.push_footnote(msg);
    }
    if out.exact_p_used {
        attach_kv_unreachable_alpha_note(&mut tab, &mut res.checklist, exact_min_p_mann_whitney(out.n_a, out.n_b, out.alternative), alpha);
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
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    append_small_sample_note(&mut res.checklist, &[out.n_a, out.n_b], "per group");
    res.checklist.push(checklist_item(
        "Nonparametric rank comparison",
        ChecklistStatus::Info,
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
        .num("Relative effect (p_hat = P(A < B) + 0.5*P(A = B))", out.relative_effect)
        .num("SE of relative effect", out.se_p_hat)
        .opt_ci(format!("{pct}% CI of relative effect"), if out.all_tied { None } else { Some(out.relative_effect_ci) })
        .num("Brunner-Munzel W", out.statistic)
        .num("Degrees of freedom (df)", out.df)
        .p("P value", out.p_value, p_fmt, alpha)
        .text("Hypothesis alternative", alt_label)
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
        tab.push_footnote(
            "All observations across both groups are identical (p_hat = 0.5, W = 0, P = 1); the confidence interval for relative effect is omitted because SE = 0.",
        );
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
            attach_kv_unreachable_alpha_note(&mut tab, &mut res.checklist, exact_min_p_mann_whitney(out.n_a, out.n_b, out.alternative), alpha);
        } else {
            let seed_txt = out.permutation_seed.map_or_else(String::new, |s| format!(" (seed = {s})"));
            tab.push_footnote(format!(
                "Studentized permutation P value (Neubert & Brunner 2007) computed via {eval_n} seeded Monte Carlo permutations{seed_txt} using (count + 1) / (B + 1)."
            ));
            if let Some((footnote, item)) = build_mc_permutation_unreachable_alpha_note(eval_n, alpha) {
                tab.push_footnote(footnote);
                res.checklist.push(item);
            }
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
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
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
    append_small_sample_note(&mut res.checklist, &[out.n_a, out.n_b], "per group");
    res.checklist.push(checklist_item(
        "Nonparametric rank comparison (unequal variances)",
        ChecklistStatus::Info,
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
        .num("Hodges-Lehmann pseudomedian", out.hodges_lehmann_pseudomedian);
    res.p_value_method = Some(if out.exact_p_used {
        curvebook_doc::RuntimePValueMethod::ExactSignedRank
    } else {
        curvebook_doc::RuntimePValueMethod::AsymptoticNormal
    });
    let hl_warn = format_hl_ci_row_and_warn(
        &mut tab,
        &mut res.checklist,
        "pseudomedian (assumes symmetric differences)",
        out.hodges_lehmann_ci,
        out.ci_actual_confidence_percent,
        wilcoxon_max_achievable_coverage_percent(out.n_pairs),
        conf,
    );
    tab.push_num("Median of paired differences", out.sample_median_diff)
        .push_num("Rank-biserial r (descriptive)", out.rank_biserial_r)
        .push_num("Sum of positive ranks (W+)", out.w_plus)
        .push_num("Sum of negative ranks (W-)", out.w_minus)
        .push_p("P value", out.p_value, p_fmt, alpha)
        .push_boolean("Exact P used", out.exact_p_used)
        .push_text("Hypothesis alternative", alt_label);
    if out.hodges_lehmann_ci.is_none() && out.n_pairs >= 4 {
        tab.push_footnote(
            "Hodges-Lehmann pseudomedian confidence interval is omitted because paired differences have zero spread (constant or heavily tied differences).",
        );
    }
    tab.push_footnote(
        "Paired rank-biserial r = (W+ - W-) / (W+ + W-) is reported as a descriptive rank-sum supplement; inferential uncertainty is provided by the Hodges-Lehmann pseudomedian CI.",
    );
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!("Evaluated for the pre-specified directional alternative: {alt_label}."));
    }
    if let Some(msg) = hl_warn {
        tab.push_footnote(msg);
    }
    if out.exact_p_used {
        attach_kv_unreachable_alpha_note(&mut tab, &mut res.checklist, exact_min_p_signed_rank(out.n_effective, out.alternative), alpha);
    }
    tab.push_footnote(
        "Hodges-Lehmann pseudomedian and its confidence interval assume that paired differences are symmetrically distributed around the population median; the sample median of paired differences is reported separately as a descriptive summary (Weissgerber et al., 2015).",
    );
    tab.push_footnote(
        "Zero differences follow Pratt's (1959) method: all pairs (including exact zeros) are ranked by |d|, zero-difference ranks are excluded from W+ and W-, and exact small-sample P values are used when no zero differences or ties occur (n <= 25).",
    );
    res.tabs.push(tab.build());
    push_scalar(res, "PValue", None, out.p_value);
    push_scalar(res, "MedianOfPairedDifferences", None, out.sample_median_diff);
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: idx_a,
        group_b: idx_b,
        label_a: lbl_a.to_owned(),
        label_b: lbl_b.to_owned(),
        estimate_diff: Some(out.hodges_lehmann_pseudomedian),
        raw_p_or_q: out.p_value,
        is_fdr_q: false,
        significant: out.p_value <= alpha,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    append_small_sample_note(&mut res.checklist, &[out.n_pairs], "pairs");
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
    let mut tab = KvTabBuilder::new("ks-two-sample", "Kolmogorov-Smirnov test", ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
        .p("P value", out.p_value, p_fmt, alpha)
        .num("Kolmogorov-Smirnov D", out.d_statistic)
        .boolean("Exact P used", out.exact_p_used);
    if out.exact_p_used {
        attach_kv_unreachable_alpha_note(&mut tab, &mut res.checklist, exact_min_p_two_sample_ks(out.n_a, out.n_b), alpha);
    }
    res.tabs.push(tab.build());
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
        significant: out.p_value <= alpha,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    append_small_sample_note(&mut res.checklist, &[out.n_a, out.n_b], "per group");
    res.checklist.push(checklist_item(
        "Two-sample empirical CDF test",
        ChecklistStatus::Info,
        Some(format!("D = {:.4}", out.d_statistic)),
        "Sensitive to differences in location, spread, and distributional shape.",
    ));
}

pub(super) fn populate_paired_sign_sheet(res: &mut ResultSheet, pair: GroupPairMeta<'_>, out: &PairedSignTestResult, fmt: SheetFormatCtx) {
    let GroupPairMeta { idx_a, idx_b, lbl_a, lbl_b } = pair;
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alpha = conf.alpha();
    let pair_hdr = format!("{lbl_a} vs. {lbl_b}");
    let alt_label = two_group_rank_alt_label(out.alternative);
    let mut tab = KvTabBuilder::new("paired-sign-test", "Paired sign test", ResultTabKind::MainSummary, pair_hdr.clone())
        .num("Median difference (A - B)", out.median_difference)
        .opt_ci(format!("{}% CI of median difference", conf.percent()), out.ci)
        .opt_num("Median CI actual confidence (%)", out.ci_actual_confidence_percent)
        .count("Positive differences (n+)", out.n_positive)
        .count("Negative differences (n-)", out.n_negative)
        .count("Zero ties (n0)", out.n_ties)
        .count("Effective pairs (n+ + n-)", out.n_nonzero)
        .p("P value", out.p_value, p_fmt, alpha)
        .text("Hypothesis alternative", alt_label);
    if out.ci.is_none() && out.n_total >= 3 {
        tab.push_footnote(
            "Median difference confidence interval is omitted because paired differences have zero spread (constant or heavily tied differences).",
        );
    }
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!("Evaluated for the pre-specified directional alternative: {alt_label}."));
    }
    attach_kv_unreachable_alpha_note(&mut tab, &mut res.checklist, exact_min_p_sign_test(out.n_nonzero, out.alternative), alpha);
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
        significant: out.p_value <= alpha,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });

    append_small_sample_note(&mut res.checklist, &[out.n_total], "pairs");
    res.checklist.push(checklist_item(
        "Paired sign test assumptions",
        ChecklistStatus::Info,
        Some(format!("n+ = {}, n- = {}, ties = {}", out.n_positive, out.n_negative, out.n_ties)),
        "Exact binomial sign test evaluates sign concordance without assuming normality or symmetry; exact zero ties are excluded from the binomial denominator.",
    ));
}

pub(super) fn populate_one_sample_w_sheet(res: &mut ResultSheet, label: &str, out: &crate::column::OneSampleWilcoxonResult, fmt: SheetFormatCtx) {
    let SheetFormatCtx { conf, p_fmt } = fmt;
    let alpha = conf.alpha();
    let alt_label = one_sample_wilcoxon_alt_label(out.alternative);
    let mut tab = KvTabBuilder::new("one-sample-w", "One-sample Wilcoxon test", ResultTabKind::MainSummary, label)
        .num("Hodges-Lehmann pseudomedian", out.pseudomedian_hl);
    let hl_warn = format_hl_ci_row_and_warn(
        &mut tab,
        &mut res.checklist,
        "pseudomedian (assumes symmetry)",
        out.pseudomedian_ci,
        out.ci_actual_confidence_percent,
        wilcoxon_max_achievable_coverage_percent(out.n_total),
        conf,
    );
    tab.push_num("Sample median", out.sample_median)
        .push_num("Hypothetical median", out.hypothetical_median)
        .push_num("W statistic (W+ - W-)", out.w_stat)
        .push_p("P value", out.p_value, p_fmt, alpha)
        .push_text("Hypothesis alternative", alt_label);
    if out.alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!("Evaluated for the pre-specified directional alternative: {alt_label}."));
    }
    if let Some(msg) = hl_warn {
        tab.push_footnote(msg);
    }
    if out.exact_p_used {
        attach_kv_unreachable_alpha_note(&mut tab, &mut res.checklist, exact_min_p_signed_rank(out.n_nonzero, out.alternative), alpha);
    }
    if out.pseudomedian_ci.is_none() && out.n_total >= 4 {
        tab.push_footnote(
            "Hodges-Lehmann pseudomedian confidence interval is omitted because observations have zero spread (constant or heavily tied values).",
        );
    }
    tab.push_footnote(
        "Hodges-Lehmann pseudomedian and its confidence interval assume that observations are symmetrically distributed around the population median.",
    );
    res.tabs.push(tab.build());
    res.p_value_method = Some(if out.exact_p_used {
        curvebook_doc::RuntimePValueMethod::ExactSignedRank
    } else {
        curvebook_doc::RuntimePValueMethod::AsymptoticNormal
    });
    push_scalar(res, "PValue", None, out.p_value);
    append_small_sample_note(&mut res.checklist, &[out.n_total], "observations");
    res.checklist.push(checklist_item(
        "One-sample symmetry",
        ChecklistStatus::Info,
        Some(format!("n_nonzero = {}", out.n_nonzero)),
        "One-sample Wilcoxon test assumes observations are symmetrically distributed around the population median.",
    ));
}
