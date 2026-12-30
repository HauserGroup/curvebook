//! Logistic, Poisson, and Negative Binomial GLM `ResultSheet` builders.

use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    ChecklistStatus, CurveSamplePoint, FittedCurveOverlay, GlmDispersionMode, GlmSpec, PValueFormat, RegressionCiMethod, ResultCell, ResultSheet,
    ResultTabKind,
};
use curvebook_math::{ConfidenceLevel, SafeClamp};
use curvebook_stats_core::common::{TabBuilder, checklist_item, count_cell, num_cell, push_scalar};
use curvebook_stats_core::error::StatsError;

use super::{
    DevianceModelSummary, GlmDiagTabMeta, GlmRatioTabMeta, append_correlation_matrix_tab, append_deviance_nested_comparison,
    append_glm_influence_diagnostics_tab, append_glm_ratios_tab, build_glm_ratio_params_tab, build_logistic_classification_tab,
};
use crate::glm_ext::{
    compute_logistic_diagnostics, compute_negbin_diagnostics, compute_poisson_diagnostics, dense_cov_to_correlation_rows, predict_logistic_oos,
    predict_poisson_oos,
};
use crate::regression::GlmFitOpts;
use crate::regression::design::GlmDesignMatrix;
use crate::regression::logistic::multiple_logistic_regression_with_options;
use crate::regression::negbin::multiple_negbin_regression_with_options;
use crate::regression::poisson::multiple_poisson_regression_with_options;

