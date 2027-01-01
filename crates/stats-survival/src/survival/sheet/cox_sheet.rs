use curvebook_doc::{
    Cell, ChecklistStatus, CovariateProfile, CurveSamplePoint, FittedCurveOverlay, FormulaTerm, ModelFormulaSpec, MultipleVariablesTable,
    ObservationAccounting, ObservationAccountingKind, PValueFormat, RegressionCiMethod, ResultSheet, ResultTabKind, SurvivalStatus, VariableRole,
};
use curvebook_math::dist::chi2_sf;
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::{ConfidenceLevel, SafeClamp};

use super::super::{CoxBaselinePoint, CoxPhResult, CoxSubject};
use crate::cox_ext::{
    ResolvedSurvivalStatusCoding, SurvivalCellStatus, compute_cox_snell_rows, cox_aic_and_aicc_by_events, predict_cox_profile_survival,
};
use curvebook_stats_core::common::{
    KvTabBuilder, TabBuilder, checklist_item, ci_cell, finite_ci_cell, is_ignored_non_numeric_cell, num_cell, opt_num_cell, p_cell_at_alpha,
    push_scalar, record_omitted_row_reason, text_cell, values_equal_within_rounding,
};
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::formula_design::{
    AssembledMvPredictors, CategoricalCoding, FormulaPredictorColumn, OwnedFormulaPred, RetainedMvPred, assemble_mv_owned_predictors,
    build_level_index_map, collect_formula_columns, compile_formula_design, extract_mv_pred_cell, remap_formula_columns,
    resolve_mv_categorical_levels, validate_formula_predictor_columns,
};

#[derive(Debug, Clone, Copy)]
pub(super) struct CoxSheetFormatOpts {
    pub(super) requested_ci: RegressionCiMethod,
    pub(super) used_profile_ci: bool,
    pub(super) confidence: ConfidenceLevel,
    pub(super) p_fmt: PValueFormat,
}

pub(super) struct CoxDesignSpec<'a> {
    pub(super) time_column: usize,
    pub(super) status_column: usize,
    pub(super) predictor_columns: &'a [usize],
    pub(super) reference_levels: &'a [(usize, String)],
    pub(super) formula: Option<&'a ModelFormulaSpec>,
    pub(super) nested_comparison: Option<&'a ModelFormulaSpec>,
    pub(super) covariate_profiles: &'a [CovariateProfile],
    pub(super) status_coding: ResolvedSurvivalStatusCoding,
}

struct CoxRowCollectSpec<'a> {
    time_column: usize,
    status_column: usize,
    pred_cols: &'a [usize],
    required_mask: &'a [bool],
    is_cat: &'a [bool],
    status_coding: &'a ResolvedSurvivalStatusCoding,
}

