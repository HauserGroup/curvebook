//! Specialist statistical modal term definitions (contingency, survival, ROC, regression, GLM,
//! REML, multivariate, curve ops, and power analysis; `DP5`, `I5.10`).

use curvebook_doc::{
    ClusterDistance, ClusterLinkage, ContingencyMethod, CorrelationMethod, CoxTieMethod, CurveCalculusOp, GlmFamily, KMeansAlgorithm, KappaWeighting,
    LeveneCenter, MixedModelDfMethod, ProportionCiMethod, ResidualCovariance, RocCiMethod, RocEvaluationScope, SplineLowessMethod, SumOfSquaresType,
};
use curvebook_stats::power::{CorrelationPowerMethod, SurvivalPowerMethod, TwoProportionsMethod};

use crate::ManualTopic;
use crate::egui_shell::ui_kit::TermDefinitionSpec;
use crate::i18n::tr;

/// Kaplan–Meier survival modal options surfaced with in-situ scent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::egui_shell) enum KmOptionTerm {
    MantelCox,
    GehanBreslow,
    LogRankTrend,
    GreenwoodCi,
    RatioMedianCi,
    Rmst,
}

/// Localized term definition + citation context for all [`ContingencyMethod`] variants.
#[must_use]
pub(in crate::egui_shell) fn contingency_method_definition(locale: &str, method: ContingencyMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        ContingencyMethod::FisherExact => TermDefinitionSpec::new("Fisher's exact test", tr(locale, "term_def.contingency.fisher"))
            .with_reference_detail("Fisher (1922); Freeman & Halton (1951): Exact hypergeometric tail probabilities conditioned on fixed row and column marginals."),
        ContingencyMethod::PearsonChiSquare { yates_continuity: false } => {
            TermDefinitionSpec::new("Pearson Chi-square", tr(locale, "term_def.contingency.pearson_chi2"))
                .with_reference_detail("Pearson (1900): Asymptotic χ² = Σ (O − E)² / E test of independence or goodness of fit.")
        }
        ContingencyMethod::PearsonChiSquare { yates_continuity: true } => {
            TermDefinitionSpec::new("Chi-square + Yates", tr(locale, "term_def.contingency.yates"))
                .with_reference_detail("Yates (1934): Applies a 0.5 continuity adjustment to 2×2 χ² cells; generally conservative compared with Fisher's exact test.")
        }
        ContingencyMethod::McNemarPaired => TermDefinitionSpec::new("McNemar's paired test", tr(locale, "term_def.contingency.mcnemar"))
            .with_reference_detail("McNemar (1947): Exact binomial / χ² test on discordant pairs (b vs. c) for matched binary outcomes."),
        ContingencyMethod::LikelihoodRatioG2 => TermDefinitionSpec::new("Likelihood Ratio G\u{00b2}", tr(locale, "term_def.contingency.g2"))
            .with_reference_detail("Wilks (1935); Sokal & Rohlf (2012): Log-likelihood ratio statistic G² = 2·Σ O·ln(O/E) asymptotically distributed as χ²."),
        ContingencyMethod::BarnardExact => TermDefinitionSpec::new("Barnard's exact test", tr(locale, "term_def.contingency.barnard"))
            .with_reference_detail("Barnard (1945); Boschloo (1970): Unconditional exact 2×2 test maximizing the P value over the nuisance probability; often more powerful than Fisher's exact."),
        ContingencyMethod::CochranArmitageTrend => TermDefinitionSpec::new("Cochran\u{2013}Armitage trend", tr(locale, "term_def.contingency.cochran_armitage"))
            .with_reference_detail("Cochran (1954); Armitage (1955): Linear trend test for a binary outcome across ordered exposure or dose levels."),
        ContingencyMethod::ExactBinomial => TermDefinitionSpec::new("Exact Binomial test", tr(locale, "term_def.contingency.exact_binomial"))
            .with_reference_detail("Clopper & Pearson (1934): Exact two-sided binomial tail probability testing an observed proportion against H₀: p = p₀."),
        ContingencyMethod::CohenKappa { .. } => TermDefinitionSpec::new("Cohen's Kappa", tr(locale, "term_def.contingency.cohen_kappa"))
            .with_reference_detail("Cohen (1960, 1968): Chance-corrected agreement κ = (p_o − p_e) / (1 − p_e) between two raters on categorical or ordinal ratings."),
        ContingencyMethod::FleissKappa => TermDefinitionSpec::new("Fleiss' Kappa", tr(locale, "term_def.contingency.fleiss_kappa"))
            .with_reference_detail("Fleiss (1971): Generalizes chance-corrected agreement κ to three or more independent raters assigning subjects to categories."),
    };
    spec.with_manual_url(ManualTopic::Contingency.url())
}

