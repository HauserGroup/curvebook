//! Two-group, multiple-row-test, and non-ANOVA multiplicity narratives.

use curvebook_doc::{
    DataSheet, EquivalenceBoundsUnit, LognormalRowTestMode, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, ResultCell, ResultSheet,
    ResultStatus, RuntimePValueMethod, TableArchetype, TwoGroupMethod, TwoGroupSpec,
};

use super::super::{ReportBlock, TextRun, code, column_title_at, format_exact_float, plain};
use super::correlation::{describe_multiplicity_runs, effective_multiplicity_spec};

fn result_has_metric_row(res: &ResultSheet, tab_id: Option<&str>, row_needles: &[&str]) -> bool {
    res.tabs.iter().filter(|t| tab_id.is_none_or(|id| t.id == id)).any(|tab| {
        tab.row_labels.iter().any(|label| {
            let lower = label.to_ascii_lowercase();
            row_needles.iter().any(|needle| lower.contains(needle))
        })
    })
}

fn result_has_finite_metric_row(res: &ResultSheet, tab_id: Option<&str>, row_needles: &[&str]) -> bool {
    res.tabs.iter().filter(|t| tab_id.is_none_or(|id| t.id == id)).any(|tab| {
        tab.row_labels.iter().zip(tab.rows.iter()).any(|(label, row)| {
            let lower = label.to_ascii_lowercase();
            row_needles.iter().any(|needle| lower.contains(needle))
                && row.iter().any(|cell| matches!(cell, ResultCell::Number { value, .. } if value.is_finite()))
        })
    })
}

fn brunner_munzel_permutation_info(res: &ResultSheet) -> Option<(bool, u64, Option<u64>)> {
    match res.runtime_p_value_method()? {
        RuntimePValueMethod::ExactPermutation { evaluations } => Some((true, *evaluations, None)),
        RuntimePValueMethod::MonteCarloPermutation { evaluations, seed } => Some((false, *evaluations, *seed)),
        _ => None,
    }
}

fn resolve_two_group_labels(s: &TwoGroupSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> (String, String) {
    // The result counts groups in its stored order, which a later reordering of the levels leaves alone.
    let numbered = res.analysis.level_numbering.iter().find(|n| s.mv_group_column.is_some_and(|g| n.columns == [g]));
    let (a, b) = if let Some((a, b)) = numbered.and_then(|n| n.label(0).zip(n.label(1))) {
        (a, b)
    } else if let (Some(ds), Some(g)) = (source_ds, s.mv_group_column) {
        let mut levels = Vec::new();
        if let TableArchetype::MultipleVariables(mv) = &ds.archetype
            && let Some(var) = mv.variables.get(g)
        {
            for lvl in var.ordered_levels() {
                if lvl.included_count > 0 {
                    levels.push(lvl.level);
                }
            }
        }
        if let (Some(a), Some(b)) = (levels.first(), levels.get(1)) { (a.clone(), b.clone()) } else { (String::from("A"), String::from("B")) }
    } else if let Some(ds) = source_ds {
        let sel = &res.analysis.selected_data_sets;
        let idx0 = sel.first().copied().unwrap_or(0);
        let idx1 = sel.get(1).copied().unwrap_or(1);
        let t0 = match &ds.archetype {
            TableArchetype::Column(c) => c.data_sets.get(idx0).map(|d| d.title.trim().to_owned()),
            _ => None,
        }
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| String::from("A"));
        let t1 = match &ds.archetype {
            TableArchetype::Column(c) => c.data_sets.get(idx1).map(|d| d.title.trim().to_owned()),
            _ => None,
        }
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| String::from("B"));
        (t0, t1)
    } else {
        (String::from("A"), String::from("B"))
    };
    match s.effective_difference_direction() {
        curvebook_doc::DifferenceDirection::FirstMinusSecond => (a, b),
        curvebook_doc::DifferenceDirection::SecondMinusFirst => (b, a),
    }
}