pub(super) fn append_cox_ph_scalars_and_tabs(
    out: &mut ResultSheet,
    cox: &CoxPhResult,
    beta_cis: &[(f64, f64)],
    vifs: &[Option<f64>],
    opts: CoxSheetFormatOpts,
) {
    let CoxSheetFormatOpts { requested_ci, used_profile_ci, confidence, p_fmt } = opts;
    let (aic, aicc) = cox_aic_and_aicc_by_events(cox.log_lik_model, cox.covariates.len(), cox.n_events);
    let has_non_estimable = cox.covariates.iter().any(|c| !c.se.is_finite());
    push_scalar(out, "Converged", None, if cox.converged { 1.0 } else { 0.0 });
    push_scalar(out, "Iterations", None, cox.iterations as f64);
    push_scalar(out, "N", None, cox.n_subjects as f64);
    push_scalar(out, "Events", None, cox.n_events as f64);
    push_scalar(out, "Log-likelihood (null)", None, cox.log_lik_null);
    push_scalar(out, "Log-likelihood (model)", None, cox.log_lik_model);
    if let Some(c_index) = cox.concordance {
        push_scalar(out, "Concordance (C-index)", None, c_index);
    }
    push_scalar(out, "Comparable pairs", None, cox.comparable_pairs as f64);
    push_scalar(out, "Likelihood ratio chi2", None, cox.likelihood_ratio_chi2);
    push_scalar(out, "Likelihood ratio P", None, cox.likelihood_ratio_p);
    push_scalar(out, "Global Schoenfeld P", None, cox.global_schoenfeld_p);
    push_scalar(out, "AIC", None, aic);
    push_scalar(out, "AICc", None, aicc);

    let mut cox_tab = TabBuilder::new("cox-ph", "Cox Proportional Hazards Estimates", ResultTabKind::ParametersAndConfidenceIntervals).headers([
        String::from("beta"),
        String::from("SE"),
        String::from("Wald z"),
        String::from("P value"),
        String::from("Hazard Ratio"),
        format!("{}% CI (HR)", confidence.percent()),
        String::from("Schoenfeld P"),
    ]);
    let mut labels = Vec::with_capacity(cox.covariates.len());
    let mut hr_scale_unavail = false;
    for cov in &cox.covariates {
        labels.push(cov.name.clone());
        let estimable = cox.converged && cov.se.is_finite() && cov.se > 0.0;
        let hr_cell = if cov.beta.is_finite() && !cov.hazard_ratio.is_finite() {
            hr_scale_unavail = true;
            text_cell("Exceeds f64 range")
        } else {
            num_cell(cov.hazard_ratio)
        };
        let hr_ci_collapsed = !cov.hr_ci.0.is_finite() || !cov.hr_ci.1.is_finite() || values_equal_within_rounding(cov.hr_ci.0, cov.hr_ci.1);
        let hr_ci_cell = if estimable && hr_ci_collapsed {
            hr_scale_unavail = true;
            curvebook_doc::ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Unavailable, upper: curvebook_doc::CiBound::Unavailable }
        } else {
            ci_cell(cov.hr_ci.0, cov.hr_ci.1)
        };
        cox_tab.push_row(
            cov.name.clone(),
            [
                num_cell(cov.beta),
                num_cell(cov.se),
                num_cell(cov.z_statistic),
                p_cell_at_alpha(cov.p_value, p_fmt, confidence.alpha()),
                hr_cell,
                hr_ci_cell,
                p_cell_at_alpha(cov.schoenfeld_p, p_fmt, confidence.alpha()),
            ],
        );
    }
    if hr_scale_unavail {
        cox_tab.push_footnote(
            "Per-unit Hazard Ratio or HR CI exceeded floating-point precision/range at extreme covariate scale and is marked unavailable or \"Exceeds f64 range\"; Wald z and P values remain scale-invariant.",
        );
    }
    if !cox.converged || has_non_estimable {
        cox_tab.push_footnote(
            "Model did not converge or exhibited separation/collinearity; non-estimable SE, Wald Z/P, and HR CI bounds are omitted. Refer to Likelihood ratio P for the omnibus test.",
        );
    } else if !cox.global_schoenfeld_p.is_finite() {
        cox_tab.push_footnote(
            "Schoenfeld proportional-hazards residual test is non-estimable when fewer than 3 events (or fewer than 2 distinct event times) are observed.",
        );
    }
    if requested_ci == RegressionCiMethod::ProfileLikelihood && !used_profile_ci {
        cox_tab.push_footnote("Profile-likelihood CIs require a converged Cox PH fit; asymptotic Wald CIs reported instead.");
    }
    if cox.concordance.is_none() {
        cox_tab.push_footnote("Harrell's concordance index (C-index) is unavailable (\"—\") because 0 comparable subject pairs exist.");
    }
    out.tabs.push(cox_tab.build());

    let pct = confidence.percent();
    let ci_lbl = if used_profile_ci { "Profile likelihood" } else { "Wald" };
    let mut beta_ci_tab =
        TabBuilder::new("cox-beta-cis", "Cox Parameter CIs, Delta-Method SE(HR), and Covariate VIF", ResultTabKind::ParametersAndConfidenceIntervals)
            .headers([
                String::from("beta"),
                String::from("SE (beta)"),
                format!("{pct}% CI (beta)"),
                String::from("Hazard Ratio"),
                String::from("SE (HR)"),
                format!("{pct}% CI (HR)"),
                String::from("VIF"),
                String::from("CI method"),
            ]);
    for ((cov, &(b_lo, b_hi)), &vif) in cox.covariates.iter().zip(beta_cis.iter()).zip(vifs.iter()) {
        let estimable = cox.converged && cov.se.is_finite() && cov.se > 0.0;
        let se_hr = if cov.hazard_ratio.is_finite() && cov.se.is_finite() { cov.hazard_ratio * cov.se } else { f64::NAN };
        let hr_cell = if cov.beta.is_finite() && !cov.hazard_ratio.is_finite() { text_cell("Exceeds f64 range") } else { num_cell(cov.hazard_ratio) };
        let se_hr_cell = if estimable && !se_hr.is_finite() { text_cell("Exceeds f64 range") } else { num_cell(se_hr) };
        let hr_ci_collapsed = !cov.hr_ci.0.is_finite() || !cov.hr_ci.1.is_finite() || values_equal_within_rounding(cov.hr_ci.0, cov.hr_ci.1);
        let hr_ci_cell = if estimable && hr_ci_collapsed {
            curvebook_doc::ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Unavailable, upper: curvebook_doc::CiBound::Unavailable }
        } else {
            finite_ci_cell(cov.hr_ci.0, cov.hr_ci.1)
        };
        let beta_ci_cell = if estimable && (!b_lo.is_finite() || !b_hi.is_finite() || values_equal_within_rounding(b_lo, b_hi)) {
            curvebook_doc::ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Unavailable, upper: curvebook_doc::CiBound::Unavailable }
        } else {
            finite_ci_cell(b_lo, b_hi)
        };
        beta_ci_tab.push_row(
            cov.name.clone(),
            [num_cell(cov.beta), num_cell(cov.se), beta_ci_cell, hr_cell, se_hr_cell, hr_ci_cell, opt_num_cell(vif), text_cell(ci_lbl)],
        );
    }
    if hr_scale_unavail {
        beta_ci_tab.push_footnote("Per-unit Hazard Ratio, SE(HR), or HR CI exceeded floating-point precision/range at extreme covariate scale.");
    }
    out.tabs.push(beta_ci_tab.build());

    append_cox_baseline_tabs(out, &cox.baseline_survival);

    let mut corr_tab = TabBuilder::new("cox-covariance", "Cox Parameter Correlation Matrix", ResultTabKind::CovarianceMatrix).headers(labels.clone());
    for (lbl, row) in labels.into_iter().zip(cox.correlation_matrix.iter()) {
        corr_tab.push_row(lbl, row.iter().map(|&v| num_cell(v)));
    }
    out.tabs.push(corr_tab.build());

    append_cox_curve_overlays(out, cox);
}

