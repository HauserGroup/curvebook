//! Scientific transform, statistical test, curve fit, and result reporting/export commands.

mod column_roles;
mod compare_groups;
mod descriptive;
mod key_gates;
#[cfg(test)]
mod key_gates_tests;
mod regression_fit;
mod spec_build;
mod survival_multivariate;
#[cfg(test)]
mod tests;

use curvebook_doc::{
    AnalysisKind, DocError, ErrorCode, FitMethod, FrequencyDistributionSpec, GraphSheet, MAX_SHEETS_PER_PROJECT, ProjectDocument, ResultSheet,
    ResultStatus, SheetId, StudyIntent,
};
#[cfg(test)]
use curvebook_doc::{MultiplicityMethod, XyTable};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::helpers::{bad_input, next_unique_sheet_id, parse_sheet_id, require_analyzable_data_sheet, require_result_sheet, sheet_id_exists};
use super::params::deserialize_strict;
use super::{CommandSpec, Ctx};
use crate::dag;
use crate::{CommandOutcome, EngineError};

pub(super) use descriptive::{AnalysisRunSchema, StatsRunSchema};
pub use descriptive::{ExportResultCsvParams, ExportResultJsonParams, GenerateReportParams, StatsPvalueStackParams};
pub(crate) use descriptive::{exec_analysis_export_csv, exec_analysis_export_json, exec_result_generate_report, exec_stats_pvalue_stack};
pub(super) use regression_fit::{FitRunSchema, TransformRunSchema};
pub use regression_fit::{UserEquationCloneBuiltinParams, UserEquationIdParams, UserEquationListParams, UserEquationSaveParams};
pub(crate) use regression_fit::{
    exec_fit_clone_builtin_equation, exec_fit_delete_user_equation, exec_fit_get_user_equation, exec_fit_list_user_equations,
    exec_fit_save_user_equation,
};

use column_roles::{
    NamedColumns, assign_columns_from_selection, clear_unexplicit_mv_columns_on_selection_change, highest_stored_mv_column,
    keep_columns_within_selection,
};
use key_gates::{clear_stale_dependent_fields_on_update, validate_contradictory_params, validate_map_keys_for_kind};
use spec_build::{
    apply_bool_opt_checked, apply_enum_field, apply_opt_enum_field, apply_usize_field, is_mv_numeric_var, opt_bool_checked, opt_f64_checked,
    opt_str_checked,
};
use spec_build::{
    apply_kind_patch_and_overrides, apply_metadata_updates, build_analysis_spec, extract_clean_patch_map, has_explicit_alpha_param,
    has_explicit_multiplicity_param, kind_multiplicity_threshold, kind_object_has_multiplicity_threshold, reject_extra_keys_without_creation,
    resolve_kind_shorthand, sync_multiplicity_and_confidence, validate_and_resolve_spec_for_sheet_with_km_default, validate_confidence_percent,
};
#[cfg(test)]
use spec_build::{domain_prefix, validate_domain_and_compat};
pub(crate) use spec_build::{norm_alnum_lower, validate_and_resolve_spec_for_sheet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AnalysisDomain {
    Any,
    TransformOnly,
    StatsOnly,
    FitOnly,
}

pub(super) type AxisRangeFilter = (Option<f64>, Option<f64>);

/// Return all registered analysis and result reporting command specifications.
#[must_use]
pub fn specs() -> &'static [CommandSpec] {
    crate::cmd::command::ANALYSIS_SPECS
}

// ---------------------------------------------------------------------------
// Shared JSON Utilities (reused by graph.rs and layout.rs)
// ---------------------------------------------------------------------------

/// Merge `overlay` onto serialized JSON form of `base`.
pub(super) fn merge_json_struct<T: Serialize>(base: &T, overlay: &Value) -> Result<Value, EngineError> {
    let mut base_val =
        serde_json::to_value(base).map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("serialization error: {err}")))?;
    merge_json_values(&mut base_val, overlay);
    Ok(base_val)
}

