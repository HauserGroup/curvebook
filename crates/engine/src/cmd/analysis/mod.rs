//! Scientific transform, statistical test, curve fit, and result reporting/export commands.

mod compare_groups;
mod descriptive;
mod regression_fit;
mod survival_multivariate;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use curvebook_doc::{
    AnalysisDomainKind, AnalysisKind, AnalysisSpec, ContingencySpec, DataSheet, DescriptiveSpec, DocError, ErrorCode, FitMethod,
    FrequencyDistributionSpec, GraphSheet, MAX_SHEETS_PER_PROJECT, MultivariateSpec, NestedAnalysisSpec, OneWayMethod, OutlierSpec, ProjectDocument,
    ResultSheet, ResultStatus, SheetId, SurvivalAnalysisSpec, TableArchetype, TableKind, TransformAnalysisSpec, VariableColumn, VariableRole,
};
#[cfg(test)]
use curvebook_doc::{MultiplicityMethod, XyTable};
use curvebook_math::PValueFormat;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::helpers::{
    bad_input, next_unique_sheet_id, parse_serde_enum, parse_sheet_id, require_analyzable_data_sheet, require_result_sheet, sheet_id_exists,
};
use super::params::{deserialize_strict, json_finite_f64};
use super::{CommandSpec, Ctx};
use crate::dag;
use crate::{CommandOutcome, EngineError, ExternalPathPolicy};

