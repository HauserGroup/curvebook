//! `ResultSheet` model: multi-tab statistical/regression outputs, unrounded *p*-values, profile-likelihood
//! `CiBound` endpoints (`Finite` | `Open`), hookable scalar outputs, live pairwise comparison
//! records, fitted curve overlays, and plain-language `ChecklistItem` diagnostics
//! (`docs/architecture.md`, `docs/implementation/statistics-implementation.md` §6, `docs/implementation/curve-fitting-implementation.md` §2).

mod accounting;
mod comparison_cells;
mod error_code;
mod membership;
mod provenance;
mod residuals;
mod scope;
#[cfg(test)]
mod validate_tests;

pub use accounting::{ObservationAccounting, ObservationAccountingKind, PairedObservationAccounting};
pub use comparison_cells::ComparisonCell;
pub use error_code::{ErrorCategory, ErrorCode};
pub use membership::{
    CountingUnit, MembershipDiff, MembershipIdentityState, MembershipMismatch, MembershipResultState, ResolvedMembership, table_is_summary_only,
};
pub use provenance::ProducerRevision;
pub use residuals::{QqReferenceLineMode, ResidualDefinition, ResidualDiagnosticRow, ResidualKind, ResidualNormalityCalibration, ResidualScale};
pub use scope::{analysis_uses_xy_x, analyzed_column_indices, count_excluded_cells_scoped, resolve_result_excluded_cell_count};

use curvebook_palette::Rgba8;

use crate::analysis::{AnalysisKind, AnalysisSpec};
use crate::error::{DocError, validate_title};
use crate::ids::{FloatingNote, SheetId, SheetOrigin};
use crate::links::DataSheet;

/// Maximum number of [`ResultTab`] tables allowed on a single [`ResultSheet`].
pub const MAX_RESULT_TABS: usize = 256;

/// Maximum number of rows (or row labels) allowed in a single [`ResultTab`].
pub const MAX_RESULT_TAB_ROWS: usize = crate::error::MAX_ROWS;

/// Maximum number of column headers allowed in a single [`ResultTab`].
pub const MAX_RESULT_TAB_COLUMNS: usize = 4_096;

/// Maximum number of footnotes allowed on a single [`ResultTab`].
pub const MAX_RESULT_TAB_FOOTNOTES: usize = 1_024;

/// Maximum number of [`ResultScalarEntry`] items allowed on a single [`ResultSheet`].
pub const MAX_RESULT_SCALARS: usize = 100_000;

/// Maximum number of [`ResultCellDetail`] items allowed on a single [`ResultSheet`].
pub const MAX_RESULT_CELL_DETAILS: usize = 500_000;

/// Maximum number of [`PairwiseComparisonRecord`] items allowed on a single [`ResultSheet`].
pub const MAX_RESULT_PAIRWISE_COMPARISONS: usize = 200_000;

/// Maximum number of [`FittedCurveOverlay`] entries allowed on a single [`ResultSheet`].
pub const MAX_RESULT_FITTED_CURVES: usize = 1_024;

/// Maximum number of points allowed in a single [`FittedCurveOverlay`].
pub const MAX_RESULT_CURVE_POINTS: usize = 200_000;

/// Maximum number of [`crate::SourceCellId`] entries in `eliminated_outliers`.
pub const MAX_RESULT_ELIMINATED_OUTLIERS: usize = 500_000;

/// Maximum number of [`ChecklistItem`] entries allowed on a single [`ResultSheet`].
pub const MAX_RESULT_CHECKLIST_ITEMS: usize = 4_096;

/// Provenance distinguishing natively computed results from read-only snapshots imported from
/// external file formats.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ResultProvenance {
    /// Result is computed (or pending computation) by CurveBook's own analysis engines.
    #[default]
    Computed,
    /// Result is a preserved read-only snapshot imported from an external file and not computed by CurveBook.
    Imported {
        /// Lowercase source format identifier (for example `"pzfx"` or `"external_archive"`).
        source_format: String,
        /// Human-readable original analysis kind label from the source file.
        original_kind_label: String,
        /// Plain-language explanation of why this result was imported as a snapshot rather than natively recomputed.
        reason: String,
    },
}

impl ResultProvenance {
    /// Return `true` when this result originated as an external imported snapshot rather than a CurveBook computation.
    #[must_use]
    pub const fn is_imported(&self) -> bool {
        matches!(self, Self::Imported { .. })
    }

    /// Validate string bounds and non-empty format tag on imported provenance metadata.
    pub fn validate(&self) -> Result<(), DocError> {
        if let Self::Imported { source_format, original_kind_label, reason } = self {
            if source_format.trim().is_empty() {
                return Err(DocError::EmptyIdentifier);
            }
            validate_title(source_format)?;
            validate_title(original_kind_label)?;
            validate_title(reason)?;
        }
        Ok(())
    }
}

/// Recalculation status of a [`ResultSheet`] inside `curvebook-engine`'s reactive DAG.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ResultStatus {
    /// Upstream inputs or [`AnalysisSpec`] parameters changed and recalculation is pending.
    #[default]
    Dirty,
    /// `tabs`, `scalars`, `pairwise_comparisons`, `fitted_curves`, and `checklist` reflect the latest upstream state.
    UpToDate,
    /// Preserved read-only snapshot imported from an external format whose upstream source (if linked) has not been edited since import.
    Imported,
    /// Preserved read-only imported snapshot whose upstream source table was edited or removed after import; cached tabs remain inspectable as a stale snapshot.
    ImportedStale,
    /// Frozen computed result snapshot whose upstream source table or dependency was edited or removed while frozen; cached outputs remain inspectable until unfrozen.
    FrozenStale,
    /// Most recent recalculation failed; [`ResultSheet::lookup_scalar`] returns `None` while failed so stale values never propagate through hooks.
    Failed {
        /// Machine-readable failure classification.
        code: ErrorCode,
        /// Human-readable diagnostic message explaining why the analysis failed.
        message: String,
    },
}

/// Confidence-interval endpoint supporting unbounded profile-likelihood plateaus (`CiBound::Open`)
/// and uncomputed intervals (`CiBound::Unavailable`); see
/// `docs/implementation/curve-fitting-implementation.md` §2.2.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum CiBound {
    /// Resolved finite endpoint in the parameter's or effect size's native scale.
    Finite(f64),
    /// Profile-likelihood or survival bound threshold was not crossed within the identifiable search domain (open / unbounded interval).
    Open,
    /// Confidence interval could not be computed (for example `DF = 0`, robust Cauchy, or singular covariance).
    Unavailable,
}