/// Deep-merge JSON objects (`overlay` overrides keys in `base`).
pub(super) fn merge_json_values(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(base_map), Value::Object(over_map)) => {
            for (k, v) in over_map {
                match base_map.get_mut(k) {
                    Some(existing) if existing.is_object() && v.is_object() => merge_json_values(existing, v),
                    _ => {
                        base_map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (target, source) => {
            *target = source.clone();
        }
    }
}

/// Return `true` when `val` is a JSON object containing every key in `required_keys`.
pub(super) fn json_object_has_all_keys(val: &Value, required_keys: &[&str]) -> bool {
    val.as_object().is_some_and(|map| required_keys.iter().all(|k| map.contains_key(*k)))
}

/// Return `true` if `val` is `null` or recursively contains any `null` value.
pub(super) fn json_contains_null(val: &Value) -> bool {
    match val {
        Value::Null => true,
        Value::Object(map) => map.values().any(json_contains_null),
        Value::Array(arr) => arr.iter().any(json_contains_null),
        _ => false,
    }
}

/// Remove any key in `keys` from `obj` whose current value is JSON `null`, allowing serde's
/// `#[serde(default)]` to reset non-`Option` fields cleanly when a caller passes explicit `null`.
pub(super) fn strip_null_default_keys(obj: &mut Value, keys: &[&str]) {
    if let Some(map) = obj.as_object_mut() {
        for key in keys {
            if map.get(*key).is_some_and(Value::is_null) {
                map.remove(*key);
            }
        }
    }
}

/// Return a clone of object `val` omitting any key listed in `ignored`.
pub(super) fn strip_keys(val: &Value, ignored: &[&str]) -> Value {
    let Some(map) = val.as_object() else {
        return val.clone();
    };
    let mut out = Map::new();
    for (k, v) in map {
        if !ignored.contains(&k.as_str()) {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

/// Exact IEEE-754 integer ceiling (`2^53 - 1`, matching `Number.MAX_SAFE_INTEGER`).
pub(crate) const MAX_EXACT_INT_F64: f64 = 9_007_199_254_740_991.0;

/// Convert a finite non-negative whole-number `f64` up to [`MAX_EXACT_INT_F64`] to `u64`.
#[must_use]
pub(crate) fn whole_f64_to_u64(value: f64) -> Option<u64> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > MAX_EXACT_INT_F64 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(value as u64)
}

pub(crate) fn parse_u64_json_value(val: &Value, label: &str) -> Result<u64, EngineError> {
    if let Some(raw) = val.as_u64() {
        return Ok(raw);
    }
    if let Some(f) = val.as_f64()
        && let Some(parsed) = whole_f64_to_u64(f)
    {
        return Ok(parsed);
    }
    Err(bad_input(format!("`{label}` must be a non-negative integer")))
}

pub(super) fn parse_usize_json_value(val: &Value, label: &str) -> Result<usize, EngineError> {
    let raw = parse_u64_json_value(val, label)?;
    usize::try_from(raw).map_err(|_| bad_input(format!("`{label}` exceeds platform index bounds")))
}

// ---------------------------------------------------------------------------
// Schemas & Typed Parameter Structs
// ---------------------------------------------------------------------------

/// Deserialize an optional nullable field so omitted (`None`) is distinct from explicit JSON `null` (`Some(None)`).
pub(super) fn de_present_opt<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

pub(crate) fn analysis_kind_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            { "type": "string", "minLength": 1 },
            { "type": "object" },
            { "type": "null" }
        ]
    })
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyzeRunParams {}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunAnalysisParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sheet_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overwrite: Option<bool>,
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub title: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence_percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_data_sets: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p_value_format: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_significance_stars: Option<bool>,
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub experimental_unit: Option<Option<String>>,
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub target_estimand: Option<Option<String>>,
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub study_intent: Option<Option<StudyIntent>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_graph: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_sheet_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_failed: Option<bool>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct AnalysisUpdateParams {
    /// Existing result sheet ID to update.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional replacement analysis kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "analysis_kind_schema")]
    pub kind: Option<Value>,
    /// Optional custom title override.
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub title: Option<Option<String>>,
    /// Confidence percentage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0, max = 100.0))]
    pub confidence_percent: Option<f64>,
    /// Subset of dataset indices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<usize>>")]
    pub selected_data_sets: Option<Vec<Value>>,
    /// P-value format override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p_value_format: Option<Value>,
    /// Opt-in significance stars (`*`/`ns`) on P-value cells and methods-report alpha/star legend (default `false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_significance_stars: Option<bool>,
    /// Optional scientist-supplied experimental unit label (`null` or empty clears it).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub experimental_unit: Option<Option<String>>,
    /// Optional scientist-supplied target estimand label (`null` or empty clears it).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub target_estimand: Option<Option<String>>,
    /// Optional scientist-declared study intent (`pre_specified` or `exploratory`; `null` clears it).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Option<String>>")]
    pub study_intent: Option<Option<StudyIntent>>,
    /// Optional field patch object merged into current analysis kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Map<String, Value>>")]
    pub params: Option<Value>,
    /// When true, commit updated parameters even if recalculation ends in ResultStatus::Failed and surface the failure notice as a non-blocking warning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_failed: Option<bool>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RetargetDataParams {
    /// Existing result sheet ID to retarget.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Replacement compatible data sheet ID.
    #[schemars(length(min = 1))]
    pub source_sheet_id: String,
    /// Optional subset of dataset indices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<usize>>")]
    pub selected_data_sets: Option<Vec<Value>>,
    /// Clear dataset subset filter so all datasets are analyzed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_selected_data_sets: Option<bool>,
    /// When true, keep the retargeted ResultSheet even if recalculation ends in ResultStatus::Failed and surface the failure notice as a non-blocking warning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_failed: Option<bool>,
}

// ---------------------------------------------------------------------------
// Command Runners
// ---------------------------------------------------------------------------

pub(crate) fn exec_analyze_run(ctx: &mut Ctx<'_>, _parsed: AnalyzeRunParams) -> Result<CommandOutcome, EngineError> {
    let session = &mut *ctx.session;
    let (report, _) =
        dag::recalculate_project_with_links_report_cached(&mut session.doc, None, Some(ctx.cancelled), true, &mut session.recalc_fingerprints)?;
    let recalculated = report.total_updated();
    let failed_sheets = dag::collect_failed_result_sheets_for_ids(&session.doc, &report.failed_result_sheets);
    let failed_json: Vec<Value> = failed_sheets.iter().map(dag::FailedResultSheet::to_json).collect();
    let mut warnings: Vec<String> = failed_sheets.iter().map(|f| format!("analysis `{}` failed ({}): {}", f.sheet_id, f.code, f.message)).collect();
    warnings.extend(report.warning_messages());
    let message = if failed_sheets.is_empty() {
        String::from("ran analysis pipeline")
    } else {
        let ids: Vec<&str> = failed_sheets.iter().map(|f| f.sheet_id.as_str()).collect();
        format!("ran analysis pipeline with {} failed result sheet(s): {}", failed_sheets.len(), ids.join(", "))
    };
    Ok(CommandOutcome::mutated(
        "analyze.run",
        message,
        json!({
            "recalculated_sheets": recalculated,
            "failed_count": failed_sheets.len(),
            "failed_result_sheets": failed_json,
        }),
    )
    .with_warnings(warnings))
}

pub(crate) fn exec_transform_run(ctx: &mut Ctx<'_>, parsed: RunAnalysisParams) -> Result<CommandOutcome, EngineError> {
    exec_analysis_with_domain(ctx, "transform.run", parsed, AnalysisDomain::TransformOnly)
}

pub(crate) fn exec_stats_run(ctx: &mut Ctx<'_>, parsed: RunAnalysisParams) -> Result<CommandOutcome, EngineError> {
    exec_analysis_with_domain(ctx, "stats.run", parsed, AnalysisDomain::StatsOnly)
}

pub(crate) fn exec_fit_run(ctx: &mut Ctx<'_>, parsed: RunAnalysisParams) -> Result<CommandOutcome, EngineError> {
    exec_analysis_with_domain(ctx, "fit.run", parsed, AnalysisDomain::FitOnly)
}

pub(crate) fn exec_analysis_add(ctx: &mut Ctx<'_>, parsed: RunAnalysisParams) -> Result<CommandOutcome, EngineError> {
    exec_analysis_with_domain(ctx, "analysis.add", parsed, AnalysisDomain::Any)
}

pub(crate) fn exec_analysis_run(ctx: &mut Ctx<'_>, parsed: RunAnalysisParams) -> Result<CommandOutcome, EngineError> {
    exec_analysis_with_domain(ctx, "analysis.run", parsed, AnalysisDomain::Any)
}

#[derive(Default)]
pub(super) struct CommonAnalysisMetadata<'a> {
    pub title: Option<&'a Option<String>>,
    pub confidence_percent: Option<f64>,
    pub selected_data_sets: Option<&'a [Value]>,
    pub p_value_format: Option<&'a Value>,
    pub show_significance_stars: Option<bool>,
    pub experimental_unit: Option<&'a Option<String>>,
    pub target_estimand: Option<&'a Option<String>>,
    pub study_intent: Option<&'a Option<StudyIntent>>,
}

