//! Regression, curve calculus, smoothing, AUC, nonlinear fitting, and equation formula narratives.

mod curves;
mod plot_only;
mod rules;

use curvebook_doc::{
    CiBound, ConvergenceStrictness, CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, DataSheet, FitMethod,
    IdentifiabilityMode, ModelComparisonQuestion, NonlinearFitSpec, OutlierHandling, ProjectDocument, ReplicateFitMode, ResultCell, ResultSheet,
    ResultStatus, ResultTab, WeightingScheme, WeightingSource,
};
use curvebook_fit::result::{EffectiveDoseDefinition, effective_dose_definition};
use curvebook_fit::{get_builtin_model, resolve_model_from_spec};

use self::curves::describe_theoretical_distribution_plot;
pub(super) use self::curves::{
    describe_area_under_curve, describe_curve_calculus, describe_linear_regression, describe_simple_logistic, describe_spline_lowess,
};
use self::plot_only::describe_plot_function_only;
pub(super) use self::rules::format_hook_source_with_doc;
use self::rules::{
    append_nonlinear_identifiability_and_flags, describe_bounded_rule_runs, describe_fixed_or_shared_rule_runs,
    describe_model_comparison_question_manuscript, fixed_or_shared_heading, is_fixed_parameter_scope, partition_parameter_rules, push_rule_sentence,
    split_fixed_and_bounded_rules,
};
use super::render::{escape_latex_inline_text, escape_latex_math_mode};
use super::{ReportBlock, TextRun, bold, bullet_kv, code, format_exact_float, math_pm, math_same, pct_math, plain};
pub(super) use crate::describe_model_comparison::{
    alt_equation_name, describe_model_comparison_question_runs, model_comparison_method_label, runtime_model_comparison_override,
};

fn append_nonlinear_method_runs(runs: &mut Vec<TextRun>, s: &NonlinearFitSpec, manuscript: bool) {
    let outlier_handling = s.effective_outlier_handling();
    let ls_fit_noun = if manuscript { "the fit" } else { "the least-squares fit" };
    match s.method {
        FitMethod::LeastSquares => {
            runs.push(plain(if manuscript {
                "Parameters were estimated by trust-region Levenberg-Marquardt nonlinear regression"
            } else {
                "Parameters were estimated by trust-region Levenberg-Marquardt nonlinear regression (with Nelder-Mead simplex warm-start)"
            }));
            if outlier_handling == OutlierHandling::IdentifyAndCountOnly {
                runs.push(plain(format!(
                    "; ROUT outlier detection (Q = 1%) identified and counted outliers without excluding them from {ls_fit_noun}"
                )));
            } else if outlier_handling == OutlierHandling::Eliminate {
                let prep = if manuscript { "prior to" } else { "before" };
                runs.push(plain(format!("; ROUT outlier detection (Q = 1%) identified and excluded outliers {prep} least-squares refitting")));
            }
        }
        FitMethod::PoissonDeviance => {
            runs.push(plain("Parameters were estimated by maximum-likelihood Poisson deviance iteratively reweighted least squares (IRLS)"));
        }
        FitMethod::RobustCauchy => {
            runs.push(plain(
                "Parameters were estimated by robust nonlinear regression using Cauchy-loss IRLS weighting to down-weight extreme residuals",
            ));
        }
        FitMethod::RoutOutlierElimination { fdr_q_percent } => {
            let q_str = format_exact_float(fdr_q_percent);
            let (lead, tail) = if outlier_handling == OutlierHandling::IdentifyAndCountOnly {
                (
                    format!(
                        "Outliers were identified and counted (retained in {ls_fit_noun}) using the ROUT method (robust Cauchy fit, RSDR scale, Benjamini-Hochberg FDR control at "
                    ),
                    ")",
                )
            } else {
                (
                    String::from(
                        "Outliers were identified and excluded using the ROUT method (robust Cauchy fit, RSDR scale, Benjamini-Hochberg FDR control at ",
                    ),
                    if manuscript {
                        "), followed by least-squares refitting on the retained observations"
                    } else {
                        "), followed by ordinary/weighted least-squares refitting on the retained observations"
                    },
                )
            };
            runs.extend([plain(lead), math_pm(format!("Q = {q_str}%"), format!("Q = {q_str}\\%")), plain(tail)]);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProfileCiOutcome {
    ComputedAll,
    ComputedStableSubspace,
    FallbackToWald,
}

fn nonlinear_df_is_zero(res: &ResultSheet, param_tab: Option<&ResultTab>) -> bool {
    if let Some(gof) = res.tabs.iter().find(|t| t.id == "nonlinear_gof")
        && let Some(row_idx) = gof.row_labels.iter().position(|l| l == "Degrees of Freedom")
        && let Some(row) = gof.rows.get(row_idx)
    {
        let df_vals: Vec<f64> = row
            .iter()
            .filter_map(|c| match c {
                ResultCell::Number { value, .. } if value.is_finite() => Some(*value),
                _ => None,
            })
            .collect();
        if !df_vals.is_empty() {
            return df_vals.iter().all(|&v| v <= 0.0);
        }
    }
    param_tab.is_some_and(|t| {
        t.footnotes.iter().any(|f| f.contains(" \u{00b7} DF = 0 \u{00b7} ") || f.ends_with(" \u{00b7} DF = 0") || f.starts_with("DF = 0"))
    })
}

fn nonlinear_cov_is_rank_deficient(res: &ResultSheet, param_tab: Option<&ResultTab>, is_report_all: bool) -> bool {
    let cov_rank_deficient = res.tabs.iter().find(|t| t.id == "nonlinear_covariance").is_some_and(|cov| {
        cov.footnotes.iter().any(|f| {
            f.strip_prefix("Numerical rank: ")
                .and_then(|rest| rest.split_once('/'))
                .and_then(|(r, k)| Some((r.trim().parse::<usize>().ok()?, k.trim().parse::<usize>().ok()?)))
                .is_some_and(|(r, k)| k > 0 && r < k)
        })
    });
    if cov_rank_deficient {
        return true;
    }
    if is_report_all && let Some(pt) = param_tab {
        let ci_col = pt.column_headers.iter().position(|h| h.contains("Confidence Interval"));
        let dep_col = pt.column_headers.iter().position(|h| h == "Dependency");
        if let (Some(ci_idx), Some(dep_idx)) = (ci_col, dep_col) {
            return pt.rows.iter().any(|row| {
                let ci_unavail =
                    matches!(row.get(ci_idx), Some(ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable }));
                let dep_one = matches!(row.get(dep_idx), Some(ResultCell::Number { value, .. }) if value.is_finite() && *value >= 1.0 - 1e-12);
                ci_unavail && dep_one
            });
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NonlinearParamCiSummary {
    Unknown,
    AllComputed,
    PartiallyComputed,
    AllMaskedVeryWide,
    NoneComputed,
}

fn nonlinear_has_ambiguous_status(param_tab: Option<&ResultTab>) -> bool {
    param_tab.is_some_and(|t| t.footnotes.iter().any(|f| f.contains("Status: Ambiguous")))
}

fn summarize_nonlinear_param_cis(param_tab: Option<&ResultTab>) -> NonlinearParamCiSummary {
    let Some(pt) = param_tab else {
        return NonlinearParamCiSummary::Unknown;
    };
    let Some(ci_idx) = pt.column_headers.iter().position(|h| h.contains("Confidence Interval")) else {
        return NonlinearParamCiSummary::Unknown;
    };
    let mut computed = 0_usize;
    let mut very_wide = 0_usize;
    let mut unavailable = 0_usize;
    for row in &pt.rows {
        match row.get(ci_idx) {
            Some(ResultCell::Text(s)) if s == "Fixed" => {}
            Some(
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), .. }
                | ResultCell::ConfidenceInterval { upper: CiBound::Finite(_), .. }
                | ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Open },
            ) => computed += 1,
            Some(ResultCell::Text(s)) if s == "Very wide" => very_wide += 1,
            _ => unavailable += 1,
        }
    }
    match (computed, very_wide, unavailable) {
        (0, 0, 0) => NonlinearParamCiSummary::Unknown,
        (0, 0, _) => NonlinearParamCiSummary::NoneComputed,
        (0, _, _) => NonlinearParamCiSummary::AllMaskedVeryWide,
        (_, 0, 0) => NonlinearParamCiSummary::AllComputed,
        (_, _, _) => NonlinearParamCiSummary::PartiallyComputed,
    }
}

fn nonlinear_profile_ci_outcome(s: &NonlinearFitSpec, res: &ResultSheet, param_tab: Option<&ResultTab>) -> ProfileCiOutcome {
    let mode = s.effective_identifiability_mode();
    let has_ambig_status = nonlinear_has_ambiguous_status(param_tab);
    if has_ambig_status {
        let has_stable_profile_ci = mode == Some(IdentifiabilityMode::IdentifyUnstableParameters)
            && param_tab.is_some_and(|pt| {
                let Some(ci_idx) = pt.column_headers.iter().position(|h| h.contains("Confidence Interval")) else {
                    return false;
                };
                pt.rows.iter().any(|row| {
                    matches!(
                        row.get(ci_idx),
                        Some(
                            ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), .. }
                                | ResultCell::ConfidenceInterval { upper: CiBound::Finite(_), .. }
                        )
                    )
                })
            });
        return if has_stable_profile_ci { ProfileCiOutcome::ComputedStableSubspace } else { ProfileCiOutcome::FallbackToWald };
    }
    if mode == Some(IdentifiabilityMode::ReportAll) && nonlinear_cov_is_rank_deficient(res, param_tab, true) {
        return ProfileCiOutcome::FallbackToWald;
    }
    ProfileCiOutcome::ComputedAll
}

