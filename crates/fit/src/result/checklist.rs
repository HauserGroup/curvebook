//! Plain-language diagnostic checklist assembly for nonlinear fits.
//!
//! Reference: Ratkowsky, D. A. (1990). *Handbook of Nonlinear Regression Models*. Marcel Dekker.

use curvebook_doc::{
    ChecklistItem, ChecklistStatus, DataSheet, DatasetFitPrecision, FitPrecisionClass, NonlinearFitSpec, OutlierHandling, ResultSheet,
    TableArchetype, WeightingScheme,
};
use curvebook_math::format_adaptive_scalar;

pub(super) use super::sebaugh::{append_effective_dose_definition_check, append_sebaugh_plateau_checks};
use super::tabs::{dataset_display_names, dataset_failure_short_status};
use super::{collect_boundary_hits, format_p_eq_or_lt, format_percent_label, summarize_active_constraints};
use crate::solver::{FittedDatasetResult, NonlinearFitResult};
use curvebook_fit_models::error::{FitIdentifiability, FitStatus, ParameterNote};

pub(super) fn expand_row_outlier_subcolumns(sheet: &DataSheet, col: usize, row: usize) -> Vec<usize> {
    let subcols: Vec<usize> = match &sheet.archetype {
        TableArchetype::Xy(xy) => xy
            .data_sets
            .get(col)
            .and_then(|ds| ds.cells.get(row))
            .map(|row_cells| row_cells.iter().enumerate().filter_map(|(s, c)| c.active_number().map(|_| s)).collect())
            .unwrap_or_default(),
        TableArchetype::Grouped(g) => g
            .data_sets
            .get(col)
            .and_then(|ds| ds.cells.get(row))
            .map(|row_cells| row_cells.iter().enumerate().filter_map(|(s, c)| c.active_number().map(|_| s)).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    if subcols.is_empty() { vec![0] } else { subcols }
}

/// Compare fitted dose–response midpoints to each dataset's observed X extent. Use the
/// parameter in the equation's own X scale. See Sebaugh (2011), Pharmaceutical Statistics
/// 10:128–134, doi:10.1002/pst.426, for the importance of concentration coverage.
pub(super) fn append_midpoint_extrapolation_checks(result: &mut ResultSheet, fit: &NonlinearFitResult) {
    if !fit.status.is_converged_or_ambiguous() && !fit.has_partial_independent_convergence() {
        return;
    }
    let ds_names = dataset_display_names(fit);
    for param in &fit.parameters {
        if !matches!(param.name.as_str(), "EC50" | "IC50" | "LogEC50" | "LogIC50") || !param.estimate.is_finite() {
            continue;
        }
        for ds in
            fit.datasets.iter().filter(|ds| ds.is_converged_or_ambiguous() && param.dataset_index.is_none_or(|index| index == ds.data_set_index))
        {
            let Some((min, max)) = ds.observed_x_range else {
                continue;
            };
            if (min..=max).contains(&param.estimate) {
                continue;
            }
            let ds_name = ds_names.get(&ds.data_set_index).cloned().unwrap_or_else(|| format!("DS{}", ds.data_set_index + 1));
            result.checklist.push(ChecklistItem {
                assumption: format!("{} outside observed X range ({ds_name})", param.name),
                status: ChecklistStatus::Warn,
                diagnostic_metric: Some(format!("{} = {}, observed X [{min}, {max}]", param.name, param.estimate)),
                explanation: format!("The fitted {} estimate lies outside the X range of observations used for this dataset.", param.name),
                remediation: None,
            });
        }
    }
}

fn solver_convergence_item(fit: &NonlinearFitResult) -> Option<ChecklistItem> {
    if fit.status.is_converged_or_ambiguous() || fit.status == FitStatus::NotFitted {
        return None;
    }
    if fit.datasets.len() > 1 {
        let ds_names = dataset_display_names(fit);
        let failed: Vec<(String, &FittedDatasetResult)> = fit
            .datasets
            .iter()
            .filter(|ds| !ds.is_converged_or_ambiguous())
            .map(|ds| (ds_names.get(&ds.data_set_index).cloned().unwrap_or_else(|| ds.label.clone()), ds))
            .collect();
        if !failed.is_empty() {
            let names: Vec<&str> = failed.iter().map(|(n, _)| n.as_str()).collect();
            let details: Vec<String> = failed
                .iter()
                .map(|(name, ds)| {
                    let short = dataset_failure_short_status(ds);
                    match ds.failure_reason.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        Some(reason) => format!("{name}: {short} — {reason}"),
                        None => format!("{name}: {short}"),
                    }
                })
                .collect();
            let total = fit.datasets.len();
            let prefix = if failed.len() == total {
                format!("Did not converge in all {total} datasets ({}).", names.join(", "))
            } else {
                format!("Did not converge in {} of {total} datasets ({}).", failed.len(), names.join(", "))
            };
            return Some(ChecklistItem {
                assumption: "Solver convergence".to_owned(),
                status: ChecklistStatus::Violated,
                diagnostic_metric: Some(format!("{} of {total} datasets ({})", failed.len(), names.join(", "))),
                explanation: format!("{prefix} {}", details.join("; ")),
                remediation: None,
            });
        }
    }
    let explanation = match fit.status {
        FitStatus::HitMaxIters => format!(
            "The nonlinear solver stopped after reaching the maximum iteration limit ({}) before satisfying convergence tolerances.",
            fit.iterations
        ),
        FitStatus::Diverged => "The nonlinear solver diverged or stalled before reaching a stationary minimum.".to_owned(),
        FitStatus::BadInitialValues => "Initial parameter values failed to evaluate inside the valid model domain.".to_owned(),
        FitStatus::ImpossibleWeights => "Observation weights were non-finite, zero, or incompatible with the data.".to_owned(),
        FitStatus::InsufficientData => "Dataset contained fewer active observations than required to fit the model.".to_owned(),
        FitStatus::Converged | FitStatus::Ambiguous | FitStatus::NotFitted => return None,
    };
    Some(ChecklistItem {
        assumption: "Solver convergence".to_owned(),
        status: ChecklistStatus::Violated,
        diagnostic_metric: Some(format!("{:?} (iterations: {})", fit.status, fit.iterations)),
        explanation,
        remediation: None,
    })
}

fn ambiguous_multi_dataset_checklist_item(fit: &NonlinearFitResult, reasons: &[String]) -> ChecklistItem {
    let ds_names = dataset_display_names(fit);
    let mut failing_names: Vec<String> = Vec::new();
    for ds in &fit.datasets {
        if !ds.is_converged_or_ambiguous() && !matches!(ds.identifiability, FitIdentifiability::Ambiguous { .. }) {
            continue;
        }
        let ds_has_unstable = fit.parameters.iter().any(|p| {
            p.dataset_index == Some(ds.data_set_index) && (p.notes.contains(&ParameterNote::Unstable) || p.notes.contains(&ParameterNote::Ambiguous))
        });
        if ds.ambiguous || matches!(ds.identifiability, FitIdentifiability::Ambiguous { .. }) || ds.status == FitStatus::Ambiguous || ds_has_unstable
        {
            let name = ds_names.get(&ds.data_set_index).cloned().unwrap_or_else(|| ds.label.clone());
            if !failing_names.contains(&name) {
                failing_names.push(name);
            }
        }
    }
    let prefix = if failing_names.is_empty() {
        String::from("Ambiguous / unbounded fit detected.")
    } else {
        format!("Ambiguous / unbounded fits in {} of {} datasets ({}).", failing_names.len(), fit.datasets.len(), failing_names.join(", "))
    };
    let metric =
        (!failing_names.is_empty()).then(|| format!("{} of {} datasets ({})", failing_names.len(), fit.datasets.len(), failing_names.join(", ")));
    let joined_reasons = reasons.join(" ");
    ChecklistItem {
        assumption: "Parameter identifiability (Ambiguous)".to_owned(),
        status: ChecklistStatus::Violated,
        diagnostic_metric: metric,
        explanation: if joined_reasons.is_empty() { prefix } else { format!("{prefix} {joined_reasons}") },
        remediation: None,
    }
}

fn parameter_identifiability_checklist_items(fit: &NonlinearFitResult, is_robust: bool) -> Vec<ChecklistItem> {
    if is_robust {
        return vec![ChecklistItem {
            assumption: "Parameter identifiability & asymptotic SEs".to_owned(),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some("NotApplicableInRobustMode".to_owned()),
            explanation: "Asymptotic standard errors, confidence intervals, covariance matrices, confidence bands, and F/AICc comparisons are omitted in Robust (Cauchy) regression.".to_owned(),
            remediation: None,
        }];
    }
    if let FitIdentifiability::Ambiguous { reasons } = &fit.identifiability {
        let ds_names = dataset_display_names(fit);
        if fit.datasets.len() > 1 {
            return vec![ambiguous_multi_dataset_checklist_item(fit, reasons)];
        }
        return reasons
            .iter()
            .map(|reason| ChecklistItem {
                assumption: "Parameter identifiability (Ambiguous)".to_owned(),
                status: ChecklistStatus::Violated,
                diagnostic_metric: fit.datasets.first().map(|d| ds_names.get(&d.data_set_index).cloned().unwrap_or_else(|| d.label.clone())),
                explanation: reason.clone(),
                remediation: None,
            })
            .collect();
    }
    let partial = fit.has_partial_independent_convergence();
    let item = if fit.status == FitStatus::Ambiguous || fit.covariance.ambiguous {
        if fit.datasets.len() > 1 {
            return vec![ambiguous_multi_dataset_checklist_item(fit, &[String::from("One or more parameters are redundant or unidentifiable.")])];
        }
        let mut explanation = "Fit is ambiguous; one or more parameters are redundant or unidentifiable.".to_owned();
        if crate::solver::poly::raw_polynomial_degree(&fit.equation_id).is_some() {
            explanation.push_str(
                " On offset X ranges, a raw polynomial basis can become collinear and ill-conditioned, making parameters unidentifiable and causing confidence intervals to be omitted.",
            );
        }
        ChecklistItem {
            assumption: "Parameter identifiability".to_owned(),
            status: ChecklistStatus::Violated,
            diagnostic_metric: Some("Dependency > 0.9999 or rank-deficient Jacobian".to_owned()),
            explanation,
            remediation: None,
        }
    } else if !fit.status.is_converged_or_ambiguous() && !partial {
        ChecklistItem {
            assumption: "Parameter identifiability".to_owned(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some("Not assessed (unconverged)".to_owned()),
            explanation: "Parameter identifiability was not assessed because the nonlinear solver did not converge.".to_owned(),
            remediation: None,
        }
    } else if fit.parameters.iter().any(|p| p.dependency.is_finite() && p.dependency > 0.99) {
        ChecklistItem {
            assumption: "Multicollinearity (Dependency)".to_owned(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some("Dependency > 0.99".to_owned()),
            explanation: "Strong correlation among parameters may widen confidence intervals.".to_owned(),
            remediation: None,
        }
    } else if (fit.identifiability == FitIdentifiability::Identifiable && fit.status == FitStatus::Converged)
        || (partial
            && fit
                .datasets
                .iter()
                .filter(|ds| ds.is_converged_or_ambiguous() && ds.k_free > 0)
                .all(|ds| ds.identifiability == FitIdentifiability::Identifiable)
            && fit.datasets.iter().any(|ds| ds.is_converged_or_ambiguous() && ds.identifiability == FitIdentifiability::Identifiable))
    {
        ChecklistItem {
            assumption: "Parameter identifiability".to_owned(),
            status: ChecklistStatus::Info,
            diagnostic_metric: None,
            explanation: if partial {
                "No identifiability problem was detected for the free parameters in converged datasets.".to_owned()
            } else {
                "No identifiability problem was detected for the free parameters.".to_owned()
            },
            remediation: None,
        }
    } else {
        ChecklistItem {
            assumption: "Parameter identifiability".to_owned(),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some("Not assessed".to_owned()),
            explanation: if fit.parameters.is_empty() {
                "No free parameters were fitted; identifiability diagnostics are not applicable.".to_owned()
            } else {
                "Parameter identifiability checks were not run for this fit (choose Unstable or Ambiguous under Output \u{203a} Advanced in Parameters to assess).".to_owned()
            },
            remediation: None,
        }
    };
    vec![item]
}

pub(super) fn append_nonlinear_checklist(result: &mut ResultSheet, fit: &NonlinearFitResult, nl_spec: &NonlinearFitSpec, is_robust: bool) {
    if nl_spec.plot_function_only || fit.status == FitStatus::NotFitted {
        result.checklist.push(ChecklistItem {
            assumption: "Curve plotted without fitting".to_owned(),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(String::from("Not fitted")),
            explanation: String::from(
                "Curve was evaluated directly from entered or initial parameter values without running a regression fit; goodness-of-fit statistics and parameter inference are omitted.",
            ),
            remediation: None,
        });
        return;
    }
    if let Some(conv_item) = solver_convergence_item(fit) {
        result.checklist.push(conv_item);
    }
    result.checklist.extend(parameter_identifiability_checklist_items(fit, is_robust));

    let active_constraints = summarize_active_constraints(nl_spec);
    let boundary_hits = collect_boundary_hits(fit);
    if !boundary_hits.is_empty() {
        let hit_labels: Vec<String> = boundary_hits.iter().map(|h| h.display_label.clone()).collect();
        let hit_phrases: Vec<String> = boundary_hits.iter().map(|h| format!("{} ({})", h.display_label, h.bound_kind_phrase())).collect();
        let constraint_clause =
            if active_constraints.is_empty() { String::new() } else { format!(" Active constraints: {}.", active_constraints.clauses.join("; ")) };
        result.checklist.push(ChecklistItem {
            assumption: "Constraint boundary reached".to_owned(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(hit_labels.join(", ")),
            explanation: format!(
                "{} converged onto its configured bound.{constraint_clause} One-sided or open profile-likelihood confidence bounds on boundary-pinned parameters reflect the active constraint rather than model unidentifiability.",
                hit_phrases.join(", ")
            ),
            remediation: None,
        });
    } else if !active_constraints.is_empty() {
        result.checklist.push(ChecklistItem {
            assumption: "Active parameter constraints".to_owned(),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(format!("{} active", active_constraints.count)),
            explanation: format!("Active parameter constraints applied: {}.", active_constraints.clauses.join("; ")),
            remediation: None,
        });
    }

    if nl_spec.outlier_handling != OutlierHandling::None && nl_spec.effective_outlier_handling() == OutlierHandling::None {
        result.checklist.push(ChecklistItem {
            assumption: "ROUT outlier handling".to_owned(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("Requested {:?} with {:?}", nl_spec.outlier_handling, nl_spec.method)),
            explanation: format!(
                "ROUT outlier handling ({:?}) applies only to Gaussian least-squares fits and was not performed under {:?}; all active observations were retained. Switch fit method to LeastSquares or RoutOutlierElimination to apply ROUT outlier handling.",
                nl_spec.outlier_handling, nl_spec.method
            ),
            remediation: None,
        });
    }

    if !is_robust && fit.is_predicted_y_irls_withheld() {
        result.checklist.push(ChecklistItem {
            assumption: "Goodness of Fit — Gaussian likelihood criteria (Predicted-Y IRLS)".to_owned(),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(fit.likelihood_criteria_availability.status_code().to_owned()),
            explanation: "Fixed-weight Predicted-Y IRLS (Carroll & Ruppert 1988) reports valid GLS parameter estimates and asymptotic SEs/CIs, but does not in general maximize the prediction-dependent Gaussian log-likelihood. Gaussian AICc, BIC, and F/AICc/LRT model comparisons are withheld; switch weighting source to ObservedY or use unweighted least squares when Gaussian likelihood criteria or model comparisons are required.".to_owned(),
            remediation: None,
        });
    }

    if !is_robust
        && let Some(max_g1) = fit
            .parameters
            .iter()
            .filter(|p| {
                p.dataset_index
                    .and_then(|idx| fit.datasets.iter().find(|d| d.data_set_index == idx))
                    .map_or(fit.status.is_converged_or_ambiguous(), FittedDatasetResult::is_converged_or_ambiguous)
            })
            .map(|p| p.hougaard_g1.abs())
            .filter(|v| v.is_finite())
            .reduce(f64::max)
        && max_g1 > 1.0
    {
        result.checklist.push(ChecklistItem {
            assumption: "Hougaard's skewness (nonlinearity)".to_owned(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("max |g1| = {max_g1:.3}")),
            explanation: "Strong parameter nonlinearity (|g1| > 1); symmetric asymptotic CIs may be inaccurate compared with profile-likelihood CIs."
                .to_owned(),
            remediation: None,
        });
    }

    crate::diagnostics::append_curvature_checklist_items(result, fit, &dataset_display_names(fit), is_robust);

    append_residual_diagnostic_checks(result, fit, nl_spec);
}

fn append_residual_diagnostic_checks(result: &mut ResultSheet, fit: &NonlinearFitResult, nl_spec: &NonlinearFitSpec) {
    if fit.datasets.len() > 1 {
        let ds_names = dataset_display_names(fit);
        for ds in &fit.datasets {
            if !ds.is_converged_or_ambiguous() {
                continue;
            }
            if let Some(ds_runs) = &ds.runs_test {
                let ds_name = ds_names.get(&ds.data_set_index).cloned().unwrap_or_else(|| format!("DS{}", ds.data_set_index + 1));
                result.checklist.push(ChecklistItem {
                    assumption: format!("Runs test for systematic deviation ({ds_name})"),
                    status: if ds_runs.deviates_significantly { ChecklistStatus::Warn } else { ChecklistStatus::Info },
                    diagnostic_metric: Some(format!("{}, runs = {}", format_p_eq_or_lt(ds_runs.p_too_few_runs), ds_runs.runs)),
                    explanation: if ds_runs.deviates_significantly {
                        "Residuals show non-random runs along X within this dataset.".to_owned()
                    } else {
                        "The runs test did not detect systematic deviation from the fitted curve within this dataset; this does not confirm the model.".to_owned()
                    },
                    remediation: None,
                });
            }
        }
    }

    if let Some(runs) = &fit.runs_test {
        let assumption = if fit.datasets.len() > 1 {
            "Runs test for systematic deviation (combined across datasets)".to_owned()
        } else {
            "Runs test for systematic deviation".to_owned()
        };
        result.checklist.push(ChecklistItem {
            assumption,
            status: if runs.deviates_significantly { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            diagnostic_metric: Some(format!("{}, runs = {}", format_p_eq_or_lt(runs.p_too_few_runs), runs.runs)),
            explanation: if runs.deviates_significantly {
                "Residuals show non-random runs along X.".to_owned()
            } else {
                "The runs test did not detect systematic deviation from the fitted curve; this does not confirm the model.".to_owned()
            },
            remediation: None,
        });
    }

    for norm in [&fit.normality, &fit.normality_anderson_darling, &fit.normality_lilliefors_ks].into_iter().flatten() {
        result.checklist.push(ChecklistItem {
            assumption: format!("Normality of residuals ({})", norm.test_name),
            status: if norm.passed { ChecklistStatus::Info } else { ChecklistStatus::Warn },
            diagnostic_metric: Some(format!("stat = {}, {}", format_adaptive_scalar(norm.statistic, 4), format_p_eq_or_lt(norm.p_value))),
            explanation: if norm.passed {
                "The test did not detect a departure from normality; this does not confirm that the residuals are normally distributed.".to_owned()
            } else {
                "Residuals depart significantly from Gaussian normality.".to_owned()
            },
            remediation: None,
        });
    }

    if let Some(homo) = &fit.homoscedasticity {
        let explanation = if homo.homoscedastic {
            "The test did not detect a trend in residual magnitude with fitted response; this does not confirm equal variance.".to_owned()
        } else if nl_spec.weighting == WeightingScheme::None {
            "Residual magnitude varies systematically with fitted response (heteroscedasticity); unweighted least-squares SEs and confidence intervals may be inaccurate.".to_owned()
        } else {
            "Residual magnitude still varies systematically with fitted response under the configured weighting; least-squares SEs and confidence intervals may be inaccurate.".to_owned()
        };
        result.checklist.push(ChecklistItem {
            assumption: "Homoscedasticity (Spearman rank |residual| vs Y_hat)".to_owned(),
            status: if homo.homoscedastic { ChecklistStatus::Info } else { ChecklistStatus::Warn },
            diagnostic_metric: Some(format!("rho = {}, {}", format_adaptive_scalar(homo.spearman_rho, 4), format_p_eq_or_lt(homo.p_value))),
            explanation,
            remediation: None,
        });
    }

    if let Some(lof) = &fit.lack_of_fit {
        result.checklist.push(ChecklistItem {
            assumption: "Replicates test for lack of fit".to_owned(),
            status: if lof.significant_lack_of_fit { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            diagnostic_metric: Some(format!("F = {}, {}", format_adaptive_scalar(lof.f_stat, 4), format_p_eq_or_lt(lof.p_value))),
            explanation: if lof.significant_lack_of_fit {
                "Model deviates significantly beyond pure replicate error.".to_owned()
            } else {
                "The test did not detect lack of fit beyond pure replicate error; this does not confirm the model.".to_owned()
            },
            remediation: None,
        });
    }

    if let Some(rout) = &fit.rout {
        let q_label = format_percent_label(rout.q_threshold_percent);
        let eliminated = nl_spec.effective_outlier_handling() == OutlierHandling::Eliminate && fit.n_outliers_excluded > 0;
        let explanation = if eliminated {
            format!(
                "{} outlier(s) identified and excluded before least-squares refit. Post-selection SEs and confidence intervals are conditional on the retained data and may understate uncertainty because excluded points were selected from the same residuals.",
                fit.n_outliers_excluded
            )
        } else if fit.n_outliers_excluded == 0 && !rout.outlier_indices.is_empty() {
            format!("{} outlier(s) identified and counted (retained in least-squares fit).", rout.outlier_indices.len())
        } else {
            format!("{} outlier(s) identified; all active observations were retained in the least-squares fit.", rout.outlier_indices.len())
        };
        result.checklist.push(ChecklistItem {
            assumption: "ROUT outlier detection".to_owned(),
            status: if eliminated { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            diagnostic_metric: Some(format!(
                "Q = {q_label}%, RSDR = {}, outliers = {}",
                format_adaptive_scalar(rout.rsdr, 6),
                rout.outlier_indices.len()
            )),
            explanation,
            remediation: None,
        });
    }
}

/// Scale-invariant relative-residual-RMS check identifying very tight but non-exact fits (`F6`),
/// consistent with `is_rounding_dust_residuals`'s `64 * f64::EPSILON * ref_rms` exact floor.
fn is_near_exact_relative_rms(residuals: impl Iterator<Item = f64>, observed_y: impl Iterator<Item = f64>, n_hint: usize) -> bool {
    let n_f = n_hint.max(1) as f64;
    let (res_sc, res_ssq) = curvebook_math::sum::scaled_sum_squares(residuals);
    let (ref_sc, ref_ssq) = curvebook_math::sum::scaled_sum_squares(observed_y);
    let res_rms = if res_sc.is_finite() && res_sc > 0.0 { res_sc * (res_ssq / n_f).sqrt() } else { 0.0 };
    let ref_rms = if ref_sc.is_finite() && ref_sc > 0.0 { ref_sc * (ref_ssq / n_f).sqrt() } else { 0.0 };
    res_rms > 0.0 && ref_rms > 0.0 && res_rms <= 1e-3 * ref_rms
}

/// Classify a fitted nonlinear dataset using the R39.30 source checks (`SC-A4.6`, `SC-A4.4`),
/// returning the primary [`FitPrecisionClass`] plus any co-occurring secondary facets (`F5`).
/// Never labels `df == 0` alone as exact or perfect; uses global `fit.df`/`fit.n_obs < fit.k_free`
/// for shared fits and unrounded `effective_df`/`effective_k_free` for independent fits (`F8`).
pub(super) fn classify_nonlinear_dataset_precision(
    fit: &NonlinearFitResult,
    ds: &FittedDatasetResult,
    is_robust: bool,
    is_plot_only: bool,
) -> Option<DatasetFitPrecision> {
    if is_plot_only || ds.status == FitStatus::NotFitted {
        return None;
    }
    let has_bound_hit = fit.parameters.iter().any(|p| {
        p.dataset_index.is_none_or(|d| d == ds.data_set_index)
            && (p.notes.contains(&ParameterNote::HitLowerBound) || p.notes.contains(&ParameterNote::HitUpperBound))
    });
    let has_ambig_or_unstable_param = fit.parameters.iter().any(|p| {
        p.dataset_index.is_none_or(|d| d == ds.data_set_index)
            && (p.notes.contains(&ParameterNote::Ambiguous) || p.notes.contains(&ParameterNote::Unstable))
    });
    let is_underdetermined = if fit.has_shared_parameters {
        ds.status == FitStatus::InsufficientData || fit.n_obs < fit.k_free
    } else if let Some(eff_k) = ds.effective_k_free {
        ds.status == FitStatus::InsufficientData || (ds.n_obs as f64) + 1e-12 < eff_k
    } else {
        ds.status == FitStatus::InsufficientData || ds.n_obs < ds.k_free
    };
    let is_saturated_zero_df = if fit.has_shared_parameters {
        fit.df == 0
    } else if let Some(eff_df) = ds.effective_df {
        eff_df <= 1e-12
    } else {
        ds.df == 0
    };
    let is_ambig = ds.ambiguous || ds.status == FitStatus::Ambiguous || has_ambig_or_unstable_param;
    let is_exact = ds.exact_zero_var && !is_saturated_zero_df && !is_underdetermined;
    let is_near_exact = ds.status == FitStatus::Converged
        && !is_exact
        && !is_saturated_zero_df
        && !is_underdetermined
        && is_near_exact_relative_rms(
            ds.residuals.iter().copied(),
            ds.y_hat.iter().zip(ds.residuals.iter()).map(|(&yh, &r)| yh + r),
            ds.residuals.len(),
        );

    let mut facets = Vec::new();
    if is_underdetermined {
        facets.push(FitPrecisionClass::Underdetermined);
    }
    if is_robust {
        facets.push(FitPrecisionClass::Robust);
    }
    if is_ambig {
        facets.push(FitPrecisionClass::Ambiguous);
    }
    if !is_underdetermined && is_saturated_zero_df {
        facets.push(FitPrecisionClass::SaturatedZeroDf);
    }
    if is_exact {
        facets.push(FitPrecisionClass::ExactZeroResidual);
    }
    if has_bound_hit {
        facets.push(FitPrecisionClass::BoundActive);
    }
    if facets.is_empty() && ds.status == FitStatus::Converged {
        facets.push(if is_near_exact { FitPrecisionClass::NearExactNoisy } else { FitPrecisionClass::PositiveDf });
    }
    let mut iter = facets.into_iter();
    let primary = iter.next()?;
    Some(DatasetFitPrecision::with_secondary(ds.data_set_index, primary, iter.collect()))
}

/// Persist [`DatasetFitPrecision`] per dataset on `result` and emit matching footnotes and an
/// `Info` checklist disclosure when any dataset is non-standard or suppresses bands.
pub(super) fn append_fit_precision_classes_and_disclosure(result: &mut ResultSheet, fit: &NonlinearFitResult, is_robust: bool, is_plot_only: bool) {
    if is_plot_only {
        return;
    }
    let ds_names = dataset_display_names(fit);
    let mut notes = Vec::new();
    for ds in &fit.datasets {
        let Some(entry) = classify_nonlinear_dataset_precision(fit, ds, is_robust, is_plot_only) else {
            continue;
        };
        let mut ds_parts = Vec::new();
        for c in entry.all_classes() {
            if let Some(reason) = c.band_suppression_reason() {
                ds_parts.push(format!("{} — {reason}", c.label()));
            } else if c == FitPrecisionClass::NearExactNoisy {
                ds_parts.push(format!("{} — small non-zero residual variance preserved supported SE, CIs, and bands", c.label()));
            }
        }
        if !ds_parts.is_empty() {
            let name = ds_names.get(&ds.data_set_index).cloned().unwrap_or_else(|| format!("DS{}", ds.data_set_index + 1));
            notes.push(format!("{name}: {}.", ds_parts.join("; ")));
        }
        result.fit_precision_classes.push(entry);
    }
    if notes.is_empty() {
        return;
    }
    let summary = notes.join(" ");
    if let Some(tab) = result.tabs.iter_mut().find(|t| t.id == "nonlinear_parameters") {
        tab.footnotes.push(format!("Fit precision classification: {summary}"));
    }
    result.checklist.push(ChecklistItem {
        assumption: "Fit precision and uncertainty eligibility".to_owned(),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(format!("{} dataset(s) noted", notes.len())),
        explanation: summary,
        remediation: None,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::{SolverConfig, fit_nonlinear};
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    #[test]
    fn ambiguous_raw_polynomial_identifiability_states_consequence_without_prescribing_model() {
        let model = get_builtin_model("polynomial_2").unwrap();
        let ds = vec![DatasetSeries {
            data_set_index: 0,
            label: "Series A".to_owned(),
            points: vec![
                DataPoint::xy(1000.0, 1.0),
                DataPoint::xy(1001.0, 2.0),
                DataPoint::xy(1002.0, 5.0),
                DataPoint::xy(1003.0, 10.0),
                DataPoint::xy(1004.0, 17.0),
            ],
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        }];
        let mut fit = fit_nonlinear(model.as_ref(), &ds, &HookContext::default(), &SolverConfig::default()).unwrap();
        fit.status = FitStatus::Ambiguous;
        fit.identifiability = FitIdentifiability::Identifiable;
        fit.covariance.ambiguous = true;

        let items = parameter_identifiability_checklist_items(&fit, false);
        let item = items.iter().find(|c| c.assumption == "Parameter identifiability").unwrap();
        assert_eq!(item.status, ChecklistStatus::Violated);
        assert!(item.remediation.is_none());
        assert!(item.explanation.contains("collinear"), "expected factual basis-collinearity consequence: {}", item.explanation);
        assert!(
            !item.explanation.to_ascii_lowercase().contains("consider") && !item.explanation.contains("centered_poly"),
            "SP3.3 forbids recommending a replacement model: {}",
            item.explanation
        );
    }
}