/// Typed cell inside a [`ResultTab`].
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum ResultCell {
    /// Blank table cell (not applicable or suppressed entry).
    #[default]
    Empty,
    /// Scalar floating-point estimate, test statistic, ratio, or fractional degrees of freedom.
    Number {
        /// Numeric value in the row/column's reported scale (guaranteed finite after result sanitization; non-identifiable values use `Empty` or `Text` rather than `NaN`).
        value: f64,
        /// Optional diagnostic prefix such as `"~"` on ambiguous nonlinear parameters.
        prefix: Option<String>,
        /// Optional physical or percentage unit suffix (for example `"%"` or `"nM"`), or `None` when dimensionless.
        units: Option<String>,
    },
    /// Exact integer count, sample size *N*, discrete rank, or integer degrees of freedom.
    ///
    /// Formatted verbatim in base 10 without significant-digit rounding or scientific notation.
    Integer(i64),
    /// Two-sided confidence interval at the owning [`AnalysisSpec::confidence_level`].
    ConfidenceInterval {
        /// Lower confidence bound (`CiBound::Open` when unbounded on the left).
        lower: CiBound,
        /// Upper confidence bound (`CiBound::Open` when unbounded on the right).
        upper: CiBound,
    },
    /// Stores the exact unrounded `raw` probability alongside display strings.
    PValue {
        /// Unrounded probability `p` (or multiplicity-adjusted *p* / FDR *q*) in `[0.0, 1.0]`.
        raw: f64,
        /// Pre-formatted publication string rendered via [`AnalysisSpec::p_value_format`] (for example `"< 0.0001"` or `".002"`).
        formatted: String,
        /// Significance summary token (`"ns"`, `"*"`, `"**"`, `"***"`, or `"****"`) under [`AnalysisSpec::p_value_format`].
        stars: String,
    },
    /// Plain-text label, conclusion, CLD letter group, or categorical note.
    Text(String),
    /// Logical pass/fail or significance flag (`true` / `false`).
    Boolean(bool),
}

impl ResultCell {
    /// Returns the numeric scalar value of a [`ResultCell::Number`] or [`ResultCell::Integer`] cell.
    #[must_use]
    pub const fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number { value, .. } => Some(*value),
            Self::Integer(n) => Some(*n as f64),
            Self::Empty | Self::ConfidenceInterval { .. } | Self::PValue { .. } | Self::Text(_) | Self::Boolean(_) => None,
        }
    }

    /// Returns the exact integer value when the cell is [`ResultCell::Integer`].
    #[must_use]
    pub const fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Integer(n) => Some(*n),
            Self::Empty | Self::Number { .. } | Self::ConfidenceInterval { .. } | Self::PValue { .. } | Self::Text(_) | Self::Boolean(_) => None,
        }
    }
}

/// Semantic category of a sub-tab inside a [`ResultSheet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ResultTabKind {
    /// Primary test summary, omnibus statistics, or effect-size overview.
    #[default]
    MainSummary,
    /// Sum-of-squares, degrees-of-freedom, mean-square, *F*, and *p* decomposition table.
    AnovaTable,
    /// Post-hoc pairwise or vs-control multiplicity-adjusted comparison table (with optional CLD letters).
    MultipleComparisons,
    /// Regression parameter estimates, standard errors, confidence intervals, and identifiability notes.
    ParametersAndConfidenceIntervals,
    /// Nested extra-sum-of-squares *F*, likelihood-ratio, or Burnham–Anderson AICc model comparison table.
    ModelComparison,
    /// Observation-level fitted values, raw/weighted/studentized residuals, and outlier audit flags.
    Residuals,
    /// Per-group or per-column sample sizes, means, SDs, SEMs, medians, quartiles, and CIs.
    DescriptiveSummary,
    /// Inverse (`X` from `Y`) or forward (`Y` from `X`) calibration/standard-curve interpolations with CIs.
    InterpolatedUnknowns,
    /// Sampled `(X, Y)` curve coordinates and optional confidence/prediction band envelopes.
    CurveCoordinates,
    /// Kaplan–Meier subject counts remaining at risk across follow-up time landmarks.
    NumberAtRisk,
    /// Normality, homoscedasticity, collinearity (VIF), sphericity, or convergence diagnostic summary.
    Diagnostics,
    /// Parameter variance–covariance or correlation matrix from linear/nonlinear/GLM estimation.
    CovarianceMatrix,
    /// Theoretical normal quantiles paired with observed/residual values for Q–Q plotting.
    NormalQq,
    /// Breslow baseline survival schedule `S_0(t)` and cumulative hazard `H_0(t)` for Cox PH models.
    BaselineSurvival,
    /// Complementary log-log `ln(-ln S(t))` vs `ln(t)` coordinates for proportional-hazards visual checks.
    LogMinusLog,
}

/// Single tabular view within a [`ResultSheet`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResultTab {
    /// Stable tab identifier within `ResultSheet::tabs` (used by embedded result-table annotations on graphs and layouts).
    pub id: String,
    /// User-facing tab header title.
    pub title: String,
    /// Semantic role of the tab for automated UI/graph inspection.
    pub kind: ResultTabKind,
    /// Column header titles (`rows[r].len() == column_headers.len()`).
    pub column_headers: Vec<String>,
    /// Row stub labels (`row_labels.len() == rows.len()`).
    pub row_labels: Vec<String>,
    /// Row-major matrix of typed [`ResultCell`] entries.
    pub rows: Vec<Vec<ResultCell>>,
    /// Plain-text methodological notes, df/adjustment conventions, and filtering disclosures rendered beneath the table.
    pub footnotes: Vec<String>,
}

/// Named scalar published by a [`ResultSheet`] for constant hooking (`{{result:fit-1:EC50}}`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResultScalarEntry {
    /// Canonical parameter or statistic key matched case-insensitively by [`ResultSheet::lookup_scalar`] (for example `"t"`, `"df"`, `"p"`, `"LogEC50"`, or `"AUC"`).
    pub key: String,
    /// Zero-based upstream data-set index when the scalar is series-specific; `None` for omnibus or whole-table scalars.
    pub data_set_index: Option<usize>,
    /// Finite unrounded numeric value in the reported quantity's native units.
    pub value: f64,
    /// Optional physical or percentage unit string; `None` when dimensionless or inherited from the source axis.
    pub units: Option<String>,
}

/// Pairwise group comparison record consumed by live significance brackets on [`crate::GraphSpec`]
/// (`docs/implementation/graphing-and-layouts.md` §4).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PairwiseComparisonRecord {
    /// Zero-based index of the first compared group or column on the plotted categorical axis.
    pub group_a: usize,
    /// Zero-based index of the second compared group or column on the plotted categorical axis.
    pub group_b: usize,
    /// Display label of `group_a`.
    pub label_a: String,
    /// Display label of `group_b`.
    pub label_b: String,
    /// Point estimate of the contrast (`mean_a - mean_b`, Hodges–Lehmann shift, log-rank ratio, etc.); `None` for omnibus/rank procedures that do not define an additive location contrast.
    pub estimate_diff: Option<f64>,
    /// Exact unrounded adjusted *p*-value (FWER/unadjusted, `is_fdr_q == false`) or *q*-value (FDR procedures such as Benjamini–Hochberg, Benjamini–Krieger–Yekutieli, or Benjamini–Yekutieli, `is_fdr_q == true`) in `[0.0, 1.0]`.
    pub raw_p_or_q: f64,
    /// `true` when `raw_p_or_q` is an FDR *q*-value compared against `fdr_q`, `false` when it is an unadjusted or FWER-adjusted *p*-value compared against `alpha = 1 - confidence_level`.
    pub is_fdr_q: bool,
    /// `true` when the comparison crosses the configured family-wise `alpha` or FDR `Q` threshold.
    pub significant: bool,
    /// Lower bound of the contrast confidence interval from the producing analysis, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci_lower: Option<f64>,
    /// Upper bound of the contrast confidence interval from the producing analysis, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci_upper: Option<f64>,
    /// Coverage semantics of `[ci_lower, ci_upper]` (simultaneous, marginal, or omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci_coverage: Option<crate::IntervalCoverage>,
    /// Standard error of `estimate_diff` from the producing analysis, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard_error: Option<f64>,
}

