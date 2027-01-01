//! Parameterized `AnalysisSpec` schemas across transforms (`crates/transform`), biostatistics
//! (`crates/stats`), and linear/nonlinear regression (`crates/fit`), plus `PValueFormat` display
//! rules and `Change Data Analyzed` compatibility checks (`docs/implementation/data-tables-and-transforms.md` §5,
//! `docs/implementation/statistics-implementation.md` §1–§5, `docs/implementation/curve-fitting-implementation.md` §1–§4).

pub use curvebook_math::PValueFormat;

use crate::TableKind;
use crate::error::{ConfidenceLevel, DocError, validate_confidence_level, validate_title};
use crate::ids::{HookSource, SheetId};

pub mod descriptor;
mod finite;
pub mod summary_matrix;

pub use descriptor::*;
pub use summary_matrix::*;

mod assumptions;
mod biostats;
mod biostats_anova;
mod biostats_auc;
mod biostats_multivariate;
mod direction;
mod formula;
mod glm;
mod hook_parser;
mod level_numbering;
mod multiplicity;
mod power;
mod regression;
mod survival_defaults;
mod transforms;
mod validate;

pub use assumptions::*;
pub use biostats::*;
pub use biostats_anova::*;
pub use biostats_auc::*;
pub use biostats_multivariate::*;
pub use direction::*;
pub use formula::*;
pub use glm::*;
pub use hook_parser::*;
pub use level_numbering::*;
pub use multiplicity::*;
pub use power::*;
pub use regression::*;
pub use transforms::*;

use crate::{default_true, is_default};

const fn default_col_b() -> usize {
    1
}

/// Specification payload for an imported read-only result snapshot that CurveBook preserves
/// without natively recomputing.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct ImportedSnapshotSpec {
    /// Original analysis kind label reported by the source file (for example `"Nested t test"`).
    pub original_kind_label: String,
}

// ============================================================================
// Unified AnalysisKind & AnalysisSpec
// ============================================================================

/// Discriminated statistical, regression, or transformation specification.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AnalysisKind {
    /// Derived data-table transformation, normalization, baseline removal, transpose, pruning, or Monte Carlo simulation ([`TransformAnalysisSpec`]).
    Transform(TransformAnalysisSpec),
    /// Univariate column descriptive moments, percentiles, normality battery, and optional one-sample location tests ([`DescriptiveSpec`]).
    DescriptiveStats(DescriptiveSpec),
    /// Univariate Grubbs ESD or ROUT FDR outlier identification ([`OutlierSpec`]).
    OutlierDetection(OutlierSpec),
    /// Parametric or nonparametric two-group / one-sample comparison ([`TwoGroupSpec`]).
    TwoGroupComparison(TwoGroupSpec),
    /// Bland–Altman method-comparison bias and limits of agreement ([`BlandAltmanSpec`]).
    BlandAltman(BlandAltmanSpec),
    /// Row-by-row multiple two-group comparisons with FWER/FDR control ([`MultipleRowTestsSpec`]).
    MultipleRowTTests(MultipleRowTestsSpec),
    /// Passing–Bablok nonparametric errors-in-variables linear regression ([`PassingBablokSpec`]).
    PassingBablok(PassingBablokSpec),
    /// One-way ordinary, Welch/Brown–Forsythe, repeated-measures/REML, Kruskal–Wallis, or Friedman ANOVA ([`OneWayAnovaSpec`]).
    OneWayAnova(OneWayAnovaSpec),
    /// Two-way, three-way (`2 × 2 × K`), or multifactor `N`-way ANOVA / REML mixed model ([`FactorialAnovaSpec`]).
    FactorialAnova(FactorialAnovaSpec),
    /// Hierarchical nested *t*-test or nested one-way REML ANOVA ([`NestedAnalysisSpec`]).
    NestedComparison(NestedAnalysisSpec),
    /// Contingency chi-square, exact, trend, McNemar, kappa, or exact binomial analysis ([`ContingencySpec`]).
    Contingency(ContingencySpec),
    /// Kaplan–Meier survival curves or multivariable Cox proportional hazards regression ([`SurvivalAnalysisSpec`]).
    Survival(SurvivalAnalysisSpec),
    /// Receiver Operating Characteristic (ROC) curve and DeLong/Hanley–McNeil AUC analysis ([`RocSpec`]).
    RocCurve(RocSpec),
    /// Multivariable linear, logistic, or Poisson generalized linear model ([`GlmSpec`]).
    GeneralizedLinearModel(GlmSpec),
    /// Principal component analysis, correlation matrix, clustering, or Rubin multiple imputation ([`MultivariateSpec`]).
    Multivariate(MultivariateSpec),
    /// Simple OLS (Model I), ANCOVA line comparison, or Deming (Model II) linear regression ([`LinearRegressionSpec`]).
    LinearRegression(LinearRegressionSpec),
    /// Nonlinear least-squares, Poisson deviance, Cauchy robust, or ROUT curve fitting and custom DSL/ODE modeling ([`NonlinearFitSpec`]).
    NonlinearRegression(Box<NonlinearFitSpec>),
    /// Model-free XY spline (natural cubic, Akima, smoothing), LOWESS, and dense point-to-point curve fitting ([`SplineLowessSpec`]).
    FitSplineLowess(SplineLowessSpec),
    /// Standalone FWER/FDR adjustment of a column of pre-computed *P* values ([`PValueStackSpec`]).
    PValueStack(PValueStackSpec),
    /// Statistical power, sample-size, and minimum-detectable-effect solver ([`PowerAnalysisSpec`]).
    PowerAnalysis(PowerAnalysisSpec),
    /// Standalone single-predictor binary logistic regression on `XY` tables ([`SimpleLogisticSpec`]).
    SimpleLogisticRegression(SimpleLogisticSpec),
    /// Standalone Levene (mean-centered) or Brown–Forsythe (median-centered) homogeneity-of-variance test ([`LeveneTestSpec`]).
    LeveneTest(LeveneTestSpec),
    /// Standalone trapezoidal Area Under the Curve (AUC) and peak detection on `XY` tables ([`AreaUnderCurveSpec`]).
    AreaUnderCurve(AreaUnderCurveSpec),
    /// Preserved read-only result snapshot imported from an external file format ([`ImportedSnapshotSpec`]).
    ImportedSnapshot(ImportedSnapshotSpec),
    /// Per-row replicate summary statistics (totals, means with SD/SEM/%CV/CI, medians/percentiles, geometric means; [`RowStatisticsSpec`]).
    RowStatistics(RowStatisticsSpec),
    /// Row, column, or grand-total proportion/percentage reduction with optional binomial CIs ([`FractionOfTotalSpec`]).
    FractionOfTotal(FractionOfTotalSpec),
    /// XY curve numerical differentiation, cumulative integration, and smoothing ([`CurveCalculusSpec`]).
    CurveCalculus(CurveCalculusSpec),
    /// Chained deterministic Monte Carlo simulation over a downstream analysis ([`MonteCarloSpec`]).
    MonteCarloSimulation(MonteCarloSpec),
    /// Standalone empirical frequency distribution & histogram binning ([`FrequencyDistributionSpec`]).
    FrequencyDistribution(FrequencyDistributionSpec),
    /// General *k*-group one-way Analysis of Covariance adjusting for continuous covariates ([`AncovaSpec`]).
    Ancova(AncovaSpec),
    /// One-way multivariate analysis of variance (MANOVA) with Pillai, Wilks, Hotelling–Lawley, and Roy tests ([`ManovaSpec`]).
    Manova(ManovaSpec),
    /// Competing-risks Aalen–Johansen cumulative incidence and Gray's *K*-sample test ([`CompetingRisksSpec`]).
    CompetingRisks(CompetingRisksSpec),
    /// Stratified `2 × 2 × K` Cochran–Mantel–Haenszel test, common odds ratio, and Breslow–Day / Tarone homogeneity ([`CmhSpec`]).
    CochranMantelHaenszel(CmhSpec),
}

