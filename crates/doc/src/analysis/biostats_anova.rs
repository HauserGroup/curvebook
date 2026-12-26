//! Biostatistics specifications: ANOVA, nested/ANCOVA, contingency, survival, ROC, GLM, and multivariate analyses (`docs/implementation/statistics-implementation.md` §2–§5).

#[cfg(doc)]
use crate::TableKind;

#[cfg(doc)]
use super::AnalysisSpec;
use super::biostats::{DEFAULT_TRIM_PROPORTION, default_trim_proportion, is_default_trim_proportion};
use super::{ModelFormulaSpec, MultiplicityMethod, MultiplicitySpec, WeightingScheme, is_default};

/// Omnibus one-way comparison method across `k >= 2` groups (`crates/stats::anova`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum OneWayMethod {
    /// Classical Fisher homoscedastic one-way ANOVA *F*-test (`df_between = k - 1`, `df_within = N - k`; Fisher 1925; Zar 2010). Assumes equal group variances.
    OrdinaryAnova,
    /// Heteroscedastic Welch `W` one-way ANOVA as the single primary omnibus test without assuming equal group variances (Welch 1951; Delacre et al. 2019; `SP4.2`).
    #[default]
    #[serde(alias = "welch_anova", alias = "welch")]
    WelchAnova,
    /// Heteroscedastic Brown–Forsythe `F*` and Welch `W` one-way ANOVA for groups with unequal variances (Brown & Forsythe 1974; Welch 1951). Retained for saved projects and explicit sensitivity comparisons.
    BrownForsytheAndWelch,
    /// One-way repeated-measures ANOVA across matched subject rows (`ColumnDesignHint::PairedRepeatedMeasures`).
    RepeatedMeasures {
        /// When `true`, multiplies omnibus `(df_treatment, df_residual)` by the Greenhouse–Geisser sphericity estimate `epsilon_hat` (Greenhouse & Geisser 1959; Huynh–Feldt `epsilon_tilde` is also reported in diagnostics); when `false`, assumes compound symmetry (`epsilon = 1`).
        geisser_greenhouse: bool,
    },
    /// Nonparametric Kruskal–Wallis one-way analysis of variance by ranks with tie correction (Kruskal & Wallis 1952).
    KruskalWallis,
    /// Nonparametric Friedman rank test across complete matched subject blocks (Friedman 1937).
    Friedman,
    /// Ordinary homoscedastic one-way ANOVA on natural-log-transformed strictly positive observations (`ln(Y)`), back-transforming geometric mean ratios.
    #[serde(alias = "lognormal_ordinary", alias = "lognormal_one_way_anova")]
    LognormalOrdinary,
    /// Heteroscedastic Welch one-way ANOVA on natural-log-transformed strictly positive observations (`ln(Y)`) as the single primary omnibus test.
    #[serde(alias = "lognormal_welch", alias = "lognormal_welch_anova")]
    LognormalWelch,
    /// Heteroscedastic Brown–Forsythe and Welch one-way ANOVA on natural-log-transformed strictly positive observations (`ln(Y)`).
    #[serde(alias = "lognormal_welch_bf")]
    LognormalWelchBf,
    /// Repeated-measures one-way ANOVA (or REML mixed model) on natural-log-transformed strictly positive observations (`ln(Y)`).
    LognormalRepeatedMeasures {
        /// When `true`, multiplies omnibus `(df_treatment, df_residual)` by the Greenhouse–Geisser sphericity estimate `epsilon_hat`.
        #[serde(default)]
        geisser_greenhouse: bool,
    },
    /// Heteroscedastic one-way ANOVA on trimmed means using Winsorized variances and Welch-type degrees of freedom (Wilcox 2017, §7.1).
    #[serde(alias = "trimmed_means_anova", alias = "trimmed_anova", alias = "yuen_anova", alias = "t1way")]
    TrimmedMeansAnova,
}

impl OneWayMethod {
    /// Returns `true` for heteroscedastic Welch / Brown–Forsythe one-way methods that do not assume equal variances.
    #[must_use]
    pub const fn uses_welch_unequal_variances(self) -> bool {
        matches!(self, Self::WelchAnova | Self::LognormalWelch | Self::BrownForsytheAndWelch | Self::LognormalWelchBf)
    }

    /// Default family-wise all-pairs follow-up procedure for this omnibus variance model (`SP8.4`, `SPD15`).
    ///
    /// - Welch unequal-variance methods default to **Games–Howell** (Games & Howell 1976).
    /// - Equal-variance parametric and repeated-measures methods default to **Tukey–Kramer** (`TukeyHsd`).
    /// - Nonparametric rank methods (`KruskalWallis`, `Friedman`) default to **Dunn** (`DunnRankSum`).
    /// - Trimmed-means ANOVA defaults to **Holm–Bonferroni**.
    #[must_use]
    pub const fn default_all_pairs_multiplicity(self) -> MultiplicityMethod {
        match self {
            Self::WelchAnova | Self::LognormalWelch | Self::BrownForsytheAndWelch | Self::LognormalWelchBf => MultiplicityMethod::GamesHowell,
            Self::OrdinaryAnova | Self::LognormalOrdinary | Self::RepeatedMeasures { .. } | Self::LognormalRepeatedMeasures { .. } => {
                MultiplicityMethod::TukeyHsd
            }
            Self::KruskalWallis | Self::Friedman => MultiplicityMethod::DunnRankSum,
            Self::TrimmedMeansAnova => MultiplicityMethod::HolmBonferroni,
        }
    }

    /// Default family-wise treatment-versus-control follow-up specification for this omnibus variance model (`SP8.4`, `SPD15`).
    ///
    /// - Welch unequal-variance methods default to **Holm-adjusted Welch tests** (`HolmBonferroni` with `control_column`).
    /// - Equal-variance parametric and repeated-measures methods default to **Dunnett** (`Dunnett { control_column }`).
    /// - Nonparametric rank methods default to **Dunn** with `control_column`.
    #[must_use]
    pub const fn default_vs_control_multiplicity(self, control_column: usize) -> MultiplicitySpec {
        match self {
            Self::WelchAnova | Self::LognormalWelch | Self::BrownForsytheAndWelch | Self::LognormalWelchBf | Self::TrimmedMeansAnova => {
                MultiplicitySpec {
                    method: MultiplicityMethod::HolmBonferroni,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: Some(control_column),
                    selected_pairs: None,
                }
            }
            Self::OrdinaryAnova | Self::LognormalOrdinary | Self::RepeatedMeasures { .. } | Self::LognormalRepeatedMeasures { .. } => {
                MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column },
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                }
            }
            Self::KruskalWallis | Self::Friedman => MultiplicitySpec {
                method: MultiplicityMethod::DunnRankSum,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: Some(control_column),
                selected_pairs: None,
            },
        }
    }
}

/// Denominator degrees-of-freedom approximation for REML mixed-effects ANOVA and nested models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum MixedModelDfMethod {
    /// Small-sample adjusted `Phi_A` covariance and scaled `F*` statistic (Kenward & Roger, 1997).
    #[default]
    #[serde(alias = "kenward_roger", alias = "kenwardroger", alias = "kr")]
    KenwardRoger,
    /// Satterthwaite moment-matched denominator *df* using unadjusted Wald covariance `Phi` (Fai & Cornelius, 1996).
    #[serde(alias = "satterthwaite", alias = "sat", alias = "fai_cornelius")]
    Satterthwaite,
}

