//! Statistical parameter modal dispatcher, dynamic test banners, and shared tabs (Design router, Range, RM, Multiplicity, Options, Diagnostics).

use curvebook_doc::{
    AnalysisKind, FractionDenominator, GlmFamily, MultiplicityMethod, MultivariateSpec, OutlierSpec, ProportionCiMethod, RepeatedMeasuresDesign,
    RmSphericityCorrection, RowSummaryKind, SumOfSquaresType, SurvivalAnalysisSpec, TableArchetype, TwoGroupMethod,
};
use curvebook_math::SafeClamp;
use egui::{Context, CornerRadius, Key, Modifiers, Stroke, Ui, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::{
    ControlEnablement, evaluate_dialog_button_for_app, evaluate_edit_params_tab, is_reml_mixed_effects_active, r1_sphericity_or_reml_control,
    r1b_post_hoc_option_enabled, r1b_sphericity_correction, r4_two_group_diagnostics,
};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, SegmentItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::stat_anova_modal::column_titles_for_draft;
use crate::egui_shell::{DiagToggleFlag, FrameInspectMeta, PendingUiIntents, StatParamsIntent, Tokens, UiIntent};

use super::StatsModalsEguiState;
use super::contingency::{ContingencyDesignCtx, render_contingency_design};
use super::factorial_mv::{MultivariateDesignCtx, render_factorial_anova_design, render_multivariate_design_controls};
use super::helpers::{
    AnalysisModalHost, contingency_method_label, df_method_label, dispatch_analysis_param_footer, method_reference_text, multiplicity_short_label,
    render_cov_structure_picker, render_df_method_picker, render_formula_bar, render_pvalue_format_controls, resolve_source_data_sheet,
    show_analysis_modal,
};
use super::model_formula::{build_live_symbolic_formula, render_stat_mv_data_tab, render_survival_design};
use super::nested_row_t::render_misc_stats_design;
use super::two_group::render_two_group_design;
use crate::egui_shell::inspect_bridge::ModalCaptureReport;
use crate::egui_shell::ui_kit::ModalShellSpec;

// ============================================================================
// 2. Generalized Statistical / GLM / Cox / PCA / PCR / Clustering / Survival Modals (§8.8)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StatTabDef {
    slug: &'static str,
    label: &'static str,
}

fn tabs_for_spec(app: &UiApp, spec: &curvebook_doc::AnalysisSpec, locale: &str) -> Vec<StatTabDef> {
    let is_mv = spec
        .source_sheet_id
        .as_ref()
        .and_then(|src| resolve_source_data_sheet(app.document(), src))
        .is_some_and(|ds| matches!(ds.archetype, TableArchetype::MultipleVariables(_)));
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(_) => vec![
            StatTabDef { slug: "experimental_design", label: tr(locale, "stat_params.tab.design_test") },
            StatTabDef { slug: "repeated_measures", label: tr(locale, "stat_params.tab.repeated_measures") },
            StatTabDef { slug: "options", label: tr(locale, "stat_params.tab.options") },
            StatTabDef { slug: "diagnostics", label: tr(locale, "stat_params.tab.diagnostics") },
        ],
        AnalysisKind::FactorialAnova(_) => {
            let mut v = Vec::new();
            if is_mv {
                v.push(StatTabDef { slug: "data", label: tr(locale, "stat_params.tab.data") });
            }
            v.push(StatTabDef { slug: "experimental_design", label: tr(locale, "stat_params.tab.design_model") });
            v.push(StatTabDef { slug: "repeated_measures", label: tr(locale, "stat_params.tab.repeated_measures") });
            v.push(StatTabDef { slug: "multiple_comparisons", label: tr(locale, "stat_params.tab.comparisons") });
            v.push(StatTabDef { slug: "options", label: tr(locale, "stat_params.tab.options") });
            v
        }
        AnalysisKind::Ancova(_) => {
            let mut v = Vec::new();
            if is_mv {
                v.push(StatTabDef { slug: "data", label: tr(locale, "stat_params.tab.data") });
            }
            v.push(StatTabDef { slug: "experimental_design", label: tr(locale, "stat_params.tab.design_model") });
            v.push(StatTabDef { slug: "multiple_comparisons", label: tr(locale, "stat_params.tab.comparisons") });
            v.push(StatTabDef { slug: "options", label: tr(locale, "stat_params.tab.options") });
            v.push(StatTabDef { slug: "diagnostics", label: tr(locale, "stat_params.tab.diagnostics") });
            v
        }
        AnalysisKind::CurveCalculus(_) | AnalysisKind::RowStatistics(_) | AnalysisKind::FractionOfTotal(_) => vec![
            StatTabDef { slug: "experimental_design", label: tr(locale, "stat_params.tab.parameters") },
            StatTabDef { slug: "options", label: tr(locale, "stat_params.tab.options") },
        ],
        AnalysisKind::NestedComparison(_) | AnalysisKind::MultipleRowTTests(_) => vec![
            StatTabDef { slug: "experimental_design", label: tr(locale, "stat_params.tab.design_data") },
            StatTabDef { slug: "multiple_comparisons", label: tr(locale, "stat_params.tab.multiple_comparisons") },
            StatTabDef { slug: "options", label: tr(locale, "stat_params.tab.options") },
        ],
        AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. })
        | AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { .. }) => vec![
            StatTabDef { slug: "data", label: tr(locale, "stat_params.tab.data") },
            StatTabDef { slug: "experimental_design", label: tr(locale, "stat_params.tab.model_formula") },
            StatTabDef { slug: "options", label: tr(locale, "stat_params.tab.options") },
            StatTabDef { slug: "diagnostics", label: tr(locale, "stat_params.tab.diagnostics") },
        ],
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }) => {
            let mut v = Vec::new();
            if is_mv {
                v.push(StatTabDef { slug: "data", label: tr(locale, "stat_params.tab.data") });
            }
            v.push(StatTabDef { slug: "experimental_design", label: tr(locale, "stat_params.tab.survival_tests") });
            v.push(StatTabDef { slug: "multiple_comparisons", label: tr(locale, "stat_params.tab.pairwise_logrank") });
            v.push(StatTabDef { slug: "options", label: tr(locale, "stat_params.tab.conf_options") });
            v
        }
        AnalysisKind::LinearRegression(_) => {
            let mut v = Vec::new();
            if is_mv {
                v.push(StatTabDef { slug: "data", label: tr(locale, "stat_params.tab.data") });
            }
            v.push(StatTabDef { slug: "experimental_design", label: tr(locale, "stat_params.tab.parameters") });
            v.push(StatTabDef { slug: "range", label: tr(locale, "stat_params.tab.range_curve") });
            v.push(StatTabDef { slug: "options", label: tr(locale, "stat_params.tab.options") });
            v.push(StatTabDef { slug: "diagnostics", label: tr(locale, "stat_params.tab.diagnostics") });
            v
        }
        _ => {
            let mut v = Vec::new();
            if is_mv {
                v.push(StatTabDef { slug: "data", label: tr(locale, "stat_params.tab.data") });
            }
            v.push(StatTabDef { slug: "experimental_design", label: tr(locale, "stat_params.tab.parameters") });
            v.push(StatTabDef { slug: "options", label: tr(locale, "stat_params.tab.options") });
            v.push(StatTabDef { slug: "diagnostics", label: tr(locale, "stat_params.tab.diagnostics") });
            v
        }
    }
}

fn resolve_survival_banner(surv: &SurvivalAnalysisSpec) -> (String, String) {
    match surv {
        SurvivalAnalysisSpec::KaplanMeier { log_rank_mantel_cox, gehan_breslow_wilcoxon, trend_test, .. } => {
            let mut tests = Vec::new();
            if *log_rank_mantel_cox {
                tests.push("Mantel-Cox");
            }
            if *gehan_breslow_wilcoxon {
                tests.push("Gehan-Wilcoxon");
            }
            if *trend_test {
                tests.push("Log-Rank Trend");
            }
            let summary = if tests.is_empty() { String::from("KM curves only") } else { tests.join(" + ") };
            (String::from("Parameters: Kaplan-Meier Survival"), format!("Product-limit KM ({summary})"))
        }
        SurvivalAnalysisSpec::CoxProportionalHazards { tie_method, predictor_columns, .. } => {
            let ties_label = match tie_method {
                curvebook_doc::CoxTieMethod::Breslow => "Breslow",
                curvebook_doc::CoxTieMethod::Efron => "Efron",
                curvebook_doc::CoxTieMethod::Exact => "Exact",
            };
            (String::from("Parameters: Cox Proportional Hazards"), format!("Cox PH ({} covariates, {ties_label} ties)", predictor_columns.len()))
        }
    }
}