fn two_group_tail_text(s: &TwoGroupSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> String {
    use curvebook_doc::analysis::AlternativeHypothesis;

    let alt = s.effective_alternative();
    let (lhs, rhs) = resolve_two_group_labels(s, res, source_ds);
    let two_sided_rank = matches!(alt, AlternativeHypothesis::TwoSided);
    match s.method {
        TwoGroupMethod::KolmogorovSmirnov => {
            if two_sided_rank {
                String::from("two-tailed")
            } else {
                String::from("two-tailed (the two-sample Kolmogorov-Smirnov test always evaluates a two-sided D statistic)")
            }
        }
        TwoGroupMethod::BrunnerMunzel => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => format!("one-sided (pre-specified alternative: p = P({lhs} < {rhs}) + 0.5*P({lhs} = {rhs}) > 0.5)"),
            AlternativeHypothesis::Less => format!("one-sided (pre-specified alternative: p = P({lhs} < {rhs}) + 0.5*P({lhs} = {rhs}) < 0.5)"),
        },
        TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => format!("one-sided (pre-specified alternative: mean({lhs}) - mean({rhs}) > 0)"),
            AlternativeHypothesis::Less => format!("one-sided (pre-specified alternative: mean({lhs}) - mean({rhs}) < 0)"),
        },
        TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => {
                format!("one-sided (pre-specified alternative: geometric mean ratio {lhs} / {rhs} > 1, ln {lhs} - ln {rhs} > 0)")
            }
            AlternativeHypothesis::Less => {
                format!("one-sided (pre-specified alternative: geometric mean ratio {lhs} / {rhs} < 1, ln {lhs} - ln {rhs} < 0)")
            }
        },
        TwoGroupMethod::YuenT => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => format!("one-sided (pre-specified alternative: trimmed_mean({lhs}) - trimmed_mean({rhs}) > 0)"),
            AlternativeHypothesis::Less => format!("one-sided (pre-specified alternative: trimmed_mean({lhs}) - trimmed_mean({rhs}) < 0)"),
        },
        TwoGroupMethod::PairedYuenT => match (s.paired_trimmed_estimand, alt) {
            (_, AlternativeHypothesis::TwoSided) => String::from("two-sided"),
            (curvebook_doc::PairedTrimmedEstimand::WithinPairDifferences, AlternativeHypothesis::Greater) => {
                format!("one-sided (pre-specified alternative: trimmed mean of within-pair differences ({lhs} - {rhs}) > 0)")
            }
            (curvebook_doc::PairedTrimmedEstimand::WithinPairDifferences, AlternativeHypothesis::Less) => {
                format!("one-sided (pre-specified alternative: trimmed mean of within-pair differences ({lhs} - {rhs}) < 0)")
            }
            (curvebook_doc::PairedTrimmedEstimand::MarginalTrimmedMeans, AlternativeHypothesis::Greater) => {
                format!("one-sided (pre-specified alternative: difference of marginal trimmed means (trimmed_mean({lhs}) - trimmed_mean({rhs})) > 0)")
            }
            (curvebook_doc::PairedTrimmedEstimand::MarginalTrimmedMeans, AlternativeHypothesis::Less) => {
                format!("one-sided (pre-specified alternative: difference of marginal trimmed means (trimmed_mean({lhs}) - trimmed_mean({rhs})) < 0)")
            }
        },
        TwoGroupMethod::PairedT => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => format!("one-sided (pre-specified alternative: mean paired difference ({lhs} - {rhs}) > 0)"),
            AlternativeHypothesis::Less => format!("one-sided (pre-specified alternative: mean paired difference ({lhs} - {rhs}) < 0)"),
        },
        TwoGroupMethod::RatioPairedT => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => {
                format!("one-sided (pre-specified alternative: geometric mean paired ratio ({lhs} / {rhs}) > 1, ln({lhs} / {rhs}) > 0)")
            }
            AlternativeHypothesis::Less => {
                format!("one-sided (pre-specified alternative: geometric mean paired ratio ({lhs} / {rhs}) < 1, ln({lhs} / {rhs}) < 0)")
            }
        },
        TwoGroupMethod::OneSampleT { hypothetical } => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => format!("one-sided (pre-specified alternative: mean > {})", format_exact_float(hypothetical)),
            AlternativeHypothesis::Less => format!("one-sided (pre-specified alternative: mean < {})", format_exact_float(hypothetical)),
        },
        TwoGroupMethod::OneSampleRatioT { hypothetical } => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => {
                format!("one-sided (pre-specified alternative: geometric mean > {})", format_exact_float(hypothetical))
            }
            AlternativeHypothesis::Less => {
                format!("one-sided (pre-specified alternative: geometric mean < {})", format_exact_float(hypothetical))
            }
        },
        TwoGroupMethod::MannWhitneyU | TwoGroupMethod::WilcoxonSignedRank | TwoGroupMethod::PairedSignTest => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => format!("one-sided (pre-specified alternative: {lhs} > {rhs})"),
            AlternativeHypothesis::Less => format!("one-sided (pre-specified alternative: {lhs} < {rhs})"),
        },
        TwoGroupMethod::OneSampleWilcoxon { hypothetical } => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => format!("one-sided (pre-specified alternative: median > {})", format_exact_float(hypothetical)),
            AlternativeHypothesis::Less => format!("one-sided (pre-specified alternative: median < {})", format_exact_float(hypothetical)),
        },
        TwoGroupMethod::ShiftFunction => String::from("two-sided (simultaneous across deciles 0.1 to 0.9)"),
    }
}

fn describe_yuen_unpaired(s: &TwoGroupSpec, res: &ResultSheet) -> String {
    let up_to_date = res.is_computed_readable();
    let trim_prop = if up_to_date {
        res.scalars.iter().find(|sc| sc.key == "TrimProportion").map_or(s.trim_proportion, |sc| sc.value)
    } else {
        s.trim_proportion
    };
    let trim_pct = format_exact_float(trim_prop * 100.0);
    let trim_counts: Vec<usize> = if up_to_date {
        res.scalars.iter().filter(|sc| sc.key == "TrimmedPerTail").map(|sc| sc.value.round() as usize).collect()
    } else {
        Vec::new()
    };
    let counts_clause = if let [g_a, g_b, ..] = trim_counts.as_slice() {
        format!(" ({g_a} value(s) trimmed from each tail in group A and {g_b} value(s) from each tail in group B)")
    } else {
        String::new()
    };
    format!(
        "Yuen's unpaired trimmed-mean t-test with Welch-type degrees of freedom and Winsorized variances (Yuen, 1974; Wilcox, 2017) compared trimmed population means (not arithmetic means) using {trim_pct}% trimming per tail{counts_clause}."
    )
}

fn describe_yuen_paired(s: &TwoGroupSpec, res: &ResultSheet) -> String {
    let up_to_date = res.is_computed_readable();
    let trim_prop = if up_to_date {
        res.scalars.iter().find(|sc| sc.key == "TrimProportion").map_or(s.trim_proportion, |sc| sc.value)
    } else {
        s.trim_proportion
    };
    let trim_pct = format_exact_float(trim_prop * 100.0);
    let estimand = if up_to_date {
        match res.scalars.iter().find(|sc| sc.key == "PairedTrimmedEstimandCode").map(|sc| sc.value.round() as i64) {
            Some(1) => curvebook_doc::PairedTrimmedEstimand::MarginalTrimmedMeans,
            Some(0) => curvebook_doc::PairedTrimmedEstimand::WithinPairDifferences,
            _ => s.paired_trimmed_estimand,
        }
    } else {
        s.paired_trimmed_estimand
    };
    let estimand_desc = match estimand {
        curvebook_doc::PairedTrimmedEstimand::WithinPairDifferences => "the trimmed mean of within-pair differences",
        curvebook_doc::PairedTrimmedEstimand::MarginalTrimmedMeans => "the difference between marginal trimmed population means",
    };
    let counts_clause = if up_to_date && let Some(g) = res.scalars.iter().find(|sc| sc.key == "TrimmedPerTail").map(|sc| sc.value.round() as usize) {
        if let Some(n_pairs) = res.scalars.iter().find(|sc| sc.key == "NPairs").map(|sc| sc.value.round() as usize) {
            format!(" ({g} value(s) trimmed from each tail out of {n_pairs} pairs)")
        } else {
            format!(" ({g} value(s) trimmed from each tail)")
        }
    } else {
        String::new()
    };
    format!(
        "A paired Yuen trimmed-mean t-test (Wilcox, 2017) compared trimmed population parameters (not arithmetic means), targeting {estimand_desc} with {trim_pct}% trimming per tail{counts_clause}."
    )
}

