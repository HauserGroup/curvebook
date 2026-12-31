//! Typed per-dataset fit-precision and band-eligibility classification (`SC-A4.6`, `SC-A4.4`).
//!
//! Persisted on [`super::ResultSheet::fit_precision_classes`] so exact positive-df, saturated
//! (`df = 0`), underdetermined, near-exact noisy, bound-active, ambiguous, and robust distinctions
//! flow identically through persistence, reporting, charts, and exports. Absent entries on legacy
//! reopened sheets return `None` and are never synthesized as exact or perfect.

/// Per-dataset fit-precision and uncertainty-eligibility classification recorded at source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum FitPrecisionClass {
    /// Positive residual degrees of freedom with identifiable non-exact residual variance.
    PositiveDf,
    /// Verified exact zero-residual fit with positive residual degrees of freedom (`df > 0`).
    ExactZeroResidual,
    /// Saturated fit with zero residual degrees of freedom (`df == 0`); zero df alone never implies exactness.
    SaturatedZeroDf,
    /// Positive residual degrees of freedom with very small but non-dust residual variance.
    NearExactNoisy,
    /// Underdetermined fit (fewer active observations than free parameters or rank-deficient).
    Underdetermined,
    /// At least one active free parameter converged onto a configured lower or upper box bound.
    BoundActive,
    /// Numerically unidentifiable or severely collinear Jacobian/covariance (`Dependency > 0.9999` or unstable parameter).
    Ambiguous,
    /// Robust (`RobustCauchy`) regression where least-squares covariance and bands do not apply.
    Robust,
}

impl FitPrecisionClass {
    /// Complete ordered list of canonical [`FitPrecisionClass`] variants.
    pub const ALL: [Self; 8] = [
        Self::PositiveDf,
        Self::ExactZeroResidual,
        Self::SaturatedZeroDf,
        Self::NearExactNoisy,
        Self::Underdetermined,
        Self::BoundActive,
        Self::Ambiguous,
        Self::Robust,
    ];

    /// Canonical serde variant name for JSON schema generation.
    #[must_use]
    pub const fn serde_name(self) -> &'static str {
        match self {
            Self::PositiveDf => "PositiveDf",
            Self::ExactZeroResidual => "ExactZeroResidual",
            Self::SaturatedZeroDf => "SaturatedZeroDf",
            Self::NearExactNoisy => "NearExactNoisy",
            Self::Underdetermined => "Underdetermined",
            Self::BoundActive => "BoundActive",
            Self::Ambiguous => "Ambiguous",
            Self::Robust => "Robust",
        }
    }

    /// Plain-English label describing this fit-precision classification.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PositiveDf => "positive-df fit",
            Self::ExactZeroResidual => "exact zero-residual fit (df > 0)",
            Self::SaturatedZeroDf => "saturated fit (df = 0; not labeled exact)",
            Self::NearExactNoisy => "near-exact noisy fit (df > 0)",
            Self::Underdetermined => "underdetermined fit",
            Self::BoundActive => "bound-active constrained fit",
            Self::Ambiguous => "ambiguous/unstable fit",
            Self::Robust => "robust (Cauchy) fit",
        }
    }

    /// Whether confidence and prediction bands are supported for this classification.
    #[must_use]
    pub const fn supports_bands(self) -> bool {
        matches!(self, Self::PositiveDf | Self::NearExactNoisy)
    }

    /// Whether this classification represents a verified exact fit with positive residual df.
    #[must_use]
    pub const fn is_exact_positive_df(self) -> bool {
        matches!(self, Self::ExactZeroResidual)
    }

    /// Factual reason explaining why confidence/prediction bands are suppressed, or `None` when supported.
    #[must_use]
    pub const fn band_suppression_reason(self) -> Option<&'static str> {
        match self {
            Self::PositiveDf | Self::NearExactNoisy => None,
            Self::ExactZeroResidual => Some(
                "verified exact zero-residual fit (positive residual df); residual variance is zero so inferential SE, CIs, bands, and likelihood ICs are unavailable",
            ),
            Self::SaturatedZeroDf => Some(
                "saturated fit (df = 0); residual variance cannot be estimated so SE, CIs, bands, and likelihood ICs are unavailable (zero df alone does not imply an exact fit)",
            ),
            Self::Underdetermined => Some("underdetermined fit (fewer active observations than free parameters or rank-deficient)"),
            Self::BoundActive => Some("active box-constraint boundary hit invalidates symmetric delta-method confidence and prediction bands"),
            Self::Ambiguous => Some("ambiguous or unstable parameter estimation invalidates covariance-based bands"),
            Self::Robust => Some("robust (Cauchy) regression does not provide least-squares covariance for bands"),
        }
    }

    /// Canonical chart warning code when bands are suppressed for this classification.
    #[must_use]
    pub const fn chart_warning_code(self) -> Option<&'static str> {
        match self {
            Self::PositiveDf | Self::NearExactNoisy => None,
            Self::ExactZeroResidual => Some("exact_zero_residual_bands_suppressed"),
            Self::SaturatedZeroDf => Some("saturated_zero_df_bands_suppressed"),
            Self::Underdetermined => Some("underdetermined_bands_suppressed"),
            Self::BoundActive => Some("bound_active_bands_suppressed"),
            Self::Ambiguous => Some("ambiguous_bands_suppressed"),
            Self::Robust => Some("robust_bands_suppressed"),
        }
    }
}