impl PairwiseComparisonRecord {
    /// Return the finite confidence interval `(lower, upper)` when both bounds are present and ordered.
    #[must_use]
    pub fn interval(&self) -> Option<(f64, f64)> {
        let (lo, hi) = (self.ci_lower?, self.ci_upper?);
        (lo.is_finite() && hi.is_finite() && lo < hi).then_some((lo, hi))
    }
}

/// Sampled curve coordinate plus optional confidence and prediction band bounds for `curvebook-chart`.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CurveSamplePoint {
    /// Independent variable coordinate in data-space *X* units.
    pub x: f64,
    /// Fitted curve, survival step, or ROC sensitivity coordinate in data-space *Y* units.
    pub y: f64,
    /// Lower two-sided confidence band bound at [`AnalysisSpec::confidence_level`]; `None` when bands are disabled or not identifiable at `x`.
    pub ci_lower: Option<f64>,
    /// Upper two-sided confidence band bound at [`AnalysisSpec::confidence_level`]; `None` when bands are disabled or not identifiable at `x`.
    pub ci_upper: Option<f64>,
    /// Lower two-sided single-observation prediction band bound at [`AnalysisSpec::confidence_level`]; `None` when prediction bands are disabled or undefined for the model family.
    pub pred_lower: Option<f64>,
    /// Upper two-sided single-observation prediction band bound at [`AnalysisSpec::confidence_level`]; `None` when prediction bands are disabled or undefined for the model family.
    pub pred_upper: Option<f64>,
}

/// Evaluated regression curve overlay associated with a data set on an upstream `DataSheet`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FittedCurveOverlay {
    /// Zero-based data-set column index on the upstream [`DataSheet`].
    pub data_set_index: usize,
    /// Canonical built-in equation ID (for example `"log_agonist_vs_response_4pl"`), `"linear"`, `"deming"`, or `"custom_dsl"`.
    pub equation_id: String,
    /// `true` when the regression solver converged cleanly for this series.
    pub converged: bool,
    /// `true` when the Jacobian/covariance was numerically rank-deficient (`HitAmbiguous` in Motulsky & Christopoulos 2004; rendered with a dashed warning stroke when plotted).
    pub ambiguous: bool,
    /// Ordered sequence of evaluated `(x, y)` coordinates and optional band envelopes across the plotted domain.
    pub points: Vec<CurveSamplePoint>,
}

/// Recommended non-destructive alternative statistical method for a violated assumption (`QOL-7` / `C2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum RemediationKind {
    /// Unpaired Welch *t*-test with Welch–Satterthwaite degrees of freedom (Welch 1947; recommended when equal-variance assumptions fail between two groups).
    WelchT,
    /// Exact/asymptotic Mann–Whitney *U* rank-sum test (Mann & Whitney 1947; recommended when unpaired normality fails).
    MannWhitneyU,
    /// Paired Wilcoxon signed-rank test (Wilcoxon 1945; Pratt 1959; recommended when paired differences violate normality).
    WilcoxonSignedRank,
    /// One-sample Wilcoxon signed-rank test against a hypothetical median (recommended when one-sample normality fails).
    OneSampleWilcoxon,
    /// Brown–Forsythe and Welch heteroscedastic one-way ANOVA (Brown & Forsythe 1974; Welch 1951; recommended when homoscedasticity fails across `>= 3` groups).
    WelchAnova,
    /// Kruskal–Wallis one-way rank ANOVA (Kruskal & Wallis 1952; recommended when normality fails across `>= 3` independent groups).
    KruskalWallis,
    /// Friedman nonparametric repeated-measures rank test (Friedman 1937; recommended when repeated-measures normality fails).
    Friedman,
}

impl RemediationKind {
    /// Complete ordered list of all canonical [`RemediationKind`] variants.
    pub const ALL: [Self; 7] =
        [Self::WelchT, Self::MannWhitneyU, Self::WilcoxonSignedRank, Self::OneSampleWilcoxon, Self::WelchAnova, Self::KruskalWallis, Self::Friedman];

    /// Canonical serde variant name for JSON schema generation.
    #[must_use]
    pub const fn serde_name(self) -> &'static str {
        match self {
            Self::WelchT => "WelchT",
            Self::MannWhitneyU => "MannWhitneyU",
            Self::WilcoxonSignedRank => "WilcoxonSignedRank",
            Self::OneSampleWilcoxon => "OneSampleWilcoxon",
            Self::WelchAnova => "WelchAnova",
            Self::KruskalWallis => "KruskalWallis",
            Self::Friedman => "Friedman",
        }
    }

    /// Engine shorthand identifier accepted by `analysis.run` / `stats.run`.
    #[must_use]
    pub const fn engine_kind(self) -> &'static str {
        match self {
            Self::WelchT => "welch_t",
            Self::MannWhitneyU => "mann_whitney",
            Self::WilcoxonSignedRank => "wilcoxon",
            Self::OneSampleWilcoxon => "one_sample_wilcoxon",
            Self::WelchAnova => "welch_anova",
            Self::KruskalWallis => "kruskal_wallis",
            Self::Friedman => "friedman",
        }
    }

    /// Short human-readable label for the sibling remediation analysis.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WelchT => "Welch's t test",
            Self::MannWhitneyU => "Mann-Whitney U test",
            Self::WilcoxonSignedRank => "Wilcoxon matched-pairs test",
            Self::OneSampleWilcoxon => "One-sample Wilcoxon test",
            Self::WelchAnova => "Brown-Forsythe & Welch ANOVA",
            Self::KruskalWallis => "Kruskal-Wallis test",
            Self::Friedman => "Friedman test",
        }
    }
}

/// Severity status of an assumption check in [`ChecklistItem`] (`docs/implementation/statistics-implementation.md` §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ChecklistStatus {
    /// Legacy status retained solely for deserializing reopened projects saved by earlier releases.
    ///
    /// Newly calculated results MUST emit [`ChecklistStatus::Info`] instead of `Pass` so non-rejecting
    /// assumption checks are never presented as confirming an assumption (`docs/statistical-philosophy.md`
    /// `SP7.3`, decision 17).
    Pass,
    /// Mild departure, low sample size, or borderline diagnostic warranting inspection.
    Warn,
    /// Tested assumption was clearly violated (often paired with a [`ChecklistItem::remediation`] suggestion).
    Violated,
    /// Informational disclosure, including an assumption test that detected no violation.
    Info,
}

/// Plain-language statistical assumption diagnostic attached to a [`ResultSheet`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChecklistItem {
    /// Short name of the assumption or data-hygiene check (for example `"Normality of residuals"` or `"Homogeneity of variances"`).
    pub assumption: String,
    /// Informational/warning/violation severity badge (or legacy [`ChecklistStatus::Pass`] on reopened sheets).
    pub status: ChecklistStatus,
    /// Formatted test statistic and *p*-value backing the check (for example `"Shapiro-Wilk W = 0.912, p = 0.018"`); `None` for non-quantitative informational notes.
    pub diagnostic_metric: Option<String>,
    /// Plain-language interpretation of what the check found and how it affects inference.
    pub explanation: String,
    /// Optional non-destructive sibling test that can be spawned in one action when an assumption is [`ChecklistStatus::Warn`] or [`ChecklistStatus::Violated`]; `None` when no automated alternative applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remediation: Option<RemediationKind>,
}

