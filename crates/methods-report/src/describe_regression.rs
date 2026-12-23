//! Regression, curve calculus, smoothing, AUC, nonlinear fitting, and equation formula narratives.

use curvebook_doc::{
    AreaUnderCurveSpec, AucBaseline, ChecklistStatus, ConvergenceStrictness, CurveCalculusOp, CurveCalculusSpec, CurveContrastAdjustment,
    CurveContrastFamily, CurveParameterContrastSpec, DistributionTailShade, FitMethod, HookSource, IdentifiabilityMode, LinearRegressionSpec,
    ModelComparisonMethod, ModelComparisonQuestion, ModelComparisonSpec, NonlinearFitSpec, OutlierHandling, ParameterRule, ParameterScope,
    ProjectDocument, RelationalConstraintOp, ReplicateFitMode, ResultSheet, ResultStatus, SimpleLogisticSpec, SplineLowessMethod, SplineLowessSpec,
    TheoreticalDistributionFamily, TheoreticalDistributionSpec, WeightingScheme, WeightingSource,
};
use curvebook_fit::{get_builtin_model, resolve_model_from_spec};

use super::render::{escape_latex_inline_text, escape_latex_math_mode};
use super::{ReportBlock, TextRun, bold, bullet_kv, code, format_exact_float, math_pm, math_same, pct_math, plain, plain_para};

pub(super) fn describe_curve_calculus(s: &CurveCalculusSpec) -> Vec<ReportBlock> {
    let op_desc = match s.operation {
        CurveCalculusOp::FirstDerivative => {
            String::from("first numerical differentiation (dY/dX) using centered/endpoint finite differences along sorted X coordinates")
        }
        CurveCalculusOp::SecondDerivative => String::from("second numerical differentiation (d^2Y/dX^2) along sorted X coordinates"),
        CurveCalculusOp::CumulativeIntegral { baseline } => {
            format!("cumulative trapezoidal integration above horizontal baseline Y = {} along sorted X coordinates", format_exact_float(baseline))
        }
        CurveCalculusOp::SmoothSavitzkyGolay { window, order } => {
            format!("Savitzky-Golay (1964) local polynomial smoothing (window = {window} points, polynomial order = {order})")
        }
        CurveCalculusOp::SmoothMovingAverage { window } => format!("centered unweighted moving-average smoothing (window = {window} points)"),
        CurveCalculusOp::SmoothLowess { span, robustness_iters } => format!(
            "Cleveland (1979) LOWESS local linear smoothing (span fraction = {}, {} Tukey bisquare robustness iteration(s))",
            format_exact_float(span),
            robustness_iters
        ),
    };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "XY curve calculus applied {op_desc} independently to each selected series, exposing an analyzable output table for downstream analyses."
    ))])]
}

pub(super) fn describe_spline_lowess(s: &SplineLowessSpec) -> Vec<ReportBlock> {
    let method_text = match s.method {
        SplineLowessMethod::NaturalCubicSpline => String::from(
            "A natural cubic spline (de Boor 1978; C^2 piecewise cubic with zero endpoint second derivatives S''(X_min) = S''(X_max) = 0) was fitted through the sorted distinct (X, mean Y) knots.",
        ),
        SplineLowessMethod::AkimaSubspline => String::from(
            "An Akima subspline (Akima 1970; C^1 piecewise cubic using five-point secant slope weighting to suppress overshoot around sharp transitions) was fitted through the sorted distinct (X, mean Y) knots.",
        ),
        SplineLowessMethod::SmoothingSpline => {
            let param = if let Some(df) = s.smoothing_df {
                format!(" with target effective degrees of freedom df = {df:.3}")
            } else if let Some(knots) = s.smoothing_knots {
                format!(" parameterized by {knots} effective knots")
            } else {
                String::from(" with automatic effective degrees of freedom")
            };
            format!(
                "A penalized cubic smoothing spline (Reinsch 1967; Hutchinson & de Hoog 1985) minimizing weighted RSS plus curvature penalty was fitted{param}."
            )
        }
        SplineLowessMethod::Lowess => {
            let frac = s.effective_lowess_fraction();
            let preset_note = if s.lowess_fraction.is_some() {
                format!("custom span fraction f = {frac:.3}")
            } else {
                format!("{} preset (f = {frac:.2})", s.lowess_preset.label())
            };
            format!(
                "Cleveland (1979) LOWESS tricube-weighted local linear regression was fitted using the {preset_note} and {} Tukey bisquare robustness pass(es), enforcing at least 4 * N sampled polyline vertices.",
                s.lowess_robustness_iters
            )
        }
        SplineLowessMethod::PointToPoint => String::from(
            "A dense data-space piecewise-linear point-to-point curve was resampled onto polyline vertices (preserving linear data-space trajectories on logarithmic axes).",
        ),
    };
    let mut extras = Vec::new();
    extras.push(format!("Curve overlay resolution was configured to {} vertices.", s.segment_count));
    if s.emit_curve_coordinates_tab {
        extras.push(String::from("Sampled (X, Y) curve coordinates were emitted as an auxiliary result tab."));
    }
    if s.interpolate_unknowns {
        extras.push(String::from(
            "Nonparametric standard-curve interpolation evaluated S(X) for (X, blank Y) rows and solved S(X) = Y for (blank X, Y) rows.",
        ));
    }
    vec![ReportBlock::Paragraph(vec![plain(format!("{method_text} {}", extras.join(" ")))])]
}

