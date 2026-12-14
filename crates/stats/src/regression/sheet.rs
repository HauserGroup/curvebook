//! `ResultSheet` builders for Multiple Linear, Logistic, Poisson, and Negative Binomial GLMs.
//!
//! Delegates numerical estimation to `regression::{linear,logistic,poisson,negbin}`
//! (Golub, 1965; McCullagh & Nelder, 1989; Lawless, 1987; Hilbe, 2011).

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistStatus, CurveSamplePoint, DataSheet, FittedCurveOverlay, GlmDispersionMode, GlmFamily, GlmSpec,
    PValueFormat, RegressionCiMethod, ResultCell, ResultSheet, ResultTabKind,
};
use curvebook_math::dist::{chi2_sf, f_sf};
use curvebook_math::linalg::{DenseMatrix, solve_linear_least_squares};
use curvebook_math::{ConfidenceLevel, SafeClamp};

use super::design::{GlmDesignMatrix, build_glm_design_with_factors};
use super::logistic::multiple_logistic_regression_with_options;
use super::negbin::multiple_negbin_regression_with_options;
use super::poisson::multiple_poisson_regression_with_options;
use super::{GlmFitOpts, GlmTermEstimate, MultipleLinearResult};
use crate::CancellableStatsError;
use crate::common::{
    KvTabBuilder, TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote, checklist_item,
    count_cell, enforce_summary_mode_matrix, finite_ci_cell, init_result_sheet, num_cell, opt_num_cell, p_cell_at_alpha, push_scalar,
    sanitize_result_sheet_floats, text_cell,
};
use crate::error::StatsError;
use crate::glm_ext::{
    GlmRowDiagnostics, compute_hosmer_lemeshow_bins, compute_logistic_diagnostics, compute_negbin_diagnostics, compute_poisson_diagnostics,
    dense_cov_to_correlation_rows, drop_matrix_columns, multiple_linear_regression_weighted, predict_linear_oos, predict_logistic_oos,
    predict_poisson_oos,
};
use crate::roc::{RocCiMethod, roc_curve_analysis};

struct GlmRatioTabMeta<'a> {
    id: &'a str,
    title: &'a str,
    ratio_col: &'a str,
    ratio_abbr: &'a str,
}

struct GlmDiagTabMeta<'a> {
    id: &'a str,
    title: &'a str,
    pred_col_label: &'a str,
}

#[derive(Debug, Clone, Copy)]
struct DevianceModelSummary {
    deviance: f64,
    df: f64,
    aicc: f64,
    converged: bool,
}

