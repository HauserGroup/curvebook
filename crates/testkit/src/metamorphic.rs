//! Sub-method metamorphic relations, universal `ResultSheet` internal-coherence checks,
//! exhaustiveness-guarded applicability table, and strict `xfail` ledger (`R28.17`).
//!
//! All assertions operate on typed [`ResultSheet`] values (`ResultSheet::lookup_scalar`,
//! [`ResultCell`], [`ResultStatus`], [`RuntimePValueMethod`]) rather than display strings.

use std::collections::HashSet;

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AnalysisKindId, AnalysisSpec, Cell, CellValue, ColumnTable, ContingencyMethod, CorrelationMethod, DataSetColumn, DataSheet,
    ErrorCode, GroupedTable, MultipleVariablesTable, NestedGroupColumn, OneWayMethod, ResultCell, ResultSheet, ResultStatus, ResultTabKind,
    RuntimePValueMethod, SubcolumnMode, SurvivalTable, TableArchetype, TwoGroupMethod, XyTable,
};
use curvebook_math::rng::DeterministicRng;

use crate::metrics::approx_eq;

/// Tame additive shifts for `Shift Y` metamorphic checks.
pub const TAME_SHIFT_Y: &[f64] = &[-12.5, 42.0];
/// Stress additive shifts for `Shift Y` metamorphic checks.
pub const STRESS_SHIFT_Y: &[f64] = &[1.0e6, 1.0e9];

/// Tame positive scale factors for `Scale Y` metamorphic checks.
pub const TAME_SCALE_Y: &[f64] = &[0.25, 3.5];

/// Stress positive scale factors for `Scale Y` metamorphic checks (`2^900` and `1e-200`).
#[must_use]
pub fn stress_scale_y_factors() -> [f64; 2] {
    [2.0_f64.powi(900), 1.0e-200]
}

/// Tame additive X offsets for `Shift X` metamorphic checks (`1990`, `45_000`).
pub const TAME_SHIFT_X: &[f64] = &[1_990.0, 45_000.0];
/// Stress additive X offsets for `Shift X` metamorphic checks (`1e6`, `1.7e9`).
pub const STRESS_SHIFT_X: &[f64] = &[1.0e6, 1.7e9];

/// Two-tier scale classification for metamorphic tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScaleTier {
    /// Well-conditioned tame perturbations.
    Tame,
    /// Extreme stress perturbations (`2^900`, `1e-200`, `1.7e9` X-offset, etc.).
    Stress,
}

/// Metamorphic relation families tracked in [`APPLICABILITY_TABLE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelationKind {
    /// Additive shift `Y -> Y + c`.
    ShiftY,
    /// Positive multiplicative scaling `Y -> s * Y`.
    ScaleY,
    /// Additive X offset `X -> X + c` (`1990`, `45_000`, `1e6`, `1.7e9`).
    ShiftX,
    /// Row-order permutation preserving row-wise alignment.
    RowPermutation,
    /// Swapping two group/column positions.
    GroupSwap,
    /// Inserting completely empty rows (no-op for non-AR(1) designs).
    EmptyRowInsertion,
    /// Inserting an empty interior timepoint column in an AR(1) RM design (lag increases).
    EmptyInteriorAr1Timepoint,
    /// Equivalence between raw replicate rows and `Mean / SD / N` summary subcolumns (`CB-070`, `CB-071`).
    RawReplicatesVsMeanSdN,
}

/// Whether a [`RelationKind`] applies to a given `(AnalysisKindId, sub_method)` scenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applicability {
    /// Relation applies and must satisfy its mathematical invariant/equivariance.
    Applicable,
    /// Relation does not apply for a documented mathematical or structural reason.
    NotApplicable(&'static str),
}

impl Applicability {
    /// Return `true` when this relation applies.
    #[must_use]
    pub const fn is_applicable(self) -> bool {
        matches!(self, Self::Applicable)
    }
}

/// Composite key identifying an analysis kind and sub-method / equation scenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScenarioKey {
    /// Canonical `AnalysisKindId` discriminant.
    pub kind: AnalysisKindId,
    /// Sub-method, equation ID, or `"default"` when the kind has a single primary path.
    pub sub_method: &'static str,
}

impl ScenarioKey {
    /// Construct a new [`ScenarioKey`].
    #[must_use]
    pub const fn new(kind: AnalysisKindId, sub_method: &'static str) -> Self {
        Self { kind, sub_method }
    }
}

/// Declarative applicability row for one `(AnalysisKindId, sub_method)` scenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApplicabilityRow {
    /// Composite scenario key.
    pub key: ScenarioKey,
    /// `Y -> Y + c` shift applicability.
    pub shift_y: Applicability,
    /// `Y -> s * Y` scale applicability.
    pub scale_y: Applicability,
    /// `X -> X + c` shift applicability.
    pub shift_x: Applicability,
    /// Row-order permutation applicability.
    pub row_permutation: Applicability,
    /// Group/column swap applicability.
    pub group_swap: Applicability,
    /// Empty-row insertion (no-op) applicability.
    pub empty_row_insertion: Applicability,
    /// Empty interior AR(1) timepoint (lag increase) applicability.
    pub empty_interior_ar1: Applicability,
    /// Raw replicates <-> `Mean/SD/N` equivalence applicability.
    pub raw_vs_mean_sd_n: Applicability,
}

impl ApplicabilityRow {
    /// Query the applicability of a specific [`RelationKind`].
    #[must_use]
    pub const fn applicability_of(&self, relation: RelationKind) -> Applicability {
        match relation {
            RelationKind::ShiftY => self.shift_y,
            RelationKind::ScaleY => self.scale_y,
            RelationKind::ShiftX => self.shift_x,
            RelationKind::RowPermutation => self.row_permutation,
            RelationKind::GroupSwap => self.group_swap,
            RelationKind::EmptyRowInsertion => self.empty_row_insertion,
            RelationKind::EmptyInteriorAr1Timepoint => self.empty_interior_ar1,
            RelationKind::RawReplicatesVsMeanSdN => self.raw_vs_mean_sd_n,
        }
    }
}

const APP: Applicability = Applicability::Applicable;
const NA_NO_X: Applicability = Applicability::NotApplicable("no X coordinate axis");
const NA_POS_Y: Applicability = Applicability::NotApplicable("requires strictly positive Y");
const NA_ONE_GRP: Applicability = Applicability::NotApplicable("single-group or one-sample design");
const NA_NOT_AR1: Applicability = Applicability::NotApplicable("not an AR(1) repeated-measures model");
const NA_NO_MEAN_SD_N: Applicability = Applicability::NotApplicable("does not support Mean/SD/N summary mode");
const NA_COUNTS: Applicability = Applicability::NotApplicable("discrete non-negative count/frequency input");
const NA_PROB: Applicability = Applicability::NotApplicable("probability/p-value domain in [0, 1]");
const NA_NO_DATA: Applicability = Applicability::NotApplicable("parameter-only or non-tabular input");
const NA_ORDERED: Applicability = Applicability::NotApplicable("order-sensitive sequence or time-indexed input");
const NA_FIXED_EQUATION: Applicability = Applicability::NotApplicable("nonlinear functional form not shift/scale invariant");

/// Exhaustive canonical sub-method key for every [`TwoGroupMethod`] variant.
#[must_use]
pub const fn two_group_sub_method_key(method: TwoGroupMethod) -> &'static str {
    match method {
        TwoGroupMethod::UnpairedT => "unpaired_t",
        TwoGroupMethod::WelchT => "welch_t",
        TwoGroupMethod::PairedT => "paired_t",
        TwoGroupMethod::RatioPairedT => "ratio_paired_t",
        TwoGroupMethod::LognormalUnpairedT => "lognormal_unpaired_t",
        TwoGroupMethod::MannWhitneyU => "mann_whitney_u",
        TwoGroupMethod::BrunnerMunzel => "brunner_munzel",
        TwoGroupMethod::WilcoxonSignedRank => "wilcoxon_signed_rank",
        TwoGroupMethod::KolmogorovSmirnov => "kolmogorov_smirnov",
        TwoGroupMethod::OneSampleT { .. } => "one_sample_t",
        TwoGroupMethod::OneSampleWilcoxon { .. } => "one_sample_wilcoxon",
        TwoGroupMethod::PairedSignTest => "paired_sign_test",
        TwoGroupMethod::OneSampleRatioT { .. } => "one_sample_ratio_t",
        TwoGroupMethod::LognormalWelchT => "lognormal_welch_t",
    }
}

/// Complete list of representative [`TwoGroupMethod`] variants for exhaustiveness checks.
pub const ALL_TWO_GROUP_METHODS: [TwoGroupMethod; 14] = [
    TwoGroupMethod::UnpairedT,
    TwoGroupMethod::WelchT,
    TwoGroupMethod::PairedT,
    TwoGroupMethod::RatioPairedT,
    TwoGroupMethod::LognormalUnpairedT,
    TwoGroupMethod::MannWhitneyU,
    TwoGroupMethod::BrunnerMunzel,
    TwoGroupMethod::WilcoxonSignedRank,
    TwoGroupMethod::KolmogorovSmirnov,
    TwoGroupMethod::OneSampleT { hypothetical: 10.0 },
    TwoGroupMethod::OneSampleWilcoxon { hypothetical: 10.0 },
    TwoGroupMethod::PairedSignTest,
    TwoGroupMethod::OneSampleRatioT { hypothetical: 10.0 },
    TwoGroupMethod::LognormalWelchT,
];

