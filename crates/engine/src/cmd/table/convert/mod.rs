//! Table archetype conversion planning, dependent-sheet impact analysis, and execution (`table.convertArchetype`).

mod col_plan;
mod impact;
mod remap_analysis;
mod remap_graph;
mod remap_results;
mod remap_rows;

use std::collections::{BTreeMap, HashSet, VecDeque};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BaselineKind, DataSetColumn, DataSheet, DocError, InternalLinkKind, LinkSource, LinkedDataRegion, ProjectDocument,
    SheetId, TableArchetype, TableKind, TransformAnalysisSpec, renumber_result_quotes,
};
use curvebook_transform::{convert_datasheet_archetype, preview_datasheet_conversion};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use self::col_plan::ColMapTarget;
pub(crate) use self::col_plan::ConversionColPlan;
use self::impact::{ConversionImpact, build_enriched_conversion_preview, plan_conversion_impacts, preserve_mappable_incoming_links};
use self::remap_analysis::analysis_references_sheet;
pub(crate) use self::remap_analysis::{SourceRemapMeta, remap_analysis_spec_for_conversion};
use self::remap_graph::{ConvertedSheetBounds, graph_references_sheet};
pub(crate) use self::remap_graph::{GraphRemapContext, remap_graph_spec_for_conversion};
use self::remap_results::{moved_number, numbers_values_by_column, renumber_frozen_result};
pub(crate) use self::remap_rows::{PreselectedCells, RowMap, remap_dependents_for_row_edit};
use super::super::Ctx;
use super::super::helpers::{bad_input, ensure_sheet_not_frozen, parse_sheet_id};
use super::super::project::recalculate_dirty_with_links_and_warnings;
use super::{parse_target_archetype_kind, validate_project_cell_budget_after_change};
use crate::{CommandOutcome, EngineError, ErrorCode, dag};

fn convert_target_kind_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "string",
        "enum": [
            "Column",
            "column",
            "columnar",
            "Grouped",
            "grouped",
            "Xy",
            "XY",
            "xy",
            "Contingency",
            "contingency",
            "MultipleVariables",
            "multiple_variables",
            "multiple-variables",
            "multivariate"
        ]
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConvertArchetypeParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Target table archetype.
    #[schemars(schema_with = "convert_target_kind_schema")]
    pub target_kind: String,
    /// Permit conversion even if subcolumns or incompatible columns are reshaped/dropped (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_lossy: Option<bool>,
    /// Return conversion preview without mutating document (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_only: Option<bool>,
}

/// Reject mutations to `target_sheet_id` that would detach or alter any linked region on a
/// downstream frozen `DataSheet` matching `predicate`.
pub(super) fn ensure_no_frozen_downstream_link_matching(
    doc: &ProjectDocument,
    target_sheet_id: &SheetId,
    mut predicate: impl FnMut(&SheetId, &LinkedDataRegion) -> bool,
) -> Result<(), EngineError> {
    for ds in &doc.data_sheets {
        if ds.id == *target_sheet_id || !ds.frozen {
            continue;
        }
        if ds.linked_regions.iter().any(|region| predicate(&ds.id, region)) {
            return Err(EngineError::from(DocError::SheetFrozen { sheet_id: ds.id.clone() }));
        }
    }
    Ok(())
}