/// Localized term definition + citation context for [`KappaWeighting`].
#[must_use]
pub(in crate::egui_shell) fn kappa_weighting_definition(locale: &str, weighting: KappaWeighting) -> TermDefinitionSpec<'static> {
    let spec = match weighting {
        KappaWeighting::Unweighted => TermDefinitionSpec::new("Unweighted Kappa", tr(locale, "term_def.contingency.kappa_unweighted"))
            .with_reference_detail("Cohen (1960): Treats every off-diagonal disagreement equally; suited to nominal categories with no ordering."),
        KappaWeighting::Linear => TermDefinitionSpec::new("Linear Weighted Kappa", tr(locale, "term_def.contingency.kappa_linear"))
            .with_reference_detail("Cicchetti & Allison (1971): Penalizes ordinal disagreements proportionally to |i − j| / (k − 1)."),
        KappaWeighting::Quadratic => TermDefinitionSpec::new("Quadratic Weighted Kappa", tr(locale, "term_def.contingency.kappa_quadratic"))
            .with_reference_detail("Fleiss & Cohen (1973): Penalizes ordinal disagreements by (i − j)² / (k − 1)²; asymptotically equivalent to the intraclass correlation."),
    };
    spec.with_manual_url(ManualTopic::Contingency.url())
}

/// Localized term definition + citation context for Cochran–Mantel–Haenszel continuity correction.
#[must_use]
pub(in crate::egui_shell) fn cmh_term_definition(locale: &str, continuity_correction: bool) -> TermDefinitionSpec<'static> {
    let spec = if continuity_correction {
        TermDefinitionSpec::new("CMH with 0.5 continuity correction", tr(locale, "term_def.cmh.continuity")).with_reference_detail(
            "Mantel & Haenszel (1959): Stratified 2×2×K chi-square with 0.5 continuity correction controlling for a confounding stratum variable.",
        )
    } else {
        TermDefinitionSpec::new("Uncorrected CMH (M\u{00b2})", tr(locale, "term_def.cmh.uncorrected")).with_reference_detail(
            "Cochran (1954); Mantel & Haenszel (1959): Uncorrected stratified chi-square statistic M² without the 0.5 continuity adjustment.",
        )
    };
    spec.with_manual_url(ManualTopic::CochranMantelHaenszel.url())
}

/// Localized term definition + citation context for Competing Risks CIF confidence interval transforms.
#[must_use]
pub(in crate::egui_shell) fn competing_risks_ci_definition(locale: &str, log_log: bool) -> TermDefinitionSpec<'static> {
    let spec = if log_log {
        TermDefinitionSpec::new("Complementary log-log CI", tr(locale, "term_def.competing_risks.loglog_ci")).with_reference_detail(
            "Choudhury (2002); Aalen & Johansen (1978): Computes asymmetric bounds on ln(−ln(1 − CIF)) so intervals stay strictly within [0, 1].",
        )
    } else {
        TermDefinitionSpec::new("Linear Wald CI", tr(locale, "term_def.competing_risks.linear_ci"))
            .with_reference_detail("Symmetric normal approximation CIF ± z·SE clipped to [0, 1]; less accurate near 0 or 1 in small samples.")
    };
    spec.with_manual_url(ManualTopic::CompetingRisks.url())
}

/// Localized term definition + citation context for Gray's K-sample competing-risks weight exponent.
#[must_use]
pub(in crate::egui_shell) fn competing_risks_rho_definition(locale: &str, rho: f64) -> TermDefinitionSpec<'static> {
    let spec = if rho > 0.5 {
        TermDefinitionSpec::new("Gray's test (\u{03c1} = 1)", tr(locale, "term_def.competing_risks.gray_rho_1")).with_reference_detail(
            "Gray (1988): Subdistribution hazard test weighting earlier time points more heavily via (1 − F(t⁻))^ρ with ρ = 1.",
        )
    } else if rho < -0.5 {
        TermDefinitionSpec::new("Gray's test (\u{03c1} = \u{2212}1)", tr(locale, "term_def.competing_risks.gray_rho_neg1")).with_reference_detail(
            "Gray (1988): Subdistribution hazard test emphasizing late-time separation between cumulative incidence curves (ρ = −1).",
        )
    } else {
        TermDefinitionSpec::new("Gray's test (\u{03c1} = 0)", tr(locale, "term_def.competing_risks.gray_rho_0")).with_reference_detail(
            "Gray (1988): Log-rank-type K-sample test comparing subdistribution cumulative incidence curves with equal weighting across time.",
        )
    };
    spec.with_manual_url(ManualTopic::CompetingRisks.url())
}

/// Localized term definition + citation context for binomial proportion CI methods.
#[must_use]
pub(in crate::egui_shell) fn proportion_ci_definition(locale: &str, method: ProportionCiMethod) -> Option<TermDefinitionSpec<'static>> {
    let spec = match method {
        ProportionCiMethod::None => return None,
        ProportionCiMethod::Wilson => TermDefinitionSpec::new("Wilson score CI", tr(locale, "term_def.proportion_ci.wilson")).with_reference_detail(
            "Wilson (1927); Brown, Cai & DasGupta (2001): Score-based binomial CI with accurate coverage even near 0% or 100%.",
        ),
        ProportionCiMethod::ClopperPearson => {
            TermDefinitionSpec::new("Clopper\u{2013}Pearson exact CI", tr(locale, "term_def.proportion_ci.clopper_pearson")).with_reference_detail(
                "Clopper & Pearson (1934): Exact beta-quantile binomial interval guaranteeing at least nominal (1 − α) coverage.",
            )
        }
    };
    Some(spec.with_manual_url(ManualTopic::FractionOfTotal.url()))
}