/// Per-dataset [`FitPrecisionClass`] record persisted on [`super::ResultSheet`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DatasetFitPrecision {
    /// Zero-based data-set column index on the upstream [`crate::DataSheet`].
    pub data_set_index: usize,
    /// Primary typed fit-precision and band-eligibility classification recorded at source.
    pub precision_class: FitPrecisionClass,
    /// Additional co-occurring precision facets (e.g., `BoundActive` alongside `ExactZeroResidual`
    /// or `SaturatedZeroDf`), kept optional for full backward compatibility.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secondary_classes: Vec<FitPrecisionClass>,
}

impl DatasetFitPrecision {
    /// Construct a single-facet precision record with no secondary classes.
    #[must_use]
    pub const fn new(data_set_index: usize, precision_class: FitPrecisionClass) -> Self {
        Self { data_set_index, precision_class, secondary_classes: Vec::new() }
    }

    /// Construct a precision record carrying deduplicated co-occurring secondary facets.
    #[must_use]
    pub fn with_secondary(data_set_index: usize, precision_class: FitPrecisionClass, secondary: Vec<FitPrecisionClass>) -> Self {
        let mut secondary_classes = Vec::new();
        for c in secondary {
            if c != precision_class && !secondary_classes.contains(&c) {
                secondary_classes.push(c);
            }
        }
        Self { data_set_index, precision_class, secondary_classes }
    }

    /// Return whether `class` matches the primary or any secondary facet.
    #[must_use]
    pub fn has_class(&self, class: FitPrecisionClass) -> bool {
        self.precision_class == class || self.secondary_classes.contains(&class)
    }

    /// Iterate over primary followed by secondary facets.
    pub fn all_classes(&self) -> impl Iterator<Item = FitPrecisionClass> + '_ {
        std::iter::once(self.precision_class).chain(self.secondary_classes.iter().copied())
    }
}

/// Band computation basis for a fitted curve overlay (`R38.11`, `VPD5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum FitBandKind {
    /// Pointwise mean-response confidence band (`y ± t_df * SE_mean(x)`).
    PointwiseConfidence,
    /// Pointwise single-observation prediction band (`y ± t_df * SE_pred(x)`).
    PointwisePrediction,
    /// Pointwise mean confidence and single-observation prediction bands (regression default).
    PointwiseConfidenceAndPrediction,
    /// Simultaneous Working–Hotelling / Scheffé confidence band over the full curve.
    SimultaneousWorkingHotelling,
}

impl FitBandKind {
    /// Complete ordered list of canonical [`FitBandKind`] variants.
    pub const ALL: [Self; 4] =
        [Self::PointwiseConfidence, Self::PointwisePrediction, Self::PointwiseConfidenceAndPrediction, Self::SimultaneousWorkingHotelling];

    /// Canonical serde variant name for JSON schema generation.
    #[must_use]
    pub const fn serde_name(self) -> &'static str {
        match self {
            Self::PointwiseConfidence => "PointwiseConfidence",
            Self::PointwisePrediction => "PointwisePrediction",
            Self::PointwiseConfidenceAndPrediction => "PointwiseConfidenceAndPrediction",
            Self::SimultaneousWorkingHotelling => "SimultaneousWorkingHotelling",
        }
    }

    /// Plain-English label identifying the band computation basis.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PointwiseConfidence => "pointwise confidence band",
            Self::PointwisePrediction => "pointwise prediction band",
            Self::PointwiseConfidenceAndPrediction => "pointwise confidence & prediction bands",
            Self::SimultaneousWorkingHotelling => "simultaneous Working-Hotelling band",
        }
    }
}

/// Derived dose–response midpoint lying outside the fitted predictor support (`SP6.3`, `VPD5`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExtrapolatedMidpoint {
    /// Parameter name (e.g. `"EC50"`, `"IC50"`, `"LogEC50"`, `"LogIC50"`).
    pub name: String,
    /// Fitted predictor coordinate in the equation's own X scale.
    pub x: f64,
    /// Optional model response evaluated at `x` when finite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
}

/// Predictor support, band basis, and extrapolated midpoints recorded alongside a
/// [`super::FittedCurveOverlay`] on [`super::ResultSheet`] (`R38.11`, `VPD5`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FittedCurveSupport {
    /// Zero-based data-set column index matching [`super::FittedCurveOverlay::data_set_index`].
    pub data_set_index: usize,
    /// Observed predictor range `[x_min_fit, x_max_fit]` of active observations actually fitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_x_range: Option<(f64, f64)>,
    /// Band computation basis (`PointwiseConfidence`, `SimultaneousWorkingHotelling`, etc.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band_kind: Option<FitBandKind>,
    /// Derived midpoints lying strictly outside `observed_x_range`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extrapolated_midpoints: Vec<ExtrapolatedMidpoint>,
}
