//! Table archetype conversion planning, dependent-sheet impact analysis, and execution (`table.convertArchetype`).

mod col_plan;
mod impact;
mod remap_analysis;
mod remap_cross_archetype;
mod remap_delete_col;
mod remap_graph;
mod remap_results;
mod remap_rows;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet, VecDeque};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BaselineKind, DataSheet, DocError, InternalLinkKind, LinkSource, LinkedDataRegion, ProjectDocument, SheetId,
    TableArchetype, TableKind, TransformAnalysisSpec, renumber_result_quotes,
};
use curvebook_transform::{convert_datasheet_archetype, preview_datasheet_conversion};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use self::col_plan::ColMapTarget;
pub(crate) use self::col_plan::ConversionColPlan;
use self::impact::{ConversionImpact, build_enriched_conversion_preview, plan_conversion_impacts, preserve_mappable_incoming_links};
pub(crate) use self::remap_analysis::{POISON_COL_SENTINEL, SourceRemapMeta, remap_analysis_spec_for_conversion};
use self::remap_analysis::{analysis_references_sheet, poison_analysis_spec_oob};
use self::remap_delete_col::remap_analysis_spec_for_delete_columns;
use self::remap_graph::{ConvertedSheetBounds, graph_references_sheet};
pub(crate) use self::remap_graph::{
    GraphRemapContext, graph_references_sheet_or_results, remap_embedded_result_table_rows, remap_graph_spec_for_conversion,
    remap_layout_live_tables_for_col_plan,
};
use self::remap_results::{moved_number, numbers_values_by_column, renumber_frozen_result};
pub(crate) use self::remap_rows::{PreselectedCells, RowMap, remap_dependents_for_row_edit, remap_dependents_for_row_edit_with_source};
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
    if let Some(mut sd) = old_ds.study_design.clone() {
        sd.map_columns(|c| impact.col_plan.study_design_column(c));
        converted.study_design = Some(sd);
    }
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

pub(super) fn is_identity_col_plan(plan: &ConversionColPlan) -> bool {
    plan.cols.len() == plan.converted_col_count && plan.cols.iter().enumerate().all(|(i, t)| matches!(t, ColMapTarget::Exact(new_c) if *new_c == i))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TransformOutSrc {
    ExternalAxis,
    SourceCol(usize),
}

pub(crate) fn predicted_transform_output_kind(spec: &AnalysisSpec, source_kind: TableKind) -> TableKind {
    match &spec.kind {
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { target_archetype, .. }) => *target_archetype,
        _ => source_kind,
    }
}

fn select_transform_output_sources(
    spec: &AnalysisSpec,
    source_kind: Option<TableKind>,
    target_archetype: TableKind,
    total_input_cols: usize,
    row_title_column: Option<usize>,
    subject_column: Option<usize>,
    contingency_count_column: Option<usize>,
) -> Vec<TransformOutSrc> {
    let selected: Vec<usize> = if spec.selected_data_sets.is_empty() {
        (0..total_input_cols).collect()
    } else {
        spec.selected_data_sets.iter().copied().filter(|&c| c < total_input_cols).collect()
    };
    let effective: Vec<usize> =
        selected.into_iter().filter(|&c| Some(c) != row_title_column && Some(c) != subject_column && Some(c) != contingency_count_column).collect();
    let Some(src_kind) = source_kind else {
        return effective.into_iter().map(TransformOutSrc::SourceCol).collect();
    };
    if src_kind == target_archetype {
        return effective.into_iter().map(TransformOutSrc::SourceCol).collect();
    }
    let has_external_axis = matches!(src_kind, TableKind::Xy | TableKind::Survival);
    let drops_axis_target = matches!(target_archetype, TableKind::Contingency | TableKind::PartsOfWhole);
    let include_axis = has_external_axis && !drops_axis_target;
    if include_axis && !matches!(target_archetype, TableKind::Xy | TableKind::Survival) {
        std::iter::once(TransformOutSrc::ExternalAxis).chain(effective.into_iter().map(TransformOutSrc::SourceCol)).collect()
    } else if !has_external_axis && matches!(target_archetype, TableKind::Xy | TableKind::Survival) && effective.len() >= 2 {
        effective.into_iter().skip(1).map(TransformOutSrc::SourceCol).collect()
    } else {
        effective.into_iter().map(TransformOutSrc::SourceCol).collect()
    }
}

