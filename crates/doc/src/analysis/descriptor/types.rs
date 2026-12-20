//! Discriminant enums and metadata record types for [`AnalysisKind`](crate::AnalysisKind) descriptors.

use crate::TableKind;

use super::super::AnalysisKind;
use super::lookup::table_kind_eq;
use super::table::ALL_ANALYSIS_DESCRIPTORS;

/// Unit discriminant enum with a 1-to-1 correspondence to every [`AnalysisKind`] variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(usize)]
pub enum AnalysisKindId {
    /// Derived data-table transform ([`AnalysisKind::Transform`]).
    Transform = 0,
    /// Univariate descriptive statistics & normality battery ([`AnalysisKind::DescriptiveStats`]).
    DescriptiveStats = 1,
    /// Grubbs ESD or ROUT FDR outlier detection ([`AnalysisKind::OutlierDetection`]).
    OutlierDetection = 2,
    /// Parametric or nonparametric two-group / one-sample comparison ([`AnalysisKind::TwoGroupComparison`]).
    TwoGroupComparison = 3,
    /// Bland–Altman method-comparison bias and limits of agreement ([`AnalysisKind::BlandAltman`]).
    BlandAltman = 4,
    /// Row-by-row two-group multiple comparisons ([`AnalysisKind::MultipleRowTTests`]).
    MultipleRowTTests = 5,
    /// Passing–Bablok nonparametric linear method comparison ([`AnalysisKind::PassingBablok`]).
    PassingBablok = 6,
    /// One-way ordinary, Welch/Brown–Forsythe, RM/REML, Kruskal–Wallis, or Friedman ANOVA ([`AnalysisKind::OneWayAnova`]).
    OneWayAnova = 7,
    /// Two-way, three-way, or multifactor `N`-way ANOVA / REML ([`AnalysisKind::FactorialAnova`]).
    FactorialAnova = 8,
    /// Hierarchical nested *t*-test or nested one-way REML ANOVA ([`AnalysisKind::NestedComparison`]).
    NestedComparison = 9,
    /// Contingency, goodness-of-fit, diagnostic accuracy, kappa, or exact binomial test ([`AnalysisKind::Contingency`]).
    Contingency = 10,
    /// Kaplan–Meier survival curves or Cox proportional hazards regression ([`AnalysisKind::Survival`]).
    Survival = 11,
    /// Receiver Operating Characteristic curve and AUC analysis ([`AnalysisKind::RocCurve`]).
    RocCurve = 12,
    /// Multivariable linear, logistic, or Poisson generalized linear model ([`AnalysisKind::GeneralizedLinearModel`]).
    GeneralizedLinearModel = 13,
    /// PCA, correlation matrix, clustering, or Rubin multiple imputation ([`AnalysisKind::Multivariate`]).
    Multivariate = 14,
    /// Simple OLS, ANCOVA line comparison, or Model II Deming regression ([`AnalysisKind::LinearRegression`]).
    LinearRegression = 15,
    /// Nonlinear least-squares, Poisson deviance, Cauchy robust, or ROUT curve fitting ([`AnalysisKind::NonlinearRegression`]).
    NonlinearRegression = 16,
    /// Standalone FWER/FDR adjustment of a pre-computed column of *P* values ([`AnalysisKind::PValueStack`]).
    PValueStack = 17,
    /// Prospective statistical power, sample-size, and minimum-detectable-effect solver ([`AnalysisKind::PowerAnalysis`]).
    PowerAnalysis = 18,
    /// Standalone single-predictor binary logistic regression on `XY` tables ([`AnalysisKind::SimpleLogisticRegression`]).
    SimpleLogisticRegression = 19,
    /// Model-free XY spline (natural cubic, Akima, smoothing), LOWESS, and dense point-to-point curve fitting ([`AnalysisKind::FitSplineLowess`]).
    FitSplineLowess = 20,
    /// Standalone Levene / Brown–Forsythe homogeneity-of-variance test ([`AnalysisKind::LeveneTest`]).
    LeveneTest = 21,
    /// Standalone trapezoidal Area Under the Curve (AUC) analysis ([`AnalysisKind::AreaUnderCurve`]).
    AreaUnderCurve = 22,
    /// Preserved read-only imported result snapshot ([`AnalysisKind::ImportedSnapshot`]).
    ImportedSnapshot = 23,
    /// Per-row replicate summary statistics ([`AnalysisKind::RowStatistics`]).
    RowStatistics = 24,
    /// Row, column, or grand-total proportion/percentage reduction ([`AnalysisKind::FractionOfTotal`]).
    FractionOfTotal = 25,
    /// XY curve differentiation, cumulative integration, and smoothing ([`AnalysisKind::CurveCalculus`]).
    CurveCalculus = 26,
    /// Chained deterministic Monte Carlo simulation ([`AnalysisKind::MonteCarloSimulation`]).
    MonteCarloSimulation = 27,
    /// Standalone empirical frequency distribution & histogram binning ([`AnalysisKind::FrequencyDistribution`]).
    FrequencyDistribution = 28,
    /// General *k*-group one-way Analysis of Covariance ([`AnalysisKind::Ancova`]).
    Ancova = 29,
    /// One-way multivariate analysis of variance (MANOVA; [`AnalysisKind::Manova`]).
    Manova = 30,
    /// Competing-risks Aalen–Johansen cumulative incidence and Gray's *K*-sample test ([`AnalysisKind::CompetingRisks`]).
    CompetingRisks = 31,
    /// Stratified `2 × 2 × K` Cochran–Mantel–Haenszel contingency analysis ([`AnalysisKind::CochranMantelHaenszel`]).
    CochranMantelHaenszel = 32,
}

