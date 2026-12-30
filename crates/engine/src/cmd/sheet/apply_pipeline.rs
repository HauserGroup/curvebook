//! Apply an existing data table's downstream analysis, graph, and optional layout pipeline
//! onto one or more already-populated data tables (`sheet.applyPipeline`, `R24.9`).

use std::collections::{BTreeMap, HashMap, HashSet};

use curvebook_doc::{
    AxisSpec, DataSheet, ErrorCode, GraphSheet, HookSource, LayoutItem, LayoutSheet, LinkSource, MAX_SHEETS_PER_PROJECT, ProjectDocument,
    RegressionOverlaySpec, ResultSheet, SheetId, TableArchetype,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::clone_family::{
    CloneResultsOptions, TitleNaming, clone_downstream_graphs_from_slice, clone_downstream_layouts_from_slice, clone_downstream_results_from_slice,
    copy_referenced_image_assets, graph_references_family, resolve_family_root_data_id,
};
use crate::cmd::Ctx;
use crate::cmd::analysis::validate_and_resolve_spec_for_sheet;
use crate::cmd::graph::default_series_like;
use crate::cmd::helpers::{bad_input, parse_sheet_id};
use crate::cmd::project::{
    collect_all_sheet_ids, collect_slice_referenced_sheet_ids, plan_external_donor_isolation_remap, recalculate_dirty_with_links_and_warnings,
};
use crate::cmd::table::convert::{
    ConversionColPlan, GraphRemapContext, SourceRemapMeta, derive_transform_output_col_plan, predicted_transform_output_kind,
    remap_analysis_spec_for_conversion, remap_graph_spec_for_conversion,
};
use crate::{CommandOutcome, EngineError};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyPipelineParams {
    /// Donor data sheet (or any sheet in its family) whose live pipeline will be applied.
    #[schemars(length(min = 1))]
    pub donor_sheet_id: String,
    /// Optional external `.curvebook`, `.cbtemplate`, or `.curvebook.d/` donor file path (read-only).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub donor_path: Option<String>,
    /// Single target data sheet ID (can be combined with or replaced by `target_sheet_ids`).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// One or more target data sheet IDs for batch pipeline application.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_sheet_ids: Option<Vec<String>>,
    /// Optional title prefix for newly created result, graph, and layout sheets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Apply donor's live downstream analyses (default: `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apply_analyses: Option<bool>,
    /// Apply donor's initialized downstream graphs (default: `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apply_graphs: Option<bool>,
    /// Apply donor's downstream page layouts (default: `false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apply_layouts: Option<bool>,
    /// Replace untouched uninitialized default graph(s) on target tables when applying graphs (default: `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace_uninitialized_graphs: Option<bool>,
    /// Reset hard-coded manual min/max limits on single-segment axes of cloned graphs so axes auto-scale to target data (default: `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_manual_axis_limits: Option<bool>,
}

/// Collect the live downstream [`ResultSheet`]s belonging to `donor_root_id` (fixed-point, skipping read-only imported snapshots).
fn collect_donor_live_results(doc: &ProjectDocument, donor_root_id: &SheetId) -> Vec<ResultSheet> {
    let mut family: HashSet<SheetId> = HashSet::from([donor_root_id.clone()]);
    let mut out = Vec::new();
    let mut added: HashSet<SheetId> = HashSet::new();
    loop {
        let mut progress = false;
        for rs in &doc.result_sheets {
            if rs.is_imported() || added.contains(&rs.id) {
                continue;
            }
            if rs.analysis.source_sheet_id.as_ref().is_some_and(|src| family.contains(src)) {
                family.insert(rs.id.clone());
                added.insert(rs.id.clone());
                out.push(rs.clone());
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }
    out
}

/// Collect initialized downstream [`GraphSheet`]s referencing `donor_family_ids`.
fn collect_donor_graphs(doc: &ProjectDocument, donor_family_ids: &BTreeMap<SheetId, SheetId>) -> Vec<GraphSheet> {
    doc.graph_sheets.iter().filter(|gs| gs.initialized && graph_references_family(gs, donor_family_ids)).cloned().collect()
}

/// Collect downstream [`LayoutSheet`]s referencing `donor_family_ids` (including cloned donor graphs).
fn collect_donor_layouts(doc: &ProjectDocument, donor_family_ids: &BTreeMap<SheetId, SheetId>) -> Vec<LayoutSheet> {
    doc.layout_sheets
        .iter()
        .filter(|ls| {
            let refs_items = ls.spec.items.iter().any(|item| match item {
                LayoutItem::LiveGraph { graph_sheet_id, .. } => donor_family_ids.contains_key(graph_sheet_id),
                LayoutItem::LiveTable { source_sheet_id, .. } => donor_family_ids.contains_key(source_sheet_id),
                LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => false,
            });
            let refs_hooks = ls.spec.inline_hooks().iter().any(|h| h.upstream_sheet_id().is_some_and(|id| donor_family_ids.contains_key(id)));
            refs_items || refs_hooks
        })
        .cloned()
        .collect()
}

/// Check if donor has any extracted `DataSheet`s linked to its live `ResultSheet`s via `LinkSource::InternalSheet`.
fn donor_has_extracted_result_data_sheets(doc: &ProjectDocument, donor_result_ids: &HashSet<SheetId>) -> Vec<String> {
    if donor_result_ids.is_empty() {
        return Vec::new();
    }
    doc.data_sheets
        .iter()
        .filter(|ds| {
            ds.linked_regions.iter().any(|r| match &r.spec.source {
                LinkSource::InternalSheet { sheet_id, .. } => donor_result_ids.contains(sheet_id),
                LinkSource::Clipboard | LinkSource::ExternalDelimitedFile { .. } | LinkSource::ExternalXlsx { .. } => false,
            })
        })
        .map(|ds| ds.id.as_str().to_owned())
        .collect()
}

/// Resolve and deduplicate target `DataSheet` IDs from `sheet_id` and `target_sheet_ids`.
fn resolve_target_sheet_ids(parsed: &ApplyPipelineParams, donor_data_id: &SheetId, external_donor: bool) -> Result<Vec<SheetId>, EngineError> {
    let mut raw_ids: Vec<SheetId> = Vec::new();
    if let Some(ref single) = parsed.sheet_id {
        let sid = parse_sheet_id(single)?;
        raw_ids.push(sid);
    }
    if let Some(ref list) = parsed.target_sheet_ids {
        for raw in list {
            let sid = parse_sheet_id(raw)?;
            if !raw_ids.contains(&sid) {
                raw_ids.push(sid);
            }
        }
    }
    if raw_ids.is_empty() {
        return Err(bad_input("at least one target `sheet_id` or `target_sheet_ids` entry is required"));
    }
    if !external_donor {
        if raw_ids.len() == 1 && raw_ids.first() == Some(donor_data_id) {
            return Err(bad_input(format!("cannot apply donor `{}` pipeline onto itself", donor_data_id.as_str())));
        }
        raw_ids.retain(|id| id != donor_data_id);
        if raw_ids.is_empty() {
            return Err(bad_input(format!("no target data sheets remain after excluding donor `{}`", donor_data_id.as_str())));
        }
    }
    Ok(raw_ids)
}

/// Check whether a donor graph plotted all donor datasets (`0..donor_cols`) on `donor_data_id`,
/// and whether all of those donor series carried an identical regression overlay template.
fn inspect_donor_graph_series_template(
    donor_graph: &GraphSheet,
    donor_data_id: &SheetId,
    donor_cols: usize,
) -> (bool, Option<RegressionOverlaySpec>) {
    let donor_series: Vec<&curvebook_doc::SeriesSpec> = donor_graph.spec.series.iter().filter(|s| s.source_sheet_id == *donor_data_id).collect();
    if donor_series.is_empty() || donor_cols == 0 {
        return (false, None);
    }
    let covered: HashSet<usize> = donor_series.iter().map(|s| s.data_set_index).collect();
    let covers_all = (0..donor_cols).all(|idx| covered.contains(&idx));

    let first_ov = donor_series.first().and_then(|s| s.regression_overlay.as_ref());
    let uniform_ov = first_ov.and_then(|ov| donor_series.iter().all(|s| s.regression_overlay.as_ref() == Some(ov)).then(|| ov.clone()));
    (covers_all, uniform_ov)
}

fn reset_axis_manual_limits(axis: &mut AxisSpec, axis_name: &str, graph_id: &SheetId, warnings: &mut Vec<String>) {
    if axis.segments.len() == 1 {
        if let Some(seg) = axis.segments.first_mut() {
            seg.min = None;
            seg.max = None;
        }
    } else if axis.segments.len() >= 2 && axis.segments.iter().any(|s| s.min.is_some() || s.max.is_some()) {
        warnings.push(format!("Graph `{}` has a multi-segment broken {axis_name} axis; manual segment bounds were preserved", graph_id.as_str()));
    }
}

fn warn_missing_info_hooks(
    hooks: &[HookSource],
    owner_label: &str,
    donor_info_id: Option<&SheetId>,
    target_info_id: Option<&SheetId>,
    doc: &ProjectDocument,
    warnings: &mut Vec<String>,
) {
    let target_info = target_info_id.and_then(|id| doc.info_sheet(id));
    for hook in hooks {
        let HookSource::InfoConstant { info_sheet_id, constant_name } = hook else {
            continue;
        };
        if let (Some(d_info), Some(hook_info)) = (donor_info_id, info_sheet_id.as_ref())
            && hook_info == d_info
            && target_info_id.is_none()
        {
            warnings.push(format!(
                "{owner_label} references Info constant `{constant_name}` from donor InfoSheet `{}` because the target table has no paired InfoSheet",
                d_info.as_str()
            ));
            continue;
        }
        if let Some(t_info) = target_info {
            let targets_this_info = info_sheet_id.as_ref().is_none_or(|id| id == &t_info.id);
            if targets_this_info && !t_info.constants.iter().any(|c| c.name.eq_ignore_ascii_case(constant_name.trim())) {
                warnings.push(format!(
                    "{owner_label} references Info constant `{constant_name}`, which is not defined on target InfoSheet `{}`",
                    t_info.id.as_str()
                ));
            }
        }
    }
}

/// Remove untouched uninitialized placeholder graphs bound solely to `target_data_id` that are
/// not referenced by any layout sheet. Returns the removed graph IDs.
fn remove_uninitialized_placeholder_graphs(doc: &mut ProjectDocument, target_data_id: &SheetId, protected_ids: &HashSet<SheetId>) -> Vec<String> {
    let layout_referenced: HashSet<SheetId> = doc
        .layout_sheets
        .iter()
        .flat_map(|ls| ls.spec.items.iter())
        .filter_map(|item| match item {
            LayoutItem::LiveGraph { graph_sheet_id, .. } => Some(graph_sheet_id.clone()),
            _ => None,
        })
        .collect();

    let mut removed = Vec::new();
    doc.graph_sheets.retain(|gs| {
        let is_placeholder = !gs.initialized
            && gs.spec.primary_source_sheet_id == *target_data_id
            && !protected_ids.contains(&gs.id)
            && !layout_referenced.contains(&gs.id);
        if is_placeholder {
            removed.push(gs.id.as_str().to_owned());
            false
        } else {
            true
        }
    });
    if !removed.is_empty() {
        doc.prune_dangling_axis_link_members();
    }
    removed
}

struct CollectedPipelineDonor {
    donor_data_id: SheetId,
    donor_ds: DataSheet,
    donor_results: Vec<ResultSheet>,
    donor_graphs: Vec<GraphSheet>,
    donor_layouts: Vec<LayoutSheet>,
    extracted_linked: Vec<String>,
    external_warnings: Vec<String>,
}

fn collect_pipeline_donor(
    donor_doc: &ProjectDocument,
    raw_donor_id: &SheetId,
    apply_analyses: bool,
    apply_graphs: bool,
    apply_layouts: bool,
    external_warnings: Vec<String>,
) -> Result<CollectedPipelineDonor, EngineError> {
    let donor_data_id = resolve_family_root_data_id(donor_doc, raw_donor_id)?;
    let donor_ds: DataSheet = donor_doc
        .data_sheet(&donor_data_id)
        .cloned()
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("donor data sheet `{}` not found", donor_data_id.as_str())))?;
    let donor_results = if apply_analyses { collect_donor_live_results(donor_doc, &donor_data_id) } else { Vec::new() };
    let mut donor_family_map: BTreeMap<SheetId, SheetId> = BTreeMap::from([(donor_data_id.clone(), donor_data_id.clone())]);
    if let Some(ref d_info) = donor_ds.info_sheet_id {
        donor_family_map.insert(d_info.clone(), d_info.clone());
    }
    for rs in &donor_results {
        donor_family_map.insert(rs.id.clone(), rs.id.clone());
    }
    let donor_graphs = if apply_graphs { collect_donor_graphs(donor_doc, &donor_family_map) } else { Vec::new() };
    for gs in &donor_graphs {
        donor_family_map.insert(gs.id.clone(), gs.id.clone());
    }
    let donor_layouts = if apply_layouts { collect_donor_layouts(donor_doc, &donor_family_map) } else { Vec::new() };
    let donor_result_id_set: HashSet<SheetId> = donor_results.iter().map(|r| r.id.clone()).collect();
    let extracted_linked = donor_has_extracted_result_data_sheets(donor_doc, &donor_result_id_set);
    Ok(CollectedPipelineDonor { donor_data_id, donor_ds, donor_results, donor_graphs, donor_layouts, extracted_linked, external_warnings })
}

struct AppliedResultsContext<'a> {
    donor_ds: &'a DataSheet,
    donor_results: &'a [ResultSheet],
    target_ds: &'a DataSheet,
    id_map: &'a BTreeMap<SheetId, SheetId>,
    col_plan: &'a ConversionColPlan,
    donor_meta: &'a SourceRemapMeta,
}