impl AnalysisKind {
    /// Optional output significant-digit display precision (`1..=15`) configured on this analysis,
    /// or `None` when automatic formatting applies.
    #[must_use]
    pub const fn output_significant_digits(&self) -> Option<u8> {
        match self {
            Self::NonlinearRegression(nl) => nl.output_significant_digits,
            Self::DescriptiveStats(desc) => desc.significant_digits,
            _ => None,
        }
    }

    /// Dynamically derive the canonical default `ResultSheet` base title (e.g. switching from
    /// `"Ordinary one-way ANOVA"` to `"RM one-way ANOVA"` when parameters change in-place).
    #[must_use]
    pub fn derive_auto_title(&self) -> String {
        match self {
            Self::Transform(t) => match t {
                TransformAnalysisSpec::Math { pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk), .. } => {
                    String::from("Lineweaver-Burk transform")
                }
                TransformAnalysisSpec::Math { .. } => String::from("Transform"),
                TransformAnalysisSpec::Normalize { .. } => String::from("Normalize"),
                TransformAnalysisSpec::RemoveBaseline { .. } => String::from("Remove baseline"),
                TransformAnalysisSpec::Transpose { .. } => String::from("Transpose"),
                TransformAnalysisSpec::PruneRows { .. } => String::from("Prune rows"),
                TransformAnalysisSpec::SelectAndTransform { .. } => String::from("Select and transform"),
                TransformAnalysisSpec::Simulate { .. } => String::from("Simulated data"),
                TransformAnalysisSpec::RandomSample { .. } => String::from("Random sample"),
            },
            Self::DescriptiveStats(d) => {
                if d.normality_only {
                    String::from("Normality and lognormality tests")
                } else {
                    String::from("Descriptive statistics")
                }
            }
            Self::OutlierDetection(OutlierSpec::Grubbs { .. }) => String::from("Identify outliers (Grubbs)"),
            Self::OutlierDetection(OutlierSpec::Rout { .. }) => String::from("Identify outliers (ROUT)"),
            Self::TwoGroupComparison(s) => match s.method {
                TwoGroupMethod::UnpairedT => String::from("Unpaired t test"),
                TwoGroupMethod::WelchT => String::from("Welch's t test"),
                TwoGroupMethod::PairedT => String::from("Paired t test"),
                TwoGroupMethod::RatioPairedT => String::from("Ratio paired t test"),
                TwoGroupMethod::LognormalUnpairedT => String::from("Unpaired lognormal t test"),
                TwoGroupMethod::MannWhitneyU => String::from("Mann-Whitney test"),
                TwoGroupMethod::BrunnerMunzel => String::from("Brunner-Munzel test"),
                TwoGroupMethod::WilcoxonSignedRank => String::from("Wilcoxon matched-pairs test"),
                TwoGroupMethod::KolmogorovSmirnov => String::from("Kolmogorov-Smirnov test"),
                TwoGroupMethod::OneSampleT { .. } => String::from("One-sample t test"),
                TwoGroupMethod::OneSampleWilcoxon { .. } => String::from("One-sample Wilcoxon test"),
                TwoGroupMethod::PairedSignTest => String::from("Sign test"),
                TwoGroupMethod::OneSampleRatioT { .. } => String::from("One-sample ratio t test"),
                TwoGroupMethod::LognormalWelchT => String::from("Lognormal Welch's t test"),
                TwoGroupMethod::ShiftFunction => String::from("Shift function (Doksum)"),
                TwoGroupMethod::YuenT => String::from("Yuen's trimmed-mean t test"),
                TwoGroupMethod::PairedYuenT => String::from("Paired Yuen trimmed-mean t test"),
            },
            Self::BlandAltman(_) => String::from("Bland-Altman method comparison"),
            Self::MultipleRowTTests(s) => match (s.nonparametric, s.paired, s.lognormal_mode) {
                (_, _, LognormalRowTestMode::RatioPaired) => String::from("Multiple ratio paired t tests"),
                (_, false, LognormalRowTestMode::Lognormal) => String::from("Multiple lognormal t tests"),
                (_, true, LognormalRowTestMode::Lognormal) => String::from("Multiple paired lognormal t tests"),
                (false, false, LognormalRowTestMode::None) => String::from("Multiple unpaired t tests"),
                (false, true, LognormalRowTestMode::None) => String::from("Multiple paired t tests"),
                (true, false, LognormalRowTestMode::None) => String::from("Multiple Mann-Whitney tests"),
                (true, true, LognormalRowTestMode::None) => String::from("Multiple Wilcoxon tests"),
            },
            Self::PassingBablok(_) => String::from("Passing-Bablok regression"),
            Self::OneWayAnova(s) => match s.method {
                OneWayMethod::OrdinaryAnova => String::from("Ordinary one-way ANOVA"),
                OneWayMethod::WelchAnova => String::from("Welch's ANOVA"),
                OneWayMethod::BrownForsytheAndWelch => String::from("Brown-Forsythe and Welch ANOVA"),
                OneWayMethod::RepeatedMeasures { .. } => String::from("RM one-way ANOVA"),
                OneWayMethod::KruskalWallis => String::from("Kruskal-Wallis test"),
                OneWayMethod::Friedman => String::from("Friedman test"),
                OneWayMethod::LognormalOrdinary => String::from("Lognormal one-way ANOVA"),
                OneWayMethod::LognormalWelch => String::from("Lognormal Welch's ANOVA"),
                OneWayMethod::LognormalWelchBf => String::from("Lognormal Brown-Forsythe and Welch ANOVA"),
                OneWayMethod::LognormalRepeatedMeasures { .. } => String::from("Lognormal RM one-way ANOVA"),
                OneWayMethod::TrimmedMeansAnova => String::from("Trimmed-means one-way ANOVA"),
            },
            Self::FactorialAnova(s) => {
                if !s.multifactor_columns.is_empty() {
                    String::from("Multifactor ANOVA")
                } else if s.three_way {
                    String::from("Three-way ANOVA")
                } else if s.repeated_measures != RepeatedMeasuresDesign::None {
                    String::from("RM two-way ANOVA")
                } else {
                    String::from("Two-way ANOVA")
                }
            }
            Self::NestedComparison(s) => {
                if s.two_group_t_test {
                    String::from("Nested t test")
                } else {
                    String::from("Nested one-way ANOVA")
                }
            }
            Self::Contingency(s) => match s.method {
                ContingencyMethod::PearsonChiSquare { .. } => String::from("Chi-square test"),
                ContingencyMethod::LikelihoodRatioG2 => String::from("Likelihood-ratio contingency test"),
                ContingencyMethod::FisherExact => String::from("Fisher's exact test"),
                ContingencyMethod::BarnardExact => String::from("Barnard's exact test"),
                ContingencyMethod::CochranArmitageTrend => String::from("Chi-square test for trend"),
                ContingencyMethod::McNemarPaired => String::from("McNemar's test"),
                ContingencyMethod::CohenKappa { .. } => String::from("Cohen's kappa"),
                ContingencyMethod::FleissKappa => String::from("Fleiss' kappa"),
                ContingencyMethod::ExactBinomial => String::from("Exact binomial test"),
            },
            Self::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }) => String::from("Survival curve analysis"),
            Self::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. }) => String::from("Cox proportional hazards"),
            Self::RocCurve(_) => String::from("ROC curve"),
            Self::GeneralizedLinearModel(g) => match g.family {
                GlmFamily::Linear => String::from("Multiple linear regression"),
                GlmFamily::Logistic => String::from("Multiple logistic regression"),
                GlmFamily::Poisson => String::from("Multiple Poisson regression"),
                GlmFamily::NegativeBinomial => String::from("Multiple negative binomial regression"),
            },
            Self::Multivariate(MultivariateSpec::Pca { pcr_outcome_column, .. }) => {
                String::from(if pcr_outcome_column.is_some() { "Principal component regression" } else { "Principal component analysis" })
            }
            Self::Multivariate(MultivariateSpec::CorrelationMatrix { .. }) => String::from("Correlation matrix"),
            Self::Multivariate(MultivariateSpec::Clustering { .. }) => String::from("Cluster analysis"),
            Self::Multivariate(MultivariateSpec::MultipleImputation { .. }) => String::from("Multiple imputation"),
            Self::LinearRegression(s) => String::from(if s.deming_model_ii { "Deming regression" } else { "Simple linear regression" }),
            Self::NonlinearRegression(fit) => format!("Nonlinear regression ({})", humanize_equation_id(&fit.equation_id)),
            Self::FitSplineLowess(s) => format!("Spline / LOWESS ({})", s.method.label()),
            Self::PValueStack(s) => format!("Analyze stack of P values ({})", s.method.label()),
            Self::PowerAnalysis(s) => s.derive_auto_title(),
            Self::SimpleLogisticRegression(_) => String::from("Simple logistic regression"),
            Self::LeveneTest(s) => match s.center {
                LeveneCenter::Mean => String::from("Levene's test (mean)"),
                LeveneCenter::Median => String::from("Brown-Forsythe test (median)"),
            },
            Self::AreaUnderCurve(_) => String::from("Area under the curve"),
            Self::ImportedSnapshot(s) => {
                let trimmed = s.original_kind_label.trim();
                if trimmed.is_empty() { String::from("Imported result") } else { trimmed.to_owned() }
            }
            Self::RowStatistics(_) => String::from("Row statistics"),
            Self::FractionOfTotal(_) => String::from("Fraction of total"),
            Self::CurveCalculus(c) => match c.operation {
                CurveCalculusOp::FirstDerivative => String::from("First derivative"),
                CurveCalculusOp::SecondDerivative => String::from("Second derivative"),
                CurveCalculusOp::CumulativeIntegral { .. } => String::from("Cumulative integral"),
                CurveCalculusOp::SmoothSavitzkyGolay { .. } => String::from("Smooth curve (Savitzky-Golay)"),
                CurveCalculusOp::SmoothMovingAverage { .. } => String::from("Smooth curve (moving average)"),
                CurveCalculusOp::SmoothLowess { .. } => String::from("Smooth curve (LOWESS)"),
            },
            Self::MonteCarloSimulation(_) => String::from("Monte Carlo simulation"),
            Self::FrequencyDistribution(_) => String::from("Frequency distribution"),
            Self::Ancova(_) => String::from("ANCOVA"),
            Self::Manova(_) => String::from("One-way MANOVA"),
            Self::CompetingRisks(_) => String::from("Competing-risks cumulative incidence"),
            Self::CochranMantelHaenszel(_) => String::from("Cochran-Mantel-Haenszel test"),
        }
    }

    /// Check whether this analysis kind can run against a given [`TableKind`] (used by Analyze
    /// filtering and `Change Data Analyzed` retargeting).
    #[must_use]
    pub fn is_compatible_with(&self, table_kind: TableKind) -> bool {
        if !self.descriptor().supports_table_kind(table_kind) {
            return false;
        }
        match self {
            Self::Contingency(s) => match table_kind {
                TableKind::Contingency => true,
                TableKind::PartsOfWhole => {
                    matches!(s.method, ContingencyMethod::PearsonChiSquare { .. } | ContingencyMethod::ExactBinomial)
                }
                TableKind::Column => matches!(s.method, ContingencyMethod::ExactBinomial),
                _ => false,
            },
            Self::Survival(s) => match s {
                SurvivalAnalysisSpec::KaplanMeier { .. } => matches!(table_kind, TableKind::Survival | TableKind::MultipleVariables),
                SurvivalAnalysisSpec::CoxProportionalHazards { .. } => matches!(table_kind, TableKind::MultipleVariables),
            },
            Self::Transform(tx) => match tx {
                TransformAnalysisSpec::Math { interchange_xy, pharmacology_preset, .. } => {
                    if *interchange_xy || pharmacology_preset.is_some() {
                        matches!(table_kind, TableKind::Xy)
                    } else {
                        !matches!(table_kind, TableKind::Survival)
                    }
                }
                TransformAnalysisSpec::Normalize { .. } | TransformAnalysisSpec::RemoveBaseline { .. } => !matches!(table_kind, TableKind::Survival),
                TransformAnalysisSpec::PruneRows { average_window, .. } => {
                    if *average_window {
                        !matches!(table_kind, TableKind::Survival)
                    } else {
                        true
                    }
                }
                TransformAnalysisSpec::Transpose { .. } => !matches!(table_kind, TableKind::Survival | TableKind::Nested),
                TransformAnalysisSpec::SelectAndTransform { roles, .. } => {
                    if roles.as_ref().is_some_and(|r| !r.is_empty()) {
                        matches!(table_kind, TableKind::MultipleVariables)
                    } else {
                        true
                    }
                }
                TransformAnalysisSpec::Simulate { .. } | TransformAnalysisSpec::RandomSample { .. } => true,
            },
            Self::OneWayAnova(s) => match table_kind {
                TableKind::Column | TableKind::MultipleVariables => true,
                TableKind::Grouped => matches!(s.method, OneWayMethod::RepeatedMeasures { .. }),
                _ => false,
            },
            _ => true,
        }
    }

    /// Visit every explicit upstream [`HookSource`] embedded inside this analysis configuration.
    pub fn visit_hooks(&self, mut f: impl FnMut(&HookSource)) {
        match self {
            Self::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) => {
                if let NormalizeAnchor::Hooked(h) = zero_anchor {
                    f(h);
                }
                if let NormalizeAnchor::Hooked(h) = hundred_anchor {
                    f(h);
                }
            }
            Self::Transform(TransformAnalysisSpec::Simulate { simulation_mode: Some(SimulationMode::Column(col_sim)), .. }) => {
                for hook in col_sim.hooked_means.iter().flatten() {
                    f(hook);
                }
            }
            Self::NonlinearRegression(fit) => {
                for rule in &fit.parameter_rules {
                    if let ParameterScope::HookedConstant(h) = &rule.scope {
                        f(h);
                    }
                }
                if let Some(dist) = &fit.plot_distribution {
                    for hook in dist.parameter_hooks.iter().flatten() {
                        f(hook);
                    }
                }
            }
            Self::Transform(_)
            | Self::DescriptiveStats(_)
            | Self::OutlierDetection(_)
            | Self::TwoGroupComparison(_)
            | Self::BlandAltman(_)
            | Self::MultipleRowTTests(_)
            | Self::PassingBablok(_)
            | Self::OneWayAnova(_)
            | Self::FactorialAnova(_)
            | Self::NestedComparison(_)
            | Self::Contingency(_)
            | Self::Survival(_)
            | Self::RocCurve(_)
            | Self::GeneralizedLinearModel(_)
            | Self::Multivariate(_)
            | Self::LinearRegression(_)
            | Self::FitSplineLowess(_)
            | Self::PValueStack(_)
            | Self::PowerAnalysis(_)
            | Self::SimpleLogisticRegression(_)
            | Self::LeveneTest(_)
            | Self::AreaUnderCurve(_)
            | Self::ImportedSnapshot(_)
            | Self::RowStatistics(_)
            | Self::FractionOfTotal(_)
            | Self::CurveCalculus(_)
            | Self::MonteCarloSimulation(_)
            | Self::FrequencyDistribution(_)
            | Self::Ancova(_)
            | Self::Manova(_)
            | Self::CompetingRisks(_)
            | Self::CochranMantelHaenszel(_) => {}
        }
    }

    /// Visit every explicit upstream [`HookSource`] embedded inside this analysis configuration mutably.
    pub fn visit_hooks_mut(&mut self, mut f: impl FnMut(&mut HookSource)) {
        match self {
            Self::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) => {
                if let NormalizeAnchor::Hooked(h) = zero_anchor {
                    f(h);
                }
                if let NormalizeAnchor::Hooked(h) = hundred_anchor {
                    f(h);
                }
            }
            Self::Transform(TransformAnalysisSpec::Simulate { simulation_mode: Some(SimulationMode::Column(col_sim)), .. }) => {
                for hook in col_sim.hooked_means.iter_mut().flatten() {
                    f(hook);
                }
            }
            Self::NonlinearRegression(fit) => {
                for rule in &mut fit.parameter_rules {
                    if let ParameterScope::HookedConstant(h) = &mut rule.scope {
                        f(h);
                    }
                }
                if let Some(dist) = &mut fit.plot_distribution {
                    for hook in dist.parameter_hooks.iter_mut().flatten() {
                        f(hook);
                    }
                }
            }
            Self::Transform(_)
            | Self::DescriptiveStats(_)
            | Self::OutlierDetection(_)
            | Self::TwoGroupComparison(_)
            | Self::BlandAltman(_)
            | Self::MultipleRowTTests(_)
            | Self::PassingBablok(_)
            | Self::OneWayAnova(_)
            | Self::FactorialAnova(_)
            | Self::NestedComparison(_)
            | Self::Contingency(_)
            | Self::Survival(_)
            | Self::RocCurve(_)
            | Self::GeneralizedLinearModel(_)
            | Self::Multivariate(_)
            | Self::LinearRegression(_)
            | Self::FitSplineLowess(_)
            | Self::PValueStack(_)
            | Self::PowerAnalysis(_)
            | Self::SimpleLogisticRegression(_)
            | Self::LeveneTest(_)
            | Self::AreaUnderCurve(_)
            | Self::ImportedSnapshot(_)
            | Self::RowStatistics(_)
            | Self::FractionOfTotal(_)
            | Self::CurveCalculus(_)
            | Self::MonteCarloSimulation(_)
            | Self::FrequencyDistribution(_)
            | Self::Ancova(_)
            | Self::Manova(_)
            | Self::CompetingRisks(_)
            | Self::CochranMantelHaenszel(_) => {}
        }
    }

    /// Visit every explicit upstream [`SheetId`] referenced inside this analysis configuration
    /// (both inside embedded [`HookSource`]s and direct `SheetId` fields).
    pub fn visit_sheet_ids(&self, mut f: impl FnMut(&SheetId)) {
        self.visit_hooks(|hook| {
            if let Some(id) = hook.upstream_sheet_id() {
                f(id);
            }
        });
        match self {
            Self::PowerAnalysis(p) => {
                if let Some(info_id) = &p.info_sheet_id {
                    f(info_id);
                }
            }
            Self::MonteCarloSimulation(mc) => {
                if let Some(down_id) = &mc.downstream_result_sheet_id {
                    f(down_id);
                }
                for scalar in &mc.tracked_scalars {
                    if let Some(res_id) = &scalar.result_sheet_id {
                        f(res_id);
                    }
                }
            }
            Self::Transform(_)
            | Self::DescriptiveStats(_)
            | Self::OutlierDetection(_)
            | Self::TwoGroupComparison(_)
            | Self::BlandAltman(_)
            | Self::MultipleRowTTests(_)
            | Self::PassingBablok(_)
            | Self::OneWayAnova(_)
            | Self::FactorialAnova(_)
            | Self::NestedComparison(_)
            | Self::Contingency(_)
            | Self::Survival(_)
            | Self::RocCurve(_)
            | Self::GeneralizedLinearModel(_)
            | Self::Multivariate(_)
            | Self::LinearRegression(_)
            | Self::NonlinearRegression(_)
            | Self::FitSplineLowess(_)
            | Self::PValueStack(_)
            | Self::SimpleLogisticRegression(_)
            | Self::LeveneTest(_)
            | Self::AreaUnderCurve(_)
            | Self::ImportedSnapshot(_)
            | Self::RowStatistics(_)
            | Self::FractionOfTotal(_)
            | Self::CurveCalculus(_)
            | Self::FrequencyDistribution(_)
            | Self::Ancova(_)
            | Self::Manova(_)
            | Self::CompetingRisks(_)
            | Self::CochranMantelHaenszel(_) => {}
        }
    }

    /// Visit every explicit upstream [`SheetId`] referenced inside this analysis configuration mutably
    /// (both inside embedded [`HookSource`]s and direct `SheetId` fields).
    pub fn visit_sheet_ids_mut(&mut self, mut f: impl FnMut(&mut SheetId)) {
        self.visit_hooks_mut(|hook| match hook {
            HookSource::InfoConstant { info_sheet_id, .. } => {
                if let Some(id) = info_sheet_id {
                    f(id);
                }
            }
            HookSource::ResultScalar { result_sheet_id, .. } => f(result_sheet_id),
            HookSource::ColumnTitleValue { data_sheet_id, .. } => f(data_sheet_id),
            HookSource::FileConstant(_) => {}
        });
        match self {
            Self::PowerAnalysis(p) => {
                if let Some(info_id) = &mut p.info_sheet_id {
                    f(info_id);
                }
            }
            Self::MonteCarloSimulation(mc) => {
                if let Some(down_id) = &mut mc.downstream_result_sheet_id {
                    f(down_id);
                }
                for scalar in &mut mc.tracked_scalars {
                    if let Some(res_id) = &mut scalar.result_sheet_id {
                        f(res_id);
                    }
                }
            }
            Self::Transform(_)
            | Self::DescriptiveStats(_)
            | Self::OutlierDetection(_)
            | Self::TwoGroupComparison(_)
            | Self::BlandAltman(_)
            | Self::MultipleRowTTests(_)
            | Self::PassingBablok(_)
            | Self::OneWayAnova(_)
            | Self::FactorialAnova(_)
            | Self::NestedComparison(_)
            | Self::Contingency(_)
            | Self::Survival(_)
            | Self::RocCurve(_)
            | Self::GeneralizedLinearModel(_)
            | Self::Multivariate(_)
            | Self::LinearRegression(_)
            | Self::NonlinearRegression(_)
            | Self::FitSplineLowess(_)
            | Self::PValueStack(_)
            | Self::SimpleLogisticRegression(_)
            | Self::LeveneTest(_)
            | Self::AreaUnderCurve(_)
            | Self::ImportedSnapshot(_)
            | Self::RowStatistics(_)
            | Self::FractionOfTotal(_)
            | Self::CurveCalculus(_)
            | Self::FrequencyDistribution(_)
            | Self::Ancova(_)
            | Self::Manova(_)
            | Self::CompetingRisks(_)
            | Self::CochranMantelHaenszel(_) => {}
        }
    }

    /// Collect all explicit upstream [`HookSource`] references embedded inside this analysis configuration.
    #[must_use]
    pub fn hooked_sources(&self) -> Vec<HookSource> {
        let mut out = Vec::new();
        self.visit_hooks(|h| out.push(h.clone()));
        out
    }

    /// Collect sorted, deduplicated explicit upstream [`SheetId`] references embedded inside this analysis configuration.
    #[must_use]
    pub fn upstream_sheet_ids(&self) -> Vec<SheetId> {
        let mut ids = Vec::new();
        self.visit_sheet_ids(|id| ids.push(id.clone()));
        ids.sort();
        ids.dedup();
        ids
    }

    /// Borrow the embedded [`MultiplicitySpec`] when this analysis kind configures multiple comparisons.
    #[must_use]
    pub fn multiplicity_spec(&self) -> Option<&MultiplicitySpec> {
        match self {
            Self::TwoGroupComparison(s) if s.method.is_one_sample() => Some(&s.multiplicity),
            Self::OneWayAnova(s) => Some(&s.multiplicity),
            Self::FactorialAnova(s) => Some(&s.multiplicity),
            Self::Ancova(s) => Some(&s.multiplicity),
            Self::NestedComparison(s) => Some(&s.multiplicity),
            Self::MultipleRowTTests(s) => Some(&s.multiplicity),
            Self::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => Some(multiplicity),
            _ => None,
        }
    }
}