impl AnalysisKindId {
    /// Complete ordered list of every [`AnalysisKindId`] discriminant.
    pub const ALL: [Self; 33] = [
        Self::Transform,
        Self::DescriptiveStats,
        Self::OutlierDetection,
        Self::TwoGroupComparison,
        Self::BlandAltman,
        Self::MultipleRowTTests,
        Self::PassingBablok,
        Self::OneWayAnova,
        Self::FactorialAnova,
        Self::NestedComparison,
        Self::Contingency,
        Self::Survival,
        Self::RocCurve,
        Self::GeneralizedLinearModel,
        Self::Multivariate,
        Self::LinearRegression,
        Self::NonlinearRegression,
        Self::PValueStack,
        Self::PowerAnalysis,
        Self::SimpleLogisticRegression,
        Self::FitSplineLowess,
        Self::LeveneTest,
        Self::AreaUnderCurve,
        Self::ImportedSnapshot,
        Self::RowStatistics,
        Self::FractionOfTotal,
        Self::CurveCalculus,
        Self::MonteCarloSimulation,
        Self::FrequencyDistribution,
        Self::Ancova,
        Self::Manova,
        Self::CompetingRisks,
        Self::CochranMantelHaenszel,
    ];

    /// Total number of [`AnalysisKind`] variants registered in [`ALL_ANALYSIS_DESCRIPTORS`].
    pub const COUNT: usize = Self::ALL.len();

    /// Map any [`AnalysisKind`] value to its canonical [`AnalysisKindId`] discriminant.
    ///
    /// Uses an exhaustive `match` with zero wildcards so adding a new [`AnalysisKind`] variant
    /// fails compilation until wired into [`ALL_ANALYSIS_DESCRIPTORS`].
    #[must_use]
    pub const fn from_kind(kind: &AnalysisKind) -> Self {
        match kind {
            AnalysisKind::Transform(_) => Self::Transform,
            AnalysisKind::DescriptiveStats(_) => Self::DescriptiveStats,
            AnalysisKind::OutlierDetection(_) => Self::OutlierDetection,
            AnalysisKind::TwoGroupComparison(_) => Self::TwoGroupComparison,
            AnalysisKind::BlandAltman(_) => Self::BlandAltman,
            AnalysisKind::MultipleRowTTests(_) => Self::MultipleRowTTests,
            AnalysisKind::PassingBablok(_) => Self::PassingBablok,
            AnalysisKind::OneWayAnova(_) => Self::OneWayAnova,
            AnalysisKind::FactorialAnova(_) => Self::FactorialAnova,
            AnalysisKind::NestedComparison(_) => Self::NestedComparison,
            AnalysisKind::Contingency(_) => Self::Contingency,
            AnalysisKind::Survival(_) => Self::Survival,
            AnalysisKind::RocCurve(_) => Self::RocCurve,
            AnalysisKind::GeneralizedLinearModel(_) => Self::GeneralizedLinearModel,
            AnalysisKind::Multivariate(_) => Self::Multivariate,
            AnalysisKind::LinearRegression(_) => Self::LinearRegression,
            AnalysisKind::NonlinearRegression(_) => Self::NonlinearRegression,
            AnalysisKind::PValueStack(_) => Self::PValueStack,
            AnalysisKind::PowerAnalysis(_) => Self::PowerAnalysis,
            AnalysisKind::SimpleLogisticRegression(_) => Self::SimpleLogisticRegression,
            AnalysisKind::FitSplineLowess(_) => Self::FitSplineLowess,
            AnalysisKind::LeveneTest(_) => Self::LeveneTest,
            AnalysisKind::AreaUnderCurve(_) => Self::AreaUnderCurve,
            AnalysisKind::ImportedSnapshot(_) => Self::ImportedSnapshot,
            AnalysisKind::RowStatistics(_) => Self::RowStatistics,
            AnalysisKind::FractionOfTotal(_) => Self::FractionOfTotal,
            AnalysisKind::CurveCalculus(_) => Self::CurveCalculus,
            AnalysisKind::MonteCarloSimulation(_) => Self::MonteCarloSimulation,
            AnalysisKind::FrequencyDistribution(_) => Self::FrequencyDistribution,
            AnalysisKind::Ancova(_) => Self::Ancova,
            AnalysisKind::Manova(_) => Self::Manova,
            AnalysisKind::CompetingRisks(_) => Self::CompetingRisks,
            AnalysisKind::CochranMantelHaenszel(_) => Self::CochranMantelHaenszel,
        }
    }

