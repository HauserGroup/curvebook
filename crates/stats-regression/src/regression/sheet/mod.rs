//! `ResultSheet` builders for Multiple Linear, Logistic, Poisson, and Negative Binomial GLMs.
//!
//! Delegates numerical estimation to `regression::{linear,logistic,poisson,negbin}`
//! (Golub, 1965; McCullagh & Nelder, 1989; Lawless, 1987; Hilbe, 2011).

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistStatus, DataSheet, GlmDispersionMode, GlmFamily, GlmSpec, GlmWeightSpec, PValueFormat, ResultCell,
    ResultSheet, ResultTabKind, WeightingScheme,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{chi2_sf, f_sf};
use curvebook_math::linalg::{DenseMatrix, solve_linear_least_squares};

mod families;

use super::design::{GlmDesignMatrix, build_glm_design_with_factors};
use super::irls_linalg::{pow2_scale_exp, scale_pow2};
use super::{GlmTermEstimate, MultipleLinearResult};
use crate::glm_ext::{
    GlmRowDiagnostics, LinearOosCovInfo, LinearRegressionOptions, OosPredictionWeight, ScaledLinearOosSpec, drop_matrix_columns,
    multiple_linear_regression_weighted_with_cov_info, predict_linear_oos_scaled,
};
use curvebook_stats_core::common::{
    KvTabBuilder, TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote, checklist_item,
    count_cell, enforce_summary_mode_matrix, finite_ci_cell, init_result_sheet, num_cell, opt_num_cell, p_cell_at_alpha, push_scalar,
    sanitize_result_sheet_floats, text_cell, values_equal_within_rounding,
};
use curvebook_stats_core::error::{CancellableStatsError, StatsError};
use curvebook_stats_core::primitives::normality::{dagostino_pearson_k2, shapiro_wilk};
use families::{populate_logistic_glm_sheet, populate_negbin_glm_sheet, populate_poisson_glm_sheet};

pub(super) struct GlmRatioTabMeta<'a> {
    pub(super) id: &'a str,
    pub(super) title: &'a str,
    pub(super) ratio_col: &'a str,
    pub(super) ratio_abbr: &'a str,
}

pub(super) struct GlmDiagTabMeta<'a> {
    pub(super) id: &'a str,
    pub(super) title: &'a str,
    pub(super) pred_col_label: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct DevianceModelSummary<'a> {
    pub(super) deviance: f64,
    pub(super) df: f64,
    pub(super) aicc: f64,
    pub(super) converged: bool,
    pub(super) x_mat: &'a DenseMatrix,
}

pub(super) fn non_collapsed_ci_cell(lo: f64, hi: f64) -> ResultCell {
    if lo.is_finite() && hi.is_finite() && (lo >= hi || values_equal_within_rounding(lo, hi)) {
        return ResultCell::Empty;
    }
    finite_ci_cell(lo, hi)
}

