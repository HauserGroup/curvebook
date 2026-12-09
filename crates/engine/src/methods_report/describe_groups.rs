//! Group comparison, ANOVA, ANCOVA, nested, agreement, variance, and multiplicity narratives.

use curvebook_doc::{
    AncovaSpec, BlandAltmanSpec, Cell, ChecklistStatus, DataSheet, EquivalenceBoundsUnit, FactorialAnovaSpec, FactorialComparisonFamilyMode,
    LeveneCenter, LeveneTestSpec, LognormalRowTestMode, ManovaSpec, MixedModelDfMethod, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec,
    NestedAnalysisSpec, OneWayAnovaSpec, OneWayMethod, PValueStackMethod, PValueStackSpec, RemlZeroVariancePolicy, RepeatedMeasuresDesign,
    ResidualCovariance, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, RmSphericityCorrection, RuntimePValueMethod,
    SumOfSquaresType, TableArchetype, TwoGroupMethod, TwoGroupSpec,
};

use super::{
    ReportBlock, TextRun, code, column_title_at, format_exact_float, multiplicity_adjustment_clause, para, plain, push_code_list, push_labeled_code,
    push_selected_pairs_clause,
};

fn brunner_munzel_permutation_info(res: &ResultSheet) -> Option<(bool, u64)> {
    match res.runtime_p_value_method()? {
        RuntimePValueMethod::ExactPermutation { evaluations } => Some((true, *evaluations)),
        RuntimePValueMethod::MonteCarloPermutation { evaluations, .. } => Some((false, *evaluations)),
        _ => None,
    }
}

fn two_group_tail_text(s: &TwoGroupSpec) -> String {
    use curvebook_doc::analysis::AlternativeHypothesis;

    let alt = s.effective_alternative();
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
            AlternativeHypothesis::Greater => String::from("one-sided (pre-specified alternative: p = P(A < B) + 0.5*P(A = B) > 0.5)"),
            AlternativeHypothesis::Less => String::from("one-sided (pre-specified alternative: p = P(A < B) + 0.5*P(A = B) < 0.5)"),
        },
        TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => String::from("one-sided (pre-specified alternative: mean(A) - mean(B) > 0)"),
            AlternativeHypothesis::Less => String::from("one-sided (pre-specified alternative: mean(A) - mean(B) < 0)"),
        },
        TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => String::from("one-sided (pre-specified alternative: geometric mean ratio A / B > 1, ln A - ln B > 0)"),
            AlternativeHypothesis::Less => String::from("one-sided (pre-specified alternative: geometric mean ratio A / B < 1, ln A - ln B < 0)"),
        },
        TwoGroupMethod::PairedT => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => String::from("one-sided (pre-specified alternative: mean paired difference (A - B) > 0)"),
            AlternativeHypothesis::Less => String::from("one-sided (pre-specified alternative: mean paired difference (A - B) < 0)"),
        },
        TwoGroupMethod::RatioPairedT => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => {
                String::from("one-sided (pre-specified alternative: geometric mean paired ratio (A / B) > 1, ln(A / B) > 0)")
            }
            AlternativeHypothesis::Less => {
                String::from("one-sided (pre-specified alternative: geometric mean paired ratio (A / B) < 1, ln(A / B) < 0)")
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
            AlternativeHypothesis::Greater => String::from("one-sided (pre-specified alternative: A > B)"),
            AlternativeHypothesis::Less => String::from("one-sided (pre-specified alternative: A < B)"),
        },
        TwoGroupMethod::OneSampleWilcoxon { hypothetical } => match alt {
            AlternativeHypothesis::TwoSided => String::from("two-sided"),
            AlternativeHypothesis::Greater => format!("one-sided (pre-specified alternative: median > {})", format_exact_float(hypothetical)),
            AlternativeHypothesis::Less => format!("one-sided (pre-specified alternative: median < {})", format_exact_float(hypothetical)),
        },
    }
}

