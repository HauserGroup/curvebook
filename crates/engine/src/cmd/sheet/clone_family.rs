//! Sheet duplication and family/pipeline cloning commands (`sheet.duplicate`, `sheet.duplicateFamily`, `sheet.clonePipeline`).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use curvebook_doc::{
    CloneDataSheetOptions, DataSheet, ErrorCode, GraphAnnotation, GraphSheet, LayoutItem, LayoutSheet, LegacyLinkRef, ProjectDocument, ResultSheet,
    ResultStatus, SheetId, SheetSection, SubcolumnMode, extract_template_hooks, validate_project_cells, validate_sheet_cells, validate_title,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::create_delete::{next_unique_id_with_reserved, next_unique_sheet_id_hyphen, projected_cloned_sheet_cells};
use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input, bad_input_ptr, link_data_sheet_to_info, parse_sheet_id, parse_subcolumn_mode, sheet_id_exists};
use crate::cmd::project::{
    collect_all_sheet_ids, collect_slice_referenced_sheet_ids, plan_external_donor_isolation_remap, recalculate_dirty_with_links_and_warnings,
};
use crate::{CommandOutcome, EngineError};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DuplicateSheetParams {
    /// Source sheet ID to duplicate.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional explicit ID for the duplicated sheet.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_sheet_id: Option<String>,
    /// Optional title override for the duplicate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Preserve or set frozen flag on duplicated DataSheet (defaults to false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<bool>,
}

pub(super) fn allocate_new_sheet_id(doc: &ProjectDocument, explicit: Option<&str>, fallback_prefix: &str) -> Result<SheetId, EngineError> {
    match explicit {
        Some(raw) => {
            let sid = parse_sheet_id(raw)?;
            if sheet_id_exists(doc, &sid) {
                return Err(EngineError::with_code(ErrorCode::AlreadyExists, format!("sheet `{}` already exists", sid.as_str())));
            }
            Ok(sid)
        }
        None => next_unique_sheet_id_hyphen(doc, fallback_prefix),
    }
}

