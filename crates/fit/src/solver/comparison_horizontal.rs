//! Aggregation helper for horizontal-line null-model comparison reports (Burnham & Anderson 2002; Motulsky & Christopoulos 2004).

use curvebook_doc::{FitMethod, OutlierHandling, ParameterRule, ParameterScope, ReplicateFitMode, WeightingScheme};
use curvebook_fit_models::error::FitError;
use curvebook_fit_models::types::{DatasetSeries, HookContext};

use super::{
    HorizontalLineClassification, HorizontalLineComparisonReport, HorizontalLineDatasetDiagnostic, HorizontalLineModel, PrimaryHorizontalSummary,
    classify_vs_horizontal,
};
use crate::NonlinearFitResult;
use crate::solver::fit::fit_nonlinear;
use crate::solver::inference::fit_weighted_ss_scaled;
use crate::solver::results::SolverConfig;

pub(super) fn horizontal_null_solver_config(config: &SolverConfig) -> SolverConfig {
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

fn shared_horizontal_null_config(horiz_cfg: &SolverConfig) -> SolverConfig {
    let mut cfg = horiz_cfg.clone();
    cfg.parameter_rules.push(ParameterRule {
        name: String::from("Mean"),
        scope: ParameterScope::SharedGlobal,
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    });
    cfg
}

pub(super) fn compare_pooled_vs_horizontal(
    primary_fit: &NonlinearFitResult,
    active_datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
    horiz_cfg: &SolverConfig,
    alpha: f64,
) -> Result<HorizontalLineDatasetDiagnostic, FitError> {
    let null_model = HorizontalLineModel;
    let has_per_ds_constant =
        config.parameter_rules.iter().any(|r| matches!(r.scope, ParameterScope::PerDatasetConstant(_) | ParameterScope::ColumnTitleConstant));
    let all_free_shared = active_datasets.len() > 1
        && !has_per_ds_constant
        && !primary_fit.parameters.is_empty()
        && primary_fit.parameters.iter().all(|p| p.dataset_index.is_none());

    let horiz_fit = if all_free_shared {
        fit_nonlinear(&null_model, active_datasets, hooks, &shared_horizontal_null_config(horiz_cfg))?
    } else {
        let local_null = fit_nonlinear(&null_model, active_datasets, hooks, horiz_cfg)?;
        if active_datasets.len() > 1 && local_null.df <= primary_fit.df {
            let shared_null = fit_nonlinear(&null_model, active_datasets, hooks, &shared_horizontal_null_config(horiz_cfg))?;
            if shared_null.df > primary_fit.df { shared_null } else { local_null }
        } else {
            local_null
        }
    };

    let label = match active_datasets {
        [only] => only.label.clone(),
        _ => String::from("Pooled datasets"),
    };
    let ds_idx = active_datasets.first().map_or(0, |d| d.data_set_index);
    let mut entry = classify_vs_horizontal(
        PrimaryHorizontalSummary {
            data_set_index: ds_idx,
            label,
            primary_ambiguous: primary_fit.covariance.ambiguous
                || matches!(primary_fit.identifiability, curvebook_fit_models::error::FitIdentifiability::Ambiguous { .. }),
            primary_ss: primary_fit.weighted_ss,
            primary_ss_scaled: fit_weighted_ss_scaled(primary_fit),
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

    if horiz_fit.parameters.len() > 1 {
        let mut finite_sum = 0.0_f64;
        let mut finite_count = 0_usize;
        let mut means_desc = Vec::with_capacity(horiz_fit.parameters.len());
        for p in &horiz_fit.parameters {
            if p.estimate.is_finite() {
                finite_sum += p.estimate;
                finite_count += 1;
            }
            let ds_label = p
                .dataset_index
                .and_then(|idx| active_datasets.iter().find(|d| d.data_set_index == idx).map(|d| d.label.as_str()))
                .unwrap_or("dataset");
            means_desc.push(format!("{ds_label} = {:.4}", p.estimate));
        }
        if finite_count > 0 {
            entry.horizontal_mean = finite_sum / (finite_count as f64);
        }
        entry.summary = format!("{} [per-dataset means: {}]", entry.summary, means_desc.join(", "));
    }
    Ok(entry)
}

pub(super) fn finalize_horizontal_line_report(
    primary_fit: &NonlinearFitResult,
    per_dataset: Vec<HorizontalLineDatasetDiagnostic>,
    alpha: f64,
) -> HorizontalLineComparisonReport {
    if let [only] = per_dataset.as_slice() {
        return HorizontalLineComparisonReport {
            equation_id: primary_fit.equation_id.clone(),
            equation_name: primary_fit.equation_name.clone(),
            overall_classification: only.classification,
            overall_summary: only.summary.clone(),
            p_value: only.p_value,
            delta_aicc: only.delta_aicc,
            per_dataset,
        };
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
    let not_testable_labels: Vec<&str> =
        per_dataset.iter().filter(|d| d.classification == HorizontalLineClassification::NotTestable).map(|d| d.label.as_str()).collect();

    let (overall_classification, overall_summary) = if !not_converged_labels.is_empty() && not_converged_labels.len() == per_dataset.len() {
        (
            HorizontalLineClassification::PrimaryFitDidNotConverge,
            format!("Primary nonlinear fit did not converge in all {} datasets ({})", not_converged_labels.len(), not_converged_labels.join(", ")),
        )
    } else if !not_testable_labels.is_empty() && not_testable_labels.len() == per_dataset.len() {
        (
            HorizontalLineClassification::NotTestable,
            format!("Horizontal-line comparison not testable in all {} datasets ({})", not_testable_labels.len(), not_testable_labels.join(", ")),
        )
    } else if !flat_labels.is_empty()
        && partial_labels.is_empty()
        && not_converged_labels.is_empty()
        && not_testable_labels.is_empty()
        && flat_labels.len() == per_dataset.len()
    {
        (
            HorizontalLineClassification::NotDistinguishableFromHorizontalLine,
            format!("Not distinguishable from horizontal line in all {} datasets ({})", flat_labels.len(), flat_labels.join(", ")),
        )
    } else if !flat_labels.is_empty() || !partial_labels.is_empty() || !not_converged_labels.is_empty() || !not_testable_labels.is_empty() {
        let mut parts = Vec::new();
        if !not_converged_labels.is_empty() {
            parts.push(format!("Primary fit did not converge in {} dataset(s) ({})", not_converged_labels.len(), not_converged_labels.join(", ")));
        }
        if !not_testable_labels.is_empty() {
            parts.push(format!(
                "Horizontal-line comparison not testable in {} dataset(s) ({})",
                not_testable_labels.len(),
                not_testable_labels.join(", ")
            ));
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
        } else if !not_converged_labels.is_empty() {
            HorizontalLineClassification::PrimaryFitDidNotConverge
        } else {
            HorizontalLineClassification::NotTestable
        };
        (overall, parts.join("; "))
    } else {
        (
            HorizontalLineClassification::DistinctFromHorizontalLine,
            format!("All {} datasets significantly outperform a horizontal line (P < {alpha:.2})", per_dataset.len()),
        )
    };

    let (p_value, delta_aicc) = match per_dataset.as_slice() {
        [only] => (only.p_value, only.delta_aicc),
        _ => (None, None),
    };

    HorizontalLineComparisonReport {
        equation_id: primary_fit.equation_id.clone(),
        equation_name: primary_fit.equation_name.clone(),
        per_dataset,
        overall_classification,
        overall_summary,
        p_value,
        delta_aicc,
    }
}