pub(super) fn describe_two_group(s: &TwoGroupSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let tail_text = two_group_tail_text(s);
    let levene_reported = source_ds.is_none_or(|ds| match &ds.archetype {
        TableArchetype::Column(t) => !t.subcolumn_mode.is_pre_summarized(),
        TableArchetype::Grouped(t) => !t.subcolumn_mode.is_pre_summarized(),
        TableArchetype::Xy(t) => !t.y_subcolumn_mode.is_pre_summarized(),
        _ => true,
    }) && !res.checklist.iter().any(|c| c.assumption == "Pre-summarized input mode")
        || res.checklist.iter().any(|c| c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("Levene")));
    let method_desc = match s.method {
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
        TwoGroupMethod::MannWhitneyU => String::from(
            "A nonparametric two-sample Mann-Whitney U rank-sum test was performed with Hodges-Lehmann median difference estimation and rank-biserial / Cliff's delta effect sizes.",
        ),
        TwoGroupMethod::BrunnerMunzel => {
            if s.permutation_p {
                let perm_clause = match brunner_munzel_permutation_info(res) {
                    Some((true, eval_n)) => format!("exact enumeration over all {eval_n} group splits"),
                    Some((false, eval_n)) => match s.permutation_seed {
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
        TwoGroupMethod::WilcoxonSignedRank => String::from(
            "A nonparametric Wilcoxon matched-pairs signed-rank test was performed on paired differences with Hodges-Lehmann pseudomedian estimation.",
        ),
        TwoGroupMethod::KolmogorovSmirnov => {
            String::from("A two-sample Kolmogorov-Smirnov test was performed on empirical cumulative distributions (D statistic).")
        }
        TwoGroupMethod::OneSampleT { hypothetical } => format!(
            "A one-sample Student's t-test compared the observed sample mean against the hypothetical reference value {}.",
            format_exact_float(hypothetical)
        ),
        TwoGroupMethod::OneSampleWilcoxon { hypothetical } => format!(
            "A one-sample Wilcoxon signed-rank test compared the observed sample median against the hypothetical reference median {}.",
            format_exact_float(hypothetical)
        ),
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
    };

    let mut runs = vec![plain(format!("Hypothesis testing was {tail_text}. {method_desc}"))];
    match s.method {
        TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT if s.compute_effect_sizes => {
            runs.push(plain(" Standardized effect size indices (Cohen's d, Hedges' g, Glass's delta, and R^2) were computed."));
        }
        TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT if s.compute_effect_sizes => {
            runs.push(plain(
                " Standardized effect size indices (Cohen's d, Hedges' g, Glass's delta, and R^2) were computed on the natural-logarithm scale.",
            ));
        }
        TwoGroupMethod::PairedT if s.compute_effect_sizes => {
            runs.push(plain(" Standardized paired effect size indices (Cohen's d_z and Hedges' g_z) were computed."));
        }
        TwoGroupMethod::RatioPairedT if s.compute_effect_sizes => {
            runs.push(plain(
                " Standardized paired effect size indices (Cohen's d_z and Hedges' g_z) were computed on natural-logarithm-transformed paired ratios.",
            ));
        }
        TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleRatioT { .. } => {
            runs.push(plain(" Standardized effect size index (Hedges' g) was computed."));
        }
        _ => {}
    }
    let is_pre_summarized =
        source_ds.and_then(|ds| ds.archetype.primary_subcolumn_mode()).is_some_and(curvebook_doc::SubcolumnMode::is_pre_summarized);
    let up_to_date = res.is_computed_up_to_date();
    if let Some(eq) = s.equivalence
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
        runs.push(plain(format!(
            " Equivalence was evaluated using the Two One-Sided Tests (TOST) procedure (Schuirmann, 1987; Lakens, 2017) with {bounds_desc}, reporting both one-sided t statistics and P values, the overall TOST P value max(p_lower, p_upper), and the (1 - 2*alpha) equivalence confidence interval."
        )));
    }
    if let Some(boot) = s.bootstrap_ci
        && curvebook_stats::two_group::two_group_method_supports_bootstrap_ci(s.method)
        && !is_pre_summarized
        && (!up_to_date || res.tabs.iter().any(|t| t.id == "bootstrap-ci"))
    {
        let method_name = match boot.method {
            curvebook_doc::BootstrapCiMethod::Bca => "bias-corrected and accelerated (BCa)",
            curvebook_doc::BootstrapCiMethod::Percentile => "percentile",
        };
        let scale_desc = if matches!(s.method, TwoGroupMethod::RatioPairedT | TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT) {
            " on the primary natural-logarithm scale (reporting log-scale Hedges' g / g_z and back-transformed ratio CIs via exp)"
        } else {
            ""
        };
        runs.push(plain(format!(
            " Nonparametric {method_name} bootstrap confidence intervals (B = {} resamples, seed = {}; Efron, 1987; Efron & Tibshirani, 1993) were computed{scale_desc} for location differences and standardized/dominance effect sizes.",
            boot.resamples, boot.seed
        )));
    }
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
            " A default two-sided Jeffreys-Zellner-Siow (JZS) Bayes factor (Rouder et al., 2009; Jeffreys, 1961; Ly et al., 2016) was computed with Cauchy prior scale r = {} on standardized effect size delta{curve_clause}.",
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
        runs.push(plain(" were extracted from the multivariable table."));
    }
    vec![ReportBlock::Paragraph(runs)]
}

pub(super) fn describe_multiple_row_tests(s: &MultipleRowTestsSpec, res: &ResultSheet) -> Vec<ReportBlock> {
    let effective_paired = s.paired || s.lognormal_mode == LognormalRowTestMode::RatioPaired;
    let family = match (s.lognormal_mode, effective_paired, s.nonparametric, s.assume_equal_sd) {
        (LognormalRowTestMode::RatioPaired, _, _, _) => {
            "ratio paired t-tests on natural-logarithm-transformed positive pairs (reporting geometric mean ratios)"
        }
        (LognormalRowTestMode::Lognormal, true, _, _) => {
            "lognormal paired t-tests on natural-logarithm-transformed positive pairs (reporting geometric mean ratios)"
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
pub(super) fn describe_non_anova_multiplicity_runs(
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RmEstimator {
    None,
    ClassicalBalancedOls,
    CompoundSymmetryReml,
    UnstructuredReml,
    Ar1Reml,
}

fn resolve_one_way_rm_estimator(s: &OneWayAnovaSpec, res: &ResultSheet) -> RmEstimator {
    if !matches!(s.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. }) {
        return RmEstimator::None;
    }
    if res.tabs.iter().any(|t| t.id == "ar1-reml" || t.id == "ar1-reml-covariance" || t.id == "ar1-reml-correlation") {
        return RmEstimator::Ar1Reml;
    }
    if res.tabs.iter().any(|t| t.id == "unstructured-reml-covariance" || t.id == "unstructured-reml-correlation") {
        return RmEstimator::UnstructuredReml;
    }
    if res.tabs.iter().any(|t| t.id == "mixed-reml") {
        return RmEstimator::CompoundSymmetryReml;
    }
    if res.tabs.iter().any(|t| t.id == "rm-one-way-anova" && !t.title.contains("REML"))
        || res.scalars.iter().any(|sc| sc.key == "Greenhouse-Geisser epsilon")
    {
        return RmEstimator::ClassicalBalancedOls;
    }
    match s.residual_covariance {
        ResidualCovariance::Ar1 => RmEstimator::Ar1Reml,
        ResidualCovariance::Unstructured => RmEstimator::UnstructuredReml,
        ResidualCovariance::CompoundSymmetry => {
            if s.mixed_effects_reml {
                RmEstimator::CompoundSymmetryReml
            } else {
                RmEstimator::ClassicalBalancedOls
            }
        }
    }
}

pub(super) fn describe_one_way_anova(s: &OneWayAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let mut runs = match s.method {
        OneWayMethod::OrdinaryAnova => vec![plain(
            "Group means across three or more independent conditions were compared using ordinary one-way ANOVA assuming homogeneous variances (checked via Brown-Forsythe test).",
        )],
        OneWayMethod::BrownForsytheAndWelch => vec![plain(
            "Groups with potentially unequal variances were compared using Welch's ANOVA (W) and the Brown-Forsythe F* ANOVA without assuming variance homogeneity.",
        )],
        OneWayMethod::RepeatedMeasures { geisser_greenhouse } => describe_rm_one_way_header(s, res, geisser_greenhouse),
        OneWayMethod::KruskalWallis => {
            let p_desc = match res.runtime_p_value_method() {
                Some(RuntimePValueMethod::ExactConditionalPermutation) => {
                    "Independent rank distributions were compared using the nonparametric Kruskal-Wallis H test with tie correction, epsilon-squared effect size, and exact conditional permutation P values given the observed group sizes and tie structure."
                }
                Some(RuntimePValueMethod::AsymptoticChiSquare) => {
                    "Independent rank distributions were compared using the nonparametric Kruskal-Wallis H test with tie correction, epsilon-squared effect size, and the tie-corrected asymptotic chi-square(k - 1) P-value approximation."
                }
                _ => {
                    "Independent rank distributions were compared using the nonparametric Kruskal-Wallis H test with tie correction and epsilon-squared effect size."
                }
            };
            vec![plain(p_desc)]
        }
        OneWayMethod::Friedman => {
            vec![plain("Matched subject blocks were compared using the nonparametric Friedman rank test with Kendall's W concordance.")]
        }
        OneWayMethod::LognormalOrdinary => vec![plain(
            "Strictly positive group observations were natural-logarithm transformed and compared using ordinary one-way ANOVA, reporting back-transformed geometric mean ratios.",
        )],
        OneWayMethod::LognormalWelchBf => vec![plain(
            "Strictly positive group observations were natural-logarithm transformed and compared using Welch and Brown-Forsythe heteroscedastic one-way ANOVA, reporting back-transformed geometric mean ratios.",
        )],
        OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse } => {
            let df_lbl = df_method_label(s.df_method);
            match resolve_one_way_rm_estimator(s, res) {
                RmEstimator::Ar1Reml => vec![plain(format!(
                    "Strictly positive matched observations were natural-logarithm transformed and analyzed via a mixed-effects REML model with first-order autoregressive AR(1) residual covariance (corr = rho^|i-j|) and {df_lbl} degrees of freedom, reporting back-transformed geometric mean ratios."
                ))],
                RmEstimator::UnstructuredReml => vec![plain(format!(
                    "Strictly positive matched observations were natural-logarithm transformed and analyzed via a mixed-effects REML model with unstructured residual covariance and {df_lbl} degrees of freedom, reporting back-transformed geometric mean ratios."
                ))],
                RmEstimator::CompoundSymmetryReml => vec![plain(format!(
                    "Strictly positive matched observations were natural-logarithm transformed and analyzed via a compound-symmetry mixed-effects REML model with {df_lbl} degrees of freedom, reporting back-transformed geometric mean ratios."
                ))],
                RmEstimator::ClassicalBalancedOls | RmEstimator::None => {
                    let gg = if geisser_greenhouse { "with Geisser-Greenhouse sphericity correction" } else { "assuming sphericity" };
                    vec![plain(format!(
                        "Strictly positive matched observations were natural-logarithm transformed and analyzed via repeated-measures one-way ANOVA {gg}, reporting back-transformed geometric mean ratios."
                    ))]
                }
            }
        }
    };

    match s.method {
        OneWayMethod::OrdinaryAnova | OneWayMethod::LognormalOrdinary if s.compute_effect_sizes => {
            runs.push(plain(" Variance-explained effect sizes (eta-squared, partial eta-squared, omega-squared, and Cohen's f) were computed."));
        }
        OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } => {
            let rm_est = resolve_one_way_rm_estimator(s, res);
            let is_reml = matches!(rm_est, RmEstimator::CompoundSymmetryReml | RmEstimator::UnstructuredReml | RmEstimator::Ar1Reml);
            if !is_reml || s.compute_effect_sizes {
                runs.push(plain(" Variance-explained effect size (partial eta-squared) was computed."));
            }
        }
        OneWayMethod::OrdinaryAnova
        | OneWayMethod::LognormalOrdinary
        | OneWayMethod::BrownForsytheAndWelch
        | OneWayMethod::LognormalWelchBf
        | OneWayMethod::KruskalWallis
        | OneWayMethod::Friedman => {}
    }

    append_one_way_posthoc_runs(&mut runs, s, res, source_ds);
    vec![ReportBlock::Paragraph(runs)]
}

fn describe_rm_one_way_header(s: &OneWayAnovaSpec, res: &ResultSheet, geisser_greenhouse: bool) -> Vec<TextRun> {
    let df_lbl = df_method_label(s.df_method);
    match resolve_one_way_rm_estimator(s, res) {
        RmEstimator::Ar1Reml => vec![plain(format!(
            "Matched subject blocks were analyzed via a mixed-effects REML model with first-order autoregressive AR(1) residual covariance (corr = rho^|i-j|) and {df_lbl} degrees of freedom."
        ))],
        RmEstimator::UnstructuredReml => vec![plain(format!(
            "Matched subject blocks were analyzed via a mixed-effects REML model with unstructured residual covariance and {df_lbl} degrees of freedom."
        ))],
        RmEstimator::CompoundSymmetryReml => vec![plain(format!(
            "Matched subject blocks were analyzed via a compound-symmetry mixed-effects REML model with {df_lbl} degrees of freedom."
        ))],
        RmEstimator::ClassicalBalancedOls | RmEstimator::None => {
            if geisser_greenhouse {
                vec![plain(
                    "Matched subject blocks were analyzed via classical repeated-measures one-way ANOVA with the Geisser-Greenhouse sphericity correction applied to treatment degrees of freedom (reporting epsilon_GG, epsilon_HF, and Mauchly's sphericity test).",
                )]
            } else {
                vec![plain(
                    "Matched subject blocks were analyzed via classical repeated-measures one-way ANOVA assuming compound symmetry / sphericity (with Geisser-Greenhouse and Huynh-Feldt epsilon diagnostics reported).",
                )]
            }
        }
    }
}

fn append_one_way_posthoc_runs(runs: &mut Vec<TextRun>, s: &OneWayAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) {
    let has_ci = result_has_posthoc_ci(res);
    match s.method {
        OneWayMethod::OrdinaryAnova | OneWayMethod::LognormalOrdinary => {
            append_control_clause(runs, &s.multiplicity, source_ds);
            runs.push(plain(" "));
            if s.multiplicity.method == MultiplicityMethod::LinearTrend {
                runs.push(plain("A post-hoc test for linear trend across ordered group means was performed."));
            } else if s.multiplicity.method == MultiplicityMethod::DunnRankSum && matches!(res.status, ResultStatus::Failed { .. }) {
                runs.push(plain("The requested nonparametric rank-sum post-hoc procedure is incompatible with ordinary parametric ANOVA."));
            } else {
                runs.extend(describe_multiplicity_runs(&s.multiplicity, has_ci));
            }
        }
        OneWayMethod::RepeatedMeasures { geisser_greenhouse } | OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse } => {
            if matches!(
                s.multiplicity.method,
                MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3 | MultiplicityMethod::DunnRankSum
            ) && matches!(res.status, ResultStatus::Failed { .. })
            {
                runs.push(plain(" The requested post-hoc procedure is incompatible with parametric repeated-measures ANOVA."));
                return;
            }
            append_control_clause(runs, &s.multiplicity, source_ds);
            runs.push(plain(" "));
            if s.multiplicity.method == MultiplicityMethod::None {
                runs.push(plain("Post-hoc pairwise comparisons were not requested (none computed)."));
            } else if s.multiplicity.method == MultiplicityMethod::LinearTrend {
                runs.push(plain("A post-hoc test for linear trend across ordered condition means was performed."));
            } else {
                let rm_est = resolve_one_way_rm_estimator(s, res);
                let paired_gg = rm_est == RmEstimator::ClassicalBalancedOls
                    && geisser_greenhouse
                    && (s.multiplicity.method.is_pairwise_adjustment()
                        || matches!(
                            s.multiplicity.method,
                            MultiplicityMethod::FisherLsd
                                | MultiplicityMethod::TukeyHsd
                                | MultiplicityMethod::Dunnett { .. }
                                | MultiplicityMethod::NewmanKeuls
                                | MultiplicityMethod::Duncan
                                | MultiplicityMethod::Scheffe
                        ));
                if paired_gg {
                    runs.push(plain("Without assuming sphericity, matched-pair difference t contrasts (df = n - 1) were used: "));
                }
                runs.extend(describe_multiplicity_runs(&s.multiplicity, has_ci));
            }
        }
        OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf => {
            append_welch_posthoc_runs(runs, &s.multiplicity, res, source_ds, has_ci);
        }
        OneWayMethod::KruskalWallis => {
            runs.push(plain(" "));
            runs.extend(describe_dunn_multiplicity_runs(&s.multiplicity, source_ds, "rank-sum"));
        }
        OneWayMethod::Friedman => {
            if s.multiplicity.method.is_pairwise_adjustment()
                || matches!(
                    s.multiplicity.method,
                    MultiplicityMethod::DunnRankSum | MultiplicityMethod::FisherLsd | MultiplicityMethod::Dunnett { .. }
                )
            {
                runs.push(plain(" "));
                runs.extend(describe_dunn_multiplicity_runs(&s.multiplicity, source_ds, "within-block mean rank"));
            } else {
                runs.push(plain(" Post-hoc pairwise comparisons were not computed for the Friedman rank test."));
            }
        }
    }
}

pub(super) fn describe_ancova(s: &AncovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let ss_label = match s.ss_type {
        SumOfSquaresType::TypeIII => "Type III (marginal) sums of squares",
        SumOfSquaresType::TypeI => "Type I (sequential, covariates entered prior to group) sums of squares",
    };
    let mut runs = vec![plain("One-way analysis of covariance (ANCOVA; Maxwell & Delaney 2004; Kutner et al. 2005) ")];
    if let Some(ds) = source_ds {
        match &ds.archetype {
            TableArchetype::MultipleVariables(_) => {
                runs.push(plain("modeled response "));
                runs.push(code(column_title_at(source_ds, s.response_column)));
                runs.push(plain(" across grouping factor "));
                runs.push(code(column_title_at(source_ds, s.group_column)));
                if !s.covariate_columns.is_empty() {
                    runs.push(plain(" adjusting for continuous covariate(s) "));
                    push_code_list(&mut runs, s.covariate_columns.iter().map(|&c| column_title_at(source_ds, c)));
                }
                runs.push(plain(format!(" using {ss_label}.")));
            }
            TableArchetype::Xy(xy) => {
                let x_lbl = if xy.x_title.trim().is_empty() { "X" } else { xy.x_title.trim() };
                runs.push(plain("compared Y data sets as grouping levels adjusting for continuous covariate "));
                runs.push(code(x_lbl));
                runs.push(plain(format!(" using {ss_label}.")));
            }
            _ => {
                runs.push(plain(format!("evaluated group differences adjusted for continuous covariate(s) using {ss_label}.")));
            }
        }
    } else {
        runs.push(plain(format!("evaluated group differences adjusted for continuous covariate(s) using {ss_label}.")));
    }
    runs.push(plain(" Estimated marginal (adjusted) group means and standard errors were evaluated at the grand covariate mean(s)."));
    if s.test_homogeneity_of_slopes {
        if !res.is_computed_up_to_date() || res.tabs.iter().any(|t| t.id == "ancova-homogeneity") {
            runs.push(plain(
                " Homogeneity of regression slopes was tested via the group-by-covariate interaction F-test comparing separate-slope and common-slope models.",
            ));
        } else {
            runs.push(plain(
                " Homogeneity-of-slopes interaction testing was requested but skipped due to insufficient residual degrees of freedom or rank deficiency in the interaction model.",
            ));
        }
    }
    if s.compute_effect_sizes {
        runs.push(plain(" Partial eta-squared and partial omega-squared effect sizes were reported for the group factor and each covariate."));
    }
    if s.multiplicity.method != MultiplicityMethod::None {
        let has_ci = result_has_posthoc_ci(res);
        runs.push(plain(" Covariate-adjusted pairwise group comparisons: "));
        runs.extend(describe_multiplicity_runs(&s.multiplicity, has_ci));
        append_ancova_control_clause(&mut runs, s, res, source_ds);
    }
    vec![ReportBlock::Paragraph(runs)]
}

#[allow(clippy::cast_possible_truncation)]
fn ancova_cell_category_label(cell: &Cell) -> Option<String> {
    if cell.excluded {
        return None;
    }
    match &cell.value {
        curvebook_doc::CellValue::Empty => None,
        curvebook_doc::CellValue::Text(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
        }
        curvebook_doc::CellValue::Number(v) if v.is_finite() => {
            let vn = if *v == 0.0 { 0.0 } else { *v };
            let rounded = vn.round();
            if (vn - rounded).abs() <= 1e-12 && rounded.abs() < 1e15 { Some(format!("{}", rounded as i64)) } else { Some(format!("{vn}")) }
        }
        _ => None,
    }
}

fn ancova_group_levels(s: &AncovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<String> {
    if let Some(tab) = res.tabs.iter().find(|t| t.id == "ancova-adjusted-means")
        && !tab.row_labels.is_empty()
    {
        return tab.row_labels.clone();
    }
    let Some(ds) = source_ds else {
        return Vec::new();
    };
    match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let Some(y_var) = mv.variables.get(s.response_column) else {
                return Vec::new();
            };
            let Some(g_var) = mv.variables.get(s.group_column) else {
                return Vec::new();
            };
            let mut levels = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for r in 0..mv.row_count() {
                let Some(_) = y_var.cells.get(r).and_then(Cell::active_number).filter(|v| v.is_finite()) else {
                    continue;
                };
                let Some(g_lbl) = g_var.cells.get(r).and_then(ancova_cell_category_label) else {
                    continue;
                };
                let covs_ok = s
                    .covariate_columns
                    .iter()
                    .all(|&c| mv.variables.get(c).and_then(|v| v.cells.get(r)).and_then(Cell::active_number).is_some_and(f64::is_finite));
                if covs_ok && seen.insert(g_lbl.clone()) {
                    levels.push(g_lbl);
                }
            }
            if levels.len() >= 2 { levels } else { g_var.ordered_levels_with(&g_var.level_order).into_iter().map(|lv| lv.level).collect() }
        }
        TableArchetype::Xy(xy) => {
            let selected: Vec<usize> = if res.analysis.selected_data_sets.is_empty() {
                (0..xy.data_sets.len()).collect()
            } else {
                res.analysis.selected_data_sets.iter().copied().filter(|&c| c < xy.data_sets.len()).collect()
            };
            selected.into_iter().map(|c| column_title_at(Some(ds), c)).collect()
        }
        _ => Vec::new(),
    }
}