pub(crate) fn exec_sheet_duplicate(ctx: &mut Ctx<'_>, parsed: DuplicateSheetParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&parsed.sheet_id)?;
    let section = ctx
        .session
        .doc
        .sheet_section(&id)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("sheet `{}` not found", id.as_str())))?;

    let new_id = allocate_new_sheet_id(&ctx.session.doc, parsed.new_sheet_id.as_deref(), &format!("{}-copy", id.as_str()))?;
    if section != SheetSection::Data && parsed.frozen.is_some() {
        return Err(bad_input_ptr("/frozen", format!("`frozen` applies only when duplicating a DataSheet, not a {section:?} sheet")));
    }
    if let Some(ref title) = parsed.title {
        validate_title(title)?;
    }

    let mut recalc_result = None;
    match section {
        SheetSection::Data => {
            let existing_cells = ctx.session.doc.total_allocated_cells()?;
            let src = ctx
                .session
                .doc
                .data_sheet(&id)
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", id.as_str())))?;
            let needed = src.archetype.allocated_cell_slots();
            validate_sheet_cells(needed)?;
            validate_project_cells(existing_cells, needed)?;
            let mut copy = src.clone();
            copy.id = new_id.clone();
            let title = parsed.title.unwrap_or_else(|| crate::cmd::helpers::clip_safe_title(&format!("{} (Copy)", copy.title)));
            validate_title(&title)?;
            copy.title = title;
            copy.frozen = parsed.frozen.unwrap_or(false);
            let linked_info = copy.info_sheet_id.clone();
            ctx.session.doc.add_data_sheet(copy)?;
            if let Some(ref iid) = linked_info {
                link_data_sheet_to_info(&mut ctx.session.doc, iid, &new_id);
            }
            let copied_legacy: Vec<LegacyLinkRef> = ctx
                .session
                .doc
                .legacy_unverified_links
                .iter()
                .filter(|l| l.sheet_id == id)
                .map(|l| LegacyLinkRef { sheet_id: new_id.clone(), region_id: l.region_id.clone() })
                .collect();
            for legacy in copied_legacy {
                if !ctx.session.doc.legacy_unverified_links.iter().any(|l| l.sheet_id == legacy.sheet_id && l.region_id == legacy.region_id) {
                    ctx.session.doc.legacy_unverified_links.push(legacy);
                }
            }
            let session = &mut *ctx.session;
            recalc_result = Some(recalculate_dirty_with_links_and_warnings(
                &mut session.doc,
                std::slice::from_ref(&new_id),
                None,
                Some(ctx.cancelled),
                &mut session.recalc_fingerprints,
            )?);
        }
        SheetSection::Info => {
            let mut copy = ctx
                .session
                .doc
                .info_sheet(&id)
                .cloned()
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("info sheet `{}` not found", id.as_str())))?;
            copy.id = new_id.clone();
            copy.linked_data_sheets.clear();
            let title = parsed.title.unwrap_or_else(|| crate::cmd::helpers::clip_safe_title(&format!("{} (Copy)", copy.title)));
            validate_title(&title)?;
            copy.title = title;
            ctx.session.doc.add_info_sheet(copy)?;
        }
        SheetSection::Analyses => {
            let mut copy = ctx
                .session
                .doc
                .result_sheet(&id)
                .cloned()
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{}` not found", id.as_str())))?;
            copy.id = new_id.clone();
            copy.analysis.id = new_id.clone();
            let title = parsed.title.unwrap_or_else(|| crate::cmd::helpers::clip_safe_title(&format!("{} (Copy)", copy.analysis.effective_title())));
            validate_title(&title)?;
            copy.analysis.custom_title = Some(title);
            if let Some(ref mut ad) = copy.analyzable_data {
                ad.id = new_id.clone();
            }
            ctx.session.doc.add_result_sheet(copy)?;
        }
        SheetSection::Graphs => {
            let mut copy = ctx
                .session
                .doc
                .graph_sheet(&id)
                .cloned()
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("graph sheet `{}` not found", id.as_str())))?;
            copy.id = new_id.clone();
            let title = parsed.title.unwrap_or_else(|| crate::cmd::helpers::clip_safe_title(&format!("{} (Copy)", copy.title)));
            validate_title(&title)?;
            copy.title = title;
            ctx.session.doc.add_graph_sheet(copy)?;
        }
        SheetSection::Layouts => {
            let mut copy = ctx
                .session
                .doc
                .layout_sheet(&id)
                .cloned()
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("layout sheet `{}` not found", id.as_str())))?;
            copy.id = new_id.clone();
            let title = parsed.title.unwrap_or_else(|| crate::cmd::helpers::clip_safe_title(&format!("{} (Copy)", copy.title)));
            validate_title(&title)?;
            copy.title = title;
            ctx.session.doc.add_layout_sheet(copy)?;
        }
    }

    ctx.session.doc.select_in_navigator(&new_id)?;
    let mut outcome = CommandOutcome::mutated(
        "sheet.duplicate",
        "duplicated sheet",
        json!({
            "source_sheet_id": id.as_str(),
            "sheet_id": new_id.as_str(),
            "section": format!("{section:?}"),
        }),
    );
    if let Some((recalc, link_warnings)) = recalc_result {
        recalc.attach_to_outcome(&mut outcome, link_warnings);
    }
    Ok(outcome)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DuplicateFamilyParams {
    /// Root sheet ID whose family should be duplicated.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// ID prefix for duplicated sheets.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Clear Y data and reset results when true (defaults to false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_data: Option<bool>,
    /// Optional explicit ID for duplicated DataSheet.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_sheet_id: Option<String>,
    /// Optional title override for duplicated DataSheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClonePipelineParams {
    /// Source root DataSheet (or family member) ID to clone.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional external `.curvebook`, `.cbtemplate`, or `.curvebook.d/` donor file path (read-only).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub donor_path: Option<String>,
    /// Optional explicit ID for the cloned DataSheet.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_sheet_id: Option<String>,
    /// Optional ID prefix for cloned sheets.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Optional title for cloned DataSheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Convenience flag overriding keep_x_values / clear_y_values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_data: Option<bool>,
    /// Preserve X values when cloning (defaults to true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_x_values: Option<bool>,
    /// Clear Y values when cloning pipeline (defaults to true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_y_values: Option<bool>,
    /// Clear dataset column titles (defaults to false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_column_titles: Option<bool>,
    /// Clear row titles (defaults to false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_row_titles: Option<bool>,
    /// Optional new replicate subcolumn count.
    #[schemars(range(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub override_replicates: Option<usize>,
    /// Optional compatible subcolumn mode override (`single`, `raw_replicates`, `mean_sd`, `mean_sem`, `mean_sd_n`, `mean_sem_n`, `mean_cv_n`, `mean_low_high`, `upper_lower_limits`, `median_iqr`, or serde-tagged `SubcolumnMode`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub override_subcolumn_mode: Option<Value>,
    /// Clone downstream ResultSheets (defaults to true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_analyses: Option<bool>,
    /// Clone downstream GraphSheets (defaults to true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_graphs: Option<bool>,
    /// Clone downstream LayoutSheets (defaults to true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_layouts: Option<bool>,
    /// Skip immediate recalculation and leave cloned ResultSheets stale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_results: Option<bool>,
}

struct FamilyCloneOptions<'a> {
    command_id: &'a str,
    raw_sheet_id: &'a str,
    new_sheet_id: Option<&'a str>,
    prefix: Option<&'a str>,
    title: Option<&'a str>,
    suffix_label: &'a str,
    keep_x_values: bool,
    clear_y_values: bool,
    clear_column_titles: bool,
    clear_row_titles: bool,
    override_replicates: Option<usize>,
    override_subcolumn_mode: Option<SubcolumnMode>,
    donor_path: Option<&'a str>,
    clone_analyses: bool,
    clone_graphs: bool,
    clone_layouts: bool,
    clear_results: bool,
}

#[derive(Clone, Copy)]
pub(super) enum TitleNaming<'a> {
    Suffix(&'a str),
    Prefix(&'a str),
}

impl TitleNaming<'_> {
    pub(super) fn format_title(self, orig: &str) -> Result<String, EngineError> {
        let raw = match self {
            Self::Suffix(suffix) => format!("{orig} ({suffix})"),
            Self::Prefix(prefix) => format!("{prefix}{orig}"),
        };
        let clipped = crate::cmd::helpers::clip_safe_title(&raw);
        validate_title(&clipped)?;
        Ok(clipped)
    }
}

pub(super) fn resolve_family_root_data_id(doc: &ProjectDocument, raw_id: &SheetId) -> Result<SheetId, EngineError> {
    let mut active = BTreeSet::new();
    let mut visited = BTreeSet::new();
    resolve_family_root_data_id_with_visited(doc, raw_id, &mut active, &mut visited)
}

fn resolve_family_root_data_id_with_visited(
    doc: &ProjectDocument,
    raw_id: &SheetId,
    active: &mut BTreeSet<SheetId>,
    visited: &mut BTreeSet<SheetId>,
) -> Result<SheetId, EngineError> {
    if !active.insert(raw_id.clone()) {
        return Err(EngineError::with_code(ErrorCode::CycleDetected, format!("circular sheet reference detected at `{}`", raw_id.as_str())));
    }
    if !visited.insert(raw_id.clone()) {
        active.remove(raw_id);
        return Err(bad_input(format!("sheet `{}` cannot trace back to a data sheet", raw_id.as_str())));
    }

    let outcome = resolve_family_root_data_id_inner(doc, raw_id, active, visited);
    active.remove(raw_id);
    outcome
}

fn resolve_family_root_data_id_inner(
    doc: &ProjectDocument,
    raw_id: &SheetId,
    active: &mut BTreeSet<SheetId>,
    visited: &mut BTreeSet<SheetId>,
) -> Result<SheetId, EngineError> {
    let section =
        doc.sheet_section(raw_id).ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("sheet `{}` not found", raw_id.as_str())))?;

    match section {
        SheetSection::Data => Ok(raw_id.clone()),
        SheetSection::Info => doc
            .data_sheets
            .iter()
            .find(|ds| ds.info_sheet_id.as_ref() == Some(raw_id))
            .map(|ds| ds.id.clone())
            .ok_or_else(|| bad_input(format!("info sheet `{}` has no owning data sheet", raw_id.as_str()))),
        SheetSection::Analyses => {
            let Some(rs) = doc.result_sheet(raw_id) else {
                return Err(EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{}` not found", raw_id.as_str())));
            };
            let Some(up) = rs.analysis.source_sheet_id.as_ref() else {
                return Err(bad_input(format!("result sheet `{}` is unlinked and cannot trace back to a data sheet", raw_id.as_str())));
            };
            if doc.data_sheet(up).is_some() {
                return Ok(up.clone());
            }
            if doc.sheet_section(up).is_none() {
                return Err(bad_input(format!("result sheet `{}` cannot trace back to a data sheet", raw_id.as_str())));
            }
            resolve_family_root_data_id_with_visited(doc, up, active, visited)
        }
        SheetSection::Graphs => {
            let gs = doc
                .graph_sheet(raw_id)
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("graph sheet `{}` not found", raw_id.as_str())))?;
            let primary = &gs.spec.primary_source_sheet_id;
            if doc.data_sheet(primary).is_some() {
                return Ok(primary.clone());
            }
            resolve_family_root_data_id_with_visited(doc, primary, active, visited)
        }
        SheetSection::Layouts => {
            let ls = doc
                .layout_sheet(raw_id)
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("layout sheet `{}` not found", raw_id.as_str())))?;
            let mut cycle_err: Option<EngineError> = None;
            for item in &ls.spec.items {
                let target_id = match item {
                    LayoutItem::LiveTable { source_sheet_id, .. } => {
                        if doc.data_sheet(source_sheet_id).is_some() {
                            return Ok(source_sheet_id.clone());
                        }
                        source_sheet_id
                    }
                    LayoutItem::LiveGraph { graph_sheet_id, .. } => graph_sheet_id,
                    LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => continue,
                };
                match resolve_family_root_data_id_with_visited(doc, target_id, active, visited) {
                    Ok(found) => return Ok(found),
                    Err(err) if err.code == ErrorCode::CycleDetected => {
                        if cycle_err.is_none() {
                            cycle_err = Some(err);
                        }
                    }
                    Err(_) => {}
                }
            }
            Err(cycle_err.unwrap_or_else(|| bad_input(format!("layout `{}` has no data sheet family", raw_id.as_str()))))
        }
    }
}

