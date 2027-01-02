//! Project lifecycle, file open/save/merge, template, inspection, and recalculation commands.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use curvebook_doc::{
    DocError, ErrorCode, MAX_PROJECT_IMAGE_ASSET_BYTES, MAX_PROJECT_IMAGE_ASSETS, MAX_SHEETS_PER_PROJECT, MAX_TITLE_BYTES, ProjectDocument, SheetId,
    SheetOrigin, truncate_utf8_to_bytes, validate_project_cells,
};
use curvebook_format::{
    ArchiveKind, MAX_ARCHIVE_FILE_BYTES, instantiate_template_bytes_with_warnings, open_archive_bytes_with_warnings,
    open_project_bytes_with_warnings, save_project_bytes, save_template_bytes, strip_project_data_for_template,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::cmd::Ctx;
use crate::cmd::helpers::{
    bad_input, bad_input_ptr, check_mcp_inline_return_budget, decode_base64_capped, encode_base64, parse_sheet_id, resolve_optional_utc_timestamp,
    sync_info_linked_data_sheets,
};
use crate::services::normalize_loaded_document;
use crate::{CommandOutcome, EngineError, dag};

use super::recalculate_with_links_under_policy_and_warnings;

/// Validate an optional caller-supplied merge timestamp (`unix:<seconds>` or ISO-8601 UTC),
/// defaulting to current UTC wall-clock time when omitted.
pub(in crate::cmd) fn resolve_optional_merged_at(raw: Option<&str>) -> Result<String, EngineError> {
    resolve_optional_utc_timestamp(raw, "merged_at")
}

/// Extract a sanitized basename-only `source_label` from an optional path (stripping both `/` and `\`
/// directories and control characters, never leaking full paths, and capping to [`MAX_TITLE_BYTES`]).
#[must_use]
pub(in crate::cmd) fn extract_source_label(path: Option<&str>, fallback: &str) -> String {
    let candidate = path
        .map(|raw| {
            let trimmed = raw.trim().trim_end_matches(['/', '\\']);
            let leaf = trimmed.rsplit(['/', '\\']).next().unwrap_or("");
            let cleaned: String = leaf.chars().filter(|ch| !ch.is_control() && *ch != '/' && *ch != '\\').collect();
            cleaned.trim().to_owned()
        })
        .filter(|s| !s.is_empty() && s != "." && s != "..");
    let chosen = candidate.unwrap_or_else(|| fallback.to_owned());
    let clipped = truncate_utf8_to_bytes(&chosen, MAX_TITLE_BYTES).trim().to_owned();
    if clipped.is_empty() { fallback.to_owned() } else { clipped }
}

/// Stamp `origin` onto every sheet across all five sections of `doc`.
pub(in crate::cmd) fn stamp_document_origin(doc: &mut ProjectDocument, origin: &SheetOrigin) {
    for ds in &mut doc.data_sheets {
        ds.origin = Some(origin.clone());
    }
    for info in &mut doc.info_sheets {
        info.origin = Some(origin.clone());
    }
    for rs in &mut doc.result_sheets {
        rs.origin = Some(origin.clone());
    }
    for gs in &mut doc.graph_sheets {
        gs.origin = Some(origin.clone());
    }
    for ls in &mut doc.layout_sheets {
        ls.origin = Some(origin.clone());
    }
}

pub(in crate::cmd) fn collect_all_sheet_ids(doc: &ProjectDocument) -> HashSet<String> {
    let mut ids = HashSet::with_capacity(doc.total_sheet_count());
    for id in doc
        .data_sheets
        .iter()
        .map(|s| &s.id)
        .chain(doc.info_sheets.iter().map(|s| &s.id))
        .chain(doc.result_sheets.iter().map(|s| &s.id))
        .chain(doc.graph_sheets.iter().map(|s| &s.id))
        .chain(doc.layout_sheets.iter().map(|s| &s.id))
    {
        ids.insert(id.as_str().to_owned());
    }
    ids
}

fn truncate_utf8_prefix(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let end = s.char_indices().map(|(i, c)| i + c.len_utf8()).take_while(|&end| end <= max_bytes).last().unwrap_or(0);
    s.get(..end).unwrap_or("")
}

pub(in crate::cmd) fn next_collision_free_sheet_id(original: &SheetId, reserved: &mut HashSet<String>) -> Result<SheetId, EngineError> {
    let raw = original.as_str().trim();
    let base = if raw.is_empty() { "sheet" } else { raw };
    for suffix in 2..=100_000_usize {
        let suffix_tag = format!("-{suffix}");
        let budget = curvebook_doc::error::MAX_SHEET_ID_BYTES.saturating_sub(suffix_tag.len());
        let prefix = truncate_utf8_prefix(base, budget);
        let candidate_raw = if prefix.is_empty() { format!("s{suffix_tag}") } else { format!("{prefix}{suffix_tag}") };
        let candidate = SheetId::try_new(candidate_raw)?;
        if reserved.insert(candidate.as_str().to_owned()) {
            return Ok(candidate);
        }
    }
    Err(EngineError::with_code(ErrorCode::ResourceLimit, format!("exhausted collision-free sheet IDs for `{raw}`")))
}

fn collect_inline_hook_sheet_ids(text: &str, out: &mut HashSet<SheetId>) {
    for hook in curvebook_doc::extract_template_hooks(text) {
        if let Some(sid) = hook.upstream_sheet_id() {
            out.insert(sid.clone());
        }
    }
    let mut rest = text;
    while let Some((_, after_open)) = rest.split_once("{{") {
        let Some((inner, tail)) = after_open.split_once("}}") else {
            break;
        };
        let parts: Vec<&str> = inner.trim().split(':').map(str::trim).collect();
        if let ["scalar", sheet, rest_parts @ ..] = parts.as_slice()
            && !sheet.is_empty()
            && !rest_parts.is_empty()
        {
            out.insert(SheetId::new(*sheet));
        }
        rest = tail;
    }
}

fn collect_graph_referenced_sheet_ids(gs: &curvebook_doc::GraphSheet, refs: &mut HashSet<SheetId>) {
    refs.insert(gs.spec.primary_source_sheet_id.clone());
    for s in &gs.spec.series {
        refs.insert(s.source_sheet_id.clone());
        if let Some(ov) = &s.regression_overlay {
            refs.insert(ov.result_sheet_id.clone());
        }
        if let Some(label) = &s.legend_label {
            collect_inline_hook_sheet_ids(label, refs);
        }
    }
    for cmp in &gs.spec.comparisons {
        refs.insert(cmp.result_sheet_id.clone());
        if let curvebook_doc::BracketLabelMode::Custom(label) = &cmp.label_mode {
            collect_inline_hook_sheet_ids(label, refs);
        }
    }
    if let Some(cld) = &gs.spec.compact_letter_display {
        refs.insert(cld.result_sheet_id.clone());
    }
    for ann in &gs.spec.annotations {
        match ann {
            curvebook_doc::GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. }
            | curvebook_doc::GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                refs.insert(result_sheet_id.clone());
            }
            curvebook_doc::GraphAnnotation::TextBox { markdown, .. } => collect_inline_hook_sheet_ids(markdown, refs),
            _ => {}
        }
    }
    for h in gs.spec.inline_hooks() {
        if let Some(sid) = h.upstream_sheet_id() {
            refs.insert(sid.clone());
        }
    }
    collect_inline_hook_sheet_ids(&gs.spec.title, refs);
    for axis in [&gs.spec.x_axis, &gs.spec.y_axis].into_iter().chain(gs.spec.y2_axis.as_ref()) {
        collect_inline_hook_sheet_ids(&axis.title, refs);
        for tick in &axis.additional_ticks {
            if let Some(label) = &tick.label {
                collect_inline_hook_sheet_ids(label, refs);
            }
        }
        for thr in &axis.thresholds {
            if let Some(label) = &thr.label {
                collect_inline_hook_sheet_ids(label, refs);
            }
        }
    }
    for note in &gs.floating_notes {
        collect_inline_hook_sheet_ids(&note.body_markdown, refs);
    }
    if let Some(caption) = &gs.spec.caption {
        for span in &caption.spans {
            let binding = match &span.kind {
                curvebook_doc::CaptionSpanKind::LinkedClause { binding, .. }
                | curvebook_doc::CaptionSpanKind::OverriddenFact { binding, .. } => Some(binding),
                curvebook_doc::CaptionSpanKind::AuthorProse { .. }
                | curvebook_doc::CaptionSpanKind::RemovedOptionalPlaceholder { .. } => None,
            };
            if let Some(binding) = binding {
                match binding {
                    curvebook_doc::CaptionBindingTarget::Graph { sheet_id } => {
                        refs.insert(sheet_id.clone());
                    }
                    curvebook_doc::CaptionBindingTarget::Result { result_sheet_id }
                    | curvebook_doc::CaptionBindingTarget::Comparison { result_sheet_id, .. } => {
                        refs.insert(result_sheet_id.clone());
                    }
                    curvebook_doc::CaptionBindingTarget::Group { source_sheet_id, .. } => {
                        refs.insert(source_sheet_id.clone());
                    }
                    curvebook_doc::CaptionBindingTarget::CountingUnit { result_sheet_id, source_sheet_id, .. } => {
                        if let Some(rid) = result_sheet_id {
                            refs.insert(rid.clone());
                        }
                        refs.insert(source_sheet_id.clone());
                    }
                    curvebook_doc::CaptionBindingTarget::Broken { former_sheet_id: Some(fid), .. } => {
                        refs.insert(fid.clone());
                    }
                    curvebook_doc::CaptionBindingTarget::Broken { former_sheet_id: None, .. }
                    | curvebook_doc::CaptionBindingTarget::AxisUnit { .. }
                    | curvebook_doc::CaptionBindingTarget::Panel { .. } => {}
                }
            }
        }
    }
}