fn resolve_multivariate_banner(mv: &MultivariateSpec, alpha: f64) -> (String, String) {
    match mv {
        MultivariateSpec::Pca { standardize, parallel_analysis_seed, pcr_outcome_column, .. } => {
            let title = if pcr_outcome_column.is_some() {
                String::from("Parameters: Principal Component Regression (PCR)")
            } else {
                String::from("Parameters: Principal Component Analysis (PCA)")
            };
            let matrix = if *standardize { "Correlation matrix (standardized)" } else { "Covariance matrix (centered)" };
            let pa = if parallel_analysis_seed.is_some() { " + Horn parallel analysis" } else { "" };
            let outcome = pcr_outcome_column.map_or(String::new(), |col| format!(" | Outcome: col {}", col + 1));
            (title, format!("{matrix}{pa}{outcome}"))
        }
        MultivariateSpec::CorrelationMatrix { spearman_rank, method } => {
            let label = match curvebook_doc::CorrelationMethod::resolve(*spearman_rank, *method) {
                curvebook_doc::CorrelationMethod::Pearson => "Pearson product-moment r",
                curvebook_doc::CorrelationMethod::Spearman => "Spearman rank r_s",
                curvebook_doc::CorrelationMethod::KendallTauB => "Kendall's tau-b rank correlation",
            };
            (String::from("Parameters: Correlation Matrix"), format!("{label} pairwise matrix (α={alpha:.3})"))
        }
        MultivariateSpec::Clustering { k_means_k, distance, linkage, .. } => {
            let dist_label = match distance {
                curvebook_doc::ClusterDistance::Euclidean => "Euclidean",
                curvebook_doc::ClusterDistance::Manhattan => "Manhattan",
                curvebook_doc::ClusterDistance::Pearson => "Pearson",
                curvebook_doc::ClusterDistance::Cosine => "Cosine",
            };
            let link_label = match linkage {
                curvebook_doc::ClusterLinkage::Ward => "Ward",
                curvebook_doc::ClusterLinkage::Complete => "Complete",
                curvebook_doc::ClusterLinkage::Single => "Single",
                curvebook_doc::ClusterLinkage::Upgma => "Average (UPGMA)",
                curvebook_doc::ClusterLinkage::Wpgma => "Weighted Average (WPGMA)",
                curvebook_doc::ClusterLinkage::Centroid => "Centroid (UPGMC)",
                curvebook_doc::ClusterLinkage::Median => "Median (WPGMC)",
            };
            (
                String::from("Parameters: Clustering & Dendrogram"),
                format!("{dist_label} / {link_label}{}", k_means_k.map_or_else(String::new, |k| format!(" + k-means (k={k})"))),
            )
        }
        MultivariateSpec::MultipleImputation { imputations_m, response_column, .. } => (
            String::from("Parameters: Multiple Imputation (Rubin MICE)"),
            format!("m={imputations_m} imputations{}", if response_column.is_some() { " + pooled GLM" } else { "" }),
        ),
    }
}

fn resolve_factorial_anova_banner(
    app: &UiApp,
    f: &curvebook_doc::FactorialAnovaSpec,
    predicate_cache: Option<&mut super::StatsModalPredicateCache>,
) -> (String, String) {
    let kind = if f.three_way {
        "Three-way"
    } else if f.multifactor_columns.len() >= 2 {
        "Multifactor N-way"
    } else {
        "Two-way"
    };
    let ss = match f.ss_type {
        SumOfSquaresType::TypeI => "Type I SS",
        SumOfSquaresType::TypeIII => "Type III SS",
    };
    let reml_active = f.mixed_effects_reml
        || match predicate_cache {
            Some(cache) => cache.is_reml_mixed_effects_active(app.mutation_seq(), &app.canvas_dialogs.edit_params, app.document()),
            None => is_reml_mixed_effects_active(&app.canvas_dialogs.edit_params, app.document()),
        };
    let rm = if reml_active {
        match f.residual_covariance {
            curvebook_doc::ResidualCovariance::CompoundSymmetry => "REML mixed-effects",
            curvebook_doc::ResidualCovariance::Unstructured => "REML mixed-effects, Unstructured",
            curvebook_doc::ResidualCovariance::Ar1 => "REML mixed-effects, AR(1)",
        }
    } else {
        match f.repeated_measures {
            RepeatedMeasuresDesign::None => "Between-subjects",
            RepeatedMeasuresDesign::RowFactorMatched => "Row-matched RM",
            RepeatedMeasuresDesign::ColumnFactorMatched => "Col-matched RM",
            RepeatedMeasuresDesign::BothFactorsMatched => "Doubly RM",
        }
    };
    let sph = if !reml_active && f.repeated_measures != RepeatedMeasuresDesign::None {
        match f.sphericity_correction {
            RmSphericityCorrection::None => "",
            RmSphericityCorrection::GreenhouseGeisser => ", GG",
            RmSphericityCorrection::HuynhFeldt => ", HF",
        }
    } else {
        ""
    };
    (String::from("Parameters: Factorial / Multifactor ANOVA"), format!("{kind} ANOVA ({rm}{sph}, {ss})"))
}

fn resolve_two_group_banner(t: &curvebook_doc::TwoGroupSpec, alpha: f64, is_pre_summarized: bool) -> (String, String) {
    let tail = match t.method {
        TwoGroupMethod::BrunnerMunzel => match t.effective_alternative() {
            curvebook_doc::analysis::AlternativeHypothesis::TwoSided => "two-sided",
            curvebook_doc::analysis::AlternativeHypothesis::Greater => "one-sided Greater (B > A)",
            curvebook_doc::analysis::AlternativeHypothesis::Less => "one-sided Less (B < A)",
        },
        TwoGroupMethod::OneSampleRatioT { .. } => match t.effective_alternative() {
            curvebook_doc::analysis::AlternativeHypothesis::TwoSided => "two-sided",
            curvebook_doc::analysis::AlternativeHypothesis::Greater => "one-sided Greater (GM > hypothetical)",
            curvebook_doc::analysis::AlternativeHypothesis::Less => "one-sided Less (GM < hypothetical)",
        },
        TwoGroupMethod::OneSampleT { .. } => match t.effective_alternative() {
            curvebook_doc::analysis::AlternativeHypothesis::TwoSided => "two-sided",
            curvebook_doc::analysis::AlternativeHypothesis::Greater => "one-sided Greater (mean > hypothetical)",
            curvebook_doc::analysis::AlternativeHypothesis::Less => "one-sided Less (mean < hypothetical)",
        },
        TwoGroupMethod::OneSampleWilcoxon { .. } => match t.effective_alternative() {
            curvebook_doc::analysis::AlternativeHypothesis::TwoSided => "two-sided",
            curvebook_doc::analysis::AlternativeHypothesis::Greater => "one-sided Greater (median > hypothetical)",
            curvebook_doc::analysis::AlternativeHypothesis::Less => "one-sided Less (median < hypothetical)",
        },
        TwoGroupMethod::KolmogorovSmirnov | TwoGroupMethod::ShiftFunction => "two-sided",
        TwoGroupMethod::UnpairedT
        | TwoGroupMethod::WelchT
        | TwoGroupMethod::PairedT
        | TwoGroupMethod::RatioPairedT
        | TwoGroupMethod::LognormalUnpairedT
        | TwoGroupMethod::LognormalWelchT
        | TwoGroupMethod::YuenT
        | TwoGroupMethod::PairedYuenT
        | TwoGroupMethod::MannWhitneyU
        | TwoGroupMethod::WilcoxonSignedRank
        | TwoGroupMethod::PairedSignTest => match t.effective_alternative() {
            curvebook_doc::analysis::AlternativeHypothesis::TwoSided => "two-sided",
            curvebook_doc::analysis::AlternativeHypothesis::Greater => "one-sided Greater (A > B)",
            curvebook_doc::analysis::AlternativeHypothesis::Less => "one-sided Less (A < B)",
        },
    };
    let m = match t.method {
        TwoGroupMethod::UnpairedT => "Unpaired Student t-test",
        TwoGroupMethod::WelchT => "Welch's unpaired t-test",
        TwoGroupMethod::PairedT => "Paired Student t-test",
        TwoGroupMethod::RatioPairedT => "Ratio paired t-test",
        TwoGroupMethod::LognormalUnpairedT => "Lognormal unpaired t-test",
        TwoGroupMethod::MannWhitneyU => "Mann-Whitney U rank test",
        TwoGroupMethod::BrunnerMunzel => {
            if t.permutation_p {
                "Brunner-Munzel rank test (permutation)"
            } else {
                "Brunner-Munzel rank test"
            }
        }
        TwoGroupMethod::WilcoxonSignedRank => "Wilcoxon signed-rank test",
        TwoGroupMethod::KolmogorovSmirnov => "Kolmogorov-Smirnov test",
        TwoGroupMethod::OneSampleT { .. } => "One-sample t-test",
        TwoGroupMethod::OneSampleWilcoxon { .. } => "One-sample Wilcoxon test",
        TwoGroupMethod::PairedSignTest => "Paired binomial sign test",
        TwoGroupMethod::OneSampleRatioT { .. } => "One-sample ratio t-test",
        TwoGroupMethod::LognormalWelchT => "Lognormal Welch t-test",
        TwoGroupMethod::ShiftFunction => "Doksum shift function (deciles)",
        TwoGroupMethod::YuenT => "Yuen's trimmed-mean t-test",
        TwoGroupMethod::PairedYuenT => "Paired Yuen trimmed-mean t-test",
    };
    let tost_suffix = if t.equivalence.is_some() && curvebook_stats::two_group::two_group_method_supports_tost(t.method) { " + TOST" } else { "" };
    let boot = match t.bootstrap_ci {
        Some(b) if curvebook_stats::two_group::two_group_method_supports_bootstrap_ci(t.method) && !is_pre_summarized => match b.method {
            curvebook_doc::BootstrapCiMethod::Bca => format!(" + Bootstrap BCa (B={})", b.resamples),
            curvebook_doc::BootstrapCiMethod::Percentile => format!(" + Bootstrap Percentile (B={})", b.resamples),
        },
        _ => String::new(),
    };
    let bf_suffix = match t.bayes_factor {
        Some(bf) if curvebook_stats::two_group::two_group_method_supports_jzs_bayes_factor(t.method) => {
            format!(", JZS BF r={:.3}", bf.prior_scale_r)
        }
        _ => String::new(),
    };
    (String::from("Parameters: Two-Group / One-Sample Test"), format!("{m}{tost_suffix} ({tail}, α={alpha:.3}{bf_suffix}){boot}"))
}