/// Cell-level diagnostic metadata attached to a coordinate in [`ResultSheet::tabs`]
/// (e.g. preserving raw unstable solver iterates for tooltips and JSON inspection without
/// leaking unidentifiable values into [`ResultSheet::scalars`]).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResultCellDetail {
    /// Identifier of the target [`ResultTab`] (e.g. `"nonlinear_parameters"`).
    pub tab_id: String,
    /// Zero-based row index inside `tab.rows`.
    pub row: usize,
    /// Zero-based column index inside `tab.rows[row]`.
    pub col: usize,
    /// Optional finite numeric raw solver iterate behind a masked `"Unstable"` cell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_value: Option<f64>,
    /// Human-readable detail string for hover tooltips, Inspect Details, and JSON export.
    pub detail: String,
}

/// Maximum number of pre-evaluated bootstrap sampling distributions stored per [`ResultSheet`].
pub const MAX_RESULT_BOOTSTRAP_DISTRIBUTIONS: usize = 64;
/// Maximum number of `(value, normalized_density)` sample points stored per [`ResultBootstrapDistribution`].
pub const MAX_BOOTSTRAP_DENSITY_POINTS: usize = 128;

/// Pre-evaluated bootstrap sampling distribution and CI cached on a [`ResultSheet`] for fast
/// [`crate::DiagnosticPlotKind::EstimationPlot`] rendering (`R26.7`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResultBootstrapDistribution {
    /// Metric identifier (`"mean_diff"`, `"median_diff"`, `"hedges_g"`, `"cliffs_delta"`, or `"geom_ratio"`).
    pub metric: String,
    /// Point estimate evaluated on the observed sample.
    pub estimate: f64,
    /// Lower endpoint of the bootstrap confidence interval.
    pub lower: f64,
    /// Upper endpoint of the bootstrap confidence interval.
    pub upper: f64,
    /// Bootstrap standard error.
    pub bootstrap_se: f64,
    /// Nominal confidence percentage (for example `95.0`).
    pub confidence_percent: f64,
    /// Number of bootstrap resamples `B`.
    pub resamples: u32,
    /// Deterministic RNG seed used to generate this distribution.
    pub seed: u64,
    /// Bootstrap CI method (`Bca` or `Percentile`).
    pub method: crate::analysis::BootstrapCiMethod,
    /// Compact normalized `(value, density)` pairs with peak density scaled to `1.0`.
    pub density_points: Vec<(f64, f64)>,
    /// Minimum finite bootstrap replicate.
    pub support_min: f64,
    /// Maximum finite bootstrap replicate.
    pub support_max: f64,
}

/// Structured runtime *P*-value calculation method recorded on [`ResultSheet`] for tests
/// whose *P*-value algorithm can vary or fall back at runtime (`R28.20`).
///
/// Fixed-method tests leave `ResultSheet::p_value_method` as `None` (omitted from serialization)
/// to avoid unnecessary schema/golden churn.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuntimePValueMethod {
    /// Exact conditional permutation / rank-sum / Spearman / Kruskal–Wallis distribution.
    ExactConditionalPermutation,
    /// Exact Wilcoxon signed-rank distribution.
    ExactSignedRank,
    /// Exact two-sample Smirnov distribution (Kolmogorov–Smirnov).
    ExactSmirnov,
    /// Exact 2x2 Fisher hypergeometric distribution.
    ExactHypergeometric,
    /// Exact complete permutation enumeration with recorded split count (e.g., Brunner–Munzel).
    ExactPermutation {
        /// Total exact splits evaluated.
        evaluations: u64,
    },
    /// Seeded Monte Carlo permutation approximation (e.g., Brunner–Munzel, R×C Freeman–Halton Fisher).
    MonteCarloPermutation {
        /// Number of Monte Carlo draws evaluated.
        evaluations: u64,
        /// Optional explicit RNG seed when user-specified or recorded.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed: Option<u64>,
    },
    /// Tie-corrected asymptotic normal (*z*) approximation.
    AsymptoticNormal,
    /// Asymptotic chi-square approximation (e.g., Kruskal–Wallis `chi-square(k - 1)`).
    AsymptoticChiSquare,
    /// Asymptotic Kolmogorov distribution (two-sample KS).
    AsymptoticKolmogorov,
    /// Asymptotic Student-*t* approximation (e.g., Spearman `n - 2` df).
    AsymptoticStudentT,
    /// Satterthwaite Student-*t* approximation (Brunner–Munzel).
    SatterthwaiteT,
    /// DeLong (1988) *z*-test against AUC = 0.5 (ROC).
    DeLongZ,
    /// Hanley–McNeil (1982) *z*-test against AUC = 0.5 (ROC).
    HanleyMcNeilZ,
    /// Newcombe (2006) score test at AUC = 0.5 (ROC).
    NewcombeScore,
    /// Exact Mann–Whitney rank test fallback for ROC AUC = 0.5.
    ExactMannWhitneyRank,
    /// Asymptotic Mann–Whitney rank test fallback for ROC AUC = 0.5.
    AsymptoticMannWhitneyRank,
    /// Matrix analysis where some pairs used exact permutation and others used asymptotic approximation.
    MixedExactAndAsymptotic,
}

