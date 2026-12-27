//! Metamorphic relation constants, sub-method key enums, and exhaustiveness-guarded applicability table.

use std::collections::HashSet;

use curvebook_doc::{AnalysisKindId, ContingencyMethod, CorrelationMethod, OneWayMethod, TwoGroupMethod};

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
        TwoGroupMethod::ShiftFunction => "shift_function",
        TwoGroupMethod::YuenT => "yuen_t",
        TwoGroupMethod::PairedYuenT => "paired_yuen_t",
    }
}

/// Complete list of representative [`TwoGroupMethod`] variants for exhaustiveness checks.
pub const ALL_TWO_GROUP_METHODS: [TwoGroupMethod; 17] = [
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
    TwoGroupMethod::ShiftFunction,
    TwoGroupMethod::YuenT,
    TwoGroupMethod::PairedYuenT,
];

/// Exhaustive canonical sub-method key for every [`OneWayMethod`] variant.
#[must_use]
pub const fn one_way_sub_method_key(method: OneWayMethod) -> &'static str {
    match method {
        OneWayMethod::OrdinaryAnova => "ordinary_anova",
        OneWayMethod::WelchAnova => "welch_anova",
        OneWayMethod::BrownForsytheAndWelch => "brown_forsythe_and_welch",
        OneWayMethod::RepeatedMeasures { .. } => "repeated_measures",
        OneWayMethod::KruskalWallis => "kruskal_wallis",
        OneWayMethod::Friedman => "friedman",
        OneWayMethod::LognormalOrdinary => "lognormal_ordinary",
        OneWayMethod::LognormalWelch => "lognormal_welch",
        OneWayMethod::LognormalWelchBf => "lognormal_welch_bf",
        OneWayMethod::LognormalRepeatedMeasures { .. } => "lognormal_repeated_measures",
        OneWayMethod::TrimmedMeansAnova => "trimmed_means_anova",
    }
}

/// Complete list of representative [`OneWayMethod`] variants for exhaustiveness checks.
pub const ALL_ONE_WAY_METHODS: [OneWayMethod; 11] = [
    OneWayMethod::OrdinaryAnova,
    OneWayMethod::WelchAnova,
    OneWayMethod::BrownForsytheAndWelch,
    OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
    OneWayMethod::KruskalWallis,
    OneWayMethod::Friedman,
    OneWayMethod::LognormalOrdinary,
    OneWayMethod::LognormalWelch,
    OneWayMethod::LognormalWelchBf,
    OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: false },
    OneWayMethod::TrimmedMeansAnova,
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

