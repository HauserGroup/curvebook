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
pub use curvebook_stats_core::{assumptions, common, error, exact_min_p, formula_design, multiplicity};
pub mod bootstrap;
pub mod categorical;
pub mod cld;
pub mod column;
pub mod competing_risks;
pub mod cox_ext;
pub mod frequency;
pub mod glm_ext;
pub mod lognormal;
pub mod manova;
pub mod multivariate;
pub mod power;
pub mod pvalue_stack;
pub mod regression;
pub mod retrodesign;
pub mod roc;
pub mod simple_logistic;
pub mod survival;
pub mod two_group;
pub mod variance_homogeneity;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, ResultSheet};

pub use curvebook_stats_core::error::StatsError;
pub use power::{
    CorrelationPowerMethod, OneSidedDirection, PowerAnalysisRequest, PowerAnalysisResult, PowerCurvePoint, PowerEffectSpec, PowerSolveTarget,
    PowerTestFamily, SensitivityCell, SurvivalPowerMethod, TailMode, TwoProportionsMethod, compute_power_curve, compute_sensitivity_table,
    solve_power,
};
pub use retrodesign::{
    DEFAULT_RANGE_SWEEP_POINTS, DesignAnalysisOutcome, DesignAnalysisSummary, DesignCurvePoint, MAX_RANGE_SWEEP_POINTS, RetrodesignPoint,
    design_analysis_supports_family, retrodesign, retrodesign_range,
};

/// Error returned by cooperatively cancellable statistical dispatch entry points such as
/// [`run_analysis_cancellable`] and [`two_group::brunner_munzel_with_options`].
#[derive(Debug, Clone, PartialEq)]
pub enum CancellableStatsError {
    /// Computation stopped cleanly because the caller's cancellation flag was set.
    Cancelled,
    /// Underlying statistical validation or computation failure.
    Stats(StatsError),
}

impl fmt::Display for CancellableStatsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("statistical analysis cancelled by caller"),
            Self::Stats(err) => fmt::Display::fmt(err, f),
        }
    }
}

impl std::error::Error for CancellableStatsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Cancelled => None,
            Self::Stats(err) => Some(err),
        }
    }
}

impl From<StatsError> for CancellableStatsError {
    fn from(value: StatsError) -> Self {
        Self::Stats(value)
    }
}

impl From<curvebook_math::MathError> for CancellableStatsError {
    fn from(value: curvebook_math::MathError) -> Self {
        Self::Stats(StatsError::from(value))
    }
}

impl From<curvebook_doc::DocError> for CancellableStatsError {
    fn from(value: curvebook_doc::DocError) -> Self {
        Self::Stats(StatsError::from(value))
    }
}

impl From<curvebook_doc::SummaryPointError> for CancellableStatsError {
    fn from(value: curvebook_doc::SummaryPointError) -> Self {
        Self::Stats(StatsError::from(value))
    }
}

