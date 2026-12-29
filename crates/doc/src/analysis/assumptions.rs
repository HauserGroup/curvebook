//! Declarative per-test null hypotheses, supporting/uncheckable assumptions (`SP8.3`), and
//! statistical default rationales with reviewer-ready sentences (`SP4.1`, `SP10.4`).
//!
//! References:
//! - Fay, M. P., & Proschan, M. A. (2010). Wilcoxon-Mann-Whitney or t-test? On assumptions for
//!   hypothesis tests and multiple interpretations of decision rules. *Statistics Surveys*, 4, 1–39.
//! - Lazic, S. E., Clarke-Williams, C. J., & Munafo, M. R. (2018). What exactly is 'N' in cell
//!   culture and animal experiments? *PLOS Biology*, 16(4), e2005282.
//! - Pocock, S. J., Clayton, T. C., & Altman, D. G. (2002). Survival plots of time-to-event
//!   outcomes in clinical trials. *The Lancet*, 359(9318), 1686–1689.
//! - Delacre, M., Lakens, D., & Leys, C. (2017). Why psychologists should by default use Welch's
//!   t-test instead of Student's t-test. *International Review of Social Psychology*, 30(1), 92–101.
//! - Delacre, M., Leys, C., Mora, Y. L., & Lakens, D. (2019). Taking parametric assumptions
//!   seriously: arguments for the use of Welch's F-test instead of the classical F-test in one-way
//!   ANOVA. *International Review of Social Psychology*, 32(1), 13.
//! - Games, P. A., & Howell, J. F. (1976). Pairwise multiple comparison procedures with unequal
//!   N's and/or variances. *Journal of Educational Statistics*, 1(2), 113–125.
//! - Bender, R., & Lange, S. (2001). Adjusting for multiple testing — when and how? *Journal of
//!   Clinical Epidemiology*, 54(4), 343–349.
//! - Weissgerber, T. L., Milic, N. M., Winham, S. J., & Garovic, V. D. (2015). Beyond bar and
//!   line graphs: time for a new data presentation paradigm. *PLOS Biology*, 13(4), e1002128.
//! - Kenward, M. G., & Roger, J. H. (1997). Small sample inference for fixed effects from
//!   restricted maximum likelihood. *Biometrics*, 53(3), 983–997.
//! - Wasserstein, R. L., & Lazar, N. A. (2016). The ASA statement on p-values: context, process,
//!   and purpose. *The American Statistician*, 70(2), 129–133.
//! - Tol, P. (2021). *Colour Schemes*, SRON/EPS/TN/09-002.
//! - Holm, S. (1979). A simple sequentially rejective multiple test procedure. *Scandinavian
//!   Journal of Statistics*, 6(2), 65–70.

use super::{
    AnalysisKind, ContingencyMethod, CorrelationMethod, FitMethod, GlmFamily, LognormalRowTestMode, MixedModelDfMethod, MultiplicityErrorRate,
    MultivariateSpec, NonlinearFitSpec, OneWayMethod, SurvivalAnalysisSpec, TwoGroupMethod,
};
use crate::result::{ResultSheet, ResultTabKind, RuntimePValueMethod};

/// Stated null hypothesis, supporting statistical assumptions, and uncheckable design assumptions
/// for a statistical test family (`SP8.3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestAssumptionsSpec {
    /// Human-readable test or model label.
    pub test_label: &'static str,
    /// Exact null hypothesis tested under the reported *P* value.
    pub null_hypothesis: &'static str,
    /// Distributional, structural, or model assumptions required for the reported interpretation.
    pub supporting_assumptions: &'static str,
    /// Design assumptions that the observed data alone cannot verify.
    pub uncheckable_assumptions: &'static str,
}

impl TestAssumptionsSpec {
    /// Format a concise plain-language summary suitable for the `Assumptions` details drawer and
    /// methods report (`SP8.3`).
    #[must_use]
    pub fn format_summary(&self) -> String {
        format!(
            "Null hypothesis: {} Supporting assumptions: {} Uncheckable design assumptions: {}",
            self.null_hypothesis, self.supporting_assumptions, self.uncheckable_assumptions
        )
    }
}

const UNCHECKABLE_INDEPENDENT_GROUPS: &str =
    "Independent experimental units (biological replicates, not technical sub-replicates) and representative sampling from the target populations.";
const UNCHECKABLE_PAIRED_OR_RM: &str = "Independent subjects/blocks (experimental units), valid within-subject pairing or matching without unmodeled carryover, and representative sampling.";
const UNCHECKABLE_ONE_SAMPLE: &str = "Independent experimental units and representative sampling from the target population.";
const UNCHECKABLE_REGRESSION: &str =
    "Independent experimental units, correctly specified functional form without unmeasured confounding, and representative sampling.";
const UNCHECKABLE_SURVIVAL: &str = "Independent experimental units, non-informative censoring (censoring unrelated to prognosis), representative sampling, and adequate follow-up (review median follow-up and number at risk).";

/// Return `true` when `result` actually executed a mixed-effects REML model (as recorded by its
/// emitted REML variance/covariance tabs or REML log-likelihood/AIC scalars, excluding non-REML
/// unstructured shrinkage fallbacks).
#[must_use]
pub fn result_used_mixed_effects_reml(result: &ResultSheet) -> bool {
    result.tabs.iter().any(|t| matches!(t.id.as_str(), "mixed-reml" | "ar1-reml") || t.title.contains("(REML)"))
        || result.scalars.iter().any(|s| s.key == "REML log-likelihood" || s.key == "REML AIC")
}

/// Return `true` when `result` executed the small-sample regularized SPD shrinkage fallback
/// instead of unstructured mixed-effects REML (`CB-1612`).
#[must_use]
pub fn result_used_unstructured_shrinkage_fallback(result: &ResultSheet) -> bool {
    result.tabs.iter().any(|t| t.title.contains("Shrinkage Fallback") || t.title.contains("REML Not Fitted"))
        || result.scalars.iter().any(|s| s.key == "Mean diagonal variance (shrinkage fallback)" || s.key == "Fallback denominator df")
}

/// Look up the declarative stated null hypothesis and supporting/uncheckable assumptions for
/// the executed analysis stored in `result` (`SP8.3`, CB-1724).
///
/// Unlike [`test_assumptions_for_kind`], this inspects `result` so repeated-measures analyses
/// that switched at runtime to mixed-effects REML or the unstructured shrinkage fallback, as well
/// as contingency analyses that ran one-way goodness-of-fit or Fisher fallbacks, report the
/// assumptions of the estimator that actually executed.
#[must_use]
pub fn test_assumptions_for_result(result: &ResultSheet) -> Option<TestAssumptionsSpec> {
    let used_reml = result_used_mixed_effects_reml(result);
    let used_shrinkage = result_used_unstructured_shrinkage_fallback(result);
    match &result.analysis.kind {
        AnalysisKind::OneWayAnova(spec) => {
            Some(if used_shrinkage { one_way_shrinkage_assumptions(spec.method) } else { one_way_assumptions(spec.method, used_reml) })
        }
        AnalysisKind::FactorialAnova(spec) => {
            Some(if used_shrinkage { factorial_shrinkage_assumptions() } else { factorial_assumptions(spec, used_reml) })
        }
        AnalysisKind::Contingency(spec) => Some(contingency_assumptions_for_result(spec.method, result)),
        other => test_assumptions_for_kind(other),
    }
}

fn one_way_shrinkage_assumptions(method: OneWayMethod) -> TestAssumptionsSpec {
    let is_lognormal = matches!(method, OneWayMethod::LognormalRepeatedMeasures { .. });
    TestAssumptionsSpec {
        test_label: if is_lognormal {
            "Lognormal repeated-measures shrinkage fallback (REML skipped)"
        } else {
            "Repeated-measures shrinkage fallback (REML skipped)"
        },
        null_hypothesis: if is_lognormal {
            "H0: all condition geometric means are equal across matched subjects."
        } else {
            "H0: all condition population means are equal across matched subjects."
        },
        supporting_assumptions: if is_lognormal {
            "Strictly positive observations on the natural-log scale; unstructured REML was skipped due to insufficient subjects or residual df, using a regularized SPD moment covariance fallback with conservative between-subject denominator df (missing data assumed MAR)."
        } else {
            "Unstructured REML was skipped due to insufficient subjects or residual df; fixed-effect Wald inference uses a regularized SPD moment covariance fallback with conservative between-subject denominator df (missing data assumed MAR)."
        },
        uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
    }
}