fn transform_output_source_columns(spec: &AnalysisSpec, source_kind: Option<TableKind>, total_input_cols: usize) -> Option<Vec<TransformOutSrc>> {
    let selected: Vec<usize> = if spec.selected_data_sets.is_empty() {
        (0..total_input_cols).collect()
    } else {
        spec.selected_data_sets.iter().copied().filter(|&c| c < total_input_cols).collect()
    };
    match &spec.kind {
        AnalysisKind::Transform(tx) => match tx {
            TransformAnalysisSpec::Math { pharmacology_preset, .. } => {
                pharmacology_preset.is_none().then(|| (0..total_input_cols).map(TransformOutSrc::SourceCol).collect())
            }
            TransformAnalysisSpec::Normalize { .. } | TransformAnalysisSpec::PruneRows { .. } | TransformAnalysisSpec::RandomSample { .. } => {
                Some((0..total_input_cols).map(TransformOutSrc::SourceCol).collect())
            }
            TransformAnalysisSpec::RemoveBaseline { baseline_columns, baseline_kind, retain_unselected_columns, .. } => {
                if *retain_unselected_columns {
                    return Some((0..total_input_cols).map(TransformOutSrc::SourceCol).collect());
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
                let kept: Vec<usize> = if is_paired || !explicit_baseline_cols.is_empty() {
                    selected.into_iter().filter(|&col| !(is_paired && col.is_multiple_of(2)) && !explicit_baseline_cols.contains(&col)).collect()
                } else if !spec.selected_data_sets.is_empty() {
                    selected
                } else {
                    (0..total_input_cols).collect()
                };
                Some(kept.into_iter().map(TransformOutSrc::SourceCol).collect())
            }
            TransformAnalysisSpec::SelectAndTransform {
                roles,
                row_title_column,
                subject_column,
                contingency_count_column,
                target_archetype,
                derived_columns,
                ..
            } => {
                let is_mv_specialized_pivot = source_kind == Some(TableKind::MultipleVariables)
                    && ((*target_archetype == TableKind::Contingency && contingency_count_column.is_some())
                        || (matches!(*target_archetype, TableKind::Column | TableKind::Grouped) && subject_column.is_some()));
                (!is_mv_specialized_pivot && roles.as_ref().is_none_or(curvebook_doc::ExtractRoleBindings::is_empty) && derived_columns.is_empty())
                    .then(|| {
                        select_transform_output_sources(
                            spec,
                            source_kind,
                            *target_archetype,
                            total_input_cols,
                            *row_title_column,
                            *subject_column,
                            *contingency_count_column,
                        )
                    })
            }
            TransformAnalysisSpec::Transpose { .. } | TransformAnalysisSpec::Simulate { .. } => None,
        },
        AnalysisKind::CurveCalculus(_) | AnalysisKind::FractionOfTotal(_) => Some(selected.into_iter().map(TransformOutSrc::SourceCol).collect()),
        AnalysisKind::OutlierDetection(_) => Some((0..total_input_cols).map(TransformOutSrc::SourceCol).collect()),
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
        let Some((src_kind, width)) = crate::dag::resolve_source_table(doc, &sheet_id).ok().map(|ds| (ds.kind(), ds.archetype.column_count())) else {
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
                    Some(columns.into_iter().map(TransformOutSrc::SourceCol).collect())
                }
                _ => transform_output_source_columns(&rs.analysis, Some(src_kind), width),
            };
            for (output, _) in
                sources.into_iter().flatten().enumerate().filter(|(_, source)| matches!(source, TransformOutSrc::SourceCol(s) if *s == column))
            {
                let copy = (rs.id.clone(), output);
                if !found.contains(&copy) {
                    found.push(copy);
                }
            }
        }
    }
    found
}

pub(crate) fn derive_transform_output_col_plan(
    old_spec: &AnalysisSpec,
    new_spec: &AnalysisSpec,
    parent_plan: &ConversionColPlan,
    parent_meta: &SourceRemapMeta,
    output_kind: TableKind,
) -> Option<ConversionColPlan> {
    let old_out_sources = transform_output_source_columns(old_spec, parent_meta.source_kind, parent_plan.cols.len())?;
    let new_out_sources = transform_output_source_columns(new_spec, Some(parent_plan.target_table_kind), parent_plan.converted_col_count)?;
    let mut new_pos_by_src: BTreeMap<TransformOutSrc, usize> = BTreeMap::new();
    for (out_idx, &src) in new_out_sources.iter().enumerate() {
        new_pos_by_src.entry(src).or_insert(out_idx);
    }
    let cols: Vec<ColMapTarget> = old_out_sources
        .iter()
        .map(|&old_src| match old_src {
            TransformOutSrc::ExternalAxis => {
                if let Some(&idx) = new_pos_by_src.get(&TransformOutSrc::ExternalAxis) {
                    ColMapTarget::Exact(idx)
                } else if parent_plan.x_injected_at_col0
                    && let Some(&idx) = new_pos_by_src.get(&TransformOutSrc::SourceCol(0))
                {
                    ColMapTarget::Exact(idx)
                } else {
                    ColMapTarget::Unmappable
                }
            }
            TransformOutSrc::SourceCol(old_c) => match parent_plan.cols.get(old_c) {
                Some(ColMapTarget::Exact(new_c)) => {
                    new_pos_by_src.get(&TransformOutSrc::SourceCol(*new_c)).copied().map_or(ColMapTarget::Unmappable, ColMapTarget::Exact)
                }
                Some(ColMapTarget::Expanded(vec)) => {
                    let mapped: Vec<usize> = vec.iter().filter_map(|nc| new_pos_by_src.get(&TransformOutSrc::SourceCol(*nc)).copied()).collect();
                    if mapped.is_empty() { ColMapTarget::Unmappable } else { ColMapTarget::Expanded(mapped) }
                }
                Some(ColMapTarget::MovedToX) => {
                    if let Some(&idx) = new_pos_by_src.get(&TransformOutSrc::ExternalAxis) {
                        ColMapTarget::Exact(idx)
                    } else {
                        ColMapTarget::MovedToX
                    }
                }
                Some(ColMapTarget::Unmappable) | None => ColMapTarget::Unmappable,
            },
        })
        .collect();
    let maps_to_col0 = cols.iter().any(|t| match t {
        ColMapTarget::Exact(0) => true,
        ColMapTarget::Expanded(v) => v.contains(&0),
        ColMapTarget::Exact(_) | ColMapTarget::MovedToX | ColMapTarget::Unmappable => false,
    });
    let injected_col0_at_out = !maps_to_col0
        && (matches!(new_out_sources.first(), Some(TransformOutSrc::ExternalAxis))
            || (parent_plan.x_injected_at_col0 && matches!(new_out_sources.first(), Some(TransformOutSrc::SourceCol(0)))));
    Some(ConversionColPlan {
        cols,
        x_injected_at_col0: injected_col0_at_out,
        preserves_cell_shape: parent_plan.preserves_cell_shape && !injected_col0_at_out,
        transposes_row_subcol: parent_plan.transposes_row_subcol,
        drop_stale_annotations_on_unmappable: parent_plan.drop_stale_annotations_on_unmappable,
        target_table_kind: output_kind,
        converted_col_count: new_out_sources.len(),
    })
}