/// Optional scientist-declared intent for an analysis (`SP8.5`, `SPD11`).
///
/// Stored strictly as the scientist's declaration: CurveBook does not verify when analytical
/// choices were made, and declaring [`Self::PreSpecified`] never overrides post-selection or
/// exploratory labels (`SP3.2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum StudyIntent {
    /// Analysis declared by the scientist as pre-specified prior to inspecting the data.
    #[serde(alias = "pre_specified", alias = "prespecified", alias = "pre-specified")]
    PreSpecified,
    /// Analysis declared by the scientist as exploratory / hypothesis-generating.
    #[serde(alias = "exploratory")]
    Exploratory,
}

impl StudyIntent {
    /// Plain-language display label for reports and UI controls.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PreSpecified => "Pre-specified",
            Self::Exploratory => "Exploratory",
        }
    }
}

/// Stateful, mutable analysis node linking an upstream `DataSheet` (or analyzable `ResultSheet`)
/// to its [`crate::ResultSheet`].
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AnalysisSpec {
    /// Project-unique identifier shared with the owning [`crate::ResultSheet`].
    pub id: SheetId,
    /// Upstream [`crate::DataSheet`] (or analyzable transform [`crate::ResultSheet`]) supplying input data.
    ///
    /// Required (`Some(..)`) for all natively computed analysis kinds; may be `None` strictly for
    /// unlinked [`AnalysisKind::ImportedSnapshot`] result sheets.
    pub source_sheet_id: Option<SheetId>,
    /// Selected zero-based dataset/column indices (`empty` means analyze all columns on `source_sheet_id`).
    pub selected_data_sets: Vec<usize>,
    /// Dynamically derived default navigator title (`kind.derive_auto_title()`), updated whenever parameters change via [`Self::update_kind`].
    pub auto_title: String,
    /// Set only when the user manually renamed the sheet; preserved across parameter edits (`None` displays `auto_title`).
    pub custom_title: Option<String>,
    /// Validated two-sided confidence level in `[0.01%, 99.99%]` (default `95.0%`, `alpha = 0.05`) governing parameter CIs, effect-size CIs, limits of agreement, and curve bands.
    pub confidence_level: ConfidenceLevel,
    /// Publication formatting and asterisk-threshold preset applied to `ResultCell::PValue` entries.
    pub p_value_format: PValueFormat,
    /// When `true`, emit significance star tiers (`*`/`**`/`***`/`****`/`ns`) alongside formatted *p*-values; defaults to `false` (opt-in).
    pub show_significance_stars: bool,
    /// Optional scientist-supplied label for the experimental unit (for example `"mouse"`, `"dish"`, `"patient"`), unset by default (`SP8.1`, `SPD11`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experimental_unit: Option<String>,
    /// Optional scientist-supplied label for the target estimand (for example `"mean difference vs. control"`), unset by default (`SP8.1`, `SPD11`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_estimand: Option<String>,
    /// Optional scientist-declared study intent (`PreSpecified` or `Exploratory`), unset (`None`) by default (`SP8.5`, `SPD11`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study_intent: Option<StudyIntent>,
    /// Groups counted by the level numbers in `kind` (control, selected pairs, preselected cells) of an
    /// analysis on a Multiple Variables table, or by a text that quotes one of its values; empty when there
    /// is no such number.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub level_numbering: Vec<LevelNumbering>,
    /// Concrete statistical, regression, or transformation payload.
    pub kind: AnalysisKind,
}