pub(crate) fn exec_convert_archetype(ctx: &mut Ctx<'_>, p: ConvertArchetypeParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&p.sheet_id)?;
    let target_kind = parse_target_archetype_kind(&p.target_kind)?;
    let allow_lossy = p.allow_lossy.unwrap_or(false);
    let preview_only = p.preview_only.unwrap_or(false);

    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let idx = doc
        .data_sheets
        .iter()
        .position(|ds| ds.id == sheet_id)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())))?;

    let target_ds = doc
        .data_sheets
        .get(idx)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())))?;
    if preview_only {
        let base_preview = preview_datasheet_conversion(target_ds, target_kind)?;
        let impact = plan_conversion_impacts(doc, target_ds, target_kind);
        let (preview_val, warnings) = build_enriched_conversion_preview(&base_preview, &impact);
        let mut outcome = CommandOutcome::read_only(
            "table.convertArchetype",
            format!("previewed conversion of `{}`", sheet_id.as_str()),
            json!({
                "sheet_id": sheet_id.as_str(),
                "preview_only": true,
                "preview": preview_val,
            }),
        );
        outcome.warnings = warnings;
        return Ok(outcome);
    }

    ensure_sheet_not_frozen(target_ds)?;
    let old_ds = target_ds.clone();
    let impact = plan_conversion_impacts(doc, &old_ds, target_kind);
    for (rid, reason) in &impact.broken_result_reasons {
        if doc.result_sheet(rid).is_some_and(|rs| rs.frozen) {
            return Err(EngineError::with_code(
                ErrorCode::FrozenSheet,
                format!("cannot convert `{}` because frozen result sheet `{rid}` would break: {reason}", sheet_id.as_str()),
            )
            .with_remediation(format!("Unfreeze result sheet `{rid}` before converting `{}`.", sheet_id.as_str())));
        }
    }
    ensure_no_frozen_downstream_link_matching(doc, &sheet_id, |ds_id, region| {
        impact.broken_link_ids.iter().any(|(sid, rid)| sid == ds_id && rid == &region.id)
            || matches!(
                &region.spec.source,
                LinkSource::InternalSheet { sheet_id: src_id, kind: InternalLinkKind::DataSheet, range, .. }
                    if *src_id == sheet_id && impact.col_plan.map_source_range(*range).is_ok_and(|mapped| mapped != *range)
            )
    })?;
    let (mut converted, base_preview) = convert_datasheet_archetype(&old_ds, target_kind, allow_lossy)?;
    if impact.incoming_links_lost && !allow_lossy {
        return Err(bad_input(format!(
            "lossy conversion of `{}` drops {} live incoming link(s); pass `allow_lossy: true` to detach them",
            sheet_id.as_str(),
            impact.incoming_links_dropped
        )));
    }
    if !impact.broken_link_ids.is_empty() && !allow_lossy {
        return Err(bad_input(format!(
            "lossy conversion of `{}` detaches {} live outgoing link(s); pass `allow_lossy: true` to detach them",
            sheet_id.as_str(),
            impact.broken_link_ids.len()
        )));
    }
    converted.id = sheet_id.clone();
    validate_project_cell_budget_after_change(doc, Some(&sheet_id), converted.archetype.allocated_cell_slots())?;
    preserve_mappable_incoming_links(&old_ds, &mut converted, &impact.col_plan);
    converted.prune_stale_exclusion_notes();
    converted.prune_stale_cell_metadata();
    if let Some(slot) = doc.data_sheets.get_mut(idx) {
        *slot = converted;
    }
    apply_conversion_dependents(doc, &sheet_id, &old_ds, &impact);
    let (mut recalc, link_warnings) =
        recalculate_dirty_with_links_and_warnings(doc, std::slice::from_ref(&sheet_id), None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;
    finalize_broken_dependents(doc, &impact, &mut recalc);
    let (preview_val, mut all_warnings) = build_enriched_conversion_preview(&base_preview, &impact);
    let mut outcome = CommandOutcome::mutated(
        "table.convertArchetype",
        format!("converted `{}` to {:?}", sheet_id.as_str(), target_kind),
        json!({
            "sheet_id": sheet_id.as_str(),
            "preview_only": false,
            "preview": preview_val,
            "recalculated_sheets": recalc.recalculated_sheets,
            "refreshed_links": recalc.refreshed_links,
            "failed_count": recalc.failed_result_sheets.len(),
            "failed_result_sheets": recalc.failed_json(),
        }),
    );
    all_warnings.extend(link_warnings);
    outcome.warnings = all_warnings;
    Ok(outcome)
}

fn is_identity_col_plan(plan: &ConversionColPlan) -> bool {
    plan.cols.len() == plan.converted_col_count && plan.cols.iter().enumerate().all(|(i, t)| matches!(t, ColMapTarget::Exact(new_c) if *new_c == i))
}