fn append_linear_type_iii_tab(
    out: &mut ResultSheet,
    res: &MultipleLinearResult,
    fit_info: &LinearOosCovInfo,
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
    // Scale y_solve by its own max magnitude (never by residual_sd) so mixed-magnitude groups
    // such as [1e-160..3e-160] vs [0.1; 3] or [1e160; 3] never overflow reduced least-squares RSS.
    let max_y_solve = y_solve.iter().filter(|v| v.is_finite()).map(|v| v.abs()).fold(0.0_f64, f64::max);
    let y_scale_exp = if max_y_solve > 0.0 && !(max_y_solve * max_y_solve).is_normal() { pow2_scale_exp(max_y_solve) } else { 0 };
    let y_scaled_owned: Option<Vec<f64>> = (y_scale_exp != 0).then(|| y_solve.iter().map(|&v| scale_pow2(v, y_scale_exp)).collect());
    let y_t3 = y_scaled_owned.as_deref().unwrap_or(y_solve);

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
        if let Ok((red_sol, _)) = solve_linear_least_squares(&x_red, y_t3) {
            let df_factor = res.rank.saturating_sub(red_sol.rank) as f64;
            if df_factor <= 0.0 {
                continue;
            }
            if fit_info.constant_response {
                type_iii_tab.push_row(
                    span.label.clone(),
                    [num_cell(0.0), num_cell(df_factor), num_cell(0.0), num_cell(0.0), p_cell_at_alpha(1.0, p_fmt, alpha)],
                );
                row_count += 1;
                continue;
            }
            let (ss_drop_s, ss_drop_raw) = if y_scale_exp != 0 {
                let sd_s = scale_pow2(res.residual_sd, y_scale_exp);
                let full_rss_s = (sd_s * sd_s) * res.df_residual;
                let d_s = (red_sol.rss - full_rss_s).max(0.0);
                let d_raw = scale_pow2(scale_pow2(d_s, -y_scale_exp), -y_scale_exp);
                (d_s, d_raw)
            } else {
                let d = (red_sol.rss - res.rss).max(0.0);
                (d, d)
            };
            let ms_drop_s = ss_drop_s / df_factor;
            let ms_drop_raw = ss_drop_raw / df_factor;
            let (f_drop, p_drop) = if fit_info.exact_fit {
                (f64::NAN, f64::NAN)
            } else if res.residual_sd.is_finite() && res.residual_sd > 0.0 {
                let rms_drop_raw = scale_pow2(ms_drop_s.max(0.0).sqrt(), -y_scale_exp);
                let ratio = rms_drop_raw / res.residual_sd;
                let f = ratio * ratio;
                if f.is_finite() { (f, f_sf(f, df_factor, res.df_residual).unwrap_or(1.0)) } else { (f64::NAN, f64::NAN) }
            } else if ms_drop_s > 0.0 {
                (f64::NAN, f64::NAN)
            } else {
                (0.0, 1.0)
            };
            type_iii_tab.push_row(
                span.label.clone(),
                [num_cell(ss_drop_raw), num_cell(df_factor), num_cell(ms_drop_raw), num_cell(f_drop), p_cell_at_alpha(p_drop, p_fmt, alpha)],
            );
            row_count += 1;
        }
    }
    if row_count > 0 {
        out.tabs.push(type_iii_tab.build());
    }
    Ok(())
}

pub(super) fn append_correlation_matrix_tab(out: &mut ResultSheet, id: &str, title: &str, labels: &[String], corr_rows: &[Vec<f64>]) {
    let mut tab = TabBuilder::new(id, title, ResultTabKind::CovarianceMatrix).headers(labels.to_vec());
    for (lbl, row) in labels.iter().zip(corr_rows.iter()) {
        tab.push_row(lbl.clone(), row.iter().map(|&v| num_cell(v)));
    }
    out.tabs.push(tab.build());
}

pub(super) fn append_glm_ratios_tab(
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
                non_collapsed_ci_cell(b_lo, b_hi),
                num_cell(t.exp_beta),
                num_cell(se_ratio),
                non_collapsed_ci_cell(t.exp_beta_ci.0, t.exp_beta_ci.1),
                text_cell(ci_method_label),
            ],
        );
    }
    out.tabs.push(tab.build());
}