/// One-way ANOVA, heteroscedastic ANOVA, repeated-measures/REML mixed model, or nonparametric `k`-group comparison specification.
///
/// Effect-size confidence intervals (`eta^2`, `omega^2` via Steiger 2004 noncentral-*F* inversion at
/// [`AnalysisSpec::confidence_level`]) and post-hoc CIs follow `compute_effect_sizes` and `multiplicity`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OneWayAnovaSpec {
    /// Omnibus parametric or nonparametric one-way model family.
    pub method: OneWayMethod,
    /// Fit linear mixed-effects REML instead of classical sphericity RM ANOVA even on complete tables (also engaged automatically when repeated-measures rows contain missing values).
    #[serde(default)]
    pub mixed_effects_reml: bool,
    /// Denominator degrees-of-freedom method (`KenwardRoger` or `Satterthwaite`) used when REML mixed-effects estimation runs.
    #[serde(default)]
    pub df_method: MixedModelDfMethod,
    /// Within-subject covariance structure (`CompoundSymmetry`, `Unstructured`, or `Ar1`) fitted when REML mixed-effects estimation runs.
    #[serde(default)]
    pub residual_covariance: ResidualCovariance,
    /// When `true`, computes omnibus effect sizes (`eta^2`, `omega^2`, Cohen's `f`, with exact noncentral-*F* CIs for parametric ANOVA; `epsilon^2` / Kendall's `W` for rank tests).
    pub compute_effect_sizes: bool,
    /// Post-hoc pairwise, vs-control, or trend multiple-comparisons configuration.
    pub multiplicity: MultiplicitySpec,
    /// Proportion trimmed from each tail in `[0.0, 0.5)` for [`OneWayMethod::TrimmedMeansAnova`] (default `0.20`; Wilcox 2017).
    #[serde(default = "default_trim_proportion", skip_serializing_if = "is_default_trim_proportion")]
    pub trim_proportion: f64,
    /// Optional primary sphericity epsilon correction (`None`, `GreenhouseGeisser`, or `HuynhFeldt`)
    /// for repeated-measures one-way ANOVA (Greenhouse & Geisser 1959; Huynh & Feldt 1976).
    /// When `None`, falls back to the legacy `geisser_greenhouse` flag on `method`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sphericity_correction: Option<RmSphericityCorrection>,
}

impl OneWayAnovaSpec {
    /// Construct a [`OneWayAnovaSpec`] for `method` paired with its family-wise all-pairs follow-up default (`SP8.4`, `SPD15`).
    #[must_use]
    pub fn for_method(method: OneWayMethod) -> Self {
        Self {
            method,
            mixed_effects_reml: false,
            df_method: MixedModelDfMethod::default(),
            residual_covariance: ResidualCovariance::default(),
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec { method: method.default_all_pairs_multiplicity(), ..MultiplicitySpec::default() },
            trim_proportion: DEFAULT_TRIM_PROPORTION,
            sphericity_correction: None,
        }
    }

    /// Resolve the effective primary [`RmSphericityCorrection`] for repeated-measures one-way ANOVA.
    ///
    /// Honors an explicit [`Self::sphericity_correction`] when `Some`, otherwise falls back to the
    /// legacy `geisser_greenhouse` boolean on [`OneWayMethod::RepeatedMeasures`] /
    /// [`OneWayMethod::LognormalRepeatedMeasures`].
    #[must_use]
    pub const fn effective_sphericity_correction(&self) -> RmSphericityCorrection {
        if let Some(corr) = self.sphericity_correction {
            return corr;
        }
        match self.method {
            OneWayMethod::RepeatedMeasures { geisser_greenhouse: true } | OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: true } => {
                RmSphericityCorrection::GreenhouseGeisser
            }
            _ => RmSphericityCorrection::None,
        }
    }
}

impl Default for OneWayAnovaSpec {
    fn default() -> Self {
        Self::for_method(OneWayMethod::default())
    }
}

/// Sequential vs marginal sum-of-squares decomposition for unbalanced factorial linear models (Maxwell, Delaney, & Kelley 2017).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum SumOfSquaresType {
    /// Sequential (hierarchical) Type I sums of squares conditioned on preceding terms in model order.
    TypeI,
    /// Marginal (orthogonal contrast) Type III sums of squares testing each main effect and interaction adjusted for all other terms.
    #[default]
    TypeIII,
}

/// Within-subject matching topology for two-way `GroupedTable` repeated-measures ANOVA and REML mixed models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum RepeatedMeasuresDesign {
    /// Completely randomized between-subjects factorial design (all cells hold independent observations).
    #[default]
    #[serde(alias = "none", alias = "no_matching")]
    None,
    /// Subjects correspond to subcolumns within each column group and are measured repeatedly across row-factor levels.
    #[serde(alias = "row", alias = "row_factor", alias = "row_factor_matched")]
    RowFactorMatched,
    /// Subjects correspond to `(row, subcol)` slots and are measured repeatedly across column-factor data sets.
    #[serde(alias = "column", alias = "col", alias = "column_factor", alias = "column_factor_matched")]
    ColumnFactorMatched,
    /// Doubly repeated-measures design where each subcolumn `s` is the same subject measured across every `(row, column)` combination.
    #[serde(alias = "both", alias = "both_factors", alias = "both_factors_matched")]
    BothFactorsMatched,
}

/// Residual covariance structure fitted by REML for repeated-measures mixed models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ResidualCovariance {
    /// Random-intercept / compound-symmetry covariance with equal variance and correlation across timepoints.
    #[default]
    #[serde(alias = "compound_symmetry", alias = "compoundsymmetry", alias = "cs", alias = "random_intercept")]
    CompoundSymmetry,
    /// Unstructured positive-definite `t x t` covariance matrix (`t(t + 1) / 2` parameters via Cholesky REML).
    #[serde(alias = "unstructured", alias = "un", alias = "general")]
    Unstructured,
    /// First-order autoregressive AR(1) covariance (`corr(i, j) = rho^|i - j|`) for equally spaced timepoints.
    #[serde(alias = "ar1", alias = "ar_1", alias = "autoregressive")]
    Ar1,
}

/// Sphericity epsilon adjustment applied to repeated-measures ANOVA *F*-test *p*-values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum RmSphericityCorrection {
    /// Uncorrected standard ANOVA *F*-test degrees of freedom assuming exact sphericity (`epsilon = 1`).
    #[default]
    #[serde(alias = "none")]
    None,
    /// Multiply numerator and denominator degrees of freedom by Greenhouse–Geisser `epsilon_hat` (Greenhouse & Geisser 1959).
    #[serde(alias = "greenhouse_geisser", alias = "geisser_greenhouse", alias = "gg")]
    GreenhouseGeisser,
    /// Multiply numerator and denominator degrees of freedom by Huynh–Feldt / Lecoutre `epsilon_tilde` (Huynh & Feldt 1976; Lecoutre 1991).
    #[serde(alias = "huynh_feldt", alias = "hf")]
    HuynhFeldt,
}

/// Policy for handling zero or negative random-effect variance components in REML mixed models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum RemlZeroVariancePolicy {
    /// Constrain random-effect variance components to be `>= 0` (standard bounded REML, default).
    #[default]
    #[serde(alias = "bound_at_zero", alias = "bounded")]
    BoundAtZero,
    /// Drop random-effect terms whose variance component converges to zero and refit the reduced model.
    #[serde(alias = "drop_zero_random_term", alias = "drop")]
    DropZeroRandomTerm,
    /// Allow unconstrained negative variance component estimates.
    #[serde(alias = "unbounded")]
    Unbounded,
    /// Fall back to ordinary ANOVA / legacy moment-based EMS when REML hits the zero boundary.
    #[serde(alias = "legacy_fallback", alias = "fallback")]
    LegacyFallback,
}

/// Family partitioning mode for post-hoc multiple comparisons in factorial ANOVA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum FactorialComparisonFamilyMode {
    /// Standard simple-effects / main-effects comparison families (default).
    #[default]
    #[serde(alias = "standard")]
    Standard,
    /// Compare only cell means differing in exactly one factor level.
    #[serde(alias = "cells_differing_by_one_factor", alias = "one_factor_diff")]
    CellsDifferingByOneFactor,
    /// Treat each simple-effect slice (per row or per column) as its own comparison family.
    #[serde(alias = "per_slice_families", alias = "per_slice")]
    PerSliceFamilies,
    /// Partition comparisons into separate families per two-factor margin.
    #[serde(alias = "two_factor_families")]
    TwoFactorFamilies,
    /// Pool all pairwise comparisons across the factorial table into one grand family.
    #[serde(alias = "single_grand_family", alias = "grand_family")]
    SingleGrandFamily,
    /// Compare only explicit cell index pairs listed in [`FactorialAnovaSpec::preselected_pairs`].
    #[serde(alias = "preselected_pairs", alias = "preselected")]
    PreselectedPairs,
}