fn reconcile_applied_results(
    doc: &mut ProjectDocument,
    result_ids: &[String],
    ctx: &AppliedResultsContext<'_>,
    all_dirty_seeds: &mut Vec<SheetId>,
    warnings: &mut Vec<String>,
) -> Result<(), EngineError> {
    let target_data_id = &ctx.target_ds.id;
    let reverse_result_map: HashMap<SheetId, &ResultSheet> =
        ctx.donor_results.iter().filter_map(|dr| ctx.id_map.get(&dr.id).map(|new_id| (new_id.clone(), dr))).collect();
    let mut sheet_plans: HashMap<SheetId, (ConversionColPlan, SourceRemapMeta)> =
        HashMap::from([(target_data_id.clone(), (ctx.col_plan.clone(), ctx.donor_meta.clone()))]);

    for created_res_str in result_ids {
        let created_res_id = SheetId::new(created_res_str.as_str());
        let mut updated_spec = {
            let Some(rs) = doc.result_sheet_mut(&created_res_id) else {
                continue;
            };
            rs.eliminated_outliers.clear();
            rs.analysis.clone()
        };

        let old_spec_snapshot = updated_spec.clone();
        if let Some(src_id) = updated_spec.source_sheet_id.clone()
            && let Some((src_plan, src_meta)) = sheet_plans.get(&src_id).cloned()
        {
            if let Err(reason) = remap_analysis_spec_for_conversion(&mut updated_spec, &src_id, &src_plan, &src_meta, warnings) {
                return Err(bad_input(format!(
                    "cannot apply analysis `{}` to target table `{}`: {reason}",
                    updated_spec.effective_title(),
                    target_data_id.as_str()
                ))
                .with_remediation("Check that the target table contains all columns referenced by the donor analysis."));
            }
            if src_id == *target_data_id {
                validate_and_resolve_spec_for_sheet(ctx.target_ds, &mut updated_spec, None)?;
            }
            if let Some(donor_rs) = reverse_result_map.get(&created_res_id)
                && let Some(ref az) = donor_rs.analyzable_data
            {
                let out_kind = predicted_transform_output_kind(&updated_spec, src_plan.target_table_kind);
                let out_meta = SourceRemapMeta::from_data_sheet(az);
                if let Some(derived_plan) = derive_transform_output_col_plan(&old_spec_snapshot, &updated_spec, &src_plan, &src_meta, out_kind) {
                    sheet_plans.insert(created_res_id.clone(), (derived_plan, out_meta));
                }
            }
        }

        let hooks = updated_spec.kind.hooked_sources();
        warn_missing_info_hooks(
            &hooks,
            &format!("Analysis `{}`", updated_spec.effective_title()),
            ctx.donor_ds.info_sheet_id.as_ref(),
            ctx.target_ds.info_sheet_id.as_ref(),
            doc,
            warnings,
        );

        if let Some(rs) = doc.result_sheet_mut(&created_res_id) {
            rs.analysis = updated_spec;
            rs.frozen = false;
            rs.status = curvebook_doc::ResultStatus::Dirty;
        }
        all_dirty_seeds.push(created_res_id);
    }
    Ok(())
}