fn resolve_linear_regression_banner(lin: &curvebook_doc::LinearRegressionSpec) -> (String, String) {
    let summary = if lin.deming_model_ii {
        match lin.deming_error {
            curvebook_doc::DemingErrorSpec::EqualError => String::from("Deming Model II orthogonal regression (λ = 1)"),
            curvebook_doc::DemingErrorSpec::StandardDeviations { sd_x, sd_y } => {
                format!("Deming Model II regression (SD_X={sd_x}, SD_Y={sd_y})")
            }
            curvebook_doc::DemingErrorSpec::VarianceRatio { lambda } => format!("Deming Model II regression (λ = {lambda})"),
        }
    } else {
        let constraint = match lin.effective_fixed_point() {
            Some((0.0, 0.0)) => String::from(" (through origin)"),
            Some((x0, y0)) => format!(" (fixed ({x0}, {y0}))"),
            None => String::new(),
        };
        let sa = if lin.standard_addition { ", standard addition" } else { "" };
        format!("Ordinary Least Squares (Model I){constraint}{sa}")
    };
    (String::from("Parameters: Simple Linear / Deming Regression"), summary)
}

fn resolve_row_t_banner(m: &curvebook_doc::MultipleRowTestsSpec) -> (String, String) {
    let test = match m.lognormal_mode {
        curvebook_doc::LognormalRowTestMode::RatioPaired => "Ratio paired t",
        curvebook_doc::LognormalRowTestMode::Lognormal => {
            if m.paired {
                "Ratio paired t"
            } else if m.assume_equal_sd {
                "Lognormal Student t"
            } else {
                "Lognormal Welch t"
            }
        }
        curvebook_doc::LognormalRowTestMode::None => {
            if m.nonparametric {
                "Nonparametric rank"
            } else if m.paired {
                "Paired t"
            } else if m.assume_equal_sd {
                "Student t"
            } else {
                "Welch t"
            }
        }
    };
    (String::from("Parameters: Multiple Row t-Tests"), format!("{test} row tests + {}", multiplicity_short_label(m.multiplicity.method)))
}

fn resolve_descriptive_banner(d: &curvebook_doc::DescriptiveSpec, is_pre_summarized: bool) -> (String, String) {
    let title = if d.normality_only {
        String::from("Parameters: Normality & Lognormality Tests")
    } else {
        String::from("Parameters: Descriptive Statistics")
    };
    let qq = if d.emit_qq_tabs || d.normality_only { " + Normal & Lognormal Q-Q" } else { "" };
    let boot = if d.normality_only || is_pre_summarized {
        String::new()
    } else {
        match d.bootstrap_ci {
            Some(b) => match b.method {
                curvebook_doc::BootstrapCiMethod::Bca => format!(" + Bootstrap BCa (B={})", b.resamples),
                curvebook_doc::BootstrapCiMethod::Percentile => format!(" + Bootstrap Percentile (B={})", b.resamples),
            },
            None => String::new(),
        }
    };
    let agg_label = match d.aggregation {
        curvebook_doc::SubcolumnAggregation::RowMeans => "Row Means",
        curvebook_doc::SubcolumnAggregation::PerSubcolumn => "Per Subcolumn",
        curvebook_doc::SubcolumnAggregation::PooledGrandSample => "Pooled Grand Sample",
    };
    let summary = if d.normality_only {
        format!("{agg_label} | Normality & lognormality battery{qq}")
    } else if d.run_normality_battery {
        format!("{agg_label} + Normality battery{qq}{boot}")
    } else {
        format!("{agg_label}{qq}{boot}")
    };
    (title, summary)
}

/// Resolve the live dynamic header title and test banner for any `AnalysisSpec`.
#[must_use]
pub fn resolve_stat_params_banner(app: &UiApp, spec: &curvebook_doc::AnalysisSpec) -> (String, String) {
    resolve_stat_params_banner_inner(app, spec, None)
}

