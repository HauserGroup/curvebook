use std::collections::BTreeSet;

use curvebook_doc::{
    ChecklistItem, ChecklistStatus, MixedModelDfMethod, PValueFormat, RemlZeroVariancePolicy, ResultCell, ResultSheet, ResultTab, ResultTabKind,
};
use curvebook_math::format_adaptive_scalar;
use curvebook_math::linalg::DenseMatrix;

use crate::factorial::{
    columns_to_matrix, kronecker_term_columns, plan_explicit_design_subsets, plan_factorial_design_subsets, sum_contrast_vectors,
};
use crate::reml::{
    Ar1RemlSpec, RemlContrastCore, cluster_ids_to_g_matrix, fit_ar1_rm_reml_with_options_and_core, fit_multi_vc_reml_with_policy_and_core,
    fit_random_intercept_reml_with_policy_and_core, reml_full_log_lik,
};
use crate::reml_unstructured::fit_unstructured_rm_reml_with_method_and_core;
use crate::results::{FactorialAnovaTerm, UnstructuredFallbackReason};
use crate::sheet::factorial::push_reml_df_scalars;
use curvebook_stats_core::common::{TabBuilder, checklist_item, num_cell, p_cell_at_alpha, push_scalar, text_cell};
use curvebook_stats_core::error::StatsError;

pub(crate) struct RemlFitDesignRef<'a> {
    pub(crate) x_mat: &'a DenseMatrix,
    pub(crate) y_vec: &'a [f64],
    pub(crate) cluster_ids: &'a [usize],
    pub(crate) term_slices: &'a [(&'a str, usize, usize)],
    pub(crate) df_method: MixedModelDfMethod,
}

pub(crate) fn emit_random_intercept_reml(
    out: &mut ResultSheet,
    design: &RemlFitDesignRef<'_>,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(Vec<FactorialAnovaTerm>, f64, f64, f64, RemlContrastCore), StatsError> {
    emit_random_intercept_reml_with_policy(out, design, RemlZeroVariancePolicy::BoundAtZero, p_fmt, alpha)
}

fn push_reml_log_lik_scalars(out: &mut ResultSheet, reml_log_lik: f64, n_minus_p: f64) -> f64 {
    if !reml_log_lik.is_finite() {
        return f64::NAN;
    }
    let ll_full = reml_full_log_lik(reml_log_lik, n_minus_p);
    push_scalar(out, "REML log-likelihood", None, reml_log_lik);
    push_scalar(out, "REML log-likelihood (constant omitted)", None, reml_log_lik);
    push_scalar(out, "REML log-likelihood (full)", None, ll_full);
    ll_full
}

const REML_LL_CONVENTION_NOTE: &str = "REML AIC and BIC use the full Gaussian REML log-likelihood ll_full = ll_omitted - 0.5*(N - p)*ln(2*pi) (AIC = -2*ll_full + 2*k_total; nlme::lme additionally includes +0.5*ln|X^T X|).";
const REML_ZERO_VAR_LL_NOTE: &str =
    "REML log-likelihood, AIC, and BIC are omitted because the residual variance is zero (degenerate Gaussian likelihood).";

fn format_reml_ll_footnote(reml_log_lik: f64, ll_full: f64, aic: f64, bic: f64) -> String {
    if reml_log_lik.is_finite() && ll_full.is_finite() && aic.is_finite() && bic.is_finite() {
        format!(
            "REML log-likelihood (full) = {ll_full:.4} (constant-omitted = {reml_log_lik:.4}); AIC = {aic:.4}, BIC = {bic:.4}. {REML_LL_CONVENTION_NOTE}"
        )
    } else {
        String::from(REML_ZERO_VAR_LL_NOTE)
    }
}