    /// Return the static [`AnalysisKindDescriptor`] corresponding to this discriminant.
    ///
    /// Matches exhaustively with zero wildcards so every [`AnalysisKindId`] maps directly to its
    /// descriptor slot.
    #[must_use]
    pub const fn descriptor(self) -> &'static AnalysisKindDescriptor {
        match self {
            Self::Transform => &ALL_ANALYSIS_DESCRIPTORS[0],
            Self::DescriptiveStats => &ALL_ANALYSIS_DESCRIPTORS[1],
            Self::OutlierDetection => &ALL_ANALYSIS_DESCRIPTORS[2],
            Self::TwoGroupComparison => &ALL_ANALYSIS_DESCRIPTORS[3],
            Self::BlandAltman => &ALL_ANALYSIS_DESCRIPTORS[4],
            Self::MultipleRowTTests => &ALL_ANALYSIS_DESCRIPTORS[5],
            Self::PassingBablok => &ALL_ANALYSIS_DESCRIPTORS[6],
            Self::OneWayAnova => &ALL_ANALYSIS_DESCRIPTORS[7],
            Self::FactorialAnova => &ALL_ANALYSIS_DESCRIPTORS[8],
            Self::NestedComparison => &ALL_ANALYSIS_DESCRIPTORS[9],
            Self::Contingency => &ALL_ANALYSIS_DESCRIPTORS[10],
            Self::Survival => &ALL_ANALYSIS_DESCRIPTORS[11],
            Self::RocCurve => &ALL_ANALYSIS_DESCRIPTORS[12],
            Self::GeneralizedLinearModel => &ALL_ANALYSIS_DESCRIPTORS[13],
            Self::Multivariate => &ALL_ANALYSIS_DESCRIPTORS[14],
            Self::LinearRegression => &ALL_ANALYSIS_DESCRIPTORS[15],
            Self::NonlinearRegression => &ALL_ANALYSIS_DESCRIPTORS[16],
            Self::PValueStack => &ALL_ANALYSIS_DESCRIPTORS[17],
            Self::PowerAnalysis => &ALL_ANALYSIS_DESCRIPTORS[18],
            Self::SimpleLogisticRegression => &ALL_ANALYSIS_DESCRIPTORS[19],
            Self::FitSplineLowess => &ALL_ANALYSIS_DESCRIPTORS[20],
            Self::LeveneTest => &ALL_ANALYSIS_DESCRIPTORS[21],
            Self::AreaUnderCurve => &ALL_ANALYSIS_DESCRIPTORS[22],
            Self::ImportedSnapshot => &ALL_ANALYSIS_DESCRIPTORS[23],
            Self::RowStatistics => &ALL_ANALYSIS_DESCRIPTORS[24],
            Self::FractionOfTotal => &ALL_ANALYSIS_DESCRIPTORS[25],
            Self::CurveCalculus => &ALL_ANALYSIS_DESCRIPTORS[26],
            Self::MonteCarloSimulation => &ALL_ANALYSIS_DESCRIPTORS[27],
            Self::FrequencyDistribution => &ALL_ANALYSIS_DESCRIPTORS[28],
            Self::Ancova => &ALL_ANALYSIS_DESCRIPTORS[29],
            Self::Manova => &ALL_ANALYSIS_DESCRIPTORS[30],
            Self::CompetingRisks => &ALL_ANALYSIS_DESCRIPTORS[31],
            Self::CochranMantelHaenszel => &ALL_ANALYSIS_DESCRIPTORS[32],
        }
    }

    /// Canonical kebab-case slug for this analysis kind.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        self.descriptor().slug
    }

    /// Exact Rust / Serde variant name on [`AnalysisKind`] for this discriminant.
    #[must_use]
    pub const fn serde_variant(self) -> &'static str {
        self.descriptor().serde_variant
    }
}