fn factorial_shrinkage_assumptions() -> TestAssumptionsSpec {
    TestAssumptionsSpec {
        test_label: "Factorial repeated-measures shrinkage fallback (REML skipped)",
        null_hypothesis: "H0: each tested main effect and interaction equals zero across factor levels.",
        supporting_assumptions: "Unstructured REML was skipped due to insufficient subjects or residual df; fixed-effect Wald inference uses a regularized SPD moment covariance fallback with conservative between-subject denominator df (missing data assumed MAR).",
        uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
    }
}

fn contingency_assumptions_for_result(method: ContingencyMethod, result: &ResultSheet) -> TestAssumptionsSpec {
    if result.tabs.iter().any(|t| t.id == "parts-gof") {
        let is_g2 = matches!(method, ContingencyMethod::LikelihoodRatioG2);
        return TestAssumptionsSpec {
            test_label: if is_g2 { "Likelihood-ratio G-test goodness-of-fit" } else { "Pearson chi-square goodness-of-fit" },
            null_hypothesis: "H0: observed category proportions match the specified expected proportions.",
            supporting_assumptions: "Mutually exclusive category counts with adequate expected counts for the one-way chi-square goodness-of-fit approximation.",
            uncheckable_assumptions: UNCHECKABLE_ONE_SAMPLE,
        };
    }
    if method == ContingencyMethod::FisherExact {
        match result.runtime_p_value_method() {
            Some(RuntimePValueMethod::AsymptoticChiSquare) => {
                return TestAssumptionsSpec {
                    test_label: "Pearson chi-square fallback (from Fisher's exact)",
                    null_hypothesis: "H0: row and column variables are independent.",
                    supporting_assumptions: "Mutually exclusive categorical counts; large-sample asymptotic Pearson chi-square fallback was used instead of exact hypergeometric enumeration.",
                    uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
                };
            }
            Some(RuntimePValueMethod::MonteCarloPermutation { .. }) => {
                return TestAssumptionsSpec {
                    test_label: "Monte Carlo Fisher-Freeman-Halton test",
                    null_hypothesis: "H0: row and column variables are independent.",
                    supporting_assumptions: "Mutually exclusive categorical counts; Monte Carlo permutation approximation conditioning on observed row and column totals.",
                    uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
                };
            }
            _ => {}
        }
    }
    contingency_assumptions(method)
}

fn factorial_assumptions(spec: &super::FactorialAnovaSpec, mixed_effects_reml: bool) -> TestAssumptionsSpec {
    TestAssumptionsSpec {
        test_label: if mixed_effects_reml { "Factorial mixed-effects REML model" } else { "Factorial ANOVA" },
        null_hypothesis: "H0: each tested main effect and interaction equals zero across factor levels.",
        supporting_assumptions: if mixed_effects_reml {
            "Normally distributed subject random effects and residuals under the chosen covariance structure; missing data assumed missing at random (MAR)."
        } else if spec.repeated_measures != super::RepeatedMeasuresDesign::None {
            "Approximately normal within-subject residuals with constant variance across cells and sphericity (relaxed by Greenhouse-Geisser / Huynh-Feldt corrections)."
        } else {
            "Approximately normal residuals with constant variance across cells."
        },
        uncheckable_assumptions: if mixed_effects_reml || spec.repeated_measures != super::RepeatedMeasuresDesign::None {
            UNCHECKABLE_PAIRED_OR_RM
        } else {
            UNCHECKABLE_INDEPENDENT_GROUPS
        },
    }
}

