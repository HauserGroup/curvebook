//! Declarative statistical term glossary and shared in-app Method Reference drill-up card
//! (`DP5`, `I5.10`, `R36.7`).
//!
//! Keeps localized definitions and peer-reviewed reference notes centralized so `two_group.rs`,
//! `stat_params.rs`, `stat_params_tabs.rs`, `descriptive_outlier.rs`, `stat_anova_modal/`, and
//! `fit_modal/` attach consistent visual scent and drill-up context without duplicating tables.

use curvebook_doc::{FitMethod, ModelComparisonMethod, MultiplicityMethod, TwoGroupMethod, WeightingScheme};
use egui::{CornerRadius, Key, Modifiers, Stroke, Ui};

use crate::ManualTopic;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::icons::IconId;
use crate::egui_shell::stat_anova_modal::{ClippedTextSpec, multiplicity_hover_help, render_selectable_status_text};
use crate::egui_shell::ui_kit::{
    LinkButtonSpec, MethodReferenceDrillUp, TermDefinitionSpec, TooltipMode, consume_key_if, icon_button, link_button, record_visible_viewport,
    request_term_manual_link,
};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use crate::i18n::tr;
use crate::inspect::ZLayer;

/// Statistical ANOVA / repeated-measures / variance-homogeneity terms surfaced with in-situ scent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::egui_shell) enum AnovaTerm {
    Welch,
    Ordinary,
    RepeatedMeasures,
    KruskalWallis,
    Friedman,
    BrownForsythe,
    GeisserGreenhouse,
    HuynhFeldt,
    MixedEffectsReml,
    TrimmedMeans,
}

/// Advanced inference options in the Two-Group dialog surfaced with in-situ scent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::egui_shell) enum TwoGroupOptionTerm {
    Tost,
    BayesFactor,
    BootstrapCi,
}

fn multiplicity_term_title(locale: &str, method: MultiplicityMethod) -> &'static str {
    match method {
        MultiplicityMethod::None => tr(locale, "stat_params.post_hoc.none"),
        MultiplicityMethod::TukeyHsd => tr(locale, "stat_params.post_hoc.tukey"),
        MultiplicityMethod::Dunnett { .. } => tr(locale, "stat_params.post_hoc.dunnett"),
        MultiplicityMethod::Sidak => tr(locale, "stat_params.post_hoc.sidak"),
        MultiplicityMethod::Bonferroni => tr(locale, "stat_params.post_hoc.bonferroni"),
        MultiplicityMethod::HolmBonferroni => tr(locale, "stat_params.post_hoc.holm_bonferroni"),
        MultiplicityMethod::Hochberg => tr(locale, "stat_params.post_hoc.hochberg"),
        MultiplicityMethod::Hommel => tr(locale, "stat_params.post_hoc.hommel"),
        MultiplicityMethod::HolmSidak => tr(locale, "stat_params.post_hoc.holm_sidak"),
        MultiplicityMethod::DunnettT3 => tr(locale, "stat_params.post_hoc.dunnett_t3"),
        MultiplicityMethod::GamesHowell => tr(locale, "stat_params.post_hoc.games_howell"),
        MultiplicityMethod::TamhaneT2 => tr(locale, "stat_params.post_hoc.tamhane_t2"),
        MultiplicityMethod::DunnRankSum => tr(locale, "stat_params.post_hoc.dunn"),
        MultiplicityMethod::LinearTrend => tr(locale, "stat_params.post_hoc.linear_trend"),
        MultiplicityMethod::BenjaminiHochbergFdr => tr(locale, "stat_params.post_hoc.bh"),
        MultiplicityMethod::BenjaminiYekutieliFdr => tr(locale, "stat_params.post_hoc.by"),
        MultiplicityMethod::TwoStageBkyFdr => tr(locale, "stat_params.post_hoc.bky"),
        MultiplicityMethod::NewmanKeuls => tr(locale, "stat_params.post_hoc.newman_keuls"),
        MultiplicityMethod::Duncan => tr(locale, "stat_params.post_hoc.duncan"),
        MultiplicityMethod::FisherLsd => tr(locale, "stat_params.post_hoc.fisher_lsd"),
        MultiplicityMethod::Scheffe => tr(locale, "stat_params.post_hoc.scheffe"),
    }
}