pub(super) fn append_cox_profile_curves(
    out: &mut ResultSheet,
    cox: &CoxPhResult,
    x_means: &[f64],
    beta_hat: &[f64],
    profile_vectors: &[(String, Vec<f64>)],
) -> Result<(), StatsError> {
    if profile_vectors.is_empty() || cox.baseline_survival.is_empty() {
        return Ok(());
    }
    let mut schedules = Vec::with_capacity(profile_vectors.len());
    let mut headers = vec![String::from("Time")];
    for (idx, (label, vec_x)) in profile_vectors.iter().enumerate() {
        let sched = predict_cox_profile_survival(&cox.baseline_survival, x_means, beta_hat, vec_x)?;
        headers.push(format!("{label} H(t)"));
        headers.push(format!("{label} S(t)"));
        let prepend_zero = sched.first().is_some_and(|p| p.time > 0.0);
        let mut pts = Vec::with_capacity(sched.len() + usize::from(prepend_zero));
        if prepend_zero {
            pts.push(CurveSamplePoint { x: 0.0, y: 1.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None });
        }
        for pt in &sched {
            pts.push(CurveSamplePoint { x: pt.time, y: pt.survival, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None });
        }
        out.fitted_curves.push(FittedCurveOverlay {
            data_set_index: idx,
            equation_id: format!("cox_profile:{idx}"),
            converged: cox.converged,
            ambiguous: false,
            points: pts,
        });
        schedules.push(sched);
    }

    let mut tab =
        TabBuilder::new("cox-profile-survival", "Cox Covariate-Profile Predicted Survival Curves", ResultTabKind::BaselineSurvival).headers(headers);
    if cox.baseline_survival.first().is_some_and(|p| p.time > 0.0) {
        let mut row0 = vec![num_cell(0.0)];
        for _ in &schedules {
            row0.push(num_cell(0.0));
            row0.push(num_cell(1.0));
        }
        tab.push_row("t = 0.0000", row0);
    }
    for (step_idx, base_pt) in cox.baseline_survival.iter().enumerate() {
        let mut row = vec![num_cell(base_pt.time)];
        for sched in &schedules {
            row.push(num_cell(sched[step_idx].cum_hazard));
            row.push(num_cell(sched[step_idx].survival));
        }
        tab.push_row(format!("t = {:.4}", base_pt.time), row);
    }
    out.tabs.push(tab.build());
    Ok(())
}

/// Build `[1, X]` for Cox nested-model subspace comparison: the baseline hazard `h_0(t)` absorbs
/// constant covariate shifts (Cox 1972), so nesting holds iff `col([1, X_red]) <= col([1, X_full])`.
fn subjects_design_matrix(subjects: &[CoxSubject]) -> Result<DenseMatrix, StatsError> {
    let n = subjects.len();
    let p = subjects.first().map_or(0, |s| s.x.len());
    let mut flat = Vec::with_capacity(n * (p + 1));
    for s in subjects {
        flat.push(1.0);
        flat.extend_from_slice(&s.x);
    }
    Ok(DenseMatrix::from_row_major(n, p + 1, flat)?)
}