/// Look up the declarative stated null hypothesis and supporting/uncheckable assumptions for
/// `kind` (`SP8.3`, sourced from `docs/reference/analyses.md`).
///
/// Returns `None` for non-inferential transforms, simulations, or imported snapshots.
#[must_use]
pub fn test_assumptions_for_kind(kind: &AnalysisKind) -> Option<TestAssumptionsSpec> {
    match kind {
        AnalysisKind::TwoGroupComparison(spec) => Some(two_group_assumptions(spec.method)),
        AnalysisKind::OneWayAnova(spec) => Some(one_way_assumptions(spec.method, spec.mixed_effects_reml)),
        AnalysisKind::FactorialAnova(spec) => Some(factorial_assumptions(spec, spec.mixed_effects_reml)),
        AnalysisKind::Ancova(_) => Some(TestAssumptionsSpec {
            test_label: "One-way ANCOVA",
            null_hypothesis: "H0: covariate-adjusted group means are equal.",
            supporting_assumptions: "Linear response-covariate relationship, parallel group slopes (homogeneity of regression slopes), and homoscedastic normal residuals.",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        }),
        AnalysisKind::NestedComparison(_) => Some(TestAssumptionsSpec {
            test_label: "Nested mixed-effects comparison",
            null_hypothesis: "H0: fixed-effect treatment means are equal after accounting for subcolumn cluster variance.",
            supporting_assumptions: "Normally distributed cluster random intercepts and within-cluster residuals with constant variance.",
            uncheckable_assumptions: "Independent top-level experimental units (clusters), valid nesting hierarchy, and representative sampling.",
        }),
        AnalysisKind::MultipleRowTTests(spec) => Some(multiple_row_assumptions(spec)),
        AnalysisKind::Contingency(spec) => Some(contingency_assumptions(spec.method)),
        AnalysisKind::CochranMantelHaenszel(_) => Some(TestAssumptionsSpec {
            test_label: "Cochran-Mantel-Haenszel stratified test",
            null_hypothesis: "H0: conditional odds ratio equals 1 across all strata.",
            supporting_assumptions: "Common odds ratio across strata (assess homogeneity with Breslow-Day / Woolf diagnostics) and fixed stratum margins.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        }),
        AnalysisKind::Survival(spec) => Some(survival_assumptions(spec)),
        AnalysisKind::CompetingRisks(_) => Some(TestAssumptionsSpec {
            test_label: "Competing-risks cumulative incidence (Gray's test)",
            null_hypothesis: "H0: subdistribution cumulative incidence functions for the cause of interest are equal across groups.",
            supporting_assumptions: "Mutually exclusive competing event types and non-informative right censoring.",
            uncheckable_assumptions: UNCHECKABLE_SURVIVAL,
        }),
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { method, spearman_rank }) => {
            let eff = method.unwrap_or(if *spearman_rank { CorrelationMethod::Spearman } else { CorrelationMethod::Pearson });
            Some(correlation_assumptions(eff))
        }
        AnalysisKind::LinearRegression(spec) => Some(if spec.deming_model_ii {
            TestAssumptionsSpec {
                test_label: "Deming (errors-in-variables) regression",
                null_hypothesis: "H0: methods agree without systematic bias (intercept = 0 and slope = 1).",
                supporting_assumptions: "Linear relationship with known or accurately specified X/Y error variance ratio (lambda) and approximately normal errors.",
                uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
            }
        } else {
            TestAssumptionsSpec {
                test_label: "Ordinary linear regression",
                null_hypothesis: "H0: population slope equals zero (no linear association between X and Y).",
                supporting_assumptions: "Linear mean relationship, homoscedastic normal residuals around the fitted line, and negligible measurement error in X.",
                uncheckable_assumptions: UNCHECKABLE_REGRESSION,
            }
        }),
        AnalysisKind::SimpleLogisticRegression(_) => Some(TestAssumptionsSpec {
            test_label: "Logistic regression",
            null_hypothesis: "H0: regression coefficients equal zero (odds ratio = 1).",
            supporting_assumptions: "Bernoulli binary outcomes, linear log-odds relationship in predictors, and absence of complete separation.",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        }),
        AnalysisKind::GeneralizedLinearModel(spec) => Some(glm_assumptions(spec.family)),
        AnalysisKind::NonlinearRegression(spec) => nonlinear_assumptions(spec),
        AnalysisKind::RocCurve(_) => Some(TestAssumptionsSpec {
            test_label: "ROC curve analysis",
            null_hypothesis: "H0: area under the ROC curve equals 0.5 (no discrimination beyond chance).",
            supporting_assumptions: "Verified binary reference standard; data-driven cutpoints (Youden J) are exploratory unless validated on independent data.",
            uncheckable_assumptions: "Independent experimental units, error-free reference classification, and case-control spectrum matching the target clinical or assay population.",
        }),
        AnalysisKind::BlandAltman(_) => Some(TestAssumptionsSpec {
            test_label: "Bland-Altman method agreement",
            null_hypothesis: "Descriptive agreement analysis (bias and limits of agreement at the selected confidence level); optional bias check tests H0: mean difference = 0.",
            supporting_assumptions: "Differences are approximately normal with constant scatter across the measurement range (check proportional bias and funneling).",
            uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
        }),
        AnalysisKind::PassingBablok(_) => Some(TestAssumptionsSpec {
            test_label: "Passing-Bablok regression",
            null_hypothesis: "H0: methods agree without systematic bias (intercept = 0 and slope = 1).",
            supporting_assumptions: "Linear, positively correlated relationship between continuous methods with measurement error in both X and Y.",
            uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
        }),
        AnalysisKind::LeveneTest(_) => Some(TestAssumptionsSpec {
            test_label: "Levene / Brown-Forsythe variance homogeneity test",
            null_hypothesis: "H0: population variances are equal across all groups.",
            supporting_assumptions: "Continuous outcomes; median-centered Brown-Forsythe is robust to skewed distributions, while failure to reject does not prove equal variances.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        }),
        AnalysisKind::Manova(_) => Some(TestAssumptionsSpec {
            test_label: "One-way MANOVA",
            null_hypothesis: "H0: multivariate group mean vectors are equal across all outcomes.",
            supporting_assumptions: "Multivariate normal residuals with homogeneous covariance matrices across groups.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        }),
        AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::OutlierDetection(_)
        | AnalysisKind::FrequencyDistribution(_)
        | AnalysisKind::RowStatistics(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::Multivariate(_)
        | AnalysisKind::PValueStack(_)
        | AnalysisKind::PowerAnalysis(_)
        | AnalysisKind::MonteCarloSimulation(_)
        | AnalysisKind::Transform(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::CurveCalculus(_)
        | AnalysisKind::FractionOfTotal(_)
        | AnalysisKind::ImportedSnapshot(_) => None,
    }
}

fn multiple_row_assumptions(spec: &super::MultipleRowTestsSpec) -> TestAssumptionsSpec {
    let unadjusted = spec.multiplicity.method.is_unadjusted();
    let is_lognormal = spec.lognormal_mode != LognormalRowTestMode::None;
    let supporting_assumptions = match (spec.nonparametric, is_lognormal, spec.assume_equal_sd || spec.is_paired(), unadjusted) {
        (true, _, _, true) => {
            "Rank-based per-row comparisons (Mann-Whitney stochastic equality or Wilcoxon symmetric paired differences), evaluated without multiplicity adjustment across rows."
        }
        (true, _, _, false) => {
            "Rank-based per-row comparisons (Mann-Whitney stochastic equality or Wilcoxon symmetric paired differences) adjusted across the tested row family."
        }
        (false, true, _, true) => {
            "Strictly positive per-row observations that are approximately normal on the natural-log scale (lognormal or ratio-paired t-tests), evaluated without multiplicity adjustment across rows."
        }
        (false, true, _, false) => {
            "Strictly positive per-row observations that are approximately normal on the natural-log scale (lognormal or ratio-paired t-tests), adjusted across the tested row family."
        }
        (false, false, true, true) => {
            "Per-row normal errors with equal group variances (or paired differences), evaluated without multiplicity adjustment across rows."
        }
        (false, false, true, false) => {
            "Per-row normal errors with equal group variances (or paired differences), adjusted across the tested row family."
        }
        (false, false, false, true) => {
            "Per-row normal errors allowing unequal group variances (Welch), evaluated without multiplicity adjustment across rows."
        }
        (false, false, false, false) => "Per-row normal errors allowing unequal group variances (Welch), adjusted across the tested row family.",
    };
    TestAssumptionsSpec {
        test_label: "Multiple row-wise comparisons",
        null_hypothesis: "H0: no difference between groups within each tested row.",
        supporting_assumptions,
        uncheckable_assumptions: if spec.is_paired() { UNCHECKABLE_PAIRED_OR_RM } else { UNCHECKABLE_INDEPENDENT_GROUPS },
    }
}

fn nonlinear_assumptions(spec: &NonlinearFitSpec) -> Option<TestAssumptionsSpec> {
    if spec.plot_distribution.is_some() || spec.plot_function_only {
        return None;
    }
    Some(match spec.method {
        FitMethod::RobustCauchy => TestAssumptionsSpec {
            test_label: "Robust nonlinear regression (Cauchy loss)",
            null_hypothesis: "Robust point-estimation fit (Motulsky & Brown Cauchy loss); formal hypothesis tests and standard confidence intervals are omitted in robust mode.",
            supporting_assumptions: "Specified parametric curve represents the central trend; heavy-tailed Cauchy loss downweights extreme outliers without assuming Gaussian residuals.",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        },
        FitMethod::PoissonDeviance => TestAssumptionsSpec {
            test_label: "Nonlinear Poisson-deviance regression",
            null_hypothesis: "H0 (for model comparisons): the simpler nested count model describes the data as well as the fuller model.",
            supporting_assumptions: "Non-negative count responses with variance proportional to the mean (Poisson likelihood with fixed dispersion phi = 1) and correctly specified mean curve.",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        },
        FitMethod::LeastSquares | FitMethod::RoutOutlierElimination { .. } => TestAssumptionsSpec {
            test_label: "Nonlinear least-squares regression",
            null_hypothesis: "H0 (for model comparisons): the simpler nested model describes the data as well as the fuller model.",
            supporting_assumptions: "Specified parametric curve accurately represents the mean response; residuals follow the chosen weighting variance model and are approximately normal for standard intervals.",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        },
    })
}

fn two_group_assumptions(method: TwoGroupMethod) -> TestAssumptionsSpec {
    match method {
        TwoGroupMethod::WelchT => TestAssumptionsSpec {
            test_label: "Welch's unequal-variance t-test",
            null_hypothesis: "H0: population means of the two groups are equal (mu_A = mu_B).",
            supporting_assumptions: "Approximately normal group distributions (or sufficient n for the central limit theorem); does not assume equal variances.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        TwoGroupMethod::UnpairedT => TestAssumptionsSpec {
            test_label: "Unpaired Student's t-test",
            null_hypothesis: "H0: population means of the two groups are equal (mu_A = mu_B).",
            supporting_assumptions: "Approximately normal group distributions and equal population variances (homoscedasticity).",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        TwoGroupMethod::PairedT => TestAssumptionsSpec {
            test_label: "Paired t-test",
            null_hypothesis: "H0: mean of paired differences equals zero (mu_diff = 0).",
            supporting_assumptions: "Paired differences (A - B) are approximately normal (individual group margins need not be normal).",
            uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
        },
        TwoGroupMethod::RatioPairedT => TestAssumptionsSpec {
            test_label: "Ratio paired t-test",
            null_hypothesis: "H0: geometric mean of paired ratios equals 1 (mean log-ratio = 0).",
            supporting_assumptions: "Strictly positive paired observations whose log-ratios ln(A / B) are approximately normal.",
            uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
        },
        TwoGroupMethod::LognormalUnpairedT => TestAssumptionsSpec {
            test_label: "Lognormal unpaired t-test",
            null_hypothesis: "H0: population geometric means are equal (geometric mean ratio = 1).",
            supporting_assumptions: "Strictly positive values that are approximately normal with equal variances on the natural-log scale.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        TwoGroupMethod::LognormalWelchT => TestAssumptionsSpec {
            test_label: "Lognormal Welch's t-test",
            null_hypothesis: "H0: population geometric means are equal (geometric mean ratio = 1).",
            supporting_assumptions: "Strictly positive values that are approximately normal on the natural-log scale; does not assume equal log-scale variances.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        TwoGroupMethod::MannWhitneyU => TestAssumptionsSpec {
            test_label: "Mann-Whitney U (Wilcoxon rank-sum) test",
            null_hypothesis: "H0: stochastic equality P(X > Y) + 0.5*P(X = Y) = 0.5 (no systematic rank dominance).",
            supporting_assumptions: "Ordinal or continuous outcomes. Interpreting the test or Hodges-Lehmann estimate as a pure difference in medians additionally requires identically shaped distributions differing only by a location shift (Fay & Proschan 2010).",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        TwoGroupMethod::BrunnerMunzel => TestAssumptionsSpec {
            test_label: "Brunner-Munzel test",
            null_hypothesis: "H0: stochastic equality P(X < Y) + 0.5*P(X = Y) = 0.5.",
            supporting_assumptions: "Ordinal or continuous outcomes; valid under unequal variances and differing distribution shapes.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        TwoGroupMethod::WilcoxonSignedRank => TestAssumptionsSpec {
            test_label: "Wilcoxon matched-pairs signed-rank test",
            null_hypothesis: "H0: distribution of paired differences is symmetric about zero (pseudomedian = 0).",
            supporting_assumptions: "Continuous or ordinal paired differences. Interpreting the test as a test of the median difference and the Hodges-Lehmann interval as a CI for the median requires symmetric paired differences.",
            uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
        },
        TwoGroupMethod::PairedSignTest => TestAssumptionsSpec {
            test_label: "Paired sign test",
            null_hypothesis: "H0: probability of a positive paired difference equals 0.5 (median difference = 0).",
            supporting_assumptions: "Ordinal or continuous paired differences; does not assume normality or symmetry (exact zeros are excluded from the binomial denominator).",
            uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
        },
        TwoGroupMethod::ShiftFunction => TestAssumptionsSpec {
            test_label: "Decile shift function",
            null_hypothesis: "H0: population deciles are equal across the two independent groups at each quantile.",
            supporting_assumptions: "Continuous outcomes; compares full distribution shapes across deciles without assuming normality or equal variances.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        TwoGroupMethod::KolmogorovSmirnov => TestAssumptionsSpec {
            test_label: "Two-sample Kolmogorov-Smirnov test",
            null_hypothesis: "H0: the two groups are drawn from the same continuous distribution (F_A = F_B).",
            supporting_assumptions: "Continuous outcomes; sensitive to differences in location, spread, or shape simultaneously.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        TwoGroupMethod::YuenT => TestAssumptionsSpec {
            test_label: "Yuen's trimmed-mean t-test",
            null_hypothesis: "H0: population trimmed means are equal at the specified trimming proportion.",
            supporting_assumptions: "Continuous outcomes; robust to heavy tails and unequal variances without assuming equal group variances.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        TwoGroupMethod::PairedYuenT => TestAssumptionsSpec {
            test_label: "Paired Yuen trimmed-mean t-test",
            null_hypothesis: "H0: population trimmed mean of paired differences (or difference of marginal trimmed means) equals zero.",
            supporting_assumptions: "Continuous paired outcomes; robust to heavy tails and outliers at the specified trimming proportion.",
            uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
        },
        TwoGroupMethod::OneSampleT { .. } => TestAssumptionsSpec {
            test_label: "One-sample t-test",
            null_hypothesis: "H0: population mean equals the specified hypothetical value.",
            supporting_assumptions: "Approximately normal observations (or sufficient n for the central limit theorem).",
            uncheckable_assumptions: UNCHECKABLE_ONE_SAMPLE,
        },
        TwoGroupMethod::OneSampleWilcoxon { .. } => TestAssumptionsSpec {
            test_label: "One-sample Wilcoxon signed-rank test",
            null_hypothesis: "H0: distribution is symmetric about the specified hypothetical median.",
            supporting_assumptions: "Continuous or ordinal observations; interpreting the Hodges-Lehmann interval as a CI for the median requires a symmetric distribution.",
            uncheckable_assumptions: UNCHECKABLE_ONE_SAMPLE,
        },
        TwoGroupMethod::OneSampleRatioT { .. } => TestAssumptionsSpec {
            test_label: "One-sample ratio t-test",
            null_hypothesis: "H0: population geometric mean equals the specified positive hypothetical value.",
            supporting_assumptions: "Strictly positive observations that are approximately normal on the natural-log scale.",
            uncheckable_assumptions: UNCHECKABLE_ONE_SAMPLE,
        },
    }
}

fn one_way_assumptions(method: OneWayMethod, mixed_effects_reml: bool) -> TestAssumptionsSpec {
    match method {
        OneWayMethod::OrdinaryAnova => TestAssumptionsSpec {
            test_label: "Ordinary one-way ANOVA",
            null_hypothesis: "H0: all group population means are equal (mu_1 = ... = mu_k).",
            supporting_assumptions: "Approximately normal residuals and equal population variances across all groups.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        OneWayMethod::WelchAnova => TestAssumptionsSpec {
            test_label: "Welch one-way ANOVA",
            null_hypothesis: "H0: all group population means are equal (mu_1 = ... = mu_k).",
            supporting_assumptions: "Approximately normal within-group distributions; does not assume equal variances across groups.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        OneWayMethod::BrownForsytheAndWelch => TestAssumptionsSpec {
            test_label: "Welch / Brown-Forsythe one-way ANOVA",
            null_hypothesis: "H0: all group population means are equal (mu_1 = ... = mu_k).",
            supporting_assumptions: "Approximately normal within-group distributions; does not assume equal variances across groups.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        OneWayMethod::RepeatedMeasures { .. } => TestAssumptionsSpec {
            test_label: if mixed_effects_reml { "Mixed-effects REML one-way model" } else { "Repeated-measures one-way ANOVA" },
            null_hypothesis: "H0: all condition population means are equal across matched subjects.",
            supporting_assumptions: if mixed_effects_reml {
                "Normally distributed subject random effects and residuals under the chosen covariance structure; missing data assumed missing at random (MAR)."
            } else {
                "Approximately normal within-subject differences; classical F assumes sphericity (relaxed by Greenhouse-Geisser / Huynh-Feldt corrections)."
            },
            uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
        },
        OneWayMethod::KruskalWallis => TestAssumptionsSpec {
            test_label: "Kruskal-Wallis test",
            null_hypothesis: "H0: all groups have the same distribution of ranks (no stochastic dominance among groups).",
            supporting_assumptions: "Ordinal or continuous outcomes; interpreting the test as a comparison of group medians additionally requires similarly shaped distributions across groups.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        OneWayMethod::Friedman => TestAssumptionsSpec {
            test_label: "Friedman rank test",
            null_hypothesis: "H0: condition rank distributions are identical within matched blocks.",
            supporting_assumptions: "Ordinal or continuous outcomes measured across complete matched blocks with exchangeable block errors.",
            uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
        },
        OneWayMethod::LognormalOrdinary => TestAssumptionsSpec {
            test_label: "Lognormal ordinary one-way ANOVA",
            null_hypothesis: "H0: all group geometric means are equal.",
            supporting_assumptions: "Strictly positive observations that are approximately normal with equal variances on the natural-log scale.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        OneWayMethod::LognormalWelch => TestAssumptionsSpec {
            test_label: "Lognormal Welch one-way ANOVA",
            null_hypothesis: "H0: all group geometric means are equal.",
            supporting_assumptions: "Strictly positive observations that are approximately normal on the natural-log scale; does not assume equal log-scale variances.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        OneWayMethod::LognormalWelchBf => TestAssumptionsSpec {
            test_label: "Lognormal Welch / Brown-Forsythe one-way ANOVA",
            null_hypothesis: "H0: all group geometric means are equal.",
            supporting_assumptions: "Strictly positive observations that are approximately normal on the natural-log scale; does not assume equal log-scale variances.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        OneWayMethod::LognormalRepeatedMeasures { .. } => TestAssumptionsSpec {
            test_label: if mixed_effects_reml { "Lognormal mixed-effects REML one-way model" } else { "Lognormal repeated-measures one-way ANOVA" },
            null_hypothesis: "H0: all condition geometric means are equal across matched subjects.",
            supporting_assumptions: if mixed_effects_reml {
                "Strictly positive observations with normally distributed log-scale subject random effects and residuals under the chosen covariance structure; missing data assumed missing at random (MAR)."
            } else {
                "Strictly positive observations that are approximately normal on the natural-log scale with valid within-subject covariance."
            },
            uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
        },
        OneWayMethod::TrimmedMeansAnova => TestAssumptionsSpec {
            test_label: "Trimmed-means one-way ANOVA",
            null_hypothesis: "H0: all group population trimmed means are equal at the specified trimming proportion.",
            supporting_assumptions: "Continuous outcomes; robust to heavy tails and unequal group variances.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
    }
}

fn contingency_assumptions(method: ContingencyMethod) -> TestAssumptionsSpec {
    match method {
        ContingencyMethod::FisherExact => TestAssumptionsSpec {
            test_label: "Fisher's exact test",
            null_hypothesis: "H0: row and column variables are independent (odds ratio = 1 in 2x2 tables).",
            supporting_assumptions: "Mutually exclusive categorical counts; exact hypergeometric P value conditions on observed row and column totals.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        ContingencyMethod::BarnardExact => TestAssumptionsSpec {
            test_label: "Barnard's unconditional exact test",
            null_hypothesis: "H0: binomial success probabilities are equal across the two groups.",
            supporting_assumptions: "Independent binomial trials with fixed row (or column) totals; does not condition on both margins.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        ContingencyMethod::PearsonChiSquare { .. } => TestAssumptionsSpec {
            test_label: "Pearson chi-square test",
            null_hypothesis: "H0: row and column classifications are independent.",
            supporting_assumptions: "Mutually exclusive counts with adequate expected cell counts for the chi-square approximation.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        ContingencyMethod::LikelihoodRatioG2 => TestAssumptionsSpec {
            test_label: "Likelihood-ratio G-test",
            null_hypothesis: "H0: row and column classifications are independent.",
            supporting_assumptions: "Mutually exclusive multinomial counts with adequate expected cell counts for the chi-square deviance approximation.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        ContingencyMethod::CochranArmitageTrend => TestAssumptionsSpec {
            test_label: "Cochran-Armitage test for trend",
            null_hypothesis: "H0: no linear trend in proportions across ordered categories.",
            supporting_assumptions: "Binary outcome across ordered groups with meaningful category ordering.",
            uncheckable_assumptions: UNCHECKABLE_INDEPENDENT_GROUPS,
        },
        ContingencyMethod::ExactBinomial => TestAssumptionsSpec {
            test_label: "Exact binomial test",
            null_hypothesis: "H0: population success probability equals the specified null proportion.",
            supporting_assumptions: "Independent Bernoulli trials with constant success probability.",
            uncheckable_assumptions: UNCHECKABLE_ONE_SAMPLE,
        },
        ContingencyMethod::McNemarPaired => TestAssumptionsSpec {
            test_label: "McNemar's test",
            null_hypothesis: "H0: marginal binary response probabilities are equal across paired observations.",
            supporting_assumptions: "Paired binary classifications on the same subjects or matched pairs.",
            uncheckable_assumptions: UNCHECKABLE_PAIRED_OR_RM,
        },
        ContingencyMethod::CohenKappa { .. } | ContingencyMethod::FleissKappa => TestAssumptionsSpec {
            test_label: "Inter-rater kappa agreement",
            null_hypothesis: "H0: observed inter-rater agreement does not exceed chance agreement (kappa = 0).",
            supporting_assumptions: "Mutually exclusive rating categories applied independently by raters to the same subjects.",
            uncheckable_assumptions: "Independent rated subjects, independent rater judgments, and representative case prevalence.",
        },
    }
}

fn survival_assumptions(spec: &SurvivalAnalysisSpec) -> TestAssumptionsSpec {
    match spec {
        SurvivalAnalysisSpec::KaplanMeier { .. } => TestAssumptionsSpec {
            test_label: "Kaplan-Meier survival and log-rank comparison",
            null_hypothesis: "H0: survival distributions are identical across groups over the observed follow-up period.",
            supporting_assumptions: "Non-informative right censoring; log-rank is most powerful under proportional hazards (check crossing curves and RMST).",
            uncheckable_assumptions: UNCHECKABLE_SURVIVAL,
        },
        SurvivalAnalysisSpec::CoxProportionalHazards { .. } => TestAssumptionsSpec {
            test_label: "Cox proportional hazards regression",
            null_hypothesis: "H0: covariate log-hazard ratios equal zero (hazard ratio = 1).",
            supporting_assumptions: "Proportional hazards over time (assess with Schoenfeld residuals / log-minus-log plots), log-linear covariate effects, and non-informative censoring.",
            uncheckable_assumptions: UNCHECKABLE_SURVIVAL,
        },
    }
}

fn correlation_assumptions(method: CorrelationMethod) -> TestAssumptionsSpec {
    match method {
        CorrelationMethod::Pearson => TestAssumptionsSpec {
            test_label: "Pearson correlation",
            null_hypothesis: "H0: population linear correlation coefficient rho = 0.",
            supporting_assumptions: "Linear association and approximately bivariate normal pairs for exact t-based P values and Fisher-z CIs (sensitive to outliers).",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        },
        CorrelationMethod::Spearman => TestAssumptionsSpec {
            test_label: "Spearman rank correlation",
            null_hypothesis: "H0: no monotonic association between ranked variables (rho_s = 0).",
            supporting_assumptions: "Ordinal or continuous paired observations; measures monotonic rather than strictly linear association.",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        },
        CorrelationMethod::KendallTauB => TestAssumptionsSpec {
            test_label: "Kendall's tau-b rank correlation",
            null_hypothesis: "H0: concordant and discordant pair probabilities are equal (tau_b = 0).",
            supporting_assumptions: "Ordinal or continuous paired observations with tie-adjusted denominator.",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        },
    }
}

fn glm_assumptions(family: GlmFamily) -> TestAssumptionsSpec {
    match family {
        GlmFamily::Linear => TestAssumptionsSpec {
            test_label: "Gaussian generalized linear model",
            null_hypothesis: "H0: covariate regression coefficients equal zero.",
            supporting_assumptions: "Linear mean structure and approximately normal, homoscedastic residuals.",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        },
        GlmFamily::Poisson => TestAssumptionsSpec {
            test_label: "Poisson count GLM",
            null_hypothesis: "H0: covariate log-rate ratios equal zero (rate ratio = 1).",
            supporting_assumptions: "Non-negative count outcomes with mean equal to variance (check dispersion; consider negative binomial if overdispersed).",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        },
        GlmFamily::NegativeBinomial => TestAssumptionsSpec {
            test_label: "Negative binomial count GLM",
            null_hypothesis: "H0: covariate log-rate ratios equal zero (rate ratio = 1).",
            supporting_assumptions: "Non-negative count outcomes with quadratic mean-variance overdispersion and log-linear predictor effects.",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        },
        GlmFamily::Logistic => TestAssumptionsSpec {
            test_label: "Logistic GLM",
            null_hypothesis: "H0: covariate log-odds ratios equal zero (odds ratio = 1).",
            supporting_assumptions: "Binomial/Bernoulli outcomes with linear logit predictor relationship and no complete separation.",
            uncheckable_assumptions: UNCHECKABLE_REGRESSION,
        },
    }
}

/// Declarative rationale for a CurveBook statistical default (`SP4.1`, `SP10.4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatisticalDefaultRationale {
    /// Stable identifier for UI widget keys and tests.
    pub id: &'static str,
    /// Plain-language title of the default choice.
    pub title: &'static str,
    /// Brief explanation of why CurveBook uses this default.
    pub brief_rationale: &'static str,
    /// When the default applies and where its supporting evidence has limits.
    pub when_it_applies: &'static str,
    /// Concise reviewer-ready sentence suitable for pasting into a manuscript or rebuttal (`SP10.4`).
    pub reviewer_sentence: &'static str,
}

/// Canonical declarative registry of CurveBook statistical defaults (`SP4.1`, `SP10.4`).
pub const ALL_STATISTICAL_DEFAULT_RATIONALES: &[StatisticalDefaultRationale] = &[
    StatisticalDefaultRationale {
        id: "welch_unpaired",
        title: "Welch's test for unpaired group comparisons",
        brief_rationale: "Welch's t-test and Welch's one-way ANOVA control the false-positive rate when group variances and sample sizes differ, with negligible power loss when variances are equal (Delacre et al., 2017, 2019).",
        when_it_applies: "Applies to unpaired continuous group comparisons. Assumes approximate within-group normality; at very small n with severe skew, consider trimmed means or rank tests, and for positive multiplicative fold-change data consider log-scale tests.",
        reviewer_sentence: "Unpaired groups were compared using Welch's unequal-variance test rather than a pooled-variance test so Type I error remains controlled without relying on a preliminary equal-variance pre-test (Delacre et al., 2017, 2019).",
    },
    StatisticalDefaultRationale {
        id: "fwer_follow_ups",
        title: "Family-wise error control for follow-up comparisons",
        brief_rationale: "Controlling the family-wise error rate limits the probability of any false rejection within a defined follow-up family (Games-Howell / Holm-Welch under unequal variances; Tukey-Kramer / Dunnett under equal variances; Bender & Lange, 2001).",
        when_it_applies: "Applies to multi-group follow-up contrasts. Error control can be approximate in very small samples (Games & Howell, 1976); large screening panels and P-value stacks retain FDR control, and unadjusted results remain one choice away.",
        reviewer_sentence: "Pairwise follow-up comparisons controlled the family-wise error rate across the pre-defined comparison family (Games-Howell for all pairs or Holm-adjusted Welch tests versus control), and every comparison in the family is reported.",
    },
    StatisticalDefaultRationale {
        id: "points_with_95_ci_graph",
        title: "Individual data points with 95% CI on group graphs",
        brief_rationale: "Showing individual observations alongside the summary estimate and its 95% confidence interval reveals sample size, spread, clusters, and outliers that bar-only charts hide (Weissgerber et al., 2015).",
        when_it_applies: "Applies to group comparison graphs at small-to-moderate n. For very large n where individual points overplot, violin/box overlays remain available.",
        reviewer_sentence: "Group figures display individual experimental-unit observations alongside group means and 95% confidence intervals rather than dynamite bars (Weissgerber et al., 2015).",
    },
    StatisticalDefaultRationale {
        id: "unit_means_with_95_ci_graph",
        title: "Unit means with 95% CI on nested group graphs",
        brief_rationale: "Showing one point per experimental unit, with the mean of the unit means and its 95% confidence interval, keeps technical replicates from passing as independent observations (Lazic et al., 2018) and shows the sample size that bar-only charts hide (Weissgerber et al., 2015).",
        when_it_applies: "Applies to group graphs of nested tables, where technical replicates are averaged within each experimental unit first.",
        reviewer_sentence: "Group figures display one mean per experimental unit alongside the mean of the unit means and its 95% confidence interval; technical replicates were averaged within each unit.",
    },
    StatisticalDefaultRationale {
        id: "reml_kenward_roger",
        title: "REML with Kenward-Roger degrees of freedom",
        brief_rationale: "Restricted maximum likelihood (REML) gives unbiased variance-component estimates, and Kenward-Roger denominator degrees of freedom avoid anti-conservative P values in small-sample repeated-measures and mixed models (Kenward & Roger, 1997).",
        when_it_applies: "Applies to repeated-measures, mixed-effects, and nested models, especially when subjects have missing observations (under MAR) or moderate sample sizes.",
        reviewer_sentence: "Repeated-measures and mixed-effects models were fitted by restricted maximum likelihood (REML) with Kenward-Roger denominator degrees of freedom (Kenward & Roger, 1997).",
    },
    StatisticalDefaultRationale {
        id: "greenhouse_geisser_sphericity",
        title: "Greenhouse-Geisser sphericity correction for RM ANOVA",
        brief_rationale: "Repeated-measures F-tests assume equal variances of pairwise differences (sphericity). Greenhouse-Geisser epsilon adjustment controls Type I error without relying on a preliminary Mauchly test (Greenhouse & Geisser, 1959; Maxwell, Delaney, & Kelley, 2017).",
        when_it_applies: "Applies to classical repeated-measures one-way and factorial ANOVA with 3+ within-subject levels (at 2 levels epsilon = 1). Huynh-Feldt, uncorrected F, and REML mixed models remain one choice away.",
        reviewer_sentence: "Repeated-measures ANOVA F-tests applied the Greenhouse-Geisser degrees-of-freedom correction to guard against violations of sphericity without relying on a preliminary Mauchly test (Greenhouse & Geisser, 1959; Maxwell, Delaney, & Kelley, 2017).",
    },
    StatisticalDefaultRationale {
        id: "profile_likelihood_ci",
        title: "Profile-likelihood confidence intervals for nonlinear fits",
        brief_rationale: "Nonlinear parameters (such as EC50/IC50 or rate constants) often have asymmetric likelihood surfaces; profile-likelihood intervals capture that asymmetry instead of forcing symmetric Wald intervals.",
        when_it_applies: "Applies to nonlinear least-squares curve fits. When a parameter is weakly identified by the data, the profile interval can be open-ended rather than artificially narrow.",
        reviewer_sentence: "Uncertainty for nonlinear regression parameters is reported as profile-likelihood confidence intervals to reflect parameter-space asymmetry.",
    },
    StatisticalDefaultRationale {
        id: "numeric_p_values",
        title: "Numeric P values with opt-in significance stars",
        brief_rationale: "Reporting exact numeric P values alongside effect sizes and confidence intervals avoids arbitrary binary cutoffs while keeping full evidential precision (Wasserstein & Lazar, 2016).",
        when_it_applies: "Applies to all hypothesis tests; significance stars remain available as an explicit opt-in when required by a journal style.",
        reviewer_sentence: "Exact numeric P values are reported alongside effect estimates and confidence intervals rather than relying solely on dichotomous significance thresholds (Wasserstein & Lazar, 2016).",
    },
    StatisticalDefaultRationale {
        id: "confidence_95",
        title: "95% confidence level (two-sided alpha = 0.05)",
        brief_rationale: "A 95% confidence interval (two-sided alpha = 0.05) is a widely understood baseline for comparing interval width across studies, though it is a convention rather than a scientific law and can be adjusted per analysis.",
        when_it_applies: "Applies as the starting confidence level for intervals and hypothesis tests; adjust upward (e.g. 99%) for high-stakes confirmatory claims or pre-specify study-specific thresholds.",
        reviewer_sentence: "Two-sided 95% confidence intervals (alpha = 0.05) were used as the baseline precision level unless a study-specific threshold was pre-specified.",
    },
    StatisticalDefaultRationale {
        id: "curvebook_palette_default",
        title: "Curvebook colorblind-safe default palette",
        brief_rationale: "New figures use the 8-color Curvebook palette adapted from Paul Tol's Muted qualitative scheme (SRON/EPS/TN/09-002), pairing filled marks with dark ink outlines and light solid lines with a thin dark ink edge so every series remains distinct under color-vision deficiency and legible on white paper.",
        when_it_applies: "Applies to newly created graphs. Saved graphs retain their stored palette, and Curvebook bright, Okabe-Ito, Paul Tol, ColorBrewer, and monochrome print palettes remain one choice away.",
        reviewer_sentence: "Figures use CurveBook's colorblind-safe default palette adapted from Paul Tol's Muted scheme, with dark ink outlines on data points and thin dark ink edges on light solid lines for contrast on white paper and in print (Tol, 2021).",
    },
    StatisticalDefaultRationale {
        id: "descriptive_core_summary",
        title: "Focused 5-group descriptive summary without automatic normality pre-testing",
        brief_rationale: "New Descriptive Statistics analyses report five core summary groups (min/max/range, quartiles, mean/SD/SEM, 95% CI of the mean, and %CV) and leave the normality test battery off by default so summary tables stay focused and do not encourage preliminary normality-test gating before parametric inference.",
        when_it_applies: "Applies to newly created Descriptive Statistics analyses. Specialist metrics remain available under More statistics, standalone normality testing with Q-Q plots remains its own analysis, and saved projects keep their stored metric selection.",
        reviewer_sentence: "Descriptive statistics report the five core summary groups (range, quartiles, mean/SD/SEM, 95% CI of the mean, and %CV) without an automated normality-battery pretest gate; specialist metrics and standalone normality diagnostics were inspected only when pre-specified.",
    },
    StatisticalDefaultRationale {
        id: "holm_multiplicity_multi_column_km",
        title: "Holm-Bonferroni FWER default for multi-column one-sample and 3+ cohort survival tests",
        brief_rationale: "Testing multiple columns against a hypothetical reference or comparing pairwise survival curves across three or more cohorts inflates family-wise Type I error if left unadjusted. Step-down Holm-Bonferroni controls FWER under arbitrary dependence with uniformly higher power than single-step Bonferroni (Holm, 1979; Bender & Lange, 2001).",
        when_it_applies: "Applies by default to new multi-column one-sample t and Wilcoxon tests (2+ columns) and Kaplan-Meier survival analyses with 3+ cohorts. Single-column one-sample tests and 1- or 2-cohort survival analyses remain unadjusted, and unadjusted or FDR choices remain one click away.",
        reviewer_sentence: "Multi-column one-sample tests and pairwise Kaplan-Meier log-rank comparisons across three or more cohorts were adjusted with the step-down Holm-Bonferroni procedure to control the family-wise error rate (Holm, 1979).",
    },
    StatisticalDefaultRationale {
        id: "two_way_opt_in_holm_bonferroni",
        title: "Opt-in factorial ANOVA post-hoc comparisons defaulting to Holm-Bonferroni",
        brief_rationale: "Factorial ANOVA evaluates omnibus main effects and interactions first so post-hoc pairwise contrasts stay an explicit opt-in matched to the biological question. Once enabled, step-down Holm-Bonferroni controls the family-wise error rate across the chosen contrast family under arbitrary dependence with uniformly higher power than single-step Bonferroni (Holm, 1979; Bender & Lange, 2001).",
        when_it_applies: "Applies when opting in to post-hoc multiple comparisons on a new factorial (two-way or multifactor) ANOVA. Holm-Sidak, Tukey-Kramer, Dunnett, Sidak, FDR, and unadjusted methods remain one choice away, and saved analyses retain their stored procedure.",
        reviewer_sentence: "Post-hoc multiple comparisons in factorial ANOVA were computed only for explicitly selected contrast families using step-down Holm-Bonferroni adjustment to control the family-wise error rate (Holm, 1979; Bender & Lange, 2001).",
    },
];

/// Look up a single default rationale by its stable [`StatisticalDefaultRationale::id`].
#[must_use]
pub fn statistical_default_rationale(id: &str) -> Option<&'static StatisticalDefaultRationale> {
    ALL_STATISTICAL_DEFAULT_RATIONALES.iter().find(|r| r.id == id)
}

fn result_executed_fwer_follow_ups(result: &ResultSheet, configured: MultiplicityErrorRate) -> bool {
    if configured != MultiplicityErrorRate::Fwer {
        return false;
    }
    let mc_tab = result.tabs.iter().find(|t| t.kind == ResultTabKind::MultipleComparisons);
    match mc_tab {
        Some(tab) => tab.column_headers.iter().any(|h| h == "Adjusted P"),
        None => false,
    }
}

fn collect_default_rationale_ids(
    kind: &AnalysisKind,
    executed_reml: Option<bool>,
    executed_fwer: Option<bool>,
    include_confidence_95: bool,
) -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = Vec::with_capacity(4);
    match kind {
        AnalysisKind::TwoGroupComparison(spec) => {
            if matches!(spec.method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT) {
                ids.push("welch_unpaired");
            }
            ids.push("numeric_p_values");
            if include_confidence_95 {
                ids.push("confidence_95");
            }
        }
        AnalysisKind::OneWayAnova(spec) => {
            if matches!(
                spec.method,
                OneWayMethod::WelchAnova | OneWayMethod::LognormalWelch | OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf
            ) {
                ids.push("welch_unpaired");
            }
            let used_reml = executed_reml.unwrap_or(spec.mixed_effects_reml);
            if used_reml && spec.df_method == MixedModelDfMethod::KenwardRoger {
                ids.push("reml_kenward_roger");
            } else if !used_reml
                && matches!(spec.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. })
                && spec.effective_sphericity_correction() == super::RmSphericityCorrection::GreenhouseGeisser
            {
                ids.push("greenhouse_geisser_sphericity");
            }
            let used_fwer = executed_fwer.unwrap_or(spec.multiplicity.method.error_rate() == MultiplicityErrorRate::Fwer);
            if used_fwer {
                ids.push("fwer_follow_ups");
            }
            ids.push("numeric_p_values");
            if include_confidence_95 {
                ids.push("confidence_95");
            }
        }
        AnalysisKind::FactorialAnova(spec) => {
            let used_reml = executed_reml.unwrap_or(spec.mixed_effects_reml);
            if used_reml && spec.df_method == MixedModelDfMethod::KenwardRoger {
                ids.push("reml_kenward_roger");
            } else if !used_reml && spec.has_repeated_measures() && spec.sphericity_correction == super::RmSphericityCorrection::GreenhouseGeisser {
                ids.push("greenhouse_geisser_sphericity");
            }
            let used_fwer = executed_fwer.unwrap_or(spec.multiplicity.method.error_rate() == MultiplicityErrorRate::Fwer);
            if used_fwer {
                ids.push("fwer_follow_ups");
            }
            ids.push("numeric_p_values");
            if include_confidence_95 {
                ids.push("confidence_95");
            }
        }
        AnalysisKind::NestedComparison(spec) => {
            let used_reml = executed_reml.unwrap_or(true);
            if used_reml && spec.df_method == MixedModelDfMethod::KenwardRoger {
                ids.push("reml_kenward_roger");
            }
            let used_fwer = executed_fwer.unwrap_or(spec.multiplicity.method.error_rate() == MultiplicityErrorRate::Fwer);
            if used_fwer {
                ids.push("fwer_follow_ups");
            }
            ids.push("numeric_p_values");
            if include_confidence_95 {
                ids.push("confidence_95");
            }
        }
        AnalysisKind::NonlinearRegression(spec) => {
            if spec.profile_likelihood_ci && spec.method != FitMethod::RobustCauchy {
                ids.push("profile_likelihood_ci");
            }
            if include_confidence_95 {
                ids.push("confidence_95");
            }
        }
        AnalysisKind::MultipleRowTTests(spec) => {
            if !spec.is_paired() && !spec.nonparametric && !spec.assume_equal_sd {
                ids.push("welch_unpaired");
            }
            ids.push("numeric_p_values");
            if include_confidence_95 {
                ids.push("confidence_95");
            }
        }
        AnalysisKind::Ancova(_)
        | AnalysisKind::Contingency(_)
        | AnalysisKind::CochranMantelHaenszel(_)
        | AnalysisKind::Survival(_)
        | AnalysisKind::CompetingRisks(_)
        | AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { .. })
        | AnalysisKind::LinearRegression(_)
        | AnalysisKind::SimpleLogisticRegression(_)
        | AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::LeveneTest(_)
        | AnalysisKind::Manova(_) => {
            ids.push("numeric_p_values");
            if include_confidence_95 {
                ids.push("confidence_95");
            }
        }
        _ => {}
    }
    ids
}

/// Return the statistical default rationales relevant to `kind` for the `"Why this default?"`
/// details drawer (`SP4.1`, `SP10.4`).
///
/// Prefer [`default_rationales_for_result`] when a computed [`ResultSheet`] is available so
/// runtime REML fallbacks, executed follow-up adjustments, and non-95% confidence levels are
/// reflected accurately (`CB-1723`).
#[must_use]
pub fn default_rationales_for_kind(kind: &AnalysisKind) -> Vec<&'static StatisticalDefaultRationale> {
    collect_default_rationale_ids(kind, None, None, true).into_iter().filter_map(statistical_default_rationale).collect()
}

/// Return the statistical default rationales matching the methods that actually executed in
/// `result` (`SP4.1`, `SP10.4`, `CB-1723`).
#[must_use]
pub fn default_rationales_for_result(result: &ResultSheet) -> Vec<&'static StatisticalDefaultRationale> {
    let used_reml = result_used_mixed_effects_reml(result);
    let configured_rate = result.analysis.kind.multiplicity_spec().map(|m| m.method.error_rate());
    let used_fwer = configured_rate.map(|r| result_executed_fwer_follow_ups(result, r));
    let is_95_ci = (result.analysis.confidence_level.percent() - 95.0).abs() < 1e-9;
    collect_default_rationale_ids(&result.analysis.kind, Some(used_reml), used_fwer, is_95_ci)
        .into_iter()
        .filter_map(statistical_default_rationale)
        .collect()
}

/// Return the statistical default rationale for a group graph of the table `source` (`SP2.2`, `SP4.1`,
/// `SP10.4`), or nothing when its sentence would misdescribe the figure.
///
/// The sentence is meant to be copied into a manuscript, so every group must show its raw values (or
/// unit means), the arithmetic mean as a line, and a 95% CI that is really drawn.
#[must_use]
pub fn default_rationales_for_graph(spec: &crate::GraphSpec, source: Option<&crate::DataSheet>) -> Vec<&'static StatisticalDefaultRationale> {
    let Some(table) = source.map(|s| &s.archetype) else {
        return Vec::new();
    };
    if !matches!(spec.kind, crate::GraphKind::Column | crate::GraphKind::Grouped) {
        return Vec::new();
    }
    let keeps_small_n = spec.figure_style.profile == crate::FigureStyleProfile::LegacyV1;
    let mut intervals = 0_usize;
    for series in &spec.series {
        let shows_mean_and_points =
            matches!(series.gdo, crate::GraphicalDataObject::AlignedDotPlot { summary: crate::SummaryMeasure::Mean, show_crossbar: true, .. });
        let (true, Some(eb), Some(sizes)) = (shows_mean_and_points, series.y_error_bars, table.raw_group_sizes(series.data_set_index)) else {
            return Vec::new();
        };
        for n in sizes.into_iter().filter(|n| *n > 0) {
            if n < 2 || eb.metric != crate::ErrorBarMetric::ConfidenceInterval95 || (!keeps_small_n && eb.is_omitted_at(n)) {
                return Vec::new();
            }
            intervals += 1;
        }
    }
    if intervals == 0 {
        return Vec::new();
    }
    let id = if matches!(table, crate::TableArchetype::Nested(_)) { "unit_means_with_95_ci_graph" } else { "points_with_95_ci_graph" };
    statistical_default_rationale(id).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{ALL_STATISTICAL_DEFAULT_RATIONALES, statistical_default_rationale};

    #[test]
    fn statistical_default_rationales_are_unique_complete_and_include_v17_defaults() {
        let mut ids = BTreeSet::new();
        for entry in ALL_STATISTICAL_DEFAULT_RATIONALES {
            assert!(ids.insert(entry.id), "duplicate statistical default rationale id `{}`", entry.id);
            assert!(!entry.id.trim().is_empty());
            assert!(!entry.title.trim().is_empty());
            assert!(!entry.brief_rationale.trim().is_empty());
            assert!(!entry.when_it_applies.trim().is_empty());
            assert!(!entry.reviewer_sentence.trim().is_empty());
            assert_eq!(statistical_default_rationale(entry.id), Some(entry));
        }

        let palette = statistical_default_rationale("curvebook_palette_default").expect("missing curvebook_palette_default");
        assert!(palette.brief_rationale.contains("Paul Tol") && palette.brief_rationale.contains("ink"));
        assert!(palette.reviewer_sentence.contains("dark ink outlines"));

        let descriptive = statistical_default_rationale("descriptive_core_summary").expect("missing descriptive_core_summary");
        assert!(descriptive.brief_rationale.contains("normality"));
        assert!(descriptive.when_it_applies.contains("More statistics"));

        let holm = statistical_default_rationale("holm_multiplicity_multi_column_km").expect("missing holm_multiplicity_multi_column_km");
        assert!(holm.brief_rationale.contains("Holm-Bonferroni"));
        assert!(holm.when_it_applies.contains("Kaplan-Meier") && holm.when_it_applies.contains("one-sample"));

        let two_way = statistical_default_rationale("two_way_opt_in_holm_bonferroni").expect("missing two_way_opt_in_holm_bonferroni");
        assert!(two_way.brief_rationale.contains("Holm-Bonferroni"));
        assert!(two_way.when_it_applies.contains("factorial") && two_way.when_it_applies.contains("Holm-Sidak"));
        assert!(two_way.reviewer_sentence.contains("Holm-Bonferroni"));
    }

    #[test]
    fn test_assumptions_for_result_honors_shrinkage_contingency_nonlinear_bland_altman_multiple_row_and_manova() {
        use crate::analysis::{
            AnalysisKind, AnalysisSpec, BlandAltmanSpec, ContingencyMethod, ContingencySpec, FitMethod, LognormalRowTestMode, ManovaSpec,
            MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod,
        };
        use crate::result::{ResultSheet, ResultStatus, ResultTab, ResultTabKind, RuntimePValueMethod};

        let make = |kind| {
            let mut s = ResultSheet::new(AnalysisSpec::new("r", "d", kind).unwrap()).unwrap();
            s.status = ResultStatus::UpToDate;
            s
        };

        // F37: Unstructured shrinkage fallback must NOT attach classical sphericity assumptions.
        let mut shrink = make(AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            mixed_effects_reml: true,
            ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
        }));
        shrink.tabs.push(ResultTab {
            id: "unstructured-reml-covariance".to_owned(),
            title: "Estimated Residual Covariance Matrix (Shrinkage Fallback; REML Not Fitted)".to_owned(),
            kind: ResultTabKind::CovarianceMatrix,
            column_headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            footnotes: Vec::new(),
        });
        let a_shrink = super::test_assumptions_for_result(&shrink).unwrap();
        assert!(a_shrink.test_label.contains("shrinkage fallback"));
        assert!(!a_shrink.supporting_assumptions.to_ascii_lowercase().contains("sphericity"));

        // F51a: BlandAltman does not hardcode "95%".
        let a_ba = super::test_assumptions_for_result(&make(AnalysisKind::BlandAltman(BlandAltmanSpec::default()))).unwrap();
        assert!(!a_ba.null_hypothesis.contains("95%"));

        // F51b: MultipleRowTTests reflects unadjusted + lognormal mode.
        let a_mr = super::test_assumptions_for_result(&make(AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            lognormal_mode: LognormalRowTestMode::Lognormal,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() },
            ..MultipleRowTestsSpec::default()
        })))
        .unwrap();
        assert!(a_mr.supporting_assumptions.contains("natural-log") && a_mr.supporting_assumptions.contains("without multiplicity adjustment"));

        // F51c: Contingency PartsOfWhole GOF & Fisher -> AsymptoticChiSquare fallback.
        let mut gof = make(AnalysisKind::Contingency(ContingencySpec::default()));
        gof.tabs.push(ResultTab {
            id: "parts-gof".to_owned(),
            title: "Goodness of Fit".to_owned(),
            kind: ResultTabKind::MainSummary,
            column_headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            footnotes: Vec::new(),
        });
        assert!(super::test_assumptions_for_result(&gof).unwrap().test_label.contains("goodness-of-fit"));
        let mut fisher_fb = make(AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FisherExact, ..ContingencySpec::default() }));
        fisher_fb.p_value_method = Some(RuntimePValueMethod::AsymptoticChiSquare);
        let a_fb = super::test_assumptions_for_result(&fisher_fb).unwrap();
        assert!(a_fb.test_label.contains("chi-square fallback") && a_fb.supporting_assumptions.contains("instead of exact hypergeometric"));

        // F51d: NonlinearRegression RobustCauchy / PoissonDeviance / plot_function_only.
        let mut nl_plot = NonlinearFitSpec::new("straight_line");
        nl_plot.plot_function_only = true;
        assert!(super::test_assumptions_for_result(&make(AnalysisKind::NonlinearRegression(Box::new(nl_plot)))).is_none());
        let mut nl_rob = NonlinearFitSpec::new("straight_line");
        nl_rob.method = FitMethod::RobustCauchy;
        assert!(
            super::test_assumptions_for_result(&make(AnalysisKind::NonlinearRegression(Box::new(nl_rob)))).unwrap().test_label.contains("Robust")
        );
        let mut nl_pois = NonlinearFitSpec::new("exponential_growth");
        nl_pois.method = FitMethod::PoissonDeviance;
        assert!(
            super::test_assumptions_for_result(&make(AnalysisKind::NonlinearRegression(Box::new(nl_pois)))).unwrap().test_label.contains("Poisson")
        );

        // F51e: MANOVA removes Box's M reference.
        let a_man = super::test_assumptions_for_result(&make(AnalysisKind::Manova(ManovaSpec::default()))).unwrap();
        assert!(!a_man.supporting_assumptions.contains("Box's M"));
    }
}
