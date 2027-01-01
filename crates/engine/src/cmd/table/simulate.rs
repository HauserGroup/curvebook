//! Simulation, randomization, and random sampling table commands (`table.simulateXy`,
//! `table.randomizeGroups`, `table.randomSampleRows`, `table.simulateDistributions`).

use std::collections::BTreeMap;

use curvebook_doc::{
    ConstantValue, DataSheet, GraphAnnotation, GraphSheet, InfoSheet, InternalLinkKind, LinkSource, ProjectDocument, SheetId, SimulationNoise,
    validate_rows,
};
use curvebook_transform::{
    AllocationScheme, DistributionSimulationConfig, GroupAllocationWeight, RowSampleConfig, SimulatedColumnSpec, SimulatedDistribution,
    SubjectRandomizationConfig, XySimulationSpec, random_sample_rows_with_population, randomize_subjects_to_groups, simulate_distribution_columns,
    simulate_xy_sheet_with_report,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::Ctx;
use super::super::helpers::{
    bad_input, link_data_sheet_to_info, next_unique_sheet_id, parse_sheet_id, require_analyzable_data_sheet, require_info_sheet_mut,
    require_unfrozen_data_sheet_mut, sheet_id_exists,
};
use super::super::project::recalculate_dirty_with_links_and_warnings;
use super::validate_project_cell_budget_after_change;
use crate::{CommandOutcome, EngineError, ErrorCode};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SimParamObj {
    pub name: String,
    pub value: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SimParamArrayItem {
    Scalar(f64),
    Pair(String, f64),
    Obj(SimParamObj),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SimParametersInput {
    Map(BTreeMap<String, f64>),
    List(Vec<SimParamArrayItem>),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SimulateXyParams {
    /// Optional destination data sheet ID.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Simulated sheet title (default `Simulated XY`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// PRNG seed (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Number of simulated X rows (default 12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_count: Option<usize>,
    /// Number of replicate Y subcolumns (default 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicates: Option<usize>,
    /// Minimum X value (default 0.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_min: Option<f64>,
    /// Maximum X value (default 10.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_max: Option<f64>,
    /// Model equation ID (default `hill_4pl`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equation_id: Option<String>,
    /// Simulation equation parameters as `{ Name: value }` map or array.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<SimParametersInput>,
    /// Noise model: none, gaussian, relative_percent/cv, or poisson (default gaussian).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise_kind: Option<String>,
    /// Gaussian SD noise level (default 0.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise_sd: Option<f64>,
    /// Relative CV% noise level (default 0.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cv_percent: Option<f64>,
    /// Auto-create linked InfoSheet for new simulated table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_info: Option<bool>,
    /// Optional GraphSheet ID to create for new simulated table.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_sheet_id: Option<String>,
}

fn resolve_simulation_parameters(raw: Option<SimParametersInput>) -> Result<Vec<(String, f64)>, EngineError> {
    let Some(input) = raw else {
        return Ok(Vec::new());
    };
    let default_names = ["Bottom", "Top", "LogEC50", "HillSlope", "S", "K", "Span", "Rate", "Slope", "Intercept"];
    let pairs: Vec<(String, f64)> = match input {
        SimParametersInput::Map(map) => map.into_iter().collect(),
        SimParametersInput::List(items) => items
            .into_iter()
            .enumerate()
            .map(|(idx, item)| match item {
                SimParamArrayItem::Scalar(num) => (default_names.get(idx).copied().unwrap_or("Param").to_owned(), num),
                SimParamArrayItem::Pair(name, num) => (name, num),
                SimParamArrayItem::Obj(o) => (o.name, o.value),
            })
            .collect(),
    };
    for (_, val) in &pairs {
        if !val.is_finite() {
            return Err(bad_input("simulation parameter value must be finite"));
        }
    }
    Ok(pairs)
}

fn resolve_simulation_noise(noise_kind: Option<&str>, noise_sd: Option<f64>, cv_percent: Option<f64>) -> Result<SimulationNoise, EngineError> {
    let kind = noise_kind.unwrap_or("gaussian");
    let norm: String = kind.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    match norm.as_str() {
        "none" | "zero" => {
            if noise_sd.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr("/noise_sd", format!("`noise_sd` is not applicable when `noise_kind` is `{kind}`")));
            }
            if cv_percent.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    "/cv_percent",
                    format!("`cv_percent` is not applicable when `noise_kind` is `{kind}`"),
                ));
            }
            Ok(SimulationNoise::None)
        }
        "gaussian" | "normal" => {
            if cv_percent.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    "/cv_percent",
                    "`cv_percent` applies only to `relative_percent` / `cv` noise, not `gaussian`",
                ));
            }
            Ok(SimulationNoise::Gaussian { sd: noise_sd.unwrap_or(0.0) })
        }
        "relative" | "relativepercent" | "cv" => {
            if cv_percent.is_some() && noise_sd.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr("/noise_sd", "cannot specify both `cv_percent` and `noise_sd` for relative/CV noise"));
            }
            Ok(SimulationNoise::RelativePercent { cv_percent: cv_percent.or(noise_sd).unwrap_or(0.0) })
        }
        "poisson" => {
            if noise_sd.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr("/noise_sd", "`noise_sd` is not applicable when `noise_kind` is `poisson`"));
            }
            if cv_percent.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr("/cv_percent", "`cv_percent` is not applicable when `noise_kind` is `poisson`"));
            }
            Ok(SimulationNoise::Poisson)
        }
        _ => {
            Err(bad_input(format!("unknown simulation noise model `{kind}`"))
                .with_remediation("Use none, gaussian, relative_percent/cv, or poisson."))
        }
    }
}