pub(super) fn append_cox_nested_comparison(
    out: &mut ResultSheet,
    primary: &CoxPhResult,
    nested: &CoxPhResult,
    primary_subjects: &[CoxSubject],
    nested_subjects: &[CoxSubject],
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(), StatsError> {
    let (full, red, full_subj, red_subj) = if primary.covariates.len() >= nested.covariates.len() {
        (primary, nested, primary_subjects, nested_subjects)
    } else {
        (nested, primary, nested_subjects, primary_subjects)
    };
    let df = (full.covariates.len() as f64) - (red.covariates.len() as f64);
    let (_, full_aicc) = cox_aic_and_aicc_by_events(full.log_lik_model, full.covariates.len(), full.n_events);
    let (_, red_aicc) = cox_aic_and_aicc_by_events(red.log_lik_model, red.covariates.len(), red.n_events);
    let delta_aicc = full_aicc - red_aicc;
    let both_converged = full.converged && red.converged;
    let is_nested = if df > 0.0 {
        let full_x = subjects_design_matrix(full_subj)?;
        let red_x = subjects_design_matrix(red_subj)?;
        curvebook_stats_core::primitives::regression::is_column_space_nested(&full_x, &red_x)?
    } else {
        false
    };
    let ll_tol = 1e-6 * full.log_lik_model.abs().max(red.log_lik_model.abs()).max(1.0);
    let ll_order_ok = full.log_lik_model.is_finite() && red.log_lik_model.is_finite() && full.log_lik_model + ll_tol >= red.log_lik_model;
    let (chi2, p_val) = if df > 0.0 && is_nested && both_converged && ll_order_ok {
        let c = (2.0 * (full.log_lik_model - red.log_lik_model)).max(0.0);
        (c, chi2_sf(c, df)?)
    } else {
        (f64::NAN, f64::NAN)
    };
    push_scalar(out, "Cox nested LRT chi2", None, chi2);
    push_scalar(out, "Cox nested LRT df", None, df);
    push_scalar(out, "Cox nested LRT P", None, p_val);
    push_scalar(out, "Cox Delta AICc (full - reduced)", None, delta_aicc);

    let mut kv = KvTabBuilder::new("cox-nested-comparison", "Nested Cox PH Likelihood-Ratio Test", ResultTabKind::ModelComparison, "Value")
        .num("Full model log-likelihood", full.log_lik_model)
        .num("Reduced model log-likelihood", red.log_lik_model)
        .count("Full model parameters", full.covariates.len())
        .count("Reduced model parameters", red.covariates.len())
        .num("LRT chi-square", chi2)
        .num("LRT df", df)
        .p("LRT P value", p_val, p_fmt, alpha)
        .num("Full model AICc (by events)", full_aicc)
        .num("Reduced model AICc (by events)", red_aicc)
        .num("Delta AICc (full - reduced)", delta_aicc);
    if df <= 0.0 {
        kv = kv.footnote("Nested Cox LRT requires strictly different parameter counts between the full and reduced models.");
    } else if !is_nested {
        kv = kv.footnote("Nested Cox LRT omitted because the candidate models are not nested (the smaller model's predictors do not lie in the column space of the larger model); compare models via AICc instead.");
    } else if !both_converged {
        kv = kv.footnote("Nested Cox LRT omitted because at least one model did not converge.");
    } else if !ll_order_ok {
        kv = kv.footnote("Nested Cox LRT omitted because the larger model had lower partial log-likelihood than the reduced model (models may not be strictly nested).");
    }
    out.tabs.push(kv.build());
    Ok(())
}

pub(super) fn append_cox_snell_and_covariate_tabs(
    out: &mut ResultSheet,
    subjects: &[CoxSubject],
    row_labels: &[String],
    pred_names: &[String],
    beta_hat: &[f64],
    cox: &CoxPhResult,
) -> Result<(), StatsError> {
    let cs_rows = compute_cox_snell_rows(subjects, beta_hat, &cox.martingale_residuals, &cox.deviance_residuals)?;
    let mut cs_tab = TabBuilder::new("cox-snell-residuals", "Cox\u{2013}Snell, Martingale, and Deviance Residuals", ResultTabKind::Residuals)
        .headers([
            "Time",
            "Event",
            "Linear predictor",
            "Cox-Snell residual",
            "Martingale residual",
            "Deviance residual",
            "KM Cumulative Hazard H(r_CS)",
        ]);
    for (lbl, row) in row_labels.iter().zip(cs_rows.iter()) {
        cs_tab.push_row(
            lbl.clone(),
            [
                num_cell(row.time),
                num_cell(if row.event { 1.0 } else { 0.0 }),
                num_cell(row.linear_predictor),
                num_cell(row.cox_snell),
                num_cell(row.martingale),
                num_cell(row.deviance),
                opt_num_cell(row.km_cum_hazard),
            ],
        );
    }
    out.tabs.push(cs_tab.build());

    let mut cov_headers = vec![String::from("Time"), String::from("Event"), String::from("Martingale residual")];
    cov_headers.extend(pred_names.iter().cloned());
    let mut cov_tab =
        TabBuilder::new("cox-covariate-residuals", "Cox Martingale Residuals vs. Covariates", ResultTabKind::Residuals).headers(cov_headers);
    for (i, (lbl, subj)) in row_labels.iter().zip(subjects.iter()).enumerate() {
        let mut row = vec![num_cell(subj.time), num_cell(if subj.event { 1.0 } else { 0.0 }), num_cell(cox.martingale_residuals[i])];
        for &xv in &subj.x {
            row.push(num_cell(xv));
        }
        cov_tab.push_row(lbl.clone(), row);
    }
    out.tabs.push(cov_tab.build());
    Ok(())
}

pub(super) fn append_cox_ph_diagnostics(out: &mut ResultSheet, cox: &CoxPhResult, alpha: f64) {
    let has_non_estimable = cox.covariates.iter().any(|c| !c.se.is_finite());
    out.checklist.push(checklist_item(
        "Cox PH convergence & estimability",
        if cox.converged && !has_non_estimable { ChecklistStatus::Info } else { ChecklistStatus::Warn },
        Some(format!("Converged = {}, iterations = {}", cox.converged, cox.iterations)),
        if cox.converged && !has_non_estimable {
            "Partial-likelihood Newton-Raphson converged with a positive-definite covariate information matrix."
        } else {
            "Partial-likelihood Newton-Raphson failed to converge or encountered monotone-likelihood separation / covariate collinearity; non-estimable Wald SE, Z, P, and HR CI entries are omitted, while Likelihood ratio P tests the omnibus fit."
        },
    ));

    let (ph_status, ph_metric, ph_expl) = if cox.global_schoenfeld_p.is_finite() {
        let ph_ok = cox.global_schoenfeld_p >= alpha;
        (
            if ph_ok { ChecklistStatus::Info } else { ChecklistStatus::Warn },
            Some(format!(
                "Global chi2 = {}, {}",
                curvebook_math::format_adaptive_scalar(cox.global_schoenfeld_chi2, 4),
                crate::format_checklist_p_clause("P", cox.global_schoenfeld_p)
            )),
            if ph_ok {
                "No violation detected by the global Schoenfeld test. With few events, the test can have low power."
            } else {
                "Scaled Schoenfeld residuals suggest time-varying hazard ratios. A single hazard ratio may obscure how the association changes over time."
            },
        )
    } else {
        (
            ChecklistStatus::Warn,
            Some(String::from("Global Schoenfeld test unavailable")),
            if cox.n_events < 3 {
                "Global Schoenfeld proportional-hazards test is non-estimable with fewer than 3 events."
            } else {
                "Global Schoenfeld proportional-hazards test cannot be computed when the covariate covariance matrix or distinct event-time variance is non-estimable."
            },
        )
    };
    out.checklist.push(checklist_item("Proportional hazards assumption (Schoenfeld)", ph_status, ph_metric, ph_expl));
    let (c_metric, c_expl) = match cox.concordance {
        Some(c_idx) => (
            format!("C = {c_idx:.4} ({} comparable pairs)", cox.comparable_pairs),
            "Harrell's C-index measures pairwise risk discrimination over all comparable subject pairs (excluding tied event times).",
        ),
        None => (
            format!("— ({} comparable pairs)", cox.comparable_pairs),
            "Harrell's C-index is unavailable because 0 comparable pairs remain (e.g. all events occurred at tied times or no event precedes a longer follow-up).",
        ),
    };
    out.checklist.push(checklist_item("Model discrimination (Harrell's C-index)", ChecklistStatus::Info, Some(c_metric), c_expl));
}

pub(super) fn append_cox_baseline_tabs(out: &mut ResultSheet, baseline: &[CoxBaselinePoint]) {
    let mut base_tab = TabBuilder::new("cox-baseline-survival", "Cox Baseline Survival Curve (At Mean Covariates)", ResultTabKind::BaselineSurvival)
        .headers(["Time", "Cumulative Hazard H0(t)", "Baseline Survival S0(t)"])
        .footnote("Evaluated at sample covariate means using the fitted cumulative hazard step function.");
    if baseline.first().is_some_and(|p| p.time > 0.0) {
        base_tab.push_row("t = 0.0000", [num_cell(0.0), num_cell(0.0), num_cell(1.0)]);
    }
    for pt in baseline {
        base_tab.push_row(format!("t = {:.4}", pt.time), [num_cell(pt.time), num_cell(pt.cum_hazard), num_cell(pt.survival)]);
    }
    out.tabs.push(base_tab.build());

    let mut lml_tab = TabBuilder::new("cox-log-minus-log", "Cox Log-Minus-Log Survival Coordinates", ResultTabKind::LogMinusLog).headers([
        "Time",
        "ln(Time)",
        "Baseline Survival S0(t)",
        "ln(-ln S0(t))",
    ]);
    for pt in baseline {
        if pt.cum_hazard > 0.0 && pt.survival > 0.0 && pt.survival < 1.0 {
            let log_t = (pt.time > 0.0).then(|| pt.time.ln());
            lml_tab.push_row(
                format!("t = {:.4}", pt.time),
                [num_cell(pt.time), opt_num_cell(log_t), num_cell(pt.survival), num_cell(pt.cum_hazard.ln())],
            );
        }
    }
    out.tabs.push(lml_tab.build());
}

/// Build Cox PH predictor names, complete-case subjects, optional reduced nested subjects,
/// covariate sample means, and compiled covariate-profile vectors.
pub(super) struct CoxDesignExtraction {
    pub(super) pred_names: Vec<String>,
    pub(super) subjects: Vec<CoxSubject>,
    pub(super) row_labels: Vec<String>,
    pub(super) x_means: Vec<f64>,
    pub(super) nested_subjects: Option<(Vec<String>, Vec<CoxSubject>)>,
    pub(super) profile_vectors: Vec<(String, Vec<f64>)>,
    pub(super) accounting: ObservationAccounting,
    pub(super) ignored_non_numeric: Vec<(String, usize)>,
    pub(super) negative_time_rows: usize,
    pub(super) unknown_status_rows: usize,
}

pub(super) fn cell_has_entry(cell: Option<&Cell>) -> bool {
    cell.is_some_and(|c| !c.is_empty() || c.excluded)
}

struct RetainedCoxRow {
    row_num: usize,
    time: f64,
    event: bool,
    preds: Vec<Option<RetainedMvPred>>,
}

enum CoxProfilePredValue {
    Continuous([f64; 1]),
    Categorical([usize; 1]),
}

fn compile_cox_profiles(
    mv: &MultipleVariablesTable,
    pred_cols: &[usize],
    required_mask: &[bool],
    cat_levels: &[Option<Vec<String>>],
    cont_means: &[f64],
    primary_local: &ModelFormulaSpec,
    profiles: &[CovariateProfile],
) -> Result<Vec<(String, Vec<f64>)>, StatsError> {
    if profiles.is_empty() {
        return Ok(Vec::new());
    }
    let level_maps: Vec<Option<std::collections::HashMap<&str, usize>>> =
        cat_levels.iter().map(|opt| opt.as_deref().map(build_level_index_map)).collect();
    let mut out = Vec::with_capacity(profiles.len());
    let mut col_vals: Vec<CoxProfilePredValue> = Vec::with_capacity(pred_cols.len());
    for (p_idx, prof) in profiles.iter().enumerate() {
        let mut assigned_num: Vec<Option<f64>> = vec![None; pred_cols.len()];
        for &(col_idx, val) in &prof.numeric_values {
            let Some(pos) = pred_cols.iter().position(|&pc| pc == col_idx) else {
                return Err(StatsError::InvalidParameter { name: "covariate_profile_column", value: col_idx as f64 });
            };
            if !required_mask[pos] {
                return Err(StatsError::InvalidParameter { name: "covariate_profile_column", value: col_idx as f64 });
            }
            if cat_levels[pos].is_some() {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "numeric covariate profile entry must target a continuous predictor column",
                });
            }
            if !val.is_finite() {
                return Err(StatsError::InvalidParameter { name: "covariate_profile_value", value: val });
            }
            assigned_num[pos] = Some(val);
        }

        let mut assigned_cat: Vec<Option<usize>> = vec![None; pred_cols.len()];
        for (col_idx, lbl) in &prof.categorical_values {
            let Some(pos) = pred_cols.iter().position(|&pc| pc == *col_idx) else {
                return Err(StatsError::InvalidParameter { name: "covariate_profile_column", value: *col_idx as f64 });
            };
            if !required_mask[pos] {
                return Err(StatsError::InvalidParameter { name: "covariate_profile_column", value: *col_idx as f64 });
            }
            let Some(level_map) = &level_maps[pos] else {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "categorical covariate profile entry must target a categorical predictor column",
                });
            };
            let lvl_idx = level_map
                .get(lbl.as_str())
                .copied()
                .ok_or(StatsError::InvalidParameter { name: "covariate_profile_level", value: *col_idx as f64 })?;
            assigned_cat[pos] = Some(lvl_idx);
        }

        col_vals.clear();
        for pos in 0..pred_cols.len() {
            if !required_mask[pos] {
                col_vals.push(CoxProfilePredValue::Continuous([0.0]));
            } else if cat_levels[pos].is_some() {
                col_vals.push(CoxProfilePredValue::Categorical([assigned_cat[pos].unwrap_or(0)]));
            } else {
                let val = assigned_num[pos].unwrap_or(cont_means[pos]);
                if !val.is_finite() {
                    return Err(StatsError::InvalidParameter { name: "covariate_profile_value", value: val });
                }
                col_vals.push(CoxProfilePredValue::Continuous([val]));
            }
        }

        let mut refs: Vec<FormulaPredictorColumn<'_>> = Vec::with_capacity(pred_cols.len());
        for (pos, &pc) in pred_cols.iter().enumerate() {
            let title = mv.variables[pc].title.as_str();
            let col_ref = match (&col_vals[pos], cat_levels[pos].as_deref()) {
                (CoxProfilePredValue::Categorical(idx), Some(levels)) => {
                    FormulaPredictorColumn::Categorical { name: title, levels, level_indices: idx.as_slice() }
                }
                (CoxProfilePredValue::Continuous(val), _) => FormulaPredictorColumn::Continuous { name: title, values: val.as_slice() },
                (CoxProfilePredValue::Categorical(_), None) => FormulaPredictorColumn::Continuous { name: title, values: &[0.0] },
            };
            refs.push(col_ref);
        }
        let compiled = compile_formula_design(&refs, primary_local, CategoricalCoding::ReferenceFirst)?;
        let p = compiled.matrix.ncols();
        let x_vec: Vec<f64> = (0..p).map(|j| compiled.matrix.get(0, j).unwrap_or(0.0)).collect();
        let label = if prof.label.trim().is_empty() { format!("Profile {}", p_idx + 1) } else { prof.label.clone() };
        out.push((label, x_vec));
    }
    Ok(out)
}

