//! Nonlinear/linear curve fitting, spline/LOWESS, AUC, curve calculus, transforms, and user equations.

use std::collections::HashSet;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AreaUnderCurveSpec, AucBaseline, ChecklistStatus, CurveCalculusOp, DataSheet, ErrorCode, FitMethod,
    MultipleVariablesTable, NonlinearFitSpec, ProjectDocument, ResultSheet, ResultStatus, SheetId, SplineLowessSpec, TransformAnalysisSpec,
    VariableRole,
};
use curvebook_fit::{get_builtin_model, resolve_model_from_spec};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::super::Ctx;
use super::super::helpers::bad_input;
use super::descriptive::{AnalysisBaseSchema, AnalysisStatsExtrasSchema};
use super::{analysis_kind_schema, create_linked_graph_for_result, is_mv_numeric_var, set_payload_str};
use crate::services::{SaveUserEquationRequest, UserEquationLibrary, clone_builtin_equation_template};
use crate::{CommandOutcome, EngineError, ExternalPathPolicy};

#[allow(dead_code)]
mod overrides;

pub(in crate::cmd::analysis) use overrides::{
    apply_regression_fit_overrides, default_transform_math, is_key_allowed_for_regression_fit, resolve_fit_shorthand, resolve_transform_shorthand,
    validate_and_canonicalize_select_roles,
};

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
    /// Estimate Deming error SDs and variance ratio lambda directly from duplicate X/Y replicate pairs via Dahlberg's formula.
    deming_error_from_duplicates: Option<bool>,
    /// Use Working-Hotelling simultaneous confidence bands instead of pointwise Student-t confidence bands on simple linear regression.
    working_hotelling_bands: Option<bool>,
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
    /// Binomial proportion CI method (`none`, `wilson`, `clopper_pearson`) or ROC AUC CI method (`DeLong`, `HanleyMcNeil`, `Newcombe`).
    ci_method: Option<String>,
    /// Optional pre-specified ROC classification cutpoint (`value >= cutpoint` for `HigherIsPositive`, `value <= cutpoint` for `LowerIsPositive`) for confirmatory sensitivity/specificity with Wilson score CIs (`roc`).
    prespecified_cutpoint: Option<f64>,
    /// Prespecified ROC abnormal direction (`HigherIsPositive` default or `LowerIsPositive`).
    abnormal_direction: Option<String>,
    /// ROC evaluation provenance (`ExternalValidation` default on standalone tables or `ApparentInSample` omitting inferential CI and P).
    evaluation_scope: Option<String>,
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

pub(super) fn resolve_user_equation_library_for_read(
    policy: &ExternalPathPolicy,
    dir_override: Option<&str>,
) -> Result<UserEquationLibrary, EngineError> {
    resolve_user_equation_library_with_direction(policy, dir_override, false)
}

pub(super) fn resolve_user_equation_library_for_write(
    policy: &ExternalPathPolicy,
    dir_override: Option<&str>,
) -> Result<UserEquationLibrary, EngineError> {
    resolve_user_equation_library_with_direction(policy, dir_override, true)
}

fn resolve_user_equation_library_with_direction(
    policy: &ExternalPathPolicy,
    dir_override: Option<&str>,
    is_write: bool,
) -> Result<UserEquationLibrary, EngineError> {
    let lib = if let Some(raw_dir) = dir_override {
        let resolved = if is_write {
            policy.resolve_write_path(raw_dir, "user equation library directory")?
        } else {
            policy.resolve_read_path(raw_dir, "user equation library directory")?
        };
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
            ExternalPathPolicy::SplitRoots(roots) => {
                // Under disjoint SplitRoots, use one canonical default store in the write root
                // when configured so save/delete and list/get/fit resolve the same library,
                // falling back to the read root only for read-only policies (`CB-1359`).
                if is_write {
                    let base = roots.write.first().ok_or_else(|| {
                        EngineError::with_code(
                            ErrorCode::PathEscape,
                            "external filesystem write to the user equation library is disabled (no --automation-write-root configured)",
                        )
                    })?;
                    UserEquationLibrary::new(base.canonical_root().to_path_buf()).with_path_policy(policy.clone()).with_store_in_write_root(true)
                } else if let Some(write_base) = roots.write.first() {
                    UserEquationLibrary::new(write_base.canonical_root().to_path_buf())
                        .with_path_policy(policy.clone())
                        .with_store_in_write_root(true)
                } else {
                    let read_base = roots.read.first().ok_or_else(|| {
                        EngineError::with_code(
                            ErrorCode::PathEscape,
                            "external filesystem read of the user equation library is disabled (no --automation-read-root configured)",
                        )
                    })?;
                    UserEquationLibrary::new(read_base.canonical_root().to_path_buf()).with_path_policy(policy.clone())
                }
            }
            ExternalPathPolicy::Unconstrained => UserEquationLibrary::open_default()?,
        }
    };
    let _ = lib.validate_store_path_for_direction(is_write)?;
    Ok(lib)
}

pub(crate) fn exec_fit_list_user_equations(ctx: &mut Ctx<'_>, params: UserEquationListParams) -> Result<CommandOutcome, EngineError> {
    let lib = resolve_user_equation_library_for_read(&ctx.session.path_policy, params.dir.as_deref())?;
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
    let lib = resolve_user_equation_library_for_read(&ctx.session.path_policy, params.dir.as_deref())?;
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
    let lib = resolve_user_equation_library_for_write(&ctx.session.path_policy, params.dir.as_deref())?;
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
    let lib = resolve_user_equation_library_for_write(&ctx.session.path_policy, params.dir.as_deref())?;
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
    if !should_save {
        if params.overwrite.is_some() {
            return Err(bad_input("`overwrite` cannot be used when `save` is `false`").with_details(json!({ "pointer": "/overwrite" })));
        }
        if params.dir.is_some() {
            return Err(bad_input("`dir` cannot be used when `save` is `false`").with_details(json!({ "pointer": "/dir" })));
        }
    }
    if should_save {
        let lib = resolve_user_equation_library_for_write(&ctx.session.path_policy, params.dir.as_deref())?;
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
    let AnalysisKind::NonlinearRegression(nl) = kind else {
        return;
    };
    if explicit_custom_dsl_patch && !explicit_eq_id_patch {
        if nl.custom_dsl.as_deref().is_some_and(|d| !d.trim().is_empty()) && get_builtin_model(&nl.equation_id).is_some() {
            nl.equation_id = String::from("custom_dsl");
        }
        return;
    }
    if !explicit_eq_id_patch || explicit_custom_dsl_patch {
        return;
    }
    if get_builtin_model(&nl.equation_id).is_some() {
        nl.custom_dsl = None;
    } else if let Some(user_eq) =
        resolve_user_equation_library_for_read(path_policy, None).ok().and_then(|lib| lib.get(&nl.equation_id).ok()).flatten()
    {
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
            if !lr.deming_error_from_duplicates && lr.deming_error.resolved_lambda().is_none() {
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