fn nonlinear_fit_did_not_converge(param_tab: Option<&ResultTab>) -> bool {
    param_tab.is_some_and(|t| {
        t.footnotes.iter().any(|f| {
            !f.contains("Status: Partial convergence")
                && ["Status: HitMaxIters", "Status: Diverged", "Status: BadInitialValues", "Status: ImpossibleWeights", "Status: InsufficientData"]
                    .iter()
                    .any(|prefix| f.contains(prefix))
        })
    })
}

fn append_nonlinear_ci_runs(runs: &mut Vec<TextRun>, s: &NonlinearFitSpec, res: &ResultSheet, conf_percent: f64, manuscript: bool) {
    if s.method == FitMethod::RobustCauchy {
        runs.push(plain(if manuscript {
            " Robust Cauchy regression reported best-fit parameter estimates, residuals, and RSDR without least-squares standard errors or confidence intervals."
        } else {
            " In Robust (Cauchy) regression mode, least-squares standard errors, parameter confidence intervals, covariance matrices, confidence/prediction bands, AICc/BIC, and Extra-SS F / AICc / LRT model comparisons are not applicable (NotApplicableInRobustMode); best-fit parameter estimates, residuals, and RSDR are reported."
        }));
        return;
    }
    let conf_pct = format_exact_float(conf_percent);
    let up_to_date = res.is_computed_readable();
    let param_tab = up_to_date.then(|| res.tabs.iter().find(|t| t.id == "nonlinear_parameters")).flatten();
    if up_to_date && nonlinear_fit_did_not_converge(param_tab) {
        runs.push(plain(" Parameter confidence intervals were omitted because the nonlinear fit did not converge."));
        return;
    }
    if up_to_date && nonlinear_df_is_zero(res, param_tab) {
        runs.push(plain(" Parameter confidence intervals were omitted because residual degrees of freedom equaled zero (DF = 0)."));
        return;
    }
    let has_ambig_status = up_to_date && nonlinear_has_ambiguous_status(param_tab);
    let ci_summary = if up_to_date { summarize_nonlinear_param_cis(param_tab) } else { NonlinearParamCiSummary::Unknown };
    if s.profile_likelihood_ci {
        match if up_to_date { nonlinear_profile_ci_outcome(s, res, param_tab) } else { ProfileCiOutcome::ComputedAll } {
            ProfileCiOutcome::FallbackToWald => {
                runs.extend([
                    plain(" Profile-likelihood "),
                    pct_math(&conf_pct),
                    plain(" confidence intervals were requested, but fell back to symmetric asymptotic Wald intervals (with open/unavailable bounds where unidentifiable) because the Jacobian was rank-deficient/ambiguous."),
                ]);
            }
            ProfileCiOutcome::ComputedStableSubspace => {
                runs.extend([
                    plain(" Asymmetrical "),
                    pct_math(&conf_pct),
                    plain(" confidence intervals were computed by Venzon-Moolgavkar profile-likelihood root finding on the identifiable parameter subspace (unstable parameters were masked without confidence intervals)."),
                ]);
            }
            ProfileCiOutcome::ComputedAll => {
                if ci_summary == NonlinearParamCiSummary::NoneComputed {
                    runs.push(plain(
                        " Parameter confidence intervals were omitted because parameter uncertainty could not be estimated (all parameter intervals unavailable or unstable).",
                    ));
                } else {
                    runs.extend([
                        plain(" Asymmetrical "),
                        pct_math(&conf_pct),
                        plain(if manuscript {
                            " confidence intervals were computed by Venzon-Moolgavkar profile-likelihood root finding."
                        } else {
                            " confidence intervals were computed by Venzon-Moolgavkar profile-likelihood root finding (supporting open/unbounded bounds on flat likelihood plateaus)."
                        }),
                    ]);
                }
            }
        }
    } else if ci_summary == NonlinearParamCiSummary::AllMaskedVeryWide {
        runs.push(plain(
            " Parameter confidence intervals were omitted/masked as \"Very wide\" because the nonlinear fit was ambiguous/unidentifiable.",
        ));
    } else if ci_summary == NonlinearParamCiSummary::NoneComputed || (has_ambig_status && ci_summary == NonlinearParamCiSummary::Unknown) {
        runs.push(plain(if has_ambig_status {
            " Parameter confidence intervals were omitted because the nonlinear fit was ambiguous/unidentifiable (all parameter intervals unavailable or unstable)."
        } else {
            " Parameter confidence intervals were omitted because parameter uncertainty could not be estimated (all parameter intervals unavailable or unstable)."
        }));
    } else {
        let qualifier = match (ci_summary, has_ambig_status) {
            (NonlinearParamCiSummary::PartiallyComputed, _) => {
                " for identifiable parameters (unavailable/unstable parameter intervals were omitted)."
            }
            (_, true) => " (the fit was flagged as ambiguous/unidentifiable).",
            _ => ".",
        };
        let basis = if s.method == FitMethod::PoissonDeviance {
            " confidence intervals were computed from the inverse Fisher information matrix (fixed unit dispersion) and the standard normal z critical value"
        } else {
            " confidence intervals were computed from the Jacobian covariance matrix and Student's t critical value"
        };
        runs.extend([plain(" Symmetric asymptotic "), pct_math(&conf_pct), plain(format!("{basis}{qualifier}"))]);
    }
}

fn describe_nonlinear_weighting_and_replicates(runs: &mut Vec<TextRun>, s: &NonlinearFitSpec, withheld_py_irls: bool, manuscript: bool) {
    if s.method == FitMethod::PoissonDeviance {
        runs.push(plain(" Observations were internally weighted by 1/mu_i (inverse predicted mean) during Poisson deviance IRLS."));
    } else {
        runs.extend(describe_weighting_runs(s.weighting, s.weighting_source));
    }
    if withheld_py_irls {
        runs.push(plain(if manuscript {
            " Because fixed-weight IRLS does not maximize the prediction-dependent Gaussian log-likelihood, Gaussian likelihood criteria (AICc, BIC, and LRT) were withheld while GLS parameter standard errors and confidence intervals were retained."
        } else {
            " Because fixed-weight Predicted-Y IRLS does not maximize the prediction-dependent Gaussian log-likelihood, Gaussian likelihood criteria (AICc, BIC, and LRT) were withheld (WithheldInPredictedYIrls) while GLS parameter standard errors and confidence intervals remain reported."
        }));
    }
    if s.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        if s.method == FitMethod::PoissonDeviance {
            runs.push(plain(
                " Replicates within each row were collapsed to row means weighted by their replicate count (preserving Poisson count variance).",
            ));
        } else {
            runs.push(plain(" Replicates within each row were collapsed to unweighted row means (1 observation per row)."));
        }
    }
}