const fn multiplicity_reference_citation(method: MultiplicityMethod) -> &'static str {
    match method {
        MultiplicityMethod::None => "Unadjusted omnibus-only reporting without pairwise multiplicity correction.",
        MultiplicityMethod::TukeyHsd => {
            "Tukey (1953) & Kramer (1956): Studentized range q distribution for all-pairs simultaneous CIs under equal variances."
        }
        MultiplicityMethod::Dunnett { .. } => {
            "Dunnett (1955): Multivariate t distribution comparing each treatment against one designated control column."
        }
        MultiplicityMethod::Sidak => "Šídák (1967): Single-step FWER bound p_adj = 1 − (1 − p)^m with simultaneous confidence limits.",
        MultiplicityMethod::Bonferroni => {
            "Bonferroni (1936): Single-step union bound p_adj = min(1, m·p) controlling strong FWER under any dependence."
        }
        MultiplicityMethod::HolmBonferroni => {
            "Holm (1979): Sequentially rejective step-down Bonferroni procedure; uniformly more powerful than Bonferroni under any dependence."
        }
        MultiplicityMethod::Hochberg => "Hochberg (1988): Step-up FWER procedure valid under independence or positive regression dependence (PRDS).",
        MultiplicityMethod::Hommel => {
            "Hommel (1988): Closed-testing Simes FWER procedure valid under independence or PRDS; uniformly at least as powerful as Hochberg."
        }
        MultiplicityMethod::HolmSidak => "Holm (1979) / Šídák (1967): Step-down multiplicity adjustment p_adj(i) = 1 − (1 − p_(i))^(m − i + 1).",
        MultiplicityMethod::DunnettT3 => {
            "Dunnett (1980): Studentized maximum modulus with Welch–Satterthwaite df for unequal variances and small samples."
        }
        MultiplicityMethod::GamesHowell => {
            "Games & Howell (1976): Unequal-variance Studentized range with Welch–Satterthwaite df for all-pairwise comparisons."
        }
        MultiplicityMethod::TamhaneT2 => "Tamhane (1979): Conservative unequal-variance Šídák-adjusted t-tests with Welch–Satterthwaite df.",
        MultiplicityMethod::DunnRankSum => "Dunn (1964): Tie-adjusted rank-sum z-tests following Kruskal–Wallis or Friedman with FWER adjustment.",
        MultiplicityMethod::LinearTrend => "Orthogonal polynomial linear-contrast F-test across ordered group columns.",
        MultiplicityMethod::BenjaminiHochbergFdr => {
            "Benjamini & Hochberg (1995): Step-up linear procedure controlling expected false discovery rate Q under independence or PRDS."
        }
        MultiplicityMethod::BenjaminiYekutieliFdr => {
            "Benjamini & Yekutieli (2001): Harmonic-scaled step-up procedure controlling FDR Q under arbitrary dependence."
        }
        MultiplicityMethod::TwoStageBkyFdr => {
            "Benjamini, Krieger & Yekutieli (2006): Two-stage adaptive FDR procedure estimating the proportion of true null hypotheses."
        }
        MultiplicityMethod::NewmanKeuls => "Newman (1939) & Keuls (1952): Step-down Studentized range test (does not control strong FWER for k > 3).",
        MultiplicityMethod::Duncan => "Duncan (1955): Step-down multiple-range test with protection level 1 − (1 − α)^(r − 1) (relaxed FWER).",
        MultiplicityMethod::FisherLsd => "Fisher (1935): Unadjusted pooled-variance pairwise t-tests without familywise error control.",
        MultiplicityMethod::Scheffe => {
            "Scheffé (1953): Simultaneous F-distribution critical value sqrt((k − 1)·F) covering all pairwise and complex linear contrasts."
        }
    }
}

/// Localized term definition + citation context for any [`MultiplicityMethod`].
#[must_use]
pub(in crate::egui_shell) fn multiplicity_term_definition(locale: &str, method: MultiplicityMethod) -> TermDefinitionSpec<'static> {
    TermDefinitionSpec::new(multiplicity_term_title(locale, method), multiplicity_hover_help(locale, method))
        .with_reference_detail(multiplicity_reference_citation(method))
        .with_manual_url(ManualTopic::MultipleComparisons.url())
}

