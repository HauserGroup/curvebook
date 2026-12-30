//! Run-blocked experimental comparisons (`SP3.6`; Lew 2007; Lazic et al. 2018; Zar 2010 ch. 12).
//!
//! When each independent experimental run (block/day) contains every treatment condition and
//! multiple measurements within a `(run, condition)` cell are technical replicates, each cell is
//! first collapsed to one summary value (its arithmetic mean), a randomized-block model is fitted
//! across complete runs (retaining the run block regardless of the block *P* value), and every
//! condition-versus-reference contrast is reported alongside all individual run contrasts so the
//! scientist can inspect run-to-run consistency beside the pooled estimate and confidence interval.
//!
//! # References
//!
//! - Lew, M. (2007). Good statistical practice in pharmacology: Problem 2. *British Journal of
//!   Pharmacology* 152(3):299–303. doi:10.1038/sj.bjp.0707372
//! - Lazic, S. E., Clarke-Williams, C. J., & Munafò, M. R. (2018). What exactly is 'N' in cell
//!   culture and animal experiments? *PLoS Biology* 16(4):e2005282. doi:10.1371/journal.pbio.2005282
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall. Ch. 12
//!   (randomized block ANOVA).

use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::student_t_two_sided_p;
use curvebook_math::sum::SummaryMoments;
use serde::{Deserialize, Serialize};

use crate::effect_sizes::scale_pow2;
use crate::one_way::rm_one_way_anova_with_scale;
use crate::results::RmOneWayAnovaResult;
use curvebook_stats_core::common::{paired_diffs_vary_only_by_rounding, t_crit_two_sided, validate_finite_slice, values_equal_within_rounding};
use curvebook_stats_core::error::StatsError;

/// Technical replicate measurements for one experimental run (block) across all conditions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunBlockInput {
    /// Human-readable run / block label (e.g. `"Day 1"`).
    pub run_label: String,
    /// Technical replicates per condition (`len == condition_labels.len()`); an empty inner `Vec`
    /// marks a missing condition for this run.
    pub condition_replicates: Vec<Vec<f64>>,
}

/// Pooled within-run contrast and individual per-run contrasts for one condition against a
/// reference condition (e.g. Drug vs. Control; Lew 2007).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunBlockedContrast {
    /// Condition column index (`!= reference_condition`).
    pub condition_index: usize,
    /// Condition display label.
    pub condition_label: String,
    /// Reference (control) condition display label.
    pub reference_label: String,
    /// Pooled within-run mean difference `mean_r(y_{r,c} - y_{r,ref})`.
    pub pooled_estimate: f64,
    /// Randomized-block standard error `sqrt(2 * MS_residual / n_runs)` on `df_block`.
    pub se_block: f64,
    /// Randomized-block residual degrees of freedom `(n_runs - 1) * (k - 1)`.
    pub df_block: f64,
    /// Two-sided `t(df_block)` confidence interval for `pooled_estimate` at configured `ConfidenceLevel`.
    pub ci_block: (f64, f64),
    /// Two-sided *P* value testing `H0: pooled_estimate = 0` on `df_block`.
    pub p_value_block: f64,
    /// Contrast-specific paired standard error `sd(d_{r,c}) / sqrt(n_runs)` on `df_paired = n_runs - 1` (no sphericity assumption).
    pub se_paired: f64,
    /// Paired-contrast degrees of freedom `n_runs - 1`.
    pub df_paired: f64,
    /// Two-sided `t(n_runs - 1)` confidence interval using contrast-specific `se_paired`.
    pub ci_paired: (f64, f64),
    /// Individual run contrasts `(run_label, y_{r,c} - y_{r,ref})` in contributing-run order.
    pub run_contrasts: Vec<(String, f64)>,
}

/// Complete output of a run-blocked comparison across `n_runs >= 2` complete blocks and `k >= 2`
/// conditions (`SP3.6`; Lew 2007; Zar 2010, ch. 12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunBlockedComparisonResult {
    /// Ordered condition labels (`len == k`).
    pub condition_labels: Vec<String>,
    /// Index of the reference condition (`< k`).
    pub reference_condition: usize,
    /// Labels of complete runs that contributed to the pooled estimate (`len == n_runs`).
    pub contributing_runs: Vec<String>,
    /// Labels of incomplete runs omitted because at least one condition had no finite replicates.
    pub omitted_runs: Vec<String>,
    /// Number of independent experimental runs contributing to inference (`n_runs >= 2`).
    pub n_runs: usize,
    /// Total count of technical replicate observations summarized across contributing runs.
    pub technical_replicates_total: usize,
    /// Summarized one-value-per-run-and-condition matrix (`n_runs x k`).
    pub run_cell_means: Vec<Vec<f64>>,
    /// Randomized-block one-way ANOVA on `run_cell_means` (retaining the run block unconditionally).
    pub anova: RmOneWayAnovaResult,
    /// Within-run contrasts for each non-reference condition against `reference_condition`.
    pub contrasts: Vec<RunBlockedContrast>,
}

