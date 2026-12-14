//! Nested-model comparison by extra-sum-of-squares *F* test, AICc, and likelihood ratio.
//!
//! References:
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Carroll, R. J. & Ruppert, D. (1988). *Transformation and Weighting in Regression*. Chapman & Hall.

use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    FitFlagRules, FitMethod, ModelComparisonMethod, ModelComparisonQuestion, ModelComparisonSpec, OutlierHandling, ParameterRule, ParameterScope,
    ReplicateFitMode, WeightingScheme,
};

use crate::diagnostics::{compare_models_aicc, compare_models_f_test, compare_models_lrt, compare_models_lrt_deviance, compute_information_criteria};
use crate::error::{FitError, FitStatus};
use crate::library::{NestingRelation, ParametricModel, builtin_nesting_relation, get_builtin_model};
use crate::solver::fit::{fit_nonlinear, fit_nonlinear_cancellable, preprocess_datasets};
use crate::solver::identifiability::is_fit_well_defined;
use crate::solver::inference::{compare_poisson_aicc, information_criteria_from_poisson_ll};
use crate::solver::layout::check_fit_abort;
use crate::solver::results::{InferenceAvailability, ModelComparisonOutcome, ModelComparisonResult, NonlinearFitResult, SolverConfig};
use crate::types::{
    DataPoint, DatasetSeries, EquationCategory, HookContext, collapse_datasets_to_row_means, collapse_datasets_to_row_means_preserving_n,
    filter_datasets_by_range,
};

pub(in crate::solver) fn comparison_test_label(spec: &ModelComparisonSpec) -> &'static str {
    match spec {
        ModelComparisonSpec::ExtraSumOfSquaresF { .. } => "Extra sum-of-squares F test",
        ModelComparisonSpec::Aicc { .. } => "AICc",
        ModelComparisonSpec::LikelihoodRatioTest { .. } => "Likelihood Ratio Test",
    }
}

/// Resolve the `(simpler_null_fit, complex_alt_fit, swapped)` role assignment for nested
/// model comparisons (`ExtraSumOfSquaresF` / `LikelihoodRatioTest`), where the model with more
/// residual degrees of freedom serves as the simpler null hypothesis.
#[must_use]
pub fn ordered_nested_roles<'a>(
    primary: &'a NonlinearFitResult,
    alt: &'a NonlinearFitResult,
) -> (&'a NonlinearFitResult, &'a NonlinearFitResult, bool) {
    if primary.df >= alt.df { (primary, alt, false) } else { (alt, primary, true) }
}

fn non_nested_reason(method: ModelComparisonMethod, primary_id: &str, alt_id: &str) -> String {
    format!(
        "NotNested: {} requires mathematically nested models, but `{primary_id}` and `{alt_id}` do not have a verified nesting relationship; use AICc to compare non-nested equations",
        method_label(method)
    )
}

fn non_nested_fit_error(method: ModelComparisonMethod, primary_id: &str, alt_id: &str) -> FitError {
    FitError::InvalidParameter { name: "comparison", reason: non_nested_reason(method, primary_id, alt_id) }
}

fn non_nested_outcome(method: ModelComparisonMethod, primary_id: &str, alt_id: &str) -> ModelComparisonOutcome {
    ModelComparisonOutcome::NotNested {
        requested_test: method_label(method).to_owned(),
        primary_equation_id: primary_id.to_owned(),
        alternative_equation_id: alt_id.to_owned(),
        reason: non_nested_reason(method, primary_id, alt_id),
    }
}

fn uses_predicted_y_irls_withholding(config: &SolverConfig, fit: &NonlinearFitResult) -> bool {
    config.withholds_likelihood_criteria_in_predicted_y_irls() || fit.is_predicted_y_irls_withheld()
}

fn predicted_y_irls_withheld_reason(method: ModelComparisonMethod) -> String {
    format!(
        "NotApplicableInPredictedYIrls: {} is withheld under fixed-weight Predicted-Y IRLS weighting (Carroll & Ruppert 1988) because fixed-weight IRLS does not maximize the prediction-dependent Gaussian log-likelihood and uses model-dependent weights; switch to Observed-Y weighting or unweighted least squares for F, AICc, or LRT model comparisons",
        method_label(method)
    )
}

fn predicted_y_irls_fit_error(method: ModelComparisonMethod) -> FitError {
    FitError::InvalidParameter { name: "comparison", reason: predicted_y_irls_withheld_reason(method) }
}

fn predicted_y_irls_outcome(method: ModelComparisonMethod) -> ModelComparisonOutcome {
    ModelComparisonOutcome::NotApplicableInPredictedYIrls {
        requested_test: method_label(method).to_owned(),
        reason: predicted_y_irls_withheld_reason(method),
    }
}

fn resolve_nested_roles_for_relation<'a>(
    fit_a: &'a NonlinearFitResult,
    fit_b: &'a NonlinearFitResult,
    relation: NestingRelation,
) -> Result<(&'a NonlinearFitResult, &'a NonlinearFitResult), FitError> {
    match relation {
        NestingRelation::SameEquation => {
            let (null_fit, complex_fit, _) = ordered_nested_roles(fit_a, fit_b);
            Ok((null_fit, complex_fit))
        }
        NestingRelation::FirstNestedInSecond => {
            if fit_a.df <= fit_b.df {
                return Err(FitError::InvalidParameter {
                    name: "comparison",
                    reason: format!(
                        "Nested model comparison requires the simpler model (`{}`, df = {}) to have strictly more residual degrees of freedom than the more complex model (`{}`, df = {})",
                        fit_a.equation_id, fit_a.df, fit_b.equation_id, fit_b.df
                    ),
                });
            }
            Ok((fit_a, fit_b))
        }
        NestingRelation::SecondNestedInFirst => {
            if fit_b.df <= fit_a.df {
                return Err(FitError::InvalidParameter {
                    name: "comparison",
                    reason: format!(
                        "Nested model comparison requires the simpler model (`{}`, df = {}) to have strictly more residual degrees of freedom than the more complex model (`{}`, df = {})",
                        fit_b.equation_id, fit_b.df, fit_a.equation_id, fit_a.df
                    ),
                });
            }
            Ok((fit_b, fit_a))
        }
    }
}

/// Filter `config.parameter_rules` down to parameter names defined on `alt_model`,
/// preserving strict `#114` validation in [`ParameterLayout::build`](crate::solver::layout::ParameterLayout::build) while allowing
/// model comparisons across models with different parameter sets (e.g. 4PL vs 3PL).
fn filter_config_rules_for_alt_model(config: &SolverConfig, alt_model: &dyn ParametricModel) -> SolverConfig {
    let alt_params = alt_model.param_names();
    let mut alt_config = config.clone();
    alt_config.parameter_rules.retain(|rule| alt_params.iter().any(|p| p.eq_ignore_ascii_case(&rule.name)));
    alt_config
}

