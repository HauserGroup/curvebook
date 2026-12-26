//! Read-only on-demand sensitivity comparisons (`R26.12`, `SP5.4`).
//!
//! Evaluates narrow, explicit perturbation pairs over an existing [`ResultSheet`] without
//! mutating the document, reusing 100% of CurveBook's `D1`-verified statistical and curve-fitting
//! engines:
//! 1. **With vs. without excluded points** (`same_estimand = true`) when the source table has
//!    at least one excluded cell inside the analyzed scope.
//! 2. **Parametric vs. rank-based** (`same_estimand = false`) for two-group, paired, one-sample,
//!    and one-way / repeated-measures ANOVA analyses, explicitly labelling the estimand shift.
//! 3. **Nonlinear regression error-model weighting / robustness** (`same_estimand = true`):
//!    unweighted OLS vs. `1/Y^2` Predicted-Y IRLS vs. robust Cauchy fit.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::analysis::{AlternativeHypothesis, AnalysisRecomputeStrategy, descriptor_for_kind};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CiBound, DataSheet, ErrorCode, FitMethod, HookSource, MultiplicityMethod, MultiplicitySpec, NonlinearFitSpec,
    OneWayAnovaSpec, OneWayMethod, OutlierHandling, ProjectDocument, ResultSheet, ResultStatus, RmSphericityCorrection, SheetId, TwoGroupMethod,
    TwoGroupSpec, WeightingScheme, WeightingSource, resolve_result_excluded_cell_count,
};
use curvebook_fit::{HookContext, get_builtin_model};
use curvebook_math::format_exact_float;
use serde::{Deserialize, Serialize};

use crate::EngineError;
use crate::dag::{resolve_origin_info_sheet_id, resolve_source_table, validate_info_constant_hooks};
use crate::methods_report::sensitivity::{
    FitParamHeadline, HeadlineCi, SensitivityHeadline, extract_sensitivity_headline, format_ci_bound, format_estimate_with_ci, unexclude_data_sheet,
};

fn check_cancelled(cancelled: Option<&AtomicBool>) -> Result<(), EngineError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(EngineError::with_code(ErrorCode::Cancelled, "sensitivity comparison cancelled by caller").with_retryable(true));
    }
    Ok(())
}

/// Category of sensitivity perturbation evaluated by [`compute_sensitivity_comparison`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensitivityPerturbationKind {
    /// Re-run the identical specification with all excluded cells in the analyzed scope included.
    IncludeExcludedPoints,
    /// Compare a parametric model against its paired/unpaired rank-based counterpart (different estimand).
    ParametricVsRankBased,
    /// Compare unweighted OLS, `1/Y^2` Predicted-Y IRLS, and robust Cauchy nonlinear fits.
    NonlinearWeightingOrRobust,
}

/// Confidence-interval endpoint for serialized sensitivity summaries.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum SensitivityCiBound {
    Finite(f64),
    Open,
    Unavailable,
}

impl From<CiBound> for SensitivityCiBound {
    fn from(bound: CiBound) -> Self {
        match bound {
            CiBound::Finite(v) if v.is_finite() => Self::Finite(v),
            CiBound::Finite(_) | CiBound::Unavailable => Self::Unavailable,
            CiBound::Open => Self::Open,
        }
    }
}

impl From<SensitivityCiBound> for CiBound {
    fn from(bound: SensitivityCiBound) -> Self {
        match bound {
            SensitivityCiBound::Finite(v) if v.is_finite() => Self::Finite(v),
            SensitivityCiBound::Finite(_) | SensitivityCiBound::Unavailable => Self::Unavailable,
            SensitivityCiBound::Open => Self::Open,
        }
    }
}

/// Two-sided confidence interval for a headline estimate or fitted parameter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SensitivityCi {
    pub lower: SensitivityCiBound,
    pub upper: SensitivityCiBound,
}

impl From<HeadlineCi> for SensitivityCi {
    fn from(ci: HeadlineCi) -> Self {
        Self { lower: ci.lower.into(), upper: ci.upper.into() }
    }
}

impl From<SensitivityCi> for HeadlineCi {
    fn from(ci: SensitivityCi) -> Self {
        Self { lower: ci.lower.into(), upper: ci.upper.into() }
    }
}

/// Fitted parameter entry inside a [`SensitivityHeadlineSummary`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SensitivityFitParam {
    pub name: String,
    pub estimate: Option<f64>,
    pub se: Option<f64>,
    pub ci: Option<SensitivityCi>,
    pub status_note: Option<String>,
}

impl From<FitParamHeadline> for SensitivityFitParam {
    fn from(p: FitParamHeadline) -> Self {
        Self { name: p.name, estimate: p.estimate, se: p.se, ci: p.ci.map(Into::into), status_note: p.status_note }
    }
}

/// Typed apples-to-apples headline metrics extracted from a baseline or sensitivity branch.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SensitivityHeadlineSummary {
    pub primary_estimate_label: Option<String>,
    pub primary_estimate: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_se_decimals: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_significant_digits: Option<u8>,
    pub primary_ci: Option<SensitivityCi>,
    pub primary_ci_label: Option<String>,
    pub effect_size_label: Option<String>,
    pub effect_size: Option<f64>,
    pub test_statistic_label: Option<String>,
    pub test_statistic: Option<f64>,
    pub p_value: Option<f64>,
    pub p_value_formatted: Option<String>,
    pub fit_parameters: Vec<SensitivityFitParam>,
    pub aicc: Option<f64>,
    pub aicc_note: Option<String>,
    pub residual_scale_label: Option<String>,
    pub residual_scale: Option<f64>,
    pub r_squared: Option<f64>,
    pub n_analyzed: Option<usize>,
}