fn resolve_stat_params_banner_inner(
    app: &UiApp,
    spec: &curvebook_doc::AnalysisSpec,
    predicate_cache: Option<&mut super::StatsModalPredicateCache>,
) -> (String, String) {
    let conf = spec.confidence_level.percent();
    let alpha = (1.0 - conf / 100.0).max(0.0001);
    let is_pre_summarized = spec
        .source_sheet_id
        .as_ref()
        .and_then(|src| resolve_source_data_sheet(app.document(), src))
        .is_some_and(|ds| ds.archetype.primary_subcolumn_mode().is_some_and(curvebook_doc::SubcolumnMode::is_pre_summarized));
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(t) => resolve_two_group_banner(t, alpha, is_pre_summarized),
        AnalysisKind::FactorialAnova(f) => resolve_factorial_anova_banner(app, f, predicate_cache),
        AnalysisKind::NestedComparison(n) => (
            String::from("Parameters: Nested Comparison"),
            format!("{} ({})", if n.two_group_t_test { "Nested t-test" } else { "Nested 1-way ANOVA" }, df_method_label(n.df_method)),
        ),
        AnalysisKind::MultipleRowTTests(m) => resolve_row_t_banner(m),
        AnalysisKind::Contingency(c) => (
            String::from("Parameters: Contingency / Categorical"),
            format!("{}{}", contingency_method_label(c.method), if c.compute_odds_and_risk_ratios { " + OR/RR" } else { "" }),
        ),
        AnalysisKind::RocCurve(r) => {
            let ci = match r.ci_method {
                curvebook_doc::RocCiMethod::DeLong => "DeLong (1988)",
                curvebook_doc::RocCiMethod::HanleyMcNeil => "Hanley-McNeil",
                curvebook_doc::RocCiMethod::Newcombe => "Newcombe (2006) score",
            };
            (String::from("Parameters: ROC Curve Analysis"), format!("AUC + {ci} CI ({conf:.0}%)"))
        }
        AnalysisKind::Survival(surv) => resolve_survival_banner(surv),
        AnalysisKind::GeneralizedLinearModel(glm) => {
            let locale = normalize_locale(&app.locale);
            let fam = match glm.family {
                GlmFamily::Linear => "Gaussian Linear GLM (Identity)",
                GlmFamily::Logistic => "Binomial Logistic GLM (Logit)",
                GlmFamily::Poisson => "Poisson Count GLM (Log)",
                GlmFamily::NegativeBinomial => tr(locale, "stat_params.glm.summary.negbin"),
            };
            (String::from("Parameters: Generalized Linear Model"), format!("{fam}, {} predictors", glm.predictor_columns.len()))
        }
        AnalysisKind::Multivariate(mv) => resolve_multivariate_banner(mv, alpha),
        AnalysisKind::DescriptiveStats(d) => resolve_descriptive_banner(d, is_pre_summarized),
        AnalysisKind::OutlierDetection(o) => {
            let desc = match o {
                OutlierSpec::Rout { fdr_q_percent } => format!("ROUT (Q = {fdr_q_percent:.2}%)"),
                OutlierSpec::Grubbs { alpha, iterative } => format!("Grubbs (α={alpha:.3}{})", if *iterative { ", iterative" } else { "" }),
            };
            (String::from("Parameters: Identify Outliers"), desc)
        }
        AnalysisKind::BlandAltman(ba) => (
            String::from("Parameters: Bland-Altman Method Comparison"),
            format!("{} ({conf:.0}% LoA)", if ba.percent_difference { "% Difference vs Average" } else { "Difference (A-B) vs Average" }),
        ),
        AnalysisKind::PValueStack(ps) => {
            (String::from("Parameters: Analyze Stack of P Values"), format!("{} (threshold {:.3})", ps.method.label(), ps.threshold))
        }
        AnalysisKind::LinearRegression(lin) => resolve_linear_regression_banner(lin),
        AnalysisKind::PassingBablok(_) => {
            (String::from("Parameters: Passing-Bablok Regression"), format!("Nonparametric median-slope + Cusum ({conf:.0}% CI)"))
        }
        AnalysisKind::SimpleLogisticRegression(sl) => {
            let rc = if sl.emit_row_classification { ", row classification" } else { "" };
            (
                String::from("Parameters: Simple Logistic Regression"),
                format!("Binary XY logit IRLS + profile CIs (cutoff={:.2}, {conf:.0}% CI{rc})", sl.classification_cutoff),
            )
        }
        AnalysisKind::FitSplineLowess(sp) => {
            (String::from("Parameters: Fit Spline / LOWESS Curve"), format!("{} ({} vertices)", sp.method.label(), sp.segment_count))
        }
        AnalysisKind::AreaUnderCurve(auc) => {
            let base = match auc.baseline {
                curvebook_doc::AucBaseline::Fixed { value } => format!("Baseline = {value}"),
                curvebook_doc::AucBaseline::FirstPoint => String::from("Baseline = First Point"),
            };
            let window = match (auc.x_min, auc.x_max) {
                (Some(lo), Some(hi)) => format!("X in [{lo}, {hi}]"),
                (Some(lo), None) => format!("X >= {lo}"),
                (None, Some(hi)) => format!("X <= {hi}"),
                (None, None) => String::from("Full X range"),
            };
            let se = if auc.independent_time_points { ", Bailer SE (indep.)" } else { "" };
            (String::from("Parameters: Area Under the Curve (AUC)"), format!("{base}, {window}{se}"))
        }
        AnalysisKind::LeveneTest(lt) => {
            (String::from("Parameters: Levene / Brown-Forsythe Variance Test"), format!("{} (α={alpha:.3})", lt.center.method_label()))
        }
        AnalysisKind::FrequencyDistribution(fd) => {
            let rule = match fd.binning_rule {
                curvebook_doc::FrequencyBinningRule::AutoFreedmanDiaconis => String::from("Freedman-Diaconis"),
                curvebook_doc::FrequencyBinningRule::AutoScott => String::from("Scott"),
                curvebook_doc::FrequencyBinningRule::AutoSturges => String::from("Sturges"),
                curvebook_doc::FrequencyBinningRule::ExplicitWidth { width } => format!("Width = {width}"),
            };
            let gauss = if fd.overlay_gaussian { ", Gaussian overlay" } else { "" };
            (String::from("Parameters: Frequency Distribution"), format!("{rule}, {}{gauss}", fd.output_mode.label()))
        }
        AnalysisKind::Ancova(anc) => {
            let ss = match anc.ss_type {
                SumOfSquaresType::TypeI => "Type I SS",
                SumOfSquaresType::TypeIII => "Type III SS",
            };
            let slopes = if anc.test_homogeneity_of_slopes { " + slope homogeneity check" } else { "" };
            (
                String::from("Parameters: Analysis of Covariance (ANCOVA)"),
                format!("{} covariate(s), {ss}{slopes} (α={alpha:.3})", anc.covariate_columns.len().max(1)),
            )
        }
        AnalysisKind::RowStatistics(rs) => {
            let desc = match rs.summary {
                RowSummaryKind::MeanSd => String::from("Mean & SD"),
                RowSummaryKind::MeanSem => String::from("Mean & SEM"),
                RowSummaryKind::MeanCv => String::from("Mean & %CV"),
                RowSummaryKind::MeanCi => format!("Mean & {conf:.0}% CI"),
                RowSummaryKind::MeanMinMax => String::from("Mean with Min & Max"),
                RowSummaryKind::Total => String::from("Row totals (Sum)"),
                RowSummaryKind::MedianQuartiles => String::from("Median & Quartiles (IQR)"),
                RowSummaryKind::MedianMinMax => String::from("Median with Min & Max"),
                RowSummaryKind::MedianPercentiles => {
                    let up = rs.upper_percentile.unwrap_or(90.0);
                    let lo = (100.0 - up).max(0.0);
                    format!("Median & {lo:.0}%–{up:.0}% percentiles")
                }
                RowSummaryKind::GeometricMeanSd => String::from("Geometric Mean & GeoSD"),
                RowSummaryKind::GeometricMeanCi => format!("Geometric Mean & {conf:.0}% CI"),
            };
            (String::from("Parameters: Row Statistics"), desc)
        }
        AnalysisKind::FractionOfTotal(fot) => {
            let denom = match fot.denominator {
                FractionDenominator::ColumnTotal => "Column totals",
                FractionDenominator::RowTotal => "Row totals",
                FractionDenominator::GrandTotal => "Grand total",
                FractionDenominator::AllThree => "Column, row & grand totals",
            };
            let scale = if fot.output_percent { "%" } else { "fraction" };
            let ci = match fot.ci_method {
                ProportionCiMethod::None => "",
                ProportionCiMethod::Wilson => ", Wilson CI",
                ProportionCiMethod::ClopperPearson => ", Clopper-Pearson CI",
            };
            (String::from("Parameters: Fraction of Total"), format!("{denom} ({scale}{ci})"))
        }
        AnalysisKind::CurveCalculus(cc) => {
            let desc = match cc.operation {
                curvebook_doc::CurveCalculusOp::FirstDerivative => String::from("First derivative (dY/dX)"),
                curvebook_doc::CurveCalculusOp::SecondDerivative => String::from("Second derivative (d²Y/dX²)"),
                curvebook_doc::CurveCalculusOp::CumulativeIntegral { baseline } => {
                    format!("Cumulative integral (baseline = {baseline})")
                }
                curvebook_doc::CurveCalculusOp::SmoothSavitzkyGolay { window, order } => {
                    format!("Savitzky-Golay smoothing (window = {window}, order = {order})")
                }
                curvebook_doc::CurveCalculusOp::SmoothMovingAverage { window } => {
                    format!("Moving average smoothing (window = {window})")
                }
                curvebook_doc::CurveCalculusOp::SmoothLowess { span, robustness_iters } => {
                    format!("LOWESS smoothing (span = {span:.2}, iters = {robustness_iters})")
                }
            };
            (String::from("Parameters: Smooth, Differentiate, or Integrate"), desc)
        }
        AnalysisKind::Manova(ms) => {
            let resp_desc = if ms.response_columns.is_empty() {
                String::from("all continuous responses")
            } else {
                format!("{} selected responses", ms.response_columns.len())
            };
            (String::from("Parameters: One-Way MANOVA"), format!("Pillai / Wilks / Hotelling-Lawley / Roy ({resp_desc}, α={alpha:.3})"))
        }
        AnalysisKind::CompetingRisks(cr) => {
            let ci_lbl = if cr.log_log_ci { "log-log CI" } else { "linear CI" };
            (
                String::from("Parameters: Competing-Risks Cumulative Incidence"),
                format!("Aalen-Johansen CIF + Gray's test (rho={:.1}, {ci_lbl}, {conf:.0}% CI)", cr.gray_rho),
            )
        }
        AnalysisKind::CochranMantelHaenszel(cmh) => {
            let cc_lbl = if cmh.continuity_correction { "continuity-corrected" } else { "uncorrected" };
            (
                String::from("Parameters: Cochran-Mantel-Haenszel (2x2xK)"),
                format!("Stratified CMH ({cc_lbl}), common OR ({conf:.0}% RBG CI) & Breslow-Day/Tarone"),
            )
        }
        _ => (String::from("Parameters: Analysis"), format!("{} (α={alpha:.3})", spec.effective_title())),
    }
}