/// Compare primary fitted model against an alternative nested/non-nested model via Extra-SS *F*,
/// $\text{AIC}_c$, or Likelihood Ratio Test (`ModelComparisonSpec`).
///
/// Extra-sum-of-squares *F* (Seber & Wild 1989; Motulsky & Christopoulos 2004), AICc
/// (Hurvich & Tsai 1989; Burnham & Anderson 2002), and the Gaussian or deviance likelihood
/// ratio test (Wilks 1938). Full references are in [`crate::diagnostics`]. The *F* and LRT
/// paths order the two fits by residual degrees of freedom (`ordered_nested_roles`) and assume
/// they are nested on identical observations (`primary.n_obs == alt.n_obs`, identical ROUT
/// excluded-point sets).
///
/// Note: for least-squares fits, all three statistics are computed from `weighted_ss`.
/// Under `FitMethod::PoissonDeviance`, `weighted_ss` is the Poisson deviance (used for
/// deviance LRT), `Aicc` uses exact Poisson log-likelihood with `K = k_free` (dispersion = 1),
/// and `ExtraSumOfSquaresF` is rejected because OLS extra-SS *F* is invalid for Poisson errors.
/// Mixed error models (`PoissonDeviance` vs Gaussian/OLS/WLS) and mismatched observation/outlier
/// subsets (for example two ROUT fits that excluded different points) are likewise rejected. If
/// **either** the primary or alternative model uses `FitMethod::RobustCauchy`, returns
/// `FitError::InvalidParameter` carrying `NotApplicableInRobustMode` (use
/// [`compare_models_checked`] when a typed [`ModelComparisonResult`] is desired).
pub fn compare_models(
    primary: &NonlinearFitResult,
    alt_model: &dyn ParametricModel,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
    spec: &ModelComparisonSpec,
) -> Result<(NonlinearFitResult, ModelComparisonOutcome), FitError> {
    if !matches!(primary.status, FitStatus::Converged | FitStatus::Ambiguous) {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: format!("Cannot compare models when the primary fit did not converge ({:?})", primary.status),
        });
    }
    if primary.is_robust_cauchy() || config.method == FitMethod::RobustCauchy {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: "NotApplicableInRobustMode: F, AICc, and LRT model comparisons are not applicable under Robust (Cauchy) regression".to_owned(),
        });
    }
    let primary_is_poisson = primary.fit_method == FitMethod::PoissonDeviance;
    let config_is_poisson = config.method == FitMethod::PoissonDeviance;
    if primary_is_poisson != config_is_poisson {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: "Cannot compare models fitted under different error models (PoissonDeviance vs Gaussian/least-squares)".to_owned(),
        });
    }
    if config_is_poisson && matches!(spec, ModelComparisonSpec::ExtraSumOfSquaresF { .. }) {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: "Extra sum-of-squares F test is undefined for PoissonDeviance fits; use LikelihoodRatioTest or Aicc instead".to_owned(),
        });
    }
    let method = spec_to_method(spec);
    if uses_predicted_y_irls_withholding(config, primary) {
        return Err(predicted_y_irls_fit_error(method));
    }
    let nesting = if method == ModelComparisonMethod::Aicc {
        None
    } else {
        let Some(rel) = builtin_nesting_relation(&primary.equation_id, alt_model.id()) else {
            return Err(non_nested_fit_error(method, &primary.equation_id, alt_model.id()));
        };
        Some(rel)
    };
    let alt_config = filter_config_rules_for_alt_model(config, alt_model);
    let alt = fit_nonlinear(alt_model, datasets, hooks, &alt_config)?;
    if !matches!(alt.status, FitStatus::Converged | FitStatus::Ambiguous) {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: format!("Cannot compare models when the alternative fit did not converge ({:?})", alt.status),
        });
    }
    if alt.is_robust_cauchy() {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: "NotApplicableInRobustMode: F, AICc, and LRT model comparisons are not applicable under Robust (Cauchy) regression".to_owned(),
        });
    }
    if primary.fit_method != alt.fit_method {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: format!("Cannot compare models fitted under different methods ({:?} vs {:?})", primary.fit_method, alt.fit_method),
        });
    }
    if primary.n_obs != alt.n_obs || primary.n_outliers_excluded != alt.n_outliers_excluded {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: format!(
                "Cannot compare models fitted to different observation counts ({} vs {}) or excluded outlier counts ({} vs {})",
                primary.n_obs, alt.n_obs, primary.n_outliers_excluded, alt.n_outliers_excluded
            ),
        });
    }
    if (primary.n_outliers_excluded > 0 || alt.n_outliers_excluded > 0)
        && let (Some(rout_a), Some(rout_b)) = (&primary.rout, &alt.rout)
    {
        let mut idx_a = rout_a.outlier_indices.clone();
        let mut idx_b = rout_b.outlier_indices.clone();
        idx_a.sort_unstable();
        idx_b.sort_unstable();
        if idx_a != idx_b {
            return Err(FitError::InvalidParameter {
                name: "comparison",
                reason: String::from("Cannot compare ROUT models that excluded different outlier points"),
            });
        }
    }
    let outcome = compare_validated_pair(primary, &alt, config, method, nesting)?;
    Ok((alt, outcome))
}

fn spec_to_method(spec: &ModelComparisonSpec) -> ModelComparisonMethod {
    match spec {
        ModelComparisonSpec::ExtraSumOfSquaresF { .. } => ModelComparisonMethod::ExtraSumOfSquaresF,
        ModelComparisonSpec::Aicc { .. } => ModelComparisonMethod::Aicc,
        ModelComparisonSpec::LikelihoodRatioTest { .. } => ModelComparisonMethod::LikelihoodRatioTest,
    }
}

fn compare_validated_pair(
    fit_a: &NonlinearFitResult,
    fit_b: &NonlinearFitResult,
    config: &SolverConfig,
    method: ModelComparisonMethod,
    nesting: Option<NestingRelation>,
) -> Result<ModelComparisonOutcome, FitError> {
    if config.withholds_likelihood_criteria_in_predicted_y_irls() || fit_a.is_predicted_y_irls_withheld() || fit_b.is_predicted_y_irls_withheld() {
        return Err(predicted_y_irls_fit_error(method));
    }
    match method {
        ModelComparisonMethod::ExtraSumOfSquaresF => {
            let Some(rel) = nesting else {
                return Err(non_nested_fit_error(method, &fit_a.equation_id, &fit_b.equation_id));
            };
            let (null_fit, complex_fit) = resolve_nested_roles_for_relation(fit_a, fit_b, rel)?;
            ensure_nested_ss_order(null_fit, complex_fit)?;
            Ok(ModelComparisonOutcome::ExtraSumOfSquaresF(compare_models_f_test(
                null_fit.weighted_ss,
                null_fit.df,
                complex_fit.weighted_ss,
                complex_fit.df,
                config.confidence.alpha(),
            )?))
        }
        ModelComparisonMethod::Aicc => {
            if config.method == FitMethod::PoissonDeviance {
                let aicc_a = fit_a.aic_c.ok_or_else(|| FitError::InsufficientData { required: fit_a.k_free + 2, actual: fit_a.n_obs })?;
                let aicc_b = fit_b.aic_c.ok_or_else(|| FitError::InsufficientData { required: fit_b.k_free + 2, actual: fit_b.n_obs })?;
                Ok(ModelComparisonOutcome::Aicc(compare_poisson_aicc(aicc_a, aicc_b)?))
            } else {
                Ok(ModelComparisonOutcome::Aicc(compare_models_aicc(fit_a.weighted_ss, fit_a.k_free, fit_b.weighted_ss, fit_b.k_free, fit_a.n_obs)?))
            }
        }
        ModelComparisonMethod::LikelihoodRatioTest => {
            let Some(rel) = nesting else {
                return Err(non_nested_fit_error(method, &fit_a.equation_id, &fit_b.equation_id));
            };
            let (null_fit, complex_fit) = resolve_nested_roles_for_relation(fit_a, fit_b, rel)?;
            ensure_nested_ss_order(null_fit, complex_fit)?;
            let res = if config.method == FitMethod::PoissonDeviance {
                compare_models_lrt_deviance(null_fit.weighted_ss, null_fit.df, complex_fit.weighted_ss, complex_fit.df, config.confidence.alpha())?
            } else {
                compare_models_lrt(
                    null_fit.weighted_ss,
                    null_fit.df,
                    complex_fit.weighted_ss,
                    complex_fit.df,
                    fit_a.n_obs,
                    config.confidence.alpha(),
                )?
            };
            Ok(ModelComparisonOutcome::LikelihoodRatioTest(res))
        }
    }
}

fn ensure_nested_ss_order(null_fit: &NonlinearFitResult, complex_fit: &NonlinearFitResult) -> Result<(), FitError> {
    if complex_fit.df < null_fit.df && complex_fit.weighted_ss > null_fit.weighted_ss + 1e-6 * null_fit.weighted_ss.abs().max(1.0) {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: format!(
                "Nested model comparison failed: complex model (df = {}, objective = {:.6}) fits worse than simpler model (df = {}, objective = {:.6})",
                complex_fit.df, complex_fit.weighted_ss, null_fit.df, null_fit.weighted_ss
            ),
        });
    }
    Ok(())
}