fn transform_output_source_columns(spec: &AnalysisSpec, total_input_cols: usize) -> Option<Vec<usize>> {
    let selected: Vec<usize> = if spec.selected_data_sets.is_empty() {
        (0..total_input_cols).collect()
    } else {
        spec.selected_data_sets.iter().copied().filter(|&c| c < total_input_cols).collect()
    };
    match &spec.kind {
        AnalysisKind::Transform(tx) => match tx {
            TransformAnalysisSpec::Math { pharmacology_preset, .. } => pharmacology_preset.is_none().then(|| (0..total_input_cols).collect()),
            TransformAnalysisSpec::Normalize { .. } | TransformAnalysisSpec::PruneRows { .. } | TransformAnalysisSpec::RandomSample { .. } => {
                Some((0..total_input_cols).collect())
            }
            TransformAnalysisSpec::RemoveBaseline { baseline_columns, baseline_kind, retain_unselected_columns, .. } => {
                if *retain_unselected_columns {
                    return Some((0..total_input_cols).collect());
                }
                let is_paired = matches!(baseline_kind, Some(BaselineKind::PairedEveryOtherColumn));
                let explicit_baseline_cols: &[usize] = match baseline_kind {
                    Some(BaselineKind::ColumnsRowWise(cols) | BaselineKind::ColumnsMean(cols)) => {
                        if selected.iter().any(|c| !cols.contains(c)) {
                            cols.as_slice()
                        } else {
                            &[]
                        }
                    }
                    None if !baseline_columns.is_empty() => {
                        if selected.iter().any(|c| !baseline_columns.contains(c)) {
                            baseline_columns.as_slice()
                        } else {
                            &[]
                        }
                    }
                    _ => &[],
                };
                if is_paired || !explicit_baseline_cols.is_empty() {
                    Some(
                        selected.into_iter().filter(|&col| !(is_paired && col.is_multiple_of(2)) && !explicit_baseline_cols.contains(&col)).collect(),
                    )
                } else if !spec.selected_data_sets.is_empty() {
                    Some(selected)
                } else {
                    Some((0..total_input_cols).collect())
                }
            }
            TransformAnalysisSpec::SelectAndTransform { .. } | TransformAnalysisSpec::Transpose { .. } | TransformAnalysisSpec::Simulate { .. } => {
                None
            }
        },
        AnalysisKind::CurveCalculus(_) | AnalysisKind::FractionOfTotal(_) => Some(selected),
        AnalysisKind::OutlierDetection(_) => Some((0..total_input_cols).collect()),
        _ => None,
    }
}

/// Every table column that shows variable `column` of `root`: the column itself, and its copies in
/// transformed Multiple Variables tables that recalculate from it.
pub(crate) fn columns_showing_variable(doc: &ProjectDocument, root: &SheetId, column: usize) -> Vec<(SheetId, usize)> {
    let mut found = vec![(root.clone(), column)];
    let mut next = 0;
    while let Some((sheet_id, column)) = found.get(next).cloned() {
        next += 1;
        let Some(width) = crate::dag::resolve_source_table(doc, &sheet_id).ok().map(|ds| ds.archetype.column_count()) else {
            continue;
        };
        for rs in doc.result_sheets.iter().filter(|rs| !rs.is_imported() && !rs.frozen && rs.analysis.source_sheet_id.as_ref() == Some(&sheet_id)) {
            if rs.analyzable_data.as_ref().is_none_or(|ds| ds.kind() != TableKind::MultipleVariables) {
                continue;
            }
            let sources = match &rs.analysis.kind {
                AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { row_title_column, subject_column, .. }) => {
                    let selected = &rs.analysis.selected_data_sets;
                    let mut columns: Vec<usize> = if selected.is_empty() { (0..width).collect() } else { selected.clone() };
                    columns.retain(|&c| Some(c) != *row_title_column && Some(c) != *subject_column);
                    Some(columns)
                }
                _ => transform_output_source_columns(&rs.analysis, width),
            };
            for (output, _) in sources.into_iter().flatten().enumerate().filter(|(_, source)| *source == column) {
                let copy = (rs.id.clone(), output);
                if !found.contains(&copy) {
                    found.push(copy);
                }
            }
        }
    }
    found
}

fn derive_transform_output_col_plan(
    old_spec: &AnalysisSpec,
    new_spec: &AnalysisSpec,
    parent_plan: &ConversionColPlan,
    output_kind: TableKind,
) -> Option<ConversionColPlan> {
    let old_out_sources = transform_output_source_columns(old_spec, parent_plan.cols.len())?;
    let new_out_sources = transform_output_source_columns(new_spec, parent_plan.converted_col_count)?;
    let mut new_pos_by_src: BTreeMap<usize, usize> = BTreeMap::new();
    for (out_idx, &src_col) in new_out_sources.iter().enumerate() {
        new_pos_by_src.entry(src_col).or_insert(out_idx);
    }
    let cols: Vec<ColMapTarget> = old_out_sources
        .iter()
        .map(|&old_src| match parent_plan.cols.get(old_src) {
            Some(ColMapTarget::Exact(new_src)) => new_pos_by_src.get(new_src).copied().map_or(ColMapTarget::Unmappable, ColMapTarget::Exact),
            Some(ColMapTarget::Expanded(vec)) => {
                let mapped: Vec<usize> = vec.iter().filter_map(|ns| new_pos_by_src.get(ns).copied()).collect();
                if mapped.is_empty() { ColMapTarget::Unmappable } else { ColMapTarget::Expanded(mapped) }
            }
            Some(ColMapTarget::MovedToX) => ColMapTarget::MovedToX,
            Some(ColMapTarget::Unmappable) | None => ColMapTarget::Unmappable,
        })
        .collect();
    Some(ConversionColPlan {
        cols,
        x_injected_at_col0: parent_plan.x_injected_at_col0,
        preserves_cell_shape: parent_plan.preserves_cell_shape,
        transposes_row_subcol: parent_plan.transposes_row_subcol,
        target_table_kind: output_kind,
        converted_col_count: new_out_sources.len(),
    })
}