fn collect_info_referenced_sheet_ids(info: &curvebook_doc::InfoSheet, refs: &mut HashSet<SheetId>) {
    for ds_id in &info.linked_data_sheets {
        refs.insert(ds_id.clone());
    }
    collect_inline_hook_sheet_ids(&info.notes_markdown, refs);
    for note in &info.floating_notes {
        collect_inline_hook_sheet_ids(&note.body_markdown, refs);
    }
}

fn collect_result_referenced_sheet_ids(rs: &curvebook_doc::ResultSheet, refs: &mut HashSet<SheetId>) {
    if let Some(src) = &rs.analysis.source_sheet_id {
        refs.insert(src.clone());
    }
    for up in rs.analysis.kind.upstream_sheet_ids() {
        refs.insert(up);
    }
    for o in &rs.eliminated_outliers {
        refs.insert(o.sheet_id.clone());
    }
    for note in &rs.floating_notes {
        collect_inline_hook_sheet_ids(&note.body_markdown, refs);
    }
    if let Some(analyzable) = &rs.analyzable_data {
        if let Some(iid) = &analyzable.info_sheet_id {
            refs.insert(iid.clone());
        }
        for reg in &analyzable.linked_regions {
            if let Some(up) = reg.spec.source.upstream_sheet_id() {
                refs.insert(up.clone());
            }
        }
        for note in &analyzable.floating_notes {
            collect_inline_hook_sheet_ids(&note.body_markdown, refs);
        }
    }
}

fn collect_layout_referenced_sheet_ids(ls: &curvebook_doc::LayoutSheet, refs: &mut HashSet<SheetId>) {
    for item in &ls.spec.items {
        match item {
            curvebook_doc::LayoutItem::LiveGraph { graph_sheet_id, .. } => {
                refs.insert(graph_sheet_id.clone());
            }
            curvebook_doc::LayoutItem::LiveTable { source_sheet_id, .. } => {
                refs.insert(source_sheet_id.clone());
            }
            curvebook_doc::LayoutItem::TextCallout { markdown, .. } => collect_inline_hook_sheet_ids(markdown, refs),
            curvebook_doc::LayoutItem::EmbeddedImage { .. } => {}
        }
    }
    for note in &ls.floating_notes {
        collect_inline_hook_sheet_ids(&note.body_markdown, refs);
    }
}

pub(in crate::cmd) fn collect_slice_referenced_sheet_ids(
    info: Option<&curvebook_doc::InfoSheet>,
    results: &[curvebook_doc::ResultSheet],
    graphs: &[curvebook_doc::GraphSheet],
    layouts: &[curvebook_doc::LayoutSheet],
) -> HashSet<SheetId> {
    let mut refs = HashSet::new();
    if let Some(info_sheet) = info {
        collect_info_referenced_sheet_ids(info_sheet, &mut refs);
    }
    for rs in results {
        collect_result_referenced_sheet_ids(rs, &mut refs);
    }
    for gs in graphs {
        collect_graph_referenced_sheet_ids(gs, &mut refs);
    }
    for ls in layouts {
        collect_layout_referenced_sheet_ids(ls, &mut refs);
    }
    refs
}

fn collect_all_referenced_sheet_ids(doc: &ProjectDocument) -> HashSet<SheetId> {
    let mut refs = HashSet::new();
    for ds in &doc.data_sheets {
        if let Some(iid) = &ds.info_sheet_id {
            refs.insert(iid.clone());
        }
        for reg in &ds.linked_regions {
            if let Some(up) = reg.spec.source.upstream_sheet_id() {
                refs.insert(up.clone());
            }
        }
        for note in &ds.floating_notes {
            collect_inline_hook_sheet_ids(&note.body_markdown, &mut refs);
        }
    }
    for info in &doc.info_sheets {
        collect_info_referenced_sheet_ids(info, &mut refs);
    }
    for rs in &doc.result_sheets {
        collect_result_referenced_sheet_ids(rs, &mut refs);
    }
    for gs in &doc.graph_sheets {
        collect_graph_referenced_sheet_ids(gs, &mut refs);
    }
    for ls in &doc.layout_sheets {
        collect_layout_referenced_sheet_ids(ls, &mut refs);
    }
    for group in &doc.axis_link_groups {
        for member in &group.members {
            refs.insert(member.clone());
        }
    }
    refs
}

