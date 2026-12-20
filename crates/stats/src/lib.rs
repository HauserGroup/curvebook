//! Biostatistics & Multiplicity Engine for CurveBook (Layer L2).
//!
//! Provides column descriptive statistics, normality & lognormality tests, outlier detection
//! (Grubbs & standalone ROUT), two-group comparisons & Bland–Altman agreement, one-/two-/three-/N-way
//! ANOVA, repeated-measures sphericity corrections, mixed-effects REML, nested hierarchical ANOVA,
//! all 14+ FWER/FDR multiple comparison procedures, contingency tables & kappa agreement,
//! Kaplan–Meier & Cox PH survival models, DeLong ROC curves, multiple linear/logistic/Poisson GLMs,
//! and PCA / correlation / clustering.
//!
//! # Example
//!
//! ```
//! use curvebook_math::ConfidenceLevel;
//! use curvebook_stats::two_group::welch_t_test;
//!
//! let control = [10.2, 11.0, 9.8, 10.5, 10.9];
//! let treated = [13.8, 14.4, 15.1, 13.5, 14.9];
//!
//! let res = welch_t_test(&treated, &control, true, ConfidenceLevel::DEFAULT_95)
//!     .expect("two finite samples with n >= 2");
//! assert!((res.difference - 3.86).abs() < 1e-12);
//! assert!(res.ci.0 > 2.9 && res.ci.1 < 4.8);
//! assert!(res.df > 6.5 && res.df < 8.0);
//! assert!(res.p_value < 1e-4);
//! assert!(res.effect_sizes.hedges_g > 5.0);
//! ```

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![allow(clippy::indexing_slicing)]
// Legacy dense matrix/solver indexing (FA-SEC23-03); string_slice remains denied and all 14 I/O/boundary/app crates enforce workspace indexing_slicing = "deny".
#![deny(missing_docs)]

pub use curvebook_stats_anova as anova;
pub use curvebook_stats_categorical::{categorical, frequency, roc};
pub use curvebook_stats_core::{assumptions, common, error, exact_min_p, formula_design, multiplicity};
pub use curvebook_stats_multivariate::{manova, multivariate};
pub use curvebook_stats_power::{
    CorrelationPowerMethod, DEFAULT_RANGE_SWEEP_POINTS, DesignAnalysisOutcome, DesignAnalysisSummary, DesignCurvePoint, MAX_RANGE_SWEEP_POINTS,
    OneSidedDirection, PowerAnalysisRequest, PowerAnalysisResult, PowerCurvePoint, PowerEffectSpec, PowerSolveTarget, PowerTestFamily,
    RetrodesignPoint, SensitivityCell, SurvivalPowerMethod, TailMode, TwoProportionsMethod, compute_power_curve, compute_sensitivity_table,
    design_analysis_supports_family, power, retrodesign, retrodesign_range, solve_power,
};
pub use curvebook_stats_regression::{glm_ext, regression, simple_logistic};
pub use curvebook_stats_survival::{competing_risks, cox_ext, survival};
pub mod bootstrap;
pub mod cld;
pub mod column;
pub mod lognormal;
pub mod pvalue_stack;
pub mod two_group;
pub mod variance_homogeneity;

use std::sync::atomic::AtomicBool;

use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, ResultSheet};

pub use curvebook_stats_core::error::{CancellableStatsError, StatsError};

/// High-level families of statistical analyses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisFamily {
    /// Column-wise descriptive statistics, quantiles, medians, normality, and single-column outlier tests.
    Descriptive,
    /// Two-sample paired and unpaired comparisons (Student/Welch *t*, Mann–Whitney, Wilcoxon, KS, Bland–Altman).
    TwoGroupComparison,
    /// One-way parametric (ordinary/Welch/Brown–Forsythe/RM) and Kruskal–Wallis / Friedman ANOVAs.
    OneWayAnova,
    /// Two-way factorial and repeated-measures ANOVA / mixed-effects REML analyses.
    TwoWayAnova,
    /// Three-way factorial and repeated-measures ANOVA / mixed-effects REML analyses.
    ThreeWayAnova,
    /// Hierarchical nested *t*-test and nested one-way random-effects ANOVA.
    NestedComparison,
    /// Contingency table tests ($\chi^2$, Fisher exact, McNemar, Barnard exact, binomial, Cohen's kappa, relative ratios).
    Contingency,
    /// Kaplan–Meier curves, log-rank/Gehan tests, hazard ratios, and Cox proportional hazards regression.
    Survival,
    /// Pairwise Pearson/Spearman correlation matrices, simple logistic, Passing–Bablok, and GLMs.
    Correlation,
    /// Multivariate PCA, hierarchical/k-means clustering, and multiple imputation.
    Multivariate,
    /// Sample size, achieved power, minimum detectable effect, power curves, and sensitivity grids.
    PowerAndSampleSize,
}

/// Dispatch any statistical [`AnalysisSpec`] handled by `curvebook-stats` against a [`DataSheet`]
/// and produce a complete [`ResultSheet`] (scalars, tabs, pairwise comparison records, curves, and
/// plain-language `ChecklistItem` diagnostics).
pub fn run_analysis(sheet: &DataSheet, spec: &AnalysisSpec) -> Result<ResultSheet, StatsError> {
    match run_analysis_cancellable(sheet, spec, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(err)) => Err(err),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "cancelled" }),
    }
}