/// Complete output node produced by running an [`AnalysisSpec`].
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ResultSheet {
    /// Project-unique sheet identifier (matches `analysis.id`).
    pub id: SheetId,
    /// Persisted [`AnalysisSpec`] configuration that produced (or will produce) this result sheet.
    pub analysis: AnalysisSpec,
    /// Current reactive recalculation state (`Dirty`, `UpToDate`, `Imported`, `ImportedStale`, `FrozenStale`, or `Failed`).
    pub status: ResultStatus,
    /// When `true`, pauses reactive DAG recalculation and locks this result sheet as a read-only snapshot (`R34.14`).
    #[serde(default)]
    pub frozen: bool,
    /// Whether this result was computed natively by CurveBook or preserved as an imported read-only snapshot.
    #[serde(default)]
    pub provenance: ResultProvenance,
    /// Present when this result is a derived data transform (`Transform`, `Normalize`, `Transpose`,
    /// `Simulate`) that can feed downstream statistical analyses, curve fits, and graphs; `None` for terminal statistical/regression result sheets.
    pub analyzable_data: Option<DataSheet>,
    /// Ordered tabular output views (`MainSummary`, `AnovaTable`, `MultipleComparisons`, `Residuals`, etc.).
    pub tabs: crate::SharedVec<ResultTab>,
    /// Machine-readable scalar outputs addressable via [`Self::lookup_scalar`] and `{{result:...}}` hooks.
    pub scalars: Vec<ResultScalarEntry>,
    /// Pairwise comparison records consumed by live significance brackets and compact letter displays on graphs.
    pub pairwise_comparisons: Vec<PairwiseComparisonRecord>,
    /// Source-table cell of each group number in `pairwise_comparisons` that stands for one cell of a
    /// Grouped table; empty for other comparisons.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comparison_cells: Vec<ComparisonCell>,
    /// Sampled regression, survival, or ROC curves with optional confidence/prediction bands for graph overlays.
    pub fitted_curves: crate::SharedVec<FittedCurveOverlay>,
    /// Source observations excluded by ROUT when fitting the curves in this result.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub eliminated_outliers: Vec<crate::SourceCellId>,
    /// Plain-language assumption and data-hygiene diagnostics.
    pub checklist: Vec<ChecklistItem>,
    /// Optional per-cell diagnostic metadata (such as raw iterates behind `"Unstable"` cells).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cell_details: Vec<ResultCellDetail>,
    /// Structured observation accounting recorded by the analysis (analyzed units, omitted rows
    /// by reason, ignored non-numeric cells, and excluded cells in scope); `None` when not recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation_accounting: Option<ObservationAccounting>,
    /// Structured runtime *P*-value calculation method for analyses whose *P*-value algorithm
    /// can vary or fall back at runtime; `None` for fixed-method analyses or when not computed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p_value_method: Option<RuntimePValueMethod>,
    /// Build provenance recorded **only** on successful native calculation (`R39.34`).
    ///
    /// Preserved verbatim across open/save when unknown (`None`), imported, or frozen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub producer_revision: Option<ProducerRevision>,
    /// Model-specific residual definition, scale, identity, and normality-calibration regime (`SC-A5.1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residual_definition: Option<ResidualDefinition>,
    /// Pre-evaluated bootstrap sampling distributions cached for instant estimation-plot rendering (`R26.7`).
    #[serde(default, skip_serializing_if = "crate::SharedVec::is_empty")]
    pub bootstrap_distributions: crate::SharedVec<ResultBootstrapDistribution>,
    /// Sticky-note callouts attached to this result sheet.
    pub floating_notes: Vec<FloatingNote>,
    /// Optional navigator color swatch; `None` uses no color badge.
    pub color_tag: Option<Rgba8>,
    /// Optional external import/merge origin metadata; `None` for natively authored sheets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<SheetOrigin>,
}

impl ResultSheet {
    fn with_status_and_provenance(analysis: AnalysisSpec, status: ResultStatus, provenance: ResultProvenance) -> Self {
        Self {
            id: analysis.id.clone(),
            analysis,
            status,
            frozen: false,
            provenance,
            analyzable_data: None,
            tabs: crate::SharedVec::new(),
            scalars: Vec::new(),
            pairwise_comparisons: Vec::new(),
            comparison_cells: Vec::new(),
            fitted_curves: crate::SharedVec::new(),
            eliminated_outliers: Vec::new(),
            checklist: Vec::new(),
            cell_details: Vec::new(),
            observation_accounting: None,
            p_value_method: None,
            producer_revision: None,
            residual_definition: None,
            bootstrap_distributions: crate::SharedVec::new(),
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        }
    }

    /// Construct an initially [`ResultStatus::Dirty`] empty `ResultSheet` wrapping `analysis`, rejecting empty or oversized IDs and invalid specs.
    pub fn new(analysis: AnalysisSpec) -> Result<Self, DocError> {
        analysis.id.validate_non_empty_bounded()?;
        analysis.validate_structural()?;
        if matches!(analysis.kind, AnalysisKind::ImportedSnapshot(_)) {
            return Err(DocError::InvalidResultSheet { reason: "ImportedSnapshot analysis requires ResultSheet::new_imported" });
        }
        Ok(Self::with_status_and_provenance(analysis, ResultStatus::Dirty, ResultProvenance::Computed))
    }

    /// Sort `cell_details` by `(tab_id, row, col)` so [`Self::cell_detail`] resolves in `O(log D)`.
    pub fn sort_cell_details(&mut self) {
        self.cell_details.sort_by(|a, b| a.tab_id.cmp(&b.tab_id).then_with(|| a.row.cmp(&b.row)).then_with(|| a.col.cmp(&b.col)));
    }

    /// Clear every computed output payload on this result sheet while preserving sheet identity,
    /// analysis configuration, status, provenance, and user-authored annotations (`floating_notes`,
    /// `color_tag`, `origin`).
    ///
    /// Uses exhaustive destructuring so adding any future field to [`ResultSheet`] forces an
    /// explicit decision here at compile time.
    pub fn clear_computed_outputs(&mut self) {
        let Self {
            id: _,
            analysis: _,
            status: _,
            frozen: _,
            provenance: _,
            analyzable_data,
            tabs,
            scalars,
            pairwise_comparisons,
            comparison_cells,
            fitted_curves,
            eliminated_outliers,
            checklist,
            cell_details,
            observation_accounting,
            p_value_method,
            producer_revision,
            residual_definition,
            bootstrap_distributions,
            floating_notes: _,
            color_tag: _,
            origin: _,
        } = self;
        *analyzable_data = None;
        tabs.clear();
        scalars.clear();
        pairwise_comparisons.clear();
        comparison_cells.clear();
        fitted_curves.clear();
        eliminated_outliers.clear();
        checklist.clear();
        cell_details.clear();
        *observation_accounting = None;
        *p_value_method = None;
        *producer_revision = None;
        *residual_definition = None;
        bootstrap_distributions.clear();
    }

    /// Look up attached diagnostic metadata for `(tab_id, row, col)` if present in `O(log D)` time.
    ///
    /// Requires `cell_details` to be sorted by `(tab_id, row, col)` via [`Self::sort_cell_details`],
    /// which deserialization and engine recalculation maintain automatically.
    #[must_use]
    pub fn cell_detail(&self, tab_id: &str, row: usize, col: usize) -> Option<&ResultCellDetail> {
        if self.cell_details.is_empty() {
            return None;
        }
        self.cell_details
            .binary_search_by(|d| d.tab_id.as_str().cmp(tab_id).then_with(|| d.row.cmp(&row)).then_with(|| d.col.cmp(&col)))
            .ok()
            .and_then(|idx| self.cell_details.get(idx))
    }

    /// Construct an imported read-only [`ResultSheet`] with [`ResultStatus::Imported`] and [`ResultProvenance::Imported`].
    pub fn new_imported(
        analysis: AnalysisSpec,
        source_format: impl Into<String>,
        original_kind_label: impl Into<String>,
        reason: impl Into<String>,
    ) -> Result<Self, DocError> {
        let sheet = Self::with_status_and_provenance(
            analysis,
            ResultStatus::Imported,
            ResultProvenance::Imported {
                source_format: source_format.into(),
                original_kind_label: original_kind_label.into(),
                reason: reason.into(),
            },
        );
        sheet.validate()?;
        Ok(sheet)
    }

    /// Return the optional navigator color tag assigned to this result sheet.
    #[must_use]
    pub const fn color_tag(&self) -> Option<Rgba8> {
        self.color_tag
    }

    /// Assign or clear the navigator color tag for this result sheet.
    pub fn set_color_tag(&mut self, color: Option<Rgba8>) {
        self.color_tag = color;
    }

    /// Return `true` when this result sheet is an imported read-only snapshot (whether fresh or stale).
    #[must_use]
    pub const fn is_imported(&self) -> bool {
        self.provenance.is_imported() || matches!(self.status, ResultStatus::Imported | ResultStatus::ImportedStale)
    }