fn one_sample_family_size(s: &TwoGroupSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> usize {
    if !s.method.is_one_sample() {
        return 1;
    }
    if res.is_computed_readable() {
        res.scalars
            .iter()
            .find(|sc| sc.key == "MultiplicityFamilySize")
            .map(|sc| sc.value.round() as usize)
            .unwrap_or_else(|| res.tabs.first().map_or(1, |t| t.column_headers.len()))
    } else if !res.analysis.selected_data_sets.is_empty() {
        res.analysis.selected_data_sets.len()
    } else if let Some(ds) = source_ds {
        match &ds.archetype {
            TableArchetype::Column(_) | TableArchetype::MultipleVariables(_) => 1,
            _ => ds.archetype.column_count().max(1),
        }
    } else {
        1
    }
}

fn one_sample_primary_column_label(s: &TwoGroupSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> String {
    if res.is_computed_readable()
        && let Some(lbl) = res.tabs.first().and_then(|t| t.column_headers.first()).map(|h| h.trim()).filter(|h| !h.is_empty())
    {
        return lbl.to_owned();
    }
    let first_col = s.mv_response_column.or_else(|| res.analysis.selected_data_sets.first().copied()).unwrap_or(0);
    column_title_at(source_ds, first_col)
}

fn append_one_sample_multiplicity_runs(s: &TwoGroupSpec, res: &ResultSheet, source_ds: Option<&DataSheet>, runs: &mut Vec<TextRun>) {
    let family_size = one_sample_family_size(s, res, source_ds);
    if family_size < 2 {
        return;
    }
    runs.push(plain(format!(" Across the family of {family_size} columns tested simultaneously: ")));
    let eff_mult = effective_multiplicity_spec(&s.multiplicity, res);
    runs.extend(describe_non_anova_multiplicity_runs(
        &eff_mult,
        "P values were left unadjusted across columns (no multiplicity correction applied).",
        "P values were left unadjusted across columns (no multiplicity correction applied).",
        matches!(res.status, ResultStatus::Failed { .. })
            .then_some("The requested ANOVA-only post-hoc procedure is not valid for raw one-sample P-value adjustment."),
    ));
    runs.push(plain(" Per-column confidence intervals remain marginal (single-column coverage, unadjusted for multiplicity)."));
}

fn describe_two_group_method_sentence(s: &TwoGroupSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> String {
    let levene_reported = source_ds.is_none_or(|ds| match &ds.archetype {
        TableArchetype::Column(t) => !t.subcolumn_mode.is_pre_summarized(),
        TableArchetype::Grouped(t) => !t.subcolumn_mode.is_pre_summarized(),
        TableArchetype::Xy(t) => !t.y_subcolumn_mode.is_pre_summarized(),
        _ => true,
    }) && !res.checklist.iter().any(|c| c.assumption == "Pre-summarized input mode")
        || res.checklist.iter().any(|c| c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("Levene")));
    match s.method {
        TwoGroupMethod::UnpairedT => {
            if levene_reported {
                String::from(
                    "An unpaired Student's t-test assuming equal population variances was performed, accompanied by an F-test and Levene's median test for variance homogeneity.",
                )
            } else {
                String::from(
                    "An unpaired Student's t-test assuming equal population variances was performed on pre-summarized group moments, accompanied by an F-test for variance homogeneity.",
                )
            }
        }
        TwoGroupMethod::WelchT => String::from(
            "Welch's unequal-variance t-test with Welch-Satterthwaite effective degrees of freedom was performed without assuming equal group variances.",
        ),
        TwoGroupMethod::PairedT => String::from(
            "A paired Student's t-test was performed on within-subject paired differences, with pairing effectiveness evaluated via Pearson correlation r.",
        ),
        TwoGroupMethod::RatioPairedT => String::from(
            "A ratio paired t-test was performed on natural-logarithm-transformed within-pair ratios, with results back-transformed to the geometric mean ratio and its confidence interval.",
        ),
        TwoGroupMethod::LognormalUnpairedT => String::from(
            "An unpaired lognormal t-test was performed on natural-logarithm-transformed observations, yielding the geometric mean ratio and corresponding confidence interval.",
        ),
        TwoGroupMethod::MannWhitneyU => {
            let p_clause = match res.runtime_p_value_method() {
                Some(RuntimePValueMethod::ExactConditionalPermutation) => " (exact conditional permutation P value)",
                Some(RuntimePValueMethod::AsymptoticNormal) => " (tie- and continuity-corrected asymptotic normal P-value approximation)",
                _ => "",
            };
            format!(
                "A nonparametric two-sample Mann-Whitney U rank-sum test{p_clause} was performed with Hodges-Lehmann median difference estimation and rank-biserial / Cliff's delta effect sizes."
            )
        }
        TwoGroupMethod::BrunnerMunzel => {
            if s.permutation_p {
                let perm_clause = match brunner_munzel_permutation_info(res) {
                    Some((true, eval_n, _)) => format!("exact enumeration over all {eval_n} group splits"),
                    Some((false, eval_n, runtime_seed)) => match runtime_seed.or(s.permutation_seed) {
                        Some(seed) => format!("{eval_n} seeded Monte Carlo permutations, seed {seed}"),
                        None => format!("{eval_n} seeded Monte Carlo permutations"),
                    },
                    None => {
                        let n_perm = s.permutation_count.unwrap_or(curvebook_stats::two_group::BRUNNER_MUNZEL_DEFAULT_PERMUTATIONS);
                        match s.permutation_seed {
                            Some(seed) => format!("up to {n_perm} permutations, seed {seed}"),
                            None => format!("up to {n_perm} permutations"),
                        }
                    }
                };
                format!(
                    "A nonparametric two-sample Brunner-Munzel rank test allowing unequal variances and distribution shapes (Brunner & Munzel, 2000) was performed with a studentized permutation P value (Neubert & Brunner, 2007; {perm_clause}) and relative effect p_hat = P(A < B) + 0.5*P(A = B)."
                )
            } else {
                String::from(
                    "A nonparametric two-sample Brunner-Munzel rank test allowing unequal variances and distribution shapes (Brunner & Munzel, 2000) was performed with Satterthwaite Student-t approximation and relative effect p_hat = P(A < B) + 0.5*P(A = B).",
                )
            }
        }
        TwoGroupMethod::WilcoxonSignedRank => {
            let p_clause = match res.runtime_p_value_method() {
                Some(RuntimePValueMethod::ExactSignedRank) => " (exact signed-rank P value)",
                Some(RuntimePValueMethod::AsymptoticNormal) => " (tie- and continuity-corrected asymptotic normal P-value approximation)",
                _ => "",
            };
            let rb_clause = if !res.is_computed_readable() || result_has_finite_metric_row(res, Some("wilcoxon-paired"), &["rank-biserial"]) {
                " and descriptive rank-biserial correlation (r)"
            } else {
                ""
            };
            format!(
                "A nonparametric Wilcoxon matched-pairs signed-rank test{p_clause} was performed on paired differences with Hodges-Lehmann pseudomedian estimation{rb_clause}."
            )
        }
        TwoGroupMethod::KolmogorovSmirnov => {
            let p_clause = match res.runtime_p_value_method() {
                Some(RuntimePValueMethod::ExactSmirnov) => " (exact two-sample Smirnov P value)",
                Some(RuntimePValueMethod::AsymptoticKolmogorov) => " (asymptotic Kolmogorov P-value approximation)",
                _ => "",
            };
            format!("A two-sample Kolmogorov-Smirnov test{p_clause} was performed on empirical cumulative distributions (D statistic).")
        }
        TwoGroupMethod::OneSampleT { hypothetical } => format!(
            "A one-sample Student's t-test compared the observed sample mean against the hypothetical reference value {}.",
            format_exact_float(hypothetical)
        ),
        TwoGroupMethod::OneSampleWilcoxon { hypothetical } => {
            let p_clause = match res.runtime_p_value_method() {
                Some(RuntimePValueMethod::ExactSignedRank) => " (exact signed-rank P value)",
                Some(RuntimePValueMethod::AsymptoticNormal) => " (tie- and continuity-corrected asymptotic normal P-value approximation)",
                Some(RuntimePValueMethod::MixedExactAndAsymptotic) => {
                    " (exact signed-rank P values for small untied columns and tie-/continuity-corrected asymptotic normal approximations for remaining columns)"
                }
                _ => "",
            };
            let hl_clause =
                if !res.is_computed_readable() || result_has_finite_metric_row(res, Some("one-sample-w"), &["hodges-lehmann", "hl pseudomedian"]) {
                    " with Hodges-Lehmann pseudomedian estimation"
                } else {
                    ""
                };
            format!(
                "A one-sample Wilcoxon signed-rank test{p_clause} compared the observed sample median against the hypothetical reference median {}{hl_clause}.",
                format_exact_float(hypothetical)
            )
        }
        TwoGroupMethod::PairedSignTest => String::from(
            "An exact two-sample paired sign test evaluated positive versus negative within-pair differences against a binomial null proportion of 0.5 and reported the median difference with an exact order-statistic confidence interval (excluding zero-difference ties from the binomial trial count).",
        ),
        TwoGroupMethod::OneSampleRatioT { hypothetical } => format!(
            "A one-sample ratio t-test evaluated natural-logarithm-transformed ratios relative to hypothetical geometric mean {}, reporting the back-transformed geometric mean ratio and confidence interval.",
            format_exact_float(hypothetical)
        ),
        TwoGroupMethod::LognormalWelchT => String::from(
            "An unpaired Welch lognormal t-test was performed on natural-logarithm-transformed observations with Welch-Satterthwaite degrees of freedom, reporting the back-transformed geometric mean ratio and confidence interval.",
        ),
        TwoGroupMethod::ShiftFunction => {
            let default_boot = s.bootstrap_ci.unwrap_or_default();
            let b_count = if res.is_computed_readable() {
                res.scalars.iter().find(|sc| sc.key == "BootstrapResamples").map_or(default_boot.resamples, |sc| sc.value as u32)
            } else {
                default_boot.resamples
            };
            let seed = if res.is_computed_readable() {
                res.scalars.iter().find(|sc| sc.key == "BootstrapSeed").map_or(default_boot.seed, |sc| sc.value as u64)
            } else {
                default_boot.seed
            };
            let crit_clause = if res.is_computed_readable() {
                res.scalars
                    .iter()
                    .find(|sc| sc.key == "SimultaneousCriticalValue")
                    .map_or_else(String::new, |sc| format!(", critical value c_sim = {:.4}", sc.value))
            } else {
                String::new()
            };
            let pct = res.analysis.confidence_level.percent();
            format!(
                "Doksum's (1974) decile shift function compared the two independent groups across deciles 0.1 through 0.9 using Harrell-Davis (1982) quantiles, with {pct}% simultaneous confidence bands calibrated across all nine deciles via a deterministic studentized sup-t bootstrap (B = {b_count} resamples, seed = {seed}{crit_clause}; Doksum & Sievers, 1976; Wilcox, 1995; Montiel Olea & Plagborg-Møller, 2019)."
            )
        }
        TwoGroupMethod::YuenT => describe_yuen_unpaired(s, res),
        TwoGroupMethod::PairedYuenT => describe_yuen_paired(s, res),
    }
}

fn append_two_group_effect_size_runs(s: &TwoGroupSpec, res: &ResultSheet, runs: &mut Vec<TextRun>) {
    match s.method {
        TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT if s.compute_effect_sizes => {
            let has_glass = !res.is_computed_readable() || result_has_finite_metric_row(res, None, &["glass's delta", "glass delta"]);
            if has_glass {
                runs.push(plain(" Standardized effect size indices (Cohen's d, Hedges' g, Glass's delta, and R^2) were computed."));
            } else {
                runs.push(plain(
                    " Standardized effect size indices (Cohen's d, Hedges' g, and R^2) were computed (Glass's delta was omitted because the standardizing group had zero SD).",
                ));
            }
        }
        TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT if s.compute_effect_sizes => {
            let has_glass = !res.is_computed_readable() || result_has_finite_metric_row(res, None, &["glass's delta", "glass delta"]);
            if has_glass {
                runs.push(plain(
                    " Standardized effect size indices (Cohen's d, Hedges' g, Glass's delta, and R^2) were computed on the natural-logarithm scale.",
                ));
            } else {
                runs.push(plain(
                    " Standardized effect size indices (Cohen's d, Hedges' g, and R^2) were computed on the natural-logarithm scale (Glass's delta was omitted because the standardizing group had zero log-scale SD).",
                ));
            }
        }
        TwoGroupMethod::PairedT if s.compute_effect_sizes => {
            runs.push(plain(" Standardized paired effect size indices (Cohen's d_z and Hedges' g_z) were computed."));
        }
        TwoGroupMethod::RatioPairedT if s.compute_effect_sizes => {
            runs.push(plain(
                " Standardized paired effect size indices (Cohen's d_z and Hedges' g_z) were computed on natural-logarithm-transformed paired ratios.",
            ));
        }
        TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleRatioT { .. }
            if !res.is_computed_readable() || result_has_finite_metric_row(res, None, &["hedges' g", "hedges g"]) =>
        {
            runs.push(plain(" Standardized effect size index (Hedges' g) was computed."));
        }
        _ => {}
    }
}

pub(crate) fn describe_two_group(s: &TwoGroupSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let tail_text = two_group_tail_text(s, res, source_ds);
    let method_desc = describe_two_group_method_sentence(s, res, source_ds);

    let mut runs = if s.method == TwoGroupMethod::ShiftFunction {
        vec![plain(method_desc)]
    } else {
        vec![plain(format!("Hypothesis testing was {tail_text}. {method_desc}"))]
    };
    append_two_group_effect_size_runs(s, res, &mut runs);
    let family_size = one_sample_family_size(s, res, source_ds);
    let single_col_scope = if s.method.is_one_sample() && family_size >= 2 {
        let primary_lbl = one_sample_primary_column_label(s, res, source_ds);
        format!(" on the primary column \"{primary_lbl}\" only (1 of {family_size} analyzed columns)")
    } else {
        String::new()
    };
    append_one_sample_multiplicity_runs(s, res, source_ds, &mut runs);
    let is_pre_summarized =
        source_ds.and_then(|ds| ds.archetype.primary_subcolumn_mode()).is_some_and(curvebook_doc::SubcolumnMode::is_pre_summarized);
    let up_to_date = res.is_computed_readable();
    if let Some(ref eq) = s.equivalence
        && curvebook_stats::two_group::two_group_method_supports_tost(s.method)
        && (!up_to_date || res.tabs.iter().any(|t| t.id == "tost-equivalence"))
    {
        let lo = format_exact_float(eq.lower);
        let hi = format_exact_float(eq.upper);
        let bounds_desc = match eq.unit {
            EquivalenceBoundsUnit::Raw => format!("raw equivalence bounds [{lo}, {hi}]"),
            EquivalenceBoundsUnit::Standardized => {
                let sd_basis = match s.method {
                    TwoGroupMethod::PairedT => "the SD of paired differences",
                    TwoGroupMethod::OneSampleT { .. } => "the sample SD",
                    _ => "the pooled SD",
                };
                format!("standardized equivalence bounds [{lo}, {hi}] (Cohen's d standardized by {sd_basis} and evaluated via noncentral-t tails)")
            }
        };
        let reason_clause =
            eq.reason.as_deref().map(str::trim).filter(|r| !r.is_empty()).map_or_else(String::new, |r| format!(" (user-specified rationale: {r})"));
        runs.push(plain(format!(
            " Equivalence was evaluated{single_col_scope} using the Two One-Sided Tests (TOST) procedure (Schuirmann, 1987; Lakens, 2017) with {bounds_desc}{reason_clause}, reporting both one-sided t statistics and P values, the overall TOST P value max(p_lower, p_upper), and the (1 - 2*alpha) equivalence confidence interval."
        )));
    }
    append_two_group_bootstrap_description(s, res, up_to_date, is_pre_summarized, &mut runs);
    if let Some(bf) = s.bayes_factor
        && curvebook_stats::two_group::two_group_method_supports_jzs_bayes_factor(s.method)
        && (!up_to_date || res.scalars.iter().any(|sc| sc.key == "Log10BF10") || res.tabs.iter().any(|t| t.id == "bayes-factor-robustness"))
    {
        let rob_tab = res.tabs.iter().find(|t| t.id == "bayes-factor-robustness");
        let unavailable_count = rob_tab
            .map(|t| t.rows.iter().filter(|row| row.get(1).is_some_and(|cell| matches!(cell, ResultCell::Text(txt) if txt == "Unavailable"))).count())
            .unwrap_or(0);
        let curve_clause = match (rob_tab, unavailable_count) {
            (None, _) if up_to_date => String::new(),
            (_, 0) => String::from(", alongside a prior-sensitivity robustness curve spanning r = 0.1 to 2.0"),
            (_, n) => format!(
                ", alongside a prior-sensitivity robustness curve spanning r = 0.1 to 2.0 ({n} extreme sensitivity grid point(s) unavailable)"
            ),
        };
        runs.push(plain(format!(
            " A default two-sided Jeffreys-Zellner-Siow (JZS) Bayes factor (Rouder et al., 2009; Jeffreys, 1961; Ly et al., 2016) was computed{single_col_scope} with Cauchy prior scale r = {} on standardized effect size delta{curve_clause}.",
            format_exact_float(bf.prior_scale_r)
        )));
    }
    if let (Some(g), Some(r)) = (s.mv_group_column, s.mv_response_column) {
        let g_lbl = column_title_at(source_ds, g);
        let r_lbl = column_title_at(source_ds, r);
        runs.push(plain(" Grouping variable "));
        runs.push(code(g_lbl));
        runs.push(plain(" and response variable "));
        runs.push(code(r_lbl));
        runs.push(plain(" were extracted from the multivariable table"));
        if let Some(subj_idx) = s.subject_variable {
            let s_lbl = column_title_at(source_ds, subj_idx);
            let pair_clause = res.observation_accounting.as_ref().map_or_else(String::new, |acc| format!(" ({} matched pairs)", acc.analyzed));
            runs.push(plain(", matched by "));
            runs.push(code(s_lbl));
            runs.push(plain(pair_clause));
        }
        runs.push(plain("."));
    }
    vec![ReportBlock::Paragraph(runs)]
}

pub(crate) fn describe_multiple_row_tests(s: &MultipleRowTestsSpec, res: &ResultSheet) -> Vec<ReportBlock> {
    let effective_paired = s.is_paired();
    let family = match (s.lognormal_mode, effective_paired, s.nonparametric, s.assume_equal_sd) {
        (LognormalRowTestMode::RatioPaired, _, _, _) | (LognormalRowTestMode::Lognormal, true, _, _) => {
            "ratio paired t-tests on natural-logarithm-transformed positive pairs (reporting geometric mean ratios)"
        }
        (LognormalRowTestMode::Lognormal, false, _, true) => {
            "unpaired lognormal Student's t-tests assuming equal log-scale SD (reporting geometric mean ratios)"
        }
        (LognormalRowTestMode::Lognormal, false, _, false) => {
            "unpaired lognormal Welch t-tests without assuming equal log-scale SD (reporting geometric mean ratios)"
        }
        (LognormalRowTestMode::None, true, true, _) => "Wilcoxon matched-pairs signed-rank tests",
        (LognormalRowTestMode::None, false, true, _) => "Mann-Whitney U rank-sum tests",
        (LognormalRowTestMode::None, true, false, _) => "paired Student's t-tests",
        (LognormalRowTestMode::None, false, false, true) => "unpaired Student's t-tests assuming equal SD",
        (LognormalRowTestMode::None, false, false, false) => "Welch's unpaired t-tests without assuming equal SD",
    };
    let mut runs = vec![plain(format!("Row-wise two-group comparisons were evaluated using {family}. "))];
    let is_lognormal = s.lognormal_mode != LognormalRowTestMode::None;
    let cmp_tab = res.is_computed_readable().then(|| res.tabs.iter().find(|t| t.id == "multiple-row-comparisons")).flatten();
    let dir_label =
        cmp_tab.and_then(|t| t.column_headers.get(2)).and_then(|h| h.split_once('(').and_then(|(_, rest)| rest.strip_suffix(')'))).map_or_else(
            || match (is_lognormal, s.effective_difference_direction().is_reversed()) {
                (true, true) => String::from("B / A"),
                (true, false) => String::from("A / B"),
                (false, true) => String::from("B - A"),
                (false, false) => String::from("A - B"),
            },
            str::to_owned,
        );
    let conf_pct = format_exact_float(res.analysis.confidence_level.percent());
    if !s.nonparametric {
        let (quantity_desc, se_desc) =
            if is_lognormal { ("geometric mean ratio", "SE of log difference") } else { ("difference", "standard error (SE)") };
        let adj_clause = match s.multiplicity.method {
            MultiplicityMethod::None | MultiplicityMethod::FisherLsd => String::from("separately from unadjusted raw P values"),
            m if m.is_fdr() => String::from("separately from FDR-adjusted q values"),
            _ => String::from("separately from multiplicity-adjusted P values"),
        };
        let method_cite = match (is_lognormal, effective_paired, s.assume_equal_sd) {
            (false, false, false) => " (Welch 1947)",
            _ => "",
        };
        runs.push(plain(format!(
            "Each eligible row reports its {quantity_desc} ({dir_label}), {se_desc}, and marginal (single-row unadjusted) {conf_pct}% confidence interval {adj_clause}{method_cite}. "
        )));
    } else {
        runs.push(plain(format!("Contrasts are reported in the {dir_label} direction. ")));
    }
    if res.is_computed_readable()
        && let Some(sum_tab) = res.tabs.iter().find(|t| t.id == "multiple-row-summary")
    {
        let get_cnt = |lbl: &str| {
            sum_tab.row_labels.iter().position(|r| r == lbl).and_then(|idx| sum_tab.rows.get(idx)).and_then(|row| row.first()).and_then(|c| match c {
                ResultCell::Integer(n) => Some(*n),
                _ => None,
            })
        };
        if let (Some(planned), Some(estimable), Some(tested), Some(skipped)) =
            (get_cnt("Rows planned"), get_cnt("Rows estimable"), get_cnt("Rows tested"), get_cnt("Rows skipped"))
        {
            runs.push(plain(format!("Row counts: {planned} planned, {estimable} estimable, {tested} tested, {skipped} skipped. ")));
        }
    }
    runs.extend(describe_non_anova_multiplicity_runs(
        &s.multiplicity,
        "Multiple comparisons across rows used no post-hoc multiplicity correction (unadjusted raw P values).",
        "Row-wise P values were left unadjusted (Fisher's unprotected LSD; no multiplicity correction applied across rows).",
        matches!(res.status, ResultStatus::Failed { .. })
            .then_some("The requested ANOVA-only post-hoc procedure is not valid for raw row-wise P-value adjustment."),
    ));
    vec![ReportBlock::Paragraph(runs)]
}

/// Shared multiplicity description for non-ANOVA analyses (row-wise t-tests, survival pairwise)
/// that strip CI reporting and map ANOVA-only post-hoc methods onto Sidak/Bonferroni.
pub(crate) fn describe_non_anova_multiplicity_runs(
    mult: &MultiplicitySpec,
    none_msg: &str,
    fisher_lsd_msg: &str,
    failed_anova_msg: Option<&str>,
) -> Vec<TextRun> {
    let mult_spec = MultiplicitySpec { report_confidence_intervals: false, ..mult.clone() };
    match mult_spec.method {
        MultiplicityMethod::None => vec![plain(none_msg)],
        MultiplicityMethod::FisherLsd => vec![plain(fisher_lsd_msg)],
        m if m.is_pairwise_adjustment() => describe_multiplicity_runs(&mult_spec, false),
        _ => {
            if let Some(msg) = failed_anova_msg {
                vec![plain(msg)]
            } else {
                let eff_method =
                    if mult_spec.method == MultiplicityMethod::TamhaneT2 { MultiplicityMethod::Sidak } else { MultiplicityMethod::Bonferroni };
                let eff_spec = MultiplicitySpec { method: eff_method, ..mult_spec };
                describe_multiplicity_runs(&eff_spec, false)
            }
        }
    }
}

fn append_two_group_bootstrap_description(s: &TwoGroupSpec, res: &ResultSheet, up_to_date: bool, is_pre_summarized: bool, runs: &mut Vec<TextRun>) {
    let Some(boot) = s.bootstrap_ci else {
        return;
    };
    if matches!(s.method, TwoGroupMethod::ShiftFunction)
        || !curvebook_stats::two_group::two_group_method_supports_bootstrap_ci(s.method)
        || is_pre_summarized
        || (up_to_date && !res.tabs.iter().any(|t| t.id == "bootstrap-ci"))
    {
        return;
    }
    if matches!(s.method, TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT) {
        let resampling_desc = match s.method {
            TwoGroupMethod::PairedYuenT => "resampling whole matched pairs",
            _ => "resampling independently within each group",
        };
        if up_to_date && !res.scalars.iter().any(|sc| sc.key == "BootstrapTrimmedDiffLower") {
            runs.push(plain(format!(
                " A studentized bootstrap-t confidence interval (B = {} resamples, seed = {}; Hesterberg, 2015; Wilcox, 2017) was requested by {resampling_desc}, but could not be computed for this sample.",
                boot.resamples, boot.seed
            )));
        } else {
            runs.push(plain(format!(
                " A studentized bootstrap-t confidence interval with Hyndman-Fan Type-6 quantiles (B = {} resamples, seed = {}; Hesterberg, 2015; Wilcox, 2017) was computed by {resampling_desc}.",
                boot.resamples, boot.seed
            )));
        }
        return;
    }
    let method_name = match boot.method {
        curvebook_doc::BootstrapCiMethod::Bca => "bias-corrected and accelerated (BCa)",
        curvebook_doc::BootstrapCiMethod::Percentile => "percentile",
    };
    let is_paired = matches!(s.method, TwoGroupMethod::PairedT | TwoGroupMethod::RatioPairedT | TwoGroupMethod::WilcoxonSignedRank);
    let is_lognormal = matches!(s.method, TwoGroupMethod::RatioPairedT | TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT);
    let has_hedges = if up_to_date { result_has_finite_metric_row(res, Some("bootstrap-ci"), &["hedges' g", "hedges g"]) } else { true };
    let has_cliffs =
        if up_to_date { result_has_finite_metric_row(res, Some("bootstrap-ci"), &["cliff's delta", "cliffs delta"]) } else { !is_paired };
    let hedges_unavailable = up_to_date && !has_hedges && result_has_metric_row(res, Some("bootstrap-ci"), &["hedges' g", "hedges g"]);
    let cliffs_unavailable = up_to_date && !has_cliffs && result_has_metric_row(res, Some("bootstrap-ci"), &["cliff's delta", "cliffs delta"]);
    let scale_desc = if is_lognormal { " on the primary natural-logarithm scale (reporting back-transformed ratio CIs via exp)" } else { "" };
    let hedges_lbl = if is_paired { "Hedges' g_z" } else { "Hedges' g" };
    let metrics_desc = match (has_hedges, has_cliffs) {
        (true, true) => format!("location differences, {hedges_lbl}, and Cliff's delta"),
        (true, false) => format!("location differences and {hedges_lbl}"),
        (false, true) => String::from("location differences and Cliff's delta"),
        (false, false) => String::from("location differences"),
    };
    let unavailable_clause = match (hedges_unavailable, cliffs_unavailable) {
        (true, true) => format!(" (bootstrap CIs for {hedges_lbl} and Cliff's delta were unavailable for this sample)"),
        (true, false) => format!(" (bootstrap CI for {hedges_lbl} was unavailable for this sample)"),
        (false, true) => String::from(" (bootstrap CI for Cliff's delta was unavailable for this sample)"),
        (false, false) => String::new(),
    };
    runs.push(plain(format!(
        " Nonparametric {method_name} bootstrap confidence intervals (B = {} resamples, seed = {}; Efron, 1987; Efron & Tibshirani, 1993) were computed{scale_desc} for {metrics_desc}{unavailable_clause}.",
        boot.resamples, boot.seed
    )));
}

#[cfg(test)]
mod direction_reference_tests {
    use super::*;
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_doc::{AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DifferenceDirection, SheetId};

    #[test]
    fn one_sided_alternative_uses_actual_swapped_group_names() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
        col.data_sets[0].title = String::from("Vehicle");
        col.data_sets[1].title = String::from("Treated");
        let ds = DataSheet::new(SheetId::new("d1"), "Study", TableArchetype::Column(col)).unwrap();
        let tg = TwoGroupSpec {
            method: TwoGroupMethod::WelchT,
            two_tailed: false,
            alternative: Some(AlternativeHypothesis::Greater),
            difference_direction: Some(DifferenceDirection::SecondMinusFirst),
            ..TwoGroupSpec::default()
        };
        let spec = AnalysisSpec::new(SheetId::new("r1"), SheetId::new("d1"), AnalysisKind::TwoGroupComparison(tg.clone())).unwrap();
        let rs = ResultSheet::new(spec).unwrap();
        let text = two_group_tail_text(&tg, &rs, Some(&ds));
        assert!(text.contains("mean(Treated) - mean(Vehicle) > 0"), "expected swapped real group names in: {text}");
    }

    /// `CB-2136`: the sentence names the groups in the order the result used, not the table's current order.
    #[test]
    fn one_sided_alternative_follows_the_stored_group_order() {
        let mut mv = curvebook_doc::MultipleVariablesTable::new(2, 4).unwrap();
        for (row, arm) in ["Drug", "Drug", "Vehicle", "Vehicle"].into_iter().enumerate() {
            mv.variables[0].cells[row] = curvebook_doc::Cell::text(arm);
            mv.variables[1].cells[row] = curvebook_doc::Cell::number(row as f64);
        }
        mv.variables[0].role = curvebook_doc::VariableRole::Categorical;
        let ds = DataSheet::new(SheetId::new("d1"), "Study", TableArchetype::MultipleVariables(mv)).unwrap();
        let tg = TwoGroupSpec {
            method: TwoGroupMethod::WelchT,
            two_tailed: false,
            alternative: Some(AlternativeHypothesis::Greater),
            mv_group_column: Some(0),
            mv_response_column: Some(1),
            ..TwoGroupSpec::default()
        };
        let mut spec = AnalysisSpec::new(SheetId::new("r1"), SheetId::new("d1"), AnalysisKind::TwoGroupComparison(tg.clone())).unwrap();
        spec.level_numbering = vec![curvebook_doc::LevelNumbering::single(0, vec![String::from("Vehicle"), String::from("Drug")])];
        let text = two_group_tail_text(&tg, &ResultSheet::new(spec).unwrap(), Some(&ds));
        assert!(text.contains("mean(Vehicle) - mean(Drug) > 0"), "{text}");
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, MultipleRowTestsSpec, ResultSheet, ResultTab, ResultTabKind};

    use super::*;

    fn render_blocks_plain(blocks: &[ReportBlock]) -> String {
        blocks
            .iter()
            .filter_map(|b| match b {
                ReportBlock::Paragraph(runs) => Some(
                    runs.iter()
                        .map(|r| match r {
                            TextRun::Plain(s) | TextRun::Bold(s) | TextRun::Code(s) => s.as_str(),
                            TextRun::Math { plain, .. } => plain.as_str(),
                        })
                        .collect::<String>(),
                ),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn describe_multiple_row_tests_matches_actual_test_scale_correction_and_group_names() {
        // Student unpaired with Bonferroni: must NOT cite Welch 1947 or Benjamini & Hochberg 1995.
        let spec_s = MultipleRowTestsSpec {
            assume_equal_sd: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..MultiplicitySpec::default() },
            ..MultipleRowTestsSpec::default()
        };
        let aspec_s = AnalysisSpec::new("r1", "d1", AnalysisKind::MultipleRowTTests(spec_s.clone())).expect("spec");
        let mut res_s = ResultSheet::new(aspec_s).expect("res");
        res_s.status = ResultStatus::UpToDate;
        res_s.tabs.push(ResultTab {
            id: String::from("multiple-row-comparisons"),
            title: String::from("Multiple Row-Wise Comparisons"),
            kind: ResultTabKind::MultipleComparisons,
            column_headers: vec![String::from("Mean (Ctrl)"), String::from("Mean (Drug)"), String::from("Difference (Ctrl - Drug)")],
            row_labels: Vec::new(),
            rows: Vec::new(),
            footnotes: Vec::new(),
        });
        let txt_s = render_blocks_plain(&describe_multiple_row_tests(&spec_s, &res_s));
        assert!(txt_s.contains("unpaired Student's t-tests"), "{txt_s}");
        assert!(txt_s.contains("Ctrl - Drug"), "{txt_s}");
        assert!(txt_s.contains("multiplicity-adjusted P values"), "{txt_s}");
        assert!(!txt_s.contains("Welch 1947"), "{txt_s}");
        assert!(!txt_s.contains("Benjamini & Hochberg"), "{txt_s}");

        // `CB-2139`: group names may contain parentheses.
        res_s.tabs[0].column_headers[2] = String::from("Difference (Dose (mg) - Veh (mg))");
        let txt_paren = render_blocks_plain(&describe_multiple_row_tests(&spec_s, &res_s));
        assert!(txt_paren.contains("(Dose (mg) - Veh (mg)),"), "{txt_paren}");

        // Ratio paired with no multiplicity correction.
        let spec_r = MultipleRowTestsSpec {
            lognormal_mode: LognormalRowTestMode::RatioPaired,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() },
            ..MultipleRowTestsSpec::default()
        };
        let aspec_r = AnalysisSpec::new("r2", "d1", AnalysisKind::MultipleRowTTests(spec_r.clone())).expect("spec");
        let mut res_r = ResultSheet::new(aspec_r).expect("res");
        res_r.status = ResultStatus::UpToDate;
        res_r.tabs.push(ResultTab {
            id: String::from("multiple-row-comparisons"),
            title: String::from("Multiple Row-Wise Comparisons"),
            kind: ResultTabKind::MultipleComparisons,
            column_headers: vec![String::from("Geo. Mean (Pre)"), String::from("Geo. Mean (Post)"), String::from("Geo. Mean Ratio (Pre / Post)")],
            row_labels: Vec::new(),
            rows: Vec::new(),
            footnotes: Vec::new(),
        });
        let txt_r = render_blocks_plain(&describe_multiple_row_tests(&spec_r, &res_r));
        assert!(txt_r.contains("ratio paired t-tests"), "{txt_r}");
        assert!(txt_r.contains("Pre / Post"), "{txt_r}");
        assert!(txt_r.contains("SE of log difference"), "{txt_r}");
        assert!(txt_r.contains("unadjusted raw P values"), "{txt_r}");
        assert!(!txt_r.contains("Welch 1947"), "{txt_r}");
        assert!(!txt_r.contains("Benjamini & Hochberg"), "{txt_r}");
    }

    #[test]
    fn multiple_row_report_states_se_marginal_ci_direction_and_counts() -> Result<(), Box<dyn std::error::Error>> {
        let mr = MultipleRowTestsSpec { difference_direction: Some(curvebook_doc::DifferenceDirection::SecondMinusFirst), ..Default::default() };
        let mut spec = AnalysisSpec::new("r-mr", "d-mr", AnalysisKind::MultipleRowTTests(mr.clone()))?;
        spec.confidence_level = curvebook_math::ConfidenceLevel::new(99.9)?;
        let mut rs = ResultSheet::new(spec)?;
        rs.status = ResultStatus::UpToDate;
        rs.tabs.push(ResultTab {
            id: String::from("multiple-row-summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Value")],
            row_labels: ["Rows planned", "Rows estimable", "Rows tested", "Rows skipped"].into_iter().map(String::from).collect(),
            rows: vec![vec![ResultCell::Integer(10)], vec![ResultCell::Integer(8)], vec![ResultCell::Integer(8)], vec![ResultCell::Integer(2)]],
            footnotes: Vec::new(),
        });
        let txt = describe_multiple_row_tests(&mr, &rs)
            .iter()
            .filter_map(|b| match b {
                ReportBlock::Paragraph(runs) => Some(
                    runs.iter()
                        .map(|r| match r {
                            TextRun::Plain(s) | TextRun::Bold(s) | TextRun::Code(s) => s.as_str(),
                            TextRun::Math { plain, .. } => plain.as_str(),
                        })
                        .collect::<String>(),
                ),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(txt.contains("B - A"), "{txt}");
        assert!(txt.contains("standard error (SE)"), "{txt}");
        assert!(txt.contains("marginal (single-row unadjusted) 99.9%"), "{txt}");
        assert!(txt.contains("10 planned, 8 estimable, 8 tested, 2 skipped"), "{txt}");
        Ok(())
    }

    use curvebook_doc::{Cell, MultipleVariablesTable, ObservationAccounting, ObservationAccountingKind, SheetId, VariableColumn, VariableRole};

    #[test]
    fn describe_two_group_names_subject_column_and_matched_pair_count() {
        let mut subj = VariableColumn::new("PatientID", 2).expect("subj");
        subj.role = VariableRole::Label;
        subj.cells[0] = Cell::text("P1");
        subj.cells[1] = Cell::text("P1");
        let mut grp = VariableColumn::new("Timepoint", 2).expect("grp");
        grp.role = VariableRole::Categorical;
        let mut resp = VariableColumn::new("Value", 2).expect("resp");
        resp.role = VariableRole::Continuous;
        let mv = MultipleVariablesTable { variables: vec![subj, grp, resp], row_titles: Vec::new(), row_titles_expanded: false };
        let ds = DataSheet::new(SheetId::new("mv"), "MV", TableArchetype::MultipleVariables(mv)).expect("ds");
        let tg = TwoGroupSpec {
            method: TwoGroupMethod::PairedT,
            mv_group_column: Some(1),
            mv_response_column: Some(2),
            subject_variable: Some(0),
            ..TwoGroupSpec::default()
        };
        let spec = AnalysisSpec::new(SheetId::new("r"), ds.id.clone(), AnalysisKind::TwoGroupComparison(tg.clone())).expect("spec");
        let mut res = ResultSheet::new(spec).expect("res");
        res.observation_accounting = Some(ObservationAccounting::new(ObservationAccountingKind::Paired, 4));
        let blocks = describe_two_group(&tg, &res, Some(&ds));
        let text: String = blocks
            .iter()
            .filter_map(|b| match b {
                ReportBlock::Paragraph(runs) => Some(
                    runs.iter()
                        .map(|r| match r {
                            TextRun::Plain(s) | TextRun::Bold(s) | TextRun::Code(s) => s.as_str(),
                            TextRun::Math { plain, .. } => plain.as_str(),
                        })
                        .collect::<String>(),
                ),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(text.contains("matched by PatientID (4 matched pairs)"), "got: {text}");
    }
}
