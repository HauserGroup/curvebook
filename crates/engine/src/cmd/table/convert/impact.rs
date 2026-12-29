//! Conversion impact planning, warning assembly, and incoming-link preservation.

use std::collections::{HashSet, VecDeque};

use curvebook_doc::{CellCoord, DataSheet, InternalLinkKind, LinkSource, ProjectDocument, SheetId};
use curvebook_transform::{ConversionPreview, TargetArchetypeKind};
use serde_json::{Value, json};

use super::col_plan::{ColMapTarget, ConversionColPlan};
use super::remap_analysis::{SourceRemapMeta, analysis_references_sheet, remap_analysis_spec_for_conversion};
use super::remap_graph::{GraphRemapContext, graph_references_sheet, remap_graph_spec_for_conversion};
use super::{derive_transform_output_col_plan, is_identity_col_plan, predicted_transform_output_kind};

pub(super) struct ConversionImpact {
    pub(super) col_plan: ConversionColPlan,
    pub(super) warnings: Vec<String>,
    pub(super) incoming_links_lost: bool,
    pub(super) incoming_links_dropped: usize,
    pub(super) broken_result_reasons: Vec<(SheetId, String)>,
    pub(super) unmappable_transform_ids: HashSet<SheetId>,
    pub(super) broken_link_ids: Vec<(SheetId, String)>,
}

pub(super) fn plan_conversion_impacts(doc: &ProjectDocument, old_ds: &DataSheet, target_kind: TargetArchetypeKind) -> ConversionImpact {
    let col_plan = ConversionColPlan::build(old_ds, target_kind);
    let old_cols = old_ds.archetype.column_count();
    let mut warnings = Vec::new();
    let mut incoming_links_dropped = 0usize;
    if old_ds.kind() != col_plan.target_table_kind {
        for region in &old_ds.linked_regions {
            if col_plan.map_incoming_region_range(region.target_range, old_cols).is_none() {
                incoming_links_dropped += 1;
                warnings.push(format!(
                    "Incoming live link `{}` (col {}..={}) on `{}` cannot be mapped after {:?}->{target_kind:?} conversion and will be detached",
                    region.id,
                    region.target_range.start.col,
                    region.target_range.end.col,
                    old_ds.id,
                    old_ds.kind()
                ));
            }
        }
    }

    let source_meta = SourceRemapMeta::from_data_sheet(old_ds);
    let mut broken_result_reasons = Vec::new();
    let mut broken_ids: HashSet<SheetId> = HashSet::new();
    let mut unmappable_transform_ids: HashSet<SheetId> = HashSet::new();
    let mut visited: HashSet<SheetId> = HashSet::from([old_ds.id.clone()]);
    let mut queue: VecDeque<(SheetId, ConversionColPlan, SourceRemapMeta)> =
        VecDeque::from([(old_ds.id.clone(), col_plan.clone(), source_meta.clone())]);

    while let Some((curr_id, curr_plan, curr_meta)) = queue.pop_front() {
        let curr_changed = !is_identity_col_plan(&curr_plan) || curr_meta.source_kind != Some(curr_plan.target_table_kind);
        let mut unmappable_children: Vec<SheetId> = Vec::new();
        for rs in &doc.result_sheets {
            if rs.is_imported() || broken_ids.contains(&rs.id) || !analysis_references_sheet(&rs.analysis, &curr_id) {
                continue;
            }
            let mut staged = rs.analysis.clone();
            if let Err(reason) = remap_analysis_spec_for_conversion(&mut staged, &curr_id, &curr_plan, &curr_meta, &mut warnings) {
                warnings.push(format!("Result sheet `{}` will be marked failed: {reason}", rs.id));
                broken_ids.insert(rs.id.clone());
                broken_result_reasons.push((rs.id.clone(), reason));
                continue;
            }
            if rs.analysis.source_sheet_id.as_ref() == Some(&curr_id)
                && !rs.frozen
                && let Some(ref az) = rs.analyzable_data
            {
                let out_kind = predicted_transform_output_kind(&staged, curr_plan.target_table_kind);
                let out_meta = SourceRemapMeta::from_data_sheet(az);
                let out_kind_changed = out_meta.source_kind != Some(out_kind);
                if let Some(derived_plan) = derive_transform_output_col_plan(&rs.analysis, &staged, &curr_plan, &curr_meta, out_kind) {
                    if (!is_identity_col_plan(&derived_plan) || out_kind_changed) && visited.insert(rs.id.clone()) {
                        queue.push_back((rs.id.clone(), derived_plan, out_meta));
                    }
                } else if curr_changed {
                    unmappable_transform_ids.insert(rs.id.clone());
                    unmappable_children.push(rs.id.clone());
                }
            }
        }
        for child_id in unmappable_children {
            for down in &doc.result_sheets {
                if down.is_imported() || broken_ids.contains(&down.id) || down.analysis.source_sheet_id.as_ref() != Some(&child_id) {
                    continue;
                }
                let reason = format!(
                    "downstream analysis `{}` built on `{child_id}` could not be remapped after {} -> {} conversion of `{}`",
                    down.analysis.effective_title(),
                    old_ds.kind().label(),
                    col_plan.target_table_kind.label(),
                    old_ds.id
                );
                warnings.push(format!("Result sheet `{}` will be marked failed: {reason}", down.id));
                broken_ids.insert(down.id.clone());
                broken_result_reasons.push((down.id.clone(), reason));
            }
        }
        let graph_ctx = GraphRemapContext { converted_bounds: None, result_sheets: &doc.result_sheets, source_row_count: curr_meta.row_count };
        for gs in &doc.graph_sheets {
            if !graph_references_sheet(&gs.spec, &curr_id) {
                continue;
            }
            let mut staged_gs = gs.spec.clone();
            remap_graph_spec_for_conversion(&mut staged_gs, &curr_id, &curr_plan, &graph_ctx, &mut warnings, &gs.id);
        }
    }

    // Propagate upstream conversion failures to downstream result sheets built on broken transforms.
    loop {
        let mut added = false;
        for rs in &doc.result_sheets {
            if rs.is_imported() || broken_ids.contains(&rs.id) {
                continue;
            }
            if let Some(src_id) = rs.analysis.source_sheet_id.as_ref()
                && broken_ids.contains(src_id)
            {
                let reason = format!(
                    "upstream sheet `{src_id}` failed after {} -> {} conversion of `{}`",
                    old_ds.kind().label(),
                    col_plan.target_table_kind.label(),
                    old_ds.id
                );
                warnings.push(format!("Result sheet `{}` will be marked failed: {reason}", rs.id));
                broken_ids.insert(rs.id.clone());
                broken_result_reasons.push((rs.id.clone(), reason));
                added = true;
            }
        }
        if !added {
            break;
        }
    }

    let mut broken_link_ids = Vec::new();
    for ds in &doc.data_sheets {
        if ds.id == old_ds.id {
            continue;
        }
        for region in &ds.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &region.spec.source
                && *sheet_id == old_ds.id
                && let Err(reason) = col_plan.map_source_range(*range)
            {
                warnings.push(format!("Outgoing live link `{}` on `{}` referencing `{}` will be detached: {reason}", region.id, ds.id, old_ds.id));
                broken_link_ids.push((ds.id.clone(), region.id.clone()));
            }
        }
    }

    ConversionImpact {
        col_plan,
        warnings,
        incoming_links_lost: incoming_links_dropped > 0,
        incoming_links_dropped,
        broken_result_reasons,
        unmappable_transform_ids,
        broken_link_ids,
    }
}