fn insert_common_metadata_into_map(map: &mut Map<String, Value>, title_key: &str, confidence_key: &str, meta: &CommonAnalysisMetadata<'_>) {
    if let Some(t_opt) = meta.title {
        map.insert(String::from(title_key), t_opt.as_ref().map_or(Value::Null, |t| Value::String(t.clone())));
    }
    if let Some(c) = meta.confidence_percent {
        map.insert(String::from(confidence_key), json!(c));
    }
    if let Some(sel) = meta.selected_data_sets {
        map.insert(String::from("selected_data_sets"), Value::Array(sel.to_vec()));
    }
    if let Some(pv) = meta.p_value_format {
        map.insert(String::from("p_value_format"), pv.clone());
    }
    if let Some(show) = meta.show_significance_stars {
        map.insert(String::from("show_significance_stars"), Value::Bool(show));
    }
    if let Some(unit_opt) = meta.experimental_unit {
        map.insert(String::from("experimental_unit"), unit_opt.as_ref().map_or(Value::Null, |u| Value::String(u.clone())));
    }
    if let Some(est_opt) = meta.target_estimand {
        map.insert(String::from("target_estimand"), est_opt.as_ref().map_or(Value::Null, |e| Value::String(e.clone())));
    }
    if let Some(intent_opt) = meta.study_intent {
        map.insert(String::from("study_intent"), intent_opt.map_or(Value::Null, |i| json!(i)));
    }
}

fn params_to_combined_value(parsed: &RunAnalysisParams) -> Value {
    let mut map = parsed.extra.clone();
    if let Some(ref s) = parsed.sheet_id {
        map.insert(String::from("sheet_id"), Value::String(s.clone()));
    }
    if let Some(ref s) = parsed.source_sheet_id {
        map.insert(String::from("source_sheet_id"), Value::String(s.clone()));
    }
    if let Some(ref spec) = parsed.spec {
        map.insert(String::from("spec"), spec.clone());
    }
    if let Some(ref kind) = parsed.kind {
        map.insert(String::from("kind"), kind.clone());
    }
    if let Some(b) = parsed.overwrite {
        map.insert(String::from("overwrite"), Value::Bool(b));
    }
    insert_common_metadata_into_map(
        &mut map,
        "title",
        "confidence_percent",
        &CommonAnalysisMetadata {
            title: parsed.title.as_ref(),
            confidence_percent: parsed.confidence_percent,
            selected_data_sets: parsed.selected_data_sets.as_deref(),
            p_value_format: parsed.p_value_format.as_ref(),
            show_significance_stars: parsed.show_significance_stars,
            experimental_unit: parsed.experimental_unit.as_ref(),
            target_estimand: parsed.target_estimand.as_ref(),
            study_intent: parsed.study_intent.as_ref(),
        },
    );
    Value::Object(map)
}

pub(super) fn set_payload_str(payload: &mut Value, key: &str, value: &str) {
    if let Some(obj) = payload.as_object_mut() {
        obj.insert(String::from(key), Value::String(value.to_owned()));
    }
}

fn has_creation_fields(parsed: &RunAnalysisParams) -> bool {
    parsed.spec.is_some()
        || parsed.source_sheet_id.is_some()
        || parsed.kind.is_some()
        || parsed.extra.contains_key("equation_id")
        || parsed.extra.contains_key("custom_dsl")
}

fn validate_transform_graph_params(command_id: &str, parsed: &RunAnalysisParams) -> Result<(), EngineError> {
    if command_id != "transform.run" && (parsed.create_graph.is_some() || parsed.graph_sheet_id.is_some()) {
        return Err(bad_input("`create_graph` and `graph_sheet_id` are only supported by `transform.run`")
            .with_remediation("Use `transform.run` with `create_graph: true`, or create a graph afterward with `graph.create`."));
    }
    if parsed.graph_sheet_id.is_some() && parsed.create_graph != Some(true) {
        return Err(bad_input("`graph_sheet_id` requires `create_graph: true`")
            .with_remediation("Pass `create_graph: true` alongside `graph_sheet_id`, or omit `graph_sheet_id`."));
    }
    Ok(())
}

pub(super) fn create_linked_graph_for_result(
    doc: &mut ProjectDocument,
    result_id: &SheetId,
    explicit_graph_id: Option<SheetId>,
    title: String,
    customize: impl FnOnce(&mut GraphSheet),
) -> Result<SheetId, EngineError> {
    let graph_id = match explicit_graph_id {
        Some(gid) => gid,
        None => next_unique_sheet_id(doc, "graph")?,
    };
    let (ds, _) = super::graph::resolve_graph_create_source_sheet(doc, result_id)?;
    let mut graph = GraphSheet::new_uninitialized_for_data(graph_id.clone(), ds)?;
    graph.title.clone_from(&title);
    graph.spec.title = title;
    graph.initialized = true;
    graph.spec.primary_source_sheet_id = result_id.clone();
    for s in &mut graph.spec.series {
        s.source_sheet_id = result_id.clone();
    }
    customize(&mut graph);
    super::graph::validate_graph_spec_in_doc(doc, &graph_id, &graph.spec)?;
    doc.add_graph_sheet(graph)?;
    Ok(graph_id)
}

struct RecalcSummary {
    payload: Value,
    warnings: Vec<String>,
    failed: bool,
    eff_title: String,
    summary_graph_param: Option<String>,
    new_fd: Option<FrequencyDistributionSpec>,
}

fn recalculate_and_summarize_result(
    doc: &mut ProjectDocument,
    sheet_id: &SheetId,
    allow_failed: bool,
    cancelled: &std::sync::atomic::AtomicBool,
    recalc_fingerprints: &mut dag::RecalcFingerprintCache,
) -> Result<RecalcSummary, EngineError> {
    let (report, _) =
        dag::recalculate_dirty_with_links_report_cached(doc, std::slice::from_ref(sheet_id), None, Some(cancelled), true, recalc_fingerprints)?;
    let recalculated = report.total_updated();
    let link_warnings = report.warning_messages();
    let downstream_failed_ids: Vec<SheetId> = report.failed_result_sheets.iter().filter(|id| *id != sheet_id).cloned().collect();
    let downstream_failed = dag::collect_failed_result_sheets_for_ids(doc, &downstream_failed_ids);
    let res = require_result_sheet(doc, sheet_id)?;
    let failure_notice = handle_result_status_for_outcome(res, allow_failed)?;
    let mut payload = result_summary_payload(res, recalculated);
    let mut warnings = regression_fit::result_outcome_warnings(res);
    warnings.extend(compare_groups::matched_table_warning(doc, res));
    warnings.extend(link_warnings);
    warnings.extend(compare_groups::replaced_multiplicity_warning(res));
    attach_analysis_failure_metadata(&mut payload, &mut warnings, failure_notice.as_deref());
    if !downstream_failed.is_empty() {
        let ids: Vec<&str> = downstream_failed.iter().map(|f| f.sheet_id.as_str()).collect();
        if let Some(first) = downstream_failed.first() {
            warnings.push(format!("downstream recalculation failed for {}: {} ({})", ids.join(", "), first.message, first.code.as_str()));
        }
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(String::from("failed_count"), json!(downstream_failed.len()));
            obj.insert(
                String::from("failed_result_sheets"),
                json!(downstream_failed.iter().map(dag::FailedResultSheet::to_json).collect::<Vec<_>>()),
            );
        }
    }
    let failed = failure_notice.is_some();
    let summary_graph_param = if !failed
        && let AnalysisKind::NonlinearRegression(nl) = &res.analysis.kind
        && nl.create_summary_graph
        && regression_fit::has_param_summary_analyzable_data(res)
    {
        nl.summary_parameter.clone()
    } else {
        None
    };
    let new_fd = if !failed && let AnalysisKind::FrequencyDistribution(fd) = &res.analysis.kind { Some(fd.clone()) } else { None };
    Ok(RecalcSummary { payload, warnings, failed, eff_title: res.analysis.effective_title().to_owned(), summary_graph_param, new_fd })
}