/// Isolate external-donor sheet references outside `mapped_donor_ids` so cloned/applied donor
/// sheets never silently bind to unrelated host sheets sharing the same ID (`CB-1516`).
pub(in crate::cmd) fn plan_external_donor_isolation_remap(
    host_ids: &HashSet<String>,
    mapped_donor_ids: &HashSet<SheetId>,
    referenced_donor_ids: &HashSet<SheetId>,
    reserved: &mut HashSet<String>,
) -> Result<(BTreeMap<SheetId, SheetId>, Vec<String>), EngineError> {
    let mut remap = BTreeMap::new();
    let mut warnings = Vec::new();
    let mut candidates: Vec<SheetId> = referenced_donor_ids.iter().cloned().collect();
    candidates.sort();
    for ref_id in candidates {
        if mapped_donor_ids.contains(&ref_id) {
            continue;
        }
        if host_ids.contains(ref_id.as_str()) || reserved.contains(ref_id.as_str()) {
            let unlinked_base = SheetId::new(format!("unlinked-{}", ref_id.as_str()));
            let isolated = next_collision_free_sheet_id(&unlinked_base, reserved)?;
            warnings.push(format!(
                "isolated unmapped external donor reference `{}` as `{}` so it does not silently bind to host sheet `{}`",
                ref_id.as_str(),
                isolated.as_str(),
                ref_id.as_str()
            ));
            remap.insert(ref_id, isolated);
        } else {
            warnings.push(format!("external donor reference `{}` is outside the cloned linked sheets and remains unlinked", ref_id.as_str()));
        }
    }
    Ok((remap, warnings))
}

fn plan_dangling_host_collision_remap(
    host_ids: &HashSet<String>,
    imported: &ProjectDocument,
    extra_reserved: &HashSet<String>,
) -> Result<(BTreeMap<SheetId, SheetId>, Vec<String>), EngineError> {
    let imported_ids: HashSet<String> = collect_all_sheet_ids(imported);
    let mut reserved: HashSet<String> = host_ids.union(&imported_ids).cloned().collect();
    reserved.extend(extra_reserved.iter().cloned());
    let mut remap = BTreeMap::new();
    let mut warnings = Vec::new();
    let mut candidates: Vec<SheetId> = collect_all_referenced_sheet_ids(imported).into_iter().collect();
    candidates.sort();
    for ref_id in candidates {
        if !imported_ids.contains(ref_id.as_str()) && host_ids.contains(ref_id.as_str()) {
            let unlinked_base = SheetId::new(format!("unlinked-{}", ref_id.as_str()));
            let isolated = next_collision_free_sheet_id(&unlinked_base, &mut reserved)?;
            warnings.push(format!(
                "isolated dangling imported reference `{}` as `{}` so it does not silently bind to host sheet `{}`",
                ref_id.as_str(),
                isolated.as_str(),
                ref_id.as_str()
            ));
            remap.insert(ref_id, isolated);
        }
    }
    Ok((remap, warnings))
}

fn plan_imported_id_remap(
    doc_ids: &HashSet<String>,
    doc_refs: &HashSet<SheetId>,
    imported: &ProjectDocument,
    imported_refs: &HashSet<SheetId>,
) -> Result<(HashMap<SheetId, SheetId>, HashSet<String>), EngineError> {
    let mut reserved = doc_ids.clone();
    reserved.extend(collect_all_sheet_ids(imported));
    reserved.extend(doc_refs.iter().map(|id| id.as_str().to_owned()));
    reserved.extend(imported_refs.iter().map(|id| id.as_str().to_owned()));

    let mut seen_imported: HashSet<String> = HashSet::with_capacity(imported.total_sheet_count());
    let mut id_map: HashMap<SheetId, SheetId> = HashMap::new();

    for orig_id in imported
        .data_sheets
        .iter()
        .map(|s| &s.id)
        .chain(imported.info_sheets.iter().map(|s| &s.id))
        .chain(imported.result_sheets.iter().map(|s| &s.id))
        .chain(imported.graph_sheets.iter().map(|s| &s.id))
        .chain(imported.layout_sheets.iter().map(|s| &s.id))
    {
        let key = orig_id.as_str();
        let collides_with_host_ref = doc_refs.iter().any(|r| r.as_str() == key);
        let needs_remap = doc_ids.contains(key) || collides_with_host_ref || !seen_imported.insert(key.to_owned());
        if needs_remap {
            let new_id = next_collision_free_sheet_id(orig_id, &mut reserved)?;
            id_map.entry(orig_id.clone()).or_insert(new_id);
        }
    }
    Ok((id_map, reserved))
}

/// Merge all sheets and referenced image assets from `imported` into `doc` using the single
/// canonical cap-checked, collision-renumbering, DAG-cycle-checked path (§10.1, §10.2).
///
/// Leaves behind `imported.checkpoints`, project-level settings/title, `active_sheet_id`, and
/// `family_anchor_sheet_id`, and preserves `ResultStatus::Imported` / `ImportedStale`.
pub(in crate::cmd) fn merge_imported_document(doc: &mut ProjectDocument, imported: ProjectDocument) -> Result<(), EngineError> {
    let _ = merge_imported_document_with_remap(doc, imported)?;
    Ok(())
}

/// Merge all sheets and referenced image assets from `imported` into `doc`, returning the
/// collision-renumbering map (`original_sheet_id -> merged_sheet_id`) applied to colliding sheets.
pub(in crate::cmd) fn merge_imported_document_with_remap(
    doc: &mut ProjectDocument,
    imported: ProjectDocument,
) -> Result<BTreeMap<SheetId, SheetId>, EngineError> {
    let (remap, _warnings) = merge_imported_document_with_remap_and_warnings(doc, imported)?;
    Ok(remap)
}