/// Render general Statistical / GLM / Cox / PCA / PCR / Clustering / Survival parameter modals.
pub fn render_stat_params_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        state.open_session_sheet_id = None;
        state.numeric_field_errors.clear();
        return ModalCaptureReport::default();
    };
    let doc = app.document();
    let Some(spec) = app.canvas_dialogs.edit_params.draft.as_ref().or_else(|| doc.result_sheet(result_sheet_id).map(|rs| &rs.analysis)) else {
        state.open_session_sheet_id = None;
        state.numeric_field_errors.clear();
        return ModalCaptureReport::default();
    };

    // Single source of truth (`AUD-10-55`): delegate One-Way ANOVA directly to `stat_anova_modal`
    // rather than duplicating ANOVA controls inside `render_stat_options_tab`.
    if matches!(spec.kind, AnalysisKind::OneWayAnova(_)) {
        state.anova.active_tab = crate::egui_shell::stat_anova_modal::AnovaModalTab::from_slug(&state.active_tab).unwrap_or_default();
        state.anova.open_session_sheet_id = state.open_session_sheet_id.clone();
        state.anova.show_method_reference = state.show_method_reference;
        let rep = crate::egui_shell::stat_anova_modal::render_one_way_anova_modal(ctx, app, &mut state.anova, tokens, meta, intents);
        state.active_tab = state.anova.active_tab.slug().to_owned();
        state.open_session_sheet_id = state.anova.open_session_sheet_id.clone();
        state.show_method_reference = state.anova.show_method_reference;
        state.last_resolved_banner.clone_from(&rep.resolved_test_banner);
        return rep;
    }

    let locale = normalize_locale(&app.locale);
    let (header_title, banner) = resolve_stat_params_banner_inner(app, spec, Some(&mut state.predicate_cache));
    state.last_resolved_banner.clone_from(&banner);
    let tabs = tabs_for_spec(app, spec, locale);
    let ep = &app.canvas_dialogs.edit_params;
    let first_enabled_tab = tabs.iter().find(|t| evaluate_edit_params_tab(ep, t.slug).enabled).map_or(tabs[0].slug, |t| t.slug);
    let spec_key = super::saved_default_kind_key(&spec.kind);

    // Sync active tab and transient input drafts cleanly when opening or switching sheets
    if state.open_session_sheet_id.as_deref() != Some(result_sheet_id.as_str()) {
        state.open_session_sheet_id = Some(result_sheet_id.as_str().to_owned());
        state.open_generation = state.open_generation.wrapping_add(1);
        state.numeric_field_errors.clear();
        let initial_tab =
            tabs.iter().find(|t| t.slug == ep.active_tab && evaluate_edit_params_tab(ep, t.slug).enabled).map_or(first_enabled_tab, |t| t.slug);
        state.active_tab = initial_tab.to_owned();
        state.show_method_reference = false;
        state.desc_prev_normality_flags = None;
        let is_create_session = doc.result_sheet(result_sheet_id).is_none();
        let mut effective_spec = spec.clone();
        if is_create_session && let Some(saved) = state.saved_defaults.iter().find(|d| super::saved_default_kind_key(&d.kind) == spec_key) {
            let applied = super::apply_saved_default_to_create_spec(doc, spec, saved);
            if applied != *spec {
                intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(applied.clone()) });
            }
            effective_spec = applied;
        }
        if let AnalysisKind::LinearRegression(lin) = &effective_spec.kind {
            let (lo, hi) = lin.x_range_filter.unwrap_or_default();
            state.lin_x_min_draft = lo.map_or_else(String::new, |v| format!("{v}"));
            state.lin_x_max_draft = hi.map_or_else(String::new, |v| format!("{v}"));
            state.lin_plot_min_draft = lin.plot_x_min.map_or_else(String::new, |v| format!("{v}"));
            state.lin_plot_max_draft = lin.plot_x_max.map_or_else(String::new, |v| format!("{v}"));
            state.lin_segments_draft = lin.plot_segments.map_or_else(String::new, |v| format!("{v}"));
        } else {
            state.lin_x_min_draft.clear();
            state.lin_x_max_draft.clear();
            state.lin_plot_min_draft.clear();
            state.lin_plot_max_draft.clear();
            state.lin_segments_draft.clear();
        }
        state.custom_title_draft = effective_spec.custom_title.as_deref().unwrap_or("").to_owned();
    } else {
        if !tabs.iter().any(|t| t.slug == state.active_tab) || !evaluate_edit_params_tab(ep, &state.active_tab).enabled {
            state.active_tab = first_enabled_tab.to_owned();
        }
        let spec_title = spec.custom_title.as_deref().unwrap_or("");
        if !ctx.egui_wants_keyboard_input() && state.custom_title_draft != spec_title {
            state.custom_title_draft = spec_title.to_owned();
        }
    }

    let is_create_mode = ep.pending_create || doc.result_sheet(result_sheet_id).is_none();
    let base_ok_en = evaluate_dialog_button_for_app(app, "ok").unwrap_or_else(ControlEnablement::enabled);
    let base_apply_en = evaluate_dialog_button_for_app(app, "apply").unwrap_or_else(|| base_ok_en.clone());
    let wants_kb_before = ctx.egui_wants_keyboard_input();

    let compact_footer = (ctx.content_rect().width() - 48.0).min(756.0) < 640.0;

    let mut report = show_analysis_modal(
        AnalysisModalHost { ctx, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.edit_analysis_parameters", &header_title, 780.0, 680.0)
            .with_banner(Some(&banner), "edit.resolved_test_banner")
            .with_footer_reserve(if compact_footer { 78.0 } else { 42.0 }),
        |ui, state, meta, intents| {
            ui.add_space(tokens.metrics.space_xs);
            let tab_data: Vec<(String, &str, ControlEnablement)> =
                tabs.iter().map(|tab| (format!("edit.tab.{}", tab.slug), tab.label, evaluate_edit_params_tab(ep, tab.slug))).collect();
            let tab_specs: Vec<crate::egui_shell::ui_kit::ModalUnderlineTabSpec<'_>> = tab_data
                .iter()
                .map(|(wid, label, en)| crate::egui_shell::ui_kit::ModalUnderlineTabSpec {
                    widget_id: wid.as_str(),
                    label,
                    tooltip: None,
                    enabled: en.enabled,
                    disabled_reason: en.disabled_reason.as_deref(),
                })
                .collect();
            let current_idx = tabs.iter().position(|t| t.slug == state.active_tab).unwrap_or(0);
            if let Some(next_idx) =
                crate::egui_shell::ui_kit::modal_underline_tab_bar(ui, tokens, meta, &tab_specs, current_idx, crate::inspect::ZLayer::ModalDialog)
                && let Some(tab) = tabs.get(next_idx)
            {
                state.active_tab = tab.slug.to_owned();
                intents.push(UiIntent::SetEditParamsActiveTab { tab: tab.slug.into() });
            }
            let mut form = FormCtx::modal(ui, tokens, meta);
            if let Some(formula) = build_live_symbolic_formula(spec, doc) {
                form.ui.add_space(4.0);
                render_formula_bar(form.ui, form.tokens, form.meta, "edit.formula_bar", "Model Formula", &formula);
            }
            form.ui.add_space(4.0);
            let before_custom = state.custom_title_draft.clone();
            form.modal_textbox_row(
                intents,
                crate::egui_shell::form_ctx::ModalTextboxSpec {
                    widget_id: "edit.custom_title",
                    label: "Custom Title",
                    hint: "Optional custom result title",
                    width: 220.0,
                },
                &mut state.custom_title_draft,
            );
            if state.custom_title_draft != before_custom {
                intents.push(UiIntent::StatParams(StatParamsIntent::SetCustomTitle { title: state.custom_title_draft.clone() }));
            }
        },
        |ui, state, _w, _h, meta, intents| {
            if state.show_method_reference {
                egui::Frame::NONE
                    .fill(tokens.panel_bg)
                    .stroke(Stroke::new(1.0, tokens.border))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Vec2::new(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("Method Reference & Citations")
                                .font(crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens))
                                .strong()
                                .color(tokens.text_strong),
                        );
                        ui.label(egui::RichText::new(method_reference_text(spec)).small().color(tokens.text_primary));
                    });
                ui.add_space(6.0);
            }
            let tab_slug = state.active_tab.clone();
            render_stat_params_tab_body(ui, state, StatTabBodyCtx { app, ep, spec, tab_slug: &tab_slug }, tokens, meta, intents);
        },
        |ui, state, meta, intents| {
            let first_num_err = state.numeric_field_errors.values().next().cloned();
            let ok_en = if !base_ok_en.enabled {
                base_ok_en.clone()
            } else if let Some(err) = first_num_err.clone() {
                ControlEnablement::disabled(err)
            } else {
                ControlEnablement::enabled()
            };
            let apply_en = if !base_apply_en.enabled {
                base_apply_en.clone()
            } else if let Some(err) = first_num_err {
                ControlEnablement::disabled(err)
            } else {
                ControlEnablement::enabled()
            };
            let footer_spec = crate::egui_shell::ui_kit::AnalysisParamFooterSpec {
                locale,
                is_create_mode,
                show_method_reference: true,
                method_reference_open: state.show_method_reference,
                ok_enablement: ok_en,
                apply_enablement: apply_en,
            };
            dispatch_analysis_param_footer(ui, tokens, meta, &footer_spec, Some(&mut state.show_method_reference), intents);
        },
    );

    // Keyboard navigation: Ctrl+Tab/Ctrl+PageDown/Up between enabled tabs, Escape/Enter
    let enter_ok_enabled = base_ok_en.enabled && state.numeric_field_errors.is_empty();
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        if state.show_method_reference {
            state.show_method_reference = false;
        } else {
            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        }
    } else if !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && enter_ok_enabled
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
    {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    } else if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::Tab)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::PageDown)
    {
        step_stat_tab(ep, &tabs, state, 1, intents);
    } else if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL | Modifiers::SHIFT, Key::Tab)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::PageUp)
    {
        step_stat_tab(ep, &tabs, state, -1, intents);
    }

    report.resolved_test_banner = banner;
    report
}

