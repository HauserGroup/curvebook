//! Apply an existing data table's downstream analysis, graph, and optional layout pipeline
//! onto one or more already-populated data tables (`sheet.applyPipeline`, `R24.9`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AxisSpec, DataSheet, DescriptiveSpec, ErrorCode, GraphSheet, HookSource, LayoutItem, LayoutSheet, LinkSource,
    MAX_SHEETS_PER_PROJECT, ProjectDocument, RegressionOverlaySpec, ResultSheet, SheetId, SurvivalAnalysisSpec, TableArchetype, TableKind,
    TwoGroupMethod,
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
    ConversionColPlan, GraphRemapContext, POISON_COL_SENTINEL, RowMap, SourceRemapMeta, derive_transform_output_col_plan,
    graph_references_sheet_or_results, predicted_transform_output_kind, remap_analysis_spec_for_conversion,
    remap_dependents_for_row_edit_with_source, remap_graph_spec_for_conversion, remap_layout_live_tables_for_col_plan,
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

struct ReconciledPipelinePlans {
    sheet_plans: Vec<(SheetId, ConversionColPlan, SourceRemapMeta)>,
    renumbered_results: Vec<(SheetId, Vec<usize>, bool, BTreeSet<String>)>,
}

fn extract_plan_col_mapping(plan: &ConversionColPlan, sheet_id: &SheetId, meta: &SourceRemapMeta) -> Vec<usize> {
    let mut scratch_warnings = Vec::new();
    (0..plan.cols.len())
        .map(|c| {
            let Ok(mut probe) =
                AnalysisSpec::new(SheetId::new("__probe"), sheet_id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))
            else {
                return POISON_COL_SENTINEL;
            };
            probe.selected_data_sets = vec![c];
            match remap_analysis_spec_for_conversion(&mut probe, sheet_id, plan, meta, &mut scratch_warnings) {
                Ok(()) => probe.selected_data_sets.first().copied().unwrap_or(POISON_COL_SENTINEL),
                Err(_) => POISON_COL_SENTINEL,
            }
        })
        .collect()
}

fn plan_mapping_is_identity(mapping: &[usize], converted_col_count: usize) -> bool {
    mapping.len() == converted_col_count && mapping.iter().enumerate().all(|(i, &m)| i == m)
}

fn result_numbers_values_by_column(spec: &AnalysisSpec, plan: &ConversionColPlan, meta: &SourceRemapMeta) -> bool {
    let is_variables_table = plan.target_table_kind == TableKind::MultipleVariables;
    match &spec.kind {
        AnalysisKind::NonlinearRegression(fit) => fit.plot_distribution.is_none() && !is_variables_table,
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. }) => false,
        AnalysisKind::Survival(_) | AnalysisKind::CompetingRisks(_) => !is_variables_table,
        AnalysisKind::TwoGroupComparison(two) if is_variables_table => {
            let is_one_sample = matches!(
                two.method,
                TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. } | TwoGroupMethod::OneSampleRatioT { .. }
            );
            if is_one_sample {
                return true;
            }
            let is_numeric = |column: &usize| meta.mv_numeric_cols.contains(column);
            let all: Vec<usize> = (0..plan.cols.len()).collect();
            let analysed = if spec.selected_data_sets.is_empty() { &all } else { &spec.selected_data_sets };
            two.mv_group_column.is_none() && two.mv_response_column.is_none() && analysed.iter().all(is_numeric)
        }
        _ => true,
    }
}

fn archetype_row_titles(arch: &TableArchetype) -> &[String] {
    match arch {
        TableArchetype::Grouped(t) => &t.row_titles,
        TableArchetype::Contingency(t) => &t.row_titles,
        TableArchetype::Xy(t) => &t.row_titles,
        TableArchetype::Column(t) => &t.row_titles,
        TableArchetype::Survival(t) => &t.row_titles,
        TableArchetype::PartsOfWhole(t) => &t.slice_labels,
        TableArchetype::MultipleVariables(t) => &t.row_titles,
        TableArchetype::Nested(t) => &t.row_titles,
    }
}