fn format_executed_residual_normality_label(res: &ResultSheet) -> String {
    if res.is_computed_readable()
        && let Some(gof) = res.tabs.iter().find(|t| t.id == "nonlinear_gof")
    {
        let names: Vec<&str> =
            gof.row_labels.iter().filter_map(|lbl| lbl.strip_prefix("Normality (").and_then(|rest| rest.strip_suffix(") P value"))).collect();
        if !names.is_empty() {
            return format!("residual normality testing ({})", names.join(", "));
        }
    }
    String::from("residual normality testing (Shapiro-Wilk for 3 <= n <= 5,000 or D'Agostino-Pearson for n > 5,000, Anderson-Darling, Lilliefors KS)")
}

fn append_rout_post_selection_runs(runs: &mut Vec<TextRun>, s: &NonlinearFitSpec, res: &ResultSheet) {
    if s.effective_outlier_handling() == OutlierHandling::Eliminate && res.is_computed_readable() && !res.eliminated_outliers.is_empty() {
        runs.push(plain(
            " Because ROUT excluded observations selected from the same residuals, post-selection standard errors and confidence intervals are conditional on the retained data and may understate uncertainty.",
        ));
    }
}

fn append_effective_dose_definition_runs(runs: &mut Vec<TextRun>, s: &NonlinearFitSpec) {
    if s.custom_dsl.as_deref().is_some_and(|d| !d.trim().is_empty()) {
        return;
    }
    let Some(def) = effective_dose_definition(&s.equation_id) else {
        return;
    };
    let text = match def {
        EffectiveDoseDefinition::Relative { label: "ECF" } => String::from(
            " The fitted ECF is a relative effective concentration defined at F% of the span between the fitted Bottom and Top asymptotes, rather than an absolute IC50 at a fixed 50% control response (Sebaugh 2011).",
        ),
        EffectiveDoseDefinition::Relative { label } => format!(
            " The fitted {label} is a relative {label} defined as the midpoint between the fitted Bottom and Top asymptotes, rather than an absolute IC50 at a fixed 50% control response (Sebaugh 2011)."
        ),
        EffectiveDoseDefinition::AbsoluteIc50 => String::from(
            " The fitted IC50 is an absolute IC50 defined as the concentration producing the fixed 50% control response halfway between the configured 0% (Control0) and 100% (Control100) controls, rather than a relative IC50 between the fitted Bottom and Top asymptotes (Sebaugh 2011).",
        ),
        EffectiveDoseDefinition::Normalized { label } => format!(
            " The fitted {label} is defined at Y = 50 on the fixed 0-100 normalized scale (Bottom = 0, Top = 100), distinct from a free-asymptote relative {label} between fitted Bottom and Top asymptotes (Sebaugh 2011)."
        ),
    };
    runs.push(plain(text));
}

fn spec_uses_predicted_y_irls(s: &NonlinearFitSpec) -> bool {
    s.weighting_source == WeightingSource::PredictedY
        && matches!(s.weighting, WeightingScheme::RelativeSquare | WeightingScheme::Relative | WeightingScheme::GeneralPowerY(_))
        && matches!(s.method, FitMethod::LeastSquares | FitMethod::RoutOutlierElimination { .. })
}

fn result_withheld_likelihood_criteria_in_predicted_y_irls(s: &NonlinearFitSpec, res: &ResultSheet) -> bool {
    if !res.is_computed_readable() {
        return false;
    }
    if res
        .checklist
        .iter()
        .any(|c| c.diagnostic_metric.as_deref().is_some_and(|m| m == "WithheldInPredictedYIrls" || m == "NotApplicableInPredictedYIrls"))
    {
        return true;
    }
    if spec_uses_predicted_y_irls(s) {
        let has_numeric_ic = res.tabs.iter().find(|t| t.id == "nonlinear_gof").is_some_and(|gof| {
            gof.row_labels
                .iter()
                .zip(&gof.rows)
                .any(|(lbl, row)| (lbl == "AICc" || lbl == "BIC") && row.iter().any(|cell| matches!(cell, curvebook_doc::ResultCell::Number { .. })))
        });
        return !has_numeric_ic;
    }
    false
}

pub(super) fn describe_nonlinear_regression_manuscript(
    doc: &ProjectDocument,
    s: &NonlinearFitSpec,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
) -> Vec<ReportBlock> {
    if let Some(dist_spec) = &s.plot_distribution {
        return describe_theoretical_distribution_plot(dist_spec);
    }
    if s.plot_function_only {
        return describe_plot_function_only(Some(doc), true, s, res, source_ds);
    }
    let mut blocks = Vec::new();
    let withheld_py_irls = result_withheld_likelihood_criteria_in_predicted_y_irls(s, res);
    let (model_name, model_params, formula_plain, formula_latex) = resolve_equation_description(s);
    let mut fit_runs = vec![
        plain(format!("Data were fitted to the {model_name} model (")),
        math_pm(formula_plain, formula_latex),
        plain(if model_params.is_empty() { String::from(").") } else { format!("; parameters: {}).", model_params.join(", ")) }),
    ];
    append_effective_dose_definition_runs(&mut fit_runs, s);
    fit_runs.push(plain(" "));
    append_nonlinear_method_runs(&mut fit_runs, s, true);
    fit_runs.push(plain(". "));
    describe_nonlinear_weighting_and_replicates(&mut fit_runs, s, withheld_py_irls, true);
    append_nonlinear_ci_runs(&mut fit_runs, s, res, res.analysis.confidence_level.percent(), true);
    append_rout_post_selection_runs(&mut fit_runs, s, res);
    blocks.push(ReportBlock::Paragraph(fit_runs));

    let mut details = Vec::new();
    let push_sep = |dst: &mut Vec<TextRun>| {
        if !dst.is_empty() {
            dst.push(plain(" "));
        }
    };
    if !s.parameter_rules.is_empty() {
        let part = partition_parameter_rules(&s.parameter_rules, &model_params);
        let (fixed_or_shared, bounded) = split_fixed_and_bounded_rules(&part.applied);
        if !fixed_or_shared.is_empty() {
            push_rule_sentence(&mut details, fixed_or_shared_heading(&fixed_or_shared), &fixed_or_shared, |cname, rule| {
                describe_fixed_or_shared_rule_runs(Some(doc), res, source_ds, true, cname, rule)
            });
        }
        if !bounded.is_empty() {
            push_sep(&mut details);
            push_rule_sentence(&mut details, "Box-constrained parameter estimation", &bounded, |cname, rule| {
                describe_bounded_rule_runs(true, cname, rule)
            });
        }
    }
    if let Some(rel_sentence) = rules::format_relational_constraints_sentence(&s.relational_constraints) {
        push_sep(&mut details);
        details.push(plain(rel_sentence));
    }
    if let Some((method, question)) = s.effective_comparison()
        && s.method != FitMethod::RobustCauchy
    {
        push_sep(&mut details);
        if withheld_py_irls {
            details.push(plain(
                "Model comparison was withheld because fixed-weight Predicted-Y IRLS does not maximize the prediction-dependent Gaussian log-likelihood and uses model-dependent weights.",
            ));
        } else if let Some(override_runs) = runtime_model_comparison_override(res, true) {
            details.extend(override_runs);
        } else {
            details.extend(describe_model_comparison_question_manuscript(method, &question));
        }
    }
    if let Some((x_lo, x_hi)) = s.x_range_filter {
        push_sep(&mut details);
        details.push(plain(format!("Observations were restricted to X in [{}, {}].", opt_bound_str(x_lo), opt_bound_str(x_hi))));
    }
    if let Some((y_lo, y_hi)) = s.y_range_filter {
        push_sep(&mut details);
        details.push(plain(format!("Observations were restricted to Y in [{}, {}].", opt_bound_str(y_lo), opt_bound_str(y_hi))));
    }
    if let Some(contrast_runs) = describe_parameter_contrasts_runs(s, res, source_ds, true) {
        push_sep(&mut details);
        details.extend(contrast_runs);
    }
    let norm_lbl = format_executed_residual_normality_label(res);
    let checks: Vec<&str> = [
        (s.replicates_lack_of_fit_test && s.method != FitMethod::RobustCauchy, "replicates lack-of-fit F-test"),
        (s.normality_of_residuals, norm_lbl.as_str()),
        (s.homoscedasticity_test, "Spearman homoscedasticity testing"),
    ]
    .into_iter()
    .filter_map(|(on, lbl)| on.then_some(lbl))
    .collect();
    if !checks.is_empty() {
        push_sep(&mut details);
        details.push(plain(format!("Model adequacy was evaluated with {}.", checks.join(", "))));
    }
    if !details.is_empty() {
        blocks.push(ReportBlock::Paragraph(details));
    }
    blocks
}

