//! Nonlinear/linear curve fitting, spline/LOWESS, AUC, curve calculus, transforms, and user equations.

use std::collections::HashSet;

use curvebook_doc::{
    ALL_ANALYSIS_DESCRIPTORS, AnalysisKind, AnalysisSpec, AreaUnderCurveSpec, AsymmetricCiTransformPolicy, AucBaseline, BaselineOperation,
    ChecklistStatus, CurveCalculusOp, CurveCalculusSpec, CurveParameterContrastSpec, DataSheet, DerivedColumnFormula, ErrorCode,
    ErrorPropagationMode, ExtractColumnRef, ExtractRoleBindings, FitMethod, FractionOfTotalSpec, HookSource, LinearRegressionSpec,
    MathTransformPreset, ModelComparisonSpec, MultipleVariablesTable, NonlinearFitSpec, NormalizeAnchor, ParameterRule, ParameterScope,
    ProjectDocument, ResultSheet, ResultStatus, RowStatisticsSpec, SheetId, SimulationNoise, SplineLowessMethod, SplineLowessSpec, TableArchetype,
    TableKind, TransformAnalysisSpec, VariableColumn, VariableRole,
};
use curvebook_fit::{get_builtin_model, list_builtin_equations, resolve_model_from_spec, suggested_default_dose_response_equation};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::super::Ctx;
use super::super::helpers::{bad_input, parse_serde_enum};
use super::super::params::{deserialize_strict, json_finite_f64, parse_nullable_finite_f64};
use super::descriptive::{AnalysisBaseSchema, AnalysisStatsExtrasSchema};
use super::{
    AxisRangeFilter, analysis_kind_schema, apply_enum_field, apply_opt_enum_field, create_linked_graph_for_result, is_mv_numeric_var,
    norm_alnum_lower, opt_bool_checked, opt_f64_checked, opt_str_checked, parse_usize_json_value, set_payload_str,
};
use crate::services::{SaveUserEquationRequest, UserEquationEntry, UserEquationLibrary, clone_builtin_equation_template};
use crate::{CommandOutcome, EngineError, ExternalPathPolicy};

#[allow(dead_code)]
#[derive(JsonSchema)]
pub(crate) struct AnalysisFitExtrasSchema {
    /// Built-in equation ID (e.g. `log_inhibitor_vs_response_4pl`, `log_agonist_vs_response_4pl`, `log_agonist_vs_response_3pl`, `michaelis_menten`, `one_phase_decay`, `two_phase_decay`, `exponential_growth`, `one_site_specific_binding`, `gaussian`, `bell_shaped_dose_response`) or custom label with `custom_dsl`.
    #[schemars(length(min = 1))]
    equation_id: Option<String>,
    /// Fitting/outlier method: `least_squares` (default), `robust` (Cauchy), `rout` (ROUT FDR 1% outlier elimination + OLS refit), or `{"rout_outlier_elimination": {"fdr_q_percent": 1.0}}`.
    method: Option<Value>,
    /// Regression weighting scheme (`none`, `1/y`, `1/y2`, `1/x`, `1/x2`).
    weighting: Option<String>,
    /// Custom mathematical equation DSL string.
    custom_dsl: Option<String>,
    /// Parameter constraints and shared-global rules.
    parameter_rules: Option<Vec<Map<String, Value>>>,
    /// Nested/non-nested model comparison specification.
    comparison: Option<Value>,
    /// Inclusive [min, max] X bounds for linear and nonlinear fits.
    x_range_filter: Option<Value>,
    /// Override the fitted curve's starting X.
    plot_x_min: Option<f64>,
    /// Override the fitted curve's ending X.
    plot_x_max: Option<f64>,
    /// Number of line segments in a linear fit overlay.
    #[schemars(range(min = 1, max = 10_000))]
    plot_segments: Option<usize>,
    /// Optional fixed-point constraint [x0, y0] forcing Y - y0 = slope * (X - x0).
    fixed_point: Option<Value>,
    /// Report standard-addition unknown concentration (-X-intercept) and negated Fieller CI.
    standard_addition: Option<bool>,
    /// Extend fitted regression line plot range to include the X-intercept.
    extend_line_to_x_intercept: Option<bool>,
    /// Model II Deming error model (`EqualError`, `StandardDeviations`, or `VarianceRatio`).
    deming_error: Option<Value>,
    /// Optional [min, max] Y inclusion filter.
    y_range_filter: Option<Value>,
    /// Assess nonlinear parameter identifiability.
    identify_unstable_parameters: Option<bool>,
    /// Three-way nonlinear identifiability mode (`IdentifyUnstableParameters`, `IdentifyAmbiguousFits`, or `ReportAll`).
    identifiability_mode: Option<Value>,
    /// Explicitly show or omit nonlinear parameter Std. Error column (default: omitted under profile-likelihood CIs).
    show_standard_errors: Option<bool>,
    /// Warn when nonlinear R squared is below this threshold.
    #[schemars(range(min = 0.0, max = 1.0))]
    flag_r_squared_below: Option<f64>,
    /// 4-question nonlinear model comparison hypothesis (`AlternativeEquation`, `ParameterInvarianceAcrossDatasets`, `SingleGlobalCurveVsSeparate`, or `ParameterEqualsTheoretical`).
    comparison_question: Option<Value>,
    /// Model comparison test (`ExtraSumOfSquaresF`, `Aicc`, or `LikelihoodRatioTest`) for `comparison_question`.
    comparison_method: Option<Value>,
    /// Select the clean candidate immediately without F/LRT/AICc when the competing fit is Ambiguous, Unstable, or Flagged.
    prefer_well_defined_fit: Option<bool>,
    /// Parameter or derived scalar name to tabulate into an analyzable parameter summary tab.
    #[schemars(length(min = 1))]
    summary_parameter: Option<String>,
    /// When true with `summary_parameter`, create a linked secondary bar or XY GraphSheet.
    create_summary_graph: Option<bool>,
    /// Displayed significant-digit precision (1..=15) on parameter and Embedded Result tables.
    #[schemars(range(min = 1, max = 15))]
    output_significant_digits: Option<u8>,
    /// Automated 6-rule fit-quality flag criteria (`min_r_squared`, `min_observations`, `max_dependency`, `min_normality_p`, `min_runs_or_lof_p`, `max_rout_outliers`, `exclude_flagged_from_summary`).
    fit_flag_rules: Option<Value>,
    /// Relational parameter inequality constraints (e.g. `KFast > KSlow`).
    relational_constraints: Option<Vec<Map<String, Value>>>,
    /// Theoretical probability distribution plot specification (`Normal`, `StudentT`, `FisherF`, `ChiSquare`, `Binomial`, `Poisson`).
    plot_distribution: Option<Value>,
    /// Emit extended goodness-of-fit metrics (Adjusted R^2, Weighted R^2, RMSE, Poisson GOF).
    emit_extra_gof: Option<bool>,
    /// Direct parameter contrasts and pairwise comparisons across jointly fitted curves (`family`, `adjustment`, `prefer_profile_ci`).
    parameter_contrasts: Option<Value>,
}