pub(super) fn describe_area_under_curve(s: &AreaUnderCurveSpec) -> Vec<ReportBlock> {
    let baseline_text = match s.baseline {
        AucBaseline::Fixed { value } => format!("a fixed horizontal reference baseline at Y = {}", format_exact_float(value)),
        AucBaseline::FirstPoint => String::from(
            "a per-series first-point baseline evaluated at the start of the active integration window (linearly interpolated when clipped)",
        ),
    };
    let window_text = match (s.x_min, s.x_max) {
        (Some(lo), Some(hi)) => format!(
            "partial integration window [{}, {}] with exact linear interpolation at clipped boundaries",
            format_exact_float(lo),
            format_exact_float(hi)
        ),
        (Some(lo), None) => format!(
            "one-sided integration window starting at X = {} (linearly interpolated when between sampled knots) through each series's final finite X",
            format_exact_float(lo)
        ),
        (None, Some(hi)) => format!(
            "one-sided integration window from each series's first finite X through X = {} (linearly interpolated when between sampled knots)",
            format_exact_float(hi)
        ),
        (None, None) => String::from("the full observed finite X span of each series"),
    };
    let se_text = if s.independent_time_points {
        String::from(
            "Because independent time-point cohorts/subjects were declared, analytical Bailer (1988) standard errors of signed net AUC (NetAreaSe) were computed from exact linear-functional knot weights whenever every contributing knot carried a finite point SE (n >= 2).",
        )
    } else {
        String::from(
            "Bailer (1988) net-area standard errors were omitted (independent_time_points = false), because longitudinal/repeated-measures time points violate the independence assumption and omitting within-subject/well covariance can bias SE in either direction.",
        )
    };
    let mut peak_filters = Vec::new();
    if s.min_peak_height > 0.0 {
        peak_filters.push(format!("minimum height above baseline >= {}", format_exact_float(s.min_peak_height)));
    }
    if s.min_area_fraction > 0.0 {
        peak_filters.push(format!("minimum positive area fraction >= {}", format_exact_float(s.min_area_fraction)));
    }
    let peak_text = if peak_filters.is_empty() {
        String::from("All baseline-crossing peaks within the effective integration window were retained.")
    } else {
        format!("Peaks within the effective integration window were filtered by {}.", peak_filters.join(" and "))
    };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Area under the curve (AUC) was computed by the linear trapezoidal rule (Yeh & Kwan 1978) over {window_text}, using {baseline_text} and linear bridging across interior missing or excluded observations. {se_text} {peak_text}"
    ))])]
}

pub(super) fn describe_linear_regression(s: &LinearRegressionSpec, res: &ResultSheet) -> Vec<ReportBlock> {
    let range = s.x_range_filter.filter(|(lo, hi)| lo.is_some() || hi.is_some()).map_or_else(String::new, |(lo, hi)| {
        format!(" The fit included observations within X bounds [{}, {}].", opt_bound_str(lo), opt_bound_str(hi))
    });
    let plot_bounds = match (s.plot_x_min, s.plot_x_max) {
        (Some(lo), Some(hi)) => format!(" The fitted curve was plotted over custom X bounds [{lo}, {hi}]."),
        (Some(lo), None) => format!(" The fitted curve was plotted starting at custom X bound {lo}."),
        (None, Some(hi)) => format!(" The fitted curve was plotted up to custom X bound {hi}."),
        (None, None) => String::new(),
    };
    if s.deming_model_ii {
        let error_desc = if s.deming_error_from_duplicates {
            let find = |k: &str| res.scalars.iter().find(|sc| sc.key == k).map(|sc| format_exact_float(sc.value));
            let base = "with measurement-error SDs estimated from duplicate replicate pairs via Dahlberg's repeatability formula (Dahlberg 1940; Linnet 1990; Bland & Altman 1996";
            match (res.is_computed_readable(), find("DemingRepeatabilitySdX"), find("DemingRepeatabilitySdY"), find("DemingLambda")) {
                (true, Some(sx), Some(sy), Some(l)) => format!("{base}; SD_X = {sx}, SD_Y = {sy}, lambda = {l})"),
                _ => format!("{base})"),
            }
        } else {
            match s.deming_error {
                curvebook_doc::DemingErrorSpec::EqualError => String::from("assuming equal X and Y error variances (lambda = 1)"),
                curvebook_doc::DemingErrorSpec::StandardDeviations { sd_x, sd_y } => {
                    format!("with specified error SDs (SD_X = {sd_x}, SD_Y = {sd_y})")
                }
                curvebook_doc::DemingErrorSpec::VarianceRatio { lambda } => format!("with error variance ratio lambda = {lambda}"),
            }
        };
        let extend_str = if s.extend_line_to_x_intercept { " Enabled outputs: fitted line extended to X-intercept." } else { "" };
        return vec![ReportBlock::Paragraph(vec![plain(format!(
            "Model II Deming linear regression was fitted {error_desc} to account for measurement error in both X and Y variables, with standard errors and confidence intervals computed by leave-one-out jackknife resampling.{extend_str}{range}{plot_bounds}"
        ))])];
    }
    let constraint = match s.effective_fixed_point() {
        Some((0.0, 0.0)) => String::from("constrained through the origin (Y = Slope * X)"),
        Some((x0, y0)) => format!("constrained through fixed point ({x0}, {y0}) (Y - {y0} = Slope * (X - {x0}))"),
        None => String::from("with free Y-intercept (Y = Slope * X + YIntercept)"),
    };
    let cb_label =
        if s.working_hotelling_bands { "Working-Hotelling (1929) simultaneous confidence bands" } else { "pointwise Student-t confidence bands" };
    let extras: Vec<&str> = [
        (s.confidence_bands, cb_label),
        (s.prediction_bands, "prediction bands"),
        (s.interpolate_unknowns, "standard-curve inverse/forward unknown interpolation"),
        (s.standard_addition, "standard-addition unknown concentration (-X-intercept) with Fieller CI"),
        (s.extend_line_to_x_intercept, "fitted line extended to X-intercept"),
    ]
    .into_iter()
    .filter_map(|(enabled, label)| enabled.then_some(label))
    .collect();
    let replicate_mode = if s.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        " Replicates within each row were collapsed to unweighted row means (1 observation per row)."
    } else {
        ""
    };
    let extra_str = if extras.is_empty() { String::new() } else { format!(" Enabled outputs: {}.", extras.join(", ")) };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Ordinary least-squares simple linear regression was fitted {constraint}, including a runs test for departure from linearity and ANCOVA comparison of slopes and intercepts when multiple datasets are present.{replicate_mode}{extra_str}{range}{plot_bounds}"
    ))])]
}

