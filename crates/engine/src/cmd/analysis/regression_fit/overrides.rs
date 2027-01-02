//! Transform/fit shorthand resolution, custom patch overrides, and parameter-rule / select-role parsers.

use curvebook_doc::{
    ALL_ANALYSIS_DESCRIPTORS, AnalysisKind, AnalysisSpec, AreaUnderCurveSpec, AsymmetricCiTransformPolicy, AucBaseline, BaselineOperation,
    CurveCalculusOp, CurveCalculusSpec, CurveParameterContrastSpec, DataSheet, DerivedColumnFormula, ErrorCode, ErrorPropagationMode,
    ExtractColumnRef, ExtractRoleBindings, FitMethod, FractionOfTotalSpec, HookSource, LinearRegressionSpec, MathTransformPreset,
    ModelComparisonMethod, ModelComparisonQuestion, MultipleVariablesTable, NonlinearFitSpec, NormalizeAnchor, ParameterRule, ParameterScope,
    RowStatisticsSpec, SimulationNoise, SplineLowessMethod, SplineLowessSpec, TableArchetype, TableKind, TransformAnalysisSpec, VariableColumn,
};
use curvebook_fit::{get_builtin_model, list_builtin_equations, suggested_default_dose_response_equation};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::super::super::helpers::{bad_input, parse_serde_enum};
use super::super::super::params::{deserialize_strict, json_finite_f64, parse_nullable_finite_f64};
use super::super::{
    AxisRangeFilter, apply_enum_field, apply_opt_enum_field, norm_alnum_lower, opt_bool_checked, opt_f64_checked, opt_str_checked,
    parse_usize_json_value,
};
use crate::services::UserEquationEntry;
use crate::{EngineError, ExternalPathPolicy};

use super::resolve_user_equation_library_for_read;

fn is_key_allowed_for_transform(tr: &TransformAnalysisSpec, key: &str) -> bool {
    match tr {
        TransformAnalysisSpec::Math { .. } => matches!(
            key,
            "x_transform"
                | "y_transform"
                | "error_propagation"
                | "pharmacology_preset"
                | "interchange_xy"
                | "zero_x_substitute"
                | "asymmetric_ci_policy"
        ),
        TransformAnalysisSpec::Normalize { .. } => {
            matches!(key, "zero_anchor" | "hundred_anchor" | "output_percent" | "as_fraction" | "per_data_set")
        }
        TransformAnalysisSpec::RemoveBaseline { .. } => {
            matches!(key, "baseline_columns" | "operation" | "baseline_kind" | "retain_unselected_columns")
        }
        TransformAnalysisSpec::Transpose { .. } => key == "swap_row_and_column_titles",
        TransformAnalysisSpec::PruneRows { .. } => matches!(key, "every_k_rows" | "average_window"),
        TransformAnalysisSpec::SelectAndTransform { .. } => matches!(
            key,
            "filter_formula"
                | "target_archetype"
                | "derived_columns"
                | "complete_rows_only"
                | "subject_column"
                | "row_title_column"
                | "contingency_count_column"
                | "include_variable_name_prefixes"
                | "roles"
        ),
        TransformAnalysisSpec::Simulate { .. } => {
            matches!(key, "seed" | "row_count" | "replicates" | "x_min" | "x_max" | "equation_id" | "parameters" | "noise" | "simulation_mode")
        }
        TransformAnalysisSpec::RandomSample { .. } => {
            matches!(key, "seed" | "sample_size" | "stratify_column" | "proportional_allocation")
        }
    }
}

pub(in crate::cmd::analysis) fn is_key_allowed_for_regression_fit(kind: &AnalysisKind, key: &str, desc_accepts: &dyn Fn(&str) -> bool) -> bool {
    match kind {
        AnalysisKind::Transform(tr) => is_key_allowed_for_transform(tr, key),
        AnalysisKind::LinearRegression(_) => desc_accepts(key) || key == "deming",
        AnalysisKind::NonlinearRegression(nl) => {
            (!matches!(key, "fdr_q_percent" | "alternative_equation_id") && desc_accepts(key))
                || (matches!(nl.method, FitMethod::RoutOutlierElimination { .. }) && matches!(key, "q_percent" | "fdr_q_percent"))
                || (nl.comparison_question.is_some() && key == "alternative_equation_id")
        }
        _ => desc_accepts(key),
    }
}