struct CoxCollectedRows {
    retained_rows: Vec<RetainedCoxRow>,
    accounting: ObservationAccounting,
    ignored_non_numeric: Vec<(String, usize)>,
    negative_time_rows: usize,
    unknown_status_rows: usize,
}

fn collect_cox_complete_rows(mv: &MultipleVariablesTable, spec: &CoxRowCollectSpec<'_>) -> Result<CoxCollectedRows, StatsError> {
    let CoxRowCollectSpec { time_column, status_column, pred_cols, required_mask, is_cat, status_coding } = *spec;
    status_coding.validate()?;
    let time_var = &mv.variables[time_column];
    let status_var = &mv.variables[status_column];
    let active_end = (0..mv.row_count()).rfind(|&r| {
        cell_has_entry(time_var.cells.get(r))
            || cell_has_entry(status_var.cells.get(r))
            || pred_cols.iter().enumerate().any(|(pos, &pc)| required_mask[pos] && cell_has_entry(mv.variables[pc].cells.get(r)))
    });
    let mut retained_rows = Vec::new();
    let mut accounting = ObservationAccounting::new(ObservationAccountingKind::Survival, 0);
    let mut time_non_num = 0_usize;
    let mut status_non_num = 0_usize;
    let mut negative_time_rows = 0_usize;
    let mut unknown_status_rows = 0_usize;
    let mut pred_non_num = vec![0_usize; pred_cols.len()];

    if let Some(end_row) = active_end {
        for r in 0..=end_row {
            let tc = time_var.cells.get(r);
            let sc = status_var.cells.get(r);
            let has_entry = cell_has_entry(tc)
                || cell_has_entry(sc)
                || pred_cols.iter().enumerate().any(|(pos, &pc)| required_mask[pos] && cell_has_entry(mv.variables[pc].cells.get(r)));
            if !has_entry {
                continue;
            }
            let mut row_has_excl = false;
            let mut row_has_non_num = false;
            if tc.is_some_and(|c| c.excluded) {
                accounting.excluded_cells += 1;
                row_has_excl = true;
            }
            if sc.is_some_and(|c| c.excluded) {
                accounting.excluded_cells += 1;
                row_has_excl = true;
            }
            if tc.is_some_and(is_ignored_non_numeric_cell) {
                time_non_num += 1;
                row_has_non_num = true;
            }
            if sc.is_some_and(|c| status_coding.is_ignored_non_numeric_status(c)) {
                status_non_num += 1;
                row_has_non_num = true;
            }
            for (pos, &pc) in pred_cols.iter().enumerate() {
                if !required_mask[pos] {
                    continue;
                }
                let pcell = mv.variables[pc].cells.get(r);
                if pcell.is_some_and(|c| c.excluded) {
                    accounting.excluded_cells += 1;
                    row_has_excl = true;
                }
                if !is_cat[pos] && pcell.is_some_and(is_ignored_non_numeric_cell) {
                    pred_non_num[pos] += 1;
                    row_has_non_num = true;
                }
            }
            let (Some(t), Some(sc_cell)) = (tc.and_then(Cell::active_number), sc) else {
                record_omitted_row_reason(&mut accounting, row_has_excl, row_has_non_num, false);
                continue;
            };
            if sc_cell.excluded || sc_cell.is_empty() {
                record_omitted_row_reason(&mut accounting, row_has_excl, row_has_non_num, false);
                continue;
            }
            let mut row_preds = Vec::with_capacity(pred_cols.len());
            let mut ok = true;
            for (pos, &pc) in pred_cols.iter().enumerate() {
                if !required_mask[pos] {
                    row_preds.push(None);
                    continue;
                }
                let Some(pred) = mv.variables[pc].cells.get(r).and_then(|cell| extract_mv_pred_cell(cell, is_cat[pos])) else {
                    ok = false;
                    break;
                };
                row_preds.push(Some(pred));
            }
            if !ok {
                record_omitted_row_reason(&mut accounting, row_has_excl, row_has_non_num, false);
                continue;
            }
            if !t.is_finite() {
                time_non_num += 1;
                record_omitted_row_reason(&mut accounting, row_has_excl, true, false);
                continue;
            }
            if t < 0.0 {
                negative_time_rows += 1;
                record_omitted_row_reason(&mut accounting, row_has_excl, row_has_non_num, true);
                continue;
            }
            let status = match status_coding.parse_cell(sc_cell)? {
                SurvivalCellStatus::Status(s) => s,
                SurvivalCellStatus::UnknownExcluded => {
                    unknown_status_rows += 1;
                    record_omitted_row_reason(&mut accounting, row_has_excl, row_has_non_num, true);
                    continue;
                }
                SurvivalCellStatus::NonNumericIgnored => {
                    record_omitted_row_reason(&mut accounting, row_has_excl, true, false);
                    continue;
                }
                SurvivalCellStatus::Missing => {
                    record_omitted_row_reason(&mut accounting, row_has_excl, row_has_non_num, false);
                    continue;
                }
            };
            retained_rows.push(RetainedCoxRow {
                row_num: r + 1,
                time: curvebook_math::normalize_zero(t),
                event: matches!(status, SurvivalStatus::Event),
                preds: row_preds,
            });
        }
    }

    let mut ignored_non_numeric = Vec::new();
    if time_non_num > 0 {
        ignored_non_numeric.push((time_var.title.clone(), time_non_num));
    }
    if status_non_num > 0 {
        ignored_non_numeric.push((status_var.title.clone(), status_non_num));
    }
    for (pos, &count) in pred_non_num.iter().enumerate() {
        if count > 0 {
            ignored_non_numeric.push((mv.variables[pred_cols[pos]].title.clone(), count));
        }
    }
    accounting.ignored_non_numeric_cells = time_non_num + status_non_num + pred_non_num.iter().sum::<usize>();
    Ok(CoxCollectedRows { retained_rows, accounting, ignored_non_numeric, negative_time_rows, unknown_status_rows })
}