/// Localized term definition + citation context for [`CoxTieMethod`].
#[must_use]
pub(in crate::egui_shell) fn cox_tie_definition(locale: &str, method: CoxTieMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        CoxTieMethod::Efron => TermDefinitionSpec::new("Efron tie approximation", tr(locale, "term_def.survival.cox_efron"))
            .with_reference_detail("Efron (1977): Adjusts risk-set denominators across tied event times; closely matches the exact likelihood with minimal cost."),
        CoxTieMethod::Breslow => TermDefinitionSpec::new("Breslow partial likelihood", tr(locale, "term_def.survival.cox_breslow"))
            .with_reference_detail("Breslow (1974): Simple tied-event partial likelihood that can attenuate hazard ratios when many events share the same timestamp."),
        CoxTieMethod::Exact => TermDefinitionSpec::new("Exact discrete likelihood", tr(locale, "term_def.survival.cox_exact"))
            .with_reference_detail("Cox (1972); Kalbfleisch & Prentice (2002): Conditional logistic exact partial likelihood summing over all risk-set subsets of tied events."),
    };
    spec.with_manual_url(ManualTopic::Survival.url())
}

/// Localized term definition + citation context for Kaplan–Meier survival options.
#[must_use]
pub(in crate::egui_shell) fn km_option_definition(locale: &str, term: KmOptionTerm) -> TermDefinitionSpec<'static> {
    let spec = match term {
        KmOptionTerm::MantelCox => TermDefinitionSpec::new("Log-rank (Mantel\u{2013}Cox)", tr(locale, "term_def.survival.km_mantel_cox"))
            .with_reference_detail("Mantel (1966); Peto & Peto (1972): Equally weighted chi-square test of identical hazard functions across survival curves."),
        KmOptionTerm::GehanBreslow => TermDefinitionSpec::new("Gehan\u{2013}Breslow\u{2013}Wilcoxon", tr(locale, "term_def.survival.km_gehan"))
            .with_reference_detail("Gehan (1965); Breslow (1970): Weights each event time by the number at risk, giving greater sensitivity to early survival differences."),
        KmOptionTerm::LogRankTrend => TermDefinitionSpec::new("Log-rank test for trend", tr(locale, "term_def.survival.km_trend"))
            .with_reference_detail("Tarone (1975): Single-df chi-square test for a monotonic hazard trend across three or more ordered cohorts."),
        KmOptionTerm::GreenwoodCi => TermDefinitionSpec::new("Asymmetrical Greenwood CI", tr(locale, "term_def.survival.km_greenwood_ci"))
            .with_reference_detail("Greenwood (1926); Kalbfleisch & Prentice (2002): Complementary log-log ln(−ln S(t)) confidence bounds constrained strictly to [0, 1]."),
        KmOptionTerm::RatioMedianCi => TermDefinitionSpec::new("Median survival ratio CI", tr(locale, "term_def.survival.km_ratio_median_ci"))
            .with_reference_detail("Brookmeyer & Crowley (1982): Confidence interval for the ratio of median survival times between two cohorts."),
        KmOptionTerm::Rmst => TermDefinitionSpec::new("Restricted Mean Survival Time (RMST)", tr(locale, "term_def.survival.km_rmst"))
            .with_reference_detail("Royston & Parmar (2013); Uno et al. (2014): Area under the Kaplan–Meier curve up to horizon τ; interpretable even when hazards cross."),
    };
    spec.with_manual_url(ManualTopic::Survival.url())
}

/// Localized term definition + citation context for [`RocCiMethod`].
#[must_use]
pub(in crate::egui_shell) fn roc_ci_definition(locale: &str, method: RocCiMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        RocCiMethod::DeLong => TermDefinitionSpec::new("DeLong et al. (1988)", tr(locale, "term_def.roc.delong")).with_reference_detail(
            "DeLong, DeLong & Clarke-Pearson (1988): Exact nonparametric U-statistic structural-component variance for ROC AUC.",
        ),
        RocCiMethod::HanleyMcNeil => TermDefinitionSpec::new("Hanley & McNeil (1982)", tr(locale, "term_def.roc.hanley_mcneil"))
            .with_reference_detail(
                "Hanley & McNeil (1982): Exponential-model variance approximation for ROC AUC standard error and confidence bounds.",
            ),
        RocCiMethod::Newcombe => TermDefinitionSpec::new("Newcombe (2006) score CI", tr(locale, "term_def.roc.newcombe")).with_reference_detail(
            "Newcombe (2006): Asymmetric Wilson-style score interval for ROC AUC with improved coverage when AUC approaches 1.0.",
        ),
    };
    spec.with_manual_url(ManualTopic::RocCurve.url())
}