fn step_stat_tab(
    ep: &EditAnalysisParametersState,
    tabs: &[StatTabDef],
    state: &mut StatsModalsEguiState,
    dir: isize,
    intents: &mut PendingUiIntents,
) {
    let len = tabs.len() as isize;
    if len == 0 {
        return;
    }
    let cur = tabs.iter().position(|t| t.slug == state.active_tab).unwrap_or(0) as isize;
    for offset in 1..=len {
        let idx = (cur + dir * offset).rem_euclid(len) as usize;
        let cand = tabs[idx].slug;
        if crate::modal_predicates::evaluate_edit_params_tab(ep, cand).enabled {
            state.active_tab = cand.to_owned();
            intents.push(UiIntent::SetEditParamsActiveTab { tab: cand.into() });
            return;
        }
    }
}

struct StatTabBodyCtx<'a> {
    app: &'a UiApp,
    ep: &'a EditAnalysisParametersState,
    spec: &'a curvebook_doc::AnalysisSpec,
    tab_slug: &'a str,
}

fn render_stat_params_tab_body(
    ui: &mut Ui,
    state: &mut StatsModalsEguiState,
    tab_ctx: StatTabBodyCtx<'_>,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let StatTabBodyCtx { app, ep, spec, tab_slug } = tab_ctx;
    let doc = app.document();
    match tab_slug {
        "data" => render_stat_mv_data_tab(ui, doc, spec, tokens, meta, intents),
        "range" => render_linear_range_tab(ui, state, spec, tokens, meta, intents),
        "repeated_measures" => {
            let mut rcx = crate::egui_shell::ShellRenderCtx::new(app, tokens, meta, intents, crate::inspect::ZLayer::ModalDialog);
            render_stat_rm_tab(ui, &mut rcx, ep, spec, state);
        }
        "multiple_comparisons" => {
            let mut rcx = crate::egui_shell::ShellRenderCtx::new(app, tokens, meta, intents, crate::inspect::ZLayer::ModalDialog);
            render_stat_multiplicity_tab(ui, &mut rcx, ep, spec, state);
        }
        "options" => render_stat_options_tab(ui, spec, tokens, meta, intents),
        "diagnostics" => render_stat_diagnostics_tab(ui, app, spec, tokens, meta, intents),
        _ => {
            let mut rcx = crate::egui_shell::ShellRenderCtx::new(app, tokens, meta, intents, crate::inspect::ZLayer::ModalDialog);
            render_stat_design_tab(ui, &mut rcx, state, ep, spec);
        }
    }
}

fn render_linear_range_tab(
    ui: &mut Ui,
    state: &mut StatsModalsEguiState,
    spec: &curvebook_doc::AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !matches!(spec.kind, AnalysisKind::LinearRegression(_)) {
        return;
    }
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Fit X Range Filter & Curve Plot Window",
        "Restrict the X range included in fitting or override the X span used to plot the fitted curve.",
    );
    form.modal_textbox_row(
        intents,
        crate::egui_shell::form_ctx::ModalTextboxSpec {
            widget_id: "fit.lr.range.input.x_min",
            label: "Restrict fit X >= (optional)",
            hint: "auto min",
            width: 110.0,
        },
        &mut state.lin_x_min_draft,
    );
    form.modal_textbox_row(
        intents,
        crate::egui_shell::form_ctx::ModalTextboxSpec {
            widget_id: "fit.lr.range.input.x_max",
            label: "Restrict fit X <= (optional)",
            hint: "auto max",
            width: 110.0,
        },
        &mut state.lin_x_max_draft,
    );
    form.ui.add_space(4.0);
    form.modal_textbox_row(
        intents,
        crate::egui_shell::form_ctx::ModalTextboxSpec {
            widget_id: "fit.lr.range.input.plot_min",
            label: "Plot curve start X (optional)",
            hint: "data min",
            width: 110.0,
        },
        &mut state.lin_plot_min_draft,
    );
    form.modal_textbox_row(
        intents,
        crate::egui_shell::form_ctx::ModalTextboxSpec {
            widget_id: "fit.lr.range.input.plot_max",
            label: "Plot curve end X (optional)",
            hint: "data max",
            width: 110.0,
        },
        &mut state.lin_plot_max_draft,
    );
    form.modal_textbox_row(
        intents,
        crate::egui_shell::form_ctx::ModalTextboxSpec {
            widget_id: "fit.lr.range.input.segments",
            label: "Curve segments (blank = auto)",
            hint: "auto",
            width: 110.0,
        },
        &mut state.lin_segments_draft,
    );
}