pub(crate) fn emit_random_intercept_reml_with_policy(
    out: &mut ResultSheet,
    design: &RemlFitDesignRef<'_>,
    policy: RemlZeroVariancePolicy,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(Vec<FactorialAnovaTerm>, f64, f64, f64, RemlContrastCore), StatsError> {
    let RemlFitDesignRef { x_mat, y_vec, cluster_ids, term_slices, df_method } = *design;
    let (reml, core) = fit_random_intercept_reml_with_policy_and_core(x_mat, y_vec, cluster_ids, term_slices, df_method, policy)?;
    if !reml.sigma2_error.is_finite() || !reml.sigma2_random.is_finite() {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "reml_variance", value: f64::INFINITY }));
    }
    push_scalar(out, "REML sigma^2 (subject)", None, reml.sigma2_random);
    push_scalar(out, "REML sigma^2 (residual)", None, reml.sigma2_error);
    push_scalar(out, "REML ICC", None, reml.icc);
    let ll_full = push_reml_log_lik_scalars(out, reml.reml_log_lik, core.n_minus_p);
    push_scalar(out, "REML AIC", None, reml.aic);
    push_scalar(out, "REML BIC", None, reml.bic);
    push_reml_df_scalars(out, &reml.fixed_terms, &reml.satterthwaite_df, &reml.kenward_roger_df);

    let mut vc_tab = TabBuilder::new("mixed-reml", "Mixed-Effects REML Variance Components", ResultTabKind::ParametersAndConfidenceIntervals)
        .headers(["Component", "Variance", "ICC", "LRT chi2", "LRT P"])
        .row(
            "Subject",
            [
                text_cell("Subject (random)"),
                num_cell(reml.sigma2_random),
                num_cell(reml.icc),
                num_cell(reml.lrt_random_chi2),
                p_cell_at_alpha(reml.lrt_random_p, p_fmt, alpha),
            ],
        )
        .row("Residual", [text_cell("Residual"), num_cell(reml.sigma2_error), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty])
        .footnote(format_reml_ll_footnote(reml.reml_log_lik, ll_full, reml.aic, reml.bic));
    if !reml.converged {
        vc_tab.push_footnote(
            "Warning: random-intercept REML optimization hit the upper variance-ratio boundary or did not converge to an interior optimum.",
        );
    } else if reml.sigma2_random < 0.0 {
        vc_tab.push_footnote("Unbounded REML policy permitted a negative random-intercept variance component while preserving positive-definite V.");
    } else if reml.at_boundary {
        let msg = match policy {
            RemlZeroVariancePolicy::BoundAtZero => {
                "Random-intercept variance component converged at the lower constraint boundary (sigma^2_random = 0)."
            }
            RemlZeroVariancePolicy::DropZeroRandomTerm => {
                "Random-intercept variance component converged at zero and was dropped (DropZeroRandomTerm policy; reduced OLS fixed-effects df applied)."
            }
            RemlZeroVariancePolicy::LegacyFallback => {
                "Random-intercept variance component converged at zero; fell back to ordinary ANOVA residual df (LegacyFallback policy)."
            }
            RemlZeroVariancePolicy::Unbounded => "Random-intercept variance component converged at zero.",
        };
        vc_tab.push_footnote(msg);
    }
    out.tabs.push(vc_tab.build());
    out.checklist.push(append_reml_boundary_checklist(reml.converged, reml.at_boundary, reml.sigma2_random, reml.sigma2_error, policy));
    Ok((reml.fixed_terms, reml.sigma2_error, reml.reml_log_lik, reml.icc, core))
}

pub(crate) fn append_reml_boundary_checklist(
    converged: bool,
    at_boundary: bool,
    sigma2_random: f64,
    sigma2_error: f64,
    policy: RemlZeroVariancePolicy,
) -> ChecklistItem {
    let metric =
        Some(format!("sigma^2_random = {}, sigma^2_error = {}", format_adaptive_scalar(sigma2_random, 6), format_adaptive_scalar(sigma2_error, 6)));
    if !converged {
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Warn,
            metric,
            "Random-intercept REML profile likelihood reached the upper variance-ratio limit without an interior stationary point; uncertainty estimates may be unreliable, and the specified model was retained without automatic simplification.",
        )
    } else if at_boundary {
        // CB-1613: Match the checklist narrative to the zero-variance policy that actually executed.
        let action = match policy {
            RemlZeroVariancePolicy::DropZeroRandomTerm => {
                "Per DropZeroRandomTerm policy, the zero-variance random-intercept term was dropped and reduced OLS fixed-effects df were applied."
            }
            RemlZeroVariancePolicy::LegacyFallback => "Per LegacyFallback policy, the analysis fell back to ordinary OLS fixed-effects ANOVA.",
            RemlZeroVariancePolicy::BoundAtZero | RemlZeroVariancePolicy::Unbounded => {
                "Variance-component and fixed-effect uncertainty estimates may be unreliable; the specified model was retained without automatic simplification."
            }
        };
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Warn,
            metric,
            format!(
                "Singular mixed-model fit: random-intercept variance estimate lies on the zero non-negativity boundary (sigma^2_random = 0). {action}"
            ),
        )
    } else {
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Info,
            metric,
            "Random-intercept REML variance-component optimization converged to an interior stationary point.",
        )
    }
}

