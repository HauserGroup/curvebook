//! In-situ click-to-learn-more definitions for specialist Results-sheet metric labels (`DP2.5`, `DP5`).
//!
//! Results sheets stay completely clean at rest (zero extra ink, unchanged column widths). On row/cell
//! hover or keyboard focus, recognized specialist metric labels reveal a subtle dotted underline and
//! `?` cue; clicking (or pressing `Enter`/`Space` while focused) opens the shared `ui_kit` term
//! definition popover with a localized explanation, canonical literature citation, and an allowlisted
//! `"Read full guide ↗"` online manual link.

use egui::{Align2, Color32, FontId, Id, Rect, Response, Sense, Stroke, Ui, pos2, vec2};

use crate::ManualTopic;
use crate::egui_shell::Tokens;
use crate::egui_shell::ui_kit::{
    TermDefinitionSpec, TermPopoverTriggerInput, TooltipSpec, drive_term_definition_popover, show_domain_tooltip, show_tooltip_for_control,
};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::formatting::diagnostic_metric_summary;

/// Look up a specialist statistical term definition for a Results-sheet row or column label.
///
/// Deliberately returns `None` for everyday descriptive terms (`Mean`, `SD`, `SEM`, `N`, `Median`,
/// `IQR`, `Min`, `Max`, `Sum`) and for companion confidence-interval rows (`95% CI of ...`) so
/// Results sheets stay calm and focused on genuinely specialist metrics.
#[must_use]
pub(crate) fn result_metric_term_definition(locale: &str, label: &str) -> Option<TermDefinitionSpec<'static>> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("% ci") {
        return None;
    }

    if lower.contains("hougaard") || lower.contains("|g1|") {
        return Some(
            TermDefinitionSpec::new("Hougaard |g1|", tr(locale, "term_def.result.hougaard_g1"))
                .with_reference_detail("Hougaard (1985); Ratkowsky (1990): Asymptotic skewness |g1| < 0.1 linear; 0.1–1.0 moderate; > 1.0 skewed (use profile-likelihood CI).")
                .with_manual_url(ManualTopic::FittingUncertainty.url()),
        );
    }
    if lower == "dependency" || lower == "parameter dependency" {
        return Some(
            TermDefinitionSpec::new("Dependency", tr(locale, "term_def.result.dependency"))
                .with_reference_detail(
                    "Motulsky & Christopoulos (2004): Dependency = 1 − 1/VIF in [0, 1]; values > 0.99 indicate severe parameter collinearity.",
                )
                .with_manual_url(ManualTopic::FittingUncertainty.url()),
        );
    }
    if lower == "sy.x" || lower == "weighted sy.x" || lower.contains("(sy.x)") {
        return Some(
            TermDefinitionSpec::new("Sy.x", tr(locale, "term_def.result.syx"))
                .with_reference_detail("Residual standard deviation Sy.x = sqrt(SS_residual / df) in the units of Y.")
                .with_manual_url(ManualTopic::FittingUncertainty.url()),
        );
    }
    if lower == "rsdr" || lower.starts_with("rsdr ") || lower.starts_with("rsdr(") {
        return Some(
            TermDefinitionSpec::new("RSDR", tr(locale, "term_def.result.rsdr"))
                .with_reference_detail(
                    "Motulsky & Brown (2006): 68.27th percentile of |residuals| scaled by n/(n − k) for robust Cauchy/ROUT regression.",
                )
                .with_manual_url(ManualTopic::OutlierDetection.url()),
        );
    }
    if lower == "aicc" || lower == "difference in aicc" || lower.ends_with(" aicc") || lower.contains("aicc (") || lower.ends_with(" qaicc") {
        return Some(
            TermDefinitionSpec::new("AICc", tr(locale, "term_def.result.aicc"))
                .with_reference_detail("Hurvich & Tsai (1989); Burnham & Anderson (2002): AICc = AIC + 2k(k + 1)/(n − k − 1).")
                .with_manual_url(ManualTopic::FittingModelComparison.url()),
        );
    }
    if lower == "akaike weight" {
        return Some(
            TermDefinitionSpec::new("Akaike weight", tr(locale, "term_def.result.akaike_weight"))
                .with_reference_detail("Burnham & Anderson (2002): w_i = exp(−½ ΔAICc_i) / Σ exp(−½ ΔAICc_j).")
                .with_manual_url(ManualTopic::FittingModelComparison.url()),
        );
    }
    if lower == "bic" || lower == "bic (reml)" || lower == "reml bic" {
        return Some(
            TermDefinitionSpec::new("BIC", tr(locale, "term_def.result.bic"))
                .with_reference_detail("Schwarz (1978): BIC = −2·ℓ + k·ln(n), penalizing extra parameters more strongly than AICc.")
                .with_manual_url(ManualTopic::FittingModelComparison.url()),
        );
    }
    if lower.starts_with("runs test") {
        return Some(
            TermDefinitionSpec::new("Runs test", tr(locale, "term_def.result.runs_test"))
                .with_reference_detail("Wald & Wolfowitz (1940): Tests sequential sign alternations of residuals along X for systematic lack of fit.")
                .with_manual_url(ManualTopic::FittingUncertainty.url()),
        );
    }
    if lower == "expected normal quantile" || lower == "q-q normal quantile" || lower == "blom quantile" {
        return Some(
            TermDefinitionSpec::new("Blom normal quantile", tr(locale, "term_def.result.blom_quantile"))
                .with_reference_detail("Blom (1958): Standard normal plotting quantiles Φ⁻¹((i − 0.375) / (n + 0.25)).")
                .with_manual_url(ManualTopic::LinearRegression.url()),
        );
    }
    if lower == "vif" {
        return Some(
            TermDefinitionSpec::new("VIF", tr(locale, "term_def.result.vif"))
                .with_reference_detail("Marquardt (1970); Fox & Monette (1992): VIF_j = 1 / (1 − R_j²); < 5 low collinearity, > 10 severe overlap.")
                .with_manual_url(ManualTopic::GeneralizedLinearModel.url()),
        );
    }
    if lower.starts_with("pseudo r")
        || lower.starts_with("mcfadden r")
        || lower.starts_with("nagelkerke r")
        || lower.starts_with("tjur r")
        || lower.starts_with("tjur's r")
    {
        return Some(
            TermDefinitionSpec::new("Pseudo R\u{00b2}", tr(locale, "term_def.result.pseudo_r2"))
                .with_reference_detail(
                    "McFadden (1974); Nagelkerke (1991); Tjur (2009): Likelihood- or discrimination-based fit indices for binary/GLM models.",
                )
                .with_manual_url(ManualTopic::SimpleLogisticRegression.url()),
        );
    }
    if lower.starts_with("hosmer-lemeshow") || lower.starts_with("hosmer\u{2013}lemeshow") {
        return Some(
            TermDefinitionSpec::new("Hosmer\u{2013}Lemeshow", tr(locale, "term_def.result.hosmer_lemeshow"))
                .with_reference_detail("Hosmer & Lemeshow (1980): Risk-decile chi-square calibration test comparing observed vs. predicted events.")
                .with_manual_url(ManualTopic::SimpleLogisticRegression.url()),
        );
    }
    if lower == "cook's d" || lower.contains("cook's d") {
        return Some(
            TermDefinitionSpec::new("Cook's D", tr(locale, "term_def.result.cooks_d"))
                .with_reference_detail("Cook (1977): Leave-one-out distance D_i combining standardized residual and hat-matrix leverage h_ii.")
                .with_manual_url(ManualTopic::GeneralizedLinearModel.url()),
        );
    }
    if lower == "leverage" {
        return Some(
            TermDefinitionSpec::new("Leverage", tr(locale, "term_def.result.leverage"))
                .with_reference_detail("Hoaglin & Welsch (1978): Hat-matrix diagonal h_ii in [0, 1]; points with h_ii > 2p/n have high leverage.")
                .with_manual_url(ManualTopic::GeneralizedLinearModel.url()),
        );
    }
    if lower == "concordance (c-index)" || lower == "c-index" {
        return Some(
            TermDefinitionSpec::new("Concordance (C-index)", tr(locale, "term_def.result.concordance_c_index"))
                .with_reference_detail("Harrell et al. (1982): Proportion of comparable subject pairs ordered concordantly by predicted risk.")
                .with_manual_url(ManualTopic::Survival.url()),
        );
    }
    if lower == "kaiser retained pcs" {
        return Some(
            TermDefinitionSpec::new("Kaiser criterion (PCs)", tr(locale, "term_def.result.kaiser_pcs"))
                .with_reference_detail("Kaiser (1960): Retains principal components with eigenvalue λ > 1 on standardized (correlation-matrix) data.")
                .with_manual_url(ManualTopic::Multivariate.url()),
        );
    }
    if lower.starts_with("hedges' g") || lower == "g_s" || lower == "g_av" || lower == "g_z" {
        return Some(
            TermDefinitionSpec::new("Hedges' g", tr(locale, "term_def.result.hedges_g"))
                .with_reference_detail("Hedges (1981); Lakens (2013): Small-sample bias-corrected standardized mean difference g = d · J(df).")
                .with_manual_url(ManualTopic::InterpretingEffectSizeAndCi.url()),
        );
    }
    if lower.starts_with("cohen's d") || lower == "d_z" || lower == "d_s" {
        return Some(
            TermDefinitionSpec::new("Cohen's d", tr(locale, "term_def.result.cohens_d"))
                .with_reference_detail("Cohen (1988); Lakens (2013): Standardized mean difference in pooled SD (d_s) or difference SD (d_z) units.")
                .with_manual_url(ManualTopic::InterpretingEffectSizeAndCi.url()),
        );
    }
    if lower.starts_with("glass's delta") {
        return Some(
            TermDefinitionSpec::new("Glass's \u{0394}", tr(locale, "term_def.result.glass_delta"))
                .with_reference_detail("Glass (1976): Mean difference standardized by the control/reference group SD alone.")
                .with_manual_url(ManualTopic::TwoGroupComparison.url()),
        );
    }
    if lower.contains("cliff's delta") || lower.starts_with("rank-biserial r") {
        return Some(
            TermDefinitionSpec::new("Cliff's delta", tr(locale, "term_def.result.cliffs_delta"))
                .with_reference_detail("Cliff (1993, 1996); Kerby (2014): Dominance statistic δ = P(X > Y) − P(X < Y) ∈ [−1, 1].")
                .with_manual_url(ManualTopic::TwoGroupComparison.url()),
        );
    }
    if lower.starts_with("hodges-lehmann") || lower.starts_with("hodges\u{2013}lehmann") {
        return Some(
            TermDefinitionSpec::new("Hodges\u{2013}Lehmann shift", tr(locale, "term_def.result.hodges_lehmann"))
                .with_reference_detail(
                    "Hodges & Lehmann (1963): Median of all pairwise differences (or Walsh pairwise averages for paired/one-sample tests).",
                )
                .with_manual_url(ManualTopic::TwoGroupComparison.url()),
        );
    }
    if lower.starts_with("brunner-munzel") || lower.starts_with("brunner\u{2013}munzel") {
        return Some(
            TermDefinitionSpec::new("Brunner\u{2013}Munzel W", tr(locale, "term_def.result.brunner_munzel"))
                .with_reference_detail(
                    "Brunner & Munzel (2000); Neubert & Brunner (2007): Rank test of stochastic equality without equal-shape assumptions.",
                )
                .with_manual_url(ManualTopic::TwoGroupComparison.url()),
        );
    }
    if lower.contains("bayes factor") || lower == "bf10" || lower == "bf01" || lower == "log10bf10" {
        return Some(
            TermDefinitionSpec::new("JZS Bayes Factor", tr(locale, "term_def.result.bayes_factor"))
                .with_reference_detail("Rouder et al. (2009): Jeffreys–Zellner–Siow Cauchy prior (r = √2/2) marginal likelihood ratio BF₁₀.")
                .with_manual_url(ManualTopic::TwoGroupComparison.url()),
        );
    }
    if lower.starts_with("harrell-davis") || lower.starts_with("harrell\u{2013}davis") {
        return Some(
            TermDefinitionSpec::new("Harrell\u{2013}Davis quantile", tr(locale, "term_def.result.harrell_davis"))
                .with_reference_detail(
                    "Harrell & Davis (1982): Beta-weighted linear combination of all order statistics for smooth quantile estimation.",
                )
                .with_manual_url(ManualTopic::DescriptiveStats.url()),
        );
    }
    if lower.starts_with("g-g ")
        || lower.contains("greenhouse-geisser")
        || lower.contains("geisser-greenhouse")
        || lower.contains("geisser\u{2013}greenhouse")
    {
        return Some(
            TermDefinitionSpec::new("Geisser\u{2013}Greenhouse \u{03b5}", tr(locale, "term_def.result.geisser_greenhouse"))
                .with_reference_detail("Geisser & Greenhouse (1958): Scales repeated-measures numerator and denominator df by ε ∈ [1/(k − 1), 1].")
                .with_manual_url(ManualTopic::DefaultsGreenhouseGeisser.url()),
        );
    }
    if lower.starts_with("h-f ") || lower.contains("huynh-feldt") || lower.contains("huynh\u{2013}feldt") {
        return Some(
            TermDefinitionSpec::new("Huynh\u{2013}Feldt \u{03b5}", tr(locale, "term_def.result.huynh_feldt"))
                .with_reference_detail("Huynh & Feldt (1976); Lecoutre (1991): Less conservative sphericity df adjustment capped at ε = 1.")
                .with_manual_url(ManualTopic::OneWayAnova.url()),
        );
    }
    if lower.starts_with("mauchly ") {
        return Some(
            TermDefinitionSpec::new("Mauchly's sphericity", tr(locale, "term_def.result.mauchly_sphericity"))
                .with_reference_detail("Mauchly (1940): Likelihood-ratio test of covariance sphericity across within-subject condition contrasts.")
                .with_manual_url(ManualTopic::DefaultsGreenhouseGeisser.url()),
        );
    }
    if lower.contains("kenward-roger") || lower.contains("kenward\u{2013}roger") {
        return Some(
            TermDefinitionSpec::new("Kenward\u{2013}Roger df", tr(locale, "term_def.result.kenward_roger_df"))
                .with_reference_detail("Kenward & Roger (1997): Small-sample adjusted Wald F and denominator df for mixed-effects REML models.")
                .with_manual_url(ManualTopic::DefaultsRemlKenwardRoger.url()),
        );
    }
    if lower.contains("satterthwaite") {
        return Some(
            TermDefinitionSpec::new("Satterthwaite df", tr(locale, "term_def.result.satterthwaite_df"))
                .with_reference_detail(
                    "Satterthwaite (1946); Fai & Cornelius (1996): Effective denominator df for REML variance-component contrasts.",
                )
                .with_manual_url(ManualTopic::DefaultsRemlKenwardRoger.url()),
        );
    }
    if lower == "icc" || lower == "reml icc" || lower.starts_with("icc (") {
        return Some(
            TermDefinitionSpec::new("ICC", tr(locale, "term_def.result.icc"))
                .with_reference_detail("Shrout & Fleiss (1979): Intraclass correlation σ²_cluster / (σ²_cluster + σ²_residual) in [0, 1].")
                .with_manual_url(ManualTopic::NestedComparison.url()),
        );
    }
    if lower.contains("partial eta") || lower.contains("generalized eta") || trimmed == "\u{03b7}\u{00b2}_G" || trimmed == "\u{03b7}\u{00b2}_p" {
        return Some(
            TermDefinitionSpec::new("Partial \u{03b7}\u{00b2}", tr(locale, "term_def.result.partial_eta_squared"))
                .with_reference_detail("Cohen (1973); Steiger (2004): Partial η² = SS_effect / (SS_effect + SS_error) with noncentral-F CI.")
                .with_manual_url(ManualTopic::FactorialAnova.url()),
        );
    }
    if lower.starts_with("omega squared") || trimmed == "\u{03c9}\u{00b2}" {
        return Some(
            TermDefinitionSpec::new("Omega squared (\u{03c9}\u{00b2})", tr(locale, "term_def.result.omega_squared"))
                .with_reference_detail("Hays (1963); Olejnik & Algina (2003): Bias-reduced population variance-accounted-for estimator in ANOVA.")
                .with_manual_url(ManualTopic::OneWayAnova.url()),
        );
    }
    if lower == "epsilon squared" {
        return Some(
            TermDefinitionSpec::new("Epsilon squared (\u{03b5}\u{00b2})", tr(locale, "term_def.result.epsilon_squared"))
                .with_reference_detail("King et al. (2018); Tomczak & Tomczak (2014): Rank-based Kruskal–Wallis effect size ε² = H / (N − 1).")
                .with_manual_url(ManualTopic::OneWayAnova.url()),
        );
    }
    if lower == "cohen's f" {
        return Some(
            TermDefinitionSpec::new("Cohen's f", tr(locale, "term_def.result.cohens_f"))
                .with_reference_detail("Cohen (1988): Omnibus ANOVA effect size f = sqrt(η² / (1 − η²)).")
                .with_manual_url(ManualTopic::OneWayAnova.url()),
        );
    }
    if lower.starts_with("brown-forsythe") || lower.starts_with("brown\u{2013}forsythe") {
        return Some(
            TermDefinitionSpec::new("Brown\u{2013}Forsythe", tr(locale, "term_def.result.brown_forsythe"))
                .with_reference_detail("Brown & Forsythe (1974): Unequal-variance ANOVA F* / median-centered variance homogeneity test.")
                .with_manual_url(ManualTopic::LeveneTest.url()),
        );
    }
    if lower == "fdr q value" || lower.starts_with("adjusted q") || lower.contains("fdr-adjusted q") || lower == "q (fdr)" {
        return Some(
            TermDefinitionSpec::new("Adjusted q (FDR)", tr(locale, "term_def.result.fdr_q"))
                .with_reference_detail("Benjamini & Hochberg (1995); Storey (2003): Minimum FDR threshold Q at which a test is declared a discovery.")
                .with_manual_url(ManualTopic::InterpretingMultiplicityPAndQ.url()),
        );
    }
    if lower.contains("bky decision") {
        return Some(
            TermDefinitionSpec::new("BKY decision value", tr(locale, "term_def.result.bky_decision"))
                .with_reference_detail("Benjamini, Krieger & Yekutieli (2006): Two-stage adaptive step-up FDR decision threshold at target Q.")
                .with_manual_url(ManualTopic::PValueStack.url()),
        );
    }
    if lower.starts_with("type s error") {
        return Some(
            TermDefinitionSpec::new("Type S error rate", tr(locale, "term_def.result.type_s_error"))
                .with_reference_detail("Gelman & Carlin (2014): Probability that a statistically significant estimate has the wrong sign.")
                .with_manual_url(ManualTopic::PowerAnalysis.url()),
        );
    }
    if lower.starts_with("exaggeration ratio") || lower.contains("type m") {
        return Some(
            TermDefinitionSpec::new("Exaggeration ratio (Type M)", tr(locale, "term_def.result.type_m_exaggeration"))
                .with_reference_detail("Gelman & Carlin (2014): Expected magnitude-exaggeration factor conditional on statistical significance.")
                .with_manual_url(ManualTopic::PowerAnalysis.url()),
        );
    }
    if lower == "rmst" || lower.contains("rmst") || lower.contains("restricted mean survival") {
        return Some(
            TermDefinitionSpec::new("RMST", tr(locale, "term_def.result.rmst"))
                .with_reference_detail(
                    "Royston & Parmar (2013); Uno et al. (2014): Integral of Kaplan–Meier S(t) over [0, τ] with Greenwood-type variance.",
                )
                .with_manual_url(ManualTopic::Survival.url()),
        );
    }
    if lower.starts_with("gray test") {
        return Some(
            TermDefinitionSpec::new("Gray's K-sample test", tr(locale, "term_def.result.gray_test"))
                .with_reference_detail("Gray (1988): Compares subdistribution cumulative incidence functions (CIF) under competing risks.")
                .with_manual_url(ManualTopic::CompetingRisks.url()),
        );
    }
    if lower.contains("greenwood") {
        return Some(
            TermDefinitionSpec::new("Greenwood SE", tr(locale, "term_def.result.greenwood_se"))
                .with_reference_detail("Greenwood (1926); Klein & Moeschberger (2003): Nonparametric variance estimator for Kaplan–Meier S(t).")
                .with_manual_url(ManualTopic::Survival.url()),
        );
    }
    if lower.contains("delong") {
        return Some(
            TermDefinitionSpec::new("DeLong SE", tr(locale, "term_def.result.delong_se"))
                .with_reference_detail("DeLong, DeLong & Clarke-Pearson (1988): Nonparametric structural-components SE for empirical ROC AUC.")
                .with_manual_url(ManualTopic::RocCurve.url()),
        );
    }
    if lower.contains("youden") {
        return Some(
            TermDefinitionSpec::new("Youden's J", tr(locale, "term_def.result.youden_j"))
                .with_reference_detail("Youden (1950): J = Sensitivity + Specificity − 1, maximizing balanced discrimination at equal error costs.")
                .with_manual_url(ManualTopic::RocCurve.url()),
        );
    }
    if lower.contains("brier score") || lower == "brier" {
        return Some(
            TermDefinitionSpec::new("Brier score", tr(locale, "term_def.result.brier_score"))
                .with_reference_detail("Brier (1950): Proper scoring rule (1/n) Σ (p_i − y_i)² measuring probability calibration and sharpness.")
                .with_manual_url(ManualTopic::SimpleLogisticRegression.url()),
        );
    }
    if lower.starts_with("cohen's kappa") {
        return Some(
            TermDefinitionSpec::new("Cohen's \u{03ba}", tr(locale, "term_def.result.cohens_kappa"))
                .with_reference_detail("Cohen (1960, 1968): Chance-corrected inter-rater agreement κ = (p_o − p_e) / (1 − p_e).")
                .with_manual_url(ManualTopic::Contingency.url()),
        );
    }
    if lower.starts_with("breslow-day") || lower.starts_with("breslow\u{2013}day") {
        return Some(
            TermDefinitionSpec::new("Breslow\u{2013}Day\u{2013}Tarone", tr(locale, "term_def.result.breslow_day_tarone"))
                .with_reference_detail("Breslow & Day (1980); Tarone (1985): Chi-square test of odds-ratio homogeneity across K strata.")
                .with_manual_url(ManualTopic::CochranMantelHaenszel.url()),
        );
    }
    if lower.contains("shapiro-wilk") || lower.contains("shapiro\u{2013}wilk") {
        return Some(
            TermDefinitionSpec::new("Shapiro\u{2013}Wilk", tr(locale, "term_def.result.shapiro_wilk"))
                .with_reference_detail("Shapiro & Wilk (1965); Royston (1992, 1995): Order-statistic correlation diagnostic W for Gaussianity.")
                .with_manual_url(ManualTopic::DescriptiveStats.url()),
        );
    }
    if lower.contains("anderson-darling") || lower.contains("anderson\u{2013}darling") {
        return Some(
            TermDefinitionSpec::new("Anderson\u{2013}Darling", tr(locale, "term_def.result.anderson_darling"))
                .with_reference_detail(
                    "Anderson & Darling (1954); D'Agostino & Stephens (1986): Tail-weighted empirical CDF normality statistic A²*.",
                )
                .with_manual_url(ManualTopic::DescriptiveStats.url()),
        );
    }
    if lower.contains("d'agostino-pearson") || lower.contains("d'agostino\u{2013}pearson") {
        return Some(
            TermDefinitionSpec::new("D'Agostino\u{2013}Pearson K\u{00b2}", tr(locale, "term_def.result.dagostino_pearson"))
                .with_reference_detail("D'Agostino, Belanger & D'Agostino (1990): Omnibus skewness-and-kurtosis normality test K² ~ χ²(2).")
                .with_manual_url(ManualTopic::DescriptiveStats.url()),
        );
    }
    if lower == "s-value" || lower == "s value" || lower.starts_with("s-value ") {
        return Some(
            TermDefinitionSpec::new("S-value", tr(locale, "term_def.result.s_value"))
                .with_reference_detail(
                    "Greenland (2019); Rafi & Greenland (2020): Shannon surprisal S = −log₂(P) bits of information against the test model.",
                )
                .with_manual_url(ManualTopic::InterpretingPValuesAndSValues.url()),
        );
    }

    None
}