/// Compare two models and return a typed [`ModelComparisonResult`] that cleanly carries
/// [`InferenceAvailability::NotApplicableInRobustMode`] whenever either model uses
/// [`FitMethod::RobustCauchy`], [`ModelComparisonOutcome::NotApplicableInPredictedYIrls`] whenever
/// fixed-weight `WeightingSource::PredictedY` IRLS is active (`R30.11`), and
/// [`ModelComparisonOutcome::NotNested`] whenever `ExtraSumOfSquaresF` or `LikelihoodRatioTest` is
/// requested for equations without a verified nesting relationship (`R30.10`).
pub fn compare_models_checked(
    primary: &NonlinearFitResult,
    alt_model: &dyn ParametricModel,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
    spec: &ModelComparisonSpec,
) -> Result<ModelComparisonResult, FitError> {
    if primary.is_robust_cauchy() || config.method == FitMethod::RobustCauchy {
        let alt_config = filter_config_rules_for_alt_model(config, alt_model);
        let alternative_fit = fit_nonlinear(alt_model, datasets, hooks, &alt_config)?;
        return Ok(ModelComparisonResult {
            inference_availability: InferenceAvailability::NotApplicableInRobustMode,
            outcome: ModelComparisonOutcome::NotApplicableInRobustMode {
                requested_test: comparison_test_label(spec).to_owned(),
                reason: "NotApplicableInRobustMode: F, AICc, and LRT model comparisons are not applicable when either model uses Robust (Cauchy) regression".to_owned(),
            },
            alternative_fit,
        });
    }
    if !matches!(primary.status, FitStatus::Converged | FitStatus::Ambiguous) {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: format!("Cannot compare models when the primary fit did not converge ({:?})", primary.status),
        });
    }
    let primary_is_poisson = primary.fit_method == FitMethod::PoissonDeviance;
    let config_is_poisson = config.method == FitMethod::PoissonDeviance;
    if primary_is_poisson != config_is_poisson {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: "Cannot compare models fitted under different error models (PoissonDeviance vs Gaussian/least-squares)".to_owned(),
        });
    }
    if config_is_poisson && matches!(spec, ModelComparisonSpec::ExtraSumOfSquaresF { .. }) {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: "Extra sum-of-squares F test is undefined for PoissonDeviance fits; use LikelihoodRatioTest or Aicc instead".to_owned(),
        });
    }
    let method = spec_to_method(spec);
    if uses_predicted_y_irls_withholding(config, primary) {
        let alt_config = filter_config_rules_for_alt_model(config, alt_model);
        let alternative_fit = fit_nonlinear(alt_model, datasets, hooks, &alt_config)?;
        let outcome = predicted_y_irls_outcome(method);
        return Ok(ModelComparisonResult { inference_availability: outcome.inference_availability(), outcome, alternative_fit });
    }
    if method != ModelComparisonMethod::Aicc && builtin_nesting_relation(&primary.equation_id, alt_model.id()).is_none() {
        let alt_config = filter_config_rules_for_alt_model(config, alt_model);
        let alternative_fit = fit_nonlinear(alt_model, datasets, hooks, &alt_config)?;
        let outcome = non_nested_outcome(method, &primary.equation_id, alt_model.id());
        return Ok(ModelComparisonResult { inference_availability: outcome.inference_availability(), outcome, alternative_fit });
    }
    let (alternative_fit, outcome) = compare_models(primary, alt_model, datasets, hooks, config, spec)?;
    Ok(ModelComparisonResult { inference_availability: outcome.inference_availability(), outcome, alternative_fit })
}

/// Request payload for [`compare_models_synchronized`], supporting union-of-outliers (`O_1 U O_2`)
/// synchronization when comparing two models under ROUT elimination (Motulsky & Brown 2006).
pub struct SynchronizedComparisonRequest<'a> {
    /// Primary parametric model.
    pub primary_model: &'a dyn ParametricModel,
    /// Converged fit of `primary_model`.
    pub primary_fit: &'a NonlinearFitResult,
    /// Alternative competing parametric model.
    pub alt_model: &'a dyn ParametricModel,
    /// Input datasets passed to the primary fit.
    pub datasets: &'a [DatasetSeries],
    /// Hook resolution context.
    pub hooks: &'a HookContext<'a>,
    /// Solver configuration shared by both models.
    pub config: &'a SolverConfig,
    /// Model comparison criterion (`ExtraSumOfSquaresF`, `Aicc`, or `LikelihoodRatioTest`).
    pub spec: &'a ModelComparisonSpec,
}

fn remove_union_outliers(datasets: &[DatasetSeries], config: &SolverConfig, union: &BTreeSet<usize>) -> Result<Vec<DatasetSeries>, FitError> {
    let mut cleaned = datasets.to_vec();
    if config.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        if config.method == FitMethod::PoissonDeviance {
            collapse_datasets_to_row_means_preserving_n(&mut cleaned);
        } else {
            collapse_datasets_to_row_means(&mut cleaned);
        }
    }
    if config.x_range_filter.is_some() || config.y_range_filter.is_some() {
        filter_datasets_by_range(&mut cleaned, config.x_range_filter, config.y_range_filter);
    }
    let mut global_idx = 0_usize;
    for ds in &mut cleaned {
        let mut kept = Vec::with_capacity(ds.points.len());
        for pt in ds.points.drain(..) {
            if !union.contains(&global_idx) {
                kept.push(pt);
            }
            global_idx += 1;
        }
        ds.points = kept;
    }
    cleaned.retain(|ds| !ds.points.is_empty());
    if cleaned.is_empty() {
        return Err(FitError::EmptyInput);
    }
    Ok(cleaned)
}

fn refit_config_without_rout(config: &SolverConfig) -> SolverConfig {
    let mut refit_cfg = config.clone();
    refit_cfg.method = FitMethod::LeastSquares;
    refit_cfg.outlier_handling = OutlierHandling::None;
    refit_cfg.replicate_fit_mode = ReplicateFitMode::IndividualReplicates;
    refit_cfg.x_range_filter = None;
    refit_cfg.y_range_filter = None;
    refit_cfg
}

/// Compare two models with automatic union-of-outliers (`O_1 U O_2`) synchronization under ROUT
/// elimination (Motulsky & Brown 2006): when `M_1` and `M_2` flag different outlier sets `O_1 != O_2`,
/// removes `O_1 U O_2` from the active observations and refits both `M_1` and `M_2` on the identical
/// retained set `I \ (O_1 U O_2)` before computing Extra-SS *F*, `AICc`, or LRT.
///
/// Returns `(effective_primary_fit, comparison_result)`.
pub fn compare_models_synchronized(req: &SynchronizedComparisonRequest<'_>) -> Result<(NonlinearFitResult, ModelComparisonResult), FitError> {
    let SynchronizedComparisonRequest { primary_model, primary_fit, alt_model, datasets, hooks, config, spec } = *req;
    let method = spec_to_method(spec);
    let nesting = if method == ModelComparisonMethod::Aicc { None } else { builtin_nesting_relation(&primary_fit.equation_id, alt_model.id()) };
    if config.effective_outlier_handling() != OutlierHandling::Eliminate
        || primary_fit.is_robust_cauchy()
        || config.method == FitMethod::RobustCauchy
        || uses_predicted_y_irls_withholding(config, primary_fit)
        || (method != ModelComparisonMethod::Aicc && nesting.is_none())
    {
        let comp = compare_models_checked(primary_fit, alt_model, datasets, hooks, config, spec)?;
        return Ok((primary_fit.clone(), comp));
    }

    let alt_config = filter_config_rules_for_alt_model(config, alt_model);
    let alt_initial = fit_nonlinear(alt_model, datasets, hooks, &alt_config)?;
    let set_a: BTreeSet<usize> = primary_fit.rout.as_ref().map(|r| r.outlier_indices.iter().copied().collect()).unwrap_or_default();
    let set_b: BTreeSet<usize> = alt_initial.rout.as_ref().map(|r| r.outlier_indices.iter().copied().collect()).unwrap_or_default();
    if set_a == set_b {
        let outcome = compare_fitted_pair(primary_fit, &alt_initial, config, method, nesting)?;
        let comp = ModelComparisonResult { inference_availability: outcome.inference_availability(), outcome, alternative_fit: alt_initial };
        return Ok((primary_fit.clone(), comp));
    }

    let union: BTreeSet<usize> = set_a.union(&set_b).copied().collect();
    let cleaned = remove_union_outliers(datasets, config, &union)?;
    let refit_cfg = refit_config_without_rout(config);

    let mut primary_refit = fit_nonlinear(primary_model, &cleaned, hooks, &refit_cfg)?;
    let mut comp = compare_models_checked(&primary_refit, alt_model, &cleaned, hooks, &refit_cfg, spec)?;
    primary_refit.n_outliers_excluded = union.len();
    comp.alternative_fit.n_outliers_excluded = union.len();
    Ok((primary_refit, comp))
}

/// Complete result for a 4-question model comparison (§2.5.2), pairing descriptive candidate labels,
/// both fitted models, and the statistical or well-defined-fit selection outcome.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ModelComparisonQuestionResult {
    /// Human-readable label for candidate A (null / simpler or primary model).
    pub model_a_label: String,
    /// Human-readable label for candidate B (alternative / fuller model).
    pub model_b_label: String,
    /// Fitted result for candidate A.
    pub model_a_fit: NonlinearFitResult,
    /// Fitted result for candidate B.
    pub model_b_fit: NonlinearFitResult,
    /// Parametric inference availability status.
    pub inference_availability: InferenceAvailability,
    /// Statistical test outcome, `PreferredWellDefinedFit`, or `NotApplicableInRobustMode`.
    pub outcome: ModelComparisonOutcome,
}

fn method_label(method: ModelComparisonMethod) -> &'static str {
    match method {
        ModelComparisonMethod::ExtraSumOfSquaresF => "Extra sum-of-squares F test",
        ModelComparisonMethod::Aicc => "AICc",
        ModelComparisonMethod::LikelihoodRatioTest => "Likelihood Ratio Test",
    }
}