fn detach_incompatible_links_and_remap_on_simulate_overwrite(
    doc: &mut ProjectDocument,
    id: &SheetId,
    before_ds: &DataSheet,
    simulated: &DataSheet,
    warnings: &mut Vec<String>,
) -> Result<(), EngineError> {
    super::convert::ensure_no_frozen_downstream_link_matching(
        doc,
        id,
        |_, region| matches!(&region.spec.source, LinkSource::InternalSheet { sheet_id, .. } if *sheet_id == *id),
    )?;

    if !before_ds.linked_regions.is_empty() {
        let detached: Vec<&str> = before_ds.linked_regions.iter().map(|r| r.id.as_str()).collect();
        warnings.push(format!(
            "overwriting `{}` with simulated XY data detached {} incoming live linked region(s): [{}]",
            id.as_str(),
            detached.len(),
            detached.join(", ")
        ));
    }
    doc.legacy_unverified_links.retain(|l| l.sheet_id != *id);

    let kind_changed = before_ds.kind() != simulated.kind();
    let old_cols = before_ds.archetype.column_count();
    let new_cols = simulated.archetype.column_count();
    let new_rows = simulated.archetype.row_count();
    let new_k = super::super::helpers::column_subcolumn_count(&simulated.archetype, 0);

    for other in &mut doc.data_sheets {
        if other.id == *id {
            continue;
        }
        let other_id = other.id.clone();
        other.linked_regions.retain(|region| {
            let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &region.spec.source else {
                return true;
            };
            if *sheet_id != *id {
                return true;
            }
            let min_col = range.start.col.min(range.end.col);
            let max_col = range.start.col.max(range.end.col);
            let hits_col = (max_col < 1_000_000 && max_col >= new_cols) || (max_col >= 1_000_000 && old_cols != new_cols);
            let old_k = super::super::helpers::column_subcolumn_count(&before_ds.archetype, min_col);
            let max_sub = range.start.subcol.max(range.end.subcol);
            let hits_sub = old_k != new_k && (max_sub >= new_k || min_col < max_col || (new_k > old_k && max_sub >= old_k));
            let max_row = range.start.row.max(range.end.row);
            let hits_row = max_row < 1_000_000 && max_row >= new_rows;
            if kind_changed || hits_col || hits_sub || hits_row {
                warnings.push(format!(
                    "overwriting `{}` with simulated XY data detached incompatible outbound live link `{}` on sheet `{}`",
                    id.as_str(),
                    region.id,
                    other_id.as_str()
                ));
                false
            } else {
                true
            }
        });
    }

    for rs in &mut doc.result_sheets {
        rs.eliminated_outliers.retain(|o| o.sheet_id != *id);
    }
    for gs in &mut doc.graph_sheets {
        gs.spec.point_overrides.retain(|ov| {
            if !gs.spec.series.is_empty() {
                gs.spec.series.get(ov.series_index).is_none_or(|s| s.source_sheet_id != *id)
            } else {
                gs.spec.primary_source_sheet_id != *id
            }
        });
    }

    warnings.extend(super::convert::remap_dependents_after_replace_import(doc, id, before_ds, simulated));
    if kind_changed {
        for gs in &mut doc.graph_sheets {
            let gid = gs.id.clone();
            let before_series = gs.spec.series.len();
            gs.spec.series.retain(|s| s.source_sheet_id != *id || s.data_set_index < new_cols);
            if gs.spec.series.len() < before_series {
                warnings.push(format!(
                    "Graph `{}` dropped {} out-of-bounds series binding(s) after overwriting `{}` with simulated XY data",
                    gid.as_str(),
                    before_series - gs.spec.series.len(),
                    id.as_str()
                ));
            }
            if gs.spec.primary_source_sheet_id == *id {
                if gs.spec.multivariate.take().is_some() {
                    warnings.push(format!("Graph `{}` cleared multivariate encoding after overwriting `{}` as XY", gid.as_str(), id.as_str()));
                }
                if !gs.spec.comparisons.is_empty() {
                    gs.spec.comparisons.clear();
                    warnings.push(format!("Graph `{}` cleared comparison brackets after overwriting `{}` as XY", gid.as_str(), id.as_str()));
                }
                gs.spec.annotations.retain(|ann| match ann {
                    GraphAnnotation::ModelEquation { data_set_index, .. } => *data_set_index < new_cols,
                    _ => true,
                });
            }
        }
    }
    super::super::helpers::prune_out_of_bounds_point_overrides(doc);
    Ok(())
}