fn sheet_has_downstream_dependents(doc: &ProjectDocument, sheet_id: &SheetId) -> bool {
    doc.result_sheets.iter().any(|rs| !rs.is_imported() && !rs.frozen && analysis_references_sheet(&rs.analysis, sheet_id))
        || doc.graph_sheets.iter().any(|gs| graph_references_sheet(&gs.spec, sheet_id))
}

fn remap_result_and_graph_dependents(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    converted_sheet_override: Option<&DataSheet>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let initial_bounds = converted_sheet_override.or_else(|| doc.data_sheet(target_sheet_id)).map(ConvertedSheetBounds::from_data_sheet);
    let mut visited: HashSet<SheetId> = HashSet::from([target_sheet_id.clone()]);
    let mut queue: VecDeque<(SheetId, ConversionColPlan, SourceRemapMeta, Option<ConvertedSheetBounds>)> =
        VecDeque::from([(target_sheet_id.clone(), plan.clone(), source_meta.clone(), initial_bounds)]);

    while let Some((curr_id, curr_plan, curr_meta, curr_bounds)) = queue.pop_front() {
        let mut next_children: Vec<(SheetId, ConversionColPlan, SourceRemapMeta, Option<ConvertedSheetBounds>)> = Vec::new();
        let mut unmappable_children: Vec<SheetId> = Vec::new();
        let mut renumbered_results: Vec<SheetId> = Vec::new();
        let curr_non_identity = !is_identity_col_plan(&curr_plan);

        for rs in &mut doc.result_sheets {
            if rs.is_imported() {
                continue;
            }
            let is_direct_child = rs.analysis.source_sheet_id.as_ref() == Some(&curr_id);
            let old_spec_opt = is_direct_child.then(|| rs.analysis.clone());
            if analysis_references_sheet(&rs.analysis, &curr_id) {
                let _ = remap_analysis_spec_for_conversion(&mut rs.analysis, &curr_id, &curr_plan, &curr_meta, &mut warnings);
            }
            if is_direct_child {
                rs.comparison_cells.retain_mut(|c| curr_plan.map_one(c.cell.column, "compared cell").map(|column| c.cell.column = column).is_ok());
            }
            // A conversion that turns a column into X leaves a frozen result, and what quotes it, untouched.
            let renumbers = curr_non_identity && (!rs.frozen || curr_plan.keeps_comparison_brackets());
            if let Some(old_spec) = old_spec_opt.as_ref().filter(|_| renumbers) {
                let by_column = numbers_values_by_column(old_spec, &curr_plan, &curr_meta);
                if by_column {
                    renumbered_results.push(rs.id.clone());
                }
                if rs.frozen {
                    renumber_frozen_result(rs, &curr_plan, by_column, curr_meta.row_count);
                }
            }
            for outlier in &mut rs.eliminated_outliers {
                if outlier.sheet_id == curr_id
                    && let Ok(new_c) = curr_plan.map_one(outlier.col, "outlier reference")
                {
                    outlier.col = new_c;
                }
            }
            // A frozen result's settings follow the live source above, because unfreezing recalculates with
            // them. Its table stays as it is, so nothing built on that table may move; unfreezing does that.
            if let Some(old_spec) = old_spec_opt
                && !rs.frozen
                && rs.analyzable_data.is_some()
            {
                let out_kind = rs.analyzable_data.as_ref().map_or(curr_plan.target_table_kind, DataSheet::kind);
                let out_meta = rs.analyzable_data.as_ref().map_or_else(|| curr_meta.clone(), SourceRemapMeta::from_data_sheet);
                let out_bounds = rs.analyzable_data.as_ref().map(ConvertedSheetBounds::from_data_sheet);
                if let Some(derived_plan) = derive_transform_output_col_plan(&old_spec, &rs.analysis, &curr_plan, out_kind) {
                    if !is_identity_col_plan(&derived_plan) {
                        let out_bounds = out_bounds.map(|bounds| bounds.with_moved_columns(&derived_plan));
                        next_children.push((rs.id.clone(), derived_plan, out_meta, out_bounds));
                    }
                } else if curr_non_identity {
                    unmappable_children.push(rs.id.clone());
                }
            }
        }

        for id in &renumbered_results {
            renumber_result_quotes(doc, id, |number| moved_number(&curr_plan, number));
        }

        let graph_ctx =
            GraphRemapContext { converted_bounds: curr_bounds.as_ref(), result_sheets: &doc.result_sheets, source_row_count: curr_meta.row_count };
        for gs in &mut doc.graph_sheets {
            if graph_references_sheet(&gs.spec, &curr_id) {
                remap_graph_spec_for_conversion(&mut gs.spec, &curr_id, &curr_plan, &graph_ctx, &mut warnings, &gs.id);
            }
        }

        for (child_id, child_plan, child_meta, child_bounds) in next_children {
            if visited.insert(child_id.clone()) {
                queue.push_back((child_id, child_plan, child_meta, child_bounds));
            }
        }
        for child_id in unmappable_children {
            if sheet_has_downstream_dependents(doc, &child_id) {
                warnings.push(format!(
                    "downstream analyses or graphs built on `{child_id}` could not be automatically remapped after editing `{target_sheet_id}`"
                ));
            }
        }
    }
    warnings
}