fn exec_analysis_with_domain(
    ctx: &mut Ctx<'_>,
    command_id: &str,
    parsed: RunAnalysisParams,
    domain: AnalysisDomain,
) -> Result<CommandOutcome, EngineError> {
    let path_policy = ctx.session.path_policy.clone();
    let session = &mut *ctx.session;
    let doc = &mut session.doc;

    let allow_failed = parsed.allow_failed.unwrap_or(false);
    if command_id == "analysis.run" && !has_creation_fields(&parsed) {
        if let Some(pct) = parsed.confidence_percent {
            validate_confidence_percent(pct)?;
        }
        reject_extra_keys_without_creation(&parsed)?;
        return run_existing_or_project_analysis(
            doc,
            command_id,
            parsed.sheet_id.as_deref(),
            allow_failed,
            ctx.cancelled,
            &mut session.recalc_fingerprints,
        );
    }

    validate_transform_graph_params(command_id, &parsed)?;
    let combined = params_to_combined_value(&parsed);
    let mut spec = build_analysis_spec(doc, &path_policy, &parsed, &combined, domain)?;
    let sheet_id = spec.id.clone();
    let overwrite = parsed.overwrite.unwrap_or(false);
    if !overwrite || doc.sheet_section(&sheet_id).is_none() {
        crate::cmd::table::apply_study_design_defaults_for_new_analysis(doc, &mut spec, &combined);
    }
    let wants_create_graph = command_id == "transform.run" && parsed.create_graph.unwrap_or(false);
    let explicit_graph_id = if wants_create_graph {
        let candidate_graph_id = parsed.graph_sheet_id.as_deref().map(parse_sheet_id).transpose()?;
        if let Some(ref gid) = candidate_graph_id
            && (gid == &sheet_id || sheet_id_exists(doc, gid))
        {
            return Err(DocError::DuplicateSheetId { sheet_id: gid.clone() }.into());
        }
        let result_added = usize::from(doc.sheet_section(&sheet_id).is_none());
        let needed_total = doc.total_sheet_count().saturating_add(result_added).saturating_add(1);
        if needed_total > MAX_SHEETS_PER_PROJECT {
            return Err(DocError::TooManySheets { count: needed_total, max: MAX_SHEETS_PER_PROJECT }.into());
        }
        candidate_graph_id
    } else {
        None
    };

    let prev_fd = if overwrite {
        doc.result_sheet(&sheet_id).and_then(|rs| match &rs.analysis.kind {
            AnalysisKind::FrequencyDistribution(fd) => Some(fd.clone()),
            _ => None,
        })
    } else {
        None
    };

    if doc.sheet_section(&sheet_id).is_some() {
        if overwrite && let Some(existing) = doc.result_sheet_mut(&sheet_id) {
            if existing.is_imported() {
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    format!("imported result sheet `{sheet_id}` is a read-only snapshot and cannot be overwritten"),
                )
                .with_remediation("Choose a unique `sheet_id` instead of overwriting the imported snapshot.")
                .with_details(json!({ "sheet_id": sheet_id.as_str() })));
            }
            if existing.frozen {
                return Err(EngineError::from(DocError::SheetFrozen { sheet_id }));
            }
            existing.analysis = spec;
        } else {
            return Err(EngineError::with_code(
                ErrorCode::AlreadyExists,
                format!("sheet `{sheet_id}` already exists; pass `overwrite: true` to replace an existing result sheet"),
            )
            .with_remediation("Choose a unique `sheet_id` or pass `overwrite: true`.")
            .with_details(json!({ "sheet_id": sheet_id.as_str() })));
        }
    } else {
        doc.add_result_sheet(ResultSheet::new(spec)?)?;
    }

    let mut summary = recalculate_and_summarize_result(doc, &sheet_id, allow_failed, ctx.cancelled, &mut session.recalc_fingerprints)?;
    if wants_create_graph && !summary.failed {
        let graph_id = create_linked_graph_for_result(doc, &sheet_id, explicit_graph_id, summary.eff_title.clone(), |_| {})?;
        set_payload_str(&mut summary.payload, "graph_sheet_id", graph_id.as_str());
    }
    if let Some(summary_param) = summary.summary_graph_param {
        let graph_id = regression_fit::create_summary_graph_for_result(doc, &sheet_id, &summary.eff_title, &summary_param)?;
        set_payload_str(&mut summary.payload, "summary_graph_sheet_id", graph_id.as_str());
    }
    descriptive::sync_and_maybe_create_histogram_graph(
        doc,
        &sheet_id,
        &summary.eff_title,
        prev_fd.as_ref(),
        summary.new_fd.as_ref(),
        &mut summary.payload,
    )?;

    let mut outcome = CommandOutcome::mutated(command_id, format!("ran {}", summary.eff_title), summary.payload);
    outcome.warnings = summary.warnings;
    Ok(outcome)
}