fn merge_imported_document_with_remap_and_warnings(
    doc: &mut ProjectDocument,
    mut imported: ProjectDocument,
) -> Result<(BTreeMap<SheetId, SheetId>, Vec<String>), EngineError> {
    let total_sheets = doc.total_sheet_count().saturating_add(imported.total_sheet_count());
    if total_sheets > MAX_SHEETS_PER_PROJECT {
        return Err(EngineError::from(DocError::TooManySheets { count: total_sheets, max: MAX_SHEETS_PER_PROJECT }));
    }
    let existing_cells = doc.total_allocated_cells()?;
    let added_cells = imported.total_allocated_cells()?;
    validate_project_cells(existing_cells, added_cells)?;
    let existing_asset_ids: HashSet<&str> = doc.image_assets.iter().map(|a| a.asset_id.as_str()).collect();
    let existing_asset_bytes = doc.image_assets.iter().fold(0usize, |acc, a| acc.saturating_add(a.bytes.len()));
    let mut added_asset_ids: HashSet<&str> = HashSet::new();
    let mut added_asset_bytes = 0usize;
    for asset in &imported.image_assets {
        if !existing_asset_ids.contains(asset.asset_id.as_str()) && added_asset_ids.insert(asset.asset_id.as_str()) {
            added_asset_bytes = added_asset_bytes.saturating_add(asset.bytes.len());
        }
    }
    let total_assets = doc.image_assets.len().saturating_add(added_asset_ids.len());
    if total_assets > MAX_PROJECT_IMAGE_ASSETS {
        return Err(EngineError::from(DocError::TooManyImageAssets { count: total_assets, max: MAX_PROJECT_IMAGE_ASSETS }));
    }
    let total_asset_bytes = existing_asset_bytes.saturating_add(added_asset_bytes);
    if total_asset_bytes > MAX_PROJECT_IMAGE_ASSET_BYTES {
        return Err(EngineError::from(DocError::ImageAssetsTooLarge { total_bytes: total_asset_bytes, max_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES }));
    }
    let total_axis_link_groups = doc.axis_link_groups.len().saturating_add(imported.axis_link_groups.len());
    if total_axis_link_groups > curvebook_doc::MAX_AXIS_LINK_GROUPS {
        return Err(EngineError::from(DocError::InvalidGraphSpec {
            field: "axis_link_groups",
            reason: "axis_link_groups count exceeds MAX_AXIS_LINK_GROUPS",
        }));
    }

    curvebook_doc::pin_unscoped_info_hooks_in_document(&mut imported);
    let doc_ids = collect_all_sheet_ids(doc);
    let doc_refs = collect_all_referenced_sheet_ids(doc);
    let imp_ids = collect_all_sheet_ids(&imported);
    let imp_refs = collect_all_referenced_sheet_ids(&imported);

    let host_missing_before: Vec<SheetId> = doc_refs.iter().filter(|id| !doc_ids.contains(id.as_str())).cloned().collect();
    let imp_missing_before: Vec<SheetId> = imp_refs.iter().filter(|id| !imp_ids.contains(id.as_str())).cloned().collect();

    let (id_map, reserved_after_id_plan) = plan_imported_id_remap(&doc_ids, &doc_refs, &imported, &imp_refs)?;
    let btree_map: BTreeMap<SheetId, SheetId> = id_map.into_iter().collect();
    let (dangling_remap, dangling_warnings) = plan_dangling_host_collision_remap(&doc_ids, &imported, &reserved_after_id_plan)?;
    if !dangling_remap.is_empty() {
        curvebook_doc::remap_document_sheet_references(&mut imported, &dangling_remap);
    }
    if !btree_map.is_empty() {
        curvebook_doc::remap_document_sheet_ids(&mut imported, &btree_map);
    }

    let mut post_merge_ids = doc_ids;
    post_merge_ids.extend(collect_all_sheet_ids(&imported));
    for missing in &host_missing_before {
        if post_merge_ids.contains(missing.as_str()) {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("merge plan collided with unresolved host reference `{}`", missing.as_str()),
            ));
        }
    }
    for missing in &imp_missing_before {
        let effective = dangling_remap.get(missing).unwrap_or(missing);
        if post_merge_ids.contains(effective.as_str()) {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("merge plan collided with unresolved imported reference `{}`", effective.as_str()),
            ));
        }
    }

    // Preserve unresolved state of bare `{{info:Key}}` tokens and unscoped Info hooks in BOTH merge
    // directions when the originating project has no `InfoSheet` and the other side does.
    let mut sentinel_reserved: HashSet<String> = post_merge_ids.clone();
    sentinel_reserved.extend(reserved_after_id_plan);
    sentinel_reserved.extend(dangling_remap.values().map(|id| id.as_str().to_owned()));
    if doc.info_sheets.is_empty() && !imported.info_sheets.is_empty() {
        let host_unresolved_info_id = next_collision_free_sheet_id(&SheetId::new("unresolved-info"), &mut sentinel_reserved)?;
        curvebook_doc::remap::pin_unscoped_info_hooks_with_id(doc, &host_unresolved_info_id);
    } else if imported.info_sheets.is_empty() && !doc.info_sheets.is_empty() {
        let imp_unresolved_info_id = next_collision_free_sheet_id(&SheetId::new("unresolved-info"), &mut sentinel_reserved)?;
        curvebook_doc::remap::pin_unscoped_info_hooks_with_id(&mut imported, &imp_unresolved_info_id);
    }

    for asset in imported.image_assets {
        doc.upsert_image_asset(asset)?;
    }
    for ds in imported.data_sheets {
        doc.add_data_sheet(ds)?;
    }
    for info in imported.info_sheets {
        doc.add_info_sheet(info)?;
    }
    for res in imported.result_sheets {
        doc.add_result_sheet(res)?;
    }
    for gs in imported.graph_sheets {
        doc.add_graph_sheet(gs)?;
    }
    for ls in imported.layout_sheets {
        doc.add_layout_sheet(ls)?;
    }
    for legacy in imported.legacy_unverified_links {
        if !doc.legacy_unverified_links.iter().any(|l| l.sheet_id == legacy.sheet_id && l.region_id == legacy.region_id) {
            doc.legacy_unverified_links.push(legacy);
        }
    }
    if !imported.axis_link_groups.is_empty() {
        let mut seen_group_ids: HashSet<String> = doc.axis_link_groups.iter().map(|g| g.id.clone()).collect();
        for mut group in imported.axis_link_groups {
            if !seen_group_ids.insert(group.id.clone()) {
                let base = if group.id.trim().is_empty() { "axis-link" } else { group.id.as_str() };
                let mut assigned = None;
                for suffix in 2..=100_000_usize {
                    let tag = format!("-{suffix}");
                    let budget = MAX_TITLE_BYTES.saturating_sub(tag.len());
                    let prefix = truncate_utf8_prefix(base, budget);
                    let candidate = if prefix.is_empty() { format!("g{tag}") } else { format!("{prefix}{tag}") };
                    if seen_group_ids.insert(candidate.clone()) {
                        assigned = Some(candidate);
                        break;
                    }
                }
                let Some(unique_id) = assigned else {
                    return Err(EngineError::with_code(
                        ErrorCode::ResourceLimit,
                        format!("exhausted collision-free axis link group IDs for `{}`", group.id),
                    ));
                };
                group.id = unique_id;
            }
            doc.axis_link_groups.push(group);
        }
        doc.prune_dangling_axis_link_members();
        doc.validate_axis_link_groups()?;
    }
    let _ = dag::topological_order(doc)?;
    Ok((btree_map, dangling_warnings))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewProjectParams {
    /// Title for the new project (defaults to `Untitled Project`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// `false` refuses with a conflict when the open project has unsaved changes (default: replace it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discard_unsaved: Option<bool>,
}

