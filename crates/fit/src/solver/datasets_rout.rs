//! Independent per-dataset ROUT outlier prefiltering (Motulsky & Brown 2006).
//!
//! Reference:
//! - Motulsky, H. J. & Brown, R. E. (2006). Detecting outliers when fitting data with nonlinear
//!   regression – a new method based on robust nonlinear regression and the false discovery rate.
//!   *BMC Bioinformatics* 7, 123.

use curvebook_doc::{FitMethod, OutlierHandling};
use curvebook_fit_models::dsl::SharedFitBudget;
use curvebook_fit_models::error::{FitError, FitStatus};
use curvebook_fit_models::types::DatasetSeries;

use super::{DatasetUnitCtx, SingleDatasetOutcome, classify_recoverable_dataset_error, solve_single_dataset_unit, synthesize_failed_dataset_outcome};
use crate::diagnostics::RoutDetectionResult;
use crate::solver::inference::rout_detect_outliers_mb2006;
use crate::solver::layout::{check_fit_abort, rules_for_dataset};

pub(super) enum RoutSlotOutcome {
    Ready { cleaned: DatasetSeries, seed: Vec<f64>, n_outliers: usize },
    Failed { outcome: Box<SingleDatasetOutcome>, hard_error: Option<FitError> },
}

pub(super) struct IndependentRoutPrefilter {
    pub(super) slots: Vec<RoutSlotOutcome>,
    pub(super) rout: Option<RoutDetectionResult>,
    pub(super) excluded: usize,
}

pub(super) fn run_independent_rout_prefilter(
    ctx: &DatasetUnitCtx<'_>,
    datasets: &[DatasetSeries],
    fdr_q_percent: f64,
    eliminate_outliers: bool,
    budget: &SharedFitBudget,
) -> Result<IndependentRoutPrefilter, FitError> {
    let config = ctx.config;
    let cancelled = ctx.cancelled;
    let mut cauchy_cfg = config.clone();
    cauchy_cfg.method = FitMethod::RobustCauchy;
    cauchy_cfg.outlier_handling = OutlierHandling::None;
    cauchy_cfg.compute_hougaard = false;
    cauchy_cfg.compute_profile_ci = false;
    cauchy_cfg.compute_bands = false;
    cauchy_cfg.interpolate_unknowns = false;
    let cauchy_ctx = ctx.with_config(&cauchy_cfg);

    let mut slots = Vec::with_capacity(datasets.len());
    let mut combined_outliers = Vec::new();
    let mut combined_audit = Vec::new();
    let mut rsdr_weighted_sq = 0.0_f64;
    let mut total_rout_df = 0_usize;
    let mut excluded = 0_usize;
    let mut pt_offset = 0_usize;
    let mut any_ready = false;

    for (d_idx, ds) in datasets.iter().enumerate() {
        check_fit_abort(cancelled)?;
        budget.check_exceeded()?;
        let ds_len = ds.points.len();
        let ds_rules = rules_for_dataset(&config.parameter_rules, ds.data_set_index);
        let stage1 = solve_single_dataset_unit(&cauchy_ctx, ds, d_idx, &ds_rules, None);
        let sub = match stage1 {
            Ok(sub) => {
                budget.check_exceeded()?;
                check_fit_abort(cancelled)?;
                sub
            }
            Err(err) => {
                budget.check_exceeded()?;
                check_fit_abort(cancelled)?;
                let Some((status, reason)) = classify_recoverable_dataset_error(&err) else {
                    return Err(err);
                };
                let outcome = synthesize_failed_dataset_outcome(ctx, ds, d_idx, &ds_rules, status, reason)?;
                slots.push(RoutSlotOutcome::Failed { outcome: Box::new(outcome), hard_error: Some(err) });
                pt_offset += ds_len;
                continue;
            }
        };
        if !sub.status.is_converged_or_ambiguous() && sub.status != FitStatus::HitMaxIters {
            slots.push(RoutSlotOutcome::Failed { outcome: Box::new(sub), hard_error: None });
            pt_offset += ds_len;
            continue;
        }

        let p_d = sub.layout.k_free();
        let sqrt_w_d: Vec<f64> = sub.obs_moments.iter().map(|&(sw, _, _, _)| sw).collect();
        let w_res_d: Vec<f64> = sub.ds_result.residuals.iter().zip(sqrt_w_d.iter()).map(|(&r, &sw)| r * sw).collect();
        let rout_d = match rout_detect_outliers_mb2006(&ds.points, &w_res_d, &sqrt_w_d, p_d, fdr_q_percent) {
            Ok(rout_d) => rout_d,
            Err(err) => {
                budget.check_exceeded()?;
                check_fit_abort(cancelled)?;
                let Some((status, reason)) = classify_recoverable_dataset_error(&err) else {
                    return Err(err);
                };
                let outcome = synthesize_failed_dataset_outcome(ctx, ds, d_idx, &ds_rules, status, reason)?;
                slots.push(RoutSlotOutcome::Failed { outcome: Box::new(outcome), hard_error: Some(err) });
                pt_offset += ds_len;
                continue;
            }
        };

        let mut is_out = vec![false; ds_len];
        for &local_idx in &rout_d.outlier_indices {
            if let Some(flag) = is_out.get_mut(local_idx) {
                *flag = true;
            }
        }
        let mut ds_c = ds.clone();
        if eliminate_outliers {
            let mut idx_iter = is_out.iter().copied();
            ds_c.points.retain(|_| !idx_iter.next().unwrap_or(false));
            if ds_c.points.len() <= p_d {
                let err = FitError::InsufficientData { required: p_d + 1, actual: ds_c.points.len() };
                let reason = format!("After ROUT outlier elimination, {err}");
                let outcome = synthesize_failed_dataset_outcome(ctx, ds, d_idx, &ds_rules, FitStatus::InsufficientData, reason)?;
                slots.push(RoutSlotOutcome::Failed { outcome: Box::new(outcome), hard_error: Some(err) });
                pt_offset += ds_len;
                continue;
            }
        }

        for &local_idx in &rout_d.outlier_indices {
            combined_outliers.push(pt_offset + local_idx);
        }
        for mut entry in rout_d.audit {
            entry.index += pt_offset;
            combined_audit.push(entry);
        }
        if rout_d.df > 0 && rout_d.rsdr.is_finite() {
            rsdr_weighted_sq += (rout_d.df as f64) * rout_d.rsdr * rout_d.rsdr;
            total_rout_df += rout_d.df;
        }
        excluded += ds_len.saturating_sub(ds_c.points.len());
        pt_offset += ds_len;
        any_ready = true;
        slots.push(RoutSlotOutcome::Ready { cleaned: ds_c, seed: sub.theta, n_outliers: rout_d.outlier_indices.len() });
    }

    let rout = any_ready.then(|| {
        let combined_rsdr = if total_rout_df > 0 { (rsdr_weighted_sq / (total_rout_df as f64)).sqrt() } else { 0.0 };
        RoutDetectionResult {
            rsdr: combined_rsdr,
            df: total_rout_df,
            q_threshold_percent: fdr_q_percent,
            outlier_indices: combined_outliers,
            audit: combined_audit,
        }
    });
    Ok(IndependentRoutPrefilter { slots, rout, excluded })
}