pub(super) fn describe_simple_logistic(s: &SimpleLogisticSpec) -> Vec<ReportBlock> {
    let mut extras = Vec::new();
    if s.confidence_bands {
        extras.push("sigmoid probability confidence bands");
    }
    if s.emit_row_classification {
        extras.push("row-level classification and automatic prediction for blank-Y rows");
    }
    let extra_str = if extras.is_empty() { String::new() } else { format!(" Enabled outputs: {}.", extras.join(", ")) };
    let range_str = match (s.plot_x_min, s.plot_x_max) {
        (Some(lo), Some(hi)) => format!(" The fitted sigmoid curve was evaluated over X in [{lo}, {hi}]."),
        (Some(lo), None) => format!(" The fitted sigmoid curve started at X = {lo}."),
        (None, Some(hi)) => format!(" The fitted sigmoid curve ended at X = {hi}."),
        (None, None) => String::new(),
    };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Standalone simple binary logistic regression (logit P(Y=1 | X) = beta_0 + beta_1 * X) was fitted by Newton-Raphson / Fisher scoring IRLS maximum likelihood on single-subcolumn XY data with Y in {{0, 1}}. Parameter inference included asymptotic standard errors, Wald Z-tests, likelihood-ratio G^2 test against the intercept-only null, asymmetrical profile-likelihood confidence intervals (including odds ratios and X at 50%), deviance, AICc, Tjur's R^2, Cox-Snell R^2, DeLong ROC AUC, classification at cutoff {}, and explicit collinearity / separation diagnostics (Hosmer, Lemeshow & Sturdivant 2013; Tjur 2009; Heinze & Schemper 2002).{extra_str}{range_str}",
        s.classification_cutoff
    ))])]
}

struct PartitionedParameterRules<'a> {
    applied: Vec<(&'a str, &'a ParameterRule)>,
    ignored_unknown: usize,
    ignored_duplicate: usize,
}

fn partition_parameter_rules<'a>(rules: &'a [ParameterRule], known_params: &'a [String]) -> PartitionedParameterRules<'a> {
    let mut applied: Vec<(&'a str, &'a ParameterRule)> = Vec::new();
    let mut seen_canonical: Vec<String> = Vec::new();
    let mut ignored_unknown = 0_usize;
    let mut ignored_duplicate = 0_usize;

    if known_params.is_empty() {
        for rule in rules {
            if seen_canonical.iter().any(|prev| prev.eq_ignore_ascii_case(&rule.name)) {
                ignored_duplicate += 1;
            } else {
                seen_canonical.push(rule.name.clone());
                applied.push((rule.name.as_str(), rule));
            }
        }
        return PartitionedParameterRules { applied, ignored_unknown, ignored_duplicate };
    }

    for rule in rules {
        let Some(canonical) = known_params.iter().find(|p| p.eq_ignore_ascii_case(&rule.name)) else {
            ignored_unknown += 1;
            continue;
        };
        if seen_canonical.iter().any(|prev| prev.eq_ignore_ascii_case(canonical)) {
            ignored_duplicate += 1;
            continue;
        }
        seen_canonical.push(canonical.clone());
        applied.push((canonical.as_str(), rule));
    }
    PartitionedParameterRules { applied, ignored_unknown, ignored_duplicate }
}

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