fn active_finite_x_values(ds: &DataSheet) -> Vec<f64> {
    match &ds.archetype {
        TableArchetype::Xy(xy) => (0..xy.row_count()).filter_map(|r| xy.x_summary_at(r).ok().flatten()).filter(|x| x.is_finite()).collect(),
        TableArchetype::MultipleVariables(mv) => mv
            .variables
            .iter()
            .find(|v| !matches!(v.role, curvebook_doc::VariableRole::Label | curvebook_doc::VariableRole::Categorical))
            .map(|v| v.cells.iter().filter_map(|c| c.active_number()).filter(|x| x.is_finite()).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn default_dose_response_equation_for_sheet(source_ds: Option<&DataSheet>) -> &'static str {
    match source_ds {
        Some(ds) => {
            let xs = active_finite_x_values(ds);
            if xs.is_empty() { "log_agonist_vs_response_4pl" } else { suggested_default_dose_response_equation(&xs) }
        }
        None => "log_agonist_vs_response_4pl",
    }
}

/// Math transform for a request that names only the shorthand. Y becomes log10(Y) only when the
/// request asks for nothing else: a request that transforms X, applies a pharmacology preset, or
/// swaps the axes leaves Y alone.
pub(in crate::cmd::analysis) fn default_transform_math(params: &Value) -> AnalysisKind {
    let asks_for = |key: &str| params.get(key).is_some_and(|v| !v.is_null() && v != &Value::Bool(false));
    let other_change = ["x_transform", "pharmacology_preset", "interchange_xy"].into_iter().any(asks_for);
    AnalysisKind::Transform(TransformAnalysisSpec::Math {
        x_transform: None,
        y_transform: (!other_change).then_some(MathTransformPreset::Log10),
        error_propagation: ErrorPropagationMode::ReplicateEndpoints,
        pharmacology_preset: None,
        interchange_xy: false,
        zero_x_substitute: None,
        asymmetric_ci_policy: AsymmetricCiTransformPolicy::default(),
    })
}

pub(in crate::cmd::analysis) fn resolve_transform_shorthand(name: &str, params: &Value) -> Option<AnalysisKind> {
    let tr = match name {
        "math" | "transform.math" | "math_transform" => return Some(default_transform_math(params)),
        "normalize" | "transform.normalize" => TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::ColumnMin,
            hundred_anchor: NormalizeAnchor::ColumnMax,
            output_percent: true,
            per_data_set: true,
        },
        "remove_baseline" | "baseline" | "transform.remove_baseline" => TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Difference,
            baseline_kind: None,
            retain_unselected_columns: false,
        },
        "transpose" | "transform.transpose" => TransformAnalysisSpec::Transpose { swap_row_and_column_titles: true },
        "prune_rows" | "prune" | "transform.prune_rows" => TransformAnalysisSpec::PruneRows { every_k_rows: 2, average_window: false },
        "select_and_transform" | "select" | "transform.select_and_transform" => TransformAnalysisSpec::SelectAndTransform {
            filter_formula: None,
            target_archetype: TableKind::Xy,
            derived_columns: Vec::new(),
            complete_rows_only: false,
            subject_column: None,
            row_title_column: None,
            contingency_count_column: None,
            include_variable_name_prefixes: false,
            roles: None,
        },
        "simulate" | "simulate_xy" | "transform.simulate" => TransformAnalysisSpec::Simulate {
            seed: 42,
            row_count: 13,
            replicates: 3,
            x_min: -9.0,
            x_max: -3.0,
            equation_id: String::from("log_agonist_vs_response_4pl"),
            parameters: Vec::new(),
            noise: SimulationNoise::None,
            simulation_mode: None,
        },
        "random_sample" | "sample" | "transform.random_sample" => {
            TransformAnalysisSpec::RandomSample { seed: 42, sample_size: 10, stratify_column: None, proportional_allocation: true }
        }
        "fit_spline_lowess" | "spline_lowess" | "spline" | "cubic_spline" | "natural_cubic_spline" | "fit.spline_lowess" => {
            return Some(AnalysisKind::FitSplineLowess(SplineLowessSpec {
                method: SplineLowessMethod::NaturalCubicSpline,
                ..SplineLowessSpec::default()
            }));
        }
        "akima" | "akima_subspline" => {
            return Some(AnalysisKind::FitSplineLowess(SplineLowessSpec {
                method: SplineLowessMethod::AkimaSubspline,
                ..SplineLowessSpec::default()
            }));
        }
        "smoothing_spline" => {
            return Some(AnalysisKind::FitSplineLowess(SplineLowessSpec {
                method: SplineLowessMethod::SmoothingSpline,
                ..SplineLowessSpec::default()
            }));
        }
        "lowess" => {
            return Some(AnalysisKind::FitSplineLowess(SplineLowessSpec { method: SplineLowessMethod::Lowess, ..SplineLowessSpec::default() }));
        }
        "point_to_point" => {
            return Some(AnalysisKind::FitSplineLowess(SplineLowessSpec { method: SplineLowessMethod::PointToPoint, ..SplineLowessSpec::default() }));
        }
        "auc" | "area_under_curve" | "transform.auc" => {
            return Some(AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec::default()));
        }
        "row_statistics" | "row_stats" | "transform.row_statistics" => {
            return Some(AnalysisKind::RowStatistics(RowStatisticsSpec::default()));
        }
        "fraction_of_total" | "transform.fraction_of_total" => {
            return Some(AnalysisKind::FractionOfTotal(FractionOfTotalSpec::default()));
        }
        "smooth" => {
            return Some(AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: CurveCalculusOp::SmoothSavitzkyGolay { window: 5, order: 2 } }));
        }
        "curve_calculus" | "smooth_differentiate_integrate" | "differentiate" | "transform.curve_calculus" => {
            return Some(AnalysisKind::CurveCalculus(CurveCalculusSpec::default()));
        }
        _ => return None,
    };
    Some(AnalysisKind::Transform(tr))
}