impl From<curvebook_doc::SummaryModeViolation> for CancellableStatsError {
    fn from(value: curvebook_doc::SummaryModeViolation) -> Self {
        Self::Stats(StatsError::from(value))
    }
}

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
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(CancellableStatsError::Cancelled);
    }
    if !matches!(
        spec.kind,
        AnalysisKind::Transform(_)
            | AnalysisKind::FitSplineLowess(_)
            | AnalysisKind::AreaUnderCurve(_)
            | AnalysisKind::RowStatistics(_)
            | AnalysisKind::FractionOfTotal(_)
            | AnalysisKind::CurveCalculus(_)
            | AnalysisKind::MonteCarloSimulation(_)
            | AnalysisKind::LinearRegression(_)
            | AnalysisKind::NonlinearRegression(_)
            | AnalysisKind::ImportedSnapshot(_)
    ) {
        common::enforce_summary_mode_matrix(sheet, &spec.kind)?;
    }
    let mut out = match &spec.kind {
        AnalysisKind::DescriptiveStats(d) => column::run_descriptive_analysis(sheet, spec, d).map_err(CancellableStatsError::from),
        AnalysisKind::OutlierDetection(o) => column::run_outlier_analysis(sheet, spec, *o).map_err(CancellableStatsError::from),
        AnalysisKind::TwoGroupComparison(t) => two_group::run_two_group_analysis_cancellable(sheet, spec, t, cancelled),
        AnalysisKind::BlandAltman(ba) => two_group::run_bland_altman_analysis(sheet, spec, ba).map_err(CancellableStatsError::from),
        AnalysisKind::MultipleRowTTests(mr) => two_group::run_multiple_row_t_tests_analysis(sheet, spec, mr).map_err(CancellableStatsError::from),
        AnalysisKind::PassingBablok(pb) => regression::run_passing_bablok_analysis_cancellable(sheet, spec, pb, cancelled),
        AnalysisKind::OneWayAnova(a) => anova::run_one_way_anova(sheet, spec, a).map_err(CancellableStatsError::from),
        AnalysisKind::FactorialAnova(f) => anova::run_factorial_anova(sheet, spec, f).map_err(CancellableStatsError::from),
        AnalysisKind::NestedComparison(n) => anova::run_nested_analysis(sheet, spec, n).map_err(CancellableStatsError::from),
        AnalysisKind::Contingency(c) => categorical::run_contingency_analysis_cancellable(sheet, spec, c, cancelled),
        AnalysisKind::Survival(s) => survival::run_survival_analysis(sheet, spec, s).map_err(CancellableStatsError::from),
        AnalysisKind::RocCurve(r) => roc::run_roc_analysis(sheet, spec, r).map_err(CancellableStatsError::from),
        AnalysisKind::GeneralizedLinearModel(g) => regression::run_glm_analysis_cancellable(sheet, spec, g, cancelled),
        AnalysisKind::Multivariate(m) => multivariate::run_multivariate_analysis_cancellable(sheet, spec, m, cancelled),
        AnalysisKind::Transform(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::RowStatistics(_)
        | AnalysisKind::FractionOfTotal(_)
        | AnalysisKind::CurveCalculus(_) => Err(CancellableStatsError::Stats(StatsError::IncompatibleTable {
            analysis: "transform (handled by curvebook-transform)",
            actual: sheet.archetype.kind(),
        })),
        AnalysisKind::MonteCarloSimulation(_) => Err(CancellableStatsError::Stats(StatsError::IncompatibleTable {
            analysis: "monte carlo (handled by curvebook-engine)",
            actual: sheet.archetype.kind(),
        })),
        AnalysisKind::LinearRegression(_) | AnalysisKind::NonlinearRegression(_) => {
            Err(CancellableStatsError::Stats(StatsError::IncompatibleTable {
                analysis: "curve fitting (handled by curvebook-fit)",
                actual: sheet.archetype.kind(),
            }))
        }
        AnalysisKind::PValueStack(ps) => pvalue_stack::run_pvalue_stack_analysis(sheet, spec, ps).map_err(CancellableStatsError::from),
        AnalysisKind::PowerAnalysis(p) => power::run_power_analysis(sheet, spec, p).map_err(CancellableStatsError::from),
        AnalysisKind::SimpleLogisticRegression(sl) => {
            simple_logistic::run_simple_logistic_analysis(sheet, spec, sl).map_err(CancellableStatsError::from)
        }
        AnalysisKind::LeveneTest(lt) => variance_homogeneity::run_levene_analysis(sheet, spec, lt).map_err(CancellableStatsError::from),
        AnalysisKind::FrequencyDistribution(fd) => {
            frequency::run_frequency_distribution_analysis(sheet, spec, fd).map_err(CancellableStatsError::from)
        }
        AnalysisKind::Ancova(anc) => anova::run_ancova_analysis(sheet, spec, anc).map_err(CancellableStatsError::from),
        AnalysisKind::Manova(m) => manova::run_manova_analysis(sheet, spec, m).map_err(CancellableStatsError::from),
        AnalysisKind::CompetingRisks(cr) => competing_risks::run_competing_risks_analysis(sheet, spec, cr).map_err(CancellableStatsError::from),
        AnalysisKind::CochranMantelHaenszel(cmh) => categorical::run_cmh_analysis(sheet, spec, cmh).map_err(CancellableStatsError::from),
        AnalysisKind::ImportedSnapshot(_) => {
            Err(CancellableStatsError::Stats(StatsError::IncompatibleAnalysisSpec { expected: "computed statistical analysis (imported snapshot)" }))
        }
    }?;
    attach_positive_dependence_note(&mut out, &spec.kind);
    if !matches!(spec.kind, AnalysisKind::PowerAnalysis(_) | AnalysisKind::PValueStack(_)) {
        assumptions::append_uncheckable_assumptions(&mut out.checklist, None);
    }
    attach_stated_null_and_assumptions(&mut out, &spec.kind);
    Ok(out)
}

fn attach_stated_null_and_assumptions(out: &mut ResultSheet, kind: &AnalysisKind) {
    let Some(spec) = curvebook_doc::test_assumptions_for_kind(kind) else {
        return;
    };
    const TITLE: &str = "Null hypothesis and supporting assumptions";
    if out.checklist.iter().any(|c| c.assumption == TITLE) {
        return;
    }
    out.checklist.push(common::checklist_item(
        TITLE,
        curvebook_doc::ChecklistStatus::Info,
        Some(String::from(spec.test_label)),
        spec.format_summary(),
    ));
}

fn attach_positive_dependence_note(out: &mut ResultSheet, kind: &AnalysisKind) {
    let procedure = match kind {
        AnalysisKind::OneWayAnova(a) => Some(multiplicity::MultiplicityProcedure::from(a.multiplicity.method)),
        AnalysisKind::FactorialAnova(f) => Some(multiplicity::MultiplicityProcedure::from(f.multiplicity.method)),
        AnalysisKind::NestedComparison(n) => Some(multiplicity::MultiplicityProcedure::from(n.multiplicity.method)),
        AnalysisKind::Ancova(a) => Some(multiplicity::MultiplicityProcedure::from(a.multiplicity.method)),
        AnalysisKind::MultipleRowTTests(m) => Some(multiplicity::MultiplicityProcedure::from(m.multiplicity.method)),
        AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            Some(multiplicity::MultiplicityProcedure::from(multiplicity.method))
        }
        _ => None,
    };
    if let Some(proc) = procedure
        && let Some(note) = multiplicity::positive_dependence_note(proc)
    {
        for tab in &mut out.tabs {
            if tab.kind == curvebook_doc::ResultTabKind::MultipleComparisons && !tab.footnotes.iter().any(|f| f == note) {
                tab.footnotes.push(String::from(note));
            }
        }
    }
}