/// Localized term definition + citation context for ANOVA, repeated-measures, and variance terms.
#[must_use]
pub(in crate::egui_shell) fn anova_term_definition(locale: &str, term: AnovaTerm) -> TermDefinitionSpec<'static> {
    match term {
        AnovaTerm::Welch => TermDefinitionSpec::new("Welch's ANOVA", tr(locale, "term_def.anova.welch"))
            .with_reference_detail("Welch (1951); Delacre et al. (2019): Variance-weighted F-statistic with Satterthwaite denominator df (no equal-SD assumption).")
            .with_manual_url(ManualTopic::OneWayAnova.url()),
        AnovaTerm::Ordinary => TermDefinitionSpec::new("Ordinary One-Way ANOVA", tr(locale, "term_def.anova.ordinary"))
            .with_reference_detail("Fisher (1925): Classical F = MS_between / MS_within partitioning total sum of squares under pooled equal variance.")
            .with_manual_url(ManualTopic::OneWayAnova.url()),
        AnovaTerm::RepeatedMeasures => TermDefinitionSpec::new("Repeated-Measures ANOVA", tr(locale, "term_def.anova.rm"))
            .with_reference_detail("Maxwell, Delaney & Kelley (2017): Partitions between-subject variance out of residual error across matched rows.")
            .with_manual_url(ManualTopic::OneWayAnova.url()),
        AnovaTerm::KruskalWallis => TermDefinitionSpec::new("Kruskal\u{2013}Wallis", tr(locale, "term_def.anova.kruskal"))
            .with_reference_detail("Kruskal & Wallis (1952): Tie-corrected rank-sum H statistic comparing independent groups without assuming normality.")
            .with_manual_url(ManualTopic::OneWayAnova.url()),
        AnovaTerm::Friedman => TermDefinitionSpec::new("Friedman", tr(locale, "term_def.anova.friedman"))
            .with_reference_detail("Friedman (1937): Within-block rank-sum test comparing matched conditions across repeated-measures rows.")
            .with_manual_url(ManualTopic::OneWayAnova.url()),
        AnovaTerm::BrownForsythe => TermDefinitionSpec::new("Brown\u{2013}Forsythe", tr(locale, "term_def.anova.brown_forsythe"))
            .with_reference_detail("Brown & Forsythe (1974): Median-centered absolute-deviation ANOVA test for variance homogeneity; robust to skewed distributions.")
            .with_manual_url(ManualTopic::LeveneTest.url()),
        AnovaTerm::GeisserGreenhouse => TermDefinitionSpec::new("Geisser\u{2013}Greenhouse", tr(locale, "term_def.anova.geisser_greenhouse"))
            .with_reference_detail("Geisser & Greenhouse (1958): Multiplies numerator and denominator df by estimated epsilon (1/(k−1) ≤ ε ≤ 1) when sphericity fails.")
            .with_manual_url(ManualTopic::DefaultsGreenhouseGeisser.url()),
        AnovaTerm::HuynhFeldt => TermDefinitionSpec::new("Huynh\u{2013}Feldt", tr(locale, "term_def.anova.huynh_feldt"))
            .with_reference_detail("Huynh & Feldt (1976): Less conservative sphericity epsilon correction for repeated-measures F-tests when true ε > 0.75.")
            .with_manual_url(ManualTopic::DefaultsGreenhouseGeisser.url()),
        AnovaTerm::MixedEffectsReml => TermDefinitionSpec::new("Mixed-Effects REML", tr(locale, "term_def.anova.reml"))
            .with_reference_detail("Patterson & Thompson (1971); Kenward & Roger (1997): Restricted maximum likelihood fits repeated measures with missing cells and AR(1)/unstructured covariance.")
            .with_manual_url(ManualTopic::DefaultsRemlKenwardRoger.url()),
        AnovaTerm::TrimmedMeans => TermDefinitionSpec::new(tr(locale, "stats.trimmed.anova_segment"), tr(locale, "stats.trimmed.anova_tooltip"))
            .with_reference_detail("Wilcox (2017, §7.1): Heteroscedastic trimmed-mean F-test using Winsorized variances and Welch-type denominator df.")
            .with_manual_url(ManualTopic::OneWayAnova.url()),
    }
}