fn display_row_label(raw: &str, index: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() { format!("row {index}") } else { trimmed.to_owned() }
}

/// Build an ordered sequence of [`RowMap`] steps reconciling row-title reordering and row-count
/// differences between same-kind `Grouped` or `Contingency` donor and target tables (`F13`).
fn plan_same_kind_row_maps(donor_ds: &DataSheet, target_ds: &DataSheet) -> (Vec<RowMap>, Vec<String>) {
    if !matches!(donor_ds.kind(), TableKind::Grouped | TableKind::Contingency) || donor_ds.kind() != target_ds.kind() {
        return (Vec::new(), Vec::new());
    }
    let donor_rows = donor_ds.archetype.row_count();
    let target_rows = target_ds.archetype.row_count();
    if donor_rows == 0 {
        return (Vec::new(), Vec::new());
    }

    let d_titles = archetype_row_titles(&donor_ds.archetype);
    let t_titles = archetype_row_titles(&target_ds.archetype);
    let donor_row_title = |r: usize| d_titles.get(r).map_or("", String::as_str);
    let target_row_title = |r: usize| t_titles.get(r).map_or("", String::as_str);
    let norm = |raw: &str| {
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_lowercase())
    };

    let mut donor_counts: HashMap<String, usize> = HashMap::new();
    for r in 0..donor_rows {
        if let Some(key) = norm(donor_row_title(r)) {
            *donor_counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut target_counts: HashMap<String, usize> = HashMap::new();
    for r in 0..target_rows {
        if let Some(key) = norm(target_row_title(r)) {
            *target_counts.entry(key).or_insert(0) += 1;
        }
    }

    let mut matched: Vec<Option<usize>> = vec![None; donor_rows];
    let mut used_target: HashSet<usize> = HashSet::new();

    // Pass 1: unique trimmed case-insensitive row-title match.
    for (dr, slot) in matched.iter_mut().enumerate() {
        let Some(key) = norm(donor_row_title(dr)) else {
            continue;
        };
        if donor_counts.get(&key).copied().unwrap_or(0) == 1
            && target_counts.get(&key).copied().unwrap_or(0) == 1
            && let Some(tr) =
                (0..target_rows).find(|&idx| !used_target.contains(&idx) && norm(target_row_title(idx)).as_deref() == Some(key.as_str()))
        {
            *slot = Some(tr);
            used_target.insert(tr);
        }
    }

    // Pass 2: positional fallback for unmatched donor rows whose positional target index is free.
    let mut fallback_pairs: Vec<(usize, String, String)> = Vec::new();
    for (dr, slot) in matched.iter_mut().enumerate() {
        if slot.is_some() {
            continue;
        }
        if dr < target_rows && !used_target.contains(&dr) {
            *slot = Some(dr);
            used_target.insert(dr);
            let d_raw = donor_row_title(dr);
            let t_raw = target_row_title(dr);
            if norm(d_raw).is_some() || norm(t_raw).is_some() {
                fallback_pairs.push((dr, display_row_label(d_raw, dr), display_row_label(t_raw, dr)));
            }
        }
    }

    let mut warnings = Vec::new();
    if !fallback_pairs.is_empty() {
        let mapped: Vec<String> = fallback_pairs.into_iter().map(|(idx, src, dst)| format!("`{src}` -> `{dst}` (row {idx})")).collect();
        warnings.push(format!(
            "{} table `{}`: fell back to positional row matching because source row title(s) had no unique match in target: {}",
            target_ds.kind().label(),
            target_ds.id.as_str(),
            mapped.join(", ")
        ));
    }

    let unmatched_donor: Vec<String> =
        matched.iter().enumerate().filter(|(_, m)| m.is_none()).map(|(dr, _)| display_row_label(donor_row_title(dr), dr)).collect();
    let added_target: Vec<String> =
        (0..target_rows).filter(|tr| !used_target.contains(tr)).map(|tr| display_row_label(target_row_title(tr), tr)).collect();
    if donor_rows != target_rows || !unmatched_donor.is_empty() {
        let mut details = Vec::new();
        if !added_target.is_empty() {
            let listed: Vec<String> = added_target.into_iter().map(|t| format!("`{t}`")).collect();
            details.push(format!("added: {}", listed.join(", ")));
        }
        if !unmatched_donor.is_empty() {
            let listed: Vec<String> = unmatched_donor.into_iter().map(|t| format!("`{t}`")).collect();
            details.push(format!("unmatched: {}", listed.join(", ")));
        }
        let suffix = if details.is_empty() { String::new() } else { format!(" ({})", details.join("; ")) };
        warnings.push(format!(
            "{} table `{}`: row count changed from {donor_rows} to {target_rows}{suffix}",
            target_ds.kind().label(),
            target_ds.id.as_str()
        ));
    }

    let mut steps: Vec<RowMap> = Vec::new();
    let deleted_rows_sorted: Vec<usize> = matched.iter().enumerate().filter_map(|(dr, m)| m.is_none().then_some(dr)).collect();
    if !deleted_rows_sorted.is_empty() {
        steps.push(RowMap::Delete { deleted_rows_sorted, old_rows: donor_rows });
    }
    let surviving: Vec<usize> = matched.into_iter().flatten().collect();
    let surviving_count = surviving.len();
    if surviving_count < target_rows {
        steps.push(RowMap::Insert { start_row: surviving_count, count: target_rows - surviving_count, old_rows: surviving_count });
    }
    if target_rows > 0 {
        let mut inv_perm = Vec::with_capacity(target_rows);
        inv_perm.extend_from_slice(&surviving);
        for tr in 0..target_rows {
            if !used_target.contains(&tr) {
                inv_perm.push(tr);
            }
        }
        if inv_perm.len() == target_rows && inv_perm.iter().enumerate().any(|(i, &dst)| i != dst) {
            steps.push(RowMap::Permute { inv_perm });
        }
    }
    (steps, warnings)
}

/// Apply `row_maps` strictly to the newly created `(result_ids, graph_ids, layout_ids)` for
/// `target_ds` so pre-existing sheets on `target_ds` are never disturbed (`F13`, `F35`, `F50`).
fn apply_row_maps_to_created_sheets(
    doc: &mut ProjectDocument,
    donor_ds: &DataSheet,
    target_ds: &DataSheet,
    created: (&[String], &[String], &[String]),
    tabless_transform_data: &HashMap<SheetId, DataSheet>,
    row_maps: &[RowMap],
    warnings: &mut Vec<String>,
) -> Result<(), EngineError> {
    let (result_ids, graph_ids, layout_ids) = created;
    if row_maps.is_empty() || (result_ids.is_empty() && graph_ids.is_empty() && layout_ids.is_empty()) {
        return Ok(());
    }
    let mut scoped = ProjectDocument::new("scoped-row-remap")?;
    scoped.data_sheets.push(target_ds.clone());
    let mut seeded_tabless: HashSet<SheetId> = HashSet::new();
    for rid in result_ids.iter().map(|s| SheetId::new(s.as_str())) {
        if let Some(rs) = doc.result_sheet(&rid) {
            let mut cloned = rs.clone();
            if cloned.analyzable_data.is_none()
                && let Some(donor_data) = tabless_transform_data.get(&rid)
            {
                cloned.analyzable_data = Some(donor_data.clone());
                seeded_tabless.insert(rid);
            }
            scoped.result_sheets.push(cloned);
        }
    }
    for gid in graph_ids.iter().map(|s| SheetId::new(s.as_str())) {
        if let Some(gs) = doc.graph_sheet(&gid) {
            scoped.graph_sheets.push(gs.clone());
        }
    }
    for lid in layout_ids.iter().map(|s| SheetId::new(s.as_str())) {
        if let Some(ls) = doc.layout_sheet(&lid) {
            scoped.layout_sheets.push(ls.clone());
        }
    }
    let donor_row_titles = archetype_row_titles(&donor_ds.archetype).to_vec();
    for row_map in row_maps {
        let root_meta =
            matches!(row_map, RowMap::Delete { .. }).then(|| (target_ds.kind(), target_ds.archetype.column_count(), donor_row_titles.clone()));
        remap_dependents_for_row_edit_with_source(&mut scoped, &target_ds.id, root_meta, row_map, warnings)?;
    }
    for mut rs in scoped.result_sheets {
        if seeded_tabless.contains(&rs.id) {
            rs.analyzable_data = None;
        }
        if let Some(slot) = doc.result_sheet_mut(&rs.id) {
            *slot = rs;
        }
    }
    for gs in scoped.graph_sheets {
        if let Some(slot) = doc.graph_sheet_mut(&gs.id) {
            *slot = gs;
        }
    }
    for ls in scoped.layout_sheets {
        if let Some(slot) = doc.layout_sheet_mut(&ls.id) {
            *slot = ls;
        }
    }
    Ok(())
}

/// Remap `LayoutItem::LiveTable::selected_cols` on newly created `layout_ids` across all
/// reconciled source and genuinely tab-less transform column plans (`F35`, `F50`).
fn reconcile_applied_layouts(
    doc: &mut ProjectDocument,
    target_ds: &DataSheet,
    result_ids: &[String],
    layout_ids: &[String],
    reconciled: &ReconciledPipelinePlans,
    tabless_transform_data: &HashMap<SheetId, DataSheet>,
    warnings: &mut Vec<String>,
) -> Result<(), EngineError> {
    if layout_ids.is_empty() || reconciled.sheet_plans.is_empty() {
        return Ok(());
    }
    let mut scoped = ProjectDocument::new("scoped-layout-col-remap")?;
    scoped.data_sheets.push(target_ds.clone());
    for rid in result_ids.iter().map(|s| SheetId::new(s.as_str())) {
        if let Some(rs) = doc.result_sheet(&rid) {
            let mut cloned = rs.clone();
            if cloned.analyzable_data.is_none()
                && let Some(donor_data) = tabless_transform_data.get(&rid)
            {
                cloned.analyzable_data = Some(donor_data.clone());
            }
            scoped.result_sheets.push(cloned);
        }
    }
    for lid in layout_ids.iter().map(|s| SheetId::new(s.as_str())) {
        if let Some(ls) = doc.layout_sheet(&lid) {
            scoped.layout_sheets.push(ls.clone());
        }
    }
    for (plan_sheet_id, plan, meta) in &reconciled.sheet_plans {
        let override_ds = if *plan_sheet_id == target_ds.id || plan.target_table_kind == target_ds.kind() {
            Some(target_ds)
        } else {
            tabless_transform_data.get(plan_sheet_id)
        };
        remap_layout_live_tables_for_col_plan(&mut scoped, plan_sheet_id, plan, meta, override_ds, warnings);
    }
    for ls in scoped.layout_sheets {
        if let Some(slot) = doc.layout_sheet_mut(&ls.id) {
            *slot = ls;
        }
    }
    Ok(())
}

fn reconcile_applied_results(
    doc: &mut ProjectDocument,
    result_ids: &[String],
    ctx: &AppliedResultsContext<'_>,
    defer_target_validation: bool,
    all_dirty_seeds: &mut Vec<SheetId>,
    warnings: &mut Vec<String>,
) -> Result<ReconciledPipelinePlans, EngineError> {
    let target_data_id = &ctx.target_ds.id;
    let reverse_result_map: HashMap<SheetId, &ResultSheet> =
        ctx.donor_results.iter().filter_map(|dr| ctx.id_map.get(&dr.id).map(|new_id| (new_id.clone(), dr))).collect();
    let mut sheet_plans_map: HashMap<SheetId, (ConversionColPlan, SourceRemapMeta)> =
        HashMap::from([(target_data_id.clone(), (ctx.col_plan.clone(), ctx.donor_meta.clone()))]);
    let mut sheet_plans_order: Vec<(SheetId, ConversionColPlan, SourceRemapMeta)> =
        vec![(target_data_id.clone(), ctx.col_plan.clone(), ctx.donor_meta.clone())];
    let mut plan_mappings: HashMap<SheetId, Vec<usize>> = HashMap::new();
    let mut renumbered_results: Vec<(SheetId, Vec<usize>, bool, BTreeSet<String>)> = Vec::new();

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
            && let Some((src_plan, src_meta)) = sheet_plans_map.get(&src_id).cloned()
        {
            if let Err(reason) = remap_analysis_spec_for_conversion(&mut updated_spec, &src_id, &src_plan, &src_meta, warnings) {
                return Err(bad_input(format!(
                    "cannot apply analysis `{}` to target table `{}`: {reason}",
                    updated_spec.effective_title(),
                    target_data_id.as_str()
                ))
                .with_remediation("Check that the target table contains all columns referenced by the donor analysis."));
            }
            if src_id == *target_data_id && !defer_target_validation {
                validate_and_resolve_spec_for_sheet(ctx.target_ds, &mut updated_spec, None)?;
            }
            let src_mapping = plan_mappings.entry(src_id.clone()).or_insert_with(|| extract_plan_col_mapping(&src_plan, &src_id, &src_meta)).clone();
            let has_analyzable = reverse_result_map.get(&created_res_id).is_some_and(|dr| dr.analyzable_data.is_some())
                || matches!(updated_spec.kind, AnalysisKind::Transform(_));
            if !plan_mapping_is_identity(&src_mapping, src_plan.converted_col_count)
                && result_numbers_values_by_column(&old_spec_snapshot, &src_plan, &src_meta)
            {
                let per_dataset_keys = reverse_result_map
                    .get(&created_res_id)
                    .map(|dr| curvebook_doc::remap::per_dataset_only_scalar_keys_for_result(dr))
                    .unwrap_or_default();
                renumbered_results.push((created_res_id.clone(), src_mapping, !has_analyzable, per_dataset_keys));
            }
            if let Some(donor_rs) = reverse_result_map.get(&created_res_id)
                && has_analyzable
            {
                let out_kind = predicted_transform_output_kind(&updated_spec, src_plan.target_table_kind);
                let out_meta = donor_rs.analyzable_data.as_ref().map_or_else(|| src_meta.clone(), SourceRemapMeta::from_data_sheet);
                if let Some(derived_plan) = derive_transform_output_col_plan(&old_spec_snapshot, &updated_spec, &src_plan, &src_meta, out_kind) {
                    sheet_plans_map.insert(created_res_id.clone(), (derived_plan.clone(), out_meta.clone()));
                    sheet_plans_order.push((created_res_id.clone(), derived_plan, out_meta));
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
    Ok(ReconciledPipelinePlans { sheet_plans: sheet_plans_order, renumbered_results })
}

struct AppliedGraphsContext<'a> {
    donor_ds: &'a DataSheet,
    donor_cols: usize,
    donor_graphs: &'a [GraphSheet],
    donor_graph_templates: &'a HashMap<SheetId, (bool, Option<RegressionOverlaySpec>, Option<curvebook_doc::SeriesSpec>)>,
    target_ds: &'a DataSheet,
    id_map: &'a BTreeMap<SheetId, SheetId>,
    reconciled: &'a ReconciledPipelinePlans,
    reset_manual_axis_limits: bool,
}

fn reconcile_applied_graphs(
    doc: &mut ProjectDocument,
    graph_ids: &[String],
    ctx: &AppliedGraphsContext<'_>,
    all_dirty_seeds: &mut Vec<SheetId>,
    warnings: &mut Vec<String>,
) {
    let target_data_id = &ctx.target_ds.id;
    let target_cols = ctx.target_ds.archetype.column_count();
    let reverse_graph_map: HashMap<SheetId, SheetId> =
        ctx.donor_graphs.iter().filter_map(|dg| ctx.id_map.get(&dg.id).map(|new_id| (new_id.clone(), dg.id.clone()))).collect();

    for created_graph_str in graph_ids {
        let created_graph_id = SheetId::new(created_graph_str.as_str());
        let donor_graph_id = reverse_graph_map.get(&created_graph_id).cloned();
        let template_info = donor_graph_id.as_ref().and_then(|dgid| ctx.donor_graph_templates.get(dgid));

        let mut graph_hooks = Vec::new();
        let result_sheets = &doc.result_sheets;
        if let Some(gs) = doc.graph_sheets.iter_mut().find(|g| g.id == created_graph_id) {
            gs.spec.point_overrides.clear();
            for (plan_sheet_id, plan, meta) in &ctx.reconciled.sheet_plans {
                if graph_references_sheet_or_results(&gs.spec, plan_sheet_id, result_sheets) {
                    let graph_ctx = GraphRemapContext { converted_bounds: None, result_sheets, source_row_count: meta.row_count };
                    remap_graph_spec_for_conversion(&mut gs.spec, plan_sheet_id, plan, &graph_ctx, warnings, &created_graph_id);
                }
            }
            for (res_id, col_mapping, is_non_transform, _) in &ctx.reconciled.renumbered_results {
                if !*is_non_transform {
                    continue;
                }
                for s in &mut gs.spec.series {
                    if s.source_sheet_id == *res_id
                        && let Some(&mapped) = col_mapping.get(s.data_set_index)
                    {
                        s.data_set_index = mapped;
                    }
                }
            }

            // Extend series when the target structured table has more datasets than the donor.
            if !matches!(ctx.target_ds.archetype, TableArchetype::MultipleVariables(_))
                && target_cols > ctx.donor_cols
                && let Some((true, uniform_ov, sample_series)) = template_info
            {
                let remapped_ov = uniform_ov.as_ref().map(|ov| {
                    let mut cloned_ov = ov.clone();
                    if let Some(mapped_res) = ctx.id_map.get(&cloned_ov.result_sheet_id) {
                        cloned_ov.result_sheet_id = mapped_res.clone();
                    }
                    cloned_ov
                });
                for extra_col in 0..target_cols {
                    if gs.spec.series.iter().any(|s| s.source_sheet_id == *target_data_id && s.data_set_index == extra_col) {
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

            if ctx.reset_manual_axis_limits {
                reset_axis_manual_limits(&mut gs.spec.x_axis, "X", &created_graph_id, warnings);
                reset_axis_manual_limits(&mut gs.spec.y_axis, "Y", &created_graph_id, warnings);
                if let Some(ref mut y2) = gs.spec.y2_axis {
                    reset_axis_manual_limits(y2, "Y2", &created_graph_id, warnings);
                }
            }
            graph_hooks = gs.spec.inline_hooks();
        }

        warn_missing_info_hooks(
            &graph_hooks,
            &format!("Graph `{}`", created_graph_id.as_str()),
            ctx.donor_ds.info_sheet_id.as_ref(),
            ctx.target_ds.info_sheet_id.as_ref(),
            doc,
            warnings,
        );
        all_dirty_seeds.push(created_graph_id);
    }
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
        Some(donor_path) => {
            let (mut ext_doc, ext_warnings) = ctx.session.path_policy.open_donor_document_via_policy(donor_path)?;
            if ext_doc.info_sheets.is_empty() && !ctx.session.doc.info_sheets.is_empty() {
                let mut reserved = collect_all_sheet_ids(&ctx.session.doc);
                reserved.extend(collect_all_sheet_ids(&ext_doc));
                let sentinel = crate::cmd::project::next_collision_free_sheet_id(&SheetId::new("unresolved-info"), &mut reserved)?;
                curvebook_doc::remap::pin_unscoped_info_hooks_with_id(&mut ext_doc, &sentinel);
            } else {
                curvebook_doc::pin_unscoped_info_hooks_in_document(&mut ext_doc);
            }
            Some((ext_doc, ext_warnings))
        }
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
        let (row_maps, row_plan_warnings) = plan_same_kind_row_maps(&donor_ds, target_ds);
        warnings.extend(row_plan_warnings);

        let id_prefix = target_data_id.as_str();
        let result_ids = if apply_analyses && !donor_results.is_empty() {
            let opts = CloneResultsOptions { id_prefix, clear_results: true, title_naming };
            clone_downstream_results_from_slice(doc, &donor_results, &mut id_map, isolation_map.as_ref(), &mut reserved, opts)?
        } else {
            Vec::new()
        };

        let reconciled = reconcile_applied_results(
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
            !row_maps.is_empty(),
            &mut all_dirty_seeds,
            &mut warnings,
        )?;

        let graph_ids = if apply_graphs && !donor_graphs.is_empty() {
            clone_downstream_graphs_from_slice(doc, &donor_graphs, &mut id_map, isolation_map.as_ref(), &mut reserved, id_prefix, title_naming)?
        } else {
            Vec::new()
        };

        reconcile_applied_graphs(
            doc,
            &graph_ids,
            &AppliedGraphsContext {
                donor_ds: &donor_ds,
                donor_cols,
                donor_graphs: &donor_graphs,
                donor_graph_templates: &donor_graph_templates,
                target_ds,
                id_map: &id_map,
                reconciled: &reconciled,
                reset_manual_axis_limits,
            },
            &mut all_dirty_seeds,
            &mut warnings,
        );

        let layout_ids = if apply_layouts && !donor_layouts.is_empty() {
            clone_downstream_layouts_from_slice(doc, &donor_layouts, &id_map, isolation_map.as_ref(), &mut reserved, id_prefix, title_naming)?
        } else {
            Vec::new()
        };

        let tabless_transform_data: HashMap<SheetId, DataSheet> = donor_results
            .iter()
            .filter(|dr| dr.tabs.is_empty() && dr.scalars.is_empty())
            .filter_map(|dr| {
                let new_id = id_map.get(&dr.id)?.clone();
                Some((new_id, dr.analyzable_data.clone()?))
            })
            .collect();

        reconcile_applied_layouts(doc, target_ds, &result_ids, &layout_ids, &reconciled, &tabless_transform_data, &mut warnings)?;

        if !row_maps.is_empty() {
            apply_row_maps_to_created_sheets(
                doc,
                &donor_ds,
                target_ds,
                (&result_ids, &graph_ids, &layout_ids),
                &tabless_transform_data,
                &row_maps,
                &mut warnings,
            )?;
            for created_res_str in &result_ids {
                let created_res_id = SheetId::new(created_res_str.as_str());
                if let Some(rs) = doc.result_sheet_mut(&created_res_id)
                    && rs.analysis.source_sheet_id.as_ref() == Some(&target_data_id)
                {
                    validate_and_resolve_spec_for_sheet(target_ds, &mut rs.analysis, None)?;
                }
            }
        }

        let replaced_graph_ids = if replace_uninitialized_graphs && !graph_ids.is_empty() {
            let protected: HashSet<SheetId> = graph_ids.iter().map(|s| SheetId::new(s.as_str())).collect();
            remove_uninitialized_placeholder_graphs(doc, &target_data_id, &protected)
        } else {
            Vec::new()
        };

        for (res_id, col_mapping, _, per_dataset_keys) in &reconciled.renumbered_results {
            curvebook_doc::remap::renumber_result_quotes_with_keys(doc, res_id, per_dataset_keys, |number| {
                col_mapping.get(number).copied().unwrap_or(number)
            });
        }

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

#[cfg(test)]
mod f13_tests {
    use curvebook_doc::{AnalysisKind, MultiplicityMethod, ResultStatus, SheetId};
    use serde_json::json;

    use crate::Session;

    #[test]
    fn f13_apply_pipeline_renumbers_result_quotes_remaps_grouped_rows_and_transform_graphs() {
        // 1. Renumbers `{{result:r1:0:Mean}}` and remaps graphs plotted on derived transform ResultSheets.
        let mut s = Session::new();
        s.execute("table.importCsv", json!({ "sheet_id": "d1", "archetype": "column", "csv": "A,B\n10,100\n12,102\n14,104\n" })).unwrap();
        s.execute("stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "descriptive_stats" })).unwrap();
        s.execute("transform.run", json!({ "sheet_id": "tx1", "source_sheet_id": "d1", "kind": "normalize" })).unwrap();
        s.execute("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "tx1", "kind": "column", "title": "A={{result:r1:0:Mean}}" })).unwrap();
        // Plot only column 0 ("A") on the derived transform graph.
        let mut doc = s.document().clone();
        doc.graph_sheet_mut(&SheetId::new("g1")).unwrap().spec.series.truncate(1);
        let mut s = Session::from_document(doc);

        s.execute("table.importCsv", json!({ "sheet_id": "d2", "archetype": "column", "csv": "B,A\n200,20\n202,22\n204,24\n" })).unwrap();
        let out = s.execute("sheet.applyPipeline", json!({ "donor_sheet_id": "d1", "sheet_id": "d2" })).unwrap();
        let new_r1 = out.payload["result_sheet_ids"][0].as_str().unwrap();
        let new_g1 = SheetId::new(out.payload["graph_sheet_ids"][0].as_str().unwrap());
        let gs = s.document().graph_sheet(&new_g1).unwrap();
        assert_eq!(gs.spec.title, format!("A={{{{result:{new_r1}:1:Mean}}}}"), "result quote must renumber 0 -> 1 for reordered A");
        assert_eq!(gs.spec.series[0].data_set_index, 1, "derived transform graph series must remap 0 -> 1 for reordered A");

        // 2. Grouped target with reordered rows + extra row remaps FactorialAnova row Dunnett control.
        let mut sg = Session::new();
        sg.execute(
            "table.importCsv",
            json!({ "sheet_id": "gd1", "archetype": "grouped", "replicates": 2, "has_row_titles": true, "csv": ",T1,T1,T2,T2\nCtrl,1,2,3,4\nHigh,10,12,14,16\n" }),
        )
        .unwrap();
        sg.execute(
            "stats.run",
            json!({ "sheet_id": "fa1", "source_sheet_id": "gd1", "kind": "factorial_anova", "control_factor": 0, "multiplicity": "dunnett", "control_column": 0 }),
        )
        .unwrap();
        sg.execute(
            "table.importCsv",
            json!({ "sheet_id": "gd2", "archetype": "grouped", "replicates": 2, "has_row_titles": true, "csv": ",T1,T1,T2,T2\nHigh,10,12,14,16\nMid,5,6,7,8\nCtrl,1,2,3,4\n" }),
        )
        .unwrap();
        let gout = sg.execute("sheet.applyPipeline", json!({ "donor_sheet_id": "gd1", "sheet_id": "gd2" })).unwrap();
        let new_fa = SheetId::new(gout.payload["result_sheet_ids"][0].as_str().unwrap());
        let rs = sg.document().result_sheet(&new_fa).unwrap();
        assert_eq!(rs.status, ResultStatus::UpToDate);
        let AnalysisKind::FactorialAnova(spec) = &rs.analysis.kind else { panic!("expected FactorialAnova") };
        assert_eq!(spec.multiplicity.method, MultiplicityMethod::Dunnett { control_column: 2 }, "Ctrl moved from row 0 to row 2");
    }
}