fn append_nonlinear_ci_runs(runs: &mut Vec<TextRun>, s: &NonlinearFitSpec, conf_percent: f64, manuscript: bool) {
    if s.method == FitMethod::RobustCauchy {
        runs.push(plain(if manuscript {
            " Robust Cauchy regression reported best-fit parameter estimates, residuals, and RSDR without least-squares standard errors or confidence intervals."
        } else {
            " In Robust (Cauchy) regression mode, least-squares standard errors, parameter confidence intervals, covariance matrices, confidence/prediction bands, AICc/BIC, and Extra-SS F / AICc / LRT model comparisons are not applicable (NotApplicableInRobustMode); best-fit parameter estimates, residuals, and RSDR are reported."
        }));
        return;
    }
    let conf_pct = format_exact_float(conf_percent);
    if s.profile_likelihood_ci {
        runs.extend([
            plain(" Asymmetrical "),
            pct_math(&conf_pct),
            plain(if manuscript {
                " confidence intervals were computed by Venzon-Moolgavkar profile-likelihood root finding."
            } else {
                " confidence intervals were computed by Venzon-Moolgavkar profile-likelihood root finding (supporting open/unbounded bounds on flat likelihood plateaus)."
            }),
        ]);
    } else {
        runs.extend([
            plain(" Symmetric asymptotic "),
            pct_math(&conf_pct),
            plain(" confidence intervals were computed from the Jacobian covariance matrix and Student's t critical value."),
        ]);
    }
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

pub(super) fn describe_nonlinear_regression_manuscript(doc: &ProjectDocument, s: &NonlinearFitSpec, res: &ResultSheet) -> Vec<ReportBlock> {
    if let Some(dist_spec) = &s.plot_distribution {
        return describe_theoretical_distribution_plot(dist_spec);
    }
    let mut blocks = Vec::new();
    let withheld_py_irls = result_withheld_likelihood_criteria_in_predicted_y_irls(s, res);
    let (model_name, model_params, formula_plain, formula_latex) = resolve_equation_description(s);
    let mut fit_runs = vec![
        plain(format!("Data were fitted to the {model_name} model (")),
        math_pm(formula_plain, formula_latex),
        plain(if model_params.is_empty() { String::from("). ") } else { format!("; parameters: {}). ", model_params.join(", ")) }),
    ];
    append_nonlinear_method_runs(&mut fit_runs, s, true);
    fit_runs.push(plain(". "));
    fit_runs.extend(describe_weighting_runs(s.weighting, s.weighting_source));
    if withheld_py_irls {
        fit_runs.push(plain(
            " Because fixed-weight IRLS does not maximize the prediction-dependent Gaussian log-likelihood, Gaussian likelihood criteria (AICc, BIC, and LRT) were withheld while GLS parameter standard errors and confidence intervals were retained.",
        ));
    }
    if s.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        fit_runs.push(plain(" Replicates within each row were collapsed to unweighted row means (1 observation per row)."));
    }
    append_nonlinear_ci_runs(&mut fit_runs, s, res.analysis.confidence_level.percent(), true);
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
                describe_fixed_or_shared_rule_runs(Some(doc), cname, rule)
            });
        }
        if !bounded.is_empty() {
            push_sep(&mut details);
            push_rule_sentence(&mut details, "Box-constrained parameter estimation", &bounded, |cname, rule| {
                describe_bounded_rule_runs(true, cname, rule)
            });
        }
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
    if let Some(contrast_runs) = describe_parameter_contrasts_runs(s, res, true) {
        push_sep(&mut details);
        details.extend(contrast_runs);
    }
    let checks: Vec<&str> = [
        (s.replicates_lack_of_fit_test && s.method != FitMethod::RobustCauchy, "replicates lack-of-fit F-test"),
        (s.normality_of_residuals, "residual normality testing (D'Agostino-Pearson, Shapiro-Wilk, Anderson-Darling, Lilliefors KS)"),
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

pub(super) fn format_hook_source_with_doc(doc: Option<&ProjectDocument>, hook: &HookSource) -> String {
    match hook {
        HookSource::InfoConstant { info_sheet_id: Some(sheet_id), constant_name } => match doc {
            Some(d) => format!("info constant '{constant_name}' from '{}'", d.info_sheet(sheet_id).map_or("linked info sheet", |s| s.title.as_str())),
            None => format!("info constant '{constant_name}' on sheet '{}'", sheet_id.as_str()),
        },
        HookSource::InfoConstant { info_sheet_id: None, constant_name } => {
            format!("info constant '{constant_name}' {} paired info sheet", if doc.is_some() { "from" } else { "on" })
        }
        HookSource::ResultScalar { result_sheet_id, parameter_key, data_set_index } => {
            let src = match doc {
                Some(d) => d.result_sheet(result_sheet_id).map_or("upstream analysis", ResultSheet::title),
                None => result_sheet_id.as_str(),
            };
            match data_set_index {
                Some(idx) => format!("fitted scalar '{parameter_key}' (dataset {}) from '{src}'", idx + 1),
                None => format!("fitted scalar '{parameter_key}' from '{src}'"),
            }
        }
        HookSource::ColumnTitleValue { data_sheet_id, data_set_index } => match doc {
            Some(d) => {
                format!("column {} title from '{}'", data_set_index + 1, d.data_sheet(data_sheet_id).map_or("source table", |s| s.title.as_str()))
            }
            None => format!("column {} title on sheet '{}'", data_set_index + 1, data_sheet_id.as_str()),
        },
        HookSource::FileConstant(kind) => format!("project file constant '{}'", kind.token_key()),
    }
}

type NamedRule<'a> = (&'a str, &'a ParameterRule);

fn is_fixed_parameter_scope(scope: &ParameterScope) -> bool {
    matches!(
        scope,
        ParameterScope::Constant(_) | ParameterScope::HookedConstant(_) | ParameterScope::PerDatasetConstant(_) | ParameterScope::ColumnTitleConstant
    )
}

fn has_estimation_bounds(rule: &ParameterRule) -> bool {
    (rule.lower_bound.is_some() || rule.upper_bound.is_some())
        && matches!(rule.scope, ParameterScope::Local | ParameterScope::SharedGlobal | ParameterScope::PerDatasetConstant(_))
}

fn split_fixed_and_bounded_rules<'a>(applied: &[NamedRule<'a>]) -> (Vec<NamedRule<'a>>, Vec<NamedRule<'a>>) {
    let mut fixed_or_shared = Vec::new();
    let mut bounded = Vec::new();
    for &(cname, rule) in applied {
        let is_bounded = has_estimation_bounds(rule);
        if is_fixed_parameter_scope(&rule.scope) || !is_bounded {
            fixed_or_shared.push((cname, rule));
        }
        if is_bounded {
            bounded.push((cname, rule));
        }
    }
    (fixed_or_shared, bounded)
}