/// Localized term definition + citation context for all 14 [`TwoGroupMethod`] variants.
#[must_use]
pub(in crate::egui_shell) fn two_group_method_definition(locale: &str, method: TwoGroupMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        TwoGroupMethod::WelchT => TermDefinitionSpec::new("Welch's t", tr(locale, "term_def.two_group.welch_t"))
            .with_reference_detail("Welch (1947); Delacre et al. (2017): Unequal-variance t-statistic with Welch–Satterthwaite effective degrees of freedom."),
        TwoGroupMethod::UnpairedT => TermDefinitionSpec::new(tr(locale, "two_group.method.unpaired_student_equal_var"), tr(locale, "term_def.two_group.unpaired_t"))
            .with_reference_detail("Student (1908): Pooled-variance two-sample t-test with df = n₁ + n₂ − 2 assuming equal population standard deviations."),
        TwoGroupMethod::PairedT => TermDefinitionSpec::new("Paired Student t", tr(locale, "term_def.two_group.paired_t"))
            .with_reference_detail("Student (1908): One-sample t-test on within-pair differences d_i = B_i − A_i with df = n_pairs − 1."),
        TwoGroupMethod::MannWhitneyU => TermDefinitionSpec::new("Mann\u{2013}Whitney U", tr(locale, "term_def.two_group.mann_whitney"))
            .with_reference_detail("Mann & Whitney (1947); Hodges & Lehmann (1963): Rank-sum U test with exact/tie-corrected P values and Hodges–Lehmann shift CI."),
        TwoGroupMethod::WilcoxonSignedRank => TermDefinitionSpec::new("Wilcoxon signed-rank", tr(locale, "term_def.two_group.wilcoxon"))
            .with_reference_detail("Wilcoxon (1945): Signed-rank sum of non-zero paired differences with Hodges–Lehmann pseudomedian shift estimate."),
        TwoGroupMethod::OneSampleT { .. } => TermDefinitionSpec::new("One-sample t", tr(locale, "term_def.two_group.one_sample_t"))
            .with_reference_detail("Student (1908): Compares a single sample mean against a fixed theoretical value μ₀ with df = n − 1."),
        TwoGroupMethod::LognormalWelchT => TermDefinitionSpec::new(tr(locale, "two_group.method.lognormal_welch"), tr(locale, "term_def.two_group.lognormal_welch"))
            .with_reference_detail("Welch's t-test evaluated on ln(Y) for strictly positive data; back-transformed estimate gives the geometric mean ratio."),
        TwoGroupMethod::LognormalUnpairedT => TermDefinitionSpec::new("Lognormal t", tr(locale, "term_def.two_group.lognormal"))
            .with_reference_detail("Pooled-variance Student t-test on ln(Y) for strictly positive lognormal data; reports geometric mean ratio and CI."),
        TwoGroupMethod::RatioPairedT => TermDefinitionSpec::new("Ratio paired t", tr(locale, "term_def.two_group.ratio_paired"))
            .with_reference_detail("Paired t-test on log ratios ln(B_i / A_i) for strictly positive matched pairs; back-transforms to geometric mean fold change."),
        TwoGroupMethod::OneSampleRatioT { .. } => TermDefinitionSpec::new(tr(locale, "two_group.method.one_sample_ratio_t"), tr(locale, "term_def.two_group.one_sample_ratio_t"))
            .with_reference_detail("One-sample t-test on ln(Y) against ln(μ₀) for strictly positive ratios or fold-change measurements."),
        TwoGroupMethod::BrunnerMunzel => TermDefinitionSpec::new(tr(locale, "two_group.method.brunner_munzel"), tr(locale, "term_def.two_group.brunner_munzel"))
            .with_reference_detail("Brunner & Munzel (2000); Neubert & Brunner (2007): Rank-based test of stochastic equality P(X < Y) + ½P(X = Y) = 0.5 without equal-shape assumptions."),
        TwoGroupMethod::OneSampleWilcoxon { .. } => TermDefinitionSpec::new("One-sample Wilcoxon", tr(locale, "term_def.two_group.one_sample_wilcoxon"))
            .with_reference_detail("Wilcoxon (1945): Nonparametric signed-rank test comparing one sample's median against a theoretical value."),
        TwoGroupMethod::KolmogorovSmirnov => TermDefinitionSpec::new("Kolmogorov\u{2013}Smirnov", tr(locale, "term_def.two_group.ks"))
            .with_reference_detail("Kolmogorov (1933); Smirnov (1939): Two-sample supremum distance D = sup |F₁(x) − F₂(x)| detecting location, spread, or shape differences."),
        TwoGroupMethod::PairedSignTest => TermDefinitionSpec::new("Paired binomial sign", tr(locale, "term_def.two_group.sign"))
            .with_reference_detail("Exact two-sided binomial test on counts of positive vs. negative paired differences; requires no symmetry assumption."),
        TwoGroupMethod::YuenT => TermDefinitionSpec::new("Yuen's trimmed t", tr(locale, "term_def.two_group.yuen_t"))
            .with_reference_detail("Yuen (1974): Heteroscedastic t-test on trimmed means using Winsorized variances for robustness to heavy tails and outliers."),
        TwoGroupMethod::PairedYuenT => TermDefinitionSpec::new("Paired Yuen trimmed t", tr(locale, "term_def.two_group.paired_yuen_t"))
            .with_reference_detail("Yuen (1974); Wilcox (2017): Trimmed-mean paired comparison using Winsorized covariance for skewed or heavy-tailed matched differences."),
        TwoGroupMethod::ShiftFunction => TermDefinitionSpec::new("Shift function", tr(locale, "term_def.two_group.shift_function"))
            .with_reference_detail("Doksum (1974); Wilcox (2017): Compares Harrell–Davis deciles across two independent distributions with simultaneous confidence bands."),
    };
    spec.with_manual_url(ManualTopic::TwoGroupComparison.url())
}