pub(crate) fn sheet_has_downstream_dependents(doc: &ProjectDocument, sheet_id: &SheetId) -> bool {
    doc.result_sheets.iter().any(|rs| !rs.is_imported() && analysis_references_sheet(&rs.analysis, sheet_id))
        || doc.graph_sheets.iter().any(|gs| graph_references_sheet_or_results(&gs.spec, sheet_id, &doc.result_sheets))
        || doc.layout_sheets.iter().any(|ls| {
            ls.spec
                .items
                .iter()
                .any(|item| matches!(item, curvebook_doc::LayoutItem::LiveTable { source_sheet_id, .. } if source_sheet_id == sheet_id))
        })
        || doc.data_sheets.iter().any(|other| {
            other.id != *sheet_id
                && other.linked_regions.iter().any(|region| {
                    matches!(
                        &region.spec.source,
                        LinkSource::InternalSheet { sheet_id: src_id, kind: InternalLinkKind::DataSheet, .. } if src_id == sheet_id
                    )
                })
        })
}

pub(super) fn remap_result_and_graph_dependents(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    converted_sheet_override: Option<&DataSheet>,
) -> Vec<String> {
    remap_result_and_graph_dependents_impl(doc, target_sheet_id, plan, source_meta, converted_sheet_override, false)
}

pub(super) fn remap_result_and_graph_dependents_for_delete(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    converted_sheet_override: Option<&DataSheet>,
) -> Vec<String> {
    remap_result_and_graph_dependents_impl(doc, target_sheet_id, plan, source_meta, converted_sheet_override, true)
}

fn remap_result_outliers_for_col_plan(rs: &mut curvebook_doc::ResultSheet, curr_id: &SheetId, curr_plan: &ConversionColPlan, delete_mode: bool) {
    if delete_mode {
        rs.eliminated_outliers.retain_mut(|outlier| {
            if outlier.sheet_id != *curr_id {
                return true;
            }
            let Ok(new_c) = curr_plan.map_one(outlier.col, "outlier reference") else { return false };
            outlier.col = new_c;
            true
        });
    } else {
        for outlier in &mut rs.eliminated_outliers {
            if outlier.sheet_id == *curr_id
                && let Ok(new_c) = curr_plan.map_one(outlier.col, "outlier reference")
            {
                outlier.col = new_c;
            }
        }
    }
}