fn is_constant_scope(scope: &ParameterScope) -> bool {
    matches!(
        scope,
        ParameterScope::Constant(_) | ParameterScope::HookedConstant(_) | ParameterScope::PerDatasetConstant(_) | ParameterScope::ColumnTitleConstant
    )
}

fn upsert_param_scope(rules: &mut Vec<ParameterRule>, canonical_name: &str, scope: ParameterScope, clear_bounds: bool) {
    if let Some(rule) = rules.iter_mut().find(|r| r.name.eq_ignore_ascii_case(canonical_name)) {
        rule.scope = scope;
        if clear_bounds {
            rule.lower_bound = None;
            rule.upper_bound = None;
            rule.initial_override = None;
        }
    } else {
        rules.push(ParameterRule { name: canonical_name.to_owned(), scope, initial_override: None, lower_bound: None, upper_bound: None });
    }
}

fn resolve_canonical_param_name<'a>(model: &'a dyn ParametricModel, requested: &str) -> Result<&'a str, FitError> {
    model.param_names().iter().find(|p| p.eq_ignore_ascii_case(requested)).map(String::as_str).ok_or_else(|| FitError::InvalidParameter {
        name: "comparison_question",
        reason: format!("Parameter `{requested}` is not defined on equation `{}`", model.id()),
    })
}

fn compare_fitted_pair(
    fit_a: &NonlinearFitResult,
    fit_b: &NonlinearFitResult,
    config: &SolverConfig,
    method: ModelComparisonMethod,
    nesting: Option<NestingRelation>,
) -> Result<ModelComparisonOutcome, FitError> {
    if !matches!(fit_a.status, FitStatus::Converged | FitStatus::Ambiguous) {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: format!("Cannot compare models when candidate A did not converge ({:?})", fit_a.status),
        });
    }
    if !matches!(fit_b.status, FitStatus::Converged | FitStatus::Ambiguous) {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: format!("Cannot compare models when candidate B did not converge ({:?})", fit_b.status),
        });
    }
    if fit_a.fit_method != fit_b.fit_method {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: format!("Cannot compare models fitted under different methods ({:?} vs {:?})", fit_a.fit_method, fit_b.fit_method),
        });
    }
    if config.method == FitMethod::PoissonDeviance && method == ModelComparisonMethod::ExtraSumOfSquaresF {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: "Extra sum-of-squares F test is undefined for PoissonDeviance fits; use LikelihoodRatioTest or Aicc instead".to_owned(),
        });
    }
    if fit_a.n_obs != fit_b.n_obs || fit_a.n_outliers_excluded != fit_b.n_outliers_excluded {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: format!(
                "Cannot compare models fitted to different observation counts ({} vs {}) or excluded outlier counts ({} vs {})",
                fit_a.n_obs, fit_b.n_obs, fit_a.n_outliers_excluded, fit_b.n_outliers_excluded
            ),
        });
    }
    if (fit_a.n_outliers_excluded > 0 || fit_b.n_outliers_excluded > 0)
        && let (Some(rout_a), Some(rout_b)) = (&fit_a.rout, &fit_b.rout)
    {
        let mut idx_a = rout_a.outlier_indices.clone();
        let mut idx_b = rout_b.outlier_indices.clone();
        idx_a.sort_unstable();
        idx_b.sort_unstable();
        if idx_a != idx_b {
            return Err(FitError::InvalidParameter {
                name: "comparison",
                reason: String::from("Cannot compare ROUT models that excluded different outlier points"),
            });
        }
    }
    compare_validated_pair(fit_a, fit_b, config, method, nesting)
}

fn is_fixed_parameter_for_model(
    pname: &str,
    p_idx: usize,
    explicit_rules: &[ParameterRule],
    default_rules: &[ParameterRule],
    default_bounds: &[(Option<f64>, Option<f64>)],
) -> bool {
    let explicit = explicit_rules.iter().find(|r| r.name.eq_ignore_ascii_case(pname));
    let def_rule = default_rules.iter().find(|r| r.name.eq_ignore_ascii_case(pname));
    let effective_scope = explicit.map(|r| &r.scope).or_else(|| def_rule.map(|r| &r.scope));
    if effective_scope.is_some_and(is_constant_scope) {
        return true;
    }
    let def_b = default_bounds.get(p_idx).copied().unwrap_or((None, None));
    let lb = explicit.and_then(|r| r.lower_bound).or_else(|| def_rule.and_then(|r| r.lower_bound)).or(def_b.0);
    let ub = explicit.and_then(|r| r.upper_bound).or_else(|| def_rule.and_then(|r| r.upper_bound)).or(def_b.1);
    matches!((lb, ub), (Some(l), Some(u)) if l == u)
}

/// Request bundle for [`compare_models_question_cancellable`].
pub struct ModelComparisonQuestionRequest<'a> {
    /// Primary fitted parametric model.
    pub primary_model: &'a dyn ParametricModel,
    /// Primary fit result to compare against the alternative hypothesis.
    pub primary_fit: &'a NonlinearFitResult,
    /// Input datasets used for the fit.
    pub datasets: &'a [DatasetSeries],
    /// External hook context for fixed/constrained parameters.
    pub hooks: &'a HookContext<'a>,
    /// Solver configuration used to refit alternative hypotheses.
    pub config: &'a SolverConfig,
    /// Statistical comparison method (`ExtraSumOfSquaresF`, `Aicc`, or `LikelihoodRatioTest`).
    pub method: ModelComparisonMethod,
    /// Scientific model-comparison question to evaluate.
    pub question: &'a ModelComparisonQuestion,
    /// Whether to prefer the well-defined fit when one model fails identifiability/flag checks.
    pub prefer_well_defined_fit: bool,
    /// Optional fit quality flag rules evaluated when `prefer_well_defined_fit` is enabled.
    pub flag_rules: Option<&'a FitFlagRules>,
}

/// Evaluate any of the 4 scientific [`ModelComparisonQuestion`] hypotheses (`AlternativeEquation`,
/// `ParameterInvarianceAcrossDatasets`, `SingleGlobalCurveVsSeparate`, `ParameterEqualsTheoretical`)
/// with optional `prefer_well_defined_fit` pre-check (§2.5.2).
#[allow(clippy::too_many_arguments)]
pub fn compare_models_question(
    primary_model: &dyn ParametricModel,
    primary_fit: &NonlinearFitResult,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
    method: ModelComparisonMethod,
    question: &ModelComparisonQuestion,
    prefer_well_defined_fit: bool,
    flag_rules: Option<&FitFlagRules>,
) -> Result<ModelComparisonQuestionResult, FitError> {
    compare_models_question_cancellable(
        &ModelComparisonQuestionRequest {
            primary_model,
            primary_fit,
            datasets,
            hooks,
            config,
            method,
            question,
            prefer_well_defined_fit,
            flag_rules,
        },
        None,
    )
}

/// Derive a stripped-down [`SolverConfig`] for comparison refits that disables unused post-fit
/// extras (Hougaard skewness, bands, curve overlays, unknown interpolation, homoscedasticity) and
/// retains profile-likelihood CIs or residual diagnostics only when consumed by active
/// identifiability or `prefer_well_defined_fit` flag rules (`CB-1234`, `CB-1235`).
pub(crate) fn comparison_refit_config(
    config: &SolverConfig,
    prefer_well_defined_fit: bool,
    flag_rules: Option<&FitFlagRules>,
) -> SolverConfig {
    let mut cfg = config.clone();
    let has_identifiability_mode = cfg.identifiability_mode.is_some() || cfg.identify_unstable_parameters;
    let need_normality = prefer_well_defined_fit && flag_rules.is_some_and(|r| r.min_normality_p.is_some());
    let need_runs_or_lof = prefer_well_defined_fit && flag_rules.is_some_and(|r| r.min_runs_or_lof_p.is_some());
    cfg.compute_profile_ci = cfg.compute_profile_ci && has_identifiability_mode;
    cfg.compute_hougaard = false;
    cfg.compute_bands = false;
    cfg.compute_prediction_bands = false;
    cfg.curve_overlay_segments = 0;
    cfg.interpolate_unknowns = false;
    cfg.compute_homoscedasticity = false;
    cfg.compute_normality = cfg.compute_normality && need_normality;
    cfg.compute_runs_test = cfg.compute_runs_test && need_runs_or_lof;
    cfg.compute_lack_of_fit = cfg.compute_lack_of_fit && need_runs_or_lof;
    cfg
}