fn run_existing_or_project_analysis(
    doc: &mut ProjectDocument,
    command_id: &str,
    raw_id: Option<&str>,
    allow_failed: bool,
    cancelled: &std::sync::atomic::AtomicBool,
    recalc_fingerprints: &mut dag::RecalcFingerprintCache,
) -> Result<CommandOutcome, EngineError> {
    if let Some(id_str) = raw_id {
        let id = parse_sheet_id(id_str)?;
        let Some(existing_rs) = doc.result_sheet(&id) else {
            return Err(EngineError::with_code(
                ErrorCode::NotFound,
                format!("result sheet `{id}` not found; supply `source_sheet_id` and `kind` to create a new analysis"),
            )
            .with_remediation("Supply `source_sheet_id` and `kind` to create a new result sheet, or verify the existing `sheet_id`.")
            .with_details(json!({ "sheet_id": id.as_str() })));
        };
        if existing_rs.frozen {
            return Err(EngineError::from(DocError::SheetFrozen { sheet_id: id }));
        }
        let summary = recalculate_and_summarize_result(doc, &id, allow_failed, cancelled, recalc_fingerprints)?;
        let mut outcome = CommandOutcome::mutated(command_id, "recalculated result sheet", summary.payload);
        outcome.warnings = summary.warnings;
        return Ok(outcome);
    }
    let (report, _) = dag::recalculate_project_with_links_report_cached(doc, None, Some(cancelled), true, recalc_fingerprints)?;
    let recalculated = report.total_updated();
    let failed_sheets = dag::collect_failed_result_sheets_for_ids(doc, &report.failed_result_sheets);
    let failed_json: Vec<Value> = failed_sheets.iter().map(dag::FailedResultSheet::to_json).collect();
    if !allow_failed && let Some(first) = failed_sheets.first() {
        let code = if failed_sheets.len() == 1 { map_analysis_failure_code(first.code, &first.message) } else { ErrorCode::SolverFailed };
        let ids: Vec<&str> = failed_sheets.iter().map(|f| f.sheet_id.as_str()).collect();
        let message = if failed_sheets.len() == 1 {
            format!("analysis `{}` failed ({code}): {}", first.sheet_id, first.message)
        } else {
            format!("{} analysis sheet(s) failed ({}): {}", failed_sheets.len(), ids.join(", "), first.message)
        };
        return Err(EngineError::with_code(code, message)
            .with_remediation("Fix failing analysis inputs or pass `allow_failed: true` to ignore analysis errors.")
            .with_details(json!({
                "recalculated_sheets": recalculated,
                "failed_count": failed_sheets.len(),
                "failed_result_sheets": failed_json,
            })));
    }
    let mut warnings: Vec<String> = failed_sheets.iter().map(|f| format!("analysis `{}` failed ({}): {}", f.sheet_id, f.code, f.message)).collect();
    warnings.extend(report.warning_messages());
    let message = if failed_sheets.is_empty() {
        String::from("recalculated analyses")
    } else {
        let ids: Vec<&str> = failed_sheets.iter().map(|f| f.sheet_id.as_str()).collect();
        format!("recalculated analyses with {} failed result sheet(s): {}", failed_sheets.len(), ids.join(", "))
    };
    let mut outcome = CommandOutcome::mutated(
        command_id,
        message,
        json!({
            "recalculated_sheets": recalculated,
            "failed_count": failed_sheets.len(),
            "failed_result_sheets": failed_json,
        }),
    );
    outcome.warnings = warnings;
    Ok(outcome)
}