fn append_ancova_control_clause(runs: &mut Vec<TextRun>, s: &AncovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) {
    let levels = ancova_group_levels(s, res, source_ds);
    let level_at = |idx: usize| levels.get(idx).cloned().unwrap_or_else(|| format!("Group {}", idx + 1));
    if let Some(control_idx) = s.multiplicity.effective_control_column() {
        push_labeled_code(runs, " Control group level for post-hoc comparisons: ", level_at(control_idx), ".");
    } else if let Some(pairs) = s.multiplicity.selected_pairs.as_deref() {
        push_selected_pairs_clause(
            runs,
            format!(" Planned pairwise comparisons evaluated {} selected group pair(s): ", pairs.len()),
            pairs,
            level_at,
        );
    }
}

pub(super) fn append_welch_posthoc_runs(
    runs: &mut Vec<TextRun>,
    mult: &MultiplicitySpec,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
    has_ci: bool,
) {
    runs.push(plain(" "));
    match mult.method {
        MultiplicityMethod::None => {
            runs.push(plain("Post-hoc pairwise comparisons were not requested (none computed)."));
        }
        MultiplicityMethod::DunnRankSum => {
            if matches!(res.status, ResultStatus::Failed { .. }) {
                runs.push(plain("The requested rank-sum post-hoc procedure is incompatible with Welch/Brown-Forsythe ANOVA."));
            } else {
                runs.push(plain("Post-hoc pairwise comparisons were not computed."));
            }
        }
        MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3 => {
            runs.extend(describe_multiplicity_runs(mult, has_ci));
            append_control_clause(runs, mult, source_ds);
        }
        MultiplicityMethod::TukeyHsd | MultiplicityMethod::NewmanKeuls | MultiplicityMethod::Duncan => {
            let eff_mult = MultiplicitySpec { method: MultiplicityMethod::GamesHowell, ..mult.clone() };
            runs.extend(describe_multiplicity_runs(&eff_mult, has_ci));
        }
        MultiplicityMethod::Dunnett { control_column } => {
            let ctrl_name = column_title_at(source_ds, control_column);
            let thresh = format_exact_float(mult.threshold);
            let ci_note = if mult.report_confidence_intervals && has_ci { " with multiplicity-adjusted confidence intervals" } else { "" };
            runs.push(plain("Control column for post-hoc comparisons: "));
            runs.push(code(ctrl_name));
            runs.extend(multiplicity_adjustment_clause(
                ". Multiple comparisons used unequal-variance Welch t comparisons versus the control group with heteroscedastic Dunnett loadings and Satterthwaite degrees of freedom at ",
                false,
                &thresh,
                format!("{ci_note}."),
            ));
        }
        MultiplicityMethod::LinearTrend => {
            runs.push(plain(
                "A heteroscedastic polynomial test for linear trend across ordered groups was performed using per-group variances and Welch-Satterthwaite denominator degrees of freedom.",
            ));
        }
        m if m.is_pairwise_adjustment() || matches!(m, MultiplicityMethod::Scheffe | MultiplicityMethod::FisherLsd) => {
            runs.push(plain("Per-pair Welch unequal-variance t tests with Welch-Satterthwaite degrees of freedom were evaluated: "));
            runs.extend(describe_multiplicity_runs(mult, has_ci));
            append_control_clause(runs, mult, source_ds);
        }
        _ => {}
    }
}