pub(crate) fn exec_simulate_xy(ctx: &mut Ctx<'_>, p: SimulateXyParams) -> Result<CommandOutcome, EngineError> {
    let sim_params = resolve_simulation_parameters(p.parameters)?;
    let noise = resolve_simulation_noise(p.noise_kind.as_deref(), p.noise_sd, p.cv_percent)?;

    let title = p.title.as_deref().unwrap_or("Simulated XY");
    let seed = p.seed.unwrap_or(1);
    let row_count = p.row_count.unwrap_or(12);
    let replicates = p.replicates.unwrap_or(3);
    let x_min = p.x_min.unwrap_or(0.0);
    let x_max = p.x_max.unwrap_or(10.0);
    let equation_id = p.equation_id.as_deref().unwrap_or("hill_4pl");

    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let id = match p.sheet_id.as_deref() {
        Some(raw_id) => parse_sheet_id(raw_id)?,
        None => next_unique_sheet_id(doc, "data")?,
    };
    let overwriting = doc.data_sheet(&id).is_some();
    if overwriting {
        if p.auto_info.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr(
                "/auto_info",
                "`auto_info` applies only when creating a new sheet, not overwriting an existing `sheet_id`",
            ));
        }
        if p.graph_sheet_id.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr(
                "/graph_sheet_id",
                "`graph_sheet_id` applies only when creating a new sheet, not overwriting an existing `sheet_id`",
            ));
        }
        let _ = require_unfrozen_data_sheet_mut(doc, &id)?;
    }
    let projected_slots = row_count
        .checked_mul(replicates.saturating_add(1))
        .ok_or_else(|| EngineError::from(curvebook_doc::DocError::TooManyCells { count: usize::MAX, max: curvebook_doc::MAX_PROJECT_CELLS }))?;
    validate_project_cell_budget_after_change(doc, overwriting.then_some(&id), projected_slots)?;

    let report = simulate_xy_sheet_with_report(
        id.as_str(),
        title,
        seed,
        &XySimulationSpec { row_count, replicates, x_min, x_max, equation_id, parameters: &sim_params, noise },
    )?;
    let mut simulated = report.sheet;
    let mut overwrite_warnings = Vec::new();

    if overwriting {
        validate_project_cell_budget_after_change(doc, Some(&id), simulated.archetype.allocated_cell_slots())?;
        let before_ds = doc
            .data_sheet(&id)
            .cloned()
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", id.as_str())))?;
        if let Some(info_id) = before_ds.info_sheet_id.clone() {
            simulated.info_sheet_id = Some(info_id);
        }
        if let Some(mut sd) = before_ds.study_design.clone() {
            let new_cols = simulated.archetype.column_count();
            sd.map_columns(|c| (c < new_cols).then_some(c));
            simulated.study_design = Some(sd);
        }
        let simulated_for_remap = simulated.clone();
        let slot = require_unfrozen_data_sheet_mut(doc, &id)?;
        *slot = simulated;
        detach_incompatible_links_and_remap_on_simulate_overwrite(doc, &id, &before_ds, &simulated_for_remap, &mut overwrite_warnings)?;
    } else {
        validate_project_cell_budget_after_change(doc, None, simulated.archetype.allocated_cell_slots())?;
        let new_graph = p
            .graph_sheet_id
            .as_deref()
            .map(|graph_id| Ok::<_, EngineError>(GraphSheet::new_uninitialized_for_data(parse_sheet_id(graph_id)?, &simulated)?))
            .transpose()?;
        doc.add_data_sheet(simulated)?;
        if p.auto_info.unwrap_or(false) {
            let iid = next_unique_sheet_id(doc, "info")?;
            if let Some(ds) = doc.data_sheet_mut(&id) {
                ds.info_sheet_id = Some(iid.clone());
            }
            doc.add_info_sheet(InfoSheet::new_preseeded(iid.clone(), format!("{title} Info"))?)?;
            link_data_sheet_to_info(doc, &iid, &id);
        }
        if let Some(graph) = new_graph {
            doc.add_graph_sheet(graph)?;
        }
        doc.select_in_navigator(&id)?;
    }

    let (recalc, link_warnings) =
        recalculate_dirty_with_links_and_warnings(doc, std::slice::from_ref(&id), None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;
    let mut all_warnings = report.warnings;
    all_warnings.extend(overwrite_warnings);
    let mut outcome = CommandOutcome::mutated(
        "table.simulateXy",
        "simulated XY data sheet",
        json!({
            "sheet_id": id.as_str(),
            "equation_id": equation_id,
            "row_count": row_count,
            "replicates": replicates,
            "seed": seed,
            "skipped_rows": report.skipped_rows,
            "skipped_observations": report.skipped_observations,
            "warnings": &all_warnings,
            "recalculated_sheets": recalc.recalculated_sheets,
        }),
    )
    .with_warnings(all_warnings);
    recalc.attach_to_outcome(&mut outcome, link_warnings);
    Ok(outcome)
}

fn resolve_new_data_sheet_id(doc: &ProjectDocument, raw_id: Option<&str>, prefix: &str) -> Result<SheetId, EngineError> {
    if let Some(raw) = raw_id {
        let id = parse_sheet_id(raw)?;
        if sheet_id_exists(doc, &id) {
            return Err(EngineError::with_code(ErrorCode::AlreadyExists, format!("sheet `{id}` already exists")));
        }
        Ok(id)
    } else {
        next_unique_sheet_id(doc, prefix)
    }
}

fn upsert_info_constants(
    doc: &mut ProjectDocument,
    explicit_info_id: Option<&str>,
    fallback_info_id: Option<&SheetId>,
    create_if_missing: bool,
    default_title: &str,
    constants: &[(String, String)],
) -> Result<Option<SheetId>, EngineError> {
    let target_id = if let Some(raw) = explicit_info_id {
        let iid = parse_sheet_id(raw)?;
        if doc.info_sheet(&iid).is_some() {
            iid
        } else if sheet_id_exists(doc, &iid) {
            return Err(EngineError::with_code(ErrorCode::Conflict, format!("sheet `{iid}` already exists and is not an InfoSheet")));
        } else {
            doc.add_info_sheet(InfoSheet::new_preseeded(iid.clone(), default_title)?)?;
            iid
        }
    } else if let Some(fid) = fallback_info_id.filter(|id| doc.info_sheet(id).is_some()) {
        fid.clone()
    } else if create_if_missing {
        let iid = next_unique_sheet_id(doc, "info")?;
        doc.add_info_sheet(InfoSheet::new_preseeded(iid.clone(), default_title)?)?;
        iid
    } else {
        return Ok(None);
    };

    let info = require_info_sheet_mut(doc, &target_id)?;
    for (name, val) in constants {
        info.set_constant(name.clone(), ConstantValue::Text(val.clone()), None)?;
    }
    Ok(Some(target_id))
}

const fn default_weight_one() -> usize {
    1
}

fn subject_ids_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            { "type": "array", "items": { "type": "string", "minLength": 1 }, "minItems": 1 },
            { "type": "null" }
        ]
    })
}

fn randomize_scheme_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            { "type": "string", "enum": ["complete_balanced", "complete_balanced_unbiased", "permuted_block"] },
            { "type": "null" }
        ]
    })
}