/// Localized term definition + citation context for [`RocEvaluationScope`].
#[must_use]
pub(in crate::egui_shell) fn roc_scope_definition(locale: &str, scope: RocEvaluationScope) -> TermDefinitionSpec<'static> {
    let spec = match scope {
        RocEvaluationScope::ExternalValidation => TermDefinitionSpec::new("External validation", tr(locale, "term_def.roc.scope_external"))
            .with_reference_detail(
                "Steyerberg (2019): Evaluates a pre-specified score or model on independent data so AUC SE, CI, and P value are unbiased.",
            ),
        RocEvaluationScope::ApparentInSample => TermDefinitionSpec::new("Apparent / in-sample", tr(locale, "term_def.roc.scope_apparent"))
            .with_reference_detail(
                "Steyerberg (2019): Scores derived on the same dataset suffer optimism bias; inferential AUC SE, CI, and P value are withheld.",
            ),
    };
    spec.with_manual_url(ManualTopic::RocCurve.url())
}

/// Localized term definition + citation context for [`LeveneCenter`].
#[must_use]
pub(in crate::egui_shell) fn levene_center_definition(locale: &str, center: LeveneCenter) -> TermDefinitionSpec<'static> {
    match center {
        LeveneCenter::Median => TermDefinitionSpec::new("Brown\u{2013}Forsythe (Median)", tr(locale, "term_def.anova.brown_forsythe"))
            .with_reference_detail("Brown & Forsythe (1974): Median-centered absolute-deviation ANOVA test for variance homogeneity; robust to skewed distributions.")
            .with_manual_url(ManualTopic::LeveneTest.url()),
        LeveneCenter::Mean => TermDefinitionSpec::new("Levene's test (Mean)", tr(locale, "term_def.levene.mean"))
            .with_reference_detail("Levene (1960): Mean-centered absolute-deviation F-test for equality of variances; slightly more powerful for symmetric light-tailed data.")
            .with_manual_url(ManualTopic::LeveneTest.url()),
    }
}

/// Localized term definition + citation context for Bland–Altman difference scaling.
#[must_use]
pub(in crate::egui_shell) fn bland_altman_mode_definition(locale: &str, percent: bool) -> TermDefinitionSpec<'static> {
    let spec = if percent {
        TermDefinitionSpec::new("Percentage difference", tr(locale, "term_def.bland_altman.pct")).with_reference_detail(
            "Bland & Altman (1986, 1999): Plots 100·(A − B) / Mean against the average when measurement error scales proportionally with magnitude.",
        )
    } else {
        TermDefinitionSpec::new("Absolute difference (A \u{2212} B)", tr(locale, "term_def.bland_altman.diff"))
            .with_reference_detail("Bland & Altman (1986): Plots A − B against (A + B)/2 with bias and 95% limits of agreement (bias ± 1.96·SD).")
    };
    spec.with_manual_url(ManualTopic::BlandAltman.url())
}

/// Localized term definition + citation context for Simple Linear vs. Deming Model II regression.
#[must_use]
pub(in crate::egui_shell) fn linear_model_definition(locale: &str, deming: bool) -> TermDefinitionSpec<'static> {
    let spec = if deming {
        TermDefinitionSpec::new("Deming Model II Regression", tr(locale, "term_def.linear.deming")).with_reference_detail(
            "Deming (1943); Linnet (1990): Accounts for measurement error in both X and Y with variance ratio λ = σ²_Y / σ²_X and jackknife SEs.",
        )
    } else {
        TermDefinitionSpec::new("Ordinary Least Squares (Model I)", tr(locale, "term_def.linear.ols")).with_reference_detail(
            "Gauss–Markov linear regression minimizing vertical squared residuals Σ (y_i − ŷ_i)² assuming X is measured without error.",
        )
    };
    spec.with_manual_url(ManualTopic::LinearRegression.url())
}

/// Localized term definition + citation context for [`GlmFamily`].
#[must_use]
pub(in crate::egui_shell) fn glm_family_definition(locale: &str, family: GlmFamily) -> TermDefinitionSpec<'static> {
    let spec = match family {
        GlmFamily::Linear => TermDefinitionSpec::new("Gaussian (Identity link)", tr(locale, "term_def.glm.gaussian"))
            .with_reference_detail("McCullagh & Nelder (1989): Multiple linear regression for continuous outcomes with normal residual error and identity link E[Y] = Xβ."),
        GlmFamily::Logistic => TermDefinitionSpec::new("Binomial Logistic (Logit link)", tr(locale, "term_def.glm.logistic"))
            .with_reference_detail("McCullagh & Nelder (1989): Models binary outcome probability via logit(p) = Xβ; exponentiated slopes give adjusted odds ratios."),
        GlmFamily::Poisson => TermDefinitionSpec::new("Poisson Count (Log link)", tr(locale, "term_def.glm.poisson"))
            .with_reference_detail("McCullagh & Nelder (1989): Models non-negative count outcomes via ln(E[Y]) = Xβ assuming Var(Y) = E[Y]; exp(β) gives incidence rate ratios."),
        GlmFamily::NegativeBinomial => TermDefinitionSpec::new("Negative Binomial (Log link)", tr(locale, "term_def.glm.negbin"))
            .with_reference_detail("Hilbe (2011): Log-link count GLM with extra dispersion parameter α (Var(Y) = μ + αμ²) for overdispersed count data."),
    };
    spec.with_manual_url(ManualTopic::GeneralizedLinearModel.url())
}