fn remap_result_and_graph_dependents_impl(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    converted_sheet_override: Option<&DataSheet>,
    delete_mode: bool,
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
            let mut remap_ok = true;
            if analysis_references_sheet(&rs.analysis, &curr_id) {
                if delete_mode {
                    remap_analysis_spec_for_delete_columns(&mut rs.analysis, &curr_id, &curr_plan, &curr_meta, &mut warnings);
                } else if remap_analysis_spec_for_conversion(&mut rs.analysis, &curr_id, &curr_plan, &curr_meta, &mut warnings).is_err() {
                    remap_ok = false;
                }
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
            remap_result_outliers_for_col_plan(rs, &curr_id, &curr_plan, delete_mode);
            // A frozen result's settings follow the live source above, because unfreezing recalculates with
            // them. Its table stays as it is, so nothing built on that table may move; unfreezing does that.
            if let Some(old_spec) = old_spec_opt
                && !rs.frozen
                && remap_ok
            {
                if rs.analyzable_data.is_some() {
                    let out_kind = predicted_transform_output_kind(&rs.analysis, curr_plan.target_table_kind);
                    let out_meta = rs.analyzable_data.as_ref().map_or_else(|| curr_meta.clone(), SourceRemapMeta::from_data_sheet);
                    let out_bounds = rs.analyzable_data.as_ref().map(ConvertedSheetBounds::from_data_sheet);
                    let out_kind_changed = out_meta.source_kind != Some(out_kind);
                    if let Some(derived_plan) = derive_transform_output_col_plan(&old_spec, &rs.analysis, &curr_plan, &curr_meta, out_kind) {
                        if !is_identity_col_plan(&derived_plan) || out_kind_changed {
                            let out_bounds = out_bounds.map(|bounds| bounds.with_moved_columns(&derived_plan));
                            next_children.push((rs.id.clone(), derived_plan, out_meta, out_bounds));
                        }
                    } else if curr_non_identity || curr_meta.source_kind != Some(curr_plan.target_table_kind) {
                        unmappable_children.push(rs.id.clone());
                    }
                } else if curr_non_identity && numbers_values_by_column(&old_spec, &curr_plan, &curr_meta) {
                    // Non-transform result sheets (e.g. Kaplan-Meier) can still be plotted directly by a
                    // GraphSheet whose `series[].source_sheet_id == rs.id` (F37). Remap only those series
                    // entries below, without re-running bracket/equation remapping on data-table graphs.
                    renumbered_results.push(rs.id.clone());
                }
            }
        }

        renumbered_results.sort();
        renumbered_results.dedup();
        for id in &renumbered_results {
            renumber_result_quotes(doc, id, |number| moved_number(&curr_plan, number));
            // Remap graph series directly plotted from a non-transform result sheet (F37).
            if doc.result_sheet(id).is_some_and(|rs| !rs.frozen && rs.analyzable_data.is_none()) {
                for gs in &mut doc.graph_sheets {
                    if delete_mode {
                        let gid = gs.id.clone();
                        gs.spec.series.retain_mut(|s| {
                            if s.source_sheet_id != *id {
                                return true;
                            }
                            match curr_plan.map_one(s.data_set_index, "result graph series data_set_index") {
                                Ok(mapped) => {
                                    s.data_set_index = mapped;
                                    true
                                }
                                Err(reason) => {
                                    warnings.push(format!("Graph `{gid}` dropped result series binding: {reason}"));
                                    false
                                }
                            }
                        });
                    } else {
                        for s in &mut gs.spec.series {
                            if s.source_sheet_id == *id
                                && let Ok(mapped) = curr_plan.map_one(s.data_set_index, "result graph series data_set_index")
                            {
                                s.data_set_index = mapped;
                            }
                        }
                    }
                }
            }
        }

        let graph_ctx =
            GraphRemapContext { converted_bounds: curr_bounds.as_ref(), result_sheets: &doc.result_sheets, source_row_count: curr_meta.row_count };
        for gs in &mut doc.graph_sheets {
            if graph_references_sheet_or_results(&gs.spec, &curr_id, graph_ctx.result_sheets) {
                remap_graph_spec_for_conversion(&mut gs.spec, &curr_id, &curr_plan, &graph_ctx, &mut warnings, &gs.id);
            }
        }
        let sheet_override = if curr_id == *target_sheet_id { converted_sheet_override } else { None };
        remap_layout_live_tables_for_col_plan(doc, &curr_id, &curr_plan, &curr_meta, sheet_override, &mut warnings);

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

fn sheet_column_titles(archetype: &TableArchetype) -> Option<Vec<&str>> {
    match archetype {
        TableArchetype::Xy(table) => Some(table.data_sets.iter().map(|d| d.title.as_str()).collect()),
        TableArchetype::Column(table) => Some(table.data_sets.iter().map(|d| d.title.as_str()).collect()),
        TableArchetype::Grouped(table) => Some(table.data_sets.iter().map(|d| d.title.as_str()).collect()),
        TableArchetype::Contingency(table) => Some(table.data_sets.iter().map(|d| d.title.as_str()).collect()),
        TableArchetype::MultipleVariables(table) => Some(table.variables.iter().map(|v| v.title.as_str()).collect()),
        _ => None,
    }
}

fn sheet_row_titles(archetype: &TableArchetype) -> &[String] {
    match archetype {
        TableArchetype::Xy(t) => &t.row_titles,
        TableArchetype::Column(t) => &t.row_titles,
        TableArchetype::Grouped(t) => &t.row_titles,
        TableArchetype::Contingency(t) => &t.row_titles,
        TableArchetype::Survival(t) => &t.row_titles,
        TableArchetype::PartsOfWhole(t) => &t.slice_labels,
        TableArchetype::MultipleVariables(t) => &t.row_titles,
        TableArchetype::Nested(t) => &t.row_titles,
    }
}

/// Build a `RowMap::Permute` matching unique non-empty row titles from `before` to `after`.
/// Returns `None` if titles are unchanged, empty, duplicated, or differ in length/membership.
fn row_title_row_map(before: &DataSheet, after: &DataSheet) -> Option<RowMap> {
    let old_n = before.archetype.row_count();
    let new_n = after.archetype.row_count();
    if old_n == 0 || old_n != new_n {
        return None;
    }
    let old_t = sheet_row_titles(&before.archetype);
    let new_t = sheet_row_titles(&after.archetype);
    let (Some(old_slice), Some(new_slice)) = (old_t.get(..old_n), new_t.get(..new_n)) else {
        return None;
    };
    if old_slice == new_slice {
        return None;
    }
    let mut new_idx: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, t) in new_slice.iter().enumerate() {
        let trimmed = t.trim();
        if trimmed.is_empty() || new_idx.insert(trimmed, idx).is_some() {
            return None;
        }
    }
    let mut inv_perm = Vec::with_capacity(old_n);
    let mut seen_old = HashSet::with_capacity(old_n);
    for t in old_slice {
        let trimmed = t.trim();
        if trimmed.is_empty() || !seen_old.insert(trimmed) {
            return None;
        }
        let &mapped = new_idx.get(trimmed)?;
        inv_perm.push(mapped);
    }
    Some(RowMap::Permute { inv_perm })
}