fn render_stat_design_tab(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    ep: &EditAnalysisParametersState,
    spec: &curvebook_doc::AnalysisSpec,
) {
    let doc = rcx.app.document();
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(_) => render_two_group_design(ui, rcx, state, ep, spec),
        AnalysisKind::FactorialAnova(_) => {
            render_factorial_anova_design(ui, rcx, ep, spec, state);
        }
        AnalysisKind::GeneralizedLinearModel(glm) => {
            let (mut form, intents) = rcx.split_form(ui);
            form.section_title_with_tooltip(
                "Exponential Family & Link Function",
                "Choose the response distribution (Gaussian, Binomial, Poisson, Negative Binomial) and its link function.",
            );
            if let Some(fam) = form.radio_grid(
                [
                    RadioItem::new("edit.glm.linear", "Gaussian (Identity link: Y = Xβ)", GlmFamily::Linear),
                    RadioItem::new("edit.glm.logistic", "Binomial Logistic (Logit link: odds ratios)", GlmFamily::Logistic),
                    RadioItem::new("edit.glm.poisson", "Poisson Count (Log link: rate ratios)", GlmFamily::Poisson),
                    RadioItem::new("edit.glm.negbin", tr(form.tokens.locale, "stat_params.glm.family.negbin"), GlmFamily::NegativeBinomial),
                ],
                |&f| glm.family == f,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::GeneralizedLinearModel(g) = kind {
                        g.family = fam;
                    }
                });
            }
            if form.modal_checkbox("edit.glm.compute_vif", "Compute Variance Inflation Factors (VIF)", glm.compute_vif, &ControlEnablement::enabled())
            {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::GeneralizedLinearModel(g) = kind {
                        g.compute_vif = !glm.compute_vif;
                    }
                });
            }
        }
        AnalysisKind::Survival(surv) => render_survival_design(ui, rcx, state, spec, surv),
        AnalysisKind::Contingency(c) => render_contingency_design(ui, ContingencyDesignCtx { doc, ep, spec, c }, rcx.tokens, rcx.meta, rcx.intents),
        AnalysisKind::Multivariate(mv) => {
            render_multivariate_design_controls(ui, MultivariateDesignCtx { doc, ep, spec, mv }, rcx.tokens, rcx.meta, rcx.intents);
        }
        _ => render_misc_stats_design(ui, rcx, state, spec),
    }
}

fn render_stat_rm_tab(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    ep: &EditAnalysisParametersState,
    spec: &curvebook_doc::AnalysisSpec,
    state: &mut StatsModalsEguiState,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let reml_active = state.predicate_cache.is_reml_mixed_effects_active(app.mutation_seq(), ep, app.document());
    let mut form = FormCtx::modal(ui, tokens, meta);
    match &spec.kind {
        AnalysisKind::FactorialAnova(f) => {
            let rm_active = f.repeated_measures != RepeatedMeasuresDesign::None;
            let fac_reml_ctrl_en = r1_sphericity_or_reml_control(rm_active);
            let sph_en = r1b_sphericity_correction(rm_active, reml_active);
            form.section_title_with_tooltip(
                "Repeated-Measures Matching Axis",
                "Specify whether repeated measurements on the same subject are arranged across rows or columns.",
            );
            if let Some(rm) = form.radio_grid(
                [
                    RadioItem::new("edit.fac.rm.none", "No matching (independent cells)", RepeatedMeasuresDesign::None),
                    RadioItem::new("edit.fac.rm.row", "Matched along Row Factor", RepeatedMeasuresDesign::RowFactorMatched),
                    RadioItem::new("edit.fac.rm.col", "Matched along Column Factor", RepeatedMeasuresDesign::ColumnFactorMatched),
                    RadioItem::new("edit.fac.rm.both", "Repeated measures in both factors", RepeatedMeasuresDesign::BothFactorsMatched),
                ],
                |&r| f.repeated_measures == r,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::FactorialAnova(fa) = kind {
                        fa.repeated_measures = rm;
                    }
                });
            }
            form.ui.add_space(4.0);
            form.section_title_with_tooltip(
                tr(form.tokens.locale, "stat_params.fac.sphericity_title"),
                "Correct within-subject F-test degrees of freedom when variances of differences are unequal (Geisser-Greenhouse).",
            );
            if let Some(corr) = form.radio_grid(
                [
                    RadioItem::new(
                        "edit.fac.sphericity.none",
                        tr(form.tokens.locale, "stat_params.fac.sphericity.none"),
                        RmSphericityCorrection::None,
                    )
                    .with_enablement(sph_en.clone()),
                    RadioItem::new(
                        "edit.fac.sphericity.gg",
                        tr(form.tokens.locale, "stat_params.fac.sphericity.gg"),
                        RmSphericityCorrection::GreenhouseGeisser,
                    )
                    .with_enablement(sph_en.clone()),
                    RadioItem::new(
                        "edit.fac.sphericity.hf",
                        tr(form.tokens.locale, "stat_params.fac.sphericity.hf"),
                        RmSphericityCorrection::HuynhFeldt,
                    )
                    .with_enablement(sph_en),
                ],
                |&c| f.sphericity_correction == c,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::FactorialAnova(fa) = kind {
                        fa.sphericity_correction = corr;
                    }
                });
            }
            form.ui.add_space(4.0);
            let reml_chk_en = if reml_active && !f.mixed_effects_reml {
                ControlEnablement::disabled(
                    "Mixed-Effects REML is automatically required by incomplete RM blocks, unstructured, or AR(1) covariance.",
                )
            } else {
                fac_reml_ctrl_en.clone()
            };
            if form.modal_checkbox(
                "edit.rm.mixed_effects_reml",
                "Fit Mixed-Effects REML (handles missing cells)",
                f.mixed_effects_reml || reml_active,
                &reml_chk_en,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::FactorialAnova(fa) = kind {
                        fa.mixed_effects_reml = !f.mixed_effects_reml;
                    }
                });
            }
            render_df_method_picker(form.ui, spec, f.df_method, &fac_reml_ctrl_en, form.tokens, form.meta, intents);
            render_cov_structure_picker(form.ui, spec, f.residual_covariance, &fac_reml_ctrl_en, form.tokens, form.meta, intents);
        }
        AnalysisKind::TwoGroupComparison(_) => {
            let paired_en = state.predicate_cache.paired_or_matched_allowed(app.mutation_seq(), app.document(), spec.source_sheet_id.as_ref());
            form.section_title_with_tooltip(
                "Within-Subject Matching",
                "Indicate whether each row represents repeated measurements on the same subject or matched block.",
            );
            if form.modal_checkbox("edit.paired_or_matched", "Each row is a matched subject pair", ep.paired_or_matched, &paired_en) {
                intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.paired_or_matched") });
            }
        }
        _ => {}
    }
}