pub(super) fn describe_nonlinear_regression(
    doc: &ProjectDocument,
    s: &NonlinearFitSpec,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
) -> Vec<ReportBlock> {
    if let Some(dist_spec) = &s.plot_distribution {
        return describe_theoretical_distribution_plot(dist_spec);
    }
    if s.plot_function_only {
        return describe_plot_function_only(Some(doc), false, s, res, source_ds);
    }
    let mut blocks = Vec::new();

    // 1. Model identity, mathematical equation formula, and effective-dose definition (SP6.2)
    let (model_name, model_params, formula_plain, formula_latex) = resolve_equation_description(s);
    let mut model_runs = bullet_kv(
        "Model and equation",
        [
            plain(format!("{model_name} (")),
            code(display_equation_id(s)),
            plain("). Equation: "),
            math_pm(formula_plain, formula_latex),
            plain(if model_params.is_empty() { String::new() } else { format!("; parameters: {}.", model_params.join(", ")) }),
        ],
    );
    append_effective_dose_definition_runs(&mut model_runs, s);
    blocks.push(ReportBlock::Paragraph(model_runs));

    // 2. Objective function, ROUT outlier settings, weighting, and iterations
    let withheld_py_irls = result_withheld_likelihood_criteria_in_predicted_y_irls(s, res);
    let mut obj_runs = Vec::new();
    append_nonlinear_method_runs(&mut obj_runs, s, false);
    let strictness_note = match s.convergence_strictness {
        ConvergenceStrictness::Default => "",
        ConvergenceStrictness::Quick => ", convergence strictness = Quick (2 consecutive iterations < 0.01% SS change)",
        ConvergenceStrictness::Medium => ", convergence strictness = Medium (5 consecutive iterations < 0.0001% SS change)",
        ConvergenceStrictness::Strict => ", convergence strictness = Strict (5 consecutive iterations < 1e-8% SS change)",
    };
    obj_runs.push(plain(format!(" (maximum iterations = {}{strictness_note}). ", s.clamped_max_iters())));
    describe_nonlinear_weighting_and_replicates(&mut obj_runs, s, withheld_py_irls, false);
    let rout_runs = matches!(s.method, FitMethod::RoutOutlierElimination { .. })
        || (s.method == FitMethod::LeastSquares && s.effective_outlier_handling() != OutlierHandling::None);
    let cleaned_emitted = if res.is_computed_readable() { res.tabs.iter().any(|t| t.id == "cleaned_data") } else { rout_runs };
    if s.emit_cleaned_data_tab && cleaned_emitted {
        obj_runs.push(plain(" An analyzable Cleaned Data table excluding ROUT-identified outliers was emitted."));
    }
    append_nonlinear_ci_runs(&mut obj_runs, s, res, res.analysis.confidence_level.percent(), false);
    append_rout_post_selection_runs(&mut obj_runs, s, res);
    blocks.push(ReportBlock::Paragraph(obj_runs));

    // 3. Fixed/shared parameters and box-constrained estimation (SP6.2)
    if !s.parameter_rules.is_empty() {
        let part = partition_parameter_rules(&s.parameter_rules, &model_params);
        let (fixed_or_shared, bounded) = split_fixed_and_bounded_rules(&part.applied);
        if !fixed_or_shared.is_empty() {
            let rule_bullets: Vec<Vec<TextRun>> =
                fixed_or_shared.iter().map(|&(cname, r)| describe_fixed_or_shared_rule_runs(Some(doc), res, source_ds, false, cname, r)).collect();
            blocks.push(ReportBlock::Paragraph(vec![bold(format!("{}:", fixed_or_shared_heading(&fixed_or_shared)))]));
            blocks.push(ReportBlock::Bullets(rule_bullets));
        }
        if !bounded.is_empty() {
            let bound_bullets: Vec<Vec<TextRun>> = bounded.iter().map(|&(cname, r)| describe_bounded_rule_runs(false, cname, r)).collect();
            blocks.push(ReportBlock::Paragraph(vec![bold("Box-constrained parameter estimation:")]));
            blocks.push(ReportBlock::Bullets(bound_bullets));
        }
        if part.ignored_unknown > 0 || part.ignored_duplicate > 0 {
            let status_note = if matches!(res.status, ResultStatus::Failed { .. }) {
                format!(
                    "Parameter-rule validation rejected {} unrecognized and {} duplicate parameter rule(s).",
                    part.ignored_unknown, part.ignored_duplicate
                )
            } else {
                format!(
                    "Ignored {} unrecognized and {} superseded duplicate parameter rule(s) (case-insensitive first match per model parameter applies).",
                    part.ignored_unknown, part.ignored_duplicate
                )
            };
            blocks.push(ReportBlock::Paragraph(vec![plain(status_note)]));
        }
    }

    // 4. Model comparison and residual / range diagnostics
    let mut extras = Vec::new();
    append_nonlinear_identifiability_and_flags(res, s, &mut extras);
    if let Some((method, question)) = s.effective_comparison() {
        if s.method == FitMethod::RobustCauchy {
            extras.push(vec![plain(
                "Model comparison was marked Not applicable (NotApplicableInRobustMode) because Robust (Cauchy) regression does not support least-squares F, AICc, or likelihood-ratio tests.",
            )]);
        } else if withheld_py_irls {
            extras.push(vec![plain(
                "Model comparison was withheld (NotApplicableInPredictedYIrls) because fixed-weight Predicted-Y IRLS does not maximize the prediction-dependent Gaussian log-likelihood and uses model-dependent weights; F, AICc, and likelihood-ratio comparisons were not computed.",
            )]);
        } else if let Some(override_runs) = runtime_model_comparison_override(res, false) {
            extras.push(override_runs);
        } else {
            extras.push(describe_model_comparison_question_runs(method, &question, s.prefer_well_defined_fit));
        }
    }
    if let Some(contrast_runs) = describe_parameter_contrasts_runs(s, res, source_ds, false) {
        extras.push(contrast_runs);
    }
    if let Some((x_lo, x_hi)) = s.x_range_filter {
        extras.push(vec![plain(format!("X range filter: [{} , {}].", opt_bound_str(x_lo), opt_bound_str(x_hi)))]);
    }
    if let Some((y_lo, y_hi)) = s.y_range_filter {
        extras.push(vec![plain(format!("Y range filter: [{} , {}].", opt_bound_str(y_lo), opt_bound_str(y_hi)))]);
    }
    let norm_lbl = format_executed_residual_normality_label(res);
    let mut checks: Vec<&str> = [
        (s.replicates_lack_of_fit_test && s.method != FitMethod::RobustCauchy, "replicates lack-of-fit F-test"),
        (s.normality_of_residuals, norm_lbl.as_str()),
        (s.homoscedasticity_test, "Spearman homoscedasticity test"),
    ]
    .into_iter()
    .filter_map(|(on, lbl)| on.then_some(lbl))
    .collect();
    if s.interpolate_unknowns {
        checks.push(if s.method == FitMethod::RobustCauchy {
            "unknown point interpolation via Brent root finding (confidence intervals not applicable in Robust mode)"
        } else {
            "unknown interpolation via Brent root finding"
        });
    }
    if !checks.is_empty() {
        extras.push(vec![plain(format!("Diagnostic checks enabled: {}.", checks.join("; ")))]);
    }
    if let Some(precision_note) = format_fit_precision_note(res, source_ds) {
        extras.push(vec![plain(precision_note)]);
    }
    if !extras.is_empty() {
        blocks.push(ReportBlock::Bullets(extras));
    }

    blocks
}

pub(super) fn format_fit_precision_note(res: &ResultSheet, source_ds: Option<&DataSheet>) -> Option<String> {
    if !res.is_computed_readable() || res.fit_precision_classes.is_empty() {
        return None;
    }
    let notes: Vec<String> = res
        .fit_precision_classes
        .iter()
        .filter_map(|entry| {
            let ds_lbl = crate::dataset_or_curve_label(res, source_ds, entry.data_set_index);
            let parts: Vec<String> = entry
                .all_classes()
                .filter_map(|c| {
                    if let Some(reason) = c.band_suppression_reason() {
                        Some(format!("{} ({reason})", c.label()))
                    } else if c == curvebook_doc::FitPrecisionClass::NearExactNoisy {
                        Some(format!("{} (supported SE, CIs, and bands retained)", c.label()))
                    } else {
                        None
                    }
                })
                .collect();
            (!parts.is_empty()).then(|| format!("{ds_lbl}: {}", parts.join("; ")))
        })
        .collect();
    (!notes.is_empty()).then(|| format!("Fit precision and uncertainty eligibility: {}.", notes.join("; ")))
}