fn block_sizes_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 1 },
            { "type": "null" }
        ]
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum GroupSpecInput {
    Name(#[schemars(length(min = 1))] String),
    Weighted {
        /// Treatment arm label.
        #[schemars(length(min = 1))]
        label: String,
        /// Allocation weight.
        #[serde(default = "default_weight_one")]
        #[schemars(range(min = 1))]
        weight: usize,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RandomizeGroupsParams {
    /// Treatment arm names or `{label, weight}` allocation objects.
    #[schemars(length(min = 1))]
    pub groups: Vec<GroupSpecInput>,
    /// Explicit subject ID list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "subject_ids_schema")]
    pub subject_ids: Option<Vec<String>>,
    /// Number of subjects (auto-numbered 1..=N when `subject_ids` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 1_000_000))]
    pub subject_count: Option<usize>,
    /// Allocation scheme (`complete_balanced` or `permuted_block`, default `complete_balanced`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "randomize_scheme_schema")]
    pub scheme: Option<String>,
    /// Block sizes (each a positive multiple of sum of weights) for `permuted_block`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "block_sizes_schema")]
    pub block_sizes: Option<Vec<usize>>,
    /// 64-bit PRNG seed (generates a fresh unpredictable JS-safe seed when omitted; pass an explicit seed to reproduce a recorded schedule).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Optional destination DataSheet ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub sheet_id: Option<String>,
    /// Optional destination sheet title (default `Randomization Schedule`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional target InfoSheet ID for ARRIVE randomization constants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub info_sheet_id: Option<String>,
}

fn resolve_unpredictable_seed(explicit: Option<u64>, context: &str) -> Result<u64, EngineError> {
    match explicit {
        Some(seed) => Ok(seed),
        None => curvebook_platform::random_js_safe_seed()
            .map_err(|err| EngineError::with_code(ErrorCode::IoError, format!("failed to generate {context} seed: {err}"))),
    }
}

pub(crate) fn exec_randomize_groups(ctx: &mut Ctx<'_>, p: RandomizeGroupsParams) -> Result<CommandOutcome, EngineError> {
    let groups: Vec<GroupAllocationWeight> = p
        .groups
        .into_iter()
        .map(|g| match g {
            GroupSpecInput::Name(label) => GroupAllocationWeight::new(label),
            GroupSpecInput::Weighted { label, weight } => GroupAllocationWeight::with_weight(label, weight),
        })
        .collect();
    let sum_weights: usize = groups.iter().fold(0usize, |acc, g| acc.saturating_add(g.weight));

    let norm_scheme = p.scheme.as_deref().unwrap_or("complete_balanced");
    let scheme_key: String = norm_scheme.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    let scheme = match scheme_key.as_str() {
        "completebalanced" | "complete" | "balanced" => {
            if p.block_sizes.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    "/block_sizes",
                    "`block_sizes` applies only to the `permuted_block` randomization scheme",
                )
                .with_remediation("Set `scheme: \"permuted_block\"` when supplying `block_sizes`, or omit `block_sizes`."));
            }
            AllocationScheme::CompleteBalanced
        }
        "completebalancedunbiased" | "unbiasedcompletebalanced" => {
            if p.block_sizes.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    "/block_sizes",
                    "`block_sizes` applies only to the `permuted_block` randomization scheme",
                )
                .with_remediation("Set `scheme: \"permuted_block\"` when supplying `block_sizes`, or omit `block_sizes`."));
            }
            AllocationScheme::CompleteBalancedUnbiased
        }
        "permutedblock" | "block" => {
            let block_sizes = match p.block_sizes {
                Some(bs) => bs,
                None => vec![sum_weights.saturating_mul(2).max(2)],
            };
            AllocationScheme::PermutedBlock { block_sizes }
        }
        other => {
            return Err(bad_input(format!(
                "unknown randomization scheme `{other}`; use `complete_balanced`, `complete_balanced_unbiased`, or `permuted_block`"
            )));
        }
    };

    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let id = resolve_new_data_sheet_id(doc, p.sheet_id.as_deref(), "data")?;
    let title = p.title.unwrap_or_else(|| String::from("Randomization Schedule"));
    let seed = resolve_unpredictable_seed(p.seed, "randomization")?;

    let config = match (p.subject_ids, p.subject_count) {
        (Some(ids), count_opt) => {
            if let Some(count) = count_opt
                && ids.len() != count
            {
                return Err(bad_input(format!("`subject_ids` length ({}) does not match `subject_count` ({count})", ids.len())));
            }
            validate_rows(ids.len())?;
            let projected = ids.len().checked_mul(5).ok_or_else(|| {
                EngineError::from(curvebook_doc::DocError::TooManyCells { count: usize::MAX, max: curvebook_doc::MAX_PROJECT_CELLS })
            })?;
            validate_project_cell_budget_after_change(doc, None, projected)?;
            SubjectRandomizationConfig { sheet_id: id.to_string(), title: title.clone(), subject_ids: ids, groups, scheme, seed }
        }
        (None, Some(count)) => {
            validate_rows(count)?;
            let projected = count.checked_mul(5).ok_or_else(|| {
                EngineError::from(curvebook_doc::DocError::TooManyCells { count: usize::MAX, max: curvebook_doc::MAX_PROJECT_CELLS })
            })?;
            validate_project_cell_budget_after_change(doc, None, projected)?;
            SubjectRandomizationConfig::try_from_subject_count(id.to_string(), title.clone(), count, groups, scheme, seed)?
        }
        (None, None) => {
            return Err(bad_input("table.randomizeGroups requires `subject_ids` or `subject_count`"));
        }
    };

    let subject_count = config.subject_ids.len();
    let rand_out = randomize_subjects_to_groups(&config)?;
    let info_id = upsert_info_constants(doc, p.info_sheet_id.as_deref(), None, true, &format!("{title} Info"), &rand_out.arrive_constants)?
        .ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "failed resolving InfoSheet for ARRIVE constants"))?;
    let (recalc, link_warnings) =
        register_generated_data_sheet(doc, rand_out.data_sheet, Some(&info_id), ctx.cancelled, &mut session.recalc_fingerprints)?;

    let constants_map: serde_json::Map<String, Value> = rand_out.arrive_constants.into_iter().map(|(k, v)| (k, Value::String(v))).collect();
    let mut outcome = CommandOutcome::mutated(
        "table.randomizeGroups",
        format!("randomized {subject_count} subjects into `{}`", id.as_str()),
        json!({
            "sheet_id": id.as_str(),
            "info_sheet_id": info_id.as_str(),
            "title": title,
            "subject_count": subject_count,
            "seed": seed,
            "arrive_constants": constants_map,
            "recalculated_sheets": recalc.recalculated_sheets,
        }),
    );
    recalc.attach_to_outcome(&mut outcome, link_warnings);
    Ok(outcome)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RandomSampleRowsParams {
    /// Source DataSheet or analyzable ResultSheet ID.
    #[schemars(length(min = 1))]
    pub source_sheet_id: String,
    /// Number of rows to draw without replacement.
    #[schemars(range(min = 1))]
    pub sample_size: usize,
    /// 64-bit PRNG seed (generates a fresh unpredictable JS-safe seed when omitted; pass an explicit seed to reproduce a recorded sample).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Optional zero-based stratification column index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stratify_column: Option<usize>,
    /// Use proportional stratum allocation when stratified (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proportional_allocation: Option<bool>,
    /// Optional destination DataSheet ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub sheet_id: Option<String>,
    /// Optional destination sheet title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional InfoSheet ID for recording sampling provenance constants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub info_sheet_id: Option<String>,
}