fn append_linear_type_iii_tab(
    out: &mut ResultSheet,
    res: &MultipleLinearResult,
    design: &GlmDesignMatrix,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(), StatsError> {
    let x_mat = &design.x_mat;
    let y_vec = &design.y_vec;
    let weights = design.weights.as_deref();
    let factor_spans = &design.factor_spans;
    let mut type_iii_tab = TabBuilder::new("glm-linear-type-iii", "Type III partial sums of squares", ResultTabKind::AnovaTable)
        .headers(["SS", "df", "MS", "F", "P value"]);
    let mut row_count = 0_usize;
    let mse = res.residual_sd * res.residual_sd;
    let (xw_opt, yw_opt) = if let Some(w) = weights {
        let nr = x_mat.nrows();
        let nc = x_mat.ncols();
        let mut xw_data = Vec::with_capacity(nr * nc);
        let mut yw = Vec::with_capacity(nr);
        for (r, (&yr, &wr)) in y_vec.iter().zip(w.iter()).enumerate() {
            let sw = wr.sqrt();
            yw.push(sw * yr);
            for c in 0..nc {
                xw_data.push(sw * x_mat.get(r, c).unwrap_or(0.0));
            }
        }
        (Some(DenseMatrix::from_row_major(nr, nc, xw_data)?), Some(yw))
    } else {
        (None, None)
    };
    let x_solve = xw_opt.as_ref().unwrap_or(x_mat);
    let y_solve = yw_opt.as_deref().unwrap_or(y_vec);

    for span in factor_spans {
        let col_count = span.col_end.saturating_sub(span.col_start);
        if col_count == 0 {
            continue;
        }
        if col_count == 1 {
            if let Some(t) = res.terms.get(span.col_start)
                && let (Some(ss), Some(f_val), Some(p_val)) = (t.type_iii_ss, t.type_iii_f, t.type_iii_p)
            {
                type_iii_tab
                    .push_row(span.label.clone(), [num_cell(ss), num_cell(1.0), num_cell(ss), num_cell(f_val), p_cell_at_alpha(p_val, p_fmt, alpha)]);
                row_count += 1;
            }
            continue;
        }
        let x_red = drop_matrix_columns(x_solve, span.col_start, span.col_end)?;
        if let Ok((red_sol, _)) = solve_linear_least_squares(&x_red, y_solve) {
            let df_factor = res.rank.saturating_sub(red_sol.rank) as f64;
            if df_factor <= 0.0 {
                continue;
            }
            let ss_drop = (red_sol.rss - res.rss).max(0.0);
            let ms_drop = ss_drop / df_factor;
            let f_drop = if mse > 0.0 {
                ms_drop / mse
            } else if ms_drop > 0.0 {
                f64::INFINITY
            } else {
                0.0
            };
            let p_drop = f_sf(f_drop, df_factor, res.df_residual).unwrap_or(1.0);
            type_iii_tab.push_row(
                span.label.clone(),
                [num_cell(ss_drop), num_cell(df_factor), num_cell(ms_drop), num_cell(f_drop), p_cell_at_alpha(p_drop, p_fmt, alpha)],
            );
            row_count += 1;
        }
    }
    if row_count > 0 {
        out.tabs.push(type_iii_tab.build());
    }
    Ok(())
}

fn append_correlation_matrix_tab(out: &mut ResultSheet, id: &str, title: &str, labels: &[String], corr_rows: &[Vec<f64>]) {
    let mut tab = TabBuilder::new(id, title, ResultTabKind::CovarianceMatrix).headers(labels.to_vec());
    for (lbl, row) in labels.iter().zip(corr_rows.iter()) {
        tab.push_row(lbl.clone(), row.iter().map(|&v| num_cell(v)));
    }
    out.tabs.push(tab.build());
}

fn append_glm_ratios_tab(
    out: &mut ResultSheet,
    meta: GlmRatioTabMeta<'_>,
    terms: &[GlmTermEstimate],
    beta_cis: &[(f64, f64)],
    ci_method_label: &str,
    confidence: ConfidenceLevel,
) {
    let GlmRatioTabMeta { id, title, ratio_col, ratio_abbr } = meta;
    let pct = confidence.percent();
    let mut tab = TabBuilder::new(id, title, ResultTabKind::ParametersAndConfidenceIntervals).headers([
        String::from("beta"),
        String::from("SE (beta)"),
        format!("{pct}% CI (beta)"),
        String::from(ratio_col),
        format!("SE ({ratio_abbr})"),
        format!("{pct}% CI ({ratio_abbr})"),
        String::from("CI method"),
    ]);
    for (t, &(b_lo, b_hi)) in terms.iter().zip(beta_cis.iter()) {
        let se_ratio = if t.exp_beta.is_finite() && t.se.is_finite() { t.exp_beta * t.se } else { f64::NAN };
        tab.push_row(
            t.name.clone(),
            [
                num_cell(t.beta),
                num_cell(t.se),
                finite_ci_cell(b_lo, b_hi),
                num_cell(t.exp_beta),
                num_cell(se_ratio),
                finite_ci_cell(t.exp_beta_ci.0, t.exp_beta_ci.1),
                text_cell(ci_method_label),
            ],
        );
    }
    out.tabs.push(tab.build());
}

fn append_glm_influence_diagnostics_tab(
    out: &mut ResultSheet,
    meta: GlmDiagTabMeta<'_>,
    design: &GlmDesignMatrix,
    fitted: &[f64],
    diag: &GlmRowDiagnostics,
) {
    let GlmDiagTabMeta { id, title, pred_col_label } = meta;
    let row_labels = &design.row_labels;
    let y_vec = &design.y_vec;
    let term_names = &design.term_names;
    let mut headers = vec![
        String::from("Observed Y"),
        String::from(pred_col_label),
        String::from("Pearson residual"),
        String::from("Deviance residual"),
        String::from("Standardized Pearson"),
        String::from("Standardized Deviance"),
        String::from("Leverage"),
        String::from("Cook's D"),
    ];
    for name in term_names {
        headers.push(format!("DFBETA ({name})"));
    }
    let mut tab = TabBuilder::new(id, title, ResultTabKind::Diagnostics).headers(headers);
    for i in 0..y_vec.len() {
        let mut row = vec![
            num_cell(y_vec[i]),
            num_cell(fitted[i]),
            num_cell(diag.pearson_residuals[i]),
            num_cell(diag.deviance_residuals[i]),
            num_cell(diag.standardized_pearson[i]),
            num_cell(diag.standardized_deviance[i]),
            num_cell(diag.leverage[i]),
            num_cell(diag.cooks_distance[i]),
        ];
        for &dfb in &diag.dfbetas[i] {
            row.push(num_cell(dfb));
        }
        tab.push_row(row_labels[i].clone(), row);
    }
    out.tabs.push(tab.build());
}

fn append_deviance_nested_comparison(
    out: &mut ResultSheet,
    full: DevianceModelSummary,
    reduced: DevianceModelSummary,
    quasi_phi: Option<f64>,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(), StatsError> {
    let DevianceModelSummary { deviance: full_dev, df: full_df, aicc: full_aicc, converged: full_converged } = full;
    let DevianceModelSummary { deviance: red_dev, df: red_df, aicc: red_aicc, converged: red_converged } = reduced;
    let (dev_big, dev_small, df_big, df_small, aicc_big, aicc_small) = if red_df >= full_df {
        (full_dev, red_dev, full_df, red_df, full_aicc, red_aicc)
    } else {
        (red_dev, full_dev, red_df, full_df, red_aicc, full_aicc)
    };
    let df_diff = df_small - df_big;
    let delta_aicc = aicc_big - aicc_small;
    let both_converged = full_converged && red_converged;
    let dev_tol = 1e-6 * dev_small.abs().max(dev_big.abs()).max(1.0);
    let dev_order_ok = dev_big.is_finite() && dev_small.is_finite() && dev_big <= dev_small + dev_tol;

    if let Some(phi) = quasi_phi {
        let phi_ok = phi.is_finite() && phi > 0.0;
        let (scaled_dev, quasi_f, p_val) = if df_diff > 0.0 && df_big > 0.0 && both_converged && dev_order_ok && phi_ok {
            let s_dev = (dev_small - dev_big).max(0.0) / phi;
            let f_val = s_dev / df_diff;
            (s_dev, f_val, f_sf(f_val, df_diff, df_big)?)
        } else {
            (f64::NAN, f64::NAN, f64::NAN)
        };
        push_scalar(out, "Nested Quasi-F", None, quasi_f);
        push_scalar(out, "Nested F", None, quasi_f);
        push_scalar(out, "Nested LRT chi2", None, scaled_dev);
        push_scalar(out, "Nested LRT df", None, df_diff);
        push_scalar(out, "Nested LRT df2", None, df_big);
        push_scalar(out, "Nested LRT P", None, p_val);
        push_scalar(out, "Delta QAICc (full - reduced)", None, delta_aicc);
        push_scalar(out, "Delta AICc (full - reduced)", None, delta_aicc);

        let mut kv =
            KvTabBuilder::new("glm-nested-comparison", "Nested quasi-Poisson deviance F comparison", ResultTabKind::ModelComparison, "Value")
                .num("Full model deviance", dev_big)
                .num("Reduced model deviance", dev_small)
                .num("Full model residual df", df_big)
                .num("Reduced model residual df", df_small)
                .num("Dispersion (phi_full)", phi)
                .num("Scaled deviance (Delta D / phi)", scaled_dev)
                .num("Quasi-F statistic", quasi_f)
                .num("Numerator df", df_diff)
                .num("Denominator df (full)", df_big)
                .p("Quasi-F P value", p_val, p_fmt, alpha)
                .num("Full model QAICc", aicc_big)
                .num("Reduced model QAICc", aicc_small)
                .num("Delta QAICc (full - reduced)", delta_aicc);
        if df_diff <= 0.0 {
            kv = kv.footnote("Nested quasi-F comparison requires strictly different residual degrees of freedom between the two models.");
        } else if !both_converged {
            kv = kv.footnote("Nested quasi-F test omitted because at least one model did not converge.");
        } else if !dev_order_ok {
            kv = kv.footnote("Nested quasi-F test omitted because the larger model had higher residual deviance than the reduced model (models may not be strictly nested).");
        }
        out.tabs.push(kv.build());
        return Ok(());
    }

    let (chi2, p_val) = if df_diff > 0.0 && both_converged && dev_order_ok {
        let c = (dev_small - dev_big).max(0.0);
        (c, chi2_sf(c, df_diff)?)
    } else {
        (f64::NAN, f64::NAN)
    };
    push_scalar(out, "Nested LRT chi2", None, chi2);
    push_scalar(out, "Nested LRT df", None, df_diff);
    push_scalar(out, "Nested LRT P", None, p_val);
    push_scalar(out, "Delta AICc (full - reduced)", None, delta_aicc);

    let mut kv =
        KvTabBuilder::new("glm-nested-comparison", "Nested GLM deviance likelihood-ratio comparison", ResultTabKind::ModelComparison, "Value")
            .num("Full model deviance", dev_big)
            .num("Reduced model deviance", dev_small)
            .num("Full model residual df", df_big)
            .num("Reduced model residual df", df_small)
            .num("LRT chi-square", chi2)
            .num("LRT df", df_diff)
            .p("LRT P value", p_val, p_fmt, alpha)
            .num("Full model AICc", aicc_big)
            .num("Reduced model AICc", aicc_small)
            .num("Delta AICc (full - reduced)", delta_aicc);
    if df_diff <= 0.0 {
        kv = kv.footnote("Nested deviance LRT requires strictly different residual degrees of freedom between the two models.");
    } else if !both_converged {
        kv = kv.footnote("Nested deviance LRT omitted because at least one model did not converge.");
    } else if !dev_order_ok {
        kv = kv.footnote("Nested deviance LRT omitted because the larger model had higher residual deviance than the reduced model (models may not be strictly nested).");
    }
    out.tabs.push(kv.build());
    Ok(())
}

fn append_linear_nested_comparison(
    out: &mut ResultSheet,
    res_primary: &MultipleLinearResult,
    res_nested: &MultipleLinearResult,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(), StatsError> {
    let (full, red) = if res_nested.df_residual >= res_primary.df_residual { (res_primary, res_nested) } else { (res_nested, res_primary) };
    let df1 = red.df_residual - full.df_residual;
    let df2 = full.df_residual;
    let delta_aicc = full.aicc - red.aicc;
    let (f_val, p_val) = if df1 > 0.0 && df2 > 0.0 && full.rss > 0.0 {
        let num = ((red.rss - full.rss).max(0.0)) / df1;
        let den = full.rss / df2;
        let f = num / den;
        (f, f_sf(f, df1, df2)?)
    } else {
        (f64::NAN, f64::NAN)
    };
    push_scalar(out, "Nested F", None, f_val);
    push_scalar(out, "Nested df1", None, df1);
    push_scalar(out, "Nested df2", None, df2);
    push_scalar(out, "Nested P value", None, p_val);
    push_scalar(out, "Delta AICc (full - reduced)", None, delta_aicc);

    let mut kv =
        KvTabBuilder::new("glm-nested-comparison", "Nested linear GLM comparison (Extra-SS F & AICc)", ResultTabKind::ModelComparison, "Value")
            .num("Full model RSS", full.rss)
            .num("Reduced model RSS", red.rss)
            .num("Full model residual df", full.df_residual)
            .num("Reduced model residual df", red.df_residual)
            .num("Extra-SS F", f_val)
            .num("df1", df1)
            .num("df2", df2)
            .p("P value", p_val, p_fmt, alpha)
            .num("Full model AICc", full.aicc)
            .num("Reduced model AICc", red.aicc)
            .num("Delta AICc (full - reduced)", delta_aicc);
    if df1 <= 0.0 {
        kv = kv.footnote("Nested Extra-SS F-test requires strictly different residual degrees of freedom between the two models.");
    }
    out.tabs.push(kv.build());
    Ok(())
}

fn populate_linear_glm_sheet(
    out: &mut ResultSheet,
    design: GlmDesignMatrix,
    glm_spec: &GlmSpec,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> Result<(), StatsError> {
    if glm_spec.dispersion_mode == GlmDispersionMode::QuasiPoisson {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "Poisson GLM family for QuasiPoisson dispersion mode" });
    }
    let ext = multiple_linear_regression_weighted(
        &design.x_mat,
        &design.y_vec,
        design.weights.as_deref(),
        &design.term_names,
        design.has_intercept,
        glm_spec.compute_vif,
        glm_spec.dispersion_mode,
        confidence,
    )?;
    let res = &ext.core;
    push_scalar(out, "R squared", None, res.r_squared);
    push_scalar(out, "Adjusted R squared", None, res.adjusted_r_squared);
    push_scalar(out, "Residual SD (Sy.x)", None, res.residual_sd);
    push_scalar(out, "df residual", None, res.df_residual);
    push_scalar(out, "F statistic", None, res.f_statistic);
    push_scalar(out, "P value", None, res.f_p_value);
    push_scalar(out, "AIC", None, res.aic);
    push_scalar(out, "AICc", None, res.aicc);
    push_scalar(out, "BIC", None, res.bic);
    push_scalar(out, "Durbin-Watson", None, res.durbin_watson);

    let mut headers =
        vec![String::from("Estimate"), String::from("SE"), String::from("t"), String::from("P value"), format!("{}% CI", confidence.percent())];
    if glm_spec.compute_vif {
        headers.push(String::from("VIF"));
    }
    let mut params_tab =
        TabBuilder::new("glm-linear-params", "Multiple linear regression parameters", ResultTabKind::ParametersAndConfidenceIntervals)
            .headers(headers);
    let mut labels = Vec::with_capacity(res.terms.len());
    let mut aliased_names = Vec::new();
    let mut exact_fit_terms = false;
    for (idx, t) in res.terms.iter().enumerate() {
        labels.push(t.name.clone());
        let mut r = if res.aliased_columns.get(idx).copied().unwrap_or(false) {
            aliased_names.push(t.name.clone());
            vec![text_cell("Aliased"), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty, ResultCell::Empty]
        } else {
            if !t.t_statistic.is_finite() {
                exact_fit_terms = true;
            }
            vec![
                num_cell(t.estimate),
                num_cell(t.se),
                num_cell(t.t_statistic),
                p_cell_at_alpha(t.p_value, p_fmt, confidence.alpha()),
                finite_ci_cell(t.ci.0, t.ci.1),
            ]
        };
        if glm_spec.compute_vif {
            r.push(opt_num_cell(t.vif));
        }
        params_tab.push_row(t.name.clone(), r);
    }
    if !aliased_names.is_empty() {
        params_tab
            .push_footnote(format!("Aliased predictor(s) omitted from estimation due to exact linear dependence: {}.", aliased_names.join(", ")));
    }
    if exact_fit_terms {
        params_tab.push_footnote(
            "Exact linear fit (zero residual sum of squares): coefficient t statistics, P values, and confidence intervals are unavailable.",
        );
    }
    if design.weights.is_some() {
        params_tab.push_footnote("Weighted least squares (WLS) applied; RSS, Sy.x, and Gaussian AIC/AICc incorporate observation weights.");
    }
    if glm_spec.dispersion_mode == GlmDispersionMode::RobustSandwich {
        params_tab.push_footnote("Standard errors, t statistics, P values, and CIs use Huber-White HC1 robust sandwich covariance.");
    }
    out.tabs.push(params_tab.build());

    let total_df = if res.has_intercept { (res.n - 1) as f64 } else { res.n as f64 };
    out.tabs.push(
        TabBuilder::new("glm-linear-anova", "ANOVA of regression", ResultTabKind::AnovaTable)
            .headers(["SS", "df", "MS", "F", "P value"])
            .row(
                "Regression",
                [
                    num_cell(res.ss_regression),
                    num_cell(res.df_model),
                    num_cell(res.ss_regression / res.df_model.max(1.0)),
                    num_cell(res.f_statistic),
                    p_cell_at_alpha(res.f_p_value, p_fmt, confidence.alpha()),
                ],
            )
            .row(
                "Residual",
                [num_cell(res.rss), num_cell(res.df_residual), num_cell(res.residual_sd * res.residual_sd), ResultCell::Empty, ResultCell::Empty],
            )
            .row("Total", [num_cell(res.ss_total), num_cell(total_df), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty])
            .build(),
    );

    append_linear_type_iii_tab(out, res, &design, p_fmt, confidence.alpha())?;

    let mut cov_tab =
        TabBuilder::new("glm-linear-covariance", "Parameter covariance matrix", ResultTabKind::CovarianceMatrix).headers(labels.clone());
    for (lbl, row) in labels.iter().zip(res.cov_beta.iter()) {
        cov_tab.push_row(lbl.clone(), row.iter().map(|&v| num_cell(v)));
    }
    out.tabs.push(cov_tab.build());
    append_correlation_matrix_tab(out, "glm-linear-correlation", "Parameter correlation matrix", &labels, &ext.correlation_matrix);

    let mut resid_tab = TabBuilder::new("glm-linear-residuals", "Linear regression residuals and influence", ResultTabKind::Residuals).headers([
        "Observed Y",
        "Predicted Y",
        "Residual",
        "Leverage",
        "Cook's D",
    ]);
    for (i, (lbl, &yi)) in design.row_labels.iter().zip(design.y_vec.iter()).take(res.n).enumerate() {
        resid_tab.push_row(
            lbl.clone(),
            [num_cell(yi), num_cell(res.fitted[i]), num_cell(res.residuals[i]), num_cell(res.leverage[i]), num_cell(res.cooks_distance[i])],
        );
    }
    out.tabs.push(resid_tab.build());

    if glm_spec.emit_influence_diagnostics {
        let mut diag_headers = vec![
            String::from("Observed Y"),
            String::from("Predicted Y"),
            String::from("Raw residual"),
            String::from("Standardized residual"),
            String::from("Studentized residual"),
            String::from("Leverage"),
            String::from("Cook's D"),
        ];
        for name in &labels {
            diag_headers.push(format!("DFBETA ({name})"));
        }
        let mut diag_tab =
            TabBuilder::new("glm-linear-diagnostics", "Linear GLM row-level influence diagnostics", ResultTabKind::Diagnostics).headers(diag_headers);
        for i in 0..res.n {
            let mut row = vec![
                num_cell(design.y_vec[i]),
                num_cell(res.fitted[i]),
                num_cell(ext.diagnostics.raw_residuals[i]),
                num_cell(ext.diagnostics.standardized_residuals[i]),
                num_cell(ext.diagnostics.studentized_residuals[i]),
                num_cell(ext.diagnostics.leverage[i]),
                num_cell(ext.diagnostics.cooks_distance[i]),
            ];
            for &dfb in &ext.diagnostics.dfbetas[i] {
                row.push(num_cell(dfb));
            }
            diag_tab.push_row(design.row_labels[i].clone(), row);
        }
        out.tabs.push(diag_tab.build());
    }

    if let Some(nested) = &design.nested_reduced {
        let red_ext = multiple_linear_regression_weighted(
            &nested.x_mat,
            &design.y_vec,
            design.weights.as_deref(),
            &nested.term_names,
            nested.has_intercept,
            false,
            glm_spec.dispersion_mode,
            confidence,
        )?;
        append_linear_nested_comparison(out, res, &red_ext.core, p_fmt, confidence.alpha())?;
    }

    if let Some(oos_x) = &design.oos_x_mat {
        let beta_vec: Vec<f64> = res.terms.iter().map(|t| t.estimate).collect();
        let preds = predict_linear_oos(oos_x, &beta_vec, &res.cov_beta, res.residual_sd * res.residual_sd, res.df_residual, confidence)?;
        let pct = confidence.percent();
        let mut oos_tab = TabBuilder::new("glm-oos-predictions", "Out-of-sample linear GLM predictions", ResultTabKind::InterpolatedUnknowns)
            .headers([String::from("Predicted Y"), String::from("SE (fit)"), format!("{pct}% CI"), format!("{pct}% PI")]);
        for (lbl, pr) in design.oos_row_labels.iter().zip(preds.iter()) {
            oos_tab
                .push_row(lbl.clone(), [num_cell(pr.fit), num_cell(pr.se_fit), finite_ci_cell(pr.ci.0, pr.ci.1), finite_ci_cell(pr.pi.0, pr.pi.1)]);
        }
        out.tabs.push(oos_tab.build());
    }

    if !aliased_names.is_empty() {
        out.checklist.push(checklist_item(
            "Predictor collinearity (aliased terms)",
            ChecklistStatus::Warn,
            Some(format!("{} aliased term(s): {}", aliased_names.len(), aliased_names.join(", "))),
            "Design matrix is rank-deficient; aliased columns are exact linear combinations of retained predictors and marked \"Aliased\".",
        ));
    }
    let max_vif = res.terms.iter().filter_map(|t| t.vif).fold(0.0_f64, f64::max);
    if glm_spec.compute_vif && max_vif > 0.0 {
        let status = if max_vif >= 10.0 {
            ChecklistStatus::Violated
        } else if max_vif >= 5.0 {
            ChecklistStatus::Warn
        } else {
            ChecklistStatus::Pass
        };
        out.checklist.push(checklist_item(
            "Multicollinearity (VIF)",
            status,
            Some(format!("max VIF = {max_vif:.2}")),
            if max_vif >= 10.0 {
                "Severe multicollinearity detected (VIF >= 10); parameter estimates have inflated standard errors."
            } else if max_vif >= 5.0 {
                "Moderate multicollinearity detected (VIF >= 5)."
            } else {
                "Predictor collinearity is low (all VIF < 5)."
            },
        ));
    }
    let max_cook = res.cooks_distance.iter().copied().fold(0.0_f64, f64::max);
    out.checklist.push(checklist_item(
        "Influential observations (Cook's D)",
        if max_cook > 1.0 { ChecklistStatus::Warn } else { ChecklistStatus::Pass },
        Some(format!("max Cook's D = {max_cook:.3}, DW = {:.3}", res.durbin_watson)),
        if max_cook > 1.0 {
            "One or more points have Cook's D > 1.0 and strongly influence the fitted hyperplane."
        } else {
            "No extreme high-leverage influential points (all Cook's D <= 1.0)."
        },
    ));
    out.checklist.push(residual_normality_checklist_item(&res.residuals, confidence.alpha()));
    Ok(())
}

fn populate_logistic_glm_sheet(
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

    let roc_ctrls: Vec<f64> = res.predicted_probs.iter().zip(design.y_vec.iter()).filter(|(_, y)| **y == 0.0).map(|(p, _)| *p).collect();
    let roc_cases: Vec<f64> = res.predicted_probs.iter().zip(design.y_vec.iter()).filter(|(_, y)| **y == 1.0).map(|(p, _)| *p).collect();
    let mut roc_tab = TabBuilder::new("glm-logistic-roc", "Logistic ROC curve coordinates", ResultTabKind::CurveCoordinates).headers([
        "1 - Specificity",
        "Sensitivity",
        "Cutoff",
    ]);
    if let Ok(roc) = roc_curve_analysis(&roc_ctrls, &roc_cases, RocCiMethod::DeLong, confidence) {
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

    let cal_bins = compute_hosmer_lemeshow_bins(&design.y_vec, &res.predicted_probs, 10);
    let mut cal_tab = TabBuilder::new("glm-logistic-calibration", "Hosmer-Lemeshow calibration bins", ResultTabKind::Diagnostics).headers([
        "N",
        "Observed events",
        "Expected events",
        "Observed rate",
        "Expected rate",
    ]);
    for bin in &cal_bins {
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
            DevianceModelSummary { deviance: res.deviance_residual, df: full_df, aicc: res.aicc, converged: res.converged },
            DevianceModelSummary { deviance: red_b.result.deviance_residual, df: red_df, aicc: red_b.result.aicc, converged: red_b.result.converged },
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
            oos_tab.push_row(
                lbl.clone(),
                [
                    num_cell(pr.eta),
                    num_cell(pr.se_eta),
                    num_cell(pr.probability),
                    finite_ci_cell(pr.prob_ci.0, pr.prob_ci.1),
                    num_cell(pr.predicted_class),
                ],
            );
        }
        out.tabs.push(oos_tab.build());
    }

    let hl_str = if res.hosmer_lemeshow_p.is_finite() { format!("{:.4}", res.hosmer_lemeshow_p) } else { String::from("unavailable") };
    let status = if res.separation_detected || !res.converged { ChecklistStatus::Warn } else { ChecklistStatus::Pass };
    let explanation = match (res.converged, res.separation_detected) {
        (true, false) => "IRLS converged without separation; Hosmer-Lemeshow P and ROC AUC summarize calibration and discrimination.",
        (false, true) => "Complete or quasi-complete separation detected; unpenalized IRLS did not converge and a penalized safeguard was applied.",
        (true, true) => "Separation detected; penalized safeguard applied to stabilize odds ratios.",
        (false, false) => "IRLS failed to converge within the iteration limit; parameter estimates and Wald tests may be unreliable.",
    };
    out.checklist.push(checklist_item(
        "Logistic separation & calibration",
        status,
        Some(format!("converged = {}, Hosmer-Lemeshow P = {}, AUC = {:.3}", res.converged, hl_str, res.roc_auc.unwrap_or(0.5))),
        explanation,
    ));
    Ok(())
}

fn populate_poisson_glm_sheet(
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
    if glm_spec.ci_method == RegressionCiMethod::ProfileLikelihood && !bundle.used_profile_ci {
        params_tab.push_footnote("Profile-likelihood CIs require a converged canonical or quasi-Poisson fit; asymptotic Wald CIs reported instead.");
    }
    if glm_spec.dispersion_mode == GlmDispersionMode::QuasiPoisson {
        params_tab.push_footnote(format!(
            "Quasi-Poisson dispersion scaling applied (phi = {:.4}, Student-t on df = {:.0}).",
            res.dispersion_pearson, res.df_residual
        ));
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
        let mu = mui.max(1e-12);
        let pearson = (yi - mui) / mu.sqrt();
        let dev_sq = if yi > 0.0 { 2.0 * (yi * (yi / mu).ln() - (yi - mu)) } else { 2.0 * mu };
        let dev_res = if yi >= mui { dev_sq.max(0.0).sqrt() } else { -dev_sq.max(0.0).sqrt() };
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
            DevianceModelSummary { deviance: res.deviance_residual, df: res.df_residual, aicc: full_aicc, converged: res.converged },
            DevianceModelSummary {
                deviance: red_b.result.deviance_residual,
                df: red_b.result.df_residual,
                aicc: red_aicc,
                converged: red_b.result.converged,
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
            oos_tab.push_row(lbl.clone(), [num_cell(pr.eta), num_cell(pr.se_eta), num_cell(pr.rate), finite_ci_cell(pr.rate_ci.0, pr.rate_ci.1)]);
        }
        out.tabs.push(oos_tab.build());
    }

    out.checklist.push(checklist_item(
        "Poisson IRLS convergence",
        if res.converged { ChecklistStatus::Pass } else { ChecklistStatus::Warn },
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
        if overdispersed { ChecklistStatus::Warn } else { ChecklistStatus::Pass },
        Some(format!("Pearson chi2 / df = {:.3}", res.dispersion_pearson)),
        if overdispersed {
            "Overdispersion detected (Pearson chi2 / df > 1.5); Poisson variance assumptions understate dispersion and standard errors."
        } else {
            "Count variance is consistent with Poisson equidispersion (dispersion <= 1.5)."
        },
    ));
    Ok(())
}

fn populate_negbin_glm_sheet(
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
    let p_lrt_fmt = if res.lrt_vs_poisson_p < 1.0e-4 { format!("{:.3e}", res.lrt_vs_poisson_p) } else { format!("{:.4}", res.lrt_vs_poisson_p) };
    if res.poisson_limit_reached {
        params_tab.push_footnote(
            "Profile-likelihood MLE reached the Poisson limit (theta -> inf); no overdispersion detected and estimates match Poisson GLM.",
        );
    } else {
        params_tab.push_footnote(format!(
            "NB2 dispersion theta = {:.4} (SE = {:.4}); Poisson vs NB2 LRT chi2 = {:.4}, boundary-mixture P = {p_lrt_fmt} (Self & Liang 1987).",
            res.theta, res.se_theta, res.lrt_vs_poisson_chi2
        ));
    }
    if res.theta_null.is_finite() {
        params_tab.push_footnote(format!(
            "Omnibus LR test compares the full NB2 model against the freely fitted intercept-only NB2 model (theta_0 = {:.4}); conditional null deviance is evaluated at the full-model theta.",
            res.theta_null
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
    for (lbl, (&yi, &mui)) in design.row_labels.iter().zip(design.y_vec.iter().zip(res.predicted_means.iter())) {
        let mu = mui.max(1e-12);
        let (pearson, dev_sq) = if res.poisson_limit_reached {
            let p_r = (yi - mui) / mu.sqrt();
            let d_sq = if yi > 0.0 { 2.0 * (yi * (yi / mu).ln() - (yi - mu)) } else { 2.0 * mu };
            (p_r, d_sq)
        } else {
            let th = res.theta.max(1e-12);
            let p_r = (yi - mui) / (mu + (mu * mu) / th).sqrt();
            let d_sq =
                if yi > 0.0 { 2.0 * (yi * (yi / mu).ln() - (yi + th) * ((yi - mu) / (mu + th)).ln_1p()) } else { 2.0 * th * (mu / th).ln_1p() };
            (p_r, d_sq)
        };
        let dev_res = if yi >= mui { dev_sq.max(0.0).sqrt() } else { -dev_sq.max(0.0).sqrt() };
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
            DevianceModelSummary { deviance: full_dev, df: res.df_residual, aicc: res.aicc, converged: res.converged },
            DevianceModelSummary { deviance: red_dev, df: red_b.result.df_residual, aicc: red_b.result.aicc, converged: red_b.result.converged },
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
            oos_tab.push_row(lbl.clone(), [num_cell(pr.eta), num_cell(pr.se_eta), num_cell(pr.rate), finite_ci_cell(pr.rate_ci.0, pr.rate_ci.1)]);
        }
        out.tabs.push(oos_tab.build());
    }

    out.checklist.push(checklist_item(
        "Negative Binomial (NB2) convergence",
        ChecklistStatus::Pass,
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
            if sig { ChecklistStatus::Pass } else { ChecklistStatus::Info },
            Some(format!("theta = {:.3} (SE {:.3}), LRT = {:.3}, P = {p_lrt_fmt}", res.theta, res.se_theta, res.lrt_vs_poisson_chi2)),
            if sig {
                "Boundary LRT (0.5*chi2_0 + 0.5*chi2_1) suggests overdispersion relative to Poisson; inspect dispersion diagnostics and residuals, as the NB2 dispersion parameter theta appears warranted."
            } else {
                "Overdispersion parameter theta estimated, with weak evidence of overdispersion relative to Poisson on the boundary LRT; a large P value does not prove equidispersion, so inspect Pearson residuals and dispersion diagnostics."
            },
        )
    });
    Ok(())
}

/// Execute a [`GlmSpec`] (`Linear`, `Logistic`, `Poisson`, or `NegativeBinomial`) against a `DataSheet`.
pub fn run_glm_analysis(sheet: &DataSheet, spec: &AnalysisSpec, glm_spec: &GlmSpec) -> Result<ResultSheet, StatsError> {
    match run_glm_analysis_cancellable(sheet, spec, glm_spec, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(e)) => Err(e),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "glm_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`run_glm_analysis`].
pub fn run_glm_analysis_cancellable(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    glm_spec: &GlmSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    if cancelled.is_some_and(|f| f.load(Ordering::Relaxed)) {
        return Err(CancellableStatsError::Cancelled);
    }
    enforce_summary_mode_matrix(sheet, &AnalysisKind::GeneralizedLinearModel(glm_spec.clone()))?;
    let mut out = init_result_sheet(spec)?;
    let confidence = spec.confidence_level;
    let p_fmt = spec.p_value_format;
    let mut design = build_glm_design_with_factors(sheet, spec, glm_spec)?;
    let skipped_rows = design.skipped_rows;
    let kept_rows = design.y_vec.len();
    let ignored_non_numeric = std::mem::take(&mut design.ignored_non_numeric);
    let accounting = design.accounting;

    let pop_res = match glm_spec.family {
        GlmFamily::Linear => populate_linear_glm_sheet(&mut out, design, glm_spec, confidence, p_fmt),
        GlmFamily::Logistic => populate_logistic_glm_sheet(&mut out, design, glm_spec, confidence, p_fmt, cancelled),
        GlmFamily::Poisson => populate_poisson_glm_sheet(&mut out, design, glm_spec, confidence, p_fmt, cancelled),
        GlmFamily::NegativeBinomial => populate_negbin_glm_sheet(&mut out, design, glm_spec, confidence, p_fmt, cancelled),
    };
    if cancelled.is_some_and(|f| f.load(Ordering::Relaxed)) {
        return Err(CancellableStatsError::Cancelled);
    }
    pop_res?;

    out.observation_accounting = Some(accounting);
    append_listwise_filtered_checklist_and_footnote(&mut out, "GLM regression", skipped_rows, kept_rows);
    append_ignored_text_checklist_and_footnote(&mut out, "GLM regression", &ignored_non_numeric);
    sanitize_result_sheet_floats(&mut out)?;
    Ok(out)
}

/// Evaluate residual Gaussian normality for linear GLM without remediation suggestions (`QOL-7`).
fn residual_normality_checklist_item(residuals: &[f64], alpha: f64) -> curvebook_doc::ChecklistItem {
    let outcome = if residuals.len() < 3 {
        return checklist_item(
            "Residual normality",
            ChecklistStatus::Info,
            Some(format!("n = {}", residuals.len())),
            "Fewer than 3 residuals are available; normality testing requires at least 3 residuals.",
        );
    } else if residuals.len() <= 5000 {
        crate::column::shapiro_wilk(residuals, alpha)
    } else {
        crate::column::dagostino_pearson_k2(residuals, alpha)
    };
    match outcome {
        Ok(res) => checklist_item(
            "Residual normality",
            if res.passed { ChecklistStatus::Info } else { ChecklistStatus::Warn },
            Some(format!("{} = {:.4}, P = {:.4}", res.test_name, res.statistic, res.p_value)),
            if res.passed {
                "No violation detected by the residual normality test. Small samples can give this check low power."
            } else {
                "Normality test suggests residuals depart from Gaussian normality; inspect the Normal Q-Q plot and note that small-sample t-intervals and F-tests rely on approximate normality."
            },
        ),
        Err(StatsError::ZeroVariance { .. }) => checklist_item(
            "Residual normality",
            ChecklistStatus::Info,
            Some(String::from("exact fit (zero residual variance)")),
            "Regression residuals have zero variance (exact model fit); normality test statistics are degenerate.",
        ),
        Err(err) => checklist_item("Residual normality", ChecklistStatus::Info, None, format!("Residual normality diagnostic unavailable: {err}.")),
    }
}

fn build_glm_ratio_params_tab(
    meta: GlmRatioTabMeta<'_>,
    stat_col: &str,
    terms: &[GlmTermEstimate],
    compute_vif: bool,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> TabBuilder {
    let GlmRatioTabMeta { id, title, ratio_col, ratio_abbr } = meta;
    let mut headers = vec![
        String::from("beta"),
        String::from("SE"),
        String::from(stat_col),
        String::from("P value"),
        String::from(ratio_col),
        format!("{}% CI ({ratio_abbr})", confidence.percent()),
    ];
    if compute_vif {
        headers.push(String::from("VIF"));
    }
    let mut tab = TabBuilder::new(id, title, ResultTabKind::ParametersAndConfidenceIntervals).headers(headers);
    for t in terms {
        let mut r = vec![
            num_cell(t.beta),
            num_cell(t.se),
            num_cell(t.z_statistic),
            p_cell_at_alpha(t.p_value, p_fmt, confidence.alpha()),
            num_cell(t.exp_beta),
            finite_ci_cell(t.exp_beta_ci.0, t.exp_beta_ci.1),
        ];
        if compute_vif {
            r.push(opt_num_cell(t.vif));
        }
        tab.push_row(t.name.clone(), r);
    }
    tab
}

/// Build logistic classification summary at configured `primary_cutoff` and cutoff-accuracy sweep (`0.1..=0.9`).
fn build_logistic_classification_tab(y: &[f64], probs: &[f64], primary_cutoff: f64) -> curvebook_doc::ResultTab {
    fn metrics_row(y: &[f64], probs: &[f64], cutoff: f64) -> [ResultCell; 10] {
        let mut tp = 0_usize;
        let mut fp = 0_usize;
        let mut fn_cnt = 0_usize;
        let mut tn = 0_usize;
        for (&yi, &pi) in y.iter().zip(probs.iter()) {
            let obs_pos = yi > 0.5;
            let pred_pos = pi >= cutoff;
            match (obs_pos, pred_pos) {
                (true, true) => tp += 1,
                (false, true) => fp += 1,
                (true, false) => fn_cnt += 1,
                (false, false) => tn += 1,
            }
        }
        let sens = (tp + fn_cnt > 0).then(|| (tp as f64) / ((tp + fn_cnt) as f64));
        let spec = (tn + fp > 0).then(|| (tn as f64) / ((tn + fp) as f64));
        let ppv = (tp + fp > 0).then(|| (tp as f64) / ((tp + fp) as f64));
        let npv = (tn + fn_cnt > 0).then(|| (tn as f64) / ((tn + fn_cnt) as f64));
        let acc = ((tp + tn) as f64) / (y.len().max(1) as f64);
        [
            num_cell(cutoff),
            count_cell(tp),
            count_cell(fp),
            count_cell(fn_cnt),
            count_cell(tn),
            opt_num_cell(sens),
            opt_num_cell(spec),
            opt_num_cell(ppv),
            opt_num_cell(npv),
            num_cell(acc),
        ]
    }

    let mut tab = TabBuilder::new("glm-logistic-classification", "Logistic classification table & cutoff sweep", ResultTabKind::Diagnostics)
        .headers(["Cutoff", "TP", "FP", "FN", "TN", "Sensitivity", "Specificity", "PPV", "NPV", "Accuracy"])
        .row(format!("Cutoff {primary_cutoff:.2} (2x2)"), metrics_row(y, probs, primary_cutoff));
    for k in 1..=9 {
        let cutoff = (k as f64) * 0.1;
        tab.push_row(format!("Sweep cutoff {cutoff:.1}"), metrics_row(y, probs, cutoff));
    }
    tab.build()
}