struct ApplyPipelineFlags {
    apply_analyses: bool,
    apply_graphs: bool,
    apply_layouts: bool,
    replace_uninitialized_graphs: bool,
    reset_manual_axis_limits: bool,
}

fn resolve_apply_pipeline_flags(parsed: &ApplyPipelineParams) -> Result<ApplyPipelineFlags, EngineError> {
    let apply_analyses = parsed.apply_analyses.unwrap_or(true);
    let apply_graphs = parsed.apply_graphs.unwrap_or(true);
    let apply_layouts = parsed.apply_layouts.unwrap_or(false);
    if !apply_graphs {
        if parsed.replace_uninitialized_graphs.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr(
                "/replace_uninitialized_graphs",
                "`replace_uninitialized_graphs` requires `apply_graphs: true`",
            ));
        }
        if parsed.reset_manual_axis_limits.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/reset_manual_axis_limits", "`reset_manual_axis_limits` requires `apply_graphs: true`"));
        }
    }
    if !apply_analyses && !apply_graphs && !apply_layouts {
        return Err(bad_input("at least one of `apply_analyses`, `apply_graphs`, or `apply_layouts` must be true"));
    }
    Ok(ApplyPipelineFlags {
        apply_analyses,
        apply_graphs,
        apply_layouts,
        replace_uninitialized_graphs: parsed.replace_uninitialized_graphs.unwrap_or(true),
        reset_manual_axis_limits: parsed.reset_manual_axis_limits.unwrap_or(true),
    })
}