pub(crate) fn emit_multi_vc_rm_reml_with_policy(
    out: &mut ResultSheet,
    x_mat: &DenseMatrix,
    y_vec: &[f64],
    strata: &[(&str, &str, &[usize])],
    term_slices: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    policy: RemlZeroVariancePolicy,
) -> Result<(Vec<FactorialAnovaTerm>, f64, f64, f64, RemlContrastCore), StatsError> {
    let mut specs = Vec::with_capacity(strata.len());
    for &(scalar_name, _, ids) in strata {
        let (g_mat, rank_c) = cluster_ids_to_g_matrix(ids)?;
        specs.push((scalar_name, g_mat, rank_c));
    }
    let (mres, core) = fit_multi_vc_reml_with_policy_and_core(x_mat, y_vec, &specs, term_slices, df_method, policy)?;
    if !mres.sigma2_error.is_finite() || mres.variance_components.iter().any(|(_, v)| !v.is_finite()) {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "reml_variance", value: f64::INFINITY }));
    }
    let sum_rand: f64 = mres.variance_components.iter().map(|(_, v)| *v).sum();
    let tot = sum_rand + mres.sigma2_error;
    let frac_of_tot = |v: f64| if tot > 0.0 { v / tot } else { 0.0 };
    let icc_subj = mres.variance_components.first().map_or(0.0, |(_, v)| frac_of_tot(*v));

    for (name, var) in &mres.variance_components {
        push_scalar(out, format!("REML sigma^2 ({name})"), None, *var);
    }
    push_scalar(out, "REML sigma^2 (residual)", None, mres.sigma2_error);
    push_scalar(out, "REML ICC", None, icc_subj);
    let ll_full = push_reml_log_lik_scalars(out, mres.reml_log_lik, core.n_minus_p);
    push_scalar(out, "REML AIC", None, mres.aic);
    push_scalar(out, "REML BIC", None, mres.bic);
    push_reml_df_scalars(out, &mres.fixed_terms, &mres.satterthwaite_df, &mres.kenward_roger_df);

    let mut vc_tab = TabBuilder::new("mixed-reml", "Mixed-Effects REML Variance Components", ResultTabKind::ParametersAndConfidenceIntervals)
        .headers(["Component", "Variance", "SD", "% of total"]);
    for (idx, (_, row_title, _)) in strata.iter().enumerate() {
        let var = mres.variance_components.get(idx).map_or(0.0, |(_, v)| *v);
        let sd_cell = if var >= 0.0 { num_cell(var.sqrt()) } else { ResultCell::Empty };
        vc_tab.push_row(*row_title, [text_cell(*row_title), num_cell(var), sd_cell, num_cell(100.0 * frac_of_tot(var))]);
    }
    vc_tab.push_row(
        "Residual",
        [text_cell("Residual"), num_cell(mres.sigma2_error), num_cell(mres.sigma2_error.sqrt()), num_cell(100.0 * frac_of_tot(mres.sigma2_error))],
    );
    vc_tab.push_footnote(format_reml_ll_footnote(mres.reml_log_lik, ll_full, mres.aic, mres.bic));
    if !mres.converged {
        vc_tab.push_footnote(
            "Warning: multi-variance-component REML optimization did not converge within the iteration budget; variance-component and df estimates may be approximate.",
        );
    } else if mres.variance_components.iter().any(|(_, v)| *v < 0.0) {
        vc_tab.push_footnote("Unbounded REML policy permitted negative variance component estimate(s) while preserving positive-definite V.");
    } else if mres.at_boundary {
        let msg = match policy {
            RemlZeroVariancePolicy::BoundAtZero => "One or more random variance components converged at the zero constraint boundary (sigma^2 = 0).",
            RemlZeroVariancePolicy::DropZeroRandomTerm => {
                "Zero-variance random term(s) were dropped and the reduced mixed model was refitted (DropZeroRandomTerm policy)."
            }
            RemlZeroVariancePolicy::LegacyFallback => {
                "Random variance component hit zero boundary; fell back to ordinary OLS fixed-effects ANOVA (LegacyFallback policy)."
            }
            RemlZeroVariancePolicy::Unbounded => "One or more random variance components converged near zero.",
        };
        vc_tab.push_footnote(msg);
    }
    out.tabs.push(vc_tab.build());
    let metric = Some(format!(
        "sum sigma^2_random = {}, sigma^2_error = {}",
        format_adaptive_scalar(sum_rand, 6),
        format_adaptive_scalar(mres.sigma2_error, 6)
    ));
    let vc_check = if !mres.converged {
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Warn,
            metric,
            "Multi-variance-component REML optimization did not reach stationary convergence within the iteration limit; variance-component and fixed-effect uncertainty estimates may be unreliable, and the specified model was retained without automatic simplification.",
        )
    } else if mres.at_boundary {
        let zero_terms: Vec<&str> = mres.variance_components.iter().filter(|(_, v)| *v <= 1e-12).map(|(n, _)| n.as_str()).collect();
        let detail = if zero_terms.is_empty() {
            String::from("one or more random variance components")
        } else {
            format!("random variance component(s) [{}]", zero_terms.join(", "))
        };
        let action = match policy {
            RemlZeroVariancePolicy::DropZeroRandomTerm => {
                "Per DropZeroRandomTerm policy, the zero-variance random term(s) were dropped and the reduced mixed model was refitted."
            }
            RemlZeroVariancePolicy::LegacyFallback => "Per LegacyFallback policy, the analysis fell back to ordinary OLS fixed-effects ANOVA.",
            RemlZeroVariancePolicy::BoundAtZero | RemlZeroVariancePolicy::Unbounded => {
                "Variance-component and fixed-effect uncertainty estimates may be unreliable; the specified model was retained without automatic simplification."
            }
        };
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Warn,
            metric,
            format!("Singular mixed-model fit: {detail} converged on the zero non-negativity boundary (sigma^2 = 0). {action}"),
        )
    } else {
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Info,
            metric,
            "Multi-variance-component REML variance optimization converged to an interior stationary point.",
        )
    };
    out.checklist.push(vc_check);
    Ok((mres.fixed_terms, mres.sigma2_error, mres.reml_log_lik, icc_subj, core))
}