/// Two-way, three-way (`2 × 2 × K`), or general `N`-way multifactor ANOVA / REML mixed-model specification.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FactorialAnovaSpec {
    /// When `true` on a `GroupedTable` with [`crate::ThreeWayColumnGrouping`], fits a `Row × Factor1 × Factor2` three-way ANOVA; when `false`, fits a two-way `Row × Column` ANOVA.
    pub three_way: bool,
    /// Zero-based categorical factor column indices when invoked as an `N`-way multifactor GLM on a [`TableKind::MultipleVariables`] sheet (`empty` on `GroupedTable` sources).
    pub multifactor_columns: Vec<usize>,
    /// Zero-based continuous outcome column index on a [`TableKind::MultipleVariables`] sheet; `None` on `GroupedTable` sources.
    pub response_column: Option<usize>,
    /// Highest factorial interaction order included in the model (`1` = main effects only, `2` = two-way interactions, `3` = up to three-way interactions).
    pub max_interaction_order: usize,
    /// Type I (sequential) vs Type III (marginal) sum-of-squares decomposition.
    pub ss_type: SumOfSquaresType,
    /// Within-subject matching structure on `GroupedTable` repeated-measures designs.
    pub repeated_measures: RepeatedMeasuresDesign,
    /// Fit linear mixed-effects REML instead of classical sphericity RM ANOVA even on complete tables.
    #[serde(default)]
    pub mixed_effects_reml: bool,
    /// Denominator degrees-of-freedom method (`KenwardRoger` or `Satterthwaite`) used for REML mixed-effects *F*-tests.
    #[serde(default)]
    pub df_method: MixedModelDfMethod,
    /// Within-subject residual covariance structure (`CompoundSymmetry` or `Unstructured`) for REML mixed models.
    #[serde(default)]
    pub residual_covariance: ResidualCovariance,
    /// When `true` (default), automatically upgrades repeated-measures designs with missing replicate cells (`has_missing_replicates()`) to REML mixed-effects estimation rather than dropping incomplete subjects.
    pub fit_reml_on_missing: bool,
    /// When `true`, reports partial `eta_p^2` and (for classical OLS/RM factorial ANOVA) total `eta^2` per term (`eta^2` is omitted on REML mixed-effects fits).
    pub compute_effect_sizes: bool,
    /// Post-hoc cell/simple-effect/main-effect multiple-comparisons configuration.
    pub multiplicity: MultiplicitySpec,
    /// Optional zero-based factor axis targeted by a one-dimensional control-versus-all
    /// (`MultiplicitySpec::control_column`) or selected-pairs (`MultiplicitySpec::selected_pairs`)
    /// post-hoc comparison (`Some(0)` = row factor, `Some(1)` = column factor on a two-way
    /// `GroupedTable`). When `None`, legacy Dunnett/planned-pairs factor resolution selects the
    /// first factor whose level count contains the requested indices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_factor: Option<usize>,
    /// Sphericity epsilon adjustment (`None`, `GreenhouseGeisser`, or `HuynhFeldt`) applied to RM factorial *F*-tests.
    #[serde(default, skip_serializing_if = "is_default")]
    pub sphericity_correction: RmSphericityCorrection,
    /// Policy when REML mixed-effects variance components converge to zero or negative values.
    #[serde(default, skip_serializing_if = "is_default")]
    pub reml_zero_variance_policy: RemlZeroVariancePolicy,
    /// Family partitioning rule for post-hoc factorial multiple comparisons.
    #[serde(default, skip_serializing_if = "is_default")]
    pub comparison_family_mode: FactorialComparisonFamilyMode,
    /// Explicit `(cell_a, cell_b)` index pairs evaluated when `comparison_family_mode == FactorialComparisonFamilyMode::PreselectedPairs`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preselected_pairs: Vec<(usize, usize)>,
    /// When `true`, reverses pairwise contrast subtraction order (`B - A` instead of `A - B`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub swap_direction: bool,
    /// When `true`, runs Spearman rank heteroscedasticity testing of `|residual|` vs predicted values.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub heteroscedasticity_test: bool,
    /// Optional explicit selective-term [`ModelFormulaSpec`] overriding `max_interaction_order`. Classical repeated-measures ANOVA fits only the full model; other formulas need REML.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<ModelFormulaSpec>,
    /// Optional explicit three-way repeated-measures flags `[factor_0, factor_1, factor_2]` (`[factor1_rm, factor2_rm, row_rm]` on `GroupedTable`; matching `multifactor_columns[0..3]` on `MultipleVariablesTable`) covering all 8 three-way RM topologies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub three_way_rm_factors: Option<[bool; 3]>,
    /// When `true`, emits a consolidated tidy data tab for downstream inspection/graphing of three-way tables.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub emit_consolidated_data_tab: bool,
}

impl FactorialAnovaSpec {
    /// Return `true` when this specification includes at least one repeated-measures factor
    /// (via two-way [`Self::repeated_measures`] or explicit [`Self::three_way_rm_factors`]).
    #[must_use]
    pub const fn has_repeated_measures(&self) -> bool {
        !matches!(self.repeated_measures, RepeatedMeasuresDesign::None)
            || (self.three_way && matches!(self.three_way_rm_factors, Some([true, _, _] | [_, true, _] | [_, _, true])))
    }

    /// Return `true` when the settings name a control group or selected pairs by level number.
    #[must_use]
    pub const fn names_levels(&self) -> bool {
        self.multiplicity.effective_control_column().is_some() || self.multiplicity.selected_pairs.is_some()
    }

    /// These settings with three-way analysis of a Grouped table switched on or off, naming the same
    /// rows and table cells as before.
    ///
    /// `rows` and `columns` are the table size and `selected` its analysed columns (empty for all).
    /// Returns `None` when a control, pair or cell has no equivalent in the other design, such as a
    /// control column when the columns become two crossed factors.
    #[must_use]
    pub fn with_three_way(&self, three_way: bool, rows: usize, columns: usize, selected: &[usize]) -> Option<Self> {
        let mut next = self.clone();
        next.three_way = three_way;
        if three_way == self.three_way {
            return Some(next);
        }
        let (row_factor, new_row_factor) = if three_way { (0, 2) } else { (2, 0) };
        next.control_factor = match self.control_factor {
            Some(factor) if factor == row_factor => Some(new_row_factor),
            _ if self.names_levels() => return None,
            _ => None,
        };
        let analysed: Vec<usize> = if selected.is_empty() { (0..columns).collect() } else { selected.to_vec() };
        if !self.preselected_pairs.is_empty() && analysed.len() != 4 {
            return None;
        }
        let convert = |cell: usize| -> Option<usize> {
            if three_way {
                let position = analysed.iter().position(|&c| Some(c) == cell.checked_rem(columns))?;
                position.checked_mul(rows)?.checked_add(cell.checked_div(columns)?)
            } else {
                let column = *analysed.get(cell.checked_div(rows)?)?;
                cell.checked_rem(rows)?.checked_mul(columns)?.checked_add(column)
            }
        };
        for (a, b) in &mut next.preselected_pairs {
            (*a, *b) = (convert(*a)?, convert(*b)?);
        }
        Some(next)
    }

    /// These settings with other factor columns of a Multiple Variables table, naming the same levels
    /// as before.
    ///
    /// Returns `None` when the factor of the control or selected pairs is dropped, or when
    /// preselected cells would belong to another design.
    #[must_use]
    pub fn with_factor_columns(&self, factors: Vec<usize>) -> Option<Self> {
        let mut next = self.clone();
        if factors != self.multifactor_columns {
            if !self.preselected_pairs.is_empty() {
                return None;
            }
            if let Some(factor) = self.control_factor {
                let moved = self.multifactor_columns.get(factor).and_then(|column| factors.iter().position(|c| c == column));
                if moved.is_none() && self.names_levels() {
                    return None;
                }
                next.control_factor = moved;
            }
            next.multifactor_columns = factors;
        }
        Some(next)
    }

    /// Matched factors of a three-way design in factor order: `[factor 1, factor 2, row factor]` on a
    /// Grouped table, the three factor columns on a Multiple Variables table.
    #[must_use]
    pub const fn effective_three_way_rm_factors(&self) -> [bool; 3] {
        if let Some(flags) = self.three_way_rm_factors {
            return flags;
        }
        match self.repeated_measures {
            RepeatedMeasuresDesign::None => [false, false, false],
            RepeatedMeasuresDesign::RowFactorMatched => [false, false, true],
            RepeatedMeasuresDesign::ColumnFactorMatched => [true, true, false],
            RepeatedMeasuresDesign::BothFactorsMatched => [true, true, true],
        }
    }

    /// Choose the matched axis of the design. A three-way design records the matched factors too.
    ///
    /// A new analysis that becomes matched starts with the Greenhouse–Geisser correction (`SP4.4`).
    /// A design that is no longer matched has no correction. Otherwise the correction is kept, so
    /// editing a saved analysis or moving to another axis does not change it.
    pub fn set_repeated_measures_design(&mut self, design: RepeatedMeasuresDesign, is_new_analysis: bool) {
        let was_rm = self.has_repeated_measures();
        self.repeated_measures = design;
        self.three_way_rm_factors = None;
        self.settle_matching(was_rm, is_new_analysis);
    }