fn output_datasets(archetype: &TableArchetype) -> &[DataSetColumn] {
    match archetype {
        TableArchetype::Xy(table) => &table.data_sets,
        TableArchetype::Column(table) => &table.data_sets,
        TableArchetype::Grouped(table) => &table.data_sets,
        TableArchetype::Contingency(table) => &table.data_sets,
        _ => &[],
    }
}

/// Map every column of `before` to the column of `after` with the same title, or `None` when a title
/// is missing or repeated.
fn dataset_title_col_plan(before: &DataSheet, after: &DataSheet) -> Option<ConversionColPlan> {
    let new = output_datasets(&after.archetype);
    let indices: BTreeMap<&str, usize> = new.iter().enumerate().map(|(idx, ds)| (ds.title.as_str(), idx)).collect();
    if before.kind() != after.kind() || indices.len() != new.len() {
        return None;
    }
    let mut mapped = HashSet::new();
    let cols = output_datasets(&before.archetype)
        .iter()
        .map(|ds| indices.get(ds.title.as_str()).copied().filter(|idx| mapped.insert(*idx)).map(ColMapTarget::Exact))
        .collect::<Option<Vec<_>>>()?;
    Some(ConversionColPlan {
        cols,
        x_injected_at_col0: false,
        preserves_cell_shape: true,
        transposes_row_subcol: false,
        target_table_kind: after.kind(),
        converted_col_count: new.len(),
    })
}

fn same_dataset_titles(before: &DataSheet, after: &DataSheet) -> bool {
    output_datasets(&before.archetype).iter().map(|ds| &ds.title).eq(output_datasets(&after.archetype).iter().map(|ds| &ds.title))
}

/// Move analyses and graphs built on result `id` along when unfreezing replaced its table `before`.
/// While it was frozen its source may have gained columns or rows, which its dependents ignored.
/// Columns are matched by title; rows have no identity to match, so they are only reported.
/// Returns whether any reference moved, and the warnings.
pub(crate) fn remap_dependents_of_unfrozen_result(doc: &mut ProjectDocument, id: &SheetId, before: &DataSheet) -> (bool, Vec<String>) {
    let Some(after) = doc.result_sheet(id).and_then(|rs| rs.analyzable_data.clone()) else {
        return (false, Vec::new());
    };
    let mut warnings = Vec::new();
    if before.archetype.row_count() != after.archetype.row_count() {
        for gs in doc.graph_sheets.iter().filter(|gs| !gs.spec.point_overrides.is_empty() && graph_references_sheet(&gs.spec, id)) {
            warnings.push(format!("`{id}` has a different number of rows than when it was frozen; check the formatted points on graph `{}`", gs.id));
        }
    }
    // Pivot results with an unchanged column count were already matched during recalculation.
    let is_pivot = doc.result_sheet(id).is_some_and(|rs| {
        matches!(&rs.analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(roles), .. }) if !roles.is_empty())
    });
    let same_width = before.archetype.column_count() == after.archetype.column_count();
    if !sheet_has_downstream_dependents(doc, id) || same_dataset_titles(before, &after) || (is_pivot && same_width) {
        return (false, warnings);
    }
    let Some(plan) = dataset_title_col_plan(before, &after) else {
        warnings.push(format!(
            "The columns of `{id}` changed while it was frozen and could not be matched by title; check the analyses and graphs built on it"
        ));
        return (false, warnings);
    };
    warnings.extend(remap_result_and_graph_dependents(doc, id, &plan, &SourceRemapMeta::from_data_sheet(before), Some(&after)));
    (true, warnings)
}