pub(crate) fn exec_analysis_update_params(ctx: &mut Ctx<'_>, parsed: AnalysisUpdateParams) -> Result<CommandOutcome, EngineError> {
    let path_policy = ctx.session.path_policy.clone();
    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let id = parse_sheet_id(&parsed.sheet_id)?;
    let existing_rs = require_result_sheet(doc, &id)?;
    if existing_rs.is_imported() {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("imported result sheet `{id}` is a read-only snapshot and its parameters cannot be modified"),
        ));
    }
    if existing_rs.frozen {
        return Err(EngineError::from(DocError::SheetFrozen { sheet_id: id }));
    }
    let mut updated = existing_rs.analysis.clone();
    let prev_conf_pct = updated.confidence_level.percent();
    let prev_mult_threshold = kind_multiplicity_threshold(&updated.kind);
    let prev_create_summary_graph = matches!(&updated.kind, AnalysisKind::NonlinearRegression(nl) if nl.create_summary_graph);
    let prev_fd = match &updated.kind {
        AnalysisKind::FrequencyDistribution(fd) => Some(fd.clone()),
        _ => None,
    };
    let source_sheet_id = updated.source_sheet_id.clone().ok_or_else(|| bad_input(format!("result sheet `{id}` has no upstream source_sheet_id")))?;
    let source_ds_initial = require_analyzable_data_sheet(doc, &source_sheet_id)?;
    let source_kind = source_ds_initial.kind();
    crate::group_refs::settle_analysis(source_ds_initial, &mut updated);
    let previous = updated.clone();

    let combined = update_params_to_value(&parsed);
    let explicit_empty_selection = parsed.selected_data_sets.as_ref().is_some_and(Vec::is_empty);
    apply_metadata_updates(
        &mut updated,
        &CommonAnalysisMetadata {
            title: parsed.title.as_ref(),
            confidence_percent: parsed.confidence_percent,
            selected_data_sets: parsed.selected_data_sets.as_deref(),
            p_value_format: parsed.p_value_format.as_ref(),
            show_significance_stars: parsed.show_significance_stars,
            experimental_unit: parsed.experimental_unit.as_ref(),
            target_estimand: parsed.target_estimand.as_ref(),
            study_intent: parsed.study_intent.as_ref(),
        },
    )?;

    let cleaned_patch_map = extract_clean_patch_map(&mut updated, parsed.params.as_ref())?;
    let cleaned_patch_val = cleaned_patch_map.as_ref().map(|m| Value::Object(m.clone()));
    let explicit_eq_id_patch = parsed.extra.contains_key("equation_id") || cleaned_patch_map.as_ref().is_some_and(|m| m.contains_key("equation_id"));
    let explicit_custom_dsl_patch =
        parsed.extra.contains_key("custom_dsl") || cleaned_patch_map.as_ref().is_some_and(|m| m.contains_key("custom_dsl"));
    let explicit_conf = parsed.confidence_percent.is_some()
        || parsed.params.as_ref().and_then(Value::as_object).is_some_and(|m| m.contains_key("confidence_percent"));
    let top_explicit_alpha = has_explicit_alpha_param(&combined) || cleaned_patch_val.as_ref().is_some_and(has_explicit_alpha_param);
    let explicit_sel = parsed.selected_data_sets.is_some()
        || parsed.params.as_ref().and_then(Value::as_object).is_some_and(|m| m.contains_key("selected_data_sets"));
    let explicit_col = combined.get("column").is_some_and(|v| !v.is_null())
        || cleaned_patch_val.as_ref().and_then(Value::as_object).is_some_and(|m| m.get("column").is_some_and(|c| !c.is_null()));

    let effective_params = match &cleaned_patch_map {
        Some(patch_map) => {
            let mut merged = combined.clone();
            if let Value::Object(ref mut obj) = merged {
                for (k, v) in patch_map {
                    obj.insert(k.clone(), v.clone());
                }
            }
            merged
        }
        None => combined.clone(),
    };
    let kind_replaced = parsed.kind.is_some();
    let mut next_kind = if let Some(ref kind_val) = parsed.kind {
        if kind_val.is_object() {
            deserialize_strict(kind_val, "/kind")?
        } else {
            let name = kind_val.as_str().ok_or_else(|| bad_input("`kind` must be string or object"))?.trim().to_ascii_lowercase();
            resolve_kind_shorthand(&name, &effective_params, Some(source_ds_initial), &path_policy)?
        }
    } else {
        updated.kind.clone()
    };
    validate_contradictory_params(&next_kind, &parsed.extra)?;
    if let Some(ref patch_map) = cleaned_patch_map {
        validate_contradictory_params(&next_kind, patch_map)?;
    }
    if let Value::Object(ref eff_map) = effective_params {
        validate_contradictory_params(&next_kind, eff_map)?;
    }
    apply_kind_patch_and_overrides(&mut next_kind, &effective_params)?;
    let kind_is_explicit_object = parsed.kind.as_ref().is_some_and(Value::is_object);
    if !kind_is_explicit_object {
        let is_given = |key: &str| {
            [Some(&combined), cleaned_patch_val.as_ref()].into_iter().flatten().any(|params| params.get(key).is_some_and(|v| !v.is_null()))
        };
        let given = compare_groups::GivenRmSettings {
            new_analysis: parsed.kind.is_some(),
            sphericity: is_given("sphericity_correction"),
            reml: is_given("mixed_effects_reml"),
        };
        compare_groups::apply_factorial_rm_defaults(&mut next_kind, Some(&updated.kind), given);
    }
    if !kind_is_explicit_object
        && !kind_replaced
        && let Value::Object(ref eff_map) = effective_params
    {
        clear_stale_dependent_fields_on_update(&mut next_kind, eff_map);
    }
    regression_fit::reconcile_updated_nonlinear_equation_id(&mut next_kind, explicit_eq_id_patch, explicit_custom_dsl_patch, &path_policy);
    // CB-1685: clear inherited auto-populated MV columns when `selected_data_sets` changes on a partial update,
    // but preserve MV columns explicitly provided inside a full `kind` object (e.g. GUI Edit Parameters modals).
    if explicit_sel && !kind_is_explicit_object && source_kind == curvebook_doc::TableKind::MultipleVariables {
        clear_unexplicit_mv_columns_on_selection_change(&mut next_kind, NamedColumns::new(&combined, cleaned_patch_val.as_ref()));
    }
    updated.update_kind(next_kind);
    if explicit_sel {
        spec_build::validate_selected_data_sets_for_sheet(source_ds_initial, &updated)?;
        assign_columns_from_selection(source_ds_initial, &mut updated, NamedColumns::new(&combined, cleaned_patch_val.as_ref()))?;
    }
    let patch = cleaned_patch_val.as_ref().unwrap_or(&Value::Null);
    let given = (!kind_replaced).then(|| crate::group_refs::GivenReferences::from_params(&[&combined, patch]));
    crate::group_refs::follow_parameter_change(source_ds_initial, &previous, &mut updated, given)?;
    if let AnalysisKind::PValueStack(ref mut ps) = updated.kind {
        if explicit_sel && !explicit_col && !updated.selected_data_sets.is_empty() {
            ps.column = None;
        } else if explicit_col && !explicit_sel && ps.column.is_some() {
            updated.selected_data_sets.clear();
        }
    }
    if let AnalysisKind::BlandAltman(ref mut ba) = updated.kind {
        let named = NamedColumns::new(&combined, cleaned_patch_val.as_ref());
        if ba.xy_compare_x_vs_y == Some(false) && !named.has_in_kind("xy_y_column") {
            ba.xy_y_column = None;
        } else if ba.xy_compare_x_vs_y == Some(true) && !named.has_in_kind("column_a") && !named.has_in_kind("column_b") {
            ba.column_a = 0;
            ba.column_b = 1;
        }
    }
    if kind_replaced && !kind_is_explicit_object {
        compare_groups::apply_new_one_sample_multiplicity_default(&mut updated, source_ds_initial, &effective_params);
    }
    let kind_has_threshold = kind_object_has_multiplicity_threshold(&combined);
    let kind_threshold_changed = kind_has_threshold
        && kind_multiplicity_threshold(&updated.kind).is_some_and(|next| prev_mult_threshold.is_none_or(|prev| (next - prev).abs() > 1e-12));
    let conf_changed = explicit_conf && (updated.confidence_level.percent() - prev_conf_pct).abs() > 1e-12;
    let (eff_explicit_conf, eff_explicit_alpha) = if top_explicit_alpha {
        (explicit_conf, true)
    } else if !explicit_conf {
        (false, kind_has_threshold)
    } else if kind_threshold_changed && !conf_changed {
        (false, true)
    } else if kind_threshold_changed && conf_changed {
        (true, true)
    } else {
        (true, false)
    };
    sync_multiplicity_and_confidence(&mut updated, eff_explicit_conf, eff_explicit_alpha)?;

    validate_map_keys_for_kind(&updated.kind, source_kind, &parsed.extra, "parameter")?;
    if let Some(ref patch_map) = cleaned_patch_map {
        validate_map_keys_for_kind(&updated.kind, source_kind, patch_map, "parameter in `params`")?;
    }

    if !updated.kind.descriptor().user_creatable {
        return Err(bad_input(format!(
            "analysis kind `{}` is reserved for imported snapshots and cannot be created or assigned",
            updated.kind.slug()
        )));
    }
    if !updated.kind.is_compatible_with(source_kind) {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("updated analysis kind is incompatible with table type `{}`", source_kind.label()),
        )
        .with_remediation("Choose an analysis kind compatible with the source table archetype."));
    }
    let apply_km_mult_default = kind_replaced
        && !kind_is_explicit_object
        && !has_explicit_multiplicity_param(&combined)
        && !cleaned_patch_val.as_ref().is_some_and(has_explicit_multiplicity_param);
    validate_and_resolve_spec_for_sheet_with_km_default(
        source_ds_initial,
        &mut updated,
        (kind_replaced || explicit_sel).then_some(explicit_empty_selection),
        apply_km_mult_default,
    )?;

    if let Some(res) = doc.result_sheet_mut(&id) {
        res.analysis = updated;
        res.producer_revision = Some(crate::preflight_audit::current_producer_revision());
        res.legacy_advisory_origin = None;
    }
    let mut summary =
        recalculate_and_summarize_result(doc, &id, parsed.allow_failed.unwrap_or(false), ctx.cancelled, &mut session.recalc_fingerprints)?;
    regression_fit::maybe_create_summary_graph_for_update(
        doc,
        &id,
        &summary.eff_title,
        summary.summary_graph_param,
        prev_create_summary_graph,
        &mut summary.payload,
    )?;
    descriptive::sync_and_maybe_create_histogram_graph(
        doc,
        &id,
        &summary.eff_title,
        prev_fd.as_ref(),
        summary.new_fd.as_ref(),
        &mut summary.payload,
    )?;

    let mut outcome = CommandOutcome::mutated("analysis.updateParams", format!("updated analysis parameters on `{id}`"), summary.payload);
    outcome.warnings = summary.warnings;
    Ok(outcome)
}