/// Localized term definition + citation context for GLM Variance Inflation Factor (VIF).
#[must_use]
pub(in crate::egui_shell) fn glm_vif_definition(locale: &str) -> TermDefinitionSpec<'static> {
    TermDefinitionSpec::new("Variance Inflation Factor (VIF)", tr(locale, "term_def.glm.vif"))
        .with_reference_detail("Kutner et al. (2005): VIF_j = 1 / (1 − R²_j) quantifies how much predictor collinearity inflates coefficient variance (values > 5–10 warrant caution).")
        .with_manual_url(ManualTopic::GeneralizedLinearModel.url())
}

/// Localized term definition + citation context for [`SumOfSquaresType`] (Factorial ANOVA / ANCOVA).
#[must_use]
pub(in crate::egui_shell) fn sum_of_squares_definition(locale: &str, ss_type: SumOfSquaresType) -> TermDefinitionSpec<'static> {
    let spec = match ss_type {
        SumOfSquaresType::TypeIII => TermDefinitionSpec::new("Type III SS (Marginal)", tr(locale, "term_def.anova.ss_type3"))
            .with_reference_detail("Maxwell, Delaney & Kelley (2017): Evaluates each main effect and interaction adjusted for all other model terms; invariant to factor entry order in unbalanced designs."),
        SumOfSquaresType::TypeI => TermDefinitionSpec::new("Type I SS (Sequential)", tr(locale, "term_def.anova.ss_type1"))
            .with_reference_detail("Kutner et al. (2005): Adds terms sequentially in model order; matches Type III in balanced designs but depends on factor order when cell counts differ."),
    };
    spec.with_manual_url(ManualTopic::FactorialAnova.url())
}

/// Localized term definition + citation context for [`MixedModelDfMethod`].
#[must_use]
pub(in crate::egui_shell) fn mixed_df_definition(locale: &str, method: MixedModelDfMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        MixedModelDfMethod::KenwardRoger => TermDefinitionSpec::new("Kenward\u{2013}Roger df", tr(locale, "term_def.reml.kenward_roger"))
            .with_reference_detail("Kenward & Roger (1997): Small-sample REML covariance inflation and F-test denominator df preventing anti-conservative P values."),
        MixedModelDfMethod::Satterthwaite => TermDefinitionSpec::new("Satterthwaite df", tr(locale, "term_def.reml.satterthwaite"))
            .with_reference_detail("Satterthwaite (1946): Moment-matching effective denominator df from REML variance-component gradients without small-sample covariance inflation."),
    };
    spec.with_manual_url(ManualTopic::DefaultsRemlKenwardRoger.url())
}

/// Localized term definition + citation context for [`ResidualCovariance`].
#[must_use]
pub(in crate::egui_shell) fn residual_covariance_definition(locale: &str, cov: ResidualCovariance) -> TermDefinitionSpec<'static> {
    let spec = match cov {
        ResidualCovariance::CompoundSymmetry => TermDefinitionSpec::new("Compound Symmetry", tr(locale, "term_def.reml.cov_cs"))
            .with_reference_detail("Assumes equal variance at every repeated level and a single common correlation ρ between any two measurements on the same subject."),
        ResidualCovariance::Unstructured => TermDefinitionSpec::new("Unstructured Covariance", tr(locale, "term_def.reml.cov_un"))
            .with_reference_detail("Estimates a separate variance for every time point and a unique covariance for every pair; most flexible but requires larger sample sizes."),
        ResidualCovariance::Ar1 => TermDefinitionSpec::new("AR(1) Covariance", tr(locale, "term_def.reml.cov_ar1"))
            .with_reference_detail("First-order autoregressive structure where correlation decays exponentially as ρ^|t₁ − t₂| across equally spaced repeated time points."),
    };
    spec.with_manual_url(ManualTopic::DefaultsRemlKenwardRoger.url())
}