    /// Matched axis of a Grouped table that is closest to three-way `flags`.
    const fn matched_axis(flags: [bool; 3]) -> RepeatedMeasuresDesign {
        match flags {
            [false, false, false] => RepeatedMeasuresDesign::None,
            [false, false, true] => RepeatedMeasuresDesign::RowFactorMatched,
            [_, _, false] => RepeatedMeasuresDesign::ColumnFactorMatched,
            [_, _, true] => RepeatedMeasuresDesign::BothFactorsMatched,
        }
    }

    /// Choose the matched factors of a three-way design, with the same correction rules as
    /// [`Self::set_repeated_measures_design`].
    pub fn set_three_way_rm_factors(&mut self, flags: [bool; 3], is_new_analysis: bool) {
        let was_rm = self.has_repeated_measures();
        self.repeated_measures = Self::matched_axis(flags);
        self.three_way_rm_factors = Some(flags);
        self.settle_matching(was_rm, is_new_analysis);
    }

    /// Switch three-way analysis on or off, carrying the matching over to the other design.
    pub fn set_three_way(&mut self, three_way: bool, is_new_analysis: bool) {
        if three_way == self.three_way {
            return;
        }
        let was_rm = self.has_repeated_measures();
        self.three_way = three_way;
        if three_way {
            self.max_interaction_order = self.max_interaction_order.max(3);
        } else if self.multifactor_columns.is_empty() {
            self.repeated_measures = Self::matched_axis(self.effective_three_way_rm_factors());
        }
        self.three_way_rm_factors = None;
        self.settle_matching(was_rm, is_new_analysis);
    }

    /// Change the sphericity correction without changing how the model is fitted.
    ///
    /// Classical three-way repeated-measures ANOVA runs when a correction is set or the matched
    /// factors are listed, so they are listed before the correction is removed.
    pub fn set_sphericity_correction(&mut self, correction: RmSphericityCorrection) {
        if correction == RmSphericityCorrection::None && self.sphericity_correction != RmSphericityCorrection::None {
            self.record_three_way_rm_factors();
        }
        self.sphericity_correction = correction;
    }

    /// List the matched factors of a matched three-way design explicitly.
    pub fn record_three_way_rm_factors(&mut self) {
        let flags = self.effective_three_way_rm_factors();
        if self.three_way && flags.contains(&true) {
            self.three_way_rm_factors = Some(flags);
        }
    }

    /// Bring the axis, the three-way flags and the correction in step after a change of design.
    fn settle_matching(&mut self, was_rm: bool, is_new_analysis: bool) {
        if self.three_way {
            self.record_three_way_rm_factors();
            if !self.multifactor_columns.is_empty() && self.has_repeated_measures() {
                // A Multiple Variables table matches subjects by its Label column and is always
                // fitted by classical ANOVA, so only the flags describe its design.
                self.repeated_measures = RepeatedMeasuresDesign::None;
                self.mixed_effects_reml = false;
                self.residual_covariance = ResidualCovariance::CompoundSymmetry;
            }
            if self.three_way_rm_factors == Some([false; 3]) {
                self.three_way_rm_factors = None;
            }
        } else {
            self.three_way_rm_factors = None;
        }
        if !self.has_repeated_measures() {
            self.sphericity_correction = RmSphericityCorrection::None;
        } else if is_new_analysis && !was_rm && self.sphericity_correction == RmSphericityCorrection::None {
            self.sphericity_correction = RmSphericityCorrection::GreenhouseGeisser;
        }
    }
}

impl Default for FactorialAnovaSpec {
    fn default() -> Self {
        Self {
            three_way: false,
            multifactor_columns: Vec::new(),
            response_column: None,
            max_interaction_order: 2,
            ss_type: SumOfSquaresType::TypeIII,
            repeated_measures: RepeatedMeasuresDesign::None,
            mixed_effects_reml: false,
            df_method: MixedModelDfMethod::KenwardRoger,
            residual_covariance: ResidualCovariance::CompoundSymmetry,
            fit_reml_on_missing: true,
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec::default(),
            control_factor: None,
            sphericity_correction: RmSphericityCorrection::None,
            reml_zero_variance_policy: RemlZeroVariancePolicy::BoundAtZero,
            comparison_family_mode: FactorialComparisonFamilyMode::Standard,
            preselected_pairs: Vec::new(),
            swap_direction: false,
            heteroscedasticity_test: false,
            formula: None,
            three_way_rm_factors: None,
            emit_consolidated_data_tab: false,
        }
    }
}

/// Hierarchical two-level nested *t*-test or nested one-way REML ANOVA specification for [`TableKind::Nested`] tables.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct NestedAnalysisSpec {
    /// When `true`, requires exactly `2` selected treatment groups and reports a two-sided nested *t*-test (`t = sqrt(F)` with sign `mean_A - mean_B`) and mean-difference CI; when `false`, runs `k`-group nested one-way ANOVA.
    pub two_group_t_test: bool,
    /// Denominator degrees-of-freedom approximation (`KenwardRoger` or `Satterthwaite`) accounting for biological-unit variance components under unequal sub-unit sizes.
    #[serde(default)]
    pub df_method: MixedModelDfMethod,
    /// Post-hoc group-level multiple-comparisons configuration when `k >= 3` groups are analyzed.
    pub multiplicity: MultiplicitySpec,
}

/// General one-way / *k*-group Analysis of Covariance (ANCOVA) specification (`crates/stats::ancova`).
///
/// Adjusts a categorical grouping factor (`k >= 2` levels) for one or more continuous covariates,
/// reporting Type III (marginal) or Type I (sequential) sums of squares, an optional
/// homogeneity-of-regression-slopes interaction test (`Group × Covariates`), covariate-adjusted
/// group means (estimated marginal means at grand covariate means), and optional covariate-adjusted
/// pairwise post-hoc comparisons (Maxwell & Delaney 2004; Kutner et al. 2005).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AncovaSpec {
    /// Zero-based continuous outcome (response) variable column index (`MultipleVariables` tables).
    pub response_column: usize,
    /// Zero-based categorical grouping factor column index (`MultipleVariables` tables).
    pub group_column: usize,
    /// Zero-based continuous covariate column indices (`>= 1` covariate for `MultipleVariables` tables).
    pub covariate_columns: Vec<usize>,
    /// Sum-of-squares decomposition convention (`TypeIII` marginal default; `TypeI` sequential).
    pub ss_type: SumOfSquaresType,
    /// When `true` (default), fits an auxiliary interaction model (`Y ~ Group + Covariates + Group:Covariates`) to test homogeneity of regression slopes.
    pub test_homogeneity_of_slopes: bool,
    /// Optional post-hoc multiplicity procedure comparing covariate-adjusted group means (EMMs).
    pub multiplicity: MultiplicitySpec,
    /// When `true` (default), reports partial eta-squared (`eta_p^2`) and partial omega-squared (`omega_p^2`) effect sizes.
    pub compute_effect_sizes: bool,
}

impl Default for AncovaSpec {
    fn default() -> Self {
        Self {
            response_column: 0,
            group_column: 1,
            covariate_columns: vec![2],
            ss_type: SumOfSquaresType::TypeIII,
            test_homogeneity_of_slopes: true,
            multiplicity: MultiplicitySpec::default(),
            compute_effect_sizes: true,
        }
    }
}

/// Weighting scheme for Cohen's kappa (`Unweighted`, `Linear`, or `Quadratic`; Cohen 1960, 1968; Fleiss, Cohen, & Everitt 1969).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum KappaWeighting {
    /// Nominal identity weights (`w_{ij} = 1` iff `i == j`, else `0`; Cohen 1960).
    #[default]
    #[serde(alias = "unweighted", alias = "none")]
    Unweighted,
    /// Cicchetti–Allison linear ordinal disagreement weights `w_{ij} = 1 - |i - j| / (k - 1)` (Cohen 1968).
    #[serde(alias = "linear")]
    Linear,
    /// Fleiss–Cohen quadratic ordinal disagreement weights `w_{ij} = 1 - ((i - j) / (k - 1))^2` (Fleiss, Cohen, & Everitt 1969).
    #[serde(alias = "quadratic")]
    Quadratic,
}