/// Map every column of `before` to the column of `after` with the same title, or `None` when
/// titles are empty or repeated. Missing columns become `ColMapTarget::Unmappable`.
fn dataset_title_col_plan(before: &DataSheet, after: &DataSheet) -> Option<ConversionColPlan> {
    if before.kind() != after.kind() {
        return None;
    }
    let old = sheet_column_titles(&before.archetype)?;
    let new = sheet_column_titles(&after.archetype)?;
    if old.is_empty() || new.is_empty() {
        return None;
    }
    let mut indices: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, &title) in new.iter().enumerate() {
        if title.trim().is_empty() || indices.insert(title, idx).is_some() {
            return None;
        }
    }
    let mut seen_old = HashSet::with_capacity(old.len());
    let mut cols = Vec::with_capacity(old.len());
    for &title in &old {
        if title.trim().is_empty() || !seen_old.insert(title) {
            return None;
        }
        if let Some(&idx) = indices.get(title) {
            cols.push(ColMapTarget::Exact(idx));
        } else {
            cols.push(ColMapTarget::Unmappable);
        }
    }
    Some(ConversionColPlan {
        cols,
        x_injected_at_col0: false,
        preserves_cell_shape: true,
        transposes_row_subcol: false,
        drop_stale_annotations_on_unmappable: false,
        target_table_kind: after.kind(),
        converted_col_count: new.len(),
    })
}

fn same_dataset_titles(before: &DataSheet, after: &DataSheet) -> bool {
    match (sheet_column_titles(&before.archetype), sheet_column_titles(&after.archetype)) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

/// Move analyses and graphs built on result `id` along when unfreezing replaced its table `before`.
/// While it was frozen its source may have gained columns or rows, which its dependents ignored.
/// Columns and unique row titles are matched by title; unmatched row changes are reported.
/// Returns whether any reference moved, and the warnings.
pub(crate) fn remap_dependents_of_unfrozen_result(doc: &mut ProjectDocument, id: &SheetId, before: &DataSheet) -> (bool, Vec<String>) {
    let Some(after) = doc.result_sheet(id).and_then(|rs| rs.analyzable_data.clone()) else {
        return (false, Vec::new());
    };
    let mut warnings = Vec::new();
    let mut moved = false;
    if before.archetype.row_count() != after.archetype.row_count() {
        for gs in doc.graph_sheets.iter().filter(|gs| !gs.spec.point_overrides.is_empty() && graph_references_sheet(&gs.spec, id)) {
            warnings.push(format!("`{id}` has a different number of rows than when it was frozen; check the formatted points on graph `{}`", gs.id));
        }
    } else if let Some(row_map) = row_title_row_map(before, &after) {
        if let Err(err) = remap_dependents_for_row_edit(doc, id, &row_map, &mut warnings) {
            warnings.push(format!("rows of `{id}` changed while it was frozen: {err}"));
        } else {
            moved = true;
        }
    }
    // Pivot results with an unchanged column count were already matched during recalculation.
    let is_pivot = doc.result_sheet(id).is_some_and(|rs| {
        matches!(&rs.analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(roles), .. }) if !roles.is_empty())
    });
    let same_width = before.archetype.column_count() == after.archetype.column_count();
    if !sheet_has_downstream_dependents(doc, id) || same_dataset_titles(before, &after) || (is_pivot && same_width) {
        return (moved, warnings);
    }
    let Some(plan) = dataset_title_col_plan(before, &after) else {
        warnings.push(format!(
            "The columns of `{id}` changed while it was frozen and could not be matched by title; check the analyses and graphs built on it"
        ));
        return (moved, warnings);
    };
    warnings.extend(remap_result_and_graph_dependents(doc, id, &plan, &SourceRemapMeta::from_data_sheet(before), Some(&after)));
    (true, warnings)
}