fn append_control_clause(runs: &mut Vec<TextRun>, mult: &MultiplicitySpec, source_ds: Option<&DataSheet>) {
    if let Some(control_column) = mult.effective_control_column() {
        push_labeled_code(runs, " Control column for post-hoc comparisons: ", column_title_at(source_ds, control_column), ".");
    } else if let Some(pairs) = mult.selected_pairs.as_deref() {
        push_selected_pairs_clause(runs, format!(" Planned pairwise comparisons evaluated {} selected pair(s): ", pairs.len()), pairs, |i| {
            column_title_at(source_ds, i)
        });
    }
}

fn df_method_label(df_method: MixedModelDfMethod) -> &'static str {
    match df_method {
        MixedModelDfMethod::KenwardRoger => "Kenward-Roger",
        MixedModelDfMethod::Satterthwaite => "Satterthwaite",
    }
}

fn is_mv_three_way_rm(s: &FactorialAnovaSpec) -> bool {
    !s.multifactor_columns.is_empty() && s.three_way_rm_factors.is_some_and(|flags| flags.iter().any(|&f| f))
}

fn reml_hit_zero_boundary(res: &ResultSheet) -> bool {
    if !res.is_computed_up_to_date() {
        return true;
    }
    let checklist_boundary = res
        .checklist
        .iter()
        .any(|c| c.assumption == "REML convergence and variance boundaries" && c.status == ChecklistStatus::Info);
    let footnote_boundary = res.tabs.iter().filter(|t| t.id == "mixed-reml").flat_map(|t| t.footnotes.iter()).any(|f| {
        f.contains("DropZeroRandomTerm policy") || f.contains("LegacyFallback policy") || f.contains("zero boundary") || f.contains("at zero")
    });
    checklist_boundary || footnote_boundary
}