/// Categorical association, exact table, paired discordance, or inter-rater agreement test (`crates/stats::categorical`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ContingencyMethod {
    /// Pearson's `X^2 = sum (O - E)^2 / E` test of independence (`R × C`) or goodness-of-fit (`PartsOfWhole`).
    PearsonChiSquare {
        /// When `true` on `2 × 2` tables, applies Yates's `0.5` continuity correction `(|O - E| - 0.5)_+^2 / E` (Yates 1934).
        yates_continuity: bool,
    },
    /// Wilks log-likelihood ratio deviance test `G^2 = 2 * sum O * ln(O / E)` on `(r - 1)(c - 1)` *df*.
    #[serde(alias = "g2", alias = "likelihood_ratio_g2")]
    LikelihoodRatioG2,
    /// Fisher's exact conditional hypergeometric test (two-sided minimum-likelihood sum on `2 × 2` and Freeman–Halton network generalization on `R × C`; Fisher 1935; Freeman & Halton 1951).
    #[serde(alias = "fisher", alias = "fisher_exact")]
    FisherExact,
    /// Barnard's unconditional exact CSM/Boschloo-style supremum test over nuisance proportion `pi in (0, 1)` on `2 × 2` tables (Barnard 1945).
    #[serde(alias = "barnard", alias = "barnard_exact")]
    BarnardExact,
    /// Cochran–Armitage `1 df` linear trend test in proportions across ordered columns of a `2 × C` or `R × 2` table (Cochran 1954; Armitage 1955).
    #[serde(alias = "trend", alias = "chi_square_for_trend", alias = "cochran_armitage", alias = "cochran_armitage_trend")]
    CochranArmitageTrend,
    /// McNemar's paired discordance test on matched `2 × 2` tables with exact binomial and mid-*p* values plus discordant odds ratio `(b / c)` (McNemar 1947).
    #[serde(alias = "mcnemar", alias = "mcnemar_paired")]
    McNemarPaired,
    /// Two-rater Cohen's kappa inter-rater agreement on square `k × k` tables with asymptotic Fleiss–Cohen–Everitt standard error (Cohen 1960, 1968).
    CohenKappa {
        /// Nominal (`Unweighted`) vs ordinal (`Linear` or `Quadratic`) disagreement weights.
        #[serde(default)]
        weighting: KappaWeighting,
    },
    /// Multi-rater Fleiss' kappa across `N` subjects (rows) and `k` categories (columns) with constant or row-sum rater counts (Fleiss 1971).
    #[serde(alias = "fleiss_kappa")]
    FleissKappa,
    /// Exact two-sided Clopper–Pearson / Sterne one-sample binomial test against [`ContingencySpec::null_proportion`] (Clopper & Pearson 1934).
    #[serde(alias = "exact_binomial", alias = "binomial")]
    ExactBinomial,
}

impl Default for ContingencyMethod {
    fn default() -> Self {
        Self::PearsonChiSquare { yates_continuity: false }
    }
}

/// Confidence-interval method for `2 × 2` diagnostic accuracy metrics (sensitivity, specificity,
/// PPV, NPV) in [`ContingencySpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum DiagnosticCiMethod {
    /// Two-sided Wilson (1927) score binomial proportion interval (default).
    #[default]
    #[serde(alias = "wilson", alias = "wilson_score")]
    Wilson,
    /// Two-sided exact Clopper–Pearson (1934) Beta-quantile binomial proportion interval.
    #[serde(alias = "clopper_pearson", alias = "exact")]
    ClopperPearson,
}

/// Categorical contingency, goodness-of-fit, diagnostic accuracy, or kappa specification.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct ContingencySpec {
    /// Primary contingency, exact, trend, paired, or agreement test method.
    pub method: ContingencyMethod,
    /// When `true` on `2 × 2` tables, reports Odds Ratio (Baptista–Pike exact conditional mid-*p* / Fisher CI; Baptista & Pike 1977), Relative Risk (Koopman asymptotic score CI; Koopman 1984), Difference in Proportions (Newcombe Wilson score CI; Newcombe 1998), and Number Needed to Treat (`NNT = 1 / |RD|`).
    pub compute_odds_and_risk_ratios: bool,
    /// When `true` on `2 × 2` tables, reports diagnostic Sensitivity, Specificity, and Positive/Negative Predictive Values (`PPV`/`NPV`) with Wilson score (Wilson 1927) or exact Clopper–Pearson (Clopper & Pearson 1934) CIs according to [`Self::diagnostic_ci_method`].
    pub compute_sensitivity_specificity: bool,
    /// Confidence-interval method (`Wilson` default or `ClopperPearson` exact) for `2 × 2` diagnostic accuracy proportions when [`Self::compute_sensitivity_specificity`] is `true`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub diagnostic_ci_method: DiagnosticCiMethod,
    /// When `true`, reports Pearson's `phi` (`2 × 2`) and Cramér's `V = sqrt(X^2 / (N * min(r - 1, c - 1)))` association coefficients (Cramér 1946).
    pub compute_phi_and_cramers_v: bool,
    /// Optional non-negative expected category weights for one-way goodness-of-fit on [`TableKind::PartsOfWhole`] tables (normalized internally to sum to `1.0`); `None` tests discrete uniform `1 / k` proportions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_proportions: Option<Vec<f64>>,
    /// Hypothesized success probability `p_0 in (0, 1)` for [`ContingencyMethod::ExactBinomial`]; `None` defaults to `0.5`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub null_proportion: Option<f64>,
    /// Optional zero-based index (`0` or `1`) of the treatment/exposed row on a `2 × 2` table for
    /// `NNTB`/`NNTH` direction (`None` reports neutral `1 / |RD|` with the higher-risk row noted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nnt_treatment_row: Option<usize>,
    /// Optional zero-based index (`0` or `1`) of the focal outcome column on a `2 × 2` table
    /// (`0` or `1`; defaults to `0` when `nnt_treatment_row` or `nnt_outcome_is_adverse` is set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nnt_outcome_column: Option<usize>,
    /// Whether the focal outcome column counts an adverse event (`true`, default when orientation
    /// is specified: lower event rate in the treatment row is `NNTB`) or a favorable outcome
    /// (`false`: higher rate in the treatment row is `NNTB`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nnt_outcome_is_adverse: Option<bool>,
}

/// Partial-likelihood tied-event approximation for Cox proportional hazards regression (`crates/stats::survival`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum CoxTieMethod {
    /// Breslow (1974) tied-event partial likelihood approximation (fastest; slightly conservative when tie fractions are heavy).
    #[serde(alias = "breslow")]
    Breslow,
    /// Efron (1977) tied-event partial likelihood approximation (default; closely matches exact discrete partial likelihood under moderate ties).
    #[default]
    #[serde(alias = "efron")]
    Efron,
    /// Exact discrete partial likelihood summing over all `C(|R_i|, d_i)` subsets of tied failures (Cox 1972; Kalbfleisch & Prentice 2002).
    #[serde(alias = "exact")]
    Exact,
}

/// Handling policy for status column values matching neither `event_code` nor `censored_code` in survival analyses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum SurvivalOtherValuePolicy {
    /// Ignore/exclude observations whose status value matches neither code (default).
    #[default]
    #[serde(alias = "exclude", alias = "ignore")]
    Exclude,
    /// Treat unrecognized status values as right-censored.
    #[serde(alias = "censor", alias = "censored")]
    Censor,
    /// Treat unrecognized status values as events/failures.
    #[serde(alias = "event", alias = "failure")]
    Event,
}

/// Confidence-interval calculation method for GLM and Cox proportional hazards regression parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum RegressionCiMethod {
    /// Symmetric asymptotic Wald confidence interval `beta_hat ± z * SE` (default).
    #[default]
    #[serde(alias = "wald")]
    Wald,
    /// Asymmetrical Venzon–Moolgavkar profile-likelihood confidence interval.
    #[serde(alias = "profile_likelihood", alias = "profile")]
    ProfileLikelihood,
}

/// Named covariate profile used to predict survival curves `S(t | x_0)` from a Cox proportional hazards model.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct CovariateProfile {
    /// Human-readable profile label displayed in output curve headers.
    pub label: String,
    /// Explicit `(column_index, value)` assignments for continuous covariates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numeric_values: Vec<(usize, f64)>,
    /// Explicit `(column_index, level_label)` assignments for categorical covariates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categorical_values: Vec<(usize, String)>,
}