/// Dispatch any statistical [`AnalysisSpec`] handled by `curvebook-stats` against a [`DataSheet`]
/// with cooperative cancellation checked via `cancelled`.
pub fn run_analysis_cancellable(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    if curvebook_stats_core::is_cancelled(cancelled) {
        return Err(CancellableStatsError::Cancelled);
    }
    match &spec.kind {
        AnalysisKind::Contingency(_)
        | AnalysisKind::CochranMantelHaenszel(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::FrequencyDistribution(_) => {
            return curvebook_stats_categorical::run_categorical_analysis_cancellable(sheet, spec, cancelled);
        }
        AnalysisKind::PowerAnalysis(_) => {
            return curvebook_stats_power::run_power_analysis_sheet(sheet, spec).map_err(CancellableStatsError::from);
        }
        AnalysisKind::PassingBablok(_) | AnalysisKind::GeneralizedLinearModel(_) | AnalysisKind::SimpleLogisticRegression(_) => {
            return curvebook_stats_regression::run_regression_analysis_cancellable(sheet, spec, cancelled);
        }
        AnalysisKind::Multivariate(_) | AnalysisKind::Manova(_) => {
            return curvebook_stats_multivariate::run_multivariate_and_manova_analysis_cancellable(sheet, spec, cancelled);
        }
        AnalysisKind::Survival(_) | AnalysisKind::CompetingRisks(_) => {
            return curvebook_stats_survival::run_survival_and_cif_analysis_cancellable(sheet, spec, cancelled);
        }
        AnalysisKind::Transform(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::RowStatistics(_)
        | AnalysisKind::FractionOfTotal(_)
        | AnalysisKind::CurveCalculus(_) => {
            return Err(CancellableStatsError::Stats(StatsError::IncompatibleTable {
                analysis: "transform (handled by curvebook-transform)",
                actual: sheet.archetype.kind(),
            }));
        }
        AnalysisKind::MonteCarloSimulation(_) => {
            return Err(CancellableStatsError::Stats(StatsError::IncompatibleTable {
                analysis: "monte carlo (handled by curvebook-engine)",
                actual: sheet.archetype.kind(),
            }));
        }
        AnalysisKind::LinearRegression(_) | AnalysisKind::NonlinearRegression(_) => {
            return Err(CancellableStatsError::Stats(StatsError::IncompatibleTable {
                analysis: "curve fitting (handled by curvebook-fit)",
                actual: sheet.archetype.kind(),
            }));
        }
        AnalysisKind::ImportedSnapshot(_) => {
            return Err(CancellableStatsError::Stats(StatsError::IncompatibleAnalysisSpec {
                expected: "computed statistical analysis (imported snapshot)",
            }));
        }
        AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::OutlierDetection(_)
        | AnalysisKind::TwoGroupComparison(_)
        | AnalysisKind::BlandAltman(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::NestedComparison(_)
        | AnalysisKind::PValueStack(_)
        | AnalysisKind::LeveneTest(_)
        | AnalysisKind::Ancova(_) => {}
    }
    common::enforce_summary_mode_matrix(sheet, &spec.kind)?;
    let mut out = match &spec.kind {
        AnalysisKind::DescriptiveStats(d) => column::run_descriptive_analysis(sheet, spec, d).map_err(CancellableStatsError::from),
        AnalysisKind::OutlierDetection(o) => column::run_outlier_analysis(sheet, spec, *o).map_err(CancellableStatsError::from),
        AnalysisKind::TwoGroupComparison(t) => two_group::run_two_group_analysis_cancellable(sheet, spec, t, cancelled),
        AnalysisKind::BlandAltman(ba) => two_group::run_bland_altman_analysis(sheet, spec, ba).map_err(CancellableStatsError::from),
        AnalysisKind::MultipleRowTTests(mr) => two_group::run_multiple_row_t_tests_analysis(sheet, spec, mr).map_err(CancellableStatsError::from),
        AnalysisKind::OneWayAnova(a) => anova::run_one_way_anova(sheet, spec, a).map_err(CancellableStatsError::from),
        AnalysisKind::FactorialAnova(f) => anova::run_factorial_anova(sheet, spec, f).map_err(CancellableStatsError::from),
        AnalysisKind::NestedComparison(n) => anova::run_nested_analysis(sheet, spec, n).map_err(CancellableStatsError::from),
        AnalysisKind::PValueStack(ps) => pvalue_stack::run_pvalue_stack_analysis(sheet, spec, ps).map_err(CancellableStatsError::from),
        AnalysisKind::LeveneTest(lt) => variance_homogeneity::run_levene_analysis(sheet, spec, lt).map_err(CancellableStatsError::from),
        AnalysisKind::Ancova(anc) => anova::run_ancova_analysis(sheet, spec, anc).map_err(CancellableStatsError::from),
        AnalysisKind::Contingency(_)
        | AnalysisKind::CochranMantelHaenszel(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::FrequencyDistribution(_)
        | AnalysisKind::PowerAnalysis(_)
        | AnalysisKind::PassingBablok(_)
        | AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::SimpleLogisticRegression(_)
        | AnalysisKind::Multivariate(_)
        | AnalysisKind::Manova(_)
        | AnalysisKind::Survival(_)
        | AnalysisKind::CompetingRisks(_)
        | AnalysisKind::Transform(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::RowStatistics(_)
        | AnalysisKind::FractionOfTotal(_)
        | AnalysisKind::CurveCalculus(_)
        | AnalysisKind::MonteCarloSimulation(_)
        | AnalysisKind::LinearRegression(_)
        | AnalysisKind::NonlinearRegression(_)
        | AnalysisKind::ImportedSnapshot(_) => {
            Err(CancellableStatsError::Stats(StatsError::IncompatibleAnalysisSpec { expected: "local statistical analysis" }))
        }
    }?;
    common::finalize_result_sheet(&mut out, &spec.kind);
    Ok(out)
}