/// Exhaustive canonical sub-method key for every [`OneWayMethod`] variant.
#[must_use]
pub const fn one_way_sub_method_key(method: OneWayMethod) -> &'static str {
    match method {
        OneWayMethod::OrdinaryAnova => "ordinary_anova",
        OneWayMethod::BrownForsytheAndWelch => "brown_forsythe_and_welch",
        OneWayMethod::RepeatedMeasures { .. } => "repeated_measures",
        OneWayMethod::KruskalWallis => "kruskal_wallis",
        OneWayMethod::Friedman => "friedman",
        OneWayMethod::LognormalOrdinary => "lognormal_ordinary",
        OneWayMethod::LognormalWelchBf => "lognormal_welch_bf",
        OneWayMethod::LognormalRepeatedMeasures { .. } => "lognormal_repeated_measures",
    }
}

/// Complete list of representative [`OneWayMethod`] variants for exhaustiveness checks.
pub const ALL_ONE_WAY_METHODS: [OneWayMethod; 8] = [
    OneWayMethod::OrdinaryAnova,
    OneWayMethod::BrownForsytheAndWelch,
    OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
    OneWayMethod::KruskalWallis,
    OneWayMethod::Friedman,
    OneWayMethod::LognormalOrdinary,
    OneWayMethod::LognormalWelchBf,
    OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: false },
];

/// Exhaustive canonical sub-method key for every [`ContingencyMethod`] variant.
#[must_use]
pub const fn contingency_sub_method_key(method: ContingencyMethod) -> &'static str {
    match method {
        ContingencyMethod::PearsonChiSquare { .. } => "pearson_chi_square",
        ContingencyMethod::LikelihoodRatioG2 => "likelihood_ratio_g2",
        ContingencyMethod::FisherExact => "fisher_exact",
        ContingencyMethod::BarnardExact => "barnard_exact",
        ContingencyMethod::CochranArmitageTrend => "cochran_armitage_trend",
        ContingencyMethod::McNemarPaired => "mcnemar_paired",
        ContingencyMethod::CohenKappa { .. } => "cohen_kappa",
        ContingencyMethod::FleissKappa => "fleiss_kappa",
        ContingencyMethod::ExactBinomial => "exact_binomial",
    }
}

/// Complete list of representative [`ContingencyMethod`] variants for exhaustiveness checks.
pub const ALL_CONTINGENCY_METHODS: [ContingencyMethod; 9] = [
    ContingencyMethod::PearsonChiSquare { yates_continuity: false },
    ContingencyMethod::LikelihoodRatioG2,
    ContingencyMethod::FisherExact,
    ContingencyMethod::BarnardExact,
    ContingencyMethod::CochranArmitageTrend,
    ContingencyMethod::McNemarPaired,
    ContingencyMethod::CohenKappa { weighting: curvebook_doc::KappaWeighting::Unweighted },
    ContingencyMethod::FleissKappa,
    ContingencyMethod::ExactBinomial,
];

/// Exhaustive canonical sub-method key for every [`CorrelationMethod`] variant.
#[must_use]
pub const fn correlation_sub_method_key(method: CorrelationMethod) -> &'static str {
    match method {
        CorrelationMethod::Pearson => "correlation_pearson",
        CorrelationMethod::Spearman => "correlation_spearman",
        CorrelationMethod::KendallTauB => "correlation_kendall_tau_b",
    }
}

/// Complete list of [`CorrelationMethod`] variants for exhaustiveness checks.
pub const ALL_CORRELATION_METHODS: [CorrelationMethod; 3] = [CorrelationMethod::Pearson, CorrelationMethod::Spearman, CorrelationMethod::KendallTauB];

/// Key built-in `NonlinearRegression` equation IDs required by `R28.17`.
pub const KEY_NONLINEAR_EQUATIONS: &[&str] = &[
    "straight_line",
    "polynomial_2",
    "polynomial_3",
    "centered_poly_2",
    "centered_poly_3",
    "log_agonist_vs_response_4pl",
    "exponential_growth",
    "michaelis_menten",
];

#[allow(clippy::too_many_arguments)]
const fn row(
    kind: AnalysisKindId,
    sub_method: &'static str,
    shift_y: Applicability,
    scale_y: Applicability,
    shift_x: Applicability,
    row_permutation: Applicability,
    group_swap: Applicability,
    empty_row_insertion: Applicability,
    empty_interior_ar1: Applicability,
    raw_vs_mean_sd_n: Applicability,
) -> ApplicabilityRow {
    ApplicabilityRow {
        key: ScenarioKey::new(kind, sub_method),
        shift_y,
        scale_y,
        shift_x,
        row_permutation,
        group_swap,
        empty_row_insertion,
        empty_interior_ar1,
        raw_vs_mean_sd_n,
    }
}