/// High-level computation domain and engine command family owning an [`AnalysisKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnalysisDomainKind {
    /// Derived data-table transforms (`curvebook-transform`, `transform.run`).
    Transform,
    /// Biostatistics, hypothesis testing, survival, multivariate, and power (`curvebook-stats`, `stats.run`).
    Stats,
    /// Linear, Deming, and nonlinear curve regression (`curvebook-fit`, `fit.run`).
    Fit,
}

impl AnalysisDomainKind {
    /// Canonical lowercase domain identifier (`"transform"`, `"stats"`, or `"fit"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Transform => "transform",
            Self::Stats => "stats",
            Self::Fit => "fit",
        }
    }

    /// Default auto-generated `ResultSheet` ID prefix when a command omits `sheet_id`.
    #[must_use]
    pub const fn default_sheet_prefix(self) -> &'static str {
        match self {
            Self::Transform => "tr",
            Self::Stats => "stat",
            Self::Fit => "fit",
        }
    }

    /// Workspace L2 crate package name implementing this computation domain.
    #[must_use]
    pub const fn crate_name(self) -> &'static str {
        match self {
            Self::Transform => "curvebook-transform",
            Self::Stats => "curvebook-stats",
            Self::Fit => "curvebook-fit",
        }
    }
}

/// Reactive DAG recomputation routing strategy used by `curvebook-engine::dag`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnalysisRecomputeStrategy {
    /// Route through `curvebook_transform::execute_analysis_transform` with a `TransformContext`.
    Transform,
    /// Check [`AnalysisKind::is_compatible_with`] and route through `curvebook_stats::run_analysis`.
    Stats,
    /// Resolve linked `InfoSheet` overrides onto [`crate::PowerAnalysisSpec`] before running `curvebook_stats::run_analysis`.
    PowerWithInfoHooks,
    /// Validate/resolve `InfoSheet` constant hooks into `HookContext` and route through `curvebook_fit::execute_analysis`.
    Fit,
    /// Preserve an imported read-only result snapshot without running a CurveBook solver, transitioning `Imported -> ImportedStale` on upstream edits or missing sources.
    PreserveSnapshot,
    /// Orchestrate chained Monte Carlo iterations inside `curvebook-engine` (`L5`) over any downstream analysis.
    MonteCarloEngine,
}

impl AnalysisRecomputeStrategy {
    /// Canonical lowercase identifier for this DAG recomputation route.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Transform => "transform",
            Self::Stats => "stats",
            Self::PowerWithInfoHooks => "power_with_info_hooks",
            Self::Fit => "fit",
            Self::PreserveSnapshot => "preserve_snapshot",
            Self::MonteCarloEngine => "monte_carlo_engine",
        }
    }
}

/// Primary UI catalog grouping for interactive analysis pickers and inspectors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum AnalysisUiCategory {
    /// Derived data transformations (`transform`).
    Transform,
    /// One-way / column / univariate analyses (`column`).
    Column,
    /// Multi-factor / row-wise grouped analyses (`grouped`).
    Grouped,
    /// Continuous XY, linear, nonlinear, and method-comparison regression (`xy`).
    XyAndRegression,
    /// Time-to-event Kaplan–Meier and Cox proportional hazards (`survival`).
    Survival,
    /// Categorical contingency, proportion, and agreement analyses (`contingency`).
    Contingency,
    /// Multivariable GLM, PCA, correlation matrices, clustering, and multiple imputation (`multivariate`).
    Multivariate,
}

impl AnalysisUiCategory {
    /// All seven interactive UI analysis categories in canonical display order.
    pub const ALL: [Self; 7] =
        [Self::Transform, Self::Column, Self::Grouped, Self::XyAndRegression, Self::Survival, Self::Contingency, Self::Multivariate];

    /// Canonical lowercase category slug.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Transform => "transform",
            Self::Column => "column",
            Self::Grouped => "grouped",
            Self::XyAndRegression => "xy",
            Self::Survival => "survival",
            Self::Contingency => "contingency",
            Self::Multivariate => "multivariate",
        }
    }

    /// Neutral human-readable category header label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Transform => "Transform & Derive",
            Self::Column => "Column Analyses",
            Self::Grouped => "Grouped Analyses",
            Self::XyAndRegression => "XY & Regression",
            Self::Survival => "Survival Analyses",
            Self::Contingency => "Contingency",
            Self::Multivariate => "Multivariate & GLM",
        }
    }
}