fn resolve_factorial_rm_estimator(s: &FactorialAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> RmEstimator {
    if is_mv_three_way_rm(s) {
        return RmEstimator::ClassicalBalancedOls;
    }
    if s.repeated_measures == RepeatedMeasuresDesign::None || !s.multifactor_columns.is_empty() {
        return RmEstimator::None;
    }
    let has_est_diag = |needle: &str| {
        res.checklist
            .iter()
            .any(|c| c.assumption == "Repeated-measures estimator" && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains(needle)))
    };
    if res.tabs.iter().any(|t| t.id == "ar1-reml" || t.id == "ar1-reml-covariance" || t.id == "ar1-reml-correlation") || has_est_diag("AR(1)") {
        return RmEstimator::Ar1Reml;
    }
    if res.tabs.iter().any(|t| t.id == "unstructured-reml-covariance" || t.id == "unstructured-reml-correlation") || has_est_diag("Unstructured") {
        return RmEstimator::UnstructuredReml;
    }
    if res.tabs.iter().any(|t| t.id == "mixed-reml") || has_est_diag("Compound Symmetry") {
        return RmEstimator::CompoundSymmetryReml;
    }
    if res.tabs.iter().any(|t| t.id == "rm-sphericity") || has_est_diag("Classical") {
        return RmEstimator::ClassicalBalancedOls;
    }
    if s.residual_covariance == ResidualCovariance::Ar1 {
        return RmEstimator::Ar1Reml;
    }
    if s.residual_covariance == ResidualCovariance::Unstructured {
        return RmEstimator::UnstructuredReml;
    }
    if s.mixed_effects_reml || s.three_way {
        return RmEstimator::CompoundSymmetryReml;
    }
    if s.fit_reml_on_missing
        && let Some(TableArchetype::Grouped(grouped)) = source_ds.map(|ds| &ds.archetype)
        && grouped.has_missing_replicates()
    {
        return RmEstimator::CompoundSymmetryReml;
    }
    RmEstimator::ClassicalBalancedOls
}

pub(super) fn describe_factorial_anova(s: &FactorialAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let design_label = if !s.multifactor_columns.is_empty() {
        format!("multifactor {}-way general linear model (up to order-{} interactions)", s.multifactor_columns.len(), s.max_interaction_order)
    } else if s.three_way {
        String::from("three-way factorial ANOVA")
    } else {
        String::from("two-way factorial ANOVA")
    };
    let ss_label = match s.ss_type {
        SumOfSquaresType::TypeI => "Type I (sequential)",
        SumOfSquaresType::TypeIII => "Type III (partial / marginal)",
    };
    let mv_three_way_rm = is_mv_three_way_rm(s);
    let rm_label = if mv_three_way_rm {
        "repeated measures on the specified within-subject factor(s)"
    } else {
        match s.repeated_measures {
            RepeatedMeasuresDesign::None => "no repeated-measures matching (all factors between-subjects)",
            RepeatedMeasuresDesign::RowFactorMatched => "repeated measures matched across the row factor",
            RepeatedMeasuresDesign::ColumnFactorMatched => "repeated measures matched across the column factor",
            RepeatedMeasuresDesign::BothFactorsMatched => "repeated measures matched across both row and column factors",
        }
    };
    let df_lbl = df_method_label(s.df_method);
    let rm_estimator = resolve_factorial_rm_estimator(s, res, source_ds);
    let reml_text = match rm_estimator {
        RmEstimator::None => String::new(),
        RmEstimator::Ar1Reml => format!(
            " Repeated-measures correlations were modeled with a first-order autoregressive AR(1) residual covariance structure (corr = rho^|i-j|) estimated by restricted maximum likelihood (REML) with {df_lbl} degrees of freedom."
        ),
        RmEstimator::UnstructuredReml => format!(
            " Repeated-measures correlations were modeled with an unstructured residual covariance matrix estimated by Cholesky restricted maximum likelihood (REML) with {df_lbl} degrees of freedom."
        ),
        RmEstimator::CompoundSymmetryReml => format!(
            " Repeated-measures mixed-effects restricted maximum likelihood (REML) with compound-symmetry covariance and {df_lbl} degrees of freedom was fitted."
        ),
        RmEstimator::ClassicalBalancedOls => String::from(
            " Complete repeated-measures cells were analyzed using classical balanced repeated-measures ANOVA (OLS) with Mauchly, Greenhouse-Geisser, and Huynh-Feldt sphericity diagnostics.",
        ),
    };
    let mut runs = vec![plain(format!("Factorial comparisons used {design_label} with {ss_label} sums of squares and {rm_label}.{reml_text}"))];
    if let Some(resp) = s.response_column {
        push_labeled_code(&mut runs, " Response variable: ", column_title_at(source_ds, resp), ".");
    }
    if rm_estimator == RmEstimator::ClassicalBalancedOls
        && let Some(msg) = match s.sphericity_correction {
            RmSphericityCorrection::None => None,
            RmSphericityCorrection::GreenhouseGeisser => {
                Some(" Repeated-measures F-test P values applied the Greenhouse-Geisser (1959) epsilon sphericity correction.")
            }
            RmSphericityCorrection::HuynhFeldt => {
                Some(" Repeated-measures F-test P values applied the Huynh-Feldt / Lecoutre epsilon sphericity correction.")
            }
        }
    {
        runs.push(plain(msg));
    }
    if rm_estimator == RmEstimator::CompoundSymmetryReml
        && let Some(msg) = match s.reml_zero_variance_policy {
            RemlZeroVariancePolicy::BoundAtZero => None,
            RemlZeroVariancePolicy::Unbounded => Some(" REML random-effect variance components were estimated without a lower zero bound."),
            RemlZeroVariancePolicy::DropZeroRandomTerm if reml_hit_zero_boundary(res) => {
                Some(" Zero random-effect variance components in REML were dropped and the reduced model was refitted.")
            }
            RemlZeroVariancePolicy::LegacyFallback if reml_hit_zero_boundary(res) => {
                Some(" REML zero-variance boundary fits fell back to ordinary OLS fixed-effects ANOVA.")
            }
            RemlZeroVariancePolicy::DropZeroRandomTerm | RemlZeroVariancePolicy::LegacyFallback => None,
        }
    {
        runs.push(plain(msg));
    }
    if let Some(flags) = s.three_way_rm_factors {
        runs.push(plain(format!(
            " Explicit three-way repeated-measures topology flags [factor_0={}, factor_1={}, factor_2={}] were applied.",
            flags[0], flags[1], flags[2]
        )));
    }
    if s.formula.is_some() {
        runs.push(plain(" An explicit selective-term model formula controlled included main effects and interactions."));
    }
    match s.comparison_family_mode {
        FactorialComparisonFamilyMode::Standard => {}
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor => {
            runs.push(plain(" Post-hoc comparisons restricted contrasts to cell means differing in one factor level."));
        }
        FactorialComparisonFamilyMode::PerSliceFamilies => {
            runs.push(plain(" Post-hoc multiplicity correction partitioned comparisons into per-slice simple-effect families."));
        }
        FactorialComparisonFamilyMode::TwoFactorFamilies => {
            runs.push(plain(" Post-hoc multiplicity correction partitioned comparisons into two-factor marginal families."));
        }
        FactorialComparisonFamilyMode::SingleGrandFamily => {
            runs.push(plain(" Post-hoc multiplicity correction pooled all contrasts into a single grand family."));
        }
        FactorialComparisonFamilyMode::PreselectedPairs => {
            runs.push(plain(format!(" Post-hoc comparisons evaluated {} preselected cell pair(s).", s.preselected_pairs.len())));
        }
    }
    for (enabled, msg) in [
        (s.swap_direction, " Pairwise contrast direction was reversed (B - A)."),
        (
            s.heteroscedasticity_test,
            " Residual heteroscedasticity was assessed via Spearman rank correlation of |residual| against predicted values.",
        ),
        (s.emit_consolidated_data_tab, " A consolidated tidy data tab was emitted."),
    ] {
        if enabled {
            runs.push(plain(msg));
        }
    }
    if s.compute_effect_sizes {
        let is_reml = matches!(rm_estimator, RmEstimator::UnstructuredReml | RmEstimator::CompoundSymmetryReml | RmEstimator::Ar1Reml);
        runs.push(plain(if is_reml {
            " Partial eta-squared effect sizes were calculated (total eta-squared is omitted for REML mixed-effects fits)."
        } else {
            " Partial eta-squared and eta-squared effect sizes were calculated."
        }));
    }
    runs.push(plain(" "));
    if s.multiplicity.method == MultiplicityMethod::None {
        runs.push(plain("Post-hoc pairwise comparisons were not requested (none computed)."));
    } else {
        runs.extend(describe_multiplicity_runs(&s.multiplicity, result_has_posthoc_ci(res)));
        if !s.multifactor_columns.is_empty()
            && let Some(TableArchetype::MultipleVariables(mv)) = source_ds.map(|ds| &ds.archetype)
        {
            append_mv_factorial_control_clause(&mut runs, s, mv);
        } else if let Some(ctrl_idx) = s.multiplicity.effective_control_column() {
            match s.control_factor {
                Some(0) => {
                    let ctrl_lbl = match source_ds.map(|ds| &ds.archetype) {
                        Some(TableArchetype::Grouped(g)) => {
                            g.row_titles.get(ctrl_idx).filter(|t| !t.trim().is_empty()).cloned().unwrap_or_else(|| format!("Row {}", ctrl_idx + 1))
                        }
                        _ => format!("Level {}", ctrl_idx + 1),
                    };
                    push_labeled_code(&mut runs, " Control row-factor level for post-hoc comparisons: ", ctrl_lbl, ".");
                }
                Some(1) => {
                    push_labeled_code(&mut runs, " Control column-factor level for post-hoc comparisons: ", column_title_at(source_ds, ctrl_idx), ".")
                }
                Some(f) => runs.push(plain(format!(" Control level index {} targeted factor {}.", ctrl_idx, f + 1))),
                None => {}
            }
        } else if let Some(pairs) = s.multiplicity.selected_pairs.as_deref() {
            let factor_desc = match s.control_factor {
                Some(0) => "row-factor",
                Some(1) => "column-factor",
                _ => "factor",
            };
            runs.push(plain(format!(" Planned pairwise comparisons evaluated {} selected {factor_desc} pair(s).", pairs.len())));
        }
    }
    para(runs)
}

