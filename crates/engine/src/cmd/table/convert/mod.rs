//! Table archetype conversion planning, dependent-sheet impact analysis, and execution (`table.convertArchetype`).

mod col_plan;
mod impact;
mod remap_analysis;
mod remap_graph;

use std::collections::{BTreeMap, HashSet};

use curvebook_doc::{
    DataSetColumn, DataSheet, DocError, InternalLinkKind, LinkSource, LinkedDataRegion, ProjectDocument, SheetId, TableArchetype, TableKind,
};
use curvebook_transform::{convert_datasheet_archetype, preview_datasheet_conversion};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use self::col_plan::ColMapTarget;
pub(crate) use self::col_plan::ConversionColPlan;
use self::impact::{ConversionImpact, build_enriched_conversion_preview, plan_conversion_impacts, preserve_mappable_incoming_links};
use self::remap_analysis::analysis_references_sheet;
pub(crate) use self::remap_analysis::remap_analysis_spec_for_conversion;
pub(crate) use self::remap_graph::remap_graph_spec_for_conversion;
use self::remap_graph::{ConvertedSheetBounds, graph_references_sheet};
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
    converted.prune_stale_plate_well_origins();
    if let Some(slot) = doc.data_sheets.get_mut(idx) {
        *slot = converted;
    }
    apply_conversion_dependents(doc, &sheet_id, &impact);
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

fn remap_result_and_graph_dependents(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    converted_sheet_override: Option<&DataSheet>,
) {
    let mut scratch_warnings = Vec::new();
    for rs in &mut doc.result_sheets {
        if rs.is_imported() || rs.frozen {
            continue;
        }
        if analysis_references_sheet(&rs.analysis, target_sheet_id) {
            let _ = remap_analysis_spec_for_conversion(&mut rs.analysis, target_sheet_id, plan, &mut scratch_warnings);
        }
        for outlier in &mut rs.eliminated_outliers {
            if outlier.sheet_id == *target_sheet_id
                && let Ok(new_c) = plan.map_one(outlier.col, "outlier reference")
            {
                outlier.col = new_c;
            }
        }
    }
    let needs_bounds = doc.graph_sheets.iter().any(|gs| !gs.spec.point_overrides.is_empty() && graph_references_sheet(&gs.spec, target_sheet_id));
    let converted_bounds = if needs_bounds {
        converted_sheet_override.or_else(|| doc.data_sheet(target_sheet_id)).map(ConvertedSheetBounds::from_data_sheet)
    } else {
        None
    };
    for gs in &mut doc.graph_sheets {
        if graph_references_sheet(&gs.spec, target_sheet_id) {
            remap_graph_spec_for_conversion(&mut gs.spec, target_sheet_id, plan, converted_bounds.as_ref(), &mut scratch_warnings, &gs.id);
        }
    }
}

/// Carry positional analysis and graph references across a permutation of pivot datasets.
pub(crate) fn remap_pivot_dataset_order(doc: &mut ProjectDocument, id: &SheetId, before: &DataSheet, after: &DataSheet) {
    fn datasets(archetype: &TableArchetype) -> &[DataSetColumn] {
        match archetype {
            TableArchetype::Xy(table) => &table.data_sets,
            TableArchetype::Column(table) => &table.data_sets,
            TableArchetype::Grouped(table) => &table.data_sets,
            TableArchetype::Contingency(table) => &table.data_sets,
            _ => &[],
        }
    }

    let old = datasets(&before.archetype);
    let new = datasets(&after.archetype);
    if before.kind() != after.kind() || old.len() != new.len() || old.iter().zip(new).all(|(a, b)| a.title == b.title) {
        return;
    }
    let indices: BTreeMap<&str, usize> = new.iter().enumerate().map(|(idx, ds)| (ds.title.as_str(), idx)).collect();
    let mut mapped = HashSet::new();
    let Some(cols) = old
        .iter()
        .map(|ds| indices.get(ds.title.as_str()).copied().filter(|idx| mapped.insert(*idx)).map(ColMapTarget::Exact))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let plan = ConversionColPlan {
        cols,
        x_injected_at_col0: false,
        preserves_cell_shape: true,
        transposes_row_subcol: false,
        target_table_kind: after.kind(),
        converted_col_count: new.len(),
    };
    remap_result_and_graph_dependents(doc, id, &plan, Some(after));
}

/// Remap analysis specifications (explicit `selected_data_sets`, analysis-specific column
/// references, column-title hooks, and eliminated-outlier column coordinates) and graph
/// specifications (`series`, `point_overrides`, and `multivariate` encodings) when a column is
/// inserted at `insert_idx < existing_cols` on `target_sheet_id`.
pub(crate) fn remap_dependents_on_insert_column(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    table_kind: TableKind,
    insert_idx: usize,
    existing_cols: usize,
) {
    if insert_idx >= existing_cols {
        return;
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
    remap_result_and_graph_dependents(doc, target_sheet_id, &plan, None);
}

fn apply_conversion_dependents(doc: &mut ProjectDocument, target_sheet_id: &SheetId, impact: &ConversionImpact) {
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
    remap_result_and_graph_dependents(doc, target_sheet_id, &impact.col_plan, None);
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