pub(super) fn build_cox_design_subjects(mv: &MultipleVariablesTable, spec: &CoxDesignSpec<'_>) -> Result<CoxDesignExtraction, StatsError> {
    let CoxDesignSpec {
        time_column,
        status_column,
        predictor_columns,
        reference_levels,
        formula,
        nested_comparison,
        covariate_profiles,
        status_coding,
    } = spec;
    let (time_column, status_column) = (*time_column, *status_column);
    let (predictor_columns, reference_levels, formula, nested_comparison, covariate_profiles) =
        (*predictor_columns, *reference_levels, *formula, *nested_comparison, *covariate_profiles);
    if time_column >= mv.variables.len() {
        return Err(StatsError::MissingColumn { index: time_column });
    }
    if status_column >= mv.variables.len() {
        return Err(StatsError::MissingColumn { index: status_column });
    }
    if time_column == status_column {
        return Err(StatsError::InvalidParameter { name: "status_column", value: status_column as f64 });
    }

    let mut pred_cols = predictor_columns.to_vec();
    if pred_cols.is_empty()
        && let Some(f) = formula
    {
        for c in collect_formula_columns(f).into_iter().chain(nested_comparison.into_iter().flat_map(collect_formula_columns)) {
            if !pred_cols.contains(&c) {
                pred_cols.push(c);
            }
        }
    }
    let mut is_cat = Vec::with_capacity(pred_cols.len());
    let mut seen_preds = Vec::with_capacity(pred_cols.len());
    for &pc in &pred_cols {
        let pv = mv.variables.get(pc).ok_or(StatsError::MissingColumn { index: pc })?;
        if pc == time_column || pc == status_column || seen_preds.contains(&pc) {
            return Err(StatsError::InvalidParameter { name: "predictor_columns", value: pc as f64 });
        }
        seen_preds.push(pc);
        is_cat.push(pv.role == VariableRole::Categorical);
    }
    for &(ref_col, _) in reference_levels {
        if ref_col >= mv.variables.len() {
            return Err(StatsError::MissingColumn { index: ref_col });
        }
    }
    if pred_cols.is_empty() {
        return Err(StatsError::InsufficientSampleSize { context: "Cox PH regression", required: 1, actual: 0 });
    }

    let mut primary_local = match formula {
        Some(f) => {
            validate_formula_predictor_columns(f, &pred_cols)?;
            remap_formula_columns(f, &pred_cols)?
        }
        None => ModelFormulaSpec { include_intercept: false, terms: (0..pred_cols.len()).map(FormulaTerm::Main).collect() },
    };
    primary_local.include_intercept = false;
    if primary_local.terms.is_empty() {
        return Err(StatsError::EmptyInput);
    }

    let nested_local = nested_comparison
        .map(|nf| {
            validate_formula_predictor_columns(nf, &pred_cols)?;
            let mut m = remap_formula_columns(nf, &pred_cols)?;
            m.include_intercept = false;
            if m.terms.is_empty() {
                return Err(StatsError::EmptyInput);
            }
            Ok::<ModelFormulaSpec, StatsError>(m)
        })
        .transpose()?;

    let mut required_mask = vec![false; pred_cols.len()];
    for c in collect_formula_columns(&primary_local).into_iter().chain(nested_local.iter().flat_map(collect_formula_columns)) {
        if let Some(slot) = required_mask.get_mut(c) {
            *slot = true;
        }
    }

    let CoxCollectedRows { retained_rows, accounting, ignored_non_numeric, negative_time_rows, unknown_status_rows } = collect_cox_complete_rows(
        mv,
        &CoxRowCollectSpec { time_column, status_column, pred_cols: &pred_cols, required_mask: &required_mask, is_cat: &is_cat, status_coding },
    )?;

    // Derive observed categorical levels and reference levels strictly from complete-case retained rows
    // so incomplete/excluded rows never introduce all-zero phantom dummy columns.
    let cat_levels =
        resolve_mv_categorical_levels(mv, &pred_cols, &required_mask, &is_cat, reference_levels, &retained_rows, |row| row.preds.as_slice())?;
    for (pos, lvl_opt) in cat_levels.iter().enumerate() {
        if required_mask[pos] && is_cat[pos] && !retained_rows.is_empty() && lvl_opt.as_ref().is_none_or(|l| l.len() < 2) {
            return Err(StatsError::ZeroVariance { context: "Cox PH predictor has fewer than 2 levels after complete-case filtering" });
        }
    }

    let n_obs = retained_rows.len();
    if n_obs == 0 {
        return Err(StatsError::InsufficientSampleSize {
            context: if negative_time_rows > 0 || unknown_status_rows > 0 {
                "Cox PH regression (no valid rows remain after omitting invalid survival inputs)"
            } else {
                "Cox PH regression"
            },
            required: 3,
            actual: 0,
        });
    }

    let AssembledMvPredictors { owned_preds, cont_means, .. } =
        assemble_mv_owned_predictors(mv, &pred_cols, &required_mask, &cat_levels, &retained_rows, |row| row.preds.as_slice());
    let pred_refs: Vec<FormulaPredictorColumn<'_>> = owned_preds.iter().map(OwnedFormulaPred::as_col).collect();
    let compiled = compile_formula_design(&pred_refs, &primary_local, CategoricalCoding::ReferenceFirst)?;
    let p_cols = compiled.matrix.ncols();
    if p_cols == 0 {
        return Err(StatsError::ZeroVariance { context: "Cox PH predictor has fewer than 2 levels after complete-case filtering" });
    }

    let mut subjects = Vec::with_capacity(n_obs);
    let mut row_labels = Vec::with_capacity(n_obs);
    let mut x_means = vec![0.0_f64; p_cols];
    for (r, row) in retained_rows.iter().enumerate() {
        let mut x_vals = Vec::with_capacity(p_cols);
        for (j, mean_slot) in x_means.iter_mut().enumerate() {
            let v = compiled.matrix.get(r, j).unwrap_or(0.0);
            *mean_slot += v;
            x_vals.push(v);
        }
        row_labels.push(format!("Row {}", row.row_num));
        subjects.push(CoxSubject { time: row.time, event: row.event, x: x_vals });
    }
    for m in &mut x_means {
        *m /= n_obs as f64;
    }

    let nested_subjects = if let Some(nf) = &nested_local {
        let red_c = compile_formula_design(&pred_refs, nf, CategoricalCoding::ReferenceFirst)?;
        let red_p = red_c.matrix.ncols();
        let red_subs: Vec<CoxSubject> = retained_rows
            .iter()
            .enumerate()
            .map(|(r, row)| CoxSubject { time: row.time, event: row.event, x: (0..red_p).map(|j| red_c.matrix.get(r, j).unwrap_or(0.0)).collect() })
            .collect();
        Some((red_c.column_names, red_subs))
    } else {
        None
    };

    let profile_vectors = compile_cox_profiles(mv, &pred_cols, &required_mask, &cat_levels, &cont_means, &primary_local, covariate_profiles)?;

    Ok(CoxDesignExtraction {
        pred_names: compiled.column_names,
        subjects,
        row_labels,
        x_means,
        nested_subjects,
        profile_vectors,
        accounting,
        ignored_non_numeric,
        negative_time_rows,
        unknown_status_rows,
    })
}