fn append_mv_factorial_control_clause(runs: &mut Vec<TextRun>, s: &FactorialAnovaSpec, mv: &curvebook_doc::MultipleVariablesTable) {
    let factor_levels: Vec<Vec<String>> = s
        .multifactor_columns
        .iter()
        .map(|&col_idx| {
            mv.variables
                .get(col_idx)
                .map(|var| var.ordered_levels_with(&var.level_order).into_iter().map(|lv| lv.level).collect())
                .unwrap_or_default()
        })
        .collect();

    if let Some(ctrl_idx) = s.multiplicity.effective_control_column() {
        let (target_f, ctrl_lbl) = if let Some(f) = s.control_factor {
            let lbl = factor_levels.get(f).and_then(|lv| lv.get(ctrl_idx)).cloned().unwrap_or_else(|| format!("Level {}", ctrl_idx + 1));
            (f, lbl)
        } else if let Some((f, lbl)) =
            factor_levels.iter().enumerate().find_map(|(f, lv)| (lv.len() >= 2).then(|| lv.get(ctrl_idx).cloned().map(|lbl| (f, lbl))).flatten())
        {
            (f, lbl)
        } else {
            (0, format!("Level {}", ctrl_idx + 1))
        };
        push_labeled_code(runs, &format!(" Control factor-{} level for post-hoc comparisons: ", target_f + 1), ctrl_lbl, ".");
    } else if let Some(pairs) = s.multiplicity.selected_pairs.as_deref() {
        let (target_f, levels) = if let Some(f) = s.control_factor {
            (Some(f), factor_levels.get(f))
        } else if let Some((f, lv)) =
            factor_levels.iter().enumerate().find(|(_, lv)| lv.len() >= 2 && pairs.iter().all(|&(a, b)| lv.get(a).is_some() && lv.get(b).is_some()))
        {
            (Some(f), Some(lv))
        } else {
            (None, None)
        };
        let factor_desc = target_f.map_or_else(|| String::from("factor"), |f| format!("factor-{}", f + 1));
        push_selected_pairs_clause(
            runs,
            format!(" Planned pairwise comparisons evaluated {} selected {factor_desc} pair(s): ", pairs.len()),
            pairs,
            |idx| levels.and_then(|lv| lv.get(idx)).cloned().unwrap_or_else(|| format!("Level {}", idx + 1)),
        );
    }
}

pub(super) fn describe_nested(s: &NestedAnalysisSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let test_name = if s.two_group_t_test { "nested hierarchical t-test" } else { "nested hierarchical one-way ANOVA" };
    let df_lbl = df_method_label(s.df_method);
    let mut runs = vec![plain(format!(
        "Subcolumn technical/biological replicates nested within clusters were analyzed via a {test_name} (mixed-effects REML variance decomposition of cluster vs. residual variance with {df_lbl} denominator degrees of freedom). "
    ))];
    if s.two_group_t_test {
        runs.push(plain("Post-hoc pairwise comparisons were not computed because the nested t-test compares only two groups."));
        return vec![ReportBlock::Paragraph(runs)];
    }
    if s.multiplicity.method == MultiplicityMethod::None {
        runs.push(plain("Post-hoc pairwise comparisons were not requested (none computed)."));
        return vec![ReportBlock::Paragraph(runs)];
    }
    let has_posthoc_tab = res.tabs.iter().any(|t| t.id == "multiple-comparisons" || t.id == "linear-trend");
    let fewer_than_three = if res.is_computed_up_to_date() {
        !has_posthoc_tab
    } else if let Some(ds) = source_ds {
        let count = if res.analysis.selected_data_sets.is_empty() { ds.archetype.column_count() } else { res.analysis.selected_data_sets.len() };
        count < 3
    } else {
        false
    };
    if fewer_than_three {
        runs.push(plain("Post-hoc pairwise comparisons were not computed because fewer than three groups were analyzed."));
    } else if s.multiplicity.method == MultiplicityMethod::LinearTrend {
        runs.push(plain("A post-hoc test for linear trend across ordered group means was performed."));
    } else {
        append_control_clause(&mut runs, &s.multiplicity, source_ds);
        if s.multiplicity.effective_control_column().is_some() || s.multiplicity.selected_pairs.is_some() {
            runs.push(plain(" "));
        }
        runs.extend(describe_multiplicity_runs(&s.multiplicity, result_has_posthoc_ci(res)));
    }
    vec![ReportBlock::Paragraph(runs)]
}