/// Localized term definition + citation context for PCA matrix standardization.
#[must_use]
pub(in crate::egui_shell) fn pca_matrix_definition(locale: &str, standardize: bool) -> TermDefinitionSpec<'static> {
    let spec = if standardize {
        TermDefinitionSpec::new("Correlation matrix (Standardized)", tr(locale, "term_def.mv.pca_corr")).with_reference_detail(
            "Jolliffe (2002): Scales every variable to unit variance (z-scores) before SVD so variables on different units contribute equally.",
        )
    } else {
        TermDefinitionSpec::new("Covariance matrix (Centered)", tr(locale, "term_def.mv.pca_cov"))
            .with_reference_detail("Jolliffe (2002): Mean-centers variables without scaling; preserves original units so higher-variance variables dominate the leading PCs.")
    };
    spec.with_manual_url(ManualTopic::Multivariate.url())
}

/// Localized term definition + citation context for Horn's parallel analysis.
#[must_use]
pub(in crate::egui_shell) fn pca_parallel_analysis_definition(locale: &str) -> TermDefinitionSpec<'static> {
    TermDefinitionSpec::new("Horn's Parallel Analysis", tr(locale, "term_def.mv.pca_parallel"))
        .with_reference_detail("Horn (1965): Retains only principal components whose observed eigenvalues exceed the 95th percentile of eigenvalues from random noise matrices.")
        .with_manual_url(ManualTopic::Multivariate.url())
}

/// Localized term definition + citation context for [`CorrelationMethod`].
#[must_use]
pub(in crate::egui_shell) fn correlation_method_definition(locale: &str, method: CorrelationMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        CorrelationMethod::Pearson => TermDefinitionSpec::new("Pearson r", tr(locale, "term_def.mv.corr_pearson")).with_reference_detail(
            "Pearson (1895): Linear product-moment correlation coefficient sensitive to outliers and non-linear relationships.",
        ),
        CorrelationMethod::Spearman => TermDefinitionSpec::new("Spearman r_s", tr(locale, "term_def.mv.corr_spearman")).with_reference_detail(
            "Spearman (1904): Pearson correlation computed on tied ranks; detects monotonic relationships without assuming linearity or normality.",
        ),
        CorrelationMethod::KendallTauB => TermDefinitionSpec::new("Kendall's \u{03c4}_b", tr(locale, "term_def.mv.corr_kendall"))
            .with_reference_detail(
                "Kendall (1938): Tie-adjusted concordance vs. discordance rank correlation; robust in small samples with frequent ties.",
            ),
    };
    spec.with_manual_url(ManualTopic::Multivariate.url())
}

/// Localized term definition + citation context for [`ClusterDistance`].
#[must_use]
pub(in crate::egui_shell) fn cluster_distance_definition(locale: &str, distance: ClusterDistance) -> TermDefinitionSpec<'static> {
    let spec = match distance {
        ClusterDistance::Euclidean => TermDefinitionSpec::new("Euclidean distance", tr(locale, "term_def.mv.dist_euclidean"))
            .with_reference_detail("Straight-line L₂ norm √Σ(x_i − y_i)²; sensitive to both profile shape and overall scale."),
        ClusterDistance::Manhattan => TermDefinitionSpec::new("Manhattan distance", tr(locale, "term_def.mv.dist_manhattan")).with_reference_detail(
            "City-block L₁ norm Σ|x_i − y_i|; less sensitive than Euclidean distance to single extreme coordinate differences.",
        ),
        ClusterDistance::Pearson => TermDefinitionSpec::new("Pearson distance (1 \u{2212} r)", tr(locale, "term_def.mv.dist_pearson"))
            .with_reference_detail(
                "Correlation dissimilarity 1 − r grouping profiles with similar relative shape regardless of baseline shift or scale.",
            ),
        ClusterDistance::Cosine => TermDefinitionSpec::new("Cosine distance", tr(locale, "term_def.mv.dist_cosine"))
            .with_reference_detail("Angular dissimilarity 1 − cos(θ) comparing vector orientation independently of overall magnitude."),
    };
    spec.with_manual_url(ManualTopic::Multivariate.url())
}