pub(crate) fn unstructured_fallback_label(reason: UnstructuredFallbackReason) -> &'static str {
    match reason {
        UnstructuredFallbackReason::SingleSubject => "single-subject isotropic covariance fallback",
        UnstructuredFallbackReason::SmallSampleRankDeficient => "small-sample rank-deficient shrinkage fallback",
        UnstructuredFallbackReason::SingularCovarianceEstimate => "singular covariance boundary shrinkage fallback",
        UnstructuredFallbackReason::IterationLimitReached => "iteration-budget regularized iterate fallback",
    }
}

pub(crate) fn build_matrix_tab(id: &str, title: &str, labels: &[String], matrix: &[Vec<f64>], footnotes: Vec<String>) -> ResultTab {
    let mut tab = TabBuilder::new(id, title, ResultTabKind::CovarianceMatrix).headers(labels.iter().cloned()).footnotes(footnotes);
    for (label, row) in labels.iter().zip(matrix.iter()) {
        tab.push_row(label.clone(), row.iter().map(|&v| num_cell(v)));
    }
    tab.build()
}

pub(crate) fn emit_unstructured_rm_reml(
    out: &mut ResultSheet,
    design: &RemlFitDesignRef<'_>,
    tp_ids: &[usize],
    tp_labels: &[String],
) -> Result<(Vec<FactorialAnovaTerm>, f64, f64, RemlContrastCore, bool), StatsError> {
    let RemlFitDesignRef { x_mat, y_vec, cluster_ids, term_slices, df_method } = *design;
    let (ures, core) = fit_unstructured_rm_reml_with_method_and_core(x_mat, y_vec, cluster_ids, tp_ids, tp_labels, term_slices, df_method)?;
    if !ures.mean_diagonal_variance.is_finite() || ures.covariance_matrix.iter().flatten().any(|v| !v.is_finite()) {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "reml_variance", value: f64::INFINITY }));
    }
    let is_non_reml_fallback = ures.iterations == 0
        && matches!(ures.fallback_reason, Some(UnstructuredFallbackReason::SingleSubject | UnstructuredFallbackReason::SmallSampleRankDeficient));

    let mut dropped_labels = Vec::new();
    for (idx, lbl) in tp_labels.iter().enumerate() {
        if !ures.active_timepoint_indices.contains(&idx) {
            dropped_labels.push(lbl.clone());
        }
    }

    let (cov_title, corr_title, footnotes, metric_str, explanation) = if is_non_reml_fallback {
        // CB-1612: Do not report REML logL/AIC/BIC or Kenward-Roger/Satterthwaite df when REML
        // optimization was skipped in favor of a regularized moment shrinkage fallback.
        let fallback_df = ures.fixed_terms.first().and_then(|t| t.den_df).unwrap_or(core.n_minus_p);
        push_scalar(out, "Mean diagonal variance (shrinkage fallback)", None, ures.mean_diagonal_variance);
        push_scalar(out, "Fallback denominator df", None, fallback_df);
        let reason_lbl = ures.fallback_reason.map_or("small-sample shrinkage fallback", unstructured_fallback_label);
        let mut fnotes = vec![format!(
            "REML optimization did not run ({reason_lbl}); regularized SPD moment covariance used with conservative between-subject denominator df = {fallback_df:.2}. REML AIC/BIC and Kenward-Roger/Satterthwaite df are omitted; consider CompoundSymmetry covariance for small subject counts."
        )];
        if !dropped_labels.is_empty() {
            fnotes.push(format!("Excluded all-missing timepoint(s): {}.", dropped_labels.join(", ")));
        }
        let mut expl = format!(
            "Unstructured REML was skipped ({reason_lbl}: too few subjects or residual degrees of freedom to identify a {}x{} unstructured covariance matrix). Used a regularized SPD moment fallback with conservative between-subject denominator df = {fallback_df:.2}; REML AIC/BIC and Kenward-Roger/Satterthwaite df were omitted. Consider CompoundSymmetry covariance for small samples.",
            ures.timepoint_labels.len(),
            ures.timepoint_labels.len()
        );
        if !dropped_labels.is_empty() {
            expl.push_str(&format!(" Excluded all-missing timepoint(s): {}.", dropped_labels.join(", ")));
        }
        (
            "Estimated Residual Covariance Matrix (Shrinkage Fallback; REML Not Fitted)",
            "Estimated Residual Correlation Matrix (Shrinkage Fallback; REML Not Fitted)",
            fnotes,
            format!(
                "t = {}, REML skipped, fallback df = {fallback_df:.2}, mean diag var = {}",
                ures.timepoint_labels.len(),
                format_adaptive_scalar(ures.mean_diagonal_variance, 4)
            ),
            expl,
        )
    } else {
        push_scalar(out, "REML mean diagonal variance", None, ures.mean_diagonal_variance);
        let ll_full = push_reml_log_lik_scalars(out, ures.reml_log_lik, core.n_minus_p);
        push_scalar(out, "REML AIC", None, ures.aic);
        push_scalar(out, "REML BIC", None, ures.bic);
        push_reml_df_scalars(out, &ures.fixed_terms, &ures.satterthwaite_df, &ures.kenward_roger_df);

        let mut fnotes = vec![format_reml_ll_footnote(ures.reml_log_lik, ll_full, ures.aic, ures.bic)];
        if !dropped_labels.is_empty() {
            fnotes.push(format!("Excluded all-missing timepoint(s): {}.", dropped_labels.join(", ")));
        }
        if let Some(reason) = ures.fallback_reason {
            fnotes.push(format!("Regularized SPD covariance used ({}).", unstructured_fallback_label(reason)));
        }
        let mut expl = String::from(
            "Fitted unstructured t x t repeated-measures residual covariance by Cholesky REML with Fai-Cornelius Satterthwaite and Kenward-Roger degrees of freedom.",
        );
        if !dropped_labels.is_empty() {
            expl.push_str(&format!(" Excluded all-missing timepoint(s): {}.", dropped_labels.join(", ")));
        }
        if let Some(reason) = ures.fallback_reason {
            expl.push_str(&format!(
                " Singular or boundary covariance fit ({}); variance and fixed-effect uncertainty estimates may be unreliable, and the specified model was retained without automatic simplification.",
                unstructured_fallback_label(reason)
            ));
        }
        let metric = if ures.reml_log_lik.is_finite() {
            format!(
                "t = {}, REML logL = {:.2}, mean diag var = {}",
                ures.timepoint_labels.len(),
                ures.reml_log_lik,
                format_adaptive_scalar(ures.mean_diagonal_variance, 4)
            )
        } else {
            format!(
                "t = {}, REML logL omitted (zero variance), mean diag var = {}",
                ures.timepoint_labels.len(),
                format_adaptive_scalar(ures.mean_diagonal_variance, 4)
            )
        };
        ("Estimated Residual Covariance Matrix (REML)", "Estimated Residual Correlation Matrix (REML)", fnotes, metric, expl)
    };

    out.tabs.push(build_matrix_tab("unstructured-reml-covariance", cov_title, &ures.timepoint_labels, &ures.covariance_matrix, footnotes.clone()));
    out.tabs.push(build_matrix_tab("unstructured-reml-correlation", corr_title, &ures.timepoint_labels, &ures.correlation_matrix, footnotes));

    let status = if ures.fallback_reason.is_some() || !dropped_labels.is_empty() { ChecklistStatus::Warn } else { ChecklistStatus::Info };
    out.checklist.push(checklist_item("Unstructured covariance REML", status, Some(metric_str), explanation));

    let df_resid = if is_non_reml_fallback {
        ures.fixed_terms.first().and_then(|t| t.den_df).unwrap_or(core.n_minus_p)
    } else {
        let df_sum: f64 = ures.fixed_terms.iter().map(|t| t.df).sum();
        ((y_vec.len() as f64) - 1.0 - df_sum).max(1.0)
    };
    Ok((ures.fixed_terms, ures.mean_diagonal_variance, df_resid, core, is_non_reml_fallback))
}