fn clone_family_into_doc(
    doc: &mut ProjectDocument,
    external_source: Option<(&ProjectDocument, Vec<String>)>,
    req: &FamilyCloneOptions<'_>,
    cancelled: &std::sync::atomic::AtomicBool,
    recalc_fingerprints: &mut crate::dag::RecalcFingerprintCache,
) -> Result<CommandOutcome, EngineError> {
    let raw_id = parse_sheet_id(req.raw_sheet_id)?;
    let (ext_doc_opt, external_warnings) = match external_source {
        Some((ext, warnings)) => (Some(ext), warnings),
        None => (None, Vec::new()),
    };
    let source_doc_ref: &ProjectDocument = ext_doc_opt.unwrap_or(doc);
    let root_data_id = resolve_family_root_data_id(source_doc_ref, &raw_id)?;
    let existing_cells = doc.total_allocated_cells()?;
    let projected_subcols = req.override_subcolumn_mode.map(SubcolumnMode::subcolumn_count).or(req.override_replicates);
    let src_ds = {
        let src_ref = source_doc_ref
            .data_sheet(&root_data_id)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", root_data_id.as_str())))?;
        let projected_cells = projected_cloned_sheet_cells(&src_ref.archetype, projected_subcols)?;
        validate_project_cells(existing_cells, projected_cells)?;
        src_ref.clone()
    };

    let mut reserved: HashSet<String> = HashSet::new();
    let id_prefix = req.prefix.unwrap_or(root_data_id.as_str());
    let new_data_id = match req.new_sheet_id {
        Some(raw_new) => {
            let sid = parse_sheet_id(raw_new)?;
            if sheet_id_exists(doc, &sid) {
                return Err(EngineError::with_code(ErrorCode::AlreadyExists, format!("sheet `{}` already exists", sid.as_str())));
            }
            sid
        }
        None => next_unique_id_with_reserved(doc, id_prefix, &reserved)?,
    };
    reserved.insert(new_data_id.as_str().to_owned());

    let new_title =
        req.title.map_or_else(|| crate::cmd::helpers::clip_safe_title(&format!("{} ({})", src_ds.title, req.suffix_label)), str::to_owned);
    let clone_opts = CloneDataSheetOptions {
        title: new_title.clone(),
        keep_x_values: req.keep_x_values,
        clear_y_values: req.clear_y_values,
        clear_column_titles: req.clear_column_titles,
        clear_row_titles: req.clear_row_titles,
        override_replicates: req.override_replicates,
        override_subcolumn_mode: req.override_subcolumn_mode,
    };
    let mut clone_warnings: Vec<String> = Vec::new();
    let source_linked_children: Vec<(SheetId, Vec<SheetId>)> = source_doc_ref
        .data_sheets
        .iter()
        .filter(|ds| ds.id != root_data_id)
        .filter_map(|ds| {
            let sources: Vec<SheetId> = ds
                .linked_regions
                .iter()
                .filter_map(|r| match &r.spec.source {
                    curvebook_doc::LinkSource::InternalSheet { sheet_id, .. } => Some(sheet_id.clone()),
                    _ => None,
                })
                .collect();
            (!sources.is_empty()).then_some((ds.id.clone(), sources))
        })
        .collect();

    let old_live_subcol_layout = crate::cmd::table::subcolumn_mode::live_table_subcol_layout(&src_ds.archetype);
    let mut cloned_ds = src_ds.clone_structure(new_data_id.clone(), &clone_opts)?;
    let new_live_subcol_layout = crate::cmd::table::subcolumn_mode::live_table_subcol_layout(&cloned_ds.archetype);
    // Preserve root DataSheet floating notes (remapped with `effective_map` once all family IDs are allocated).
    cloned_ds.floating_notes = src_ds.floating_notes.clone();
    if !src_ds.linked_regions.is_empty() {
        let detached_ids: Vec<&str> = src_ds.linked_regions.iter().map(|r| r.id.as_str()).collect();
        clone_warnings.push(format!(
            "detached {} live linked region(s) [{}] from `{}` (cloned data tables do not inherit incoming live links)",
            detached_ids.len(),
            detached_ids.join(", "),
            new_data_id.as_str()
        ));
    }

    let mut id_map: BTreeMap<SheetId, SheetId> = BTreeMap::new();
    id_map.insert(root_data_id.clone(), new_data_id.clone());

    let host_ids_before: Option<HashSet<String>> = ext_doc_opt.map(|_| collect_all_sheet_ids(doc));
    let src_info = src_ds.info_sheet_id.as_ref().and_then(|iid| ext_doc_opt.unwrap_or(doc).info_sheet(iid).cloned());

    // For external donors, pre-select family slices to copy referenced image assets (`CB-1517`)
    // and isolate any unmapped sheet references that collide with host sheets (`CB-1516`).
    let mut isolation_map: Option<BTreeMap<SheetId, SheetId>> = None;
    let mut isolation_warnings: Vec<String> = Vec::new();
    if let (Some(ext_doc), Some(host_ids)) = (ext_doc_opt, host_ids_before.as_ref()) {
        let (donor_results, donor_graphs, donor_layouts, donor_family_keys) = preview_external_donor_family_slices(
            ext_doc,
            &root_data_id,
            src_ds.info_sheet_id.as_ref(),
            req.clone_analyses,
            req.clone_graphs,
            req.clone_layouts,
        );
        copy_referenced_image_assets(doc, ext_doc, &donor_graphs, &donor_layouts)?;
        let mut referenced = collect_slice_referenced_sheet_ids(src_info.as_ref(), &donor_results, &donor_graphs, &donor_layouts);
        for note in &src_ds.floating_notes {
            for hook in extract_template_hooks(&note.body_markdown) {
                if let Some(sid) = hook.upstream_sheet_id() {
                    referenced.insert(sid.clone());
                }
            }
        }
        let mut isolation_reserved: HashSet<String> = host_ids.clone();
        isolation_reserved.extend(reserved.iter().cloned());
        let (iso_map, iso_warnings) = plan_external_donor_isolation_remap(host_ids, &donor_family_keys, &referenced, &mut isolation_reserved)?;
        reserved.extend(iso_map.values().map(|id| id.as_str().to_owned()));
        if !iso_map.is_empty() {
            isolation_map = Some(iso_map);
        }
        isolation_warnings = iso_warnings;
    }

    let new_info_id = clone_paired_info(doc, src_info.as_ref(), &mut cloned_ds, &mut reserved, id_prefix, req.prefix.is_some())?;
    if let (Some(old_info), Some(new_info)) = (&src_ds.info_sheet_id, &new_info_id) {
        id_map.insert(old_info.clone(), new_info.clone());
    }
    doc.add_data_sheet(cloned_ds)?;

    let title_naming = TitleNaming::Suffix(req.suffix_label);
    let result_ids = if req.clone_analyses {
        if let Some(ext_doc) = ext_doc_opt {
            let opts = CloneResultsOptions { id_prefix, clear_results: req.clear_results, title_naming };
            clone_downstream_results_from_slice(doc, &ext_doc.result_sheets, &mut id_map, isolation_map.as_ref(), &mut reserved, opts)?
        } else {
            clone_downstream_results(doc, &mut id_map, &mut reserved, id_prefix, req.clear_results, title_naming)?
        }
    } else {
        Vec::new()
    };
    let graph_ids = if req.clone_graphs {
        if let Some(ext_doc) = ext_doc_opt {
            clone_downstream_graphs_from_slice(
                doc,
                &ext_doc.graph_sheets,
                &mut id_map,
                isolation_map.as_ref(),
                &mut reserved,
                id_prefix,
                title_naming,
            )?
        } else {
            clone_downstream_graphs(doc, &mut id_map, &mut reserved, id_prefix, title_naming)?
        }
    } else {
        Vec::new()
    };
    let layout_ids = if req.clone_layouts {
        if let Some(ext_doc) = ext_doc_opt {
            clone_downstream_layouts_from_slice(doc, &ext_doc.layout_sheets, &id_map, isolation_map.as_ref(), &mut reserved, id_prefix, title_naming)?
        } else {
            clone_downstream_layouts(doc, &id_map, &mut reserved, id_prefix, title_naming)?
        }
    } else {
        Vec::new()
    };
    if let (Some((leading, old_w)), Some((_, new_w))) = (old_live_subcol_layout, new_live_subcol_layout)
        && old_w != new_w
        && !layout_ids.is_empty()
    {
        for lid in &layout_ids {
            if let Some(ls) = doc.layout_sheet_mut(&SheetId::new(lid.as_str())) {
                crate::cmd::table::subcolumn_mode::remap_layout_live_table_cols_for_subcolumn_resize(
                    std::slice::from_mut(ls),
                    &new_data_id,
                    leading,
                    &old_w,
                    &new_w,
                    &mut clone_warnings,
                );
            }
        }
    }
    let effective_map = merge_remap_maps(&id_map, isolation_map.as_ref());
    if let Some(cloned_data) = doc.data_sheet_mut(&new_data_id) {
        for note in &mut cloned_data.floating_notes {
            curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, effective_map.as_ref());
        }
    }
    if let Some(ref info_id) = new_info_id
        && let Some(cloned_info) = doc.info_sheet_mut(info_id)
    {
        curvebook_doc::remap_inline_hook_tokens(&mut cloned_info.notes_markdown, effective_map.as_ref());
        for note in &mut cloned_info.floating_notes {
            curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, effective_map.as_ref());
        }
    }
    let omitted_linked_children: Vec<String> = source_linked_children
        .iter()
        .filter(|(_, srcs)| srcs.iter().any(|src| id_map.contains_key(src)))
        .map(|(child_id, _)| child_id.as_str().to_owned())
        .collect();
    if !omitted_linked_children.is_empty() {
        clone_warnings.push(format!(
            "source family `{}` has live-linked / extracted child data sheet(s) ({}) that are not duplicated automatically",
            root_data_id.as_str(),
            omitted_linked_children.join(", ")
        ));
    }

    let recalc_result = if !req.clear_results {
        let dirty_seeds: Vec<SheetId> = id_map.values().cloned().collect();
        Some(recalculate_dirty_with_links_and_warnings(doc, &dirty_seeds, None, Some(cancelled), recalc_fingerprints)?)
    } else {
        None
    };
    doc.select_in_navigator(&new_data_id)?;

    let mut payload = json!({
        "source_sheet_id": root_data_id.as_str(),
        "sheet_id": new_data_id.as_str(),
        "title": new_title,
        "info_sheet_id": new_info_id.as_ref().map(SheetId::as_str),
        "result_sheet_ids": result_ids,
        "graph_sheet_ids": graph_ids,
        "layout_sheet_ids": layout_ids,
    });
    if let Some(dp) = req.donor_path
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert(String::from("donor_path"), json!(dp));
    }
    let mut outcome = CommandOutcome::mutated(req.command_id, "cloned sheet pipeline", payload);
    outcome.warnings.extend(external_warnings);
    outcome.warnings.extend(isolation_warnings);
    outcome.warnings.extend(clone_warnings);
    if let Some((recalc, link_warnings)) = recalc_result {
        recalc.attach_to_outcome(&mut outcome, link_warnings);
    }
    Ok(outcome)
}