impl AnalysisSpec {
    /// Construct a validated `AnalysisSpec` at 95% confidence and `FourDecimal` *p*-value formatting, rejecting empty/oversized sheet IDs or invalid analysis specs.
    pub fn new(id: impl Into<SheetId>, source_sheet_id: impl Into<SheetId>, kind: AnalysisKind) -> Result<Self, DocError> {
        let id = id.into();
        let source_sheet_id = Some(source_sheet_id.into());
        let auto_title = kind.derive_auto_title();
        let spec = Self {
            id,
            source_sheet_id,
            selected_data_sets: Vec::new(),
            auto_title,
            custom_title: None,
            confidence_level: ConfidenceLevel::DEFAULT_95,
            p_value_format: PValueFormat::FourDecimal,
            show_significance_stars: false,
            experimental_unit: None,
            target_estimand: None,
            study_intent: None,
            level_numbering: Vec::new(),
            kind,
        };
        spec.validate_structural()?;
        Ok(spec)
    }

    /// Construct a validated [`AnalysisSpec`] for an imported read-only snapshot, optionally linked to an upstream `source_sheet_id`.
    pub fn new_imported_snapshot(
        id: impl Into<SheetId>,
        source_sheet_id: Option<SheetId>,
        original_kind_label: impl Into<String>,
    ) -> Result<Self, DocError> {
        let kind = AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec { original_kind_label: original_kind_label.into() });
        let auto_title = kind.derive_auto_title();
        let spec = Self {
            id: id.into(),
            source_sheet_id,
            selected_data_sets: Vec::new(),
            auto_title,
            custom_title: None,
            confidence_level: ConfidenceLevel::DEFAULT_95,
            p_value_format: PValueFormat::FourDecimal,
            show_significance_stars: false,
            experimental_unit: None,
            target_estimand: None,
            study_intent: None,
            level_numbering: Vec::new(),
            kind,
        };
        spec.validate_structural()?;
        Ok(spec)
    }

    /// Validate structural invariants (sheet identifier bounds, optional custom title, finite floats,
    /// and [`PowerAnalysisSpec::validate_domain`] when configured for power analysis).
    pub fn validate_structural(&self) -> Result<(), DocError> {
        self.id.validate_non_empty_bounded()?;
        validate_title(&self.auto_title)?;
        crate::error::validate_data_sets(self.selected_data_sets.len())?;
        match (&self.kind, &self.source_sheet_id) {
            (AnalysisKind::ImportedSnapshot(snapshot), maybe_src) => {
                validate_title(&snapshot.original_kind_label)?;
                if let Some(src) = maybe_src {
                    src.validate_non_empty_bounded()?;
                }
            }
            (_, Some(src)) => {
                src.validate_non_empty_bounded()?;
            }
            (_, None) => {
                return Err(DocError::InvalidAnalysisSpec { reason: "source_sheet_id is required for non-imported analyses" });
            }
        }
        if let Some(custom) = &self.custom_title {
            validate_title(custom)?;
        }
        if let Some(unit) = &self.experimental_unit {
            validate_title(unit)?;
        }
        if let Some(estimand) = &self.target_estimand {
            validate_title(estimand)?;
        }
        self.kind.validate_structural()?;
        if self.first_non_finite_float().is_some() {
            return Err(DocError::InvalidAnalysisSpec { reason: "analysis specification contains a non-finite float" });
        }
        if let AnalysisKind::PowerAnalysis(ref p) = self.kind {
            p.validate_domain()?;
        }
        if let AnalysisKind::MultipleRowTTests(ref mr) = self.kind
            && mr.nonparametric
            && !mr.lognormal_mode.is_none()
        {
            return Err(DocError::InvalidAnalysisSpec {
                reason: "nonparametric row-wise rank tests cannot be combined with lognormal or ratio-paired parametric tests",
            });
        }
        for hook in self.kind.hooked_sources() {
            if let Some(sid) = hook.upstream_sheet_id() {
                sid.validate_non_empty_bounded()?;
            }
        }
        Ok(())
    }

    /// Perform full analysis validation, including strict [`PowerAnalysisSpec::validate`].
    pub fn validate(&self) -> Result<(), DocError> {
        self.validate_structural()?;
        if let AnalysisKind::PowerAnalysis(ref p) = self.kind {
            p.validate()?;
        }
        Ok(())
    }

    /// Mutate analysis parameters in-place while validating domain invariants (`try` counterpart to [`Self::update_kind`]).
    pub fn try_update_kind(&mut self, new_kind: AnalysisKind) -> Result<(), DocError> {
        let mut probe = self.clone();
        probe.auto_title = new_kind.derive_auto_title();
        probe.kind = new_kind;
        probe.validate_structural()?;
        *self = probe;
        Ok(())
    }

    /// Displayed sheet title (`custom_title` when pinned by user, else dynamically derived `auto_title`).
    #[must_use]
    pub fn effective_title(&self) -> &str {
        self.custom_title.as_deref().unwrap_or(&self.auto_title)
    }

    /// Pin a custom user title (`None` restores automatic parameter-derived naming).
    pub fn set_custom_title(&mut self, custom: Option<String>) -> Result<(), DocError> {
        if let Some(t) = &custom {
            validate_title(t)?;
        }
        self.custom_title = custom.filter(|s| !s.trim().is_empty());
        Ok(())
    }

    /// Set or clear the optional scientist-supplied experimental unit label (`SP8.1`, `SPD11`).
    pub fn set_experimental_unit(&mut self, unit: Option<String>) -> Result<(), DocError> {
        if let Some(u) = &unit {
            validate_title(u)?;
        }
        self.experimental_unit = unit.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
        });
        Ok(())
    }

    /// Set or clear the optional scientist-supplied target estimand label (`SP8.1`, `SPD11`).
    pub fn set_target_estimand(&mut self, estimand: Option<String>) -> Result<(), DocError> {
        if let Some(e) = &estimand {
            validate_title(e)?;
        }
        self.target_estimand = estimand.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
        });
        Ok(())
    }

    /// Set or clear the optional scientist-declared study intent (`SP8.5`, `SPD11`).
    pub fn set_study_intent(&mut self, intent: Option<StudyIntent>) {
        self.study_intent = intent;
    }

    /// Update the analysis confidence level (`0.01..=99.99` percent).
    ///
    /// # Errors
    /// Returns [`DocError::InvalidConfidenceLevel`] if `percent` is outside `[0.01, 99.99]` or non-finite.
    pub fn set_confidence_percent(&mut self, percent: f64) -> Result<(), DocError> {
        self.confidence_level = validate_confidence_level(percent)?;
        Ok(())
    }

    /// Mutate analysis parameters in-place (`analysis.updateParams`, `Cmd/Ctrl+T`), refreshing
    /// `auto_title` while preserving any user-pinned `custom_title`.
    pub fn update_kind(&mut self, new_kind: AnalysisKind) {
        self.auto_title = new_kind.derive_auto_title();
        self.kind = new_kind;
    }

    /// Retarget this analysis onto a new compatible table (`analysis.retargetData` / `Change Data Analyzed`).
    pub fn retarget_source(
        &mut self,
        new_source_sheet_id: impl Into<SheetId>,
        target_table_kind: TableKind,
        selected_data_sets: Vec<usize>,
    ) -> Result<(), DocError> {
        if !self.kind.is_compatible_with(target_table_kind) {
            return Err(DocError::IncompatibleRetargetTable { analysis_title: self.effective_title().to_owned(), target_kind: target_table_kind });
        }
        let new_id = new_source_sheet_id.into();
        new_id.validate_non_empty_bounded()?;
        self.source_sheet_id = Some(new_id);
        self.selected_data_sets = selected_data_sets;
        Ok(())
    }
}