/// Cancellable variant of [`compare_models_question`].
pub fn compare_models_question_cancellable(
    req: &ModelComparisonQuestionRequest<'_>,
    cancelled: Option<&AtomicBool>,
) -> Result<ModelComparisonQuestionResult, FitError> {
    let ModelComparisonQuestionRequest { primary_model, primary_fit, datasets, hooks, config, method, question, prefer_well_defined_fit, flag_rules } =
        *req;
    check_fit_abort(cancelled)?;
    if config.method == FitMethod::PoissonDeviance && method == ModelComparisonMethod::ExtraSumOfSquaresF {
        return Err(FitError::InvalidParameter {
            name: "comparison",
            reason: "Extra sum-of-squares F test is undefined for PoissonDeviance fits; use LikelihoodRatioTest or Aicc instead".to_owned(),
        });
    }
    let base_config = comparison_refit_config(config, prefer_well_defined_fit, flag_rules);
    let mut alt_model_storage: Option<Box<dyn ParametricModel>> = None;
    let mut nesting: Option<NestingRelation> = Some(NestingRelation::SameEquation);
    let (model_a_label, mut model_a_fit, cfg_a, model_b_label, mut model_b_fit, cfg_b) = match question {
        ModelComparisonQuestion::AlternativeEquation { alternative_equation_id } => {
            let alt_model =
                get_builtin_model(alternative_equation_id).ok_or_else(|| FitError::UnknownEquation { id: alternative_equation_id.clone() })?;
            nesting = builtin_nesting_relation(primary_model.id(), alt_model.id());
            let alt_config = filter_config_rules_for_alt_model(&base_config, alt_model.as_ref());
            let alt_fit = fit_nonlinear_cancellable(alt_model.as_ref(), datasets, hooks, &alt_config, cancelled)?;
            alt_model_storage = Some(alt_model);
            (primary_fit.equation_name.clone(), primary_fit.clone(), base_config.clone(), alt_fit.equation_name.clone(), alt_fit, alt_config)
        }
        ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params } => {
            if datasets.len() < 2 {
                return Err(FitError::InvalidParameter {
                    name: "comparison_question",
                    reason: "ParameterInvarianceAcrossDatasets requires at least 2 datasets".to_owned(),
                });
            }
            if shared_params.is_empty() {
                return Err(FitError::InvalidParameter {
                    name: "comparison_question",
                    reason: "ParameterInvarianceAcrossDatasets requires at least one parameter name".to_owned(),
                });
            }
            let mut canonical_names = Vec::with_capacity(shared_params.len());
            for req in shared_params {
                canonical_names.push(resolve_canonical_param_name(primary_model, req)?);
            }
            let mut null_config = base_config.clone();
            let mut alt_config = base_config.clone();
            for &name in &canonical_names {
                upsert_param_scope(&mut null_config.parameter_rules, name, ParameterScope::SharedGlobal, false);
                upsert_param_scope(&mut alt_config.parameter_rules, name, ParameterScope::Local, false);
            }
            let fit_null = fit_nonlinear_cancellable(primary_model, datasets, hooks, &null_config, cancelled)?;
            let fit_alt = fit_nonlinear_cancellable(primary_model, datasets, hooks, &alt_config, cancelled)?;
            let joined = canonical_names.join(", ");
            (format!("Shared {joined} across datasets"), fit_null, null_config, format!("Separate {joined} per dataset"), fit_alt, alt_config)
        }
        ModelComparisonQuestion::SingleGlobalCurveVsSeparate => {
            if datasets.len() < 2 {
                return Err(FitError::InvalidParameter {
                    name: "comparison_question",
                    reason: "SingleGlobalCurveVsSeparate requires at least 2 datasets".to_owned(),
                });
            }
            let all_points: Vec<DataPoint> = datasets.iter().flat_map(|d| d.points.iter().cloned()).collect();
            let default_rules = primary_model.default_parameter_rules(&all_points);
            let default_bounds = primary_model.default_bounds();
            let mut null_config = base_config.clone();
            let mut alt_config = base_config.clone();
            for (p_idx, pname) in primary_model.param_names().iter().enumerate() {
                if !is_fixed_parameter_for_model(pname.as_str(), p_idx, &config.parameter_rules, &default_rules, &default_bounds) {
                    upsert_param_scope(&mut null_config.parameter_rules, pname.as_str(), ParameterScope::SharedGlobal, false);
                    upsert_param_scope(&mut alt_config.parameter_rules, pname.as_str(), ParameterScope::Local, false);
                }
            }
            let fit_null = fit_nonlinear_cancellable(primary_model, datasets, hooks, &null_config, cancelled)?;
            let fit_alt = fit_nonlinear_cancellable(primary_model, datasets, hooks, &alt_config, cancelled)?;
            (
                format!("One global curve for all datasets ({})", primary_model.name()),
                fit_null,
                null_config,
                format!("Separate curve for each dataset ({})", primary_model.name()),
                fit_alt,
                alt_config,
            )
        }
        ModelComparisonQuestion::ParameterEqualsTheoretical { param, theoretical_value } => {
            if !theoretical_value.is_finite() {
                return Err(FitError::InvalidParameter {
                    name: "theoretical_value",
                    reason: format!("Theoretical parameter value must be finite, got {theoretical_value}"),
                });
            }
            let canonical = resolve_canonical_param_name(primary_model, param)?;
            let mut null_config = base_config.clone();
            upsert_param_scope(&mut null_config.parameter_rules, canonical, ParameterScope::Constant(*theoretical_value), true);
            let mut alt_config = base_config.clone();
            if let Some(existing) = alt_config.parameter_rules.iter_mut().find(|r| r.name.eq_ignore_ascii_case(canonical)) {
                if is_constant_scope(&existing.scope) {
                    existing.scope = ParameterScope::Local;
                }
                if matches!((existing.lower_bound, existing.upper_bound), (Some(lo), Some(hi)) if (hi - lo).abs() <= 1e-15 * lo.abs().max(1.0)) {
                    existing.lower_bound = None;
                    existing.upper_bound = None;
                }
            }
            let fit_null = fit_nonlinear_cancellable(primary_model, datasets, hooks, &null_config, cancelled)?;
            let fit_alt = fit_nonlinear_cancellable(primary_model, datasets, hooks, &alt_config, cancelled)?;
            (
                format!("{canonical} = {theoretical_value} (constrained)"),
                fit_null,
                null_config,
                format!("{canonical} unconstrained"),
                fit_alt,
                alt_config,
            )
        }
    };

    if model_a_fit.is_robust_cauchy() || model_b_fit.is_robust_cauchy() || config.method == FitMethod::RobustCauchy {
        let outcome = ModelComparisonOutcome::NotApplicableInRobustMode {
            requested_test: method_label(method).to_owned(),
            reason:
                "NotApplicableInRobustMode: F, AICc, and LRT model comparisons are not applicable when either model uses Robust (Cauchy) regression"
                    .to_owned(),
        };
        return Ok(ModelComparisonQuestionResult {
            model_a_label,
            model_b_label,
            model_a_fit,
            model_b_fit,
            inference_availability: InferenceAvailability::NotApplicableInRobustMode,
            outcome,
        });
    }

    if uses_predicted_y_irls_withholding(config, &model_a_fit) || model_b_fit.is_predicted_y_irls_withheld() {
        let outcome = predicted_y_irls_outcome(method);
        return Ok(ModelComparisonQuestionResult {
            model_a_label,
            model_b_label,
            model_a_fit,
            model_b_fit,
            inference_availability: outcome.inference_availability(),
            outcome,
        });
    }

    if method != ModelComparisonMethod::Aicc && nesting.is_none() {
        let outcome = non_nested_outcome(method, &model_a_fit.equation_id, &model_b_fit.equation_id);
        return Ok(ModelComparisonQuestionResult {
            model_a_label,
            model_b_label,
            model_a_fit,
            model_b_fit,
            inference_availability: outcome.inference_availability(),
            outcome,
        });
    }

    // Union-of-outliers (`O_1 U O_2`) synchronization under ROUT elimination (Motulsky & Brown 2006; AUD-03-24).
    let mut effective_compare_cfg = config.clone();
    if config.effective_outlier_handling() == OutlierHandling::Eliminate {
        let set_a: BTreeSet<usize> = model_a_fit.rout.as_ref().map(|r| r.outlier_indices.iter().copied().collect()).unwrap_or_default();
        let set_b: BTreeSet<usize> = model_b_fit.rout.as_ref().map(|r| r.outlier_indices.iter().copied().collect()).unwrap_or_default();
        if set_a != set_b {
            let union: BTreeSet<usize> = set_a.union(&set_b).copied().collect();
            let cleaned = remove_union_outliers(datasets, config, &union)?;
            let refit_a_cfg = refit_config_without_rout(&cfg_a);
            let refit_b_cfg = refit_config_without_rout(&cfg_b);
            let model_b_ref: &dyn ParametricModel = alt_model_storage.as_deref().unwrap_or(primary_model);
            model_a_fit = fit_nonlinear_cancellable(primary_model, &cleaned, hooks, &refit_a_cfg, cancelled)?;
            model_b_fit = fit_nonlinear_cancellable(model_b_ref, &cleaned, hooks, &refit_b_cfg, cancelled)?;
            model_a_fit.n_outliers_excluded = union.len();
            model_b_fit.n_outliers_excluded = union.len();
            effective_compare_cfg = refit_config_without_rout(config);
        }
    }

    if prefer_well_defined_fit {
        let (a_clean, a_issues) = is_fit_well_defined(&model_a_fit, flag_rules);
        let (b_clean, b_issues) = is_fit_well_defined(&model_b_fit, flag_rules);
        if a_clean && !b_clean {
            let outcome = ModelComparisonOutcome::PreferredWellDefinedFit {
                preferred_label: model_a_label.clone(),
                rejected_label: model_b_label.clone(),
                preferred_is_primary: true,
                rejection_reasons: b_issues,
            };
            return Ok(ModelComparisonQuestionResult {
                model_a_label,
                model_b_label,
                model_a_fit,
                model_b_fit,
                inference_availability: InferenceAvailability::Available,
                outcome,
            });
        }
        if b_clean && !a_clean {
            let outcome = ModelComparisonOutcome::PreferredWellDefinedFit {
                preferred_label: model_b_label.clone(),
                rejected_label: model_a_label.clone(),
                preferred_is_primary: false,
                rejection_reasons: a_issues,
            };
            return Ok(ModelComparisonQuestionResult {
                model_a_label,
                model_b_label,
                model_a_fit,
                model_b_fit,
                inference_availability: InferenceAvailability::Available,
                outcome,
            });
        }
    }

    let outcome = compare_fitted_pair(&model_a_fit, &model_b_fit, &effective_compare_cfg, method, nesting)?;
    Ok(ModelComparisonQuestionResult {
        model_a_label,
        model_b_label,
        model_a_fit,
        model_b_fit,
        inference_availability: outcome.inference_availability(),
        outcome,
    })
}