/// Copy any [`ProjectImageAsset`] entries referenced by `graphs` or `layouts` from `donor` into
/// `doc`, enforcing project image count and byte caps (`CB-1517`).
pub(super) fn copy_referenced_image_assets(
    doc: &mut ProjectDocument,
    donor: &ProjectDocument,
    graphs: &[GraphSheet],
    layouts: &[LayoutSheet],
) -> Result<(), EngineError> {
    let mut referenced_ids: BTreeSet<&str> = BTreeSet::new();
    for gs in graphs {
        for ann in &gs.spec.annotations {
            if let GraphAnnotation::EmbeddedImage { asset_id, .. } = ann {
                referenced_ids.insert(asset_id.as_str());
            }
        }
    }
    for ls in layouts {
        for item in &ls.spec.items {
            if let LayoutItem::EmbeddedImage { asset_id, .. } = item {
                referenced_ids.insert(asset_id.as_str());
            }
        }
    }
    for asset_id in referenced_ids {
        if doc.image_asset(asset_id).is_none()
            && let Some(asset) = donor.image_asset(asset_id)
        {
            doc.upsert_image_asset(asset.clone())?;
        }
    }
    Ok(())
}

fn preview_external_donor_family_slices(
    donor: &ProjectDocument,
    root_data_id: &SheetId,
    root_info_id: Option<&SheetId>,
    clone_analyses: bool,
    clone_graphs: bool,
    clone_layouts: bool,
) -> (Vec<ResultSheet>, Vec<GraphSheet>, Vec<LayoutSheet>, HashSet<SheetId>) {
    let mut family_map: BTreeMap<SheetId, SheetId> = BTreeMap::from([(root_data_id.clone(), root_data_id.clone())]);
    if let Some(iid) = root_info_id {
        family_map.insert(iid.clone(), iid.clone());
    }
    let mut results = Vec::new();
    if clone_analyses {
        loop {
            let mut progress = false;
            for rs in &donor.result_sheets {
                if rs.is_imported() || family_map.contains_key(&rs.id) {
                    continue;
                }
                if rs.analysis.source_sheet_id.as_ref().is_some_and(|src| family_map.contains_key(src)) {
                    family_map.insert(rs.id.clone(), rs.id.clone());
                    results.push(rs.clone());
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
    }
    let mut graphs = Vec::new();
    if clone_graphs {
        for gs in &donor.graph_sheets {
            if graph_references_family(gs, &family_map) {
                family_map.insert(gs.id.clone(), gs.id.clone());
                graphs.push(gs.clone());
            }
        }
    }
    let mut layouts = Vec::new();
    if clone_layouts {
        for ls in &donor.layout_sheets {
            if layout_references_family(ls, &family_map) {
                family_map.insert(ls.id.clone(), ls.id.clone());
                layouts.push(ls.clone());
            }
        }
    }
    let keys: HashSet<SheetId> = family_map.into_keys().collect();
    (results, graphs, layouts, keys)
}

fn merge_remap_maps<'a>(
    id_map: &'a BTreeMap<SheetId, SheetId>,
    isolation_map: Option<&BTreeMap<SheetId, SheetId>>,
) -> Cow<'a, BTreeMap<SheetId, SheetId>> {
    let Some(iso) = isolation_map.filter(|m| !m.is_empty()) else {
        return Cow::Borrowed(id_map);
    };
    let mut combined = id_map.clone();
    for (k, v) in iso {
        combined.entry(k.clone()).or_insert_with(|| v.clone());
    }
    Cow::Owned(combined)
}

fn layout_references_family(ls: &LayoutSheet, id_map: &BTreeMap<SheetId, SheetId>) -> bool {
    let references_items = ls.spec.items.iter().any(|item| match item {
        LayoutItem::LiveGraph { graph_sheet_id, .. } => id_map.contains_key(graph_sheet_id),
        LayoutItem::LiveTable { source_sheet_id, .. } => id_map.contains_key(source_sheet_id),
        LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => false,
    });
    let references_hooks = ls.spec.inline_hooks().iter().any(|hook| hook.upstream_sheet_id().is_some_and(|id| id_map.contains_key(id)));
    references_items || references_hooks
}

fn clone_paired_info(
    doc: &mut ProjectDocument,
    src_info: Option<&curvebook_doc::InfoSheet>,
    cloned_ds: &mut DataSheet,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    has_custom_prefix: bool,
) -> Result<Option<SheetId>, EngineError> {
    let Some(src_info) = src_info else {
        cloned_ds.info_sheet_id = None;
        return Ok(None);
    };
    let mut cloned_info = src_info.clone();
    let candidate = if has_custom_prefix { format!("{id_prefix}-info") } else { format!("info-{}", cloned_ds.id.as_str()) };
    let new_info_id = next_unique_id_with_reserved(doc, &candidate, reserved)?;
    reserved.insert(new_info_id.as_str().to_owned());
    cloned_info.id = new_info_id.clone();
    cloned_info.origin = None;
    cloned_info.linked_data_sheets = vec![cloned_ds.id.clone()];
    let info_title = crate::cmd::helpers::clip_safe_title(&format!("{} Info", cloned_ds.title));
    validate_title(&info_title)?;
    cloned_info.title = info_title;
    doc.add_info_sheet(cloned_info)?;
    cloned_ds.info_sheet_id = Some(new_info_id.clone());
    Ok(Some(new_info_id))
}

#[derive(Clone, Copy)]
pub(super) struct CloneResultsOptions<'a> {
    pub id_prefix: &'a str,
    pub clear_results: bool,
    pub title_naming: TitleNaming<'a>,
}