/// Paint a subtle dotted underline and compact `?` badge inside `cell_vis` ONLY while hovered,
/// keyboard-focused, or while its term popover is open (completely invisible at rest, `DP2.5`).
fn paint_hover_term_scent(ui: &Ui, tokens: &Tokens, cell_vis: Rect, badge_rect: Rect, active: bool) {
    let painter = ui.painter().with_clip_rect(cell_vis);
    let ink = if active { tokens.accent } else { tokens.text_muted };

    // Subtle dotted baseline underline across the label span (avoiding the badge itself).
    let y = (cell_vis.bottom() - 3.5).round();
    let (mut x, x_end) = if badge_rect.center().x < cell_vis.center().x {
        ((badge_rect.right() + 2.0).min(cell_vis.right() - 4.0), cell_vis.right() - 6.0)
    } else {
        (cell_vis.left() + 6.0, (badge_rect.left() - 2.0).max(cell_vis.left() + 6.0))
    };
    while x + 1.5 <= x_end {
        painter.line_segment([pos2(x, y), pos2((x + 1.5).min(x_end), y)], Stroke::new(1.0, ink));
        x += 4.0;
    }

    // Compact subtle `?` badge revealed on hover/focus/open.
    let c = badge_rect.center();
    let r = 6.0_f32;
    let fill = if active { tokens.active_bg } else { Color32::TRANSPARENT };
    let glyph_fg = if active { tokens.text_strong } else { tokens.text_muted };
    painter.circle(c, r, fill, Stroke::new(1.0, ink));
    painter.text(c, Align2::CENTER_CENTER, "?", FontId::proportional(tokens.metrics.font_ui_small_pt), glyph_fg);
}