/// Localized term definition + citation context for [`ClusterLinkage`].
#[must_use]
pub(in crate::egui_shell) fn cluster_linkage_definition(locale: &str, linkage: ClusterLinkage) -> TermDefinitionSpec<'static> {
    let spec = match linkage {
        ClusterLinkage::Ward => TermDefinitionSpec::new("Ward linkage", tr(locale, "term_def.mv.link_ward")).with_reference_detail(
            "Ward (1963): Merges clusters minimizing the increase in total within-cluster sum of squared errors; favors compact, spherical clusters.",
        ),
        ClusterLinkage::Complete => TermDefinitionSpec::new("Complete linkage", tr(locale, "term_def.mv.link_complete")).with_reference_detail(
            "Farthest-neighbor merging using maximum pairwise distance between clusters; produces tight, well-separated clusters.",
        ),
        ClusterLinkage::Single => TermDefinitionSpec::new("Single linkage", tr(locale, "term_def.mv.link_single"))
            .with_reference_detail("Nearest-neighbor merging using minimum pairwise distance; can detect elongated shapes but is prone to chaining."),
        ClusterLinkage::Upgma => TermDefinitionSpec::new("UPGMA (Average linkage)", tr(locale, "term_def.mv.link_upgma"))
            .with_reference_detail("Sokal & Michener (1958): Unweighted pair-group average distance across all inter-cluster member pairs."),
        ClusterLinkage::Wpgma => TermDefinitionSpec::new("WPGMA (Weighted average)", tr(locale, "term_def.mv.link_wpgma")).with_reference_detail(
            "McQuitty (1966): Weighted pair-group average giving equal weight to each merged sub-cluster regardless of cluster size.",
        ),
        ClusterLinkage::Centroid => TermDefinitionSpec::new("Centroid linkage (UPGMC)", tr(locale, "term_def.mv.link_centroid"))
            .with_reference_detail("Merges clusters with the closest mean centroids; dendrogram heights can occasionally invert."),
        ClusterLinkage::Median => TermDefinitionSpec::new("Median linkage (WPGMC)", tr(locale, "term_def.mv.link_median"))
            .with_reference_detail("Gower (1967): Weighted centroid linkage averaging the two merged cluster centers equally regardless of size."),
    };
    spec.with_manual_url(ManualTopic::Multivariate.url())
}

/// Localized term definition + citation context for [`KMeansAlgorithm`].
#[must_use]
pub(in crate::egui_shell) fn kmeans_algorithm_definition(locale: &str, alg: KMeansAlgorithm) -> TermDefinitionSpec<'static> {
    let spec = match alg {
        KMeansAlgorithm::Lloyd => TermDefinitionSpec::new("Lloyd's algorithm", tr(locale, "term_def.mv.kmeans_lloyd"))
            .with_reference_detail("Lloyd (1982): Batch-updates all cluster assignments and recomputes centroids each iteration until convergence."),
        KMeansAlgorithm::HartiganWong => TermDefinitionSpec::new("Hartigan\u{2013}Wong algorithm", tr(locale, "term_def.mv.kmeans_hartigan_wong"))
            .with_reference_detail("Hartigan & Wong (1979): Evaluates single-point transfers that strictly reduce within-cluster sum of squares; often finds lower-SSE optima."),
        KMeansAlgorithm::MacQueen => TermDefinitionSpec::new("MacQueen's algorithm", tr(locale, "term_def.mv.kmeans_macqueen"))
            .with_reference_detail("MacQueen (1967): Updates cluster centroids incrementally immediately after each point changes cluster membership."),
    };
    spec.with_manual_url(ManualTopic::Multivariate.url())
}

/// Localized term definition + citation context for [`SplineLowessMethod`].
#[must_use]
pub(in crate::egui_shell) fn spline_lowess_method_definition(locale: &str, method: SplineLowessMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        SplineLowessMethod::NaturalCubicSpline => TermDefinitionSpec::new("Natural Cubic Spline", tr(locale, "term_def.curve.cubic_spline"))
            .with_reference_detail(
                "de Boor (1978): Exact C² piecewise cubic interpolation passing through every knot with zero second derivative at endpoints.",
            ),
        SplineLowessMethod::AkimaSubspline => TermDefinitionSpec::new("Akima Subspline", tr(locale, "term_def.curve.akima")).with_reference_detail(
            "Akima (1970): Local C¹ piecewise cubic spline using 5-point secant slope weights to suppress ringing and overshoot near sharp bends.",
        ),
        SplineLowessMethod::SmoothingSpline => TermDefinitionSpec::new("Smoothing Spline", tr(locale, "term_def.curve.smoothing_spline"))
            .with_reference_detail("Reinsch (1967): Penalized cubic spline balancing residual sum of squares against integrated squared curvature."),
        SplineLowessMethod::Lowess => TermDefinitionSpec::new("LOWESS", tr(locale, "term_def.curve.lowess")).with_reference_detail(
            "Cleveland (1979): Locally weighted linear regression with tricube kernel weights and iterative bisquare outlier downweighting.",
        ),
        SplineLowessMethod::PointToPoint => TermDefinitionSpec::new("Point-to-Point", tr(locale, "term_def.curve.point_to_point"))
            .with_reference_detail(
                "Piecewise-linear interpolation in data space resampled onto dense (X, Y) vertices for lookup or area calculations.",
            ),
    };
    spec.with_manual_url(ManualTopic::FitSplineLowess.url())
}