pub(super) fn clone_downstream_results(
    doc: &mut ProjectDocument,
    id_map: &mut BTreeMap<SheetId, SheetId>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    clear_results: bool,
    title_naming: TitleNaming<'_>,
) -> Result<Vec<String>, EngineError> {
    let original_results = doc.result_sheets.clone();
    let opts = CloneResultsOptions { id_prefix, clear_results, title_naming };
    clone_downstream_results_from_slice(doc, &original_results, id_map, None, reserved, opts)
}

pub(super) fn clone_downstream_results_from_slice(
    doc: &mut ProjectDocument,
    source_results: &[ResultSheet],
    id_map: &mut BTreeMap<SheetId, SheetId>,
    isolation_map: Option<&BTreeMap<SheetId, SheetId>>,
    reserved: &mut HashSet<String>,
    opts: CloneResultsOptions<'_>,
) -> Result<Vec<String>, EngineError> {
    let CloneResultsOptions { id_prefix, clear_results, title_naming } = opts;
    let mut planned: Vec<(usize, SheetId)> = Vec::new();
    loop {
        let mut progress = false;
        for (idx, rs) in source_results.iter().enumerate() {
            if rs.is_imported() || id_map.contains_key(&rs.id) || !rs.analysis.source_sheet_id.as_ref().is_some_and(|src| id_map.contains_key(src)) {
                continue;
            }
            let new_res_id = next_unique_id_with_reserved(doc, &format!("{id_prefix}-res"), reserved)?;
            reserved.insert(new_res_id.as_str().to_owned());
            id_map.insert(rs.id.clone(), new_res_id.clone());
            planned.push((idx, new_res_id));
            progress = true;
        }
        if !progress {
            break;
        }
    }
    let effective_map = merge_remap_maps(id_map, isolation_map);
    let mut created = Vec::with_capacity(planned.len());
    for (idx, new_res_id) in planned {
        let Some(rs) = source_results.get(idx).cloned() else {
            continue;
        };
        let mut new_rs = remap_result_sheet(rs, new_res_id.clone(), effective_map.as_ref(), clear_results, title_naming)?;
        for note in &mut new_rs.floating_notes {
            curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, effective_map.as_ref());
        }
        created.push(new_res_id.as_str().to_owned());
        doc.add_result_sheet(new_rs)?;
    }
    Ok(created)
}