pub(in crate::cmd::analysis) fn resolve_fit_shorthand(
    name: &str,
    params: &Value,
    source_ds: Option<&DataSheet>,
    path_policy: &ExternalPathPolicy,
) -> Result<AnalysisKind, EngineError> {
    if matches!(name, "linear" | "simple_linear" | "linear_regression" | "deming" | "deming_regression") {
        let deming_model_ii = matches!(name, "deming" | "deming_regression")
            || opt_bool_checked(params, "deming")?.unwrap_or(false)
            || opt_bool_checked(params, "deming_model_ii")?.unwrap_or(false);
        return Ok(AnalysisKind::LinearRegression(LinearRegressionSpec { deming_model_ii, ..LinearRegressionSpec::default() }));
    }

    let explicit_eq = opt_str_checked(params, "equation_id")?;
    let explicit_dsl = opt_str_checked(params, "custom_dsl")?;
    let lookup_user_eq = |eq_id: &str| -> Result<Option<UserEquationEntry>, EngineError> {
        let lib = match resolve_user_equation_library_for_read(path_policy, None) {
            Ok(lib) => lib,
            Err(err) if err.code == ErrorCode::PathEscape => return Ok(None),
            Err(err) => return Err(err),
        };
        lib.get(eq_id)
    };
    let eq_id = match name {
        "four_parameter_logistic" | "4pl" | "4pl_agonist" => "log_agonist_vs_response_4pl",
        "4pl_inhibitor" | "four_parameter_logistic_inhibitor" | "ic50" => "log_inhibitor_vs_response_4pl",
        "agonist_4pl" => "agonist_vs_response_4pl",
        "inhibitor_4pl" => "inhibitor_vs_response_4pl",
        "3pl" | "three_parameter_logistic" => "log_agonist_vs_response_3pl",
        "3pl_inhibitor" => "log_inhibitor_vs_response_3pl",
        "one_site_binding" | "saturation_binding" => "one_site_specific_binding",
        "nonlinear" | "nonlinear_regression" => {
            explicit_eq.unwrap_or_else(|| if explicit_dsl.is_some() { "custom_dsl" } else { default_dose_response_equation_for_sheet(source_ds) })
        }
        other => {
            if get_builtin_model(other).is_some() {
                other
            } else if let Some(dsl) = explicit_dsl {
                let mut fit = NonlinearFitSpec::new(explicit_eq.unwrap_or(other));
                fit.custom_dsl = Some(dsl.to_owned());
                return Ok(AnalysisKind::NonlinearRegression(Box::new(fit)));
            } else if let Some(user_eq) = lookup_user_eq(other)? {
                let mut fit = NonlinearFitSpec::new(user_eq.id);
                fit.custom_dsl = Some(user_eq.dsl_source);
                return Ok(AnalysisKind::NonlinearRegression(Box::new(fit)));
            } else {
                let suggestions = suggest_analysis_kinds(other);
                let mut remediation = String::from(
                    "Supply a supported analysis kind (`unpaired_t`, `welch_t`, `mann_whitney`, `one_way_anova`, `kruskal_wallis`, `two_way_anova`, `descriptive`, `rout`, `linear`, `log_inhibitor_vs_response_4pl`, `log_agonist_vs_response_4pl`, ...) or pass `custom_dsl`.",
                );
                if !suggestions.is_empty() {
                    remediation = format!("Did you mean: {}? {remediation}", suggestions.join(", "));
                }
                return Err(bad_input(format!("unknown analysis kind or equation `{other}`"))
                    .with_remediation(remediation)
                    .with_details(json!({ "pointer": "/kind", "kind": other, "suggestions": suggestions })));
            }
        }
    };
    let chosen_eq = explicit_eq.unwrap_or(eq_id);
    let mut fit = NonlinearFitSpec::new(chosen_eq);
    if let Some(dsl) = explicit_dsl {
        fit.custom_dsl = Some(dsl.to_owned());
    } else if get_builtin_model(chosen_eq).is_none()
        && let Some(user_eq) = lookup_user_eq(chosen_eq)?
    {
        fit.equation_id = user_eq.id;
        fit.custom_dsl = Some(user_eq.dsl_source);
    }
    Ok(AnalysisKind::NonlinearRegression(Box::new(fit)))
}

fn suggest_analysis_kinds(raw: &str) -> Vec<String> {
    let eqs = list_builtin_equations();
    let all_candidates = ALL_ANALYSIS_DESCRIPTORS.iter().flat_map(|d| d.shorthands.iter().copied()).chain(eqs.iter().map(|eq| eq.id.as_str()));
    crate::cmd::fuzzy_suggest(raw, '_', all_candidates, 3)
}

pub(in crate::cmd::analysis) fn apply_regression_fit_overrides(kind: &mut AnalysisKind, norm: &Value) -> Result<(), EngineError> {
    match kind {
        AnalysisKind::LinearRegression(spec) => {
            apply_enum_field(norm, "replicate_fit_mode", &mut spec.replicate_fit_mode, "`replicate_fit_mode`")?;
            if let Some(v) = norm.get("x_range_filter") {
                spec.x_range_filter = parse_opt_range_filter(v, "x_range_filter")?;
            }
        }
        AnalysisKind::FitSplineLowess(spec) => {
            apply_enum_field(norm, "method", &mut spec.method, "spline/LOWESS `method`")?;
            apply_enum_field(norm, "lowess_preset", &mut spec.lowess_preset, "LOWESS `lowess_preset`")?;
        }
        AnalysisKind::AreaUnderCurve(spec) => {
            if let Some(b_val) = norm.get("baseline")
                && !b_val.is_null()
            {
                spec.baseline = parse_auc_baseline_value(b_val)?;
            }
            let has_mode = norm.get("replicate_mode").is_some_and(|v| !v.is_null());
            if has_mode {
                let mut parsed_mode = curvebook_doc::AucReplicateMode::default();
                apply_enum_field(norm, "replicate_mode", &mut parsed_mode, "`replicate_mode`")?;
                spec.set_replicate_mode(parsed_mode);
            } else if norm.get("replicate_mode").is_some_and(Value::is_null) {
                spec.set_replicate_mode(curvebook_doc::AucReplicateMode::default());
            }
        }
        AnalysisKind::CurveCalculus(spec) => {
            if let Some(op_val) = norm.get("operation")
                && !op_val.is_null()
            {
                spec.operation = parse_curve_calculus_op(op_val)?;
            }
        }
        AnalysisKind::Transform(spec) => apply_transform_custom_overrides(spec, norm)?,
        AnalysisKind::NonlinearRegression(spec) => apply_nonlinear_custom_overrides(spec, norm)?,
        _ => {}
    }
    Ok(())
}

fn parse_curve_calculus_op(val: &Value) -> Result<CurveCalculusOp, EngineError> {
    if val.is_object() {
        return deserialize_strict(val, "/operation");
    }
    if let Some(raw) = val.as_str() {
        match norm_alnum_lower(raw).as_str() {
            "firstderivative" | "derivative" | "first" | "dydx" => return Ok(CurveCalculusOp::FirstDerivative),
            "secondderivative" | "second" | "d2ydx2" => return Ok(CurveCalculusOp::SecondDerivative),
            "cumulativeintegral" | "integral" => return Ok(CurveCalculusOp::CumulativeIntegral { baseline: 0.0 }),
            _ => {}
        }
    }
    parse_serde_enum(val, "CurveCalculus `operation`")
}