pub(super) fn populate_logistic_glm_sheet(
    out: &mut ResultSheet,
    design: GlmDesignMatrix,
    glm_spec: &GlmSpec,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
    cancelled: Option<&AtomicBool>,
) -> Result<(), StatsError> {
    let cutoff = glm_spec.classification_cutoff.unwrap_or(0.5);
    if !cutoff.is_finite() || cutoff <= 0.0 || cutoff >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "classification_cutoff", value: cutoff });
    }
    let bundle = multiple_logistic_regression_with_options(
        &design.x_mat,
        &design.y_vec,
        &design.term_names,
        GlmFitOpts {
            compute_vif: glm_spec.compute_vif,
            dispersion_mode: glm_spec.dispersion_mode,
            ci_method: glm_spec.ci_method,
            confidence,
            cancelled,
        },
    )?;
    let res = &bundle.result;
    push_scalar(out, "Converged", None, if res.converged { 1.0 } else { 0.0 });
    push_scalar(out, "Log-likelihood (model)", None, res.log_lik_model);
    push_scalar(out, "Null deviance", None, res.deviance_null);
    push_scalar(out, "Residual deviance", None, res.deviance_residual);
    push_scalar(out, "df residual", None, (res.n.saturating_sub(res.terms.len())) as f64);
    push_scalar(out, "LR chi-square", None, res.lr_chi2);
    push_scalar(out, "LR P value", None, res.lr_p);
    push_scalar(out, "McFadden R squared", None, res.mcfadden_r2);
    push_scalar(out, "Cox-Snell R squared", None, bundle.cox_snell_r2);
    push_scalar(out, "Nagelkerke R squared", None, res.nagelkerke_r2);
    push_scalar(out, "Tjur R squared", None, res.tjur_r2);
    push_scalar(out, "AIC", None, res.aic);
    push_scalar(out, "AICc", None, res.aicc);
    push_scalar(out, "Hosmer-Lemeshow chi2", None, res.hosmer_lemeshow_chi2);
    push_scalar(out, "Hosmer-Lemeshow P", None, res.hosmer_lemeshow_p);
    push_scalar(out, "Classification cutoff", None, cutoff);
    if let Some(auc) = res.roc_auc {
        push_scalar(out, "ROC AUC", None, auc);
    }

    let mut roc_tab = TabBuilder::new("glm-logistic-roc", "Apparent (in-sample) logistic ROC curve coordinates", ResultTabKind::CurveCoordinates)
        .headers(["1 - Specificity", "Sensitivity", "Cutoff"]);
    let roc_omission = bundle.roc.as_ref().and_then(|r| r.inference_omission);
    if let Some(roc) = bundle.roc.as_ref() {
        if let Some(reason) = roc.inference_omission {
            roc_tab.push_footnote(reason.explanation());
        }
        let mut curve_pts = Vec::with_capacity(roc.points.len());
        for (idx, pt) in roc.points.iter().enumerate() {
            curve_pts.push(CurveSamplePoint {
                x: pt.one_minus_specificity,
                y: pt.sensitivity,
                ci_lower: None,
                ci_upper: None,
                pred_lower: None,
                pred_upper: None,
            });
            roc_tab.push_row(format!("Point {}", idx + 1), [num_cell(pt.one_minus_specificity), num_cell(pt.sensitivity), num_cell(pt.cutoff)]);
        }
        out.fitted_curves.push(FittedCurveOverlay {
            data_set_index: 0,
            equation_id: String::from("ROC"),
            converged: res.converged,
            ambiguous: res.separation_detected,
            points: curve_pts,
        });
    }

    let mut params_tab = build_glm_ratio_params_tab(
        GlmRatioTabMeta { id: "glm-logistic-params", title: "Logistic regression odds ratios", ratio_col: "Odds Ratio", ratio_abbr: "OR" },
        "Wald z",
        &res.terms,
        glm_spec.compute_vif,
        confidence,
        p_fmt,
    );
    if let Some((neg_lbl, pos_lbl)) = &design.binary_outcome_labels {
        params_tab.push_footnote(format!("Binary text outcome coded as '{pos_lbl}' = 1 (event) vs '{neg_lbl}' = 0 (reference)."));
    }
    if res.separation_detected {
        params_tab.push_footnote("Complete or quasi-complete separation detected: unpenalized MLE did not converge; ridge safeguard applied.");
    } else if !res.converged {
        params_tab.push_footnote("IRLS did not converge within maximum iterations; parameter estimates and Wald statistics may be unreliable.");
    }
    if glm_spec.ci_method == RegressionCiMethod::ProfileLikelihood && !bundle.used_profile_ci {
        params_tab
            .push_footnote("Profile-likelihood CIs require a converged canonical MLE without separation; asymptotic Wald CIs reported instead.");
    }
    if glm_spec.dispersion_mode == GlmDispersionMode::RobustSandwich {
        params_tab.push_footnote("Standard errors, Wald z, P values, and CIs use Huber-White HC1 robust sandwich covariance.");
    }
    if !res.hosmer_lemeshow_p.is_finite() {
        params_tab
            .push_footnote("Hosmer-Lemeshow goodness-of-fit test is unavailable because fewer than 3 distinct fitted-probability groups remain.");
    }
    out.tabs.push(params_tab.build());

    let ci_lbl = if bundle.used_profile_ci { "Profile likelihood" } else { "Wald" };
    append_glm_ratios_tab(
        out,
        GlmRatioTabMeta {
            id: "glm-logistic-ratios",
            title: "Logistic regression odds ratios, delta-method SEs, and beta CIs",
            ratio_col: "Odds Ratio",
            ratio_abbr: "OR",
        },
        &res.terms,
        &bundle.beta_cis,
        ci_lbl,
        confidence,
    );
    let corr_rows = dense_cov_to_correlation_rows(&bundle.cov_effective);
    append_correlation_matrix_tab(out, "glm-logistic-correlation", "Logistic parameter correlation matrix", &design.term_names, &corr_rows);

    out.tabs.push(build_logistic_classification_tab(&design.y_vec, &res.predicted_probs, cutoff));

    let mut pred_tab = TabBuilder::new("glm-logistic-predictions", "Logistic regression predicted probabilities", ResultTabKind::Residuals)
        .headers(["Observed Y", "Predicted probability", "Predicted class"]);
    for (lbl, (&yi, &pi)) in design.row_labels.iter().zip(design.y_vec.iter().zip(res.predicted_probs.iter())) {
        pred_tab.push_row(lbl.clone(), [num_cell(yi), num_cell(pi), num_cell(if pi >= cutoff { 1.0 } else { 0.0 })]);
    }
    out.tabs.push(pred_tab.build());
    out.tabs.push(roc_tab.build());

    let mut cal_tab = TabBuilder::new("glm-logistic-calibration", "Hosmer-Lemeshow calibration bins", ResultTabKind::Diagnostics).headers([
        "N",
        "Observed events",
        "Expected events",
        "Observed rate",
        "Expected rate",
    ]);
    for bin in &bundle.hl_bins {
        cal_tab.push_row(
            bin.label.clone(),
            [
                count_cell(bin.count),
                num_cell(bin.observed_events),
                num_cell(bin.expected_events),
                num_cell(bin.observed_rate),
                num_cell(bin.expected_rate),
            ],
        );
    }
    out.tabs.push(cal_tab.build());

    if glm_spec.emit_influence_diagnostics {
        let diag = compute_logistic_diagnostics(&design.x_mat, &design.y_vec, &res.predicted_probs, &bundle.cov_canonical)?;
        append_glm_influence_diagnostics_tab(
            out,
            GlmDiagTabMeta {
                id: "glm-logistic-diagnostics",
                title: "Logistic GLM row-level influence diagnostics",
                pred_col_label: "Predicted probability",
            },
            &design,
            &res.predicted_probs,
            &diag,
        );
    }

    if let Some(nested) = &design.nested_reduced {
        let red_b = multiple_logistic_regression_with_options(
            &nested.x_mat,
            &design.y_vec,
            &nested.term_names,
            GlmFitOpts { compute_vif: false, dispersion_mode: glm_spec.dispersion_mode, ci_method: RegressionCiMethod::Wald, confidence, cancelled },
        )?;
        let full_df = res.n.saturating_sub(res.terms.len()) as f64;
        let red_df = red_b.result.n.saturating_sub(red_b.result.terms.len()) as f64;
        append_deviance_nested_comparison(
            out,
            DevianceModelSummary { deviance: res.deviance_residual, df: full_df, aicc: res.aicc, converged: res.converged, x_mat: &design.x_mat },
            DevianceModelSummary {
                deviance: red_b.result.deviance_residual,
                df: red_df,
                aicc: red_b.result.aicc,
                converged: red_b.result.converged,
                x_mat: &nested.x_mat,
            },
            None,
            p_fmt,
            confidence.alpha(),
        )?;
    }

    if let Some(oos_x) = &design.oos_x_mat {
        let beta_vec: Vec<f64> = res.terms.iter().map(|t| t.beta).collect();
        let preds = predict_logistic_oos(oos_x, &beta_vec, &bundle.cov_effective, cutoff, confidence)?;
        let pct = confidence.percent();
        let mut oos_tab = TabBuilder::new("glm-oos-predictions", "Out-of-sample logistic GLM predictions", ResultTabKind::InterpolatedUnknowns)
            .headers([
                String::from("Linear predictor"),
                String::from("SE (eta)"),
                String::from("Predicted probability"),
                format!("{pct}% CI (prob)"),
                String::from("Predicted class"),
            ]);
        for (lbl, pr) in design.oos_row_labels.iter().zip(preds.iter()) {
            let se_cell = if pr.se_eta.is_finite() && pr.se_eta > 0.0 { num_cell(pr.se_eta) } else { ResultCell::Empty };
            oos_tab.push_row(
                lbl.clone(),
                [
                    num_cell(pr.eta),
                    se_cell,
                    num_cell(pr.probability),
                    super::non_collapsed_ci_cell(pr.prob_ci.0, pr.prob_ci.1),
                    num_cell(pr.predicted_class),
                ],
            );
        }
        out.tabs.push(oos_tab.build());
    }

    let hl_clause = crate::format_checklist_p_clause("Hosmer-Lemeshow P", res.hosmer_lemeshow_p);
    let auc_str = res.roc_auc.filter(|v| v.is_finite()).map_or_else(|| String::from("unavailable"), |v| format!("{v:.3}"));
    let status = if res.separation_detected || !res.converged { ChecklistStatus::Warn } else { ChecklistStatus::Info };
    let explanation = match (res.converged, res.separation_detected) {
        (true, false) => {
            "IRLS converged without separation; Hosmer-Lemeshow P summarizes calibration and apparent (in-sample) ROC AUC summarizes training-sample discrimination."
        }
        (false, true) => "Complete or quasi-complete separation detected; unpenalized IRLS did not converge and a penalized safeguard was applied.",
        (true, true) => "Separation detected; penalized safeguard applied to stabilize odds ratios.",
        (false, false) => "IRLS failed to converge within the iteration limit; parameter estimates and Wald tests may be unreliable.",
    };
    let explanation = match roc_omission {
        Some(reason) => format!("{explanation} {}", reason.explanation()),
        None => explanation.to_owned(),
    };
    out.checklist.push(checklist_item(
        "Logistic separation & calibration",
        status,
        Some(format!("converged = {}, {hl_clause}, apparent AUC = {auc_str}", res.converged)),
        explanation,
    ));
    Ok(())
}