fn render_stat_multiplicity_tab(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    ep: &EditAnalysisParametersState,
    spec: &curvebook_doc::AnalysisSpec,
    state: &mut StatsModalsEguiState,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let reml_active = state.predicate_cache.is_reml_mixed_effects_active(app.mutation_seq(), ep, app.document());
    let cur = match &spec.kind {
        AnalysisKind::Ancova(a) => a.multiplicity.method,
        AnalysisKind::FactorialAnova(f) => f.multiplicity.method,
        AnalysisKind::NestedComparison(n) => n.multiplicity.method,
        AnalysisKind::MultipleRowTTests(m) => m.multiplicity.method,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => multiplicity.method,
        _ => MultiplicityMethod::None,
    };
    let is_row_t = matches!(spec.kind, AnalysisKind::MultipleRowTTests(_));
    let default_ctrl_col = match cur {
        MultiplicityMethod::Dunnett { control_column } => control_column,
        _ => spec.selected_data_sets.first().copied().unwrap_or(ep.control_column),
    };
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Multiplicity Adjustment / Post-Hoc Method",
        "Choose how p-values and confidence intervals are adjusted when performing multiple pairwise comparisons.",
    );
    let locale = form.tokens.locale;
    let items = [
        ("tukey", "Tukey HSD (all-pairs)", MultiplicityMethod::TukeyHsd),
        ("bonferroni", "Bonferroni (FWER)", MultiplicityMethod::Bonferroni),
        ("holm_bonferroni", tr(locale, "stat_params.post_hoc.holm_bonferroni_desc"), MultiplicityMethod::HolmBonferroni),
        ("hochberg", tr(locale, "stat_params.post_hoc.hochberg_desc"), MultiplicityMethod::Hochberg),
        ("hommel", tr(locale, "stat_params.post_hoc.hommel_desc"), MultiplicityMethod::Hommel),
        ("sidak", "Sidak (FWER)", MultiplicityMethod::Sidak),
        ("holm_sidak", "Holm-Sidak (step-down FWER)", MultiplicityMethod::HolmSidak),
        ("duncan", tr(locale, "stat_params.post_hoc.duncan_desc"), MultiplicityMethod::Duncan),
        ("scheffe", "Scheff\u{00e9} (simultaneous contrasts)", MultiplicityMethod::Scheffe),
        ("dunnett", "Dunnett (compare vs. control)", MultiplicityMethod::Dunnett { control_column: default_ctrl_col }),
        ("bh", "Benjamini-Hochberg (FDR)", MultiplicityMethod::BenjaminiHochbergFdr),
        ("bky", "Two-Stage BKY (adaptive FDR)", MultiplicityMethod::TwoStageBkyFdr),
        ("none", "None (uncorrected)", MultiplicityMethod::None),
    ]
    .into_iter()
    .map(|(slug, lbl, m)| {
        let en = if is_row_t
            && matches!(
                m,
                MultiplicityMethod::TukeyHsd | MultiplicityMethod::Duncan | MultiplicityMethod::Scheffe | MultiplicityMethod::Dunnett { .. }
            ) {
            ControlEnablement::disabled(
                "Multiple Row t-Tests support Bonferroni, Holm-Bonferroni, Hochberg, Hommel, Sidak, Holm-Sidak, BH/BKY/BY FDR, or None.",
            )
        } else {
            r1b_post_hoc_option_enabled(ep.assume_gaussian, reml_active, m)
        };
        RadioItem::new(format!("edit.post_hoc.{slug}"), lbl, m).with_enablement(en)
    });
    if let Some(method) = form.radio_grid(items, |&m| match (cur, m) {
        (MultiplicityMethod::Dunnett { .. }, MultiplicityMethod::Dunnett { .. }) => true,
        _ => cur == m,
    }) {
        let clear_pairs = !curvebook_doc::MultiplicitySpec::supports_selected_pairs(method);
        let clear_ctrl = matches!(method, MultiplicityMethod::Dunnett { .. }) || !curvebook_doc::MultiplicitySpec::supports_control_column(method);
        edit_analysis_draft(spec, intents, |kind| {
            let mult_opt = match kind {
                AnalysisKind::Ancova(a) => Some(&mut a.multiplicity),
                AnalysisKind::FactorialAnova(f) => Some(&mut f.multiplicity),
                AnalysisKind::NestedComparison(n) => Some(&mut n.multiplicity),
                AnalysisKind::MultipleRowTTests(mr) => Some(&mut mr.multiplicity),
                AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => Some(multiplicity),
                _ => None,
            };
            if let Some(mult) = mult_opt {
                mult.method = method;
                if clear_ctrl {
                    mult.control_column = None;
                }
                if clear_pairs {
                    mult.selected_pairs = None;
                }
            }
        });
    }
    if let MultiplicityMethod::Dunnett { control_column } = cur {
        let titles = column_titles_for_draft(app.document(), spec.source_sheet_id.as_ref());
        if !titles.is_empty() {
            form.ui.add_space(6.0);
            form.section_title_with_tooltip(
                "Dunnett Control Group Column",
                "Select the reference control group that every other treatment group is compared against.",
            );
            if let Some(ci) = form.segmented_row(
                titles
                    .iter()
                    .enumerate()
                    .filter(|(ci, _)| {
                        spec.selected_data_sets.is_empty()
                            || matches!(spec.kind, AnalysisKind::Ancova(_) | AnalysisKind::FactorialAnova(_))
                            || spec.selected_data_sets.contains(ci)
                    })
                    .map(|(ci, col_title)| SegmentItem::new(format!("edit.post_hoc.control_col.{ci}"), col_title.as_str(), ci, control_column == ci)),
            ) {
                let updated = MultiplicityMethod::Dunnett { control_column: ci };
                edit_analysis_draft(spec, intents, |kind| match kind {
                    AnalysisKind::Ancova(a) => a.multiplicity.method = updated,
                    AnalysisKind::FactorialAnova(f) => f.multiplicity.method = updated,
                    AnalysisKind::NestedComparison(n) => n.multiplicity.method = updated,
                    AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => multiplicity.method = updated,
                    _ => {}
                });
            }
        }
    }
}

fn render_stat_options_tab(
    ui: &mut Ui,
    spec: &curvebook_doc::AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Confidence Level & Alpha",
        "Set the significance threshold (alpha) and corresponding confidence interval coverage (1 - alpha).",
    );
    let conf_pct = spec.confidence_level.percent();
    if let Some(pct) = form.radio_grid(
        [
            RadioItem::new("edit.conf.90", "90% CI", 90.0_f64),
            RadioItem::new("edit.conf.95", "95% CI", 95.0),
            RadioItem::new("edit.conf.99", "99% CI", 99.0),
        ],
        |&p| (conf_pct - p).abs() < 0.05,
    ) && let Ok(level) = curvebook_doc::ConfidenceLevel::from_percent(pct)
    {
        intents.push(UiIntent::SetEditParamsConfidence { level });
    }

    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        "P-Value Display Precision",
        "Control how p-values are rounded and formatted in result tables (e.g., 4 decimals, APA, NEJM).",
    );
    render_pvalue_format_controls(&mut form, spec.p_value_format, spec.show_significance_stars, intents);

    if let AnalysisKind::DescriptiveStats(d) = &spec.kind {
        let locale = form.tokens.locale;
        form.ui.add_space(6.0);
        form.section_title_with_tooltip(
            tr(locale, "desc.output_precision"),
            "Choose the number of significant digits or decimal places shown in numeric result tables.",
        );
        let sig_display = d.significant_digits.map_or_else(|| String::from("Auto"), |n| n.to_string());
        form.horizontal_wrapped(|row| {
            let sig_step = row.stepper_row(StepperRowSpec::new("edit.desc.sig_figs", tr(locale, "desc.sig_figs"), &sig_display));
            if sig_step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::DescriptiveStats(ds) = kind {
                        let cur = i16::from(ds.significant_digits.unwrap_or(4));
                        let updated = (cur + i16::from(sig_step)).clamp_or_lo(1, 15) as u8;
                        ds.significant_digits = Some(updated);
                    }
                });
            }
            if d.significant_digits.is_some() && row.modal_seg_btn("edit.desc.sig_figs.auto", "Auto", false, &ControlEnablement::enabled()) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::DescriptiveStats(ds) = kind {
                        ds.significant_digits = None;
                    }
                });
            }
        });
        if form.modal_checkbox("edit.desc.save_as_default", tr(locale, "desc.save_as_default"), d.save_as_default, &ControlEnablement::enabled()) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::DescriptiveStats(ds) = kind {
                    ds.save_as_default = !d.save_as_default;
                }
            });
        }
    }
}

fn render_stat_diagnostics_tab(
    ui: &mut Ui,
    app: &UiApp,
    spec: &curvebook_doc::AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Diagnostic Plots & Residual Checks",
        "Enable residual, Q-Q, and assumption checks to inspect model fit and detect influential points.",
    );
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(t) => {
            let diag_en = r4_two_group_diagnostics(t.method);
            form.ui.label(
                egui::RichText::new("Client preview toggles: ResultSheet diagnostics tabs are generated automatically by the engine.")
                    .small()
                    .color(form.tokens.text_muted),
            );
            form.ui.add_space(4.0);
            form.check_list(
                [
                    CheckItem::new(
                        "edit.diag.qq",
                        "Quantile-Quantile (QQ) residual plot",
                        app.canvas_dialogs.edit_params.diag_qq_plot,
                        DiagToggleFlag::QqPlot,
                    )
                    .with_enablement(diag_en.clone()),
                    CheckItem::new(
                        "edit.diag.shapiro",
                        "Shapiro-Wilk normality check",
                        app.canvas_dialogs.edit_params.diag_assumption_checklist,
                        DiagToggleFlag::Checklist,
                    )
                    .with_enablement(diag_en),
                ],
                |flag| intents.push(UiIntent::StatParams(StatParamsIntent::ToggleDiag { flag })),
            );
        }
        AnalysisKind::LinearRegression(lin) => {
            let conf_band_lbl = format!("Plot {:.0}% confidence bands", spec.confidence_level.percent());
            form.check_list(
                [
                    CheckItem::new("edit.lin.conf_bands", conf_band_lbl, lin.confidence_bands, true),
                    CheckItem::new("edit.lin.pred_bands", "Plot prediction bands", lin.prediction_bands, false),
                ],
                |is_conf| {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::LinearRegression(l) = kind {
                            if is_conf {
                                l.confidence_bands = !lin.confidence_bands;
                            } else {
                                l.prediction_bands = !lin.prediction_bands;
                            }
                        }
                    });
                },
            );
        }
        _ => {
            form.ui.label(
                egui::RichText::new("Residual QQ plots, assumption checklist, and diagnostic exports are enabled automatically.")
                    .small()
                    .color(form.tokens.text_muted),
            );
        }
    }
}