/// Carry positional analysis and graph references across a permutation or column/row change of a
/// pivot or refreshed linked table (`F26`/`F33`).
///
/// Note that during pivot recalculation (`dag/recalc.rs`), `analyzable_data` is temporarily taken
/// off `id` before this hook runs, so we pass `after`'s shape and `before`'s row titles explicitly
/// to [`remap_dependents_for_row_edit_with_source`].
pub(crate) fn remap_pivot_dataset_order(doc: &mut ProjectDocument, id: &SheetId, before: &DataSheet, after: &DataSheet) {
    if !same_dataset_titles(before, after)
        && let Some(plan) = dataset_title_col_plan(before, after)
    {
        let source_meta = SourceRemapMeta::from_data_sheet(before);
        let _ = remap_result_and_graph_dependents(doc, id, &plan, &source_meta, Some(after));
    }
    if let Some(row_map) = row_title_replace_row_map(before, after) {
        let mut warnings = Vec::new();
        let root_meta = (after.kind(), after.archetype.column_count(), sheet_row_titles(&before.archetype).to_vec());
        let _ = remap_dependents_for_row_edit_with_source(doc, id, Some(root_meta), &row_map, &mut warnings);
    }
}

/// Build a `RowMap::Permute`, `RowMap::Delete`, or `RowMap::Insert` matching unique non-empty row
/// titles from `before` to `after` (used by `table.importCsv { replace: true }` `F14` and pivot
/// row-factor edits `F33`).
fn row_title_replace_row_map(before: &DataSheet, after: &DataSheet) -> Option<RowMap> {
    if let Some(perm) = row_title_row_map(before, after) {
        return Some(perm);
    }
    let old_n = before.archetype.row_count();
    let new_n = after.archetype.row_count();
    if old_n == 0 || new_n == 0 || new_n == old_n {
        return None;
    }
    let old_t = sheet_row_titles(&before.archetype);
    let new_t = sheet_row_titles(&after.archetype);
    let (Some(old_slice), Some(new_slice)) = (old_t.get(..old_n), new_t.get(..new_n)) else {
        return None;
    };
    if new_n > old_n {
        let mut new_idx: BTreeMap<&str, usize> = BTreeMap::new();
        for (idx, t) in new_slice.iter().enumerate() {
            let trimmed = t.trim();
            if trimmed.is_empty() || new_idx.insert(trimmed, idx).is_some() {
                return None;
            }
        }
        let mut mapped = Vec::with_capacity(old_n);
        let mut seen_old = HashSet::with_capacity(old_n);
        for t in old_slice {
            let trimmed = t.trim();
            if trimmed.is_empty() || !seen_old.insert(trimmed) {
                return None;
            }
            mapped.push(*new_idx.get(trimmed)?);
        }
        let count = new_n - old_n;
        let start_row = mapped.iter().enumerate().find_map(|(old_r, &new_r)| (new_r != old_r).then_some(old_r)).unwrap_or(old_n);
        let is_contiguous_insert =
            mapped.iter().enumerate().all(|(old_r, &new_r)| if old_r < start_row { new_r == old_r } else { new_r == old_r + count });
        return is_contiguous_insert.then_some(RowMap::Insert { start_row, count, old_rows: old_n });
    }
    let mut old_idx: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, t) in old_slice.iter().enumerate() {
        let trimmed = t.trim();
        if trimmed.is_empty() || old_idx.insert(trimmed, idx).is_some() {
            return None;
        }
    }
    let mut kept_old_indices = Vec::with_capacity(new_n);
    let mut seen_new = HashSet::with_capacity(new_n);
    for t in new_slice {
        let trimmed = t.trim();
        if trimmed.is_empty() || !seen_new.insert(trimmed) {
            return None;
        }
        let &oi = old_idx.get(trimmed)?;
        if kept_old_indices.last().is_some_and(|&prev| oi <= prev) {
            return None;
        }
        kept_old_indices.push(oi);
    }
    let deleted_rows_sorted: Vec<usize> = (0..old_n).filter(|r| kept_old_indices.binary_search(r).is_err()).collect();
    (!deleted_rows_sorted.is_empty()).then_some(RowMap::Delete { deleted_rows_sorted, old_rows: old_n })
}

/// Reject `table.importCsv { replace: true }` when a frozen downstream `DataSheet` has an outbound
/// live link targeting `id` that would break or shift under the replacement (`F14`).
pub(crate) fn validate_outbound_links_before_replace_import(
    doc: &ProjectDocument,
    id: &SheetId,
    before: &DataSheet,
    after: &DataSheet,
) -> Result<(), EngineError> {
    let same_kind = before.kind() == after.kind();
    let plan_opt = same_kind.then(|| ConversionColPlan::between_same_kind_sheets(before, after).0);
    ensure_no_frozen_downstream_link_matching(doc, id, |_, region| {
        let LinkSource::InternalSheet { sheet_id: src_id, kind: InternalLinkKind::DataSheet, range, .. } = &region.spec.source else {
            return false;
        };
        if src_id != id {
            return false;
        }
        match plan_opt.as_ref() {
            None => true,
            Some(plan) => match plan.map_source_range(*range) {
                Ok(mapped) => mapped != *range,
                Err(_) => true,
            },
        }
    })
}