pub(crate) fn exec_random_sample_rows(ctx: &mut Ctx<'_>, p: RandomSampleRowsParams) -> Result<CommandOutcome, EngineError> {
    if p.stratify_column.is_none() && p.proportional_allocation.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr(
            "/proportional_allocation",
            "`proportional_allocation` applies only when `stratify_column` is specified",
        ));
    }
    let src_id = parse_sheet_id(&p.source_sheet_id)?;
    let seed = resolve_unpredictable_seed(p.seed, "random sample")?;
    let proportional = p.proportional_allocation.unwrap_or(true);

    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let id = resolve_new_data_sheet_id(doc, p.sheet_id.as_deref(), "data")?;
    let (sampled, population_size, src_info_id, title) = {
        let src = require_analyzable_data_sheet(doc, &src_id)?;
        let src_rows = src.archetype.row_count().max(1);
        let slots_per_row = src.archetype.allocated_cell_slots().div_ceil(src_rows);
        let projected = p
            .sample_size
            .checked_mul(slots_per_row)
            .ok_or_else(|| EngineError::from(curvebook_doc::DocError::TooManyCells { count: usize::MAX, max: curvebook_doc::MAX_PROJECT_CELLS }))?;
        validate_project_cell_budget_after_change(doc, None, projected)?;
        let title = p.title.unwrap_or_else(|| format!("{} (Sample n={})", src.title, p.sample_size));
        let (sampled, population_size) = random_sample_rows_with_population(
            src,
            &RowSampleConfig {
                seed,
                sample_size: p.sample_size,
                stratify_column: p.stratify_column,
                proportional_allocation: proportional,
                output_id: Some(id.to_string()),
                output_title: Some(title.clone()),
            },
        )?;
        (sampled, population_size, src.info_sheet_id.clone(), title)
    };

    let out_rows = sampled.archetype.row_count();
    let out_cols = sampled.archetype.column_count();
    let mut provenance = vec![
        (String::from("sample.source_sheet_id"), src_id.to_string()),
        (String::from("sample.seed"), seed.to_string()),
        (String::from("sample.sample_size"), out_rows.to_string()),
        (String::from("sample.population_size"), population_size.to_string()),
    ];
    if let Some(col) = p.stratify_column {
        provenance.push((String::from("sample.stratify_column"), col.to_string()));
        provenance.push((String::from("sample.allocation"), String::from(if proportional { "proportional" } else { "equal" })));
    }

    let reusable_src_info_id = src_info_id.filter(|iid| {
        doc.info_sheet(iid).is_some_and(|info| !info.constants.iter().any(|c| c.name.starts_with("sample.") || c.name.starts_with("randomization.")))
    });
    let info_id = upsert_info_constants(doc, p.info_sheet_id.as_deref(), reusable_src_info_id.as_ref(), true, &format!("{title} Info"), &provenance)?;
    let (recalc, link_warnings) = register_generated_data_sheet(doc, sampled, info_id.as_ref(), ctx.cancelled, &mut session.recalc_fingerprints)?;

    let mut outcome = CommandOutcome::mutated(
        "table.randomSampleRows",
        format!("sampled {out_rows} row(s) from `{}` into `{}`", src_id.as_str(), id.as_str()),
        json!({
            "sheet_id": id.as_str(),
            "source_sheet_id": src_id.as_str(),
            "info_sheet_id": info_id.as_ref().map(SheetId::as_str),
            "title": title,
            "row_count": out_rows,
            "col_count": out_cols,
            "seed": seed,
            "sample_size": p.sample_size,
            "population_size": population_size,
            "recalculated_sheets": recalc.recalculated_sheets,
        }),
    );
    recalc.attach_to_outcome(&mut outcome, link_warnings);
    Ok(outcome)
}