fn update_params_to_value(parsed: &AnalysisUpdateParams) -> Value {
    let mut map = parsed.extra.clone();
    if let Some(ref kind) = parsed.kind {
        map.insert(String::from("kind"), kind.clone());
    }
    insert_common_metadata_into_map(
        &mut map,
        "title",
        "confidence_percent",
        &CommonAnalysisMetadata {
            title: parsed.title.as_ref(),
            confidence_percent: parsed.confidence_percent,
            selected_data_sets: parsed.selected_data_sets.as_deref(),
            p_value_format: parsed.p_value_format.as_ref(),
            show_significance_stars: parsed.show_significance_stars,
            experimental_unit: parsed.experimental_unit.as_ref(),
            target_estimand: parsed.target_estimand.as_ref(),
            study_intent: parsed.study_intent.as_ref(),
        },
    );
    Value::Object(map)
}

pub(crate) fn exec_analysis_retarget_data(ctx: &mut Ctx<'_>, parsed: RetargetDataParams) -> Result<CommandOutcome, EngineError> {
    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let id = parse_sheet_id(&parsed.sheet_id)?;
    let new_source = parse_sheet_id(&parsed.source_sheet_id)?;
    let new_table_kind = require_analyzable_data_sheet(doc, &new_source)?.kind();
    let existing_rs = require_result_sheet(doc, &id)?;
    if existing_rs.is_imported() {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("imported result sheet `{id}` is a read-only snapshot and cannot be retargeted"),
        ));
    }
    if existing_rs.frozen {
        return Err(EngineError::from(DocError::SheetFrozen { sheet_id: id }));
    }
    let mut updated = existing_rs.analysis.clone();
    let source_changed = updated.source_sheet_id.as_ref() != Some(&new_source);

    if parsed.clear_selected_data_sets == Some(true) && parsed.selected_data_sets.is_some() {
        return Err(bad_input("cannot combine `clear_selected_data_sets: true` with `selected_data_sets`")
            .with_remediation("Pass `clear_selected_data_sets: true` to clear the selection, or pass `selected_data_sets` to set a new selection."));
    }
    let next_selected = if parsed.clear_selected_data_sets == Some(true) {
        Vec::new()
    } else if let Some(ref vals) = parsed.selected_data_sets {
        vals.iter().map(|v| parse_usize_json_value(v, "selected_data_sets")).collect::<Result<Vec<_>, _>>()?
    } else {
        updated.selected_data_sets.clone()
    };

    // The stored group, response, X and time columns override `selected_data_sets`, so a new selection
    // resets them (CB-1685). A new table alone keeps them. The dialog clears the selection when another
    // table is picked, so an empty selection for a new table is not a new choice of columns.
    let selection_changed = parsed.clear_selected_data_sets == Some(true)
        || (next_selected != updated.selected_data_sets && !(source_changed && next_selected.is_empty()));
    let explicit_empty_retarget = parsed.clear_selected_data_sets == Some(true) || parsed.selected_data_sets.as_ref().is_some_and(Vec::is_empty);
    updated.retarget_source(new_source.clone(), new_table_kind, next_selected)?;
    if source_changed && let AnalysisKind::BlandAltman(ref mut ba) = updated.kind {
        ba.xy_compare_x_vs_y = None;
        ba.xy_y_column = None;
    }
    let new_source_ds = require_analyzable_data_sheet(doc, &new_source)?;
    let mut reset_notice = None;
    if new_table_kind == curvebook_doc::TableKind::MultipleVariables {
        let missing_column = highest_stored_mv_column(&updated.kind).is_some_and(|c| c >= new_source_ds.archetype.column_count());
        if selection_changed || missing_column {
            clear_unexplicit_mv_columns_on_selection_change(&mut updated.kind, NamedColumns::new(&Value::Null, None));
        }
        if missing_column && !selection_changed {
            reset_notice = Some(format!(
                "`{new_source}` has fewer columns than the previous table, so the column settings of `{id}` were reset to its defaults"
            ));
        }
    }
    if selection_changed {
        spec_build::validate_selected_data_sets_for_sheet(new_source_ds, &updated)?;
        keep_columns_within_selection(new_source_ds, &mut updated)?;
    }
    validate_and_resolve_spec_for_sheet(new_source_ds, &mut updated, (source_changed || selection_changed).then_some(explicit_empty_retarget))?;
    if let Some(res) = doc.result_sheet_mut(&id) {
        res.analysis = updated;
        res.producer_revision = Some(crate::preflight_audit::current_producer_revision());
        res.legacy_advisory_origin = None;
    }
    let summary = recalculate_and_summarize_result(doc, &id, parsed.allow_failed.unwrap_or(false), ctx.cancelled, &mut session.recalc_fingerprints)?;
    let mut outcome = CommandOutcome::mutated("analysis.retargetData", format!("retargeted analysis `{id}` to `{new_source}`"), summary.payload);
    outcome.warnings = summary.warnings;
    outcome.warnings.extend(reset_notice);
    if source_changed {
        for gs in &doc.graph_sheets {
            if gs.spec.primary_source_sheet_id == new_source {
                continue;
            }
            let has_live_brackets = gs.spec.comparisons.iter().any(|cmp| {
                cmp.result_sheet_id == id && (!matches!(cmp.label_mode, curvebook_doc::BracketLabelMode::Custom(_)) || cmp.hide_if_non_significant)
            });
            let has_live_cld = gs.spec.compact_letter_display.as_ref().is_some_and(|cld| cld.result_sheet_id == id);
            if has_live_brackets || has_live_cld {
                outcome.warnings.push(format!(
                    "graph `{}` targets `{}` and has live significance markings linked to retargeted analysis `{id}` (now on `{new_source}`); those markings will be omitted until updated",
                    gs.id, gs.spec.primary_source_sheet_id
                ));
            }
        }
    }
    Ok(outcome)
}

fn map_analysis_failure_code(code: ErrorCode, message: &str) -> ErrorCode {
    if code == ErrorCode::SolverFailed && (message.contains("paired_selected_columns") || message.contains("selected_data_sets")) {
        ErrorCode::BadInput
    } else {
        code
    }
}