fn describe_weighting_runs(weighting: WeightingScheme, source: WeightingSource) -> Vec<TextRun> {
    let predicted = source == WeightingSource::PredictedY;
    let weighted = |lead: &str, m: TextRun, tail: &str| vec![plain(lead), m, plain(tail)];
    match weighting {
        WeightingScheme::None => vec![plain("Equal weighting (unweighted, assuming uniform residual SD) was used.")],
        WeightingScheme::RelativeSquare if predicted => weighted(
            "Observations were weighted by fixed-weight curve-predicted IRLS ",
            math_pm("1 / Y_curve^2", "1 / \\hat{Y}^2"),
            " (Carroll & Ruppert 1988; starting from an unweighted pass).",
        ),
        WeightingScheme::RelativeSquare => {
            weighted("Observations were weighted by ", math_same("1 / Y^2"), " (minimizing relative squared residuals for constant %CV scatter).")
        }
        WeightingScheme::Relative if predicted => weighted(
            "Observations were weighted by fixed-weight curve-predicted IRLS ",
            math_pm("1 / |Y_curve|", "1 / |\\hat{Y}|"),
            " (Carroll & Ruppert 1988; starting from an unweighted pass).",
        ),
        WeightingScheme::Relative => {
            weighted("Observations were weighted by ", math_same("1 / |Y|"), " (Poisson-like variance proportional to |Y|).")
        }
        WeightingScheme::GeneralPowerY(k) if predicted => {
            let ks = format_exact_float(k);
            weighted(
                "Observations were weighted by fixed-weight curve-predicted IRLS ",
                math_pm(format!("1 / |Y_curve|^{ks}"), format!("1 / |\\hat{{Y}}|^{{{ks}}}")),
                " (Carroll & Ruppert 1988).",
            )
        }
        WeightingScheme::GeneralPowerY(k) => {
            let ks = format_exact_float(k);
            weighted("Observations were weighted by ", math_pm(format!("1 / |Y|^{ks}"), format!("1 / |Y|^{{{ks}}}")), ".")
        }
        WeightingScheme::InverseX => weighted("Observations were weighted by ", math_same("1 / |X|"), "."),
        WeightingScheme::InverseX2 => weighted("Observations were weighted by ", math_same("1 / X^2"), "."),
        WeightingScheme::ObservedSd => weighted(
            "Each row mean was weighted as a single observation by ",
            math_pm("1 / SD^2", "1 / \\mathrm{SD}^2"),
            " from observed within-row scatter (replicate count N is not applied as an additional multiplier).",
        ),
    }
}

fn describe_parameter_contrasts_runs(
    s: &NonlinearFitSpec,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
    manuscript: bool,
) -> Option<Vec<TextRun>> {
    let is_curve_comp = matches!(
        s.effective_comparison(),
        Some((_, ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { .. } | ModelComparisonQuestion::SingleGlobalCurveVsSeparate))
    );
    let has_runtime_tab = res.is_computed_readable() && res.tabs.iter().any(|t| t.id == "curve_parameter_contrasts");
    if s.parameter_contrasts.is_none() && !has_runtime_tab && !is_curve_comp {
        return None;
    }

    let eff_spec = s
        .parameter_contrasts
        .clone()
        .unwrap_or_else(|| CurveParameterContrastSpec { prefer_profile_ci: s.profile_likelihood_ci, ..CurveParameterContrastSpec::default() });
    let alpha = crate::clean_alpha_cutoff(res.analysis.confidence_level.alpha());
    let ci_pct = format_exact_float(res.analysis.confidence_level.percent());
    let family_text = match eff_spec.family {
        CurveContrastFamily::AllPairs => "all curve pairs".to_owned(),
        CurveContrastFamily::VsControl { control_dataset_index } => {
            let ctrl_lbl = super::dataset_or_curve_label(res, source_ds, control_dataset_index);
            format!("each curve versus control {ctrl_lbl}")
        }
    };
    let mult_text = match eff_spec.adjustment {
        CurveContrastAdjustment::Holm => format!("Holm-Bonferroni step-down FWER adjustment (alpha = {})", format_exact_float(alpha)),
        CurveContrastAdjustment::BenjaminiHochbergFdr => {
            format!("Benjamini-Hochberg step-up FDR adjustment (Q = {})", format_exact_float(alpha))
        }
        CurveContrastAdjustment::Unadjusted => format!("no multiplicity adjustment (per-comparison alpha = {})", format_exact_float(alpha)),
    };

    if has_runtime_tab {
        let scalar_usize = |key: &str| -> usize {
            res.scalars.iter().find(|sc| sc.key == key).map(|sc| sc.value).filter(|v| v.is_finite() && *v >= 0.0).map_or(0, |v| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    v.round() as usize
                }
            })
        };
        let m = scalar_usize("contrast_family_size");
        let df = scalar_usize("contrast_joint_df");
        let prof_n = scalar_usize("contrast_profile_ci_count");
        let wald_n = scalar_usize("contrast_wald_ci_count");
        let omit_n = scalar_usize("contrast_omitted_ci_count");

        let ci_exec_desc = match (prof_n > 0, wald_n > 0, omit_n > 0) {
            (true, false, false) => format!("{ci_pct}% reparameterized profile-likelihood confidence intervals from the joint global fit"),
            (false, true, false) => {
                if eff_spec.prefer_profile_ci {
                    format!("{ci_pct}% joint-covariance Wald confidence intervals from the joint global fit (fallback from profile likelihood)")
                } else {
                    format!("{ci_pct}% joint-covariance Wald confidence intervals from the joint global fit")
                }
            }
            (true, true, false) => format!(
                "{ci_pct}% reparameterized profile-likelihood confidence intervals ({prof_n} contrast(s)) with joint-covariance Wald fallback ({wald_n} contrast(s)) from the joint global fit"
            ),
            (false, false, true) => {
                format!("omitted confidence intervals ({omit_n} contrast(s) unidentifiable, ambiguous, singular, or under Robust regression)")
            }
            _ => format!(
                "{ci_pct}% confidence intervals from the joint global fit ({prof_n} profile likelihood, {wald_n} joint-covariance Wald fallback, {omit_n} omitted)"
            ),
        };

        let msg = if manuscript {
            format!(
                "Direct curve parameter contrasts (Delta = theta_B - theta_A) were estimated from the joint global fit (df = {df}) across {family_text} (family size m = {m} per parameter), reporting {ci_exec_desc} with {mult_text}."
            )
        } else {
            format!(
                "Direct parameter contrasts (joint global fit, df = {df}): {family_text} (family size m = {m} per parameter); executed CI method: {ci_exec_desc}; multiplicity: {mult_text}."
            )
        };
        return Some(vec![plain(msg)]);
    }

    if res.is_computed_readable()
        && let Some(skipped) =
            res.checklist.iter().find(|c| matches!(c.assumption.as_str(), "Parameter contrasts (excluded control)" | "Parameter contrasts"))
    {
        return Some(vec![plain(skipped.explanation.clone())]);
    }

    // Spec-based fallback only when ResultSheet is Dirty / Imported or contrasts were skipped.
    let requested_ci = if eff_spec.prefer_profile_ci {
        "reparameterized profile-likelihood CIs (with joint-covariance Wald fallback)"
    } else {
        "joint-covariance Wald CIs"
    };
    let msg = format!("Configured direct curve parameter contrasts across {family_text} using {requested_ci} and {mult_text}.");
    Some(vec![plain(msg)])
}

fn display_equation_id(s: &NonlinearFitSpec) -> &str {
    if s.custom_dsl.as_deref().is_some_and(|d| !d.trim().is_empty()) && get_builtin_model(&s.equation_id).is_some() {
        "custom_dsl"
    } else {
        s.equation_id.as_str()
    }
}