/// Time-to-event Kaplan–Meier or multivariable Cox proportional hazards specification (`crates/stats::survival`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SurvivalAnalysisSpec {
    /// Nonparametric product-limit Kaplan–Meier survival estimator with cohort comparison tests (Kaplan & Meier 1958).
    KaplanMeier {
        /// When `true`, computes the Mantel–Cox log-rank chi-square test weighting all follow-up times equally (Mantel 1966).
        log_rank_mantel_cox: bool,
        /// When `true`, computes the Gehan–Breslow–Wilcoxon test weighting early event times by the number at risk (Gehan 1965; Breslow 1970).
        gehan_breslow_wilcoxon: bool,
        /// When `true` and `>= 3` cohorts are analyzed, computes the `1 df` log-rank test for trend across ordered columns (Tarone 1975).
        trend_test: bool,
        /// When `true`, computes asymmetrical complementary log-log `ln(-ln S(t))` Greenwood confidence bounds guaranteed to stay within `[0, 1]` (Kalbfleisch & Prentice 2002); when `false`, uses symmetric linear Greenwood bounds clamped to `[0, 1]`.
        asymmetrical_greenwood_ci: bool,
        /// Pairwise log-rank multiple-comparisons configuration across `>= 3` cohorts.
        multiplicity: MultiplicitySpec,
        /// Optional zero-based elapsed-time column index when running on a [`TableKind::MultipleVariables`] sheet; `None` on `SurvivalTable`.
        #[serde(default)]
        mv_time_column: Option<usize>,
        /// Optional zero-based event/censoring indicator column index when running on a [`TableKind::MultipleVariables`] sheet; `None` on `SurvivalTable`.
        #[serde(default)]
        mv_status_column: Option<usize>,
        /// Optional zero-based categorical cohort/arm column index when running on a [`TableKind::MultipleVariables`] sheet; `None` analyzes a single pooled cohort or uses `SurvivalTable::cohorts`.
        #[serde(default)]
        mv_group_column: Option<usize>,
        /// Optional custom numeric code representing an observed event (defaults to `1.0` when `None`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        event_code: Option<f64>,
        /// Optional custom numeric code representing right-censoring (defaults to `0.0` when `None`; swapping with `event_code` enables reverse-KM follow-up).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        censored_code: Option<f64>,
        /// Policy applied to numeric status values matching neither `event_code` nor `censored_code`.
        #[serde(default, skip_serializing_if = "is_default")]
        treat_other_as: SurvivalOtherValuePolicy,
        /// When `true`, reports the ratio of median survival times and its confidence interval for two-group comparisons.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        ratio_median_ci: bool,
        /// Optional multiple status column indices for `MultipleVariables` multi-endpoint Kaplan–Meier analysis.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mv_status_columns: Vec<usize>,
        /// Optional multiple grouping column indices for stratified `MultipleVariables` Kaplan–Meier analysis.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mv_group_columns: Vec<usize>,
        /// When `true`, computes Restricted Mean Survival Time (RMST) per cohort and between-group RMST differences and ratios up to horizon `rmst_horizon` (or the default smallest cohort maximum follow-up time).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        compute_rmst: bool,
        /// Optional restriction time horizon `tau > 0` for RMST; when `None`, defaults to the smallest of the analyzed cohorts' largest follow-up times.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rmst_horizon: Option<f64>,
    },
    /// Semi-parametric multivariable Cox proportional hazards model `h(t | X) = h_0(t) exp(X beta)` on a [`TableKind::MultipleVariables`] sheet (Cox 1972).
    CoxProportionalHazards {
        /// Zero-based variable column index holding non-negative follow-up times `t >= 0`.
        time_column: usize,
        /// Zero-based variable column index holding binary event indicators (`1` = event, `0` = censored).
        status_column: usize,
        /// Ordered zero-based continuous or categorical covariate column indices included in `X`.
        predictor_columns: Vec<usize>,
        /// Optional `(categorical_col_idx, reference_level_label)` overrides fixing the baseline hazard reference category (`HR = 1.0`).
        reference_levels: Vec<(usize, String)>,
        /// Tied-failure partial-likelihood handling (`Breslow`, `Efron`, or `Exact`).
        tie_method: CoxTieMethod,
        /// Optional explicit [`ModelFormulaSpec`] supporting 2-/3-way interactions and nonlinear predictor terms.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        formula: Option<ModelFormulaSpec>,
        /// Optional covariate profiles for predicted survival curves `S_hat(t | x_0)`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        covariate_profiles: Vec<CovariateProfile>,
        /// Optional reduced nested [`ModelFormulaSpec`] evaluated via partial-likelihood ratio test against the primary model.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nested_comparison: Option<ModelFormulaSpec>,
        /// When `true`, emits Cox–Snell and covariate residual diagnostic tabs.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        emit_cox_snell_residuals: bool,
        /// Confidence-interval method (`Wald` or `ProfileLikelihood`) for hazard ratios and coefficients.
        #[serde(default, skip_serializing_if = "is_default")]
        ci_method: RegressionCiMethod,
        /// Optional custom numeric code representing an observed event (defaults to `1.0` when `None`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        event_code: Option<f64>,
        /// Optional custom numeric code representing right-censoring (defaults to `0.0` when `None`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        censored_code: Option<f64>,
        /// Policy applied to numeric status values matching neither `event_code` nor `censored_code`.
        #[serde(default, skip_serializing_if = "is_default")]
        treat_other_as: SurvivalOtherValuePolicy,
    },
}

impl SurvivalAnalysisSpec {
    /// Estimate the number of Kaplan–Meier cohorts analyzed on `sheet` for the given column
    /// selection and multivariable grouping settings (`SP8.4`).
    ///
    /// - For [`crate::TableArchetype::Survival`], counts selected cohorts containing at least one
    ///   active (non-excluded, non-empty) status+time row when any selected cohort has data,
    ///   falling back to the selected cohort count for empty template tables.
    /// - For [`crate::TableArchetype::MultipleVariables`], counts distinct active levels across
    ///   the specified grouping column(s) (or, when `infer_mv_group` is `true` and no grouping
    ///   column is specified yet, the first selected categorical column), returning `1` when no
    ///   grouping column applies.
    #[must_use]
    pub fn km_effective_cohort_count(
        sheet: &crate::DataSheet,
        selected_data_sets: &[usize],
        mv_group_column: Option<usize>,
        mv_group_columns: &[usize],
        infer_mv_group: bool,
    ) -> usize {
        match &sheet.archetype {
            crate::TableArchetype::Survival(table) => {
                let selected_cols: Vec<usize> = if selected_data_sets.is_empty() {
                    (0..table.cohorts.len()).collect()
                } else {
                    selected_data_sets.iter().copied().filter(|&i| i < table.cohorts.len()).collect()
                };
                let populated = selected_cols
                    .iter()
                    .filter(|&&c| {
                        let Some(cohort) = table.cohorts.get(c) else {
                            return false;
                        };
                        (0..table.row_count()).any(|r| {
                            table.times.get(r).is_some_and(|t| !t.excluded && !t.is_empty())
                                && cohort.cells.get(r).and_then(|s| s.first()).is_some_and(|cell| !cell.excluded && !cell.is_empty())
                        })
                    })
                    .count();
                if populated > 0 { populated } else { selected_cols.len() }
            }
            crate::TableArchetype::MultipleVariables(mv) => {
                let n_vars = mv.variables.len();
                let mut group_cols: Vec<usize> = if !mv_group_columns.is_empty() {
                    mv_group_columns.iter().copied().filter(|&g| g < n_vars).collect()
                } else if let Some(g) = mv_group_column.filter(|&g| g < n_vars) {
                    vec![g]
                } else if infer_mv_group {
                    let pool: Vec<usize> = if selected_data_sets.is_empty() {
                        (0..n_vars).collect()
                    } else {
                        selected_data_sets.iter().copied().filter(|&i| i < n_vars).collect()
                    };
                    pool.into_iter().find(|&i| mv.variables.get(i).is_some_and(|v| v.role == crate::VariableRole::Categorical)).into_iter().collect()
                } else {
                    Vec::new()
                };
                group_cols.dedup();
                match group_cols.as_slice() {
                    [] => 1,
                    [gc] => mv.variables.get(*gc).map_or(1, |v| v.ordered_levels().into_iter().filter(|l| l.included_count > 0).count().max(1)),
                    cols => {
                        let mut seen = std::collections::HashSet::new();
                        for r in 0..mv.row_count() {
                            let mut key = Vec::with_capacity(cols.len());
                            let mut complete = true;
                            for &gc in cols {
                                let Some(cell) = mv.variables.get(gc).and_then(|v| v.cells.get(r)) else {
                                    complete = false;
                                    break;
                                };
                                if cell.excluded || cell.is_empty() {
                                    complete = false;
                                    break;
                                }
                                let tok = match &cell.value {
                                    crate::CellValue::Text(s) if !s.trim().is_empty() => s.trim().to_owned(),
                                    crate::CellValue::Number(v) if v.is_finite() => v.to_string(),
                                    _ => {
                                        complete = false;
                                        break;
                                    }
                                };
                                key.push(tok);
                            }
                            if complete {
                                seen.insert(key);
                            }
                        }
                        seen.len().max(1)
                    }
                }
            }
            _ => 0,
        }
    }

