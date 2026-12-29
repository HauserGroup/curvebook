//! Analysis spec construction, shorthand resolution, field patching, and semantic validation.

use std::collections::HashSet;

use curvebook_doc::{
    AnalysisDomainKind, AnalysisKind, AnalysisSpec, ContingencySpec, DataSheet, DescriptiveSpec, ErrorCode, MultivariateSpec, NestedAnalysisSpec,
    OutlierSpec, ProjectDocument, StudyIntent, SurvivalAnalysisSpec, TableArchetype, TableKind, TransformAnalysisSpec, VariableColumn, VariableRole,
};
use curvebook_math::PValueFormat;
use serde_json::{Map, Value, json};

use crate::cmd::helpers::{bad_input, next_unique_sheet_id, parse_serde_enum, parse_sheet_id, require_analyzable_data_sheet};
use crate::cmd::params::{deserialize_strict, json_finite_f64};
use crate::{EngineError, ExternalPathPolicy};

use super::column_roles::{NamedColumns, assign_columns_from_selection};
use super::{
    AnalysisDomain, CommonAnalysisMetadata, RunAnalysisParams, compare_groups, descriptive, insert_common_metadata_into_map, parse_u64_json_value,
    parse_usize_json_value, regression_fit, survival_multivariate,
};

pub(super) fn try_raw_analysis_spec(
    doc: &ProjectDocument,
    parsed: &RunAnalysisParams,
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
        if !parsed.kind.as_ref().is_some_and(Value::is_object) {
            // Note: raw `spec` path preserves saved/explicit specs untouched (`SP4.3`).
        }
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

pub(super) fn build_analysis_spec(
    doc: &ProjectDocument,
    path_policy: &ExternalPathPolicy,
    parsed: &RunAnalysisParams,
    combined: &Value,
    domain: AnalysisDomain,
) -> Result<AnalysisSpec, EngineError> {
    let (mut spec, apply_km_mult_default) = if let Some(spec) = try_raw_analysis_spec(doc, parsed, domain)? {
        (spec, false)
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

        let kind_is_explicit_object = parsed.kind.as_ref().is_some_and(Value::is_object);
        let explicit_multiplicity = has_explicit_multiplicity_param(combined);
        let kind = parse_analysis_kind(parsed.kind.as_ref(), combined, &parsed.extra, domain, source_ds, path_policy)?;
        validate_domain_and_compat(&kind, domain, table_kind)?;

        let mut spec = AnalysisSpec::new(id, source_sheet_id, kind)?;
        apply_metadata_updates(
            &mut spec,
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
        if !parsed.kind.as_ref().is_some_and(Value::is_object) {
            compare_groups::apply_new_one_sample_multiplicity_default(&mut spec, source_ds, combined);
        }
        let explicit_conf = parsed.confidence_percent.is_some();
        let explicit_alpha = has_explicit_alpha_param(combined) || (!explicit_conf && kind_object_has_multiplicity_threshold(combined));
        sync_multiplicity_and_confidence(&mut spec, explicit_conf, explicit_alpha)?;
        (spec, !kind_is_explicit_object && !explicit_multiplicity)
    };

    if let Some(source_ds) = spec.source_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) {
        validate_selected_data_sets_for_sheet(source_ds, &spec)?;
        assign_columns_from_selection(source_ds, &mut spec, NamedColumns::new(combined, None))?;
    }
    let explicit_empty_selection = parsed.selected_data_sets.as_ref().is_some_and(Vec::is_empty);
    finalize_built_analysis_spec(doc, &mut spec, explicit_empty_selection, apply_km_mult_default)?;
    Ok(spec)
}

pub(crate) fn validate_and_resolve_spec_for_sheet(
    source_ds: &DataSheet,
    spec: &mut AnalysisSpec,
    persist_mv_defaults: Option<bool>,
) -> Result<(), EngineError> {
    validate_and_resolve_spec_for_sheet_with_km_default(source_ds, spec, persist_mv_defaults, false)
}

pub(super) fn validate_and_resolve_spec_for_sheet_with_km_default(
    source_ds: &DataSheet,
    spec: &mut AnalysisSpec,
    persist_mv_defaults: Option<bool>,
    apply_km_mult_default: bool,
) -> Result<(), EngineError> {
    validate_selected_data_sets_for_sheet(source_ds, spec)?;
    if let Some(explicit_empty_selection) = persist_mv_defaults {
        persist_default_mv_columns(source_ds, spec, explicit_empty_selection);
    }
    if apply_km_mult_default {
        survival_multivariate::apply_default_km_multiplicity_for_sheet(source_ds, &spec.selected_data_sets, &mut spec.kind);
    }
    compare_groups::validate_two_group_selected_columns(source_ds, spec)?;
    regression_fit::validate_and_canonicalize_select_roles(source_ds, spec)?;
    descriptive::resolve_xy_bland_altman_mode(source_ds, spec);
    validate_analysis_spec_semantics(spec)?;
    descriptive::validate_bootstrap_sheet_compatibility(source_ds, spec)?;
    validate_xy_analysis_spec(source_ds, spec)?;
    compare_groups::validate_multiple_row_tests_spec(source_ds, spec)
}

pub(super) fn finalize_built_analysis_spec(
    doc: &ProjectDocument,
    spec: &mut AnalysisSpec,
    explicit_empty_selection: bool,
    apply_km_mult_default: bool,
) -> Result<(), EngineError> {
    validate_confidence_percent(spec.confidence_level.percent())?;
    let spec_src = spec.source_sheet_id.as_ref().ok_or_else(|| bad_input("`source_sheet_id` is required when creating a computed analysis"))?;
    let source_ds = require_analyzable_data_sheet(doc, spec_src)?;
    validate_and_resolve_spec_for_sheet_with_km_default(source_ds, spec, Some(explicit_empty_selection), apply_km_mult_default)
}

pub(super) fn has_explicit_multiplicity_param(val: &Value) -> bool {
    val.get("multiplicity").is_some_and(|v| !v.is_null())
}

pub(super) fn has_explicit_alpha_param(val: &Value) -> bool {
    val.get("alpha").is_some_and(|v| !v.is_null())
        || val.get("multiplicity").and_then(Value::as_object).is_some_and(|m| m.get("threshold").is_some_and(|t| !t.is_null()))
}

pub(super) fn kind_object_has_multiplicity_threshold(val: &Value) -> bool {
    let Some(kind_obj) = val.get("kind").and_then(Value::as_object) else {
        return false;
    };
    kind_obj.values().any(|inner| {
        let Some(obj) = inner.as_object() else {
            return false;
        };
        if obj.get("multiplicity").and_then(Value::as_object).is_some_and(|m| m.get("threshold").is_some_and(|t| !t.is_null())) {
            return true;
        }
        obj.values().any(|sub| {
            sub.as_object()
                .and_then(|s| s.get("multiplicity"))
                .and_then(Value::as_object)
                .is_some_and(|m| m.get("threshold").is_some_and(|t| !t.is_null()))
        })
    })
}

pub(super) fn kind_multiplicity_threshold(kind: &AnalysisKind) -> Option<f64> {
    match kind {
        AnalysisKind::TwoGroupComparison(s) if s.method.is_one_sample() => Some(s.multiplicity.threshold),
        AnalysisKind::OneWayAnova(s) => Some(s.multiplicity.threshold),
        AnalysisKind::Ancova(s) => Some(s.multiplicity.threshold),
        AnalysisKind::FactorialAnova(s) => Some(s.multiplicity.threshold),
        AnalysisKind::NestedComparison(s) => Some(s.multiplicity.threshold),
        AnalysisKind::MultipleRowTTests(s) => Some(s.multiplicity.threshold),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => Some(multiplicity.threshold),
        _ => None,
    }
}

fn kind_multiplicity_mut(kind: &mut AnalysisKind) -> Option<&mut curvebook_doc::MultiplicitySpec> {
    match kind {
        AnalysisKind::TwoGroupComparison(s) if s.method.is_one_sample() => Some(&mut s.multiplicity),
        AnalysisKind::OneWayAnova(s) => Some(&mut s.multiplicity),
        AnalysisKind::Ancova(s) => Some(&mut s.multiplicity),
        AnalysisKind::FactorialAnova(s) => Some(&mut s.multiplicity),
        AnalysisKind::NestedComparison(s) => Some(&mut s.multiplicity),
        AnalysisKind::MultipleRowTTests(s) => Some(&mut s.multiplicity),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => Some(multiplicity),
        _ => None,
    }
}

pub(super) fn sync_multiplicity_and_confidence(spec: &mut AnalysisSpec, explicit_conf: bool, explicit_alpha: bool) -> Result<(), EngineError> {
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

pub(super) fn domain_prefix(domain: AnalysisDomain) -> &'static str {
    match domain {
        AnalysisDomain::TransformOnly => AnalysisDomainKind::Transform.default_sheet_prefix(),
        AnalysisDomain::StatsOnly => AnalysisDomainKind::Stats.default_sheet_prefix(),
        AnalysisDomain::FitOnly => AnalysisDomainKind::Fit.default_sheet_prefix(),
        AnalysisDomain::Any => "res",
    }
}

pub(super) fn validate_domain_and_compat(kind: &AnalysisKind, domain: AnalysisDomain, table_kind: TableKind) -> Result<(), EngineError> {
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
    if let AnalysisKind::BlandAltman(ba) = &spec.kind {
        return descriptive::validate_bland_altman_for_sheet(ds, ba);
    }
    let TableArchetype::Xy(xy) = &ds.archetype else {
        return Ok(());
    };
    if xy.data_sets.is_empty() {
        return Ok(());
    }
    match &spec.kind {
        AnalysisKind::GeneralizedLinearModel(glm) => survival_multivariate::validate_xy_glm_params(xy, &spec.selected_data_sets, glm),
        _ => Ok(()),
    }
}

pub(super) fn validate_confidence_percent(pct: f64) -> Result<(), EngineError> {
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

pub(super) fn reject_extra_keys_without_creation(parsed: &RunAnalysisParams) -> Result<(), EngineError> {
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
        || parsed.experimental_unit.is_some()
        || parsed.target_estimand.is_some()
        || parsed.study_intent.is_some()
        || parsed.create_graph.is_some()
        || parsed.graph_sheet_id.is_some()
    {
        return Err(bad_input(
            "analysis configuration options require `source_sheet_id` and `kind` (use `analysis.updateParams` to modify an existing sheet)",
        ));
    }
    Ok(())
}

pub(super) fn extract_clean_patch_map(spec: &mut AnalysisSpec, params_val: Option<&Value>) -> Result<Option<Map<String, Value>>, EngineError> {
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
        apply_metadata_updates(spec, &CommonAnalysisMetadata { confidence_percent: Some(pct), ..Default::default() })?;
    }
    if let Some(title_val) = cleaned.remove("title") {
        let title_opt = match title_val {
            Value::Null => None,
            Value::String(s) => Some(s),
            _ => return Err(bad_input("`title` must be a string or null")),
        };
        apply_metadata_updates(spec, &CommonAnalysisMetadata { title: Some(&title_opt), ..Default::default() })?;
    }
    if let Some(sel_val) = cleaned.remove("selected_data_sets") {
        let Value::Array(arr) = sel_val else {
            return Err(bad_input("`selected_data_sets` must be an array of dataset indices"));
        };
        apply_metadata_updates(spec, &CommonAnalysisMetadata { selected_data_sets: Some(&arr), ..Default::default() })?;
    }
    if let Some(pv_val) = cleaned.remove("p_value_format") {
        apply_metadata_updates(spec, &CommonAnalysisMetadata { p_value_format: Some(&pv_val), ..Default::default() })?;
    }
    if let Some(stars_val) = cleaned.remove("show_significance_stars") {
        let show = stars_val.as_bool().ok_or_else(|| bad_input("`show_significance_stars` must be a boolean"))?;
        apply_metadata_updates(spec, &CommonAnalysisMetadata { show_significance_stars: Some(show), ..Default::default() })?;
    }
    if let Some(unit_val) = cleaned.remove("experimental_unit") {
        let unit_opt = match unit_val {
            Value::Null => None,
            Value::String(s) => Some(s),
            _ => return Err(bad_input("`experimental_unit` must be a string or null")),
        };
        apply_metadata_updates(spec, &CommonAnalysisMetadata { experimental_unit: Some(&unit_opt), ..Default::default() })?;
    }
    if let Some(est_val) = cleaned.remove("target_estimand") {
        let est_opt = match est_val {
            Value::Null => None,
            Value::String(s) => Some(s),
            _ => return Err(bad_input("`target_estimand` must be a string or null")),
        };
        apply_metadata_updates(spec, &CommonAnalysisMetadata { target_estimand: Some(&est_opt), ..Default::default() })?;
    }
    if let Some(intent_val) = cleaned.remove("study_intent") {
        let intent_opt = match intent_val {
            Value::Null => None,
            other => Some(parse_serde_enum::<StudyIntent>(&other, "study_intent")?),
        };
        apply_metadata_updates(spec, &CommonAnalysisMetadata { study_intent: Some(&intent_opt), ..Default::default() })?;
    }
    Ok(Some(cleaned))
}

pub(super) fn validate_selected_data_sets_for_sheet(source_ds: &DataSheet, spec: &AnalysisSpec) -> Result<(), EngineError> {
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
pub(super) fn validate_analysis_spec_semantics(spec: &AnalysisSpec) -> Result<(), EngineError> {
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

pub(super) fn persist_default_mv_columns(source_ds: &DataSheet, spec: &mut AnalysisSpec, explicit_empty_selection: bool) {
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
        AnalysisKind::Survival(surv) => survival_multivariate::persist_mv_km_defaults(mv, &spec.selected_data_sets, surv),
        AnalysisKind::Manova(manova) => survival_multivariate::persist_mv_manova_defaults(mv, &spec.selected_data_sets, manova),
        AnalysisKind::CochranMantelHaenszel(cmh) => survival_multivariate::persist_mv_cmh_defaults(mv, cmh),
        AnalysisKind::CompetingRisks(cr) => survival_multivariate::persist_mv_competing_risks_defaults(mv, &spec.selected_data_sets, cr),
        other if other.descriptor().auto_selects_mv_numeric_columns && spec.selected_data_sets.is_empty() => {
            let numeric_cols: Vec<usize> = mv.variables.iter().enumerate().filter(|(_, v)| is_mv_numeric_var(v)).map(|(i, _)| i).collect();
            if !numeric_cols.is_empty() {
                spec.selected_data_sets = numeric_cols;
            }
        }
        // These read the selection as given, or name their columns themselves (`column_roles`).
        AnalysisKind::Transform(_)
        | AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::OutlierDetection(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::NestedComparison(_)
        | AnalysisKind::Contingency(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::PowerAnalysis(_)
        | AnalysisKind::SimpleLogisticRegression(_)
        | AnalysisKind::LeveneTest(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::ImportedSnapshot(_)
        | AnalysisKind::RowStatistics(_)
        | AnalysisKind::FractionOfTotal(_)
        | AnalysisKind::CurveCalculus(_)
        | AnalysisKind::MonteCarloSimulation(_)
        | AnalysisKind::FrequencyDistribution(_)
        | AnalysisKind::BlandAltman(_)
        | AnalysisKind::PassingBablok(_)
        | AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::PValueStack(_) => {}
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

pub(super) fn validate_map_keys_for_kind(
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

pub(super) fn apply_metadata_updates(spec: &mut AnalysisSpec, meta: &CommonAnalysisMetadata<'_>) -> Result<(), EngineError> {
    if let Some(title_opt) = meta.title {
        match title_opt {
            None => spec.set_custom_title(None)?,
            Some(s) => {
                let custom = if s.trim().is_empty() { None } else { Some(s.clone()) };
                spec.set_custom_title(custom)?;
            }
        }
    }
    if let Some(pct) = meta.confidence_percent {
        validate_confidence_percent(pct)?;
        spec.set_confidence_percent(pct)?;
    }
    if let Some(vals) = meta.selected_data_sets {
        let mut indices = Vec::with_capacity(vals.len());
        for v in vals {
            indices.push(parse_usize_json_value(v, "selected_data_sets")?);
        }
        spec.selected_data_sets = indices;
    }
    if let Some(pv_val) = meta.p_value_format {
        spec.p_value_format = parse_p_value_format(pv_val)?;
    }
    if let Some(show) = meta.show_significance_stars {
        spec.show_significance_stars = show;
    }
    if let Some(unit_opt) = meta.experimental_unit {
        spec.set_experimental_unit(unit_opt.clone())?;
    }
    if let Some(est_opt) = meta.target_estimand {
        spec.set_target_estimand(est_opt.clone())?;
    }
    if let Some(intent_opt) = meta.study_intent {
        spec.set_study_intent(*intent_opt);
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
    let kind_is_explicit_object = kind_val.is_some_and(Value::is_object);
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
    if !kind_is_explicit_object {
        let is_given = |key: &str| params.get(key).is_some_and(|v| !v.is_null());
        let given = compare_groups::GivenRmSettings {
            new_analysis: true,
            sphericity: is_given("sphericity_correction"),
            reml: is_given("mixed_effects_reml"),
        };
        compare_groups::apply_factorial_rm_defaults(&mut kind, None, given);
    }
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
        AnalysisDomain::TransformOnly => Ok(regression_fit::default_transform_math(params)),
        AnalysisDomain::FitOnly => regression_fit::resolve_fit_shorthand("nonlinear", params, Some(source_ds), path_policy),
        AnalysisDomain::StatsOnly | AnalysisDomain::Any => match source_ds.kind() {
            TableKind::Xy => regression_fit::resolve_fit_shorthand("nonlinear", params, Some(source_ds), path_policy),
            TableKind::Column => Ok(match &source_ds.archetype {
                curvebook_doc::TableArchetype::Column(col) => compare_groups::default_column_kind(col),
                _ => AnalysisKind::OneWayAnova(curvebook_doc::OneWayAnovaSpec::default()),
            }),
            TableKind::Grouped => Ok(AnalysisKind::FactorialAnova(compare_groups::default_factorial_anova(false))),
            TableKind::Contingency => Ok(AnalysisKind::Contingency(ContingencySpec::default())),
            TableKind::Survival => Ok(AnalysisKind::Survival(survival_multivariate::default_km_survival())),
            TableKind::MultipleVariables => Ok(AnalysisKind::Multivariate(survival_multivariate::default_pca())),
            TableKind::Nested => Ok(AnalysisKind::NestedComparison(NestedAnalysisSpec::default())),
            TableKind::PartsOfWhole => Ok(AnalysisKind::DescriptiveStats(DescriptiveSpec::for_new_analysis())),
        },
    }
}

pub(super) fn resolve_kind_shorthand(
    name: &str,
    params: &Value,
    source_ds: Option<&DataSheet>,
    path_policy: &ExternalPathPolicy,
) -> Result<AnalysisKind, EngineError> {
    if let Some(mut kind) = regression_fit::resolve_transform_shorthand(name, params) {
        if let AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { ref mut seed, .. }) = kind
            && params.get("seed").is_none_or(Value::is_null)
        {
            *seed = curvebook_platform::random_js_safe_seed()
                .map_err(|err| EngineError::with_code(ErrorCode::IoError, format!("failed to generate random sample seed: {err}")))?;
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
    if NON_DIRECT_STRUCT_KEYS.contains(&key) {
        return false;
    }
    is_key_allowed_for_kind(kind, key, KeyValidationMode::Create)
        || matches!(
            (kind, key),
            (AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }), "rmst_horizon")
                | (AnalysisKind::TwoGroupComparison(_), "permutation_count" | "permutation_seed")
        )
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
        AnalysisKind::SimpleLogisticRegression(_) => matches!(key, "plot_segments"),
        AnalysisKind::NonlinearRegression(_) => matches!(key, "plot_segments" | "mv_y_column" | "output_significant_digits"),
        AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_) | AnalysisKind::NestedComparison(_) => {
            matches!(key, "mv_group_column" | "mv_response_column" | "permutation_count" | "permutation_seed")
        }
        AnalysisKind::FactorialAnova(_) => {
            matches!(
                key,
                "mv_group_columns" | "mv_response_column" | "control_factor" | "all_pairs_factor" | "permutation_count" | "permutation_seed"
            )
        }
        AnalysisKind::Ancova(_) => {
            matches!(key, "mv_group_column" | "mv_response_column" | "covariate_columns" | "permutation_count" | "permutation_seed")
        }
        AnalysisKind::Manova(_) => matches!(key, "group_column" | "response_columns"),
        AnalysisKind::DescriptiveStats(_) => matches!(key, "significant_digits"),
        AnalysisKind::Contingency(_) => {
            matches!(key, "nnt_treatment_row" | "nnt_outcome_column" | "contingency_count_column")
        }
        AnalysisKind::CochranMantelHaenszel(_) => {
            matches!(key, "exposure_column" | "outcome_column" | "stratum_column" | "count_column")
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
        AnalysisKind::BlandAltman(_) => matches!(key, "column" | "xy_y_column"),
        AnalysisKind::FrequencyDistribution(_) => matches!(key, "column"),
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

pub(super) fn apply_kind_patch_and_overrides(kind: &mut AnalysisKind, params: &Value) -> Result<(), EngineError> {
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
    "replicate_mode",
    "summary",
    "denominator",
    "ci_method",
    "diagnostic_ci_method",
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

pub(super) fn parse_p_value_format(val: &Value) -> Result<PValueFormat, EngineError> {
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
