//! Parameter rule partitioning, hook-source formatting, identifiability/flag summaries, and
//! manuscript model-comparison helpers for nonlinear regression reports.

use curvebook_doc::{
    DataSheet, HookSource, IdentifiabilityMode, ModelComparisonMethod, ModelComparisonQuestion, NonlinearFitSpec, ParameterRule, ParameterScope,
    ProjectDocument, RelationalConstraintOp, ResultSheet,
};

use super::super::{TextRun, code, dataset_or_curve_label, format_exact_float, math_pm, plain};
use super::{alt_equation_name, model_comparison_method_label};

pub(in crate::describe_regression) struct PartitionedParameterRules<'a> {
    pub(in crate::describe_regression) applied: Vec<(&'a str, &'a ParameterRule)>,
    pub(in crate::describe_regression) ignored_unknown: usize,
    pub(in crate::describe_regression) ignored_duplicate: usize,
}

pub(in crate::describe_regression) fn partition_parameter_rules<'a>(
    rules: &'a [ParameterRule],
    known_params: &'a [String],
) -> PartitionedParameterRules<'a> {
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

pub(crate) fn format_hook_source_with_doc(doc: Option<&ProjectDocument>, hook: &HookSource) -> String {
    match hook {
        HookSource::InfoConstant { info_sheet_id: Some(sheet_id), constant_name } => match doc {
            Some(d) => format!("info constant '{constant_name}' from '{}'", d.info_sheet(sheet_id).map_or("linked info sheet", |s| s.title.as_str())),
            None => format!("info constant '{constant_name}' on sheet '{}'", sheet_id.as_str()),
        },
        HookSource::InfoConstant { info_sheet_id: None, constant_name } => {
            format!("info constant '{constant_name}' {} paired info sheet", if doc.is_some() { "from" } else { "on" })
        }
        HookSource::ResultScalar { result_sheet_id, parameter_key, data_set_index } => {
            let res_opt = doc.and_then(|d| d.result_sheet(result_sheet_id));
            let src = res_opt.map_or_else(|| if doc.is_some() { "upstream analysis" } else { result_sheet_id.as_str() }, ResultSheet::title);
            match data_set_index {
                Some(idx) => {
                    let lbl = res_opt.map_or_else(
                        || format!("dataset {}", idx + 1),
                        |r| {
                            let sds = r.analysis.source_sheet_id.as_ref().and_then(|sid| doc.and_then(|d| d.resolve_source_data_sheet(sid)));
                            dataset_or_curve_label(r, sds, *idx)
                        },
                    );
                    format!("fitted scalar '{parameter_key}' ({lbl}) from '{src}'")
                }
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

pub(in crate::describe_regression) type NamedRule<'a> = (&'a str, &'a ParameterRule);

pub(in crate::describe_regression) fn is_fixed_parameter_scope(scope: &ParameterScope) -> bool {
    matches!(
        scope,
        ParameterScope::Constant(_) | ParameterScope::HookedConstant(_) | ParameterScope::PerDatasetConstant(_) | ParameterScope::ColumnTitleConstant
    )
}

fn has_estimation_bounds(rule: &ParameterRule) -> bool {
    (rule.lower_bound.is_some() || rule.upper_bound.is_some())
        && matches!(rule.scope, ParameterScope::Local | ParameterScope::SharedGlobal | ParameterScope::PerDatasetConstant(_))
}

pub(in crate::describe_regression) fn split_fixed_and_bounded_rules<'a>(applied: &[NamedRule<'a>]) -> (Vec<NamedRule<'a>>, Vec<NamedRule<'a>>) {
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

pub(in crate::describe_regression) fn fixed_or_shared_heading(rules: &[NamedRule<'_>]) -> &'static str {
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

pub(in crate::describe_regression) fn push_rule_sentence(
    dst: &mut Vec<TextRun>,
    heading: &str,
    rules: &[NamedRule<'_>],
    mut render: impl FnMut(&str, &ParameterRule) -> Vec<TextRun>,
) {
    dst.push(plain(format!("{heading}: ")));
    for (idx, &(cname, rule)) in rules.iter().enumerate() {
        if idx > 0 {
            dst.push(plain("; "));
        }
        dst.extend(render(cname, rule));
    }
    dst.push(plain("."));
}

fn format_hook_source_for_mode(doc: Option<&ProjectDocument>, manuscript: bool, hook: &HookSource) -> String {
    if manuscript {
        return format_hook_source_with_doc(doc, hook);
    }
    match hook {
        HookSource::ResultScalar { result_sheet_id, parameter_key, data_set_index } => {
            let res_opt = doc.and_then(|d| d.result_sheet(result_sheet_id));
            let src = res_opt.map_or(result_sheet_id.as_str(), ResultSheet::title);
            match data_set_index {
                Some(idx) => {
                    let lbl = res_opt.map_or_else(
                        || format!("dataset {}", idx + 1),
                        |r| {
                            let sds = r.analysis.source_sheet_id.as_ref().and_then(|sid| doc.and_then(|d| d.resolve_source_data_sheet(sid)));
                            dataset_or_curve_label(r, sds, *idx)
                        },
                    );
                    format!("fitted scalar '{parameter_key}' ({lbl}) from '{src}'")
                }
                None => format!("fitted scalar '{parameter_key}' from '{src}'"),
            }
        }
        _ => format_hook_source_with_doc(None, hook),
    }
}

pub(in crate::describe_regression) fn per_dataset_constant_label(res: &ResultSheet, source_ds: Option<&DataSheet>, ds: usize) -> String {
    dataset_or_curve_label(res, source_ds, ds)
}

pub(in crate::describe_regression) fn describe_fixed_or_shared_rule_runs(
    doc: Option<&ProjectDocument>,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
    manuscript: bool,
    canonical_name: &str,
    rule: &ParameterRule,
) -> Vec<TextRun> {
    let per_ds_str = |pairs: &[(usize, f64)]| {
        pairs
            .iter()
            .map(|(ds, v)| format!("{} = {}", per_dataset_constant_label(res, source_ds, *ds), format_exact_float(*v)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let scope_desc = match (&rule.scope, manuscript) {
        (ParameterScope::Local, true) => String::from("fitted independently per dataset"),
        (ParameterScope::Local, false) => String::from("fitted independently per dataset (local)"),
        (ParameterScope::SharedGlobal, _) => String::from("shared globally across all datasets"),
        (ParameterScope::Constant(v), true) => format!("fixed at {}", format_exact_float(*v)),
        (ParameterScope::Constant(v), false) => format!("fixed constant {}", format_exact_float(*v)),
        (ParameterScope::HookedConstant(hook), true) => format!("fixed to {}", format_hook_source_for_mode(doc, true, hook)),
        (ParameterScope::HookedConstant(hook), false) => format!("fixed to hooked constant ({})", format_hook_source_for_mode(doc, false, hook)),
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

pub(in crate::describe_regression) fn describe_bounded_rule_runs(manuscript: bool, canonical_name: &str, rule: &ParameterRule) -> Vec<TextRun> {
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

pub(in crate::describe_regression) fn describe_model_comparison_question_manuscript(
    method: ModelComparisonMethod,
    question: &ModelComparisonQuestion,
) -> Vec<TextRun> {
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

pub(in crate::describe_regression) fn format_relational_constraints_sentence(constraints: &[curvebook_doc::RelationalConstraint]) -> Option<String> {
    if constraints.is_empty() {
        return None;
    }
    let rel_parts: Vec<String> = constraints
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
    Some(format!("Relational parameter ordering constraints enforced: {}.", rel_parts.join(", ")))
}

pub(in crate::describe_regression) fn append_nonlinear_identifiability_and_flags(
    res: &ResultSheet,
    s: &NonlinearFitSpec,
    extras: &mut Vec<Vec<TextRun>>,
) {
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
    if let Some(rel_sentence) = format_relational_constraints_sentence(&s.relational_constraints) {
        extras.push(vec![plain(rel_sentence)]);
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
    if !s.plot_function_only && matches!(s.equation_id.as_str(), "one_site_fit_ki" | "two_sites_fit_ki") {
        let has_derived_ki = res.tabs.iter().find(|t| t.id == "nonlinear_derived").is_some_and(|t| {
            t.row_labels.iter().any(|lbl| lbl == "Ki" || lbl.starts_with("Ki ") || lbl.starts_with("KiHi") || lbl.starts_with("KiLo"))
        });
        let has_params_tab = res.tabs.iter().any(|t| t.id == "nonlinear_parameters");
        let is_robust = s.method == curvebook_doc::FitMethod::RobustCauchy;
        if has_params_tab && !has_derived_ki {
            extras.push(vec![plain(
                "Optimization was performed on the log10 Ki scale, but natural-scale Ki was omitted from the derived-values table (for example because |LogKi| exceeded 300 or the fit did not converge) (Cheng & Prusoff 1973; Christopoulos 1998).",
            )]);
        } else if is_robust {
            extras.push(vec![plain(
                "Optimization was performed on the log10 Ki scale; natural-scale Ki (= 10^LogKi) was obtained by back-transformation. Confidence intervals were not reported because robust (Cauchy) regression does not provide least-squares covariance (Cheng & Prusoff 1973; Christopoulos 1998).",
            )]);
        } else if s.profile_likelihood_ci {
            extras.push(vec![plain(
                "Optimization was performed on the log10 Ki scale; natural-scale Ki (= 10^LogKi) and its asymmetric confidence interval endpoints were obtained by monotonic back-transformation, preserving open profile-likelihood limits (Cheng & Prusoff 1973; Christopoulos 1998).",
            )]);
        } else if res.is_computed_readable() || has_derived_ki {
            extras.push(vec![plain(
                "Optimization was performed on the log10 Ki scale; natural-scale Ki (= 10^LogKi) and its asymmetric confidence interval endpoints were obtained by monotonic back-transformation of asymptotic confidence limits (Cheng & Prusoff 1973; Christopoulos 1998).",
            )]);
        }
    }
}