fn remap_analyzable_data_references(analyzable: &mut DataSheet, id_map: &BTreeMap<SheetId, SheetId>) {
    if let Some(ref mut info_id) = analyzable.info_sheet_id
        && let Some(mapped) = id_map.get(info_id)
    {
        *info_id = mapped.clone();
    }
    for region in &mut analyzable.linked_regions {
        if let curvebook_doc::LinkSource::InternalSheet { ref mut sheet_id, .. } = region.spec.source
            && let Some(mapped) = id_map.get(sheet_id)
        {
            *sheet_id = mapped.clone();
        }
    }
    for note in &mut analyzable.floating_notes {
        curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, id_map);
    }
}

fn remap_result_sheet(
    mut res: ResultSheet,
    new_id: SheetId,
    id_map: &BTreeMap<SheetId, SheetId>,
    clear_results: bool,
    title_naming: TitleNaming<'_>,
) -> Result<ResultSheet, EngineError> {
    let orig_title = res.title().to_owned();
    res.id = new_id.clone();
    res.analysis.id = new_id;
    res.origin = None;
    if let Some(ref mut src) = res.analysis.source_sheet_id
        && let Some(mapped) = id_map.get(src)
    {
        *src = mapped.clone();
    }
    let base_title = res.analysis.custom_title.take().unwrap_or(orig_title);
    let next_title = title_naming.format_title(&base_title)?;
    res.analysis.custom_title = Some(next_title);
    curvebook_doc::remap_analysis_kind_references(&mut res.analysis.kind, id_map);
    for outlier in &mut res.eliminated_outliers {
        if let Some(mapped) = id_map.get(&outlier.sheet_id) {
            outlier.sheet_id = mapped.clone();
        }
    }
    // Never leak a donor's frozen lock into cloned/pipeline-applied result sheets.
    res.frozen = false;
    if clear_results {
        res.clear_computed_outputs();
        res.status = ResultStatus::Dirty;
    } else {
        if res.status == ResultStatus::FrozenStale {
            res.status = ResultStatus::Dirty;
        }
        if let Some(analyzable) = &mut res.analyzable_data {
            analyzable.id = res.id.clone();
            remap_analyzable_data_references(analyzable, id_map);
        }
    }
    Ok(res)
}

fn text_hooks_any_sheet(text: &str, id_map: &BTreeMap<SheetId, SheetId>) -> bool {
    if extract_template_hooks(text).iter().any(|hook| hook.upstream_sheet_id().is_some_and(|id| id_map.contains_key(id))) {
        return true;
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
            && id_map.contains_key(&SheetId::new(*sheet))
        {
            return true;
        }
        rest = tail;
    }
    false
}