impl From<SensitivityHeadline> for SensitivityHeadlineSummary {
    fn from(h: SensitivityHeadline) -> Self {
        Self {
            primary_estimate_label: h.primary_estimate_label,
            primary_estimate: h.primary_estimate,
            primary_se_decimals: h.primary_se_decimals,
            output_significant_digits: h.output_significant_digits,
            primary_ci: h.primary_ci.map(Into::into),
            primary_ci_label: h.primary_ci_label,
            effect_size_label: h.effect_size_label,
            effect_size: h.effect_size,
            test_statistic_label: h.test_statistic_label,
            test_statistic: h.test_statistic,
            p_value: h.p_value,
            p_value_formatted: h.p_value_formatted,
            fit_parameters: h.fit_parameters.into_iter().map(Into::into).collect(),
            aicc: h.aicc,
            aicc_note: h.aicc_note,
            residual_scale_label: h.residual_scale_label,
            residual_scale: h.residual_scale,
            r_squared: h.r_squared,
            n_analyzed: h.n_analyzed,
        }
    }
}

/// Evaluation status for a baseline or sensitivity branch (supporting partial-failure resilience).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SensitivityBranchStatus {
    Ok,
    Failed { code: ErrorCode, reason: String },
}

/// Baseline analysis summary shown alongside each sensitivity branch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SensitivityBaseline {
    pub method_label: String,
    pub estimand_label: String,
    pub status: SensitivityBranchStatus,
    pub headline: Option<SensitivityHeadlineSummary>,
}

/// One sensitivity branch evaluated against the baseline analysis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SensitivityBranch {
    pub id: String,
    pub perturbation: SensitivityPerturbationKind,
    pub label: String,
    pub method_label: String,
    /// `true` when the branch targets the same population estimand as the baseline (exclusions,
    /// nonlinear error models); `false` when the branch asks a different statistical question
    /// (parametric mean contrast vs. rank-based shift / stochastic dominance; `SP5.4`).
    pub same_estimand: bool,
    pub estimand_label: String,
    pub estimand_note: String,
    pub status: SensitivityBranchStatus,
    pub headline: Option<SensitivityHeadlineSummary>,
}

/// Complete read-only sensitivity comparison report returned by `analysis.sensitivityCompare`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SensitivityComparisonReport {
    pub result_sheet_id: String,
    pub result_title: String,
    pub source_sheet_id: String,
    pub source_title: String,
    pub confidence_percent: f64,
    pub excluded_count: usize,
    pub baseline: SensitivityBaseline,
    pub branches: Vec<SensitivityBranch>,
    pub notes: Vec<String>,
}

/// Returns `true` when `spec` has an intrinsic perturbation pair (parametric vs. rank-based or
/// fitted nonlinear regression weighting/robustness) independent of excluded-cell counts.
#[must_use]
pub fn has_intrinsic_sensitivity_branch(spec: &AnalysisSpec) -> bool {
    parametric_rank_counterpart(spec).is_some() || matches!(&spec.kind, AnalysisKind::NonlinearRegression(nl) if !nl.plot_function_only)
}

/// Returns `true` when `res` inside `doc` supports at least one on-demand sensitivity branch.
#[must_use]
pub fn is_sensitivity_supported(doc: &ProjectDocument, res: &ResultSheet) -> bool {
    if res.is_imported() || matches!(res.analysis.kind, AnalysisKind::ImportedSnapshot(_)) {
        return false;
    }
    let Some(source_id) = res.analysis.source_sheet_id.as_ref() else {
        return false;
    };
    let Some(source_ds) = doc.resolve_source_data_sheet(source_id) else {
        return false;
    };
    let desc = descriptor_for_kind(&res.analysis.kind);
    if !matches!(desc.recompute_strategy, AnalysisRecomputeStrategy::Stats | AnalysisRecomputeStrategy::Fit) {
        return false;
    }
    if has_intrinsic_sensitivity_branch(&res.analysis) {
        return true;
    }
    resolve_result_excluded_cell_count(source_ds, res) > 0
}