/// Localized term definition + citation context for TOST, JZS Bayes Factor, and Bootstrap CI.
#[must_use]
pub(in crate::egui_shell) fn two_group_option_definition(locale: &str, opt: TwoGroupOptionTerm) -> TermDefinitionSpec<'static> {
    let spec = match opt {
        TwoGroupOptionTerm::Tost => TermDefinitionSpec::new("TOST Equivalence", tr(locale, "term_def.two_group.tost"))
            .with_reference_detail("Schuirmann (1987); Lakens (2017): Two One-Sided Tests establish equivalence when the (1 − 2α) CI lies strictly inside [Δ_L, Δ_U]."),
        TwoGroupOptionTerm::BayesFactor => TermDefinitionSpec::new("JZS Bayes Factor", tr(locale, "term_def.two_group.bayes_factor"))
            .with_reference_detail("Rouder et al. (2009): Jeffreys–Zellner–Siow Cauchy prior on standardized effect size δ (default scale r = √2/2 ≈ 0.7071) yielding BF₁₀."),
        TwoGroupOptionTerm::BootstrapCi => TermDefinitionSpec::new("Bootstrap CI", tr(locale, "term_def.two_group.bootstrap_ci"))
            .with_reference_detail("Efron & Tibshirani (1993): Deterministic BCa (bias-corrected and accelerated) or percentile bootstrap resampling intervals."),
    };
    spec.with_manual_url(ManualTopic::TwoGroupComparison.url())
}

/// Localized term definition + citation context for nonlinear model comparison methods.
#[must_use]
pub(in crate::egui_shell) fn fit_compare_definition(locale: &str, method: ModelComparisonMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        ModelComparisonMethod::ExtraSumOfSquaresF => TermDefinitionSpec::new("Extra sum-of-squares F-test", tr(locale, "term_def.fit.compare.extra_f"))
            .with_reference_detail("Motulsky & Christopoulos (2004): F = [(SS₁ − SS₂)/(DF₁ − DF₂)] / (SS₂/DF₂) for nested Gaussian least-squares models."),
        ModelComparisonMethod::Aicc => TermDefinitionSpec::new("AICc", tr(locale, "term_def.fit.compare.aicc"))
            .with_reference_detail("Hurvich & Tsai (1989); Burnham & Anderson (2002): Small-sample corrected Akaike Information Criterion with Akaike weights and evidence ratio."),
        ModelComparisonMethod::LikelihoodRatioTest => TermDefinitionSpec::new("Likelihood Ratio Test (LRT)", tr(locale, "term_def.fit.compare.lrt"))
            .with_reference_detail("Wilks (1938): Asymptotic chi-square deviance difference G² = 2·(ℓ_full − ℓ_null) ~ χ²(Δk) for nested likelihood or Poisson models."),
    };
    spec.with_manual_url(ManualTopic::FittingModelComparison.url())
}