pub(super) fn graph_references_family(gs: &GraphSheet, id_map: &BTreeMap<SheetId, SheetId>) -> bool {
    let spec = &gs.spec;
    id_map.contains_key(&spec.primary_source_sheet_id)
        || spec.series.iter().any(|s| {
            id_map.contains_key(&s.source_sheet_id)
                || s.regression_overlay.as_ref().is_some_and(|ov| id_map.contains_key(&ov.result_sheet_id))
                || s.legend_label.as_deref().is_some_and(|lbl| text_hooks_any_sheet(lbl, id_map))
        })
        || spec.compact_letter_display.as_ref().is_some_and(|cld| id_map.contains_key(&cld.result_sheet_id))
        || spec.comparisons.iter().any(|cmp| id_map.contains_key(&cmp.result_sheet_id))
        || spec.annotations.iter().any(|ann| match ann {
            GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. } | GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                id_map.contains_key(result_sheet_id)
            }
            GraphAnnotation::TextBox { markdown, .. } => text_hooks_any_sheet(markdown, id_map),
            GraphAnnotation::LineOrArrow { .. } | GraphAnnotation::Shape { .. } | GraphAnnotation::EmbeddedImage { .. } => false,
        })
        || spec.inline_hooks().iter().any(|hook| hook.upstream_sheet_id().is_some_and(|id| id_map.contains_key(id)))
        || spec.caption.as_ref().is_some_and(|caption| {
            caption.spans.iter().any(|span| {
                let binding = match &span.kind {
                    curvebook_doc::CaptionSpanKind::LinkedClause { binding, .. }
                    | curvebook_doc::CaptionSpanKind::OverriddenFact { binding, .. } => Some(binding),
                    curvebook_doc::CaptionSpanKind::AuthorProse { .. }
                    | curvebook_doc::CaptionSpanKind::RemovedOptionalPlaceholder { .. } => None,
                };
                binding.is_some_and(|b| match b {
                    curvebook_doc::CaptionBindingTarget::Graph { sheet_id } => id_map.contains_key(sheet_id),
                    curvebook_doc::CaptionBindingTarget::Result { result_sheet_id }
                    | curvebook_doc::CaptionBindingTarget::Comparison { result_sheet_id, .. } => id_map.contains_key(result_sheet_id),
                    curvebook_doc::CaptionBindingTarget::Group { source_sheet_id, .. } => id_map.contains_key(source_sheet_id),
                    curvebook_doc::CaptionBindingTarget::CountingUnit { result_sheet_id, source_sheet_id, .. } => {
                        result_sheet_id.as_ref().is_some_and(|rid| id_map.contains_key(rid)) || id_map.contains_key(source_sheet_id)
                    }
                    curvebook_doc::CaptionBindingTarget::Broken { former_sheet_id: Some(fid), .. } => id_map.contains_key(fid),
                    curvebook_doc::CaptionBindingTarget::Broken { former_sheet_id: None, .. }
                    | curvebook_doc::CaptionBindingTarget::AxisUnit { .. }
                    | curvebook_doc::CaptionBindingTarget::Panel { .. } => false,
                })
            })
        })
        || text_hooks_any_sheet(&spec.title, id_map)
        || text_hooks_any_sheet(&spec.x_axis.title, id_map)
        || text_hooks_any_sheet(&spec.y_axis.title, id_map)
        || spec.y2_axis.as_ref().is_some_and(|y2| text_hooks_any_sheet(&y2.title, id_map))
}

pub(super) fn clone_downstream_graphs(
    doc: &mut ProjectDocument,
    id_map: &mut BTreeMap<SheetId, SheetId>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    title_naming: TitleNaming<'_>,
) -> Result<Vec<String>, EngineError> {
    let original_graphs = doc.graph_sheets.clone();
    clone_downstream_graphs_from_slice(doc, &original_graphs, id_map, None, reserved, id_prefix, title_naming)
}

pub(super) fn clone_downstream_graphs_from_slice(
    doc: &mut ProjectDocument,
    source_graphs: &[GraphSheet],
    id_map: &mut BTreeMap<SheetId, SheetId>,
    isolation_map: Option<&BTreeMap<SheetId, SheetId>>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    title_naming: TitleNaming<'_>,
) -> Result<Vec<String>, EngineError> {
    let mut planned: Vec<(usize, SheetId)> = Vec::new();
    for (idx, gs) in source_graphs.iter().enumerate() {
        if !graph_references_family(gs, id_map) {
            continue;
        }
        let new_graph_id = next_unique_id_with_reserved(doc, &format!("{id_prefix}-graph"), reserved)?;
        reserved.insert(new_graph_id.as_str().to_owned());
        planned.push((idx, new_graph_id));
    }
    for (idx, new_graph_id) in &planned {
        if let Some(gs) = source_graphs.get(*idx) {
            id_map.insert(gs.id.clone(), new_graph_id.clone());
        }
    }
    let effective_map = merge_remap_maps(id_map, isolation_map);
    let mut created = Vec::with_capacity(planned.len());
    for (idx, new_graph_id) in planned {
        let Some(gs) = source_graphs.get(idx) else {
            continue;
        };
        let mut cloned = gs.clone();
        cloned.id = new_graph_id.clone();
        cloned.origin = None;
        cloned.title = title_naming.format_title(&gs.title)?;
        curvebook_doc::remap_graph_spec_references(&mut cloned.spec, effective_map.as_ref());
        for note in &mut cloned.floating_notes {
            curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, effective_map.as_ref());
        }
        created.push(new_graph_id.as_str().to_owned());
        doc.add_graph_sheet(cloned)?;
    }
    Ok(created)
}

pub(super) fn clone_downstream_layouts(
    doc: &mut ProjectDocument,
    id_map: &BTreeMap<SheetId, SheetId>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    title_naming: TitleNaming<'_>,
) -> Result<Vec<String>, EngineError> {
    let original_layouts = doc.layout_sheets.clone();
    clone_downstream_layouts_from_slice(doc, &original_layouts, id_map, None, reserved, id_prefix, title_naming)
}

pub(super) fn clone_downstream_layouts_from_slice(
    doc: &mut ProjectDocument,
    source_layouts: &[LayoutSheet],
    id_map: &BTreeMap<SheetId, SheetId>,
    isolation_map: Option<&BTreeMap<SheetId, SheetId>>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    title_naming: TitleNaming<'_>,
) -> Result<Vec<String>, EngineError> {
    let effective_map = merge_remap_maps(id_map, isolation_map);
    let mut created = Vec::new();
    for ls in source_layouts {
        if !layout_references_family(ls, id_map) {
            continue;
        }
        let new_layout_id = next_unique_id_with_reserved(doc, &format!("{id_prefix}-layout"), reserved)?;
        reserved.insert(new_layout_id.as_str().to_owned());
        let mut cloned = ls.clone();
        cloned.id = new_layout_id.clone();
        cloned.origin = None;
        cloned.title = title_naming.format_title(&ls.title)?;
        curvebook_doc::remap_layout_spec_references(&mut cloned.spec, effective_map.as_ref());
        for note in &mut cloned.floating_notes {
            curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, effective_map.as_ref());
        }
        created.push(new_layout_id.as_str().to_owned());
        doc.add_layout_sheet(cloned)?;
    }
    Ok(created)
}