pub(crate) fn exec_file_new(ctx: &mut Ctx<'_>, parsed: NewProjectParams) -> Result<CommandOutcome, EngineError> {
    exec_new_project_with_id(ctx, "file.new", parsed)
}

pub(crate) fn exec_project_new(ctx: &mut Ctx<'_>, parsed: NewProjectParams) -> Result<CommandOutcome, EngineError> {
    exec_new_project_with_id(ctx, "project.new", parsed)
}

fn exec_new_project_with_id(ctx: &mut Ctx<'_>, command_id: &str, parsed: NewProjectParams) -> Result<CommandOutcome, EngineError> {
    let was_dirty = ctx.session.is_dirty();
    if was_dirty && parsed.discard_unsaved == Some(false) {
        return Err(EngineError::with_code(ErrorCode::Conflict, "active project has unsaved changes; refusing to discard")
            .with_remediation("Save the project first, or pass `discard_unsaved: true` to discard unsaved edits.")
            .with_details(json!({ "pointer": "/discard_unsaved" })));
    }
    let title = parsed.title.unwrap_or_else(|| String::from("Untitled Project"));
    let doc = ProjectDocument::new(title)?;
    let result_title = doc.title.clone();
    ctx.session.doc = doc;
    ctx.session.clear_authorized_external_link_paths();
    ctx.session.set_file_path(None, false);
    Ok(CommandOutcome::mutated(command_id, "created new project", json!({ "title": result_title, "discarded_unsaved": was_dirty })))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenExampleParams {
    /// Built-in example project slug (defaults to `dose-response-4pl`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example_id: Option<String>,
    /// Open mode: `complete` (default) or `starter`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

pub(crate) fn exec_project_open_example(ctx: &mut Ctx<'_>, parsed: OpenExampleParams) -> Result<CommandOutcome, EngineError> {
    let example_id = match parsed.example_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(slug) => crate::examples::ExampleProjectId::from_slug(slug).ok_or_else(|| {
            EngineError::with_code(ErrorCode::NotFound, format!("unknown example project `{slug}`"))
                .with_details(json!({ "pointer": "/example_id", "example_id": slug }))
        })?,
        None => crate::examples::ExampleProjectId::DoseResponse4pl,
    };
    let mode = match parsed.mode.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => crate::examples::ExampleOpenMode::from_wire(raw).ok_or_else(|| {
            bad_input(format!("unknown example open mode `{raw}` (use `complete` or `starter`)"))
                .with_details(json!({ "pointer": "/mode", "mode": raw }))
        })?,
        None => crate::examples::ExampleOpenMode::CompleteProject,
    };
    let example_session = crate::examples::build_example_session_with_mode(example_id, mode)?;
    let doc = example_session.into_document();
    let title = doc.title.clone();
    let active_sheet_id = doc.active_sheet_id.as_ref().map(|id| id.as_str().to_owned());
    let total_sheets = doc.total_sheet_count();
    ctx.session.doc = doc;
    ctx.session.clear_authorized_external_link_paths();
    ctx.session.set_file_path(None, false);
    Ok(CommandOutcome::mutated(
        "project.openExample",
        format!("opened example project `{}` ({})", example_id.slug(), mode.as_wire()),
        json!({
            "example_id": example_id.slug(),
            "mode": mode.as_wire(),
            "title": title,
            "active_sheet_id": active_sheet_id,
            "total_sheets": total_sheets,
        }),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenProjectParams {
    /// Filesystem path to `.curvebook` archive or `.curvebook.d/` directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Base64-encoded `.curvebook` zip archive bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_base64: Option<String>,
    /// Treat `path` as an unpacked `.curvebook.d/` project directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpacked: Option<bool>,
}

pub(crate) fn exec_project_open(ctx: &mut Ctx<'_>, parsed: OpenProjectParams) -> Result<CommandOutcome, EngineError> {
    if parsed.path.is_some() && parsed.bytes_base64.is_some() {
        return Err(bad_input("project.open accepts either `path` or `bytes_base64`, not both")
            .with_remediation("Provide only one of `path` or `bytes_base64`."));
    }
    if parsed.path.is_none() && parsed.unpacked.is_some() {
        return Err(bad_input_ptr("/unpacked", "project.open `unpacked` requires `path`")
            .with_remediation("Omit `unpacked` when opening inline `bytes_base64`, or provide a directory path in `path`."));
    }
    let explicit_unpacked = parsed.unpacked.unwrap_or(false);
    let (mut loaded, mut open_warnings, used_unpacked, opened_path, opened_fingerprint) = if let Some(ref path) = parsed.path {
        if path.trim().is_empty() {
            return Err(bad_input("project.open `path` must not be empty"));
        }
        let opened = ctx.session.path_policy.open_project_via_policy(path, explicit_unpacked)?;
        (opened.doc, opened.warnings, opened.used_unpacked, Some(opened.resolved_path), opened.fingerprint)
    } else if explicit_unpacked {
        return Err(bad_input("project.open with `unpacked: true` requires `path`")
            .with_remediation("Provide a directory path in `path` when opening an unpacked project."));
    } else if let Some(ref b64) = parsed.bytes_base64 {
        let bytes = decode_base64_capped(b64, MAX_ARCHIVE_FILE_BYTES, "/bytes_base64")?;
        let (doc, warnings) = open_project_bytes_with_warnings(&bytes)?;
        (doc, warnings, false, None, None)
    } else {
        return Err(bad_input("project.open requires `path` or `bytes_base64`").with_remediation("Pass either `path` or `bytes_base64`."));
    };
    open_warnings.extend(normalize_loaded_document(&mut loaded));

    let opened_from_path = opened_path.is_some();
    ctx.session.doc = loaded;
    ctx.session.clear_authorized_external_link_paths();
    ctx.session.set_file_path_with_fingerprint(opened_path, opened_fingerprint, opened_from_path);
    Ok(CommandOutcome::mutated(
        "project.open",
        "opened project",
        json!({
            "title": ctx.session.doc.title,
            "schema_version": ctx.session.doc.schema_version,
            "sheet_count": ctx.session.doc.total_sheet_count(),
            "checkpoint_count": ctx.session.doc.checkpoints.len(),
            "unpacked": used_unpacked,
        }),
    )
    .with_warnings(open_warnings))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MergeProjectParams {
    /// Filesystem path to `.curvebook` archive, `.curvebook.d/` directory, or `.cbtemplate` template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Base64-encoded `.curvebook` or `.cbtemplate` archive bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_base64: Option<String>,
    /// Treat `path` as an unpacked `.curvebook.d/` project directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpacked: Option<bool>,
    /// Optional caller-supplied UTC timestamp (`unix:<seconds>` or ISO-8601 UTC) recorded in merged sheet origins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_at: Option<String>,
    /// Optional filename-only source label override (no path separators) when merging inline `bytes_base64`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_label: Option<String>,
}

fn load_merge_archive_bytes(bytes: &[u8]) -> Result<(ProjectDocument, &'static str, &'static str, Vec<String>), EngineError> {
    let (kind, raw_doc, warnings) = open_archive_bytes_with_warnings(bytes)?;
    match kind {
        ArchiveKind::Project => Ok((raw_doc, "curvebook", "inline.curvebook", warnings)),
        ArchiveKind::Template => {
            let templated = strip_project_data_for_template(&raw_doc)?;
            Ok((templated, "cbtemplate", "inline.cbtemplate", warnings))
        }
    }
}

pub(crate) fn exec_project_merge(ctx: &mut Ctx<'_>, parsed: MergeProjectParams) -> Result<CommandOutcome, EngineError> {
    if parsed.path.is_some() && parsed.bytes_base64.is_some() {
        return Err(bad_input("project.merge accepts either `path` or `bytes_base64`, not both")
            .with_remediation("Provide only one of `path` or `bytes_base64`."));
    }
    if parsed.path.is_none() && parsed.unpacked.is_some() {
        return Err(bad_input_ptr("/unpacked", "project.merge `unpacked` requires `path`")
            .with_remediation("Omit `unpacked` when merging inline `bytes_base64`, or provide a directory path in `path`."));
    }
    let explicit_unpacked = parsed.unpacked.unwrap_or(false);
    let merged_at = resolve_optional_merged_at(parsed.merged_at.as_deref())?;

    let (mut loaded, source_format, fallback_label, used_unpacked, mut load_warnings) = if let Some(ref path) = parsed.path {
        if path.trim().is_empty() {
            return Err(bad_input_ptr("/path", "project.merge `path` must not be empty"));
        }
        ctx.session.path_policy.open_merge_via_policy(path, explicit_unpacked)?
    } else if explicit_unpacked {
        return Err(bad_input("project.merge with `unpacked: true` requires `path`")
            .with_remediation("Provide a directory path in `path` when merging an unpacked project."));
    } else if let Some(ref b64) = parsed.bytes_base64 {
        let bytes = decode_base64_capped(b64, MAX_ARCHIVE_FILE_BYTES, "/bytes_base64")?;
        let (doc, fmt, fallback, warnings) = load_merge_archive_bytes(&bytes)?;
        (doc, fmt, fallback, false, warnings)
    } else {
        return Err(bad_input("project.merge requires `path` or `bytes_base64`").with_remediation("Pass either `path` or `bytes_base64`."));
    };
    load_warnings.extend(normalize_loaded_document(&mut loaded));

    let source_label = match parsed.source_label.as_deref() {
        Some(raw) => raw.trim().to_owned(),
        None => extract_source_label(parsed.path.as_deref(), fallback_label),
    };
    let origin = SheetOrigin::new(source_label, source_format, merged_at)?;
    stamp_document_origin(&mut loaded, &origin);

    let prev_active = ctx.session.doc.active_sheet_id.clone();
    let prev_anchor = ctx.session.doc.family_anchor_sheet_id.clone();
    let before_data = ctx.session.doc.data_sheets.len();
    let before_info = ctx.session.doc.info_sheets.len();
    let before_results = ctx.session.doc.result_sheets.len();
    let before_graphs = ctx.session.doc.graph_sheets.len();
    let before_layouts = ctx.session.doc.layout_sheets.len();
    let added_sheets = loaded.total_sheet_count();

    let (_, merge_warnings) = merge_imported_document_with_remap_and_warnings(&mut ctx.session.doc, loaded)?;
    sync_info_linked_data_sheets(&mut ctx.session.doc, &HashSet::new());

    if prev_active.is_some() {
        ctx.session.doc.active_sheet_id = prev_active;
    }
    if prev_anchor.is_some() {
        ctx.session.doc.family_anchor_sheet_id = prev_anchor;
    }

    let merged_sheet_ids: Vec<String> = ctx
        .session
        .doc
        .data_sheets
        .iter()
        .skip(before_data)
        .map(|s| s.id.as_str().to_owned())
        .chain(ctx.session.doc.info_sheets.iter().skip(before_info).map(|s| s.id.as_str().to_owned()))
        .chain(ctx.session.doc.result_sheets.iter().skip(before_results).map(|s| s.id.as_str().to_owned()))
        .chain(ctx.session.doc.graph_sheets.iter().skip(before_graphs).map(|s| s.id.as_str().to_owned()))
        .chain(ctx.session.doc.layout_sheets.iter().skip(before_layouts).map(|s| s.id.as_str().to_owned()))
        .collect();

    let mut outcome = CommandOutcome::mutated(
        "project.merge",
        format!("merged {added_sheets} sheet(s) from `{}`", origin.source_label),
        json!({
            "title": ctx.session.doc.title,
            "source_label": origin.source_label,
            "source_format": origin.source_format,
            "merged_at": origin.merged_at,
            "added_sheets": added_sheets,
            "merged_sheet_ids": merged_sheet_ids,
            "sheet_count": ctx.session.doc.total_sheet_count(),
            "unpacked": used_unpacked,
        }),
    );
    let mut warnings = load_warnings;
    warnings.extend(merge_warnings);
    outcome.warnings = warnings;
    Ok(outcome)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveProjectParams {
    /// Destination `.curvebook` archive path or `.curvebook.d/` directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Include base64-encoded `.curvebook` bytes in response (defaults to true when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
    /// Save as an unpacked `.curvebook.d/` project directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpacked: Option<bool>,
    /// Explicitly overwrite the target even if it was modified externally since it was opened or last saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overwrite: Option<bool>,
}

pub(crate) fn exec_project_save(ctx: &mut Ctx<'_>, parsed: SaveProjectParams) -> Result<CommandOutcome, EngineError> {
    if parsed.path.is_none() {
        if parsed.unpacked.is_some() {
            return Err(bad_input_ptr("/unpacked", "project.save `unpacked` requires `path`")
                .with_remediation("Provide a target directory `path` when setting `unpacked`, or omit `unpacked` for inline save."));
        }
        if parsed.overwrite.is_some() {
            return Err(bad_input_ptr("/overwrite", "project.save `overwrite` requires `path`")
                .with_remediation("Provide a target `path` when setting `overwrite`, or omit `overwrite` for inline save."));
        }
    }
    let explicit_unpacked = parsed.unpacked.unwrap_or(false);
    if let Some(ref path) = parsed.path
        && path.trim().is_empty()
    {
        return Err(bad_input("project.save `path` must not be empty"));
    }
    let return_bytes = parsed.return_bytes.unwrap_or(parsed.path.is_none());
    let allow_overwrite = parsed.overwrite.unwrap_or(false);

    let prev_relative_paths: Option<Vec<(usize, usize, Option<String>)>> = if let Some(ref path) = parsed.path
        && let Ok(resolved_save_path) = ctx.session.path_policy.resolve_write_path(path, "project file")
    {
        let abs_save_path = if resolved_save_path.is_absolute() { Some(resolved_save_path) } else { std::path::absolute(&resolved_save_path).ok() };
        if let Some(project_dir) = abs_save_path.as_deref().and_then(std::path::Path::parent) {
            let snapshot: Vec<(usize, usize, Option<String>)> = ctx
                .session
                .doc
                .data_sheets
                .iter()
                .enumerate()
                .flat_map(|(di, ds)| {
                    ds.linked_regions.iter().enumerate().filter_map(move |(ri, reg)| {
                        reg.spec
                            .source
                            .external_relative_path()
                            .map(|p| (di, ri, Some(p.to_owned())))
                            .or_else(|| reg.spec.source.is_external().then_some((di, ri, None)))
                    })
                })
                .collect();
            let prev_project_dir = ctx
                .session
                .file_path()
                .and_then(std::path::Path::parent)
                .and_then(|p| if p.is_absolute() { Some(p.to_path_buf()) } else { std::path::absolute(p).ok() });
            crate::cmd::table::import::provenance::refresh_external_link_relative_paths(
                &mut ctx.session.doc,
                prev_project_dir.as_deref(),
                project_dir,
            );
            Some(snapshot)
        } else {
            None
        }
    } else {
        None
    };

    struct ProjectSaveOutput {
        used_unpacked: bool,
        archive_bytes: Vec<u8>,
        bytes_len: usize,
        saved_path: Option<std::path::PathBuf>,
        saved_fingerprint: Option<curvebook_platform::FileFingerprint>,
        durability_warnings: Vec<String>,
    }

    let save_result: Result<ProjectSaveOutput, EngineError> = (|| {
        let pre_serialized = if return_bytes || parsed.path.is_none() {
            let bytes = save_project_bytes(&ctx.session.doc)?;
            check_mcp_inline_return_budget(ctx.caller, return_bytes, "project.save", bytes.len())?;
            Some(bytes)
        } else {
            None
        };

        if let Some(ref path) = parsed.path {
            let guard = ctx.session.write_guard_context(allow_overwrite);
            let saved = ctx.session.path_policy.save_project_via_policy(&ctx.session.doc, path, explicit_unpacked, pre_serialized, &guard)?;
            Ok(ProjectSaveOutput {
                used_unpacked: saved.used_unpacked,
                archive_bytes: saved.archive_bytes,
                bytes_len: saved.bytes_len,
                saved_path: Some(saved.saved_path),
                saved_fingerprint: saved.saved_fingerprint,
                durability_warnings: saved.durability_warnings,
            })
        } else {
            let bytes = match pre_serialized {
                Some(bytes) => bytes,
                None => save_project_bytes(&ctx.session.doc)?,
            };
            let bytes_len = bytes.len();
            Ok(ProjectSaveOutput {
                used_unpacked: false,
                archive_bytes: bytes,
                bytes_len,
                saved_path: None,
                saved_fingerprint: None,
                durability_warnings: Vec::new(),
            })
        }
    })();

    let ProjectSaveOutput { used_unpacked, archive_bytes, bytes_len, saved_path, saved_fingerprint, durability_warnings } = match save_result {
        Ok(res) => res,
        Err(err) => {
            if let Some(snapshot) = prev_relative_paths {
                for (di, ri, prev_rel) in snapshot {
                    if let Some(ds) = ctx.session.doc.data_sheets.get_mut(di)
                        && let Some(reg) = ds.linked_regions.get_mut(ri)
                        && let Some(slot) = reg.spec.source.external_relative_path_mut()
                    {
                        *slot = prev_rel;
                    }
                }
            }
            return Err(err);
        }
    };

    let reported_path = saved_path.as_ref().map(|p| p.to_string_lossy().into_owned()).or(parsed.path);
    if let Some(resolved_path) = saved_path {
        ctx.session.mark_saved_clean_with_fingerprint(resolved_path, saved_fingerprint);
    }

    let encoded = if return_bytes { Some(encode_base64(&archive_bytes)) } else { None };
    Ok(CommandOutcome::read_only(
        "project.save",
        "saved project",
        json!({
            "title": ctx.session.doc.title,
            "path": reported_path,
            "unpacked": used_unpacked,
            "bytes_len": bytes_len,
            "bytes_base64": encoded,
        }),
    )
    .with_warnings(durability_warnings))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveTemplateParams {
    /// Destination `.cbtemplate` file path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Include base64-encoded template bytes in response (defaults to true when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
}

pub(crate) fn exec_project_save_template(ctx: &mut Ctx<'_>, parsed: SaveTemplateParams) -> Result<CommandOutcome, EngineError> {
    let return_bytes = parsed.return_bytes.unwrap_or(parsed.path.is_none());
    let bytes = save_template_bytes(&ctx.session.doc)?;
    check_mcp_inline_return_budget(ctx.caller, return_bytes, "project.saveTemplate", bytes.len())?;
    if let Some(ref path) = parsed.path {
        let _ = ctx.session.write_guarded_template(path, &bytes)?;
    }
    let encoded = if return_bytes { Some(encode_base64(&bytes)) } else { None };
    Ok(CommandOutcome::read_only(
        "project.saveTemplate",
        "saved project template",
        json!({
            "title": ctx.session.doc.title,
            "path": parsed.path,
            "bytes_len": bytes.len(),
            "bytes_base64": encoded,
        }),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstantiateTemplateParams {
    /// Path to `.cbtemplate` archive file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Base64-encoded `.cbtemplate` archive bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_base64: Option<String>,
    /// Optional title override for the instantiated project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

pub(crate) fn exec_project_instantiate_template(ctx: &mut Ctx<'_>, parsed: InstantiateTemplateParams) -> Result<CommandOutcome, EngineError> {
    if parsed.path.is_some() && parsed.bytes_base64.is_some() {
        return Err(bad_input("project.instantiateTemplate accepts either `path` or `bytes_base64`, not both")
            .with_remediation("Provide only one of `path` or `bytes_base64`."));
    }
    let bytes = if let Some(ref path) = parsed.path {
        ctx.session.path_policy.read_binary_file(path, "template file", MAX_ARCHIVE_FILE_BYTES)?
    } else if let Some(ref b64) = parsed.bytes_base64 {
        decode_base64_capped(b64, MAX_ARCHIVE_FILE_BYTES, "/bytes_base64")?
    } else {
        return Err(bad_input("project.instantiateTemplate requires `path` or `bytes_base64`")
            .with_remediation("Pass either `path` or `bytes_base64` pointing to a template archive."));
    };

    let (mut instantiated, mut warnings) = instantiate_template_bytes_with_warnings(&bytes, parsed.title.as_deref())?;
    warnings.extend(normalize_loaded_document(&mut instantiated));
    ctx.session.doc = instantiated;
    ctx.session.clear_authorized_external_link_paths();
    ctx.session.set_file_path(None, false);
    Ok(CommandOutcome::mutated(
        "project.instantiateTemplate",
        "instantiated project from template",
        json!({
            "title": ctx.session.doc.title,
            "schema_version": ctx.session.doc.schema_version,
            "sheet_count": ctx.session.doc.total_sheet_count(),
            "data_sheets": ctx.session.doc.data_sheets.len(),
            "result_sheets": ctx.session.doc.result_sheets.len(),
            "graph_sheets": ctx.session.doc.graph_sheets.len(),
        }),
    )
    .with_warnings(warnings))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectProjectParams {
    /// Optional sheet ID to focus dependency and section inspection on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
}

pub(crate) fn exec_project_inspect(ctx: &mut Ctx<'_>, parsed: InspectProjectParams) -> Result<CommandOutcome, EngineError> {
    let focus_id = parsed.sheet_id.as_deref().map(parse_sheet_id).transpose()?;
    let payload =
        crate::services::inspect_project_json_lightweight(&ctx.session.doc, ctx.session.is_dirty(), ctx.session.file_path(), focus_id.as_ref())?;
    Ok(CommandOutcome::read_only("project.inspect", "inspected project", payload))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AuditProjectParams {}

pub(crate) fn exec_project_audit(ctx: &mut Ctx<'_>, _parsed: AuditProjectParams) -> Result<CommandOutcome, EngineError> {
    let report = crate::preflight_audit::audit_project(&ctx.session.doc);
    let payload = serde_json::to_value(&report)
        .map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("failed to serialize project audit report: {err}")))?;
    Ok(CommandOutcome::read_only("project.audit", "audited project", payload))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecalculateParams {
    /// Optional single result sheet ID to explicitly recalculate (leaving other sheets and their `producer_revision` untouched).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Refresh authorized external delimited-file links before recalculating downstream analyses (default true; unapproved persisted external links remain inert with a warning).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_external_links: Option<bool>,
    /// Optional exact external delimited-file paths explicitly approved for refresh in the current session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorized_external_paths: Option<Vec<String>>,
}

pub(crate) fn exec_project_recalculate(ctx: &mut Ctx<'_>, parsed: RecalculateParams) -> Result<CommandOutcome, EngineError> {
    if let Some(ref raw_id) = parsed.sheet_id {
        let target_id = crate::cmd::helpers::parse_sheet_id(raw_id)?;
        let Some(rs) = ctx.session.doc.result_sheet(&target_id) else {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{target_id}` not found")));
        };
        if rs.is_imported() {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("result sheet `{target_id}` is an imported snapshot and cannot be recalculated"),
            ));
        }
        if rs.frozen {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("result sheet `{target_id}` is frozen; unfreeze it before recalculating"),
            ));
        }
        let mut working = ctx.session.doc.clone();
        let updated = crate::dag::recompute_result_sheet_by_id(&mut working, &target_id, Some(ctx.cancelled))?;
        let (downstream, _) =
            crate::dag::recalculate_dirty_with_links_report(&mut working, std::slice::from_ref(&target_id), None, Some(ctx.cancelled), true)?;
        ctx.session.doc = working;
        ctx.session.recalc_fingerprints.remove(&target_id);
        let failed = matches!(ctx.session.doc.result_sheet(&target_id).map(|r| &r.status), Some(curvebook_doc::ResultStatus::Failed { .. }));
        let recalculated_sheets = usize::from(updated).saturating_add(downstream.updated_result_sheets.len());
        let producer_revision = ctx.session.doc.result_sheet(&target_id).and_then(|r| r.producer_revision.clone());
        return Ok(CommandOutcome::mutated(
            "project.recalculate",
            if failed { format!("recalculation failed for `{target_id}`") } else { format!("recalculated `{target_id}`") },
            json!({
                "sheet_id": target_id.as_str(),
                "recalculated_sheets": recalculated_sheets,
                "failed_count": usize::from(failed).saturating_add(downstream.failed_result_sheets.len()),
                "producer_revision": producer_revision,
            }),
        ));
    }
    if let Some(ref paths) = parsed.authorized_external_paths {
        for raw_path in paths {
            let _ = ctx.session.authorize_external_link_path(Path::new(raw_path))?;
        }
    }
    let include_external = parsed.include_external_links.unwrap_or(true);
    let recalc_policy = ctx.session.path_policy.clone();
    let authorized_paths = ctx.session.authorized_external_link_paths.clone();
    let project_dir = ctx.session.file_path().and_then(|p| p.parent()).map(Path::to_path_buf);
    let session = &mut *ctx.session;
    let (summary, link_warnings, link_deltas) = recalculate_with_links_under_policy_and_warnings(
        &mut session.doc,
        include_external,
        &recalc_policy,
        &authorized_paths,
        project_dir.as_deref(),
        Some(ctx.cancelled),
        &mut session.recalc_fingerprints,
    )?;
    let message = match summary.failure_note() {
        Some(note) => format!("recalculated project{note}"),
        None => String::from("recalculated project"),
    };
    Ok(CommandOutcome::mutated(
        "project.recalculate",
        message,
        json!({
            "recalculated_sheets": summary.recalculated_sheets,
            "refreshed_links": summary.refreshed_links,
            "link_deltas": link_deltas,
            "failed_count": summary.failed_result_sheets.len(),
            "failed_result_sheets": summary.failed_json(),
        }),
    )
    .with_warnings(link_warnings))
}

#[cfg(test)]
mod f22_merge_axis_links_tests {
    use curvebook_doc::{AxisLinkGroup, AxisSlot, SheetId};
    use curvebook_format::save_project_bytes;
    use serde_json::json;

    use crate::Session;
    use crate::cmd::helpers::encode_base64;

    #[test]
    fn f22_project_merge_preserves_and_remaps_imported_axis_link_groups() {
        let build = || {
            let mut s = Session::new();
            s.execute("sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "cols": 1, "rows": 2, "auto_graph": false })).unwrap();
            s.execute("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "xy" })).unwrap();
            s.execute("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d1", "kind": "xy" })).unwrap();
            let mut doc = s.document().clone();
            doc.axis_link_groups.push(AxisLinkGroup {
                id: String::from("ax-1"),
                name: String::from("Shared Y"),
                axis_slot: AxisSlot::Y,
                members: vec![SheetId::new("g1"), SheetId::new("g2")],
                manual_limits: Some((0.0, 100.0)),
            });
            Session::from_document(doc)
        };
        let mut host = build();
        let imp = build();
        let b64 = encode_base64(&save_project_bytes(imp.document()).unwrap());
        host.execute("project.merge", json!({ "bytes_base64": b64 })).unwrap();
        let groups = &host.document().axis_link_groups;
        assert_eq!(groups.len(), 2, "project.merge must preserve imported axis_link_groups");
        assert_ne!(groups[0].id, groups[1].id, "colliding axis_link_group IDs must be renumbered");
        assert_eq!(groups[1].members, vec![SheetId::new("g1-2"), SheetId::new("g2-2")]);
        assert_eq!(groups[1].manual_limits, Some((0.0, 100.0)));
    }
}