fn resolve_equation_description(s: &NonlinearFitSpec) -> (String, Vec<String>, String, String) {
    if let Some(dsl) = s.custom_dsl.as_deref().filter(|d| !d.trim().is_empty()) {
        let compiled_params = resolve_model_from_spec(s).ok().map(|m| m.param_names().to_vec());
        let trimmed_id = s.equation_id.trim();
        let model_name = if trimmed_id.is_empty() || trimmed_id.eq_ignore_ascii_case("custom_dsl") || get_builtin_model(trimmed_id).is_some() {
            String::from("Custom equation")
        } else {
            format!("Custom equation ({trimmed_id})")
        };
        let params = compiled_params.unwrap_or_default();
        return (model_name, params, dsl.to_owned(), format!("\\mbox{{{}}}", escape_latex_inline_text(dsl)));
    }

    let model = get_builtin_model(&s.equation_id);
    let canonical_id = model.as_ref().map_or(s.equation_id.as_str(), |m| m.id());
    let name = model.as_ref().map_or_else(|| s.equation_id.clone(), |m| m.name().to_owned());
    let params = model.as_ref().map_or_else(Vec::new, |m| m.param_names().to_vec());

    let (plain_eq, tex_eq) = curvebook_fit::builtin_equation_formula(canonical_id).and_then(|f| f.display_pair()).unwrap_or_else(|| {
        let sig = if params.is_empty() { String::from("Y = f(X; theta)") } else { format!("Y = f(X; {})", params.join(", ")) };
        let tex_sig = escape_latex_math_mode(&sig);
        (sig, format!("\\mathrm{{{tex_sig}}}"))
    });
    (name, params, plain_eq, tex_eq)
}

