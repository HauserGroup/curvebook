//! Batch execution for independent multi-dataset nonlinear fits (with optional ROUT prefiltering).

use std::sync::atomic::AtomicBool;

use curvebook_doc::OutlierHandling;

use super::{
    DatasetUnitCtx, RoutDetectionResult, RoutSlotOutcome, SingleDatasetOutcome, classify_recoverable_dataset_error, rules_for_dataset,
    run_independent_rout_prefilter, solve_single_dataset_unit, synthesize_failed_dataset_outcome,
};
use crate::solver::layout::check_fit_abort;
use crate::solver::results::SolverConfig;
use curvebook_fit_models::dsl::SharedFitBudget;
use curvebook_fit_models::error::FitError;
use curvebook_fit_models::library::ParametricModel;
use curvebook_fit_models::types::{DatasetSeries, HookContext};

pub(super) struct IndependentSolveBatch {
    pub(super) active_datasets: Option<Vec<DatasetSeries>>,
    pub(super) sub_fits: Vec<SingleDatasetOutcome>,
    pub(super) rout_result: Option<RoutDetectionResult>,
    pub(super) n_outliers_excluded: usize,
}

pub(super) fn solve_independent_batch(
    model: &dyn ParametricModel,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
    all_column_titles: &[f64],
    budget: &SharedFitBudget,
    cancelled: Option<&AtomicBool>,
) -> Result<IndependentSolveBatch, FitError> {
    check_fit_abort(cancelled)?;
    budget.check_exceeded()?;
    let outlier_handling = config.effective_outlier_handling();
    let mut first_hard_err: Option<FitError> = None;
    let mut any_non_hard = false;

    let unit_ctx = DatasetUnitCtx { model, hooks, config, column_titles: Some(all_column_titles), cancelled };

    if outlier_handling != OutlierHandling::None {
        let pre = run_independent_rout_prefilter(
            &unit_ctx,
            datasets,
            config.effective_rout_q_percent(),
            outlier_handling == OutlierHandling::Eliminate,
            budget,
        )?;
        let mut active = Vec::with_capacity(datasets.len());
        let mut built = Vec::with_capacity(datasets.len());
        for (d_idx, (ds, slot)) in datasets.iter().zip(pre.slots).enumerate() {
            check_fit_abort(cancelled)?;
            budget.check_exceeded()?;
            match slot {
                RoutSlotOutcome::Failed { outcome, hard_error } => {
                    if let Some(err) = hard_error {
                        first_hard_err.get_or_insert(err);
                    } else {
                        any_non_hard = true;
                    }
                    active.push(ds.clone());
                    built.push(*outcome);
                }
                RoutSlotOutcome::Ready { cleaned, seed, n_outliers } => {
                    let ds_rules = rules_for_dataset(&config.parameter_rules, cleaned.data_set_index);
                    let mut sub = match solve_single_dataset_unit(&unit_ctx, &cleaned, d_idx, &ds_rules, Some(seed.as_slice())) {
                        Ok(sub) => {
                            budget.check_exceeded()?;
                            check_fit_abort(cancelled)?;
                            any_non_hard = true;
                            sub
                        }
                        Err(err) => {
                            budget.check_exceeded()?;
                            check_fit_abort(cancelled)?;
                            let Some((status, reason)) = classify_recoverable_dataset_error(&err) else {
                                return Err(err);
                            };
                            first_hard_err.get_or_insert(err);
                            synthesize_failed_dataset_outcome(&unit_ctx, &cleaned, d_idx, &ds_rules, status, reason)?
                        }
                    };
                    sub.ds_result.n_outliers = n_outliers;
                    active.push(cleaned);
                    built.push(sub);
                }
            }
        }
        if !any_non_hard && let Some(err) = first_hard_err {
            return Err(err);
        }
        return Ok(IndependentSolveBatch {
            active_datasets: Some(active),
            sub_fits: built,
            rout_result: pre.rout,
            n_outliers_excluded: pre.excluded,
        });
    }

    let mut built = Vec::with_capacity(datasets.len());
    for (d_idx, ds) in datasets.iter().enumerate() {
        check_fit_abort(cancelled)?;
        budget.check_exceeded()?;
        let ds_rules = rules_for_dataset(&config.parameter_rules, ds.data_set_index);
        let sub = match solve_single_dataset_unit(&unit_ctx, ds, d_idx, &ds_rules, None) {
            Ok(sub) => {
                budget.check_exceeded()?;
                check_fit_abort(cancelled)?;
                any_non_hard = true;
                sub
            }
            Err(err) => {
                budget.check_exceeded()?;
                check_fit_abort(cancelled)?;
                let Some((status, reason)) = classify_recoverable_dataset_error(&err) else {
                    return Err(err);
                };
                first_hard_err.get_or_insert(err);
                synthesize_failed_dataset_outcome(&unit_ctx, ds, d_idx, &ds_rules, status, reason)?
            }
        };
        built.push(sub);
    }
    if !any_non_hard && let Some(err) = first_hard_err {
        return Err(err);
    }
    Ok(IndependentSolveBatch { active_datasets: None, sub_fits: built, rout_result: None, n_outliers_excluded: 0 })
}