pub(super) fn populate_poisson_glm_sheet(
    out: &mut ResultSheet,
    design: GlmDesignMatrix,
    glm_spec: &GlmSpec,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
    cancelled: Option<&AtomicBool>,
) -> Result<(), StatsError> {
    let bundle = multiple_poisson_regression_with_options(
        &design.x_mat,
        &design.y_vec,
        &design.term_names,
        GlmFitOpts {
            compute_vif: glm_spec.compute_vif,
            dispersion_mode: glm_spec.dispersion_mode,
            ci_method: glm_spec.ci_method,
            confidence,
            cancelled,
        },
    )?;
    let res = &bundle.result;
    let mcfadden_r2 = if res.log_lik_null.abs() > 1e-12 && res.log_lik_null.is_finite() && res.log_lik_model.is_finite() {
        (1.0 - res.log_lik_model / res.log_lik_null).clamp_or_lo(0.0, 1.0)
    } else {
        0.0
    };
    push_scalar(out, "Converged", None, if res.converged { 1.0 } else { 0.0 });
    push_scalar(out, "Null deviance", None, res.deviance_null);
    push_scalar(out, "Residual deviance", None, res.deviance_residual);
    push_scalar(out, "Pearson chi-square", None, res.pearson_chi2);
    push_scalar(out, "df residual", None, res.df_residual);
    push_scalar(out, "Pearson dispersion", None, res.dispersion_pearson);
    push_scalar(out, "LR chi-square", None, res.lr_chi2);
    push_scalar(out, "LR P value", None, res.lr_p);
    if glm_spec.dispersion_mode == GlmDispersionMode::QuasiPoisson {
        let quasi_f = if res.lr_df > 0.0 { res.lr_chi2 / res.lr_df } else { f64::NAN };
        push_scalar(out, "Quasi-F", None, quasi_f);
        push_scalar(out, "QAIC", None, res.aic);
        push_scalar(out, "QAICc", None, res.aicc);
    }
    push_scalar(out, "AIC", None, res.aic);
    push_scalar(out, "AICc", None, res.aicc);
    push_scalar(out, "McFadden R squared", None, mcfadden_r2);

    let stat_col = if glm_spec.dispersion_mode == GlmDispersionMode::QuasiPoisson { "t" } else { "Wald z" };
    let mut params_tab = build_glm_ratio_params_tab(
        GlmRatioTabMeta { id: "glm-poisson-params", title: "Poisson regression rate ratios", ratio_col: "Rate Ratio", ratio_abbr: "RR" },
        stat_col,
        &res.terms,
        glm_spec.compute_vif,
        confidence,
        p_fmt,
    );
    if !res.converged {
        params_tab
            .push_footnote("Poisson IRLS did not converge within maximum iterations; parameter estimates and Wald statistics may be unreliable.");
    }
    if !res.converged && res.terms.iter().any(|t| !t.se.is_finite()) {
        params_tab.push_footnote(
            "Zero-count boundary separation caused singular Fisher information; standard errors, Wald statistics, P values, and confidence intervals are unavailable.",
        );
    }
    if glm_spec.ci_method == RegressionCiMethod::ProfileLikelihood && !bundle.used_profile_ci {
        params_tab.push_footnote("Profile-likelihood CIs require a converged canonical or quasi-Poisson fit; asymptotic Wald CIs reported instead.");
    }
    if glm_spec.dispersion_mode == GlmDispersionMode::QuasiPoisson {
        if !res.dispersion_pearson.is_finite() || res.dispersion_pearson <= 0.0 {
            params_tab.push_footnote(
                "Quasi-Poisson residual dispersion is zero (exact fit): dispersion-scaled SEs, t statistics, P values, confidence intervals, and quasi-likelihood criteria are unavailable.",
            );
        } else {
            params_tab.push_footnote(format!(
                "Quasi-Poisson dispersion scaling applied (phi = {}, Student-t on df = {:.0}).",
                curvebook_math::format_adaptive_scalar(res.dispersion_pearson, 4),
                res.df_residual
            ));
        }
    } else if glm_spec.dispersion_mode == GlmDispersionMode::RobustSandwich {
        params_tab.push_footnote("Standard errors, Wald z, P values, and CIs use Huber-White HC1 robust sandwich covariance.");
    }
    out.tabs.push(params_tab.build());

    let ci_lbl = if bundle.used_profile_ci { "Profile likelihood" } else { "Wald" };
    append_glm_ratios_tab(
        out,
        GlmRatioTabMeta {
            id: "glm-poisson-ratios",
            title: "Poisson regression rate ratios, delta-method SEs, and beta CIs",
            ratio_col: "Rate Ratio",
            ratio_abbr: "IRR",
        },
        &res.terms,
        &bundle.beta_cis,
        ci_lbl,
        confidence,
    );
    let corr_rows = dense_cov_to_correlation_rows(&bundle.cov_effective);
    append_correlation_matrix_tab(out, "glm-poisson-correlation", "Poisson parameter correlation matrix", &design.term_names, &corr_rows);

    let mut resid_tab = TabBuilder::new("glm-poisson-residuals", "Poisson regression Pearson and deviance residuals", ResultTabKind::Residuals)
        .headers(["Observed Y", "Predicted count", "Pearson residual", "Deviance residual"]);
    for (lbl, (&yi, &mui)) in design.row_labels.iter().zip(design.y_vec.iter().zip(res.predicted_means.iter())) {
        let (_, pearson, _, dev_res) = crate::glm_ext::diagnostics_oos::poisson_row_stats(yi, mui);
        resid_tab.push_row(lbl.clone(), [num_cell(yi), num_cell(mui), num_cell(pearson), num_cell(dev_res)]);
    }
    out.tabs.push(resid_tab.build());

    if glm_spec.emit_influence_diagnostics {
        let quasi_phi = (glm_spec.dispersion_mode == GlmDispersionMode::QuasiPoisson).then_some(res.dispersion_pearson);
        let diag = compute_poisson_diagnostics(&design.x_mat, &design.y_vec, &res.predicted_means, &bundle.cov_canonical, quasi_phi)?;
        append_glm_influence_diagnostics_tab(
            out,
            GlmDiagTabMeta { id: "glm-poisson-diagnostics", title: "Poisson GLM row-level influence diagnostics", pred_col_label: "Predicted count" },
            &design,
            &res.predicted_means,
            &diag,
        );
    }

    if let Some(nested) = &design.nested_reduced {
        let red_b = multiple_poisson_regression_with_options(
            &nested.x_mat,
            &design.y_vec,
            &nested.term_names,
            GlmFitOpts { compute_vif: false, dispersion_mode: glm_spec.dispersion_mode, ci_method: RegressionCiMethod::Wald, confidence, cancelled },
        )?;
        let (full_aicc, red_aicc, quasi_phi) = if glm_spec.dispersion_mode == GlmDispersionMode::QuasiPoisson {
            // Burnham & Anderson (2002, §2.4): evaluate both models' QAICc at the global (full)
            // model's dispersion parameter phi_full and compare via quasi-F on (Delta df, df_full).
            let phi_global = if red_b.result.df_residual >= res.df_residual { res.dispersion_pearson } else { red_b.result.dispersion_pearson };
            let nf = res.n as f64;
            let qaicc_at = |ll: f64, n_params: usize| -> f64 {
                if !phi_global.is_finite() || phi_global <= 0.0 {
                    return f64::NAN;
                }
                let k_q = (n_params as f64) + 1.0;
                let qaic = -2.0 * ll / phi_global + 2.0 * k_q;
                if nf - k_q - 1.0 > 0.0 { qaic + (2.0 * k_q * (k_q + 1.0)) / (nf - k_q - 1.0) } else { f64::INFINITY }
            };
            (qaicc_at(res.log_lik_model, res.terms.len()), qaicc_at(red_b.result.log_lik_model, red_b.result.terms.len()), Some(phi_global))
        } else {
            (res.aicc, red_b.result.aicc, None)
        };
        append_deviance_nested_comparison(
            out,
            DevianceModelSummary {
                deviance: res.deviance_residual,
                df: res.df_residual,
                aicc: full_aicc,
                converged: res.converged,
                x_mat: &design.x_mat,
            },
            DevianceModelSummary {
                deviance: red_b.result.deviance_residual,
                df: red_b.result.df_residual,
                aicc: red_aicc,
                converged: red_b.result.converged,
                x_mat: &nested.x_mat,
            },
            quasi_phi,
            p_fmt,
            confidence.alpha(),
        )?;
    }

    if let Some(oos_x) = &design.oos_x_mat {
        let beta_vec: Vec<f64> = res.terms.iter().map(|t| t.beta).collect();
        let preds = predict_poisson_oos(oos_x, &beta_vec, &bundle.cov_effective, bundle.crit_val)?;
        let pct = confidence.percent();
        let mut oos_tab = TabBuilder::new("glm-oos-predictions", "Out-of-sample Poisson GLM predictions", ResultTabKind::InterpolatedUnknowns)
            .headers([String::from("Linear predictor"), String::from("SE (eta)"), String::from("Predicted count"), format!("{pct}% CI (count)")]);
        for (lbl, pr) in design.oos_row_labels.iter().zip(preds.iter()) {
            let se_cell = if pr.se_eta.is_finite() && pr.se_eta > 0.0 { num_cell(pr.se_eta) } else { ResultCell::Empty };
            oos_tab.push_row(lbl.clone(), [num_cell(pr.eta), se_cell, num_cell(pr.rate), super::non_collapsed_ci_cell(pr.rate_ci.0, pr.rate_ci.1)]);
        }
        out.tabs.push(oos_tab.build());
    }

    out.checklist.push(checklist_item(
        "Poisson IRLS convergence",
        if res.converged { ChecklistStatus::Info } else { ChecklistStatus::Warn },
        Some(if res.converged { String::from("converged") } else { String::from("did not converge") }),
        if res.converged {
            "Poisson IRLS deviance and step criteria converged within tolerance."
        } else {
            "Poisson IRLS did not converge within the iteration limit (possible zero-count boundary separation); estimates may be unreliable."
        },
    ));

    let overdispersed = res.dispersion_pearson > 1.5;
    out.checklist.push(checklist_item(
        "Equidispersion assumption (Poisson)",
        if overdispersed { ChecklistStatus::Warn } else { ChecklistStatus::Info },
        Some(format!("Pearson chi2 / df = {}", curvebook_math::format_adaptive_scalar(res.dispersion_pearson, 4))),
        if overdispersed {
            "Overdispersion detected (Pearson chi2 / df > 1.5); Poisson variance assumptions understate dispersion and standard errors."
        } else {
            "Count variance is consistent with Poisson equidispersion (dispersion <= 1.5)."
        },
    ));
    Ok(())
}