    /// Return `true` strictly when this result sheet was computed natively by CurveBook and is [`ResultStatus::UpToDate`].
    ///
    /// Use this gate for downstream computation inputs (`analyzable_data`, scalar constant hooks, and DAG chaining)
    /// so imported snapshots never masquerade as CurveBook-computed inputs.
    #[must_use]
    pub const fn is_computed_up_to_date(&self) -> bool {
        !self.provenance.is_imported() && matches!(self.status, ResultStatus::UpToDate)
    }

    /// Return `true` when this result sheet holds natively computed outputs usable by downstream
    /// readers (either [`ResultStatus::UpToDate`] or a frozen snapshot in [`ResultStatus::FrozenStale`]).
    #[must_use]
    pub const fn is_computed_readable(&self) -> bool {
        !self.provenance.is_imported() && matches!(self.status, ResultStatus::UpToDate | ResultStatus::FrozenStale)
    }

    /// Return `true` when this result sheet carries displayable output tables, overlays, or comparisons
    /// (`UpToDate`, `FrozenStale`, `Imported`, or `ImportedStale`).
    #[must_use]
    pub const fn has_displayable_output(&self) -> bool {
        matches!(self.status, ResultStatus::UpToDate | ResultStatus::FrozenStale | ResultStatus::Imported | ResultStatus::ImportedStale)
    }