fn fixed_or_shared_heading(rules: &[NamedRule<'_>]) -> &'static str {
    let has_fixed = rules.iter().any(|(_, r)| is_fixed_parameter_scope(&r.scope));
    let has_shared = rules.iter().any(|(_, r)| matches!(r.scope, ParameterScope::SharedGlobal));
    let has_local = rules.iter().any(|(_, r)| matches!(r.scope, ParameterScope::Local));
    match (has_fixed, has_shared, has_local) {
        (true, false, false) => "Fixed parameters (a priori)",
        (true, _, _) => "Fixed and shared parameters",
        (false, true, false) => "Shared parameters",
        (false, _, _) => "Parameter estimation rules",
    }
}

fn push_rule_sentence(dst: &mut Vec<TextRun>, heading: &str, rules: &[NamedRule<'_>], mut render: impl FnMut(&str, &ParameterRule) -> Vec<TextRun>) {
    dst.push(plain(format!("{heading}: ")));
    for (idx, &(cname, rule)) in rules.iter().enumerate() {
        if idx > 0 {
            dst.push(plain("; "));
        }
        dst.extend(render(cname, rule));
    }
    dst.push(plain("."));
}

fn describe_fixed_or_shared_rule_runs(doc: Option<&ProjectDocument>, canonical_name: &str, rule: &ParameterRule) -> Vec<TextRun> {
    let manuscript = doc.is_some();
    let per_ds_str =
        |pairs: &[(usize, f64)]| pairs.iter().map(|(ds, v)| format!("DS{} = {}", ds + 1, format_exact_float(*v))).collect::<Vec<_>>().join(", ");
    let scope_desc = match (&rule.scope, manuscript) {
        (ParameterScope::Local, true) => String::from("fitted independently per dataset"),
        (ParameterScope::Local, false) => String::from("fitted independently per dataset (local)"),
        (ParameterScope::SharedGlobal, _) => String::from("shared globally across all datasets"),
        (ParameterScope::Constant(v), true) => format!("fixed at {}", format_exact_float(*v)),
        (ParameterScope::Constant(v), false) => format!("fixed constant {}", format_exact_float(*v)),
        (ParameterScope::HookedConstant(hook), true) => format!("fixed to {}", format_hook_source_with_doc(doc, hook)),
        (ParameterScope::HookedConstant(hook), false) => format!("fixed to hooked constant ({})", format_hook_source_with_doc(doc, hook)),
        (ParameterScope::PerDatasetConstant(pairs), _) => format!("fixed per dataset ({})", per_ds_str(pairs)),
        (ParameterScope::ColumnTitleConstant, true) => String::from("fixed to the numeric dataset column title"),
        (ParameterScope::ColumnTitleConstant, false) => String::from("fixed to numeric value parsed from dataset column title"),
    };
    let mut runs =
        if manuscript { vec![plain(format!("{canonical_name} {scope_desc}"))] } else { vec![code(canonical_name), plain(format!(": {scope_desc}"))] };
    let show_init = !manuscript
        && !matches!(rule.scope, ParameterScope::Constant(_) | ParameterScope::HookedConstant(_) | ParameterScope::ColumnTitleConstant)
        && !has_estimation_bounds(rule);
    if show_init && let Some(init) = rule.initial_override {
        runs.push(plain(format!("; initial estimate override = {}", format_exact_float(init))));
    }
    runs
}

fn describe_bounded_rule_runs(manuscript: bool, canonical_name: &str, rule: &ParameterRule) -> Vec<TextRun> {
    let scope_desc = match (&rule.scope, manuscript) {
        (ParameterScope::SharedGlobal, _) => "shared globally across all datasets",
        (ParameterScope::PerDatasetConstant(_), true) => "(remaining datasets) fitted independently",
        (ParameterScope::PerDatasetConstant(_), false) => "remaining datasets fitted independently (local)",
        (_, true) => "fitted independently per dataset",
        (_, false) => "fitted independently per dataset (local)",
    };
    let mut runs =
        if manuscript { vec![plain(format!("{canonical_name} {scope_desc}"))] } else { vec![code(canonical_name), plain(format!(": {scope_desc}"))] };
    if let Some(lo) = rule.lower_bound {
        let ls = format_exact_float(lo);
        runs.extend([plain(if manuscript { " with lower bound " } else { "; lower bound " }), math_pm(format!(">= {ls}"), format!("\\ge {ls}"))]);
    }
    if let Some(hi) = rule.upper_bound {
        let hs = format_exact_float(hi);
        let sep = match (manuscript, rule.lower_bound.is_some()) {
            (false, _) => "; upper bound ",
            (true, true) => " and upper bound ",
            (true, false) => " with upper bound ",
        };
        runs.extend([plain(sep), math_pm(format!("<= {hs}"), format!("\\le {hs}"))]);
    }
    if !manuscript && let Some(init) = rule.initial_override {
        runs.push(plain(format!("; initial estimate override = {}", format_exact_float(init))));
    }
    runs
}

fn model_comparison_method_label(method: ModelComparisonMethod) -> &'static str {
    match method {
        ModelComparisonMethod::ExtraSumOfSquaresF => "the extra-sum-of-squares F-test",
        ModelComparisonMethod::Aicc => "AICc",
        ModelComparisonMethod::LikelihoodRatioTest => "the likelihood-ratio test",
    }
}

fn alt_equation_name(alternative_equation_id: &str) -> String {
    get_builtin_model(alternative_equation_id).map_or_else(|| alternative_equation_id.to_owned(), |m| m.name().to_owned())
}

fn describe_model_comparison_question_manuscript(method: ModelComparisonMethod, question: &ModelComparisonQuestion) -> Vec<TextRun> {
    let m_txt = model_comparison_method_label(method);
    match question {
        ModelComparisonQuestion::AlternativeEquation { alternative_equation_id } => {
            let alt_name = alt_equation_name(alternative_equation_id);
            match method {
                ModelComparisonMethod::ExtraSumOfSquaresF => vec![plain(format!(
                    "Nested model selection compared the primary model against {alt_name} using the extra-sum-of-squares F-test."
                ))],
                ModelComparisonMethod::Aicc => vec![
                    plain(format!("Model selection compared the primary model against {alt_name} via ")),
                    math_pm("AICc", "\\mathrm{AIC}_c"),
                    plain(", Akaike weights, and evidence ratio."),
                ],
                ModelComparisonMethod::LikelihoodRatioTest => {
                    vec![plain(format!("Nested model selection compared the primary model against {alt_name} using the likelihood-ratio test."))]
                }
            }
        }
        ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params } => {
            if method == ModelComparisonMethod::Aicc {
                vec![
                    plain(format!(
                        "Model comparison evaluated sharing {} globally across datasets versus fitting them separately via ",
                        shared_params.join(", ")
                    )),
                    math_pm("AICc", "\\mathrm{AIC}_c"),
                    plain(", Akaike weights, and evidence ratio."),
                ]
            } else {
                vec![plain(format!(
                    "Model comparison tested whether {} were invariant across datasets versus fitted separately using {m_txt}.",
                    shared_params.join(", ")
                ))]
            }
        }
        ModelComparisonQuestion::SingleGlobalCurveVsSeparate => {
            if method == ModelComparisonMethod::Aicc {
                vec![
                    plain("Model comparison evaluated a single global curve for all datasets versus separate per-dataset curves via "),
                    math_pm("AICc", "\\mathrm{AIC}_c"),
                    plain(", Akaike weights, and evidence ratio."),
                ]
            } else {
                vec![plain(format!(
                    "Model comparison tested whether a single global curve fitted all datasets versus separate per-dataset curves using {m_txt}."
                ))]
            }
        }
        ModelComparisonQuestion::ParameterEqualsTheoretical { param, theoretical_value } => {
            if method == ModelComparisonMethod::Aicc {
                vec![
                    plain(format!(
                        "Model comparison evaluated fixing {param} at {} versus an unconstrained estimate via ",
                        format_exact_float(*theoretical_value)
                    )),
                    math_pm("AICc", "\\mathrm{AIC}_c"),
                    plain(", Akaike weights, and evidence ratio."),
                ]
            } else {
                vec![plain(format!(
                    "Model comparison tested whether {param} equaled {} versus an unconstrained estimate using {m_txt}.",
                    format_exact_float(*theoretical_value)
                ))]
            }
        }
    }
}

pub(super) fn describe_theoretical_distribution_plot(dist: &TheoreticalDistributionSpec) -> Vec<ReportBlock> {
    let fam_lbl = match dist.family {
        TheoreticalDistributionFamily::Normal => "Normal (Gaussian)",
        TheoreticalDistributionFamily::StudentT => "Student's t",
        TheoreticalDistributionFamily::FisherF => "Fisher-Snedecor F",
        TheoreticalDistributionFamily::ChiSquare => "Chi-square",
        TheoreticalDistributionFamily::Binomial => "Binomial",
        TheoreticalDistributionFamily::Poisson => "Poisson",
    };
    let mode_lbl = if dist.cumulative {
        "cumulative distribution function (CDF)"
    } else if matches!(dist.family, TheoreticalDistributionFamily::Binomial | TheoreticalDistributionFamily::Poisson) {
        "probability mass function (PMF)"
    } else {
        "probability density function (PDF)"
    };
    let params_str: Vec<String> = dist.parameters.iter().map(|&p| format_exact_float(p)).collect();
    let shade_note = match dist.tail_shade {
        DistributionTailShade::None => String::new(),
        DistributionTailShade::LowerTail { cutoff } => format!(" Shaded lower tail X <= {}.", format_exact_float(cutoff)),
        DistributionTailShade::UpperTail { cutoff } => format!(" Shaded upper tail X >= {}.", format_exact_float(cutoff)),
        DistributionTailShade::TwoTailed { lower, upper } => {
            format!(" Shaded outer tails X <= {} and X >= {}.", format_exact_float(lower), format_exact_float(upper))
        }
        DistributionTailShade::Between { lower, upper } => {
            format!(" Shaded central interval [{}, {}].", format_exact_float(lower), format_exact_float(upper))
        }
    };
    plain_para(format!(
        "Theoretical {fam_lbl} {mode_lbl} was evaluated across a deterministic grid (parameters: [{}]), emitting an analyzable coordinate table and summary scalars.{shade_note}",
        params_str.join(", ")
    ))
}

pub(super) fn describe_nonlinear_regression(s: &NonlinearFitSpec, res: &ResultSheet) -> Vec<ReportBlock> {
    if let Some(dist_spec) = &s.plot_distribution {
        return describe_theoretical_distribution_plot(dist_spec);
    }
    let mut blocks = Vec::new();

    // 1. Model identity and mathematical equation formula
    let (model_name, model_params, formula_plain, formula_latex) = resolve_equation_description(s);
    blocks.push(ReportBlock::Paragraph(bullet_kv(
        "Model and equation",
        [
            plain(format!("{model_name} (")),
            code(&s.equation_id),
            plain("). Equation: "),
            math_pm(formula_plain, formula_latex),
            plain(if model_params.is_empty() { String::new() } else { format!("; parameters: {}.", model_params.join(", ")) }),
        ],
    )));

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
    obj_runs.extend(describe_weighting_runs(s.weighting, s.weighting_source));
    if withheld_py_irls {
        obj_runs.push(plain(
            " Because fixed-weight Predicted-Y IRLS does not maximize the prediction-dependent Gaussian log-likelihood, Gaussian likelihood criteria (AICc, BIC, and LRT) were withheld (WithheldInPredictedYIrls) while GLS parameter standard errors and confidence intervals remain reported.",
        ));
    }
    if s.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        obj_runs.push(plain(" Replicates within each row were collapsed to unweighted row means (1 observation per row)."));
    }
    if s.emit_cleaned_data_tab {
        obj_runs.push(plain(" An analyzable Cleaned Data table excluding ROUT-identified outliers was emitted."));
    }
    append_nonlinear_ci_runs(&mut obj_runs, s, res.analysis.confidence_level.percent(), false);
    blocks.push(ReportBlock::Paragraph(obj_runs));

    // 3. Fixed/shared parameters and box-constrained estimation (SP6.2)
    if !s.parameter_rules.is_empty() {
        let part = partition_parameter_rules(&s.parameter_rules, &model_params);
        let (fixed_or_shared, bounded) = split_fixed_and_bounded_rules(&part.applied);
        if !fixed_or_shared.is_empty() {
            let rule_bullets: Vec<Vec<TextRun>> =
                fixed_or_shared.iter().map(|&(cname, r)| describe_fixed_or_shared_rule_runs(None, cname, r)).collect();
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
    append_nonlinear_identifiability_and_flags(s, &mut extras);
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
    if let Some(contrast_runs) = describe_parameter_contrasts_runs(s, res, false) {
        extras.push(contrast_runs);
    }
    if let Some((x_lo, x_hi)) = s.x_range_filter {
        extras.push(vec![plain(format!("X range filter: [{} , {}].", opt_bound_str(x_lo), opt_bound_str(x_hi)))]);
    }
    if let Some((y_lo, y_hi)) = s.y_range_filter {
        extras.push(vec![plain(format!("Y range filter: [{} , {}].", opt_bound_str(y_lo), opt_bound_str(y_hi)))]);
    }
    let mut checks: Vec<&str> = [
        (s.replicates_lack_of_fit_test && s.method != FitMethod::RobustCauchy, "replicates lack-of-fit F-test"),
        (s.normality_of_residuals, "residual normality battery (D'Agostino-Pearson, Shapiro-Wilk, Anderson-Darling, Lilliefors KS)"),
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
    if !extras.is_empty() {
        blocks.push(ReportBlock::Bullets(extras));
    }

    blocks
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

fn append_nonlinear_identifiability_and_flags(s: &NonlinearFitSpec, extras: &mut Vec<Vec<TextRun>>) {
    if let Some(mode) = s.effective_identifiability_mode() {
        let mode_desc = match mode {
            IdentifiabilityMode::IdentifyUnstableParameters => {
                "Parameter identifiability used greedy Hessian condition-number reduction (kappa(H) > 10 / sqrt(eps_mach)), marking unstable parameters while preserving well-conditioned estimates and intervals."
            }
            IdentifiabilityMode::IdentifyAmbiguousFits => {
                "Parameter identifiability used the dependency criterion (Dependency > 0.9999 or rank-deficient Jacobian), flagging ambiguous fits with '~' prefixes."
            }
            IdentifiabilityMode::ReportAll => "Parameter identifiability reporting was set to ReportAll (unconditional raw parameter reporting).",
        };
        extras.push(vec![plain(mode_desc)]);
    }
    if let Some(rules) = &s.fit_flag_rules
        && rules.has_any_rule()
    {
        let mut parts = Vec::new();
        if let Some(v) = rules.min_r_squared {
            parts.push(format!("R^2 < {}", format_exact_float(v)));
        }
        if let Some(v) = rules.min_observations {
            parts.push(format!("N < {v}"));
        }
        if let Some(v) = rules.max_dependency {
            parts.push(format!("max dependency > {}", format_exact_float(v)));
        }
        if let Some(v) = rules.min_normality_p {
            parts.push(format!("normality p < {}", format_exact_float(v)));
        }
        if let Some(v) = rules.min_runs_or_lof_p {
            parts.push(format!("runs/lack-of-fit p < {}", format_exact_float(v)));
        }
        if let Some(v) = rules.max_rout_outliers {
            parts.push(format!("ROUT outliers > {v}"));
        }
        let excl_note = if rules.exclude_flagged_from_summary { " (flagged fits excluded from Monte Carlo summaries)" } else { "" };
        extras.push(vec![plain(format!("Automated fit-quality flag rules: {}{excl_note}.", parts.join(", ")))]);
    }
    if !s.relational_constraints.is_empty() {
        let rel_parts: Vec<String> = s
            .relational_constraints
            .iter()
            .map(|r| {
                let op = match r.op {
                    RelationalConstraintOp::GreaterThan => ">",
                    RelationalConstraintOp::GreaterOrEqual => ">=",
                    RelationalConstraintOp::LessThan => "<",
                    RelationalConstraintOp::LessOrEqual => "<=",
                };
                if r.margin == 0.0 {
                    format!("{} {op} {}", r.lhs_param, r.rhs_param)
                } else {
                    format!("{} {op} {} + {}", r.lhs_param, r.rhs_param, format_exact_float(r.margin))
                }
            })
            .collect();
        extras.push(vec![plain(format!("Relational parameter ordering constraints enforced: {}.", rel_parts.join(", ")))]);
    }
    if s.emit_extra_gof {
        extras.push(vec![plain(
            "Extended goodness-of-fit diagnostics (Adjusted R^2, Weighted R^2, RMSE, and Poisson deviance metrics where applicable) were reported.",
        )]);
    }
    if let Some(param) = s.summary_parameter.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        extras.push(vec![plain("Parameter summary table emitted for "), code(param), plain(".")]);
    }
    if let Some(digits) = s.output_significant_digits {
        extras.push(vec![plain(format!("Output formatting precision: {digits} significant digits."))]);
    }
}

fn describe_parameter_contrasts_runs(s: &NonlinearFitSpec, res: &ResultSheet, manuscript: bool) -> Option<Vec<TextRun>> {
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
    let alpha = res.analysis.confidence_level.alpha();
    let ci_pct = format_exact_float(res.analysis.confidence_level.percent());
    let family_text = match eff_spec.family {
        CurveContrastFamily::AllPairs => "all curve pairs".to_owned(),
        CurveContrastFamily::VsControl { control_dataset_index } => format!("each curve versus control dataset {}", control_dataset_index + 1),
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

    // Spec-based fallback only when ResultSheet is Dirty / Imported or contrasts were skipped.
    let requested_ci = if eff_spec.prefer_profile_ci {
        "reparameterized profile-likelihood CIs (with joint-covariance Wald fallback)"
    } else {
        "joint-covariance Wald CIs"
    };
    let msg = format!("Configured direct curve parameter contrasts across {family_text} using {requested_ci} and {mult_text}.");
    Some(vec![plain(msg)])
}

fn runtime_model_comparison_override(res: &ResultSheet, manuscript: bool) -> Option<Vec<TextRun>> {
    if !res.is_computed_readable() {
        return None;
    }
    if res.tabs.iter().any(|t| t.id == "model_comparison_well_defined") {
        let msg = if manuscript {
            "Model comparison selected the well-defined fit directly via the well-defined fit pre-check without computing an Extra-SS F test, likelihood-ratio test, or AICc comparison because the competing fit was ambiguous, unstable, or flagged."
        } else {
            "Model comparison used the well-defined fit pre-check and selected the well-defined fit directly without computing Extra-SS F, LRT, or AICc because the competing candidate was Ambiguous, Unstable, or Flagged."
        };
        return Some(vec![plain(msg)]);
    }
    if res.checklist.iter().any(|c| c.assumption == "Model comparison nesting" && c.status == ChecklistStatus::Violated) {
        let msg = if manuscript {
            "Requested nested model comparison was marked not applicable because the candidate models are not nested (use AICc for non-nested models)."
        } else {
            "Requested nested model comparison was marked Not applicable (NotNested) because the candidate models are not nested; AICc is required for non-nested comparisons."
        };
        return Some(vec![plain(msg)]);
    }
    if let Some(skipped) = res.checklist.iter().find(|c| c.assumption == "Model comparison" && c.status == ChecklistStatus::Violated) {
        let detail = skipped.explanation.trim();
        let msg = if detail.is_empty() {
            String::from("Model comparison was skipped because a required candidate fit or comparison prerequisite was not satisfied.")
        } else if detail.ends_with('.') {
            detail.to_owned()
        } else {
            format!("{detail}.")
        };
        return Some(vec![plain(msg)]);
    }
    None
}

fn describe_model_comparison_question_runs(
    method: ModelComparisonMethod,
    question: &ModelComparisonQuestion,
    prefer_well_defined_fit: bool,
) -> Vec<TextRun> {
    let m_txt = model_comparison_method_label(method);
    let mut runs = match question {
        ModelComparisonQuestion::AlternativeEquation { alternative_equation_id } => {
            let legacy = match method {
                ModelComparisonMethod::ExtraSumOfSquaresF => {
                    ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: alternative_equation_id.clone() }
                }
                ModelComparisonMethod::Aicc => ModelComparisonSpec::Aicc { alternative_equation_id: alternative_equation_id.clone() },
                ModelComparisonMethod::LikelihoodRatioTest => {
                    ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: alternative_equation_id.clone() }
                }
            };
            describe_model_comparison_runs(&legacy)
        }
        ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params } => {
            if method == ModelComparisonMethod::Aicc {
                vec![
                    plain(format!(
                        "Model comparison evaluated sharing {} globally across datasets versus fitting them separately per dataset via ",
                        shared_params.join(", ")
                    )),
                    math_pm("AICc", "\\mathrm{AIC}_c"),
                    plain(", Akaike weights, and evidence ratio."),
                ]
            } else {
                vec![plain(format!(
                    "Model comparison tested whether {} are invariant (shared globally) across datasets versus separate per dataset using {m_txt}.",
                    shared_params.join(", ")
                ))]
            }
        }
        ModelComparisonQuestion::SingleGlobalCurveVsSeparate => {
            if method == ModelComparisonMethod::Aicc {
                vec![
                    plain("Model comparison evaluated one global curve for all datasets versus separate per-dataset curves via "),
                    math_pm("AICc", "\\mathrm{AIC}_c"),
                    plain(", Akaike weights, and evidence ratio."),
                ]
            } else {
                vec![plain(format!(
                    "Model comparison tested whether one global curve fits all datasets versus separate per-dataset curves using {m_txt}."
                ))]
            }
        }
        ModelComparisonQuestion::ParameterEqualsTheoretical { param, theoretical_value } => {
            if method == ModelComparisonMethod::Aicc {
                vec![
                    plain("Model comparison evaluated fixing "),
                    code(param),
                    plain(format!(" at theoretical value {} versus an unconstrained estimate via ", format_exact_float(*theoretical_value))),
                    math_pm("AICc", "\\mathrm{AIC}_c"),
                    plain(", Akaike weights, and evidence ratio."),
                ]
            } else {
                vec![
                    plain("Model comparison tested whether "),
                    code(param),
                    plain(format!(
                        " equals theoretical value {} versus an unconstrained estimate using {m_txt}.",
                        format_exact_float(*theoretical_value)
                    )),
                ]
            }
        }
    };
    if prefer_well_defined_fit {
        runs.push(plain(
            " Well-defined fit pre-check enabled (automatically prefers a clean fit over an Ambiguous, Unstable, or Flagged candidate).",
        ));
    }
    runs
}

fn describe_model_comparison_runs(cmp: &ModelComparisonSpec) -> Vec<TextRun> {
    let (prefix, alt_id, suffix): (&str, &str, Vec<TextRun>) = match cmp {
        ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id } => (
            "Nested model selection compared the primary model against ",
            alternative_equation_id,
            vec![plain(") using the extra-sum-of-squares F-test.")],
        ),
        ModelComparisonSpec::Aicc { alternative_equation_id } => (
            "Model selection compared the primary model against ",
            alternative_equation_id,
            vec![plain(") via "), math_pm("AICc", "\\mathrm{AIC}_c"), plain(", Akaike weights, and evidence ratio.")],
        ),
        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id } => (
            "Nested model selection compared the primary model against ",
            alternative_equation_id,
            vec![plain(") using the likelihood-ratio test (D = 2 * delta ln L).")],
        ),
    };
    let mut runs = vec![plain(prefix), code(alt_equation_name(alt_id)), plain(" ("), code(alt_id)];
    runs.extend(suffix);
    runs
}

fn resolve_equation_description(s: &NonlinearFitSpec) -> (String, Vec<String>, String, String) {
    if let Some(dsl) = &s.custom_dsl {
        let compiled_params = resolve_model_from_spec(s).ok().map(|m| m.param_names().to_vec());
        let builtin = get_builtin_model(&s.equation_id);
        let model_name = builtin.as_ref().map_or_else(|| format!("Custom equation ({})", s.equation_id), |m| m.name().to_owned());
        let params = compiled_params.unwrap_or_else(|| builtin.as_ref().map_or_else(Vec::new, |m| m.param_names().to_vec()));
        return (model_name, params, dsl.clone(), format!("\\mbox{{{}}}", escape_latex_inline_text(dsl)));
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