/// Localized term definition + citation context for nonlinear regression objectives.
#[must_use]
pub(in crate::egui_shell) fn fit_method_definition(locale: &str, method: FitMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        FitMethod::LeastSquares => TermDefinitionSpec::new("Ordinary / Weighted Least Squares", tr(locale, "term_def.fit.method.ls"))
            .with_reference_detail("Levenberg–Marquardt (1963) Gauss–Newton minimization of weighted squared residuals Σ w_i·(y_i − ŷ_i)² under Gaussian error."),
        FitMethod::PoissonDeviance => TermDefinitionSpec::new("Poisson Count Regression (Deviance)", tr(locale, "term_def.fit.method.poisson"))
            .with_reference_detail("McCullagh & Nelder (1989): Minimizes Poisson log-likelihood deviance 2·Σ[y_i·ln(y_i/ŷ_i) − (y_i − ŷ_i)] for non-negative count data."),
        FitMethod::RobustCauchy => TermDefinitionSpec::new("Cauchy M-estimator (Robust Regression)", tr(locale, "term_def.fit.method.robust"))
            .with_reference_detail("Motulsky & Brown (2006): Minimizes Lorentzian/Cauchy loss Σ ln(1 + (r_i / s)²) so extreme residuals cannot pull the fitted curve."),
        FitMethod::RoutOutlierElimination { .. } => TermDefinitionSpec::new("ROUT (Q)", tr(locale, "term_def.fit.method.rout"))
            .with_reference_detail("Motulsky & Brown (2006): Fits robust Cauchy model, computes RSDR scale, flags outliers via Benjamini–Hochberg FDR at Q%, and refits cleaned points."),
    };
    spec.with_manual_url(ManualTopic::FittingMethods.url())
}

/// Localized term definition + citation context for nonlinear residual weighting schemes.
#[must_use]
pub(in crate::egui_shell) fn fit_weighting_definition(locale: &str, scheme: WeightingScheme) -> TermDefinitionSpec<'static> {
    let spec = match scheme {
        WeightingScheme::None => TermDefinitionSpec::new("No weighting", tr(locale, "term_def.fit.weight.none"))
            .with_reference_detail("Homoscedastic unweighted least squares (w_i = 1), optimal when residual SD is constant across all Y magnitudes."),
        WeightingScheme::RelativeSquare => TermDefinitionSpec::new("Relative 1/Y\u{00b2}", tr(locale, "term_def.fit.weight.rel_sq"))
            .with_reference_detail("Minimizes squared relative residuals Σ ((y_i − ŷ_i) / Y_i)²; optimal when measurement SD scales proportionally with Y (constant %CV)."),
        WeightingScheme::Relative => TermDefinitionSpec::new("Poisson-like 1/|Y|", tr(locale, "term_def.fit.weight.rel"))
            .with_reference_detail("Weighted least squares with w_i = 1 / |Y_i|; appropriate when variance grows linearly with the signal magnitude (Poisson-like scatter)."),
        WeightingScheme::InverseX => TermDefinitionSpec::new("1/X", tr(locale, "term_def.fit.weight.inv_x"))
            .with_reference_detail("Calibration-curve weighting w_i = 1 / |X_i| giving moderate priority to low-concentration standards."),
        WeightingScheme::InverseX2 => TermDefinitionSpec::new("1/X\u{00b2}", tr(locale, "term_def.fit.weight.inv_x2"))
            .with_reference_detail("Calibration-curve weighting w_i = 1 / X_i² emphasizing accuracy at low concentrations where assay SD scales with X."),
        WeightingScheme::ObservedSd => TermDefinitionSpec::new("1/SD\u{00b2} of replicates", tr(locale, "term_def.fit.weight.obs_sd"))
            .with_reference_detail("Inverse-variance weighting w_i = 1 / SD_i² giving higher weight to rows with tighter replicate precision."),
        WeightingScheme::GeneralPowerY(_) => TermDefinitionSpec::new("General power 1/|Y|^k", tr(locale, "term_def.fit.weight.gen_power_y"))
            .with_reference_detail("Power-of-Y variance weighting w_i = 1 / |Y_i|^k accommodating heteroscedastic assay variance."),
    };
    spec.with_manual_url(ManualTopic::FittingWeighting.url())
}