/// Push Breslow/Efron baseline survival `S0(t) = exp(-H0(t))` and per-covariate unit-shift
/// overlays `S0(t)^exp(beta_j)` into `out.fitted_curves`.
pub(super) fn append_cox_curve_overlays(out: &mut ResultSheet, cox: &CoxPhResult) {
    if cox.baseline_survival.is_empty() {
        return;
    }
    let prepend_zero = cox.baseline_survival.first().is_some_and(|p| p.time > 0.0);
    let mut base_pts = Vec::with_capacity(cox.baseline_survival.len() + usize::from(prepend_zero));
    if prepend_zero {
        base_pts.push(CurveSamplePoint { x: 0.0, y: 1.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None });
    }
    for pt in &cox.baseline_survival {
        if !pt.time.is_finite() || !pt.cum_hazard.is_finite() {
            continue;
        }
        let s0 = (-pt.cum_hazard).exp().clamp_or_lo(0.0, 1.0);
        if s0.is_finite() {
            base_pts.push(CurveSamplePoint { x: pt.time, y: s0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None });
        }
    }
    if !base_pts.is_empty() {
        out.fitted_curves.push(FittedCurveOverlay {
            data_set_index: 0,
            equation_id: String::from("cox_baseline"),
            converged: cox.converged,
            ambiguous: false,
            points: base_pts,
        });
    }

    for (j, cov) in cox.covariates.iter().enumerate() {
        if !cov.beta.is_finite() {
            continue;
        }
        let hr_shift = cov.beta.clamp_or_lo(-50.0, 50.0).exp();
        let mut cov_pts = Vec::with_capacity(cox.baseline_survival.len() + usize::from(prepend_zero));
        if prepend_zero {
            cov_pts.push(CurveSamplePoint { x: 0.0, y: 1.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None });
        }
        for pt in &cox.baseline_survival {
            if !pt.time.is_finite() || !pt.cum_hazard.is_finite() {
                continue;
            }
            let s_shifted = (-pt.cum_hazard * hr_shift).exp().clamp_or_lo(0.0, 1.0);
            if s_shifted.is_finite() {
                cov_pts.push(CurveSamplePoint { x: pt.time, y: s_shifted, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None });
            }
        }
        if !cov_pts.is_empty() {
            out.fitted_curves.push(FittedCurveOverlay {
                data_set_index: j + 1,
                equation_id: String::from("cox_covariate"),
                converged: cox.converged,
                ambiguous: false,
                points: cov_pts,
            });
        }
    }
}