/// Master applicability matrix keyed by `(AnalysisKindId, sub_method)` covering all `33`
/// [`AnalysisKindId::ALL`] variants, all core method enum variants, and key nonlinear equations.
pub const APPLICABILITY_TABLE: &[ApplicabilityRow] = &[
    // --- TwoGroupComparison (all 14 TwoGroupMethod variants) ---
    row(AnalysisKindId::TwoGroupComparison, "unpaired_t", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::TwoGroupComparison, "welch_t", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::TwoGroupComparison, "paired_t", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::TwoGroupComparison, "ratio_paired_t", NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::TwoGroupComparison, "lognormal_unpaired_t", NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::TwoGroupComparison, "lognormal_welch_t", NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::TwoGroupComparison, "mann_whitney_u", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::TwoGroupComparison, "brunner_munzel", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::TwoGroupComparison, "wilcoxon_signed_rank", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::TwoGroupComparison, "kolmogorov_smirnov", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::TwoGroupComparison, "one_sample_t", APP, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::TwoGroupComparison, "one_sample_wilcoxon", APP, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::TwoGroupComparison, "paired_sign_test", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::TwoGroupComparison, "one_sample_ratio_t", NA_POS_Y, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    // --- OneWayAnova (all 8 OneWayMethod variants + AR(1) REML scenario) ---
    row(AnalysisKindId::OneWayAnova, "ordinary_anova", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::OneWayAnova, "brown_forsythe_and_welch", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::OneWayAnova, "repeated_measures", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::OneWayAnova, "repeated_measures_ar1", APP, APP, NA_NO_X, APP, NA_ORDERED, APP, APP, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::OneWayAnova, "kruskal_wallis", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::OneWayAnova, "friedman", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::OneWayAnova, "lognormal_ordinary", NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::OneWayAnova, "lognormal_welch_bf", NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::OneWayAnova, "lognormal_repeated_measures", NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    // --- Contingency (all 9 ContingencyMethod variants) ---
    row(AnalysisKindId::Contingency, "pearson_chi_square", NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Contingency, "likelihood_ratio_g2", NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Contingency, "fisher_exact", NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Contingency, "barnard_exact", NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(
        AnalysisKindId::Contingency,
        "cochran_armitage_trend",
        NA_COUNTS,
        NA_COUNTS,
        NA_NO_X,
        NA_ORDERED,
        NA_ORDERED,
        APP,
        NA_NOT_AR1,
        NA_NO_MEAN_SD_N,
    ),
    row(AnalysisKindId::Contingency, "mcnemar_paired", NA_COUNTS, NA_COUNTS, NA_NO_X, NA_ORDERED, NA_ORDERED, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Contingency, "cohen_kappa", NA_COUNTS, NA_COUNTS, NA_NO_X, NA_ORDERED, NA_ORDERED, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Contingency, "fleiss_kappa", NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Contingency, "exact_binomial", NA_COUNTS, NA_COUNTS, NA_NO_X, NA_ONE_GRP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    // --- Multivariate (all 3 CorrelationMethod variants + PCA) ---
    row(AnalysisKindId::Multivariate, "correlation_pearson", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Multivariate, "correlation_spearman", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Multivariate, "correlation_kendall_tau_b", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Multivariate, "pca_standardized", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    // --- NonlinearRegression (key equations incl. polynomial_2 / polynomial_3) ---
    row(AnalysisKindId::NonlinearRegression, "straight_line", APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::NonlinearRegression, "polynomial_2", APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::NonlinearRegression, "polynomial_3", APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::NonlinearRegression, "centered_poly_2", APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::NonlinearRegression, "centered_poly_3", APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::NonlinearRegression, "log_agonist_vs_response_4pl", APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::NonlinearRegression, "exponential_growth", NA_FIXED_EQUATION, APP, NA_FIXED_EQUATION, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::NonlinearRegression, "michaelis_menten", NA_FIXED_EQUATION, APP, NA_FIXED_EQUATION, APP, APP, APP, NA_NOT_AR1, APP),
    // --- Remaining 28 AnalysisKindId variants ---
    row(AnalysisKindId::Transform, "default", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::DescriptiveStats, "default", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::OutlierDetection, "default", APP, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::BlandAltman, "default", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::MultipleRowTTests, "default", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::PassingBablok, "default", APP, APP, APP, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::FactorialAnova, "default", APP, APP, NA_NO_X, APP, APP, APP, APP, APP),
    row(AnalysisKindId::NestedComparison, "default", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Survival, "default", NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::RocCurve, "default", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::GeneralizedLinearModel, "default", APP, APP, APP, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::LinearRegression, "default", APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP),
    row(AnalysisKindId::PValueStack, "default", NA_PROB, NA_PROB, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::PowerAnalysis, "default", NA_NO_DATA, NA_NO_DATA, NA_NO_X, NA_NO_DATA, NA_NO_DATA, NA_NO_DATA, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::SimpleLogisticRegression, "default", NA_COUNTS, NA_COUNTS, APP, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::FitSplineLowess, "default", APP, APP, APP, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::LeveneTest, "default", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::AreaUnderCurve, "default", NA_FIXED_EQUATION, APP, APP, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(
        AnalysisKindId::ImportedSnapshot,
        "default",
        NA_NO_DATA,
        NA_NO_DATA,
        NA_NO_X,
        NA_NO_DATA,
        NA_NO_DATA,
        NA_NO_DATA,
        NA_NOT_AR1,
        NA_NO_MEAN_SD_N,
    ),
    row(AnalysisKindId::RowStatistics, "default", APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::FractionOfTotal, "default", NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::CurveCalculus, "default", APP, APP, APP, NA_ORDERED, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(
        AnalysisKindId::MonteCarloSimulation,
        "default",
        NA_NO_DATA,
        NA_NO_DATA,
        NA_NO_X,
        NA_NO_DATA,
        NA_NO_DATA,
        NA_NO_DATA,
        NA_NOT_AR1,
        NA_NO_MEAN_SD_N,
    ),
    row(AnalysisKindId::FrequencyDistribution, "default", APP, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Ancova, "default", APP, APP, APP, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::Manova, "default", APP, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::CompetingRisks, "default", NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
    row(AnalysisKindId::CochranMantelHaenszel, "default", NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N),
];

/// Look up an [`ApplicabilityRow`] by `(AnalysisKindId, sub_method)`.
#[must_use]
pub fn lookup_applicability(kind: AnalysisKindId, sub_method: &str) -> Option<&'static ApplicabilityRow> {
    APPLICABILITY_TABLE.iter().find(|r| r.key.kind == kind && r.key.sub_method == sub_method)
}

/// Verify that [`APPLICABILITY_TABLE`] has no duplicate keys and exhaustively covers:
/// - all `33` [`AnalysisKindId::ALL`] variants,
/// - all [`TwoGroupMethod`] variants,
/// - all [`OneWayMethod`] variants,
/// - all [`ContingencyMethod`] variants,
/// - all [`CorrelationMethod`] variants, and
/// - all [`KEY_NONLINEAR_EQUATIONS`] (`polynomial_2`, `polynomial_3`, etc.).
///
/// # Errors
/// Returns a descriptive error listing the first duplicate or missing scenario.
pub fn verify_applicability_table_exhaustiveness() -> Result<(), String> {
    let mut seen = HashSet::new();
    for entry in APPLICABILITY_TABLE {
        if !seen.insert(entry.key) {
            return Err(format!("duplicate applicability row for ({:?}, {:?})", entry.key.kind, entry.key.sub_method));
        }
    }
    for kind in AnalysisKindId::ALL {
        if !APPLICABILITY_TABLE.iter().any(|r| r.key.kind == kind) {
            return Err(format!("AnalysisKindId::{kind:?} has no entry in APPLICABILITY_TABLE"));
        }
    }
    for m in ALL_TWO_GROUP_METHODS {
        let sub = two_group_sub_method_key(m);
        if lookup_applicability(AnalysisKindId::TwoGroupComparison, sub).is_none() {
            return Err(format!("TwoGroupMethod::{sub} missing from APPLICABILITY_TABLE"));
        }
    }
    for m in ALL_ONE_WAY_METHODS {
        let sub = one_way_sub_method_key(m);
        if lookup_applicability(AnalysisKindId::OneWayAnova, sub).is_none() {
            return Err(format!("OneWayMethod::{sub} missing from APPLICABILITY_TABLE"));
        }
    }
    for m in ALL_CONTINGENCY_METHODS {
        let sub = contingency_sub_method_key(m);
        if lookup_applicability(AnalysisKindId::Contingency, sub).is_none() {
            return Err(format!("ContingencyMethod::{sub} missing from APPLICABILITY_TABLE"));
        }
    }
    for m in ALL_CORRELATION_METHODS {
        let sub = correlation_sub_method_key(m);
        if lookup_applicability(AnalysisKindId::Multivariate, sub).is_none() {
            return Err(format!("CorrelationMethod::{sub} missing from APPLICABILITY_TABLE"));
        }
    }
    for &eq in KEY_NONLINEAR_EQUATIONS {
        if lookup_applicability(AnalysisKindId::NonlinearRegression, eq).is_none() {
            return Err(format!("NonlinearRegression equation `{eq}` missing from APPLICABILITY_TABLE"));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// DataSheet metamorphic transforms
// ---------------------------------------------------------------------------

fn map_cell_number(cell: &mut Cell, f: impl Fn(f64) -> f64) {
    if let CellValue::Number(v) = cell.value
        && v.is_finite()
    {
        cell.value = CellValue::Number(f(v));
    }
}

fn map_datasets_y(data_sets: &mut [DataSetColumn], f: impl Fn(f64) -> f64 + Copy) {
    for ds in data_sets {
        for row in &mut ds.cells {
            for cell in row {
                map_cell_number(cell, f);
            }
        }
    }
}

fn map_nested_groups_y(groups: &mut [NestedGroupColumn], f: impl Fn(f64) -> f64 + Copy) {
    for grp in groups {
        for row in &mut grp.cells {
            for cell in row {
                map_cell_number(cell, f);
            }
        }
    }
}

/// Apply an additive Y shift `y -> y + shift` across numeric Y cells of `sheet`.
///
/// For `MultipleVariables` tables, pass `target_cols` (or empty slice to shift all numeric columns).
#[must_use]
pub fn transform_shift_y(sheet: &DataSheet, shift: f64, target_cols: &[usize]) -> DataSheet {
    let mut out = sheet.clone();
    match &mut out.archetype {
        TableArchetype::Column(t) => map_datasets_y(&mut t.data_sets, |v| v + shift),
        TableArchetype::Xy(t) => map_datasets_y(&mut t.data_sets, |v| v + shift),
        TableArchetype::Grouped(t) => map_datasets_y(&mut t.data_sets, |v| v + shift),
        TableArchetype::Nested(t) => map_nested_groups_y(&mut t.groups, |v| v + shift),
        TableArchetype::MultipleVariables(t) => {
            for (idx, col) in t.variables.iter_mut().enumerate() {
                if target_cols.is_empty() || target_cols.contains(&idx) {
                    for cell in &mut col.cells {
                        map_cell_number(cell, |v| v + shift);
                    }
                }
            }
        }
        TableArchetype::Contingency(_) | TableArchetype::Survival(_) | TableArchetype::PartsOfWhole(_) => {}
    }
    out
}

/// Apply a positive multiplicative Y scale `y -> y * scale` across numeric Y cells of `sheet`.
///
/// For `Survival` tables, scales the survival time column (`times`).
#[must_use]
pub fn transform_scale_y(sheet: &DataSheet, scale: f64, target_cols: &[usize]) -> DataSheet {
    let mut out = sheet.clone();
    match &mut out.archetype {
        TableArchetype::Column(t) => map_datasets_y(&mut t.data_sets, |v| v * scale),
        TableArchetype::Xy(t) => map_datasets_y(&mut t.data_sets, |v| v * scale),
        TableArchetype::Grouped(t) => map_datasets_y(&mut t.data_sets, |v| v * scale),
        TableArchetype::Nested(t) => map_nested_groups_y(&mut t.groups, |v| v * scale),
        TableArchetype::Survival(t) => {
            for cell in &mut t.times {
                map_cell_number(cell, |v| v * scale);
            }
        }
        TableArchetype::MultipleVariables(t) => {
            for (idx, col) in t.variables.iter_mut().enumerate() {
                if target_cols.is_empty() || target_cols.contains(&idx) {
                    for cell in &mut col.cells {
                        map_cell_number(cell, |v| v * scale);
                    }
                }
            }
        }
        TableArchetype::Contingency(_) | TableArchetype::PartsOfWhole(_) => {}
    }
    out
}

/// Apply an additive X shift `x -> x + shift` on `Xy` tables (or specified columns of `MultipleVariables`).
#[must_use]
pub fn transform_shift_x(sheet: &DataSheet, shift: f64, target_cols: &[usize]) -> DataSheet {
    let mut out = sheet.clone();
    match &mut out.archetype {
        TableArchetype::Xy(t) => {
            for row in &mut t.x_cells {
                for cell in row {
                    map_cell_number(cell, |v| v + shift);
                }
            }
        }
        TableArchetype::MultipleVariables(t) => {
            for (idx, col) in t.variables.iter_mut().enumerate() {
                if target_cols.contains(&idx) {
                    for cell in &mut col.cells {
                        map_cell_number(cell, |v| v + shift);
                    }
                }
            }
        }
        TableArchetype::Column(_)
        | TableArchetype::Grouped(_)
        | TableArchetype::Contingency(_)
        | TableArchetype::Survival(_)
        | TableArchetype::PartsOfWhole(_)
        | TableArchetype::Nested(_) => {}
    }
    out
}

fn permute_vec<T: Clone>(items: &mut [T], order: &[usize]) {
    if items.len() != order.len() {
        return;
    }
    let snapshot = items.to_vec();
    for (dst, &src_idx) in items.iter_mut().zip(order.iter()) {
        if let Some(val) = snapshot.get(src_idx) {
            *dst = val.clone();
        }
    }
}

/// Deterministically permute rows of `sheet` using `seed`, preserving row-wise alignment across columns.
#[must_use]
pub fn transform_permute_rows(sheet: &DataSheet, seed: u64) -> DataSheet {
    let mut out = sheet.clone();
    let row_count = out.archetype.row_count();
    if row_count <= 1 {
        return out;
    }
    let mut order: Vec<usize> = (0..row_count).collect();
    let mut rng = DeterministicRng::from_seed(seed);
    rng.shuffle(&mut order);
    if order.iter().enumerate().all(|(i, &v)| i == v) {
        order.reverse();
    }
    match &mut out.archetype {
        TableArchetype::Column(t) => {
            permute_vec(&mut t.row_titles, &order);
            for ds in &mut t.data_sets {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::Xy(t) => {
            permute_vec(&mut t.row_titles, &order);
            permute_vec(&mut t.x_cells, &order);
            for ds in &mut t.data_sets {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::Grouped(t) => {
            permute_vec(&mut t.row_titles, &order);
            for ds in &mut t.data_sets {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::Contingency(t) => {
            permute_vec(&mut t.row_titles, &order);
            for ds in &mut t.data_sets {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::Survival(t) => {
            permute_vec(&mut t.row_titles, &order);
            permute_vec(&mut t.times, &order);
            for ds in &mut t.cohorts {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::PartsOfWhole(t) => {
            permute_vec(&mut t.slice_labels, &order);
            for ds in &mut t.data_sets {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::MultipleVariables(t) => {
            permute_vec(&mut t.row_titles, &order);
            for col in &mut t.variables {
                permute_vec(&mut col.cells, &order);
            }
        }
        TableArchetype::Nested(t) => {
            permute_vec(&mut t.row_titles, &order);
            for grp in &mut t.groups {
                permute_vec(&mut grp.cells, &order);
            }
        }
    }
    out
}

/// Swap two data-set / group columns (`idx_a` and `idx_b`) inside `sheet`.
#[must_use]
pub fn transform_swap_groups(sheet: &DataSheet, idx_a: usize, idx_b: usize) -> DataSheet {
    let mut out = sheet.clone();
    match &mut out.archetype {
        TableArchetype::Column(t) if idx_a < t.data_sets.len() && idx_b < t.data_sets.len() => t.data_sets.swap(idx_a, idx_b),
        TableArchetype::Xy(t) if idx_a < t.data_sets.len() && idx_b < t.data_sets.len() => t.data_sets.swap(idx_a, idx_b),
        TableArchetype::Grouped(t) if idx_a < t.data_sets.len() && idx_b < t.data_sets.len() => t.data_sets.swap(idx_a, idx_b),
        TableArchetype::Contingency(t) if idx_a < t.data_sets.len() && idx_b < t.data_sets.len() => t.data_sets.swap(idx_a, idx_b),
        TableArchetype::Survival(t) if idx_a < t.cohorts.len() && idx_b < t.cohorts.len() => t.cohorts.swap(idx_a, idx_b),
        TableArchetype::MultipleVariables(t) if idx_a < t.variables.len() && idx_b < t.variables.len() => t.variables.swap(idx_a, idx_b),
        TableArchetype::Nested(t) if idx_a < t.groups.len() && idx_b < t.groups.len() => t.groups.swap(idx_a, idx_b),
        _ => {}
    }
    out
}

fn insert_empty_into_datasets(data_sets: &mut [DataSetColumn], pos: usize) {
    for ds in data_sets {
        let width = ds.cells.first().map_or(1, Vec::len);
        let at = pos.min(ds.cells.len());
        ds.cells.insert(at, vec![Cell::empty(); width]);
    }
}

fn insert_empty_into_nested(groups: &mut [NestedGroupColumn], pos: usize) {
    for grp in groups {
        let width = grp.cells.first().map_or(1, Vec::len);
        let at = pos.min(grp.cells.len());
        grp.cells.insert(at, vec![Cell::empty(); width]);
    }
}

/// Insert completely empty rows at each index in `positions` (sorted ascending internally).
///
/// For non-AR(1) analyses, empty rows must be a mathematical no-op.
#[must_use]
pub fn transform_insert_empty_rows(sheet: &DataSheet, positions: &[usize]) -> DataSheet {
    let mut out = sheet.clone();
    let mut sorted = positions.to_vec();
    sorted.sort_unstable();
    for (offset, raw_pos) in sorted.into_iter().enumerate() {
        let pos = raw_pos.saturating_add(offset);
        match &mut out.archetype {
            TableArchetype::Column(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                insert_empty_into_datasets(&mut t.data_sets, pos);
            }
            TableArchetype::Xy(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                let x_width = t.x_cells.first().map_or(1, Vec::len);
                let x_at = pos.min(t.x_cells.len());
                t.x_cells.insert(x_at, vec![Cell::empty(); x_width]);
                insert_empty_into_datasets(&mut t.data_sets, pos);
            }
            TableArchetype::Grouped(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                insert_empty_into_datasets(&mut t.data_sets, pos);
            }
            TableArchetype::Contingency(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                insert_empty_into_datasets(&mut t.data_sets, pos);
            }
            TableArchetype::Survival(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                let t_at = pos.min(t.times.len());
                t.times.insert(t_at, Cell::empty());
                insert_empty_into_datasets(&mut t.cohorts, pos);
            }
            TableArchetype::PartsOfWhole(t) => {
                if !t.slice_labels.is_empty() {
                    let at = pos.min(t.slice_labels.len());
                    t.slice_labels.insert(at, String::new());
                }
                insert_empty_into_datasets(&mut t.data_sets, pos);
            }
            TableArchetype::MultipleVariables(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                for col in &mut t.variables {
                    let c_at = pos.min(col.cells.len());
                    col.cells.insert(c_at, Cell::empty());
                }
            }
            TableArchetype::Nested(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                insert_empty_into_nested(&mut t.groups, pos);
            }
        }
    }
    out
}

/// Insert an empty interior timepoint into a repeated-measures `Grouped` table (inserting an
/// all-missing interior timepoint row, matching `CB-002`) or `Column` table (inserting an
/// all-missing interior timepoint column).
///
/// Unlike [`transform_insert_empty_rows`] on non-AR(1) tables, inserting an empty interior
/// timepoint in a Grouped AR(1) repeated-measures design increases the lag `|i - j|` across the
/// gap and must alter the AR(1) fit.
///
/// # Errors
/// Returns an error if `sheet` is neither `Grouped` nor `Column`, or `insert_at` is not strictly interior.
pub fn transform_insert_empty_interior_ar1_timepoint(sheet: &DataSheet, insert_at: usize, title: &str) -> Result<DataSheet, String> {
    let mut out = sheet.clone();
    match &mut out.archetype {
        TableArchetype::Grouped(t) => {
            let rows = t.row_count();
            if insert_at == 0 || insert_at >= rows {
                return Err(format!("insert_at={insert_at} must be strictly interior in 1..{rows}"));
            }
            if !t.row_titles.is_empty() {
                t.row_titles.insert(insert_at, title.to_owned());
            }
            insert_empty_into_datasets(&mut t.data_sets, insert_at);
            Ok(out)
        }
        TableArchetype::Column(t) => {
            if insert_at == 0 || insert_at >= t.data_sets.len() {
                return Err(format!("insert_at={insert_at} must be strictly interior in 1..{}", t.data_sets.len()));
            }
            let rows = t.row_count();
            let empty_ds = DataSetColumn::new(title, rows, 1).map_err(|e| e.to_string())?;
            t.data_sets.insert(insert_at, empty_ds);
            Ok(out)
        }
        _ => Err("empty interior AR(1) timepoint transform requires a Grouped or Column table".to_owned()),
    }
}

fn sample_mean_sd_n(vals: &[f64]) -> Option<(f64, f64, usize)> {
    let n = vals.len();
    if n == 0 {
        return None;
    }
    let mean = vals.iter().sum::<f64>() / (n as f64);
    let sd = if n >= 2 {
        let ss: f64 = vals.iter().map(|&x| (x - mean).powi(2)).sum();
        (ss / ((n - 1) as f64)).sqrt()
    } else {
        0.0
    };
    Some((mean, sd, n))
}

/// Convert a raw-replicate `Xy`, `Grouped`, or `Column` [`DataSheet`] into an equivalent
/// [`SubcolumnMode::MeanSdN`] summary table (`CB-070`, `CB-071`).
///
/// # Errors
/// Returns an error if the table archetype does not support `MeanSdN` conversion or fails validation.
pub fn raw_replicates_to_mean_sd_n(sheet: &DataSheet) -> Result<DataSheet, String> {
    match &sheet.archetype {
        TableArchetype::Xy(src) => {
            let mut dst = XyTable::new(SubcolumnMode::MeanSdN, src.data_sets.len(), src.row_count()).map_err(|e| e.to_string())?;
            dst.x_title = src.x_title.clone();
            dst.x_mode = src.x_mode.clone();
            dst.x_cells = src.x_cells.clone();
            dst.row_titles = src.row_titles.clone();
            for (d_dst, d_src) in dst.data_sets.iter_mut().zip(src.data_sets.iter()) {
                d_dst.title = d_src.title.clone();
                for (r_dst, r_src) in d_dst.cells.iter_mut().zip(d_src.cells.iter()) {
                    let vals: Vec<f64> = r_src
                        .iter()
                        .filter(|c| !c.excluded)
                        .filter_map(|c| match c.value {
                            CellValue::Number(v) if v.is_finite() => Some(v),
                            _ => None,
                        })
                        .collect();
                    if let Some((mean, sd, n)) = sample_mean_sd_n(&vals) {
                        r_dst[0] = Cell::number(mean);
                        r_dst[1] = Cell::number(sd);
                        r_dst[2] = Cell::number(n as f64);
                    }
                }
            }
            DataSheet::new(sheet.id.clone(), &sheet.title, TableArchetype::Xy(dst)).map_err(|e| e.to_string())
        }
        TableArchetype::Grouped(src) => {
            let mut dst = GroupedTable::new(SubcolumnMode::MeanSdN, src.data_sets.len(), src.row_count()).map_err(|e| e.to_string())?;
            dst.row_titles = src.row_titles.clone();
            for (d_dst, d_src) in dst.data_sets.iter_mut().zip(src.data_sets.iter()) {
                d_dst.title = d_src.title.clone();
                for (r_dst, r_src) in d_dst.cells.iter_mut().zip(d_src.cells.iter()) {
                    let vals: Vec<f64> = r_src
                        .iter()
                        .filter(|c| !c.excluded)
                        .filter_map(|c| match c.value {
                            CellValue::Number(v) if v.is_finite() => Some(v),
                            _ => None,
                        })
                        .collect();
                    if let Some((mean, sd, n)) = sample_mean_sd_n(&vals) {
                        r_dst[0] = Cell::number(mean);
                        r_dst[1] = Cell::number(sd);
                        r_dst[2] = Cell::number(n as f64);
                    }
                }
            }
            DataSheet::new(sheet.id.clone(), &sheet.title, TableArchetype::Grouped(dst)).map_err(|e| e.to_string())
        }
        TableArchetype::Column(src) => {
            let mut dst = ColumnTable::new(curvebook_doc::ColumnDesignHint::PrecomputedError, src.data_sets.len(), 1).map_err(|e| e.to_string())?;
            if !dst.row_titles.is_empty() {
                dst.row_titles[0] = "Summary".to_owned();
            }
            for (d_dst, d_src) in dst.data_sets.iter_mut().zip(src.data_sets.iter()) {
                d_dst.title = d_src.title.clone();
                let vals: Vec<f64> = d_src
                    .cells
                    .iter()
                    .filter_map(|r| r.first())
                    .filter(|c| !c.excluded)
                    .filter_map(|c| match c.value {
                        CellValue::Number(v) if v.is_finite() => Some(v),
                        _ => None,
                    })
                    .collect();
                if let Some((mean, sd, n)) = sample_mean_sd_n(&vals) {
                    d_dst.cells[0][0] = Cell::number(mean);
                    d_dst.cells[0][1] = Cell::number(sd);
                    d_dst.cells[0][2] = Cell::number(n as f64);
                }
            }
            DataSheet::new(sheet.id.clone(), &sheet.title, TableArchetype::Column(dst)).map_err(|e| e.to_string())
        }
        _ => Err("raw_replicates_to_mean_sd_n supports Column, Xy, and Grouped tables".to_owned()),
    }
}

/// Build a simple `Column` table directly from `(title, values)` pairs without panicking.
///
/// # Errors
/// Returns a string error if constructing the [`ColumnTable`] or [`DataSheet`] fails.
pub fn build_column_sheet(id: &str, title: &str, hint: curvebook_doc::ColumnDesignHint, cols: &[(&str, &[f64])]) -> Result<DataSheet, String> {
    let rows = cols.iter().map(|(_, vs)| vs.len()).max().unwrap_or(1).max(1);
    let mut table = ColumnTable::new(hint, cols.len().max(1), rows).map_err(|e| e.to_string())?;
    for (ds, (name, vals)) in table.data_sets.iter_mut().zip(cols.iter()) {
        ds.title = (*name).to_owned();
        for (row, &v) in ds.cells.iter_mut().zip(vals.iter()) {
            row[0] = Cell::number(v);
        }
    }
    DataSheet::new(curvebook_doc::SheetId::new(id), title, TableArchetype::Column(table)).map_err(|e| e.to_string())
}

/// Build a `MultipleVariables` table from `(name, values)` numeric columns.
///
/// # Errors
/// Returns a string error if constructing the [`MultipleVariablesTable`] or [`DataSheet`] fails.
pub fn build_mv_numeric_sheet(id: &str, title: &str, cols: &[(&str, &[f64])]) -> Result<DataSheet, String> {
    let rows = cols.iter().map(|(_, vs)| vs.len()).max().unwrap_or(1).max(1);
    let mut table = MultipleVariablesTable::new(cols.len().max(1), rows).map_err(|e| e.to_string())?;
    for (var, (name, vals)) in table.variables.iter_mut().zip(cols.iter()) {
        var.title = (*name).to_owned();
        for (cell, &v) in var.cells.iter_mut().zip(vals.iter()) {
            *cell = Cell::number(v);
        }
    }
    DataSheet::new(curvebook_doc::SheetId::new(id), title, TableArchetype::MultipleVariables(table)).map_err(|e| e.to_string())
}

/// Build a two-group `Survival` table from `(time, event_group_a, event_group_b)` triples.
///
/// # Errors
/// Returns a string error if constructing the [`SurvivalTable`] or [`DataSheet`] fails.
pub fn build_survival_sheet(
    id: &str,
    title: &str,
    group_a: &str,
    group_b: &str,
    rows_data: &[(f64, Option<f64>, Option<f64>)],
) -> Result<DataSheet, String> {
    let mut table = SurvivalTable::new(2, rows_data.len().max(1)).map_err(|e| e.to_string())?;
    table.cohorts[0].title = group_a.to_owned();
    table.cohorts[1].title = group_b.to_owned();
    for (idx, &(t, ev_a, ev_b)) in rows_data.iter().enumerate() {
        table.times[idx] = Cell::number(t);
        if let Some(a) = ev_a {
            table.cohorts[0].cells[idx][0] = Cell::number(a);
        }
        if let Some(b) = ev_b {
            table.cohorts[1].cells[idx][0] = Cell::number(b);
        }
    }
    DataSheet::new(curvebook_doc::SheetId::new(id), title, TableArchetype::Survival(table)).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Typed ResultSheet::lookup_scalar relation assertions
// ---------------------------------------------------------------------------

/// Expected mathematical relationship between a baseline and transformed scalar looked up via
/// [`ResultSheet::lookup_scalar`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScalarExpectation {
    /// `actual == base`.
    Invariant,
    /// `actual == base + delta`.
    ShiftedBy(f64),
    /// `actual == base * factor`.
    ScaledBy(f64),
    /// `actual == -base`.
    Negated,
    /// `actual == 1.0 / base`.
    Reciprocal,
    /// `|actual - base| >= min_delta` (used for AR(1) interior empty timepoint lag change).
    DiffersByAtLeast(f64),
}

/// Specification for one typed [`ResultSheet::lookup_scalar`] metamorphic comparison.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScalarCheck {
    /// Exact scalar key passed to [`ResultSheet::lookup_scalar`].
    pub key: &'static str,
    /// Optional dataset index passed to [`ResultSheet::lookup_scalar`].
    pub data_set_index: Option<usize>,
    /// Expected mathematical relationship.
    pub expectation: ScalarExpectation,
    /// Absolute tolerance.
    pub abs_tol: f64,
    /// Relative tolerance.
    pub rel_tol: f64,
}

impl ScalarCheck {
    /// Construct an invariant scalar check (`actual == base`).
    #[must_use]
    pub const fn invariant(key: &'static str, data_set_index: Option<usize>, abs_tol: f64, rel_tol: f64) -> Self {
        Self { key, data_set_index, expectation: ScalarExpectation::Invariant, abs_tol, rel_tol }
    }
}

/// Verify a single metamorphic relation using strictly typed [`ResultSheet::lookup_scalar`] lookups.
///
/// # Errors
/// Returns a descriptive error if either sheet is not `UpToDate`, if the scalar key is missing,
/// or if the transformed value violates [`ScalarCheck::expectation`].
pub fn check_scalar_relation(base: &ResultSheet, transformed: &ResultSheet, check: &ScalarCheck, label: &str) -> Result<(), String> {
    if !base.is_computed_up_to_date() {
        return Err(format!("{label}: baseline sheet `{}` is not UpToDate ({:?})", base.id.as_str(), base.status));
    }
    if !transformed.is_computed_up_to_date() {
        return Err(format!("{label}: transformed sheet `{}` is not UpToDate ({:?})", transformed.id.as_str(), transformed.status));
    }
    let Some(base_val) = base.lookup_scalar(check.key, check.data_set_index) else {
        return Err(format!("{label}: baseline sheet missing scalar {:?} (ds={:?})", check.key, check.data_set_index));
    };
    let Some(actual) = transformed.lookup_scalar(check.key, check.data_set_index) else {
        return Err(format!("{label}: transformed sheet missing scalar {:?} (ds={:?})", check.key, check.data_set_index));
    };

    match check.expectation {
        ScalarExpectation::Invariant => {
            if !approx_eq(actual, base_val, check.abs_tol, check.rel_tol) {
                return Err(format!(
                    "{label}: scalar {:?} expected invariant base={base_val:.12e}, got actual={actual:.12e} (abs_tol={:.2e}, rel_tol={:.2e})",
                    check.key, check.abs_tol, check.rel_tol
                ));
            }
        }
        ScalarExpectation::ShiftedBy(delta) => {
            let expected = base_val + delta;
            if !approx_eq(actual, expected, check.abs_tol, check.rel_tol) {
                return Err(format!("{label}: scalar {:?} expected base+({delta:+.3e})={expected:.12e}, got {actual:.12e}", check.key));
            }
        }
        ScalarExpectation::ScaledBy(factor) => {
            let expected = base_val * factor;
            if !approx_eq(actual, expected, check.abs_tol, check.rel_tol) {
                return Err(format!("{label}: scalar {:?} expected base*({factor:.3e})={expected:.12e}, got {actual:.12e}", check.key));
            }
        }
        ScalarExpectation::Negated => {
            let expected = -base_val;
            if !approx_eq(actual, expected, check.abs_tol, check.rel_tol) {
                return Err(format!("{label}: scalar {:?} expected -base={expected:.12e}, got {actual:.12e}", check.key));
            }
        }
        ScalarExpectation::Reciprocal => {
            if base_val == 0.0 || !base_val.is_finite() {
                return Err(format!("{label}: scalar {:?} cannot invert base={base_val}", check.key));
            }
            let expected = 1.0 / base_val;
            if !approx_eq(actual, expected, check.abs_tol, check.rel_tol) {
                return Err(format!("{label}: scalar {:?} expected 1/base={expected:.12e}, got {actual:.12e}", check.key));
            }
        }
        ScalarExpectation::DiffersByAtLeast(min_delta) => {
            let diff = (actual - base_val).abs();
            if !diff.is_finite() || diff < min_delta {
                return Err(format!(
                    "{label}: scalar {:?} expected |actual - base| >= {min_delta:.3e}, got base={base_val:.12e}, actual={actual:.12e} (diff={diff:.3e})",
                    check.key
                ));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Universal ResultSheet internal-coherence pass
// ---------------------------------------------------------------------------

/// A single internal-coherence violation discovered on a [`ResultSheet`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoherenceViolation {
    /// Machine-readable violation category code.
    pub code: &'static str,
    /// Human-readable diagnostic details.
    pub detail: String,
}

impl CoherenceViolation {
    fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self { code, detail: detail.into() }
    }
}

/// Run the universal internal-coherence pass over `sheet`:
/// 1. Status & scalar-hook hygiene (`lookup_scalar` returns `None` when not `UpToDate` or imported; all scalars finite).
/// 2. Tab cell finiteness, `PValue` bounds `[0, 1]`, and ordered `ConfidenceInterval` bounds.
/// 3. `P < alpha` vs matching CI agreement (TOST scalars, two-group CIs, pairwise comparisons, Cohen's kappa).
/// 4. `AIC`/`BIC` vs reported log-likelihood and `k` (`CB-135`).
/// 5. Finite-sample rank/permutation `P > 0` (`CB-171`).
/// 6. Self-correlation diagonal sanity (`CB-172`).
#[must_use]
pub fn check_result_sheet_coherence(sheet: &ResultSheet) -> Vec<CoherenceViolation> {
    let mut violations = Vec::new();
    check_status_and_scalars(sheet, &mut violations);
    if !sheet.is_computed_up_to_date() {
        return violations;
    }
    check_tab_cells(sheet, &mut violations);
    check_ci_pvalue_agreement(sheet, &mut violations);
    check_aic_bic_loglik_coherence(sheet, &mut violations);
    check_finite_sample_rank_p_positive(sheet, &mut violations);
    check_correlation_diagonal_sanity(sheet, &mut violations);
    violations
}

fn check_status_and_scalars(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    if !sheet.is_computed_up_to_date() {
        if let Some(first) = sheet.scalars.first()
            && sheet.lookup_scalar(&first.key, first.data_set_index).is_some()
        {
            violations.push(CoherenceViolation::new(
                "status_scalar_leak",
                format!("non-UpToDate/imported sheet `{}` leaked scalar `{}` via lookup_scalar", sheet.id.as_str(), first.key),
            ));
        }
        return;
    }
    for s in &sheet.scalars {
        if !s.value.is_finite() {
            violations.push(CoherenceViolation::new(
                "scalar_non_finite",
                format!("sheet `{}` scalar `{}` is non-finite ({})", sheet.id.as_str(), s.key, s.value),
            ));
        }
    }
}

fn check_tab_cells(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    for tab in &sheet.tabs {
        for (r_idx, row) in tab.rows.iter().enumerate() {
            for (c_idx, cell) in row.iter().enumerate() {
                match cell {
                    ResultCell::Number { value, .. } if !value.is_finite() => {
                        violations.push(CoherenceViolation::new(
                            "cell_non_finite",
                            format!("tab `{}`[{r_idx},{c_idx}] has non-finite number {value}", tab.id),
                        ));
                    }
                    ResultCell::PValue { raw, .. } if !raw.is_finite() || !(0.0..=1.0).contains(raw) => {
                        violations.push(CoherenceViolation::new(
                            "pvalue_out_of_range",
                            format!("tab `{}`[{r_idx},{c_idx}] has invalid p-value {raw}", tab.id),
                        ));
                    }
                    ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) }
                        if !lo.is_finite() || !hi.is_finite() || *lo > *hi + 1e-12 =>
                    {
                        violations
                            .push(CoherenceViolation::new("ci_inverted", format!("tab `{}`[{r_idx},{c_idx}] has invalid CI [{lo}, {hi}]", tab.id)));
                    }
                    _ => {}
                }
            }
        }
    }
}

fn check_ci_pvalue_agreement(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    let alpha = sheet.analysis.confidence_level.alpha();

    // 1. TOST equivalence duality via typed scalars.
    if let (Some(p_tost), Some(ci_lo), Some(ci_hi), Some(b_lo), Some(b_hi)) = (
        sheet.lookup_scalar("TostPValue", None),
        sheet.lookup_scalar("TostCiLower", None),
        sheet.lookup_scalar("TostCiUpper", None),
        sheet.lookup_scalar("TostBoundLowerRaw", None),
        sheet.lookup_scalar("TostBoundUpperRaw", None),
    ) && (p_tost - alpha).abs() > 1e-8
    {
        let p_equiv = p_tost < alpha;
        let ci_inside = ci_lo > b_lo && ci_hi < b_hi;
        if p_equiv != ci_inside {
            violations.push(CoherenceViolation::new(
                "ci_pvalue_disagreement",
                format!("TOST p={p_tost:.6e} (< alpha={alpha}) disagrees with CI [{ci_lo}, {ci_hi}] vs bounds [{b_lo}, {b_hi}]"),
            ));
        }
    }

    // 2. Parametric two-sided TwoGroupComparison: PValue vs MainSummary CI around null (0.0 or 1.0 or hypothetical).
    if let AnalysisKind::TwoGroupComparison(spec) = &sheet.analysis.kind
        && spec.effective_alternative() == AlternativeHypothesis::TwoSided
        && let Some(null_val) = two_group_exact_dual_null(spec.method)
        && let Some(p_val) = sheet.lookup_scalar("PValue", None)
        && (p_val - alpha).abs() > 1e-8
        && let Some((lo, hi)) = find_primary_ci_in_main_summary(sheet)
    {
        let rejects = p_val < alpha;
        let excludes_null = lo > null_val || hi < null_val;
        if rejects != excludes_null {
            violations.push(CoherenceViolation::new(
                "ci_pvalue_disagreement",
                format!("TwoGroup {:?}: p={p_val:.6e} (alpha={alpha}) disagrees with CI [{lo:.6e}, {hi:.6e}] around null={null_val}", spec.method),
            ));
        }
    }

    // 3. Pairwise comparison records: non-FDR significance flag must agree with raw_p_or_q < alpha.
    for pw in &sheet.pairwise_comparisons {
        if !pw.raw_p_or_q.is_finite() || !(0.0..=1.0).contains(&pw.raw_p_or_q) {
            violations.push(CoherenceViolation::new(
                "pvalue_out_of_range",
                format!("pairwise `{}` vs `{}` has invalid raw_p_or_q={}", pw.label_a, pw.label_b, pw.raw_p_or_q),
            ));
            continue;
        }
        if !pw.is_fdr_q && (pw.raw_p_or_q - alpha).abs() > 1e-8 {
            let expected_sig = pw.raw_p_or_q < alpha;
            if pw.significant != expected_sig {
                violations.push(CoherenceViolation::new(
                    "ci_pvalue_disagreement",
                    format!(
                        "pairwise `{}` vs `{}`: significant={} disagrees with raw_p={:.6e} vs alpha={alpha}",
                        pw.label_a, pw.label_b, pw.significant, pw.raw_p_or_q
                    ),
                ));
            }
        }
    }
}

fn two_group_exact_dual_null(method: TwoGroupMethod) -> Option<f64> {
    match method {
        TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT | TwoGroupMethod::PairedT => Some(0.0),
        TwoGroupMethod::RatioPairedT | TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT => Some(1.0),
        TwoGroupMethod::OneSampleT { hypothetical } => Some(hypothetical),
        TwoGroupMethod::OneSampleRatioT { .. } => Some(1.0),
        TwoGroupMethod::MannWhitneyU
        | TwoGroupMethod::BrunnerMunzel
        | TwoGroupMethod::WilcoxonSignedRank
        | TwoGroupMethod::KolmogorovSmirnov
        | TwoGroupMethod::OneSampleWilcoxon { .. }
        | TwoGroupMethod::PairedSignTest => None,
    }
}

fn find_primary_ci_in_main_summary(sheet: &ResultSheet) -> Option<(f64, f64)> {
    let tab = sheet.tabs.iter().find(|t| t.kind == ResultTabKind::MainSummary)?;
    for row in &tab.rows {
        for cell in row {
            if let ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) } = *cell {
                return Some((lo, hi));
            }
        }
    }
    None
}

fn check_aic_bic_loglik_coherence(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    // 1. REML mixed models (CB-135): AIC = -2 * ll_full + 2 * k with integer k >= 1.
    if let (Some(ll_full), Some(aic)) = (sheet.lookup_scalar("REML log-likelihood (full)", None), sheet.lookup_scalar("REML AIC", None)) {
        let implied_k = 0.5 * (aic + 2.0 * ll_full);
        let rounded_k = implied_k.round();
        if !implied_k.is_finite() || rounded_k < 1.0 || (implied_k - rounded_k).abs() > 1e-3 {
            violations.push(CoherenceViolation::new(
                "aic_bic_ll_mismatch",
                format!(
                    "REML AIC ({aic:.6}) and REML log-likelihood (full) ({ll_full:.6}) imply non-integer parameter count k={implied_k:.6} (CB-135)"
                ),
            ));
        } else if let Some(bic) = sheet.lookup_scalar("REML BIC", None) {
            // BIC = -2 * ll_full + k * ln(n_eff) => ln(n_eff) = (BIC + 2 * ll_full) / k >= 0 (for n_eff >= 1).
            let ln_n = (bic + 2.0 * ll_full) / rounded_k;
            if !ln_n.is_finite() || ln_n < -1e-6 {
                violations.push(CoherenceViolation::new(
                    "aic_bic_ll_mismatch",
                    format!("REML BIC ({bic:.6}) inconsistent with ll_full ({ll_full:.6}) and k={rounded_k} (implied ln(n)={ln_n:.6})"),
                ));
            }
        }
    }

    // 2. GLM / Cox models: Log-likelihood (model) vs AIC.
    if let (Some(ll), Some(aic)) = (sheet.lookup_scalar("Log-likelihood (model)", None), sheet.lookup_scalar("AIC", None)) {
        let implied_k = 0.5 * (aic + 2.0 * ll);
        let rounded_k = implied_k.round();
        if !implied_k.is_finite() || rounded_k < 1.0 || (implied_k - rounded_k).abs() > 1e-3 {
            violations.push(CoherenceViolation::new(
                "aic_bic_ll_mismatch",
                format!("AIC ({aic:.6}) and Log-likelihood (model) ({ll:.6}) imply non-integer parameter count k={implied_k:.6}"),
            ));
        }
    }
}

fn check_finite_sample_rank_p_positive(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    let Some(method) = sheet.runtime_p_value_method() else {
        return;
    };
    let must_be_strictly_positive = matches!(
        method,
        RuntimePValueMethod::ExactConditionalPermutation
            | RuntimePValueMethod::ExactSignedRank
            | RuntimePValueMethod::ExactSmirnov
            | RuntimePValueMethod::ExactHypergeometric
            | RuntimePValueMethod::ExactPermutation { .. }
            | RuntimePValueMethod::MonteCarloPermutation { .. }
            | RuntimePValueMethod::ExactMannWhitneyRank
    );
    if !must_be_strictly_positive {
        return;
    }
    for s in &sheet.scalars {
        let k = s.key.to_ascii_lowercase();
        if (k == "pvalue" || k == "p_value" || k == "p value" || k.ends_with(" p") || k.ends_with(" p value")) && s.value <= 0.0 {
            violations.push(CoherenceViolation::new(
                "finite_sample_zero_p",
                format!("exact/permutation method {method:?} reported non-positive scalar `{}`={} (CB-171)", s.key, s.value),
            ));
        }
    }
    for tab in &sheet.tabs {
        for (r_idx, row) in tab.rows.iter().enumerate() {
            for (c_idx, cell) in row.iter().enumerate() {
                if let ResultCell::PValue { raw, .. } = *cell
                    && raw <= 0.0
                {
                    violations.push(CoherenceViolation::new(
                        "finite_sample_zero_p",
                        format!("exact/permutation method {method:?} reported PValue={raw} in tab `{}`[{r_idx},{c_idx}] (CB-171)", tab.id),
                    ));
                }
            }
        }
    }
}

fn check_correlation_diagonal_sanity(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    if let Some(tab_r) = sheet.tabs.iter().find(|t| t.id == "corr-matrix-r") {
        let n = tab_r.rows.len();
        for i in 0..n {
            if tab_r.rows[i].len() != n {
                violations.push(CoherenceViolation::new(
                    "corr_matrix_not_square",
                    format!("corr-matrix-r row {i} has len {}, expected {n}", tab_r.rows[i].len()),
                ));
                continue;
            }
            if let Some(diag) = tab_r.rows[i][i].as_f64()
                && (diag - 1.0).abs() > 1e-12
            {
                violations.push(CoherenceViolation::new(
                    "corr_diagonal_sanity",
                    format!("corr-matrix-r diagonal [{i},{i}] is {diag}, expected 1.0 (CB-172)"),
                ));
            }
            for j in (i + 1)..n {
                if let (Some(rij), Some(rji)) = (tab_r.rows[i][j].as_f64(), tab_r.rows[j][i].as_f64()) {
                    if !approx_eq(rij, rji, 1e-12, 1e-12) {
                        violations
                            .push(CoherenceViolation::new("corr_matrix_asymmetric", format!("corr-matrix-r [{i},{j}]={rij} != [{j},{i}]={rji}")));
                    }
                    if rij.abs() > 1.0 + 1e-12 {
                        violations.push(CoherenceViolation::new("corr_out_of_bounds", format!("corr-matrix-r [{i},{j}]={rij} outside [-1, 1]")));
                    }
                }
            }
        }
    }

    for tab_id in ["corr-matrix-p", "corr-matrix-fdr"] {
        if let Some(tab_p) = sheet.tabs.iter().find(|t| t.id == tab_id) {
            for (i, row) in tab_p.rows.iter().enumerate() {
                if let Some(diag_cell) = row.get(i)
                    && !matches!(diag_cell, ResultCell::Empty)
                {
                    violations.push(CoherenceViolation::new(
                        "corr_diagonal_sanity",
                        format!("{tab_id} diagonal [{i},{i}] must be Empty, got {diag_cell:?} (CB-172)"),
                    ));
                }
            }
        }
    }
}

/// Check `methods_report` honesty for `Failed` (`CB-112`) and `Imported` (`CB-113`) result sheets.
#[must_use]
pub fn check_methods_report_honesty(sheet: &ResultSheet, report_text: &str) -> Vec<CoherenceViolation> {
    let mut violations = Vec::new();
    let lower = report_text.to_ascii_lowercase();

    if matches!(sheet.status, ResultStatus::Failed { .. }) {
        let discloses_failure = lower.contains("failed") || lower.contains("did not complete") || lower.contains("could not");
        if !discloses_failure {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Failed sheet `{}` does not disclose failure (CB-112)", sheet.id.as_str()),
            ));
        }
        if lower.contains("was performed") || lower.contains("were computed") {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Failed sheet `{}` falsely claims analysis was performed/computed (CB-112)", sheet.id.as_str()),
            ));
        }
    }

    let is_imported = sheet.provenance.is_imported()
        || matches!(sheet.status, ResultStatus::Imported | ResultStatus::ImportedStale)
        || matches!(sheet.analysis.kind, AnalysisKind::ImportedSnapshot(_));
    if is_imported {
        let discloses_imported = lower.contains("imported") || lower.contains("snapshot");
        if !discloses_imported {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Imported sheet `{}` does not disclose imported provenance (CB-113)", sheet.id.as_str()),
            ));
        }
        let falsely_claims_computed =
            lower.contains("was performed in curvebook") || (lower.contains("computed by curvebook") && !lower.contains("not computed by curvebook"));
        if falsely_claims_computed {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Imported sheet `{}` falsely claims CurveBook performed it (CB-113)", sheet.id.as_str()),
            ));
        }
    }

    violations
}

/// Verify that a `Failed` [`ResultSheet`] carries the expected typed [`ErrorCode`] (`CB-104`, `CB-178`).
///
/// # Errors
/// Returns a [`CoherenceViolation`] if the sheet is not `Failed` or carries the wrong [`ErrorCode`].
pub fn check_failed_error_classification(sheet: &ResultSheet, expected: ErrorCode) -> Result<(), CoherenceViolation> {
    match &sheet.status {
        ResultStatus::Failed { code, message } => {
            if *code == expected {
                Ok(())
            } else {
                Err(CoherenceViolation::new(
                    "error_classification_mismatch",
                    format!("sheet `{}` failed with code {:?} (expected {:?}): {message}", sheet.id.as_str(), code, expected),
                ))
            }
        }
        other => Err(CoherenceViolation::new(
            "error_classification_mismatch",
            format!("sheet `{}` expected Failed({expected:?}), got {other:?}", sheet.id.as_str()),
        )),
    }
}

/// Assert that `sheet` has zero internal-coherence violations.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_result_sheet_coherent(sheet: &ResultSheet, label: &str) {
    let violations = check_result_sheet_coherence(sheet);
    if !violations.is_empty() {
        let summary: Vec<String> = violations.iter().map(|v| format!("[{}] {}", v.code, v.detail)).collect();
        panic!("{label}: ResultSheet internal-coherence failure(s):\n{}", summary.join("\n"));
    }
}

/// Extract a canonical [`AnalysisKindId`] from an [`AnalysisSpec`].
#[must_use]
pub const fn spec_kind_id(spec: &AnalysisSpec) -> AnalysisKindId {
    AnalysisKindId::from_kind(&spec.kind)
}

// ---------------------------------------------------------------------------
// Strict xfail ledger (turns red as soon as a tracked CB-* bug is fixed)
// ---------------------------------------------------------------------------

/// One tracked expected failure in the strict `xfail` ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XfailEntry {
    /// Audit ledger identifier (e.g. `"CB-179"`).
    pub id: &'static str,
    /// Stable case key matching the driver's case identifier.
    pub case_key: &'static str,
    /// Concise explanation of the open defect.
    pub reason: &'static str,
}

/// Outcome of evaluating a single test case against an [`XfailLedger`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XfailOutcome {
    /// Case was not in the ledger and passed.
    Passed,
    /// Case was in the ledger and failed as expected.
    ExpectedFailure {
        /// Audit ledger identifier.
        id: &'static str,
        /// Captured failure message.
        detail: String,
    },
    /// Case was not in the ledger and failed.
    UnexpectedFailure {
        /// Captured failure message.
        detail: String,
    },
    /// Case was in the ledger but passed — strict xfail turns red so the ledger stays clean.
    UnexpectedPass {
        /// Audit ledger identifier that can now be removed.
        id: &'static str,
    },
}

/// Strict `xfail` ledger that treats unexpected passes as test failures.
#[derive(Debug, Clone, Copy)]
pub struct XfailLedger {
    entries: &'static [XfailEntry],
}

impl XfailLedger {
    /// Construct a new strict ledger from a static slice of [`XfailEntry`] items.
    #[must_use]
    pub const fn new(entries: &'static [XfailEntry]) -> Self {
        Self { entries }
    }

    /// Look up an entry by `case_key`.
    #[must_use]
    pub fn find(&self, case_key: &str) -> Option<&'static XfailEntry> {
        self.entries.iter().find(|e| e.case_key == case_key)
    }

    /// Evaluate a case result against the ledger.
    #[must_use]
    pub fn evaluate(&self, case_key: &str, result: Result<(), String>) -> XfailOutcome {
        match (self.find(case_key), result) {
            (None, Ok(())) => XfailOutcome::Passed,
            (None, Err(detail)) => XfailOutcome::UnexpectedFailure { detail },
            (Some(entry), Err(detail)) => XfailOutcome::ExpectedFailure { id: entry.id, detail },
            (Some(entry), Ok(())) => XfailOutcome::UnexpectedPass { id: entry.id },
        }
    }

    /// Assert that all evaluated outcomes are either `Passed` or `ExpectedFailure`, and fail loudly
    /// on any `UnexpectedFailure` or `UnexpectedPass` (strict xfail).
    #[track_caller]
    #[allow(clippy::panic)]
    pub fn assert_outcomes(&self, outcomes: &[(&str, XfailOutcome)], suite_label: &str) {
        let mut errors = Vec::new();
        for (case_key, outcome) in outcomes {
            match outcome {
                XfailOutcome::Passed | XfailOutcome::ExpectedFailure { .. } => {}
                XfailOutcome::UnexpectedFailure { detail } => {
                    errors.push(format!("FAIL [{case_key}]: {detail}"));
                }
                XfailOutcome::UnexpectedPass { id } => {
                    errors.push(format!("STRICT XFAIL PASSED [{case_key}] ({id}): remove `{id}` from xfail ledger now that it is fixed"));
                }
            }
        }
        if !errors.is_empty() {
            panic!("{suite_label}: {} failure(s):\n{}", errors.len(), errors.join("\n"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        APPLICABILITY_TABLE, RelationKind, ScalarCheck, ScalarExpectation, XfailEntry, XfailLedger, XfailOutcome, build_column_sheet,
        check_failed_error_classification, check_methods_report_honesty, check_result_sheet_coherence, check_scalar_relation, lookup_applicability,
        raw_replicates_to_mean_sd_n, stress_scale_y_factors, transform_insert_empty_interior_ar1_timepoint, transform_insert_empty_rows,
        transform_permute_rows, transform_scale_y, transform_shift_y, transform_swap_groups, verify_applicability_table_exhaustiveness,
    };
    use curvebook_doc::{
        AnalysisKind, AnalysisKindId, AnalysisSpec, ColumnDesignHint, ErrorCode, ResultCell, ResultProvenance, ResultScalarEntry, ResultSheet,
        ResultStatus, ResultTab, ResultTabKind, RuntimePValueMethod, SheetId, TableArchetype, TwoGroupMethod, TwoGroupSpec,
    };

    #[test]
    fn applicability_table_is_exhaustive_across_all_kinds_and_core_enums() {
        assert_eq!(verify_applicability_table_exhaustiveness(), Ok(()));
        assert!(APPLICABILITY_TABLE.len() >= AnalysisKindId::COUNT);
        let poly2 = lookup_applicability(AnalysisKindId::NonlinearRegression, "polynomial_2");
        let poly3 = lookup_applicability(AnalysisKindId::NonlinearRegression, "polynomial_3");
        assert!(poly2.is_some_and(|r| r.applicability_of(RelationKind::ShiftX).is_applicable()));
        assert!(poly3.is_some_and(|r| r.applicability_of(RelationKind::ShiftX).is_applicable()));
        let ar1 = lookup_applicability(AnalysisKindId::OneWayAnova, "repeated_measures_ar1");
        assert!(ar1.is_some_and(|r| r.applicability_of(RelationKind::EmptyInteriorAr1Timepoint).is_applicable()));
    }

    #[test]
    fn stress_scale_y_factors_include_2_pow_900_and_1e_neg_200() {
        let [hi, lo] = stress_scale_y_factors();
        assert!(hi.is_finite() && hi > 1.0e270);
        assert!(lo.is_finite() && lo > 0.0 && lo <= 1.0e-200);
    }

    #[test]
    fn strict_xfail_ledger_detects_unexpected_pass_and_unexpected_failure() {
        static ENTRIES: &[XfailEntry] = &[XfailEntry { id: "CB-999", case_key: "known_bug", reason: "demo" }];
        let ledger = XfailLedger::new(ENTRIES);
        assert_eq!(ledger.evaluate("clean_case", Ok(())), XfailOutcome::Passed);
        assert!(matches!(ledger.evaluate("known_bug", Err("still broken".to_owned())), XfailOutcome::ExpectedFailure { id: "CB-999", .. }));
        assert_eq!(ledger.evaluate("known_bug", Ok(())), XfailOutcome::UnexpectedPass { id: "CB-999" });
        assert!(matches!(ledger.evaluate("new_bug", Err("boom".to_owned())), XfailOutcome::UnexpectedFailure { .. }));
    }

    #[test]
    fn datasheet_transforms_preserve_structure_and_convert_mean_sd_n() {
        let sheet = build_column_sheet("c1", "Col", ColumnDesignHint::PairedRepeatedMeasures, &[("T0", &[1.0, 2.0, 3.0]), ("T1", &[4.0, 5.0, 6.0])]);
        let sheet = match sheet {
            Ok(s) => s,
            Err(e) => panic!("build_column_sheet failed: {e}"),
        };
        let shifted = transform_shift_y(&sheet, 10.0, &[]);
        let scaled = transform_scale_y(&sheet, 2.0, &[]);
        let permuted = transform_permute_rows(&sheet, 42);
        let swapped = transform_swap_groups(&sheet, 0, 1);
        let with_empty = transform_insert_empty_rows(&sheet, &[1]);
        let with_ar1_gap = transform_insert_empty_interior_ar1_timepoint(&sheet, 1, "Gap");
        let summary = raw_replicates_to_mean_sd_n(&sheet);

        assert_eq!(shifted.archetype.row_count(), 3);
        assert_eq!(scaled.archetype.row_count(), 3);
        assert_eq!(permuted.archetype.row_count(), 3);
        assert_eq!(swapped.archetype.column_count(), 2);
        assert_eq!(with_empty.archetype.row_count(), 4);
        assert!(with_ar1_gap.is_ok_and(|s| s.archetype.column_count() == 3));
        assert!(summary.is_ok_and(|s| matches!(s.archetype, TableArchetype::Column(_))));
    }

    #[test]
    fn coherence_pass_catches_aic_mismatch_zero_exact_p_corr_diag_and_methods_dishonesty() {
        let spec = AnalysisSpec::new(
            SheetId::new("r1"),
            SheetId::new("d1"),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..TwoGroupSpec::default() }),
        )
        .unwrap_or_else(|e| panic!("AnalysisSpec::new: {e}"));
        let mut sheet = ResultSheet::new(spec).unwrap_or_else(|e| panic!("ResultSheet::new: {e}"));
        sheet.status = ResultStatus::UpToDate;
        sheet.p_value_method = Some(RuntimePValueMethod::ExactConditionalPermutation);
        sheet.scalars.push(ResultScalarEntry { key: "PValue".to_owned(), data_set_index: None, value: 0.0, units: None });
        sheet.scalars.push(ResultScalarEntry { key: "REML log-likelihood (full)".to_owned(), data_set_index: None, value: -10.0, units: None });
        sheet.scalars.push(ResultScalarEntry { key: "REML AIC".to_owned(), data_set_index: None, value: 23.3, units: None });
        sheet.tabs.push(ResultTab {
            id: "corr-matrix-p".to_owned(),
            title: "P".to_owned(),
            kind: ResultTabKind::MainSummary,
            column_headers: vec!["A".to_owned()],
            row_labels: vec!["A".to_owned()],
            rows: vec![vec![ResultCell::PValue { raw: 0.0, formatted: "<0.0001".to_owned(), stars: "****".to_owned() }]],
            footnotes: Vec::new(),
        });

        let violations = check_result_sheet_coherence(&sheet);
        let codes: Vec<&str> = violations.iter().map(|v| v.code).collect();
        assert!(codes.contains(&"aic_bic_ll_mismatch"), "expected aic_bic_ll_mismatch in {codes:?}");
        assert!(codes.contains(&"finite_sample_zero_p"), "expected finite_sample_zero_p in {codes:?}");
        assert!(codes.contains(&"corr_diagonal_sanity"), "expected corr_diagonal_sanity in {codes:?}");

        // Methods report honesty + error classification checks
        sheet.status = ResultStatus::Failed { code: ErrorCode::InsufficientData, message: "too few rows".to_owned() };
        assert!(check_failed_error_classification(&sheet, ErrorCode::InsufficientData).is_ok());
        assert!(check_failed_error_classification(&sheet, ErrorCode::BadInput).is_err());
        let dishonest = check_methods_report_honesty(&sheet, "An unpaired t-test was performed.");
        assert!(!dishonest.is_empty());
        let honest = check_methods_report_honesty(&sheet, "The unpaired t-test failed due to insufficient data.");
        assert!(honest.is_empty());

        sheet.status = ResultStatus::Imported;
        sheet.provenance =
            ResultProvenance::Imported { source_format: "pzfx".to_owned(), original_kind_label: "t test".to_owned(), reason: "snapshot".to_owned() };
        assert!(!check_methods_report_honesty(&sheet, "Analysis was performed in CurveBook.").is_empty());
        assert!(check_methods_report_honesty(&sheet, "Imported snapshot preserved from .pzfx file.").is_empty());
    }

    #[test]
    fn scalar_relation_checker_validates_invariant_and_equivariant_relations() {
        let make_sheet = |id: &str, val: f64| {
            let spec = AnalysisSpec::new(SheetId::new(id), SheetId::new("d1"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()))
                .unwrap_or_else(|e| panic!("AnalysisSpec::new: {e}"));
            let mut s = ResultSheet::new(spec).unwrap_or_else(|e| panic!("ResultSheet::new: {e}"));
            s.status = ResultStatus::UpToDate;
            s.scalars.push(ResultScalarEntry { key: "t".to_owned(), data_set_index: None, value: val, units: None });
            s
        };
        let a = make_sheet("a", 2.5);
        let b = make_sheet("b", 2.5);
        let c = make_sheet("c", -2.5);
        let d = make_sheet("d", 12.5);

        assert!(check_scalar_relation(&a, &b, &ScalarCheck::invariant("t", None, 1e-12, 1e-12), "inv").is_ok());
        assert!(
            check_scalar_relation(
                &a,
                &c,
                &ScalarCheck { key: "t", data_set_index: None, expectation: ScalarExpectation::Negated, abs_tol: 1e-12, rel_tol: 1e-12 },
                "neg"
            )
            .is_ok()
        );
        assert!(
            check_scalar_relation(
                &a,
                &d,
                &ScalarCheck { key: "t", data_set_index: None, expectation: ScalarExpectation::ShiftedBy(10.0), abs_tol: 1e-12, rel_tol: 1e-12 },
                "shift"
            )
            .is_ok()
        );
    }
}