fn apply_transform_custom_overrides(spec: &mut TransformAnalysisSpec, norm: &Value) -> Result<(), EngineError> {
    match spec {
        TransformAnalysisSpec::Math { x_transform, y_transform, error_propagation, pharmacology_preset, asymmetric_ci_policy, .. } => {
            apply_opt_enum_field(norm, "x_transform", x_transform, "`x_transform`")?;
            apply_opt_enum_field(norm, "y_transform", y_transform, "`y_transform`")?;
            apply_enum_field(norm, "error_propagation", error_propagation, "`error_propagation`")?;
            apply_opt_enum_field(norm, "pharmacology_preset", pharmacology_preset, "`pharmacology_preset`")?;
            apply_enum_field(norm, "asymmetric_ci_policy", asymmetric_ci_policy, "`asymmetric_ci_policy`")?;
        }
        TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, output_percent, .. } => {
            apply_enum_field(norm, "zero_anchor", zero_anchor, "`zero_anchor`")?;
            apply_enum_field(norm, "hundred_anchor", hundred_anchor, "`hundred_anchor`")?;
            if let Some(as_frac) = opt_bool_checked(norm, "as_fraction")? {
                *output_percent = !as_frac;
            }
        }
        TransformAnalysisSpec::RemoveBaseline { operation, baseline_kind, .. } => {
            apply_enum_field(norm, "operation", operation, "`operation`")?;
            if let Some(bk) = norm.get("baseline_kind") {
                *baseline_kind = if bk.is_null() {
                    None
                } else if bk.is_object() {
                    Some(deserialize_strict(bk, "/baseline_kind")?)
                } else {
                    Some(parse_serde_enum(bk, "`baseline_kind`")?)
                };
            }
        }
        TransformAnalysisSpec::PruneRows { .. } | TransformAnalysisSpec::RandomSample { .. } | TransformAnalysisSpec::Transpose { .. } => {}
        TransformAnalysisSpec::SelectAndTransform { target_archetype, derived_columns, roles, .. } => {
            if let Some(tv) = norm.get("target_archetype").filter(|v| !v.is_null()) {
                *target_archetype = parse_target_table_kind(tv)?;
            }
            if let Some(dv) = norm.get("derived_columns") {
                *derived_columns = parse_derived_columns_value(dv)?;
            }
            if let Some(rv) = norm.get("roles") {
                *roles = parse_extract_roles_value(rv)?;
            }
        }
        TransformAnalysisSpec::Simulate { parameters, .. } => {
            if let Some(p_val) = norm.get("parameters")
                && !p_val.is_null()
            {
                *parameters = parse_simulate_parameters_override(p_val)?;
            }
        }
    }
    Ok(())
}

fn apply_nonlinear_custom_overrides(spec: &mut NonlinearFitSpec, norm: &Value) -> Result<(), EngineError> {
    apply_enum_field(norm, "weighting", &mut spec.weighting, "`weighting`")?;
    apply_enum_field(norm, "weighting_source", &mut spec.weighting_source, "`weighting_source`")?;
    apply_enum_field(norm, "outlier_handling", &mut spec.outlier_handling, "`outlier_handling`")?;
    apply_enum_field(norm, "replicate_fit_mode", &mut spec.replicate_fit_mode, "`replicate_fit_mode`")?;
    apply_enum_field(norm, "convergence_strictness", &mut spec.convergence_strictness, "`convergence_strictness`")?;
    if let Some(m_val) = norm.get("method")
        && !m_val.is_null()
    {
        spec.method = parse_fit_method_value(m_val)?;
    }
    let q_override = match (opt_f64_checked(norm, "q_percent")?, opt_f64_checked(norm, "fdr_q_percent")?) {
        (Some(q), Some(fdr_q)) if (q - fdr_q).abs() > 1e-12 => {
            return Err(bad_input("conflicting `q_percent` and `fdr_q_percent` values supplied"));
        }
        (Some(q), _) | (None, Some(q)) => Some(q),
        (None, None) => None,
    };
    if let Some(q) = q_override
        && let FitMethod::RoutOutlierElimination { ref mut fdr_q_percent } = spec.method
    {
        *fdr_q_percent = q;
    }
    if let Some(rules_val) = norm.get("parameter_rules") {
        spec.parameter_rules = parse_parameter_rules(rules_val)?;
    }
    if let Some(comp_val) = norm.get("comparison") {
        if let Some((method, question)) = parse_model_comparison(comp_val, norm)? {
            spec.comparison_method = Some(method);
            spec.comparison_question = Some(question);
        } else {
            spec.comparison_method = None;
            spec.comparison_question = None;
        }
    }
    if let Some(xr_val) = norm.get("x_range_filter") {
        spec.x_range_filter = parse_opt_range_filter(xr_val, "x_range_filter")?;
    }
    if let Some(yr_val) = norm.get("y_range_filter") {
        spec.y_range_filter = parse_opt_range_filter(yr_val, "y_range_filter")?;
    }
    apply_opt_enum_field(norm, "identifiability_mode", &mut spec.identifiability_mode, "`identifiability_mode`")?;
    apply_opt_enum_field(norm, "comparison_method", &mut spec.comparison_method, "`comparison_method`")?;
    if let Some(q_val) = norm.get("comparison_question") {
        spec.comparison_question = if q_val.is_null() { None } else { Some(deserialize_strict(q_val, "/comparison_question")?) };
    }
    if let Some(f_val) = norm.get("fit_flag_rules") {
        spec.fit_flag_rules = if f_val.is_null() { None } else { Some(deserialize_strict(f_val, "/fit_flag_rules")?) };
    }
    if let Some(pc_val) = norm.get("parameter_contrasts") {
        spec.parameter_contrasts = if pc_val.is_null() {
            None
        } else if let Some(b) = pc_val.as_bool() {
            b.then(CurveParameterContrastSpec::default)
        } else {
            Some(deserialize_strict(pc_val, "/parameter_contrasts")?)
        };
    }
    Ok(())
}