fn sim_dist_columns_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "array",
        "minItems": 1,
        "items": {
            "type": "object",
            "description": "Column distribution specification `{ name, distribution, ... }` supporting uniform (`min`, `max`), gaussian (`mean`, `sd`), log_normal (`mean_log`, `sd_log`), binomial (`trials`, `p`), poisson (`lambda`), exponential (`rate`)",
            "properties": {
                "name": { "type": "string", "minLength": 1 },
                "distribution": {
                    "anyOf": [
                        { "type": "string", "enum": ["uniform", "gaussian", "normal", "log_normal", "binomial", "poisson", "exponential", "exp"] },
                        { "type": "object" }
                    ]
                },
                "params": { "type": "object" },
                "min": { "type": "number", "description": "Minimum bound for uniform distribution" },
                "max": { "type": "number", "description": "Maximum bound for uniform distribution" },
                "mean": { "type": "number", "description": "Mean for gaussian distribution" },
                "sd": { "type": "number", "description": "Standard deviation for gaussian distribution" },
                "mean_log": { "type": "number", "description": "Log-space mean for log_normal distribution" },
                "sd_log": { "type": "number", "description": "Log-space standard deviation for log_normal distribution" },
                "trials": { "type": "integer", "minimum": 0, "description": "Number of trials for binomial distribution" },
                "p": { "type": "number", "description": "Success probability for binomial distribution" },
                "lambda": { "type": "number", "description": "Rate/mean parameter for poisson distribution" },
                "rate": { "type": "number", "description": "Rate parameter for exponential distribution" }
            },
            "required": ["name", "distribution"],
            "additionalProperties": false
        }
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SimulateDistributionsParams {
    /// Simulated column distribution specifications.
    #[schemars(schema_with = "sim_dist_columns_schema")]
    pub columns: Vec<Value>,
    /// Number of rows to simulate per column.
    #[schemars(range(min = 1))]
    pub n_rows: usize,
    /// Deterministic 64-bit PRNG seed (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Create MultipleVariables table instead of Column table (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_multiple_variables: Option<bool>,
    /// Optional destination DataSheet ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub sheet_id: Option<String>,
    /// Optional destination sheet title (default `Simulated Distributions`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

fn register_generated_data_sheet(
    doc: &mut ProjectDocument,
    mut sheet: curvebook_doc::DataSheet,
    info_id: Option<&SheetId>,
    cancelled: &std::sync::atomic::AtomicBool,
    recalc_fingerprints: &mut crate::dag::RecalcFingerprintCache,
) -> Result<(super::super::project::RecalcSummary, Vec<String>), EngineError> {
    let sheet_id = sheet.id.clone();
    validate_project_cell_budget_after_change(doc, None, sheet.archetype.allocated_cell_slots())?;
    if let Some(iid) = info_id {
        sheet.info_sheet_id = Some(iid.clone());
    }
    doc.add_data_sheet(sheet)?;
    let mut dirty_seeds = vec![sheet_id.clone()];
    if let Some(iid) = info_id {
        link_data_sheet_to_info(doc, iid, &sheet_id);
        dirty_seeds.push(iid.clone());
    }
    recalculate_dirty_with_links_and_warnings(doc, &dirty_seeds, None, Some(cancelled), recalc_fingerprints)
}

fn validate_dist_source_keys(
    map: &serde_json::Map<String, Value>,
    allowed: &[&str],
    extra_allowed: &[&str],
    ptr_prefix: &str,
    dist_kind: &str,
) -> Result<(), EngineError> {
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) && !extra_allowed.contains(&key.as_str()) {
            return Err(crate::cmd::helpers::bad_input_ptr(
                &format!("{ptr_prefix}/{key}"),
                format!("parameter `{key}` is not applicable to `{dist_kind}` distribution"),
            ));
        }
    }
    Ok(())
}

fn find_dist_field<T>(
    sources: &[&serde_json::Map<String, Value>],
    field_name: &str,
    idx: usize,
    kind_label: &str,
    type_hint: &str,
    parse: impl Fn(&Value) -> Option<T>,
) -> Result<T, EngineError> {
    let mut found: Option<&Value> = None;
    for src in sources {
        if let Some(val) = src.get(field_name) {
            if found.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    &format!("/columns/{idx}/{field_name}"),
                    format!("columns[{idx}] specifies `{field_name}` more than once across `params`, `distribution`, and column fields"),
                ));
            }
            found = Some(val);
        }
    }
    let val = found.ok_or_else(|| bad_input(format!("columns[{idx}] missing {kind_label} parameter `{field_name}`")))?;
    parse(val).ok_or_else(|| bad_input(format!("columns[{idx}].{field_name} must be {type_hint}")))
}

fn find_dist_f64(sources: &[&serde_json::Map<String, Value>], field_name: &str, idx: usize) -> Result<f64, EngineError> {
    find_dist_field(sources, field_name, idx, "numeric", "a finite number", crate::cmd::params::json_finite_f64)
}

fn find_dist_u64(sources: &[&serde_json::Map<String, Value>], field_name: &str, idx: usize) -> Result<u64, EngineError> {
    find_dist_field(sources, field_name, idx, "integer", "a non-negative integer", Value::as_u64)
}