    /// Validate result sheet identifier bounds, analysis spec, provenance invariants, finite numeric outputs, origin metadata, and floating notes.
    pub fn validate(&self) -> Result<(), DocError> {
        self.id.validate_non_empty_bounded()?;
        self.analysis.validate_structural()?;
        self.provenance.validate()?;
        if let Some(rev) = &self.producer_revision {
            rev.validate()?;
        }
        if let Some(origin) = &self.origin {
            origin.validate()?;
        }
        if self.provenance.is_imported() {
            if self.producer_revision.is_some() {
                return Err(DocError::InvalidResultSheet { reason: "imported result sheet cannot carry native producer_revision" });
            }
            if self.analyzable_data.is_some() {
                return Err(DocError::InvalidResultSheet { reason: "imported result sheet cannot populate analyzable_data" });
            }
            if !matches!(self.status, ResultStatus::Imported | ResultStatus::ImportedStale) {
                return Err(DocError::InvalidResultSheet { reason: "imported result sheet must have Imported or ImportedStale status" });
            }
        } else {
            if matches!(self.status, ResultStatus::Imported | ResultStatus::ImportedStale) {
                return Err(DocError::InvalidResultSheet { reason: "computed result sheet cannot have Imported or ImportedStale status" });
            }
            if matches!(self.status, ResultStatus::FrozenStale) && !self.frozen {
                return Err(DocError::InvalidResultSheet { reason: "FrozenStale status requires ResultSheet::frozen == true" });
            }
            if matches!(self.analysis.kind, AnalysisKind::ImportedSnapshot(_)) {
                return Err(DocError::InvalidResultSheet { reason: "ImportedSnapshot analysis requires Imported result provenance" });
            }
        }
        if let Some(ds) = &self.analyzable_data {
            ds.validate()?;
            ds.validate_finite_metadata()?;
        }
        if self.scalars.len() > MAX_RESULT_SCALARS {
            return Err(DocError::TooManyCells { count: self.scalars.len(), max: MAX_RESULT_SCALARS });
        }
        for s in &self.scalars {
            if !s.value.is_finite() {
                return Err(DocError::InvalidResultSheet { reason: "result.scalars.value" });
            }
        }
        if self.tabs.len() > MAX_RESULT_TABS {
            return Err(DocError::TooManyCells { count: self.tabs.len(), max: MAX_RESULT_TABS });
        }
        let mut total_tab_cells = 0usize;
        let mut total_tab_text_bytes = 0usize;
        for tab in &self.tabs {
            validate_title(&tab.id)?;
            validate_title(&tab.title)?;
            if tab.rows.len() > MAX_RESULT_TAB_ROWS {
                return Err(DocError::TooManyRows { count: tab.rows.len(), max: MAX_RESULT_TAB_ROWS });
            }
            if tab.column_headers.len() > MAX_RESULT_TAB_COLUMNS {
                return Err(DocError::TooManyDataSets { count: tab.column_headers.len(), max: MAX_RESULT_TAB_COLUMNS });
            }
            if tab.row_labels.len() > MAX_RESULT_TAB_ROWS {
                return Err(DocError::TooManyRows { count: tab.row_labels.len(), max: MAX_RESULT_TAB_ROWS });
            }
            if tab.footnotes.len() > MAX_RESULT_TAB_FOOTNOTES {
                return Err(DocError::TooManyCells { count: tab.footnotes.len(), max: MAX_RESULT_TAB_FOOTNOTES });
            }
            let rectangular_cells = tab.rows.len().checked_mul(tab.column_headers.len());
            if rectangular_cells.is_none_or(|n| n > crate::error::MAX_RESULT_TAB_CELLS) {
                return Err(DocError::TooManyCells { count: rectangular_cells.unwrap_or(usize::MAX), max: crate::error::MAX_RESULT_TAB_CELLS });
            }
            total_tab_text_bytes = total_tab_text_bytes.saturating_add(tab.id.len()).saturating_add(tab.title.len());
            for header in &tab.column_headers {
                validate_title(header)?;
                total_tab_text_bytes = total_tab_text_bytes.saturating_add(header.len());
            }
            for label in &tab.row_labels {
                validate_title(label)?;
                total_tab_text_bytes = total_tab_text_bytes.saturating_add(label.len());
            }
            for note in &tab.footnotes {
                if note.len() > crate::ids::MAX_FLOATING_NOTE_BODY_BYTES {
                    return Err(DocError::TitleTooLong { byte_len: note.len(), max: crate::ids::MAX_FLOATING_NOTE_BODY_BYTES });
                }
                total_tab_text_bytes = total_tab_text_bytes.saturating_add(note.len());
            }
            if total_tab_text_bytes > crate::error::MAX_PROJECT_CELL_TEXT_BYTES {
                return Err(DocError::ProjectCellTextTooLarge {
                    total_bytes: total_tab_text_bytes,
                    max_bytes: crate::error::MAX_PROJECT_CELL_TEXT_BYTES,
                });
            }
            let tab_cells: usize = tab.rows.iter().try_fold(0usize, |acc, row| acc.checked_add(row.len())).unwrap_or(usize::MAX);
            if tab_cells > crate::error::MAX_RESULT_TAB_CELLS {
                return Err(DocError::TooManyCells { count: tab_cells, max: crate::error::MAX_RESULT_TAB_CELLS });
            }
            total_tab_cells = crate::error::validate_project_cells(total_tab_cells, tab_cells)?;
            for row in &tab.rows {
                for cell in row {
                    match cell {
                        ResultCell::Number { value, .. } if !value.is_finite() => {
                            return Err(DocError::InvalidResultSheet { reason: "result.tabs.rows.number" });
                        }
                        ResultCell::PValue { raw, .. } if !(0.0..=1.0).contains(raw) => {
                            return Err(DocError::InvalidResultSheet { reason: "result.tabs.rows.p_value" });
                        }
                        ResultCell::ConfidenceInterval { lower, upper } => {
                            if let CiBound::Finite(v) = lower
                                && !v.is_finite()
                            {
                                return Err(DocError::InvalidResultSheet { reason: "result.tabs.rows.ci_lower" });
                            }
                            if let CiBound::Finite(v) = upper
                                && !v.is_finite()
                            {
                                return Err(DocError::InvalidResultSheet { reason: "result.tabs.rows.ci_upper" });
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if self.cell_details.len() > MAX_RESULT_CELL_DETAILS {
            return Err(DocError::TooManyCells { count: self.cell_details.len(), max: MAX_RESULT_CELL_DETAILS });
        }
        for detail in &self.cell_details {
            if detail.raw_value.is_some_and(|v| !v.is_finite()) {
                return Err(DocError::InvalidResultSheet { reason: "result.cell_details.raw_value" });
            }
        }
        if self.pairwise_comparisons.len() > MAX_RESULT_PAIRWISE_COMPARISONS {
            return Err(DocError::TooManyCells { count: self.pairwise_comparisons.len(), max: MAX_RESULT_PAIRWISE_COMPARISONS });
        }
        for pc in &self.pairwise_comparisons {
            if !(0.0..=1.0).contains(&pc.raw_p_or_q) || pc.estimate_diff.is_some_and(|v| !v.is_finite()) {
                return Err(DocError::InvalidResultSheet { reason: "result.pairwise_comparisons" });
            }
        }
        if self.fitted_curves.len() > MAX_RESULT_FITTED_CURVES {
            return Err(DocError::TooManyCells { count: self.fitted_curves.len(), max: MAX_RESULT_FITTED_CURVES });
        }
        for curve in &self.fitted_curves {
            if curve.points.len() > MAX_RESULT_CURVE_POINTS {
                return Err(DocError::TooManyCells { count: curve.points.len(), max: MAX_RESULT_CURVE_POINTS });
            }
            for pt in &curve.points {
                if !pt.x.is_finite()
                    || !pt.y.is_finite()
                    || pt.ci_lower.is_some_and(|v| !v.is_finite())
                    || pt.ci_upper.is_some_and(|v| !v.is_finite())
                    || pt.pred_lower.is_some_and(|v| !v.is_finite())
                    || pt.pred_upper.is_some_and(|v| !v.is_finite())
                {
                    return Err(DocError::InvalidResultSheet { reason: "result.fitted_curves.points" });
                }
            }
        }
        if self.id != self.analysis.id {
            return Err(DocError::InvalidResultSheet { reason: "ResultSheet id must equal analysis.id" });
        }
        if self.eliminated_outliers.len() > MAX_RESULT_ELIMINATED_OUTLIERS {
            return Err(DocError::TooManyCells { count: self.eliminated_outliers.len(), max: MAX_RESULT_ELIMINATED_OUTLIERS });
        }
        for outlier in &self.eliminated_outliers {
            outlier.sheet_id.validate_non_empty_bounded()?;
        }
        if self.checklist.len() > MAX_RESULT_CHECKLIST_ITEMS {
            return Err(DocError::TooManyCells { count: self.checklist.len(), max: MAX_RESULT_CHECKLIST_ITEMS });
        }
        if self.bootstrap_distributions.len() > MAX_RESULT_BOOTSTRAP_DISTRIBUTIONS {
            return Err(DocError::TooManyCells { count: self.bootstrap_distributions.len(), max: MAX_RESULT_BOOTSTRAP_DISTRIBUTIONS });
        }
        for dist in &self.bootstrap_distributions {
            if dist.metric.trim().is_empty() || dist.metric.len() > crate::error::MAX_TITLE_BYTES {
                return Err(DocError::InvalidResultSheet { reason: "result.bootstrap_distributions.metric" });
            }
            if !dist.estimate.is_finite()
                || !dist.lower.is_finite()
                || !dist.upper.is_finite()
                || dist.lower > dist.upper
                || !dist.bootstrap_se.is_finite()
                || dist.bootstrap_se < 0.0
                || !dist.confidence_percent.is_finite()
                || !(dist.confidence_percent > 0.0 && dist.confidence_percent < 100.0)
                || dist.resamples == 0
                || !dist.support_min.is_finite()
                || !dist.support_max.is_finite()
                || dist.support_min > dist.support_max
            {
                return Err(DocError::InvalidResultSheet { reason: "result.bootstrap_distributions" });
            }
            if dist.density_points.len() > MAX_BOOTSTRAP_DENSITY_POINTS {
                return Err(DocError::TooManyCells { count: dist.density_points.len(), max: MAX_BOOTSTRAP_DENSITY_POINTS });
            }
            for &(x, d) in &dist.density_points {
                if !x.is_finite() || !d.is_finite() || !(0.0..=1.0 + 1e-9).contains(&d) {
                    return Err(DocError::InvalidResultSheet { reason: "result.bootstrap_distributions.density_points" });
                }
            }
        }
        crate::ids::validate_floating_notes(&self.floating_notes)?;
        Ok(())
    }

    /// Validate or normalize result sheet metadata and floating notes under `mode`, then run [`Self::validate`].
    pub fn validate_with_mode(&mut self, mode: crate::error::ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        if mode == crate::error::ValidationMode::Normalize {
            if let Some(ds) = &mut self.analyzable_data {
                ds.validate_with_mode(mode, warnings)?;
                ds.validate_finite_metadata_with_mode(mode, warnings)?;
            }
            crate::ids::validate_floating_notes_with_mode(&mut self.floating_notes, true, mode, warnings)?;
            if let Some(origin) = &mut self.origin {
                origin.validate_with_mode(mode, warnings)?;
            }
        }
        self.validate()
    }

    /// Effective navigator title delegated from `self.analysis`.
    #[must_use]
    pub fn title(&self) -> &str {
        self.analysis.effective_title()
    }

    /// Resolve a hooked scalar by case-insensitive parameter key and optional dataset index.
    ///
    /// Returns `None` for non-readable (`Dirty`/`Failed`) or imported result sheets so imported
    /// snapshots never leak into live constant hooks or downstream computations.
    #[must_use]
    pub fn lookup_scalar(&self, key: &str, data_set_index: Option<usize>) -> Option<f64> {
        if !self.is_computed_readable() {
            return None;
        }
        let needle = key.trim();
        self.scalars
            .iter()
            .find(|s| s.key.trim().eq_ignore_ascii_case(needle) && (data_set_index.is_none() || s.data_set_index == data_set_index))
            .map(|s| s.value)
            .filter(|v| v.is_finite())
    }

    /// Complete-case pairing counts recorded by a paired analysis, or `None` when this result is not
    /// readable or its analysis records no pairing (see [`PairedObservationAccounting`]).
    #[must_use]
    pub fn paired_observation_accounting(&self) -> Option<PairedObservationAccounting> {
        PairedObservationAccounting::from_result(self)
    }

    /// Structured observation accounting recorded by this analysis, or `None` when this result is
    /// not computed and readable (see [`ObservationAccounting`]).
    #[must_use]
    pub fn observation_accounting(&self) -> Option<&ObservationAccounting> {
        self.observation_accounting.as_ref().filter(|_| self.is_computed_readable())
    }

    /// Structured runtime *P*-value calculation method recorded by this analysis, or `None` when
    /// this result is not computed and readable or uses a fixed method (see [`RuntimePValueMethod`]).
    #[must_use]
    pub fn runtime_p_value_method(&self) -> Option<&RuntimePValueMethod> {
        self.p_value_method.as_ref().filter(|_| self.is_computed_readable())
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct RawResultSheet {
    id: SheetId,
    analysis: AnalysisSpec,
    status: ResultStatus,
    #[serde(default)]
    frozen: bool,
    #[serde(default)]
    provenance: ResultProvenance,
    analyzable_data: Option<crate::links::RawDataSheet>,
    tabs: Vec<ResultTab>,
    scalars: Vec<ResultScalarEntry>,
    pairwise_comparisons: Vec<PairwiseComparisonRecord>,
    #[serde(default)]
    comparison_cells: Vec<ComparisonCell>,
    fitted_curves: Vec<FittedCurveOverlay>,
    #[serde(default)]
    eliminated_outliers: Vec<crate::SourceCellId>,
    checklist: Vec<ChecklistItem>,
    #[serde(default)]
    cell_details: Vec<ResultCellDetail>,
    #[serde(default)]
    observation_accounting: Option<ObservationAccounting>,
    #[serde(default)]
    p_value_method: Option<RuntimePValueMethod>,
    #[serde(default)]
    producer_revision: Option<ProducerRevision>,
    #[serde(default)]
    residual_definition: Option<ResidualDefinition>,
    #[serde(default)]
    bootstrap_distributions: Vec<ResultBootstrapDistribution>,
    floating_notes: Vec<FloatingNote>,
    color_tag: Option<Rgba8>,
    #[serde(default)]
    origin: Option<SheetOrigin>,
}

impl ResultSheet {
    pub(crate) fn from_raw(raw: RawResultSheet) -> Self {
        let mut sheet = Self {
            id: raw.id,
            analysis: raw.analysis,
            status: raw.status,
            frozen: raw.frozen,
            provenance: raw.provenance,
            analyzable_data: raw.analyzable_data.map(crate::DataSheet::from_raw),
            tabs: raw.tabs.into(),
            scalars: raw.scalars,
            pairwise_comparisons: raw.pairwise_comparisons,
            comparison_cells: raw.comparison_cells,
            fitted_curves: raw.fitted_curves.into(),
            eliminated_outliers: raw.eliminated_outliers,
            checklist: raw.checklist,
            cell_details: raw.cell_details,
            observation_accounting: raw.observation_accounting,
            p_value_method: raw.p_value_method,
            producer_revision: raw.producer_revision,
            residual_definition: raw.residual_definition,
            bootstrap_distributions: raw.bootstrap_distributions.into(),
            floating_notes: raw.floating_notes,
            color_tag: raw.color_tag,
            origin: raw.origin,
        };
        sheet.sort_cell_details();
        sheet
    }
}

impl_validated_sheet_deserialize!(ResultSheet, RawResultSheet);

mod rounding;

/// Re-exported canonical significant-digits and SE-driven display formatters from [`curvebook_math`] and `rounding`.
pub use curvebook_math::format_significant_digits;
pub use rounding::{ResultTabSeContext, format_ci_bounds_with_se, format_estimate_with_se, format_with_decimal_places, se_decimal_places};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci_bound_unavailable_serde_roundtrip_is_backwards_compatible() {
        let cell = ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable };
        let encoded = serde_json::to_string(&cell).unwrap();
        let decoded: ResultCell = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, cell);

        let open_cell: ResultCell = serde_json::from_str(r#"{"ConfidenceInterval":{"lower":"Open","upper":{"Finite":2.5}}}"#).unwrap();
        assert_eq!(open_cell, ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.5) });
    }

    #[test]
    fn integer_cell_serde_roundtrip_and_accessors() {
        let cell = ResultCell::Integer(1234);
        assert_eq!(cell.as_i64(), Some(1234));
        assert_eq!(cell.as_f64(), Some(1234.0));

        let encoded = serde_json::to_string(&cell).unwrap();
        let decoded: ResultCell = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, cell);

        let num = ResultCell::Number { value: 12.0, prefix: None, units: None };
        assert_eq!(num.as_i64(), None);
        assert_eq!(num.as_f64(), Some(12.0));
    }

    #[test]
    fn observation_accounting_serde_roundtrip_and_backward_compatibility() {
        let spec = AnalysisSpec::new("res-acc", "ds-1", AnalysisKind::DescriptiveStats(crate::DescriptiveSpec::default())).unwrap();
        let mut sheet = ResultSheet::new(spec).unwrap();
        sheet.status = ResultStatus::UpToDate;

        // Omitted field in legacy JSON deserializes cleanly as `None`.
        let legacy_json = serde_json::to_string(&sheet).unwrap();
        assert!(!legacy_json.contains("observation_accounting"), "None accounting must be skipped on serialization: {legacy_json}");
        let decoded_legacy: ResultSheet = serde_json::from_str(&legacy_json).unwrap();
        assert_eq!(decoded_legacy.observation_accounting(), None);

        // Populated accounting round-trips losslessly and is gated on UpToDate.
        let mut acc = ObservationAccounting::survival(12, 7, 5);
        acc.omitted_excluded = 1;
        acc.omitted_non_numeric = 2;
        acc.omitted_invalid = 1;
        acc.omitted_missing = 3;
        acc.omitted_out_of_range = 0;
        acc.ignored_non_numeric_cells = 2;
        acc.excluded_cells = 1;
        assert_eq!(acc.rows_omitted(), 7);
        sheet.observation_accounting = Some(acc);

        let encoded = serde_json::to_string(&sheet).unwrap();
        let mut decoded: ResultSheet = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.observation_accounting(), Some(&acc));

        decoded.status = ResultStatus::Dirty;
        assert_eq!(decoded.observation_accounting(), None);
        decoded.status = ResultStatus::Imported;
        assert_eq!(decoded.observation_accounting(), None);
    }

    #[test]
    fn runtime_p_value_method_serde_roundtrip_and_backward_compatibility() {
        let spec = AnalysisSpec::new("res-p-method", "ds-1", AnalysisKind::DescriptiveStats(crate::DescriptiveSpec::default())).unwrap();
        let mut sheet = ResultSheet::new(spec).unwrap();
        sheet.status = ResultStatus::UpToDate;

        // Omitted when None (backward-compatible and zero churn for fixed-method tests).
        let legacy_json = serde_json::to_string(&sheet).unwrap();
        assert!(!legacy_json.contains("p_value_method"), "None p_value_method must be skipped on serialization: {legacy_json}");
        let decoded_legacy: ResultSheet = serde_json::from_str(&legacy_json).unwrap();
        assert_eq!(decoded_legacy.runtime_p_value_method(), None);

        // Populated method round-trips losslessly and is gated on UpToDate.
        let method = RuntimePValueMethod::MonteCarloPermutation { evaluations: 10_000, seed: Some(42) };
        sheet.p_value_method = Some(method.clone());

        let encoded = serde_json::to_string(&sheet).unwrap();
        let mut decoded: ResultSheet = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.runtime_p_value_method(), Some(&method));

        decoded.status = ResultStatus::Dirty;
        assert_eq!(decoded.runtime_p_value_method(), None);
        decoded.status = ResultStatus::Imported;
        assert_eq!(decoded.runtime_p_value_method(), None);
    }
}