pub(crate) fn exec_sheet_duplicate_family(ctx: &mut Ctx<'_>, parsed: DuplicateFamilyParams) -> Result<CommandOutcome, EngineError> {
    let clear_data = parsed.clear_data.unwrap_or(false);
    let req = FamilyCloneOptions {
        command_id: "sheet.duplicateFamily",
        raw_sheet_id: &parsed.sheet_id,
        new_sheet_id: parsed.new_sheet_id.as_deref(),
        prefix: parsed.prefix.as_deref(),
        title: parsed.title.as_deref(),
        suffix_label: "Copy",
        keep_x_values: !clear_data,
        clear_y_values: clear_data,
        clear_column_titles: false,
        clear_row_titles: false,
        override_replicates: None,
        override_subcolumn_mode: None,
        donor_path: None,
        clone_analyses: true,
        clone_graphs: true,
        clone_layouts: true,
        clear_results: clear_data,
    };
    let session = &mut *ctx.session;
    clone_family_into_doc(&mut session.doc, None, &req, ctx.cancelled, &mut session.recalc_fingerprints)
}

pub(crate) fn exec_sheet_clone_pipeline(ctx: &mut Ctx<'_>, parsed: ClonePipelineParams) -> Result<CommandOutcome, EngineError> {
    if parsed.clear_data.is_some() {
        if parsed.keep_x_values.is_some() {
            return Err(bad_input_ptr("/keep_x_values", "`keep_x_values` cannot be combined with `clear_data`"));
        }
        if parsed.clear_y_values.is_some() {
            return Err(bad_input_ptr("/clear_y_values", "`clear_y_values` cannot be combined with `clear_data`"));
        }
    }
    let (keep_x, clear_y) = match parsed.clear_data {
        Some(clear_all) => (!clear_all, clear_all),
        None => (parsed.keep_x_values.unwrap_or(true), parsed.clear_y_values.unwrap_or(true)),
    };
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
    let source_kind = {
        let source_doc = external_donor.as_ref().map_or(&ctx.session.doc, |(d, _)| d);
        parse_sheet_id(&parsed.sheet_id)
            .ok()
            .and_then(|raw| resolve_family_root_data_id(source_doc, &raw).ok())
            .and_then(|root| source_doc.data_sheet(&root))
            .map(DataSheet::kind)
    };
    if parsed.keep_x_values.is_some()
        && let Some(kind) = source_kind
        && !matches!(kind, curvebook_doc::TableKind::Xy | curvebook_doc::TableKind::Survival)
    {
        return Err(bad_input_ptr("/keep_x_values", format!("`keep_x_values` applies only to XY and Survival tables, not {kind:?}")));
    }
    let override_subcolumn_mode = match parsed.override_subcolumn_mode.as_ref() {
        Some(v) if !v.is_null() => Some(parse_subcolumn_mode(Some(v), parsed.override_replicates, source_kind).map_err(|mut err| {
            if err.details == Some(json!({ "pointer": "/replicates" })) {
                err.details = Some(json!({ "pointer": "/override_replicates" }));
                err.remediation = Some(String::from(r#"Add the count, for example `"override_replicates": 3`, or pass `{"RawReplicates": 3}`."#));
            }
            err
        })?),
        _ => None,
    };
    let effective_override_replicates = if override_subcolumn_mode.is_some() { None } else { parsed.override_replicates };
    let req = FamilyCloneOptions {
        command_id: "sheet.clonePipeline",
        raw_sheet_id: &parsed.sheet_id,
        new_sheet_id: parsed.new_sheet_id.as_deref(),
        prefix: parsed.prefix.as_deref(),
        title: parsed.title.as_deref(),
        suffix_label: "Clone",
        keep_x_values: keep_x,
        clear_y_values: clear_y,
        clear_column_titles: parsed.clear_column_titles.unwrap_or(false),
        clear_row_titles: parsed.clear_row_titles.unwrap_or(false),
        override_replicates: effective_override_replicates,
        override_subcolumn_mode,
        donor_path: parsed.donor_path.as_deref(),
        clone_analyses: parsed.clone_analyses.unwrap_or(true),
        clone_graphs: parsed.clone_graphs.unwrap_or(true),
        clone_layouts: parsed.clone_layouts.unwrap_or(true),
        clear_results: parsed.clear_results.unwrap_or(clear_y),
    };
    let session = &mut *ctx.session;
    let ext_ref = external_donor.as_ref().map(|(d, w)| (d, w.clone()));
    clone_family_into_doc(&mut session.doc, ext_ref, &req, ctx.cancelled, &mut session.recalc_fingerprints)
}

#[cfg(test)]
mod f20_tests {
    use curvebook_doc::{FloatingNote, RectPt, SheetId};
    use serde_json::json;

    use crate::Session;

    #[test]
    fn f20_duplicate_family_preserves_root_floating_notes_and_warns_on_links() {
        let mut s = Session::new();
        s.execute("sheet.createData", json!({ "sheet_id": "src", "kind": "column", "cols": 1, "rows": 2 })).unwrap();
        s.execute("sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "cols": 1, "rows": 2, "auto_info": true })).unwrap();
        s.execute("sheet.createData", json!({ "sheet_id": "child", "kind": "column", "cols": 1, "rows": 2 })).unwrap();
        s.execute("table.pasteLink", json!({ "source_sheet_id": "src", "target_sheet_id": "d1", "link_id": "in-d1" })).unwrap();
        s.execute("table.pasteLink", json!({ "source_sheet_id": "d1", "target_sheet_id": "child", "link_id": "out-child" })).unwrap();
        let old_info = s.document().data_sheet(&SheetId::new("d1")).unwrap().info_sheet_id.clone().unwrap();
        let mut doc = s.document().clone();
        doc.data_sheet_mut(&SheetId::new("d1")).unwrap().floating_notes.push(FloatingNote::new(
            "n1",
            RectPt::new(0.0, 0.0, 80.0, 30.0),
            format!("Kd={{{{info:{}:Kd}}}}", old_info.as_str()),
        ));
        let mut s = Session::from_document(doc);

        let out = s.execute("sheet.duplicateFamily", json!({ "sheet_id": "d1", "prefix": "dup" })).unwrap();
        let new_d = SheetId::new(out.payload["sheet_id"].as_str().unwrap());
        let new_info = out.payload["info_sheet_id"].as_str().unwrap();
        let notes = &s.document().data_sheet(&new_d).unwrap().floating_notes;
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].body_markdown, format!("Kd={{{{info:{new_info}:Kd}}}}"));
        assert!(out.warnings.iter().any(|w| w.contains("in-d1")), "must warn on detached linked_regions: {:?}", out.warnings);
        assert!(out.warnings.iter().any(|w| w.contains("child")), "must warn on omitted linked child sheet: {:?}", out.warnings);
    }
}