#[allow(dead_code)]
#[derive(JsonSchema)]
pub(crate) struct TransformRunSchema {
    #[serde(flatten)]
    base: AnalysisBaseSchema,
    /// Transform kind (`math`, `normalize`, `remove_baseline`, `transpose`, `prune_rows`, `select_and_transform`, `simulate`, `random_sample`, `row_statistics`, `fraction_of_total`, `curve_calculus`, `auc`, `fit_spline_lowess`) or typed object.
    #[serde(default)]
    #[schemars(schema_with = "analysis_kind_schema")]
    kind: Option<Value>,
    /// When true, create a reactive GraphSheet bound to the transform output.
    create_graph: Option<bool>,
    /// Optional explicit GraphSheet ID created when `create_graph` is true.
    #[schemars(length(min = 1))]
    graph_sheet_id: Option<String>,
    /// RowStatistics summary kind (e.g. `mean_sd`, `mean_ci`, `median_quartiles`, `geometric_mean_sd`).
    summary: Option<String>,
    /// Upper percentile in (50, 100) for `median_percentiles`.
    #[schemars(range(min = 50.0, max = 100.0))]
    upper_percentile: Option<f64>,
    /// FractionOfTotal denominator (`column_total`, `row_total`, `grand_total`, `all_three`).
    denominator: Option<String>,
    /// Output percentages (0..100) rather than unit fractions (0..1).
    output_percent: Option<bool>,
    /// Binomial proportion CI method (`none`, `wilson`, `clopper_pearson`).
    ci_method: Option<String>,
    /// Baseline operation or CurveCalculusOp (`first_derivative`, `second_derivative`, `CumulativeIntegral`, `SmoothSavitzkyGolay`, `SmoothMovingAverage`, `SmoothLowess`).
    operation: Option<Value>,
    /// Simulation target mode (`XyCurve`, `Contingency2x2`, or `Column`).
    simulation_mode: Option<Value>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[allow(dead_code)]
#[derive(JsonSchema)]
pub(crate) struct FitRunSchema {
    #[serde(flatten)]
    base: AnalysisBaseSchema,
    /// Regression kind or equation shorthand (e.g. `4pl` / `log_agonist_vs_response_4pl`, `4pl_inhibitor` / `log_inhibitor_vs_response_4pl`, `3pl`, `linear`, `deming`, `michaelis_menten`, `one_phase_decay`, `one_site_specific_binding`) or typed object.
    #[serde(default)]
    #[schemars(schema_with = "analysis_kind_schema")]
    kind: Option<Value>,
    #[serde(flatten)]
    stats: AnalysisStatsExtrasSchema,
    #[serde(flatten)]
    fit: AnalysisFitExtrasSchema,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserEquationListParams {
    /// Optional config directory override (defaults to CURVEBOOK_CONFIG_DIR).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserEquationIdParams {
    /// User equation identifier slug.
    #[schemars(length(min = 1))]
    pub id: String,
    /// Optional config directory override (defaults to CURVEBOOK_CONFIG_DIR).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserEquationSaveParams {
    /// Canonical user equation identifier slug (letters, digits, `_`, `-`).
    #[schemars(length(min = 1))]
    pub id: String,
    /// Human-readable equation display name.
    #[schemars(length(min = 1))]
    pub name: String,
    /// Optional equation category label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub category: Option<String>,
    /// Optional equation description or citation notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Custom equation DSL source (supports `[InitialValues]`, `[Constraints]`, `[Transforms]`).
    #[schemars(length(min = 1))]
    pub dsl_source: String,
    /// Optional source built-in equation ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub cloned_from_builtin: Option<String>,
    /// Replace an existing user equation with the same ID (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overwrite: Option<bool>,
    /// Optional config directory override (defaults to CURVEBOOK_CONFIG_DIR).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserEquationCloneBuiltinParams {
    /// Canonical built-in equation ID or alias to clone.
    #[schemars(length(min = 1))]
    pub builtin_id: String,
    /// Optional custom equation ID (defaults to `<builtin_id>_custom`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub new_id: Option<String>,
    /// Optional display name (defaults to `<Built-in Name> (Custom)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub new_name: Option<String>,
    /// Persist cloned equation into the user equation library immediately (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save: Option<bool>,
    /// Overwrite existing user equation with the same ID when `save` is true (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overwrite: Option<bool>,
    /// Optional config directory override (defaults to CURVEBOOK_CONFIG_DIR).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub dir: Option<String>,
}

pub(super) fn resolve_user_equation_library(policy: &ExternalPathPolicy, dir_override: Option<&str>) -> Result<UserEquationLibrary, EngineError> {
    let lib = if let Some(raw_dir) = dir_override {
        let resolved = policy.resolve_target_path(raw_dir, "user equation library directory")?;
        UserEquationLibrary::new(resolved).with_path_policy(policy.clone())
    } else {
        match policy {
            ExternalPathPolicy::RejectExternal => {
                return Err(EngineError::with_code(
                    ErrorCode::PathEscape,
                    "external filesystem access to the user equation library is disabled by session path policy",
                ));
            }
            ExternalPathPolicy::Workdir(guard) => UserEquationLibrary::new(guard.canonical_root().to_path_buf()).with_path_policy(policy.clone()),
            ExternalPathPolicy::Unconstrained => UserEquationLibrary::open_default()?,
        }
    };
    let _ = lib.validate_store_path()?;
    Ok(lib)
}

pub(crate) fn exec_fit_list_user_equations(ctx: &mut Ctx<'_>, params: UserEquationListParams) -> Result<CommandOutcome, EngineError> {
    let lib = resolve_user_equation_library(&ctx.session.path_policy, params.dir.as_deref())?;
    let equations = lib.list()?;
    Ok(CommandOutcome::read_only(
        "fit.listUserEquations",
        format!("listed {} user equation(s)", equations.len()),
        json!({
            "count": equations.len(),
            "store_path": lib.store_path().to_string_lossy(),
            "equations": equations,
        }),
    ))
}

pub(crate) fn exec_fit_get_user_equation(ctx: &mut Ctx<'_>, params: UserEquationIdParams) -> Result<CommandOutcome, EngineError> {
    let lib = resolve_user_equation_library(&ctx.session.path_policy, params.dir.as_deref())?;
    let entry = lib.get(&params.id)?.ok_or_else(|| {
        EngineError::with_code(ErrorCode::NotFound, format!("user equation `{}` not found", params.id))
            .with_remediation("List saved equations with `fit.listUserEquations` or save one with `fit.saveUserEquation`.")
    })?;
    Ok(CommandOutcome::read_only(
        "fit.getUserEquation",
        format!("loaded user equation `{}`", entry.id),
        json!({
            "equation": entry,
            "store_path": lib.store_path().to_string_lossy(),
        }),
    ))
}

pub(crate) fn exec_fit_save_user_equation(ctx: &mut Ctx<'_>, params: UserEquationSaveParams) -> Result<CommandOutcome, EngineError> {
    let lib = resolve_user_equation_library(&ctx.session.path_policy, params.dir.as_deref())?;
    let entry = lib.save(SaveUserEquationRequest {
        id: params.id,
        name: params.name,
        category: params.category,
        description: params.description,
        dsl_source: params.dsl_source,
        cloned_from_builtin: params.cloned_from_builtin,
        overwrite: params.overwrite.unwrap_or(false),
    })?;
    Ok(CommandOutcome::read_only(
        "fit.saveUserEquation",
        format!("saved user equation `{}`", entry.id),
        json!({
            "equation": entry,
            "store_path": lib.store_path().to_string_lossy(),
        }),
    ))
}

pub(crate) fn exec_fit_delete_user_equation(ctx: &mut Ctx<'_>, params: UserEquationIdParams) -> Result<CommandOutcome, EngineError> {
    let lib = resolve_user_equation_library(&ctx.session.path_policy, params.dir.as_deref())?;
    let deleted = lib.delete(&params.id)?;
    Ok(CommandOutcome::read_only(
        "fit.deleteUserEquation",
        if deleted { format!("deleted user equation `{}`", params.id) } else { format!("user equation `{}` was not present", params.id) },
        json!({
            "id": params.id,
            "deleted": deleted,
            "store_path": lib.store_path().to_string_lossy(),
        }),
    ))
}

pub(crate) fn exec_fit_clone_builtin_equation(ctx: &mut Ctx<'_>, params: UserEquationCloneBuiltinParams) -> Result<CommandOutcome, EngineError> {
    let should_save = params.save.unwrap_or(true);
    if should_save {
        let lib = resolve_user_equation_library(&ctx.session.path_policy, params.dir.as_deref())?;
        let entry =
            lib.clone_builtin_and_save(&params.builtin_id, params.new_id.as_deref(), params.new_name.as_deref(), params.overwrite.unwrap_or(false))?;
        Ok(CommandOutcome::read_only(
            "fit.cloneBuiltinEquation",
            format!("cloned built-in equation `{}` into user equation `{}`", params.builtin_id, entry.id),
            json!({
                "saved": true,
                "equation": entry,
                "store_path": lib.store_path().to_string_lossy(),
            }),
        ))
    } else {
        let entry = clone_builtin_equation_template(&params.builtin_id, params.new_id.as_deref(), params.new_name.as_deref())?;
        Ok(CommandOutcome::read_only(
            "fit.cloneBuiltinEquation",
            format!("generated editable DSL template for built-in equation `{}`", params.builtin_id),
            json!({
                "saved": false,
                "equation": entry,
            }),
        ))
    }
}

pub(super) fn has_param_summary_analyzable_data(res: &ResultSheet) -> bool {
    res.analyzable_data.as_ref().is_some_and(|ad| ad.id.as_str().ends_with("_param_summary"))
}

pub(super) fn create_summary_graph_for_result(
    doc: &mut ProjectDocument,
    result_id: &SheetId,
    eff_title: &str,
    summary_param: &str,
) -> Result<SheetId, EngineError> {
    create_linked_graph_for_result(doc, result_id, None, format!("{eff_title} — {summary_param} summary"), |_| {})
}

pub(super) fn maybe_create_summary_graph_for_update(
    doc: &mut ProjectDocument,
    result_id: &SheetId,
    eff_title: &str,
    summary_graph_param: Option<String>,
    prev_create_summary_graph: bool,
    payload: &mut Value,
) -> Result<(), EngineError> {
    let Some(summary_param) = summary_graph_param else {
        return Ok(());
    };
    let has_existing_summary_graph = doc.graph_sheets.iter().any(|g| g.spec.primary_source_sheet_id == *result_id);
    if !prev_create_summary_graph || !has_existing_summary_graph {
        let graph_id = create_summary_graph_for_result(doc, result_id, eff_title, &summary_param)?;
        set_payload_str(payload, "summary_graph_sheet_id", graph_id.as_str());
    }
    Ok(())
}

pub(super) fn reconcile_updated_nonlinear_equation_id(
    kind: &mut AnalysisKind,
    explicit_eq_id_patch: bool,
    explicit_custom_dsl_patch: bool,
    path_policy: &ExternalPathPolicy,
) {
    if !explicit_eq_id_patch || explicit_custom_dsl_patch {
        return;
    }
    let AnalysisKind::NonlinearRegression(nl) = kind else {
        return;
    };
    if get_builtin_model(&nl.equation_id).is_some() {
        nl.custom_dsl = None;
    } else if let Some(user_eq) = resolve_user_equation_library(path_policy, None).ok().and_then(|lib| lib.get(&nl.equation_id).ok()).flatten() {
        nl.equation_id = user_eq.id;
        nl.custom_dsl = Some(user_eq.dsl_source);
    } else {
        nl.custom_dsl = None;
    }
}

pub(super) struct NonlinearDiagnosticsSummary {
    pub(super) ambiguous: bool,
    pub(super) fit_status: &'static str,
    pub(super) identifiability_warnings: Vec<String>,
    pub(super) scale_warnings: Vec<String>,
    pub(super) failing_datasets: Vec<String>,
    pub(super) not_converged_datasets: Vec<String>,
    pub(super) converged_datasets_count: usize,
    pub(super) ambiguous_datasets_count: usize,
    pub(super) not_converged_datasets_count: usize,
    pub(super) failing_datasets_summary: Option<String>,
}

fn nonlinear_dataset_labels(res: &ResultSheet) -> Vec<(usize, String)> {
    let total = res.fitted_curves.len();
    let gof_headers = res.tabs.iter().find(|t| t.id == "nonlinear_gof").map(|t| t.column_headers.as_slice());
    if let Some(headers) = gof_headers
        && total > 1
        && headers.len() == total
    {
        return res.fitted_curves.iter().zip(headers.iter()).map(|(fc, h)| (fc.data_set_index, h.clone())).collect();
    }
    res.fitted_curves.iter().map(|fc| (fc.data_set_index, format!("DS{}", fc.data_set_index.saturating_add(1)))).collect()
}

pub(super) fn collect_nonlinear_diagnostics(res: &ResultSheet) -> NonlinearDiagnosticsSummary {
    let mut scale_warnings = Vec::new();
    let mut identifiability_warnings = Vec::new();
    let mut checklist_ambiguous = false;
    for item in &res.checklist {
        if !matches!(item.status, ChecklistStatus::Warn | ChecklistStatus::Violated) {
            continue;
        }
        let assumption_lc = item.assumption.to_ascii_lowercase();
        let formatted = format!("{}: {}", item.assumption, item.explanation);
        if assumption_lc.contains("scale") {
            scale_warnings.push(formatted);
        } else if assumption_lc.contains("identifiability")
            || assumption_lc.contains("multicollinearity")
            || assumption_lc.contains("ambiguous")
            || assumption_lc.contains("fit quality")
            || assumption_lc.contains("solver convergence")
        {
            if item.status == ChecklistStatus::Violated && assumption_lc.contains("ambiguous") {
                checklist_ambiguous = true;
            }
            identifiability_warnings.push(formatted);
        }
    }
    let labels = nonlinear_dataset_labels(res);
    let mut failing_datasets = Vec::new();
    let mut ambiguous_datasets = Vec::new();
    let mut not_converged_datasets = Vec::new();
    let mut converged_datasets_count = 0_usize;
    let mut ambiguous_datasets_count = 0_usize;
    let mut not_converged_datasets_count = 0_usize;
    for (fc, (_, lbl)) in res.fitted_curves.iter().zip(labels.iter()) {
        if !fc.converged {
            not_converged_datasets_count += 1;
            not_converged_datasets.push(lbl.clone());
            failing_datasets.push(lbl.clone());
        } else if fc.ambiguous {
            ambiguous_datasets_count += 1;
            ambiguous_datasets.push(lbl.clone());
            failing_datasets.push(lbl.clone());
        } else {
            converged_datasets_count += 1;
        }
    }
    let total = res.fitted_curves.len();
    let failing_datasets_summary = match (not_converged_datasets.is_empty(), ambiguous_datasets.is_empty()) {
        (true, true) => None,
        (false, true) => {
            Some(format!("Did not converge in {} of {total} datasets ({})", not_converged_datasets.len(), not_converged_datasets.join(", ")))
        }
        (true, false) => {
            Some(format!("Ambiguous / unbounded fits in {} of {total} datasets ({})", ambiguous_datasets.len(), ambiguous_datasets.join(", ")))
        }
        (false, false) => Some(format!(
            "Did not converge in {} of {total} datasets ({}); ambiguous / unbounded fits in {} ({})",
            not_converged_datasets.len(),
            not_converged_datasets.join(", "),
            ambiguous_datasets.len(),
            ambiguous_datasets.join(", ")
        )),
    };
    let ambiguous = checklist_ambiguous || res.fitted_curves.iter().any(|fc| fc.ambiguous);
    let fit_status = if matches!(res.status, ResultStatus::Failed { .. }) {
        "Failed"
    } else if not_converged_datasets_count > 0 {
        "NotConverged"
    } else if ambiguous {
        "Ambiguous"
    } else if !identifiability_warnings.is_empty() || !scale_warnings.is_empty() {
        "Flagged"
    } else {
        "Converged"
    };
    NonlinearDiagnosticsSummary {
        ambiguous,
        fit_status,
        identifiability_warnings,
        scale_warnings,
        failing_datasets,
        not_converged_datasets,
        converged_datasets_count,
        ambiguous_datasets_count,
        not_converged_datasets_count,
        failing_datasets_summary,
    }
}

pub(super) fn result_outcome_warnings(res: &ResultSheet) -> Vec<String> {
    if !matches!(&res.analysis.kind, AnalysisKind::NonlinearRegression(_)) {
        return Vec::new();
    }
    let diag = collect_nonlinear_diagnostics(res);
    let mut warnings = diag.scale_warnings;
    warnings.extend(diag.identifiability_warnings);
    warnings
}

pub(super) fn validate_nl_mv_group_selection(
    source_ds: &DataSheet,
    mv: &MultipleVariablesTable,
    nl: &NonlinearFitSpec,
    selected: &[usize],
) -> Result<(), EngineError> {
    let n_vars = mv.variables.len();
    for &gc in &nl.mv_group_columns {
        if gc >= n_vars {
            return Err(bad_input(format!("`mv_group_columns` index {gc} out of range")));
        }
    }
    for &xc in &nl.mv_x_columns {
        if xc >= n_vars {
            return Err(bad_input(format!("`mv_x_columns` index {xc} out of range")));
        }
    }
    let effective_y_cols = nl.effective_mv_y_columns();
    for &yc in &effective_y_cols {
        if yc >= n_vars {
            return Err(bad_input(format!("`mv_y_columns` index {yc} out of range")));
        }
    }
    let has_cat_fallback = mv
        .variables
        .iter()
        .enumerate()
        .any(|(idx, v)| !effective_y_cols.contains(&idx) && !nl.mv_x_columns.contains(&idx) && v.role == VariableRole::Categorical);
    if nl.mv_group_columns.is_empty() && !has_cat_fallback && effective_y_cols.len() <= 1 {
        for &idx in selected {
            if idx >= n_vars {
                return Err(bad_input(format!("selected dataset index {idx} out of range for Multivariate table with {n_vars} columns")));
            }
        }
        return Ok(());
    }
    match curvebook_fit::extract_datasets_from_sheet_multi(source_ds, &[], &nl.mv_group_columns, &nl.mv_x_columns, &effective_y_cols) {
        Ok(groups) => {
            for &idx in selected {
                if idx >= groups.len() {
                    return Err(bad_input(format!("selected group index {idx} out of range for Multivariate fit with {} groups", groups.len())));
                }
            }
            Ok(())
        }
        Err(curvebook_fit::FitError::InvalidParameter { name, reason }) => Err(bad_input(format!("invalid `{name}`: {reason}"))),
        Err(_) => {
            for &idx in selected {
                if idx >= n_vars {
                    return Err(bad_input(format!("selected dataset index {idx} out of range for Multivariate table with {n_vars} columns")));
                }
            }
            Ok(())
        }
    }
}

fn validate_area_under_curve_spec_semantics(auc: &AreaUnderCurveSpec) -> Result<(), EngineError> {
    if let AucBaseline::Fixed { value } = auc.baseline
        && !value.is_finite()
    {
        return Err(bad_input("`baseline` value must be finite"));
    }
    if let Some(lo) = auc.x_min
        && !lo.is_finite()
    {
        return Err(bad_input("`x_min` must be finite"));
    }
    if let Some(hi) = auc.x_max
        && !hi.is_finite()
    {
        return Err(bad_input("`x_max` must be finite"));
    }
    if let (Some(lo), Some(hi)) = (auc.x_min, auc.x_max)
        && hi <= lo
    {
        return Err(bad_input(format!("`x_min` ({lo}) must be strictly less than `x_max` ({hi})")));
    }
    if !auc.min_peak_height.is_finite() || auc.min_peak_height < 0.0 {
        return Err(bad_input(format!("`min_peak_height` ({}) must be finite and >= 0", auc.min_peak_height)));
    }
    if !auc.min_area_fraction.is_finite() || !(0.0..=1.0).contains(&auc.min_area_fraction) {
        return Err(bad_input(format!("`min_area_fraction` ({}) must be finite and in [0, 1]", auc.min_area_fraction)));
    }
    Ok(())
}

fn validate_spline_lowess_spec_semantics(sp: &SplineLowessSpec) -> Result<(), EngineError> {
    if !(SplineLowessSpec::MIN_SEGMENTS..=SplineLowessSpec::MAX_SEGMENTS).contains(&sp.segment_count) {
        return Err(bad_input(format!(
            "`segment_count` ({}) must lie in {}..={}",
            sp.segment_count,
            SplineLowessSpec::MIN_SEGMENTS,
            SplineLowessSpec::MAX_SEGMENTS
        )));
    }
    if let Some(knots) = sp.smoothing_knots
        && knots < 2
    {
        return Err(bad_input(format!("`smoothing_knots` ({knots}) must be >= 2")));
    }
    if let Some(df) = sp.smoothing_df
        && (!df.is_finite() || df < 2.0)
    {
        return Err(bad_input(format!("`smoothing_df` ({df}) must be finite and >= 2")));
    }
    if let Some(frac) = sp.lowess_fraction
        && (!frac.is_finite() || frac <= 0.0 || frac > 1.0)
    {
        return Err(bad_input(format!("`lowess_fraction` ({frac}) must be finite and in (0, 1]")));
    }
    if sp.lowess_robustness_iters > SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS {
        return Err(bad_input(format!(
            "`lowess_robustness_iters` ({}) must be <= {}",
            sp.lowess_robustness_iters,
            SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS
        )));
    }
    if let (Some(lo), Some(hi)) = (sp.plot_x_min, sp.plot_x_max)
        && hi <= lo
    {
        return Err(bad_input(format!("`plot_x_min` ({lo}) must be strictly less than `plot_x_max` ({hi})")));
    }
    Ok(())
}

fn validate_nonlinear_spec_semantics(nl: &NonlinearFitSpec) -> Result<(), EngineError> {
    if nl.max_iters == 0 {
        return Err(bad_input("`max_iters` must be >= 1"));
    }
    if let FitMethod::RoutOutlierElimination { fdr_q_percent } = nl.method
        && (!fdr_q_percent.is_finite() || fdr_q_percent <= 0.0 || fdr_q_percent > 50.0)
    {
        return Err(bad_input(format!("nonlinear ROUT `fdr_q_percent` ({fdr_q_percent}) must lie in (0, 50]")));
    }
    if let Some(d) = nl.output_significant_digits
        && !(1..=15).contains(&d)
    {
        return Err(bad_input(format!("`output_significant_digits` ({d}) must lie in 1..=15")));
    }
    if let Some(rules) = &nl.fit_flag_rules {
        if rules.min_r_squared.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
            return Err(bad_input("`fit_flag_rules.min_r_squared` must lie in [0, 1]"));
        }
        if rules.max_dependency.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
            return Err(bad_input("`fit_flag_rules.max_dependency` must lie in [0, 1]"));
        }
        if rules.min_normality_p.is_some_and(|v| !v.is_finite() || v <= 0.0 || v >= 1.0) {
            return Err(bad_input("`fit_flag_rules.min_normality_p` must lie strictly in (0, 1)"));
        }
        if rules.min_runs_or_lof_p.is_some_and(|v| !v.is_finite() || v <= 0.0 || v >= 1.0) {
            return Err(bad_input("`fit_flag_rules.min_runs_or_lof_p` must lie strictly in (0, 1)"));
        }
    }
    if nl.parameter_rules.is_empty() && nl.relational_constraints.is_empty() {
        return Ok(());
    }
    let model = resolve_model_from_spec(nl).map_err(|err| bad_input(format!("invalid nonlinear model `{}`: {err}", nl.equation_id)))?;
    let param_names = model.param_names();
    let mut seen: Vec<&str> = Vec::with_capacity(nl.parameter_rules.len());
    for rule in &nl.parameter_rules {
        if !param_names.iter().any(|p| p.eq_ignore_ascii_case(&rule.name)) {
            return Err(bad_input(format!(
                "unknown parameter rule `{}` for `{}` (expected one of: {})",
                rule.name,
                nl.equation_id,
                param_names.join(", ")
            )));
        }
        if seen.iter().any(|prev| prev.eq_ignore_ascii_case(&rule.name)) {
            return Err(bad_input(format!("duplicate `parameter_rules` entry for `{}`", rule.name)));
        }
        seen.push(&rule.name);
    }
    for (idx, rel) in nl.relational_constraints.iter().enumerate() {
        if !rel.margin.is_finite() || rel.margin < 0.0 {
            return Err(bad_input(format!("`relational_constraints[{idx}].margin` ({}) must be finite and >= 0", rel.margin)));
        }
        if rel.lhs_param.eq_ignore_ascii_case(&rel.rhs_param) {
            return Err(bad_input(format!("`relational_constraints[{idx}]` cannot compare `{}` against itself", rel.lhs_param)));
        }
        for pname in [&rel.lhs_param, &rel.rhs_param] {
            if !param_names.iter().any(|p| p.eq_ignore_ascii_case(pname)) {
                return Err(bad_input(format!(
                    "unknown parameter `{pname}` in `relational_constraints[{idx}]` for `{}` (expected one of: {})",
                    nl.equation_id,
                    param_names.join(", ")
                )));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_regression_fit_spec_semantics(spec: &AnalysisSpec) -> Result<(), EngineError> {
    match &spec.kind {
        AnalysisKind::CurveCalculus(cc) => match cc.operation {
            CurveCalculusOp::FirstDerivative | CurveCalculusOp::SecondDerivative => {}
            CurveCalculusOp::CumulativeIntegral { baseline } => {
                if !baseline.is_finite() {
                    return Err(bad_input("CurveCalculus `baseline` must be finite"));
                }
            }
            CurveCalculusOp::SmoothSavitzkyGolay { window, order } => {
                if window < 3 || window.is_multiple_of(2) || order >= window {
                    return Err(bad_input(format!(
                        "Savitzky-Golay requires odd `window` >= 3 and `order` < `window` (got window={window}, order={order})"
                    )));
                }
            }
            CurveCalculusOp::SmoothMovingAverage { window } => {
                if window < 2 {
                    return Err(bad_input("Moving-average smoothing requires `window` >= 2"));
                }
            }
            CurveCalculusOp::SmoothLowess { span, .. } => {
                if !span.is_finite() || span <= 0.0 || span > 1.0 {
                    return Err(bad_input(format!("LOWESS `span` ({span}) must lie in (0, 1]")));
                }
            }
        },
        AnalysisKind::LinearRegression(lr) => {
            if let Some((x0, y0)) = lr.fixed_point
                && (!x0.is_finite() || !y0.is_finite())
            {
                return Err(bad_input("`fixed_point` coordinates (x0, y0) must be finite numbers"));
            }
            if lr.deming_error.resolved_lambda().is_none() {
                return Err(bad_input("`deming_error` standard deviations and variance ratio lambda must be finite and strictly positive"));
            }
        }
        AnalysisKind::Transform(tr) => match tr {
            TransformAnalysisSpec::PruneRows { every_k_rows, .. } => {
                if *every_k_rows == 0 {
                    return Err(bad_input("`every_k_rows` must be >= 1"));
                }
            }
            TransformAnalysisSpec::RandomSample { sample_size, .. } => {
                if *sample_size == 0 {
                    return Err(bad_input("`sample_size` must be >= 1"));
                }
            }
            TransformAnalysisSpec::Simulate { row_count, replicates, .. } => {
                if *row_count == 0 {
                    return Err(bad_input("`row_count` must be >= 1").with_details(json!({ "pointer": "/row_count" })));
                }
                if *replicates == 0 {
                    return Err(bad_input("`replicates` must be >= 1").with_details(json!({ "pointer": "/replicates" })));
                }
            }
            TransformAnalysisSpec::Math { .. }
            | TransformAnalysisSpec::Normalize { .. }
            | TransformAnalysisSpec::RemoveBaseline { .. }
            | TransformAnalysisSpec::SelectAndTransform { .. }
            | TransformAnalysisSpec::Transpose { .. } => {}
        },
        AnalysisKind::NonlinearRegression(nl) => validate_nonlinear_spec_semantics(nl)?,
        AnalysisKind::FitSplineLowess(sp) => validate_spline_lowess_spec_semantics(sp)?,
        AnalysisKind::AreaUnderCurve(auc) => validate_area_under_curve_spec_semantics(auc)?,
        _ => {}
    }
    Ok(())
}

fn pick_default_mv_fit_col(mv: &MultipleVariablesTable, candidates: impl Iterator<Item = usize>) -> Option<usize> {
    let mut role_match = None;
    for idx in candidates {
        let Some(var) = mv.variables.get(idx) else { continue };
        if !is_mv_numeric_var(var) {
            continue;
        }
        if var.cells.iter().any(|c| c.active_number().is_some()) {
            return Some(idx);
        }
        if role_match.is_none() {
            role_match = Some(idx);
        }
    }
    role_match
}

fn resolve_mv_fit_columns_default(
    mv: &MultipleVariablesTable,
    selected: &[usize],
    group_cols_in: &[usize],
    x_cols_in: &[usize],
    y_col_in: Option<usize>,
) -> Option<(Vec<usize>, usize, Vec<usize>)> {
    let n_vars = mv.variables.len();
    if n_vars < 2 || group_cols_in.iter().any(|&c| c >= n_vars) || x_cols_in.iter().any(|&c| c >= n_vars) || y_col_in.is_some_and(|c| c >= n_vars) {
        return None;
    }
    let group_set: HashSet<usize> = group_cols_in.iter().copied().collect();
    let x_set: HashSet<usize> = x_cols_in.iter().copied().collect();
    let selected_numeric: Vec<usize> =
        selected.iter().copied().filter(|&i| !group_set.contains(&i) && mv.variables.get(i).is_some_and(is_mv_numeric_var)).collect();

    let y_col = if let Some(yc) = y_col_in {
        yc
    } else if let Some(&sel) = selected_numeric.iter().rev().find(|i| !x_set.contains(i)) {
        sel
    } else {
        pick_default_mv_fit_col(mv, (0..n_vars).rev().filter(|i| !x_set.contains(i) && !group_set.contains(i)))
            .or_else(|| (0..n_vars).rev().find(|i| !x_set.contains(i) && !group_set.contains(i)))
            .unwrap_or_else(|| selected.first().copied().unwrap_or(1))
    };

    let selected_x: Vec<usize> = selected_numeric.iter().copied().filter(|&i| i != y_col).collect();
    let x_cols = if !x_cols_in.is_empty() {
        x_cols_in.to_vec()
    } else if !selected_x.is_empty() {
        selected_x
    } else {
        let fallback = pick_default_mv_fit_col(mv, (0..n_vars).filter(|&i| i != y_col && !group_set.contains(&i)))
            .or_else(|| (0..n_vars).find(|&i| i != y_col && !group_set.contains(&i)))
            .unwrap_or(usize::from(y_col == 0));
        vec![fallback]
    };

    let x_used: HashSet<usize> = x_cols.iter().copied().collect();
    let selected_categorical: Vec<usize> = selected
        .iter()
        .copied()
        .filter(|&i| i != y_col && !x_used.contains(&i) && mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical))
        .collect();
    let group_cols = if !group_cols_in.is_empty() {
        group_cols_in.to_vec()
    } else if !selected_categorical.is_empty() {
        selected_categorical
    } else if selected.len() < 2 {
        mv.variables
            .iter()
            .enumerate()
            .find(|(i, v)| *i != y_col && !x_used.contains(i) && v.role == VariableRole::Categorical)
            .map(|(i, _)| vec![i])
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    Some((x_cols, y_col, group_cols))
}

pub(super) fn persist_mv_nonlinear_defaults(mv: &MultipleVariablesTable, selected: &[usize], nl: &mut NonlinearFitSpec) {
    if !nl.mv_y_columns.is_empty() {
        return;
    }
    let Some((x_cols, y_col, group_cols)) = resolve_mv_fit_columns_default(mv, selected, &nl.mv_group_columns, &nl.mv_x_columns, nl.mv_y_column)
    else {
        return;
    };
    if selected.is_empty() {
        if nl.mv_x_columns.is_empty() {
            nl.mv_x_columns = x_cols;
        }
        if nl.mv_y_column.is_none() {
            nl.mv_y_column = Some(y_col);
        }
        if nl.mv_group_columns.is_empty() {
            nl.mv_group_columns = group_cols;
        }
        return;
    }
    if nl.mv_x_columns.is_empty() && nl.mv_y_column.is_none() {
        if group_cols.is_empty() {
            nl.mv_x_columns = x_cols;
            nl.mv_y_column = Some(y_col);
        } else if selected.len() < 2 {
            nl.mv_x_columns = x_cols;
            if nl.mv_group_columns.is_empty() {
                nl.mv_group_columns = group_cols;
            }
        }
    }
}

pub(super) fn persist_mv_linear_defaults(mv: &MultipleVariablesTable, selected: &mut Vec<usize>) {
    if !selected.is_empty() {
        return;
    }
    let Some((x_cols, y_col, group_cols)) = resolve_mv_fit_columns_default(mv, &[], &[], &[], None) else {
        return;
    };
    if !mv.variables.get(y_col).is_some_and(is_mv_numeric_var)
        || x_cols.is_empty()
        || x_cols.iter().any(|&c| !mv.variables.get(c).is_some_and(is_mv_numeric_var))
    {
        return;
    }
    let mut pinned = Vec::new();
    for c in group_cols {
        if c != y_col && !pinned.contains(&c) {
            pinned.push(c);
        }
    }
    for c in x_cols {
        if c != y_col && !pinned.contains(&c) {
            pinned.push(c);
        }
    }
    if !pinned.is_empty() && !pinned.contains(&y_col) {
        pinned.push(y_col);
    }
    if pinned.len() >= 2 {
        *selected = pinned;
    }
}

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

pub(super) fn is_key_allowed_for_regression_fit(kind: &AnalysisKind, key: &str, compat: bool, desc_accepts: &dyn Fn(&str) -> bool) -> bool {
    match kind {
        AnalysisKind::Transform(tr) => is_key_allowed_for_transform(tr, key),
        AnalysisKind::LinearRegression(_) => desc_accepts(key) || key == "deming" || (compat && key == "parameter_rules"),
        AnalysisKind::NonlinearRegression(nl) => {
            (!matches!(key, "fdr_q_percent" | "alternative_equation_id") && desc_accepts(key))
                || key == "band_log_spacing"
                || (matches!(nl.method, FitMethod::RoutOutlierElimination { .. }) && matches!(key, "q_percent" | "fdr_q_percent"))
                || (nl.comparison.is_some() && key == "alternative_equation_id")
        }
        _ => desc_accepts(key),
    }
}

fn active_finite_x_values(ds: &DataSheet) -> Vec<f64> {
    let TableArchetype::Xy(xy) = &ds.archetype else {
        return Vec::new();
    };
    (0..xy.row_count()).filter_map(|r| xy.x_summary_at(r).ok().flatten()).filter(|x| x.is_finite()).collect()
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

pub(super) fn default_transform_math() -> AnalysisKind {
    AnalysisKind::Transform(TransformAnalysisSpec::Math {
        x_transform: None,
        y_transform: Some(MathTransformPreset::Log10),
        error_propagation: ErrorPropagationMode::ReplicateEndpoints,
        pharmacology_preset: None,
        interchange_xy: false,
        zero_x_substitute: None,
        asymmetric_ci_policy: AsymmetricCiTransformPolicy::default(),
    })
}

pub(super) fn resolve_transform_shorthand(name: &str) -> Option<AnalysisKind> {
    let tr = match name {
        "math" | "transform.math" | "math_transform" => return Some(default_transform_math()),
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
        "curve_calculus" | "smooth_differentiate_integrate" | "differentiate" | "smooth" | "transform.curve_calculus" => {
            return Some(AnalysisKind::CurveCalculus(CurveCalculusSpec::default()));
        }
        _ => return None,
    };
    Some(AnalysisKind::Transform(tr))
}

pub(super) fn resolve_fit_shorthand(
    name: &str,
    params: &Value,
    source_ds: Option<&DataSheet>,
    path_policy: &ExternalPathPolicy,
) -> Result<AnalysisKind, EngineError> {
    if matches!(name, "linear" | "simple_linear" | "linear_regression" | "deming" | "deming_regression") {
        let deming_model_ii = matches!(name, "deming" | "deming_regression") || opt_bool_checked(params, "deming")?.unwrap_or(false);
        return Ok(AnalysisKind::LinearRegression(LinearRegressionSpec { deming_model_ii, ..LinearRegressionSpec::default() }));
    }

    let explicit_eq = opt_str_checked(params, "equation_id")?;
    let explicit_dsl = opt_str_checked(params, "custom_dsl")?;
    let lookup_user_eq = |eq_id: &str| -> Result<Option<UserEquationEntry>, EngineError> {
        let lib = resolve_user_equation_library(path_policy, None)?;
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
    super::super::fuzzy_suggest(raw, '_', all_candidates, 3)
}

pub(super) fn apply_regression_fit_overrides(kind: &mut AnalysisKind, norm: &Value) -> Result<(), EngineError> {
    match kind {
        AnalysisKind::LinearRegression(spec) => {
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
    let _ = opt_bool_checked(norm, "band_log_spacing")?;
    if let Some(rules_val) = norm.get("parameter_rules") {
        spec.parameter_rules = parse_parameter_rules(rules_val)?;
    }
    if let Some(comp_val) = norm.get("comparison") {
        spec.comparison = parse_model_comparison(comp_val, norm)?;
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

pub(super) fn validate_and_canonicalize_select_roles(source_ds: &DataSheet, spec: &mut AnalysisSpec) -> Result<(), EngineError> {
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

fn parse_model_comparison(val: &Value, params: &Value) -> Result<Option<ModelComparisonSpec>, EngineError> {
    if val.is_null() {
        return Ok(None);
    }
    if let Some(obj) = val.as_object()
        && !obj.contains_key("method")
    {
        return deserialize_strict(val, "/comparison").map(Some);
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

    let spec = match method_raw.trim().to_ascii_lowercase().as_str() {
        "extra_sum_of_squares_f" | "f_test" | "f" => ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: alt_id },
        "aicc" | "aic" => ModelComparisonSpec::Aicc { alternative_equation_id: alt_id },
        "likelihood_ratio_test" | "lrt" | "likelihood_ratio" => ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: alt_id },
        other => return Err(bad_input(format!("unknown model comparison method `{other}`"))),
    };
    Ok(Some(spec))
}

pub(super) fn parse_parameter_rules(val: &Value) -> Result<Vec<ParameterRule>, EngineError> {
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
    let Some(scope_val) = item.get("scope") else {
        return Ok(ParameterScope::Local);
    };
    if scope_val.is_object() {
        return deserialize_strict(scope_val, "/parameter_rules/scope");
    }
    if let Ok(parsed) = serde_json::from_value::<ParameterScope>(scope_val.clone()) {
        return Ok(parsed);
    }
    let Some(raw) = scope_val.as_str() else {
        return Err(bad_input("invalid parameter rule `scope`"));
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "local" => Ok(ParameterScope::Local),
        "shared" | "shared_global" => Ok(ParameterScope::SharedGlobal),
        "column_title_constant" | "column_title" => Ok(ParameterScope::ColumnTitleConstant),
        "constant" => {
            let val = item
                .get("value")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .ok_or_else(|| bad_input("`constant` scope requires finite numeric `value`"))?;
            Ok(ParameterScope::Constant(val))
        }
        "per_dataset_constant" | "per_dataset" => {
            let src = item.get("values").ok_or_else(|| bad_input("`per_dataset_constant` scope requires `values`"))?;
            Ok(ParameterScope::PerDatasetConstant(parse_per_dataset_constants(src)?))
        }
        "hooked_constant" | "hooked" => {
            let hook_val = item.get("hook").ok_or_else(|| bad_input("`hooked_constant` scope requires `hook`"))?;
            let hook: HookSource = deserialize_strict(hook_val, "/parameter_rules/hook")?;
            Ok(ParameterScope::HookedConstant(hook))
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