impl<'de> serde::Deserialize<'de> for AnalysisSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        struct RawAnalysisSpec {
            id: SheetId,
            #[serde(default)]
            source_sheet_id: Option<SheetId>,
            selected_data_sets: Vec<usize>,
            auto_title: String,
            custom_title: Option<String>,
            confidence_level: ConfidenceLevel,
            p_value_format: PValueFormat,
            #[serde(default)]
            show_significance_stars: bool,
            #[serde(default)]
            experimental_unit: Option<String>,
            #[serde(default)]
            target_estimand: Option<String>,
            #[serde(default)]
            study_intent: Option<StudyIntent>,
            #[serde(default)]
            level_numbering: Vec<LevelNumbering>,
            kind: AnalysisKind,
        }

        let raw = RawAnalysisSpec::deserialize(deserializer)?;
        let spec = Self {
            id: raw.id,
            source_sheet_id: raw.source_sheet_id,
            selected_data_sets: raw.selected_data_sets,
            auto_title: raw.auto_title,
            custom_title: raw.custom_title,
            confidence_level: raw.confidence_level,
            p_value_format: raw.p_value_format,
            show_significance_stars: raw.show_significance_stars,
            experimental_unit: raw.experimental_unit,
            target_estimand: raw.target_estimand,
            study_intent: raw.study_intent,
            level_numbering: raw.level_numbering,
            kind: raw.kind,
        };
        spec.validate_structural().map_err(serde::de::Error::custom)?;
        Ok(spec)
    }
}