fn parse_auc_baseline_value(val: &Value) -> Result<AucBaseline, EngineError> {
    if let Some(num) = val.as_f64() {
        if !num.is_finite() {
            return Err(bad_input("AUC `baseline` value must be finite"));
        }
        return Ok(AucBaseline::Fixed { value: num });
    }
    if let Some(raw) = val.as_str() {
        return match norm_alnum_lower(raw).as_str() {
            "firstpoint" => Ok(AucBaseline::FirstPoint),
            _ => Err(bad_input(format!("unknown AUC `baseline` string `{raw}` (expected a finite number, `first_point`, or `{{mode, value?}}`)"))),
        };
    }
    if let Some(obj) = val.as_object() {
        if obj.contains_key("mode") {
            let parsed: AucBaseline = deserialize_strict(val, "/baseline")?;
            if let AucBaseline::Fixed { value } = parsed
                && !value.is_finite()
            {
                return Err(bad_input("AUC `baseline` value must be finite"));
            }
            return Ok(parsed);
        }
        if obj.len() == 1
            && let Some(fixed_val) = obj.get("Fixed")
        {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct LegacyFixedBaseline {
                value: f64,
            }
            let fixed: LegacyFixedBaseline = deserialize_strict(fixed_val, "/baseline/Fixed")?;
            if !fixed.value.is_finite() {
                return Err(bad_input("AUC `baseline` value must be finite"));
            }
            return Ok(AucBaseline::Fixed { value: fixed.value });
        }
        if obj.len() == 1
            && let Some(fp_val) = obj.get("FirstPoint")
            && (fp_val.is_null() || fp_val.as_object().is_some_and(Map::is_empty))
        {
            return Ok(AucBaseline::FirstPoint);
        }
    }
    Err(bad_input(
        "invalid AUC `baseline`: expected a finite number, `\"first_point\"`, `{\"mode\": \"fixed\", \"value\": <f64>}`, or `{\"mode\": \"first_point\"}`",
    ))
}

fn parse_derived_column_assignment(raw: &str) -> Result<DerivedColumnFormula, EngineError> {
    let Some((lhs, rhs)) = raw.split_once('=') else {
        return Err(bad_input(format!("derived column string `{raw}` must have `Title = formula` format")));
    };
    let title = lhs.trim();
    let formula = rhs.trim();
    if title.is_empty() || formula.is_empty() {
        return Err(bad_input(format!("derived column `{raw}` must specify non-empty title and formula")));
    }
    Ok(DerivedColumnFormula::new(title, formula))
}

fn parse_derived_column_object(map: &Map<String, Value>) -> Result<DerivedColumnFormula, EngineError> {
    for key in map.keys() {
        if !matches!(key.as_str(), "title" | "formula") {
            return Err(bad_input(format!("unknown field `{key}` in `derived_columns` entry")));
        }
    }
    let title = map
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad_input("derived column entry requires non-empty string `title`"))?;
    let formula = map
        .get("formula")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad_input("derived column entry requires non-empty string `formula`"))?;
    Ok(DerivedColumnFormula::new(title, formula))
}

fn parse_derived_columns_value(val: &Value) -> Result<Vec<DerivedColumnFormula>, EngineError> {
    match val {
        Value::Null => Ok(Vec::new()),
        Value::String(s) => {
            if s.trim().is_empty() {
                Ok(Vec::new())
            } else {
                Ok(vec![parse_derived_column_assignment(s)?])
            }
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::String(s) => out.push(parse_derived_column_assignment(s)?),
                    Value::Object(map) => out.push(parse_derived_column_object(map)?),
                    _ => {
                        return Err(bad_input("`derived_columns` array entries must be `Title = formula` strings or `{title, formula}` objects"));
                    }
                }
            }
            Ok(out)
        }
        Value::Object(map) => {
            if map.contains_key("title") && map.contains_key("formula") {
                return Ok(vec![parse_derived_column_object(map)?]);
            }
            let mut out = Vec::with_capacity(map.len());
            for (k, v) in map {
                let title = k.trim();
                let formula = v
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| bad_input("derived column map values must be non-empty formula strings"))?;
                if title.is_empty() {
                    return Err(bad_input("derived column title cannot be empty"));
                }
                out.push(DerivedColumnFormula::new(title, formula));
            }
            Ok(out)
        }
        _ => Err(bad_input("`derived_columns` must be an array, object, string, or null")),
    }
}

fn parse_target_table_kind(val: &Value) -> Result<TableKind, EngineError> {
    if let Ok(parsed) = serde_json::from_value::<TableKind>(val.clone()) {
        return Ok(parsed);
    }
    let raw = val.as_str().ok_or_else(|| bad_input("`target_archetype` must be a valid TableKind"))?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "xy" => Ok(TableKind::Xy),
        "column" => Ok(TableKind::Column),
        "grouped" => Ok(TableKind::Grouped),
        "contingency" => Ok(TableKind::Contingency),
        "survival" => Ok(TableKind::Survival),
        "parts_of_whole" | "partsofwhole" => Ok(TableKind::PartsOfWhole),
        "multiple_variables" | "multiplevariables" | "mv" => Ok(TableKind::MultipleVariables),
        "nested" => Ok(TableKind::Nested),
        other => Err(bad_input(format!("invalid `target_archetype`: `{other}`"))),
    }
}

fn parse_extract_column_ref(val: &Value, field: &str) -> Result<Option<ExtractColumnRef>, EngineError> {
    if val.is_null() {
        return Ok(None);
    }
    if let Some(s) = val.as_str() {
        let col_ref = ExtractColumnRef::Name(s.to_owned());
        col_ref.validate()?;
        return Ok(Some(col_ref));
    }
    if val.is_number() {
        let idx = parse_usize_json_value(val, &format!("roles.{field}"))?;
        return Ok(Some(ExtractColumnRef::Index(idx)));
    }
    Err(bad_input(format!("`roles.{field}` must be a non-negative integer column index, variable title string, or null")))
}