pub(crate) fn emit_ar1_rm_reml(
    out: &mut ResultSheet,
    design: &RemlFitDesignRef<'_>,
    tp_ids: &[usize],
    tp_labels: &[String],
) -> Result<(Vec<FactorialAnovaTerm>, f64, f64, RemlContrastCore), StatsError> {
    let RemlFitDesignRef { x_mat, y_vec, cluster_ids, term_slices, df_method } = *design;
    let (ares, core) = fit_ar1_rm_reml_with_options_and_core(&Ar1RemlSpec {
        x: x_mat,
        y: y_vec,
        cluster_ids,
        timepoint_ids: tp_ids,
        timepoint_labels: tp_labels,
        timepoint_positions: None,
        terms: term_slices,
        df_method,
        max_iters: 80,
    })?;
    if !ares.sigma2.is_finite() {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "reml_variance", value: f64::INFINITY }));
    }
    push_scalar(out, "REML sigma^2 (AR1)", None, ares.sigma2);
    push_scalar(out, "REML rho (AR1)", None, ares.rho);
    if ares.rho_sign_unidentifiable {
        push_scalar(out, "REML rho^2 (AR1 even-lag)", None, ares.rho * ares.rho);
    }
    let ll_full = push_reml_log_lik_scalars(out, ares.reml_log_lik, core.n_minus_p);
    push_scalar(out, "REML AIC", None, ares.aic);
    push_scalar(out, "REML BIC", None, ares.bic);
    push_reml_df_scalars(out, &ares.fixed_terms, &ares.satterthwaite_df, &ares.kenward_roger_df);

    let mut dropped_labels = Vec::new();
    for (idx, lbl) in tp_labels.iter().enumerate() {
        if !ares.active_timepoint_indices.contains(&idx) {
            dropped_labels.push(lbl.clone());
        }
    }

    let mut footnotes = vec![String::from(if ares.reml_log_lik.is_finite() { REML_LL_CONVENTION_NOTE } else { REML_ZERO_VAR_LL_NOTE })];
    if !dropped_labels.is_empty() {
        footnotes.push(format!("Excluded all-missing timepoint(s): {}.", dropped_labels.join(", ")));
    }
    let two_timepoints = ares.timepoint_labels.len() == 2;
    if ares.two_timepoint_cs_equivalent {
        footnotes.push(String::from(
            "With two equally spaced timepoints and non-negative correlation (rho >= 0), AR(1) covariance is mathematically equivalent to Compound Symmetry.",
        ));
    } else if two_timepoints {
        footnotes.push(String::from(
            "With two equally spaced timepoints and negative correlation (rho < 0), AR(1) permits negative within-subject correlation whereas random-intercept Compound Symmetry constrains subject variance >= 0.",
        ));
    }
    if ares.rho_sign_unidentifiable {
        footnotes.push(String::from(
            "Only even within-subject time lags were observed; the sign of rho and odd-lag correlations/covariances are unidentifiable (identical REML likelihood for +rho and -rho). Reported |rho| is the canonical non-negative representative alongside identifiable even-lag correlation rho^2; odd-lag matrix entries are blank (unidentifiable).",
        ));
    }
    if ares.at_boundary {
        footnotes.push(String::from("Lag-1 autocorrelation rho reached the bounded transformed search limit (|rho| near 1)."));
    }

    let rho_row_label = if ares.rho_sign_unidentifiable { "Autocorrelation (|rho|; sign unidentifiable)" } else { "Autocorrelation (rho)" };
    let mut param_tab = TabBuilder::new("ar1-reml", "Mixed-Effects REML AR(1) Covariance", ResultTabKind::ParametersAndConfidenceIntervals)
        .headers(["Parameter", "Estimate"])
        .row("Residual variance (sigma^2)", [text_cell("Residual variance (sigma^2)"), num_cell(ares.sigma2)])
        .row(rho_row_label, [text_cell(rho_row_label), num_cell(ares.rho)]);
    if ares.rho_sign_unidentifiable {
        param_tab.push_row("Even-lag correlation (rho^2)", [text_cell("Even-lag correlation (rho^2)"), num_cell(ares.rho * ares.rho)]);
    }
    let ll_cell = |v: f64| if v.is_finite() { num_cell(v) } else { ResultCell::Empty };
    param_tab
        .push_row("REML log-likelihood (constant omitted)", [text_cell("REML log-likelihood (constant omitted)"), ll_cell(ares.reml_log_lik)])
        .push_row("REML log-likelihood (full)", [text_cell("REML log-likelihood (full)"), ll_cell(ll_full)])
        .push_row("AIC (REML)", [text_cell("AIC (REML)"), ll_cell(ares.aic)])
        .push_row("BIC (REML)", [text_cell("BIC (REML)"), ll_cell(ares.bic)]);
    let param_tab = param_tab.footnotes(footnotes.clone()).build();
    out.tabs.push(param_tab);

    out.tabs.push(build_matrix_tab(
        "ar1-reml-covariance",
        "Estimated AR(1) Residual Covariance Matrix (REML)",
        &ares.timepoint_labels,
        &ares.covariance_matrix,
        footnotes.clone(),
    ));
    out.tabs.push(build_matrix_tab(
        "ar1-reml-correlation",
        "Estimated AR(1) Residual Correlation Matrix (REML)",
        &ares.timepoint_labels,
        &ares.correlation_matrix,
        footnotes,
    ));

    let status =
        if ares.at_boundary || !dropped_labels.is_empty() || ares.rho_sign_unidentifiable { ChecklistStatus::Warn } else { ChecklistStatus::Info };
    let mut explanation = String::from(
        "Fitted first-order autoregressive AR(1) repeated-measures residual covariance (corr = rho^|i-j|) by profile REML with Fai-Cornelius Satterthwaite and Kenward-Roger degrees of freedom.",
    );
    if ares.two_timepoint_cs_equivalent {
        explanation.push_str(" Two equally spaced timepoints (rho >= 0): mathematically equivalent to Compound Symmetry.");
    } else if two_timepoints {
        explanation.push_str(
            " Two equally spaced timepoints with negative correlation (rho < 0): AR(1) permits negative within-subject correlation whereas random-intercept Compound Symmetry constrains subject variance >= 0.",
        );
    }
    if ares.rho_sign_unidentifiable {
        explanation.push_str(
            " Only even within-subject lags were observed, so the sign of rho and odd-lag entries are unidentifiable; |rho| is reported as the canonical non-negative representative and even-lag correlation rho^2 is identifiable.",
        );
    }
    if !dropped_labels.is_empty() {
        explanation.push_str(&format!(" Excluded all-missing timepoint(s): {}.", dropped_labels.join(", ")));
    }
    if ares.at_boundary {
        explanation.push_str(
            " Boundary AR(1) fit: autocorrelation rho converged at the bounded search limit; uncertainty estimates may be unreliable, and the specified model was retained without automatic simplification.",
        );
    }
    let ll_part = if ares.reml_log_lik.is_finite() {
        format!("REML logL = {:.2}, AIC = {:.2}, BIC = {:.2}", ares.reml_log_lik, ares.aic, ares.bic)
    } else {
        String::from("REML logL/AIC/BIC omitted (zero variance)")
    };
    let metric = if ares.rho_sign_unidentifiable {
        format!(
            "|rho| = {:.4} (sign unidentifiable), rho^2 = {:.4}, sigma^2 = {}, {ll_part}",
            ares.rho,
            ares.rho * ares.rho,
            format_adaptive_scalar(ares.sigma2, 4),
        )
    } else {
        format!("rho = {:.4}, sigma^2 = {}, {ll_part}", ares.rho, format_adaptive_scalar(ares.sigma2, 4))
    };
    out.checklist.push(checklist_item("AR(1) covariance REML", status, Some(metric), explanation));

    let df_resid = core.n_minus_p;
    Ok((ares.fixed_terms, ares.sigma2, df_resid, core))
}