/// Inputs for wiring hover/focus click-to-learn-more help on a Results column header.
pub(super) struct ResultColHeaderHelpCtx<'a> {
    pub(super) tab_id: &'a str,
    pub(super) c_idx: usize,
    pub(super) display_h: &'a str,
    pub(super) cell_rect: Rect,
    pub(super) cell_vis: Rect,
    pub(super) hdr_resp: &'a Response,
    pub(super) h_elided: bool,
    pub(super) enabled: bool,
}

/// Wire hover/focus click-to-learn-more term help and fallback tooltips on a Results column header.
///
/// Column header click still selects the entire column cleanly; clicking the hover-revealed `?`
/// badge on the left edge of the right-aligned header (or activating it via keyboard) opens the
/// shared workspace-level term definition popover.
pub(super) fn attach_result_column_header_help(ui: &mut Ui, tokens: &Tokens, ctx: &ResultColHeaderHelpCtx<'_>) {
    let ResultColHeaderHelpCtx { tab_id, c_idx, display_h, cell_rect, cell_vis, hdr_resp, h_elided, enabled } = *ctx;
    if let Some(def) = result_metric_term_definition(tokens.locale, display_h) {
        let mut popover_open = false;
        if enabled && cell_vis.width() >= 22.0 && cell_vis.height() >= 14.0 {
            let badge_rect = Rect::from_min_size(pos2(cell_vis.left() + 3.0, cell_vis.center().y - 7.5), vec2(15.0, 15.0)).intersect(cell_vis);
            let cue_resp =
                ui.interact(badge_rect, Id::unique(("res_hdr_term", tab_id, c_idx)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let widget_id = format!("result.header.col.{c_idx}.info");
            popover_open = drive_term_definition_popover(
                ui,
                tokens,
                &cue_resp,
                TermPopoverTriggerInput {
                    widget_id: &widget_id,
                    anchor_rect: badge_rect,
                    control_rect: cell_rect,
                    def,
                    popover_z_layer: ZLayer::FloatingOverlay,
                    allow_hover_open: false,
                    show_method_ref_link: false,
                },
            );
            let show_scent = popover_open || hdr_resp.hovered() || hdr_resp.has_focus() || cue_resp.hovered() || cue_resp.has_focus();
            if show_scent {
                paint_hover_term_scent(ui, tokens, cell_vis, badge_rect, popover_open || cue_resp.hovered());
            }
            let ak_term = format!("Definition of {}", def.term);
            cue_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, ak_term.clone()));
            ui.ctx().accesskit_node_builder(cue_resp.id, |node| {
                node.set_expanded(popover_open);
                node.set_has_popup(egui::accesskit::HasPopup::Dialog);
            });
        }
        if !popover_open {
            let summary = diagnostic_metric_summary(tokens.locale, display_h).or(Some(def.definition));
            let spec = TooltipSpec { title: display_h, shortcut: None, summary, disabled_reason: None };
            let _ = show_domain_tooltip(hdr_resp, tokens, display_h, h_elided, spec);
        }
        return;
    }

    let diag_tip = diagnostic_metric_summary(tokens.locale, display_h);
    if h_elided || diag_tip.is_some() {
        let spec = TooltipSpec { title: display_h, shortcut: None, summary: diag_tip, disabled_reason: None };
        let _ = if diag_tip.is_some() {
            show_domain_tooltip(hdr_resp, tokens, display_h, h_elided, spec)
        } else {
            show_tooltip_for_control(hdr_resp, tokens, display_h, h_elided, spec)
        };
    }
}