/// Diagnostics-only constant null-hypothesis model `Y = Mean` (Motulsky & Christopoulos 2004).
#[derive(Debug, Clone, Copy, Default)]
pub struct HorizontalLineModel;

impl ParametricModel for HorizontalLineModel {
    fn id(&self) -> &str {
        "horizontal_line"
    }

    fn name(&self) -> &str {
        "Horizontal line (Y = Mean)"
    }

    fn category(&self) -> EquationCategory {
        EquationCategory::StandardCurve
    }

    fn param_names(&self) -> &[String] {
        static PARAMS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| vec![String::from("Mean")]);
        &PARAMS
    }

    fn eval(&self, _x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        params.first().copied().filter(|v| v.is_finite())
    }

    fn grad(&self, _x: &[f64], _params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        if let Some(first) = out.first_mut() {
            *first = 1.0;
            true
        } else {
            false
        }
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let mut sum = 0.0_f64;
        let mut count = 0_usize;
        for pt in points {
            if pt.y.is_finite() {
                sum += pt.y;
                count += 1;
            }
        }
        vec![if count > 0 { sum / (count as f64) } else { 0.0 }]
    }
}

/// Classification produced by [`compare_vs_horizontal_line`] (`R19.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HorizontalLineClassification {
    /// Constant model `Y = Mean` wins (`AICc`) or is not rejected by extra-SS *F* / deviance LRT.
    NotDistinguishableFromHorizontalLine,
    /// Well-determined fitted model significantly improves over `Y = Mean`.
    DistinctFromHorizontalLine,
    /// Ambiguous/unbounded fitted model significantly improves over `Y = Mean`, indicating a real trend whose plateau or EC50 may lie outside the tested range.
    IncompleteOrUnboundedCurve,
    /// Parametric comparison is undefined under `FitMethod::RobustCauchy`.
    NotApplicableInRobustMode,
    /// Primary nonlinear fit did not converge for this dataset, so null-model comparison was skipped.
    PrimaryFitDidNotConverge,
    /// Gaussian likelihood-based null-model comparison (`Extra-SS F`, `LRT`, and `Delta AICc`)
    /// is withheld under fixed-weight `WeightingSource::PredictedY` IRLS (`R30.11`).
    NotApplicableInPredictedYIrls,
}

/// Per-dataset diagnostic entry comparing a fitted curve against `Y = Mean`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HorizontalLineDatasetDiagnostic {
    /// Zero-based dataset column index (`0 = A`, `1 = B`, ...).
    pub data_set_index: usize,
    /// Dataset display label.
    pub label: String,
    /// Whether this dataset's primary nonlinear fit was flagged ambiguous or unstable.
    pub primary_ambiguous: bool,
    /// Fitted constant mean `Y = Mean` for this dataset under the same weighting scheme.
    pub horizontal_mean: f64,
    /// Upper-tail nested extra-SS *F* or Poisson deviance LRT *P* value (`None` when not nested).
    pub p_value: Option<f64>,
    /// Nested *F* statistic when extra-SS *F*-test ran (`None` for Poisson LRT or non-nested DF).
    pub f_statistic: Option<f64>,
    /// `AICc(primary) - AICc(horizontal)` (`> 0` favors horizontal line; `< 0` favors primary curve).
    pub delta_aicc: Option<f64>,
    /// Primary model `AICc` when estimable.
    pub aicc_primary: Option<f64>,
    /// Horizontal null model `AICc` when estimable.
    pub aicc_horizontal: Option<f64>,
    /// Diagnostic distinction between flat null response and incomplete/unbounded curve.
    pub classification: HorizontalLineClassification,
    /// Human-readable summary matching `R19.7` diagnostics copy.
    pub summary: String,
}

/// Complete diagnostics-only report comparing a fitted nonlinear regression against `Y = Mean` (`R19.7`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HorizontalLineComparisonReport {
    /// Equation identifier of the primary fitted curve model.
    pub equation_id: String,
    /// Equation display name of the primary fitted curve model.
    pub equation_name: String,
    /// Per-dataset diagnostics (`1` pooled entry when shared parameters couple datasets).
    pub per_dataset: Vec<HorizontalLineDatasetDiagnostic>,
    /// Overall dataset/fit classification.
    pub overall_classification: HorizontalLineClassification,
    /// Concise overall diagnostic summary text.
    pub overall_summary: String,
    /// Overall extra-SS *F* / deviance LRT *P* value when pooled/single-dataset applies.
    pub p_value: Option<f64>,
    /// Overall `AICc(primary) - AICc(horizontal)` when estimable.
    pub delta_aicc: Option<f64>,
}

fn horizontal_null_solver_config(config: &SolverConfig) -> SolverConfig {
    let mut null_cfg = SolverConfig {
        method: if config.method == FitMethod::PoissonDeviance { FitMethod::PoissonDeviance } else { FitMethod::LeastSquares },
        weighting: config.weighting,
        parameter_rules: Vec::new(),
        confidence: config.confidence,
        max_iters: config.max_iters,
        compute_profile_ci: false,
        identify_unstable_parameters: false,
        identifiability_mode: None,
        compute_hougaard: false,
        compute_bands: false,
        compute_prediction_bands: false,
        curve_overlay_segments: 0,
        interpolate_unknowns: false,
        compute_runs_test: false,
        compute_lack_of_fit: false,
        compute_normality: false,
        compute_homoscedasticity: false,
        x_range_filter: None,
        y_range_filter: None,
        weighting_source: config.weighting_source,
        outlier_handling: OutlierHandling::None,
        replicate_fit_mode: ReplicateFitMode::IndividualReplicates,
        convergence_strictness: config.convergence_strictness,
        ..SolverConfig::default()
    };
    if null_cfg.method == FitMethod::PoissonDeviance {
        null_cfg.weighting = WeightingScheme::None;
    }
    null_cfg
}

fn format_diag_p_value(p: Option<f64>) -> String {
    match p {
        Some(v) if v.is_finite() && (0.0..=1.0).contains(&v) => curvebook_math::PValueFormat::new_custom(4, Some(0.0001)).format_p(v),
        _ => String::from("N/A"),
    }
}

fn format_diag_delta_aicc(delta: Option<f64>) -> String {
    match delta {
        Some(v) if v.is_finite() => format!("{v:.2}"),
        _ => String::from("N/A"),
    }
}

struct PrimaryHorizontalSummary {
    data_set_index: usize,
    label: String,
    primary_ambiguous: bool,
    primary_ss: f64,
    primary_k: usize,
    primary_df: usize,
    primary_n_obs: usize,
    primary_aicc: Option<f64>,
    primary_poisson_ll: Option<f64>,
}