    /// Default pairwise multiplicity method for a new Kaplan–Meier analysis on `sheet`:
    /// [`MultiplicityMethod::HolmBonferroni`] for `>= 3` cohorts (`SP8.4`), and
    /// [`MultiplicityMethod::None`] for 1 or 2 cohorts.
    #[must_use]
    pub fn default_km_multiplicity_method(
        sheet: &crate::DataSheet,
        selected_data_sets: &[usize],
        mv_group_column: Option<usize>,
        mv_group_columns: &[usize],
        infer_mv_group: bool,
    ) -> MultiplicityMethod {
        if Self::km_effective_cohort_count(sheet, selected_data_sets, mv_group_column, mv_group_columns, infer_mv_group) >= 3 {
            MultiplicityMethod::HolmBonferroni
        } else {
            MultiplicityMethod::None
        }
    }
}

/// Standard-error and confidence-interval method for Area Under the ROC Curve (`crates/stats::roc`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum RocCiMethod {
    /// Exponential-distribution variance approximation of Hanley & McNeil (1982).
    HanleyMcNeil,
    /// Nonparametric structural-components U-statistic variance of DeLong, DeLong, & Clarke-Pearson (1988).
    #[default]
    DeLong,
    /// Score-type confidence interval of Newcombe (2006, Part 2, Method 5) using the symmetric Hanley–McNeil variance model.
    Newcombe,
}

/// Receiver Operating Characteristic (ROC) curve analysis specification (`crates/stats::roc`).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct RocSpec {
    /// Confidence-interval estimator (`DeLong`, `HanleyMcNeil`, or `Newcombe`) used for the AUC standard error, *z*-test against `0.5`, and confidence interval at [`AnalysisSpec::confidence_level`].
    pub ci_method: RocCiMethod,
    /// Optional user-supplied pre-specified classification cutpoint (`value >= cutpoint` classified as positive)
    /// evaluated with confirmatory sensitivity, specificity, and Wilson score CIs (`SP3.2`, `R33.16`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prespecified_cutpoint: Option<f64>,
}

/// Exponential-dispersion family and canonical link for Generalized Linear Models (`crates/stats::regression`; McCullagh & Nelder 1989).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum GlmFamily {
    /// Gaussian error with identity link `E[Y | X] = X beta` (ordinary multivariable linear regression via QR/SVD).
    #[default]
    #[serde(alias = "linear")]
    Linear,
    /// Binomial Bernoulli error (`Y in {0, 1}`) with canonical logit link `ln(p / (1 - p)) = X beta` fitted by IRLS, reporting odds ratios `exp(beta_j)` and Hosmer–Lemeshow / Tjur `R^2` diagnostics.
    #[serde(alias = "logistic")]
    Logistic,
    /// Poisson count error (`Y in {0, 1, 2, ...}`) with canonical log link `ln(E[Y | X]) = X beta` fitted by IRLS, reporting rate ratios `exp(beta_j)` and Pearson/deviance dispersion diagnostics.
    #[serde(alias = "poisson")]
    Poisson,
    /// Negative Binomial NB2 count error (`Var(Y) = mu + mu^2 / theta`, `Y in {0, 1, 2, ...}`) with log link `ln(E[Y | X]) = X beta`, alternating IRLS for `beta` with profile-likelihood MLE for dispersion `theta` (Lawless 1987; Venables & Ripley 2002; Hilbe 2011).
    #[serde(alias = "negative_binomial", alias = "negbin", alias = "nb")]
    NegativeBinomial,
}

/// Observation weighting specification for [`GlmSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum GlmWeightSpec {
    /// Unweighted estimation (default).
    #[default]
    None,
    /// Analytical response/predictor weighting scheme (`1/Y^2`, `1/|Y|`, `1/|Y|^k`, `1/|X|`, `1/X^2`).
    Scheme(WeightingScheme),
    /// Explicit zero-based non-negative weight column index on the source sheet.
    Column(usize),
}

/// Dispersion / covariance estimation mode for [`GlmSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum GlmDispersionMode {
    /// Canonical model dispersion (`phi = 1` for Logistic/Poisson, residual MSE for Linear; default).
    #[default]
    #[serde(alias = "canonical")]
    Canonical,
    /// Quasi-Poisson Pearson chi-square dispersion scaling (`phi_hat = X^2 / df`).
    #[serde(alias = "quasi_poisson", alias = "quasipoisson")]
    QuasiPoisson,
    /// Heteroscedasticity-consistent sandwich covariance estimator (Huber–White HC).
    #[serde(alias = "robust_sandwich", alias = "sandwich", alias = "hc")]
    RobustSandwich,
}

/// Multivariable Generalized Linear Model specification (`MultipleVariables`, `Xy`, or `Column` sheets).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GlmSpec {
    /// Error distribution and link function (`Linear`, `Logistic`, or `Poisson`).
    pub family: GlmFamily,
    /// Zero-based variable column index of the dependent outcome variable *Y*.
    pub response_column: usize,
    /// Ordered zero-based predictor column indices (continuous covariates and categorical factors).
    pub predictor_columns: Vec<usize>,
    /// Optional `(categorical_col_idx, reference_level_label)` overrides selecting the reference dummy-coding level; columns absent here use the first level of [`crate::VariableColumn::ordered_levels`].
    pub reference_levels: Vec<(usize, String)>,
    /// When `true`, computes Variance Inflation Factors (`VIF_j = 1 / (1 - R_j^2)`) across predictors to diagnose multicollinearity.
    pub compute_vif: bool,
    /// Optional explicit [`ModelFormulaSpec`] supporting intercept toggle, 2-/3-way interactions, powers, and square roots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<ModelFormulaSpec>,
    /// Optional reduced nested [`ModelFormulaSpec`] compared against the primary model via Extra-SS *F* (Linear) or deviance LRT (Logistic/Poisson) and `Delta AICc`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nested_comparison: Option<ModelFormulaSpec>,
    /// Observation weighting specification (`None`, analytical `WeightingScheme`, or explicit weight column).
    #[serde(default, skip_serializing_if = "is_default")]
    pub weights: GlmWeightSpec,
    /// Dispersion / covariance estimation mode (`Canonical`, `QuasiPoisson`, or `RobustSandwich`).
    #[serde(default, skip_serializing_if = "is_default")]
    pub dispersion_mode: GlmDispersionMode,
    /// Optional classification probability cutoff in `(0, 1)` for Logistic GLMs (`None` defaults to `0.5`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classification_cutoff: Option<f64>,
    /// Confidence-interval method (`Wald` or `ProfileLikelihood`) for regression parameters and odds/rate ratios.
    #[serde(default, skip_serializing_if = "is_default")]
    pub ci_method: RegressionCiMethod,
    /// When `true`, emits row-level leverage `h_ii`, Cook's `D`, DFBETAs, and standardized/studentized/deviance residuals.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub emit_influence_diagnostics: bool,
}

impl Default for GlmSpec {
    fn default() -> Self {
        Self {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: Vec::new(),
            reference_levels: Vec::new(),
            compute_vif: true,
            formula: None,
            nested_comparison: None,
            weights: GlmWeightSpec::None,
            dispersion_mode: GlmDispersionMode::Canonical,
            classification_cutoff: None,
            ci_method: RegressionCiMethod::Wald,
            emit_influence_diagnostics: false,
        }
    }
}

/// Pairwise distance metric for hierarchical and multivariate clustering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ClusterDistance {
    /// L2 Euclidean distance `sqrt(sum_k (x_{ik} - x_{jk})^2)`.
    #[default]
    #[serde(alias = "euclidean", alias = "l2")]
    Euclidean,
    /// L1 city-block Manhattan distance `sum_k |x_{ik} - x_{jk}|`.
    #[serde(alias = "manhattan", alias = "l1")]
    Manhattan,
    /// Correlation dissimilarity `1 - r_{ij}` based on Pearson's correlation across features.
    #[serde(alias = "pearson", alias = "correlation")]
    Pearson,
    /// Angular cosine dissimilarity `1 - (x_i . x_j) / (||x_i||_2 ||x_j||_2)`.
    #[serde(alias = "cosine")]
    Cosine,
}