pub(crate) struct RemlEffectDesign {
    pub(crate) x_mat: DenseMatrix,
    pub(crate) subsets: Vec<Vec<usize>>,
    pub(crate) factor_basis: Vec<Vec<Vec<f64>>>,
    pub(crate) terms: Vec<(String, usize, usize)>,
    pub(crate) observed_cells: BTreeSet<Vec<usize>>,
}

/// Sum-to-zero design of every term up to `max_interaction_order`, or of exactly `explicit_subsets`.
pub(crate) fn build_reml_effect_design(
    obs_cells: &[Vec<usize>],
    factor_names: &[String],
    factor_levels: &[Vec<String>],
    max_interaction_order: usize,
    explicit_subsets: Option<Vec<Vec<usize>>>,
) -> Result<RemlEffectDesign, StatsError> {
    let n_obs = obs_cells.len();
    let level_counts: Vec<usize> = factor_levels.iter().map(Vec::len).collect();
    let (subsets, expected_cols) = match explicit_subsets {
        Some(terms) => plan_explicit_design_subsets(n_obs, &level_counts, terms)?,
        None => plan_factorial_design_subsets(n_obs, &level_counts, max_interaction_order)?,
    };
    let factor_basis: Vec<Vec<Vec<f64>>> = factor_levels.iter().map(|levels| sum_contrast_vectors(levels.len())).collect();
    let obs_dummy: Vec<(Vec<usize>, f64)> = obs_cells.iter().map(|c| (c.clone(), 0.0)).collect();
    let mut cols: Vec<Vec<f64>> = Vec::with_capacity(expected_cols);
    cols.push(vec![1.0_f64; n_obs]);
    let mut terms = Vec::with_capacity(subsets.len());
    for sub in &subsets {
        let col_start = cols.len();
        let prod_cols = kronecker_term_columns(&obs_dummy, &factor_basis, sub);
        let col_count = prod_cols.len();
        cols.extend(prod_cols);
        let name = sub.iter().map(|&idx| factor_names[idx].as_str()).collect::<Vec<_>>().join(" × ");
        terms.push((name, col_start, col_count));
    }
    let x_mat = columns_to_matrix(&cols, n_obs)?;
    let observed_cells: BTreeSet<Vec<usize>> = obs_cells.iter().cloned().collect();
    Ok(RemlEffectDesign { x_mat, subsets, factor_basis, terms, observed_cells })
}