/// Localized term definition + citation context for smoothing operations in Curve Calculus.
#[must_use]
pub(in crate::egui_shell) fn curve_calculus_op_definition(locale: &str, op: &CurveCalculusOp) -> Option<TermDefinitionSpec<'static>> {
    let spec = match op {
        CurveCalculusOp::SmoothSavitzkyGolay { .. } => {
            TermDefinitionSpec::new("Savitzky\u{2013}Golay filter", tr(locale, "term_def.curve.savitzky_golay")).with_reference_detail(
                "Savitzky & Golay (1964): Local least-squares polynomial smoothing preserving peak height and width better than a boxcar average.",
            )
        }
        CurveCalculusOp::SmoothMovingAverage { .. } => TermDefinitionSpec::new("Moving average", tr(locale, "term_def.curve.moving_avg"))
            .with_reference_detail("Centered sliding-window arithmetic mean reducing high-frequency noise at the cost of flattening sharp peaks."),
        CurveCalculusOp::SmoothLowess { .. } => TermDefinitionSpec::new("LOWESS", tr(locale, "term_def.curve.lowess")).with_reference_detail(
            "Cleveland (1979): Locally weighted linear regression with tricube kernel weights and iterative bisquare outlier downweighting.",
        ),
        CurveCalculusOp::FirstDerivative | CurveCalculusOp::SecondDerivative | CurveCalculusOp::CumulativeIntegral { .. } => return None,
    };
    Some(spec.with_manual_url(ManualTopic::CurveCalculus.url()))
}

/// Localized term definition + citation context for Bailer (1988) independent-cohort AUC SE.
#[must_use]
pub(in crate::egui_shell) fn auc_bailer_definition(locale: &str) -> TermDefinitionSpec<'static> {
    TermDefinitionSpec::new("Bailer (1988) independent-cohort SE", tr(locale, "term_def.curve.auc_bailer"))
        .with_reference_detail("Bailer (1988): Exact knot-weighted trapezoidal AUC variance for destructive sampling where different subjects are measured at each time point.")
        .with_manual_url(ManualTopic::AreaUnderCurve.url())
}

/// Localized term definition + citation context for [`TwoProportionsMethod`] in Power Studio.
#[must_use]
pub(in crate::egui_shell) fn power_two_proportions_definition(locale: &str, method: TwoProportionsMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        TwoProportionsMethod::PooledNullUnpooledAlt => TermDefinitionSpec::new(
            "Pooled Null / Unpooled Alt",
            tr(locale, "term_def.power.prop_pooled"),
        )
        .with_reference_detail(
            "Fleiss, Levin & Paik (2003): Uses pooled variance under H₀ and unpooled variance under H₁; matches the standard two-proportion z-test.",
        ),
        TwoProportionsMethod::Unpooled => TermDefinitionSpec::new("Unpooled Wald SE", tr(locale, "term_def.power.prop_unpooled"))
            .with_reference_detail("Uses unpooled group variances p₁(1−p₁)/n₁ + p₂(1−p₂)/n₂ under both null and alternative hypotheses."),
        TwoProportionsMethod::CohensH => TermDefinitionSpec::new("Arcsine Cohen's h", tr(locale, "term_def.power.prop_cohens_h"))
            .with_reference_detail(
                "Cohen (1988): Variance-stabilizing arcsine transformation h = 2·arcsin(√p₁) − 2·arcsin(√p₂) for two-proportion power.",
            ),
    };
    spec.with_manual_url(ManualTopic::PowerAnalysis.url())
}

/// Localized term definition + citation context for [`SurvivalPowerMethod`] in Power Studio.
#[must_use]
pub(in crate::egui_shell) fn power_survival_definition(locale: &str, method: SurvivalPowerMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        SurvivalPowerMethod::Schoenfeld => TermDefinitionSpec::new("Schoenfeld (1983)", tr(locale, "term_def.power.surv_schoenfeld"))
            .with_reference_detail("Schoenfeld (1983): Required log-rank events D = (z_α + z_β)² / [p(1−p)·(ln HR)²] under proportional hazards."),
        SurvivalPowerMethod::Freedman => TermDefinitionSpec::new("Freedman (1982)", tr(locale, "term_def.power.surv_freedman"))
            .with_reference_detail("Freedman (1982): Required log-rank events using (HR + 1)² / (HR − 1)²; slightly more conservative than Schoenfeld for extreme hazard ratios."),
    };
    spec.with_manual_url(ManualTopic::PowerAnalysis.url())
}

/// Localized term definition + citation context for [`CorrelationPowerMethod`] in Power Studio.
#[must_use]
pub(in crate::egui_shell) fn power_correlation_definition(locale: &str, method: CorrelationPowerMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        CorrelationPowerMethod::FisherZ | CorrelationPowerMethod::FisherZWithTCrit => {
            TermDefinitionSpec::new("Fisher z-transform", tr(locale, "term_def.power.corr_fisher_z")).with_reference_detail(
                "Fisher (1921): Normal approximation on atanh(r) with variance 1 / (n − 3); accurate across moderate to large sample sizes.",
            )
        }
        CorrelationPowerMethod::ExactTTransform | CorrelationPowerMethod::ConditionalSlopeT => {
            TermDefinitionSpec::new("Exact t-transform", tr(locale, "term_def.power.corr_exact_t")).with_reference_detail(
                "Uses the exact Student-t critical value t = r·√((n − 2)/(1 − r²)) for improved accuracy at small sample sizes.",
            )
        }
    };
    spec.with_manual_url(ManualTopic::PowerAnalysis.url())
}