/// Complete declarative metadata record for one [`AnalysisKind`] variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalysisKindDescriptor {
    /// Unit-enum discriminant identifying this [`AnalysisKind`] variant.
    pub id: AnalysisKindId,
    /// Canonical kebab-case slug matching documentation anchors (`#analysis-<slug>`, `#analysis-kind-<slug>`).
    pub slug: &'static str,
    /// Exact Rust / Serde variant name on [`AnalysisKind`].
    pub serde_variant: &'static str,
    /// Canonical human-readable title for documentation headings and registry tables.
    pub title: &'static str,
    /// Concise display label suitable for menus, inspector headers, and dialogs.
    pub short_label: &'static str,
    /// One-sentence scientific scope summary for documentation and catalog listings.
    pub description: &'static str,
    /// Owning engine/command domain (`Transform`, `Stats`, or `Fit`).
    pub domain: AnalysisDomainKind,
    /// Reactive DAG recomputation route used by `curvebook-engine::dag::recompute_result_sheet`.
    pub recompute_strategy: AnalysisRecomputeStrategy,
    /// Primary interactive UI category grouping.
    pub ui_category: AnalysisUiCategory,
    /// Input [`TableKind`] archetypes compatible with at least one configuration of this analysis kind.
    pub compatible_table_kinds: &'static [TableKind],
    /// Whether sub-method parameters restrict [`Self::compatible_table_kinds`] further
    /// (for example [`crate::ContingencyMethod`] rules on `PartsOfWhole` and `Column` tables).
    pub has_method_specific_table_rules: bool,
    /// Default canonical `snake_case` `kind` shorthand accepted by engine analysis commands.
    pub canonical_shorthand: &'static str,
    /// Complete ordered list of `kind` shorthand strings resolving to this variant in command handlers.
    pub shorthands: &'static [&'static str],
    /// Whether built-in `curvebook-fit` equation identifiers also resolve to this analysis kind.
    pub accepts_equation_id_shorthand: bool,
    /// Canonical `snake_case` top-level or nested parameter keys owned by this kind's specification structs.
    pub canonical_param_keys: &'static [&'static str],
    /// Whether this analysis kind carries a [`crate::MultiplicitySpec`] post-hoc / FDR configuration.
    pub supports_multiplicity: bool,
    /// Whether specifications of this kind can reference upstream `InfoSheet` or [`crate::HookSource`] constants.
    pub supports_info_hooks: bool,
    /// Whether `MultipleVariables` sources auto-populate `selected_data_sets` with numeric columns when empty.
    pub auto_selects_mv_numeric_columns: bool,
    /// Interactive UI `ANALYSIS_CATALOG` identifiers associated with this analysis kind.
    pub ui_catalog_ids: &'static [&'static str],
    /// Static manual section anchor ID (`analysis-<slug>`).
    pub docs_anchor: &'static str,
    /// Whether users and commands may create new analyses of this kind directly (`false` for import-only snapshots).
    pub user_creatable: bool,
}

impl AnalysisKindDescriptor {
    /// Return `true` when `table_kind` appears in [`Self::compatible_table_kinds`].
    ///
    /// Note that when [`Self::has_method_specific_table_rules`] is `true` (specifically
    /// [`AnalysisKindId::Contingency`]), callers with a concrete [`AnalysisKind`] instance should
    /// evaluate [`AnalysisKind::is_compatible_with`] to enforce sub-method constraints.
    #[must_use]
    pub const fn supports_table_kind(&self, table_kind: TableKind) -> bool {
        let mut rest = self.compatible_table_kinds;
        while let [head, tail @ ..] = rest {
            if table_kind_eq(*head, table_kind) {
                return true;
            }
            rest = tail;
        }
        false
    }

    /// Return `true` if `shorthand` matches one of [`Self::shorthands`] (trimmed, ASCII case-insensitive).
    #[must_use]
    pub fn accepts_shorthand(&self, shorthand: &str) -> bool {
        let norm = shorthand.trim();
        !norm.is_empty() && self.shorthands.iter().any(|candidate| candidate.eq_ignore_ascii_case(norm))
    }

    /// Return `true` if `key` is listed in [`Self::canonical_param_keys`].
    #[must_use]
    pub fn accepts_canonical_param_key(&self, key: &str) -> bool {
        self.canonical_param_keys.contains(&key)
    }

    /// Return `true` if `catalog_id` is listed in [`Self::ui_catalog_ids`].
    #[must_use]
    pub fn has_ui_catalog_id(&self, catalog_id: &str) -> bool {
        self.ui_catalog_ids.contains(&catalog_id)
    }
}