/// Convert a canonical built-in equation ID slug (such as `"log_agonist_vs_response_4pl"`) into a
/// plain-language display name for sheet titles and reports so raw snake_case identifiers never
/// leak to users.
fn humanize_equation_id(equation_id: &str) -> String {
    let trimmed = equation_id.trim();
    match trimmed {
        "log_agonist_vs_response_4pl" | "log_agonist_vs_response_variable_slope" => String::from("log(agonist) vs. response — 4PL"),
        "log_agonist_vs_response_3pl" => String::from("log(agonist) vs. response — 3PL"),
        "log_agonist_vs_response_5pl" => String::from("log(agonist) vs. response — 5PL"),
        "log_inhibitor_vs_response_4pl" | "log_inhibitor_vs_response_variable_slope" => String::from("log(inhibitor) vs. response — 4PL"),
        "log_inhibitor_vs_response_3pl" => String::from("log(inhibitor) vs. response — 3PL"),
        "log_inhibitor_vs_response_5pl" => String::from("log(inhibitor) vs. response — 5PL"),
        "agonist_vs_response_4pl" => String::from("Agonist vs. response — 4PL"),
        "agonist_vs_response_3pl" => String::from("Agonist vs. response — 3PL"),
        "inhibitor_vs_response_4pl" => String::from("Inhibitor vs. response — 4PL"),
        "inhibitor_vs_response_3pl" => String::from("Inhibitor vs. response — 3PL"),
        "michaelis_menten" => String::from("Michaelis-Menten"),
        "one_phase_decay" => String::from("One-phase decay"),
        "two_phase_decay" => String::from("Two-phase decay"),
        "one_phase_association" => String::from("One-phase association"),
        "exponential_growth" => String::from("Exponential growth"),
        "straight_line" => String::from("Straight line"),
        "custom_dsl" => String::from("Custom equation"),
        "" => String::from("Custom"),
        other => other.replace('_', " "),
    }
}