/// Fit a run-blocked comparison summarizing technical replicates to one mean per `(run, condition)`
/// cell, fitting randomized-block ANOVA across complete runs, and reporting individual run
/// contrasts beside each pooled within-run contrast and confidence interval (Lew 2007; Lazic et al.
/// 2018; Zar 2010, ch. 12).
pub fn run_blocked_comparison(
    condition_labels: &[String],
    runs: &[RunBlockInput],
    reference_condition: usize,
    confidence: ConfidenceLevel,
) -> Result<RunBlockedComparisonResult, StatsError> {
    let k = condition_labels.len();
    if k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "run-blocked conditions", required: 2, actual: k });
    }
    if reference_condition >= k {
        return Err(StatsError::InvalidParameter { name: "reference_condition", value: reference_condition as f64 });
    }

    let mut contributing_runs = Vec::new();
    let mut omitted_runs = Vec::new();
    let mut run_cell_means = Vec::new();
    let mut technical_replicates_total = 0_usize;

    for run in runs {
        if run.condition_replicates.len() != k {
            return Err(StatsError::DimensionMismatch { expected: k, actual: run.condition_replicates.len() });
        }
        let mut cell_means = Vec::with_capacity(k);
        let mut complete = true;
        let mut run_rep_count = 0_usize;
        for reps in &run.condition_replicates {
            if reps.is_empty() {
                complete = false;
                break;
            }
            validate_finite_slice(reps)?;
            let m = SummaryMoments::from_slice(reps)?;
            cell_means.push(m.mean);
            run_rep_count += reps.len();
        }
        if complete {
            contributing_runs.push(run.run_label.clone());
            run_cell_means.push(cell_means);
            technical_replicates_total += run_rep_count;
        } else {
            omitted_runs.push(run.run_label.clone());
        }
    }

    let n_runs = run_cell_means.len();
    if n_runs < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "complete runs for run-blocked comparison", required: 2, actual: n_runs });
    }

    crate::effect_sizes::settle_constant_rows(&mut run_cell_means);
    let (anova, rm_scale) = rm_one_way_anova_with_scale(&run_cell_means)?;
    let n_runs_f = n_runs as f64;
    let se_block_s = (2.0 * rm_scale.mse_scaled / n_runs_f).sqrt();
    let se_block = scale_pow2(se_block_s, rm_scale.exp);
    let df_block = anova.df_residual;
    let t_block = t_crit_two_sided(confidence, df_block)?;
    let df_paired = (n_runs - 1) as f64;
    let t_paired = t_crit_two_sided(confidence, df_paired)?;

    let ref_label = condition_labels[reference_condition].clone();
    let ref_vals: Vec<f64> = run_cell_means.iter().map(|row| row[reference_condition]).collect();
    let mut contrasts = Vec::with_capacity(k - 1);
    for (c, cond_label) in condition_labels.iter().enumerate() {
        if c == reference_condition {
            continue;
        }
        let mut cond_vals = Vec::with_capacity(n_runs);
        let mut diffs = Vec::with_capacity(n_runs);
        let mut run_contrasts = Vec::with_capacity(n_runs);
        for (r, row) in run_cell_means.iter().enumerate() {
            let d = row[c] - row[reference_condition];
            cond_vals.push(row[c]);
            diffs.push(d);
            run_contrasts.push((contributing_runs[r].clone(), d));
        }
        let dm = SummaryMoments::from_slice(&diffs)?;
        let all_zero_diff = cond_vals.iter().zip(&ref_vals).all(|(&a, &b)| values_equal_within_rounding(a, b));
        let pooled_estimate = if all_zero_diff { 0.0 } else { dm.mean };
        let se_paired = if paired_diffs_vary_only_by_rounding(&cond_vals, &ref_vals, &diffs) { 0.0 } else { dm.sem().unwrap_or(0.0) };
        let ci_block = if se_block_s > 0.0 && se_block.is_finite() {
            (pooled_estimate - t_block * se_block, pooled_estimate + t_block * se_block)
        } else {
            (f64::NAN, f64::NAN)
        };
        let ci_paired = if se_paired > 0.0 && se_paired.is_finite() {
            (pooled_estimate - t_paired * se_paired, pooled_estimate + t_paired * se_paired)
        } else {
            (f64::NAN, f64::NAN)
        };
        let p_value_block = if se_block_s > 0.0 {
            let t_stat = scale_pow2(pooled_estimate, -rm_scale.exp) / se_block_s;
            student_t_two_sided_p(t_stat, df_block)?
        } else if pooled_estimate == 0.0 {
            1.0
        } else {
            f64::NAN
        };
        contrasts.push(RunBlockedContrast {
            condition_index: c,
            condition_label: cond_label.clone(),
            reference_label: ref_label.clone(),
            pooled_estimate,
            se_block,
            df_block,
            ci_block,
            p_value_block,
            se_paired,
            df_paired,
            ci_paired,
            run_contrasts,
        });
    }

    Ok(RunBlockedComparisonResult {
        condition_labels: condition_labels.to_vec(),
        reference_condition,
        contributing_runs,
        omitted_runs,
        n_runs,
        technical_replicates_total,
        run_cell_means,
        anova,
        contrasts,
    })
}