/// Carry positional analysis and graph references across a permutation of pivot datasets.
pub(crate) fn remap_pivot_dataset_order(doc: &mut ProjectDocument, id: &SheetId, before: &DataSheet, after: &DataSheet) {
    if output_datasets(&before.archetype).len() != output_datasets(&after.archetype).len() || same_dataset_titles(before, after) {
        return;
    }
    let Some(plan) = dataset_title_col_plan(before, after) else {
        return;
    };
    let source_meta = SourceRemapMeta::from_data_sheet(before);
    let _ = remap_result_and_graph_dependents(doc, id, &plan, &source_meta, Some(after));
}

/// Remap analysis specifications (explicit `selected_data_sets`, analysis-specific column
/// references, column-title hooks, and eliminated-outlier column coordinates) and graph
/// specifications (`series`, `point_overrides`, comparisons, and `multivariate` encodings) when a
/// column is inserted at `insert_idx <= existing_cols` on `target_sheet_id` (including append at
/// `insert_idx == existing_cols` on `Grouped` tables whose flat cell indices encode
/// `row * col_count + col`), propagating through downstream transform chains
/// (`CB-1641`, `CB-1642`, `CB-1644`, `CB-1554`).
pub(crate) fn remap_dependents_on_insert_column(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    table_kind: TableKind,
    insert_idx: usize,
    existing_cols: usize,
    source_meta: &SourceRemapMeta,
) -> Vec<String> {
    if insert_idx > existing_cols || (insert_idx == existing_cols && table_kind != TableKind::Grouped) {
        return Vec::new();
    }
    let cols = (0..existing_cols).map(|c| ColMapTarget::Exact(if c >= insert_idx { c.saturating_add(1) } else { c })).collect();
    let plan = ConversionColPlan {
        cols,
        x_injected_at_col0: false,
        preserves_cell_shape: true,
        transposes_row_subcol: false,
        target_table_kind: table_kind,
        converted_col_count: existing_cols.saturating_add(1),
    };
    remap_result_and_graph_dependents(doc, target_sheet_id, &plan, source_meta, None)
}

fn apply_conversion_dependents(doc: &mut ProjectDocument, target_sheet_id: &SheetId, old_ds: &DataSheet, impact: &ConversionImpact) {
    for ds in &mut doc.data_sheets {
        if ds.id == *target_sheet_id {
            continue;
        }
        ds.linked_regions.retain(|region| {
            let is_broken = impact.broken_link_ids.iter().any(|(sid, rid)| sid == &ds.id && rid == &region.id);
            !is_broken
        });
        for region in &mut ds.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &mut region.spec.source
                && *sheet_id == *target_sheet_id
                && let Ok(mapped) = impact.col_plan.map_source_range(*range)
            {
                *range = mapped;
            }
        }
    }
    let source_meta = SourceRemapMeta::from_data_sheet(old_ds);
    let _ = remap_result_and_graph_dependents(doc, target_sheet_id, &impact.col_plan, &source_meta, None);
}

fn finalize_broken_dependents(doc: &mut ProjectDocument, impact: &ConversionImpact, recalc: &mut super::super::project::RecalcSummary) {
    for (rid, reason) in &impact.broken_result_reasons {
        if let Some(rs) = doc.result_sheet_mut(rid)
            && !rs.frozen
        {
            dag::clear_failed_result_sheet(rs, ErrorCode::Conflict, reason.clone());
        }
    }
    if !impact.broken_result_reasons.is_empty() {
        let mut all_ids: Vec<SheetId> = recalc.failed_result_sheets.iter().map(|f| f.sheet_id.clone()).collect();
        for (rid, _) in &impact.broken_result_reasons {
            if !all_ids.contains(rid) {
                all_ids.push(rid.clone());
            }
        }
        recalc.failed_result_sheets = dag::collect_failed_result_sheets_for_ids(doc, &all_ids);
    }
}