#[cfg(test)]
mod linear_spec_tests {
    use super::{AnalysisKind, DemingErrorSpec, ExtractColumnRef, ExtractRoleBindings, LeveneCenter, LeveneTestSpec, LinearRegressionSpec};
    use crate::error::CURRENT_SCHEMA_VERSION;

    #[test]
    fn linear_regression_spec_backward_compat_and_deming_error_spec() {
        assert_eq!(CURRENT_SCHEMA_VERSION, 19);

        let levene_default: LeveneTestSpec = serde_json::from_str("{}").unwrap();
        assert_eq!(levene_default.center, LeveneCenter::Median);
        let levene_mean = AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Mean });
        let levene_rt: AnalysisKind = serde_json::from_str(&serde_json::to_string(&levene_mean).unwrap()).unwrap();
        assert_eq!(levene_rt, levene_mean);

        let legacy_json = r#"{
            "deming_model_ii": false,
            "force_through_origin": true,
            "confidence_bands": true,
            "prediction_bands": false,
            "interpolate_unknowns": false
        }"#;
        let parsed: LinearRegressionSpec = serde_json::from_str(legacy_json).unwrap();
        assert!(!parsed.deming_model_ii);
        assert!(parsed.force_through_origin);
        assert_eq!(parsed.fixed_point, None);
        assert_eq!(parsed.effective_fixed_point(), Some((0.0, 0.0)));
        assert!(!parsed.standard_addition);
        assert!(!parsed.extend_line_to_x_intercept);
        assert_eq!(parsed.deming_error, DemingErrorSpec::EqualError);

        assert_eq!(DemingErrorSpec::EqualError.resolved_lambda(), Some(1.0));
        assert_eq!(DemingErrorSpec::StandardDeviations { sd_x: 3.0, sd_y: 2.0 }.resolved_lambda(), Some(2.25));
        assert_eq!(DemingErrorSpec::VarianceRatio { lambda: 0.5 }.resolved_lambda(), Some(0.5));
        assert_eq!(DemingErrorSpec::StandardDeviations { sd_x: 0.0, sd_y: 1.0 }.resolved_lambda(), None);
        assert_eq!(DemingErrorSpec::VarianceRatio { lambda: -1.0 }.resolved_lambda(), None);
        assert_eq!(DemingErrorSpec::VarianceRatio { lambda: f64::NAN }.resolved_lambda(), None);

        let custom = LinearRegressionSpec {
            deming_model_ii: true,
            fixed_point: Some((1.5, 2.5)),
            standard_addition: true,
            extend_line_to_x_intercept: true,
            deming_error: DemingErrorSpec::StandardDeviations { sd_x: 0.4, sd_y: 0.2 },
            ..LinearRegressionSpec::default()
        };
        assert_eq!(custom.effective_fixed_point(), Some((1.5, 2.5)));
        let roundtrip: LinearRegressionSpec = serde_json::from_str(&serde_json::to_string(&custom).unwrap()).unwrap();
        assert_eq!(roundtrip, custom);
    }

    #[test]
    fn extract_role_bindings_serde_roundtrip_and_helpers() {
        let empty = ExtractRoleBindings::default();
        assert!(empty.is_empty());
        assert_eq!(empty.iter_refs().count(), 0);
        assert_eq!(serde_json::to_string(&empty).unwrap(), "{}");
        assert!(empty.validate().is_ok());

        let mut bindings = ExtractRoleBindings {
            x: Some(ExtractColumnRef::Name(String::from("Concentration"))),
            response: Some(ExtractColumnRef::Index(3)),
            group: Some(ExtractColumnRef::Name(String::from("Treatment"))),
            row_factor: None,
            column_factor: None,
            replicate: Some(ExtractColumnRef::Name(String::from("Replicate"))),
            subject: None,
        };
        assert!(!bindings.is_empty());
        assert!(bindings.validate().is_ok());
        assert_eq!(bindings.iter_refs().map(|(k, _)| k).collect::<Vec<_>>(), vec!["x", "response", "group", "replicate"]);

        for (role, col_ref) in bindings.iter_refs_mut() {
            if role == "response" {
                *col_ref = ExtractColumnRef::Index(4);
            }
        }
        let json = serde_json::to_value(&bindings).unwrap();
        assert_eq!(json["x"], "Concentration");
        assert_eq!(json["response"], 4);
        assert!(json.get("row_factor").is_none());
        let decoded: ExtractRoleBindings = serde_json::from_value(json).unwrap();
        assert_eq!(decoded, bindings);

        let blank_name = ExtractRoleBindings { x: Some(ExtractColumnRef::Name(String::from("   "))), ..Default::default() };
        assert!(blank_name.validate().is_err());
    }

    #[test]
    fn analysis_spec_optional_study_fields_defaults_aliases_and_bounds() {
        use super::{AnalysisSpec, StudyIntent, TwoGroupSpec};

        // Defaults are unset (None) and omitted when serialized.
        let mut spec = AnalysisSpec::new("res-1", "ds-1", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
        assert_eq!(spec.experimental_unit, None);
        assert_eq!(spec.target_estimand, None);
        assert_eq!(spec.study_intent, None);
        let serialized = serde_json::to_value(&spec).unwrap();
        assert!(serialized.get("experimental_unit").is_none());
        assert!(serialized.get("target_estimand").is_none());
        assert!(serialized.get("study_intent").is_none());

        // Legacy JSON without the three optional fields deserializes cleanly.
        let roundtrip: AnalysisSpec = serde_json::from_value(serialized).unwrap();
        assert_eq!(roundtrip, spec);

        // StudyIntent serde aliases (snake_case & PascalCase).
        assert_eq!(serde_json::from_str::<StudyIntent>("\"pre_specified\"").unwrap(), StudyIntent::PreSpecified);
        assert_eq!(serde_json::from_str::<StudyIntent>("\"PreSpecified\"").unwrap(), StudyIntent::PreSpecified);
        assert_eq!(serde_json::from_str::<StudyIntent>("\"exploratory\"").unwrap(), StudyIntent::Exploratory);
        assert_eq!(serde_json::from_str::<StudyIntent>("\"Exploratory\"").unwrap(), StudyIntent::Exploratory);

        // Setters trim whitespace, collapse empty to None, and enforce title length bounds.
        spec.set_experimental_unit(Some(String::from("  mouse  "))).unwrap();
        spec.set_target_estimand(Some(String::from("  mean difference vs. vehicle  "))).unwrap();
        spec.set_study_intent(Some(StudyIntent::PreSpecified));
        assert_eq!(spec.experimental_unit.as_deref(), Some("mouse"));
        assert_eq!(spec.target_estimand.as_deref(), Some("mean difference vs. vehicle"));
        assert_eq!(spec.study_intent, Some(StudyIntent::PreSpecified));
        let rt_populated: AnalysisSpec = serde_json::from_str(&serde_json::to_string(&spec).unwrap()).unwrap();
        assert_eq!(rt_populated, spec);

        spec.set_experimental_unit(Some(String::from("   "))).unwrap();
        assert_eq!(spec.experimental_unit, None);
        let oversized = "x".repeat(crate::error::MAX_TITLE_BYTES + 1);
        assert!(spec.set_experimental_unit(Some(oversized.clone())).is_err());
        assert!(spec.set_target_estimand(Some(oversized)).is_err());
    }

    #[test]
    fn analysis_spec_validate_enforces_structural_and_power_rules() {
        use super::{AnalysisSpec, PowerAnalysisSpec, PowerEffectSpec, PowerSolveTarget};
        use crate::error::DocError;

        let valid_power = PowerAnalysisSpec {
            solve_target: PowerSolveTarget::SampleSize,
            target_power: Some(0.8),
            effect: PowerEffectSpec::Standardized(0.5),
            ..PowerAnalysisSpec::default()
        };
        let mut spec = AnalysisSpec::new("analysis_1", "table_1", AnalysisKind::PowerAnalysis(valid_power)).expect("valid power spec");
        assert!(spec.validate().is_ok());

        // Structurally valid power spec missing solver-required effect must fail full `validate()`.
        let incomplete_power = PowerAnalysisSpec {
            solve_target: PowerSolveTarget::SampleSize,
            target_power: Some(0.8),
            effect: PowerEffectSpec::Unspecified,
            ..PowerAnalysisSpec::default()
        };
        spec.update_kind(AnalysisKind::PowerAnalysis(incomplete_power));
        assert!(spec.validate_structural().is_ok());
        assert!(matches!(spec.validate(), Err(DocError::InvalidAnalysisSpec { .. })));

        // Structurally invalid spec (missing source_sheet_id on non-imported analysis) also fails `validate()`.
        let mut missing_source = AnalysisSpec::new("analysis_2", "table_1", AnalysisKind::LinearRegression(LinearRegressionSpec::default()))
            .expect("valid linear regression spec");
        missing_source.source_sheet_id = None;
        assert!(matches!(missing_source.validate(), Err(DocError::InvalidAnalysisSpec { .. })));

        // Oversized EquivalenceSpec::reason fails validate_structural with TitleTooLong.
        let oversized_reason = "r".repeat(crate::error::MAX_TITLE_BYTES + 1);
        let eq_spec = super::TwoGroupSpec {
            equivalence: Some(super::EquivalenceSpec {
                lower: -1.0,
                upper: 1.0,
                unit: super::EquivalenceBoundsUnit::Raw,
                reason: Some(oversized_reason),
            }),
            ..super::TwoGroupSpec::default()
        };
        let eq_analysis = AnalysisSpec::new("analysis_eq", "table_1", AnalysisKind::TwoGroupComparison(eq_spec));
        assert!(matches!(
            eq_analysis,
            Err(DocError::TitleTooLong { max, .. }) if max == crate::error::MAX_TITLE_BYTES
        ));
    }
}