/// Inputs for wiring hover/focus click-to-learn-more help on a Results row-stub label.
pub(super) struct ResultRowStubHelpCtx<'a> {
    pub(super) r_idx: usize,
    pub(super) row_lbl: &'a str,
    pub(super) stub_rect: Rect,
    pub(super) stub_vis: Rect,
    pub(super) stub_resp: &'a Response,
    pub(super) stub_elided: bool,
    pub(super) enabled: bool,
}

/// Wire hover/focus click-to-learn-more term help and fallback tooltips on a Results row-stub label.
///
/// Row-stub labels remain completely clean at rest. Hovering or focusing a specialist metric row
/// reveals a subtle dotted underline and `?` cue; clicking the label or pressing `Enter`/`Space`
/// opens the shared workspace-level term definition popover.
pub(super) fn attach_result_row_stub_help(ui: &Ui, tokens: &Tokens, ctx: &ResultRowStubHelpCtx<'_>) {
    let ResultRowStubHelpCtx { r_idx, row_lbl, stub_rect, stub_vis, stub_resp, stub_elided, enabled } = *ctx;
    if row_lbl.is_empty() {
        return;
    }
    if let Some(def) = result_metric_term_definition(tokens.locale, row_lbl) {
        let mut popover_open = false;
        if enabled {
            let badge_rect = Rect::from_min_size(pos2(stub_vis.right() - 18.0, stub_vis.center().y - 7.5), vec2(15.0, 15.0)).intersect(stub_vis);
            let widget_id = format!("result.header.row.{r_idx}");
            popover_open = drive_term_definition_popover(
                ui,
                tokens,
                stub_resp,
                TermPopoverTriggerInput {
                    widget_id: &widget_id,
                    anchor_rect: badge_rect,
                    control_rect: stub_rect,
                    def,
                    popover_z_layer: ZLayer::FloatingOverlay,
                    allow_hover_open: false,
                    show_method_ref_link: false,
                },
            );
            if popover_open || stub_resp.hovered() || stub_resp.has_focus() {
                if stub_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if badge_rect.width() >= 10.0 {
                    paint_hover_term_scent(ui, tokens, stub_vis, badge_rect, popover_open);
                }
            }
            ui.ctx().accesskit_node_builder(stub_resp.id, |node| {
                node.set_expanded(popover_open);
                node.set_has_popup(egui::accesskit::HasPopup::Dialog);
            });
        }
        if !popover_open {
            let summary = diagnostic_metric_summary(tokens.locale, row_lbl).or(Some(def.definition));
            let spec = TooltipSpec { title: row_lbl, shortcut: None, summary, disabled_reason: None };
            let _ = show_domain_tooltip(stub_resp, tokens, row_lbl, stub_elided, spec);
        }
        return;
    }

    let stub_diag_tip = diagnostic_metric_summary(tokens.locale, row_lbl);
    if stub_elided || stub_diag_tip.is_some() {
        let spec = TooltipSpec { title: row_lbl, shortcut: None, summary: stub_diag_tip, disabled_reason: None };
        let _ = if stub_diag_tip.is_some() {
            show_domain_tooltip(stub_resp, tokens, row_lbl, stub_elided, spec)
        } else {
            show_tooltip_for_control(stub_resp, tokens, row_lbl, stub_elided, spec)
        };
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::MANUAL_TOPIC_URLS;

    #[test]
    fn specialist_result_metrics_have_distinct_localized_definitions_and_allowlisted_urls() {
        let canonical_samples = [
            "Hougaard |g1|",
            "Dependency",
            "Sy.x",
            "RSDR",
            "AICc",
            "Akaike weight",
            "BIC",
            "Runs test P value",
            "Expected normal quantile",
            "VIF",
            "McFadden R squared",
            "Hosmer-Lemeshow chi2",
            "Cook's D",
            "Leverage",
            "Concordance (C-index)",
            "Kaiser retained PCs",
            "Hedges' g_s (pooled SD)",
            "Cohen's d_z (SD of differences)",
            "Glass's Delta (group A SD)",
            "Cliff's delta (dominance)",
            "Hodges-Lehmann median diff.",
            "Brunner-Munzel W",
            "Bayes factor (BF10)",
            "Harrell-Davis",
            "G-G epsilon",
            "H-F epsilon",
            "Mauchly W",
            "Kenward-Roger df",
            "Satterthwaite df",
            "ICC",
            "Partial eta squared",
            "Omega squared (omega^2)",
            "Epsilon squared",
            "Cohen's f",
            "Brown-Forsythe F*",
            "FDR q value",
            "BKY decision value (at Q = 5%)",
            "Type S error rate (two-sided)",
            "Exaggeration ratio (Type M, two-sided)",
            "Restricted Mean Survival Time (RMST)",
            "Gray test chi-square",
            "Greenwood SE",
            "ROC AUC SE (DeLong)",
            "Max Youden J",
            "Brier score",
            "Cohen's kappa (unweighted)",
            "Breslow-Day-Tarone chi-square",
            "Shapiro-Wilk W",
            "Anderson-Darling A2*",
            "D'Agostino-Pearson K2",
            "S-value",
        ];

        let allowlisted: BTreeSet<&str> = MANUAL_TOPIC_URLS.iter().map(|s| s.url).collect();
        let mut seen_defs_en = BTreeSet::new();

        for label in canonical_samples {
            let spec_en = result_metric_term_definition("en", label).unwrap_or_else(|| panic!("expected specialist term definition for `{label}`"));
            assert!(!spec_en.term.trim().is_empty(), "`{label}` term must not be empty");
            assert!(!spec_en.definition.trim().is_empty(), "`{label}` en definition must not be empty");
            assert!(!spec_en.definition.starts_with("term_def."), "`{label}` en definition fell back to raw key: {}", spec_en.definition);
            assert!(seen_defs_en.insert(spec_en.definition), "duplicate English definition for `{label}`: {}", spec_en.definition);
            assert!(spec_en.reference_detail.is_some_and(|r| !r.trim().is_empty()), "`{label}` must provide canonical academic reference_detail");
            let url = spec_en.manual_url.unwrap_or_else(|| panic!("`{label}` must attach an allowlisted manual_url"));
            assert!(allowlisted.contains(url), "`{label}` manual_url `{url}` is not in MANUAL_TOPIC_URLS");

            for locale in ["de", "ja", "ar"] {
                let spec_loc =
                    result_metric_term_definition(locale, label).unwrap_or_else(|| panic!("expected localized `{locale}` definition for `{label}`"));
                assert!(!spec_loc.definition.trim().is_empty());
                assert!(!spec_loc.definition.starts_with("term_def."));
                assert_ne!(spec_loc.definition, spec_en.definition, "`{label}` definition in `{locale}` must be localized rather than raw English");
            }
        }
    }

    #[test]
    fn basic_result_labels_and_ci_rows_are_skipped() {
        let skipped = [
            "",
            "Mean",
            "SD",
            "SEM",
            "N",
            "Median",
            "IQR",
            "Min",
            "Max",
            "Sum",
            "P value",
            "Std. Error",
            "R²",
            "95% CI of Hedges' g_s (pooled SD)",
            "95% CI (omega^2)",
            "95% CI (partial eta^2)",
        ];
        for label in skipped {
            assert!(result_metric_term_definition("en", label).is_none(), "basic or companion CI label `{label}` must not get specialist term help");
        }
    }
}