pub(super) fn describe_bland_altman(s: &BlandAltmanSpec, source_ds: Option<&DataSheet>, conf_percent: f64) -> Vec<ReportBlock> {
    let (col_a, col_b) = match source_ds.map(|ds| &ds.archetype) {
        Some(TableArchetype::Xy(xy)) if s.xy_compare_x_vs_y.unwrap_or(xy.data_sets.len() == 1) => {
            let a = if xy.x_title.trim().is_empty() { String::from("X") } else { xy.x_title.clone() };
            let b = xy
                .data_sets
                .first()
                .map(|c| c.title.as_str())
                .filter(|t| !t.trim().is_empty())
                .map_or_else(|| String::from("Column 1"), str::to_owned);
            (a, b)
        }
        _ => (column_title_at(source_ds, s.column_a), column_title_at(source_ds, s.column_b)),
    };
    let scale = if s.percent_difference { "percentage differences relative to the pair mean" } else { "raw paired differences (A - B)" };
    let conf_pct = format_exact_float(conf_percent);
    vec![ReportBlock::Paragraph(vec![
        plain("Method agreement between "),
        code(col_a),
        plain(" and "),
        code(col_b),
        plain(format!(
            " was evaluated via Bland-Altman analysis of {scale} against pair averages, reporting mean bias, standard deviation of differences, and {conf_pct}% limits of agreement with confidence intervals."
        )),
    ])]
}

pub(super) fn describe_pvalue_stack(s: &PValueStackSpec, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let (threshold_sym, control, citation) = match s.method {
        PValueStackMethod::Bonferroni => ("alpha", "family-wise error rate (FWER)", "Dunn 1961; review: Shaffer 1995"),
        PValueStackMethod::HolmBonferroni => ("alpha", "family-wise error rate (FWER) step-down", "Holm 1979; review: Shaffer 1995"),
        PValueStackMethod::Hochberg => (
            "alpha",
            "family-wise error rate (FWER) step-up (assuming independent or positively dependent tests; Sarkar & Chang 1997; Sarkar 1998)",
            "Hochberg 1988; Wright 1992; review: Shaffer 1995",
        ),
        PValueStackMethod::Hommel => (
            "alpha",
            "family-wise error rate (FWER) closed-testing (assuming independent or positively dependent tests; Sarkar & Chang 1997; Sarkar 1998)",
            "Hommel 1988; Wright 1992; review: Shaffer 1995",
        ),
        PValueStackMethod::Sidak => ("alpha", "family-wise error rate (FWER)", "Šídák 1967; review: Shaffer 1995"),
        PValueStackMethod::HolmSidak => {
            ("alpha", "family-wise error rate (FWER) step-down", "Holm 1979; Holland & Copenhaver 1987; review: Shaffer 1995")
        }
        PValueStackMethod::BenjaminiHochberg => ("Q", "false discovery rate (FDR)", "Benjamini & Hochberg 1995; review: Shaffer 1995"),
        PValueStackMethod::TwoStageBky => {
            ("Q", "two-stage adaptive false discovery rate (FDR)", "Benjamini, Krieger, & Yekutieli 2006; review: Shaffer 1995")
        }
        PValueStackMethod::BenjaminiYekutieli => {
            ("Q", "false discovery rate (FDR) under arbitrary dependence", "Benjamini & Yekutieli 2001; review: Shaffer 1995")
        }
    };
    let mut runs = vec![plain("Raw P values ")];
    if let Some(col) = s.column {
        runs.push(plain("on "));
        runs.push(code(column_title_at(source_ds, col)));
    } else {
        runs.push(plain("across the selected P-value column(s)"));
    }
    runs.push(plain(format!(
        " were evaluated for statistical discovery using the {} procedure ({citation}) to control the {control} at {threshold_sym} = {}. Adjusted P values (or FDR q-values) and boolean discovery indicators preserve the original input row order and rank mapping.",
        s.method.label(),
        format_exact_float(s.threshold)
    )));
    vec![ReportBlock::Paragraph(runs)]
}

pub(super) fn describe_levene_test(s: &LeveneTestSpec) -> Vec<ReportBlock> {
    let text = match s.center {
        LeveneCenter::Median => {
            "Homogeneity of variances across the selected columns was assessed with the Brown-Forsythe test, a one-way ANOVA F test on absolute deviations from each group's median (Brown & Forsythe 1974), with DFn = k - 1 and DFd = N - k."
        }
        LeveneCenter::Mean => {
            "Homogeneity of variances across the selected columns was assessed with Levene's test, a one-way ANOVA F test on absolute deviations from each group's mean (Levene 1960), with DFn = k - 1 and DFd = N - k."
        }
    };
    vec![ReportBlock::Paragraph(vec![plain(text)])]
}

pub(super) fn describe_manova(s: &ManovaSpec, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let mut runs = vec![plain(
        "Joint differences in group mean vectors across multiple numeric responses were evaluated using one-way multivariate analysis of variance (MANOVA), computing Hypothesis (H) and Error (E) SSCP matrices and all four classical multivariate test criteria—Pillai's trace (Pillai 1955), Wilks' Lambda with Rao's F approximation (Wilks 1932; Rao 1951), Hotelling-Lawley trace, and Roy's largest root (Rencher 2002)—alongside follow-up univariate one-way ANOVA F tests for each response.",
    )];
    if let Some(g_col) = s.group_column {
        push_labeled_code(&mut runs, " Grouping variable: ", column_title_at(source_ds, g_col), ".");
    }
    if !s.response_columns.is_empty() {
        runs.push(plain(" Response variables: "));
        push_code_list(&mut runs, s.response_columns.iter().map(|&c| column_title_at(source_ds, c)));
        runs.push(plain("."));
    }
    para(runs)
}

fn result_has_posthoc_ci(res: &ResultSheet) -> bool {
    if !res.is_computed_up_to_date() {
        return true;
    }
    let mc_tabs: Vec<&ResultTab> = res.tabs.iter().filter(|t| t.kind == ResultTabKind::MultipleComparisons).collect();
    if mc_tabs.is_empty() {
        return true;
    }
    mc_tabs.iter().any(|tab| tab.rows.iter().any(|row| row.iter().any(|cell| matches!(cell, ResultCell::ConfidenceInterval { .. }))))
}