fn collect_conversion_warnings(base: &ConversionPreview, impact: &ConversionImpact) -> Vec<String> {
    let mut merged_warnings: Vec<String> =
        base.warnings.iter().filter(|w| !w.contains("are not automatically remapped by archetype conversion")).cloned().collect();
    merged_warnings.extend(impact.warnings.iter().cloned());
    merged_warnings
}

pub(super) fn build_enriched_conversion_preview(base: &ConversionPreview, impact: &ConversionImpact) -> (Value, Vec<String>) {
    let merged_warnings = collect_conversion_warnings(base, impact);
    let mut val = serde_json::to_value(base).unwrap_or_else(|_| json!({}));
    if let Some(obj) = val.as_object_mut() {
        if impact.incoming_links_lost || !impact.broken_link_ids.is_empty() {
            obj.insert(String::from("lossy"), Value::Bool(true));
        }
        obj.insert(String::from("warnings"), Value::Array(merged_warnings.iter().cloned().map(Value::String).collect()));
    }
    (val, merged_warnings)
}

pub(super) fn preserve_mappable_incoming_links(old_ds: &DataSheet, converted: &mut DataSheet, plan: &ConversionColPlan) {
    if old_ds.kind() == plan.target_table_kind {
        return;
    }
    converted.linked_regions.clear();
    let old_cols = old_ds.archetype.column_count();
    for region in &old_ds.linked_regions {
        if let Some(mapped_range) = plan.map_incoming_region_range(region.target_range, old_cols) {
            let mut preserved = region.clone();
            preserved.target_range = mapped_range;
            preserved.spec.placement.anchor.col = mapped_range.start.col;
            if let Some(coords) = &mut preserved.owned_cells {
                let mut mapped_coords = Vec::with_capacity(coords.len());
                let mut all_mapped = true;
                for &coord in coords.iter() {
                    if let Some(ColMapTarget::Exact(new_c)) = plan.cols.get(coord.col) {
                        mapped_coords.push(CellCoord::new(coord.row, *new_c, coord.subcol));
                    } else {
                        all_mapped = false;
                        break;
                    }
                }
                if !all_mapped {
                    continue;
                }
                *coords = mapped_coords;
                preserved.sort_owned_cells();
            }
            converted.linked_regions.push(preserved);
        }
    }
}