/// Agglomerative linkage criterion for hierarchical clustering (Lance & Williams 1967).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ClusterLinkage {
    /// Ward's minimum within-cluster variance increase (`Delta ESS`; Ward 1963).
    #[default]
    #[serde(alias = "ward", alias = "ward_d2", alias = "ward.d2")]
    Ward,
    /// Farthest-neighbor maximum pairwise inter-cluster distance.
    #[serde(alias = "complete")]
    Complete,
    /// Nearest-neighbor minimum pairwise inter-cluster distance.
    #[serde(alias = "single")]
    Single,
    /// Unweighted Pair Group Method with Arithmetic Mean (`|A| * |B|`-weighted average pairwise distance; Sokal & Michener 1958).
    #[serde(alias = "upgma", alias = "average")]
    Upgma,
    /// Weighted Pair Group Method with Arithmetic Mean (equal `0.5` weight to each merged branch).
    #[serde(alias = "wpgma", alias = "weighted_average")]
    Wpgma,
    /// Squared/Euclidean distance between cluster centroids (UPGMC).
    #[serde(alias = "centroid", alias = "upgmc")]
    Centroid,
    /// Gower's unweighted midpoint centroid linkage (WPGMC; Gower 1967).
    #[serde(alias = "median", alias = "wpgmc")]
    Median,
}

/// Partitioning algorithm for *k*-means clustering inside [`MultivariateSpec::Clustering`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum KMeansAlgorithm {
    /// Classical Lloyd (1982) batch assignment and centroid update iterations (default).
    #[default]
    #[serde(alias = "lloyd")]
    Lloyd,
    /// Hartigan–Wong (1979) live-transfer greedy local search minimizing within-cluster SSE.
    #[serde(alias = "hartigan_wong", alias = "hw")]
    HartiganWong,
    /// MacQueen (1967) incremental online centroid update algorithm.
    #[serde(alias = "macqueen", alias = "mac_queen")]
    MacQueen,
}

/// Clustering orientation for hierarchical clustering inside [`MultivariateSpec::Clustering`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ClusterDirection {
    /// Cluster rows / observations (default).
    #[default]
    #[serde(alias = "rows")]
    Rows,
    /// Cluster columns / variables.
    #[serde(alias = "columns", alias = "cols")]
    Columns,
    /// Cluster both rows and columns independently (biclustering / clustered heatmap).
    #[serde(alias = "both")]
    Both,
}

/// Component retention criterion for Principal Component Analysis ([`MultivariateSpec::Pca`]).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum PcaRetentionRule {
    /// Default Kaiser (`lambda > 1` when standardized) or Horn parallel-analysis rule when a seed is provided.
    #[default]
    KaiserOrParallel,
    /// Retain all principal components with eigenvalue strictly greater than the specified threshold.
    EigenvalueCutoff(f64),
    /// Retain an explicit fixed number of leading principal components (`>= 1`).
    FixedCount(usize),
    /// Retain the smallest prefix of components explaining at least the target cumulative variance percentage in `(0, 100]`.
    CumulativeVariancePercent(f64),
    /// Retain every non-trivial principal component.
    SelectAll,
}

/// Correlation coefficient family for [`MultivariateSpec::CorrelationMatrix`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum CorrelationMethod {
    /// Pearson product-moment linear correlation *r* with Fisher-*z* confidence intervals (Pearson 1896).
    #[default]
    #[serde(alias = "pearson")]
    Pearson,
    /// Spearman rank-order correlation *rho* with mid-rank tie handling (Spearman 1904).
    #[serde(alias = "spearman", alias = "spearman_rank")]
    Spearman,
    /// Kendall's *tau_b* rank correlation with tie-adjusted asymptotic normal *p*-value (Kendall 1938, 1945).
    #[serde(alias = "kendall", alias = "kendall_tau_b", alias = "tau_b")]
    KendallTauB,
}

impl CorrelationMethod {
    /// Resolve the active correlation coefficient from the optional [`CorrelationMethod`] override
    /// and the legacy `spearman_rank` boolean (`Some(m)` takes precedence over `spearman_rank`).
    #[must_use]
    pub const fn resolve(spearman_rank: bool, method: Option<Self>) -> Self {
        match method {
            Some(m) => m,
            None => {
                if spearman_rank {
                    Self::Spearman
                } else {
                    Self::Pearson
                }
            }
        }
    }
}

/// Exploratory multivariate analysis or Rubin multiple-imputation specification (`crates/stats::multivariate`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MultivariateSpec {
    /// Principal Component Analysis via SVD of the centered (and optionally standardized) data matrix (Jolliffe 2002),
    /// or supervised Principal Component Regression (PCR) when `pcr_outcome_column` is specified.
    Pca {
        /// When `true`, centers and scales each continuous variable to unit variance (correlation-matrix PCA); when `false`, centers only (covariance-matrix PCA).
        standardize: bool,
        /// Optional deterministic PRNG seed enabling Horn (1965) Monte Carlo parallel analysis eigenvalue retention thresholds; `None` uses Kaiser (`lambda > 1`) / cumulative-variance criteria only.
        parallel_analysis_seed: Option<u64>,
        /// Optional zero-based continuous outcome variable column index enabling supervised Principal Component Regression (PCR); `None` runs unsupervised PCA.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pcr_outcome_column: Option<usize>,
        /// Principal component retention rule (`KaiserOrParallel`, `EigenvalueCutoff`, `FixedCount`, `CumulativeVariancePercent`, or `SelectAll`).
        #[serde(default, skip_serializing_if = "is_default")]
        retention_rule: PcaRetentionRule,
        /// When `true`, emits additional diagnostic matrix tabs (standardized data, covariance/correlation, squared cosines, and contributions).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        emit_extra_matrices: bool,
    },
    /// Pairwise correlation matrix across continuous columns (Pearson *r*, Spearman *rho*, or Kendall's *tau_b*) with two-sided *p*-values and BH FDR adjustment.
    CorrelationMatrix {
        /// Legacy flag selecting Spearman rank-order correlation when `method` is `None`.
        #[serde(default)]
        spearman_rank: bool,
        /// Correlation coefficient family (`Pearson`, `Spearman`, or `KendallTauB`); when `None`, falls back to `spearman_rank` for backward compatibility.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        method: Option<CorrelationMethod>,
    },
    /// Agglomerative hierarchical clustering and optional *k*-means++ partitioning with silhouette diagnostics (Arthur & Vassilvitskii 2007; Rousseeuw 1987).
    Clustering {
        /// Optional cluster count `k >= 2` for *k*-means++ partitioning; `None` runs agglomerative hierarchical clustering only.
        k_means_k: Option<usize>,
        /// Observation-to-observation dissimilarity metric for hierarchical clustering.
        #[serde(default)]
        distance: ClusterDistance,
        /// Inter-cluster agglomerative merge criterion.
        #[serde(default)]
        linkage: ClusterLinkage,
        /// Optional upper cluster count `K_max >= 2` for a `k = 2..=K_max` elbow/silhouette sweep; `None` uses the default bounded sweep when applicable.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        k_sweep_max: Option<usize>,
        /// When `true`, evaluates the 17-index consensus optimal-*k* suite (including Tibshirani et al. 2001 Gap statistic) and emits cluster metrics tabs.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        consensus_optimal_k: bool,
        /// Partitioning algorithm used for *k*-means (`Lloyd`, `HartiganWong`, or `MacQueen`).
        #[serde(default, skip_serializing_if = "is_default")]
        kmeans_algorithm: KMeansAlgorithm,
        /// Orientation for hierarchical clustering (`Rows`, `Columns`, or `Both`).
        #[serde(default, skip_serializing_if = "is_default")]
        cluster_direction: ClusterDirection,
        /// Optional dendrogram cut height extracting flat cluster assignments from hierarchical merges.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cut_height: Option<f64>,
        /// When `true`, emits a one-way ANOVA feature-separation summary tab across *k*-means clusters.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        emit_anova_tab: bool,
    },
    /// Chained-equations / predictive-mean-matching Multiple Imputation with Rubin's (1987) pooling rules across `m` completed datasets.
    MultipleImputation {
        /// Number of imputed completed datasets `m >= 2` (commonly `5`–`20`).
        imputations_m: usize,
        /// Number of Gibbs / chained-equations sweep iterations per imputation.
        max_iters: usize,
        /// Deterministic PRNG seed ensuring reproducible imputations.
        seed: u64,
        /// Optional zero-based outcome variable column index for pooled linear regression across the `m` imputations; `None` reports pooled column means/SDs only.
        #[serde(default)]
        response_column: Option<usize>,
        /// Zero-based predictor variable column indices when `response_column` is `Some(_)`.
        #[serde(default)]
        predictor_columns: Vec<usize>,
    },
}