fn update_outbound_live_links_after_replace_import(
    doc: &mut ProjectDocument,
    id: &SheetId,
    plan_opt: Option<&ConversionColPlan>,
    warnings: &mut Vec<String>,
) {
    for other in &mut doc.data_sheets {
        if other.id == *id {
            continue;
        }
        let other_id = other.id.clone();
        other.linked_regions.retain_mut(|region| {
            let LinkSource::InternalSheet { sheet_id: src_id, kind: InternalLinkKind::DataSheet, range, .. } = &mut region.spec.source else {
                return true;
            };
            if src_id != id {
                return true;
            }
            let Some(plan) = plan_opt else {
                warnings.push(format!("Detached live link `{}` on `{other_id}` because replacing `{id}` changed its table archetype", region.id));
                return false;
            };
            if is_identity_col_plan(plan) {
                return true;
            }
            match plan.map_source_range(*range) {
                Ok(mapped) => {
                    *range = mapped;
                    true
                }
                Err(reason) => {
                    warnings.push(format!("Detached live link `{}` on `{other_id}` after replacing `{id}`: {reason}", region.id));
                    false
                }
            }
        });
    }
}

/// Remap downstream analyses, graphs, layouts, and outbound live links when `table.importCsv`
/// (`replace: true`) replaces an existing `DataSheet` (`F25`, `F14`).
///
/// For same-kind replacements, matches columns by unique title first via
/// [`ConversionColPlan::between_same_kind_sheets`] (preserving `#747` F25 positional fallback),
/// remaps row-title permutations/deletions via `remap_dependents_for_row_edit`, and updates
/// outbound live links. For archetype-changing replacements, invalidates/remaps dependent
/// analyses, graphs, layouts, and detaches incompatible outbound live links with clear warnings.
/// Carry the study design of `before` over to the table that replaces it, by the same column plan
/// as the analyses and graphs ([`remap_dependents_after_replace_import`]).
pub(crate) fn carry_study_design_after_replace(before: &DataSheet, after: &mut DataSheet) {
    let Some(mut sd) = before.study_design.clone() else {
        return;
    };
    let plan = (before.kind() == after.kind()).then(|| ConversionColPlan::between_same_kind_sheets(before, after).0);
    sd.map_columns(|c| plan.as_ref().and_then(|p| p.study_design_column(c)));
    after.study_design = Some(sd);
}

pub(crate) fn remap_dependents_after_replace_import(doc: &mut ProjectDocument, id: &SheetId, before: &DataSheet, after: &DataSheet) -> Vec<String> {
    if !sheet_has_downstream_dependents(doc, id) {
        return Vec::new();
    }
    if before.kind() != after.kind() {
        let mut warnings = vec![format!(
            "Replacing `{}` changed its table archetype from {} to {}; dependent analyses, graphs, and live links were invalidated or detached",
            id.as_str(),
            before.kind().label(),
            after.kind().label()
        )];
        update_outbound_live_links_after_replace_import(doc, id, None, &mut warnings);
        let plan = ConversionColPlan {
            cols: vec![ColMapTarget::Unmappable; before.archetype.column_count()],
            x_injected_at_col0: false,
            preserves_cell_shape: false,
            transposes_row_subcol: false,
            drop_stale_annotations_on_unmappable: true,
            target_table_kind: after.kind(),
            converted_col_count: after.archetype.column_count(),
        };
        let source_meta = SourceRemapMeta::from_data_sheet(before);
        warnings.extend(remap_result_and_graph_dependents(doc, id, &plan, &source_meta, Some(after)));
        return warnings;
    }
    let (plan, mut warnings) = ConversionColPlan::between_same_kind_sheets(before, after);
    update_outbound_live_links_after_replace_import(doc, id, Some(&plan), &mut warnings);
    if !is_identity_col_plan(&plan) {
        let source_meta = SourceRemapMeta::from_data_sheet(before);
        warnings.extend(remap_result_and_graph_dependents(doc, id, &plan, &source_meta, Some(after)));
    }
    if let Some(row_map) = row_title_replace_row_map(before, after)
        && let Err(err) = remap_dependents_for_row_edit(doc, id, &row_map, &mut warnings)
    {
        warnings.push(format!("Replacing `{}` changed row order in a way that could not preserve all baseline windows: {err}", id.as_str()));
    }
    warnings
}