fn classify_vs_horizontal(
    primary: PrimaryHorizontalSummary,
    horiz_fit: &NonlinearFitResult,
    method: FitMethod,
    alpha: f64,
) -> HorizontalLineDatasetDiagnostic {
    let PrimaryHorizontalSummary {
        data_set_index,
        label,
        primary_ambiguous,
        primary_ss,
        primary_k,
        primary_df,
        primary_n_obs,
        primary_aicc,
        primary_poisson_ll,
    } = primary;
    let horiz_mean = horiz_fit.parameters.first().map_or(f64::NAN, |p| p.estimate);
    if method == FitMethod::RobustCauchy || horiz_fit.is_robust_cauchy() {
        return HorizontalLineDatasetDiagnostic {
            data_set_index,
            label,
            primary_ambiguous,
            horizontal_mean: horiz_mean,
            p_value: None,
            f_statistic: None,
            delta_aicc: None,
            aicc_primary: None,
            aicc_horizontal: None,
            classification: HorizontalLineClassification::NotApplicableInRobustMode,
            summary: String::from("Not applicable in Robust (Cauchy) mode"),
        };
    }
    if horiz_fit.is_predicted_y_irls_withheld() {
        return HorizontalLineDatasetDiagnostic {
            data_set_index,
            label,
            primary_ambiguous,
            horizontal_mean: horiz_mean,
            p_value: None,
            f_statistic: None,
            delta_aicc: None,
            aicc_primary: None,
            aicc_horizontal: None,
            classification: HorizontalLineClassification::NotApplicableInPredictedYIrls,
            summary: String::from("Not applicable in fixed-weight Predicted-Y IRLS mode (Gaussian LRT, Extra-SS F, and AICc withheld)"),
        };
    }

    let is_poisson = method == FitMethod::PoissonDeviance;
    let aicc_primary = primary_aicc.or_else(|| {
        if is_poisson {
            primary_poisson_ll.and_then(|ll| information_criteria_from_poisson_ll(ll, primary_n_obs, primary_k).map(|ic| ic.aicc))
        } else {
            compute_information_criteria(primary_ss, primary_n_obs, primary_k).ok().map(|ic| ic.aicc)
        }
    });
    let aicc_horizontal = horiz_fit.aic_c;
    let delta_aicc = match (aicc_primary, aicc_horizontal) {
        (Some(ap), Some(ah)) if ap.is_finite() && ah.is_finite() => Some(ap - ah),
        _ => None,
    };

    let primary_no_better = primary_ss >= horiz_fit.weighted_ss - 1e-12 * horiz_fit.weighted_ss.abs().max(1.0);

    let (f_statistic, p_value) = if horiz_fit.df > primary_df {
        if primary_no_better {
            (if is_poisson { None } else { Some(0.0) }, Some(1.0))
        } else if is_poisson {
            match compare_models_lrt_deviance(horiz_fit.weighted_ss, horiz_fit.df, primary_ss, primary_df, alpha) {
                Ok(lrt) => (None, Some(lrt.p_value)),
                Err(_) => (None, None),
            }
        } else if primary_df > 0 {
            match compare_models_f_test(horiz_fit.weighted_ss, horiz_fit.df, primary_ss, primary_df, alpha) {
                Ok(f_res) => (Some(f_res.f_stat), Some(f_res.p_value)),
                Err(_) => (None, None),
            }
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let horiz_preferred_or_not_rejected = match p_value {
        Some(p) if p.is_finite() => p >= alpha || primary_no_better,
        _ => delta_aicc.is_some_and(|d| d >= 0.0),
    };

    let (classification, summary) = if horiz_preferred_or_not_rejected {
        (
            HorizontalLineClassification::NotDistinguishableFromHorizontalLine,
            format!(
                "Not distinguishable from horizontal line (P = {}, ΔAICc = {})",
                format_diag_p_value(p_value),
                format_diag_delta_aicc(delta_aicc)
            ),
        )
    } else if primary_ambiguous {
        (
            HorizontalLineClassification::IncompleteOrUnboundedCurve,
            format!(
                "Incomplete / unbounded curve (plateau or EC50 outside tested range; P = {}, ΔAICc = {})",
                format_diag_p_value(p_value),
                format_diag_delta_aicc(delta_aicc)
            ),
        )
    } else {
        (
            HorizontalLineClassification::DistinctFromHorizontalLine,
            format!("Distinct from horizontal line (P = {}, ΔAICc = {})", format_diag_p_value(p_value), format_diag_delta_aicc(delta_aicc)),
        )
    };

    HorizontalLineDatasetDiagnostic {
        data_set_index,
        label,
        primary_ambiguous,
        horizontal_mean: horiz_mean,
        p_value,
        f_statistic,
        delta_aicc,
        aicc_primary,
        aicc_horizontal,
        classification,
        summary,
    }
}

/// Compare an existing nonlinear regression fit against a horizontal-line (`Y = Mean`) null model
/// without modifying or auto-excluding any datasets (`R19.7`).
///
/// For independent multi-dataset fits (no shared parameters), evaluates each dataset separately
/// against its own `Y = Mean` null model via nested extra-SS *F* (or Poisson deviance LRT) and
/// $\Delta\text{AIC}_c$. For single-dataset or shared-parameter global fits, compares pooled fits.
pub fn compare_vs_horizontal_line(
    primary_fit: &NonlinearFitResult,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
) -> Result<HorizontalLineComparisonReport, FitError> {
    if primary_fit.is_robust_cauchy() || config.method == FitMethod::RobustCauchy {
        let mut per_dataset = Vec::with_capacity(primary_fit.datasets.len().max(1));
        for ds in &primary_fit.datasets {
            let y_mean = ds.y_hat.iter().zip(ds.residuals.iter()).map(|(&yh, &r)| yh + r).sum::<f64>() / (ds.residuals.len().max(1) as f64);
            per_dataset.push(HorizontalLineDatasetDiagnostic {
                data_set_index: ds.data_set_index,
                label: ds.label.clone(),
                primary_ambiguous: ds.ambiguous,
                horizontal_mean: y_mean,
                p_value: None,
                f_statistic: None,
                delta_aicc: None,
                aicc_primary: None,
                aicc_horizontal: None,
                classification: HorizontalLineClassification::NotApplicableInRobustMode,
                summary: String::from("Not applicable in Robust (Cauchy) mode"),
            });
        }
        return Ok(HorizontalLineComparisonReport {
            equation_id: primary_fit.equation_id.clone(),
            equation_name: primary_fit.equation_name.clone(),
            per_dataset,
            overall_classification: HorizontalLineClassification::NotApplicableInRobustMode,
            overall_summary: String::from("Not applicable in Robust (Cauchy) mode"),
            p_value: None,
            delta_aicc: None,
        });
    }
    if uses_predicted_y_irls_withholding(config, primary_fit) {
        let summary = String::from(
            "Not applicable in fixed-weight Predicted-Y IRLS mode (Gaussian LRT, Extra-SS F, and AICc withheld; switch to Observed-Y weighting or unweighted least squares)",
        );
        let mut per_dataset = Vec::with_capacity(primary_fit.datasets.len().max(1));
        for ds in &primary_fit.datasets {
            let y_mean = if ds.residuals.is_empty() {
                f64::NAN
            } else {
                ds.y_hat.iter().zip(ds.residuals.iter()).map(|(&yh, &r)| yh + r).sum::<f64>() / (ds.residuals.len() as f64)
            };
            per_dataset.push(HorizontalLineDatasetDiagnostic {
                data_set_index: ds.data_set_index,
                label: ds.label.clone(),
                primary_ambiguous: ds.ambiguous,
                horizontal_mean: y_mean,
                p_value: None,
                f_statistic: None,
                delta_aicc: None,
                aicc_primary: None,
                aicc_horizontal: None,
                classification: HorizontalLineClassification::NotApplicableInPredictedYIrls,
                summary: summary.clone(),
            });
        }
        return Ok(HorizontalLineComparisonReport {
            equation_id: primary_fit.equation_id.clone(),
            equation_name: primary_fit.equation_name.clone(),
            per_dataset,
            overall_classification: HorizontalLineClassification::NotApplicableInPredictedYIrls,
            overall_summary: summary,
            p_value: None,
            delta_aicc: None,
        });
    }

    let cleaned_storage = if config.effective_outlier_handling() == OutlierHandling::Eliminate
        && let Some(rout) = &primary_fit.rout
        && !rout.outlier_indices.is_empty()
    {
        let set: BTreeSet<usize> = rout.outlier_indices.iter().copied().collect();
        Some(remove_union_outliers(datasets, config, &set)?)
    } else {
        preprocess_datasets(datasets, config)
    };
    let active_datasets = cleaned_storage.as_deref().unwrap_or(datasets);
    let null_model = HorizontalLineModel;
    let horiz_cfg = horizontal_null_solver_config(config);
    let alpha = config.confidence.alpha();

    let per_dataset = if !primary_fit.has_shared_parameters && active_datasets.len() == primary_fit.datasets.len() && !active_datasets.is_empty() {
        let mut out = Vec::with_capacity(active_datasets.len());
        for (ds, ds_fit) in active_datasets.iter().zip(&primary_fit.datasets) {
            if !ds_fit.is_converged_or_ambiguous() {
                let mean_y = if ds.points.is_empty() {
                    f64::NAN
                } else {
                    let finite_ys: Vec<f64> = ds.points.iter().map(|p| p.y).filter(|v| v.is_finite()).collect();
                    if finite_ys.is_empty() { f64::NAN } else { finite_ys.iter().sum::<f64>() / (finite_ys.len() as f64) }
                };
                let summary =
                    ds_fit.failure_reason.clone().unwrap_or_else(|| format!("Primary nonlinear fit did not converge ({:?})", ds_fit.status));
                out.push(HorizontalLineDatasetDiagnostic {
                    data_set_index: ds.data_set_index,
                    label: ds.label.clone(),
                    primary_ambiguous: false,
                    horizontal_mean: mean_y,
                    p_value: None,
                    f_statistic: None,
                    delta_aicc: None,
                    aicc_primary: None,
                    aicc_horizontal: None,
                    classification: HorizontalLineClassification::PrimaryFitDidNotConverge,
                    summary,
                });
                continue;
            }
            let horiz_fit = fit_nonlinear(&null_model, std::slice::from_ref(ds), hooks, &horiz_cfg)?;
            let n_obs = if ds_fit.n_obs > 0 { ds_fit.n_obs } else { horiz_fit.n_obs };
            let primary_ss = if ds_fit.weighted_ss.is_finite() { ds_fit.weighted_ss } else { ds_fit.ss_residual };
            out.push(classify_vs_horizontal(
                PrimaryHorizontalSummary {
                    data_set_index: ds.data_set_index,
                    label: ds.label.clone(),
                    primary_ambiguous: ds_fit.ambiguous,
                    primary_ss,
                    primary_k: ds_fit.k_free,
                    primary_df: ds_fit.df,
                    primary_n_obs: n_obs,
                    primary_aicc: ds_fit.aic_c,
                    primary_poisson_ll: ds_fit.poisson_ll,
                },
                &horiz_fit,
                primary_fit.fit_method,
                alpha,
            ));
        }
        out
    } else {
        let horiz_fit = fit_nonlinear(&null_model, active_datasets, hooks, &horiz_cfg)?;
        let label = if active_datasets.len() == 1 { active_datasets[0].label.clone() } else { String::from("Pooled datasets") };
        let ds_idx = active_datasets.first().map_or(0, |d| d.data_set_index);
        let entry = classify_vs_horizontal(
            PrimaryHorizontalSummary {
                data_set_index: ds_idx,
                label,
                primary_ambiguous: primary_fit.covariance.ambiguous
                    || matches!(primary_fit.identifiability, crate::error::FitIdentifiability::Ambiguous { .. }),
                primary_ss: primary_fit.weighted_ss,
                primary_k: primary_fit.k_free,
                primary_df: primary_fit.df,
                primary_n_obs: primary_fit.n_obs,
                primary_aicc: primary_fit.aic_c,
                primary_poisson_ll: None,
            },
            &horiz_fit,
            primary_fit.fit_method,
            alpha,
        );
        vec![entry]
    };

    if per_dataset.len() == 1 {
        let only = &per_dataset[0];
        return Ok(HorizontalLineComparisonReport {
            equation_id: primary_fit.equation_id.clone(),
            equation_name: primary_fit.equation_name.clone(),
            overall_classification: only.classification,
            overall_summary: only.summary.clone(),
            p_value: only.p_value,
            delta_aicc: only.delta_aicc,
            per_dataset,
        });
    }

    let flat_labels: Vec<&str> = per_dataset
        .iter()
        .filter(|d| d.classification == HorizontalLineClassification::NotDistinguishableFromHorizontalLine)
        .map(|d| d.label.as_str())
        .collect();
    let partial_labels: Vec<&str> = per_dataset
        .iter()
        .filter(|d| d.classification == HorizontalLineClassification::IncompleteOrUnboundedCurve && d.primary_ambiguous)
        .map(|d| d.label.as_str())
        .collect();
    let not_converged_labels: Vec<&str> =
        per_dataset.iter().filter(|d| d.classification == HorizontalLineClassification::PrimaryFitDidNotConverge).map(|d| d.label.as_str()).collect();

    let (overall_classification, overall_summary) = if !not_converged_labels.is_empty() && not_converged_labels.len() == per_dataset.len() {
        (
            HorizontalLineClassification::PrimaryFitDidNotConverge,
            format!("Primary nonlinear fit did not converge in all {} datasets ({})", not_converged_labels.len(), not_converged_labels.join(", ")),
        )
    } else if !flat_labels.is_empty() && partial_labels.is_empty() && not_converged_labels.is_empty() && flat_labels.len() == per_dataset.len() {
        (
            HorizontalLineClassification::NotDistinguishableFromHorizontalLine,
            format!("Not distinguishable from horizontal line in all {} datasets ({})", flat_labels.len(), flat_labels.join(", ")),
        )
    } else if !flat_labels.is_empty() || !partial_labels.is_empty() || !not_converged_labels.is_empty() {
        let mut parts = Vec::new();
        if !not_converged_labels.is_empty() {
            parts.push(format!("Primary fit did not converge in {} dataset(s) ({})", not_converged_labels.len(), not_converged_labels.join(", ")));
        }
        if !flat_labels.is_empty() {
            parts.push(format!("Not distinguishable from horizontal line in {} dataset(s) ({})", flat_labels.len(), flat_labels.join(", ")));
        }
        if !partial_labels.is_empty() {
            parts.push(format!(
                "Incomplete / unbounded curve (plateau or EC50 outside tested range) in {} ambiguous dataset(s) ({})",
                partial_labels.len(),
                partial_labels.join(", ")
            ));
        }
        let overall = if !flat_labels.is_empty() {
            HorizontalLineClassification::NotDistinguishableFromHorizontalLine
        } else if !partial_labels.is_empty() {
            HorizontalLineClassification::IncompleteOrUnboundedCurve
        } else {
            HorizontalLineClassification::PrimaryFitDidNotConverge
        };
        (overall, parts.join("; "))
    } else {
        (
            HorizontalLineClassification::DistinctFromHorizontalLine,
            format!("All {} datasets significantly outperform a horizontal line (P < {alpha:.2})", per_dataset.len()),
        )
    };

    let (p_value, delta_aicc) = if per_dataset.len() == 1 { (per_dataset[0].p_value, per_dataset[0].delta_aicc) } else { (None, None) };

    Ok(HorizontalLineComparisonReport {
        equation_id: primary_fit.equation_id.clone(),
        equation_name: primary_fit.equation_name.clone(),
        per_dataset,
        overall_classification,
        overall_summary,
        p_value,
        delta_aicc,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::IdentifiabilityMode;

    #[test]
    fn comparison_refit_config_strips_unused_extras_and_preserves_needed_diagnostics() {
        let base = SolverConfig {
            compute_profile_ci: true,
            compute_hougaard: true,
            compute_bands: true,
            compute_prediction_bands: true,
            curve_overlay_segments: 256,
            interpolate_unknowns: true,
            compute_homoscedasticity: true,
            compute_normality: true,
            compute_runs_test: true,
            compute_lack_of_fit: true,
            identifiability_mode: None,
            identify_unstable_parameters: false,
            ..SolverConfig::default()
        };

        let stripped = comparison_refit_config(&base, false, None);
        assert!(!stripped.compute_profile_ci);
        assert!(!stripped.compute_hougaard);
        assert!(!stripped.compute_bands);
        assert!(!stripped.compute_prediction_bands);
        assert_eq!(stripped.curve_overlay_segments, 0);
        assert!(!stripped.interpolate_unknowns);
        assert!(!stripped.compute_homoscedasticity);
        assert!(!stripped.compute_normality);
        assert!(!stripped.compute_runs_test);
        assert!(!stripped.compute_lack_of_fit);

        let with_ident = SolverConfig { identifiability_mode: Some(IdentifiabilityMode::IdentifyUnstableParameters), ..base.clone() };
        let kept_prof = comparison_refit_config(&with_ident, false, None);
        assert!(kept_prof.compute_profile_ci);
        assert!(!kept_prof.compute_hougaard);

        let rules = FitFlagRules { min_normality_p: Some(0.05), min_runs_or_lof_p: Some(0.05), ..FitFlagRules::default() };
        let with_rules = comparison_refit_config(&base, true, Some(&rules));
        assert!(with_rules.compute_normality);
        assert!(with_rules.compute_runs_test);
        assert!(with_rules.compute_lack_of_fit);
        assert!(!with_rules.compute_homoscedasticity);
    }
}