fn parse_extract_roles_value(val: &Value) -> Result<Option<ExtractRoleBindings>, EngineError> {
    if val.is_null() {
        return Ok(None);
    }
    let Value::Object(map) = val else {
        return Err(bad_input("`roles` must be an object or null"));
    };
    for key in map.keys() {
        if !matches!(key.as_str(), "x" | "response" | "group" | "row_factor" | "column_factor" | "replicate" | "subject") {
            return Err(bad_input(format!("unknown field `{key}` in `roles`")));
        }
    }
    let mut bindings = ExtractRoleBindings::default();
    if let Some(v) = map.get("x") {
        bindings.x = parse_extract_column_ref(v, "x")?;
    }
    if let Some(v) = map.get("response") {
        bindings.response = parse_extract_column_ref(v, "response")?;
    }
    if let Some(v) = map.get("group") {
        bindings.group = parse_extract_column_ref(v, "group")?;
    }
    if let Some(v) = map.get("row_factor") {
        bindings.row_factor = parse_extract_column_ref(v, "row_factor")?;
    }
    if let Some(v) = map.get("column_factor") {
        bindings.column_factor = parse_extract_column_ref(v, "column_factor")?;
    }
    if let Some(v) = map.get("replicate") {
        bindings.replicate = parse_extract_column_ref(v, "replicate")?;
    }
    if let Some(v) = map.get("subject") {
        bindings.subject = parse_extract_column_ref(v, "subject")?;
    }
    bindings.validate()?;
    if bindings.is_empty() {
        return Err(bad_input("`roles` must specify at least one variable role binding (or pass `null` to clear `roles`)"));
    }
    Ok(Some(bindings))
}

fn build_select_probe_mv(mv: &MultipleVariablesTable, derived_columns: &[DerivedColumnFormula]) -> Result<MultipleVariablesTable, EngineError> {
    let mut probe_vars = Vec::with_capacity(mv.variables.len().saturating_add(derived_columns.len()));
    for var in &mv.variables {
        let mut col = VariableColumn::new(var.title.clone(), 0)?;
        col.role = var.role;
        probe_vars.push(col);
    }
    for dc in derived_columns {
        let title = dc.title.trim();
        if !title.is_empty() && !probe_vars.iter().any(|v| v.title.trim().eq_ignore_ascii_case(title)) {
            probe_vars.push(VariableColumn::new(title.to_owned(), 0)?);
        }
    }
    Ok(MultipleVariablesTable { row_titles: Vec::new(), row_titles_expanded: false, variables: probe_vars })
}

fn resolve_probe_column_ref(mv: &MultipleVariablesTable, role_name: &str, col_ref: &ExtractColumnRef) -> Result<usize, EngineError> {
    match col_ref {
        ExtractColumnRef::Index(idx) => {
            if *idx >= mv.variables.len() {
                return Err(bad_input(format!("role `{role_name}` column index {idx} exceeds variable count {}", mv.variables.len())));
            }
            Ok(*idx)
        }
        ExtractColumnRef::Name(raw_name) => {
            let needle = raw_name.trim();
            if needle.is_empty() {
                return Err(bad_input(format!("role `{role_name}` variable name must not be empty")));
            }
            let exact: Vec<usize> = mv.variables.iter().enumerate().filter(|(_, v)| v.title.trim() == needle).map(|(i, _)| i).collect();
            if let [only] = exact.as_slice() {
                return Ok(*only);
            }
            if exact.len() > 1 {
                return Err(bad_input(format!("ambiguous variable name `{needle}` for role `{role_name}` (matches {} columns)", exact.len())));
            }
            let ci: Vec<usize> =
                mv.variables.iter().enumerate().filter(|(_, v)| v.title.trim().eq_ignore_ascii_case(needle)).map(|(i, _)| i).collect();
            if let [only] = ci.as_slice() {
                return Ok(*only);
            }
            if ci.len() > 1 {
                return Err(bad_input(format!("ambiguous variable name `{needle}` for role `{role_name}` (matches {} columns)", ci.len())));
            }
            Err(bad_input(format!("variable `{needle}` bound to role `{role_name}` was not found")))
        }
    }
}

pub(in crate::cmd::analysis) fn validate_and_canonicalize_select_roles(source_ds: &DataSheet, spec: &mut AnalysisSpec) -> Result<(), EngineError> {
    let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
        target_archetype,
        derived_columns,
        subject_column,
        row_title_column,
        roles,
        ..
    }) = &mut spec.kind
    else {
        return Ok(());
    };
    let Some(bindings) = roles.as_mut() else {
        return Ok(());
    };
    bindings.validate()?;
    if bindings.is_empty() {
        return Err(bad_input("`roles` must specify at least one variable role binding (or pass `null` to clear `roles`)"));
    }
    let TableArchetype::MultipleVariables(mv) = &source_ds.archetype else {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("explicit `roles` bindings require a MultipleVariables source sheet, not `{}`", source_ds.kind().label()),
        )
        .with_remediation("Select a MultipleVariables source sheet or clear `roles` (`roles: null`)."));
    };
    if bindings.subject.is_some() && subject_column.is_some() {
        return Err(bad_input("cannot specify both `roles.subject` and legacy `subject_column`"));
    }
    let probe_mv = build_select_probe_mv(mv, derived_columns)?;
    for (role_name, col_ref) in bindings.iter_refs_mut() {
        let resolved_idx = resolve_probe_column_ref(&probe_mv, role_name, col_ref)?;
        if let Some(var) = probe_mv.variables.get(resolved_idx) {
            let trimmed = var.title.trim();
            if !trimmed.is_empty() && probe_mv.variables.iter().filter(|v| v.title.trim().eq_ignore_ascii_case(trimmed)).count() == 1 {
                *col_ref = ExtractColumnRef::Name(trimmed.to_owned());
            }
        }
    }
    let _ = curvebook_transform::resolve_mv_pivot_plan(&probe_mv, *target_archetype, bindings, *row_title_column)?;
    Ok(())
}

fn parse_fit_method_value(val: &Value) -> Result<FitMethod, EngineError> {
    if val.is_object() {
        return deserialize_strict(val, "");
    }
    if val.as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case("rout")) {
        return Ok(FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 });
    }
    parse_serde_enum(val, "fit `method`")
}