/// Remap downstream dependents when one or more columns are appended to `target_sheet_id`
/// (e.g. `PlacementMode::AppendColumns` on `table.importCsv`, `F14`).
pub(crate) fn remap_dependents_on_append_columns(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    table_kind: TableKind,
    old_cols: usize,
    new_cols: usize,
    source_meta: &SourceRemapMeta,
) -> Vec<String> {
    if new_cols <= old_cols {
        return Vec::new();
    }
    let has_unselected_row_t = !matches!(table_kind, TableKind::Grouped | TableKind::Xy)
        && doc
            .result_sheets
            .iter()
            .any(|rs| !rs.frozen && rs.analysis.selected_data_sets.is_empty() && matches!(rs.analysis.kind, AnalysisKind::MultipleRowTTests(_)));
    let has_xy_default_ba = table_kind == TableKind::Xy
        && old_cols == 1
        && doc
            .result_sheets
            .iter()
            .any(|rs| !rs.frozen && matches!(&rs.analysis.kind, AnalysisKind::BlandAltman(ba) if ba.xy_compare_x_vs_y.is_none()));
    if table_kind != TableKind::Grouped && !has_unselected_row_t && !has_xy_default_ba {
        return Vec::new();
    }
    let cols = (0..old_cols).map(ColMapTarget::Exact).collect();
    let plan = ConversionColPlan {
        cols,
        x_injected_at_col0: false,
        preserves_cell_shape: true,
        transposes_row_subcol: false,
        drop_stale_annotations_on_unmappable: false,
        target_table_kind: table_kind,
        converted_col_count: new_cols,
    };
    remap_result_and_graph_dependents(doc, target_sheet_id, &plan, source_meta, None)
}

/// Remap downstream analyses and graphs when a linked `DataSheet`'s columns or row titles shifted
/// during link refresh (`F30`, `F33`).
pub(crate) fn remap_dependents_on_table_title_change(doc: &mut ProjectDocument, id: &SheetId, before: &DataSheet, after: &DataSheet) {
    remap_pivot_dataset_order(doc, id, before, after);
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
    let has_unselected_row_t = !matches!(table_kind, TableKind::Grouped | TableKind::Xy)
        && doc
            .result_sheets
            .iter()
            .any(|rs| !rs.frozen && rs.analysis.selected_data_sets.is_empty() && matches!(rs.analysis.kind, AnalysisKind::MultipleRowTTests(_)));
    let has_xy_default_ba = table_kind == TableKind::Xy
        && existing_cols == 1
        && doc
            .result_sheets
            .iter()
            .any(|rs| !rs.frozen && matches!(&rs.analysis.kind, AnalysisKind::BlandAltman(ba) if ba.xy_compare_x_vs_y.is_none()));
    if insert_idx > existing_cols || (insert_idx == existing_cols && table_kind != TableKind::Grouped && !has_unselected_row_t && !has_xy_default_ba)
    {
        return Vec::new();
    }
    let cols = (0..existing_cols).map(|c| ColMapTarget::Exact(if c >= insert_idx { c.saturating_add(1) } else { c })).collect();
    let plan = ConversionColPlan {
        cols,
        x_injected_at_col0: false,
        preserves_cell_shape: true,
        transposes_row_subcol: false,
        drop_stale_annotations_on_unmappable: false,
        target_table_kind: table_kind,
        converted_col_count: existing_cols.saturating_add(1),
    };
    remap_result_and_graph_dependents(doc, target_sheet_id, &plan, source_meta, None)
}

/// Remap analysis specifications (explicit `selected_data_sets`, analysis-specific column
/// references, column-title hooks, and eliminated-outlier column coordinates) and graph
/// specifications (`series`, `point_overrides`, comparisons, and `multivariate` encodings) when
/// strictly ascending `deleted_cols_sorted` are deleted from `existing_cols` on `target_sheet_id`,
/// shifting surviving indices down, dropping/warning on direct references to deleted columns, and
/// propagating through downstream transform chains with zero dangling indices (`Pitfall #18`).
pub(crate) fn remap_dependents_on_delete_column(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    table_kind: TableKind,
    deleted_cols_sorted: &[usize],
    existing_cols: usize,
    source_meta: &SourceRemapMeta,
) -> Vec<String> {
    if deleted_cols_sorted.is_empty() || deleted_cols_sorted.len() >= existing_cols {
        return Vec::new();
    }
    let remaining_cols = existing_cols.saturating_sub(deleted_cols_sorted.len());
    let cols = (0..existing_cols)
        .map(|c| match deleted_cols_sorted.binary_search(&c) {
            Ok(_) => ColMapTarget::Unmappable,
            Err(before) => ColMapTarget::Exact(c.saturating_sub(before)),
        })
        .collect();
    let plan = ConversionColPlan {
        cols,
        x_injected_at_col0: false,
        preserves_cell_shape: true,
        transposes_row_subcol: false,
        drop_stale_annotations_on_unmappable: false,
        target_table_kind: table_kind,
        converted_col_count: remaining_cols,
    };
    remap_result_and_graph_dependents_impl(doc, target_sheet_id, &plan, source_meta, None, true)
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
    let broken_ids: HashSet<SheetId> = impact.broken_result_reasons.iter().map(|(id, _)| id.clone()).collect();
    for (rid, _) in &impact.broken_result_reasons {
        if let Some(rs) = doc.result_sheet_mut(rid)
            && !rs.frozen
            && rs
                .analysis
                .source_sheet_id
                .as_ref()
                .is_some_and(|src| *src == *target_sheet_id || impact.unmappable_transform_ids.contains(src) || broken_ids.contains(src))
        {
            poison_analysis_spec_oob(&mut rs.analysis, POISON_COL_SENTINEL);
        }
    }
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