pub(super) fn append_glm_influence_diagnostics_tab(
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

pub(super) fn append_deviance_nested_comparison(
    out: &mut ResultSheet,
    full: DevianceModelSummary<'_>,
    reduced: DevianceModelSummary<'_>,
    quasi_phi: Option<f64>,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(), StatsError> {
    let DevianceModelSummary { deviance: full_dev, df: full_df, aicc: full_aicc, converged: full_converged, x_mat: full_x } = full;
    let DevianceModelSummary { deviance: red_dev, df: red_df, aicc: red_aicc, converged: red_converged, x_mat: red_x } = reduced;
    let (dev_big, dev_small, df_big, df_small, aicc_big, aicc_small, x_big, x_small) = if red_df >= full_df {
        (full_dev, red_dev, full_df, red_df, full_aicc, red_aicc, full_x, red_x)
    } else {
        (red_dev, full_dev, red_df, full_df, red_aicc, full_aicc, red_x, full_x)
    };
    let df_diff = df_small - df_big;
    let delta_aicc = aicc_big - aicc_small;
    let both_converged = full_converged && red_converged;
    let dev_tol = 1e-6 * dev_small.abs().max(dev_big.abs()).max(1.0);
    let dev_order_ok = dev_big.is_finite() && dev_small.is_finite() && dev_big <= dev_small + dev_tol;
    let is_nested = curvebook_stats_core::primitives::regression::is_column_space_nested(x_big, x_small)?;

    if let Some(phi) = quasi_phi {
        let phi_ok = phi.is_finite() && phi > 0.0;
        let (scaled_dev, quasi_f, p_val) = if is_nested && df_diff > 0.0 && df_big > 0.0 && both_converged && dev_order_ok && phi_ok {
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
        if !is_nested {
            kv = kv.footnote("Nested quasi-F test omitted because the reduced design matrix column space is not nested inside the full model; compare models using QAICc.");
        } else if df_diff <= 0.0 {
            kv = kv.footnote("Nested quasi-F comparison requires strictly different residual degrees of freedom between the two models.");
        } else if !both_converged {
            kv = kv.footnote("Nested quasi-F test omitted because at least one model did not converge.");
        } else if !dev_order_ok {
            kv = kv.footnote("Nested quasi-F test omitted because the larger model had higher residual deviance than the reduced model (models may not be strictly nested).");
        }
        out.tabs.push(kv.build());
        return Ok(());
    }

    let (chi2, p_val) = if is_nested && df_diff > 0.0 && both_converged && dev_order_ok {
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
    if !is_nested {
        kv = kv.footnote("Nested deviance LRT omitted because the reduced design matrix column space is not nested inside the full model; compare models using AICc.");
    } else if df_diff <= 0.0 {
        kv = kv.footnote("Nested deviance LRT requires strictly different residual degrees of freedom between the two models.");
    } else if !both_converged {
        kv = kv.footnote("Nested deviance LRT omitted because at least one model did not converge.");
    } else if !dev_order_ok {
        kv = kv.footnote("Nested deviance LRT omitted because the larger model had higher residual deviance than the reduced model (models may not be strictly nested).");
    }
    out.tabs.push(kv.build());
    Ok(())
}

struct LinearNestedSide<'a> {
    res: &'a MultipleLinearResult,
    info: &'a LinearOosCovInfo,
    x: &'a DenseMatrix,
}

fn append_linear_nested_comparison(
    out: &mut ResultSheet,
    primary: LinearNestedSide<'_>,
    nested: LinearNestedSide<'_>,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(), StatsError> {
    let (full, red) = if nested.res.df_residual >= primary.res.df_residual { (primary, nested) } else { (nested, primary) };
    let df1 = red.res.df_residual - full.res.df_residual;
    let df2 = full.res.df_residual;
    let is_nested = if df1 > 0.0 { curvebook_stats_core::primitives::regression::is_column_space_nested(full.x, red.x)? } else { false };
    let constant_resp = full.info.constant_response || red.info.constant_response;

    // Power-of-2 scale residual SDs so nested Extra-SS F and Delta AICc remain scale-equivariant
    // at 1e-170 and 1e160 where raw RSS underflows to 0 or overflows to +Inf.
    let sd_max = full.res.residual_sd.max(red.res.residual_sd);
    let sd_exp = if sd_max.is_finite() && sd_max > 0.0 { pow2_scale_exp(sd_max) } else { 0 };
    let full_sd_s = scale_pow2(full.res.residual_sd, sd_exp);
    let red_sd_s = scale_pow2(red.res.residual_sd, sd_exp);
    let full_rss_s = (full_sd_s * full_sd_s) * full.res.df_residual;
    let red_rss_s = (red_sd_s * red_sd_s) * red.res.df_residual;
    let rss_tol_s = 1e-6 * red_rss_s.abs().max(full_rss_s.abs()).max(1e-30);
    let rss_order_ok = constant_resp || (red_rss_s.is_finite() && full_rss_s.is_finite() && red_rss_s + rss_tol_s >= full_rss_s);

    let delta_aicc = if !full.res.aicc.is_finite() || !red.res.aicc.is_finite() || constant_resp || full.info.exact_fit || red.info.exact_fit {
        f64::NAN
    } else if full_rss_s > 0.0 && red_rss_s > 0.0 {
        let nf = full.res.n as f64;
        let k_f = (full.res.rank + 1) as f64;
        let k_r = (red.res.rank + 1) as f64;
        if nf - k_f - 1.0 > 0.0 && nf - k_r - 1.0 > 0.0 {
            nf * (full_rss_s / red_rss_s).ln() + 2.0 * (k_f - k_r) + (2.0 * k_f * (k_f + 1.0)) / (nf - k_f - 1.0)
                - (2.0 * k_r * (k_r + 1.0)) / (nf - k_r - 1.0)
        } else {
            full.res.aicc - red.res.aicc
        }
    } else {
        full.res.aicc - red.res.aicc
    };

    let (f_val, p_val) = if df1 <= 0.0 || df2 <= 0.0 || !is_nested {
        (f64::NAN, f64::NAN)
    } else if constant_resp {
        (0.0, 1.0)
    } else if full.info.exact_fit {
        if red.info.exact_fit { (0.0, 1.0) } else { (f64::NAN, f64::NAN) }
    } else if full_rss_s > 0.0 && rss_order_ok {
        let num = ((red_rss_s - full_rss_s).max(0.0)) / df1;
        let den = full_rss_s / df2;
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
            .num("Full model RSS", full.res.rss)
            .num("Reduced model RSS", red.res.rss)
            .num("Full model residual df", full.res.df_residual)
            .num("Reduced model residual df", red.res.df_residual)
            .num("Extra-SS F", f_val)
            .num("df1", df1)
            .num("df2", df2)
            .p("P value", p_val, p_fmt, alpha)
            .num("Full model AICc", full.res.aicc)
            .num("Reduced model AICc", red.res.aicc)
            .num("Delta AICc (full - reduced)", delta_aicc);
    if df1 <= 0.0 {
        kv = kv.footnote("Nested Extra-SS F-test requires strictly different residual degrees of freedom between the two models.");
    } else if !is_nested {
        kv = kv.footnote("Nested Extra-SS F-test omitted because the candidate models are not nested (the smaller model's design columns do not lie in the column space of the larger model); compare models via AICc instead.");
    } else if full.info.exact_fit && !constant_resp && !red.info.exact_fit {
        kv = kv.footnote("Nested Extra-SS F-test and Delta AICc omitted because the full model achieves an exact zero-residual fit.");
    } else if !rss_order_ok {
        kv = kv.footnote("Nested Extra-SS F-test omitted because the larger model had higher residual sum of squares than the reduced model (models may not be strictly nested).");
    }
    out.tabs.push(kv.build());
    Ok(())
}

fn append_linear_oos_predictions(
    out: &mut ResultSheet,
    res: &crate::regression::MultipleLinearResult,
    oos_cov: &LinearOosCovInfo,
    design: &GlmDesignMatrix,
    glm_spec: &GlmSpec,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let Some(oos_x) = &design.oos_x_mat else {
        return Ok(());
    };
    let beta_vec: Vec<f64> = res.terms.iter().map(|t| t.estimate).collect();
    let weight_rule = match glm_spec.weights {
        GlmWeightSpec::None | GlmWeightSpec::Scheme(WeightingScheme::None) => OosPredictionWeight::Unit,
        GlmWeightSpec::Column(_) => OosPredictionWeight::Explicit(design.oos_explicit_weights.as_deref().unwrap_or(&[])),
        GlmWeightSpec::Scheme(scheme) => OosPredictionWeight::Scheme { scheme, x_first: design.oos_first_cont_x.as_deref() },
    };
    let preds = predict_linear_oos_scaled(&ScaledLinearOosSpec {
        x_new: oos_x,
        beta: &beta_vec,
        cov_scaled: &oos_cov.cov_scaled,
        cov_sd_exp: oos_cov.cov_sd_exp,
        residual_sd: res.residual_sd,
        df_resid: res.df_residual,
        exact_fit: oos_cov.exact_fit,
        confidence,
        weight_rule,
    })?;
    let pct = confidence.percent();
    let mut oos_tab = TabBuilder::new("glm-oos-predictions", "Out-of-sample linear GLM predictions", ResultTabKind::InterpolatedUnknowns).headers([
        String::from("Predicted Y"),
        String::from("SE (fit)"),
        format!("{pct}% CI"),
        format!("{pct}% PI"),
    ]);
    for (lbl, pr) in design.oos_row_labels.iter().zip(preds.iter()) {
        oos_tab.push_row(lbl.clone(), [num_cell(pr.fit), num_cell(pr.se_fit), finite_ci_cell(pr.ci.0, pr.ci.1), finite_ci_cell(pr.pi.0, pr.pi.1)]);
    }
    if oos_cov.exact_fit {
        oos_tab.push_footnote(
            "Exact linear fit or constant response (zero residual variance): out-of-sample confidence and prediction intervals are unavailable.",
        );
    }
    match glm_spec.weights {
        GlmWeightSpec::None | GlmWeightSpec::Scheme(WeightingScheme::None) => {}
        GlmWeightSpec::Column(_) => {
            oos_tab.push_footnote(
                "Weighted prediction intervals use each out-of-sample row's explicit positive weight (Var = MSE / w_new + Var_fit); rows without a positive weight omit the prediction interval.",
            );
        }
        GlmWeightSpec::Scheme(scheme) => {
            oos_tab.push_footnote(format!(
                "Weighted prediction intervals incorporate the model's {scheme:?} variance weighting evaluated at each out-of-sample point (Var = MSE / w_new + Var_fit); rows where w_new is undefined omit the prediction interval."
            ));
        }
    }
    out.tabs.push(oos_tab.build());
    Ok(())
}

fn build_linear_residuals_tab(design: &GlmDesignMatrix, res: &crate::regression::MultipleLinearResult) -> curvebook_doc::ResultTab {
    let mut resid_tab = TabBuilder::new("glm-linear-residuals", "Linear regression residuals and influence", ResultTabKind::Residuals).headers([
        "Observed Y",
        "Predicted Y",
        "Residual",
        "Leverage",
        "Cook's D",
        "X",
        "Weight",
        "Weighted Residual",
    ]);
    let single_x_col = match design.x_mat.ncols() {
        1 => Some(0),
        2 if design.has_intercept => Some(1),
        _ => None,
    };
    let has_nonunit_weights = design.weights.as_ref().is_some_and(|ws| ws.iter().any(|&w| w.is_finite() && (w - 1.0).abs() > 1e-12));
    for (i, (lbl, &yi)) in design.row_labels.iter().zip(design.y_vec.iter()).take(res.n).enumerate() {
        let xv = single_x_col.and_then(|c| design.x_mat.get(i, c)).unwrap_or(f64::NAN);
        let wi = design.weights.as_ref().and_then(|ws| ws.get(i).copied()).unwrap_or(1.0);
        let w_res = if wi.is_finite() && wi >= 0.0 && res.residuals[i].is_finite() { res.residuals[i] * wi.sqrt() } else { f64::NAN };
        resid_tab.push_row(
            lbl.clone(),
            [
                num_cell(yi),
                num_cell(res.fitted[i]),
                num_cell(res.residuals[i]),
                num_cell(res.leverage[i]),
                num_cell(res.cooks_distance[i]),
                if single_x_col.is_some() { num_cell(xv) } else { ResultCell::Empty },
                num_cell(wi),
                num_cell(w_res),
            ],
        );
    }
    if has_nonunit_weights {
        resid_tab.push_footnote("Weighted Residual = sqrt(Weight) * (Observed Y - Predicted Y).");
    }
    resid_tab.build()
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
    let (ext, oos_cov) = multiple_linear_regression_weighted_with_cov_info(
        &design.x_mat,
        &design.y_vec,
        design.weights.as_deref(),
        &design.term_names,
        LinearRegressionOptions {
            has_intercept: design.has_intercept,
            compute_vif: glm_spec.compute_vif,
            dispersion_mode: glm_spec.dispersion_mode,
            confidence,
        },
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
    if exact_fit_terms || !res.aic.is_finite() {
        params_tab.push_footnote(
            "Exact linear fit or constant response (zero residual variance): coefficient t statistics, P values, confidence intervals, and Gaussian information criteria (AIC, AICc, BIC) are unavailable.",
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
                    if res.df_model > 0.0 { num_cell(res.ss_regression / res.df_model) } else { ResultCell::Empty },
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

    append_linear_type_iii_tab(out, res, &oos_cov, &design, p_fmt, confidence.alpha())?;

    let mut cov_tab =
        TabBuilder::new("glm-linear-covariance", "Parameter covariance matrix", ResultTabKind::CovarianceMatrix).headers(labels.clone());
    for (lbl, row) in labels.iter().zip(res.cov_beta.iter()) {
        cov_tab.push_row(lbl.clone(), row.iter().map(|&v| num_cell(v)));
    }
    out.tabs.push(cov_tab.build());
    append_correlation_matrix_tab(out, "glm-linear-correlation", "Parameter correlation matrix", &labels, &ext.correlation_matrix);

    out.tabs.push(build_linear_residuals_tab(&design, res));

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
        let (red_ext, red_info) = multiple_linear_regression_weighted_with_cov_info(
            &nested.x_mat,
            &design.y_vec,
            design.weights.as_deref(),
            &nested.term_names,
            LinearRegressionOptions {
                has_intercept: nested.has_intercept,
                compute_vif: false,
                dispersion_mode: glm_spec.dispersion_mode,
                confidence,
            },
        )?;
        append_linear_nested_comparison(
            out,
            LinearNestedSide { res, info: &oos_cov, x: &design.x_mat },
            LinearNestedSide { res: &red_ext.core, info: &red_info, x: &nested.x_mat },
            p_fmt,
            confidence.alpha(),
        )?;
    }

    append_linear_oos_predictions(out, res, &oos_cov, &design, glm_spec, confidence)?;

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
            ChecklistStatus::Info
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
        if max_cook > 1.0 { ChecklistStatus::Warn } else { ChecklistStatus::Info },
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
        GlmFamily::Linear => {
            out.residual_definition = Some(curvebook_doc::ResidualDefinition::new(curvebook_doc::ResidualKind::PooledRaw, "Linear GLM (OLS)"));
            populate_linear_glm_sheet(&mut out, design, glm_spec, confidence, p_fmt)
        }
        GlmFamily::Logistic => {
            let def = curvebook_doc::ResidualDefinition::new(curvebook_doc::ResidualKind::GlmDeviance, "Logistic GLM (binomial logit)");
            out.residual_definition = Some(def.clone());
            out.checklist.push(curvebook_stats_core::residuals::build_residual_normality_checklist(
                &curvebook_stats_core::residuals::glm_residuals(def.kind, Vec::new(), &def.model_label),
                confidence.alpha(),
            ));
            populate_logistic_glm_sheet(&mut out, design, glm_spec, confidence, p_fmt, cancelled)
        }
        GlmFamily::Poisson => {
            let def = curvebook_doc::ResidualDefinition::new(curvebook_doc::ResidualKind::GlmDeviance, "Poisson GLM (log link)");
            out.residual_definition = Some(def.clone());
            out.checklist.push(curvebook_stats_core::residuals::build_residual_normality_checklist(
                &curvebook_stats_core::residuals::glm_residuals(def.kind, Vec::new(), &def.model_label),
                confidence.alpha(),
            ));
            populate_poisson_glm_sheet(&mut out, design, glm_spec, confidence, p_fmt, cancelled)
        }
        GlmFamily::NegativeBinomial => {
            let def = curvebook_doc::ResidualDefinition::new(curvebook_doc::ResidualKind::GlmDeviance, "Negative Binomial NB2 GLM (log link)");
            out.residual_definition = Some(def.clone());
            out.checklist.push(curvebook_stats_core::residuals::build_residual_normality_checklist(
                &curvebook_stats_core::residuals::glm_residuals(def.kind, Vec::new(), &def.model_label),
                confidence.alpha(),
            ));
            populate_negbin_glm_sheet(&mut out, design, glm_spec, confidence, p_fmt, cancelled)
        }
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
        shapiro_wilk(residuals, alpha)
    } else {
        dagostino_pearson_k2(residuals, alpha)
    };
    match outcome {
        Ok(res) => checklist_item(
            "Residual normality",
            if res.passed { ChecklistStatus::Info } else { ChecklistStatus::Warn },
            Some(format!(
                "{} = {}, {}",
                res.test_name,
                curvebook_math::format_adaptive_scalar(res.statistic, 4),
                crate::format_checklist_p_clause("P", res.p_value)
            )),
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

pub(super) fn build_glm_ratio_params_tab(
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
            non_collapsed_ci_cell(t.exp_beta_ci.0, t.exp_beta_ci.1),
        ];
        if compute_vif {
            r.push(opt_num_cell(t.vif));
        }
        tab.push_row(t.name.clone(), r);
    }
    tab
}

/// Build logistic classification summary at configured `primary_cutoff` and cutoff-accuracy sweep (`0.1..=0.9`).
pub(super) fn build_logistic_classification_tab(y: &[f64], probs: &[f64], primary_cutoff: f64) -> curvebook_doc::ResultTab {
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