pub(super) fn describe_multiplicity_runs(mult: &MultiplicitySpec, ci_available: bool) -> Vec<TextRun> {
    let thresh = format_exact_float(mult.threshold);
    let ci_note = if mult.report_confidence_intervals && ci_available {
        match mult.method {
            MultiplicityMethod::TukeyHsd
            | MultiplicityMethod::Scheffe
            | MultiplicityMethod::Dunnett { .. }
            | MultiplicityMethod::Sidak
            | MultiplicityMethod::Bonferroni
            | MultiplicityMethod::DunnettT3
            | MultiplicityMethod::GamesHowell
            | MultiplicityMethod::TamhaneT2 => " with multiplicity-adjusted confidence intervals",
            MultiplicityMethod::FisherLsd | MultiplicityMethod::None => " with unadjusted confidence intervals",
            MultiplicityMethod::HolmBonferroni
            | MultiplicityMethod::Hochberg
            | MultiplicityMethod::Hommel
            | MultiplicityMethod::HolmSidak
            | MultiplicityMethod::NewmanKeuls
            | MultiplicityMethod::Duncan
            | MultiplicityMethod::BenjaminiHochbergFdr
            | MultiplicityMethod::BenjaminiYekutieliFdr
            | MultiplicityMethod::TwoStageBkyFdr
            | MultiplicityMethod::DunnRankSum
            | MultiplicityMethod::LinearTrend => "",
        }
    } else {
        ""
    };
    let (kind_lbl, is_fdr) = match mult.method {
        MultiplicityMethod::None => ("no post-hoc multiplicity correction (unadjusted pairwise comparisons)", false),
        MultiplicityMethod::TukeyHsd => ("Tukey's honestly significant difference (HSD) test across all pairs", false),
        MultiplicityMethod::Dunnett { .. } => ("Dunnett's many-to-one comparison against the designated control group", false),
        MultiplicityMethod::Sidak => ("Sidak FWER correction", false),
        MultiplicityMethod::Bonferroni => ("Bonferroni FWER correction", false),
        MultiplicityMethod::HolmBonferroni => ("Holm-Bonferroni step-down FWER correction (Holm 1979; review: Shaffer 1995)", false),
        MultiplicityMethod::Hochberg => (
            "Hochberg step-up FWER correction (Hochberg 1988; Wright 1992; assumes independent or positively dependent tests per Sarkar & Chang 1997 and Sarkar 1998; review: Shaffer 1995)",
            false,
        ),
        MultiplicityMethod::Hommel => (
            "Hommel closed-testing FWER correction (Hommel 1988; Wright 1992; assumes independent or positively dependent tests per Sarkar & Chang 1997 and Sarkar 1998; review: Shaffer 1995)",
            false,
        ),
        MultiplicityMethod::HolmSidak => ("Holm-Sidak step-down FWER correction", false),
        MultiplicityMethod::DunnettT3 => ("Dunnett's T3 unequal-variance pairwise correction", false),
        MultiplicityMethod::GamesHowell => ("Games-Howell unequal-variance pairwise correction", false),
        MultiplicityMethod::TamhaneT2 => ("Tamhane's T2 unequal-variance pairwise correction", false),
        MultiplicityMethod::DunnRankSum => ("Dunn's nonparametric rank-sum post-hoc procedure", false),
        MultiplicityMethod::LinearTrend => ("a post-hoc test for linear trend across ordered group means", false),
        MultiplicityMethod::BenjaminiHochbergFdr => {
            ("Benjamini-Hochberg step-up false discovery rate (FDR) control (Benjamini & Hochberg 1995; review: Shaffer 1995)", true)
        }
        MultiplicityMethod::BenjaminiYekutieliFdr => {
            ("Benjamini-Yekutieli arbitrary-dependence FDR control (Benjamini & Yekutieli 2001; review: Shaffer 1995)", true)
        }
        MultiplicityMethod::TwoStageBkyFdr => ("two-stage Benjamini-Krieger-Yekutieli adaptive FDR control", true),
        MultiplicityMethod::NewmanKeuls => ("Newman-Keuls studentized range step-down test", false),
        MultiplicityMethod::Duncan => (
            "Duncan's multiple range test (Duncan 1955; protection levels alpha_p = 1 - (1 - alpha)^(p - 1); does not guarantee strong FWER control for k > 2)",
            false,
        ),
        MultiplicityMethod::FisherLsd => ("Fisher's unprotected least significant difference (LSD)", false),
        MultiplicityMethod::Scheffe => ("Scheff\u{00e9}'s simultaneous linear-contrast FWER procedure (Scheff\u{00e9} 1953)", false),
    };
    if matches!(mult.method, MultiplicityMethod::None) {
        return vec![plain(format!("Multiple comparisons used {kind_lbl}{ci_note}."))];
    }
    multiplicity_adjustment_clause(format!("Multiple comparisons used {kind_lbl} at "), is_fdr, &thresh, format!("{ci_note}.")).to_vec()
}

fn dunn_adjustment_desc(method: MultiplicityMethod) -> (&'static str, bool) {
    match method {
        MultiplicityMethod::TamhaneT2 | MultiplicityMethod::Sidak => ("Sidak FWER adjustment", false),
        MultiplicityMethod::HolmBonferroni => ("Holm-Bonferroni step-down FWER adjustment (Holm 1979; review: Shaffer 1995)", false),
        MultiplicityMethod::Hochberg => (
            "Hochberg step-up FWER adjustment (Hochberg 1988; Wright 1992; assumes independent or positively dependent tests; review: Shaffer 1995)",
            false,
        ),
        MultiplicityMethod::Hommel => (
            "Hommel closed-testing FWER adjustment (Hommel 1988; Wright 1992; assumes independent or positively dependent tests; review: Shaffer 1995)",
            false,
        ),
        MultiplicityMethod::HolmSidak => ("Holm-Sidak step-down FWER adjustment", false),
        MultiplicityMethod::BenjaminiHochbergFdr => ("Benjamini-Hochberg step-up FDR control", true),
        MultiplicityMethod::BenjaminiYekutieliFdr => ("Benjamini-Yekutieli arbitrary-dependence FDR control", true),
        MultiplicityMethod::TwoStageBkyFdr => ("two-stage Benjamini-Krieger-Yekutieli adaptive FDR control", true),
        MultiplicityMethod::DunnRankSum
        | MultiplicityMethod::LinearTrend
        | MultiplicityMethod::TukeyHsd
        | MultiplicityMethod::NewmanKeuls
        | MultiplicityMethod::Duncan
        | MultiplicityMethod::Scheffe
        | MultiplicityMethod::GamesHowell
        | MultiplicityMethod::DunnettT3
        | MultiplicityMethod::Bonferroni
        | MultiplicityMethod::Dunnett { .. } => ("Bonferroni FWER adjustment", false),
        MultiplicityMethod::None | MultiplicityMethod::FisherLsd => ("no adjustment", false),
    }
}

pub(super) fn describe_dunn_multiplicity_runs(mult: &MultiplicitySpec, source_ds: Option<&DataSheet>, rank_scope: &str) -> Vec<TextRun> {
    let thresh = format_exact_float(mult.threshold);
    let (mut runs, lead_prefix, scope_suffix) = if let Some(pairs) = mult.selected_pairs.as_deref() {
        (Vec::new(), "", format!(" across {} selected pair(s)", pairs.len()))
    } else if let Some(control_column) = mult.effective_control_column() {
        (
            vec![plain("Control column for post-hoc comparisons: "), code(column_title_at(source_ds, control_column))],
            ". ",
            String::from(" against the control group"),
        )
    } else {
        (Vec::new(), "", String::new())
    };
    if matches!(mult.method, MultiplicityMethod::None | MultiplicityMethod::FisherLsd) {
        runs.push(plain(format!(
            "{lead_prefix}Multiple comparisons used unadjusted Dunn's nonparametric {rank_scope} pairwise z-tests{scope_suffix} (no multiplicity correction applied)."
        )));
    } else {
        let (adj_desc, is_fdr) = dunn_adjustment_desc(mult.method);
        runs.extend(multiplicity_adjustment_clause(
            format!("{lead_prefix}Multiple comparisons used Dunn's nonparametric {rank_scope} pairwise z-tests{scope_suffix} with {adj_desc} at "),
            is_fdr,
            &thresh,
            ".",
        ));
    }
    runs
}