pub(super) use descriptive::{AnalysisRunSchema, StatsRunSchema};
pub use descriptive::{ExportResultCsvParams, ExportResultJsonParams, GenerateReportParams, StatsPvalueStackParams};
pub(crate) use descriptive::{exec_analysis_export_csv, exec_analysis_export_json, exec_result_generate_report, exec_stats_pvalue_stack};
pub(super) use regression_fit::{FitRunSchema, TransformRunSchema};
pub use regression_fit::{UserEquationCloneBuiltinParams, UserEquationIdParams, UserEquationListParams, UserEquationSaveParams};
pub(crate) use regression_fit::{
    exec_fit_clone_builtin_equation, exec_fit_delete_user_equation, exec_fit_get_user_equation, exec_fit_list_user_equations,
    exec_fit_save_user_equation,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnalysisDomain {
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

pub(crate) fn parse_u64_json_value(val: &Value, label: &str) -> Result<u64, EngineError> {
    if let Some(raw) = val.as_u64() {
        return Ok(raw);
    }
    const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0;
    if let Some(f) = val.as_f64()
        && f.is_finite()
        && f >= 0.0
        && f.fract() == 0.0
        && f <= MAX_SAFE_INT_F64
    {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        return Ok(f as u64);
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
pub struct AnalyzeRunParams {
    #[allow(dead_code)]
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_graph: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_sheet_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_failed: Option<bool>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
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
    let recalculated = dag::recalculate_project_with_report_cancellable(&mut ctx.session.doc, Some(ctx.cancelled))?.total_updated();
    Ok(CommandOutcome::mutated("analyze.run", "ran analysis pipeline", json!({ "recalculated_sheets": recalculated })))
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

struct CommonAnalysisMetadata<'a> {
    title: Option<&'a Option<String>>,
    confidence_percent: Option<f64>,
    selected_data_sets: Option<&'a [Value]>,
    p_value_format: Option<&'a Value>,
    show_significance_stars: Option<bool>,
}

fn insert_common_metadata_into_map(map: &mut Map<String, Value>, title_key: &str, confidence_key: &str, meta: CommonAnalysisMetadata<'_>) {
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
        CommonAnalysisMetadata {
            title: parsed.title.as_ref(),
            confidence_percent: parsed.confidence_percent,
            selected_data_sets: parsed.selected_data_sets.as_deref(),
            p_value_format: parsed.p_value_format.as_ref(),
            show_significance_stars: parsed.show_significance_stars,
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
    let mut graph = GraphSheet::new_uninitialized_for_data(graph_id.clone(), &ds)?;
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
) -> Result<RecalcSummary, EngineError> {
    let report = dag::recalculate_dirty_with_report_cancellable(doc, std::slice::from_ref(sheet_id), Some(cancelled))?;
    let recalculated = report.total_updated();
    let link_warnings = report.warning_messages();
    let res = require_result_sheet(doc, sheet_id)?;
    let failure_notice = handle_result_status_for_outcome(res, allow_failed)?;
    let mut payload = result_summary_payload(res, recalculated);
    let mut warnings = regression_fit::result_outcome_warnings(res);
    warnings.extend(link_warnings);
    attach_analysis_failure_metadata(&mut payload, &mut warnings, failure_notice.as_deref());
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
    let doc = &mut ctx.session.doc;

    let allow_failed = parsed.allow_failed.unwrap_or(false);
    if command_id == "analysis.run" && !has_creation_fields(&parsed) {
        if let Some(pct) = parsed.confidence_percent {
            validate_confidence_percent(pct)?;
        }
        reject_extra_keys_without_creation(&parsed)?;
        return run_existing_or_project_analysis(doc, command_id, parsed.sheet_id.as_deref(), allow_failed, ctx.cancelled);
    }

    validate_transform_graph_params(command_id, &parsed)?;
    let combined = params_to_combined_value(&parsed);
    let path_policy = ctx.session.path_policy.clone();
    let spec = build_analysis_spec(doc, &path_policy, &parsed, &combined, domain)?;
    let sheet_id = spec.id.clone();
    let overwrite = parsed.overwrite.unwrap_or(false);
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

    let mut summary = recalculate_and_summarize_result(doc, &sheet_id, allow_failed, ctx.cancelled)?;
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
) -> Result<CommandOutcome, EngineError> {
    if let Some(id_str) = raw_id {
        let id = parse_sheet_id(id_str)?;
        if doc.result_sheet(&id).is_none() {
            return Err(EngineError::with_code(
                ErrorCode::NotFound,
                format!("result sheet `{id}` not found; supply `source_sheet_id` and `kind` to create a new analysis"),
            )
            .with_remediation("Supply `source_sheet_id` and `kind` to create a new result sheet, or verify the existing `sheet_id`.")
            .with_details(json!({ "sheet_id": id.as_str() })));
        }
        let summary = recalculate_and_summarize_result(doc, &id, allow_failed, cancelled)?;
        let mut outcome = CommandOutcome::mutated(command_id, "recalculated result sheet", summary.payload);
        outcome.warnings = summary.warnings;
        return Ok(outcome);
    }
    let report = dag::recalculate_project_with_report_cancellable(doc, Some(cancelled))?;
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
    let doc = &mut ctx.session.doc;
    let id = parse_sheet_id(&parsed.sheet_id)?;
    let existing_rs = require_result_sheet(doc, &id)?;
    if existing_rs.is_imported() {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("imported result sheet `{id}` is a read-only snapshot and its parameters cannot be modified"),
        ));
    }
    let mut updated = existing_rs.analysis.clone();
    let prev_create_summary_graph = matches!(&updated.kind, AnalysisKind::NonlinearRegression(nl) if nl.create_summary_graph);
    let prev_fd = match &updated.kind {
        AnalysisKind::FrequencyDistribution(fd) => Some(fd.clone()),
        _ => None,
    };
    let source_sheet_id = updated.source_sheet_id.clone().ok_or_else(|| bad_input(format!("result sheet `{id}` has no upstream source_sheet_id")))?;
    let source_ds_initial = require_analyzable_data_sheet(doc, &source_sheet_id)?;
    let source_kind = source_ds_initial.kind();

    let combined = update_params_to_value(&parsed);
    let explicit_empty_selection = parsed.selected_data_sets.as_ref().is_some_and(Vec::is_empty);
    apply_metadata_updates(
        &mut updated,
        parsed.title.as_ref().map(Option::as_deref),
        parsed.confidence_percent,
        parsed.selected_data_sets.as_deref(),
        parsed.p_value_format.as_ref(),
        parsed.show_significance_stars,
    )?;

    let cleaned_patch_map = extract_clean_patch_map(&mut updated, parsed.params.as_ref())?;
    let cleaned_patch_val = cleaned_patch_map.as_ref().map(|m| Value::Object(m.clone()));
    let explicit_eq_id_patch = parsed.extra.contains_key("equation_id") || cleaned_patch_map.as_ref().is_some_and(|m| m.contains_key("equation_id"));
    let explicit_custom_dsl_patch =
        parsed.extra.contains_key("custom_dsl") || cleaned_patch_map.as_ref().is_some_and(|m| m.contains_key("custom_dsl"));
    let explicit_conf = parsed.confidence_percent.is_some()
        || parsed.params.as_ref().and_then(Value::as_object).is_some_and(|m| m.contains_key("confidence_percent"));
    let explicit_alpha = has_explicit_alpha_param(&combined) || cleaned_patch_val.as_ref().is_some_and(has_explicit_alpha_param);
    let explicit_sel = parsed.selected_data_sets.is_some()
        || parsed.params.as_ref().and_then(Value::as_object).is_some_and(|m| m.contains_key("selected_data_sets"));
    let explicit_col = combined.get("column").is_some_and(|v| !v.is_null())
        || cleaned_patch_val.as_ref().and_then(Value::as_object).is_some_and(|m| m.get("column").is_some_and(|c| !c.is_null()));

    let kind_replaced = parsed.kind.is_some();
    let mut next_kind = if let Some(ref kind_val) = parsed.kind {
        if kind_val.is_object() {
            deserialize_strict(kind_val, "/kind")?
        } else {
            let name = kind_val.as_str().ok_or_else(|| bad_input("`kind` must be string or object"))?.trim().to_ascii_lowercase();
            resolve_kind_shorthand(&name, &combined, Some(source_ds_initial), &ctx.session.path_policy)?
        }
    } else {
        updated.kind.clone()
    };
    apply_kind_patch_and_overrides(&mut next_kind, &combined)?;
    if let Some(ref patch_val) = cleaned_patch_val {
        apply_kind_patch_and_overrides(&mut next_kind, patch_val)?;
    }
    regression_fit::reconcile_updated_nonlinear_equation_id(
        &mut next_kind,
        explicit_eq_id_patch,
        explicit_custom_dsl_patch,
        &ctx.session.path_policy,
    );
    updated.update_kind(next_kind);
    if let AnalysisKind::PValueStack(ref mut ps) = updated.kind {
        if explicit_sel && !explicit_col && !updated.selected_data_sets.is_empty() {
            ps.column = None;
        } else if explicit_col && !explicit_sel && ps.column.is_some() {
            updated.selected_data_sets.clear();
        }
    }
    sync_multiplicity_and_confidence(&mut updated, explicit_conf, explicit_alpha)?;

    validate_map_keys_for_kind(&updated.kind, &parsed.extra, KeyValidationMode::UpdateParamsTopLevel, "parameter")?;
    if let Some(ref patch_map) = cleaned_patch_map {
        validate_map_keys_for_kind(&updated.kind, patch_map, KeyValidationMode::UpdateParamsNested, "parameter in `params`")?;
    }
    if matches!(updated.kind, AnalysisKind::LinearRegression(_))
        && let Some(rules_val) = parsed.extra.get("parameter_rules")
    {
        let _ = regression_fit::parse_parameter_rules(rules_val)?;
    }
    if matches!(updated.kind, AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { .. })) {
        let _ = opt_bool_checked(&combined, "correlation_all_pairs")?;
        let _ = opt_bool_checked(&combined, "correlation_heatmap")?;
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
    let source_sheet_id = updated.source_sheet_id.clone().ok_or_else(|| bad_input(format!("result sheet `{id}` has no upstream source_sheet_id")))?;
    let source_ds = require_analyzable_data_sheet(doc, &source_sheet_id)?;
    validate_and_resolve_spec_for_sheet(source_ds, &mut updated, kind_replaced.then_some(explicit_empty_selection))?;

    if let Some(res) = doc.result_sheet_mut(&id) {
        res.analysis = updated;
    }
    let mut summary = recalculate_and_summarize_result(doc, &id, parsed.allow_failed.unwrap_or(false), ctx.cancelled)?;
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
    insert_common_metadata_into_map(
        &mut map,
        "title",
        "confidence_percent",
        CommonAnalysisMetadata {
            title: parsed.title.as_ref(),
            confidence_percent: parsed.confidence_percent,
            selected_data_sets: parsed.selected_data_sets.as_deref(),
            p_value_format: parsed.p_value_format.as_ref(),
            show_significance_stars: parsed.show_significance_stars,
        },
    );
    Value::Object(map)
}

pub(crate) fn exec_analysis_retarget_data(ctx: &mut Ctx<'_>, parsed: RetargetDataParams) -> Result<CommandOutcome, EngineError> {
    let doc = &mut ctx.session.doc;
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
    let mut updated = existing_rs.analysis.clone();
    let source_changed = updated.source_sheet_id.as_ref() != Some(&new_source);

    let next_selected = if parsed.clear_selected_data_sets == Some(true) {
        Vec::new()
    } else if let Some(ref vals) = parsed.selected_data_sets {
        vals.iter().map(|v| parse_usize_json_value(v, "selected_data_sets")).collect::<Result<Vec<_>, _>>()?
    } else {
        updated.selected_data_sets.clone()
    };

    updated.retarget_source(new_source.clone(), new_table_kind, next_selected)?;
    if source_changed && let AnalysisKind::BlandAltman(ref mut ba) = updated.kind {
        ba.xy_compare_x_vs_y = None;
    }
    let new_source_ds = require_analyzable_data_sheet(doc, &new_source)?;
    validate_and_resolve_spec_for_sheet(new_source_ds, &mut updated, None)?;
    if let Some(res) = doc.result_sheet_mut(&id) {
        res.analysis = updated;
    }
    let summary = recalculate_and_summarize_result(doc, &id, parsed.allow_failed.unwrap_or(false), ctx.cancelled)?;
    let mut outcome = CommandOutcome::mutated("analysis.retargetData", format!("retargeted analysis `{id}` to `{new_source}`"), summary.payload);
    outcome.warnings = summary.warnings;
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
        ResultStatus::Dirty | ResultStatus::UpToDate | ResultStatus::Imported | ResultStatus::ImportedStale => Ok(None),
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

// ---------------------------------------------------------------------------
// AnalysisSpec Builder & Shorthand Resolution
// ---------------------------------------------------------------------------

fn try_raw_analysis_spec(
    doc: &ProjectDocument,
    parsed: &RunAnalysisParams,
    _combined: &Value,
    domain: AnalysisDomain,
) -> Result<Option<AnalysisSpec>, EngineError> {
    if let Some(ref spec_val) = parsed.spec {
        if parsed.kind.is_some() {
            return Err(bad_input("cannot specify both `spec` and `kind`"));
        }
        if !parsed.extra.is_empty() {
            let extra_keys: Vec<&str> = parsed.extra.keys().map(String::as_str).collect();
            return Err(bad_input(format!("unrecognized parameter(s) {} alongside `spec`", extra_keys.join(", "))));
        }
        let mut spec: AnalysisSpec = deserialize_strict(spec_val, "/spec")?;
        if !spec.kind.descriptor().user_creatable {
            return Err(bad_input(format!("analysis kind `{}` is reserved for imported snapshots and cannot be created directly", spec.kind.slug())));
        }
        if let Some(raw_id) = parsed.sheet_id.as_deref() {
            let explicit_id = parse_sheet_id(raw_id)?;
            if explicit_id != spec.id {
                return Err(bad_input(format!("top-level `sheet_id` (`{explicit_id}`) conflicts with `spec.id` (`{}`)", spec.id))
                    .with_remediation("Omit top-level `sheet_id` when passing `spec`, or ensure it matches `spec.id`."));
            }
        }
        let spec_src =
            spec.source_sheet_id.clone().ok_or_else(|| bad_input("`spec.source_sheet_id` is required when creating a computed analysis"))?;
        if let Some(raw_src) = parsed.source_sheet_id.as_deref() {
            let explicit_src = parse_sheet_id(raw_src)?;
            if explicit_src != spec_src {
                return Err(bad_input(format!(
                    "top-level `source_sheet_id` (`{explicit_src}`) conflicts with `spec.source_sheet_id` (`{spec_src}`)"
                ))
                .with_remediation("Omit top-level `source_sheet_id` when passing `spec`, or ensure it matches `spec.source_sheet_id`."));
            }
        }
        validate_confidence_percent(spec.confidence_level.percent())?;
        apply_metadata_updates(
            &mut spec,
            parsed.title.as_ref().map(Option::as_deref),
            parsed.confidence_percent,
            parsed.selected_data_sets.as_deref(),
            parsed.p_value_format.as_ref(),
            parsed.show_significance_stars,
        )?;
        let table_kind = require_analyzable_data_sheet(doc, &spec_src)?.kind();
        validate_domain_and_compat(&spec.kind, domain, table_kind)?;
        return Ok(Some(spec));
    }

    if let (Some(id_str), Some(src_str), Some(kind_val)) = (parsed.sheet_id.as_deref(), parsed.source_sheet_id.as_deref(), parsed.kind.as_ref())
        && kind_val.is_object()
        && parsed.extra.contains_key("auto_title")
    {
        let mut obj = parsed.extra.clone();
        obj.insert(String::from("id"), Value::String(id_str.to_owned()));
        obj.insert(String::from("source_sheet_id"), Value::String(src_str.to_owned()));
        obj.insert(String::from("kind"), kind_val.clone());
        insert_common_metadata_into_map(
            &mut obj,
            "custom_title",
            "confidence_level",
            CommonAnalysisMetadata {
                title: parsed.title.as_ref(),
                confidence_percent: parsed.confidence_percent,
                selected_data_sets: parsed.selected_data_sets.as_deref(),
                p_value_format: parsed.p_value_format.as_ref(),
                show_significance_stars: parsed.show_significance_stars,
            },
        );
        let spec: AnalysisSpec = deserialize_strict(&Value::Object(obj), "")?;
        if !spec.kind.descriptor().user_creatable {
            return Err(bad_input(format!("analysis kind `{}` is reserved for imported snapshots and cannot be created directly", spec.kind.slug())));
        }
        validate_confidence_percent(spec.confidence_level.percent())?;
        let spec_src = spec.source_sheet_id.as_ref().ok_or_else(|| bad_input("`source_sheet_id` is required when creating a computed analysis"))?;
        let table_kind = require_analyzable_data_sheet(doc, spec_src)?.kind();
        validate_domain_and_compat(&spec.kind, domain, table_kind)?;
        return Ok(Some(spec));
    }
    Ok(None)
}

fn build_analysis_spec(
    doc: &ProjectDocument,
    path_policy: &ExternalPathPolicy,
    parsed: &RunAnalysisParams,
    combined: &Value,
    domain: AnalysisDomain,
) -> Result<AnalysisSpec, EngineError> {
    let mut spec = if let Some(spec) = try_raw_analysis_spec(doc, parsed, combined, domain)? {
        spec
    } else {
        let raw_source = parsed.source_sheet_id.as_deref().ok_or_else(|| {
            bad_input("missing required parameter `source_sheet_id`")
                .with_remediation("Supply `source_sheet_id` referencing an existing data sheet.")
                .with_details(json!({ "pointer": "/source_sheet_id" }))
        })?;
        let source_sheet_id = parse_sheet_id(raw_source)?;
        let source_ds = require_analyzable_data_sheet(doc, &source_sheet_id)?;
        let table_kind = source_ds.kind();
        let id = match parsed.sheet_id.as_deref() {
            Some(raw) => parse_sheet_id(raw)?,
            None => next_unique_sheet_id(doc, domain_prefix(domain))?,
        };

        let kind = parse_analysis_kind(parsed.kind.as_ref(), combined, &parsed.extra, domain, source_ds, path_policy)?;
        validate_domain_and_compat(&kind, domain, table_kind)?;

        let mut spec = AnalysisSpec::new(id, source_sheet_id, kind)?;
        apply_metadata_updates(
            &mut spec,
            parsed.title.as_ref().map(Option::as_deref),
            parsed.confidence_percent,
            parsed.selected_data_sets.as_deref(),
            parsed.p_value_format.as_ref(),
            parsed.show_significance_stars,
        )?;
        sync_multiplicity_and_confidence(&mut spec, parsed.confidence_percent.is_some(), has_explicit_alpha_param(combined))?;
        spec
    };

    let explicit_empty_selection = parsed.selected_data_sets.as_ref().is_some_and(Vec::is_empty);
    finalize_built_analysis_spec(doc, &mut spec, explicit_empty_selection)?;
    Ok(spec)
}

fn validate_and_resolve_spec_for_sheet(source_ds: &DataSheet, spec: &mut AnalysisSpec, persist_mv_defaults: Option<bool>) -> Result<(), EngineError> {
    validate_selected_data_sets_for_sheet(source_ds, spec)?;
    if let Some(explicit_empty_selection) = persist_mv_defaults {
        persist_default_mv_columns(source_ds, spec, explicit_empty_selection);
    }
    compare_groups::validate_two_group_selected_columns(source_ds, spec)?;
    regression_fit::validate_and_canonicalize_select_roles(source_ds, spec)?;
    descriptive::resolve_xy_bland_altman_mode(source_ds, spec);
    validate_analysis_spec_semantics(spec)?;
    descriptive::validate_bootstrap_sheet_compatibility(source_ds, spec)?;
    validate_xy_analysis_spec(source_ds, spec)?;
    compare_groups::validate_multiple_row_tests_spec(source_ds, spec)
}

fn finalize_built_analysis_spec(doc: &ProjectDocument, spec: &mut AnalysisSpec, explicit_empty_selection: bool) -> Result<(), EngineError> {
    validate_confidence_percent(spec.confidence_level.percent())?;
    let spec_src = spec.source_sheet_id.as_ref().ok_or_else(|| bad_input("`source_sheet_id` is required when creating a computed analysis"))?;
    let source_ds = require_analyzable_data_sheet(doc, spec_src)?;
    validate_and_resolve_spec_for_sheet(source_ds, spec, Some(explicit_empty_selection))
}

fn has_explicit_alpha_param(val: &Value) -> bool {
    val.get("alpha").is_some_and(|v| !v.is_null())
        || val.get("multiplicity").and_then(Value::as_object).is_some_and(|m| m.get("threshold").is_some_and(|t| !t.is_null()))
}

fn kind_multiplicity_mut(kind: &mut AnalysisKind) -> Option<&mut curvebook_doc::MultiplicitySpec> {
    match kind {
        AnalysisKind::OneWayAnova(s) => Some(&mut s.multiplicity),
        AnalysisKind::Ancova(s) => Some(&mut s.multiplicity),
        AnalysisKind::FactorialAnova(s) => Some(&mut s.multiplicity),
        AnalysisKind::NestedComparison(s) => Some(&mut s.multiplicity),
        AnalysisKind::MultipleRowTTests(s) => Some(&mut s.multiplicity),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => Some(multiplicity),
        _ => None,
    }
}

fn sync_multiplicity_and_confidence(spec: &mut AnalysisSpec, explicit_conf: bool, explicit_alpha: bool) -> Result<(), EngineError> {
    let conf_pct = spec.confidence_level.percent();
    let conf_alpha = spec.confidence_level.alpha();
    let Some(mult) = kind_multiplicity_mut(&mut spec.kind) else {
        return Ok(());
    };
    if mult.method.is_fdr() {
        return Ok(());
    }
    if explicit_conf && explicit_alpha {
        if (mult.threshold - conf_alpha).abs() > 1e-6 {
            return Err(bad_input(format!(
                "for FWER/unadjusted multiple comparisons ({:?}), significance `alpha` ({}) must match `confidence_percent` ({conf_pct}% -> alpha = {conf_alpha}); omit `alpha` or use an FDR multiplicity method (`benjamini_hochberg`) for an independent threshold",
                mult.method, mult.threshold
            ))
            .with_remediation("Supply either `confidence_percent` or `alpha` (or matching values), or switch to an FDR multiplicity method."));
        }
    } else if explicit_alpha && !explicit_conf {
        if !mult.threshold.is_finite() || mult.threshold <= 0.0 || mult.threshold >= 1.0 {
            return Err(bad_input("`alpha` must lie strictly in (0, 1)"));
        }
        let new_pct = (1.0 - mult.threshold) * 100.0;
        validate_confidence_percent(new_pct)?;
        spec.set_confidence_percent(new_pct)?;
    } else {
        mult.threshold = conf_alpha;
    }
    Ok(())
}

fn domain_prefix(domain: AnalysisDomain) -> &'static str {
    match domain {
        AnalysisDomain::TransformOnly => AnalysisDomainKind::Transform.default_sheet_prefix(),
        AnalysisDomain::StatsOnly => AnalysisDomainKind::Stats.default_sheet_prefix(),
        AnalysisDomain::FitOnly => AnalysisDomainKind::Fit.default_sheet_prefix(),
        AnalysisDomain::Any => "res",
    }
}

fn validate_domain_and_compat(kind: &AnalysisKind, domain: AnalysisDomain, table_kind: TableKind) -> Result<(), EngineError> {
    if !kind.descriptor().user_creatable {
        return Err(bad_input(format!("analysis kind `{}` is reserved for imported snapshots and cannot be created directly", kind.slug())));
    }
    let actual_domain = kind.descriptor().domain;
    let domain_ok = match domain {
        AnalysisDomain::Any => true,
        AnalysisDomain::TransformOnly => actual_domain == AnalysisDomainKind::Transform,
        AnalysisDomain::FitOnly => actual_domain == AnalysisDomainKind::Fit,
        AnalysisDomain::StatsOnly => actual_domain == AnalysisDomainKind::Stats,
    };
    if !domain_ok {
        return Err(bad_input("analysis kind does not match the requested command family"));
    }
    if !kind.is_compatible_with(table_kind) {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("analysis `{}` is incompatible with `{}` tables", kind.derive_auto_title(), table_kind.label()),
        )
        .with_remediation("Select a compatible data table or analysis kind."));
    }
    Ok(())
}

fn validate_xy_analysis_spec(ds: &DataSheet, spec: &AnalysisSpec) -> Result<(), EngineError> {
    let TableArchetype::Xy(xy) = &ds.archetype else {
        return Ok(());
    };
    if xy.data_sets.is_empty() {
        return Ok(());
    }
    match &spec.kind {
        AnalysisKind::BlandAltman(ba) => descriptive::validate_xy_bland_altman_params(xy, ba),
        AnalysisKind::GeneralizedLinearModel(glm) => survival_multivariate::validate_xy_glm_params(xy, &spec.selected_data_sets, glm),
        _ => Ok(()),
    }
}

fn validate_confidence_percent(pct: f64) -> Result<(), EngineError> {
    if !pct.is_finite() || pct <= 1.0 || pct > 99.99 {
        return Err(bad_input(format!(
                "`confidence_percent` ({pct}) must be a percentage strictly greater than 1.0 in (1.0, 99.99], such as 95.0 for 95% confidence (not a decimal fraction like 0.95)"
            ),
        )
        .with_remediation("Supply `confidence_percent` on a percentage scale (for example 90.0, 95.0, or 99.0), not as a fraction in [0, 1].")
        .with_details(json!({ "pointer": "/confidence_percent", "confidence_percent": pct })));
    }
    Ok(())
}

fn reject_extra_keys_without_creation(parsed: &RunAnalysisParams) -> Result<(), EngineError> {
    if !parsed.extra.is_empty() {
        let keys: Vec<&str> = parsed.extra.keys().map(String::as_str).collect();
        return Err(bad_input(format!("unrecognized parameter(s) {} for `analysis.run` without `source_sheet_id` and `kind`", keys.join(", ")))
            .with_remediation("Supply `source_sheet_id` and `kind` to create an analysis, or pass only `sheet_id` to recalculate."));
    }
    if parsed.overwrite.is_some()
        || parsed.title.is_some()
        || parsed.confidence_percent.is_some()
        || parsed.selected_data_sets.is_some()
        || parsed.p_value_format.is_some()
        || parsed.show_significance_stars.is_some()
        || parsed.create_graph.is_some()
        || parsed.graph_sheet_id.is_some()
    {
        return Err(bad_input(
            "analysis configuration options require `source_sheet_id` and `kind` (use `analysis.updateParams` to modify an existing sheet)",
        ));
    }
    Ok(())
}

fn extract_clean_patch_map(spec: &mut AnalysisSpec, params_val: Option<&Value>) -> Result<Option<Map<String, Value>>, EngineError> {
    let Some(val) = params_val else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Value::Object(map) = val else {
        return Err(bad_input("`params` must be a JSON object or null"));
    };
    let mut cleaned = map.clone();
    if let Some(conf_val) = cleaned.remove("confidence_percent") {
        let pct = conf_val
            .as_f64()
            .filter(|v| v.is_finite())
            .ok_or_else(|| bad_input("`confidence_percent` must be a finite percentage in (1.0, 99.99]"))?;
        apply_metadata_updates(spec, None, Some(pct), None, None, None)?;
    }
    if let Some(title_val) = cleaned.remove("title") {
        match title_val {
            Value::Null => apply_metadata_updates(spec, Some(None), None, None, None, None)?,
            Value::String(ref s) => apply_metadata_updates(spec, Some(Some(s.as_str())), None, None, None, None)?,
            _ => return Err(bad_input("`title` must be a string or null")),
        }
    }
    if let Some(sel_val) = cleaned.remove("selected_data_sets") {
        let Value::Array(arr) = sel_val else {
            return Err(bad_input("`selected_data_sets` must be an array of dataset indices"));
        };
        apply_metadata_updates(spec, None, None, Some(&arr), None, None)?;
    }
    if let Some(pv_val) = cleaned.remove("p_value_format") {
        apply_metadata_updates(spec, None, None, None, Some(&pv_val), None)?;
    }
    if let Some(stars_val) = cleaned.remove("show_significance_stars") {
        let show = stars_val.as_bool().ok_or_else(|| bad_input("`show_significance_stars` must be a boolean"))?;
        apply_metadata_updates(spec, None, None, None, None, Some(show))?;
    }
    Ok(Some(cleaned))
}

fn validate_selected_data_sets_for_sheet(source_ds: &DataSheet, spec: &AnalysisSpec) -> Result<(), EngineError> {
    let mut seen = HashSet::with_capacity(spec.selected_data_sets.len());
    for &idx in &spec.selected_data_sets {
        if !seen.insert(idx) {
            return Err(bad_input(format!("duplicate index {idx} in `selected_data_sets`")));
        }
    }
    if spec.selected_data_sets.is_empty() {
        return Ok(());
    }
    if let AnalysisKind::NonlinearRegression(nl) = &spec.kind
        && let TableArchetype::MultipleVariables(mv) = &source_ds.archetype
        && !nl.mv_x_columns.is_empty()
        && !nl.effective_mv_y_columns().is_empty()
    {
        return regression_fit::validate_nl_mv_group_selection(source_ds, mv, nl, &spec.selected_data_sets);
    }
    let col_count = source_ds.archetype.column_count();
    for &idx in &spec.selected_data_sets {
        if idx >= col_count {
            return Err(bad_input(format!(
                "selected dataset index {idx} out of range for `{}` table with {col_count} columns",
                source_ds.archetype.kind().label()
            )));
        }
    }
    Ok(())
}

/// Route each analysis kind to the module that owns its semantic rules. The match is exhaustive (no
/// `_ =>`, pitfall #18) so a kind whose rules live in a module can never fall through unchecked (`CB-1110`).
fn validate_analysis_spec_semantics(spec: &AnalysisSpec) -> Result<(), EngineError> {
    match &spec.kind {
        AnalysisKind::OutlierDetection(_)
        | AnalysisKind::RowStatistics(_)
        | AnalysisKind::FrequencyDistribution(_)
        | AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::PValueStack(_)
        | AnalysisKind::MonteCarloSimulation(_)
        | AnalysisKind::PowerAnalysis(_) => descriptive::validate_descriptive_spec_semantics(spec),
        AnalysisKind::TwoGroupComparison(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::NestedComparison(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::Contingency(_) => compare_groups::validate_compare_groups_spec_semantics(spec),
        AnalysisKind::CurveCalculus(_)
        | AnalysisKind::NonlinearRegression(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::LinearRegression(_)
        | AnalysisKind::Transform(_) => regression_fit::validate_regression_fit_spec_semantics(spec),
        AnalysisKind::Multivariate(_)
        | AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::SimpleLogisticRegression(_)
        | AnalysisKind::Survival(_)
        | AnalysisKind::CompetingRisks(_) => survival_multivariate::validate_survival_multivariate_spec_semantics(spec),
        // Kinds whose parameters are fully checked by their typed spec or by the kernel.
        AnalysisKind::BlandAltman(_)
        | AnalysisKind::PassingBablok(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::LeveneTest(_)
        | AnalysisKind::ImportedSnapshot(_)
        | AnalysisKind::FractionOfTotal(_)
        | AnalysisKind::Manova(_)
        | AnalysisKind::CochranMantelHaenszel(_) => Ok(()),
    }
}

fn persist_default_mv_columns(source_ds: &DataSheet, spec: &mut AnalysisSpec, explicit_empty_selection: bool) {
    let TableArchetype::MultipleVariables(mv) = &source_ds.archetype else {
        return;
    };
    match &mut spec.kind {
        AnalysisKind::Multivariate(mv_spec) => {
            if spec.selected_data_sets.is_empty() {
                let pcr_outcome = match mv_spec {
                    MultivariateSpec::Pca { pcr_outcome_column, .. } => *pcr_outcome_column,
                    _ => None,
                };
                let defaults: Vec<usize> =
                    survival_multivariate::default_multivariate_numeric_columns(mv).into_iter().filter(|c| Some(*c) != pcr_outcome).collect();
                let skip_all_continuous_explicit_pca = explicit_empty_selection
                    && pcr_outcome.is_none()
                    && matches!(mv_spec, MultivariateSpec::Pca { .. })
                    && defaults.len() == mv.variables.len();
                if !skip_all_continuous_explicit_pca {
                    spec.selected_data_sets = defaults;
                }
            }
        }
        AnalysisKind::TwoGroupComparison(tg) => compare_groups::persist_mv_two_group_defaults(mv, &mut spec.selected_data_sets, tg),
        AnalysisKind::NonlinearRegression(nl) => regression_fit::persist_mv_nonlinear_defaults(mv, &spec.selected_data_sets, nl),
        AnalysisKind::LinearRegression(_) => regression_fit::persist_mv_linear_defaults(mv, &mut spec.selected_data_sets),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            mv_time_column,
            mv_status_column,
            mv_group_column,
            mv_status_columns,
            mv_group_columns,
            event_code,
            censored_code,
            ..
        }) => {
            survival_multivariate::persist_mv_km_defaults(
                mv,
                &spec.selected_data_sets,
                mv_time_column,
                mv_status_column,
                mv_group_column,
                mv_status_columns,
                mv_group_columns,
                *event_code,
                *censored_code,
            );
        }
        other if other.descriptor().auto_selects_mv_numeric_columns && spec.selected_data_sets.is_empty() => {
            let numeric_cols: Vec<usize> = mv.variables.iter().enumerate().filter(|(_, v)| is_mv_numeric_var(v)).map(|(i, _)| i).collect();
            if !numeric_cols.is_empty() {
                spec.selected_data_sets = numeric_cols;
            }
        }
        _ => {}
    }
}

pub(super) fn is_mv_numeric_var(var: &VariableColumn) -> bool {
    !matches!(var.role, VariableRole::Categorical | VariableRole::Label)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyValidationMode {
    Create,
    UpdateParamsTopLevel,
    UpdateParamsNested,
}

impl KeyValidationMode {
    const fn allow_ui_update_compat(self) -> bool {
        matches!(self, Self::UpdateParamsTopLevel)
    }
}

fn validate_map_keys_for_kind(
    kind: &AnalysisKind,
    map: &Map<String, Value>,
    mode: KeyValidationMode,
    context_label: &str,
) -> Result<(), EngineError> {
    let invalid: Vec<&str> = map.keys().map(String::as_str).filter(|k| !is_key_allowed_for_kind(kind, k, mode)).collect();
    if invalid.is_empty() {
        return Ok(());
    }
    Err(bad_input(format!("unrecognized or inapplicable {context_label}(s) {} for `{}`", invalid.join(", "), kind.derive_auto_title()))
        .with_remediation("Remove parameters that do not apply to the resolved analysis kind or check field spelling.")
        .with_details(json!({ "invalid_keys": invalid, "analysis": kind.derive_auto_title() })))
}

fn is_key_allowed_for_kind(kind: &AnalysisKind, key: &str, mode: KeyValidationMode) -> bool {
    let compat = mode.allow_ui_update_compat();
    let desc_accepts = |k: &str| kind.descriptor().accepts_canonical_param_key(k);
    match kind {
        AnalysisKind::ImportedSnapshot(_) => false,
        AnalysisKind::Transform(_) | AnalysisKind::LinearRegression(_) | AnalysisKind::NonlinearRegression(_) => {
            regression_fit::is_key_allowed_for_regression_fit(kind, key, compat, &desc_accepts)
        }
        AnalysisKind::OutlierDetection(_) | AnalysisKind::PowerAnalysis(_) | AnalysisKind::FrequencyDistribution(_) => {
            descriptive::is_key_allowed_for_descriptive(kind, key, &desc_accepts)
        }
        AnalysisKind::Multivariate(_) | AnalysisKind::Survival(_) => {
            survival_multivariate::is_key_allowed_for_survival_multivariate(kind, key, compat)
        }
        AnalysisKind::TwoGroupComparison(_)
        | AnalysisKind::Contingency(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::NestedComparison(_) => compare_groups::is_key_allowed_for_compare_groups(kind, key, &desc_accepts),
        _ => desc_accepts(key),
    }
}

fn apply_metadata_updates(
    spec: &mut AnalysisSpec,
    title: Option<Option<&str>>,
    confidence_percent: Option<f64>,
    selected_data_sets: Option<&[Value]>,
    p_value_format: Option<&Value>,
    show_significance_stars: Option<bool>,
) -> Result<(), EngineError> {
    if let Some(title_opt) = title {
        match title_opt {
            None => spec.set_custom_title(None)?,
            Some(s) => {
                let custom = if s.trim().is_empty() { None } else { Some(s.to_owned()) };
                spec.set_custom_title(custom)?;
            }
        }
    }
    if let Some(pct) = confidence_percent {
        validate_confidence_percent(pct)?;
        spec.set_confidence_percent(pct)?;
    }
    if let Some(vals) = selected_data_sets {
        let mut indices = Vec::with_capacity(vals.len());
        for v in vals {
            indices.push(parse_usize_json_value(v, "selected_data_sets")?);
        }
        spec.selected_data_sets = indices;
    }
    if let Some(pv_val) = p_value_format {
        spec.p_value_format = parse_p_value_format(pv_val)?;
    }
    if let Some(show) = show_significance_stars {
        spec.show_significance_stars = show;
    }
    Ok(())
}

fn parse_analysis_kind(
    kind_val: Option<&Value>,
    params: &Value,
    extra: &Map<String, Value>,
    domain: AnalysisDomain,
    source_ds: &DataSheet,
    path_policy: &ExternalPathPolicy,
) -> Result<AnalysisKind, EngineError> {
    let mut kind = if let Some(kv) = kind_val
        && kv.is_object()
    {
        deserialize_strict(kv, "/kind")?
    } else {
        let raw_kind = kind_val.and_then(Value::as_str).map(|s| s.trim().to_ascii_lowercase());
        match raw_kind.as_deref() {
            None => infer_default_kind(params, domain, source_ds, path_policy)?,
            Some(name) => resolve_kind_shorthand(name, params, Some(source_ds), path_policy)?,
        }
    };
    apply_kind_patch_and_overrides(&mut kind, params)?;
    validate_map_keys_for_kind(&kind, extra, KeyValidationMode::Create, "parameter")?;
    Ok(kind)
}

fn infer_default_kind(
    params: &Value,
    domain: AnalysisDomain,
    source_ds: &DataSheet,
    path_policy: &ExternalPathPolicy,
) -> Result<AnalysisKind, EngineError> {
    if params.get("equation_id").is_some() || params.get("custom_dsl").is_some() {
        return regression_fit::resolve_fit_shorthand("nonlinear", params, Some(source_ds), path_policy);
    }
    match domain {
        AnalysisDomain::TransformOnly => Ok(regression_fit::default_transform_math()),
        AnalysisDomain::FitOnly => regression_fit::resolve_fit_shorthand("nonlinear", params, Some(source_ds), path_policy),
        AnalysisDomain::StatsOnly | AnalysisDomain::Any => match source_ds.kind() {
            TableKind::Xy => regression_fit::resolve_fit_shorthand("nonlinear", params, Some(source_ds), path_policy),
            TableKind::Column => Ok(AnalysisKind::OneWayAnova(compare_groups::default_one_way_anova(OneWayMethod::OrdinaryAnova))),
            TableKind::Grouped => Ok(AnalysisKind::FactorialAnova(compare_groups::default_factorial_anova(false))),
            TableKind::Contingency => Ok(AnalysisKind::Contingency(ContingencySpec::default())),
            TableKind::Survival => Ok(AnalysisKind::Survival(survival_multivariate::default_km_survival())),
            TableKind::MultipleVariables => Ok(AnalysisKind::Multivariate(survival_multivariate::default_pca())),
            TableKind::Nested => Ok(AnalysisKind::NestedComparison(NestedAnalysisSpec::default())),
            TableKind::PartsOfWhole => Ok(AnalysisKind::DescriptiveStats(DescriptiveSpec::default())),
        },
    }
}

fn resolve_kind_shorthand(
    name: &str,
    params: &Value,
    source_ds: Option<&DataSheet>,
    path_policy: &ExternalPathPolicy,
) -> Result<AnalysisKind, EngineError> {
    if let Some(mut kind) = regression_fit::resolve_transform_shorthand(name) {
        if let AnalysisKind::Transform(TransformAnalysisSpec::Math { ref mut y_transform, .. }) = kind
            && params.get("pharmacology_preset").is_some_and(|v| !v.is_null())
            && params.get("y_transform").is_none()
        {
            *y_transform = None;
        }
        return Ok(kind);
    }
    if let Some(kind) = compare_groups::resolve_two_group_or_anova_shorthand(name, params)? {
        return Ok(kind);
    }
    if let Some(kind) = descriptive::resolve_descriptive_shorthand(name) {
        return Ok(kind);
    }
    if let Some(kind) = compare_groups::resolve_compare_groups_shorthand(name) {
        return Ok(kind);
    }
    if let Some(kind) = survival_multivariate::resolve_survival_multivariate_shorthand(name) {
        return Ok(kind);
    }
    regression_fit::resolve_fit_shorthand(name, params, source_ds, path_policy)
}

fn map_canonical_kind_fields(params: &Value, kind: &AnalysisKind) -> Value {
    if let AnalysisKind::TwoGroupComparison(_) = kind
        && let Some(orig) = params.as_object()
        && let Some(Value::Bool(enable)) = orig.get("bayes_factor")
    {
        let mut out = orig.clone();
        if *enable {
            out.insert(String::from("bayes_factor"), serde_json::json!({ "prior_scale_r": curvebook_stats::two_group::JZS_DEFAULT_PRIOR_SCALE_R }));
        } else {
            out.insert(String::from("bayes_factor"), Value::Null);
        }
        return Value::Object(out);
    }
    let mapping: Option<(&str, &str)> = match kind {
        AnalysisKind::LinearRegression(_) => Some(("deming", "deming_model_ii")),
        AnalysisKind::OutlierDetection(OutlierSpec::Rout { .. }) => Some(("q_percent", "fdr_q_percent")),
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { .. }) => Some(("spearman", "spearman_rank")),
        AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. }) => Some(("k_clusters", "k_means_k")),
        _ => None,
    };
    let Some((canonical_key, struct_field)) = mapping else {
        return params.clone();
    };
    let Some(orig) = params.as_object() else {
        return params.clone();
    };
    let Some(val) = orig.get(canonical_key) else {
        return params.clone();
    };
    let mut out = orig.clone();
    out.remove(canonical_key);
    out.insert(struct_field.to_owned(), val.clone());
    Value::Object(out)
}

/// Keys accepted for an analysis kind that live in custom override handlers rather than direct struct fields on the serialized variant.
const NON_DIRECT_STRUCT_KEYS: &[&str] = &[
    "one_tailed",
    "hypothetical",
    "as_fraction",
    "geisser_greenhouse",
    "yates_continuity",
    "q_percent",
    "fdr_q_percent",
    "alternative_equation_id",
    "band_log_spacing",
    "two_tailed",
    "effect_size",
    "binning",
    "bin_width",
    "output",
    "report_confidence_intervals",
    "alpha",
    "control_column",
    "selected_pairs",
    "deming",
    "spearman",
    "k_clusters",
];

fn is_omitted_optional_field(kind: &AnalysisKind, key: &str) -> bool {
    !NON_DIRECT_STRUCT_KEYS.contains(&key) && is_key_allowed_for_kind(kind, key, KeyValidationMode::Create)
}

/// Return `true` when `key` is an optional or vector integer field on `kind` whose JSON value
/// should accept whole-number floats (e.g. `5.0`) via [`coerce_whole_int_value`].
///
/// Non-`Option` integer fields are detected automatically from the serialized JSON value in
/// [`patch_analysis_kind_fields`], so this per-variant match only covers `Option<usize>` /
/// `Option<u64>` / `Vec<usize>` fields and avoids cross-variant name collisions (e.g.
/// `PowerAnalysis::sample_size: Option<f64>` vs `Transform::RandomSample::sample_size: usize`).
fn field_expects_whole_int(kind: &AnalysisKind, key: &str) -> bool {
    match kind {
        AnalysisKind::LinearRegression(_) => matches!(key, "plot_segments" | "mv_x_columns" | "mv_y_columns"),
        AnalysisKind::NonlinearRegression(_) => matches!(key, "plot_segments" | "mv_y_column" | "output_significant_digits"),
        AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_) | AnalysisKind::NestedComparison(_) => {
            matches!(key, "mv_group_column" | "mv_response_column" | "permutation_count" | "permutation_seed")
        }
        AnalysisKind::FactorialAnova(_) => {
            matches!(key, "mv_group_columns" | "mv_response_column" | "control_factor" | "permutation_count" | "permutation_seed")
        }
        AnalysisKind::Ancova(_) => {
            matches!(key, "mv_group_column" | "mv_response_column" | "covariate_columns" | "permutation_count" | "permutation_seed")
        }
        AnalysisKind::DescriptiveStats(_) => matches!(key, "significant_digits"),
        AnalysisKind::Contingency(_) => {
            matches!(
                key,
                "nnt_treatment_row"
                    | "nnt_outcome_column"
                    | "contingency_count_column"
                    | "exposure_column"
                    | "outcome_column"
                    | "stratum_column"
                    | "count_column"
            )
        }
        AnalysisKind::Survival(_) => {
            matches!(key, "mv_time_column" | "mv_status_column" | "mv_status_columns" | "mv_group_column" | "covariate_columns")
        }
        AnalysisKind::CompetingRisks(_) => matches!(key, "time_column" | "status_column" | "group_column"),
        AnalysisKind::RocCurve(_) => matches!(key, "column_a" | "column_b"),
        AnalysisKind::GeneralizedLinearModel(_) => matches!(key, "predictor_columns" | "response_columns"),
        AnalysisKind::Multivariate(_) => {
            matches!(key, "parallel_analysis_seed" | "pcr_outcome_column" | "k_means_k" | "k_sweep_max" | "predictor_columns")
        }
        AnalysisKind::FitSplineLowess(_) => matches!(key, "smoothing_knots"),
        AnalysisKind::Transform(_) => {
            matches!(key, "column" | "stratify_column" | "seed" | "baseline_columns" | "subject_column" | "row_title_column")
        }
        AnalysisKind::PowerAnalysis(_) => matches!(key, "num_groups"),
        AnalysisKind::BlandAltman(_) | AnalysisKind::FrequencyDistribution(_) => matches!(key, "column"),
        _ => false,
    }
}

fn coerce_whole_int_value(val: &Value, key: &str) -> Result<Value, EngineError> {
    if let Value::Array(items) = val {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.push(Value::Number(parse_u64_json_value(item, key)?.into()));
        }
        return Ok(Value::Array(out));
    }
    Ok(Value::Number(parse_u64_json_value(val, key)?.into()))
}