fn opt_bound_str(bound: Option<f64>) -> String {
    bound.map_or_else(|| String::from("unbounded"), format_exact_float)
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ChecklistItem, ChecklistStatus, CiBound, CurveContrastFamily, CurveParameterContrastSpec, DataSheet,
        IdentifiabilityMode, NonlinearFitSpec, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId,
        SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_fit::{HookContext, execute_analysis};
    use curvebook_testkit::metamorphic::check_methods_report_honesty;

    use crate::{ReportFormat, ReportScope, generate_methods_report, generate_methods_report_with_scope};

    #[test]
    fn nonlinear_methods_report_surfaces_omitted_contrasts_for_excluded_control() -> Result<(), Box<dyn std::error::Error>> {
        let mut doc = ProjectDocument::new("FitExcludedCtrl")?;
        doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 3, 2)?))?)?;
        let mut nl = NonlinearFitSpec::new("straight_line");
        nl.parameter_contrasts =
            Some(CurveParameterContrastSpec { family: CurveContrastFamily::VsControl { control_dataset_index: 0 }, ..Default::default() });
        let mut fit_rs = ResultSheet::new(AnalysisSpec::new("fit-1", "xy-1", AnalysisKind::NonlinearRegression(Box::new(nl)))?)?;
        fit_rs.status = ResultStatus::UpToDate;
        fit_rs.checklist.push(ChecklistItem {
            assumption: "Parameter contrasts (excluded control)".into(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: None,
            explanation: "Pairwise parameter contrasts against control group `Vehicle` were omitted.".into(),
            remediation: None,
        });
        doc.add_result_sheet(fit_rs)?;
        let fit_txt = generate_methods_report(&doc, &SheetId::new("fit-1"), ReportFormat::PlainText)?;
        assert!(fit_txt.contains("Vehicle") && fit_txt.contains("omitted"), "{fit_txt}");
        Ok(())
    }

    fn xy_const_sheet(id: &str, xs: &[f64], ys: &[f64]) -> DataSheet {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, xs.len()).expect("xy");
        xy.x_title = String::from("X");
        xy.data_sets[0].title = String::from("Y");
        for (r, (&x, &y)) in xs.iter().zip(ys).enumerate() {
            xy.x_cells[r][0] = Cell::number(x);
            xy.data_sets[0].cells[r][0] = Cell::number(y);
        }
        DataSheet::new(SheetId::new(id), "XY", TableArchetype::Xy(xy)).expect("ds")
    }

    #[test]
    fn wald_nonlinear_report_discloses_omitted_cis_on_constant_y_and_ambiguous_fits() {
        let ds_const = xy_const_sheet("xy-const-4pl", &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0], &[5.0; 6]);
        let ds_collinear = xy_const_sheet("xy-collinear", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[2.1, 4.0, 6.2, 7.9, 10.1, 12.0]);

        let mut doc = ProjectDocument::new("F53 Nonlinear CI Honesty").expect("doc");
        doc.add_data_sheet(ds_const.clone()).expect("add const");
        doc.add_data_sheet(ds_collinear.clone()).expect("add collinear");

        // 1. Constant Y on 4PL with default Wald CIs (`profile_likelihood_ci == false`).
        let mut nl_4pl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl_4pl.profile_likelihood_ci = false;
        let spec_4pl = AnalysisSpec::new("res-const-4pl", "xy-const-4pl", AnalysisKind::NonlinearRegression(Box::new(nl_4pl))).expect("spec");
        let res_4pl = execute_analysis(&spec_4pl, &ds_const, &HookContext::default()).expect("fit 4pl");
        doc.add_result_sheet(res_4pl.clone()).expect("add res");

        // 2. Ambiguous collinear custom model `Y = (A + B) * X` with Wald CIs (both IdentifyUnstableParameters & IdentifyAmbiguousFits).
        for (id, mode) in
            [("res-ambig-unstable", IdentifiabilityMode::IdentifyUnstableParameters), ("res-ambig-flag", IdentifiabilityMode::IdentifyAmbiguousFits)]
        {
            let mut nl = NonlinearFitSpec::new("custom_collinear");
            nl.custom_dsl = Some(String::from("Y = (A + B) * X"));
            nl.profile_likelihood_ci = false;
            nl.identifiability_mode = Some(mode);
            let spec = AnalysisSpec::new(id, "xy-collinear", AnalysisKind::NonlinearRegression(Box::new(nl))).expect("spec");
            let res = execute_analysis(&spec, &ds_collinear, &HookContext::default()).expect("fit ambig");
            doc.add_result_sheet(res).expect("add ambig");
        }

        // 3. Synthetic Status: Ambiguous sheet with all Unavailable / Empty / Unstable CI cells.
        let mut nl_syn = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl_syn.profile_likelihood_ci = false;
        let mut res_syn =
            ResultSheet::new(AnalysisSpec::new("res-syn-ambig", "xy-const-4pl", AnalysisKind::NonlinearRegression(Box::new(nl_syn))).expect("spec"))
                .expect("rs");
        res_syn.status = ResultStatus::UpToDate;
        res_syn.tabs.push(ResultTab {
            id: String::from("nonlinear_parameters"),
            title: String::from("Best-Fit Values & Confidence Intervals"),
            kind: ResultTabKind::ParametersAndConfidenceIntervals,
            column_headers: vec![String::from("Best-fit value"), String::from("Std. Error"), String::from("95% Confidence Interval")],
            row_labels: vec![String::from("Bottom"), String::from("Top"), String::from("LogEC50")],
            rows: vec![
                vec![
                    ResultCell::Text(String::from("Unstable")),
                    ResultCell::Text(String::from("Unstable")),
                    ResultCell::Text(String::from("Unstable")),
                ],
                vec![
                    ResultCell::Number { value: 5.0, prefix: Some(String::from("~")), units: None },
                    ResultCell::Empty,
                    ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable },
                ],
                vec![ResultCell::Empty, ResultCell::Empty, ResultCell::Empty],
            ],
            footnotes: vec![String::from("Status: Ambiguous \u{00b7} R\u{00b2} = N/A \u{00b7} DF = 2 \u{00b7} Sy.x = 0 \u{00b7} RSS = 0")],
        });
        doc.add_result_sheet(res_syn).expect("add syn");

        for id in ["res-const-4pl", "res-ambig-flag", "res-syn-ambig"] {
            let sid = SheetId::new(id);
            let sheet = doc.result_sheet(&sid).expect("sheet");
            let full = generate_methods_report(&doc, &sid, ReportFormat::PlainText).expect("full");
            let methods = generate_methods_report_with_scope(&doc, &sid, ReportFormat::PlainText, ReportScope::Methods).expect("methods");
            for (scope, txt) in [("full", full.as_str()), ("methods", methods.as_str())] {
                assert!(
                    !txt.contains("Jacobian covariance matrix"),
                    "{id}[{scope}] must not claim Wald CIs were computed when all CIs are unavailable/unstable:\n{txt}"
                );
                assert!(
                    txt.contains("omitted") && (txt.contains("unavailable") || txt.contains("unstable") || txt.contains("ambiguous")),
                    "{id}[{scope}] must disclose omitted/unavailable CIs:\n{txt}"
                );
                let violations = check_methods_report_honesty(sheet, txt);
                assert!(violations.is_empty(), "{id}[{scope}] honesty violations: {violations:?}");
            }
        }

        // 4. Partial identifiability (`Y = (A + B) * X` and `Y = A * X + 0 * B`, Wald, IdentifyUnstableParameters):
        // A has a finite CI while B is unstable -> must honestly state Wald CIs for identifiable parameters and omit unavailable/unstable ones.
        let mut nl_part = NonlinearFitSpec::new("custom_partial");
        nl_part.custom_dsl = Some(String::from("Y = A * X + 0 * B"));
        nl_part.profile_likelihood_ci = false;
        nl_part.identifiability_mode = Some(IdentifiabilityMode::IdentifyUnstableParameters);
        let spec_part = AnalysisSpec::new("res-partial", "xy-collinear", AnalysisKind::NonlinearRegression(Box::new(nl_part))).expect("spec");
        let res_part = execute_analysis(&spec_part, &ds_collinear, &HookContext::default()).expect("fit partial");
        doc.add_result_sheet(res_part).expect("add partial");
        for id in ["res-ambig-unstable", "res-partial"] {
            let sid = SheetId::new(id);
            let sheet = doc.result_sheet(&sid).expect("sheet");
            let part_methods =
                generate_methods_report_with_scope(&doc, &sid, ReportFormat::PlainText, ReportScope::Methods).expect("partial methods");
            assert!(part_methods.contains("Jacobian covariance matrix"), "{id}: must name Jacobian covariance for identifiable A: {part_methods}");
            assert!(part_methods.contains("unavailable/unstable"), "{id}: must note omitted unstable intervals: {part_methods}");
            let part_violations = check_methods_report_honesty(sheet, &part_methods);
            assert!(part_violations.is_empty(), "{id}: partial honesty violations: {part_violations:?}");
        }

        // 5. Constant-Y on straight_line (zero residual variance, Status: Converged, all CIs Unavailable)
        // must disclose omitted CIs under BOTH Wald and profile-likelihood specs.
        for (id, profile_ci) in [("res-const-line-wald", false), ("res-const-line-prof", true)] {
            let mut nl_line = NonlinearFitSpec::new("straight_line");
            nl_line.profile_likelihood_ci = profile_ci;
            let spec_line = AnalysisSpec::new(id, "xy-const-4pl", AnalysisKind::NonlinearRegression(Box::new(nl_line))).expect("spec");
            let res_line = execute_analysis(&spec_line, &ds_const, &HookContext::default()).expect("fit line");
            doc.add_result_sheet(res_line.clone()).expect("add line");
            let txt = generate_methods_report_with_scope(&doc, &SheetId::new(id), ReportFormat::PlainText, ReportScope::Methods).expect("methods");
            assert!(!txt.contains("Jacobian covariance matrix"), "{id} must not claim Wald CIs were computed: {txt}");
            assert!(!txt.contains("Venzon-Moolgavkar"), "{id} must not claim profile CIs were computed: {txt}");
            assert!(txt.contains("omitted"), "{id} must disclose omitted CIs: {txt}");
            assert!(check_methods_report_honesty(&res_line, &txt).is_empty());
        }
    }

    #[test]
    fn f25_nonlinear_report_names_contrast_controls_mv_y_columns_per_dataset_constants_and_scalar_hooks() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{Cell, HookSource, LinearRegressionSpec, MultipleVariablesTable, ParameterRule, ParameterScope, ResultScalarEntry};

        use crate::{ReportScope, generate_methods_report_with_scope};

        // 12b + 12e: XY contrast control, PerDatasetConstant, and ResultScalar hooked constant use dataset names.
        let mut doc = ProjectDocument::new("FitNaming")?;
        let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4)?;
        xy.data_sets[0].title = "Vehicle".into();
        xy.data_sets[1].title = "DrugX".into();
        doc.add_data_sheet(DataSheet::new("xy-1", "DoseResponse", TableArchetype::Xy(xy))?)?;
        let mut lin_spec = AnalysisSpec::new("lin-1", "xy-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
        lin_spec.custom_title = Some("Linear Fit".into());
        let mut lin_rs = ResultSheet::new(lin_spec)?;
        lin_rs.status = ResultStatus::UpToDate;
        doc.add_result_sheet(lin_rs)?;

        let mut nl = NonlinearFitSpec::new("straight_line");
        nl.parameter_contrasts =
            Some(CurveParameterContrastSpec { family: CurveContrastFamily::VsControl { control_dataset_index: 1 }, ..Default::default() });
        nl.parameter_rules = vec![
            ParameterRule {
                name: "Slope".into(),
                scope: ParameterScope::PerDatasetConstant(vec![(0, 1.5), (1, 2.5)]),
                lower_bound: None,
                upper_bound: None,
                initial_override: None,
            },
            ParameterRule {
                name: "YIntercept".into(),
                scope: ParameterScope::HookedConstant(HookSource::ResultScalar {
                    result_sheet_id: SheetId::new("lin-1"),
                    parameter_key: "YIntercept".into(),
                    data_set_index: Some(1),
                }),
                lower_bound: None,
                upper_bound: None,
                initial_override: None,
            },
        ];
        let fit_rs = ResultSheet::new(AnalysisSpec::new("fit-xy", "xy-1", AnalysisKind::NonlinearRegression(Box::new(nl)))?)?;
        doc.add_result_sheet(fit_rs)?;
        for scope in [ReportScope::FullReport, ReportScope::Methods] {
            let txt = generate_methods_report_with_scope(&doc, &SheetId::new("fit-xy"), ReportFormat::PlainText, scope)?;
            assert!(txt.contains("versus control DrugX"), "12b ({scope:?}) must name control DrugX: {txt}");
            assert!(txt.contains("Vehicle = 1.5, DrugX = 2.5"), "12e XY PerDatasetConstant must name datasets ({scope:?}): {txt}");
            assert!(
                txt.contains("fitted scalar 'YIntercept' (DrugX) from 'Linear Fit'"),
                "12e ({scope:?}) must resolve ResultScalar dataset label & title: {txt}"
            );
        }

        // 12e (Column table): PerDatasetConstant prints column dataset titles rather than positional DS1/DS2.
        let mut col_tbl = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 4)?;
        col_tbl.data_sets[0].title = "Placebo".into();
        col_tbl.data_sets[1].title = "Treated".into();
        doc.add_data_sheet(DataSheet::new("col-1", "ColResp", TableArchetype::Column(col_tbl))?)?;
        let mut nl_col = NonlinearFitSpec::new("straight_line");
        nl_col.parameter_rules = vec![ParameterRule {
            name: "Slope".into(),
            scope: ParameterScope::PerDatasetConstant(vec![(0, -6.0), (1, -4.0)]),
            lower_bound: None,
            upper_bound: None,
            initial_override: None,
        }];
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("fit-col", "col-1", AnalysisKind::NonlinearRegression(Box::new(nl_col)))?)?)?;
        for scope in [ReportScope::FullReport, ReportScope::Methods] {
            let txt = generate_methods_report_with_scope(&doc, &SheetId::new("fit-col"), ReportFormat::PlainText, scope)?;
            assert!(txt.contains("Placebo = -6, Treated = -4"), "12e Column PerDatasetConstant must name columns ({scope:?}): {txt}");
        }

        // 12c: MV NonlinearRegression single mv_y_column and multi mv_y_columns use Y variable titles (never X col 0 or "Group 1").
        let mut mv = MultipleVariablesTable::new(3, 4)?;
        mv.variables[0].title = "Dose".into();
        mv.variables[1].title = "Binding".into();
        mv.variables[2].title = "Inhibition".into();
        for r in 0..4 {
            mv.variables[0].cells[r] = Cell::number((r + 1) as f64);
            mv.variables[1].cells[r] = Cell::number((r + 2) as f64);
            mv.variables[2].cells[r] = Cell::number((r + 5) as f64);
        }
        doc.add_data_sheet(DataSheet::new("mv-nl", "MvNl", TableArchetype::MultipleVariables(mv))?)?;

        let mut nl_single = NonlinearFitSpec::new("straight_line");
        nl_single.mv_x_columns = vec![0];
        nl_single.mv_y_column = Some(1);
        let mut rs_single = ResultSheet::new(AnalysisSpec::new("fit-mv-single", "mv-nl", AnalysisKind::NonlinearRegression(Box::new(nl_single)))?)?;
        rs_single.status = ResultStatus::UpToDate;
        rs_single.scalars.push(ResultScalarEntry { key: "Slope".into(), value: 1.0, units: None, data_set_index: Some(0) });
        doc.add_result_sheet(rs_single)?;
        let txt_single = generate_methods_report(&doc, &SheetId::new("fit-mv-single"), ReportFormat::PlainText)?;
        assert!(txt_single.contains("[Binding]"), "12c single mv_y_column must label scalar as [Binding]: {txt_single}");
        assert!(!txt_single.contains("[Dose]"), "12c single mv_y_column must never label curve 0 as X col [Dose]: {txt_single}");

        let mut nl_multi = NonlinearFitSpec::new("straight_line");
        nl_multi.mv_x_columns = vec![0];
        nl_multi.mv_y_columns = vec![1, 2];
        nl_multi.parameter_contrasts =
            Some(CurveParameterContrastSpec { family: CurveContrastFamily::VsControl { control_dataset_index: 1 }, ..Default::default() });
        nl_multi.parameter_rules = vec![ParameterRule {
            name: "Slope".into(),
            scope: ParameterScope::PerDatasetConstant(vec![(0, 3.0), (1, 4.0)]),
            lower_bound: None,
            upper_bound: None,
            initial_override: None,
        }];
        let rs_multi = ResultSheet::new(AnalysisSpec::new("fit-mv-multi", "mv-nl", AnalysisKind::NonlinearRegression(Box::new(nl_multi)))?)?;
        doc.add_result_sheet(rs_multi)?;
        let txt_multi = generate_methods_report(&doc, &SheetId::new("fit-mv-multi"), ReportFormat::PlainText)?;
        assert!(txt_multi.contains("versus control Inhibition"), "12c multi mv_y_columns must name Inhibition: {txt_multi}");
        assert!(txt_multi.contains("Binding = 3, Inhibition = 4"), "12c/12e multi mv_y_columns PerDatasetConstant: {txt_multi}");
        assert!(!txt_multi.contains("Group 1") && !txt_multi.contains("Group 2"), "must not emit raw Group 1/2: {txt_multi}");
        Ok(())
    }

    #[test]
    fn methods_report_discloses_persisted_fit_precision_classes() -> Result<(), Box<dyn std::error::Error>> {
        let mut doc = ProjectDocument::new("Fit Precision Report")?;
        let mut xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 2, 4)?;
        xy.data_sets[0].title = "ExactSeries".into();
        xy.data_sets[1].title = "SatSeries".into();
        doc.add_data_sheet(DataSheet::new("xy-fp", "XY", TableArchetype::Xy(xy))?)?;
        let nl = NonlinearFitSpec::new("straight_line");
        let mut rs = ResultSheet::new(AnalysisSpec::new("fit-fp", "xy-fp", AnalysisKind::NonlinearRegression(Box::new(nl)))?)?;
        rs.status = ResultStatus::UpToDate;
        rs.fit_precision_classes = vec![
            curvebook_doc::DatasetFitPrecision::new(0, curvebook_doc::FitPrecisionClass::ExactZeroResidual),
            curvebook_doc::DatasetFitPrecision::new(1, curvebook_doc::FitPrecisionClass::SaturatedZeroDf),
        ];
        doc.add_result_sheet(rs)?;
        let txt = generate_methods_report(&doc, &SheetId::new("fit-fp"), ReportFormat::PlainText)?;
        assert!(txt.contains("ExactSeries: exact zero-residual fit (df > 0)"), "got: {txt}");
        assert!(txt.contains("SatSeries: saturated fit (df = 0; not labeled exact)"), "got: {txt}");
        assert!(txt.contains("zero df alone does not imply an exact fit"), "got: {txt}");

        let lin_an = AnalysisSpec::new("lin-fp", "xy-fp", AnalysisKind::LinearRegression(curvebook_doc::LinearRegressionSpec::default()))?;
        let mut lin_rs = ResultSheet::new(lin_an)?;
        lin_rs.status = ResultStatus::UpToDate;
        lin_rs.fit_precision_classes = vec![curvebook_doc::DatasetFitPrecision::new(1, curvebook_doc::FitPrecisionClass::ExactZeroResidual)];
        doc.add_result_sheet(lin_rs)?;
        let lin_txt = generate_methods_report(&doc, &SheetId::new("lin-fp"), ReportFormat::PlainText)?;
        assert!(
            lin_txt.contains("SatSeries: exact zero-residual fit (df > 0)"),
            "linear report must use real column title from source_ds: {lin_txt}"
        );

        let ki_an = AnalysisSpec::new("ki-rep", "xy-fp", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("one_site_fit_ki"))))?;
        let mut ki_rs = ResultSheet::new(ki_an)?;
        ki_rs.status = ResultStatus::UpToDate;
        doc.add_result_sheet(ki_rs)?;
        let ki_txt = generate_methods_report(&doc, &SheetId::new("ki-rep"), ReportFormat::PlainText)?;
        assert!(
            ki_txt.contains("log10 Ki scale")
                && ki_txt.contains("asymmetric confidence interval endpoints")
                && ki_txt.contains("Cheng & Prusoff 1973")
                && ki_txt.contains("Christopoulos 1998"),
            "got: {ki_txt}"
        );

        let mut ki_rob_spec = NonlinearFitSpec::new("one_site_fit_ki");
        ki_rob_spec.method = curvebook_doc::FitMethod::RobustCauchy;
        let mut ki_rob_rs = ResultSheet::new(AnalysisSpec::new("ki-rob", "xy-fp", AnalysisKind::NonlinearRegression(Box::new(ki_rob_spec)))?)?;
        ki_rob_rs.status = ResultStatus::UpToDate;
        doc.add_result_sheet(ki_rob_rs)?;
        let ki_rob_txt = generate_methods_report(&doc, &SheetId::new("ki-rob"), ReportFormat::PlainText)?;
        assert!(
            ki_rob_txt.contains("Confidence intervals were not reported") && !ki_rob_txt.contains("profile-likelihood limits"),
            "robust Ki report must not claim profile CIs: {ki_rob_txt}"
        );

        let mut ki_prof_spec = NonlinearFitSpec::new("one_site_fit_ki");
        ki_prof_spec.profile_likelihood_ci = true;
        let mut ki_prof_rs = ResultSheet::new(AnalysisSpec::new("ki-prof", "xy-fp", AnalysisKind::NonlinearRegression(Box::new(ki_prof_spec)))?)?;
        ki_prof_rs.status = ResultStatus::UpToDate;
        doc.add_result_sheet(ki_prof_rs)?;
        let ki_prof_txt = generate_methods_report(&doc, &SheetId::new("ki-prof"), ReportFormat::PlainText)?;
        assert!(ki_prof_txt.contains("preserving open profile-likelihood limits"), "got: {ki_prof_txt}");

        let mut ki_omit_rs = ResultSheet::new(AnalysisSpec::new(
            "ki-omit",
            "xy-fp",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("one_site_fit_ki"))),
        )?)?;
        ki_omit_rs.status = ResultStatus::UpToDate;
        ki_omit_rs.tabs.push(curvebook_doc::ResultTab {
            id: String::from("nonlinear_parameters"),
            title: String::from("Best-Fit Values"),
            kind: curvebook_doc::ResultTabKind::ParametersAndConfidenceIntervals,
            column_headers: vec![String::from("Best-fit value")],
            row_labels: vec![String::from("LogKi")],
            rows: vec![vec![curvebook_doc::ResultCell::Empty]],
            footnotes: Vec::new(),
        });
        doc.add_result_sheet(ki_omit_rs)?;
        let ki_omit_txt = generate_methods_report(&doc, &SheetId::new("ki-omit"), ReportFormat::PlainText)?;
        assert!(ki_omit_txt.contains("natural-scale Ki was omitted"), "got: {ki_omit_txt}");
        Ok(())
    }
}