fn parse_simulate_parameters_override(val: &Value) -> Result<Vec<(String, f64)>, EngineError> {
    if let Some(obj) = val.as_object() {
        let mut vec = Vec::with_capacity(obj.len());
        for (k, v) in obj {
            let num = json_finite_f64(v).ok_or_else(|| bad_input(format!("parameter `{k}` must be numeric")))?;
            vec.push((k.clone(), num));
        }
        return Ok(vec);
    }
    if val.is_array() {
        let pairs: Vec<(String, f64)> = serde_json::from_value(val.clone())
            .map_err(|_| bad_input("`parameters` must be an object of numeric parameter overrides or an array of `[name, value]` pairs"))?;
        for (idx, (name, num)) in pairs.iter().enumerate() {
            if name.trim().is_empty() {
                return Err(bad_input(format!("`parameters[{idx}]` name must be non-empty")));
            }
            if !num.is_finite() {
                return Err(bad_input(format!("parameter `{name}` must be finite")));
            }
        }
        return Ok(pairs);
    }
    Err(bad_input("`parameters` must be an object of numeric parameter overrides or an array of `[name, value]` pairs"))
}

fn parse_opt_range_filter(val: &Value, key: &str) -> Result<Option<AxisRangeFilter>, EngineError> {
    if val.is_null() {
        return Ok(None);
    }
    if let Some(arr) = val.as_array() {
        let [min_raw, max_raw] = arr.as_slice() else {
            return Err(bad_input(format!("`{key}` array must have [min, max] entries")));
        };
        let min_v = parse_nullable_finite_f64(min_raw, key)?;
        let max_v = parse_nullable_finite_f64(max_raw, key)?;
        return Ok(Some((min_v, max_v)));
    }
    if let Some(obj) = val.as_object() {
        for k in obj.keys() {
            if !matches!(k.as_str(), "min" | "max") {
                return Err(bad_input(format!("unknown field `{k}` in `{key}`")));
            }
        }
        let min_v = val.get("min").map(|v| parse_nullable_finite_f64(v, key)).transpose()?.flatten();
        let max_v = val.get("max").map(|v| parse_nullable_finite_f64(v, key)).transpose()?.flatten();
        return Ok(Some((min_v, max_v)));
    }
    Err(bad_input(format!("`{key}` must be null, [min, max], or {{ min?, max? }}")))
}

fn parse_model_comparison(val: &Value, params: &Value) -> Result<Option<(ModelComparisonMethod, ModelComparisonQuestion)>, EngineError> {
    if val.is_null() {
        return Ok(None);
    }
    if let Some(obj) = val.as_object()
        && !obj.contains_key("method")
        && obj.len() == 1
        && let Some((tag, inner)) = obj.iter().next()
    {
        let method = match tag.as_str() {
            "ExtraSumOfSquaresF" => ModelComparisonMethod::ExtraSumOfSquaresF,
            "Aicc" => ModelComparisonMethod::Aicc,
            "LikelihoodRatioTest" => ModelComparisonMethod::LikelihoodRatioTest,
            other => return Err(bad_input(format!("unknown model comparison method `{other}`"))),
        };
        let alt_id = opt_str_checked(inner, "alternative_equation_id")?
            .ok_or_else(|| bad_input("`comparison` object missing `alternative_equation_id`"))?
            .to_owned();
        return Ok(Some((method, ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: alt_id })));
    }
    let (method_raw, alt_id) = if let Some(s) = val.as_str() {
        let alt = opt_str_checked(params, "alternative_equation_id")?
            .ok_or_else(|| bad_input("`comparison` shorthand string requires `alternative_equation_id`"))?;
        (s, alt.to_owned())
    } else if let Some(obj) = val.as_object() {
        for k in obj.keys() {
            if !matches!(k.as_str(), "method" | "alternative_equation_id") {
                return Err(bad_input(format!("unknown field `{k}` in `comparison`")));
            }
        }
        let m = opt_str_checked(val, "method")?.ok_or_else(|| bad_input("`comparison` object missing `method`"))?;
        let alt = match opt_str_checked(val, "alternative_equation_id")? {
            Some(s) => Some(s),
            None => opt_str_checked(params, "alternative_equation_id")?,
        }
        .ok_or_else(|| bad_input("`comparison` object missing `alternative_equation_id`"))?;
        (m, alt.to_owned())
    } else {
        return Err(bad_input("`comparison` must be null, string, or comparison object"));
    };

    let method = match method_raw.trim().to_ascii_lowercase().as_str() {
        "extra_sum_of_squares_f" | "f_test" | "f" => ModelComparisonMethod::ExtraSumOfSquaresF,
        "aicc" | "aic" => ModelComparisonMethod::Aicc,
        "likelihood_ratio_test" | "lrt" | "likelihood_ratio" => ModelComparisonMethod::LikelihoodRatioTest,
        other => return Err(bad_input(format!("unknown model comparison method `{other}`"))),
    };
    Ok(Some((method, ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: alt_id })))
}

pub(in crate::cmd::analysis) fn parse_parameter_rules(val: &Value) -> Result<Vec<ParameterRule>, EngineError> {
    let arr = val.as_array().ok_or_else(|| bad_input("`parameter_rules` must be an array"))?;
    let mut rules = Vec::with_capacity(arr.len());
    for item in arr {
        rules.push(parse_parameter_rule(item)?);
    }
    Ok(rules)
}

fn is_shorthand_parameter_rule_obj(map: &Map<String, Value>) -> bool {
    map.contains_key("value")
        || map.contains_key("values")
        || map.contains_key("hook")
        || map.get("scope").and_then(Value::as_str).is_some_and(|s| {
            matches!(
                s.trim().to_ascii_lowercase().as_str(),
                "local"
                    | "shared"
                    | "shared_global"
                    | "column_title_constant"
                    | "column_title"
                    | "constant"
                    | "per_dataset_constant"
                    | "per_dataset"
                    | "hooked_constant"
                    | "hooked"
            )
        })
}