fn parse_simulated_column_spec(item: &Value, idx: usize) -> Result<SimulatedColumnSpec, EngineError> {
    let obj = item.as_object().ok_or_else(|| bad_input(format!("columns[{idx}] must be an object")))?;
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad_input(format!("columns[{idx}] missing non-empty `name`")))?
        .to_owned();

    let dist_val = obj.get("distribution").ok_or_else(|| bad_input(format!("columns[{idx}] missing `distribution`")))?;

    if let Some(dist_obj) = dist_val.as_object()
        && !dist_obj.contains_key("kind")
    {
        for key in obj.keys() {
            if key != "name" && key != "distribution" {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    &format!("/columns/{idx}/{key}"),
                    format!("columns[{idx}].{key} cannot be combined with a tagged `distribution` object"),
                ));
            }
        }
        let dist: SimulatedDistribution = crate::cmd::params::deserialize_strict(dist_val, &format!("/columns/{idx}/distribution"))?;
        return Ok(SimulatedColumnSpec { name, distribution: dist });
    }

    let mut sources: Vec<&serde_json::Map<String, Value>> = Vec::new();
    let top_params = match obj.get("params") {
        None | Some(Value::Null) => None,
        Some(Value::Object(m)) => {
            sources.push(m);
            Some(m)
        }
        Some(_) => {
            return Err(crate::cmd::helpers::bad_input_ptr(
                &format!("/columns/{idx}/params"),
                format!("columns[{idx}].params must be a JSON object"),
            ));
        }
    };
    let mut dist_map_opt: Option<&serde_json::Map<String, Value>> = None;
    let mut inner_params_opt: Option<&serde_json::Map<String, Value>> = None;
    let kind_raw = if let Some(s) = dist_val.as_str() {
        s
    } else if let Some(dist_obj) = dist_val.as_object() {
        dist_map_opt = Some(dist_obj);
        sources.push(dist_obj);
        match dist_obj.get("params") {
            None | Some(Value::Null) => {}
            Some(Value::Object(m)) => {
                inner_params_opt = Some(m);
                sources.push(m);
            }
            Some(_) => {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    &format!("/columns/{idx}/distribution/params"),
                    format!("columns[{idx}].distribution.params must be a JSON object"),
                ));
            }
        }
        dist_obj.get("kind").and_then(Value::as_str).ok_or_else(|| bad_input(format!("columns[{idx}].distribution object must specify `kind`")))?
    } else {
        return Err(bad_input(format!("columns[{idx}].distribution must be a distribution name or object")));
    };
    sources.push(obj);

    let kind_key: String = kind_raw.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    let allowed_params: &[&str] = match kind_key.as_str() {
        "uniform" => &["min", "max"],
        "gaussian" | "normal" => &["mean", "sd"],
        "lognormal" => &["mean_log", "sd_log"],
        "binomial" => &["trials", "p"],
        "poisson" => &["lambda"],
        "exponential" | "exp" => &["rate"],
        other => {
            return Err(bad_input(format!(
                "columns[{idx}] unknown distribution `{other}`; use uniform, gaussian, log_normal, binomial, poisson, or exponential"
            )));
        }
    };
    validate_dist_source_keys(obj, allowed_params, &["name", "distribution", "params"], &format!("/columns/{idx}"), &kind_key)?;
    if let Some(m) = top_params {
        validate_dist_source_keys(m, allowed_params, &[], &format!("/columns/{idx}/params"), &kind_key)?;
    }
    if let Some(m) = dist_map_opt {
        validate_dist_source_keys(m, allowed_params, &["kind", "params"], &format!("/columns/{idx}/distribution"), &kind_key)?;
    }
    if let Some(m) = inner_params_opt {
        validate_dist_source_keys(m, allowed_params, &[], &format!("/columns/{idx}/distribution/params"), &kind_key)?;
    }

    let distribution = match kind_key.as_str() {
        "uniform" => SimulatedDistribution::Uniform { min: find_dist_f64(&sources, "min", idx)?, max: find_dist_f64(&sources, "max", idx)? },
        "gaussian" | "normal" => {
            SimulatedDistribution::Gaussian { mean: find_dist_f64(&sources, "mean", idx)?, sd: find_dist_f64(&sources, "sd", idx)? }
        }
        "lognormal" => {
            SimulatedDistribution::LogNormal { mean_log: find_dist_f64(&sources, "mean_log", idx)?, sd_log: find_dist_f64(&sources, "sd_log", idx)? }
        }
        "binomial" => SimulatedDistribution::Binomial { trials: find_dist_u64(&sources, "trials", idx)?, p: find_dist_f64(&sources, "p", idx)? },
        "poisson" => SimulatedDistribution::Poisson { lambda: find_dist_f64(&sources, "lambda", idx)? },
        _ => SimulatedDistribution::Exponential { rate: find_dist_f64(&sources, "rate", idx)? },
    };

    Ok(SimulatedColumnSpec { name, distribution })
}

pub(crate) fn exec_simulate_distributions(ctx: &mut Ctx<'_>, p: SimulateDistributionsParams) -> Result<CommandOutcome, EngineError> {
    let columns: Vec<SimulatedColumnSpec> =
        p.columns.iter().enumerate().map(|(i, item)| parse_simulated_column_spec(item, i)).collect::<Result<_, _>>()?;
    let seed = p.seed.unwrap_or(1);
    let use_mv = p.use_multiple_variables.unwrap_or(false);
    let title = p.title.unwrap_or_else(|| String::from("Simulated Distributions"));

    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let id = resolve_new_data_sheet_id(doc, p.sheet_id.as_deref(), "data")?;
    let col_count = columns.len();
    let projected = p
        .n_rows
        .checked_mul(col_count)
        .ok_or_else(|| EngineError::from(curvebook_doc::DocError::TooManyCells { count: usize::MAX, max: curvebook_doc::MAX_PROJECT_CELLS }))?;
    validate_project_cell_budget_after_change(doc, None, projected)?;
    let cfg = DistributionSimulationConfig {
        sheet_id: id.to_string(),
        title: title.clone(),
        n_rows: p.n_rows,
        seed,
        columns,
        use_multiple_variables: use_mv,
    };
    let sheet = simulate_distribution_columns(&cfg)?;
    let kind = sheet.archetype.kind();
    let (recalc, link_warnings) = register_generated_data_sheet(doc, sheet, None, ctx.cancelled, &mut session.recalc_fingerprints)?;

    let mut outcome = CommandOutcome::mutated(
        "table.simulateDistributions",
        format!("simulated {col_count} column(s) x {} rows into `{}`", p.n_rows, id.as_str()),
        json!({
            "sheet_id": id.as_str(),
            "title": title,
            "kind": kind,
            "n_rows": p.n_rows,
            "n_cols": col_count,
            "seed": seed,
            "use_multiple_variables": use_mv,
            "recalculated_sheets": recalc.recalculated_sheets,
        }),
    );
    recalc.attach_to_outcome(&mut outcome, link_warnings);
    Ok(outcome)
}

#[cfg(test)]
mod f21_tests {
    use curvebook_doc::{ResultStatus, SheetId};
    use serde_json::json;

    use crate::Session;

    #[test]
    fn f21_simulate_xy_overwrite_detaches_outbound_links_and_invalidates_removed_control() {
        let mut s = Session::new();
        s.execute(
            "table.importCsv",
            json!({ "sheet_id": "d1", "archetype": "xy", "csv": "X,A,B,C\n0,10,12,14\n1,20,25,30\n2,50,55,60\n3,80,85,90\n4,95,97,99\n" }),
        )
        .unwrap();
        s.execute(
            "fit.run",
            json!({
                "sheet_id": "fit1",
                "source_sheet_id": "d1",
                "kind": "straight_line",
                "parameter_contrasts": { "family": { "VsControl": { "control_dataset_index": 2 } }, "adjustment": "Holm" }
            }),
        )
        .unwrap();
        s.execute("sheet.createData", json!({ "sheet_id": "d2", "kind": "xy", "cols": 3, "rows": 5 })).unwrap();
        s.execute("table.pasteLink", json!({ "source_sheet_id": "d1", "target_sheet_id": "d2", "link_id": "out-xy" })).unwrap();

        let out = s.execute("table.simulateXy", json!({ "sheet_id": "d1", "replicates": 1, "row_count": 6 })).unwrap();
        assert!(out.warnings.iter().any(|w| w.contains("out-xy")), "expected detached outbound link warning, got {:?}", out.warnings);
        assert!(s.document().data_sheet(&SheetId::new("d2")).unwrap().linked_regions.is_empty());
        assert!(matches!(s.document().result_sheet(&SheetId::new("fit1")).unwrap().status, ResultStatus::Failed { .. }));
    }