/// Localized term definition + citation context for standalone Outlier Detection algorithms.
#[must_use]
pub(in crate::egui_shell) fn outlier_method_definition(locale: &str, is_rout: bool) -> TermDefinitionSpec<'static> {
    let spec = if is_rout {
        TermDefinitionSpec::new("ROUT (Q)", tr(locale, "term_def.outlier.rout"))
            .with_reference_detail("Motulsky & Brown (2006): Robust median/RSDR scale estimation with Benjamini–Hochberg FDR at Q%; reliably flags multiple simultaneous outliers without masking.")
    } else {
        TermDefinitionSpec::new("Grubbs' ESD test", tr(locale, "term_def.outlier.grubbs"))
            .with_reference_detail("Grubbs (1969); Rosner (1983): Extreme Studentized Deviate Z = max|x_i − x̄| / s under Gaussianity; designed for a single outlier (or iterative ESD).")
    };
    spec.with_manual_url(ManualTopic::OutlierDetection.url())
}

/// Render the shared in-app Method Reference card at the top of an analysis parameter modal,
/// surfacing any term focused via an in-situ definition popover drill-up link alongside the
/// modal's overall statistical reference (`I5.10`).
pub(in crate::egui_shell) fn render_method_reference_panel(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    summary: &str,
    focus: Option<&MethodReferenceDrillUp>,
    open_flag: &mut bool,
) {
    let m = tokens.metrics;
    #[allow(clippy::cast_possible_truncation)]
    let pad = m.space_md.round() as i8;
    egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(Stroke::new(m.stroke_thin_pt, tokens.border))
        .corner_radius(CornerRadius::same(m.radius_md))
        .inner_margin(egui::Margin::same(pad))
        .show(ui, |ui| {
            let card = FormCtx::modal(ui, tokens, meta);
            let card_tokens = card.tokens;
            let card_meta = &mut *card.meta;
            card.ui.horizontal(|row_ui| {
                let ref_hdr = tr(locale, "dialog.analysis.method_ref");
                let hdr_resp = row_ui.add(
                    egui::Label::new(
                        egui::RichText::new(ref_hdr)
                            .font(crate::egui_shell::fonts::section_heading_font_id(row_ui.ctx(), card_tokens))
                            .strong()
                            .color(card_tokens.text_strong),
                    )
                    .wrap(),
                );
                record_visible_viewport(
                    row_ui,
                    card_meta,
                    &hdr_resp,
                    FrameInspectEntryInput { z_layer: ZLayer::ModalDialog, ..FrameInspectEntryInput::new("edit.method_ref.title", "label", ref_hdr) },
                );
                row_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |close_ui| {
                    let close_tip = tr(locale, "btn.close");
                    let close_resp = icon_button(close_ui, IconId::X, close_tip, false, card_tokens.metrics.min_hit_target_pt);
                    record_visible_viewport(
                        close_ui,
                        card_meta,
                        &close_resp,
                        FrameInspectEntryInput {
                            z_layer: ZLayer::ModalDialog,
                            ..FrameInspectEntryInput::new("edit.method_ref.close", "button", close_tip)
                        },
                    );
                    if close_resp.clicked() {
                        *open_flag = false;
                    }
                });
            });
            if let Some(focused) = focus {
                let focused_text = format!("{}: {}", focused.term, focused.detail);
                let _ = render_selectable_status_text(
                    card.ui,
                    card.meta,
                    ClippedTextSpec {
                        widget_id: "edit.method_ref.focus",
                        role: "label",
                        text: &focused_text,
                        font_size: m.font_ui_body_pt,
                        color: tokens.text_strong,
                        z_layer: ZLayer::ModalDialog,
                        tooltip: None,
                        record_meta: true,
                    },
                );
                if let Some(url) = focused.manual_url.as_deref() {
                    let link_resp = link_button(
                        card.ui,
                        card_tokens,
                        card.meta,
                        LinkButtonSpec {
                            font_size: m.font_ui_small_pt,
                            min_height: m.min_hit_target_pt,
                            pad_x: m.space_xxs,
                            tooltip_mode: TooltipMode::ModalAlwaysOpen,
                            ..LinkButtonSpec::new("edit.method_ref.manual_link", "Read full guide \u{2197}", ZLayer::ModalDialog)
                        },
                    );
                    let link_kb = link_resp.has_focus()
                        && (consume_key_if(card.ui, true, Modifiers::NONE, Key::Enter) || consume_key_if(card.ui, true, Modifiers::NONE, Key::Space));
                    if link_resp.clicked() || link_kb {
                        request_term_manual_link(card.ui.ctx(), url.to_owned());
                    }
                }
                card.ui.add_space(m.space_xs);
            }
            let _ = render_selectable_status_text(
                card.ui,
                card.meta,
                ClippedTextSpec {
                    widget_id: "edit.method_ref.body",
                    role: "label",
                    text: summary,
                    font_size: m.font_ui_small_pt,
                    color: tokens.text_primary,
                    z_layer: ZLayer::ModalDialog,
                    tooltip: None,
                    record_meta: true,
                },
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cb_1319_distinct_term_definitions_for_yuen_shift_and_weighting_schemes() {
        let welch = two_group_method_definition("en", TwoGroupMethod::WelchT);
        let paired = two_group_method_definition("en", TwoGroupMethod::PairedT);
        let ks = two_group_method_definition("en", TwoGroupMethod::KolmogorovSmirnov);
        let yuen = two_group_method_definition("en", TwoGroupMethod::YuenT);
        let paired_yuen = two_group_method_definition("en", TwoGroupMethod::PairedYuenT);
        let shift = two_group_method_definition("en", TwoGroupMethod::ShiftFunction);

        assert_ne!(yuen.definition, welch.definition);
        assert!(yuen.definition.contains("trimmed"));
        assert_ne!(paired_yuen.definition, paired.definition);
        assert!(paired_yuen.definition.contains("trimmed"));
        assert_ne!(shift.definition, ks.definition);
        assert!(shift.definition.contains("Harrell"));

        let inv_x2 = fit_weighting_definition("en", WeightingScheme::InverseX2);
        let inv_x = fit_weighting_definition("en", WeightingScheme::InverseX);
        let rel_sq = fit_weighting_definition("en", WeightingScheme::RelativeSquare);
        let gen_pow = fit_weighting_definition("en", WeightingScheme::GeneralPowerY(1.5));

        assert_ne!(inv_x.definition, inv_x2.definition);
        assert!(inv_x.definition.contains("1/|X|"));
        assert_ne!(gen_pow.definition, rel_sq.definition);
        assert_eq!(gen_pow.term, "General power 1/|Y|^k");
    }

    #[test]
    fn glossary_entries_attach_allowlisted_manual_urls() {
        let check = |spec: TermDefinitionSpec<'_>| {
            assert!(spec.manual_url.is_some(), "glossary entry `{}` must carry manual_url", spec.term);
            if let Some(url) = spec.manual_url {
                assert!(crate::validate_external_url(url).is_ok(), "glossary manual_url `{url}` must be allowlisted");
            }
        };
        check(multiplicity_term_definition("en", MultiplicityMethod::HolmSidak));
        for term in [
            AnovaTerm::Welch,
            AnovaTerm::Ordinary,
            AnovaTerm::RepeatedMeasures,
            AnovaTerm::KruskalWallis,
            AnovaTerm::Friedman,
            AnovaTerm::BrownForsythe,
            AnovaTerm::GeisserGreenhouse,
            AnovaTerm::HuynhFeldt,
            AnovaTerm::MixedEffectsReml,
            AnovaTerm::TrimmedMeans,
        ] {
            check(anova_term_definition("en", term));
        }
        check(two_group_method_definition("en", TwoGroupMethod::WelchT));
        for opt in [TwoGroupOptionTerm::Tost, TwoGroupOptionTerm::BayesFactor, TwoGroupOptionTerm::BootstrapCi] {
            check(two_group_option_definition("en", opt));
        }
        check(fit_compare_definition("en", ModelComparisonMethod::Aicc));
        check(fit_method_definition("en", FitMethod::LeastSquares));
        check(fit_weighting_definition("en", WeightingScheme::RelativeSquare));
        check(outlier_method_definition("en", true));
        check(outlier_method_definition("en", false));
    }
}