pub(crate) fn exec_sheet_apply_pipeline(ctx: &mut Ctx<'_>, parsed: ApplyPipelineParams) -> Result<CommandOutcome, EngineError> {
    let ApplyPipelineFlags { apply_analyses, apply_graphs, apply_layouts, replace_uninitialized_graphs, reset_manual_axis_limits } =
        resolve_apply_pipeline_flags(&parsed)?;

    let external_donor = match parsed.donor_path.as_deref() {
        Some(donor_path) => Some(ctx.session.path_policy.open_donor_document_via_policy(donor_path)?),
        None => None,
    };

    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let raw_donor_id = parse_sheet_id(&parsed.donor_sheet_id)?;
    let CollectedPipelineDonor { donor_data_id, donor_ds, donor_results, donor_graphs, donor_layouts, extracted_linked, external_warnings } =
        match external_donor.as_ref() {
            Some((ext, w)) => collect_pipeline_donor(ext, &raw_donor_id, apply_analyses, apply_graphs, apply_layouts, w.clone())?,
            None => collect_pipeline_donor(doc, &raw_donor_id, apply_analyses, apply_graphs, apply_layouts, Vec::new())?,
        };
    let donor_kind = donor_ds.kind();
    let donor_cols = donor_ds.archetype.column_count();

    let target_ids = resolve_target_sheet_ids(&parsed, &donor_data_id, external_donor.is_some())?;
    let mut target_sheets: Vec<DataSheet> = Vec::with_capacity(target_ids.len());
    for tid in &target_ids {
        let Some(tds) = doc.data_sheet(tid) else {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("target data sheet `{}` not found", tid.as_str())));
        };
        if tds.kind() != donor_kind {
            return Err(bad_input(format!(
                "target data sheet `{}` ({:?}) does not match donor `{}` archetype ({donor_kind:?})",
                tid.as_str(),
                tds.kind(),
                donor_data_id.as_str()
            ))
            .with_remediation("Select target data tables with the same table archetype as the donor table."));
        }
        target_sheets.push(tds.clone());
    }

    let per_target_additions = donor_results.len().saturating_add(donor_graphs.len()).saturating_add(donor_layouts.len());
    if per_target_additions == 0 {
        return Err(bad_input(format!("donor `{}` has no live analyses, initialized graphs, or layouts to apply", donor_data_id.as_str()))
            .with_remediation("Run at least one live analysis or initialize a graph on the donor table before applying its pipeline."));
    }

    let total_new_sheets = per_target_additions.saturating_mul(target_sheets.len());
    let projected_total = doc.total_sheet_count().saturating_add(total_new_sheets);
    if projected_total > MAX_SHEETS_PER_PROJECT {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!(
                "applying pipeline to {} target table(s) would reach {projected_total} sheets (limit {MAX_SHEETS_PER_PROJECT})",
                target_sheets.len()
            ),
        ));
    }

    let mut warnings: Vec<String> = external_warnings;
    if !extracted_linked.is_empty() {
        warnings.push(format!(
            "Donor pipeline has extracted result table(s) ({}) linked via internal regions; extracted data tables are not automatically duplicated",
            extracted_linked.join(", ")
        ));
    }

    let donor_graph_templates: HashMap<SheetId, (bool, Option<RegressionOverlaySpec>, Option<curvebook_doc::SeriesSpec>)> = donor_graphs
        .iter()
        .map(|gs| {
            let (covers_all, uniform_ov) = inspect_donor_graph_series_template(gs, &donor_data_id, donor_cols);
            let sample_series = gs.spec.series.iter().find(|s| s.source_sheet_id == donor_data_id).cloned();
            (gs.id.clone(), (covers_all, uniform_ov, sample_series))
        })
        .collect();

    let clean_prefix = parsed.prefix.as_deref().filter(|s| !s.trim().is_empty()).map(str::trim_start);

    // For external donors, copy referenced image assets (`CB-1517`) and snapshot host IDs so
    // unmapped external references are isolated rather than binding to unrelated host sheets (`CB-1516`).
    let host_ids_before: Option<HashSet<String>> = external_donor.as_ref().map(|_| collect_all_sheet_ids(doc));
    let donor_referenced_ids: Option<HashSet<SheetId>> = if let Some((ext_doc, _)) = external_donor.as_ref() {
        copy_referenced_image_assets(doc, ext_doc, &donor_graphs, &donor_layouts)?;
        Some(collect_slice_referenced_sheet_ids(None, &donor_results, &donor_graphs, &donor_layouts))
    } else {
        None
    };

    let mut reserved: HashSet<String> = HashSet::new();
    let mut all_dirty_seeds: Vec<SheetId> = Vec::new();
    let mut all_created_results: Vec<String> = Vec::new();
    let mut all_created_graphs: Vec<String> = Vec::new();
    let mut all_created_layouts: Vec<String> = Vec::new();
    let mut target_reports: Vec<serde_json::Value> = Vec::with_capacity(target_sheets.len());

    for target_ds in &target_sheets {
        let target_data_id = target_ds.id.clone();
        let target_cols = target_ds.archetype.column_count();
        let title_naming = match clean_prefix {
            Some(p) => TitleNaming::Prefix(p),
            None => TitleNaming::Suffix(&target_ds.title),
        };

        let mut id_map: BTreeMap<SheetId, SheetId> = BTreeMap::from([(donor_data_id.clone(), target_data_id.clone())]);
        if let (Some(d_info), Some(t_info)) = (&donor_ds.info_sheet_id, &target_ds.info_sheet_id) {
            id_map.insert(d_info.clone(), t_info.clone());
        }

        let mut isolation_map: Option<BTreeMap<SheetId, SheetId>> = None;
        if let (Some(host_ids), Some(donor_refs)) = (host_ids_before.as_ref(), donor_referenced_ids.as_ref()) {
            let mut mapped_keys: HashSet<SheetId> = id_map.keys().cloned().collect();
            mapped_keys.extend(donor_results.iter().map(|r| r.id.clone()));
            mapped_keys.extend(donor_graphs.iter().map(|g| g.id.clone()));
            mapped_keys.extend(donor_layouts.iter().map(|l| l.id.clone()));
            let mut isolation_reserved: HashSet<String> = host_ids.clone();
            isolation_reserved.extend(reserved.iter().cloned());
            let (iso_map, iso_warnings) = plan_external_donor_isolation_remap(host_ids, &mapped_keys, donor_refs, &mut isolation_reserved)?;
            reserved.extend(iso_map.values().map(|id| id.as_str().to_owned()));
            if !iso_map.is_empty() {
                isolation_map = Some(iso_map);
            }
            warnings.extend(iso_warnings);
        }

        let (col_plan, plan_warnings) = ConversionColPlan::between_same_kind_sheets(&donor_ds, target_ds);
        let donor_meta = SourceRemapMeta::from_data_sheet(&donor_ds);
        warnings.extend(plan_warnings);

        let id_prefix = target_data_id.as_str();
        let result_ids = if apply_analyses && !donor_results.is_empty() {
            let opts = CloneResultsOptions { id_prefix, clear_results: true, title_naming };
            clone_downstream_results_from_slice(doc, &donor_results, &mut id_map, isolation_map.as_ref(), &mut reserved, opts)?
        } else {
            Vec::new()
        };

        reconcile_applied_results(
            doc,
            &result_ids,
            &AppliedResultsContext {
                donor_ds: &donor_ds,
                donor_results: &donor_results,
                target_ds,
                id_map: &id_map,
                col_plan: &col_plan,
                donor_meta: &donor_meta,
            },
            &mut all_dirty_seeds,
            &mut warnings,
        )?;

        // Track donor_graph_id -> new_graph_id so we can inspect series template metadata.
        let graph_ids = if apply_graphs && !donor_graphs.is_empty() {
            clone_downstream_graphs_from_slice(doc, &donor_graphs, &mut id_map, isolation_map.as_ref(), &mut reserved, id_prefix, title_naming)?
        } else {
            Vec::new()
        };

        let reverse_graph_map: HashMap<SheetId, SheetId> =
            donor_graphs.iter().filter_map(|dg| id_map.get(&dg.id).map(|new_id| (new_id.clone(), dg.id.clone()))).collect();

        for created_graph_str in &graph_ids {
            let created_graph_id = SheetId::new(created_graph_str.as_str());
            let donor_graph_id = reverse_graph_map.get(&created_graph_id).cloned();
            let template_info = donor_graph_id.as_ref().and_then(|dgid| donor_graph_templates.get(dgid));

            let mut graph_hooks = Vec::new();
            let doc_results_snapshot = if doc.graph_sheet(&created_graph_id).is_some_and(|g| !g.spec.comparisons.is_empty()) {
                doc.result_sheets.clone()
            } else {
                Vec::new()
            };
            if let Some(gs) = doc.graph_sheet_mut(&created_graph_id) {
                gs.spec.point_overrides.clear();
                let graph_ctx =
                    GraphRemapContext { converted_bounds: None, result_sheets: &doc_results_snapshot, source_row_count: donor_meta.row_count };
                remap_graph_spec_for_conversion(&mut gs.spec, &target_data_id, &col_plan, &graph_ctx, &mut warnings, &created_graph_id);

                // Extend series when the target structured table has more datasets than the donor.
                if !matches!(target_ds.archetype, TableArchetype::MultipleVariables(_))
                    && target_cols > donor_cols
                    && let Some((true, uniform_ov, sample_series)) = template_info
                {
                    let remapped_ov = uniform_ov.as_ref().map(|ov| {
                        let mut cloned_ov = ov.clone();
                        if let Some(mapped_res) = id_map.get(&cloned_ov.result_sheet_id) {
                            cloned_ov.result_sheet_id = mapped_res.clone();
                        }
                        cloned_ov
                    });
                    for extra_col in 0..target_cols {
                        if gs.spec.series.iter().any(|s| s.source_sheet_id == target_data_id && s.data_set_index == extra_col) {
                            continue;
                        }
                        let mut extra = default_series_like(&gs.spec, extra_col);
                        extra.source_sheet_id = target_data_id.clone();
                        if let Some(sample) = sample_series {
                            extra.y_error_bars = sample.y_error_bars;
                            extra.x_error_bars = sample.x_error_bars;
                            extra.show_raw_data = sample.show_raw_data;
                        }
                        if let Some(ref ov) = remapped_ov {
                            extra.regression_overlay = Some(ov.clone());
                        }
                        gs.spec.series.push(extra);
                    }
                }

                if reset_manual_axis_limits {
                    reset_axis_manual_limits(&mut gs.spec.x_axis, "X", &created_graph_id, &mut warnings);
                    reset_axis_manual_limits(&mut gs.spec.y_axis, "Y", &created_graph_id, &mut warnings);
                    if let Some(ref mut y2) = gs.spec.y2_axis {
                        reset_axis_manual_limits(y2, "Y2", &created_graph_id, &mut warnings);
                    }
                }
                graph_hooks = gs.spec.inline_hooks();
            }

            warn_missing_info_hooks(
                &graph_hooks,
                &format!("Graph `{}`", created_graph_id.as_str()),
                donor_ds.info_sheet_id.as_ref(),
                target_ds.info_sheet_id.as_ref(),
                doc,
                &mut warnings,
            );
            all_dirty_seeds.push(created_graph_id);
        }

        let replaced_graph_ids = if replace_uninitialized_graphs && !graph_ids.is_empty() {
            let protected: HashSet<SheetId> = graph_ids.iter().map(|s| SheetId::new(s.as_str())).collect();
            remove_uninitialized_placeholder_graphs(doc, &target_data_id, &protected)
        } else {
            Vec::new()
        };

        let layout_ids = if apply_layouts && !donor_layouts.is_empty() {
            clone_downstream_layouts_from_slice(doc, &donor_layouts, &id_map, isolation_map.as_ref(), &mut reserved, id_prefix, title_naming)?
        } else {
            Vec::new()
        };

        all_created_results.extend(result_ids.iter().cloned());
        all_created_graphs.extend(graph_ids.iter().cloned());
        all_created_layouts.extend(layout_ids.iter().cloned());

        target_reports.push(json!({
            "target_sheet_id": target_data_id.as_str(),
            "result_sheet_ids": result_ids,
            "graph_sheet_ids": graph_ids,
            "layout_sheet_ids": layout_ids,
            "replaced_graph_ids": replaced_graph_ids,
        }));
    }

    let (recalc, link_warnings) =
        recalculate_dirty_with_links_and_warnings(doc, &all_dirty_seeds, None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;

    if let Some(focus_id_str) = all_created_graphs.first().or_else(|| all_created_results.first()).or_else(|| all_created_layouts.first()) {
        let focus_id = SheetId::new(focus_id_str.as_str());
        let _ = doc.select_in_navigator(&focus_id);
    }

    let mut payload = json!({
        "donor_sheet_id": donor_data_id.as_str(),
        "target_sheet_ids": target_sheets.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        "result_sheet_ids": all_created_results,
        "graph_sheet_ids": all_created_graphs,
        "layout_sheet_ids": all_created_layouts,
        "targets": target_reports,
    });
    if let Some(ref dp) = parsed.donor_path
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert(String::from("donor_path"), json!(dp));
    }
    let mut outcome = CommandOutcome::mutated(
        "sheet.applyPipeline",
        format!("applied pipeline from `{}` to {} target table(s)", donor_data_id.as_str(), target_sheets.len()),
        payload,
    );
    outcome.warnings.extend(warnings);
    recalc.attach_to_outcome(&mut outcome, link_warnings);
    Ok(outcome)
}