    #[test]
    fn simulate_persists_seed_across_recalc_and_reopen_without_redraw() {
        use curvebook_doc::{
            AnalysisKind, ColumnSimulationSpec, ContingencySimDesign, ContingencySimulationSpec, ProjectDocument, SimulationMode, SimulationNoise,
            TransformAnalysisSpec,
        };

        let mut s = Session::new();
        s.execute("sheet.createData", json!({ "sheet_id": "src", "kind": "xy", "cols": 1, "rows": 3 })).unwrap();

        let cases = [
            (
                "res-sim-xy",
                TransformAnalysisSpec::Simulate {
                    seed: 4242,
                    row_count: 8,
                    replicates: 3,
                    x_min: -9.0,
                    x_max: -3.0,
                    equation_id: String::from("hill_4pl"),
                    parameters: vec![
                        (String::from("Bottom"), 0.0),
                        (String::from("Top"), 100.0),
                        (String::from("LogEC50"), -6.0),
                        (String::from("HillSlope"), 1.0),
                    ],
                    noise: SimulationNoise::Gaussian { sd: 3.0 },
                    simulation_mode: Some(SimulationMode::XyCurve),
                },
            ),
            (
                "res-sim-col",
                TransformAnalysisSpec::Simulate {
                    seed: 0, // legacy seed must survive reopen & recalc verbatim
                    row_count: 10,
                    replicates: 1,
                    x_min: 0.0,
                    x_max: 1.0,
                    equation_id: String::new(),
                    parameters: Vec::new(),
                    noise: SimulationNoise::None,
                    simulation_mode: Some(SimulationMode::Column(ColumnSimulationSpec {
                        column_means: vec![5.0, 9.0],
                        hooked_means: Vec::new(),
                        within_sd: 1.5,
                        random_effect_sd: None,
                        outlier_fraction: 0.0,
                        outlier_shift_sd: 0.0,
                    })),
                },
            ),
            (
                "res-sim-2x2",
                TransformAnalysisSpec::Simulate {
                    seed: 9007199254740991,
                    row_count: 2,
                    replicates: 1,
                    x_min: 0.0,
                    x_max: 1.0,
                    equation_id: String::new(),
                    parameters: Vec::new(),
                    noise: SimulationNoise::None,
                    simulation_mode: Some(SimulationMode::Contingency2x2(ContingencySimulationSpec {
                        design: ContingencySimDesign::FixedGrandTotal,
                        cell_params: [0.25, 0.25, 0.15, 0.35],
                        fixed_totals: vec![120],
                    })),
                },
            ),
        ];
        let mut before = Vec::new();
        for (rid, tr_spec) in &cases {
            s.execute("transform.run", json!({ "sheet_id": rid, "source_sheet_id": "src", "kind": AnalysisKind::Transform(tr_spec.clone()) }))
                .unwrap();
            let rs = s.document().result_sheet(&SheetId::new(*rid)).unwrap();
            before.push(rs.analyzable_data.clone().unwrap());
        }
        s.execute("project.recalculate", json!({})).unwrap();
        for ((rid, _), orig) in cases.iter().zip(&before) {
            let after = s.document().result_sheet(&SheetId::new(*rid)).unwrap().analyzable_data.as_ref().unwrap();
            assert_eq!(after.archetype, orig.archetype, "{rid}: recalc must not redraw");
        }
        let encoded = serde_json::to_string(s.document()).unwrap();
        let reopened: ProjectDocument = serde_json::from_str(&encoded).unwrap();
        let mut s2 = Session::from_document(reopened);
        s2.execute("project.recalculate", json!({})).unwrap();
        for ((rid, orig_spec), orig) in cases.iter().zip(&before) {
            let rs = s2.document().result_sheet(&SheetId::new(*rid)).unwrap();
            assert_eq!(rs.analysis.kind, AnalysisKind::Transform(orig_spec.clone()), "{rid}: persisted seed/spec changed on reopen");
            let after = rs.analyzable_data.as_ref().unwrap();
            assert_eq!(after.archetype, orig.archetype, "{rid}: reopen + recalc must not redraw");
        }
        let xy_out = s2
            .execute(
                "table.simulateXy",
                json!({ "sheet_id": "xy-direct", "seed": 314, "row_count": 5, "replicates": 2, "noise_kind": "gaussian", "noise_sd": 1.0 }),
            )
            .unwrap();
        assert_eq!(xy_out.payload["seed"], 314);
        let d_a = s2
            .execute(
                "table.simulateDistributions",
                json!({ "sheet_id": "dist-a", "seed": 271, "n_rows": 6, "columns": [{ "name": "G", "distribution": "gaussian", "mean": 0.0, "sd": 1.0 }] }),
            )
            .unwrap();
        let d_b = s2
            .execute(
                "table.simulateDistributions",
                json!({ "sheet_id": "dist-b", "seed": 271, "n_rows": 6, "columns": [{ "name": "G", "distribution": "gaussian", "mean": 0.0, "sd": 1.0 }] }),
            )
            .unwrap();
        assert_eq!(d_a.payload["seed"], 271);
        assert_eq!(d_b.payload["seed"], 271);
        assert_eq!(
            s2.document().data_sheet(&SheetId::new("dist-a")).unwrap().archetype,
            s2.document().data_sheet(&SheetId::new("dist-b")).unwrap().archetype
        );
    }
}
