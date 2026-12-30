//! Methods text for a curve drawn from given values without fitting (`plot_function_only`).

use curvebook_doc::{DataSheet, NonlinearFitSpec, ParameterRule, ParameterScope, ProjectDocument, ResultSheet};

use super::super::{ReportBlock, TextRun, bold, bullet_kv, code, format_exact_float, math_pm, plain};
use super::rules::per_dataset_constant_label;
use super::{
    describe_fixed_or_shared_rule_runs, display_equation_id, is_fixed_parameter_scope, opt_bound_str, partition_parameter_rules,
    resolve_equation_description,
};

const NOT_FITTED: &str = "without fitting to data (no parameters were estimated and no confidence intervals were computed)";

/// Describe the drawn curve and the value of every parameter. `doc` is given for manuscript text.
pub(super) fn describe_plot_function_only(
    doc: Option<&ProjectDocument>,
    manuscript: bool,
    s: &NonlinearFitSpec,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
) -> Vec<ReportBlock> {
    let (model_name, model_params, formula_plain, formula_latex) = resolve_equation_description(s);
    let applied = partition_parameter_rules(&s.parameter_rules, &model_params).applied;
    let names: Vec<&str> =
        if model_params.is_empty() { applied.iter().map(|&(name, _)| name).collect() } else { model_params.iter().map(String::as_str).collect() };
    let rule_for = |name: &str| applied.iter().find(|&&(cname, _)| cname == name).map(|&(_, rule)| rule);

    let any_automatic = names.is_empty() || names.iter().any(|name| uses_automatic_value(rule_for(name)));
    let source = if any_automatic {
        "from specified values and, where none was given, the model's automatic start values"
    } else {
        "directly from user-specified parameter values"
    };
    let params = if model_params.is_empty() { String::new() } else { format!("; parameters: {}", model_params.join(", ")) };
    let mut lead = if manuscript {
        vec![
            plain(format!("A theoretical curve for the {model_name} equation (")),
            math_pm(formula_plain, formula_latex),
            plain(format!("{params}) was plotted {source} {NOT_FITTED}.")),
        ]
    } else {
        bullet_kv(
            "Plotted curve (no fitting)",
            [
                plain(format!("{model_name} (")),
                code(display_equation_id(s)),
                plain("). Equation: "),
                math_pm(formula_plain, formula_latex),
                plain(format!("{params}. The curve was evaluated {source} {NOT_FITTED}.")),
            ],
        )
    };
    if let Some((x_lo, x_hi)) = s.x_range_filter {
        lead.push(plain(format!(" Evaluated across X in [{}, {}].", opt_bound_str(x_lo), opt_bound_str(x_hi))));
    }
    let mut blocks = vec![ReportBlock::Paragraph(lead)];
    if names.is_empty() {
        return blocks;
    }

    let values: Vec<Vec<TextRun>> = names.iter().map(|name| describe_drawn_value(doc, manuscript, name, rule_for(name), res, source_ds)).collect();
    if manuscript {
        let mut runs = vec![plain("Parameter values: ")];
        for (idx, value) in values.into_iter().enumerate() {
            if idx > 0 {
                runs.push(plain("; "));
            }
            runs.extend(value);
        }
        runs.push(plain("."));
        blocks.push(ReportBlock::Paragraph(runs));
    } else {
        blocks.push(ReportBlock::Paragraph(vec![bold("Parameter values:")]));
        blocks.push(ReportBlock::Bullets(values));
    }
    blocks
}

/// The value typed for a parameter that is not fixed: its start value, kept inside its bounds.
fn typed_start_value(rule: &ParameterRule) -> Option<f64> {
    if rule.lower_bound.is_some() && rule.lower_bound == rule.upper_bound {
        return rule.lower_bound;
    }
    let start = rule.initial_override?;
    let above = rule.lower_bound.map_or(start, |lo| start.max(lo));
    Some(rule.upper_bound.map_or(above, |hi| above.min(hi)))
}

fn uses_automatic_value(rule: Option<&ParameterRule>) -> bool {
    rule.is_none_or(|r| {
        (!is_fixed_parameter_scope(&r.scope) || matches!(r.scope, ParameterScope::PerDatasetConstant(_))) && typed_start_value(r).is_none()
    })
}

/// Values the result recorded for `name`: one number, or one per data set when they differ.
fn recorded_values(name: &str, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Option<String> {
    let recorded: Vec<(Option<usize>, f64)> = res
        .scalars
        .iter()
        .filter(|entry| res.is_computed_readable() && entry.key == name && entry.value.is_finite())
        .map(|entry| (entry.data_set_index, entry.value))
        .collect();
    let &(_, first) = recorded.first()?;
    if recorded.iter().all(|&(_, v)| v.to_bits() == first.to_bits()) {
        return Some(format_exact_float(first));
    }
    let labelled = recorded.iter().map(|&(ds, v)| match ds {
        Some(idx) => format!("{} = {}", per_dataset_constant_label(res, source_ds, idx), format_exact_float(v)),
        None => format_exact_float(v),
    });
    Some(labelled.collect::<Vec<_>>().join(", "))
}

fn describe_drawn_value(
    doc: Option<&ProjectDocument>,
    manuscript: bool,
    name: &str,
    rule: Option<&ParameterRule>,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
) -> Vec<TextRun> {
    let typed = rule.and_then(typed_start_value);
    let recorded = recorded_values(name, res, source_ds);
    let start = match (typed, &recorded) {
        // The recorded value also reflects constraints between parameters.
        (Some(_), Some(values)) => format!("set to {values}"),
        (Some(value), None) => format!("set to {}", format_exact_float(value)),
        (None, Some(values)) => format!("automatic start value ({values})"),
        (None, None) => String::from("automatic start value"),
    };
    match rule {
        Some(rule) if matches!(rule.scope, ParameterScope::PerDatasetConstant(_)) => {
            let mut runs =
                describe_fixed_or_shared_rule_runs(doc, res, source_ds, manuscript, name, &ParameterRule { initial_override: None, ..rule.clone() });
            let rest = typed.map_or_else(|| String::from("automatic start value"), |v| format!("set to {}", format_exact_float(v)));
            runs.push(plain(format!(", any other dataset {rest}")));
            runs
        }
        Some(rule) if is_fixed_parameter_scope(&rule.scope) => describe_fixed_or_shared_rule_runs(doc, res, source_ds, manuscript, name, rule),
        _ if manuscript => vec![plain(format!("{name} {start}"))],
        _ => vec![code(name), plain(format!(": {start}"))],
    }
}