const fn row(kind: AnalysisKindId, sub_method: &'static str, flags: [Applicability; 8]) -> ApplicabilityRow {
    let [shift_y, scale_y, shift_x, row_permutation, group_swap, empty_row_insertion, empty_interior_ar1, raw_vs_mean_sd_n] = flags;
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
    row(AnalysisKindId::TwoGroupComparison, "unpaired_t", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::TwoGroupComparison, "welch_t", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::TwoGroupComparison, "paired_t", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "ratio_paired_t", [NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "lognormal_unpaired_t", [NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "lognormal_welch_t", [NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "mann_whitney_u", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "brunner_munzel", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "wilcoxon_signed_rank", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "kolmogorov_smirnov", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "one_sample_t", [APP, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::TwoGroupComparison, "one_sample_wilcoxon", [APP, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "paired_sign_test", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "one_sample_ratio_t", [NA_POS_Y, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "shift_function", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "yuen_t", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::TwoGroupComparison, "paired_yuen_t", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    // --- OneWayAnova (all 11 OneWayMethod variants + AR(1) REML scenario) ---
    row(AnalysisKindId::OneWayAnova, "ordinary_anova", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::OneWayAnova, "welch_anova", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::OneWayAnova, "brown_forsythe_and_welch", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::OneWayAnova, "repeated_measures", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::OneWayAnova, "repeated_measures_ar1", [APP, APP, NA_NO_X, APP, NA_ORDERED, APP, APP, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::OneWayAnova, "kruskal_wallis", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::OneWayAnova, "friedman", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::OneWayAnova, "lognormal_ordinary", [NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::OneWayAnova, "lognormal_welch", [NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::OneWayAnova, "lognormal_welch_bf", [NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::OneWayAnova, "lognormal_repeated_measures", [NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::OneWayAnova, "trimmed_means_anova", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    // --- Contingency (all 9 ContingencyMethod variants) ---
    row(AnalysisKindId::Contingency, "pearson_chi_square", [NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Contingency, "likelihood_ratio_g2", [NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Contingency, "fisher_exact", [NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Contingency, "barnard_exact", [NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(
        AnalysisKindId::Contingency,
        "cochran_armitage_trend",
        [NA_COUNTS, NA_COUNTS, NA_NO_X, NA_ORDERED, NA_ORDERED, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N],
    ),
    row(AnalysisKindId::Contingency, "mcnemar_paired", [NA_COUNTS, NA_COUNTS, NA_NO_X, NA_ORDERED, NA_ORDERED, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Contingency, "cohen_kappa", [NA_COUNTS, NA_COUNTS, NA_NO_X, NA_ORDERED, NA_ORDERED, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Contingency, "fleiss_kappa", [NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Contingency, "exact_binomial", [NA_COUNTS, NA_COUNTS, NA_NO_X, NA_ONE_GRP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    // --- Multivariate (all 3 CorrelationMethod variants + PCA) ---
    row(AnalysisKindId::Multivariate, "correlation_pearson", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Multivariate, "correlation_spearman", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Multivariate, "correlation_kendall_tau_b", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Multivariate, "pca_standardized", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    // --- NonlinearRegression (key equations incl. polynomial_2 / polynomial_3) ---
    row(AnalysisKindId::NonlinearRegression, "straight_line", [APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::NonlinearRegression, "polynomial_2", [APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::NonlinearRegression, "polynomial_3", [APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::NonlinearRegression, "centered_poly_2", [APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::NonlinearRegression, "centered_poly_3", [APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::NonlinearRegression, "log_agonist_vs_response_4pl", [APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::NonlinearRegression, "exponential_growth", [NA_FIXED_EQUATION, APP, NA_FIXED_EQUATION, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::NonlinearRegression, "michaelis_menten", [NA_FIXED_EQUATION, APP, NA_FIXED_EQUATION, APP, APP, APP, NA_NOT_AR1, APP]),
    // --- Remaining 28 AnalysisKindId variants ---
    row(AnalysisKindId::Transform, "default", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::DescriptiveStats, "default", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::OutlierDetection, "default", [APP, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::BlandAltman, "default", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::MultipleRowTTests, "default", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::PassingBablok, "default", [APP, APP, APP, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::FactorialAnova, "default", [APP, APP, NA_NO_X, APP, APP, APP, APP, APP]),
    row(AnalysisKindId::NestedComparison, "default", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Survival, "default", [NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::RocCurve, "default", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::GeneralizedLinearModel, "default", [APP, APP, APP, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::LinearRegression, "default", [APP, APP, APP, APP, APP, APP, NA_NOT_AR1, APP]),
    row(AnalysisKindId::PValueStack, "default", [NA_PROB, NA_PROB, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::PowerAnalysis, "default", [NA_NO_DATA, NA_NO_DATA, NA_NO_X, NA_NO_DATA, NA_NO_DATA, NA_NO_DATA, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::SimpleLogisticRegression, "default", [NA_COUNTS, NA_COUNTS, APP, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::FitSplineLowess, "default", [APP, APP, APP, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::LeveneTest, "default", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::AreaUnderCurve, "default", [NA_FIXED_EQUATION, APP, APP, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(
        AnalysisKindId::ImportedSnapshot,
        "default",
        [NA_NO_DATA, NA_NO_DATA, NA_NO_X, NA_NO_DATA, NA_NO_DATA, NA_NO_DATA, NA_NOT_AR1, NA_NO_MEAN_SD_N],
    ),
    row(AnalysisKindId::RowStatistics, "default", [APP, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::FractionOfTotal, "default", [NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::CurveCalculus, "default", [APP, APP, APP, NA_ORDERED, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(
        AnalysisKindId::MonteCarloSimulation,
        "default",
        [NA_NO_DATA, NA_NO_DATA, NA_NO_X, NA_NO_DATA, NA_NO_DATA, NA_NO_DATA, NA_NOT_AR1, NA_NO_MEAN_SD_N],
    ),
    row(AnalysisKindId::FrequencyDistribution, "default", [APP, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Ancova, "default", [APP, APP, APP, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::Manova, "default", [APP, APP, NA_NO_X, APP, NA_ONE_GRP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::CompetingRisks, "default", [NA_POS_Y, APP, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
    row(AnalysisKindId::CochranMantelHaenszel, "default", [NA_COUNTS, NA_COUNTS, NA_NO_X, APP, APP, APP, NA_NOT_AR1, NA_NO_MEAN_SD_N]),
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
