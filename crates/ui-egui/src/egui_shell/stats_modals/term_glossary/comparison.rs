//! Comparison, ANOVA, repeated-measures, and multiplicity term definitions (`DP5`, `I5.10`, `R36.7`).

use curvebook_doc::{MultiplicityMethod, TwoGroupMethod};

use crate::ManualTopic;
use crate::egui_shell::stat_anova_modal::multiplicity_hover_help;
use crate::egui_shell::ui_kit::TermDefinitionSpec;
use crate::i18n::tr;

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

/// Localized term definition + citation context for all [`TwoGroupMethod`] variants.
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