pub(super) fn apply_enum_field<T: serde::de::DeserializeOwned>(
    params: &Value,
    key: &str,
    target: &mut T,
    field_desc: &str,
) -> Result<(), EngineError> {
    if let Some(val) = params.get(key)
        && !val.is_null()
    {
        *target = if val.is_object() { deserialize_strict(val, "")? } else { parse_serde_enum(val, field_desc)? };
    }
    Ok(())
}

pub(super) fn apply_opt_enum_field<T: serde::de::DeserializeOwned>(
    params: &Value,
    key: &str,
    target: &mut Option<T>,
    field_desc: &str,
) -> Result<(), EngineError> {
    if let Some(val) = params.get(key) {
        *target = if val.is_null() {
            None
        } else if val.is_object() {
            Some(deserialize_strict(val, "")?)
        } else {
            Some(parse_serde_enum(val, field_desc)?)
        };
    }
    Ok(())
}

fn apply_kind_patch_and_overrides(kind: &mut AnalysisKind, params: &Value) -> Result<(), EngineError> {
    let normalized = map_canonical_kind_fields(params, kind);
    patch_analysis_kind_fields(kind, &normalized)?;
    apply_custom_kind_overrides(kind, &normalized)?;
    Ok(())
}

fn apply_custom_kind_overrides(kind: &mut AnalysisKind, norm: &Value) -> Result<(), EngineError> {
    match kind {
        AnalysisKind::LinearRegression(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::CurveCalculus(_)
        | AnalysisKind::Transform(_)
        | AnalysisKind::NonlinearRegression(_) => regression_fit::apply_regression_fit_overrides(kind, norm),
        AnalysisKind::TwoGroupComparison(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::NestedComparison(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::Contingency(_) => compare_groups::apply_compare_groups_overrides(kind, norm),
        AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::PValueStack(_)
        | AnalysisKind::RowStatistics(_)
        | AnalysisKind::FractionOfTotal(_)
        | AnalysisKind::PowerAnalysis(_)
        | AnalysisKind::FrequencyDistribution(_) => descriptive::apply_descriptive_overrides(kind, norm),
        AnalysisKind::Survival(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::Multivariate(_)
        | AnalysisKind::CompetingRisks(_) => survival_multivariate::apply_survival_multivariate_overrides(kind, norm),
        _ => Ok(()),
    }
}

pub(crate) fn norm_alnum_lower(raw: &str) -> String {
    raw.trim().chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

const CUSTOM_HANDLED_PATCH_KEYS: &[&str] = &[
    "method",
    "alternative",
    "multiplicity",
    "tie_method",
    "reference_levels",
    "weighting",
    "weighting_source",
    "outlier_handling",
    "replicate_fit_mode",
    "convergence_strictness",
    "repeated_measures",
    "residual_covariance",
    "df_method",
    "distance",
    "linkage",
    "family",
    "solve_target",
    "comparison",
    "comparison_question",
    "comparison_method",
    "parameter_contrasts",
    "identifiability_mode",
    "fit_flag_rules",
    "parameter_rules",
    "x_range_filter",
    "y_range_filter",
    "expected_proportions",
    "x_transform",
    "y_transform",
    "error_propagation",
    "zero_anchor",
    "hundred_anchor",
    "operation",
    "parameters",
    "target_archetype",
    "derived_columns",
    "roles",
    "baseline",
    "summary",
    "denominator",
    "ci_method",
    "lognormal_mode",
    "sphericity_correction",
    "reml_zero_variance_policy",
    "comparison_family_mode",
    "treat_other_as",
    "dispersion_mode",
    "retention_rule",
    "kmeans_algorithm",
    "cluster_direction",
    "survival_method",
    "pharmacology_preset",
    "asymmetric_ci_policy",
    "baseline_kind",
    "ss_type",
];

fn target_kind_map_mut(current_json: &mut Value) -> Option<&mut serde_json::Map<String, Value>> {
    let Value::Object(variant_map) = current_json else {
        return None;
    };
    if variant_map.len() != 1 {
        return None;
    }
    let (outer_key, inner) = variant_map.iter_mut().next()?;
    let Value::Object(inner_map) = inner else {
        return None;
    };
    let is_nested = matches!(outer_key.as_str(), "Transform" | "OutlierDetection" | "Survival" | "Multivariate")
        && inner_map.len() == 1
        && matches!(inner_map.values().next(), Some(Value::Object(_)));
    if is_nested {
        match inner_map.iter_mut().next() {
            Some((_, Value::Object(nested_map))) => Some(nested_map),
            _ => None,
        }
    } else {
        Some(inner_map)
    }
}

fn patch_analysis_kind_fields(kind: &mut AnalysisKind, patch: &Value) -> Result<(), EngineError> {
    let Value::Object(patch_map) = patch else {
        return Ok(());
    };
    let mut current_json = serde_json::to_value(&*kind)
        .map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("failed serializing analysis kind: {err}")))?;
    let mut patched_any = false;
    let mut null_candidates: Vec<String> = Vec::new();
    if let Some(target_map) = target_kind_map_mut(&mut current_json) {
        for (k, v) in patch_map {
            let ks = k.as_str();
            if CUSTOM_HANDLED_PATCH_KEYS.contains(&ks) {
                continue;
            }
            if !target_map.contains_key(ks) && !is_omitted_optional_field(kind, ks) {
                continue;
            }
            if v.is_null() {
                match target_map.get(ks) {
                    None | Some(Value::Null) => continue,
                    Some(cur) if cur.as_u64().is_some() && !field_expects_whole_int(kind, ks) => {
                        return Err(bad_input(format!("`{ks}` must be a non-negative integer")));
                    }
                    Some(_) => {
                        null_candidates.push(k.clone());
                        continue;
                    }
                }
            }
            let expects_int = target_map.get(ks).is_some_and(|cur| cur.as_u64().is_some()) || field_expects_whole_int(kind, ks);
            let coerced = if expects_int { coerce_whole_int_value(v, ks)? } else { v.clone() };
            target_map.insert(k.clone(), coerced);
            patched_any = true;
        }
    }
    for key in null_candidates {
        let mut probe = current_json.clone();
        if let Some(target_map) = target_kind_map_mut(&mut probe) {
            target_map.insert(key, Value::Null);
        }
        if serde_json::from_value::<AnalysisKind>(probe.clone()).is_ok() {
            current_json = probe;
            patched_any = true;
        }
    }
    if patched_any {
        let updated: AnalysisKind =
            serde_json::from_value(current_json).map_err(|err| bad_input(format!("invalid analysis parameter patch: {err}")))?;
        *kind = updated;
    }
    Ok(())
}

fn parse_p_value_format(val: &Value) -> Result<PValueFormat, EngineError> {
    if let Ok(pv) = serde_json::from_value::<PValueFormat>(val.clone()) {
        return Ok(pv);
    }
    match val.as_str().map(str::to_ascii_lowercase).as_deref() {
        Some("four_decimal" | "numeric" | "digits" | "decimal") => Ok(PValueFormat::FourDecimal),
        Some("apa") => Ok(PValueFormat::Apa),
        Some("nejm") => Ok(PValueFormat::Nejm),
        Some("scientific") => Ok(PValueFormat::new_custom(4, Some(1.0))),
        _ => Err(bad_input("invalid `p_value_format`")),
    }
}

fn opt_field_checked<'a, T>(
    params: &'a Value,
    key: &str,
    expected: &str,
    extract: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, EngineError> {
    let Some(val) = params.get(key) else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    extract(val).map(Some).ok_or_else(|| bad_input(format!("`{key}` must be {expected} or null")))
}

pub(super) fn opt_str_checked<'a>(params: &'a Value, key: &str) -> Result<Option<&'a str>, EngineError> {
    opt_field_checked(params, key, "a string", Value::as_str)
}

pub(super) fn opt_bool_checked(params: &Value, key: &str) -> Result<Option<bool>, EngineError> {
    opt_field_checked(params, key, "a boolean", Value::as_bool)
}

pub(super) fn opt_f64_checked(params: &Value, key: &str) -> Result<Option<f64>, EngineError> {
    opt_field_checked(params, key, "finite number", json_finite_f64)
}

pub(super) fn apply_bool_opt_checked(params: &Value, key: &str, target: &mut bool) -> Result<(), EngineError> {
    if let Some(b) = opt_bool_checked(params, key)? {
        *target = b;
    }
    Ok(())
}

pub(super) fn apply_usize_field(params: &Value, key: &str, target: &mut usize) -> Result<(), EngineError> {
    let Some(v) = params.get(key) else {
        return Ok(());
    };
    if v.is_null() {
        return Err(bad_input(format!("`{key}` must be a non-negative integer")));
    }
    *target = parse_usize_json_value(v, key)?;
    Ok(())
}