fn handle_result_status_for_outcome(res: &ResultSheet, allow_failed: bool) -> Result<Option<String>, EngineError> {
    match &res.status {
        ResultStatus::Failed { code, message } => {
            let mapped = map_analysis_failure_code(*code, message);
            let notice = format!("analysis `{}` failed ({mapped}): {message}", res.id);
            if allow_failed && mapped != ErrorCode::BadInput {
                Ok(Some(notice))
            } else {
                Err(EngineError::with_code(mapped, notice).with_details(json!({ "sheet_id": res.id.as_str(), "error_code": mapped })))
            }
        }
        ResultStatus::Dirty | ResultStatus::UpToDate | ResultStatus::FrozenStale | ResultStatus::Imported | ResultStatus::ImportedStale => Ok(None),
    }
}

fn attach_analysis_failure_metadata(payload: &mut Value, warnings: &mut Vec<String>, failure_notice: Option<&str>) {
    let Some(notice) = failure_notice else {
        return;
    };
    if let Some(obj) = payload.as_object_mut() {
        obj.insert(String::from("analysis_failed"), Value::Bool(true));
        obj.insert(String::from("failure_notice"), Value::String(notice.to_owned()));
    }
    warnings.insert(0, notice.to_owned());
}

fn result_summary_payload(res: &ResultSheet, recalculated: usize) -> Value {
    let mut scalars: Map<String, Value> = Map::new();
    let mut scalar_entries: Vec<Value> = Vec::with_capacity(res.scalars.len());
    let mut scalars_by_dataset: Map<String, Value> = Map::new();
    for s in &res.scalars {
        let entry = json!({ "data_set_index": s.data_set_index, "value": s.value, "units": s.units });
        scalars.insert(s.key.clone(), entry.clone());
        scalar_entries.push(json!({
            "key": s.key,
            "data_set_index": s.data_set_index,
            "value": s.value,
            "units": s.units,
        }));
        let bucket_key = s.data_set_index.map_or_else(|| String::from("global"), |idx| idx.to_string());
        let bucket = scalars_by_dataset.entry(bucket_key).or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(bucket_map) = bucket {
            bucket_map.insert(s.key.clone(), entry);
        }
    }
    let mut payload = json!({
        "sheet_id": res.id.as_str(),
        "source_sheet_id": res.analysis.source_sheet_id.as_ref().map(SheetId::as_str),
        "title": res.analysis.effective_title(),
        "status": res.status,
        "recalculated_sheets": recalculated,
        "tabs_count": res.tabs.len(),
        "scalars_count": res.scalars.len(),
        "scalars": scalars,
        "scalar_entries": scalar_entries,
        "scalars_by_dataset": scalars_by_dataset,
        "pairwise_comparisons_count": res.pairwise_comparisons.len(),
        "fitted_curves_count": res.fitted_curves.len(),
    });
    if let Some(obj) = payload.as_object_mut() {
        match &res.analysis.kind {
            AnalysisKind::TwoGroupComparison(tg) => {
                obj.insert(String::from("method"), json!(tg.method));
            }
            AnalysisKind::OneWayAnova(anova) => {
                obj.insert(String::from("method"), json!(anova.method));
                obj.insert(String::from("multiplicity"), json!(anova.multiplicity));
            }
            AnalysisKind::Ancova(spec) => {
                obj.insert(String::from("multiplicity"), json!(spec.multiplicity));
            }
            AnalysisKind::FactorialAnova(spec) => {
                obj.insert(String::from("multiplicity"), json!(spec.multiplicity));
            }
            AnalysisKind::NestedComparison(spec) => {
                obj.insert(String::from("multiplicity"), json!(spec.multiplicity));
            }
            AnalysisKind::MultipleRowTTests(spec) => {
                obj.insert(String::from("multiplicity"), json!(spec.multiplicity));
            }
            AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
                obj.insert(String::from("multiplicity"), json!(multiplicity));
            }
            AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::RandomSample { seed, .. }) => {
                obj.insert(String::from("seed"), json!(seed));
            }
            _ => {}
        }
        if let Some((_, executed)) = compare_groups::multiplicity_methods(res) {
            obj.insert(String::from("executed_multiplicity_method"), json!(executed));
        }
    }
    if let AnalysisKind::NonlinearRegression(nl) = &res.analysis.kind
        && let Some(obj) = payload.as_object_mut()
    {
        let diag = regression_fit::collect_nonlinear_diagnostics(res);
        obj.insert(String::from("equation_id"), Value::String(nl.equation_id.clone()));
        obj.insert(String::from("fit_status"), Value::String(String::from(diag.fit_status)));
        obj.insert(String::from("ambiguous"), Value::Bool(diag.ambiguous));
        obj.insert(String::from("identifiability_warnings"), Value::Array(diag.identifiability_warnings.into_iter().map(Value::String).collect()));
        obj.insert(String::from("scale_warnings"), Value::Array(diag.scale_warnings.into_iter().map(Value::String).collect()));
        obj.insert(String::from("converged_datasets_count"), json!(diag.converged_datasets_count));
        obj.insert(String::from("ambiguous_datasets_count"), json!(diag.ambiguous_datasets_count));
        obj.insert(String::from("not_converged_datasets_count"), json!(diag.not_converged_datasets_count));
        if !diag.not_converged_datasets.is_empty() {
            obj.insert(String::from("not_converged_datasets"), json!(diag.not_converged_datasets));
        }
        if !diag.failing_datasets.is_empty() {
            obj.insert(String::from("failing_datasets"), json!(diag.failing_datasets));
        }
        if let Some(summary) = diag.failing_datasets_summary {
            obj.insert(String::from("failing_datasets_summary"), Value::String(summary));
        }
        if !res.cell_details.is_empty() {
            obj.insert(String::from("cell_details"), json!(res.cell_details));
        }
        if nl.method == FitMethod::RobustCauchy {
            obj.insert(String::from("inference_availability"), Value::String(String::from("NotApplicableInRobustMode")));
        }
    }
    if let AnalysisKind::MonteCarloSimulation(_) = &res.analysis.kind
        && let Some(obj) = payload.as_object_mut()
    {
        for (field, key) in [
            ("iterations", "Iterations"),
            ("retained_iterations", "RetainedIterations"),
            ("excluded_iterations", "ExcludedIterations"),
            ("hits", "Hits"),
            ("not_hits", "NotHits"),
            ("hit_rate", "HitRate"),
        ] {
            if let Some(val) = res.lookup_scalar(key, None) {
                obj.insert(String::from(field), json!(val));
            }
        }
    }
    payload
}