/// Evaluate all applicable narrow sensitivity perturbation branches for `result_sheet_id` without
/// mutating `doc`.
///
/// # Errors
/// Returns [`EngineError`] if `result_sheet_id` does not exist, is an imported snapshot, lacks a
/// resolvable source table, supports no sensitivity comparisons, or execution is cancelled.
pub fn compute_sensitivity_comparison(
    doc: &ProjectDocument,
    result_sheet_id: &SheetId,
    cancelled: Option<&AtomicBool>,
) -> Result<SensitivityComparisonReport, EngineError> {
    check_cancelled(cancelled)?;
    let res = doc
        .result_sheet(result_sheet_id)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{result_sheet_id}` not found")))?;

    if res.is_imported() || matches!(res.analysis.kind, AnalysisKind::ImportedSnapshot(_)) {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("sensitivity comparison is unavailable for imported snapshot `{result_sheet_id}`"),
        ));
    }
    let Some(source_id) = res.analysis.source_sheet_id.as_ref() else {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("result sheet `{result_sheet_id}` has no linked source data sheet")));
    };
    let source_ds = resolve_source_table(doc, source_id).map_err(|(code, msg)| EngineError::with_code(code, msg))?;
    let desc = descriptor_for_kind(&res.analysis.kind);
    if !matches!(desc.recompute_strategy, AnalysisRecomputeStrategy::Stats | AnalysisRecomputeStrategy::Fit) {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("sensitivity comparison is only defined for statistical and curve-fitting analyses (`{}` is not supported)", desc.title),
        ));
    }

    let excluded_count = resolve_result_excluded_cell_count(source_ds, res);
    let baseline_method_label = describe_method_label(&res.analysis.kind);
    let baseline_estimand_label = describe_estimand_label(&res.analysis.kind);

    // Resolve baseline without mutating `doc`: use stored outputs when `UpToDate`/`FrozenStale`,
    // or evaluate in memory when `Dirty`.
    let baseline = match &res.status {
        ResultStatus::UpToDate | ResultStatus::FrozenStale => {
            let hl = SensitivityHeadlineSummary::from(extract_sensitivity_headline(res));
            SensitivityBaseline {
                method_label: baseline_method_label.clone(),
                estimand_label: baseline_estimand_label.clone(),
                status: SensitivityBranchStatus::Ok,
                headline: Some(hl),
            }
        }
        ResultStatus::Failed { code, message } => SensitivityBaseline {
            method_label: baseline_method_label.clone(),
            estimand_label: baseline_estimand_label.clone(),
            status: SensitivityBranchStatus::Failed { code: *code, reason: message.clone() },
            headline: None,
        },
        ResultStatus::Dirty | ResultStatus::Imported | ResultStatus::ImportedStale => {
            let (status, headline) = evaluate_branch_headline(doc, &res.analysis, source_ds, cancelled)?;
            SensitivityBaseline { method_label: baseline_method_label.clone(), estimand_label: baseline_estimand_label.clone(), status, headline }
        }
    };

    let mut branches = Vec::new();
    let mut notes = Vec::new();

    // (a) With vs. without excluded points (same estimand).
    if excluded_count > 0 {
        let unexcluded_ds = unexclude_data_sheet(source_ds, &res.analysis);
        let (status, headline) = evaluate_branch_headline(doc, &res.analysis, &unexcluded_ds, cancelled)?;
        branches.push(SensitivityBranch {
            id: String::from("include_excluded"),
            perturbation: SensitivityPerturbationKind::IncludeExcludedPoints,
            label: format!("All data ({excluded_count} excluded included)"),
            method_label: baseline_method_label.clone(),
            same_estimand: true,
            estimand_label: baseline_estimand_label.clone(),
            estimand_note: format!("Same target estimand and model evaluated on all observations including the {excluded_count} excluded cell(s)."),
            status,
            headline,
        });
    }

    // (b) Parametric vs. rank-based (explicitly different target estimand).
    if let Some(pair) = parametric_rank_counterpart(&res.analysis) {
        let (status, headline) = evaluate_branch_headline(doc, &pair.spec, source_ds, cancelled)?;
        branches.push(SensitivityBranch {
            id: pair.id.to_owned(),
            perturbation: SensitivityPerturbationKind::ParametricVsRankBased,
            label: pair.label.to_owned(),
            method_label: describe_method_label(&pair.spec.kind),
            same_estimand: false,
            estimand_label: pair.estimand_label.to_owned(),
            estimand_note: format!(
                "Different target estimand: baseline estimates {baseline_estimand_label}; this branch estimates {}.",
                pair.estimand_label
            ),
            status,
            headline,
        });
    }

    // (c) Nonlinear regression weighting / robustness (same structural model parameters under
    // different residual error models).
    if let AnalysisKind::NonlinearRegression(nl_spec) = &res.analysis.kind
        && !nl_spec.plot_function_only
    {
        for variant in nonlinear_sensitivity_variants(&res.analysis, nl_spec) {
            let (status, headline) = evaluate_branch_headline(doc, &variant.spec, source_ds, cancelled)?;
            branches.push(SensitivityBranch {
                id: variant.id.to_owned(),
                perturbation: SensitivityPerturbationKind::NonlinearWeightingOrRobust,
                label: variant.label.to_owned(),
                method_label: describe_method_label(&variant.spec.kind),
                same_estimand: true,
                estimand_label: baseline_estimand_label.clone(),
                estimand_note: variant.estimand_note.to_owned(),
                status,
                headline,
            });
        }
        notes.push(String::from(
            "AICc is intentionally withheld for fixed-weight Predicted-Y IRLS and Robust Cauchy fits because neither maximizes the unweighted/fixed Gaussian log-likelihood.",
        ));
    }

    if branches.is_empty() {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!(
                "no sensitivity perturbation pairs apply to `{}` (no excluded cells, no paired/unpaired rank counterpart, and not a fitted nonlinear curve)",
                res.title()
            ),
        ));
    }

    notes.push(String::from(
        "Read-only comparison: your data table and saved analysis sheet were not modified. Judge scientific importance from the estimates and confidence intervals.",
    ));

    Ok(SensitivityComparisonReport {
        result_sheet_id: res.id.as_str().to_owned(),
        result_title: res.title().to_owned(),
        source_sheet_id: source_ds.id.as_str().to_owned(),
        source_title: source_ds.title.clone(),
        confidence_percent: res.analysis.confidence_level.percent(),
        excluded_count,
        baseline,
        branches,
        notes,
    })
}

fn evaluate_branch_headline(
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    source_ds: &DataSheet,
    cancelled: Option<&AtomicBool>,
) -> Result<(SensitivityBranchStatus, Option<SensitivityHeadlineSummary>), EngineError> {
    check_cancelled(cancelled)?;
    let desc = descriptor_for_kind(&spec.kind);
    let outcome: Result<ResultSheet, (ErrorCode, String)> = match desc.recompute_strategy {
        AnalysisRecomputeStrategy::Stats => {
            if !spec.kind.is_compatible_with(source_ds.kind()) {
                Err((ErrorCode::BadInput, format!("analysis `{}` is incompatible with {} table", spec.effective_title(), source_ds.kind().label())))
            } else {
                match curvebook_stats::run_analysis_cancellable(source_ds, spec, cancelled) {
                    Ok(rs) => Ok(rs),
                    Err(curvebook_stats::CancellableStatsError::Cancelled) => {
                        return Err(EngineError::with_code(ErrorCode::Cancelled, "sensitivity comparison cancelled by caller").with_retryable(true));
                    }
                    Err(curvebook_stats::CancellableStatsError::Stats(err)) => {
                        let mapped = EngineError::from(err);
                        Err((mapped.code, mapped.message))
                    }
                }
            }
        }
        AnalysisRecomputeStrategy::Fit => {
            let primary_info_id = resolve_origin_info_sheet_id(doc, source_ds, spec);
            if let Err(err) = validate_info_constant_hooks(doc, spec, primary_info_id) {
                Err(err)
            } else {
                let has_explicit_info_hook =
                    spec.kind.hooked_sources().iter().any(|h| matches!(h, HookSource::InfoConstant { info_sheet_id: Some(_), .. }));
                let hooks = HookContext {
                    info_sheets: if primary_info_id.is_some() || has_explicit_info_hook { &doc.info_sheets } else { &[] },
                    result_sheets: &doc.result_sheets,
                    data_sheets: &doc.data_sheets,
                    primary_info_sheet_id: primary_info_id,
                    visited_sheets: HashSet::new(),
                };
                match curvebook_fit::execute_analysis_cancellable(spec, source_ds, &hooks, cancelled) {
                    Ok(rs) => Ok(rs),
                    Err(curvebook_fit::FitError::Cancelled) => return Err(EngineError::from(curvebook_fit::FitError::Cancelled)),
                    Err(err) => {
                        let mapped = EngineError::from(err);
                        Err((mapped.code, mapped.message))
                    }
                }
            }
        }
        _ => Err((ErrorCode::BadInput, format!("unsupported sensitivity recompute strategy for `{}`", desc.title))),
    };

    match outcome {
        Ok(rs) => {
            if let ResultStatus::Failed { code, message } = rs.status {
                return Ok((SensitivityBranchStatus::Failed { code, reason: message }, None));
            }
            let hl = SensitivityHeadlineSummary::from(extract_sensitivity_headline(&rs));
            // For nonlinear fits where every dataset failed to converge (e.g., impossible weights
            // or non-converged solver leaving zero finite parameter estimates), surface a typed
            // branch failure rather than an empty row.
            if matches!(spec.kind, AnalysisKind::NonlinearRegression(_))
                && !hl.fit_parameters.is_empty()
                && hl.fit_parameters.iter().all(|p| p.estimate.is_none())
            {
                let detail = hl
                    .fit_parameters
                    .iter()
                    .find_map(|p| p.status_note.clone())
                    .unwrap_or_else(|| String::from("nonlinear fit did not converge to finite parameter estimates"));
                return Ok((SensitivityBranchStatus::Failed { code: ErrorCode::SolverFailed, reason: detail }, Some(hl)));
            }
            Ok((SensitivityBranchStatus::Ok, Some(hl)))
        }
        Err((code, reason)) => Ok((SensitivityBranchStatus::Failed { code, reason }, None)),
    }
}

struct RankCounterpart {
    id: &'static str,
    label: &'static str,
    estimand_label: &'static str,
    spec: AnalysisSpec,
}

fn parametric_rank_counterpart(base: &AnalysisSpec) -> Option<RankCounterpart> {
    match &base.kind {
        AnalysisKind::TwoGroupComparison(tg) => {
            let (id, label, estimand_label, method) = match tg.method {
                TwoGroupMethod::WelchT
                | TwoGroupMethod::UnpairedT
                | TwoGroupMethod::LognormalUnpairedT
                | TwoGroupMethod::LognormalWelchT
                | TwoGroupMethod::YuenT => (
                    "rank_mann_whitney",
                    "Mann\u{2013}Whitney U (rank-based)",
                    "rank-based shift (Hodges\u{2013}Lehmann) / stochastic dominance (Mann\u{2013}Whitney U)",
                    TwoGroupMethod::MannWhitneyU,
                ),
                TwoGroupMethod::MannWhitneyU | TwoGroupMethod::BrunnerMunzel => {
                    ("parametric_welch_t", "Welch's t test (parametric)", "mean difference (A - B) via Welch's t test", TwoGroupMethod::WelchT)
                }
                TwoGroupMethod::PairedT | TwoGroupMethod::RatioPairedT | TwoGroupMethod::PairedYuenT => (
                    "rank_wilcoxon",
                    "Wilcoxon signed-rank (rank-based)",
                    "pseudomedian of paired differences (Wilcoxon signed-rank)",
                    TwoGroupMethod::WilcoxonSignedRank,
                ),
                TwoGroupMethod::WilcoxonSignedRank | TwoGroupMethod::PairedSignTest => (
                    "parametric_paired_t",
                    "Paired t test (parametric)",
                    "mean of paired differences (A - B) via Paired t test",
                    TwoGroupMethod::PairedT,
                ),
                TwoGroupMethod::OneSampleT { hypothetical } | TwoGroupMethod::OneSampleRatioT { hypothetical } => (
                    "rank_one_sample_wilcoxon",
                    "One-sample Wilcoxon (rank-based)",
                    "pseudomedian vs. hypothetical value (one-sample Wilcoxon)",
                    TwoGroupMethod::OneSampleWilcoxon { hypothetical },
                ),
                TwoGroupMethod::OneSampleWilcoxon { hypothetical } => (
                    "parametric_one_sample_t",
                    "One-sample t test (parametric)",
                    "mean vs. hypothetical value (one-sample t test)",
                    TwoGroupMethod::OneSampleT { hypothetical },
                ),
                TwoGroupMethod::KolmogorovSmirnov | TwoGroupMethod::ShiftFunction => return None,
            };
            let mut alt_tg = TwoGroupSpec {
                method,
                equivalence: None,
                bootstrap_ci: None,
                bayes_factor: None,
                permutation_p: false,
                permutation_count: None,
                permutation_seed: None,
                ..tg.clone()
            };
            // Preserve the user's explicit pre-specified direction (`SP3.2`).
            alt_tg.alternative = Some(tg.effective_alternative());
            alt_tg.two_tailed = tg.effective_alternative() == AlternativeHypothesis::TwoSided;
            let mut spec = base.clone();
            spec.kind = AnalysisKind::TwoGroupComparison(alt_tg);
            Some(RankCounterpart { id, label, estimand_label, spec })
        }
        AnalysisKind::OneWayAnova(anova) => {
            let (id, label, estimand_label, method, sphericity) = match anova.method {
                OneWayMethod::WelchAnova
                | OneWayMethod::OrdinaryAnova
                | OneWayMethod::BrownForsytheAndWelch
                | OneWayMethod::LognormalOrdinary
                | OneWayMethod::LognormalWelch
                | OneWayMethod::LognormalWelchBf
                | OneWayMethod::TrimmedMeansAnova => (
                    "rank_kruskal_wallis",
                    "Kruskal\u{2013}Wallis (rank-based)",
                    "stochastic dominance / mean-rank differences across groups (Kruskal\u{2013}Wallis)",
                    OneWayMethod::KruskalWallis,
                    None,
                ),
                OneWayMethod::KruskalWallis => (
                    "parametric_welch_anova",
                    "Welch's ANOVA (parametric)",
                    "group mean differences across conditions (Welch's ANOVA)",
                    OneWayMethod::WelchAnova,
                    None,
                ),
                OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } => (
                    "rank_friedman",
                    "Friedman test (rank-based)",
                    "within-block rank-sum differences across conditions (Friedman)",
                    OneWayMethod::Friedman,
                    None,
                ),
                OneWayMethod::Friedman => (
                    "parametric_rm_anova",
                    "Repeated-measures ANOVA (Greenhouse\u{2013}Geisser)",
                    "within-subject mean differences across conditions (RM ANOVA)",
                    OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
                    Some(RmSphericityCorrection::GreenhouseGeisser),
                ),
            };
            let mult_method = if anova.multiplicity.method == MultiplicityMethod::None {
                MultiplicityMethod::None
            } else {
                method.default_all_pairs_multiplicity()
            };
            let alt_anova = OneWayAnovaSpec {
                method,
                mixed_effects_reml: false,
                sphericity_correction: sphericity,
                multiplicity: MultiplicitySpec {
                    method: mult_method,
                    control_column: if mult_method == MultiplicityMethod::DunnRankSum { anova.multiplicity.control_column } else { None },
                    selected_pairs: None,
                    ..anova.multiplicity.clone()
                },
                ..anova.clone()
            };
            let mut spec = base.clone();
            spec.kind = AnalysisKind::OneWayAnova(alt_anova);
            Some(RankCounterpart { id, label, estimand_label, spec })
        }
        _ => None,
    }
}

struct NonlinearVariant {
    id: &'static str,
    label: &'static str,
    estimand_note: &'static str,
    spec: AnalysisSpec,
}

fn is_unweighted_ols(nl: &NonlinearFitSpec) -> bool {
    nl.method == FitMethod::LeastSquares && nl.weighting == WeightingScheme::None && nl.outlier_handling == OutlierHandling::None
}

fn is_predicted_y_irls_inv_y2(nl: &NonlinearFitSpec) -> bool {
    nl.method == FitMethod::LeastSquares
        && nl.weighting == WeightingScheme::RelativeSquare
        && nl.weighting_source == WeightingSource::PredictedY
        && nl.outlier_handling == OutlierHandling::None
}

fn is_robust_cauchy(nl: &NonlinearFitSpec) -> bool {
    nl.method == FitMethod::RobustCauchy
}

fn build_clean_nonlinear_variant(
    base: &AnalysisSpec,
    nl: &NonlinearFitSpec,
    method: FitMethod,
    weighting: WeightingScheme,
    source: WeightingSource,
) -> AnalysisSpec {
    let mut alt = nl.clone();
    alt.method = method;
    alt.weighting = weighting;
    alt.weighting_source = source;
    alt.outlier_handling = OutlierHandling::None;
    alt.comparison = None;
    alt.comparison_question = None;
    alt.comparison_method = None;
    alt.confidence_bands = false;
    alt.prediction_bands = false;
    alt.emit_residuals_tab = false;
    alt.emit_covariance_tab = false;
    alt.emit_cleaned_data_tab = false;
    alt.interpolate_unknowns = false;
    alt.normality_of_residuals = false;
    alt.homoscedasticity_test = false;
    alt.create_summary_graph = false;
    let mut spec = base.clone();
    spec.kind = AnalysisKind::NonlinearRegression(Box::new(alt));
    spec
}

fn nonlinear_sensitivity_variants(base: &AnalysisSpec, nl: &NonlinearFitSpec) -> Vec<NonlinearVariant> {
    let mut variants = Vec::new();
    if !is_unweighted_ols(nl) {
        variants.push(NonlinearVariant {
            id: "fit_unweighted_ols",
            label: "Unweighted OLS (homoscedastic)",
            estimand_note: "Same model parameters estimated under constant-variance (unweighted) least squares.",
            spec: build_clean_nonlinear_variant(base, nl, FitMethod::LeastSquares, WeightingScheme::None, WeightingSource::ObservedY),
        });
    }
    if !is_predicted_y_irls_inv_y2(nl) {
        variants.push(NonlinearVariant {
            id: "fit_irls_1_over_y2",
            label: "1/Y^2 IRLS (Predicted-Y weighting)",
            estimand_note: "Same model parameters estimated under proportional-error (1/Y^2 Predicted-Y IRLS) weighting; Gaussian AICc is withheld.",
            spec: build_clean_nonlinear_variant(base, nl, FitMethod::LeastSquares, WeightingScheme::RelativeSquare, WeightingSource::PredictedY),
        });
    }
    if !is_robust_cauchy(nl) {
        variants.push(NonlinearVariant {
            id: "fit_robust_cauchy",
            label: "Robust fit (Cauchy loss)",
            estimand_note: "Same model parameters estimated under outlier-resistant Lorentzian/Cauchy loss without deleting points; asymptotic CIs and AICc are omitted.",
            spec: build_clean_nonlinear_variant(base, nl, FitMethod::RobustCauchy, WeightingScheme::None, WeightingSource::ObservedY),
        });
    }
    variants
}

fn resolve_equation_display_name(equation_id: &str) -> String {
    if let Some(model) = get_builtin_model(equation_id) {
        return model.name().to_owned();
    }
    equation_id.replace('_', " ")
}

fn describe_method_label(kind: &AnalysisKind) -> String {
    match kind {
        AnalysisKind::TwoGroupComparison(tg) => match tg.method {
            TwoGroupMethod::WelchT => String::from("Welch's t test"),
            TwoGroupMethod::UnpairedT => String::from("Unpaired Student's t test"),
            TwoGroupMethod::PairedT => String::from("Paired t test"),
            TwoGroupMethod::RatioPairedT => String::from("Ratio paired t test"),
            TwoGroupMethod::LognormalUnpairedT => String::from("Lognormal unpaired t test"),
            TwoGroupMethod::LognormalWelchT => String::from("Lognormal Welch's t test"),
            TwoGroupMethod::MannWhitneyU => String::from("Mann\u{2013}Whitney U test"),
            TwoGroupMethod::BrunnerMunzel => String::from("Brunner\u{2013}Munzel test"),
            TwoGroupMethod::WilcoxonSignedRank => String::from("Wilcoxon signed-rank test"),
            TwoGroupMethod::PairedSignTest => String::from("Paired sign test"),
            TwoGroupMethod::KolmogorovSmirnov => String::from("Kolmogorov\u{2013}Smirnov test"),
            TwoGroupMethod::OneSampleT { .. } => String::from("One-sample t test"),
            TwoGroupMethod::OneSampleRatioT { .. } => String::from("One-sample ratio t test"),
            TwoGroupMethod::OneSampleWilcoxon { .. } => String::from("One-sample Wilcoxon test"),
            TwoGroupMethod::YuenT => String::from("Yuen trimmed-mean t test"),
            TwoGroupMethod::PairedYuenT => String::from("Paired Yuen trimmed-mean test"),
            TwoGroupMethod::ShiftFunction => String::from("Shift function"),
        },
        AnalysisKind::OneWayAnova(spec) => match spec.method {
            OneWayMethod::WelchAnova => String::from("Welch's one-way ANOVA"),
            OneWayMethod::OrdinaryAnova => String::from("Ordinary one-way ANOVA"),
            OneWayMethod::BrownForsytheAndWelch => String::from("Brown\u{2013}Forsythe & Welch ANOVA"),
            OneWayMethod::RepeatedMeasures { .. } => String::from("Repeated-measures one-way ANOVA"),
            OneWayMethod::KruskalWallis => String::from("Kruskal\u{2013}Wallis test"),
            OneWayMethod::Friedman => String::from("Friedman test"),
            OneWayMethod::LognormalOrdinary => String::from("Lognormal ordinary one-way ANOVA"),
            OneWayMethod::LognormalWelch => String::from("Lognormal Welch's ANOVA"),
            OneWayMethod::LognormalWelchBf => String::from("Lognormal Brown\u{2013}Forsythe & Welch ANOVA"),
            OneWayMethod::LognormalRepeatedMeasures { .. } => String::from("Lognormal repeated-measures ANOVA"),
            OneWayMethod::TrimmedMeansAnova => String::from("Trimmed-means one-way ANOVA"),
        },
        AnalysisKind::NonlinearRegression(nl) => {
            let err_model = match nl.method {
                FitMethod::RobustCauchy => "Robust Cauchy",
                FitMethod::PoissonDeviance => "Poisson deviance",
                FitMethod::RoutOutlierElimination { .. } => "ROUT + Least squares",
                FitMethod::LeastSquares => match (nl.weighting, nl.weighting_source) {
                    (WeightingScheme::None, _) => "Unweighted OLS",
                    (WeightingScheme::RelativeSquare, WeightingSource::PredictedY) => "1/Y^2 IRLS (Predicted Y)",
                    (WeightingScheme::RelativeSquare, WeightingSource::ObservedY) => "1/Y^2 (Observed Y)",
                    (WeightingScheme::Relative, WeightingSource::PredictedY) => "1/|Y| IRLS (Predicted Y)",
                    (WeightingScheme::Relative, WeightingSource::ObservedY) => "1/|Y| (Observed Y)",
                    (WeightingScheme::GeneralPowerY(_), WeightingSource::PredictedY) => "1/|Y|^k IRLS (Predicted Y)",
                    (WeightingScheme::GeneralPowerY(_), WeightingSource::ObservedY) => "1/|Y|^k (Observed Y)",
                    (WeightingScheme::InverseX, _) => "1/|X| weighted",
                    (WeightingScheme::InverseX2, _) => "1/X^2 weighted",
                    (WeightingScheme::ObservedSd, _) => "1/SD^2 weighted",
                },
            };
            format!("Nonlinear fit: {} ({err_model})", resolve_equation_display_name(&nl.equation_id))
        }
        other => other.derive_auto_title(),
    }
}

fn describe_estimand_label(kind: &AnalysisKind) -> String {
    match kind {
        AnalysisKind::TwoGroupComparison(tg) => match tg.method {
            TwoGroupMethod::WelchT | TwoGroupMethod::UnpairedT => String::from("mean difference (A - B)"),
            TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT => String::from("geometric mean ratio (A / B)"),
            TwoGroupMethod::PairedT => String::from("mean of paired differences (A - B)"),
            TwoGroupMethod::RatioPairedT => String::from("geometric mean of paired ratios (A / B)"),
            TwoGroupMethod::YuenT => String::from("trimmed mean difference (A - B)"),
            TwoGroupMethod::PairedYuenT => String::from("paired trimmed mean contrast"),
            TwoGroupMethod::MannWhitneyU => String::from("rank-based shift (Hodges\u{2013}Lehmann) / stochastic dominance (Mann\u{2013}Whitney U)"),
            TwoGroupMethod::BrunnerMunzel => String::from("stochastic relative effect P(A < B) + 0.5 P(A = B)"),
            TwoGroupMethod::WilcoxonSignedRank => String::from("pseudomedian of paired differences (Wilcoxon signed-rank)"),
            TwoGroupMethod::PairedSignTest => String::from("sign probability of paired differences"),
            TwoGroupMethod::KolmogorovSmirnov => String::from("supremum EDF distance D"),
            TwoGroupMethod::OneSampleT { .. } => String::from("mean discrepancy vs. hypothetical value"),
            TwoGroupMethod::OneSampleRatioT { .. } => String::from("geometric mean ratio vs. hypothetical value"),
            TwoGroupMethod::OneSampleWilcoxon { .. } => String::from("pseudomedian vs. hypothetical value"),
            TwoGroupMethod::ShiftFunction => String::from("decile quantile shifts (0.1 to 0.9)"),
        },
        AnalysisKind::OneWayAnova(spec) => match spec.method {
            OneWayMethod::WelchAnova | OneWayMethod::OrdinaryAnova | OneWayMethod::BrownForsytheAndWelch => {
                String::from("group mean differences across conditions")
            }
            OneWayMethod::LognormalOrdinary | OneWayMethod::LognormalWelch | OneWayMethod::LognormalWelchBf => {
                String::from("geometric mean ratios across conditions")
            }
            OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } => {
                String::from("within-subject mean differences across conditions")
            }
            OneWayMethod::KruskalWallis => String::from("stochastic dominance / mean-rank differences across groups"),
            OneWayMethod::Friedman => String::from("within-block rank-sum differences across conditions"),
            OneWayMethod::TrimmedMeansAnova => String::from("trimmed-mean differences across conditions"),
        },
        AnalysisKind::NonlinearRegression(nl) => format!("model parameters ({})", resolve_equation_display_name(&nl.equation_id)),
        AnalysisKind::LinearRegression(_) => String::from("linear regression slope and intercept"),
        other => other.derive_auto_title(),
    }
}

/// Classified category for a sensitivity branch failure, shared across plain-text clipboard
/// summaries and localized UI modals so neither exposes internal error codes or raw parameter
/// names (`I6.8`, `I7.3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensitivityFailureKind {
    PositiveValuesRequired,
    ZeroVariance,
    Other,
}

/// Classify a low-level engine/stats failure message into a canonical scientist-facing category.
#[must_use]
pub fn classify_sensitivity_failure_reason(raw_reason: &str) -> SensitivityFailureKind {
    let lower = raw_reason.to_ascii_lowercase();
    if lower.contains("lognormal") || lower.contains("strictly positive") || (lower.contains("positive") && lower.contains("<= 0")) {
        return SensitivityFailureKind::PositiveValuesRequired;
    }
    if lower.contains("variance is zero") || lower.contains("zero variance") {
        return SensitivityFailureKind::ZeroVariance;
    }
    SensitivityFailureKind::Other
}

/// Rewrite a low-level engine/stats failure message into plain scientist-facing English prose
/// without exposing internal parameter names, snake_case codes, or markdown backticks (`I6.8`, `I7.3`).
#[must_use]
pub fn humanize_sensitivity_failure_reason(raw_reason: &str) -> String {
    match classify_sensitivity_failure_reason(raw_reason) {
        SensitivityFailureKind::PositiveValuesRequired => {
            String::from("Requires strictly positive observations (> 0); an included value is zero or negative.")
        }
        SensitivityFailureKind::ZeroVariance => {
            String::from("Observations in at least one group have zero variance, so this test cannot be computed.")
        }
        SensitivityFailureKind::Other => {
            let cleaned = raw_reason.replace('`', "");
            let trimmed = cleaned.trim();
            if let Some(rest) = trimmed.strip_prefix("invalid parameter ") { format!("Invalid input value: {rest}.") } else { trimmed.to_owned() }
        }
    }
}

/// Format a [`SensitivityComparisonReport`] as a concise plain-text summary suitable for clipboard copy.
#[must_use]
pub fn format_sensitivity_report_plain_text(report: &SensitivityComparisonReport) -> String {
    let pct = format_exact_float(report.confidence_percent);
    let mut out = String::new();
    let _ = writeln!(out, "Sensitivity Comparison: {} (Source: {})", report.result_title, report.source_title);
    let _ = writeln!(out, "Baseline: {} | Target estimand: {}", report.baseline.method_label, report.baseline.estimand_label);
    append_headline_lines(&mut out, "  ", &report.baseline.status, report.baseline.headline.as_ref(), &pct);
    for branch in &report.branches {
        let est_tag = if branch.same_estimand { "Same estimand" } else { "Different estimand" };
        let _ = writeln!(out, "\nBranch: {} [{est_tag}]", branch.label);
        let _ = writeln!(out, "  Method: {} | Estimand: {}", branch.method_label, branch.estimand_label);
        append_headline_lines(&mut out, "  ", &branch.status, branch.headline.as_ref(), &pct);
    }
    if !report.notes.is_empty() {
        let _ = writeln!(out);
        for note in &report.notes {
            let _ = writeln!(out, "Note: {note}");
        }
    }
    out
}

fn append_headline_lines(out: &mut String, indent: &str, status: &SensitivityBranchStatus, headline: Option<&SensitivityHeadlineSummary>, pct: &str) {
    match status {
        SensitivityBranchStatus::Failed { reason, .. } => {
            let _ = writeln!(out, "{indent}Status: Failed \u{2014} {}", humanize_sensitivity_failure_reason(reason));
        }
        SensitivityBranchStatus::Ok => {
            let Some(hl) = headline else {
                let _ = writeln!(out, "{indent}Status: No summary metrics extracted");
                return;
            };
            if let Some(est) = hl.primary_estimate {
                let lbl = hl.primary_estimate_label.as_deref().unwrap_or("Estimate");
                let ci = hl.primary_ci.map(Into::into);
                let _ = writeln!(out, "{indent}{lbl}: {}", format_estimate_with_ci(est, ci, pct));
            }
            if let Some(p_fmt) = &hl.p_value_formatted {
                let _ = writeln!(out, "{indent}P value: {p_fmt}");
            } else if let Some(p) = hl.p_value {
                let _ = writeln!(out, "{indent}P value: {:.4}", p);
            }
            if let (Some(lbl), Some(val)) = (&hl.effect_size_label, hl.effect_size) {
                let _ = writeln!(out, "{indent}{lbl}: {}", format_exact_float(val));
            }
            if !hl.fit_parameters.is_empty() {
                for p in &hl.fit_parameters {
                    match p.estimate {
                        Some(est) => {
                            let ci_text = match p.ci {
                                Some(ci) => format!(" ({pct}% CI {} to {})", format_ci_bound(ci.lower.into()), format_ci_bound(ci.upper.into())),
                                None => p.status_note.as_deref().map_or_else(String::new, |n| format!(" ({n})")),
                            };
                            let _ = writeln!(out, "{indent}Param {}: {}{ci_text}", p.name, format_exact_float(est));
                        }
                        None => {
                            let note = p.status_note.as_deref().unwrap_or("unavailable");
                            let _ = writeln!(out, "{indent}Param {}: {note}", p.name);
                        }
                    }
                }
            }
            if let Some(aicc) = hl.aicc {
                let _ = writeln!(out, "{indent}AICc: {}", format_exact_float(aicc));
            } else if let Some(note) = &hl.aicc_note {
                let _ = writeln!(out, "{indent}AICc: {note}");
            }
        }
    }
}