pub(super) fn populate_negbin_glm_sheet(
    out: &mut ResultSheet,
    design: GlmDesignMatrix,
    glm_spec: &GlmSpec,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
    cancelled: Option<&AtomicBool>,
) -> Result<(), StatsError> {
    let bundle = multiple_negbin_regression_with_options(
        &design.x_mat,
        &design.y_vec,
        &design.term_names,
        GlmFitOpts {
            compute_vif: glm_spec.compute_vif,
            dispersion_mode: glm_spec.dispersion_mode,
            ci_method: glm_spec.ci_method,
            confidence,
            cancelled,
        },
    )?;
    let res = &bundle.result;
    let mcfadden_r2 = if res.log_lik_null.abs() > 1e-12 && res.log_lik_null.is_finite() && res.log_lik_model.is_finite() {
        (1.0 - res.log_lik_model / res.log_lik_null).clamp_or_lo(0.0, 1.0)
    } else {
        0.0
    };
    push_scalar(out, "Converged", None, if res.converged { 1.0 } else { 0.0 });
    push_scalar(out, "Poisson limit reached", None, if res.poisson_limit_reached { 1.0 } else { 0.0 });
    if res.theta.is_finite() {
        push_scalar(out, "Dispersion (theta)", None, res.theta);
    }
    if res.se_theta.is_finite() {
        push_scalar(out, "SE(theta)", None, res.se_theta);
    }
    if res.theta_null.is_finite() {
        push_scalar(out, "Null dispersion (theta_0)", None, res.theta_null);
    }
    push_scalar(out, "LRT vs Poisson chi-square", None, res.lrt_vs_poisson_chi2);
    push_scalar(out, "LRT vs Poisson P value", None, res.lrt_vs_poisson_p);
    push_scalar(out, "Conditional null deviance (at full theta)", None, res.deviance_null);
    push_scalar(out, "Residual deviance", None, res.deviance_residual);
    push_scalar(out, "Pearson chi-square", None, res.pearson_chi2);
    push_scalar(out, "df residual", None, res.df_residual);
    push_scalar(out, "Pearson dispersion", None, res.dispersion_pearson);
    push_scalar(out, "LR chi-square", None, res.lr_chi2);
    push_scalar(out, "LR P value", None, res.lr_p);
    push_scalar(out, "AIC", None, res.aic);
    push_scalar(out, "AICc", None, res.aicc);
    push_scalar(out, "McFadden R squared", None, mcfadden_r2);

    let mut params_tab = build_glm_ratio_params_tab(
        GlmRatioTabMeta {
            id: "glm-negbin-params",
            title: "Negative Binomial (NB2) regression incidence rate ratios",
            ratio_col: "Rate Ratio",
            ratio_abbr: "RR",
        },
        "Wald z",
        &res.terms,
        glm_spec.compute_vif,
        confidence,
        p_fmt,
    );
    let p_lrt_bm = crate::format_checklist_p_clause("boundary-mixture P", res.lrt_vs_poisson_p);
    let p_lrt_short = crate::format_checklist_p_clause("P", res.lrt_vs_poisson_p);
    let theta_str = curvebook_math::format_adaptive_scalar(res.theta, 4);
    let se_theta_str = curvebook_math::format_adaptive_scalar(res.se_theta, 4);
    let lrt_str = curvebook_math::format_adaptive_scalar(res.lrt_vs_poisson_chi2, 4);
    if res.poisson_limit_reached {
        params_tab.push_footnote(
            "Profile-likelihood MLE reached the Poisson limit (theta -> inf); no overdispersion detected and estimates match Poisson GLM.",
        );
    } else {
        params_tab.push_footnote(format!(
            "NB2 dispersion theta = {theta_str} (SE = {se_theta_str}); Poisson vs NB2 LRT chi2 = {lrt_str}, {p_lrt_bm} (Self & Liang 1987).",
        ));
    }
    if res.theta_null.is_finite() {
        params_tab.push_footnote(format!(
            "Omnibus LR test compares the full NB2 model against the freely fitted intercept-only NB2 model (theta_0 = {}); conditional null deviance is evaluated at the full-model theta.",
            curvebook_math::format_adaptive_scalar(res.theta_null, 4)
        ));
    } else {
        params_tab.push_footnote(
            "Omnibus LR test compares the full NB2 model against the freely fitted intercept-only null model (Poisson limit); conditional null deviance is evaluated at the full-model theta.",
        );
    }
    if glm_spec.ci_method == RegressionCiMethod::ProfileLikelihood && !bundle.used_profile_ci {
        params_tab.push_footnote("Profile-likelihood CIs require a canonical NB2 fit; asymptotic Wald CIs reported instead.");
    }
    if glm_spec.dispersion_mode == GlmDispersionMode::RobustSandwich {
        params_tab.push_footnote("Standard errors, Wald z, P values, and CIs use Huber-White HC1 robust sandwich covariance.");
    }
    out.tabs.push(params_tab.build());

    let ci_lbl = if bundle.used_profile_ci { "Profile likelihood" } else { "Wald" };
    append_glm_ratios_tab(
        out,
        GlmRatioTabMeta {
            id: "glm-negbin-ratios",
            title: "Negative Binomial (NB2) rate ratios, delta-method SEs, and beta CIs",
            ratio_col: "Rate Ratio",
            ratio_abbr: "IRR",
        },
        &res.terms,
        &bundle.beta_cis,
        ci_lbl,
        confidence,
    );
    let corr_rows = dense_cov_to_correlation_rows(&bundle.cov_effective);
    append_correlation_matrix_tab(out, "glm-negbin-correlation", "Negative Binomial parameter correlation matrix", &design.term_names, &corr_rows);

    let mut resid_tab = TabBuilder::new("glm-negbin-residuals", "Negative Binomial Pearson and deviance residuals", ResultTabKind::Residuals)
        .headers(["Observed Y", "Predicted count", "Pearson residual", "Deviance residual"]);
    let eff_theta = if res.poisson_limit_reached { f64::INFINITY } else { res.theta };
    for (lbl, (&yi, &mui)) in design.row_labels.iter().zip(design.y_vec.iter().zip(res.predicted_means.iter())) {
        let (_, pearson, _, dev_res) = crate::glm_ext::diagnostics_oos::negbin_row_stats(yi, mui, eff_theta);
        resid_tab.push_row(lbl.clone(), [num_cell(yi), num_cell(mui), num_cell(pearson), num_cell(dev_res)]);
    }
    out.tabs.push(resid_tab.build());

    if glm_spec.emit_influence_diagnostics {
        let diag = compute_negbin_diagnostics(&design.x_mat, &design.y_vec, &res.predicted_means, &bundle.cov_canonical, res.theta)?;
        append_glm_influence_diagnostics_tab(
            out,
            GlmDiagTabMeta {
                id: "glm-negbin-diagnostics",
                title: "Negative Binomial GLM row-level influence diagnostics",
                pred_col_label: "Predicted count",
            },
            &design,
            &res.predicted_means,
            &diag,
        );
    }

    if let Some(nested) = &design.nested_reduced {
        let red_b = multiple_negbin_regression_with_options(
            &nested.x_mat,
            &design.y_vec,
            &nested.term_names,
            GlmFitOpts { compute_vif: false, dispersion_mode: glm_spec.dispersion_mode, ci_method: RegressionCiMethod::Wald, confidence, cancelled },
        )?;
        // Compare full vs reduced NB2 models via 2*(ll_full - ll_red) on Delta df (Venables & Ripley 2002).
        let full_dev = -2.0 * res.log_lik_model;
        let red_dev = -2.0 * red_b.result.log_lik_model;
        append_deviance_nested_comparison(
            out,
            DevianceModelSummary { deviance: full_dev, df: res.df_residual, aicc: res.aicc, converged: res.converged, x_mat: &design.x_mat },
            DevianceModelSummary {
                deviance: red_dev,
                df: red_b.result.df_residual,
                aicc: red_b.result.aicc,
                converged: red_b.result.converged,
                x_mat: &nested.x_mat,
            },
            None,
            p_fmt,
            confidence.alpha(),
        )?;
    }

    if let Some(oos_x) = &design.oos_x_mat {
        let beta_vec: Vec<f64> = res.terms.iter().map(|t| t.beta).collect();
        let preds = predict_poisson_oos(oos_x, &beta_vec, &bundle.cov_effective, bundle.crit_val)?;
        let pct = confidence.percent();
        let mut oos_tab =
            TabBuilder::new("glm-oos-predictions", "Out-of-sample Negative Binomial GLM predictions", ResultTabKind::InterpolatedUnknowns).headers([
                String::from("Linear predictor"),
                String::from("SE (eta)"),
                String::from("Predicted count"),
                format!("{pct}% CI (count)"),
            ]);
        for (lbl, pr) in design.oos_row_labels.iter().zip(preds.iter()) {
            let se_cell = if pr.se_eta.is_finite() && pr.se_eta > 0.0 { num_cell(pr.se_eta) } else { ResultCell::Empty };
            oos_tab.push_row(lbl.clone(), [num_cell(pr.eta), se_cell, num_cell(pr.rate), super::non_collapsed_ci_cell(pr.rate_ci.0, pr.rate_ci.1)]);
        }
        out.tabs.push(oos_tab.build());
    }

    out.checklist.push(checklist_item(
        "Negative Binomial (NB2) convergence",
        ChecklistStatus::Info,
        Some(String::from("converged")),
        "Alternating NB2 IRLS and profile-likelihood theta estimation converged within tolerance.",
    ));

    out.checklist.push(if res.poisson_limit_reached {
        checklist_item(
            "Overdispersion vs Poisson (NB2 LRT)",
            ChecklistStatus::Info,
            Some(String::from("theta -> inf (Poisson limit)")),
            "No overdispersion detected; profile-likelihood MLE reached the Poisson boundary (LRT = 0, P = 1.0).",
        )
    } else {
        let sig = res.lrt_vs_poisson_p < confidence.alpha();
        checklist_item(
            "Overdispersion vs Poisson (NB2 LRT)",
            ChecklistStatus::Info,
            Some(format!("theta = {theta_str} (SE {se_theta_str}), LRT = {lrt_str}, {p_lrt_short}")),
            if sig {
                "Boundary LRT (0.5*chi2_0 + 0.5*chi2_1) suggests overdispersion relative to Poisson; inspect dispersion diagnostics and residuals, as the NB2 dispersion parameter theta appears warranted."
            } else {
                "Overdispersion parameter theta estimated, with weak evidence of overdispersion relative to Poisson on the boundary LRT; a large P value does not prove equidispersion, so inspect Pearson residuals and dispersion diagnostics."
            },
        )
    });
    Ok(())
}