fn parse_parameter_rule(item: &Value) -> Result<ParameterRule, EngineError> {
    let Value::Object(map) = item else {
        return Err(bad_input("each `parameter_rules` item must be an object"));
    };
    for k in map.keys() {
        if !matches!(k.as_str(), "name" | "scope" | "initial_override" | "lower_bound" | "upper_bound" | "value" | "values" | "hook") {
            return Err(bad_input(format!("unknown field `{k}` in `parameter_rules` entry")));
        }
    }
    if !is_shorthand_parameter_rule_obj(map) {
        return deserialize_strict(item, "/parameter_rules");
    }
    let name = opt_str_checked(item, "name")?.ok_or_else(|| bad_input("parameter rule missing string `name`"))?.to_owned();
    let scope = parse_parameter_scope(item)?;
    let initial_override = item.get("initial_override").map(|v| parse_nullable_finite_f64(v, "initial_override")).transpose()?.flatten();
    let lower_bound = item.get("lower_bound").map(|v| parse_nullable_finite_f64(v, "lower_bound")).transpose()?.flatten();
    let upper_bound = item.get("upper_bound").map(|v| parse_nullable_finite_f64(v, "upper_bound")).transpose()?.flatten();
    Ok(ParameterRule { name, scope, initial_override, lower_bound, upper_bound })
}

fn parse_parameter_scope(item: &Value) -> Result<ParameterScope, EngineError> {
    let has_value = item.get("value").is_some();
    let has_values = item.get("values").is_some();
    let has_hook = item.get("hook").is_some();
    let reject_extraneous_value_fields = |scope_label: &str| -> Result<(), EngineError> {
        if has_value || has_values || has_hook {
            return Err(bad_input(format!("parameter rule with `scope: {scope_label}` cannot specify `value`, `values`, or `hook`")));
        }
        Ok(())
    };
    let parse_constant_val = || -> Result<ParameterScope, EngineError> {
        let val = item
            .get("value")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
            .ok_or_else(|| bad_input("`constant` scope requires finite numeric `value`"))?;
        Ok(ParameterScope::Constant(val))
    };
    let parse_per_dataset_val = || -> Result<ParameterScope, EngineError> {
        let src = item.get("values").ok_or_else(|| bad_input("`per_dataset_constant` scope requires `values`"))?;
        Ok(ParameterScope::PerDatasetConstant(parse_per_dataset_constants(src)?))
    };
    let parse_hook_val = || -> Result<ParameterScope, EngineError> {
        let hook_val = item.get("hook").ok_or_else(|| bad_input("`hooked_constant` scope requires `hook`"))?;
        let hook: HookSource = deserialize_strict(hook_val, "/parameter_rules/hook")?;
        Ok(ParameterScope::HookedConstant(hook))
    };

    let Some(scope_val) = item.get("scope") else {
        return match (has_value, has_values, has_hook) {
            (false, false, false) => Ok(ParameterScope::Local),
            (true, false, false) => parse_constant_val(),
            (false, true, false) => parse_per_dataset_val(),
            (false, false, true) => parse_hook_val(),
            _ => Err(bad_input("parameter rule must specify at most one of `value`, `values`, or `hook`")),
        };
    };
    if scope_val.is_object() {
        reject_extraneous_value_fields("object")?;
        return deserialize_strict(scope_val, "/parameter_rules/scope");
    }
    if let Ok(parsed) = serde_json::from_value::<ParameterScope>(scope_val.clone()) {
        reject_extraneous_value_fields(&format!("{parsed:?}"))?;
        return Ok(parsed);
    }
    let Some(raw) = scope_val.as_str() else {
        return Err(bad_input("invalid parameter rule `scope`"));
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "local" => {
            reject_extraneous_value_fields("local")?;
            Ok(ParameterScope::Local)
        }
        "shared" | "shared_global" => {
            reject_extraneous_value_fields("shared")?;
            Ok(ParameterScope::SharedGlobal)
        }
        "column_title_constant" | "column_title" => {
            reject_extraneous_value_fields("column_title")?;
            Ok(ParameterScope::ColumnTitleConstant)
        }
        "constant" => {
            if has_values || has_hook {
                return Err(bad_input("`constant` scope cannot be combined with `values` or `hook`"));
            }
            parse_constant_val()
        }
        "per_dataset_constant" | "per_dataset" => {
            if has_value || has_hook {
                return Err(bad_input("`per_dataset_constant` scope cannot be combined with `value` or `hook`"));
            }
            parse_per_dataset_val()
        }
        "hooked_constant" | "hooked" => {
            if has_value || has_values {
                return Err(bad_input("`hooked_constant` scope cannot be combined with `value` or `values`"));
            }
            parse_hook_val()
        }
        other => Err(bad_input(format!("unknown parameter scope `{other}`"))),
    }
}

fn parse_per_dataset_constants(val: &Value) -> Result<Vec<(usize, f64)>, EngineError> {
    let finite_val = |v: &Value| json_finite_f64(v).ok_or_else(|| bad_input("per-dataset constant value must be finite number"));
    if let Some(pairs) = val.as_array() {
        let mut out = Vec::with_capacity(pairs.len());
        for (idx, entry) in pairs.iter().enumerate() {
            if let Some(pair) = entry.as_array() {
                let [ds_raw, num_raw] = pair.as_slice() else {
                    return Err(bad_input("per-dataset constant pair must have [dataset_index, value]"));
                };
                out.push((parse_usize_json_value(ds_raw, "dataset_index")?, finite_val(num_raw)?));
            } else {
                out.push((idx, finite_val(entry)?));
            }
        }
        return Ok(out);
    }
    if let Some(obj) = val.as_object() {
        let mut out = Vec::with_capacity(obj.len());
        for (k, v) in obj {
            let ds = k.parse::<usize>().map_err(|_| bad_input(format!("invalid dataset index `{k}`")))?;
            out.push((ds, finite_val(v)?));
        }
        return Ok(out);
    }
    Err(bad_input("`per_dataset_constant` values must be array or map"))
}
